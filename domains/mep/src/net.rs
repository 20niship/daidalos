//! 系統のネットワーク: ダクト区間の端点をつなげて、機器(AHU・ファン)から下流へのツリーにする。風量・継手・圧損を集計する。

use std::collections::BTreeSet;

use daidalos_core::components::{Kind, Name};
use daidalos_core::{Document, ElementId};
use daidalos_testkit::{Diameter, Line, Size, System};

use crate::Terminal;
use crate::phys::*;

/// ダクト 1 区間(要素 1 つ)
#[derive(Clone, Debug)]
pub struct Seg {
    pub id: ElementId,
    pub name: String,
    pub a: [f64; 3],
    pub b: [f64; 3],
    /// 幅・高さ(円形は直径 2 つ)m
    pub w: f64,
    pub h: f64,
    pub round: bool,
}

fn dist(a: [f64; 3], b: [f64; 3]) -> f64 {
    (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f64>().sqrt()
}

impl Seg {
    pub fn len(&self) -> f64 {
        dist(self.a, self.b)
    }
    pub fn area(&self) -> f64 {
        if self.round {
            std::f64::consts::PI * self.w * self.w / 4.0
        } else {
            self.w * self.h
        }
    }
    /// 円形換算径 m
    pub fn de(&self) -> f64 {
        if self.round { self.w } else { equiv_dia(self.w, self.h) }
    }
    pub fn size_text(&self) -> String {
        if self.round {
            format!("φ{:.0}", self.w * 1e3)
        } else {
            format!("{:.0}×{:.0}", self.w * 1e3, self.h * 1e3)
        }
    }
}

pub fn name_of(doc: &Document, id: ElementId) -> String {
    doc.get::<Name>(id).map_or(id.to_string(), |n| n.0.clone())
}

/// 系統のダクト区間(要素 ID 順)
pub fn segs(doc: &Document, system: &str) -> Vec<Seg> {
    let mut v: Vec<Seg> = doc
        .query::<(&ElementId, &Kind, &Line, &System)>()
        .iter()
        .filter(|(_, k, _, s)| **k == Kind::Duct && s.0 == system)
        .map(|(i, _, l, _)| {
            let (w, h, round) = match (doc.get::<Diameter>(*i), doc.get::<Size>(*i)) {
                (Some(d), _) => (d.0, d.0, true),
                (None, Some(s)) => (s.0[0], s.0[2], false),
                _ => (0.3, 0.3, false),
            };
            Seg {
                id: *i,
                name: name_of(doc, *i),
                a: l.start,
                b: l.end,
                w,
                h,
                round,
            }
        })
        .collect();
    v.sort_by_key(|s| s.id);
    v
}

/// ダクトか機器・吹出口を持つ系統の名前(昇順)
pub fn systems(doc: &Document) -> Vec<String> {
    let mut s: BTreeSet<String> = doc
        .query::<(&Kind, &System)>()
        .iter()
        .filter(|(k, _)| **k == Kind::Duct)
        .map(|(_, s)| s.0.clone())
        .collect();
    s.extend(doc.query::<(&Terminal, &System)>().iter().map(|(_, s)| s.0.clone()));
    s.into_iter().collect()
}

/// 系統の種類の表示名と色
pub fn system_kind(name: &str) -> (&'static str, [f32; 4]) {
    if name.starts_with("SA") {
        ("給気", [0.16, 0.5, 0.72, 1.0])
    } else if name.starts_with("EA") {
        ("排気", [0.69, 0.42, 0.07, 1.0])
    } else if name.starts_with("RA") {
        ("還気", [0.3, 0.6, 0.3, 1.0])
    } else if name.starts_with("OA") {
        ("外気", [0.45, 0.6, 0.75, 1.0])
    } else if name.contains("冷却水") {
        ("冷却水", [0.12, 0.54, 0.54, 1.0])
    } else if name.contains("圧縮空気") {
        ("圧縮空気", [0.48, 0.36, 0.72, 1.0])
    } else {
        ("その他", [0.4, 0.4, 0.45, 1.0])
    }
}

pub fn is_source(role: &str) -> bool {
    role == "ahu" || role == "fan"
}

/// 吹出口・吸込口の抵抗 Pa
pub fn terminal_dp(role: &str) -> f64 {
    match role {
        "supply" => 30.0,
        "return" => 20.0,
        "exhaust" => 25.0,
        _ => 0.0,
    }
}

#[derive(Clone, Debug)]
pub struct Edge {
    pub seg: usize,
    pub from: usize,
    pub to: usize,
    /// 区間番号(機器から数える。1 から)
    pub no: usize,
    /// この区間を流れる風量 m³/h
    pub flow: f64,
}

#[derive(Clone, Debug)]
pub struct Net {
    pub system: String,
    pub segs: Vec<Seg>,
    pub nodes: Vec<[f64; 3]>,
    /// 機器から幅優先の順(向きは機器から外向き)
    pub edges: Vec<Edge>,
    /// (要素, 値, つながる節点, 名前)
    pub terms: Vec<(ElementId, Terminal, usize, String)>,
    pub root: Option<usize>,
    /// つながっていないもの(吹出口・区間)の名前
    pub detached: Vec<String>,
}

/// 端点の一致の許容 m。吹出口は端点から 0.6 m まで
const TOL: f64 = 0.05;
const TERM_TOL: f64 = 0.6;

pub fn build(doc: &Document, system: &str) -> Net {
    let segs = segs(doc, system);
    let mut nodes: Vec<[f64; 3]> = Vec::new();
    let node_of = |p: [f64; 3], nodes: &mut Vec<[f64; 3]>| match nodes.iter().position(|q| dist(*q, p) <= TOL) {
        Some(i) => i,
        None => {
            nodes.push(p);
            nodes.len() - 1
        }
    };
    let ends: Vec<(usize, usize)> = segs
        .iter()
        .map(|s| (node_of(s.a, &mut nodes), node_of(s.b, &mut nodes)))
        .collect();
    let mut terms = Vec::new();
    let mut detached = Vec::new();
    let mut tl: Vec<(ElementId, Terminal)> = doc
        .query::<(&ElementId, &Terminal, &System)>()
        .iter()
        .filter(|(_, _, s)| s.0 == system)
        .map(|(i, t, _)| (*i, t.clone()))
        .collect();
    tl.sort_by_key(|t| t.0);
    for (id, t) in tl {
        let near = nodes
            .iter()
            .enumerate()
            .map(|(i, q)| (i, dist(*q, t.at)))
            .filter(|x| x.1 <= TERM_TOL)
            .min_by(|a, b| a.1.total_cmp(&b.1));
        match near {
            Some((n, _)) => terms.push((id, t, n, name_of(doc, id))),
            None => detached.push(name_of(doc, id)),
        }
    }
    let root = terms.iter().find(|t| is_source(&t.1.role)).map(|t| t.2);
    let mut edges: Vec<Edge> = Vec::new();
    if let Some(r) = root {
        let mut seen_node = vec![false; nodes.len()];
        let mut used = vec![false; segs.len()];
        seen_node[r] = true;
        let mut queue = std::collections::VecDeque::from([r]);
        while let Some(n) = queue.pop_front() {
            for (si, (a, b)) in ends.iter().enumerate() {
                if used[si] || (*a != n && *b != n) {
                    continue;
                }
                let to = if *a == n { *b } else { *a };
                if seen_node[to] {
                    continue;
                }
                used[si] = true;
                seen_node[to] = true;
                edges.push(Edge {
                    seg: si,
                    from: n,
                    to,
                    no: edges.len() + 1,
                    flow: 0.0,
                });
                queue.push_back(to);
            }
        }
        for (si, u) in used.iter().enumerate() {
            if !u {
                detached.push(segs[si].name.clone());
            }
        }
        // 風量: 下流の吹出口の合計
        let mut node_flow = vec![0.0; nodes.len()];
        for t in terms.iter().filter(|t| !is_source(&t.1.role)) {
            node_flow[t.2] += t.1.flow;
        }
        for k in (0..edges.len()).rev() {
            let to = edges[k].to;
            let sub: f64 = node_flow[to];
            edges[k].flow = sub;
            let from = edges[k].from;
            node_flow[from] += sub;
        }
    } else {
        detached.extend(segs.iter().map(|s| s.name.clone()));
    }
    Net {
        system: system.into(),
        segs,
        nodes,
        edges,
        terms,
        root,
        detached,
    }
}

/// 区間 1 つの結果
#[derive(Clone, Debug)]
pub struct Row {
    pub no: usize,
    pub seg: usize,
    pub id: ElementId,
    pub name: String,
    pub flow: f64,
    pub len: f64,
    pub velocity: f64,
    pub friction: f64,
    pub dp_f: f64,
    pub dp_l: f64,
    /// 継手(区間の始端): エルボ 90°・分岐・レジューサ・なし
    pub fitting: String,
    /// 機器からこの区間の終端までの圧損 Pa
    pub cum: f64,
    pub size: String,
}

#[derive(Clone, Debug)]
pub struct Analysis {
    pub net: Net,
    pub rows: Vec<Row>,
    /// 最遠経路(圧損が最大の吹出口までの区間の `rows` 添字。機器側から)
    pub path: Vec<usize>,
    pub path_end: Option<ElementId>,
    pub path_dp: f64,
    /// 必要な機外静圧 Pa(最遠経路の圧損 × 1.1 を 10 Pa 単位に切り上げ)
    pub esp_req: f64,
    /// 機器に設定した機外静圧(なければ 0)
    pub esp_avail: f64,
    pub flow: f64,
}

pub fn analyze(doc: &Document, system: &str) -> Analysis {
    analyze_net(build(doc, system))
}

pub fn analyze_net(net: Net) -> Analysis {
    let mut rows: Vec<Row> = Vec::new();
    let parent: Vec<Option<usize>> = net
        .edges
        .iter()
        .map(|e| net.edges.iter().position(|p| p.to == e.from))
        .collect();
    for (k, e) in net.edges.iter().enumerate() {
        let s = &net.segs[e.seg];
        let q = e.flow / 3600.0;
        let v = q / s.area().max(1e-9);
        let fr = friction_round(q, s.de());
        let dp_f = fr * s.len();
        let dir = |s: &Seg, rev: bool| {
            let (a, b) = if rev { (s.b, s.a) } else { (s.a, s.b) };
            let d = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
            let l = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt().max(1e-12);
            [d[0] / l, d[1] / l, d[2] / l]
        };
        // 区間の向きは機器から外向き(`from` が接する端が始端)
        let rev_of =
            |ed: &Edge| dist(net.nodes[ed.from], net.segs[ed.seg].a) > dist(net.nodes[ed.from], net.segs[ed.seg].b);
        let (mut dp_l, mut fitting) = (0.0, "—".to_string());
        if let Some(p) = parent[k] {
            let pe = &net.edges[p];
            let siblings: Vec<usize> = (0..net.edges.len()).filter(|j| net.edges[*j].from == e.from).collect();
            let (d0, d1) = (dir(&net.segs[pe.seg], rev_of(pe)), dir(s, rev_of(e)));
            let cos = (d0[0] * d1[0] + d0[1] * d1[1] + d0[2] * d1[2]).clamp(-1.0, 1.0);
            let ang = cos.acos().to_degrees();
            if siblings.len() >= 2 {
                let main = siblings
                    .iter()
                    .copied()
                    .max_by(|a, b| net.edges[*a].flow.total_cmp(&net.edges[*b].flow))
                    .expect("兄弟がいる");
                if main == k {
                    dp_l = 0.10 * dynamic(v);
                    fitting = "分岐(直進)".into();
                } else {
                    dp_l = 0.50 * dynamic(v);
                    fitting = "分岐(枝)".into();
                }
            } else if ang > 10.0 {
                dp_l = 0.30 * ang / 90.0 * dynamic(v);
                fitting = format!("エルボ {ang:.0}°");
            } else {
                let sp = &net.segs[pe.seg];
                let vp = pe.flow / 3600.0 / sp.area().max(1e-9);
                if (sp.area() - s.area()).abs() > 0.01 * s.area() {
                    if s.area() < sp.area() {
                        dp_l = 0.10 * dynamic(v);
                        fitting = "レジューサ(縮小)".into();
                    } else {
                        dp_l = 0.5 * RHO / 2.0 * (vp - v).powi(2);
                        fitting = "レジューサ(拡大)".into();
                    }
                }
            }
        }
        let up = parent[k].map_or(0.0, |p| rows[p].cum);
        rows.push(Row {
            no: e.no,
            seg: e.seg,
            id: s.id,
            name: s.name.clone(),
            flow: e.flow,
            len: s.len(),
            velocity: v,
            friction: fr,
            dp_f,
            dp_l,
            fitting,
            cum: up + dp_f + dp_l,
            size: s.size_text(),
        });
    }
    // 最遠経路: 吹出口までの圧損が最大のもの
    let mut best: Option<(f64, usize, ElementId)> = None;
    for t in net.terms.iter().filter(|t| !is_source(&t.1.role)) {
        let into = net.edges.iter().position(|e| e.to == t.2);
        let cum = into.map_or(0.0, |k| rows[k].cum) + terminal_dp(&t.1.role);
        if best.is_none_or(|b| cum > b.0) {
            best = Some((cum, into.unwrap_or(usize::MAX), t.0));
        }
    }
    let (path_dp, path_end, mut path) = match best {
        Some((dp, into, id)) => {
            let mut p = Vec::new();
            let mut cur = (into != usize::MAX).then_some(into);
            while let Some(k) = cur {
                p.push(k);
                cur = parent[k];
            }
            (dp, Some(id), p)
        }
        None => (0.0, None, Vec::new()),
    };
    path.reverse();
    let esp_avail = net.terms.iter().find(|t| is_source(&t.1.role)).map_or(0.0, |t| t.1.esp);
    let flow = net
        .terms
        .iter()
        .filter(|t| !is_source(&t.1.role))
        .map(|t| t.1.flow)
        .sum();
    Analysis {
        esp_req: (path_dp * 1.1 / 10.0).ceil() * 10.0,
        rows,
        path,
        path_end,
        path_dp,
        esp_avail,
        flow,
        net,
    }
}
