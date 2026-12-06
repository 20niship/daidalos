//! 室の検出: 壁の基準線を平面グラフにして、最小の閉じた領域(面)を取り出す。

use std::collections::{BTreeMap, BTreeSet};

use crate::model::signed_area;
use crate::snap::intersect;

type P = [f64; 2];

/// 座標を 1 µm に丸めた節点の鍵
/// 量子化した節点の鍵
type Key = (i64, i64);

fn key(p: P) -> (i64, i64) {
    ((p[0] * 1e6).round() as i64, (p[1] * 1e6).round() as i64)
}

/// 壁の基準線 `walls`(始点・終点)で囲まれた領域の外周(反時計回り)。外側の面と、面積 `min_area` 未満は除く
pub fn detect(walls: &[(P, P)], min_area: f64) -> Vec<Vec<P>> {
    // 1. 交点で線分を分割する(T 字・十字・端点の接触を節点にする)
    let mut edges: BTreeSet<((i64, i64), (i64, i64))> = BTreeSet::new();
    let mut pos: BTreeMap<(i64, i64), P> = BTreeMap::new();
    for (i, w) in walls.iter().enumerate() {
        let mut cuts: Vec<(f64, P)> = vec![(0.0, w.0), (1.0, w.1)];
        let (dx, dy) = (w.1[0] - w.0[0], w.1[1] - w.0[1]);
        let l2 = dx * dx + dy * dy;
        if l2 < 1e-12 {
            continue;
        }
        for o in walls.iter().enumerate().filter(|(j, _)| *j != i).map(|x| x.1) {
            // 端点が相手の線上にあるときも、交差するときも intersect が拾う
            if let Some(p) = intersect(*w, *o) {
                cuts.push((((p[0] - w.0[0]) * dx + (p[1] - w.0[1]) * dy) / l2, p));
            }
        }
        cuts.sort_by(|a, b| a.0.total_cmp(&b.0));
        for c in cuts.windows(2) {
            let (a, b) = (key(c[0].1), key(c[1].1));
            if a != b {
                pos.insert(a, c[0].1);
                pos.insert(b, c[1].1);
                edges.insert((a.min(b), a.max(b)));
            }
        }
    }
    // 2. 行き止まりの枝(次数 1 の節点)を取り除く
    loop {
        let mut deg: BTreeMap<_, usize> = BTreeMap::new();
        for (a, b) in &edges {
            *deg.entry(*a).or_default() += 1;
            *deg.entry(*b).or_default() += 1;
        }
        let before = edges.len();
        edges.retain(|(a, b)| deg[a] > 1 && deg[b] > 1);
        if edges.len() == before {
            break;
        }
    }
    // 3. 節点ごとに出る辺を角度順に並べ、半辺をたどって面を作る
    let mut out: BTreeMap<Key, Vec<(f64, Key)>> = BTreeMap::new();
    for (a, b) in &edges {
        for (u, v) in [(*a, *b), (*b, *a)] {
            let (pu, pv) = (pos[&u], pos[&v]);
            out.entry(u)
                .or_default()
                .push(((pv[1] - pu[1]).atan2(pv[0] - pu[0]), v));
        }
    }
    for v in out.values_mut() {
        v.sort_by(|a, b| a.0.total_cmp(&b.0));
    }
    let mut seen: BTreeSet<((i64, i64), (i64, i64))> = BTreeSet::new();
    let mut faces = Vec::new();
    for (&u0, outs) in &out {
        for &(_, v0) in outs {
            if seen.contains(&(u0, v0)) {
                continue;
            }
            let (mut u, mut v) = (u0, v0);
            let mut ring = Vec::new();
            while seen.insert((u, v)) {
                ring.push(pos[&u]);
                // v で、戻る辺 (v→u) の 1 つ手前(時計回り側)の辺へ進むと、面は常に左手にある
                let o = &out[&v];
                let i = o.iter().position(|x| x.1 == u).expect("双方向の辺");
                let next = o[(i + o.len() - 1) % o.len()].1;
                (u, v) = (v, next);
            }
            // 反時計回りで面積が正のものが内側の面(外側の面は時計回りで負)
            if signed_area(&ring) > min_area {
                faces.push(simplify(ring));
            }
        }
    }
    faces
}

/// 一直線上の頂点を除く
fn simplify(r: Vec<P>) -> Vec<P> {
    let n = r.len();
    (0..n)
        .filter(|&i| {
            let (a, b, c) = (r[(i + n - 1) % n], r[i], r[(i + 1) % n]);
            ((b[0] - a[0]) * (c[1] - b[1]) - (b[1] - a[1]) * (c[0] - b[0])).abs() > 1e-9
        })
        .map(|i| r[i])
        .collect()
}
