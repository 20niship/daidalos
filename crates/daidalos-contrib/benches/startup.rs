//! 起動時の発見から静的な登録まで(モックの 20 プラグイン + ダミー 200 個)。予算は起動全体で 1.5 秒
use std::path::PathBuf;

use criterion::{Criterion, criterion_group, criterion_main};
use daidalos_command::Context;
use daidalos_contrib::{Host, write_dummy_plugins};

fn bench(c: &mut Criterion) {
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let tmp = std::env::temp_dir().join(format!("daidalos-bench-plugins-{}", std::process::id()));
    write_dummy_plugins(&tmp, 200).unwrap();
    let roots = [repo.join("domains"), repo.join("plugins"), tmp.clone()];
    let mut g = c.benchmark_group("plugins_220");
    g.sample_size(20);
    g.bench_function("discover_register", |b| b.iter(|| Host::load(&roots)));
    let host = Host::load(&roots);
    assert_eq!(host.registry().len(), 129 + 200 * 5);
    let cx = Context::new("struct").select("Beam", 1);
    g.bench_function("palette_search", |b| b.iter(|| host.registry().search("dan", &cx)));
    g.finish();
    let _ = std::fs::remove_dir_all(&tmp);
}

criterion_group!(benches, bench);
criterion_main!(benches);
