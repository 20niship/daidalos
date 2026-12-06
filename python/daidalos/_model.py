"""列指向のクエリ。要素オブジェクトは作らず、Arrow の表のまま絞り込み・集計する。

`Source` は `components()` と `table(name)` を持つもの。ヘッドレス・アプリ内は `_native.Session`、
プラグインの `ctx` は渡された表の dict が相手になる(どれも同じコードで読める)。
"""

from __future__ import annotations

import json
from typing import Any, Iterable

import numpy as np
import pyarrow as pa
import pyarrow.compute as pc

from . import _native

DaidalosError = _native.DaidalosError

# 継承(TypeRef のタイプ要素からの補完)をしない component
_NO_INHERIT = {"Kind", "Name", "TypeRef"}
_OPS = {
    "eq": pc.equal, "gt": pc.greater, "gte": pc.greater_equal,
    "lt": pc.less, "lte": pc.less_equal, "ne": pc.not_equal,
}


def to_id(e: Any) -> int:
    """要素・数値のどちらでも ID にする"""
    return int(getattr(e, "id", e))


def dumps(v: Any) -> str:
    def default(o: Any) -> Any:
        if isinstance(o, np.generic):
            return o.item()
        if isinstance(o, np.ndarray):
            return o.tolist()
        raise TypeError(f"JSON にできない値です: {o!r}")

    return json.dumps(v, default=default)


class Tables:
    """component の名前解決と、表の取得・列名の決定"""

    def __init__(self, source: Any):
        self.source = source
        self.comps: list[tuple[str, str, str, str]] = list(source.components())
        self._cache: dict[str, pa.Table] = {}

    def name(self, key: str) -> str:
        """`Section` / `section` / `type` のどれでも component の正式名にする"""
        for n, p, *_ in self.comps:
            if key in (n, p):
                return n
        for n, p, *_ in self.comps:
            if key.lower() in (n.lower(), p.lower()):
                return n
        raise DaidalosError(f"component {key!r} は登録されていません")

    def py_name(self, name: str) -> str:
        return next(p for n, p, *_ in self.comps if n == name)

    def raw(self, name: str) -> pa.Table:
        if name not in self._cache:
            self._cache[name] = pa.Table.from_batches([self.source.table(name)])
        return self._cache[name]

    def columns(self, name: str) -> dict[str, pa.ChunkedArray]:
        """component の列(`id` を除く)。値 1 列の component は component の名前(`span`)にする"""
        t = self.raw(name)
        cols = {c: t[c] for c in t.column_names if c != "id"}
        if list(cols) == ["value"]:
            return {self.py_name(name): cols["value"]}
        return cols

    def current(self, id: int, name: str) -> Any:
        """要素の component の今の値(なければ None)。`ChangeSet.diff` 用"""
        t = self.raw(name)
        i = pc.index_in(pa.array([id], pa.uint64()), value_set=t["id"])[0].as_py()
        if i is None:
            return None
        row = t.slice(i, 1).to_pylist()[0]
        row.pop("id")
        return row["value"] if list(row) == ["value"] else row


