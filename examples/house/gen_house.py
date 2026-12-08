#!/usr/bin/env python3
"""木造 2 階建て住宅(延べ約 130 m²)の作り込みモデルを、daidalos の操作スクリプト(house.txt)として書き出す。

使い方: python3 examples/house/gen_house.py > examples/house/house.txt
操作スクリプトは `cmd <コマンド> <JSON>` の行の並び。アプリでは
  DAIDALOS_SHOTS_STEPS="new:arch,ws:arch,run:examples/house/house.txt" で流せる。
座標は m。通り芯 X1〜X4 = 0 / 3.64 / 7.28 / 9.1、Y1〜Y3 = 0 / 3.64 / 7.28(半間 = 0.91 m のモジュール)。
南が y = 0 側(玄関とバルコニー)、北が y = 7.28 側。
"""

import json
import sys

out = []


def cmd(_c, **a):
    out.append(f"cmd {_c} {json.dumps(a, ensure_ascii=False, separators=(',', ':'))}")


def comment(s):
    out.append(f"# {s}")


def r3(v):
    return round(v + 0.0, 4)


W, D = 9.1, 7.28  # 建物の幅(x)と奥行(y)
XS = [0.0, 3.64, 7.28, 9.1]
YS = [0.0, 3.64, 7.28]
L1, L2, LR, LG, LB = "1FL", "2FL", "RFL", "GL", "BF"
Z2, ZR = 2.9, 5.7  # 2 階の床・軒桁の天端
H1, H2 = Z2, ZR - Z2
GL = -0.40
BF = -0.55  # 基礎底盤の上端

comment("木造2階建て住宅 作り込みモデル(gen_house.py が書き出す)")
out.append("new empty")
cmd("core.project", title="木造2階建て住宅 新築工事")

# ---- レベル・通り芯 ----
comment("レベル・通り芯")
for n, z in [(LB, BF), (LG, GL), (L1, 0.0), (L2, Z2), (LR, ZR)]:
    cmd("arch.level", name=n, z=z)
for n, x in zip(["X1", "X2", "X3", "X4"], XS):
    cmd("arch.grid", name=n, x0=x, y0=-3.0, x1=x, y1=D + 2.5)
for n, y in zip(["Y1", "Y2", "Y3"], YS):
    cmd("arch.grid", name=n, x0=-3.0, y0=y, x1=W + 3.0, y1=y)

# ---- 壁(外壁・内壁) ----
EXT = {  # 外壁 4 面。始点→終点(すべて +x または +y 向き)
    "S": (0, 0, W, 0),
    "E": (W, 0, W, D),
    "N": (0, D, W, D),
    "W": (0, 0, 0, D),
}
INT1 = {
    "x5.46": (5.46, 0, 5.46, D),
    "y4.55": (0, 4.55, 5.46, 4.55),
    "x3.64": (3.64, 4.55, 3.64, D),
    "y5.46": (5.46, 5.46, 7.28, 5.46),
    "x7.28": (7.28, 0, 7.28, D),
    "y2.73": (7.28, 2.73, W, 2.73),
    "y4.55b": (7.28, 4.55, W, 4.55),
    "y5.46b": (7.28, 5.46, W, 5.46),
}
INT2 = {
    "x3.64": (3.64, 0, 3.64, D),
    "y3.64a": (0, 3.64, 3.64, 3.64),
    "x5.46": (5.46, 0, 5.46, D),
    "y3.64b": (5.46, 3.64, W, 3.64),
    "y1.82": (5.46, 1.82, W, 1.82),
    "x7.28": (7.28, 0, 7.28, 1.82),
}


def wall(name, p, level, typ, height, category="外壁"):
    cmd("arch.wall", name=name, x0=p[0], y0=p[1], x1=p[2], y1=p[3], type=typ, height=height, level=level, category=category, snap=False)


comment("基礎(ベタ基礎: 底盤 t150 + 立上り 150)")
cmd("arch.slab", name="基礎底盤", points=f"-0.3,-0.3 {W+0.3},-0.3 {W+0.3},{D+0.3} -0.3,{D+0.3}", level=LB, thickness=0.15, category="基礎")
FD = {  # 基礎立上り(外周と主要な通り)
    "S": (0, 0, W, 0), "E": (W, 0, W, D), "N": (0, D, W, D), "W": (0, 0, 0, D),
    "x3.64": (3.64, 0, 3.64, D), "x7.28": (7.28, 0, 7.28, D), "y3.64": (0, 3.64, W, 3.64),
}
for k, p in FD.items():
    wall(f"基礎立上り {k}", p, LB, "基礎立上り", 0.445, "基礎")

comment("基礎の配筋(ベース筋 D13@200 上下 2 段、立上り 主筋 D13・あばら筋 D10@300・縦筋、アンカーボルト M12)")
cmd("arch.rebar", host="基礎底盤", kind="base", dia=13, pitch=200, cover=60, name="底盤配筋 D13@200")
for k in FD:
    cmd("arch.rebar", host=f"基礎立上り {k}", kind="wall", dia=13, pitch=300, cover=40, stirrup_dia=10, stirrup_pitch=300, name=f"立上り配筋 {k}")
    cmd("arch.rebar", host=f"基礎立上り {k}", kind="anchor", dia=12, name=f"アンカーボルト {k}")

