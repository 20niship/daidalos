use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use daidalos_core::components::{Kind, Name, Transform};
use daidalos_core::{Document, ElementId, Op, Source};
use daidalos_dag::Dag;
use daidalos_geom::Geom;
use daidalos_testkit::{Host, Line, Section, Size, geometry, register, synthetic_beams};

const N: usize = 100_000;

fn tier_a(c: &mut Criterion) {
    let mut doc = synthetic_beams(N);
    let mut dag = Dag::new();
    let g = geometry(&mut dag, &mut doc, None);
    dag.recompute(&mut doc);
    let ids: Vec<ElementId> = doc.query::<(&ElementId, &Name)>().iter().map(|(id, _)| *id).collect();
    let mut grp = c.benchmark_group("tier_a_100k");
    grp.sample_size(10);
    let mut flip = false;
    for n in [1, 1000] {
        grp.bench_function(format!("diff_{n}"), |b| {
            b.iter(|| {
                flip = !flip;
                let mut tx = doc.begin("断面変更");
                for id in &ids[..n] {
                    tx.set(
                        *id,
                        Section(if flip { "H-400×200×8×13" } else { "H-400×200×9×13" }.into()),
                    )
                    .unwrap();
                }
                tx.commit(Op::new("struct.section", Source::Ui));
                let r = dag.recompute(&mut doc);
                g.finish(&mut doc);
                assert_eq!(r.evaluated.len(), n);
            })
        });
    }
    let all: Vec<(String, ElementId)> = ids.iter().map(|id| ("geometry".to_string(), *id)).collect();
    grp.bench_function("full", |b| b.iter(|| dag.run_deferred(&mut doc, &all)));
    grp.finish();
}

/// 壁 500 枚(6 m 格子で L・T・十字の取り合いを含む)と開口 300 個
fn walls() -> (Document, Vec<ElementId>) {
    let mut doc = Document::new();
    register(&mut doc);
    let mut tx = doc.begin("壁");
    let mut ws = Vec::new();
    let wall = |tx: &mut daidalos_core::Tx, a: [f64; 2], b: [f64; 2]| {
        let id = tx.spawn();
        tx.set(id, Kind::Wall).unwrap();
        tx.set(
            id,
            Line {
                start: [a[0], a[1], 0.0],
                end: [b[0], b[1], 0.0],
            },
        )
        .unwrap();
        tx.set(id, Size([6.0, 0.15, 3.0])).unwrap();
        id
    };
    'outer: for r in 0..=16 {
        for k in 0..16 {
            let (x, y) = (k as f64 * 6.0, r as f64 * 6.0);
            ws.push(wall(&mut tx, [x, y], [x + 6.0, y]));
            if r < 16 {
                ws.push(wall(&mut tx, [x, y], [x, y + 6.0]));
            }
            if ws.len() >= 500 {
                break 'outer;
            }
        }
    }
    for (i, w) in ws.iter().take(300).enumerate() {
        let l = *tx.doc().get::<Line>(*w).unwrap();
        let id = tx.spawn();
        tx.set(id, Kind::Opening).unwrap();
        tx.set(id, Host(*w)).unwrap();
        tx.set(id, Size([0.9 + (i % 3) as f64 * 0.3, 0.15, 2.0])).unwrap();
        tx.set(
            id,
            Transform {
                translation: [(l.start[0] + l.end[0]) / 2.0, (l.start[1] + l.end[1]) / 2.0, 0.0],
                rotation_z: 0.0,
            },
        )
        .unwrap();
    }
    tx.commit(Op::new("bench.walls", Source::Api));
    (doc, ws)
}

fn regen(doc: &mut Document) -> (Dag, Geom) {
    let mut dag = Dag::new();
    let g = geometry(&mut dag, doc, None);
    dag.recompute(doc);
    assert_eq!(g.finish(doc).len(), 500);
    (dag, g)
}

fn tier_b(c: &mut Criterion) {
    let mut grp = c.benchmark_group("tier_b_500_walls_300_openings");
    grp.sample_size(10);
    grp.bench_function("full", |b| {
        b.iter_batched(|| walls().0, |mut doc| regen(&mut doc), BatchSize::LargeInput)
    });
    let (mut doc, ws) = walls();
    let (mut dag, g) = regen(&mut doc);
    let mut flip = false;
    grp.bench_function("one_wall", |b| {
        b.iter(|| {
            flip = !flip;
            let mut tx = doc.begin("壁厚");
            tx.set(ws[40], Size([6.0, if flip { 0.2 } else { 0.15 }, 3.0])).unwrap();
            tx.commit(Op::new("arch.wall", Source::Ui));
            dag.recompute(&mut doc);
            assert!(!g.finish(&mut doc).is_empty());
        })
    });
    grp.finish();
}

criterion_group!(benches, tier_a, tier_b);
criterion_main!(benches);
