//! 工場の設備カタログ・component・形状・保守エリア・スナップ。

use std::sync::OnceLock;

use daidalos_core::bevy_ecs::component::Component;
use daidalos_core::components::{Kind, Transform, Zone};
use daidalos_core::{ComponentInfo, Document, ElementId, bevy_ecs};
use daidalos_dag::{Dag, DagError};
use daidalos_geom::{Profile, Spec};
use serde::{Deserialize, Serialize};

pub const PLUGIN: &str = "dd.factory";

type P = [f64; 2];

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Clear {
    pub front: f64,
    pub back: f64,
    pub side: f64,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Cycle {
    pub mean: f64,
    pub sd: f64,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Conn {
    /// electric / cooling / air
    pub kind: String,
    pub pos: P,
    pub dia: f64,
}

/// 設備カタログの 1 件(`catalog/equipment/*.toml`)
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Catalog {
    pub id: String,
    pub name: String,
    pub role: String,
    pub size: [f64; 3],
    pub mass: f64,
    pub power: f64,
    pub clearance: Clear,
    pub cycle: Cycle,
    #[serde(default)]
    pub connections: Vec<Conn>,
}

/// カタログ ID の一覧(`fac.place` の選択肢)
pub const CATALOG_IDS: [&str; 12] = [
    "nc-lathe",
    "machining-center",
    "press-200t",
    "injection-molder",
    "washer",
    "inspection",
    "conveyor",
    "pallet-rack",
    "pump-11kw",
    "pump-37kw",
    "pump-75kw",
    "compressor-132kw",
];

/// 組み込みのカタログ(バイナリに埋め込む)
pub fn catalog() -> &'static [Catalog] {
    static C: OnceLock<Vec<Catalog>> = OnceLock::new();
    macro_rules! load {
        ($($f:literal),*) => { vec![$(toml::from_str::<Catalog>(include_str!(concat!("../../../catalog/equipment/", $f, ".toml"))).expect($f)),*] };
    }
    C.get_or_init(|| {
        load!(
            "nc-lathe",
            "machining-center",
            "press-200t",
            "injection-molder",
            "washer",
            "inspection",
            "conveyor",
            "pallet-rack",
            "pump-11kw",
            "pump-37kw",
            "pump-75kw",
            "compressor-132kw"
        )
    })
}

pub fn catalog_item(id: &str) -> Option<&'static Catalog> {
    catalog().iter().find(|c| c.id == id)
}

/// 設備。位置・向きは `Transform`(寸法の中心の平面位置、床の高さ、z 軸まわりの回転)
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Equipment {
    pub catalog_id: String,
    pub tag: String,
    /// 幅 × 奥行 × 高さ(m)。置いたときにカタログの値を写す(個別に変えられる)
    pub size: [f64; 3],
}

/// 動線(搬送経路)
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FlowPath {
    pub points: Vec<P>,
    /// 搬送 / 人
    pub kind: String,
}

/// DES の結果(設備ごと。`line_*` はライン全体の値を各設備に写したもの)
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DesResult {
    /// 稼働率 0〜1
    pub util: f64,
    /// 平均待ち時間(s)
    pub wait: f64,
    /// この設備を通った数 / 時間
    pub throughput: f64,
    /// 下流が詰まって止まっていた割合
    pub blocked: f64,
    pub processed: u32,
    pub line_tph: f64,
    pub wip: f64,
    pub lead: f64,
    pub seed: u64,
    pub duration: f64,
}

pub fn register(doc: &mut Document) {
    let c = |n: &str| ComponentInfo::new(n, PLUGIN);
    [
        doc.register::<Equipment>(c("Equipment")),
        doc.register::<FlowPath>(
            c("Flow")
                .unit(daidalos_units::Unit::M)
                .coords(&[("points", daidalos_core::Coord::XyList)]),
        ),
        doc.register::<DesResult>(c("DesResult")),
        doc.register::<Zone>(c("Clearance").unit(daidalos_units::Unit::M)),
    ]
    .into_iter()
    .collect::<daidalos_core::Result<()>>()
    .expect("工場の component は重複しない");
}

/// 導出: 保守エリア(`Clearance`)、DES 結果の色(`Tint`)
pub fn rules(dag: &mut Dag, doc: &Document) -> Result<(), DagError> {
    dag.derive(doc, "clearance", PLUGIN, &["Equipment", "Transform"], |d, id| {
        let (e, t) = (d.get::<Equipment>(id)?, d.get::<Transform>(id)?);
        Some(Zone(zone(e, t).to_vec()))
    })?;
    dag.derive(doc, "des_tint", PLUGIN, &["DesResult"], |d, id| {
        Some(daidalos_core::components::Tint(util_color(
            d.get::<DesResult>(id)?.util,
        )))
    })
}

