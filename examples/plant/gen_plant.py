#!/usr/bin/env python3
"""蒸留ユニットの台本 plant.txt を作る。`python3 examples/plant/gen_plant.py > examples/plant/plant.txt`(標準ライブラリだけ、座標は m)"""
import json
import math
import sys

ops_groups = []  # (見出し, ops)
cur = []


def emit(op):
    cur.append(op)


def flush(title):
    global cur
    ops_groups.append((title, cur))
    cur = []


OD = [(15, 21.7), (20, 27.2), (25, 34.0), (32, 42.7), (40, 48.6), (50, 60.5), (65, 76.3), (80, 89.1), (100, 114.3),
      (125, 139.8), (150, 165.2), (200, 216.3), (250, 267.4), (300, 318.5), (350, 355.6), (400, 406.4), (500, 508.0)]


def od(dn):
    for a, b in OD:
        if a >= dn:
            return b / 1e3
    return dn * 1.04 / 1e3


def add(a, b):
    return [a[i] + b[i] for i in range(3)]


def mul(a, s):
    return [a[i] * s for i in range(3)]


def unit(a):
    l = math.sqrt(sum(x * x for x in a)) or 1.0
    return [x / l for x in a]


# ---------------------------------------------------------------- 鉄骨
def steel(k, sec, a, b, mark, dead=0, live=0, roll=0):
    o = {"op": "steel", "k": k, "sec": sec, "a": a, "b": b, "mark": mark}
    if dead or live:
        o["dead"], o["live"] = dead, live
    if roll:
        o["roll"] = roll
    emit(o)


LEVELS = [("GL", 0.0), ("2FL", 4.5), ("3FL", 9.0), ("4FL", 13.5), ("RF", 18.0)]
XS = [0.0, 6.0, 12.0, 18.0]
YS = [0.0, 6.0, 12.0]
C1, C2 = "H-400×400×13×21", "H-350×350×12×19"
G1, G2, B1 = "H-500×200", "H-400×200", "H-300×150"
BR = "○-216.3×6.0"


def structure():
    for i, x in enumerate(XS):
        for j, y in enumerate(YS):
            for s in range(4):
                z0, z1 = LEVELS[s][1], LEVELS[s + 1][1]
                steel("col", C1 if s < 2 else C2, [x, y, z0], [x, y, z1], "C1" if s < 2 else "C2")
    for s in range(1, 5):
        z = LEVELS[s][1]
        for y in YS:
            xs = [0.0, 3.0, 6.0, 9.0, 12.0, 15.0, 18.0]
            for a, b in zip(xs, xs[1:]):
                steel("beam", G1, [a, y, z], [b, y, z], "G1", dead=5000, live=8000)
        for x in XS:
            for a, b in zip(YS, YS[1:]):
                steel("beam", G2, [x, a, z], [x, b, z], "G2", dead=4000, live=6000)
        for x in (3.0, 9.0, 15.0):
            for a, b in zip(YS, YS[1:]):
                steel("beam", B1, [x, a, z], [x, b, z], "B1", dead=2500, live=4500)
    for s in range(4):
        z0, z1 = LEVELS[s][1], LEVELS[s + 1][1]
        for y in (0.0, 12.0):
            for xa, xb in ((0.0, 6.0), (12.0, 18.0)):
                steel("brace", BR, [xa, y, z0], [xb, y, z1], "BR1")
                steel("brace", BR, [xb, y, z0], [xa, y, z1], "BR1")
    flush("鉄骨架構 ST-1")


# パイプラック PR-1(y -15〜-11、2 段で梁天端 5.0 と 7.0)
RACK_Y = (-15.0, -11.0)
RACK_X = [-12.0 + 6.0 * i for i in range(10)]  # -12..42
T1, T2 = 5.0, 7.0  # 梁天端
RC = "□-250×250×9"
RB = "H-250×125"


def rack():
    top = 7.2
    for x in RACK_X:
        for y in RACK_Y:
            zs = [0.0, T1 - 0.125, T2 - 0.125, top]
            for z0, z1 in zip(zs, zs[1:]):
                steel("col", RC, [x, y, z0], [x, y, z1], "RC1")
        for z in (T1, T2):
            steel("beam", RB, [x, RACK_Y[0], z - 0.125], [x, RACK_Y[1], z - 0.125], "RB1", dead=2500, live=1500)
    for y in RACK_Y:
        for z in (T1, T2):
            for a, b in zip(RACK_X, RACK_X[1:]):
                steel("beam", RB, [a, y, z - 0.125], [b, y, z - 0.125], "RB2", dead=1500, live=1500)
    for (a, b) in zip(RACK_X[:-1:3], RACK_X[3::3]):
        for z0, z1 in ((0.0, T2 - 0.125),):
            steel("brace", BR, [a, RACK_Y[0], z0], [b, RACK_Y[0], z1], "BR2")
            steel("brace", BR, [b, RACK_Y[0], z0], [a, RACK_Y[0], z1], "BR2")
    flush("パイプラック PR-1")


# ---------------------------------------------------------------- 床・階段・梯子・手摺
def floors():
    for s in range(1, 5):
        z = LEVELS[s][1]
        for i in range(3):
            for j in range(2):
                x0, x1, y0, y1 = XS[i], XS[i + 1], YS[j], YS[j + 1]
                # 開口: 階段(3FL 以上は梯子、2FL の階段)・機器の吊り出し
                emit({"op": "slab", "name": f"グレーチング {LEVELS[s][0]}-{i + 1}{j + 1}",
                      "poly": [[x0 + 0.05, y0 + 0.05], [x1 - 0.05, y0 + 0.05], [x1 - 0.05, y1 - 0.05], [x0 + 0.05, y1 - 0.05]],
                      "z": z + 0.06, "t": 0.05, "cls": "grating", "tag": f"GR-{LEVELS[s][0]}"})
    flush("グレーチング床")


