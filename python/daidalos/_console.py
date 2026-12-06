"""アプリ内コンソールの実行。Rust の専用スレッドから呼ばれる。"""

from __future__ import annotations

import ast
import contextlib
import ctypes
import threading
import traceback
from typing import Any

_ns: dict[str, Any] = {}
_tid: int | None = None


def _namespace() -> dict[str, Any]:
    if not _ns:
        import daidalos as dd

        _ns.update({"__name__": "__console__", "dd": dd})
        try:
            _ns["doc"] = dd.active()
        except dd.DaidalosError:
            pass
    return _ns


def run(code: str, out: Any, err: Any) -> None:
    """`code` を実行する。最後が式なら値を表示する。`print` と例外は out / err に流す"""
    global _tid
    _tid = threading.get_ident()
    with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
        try:
            tree = ast.parse(code, "<console>")
            last = tree.body.pop() if tree.body and isinstance(tree.body[-1], ast.Expr) else None
            ns = _namespace()
            exec(compile(tree, "<console>", "exec"), ns)
            if last is not None:
                v = eval(compile(ast.Expression(last.value), "<console>", "eval"), ns)
                if v is not None:
                    print(repr(v))
        except BaseException:  # KeyboardInterrupt も表示して続行する
            traceback.print_exc()
        finally:
            _tid = None


def interrupt() -> None:
    """実行中のコードに KeyboardInterrupt を投げる"""
    if _tid is not None:
        ctypes.pythonapi.PyThreadState_SetAsyncExc(ctypes.c_ulong(_tid), ctypes.py_object(KeyboardInterrupt))