comment("1 階 外壁・内壁")
for k, p in EXT.items():
    wall(f"1F外壁{k}", p, L1, "木外壁", H1)
for k, p in INT1.items():
    wall(f"1F内壁{k}", p, L1, "木内壁", H1, "内壁")
comment("2 階 外壁・内壁")
for k, p in EXT.items():
    wall(f"2F外壁{k}", p, L2, "木外壁", H2)
for k, p in INT2.items():
    wall(f"2F内壁{k}", p, L2, "木内壁", H2, "内壁")

# ---- 開口(建具) ----
comment("開口: (壁名, 種類, 壁の始点からの中心位置, 幅, 高さ, 腰高, 開き勝手)")
WIN = [
    ("1F外壁S", "window", 1.8, 2.6, 2.0, 0.0, ""),   # LDK 掃出し窓
    ("1F外壁S", "window", 4.5, 1.2, 1.1, 0.9, ""),
    ("1F外壁S", "door", 8.19, 1.0, 2.1, 0.0, "左"),  # 玄関ドア
    ("1F外壁E", "window", 1.4, 0.6, 1.0, 1.0, ""),
    ("1F外壁E", "window", 3.64, 0.6, 0.6, 1.2, ""),
    ("1F外壁E", "window", 6.37, 0.6, 0.9, 1.1, ""),
    ("1F外壁N", "window", 1.82, 1.65, 1.1, 0.9, ""),
    ("1F外壁N", "window", 4.55, 0.6, 1.1, 1.0, ""),
    ("1F外壁N", "window", 6.37, 0.6, 0.9, 1.1, ""),
    ("1F外壁W", "window", 2.2, 1.65, 1.1, 0.9, ""),
    ("1F外壁W", "window", 5.9, 1.65, 1.1, 0.9, ""),
    ("1F内壁x5.46", "door", 3.6, 0.8, 2.0, 0.0, "右"),
    ("1F内壁x5.46", "door", 5.0, 0.8, 2.0, 0.0, "左"),
    ("1F内壁y4.55", "door", 1.82, 0.8, 2.0, 0.0, "左"),
    ("1F内壁y4.55", "door", 4.55, 0.8, 2.0, 0.0, "右"),
    ("1F内壁y5.46", "door", 0.91, 0.8, 2.0, 0.0, "左"),
    ("1F内壁x7.28", "door", 1.0, 0.9, 2.0, 0.0, "右"),
    ("1F内壁x7.28", "door", 3.64, 0.8, 2.0, 0.0, "左"),
    ("1F内壁x7.28", "door", 5.0, 0.8, 2.0, 0.0, "右"),
    ("1F内壁x7.28", "door", 6.37, 0.7, 2.0, 0.0, "左"),
    ("2F外壁S", "window", 1.8, 1.8, 2.0, 0.0, ""),   # バルコニーへの掃出し窓
    ("2F外壁S", "window", 4.55, 1.2, 1.1, 0.9, ""),
    ("2F外壁S", "window", 6.37, 0.6, 1.1, 1.0, ""),
    ("2F外壁S", "window", 8.19, 0.6, 0.9, 1.1, ""),
    ("2F外壁E", "window", 3.0, 1.65, 1.1, 0.9, ""),
    ("2F外壁E", "window", 5.5, 1.65, 1.1, 0.9, ""),
    ("2F外壁N", "window", 1.82, 1.65, 1.1, 0.9, ""),
    ("2F外壁N", "window", 4.55, 0.6, 1.1, 1.0, ""),
    ("2F外壁N", "window", 7.28, 1.65, 1.1, 0.9, ""),
    ("2F外壁W", "window", 1.8, 1.65, 1.1, 0.9, ""),
    ("2F外壁W", "window", 5.4, 1.65, 1.1, 0.9, ""),
    ("2F内壁x3.64", "door", 2.0, 0.8, 2.0, 0.0, "右"),
    ("2F内壁x3.64", "door", 5.3, 0.8, 2.0, 0.0, "左"),
    ("2F内壁x5.46", "door", 0.9, 0.8, 2.0, 0.0, "右"),
    ("2F内壁x5.46", "door", 2.73, 0.8, 2.0, 0.0, "左"),
    ("2F内壁y3.64b", "door", 1.5, 0.8, 2.0, 0.0, "右"),
    ("2F内壁y1.82", "door", 2.7, 0.8, 2.0, 0.0, "左"),
]
for host, kind, off, w, h, sill, swing in WIN:
    out.append(f"select {host}")
    if kind == "window":
        cmd("arch.opening", host=host, offset=off, width=w, height=h, sill=sill)
    else:
        cmd("arch.door", host=host, offset=off, width=w, height=h, swing=swing)

# ---- 室 ----
comment("室(壁で囲まれた領域から検出して名前を付ける)")
cmd("arch.room", level=L1, ceiling_h=2.4,
    names="2.7,2.2=LDK;1.8,5.9=和室;4.5,5.9=階段室;6.4,2.7=廊下 1F;8.2,1.3=玄関;8.2,3.6=トイレ 1F;8.2,5.0=収納;6.4,6.4=洗面脱衣;8.2,6.4=浴室")
