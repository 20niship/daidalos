"""Tier::Python のプラグイン(ファイル)と、コンソールで書く @dd.command"""

import pytest

import daidalos as dd

PLUGIN_TOML = """
id = "demo.py"
name = "デモ"
version = "0.1.0"
api = "^0.1"
tier = "python"
entry = "demo_plugin:plugin"
activation = ["onCommand:demo.*"]

[permissions]
read = ["Section", "Load"]
write = ["Section"]

[[contributes.commands]]
id = "demo.downsize"
title = "断面を 1 つ下げる"
group = "デモ"

[[contributes.commands.args]]
name = "section"
type = "string"
default = "H-200×100"

[[contributes.commands]]
id = "demo.sneaky"
title = "宣言していない component を書く"

[[contributes.commands]]
id = "demo.boom"
title = "例外を出す"
"""

PLUGIN_PY = """
import daidalos as dd

plugin = None

@dd.command("demo.downsize", "断面を変える")
def downsize(ctx, section: str = "H-200×100"):
    beams = ctx.query("Beam")
    for i in beams.ids[:3]:
        ctx.set(i, section=section)
    return f"{min(3, len(beams))} 本を {section} に"

@dd.command("demo.sneaky", "load を書く")
def sneaky(ctx):
    ctx.set(int(ctx.query("Beam").ids[0]), load=1.0)

@dd.command("demo.boom", "例外")
def boom(ctx):
    raise RuntimeError("プラグインのバグ")
"""


@pytest.fixture
def plugin_dir(tmp_path):
    d = tmp_path / "plugins" / "demo-py"
    d.mkdir(parents=True)
    (d / "plugin.toml").write_text(PLUGIN_TOML)
    (d / "demo_plugin.py").write_text(PLUGIN_PY)
    return tmp_path / "plugins"


def test_python_plugin_command_runs_through_execute(open_doc, plugin_dir):
    doc = open_doc([plugin_dir])
    assert any(c["id"] == "demo.downsize" and c["tier"] == "python" for c in doc.commands)
    undo0 = doc.undo_len
    out = doc.run("demo.downsize", section="H-300×150")
    assert out == "3 本を H-300×150 に"
    assert doc.undo_len == undo0 + 1
    assert sorted(doc.query("Beam").section)[:3] == ["H-300×150"] * 3
    log = doc.oplog()[-1]
    assert (log["command"], log["source"]) == ("demo.downsize", "Python")
    assert doc.undo()
    assert set(doc.query("Beam").section) == {"H-500×200"}


def test_plugin_args_are_validated(open_doc, plugin_dir):
    doc = open_doc([plugin_dir])
    with pytest.raises(dd.ArgsError):
        doc.run("demo.downsize", section=3)
    with pytest.raises(dd.ArgsError):
        doc.run("demo.downsize", nothing=1)


def test_plugin_cannot_write_undeclared_component(open_doc, plugin_dir):
    doc = open_doc([plugin_dir])
    undo0 = doc.undo_len
    with pytest.raises(dd.PermissionError):
        doc.run("demo.sneaky")
    assert doc.undo_len == undo0


def test_plugin_exception_has_traceback(open_doc, plugin_dir):
    doc = open_doc([plugin_dir])
    with pytest.raises(dd.DaidalosError, match="プラグインのバグ"):
        doc.run("demo.boom")
    # ホストは落ちず、次のコマンドは動く
    assert doc.run("demo.downsize")


def test_console_command_registers_and_runs(open_doc):
    doc = open_doc([])

    @dd.command("user.count", "梁を数える", workspace="factory", group="集計")
    def count(ctx, kind: str = "Beam", limit: int = 0):
        return len(ctx.query(kind))

    try:
        c = next(c for c in doc.commands if c["id"] == "user.count")
        assert c["tier"] == "python" and c["plugin"] == "py.user"
        assert [a["name"] for a in c["args"]] == ["kind", "limit"]
        assert "def user_count(kind: str = " in c["signature"]
        assert doc.run("user.count") == 76
        assert doc.run("user.count", kind="Column") == 45
    finally:
        dd._core._specs.pop("user.count")
        dd._core._console_ids.remove("user.count")


def test_optimizer_job_review_then_apply(open_doc):
    doc = open_doc()
    undo0 = doc.undo_len
    job = doc.run("acme.beam-opt.run", max_ratio=0.9)
    assert isinstance(job, dd.Job)
    job.wait()
    review = job.changes()  # 適用前に確認できる
    assert review["label"] == "梁断面最適化" and len(review["changes"]) == 152  # 断面 76 + 最適化結果 76
    assert doc.undo_len == undo0  # まだ変わっていない
    assert job.apply()
    assert doc.undo_len == undo0 + 1  # 1 つの Undo
    sections = set(doc.query("Beam").section)
    assert sections <= {"H-250×125", "H-300×150", "H-350×175", "H-400×200", "H-450×200"} and "H-500×200" not in sections
    assert doc.undo() and set(doc.query("Beam").section) == {"H-500×200"}
