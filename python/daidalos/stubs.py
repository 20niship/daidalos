"""型スタブ(.pyi)の生成。登録された component とコマンドのレジストリから作る(別の表は持たない)。

    python -m daidalos.stubs 出力先 [file.dai]

- `components.pyi`: component ごとの TypedDict(フィールドの型は Arrow のスキーマから)と `ComponentName` / `KindName`
- `commands.pyi`: コマンドごとの関数と、`run(id, ...)` の Literal オーバーロード
プラグインが component・コマンドを足したら、そのドキュメントで作り直すと補完に出る。
"""

from __future__ import annotations

import json
import sys
from pathlib import Path
from typing import Any

import pyarrow as pa

from ._core import Document

_KINDS = ["Level", "Grid", "Type", "Wall", "Slab", "Roof", "Opening", "Column", "Beam", "Brace",
          "Equipment", "Pipe", "Duct"]
_ARG = {"string": "str", "number": "float", "integer": "int", "boolean": "bool"}


def _py_type(t: pa.DataType) -> str:
    if pa.types.is_floating(t):
        return "float"
    if pa.types.is_integer(t):
        return "int"
    if pa.types.is_boolean(t):
        return "bool"
    if pa.types.is_string(t) or pa.types.is_large_string(t):
        return "str"
    if pa.types.is_list(t) or pa.types.is_fixed_size_list(t):
        return f"list[{_py_type(t.value_type)}]"
    if pa.types.is_struct(t):
        return "dict[str, Any]"
    return "Any"


def components_pyi(doc: Document) -> str:
    s = doc._s
    out = ["# daidalos.stubs で生成(手で直さない)", "from typing import Any, Literal, TypedDict", ""]
    names = []
    for name, py_name, plugin, unit in s.components():
        names.append(name)
        schema = s.table(name).schema
        fields = [f for f in schema if f.name != "id"]
        doc_line = f'    """{plugin} の component `{name}`(Python 名 `{py_name}`' + (f"、単位 {unit}" if unit else "") + ')"""'
        out += [f"class {name}(TypedDict):", doc_line, "    id: int"]
        out += [f"    {f.name}: {_py_type(f.type)}" for f in fields if f.name.isidentifier()] or []
        out.append("")
    lit = lambda xs: "Literal[" + ", ".join(json.dumps(x, ensure_ascii=False) for x in xs) + "]"  # noqa: E731
    out += [f"ComponentName = {lit(names)}", f"KindName = {lit(_KINDS)}", ""]
    return "\n".join(out)


def _params(args: list[dict]) -> str:
    req = [a for a in args if a.get("required") and a.get("default") is None]
    opt = [a for a in args if a not in req]
    ps = [f"{a['name']}: {_ARG[a['type']]}" for a in req]
    ps += [f"{a['name']}: {_ARG[a['type']]} = ..." for a in opt]
    return ", ".join(ps)


def commands_pyi(doc: Document) -> str:
    cmds = doc.commands
    out = ["# daidalos.stubs で生成(手で直さない)", "from typing import Any, Literal, overload", ""]
    for c in cmds:
        fn = c["id"].replace(".", "_").replace("-", "_")
        out += [f"def {fn}({_params(c['args'])}) -> Any:", f'    """{c["title"]}({c["plugin"]}、{c["tier"]})"""', "    ..."]
    out.append("")
    for c in cmds:
        p = _params(c["args"])
        out += ["@overload", f'def run(id: Literal["{c["id"]}"]' + (f", *, {p}" if p else "") + ") -> Any: ..."]
    out += ["@overload", "def run(id: str, **args: Any) -> Any: ...", ""]
    return "\n".join(out)


def generate(doc: Document, out: str | Path) -> list[Path]:
    """`out` に components.pyi と commands.pyi を書く"""
    out = Path(out)
    out.mkdir(parents=True, exist_ok=True)
    files = {"components.pyi": components_pyi(doc), "commands.pyi": commands_pyi(doc)}
    for n, text in files.items():
        (out / n).write_text(text, encoding="utf-8")
    return [out / n for n in files]


def main(argv: list[str]) -> int:
    import daidalos as dd

    if len(argv) < 2:
        print(__doc__)
        return 2
    doc = dd.open(argv[2]) if len(argv) > 2 else dd.new()
    for p in generate(doc, argv[1]):
        print(p)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
