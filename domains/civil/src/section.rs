//! コリドー(横断の組み立てを線形に沿って掃引)・横断・土量(平均断面法・マスカーブ)・造成。

use super::align::{Built, elevation};
use super::tin::Surface;
use super::{Corridor, Profile, Tin};

type P = [f64; 2];

/// 測点ごとの横断
#[derive(Clone, Debug, PartialEq)]
pub struct Section {
    /// 起点からの距離
    pub s: f64,
    pub label: String,
    /// 計画の中心高
    pub zc: f64,
    /// 地盤の中心高
    pub zg: f64,
    /// (右への距離, 標高)。左が負。左の法尻から右の法尻まで
    pub ground: Vec<P>,
    pub design: Vec<P>,
    pub cut: f64,
    pub fill: f64,
    /// 法尻が見つからなかった側があったか
    pub open: bool,
}

pub fn interp_pub(line: &[P], o: f64) -> f64 {
    interp(line, o)
}

fn interp(line: &[P], o: f64) -> f64 {
    match line.windows(2).find(|w| o >= w[0][0] && o <= w[1][0]) {
        Some(w) if w[1][0] > w[0][0] => w[0][1] + (w[1][1] - w[0][1]) * (o - w[0][0]) / (w[1][0] - w[0][0]),
        _ => line.last().map_or(0.0, |p| p[1]),
    }
}

/// 1 つの測点の横断。地盤は TIN から、中心高は縦断から
pub fn section(a: &Built, pr: &Profile, co: &Corridor, g: &Surface, s: f64) -> Option<Section> {
    section_with(a, pr, co, g, s, &[])
}

/// `walls` = 擁壁の区間 `(起点から, 終点まで, 側 +1 右・-1 左)`。その側は法面の代わりに路肩の端から垂直に地盤まで下りる(上る)
pub fn section_with(
    a: &Built,
    pr: &Profile,
    co: &Corridor,
    g: &Surface,
    s: f64,
    walls: &[(f64, f64, f64)],
) -> Option<Section> {
    let zc = elevation(pr, a.sta0 + s)?;
    let (c, th) = a.at(s);
    let mut last = g.z(c[0], c[1]).unwrap_or(zc);
    // 右へ o m の地盤(TIN の外では直前の値を保つ)
    let mut gz = |o: f64| {
        let p = [c[0] + o * th.sin(), c[1] - o * th.cos()];
        if let Some(z) = g.z(p[0], p[1]) {
            last = z;
        }
        last
    };
    let zg = gz(0.0);
    let mut open = false;
    let mut half = |side: f64, gz: &mut dyn FnMut(f64) -> f64| -> Vec<P> {
        let e1 = (co.lane, zc - co.lane * co.crossfall);
        let e2 = (co.lane + co.shoulder, e1.1 - co.shoulder * 0.04);
        let mut pts = vec![[0.0, zc], [e1.0, e1.1], [e2.0, e2.1]];
        let g2 = gz(side * e2.0);
        if walls.iter().any(|w| w.2 == side && s >= w.0 - 1e-9 && s <= w.1 + 1e-9) {
            pts.push([e2.0, g2]);
            return pts.iter().map(|p| [side * p[0], p[1]]).collect();
        }
        let cut_side = g2 > e2.1 + 1e-6;
        let (from, slope) = if cut_side {
            if co.ditch > 0.0 {
                pts.push([e2.0 + 0.3, e2.1 - 0.4]);
                pts.push([e2.0 + 0.3 + co.ditch, e2.1 - 0.4]);
            }
            let b = *pts.last().expect("点がある");
            (b, 1.0 / co.cut_slope)
        } else {
            (pts[2], -1.0 / co.fill_slope)
        };
        let mut f = |t: f64| from[1] + slope * t - gz(side * (from[0] + t));
        let (mut t, mut prev) = (0.0, f(0.0));
        let mut found = false;
        while t < 80.0 {
            t += 0.05;
            let v = f(t);
            if (cut_side && v >= 0.0) || (!cut_side && v <= 0.0) {
                let u = if (v - prev).abs() > 1e-12 {
                    -prev / (v - prev)
                } else {
                    1.0
                };
                let tt = t - 0.05 + 0.05 * u;
                pts.push([from[0] + tt, from[1] + slope * tt]);
                found = true;
                break;
            }
            prev = v;
        }
        if !found {
            open = true;
            pts.push([from[0] + 80.0, from[1] + slope * 80.0]);
        }
        pts.iter().map(|p| [side * p[0], p[1]]).collect()
    };
    let right = half(1.0, &mut gz);
    let left = half(-1.0, &mut gz);
    let mut design: Vec<P> = left.into_iter().rev().collect();
    design.extend(right.into_iter().skip(1));
    let (o0, o1) = (design[0][0], design[design.len() - 1][0]);
    let n = ((o1 - o0) / 0.1).ceil() as usize;
    let ground: Vec<P> = (0..=n)
        .map(|i| {
            let o = o0 + (o1 - o0) * i as f64 / n as f64;
            [o, gz(o)]
        })
        .collect();
    let (mut cut, mut fill) = (0.0, 0.0);
    for w in ground.windows(2) {
        let (o, dx) = ((w[0][0] + w[1][0]) / 2.0, w[1][0] - w[0][0]);
        let d = (w[0][1] + w[1][1]) / 2.0 - interp(&design, o);
        if d > 0.0 { cut += d * dx } else { fill -= d * dx }
    }
    Some(Section {
        s,
        label: a.label(s),
        zc,
        zg,
        ground,
        design,
        cut,
        fill,
        open,
    })
}

