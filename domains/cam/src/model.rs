//! CAM のデータ: 段取り(素材・原点・機械)・工具ライブラリ・工程。値は mm・部品の座標。

use daidalos_core::bevy_ecs::component::Component;
use daidalos_core::{ComponentInfo, Document, ElementId, bevy_ecs};
use serde::{Deserialize, Serialize};

pub const PLUGIN: &str = "dd.cam";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tool {
    pub no: u32,
    pub name: String,
    /// face_mill・end_mill・center_drill・drill
    pub kind: String,
    pub dia: f64,
    pub flutes: u32,
    pub rpm: f64,
    /// 送り mm/min
    pub feed: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum OpKind {
    /// 面削り。`z` まで(部品の上面)、strategy は zigzag・oneway
    Face {
        strategy: String,
        z: f64,
        stepover: f64,
        step_down: f64,
    },
    /// 輪郭。`source` のスケッチの外形。side は outside・inside・on
    Contour {
        source: String,
        side: String,
        bottom: f64,
        comp: bool,
        step_down: f64,
    },
    /// ポケット。strategy は spiral・zigzag。`islands` のスケッチの輪を島として避ける
    Pocket {
        source: String,
        islands: Vec<String>,
        floor: f64,
        strategy: String,
        stepover: f64,
        step_down: f64,
    },
    /// 穴あけ(穴は B-rep の円筒面から自動で拾う)。cycle は G81・G83
    Drill { cycle: String, peck: f64, depth: f64 },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Op {
    pub name: String,
    pub tool: u32,
    pub kind: OpKind,
}

#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CamJob {
    pub name: String,
    /// 部品の要素
    pub part: ElementId,
    pub stock_min: [f64; 3],
    pub stock_max: [f64; 3],
    /// ワーク原点 G54(部品の座標)
    pub g54: [f64; 3],
    pub machine: String,
    pub fixture: String,
    pub tools: Vec<Tool>,
    pub ops: Vec<Op>,
}

pub fn register(doc: &mut Document) {
    doc.register::<CamJob>(ComponentInfo::new("CamJob", PLUGIN))
        .expect("CamJob は重複しない");
}

pub fn job_of(doc: &Document) -> Option<(ElementId, CamJob)> {
    doc.query::<(&ElementId, &CamJob)>()
        .iter()
        .map(|(i, j)| (*i, j.clone()))
        .min_by_key(|(i, _)| *i)
}

/// 標準の工具ライブラリ
pub fn default_tools() -> Vec<Tool> {
    let t = |no, name: &str, kind: &str, dia, flutes, rpm, feed| Tool {
        no,
        name: name.into(),
        kind: kind.into(),
        dia,
        flutes,
        rpm,
        feed,
    };
    vec![
        t(1, "フェイスミル φ63", "face_mill", 63.0, 6, 1200.0, 900.0),
        t(2, "エンドミル φ10 4 枚", "end_mill", 10.0, 4, 3500.0, 700.0),
        t(3, "センタードリル φ3", "center_drill", 3.0, 2, 3000.0, 150.0),
        t(4, "ドリル φ6.5", "drill", 6.5, 2, 2200.0, 220.0),
    ]
}

impl CamJob {
    pub fn tool(&self, no: u32) -> Option<&Tool> {
        self.tools.iter().find(|t| t.no == no)
    }

    pub fn clearance(&self) -> f64 {
        self.stock_max[2] + 10.0
    }

    pub fn next_op_name(&self) -> String {
        format!("Op{}", (self.ops.len() + 1) * 10)
    }
}
