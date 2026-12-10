//! 土木 `dd.civil`: TIN・平面線形(IP 法)・縦断・コリドー(横断)・造成・土量(平均断面法とマスカーブ)・LandXML 書き出し。
//! すべての変更は `daidalos_command::execute`(= `Host::execute`)を通る。座標は m、x = 東、y = 北。

pub mod align;
mod cmd;
pub mod contour;
pub mod earthwork;
pub mod grade;
mod item;
pub mod landxml;
mod layout;
mod qty;
pub mod section;
pub mod sheets;
mod sheets2;
mod surf_cmd;
pub mod surface;
pub mod tin;
mod view;
pub mod works;

pub use cmd::{COMMANDS, Civil, civil};
pub use item::item_view;
pub use sheets::{KINDS as SHEET_KINDS, build as sheet_of};
pub use view::{panel, sheet};
pub use works::{Bridge, Culvert, Lamp, RetWall};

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

/// サーフェスの表示(スタイル)。TIN と同じ要素に付き、無ければ既定。等高線の間隔・主曲線・ラベル・平滑化と、面の色分け
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SurfaceStyle {
    /// 面の表示: elevation(標高)/ slope(勾配)/ aspect(斜面方向)/ triangles(三角網)/ none
    pub mode: String,
    pub contours: bool,
    pub interval: f64,
    /// 主曲線(太線・ラベル)は何本ごとか
    pub major: u32,
    pub labels: bool,
    /// 平滑化の回数(0 で折れ線のまま)
    pub smooth: u32,
    /// これより短い開いた等高線を捨てる m
    pub min_len: f64,
    /// これより小さい閉じた等高線を捨てる m²
    pub min_area: f64,
    /// 出す標高の範囲 [下, 上]
    pub range: Option<[f64; 2]>,
}

impl Default for SurfaceStyle {
    fn default() -> Self {
        SurfaceStyle {
            mode: "elevation".into(),
            contours: true,
            interval: 1.0,
            major: 5,
            labels: true,
            smooth: 0,
            min_len: 0.0,
            min_area: 0.0,
            range: None,
        }
    }
}

/// サーフェス間の土量の設定(既存地盤 → 計画面)。結果は表示のたびに計算する
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Earthwork {
    /// 既存地盤・計画面のサーフェスの名前
    pub from: String,
    pub to: String,
    /// 計算の格子 m
    pub cell: f64,
    /// 範囲(多角形。空なら全体)
    pub region: Vec<[f64; 2]>,
    /// 土量変化率 L(ほぐし)・C(締固め)
    pub l: f64,
    pub c: f64,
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
    /// 土量変化率 L(ほぐした土 / 地山)
    #[serde(default = "default_l")]
    pub l: f64,
    /// 横断図に出す測点(起点からの距離 m)
    pub cross_at: f64,
    /// 舗装構成(上から。名前と厚さ m)。横断図・数量・舗装の要素に使う
    #[serde(default = "default_layers")]
    pub layers: Vec<(String, f64)>,
}

fn default_l() -> f64 {
    1.2
}

fn default_layers() -> Vec<(String, f64)> {
    [("表層", 0.05), ("基層", 0.05), ("上層路盤", 0.15), ("下層路盤", 0.25)]
        .map(|(n, t)| (n.to_string(), t))
        .to_vec()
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
            l: 1.2,
            cross_at: 0.0,
            layers: default_layers(),
        }
    }
}

pub fn register(doc: &mut Document) {
    let c = |n: &str| ComponentInfo::new(n, PLUGIN);
    [
        doc.register::<Tin>(c("Tin").coords(&[("points", daidalos_core::Coord::XyzList)])),
        doc.register::<SurfaceStyle>(c("SurfaceStyle")),
        doc.register::<Earthwork>(c("Earthwork")),
        doc.register::<Alignment>(c("Alignment")),
        doc.register::<Profile>(c("Profile")),
        doc.register::<Corridor>(c("Corridor")),
        doc.register::<Bridge>(c("Bridge")),
        doc.register::<RetWall>(c("RetWall")),
        doc.register::<Culvert>(c("Culvert")),
        doc.register::<Lamp>(c("Lamp")),
    ]
    .into_iter()
    .collect::<daidalos_core::Result<()>>()
    .expect("土木の component は重複しない");
}

/// 一番新しい(ID が最大の)要素の値。同じ名前で作り直すと新しいほうが効く
pub(crate) fn latest<T: daidalos_core::Data + Clone>(doc: &Document) -> Option<(ElementId, T)> {
    doc.query::<(&ElementId, &T)>()
        .iter()
        .max_by_key(|x| *x.0)
        .map(|(i, v)| (*i, v.clone()))
}

/// 計画面(造成面・計画面で始まる名前)。現況地盤からは除く
pub fn is_design_name(n: &str) -> bool {
    n.starts_with("造成面") || n.starts_with("計画面")
}

/// 現況地盤の TIN(名前が「造成面」でないもののうち最新)
pub fn ground(doc: &Document) -> Option<(ElementId, Tin)> {
    let name = |i: ElementId| {
        doc.get::<daidalos_core::components::Name>(i)
            .map_or(String::new(), |n| n.0.clone())
    };
    doc.query::<(&ElementId, &Tin)>()
        .iter()
        .filter(|(i, _)| !is_design_name(&name(**i)))
        .max_by_key(|x| *x.0)
        .map(|(i, v)| (*i, v.clone()))
}