class Query:
    """`doc.query("Beam").where(span__gte=8)`。`to_arrow()` で表に、`for` で要素に"""

    def __init__(self, tables: Tables, key: str, filters: tuple = (), owner: Any = None):
        self._t, self._key, self._filters, self._owner = tables, key, filters, owner
        self._table: pa.Table | None = None

    def where(self, **kw: Any) -> "Query":
        """`列__gte=値` の形。接尾辞は eq / ne / gt / gte / lt / lte / in(なしは eq)"""
        return Query(self._t, self._key, self._filters + tuple(kw.items()), self._owner)

    # --- 表にする ---
    def _kind_table(self) -> pa.Table:
        """種類名(`Beam`)の要素を、すべての component の列をつないだ表にする"""
        t = self._t
        kinds = t.raw("Kind")
        ids = kinds.filter(pc.equal(kinds["value"], self._key))["id"].combine_chunks()
        out: dict[str, Any] = {"id": ids, "kind": pa.array([self._key] * len(ids), pa.string())}
        cols: list[tuple[str, str, str]] = []  # (component, out の列名, component の列名)
        for n, p, *_ in t.comps:
            if n == "Kind":
                continue
            try:
                raw = t.raw(n)
            except Exception:  # 読む権限のない component
                continue
            if len(raw) == 0:
                continue
            idx = pc.index_in(ids, value_set=raw["id"])
            for col, arr in t.columns(n).items():
                key = col if col not in out else f"{p}_{col}"
                out[key] = arr.combine_chunks().take(idx)
                cols.append((n, key, col))
        # タイプ要素の component を継承する(Document.get_inherited と同じ)
        type_key = next((k for n, k, _ in cols if n == "TypeRef"), None)
        if type_key is not None:
            for n, key, col in cols:
                if n in _NO_INHERIT:
                    continue
                idx = pc.index_in(out[type_key], value_set=t.raw(n)["id"])
                out[key] = pc.coalesce(out[key], t.columns(n)[col].combine_chunks().take(idx))
        return pa.table(out)

    def to_arrow(self) -> pa.Table:
        if self._table is None:
            try:
                name = self._t.name(self._key)
                t = self._t.raw(name)
                cols = {"id": t["id"]}
                cols.update(self._t.columns(name))
                table = pa.table(cols)
            except DaidalosError:
                table = self._kind_table()
            for key, value in self._filters:
                table = table.filter(self._mask(table, key, value))
            self._table = table
        return self._table

    @staticmethod
    def _mask(table: pa.Table, key: str, value: Any) -> pa.Array:
        col, _, op = key.rpartition("__")
        if not col or op not in (*_OPS, "in"):
            col, op = key, "eq"
        if col not in table.column_names:
            raise DaidalosError(f"列 {col!r} はありません(列: {', '.join(table.column_names)})")
        c = table[col]
        m = pc.is_in(c, value_set=pa.array(list(value))) if op == "in" else _OPS[op](c, value)
        return pc.fill_null(m, False)

    # --- 読む ---
    def __len__(self) -> int:
        return self.to_arrow().num_rows

    @property
    def ids(self) -> np.ndarray:
        return self.column("id")

    @property
    def columns(self) -> list[str]:
        return self.to_arrow().column_names

    def column(self, name: str) -> np.ndarray:
        """numpy 配列。null を含む列は masked array"""
        c = self.to_arrow()[name]
        a = c.combine_chunks() if isinstance(c, pa.ChunkedArray) else c
        if a.null_count:
            vals = a.fill_null(pa.scalar(0, a.type) if pa.types.is_floating(a.type) or pa.types.is_integer(a.type) else None)
            return np.ma.array(vals.to_numpy(zero_copy_only=False), mask=a.is_null().to_numpy(zero_copy_only=False))
        return a.to_numpy(zero_copy_only=False)

    def __getitem__(self, name: str) -> np.ndarray:
        return self.column(name)

    def __getattr__(self, name: str) -> np.ndarray:
        if name.startswith("_"):
            raise AttributeError(name)
        if name not in self.to_arrow().column_names:
            raise AttributeError(f"列 {name!r} はありません(列: {', '.join(self.columns)})")
        return self.column(name)

    def to_pandas(self) -> Any:
        return self.to_arrow().to_pandas()

    def to_polars(self) -> Any:
        import polars

        return polars.from_arrow(self.to_arrow())

    def __iter__(self) -> Iterable["Element"]:
        for row in self.to_arrow().to_pylist():
            yield Element(row, self._owner)

    def __repr__(self) -> str:
        return f"<Query {self._key} {len(self)} 件 列={self.columns}>"


class Element:
    """1 要素。属性は `id` `kind` `name` と component のフィールド(必要になったときだけ作る)"""

    def __init__(self, row: dict, owner: Any = None):
        self._row, self._owner = row, owner

    @property
    def id(self) -> int:
        return self._row["id"]

    def __getattr__(self, name: str) -> Any:
        if name.startswith("_"):
            raise AttributeError(name)
        try:
            return self._row[name]
        except KeyError:
            raise AttributeError(name) from None

    def __repr__(self) -> str:
        return f"<Element #{self.id} {self._row.get('kind', '')} {self._row.get('value', '')}>"
