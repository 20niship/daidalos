//! 電気の component・導出(設備 → 回路)・受電と変圧器のまとめ方。

use daidalos_core::bevy_ecs::component::Component;
use daidalos_core::components::{Kind, Name, Transform};
use daidalos_core::{ComponentInfo, Document, ElementId, bevy_ecs};
use daidalos_dag::{Dag, DagError};
use daidalos_factory::{Equipment, catalog, catalog_item};

use crate::light::LightResult;
use serde::{Deserialize, Serialize};

pub const PLUGIN: &str = "dd.elec";

/// 低圧側の線間電圧(V)
pub const V2: f64 = 400.0;
/// 変圧器容量の標準(kVA)
pub const KVA: [f64; 11] = [
    50.0, 75.0, 100.0, 150.0, 200.0, 300.0, 500.0, 750.0, 1000.0, 1500.0, 2000.0,
];

/// 回路(導出)。工場の設備(`Equipment`、または名前がカタログに合う設備)1 台につき 1 つ。設備を足すと増える
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Circuit {
    pub load: String,
    pub kw: f64,
    pub pf: f64,
    pub x: f64,
    pub y: f64,
}

/// 受電点(高圧 6.6 kV)。`sc_mva` は受電点の短絡容量、`demand` は需要率
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Utility {
    pub kv: f64,
    pub sc_mva: f64,
    pub demand: f64,
    /// ケーブルの電圧降下の上限(%)
    pub max_vd: f64,
}

impl Default for Utility {
    fn default() -> Self {
        Utility {
            kv: 6.6,
            sc_mva: 250.0,
            demand: 0.7,
            max_vd: 2.0,
        }
    }
}

/// 変圧器(置いたもの)。置かないと、負荷から容量と台数を自動で決める
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Trafo {
    pub kva: f64,
    pub z_pct: f64,
    pub at: [f64; 2],
}

/// 回路の計算結果(`el.cable` が設備に書く)
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CircuitCalc {
    pub panel: String,
    pub ib: f64,
    pub at: f64,
    pub af: f64,
    /// 遮断容量の形(S 標準・H 高遮断)と値(kA)
    pub breaker: String,
    pub icu_ka: f64,
    pub cable: String,
    pub length: f64,
    pub ampacity: f64,
    pub vd_pct: f64,
    /// 盤の母線と回路の末端の三相短絡電流(kA)
    pub isc_panel_ka: f64,
    pub isc_end_ka: f64,
    pub ok: bool,
    pub note: String,
}

pub fn register(doc: &mut Document) {
    let c = |n: &str| ComponentInfo::new(n, PLUGIN);
    [
        doc.register::<Circuit>(c("Circuit")),
        doc.register::<Utility>(c("Utility")),
        doc.register::<Trafo>(c("Trafo").coords(&[("at", daidalos_core::Coord::Xy)])),
        doc.register::<CircuitCalc>(c("CircuitCalc")),
        doc.register::<LightResult>(c("LightResult")),
        doc.register::<crate::branch::Device>(c("Device")),
        doc.register::<crate::branch::Branch>(c("Branch")),
        doc.register::<crate::branch::Feeder>(c("Feeder")),
    ]
    .into_iter()
    .collect::<daidalos_core::Result<()>>()
    .expect("電気の component は重複しない");
}

fn squash(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}

/// 設備の定格消費電力(kW)。`Equipment` ならカタログ、そうでなければ名前の先頭がカタログ名に合うもの
pub fn rated_kw(doc: &Document, id: ElementId) -> Option<f64> {
    let kw = match doc.get::<Equipment>(id) {
        Some(e) => catalog_item(&e.catalog_id)?.power,
        None => {
            let n = squash(&doc.get::<Name>(id)?.0);
            catalog().iter().find(|c| n.starts_with(&squash(&c.name)))?.power
        }
    };
    (kw > 0.0).then_some(kw)
}

/// 導出: 設備 → 回路(`Kind`・`Name`・`Equipment`・`Transform` が変わると、その設備の回路だけ作り直す)
pub fn rules(dag: &mut Dag, doc: &Document) -> Result<(), DagError> {
    dag.derive(
        doc,
        "circuit",
        PLUGIN,
        &["Kind", "Name", "Equipment", "Transform"],
        |d, id| {
            if *d.get::<Kind>(id)? != Kind::Equipment {
                return None;
            }
            let t = d.get::<Transform>(id).copied().unwrap_or_default();
            Some(Circuit {
                load: d.get::<Name>(id)?.0.clone(),
                kw: rated_kw(d, id)?,
                pf: 0.85,
                x: t.translation[0],
                y: t.translation[1],
            })
        },
    )
}

/// 受電点・変圧器・盤。負荷を変圧器ごとにまとめたもの
#[derive(Clone, Debug)]
pub struct Group {
    pub name: String,
    pub panel: String,
    pub kva: f64,
    pub z_pct: f64,
    pub at: [f64; 2],
    /// 置いた変圧器(自動なら None)
    pub id: Option<ElementId>,
    pub circuits: Vec<(ElementId, Circuit)>,
}

