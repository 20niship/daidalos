# 3. コマンドを登録する(パレットとリボン「Python」グループに並ぶ。ボタンから呼べる)
@dd.command("py.demo.downsize", "梁の断面を下げる", workspace="factory", group="Python")
def downsize(ctx, limit: float = 0.3):
    beams = ctx.query("Beam").where(ratio__lt=limit)
    for b in beams:
        ctx.set(b, section="H-400×200")
    return f"{len(beams)} 本の断面を H-400×200 にした"

print("登録しました。リボンの「工場」ワークスペース > Python からも呼べます")
