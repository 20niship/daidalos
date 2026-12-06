import ast

import daidalos as dd
from daidalos import stubs


def test_stubs_are_valid_python_and_cover_registries(doc, tmp_path):
    paths = stubs.generate(doc, tmp_path)
    comp, cmds = (ast.parse(p.read_text()) for p in paths)  # 構文が正しい
    classes = {n.name for n in comp.body if isinstance(n, ast.ClassDef)}
    assert set(doc.components) == classes  # 登録された component がすべて入る
    text = paths[0].read_text()
    assert "class Section(TypedDict)" in text and "value: str" in text
    assert 'KindName = Literal["Level"' in text
    funcs = [n for n in cmds.body if isinstance(n, ast.FunctionDef) and n.name != "run"]
    assert len(funcs) == len(doc.commands)
    assert 'def run(id: Literal["acme.beam-opt.run"], *, max_ratio: float = ...) -> Any: ...' in paths[1].read_text()


def test_stubs_follow_new_commands(open_doc, tmp_path):
    doc = open_doc([])

    @dd.command("stub.demo", "スタブの例")
    def demo(ctx, n: int, label: str = "x"):
        return n

    try:
        stubs.generate(doc, tmp_path)
        assert 'def run(id: Literal["stub.demo"], *, n: int, label: str = ...) -> Any: ...' in (tmp_path / "commands.pyi").read_text()
    finally:
        dd._core._specs.pop("stub.demo")
        dd._core._console_ids.remove("stub.demo")