/// 要素のサーフェススタイル(無ければ既定)
pub fn style_of(doc: &Document, id: ElementId) -> SurfaceStyle {
    doc.get::<SurfaceStyle>(id).cloned().unwrap_or_default()
}

/// すべてのサーフェス(ID 順)
pub fn surfaces(doc: &Document) -> Vec<(ElementId, String, Tin)> {
    let mut v: Vec<_> = doc
        .query::<(&ElementId, &Tin)>()
        .iter()
        .map(|(i, t)| {
            (
                *i,
                doc.get::<daidalos_core::components::Name>(*i)
                    .map_or(String::new(), |n| n.0.clone()),
                t.clone(),
            )
        })
        .collect();
    v.sort_by_key(|x| x.0);
    v
}

/// 名前でサーフェスを探す(空なら `None`)
pub fn surface_named(doc: &Document, name: &str) -> Option<(ElementId, Tin)> {
    surfaces(doc)
        .into_iter()
        .rev()
        .find(|s| s.1 == name)
        .map(|s| (s.0, s.2))
}

/// 最新のサーフェス間土量の設定
pub fn earthwork(doc: &Document) -> Option<(ElementId, Earthwork)> {
    latest(doc)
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
    pub style: SurfaceStyle,
    pub sections: Vec<section::Section>,
    pub volume: section::Volume,
    pub bridges: Vec<Bridge>,
    pub walls: Vec<RetWall>,
    /// 表題欄の工事名と脚注(`civil.project`。無ければ空)
    pub title: String,
    pub note: String,
}

pub fn road(doc: &Document) -> Option<Road> {
    let built = align::build(&alignment(doc)?.1).ok()?;
    let (profile, corridor) = (profile(doc)?, corridor(doc)?.1);
    let (gid, gtin) = ground(doc)?;
    let (ground, style) = (tin::Surface::new(&gtin), style_of(doc, gid));
    let bridges: Vec<Bridge> = doc.query::<&Bridge>().iter().cloned().collect();
    let walls: Vec<RetWall> = doc.query::<&RetWall>().iter().cloned().collect();
    let spans: Vec<(f64, f64, f64)> = walls.iter().map(|w| (w.from, w.to, w.side)).collect();
    let mut sections = section::sections_with(&built, &profile, &corridor, &ground, &spans);
    if sections.len() < 2 {
        return None;
    }
    // 橋の区間は盛土も切土もない(橋台の位置より内側は土工から外す)
    for s in &mut sections {
        if bridges.iter().any(|b| s.s > b.from + 1e-6 && s.s < b.to - 1e-6) {
            (s.cut, s.fill) = (0.0, 0.0);
        }
    }
    let volume = section::volume(&sections, corridor.c);
    Some(Road {
        align: built,
        profile,
        corridor,
        ground,
        style,
        sections,
        volume,
        bridges,
        walls,
        title: daidalos_core::components::project_text(doc, daidalos_core::components::PROJECT_TITLE),
        note: daidalos_core::components::project_text(doc, daidalos_core::components::PROJECT_NOTE),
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

/// 谷をまたぐ路線の合成地形(M14): 南北に谷(沢)が走り、東西に丘がある。格子 `nx` × `ny`、間隔 `d` m
pub fn valley_terrain(nx: usize, ny: usize, d: f64) -> Vec<[f64; 3]> {
    let mut v = Vec::new();
    for j in 0..ny {
        for i in 0..nx {
            let (x, y) = (i as f64 * d, j as f64 * d);
            let hill =
                |cx: f64, cy: f64, h: f64, r: f64| h * (-((x - cx).powi(2) + (y - cy).powi(2)) / (2.0 * r * r)).exp();
            // 谷は x = 250 付近を北へ少し振れながら通り、底は標高 12 m 前後
            let gx = 250.0 + 0.12 * (y - 150.0);
            let gully = 13.0 * (-((x - gx).powi(2)) / (2.0 * 32.0 * 32.0)).exp();
            let z = 30.0 - 0.006 * x + 0.008 * y + hill(100.0, 200.0, 8.0, 45.0) + hill(410.0, 90.0, 9.0, 50.0) - gully
                + 0.05 * ((x * 0.11).sin() + (y * 0.09).cos());
            v.push([x, y, z]);
        }
    }
    v
}

/// 平面の点に最も近い線形上の位置。起点からの距離 `s`(m)と、線形からの横距離(m、右が正)。線形がなければ `None`
pub fn station_at(doc: &Document, p: [f64; 2]) -> Option<(f64, f64)> {
    let built = align::build(&alignment(doc)?.1).ok()?;
    let n = (built.length / 0.25).ceil().max(1.0) as usize;
    let (s, _) = (0..=n)
        .map(|i| {
            let s = built.length * i as f64 / n as f64;
            let q = built.at(s).0;
            (s, (q[0] - p[0]).powi(2) + (q[1] - p[1]).powi(2))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))?;
    let (q, th) = built.at(s);
    // 右向きの法線 (sin θ, -cos θ) への射影
    let off = (p[0] - q[0]) * th.sin() - (p[1] - q[1]) * th.cos();
    Some((s, off))
}
