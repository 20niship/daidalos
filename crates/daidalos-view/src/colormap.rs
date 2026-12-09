//! 結果のカラーマップ・凡例・正規化。構造(検定比・応力)・日影・CFD・日射が共用する。
//! 設定(`ColorScale`)はビューごとに `ViewExt.result` へ保存する。値 → 色は `color`、凡例の図形は `legend`。

use serde::{Deserialize, Serialize};

use crate::{Anchor, Drawing};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Palette {
    #[default]
    Turbo,
    Viridis,
    Jet,
    Gray,
    /// 緑 → 黄 → 橙 → 赤(検定比向け)
    Ratio,
    /// 青 → 白 → 赤(変位・応力の正負)
    Diverging,
}

impl Palette {
    pub const ALL: [Palette; 6] = [
        Palette::Turbo,
        Palette::Viridis,
        Palette::Jet,
        Palette::Gray,
        Palette::Ratio,
        Palette::Diverging,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Palette::Turbo => "Turbo",
            Palette::Viridis => "Viridis",
            Palette::Jet => "Jet",
            Palette::Gray => "グレー",
            Palette::Ratio => "検定比(緑-赤)",
            Palette::Diverging => "正負(青-赤)",
        }
    }

    fn stops(self) -> &'static [[f32; 3]] {
        match self {
            Palette::Turbo => &[
                [0.19, 0.07, 0.23],
                [0.28, 0.41, 0.90],
                [0.15, 0.74, 0.88],
                [0.27, 0.96, 0.56],
                [0.73, 0.96, 0.22],
                [0.98, 0.72, 0.15],
                [0.93, 0.33, 0.07],
                [0.48, 0.02, 0.01],
            ],
            Palette::Viridis => &[
                [0.27, 0.00, 0.33],
                [0.23, 0.32, 0.55],
                [0.13, 0.57, 0.55],
                [0.37, 0.79, 0.38],
                [0.99, 0.91, 0.14],
            ],
            Palette::Jet => &[
                [0.0, 0.0, 0.5],
                [0.0, 0.0, 1.0],
                [0.0, 1.0, 1.0],
                [1.0, 1.0, 0.0],
                [1.0, 0.0, 0.0],
                [0.5, 0.0, 0.0],
            ],
            Palette::Gray => &[[0.05; 3], [0.95; 3]],
            Palette::Ratio => &[
                [0.20, 0.68, 0.36],
                [0.92, 0.80, 0.16],
                [0.95, 0.52, 0.12],
                [0.86, 0.16, 0.14],
            ],
            Palette::Diverging => &[[0.17, 0.35, 0.72], [0.96, 0.96, 0.96], [0.80, 0.18, 0.15]],
        }
    }

    /// t(0〜1)の色
    pub fn at(self, t: f64) -> [f32; 4] {
        let s = self.stops();
        let x = (t.clamp(0.0, 1.0) as f32) * (s.len() - 1) as f32;
        let i = (x.floor() as usize).min(s.len() - 2);
        let f = x - i as f32;
        let c = |k: usize| s[i][k] + (s[i + 1][k] - s[i][k]) * f;
        [c(0), c(1), c(2), 1.0]
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ColorScale {
    pub palette: Palette,
    pub min: f64,
    pub max: f64,
    /// 0 は連続、1 以上は段数(等間隔の階調)
    pub steps: u32,
    pub reverse: bool,
    pub title: String,
    pub unit: String,
}

impl Default for ColorScale {
    fn default() -> Self {
        ColorScale::new(Palette::Turbo, 0.0, 1.0, "", "")
    }
}

impl ColorScale {
    pub fn new(palette: Palette, min: f64, max: f64, title: &str, unit: &str) -> ColorScale {
        ColorScale {
            palette,
            min,
            max,
            steps: 0,
            reverse: false,
            title: title.into(),
            unit: unit.into(),
        }
    }

    /// 検定比(0〜1.2。1 以上は赤)
    pub fn ratio() -> ColorScale {
        ColorScale::new(Palette::Ratio, 0.0, 1.0, "検定比", "")
    }

    /// 自動範囲(値の最小・最大)。値がなければ既定のまま。最小 = 最大なら少し広げる
    pub fn fit(&mut self, values: impl IntoIterator<Item = f64>) {
        let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
        for v in values.into_iter().filter(|v| v.is_finite()) {
            lo = lo.min(v);
            hi = hi.max(v);
        }
        if lo <= hi {
            (self.min, self.max) = if hi - lo < 1e-12 {
                (lo - 0.5, hi + 0.5)
            } else {
                (lo, hi)
            };
        }
    }

    /// 正規化(範囲外は 0〜1 に丸める)。`steps` があれば階調に量子化
    pub fn norm(&self, v: f64) -> f64 {
        let t = if self.max > self.min {
            ((v - self.min) / (self.max - self.min)).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let t = if self.steps > 0 {
            // 段の中央の色にする
            ((t * self.steps as f64).floor().min(self.steps as f64 - 1.0) + 0.5) / self.steps as f64
        } else {
            t
        };
        if self.reverse { 1.0 - t } else { t }
    }

    pub fn color(&self, v: f64) -> [f32; 4] {
        self.palette.at(self.norm(v))
    }

    /// 凡例の目盛り(最小〜最大を `n` 等分した値)
    pub fn ticks(&self, n: usize) -> Vec<f64> {
        (0..=n)
            .map(|i| self.min + (self.max - self.min) * i as f64 / n as f64)
            .collect()
    }

    /// 凡例を `at`(左下)から縦に `size`(幅, 高さ)で描く。上が最大。タイトル・単位・目盛りの数値つき
    pub fn legend(&self, d: &mut Drawing, at: [f64; 2], size: [f64; 2], text_h: f64) {
        let ink = [0.1, 0.1, 0.1, 1.0];
        let n = if self.steps > 0 { self.steps as usize } else { 48 };
        let h = size[1] / n as f64;
        for i in 0..n {
            let v = self.min + (self.max - self.min) * (i as f64 + 0.5) / n as f64;
            let y = at[1] + i as f64 * h;
            d.fill(
                None,
                self.color(v),
                vec![vec![
                    [at[0], y],
                    [at[0] + size[0], y],
                    [at[0] + size[0], y + h + h * 0.02],
                    [at[0], y + h + h * 0.02],
                ]],
            );
        }
        let k = if self.steps > 0 { self.steps as usize } else { 4 };
        for (i, v) in self.ticks(k).into_iter().enumerate() {
            let y = at[1] + size[1] * i as f64 / k as f64;
            d.line(
                None,
                ink,
                [at[0] + size[0], y],
                [at[0] + size[0] + text_h * 0.6, y],
                text_h * 0.1,
            );
            d.text(ink, [at[0] + size[0] + text_h * 0.8, y], text_h, &fmt(v), Anchor::Left);
        }
        let t = if self.unit.is_empty() {
            self.title.clone()
        } else {
            format!("{} [{}]", self.title, self.unit)
        };
        d.text(ink, [at[0], at[1] + size[1] + text_h * 1.2], text_h, &t, Anchor::Left);
    }
}

fn fmt(v: f64) -> String {
    if v != 0.0 && (v.abs() >= 1e5 || v.abs() < 1e-2) {
        format!("{v:.2e}")
    } else {
        format!("{v:.2}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 正規化と階調と反転() {
        let mut s = ColorScale::new(Palette::Gray, 0.0, 10.0, "T", "kN");
        assert_eq!(s.norm(-5.0), 0.0);
        assert_eq!(s.norm(20.0), 1.0);
        assert!((s.norm(5.0) - 0.5).abs() < 1e-12);
        s.steps = 2;
        assert_eq!(s.color(1.0), s.color(4.0));
        assert_ne!(s.color(1.0), s.color(9.0));
        s.reverse = true;
        assert!((s.norm(1.0) - 0.75).abs() < 1e-12);
        let mut a = ColorScale::default();
        a.fit([3.0, 7.0, f64::NAN]);
        assert_eq!((a.min, a.max), (3.0, 7.0));
        a.fit([2.0]);
        assert!(a.max > a.min);
    }

    #[test]
    fn 凡例は階調ごとの帯と目盛りの文字を出す() {
        let mut s = ColorScale::ratio();
        s.steps = 4;
        let mut d = Drawing::default();
        s.legend(&mut d, [0.0, 0.0], [5.0, 40.0], 3.0);
        let fills = d
            .items
            .iter()
            .filter(|i| matches!(i.shape, crate::Shape::Fill { .. }))
            .count();
        assert_eq!(fills, 4);
        assert!(d.items.len() > 4 + 5);
    }
}
