"""マクロ記録(`py.record`)。操作ログ(`Document.oplog()`)を Python のコードにする。

コマンド 1 つ → `dd.run("id", **args)` の 1 行。`py.tx` は `with doc.transaction(...)` のブロックに戻す。
"""

from __future__ import annotations

import json
from pathlib import Path
from typing import Any

from ._core import Document


def to_code(records: list[dict]) -> str:
    lines = ["import daidalos as dd", "", "doc = dd.current()"]
    for r in records:
        if r["command"] == "py.tx":
            lines.append(f"with doc.transaction({r['label']!r}) as tx:")
            for i, comp, value in json.loads(r["args"]["sets"]):
                lines.append(f"    tx.set({i}, {comp}={value!r})")
        else:
            args = ", ".join(f"{k}={v!r}" for k, v in (r["args"] or {}).items())
            lines.append(f"dd.run({r['command']!r}{', ' + args if args else ''})")
    return "\n".join(lines) + "\n"


class Recorder:
    """作った時点からの操作を記録する。`stop()` でコードを返す(`path` があればファイルにも書く)"""

    def __init__(self, doc: Document):
        self._doc, self._start = doc, len(doc.oplog())

    def code(self) -> str:
        return to_code(self._doc.oplog()[self._start:])

    def stop(self, path: str | Path | None = None) -> str:
        code = self.code()
        if path is not None:
            Path(path).parent.mkdir(parents=True, exist_ok=True)
            Path(path).write_text(code, encoding="utf-8")
        return code


def record(doc: Document | None = None) -> Recorder:
    from ._core import current

    return Recorder(doc or current())
