//! 構造の component、ドキュメントからの骨組モデルの組み立て、荷重ケースと地震力。

use std::collections::HashMap;

use daidalos_core::bevy_ecs::component::Component;
use daidalos_core::components::Kind;
use daidalos_core::{ComponentInfo, Document, ElementId, bevy_ecs};
use daidalos_testkit::{Line, Load, Section};
use serde::{Deserialize, Serialize};

use crate::fem::{self, Case, Member, Model, V3};
use crate::section::{self, E, G, GRAVITY, Props};

pub const PLUGIN: &str = "dd.struct";

/// 端部条件(true = ピン)
#[derive(Component, Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct EndCond {
    pub i: bool,
    pub j: bool,
}

#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Material(pub String);

/// 梁の線荷重(N/m)。固定・積載・クレーン
#[derive(Component, Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct BeamLoad {
    pub dead: f64,
    pub live: f64,
    pub crane: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CaseRes {
    pub name: String,
    /// 部材端力(局所 12 成分)
    pub f: Vec<f64>,
    /// 部材端変位(局所 12 成分)
    pub u: Vec<f64>,
}

/// 骨組解析の結果(部材ごと)
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MemberResult {
    pub cases: Vec<CaseRes>,
}

/// 断面検定の結果。`ratio` は最大の検定比
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Check {
    pub ratio: f64,
    pub case: String,
    pub kind: String,
    pub bend: f64,
    pub shear: f64,
    pub defl: f64,
    pub drift: f64,
    /// 強軸まわりの最大曲げ(N·m)・最大せん断(N)・最大軸力(N)。長期と短期
    pub m_long: f64,
    pub m_short: f64,
    pub q_long: f64,
    pub q_short: f64,
    pub n_long: f64,
    pub n_short: f64,
}

/// 梁断面最適化の結果(適用すると残る記録)
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Opt {
    pub section: String,
    pub ratio: f64,
    pub saved_kg: f64,
}

pub fn register(doc: &mut Document) {
    let c = |n: &str| ComponentInfo::new(n, PLUGIN);
    [
        doc.register::<EndCond>(c("EndCond")),
        doc.register::<Material>(c("SteelGrade")),
        doc.register::<BeamLoad>(c("BeamLoad")),
        doc.register::<MemberResult>(c("MemberResult")),
        doc.register::<Check>(c("Check")),
        doc.register::<Opt>(c("Opt")),
        doc.register::<crate::timber::WallBracing>(c("WallBracing")),
        doc.register::<crate::timber::WallQuantity>(c("WallQuantity")),
        doc.register::<crate::timber::TimberCheck>(c("TimberCheck")),
    ]
    .into_iter()
    .collect::<daidalos_core::Result<()>>()
    .expect("構造の component は重複しない");
}

/// 荷重ケースの組合せ: (名前, [固定 G, 積載 P, 地震 K] の係数)。名前が「長期」で始まるものを長期、それ以外を短期として検定する
pub type Combo = Vec<(String, [f64; 3])>;

/// 組合せの標準プリセット(法令の標準組合せ。風・雪の荷重は未対応なので G・P・K だけで作れるもの)
pub const PRESETS: [&str; 3] = ["令82条 標準", "令82条 標準+固定のみ", "標準+終局(1.25G+1.5P)"];

pub fn preset(name: &str) -> Option<Combo> {
    let c = |n: &str, v: [f64; 3]| (n.to_string(), v);
    let std = vec![
        c("長期 G+P", [1.0, 1.0, 0.0]),
        c("短期 G+P+K(X+)", [1.0, 1.0, 1.0]),
        c("短期 G+P+K(X−)", [1.0, 1.0, -1.0]),
    ];
    match name {
        "令82条 標準" => Some(std),
        "令82条 標準+固定のみ" => Some([vec![c("固定のみ G", [1.0, 0.0, 0.0])], std].concat()),
        "標準+終局(1.25G+1.5P)" => Some([std, vec![c("短期 終局 1.25G+1.5P", [1.25, 1.5, 0.0])]].concat()),
        _ => None,
    }
}

pub fn default_combo() -> Combo {
    preset(PRESETS[0]).expect("既定のプリセット")
}

/// 解析済みの荷重ケース名(最初の結果から。なければ既定の組合せ)
pub fn case_names(doc: &Document) -> Vec<String> {
    doc.query::<&MemberResult>()
        .iter()
        .next()
        .map(|r| r.cases.iter().map(|c| c.name.clone()).collect())
        .unwrap_or_else(|| default_combo().into_iter().map(|c| c.0).collect())
}

pub struct Mem {
    pub id: ElementId,
    pub kind: Kind,
    pub name: String,
    pub p: [V3; 2],
    pub props: Props,
    pub f: f64,
    pub pin: (bool, bool),
    /// 自重・固定・積載(クレーン込み)の線荷重(N/m、下向きが正)
    pub w_self: f64,
    pub dead: f64,
    pub live: f64,
}

