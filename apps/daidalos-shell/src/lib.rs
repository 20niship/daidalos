//! M5 の UI シェル。実行体は `apps/daidalos-desktop`。
//! egui に依存しないロジック(リボン構成・パレット・ワークスペース・レイアウト寸法・テーマ変換)は関数にしてテストする。

mod app;
mod argdialog;
pub mod argform;
mod cad_ui;
mod chrome;
mod civil_tree;
mod clash_ui;
mod cube_ui;
mod cut_ui;
mod diff_ui;
mod gizmo_ui;
mod history;
mod icons;
pub mod inspector;
mod io_ui;
mod issues_ui;
mod landxml_ui;
pub mod layout;
mod material_ui;
mod mepconn_ui;
pub mod palette;
mod panels;
mod publish_ui;
mod render_ui;
pub mod ribbon;
mod sheets_ui;
mod shots;
mod style;
pub mod theme;
pub mod tree;
pub mod viewgeom;
mod viewport;
mod views_ui;
pub mod workflow;
pub mod workspace;

pub use app::run;

/// テスト用: リポジトリの `domains/` と `plugins/` を読んだホスト
#[cfg(test)]
pub(crate) fn test_host() -> daidalos_contrib::Host {
    let root = daidalos_viewer::repo();
    daidalos_contrib::Host::load(&[root.join("domains"), root.join("plugins")])
}
