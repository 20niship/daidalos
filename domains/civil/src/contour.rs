//! 等高線: TIN の辺で交点を作り、つないで折れ線にする(平滑化・最小長・最小面積・範囲)。

use std::collections::HashMap;

use crate::{SurfaceStyle, Tin};

type P2 = [f64; 2];

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub z: f64,
    pub pts: Vec<P2>,
    pub closed: bool,
    /// 主曲線(`major` 本ごと)
    pub major: bool,
}

type Edge = (u32, u32);

fn edge(a: u32, b: u32) -> Edge {
    (a.min(b), a.max(b))
}

/// 面積(符号なし)
pub fn area(pts: &[P2]) -> f64 {
    (0..pts.len())
        .map(|i| {
            let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
            a[0] * b[1] - b[0] * a[1]
        })
        .sum::<f64>()
        .abs()
        / 2.0
}

pub fn length(pts: &[P2], closed: bool) -> f64 {
    let n = pts.len();
    (0..if closed { n } else { n.saturating_sub(1) })
        .map(|i| {
            let (a, b) = (pts[i], pts[(i + 1) % n]);
            (a[0] - b[0]).hypot(a[1] - b[1])
        })
        .sum()
}

fn chaikin(pts: &[P2], closed: bool) -> Vec<P2> {
    let n = pts.len();
    let mut out = Vec::with_capacity(n * 2);
    let m = if closed { n } else { n - 1 };
    if !closed {
        out.push(pts[0]);
    }
    for i in 0..m {
        let (a, b) = (pts[i], pts[(i + 1) % n]);
        let q = |t: f64| [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
        if !closed && i == 0 {
            out.push(q(0.75));
        } else if !closed && i == m - 1 {
            out.push(q(0.25));
        } else {
            out.extend([q(0.25), q(0.75)]);
        }
    }
    if !closed {
        out.push(pts[n - 1]);
    }
    out
}

/// 等高線の折れ線。標高 0 を基準に `style.interval` ごと。範囲 `style.range` があればその標高だけ
pub fn lines(tin: &Tin, style: &SurfaceStyle) -> Vec<Line> {
    let step = style.interval.max(1e-6);
    let major = style.major.max(1) as i64;
    // 頂点が等高線の標高ちょうどのときも安定して数えるため、ほんの少し上にずらして扱う
    let eps = 1e-9;
    let zv = |i: u32| tin.points[i as usize][2] + eps;
    // (標高の番号, 辺 a, 辺 b, 点 a, 点 b)
    type Seg = (i64, Edge, Edge, P2, P2);
    let mut segs: Vec<Seg> = Vec::new();
    for t in &tin.triangles {
        let z = t.map(zv);
        let (zmin, zmax) = z.iter().fold((f64::MAX, f64::MIN), |(a, b), &v| (a.min(v), b.max(v)));
        let (k0, k1) = ((zmin / step).ceil() as i64, (zmax / step).floor() as i64);
        for k in k0..=k1 {
            let lv = k as f64 * step;
            if let Some([a, b]) = style.range
                && (lv < a - 1e-9 || lv > b + 1e-9)
            {
                continue;
            }
            let mut hit: Vec<(Edge, P2)> = Vec::with_capacity(2);
            for e in 0..3 {
                let (i, j) = (t[e], t[(e + 1) % 3]);
                let (zi, zj) = (zv(i), zv(j));
                if (zi - lv) * (zj - lv) < 0.0 {
                    let u = (lv - zi) / (zj - zi);
                    let (p, q) = (tin.points[i as usize], tin.points[j as usize]);
                    hit.push((edge(i, j), [p[0] + (q[0] - p[0]) * u, p[1] + (q[1] - p[1]) * u]));
                }
            }
            if let [a, b] = hit[..] {
                segs.push((k, a.0, b.0, a.1, b.1));
            }
        }
    }
    segs.sort_by_key(|s| s.0);
    let mut out = Vec::new();
    let mut i = 0;
    while i < segs.len() {
        let k = segs[i].0;
        let j = segs[i..].iter().position(|s| s.0 != k).map_or(segs.len(), |p| i + p);
        out.extend(chain(&segs[i..j], k as f64 * step, k % major == 0, style));
        i = j;
    }
    out
}

fn chain(segs: &[(i64, Edge, Edge, P2, P2)], z: f64, major: bool, style: &SurfaceStyle) -> Vec<Line> {
    let mut at: HashMap<Edge, Vec<usize>> = HashMap::new();
    for (i, s) in segs.iter().enumerate() {
        at.entry(s.1).or_default().push(i);
        at.entry(s.2).or_default().push(i);
    }
    let mut used = vec![false; segs.len()];
    let mut out = Vec::new();
    // 端(辺の相手が無い)から先に歩き、残りは閉じた輪
    let ends = (0..segs.len()).filter(|&i| at[&segs[i].1].len() == 1 || at[&segs[i].2].len() == 1);
    let order: Vec<usize> = ends.chain(0..segs.len()).collect();
    for s in order {
        if used[s] {
            continue;
        }
        used[s] = true;
        let (mut e0, mut e1) = (segs[s].1, segs[s].2);
        // e0 が端なら向きを入れ替えて、端から歩く
        let mut pts = vec![segs[s].3, segs[s].4];
        if at[&e1].len() == 1 && at[&e0].len() != 1 {
            std::mem::swap(&mut e0, &mut e1);
            pts.reverse();
        }
        let start = e0;
        let mut cur = e1;
        let mut closed = false;
        while let Some(&n) = at[&cur].iter().find(|&&n| !used[n]) {
            used[n] = true;
            let (next, p) = if segs[n].1 == cur {
                (segs[n].2, segs[n].4)
            } else {
                (segs[n].1, segs[n].3)
            };
            pts.push(p);
            cur = next;
            if cur == start {
                closed = true;
                break;
            }
        }
        if closed {
            pts.pop();
        }
        if pts.len() < 2 {
            continue;
        }
        for _ in 0..style.smooth.min(4) {
            pts = chaikin(&pts, closed);
        }
        let keep = if closed {
            area(&pts) >= style.min_area.max(1e-6)
        } else {
            length(&pts, false) >= style.min_len
        };
        if keep {
            out.push(Line { z, pts, closed, major });
        }
    }
    out
}
