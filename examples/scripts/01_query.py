# 1. クエリと集計(列指向。要素オブジェクトは作らず、numpy 配列のまま計算する)
beams = doc.query("Beam")
print(len(beams), "本の梁")
print("検定比の最大:", round(float(beams.ratio.max()), 3))
heavy = beams.where(ratio__gte=0.6)
print("検定比 0.6 以上:", len(heavy), "本")
for b in heavy:
    print(" ", b.name, "L =", b.span, "m")
    break
