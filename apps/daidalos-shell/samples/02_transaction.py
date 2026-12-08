# 2. トランザクションで変更(with を抜けると 1 つの Undo。Ctrl+Z で全部戻る)
beams = doc.query("Beam").where(ratio__lt=0.3)
with doc.transaction("軽い梁の断面を下げる") as tx:
    for b in beams:
        tx.set(b, section="H-400×200")
    print(tx.count, "件の変更を積んだ")
print("Undo の数:", doc.undo_len)
