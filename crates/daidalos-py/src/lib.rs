//! Daidalos の Python 連携(M6)。
//!
//! - 拡張モジュール `daidalos._native`(PyO3、abi3-py312)。ヘッドレス(C)は Python から、アプリ内(A)は組み込みで同じものを使う
//! - [`PyLoader`]: `Tier::Python` のプラグインを読むローダ。[`register`] で `Host` に入れる
//! - [`Console`]: アプリ内の Python コンソール(専用スレッド + コマンドキュー)
//!
//! ワークスペースの `unsafe_code = "forbid"` は PyO3 のマクロと両立しないので、このクレートだけ `deny` にしている。

mod backend;
mod console;
mod error;
mod plugin;
pub mod runtime;
mod session;

use std::path::PathBuf;
use std::sync::Arc;

use daidalos_command::Tier;
use daidalos_contrib::Host;
use pyo3::prelude::*;

pub use backend::Env;
pub use console::{Console, Line, State};
pub use plugin::PyLoader;

/// `Tier::Python` のローダを入れる(組み込みローダの登録箇所から 1 行で呼ぶ)
pub fn register(host: &mut Host) {
    host.set_loader(Tier::Python, Arc::new(PyLoader));
}

/// 標準の component(core とテストキットのドメイン)を登録した空の文書
fn blank() -> daidalos_core::Document {
    let mut doc = daidalos_core::Document::new();
    daidalos_testkit::register(&mut doc);
    daidalos_struct::register(&mut doc);
    doc
}

/// ヘッドレスの文書。導出(Dag)も付ける
fn owned(
    mut doc: daidalos_core::Document,
    store: Option<daidalos_store::Store>,
    plugin_dirs: Vec<PathBuf>,
) -> PyResult<backend::Owned> {
    let mut dag = daidalos_dag::Dag::new();
    daidalos_testkit::rules(&mut dag, &doc).map_err(error::any)?;
    dag.recompute(&mut doc);
    let mut host = Host::load(&plugin_dirs);
    register(&mut host);
    Ok(backend::Owned {
        doc,
        host,
        cx: daidalos_command::Context::new("headless"),
        store,
        selection: Vec::new(),
        dag,
    })
}

fn headless(
    doc: daidalos_core::Document,
    store: Option<daidalos_store::Store>,
    dirs: Vec<PathBuf>,
) -> PyResult<session::Session> {
    Ok(session::Session::new(backend::Local::new(owned(doc, store, dirs)?)))
}

/// `.dai` を開く。`plugin_dirs` の直下の `plugin.toml` を読む
#[pyfunction]
#[pyo3(signature = (path, plugin_dirs=Vec::new()))]
fn open(path: PathBuf, plugin_dirs: Vec<PathBuf>) -> PyResult<session::Session> {
    let mut doc = blank();
    let mut store = daidalos_store::Store::open(&path).map_err(error::any)?;
    store.load(&mut doc).map_err(error::any)?;
    headless(doc, Some(store), plugin_dirs)
}

/// テスト用: アプリ内(A)と同じ Bridge 経由の経路。別スレッドが UI スレッドの代わりに操作を処理する
#[pyfunction]
#[pyo3(signature = (path, plugin_dirs=Vec::new()))]
fn open_bridged(path: PathBuf, plugin_dirs: Vec<PathBuf>) -> PyResult<session::Session> {
    let mut doc = blank();
    let mut store = daidalos_store::Store::open(&path).map_err(error::any)?;
    store.load(&mut doc).map_err(error::any)?;
    let mut o = owned(doc, Some(store), plugin_dirs)?;
    let (b, pump) = backend::bridge();
    std::thread::spawn(move || {
        while let Some(job) = pump.recv() {
            o.exec(job);
        }
    });
    Ok(session::Session::new(b))
}

/// 空の文書(保存は `save(path)` で作る)
#[pyfunction]
#[pyo3(signature = (plugin_dirs=Vec::new()))]
fn new(plugin_dirs: Vec<PathBuf>) -> PyResult<session::Session> {
    headless(blank(), None, plugin_dirs)
}

/// テスト・デモ用: testkit の factory2(導出つき)を `path` に保存する。`.dai` は Git に上げないので実行時に作る
#[pyfunction]
fn write_factory2(path: PathBuf) -> PyResult<()> {
    let (mut doc, _) = daidalos_testkit::factory2_with_rules();
    daidalos_store::Store::create(path)
        .and_then(|mut s| s.save(&mut doc).map(|_| ()))
        .map_err(error::any)
}

/// ベンチ・テスト用: 梁 `n` 本の合成モデルを保存する
#[pyfunction]
fn write_synthetic_beams(path: PathBuf, n: usize) -> PyResult<()> {
    let mut doc = daidalos_testkit::synthetic_beams(n);
    daidalos_store::Store::create(path)
        .and_then(|mut s| s.save(&mut doc).map(|_| ()))
        .map_err(error::any)
}

#[pymodule]
fn _native(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<session::Session>()?;
    m.add_function(wrap_pyfunction!(open, m)?)?;
    m.add_function(wrap_pyfunction!(new, m)?)?;
    m.add_function(wrap_pyfunction!(open_bridged, m)?)?;
    m.add_function(wrap_pyfunction!(write_factory2, m)?)?;
    m.add_function(wrap_pyfunction!(write_synthetic_beams, m)?)?;
    m.add_function(wrap_pyfunction!(session::active, m)?)?;
    let py = m.py();
    for (n, t) in [
        ("DaidalosError", py.get_type::<error::DaidalosError>()),
        ("PermissionError", py.get_type::<error::PermissionError>()),
        ("NotImplementedCommand", py.get_type::<error::NotImplementedCommand>()),
        ("ArgsError", py.get_type::<error::ArgsError>()),
        ("CommandDisabled", py.get_type::<error::CommandDisabled>()),
        ("UnknownCommand", py.get_type::<error::UnknownCommand>()),
    ] {
        m.add(n, t)?;
    }
    Ok(())
}
