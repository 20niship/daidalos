//! 断面データベース(`sections/steel.csv`)と、断面性能・許容応力度。単位は SI(m・N・Pa)。

use std::sync::OnceLock;

use daidalos_geom::Profile;

/// ヤング係数・せん断弾性係数(Pa)、鋼の密度(kg/m³)
pub const E: f64 = 205e9;
pub const G: f64 = 79e9;
pub const RHO: f64 = 7850.0;
/// 木材(スギ・集成材)の密度(kg/m³)
pub const WOOD_RHO: f64 = 450.0;
pub const GRAVITY: f64 = 9.80665;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    H,
    Box,
    Pipe,
    Angle,
    /// 木材の角材(`木-105×105`)。鋼の骨組解析には載せない
    Rect,
}

/// 断面性能。`ix` は強軸まわり(曲げの主軸)、`iy` は弱軸
#[derive(Clone, Debug, PartialEq)]
pub struct Props {
    pub name: String,
    pub shape: Shape,
    /// せい・幅(m)
    pub h: f64,
    pub b: f64,
    pub a: f64,
    pub ix: f64,
    pub iy: f64,
    pub zx: f64,
    pub zy: f64,
    pub j: f64,
    /// せん断断面積(強軸方向・弱軸方向)
    pub asx: f64,
    pub asy: f64,
    /// 単位重量(kg/m)
    pub w: f64,
}

impl Props {
    /// 弱軸まわりの断面二次半径(座屈長さを割る)
    pub fn r_min(&self) -> f64 {
        (self.ix.min(self.iy) / self.a).sqrt()
    }
}

fn parse_dims(s: &str) -> Option<Vec<f64>> {
    s.split(['×', 'x', 'X']).map(|t| t.trim().parse::<f64>().ok()).collect()
}

/// 等辺山形鋼の性能(2 つの長方形の和で、主軸まわりの I を出す)
fn angle(name: &str, d: &[f64]) -> Option<Props> {
    let (a, t) = (d.first()? / 1e3, d.get(2)? / 1e3);
    let r = [(a, t, a / 2.0, t / 2.0), (t, a - t, t / 2.0, t + (a - t) / 2.0)];
    let area: f64 = r.iter().map(|q| q.0 * q.1).sum();
    let cx = r.iter().map(|q| q.0 * q.1 * q.2).sum::<f64>() / area;
    let cy = r.iter().map(|q| q.0 * q.1 * q.3).sum::<f64>() / area;
    let (mut ix, mut iy, mut ixy) = (0.0, 0.0, 0.0);
    for (w, h, x, y) in r {
        let (dx, dy) = (x - cx, y - cy);
        ix += w * h.powi(3) / 12.0 + w * h * dy * dy;
        iy += h * w.powi(3) / 12.0 + w * h * dx * dx;
        ixy += w * h * dx * dy;
    }
    let m = (ix + iy) / 2.0;
    let rad = (((ix - iy) / 2.0).powi(2) + ixy * ixy).sqrt();
    let (imax, imin) = (m + rad, m - rad);
    let c = (a - cx).max(a - cy);
    Some(Props {
        name: name.into(),
        shape: Shape::Angle,
        h: a,
        b: a,
        a: area,
        ix: imax,
        iy: imin,
        zx: imax / c,
        zy: imin / c,
        j: (2.0 * a - t) * t.powi(3) / 3.0,
        asx: area / 2.0,
        asy: area / 2.0,
        w: area * RHO,
    })
}

/// 断面の呼び名から性能を作る。`zx`(m³)・`w`(kg/m)が分かっていれば H 形鋼はその値を使う
pub fn props(name: &str, zx: Option<f64>, w: Option<f64>) -> Option<Props> {
    let (kind, dims) = name.split_once('-')?;
    if kind == "L" {
        return angle(name, &parse_dims(dims)?);
    }
    let (shape, h, b, a, ix, iy, j, asx, asy) = match Profile::parse(name)? {
        Profile::H { h, b, tw, tf } => {
            let a = w.map_or(2.0 * b * tf + (h - 2.0 * tf) * tw, |w| w / RHO);
            let ix = zx.map_or((b * h.powi(3) - (b - tw) * (h - 2.0 * tf).powi(3)) / 12.0, |z| {
                z * h / 2.0
            });
            let iy = (2.0 * tf * b.powi(3) + (h - 2.0 * tf) * tw.powi(3)) / 12.0;
            let j = (2.0 * b * tf.powi(3) + (h - 2.0 * tf) * tw.powi(3)) / 3.0;
            (Shape::H, h, b, a, ix, iy, j, h * tw, 2.0 * b * tf)
        }
        Profile::Box { h, b, t } => {
            let (hi, bi) = (h - 2.0 * t, b - 2.0 * t);
            let a = b * h - bi * hi;
            let ix = (b * h.powi(3) - bi * hi.powi(3)) / 12.0;
            let iy = (h * b.powi(3) - hi * bi.powi(3)) / 12.0;
            let (am, per) = ((b - t) * (h - t), 2.0 * ((b - t) + (h - t)));
            (
                Shape::Box,
                h,
                b,
                a,
                ix,
                iy,
                4.0 * am * am * t / per,
                a * h / (h + b),
                a * b / (h + b),
            )
        }
        Profile::Pipe { d, t } => {
            let di = d - 2.0 * t;
            let a = std::f64::consts::FRAC_PI_4 * (d * d - di * di);
            let i = std::f64::consts::PI / 64.0 * (d.powi(4) - di.powi(4));
            (Shape::Pipe, d, d, a, i, i, 2.0 * i, a / 2.0, a / 2.0)
        }
        Profile::Rect { w, h } => (
            Shape::Rect,
            h,
            w,
            w * h,
            w * h.powi(3) / 12.0,
            h * w.powi(3) / 12.0,
            w.min(h).powi(3) * w.max(h) / 3.0 * 0.4,
            w * h * 5.0 / 6.0,
            w * h * 5.0 / 6.0,
        ),
        _ => return None,
    };
    Some(Props {
        name: name.into(),
        shape,
        h,
        b,
        a,
        ix,
        iy,
        zx: zx.unwrap_or(ix / (h / 2.0)),
        zy: iy / (b / 2.0),
        j,
        asx,
        asy,
        w: w.unwrap_or(a * if shape == Shape::Rect { WOOD_RHO } else { RHO }),
    })
}

