//! 工場レイアウト `dd.factory`: 設備カタログ・配置・整列・動線・保守エリアの干渉・離散事象シミュレーション(DES)。
//! すべての変更は `daidalos_command::execute`(= `Host::execute`)を通る。DES は `daidalos-job` で実行する。

mod cmd;
mod des;
mod model;
mod view;

pub use cmd::{COMMANDS, Factory, Issue, flow_stats, issues, path_length};
pub use des::{Params, simulate};
pub use model::*;
pub use view::{catalog_panel, describe, plan_items, result_panel};
