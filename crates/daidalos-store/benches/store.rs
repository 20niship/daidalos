use std::time::{Duration, Instant};

use criterion::{Criterion, criterion_group, criterion_main};
use daidalos_core::{Document, ElementId, Op, Source};
use daidalos_store::Store;
use daidalos_testkit::{Section, synthetic_beams};

const N: usize = 100_000;

fn bench(c: &mut Criterion) {
    let path = std::env::temp_dir().join(format!("daidalos-bench-{}.dai", std::process::id()));
    let mut g = c.benchmark_group("store_100k");
    g.sample_size(10);

    let mut doc = synthetic_beams(N);
    g.bench_function("save_full", |b| {
        b.iter(|| Store::create(&path).unwrap().save(&mut doc).unwrap())
    });

    g.bench_function("load", |b| {
        b.iter(|| {
            let mut d = Document::new();
            daidalos_testkit::register(&mut d);
            Store::open(&path).unwrap().load(&mut d).unwrap();
            d
        })
    });

    // 梁 10 本を変えて差分保存(予算 100 ms)
    let mut store = Store::create(&path).unwrap();
    store.save(&mut doc).unwrap();
    g.bench_function("save_diff_10", |b| {
        b.iter_custom(|iters| {
            let mut total = Duration::ZERO;
            for n in 0..iters {
                let mut tx = doc.begin("断面変更");
                for i in 0..10 {
                    tx.set(ElementId(1 + i * 1000), Section(format!("H-{n}"))).unwrap();
                }
                tx.commit(Op::new("struct.section", Source::Ui));
                let t = Instant::now();
                store.save(&mut doc).unwrap();
                total += t.elapsed();
            }
            total
        })
    });
    g.finish();
    drop(store);
    let _ = std::fs::remove_file(&path);
}

criterion_group!(benches, bench);
criterion_main!(benches);
