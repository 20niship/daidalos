# 4. 選択への処理(3D で梁を選んでから実行する)
sel = doc.selection
beams = doc.query("Beam").where(id__in=sel)
print(len(sel), "要素を選択中。うち梁", len(beams), "本")
if len(beams):
    with doc.transaction("選択した梁の断面を上げる") as tx:
        for b in beams:
            tx.set(b, section="H-500×200")
