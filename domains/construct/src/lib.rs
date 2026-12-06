//! 施工 `dd.construct`: 工程表(CSV)の読み込みと要素への割り当て、日付での 4D 再生、干渉チェック(BVH)、工程ごとの数量、クレーンの揚重判定。
//! すべての変更は `daidalos_command::execute`(= `Host::execute`)を通る。

mod cmd;
pub mod date;
mod view;

pub use cmd::{COMMANDS, Construct, Lift, Play, clashes, crane_check, latest_crane, play_state, quantities, tasks};
pub use view::{panel, plan_items};

use daidalos_core::bevy_ecs::component::Component;
use daidalos_core::{ComponentInfo, Document, bevy_ecs};
use serde::{Deserialize, Serialize};

pub const PLUGIN: &str = "dd.construct";

/// 工程表の 1 行(タスク)。`start`・`end` は日番号(1970-01-01 = 0)、終了日を含む
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Schedule {
    pub code: String,
    pub start: i64,
    pub end: i64,
    /// 割り当てのルール(`Kind` か `Kind:名前の glob`、`|` 区切り)
    pub rule: String,
}

/// 要素が属するタスクのコード
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Phase(pub String);

/// 干渉の 1 件。`state` は 新規 / 確認済み / 解決
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Clash {
    pub a: u64,
    pub b: u64,
    pub depth_mm: f64,
    pub at: [f64; 3],
    pub state: String,
}

/// クレーン。定格荷重表は (作業半径 m, 定格荷重 t) の組
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Crane {
    pub x: f64,
    pub y: f64,
    pub table: Vec<[f64; 2]>,
}

pub fn register(doc: &mut Document) {
    let c = |n: &str| ComponentInfo::new(n, PLUGIN);
    [
        doc.register::<Schedule>(c("Schedule")),
        doc.register::<Phase>(c("Phase")),
        doc.register::<Clash>(c("Clash")),
        doc.register::<Crane>(c("Crane")),
    ]
    .into_iter()
    .collect::<daidalos_core::Result<()>>()
    .expect("施工の component は重複しない");
}
