use criterion::{Criterion, criterion_group, criterion_main};
use daidalos_core::ElementId;
use daidalos_testkit::{Section, synthetic_beams};

const N: usize = 100_000;

fn bench(c: &mut Criterion) {
    let mut g = c.benchmark_group("core_100k");
    g.sample_size(10);
    g.bench_function("create", |b| b.iter(|| synthetic_beams(N)));
    let doc = synthetic_beams(N);
    g.bench_function("query", |b| {
        b.iter(|| {
            doc.query::<(&ElementId, &Section)>()
                .iter()
                .filter(|(_, s)| s.0 == "H-500×200")
                .count()
        })
    });
    g.bench_function("arrow_line", |b| b.iter(|| doc.to_arrow("Line").unwrap()));
    g.bench_function("arrow_load", |b| b.iter(|| doc.to_arrow("Load").unwrap()));
    g.finish();
}

criterion_group!(benches, bench);
criterion_main!(benches);