cmd("arch.room", level=L2, ceiling_h=2.4,
    names="1.8,1.8=主寝室;1.8,5.4=寝室2;7.3,5.4=寝室3;4.5,3.6=廊下 2F;6.4,0.9=トイレ 2F;8.2,0.9=納戸;7.3,2.7=ホール")

# ---- 床・バルコニー・階段 ----
comment("床スラブ(2 階は階段の吹き抜けを抜く)")
cmd("arch.slab", name="1F床", points=f"0,0 {W},0 {W},{D} 0,{D}", level=L1, thickness=0.05, top=0.0, category="床")
cmd("arch.slab", name="2F床", points=f"0,0 {W},0 {W},{D} 0,{D}", level=L2, thickness=0.12, holes="4.55,4.55 5.46,4.55 5.46,7.28 4.55,7.28", category="床")
comment("階段(1FL→2FL、13 段。1 階の階段室の北から南へ上る)")
cmd("arch.stair", name="階段", x=5.46, y=7.1, dir="-y", **{"from": L1, "to": L2}, width=0.91, going=0.21, risers=13)
comment("バルコニー(2 階南、主寝室の前)")
cmd("arch.slab", name="バルコニー床", points="0,-1.82 3.64,-1.82 3.64,0 0,0", level=L2, thickness=0.12, category="バルコニー")
for k, p in {"S": (0, -1.82, 3.64, -1.82), "W": (0, -1.82, 0, 0), "E": (3.64, -1.82, 3.64, 0)}.items():
    wall(f"バルコニー手すり{k}", p, L2, "手すり", 1.1, "手すり")
comment("玄関ポーチと玄関ドアまわり")
cmd("arch.slab", name="玄関ポーチ", points="7.28,-1.4 9.1,-1.4 9.1,0 7.28,0", level=LG, top=-0.12, thickness=0.12, category="外構")

# ---- 屋根 ----
comment("屋根: 切妻(棟は x 方向、勾配 4/10、軒の出 500)")
cmd("arch.roof", name="屋根(切妻)", kind="Gable", level=L2, base=ZR, slope=0.4, eave=0.5, ridge="x", thickness=0.06)

# ---- 敷地・外構 ----
comment("敷地(建物の範囲を抜く)・外構・物置(寄棟)")
cmd("arch.slab", name="地盤(敷地)", points="-3,-5 13,-5 13,11.5 -3,11.5", holes="-0.6,-0.6 9.7,-0.6 9.7,7.88 -0.6,7.88", level=LG, thickness=1.0, top=GL, category="地盤")
cmd("arch.slab", name="地盤(根切り底)", points="-0.6,-0.6 9.7,-0.6 9.7,7.88 -0.6,7.88", level=LG, thickness=0.5, top=-0.85, category="地盤")
cmd("arch.slab", name="砕石 t100", points="-0.45,-0.45 9.55,-0.45 9.55,7.73 -0.45,7.73", level=LB, thickness=0.10, top=-0.75, category="砕石")
cmd("arch.slab", name="捨てコン t50", points="-0.4,-0.4 9.5,-0.4 9.5,7.68 -0.4,7.68", level=LB, thickness=0.05, top=-0.70, category="捨てコン")
cmd("arch.slab", name="駐車場", points="10.0,-4.5 12.9,-4.5 12.9,2.0 10.0,2.0", level=LG, thickness=0.12, top=GL + 0.02, category="外構")
cmd("arch.slab", name="アプローチ", points="7.5,-5 8.9,-5 8.9,-1.4 7.5,-1.4", level=LG, thickness=0.1, top=GL + 0.02, category="外構")
for k, p in {"S": (-3, -5, 7.5, -5), "S2": (8.9, -5, 13, -5), "E": (13, -5, 13, 11.5), "N": (-3, 11.5, 13, 11.5), "W": (-3, -5, -3, 11.5)}.items():
    wall(f"塀{k}", p, LG, "塀", 1.2, "塀")
for k, p in {"S": (10.2, 3.0, 12.9, 3.0), "E": (12.9, 3.0, 12.9, 5.7), "N": (10.2, 5.7, 12.9, 5.7), "W": (10.2, 3.0, 10.2, 5.7)}.items():
    wall(f"別棟物置{k}", p, LG, "木外壁", 2.4, "外壁")
cmd("arch.door", host="別棟物置S", offset=1.35, width=1.2, height=2.0, swing="両")
cmd("arch.roof", name="物置屋根(寄棟)", kind="Hip", level=LG, points="10.2,3.0 12.9,3.0 12.9,5.7 10.2,5.7", base=GL + 2.4, slope=0.35, eave=0.3, thickness=0.06)


