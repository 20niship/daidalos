//! 曲がり管・曲がりダクトの中心線(円弧)と、断面を中心線に沿わせたチューブのメッシュ。
//! プラント配管のエルボと MEP の継手が同じ関数を使う。

use crate::Mesh;

type V3 = [f64; 3];

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn mul(a: V3, k: f64) -> V3 {
    [a[0] * k, a[1] * k, a[2] * k]
}
fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn unit(a: V3) -> V3 {
    let l = dot(a, a).sqrt();
    if l < 1e-12 { a } else { mul(a, 1.0 / l) }
}

/// 曲がりの中心線の点列。折れ点 `p`、接点 `e0`(進入側)と `e1`(退出側)。
/// 曲がりが 5° 未満(または折り返し)は 2 点(弦)、それ以外は接線長から決めた曲率半径の円弧を `step_deg` 刻みで折れ線にする
pub fn bend_arc(e0: V3, p: V3, e1: V3, step_deg: f64) -> Vec<V3> {
    let (u0, u1) = (unit(sub(p, e0)), unit(sub(e1, p)));
    let th = dot(u0, u1).clamp(-1.0, 1.0).acos();
    if !(5f64.to_radians()..=175f64.to_radians()).contains(&th) {
        return vec![e0, e1];
    }
    let t = dot(sub(p, e0), sub(p, e0)).sqrt();
    let r = t / (th / 2.0).tan();
    let n = unit(sub(u1, mul(u0, dot(u0, u1))));
    let c = add(e0, mul(n, r));
    let k = ((th.to_degrees() / step_deg).ceil() as usize).max(2);
    (0..=k)
        .map(|i| {
            let f = th * i as f64 / k as f64;
            add(c, add(mul(n, -r * f.cos()), mul(u0, r * f.sin())))
        })
        .collect()
}

/// 中心線上の断面 1 つ: 位置と、その寸法(円は `w` が直径)
#[derive(Clone, Copy, Debug)]
pub struct Station {
    pub at: V3,
    pub w: f64,
    pub h: f64,
}

/// 断面を中心線に沿わせたチューブ(両端に蓋)。`round` なら円(直径 `w`)、そうでなければ幅 `w`(水平方向)×高さ `h`(鉛直方向)の矩形。
/// 向きは直線のダクトと同じで、鉛直を基準にする
pub fn tube(stations: &[Station], round: bool) -> Mesh {
    let n = stations.len();
    let mut m = Mesh::default();
    if n < 2 {
        return m;
    }
    let ring: usize = if round { 16 } else { 4 };
    for (i, s) in stations.iter().enumerate() {
        let t = unit(sub(stations[(i + 1).min(n - 1)].at, stations[i.saturating_sub(1)].at));
        let z = [0.0, 0.0, 1.0];
        let side = if cross(z, t).iter().map(|x| x * x).sum::<f64>() > 1e-6 {
            unit(cross(z, t))
        } else {
            [1.0, 0.0, 0.0]
        };
        let up = unit(cross(t, side));
        for k in 0..ring {
            let (a, b) = if round {
                let f = std::f64::consts::TAU * k as f64 / ring as f64;
                (f.cos() * s.w / 2.0, f.sin() * s.w / 2.0)
            } else {
                let q = [(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)][k];
                (q.0 * s.w / 2.0, q.1 * s.h / 2.0)
            };
            m.positions.push(add(s.at, add(mul(side, a), mul(up, b))));
        }
    }
    let r = ring as u32;
    for i in 0..n as u32 - 1 {
        for k in 0..r {
            let (a, b) = (i * r + k, i * r + (k + 1) % r);
            let (c, d) = (a + r, b + r);
            m.triangles.push([a, b, d]);
            m.triangles.push([a, d, c]);
        }
    }
    // 蓋(扇形)
    for k in 1..r - 1 {
        m.triangles.push([0, k + 1, k]);
        let o = (n as u32 - 1) * r;
        m.triangles.push([o, o + k, o + k + 1]);
    }
    // 外向きが反時計回りになるよう、体積が負なら全体を反転する
    let vol: f64 = m
        .triangles
        .iter()
        .map(|t| {
            let (a, b, c) = (
                m.positions[t[0] as usize],
                m.positions[t[1] as usize],
                m.positions[t[2] as usize],
            );
            dot(a, cross(b, c)) / 6.0
        })
        .sum();
    if vol < 0.0 {
        for t in &mut m.triangles {
            t.swap(1, 2);
        }
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 九十度の曲がりは円弧になり体積が正() {
        let a = bend_arc([0.7, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 0.3, 0.0], 15.0);
        assert!(a.len() >= 4);
        for q in &a {
            let d = ((q[0] - 0.7).powi(2) + (q[1] - 0.3).powi(2)).sqrt();
            assert!((d - 0.3).abs() < 1e-9);
        }
        let st: Vec<Station> = a.iter().map(|p| Station { at: *p, w: 0.1, h: 0.1 }).collect();
        for round in [true, false] {
            let m = tube(&st, round);
            let vol: f64 = m
                .triangles
                .iter()
                .map(|t| {
                    let (x, y, z) = (
                        m.positions[t[0] as usize],
                        m.positions[t[1] as usize],
                        m.positions[t[2] as usize],
                    );
                    dot(x, cross(y, z)) / 6.0
                })
                .sum();
            assert!(vol > 0.0);
        }
        // ほぼ直線なら 2 点
        assert_eq!(bend_arc([0.0; 3], [1.0, 0.0, 0.0], [2.0, 0.01, 0.0], 15.0).len(), 2);
    }
}
