//! 天井内の自動ルーティング: 空間を格子にして、障害物(構造・設備・他の系統)を避ける A*(曲がりにペナルティ)。

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use daidalos_geom::Aabb;

#[derive(Clone, Debug)]
pub struct Route {
    /// 曲がり角を含む経路(始点・終点も含む)
    pub points: Vec<[f64; 3]>,
    pub length: f64,
    pub bends: usize,
}

pub struct Opts {
    /// 格子の間隔 m
    pub cell: f64,
    /// 障害物を広げる量 m(ダクトの寸法の半分 + 余裕)
    pub clearance: f64,
    /// 通れる高さの範囲 m
    pub z: (f64, f64),
}

const DIRS: [[i64; 3]; 6] = [[1, 0, 0], [-1, 0, 0], [0, 1, 0], [0, -1, 0], [0, 0, 1], [0, 0, -1]];
const STEP: u32 = 100;
const VERT: u32 = 40;
const BEND: u32 = 300;

/// `from` を格子の原点にして、`to` に最も近い格子点までの経路を探す。返す終点は格子点(`to` から cell/2 以内)
pub fn route(obstacles: &[Aabb], from: [f64; 3], to: [f64; 3], o: &Opts) -> Result<Route, String> {
    let c = o.cell;
    let zlo = o.z.0.min(from[2]).min(to[2]);
    let zhi = o.z.1.max(from[2]).max(to[2]);
    let mut lo = [from[0].min(to[0]), from[1].min(to[1])];
    let mut hi = [from[0].max(to[0]), from[1].max(to[1])];
    for b in obstacles {
        for k in 0..2 {
            lo[k] = lo[k].min(b.min[k]);
            hi[k] = hi[k].max(b.max[k]);
        }
    }
    let idx = |v: f64, o: f64| ((v - o) / c).floor() as i64;
    let (i0, i1) = (idx(lo[0] - 2.0, from[0]), idx(hi[0] + 2.0, from[0]) + 1);
    let (j0, j1) = (idx(lo[1] - 2.0, from[1]), idx(hi[1] + 2.0, from[1]) + 1);
    let (k0, k1) = (idx(zlo, from[2]), idx(zhi, from[2]) + 1);
    let (nx, ny, nz) = ((i1 - i0) as usize, (j1 - j0) as usize, (k1 - k0) as usize);
    if nx * ny * nz > 8_000_000 {
        return Err("格子が大きすぎます(cell を大きくしてください)".into());
    }
    let cell_of = |i: i64, j: i64, k: i64| ((k - k0) as usize * ny + (j - j0) as usize) * nx + (i - i0) as usize;
    let pos = |i: i64, j: i64, k: i64| [from[0] + i as f64 * c, from[1] + j as f64 * c, from[2] + k as f64 * c];
    let inside = |i: i64, j: i64, k: i64| (i0..i1).contains(&i) && (j0..j1).contains(&j) && (k0..k1).contains(&k);
    let mut blocked = vec![false; nx * ny * nz];
    for b in obstacles {
        let cl = o.clearance;
        let ri = |a: usize, org: f64, n0: i64, n1: i64| {
            let lo = ((b.min[a] - cl - org) / c + 1e-9).ceil() as i64;
            let hi = ((b.max[a] + cl - org) / c - 1e-9).floor() as i64;
            (lo.max(n0), hi.min(n1 - 1))
        };
        let (a0, a1) = ri(0, from[0], i0, i1);
        let (b0, b1) = ri(1, from[1], j0, j1);
        let (c0, c1) = ri(2, from[2], k0, k1);
        for k in c0..=c1 {
            for j in b0..=b1 {
                for i in a0..=a1 {
                    blocked[cell_of(i, j, k)] = true;
                }
            }
        }
    }
    let start = (0, 0, 0);
    let g = |p: [f64; 3]| {
        (
            ((p[0] - from[0]) / c).round() as i64,
            ((p[1] - from[1]) / c).round() as i64,
            ((p[2] - from[2]) / c).round() as i64,
        )
    };
    if !inside(start.0, start.1, start.2) || blocked[cell_of(start.0, start.1, start.2)] {
        return Err("始点が障害物の中(または高さの範囲の外)にあります".into());
    }
    let mut goal = g(to);
    if !inside(goal.0, goal.1, goal.2) {
        return Err("終点が高さの範囲の外にあります".into());
    }
    if blocked[cell_of(goal.0, goal.1, goal.2)] {
        // 最も近い空きの格子点へ
        let mut best: Option<((i64, i64, i64), i64)> = None;
        for dk in -4..=4i64 {
            for dj in -4..=4i64 {
                for di in -4..=4i64 {
                    let p = (goal.0 + di, goal.1 + dj, goal.2 + dk);
                    if inside(p.0, p.1, p.2) && !blocked[cell_of(p.0, p.1, p.2)] {
                        let d = di.abs() + dj.abs() + dk.abs();
                        if best.is_none_or(|b| d < b.1) {
                            best = Some((p, d));
                        }
                    }
                }
            }
        }
        goal = best.ok_or("終点の近くに空きがありません")?.0;
    }
    let ncell = nx * ny * nz;
    let sidx = |i: i64, j: i64, k: i64, d: usize| cell_of(i, j, k) * 7 + d;
    let mut gscore = vec![u32::MAX; ncell * 7];
    let mut came: Vec<u32> = vec![u32::MAX; ncell * 7];
    let h = |i: i64, j: i64, k: i64| ((goal.0 - i).abs() + (goal.1 - j).abs() + (goal.2 - k).abs()) as u32 * STEP;
    let s0 = sidx(0, 0, 0, 6);
    gscore[s0] = 0;
    let mut open = BinaryHeap::new();
    open.push(Reverse((h(0, 0, 0), s0 as u32)));
    let mut found = None;
    while let Some(Reverse((_, s))) = open.pop() {
        let s = s as usize;
        let (cell, d) = (s / 7, s % 7);
        let (i, j, k) = (
            (cell % nx) as i64 + i0,
            ((cell / nx) % ny) as i64 + j0,
            (cell / (nx * ny)) as i64 + k0,
        );
        if (i, j, k) == goal {
            found = Some(s);
            break;
        }
        let gs = gscore[s];
        for (nd, dv) in DIRS.iter().enumerate() {
            let (ni, nj, nk) = (i + dv[0], j + dv[1], k + dv[2]);
            if !inside(ni, nj, nk) || blocked[cell_of(ni, nj, nk)] {
                continue;
            }
            let cost = gs + STEP + if nd >= 4 { VERT } else { 0 } + if d != 6 && d != nd { BEND } else { 0 };
            let ns = sidx(ni, nj, nk, nd);
            if cost < gscore[ns] {
                gscore[ns] = cost;
                came[ns] = s as u32;
                open.push(Reverse((cost + h(ni, nj, nk), ns as u32)));
            }
        }
    }
    let end = found.ok_or("経路が見つかりません(障害物で塞がれています)")?;
    let mut cells = Vec::new();
    let mut cur = end;
    loop {
        let cell = cur / 7;
        cells.push((
            (cell % nx) as i64 + i0,
            ((cell / nx) % ny) as i64 + j0,
            (cell / (nx * ny)) as i64 + k0,
        ));
        if came[cur] == u32::MAX {
            break;
        }
        cur = came[cur] as usize;
    }
    cells.reverse();
    // 曲がり角だけ残す
    let mut pts = vec![cells[0]];
    for w in cells.windows(3) {
        let d0 = (w[1].0 - w[0].0, w[1].1 - w[0].1, w[1].2 - w[0].2);
        let d1 = (w[2].0 - w[1].0, w[2].1 - w[1].1, w[2].2 - w[1].2);
        if d0 != d1 {
            pts.push(w[1]);
        }
    }
    pts.push(*cells.last().expect("空でない"));
    pts.dedup();
    let points: Vec<[f64; 3]> = pts.iter().map(|p| pos(p.0, p.1, p.2)).collect();
    let length = points
        .windows(2)
        .map(|w| (0..3).map(|k| (w[1][k] - w[0][k]).powi(2)).sum::<f64>().sqrt())
        .sum();
    Ok(Route {
        bends: points.len().saturating_sub(2),
        points,
        length,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 壁を避けて回り込み_障害物に入らない() {
        // x = 5 に y = -3〜3 の壁(高さ全域)
        let wall = Aabb {
            min: [4.8, -3.0, -5.0],
            max: [5.2, 3.0, 5.0],
        };
        let o = Opts {
            cell: 0.5,
            clearance: 0.3,
            z: (-0.5, 0.5),
        };
        let r = route(&[wall], [0.0, 0.0, 0.0], [10.0, 0.0, 0.0], &o).unwrap();
        assert!(r.length > 10.0 + 4.0, "回り込む: {}", r.length);
        assert!(r.bends >= 2);
        for w in r.points.windows(2) {
            // 辺は軸に平行で、障害物(広げた箱)と交わらない
            for t in 0..=20 {
                let u = t as f64 / 20.0;
                let p: Vec<f64> = (0..3).map(|k| w[0][k] + (w[1][k] - w[0][k]) * u).collect();
                let hit = (0..3).all(|k| p[k] > wall.min[k] - 0.3 + 1e-6 && p[k] < wall.max[k] + 0.3 - 1e-6);
                assert!(!hit, "{p:?}");
            }
        }
    }

    #[test]
    fn 始点が障害物の中なら失敗する() {
        let wall = Aabb {
            min: [-1.0, -1.0, -5.0],
            max: [1.0, 1.0, 5.0],
        };
        let o = Opts {
            cell: 0.5,
            clearance: 0.1,
            z: (-0.5, 0.5),
        };
        assert!(route(&[wall], [0.0, 0.0, 0.0], [10.0, 0.0, 0.0], &o).is_err());
    }
}
