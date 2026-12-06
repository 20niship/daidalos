//! RANSAC で柱(角柱・円柱)を当てはめる。床を除いた点を平面の格子でつなげて柱の候補にし、候補ごとに円と直線(角柱の向き)を当てる。

use std::collections::HashMap;

use crate::Cloud;

#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    /// 幅・奥行 m と z 軸まわりの向き rad(0 なら辺が x・y 軸に平行)
    Box {
        w: f64,
        d: f64,
        rot: f64,
    },
    Cylinder {
        r: f64,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Column {
    pub center: [f64; 2],
    pub z0: f64,
    pub z1: f64,
    pub shape: Shape,
    /// 当てはめに合った点の割合 0〜1
    pub score: f64,
    pub points: usize,
}

struct Rng(u64);
impl Rng {
    fn next(&mut self, n: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((self.0 >> 33) as usize) % n
    }
}

fn percentile(v: &mut [f64], q: f64) -> f64 {
    v.sort_by(f64::total_cmp);
    v[((v.len() - 1) as f64 * q).round() as usize]
}

/// 床の高さ: 低いほうの 2% の点の高さ
pub fn floor_z(c: &Cloud) -> f64 {
    percentile(&mut c.pts.iter().map(|p| p[2]).collect::<Vec<_>>(), 0.02)
}

fn circle3(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> Option<([f64; 2], f64)> {
    let d = 2.0 * (a[0] * (b[1] - c[1]) + b[0] * (c[1] - a[1]) + c[0] * (a[1] - b[1]));
    if d.abs() < 1e-9 {
        return None;
    }
    let (a2, b2, c2) = (
        a[0] * a[0] + a[1] * a[1],
        b[0] * b[0] + b[1] * b[1],
        c[0] * c[0] + c[1] * c[1],
    );
    let u = [
        (a2 * (b[1] - c[1]) + b2 * (c[1] - a[1]) + c2 * (a[1] - b[1])) / d,
        (a2 * (c[0] - b[0]) + b2 * (a[0] - c[0]) + c2 * (b[0] - a[0])) / d,
    ];
    Some((u, (a[0] - u[0]).hypot(a[1] - u[1])))
}

/// 候補の点(x, y)に、円と角柱を RANSAC で当てて、合うほうを返す
fn fit_xy(xy: &[[f64; 2]], tol: f64, rng: &mut Rng) -> Option<(Shape, [f64; 2], f64)> {
    let n = xy.len();
    // 円
    let mut best_c: Option<(f64, [f64; 2], f64)> = None;
    for _ in 0..300 {
        let (i, j, k) = (rng.next(n), rng.next(n), rng.next(n));
        let Some((c, r)) = circle3(xy[i], xy[j], xy[k]) else {
            continue;
        };
        if !(0.04..0.8).contains(&r) {
            continue;
        }
        let s = xy
            .iter()
            .filter(|p| ((p[0] - c[0]).hypot(p[1] - c[1]) - r).abs() < tol)
            .count() as f64
            / n as f64;
        if best_c.is_none_or(|b| s > b.0) {
            best_c = Some((s, c, r));
        }
    }
    // 直線(角柱の向き)。2 点から出した方向のうち、近くの点が一番多いもの
    let mut best_l: Option<(usize, f64)> = None;
    for _ in 0..300 {
        let (i, j) = (rng.next(n), rng.next(n));
        let (dx, dy) = (xy[j][0] - xy[i][0], xy[j][1] - xy[i][1]);
        let l = dx.hypot(dy);
        if l < 0.1 {
            continue;
        }
        let nrm = [-dy / l, dx / l];
        let cnt = xy
            .iter()
            .filter(|p| ((p[0] - xy[i][0]) * nrm[0] + (p[1] - xy[i][1]) * nrm[1]).abs() < tol)
            .count();
        if best_l.is_none_or(|b| cnt > b.0) {
            best_l = Some((cnt, dy.atan2(dx)));
        }
    }
    let (_, th) = best_l?;
    let rot = th.rem_euclid(std::f64::consts::FRAC_PI_2);
    let (cs, sn) = (rot.cos(), rot.sin());
    let loc: Vec<[f64; 2]> = xy
        .iter()
        .map(|p| [p[0] * cs + p[1] * sn, -p[0] * sn + p[1] * cs])
        .collect();
    let (mut xs, mut ys): (Vec<f64>, Vec<f64>) =
        (loc.iter().map(|p| p[0]).collect(), loc.iter().map(|p| p[1]).collect());
    let (x0, x1, y0, y1) = (
        percentile(&mut xs, 0.01),
        percentile(&mut xs, 0.99),
        percentile(&mut ys, 0.01),
        percentile(&mut ys, 0.99),
    );
    let (w, d, lc) = (x1 - x0, y1 - y0, [(x0 + x1) / 2.0, (y0 + y1) / 2.0]);
    let on_box = loc
        .iter()
        .filter(|p| {
            let e = [(p[0] - lc[0]).abs() - w / 2.0, (p[1] - lc[1]).abs() - d / 2.0];
            // 周(外接矩形の辺)からの距離
            let out = e[0].max(0.0).hypot(e[1].max(0.0));
            (if out > 0.0 { out } else { -e[0].max(e[1]) }) < tol
        })
        .count() as f64
        / n as f64;
    let box_center = [lc[0] * cs - lc[1] * sn, lc[0] * sn + lc[1] * cs];
    match best_c {
        Some((s, c, r)) if s > on_box + 0.05 => Some((Shape::Cylinder { r }, c, s)),
        _ if on_box > 0.3 => Some((Shape::Box { w, d, rot }, box_center, on_box)),
        _ => None,
    }
}

/// 柱を探す。`tol` は当てはめの許容(m)、`min_pts` は候補の最少点数
pub fn fit_columns(c: &Cloud, tol: f64, min_pts: usize) -> Vec<Column> {
    if c.pts.is_empty() {
        return vec![];
    }
    let floor = floor_z(c);
    let cell = 0.15;
    let ck = |p: &[f64; 3]| ((p[0] / cell).floor() as i64, (p[1] / cell).floor() as i64);
    let mut g: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for (i, p) in c.pts.iter().enumerate().filter(|(_, p)| p[2] > floor + 0.4) {
        g.entry(ck(p)).or_default().push(i);
    }
    // 点が十分にあるセルを 8 近傍でつなぐ
    let dense: std::collections::HashSet<(i64, i64)> =
        g.iter().filter(|(_, v)| v.len() >= 8).map(|(k, _)| *k).collect();
    let mut seen = std::collections::HashSet::new();
    let mut keys: Vec<_> = dense.iter().copied().collect();
    keys.sort();
    let mut out = Vec::new();
    let mut rng = Rng(12345);
    for k in keys {
        if !seen.insert(k) {
            continue;
        }
        let mut stack = vec![k];
        let mut cells = vec![k];
        while let Some(q) = stack.pop() {
            for dx in -1..=1 {
                for dy in -1..=1 {
                    let nb = (q.0 + dx, q.1 + dy);
                    if dense.contains(&nb) && seen.insert(nb) {
                        stack.push(nb);
                        cells.push(nb);
                    }
                }
            }
        }
        let idx: Vec<usize> = cells.iter().flat_map(|k| g[k].iter().copied()).collect();
        if idx.len() < min_pts || cells.len() > 40 {
            continue;
        }
        let xy: Vec<[f64; 2]> = idx.iter().map(|&i| [c.pts[i][0], c.pts[i][1]]).collect();
        let mut zs: Vec<f64> = idx.iter().map(|&i| c.pts[i][2]).collect();
        let (z0, z1) = (percentile(&mut zs, 0.005), percentile(&mut zs, 0.995));
        if z1 - z0 < 1.0 {
            continue; // 背の低いもの(機械・箱)は柱にしない
        }
        if let Some((shape, center, score)) = fit_xy(&xy, tol, &mut rng) {
            out.push(Column {
                center,
                z0: floor.min(z0),
                z1,
                shape,
                score,
                points: idx.len(),
            });
        }
    }
    out.sort_by(|a, b| {
        a.center[0]
            .total_cmp(&b.center[0])
            .then(a.center[1].total_cmp(&b.center[1]))
    });
    out
}
