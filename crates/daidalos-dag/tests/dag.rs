use std::time::Duration;

use daidalos_core::components::{Kind, Name};
use daidalos_core::{Document, ElementId, Op, Source};
use daidalos_dag::{Dag, DagError};
use daidalos_testkit::{Load, Ratio, Section, Span, Weight, factory2_with_rules};

fn beam(doc: &Document, name: &str) -> ElementId {
    *doc.query::<(&ElementId, &Name)>()
        .iter()
        .find(|(_, n)| n.0 == name)
        .unwrap()
        .0
}

fn set_section(doc: &mut Document, id: ElementId, s: &str) {
    let mut tx = doc.begin("断面変更");
    tx.set(id, Section(s.into())).unwrap();
    tx.commit(Op::new("struct.section", Source::Api));
}

#[test]
fn only_the_changed_beam_is_recomputed() {
    let (mut doc, mut dag) = factory2_with_rules();
    let b = beam(&doc, "大梁 YB 5-6");
    let before = doc.get::<Ratio>(b).unwrap().0;

    set_section(&mut doc, b, "H-400×200");
    let r = dag.recompute(&mut doc);
    let mut got: Vec<_> = r.evaluated.iter().map(|(n, id)| (n.as_str(), *id)).collect();
    got.sort();
    assert_eq!(got, [("ratio", b), ("weight", b)]);
    assert!(doc.get::<Ratio>(b).unwrap().0 > before);
    assert_eq!(doc.get::<Weight>(b).unwrap().0, 66.0 * 10.0);
    assert_eq!(r.per_plugin["testkit"].count, 2);

    // Undo も同じ経路で戻る
    doc.undo();
    let r = dag.recompute(&mut doc);
    assert_eq!(r.evaluated.len(), 2);
    assert_eq!(doc.get::<Ratio>(b).unwrap().0, before);
}

#[test]
fn chain_runs_in_dependency_order() {
    let (mut doc, mut dag) = factory2_with_rules();
    let b = beam(&doc, "大梁 YA 1-2");
    let mut tx = doc.begin("荷重");
    tx.set(b, Load(20e3)).unwrap();
    tx.commit(Op::new("test", Source::Api));
    let r = dag.recompute(&mut doc);
    assert_eq!(r.evaluated, [("ratio".to_string(), b)]);
    assert_eq!(doc.get::<Span>(b).unwrap().0, 10.0);
}

#[test]
fn cycles_and_conflicts_are_rejected() {
    let doc = daidalos_testkit::factory2();
    let mut dag = Dag::new();
    dag.derive(&doc, "span", "p", &["Load"], |_, _| Some(Span(1.0)))
        .unwrap();
    dag.derive(&doc, "ratio", "p", &["Span"], |_, _| Some(Ratio(1.0)))
        .unwrap();
    let e = dag
        .derive(&doc, "load", "p", &["Ratio"], |_, _| Some(Load(1.0)))
        .unwrap_err();
    assert_eq!(
        e,
        DagError::Cycle(vec!["Load".into(), "Span".into(), "Ratio".into(), "Load".into()])
    );
    assert_eq!(e.to_string(), "循環しています: Load → Span → Ratio → Load");
    assert!(matches!(
        dag.derive(&doc, "x", "p", &["Kind"], |_, _| Some(Span(2.0))),
        Err(DagError::Conflict { .. })
    ));
    assert!(matches!(
        dag.derive(&doc, "y", "p", &["Nope"], |_, _| Some(Weight(2.0))),
        Err(DagError::Unregistered(_))
    ));
}

#[test]
fn over_budget_rules_are_deferred() {
    let mut doc = daidalos_testkit::factory2();
    let mut dag = Dag::new();
    dag.derive(&doc, "slow", "acme.slow", &["Load"], |d, id| {
        std::thread::sleep(Duration::from_millis(2));
        Some(Ratio(d.get::<Load>(id)?.0))
    })
    .unwrap();
    dag.set_budget("slow", Duration::from_millis(1));
    let r = dag.recompute(&mut doc);
    // 最初の 1 回で予算超過が分かり、残りはジョブ側へ回る
    assert_eq!(r.evaluated.len(), 1);
    assert_eq!(r.deferred.len(), 75);
    let r = dag.run_deferred(&mut doc, &r.deferred);
    assert_eq!(r.evaluated.len(), 75);
    let beams = doc
        .query::<(&Kind, &Ratio)>()
        .iter()
        .filter(|(k, _)| **k == Kind::Beam)
        .count();
    assert_eq!(beams, 76);
}
