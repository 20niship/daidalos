//! 接続グラフ: 端点・機器ポートを許容値の一致で「節」にまとめる。接続の component は持たず座標から毎回導く(継手は導出物なので)。

use std::collections::{BTreeSet, HashMap, VecDeque};

use daidalos_core::components::{Kind, Name};
use daidalos_core::{Document, ElementId};
use daidalos_testkit::{Diameter, Line, Size, System, Trim};
use serde_json::{Value, json};

use crate::Fitting;
use crate::Terminal;

pub type V3 = [f64; 3];

pub fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
pub fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
pub fn mul(a: V3, s: f64) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}
pub fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
pub fn len(a: V3) -> f64 {
    dot(a, a).sqrt()
}
pub fn unit(a: V3) -> V3 {
    mul(a, 1.0 / len(a).max(1e-12))
}
pub fn dist(a: V3, b: V3) -> f64 {
    len(sub(a, b))
}
/// mm 丸めの鍵(`fitting.rs` の節の鍵と同じ)
pub fn key(p: V3) -> (i64, i64, i64) {
    (
        (p[0] * 1e3).round() as i64,
        (p[1] * 1e3).round() as i64,
        (p[2] * 1e3).round() as i64,
    )
}

/// 直管(配管・ダクト)1 本
#[derive(Clone, Debug)]
pub struct Sg {
    pub id: ElementId,
    pub kind: Kind,
    pub a: V3,
    pub b: V3,
    pub w: f64,
    pub h: f64,
    pub round: bool,
    pub sys: String,
    pub trim: [f64; 2],
}

impl Sg {
    pub fn axis(&self) -> V3 {
        unit(sub(self.b, self.a))
    }
    pub fn size(&self) -> f64 {
        if self.round { self.w } else { self.w.max(self.h) }
    }
}

