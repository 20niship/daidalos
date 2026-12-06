"""梁断面の最適化(最小の実装)。検定比が上限以下で一番軽い H 形鋼を選び、ChangeSet で返す。

ホストは `read` に宣言した表だけを渡し、`write` に宣言した component への書き込みだけを適用する。
M9.2 で本物の検定と組み合わせるまでは、`scipy` を使わない総当たりにしている。
"""

import daidalos as dd

# 呼び名、断面係数 Zx(cm³)、単位重量(kg/m)
H_SECTIONS = [
    ("H-200×100", 181.0, 21.3),
    ("H-250×125", 317.0, 29.6),
    ("H-300×150", 481.0, 36.7),
    ("H-350×175", 775.0, 49.6),
    ("H-400×200", 1190.0, 66.0),
    ("H-450×200", 1490.0, 76.0),
    ("H-500×200", 1910.0, 89.6),
]
FB = 156.7e6  # 長期許容曲げ応力度(Pa)


@dd.optimizer("acme.beam-opt.run", "梁断面最適化")
def run(ctx, max_ratio: float = 1.0):
    beams = ctx.query("Beam")
    cs = dd.ChangeSet("梁断面最適化")
    for id, span, load, section in zip(beams.ids, beams.span, beams.load, beams.section):
        # w L² / 8 / Z / Fb が上限以下で、一番軽いものを選ぶ
        ok = [s for s in H_SECTIONS if load * span**2 / 8 / (s[1] * 1e-6) / FB <= max_ratio]
        best = min(ok, key=lambda s: s[2]) if ok else H_SECTIONS[-1]
        if best[0] != section:
            cs.set(id, section=best[0])
    ctx.log(f"{len(beams)} 本のうち {len(cs)} 本の断面を変更する案")
    return cs