def access():
    # 外周の手摺(各階)
    for s in range(1, 5):
        z = LEVELS[s][1] + 0.06
        emit({"op": "rail", "name": f"HR-{LEVELS[s][0]}", "pts": [[0, 0], [18, 0], [18, 12], [0, 12]], "z": z})
    # 階段(南外側、2 本の折り返しを 2 段ずつ)
    for s in range(4):
        z0 = LEVELS[s][1]
        emit({"op": "stair", "name": f"ST-{LEVELS[s][0]}-{LEVELS[s + 1][0]}", "a": [19.2, 1.0 + 0.0, z0], "dir": [0, 1], "rise": 4.5, "w": 1.0})
    # 梯子(RF への)と点検用
    emit({"op": "ladder", "name": "LD-RF", "a": [-0.6, 6.0, 13.5], "dir": [1, 0], "h": 4.5, "cage": True})
    emit({"op": "ladder", "name": "LD-PR", "a": [-12.6, -13.0, 0.0], "dir": [1, 0], "h": 5.0, "cage": True})
    for s in range(1, 5):
        z = LEVELS[s][1] + 0.06
        emit({"op": "slab", "name": f"階段踊り場 {LEVELS[s][0]}", "poly": [[18.0, 6.5], [20.4, 6.5], [20.4, 8.4], [18.0, 8.4]], "z": z, "t": 0.05,
              "cls": "grating", "tag": f"LD-{LEVELS[s][0]}"})
    flush("階段・梯子・手摺")


# ---------------------------------------------------------------- 機器
EQ = {}  # tag -> info dict
NOZ = {}  # "TAG.Nx" -> (end pos, dir)
PID = {}


def vnoz(tag, typ, c, d, tl, sup, ax, n):
    """ノズル先端と向き(Rust の vessel と同じ式)"""
    proj = n.get("proj", 0.0) or (0.35 + od(n["dn"]))
    rad = math.radians(n.get("ang", 0.0))
    hh = 0.0 if typ == "tank" else d * 0.25
    vertical = typ in ("column", "reactor", "tank", "vdrum")
    if vertical:
        z0 = c[2] + sup
        k = n.get("k", "side")
        if k == "top":
            top = z0 + tl + hh * 0.9 + (0.45 if typ == "tank" else 0.0)
            o, dr = [c[0] + n.get("rr", 0) * math.cos(rad), c[1] + n.get("rr", 0) * math.sin(rad), top], [0, 0, 1]
        elif k == "skirt":
            dr = [math.cos(rad), math.sin(rad), 0]
            o = [c[0] + dr[0] * d / 2, c[1] + dr[1] * d / 2, c[2] + n["s"]]
        else:
            dr = [math.cos(rad), math.sin(rad), 0]
            o = [c[0] + dr[0] * d / 2, c[1] + dr[1] * d / 2, z0 + n["s"]]
    else:
        u, p = ([0, 1, 0], [-1, 0, 0]) if ax == "y" else ([1, 0, 0], [0, 1, 0])
        za = c[2] + sup + d / 2
        ct = [c[0], c[1], za]
        dr = add(mul([0, 0, 1], math.cos(rad)), mul(p, math.sin(rad)))
        o = add(add(ct, mul(u, n["s"] - tl / 2)), mul(dr, d / 2))
    return add(o, mul(dr, proj)), dr


def vessel(tag, typ, c, d, tl, sup, ax, nozzles, attrs, pid):
    emit({"op": "vessel", "tag": tag, "typ": typ, "c": c, "d": d, "tl": tl, "sup": sup, "ax": ax,
          "attrs": attrs, "nozzles": nozzles, "pid": pid})
    for n in nozzles:
        NOZ[f"{tag}.{n['m']}"] = vnoz(tag, typ, c, d, tl, sup, ax, n)


def pnoz(tag, c, rot, size, n):
    """ポンプ・圧縮機のノズル(Rust の equip と同じ式)"""
    proj = n.get("proj", 0.0) or (0.35 + od(n["dn"]))
    r = math.radians(rot)
    ax = [math.cos(r), math.sin(r), 0]
    pp = [-math.sin(r), math.cos(r), 0]
    l, w, h = size

    def at(u, v, z):
        return [c[0] + ax[0] * u + pp[0] * v, c[1] + ax[1] * u + pp[1] * v, c[2] + z]
    if n.get("k") == "top":
        o, dr = at(n["s"], n.get("rr", 0), h * 0.9), [0, 0, 1]
    else:
        a = math.radians(n.get("ang", 0))
        dl = [math.cos(a), math.sin(a)]
        dw = [ax[0] * dl[0] + pp[0] * dl[1], ax[1] * dl[0] + pp[1] * dl[1], 0]
        b = at(n["s"], n.get("rr", 0), 0.25 + h * 0.4)
        o, dr = [b[0] + dw[0] * w * 0.35, b[1] + dw[1] * w * 0.35, b[2]], dw
    return add(o, mul(dr, proj)), dr


PUMP_SIZE = {"pump-37kw": [2.5, 0.95, 1.05], "pump-11kw": [1.9, 0.75, 0.9], "pump-75kw": [3.0, 1.1, 1.2],
             "compressor-132kw": [4.2, 2.4, 2.2]}


def equip(tag, cat, c, rot, nozzles, attrs, pid):
    emit({"op": "equip", "tag": tag, "catalog": cat, "c": c, "rot": rot, "attrs": attrs, "nozzles": nozzles, "pid": pid})
    for n in nozzles:
        NOZ[f"{tag}.{n['m']}"] = pnoz(tag, c, rot, PUMP_SIZE[cat], n)