/// 機器のポート。`Terminal`(吹出口・機器。向きなし)か plant の `Nozzle`(先端の位置と外向き)
#[derive(Clone, Debug)]
pub struct Holder {
    pub id: ElementId,
    pub at: V3,
    pub dir: V3,
    /// 口径(m)。Terminal は 0
    pub dn: f64,
    /// ノズルの機器符号(Terminal は空)
    pub equip: String,
    pub nozzle: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Node {
    pub pos: V3,
    /// (直管の添字, 0=始点・1=終点)
    pub ends: Vec<(usize, u8)>,
    pub holders: Vec<usize>,
    pub fittings: Vec<ElementId>,
    /// この点が途中に載っている直管(端点が別の直管の途中に当たる T 字)
    pub onto: Vec<usize>,
}

pub struct Graph {
    pub tol: f64,
    pub segs: Vec<Sg>,
    pub holders: Vec<Holder>,
    pub nodes: Vec<Node>,
    pub seg_node: Vec<[usize; 2]>,
    pub holder_node: Vec<usize>,
    pub seg_ix: HashMap<ElementId, usize>,
    pub holder_ix: HashMap<ElementId, usize>,
    pub fittings: Vec<(ElementId, Fitting)>,
    /// 直管 → その直管の途中に載る節
    pub seg_onto: Vec<Vec<usize>>,
}

/// 連鎖の範囲
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Scope {
    /// 系統内でつながるすべて
    All,
    /// 節を `n` 回まで
    Depth(usize),
    /// 3 本以上が集まる節(分岐)で止める
    Branch,
}

type Cell = (i64, i64, i64);

fn cell(p: V3, s: f64) -> Cell {
    (
        (p[0] / s).floor() as i64,
        (p[1] / s).floor() as i64,
        (p[2] / s).floor() as i64,
    )
}

fn find(p: &mut [usize], mut x: usize) -> usize {
    while p[x] != x {
        p[x] = p[p[x]];
        x = p[x];
    }
    x
}

/// 点 `p` から線分 `a-b` までの距離と、線分上の位置(m。始点から)
pub fn seg_dist(p: V3, a: V3, b: V3) -> (f64, f64) {
    let ab = sub(b, a);
    let l2 = dot(ab, ab).max(1e-18);
    let t = (dot(sub(p, a), ab) / l2).clamp(0.0, 1.0);
    (dist(p, add(a, mul(ab, t))), t * l2.sqrt())
}

impl Graph {
    pub fn build(doc: &Document, tol_mm: f64) -> Graph {
        let tol = (tol_mm / 1e3).max(1e-4);
        let mut segs: Vec<Sg> = doc
            .query::<(&ElementId, &Kind, &Line, &System)>()
            .iter()
            .filter(|(_, k, _, _)| matches!(**k, Kind::Duct | Kind::Pipe))
            .filter_map(|(i, k, l, s)| {
                let (w, h, round) = match (doc.get::<Diameter>(*i), doc.get::<Size>(*i)) {
                    (Some(d), _) => (d.0, d.0, true),
                    (None, Some(z)) => (z.0[0], z.0[2], false),
                    _ => return None,
                };
                Some(Sg {
                    id: *i,
                    kind: *k,
                    a: l.start,
                    b: l.end,
                    w,
                    h,
                    round,
                    sys: s.0.clone(),
                    trim: doc.get::<Trim>(*i).map_or([0.0; 2], |t| t.0),
                })
            })
            .collect();
        segs.sort_by_key(|s| s.id);
        let mut holders: Vec<Holder> = doc
            .query::<(&ElementId, &Terminal)>()
            .iter()
            .map(|(i, t)| Holder {
                id: *i,
                at: t.at,
                dir: [0.0; 3],
                dn: 0.0,
                equip: String::new(),
                nozzle: false,
            })
            .collect();
        if doc.component_info("Nozzle").is_some() {
            for id in doc.elements() {
                let Ok(Some(v)) = doc.get_value(id, "Nozzle") else {
                    continue;
                };
                let p = |k: &str| -> V3 {
                    let a: Vec<f64> = v
                        .get(k)
                        .and_then(Value::as_array)
                        .map(|a| a.iter().filter_map(Value::as_f64).collect())
                        .unwrap_or_default();
                    if a.len() == 3 { [a[0], a[1], a[2]] } else { [0.0; 3] }
                };
                holders.push(Holder {
                    id,
                    at: p("at"),
                    dir: p("dir"),
                    dn: v.get("dn").and_then(Value::as_f64).unwrap_or(0.0) / 1e3,
                    equip: v.get("equip").and_then(Value::as_str).unwrap_or("").into(),
                    nozzle: true,
                });
            }
        }
        holders.sort_by_key(|h| h.id);
        // 端点と機器ポートを空間ハッシュで束ねる
        struct Pt {
            p: V3,
            seg: Option<(usize, u8)>,
            holder: Option<usize>,
        }
        let mut pts: Vec<Pt> = Vec::new();
        for (i, s) in segs.iter().enumerate() {
            pts.push(Pt {
                p: s.a,
                seg: Some((i, 0)),
                holder: None,
            });
            pts.push(Pt {
                p: s.b,
                seg: Some((i, 1)),
                holder: None,
            });
        }
        for (i, h) in holders.iter().enumerate() {
            pts.push(Pt {
                p: h.at,
                seg: None,
                holder: Some(i),
            });
        }
        let mut uf: Vec<usize> = (0..pts.len()).collect();
        let mut grid: HashMap<Cell, Vec<usize>> = HashMap::new();
        for (i, p) in pts.iter().enumerate() {
            let c = cell(p.p, tol);
            for dx in -1..=1 {
                for dy in -1..=1 {
                    for dz in -1..=1 {
                        if let Some(v) = grid.get(&(c.0 + dx, c.1 + dy, c.2 + dz)) {
                            for &j in v {
                                if dist(pts[j].p, p.p) <= tol {
                                    let (a, b) = (find(&mut uf, i), find(&mut uf, j));
                                    if a != b {
                                        uf[a] = b;
                                    }
                                }
                            }
                        }
                    }
                }
            }
            grid.entry(c).or_default().push(i);
        }
        let mut node_of_root: HashMap<usize, usize> = HashMap::new();
        let mut nodes: Vec<Node> = Vec::new();
        let mut seg_node = vec![[0usize; 2]; segs.len()];
        let mut holder_node = vec![0usize; holders.len()];
        #[allow(clippy::needless_range_loop)]
        for i in 0..pts.len() {
            let r = find(&mut uf, i);
            let n = *node_of_root.entry(r).or_insert_with(|| {
                nodes.push(Node {
                    pos: pts[i].p,
                    ..Node::default()
                });
                nodes.len() - 1
            });
            if let Some((s, e)) = pts[i].seg {
                nodes[n].ends.push((s, e));
                seg_node[s][e as usize] = n;
            }
            if let Some(h) = pts[i].holder {
                nodes[n].holders.push(h);
                holder_node[h] = n;
                // 機器のポートの位置を節の位置にする(配管の端点は少しずれていてもよい)
                nodes[n].pos = holders[h].at;
            }
        }
        // 継手(b が節の位置)
        let fittings: Vec<(ElementId, Fitting)> = {
            let mut v: Vec<_> = doc
                .query::<(&ElementId, &Fitting)>()
                .iter()
                .map(|(i, f)| (*i, f.clone()))
                .collect();
            v.sort_by_key(|(i, _)| *i);
            v
        };
        let mut ngrid: HashMap<Cell, Vec<usize>> = HashMap::new();
        for (i, n) in nodes.iter().enumerate() {
            ngrid.entry(cell(n.pos, tol)).or_default().push(i);
        }
        for (fid, f) in &fittings {
            let c = cell(f.b, tol);
            'f: for dx in -1..=1 {
                for dy in -1..=1 {
                    for dz in -1..=1 {
                        for &n in ngrid.get(&(c.0 + dx, c.1 + dy, c.2 + dz)).into_iter().flatten() {
                            if dist(nodes[n].pos, f.b) <= tol * 1.5 {
                                nodes[n].fittings.push(*fid);
                                break 'f;
                            }
                        }
                    }
                }
            }
        }
        // T 字: 端点が別の直管の途中に載っている
        let cs = 0.5_f64.max(tol * 4.0);
        let mut sgrid: HashMap<Cell, Vec<usize>> = HashMap::new();
        for (i, s) in segs.iter().enumerate() {
            let n = (dist(s.a, s.b) / (cs * 0.5)).ceil().max(1.0) as usize;
            let mut seen: BTreeSet<Cell> = BTreeSet::new();
            for k in 0..=n {
                let p = add(s.a, mul(sub(s.b, s.a), k as f64 / n as f64));
                let c = cell(p, cs);
                for dx in -1..=1 {
                    for dy in -1..=1 {
                        for dz in -1..=1 {
                            seen.insert((c.0 + dx, c.1 + dy, c.2 + dz));
                        }
                    }
                }
            }
            for c in seen {
                sgrid.entry(c).or_default().push(i);
            }
        }
        let mut seg_onto = vec![Vec::new(); segs.len()];
        #[allow(clippy::needless_range_loop)]
        for ni in 0..nodes.len() {
            if nodes[ni].ends.is_empty() {
                continue;
            }
            let pos = nodes[ni].pos;
            let mut hit = Vec::new();
            for &m in sgrid.get(&cell(pos, cs)).into_iter().flatten() {
                let s = &segs[m];
                if nodes[ni].ends.iter().any(|(x, _)| *x == m) {
                    continue;
                }
                let (d, t) = seg_dist(pos, s.a, s.b);
                let l = dist(s.a, s.b);
                if d <= tol && t > tol && t < l - tol && nodes[ni].ends.iter().any(|(x, _)| segs[*x].kind == s.kind) {
                    hit.push(m);
                }
            }
            for m in hit {
                nodes[ni].onto.push(m);
                seg_onto[m].push(ni);
            }
        }
        Graph {
            tol,
            seg_ix: segs.iter().enumerate().map(|(i, s)| (s.id, i)).collect(),
            holder_ix: holders.iter().enumerate().map(|(i, h)| (h.id, i)).collect(),
            segs,
            holders,
            nodes,
            seg_node,
            holder_node,
            fittings,
            seg_onto,
        }
    }

