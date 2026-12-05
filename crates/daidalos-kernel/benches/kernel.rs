use criterion::{Criterion, criterion_group, criterion_main};
use daidalos_kernel::{build, tessellate};
use daidalos_testkit::bracket;
use solidcraft_kernel::Solidcore;

/// 段 C の代表ケース: ブラケット(板 2 枚 + 穴 2 つ + リブ)の B-rep とテッセレーション
fn bench(c: &mut Criterion) {
    let r = bracket();
    let mut g = c.benchmark_group("tier_c_bracket");
    g.sample_size(10);
    g.bench_function("brep", |b| b.iter(|| build(&Solidcore, &r).unwrap()));
    g.bench_function("brep_and_tessellate", |b| {
        b.iter(|| tessellate(&build(&Solidcore, &r).unwrap()).unwrap())
    });
    g.finish();
}

criterion_group!(benches, bench);
criterion_main!(benches);