# ---- 仕上げ ----
comment("仕上げ(室の床・天井、壁の内外)")
FIN = {
    "LDK": ("フローリング t12", "PB t9.5 + ビニルクロス"), "和室": ("畳 t55", "杉板 t9 天井"), "階段室": ("フローリング t12", "PB t9.5 + ビニルクロス"),
    "廊下 1F": ("フローリング t12", "PB t9.5 + ビニルクロス"), "玄関": ("磁器質タイル 300 角", "PB t9.5 + ビニルクロス"),
    "トイレ 1F": ("クッションフロア", "PB t9.5 + ビニルクロス"), "収納": ("合板下地", "PB t9.5 + ビニルクロス"),
    "洗面脱衣": ("クッションフロア", "PB t9.5 + ビニルクロス"), "浴室": ("ユニットバス床", "ユニットバス天井"),
    "主寝室": ("フローリング t12", "PB t9.5 + ビニルクロス"), "寝室2": ("フローリング t12", "PB t9.5 + ビニルクロス"),
    "寝室3": ("フローリング t12", "PB t9.5 + ビニルクロス"), "廊下 2F": ("フローリング t12", "PB t9.5 + ビニルクロス"),
    "トイレ 2F": ("クッションフロア", "PB t9.5 + ビニルクロス"), "納戸": ("合板下地", "PB t9.5 + ビニルクロス"), "ホール": ("フローリング t12", "PB t9.5 + ビニルクロス"),
}
for room, (fl, ce) in FIN.items():
    cmd("arch.finish", target=room, floor=fl, ceiling=ce)
for lv in ("1F", "2F"):
    for k in EXT:
        cmd("arch.finish", target=f"{lv}外壁{k}", outer="窯業系サイディング t16 + フッ素塗装", inner="PB t12.5 + ビニルクロス")
for k in INT1:
    cmd("arch.finish", target=f"1F内壁{k}", inner="PB t12.5 + ビニルクロス", outer="PB t12.5 + ビニルクロス")
for k in INT2:
    cmd("arch.finish", target=f"2F内壁{k}", inner="PB t12.5 + ビニルクロス", outer="PB t12.5 + ビニルクロス")

# ---- 木造軸組(柱・土台・梁・小屋組) ----
comment("軸組: 柱は壁の端点・交点と 1.82 m 以内の間隔、土台・胴差・桁は柱の間")


def nodes_of(segs):
    pts = set()
    segs = [tuple(map(float, g)) for g in segs]
    for a in segs:
        pts.add((a[0], a[1]))
        pts.add((a[2], a[3]))
        for b in segs:
            # 軸平行の線分どうしの交点
            if a is b:
                continue
            if a[1] == a[3] and b[0] == b[2] and min(a[0], a[2]) <= b[0] <= max(a[0], a[2]) and min(b[1], b[3]) <= a[1] <= max(b[1], b[3]):
                pts.add((b[0], a[1]))
    out_pts = set(pts)
    for a in segs:
        on = sorted(p for p in pts if (a[1] == a[3] == p[1] and min(a[0], a[2]) <= p[0] <= max(a[0], a[2])) or (a[0] == a[2] == p[0] and min(a[1], a[3]) <= p[1] <= max(a[1], a[3])))
        k = 0 if a[1] == a[3] else 1
        for p, q in zip(on, on[1:]):
            gap = q[k] - p[k]
            n = int(gap / 1.82 + 0.999)
            for i in range(1, n):
                m = list(p)
                m[k] += gap * i / n
                out_pts.add(tuple(m))
    return sorted(out_pts), segs


def pieces(segs, pts):
    res = []
    for a in segs:
        k = 0 if a[1] == a[3] else 1
        on = sorted((p for p in pts if (a[1] == a[3] == p[1] and min(a[0], a[2]) <= p[0] <= max(a[0], a[2])) or (a[0] == a[2] == p[0] and min(a[1], a[3]) <= p[1] <= max(a[1], a[3]))), key=lambda p: p[k])
        res += list(zip(on, on[1:]))
    return res


def col(x, y, z0, z1, name, sec, cat):
    cmd("struct.column", at=f"{r3(x)},{r3(y)}", z0=r3(z0), z1=r3(z1), name=name, section=sec, category=cat)


def beam(p, q, z, name, sec, cat):
    cmd("struct.beam", start=f"{r3(p[0])},{r3(p[1])},{r3(z)}", end=f"{r3(q[0])},{r3(q[1])},{r3(z)}", name=name, section=sec, category=cat)


def beam3(p, q, name, sec, cat):
    cmd("struct.beam", start=",".join(str(r3(v)) for v in p), end=",".join(str(r3(v)) for v in q), name=name, section=sec, category=cat)


SEC_C, SEC_T = "木-105×105", "木-120×120"
CORNERS = {(0.0, 0.0), (W, 0.0), (0.0, D), (W, D)}
pts1, segs1 = nodes_of(list(EXT.values()) + list(INT1.values()))
pts2, segs2 = nodes_of(list(EXT.values()) + list(INT2.values()))
ZB = Z2 - 0.27  # 梁の下端(胴差せい 270)
for p in pts1:
    if p in CORNERS:
        col(p[0], p[1], 0.0, ZR - 0.27, f"通し柱 {r3(p[0])},{r3(p[1])}", SEC_T, "通し柱")
    else:
        col(p[0], p[1], 0.0, ZB, f"1F管柱 {r3(p[0])},{r3(p[1])}", SEC_C, "管柱")
for p in pts2:
    if p not in CORNERS:
        col(p[0], p[1], Z2, ZR - 0.27, f"2F管柱 {r3(p[0])},{r3(p[1])}", SEC_C, "管柱")
comment("土台(基礎の上)")
for i, (p, q) in enumerate(pieces(segs1, pts1)):
    beam(p, q, -0.0525, f"土台 {i+1}", "木-105×105", "土台")
comment("2 階床梁: 胴差・大梁(柱の間)と小梁")
for i, (p, q) in enumerate(pieces(segs1, pts1)):
    beam(p, q, Z2 - 0.135, f"1F胴差・梁 {i+1}", "木-105×270", "胴差")
