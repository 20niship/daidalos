//! M5 の UI シェル。実行体は `apps/daidalos-desktop`。

mod app;
pub mod layout;
pub mod theme;

pub use app::run;
