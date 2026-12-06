//! 工具経路(部品の座標、mm)。面削り・輪郭・ポケット・穴あけ。

use daidalos_mech::{Built, Region, poly};

use crate::model::{CamJob, Op, OpKind, Tool};

pub type P = [f64; 2];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Rapid,
    Feed,
    Plunge,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Move {
    pub kind: Kind,
    /// 工具中心の位置
    pub p: [f64; 3],
    /// 工具径補正で NC に出す輪郭上の座標(補正中の送りだけ)
    pub nom: Option<P>,
    /// この移動で補正を入れる(G41)・切る(G40)
    pub g4x: Option<&'static str>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DrillPt {
    pub xy: P,
    pub top: f64,
    pub bottom: f64,
}

#[derive(Clone, Debug, Default)]
pub struct OpPath {
    pub moves: Vec<Move>,
    pub drills: Vec<DrillPt>,
}

fn mv(kind: Kind, x: f64, y: f64, z: f64) -> Move {
    Move {
        kind,
        p: [x, y, z],
        nom: None,
        g4x: None,
    }
}

fn dist(a: P, b: P) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// 反時計回りの多角形を `d` だけ外へ(負なら内へ)オフセットする。辺ごとに平行移動した直線の交点を頂点にし、
/// 縮んで裏返った辺は消す(円弧の細かい辺は、半径より内側へ入ると順に消えて鋭い角になる)。
// ponytail: 自己交差は辺の裏返りでしか見つけない。細い溝・複数の島が互いにくっつく形は未対応
pub fn offset(poly: &[P], d: f64) -> Vec<P> {
    let mut pts: Vec<P> = Vec::new();
    for p in poly {
        if pts.last().is_none_or(|q| dist(*q, *p) > 1e-6) {
            pts.push(*p);
        }
    }
    if pts.len() > 1 && dist(pts[0], pts[pts.len() - 1]) < 1e-6 {
        pts.pop();
    }
    let n = pts.len();
    // (辺を d だけずらした直線の点, 単位方向)
    let mut e: Vec<(P, P)> = (0..n)
        .map(|i| {
            let (a, b) = (pts[i], pts[(i + 1) % n]);
            let l = dist(a, b);
            let u = [(b[0] - a[0]) / l, (b[1] - a[1]) / l];
            ([a[0] + u[1] * d, a[1] - u[0] * d], u)
        })
        .collect();
    loop {
        let n = e.len();
        if n < 3 {
            return vec![];
        }
        let v: Vec<P> = (0..n)
            .map(|i| {
                let (q0, u0) = e[(i + n - 1) % n];
                let (q1, u1) = e[i];
                let c = u0[0] * u1[1] - u0[1] * u1[0];
                if c.abs() < 1e-12 {
                    return q1;
                }
                let t = ((q1[0] - q0[0]) * u1[1] - (q1[1] - q0[1]) * u1[0]) / c;
                [q0[0] + u0[0] * t, q0[1] + u0[1] * t]
            })
            .collect();
        let bad = (0..n).find(|&i| {
            let w = [v[(i + 1) % n][0] - v[i][0], v[(i + 1) % n][1] - v[i][1]];
            w[0] * e[i].1[0] + w[1] * e[i].1[1] < -1e-9
        });
        match bad {
            None => return v,
            Some(i) => {
                e.remove(i);
            }
        }
    }
}

fn area(p: &[P]) -> f64 {
    daidalos_mech::area(p)
}

/// 領域(外形と穴)の折れ線。外形は反時計回り、穴は時計回り
fn loops(r: &Region) -> (Vec<P>, Vec<Vec<P>>) {
    (poly(&r.outer), r.holes.iter().map(|h| poly(h)).collect())
}

fn sketch<'a>(b: &'a Built, name: &str) -> Result<&'a daidalos_mech::SolvedSketch, String> {
    b.sketches.get(name).ok_or(format!(
        "スケッチ {name} がありません(部品のスケッチ名を指定してください)"
    ))
}

/// 輪郭の `source` に `@outline` を指定すると、部品の底面の外周(B-rep の辺。フィレット後の形)を使う
pub const OUTLINE: &str = "@outline";

