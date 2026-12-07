//! 電気 `dd.elec`: 工場の設備から回路を自動で作り(導出)、変圧器ごとの負荷・ケーブル・遮断器・短絡電流・保護協調・照度・単線結線図・盤リストを出す。
//! すべての変更は `daidalos_command::execute`(= `Host::execute`)を通る。電圧は 6.6 kV 受電・400 V 三相の低圧。

mod calc;
mod cmd;
mod branch;
mod light;
mod model;
mod view;

pub use calc::*;
pub use cmd::{COMMANDS, Elec};
pub use branch::{Branch, Device, Feeder, has_branch_model as has_branch_electrical};
pub use light::{LightResult, lux_at};
pub use model::*;
pub use view::{panel, panel_rows, panel_wide, sheet, summary_panel, xlsx};
