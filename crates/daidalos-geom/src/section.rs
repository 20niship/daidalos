//! 断面の切断。段 A は断面と長さから解析的に線分を出し、段 B は層の多角形を切る。

use geo::{MultiPolygon, Polygon};

use crate::tier_b::{Layer, open_ring, ring};
use crate::{Affine, MeshKey, Profile, dot};

/// 切断面。結果の 2D 座標は、水平なら (x, y)、鉛直なら (`dir` 方向の距離, z)
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cut {
    Horizontal { z: f64 },
    Vertical { origin: [f64; 2], dir: [f64; 2] },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Section {
    Lines(Vec<[[f64; 2]; 2]>),
    Polygons(MultiPolygon<f64>),
    /// 段 C: このメッシュ鍵の B-rep をカーネルで切る
    Kernel(MeshKey),
}

impl Cut {
    /// 法線 n と n·x = d の d
    fn plane(&self) -> ([f64; 3], f64) {
        match *self {
            Cut::Horizontal { z } => ([0.0, 0.0, 1.0], z),
            Cut::Vertical { origin, dir } => {
                let e = unit2(dir);
                let n = [-e[1], e[0], 0.0];
                (n, n[0] * origin[0] + n[1] * origin[1])
            }
        }
    }

    pub fn to_2d(&self, p: [f64; 3]) -> [f64; 2] {
        match *self {
            Cut::Horizontal { .. } => [p[0], p[1]],
            Cut::Vertical { origin, dir } => {
                let e = unit2(dir);
                [(p[0] - origin[0]) * e[0] + (p[1] - origin[1]) * e[1], p[2]]
            }
        }
    }
}

/// 三角形メッシュ(ドメインが作ったメッシュ・鉄筋など)の切り口の線分
pub fn mesh(m: &crate::Mesh, t: &Affine, cut: &Cut) -> Vec<[[f64; 2]; 2]> {
    let (n, d) = cut.plane();
    let side: Vec<f64> = m.positions.iter().map(|p| dot(n, t.point(*p)) - d).collect();
    let mut out = Vec::new();
    for tri in &m.triangles {
        let mut pts = Vec::new();
        for k in 0..3 {
            let (i, j) = (tri[k] as usize, tri[(k + 1) % 3] as usize);
            if (side[i] > 0.0) != (side[j] > 0.0) {
                let u = side[i] / (side[i] - side[j]);
                let (a, b) = (t.point(m.positions[i]), t.point(m.positions[j]));
                pts.push(cut.to_2d([
                    a[0] + (b[0] - a[0]) * u,
                    a[1] + (b[1] - a[1]) * u,
                    a[2] + (b[2] - a[2]) * u,
                ]));
            }
        }
        if let [p, q] = pts[..] {
            out.push([p, q]);
        }
    }
    out
}

/// 段 A: 断面を局所 z に `length` 押し出し `t` で置いた柱状体の切り口。側面と端面の平面との交線を解析的に出す
pub fn prism(profile: &Profile, length: f64, t: &Affine, cut: &Cut) -> Vec<[[f64; 2]; 2]> {
    let (n, d) = cut.plane();
    let nl = t.rigid_inverse().vector(n);
    let dl = d - dot(n, [t.0[0][3], t.0[1][3], t.0[2][3]]);
    let loops = profile.loops();
    let out = |p: [f64; 2], z: f64| cut.to_2d(t.point([p[0], p[1], z]));
    let mut segs = Vec::new();
    for l in &loops {
        for i in 0..l.len() {
            let (a, b) = (l[i], l[(i + 1) % l.len()]);
            let c0 = nl[0] * a[0] + nl[1] * a[1] - dl;
            let c1 = nl[0] * (b[0] - a[0]) + nl[1] * (b[1] - a[1]);
            if let [p, q] = zero_on_rect(c0, c1, nl[2], length)[..] {
                let at = |(s, z): (f64, f64)| out([a[0] + s * (b[0] - a[0]), a[1] + s * (b[1] - a[1])], z);
                segs.push([at(p), at(q)]);
            }
        }
    }
    let n2 = [nl[0], nl[1]];
    let len2 = n2[0] * n2[0] + n2[1] * n2[1];
    if len2 > 1e-24 {
        for z in [0.0, length] {
            let rhs = dl - nl[2] * z;
            let origin = [n2[0] * rhs / len2, n2[1] * rhs / len2];
            let e = unit2([-n2[1], n2[0]]);
            for (u0, u1) in line_intervals(&loops, origin, e) {
                let p = |u: f64| out([origin[0] + e[0] * u, origin[1] + e[1] * u], z);
                segs.push([p(u0), p(u1)]);
            }
        }
    }
    segs
}

/// 段 B: 層を切る。水平ならその高さの層の多角形、鉛直なら層ごとの交差区間 × 層の高さの長方形
pub fn layers(layers: &[Layer], cut: &Cut) -> MultiPolygon<f64> {
    match *cut {
        Cut::Horizontal { z } => layers
            .iter()
            .find(|l| l.z0 <= z && z < l.z1)
            .map_or(MultiPolygon(vec![]), |l| l.area.clone()),
        Cut::Vertical { origin, dir } => {
            let e = unit2(dir);
            let mut out: Vec<Polygon<f64>> = Vec::new();
            for l in layers {
                let loops: Vec<Vec<[f64; 2]>> = l
                    .area
                    .iter()
                    .flat_map(|p| std::iter::once(p.exterior()).chain(p.interiors()))
                    .map(open_ring)
                    .collect();
                for (u0, u1) in line_intervals(&loops, origin, e) {
                    out.push(ring(&[[u0, l.z0], [u1, l.z0], [u1, l.z1], [u0, l.z1]]));
                }
            }
            MultiPolygon(out)
        }
    }
}

/// 長方形 [0,1]×[0,len] 上で一次関数 c0 + c1·s + c2·z が 0 になる線分の両端 (s, z)
fn zero_on_rect(c0: f64, c1: f64, c2: f64, len: f64) -> Vec<(f64, f64)> {
    let f = |(s, z): (f64, f64)| c0 + c1 * s + c2 * z;
    let corners = [(0.0, 0.0), (1.0, 0.0), (1.0, len), (0.0, len)];
    if corners.iter().all(|&c| f(c).abs() < 1e-12) {
        // 面がちょうど切断面に乗る: 交線ではなく面なので線分にしない
        return Vec::new();
    }
    let mut pts: Vec<(f64, f64)> = Vec::new();
    for k in 0..4 {
        let (a, b) = (corners[k], corners[(k + 1) % 4]);
        let (fa, fb) = (f(a), f(b));
        let p = if fa.abs() < 1e-12 {
            Some(a)
        } else if fa * fb < 0.0 && fb.abs() >= 1e-12 {
            let t = fa / (fa - fb);
            Some((a.0 + t * (b.0 - a.0), a.1 + t * (b.1 - a.1)))
        } else {
            None
        };
        if let Some(p) = p
            && !pts
                .iter()
                .any(|q| (q.0 - p.0).abs() < 1e-12 && (q.1 - p.1).abs() < 1e-12)
        {
            pts.push(p);
        }
    }
    pts
}

/// 直線 origin + u·e と多角形(外周と穴)の内側の区間 (u0, u1)。偶奇規則
fn line_intervals(loops: &[Vec<[f64; 2]>], origin: [f64; 2], e: [f64; 2]) -> Vec<(f64, f64)> {
    let n = [-e[1], e[0]];
    let side = |p: [f64; 2]| n[0] * (p[0] - origin[0]) + n[1] * (p[1] - origin[1]);
    let mut us = Vec::new();
    for l in loops {
        for i in 0..l.len() {
            let (a, b) = (l[i], l[(i + 1) % l.len()]);
            let (fa, fb) = (side(a), side(b));
            if (fa > 0.0) != (fb > 0.0) {
                let t = fa / (fa - fb);
                let p = [a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])];
                us.push((p[0] - origin[0]) * e[0] + (p[1] - origin[1]) * e[1]);
            }
        }
    }
    us.sort_by(f64::total_cmp);
    us.as_chunks::<2>().0.iter().map(|c| (c[0], c[1])).collect()
}

fn unit2(v: [f64; 2]) -> [f64; 2] {
    let l = v[0].hypot(v[1]);
    [v[0] / l, v[1] / l]
}