impl Mem {
    pub fn len(&self) -> f64 {
        let d: Vec<f64> = (0..3).map(|k| self.p[1][k] - self.p[0][k]).collect();
        d.iter().map(|v| v * v).sum::<f64>().sqrt()
    }
}

pub struct Frame {
    pub model: Model,
    pub mem: Vec<Mem>,
    /// 節点ごとの重さ(N。地震力用)
    pub node_w: Vec<f64>,
}

fn key(p: V3) -> (i64, i64, i64) {
    let r = |v: f64| (v * 1000.0).round() as i64;
    (r(p[0]), r(p[1]), r(p[2]))
}

pub fn beam_load(doc: &Document, id: ElementId) -> (f64, f64) {
    match doc.get::<BeamLoad>(id) {
        Some(b) => (b.dead, b.live + b.crane),
        None => (doc.get::<Load>(id).map_or(0.0, |l| l.0), 0.0),
    }
}

/// 柱・梁・ブレースから骨組を作る。柱脚(最も低い節点)は固定(`pin_base` ならピン)
pub fn build(doc: &Document, pin_base: bool) -> Result<Frame, String> {
    let mut items: Vec<(ElementId, Kind)> = doc
        .query::<(&ElementId, &Kind)>()
        .iter()
        .filter(|(_, k)| matches!(**k, Kind::Column | Kind::Beam | Kind::Brace))
        .map(|(i, k)| (*i, *k))
        .collect();
    items.sort_by_key(|x| x.0);
    let (mut nodes, mut index) = (Vec::<V3>::new(), HashMap::new());
    let mut node = |p: V3| {
        *index.entry(key(p)).or_insert_with(|| {
            nodes.push(p);
            nodes.len() - 1
        })
    };
    let (mut mem, mut ms, mut ends) = (Vec::new(), Vec::new(), Vec::new());
    for (id, kind) in items {
        let Some(line) = doc.get::<Line>(id) else { continue };
        let sec = doc
            .get_inherited::<Section>(id)
            .ok_or_else(|| format!("{} に断面がありません", name_of(doc, id)))?;
        let props = section::lookup(&sec.0).ok_or_else(|| format!("断面 {} を読めません", sec.0))?;
        // 木材は鋼の骨組解析に載せない(梁は `struct.timber`、壁は `struct.walls` で検討する)
        if props.shape == section::Shape::Rect {
            continue;
        }
        let ec = doc.get::<EndCond>(id).copied().unwrap_or_default();
        let brace = kind == Kind::Brace;
        let pin = (ec.i || brace, ec.j || brace);
        let mat = doc.get_inherited::<Material>(id).map(|m| m.0.clone());
        let (dead, live) = if kind == Kind::Beam {
            beam_load(doc, id)
        } else {
            (0.0, 0.0)
        };
        let f = section::f_of(mat.as_deref(), props.shape);
        ends.push((node(line.start), node(line.end)));
        ms.push(Member {
            i: 0,
            j: 0,
            a: props.a,
            iy: props.ix,
            iz: props.iy,
            jt: props.j,
            e: E,
            g: G,
            pin_i: pin.0,
            pin_j: pin.1,
        });
        mem.push(Mem {
            id,
            kind,
            name: name_of(doc, id),
            p: [line.start, line.end],
            w_self: props.w * GRAVITY,
            props,
            f,
            pin,
            dead,
            live,
        });
    }
    if mem.is_empty() {
        return Err("柱・梁・ブレースがありません".into());
    }
    for (m, e) in ms.iter_mut().zip(&ends) {
        (m.i, m.j) = *e;
    }
    let zmin = nodes.iter().map(|p| p[2]).fold(f64::INFINITY, f64::min);
    // 柱脚 = 柱の下端の節点で、他の柱の上端でないもの。地形で柱脚の高さが違っても(橋脚など)全部支点にする
    let (mut bases, mut tops) = (Vec::new(), Vec::new());
    for (m, e) in mem.iter().zip(&ends) {
        if m.kind == Kind::Column {
            let (lo, hi) = if m.p[0][2] <= m.p[1][2] { (e.0, e.1) } else { (e.1, e.0) };
            bases.push(lo);
            tops.push(hi);
        }
    }
    let supports = nodes
        .iter()
        .enumerate()
        .filter(|(i, p)| p[2] < zmin + 1e-6 || (bases.contains(i) && !tops.contains(i)))
        .map(|(i, _)| {
            (
                i,
                if pin_base {
                    [true, true, true, false, false, false]
                } else {
                    [true; 6]
                },
            )
        })
        .collect();
    let mut node_w = vec![0.0; nodes.len()];
    for (m, e) in mem.iter().zip(&ends) {
        let w = (m.w_self + m.dead + m.live) * m.len() / 2.0;
        node_w[e.0] += w;
        node_w[e.1] += w;
    }
    Ok(Frame {
        model: Model {
            nodes,
            members: ms,
            supports,
        },
        mem,
        node_w,
    })
}

pub fn name_of(doc: &Document, id: ElementId) -> String {
    doc.get::<daidalos_core::components::Name>(id)
        .map_or(id.to_string(), |n| n.0.clone())
}

