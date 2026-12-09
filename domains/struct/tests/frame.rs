//! factory2 を骨組解析・断面検定にかける。

use daidalos_core::components::Kind;
use daidalos_core::{Document, ElementId, Op, Source};
use daidalos_struct::{Check, MemberResult, build, check, frame_changes};
use serde_json::json;

fn solved() -> Document {
    let mut doc = daidalos_testkit::factory2();
    daidalos_struct::register(&mut doc);
    let (_, cs) = frame_changes(&doc, &json!({}), &|_| {}).unwrap();
    doc.apply(&cs, Op::new("struct.frame", Source::Api), |_, _| true)
        .unwrap();
    doc
}

#[test]
fn factory2_を解くと全部材に_3_ケースの結果が付き_鉛直荷重とつり合う() {
    let doc = solved();
    let n = doc.query::<&MemberResult>().iter().count();
    assert_eq!(n, 45 + 76);
    let fr = build(&doc, false).unwrap();
    assert_eq!(fr.model.nodes.len(), 90);
    // 長期の柱の軸力の合計 = 全荷重(自重 + 荷重)
    let total: f64 = fr.mem.iter().map(|m| (m.w_self + m.dead + m.live) * m.len()).sum();
    let col_n: f64 = doc
        .query::<(&Kind, &MemberResult)>()
        .iter()
        .filter(|(k, _)| **k == Kind::Column)
        .map(|(_, r)| r.cases[0].f[0].abs())
        .sum();
    // 柱脚の端力 = 柱の軸力(自重込み)の合計が全荷重
    assert!((col_n - total).abs() / total < 1e-6, "{col_n} vs {total}");
    assert_eq!(
        daidalos_struct::default_combo().len(),
        doc.query::<&MemberResult>().iter().next().unwrap().cases.len()
    );
}

#[test]
fn 検定は梁の長期曲げが単純梁の_wl2_8_以下で_地震ケースの柱脚に曲げが出る() {
    let mut doc = solved();
    let res = check::run(&doc).unwrap();
    let fr = build(&doc, false).unwrap();
    for (id, c) in &res {
        let i = fr.mem.iter().position(|m| m.id == *id).unwrap();
        let m = &fr.mem[i];
        if m.kind == Kind::Beam {
            let w = m.w_self + m.dead + m.live;
            assert!(
                c.m_long <= w * m.len().powi(2) / 8.0 * 1.0001,
                "{}: {} > {}",
                m.name,
                c.m_long,
                w * m.len().powi(2) / 8.0
            );
        }
        assert!(c.ratio.is_finite() && c.ratio < 5.0, "{}: {}", m.name, c.ratio);
    }
    let mx = |k: Kind| {
        res.iter()
            .filter(|(i, _)| doc.get::<Kind>(*i) == Some(&k))
            .map(|(_, c)| c.ratio)
            .fold(0.0, f64::max)
    };
    if let Some((i, c)) = res.iter().max_by(|a, b| a.1.ratio.total_cmp(&b.1.ratio)) {
        eprintln!("worst {i} {c:?}");
    }
    eprintln!("max ratio beam {:.3} column {:.3}", mx(Kind::Beam), mx(Kind::Column));
    assert!(
        res.iter()
            .filter(|(i, _)| doc.get::<Kind>(*i) == Some(&Kind::Column))
            .all(|(_, c)| c.m_short > 1e3)
    );
    let mut cs = daidalos_core::ChangeSet::new("check");
    for (id, c) in res {
        cs.set(&doc, id, &c).unwrap();
    }
    doc.apply(&cs, Op::new("struct.check", Source::Api), |_, _| true)
        .unwrap();
    assert_eq!(doc.query::<(&ElementId, &Check)>().iter().count(), 121);
}