    /// 直管 `i` につながる直管(端点の一致と T 字)
    fn neighbours(&self, i: usize) -> Vec<(usize, usize)> {
        let mut v = Vec::new();
        for &n in self.seg_node[i].iter().chain(self.seg_onto[i].iter()) {
            for &(s, _) in &self.nodes[n].ends {
                v.push((s, n));
            }
            for &s in &self.nodes[n].onto {
                v.push((s, n));
            }
        }
        v
    }

    /// 起点の直管からつながる直管の添字(起点を含む)。`same_system` なら系統と種類が同じものだけをたどる
    pub fn expand(&self, seeds: &[usize], scope: Scope, same_system: bool) -> Vec<usize> {
        let mut seen: BTreeSet<usize> = seeds.iter().copied().collect();
        let mut q: VecDeque<(usize, usize)> = seeds.iter().map(|&s| (s, 0)).collect();
        while let Some((s, d)) = q.pop_front() {
            if scope == Scope::Depth(d) {
                continue;
            }
            for (t, n) in self.neighbours(s) {
                if seen.contains(&t) {
                    continue;
                }
                if same_system && (self.segs[t].sys != self.segs[s].sys || self.segs[t].kind != self.segs[s].kind) {
                    continue;
                }
                if scope == Scope::Branch
                    && self.nodes[n].ends.len() + self.nodes[n].onto.len() >= 3
                    && !seeds.contains(&s)
                {
                    continue;
                }
                seen.insert(t);
                q.push_back((t, d + 1));
            }
        }
        seen.into_iter().collect()
    }

