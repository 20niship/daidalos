use std::sync::Arc;
use std::time::Duration;

use daidalos_core::bevy_ecs::component::Component;
use daidalos_core::{ComponentInfo, Document, Op, Source, bevy_ecs};
use daidalos_dag::Dag;
use daidalos_geom::section::Cut;
use daidalos_geom::{Geom, GeomError, Geometry, Recipe, Spec, Tier};
use daidalos_kernel::{Queue, build, tessellate};
use daidalos_testkit::{bracket, factory2_with_geometry};
use serde::{Deserialize, Serialize};
use solidcraft_kernel::Solidcore;

const BRACKET_VOLUME: f64 = 0.1 * 0.06 * 0.008 + 0.1 * 0.008 * (0.06 - 0.008)
    - 2.0 * std::f64::consts::PI * 0.005 * 0.005 * 0.008
    + 0.032 * 0.032 / 2.0 * 0.006;

#[test]
fn bracket_brep_with_solidcore() {
    let body = build(&Solidcore, &bracket()).unwrap();
    let exact = solidcraft_kernel::measure(&body).unwrap().volume * 1e-9;
    assert!(
        (exact - BRACKET_VOLUME).abs() < 1e-9 * 1e3,
        "{exact} vs {BRACKET_VOLUME}"
    );
    let mesh = tessellate(&body).unwrap();
    assert!((mesh.volume() - BRACKET_VOLUME).abs() / BRACKET_VOLUME < 1e-2);
}

#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Part(Recipe);

#[test]
fn queue_replaces_placeholder_and_reports_errors() {
    let mut doc = Document::new();
    daidalos_geom::register(&mut doc);
    doc.register::<Part>(ComponentInfo::new("Part", "test")).unwrap();
    let q = Queue::start();
    let g = Geom::new(
        Arc::new(|d: &Document, id| d.get::<Part>(id).map(|p| Spec::Solid(p.0.clone()))),
        Some(q.sink()),
    );
    let mut dag = Dag::new();
    g.rule(&mut dag, &doc, &["Part"]).unwrap();

    let bad = Recipe::Intersect(
        Box::new(Recipe::Box {
            min: [0.0; 3],
            max: [1.0; 3],
        }),
        Box::new(Recipe::Box {
            min: [2.0; 3],
            max: [3.0; 3],
        }),
    );
    let mut tx = doc.begin("部品");
    let (a, b, a2) = (tx.spawn(), tx.spawn(), tx.spawn());
    tx.set(a, Part(bracket())).unwrap();
    tx.set(b, Part(bad)).unwrap();
    // 同じ形状の要素は計算を共有し、両方に反映される
    tx.set(a2, Part(bracket())).unwrap();
    tx.commit(Op::new("mech.part", Source::Api));
    dag.recompute(&mut doc);

    // 計算中は外接箱
    let ga = doc.get::<Geometry>(a).unwrap().clone();
    assert_eq!(ga.tier, Tier::C);
    assert_eq!(ga.pending, Some(bracket().key()));
    assert_eq!(g.library.get(ga.mesh).unwrap().triangles.len(), 12);

    assert!(q.wait(&mut doc, &g.library, Duration::from_secs(60)));
    let ga = doc.get::<Geometry>(a).unwrap();
    assert_eq!((ga.mesh, ga.pending), (bracket().key(), None));
    assert!((g.library.get(ga.mesh).unwrap().volume() - BRACKET_VOLUME).abs() / BRACKET_VOLUME < 1e-2);
    assert_eq!(doc.get::<Geometry>(a2).unwrap().pending, None);
    assert!(doc.get::<GeomError>(a).is_none());
    assert!(doc.get::<GeomError>(b).is_some());
    let s = q.stats();
    assert_eq!((s.requests, s.succeeded, s.failed), (2, 1, 1));
    assert!(s.total > Duration::ZERO);

    // 段 C の断面はカーネルで: 底板の高さで切ると外周 + 穴 2 つ(+ 立板・リブは外周に含まれる)
    let loops = q
        .section(bracket().key(), &Cut::Horizontal { z: 0.004 })
        .unwrap()
        .unwrap();
    assert_eq!(loops.len(), 3);
    assert!(matches!(
        g.section(&doc, a, &Cut::Horizontal { z: 0.004 }),
        Some(daidalos_geom::section::Section::Kernel(k)) if k == bracket().key()
    ));

    // 同じ形状は 2 回目から計算しない
    let mut tx = doc.begin("部品");
    let c = tx.spawn();
    tx.set(c, Part(bracket())).unwrap();
    tx.commit(Op::new("mech.part", Source::Api));
    dag.recompute(&mut doc);
    assert_eq!(doc.get::<Geometry>(c).unwrap().pending, None);
    assert_eq!(q.stats().requests, 2);
}

#[test]
fn factory2_needs_no_tier_c() {
    let q = Queue::start();
    let (doc, _, _) = factory2_with_geometry(Some(q.sink()));
    assert_eq!(q.stats().requests, 0);
    assert!(doc.query::<&Geometry>().iter().all(|g| g.tier != Tier::C));
    assert_eq!(doc.query::<&Geometry>().iter().count(), 161);
}