def equipment():
    # 蒸留塔 C-101
    vessel("C-101", "column", [-3.5, 6.0, 0.0], 2.4, 27.0, 3.0, "z", [
        {"m": "N1", "dn": 150, "r": "150", "svc": "フィード", "ang": 270, "s": 13.0},
        {"m": "N2", "dn": 400, "r": "150", "svc": "塔頂蒸気", "k": "top", "rr": 0.0},
        {"m": "N3", "dn": 80, "r": "150", "svc": "還流", "ang": 250, "s": 22.5},
        {"m": "N4", "dn": 300, "r": "150", "svc": "リボイラ抜出", "ang": 270, "s": 0.8},
        {"m": "N5", "dn": 300, "r": "150", "svc": "リボイラ戻り", "ang": 295, "s": 2.4},
        {"m": "N6", "dn": 200, "r": "150", "svc": "缶出", "k": "skirt", "ang": 180, "s": 1.2},
        {"m": "N7", "dn": 50, "r": "150", "svc": "N2 パージ", "k": "top", "ang": 90, "rr": 0.8},
        {"m": "M1", "dn": 500, "r": "150", "svc": "マンホール", "ang": 90, "s": 6.0},
        {"m": "M2", "dn": 500, "r": "150", "svc": "マンホール", "ang": 90, "s": 20.0},
        {"m": "N8", "dn": 50, "r": "150", "svc": "PT", "ang": 60, "s": 25.0},
        {"m": "N9", "dn": 50, "r": "150", "svc": "TT", "ang": 90, "s": 10.0},
        {"m": "N10", "dn": 50, "r": "150", "svc": "LT 上", "ang": 120, "s": 2.5},
        {"m": "N11", "dn": 50, "r": "150", "svc": "LT 下", "ang": 120, "s": 0.4},
    ], {"svc": "蒸留(ベンゼン/トルエン系)", "dp": "0.45 MPaG / 210℃", "mat": "SM490A+SUS316L clad", "kg": "62000"}, [150, 60])
    # 蒸留塔の周りのプラットフォームと梯子(塔の外面に付く)
    for z, n in ((9.0, "PL-C101-1"), (16.0, "PL-C101-2"), (24.0, "PL-C101-3")):
        emit({"op": "slab", "name": f"{n} グレーチング", "poly": [[-5.6, 4.6], [-1.4, 4.6], [-1.4, 7.4], [-5.6, 7.4]], "z": z, "t": 0.05,
              "cls": "grating", "tag": n})
        emit({"op": "rail", "name": f"HR-{n}", "pts": [[-5.6, 4.6], [-5.6, 7.4], [-1.4, 7.4], [-1.4, 4.6]], "z": z, "open": True})
    emit({"op": "ladder", "name": "LD-C101", "a": [-3.5, 7.35, 0.0], "dir": [0, -1], "h": 24.0, "cage": True})
    # 架構とのブリッジ(3FL・4FL)
    for z in (9.0, 13.5):
        emit({"op": "slab", "name": f"ブリッジ {z}", "poly": [[-1.4, 5.0], [0.0, 5.0], [0.0, 7.0], [-1.4, 7.0]], "z": z + 0.06, "t": 0.05,
              "cls": "grating", "tag": "BR-C101"})
    # リボイラ E-103 / フィード予熱器 E-101 / 缶出冷却器 E-104(横型)
    vessel("E-103", "hx", [-4.0, -4.5, 0.0], 1.3, 5.0, 0.9, "x", [
        {"m": "N1", "dn": 300, "svc": "胴側入口", "ang": 0, "s": 0.7},
        {"m": "N2", "dn": 300, "svc": "胴側出口", "ang": 0, "s": 4.3},
        {"m": "N3", "dn": 100, "svc": "蒸気入口", "ang": -90, "s": 0.6},
        {"m": "N4", "dn": 50, "svc": "凝縮水出口", "ang": -90, "s": 4.4},
    ], {"svc": "リボイラ(蒸気加熱)", "dp": "0.60 MPaG / 230℃", "mat": "SUS316L", "kg": "5200"}, [215, 20])
    vessel("E-101", "hx", [8.0, -4.5, 0.0], 0.9, 4.5, 0.8, "x", [
        {"m": "N1", "dn": 150, "svc": "胴側入口", "ang": 0, "s": 0.6},
        {"m": "N2", "dn": 150, "svc": "胴側出口", "ang": 0, "s": 3.9},
        {"m": "N3", "dn": 100, "svc": "管側入口", "ang": -90, "s": 0.5},
        {"m": "N4", "dn": 100, "svc": "管側出口", "ang": -90, "s": 4.0},
    ], {"svc": "フィード予熱", "dp": "0.60 MPaG / 200℃", "mat": "SUS304", "kg": "3100"}, [-150, 60])
    vessel("E-104", "hx", [27.0, -4.5, 0.0], 0.7, 3.5, 0.7, "x", [
        {"m": "N1", "dn": 150, "svc": "胴側入口", "ang": 0, "s": 1.0},
        {"m": "N2", "dn": 150, "svc": "胴側出口", "ang": 0, "s": 3.0},
        {"m": "N3", "dn": 80, "svc": "冷却水入口", "ang": -90, "s": 0.4},
        {"m": "N4", "dn": 80, "svc": "冷却水出口", "ang": -90, "s": 3.1},
    ], {"svc": "缶出冷却", "dp": "0.60 MPaG / 200℃", "mat": "SUS304", "kg": "1800"}, [140, -90])
    # 塔頂コンデンサ E-102(RF 上)と還流ドラム D-101(3FL)
    vessel("E-102", "hx", [9.0, 3.0, 18.06], 1.2, 6.0, 0.8, "x", [
        {"m": "N1", "dn": 400, "svc": "蒸気入口", "ang": 0, "s": 0.8},
        {"m": "N2", "dn": 200, "svc": "凝縮液出口", "ang": 90, "s": 5.2},
        {"m": "N3", "dn": 200, "svc": "冷却水入口", "ang": -90, "s": 0.9},
        {"m": "N4", "dn": 200, "svc": "冷却水出口", "ang": -90, "s": 5.1},
    ], {"svc": "塔頂コンデンサ", "dp": "0.45 MPaG / 180℃", "mat": "SUS316L", "kg": "9800"}, [30, 130])
    vessel("D-101", "hdrum", [9.0, 6.0, 9.06], 1.6, 5.0, 0.5, "y", [
        {"m": "N1", "dn": 200, "svc": "凝縮液入口", "ang": 0, "s": 0.8},
        {"m": "N2", "dn": 150, "svc": "還流・製品出口", "ang": 90, "s": 4.5},
        {"m": "N3", "dn": 50, "svc": "ベント", "ang": 0, "s": 2.5},
        {"m": "N4", "dn": 50, "svc": "LT 下", "ang": -90, "s": 1.0},
        {"m": "N5", "dn": 50, "svc": "LT 上", "ang": -90, "s": 4.0},
        {"m": "M1", "dn": 500, "svc": "マンホール", "ang": 0, "s": 3.8},
    ], {"svc": "還流ドラム", "dp": "0.45 MPaG / 120℃", "mat": "SM490A", "kg": "6400"}, [30, 60])
    # ポンプ
    for tag, c, pid in (("P-101A", [14.0, -3.5, 0.0], [60, 20]), ("P-101B", [14.0, -6.5, 0.0], [60, -10])):
        equip(tag, "pump-37kw", c, 0, [
            {"m": "N1", "dn": 100, "svc": "吸込", "k": "top", "s": -0.7, "rr": 0.0},
            {"m": "N2", "dn": 80, "svc": "吐出", "k": "top", "s": 0.5, "rr": 0.0}],
            {"svc": "還流・製品ポンプ", "dp": "1.2 MPaG / 120℃", "mat": "SUS316"}, pid)
    for tag, c, pid in (("P-102A", [-10.5, -3.5, 0.0], [-170, -20]), ("P-102B", [-10.5, -6.5, 0.0], [-170, -50])):
        equip(tag, "pump-37kw", c, 180, [
            {"m": "N1", "dn": 200, "svc": "吸込", "k": "top", "s": -0.7, "rr": 0.0, "proj": 0.6},
            {"m": "N2", "dn": 150, "svc": "吐出", "k": "top", "s": 0.5, "rr": 0.0}],
            {"svc": "缶出ポンプ", "dp": "1.0 MPaG / 210℃", "mat": "SUS316"}, pid)
    # 反応器 R-101 と攪拌機
    vessel("R-101", "reactor", [34.0, 3.0, 0.0], 2.2, 5.5, 2.0, "z", [
        {"m": "N1", "dn": 100, "svc": "原料入口", "k": "top", "ang": 0, "rr": 0.9},
        {"m": "N2", "dn": 150, "svc": "反応液出口", "ang": 270, "s": 0.4},
        {"m": "N3", "dn": 80, "svc": "N2 パージ", "k": "top", "ang": 180, "rr": 0.8},
        {"m": "M1", "dn": 500, "svc": "マンホール", "ang": 90, "s": 3.5},
    ], {"svc": "反応器(攪拌槽)", "dp": "0.60 MPaG / 220℃", "mat": "SUS316L", "kg": "24000"}, [-210, 60])
    emit({"op": "cyl", "name": "攪拌軸 R-101", "cls": "agitator", "tag": "R-101", "a": [34.0, 3.0, 2.2], "b": [34.0, 3.0, 9.6], "d": 0.12, "cat": "反応器"})
    emit({"op": "cyl", "name": "攪拌機ギアボックス R-101", "cls": "agitator", "tag": "R-101", "a": [34.0, 3.0, 8.2], "b": [34.0, 3.0, 8.9], "d": 0.7, "cat": "反応器"})
    emit({"op": "cyl", "name": "攪拌機電動機 R-101", "cls": "agitator", "tag": "R-101", "a": [34.0, 3.0, 8.9], "b": [34.0, 3.0, 9.7], "d": 0.55, "cat": "反応器"})
    # タンク T-201 / T-202(防油堤の中)
    vessel("T-201", "tank", [30.0, -24.0, 0.0], 7.0, 8.0, 0.0, "z", [
        {"m": "N1", "dn": 80, "svc": "製品受入", "ang": 90, "s": 7.2},
        {"m": "N2", "dn": 100, "svc": "払出", "ang": 270, "s": 0.5},
        {"m": "N3", "dn": 50, "svc": "ベント", "k": "top", "rr": 1.5},
        {"m": "M1", "dn": 600, "svc": "マンホール", "ang": 0, "s": 1.0},
    ], {"svc": "製品タンク(留出)", "dp": "大気圧 / 60℃", "mat": "SS400", "kg": "28000"}, [200, 110])
    vessel("T-202", "tank", [42.0, -24.0, 0.0], 5.0, 6.0, 0.0, "z", [
        {"m": "N1", "dn": 80, "svc": "缶出受入", "ang": 90, "s": 5.2},
        {"m": "N2", "dn": 100, "svc": "払出", "ang": 270, "s": 0.5},
        {"m": "M1", "dn": 600, "svc": "マンホール", "ang": 0, "s": 1.0},
    ], {"svc": "缶出タンク", "dp": "大気圧 / 60℃", "mat": "SS400", "kg": "16000"}, [200, -80])
    # 圧縮機 K-101
    equip("K-101", "compressor-132kw", [-2.0, 24.0, 0.0], 0, [
        {"m": "N1", "dn": 50, "svc": "吸込", "k": "top", "s": -1.4, "rr": -0.5},
        {"m": "N2", "dn": 50, "svc": "吐出", "k": "top", "s": -1.4, "rr": 0.5}],
        {"svc": "ベントガス圧縮機", "dp": "0.9 MPaG / 140℃", "mat": "SUS304"}, [-60, 100])
    flush("機器")


