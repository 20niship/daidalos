//! 「サンプルを開く」: samples.toml の全サンプルが、GUI の入口(core.sample)から開ける。GPU は要らない。

use std::path::Path;

use daidalos_viewer::App;
use daidalos_viewer::sample::index;

fn root() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

#[test]
fn 一覧のサンプルがすべて_core_sample_で開ける() {
    let list = index(&root());
    assert!(list.len() >= 10, "{}", list.len());
    for s in list.iter().filter(|s| s.new.is_none()) {
        let mut app = App::factory2((1000, 700));
        app.run_line(&format!(r#"cmd core.sample {{"id": "{}"}}"#, s.id))
            .unwrap_or_else(|e| panic!("{}: {e}", s.id));
        assert!(app.status.contains("を開いた"), "{}: {}", s.id, app.status);
        // 飛ばす操作は一部だけ
        if let Some((_, n)) = app.status.split_once("、書き出しなどに頼る ") {
            let n: usize = n.split_whitespace().next().unwrap_or("0").parse().unwrap_or(99);
            assert!(n <= 8, "{}: {}", s.id, app.status);
        }
        assert!(!app.doc.is_empty(), "{}: 要素 {}", s.id, app.doc.len());
        if matches!(s.id.as_str(), "house" | "plant") {
            assert!(app.doc.len() > 100, "{}: 要素 {}", s.id, app.doc.len());
        }
    }
}

#[test]
fn 大規模工場のサンプルは新規プロジェクトとして開く() {
    let mut app = App::factory2((1000, 700));
    app.run_line(r#"cmd core.sample {"id": "large-100k"}"#).unwrap();
    assert!(app.doc.len() >= 100_000, "{}", app.doc.len());
}

#[test]
fn 知らないサンプルは失敗する() {
    let mut app = App::factory2((1000, 700));
    assert!(app.run_line(r#"cmd core.sample {"id": "nothing"}"#).is_err());
}
