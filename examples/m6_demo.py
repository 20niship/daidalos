"""M6 の動作確認: factory2 を Python から開いて、クエリ・コマンド・Undo・保存・Python プラグインを通す。

    just py-demo

`.dai` は Git に上げないので、testkit の factory2 を実行時に一時フォルダへ書く。
"""

import sys
import tempfile
import textwrap
from pathlib import Path

REPO = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(REPO / "python"))  # ビルドした daidalos を使う(wheel は未対応)

import daidalos as dd  # noqa: E402
work = Path(tempfile.mkdtemp(prefix="m6-demo-"))
path = work / "factory2.dai"
dd._native.write_factory2(str(path))
print(f"[1] factory2 を生成: {path.name} ({path.stat().st_size // 1024} KiB)")

# Tier::Python のプラグイン(plugin.toml + 関数)を一時フォルダに作る
plugin = work / "plugins" / "demo-downsize"
plugin.mkdir(parents=True)
(plugin / "plugin.toml").write_text(textwrap.dedent('''
    id = "demo.downsize"
    name = "断面を下げる"
    version = "0.1.0"
    api = "^0.1"
    tier = "python"
    entry = "downsize:plugin"
    activation = ["onCommand:demo.*"]

    [permissions]
    read = ["Section", "Span", "Load", "Ratio"]
    write = ["Section"]

    [[contributes.commands]]
    id = "demo.downsize"
    title = "検定比に余裕のある梁の断面を下げる"
    group = "Python"
    workspaces = ["struct"]

    [[contributes.commands.args]]
    name = "limit"
    type = "number"
    default = 0.3
'''))
(plugin / "downsize.py").write_text(textwrap.dedent('''
    import daidalos as dd

    plugin = None

    @dd.command("demo.downsize", "検定比に余裕のある梁の断面を下げる")
    def downsize(ctx, limit: float = 0.3):
        beams = ctx.query("Beam").where(ratio__lt=limit)
        for b in beams:
            ctx.set(b, section="H-400×200")
        return f"{len(beams)} 本の断面を H-400×200 にした"
'''))

doc = dd.open(path, plugin_dirs=[REPO / "domains", REPO / "plugins", work / "plugins"])

beams = doc.query("Beam")
print(f"[2] 梁の表: {len(beams)} 本, 列 {len(beams.columns)} 個, span の dtype={beams.span.dtype}")
print(f"    検定比の最大 {beams.ratio.max():.3f}, 0.4 以上は {len(beams.where(ratio__gte=0.4))} 本")
print(beams.to_pandas()[["id", "name", "span", "section", "ratio"]].head(3).to_string(index=False))

b = next(iter(beams))
print(f"[3] トランザクション: {b.name} の断面 {b.section} → H-200×100")
with doc.transaction("断面変更") as tx:
    tx.set(b, section="H-200×100")
now = lambda: doc.query("Beam").where(id__eq=b.id).section[0]  # noqa: E731
print(f"    変更後 {now()} (Undo {doc.undo_len}, ソース: {doc.oplog()[-1]['source']})")
doc.undo()
print(f"    undo 後 {now()} (redo 可能 {doc.redo_len})")
with doc.transaction("断面変更") as tx:
    tx.set(b, section="H-200×100")
doc.save()
print(f"[4] 保存: {path.stat().st_size // 1024} KiB")
again = dd.open(path)
print(f"    開き直し: 断面 {again.query('Beam').where(id__eq=b.id).section[0]}, 梁 {len(again.query('Beam'))} 本")

print("[5] Tier::Python のプラグインで書いたコマンド")
print("    登録:", [c["id"] for c in doc.commands if c["tier"] == "python"])
print("    実行:", doc.run("demo.downsize", limit=0.3), f"(Undo {doc.undo_len})")
doc.undo()

print("[6] 最適化(acme.beam-opt)をジョブで実行 → 確認 → 適用 → Undo")
job = doc.run("acme.beam-opt.run", max_ratio=0.9).wait()
review = job.changes()
print(f"    案: {review['label']}、変更 {len(review['changes'])} 件(適用前の Undo {doc.undo_len})")
job.apply()
print(f"    適用後 {sorted(set(doc.query('Beam').section))}(Undo {doc.undo_len})")
doc.undo()
print(f"    Undo 後 {sorted(set(doc.query('Beam').section))}")

print("[7] 型スタブ:", [p.name for p in dd.stubs.generate(doc, work / "stubs")])