def foundations():
    def fp(name, mark, c, w, d, h, rot=0.0, shape="rect"):
        if shape == "round":
            emit({"op": "cyl", "name": name, "cls": "foundation", "tag": mark, "a": [c[0], c[1], -0.5], "b": [c[0], c[1], h], "d": w,
                  "cat": "基礎", "attrs": {"mark": mark, "shape": "round"}})
        else:
            emit({"op": "bx", "name": name, "cls": "foundation", "tag": mark, "c": [c[0], c[1], -0.8], "s": [w, d, h + 0.8], "rot": rot,
                  "cat": "基礎", "attrs": {"mark": mark}})
    for x in XS:
        for y in YS:
            fp(f"基礎 F1 ST-1 ({x:.0f},{y:.0f})", "F1", [x, y], 2.4, 2.4, 0.15)
    for x in RACK_X:
        for y in RACK_Y:
            fp(f"基礎 F2 PR-1 ({x:.0f},{y:.1f})", "F2", [x, y], 1.2, 1.2, 0.15)
    fp("基礎 F3 C-101", "F3", [-3.5, 6.0], 4.2, 4.2, 0.30, shape="round")
    fp("基礎 F4 R-101", "F4", [34.0, 3.0], 3.6, 3.6, 0.30, shape="round")
    for tag, c in (("E-103", [-4.0, -4.5]), ("E-101", [8.0, -4.5]), ("E-104", [27.0, -4.5])):
        for sgn in (-1, 1):
            fp(f"基礎 F5 {tag}", "F5", [c[0] + sgn * 1.6, c[1]], 0.9, 1.7, 0.30)
    for tag, c in (("P-101A", [14.0, -3.5]), ("P-101B", [14.0, -6.5]), ("P-102A", [-10.5, -3.5]), ("P-102B", [-10.5, -6.5])):
        fp(f"基礎 F6 {tag}", "F6", c, 3.0, 1.4, 0.30)
    fp("基礎 F6 K-101", "F7", [-2.0, 24.0], 5.0, 3.2, 0.40)
    emit({"op": "bx", "name": "防油堤 床 BUND-1", "cls": "bund-floor", "tag": "BUND-1", "c": [34.0, -24.0, -0.2], "s": [27.0, 15.0, 0.2],
          "cat": "防油堤"})
    for tag, c in (("T-201", [30.0, -24.0]), ("T-202", [42.0, -24.0])):
        emit({"op": "cyl", "name": f"リング基礎 {tag}", "cls": "foundation", "tag": tag, "a": [c[0], c[1], -0.5], "b": [c[0], c[1], 0.3],
              "d": 7.4 if tag == "T-201" else 5.4, "cat": "基礎", "attrs": {"mark": "F8", "shape": "round"}})
    flush("基礎")


