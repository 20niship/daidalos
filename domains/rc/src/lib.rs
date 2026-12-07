//! RC 躯体 `dd.rc`: RC の柱・梁・杭・基礎・地下外壁・耐圧盤・山留め(`RcMember`)と、その中の実形状の配筋(共通の `daidalos_rebar::RebarSet`)。
//! 配筋は鉄筋 1 本ずつの折れ線(定着・フック・継手長を含む)で、部材ごと・役割ごとに 1 要素にまとめて 1 つのメッシュにする。

mod cmd;
pub mod rebar;

use daidalos_core::bevy_ecs::component::Component;
use daidalos_core::components::Kind;
use daidalos_core::{ComponentInfo, Document, ElementId, bevy_ecs};
use daidalos_geom::{Profile, Spec};
use serde::{Deserialize, Serialize};

pub use cmd::{COMMANDS, Rc};

pub const PLUGIN: &str = "dd.rc";

/// RC の部材。基準線(`start`→`end`)に断面(幅 `w` × せい `h`、`round` なら直径 `w`)を押し出す
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RcMember {
    /// 柱・梁・基礎梁・杭・パイルキャップ・独立基礎・地下外壁・山留め
    pub role: String,
    pub start: [f64; 3],
    pub end: [f64; 3],
    pub w: f64,
    pub h: f64,
    pub round: bool,
}

/// 根切り(山留めの内側を掘る範囲)。形状は持たず、数量だけ
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Excavation {
    pub outline: Vec<[f64; 2]>,
    pub depth: f64,
}

pub fn register(doc: &mut Document) {
    doc.register::<RcMember>(
        ComponentInfo::new("RcMember", PLUGIN)
            .coords(&[("start", daidalos_core::Coord::Xyz), ("end", daidalos_core::Coord::Xyz)]),
    )
    .expect("重複しない");
    doc.register::<Excavation>(
        ComponentInfo::new("Excavation", PLUGIN).coords(&[("outline", daidalos_core::Coord::XyList)]),
    )
    .expect("重複しない");
}

/// 形状の導出が読む component
pub const GEOM_INPUTS: [&str; 1] = ["RcMember"];

pub fn kind_of(role: &str) -> Kind {
    match role {
        "柱" => Kind::Column,
        "梁" | "基礎梁" => Kind::Beam,
        "杭" => Kind::Pile,
        "パイルキャップ" | "独立基礎" => Kind::Footing,
        "耐圧盤" => Kind::Slab,
        _ => Kind::Wall,
    }
}

pub fn spec(doc: &Document, id: ElementId) -> Option<Spec> {
    if let Some(m) = doc.get::<RcMember>(id) {
        let profile = if m.round {
            Profile::Circle { d: m.w }
        } else {
            Profile::Rect { w: m.w, h: m.h }
        };
        return Some(Spec::Prism {
            profile,
            start: m.start,
            end: m.end,
            roll: 0.0,
        });
    }
    None
}