/// 地震力の係数。Ci = Z · Rt · Ai · C0
#[derive(Clone, Debug, PartialEq)]
pub struct Seismic {
    pub z: f64,
    /// 地盤の振動特性の周期 Tc(第 1 種 0.4・第 2 種 0.6・第 3 種 0.8)
    pub tc: f64,
    pub c0: f64,
    /// 荷重ケースの組合せ係数(ケースごとに [固定 G, 積載 P, 地震 K])。既定は 長期 G+P / 短期 G+P+K / G+P−K
    pub combo: Combo,
}

impl Default for Seismic {
    fn default() -> Self {
        Seismic {
            z: 1.0,
            tc: 0.4,
            c0: 0.2,
            combo: default_combo(),
        }
    }
}

/// 層せん断力係数の内訳
#[derive(Clone, Debug, PartialEq)]
pub struct Story {
    pub z: f64,
    /// その層より上の重さ(N)
    pub w: f64,
    pub ai: f64,
    pub ci: f64,
    pub q: f64,
}

pub fn rt(t: f64, tc: f64) -> f64 {
    if t < tc {
        1.0
    } else if t < 2.0 * tc {
        1.0 - 0.2 * (t / tc - 1.0).powi(2)
    } else {
        1.6 * tc / t
    }
}

/// 層ごとの層せん断力と、各節点に作用させる水平力(X+ 向きの N)
pub fn seismic(f: &Frame, s: &Seismic) -> (Vec<Story>, Vec<f64>) {
    let nodes = &f.model.nodes;
    let zmin = nodes.iter().map(|p| p[2]).fold(f64::INFINITY, f64::min);
    let mut levels: Vec<i64> = nodes
        .iter()
        .map(|p| ((p[2] - zmin) * 1000.0).round() as i64)
        .filter(|z| *z > 0)
        .collect();
    levels.sort_unstable();
    levels.dedup();
    let w_at = |z: i64| -> f64 {
        nodes
            .iter()
            .zip(&f.node_w)
            .filter(|(p, _)| ((p[2] - zmin) * 1000.0).round() as i64 == z)
            .map(|(_, w)| w)
            .sum()
    };
    let wl: Vec<f64> = levels.iter().map(|z| w_at(*z)).collect();
    let total: f64 = wl.iter().sum();
    let h = *levels.last().unwrap_or(&0) as f64 / 1000.0;
    // 鉄骨造の固有周期 T = h (0.02 + 0.01 α)、α = 1
    let t = h * 0.03;
    let mut stories = Vec::new();
    for (i, z) in levels.iter().enumerate() {
        let wi: f64 = wl[i..].iter().sum();
        let alpha = (wi / total).clamp(1e-6, 1.0);
        let ai = 1.0 + (1.0 / alpha.sqrt() - alpha) * 2.0 * t / (1.0 + 3.0 * t);
        let ci = s.z * rt(t, s.tc) * ai * s.c0;
        stories.push(Story {
            z: *z as f64 / 1000.0 + zmin,
            w: wi,
            ai,
            ci,
            q: ci * wi,
        });
    }
    let mut force = vec![0.0; nodes.len()];
    for (i, z) in levels.iter().enumerate() {
        let fk = stories[i].q - stories.get(i + 1).map_or(0.0, |s| s.q);
        let wk = wl[i].max(1e-9);
        for (n, p) in nodes.iter().enumerate() {
            if ((p[2] - zmin) * 1000.0).round() as i64 == *z {
                force[n] += fk * f.node_w[n] / wk;
            }
        }
    }
    (stories, force)
}

/// 3 つの荷重ケースを解く。結果と層の情報を返す
pub fn analyze(f: &Frame, s: &Seismic) -> Result<(Vec<fem::CaseOut>, Vec<Story>), String> {
    let (stories, force) = seismic(f, s);
    // 組合せ係数 [G, P, K] でケースを作る(G = 自重 + 固定、P = 積載、K = 地震力)
    let case = |c: [f64; 3]| Case {
        q: f.mem
            .iter()
            .map(|m| [0.0, 0.0, -(c[0] * (m.w_self + m.dead) + c[1] * m.live)])
            .collect(),
        nodal: force
            .iter()
            .enumerate()
            .filter(|(_, v)| **v != 0.0 && c[2] != 0.0)
            .map(|(n, v)| (n, [c[2] * v, 0.0, 0.0, 0.0, 0.0, 0.0]))
            .collect(),
    };
    let cases: Vec<Case> = s.combo.iter().map(|c| case(c.1)).collect();
    Ok((fem::solve(&f.model, &cases)?, stories))
}

/// 局所の等分布荷重(長期・地震とも重力のみ)
pub fn local_q(f: &Frame, mi: usize) -> V3 {
    let m = &f.mem[mi];
    let r = fem::axes(m.p[0], m.p[1]);
    let w = -(m.w_self + m.dead + m.live);
    [r[0][2] * w, r[1][2] * w, r[2][2] * w]
}
