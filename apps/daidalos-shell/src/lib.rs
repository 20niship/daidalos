//! M5 の UI シェル。実行体は `apps/daidalos-desktop`。
//! egui に依存しないロジック(リボン構成・パレット・ワークスペース・レイアウト寸法・テーマ変換)は関数にしてテストする。

mod app;
mod argdialog;
mod argform;
mod chrome;
#[cfg(test)]
mod gui_parity;
mod history;
mod icons;
pub mod inspector;
pub mod layout;
pub mod palette;
mod panels;
pub mod ribbon;
mod shots;
mod style;
pub mod theme;
pub mod tree;
pub mod viewgeom;
mod viewport;
pub mod workspace;

pub use app::run;

/// テスト用: リポジトリの `domains/` と `plugins/` を読んだホスト
#[cfg(test)]
pub(crate) fn test_host() -> daidalos_contrib::Host {
    let root = daidalos_viewer::repo();
    daidalos_contrib::Host::load(&[root.join("domains"), root.join("plugins")])
}
