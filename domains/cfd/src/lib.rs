//! 流体 `dd.cfd`: 建物の内部空間を解析領域にして、給気・排気の境界条件と設備の発熱源を置き、ボクセル格子に焼いて、
//! 格子ボルツマン法(D3Q19・Smagorinsky の LES)で風を、定常の対流拡散で温度を解く(浮力は Boussinesq 近似で風に戻す)。
//! 結果は断面のコンター・流線・プローブで見る。解く部分は CPU(rayon)。GPU への移植は未実装。

mod cmd;
pub mod lbm;
mod model;
mod view;

pub use cmd::{COMMANDS, Cfd};
pub use model::{Model, Run, build, solve};
pub use view::{panel, sheet, side_panel, turbo};

use daidalos_core::bevy_ecs;
use daidalos_core::bevy_ecs::component::Component;
use daidalos_core::{ComponentInfo, Document, ElementId};
use serde::{Deserialize, Serialize};

pub const PLUGIN: &str = "dd.cfd";

/// 解析領域(m)と格子の間隔。`quantity`・`slice_z`・`stream` は結果の見せ方(断面の高さ、風速か温度か、流線を重ねるか)
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CfdDomain {
    pub min: [f64; 3],
    pub max: [f64; 3],
    pub cell: f64,
    #[serde(default = "speed")]
    pub quantity: String,
    #[serde(default = "slice")]
    pub slice_z: f64,
    #[serde(default)]
    pub stream: bool,
}

fn speed() -> String {
    "speed".into()
}

fn slice() -> f64 {
    1.5
}

/// 境界条件。`role` は supply(給気)・exhaust(排気)。`at` を中心とする箱 `size`(厚さ 0 なら 1 層)の格子が対象で、
/// 風量 `flow`(m³/h)をその面積で割った速さで `dir` の向きに吹き出す。`temp` は給気温度(℃)
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BoundaryCondition {
    pub role: String,
    pub label: String,
    pub at: [f64; 3],
    pub size: [f64; 3],
    pub dir: [f64; 3],
    pub flow: f64,
    pub temp: f64,
}

/// 発熱源。`at` を中心とする箱 `size` の表面の流体の格子に、`kw` を均等に与える
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HeatSource {
    pub kw: f64,
    pub at: [f64; 3],
    pub size: [f64; 3],
}

/// 解析の結果。格子は x が最も速く動く。速度は m/s、温度は ℃。`residual` は 100 ステップごとの速度場の相対変化
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CfdResult {
    pub n: [usize; 3],
    pub origin: [f64; 3],
    pub cell: f64,
    pub flags: Vec<u8>,
    pub u: Vec<f32>,
    pub v: Vec<f32>,
    pub w: Vec<f32>,
    pub temp: Vec<f32>,
    pub residual: Vec<f32>,
    pub steps: usize,
    pub seconds: f64,
    pub converged: bool,
    /// 解いた物理時間(s)
    pub physical_s: f64,
}

impl CfdResult {
    pub fn idx(&self, x: usize, y: usize, z: usize) -> usize {
        (z * self.n[1] + y) * self.n[0] + x
    }

    pub fn speed(&self, i: usize) -> f32 {
        (self.u[i] * self.u[i] + self.v[i] * self.v[i] + self.w[i] * self.w[i]).sqrt()
    }

    /// 点(m)を含む格子(領域の外なら None)
    pub fn cell_of(&self, p: [f64; 3]) -> Option<usize> {
        let mut c = [0usize; 3];
        for k in 0..3 {
            let f = ((p[k] - self.origin[k]) / self.cell).floor();
            if f < 0.0 || f >= self.n[k] as f64 {
                return None;
            }
            c[k] = f as usize;
        }
        Some(self.idx(c[0], c[1], c[2]))
    }
}

/// プローブ: 点の値。解析のたびに履歴(100 ステップごと)を足す
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CfdProbe {
    pub name: String,
    pub at: [f64; 3],
    pub speed: Vec<f32>,
    pub temp: Vec<f32>,
}

pub fn register(doc: &mut Document) {
    let c = |n: &str| ComponentInfo::new(n, PLUGIN);
    [
        doc.register::<CfdDomain>(c("CfdDomain")),
        doc.register::<BoundaryCondition>(c("BoundaryCondition").coords(&[("at", daidalos_core::Coord::Xyz)])),
        doc.register::<HeatSource>(c("HeatSource").coords(&[("at", daidalos_core::Coord::Xyz)])),
        doc.register::<CfdResult>(c("CfdResult")),
        doc.register::<CfdProbe>(c("CfdProbe").coords(&[("at", daidalos_core::Coord::Xyz)])),
    ]
    .into_iter()
    .collect::<daidalos_core::Result<()>>()
    .expect("流体の component は重複しない");
}

/// 解析領域の要素(なければ None)
pub fn domain(doc: &Document) -> Option<(ElementId, CfdDomain)> {
    doc.query::<(&ElementId, &CfdDomain)>()
        .iter()
        .min_by_key(|(i, _)| **i)
        .map(|(i, d)| (*i, d.clone()))
}

pub fn result(doc: &Document) -> Option<(ElementId, CfdResult)> {
    doc.query::<(&ElementId, &CfdResult)>()
        .iter()
        .min_by_key(|(i, _)| **i)
        .map(|(i, r)| (*i, r.clone()))
}