def bund_and_eroom():
    x0, x1, y0, y1 = 20.5, 47.5, -31.5, -16.5
    for n, a, b in (("S", [x0, y0, 0], [x1, y0, 0]), ("E", [x1, y0, 0], [x1, y1, 0]), ("N", [x1, y1, 0], [x0, y1, 0]), ("W", [x0, y1, 0], [x0, y0, 0])):
        emit({"op": "wall", "name": f"防油堤 {n}", "a": a, "b": b, "h": 1.1, "t": 0.3, "cat": "防油堤"})
    # 電気室 ER-1(RC 造 1 階建て): 壁 4 面・屋根・盤
    ex0, ex1, ey0, ey1 = -26.0, -14.0, -8.0, 0.0
    for n, a, b in (("S", [ex0, ey0, 0], [ex1, ey0, 0]), ("E", [ex1, ey0, 0], [ex1, ey1, 0]), ("N", [ex1, ey1, 0], [ex0, ey1, 0]), ("W", [ex0, ey1, 0], [ex0, ey0, 0])):
        emit({"op": "wall", "name": f"電気室 壁 {n}", "a": a, "b": b, "h": 4.0, "t": 0.2, "cat": "電気室"})
    emit({"op": "slab", "name": "電気室 屋根", "poly": [[ex0 - 0.2, ey0 - 0.2], [ex1 + 0.2, ey0 - 0.2], [ex1 + 0.2, ey1 + 0.2], [ex0 - 0.2, ey1 + 0.2]],
          "z": 4.3, "t": 0.3, "cls": "eroom", "cat": "電気室", "tag": "ER-1"})
    emit({"op": "bx", "name": "電気室 床", "cls": "eroom", "tag": "ER-1", "c": [(ex0 + ex1) / 2, (ey0 + ey1) / 2, -0.15], "s": [ex1 - ex0, ey1 - ey0, 0.15], "cat": "電気室"})
    for i, n in enumerate(("MCC-1", "MCC-2", "DB-1", "SWBD-1", "UPS-1")):
        emit({"op": "bx", "name": f"盤 {n}", "cls": "panel", "tag": n, "c": [ex0 + 1.5 + i * 2.2, ey1 - 2.5, 0.0], "s": [1.6, 0.9, 2.3], "cat": "電気盤",
              "attrs": {"svc": "モーターコントロールセンタ" if n.startswith("MCC") else "配電盤"}})
    emit({"op": "bx", "name": "変圧器 TR-1", "cls": "panel", "tag": "TR-1", "c": [-20.0, -11.5, 0.0], "s": [2.2, 1.6, 2.4], "cat": "電気盤",
          "attrs": {"svc": "配電用変圧器 500kVA"}})
    flush("防油堤・電気室")


def cabletrays():
    # CT-1: 電気室 → 配管ラック手前 → ポンプ・圧縮機。z=3.6 は梁下・配管下
    emit({"op": "tray", "name": "CT-1", "pts": [[-14.0, -4.0, 3.2], [-9.0, -4.0, 3.2], [-9.0, -9.2, 3.2], [20.0, -9.2, 3.2], [20.0, -4.0, 3.2], [16.5, -4.0, 3.2]],
          "w": 0.45, "h": 0.1, "sup": 3.0, "seat": 0.0})
    emit({"op": "tray", "name": "CT-2", "pts": [[-9.0, -9.2, 3.2], [-9.0, 6.0, 3.2]], "w": 0.3, "h": 0.1, "sup": 3.0, "seat": 0.0})
    emit({"op": "tray", "name": "CT-3", "pts": [[20.0, -9.2, 3.2], [40.0, -9.2, 3.2], [40.0, 3.0, 3.2]], "w": 0.3, "h": 0.1, "sup": 3.0, "seat": 0.0})
    emit({"op": "tray", "name": "CT-4", "pts": [[-9.0, 6.0, 3.2], [-9.0, 24.0, 3.2], [-4.0, 24.0, 3.2]], "w": 0.3, "h": 0.1, "sup": 3.0, "seat": 0.0})
    flush("ケーブルラック")