for i, (x, y0, y1) in enumerate([(1.82, 0, 4.55), (1.82, 4.55, 7.28), (3.64, 0, 4.55), (8.19, 0, 2.73), (8.19, 2.73, 5.46), (8.19, 5.46, 7.28), (5.46, 0, 4.55)]):
    long_ = abs(y1 - y0) > 4.0
    beam((x, y0), (x, y1), Z2 - (0.18 if long_ else 0.135), f"2階床小梁 {i+1}", "木-120×360" if long_ else "木-105×270", "床梁")
comment("小屋組: 桁・小屋梁・小屋束・棟木・母屋・垂木")
for i, (p, q) in enumerate(pieces(segs2, pts2)):
    if p[1] == q[1] and p[1] in (0.0, D, 3.64):
        beam(p, q, ZR - 0.105, f"桁 {i+1}", "木-105×210", "桁")
for xi, x in enumerate([0.0, 1.82, 3.64, 5.46, 7.28, 9.1]):
    for yi, (y0, y1) in enumerate([(0.0, 3.64), (3.64, 7.28)]):
        beam((x, y0), (x, y1), ZR + 0.105, f"小屋梁 {xi+1}-{yi+1}", "木-120×210", "小屋梁")


def zt(y):  # 屋根の上面の高さ(軒の出 0.5、勾配 0.4)
    return ZR + 0.4 * ((y + 0.5) if y <= D / 2 else (D + 0.5 - y))


OFF = 0.06 + 0.0525
for x in [0.0, 1.82, 3.64, 5.46, 7.28, 9.1]:
    for y, top_ in ((3.64, zt(3.64)), (1.82, zt(1.82)), (5.46, zt(5.46))):
        col(x, y, ZR + 0.21, top_ - OFF - 0.0525, f"小屋束 {r3(x)},{r3(y)}", SEC_C, "小屋束")
XB = [-0.5, 0.0, 1.82, 3.64, 5.46, 7.28, 9.1, 9.6]  # 棟木・母屋は小屋束の位置で継ぐ(両端は 0.5 m の持ち出し)
for i, y in enumerate([3.64, 1.82, 5.46]):
    for j, (xa, xb) in enumerate(zip(XB, XB[1:])):
        beam3((xa, y, zt(y) - OFF), (xb, y, zt(y) - OFF), f"棟木 {j+1}" if y == 3.64 else f"母屋 {i}-{j+1}", "木-105×105" if y == 3.64 else "木-105×135", "棟木" if y == 3.64 else "母屋")
for xi in range(11):
    x = 0.91 * xi
    beam3((x, -0.5, zt(-0.5) - OFF), (x, 3.64, zt(3.64) - OFF), f"垂木S {xi+1}", "木-45×105", "垂木")
    beam3((x, D + 0.5, zt(D + 0.5) - OFF), (x, 3.64, zt(3.64) - OFF), f"垂木N {xi+1}", "木-45×105", "垂木")

# ---- 構造計算(壁量・梁) ----
comment("耐力壁(壁倍率)、壁量計算、梁の検討")
cmd("struct.bracing", type="木外壁", level=L1, ratio=2.5, spec="構造用合板 t9 大壁(外壁面)")
cmd("struct.bracing", type="木外壁", level=L2, ratio=2.5, spec="構造用合板 t9 大壁(外壁面)")
cmd("struct.bracing", walls="1F内壁x5.46,1F内壁x7.28,1F内壁y4.55,1F内壁x3.64", ratio=2.0, spec="筋かい 45×90")
cmd("struct.bracing", walls="2F内壁x3.64,2F内壁x5.46,2F内壁y3.64a,2F内壁y3.64b", ratio=2.0, spec="筋かい 45×90")
cmd("struct.walls", roof="light", wind=50)
cmd("struct.timber")


# ---- 給排水・衛生器具・空調・換気(設備) ----
comment("衛生器具・空調機器")


def fx(kind, x, y, level, name, rot=0, z=None, system=None):
    a = dict(kind=kind, x=x, y=y, level=level, name=name, rot=rot)
    if z is not None:
        a["z"] = z
    if system:
        a["system"] = system
    cmd("mep.fixture", **a)


fx("kitchen", 1.8, 4.15, L1, "キッチン", rot=0, system="給水")
fx("toilet", 8.6, 3.5, L1, "便器 1F", rot=90, system="給水")
fx("bath", 8.2, 6.4, L1, "ユニットバス", system="給水")
fx("basin", 6.4, 6.9, L1, "洗面台 1F", system="給水")
fx("washer", 5.9, 6.3, L1, "洗濯機", system="給水")
fx("toilet", 6.8, 0.6, L2, "便器 2F", rot=90, system="給水")
fx("heater", 9.8, 6.9, LG, "給湯器(ヒートポンプ貯湯)", z=0.0, system="給湯")
fx("aircon", 0.2, 2.3, L1, "エアコン LDK", rot=90, z=2.0)
fx("aircon", 0.2, 1.2, L2, "エアコン 主寝室", rot=90, z=2.0)
fx("aircon", 0.2, 5.4, L2, "エアコン 寝室2", rot=90, z=2.0)
fx("aircon", 8.9, 5.4, L2, "エアコン 寝室3", rot=90, z=2.0)
fx("outdoor", -0.8, 2.0, LG, "室外機 1", rot=90, z=0.0)
fx("outdoor", -0.8, 5.4, LG, "室外機 2", rot=90, z=0.0)
fx("outdoor", 9.9, 5.4, LG, "室外機 3", rot=90, z=0.0)
fx("hex", 8.2, 0.9, L2, "全熱交換換気ユニット HEX-1", z=1.95)

