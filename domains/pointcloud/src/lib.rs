//! 点群 `dd.pointcloud`: PLY・LAS の読み込み、八分木(LOD)への変換、フィルタ、RANSAC の柱の当てはめ、設計との差分(ヒートマップ)。
//! すべての変更は `daidalos_command::execute`(= `Host::execute`)を通る。

mod cmd;
pub mod e57;
pub mod filter;
pub mod fit;
pub mod io;
pub mod octree;
pub mod synthetic;
mod view;

pub use cmd::{COMMANDS, Pointcloud, heat_color, pc_dir, prepare};
pub use view::{panel, plan_items};

use daidalos_core::bevy_ecs::component::Component;
use daidalos_core::{ComponentInfo, Document, ElementId, bevy_ecs};
use serde::{Deserialize, Serialize};

pub const PLUGIN: &str = "dd.pointcloud";

/// 点群(x, y, z は m。色は 0〜255 で、無いときは空)
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cloud {
    pub pts: Vec<[f64; 3]>,
    pub rgb: Vec<[u8; 3]>,
}

impl Cloud {
    pub fn bounds(&self) -> ([f64; 3], [f64; 3]) {
        let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
        for p in &self.pts {
            for k in 0..3 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
        if self.pts.is_empty() {
            return ([0.0; 3], [0.0; 3]);
        }
        (lo, hi)
    }

    pub fn subset(&self, keep: &[bool]) -> Cloud {
        let mut c = Cloud::default();
        for (i, p) in self.pts.iter().enumerate() {
            if keep[i] {
                c.pts.push(*p);
                if let Some(r) = self.rgb.get(i) {
                    c.rgb.push(*r);
                }
            }
        }
        c
    }
}

/// 点群の表示設定(Point Cloud Manager・表示設定)
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PcDisplay {
    pub visible: bool,
    /// "rgb"(色)/ "height"(標高で彩色)/ "mono"(単色)
    pub color_mode: String,
    /// 点の大きさ(m。平面図上)
    pub point_size: f64,
    /// 読む点数の上限(密度)
    pub density: usize,
    /// 標高の範囲外を隠す(下, 上 m)
    pub z_clip: Option<[f64; 2]>,
    /// 領域(x0, y0, x1, y1 m)の外を読まない
    pub region: Option<[f64; 4]>,
}

impl Default for PcDisplay {
    fn default() -> Self {
        Self {
            visible: true,
            color_mode: "rgb".into(),
            point_size: 0.1,
            density: 150_000,
            z_clip: None,
            region: None,
        }
    }
}

/// ドキュメントの点群への参照。点そのものはファイル(元の点群と八分木)にあり、ドキュメントには入れない
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PointCloud {
    pub source: String,
    pub octree: String,
    pub count: u64,
    pub min: [f64; 3],
    pub max: [f64; 3],
    /// 設計との差の許容(m)
    pub tol: f64,
    /// 設計との差を点の色で出すか
    pub heat: bool,
    #[serde(default)]
    pub display: PcDisplay,
}

/// 点群から当てはめた柱(`pc.fit`)。形状は `shape`: "box"(角柱 w × d、向き rot)か "cylinder"(直径 w)
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PcColumn {
    pub center: [f64; 2],
    pub z0: f64,
    pub z1: f64,
    pub shape: String,
    pub w: f64,
    pub d: f64,
    pub rot: f64,
    pub score: f64,
}

/// 設計の柱ごとの、点群から当てはめた柱との差(水平、mm)
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PcDeviation {
    pub dx_mm: f64,
    pub dy_mm: f64,
    pub mag_mm: f64,
    pub tol_mm: f64,
}

pub fn register(doc: &mut Document) {
    let c = |n: &str| ComponentInfo::new(n, PLUGIN);
    [
        doc.register::<PointCloud>(c("PointCloud")),
        doc.register::<PcDeviation>(c("PcDeviation")),
        doc.register::<PcColumn>(c("PcColumn")),
    ]
    .into_iter()
    .collect::<daidalos_core::Result<()>>()
    .expect("点群の component は重複しない");
}

/// 最新の点群
pub fn latest(doc: &Document) -> Option<(ElementId, PointCloud)> {
    doc.query::<(&ElementId, &PointCloud)>()
        .iter()
        .max_by_key(|x| *x.0)
        .map(|(i, p)| (*i, p.clone()))
}

/// 点群の要素の名前(ID 順)
pub fn cloud_names(doc: &Document) -> Vec<String> {
    let mut v: Vec<_> = doc
        .query::<(&ElementId, &daidalos_core::components::Name, &PointCloud)>()
        .iter()
        .map(|(i, n, _)| (*i, n.0.clone()))
        .collect();
    v.sort_by_key(|x| x.0);
    v.into_iter().map(|x| x.1).collect()
}

/// 開いた八分木の置き場(同じファイルを毎フレーム開き直さない)
pub fn open_octree(path: &str) -> Result<std::sync::Arc<octree::Octree>, String> {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex, OnceLock};
    static C: OnceLock<Mutex<HashMap<String, Arc<octree::Octree>>>> = OnceLock::new();
    let mut m = C.get_or_init(Default::default).lock().expect("lock");
    if let Some(o) = m.get(path) {
        return Ok(o.clone());
    }
    let o = Arc::new(octree::Octree::open(path)?);
    m.insert(path.into(), o.clone());
    Ok(o)
}
