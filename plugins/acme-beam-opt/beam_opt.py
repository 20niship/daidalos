"""梁断面の最適化。検定比が上限以下で一番軽い H 形鋼を選び、ChangeSet(断面 + 最適化結果)で返す。

解析結果(`Check`)があれば、その部材力(曲げ・せん断・軸力・たわみ)で候補を検定する。
なければ単純梁(w L² / 8)で見積もる。解析は 1 度の部材力で固定なので、適用後に骨組解析と断面検定をやり直して確かめる。
"""

import math
import re
from pathlib import Path

import daidalos as dd

E = 205e9
F = 235e6  # SS400
FB = F / 1.5
FS = F / (1.5 * math.sqrt(3))
RHO = 7850.0
DEFL_LIMIT = 1.0 / 300.0
# 呼び名だけの H 形鋼のウェブ厚(mm)
TW = {(200, 100): 5.5, (250, 125): 6.0, (300, 150): 6.5, (350, 175): 7.0, (400, 200): 8.0, (450, 200): 9.0, (500, 200): 10.0}
BUILTIN = """H-200×100,181,21.3
H-250×125,317,29.6
H-300×150,481,36.7
H-350×175,775,49.6
H-400×200,1190,66.0
H-450×200,1490,76.0
H-500×200,1910,89.6"""


def _candidates():
    """`sections/steel.csv` の H 形鋼のうち梁に使う細幅・中幅(せい ≥ 1.5 × 幅)"""
    csv = Path(__file__).resolve().parents[2] / "sections" / "steel.csv"
    text = csv.read_text(encoding="utf-8") if csv.exists() else BUILTIN
    out = {}
    for line in text.splitlines():
        f = line.split(",")
        if line.startswith("#") or not f[0].startswith("H-") or len(f) < 3 or not f[1]:
            continue
        d = [float(v) for v in re.split("[×xX]", f[0][2:])]
        h, b = d[0], d[1]
        if h < 1.5 * b:
            continue
        tw = d[2] if len(d) > 2 else TW[(int(h), int(b))]
        zx, w = float(f[1]) * 1e-6, float(f[2])
        out[f[0]] = {"zx": zx, "w": w, "ix": zx * h / 1e3 / 2, "a": w / RHO, "aw": h / 1e3 * tw / 1e3}
    return out


SECTIONS = _candidates()


def ratio(s, d):
    """断面 s で、部材力 d(曲げ・せん断・軸力・たわみ)を受けたときの検定比。Rust の検定と同じ式"""
    r = 0.0
    for m, q, n, k in ((d["m_long"], d["q_long"], d["n_long"], 1.0), (d["m_short"], d["q_short"], d["n_short"], 1.5)):
        r = max(r, n / (s["a"] * FB * k) + m / (s["zx"] * FB * k), q / s["aw"] / (FS * k))
    return max(r, d["defl"] * d["ix"] / s["ix"])


def demand(beams, i, cur):
    cols = beams.columns
    if "m_long" in cols and not (hasattr(beams.m_long, "mask") and beams.m_long.mask[i]):
        return {k: float(beams[k][i]) for k in ("m_long", "m_short", "q_long", "q_short", "n_long", "n_short", "defl")} | {"ix": cur["ix"]}
    w, span = float(beams.load[i]), float(beams.span[i])
    m = w * span**2 / 8
    return {"m_long": m, "m_short": m, "q_long": w * span / 2, "q_short": 0.0, "n_long": 0.0, "n_short": 0.0, "defl": 0.0, "ix": cur["ix"]}


@dd.optimizer("acme.beam-opt.run", "梁断面最適化")
def run(ctx, max_ratio: float = 1.0):
    beams = ctx.query("Beam")
    cs = dd.ChangeSet("梁断面最適化")
    saved = 0.0
    for i, (id, span, section) in enumerate(zip(beams.ids, beams.span, beams.section)):
        cur = SECTIONS.get(section)
        if cur is None:
            continue
        d = demand(beams, i, cur)
        ok = [(n, s) for n, s in SECTIONS.items() if ratio(s, d) <= max_ratio]
        if not ok:
            continue
        name, best = min(ok, key=lambda t: t[1]["w"])
        if name != section:
            kg = (cur["w"] - best["w"]) * float(span)
            cs.set(id, section=name, opt={"section": name, "ratio": ratio(best, d), "saved_kg": kg})
            saved += kg
    ctx.log(f"{len(beams)} 本のうち {len(cs) // 2} 本の断面を変更する案(削減 {saved / 1000:.2f} t)")
    return cs