comment("給水・給湯・排水(配管)。z は管の中心。床下(基礎の内側)に配管し、立ち上がりの足元で器具につなぐ")


def pipe(sys, d, p, q, name):
    cmd("mep.pipe", system=sys, diameter=d, start=",".join(str(v) for v in p), end=",".join(str(v) for v in q), name=name)


ZW, ZD = -0.25, -0.45
# 給水
pipe("給水", 20, (9.75, 3.64, ZW), (1.8, 3.64, ZW), "給水 主管")
for nm, (x, y, ztop) in {"便器 1F": (8.6, 3.5, 0.35), "キッチン": (1.8, 4.0, 0.55)}.items():
    pipe("給水", 13, (x, 3.64, ZW), (x, y, ZW), f"給水 {nm} 横")
    pipe("給水", 13, (x, y, ZW), (x, y, ztop), f"給水 {nm} 立上り")
pipe("給水", 20, (8.2, 3.64, ZW), (8.2, 6.0, ZW), "給水 浴室・洗面 横")
pipe("給水", 13, (8.2, 6.0, ZW), (8.2, 6.0, 0.5), "給水 浴室 立上り")
pipe("給水", 20, (8.2, 6.0, ZW), (6.2, 6.0, ZW), "給水 洗面 横")
pipe("給水", 13, (6.2, 6.0, ZW), (6.2, 6.7, ZW), "給水 洗面台 横")
pipe("給水", 13, (6.2, 6.7, ZW), (6.2, 6.7, 0.5), "給水 洗面台 立上り")
pipe("給水", 13, (5.9, 6.0, ZW), (5.9, 6.0, 1.1), "給水 洗濯機 立上り")
pipe("給水", 20, (7.0, 3.64, ZW), (7.0, 1.5, ZW), "給水 2F 横")
pipe("給水", 13, (7.0, 1.5, ZW), (7.0, 1.5, 3.2), "給水 2F 立上り")
# 給湯
pipe("給湯", 15, (9.75, 6.9, ZW), (8.4, 6.9, ZW), "給湯 主管")
pipe("給湯", 13, (8.4, 6.9, ZW), (8.4, 6.9, 0.5), "給湯 浴室 立上り")
pipe("給湯", 15, (8.4, 6.9, ZW), (6.6, 6.9, ZW), "給湯 洗面 横")
pipe("給湯", 13, (6.6, 6.9, ZW), (6.6, 6.9, 0.5), "給湯 洗面台 立上り")
pipe("給湯", 15, (6.6, 6.9, ZW), (6.6, 5.0, ZW), "給湯 キッチン 横 1")
pipe("給湯", 15, (6.6, 5.0, ZW), (2.0, 5.0, ZW), "給湯 キッチン 横 2")
pipe("給湯", 15, (2.0, 5.0, ZW), (2.0, 4.0, ZW), "給湯 キッチン 横 3")
pipe("給湯", 13, (2.0, 4.0, ZW), (2.0, 4.0, 0.55), "給湯 キッチン 立上り")
# 排水
pipe("排水", 100, (8.6, 3.5, ZD), (9.8, 3.5, ZD), "排水 汚水 1F")
pipe("排水", 75, (1.8, 4.0, ZD), (1.8, 3.2, ZD), "排水 キッチン 縦")
pipe("排水", 75, (1.8, 3.2, ZD), (9.8, 3.2, ZD), "排水 キッチン 横")
pipe("排水", 75, (8.2, 6.4, ZD), (9.8, 6.4, ZD), "排水 浴室")
pipe("排水", 75, (6.4, 6.4, ZD), (8.2, 6.4, ZD), "排水 洗面・洗濯機")
pipe("排水", 100, (7.0, 1.2, ZD), (7.0, 1.2, 2.6), "排水 汚水 2F 立管")
pipe("排水", 100, (7.0, 1.2, ZD), (9.8, 1.2, ZD), "排水 汚水 2F 横")
# 冷媒管
for nm, a, b in [("LDK", (0.3, 2.3, 2.0), (-0.8, 2.3, 0.6)), ("主寝室", (0.3, 1.2, 5.0), (-0.8, 1.2, 0.6)), ("寝室2", (0.3, 5.4, 5.0), (-0.8, 5.4, 0.6)), ("寝室3", (8.8, 5.4, 5.0), (9.9, 5.4, 0.6))]:
    pipe("冷媒", 10, a, (b[0], a[1], a[2]), f"冷媒管 {nm} 横")
    pipe("冷媒", 10, (b[0], a[1], a[2]), b if nm != "主寝室" else (b[0], a[1], b[2]), f"冷媒管 {nm} 縦")

