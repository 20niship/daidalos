"""Daidalos の Python API。ヘッドレス(`dd.open`)・アプリ内コンソール(`dd.active`)・プラグインで同じ API を使う。

    import daidalos as dd
    doc = dd.open("factory2.dai")
    beams = doc.query("Beam").where(span__gte=8)
"""

from . import _native
from ._core import (
    ArgsError,
    ChangeSet,
    CommandDisabled,
    Document,
    Job,
    NotImplementedCommand,
    PermissionError,
    Transaction,
    UnknownCommand,
    active,
    command,
    current,
    new,
    open,
    optimizer,
    panel,
    run,
)
from ._model import DaidalosError, Element, Query
from . import macro, stubs
from .macro import record

__all__ = [
    "ArgsError", "ChangeSet", "CommandDisabled", "DaidalosError", "Document", "Element", "Job",
    "NotImplementedCommand", "PermissionError", "Query", "Transaction", "UnknownCommand",
    "active", "command", "current", "new", "open", "optimizer", "panel", "record", "run",
]