# ---------------------------------------------------------------- 配管
LINES = []  # (ライン番号, 折れ点)。計器の位置決めに使う


def path(s, moves, e):
    """s から軸ごとの移動で e へ。moves = [(軸, 値 or 'e'), ...]"""
    cur = list(s)
    pts = [list(s)]
    ax = {"x": 0, "y": 1, "z": 2}
    for a, v in moves:
        v = e[ax[a]] if v == "e" else v
        if abs(cur[ax[a]] - v) < 1e-6:
            continue
        cur[ax[a]] = v
        pts.append(list(cur))
    assert all(abs(cur[i] - e[i]) < 1e-6 for i in range(3)), (s, moves, e, cur)
    return pts


def plen(pts):
    return sum(math.dist(a, b) for a, b in zip(pts, pts[1:]))


def line(no, spec, dn, fluid, f, t, pts, valves=(), insul="", temp=40, press=500, sup=4.0, seat=0.0, branch="", join=False):
    vs = []
    total = plen(pts)
    for pos, typ, tag in valves:
        s = pos if pos >= 0 else total + pos
        vs.append({"s": round(max(0.4, min(total - 0.4, s)), 3), "t": typ, "tag": tag})
    emit({"op": "line", "no": no, "spec": spec, "dn": dn, "fluid": fluid, "from": f, "to": t,
          "pts": [[round(v, 4) for v in p] for p in pts], "valves": vs, "insul": insul, "temp": temp, "press": press, "sup": sup,
          "seat": seat, "branch": branch, "join": join})
    LINES.append((no, pts))


def at_line(no, frac):
    pts = dict(LINES)[no]
    s = plen(pts) * frac
    for a, b in zip(pts, pts[1:]):
        d = math.dist(a, b)
        if s <= d:
            return [a[i] + (b[i] - a[i]) * s / d for i in range(3)]
        s -= d
    return pts[-1]


def N(k):
    return NOZ[k][0]


Z1, Z2 = 5.45, 7.45  # ラックの配管中心高さ(下段・上段)
H = "A1A"


