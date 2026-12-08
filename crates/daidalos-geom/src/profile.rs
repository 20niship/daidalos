//! 断面(プロファイル)。寸法は m、図心を原点に置く。

use std::f64::consts::TAU;
use std::hash::{Hash, Hasher};

use serde::{Deserialize, Serialize};

use crate::q;

/// 円の分割数
pub const CIRCLE_SEGMENTS: usize = 16;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Profile {
    /// H 形鋼: せい・幅・ウェブ厚・フランジ厚
    H { h: f64, b: f64, tw: f64, tf: f64 },
    /// 角形鋼管: せい・幅・板厚
    Box { h: f64, b: f64, t: f64 },
    /// 円形鋼管: 外径・板厚
    Pipe { d: f64, t: f64 },
    /// 矩形(中実): 幅(局所 x)・高さ(局所 y)
    Rect { w: f64, h: f64 },
    /// 円(中実)
    Circle { d: f64 },
    /// 多角形(スラブなど)。局所座標のまま使う
    Polygon(Vec<[f64; 2]>),
}

/// JIS の H 形鋼(呼び寸法だけのとき): せい×幅 → ウェブ厚×フランジ厚(mm)
const H_THICKNESS: [((u32, u32), (f64, f64)); 7] = [
    ((200, 100), (5.5, 8.0)),
    ((250, 125), (6.0, 9.0)),
    ((300, 150), (6.5, 9.0)),
    ((350, 175), (7.0, 11.0)),
    ((400, 200), (8.0, 13.0)),
    ((450, 200), (9.0, 14.0)),
    ((500, 200), (10.0, 16.0)),
];

impl Profile {
    /// 断面の呼び名(mm)を読む。例: `H-500×200`、`H-500×200×10×16`、`□-400×400×19`、`○-216.3×8.2`
    pub fn parse(name: &str) -> Option<Profile> {
        let (kind, dims) = name.split_once('-')?;
        let v: Vec<f64> = dims
            .split(['×', 'x', 'X'])
            .map(|s| s.trim().parse::<f64>().ok())
            .collect::<Option<_>>()?;
        let m = |i: usize| v.get(i).map(|x| x / 1e3);
        match (kind.trim(), v.len()) {
            ("H", 4) => Some(Profile::H {
                h: m(0)?,
                b: m(1)?,
                tw: m(2)?,
                tf: m(3)?,
            }),
            ("H", 2) => {
                let (tw, tf) = H_THICKNESS.iter().find(|r| r.0 == (v[0] as u32, v[1] as u32))?.1;
                Some(Profile::H {
                    h: m(0)?,
                    b: m(1)?,
                    tw: tw / 1e3,
                    tf: tf / 1e3,
                })
            }
            ("□", 3) => Some(Profile::Box {
                h: m(0)?,
                b: m(1)?,
                t: m(2)?,
            }),
            ("○" | "P", 2) => Some(Profile::Pipe { d: m(0)?, t: m(1)? }),
            // 木材の角材: 幅(局所 x)×せい(局所 y)
            ("木" | "R", 2) => Some(Profile::Rect { w: m(0)?, h: m(1)? }),
            _ => None,
        }
    }

    /// 境界のループ。最初が外周(反時計回り)、残りが穴(時計回り)
    pub fn loops(&self) -> Vec<Vec<[f64; 2]>> {
        let rect = |w: f64, h: f64| {
            vec![
                [-w / 2.0, -h / 2.0],
                [w / 2.0, -h / 2.0],
                [w / 2.0, h / 2.0],
                [-w / 2.0, h / 2.0],
            ]
        };
        // 大径(塔・タンク)は多角形が目立つので、径に応じて分割を増やす
        let circle = |r: f64| -> Vec<[f64; 2]> {
            let n = match r {
                r if r <= 0.15 => CIRCLE_SEGMENTS,
                r if r <= 0.5 => CIRCLE_SEGMENTS * 3 / 2,
                _ => CIRCLE_SEGMENTS * 2,
            };
            (0..n)
                .map(|i| {
                    let a = TAU * i as f64 / n as f64;
                    [r * a.cos(), r * a.sin()]
                })
                .collect()
        };
        let rev = |mut l: Vec<[f64; 2]>| {
            l.reverse();
            l
        };
        match *self {
            Profile::H { h, b, tw, tf } => {
                let (x, y, w) = (b / 2.0, h / 2.0, tw / 2.0);
                let yi = y - tf;
                vec![vec![
                    [-x, -y],
                    [x, -y],
                    [x, -yi],
                    [w, -yi],
                    [w, yi],
                    [x, yi],
                    [x, y],
                    [-x, y],
                    [-x, yi],
                    [-w, yi],
                    [-w, -yi],
                    [-x, -yi],
                ]]
            }
            Profile::Box { h, b, t } => vec![rect(b, h), rev(rect(b - 2.0 * t, h - 2.0 * t))],
            Profile::Pipe { d, t } => vec![circle(d / 2.0), rev(circle(d / 2.0 - t))],
            Profile::Rect { w, h } => vec![rect(w, h)],
            Profile::Circle { d } => vec![circle(d / 2.0)],
            Profile::Polygon(ref p) => {
                let area: f64 = (0..p.len())
                    .map(|i| {
                        let (a, b) = (p[i], p[(i + 1) % p.len()]);
                        a[0] * b[1] - b[0] * a[1]
                    })
                    .sum();
                vec![if area < 0.0 { rev(p.clone()) } else { p.clone() }]
            }
        }
    }
}

/// メッシュ共有の鍵に使う。寸法は µm に丸めて比べる
impl Hash for Profile {
    fn hash<H: Hasher>(&self, s: &mut H) {
        std::mem::discriminant(self).hash(s);
        match self {
            Profile::H { h, b, tw, tf } => [h, b, tw, tf].map(|v| q(*v)).hash(s),
            Profile::Box { h, b, t } => [h, b, t].map(|v| q(*v)).hash(s),
            Profile::Pipe { d, t } => [d, t].map(|v| q(*v)).hash(s),
            Profile::Rect { w, h } => [w, h].map(|v| q(*v)).hash(s),
            Profile::Circle { d } => q(*d).hash(s),
            Profile::Polygon(p) => {
                for v in p {
                    v.map(q).hash(s);
                }
            }
        }
    }
}
