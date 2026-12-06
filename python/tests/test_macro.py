import daidalos as dd


def test_recorded_macro_replays_the_same_changes(open_doc, tmp_path, factory2_path):
    doc = open_doc([])
    rec = dd.record(doc)
    beams = doc.query("Beam").where(ratio__lt=0.3)
    with doc.transaction("軽い梁を下げる") as tx:
        for b in beams:
            tx.set(b, section="H-400×200")
    code = rec.stop(tmp_path / "scripts" / "macro.py")
    assert (tmp_path / "scripts" / "macro.py").read_text() == code
    assert code.count("tx.set(") == 24 and "with doc.transaction('軽い梁を下げる')" in code

    # 別のコピーに記録したコードを流すと、同じ状態になる
    other = tmp_path / "other.dai"
    other.write_bytes(factory2_path.read_bytes())
    again = dd.open(other)
    exec(code, {"dd": dd})
    key = lambda d: sorted(zip(d.query("Beam").ids, d.query("Beam").section))  # noqa: E731
    assert key(again) == key(doc) and again.undo_len == doc.undo_len
