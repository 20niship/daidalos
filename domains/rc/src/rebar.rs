//! 配筋の生成(部材の寸法 → 鉄筋 1 本ずつの折れ線)と、折れ線の太さをつけたメッシュ。長さは m。

use daidalos_geom::Mesh;

pub type P = [f64; 3];
pub type Bars = Vec<Vec<P>>;

pub const COVER: f64 = 0.04;
/// 鉄筋の呼び径(m)→ 単位質量(kg/m)
pub fn unit_mass(dia: f64) -> f64 {
    match (dia * 1000.0).round() as i64 {
        ..=10 => 0.56,
        11..=13 => 0.995,
        14..=16 => 1.56,
        17..=19 => 2.25,
        20..=22 => 3.04,
        _ => 3.98,
    }
}

pub fn length(b: &[P]) -> f64 {
    b.windows(2)
        .map(|w| (0..3).map(|k| (w[1][k] - w[0][k]).powi(2)).sum::<f64>().sqrt())
        .sum()
}

/// 鉄筋の質量(kg)
pub fn mass(bars: &Bars, dia: f64) -> f64 {
    bars.iter().map(|b| length(b)).sum::<f64>() * unit_mass(dia)
}

/// 等間隔の位置(両端を含み、間隔が `pitch` 以下)
fn spread(a: f64, b: f64, pitch: f64) -> Vec<f64> {
    let n = (((b - a) / pitch).ceil() as usize).max(1);
    (0..=n).map(|i| a + (b - a) * i as f64 / n as f64).collect()
}

/// 帯筋・あばら筋の閉じた折れ線(135° フックの余長 6d)。`o` 原点、`u`・`v` は断面内の直交軸、`a`・`b` は半幅・半せい
fn loop_bar(o: P, u: P, v: P, a: f64, b: f64, d: f64) -> Vec<P> {
    let at = |s: f64, t: f64| [0, 1, 2].map(|k| o[k] + u[k] * s + v[k] * t);
    let tail = 6.0 * d * std::f64::consts::FRAC_1_SQRT_2;
    vec![
        at(-a + tail, b - tail),
        at(-a, b),
        at(a, b),
        at(a, -b),
        at(-a, -b),
        at(-a, b),
    ]
}

/// 柱: 主筋は外周に 200 mm 以内の間隔。下端は基礎へ 40d 定着(90° 曲げ 12d)、上端は上階へ 40d の継手。帯筋は端部 100・中央 150
pub fn column(c: [f64; 2], w: f64, h: f64, z0: f64, z1: f64, d_main: f64, d_hoop: f64) -> (Bars, Bars) {
    let inset = COVER + d_hoop + d_main / 2.0;
    let (a, b) = (w / 2.0 - inset, h / 2.0 - inset);
    let mut pts: Vec<[f64; 2]> = Vec::new();
    for x in spread(-a, a, 0.2) {
        pts.push([x, -b]);
        pts.push([x, b]);
    }
    for y in spread(-b, b, 0.2).into_iter().skip(1).rev().skip(1) {
        pts.push([-a, y]);
        pts.push([a, y]);
    }
    let (anch, lap) = (40.0 * d_main, 40.0 * d_main);
    let main = pts
        .iter()
        .map(|p| {
            let (x, y) = (c[0] + p[0], c[1] + p[1]);
            // 曲げは柱の中心側へ
            let (sx, sy) = (-p[0].signum(), -p[1].signum());
            let hook = 12.0 * d_main;
            let foot = if p[0].abs() > p[1].abs() {
                [x + sx * hook, y, z0 - anch]
            } else {
                [x, y + sy * hook, z0 - anch]
            };
            vec![foot, [x, y, z0 - anch], [x, y, z1 + lap]]
        })
        .collect();
    let end = (w.max(h)).max((z1 - z0) / 6.0);
    let mut zs: Vec<f64> = Vec::new();
    let mut z = z0 + 0.05;
    while z < z1 - 0.04 {
        zs.push(z);
        z += if z < z0 + end || z > z1 - end { 0.1 } else { 0.15 };
    }
    let (ha, hb) = (w / 2.0 - COVER - d_hoop / 2.0, h / 2.0 - COVER - d_hoop / 2.0);
    let hoops = zs
        .into_iter()
        .map(|z| loop_bar([c[0], c[1], z], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], ha, hb, d_hoop))
        .collect();
    (main, hoops)
}

