//! RC 躯体 `dd.rc`: RC の柱・梁・杭・基礎・地下外壁・耐圧盤・山留め(`RcMember`)と、その中の実形状の配筋(`RebarSet`)。
//! 配筋は鉄筋 1 本ずつの折れ線(定着・フック・継手長を含む)で、部材ごと・役割ごとに 1 要素にまとめて 1 つのメッシュにする。

mod cmd;
pub mod rebar;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use daidalos_core::bevy_ecs::component::Component;
use daidalos_core::components::Kind;
use daidalos_core::{ComponentInfo, Document, ElementId, bevy_ecs};
use daidalos_geom::{Mesh, MeshKey, Profile, Spec};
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

/// 配筋(1 つの部材の 1 つの役割)。`bars` は鉄筋 1 本ずつの折れ線(m)
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RebarSet {
    pub host: ElementId,
    pub role: String,
    pub dia: f64,
    pub bars: Vec<Vec<[f64; 3]>>,
}

/// 根切り(山留めの内側を掘る範囲)。形状は持たず、数量だけ
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Excavation {
    pub outline: Vec<[f64; 2]>,
    pub depth: f64,
}

pub fn register(doc: &mut Document) {
    doc.register::<RcMember>(ComponentInfo::new("RcMember", PLUGIN))
        .expect("重複しない");
    doc.register::<RebarSet>(ComponentInfo::new("RcRebarSet", PLUGIN))
        .expect("重複しない");
    doc.register::<Excavation>(ComponentInfo::new("Excavation", PLUGIN))
        .expect("重複しない");
}

/// 形状の導出が読む component
pub const GEOM_INPUTS: [&str; 2] = ["RcMember", "RcRebarSet"];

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
    let r = doc.get::<RebarSet>(id)?;
    Some(rebar_mesh(r))
}

/// 配筋のメッシュ。同じ配筋は作り直さない
fn rebar_mesh(r: &RebarSet) -> Spec {
    static CACHE: Mutex<Option<HashMap<MeshKey, Arc<Mesh>>>> = Mutex::new(None);
    let q: Vec<i64> = std::iter::once(r.dia)
        .chain(r.bars.iter().flatten().flatten().copied())
        .map(|v| (v * 1e6).round() as i64)
        .chain(r.bars.iter().map(|b| b.len() as i64))
        .collect();
    let key = MeshKey::of(&q);
    let mut c = CACHE.lock().expect("lock");
    let map = c.get_or_insert_with(HashMap::new);
    if map.len() > 4096 {
        map.clear();
    }
    let mesh = map
        .entry(key)
        .or_insert_with(|| Arc::new(rebar::sweep(&r.bars, r.dia)))
        .clone();
    Spec::Mesh { key, mesh }
}