/// 稼働率の色: 低 = 緑、中 = 黄、高 = 赤
pub fn util_color(u: f64) -> [f32; 4] {
    let u = u.clamp(0.0, 1.0) as f32;
    let (g, y, r) = ([0.20, 0.68, 0.36], [0.96, 0.80, 0.18], [0.86, 0.20, 0.16]);
    let (a, b, t) = if u < 0.5 {
        (g, y, u * 2.0)
    } else {
        (y, r, (u - 0.5) * 2.0)
    };
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
        1.0,
    ]
}

/// 形状が読む component
pub const GEOM_INPUTS: [&str; 2] = ["Equipment", "Transform"];

/// 設備の箱(段 A)。`Equipment` を持つ設備だけ。持たない設備(testkit の factory2)は testkit が作る
pub fn spec(doc: &Document, id: ElementId) -> Option<Spec> {
    if doc.get::<Kind>(id)? != &Kind::Equipment {
        return None;
    }
    let (e, t) = (doc.get::<Equipment>(id)?, doc.get::<Transform>(id)?);
    let p = t.translation;
    Some(Spec::Prism {
        profile: Profile::Rect {
            w: e.size[0],
            h: e.size[1],
        },
        start: p,
        end: [p[0], p[1], p[2] + e.size[2]],
        roll: t.rotation_z,
    })
}

fn rot(p: P, a: f64) -> P {
    let (c, s) = (a.cos(), a.sin());
    [p[0] * c - p[1] * s, p[0] * s + p[1] * c]
}

fn place(t: &Transform, local: &[P]) -> Vec<P> {
    local
        .iter()
        .map(|p| {
            let r = rot(*p, t.rotation_z);
            [t.translation[0] + r[0], t.translation[1] + r[1]]
        })
        .collect()
}

/// 設備の底面の 4 隅(反時計回り)
pub fn footprint(e: &Equipment, t: &Transform) -> [P; 4] {
    let (w, d) = (e.size[0] / 2.0, e.size[1] / 2.0);
    place(t, &[[-w, -d], [w, -d], [w, d], [-w, d]])
        .try_into()
        .expect("4 点")
}

/// 保守エリア(機械の底面に前・後・側の余白を足した矩形。前面は局所 -Y)
pub fn zone(e: &Equipment, t: &Transform) -> [P; 4] {
    let c = catalog_item(&e.catalog_id)
        .map_or(
            &Clear {
                front: 1.0,
                back: 0.5,
                side: 0.5,
            },
            |c| &c.clearance,
        )
        .clone();
    let (w, d) = (e.size[0] / 2.0 + c.side, e.size[1] / 2.0);
    place(
        t,
        &[[-w, -d - c.front], [w, -d - c.front], [w, d + c.back], [-w, d + c.back]],
    )
    .try_into()
    .expect("4 点")
}

/// 外接箱 (min, max)
pub fn bbox(p: &[P]) -> (P, P) {
    let mut b = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for q in p {
        for k in 0..2 {
            b.0[k] = b.0[k].min(q[k]);
            b.1[k] = b.1[k].max(q[k]);
        }
    }
    b
}

/// 凸多角形どうしが重なるか(分離軸。接するだけは重ならない)
pub fn overlap(a: &[P], b: &[P]) -> bool {
    for poly in [a, b] {
        for i in 0..poly.len() {
            let (p, q) = (poly[i], poly[(i + 1) % poly.len()]);
            let n = [q[1] - p[1], p[0] - q[0]];
            let range = |s: &[P]| {
                s.iter()
                    .map(|v| v[0] * n[0] + v[1] * n[1])
                    .fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), x| (l.min(x), h.max(x)))
            };
            let (ra, rb) = (range(a), range(b));
            let len = n[0].hypot(n[1]).max(1e-12);
            if ra.1.min(rb.1) - ra.0.max(rb.0) <= 1e-6 * len {
                return false;
            }
        }
    }
    true
}

/// 設備(`Equipment` を持つもの)の一覧(ID 順)
pub fn equipment(doc: &Document) -> Vec<(ElementId, Equipment, Transform)> {
    let mut v: Vec<_> = doc
        .query::<(&ElementId, &Equipment, &Transform)>()
        .iter()
        .map(|(i, e, t)| (*i, e.clone(), *t))
        .collect();
    v.sort_by_key(|x| x.0);
    v
}

/// スナップ後の中心: x・y それぞれで、中心と左右(上下)の辺が `refs`(通り芯・壁面・他の設備の辺・保守エリアの縁)に
/// 許容 `tol` 内で最も近いものへそろえる
pub fn snap_center(c: P, half: P, refs: [&[f64]; 2], tol: f64) -> P {
    let mut out = c;
    for k in 0..2 {
        let mut best: Option<f64> = None;
        for r in refs[k] {
            for off in [0.0, -half[k], half[k]] {
                let d = r - (c[k] + off);
                if d.abs() <= tol && best.is_none_or(|b| d.abs() < b.abs()) {
                    best = Some(d);
                }
            }
        }
        out[k] += best.unwrap_or(0.0);
    }
    out
}