/// 梁(水平): 上端筋・下端筋は 200 mm 以内の間隔で各 2 本以上。両端は柱へ 90° 曲げ定着。あばら筋は両端 2h を 100、中央 200
pub fn beam(s: P, e: P, w: f64, h: f64, d_main: f64, d_stir: f64) -> (Bars, Bars) {
    let l = ((e[0] - s[0]).powi(2) + (e[1] - s[1]).powi(2)).sqrt().max(1e-9);
    let u = [(e[0] - s[0]) / l, (e[1] - s[1]) / l, 0.0];
    let n = [-u[1], u[0], 0.0];
    let at = |t: f64, side: f64, z: f64| [s[0] + u[0] * t + n[0] * side, s[1] + u[1] * t + n[1] * side, z];
    let inset = COVER + d_stir + d_main / 2.0;
    let (a, b) = (w / 2.0 - inset, h / 2.0 - inset);
    let hook = 12.0 * d_main;
    let mut main = Vec::new();
    for (zc, dir) in [(b, -1.0), (-b, 1.0)] {
        let sides: Vec<f64> = spread(-a, a, 0.2);
        for sd in sides {
            let z = s[2] + zc;
            let (p0, p1) = (at(0.0 + inset, sd, z), at(l - inset, sd, z));
            let hk = |p: P| [p[0], p[1], p[2] + dir * hook];
            main.push(vec![hk(p0), p0, p1, hk(p1)]);
        }
    }
    let end = 2.0 * h;
    let mut ts = Vec::new();
    let mut t = 0.05_f64;
    while t < l - 0.05 {
        ts.push(t);
        t += if t < end || t > l - end { 0.1 } else { 0.2 };
    }
    let (ha, hb) = (w / 2.0 - COVER - d_stir / 2.0, h / 2.0 - COVER - d_stir / 2.0);
    let stirrups = ts
        .into_iter()
        .map(|t| {
            loop_bar(
                [s[0] + u[0] * t, s[1] + u[1] * t, s[2]],
                n,
                [0.0, 0.0, 1.0],
                ha,
                hb,
                d_stir,
            )
        })
        .collect();
    (main, stirrups)
}

/// 外周の多角形と水平線の交点(`axis`: 0 なら y = 一定の線、1 なら x = 一定の線)から、線分の列を作る
fn clip(outline: &[[f64; 2]], axis: usize, at: f64, inset: f64) -> Vec<(f64, f64)> {
    let o = 1 - axis;
    let mut xs: Vec<f64> = Vec::new();
    for i in 0..outline.len() {
        let (p, q) = (outline[i], outline[(i + 1) % outline.len()]);
        if (p[axis] <= at) != (q[axis] <= at) {
            let t = (at - p[axis]) / (q[axis] - p[axis]);
            xs.push(p[o] + t * (q[o] - p[o]));
        }
    }
    xs.sort_by(f64::total_cmp);
    xs.chunks(2)
        .filter(|c| c.len() == 2 && c[1] - c[0] > 2.0 * inset)
        .map(|c| (c[0] + inset, c[1] - inset))
        .collect()
}

