"""Rust の `PyPlugin` が呼ぶ入口。プラグインの読み込みと、コマンド関数の実行(読みは渡された表、書きは返す)。"""

from __future__ import annotations

import importlib
import json
import sys
import traceback
from typing import Any

import pyarrow as pa

from . import _core
from ._model import DaidalosError, Query, Tables, dumps, to_id


class _Source:
    """ホストが渡した表(`{component: RecordBatch}`)を `Tables` の相手にする"""

    def __init__(self, tables: dict, comps: list):
        self._tables, self._comps = tables, comps

    def components(self) -> list:
        return [(n, p, "", "") for n, p in self._comps]

    def table(self, name: str) -> pa.RecordBatch:
        if name not in self._tables:
            raise DaidalosError(f"component {name!r} は read に宣言されていません")
        return self._tables[name]


class Ctx:
    """コマンド関数に渡す。読みは `query`、書きは `set`(ホストが権限を確かめて 1 つの Undo で適用する)"""

    def __init__(self, tables: dict, comps: list, args: dict):
        self.args = args
        self._t = Tables(_Source(tables, comps))
        self._edits: list[list] = []
        self._log: list[str] = []

    def query(self, kind: str) -> Query:
        return Query(self._t, kind)

    def set(self, element: Any, **kw: Any) -> None:
        for k, v in kw.items():
            self._edits.append([to_id(element), self._t.name(k), v])

    def log(self, msg: str) -> None:
        self._log.append(str(msg))

    def progress(self, value: float) -> None:  # ponytail: ジョブの進捗はまだ終わりにまとめて 1.0 を送るだけ
        pass


def load_plugin(plugin: str, module: str, directory: str) -> list[str]:
    """`plugin.toml` のプラグインを import する。ジョブとして実行するコマンド ID の一覧を返す"""
    if directory not in sys.path:
        sys.path.insert(0, directory)
    _core._loading.append(plugin)
    try:
        if module in sys.modules:
            importlib.reload(sys.modules[module])  # dev.reload
        else:
            importlib.import_module(module)
    finally:
        _core._loading.pop()
    return [s.id for s in _core._specs.values() if s.plugin == plugin and s.optimizer]


def call(plugin: str, command: str, tables: dict, comps: list, args_json: str) -> str:
    spec = _core._specs.get(command)
    if spec is None:
        raise DaidalosError(f"コマンド {command} の実装が Python にありません")
    args = json.loads(args_json) or {}
    ctx = Ctx(tables, comps, args)
    ret = spec.fn(ctx, **args)
    edits, label = ctx._edits, spec.title
    if isinstance(ret, _core.ChangeSet):
        label = ret.label or label
        edits = edits + ret.resolved(ctx._t)
        ret = None
    try:
        json.dumps(ret)
    except TypeError:
        ret = repr(ret)
    return dumps({"result": ret, "label": label, "log": ctx._log,
                  "edits": [{"id": i, "component": c, "value": v} for i, c, v in edits]})