def piping():
    # 工程ライン
    r2, e1a, e1b = N("R-101.N2"), N("E-101.N1"), N("E-101.N2")
    line("P-1001-150-A1A-H", H, 150, "PROC", "R-101.N2", "E-101.N1",
         path(r2, [("y", -8.0), ("z", 3.9), ("y", -14.6), ("z", Z1), ("x", e1a[0]), ("z", 3.9), ("y", e1a[1]), ("z", "e")], e1a),
         valves=[(1.2, "gate", "HV-1001"), (-1.2, "gate", "HV-1002")], insul="H", temp=180, press=600, seat=5.0)
    c1 = N("C-101.N1")
    line("P-1002-150-A1A-H", H, 150, "PROC", "E-101.N2", "C-101.N1",
         path(e1b, [("z", 4.2), ("y", -14.2), ("z", Z1), ("x", c1[0]), ("z", 4.2), ("y", c1[1]), ("z", "e")], c1),
         valves=[(1.0, "gate", "HV-1003"), (-2.0, "ctrl", "FV-1001"), (-0.9, "gate", "HV-1004")], insul="H", temp=190, press=600, seat=5.0)
    top, e102 = N("C-101.N2"), N("E-102.N1")
    line("P-1003-400-A1A-H", H, 400, "PROC", "C-101.N2", "E-102.N1",
         path(top, [("z", 33.5), ("x", e102[0]), ("y", e102[1]), ("z", "e")], e102),
         valves=[(-1.2, "gate", "HV-1005")], insul="H", temp=95, press=450, sup=6.0)
    e2o, d1 = N("E-102.N2"), N("D-101.N1")
    line("P-1004-200-A1A-N", H, 200, "PROC", "E-102.N2", "D-101.N1",
         path(e2o, [("x", 7.5), ("z", 12.4), ("x", d1[0]), ("y", d1[1]), ("z", "e")], d1),
         valves=[(-1.3, "gate", "HV-1006")], temp=60, press=450, sup=5.0)
    d2, p1a, p1b = N("D-101.N2"), N("P-101A.N1"), N("P-101B.N1")
    line("P-1005-150-A1A-N", H, 150, "PROC", "D-101.N2", "P-101A.N1",
         path(d2, [("z", 3.8), ("y", p1a[1]), ("x", p1a[0]), ("z", "e")], p1a),
         valves=[(1.5, "gate", "HV-1007"), (-1.0, "gate", "HV-1008")], temp=60, press=450, sup=5.0)
    bpt = [11.0, p1a[1], 3.8]
    line("P-1006-100-A1A-N", H, 100, "PROC", "P-1005-150-A1A-N", "P-101B.N1",
         path(bpt, [("y", p1b[1]), ("x", p1b[0]), ("z", "e")], p1b), valves=[(-1.0, "gate", "HV-1009")], temp=60, press=450, branch="P-1005-150-A1A-N")
    p2a, p2b, c3 = N("P-101A.N2"), N("P-101B.N2"), N("C-101.N3")
    line("P-1007-80-A1A-N", H, 80, "PROC", "P-101A.N2", "C-101.N3",
         path(p2a, [("z", 4.6), ("y", -2.0), ("x", c3[0]), ("z", c3[2]), ("y", "e")], c3),
         valves=[(1.0, "check", "CV-1001"), (2.2, "gate", "HV-1010"), (-4.0, "ctrl", "FV-1002"), (-1.0, "gate", "HV-1011")], temp=60, press=1200)
    line("P-1008-80-A1A-N", H, 80, "PROC", "P-101B.N2", "P-1007-80-A1A-N",
         path(p2b, [("z", 4.6), ("y", p2a[1])], [p2a[0], p2a[1], 4.6]),
         valves=[(1.0, "check", "CV-1002"), (2.2, "gate", "HV-1012")], temp=60, press=1200, branch="P-1007-80-A1A-N", join=True)
    t1 = N("T-201.N1")
    line("P-1009-50-A1A-N", H, 50, "PROC", "P-1007-80-A1A-N", "T-201.N1",
         path([10.0, -2.0, 4.6], [("z", 6.3), ("y", -12.2), ("z", Z2), ("x", t1[0]), ("z", 8.8), ("y", t1[1]), ("z", "e")], t1),
         valves=[(1.0, "gate", "HV-1013"), (-4.0, "ctrl", "LV-1002"), (-1.0, "gate", "HV-1014")], temp=60, press=500, seat=7.0, branch="P-1007-80-A1A-N")
    b6, p3a, p3b = N("C-101.N6"), N("P-102A.N1"), N("P-102B.N1")
    line("P-1010-200-A1A-H", H, 200, "PROC", "C-101.N6", "P-102B.N1",
         path(b6, [("x", -8.0), ("y", p3b[1]), ("z", 2.8), ("x", p3b[0]), ("z", "e")], p3b),
         valves=[(1.0, "gate", "HV-1015"), (-1.0, "gate", "HV-1016")], insul="H", temp=200, press=450)
    line("P-1016-200-A1A-H", H, 200, "PROC", "P-1010-200-A1A-H", "P-102A.N1",
         path([-8.0, p3a[1], 1.2], [("z", 2.8), ("x", p3a[0]), ("z", "e")], p3a),
         valves=[(-1.0, "gate", "HV-1017")], insul="H", temp=200, press=450, branch="P-1010-200-A1A-H")
    p4a, p4b, e4in = N("P-102A.N2"), N("P-102B.N2"), N("E-104.N1")
    line("P-1012-150-A1A-H", H, 150, "PROC", "P-102A.N2", "E-104.N1",
         path(p4a, [("z", 4.5), ("y", -13.8), ("z", Z1), ("x", e4in[0]), ("z", 4.5), ("y", e4in[1]), ("z", "e")], e4in),
         valves=[(1.0, "check", "CV-1003"), (2.5, "gate", "HV-1018"), (-1.0, "gate", "HV-1019")], insul="H", temp=200, press=1000, seat=5.0)
    line("P-1011-150-A1A-H", H, 150, "PROC", "P-102B.N2", "P-1012-150-A1A-H",
         path(p4b, [("z", 4.5)], [p4b[0], p4b[1], 4.5]), valves=[(1.0, "check", "CV-1004")], insul="H", temp=200, press=1000,
         branch="P-1012-150-A1A-H", join=True)
    e4out, t2 = N("E-104.N2"), N("T-202.N1")
    line("P-1013-80-A1A-N", H, 80, "PROC", "E-104.N2", "T-202.N1",
         path(e4out, [("z", 6.6), ("y", -11.8), ("z", Z2), ("x", t2[0]), ("y", t2[1]), ("z", "e")], t2),
         valves=[(1.2, "gate", "HV-1020"), (-1.0, "gate", "HV-1021")], temp=60, press=500, seat=7.0)
    n4, e3in, e3out, n5 = N("C-101.N4"), N("E-103.N1"), N("E-103.N2"), N("C-101.N5")
    line("P-1014-300-A1A-H", H, 300, "PROC", "C-101.N4", "E-103.N1",
         path(n4, [("y", e3in[1]), ("x", e3in[0]), ("z", "e")], e3in), valves=[(1.2, "gate", "HV-1022")], insul="H", temp=205, press=450)
    line("P-1015-300-A1A-H", H, 300, "PROC", "E-103.N2", "C-101.N5",
         path(e3out, [("z", 3.4), ("x", n5[0]), ("y", n5[1]), ("z", "e")], n5), valves=[(1.2, "gate", "HV-1023")], insul="H", temp=210, press=450)
    # ユーティリティ(冷却水・蒸気・凝縮水・ベント・フレア・窒素)
    cw_s = [[-11.0, -13.0, Z2], [40.0, -13.0, Z2]]
    line("CW-2001-200-B1B-N", "B1B", 200, "CW", "OSBL", "E-102/E-104", cw_s, valves=[(1.0, "gate", "HV-2001")], temp=32, press=500, seat=7.0)
    cw_r = [[-11.0, -12.6, Z2], [40.0, -12.6, Z2]]
    line("CW-2002-200-B1B-N", "B1B", 200, "CW", "E-102/E-104", "OSBL", cw_r, valves=[(2.0, "gate", "HV-2002")], temp=40, press=500, seat=7.0)
    e3c, e4c = N("E-104.N3"), N("E-104.N4")
    line("CW-2003-80-B1B-N", "B1B", 80, "CW", "CW-2001-200-B1B-N", "E-104.N3",
         path([e3c[0], -13.0, Z2], [("z", 3.0), ("y", e3c[1]), ("z", "e")], e3c), valves=[(1.5, "gate", "HV-2003")], temp=32, press=500,
         branch="CW-2001-200-B1B-N")
    line("CW-2004-80-B1B-N", "B1B", 80, "CW", "E-104.N4", "CW-2002-200-B1B-N",
         path(e4c, [("z", 3.4), ("y", -12.6), ("z", Z2)], [e4c[0], -12.6, Z2]), valves=[(1.0, "gate", "HV-2004")], temp=40, press=500,
         branch="CW-2002-200-B1B-N", join=True)
    ca, cb = N("E-102.N3"), N("E-102.N4")
    line("CW-2005-200-B1B-N", "B1B", 200, "CW", "CW-2001-200-B1B-N", "E-102.N3",
         path([20.0, -13.0, Z2], [("z", 21.6), ("y", -1.2), ("x", ca[0]), ("y", ca[1]), ("z", "e")], ca), valves=[(2.0, "gate", "HV-2005")], temp=32,
         press=500, sup=5.0, branch="CW-2001-200-B1B-N")
    line("CW-2006-200-B1B-N", "B1B", 200, "CW", "E-102.N4", "CW-2002-200-B1B-N",
         path(cb, [("z", 22.6), ("x", 21.0), ("y", -12.6), ("z", Z2)], [21.0, -12.6, Z2]), valves=[(1.5, "gate", "HV-2006")], temp=40, press=500,
         sup=5.0, branch="CW-2002-200-B1B-N", join=True)
    e3s = N("E-103.N3")
    line("STM-3001-100-C1A-H", "C1A", 100, "STM", "OSBL", "E-103.N3",
         path([-11.0, -13.4, Z1], [("x", -8.0), ("z", 3.7), ("y", e3s[1]), ("x", e3s[0]), ("z", "e")], e3s),
         valves=[(1.5, "gate", "HV-3001"), (-1.8, "ctrl", "TV-3001")], insul="H", temp=184, press=1000, seat=5.0)
    e4s = N("E-103.N4")
    line("COND-3003-50-C1A-N", "C1A", 50, "COND", "E-103.N4", "OSBL",
         path(e4s, [("z", 2.4), ("y", -7.5)], [e4s[0], -7.5, 2.4]), valves=[(1.0, "gate", "HV-3004")], temp=120, press=300)
    d3, k1, k2 = N("D-101.N3"), N("K-101.N1"), N("K-101.N2")
    line("VG-4001-50-A1A-N", H, 50, "VENT", "D-101.N3", "K-101.N1",
         path(d3, [("y", 7.5), ("x", 10.5), ("z", 21.0), ("y", k1[1]), ("x", k1[0]), ("z", "e")], k1),
         valves=[(1.0, "gate", "HV-4001"), (-1.5, "gate", "HV-4002")], temp=60, press=450, sup=5.0)
    line("FL-4002-50-A1A-N", H, 50, "FLARE", "K-101.N2", "OSBL",
         path(k2, [("z", 4.2), ("y", 30.0)], [k2[0], 30.0, 4.2]), valves=[(1.0, "check", "CV-4001"), (2.0, "gate", "HV-4003")], temp=140, press=900)
    n7 = N("C-101.N7")
    line("N2-5001-50-A1A-N", H, 50, "N2", "OSBL", "C-101.N7",
         path([-10.0, 10.0, 33.0], [("x", n7[0]), ("y", n7[1]), ("z", "e")], n7), valves=[(1.0, "gate", "HV-5001"), (-1.0, "check", "CV-5001")],
         temp=40, press=700, sup=6.0)
    flush("配管")


