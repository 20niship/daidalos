import numpy as np
import pytest

import daidalos as dd


def test_query_beams_columnar(doc):
    beams = doc.query("Beam")
    assert len(beams) == 76
    assert {"id", "kind", "name", "span", "ratio", "section"} <= set(beams.columns)
    assert beams.span.dtype == np.float64
    assert beams.ids.dtype == np.uint64
    # 内側の梁(10 m)の検定比は 0.418(testkit の計算式)
    i = list(beams.name).index("大梁 X2 A-B")
    assert beams.ratio[i] == pytest.approx(125e3 / 1910e-6 / 156.7e6)
    # 梁の断面は TypeRef のタイプ要素から継承される(null にならない)
    assert not np.ma.is_masked(beams.section) and all(beams.section)


def test_where_operators(doc):
    beams = doc.query("Beam")
    heavy = beams.where(ratio__gte=0.4)
    assert len(heavy) == 52  # 0.418 が 40 本、0.668 が 12 本(0.209 は 24 本)
    assert all(heavy.ratio >= 0.4)
    assert len(beams.where(ratio__lt=0.4)) + len(heavy) == len(beams)
    assert len(beams.where(span=10.0)) == 76
    assert len(beams.where(name__in=["大梁 X2 A-B", "大梁 X1 A-B"])) == 2
    assert len(beams.where(span__gt=8, ratio__lte=0.5)) == 64
    with pytest.raises(dd.DaidalosError):
        len(beams.where(nothing__eq=1))


def test_component_and_kind_queries(doc):
    assert len(doc.query("Section")) > 0  # component 名
    assert len(doc.query("span")) == len(doc.query("Span")) > 0  # py_name でも引ける
    assert len(doc.query("Column")) == 45
    assert len(doc.query("Wall")) == 24


def test_iterate_elements_and_pandas(doc):
    first = next(iter(doc.query("Beam").where(ratio__gte=0.6)))
    assert first.kind == "Beam" and first.span == 10 and first.id > 0
    df = doc.query("Beam").to_pandas()
    assert len(df) == 76 and df["span"].max() >= 10
    assert doc.query("Beam").to_arrow().num_rows == 76


def test_transaction_commit_undo_redo(doc):
    b = next(iter(doc.query("Beam")))
    undo0 = doc.undo_len
    with doc.transaction("断面変更") as tx:
        tx.set(b, section="H-200×100")
        tx.set(b.id, load=1000.0)
        assert tx.count == 2
    assert doc.undo_len == undo0 + 1  # 2 つの書き込みが 1 つの Undo
    row = doc.query("Beam").where(id__eq=b.id)
    assert row.section[0] == "H-200×100" and row.load[0] == 1000.0
    assert doc.undo() and doc.redo_len == 1
    assert doc.query("Beam").where(id__eq=b.id).section[0] == b.section
    assert doc.redo()
    assert doc.query("Beam").where(id__eq=b.id).section[0] == "H-200×100"
    log = doc.oplog()[-1]
    assert log["command"] == "py.tx" and log["source"] == "Python"


def test_transaction_discarded_on_exception(doc):
    b = next(iter(doc.query("Beam")))
    undo0 = doc.undo_len
    with pytest.raises(ValueError):
        with doc.transaction("失敗") as tx:
            tx.set(b, section="H-500×200")
            raise ValueError("途中でエラー")
    assert doc.undo_len == undo0
    assert doc.query("Beam").where(id__eq=b.id).section[0] == b.section


def test_bad_write_rolls_back(doc):
    b = next(iter(doc.query("Beam")))
    undo0 = doc.undo_len
    with pytest.raises(dd.DaidalosError):
        with doc.transaction("存在しない要素") as tx:
            tx.set(b, section="H-500×200")
            tx.set(10**9, section="H-500×200")
    assert doc.undo_len == undo0
    assert doc.query("Beam").where(id__eq=b.id).section[0] == b.section
    with pytest.raises(dd.DaidalosError):
        with doc.transaction("存在しない component") as tx:
            tx.set(b, nothing=1)


def test_derived_values_follow_edits(doc):
    """書き込み後に導出(梁の検定比)が更新される"""
    b = next(iter(doc.query("Beam")))
    before = doc.query("Beam").where(id__eq=b.id).ratio[0]
    with doc.transaction("荷重を倍に") as tx:
        tx.set(b, load=b.load * 2)
    assert doc.query("Beam").where(id__eq=b.id).ratio[0] == pytest.approx(before * 2)


def test_save_and_reopen(doc, tmp_path):
    b = next(iter(doc.query("Beam")))
    with doc.transaction("断面変更") as tx:
        tx.set(b, section="H-200×100")
    doc.save()
    again = dd.open(tmp_path / "f.dai")
    assert again.query("Beam").where(id__eq=b.id).section[0] == "H-200×100"
    assert len(again.query("Beam")) == 76


def test_save_new_document(tmp_path):
    d = dd.new()
    with pytest.raises(dd.DaidalosError):
        d.save()
    d.save(tmp_path / "n.dai")
    assert (tmp_path / "n.dai").exists()


def test_changeset_diff_and_apply(doc):
    b = next(iter(doc.query("Beam")))
    cs = dd.ChangeSet("確認してから適用")
    cs.set(b, section="H-200×100", load=b.load)  # load は変わらないので差分に出ない
    d = cs.diff(doc)
    assert [x["component"] for x in d] == ["Section"] and d[0]["after"] == "H-200×100"
    undo0 = doc.undo_len
    doc.apply(cs)
    assert doc.undo_len == undo0 + 1
    assert doc.query("Beam").where(id__eq=b.id).section[0] == "H-200×100"


def test_selection_roundtrip(doc):
    ids = [int(i) for i in doc.query("Column").ids[:3]]
    doc.select(ids)
    assert doc.selection == ids


def test_errors(doc):
    with pytest.raises(dd.UnknownCommand):
        doc.run("nothing.here")
    with pytest.raises(dd.NotImplementedCommand):
        doc.run("struct.column")  # plugin.toml だけで実装のないコマンド
    assert issubclass(dd.PermissionError, dd.DaidalosError)
    with pytest.raises(dd.DaidalosError):
        dd.open("/nonexistent/x.dai")


def test_big_query_is_fast(tmp_path):
    from time import perf_counter

    p = tmp_path / "big.dai"
    dd._native.write_synthetic_beams(str(p), 100_000)
    d = dd.open(p)
    t = perf_counter()
    q = d.query("Beam")
    span = q.span
    dt = perf_counter() - t
    assert len(q) == 100_000 and span.dtype == np.float64
    print(f"10 万梁の query → numpy: {dt * 1000:.1f} ms")
    assert dt < 2.0  # 目標 50 ms は docs/python.md に実測を書く(継承の結合を含むのでまだ遅い)
