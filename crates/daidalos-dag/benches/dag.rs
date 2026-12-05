use criterion::{Criterion, criterion_group, criterion_main};
use daidalos_core::components::Name;
use daidalos_core::{ElementId, Op, Source};
use daidalos_testkit::{Section, factory2_with_rules};

/// 梁 1 本の断面変更 → 導出の再計算。再計算がその梁の検定比と重量だけであることも毎回確かめる
fn bench(c: &mut Criterion) {
    let (mut doc, mut dag) = factory2_with_rules();
    let b = *doc
        .query::<(&ElementId, &Name)>()
        .iter()
        .find(|(_, n)| n.0 == "大梁 YB 5-6")
        .unwrap()
        .0;
    let mut flip = false;
    c.bench_function("dag/beam_section_change", |bench| {
        bench.iter(|| {
            flip = !flip;
            let mut tx = doc.begin("断面変更");
            tx.set(b, Section(if flip { "H-400×200" } else { "H-500×200" }.into()))
                .unwrap();
            tx.commit(Op::new("struct.section", Source::Ui));
            let r = dag.recompute(&mut doc);
            assert_eq!(r.evaluated.len(), 2);
            assert!(r.evaluated.iter().all(|(_, id)| *id == b));
        })
    });
}

criterion_group!(benches, bench);
criterion_main!(benches);