comment("換気: 給気 SA-1(全熱交換ユニット → 各室)と排気 EX-1(水回り)")
cmd("mep.terminal", role="fan", system="SA-1", flow=300, x=8.2, y=0.9, z=5.15, name="HEX-1 給気ファン", esp=60)
for a, b in [((8.2, 0.9), (6.4, 0.9)), ((6.4, 0.9), (6.4, 2.7)), ((6.4, 2.7), (4.5, 2.7)), ((4.5, 2.7), (1.8, 2.7)), ((4.5, 2.7), (4.5, 4.9)), ((4.5, 4.9), (1.8, 4.9)), ((6.4, 2.7), (6.4, 5.4))]:
    cmd("mep.duct", system="SA-1", diameter=150, start=f"{a[0]},{a[1]},5.15", end=f"{b[0]},{b[1]},5.15")
for nm, (x, y) in {"トイレ2F": (6.4, 0.9), "ホール": (6.4, 2.7), "廊下2F": (4.5, 2.7), "主寝室": (1.8, 2.7), "寝室2": (1.8, 4.9), "寝室3": (6.4, 5.4)}.items():
    cmd("mep.terminal", role="supply", system="SA-1", flow=50, x=x, y=y, z=5.15, name=f"給気口 {nm}")
cmd("mep.terminal", role="fan", system="EX-1", flow=120, x=6.4, y=6.4, z=2.5, name="換気扇 1F(排気)", esp=40)
for a, b in [((6.4, 6.4), (8.2, 6.4)), ((8.2, 6.4), (8.2, 3.6))]:
    cmd("mep.duct", system="EX-1", diameter=100, start=f"{a[0]},{a[1]},2.5", end=f"{b[0]},{b[1]},2.5")
for nm, (x, y) in {"浴室": (8.2, 6.4), "トイレ1F": (8.2, 3.6)}.items():
    cmd("mep.terminal", role="exhaust", system="EX-1", flow=50, x=x, y=y, z=2.5, name=f"排気口 {nm}")
cmd("mep.size", system="SA-1", shape="round")
cmd("mep.size", system="EX-1", shape="round")
cmd("mep.pressure")
cmd("mep.load", t_out=35, t_in=26, u_wall=0.87, u_roof=0.5, use_factor=0.3, light=10, ach=0.5, supply_dt=10)
cmd("mep.clash", tol_mm=5)

# ---- 電気(分電盤・回路・コンセント・照明・スイッチ・幹線) ----
comment("電気: 分電盤(玄関脇の廊下)、分岐回路、コンセント・照明・スイッチ、引込と幹線")
cmd("el.device", kind="panel", x=7.1, y=0.8, level=L1, name="分電盤 1", rot=90)


def dev(kind, x, y, level, circuit, name=None, watt=None, volt=100, z=None, rot=0):
    a = dict(kind=kind, x=x, y=y, level=level, circuit=circuit, rot=rot, volt=volt)
    if name:
        a["name"] = name
    if watt is not None:
        a["watt"] = watt
    if z is not None:
        a["z"] = z
    cmd("el.device", **a)


LIGHTS1 = [(1.4, 1.0), (4.0, 1.0), (1.4, 3.4), (4.0, 3.4)]
for i, (x, y) in enumerate(LIGHTS1):
    dev("light", x, y, L1, "L1", f"照明 LDK {i+1}", 40)
for nm, (x, y), c in [("和室", (1.8, 5.9), "L2"), ("階段室", (4.2, 5.9), "L2"), ("廊下1F-a", (6.4, 1.2), "L2"), ("廊下1F-b", (6.4, 3.8), "L2"), ("玄関", (8.2, 1.3), "L2"), ("トイレ1F", (8.2, 3.6), "L2"), ("収納", (8.2, 5.0), "L2"), ("洗面", (6.4, 6.4), "L2"), ("浴室", (8.2, 6.4), "L2")]:
    dev("light", x, y, L1, c, f"照明 {nm}", 20)
for nm, (x, y), c in [("主寝室", (1.8, 1.8), "L3"), ("寝室2", (1.8, 5.4), "L3"), ("寝室3", (7.3, 5.4), "L3"), ("廊下2F", (4.5, 3.6), "L3"), ("トイレ2F", (6.4, 0.9), "L3"), ("納戸", (8.2, 0.9), "L3"), ("ホール", (7.3, 2.7), "L3")]:
    dev("light", x, y, L2, c, f"照明 {nm}", 30)
dev("light", 1.8, -1.0, L2, "L3", "照明 バルコニー", 20)
OUT1 = [("LDK", (0.2, 1.0), "C1"), ("LDK", (0.2, 3.5), "C1"), ("LDK", (2.5, 0.2), "C1"), ("LDK", (5.3, 1.5), "C1"), ("LDK", (5.3, 3.5), "C1"), ("LDK", (3.8, 4.4), "C1"),
        ("キッチン", (0.6, 4.4), "C2"), ("キッチン", (1.4, 4.4), "C2"), ("キッチン", (2.6, 4.4), "C2"),
        ("和室", (0.2, 5.5), "C3"), ("和室", (3.5, 6.5), "C3"), ("廊下1F", (5.6, 2.0), "C3"), ("階段室", (3.8, 5.0), "C3"), ("玄関", (8.9, 0.8), "C3"),
        ("洗面", (6.0, 7.2), "C4"), ("洗面", (6.8, 7.2), "C4"), ("洗濯機", (5.6, 6.6), "C4"), ("トイレ1F", (8.9, 3.4), "C4")]