fn outline(b: &Built) -> Result<Vec<P>, String> {
    let z = b.bbox.0[2];
    let mut es: Vec<Vec<P>> = b
        .edges
        .iter()
        .filter(|e| e.len() > 1 && e.iter().all(|p| (p[2] - z).abs() < 1e-3))
        .map(|e| e.iter().map(|p| [p[0], p[1]]).collect())
        .collect();
    let mut best: Option<Vec<P>> = None;
    while let Some(mut chain) = es.pop() {
        loop {
            let (s, e) = (chain[0], chain[chain.len() - 1]);
            if chain.len() > 2 && dist(s, e) < 1e-3 {
                break;
            }
            let i = es
                .iter()
                .position(|g| dist(g[0], e) < 1e-3 || dist(g[g.len() - 1], e) < 1e-3);
            let Some(i) = i else { break };
            let mut g = es.remove(i);
            if dist(g[0], e) > 1e-3 {
                g.reverse();
            }
            chain.extend(g.into_iter().skip(1));
        }
        if chain.len() > 3 && dist(chain[0], chain[chain.len() - 1]) < 1e-3 {
            chain.pop();
            if best.as_ref().is_none_or(|b| area(&chain).abs() > area(b).abs()) {
                best = Some(chain);
            }
        }
    }
    let mut v = best.ok_or("底面の外周が見つかりません")?;
    if area(&v) < 0.0 {
        v.reverse();
    }
    Ok(v)
}

fn levels(top: f64, bottom: f64, step: f64) -> Vec<f64> {
    let n = ((top - bottom) / step.max(0.1)).ceil().max(1.0) as usize;
    (1..=n).map(|i| top - (top - bottom) * i as f64 / n as f64).collect()
}

/// 領域の中をたどる走査線(y 一定)。偶奇で内側の区間を返す
fn scan(loops: &[Vec<P>], y: f64) -> Vec<(f64, f64)> {
    let mut xs: Vec<f64> = Vec::new();
    for l in loops {
        let n = l.len();
        for i in 0..n {
            let (a, b) = (l[i], l[(i + 1) % n]);
            if (a[1] > y) != (b[1] > y) {
                xs.push(a[0] + (y - a[1]) / (b[1] - a[1]) * (b[0] - a[0]));
            }
        }
    }
    xs.sort_by(f64::total_cmp);
    xs.as_chunks::<2>().0.iter().map(|c| (c[0], c[1])).collect()
}

fn in_region(loops: &[Vec<P>], p: P) -> bool {
    loops.iter().filter(|l| daidalos_mech::inside(l, p)).count() % 2 == 1
}