    /// 連結した要素の ID(直管・継手・機器ポート)。`ids` は直管・継手・ポートのどれでもよい
    pub fn connected_ids(&self, ids: &[ElementId], scope: Scope, same_system: bool) -> Vec<ElementId> {
        let mut seeds: Vec<usize> = Vec::new();
        for id in ids {
            if let Some(&i) = self.seg_ix.get(id) {
                seeds.push(i);
            } else if let Some(&h) = self.holder_ix.get(id) {
                seeds.extend(self.nodes[self.holder_node[h]].ends.iter().map(|e| e.0));
            } else if let Some(n) = self.nodes.iter().position(|n| n.fittings.contains(id)) {
                seeds.extend(self.nodes[n].ends.iter().map(|e| e.0));
            }
        }
        seeds.sort();
        seeds.dedup();
        let segs = self.expand(&seeds, scope, same_system);
        let mut out: BTreeSet<ElementId> = ids.iter().copied().collect();
        let mut nodes: BTreeSet<usize> = BTreeSet::new();
        for &s in &segs {
            out.insert(self.segs[s].id);
            nodes.extend(self.seg_node[s]);
        }
        for n in nodes {
            out.extend(self.nodes[n].fittings.iter().copied());
            out.extend(self.nodes[n].holders.iter().map(|&h| self.holders[h].id));
        }
        out.into_iter().collect()
    }
}

/// 要素のポート(端点・向き・口径・系統)。向きは要素の外向き
pub fn ports(doc: &Document, g: &Graph, id: ElementId) -> Vec<Value> {
    let tol = g.tol;
    let mut out = Vec::new();
    let others = |n: usize, me: ElementId| -> Vec<Value> {
        let node = &g.nodes[n];
        let mut v: Vec<Value> = node
            .ends
            .iter()
            .filter(|(s, _)| g.segs[*s].id != me)
            .map(|(s, e)| json!({"id": g.segs[*s].id.0, "name": crate::net::name_of(doc, g.segs[*s].id), "end": if *e == 0 {"start"} else {"end"}}))
            .collect();
        v.extend(
            node.onto.iter().map(
                |s| json!({"id": g.segs[*s].id.0, "name": crate::net::name_of(doc, g.segs[*s].id), "end": "middle"}),
            ),
        );
        v.extend(node.holders.iter().filter(|h| g.holders[**h].id != me).map(
            |h| json!({"id": g.holders[*h].id.0, "name": crate::net::name_of(doc, g.holders[*h].id), "end": "port"}),
        ));
        v
    };
    let size = |s: &Sg| {
        if s.round {
            json!(s.w * 1e3)
        } else {
            json!([s.w * 1e3, s.h * 1e3])
        }
    };
    if let Some(&i) = g.seg_ix.get(&id) {
        let s = &g.segs[i];
        for (e, p, d) in [(0usize, s.a, unit(sub(s.a, s.b))), (1, s.b, unit(sub(s.b, s.a)))] {
            let n = g.seg_node[i][e];
            out.push(
                json!({"end": if e == 0 {"start"} else {"end"}, "at": p, "dir": d, "size_mm": size(s), "system": s.sys,
                "connected": others(n, id), "fittings": g.nodes[n].fittings.iter().map(|f| f.0).collect::<Vec<_>>()}),
            );
        }
    } else if let Some(&h) = g.holder_ix.get(&id) {
        let hd = &g.holders[h];
        out.push(json!({"end": "port", "at": hd.at, "dir": hd.dir, "size_mm": hd.dn * 1e3, "system": "", "connected": others(g.holder_node[h], id), "fittings": []}));
    } else if let Some((_, f)) = g.fittings.iter().find(|(i, _)| *i == id) {
        for (nm, p) in [("a", f.a), ("c", f.c)] {
            let n = g.nodes.iter().position(|n| dist(n.pos, f.b) <= tol * 1.5);
            out.push(json!({"end": nm, "at": p, "dir": unit(sub(p, f.b)), "size_mm": f.w * 1e3, "system": doc.get::<System>(id).map(|s| s.0.clone()).unwrap_or_default(),
                "connected": n.map(|n| others(n, id)).unwrap_or_default(), "fittings": []}));
        }
    }
    out
}

/// 接続情報(プロパティ欄の「接続」グループ)
pub fn connections(doc: &Document, g: &Graph, id: ElementId) -> Value {
    let name = doc.get::<Name>(id).map(|n| n.0.clone()).unwrap_or_default();
    json!({"id": id.0, "name": name, "ports": ports(doc, g, id)})
}
