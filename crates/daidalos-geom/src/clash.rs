//! 2 要素の干渉判定: 外接箱 → 凸包(頂点の投影による分離軸)→ 三角形どうし。めり込み量を mm で返す。

use crate::{Aabb, Affine, Mesh, cross, dot, sub, unit};

/// 接しているだけは干渉にしない(m)
const TOL: f64 = 1e-9;

/// 干渉していればめり込み量(mm)。凸包どうしの最小の押し戻し量で、凹んだ形(H 形鋼など)では大きめに出る
pub fn clash(a: &Mesh, ta: &Affine, b: &Mesh, tb: &Affine) -> Option<f64> {
    let pa: Vec<_> = a.positions.iter().map(|p| ta.point(*p)).collect();
    let pb: Vec<_> = b.positions.iter().map(|p| tb.point(*p)).collect();
    let (ba, bb) = (bounds(&pa), bounds(&pb));
    if !ba.intersects(&bb) {
        return None;
    }

    // 凸包: 頂点の投影は凸包の投影と同じ。面の法線と座標軸のどれかで離れていれば干渉しない
    let mut axes: Vec<[f64; 3]> = vec![[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    for (m, p) in [(a, &pa), (b, &pb)] {
        for t in &m.triangles {
            let [x, y, z] = t.map(|i| p[i as usize]);
            let n = cross(sub(y, x), sub(z, x));
            if dot(n, n) > 1e-24 {
                let n = unit(n);
                if !axes.iter().any(|a| dot(*a, n).abs() > 1.0 - 1e-9) {
                    axes.push(n);
                }
            }
        }
    }
    let mut depth = f64::INFINITY;
    for ax in &axes {
        let ((a0, a1), (b0, b1)) = (range(&pa, *ax), range(&pb, *ax));
        let overlap = a1.min(b1) - a0.max(b0);
        if overlap <= TOL {
            return None;
        }
        depth = depth.min(overlap);
    }

    // 三角形どうし。凹んだ形のすき間を通っているだけなら交わらない
    let tris = |m: &Mesh, p: &[[f64; 3]], other: &Aabb| -> Vec<[[f64; 3]; 3]> {
        m.triangles
            .iter()
            .map(|t| t.map(|i| p[i as usize]))
            .filter(|t| bounds(t).intersects(other))
            .collect()
    };
    let (xa, xb) = (tris(a, &pa, &bb), tris(b, &pb, &ba));
    // ponytail: 三角形の総当たり。部材のメッシュは数百三角形まで。段 C の細かいメッシュで遅ければ三角形の BVH を作る
    let hit = xa
        .iter()
        .any(|s| xb.iter().any(|t| bounds(s).intersects(&bounds(t)) && tri_tri(s, t)));
    // 交わらなくても、片方がもう片方の中に丸ごと入っていれば干渉
    if hit || inside(pa[0], b, &pb) || inside(pb[0], a, &pa) {
        Some(depth * 1e3)
    } else {
        None
    }
}

fn bounds(p: &[[f64; 3]]) -> Aabb {
    let mut b = Aabb::EMPTY;
    for x in p {
        b.add(*x);
    }
    b
}

fn range(p: &[[f64; 3]], ax: [f64; 3]) -> (f64, f64) {
    p.iter()
        .map(|x| dot(*x, ax))
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| (lo.min(v), hi.max(v)))
}

/// 三角形どうしが(接するだけでなく)交わるか。分離軸: 法線 2(相手が面を貫くこと)、辺の外積 9。
/// 同じ平面に乗る三角形は面どうしの接触とみなす
fn tri_tri(s: &[[f64; 3]; 3], t: &[[f64; 3]; 3]) -> bool {
    let es = [0, 1, 2].map(|i| sub(s[(i + 1) % 3], s[i]));
    let et = [0, 1, 2].map(|i| sub(t[(i + 1) % 3], t[i]));
    let pierces = |a: &[[f64; 3]; 3], e: &[[f64; 3]; 3], b: &[[f64; 3]; 3]| {
        let n = cross(e[0], e[1]);
        if dot(n, n) < 1e-24 {
            return false;
        }
        let n = unit(n);
        let (lo, hi) = range(b, n);
        let d = dot(a[0], n);
        lo < d - TOL && hi > d + TOL
    };
    if !pierces(s, &es, t) || !pierces(t, &et, s) {
        return false;
    }
    es.iter()
        .flat_map(|a| et.iter().map(move |b| cross(*a, *b)))
        .filter(|a| dot(*a, *a) > 1e-24)
        .all(|a| {
            let a = unit(a);
            let ((s0, s1), (t0, t1)) = (range(s, a), range(t, a));
            // 片方の法線と同じ向きの軸では投影が点になるので、ここは接していても分離としない
            s1.min(t1) - s0.max(t0) >= -TOL
        })
}

/// 点が閉じたメッシュの内側か(半直線と三角形の交点の数の偶奇)
fn inside(p: [f64; 3], m: &Mesh, pos: &[[f64; 3]]) -> bool {
    // 辺や頂点にちょうど当たらないよう、軸からずらした向き
    let d = unit([1.0, 0.000_123_7, 0.000_271_3]);
    let n = m
        .triangles
        .iter()
        .filter(|t| {
            let [a, b, c] = t.map(|i| pos[i as usize]);
            let (e1, e2) = (sub(b, a), sub(c, a));
            let h = cross(d, e2);
            let det = dot(e1, h);
            if det.abs() < 1e-18 {
                return false;
            }
            let s = sub(p, a);
            let u = dot(s, h) / det;
            let q = cross(s, e1);
            let v = dot(d, q) / det;
            u >= 0.0 && v >= 0.0 && u + v <= 1.0 && dot(e2, q) / det > 0.0
        })
        .count();
    n % 2 == 1
}
