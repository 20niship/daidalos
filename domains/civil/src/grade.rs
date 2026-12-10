//! 敷地造成: フィーチャライン(折れ線)と目標標高・勾配から、既存地盤にすり付く計画面(TIN)を作る。

use crate::Tin;
use crate::surface::inside;
use crate::tin::Surface;

type P3 = [f64; 3];

#[derive(Clone, Debug)]
pub struct Feature {
    pub pts: Vec<P3>,
    /// 閉じていれば内側を平らな造成面(計画高の面)にする
    pub closed: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct GradeParams {
    /// 切土・盛土の法面勾配 1 : n
    pub cut_slope: f64,
    pub fill_slope: f64,
    /// 計画面の格子 m
    pub cell: f64,
    /// フィーチャラインから法面を伸ばす最大の距離 m
    pub margin: f64,
}

/// 線上の点で最も近いものとその距離・標高
fn nearest(f: &Feature, p: [f64; 2]) -> (f64, f64) {
    let n = f.pts.len();
    let segs = if f.closed { n } else { n - 1 };
    let mut best = (f64::INFINITY, 0.0);
    for i in 0..segs {
        let (a, b) = (f.pts[i], f.pts[(i + 1) % n]);
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let l2 = dx * dx + dy * dy;
        let t = if l2 < 1e-12 {
            0.0
        } else {
            (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l2).clamp(0.0, 1.0)
        };
        let d = (p[0] - a[0] - t * dx).hypot(p[1] - a[1] - t * dy);
        if d < best.0 {
            best = (d, a[2] + (b[2] - a[2]) * t);
        }
    }
    best
}

/// 閉じたフィーチャラインの内側の高さ。z がそろっていれば平ら、ばらつけば最小二乗の平面
fn pad_plane(f: &Feature) -> Box<dyn Fn([f64; 2]) -> f64> {
    let n = f.pts.len() as f64;
    let (mx, my, mz) = f
        .pts
        .iter()
        .fold((0.0, 0.0, 0.0), |s, p| (s.0 + p[0] / n, s.1 + p[1] / n, s.2 + p[2] / n));
    let (mut sxx, mut sxy, mut syy, mut sxz, mut syz) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for p in &f.pts {
        let (x, y, z) = (p[0] - mx, p[1] - my, p[2] - mz);
        (sxx, sxy, syy, sxz, syz) = (sxx + x * x, sxy + x * y, syy + y * y, sxz + x * z, syz + y * z);
    }
    let det = sxx * syy - sxy * sxy;
    let (a, b) = if det.abs() < 1e-9 {
        (0.0, 0.0)
    } else {
        ((sxz * syy - syz * sxy) / det, (syz * sxx - sxz * sxy) / det)
    };
    Box::new(move |p| mz + a * (p[0] - mx) + b * (p[1] - my))
}

/// 計画面。地盤 `g` の範囲のうち、フィーチャラインから `margin` 以内を格子で作る
pub fn grade(g: &Surface, f: &Feature, p: &GradeParams) -> Tin {
    let (mut lo, mut hi) = ([f64::MAX; 2], [f64::MIN; 2]);
    for q in &f.pts {
        for k in 0..2 {
            lo[k] = lo[k].min(q[k] - p.margin);
            hi[k] = hi[k].max(q[k] + p.margin);
        }
    }
    let cell = p.cell.max(0.1);
    let (nx, ny) = (
        ((hi[0] - lo[0]) / cell).ceil() as usize,
        ((hi[1] - lo[1]) / cell).ceil() as usize,
    );
    let poly: Vec<[f64; 2]> = f.pts.iter().map(|q| [q[0], q[1]]).collect();
    let plane = (f.closed && f.pts.len() >= 3).then(|| pad_plane(f));
    let mut pts = Vec::new();
    let mut idx = vec![u32::MAX; (nx + 1) * (ny + 1)];
    for j in 0..=ny {
        for i in 0..=nx {
            let q = [lo[0] + i as f64 * cell, lo[1] + j as f64 * cell];
            let Some(gz) = g.z(q[0], q[1]) else { continue };
            let (d, zf) = nearest(f, q);
            let z = match &plane {
                Some(pl) if inside(&poly, q) => pl(q),
                _ if d > p.margin => gz,
                _ if gz >= zf => (zf + d / p.cut_slope).min(gz),
                _ => (zf - d / p.fill_slope).max(gz),
            };
            idx[j * (nx + 1) + i] = pts.len() as u32;
            pts.push([q[0], q[1], z]);
        }
    }
    let mut triangles = Vec::new();
    for j in 0..ny {
        for i in 0..nx {
            let k = |a: usize, b: usize| idx[(j + b) * (nx + 1) + i + a];
            let (p00, p10, p01, p11) = (k(0, 0), k(1, 0), k(0, 1), k(1, 1));
            if [p00, p10, p01, p11].iter().all(|&v| v != u32::MAX) {
                triangles.push([p00, p10, p11]);
                triangles.push([p00, p11, p01]);
            }
        }
    }
    Tin { points: pts, triangles }
}
