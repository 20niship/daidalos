//! サーフェス間の土量: 既存地盤と計画面の高さの差を格子で積分する(切土・盛土・差引)。切盛の色分けマップの元データも兼ねる。

use crate::surface::inside;
use crate::tin::Surface;

/// 格子ごとの高さの差(既存 - 計画。正 = 切土、負 = 盛土、`NaN` = 範囲外)
#[derive(Clone, Debug, Default)]
pub struct DiffMap {
    pub lo: [f64; 2],
    pub cell: f64,
    pub nx: usize,
    pub ny: usize,
    pub dz: Vec<f64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Totals {
    pub cut: f64,
    pub fill: f64,
    /// 切土・盛土になる面積 m²
    pub cut_area: f64,
    pub fill_area: f64,
}

/// 差を格子の中心で測る。`region` があればその多角形の中だけ
pub fn diff(existing: &Surface, design: &Surface, cell: f64, region: Option<&[[f64; 2]]>) -> DiffMap {
    let ((a0, a1), (b0, b1)) = (existing.bounds(), design.bounds());
    let (lo, hi) = (
        [a0[0].max(b0[0]), a0[1].max(b0[1])],
        [a1[0].min(b1[0]), a1[1].min(b1[1])],
    );
    let cell = cell.max(0.05);
    let (nx, ny) = (
        (((hi[0] - lo[0]) / cell).floor().max(0.0)) as usize,
        (((hi[1] - lo[1]) / cell).floor().max(0.0)) as usize,
    );
    let mut dz = vec![f64::NAN; nx * ny];
    for j in 0..ny {
        for i in 0..nx {
            let (x, y) = (lo[0] + (i as f64 + 0.5) * cell, lo[1] + (j as f64 + 0.5) * cell);
            if region.is_some_and(|r| !inside(r, [x, y])) {
                continue;
            }
            if let (Some(a), Some(b)) = (existing.z(x, y), design.z(x, y)) {
                dz[j * nx + i] = a - b;
            }
        }
    }
    DiffMap { lo, cell, nx, ny, dz }
}

impl DiffMap {
    pub fn totals(&self) -> Totals {
        let a = self.cell * self.cell;
        self.dz
            .iter()
            .filter(|d| !d.is_nan())
            .fold(Totals::default(), |mut t, &d| {
                if d > 1e-9 {
                    (t.cut, t.cut_area) = (t.cut + d * a, t.cut_area + a);
                } else if d < -1e-9 {
                    (t.fill, t.fill_area) = (t.fill - d * a, t.fill_area + a);
                }
                t
            })
    }

    /// 切盛の最大(切土 +, 盛土 -)
    pub fn extent(&self) -> (f64, f64) {
        self.dz
            .iter()
            .filter(|d| !d.is_nan())
            .fold((0.0, 0.0), |(a, b), &d| (a.min(d), b.max(d)))
    }
}