/// スラブ(上端 `top`、厚さ `t`): 上端筋・下端筋の 2 層、縦横とも `pitch` 間隔
pub fn slab(outline: &[[f64; 2]], top: f64, t: f64, d: f64, pitch: f64) -> Bars {
    let (mut lo, mut hi) = ([f64::MAX; 2], [f64::MIN; 2]);
    for p in outline {
        for k in 0..2 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    let mut out = Vec::new();
    let layers = [
        (top - COVER - d / 2.0, top - COVER - 1.5 * d),
        (top - t + COVER + d / 2.0, top - t + COVER + 1.5 * d),
    ];
    for (zx, zy) in layers {
        for (axis, z) in [(1usize, zx), (0usize, zy)] {
            // axis == 1: x 方向の鉄筋(y = 一定)
            let (a, b) = (lo[axis] + COVER, hi[axis] - COVER);
            let mut v = a + pitch / 2.0;
            while v < b {
                for (s, e) in clip(outline, axis, v, COVER) {
                    out.push(if axis == 1 {
                        vec![[s, v, z], [e, v, z]]
                    } else {
                        vec![[v, s, z], [v, e, z]]
                    });
                }
                v += pitch;
            }
        }
    }
    out
}

/// 壁(平面の基準線 `s`→`e`、下端 `z0`・上端 `z1`、厚さ `t`): 縦筋・横筋の 2 層。縦筋は上階へ 40d の継手
pub fn wall(s: [f64; 2], e: [f64; 2], z0: f64, z1: f64, t: f64, d: f64, pitch: f64) -> Bars {
    let l = ((e[0] - s[0]).powi(2) + (e[1] - s[1]).powi(2)).sqrt().max(1e-9);
    let u = [(e[0] - s[0]) / l, (e[1] - s[1]) / l];
    let n = [-u[1], u[0]];
    let mut out = Vec::new();
    for side in [t / 2.0 - COVER - d / 2.0, -(t / 2.0 - COVER - d / 2.0)] {
        let pt = |a: f64, off: f64, z: f64| [s[0] + u[0] * a + n[0] * off, s[1] + u[1] * a + n[1] * off, z];
        let (off_v, off_h) = (side, side - side.signum() * d);
        let mut a = COVER + pitch / 2.0;
        while a < l - COVER {
            out.push(vec![pt(a, off_v, z0 + COVER), pt(a, off_v, z1 + 40.0 * d)]);
            a += pitch;
        }
        let mut z = z0 + COVER + pitch / 2.0;
        while z < z1 - COVER {
            out.push(vec![pt(COVER, off_h, z), pt(l - COVER, off_h, z)]);
            z += pitch;
        }
    }
    out
}

/// 折れ線に太さをつけたメッシュ(断面は正六角形、折れ点は各区間を別の柱として継ぐ)
pub fn sweep(bars: &Bars, dia: f64) -> Mesh {
    let r = dia / 2.0;
    let mut m = Mesh::default();
    for b in bars {
        for w in b.windows(2) {
            let (p, q) = (w[0], w[1]);
            let d = [q[0] - p[0], q[1] - p[1], q[2] - p[2]];
            let l = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
            if l < 1e-9 {
                continue;
            }
            let z = d.map(|v| v / l);
            let a = if z[2].abs() < 0.9 {
                [0.0, 0.0, 1.0]
            } else {
                [1.0, 0.0, 0.0]
            };
            let x = {
                let c = [
                    z[1] * a[2] - z[2] * a[1],
                    z[2] * a[0] - z[0] * a[2],
                    z[0] * a[1] - z[1] * a[0],
                ];
                let n = (c[0] * c[0] + c[1] * c[1] + c[2] * c[2]).sqrt();
                c.map(|v| v / n)
            };
            let y = [
                z[1] * x[2] - z[2] * x[1],
                z[2] * x[0] - z[0] * x[2],
                z[0] * x[1] - z[1] * x[0],
            ];
            let base = m.positions.len() as u32;
            for end in [p, q] {
                for i in 0..6 {
                    let t = std::f64::consts::TAU * i as f64 / 6.0;
                    m.positions
                        .push([0, 1, 2].map(|k| end[k] + r * (t.cos() * x[k] + t.sin() * y[k])));
                }
            }
            for i in 0..6u32 {
                let j = (i + 1) % 6;
                m.triangles.push([base + i, base + j, base + 6 + j]);
                m.triangles.push([base + i, base + 6 + j, base + 6 + i]);
            }
            for i in 1..5u32 {
                m.triangles.push([base, base + i + 1, base + i]);
                m.triangles.push([base + 6, base + 6 + i, base + 6 + i + 1]);
            }
        }
    }
    m
}
