"""公開 API の本体。`Document` は `_native.Session` を包み、読みは `_model`、書きは Rust のコマンド経路に任せる。"""

from __future__ import annotations

import inspect
import json
import time
import typing
from typing import Any, Callable

from . import _native
from ._model import DaidalosError, Element, Query, Tables, dumps, to_id

PermissionError = _native.PermissionError
NotImplementedCommand = _native.NotImplementedCommand
ArgsError = _native.ArgsError
CommandDisabled = _native.CommandDisabled
UnknownCommand = _native.UnknownCommand

_current: "Document | None" = None


def current() -> "Document":
    """直近に開いた(`open` / `new` / `active`)ドキュメント"""
    if _current is None:
        raise DaidalosError("ドキュメントがありません。dd.open(path) か dd.active() で開いてください")
    return _current


class ChangeSet:
    """適用前の変更。`cs.set(e, section="H-300")` で溜め、`cs.diff(doc)` で確認し、`doc.apply(cs)` で 1 つの Undo として適用する"""

    def __init__(self, label: str = ""):
        self.label = label
        self.entries: list[tuple[int, str, Any]] = []

    def set(self, element: Any, **kw: Any) -> "ChangeSet":
        self.entries += [(to_id(element), k, v) for k, v in kw.items()]
        return self

    def resolved(self, tables: Tables) -> list[list]:
        return [[i, tables.name(k), v] for i, k, v in self.entries]

    def diff(self, doc: "Document") -> list[dict]:
        out = []
        for i, name, after in self.resolved(doc._tables()):
            before = doc._tables().current(i, name)
            if before != after:
                out.append({"id": i, "component": name, "before": before, "after": after})
        return out

    def __len__(self) -> int:
        return len(self.entries)


class Transaction:
    """`with doc.transaction("名前") as tx:`。抜けると 1 つの Undo として適用し、例外なら何も変えない"""

    def __init__(self, doc: "Document", name: str):
        self._doc, self.name = doc, name
        self._sets: list[list] = []

    def set(self, element: Any, **kw: Any) -> None:
        t = self._doc._tables()
        for k, v in kw.items():
            self._sets.append([to_id(element), t.name(k), v])

    @property
    def count(self) -> int:
        return len(self._sets)

    def __enter__(self) -> "Transaction":
        return self

    def __exit__(self, et: Any, ev: Any, tb: Any) -> None:
        if et is None and self._sets:
            self._doc._apply(self.name, self._sets)


class Job:
    """`@dd.optimizer` などのジョブ。結果の ChangeSet は `changes()` で確認し、`apply()` で適用する"""

    def __init__(self, doc: "Document", id: int):
        self._doc, self.id = doc, id

    def status(self) -> str:
        return self._doc._s.job_status(self.id)[0]

    @property
    def progress(self) -> float:
        return self._doc._s.job_status(self.id)[1]

    def wait(self, timeout: float = 60.0) -> "Job":
        end = time.monotonic() + timeout
        while True:
            st, _, why = self._doc._s.job_status(self.id)
            if st == "failed":
                raise DaidalosError(why)
            if st != "running":
                return self
            if time.monotonic() > end:
                raise TimeoutError(f"ジョブ {self.id} が {timeout} 秒で終わりません")
            time.sleep(0.01)

    def changes(self) -> dict | None:
        """`{label, changes: [{Set: {id, component, before, after}}]}`。まだなければ None"""
        r = self._doc._s.job_changes(self.id)
        return json.loads(r) if r else None

    def apply(self) -> bool:
        return self._doc._s.job_confirm(self.id)

    def discard(self) -> bool:
        return self._doc._s.job_discard(self.id)

    def cancel(self) -> bool:
        return self._doc._s.job_cancel(self.id)


class Document:
    def __init__(self, session: Any):
        self._s = session
        self._t: Tables | None = None
        _flush(self)

    def _tables(self) -> Tables:
        # 書き込みのたびに作り直す(表は毎回 Rust から取る)
        if self._t is None:
            self._t = Tables(self._s)
        return self._t

    def _apply(self, name: str, sets: list[list]) -> None:
        self._s.tx(name, dumps(sets))
        self._t = None

    # --- 読む ---
    def query(self, kind: str) -> Query:
        """`kind` は component 名(`Section`)か種類名(`Beam`)。列指向で、要素オブジェクトは作らない"""
        return Query(self._tables(), kind, owner=self)

    def __len__(self) -> int:
        return self._s.len()

    @property
    def components(self) -> list[str]:
        return [c[0] for c in self._s.components()]

    @property
    def commands(self) -> list[dict]:
        return json.loads(self._s.commands())

    def oplog(self) -> list[dict]:
        return json.loads(self._s.oplog())

    # --- 書く ---
    def transaction(self, name: str = "Python") -> Transaction:
        return Transaction(self, name)

    def apply(self, cs: ChangeSet) -> None:
        self._apply(cs.label or "ChangeSet", cs.resolved(self._tables()))

    def run(self, id: str, **args: Any) -> Any:
        """コマンドを `Source::Python` で実行する。ジョブになるコマンドは `Job` を返す"""
        kind, out = self._s.run(id, dumps(args))
        self._t = None
        return Job(self, int(out)) if kind == "job" else json.loads(out)

    def undo(self) -> bool:
        self._t = None
        return self._s.undo()

    def redo(self) -> bool:
        self._t = None
        return self._s.redo()

    @property
    def undo_len(self) -> int:
        return self._s.history()[0]

    @property
    def redo_len(self) -> int:
        return self._s.history()[1]

    def save(self, path: str | None = None) -> None:
        self._s.save(None if path is None else str(path))

    @property
    def selection(self) -> list[int]:
        return self._s.selection()

    def select(self, items: Any) -> None:
        self._s.set_selection([to_id(i) for i in items])