/// 組み込みの断面データベース(`sections/steel.csv`)
pub fn db() -> &'static [Props] {
    static DB: OnceLock<Vec<Props>> = OnceLock::new();
    DB.get_or_init(|| {
        include_str!("../../../sections/steel.csv")
            .lines()
            .filter(|l| !l.starts_with('#') && !l.starts_with("name,") && !l.trim().is_empty())
            .map(|l| {
                let f: Vec<&str> = l.split(',').collect();
                let num = |i: usize| f.get(i).and_then(|s| s.trim().parse::<f64>().ok());
                props(f[0].trim(), num(1).map(|z| z * 1e-6), num(2)).unwrap_or_else(|| panic!("断面 {l} を読めません"))
            })
            .collect()
    })
}

/// 断面を名前で引く。DB にない名前でも、寸法として読めれば性能を計算する
pub fn lookup(name: &str) -> Option<Props> {
    db().iter()
        .find(|p| p.name == name)
        .cloned()
        .or_else(|| props(name, None, None))
}

/// 梁の断面の候補(H 形鋼の細幅・中幅。広幅は含めない)
pub fn beam_candidates() -> Vec<&'static Props> {
    db().iter()
        .filter(|p| p.shape == Shape::H && p.h >= 1.5 * p.b)
        .collect()
}

/// 基準強度 F(Pa)。材料名から。省略は断面の種類で決める
pub fn f_of(material: Option<&str>, shape: Shape) -> f64 {
    match material {
        Some("SN490B") | Some("SM490") => 325e6,
        Some("BCR295") | Some("BCP235") if shape == Shape::Box => 295e6,
        Some("SS400") | Some("SN400B") | Some("STK400") | Some("STKR400") => 235e6,
        _ => match shape {
            Shape::Box => 295e6,
            _ => 235e6,
        },
    }
}

pub const MATERIALS: [&str; 6] = ["SS400", "SN400B", "SN490B", "BCR295", "STK400", "STKR400"];

/// 許容応力度(Pa)。長期。短期は 1.5 倍
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Allow {
    pub ft: f64,
    pub fb: f64,
    pub fs: f64,
}

pub fn allow(f: f64) -> Allow {
    Allow {
        ft: f / 1.5,
        fb: f / 1.5,
        fs: f / (1.5 * 3f64.sqrt()),
    }
}

/// 長期許容圧縮応力度。細長比 λ(鋼構造設計規準)
pub fn fc_long(f: f64, lambda: f64) -> f64 {
    let big = std::f64::consts::PI * (E / (0.6 * f)).sqrt();
    let r = lambda / big;
    if r <= 1.0 {
        f * (1.0 - 0.4 * r * r) / (1.5 + 2.0 / 3.0 * r * r)
    } else {
        0.277 * f / (r * r)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jis_h500x200() {
        let p = lookup("H-500×200").unwrap();
        assert_eq!(p.shape, Shape::H);
        assert!((p.zx - 1910e-6).abs() < 1e-12);
        assert!((p.ix - 47750e-8).abs() / 47750e-8 < 1e-9);
        assert!((p.w - 89.6).abs() < 1e-9);
        // JIS の A = 114.2 cm² と 0.5% 以内
        assert!((p.a - 114.2e-4).abs() / 114.2e-4 < 0.005);
    }

    #[test]
    fn box_and_pipe_and_angle() {
        let b = lookup("□-400×400×19").unwrap();
        assert!((b.a - (0.4 * 0.4 - 0.362 * 0.362)).abs() < 1e-12);
        assert!((b.ix - (0.4f64.powi(4) - 0.362f64.powi(4)) / 12.0).abs() < 1e-12);
        let p = lookup("○-165.2×5.0").unwrap();
        assert!((p.a - 25.16e-4).abs() / 25.16e-4 < 0.01, "{}", p.a);
        let l = lookup("L-90×90×7").unwrap();
        // 強軸 > 弱軸、A は JIS の 12.22 cm² 付近(丸みを無視した分だけ小さい)
        assert!(l.ix > l.iy && (l.a - 12.22e-4).abs() / 12.22e-4 < 0.05, "{}", l.a);
    }

    #[test]
    fn db_loads_all() {
        assert!(db().len() >= 30);
        assert!(beam_candidates().len() >= 8);
    }

    #[test]
    fn buckling_allowable() {
        let f = 235e6;
        // λ = 0 → F/1.5
        assert!((fc_long(f, 0.0) - f / 1.5).abs() < 1.0);
        // λ = Λ(≒ 120)で連続
        let big = std::f64::consts::PI * (E / (0.6 * f)).sqrt();
        assert!((fc_long(f, big * 0.9999) - fc_long(f, big * 1.0001)).abs() / f < 1e-3);
        assert!(fc_long(f, 200.0) < fc_long(f, 100.0));
    }
}
