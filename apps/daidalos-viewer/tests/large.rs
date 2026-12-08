//! 大規模合成工場のジェネレータ: 決定的であること、配管がつながっていること、継手が mep.fittings と一致すること。GPU は要らない。

use std::collections::BTreeMap;

use daidalos_core::components::Kind;
use daidalos_core::{Document, ElementId};
use daidalos_mep::Fitting;
use daidalos_testkit::{Line, System};
use daidalos_viewer::large::{large_factory, large_factory_with};
use daidalos_viewer::{App, domains};

fn digest(d: &Document) -> Vec<String> {
    let mut v: Vec<(ElementId, String)> = d
        .query::<(&ElementId, &Kind)>()
        .iter()
        .map(|(i, k)| (*i, format!("{k:?} {:?} {:?}", d.get::<Line>(*i), d.get::<Fitting>(*i))))
        .collect();
    v.sort_by_key(|x| x.0);
    v.into_iter().map(|x| x.1).collect()
}

fn fitting_counts(d: &Document) -> BTreeMap<String, usize> {
    daidalos_mep::fitting_counts(d)
}

#[test]
fn 同じ引数なら同じ文書で_配管の継手がmepの計画とほぼ一致する() {
    let a = large_factory(5000, 6, 2, 7);
    assert_eq!(digest(&a), digest(&large_factory(5000, 6, 2, 7)));
    assert_ne!(digest(&a), digest(&large_factory(5000, 6, 2, 8)));
    assert!((4500..6500).contains(&a.len()), "{}", a.len());

    // 同じ系統・同じ種類の区間が端でつながる(径違いの継手で寸法が変わる所も含む)。継手は存在する
    let counts = fitting_counts(&a);
    assert!(counts.get("elbow").copied().unwrap_or(0) > 50, "{counts:?}");
    assert!(
        counts.contains_key("reducer") && counts.contains_key("tee"),
        "{counts:?}"
    );
    let pipes = a
        .query::<(&Kind, &Line, &System)>()
        .iter()
        .filter(|(k, ..)| matches!(**k, Kind::Pipe | Kind::Duct))
        .count();
    assert!(pipes > 1000);
    // 継手のトリムで区間が潰れない(長さ 0 の形状は外接箱が無限になる)
    for (i, k, l) in a.query::<(&ElementId, &Kind, &Line)>().iter() {
        if let (Kind::Pipe | Kind::Duct, Some(t)) = (k, a.get::<daidalos_testkit::Trim>(*i)) {
            let len = (0..3).map(|j| (l.end[j] - l.start[j]).powi(2)).sum::<f64>().sqrt();
            assert!(t.0[0] + t.0[1] < len - 0.01);
        }
    }

    // 継手なしで作って mep.fittings を走らせた結果と、継手の種類別の個数が一致する
    let (doc, dag, geom) = domains::wire(large_factory_with(5000, 6, 2, 7, false));
    let mut app = App::new("large", doc, dag, geom, (800, 600));
    app.run_line("cmd mep.fittings").unwrap();
    // 別々の経路の端点が偶然 1 mm 以内で重なると mep の計画だけが結び目として拾うので、完全一致ではなく 2% 以内
    let real = fitting_counts(&app.doc);
    for (k, v) in &counts {
        let r = real.get(k).copied().unwrap_or(0) as f64;
        assert!((*v as f64 - r).abs() <= 0.02 * r + 1.0, "{k}: {v} vs {r}");
    }
}