def _wrap(session: Any) -> Document:
    global _current
    _current = Document(session)
    return _current


def open(path: Any, plugin_dirs: Any = ()) -> Document:  # noqa: A001
    """`.dai` を開く。`plugin_dirs` の直下の `plugin.toml`(Tier::Python など)を読む"""
    return _wrap(_native.open(str(path), [str(p) for p in plugin_dirs]))


def new(plugin_dirs: Any = ()) -> Document:
    return _wrap(_native.new([str(p) for p in plugin_dirs]))


def active() -> Document:
    """アプリ内のドキュメント(組み込みコンソール)"""
    return _wrap(_native.active())


def run(id: str, **args: Any) -> Any:
    return current().run(id, **args)


# --- コマンドの登録 ---
_PY_TYPES = {str: "string", float: "number", int: "integer", bool: "boolean"}


class _Spec:
    def __init__(self, id: str, fn: Callable, title: str, group: str, workspace: str, when: str | None,
                 undo: bool, optimizer: bool):
        self.id, self.fn, self.title, self.group, self.workspace = id, fn, title, group, workspace
        self.when, self.undo, self.optimizer = when, undo, optimizer
        self.plugin: str | None = None  # ファイルのプラグインから読んだときの ID
        self.args = _args_from_hints(fn)

    def manifest_command(self) -> dict:
        return {"id": self.id, "title": self.title, "group": self.group, "workspaces": [self.workspace],
                "when": self.when, "args": self.args, "undo": self.undo}


def _args_from_hints(fn: Callable) -> list[dict]:
    """型ヒントから引数スキーマを作る(先頭の `ctx` は除く)"""
    hints = typing.get_type_hints(fn)
    out = []
    for p in list(inspect.signature(fn).parameters.values())[1:]:
        ty = _PY_TYPES.get(hints.get(p.name, str))
        if ty is None:
            raise DaidalosError(f"引数 {p.name} の型 {hints.get(p.name)} は使えません(str / float / int / bool)")
        a: dict[str, Any] = {"name": p.name, "type": ty, "title": p.name}
        if p.default is inspect.Parameter.empty:
            a["required"] = True
        else:
            a["default"] = p.default
        out.append(a)
    return out


_specs: dict[str, _Spec] = {}  # コマンド ID → 実装(ファイルのプラグインも、コンソールで書いたものも)
_console_ids: list[str] = []  # コンソールで登録した(manifest を持たない)コマンド
_loading: list[str] = []  # いま import 中のプラグイン ID(積む)
CONSOLE_PLUGIN = "py.user"


def _register(spec: _Spec) -> None:
    _specs[spec.id] = spec
    if _loading:  # ファイルのプラグイン: コマンドの定義は plugin.toml が持つ
        spec.plugin = _loading[-1]
        return
    if spec.id not in _console_ids:
        _console_ids.append(spec.id)
    if _current is not None:
        _flush(_current)


def _flush(doc: Document) -> None:
    """コンソールで書いたコマンドを、1 つのプラグイン `py.user` としてホストに登録する(パレットとリボンに並ぶ)"""
    specs = [_specs[i] for i in _console_ids]
    if not specs:
        return
    names = [c[0] for c in doc._s.components()]
    manifest = {
        "id": CONSOLE_PLUGIN, "name": "Python コンソール", "version": "0.1.0", "api": "^0.1", "tier": "python",
        "permissions": {"read": [], "write": names, "net": False, "fs": []},
        "contributes": {
            "commands": [s.manifest_command() for s in specs],
            "menus": [{"command": s.id, "at": f"ribbon/{s.workspace}/{s.group or 'Python'}"}
                      for s in specs if s.workspace != "*"],
        },
    }
    doc._s.add_plugin(json.dumps(manifest), ["*"], [s.id for s in specs if s.optimizer])


def command(id: str, title: str, *, workspace: str = "*", group: str = "", when: str | None = None,
            undo: bool = True) -> Callable:
    """`def f(ctx, 引数...)` をコマンドとして登録する。引数のスキーマは型ヒントから作る。
    `ctx.query(kind)` で読み、`ctx.set(e, section=...)` で書く(適用はホストが 1 つの Undo で行う)。
    コンソールで書いたコマンドの権限は「すべての component を読み書き」。ファイルのプラグインは plugin.toml の宣言"""

    def deco(fn: Callable) -> Callable:
        _register(_Spec(id, fn, title, group, workspace, when, undo, False))
        return fn

    return deco


def optimizer(id: str, title: str = "", *, workspace: str = "*", group: str = "最適化") -> Callable:
    """`ChangeSet` を返す関数。ジョブとして実行され、結果は確認してから適用する"""

    def deco(fn: Callable) -> Callable:
        _register(_Spec(id, fn, title or id, group, workspace, None, True, True))
        return fn

    return deco


_panels: dict[str, tuple[str, Callable]] = {}


def panel(id: str, title: str = "") -> Callable:
    """宣言的 UI(daidalos-declui のスキーマの dict)を返す関数を登録する。描画との接続は未実装"""

    def deco(fn: Callable) -> Callable:
        _panels[id] = (title or id, fn)
        return fn

    return deco
