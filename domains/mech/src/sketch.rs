//! 2D スケッチ(mm)と拘束ソルバ。点・線・円弧・円を持ち、拘束は LM 法(数値ヤコビアン)で解く。
//! solidcraft の `sketch` は依存が重い(フォント・シェイピングなど)ので使わず、必要な拘束だけを自前で持つ。

use std::f64::consts::TAU;

use serde::{Deserialize, Serialize};

use crate::expr::{Params, eval};

/// 図形。数字は `Sketch::pts` の添字。円と円弧の半径は中心から点までの距離
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Ent {
    Line(usize, usize),
    /// 中心 `c`、始点 `a` から終点 `b` へ反時計回り
    Arc {
        c: usize,
        a: usize,
        b: usize,
    },
    Circle {
        c: usize,
        p: usize,
    },
}

/// 拘束。点・図形の添字と、式(パラメータを使える)
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Con {
    Coincident(usize, usize),
    /// 2 点の y が等しい
    Horizontal(usize, usize),
    Vertical(usize, usize),
    /// 図形(線)どうし
    Parallel(usize, usize),
    Perpendicular(usize, usize),
    /// 線と円・円弧
    Tangent(usize, usize),
    Distance(usize, usize, String),
    /// 円・円弧の半径
    Radius(usize, String),
    Fix(usize, [String; 2]),
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Sketch {
    /// XY・XZ・YZ(スケッチ平面の x・y が全体のどの軸か)
    pub plane: String,
    /// 平面の法線方向のずれ(式、mm)
    pub offset: String,
    pub pts: Vec<[f64; 2]>,
    pub ents: Vec<Ent>,
    pub cons: Vec<Con>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Solved {
    pub residual: f64,
    pub iterations: usize,
    /// 動かせる自由度(0 で完全拘束)
    pub dof: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Seg {
    Line([f64; 2], [f64; 2]),
    Arc { c: [f64; 2], r: f64, a0: f64, sweep: f64 },
}

impl Seg {
    pub fn start(&self) -> [f64; 2] {
        match self {
            Seg::Line(a, _) => *a,
            Seg::Arc { c, r, a0, .. } => [c[0] + r * a0.cos(), c[1] + r * a0.sin()],
        }
    }

    pub fn end(&self) -> [f64; 2] {
        match self {
            Seg::Line(_, b) => *b,
            Seg::Arc { c, r, a0, sweep } => [c[0] + r * (a0 + sweep).cos(), c[1] + r * (a0 + sweep).sin()],
        }
    }

    fn flip(&self) -> Seg {
        match self {
            Seg::Line(a, b) => Seg::Line(*b, *a),
            Seg::Arc { c, r, a0, sweep } => Seg::Arc {
                c: *c,
                r: *r,
                a0: a0 + sweep,
                sweep: -sweep,
            },
        }
    }

    /// 平行移動・ミラー(`mx`: x を `2*ax - x` に、`my`: y を `2*ay - y` に)
    pub fn moved(&self, d: [f64; 2], mirror: [Option<f64>; 2]) -> Seg {
        let p = |q: [f64; 2]| {
            [
                mirror[0].map_or(q[0], |a| 2.0 * a - q[0]) + d[0],
                mirror[1].map_or(q[1], |a| 2.0 * a - q[1]) + d[1],
            ]
        };
        match self {
            Seg::Line(a, b) => Seg::Line(p(*a), p(*b)),
            Seg::Arc { c, r, a0, sweep } => {
                let (mut a0, mut sw) = (*a0, *sweep);
                if mirror[0].is_some() {
                    a0 = std::f64::consts::PI - a0;
                    sw = -sw;
                }
                if mirror[1].is_some() {
                    a0 = -a0;
                    sw = -sw;
                }
                Seg::Arc {
                    c: p(*c),
                    r: *r,
                    a0,
                    sweep: sw,
                }
            }
        }
    }
}

/// 外形 1 つと穴(外形は反時計回り、穴は時計回り)
#[derive(Clone, Debug, PartialEq)]
pub struct Region {
    pub outer: Vec<Seg>,
    pub holes: Vec<Vec<Seg>>,
}

/// 線分・円弧を折れ線にする(円弧は 6° ごと)
pub fn poly(segs: &[Seg]) -> Vec<[f64; 2]> {
    let mut out = Vec::new();
    for s in segs {
        match s {
            Seg::Line(a, _) => out.push(*a),
            Seg::Arc { c, r, a0, sweep } => {
                let n = ((sweep.abs() / 6f64.to_radians()).ceil() as usize).max(2);
                out.extend((0..n).map(|i| {
                    let a = a0 + sweep * i as f64 / n as f64;
                    [c[0] + r * a.cos(), c[1] + r * a.sin()]
                }));
            }
        }
    }
    out
}

pub fn area(p: &[[f64; 2]]) -> f64 {
    let n = p.len();
    (0..n)
        .map(|i| p[i][0] * p[(i + 1) % n][1] - p[(i + 1) % n][0] * p[i][1])
        .sum::<f64>()
        / 2.0
}

pub fn inside(p: &[[f64; 2]], q: [f64; 2]) -> bool {
    let n = p.len();
    let mut c = false;
    for i in 0..n {
        let (a, b) = (p[i], p[(i + 1) % n]);
        if (a[1] > q[1]) != (b[1] > q[1]) && q[0] < a[0] + (q[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0]) {
            c = !c;
        }
    }
    c
}

fn dist(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

impl Sketch {
    pub fn offset_mm(&self, p: &Params) -> Result<f64, String> {
        if self.offset.trim().is_empty() {
            Ok(0.0)
        } else {
            eval(&self.offset, p)
        }
    }

    /// 式を評価した値(拘束 1 つにつき最大 2 つ)
    fn values(&self, p: &Params) -> Result<Vec<[f64; 2]>, String> {
        self.cons
            .iter()
            .map(|c| match c {
                Con::Distance(_, _, e) | Con::Radius(_, e) => Ok([eval(e, p)?, 0.0]),
                Con::Fix(_, [x, y]) => Ok([eval(x, p)?, eval(y, p)?]),
                _ => Ok([0.0; 2]),
            })
            .collect()
    }

    fn residuals(&self, x: &[f64], v: &[[f64; 2]]) -> Vec<f64> {
        let pt = |i: usize| [x[2 * i], x[2 * i + 1]];
        let radius = |e: usize| match self.ents.get(e) {
            Some(Ent::Circle { c, p }) => dist(pt(*c), pt(*p)),
            Some(Ent::Arc { c, a, .. }) => dist(pt(*c), pt(*a)),
            _ => 0.0,
        };
        let dir = |e: usize| match self.ents.get(e) {
            Some(Ent::Line(a, b)) => {
                let (a, b) = (pt(*a), pt(*b));
                let d = [b[0] - a[0], b[1] - a[1]];
                let l = d[0].hypot(d[1]).max(1e-9);
                [d[0] / l, d[1] / l]
            }
            _ => [1.0, 0.0],
        };
        let mut r = Vec::new();
        for (k, c) in self.cons.iter().enumerate() {
            match c {
                Con::Coincident(a, b) => {
                    r.push(pt(*a)[0] - pt(*b)[0]);
                    r.push(pt(*a)[1] - pt(*b)[1]);
                }
                Con::Horizontal(a, b) => r.push(pt(*a)[1] - pt(*b)[1]),
                Con::Vertical(a, b) => r.push(pt(*a)[0] - pt(*b)[0]),
                Con::Parallel(a, b) => {
                    let (u, w) = (dir(*a), dir(*b));
                    r.push(u[0] * w[1] - u[1] * w[0]);
                }
                Con::Perpendicular(a, b) => {
                    let (u, w) = (dir(*a), dir(*b));
                    r.push(u[0] * w[0] + u[1] * w[1]);
                }
                Con::Tangent(l, e) => {
                    let center = match self.ents.get(*e) {
                        Some(Ent::Circle { c, .. } | Ent::Arc { c, .. }) => pt(*c),
                        _ => [0.0; 2],
                    };
                    if let Some(Ent::Line(a, _)) = self.ents.get(*l) {
                        let (u, a) = (dir(*l), pt(*a));
                        let d = (center[0] - a[0]) * u[1] - (center[1] - a[1]) * u[0];
                        r.push(d.abs() - radius(*e));
                    }
                }
                Con::Distance(a, b, _) => r.push(dist(pt(*a), pt(*b)) - v[k][0]),
                Con::Radius(e, _) => r.push(radius(*e) - v[k][0]),
                Con::Fix(a, _) => {
                    r.push(pt(*a)[0] - v[k][0]);
                    r.push(pt(*a)[1] - v[k][1]);
                }
            }
        }
        // 円弧の両端は中心から同じ距離
        for e in &self.ents {
            if let Ent::Arc { c, a, b } = e {
                r.push(dist(pt(*c), pt(*a)) - dist(pt(*c), pt(*b)));
            }
        }
        r
    }

    /// 拘束を満たすように点を動かす。満たせなければ Err(拘束が矛盾している)
    pub fn solve(&mut self, p: &Params) -> Result<Solved, String> {
        let v = self.values(p)?;
        for c in &self.cons {
            let (a, b) = match c {
                Con::Coincident(a, b) | Con::Horizontal(a, b) | Con::Vertical(a, b) | Con::Distance(a, b, _) => {
                    (*a, *b)
                }
                Con::Fix(a, _) => (*a, *a),
                _ => (0, 0),
            };
            if a.max(b) >= self.pts.len() {
                return Err(format!("拘束の点 {} がありません", a.max(b)));
            }
        }
        let n = self.pts.len() * 2;
        let mut x: Vec<f64> = self.pts.iter().flatten().copied().collect();
        let mut lambda = 1e-3;
        let mut iterations = 0;
        let norm = |r: &[f64]| r.iter().map(|v| v * v).sum::<f64>().sqrt();
        let mut r = self.residuals(&x, &v);
        while iterations < 200 && norm(&r) > 1e-9 && n > 0 {
            iterations += 1;
            let j = self.jacobian(&x, &v, &r);
            // (JᵀJ + λI) dx = -Jᵀr
            let mut a = vec![vec![0.0; n]; n];
            let mut g = vec![0.0; n];
            for (row, ri) in j.iter().zip(&r) {
                for i in 0..n {
                    g[i] -= row[i] * ri;
                    for k in 0..n {
                        a[i][k] += row[i] * row[k];
                    }
                }
            }
            let mut improved = false;
            for _ in 0..12 {
                let mut m = a.clone();
                (0..n).for_each(|i| m[i][i] += lambda * (1.0 + a[i][i]));
                if let Some(dx) = gauss(m, g.clone()) {
                    let xn: Vec<f64> = x.iter().zip(&dx).map(|(a, b)| a + b).collect();
                    let rn = self.residuals(&xn, &v);
                    if norm(&rn) < norm(&r) {
                        x = xn;
                        r = rn;
                        lambda = (lambda * 0.3).max(1e-12);
                        improved = true;
                        break;
                    }
                }
                lambda *= 10.0;
            }
            if !improved {
                break;
            }
        }
        let residual = norm(&r);
        if residual > 1e-5 {
            return Err(format!(
                "拘束を満たせません(残差 {residual:.3e}。矛盾した寸法・拘束がないか確認してください)"
            ));
        }
        for (i, q) in self.pts.iter_mut().enumerate() {
            *q = [x[2 * i], x[2 * i + 1]];
        }
        let j = self.jacobian(&x, &v, &r);
        let dof = n.saturating_sub(rank(j, n));
        Ok(Solved {
            residual,
            iterations,
            dof,
        })
    }

    fn jacobian(&self, x: &[f64], v: &[[f64; 2]], r0: &[f64]) -> Vec<Vec<f64>> {
        let n = x.len();
        let mut j = vec![vec![0.0; n]; r0.len()];
        let mut xp = x.to_vec();
        for k in 0..n {
            let h = 1e-6 * (1.0 + x[k].abs());
            xp[k] = x[k] + h;
            let r = self.residuals(&xp, v);
            xp[k] = x[k];
            for (row, (a, b)) in j.iter_mut().zip(r.iter().zip(r0)) {
                row[k] = (a - b) / h;
            }
        }
        j
    }

    /// 閉じた輪を外形と穴に分ける(外形は反時計回り、穴は時計回り)
    pub fn regions(&self) -> Result<Vec<Region>, String> {
        let pt = |i: usize| self.pts[i];
        let mut edges: Vec<Seg> = Vec::new();
        let mut loops: Vec<Vec<Seg>> = Vec::new();
        for e in &self.ents {
            match e {
                Ent::Line(a, b) => edges.push(Seg::Line(pt(*a), pt(*b))),
                Ent::Arc { c, a, b } => {
                    let (c, a, b) = (pt(*c), pt(*a), pt(*b));
                    let a0 = (a[1] - c[1]).atan2(a[0] - c[0]);
                    let a1 = (b[1] - c[1]).atan2(b[0] - c[0]);
                    let mut sweep = (a1 - a0).rem_euclid(TAU);
                    if sweep < 1e-9 {
                        sweep = TAU;
                    }
                    edges.push(Seg::Arc {
                        c,
                        r: dist(c, a),
                        a0,
                        sweep,
                    });
                }
                Ent::Circle { c, p } => loops.push(vec![Seg::Arc {
                    c: pt(*c),
                    r: dist(pt(*c), pt(*p)),
                    a0: 0.0,
                    sweep: TAU,
                }]),
            }
        }
        let tol = 1e-4;
        while let Some(first) = edges.pop() {
            let mut chain = vec![first];
            loop {
                let (s, e) = (chain[0].start(), chain.last().expect("あり").end());
                if chain.len() > 1 && dist(s, e) < tol {
                    break;
                }
                let next = edges
                    .iter()
                    .position(|g| dist(g.start(), e) < tol)
                    .map(|i| edges.remove(i))
                    .or_else(|| {
                        edges
                            .iter()
                            .position(|g| dist(g.end(), e) < tol)
                            .map(|i| edges.remove(i).flip())
                    });
                match next {
                    Some(g) => chain.push(g),
                    None if dist(s, e) < tol => break,
                    None => return Err("スケッチの輪が閉じていません".into()),
                }
            }
            loops.push(chain);
        }
        let polys: Vec<Vec<[f64; 2]>> = loops.iter().map(|l| poly(l)).collect();
        // 他の輪に含まれる数(偶数 = 外形、奇数 = 穴)
        let depth: Vec<usize> = (0..loops.len())
            .map(|i| {
                (0..loops.len())
                    .filter(|j| *j != i && inside(&polys[*j], polys[i][0]))
                    .count()
            })
            .collect();
        let mut out: Vec<(usize, Region)> = Vec::new();
        for i in 0..loops.len() {
            if depth[i].is_multiple_of(2) {
                let l = orient(&loops[i], true);
                out.push((
                    i,
                    Region {
                        outer: l,
                        holes: vec![],
                    },
                ));
            }
        }
        for i in 0..loops.len() {
            if depth[i] % 2 == 1 {
                let host = out
                    .iter()
                    .enumerate()
                    .filter(|(_, (k, _))| inside(&polys[*k], polys[i][0]))
                    .min_by(|a, b| area(&polys[a.1.0]).abs().total_cmp(&area(&polys[b.1.0]).abs()))
                    .map(|(h, _)| h);
                if let Some(h) = host {
                    out[h].1.holes.push(orient(&loops[i], false));
                }
            }
        }
        Ok(out.into_iter().map(|(_, r)| r).collect())
    }
}

fn orient(l: &[Seg], ccw: bool) -> Vec<Seg> {
    if (area(&poly(l)) > 0.0) == ccw {
        l.to_vec()
    } else {
        l.iter().rev().map(Seg::flip).collect()
    }
}

/// 部分ピボットのガウス消去。特異なら None
fn gauss(mut a: Vec<Vec<f64>>, mut b: Vec<f64>) -> Option<Vec<f64>> {
    let n = b.len();
    for c in 0..n {
        let p = (c..n).max_by(|i, j| a[*i][c].abs().total_cmp(&a[*j][c].abs()))?;
        if a[p][c].abs() < 1e-14 {
            return None;
        }
        a.swap(c, p);
        b.swap(c, p);
        for r in c + 1..n {
            let f = a[r][c] / a[c][c];
            for k in c..n {
                a[r][k] -= f * a[c][k];
            }
            b[r] -= f * b[c];
        }
    }
    let mut x = vec![0.0; n];
    for r in (0..n).rev() {
        x[r] = (b[r] - (r + 1..n).map(|k| a[r][k] * x[k]).sum::<f64>()) / a[r][r];
    }
    Some(x)
}

fn rank(mut m: Vec<Vec<f64>>, n: usize) -> usize {
    let tol = 1e-5;
    let mut rank = 0;
    for c in 0..n {
        let Some(p) = (rank..m.len()).max_by(|i, j| m[*i][c].abs().total_cmp(&m[*j][c].abs())) else {
            break;
        };
        if m[p][c].abs() < tol {
            continue;
        }
        m.swap(rank, p);
        for r in rank + 1..m.len() {
            let f = m[r][c] / m[rank][c];
            for k in c..n {
                m[r][k] -= f * m[rank][k];
            }
        }
        rank += 1;
    }
    rank
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(w: &str, h: &str) -> Sketch {
        // 点 0..3 を粗い初期値で置き、水平・垂直・寸法・原点固定で解く
        Sketch {
            plane: "XY".into(),
            offset: String::new(),
            pts: vec![[1.0, 2.0], [50.0, 3.0], [48.0, 30.0], [-2.0, 28.0]],
            ents: vec![Ent::Line(0, 1), Ent::Line(1, 2), Ent::Line(2, 3), Ent::Line(3, 0)],
            cons: vec![
                Con::Fix(0, ["0".into(), "0".into()]),
                Con::Horizontal(0, 1),
                Con::Vertical(1, 2),
                Con::Horizontal(2, 3),
                Con::Vertical(3, 0),
                Con::Distance(0, 1, w.into()),
                Con::Distance(1, 2, h.into()),
            ],
        }
    }

    #[test]
    fn 矩形の拘束を解くと寸法どおりで完全拘束() {
        let p = Params::from([("W".into(), 80.0)]);
        let mut s = rect("W", "W/2");
        let r = s.solve(&p).unwrap();
        assert_eq!(r.dof, 0, "{r:?}");
        assert!(
            (s.pts[2][0] - 80.0).abs() < 1e-6 && (s.pts[2][1] - 40.0).abs() < 1e-6,
            "{:?}",
            s.pts
        );
        let reg = s.regions().unwrap();
        assert_eq!(reg.len(), 1);
        assert!((area(&poly(&reg[0].outer)) - 3200.0).abs() < 1e-3);
    }

    #[test]
    fn 矛盾する拘束は失敗する() {
        let mut s = rect("80", "40");
        s.cons.push(Con::Distance(0, 2, "10".into()));
        assert!(s.solve(&Params::new()).is_err());
    }

    #[test]
    fn 円と接線と島は穴になる() {
        let mut s = rect("40", "40");
        s.pts.extend([[20.0, 20.0], [26.0, 20.0]]);
        s.ents.push(Ent::Circle { c: 4, p: 5 });
        s.cons.push(Con::Fix(4, ["20".into(), "20".into()]));
        s.cons.push(Con::Radius(4, "6".into()));
        // 円の半径 6 に接する線(辺 0 を円に接するまで動かす)
        s.cons.pop();
        s.cons.push(Con::Radius(4, "20".into()));
        s.cons.push(Con::Tangent(0, 4));
        let r = s.solve(&Params::new());
        assert!(r.is_ok(), "{r:?}");
        let mut t = rect("40", "40");
        t.pts.extend([[20.0, 20.0], [26.0, 20.0]]);
        t.ents.push(Ent::Circle { c: 4, p: 5 });
        t.cons.push(Con::Fix(4, ["20".into(), "20".into()]));
        t.cons.push(Con::Radius(4, "6".into()));
        t.solve(&Params::new()).unwrap();
        let reg = t.regions().unwrap();
        assert_eq!((reg.len(), reg[0].holes.len()), (1, 1));
        assert!(area(&poly(&reg[0].holes[0])) < 0.0, "穴は時計回り");
    }
}