def instruments():
    spec = [
        ("PT-101", "PT", "P-1003-400-A1A-H", 0.30), ("TT-102", "TT", "P-1003-400-A1A-H", 0.55), ("PIC-103", "PIC", "P-1003-400-A1A-H", 0.7),
        ("FT-104", "FT", "P-1002-150-A1A-H", 0.55), ("TT-105", "TT", "P-1002-150-A1A-H", 0.30), ("LT-106", "LT", "P-1004-200-A1A-N", 0.5),
        ("FT-107", "FT", "P-1007-80-A1A-N", 0.4), ("PI-108", "PI", "P-1007-80-A1A-N", 0.75), ("PT-109", "PT", "P-1012-150-A1A-H", 0.2),
        ("TT-110", "TT", "P-1013-80-A1A-N", 0.3), ("TT-111", "TT", "CW-2005-200-B1B-N", 0.5), ("PI-112", "PI", "STM-3001-100-C1A-H", 0.5),
        ("FT-113", "FT", "P-1005-150-A1A-N", 0.5), ("TT-114", "TT", "P-1014-300-A1A-H", 0.5),
    ]
    for tag, fn, ln, fr in spec:
        p = at_line(ln, fr)
        emit({"op": "instr", "tag": tag, "func": fn, "line": ln, "at": [round(v, 3) for v in add(p, [0.0, 0.0, od(100) / 2 + 0.25])]})
    flush("計装")


def grids():
    for i, x in enumerate(XS):
        emit({"op": "grid", "name": f"X{i + 1}", "a": [x, -2.0], "b": [x, 14.0]})
    for j, y in enumerate(YS):
        emit({"op": "grid", "name": "YABC"[j], "a": [-2.0, y], "b": [20.0, y]})
    flush("通り芯")


def main():
    emit({"op": "meta", "attrs": {"pid_title": "蒸留ユニット(フィード → 蒸留塔 → 製品・缶出)"}})
    flush("図面情報")
    grids()
    structure()
    rack()
    floors()
    access()
    equipment()
    foundations()
    bund_and_eroom()
    cabletrays()
    piping()
    instruments()
    out = sys.stdout
    out.write("# 蒸留ユニット(M14 プラント受け入れ)の台本。`python3 examples/plant/gen_plant.py` で作り直す\n")
    out.write("new plant\n")
    out.write("cmd core.project " + json.dumps({"title": "蒸留ユニット(daidalos plant・M14 受け入れ)"}, ensure_ascii=False) + "\n")
    for title, ops in ops_groups:
        out.write(f"# {title}({len(ops)} 部品)\n")
        # 1 行が長くなりすぎないよう 40 部品ずつ
        for i in range(0, len(ops), 40):
            out.write("cmd plant.add " + json.dumps({"ops": ops[i:i + 40]}, ensure_ascii=False, separators=(",", ":")) + "\n")


if __name__ == "__main__":
    main()
