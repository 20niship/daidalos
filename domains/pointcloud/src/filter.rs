//! フィルタ: 統計的外れ値除去・ボクセルダウンサンプリング・高さの切り出し(床の除去)。

use std::collections::HashMap;

use crate::Cloud;

fn key(p: [f64; 3], h: f64) -> (i64, i64, i64) {
    (
        (p[0] / h).floor() as i64,
        (p[1] / h).floor() as i64,
        (p[2] / h).floor() as i64,
    )
}

/// ボクセル内の点を 1 点(重心)にする
/// ボクセルごとの (座標の和, 色の和, 点数)
type Acc = ([f64; 3], [u32; 3], u32);

pub fn voxel(c: &Cloud, h: f64) -> Cloud {
    let mut m: HashMap<(i64, i64, i64), Acc> = HashMap::new();
    for (i, p) in c.pts.iter().enumerate() {
        let e = m.entry(key(*p, h)).or_insert(([0.0; 3], [0; 3], 0));
        for k in 0..3 {
            e.0[k] += p[k];
            if let Some(r) = c.rgb.get(i) {
                e.1[k] += r[k] as u32;
            }
        }
        e.2 += 1;
    }
    let mut v: Vec<_> = m.into_iter().collect();
    v.sort_by_key(|x| x.0);
    let mut out = Cloud::default();
    for (_, (s, r, n)) in v {
        out.pts.push(s.map(|x| x / n as f64));
        if !c.rgb.is_empty() {
            out.rgb.push(r.map(|x| (x / n) as u8));
        }
    }
    out
}

/// 近傍 `k` 点の平均距離が、全体の平均 + `sigma` × 標準偏差を超える点を除く。除いた点の数も返す
pub fn outliers(c: &Cloud, k: usize, sigma: f64) -> (Cloud, usize) {
    let n = c.pts.len();
    if n <= k + 1 {
        return (c.clone(), 0);
    }
    let (lo, hi) = c.bounds();
    // 格子の 1 辺は、1 セルに点がおよそ k 個入る大きさ
    let vol = (hi[0] - lo[0]).max(1e-3) * (hi[1] - lo[1]).max(1e-3) * (hi[2] - lo[2]).max(1e-3);
    let h = (vol / n as f64 * k as f64).cbrt().max(1e-3) * 1.5;
    let mut g: HashMap<(i64, i64, i64), Vec<usize>> = HashMap::new();
    for (i, p) in c.pts.iter().enumerate() {
        g.entry(key(*p, h)).or_default().push(i);
    }
    let md: Vec<f64> = c
        .pts
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let (a, b, d) = key(*p, h);
            let mut ds: Vec<f64> = Vec::new();
            for x in a - 1..=a + 1 {
                for y in b - 1..=b + 1 {
                    for z in d - 1..=d + 1 {
                        for &j in g.get(&(x, y, z)).into_iter().flatten() {
                            if j != i {
                                let q = c.pts[j];
                                ds.push(((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2) + (p[2] - q[2]).powi(2)).sqrt());
                            }
                        }
                    }
                }
            }
            if ds.len() < k {
                return f64::INFINITY; // 近くに点がほとんどない
            }
            ds.select_nth_unstable_by(k - 1, f64::total_cmp);
            ds[..k].iter().sum::<f64>() / k as f64
        })
        .collect();
    let fin: Vec<f64> = md.iter().copied().filter(|d| d.is_finite()).collect();
    let mean = fin.iter().sum::<f64>() / fin.len().max(1) as f64;
    let sd = (fin.iter().map(|d| (d - mean).powi(2)).sum::<f64>() / fin.len().max(1) as f64).sqrt();
    let keep: Vec<bool> = md.iter().map(|d| *d <= mean + sigma * sd).collect();
    let dropped = keep.iter().filter(|k| !**k).count();
    (c.subset(&keep), dropped)
}

/// 高さ z が `lo..=hi` の点だけ残す
pub fn crop_z(c: &Cloud, lo: f64, hi: f64) -> Cloud {
    c.subset(&c.pts.iter().map(|p| p[2] >= lo && p[2] <= hi).collect::<Vec<_>>())
}