OUT2 = [("主寝室", (0.2, 1.0), "C5"), ("主寝室", (0.2, 2.8), "C5"), ("主寝室", (3.4, 1.8), "C5"), ("寝室2", (0.2, 4.5), "C5"), ("寝室2", (0.2, 6.5), "C5"), ("寝室2", (3.4, 5.4), "C5"),
        ("寝室3", (8.9, 4.5), "C6"), ("寝室3", (8.9, 6.5), "C6"), ("寝室3", (5.6, 5.4), "C6"), ("廊下2F", (3.8, 3.0), "C6"), ("納戸", (8.9, 1.2), "C6"), ("ホール", (5.6, 2.7), "C6"), ("トイレ2F", (5.6, 1.2), "C6")]
for i, (r, (x, y), c) in enumerate(OUT1):
    dev("outlet", x, y, L1, c, f"コンセント {r} {i+1}", 200, z=1.1 if r in ("キッチン", "トイレ1F") else None)
for i, (r, (x, y), c) in enumerate(OUT2):
    dev("outlet", x, y, L2, c, f"コンセント {r} {i+1}", 200)
dev("outlet", 0.3, 2.9, L1, "AC1", "エアコン用 LDK", 2200, 200, z=2.0)
dev("outlet", 0.3, 1.7, L2, "AC2", "エアコン用 主寝室", 1000, 100, z=2.0)
dev("outlet", 0.3, 5.9, L2, "AC3", "エアコン用 寝室2", 1000, 100, z=2.0)
dev("outlet", 8.8, 5.9, L2, "AC4", "エアコン用 寝室3", 1000, 100, z=2.0)
dev("outlet", 2.0, 4.4, L1, "IH1", "IH クッキングヒーター", 5800, 200, z=1.0)
dev("outlet", 9.8, 6.6, LG, "HP1", "給湯器 電源", 1500, 200, z=0.5)
dev("outlet", 8.2, 0.5, L2, "V1", "換気ユニット電源", 60, 100, z=2.0)
for nm, (x, y), lv, c in [("玄関", (7.5, 0.4), L1, "L2"), ("LDK", (5.3, 4.3), L1, "L1"), ("廊下1F", (5.6, 3.0), L1, "L2"), ("和室", (3.4, 4.7), L1, "L2"), ("階段室", (3.8, 4.7), L1, "L2"), ("洗面", (5.6, 6.0), L1, "L2"),
                           ("浴室", (7.1, 6.1), L1, "L2"), ("トイレ1F", (8.8, 2.9), L1, "L2"), ("主寝室", (3.4, 3.4), L2, "L3"), ("寝室2", (3.4, 3.9), L2, "L3"), ("寝室3", (5.6, 3.9), L2, "L3"), ("廊下2F", (3.8, 3.4), L2, "L3"), ("トイレ2F", (5.6, 1.5), L2, "L3"), ("ホール", (5.6, 3.4), L2, "L3")]:
    dev("switch", x, y, lv, c, f"スイッチ {nm}", 0)
cmd("el.board", panel="分電盤 1", service_length=9)
cmd("el.sld")


# ---- 積算(数量拾いと内訳つき概算) ----
comment("積算: 数量拾い → 単価を適用(内訳は工種ごと)")
cmd("qto.rules", path="examples/house/qto_rules.json")
cmd("qto.take")
cmd("qto.price", overhead=0.12)

# ---- 施工(4D 工程) ----
comment("4D 工程: 地業 → 基礎配筋 → 基礎 → 建方 → 屋根 → 外壁 → 内外装 → 設備 → 外構")
cmd("con.4d", csv="examples/house/schedule.csv")
cmd("con.clash", tol_mm=20, exclude="Column-Beam,Column-Wall,Beam-Wall,Column-Brace,Beam-Brace,Beam-Beam,Wall-Wall,Column-Column,Roof-Beam,Roof-Wall,Slab-Wall,Slab-Column,Slab-Beam,Pipe-Wall,Duct-Wall,Equipment-Wall,Roof-Column,Slab-Slab,Slab-Pipe,Slab-Equipment,Duct-Duct,Pipe-Pipe,Duct-Equipment,Equipment-Duct")

# ---- 日影・環境 ----
comment("環境: 敷地・日影(冬至)・天空率・日射・省エネの入力値")
cmd("env.shadow", lat=35.68, lon=139.77, zone="第一種中高層住居専用地域", boundary="-3,-5,13,11.5", hour=12)
cmd("env.isochrone")
cmd("env.solar", tilt=30, clearness=0.6)
cmd("env.energy", u_wall=0.87, u_roof=0.5, light=8)

# ---- 図面・IFC・保存 ----
comment("図面一式(平面・立面・断面・矩計・展開・建具表・基礎伏図・軸組図・設備図)、IFC、.dai の書き出し。出力先は $DATA(既定は target/example-data)")
cmd("io.drawings", dir="$DATA/house/drawings", scale=100, formats="svg,dxf,pdf")
cmd("io.ifc", path="$DATA/house/house.ifc")
cmd("core.saveas", path="$DATA/house/house.dai")

if __name__ == "__main__":
    pass

sys.stdout.write("\n".join(out) + "\n")
