//! プラントの component と、形状(`Shape` を押し出す段 A)。

use std::collections::BTreeMap;

use daidalos_core::bevy_ecs::component::Component;
use daidalos_core::{ComponentInfo, Document, ElementId, bevy_ecs};
use daidalos_geom::{Profile, Spec};
use serde::{Deserialize, Serialize};

pub const PLUGIN: &str = "dd.plant";

/// プラントの部品・機器の分類と符号。`cls` は column / drum / hx / tank / pump / comp / reactor / nozzle / valve /
/// elbow / tee / flange / support / stair / ladder / rail / grating / tray / panel / foundation / bund / instrument / room など
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Part {
    pub cls: String,
    pub tag: String,
    /// 機器リストの項目(service・dim・dp・mat・kg・kw など)
    #[serde(default)]
    pub attrs: BTreeMap<String, String>,
}

/// 断面を `a`→`b` に押し出す形状(段 A)。`Kind::Pipe`・柱・梁は testkit の `Line` が形状を作るので持たない
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Shape {
    pub profile: Profile,
    pub a: [f64; 3],
    pub b: [f64; 3],
    #[serde(default)]
    pub roll: f64,
}

/// 配管ラインの情報(直管・継手・弁・サポートが持つ)
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PipeInfo {
    /// ライン番号(例 `P-1001-150-A1A-N`)
    pub line: String,
    /// 配管仕様(クラス)
    pub spec: String,
    /// 呼び径(mm)
    pub dn: f64,
    pub fluid: String,
    pub from: String,
    pub to: String,
    pub insul: String,
    /// 設計温度(℃)・設計圧力(kPaG)
    pub temp: f64,
    pub press: f64,
}

/// 機器のノズル
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Nozzle {
    pub mark: String,
    pub dn: f64,
    pub rating: String,
    /// 機器の符号
    pub equip: String,
    /// 先端(フランジ面)の位置と外向きの単位ベクトル
    pub at: [f64; 3],
    pub dir: [f64; 3],
    pub service: String,
}

/// 計器(タグ・機能・取り付くライン)
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Instr {
    pub tag: String,
    pub func: String,
    pub line: String,
    pub at: [f64; 3],
}

/// P&ID 上の機器の位置(用紙の座標)
#[derive(Component, Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pid {
    pub x: f64,
    pub y: f64,
}

pub fn register(doc: &mut Document) {
    let c = |n: &str| ComponentInfo::new(n, PLUGIN);
    [
        doc.register::<Part>(c("PlantPart")),
        doc.register::<Shape>(c("Shape").coords(&[("a", daidalos_core::Coord::Xyz), ("b", daidalos_core::Coord::Xyz)])),
        doc.register::<PipeInfo>(c("PipeInfo")),
        doc.register::<Nozzle>(c("Nozzle").coords(&[("at", daidalos_core::Coord::Xyz)])),
        doc.register::<Instr>(c("Instr").coords(&[("at", daidalos_core::Coord::Xyz)])),
        doc.register::<Pid>(c("Pid")),
    ]
    .into_iter()
    .collect::<daidalos_core::Result<()>>()
    .expect("プラントの component は重複しない");
}

/// 形状が読む component
pub const GEOM_INPUTS: [&str; 1] = ["Shape"];

pub fn spec(doc: &Document, id: ElementId) -> Option<Spec> {
    let s = doc.get::<Shape>(id)?;
    Some(Spec::Prism {
        profile: s.profile.clone(),
        start: s.a,
        end: s.b,
        roll: s.roll,
    })
}

/// 図面の表題欄などに出す文書の情報(`plant.add` の `meta` の attrs。title・pid_title)。無ければ空
pub fn meta(doc: &Document, key: &str) -> String {
    doc.query::<&Part>()
        .iter()
        .find(|p| p.cls == "meta")
        .and_then(|p| p.attrs.get(key).cloned())
        .unwrap_or_default()
}
