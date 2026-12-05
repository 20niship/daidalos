//! 段 A: 断面 × 押し出し方向 × 長さから、B-rep を通さずにメッシュと変換行列を作る。

use geo::{LineString, Polygon, TriangulateEarcut};

use crate::{Affine, Mesh, Profile, cross, dot, sub, unit};

/// 断面を局所 z 方向に 0 から `length` まで押し出したメッシュ(局所座標)
pub fn prism(profile: &Profile, length: f64) -> Mesh {
    let loops = profile.loops();
    let mut m = Mesh::default();
    for l in &loops {
        side(&mut m, l, 0.0, length);
    }
    let poly = polygon(&loops);
    cap(&mut m, &poly, 0.0, false);
    cap(&mut m, &poly, length, true);
    m
}

/// 基準線 `start`→`end` に沿う部材の変換行列。局所 y は上向き(鉛直材は局所 x が `roll` 方向)
pub fn frame(start: [f64; 3], end: [f64; 3], roll: f64) -> Affine {
    let z = unit(sub(end, start));
    let (x, y) = if z[0].abs() < 1e-9 && z[1].abs() < 1e-9 {
        let x = [roll.cos(), roll.sin(), 0.0];
        (x, cross(z, x))
    } else {
        let x = unit(cross([0.0, 0.0, 1.0], z));
        let y = cross(z, x);
        let (c, s) = (roll.cos(), roll.sin());
        (
            [0, 1, 2].map(|k| c * x[k] + s * y[k]),
            [0, 1, 2].map(|k| -s * x[k] + c * y[k]),
        )
    };
    Affine::from_axes(x, y, z, start)
}

pub fn length(start: [f64; 3], end: [f64; 3]) -> f64 {
    let d = sub(end, start);
    dot(d, d).sqrt()
}

pub(crate) fn polygon(loops: &[Vec<[f64; 2]>]) -> Polygon<f64> {
    let ring = |l: &Vec<[f64; 2]>| LineString::from(l.clone());
    Polygon::new(ring(&loops[0]), loops[1..].iter().map(ring).collect())
}

/// ループ(外周は反時計回り、穴は時計回り)の側面を z0〜z1 で張る
pub(crate) fn side(m: &mut Mesh, l: &[[f64; 2]], z0: f64, z1: f64) {
    let n = l.len();
    let o = m.positions.len() as u32;
    for p in l {
        m.positions.push([p[0], p[1], z0]);
        m.positions.push([p[0], p[1], z1]);
    }
    for i in 0..n as u32 {
        let j = (i + 1) % n as u32;
        let (a0, a1, b0, b1) = (o + 2 * i, o + 2 * i + 1, o + 2 * j, o + 2 * j + 1);
        m.triangles.push([a0, b0, b1]);
        m.triangles.push([a0, b1, a1]);
    }
}

/// 多角形を高さ z の面として三角形分割する。`up` なら +z 向き
pub(crate) fn cap(m: &mut Mesh, poly: &Polygon<f64>, z: f64, up: bool) {
    let t = poly.earcut_triangulation();
    let o = m.positions.len() as u32;
    m.positions.extend(t.vertices.iter().map(|v| [v[0], v[1], z]));
    for c in t.triangle_indices.as_chunks::<3>().0 {
        let [a, b, c] = [c[0], c[1], c[2]].map(|i| o + i as u32);
        let [pa, pb, pc] = [a, b, c].map(|i| m.positions[i as usize]);
        let ccw = cross(sub(pb, pa), sub(pc, pa))[2] > 0.0;
        m.triangles.push(if ccw == up { [a, b, c] } else { [a, c, b] });
    }
}