impl Group {
    pub fn kw(&self) -> f64 {
        self.circuits.iter().map(|c| c.1.kw).sum()
    }
    pub fn demand_kw(&self, df: f64) -> f64 {
        self.kw() * df
    }
    pub fn demand_kva(&self, df: f64) -> f64 {
        self.circuits.iter().map(|c| c.1.kw / c.1.pf).sum::<f64>() * df
    }
    /// 負荷率 = 需要 kVA ÷ 定格 kVA
    pub fn load_factor(&self, df: f64) -> f64 {
        self.demand_kva(df) / self.kva
    }
    /// 低圧側の定格電流(A)
    pub fn rated_a(&self) -> f64 {
        self.kva * 1e3 / (3f64.sqrt() * V2)
    }
}

#[derive(Clone, Debug)]
pub struct Dist {
    pub utility: Utility,
    pub utility_id: Option<ElementId>,
    pub groups: Vec<Group>,
}

impl Dist {
    pub fn kw(&self) -> f64 {
        self.groups.iter().map(Group::kw).sum()
    }
    pub fn max_demand_kw(&self) -> f64 {
        self.kw() * self.utility.demand
    }
    /// 契約電力(試算)= 最大需要電力を 5 kW 単位に切り上げ
    pub fn contract_kw(&self) -> f64 {
        (self.max_demand_kw() / 5.0).ceil() * 5.0
    }
    pub fn circuits(&self) -> usize {
        self.groups.iter().map(|g| g.circuits.len()).sum()
    }
}

/// 需要 kVA に合う変圧器の標準容量(負荷率 80% 以内)
pub fn pick_kva(demand_kva: f64) -> f64 {
    KVA.iter()
        .copied()
        .find(|k| *k * 0.8 >= demand_kva)
        .unwrap_or(*KVA.last().expect("空でない"))
}

/// 回路を変圧器にまとめる。変圧器を置いていれば一番近いものへ、置いていなければ x 順に等しい kW で分けて容量を自動で決める
pub fn distribution(doc: &Document) -> Dist {
    let (utility_id, utility) = doc
        .query::<(&ElementId, &Utility)>()
        .iter()
        .min_by_key(|x| *x.0)
        .map_or((None, Utility::default()), |(i, u)| (Some(*i), u.clone()));
    let mut circuits: Vec<(ElementId, Circuit)> = doc
        .query::<(&ElementId, &Circuit)>()
        .iter()
        .map(|(i, c)| (*i, c.clone()))
        .collect();
    circuits.sort_by_key(|c| c.0);
    let mut trafos: Vec<(ElementId, String, Trafo)> = doc
        .query::<(&ElementId, &Name, &Trafo)>()
        .iter()
        .map(|(i, n, t)| (*i, n.0.clone(), t.clone()))
        .collect();
    trafos.sort_by_key(|t| t.0);
    let df = utility.demand;
    let groups = if trafos.is_empty() {
        auto_groups(circuits, df)
    } else {
        let mut gs: Vec<Group> = trafos
            .into_iter()
            .enumerate()
            .map(|(k, (id, name, t))| Group {
                name,
                panel: format!("MCC-{}", k + 1),
                kva: t.kva,
                z_pct: t.z_pct,
                at: t.at,
                id: Some(id),
                circuits: Vec::new(),
            })
            .collect();
        for c in circuits {
            let d = |g: &Group| (g.at[0] - c.1.x).hypot(g.at[1] - c.1.y);
            let k = (0..gs.len())
                .min_by(|a, b| d(&gs[*a]).total_cmp(&d(&gs[*b])))
                .expect("変圧器がある");
            gs[k].circuits.push(c);
        }
        gs
    };
    Dist {
        utility,
        utility_id,
        groups,
    }
}

fn auto_groups(mut circuits: Vec<(ElementId, Circuit)>, df: f64) -> Vec<Group> {
    if circuits.is_empty() {
        return Vec::new();
    }
    let total_kva: f64 = circuits.iter().map(|c| c.1.kw / c.1.pf).sum::<f64>() * df;
    let n = ((total_kva / 250.0).ceil() as usize).clamp(1, circuits.len());
    circuits.sort_by(|a, b| a.1.x.total_cmp(&b.1.x).then(a.0.cmp(&b.0)));
    let total: f64 = circuits.iter().map(|c| c.1.kw).sum();
    let y0 = circuits.iter().map(|c| c.1.y).fold(f64::INFINITY, f64::min);
    let mut parts: Vec<Vec<(ElementId, Circuit)>> = vec![Vec::new()];
    let mut acc = 0.0;
    for c in circuits {
        let k = parts.len();
        if acc >= total * k as f64 / n as f64 && k < n {
            parts.push(Vec::new());
        }
        acc += c.1.kw;
        parts.last_mut().expect("空でない").push(c);
    }
    parts
        .into_iter()
        .enumerate()
        .map(|(k, cs)| {
            let kva = pick_kva(cs.iter().map(|c| c.1.kw / c.1.pf).sum::<f64>() * df);
            let x = cs.iter().map(|c| c.1.x).sum::<f64>() / cs.len() as f64;
            Group {
                name: format!("TR{}", k + 1),
                panel: format!("MCC-{}", k + 1),
                kva,
                z_pct: default_z(kva),
                at: [x, y0 - 4.0],
                id: None,
                circuits: cs,
            }
        })
        .collect()
}

/// 変圧器の %インピーダンス(標準値)
pub fn default_z(kva: f64) -> f64 {
    if kva <= 300.0 { 4.0 } else { 5.0 }
}
