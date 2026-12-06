//! TIN(不整三角網): ドロネー三角形分割・標高の補間・等高線・TIN どうしの差の土量。

use super::Tin;

type P3 = [f64; 3];

/// ドロネー三角形分割(Bowyer-Watson)。同じ位置の点は 1 つにする。
// ponytail: O(n²)。数千点まで。制約(ブレークライン)つきと大きな点群は、空間の索引つきの実装に替える
pub fn delaunay(points: &[P3]) -> Tin {
    let mut pts: Vec<P3> = Vec::new();
    for p in points {
        if !pts
            .iter()
            .any(|q| (q[0] - p[0]).abs() < 1e-9 && (q[1] - p[1]).abs() < 1e-9)
        {
            pts.push(*p);
        }
    }
    let n = pts.len();
    if n < 3 {
        return Tin {
            points: pts,
            triangles: vec![],
        };
    }
    let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for p in &pts {
        for k in 0..2 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    let (c, d) = (
        [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0],
        (hi[0] - lo[0]).max(hi[1] - lo[1]).max(1.0),
    );
    // 超三角形(最後の 3 頂点)
    let mut v: Vec<[f64; 2]> = pts.iter().map(|p| [p[0] - c[0], p[1] - c[1]]).collect();
    v.extend([[-20.0 * d, -d], [20.0 * d, -d], [0.0, 20.0 * d]]);
    let mut tris: Vec<[usize; 3]> = vec![[n, n + 1, n + 2]];
    for i in 0..n {
        let p = v[i];
        let mut edges: Vec<(usize, usize)> = Vec::new();
        tris.retain(|t| {
            if in_circle(v[t[0]], v[t[1]], v[t[2]], p) {
                for e in 0..3 {
                    edges.push((t[e], t[(e + 1) % 3]));
                }
                false
            } else {
                true
            }
        });
        for &(a, b) in &edges {
            if !edges.iter().any(|&(x, y)| x == b && y == a) {
                tris.push([a, b, i]);
            }
        }
    }
    let triangles = tris
        .into_iter()
        .filter(|t| t.iter().all(|&i| i < n))
        .map(|t| [t[0] as u32, t[1] as u32, t[2] as u32])
        .collect();
    Tin { points: pts, triangles }
}

/// 反時計回りの三角形 abc の外接円の内側に p があるか
fn in_circle(a: [f64; 2], b: [f64; 2], c: [f64; 2], p: [f64; 2]) -> bool {
    let (ax, ay, bx, by, cx, cy) = (
        a[0] - p[0],
        a[1] - p[1],
        b[0] - p[0],
        b[1] - p[1],
        c[0] - p[0],
        c[1] - p[1],
    );
    let det = (ax * ax + ay * ay) * (bx * cy - cx * by) - (bx * bx + by * by) * (ax * cy - cx * ay)
        + (cx * cx + cy * cy) * (ax * by - bx * ay);
    let orient = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
    if orient > 0.0 { det > 1e-12 } else { det < -1e-12 }
}

/// 標高を引く索引つきの TIN
pub struct Surface {
    pub tin: Tin,
    lo: [f64; 2],
    cell: f64,
    nx: usize,
    grid: Vec<Vec<u32>>,
}

impl Surface {
    pub fn new(tin: &Tin) -> Surface {
        let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
        for p in &tin.points {
            for k in 0..2 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
        if tin.points.is_empty() {
            (lo, hi) = ([0.0; 2], [1.0; 2]);
        }
        let n = ((tin.triangles.len().max(1) as f64).sqrt().ceil() as usize).clamp(1, 200);
        let cell = ((hi[0] - lo[0]).max(hi[1] - lo[1]) / n as f64).max(1e-6);
        let nx = ((hi[0] - lo[0]) / cell).floor() as usize + 1;
        let ny = ((hi[1] - lo[1]) / cell).floor() as usize + 1;
        let mut grid = vec![Vec::new(); nx * ny];
        for (ti, t) in tin.triangles.iter().enumerate() {
            let ps = t.map(|i| tin.points[i as usize]);
            let r = |k: usize, f: fn(f64, f64) -> f64| ps.iter().map(|p| p[k]).fold(ps[0][k], &f);
            let (x0, x1) = (
                ((r(0, f64::min) - lo[0]) / cell) as usize,
                ((r(0, f64::max) - lo[0]) / cell) as usize,
            );
            let (y0, y1) = (
                ((r(1, f64::min) - lo[1]) / cell) as usize,
                ((r(1, f64::max) - lo[1]) / cell) as usize,
            );
            for y in y0..=y1.min(ny - 1) {
                for x in x0..=x1.min(nx - 1) {
                    grid[y * nx + x].push(ti as u32);
                }
            }
        }
        Surface {
            tin: tin.clone(),
            lo,
            cell,
            nx,
            grid,
        }
    }

    /// 標高(三角網の外は `None`)
    pub fn z(&self, x: f64, y: f64) -> Option<f64> {
        let (cx, cy) = ((x - self.lo[0]) / self.cell, (y - self.lo[1]) / self.cell);
        if cx < 0.0 || cy < 0.0 {
            return None;
        }
        let (cx, cy) = (cx as usize, cy as usize);
        if cx >= self.nx || cy * self.nx >= self.grid.len() {
            return None;
        }
        self.grid[cy * self.nx + cx].iter().find_map(|&ti| {
            let [a, b, c] = self.tin.triangles[ti as usize].map(|i| self.tin.points[i as usize]);
            let d = (b[1] - c[1]) * (a[0] - c[0]) + (c[0] - b[0]) * (a[1] - c[1]);
            if d.abs() < 1e-12 {
                return None;
            }
            let w0 = ((b[1] - c[1]) * (x - c[0]) + (c[0] - b[0]) * (y - c[1])) / d;
            let w1 = ((c[1] - a[1]) * (x - c[0]) + (a[0] - c[0]) * (y - c[1])) / d;
            let w2 = 1.0 - w0 - w1;
            let e = -1e-9;
            (w0 >= e && w1 >= e && w2 >= e).then(|| w0 * a[2] + w1 * b[2] + w2 * c[2])
        })
    }

    pub fn bounds(&self) -> ([f64; 2], [f64; 2]) {
        let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
        for p in &self.tin.points {
            for k in 0..2 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
        (lo, hi)
    }

    pub fn z_range(&self) -> (f64, f64) {
        self.tin
            .points
            .iter()
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), p| {
                (a.min(p[2]), b.max(p[2]))
            })
    }
}

/// 等高線の線分(標高, 端点 2 つ)。間隔 `step` ごと(標高 0 を基準)
pub fn contours(tin: &Tin, step: f64) -> Vec<(f64, [f64; 2], [f64; 2])> {
    let mut out = Vec::new();
    for t in &tin.triangles {
        let p = t.map(|i| tin.points[i as usize]);
        let (zmin, zmax) = p.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), q| {
            (a.min(q[2]), b.max(q[2]))
        });
        let mut lv = (zmin / step).ceil() * step;
        while lv <= zmax {
            let mut hit = Vec::new();
            for e in 0..3 {
                let (a, b) = (p[e], p[(e + 1) % 3]);
                if (a[2] - lv) * (b[2] - lv) < 0.0 {
                    let u = (lv - a[2]) / (b[2] - a[2]);
                    hit.push([a[0] + (b[0] - a[0]) * u, a[1] + (b[1] - a[1]) * u]);
                }
            }
            if let [a, b] = hit[..] {
                out.push((lv, a, b));
            }
            lv += step;
        }
    }
    out
}

/// 2 つの TIN の差の土量(格子 `cell` m)。`from` を `to` に変える: 切土 = `from` が高いところ、盛土 = 低いところ(m³)
pub fn tin_volume(from: &Surface, to: &Surface, cell: f64) -> (f64, f64) {
    let ((a0, a1), (b0, b1)) = (from.bounds(), to.bounds());
    let (lo, hi) = (
        [a0[0].max(b0[0]), a0[1].max(b0[1])],
        [a1[0].min(b1[0]), a1[1].min(b1[1])],
    );
    let (mut cut, mut fill) = (0.0, 0.0);
    let (nx, ny) = (((hi[0] - lo[0]) / cell) as usize, ((hi[1] - lo[1]) / cell) as usize);
    for j in 0..ny {
        for i in 0..nx {
            let (x, y) = (lo[0] + (i as f64 + 0.5) * cell, lo[1] + (j as f64 + 0.5) * cell);
            if let (Some(a), Some(b)) = (from.z(x, y), to.z(x, y)) {
                let d = (a - b) * cell * cell;
                if d > 0.0 { cut += d } else { fill -= d }
            }
        }
    }
    (cut, fill)
}