pub fn generate(job: &CamJob, b: &Built, op: &Op) -> Result<OpPath, String> {
    let tool = job.tool(op.tool).ok_or(format!("工具 T{} がありません", op.tool))?;
    let r = tool.dia / 2.0;
    let zc = job.clearance();
    let mut out = OpPath::default();
    match &op.kind {
        OpKind::Face {
            strategy,
            z,
            stepover,
            step_down,
        } => {
            let (lo, hi) = (job.stock_min, job.stock_max);
            let s = (stepover * tool.dia).max(0.5);
            let (x0, x1) = (lo[0] - r - 2.0, hi[0] + r + 2.0);
            // 工具の縁が素材の縁から始まる y。工具が素材より広ければ 1 本
            let mut ys = vec![];
            if tool.dia >= hi[1] - lo[1] {
                ys.push((lo[1] + hi[1]) / 2.0);
            } else {
                let mut y = lo[1] + r;
                while y < hi[1] - r {
                    ys.push(y);
                    y += s;
                }
                ys.push(hi[1] - r);
            }
            for zl in levels(hi[2], *z, *step_down) {
                for (k, y) in ys.iter().enumerate() {
                    let rev = strategy == "zigzag" && k % 2 == 1;
                    let (a, e) = if rev { (x1, x0) } else { (x0, x1) };
                    if k == 0 || strategy == "oneway" {
                        out.moves.push(mv(Kind::Rapid, a, *y, zc));
                        out.moves.push(mv(Kind::Plunge, a, *y, zl));
                    } else {
                        out.moves.push(mv(Kind::Feed, a, *y, zl));
                    }
                    out.moves.push(mv(Kind::Feed, e, *y, zl));
                    if strategy == "oneway" {
                        out.moves.push(mv(Kind::Rapid, e, *y, zc));
                    }
                }
                let l = out.moves.last().expect("あり").p;
                out.moves.push(mv(Kind::Rapid, l[0], l[1], zc));
            }
        }
        OpKind::Contour {
            source,
            side,
            bottom,
            comp,
            step_down,
        } => {
            let outer = if source == OUTLINE {
                outline(b)?
            } else {
                let sk = sketch(b, source)?;
                loops(sk.regions.first().ok_or("スケッチに閉じた輪がありません")?).0
            };
            let (shape, d, dir_ccw) = match side.as_str() {
                "outside" => (outer, r, false),
                "inside" => (outer, -r, true),
                "on" => (outer, 0.0, true),
                s => return Err(format!("side {s} は outside・inside・on です")),
            };
            // 工具が進行方向の左にいるように回る(ダウンカット)
            let center = offset(&shape, d);
            if center.len() < 3 {
                return Err("オフセットすると輪が消えます(工具が太すぎます)".into());
            }
            let nominal = if d == 0.0 { shape.clone() } else { offset(&shape, 0.0) };
            let orient = |mut v: Vec<P>| {
                if (area(&v) > 0.0) != dir_ccw {
                    v.reverse();
                }
                v
            };
            // 同じ頂点の対応を保つため、同時に向きをそろえる
            let (c, n) = (center, nominal);
            let flip = (area(&c) > 0.0) != dir_ccw;
            let (c, n) = if flip { (orient(c), orient(n)) } else { (c, n) };
            let m = c.len().min(n.len());
            // 開始点: 最も x が小さい点
            let s0 = (0..m).min_by(|a, b| c[*a][0].total_cmp(&c[*b][0])).expect("あり");
            let at = |i: usize| (c[(s0 + i) % m], n[(s0 + i) % m]);
            // 進入点: 開始点から外側(輪の外へ向かう側)へ r + 2
            let (p0, q0) = at(0);
            let dir_out = {
                let v = [p0[0] - q0[0], p0[1] - q0[1]];
                let l = v[0].hypot(v[1]);
                if l > 1e-9 {
                    [v[0] / l, v[1] / l]
                } else if d >= 0.0 {
                    [-1.0, 0.0]
                } else {
                    [1.0, 0.0]
                }
            };
            let app = [p0[0] + dir_out[0] * 2.0, p0[1] + dir_out[1] * 2.0];
            for zl in levels(job.stock_max[2], *bottom, *step_down) {
                out.moves.push(mv(Kind::Rapid, app[0], app[1], zc));
                out.moves.push(mv(Kind::Plunge, app[0], app[1], zl));
                for i in 0..=m {
                    let (p, q) = at(i);
                    let mut x = mv(Kind::Feed, p[0], p[1], zl);
                    if *comp {
                        x.nom = Some(q);
                        if i == 0 {
                            x.g4x = Some("G41");
                        }
                    }
                    out.moves.push(x);
                }
                let mut e = mv(Kind::Feed, app[0], app[1], zl);
                e.g4x = comp.then_some("G40");
                out.moves.push(e);
                out.moves.push(mv(Kind::Rapid, app[0], app[1], zc));
            }
        }
        OpKind::Pocket {
            source,
            islands,
            floor,
            strategy,
            stepover,
            step_down,
        } => {
            let sk = sketch(b, source)?;
            let reg = sk.regions.first().ok_or("スケッチに閉じた輪がありません")?;
            let (outer, holes) = loops(reg);
            let top = sk.offset;
            let mut isl: Vec<Vec<P>> = holes
                .iter()
                .map(|h| {
                    let mut h = h.clone();
                    h.reverse();
                    h
                })
                .collect();
            for n in islands {
                for rg in &sketch(b, n)?.regions {
                    isl.push(loops(rg).0);
                }
            }
            let inner = offset(&outer, -r);
            if inner.len() < 3 {
                return Err("ポケットが工具径より狭いです".into());
            }
            let grown: Vec<Vec<P>> = isl.iter().map(|i| offset(i, r)).collect();
            let all: Vec<Vec<P>> = std::iter::once(inner.clone()).chain(grown.iter().cloned()).collect();
            let s = (stepover * tool.dia).max(0.3);
            let paths: Vec<Vec<P>> = if strategy == "spiral" {
                if !isl.is_empty() {
                    return Err("島があるポケットは zigzag にしてください(渦巻きは島を避けません)".into());
                }
                let mut v = vec![inner.clone()];
                let mut cur = inner;
                loop {
                    cur = offset(&cur, -s);
                    if cur.len() < 3 || area(&cur) < s * s * 0.1 {
                        break;
                    }
                    v.push(cur.clone());
                }
                v.into_iter()
                    .map(|mut l| {
                        // 時計回り(ダウンカット)で、開始点を最小 x の点にそろえる
                        if area(&l) > 0.0 {
                            l.reverse();
                        }
                        let k = (0..l.len()).min_by(|a, b| l[*a][0].total_cmp(&l[*b][0])).expect("あり");
                        l.rotate_left(k);
                        let first = l[0];
                        l.push(first);
                        l
                    })
                    .collect()
            } else {
                let ymin = inner.iter().map(|p| p[1]).fold(f64::MAX, f64::min);
                let ymax = inner.iter().map(|p| p[1]).fold(f64::MIN, f64::max);
                let mut ys = vec![];
                let mut y = ymin + 1e-6;
                while y < ymax {
                    ys.push(y);
                    y += s;
                }
                ys.push(ymax - 1e-6);
                let mut v: Vec<Vec<P>> = vec![];
                for (k, y) in ys.iter().enumerate() {
                    let mut segs = scan(&all, *y);
                    if k % 2 == 1 {
                        segs.reverse();
                    }
                    for (a, e) in segs {
                        v.push(if k % 2 == 1 {
                            vec![[e, *y], [a, *y]]
                        } else {
                            vec![[a, *y], [e, *y]]
                        });
                    }
                }
                // 仕上げ: 壁と島のまわりを 1 周して、走査線の間に残る部分を削る
                for l in &all {
                    let mut l = l.clone();
                    l.push(l[0]);
                    v.push(l);
                }
                v
            };
            for zl in levels(top, *floor, *step_down) {
                let mut last: Option<P> = None;
                for pl in &paths {
                    let st = pl[0];
                    let link = last.is_some_and(|l| {
                        dist(l, st) < s * 2.5
                            && (1..8).all(|k| {
                                let t = k as f64 / 8.0;
                                let m = [l[0] + (st[0] - l[0]) * t, l[1] + (st[1] - l[1]) * t];
                                in_region(&all, m) || strategy == "spiral"
                            })
                    });
                    if link {
                        out.moves.push(mv(Kind::Feed, st[0], st[1], zl));
                    } else {
                        out.moves.push(mv(Kind::Rapid, st[0], st[1], zc));
                        out.moves.push(mv(Kind::Plunge, st[0], st[1], zl));
                    }
                    for p in &pl[1..] {
                        out.moves.push(mv(Kind::Feed, p[0], p[1], zl));
                    }
                    last = pl.last().copied();
                }
                if let Some(l) = last {
                    out.moves.push(mv(Kind::Rapid, l[0], l[1], zc));
                }
            }
        }
        OpKind::Drill { cycle, depth, .. } => {
            let _ = cycle;
            let mut hs: Vec<_> = b
                .holes
                .iter()
                .filter(|h| tool.kind == "center_drill" || (h.dia - tool.dia).abs() < 0.3)
                .collect();
            if hs.is_empty() {
                return Err(format!("工具 T{} の径に合う穴が B-rep にありません", tool.no));
            }
            // 最近傍順に並べる
            let mut cur = [job.stock_min[0], job.stock_min[1]];
            let mut order = vec![];
            while !hs.is_empty() {
                let i = (0..hs.len())
                    .min_by(|a, b| dist(cur, [hs[*a].x, hs[*a].y]).total_cmp(&dist(cur, [hs[*b].x, hs[*b].y])))
                    .expect("あり");
                let h = hs.remove(i);
                cur = [h.x, h.y];
                order.push(h);
            }
            for h in order {
                let bottom = if tool.kind == "center_drill" {
                    h.top - depth.max(0.5)
                } else if h.through {
                    h.bottom - 0.3 * tool.dia
                } else {
                    h.bottom
                };
                out.drills.push(DrillPt {
                    xy: [h.x, h.y],
                    top: h.top,
                    bottom,
                });
                out.moves.push(mv(Kind::Rapid, h.x, h.y, zc));
                out.moves.push(mv(Kind::Rapid, h.x, h.y, h.top + 2.0));
                out.moves.push(mv(Kind::Plunge, h.x, h.y, bottom));
                out.moves.push(mv(Kind::Rapid, h.x, h.y, zc));
            }
        }
    }
    Ok(out)
}

/// 工程の加工時間(秒): 送り・突っ込み(送りの半分)・早送り(15 m/min)
pub fn seconds(tool: &Tool, p: &OpPath) -> f64 {
    let mut t = 0.0;
    let mut cur: Option<[f64; 3]> = None;
    for m in &p.moves {
        if let Some(c) = cur {
            let l = ((m.p[0] - c[0]).powi(2) + (m.p[1] - c[1]).powi(2) + (m.p[2] - c[2]).powi(2)).sqrt();
            let rate = match m.kind {
                Kind::Rapid => 15000.0,
                Kind::Feed => tool.feed,
                Kind::Plunge => tool.feed / 2.0,
            };
            t += l / rate * 60.0;
        }
        cur = Some(m.p);
    }
    t + 8.0
}
