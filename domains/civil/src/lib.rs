//! 土木 `dd.civil`: TIN・平面線形(IP 法)・縦断・コリドー(横断)・造成・土量(平均断面法とマスカーブ)・LandXML 書き出し。
//! すべての変更は `daidalos_command::execute`(= `Host::execute`)を通る。座標は m、x = 東、y = 北。

pub mod align;
mod cmd;
pub mod landxml;
pub mod section;
pub mod tin;
mod view;

pub use cmd::{COMMANDS, Civil, civil};
pub use view::{panel, sheet};

use daidalos_core::bevy_ecs::component::Component;
use daidalos_core::{ComponentInfo, Document, ElementId, bevy_ecs};
use serde::{Deserialize, Serialize};

pub const PLUGIN: &str = "dd.civil";

/// 不整三角網
#[derive(Component, Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Tin {
    pub points: Vec<[f64; 3]>,
    pub triangles: Vec<[u32; 3]>,
}

/// 平面線形の IP(交点)。`radius` = 円曲線の半径、`spiral` = 緩和曲線の長さ(0 なら円曲線だけ)。始点と終点は 0 でよい
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Ip {
    pub x: f64,
    pub y: f64,
    pub radius: f64,
    pub spiral: f64,
}

/// 平面線形。`sta0` は起点の測点(m)、`pitch` は測点の間隔(m)
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Alignment {
    pub ips: Vec<Ip>,
    pub sta0: f64,
    pub pitch: f64,
}

/// 縦断の変曲点。`sta` は線形と同じ測点(m)、`curve` は縦断曲線の長さ(m)
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pvi {
    pub sta: f64,
    pub z: f64,
    pub curve: f64,
}

#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub pvis: Vec<Pvi>,
}

/// 横断の組み立て(車道・路肩・法面・側溝)
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Corridor {
    /// 片側の車道幅 m
    pub lane: f64,
    pub shoulder: f64,
    /// 車道の横断勾配(m/m)
    pub crossfall: f64,
    /// 法面勾配 1 : n(切土・盛土)
    pub cut_slope: f64,
    pub fill_slope: f64,
    /// 側溝の底幅 m(0 で側溝なし。切土側だけ)
    pub ditch: f64,
    /// 土量変化率 C(締固め後 / 地山)
    pub c: f64,
    /// 横断図に出す測点(起点からの距離 m)
    pub cross_at: f64,
}

impl Default for Corridor {
    fn default() -> Self {
        Corridor {
            lane: 3.0,
            shoulder: 0.75,
            crossfall: 0.02,
            cut_slope: 1.0,
            fill_slope: 1.5,
            ditch: 0.6,
            c: 0.9,
            cross_at: 0.0,
        }
    }
}

pub fn register(doc: &mut Document) {
    let c = |n: &str| ComponentInfo::new(n, PLUGIN);
    [
        doc.register::<Tin>(c("Tin")),
        doc.register::<Alignment>(c("Alignment")),
        doc.register::<Profile>(c("Profile")),
        doc.register::<Corridor>(c("Corridor")),
    ]
    .into_iter()
    .collect::<daidalos_core::Result<()>>()
    .expect("土木の component は重複しない");
}

/// 一番新しい(ID が最大の)要素の値。同じ名前で作り直すと新しいほうが効く
fn latest<T: daidalos_core::Data + Clone>(doc: &Document) -> Option<(ElementId, T)> {
    doc.query::<(&ElementId, &T)>()
        .iter()
        .max_by_key(|x| *x.0)
        .map(|(i, v)| (*i, v.clone()))
}

/// 現況地盤の TIN(名前が「造成面」でないもののうち最新)
pub fn ground(doc: &Document) -> Option<(ElementId, Tin)> {
    let name = |i: ElementId| {
        doc.get::<daidalos_core::components::Name>(i)
            .map_or(String::new(), |n| n.0.clone())
    };
    doc.query::<(&ElementId, &Tin)>()
        .iter()
        .filter(|(i, _)| name(**i) != "造成面")
        .max_by_key(|x| *x.0)
        .map(|(i, v)| (*i, v.clone()))
}

pub fn alignment(doc: &Document) -> Option<(ElementId, Alignment)> {
    latest(doc)
}

pub fn profile(doc: &Document) -> Option<Profile> {
    latest::<Profile>(doc).map(|x| x.1)
}

pub fn corridor(doc: &Document) -> Option<(ElementId, Corridor)> {
    latest(doc)
}

/// 線形・縦断・コリドー・地盤がそろっていれば、計算した横断と土量
pub struct Road {
    pub align: align::Built,
    pub profile: Profile,
    pub corridor: Corridor,
    pub ground: tin::Surface,
    pub sections: Vec<section::Section>,
    pub volume: section::Volume,
}

pub fn road(doc: &Document) -> Option<Road> {
    let built = align::build(&alignment(doc)?.1).ok()?;
    let (profile, corridor) = (profile(doc)?, corridor(doc)?.1);
    let ground = tin::Surface::new(&ground(doc)?.1);
    let sections = section::sections(&built, &profile, &corridor, &ground);
    if sections.len() < 2 {
        return None;
    }
    let volume = section::volume(&sections, corridor.c);
    Some(Road {
        align: built,
        profile,
        corridor,
        ground,
        sections,
        volume,
    })
}

/// 手元で確かめる合成の地形: 丘と谷のなだらかな地形(格子 `n` × `n`、間隔 `d` m)。LandXML の例の元にもなる
pub fn synthetic_terrain(n: usize, d: f64) -> Vec<[f64; 3]> {
    let mut v = Vec::new();
    for j in 0..n {
        for i in 0..n {
            let (x, y) = (i as f64 * d, j as f64 * d);
            // ゆるい傾斜 + 2 つの丘 + 谷。小さなゆらぎは決定的
            let hill =
                |cx: f64, cy: f64, h: f64, r: f64| h * (-((x - cx).powi(2) + (y - cy).powi(2)) / (2.0 * r * r)).exp();
            let z = 24.0 - 0.012 * x + 0.004 * y + hill(130.0, 170.0, 9.0, 55.0) + hill(330.0, 90.0, 11.0, 60.0)
                - hill(240.0, 150.0, 5.0, 45.0)
                + 0.15 * ((x * 0.31).sin() + (y * 0.27).cos());
            v.push([x, y, z]);
        }
    }
    v
}
