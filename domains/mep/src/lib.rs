//! 設備 `dd.mep`: ダクト・配管・吹出口・機器の配置、系統のツリー、等摩擦法のサイズ、直管と継手の圧損、空調負荷、A* ルーティング、構造との干渉、平面図と系統図。
//! すべての変更は `daidalos_command::execute`(= `Host::execute`)を通る。座標は m、風量は m³/h。

mod cmd;
mod conn;
mod fitting;
mod load;
mod mv;
mod net;
mod phys;
mod route;
mod view;

pub use cmd::{COMMANDS, Mep, clashes};
pub use conn::{Graph, Scope, connections, ports};
pub use fitting::{Fitting, GEOM_INPUTS, counts as fitting_counts, spec};
pub use load::{Load, hvac};
pub use net::*;
pub use phys::*;
pub use route::{Route, route};
pub use view::{PlanScope, panel, plan_ids, plan_items, plan_items_for, plan_items_in, side_panel, system_sheet};

use daidalos_core::bevy_ecs::component::Component;
use daidalos_core::{ComponentInfo, Document, bevy_ecs};
use serde::{Deserialize, Serialize};

pub const PLUGIN: &str = "dd.mep";

/// 吹出口・吸込口・機器。`role` は supply(吹出口)・return(吸込口)・exhaust(排気口)・ahu・fan。
/// ダクトの端点にある。`flow` は m³/h、`esp` は機器の機外静圧(Pa)
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Terminal {
    pub role: String,
    pub flow: f64,
    pub at: [f64; 3],
    pub esp: f64,
}

/// ダクト区間の計算結果(`mep.size`・`mep.pressure` が書く)。区間は上流(機器側)から数える
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DuctCalc {
    pub no: u32,
    pub flow: f64,
    pub size: String,
    pub velocity: f64,
    pub dp_friction: f64,
    pub dp_local: f64,
}

/// 構造との干渉。`state` は 新規 / 確認済み / 解決
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MepClash {
    pub a: u64,
    pub b: u64,
    pub depth_mm: f64,
    pub at: [f64; 3],
    pub state: String,
}

/// 空調負荷の計算結果
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HvacLoad {
    pub area: f64,
    pub envelope_kw: f64,
    pub equipment_kw: f64,
    pub light_kw: f64,
    pub people_kw: f64,
    pub vent_sens_kw: f64,
    pub vent_lat_kw: f64,
    pub sens_kw: f64,
    pub total_kw: f64,
    pub flow_m3h: f64,
}

pub fn register(doc: &mut Document) {
    let c = |n: &str| ComponentInfo::new(n, PLUGIN);
    [
        doc.register::<Terminal>(c("Terminal").coords(&[("at", daidalos_core::Coord::Xyz)])),
        doc.register::<DuctCalc>(c("DuctCalc")),
        doc.register::<MepClash>(c("MepClash")),
        doc.register::<HvacLoad>(c("HvacLoad")),
        doc.register::<Fitting>(c("Fitting").coords(&[
            ("a", daidalos_core::Coord::Xyz),
            ("b", daidalos_core::Coord::Xyz),
            ("c", daidalos_core::Coord::Xyz),
        ])),
    ]
    .into_iter()
    .collect::<daidalos_core::Result<()>>()
    .expect("設備の component は重複しない");
}