/// 測点ごとの横断(縦断の範囲だけ)
pub fn sections(a: &Built, pr: &Profile, co: &Corridor, g: &Surface) -> Vec<Section> {
    sections_with(a, pr, co, g, &[])
}

pub fn sections_with(a: &Built, pr: &Profile, co: &Corridor, g: &Surface, walls: &[(f64, f64, f64)]) -> Vec<Section> {
    a.stations()
        .into_iter()
        .filter_map(|s| section_with(a, pr, co, g, s, walls))
        .collect()
}

/// 土量の行(平均断面法): 区間の始終の測点・距離・切土・盛土・累加(m³)
#[derive(Clone, Debug, PartialEq)]
pub struct VolRow {
    pub from: String,
    pub to: String,
    pub len: f64,
    pub cut: f64,
    pub fill: f64,
    /// 土量変化率で換算した差引の累加(マスカーブの縦軸): 切土 - 盛土 / C
    pub mass: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Volume {
    pub rows: Vec<VolRow>,
    pub cut: f64,
    pub fill: f64,
    /// 盛土の地山換算 = 盛土 / C
    pub fill_natural: f64,
    /// 差引(+ は土が余る、- は不足)
    pub balance: f64,
    pub c: f64,
}

/// 平均断面法。`c` は土量変化率 C(締固め後 / 地山。盛土 1 m³ に地山 1/C m³ が要る)
pub fn volume(secs: &[Section], c: f64) -> Volume {
    let mut rows = Vec::new();
    let (mut cut, mut fill, mut mass) = (0.0, 0.0, 0.0);
    for w in secs.windows(2) {
        let len = w[1].s - w[0].s;
        let (vc, vf) = ((w[0].cut + w[1].cut) / 2.0 * len, (w[0].fill + w[1].fill) / 2.0 * len);
        cut += vc;
        fill += vf;
        mass += vc - vf / c;
        rows.push(VolRow {
            from: w[0].label.clone(),
            to: w[1].label.clone(),
            len,
            cut: vc,
            fill: vf,
            mass,
        });
    }
    Volume {
        rows,
        cut,
        fill,
        fill_natural: fill / c,
        balance: cut - fill / c,
        c,
    }
}

/// 造成: 矩形の計画高 `level`、切土・盛土の法面勾配(1 : n の n)。計画面の TIN(格子)と土量を返す
pub struct Grading {
    pub design: Tin,
    pub cut: f64,
    pub fill: f64,
}

pub fn grading(g: &Surface, rect: [f64; 4], level: f64, cut_slope: f64, fill_slope: f64, cell: f64) -> Grading {
    let [x0, y0, x1, y1] = rect;
    let (ax, ay) = ((x0.min(x1), x0.max(x1)), (y0.min(y1), y0.max(y1)));
    let m = 80.0;
    let (bx0, bx1, by0, by1) = (ax.0 - m, ax.1 + m, ay.0 - m, ay.1 + m);
    let (nx, ny) = (
        ((bx1 - bx0) / cell).round() as usize,
        ((by1 - by0) / cell).round() as usize,
    );
    let design_z = |x: f64, y: f64, gz: f64| {
        let dx = (ax.0 - x).max(x - ax.1).max(0.0);
        let dy = (ay.0 - y).max(y - ay.1).max(0.0);
        let d = dx.hypot(dy);
        if d == 0.0 {
            level
        } else if gz >= level {
            (level + d / cut_slope).min(gz)
        } else {
            (level - d / fill_slope).max(gz)
        }
    };
    let mut points = Vec::new();
    let mut idx = vec![u32::MAX; (nx + 1) * (ny + 1)];
    for j in 0..=ny {
        for i in 0..=nx {
            let (x, y) = (bx0 + i as f64 * cell, by0 + j as f64 * cell);
            if let Some(gz) = g.z(x, y) {
                idx[j * (nx + 1) + i] = points.len() as u32;
                points.push([x, y, design_z(x, y, gz)]);
            }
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
    let design = Tin { points, triangles };
    let (cut, fill) = super::tin::tin_volume(g, &Surface::new(&design), cell / 2.0);
    Grading { design, cut, fill }
}
