//! 照度計算: 光束法で平均照度から灯数を決め、逐点法で作業面の照度分布を出す。

use daidalos_core::bevy_ecs;
use daidalos_core::bevy_ecs::component::Component;
use serde::{Deserialize, Serialize};

/// 照度計算の結果。灯具は格子に並べる
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LightResult {
    /// 室の範囲 x0, y0, x1, y1(m)
    pub rect: [f64; 4],
    /// 灯具の取付高さ・作業面の高さ(m)
    pub height: f64,
    pub work: f64,
    pub target: f64,
    /// 灯具 1 台の全光束(lm)・消費電力(W)・保守率
    pub flux: f64,
    pub watt: f64,
    pub m: f64,
    pub k: f64,
    pub u: f64,
    pub count: usize,
    pub nx: usize,
    pub ny: usize,
    /// 光束法の平均照度(lx)
    pub avg_lumen: f64,
    /// 逐点法(直射のみ)の平均・最小・最大(lx)
    pub avg: f64,
    pub min: f64,
    pub max: f64,
    pub points: Vec<[f64; 2]>,
}

/// 照明率(室指数 → 照明率)。高天井用 LED の概算
const U_TABLE: [(f64, f64); 10] = [
    (0.6, 0.40),
    (0.8, 0.46),
    (1.0, 0.50),
    (1.25, 0.55),
    (1.5, 0.59),
    (2.0, 0.63),
    (2.5, 0.66),
    (3.0, 0.69),
    (4.0, 0.72),
    (5.0, 0.74),
];

pub fn utilization(k: f64) -> f64 {
    if k <= U_TABLE[0].0 {
        return U_TABLE[0].1;
    }
    for w in U_TABLE.windows(2) {
        if k <= w[1].0 {
            return w[0].1 + (w[1].1 - w[0].1) * (k - w[0].0) / (w[1].0 - w[0].0);
        }
    }
    U_TABLE[9].1
}

/// 点 (x, y) の作業面の直射照度(lx)。灯具は完全拡散(I = F/π·cosθ)として、E = F·M/π · Hm² / d⁴
pub fn lux_at(r: &LightResult, x: f64, y: f64) -> f64 {
    let hm = r.height - r.work;
    r.points
        .iter()
        .map(|p| {
            let d2 = (p[0] - x).powi(2) + (p[1] - y).powi(2) + hm * hm;
            r.flux * r.m / std::f64::consts::PI * hm * hm / (d2 * d2)
        })
        .sum()
}

pub struct Spec {
    pub rect: [f64; 4],
    pub height: f64,
    pub work: f64,
    pub target: f64,
    pub flux: f64,
    pub watt: f64,
    pub m: f64,
}

pub fn calc(s: &Spec) -> LightResult {
    let (x, y) = (s.rect[2] - s.rect[0], s.rect[3] - s.rect[1]);
    let hm = (s.height - s.work).max(0.5);
    let k = x * y / (hm * (x + y));
    let u = utilization(k);
    let count = ((s.target * x * y / (s.flux * u * s.m)).ceil() as usize).max(1);
    let nx = ((count as f64 * x / y).sqrt().round() as usize).clamp(1, count);
    let ny = count.div_ceil(nx);
    let points: Vec<[f64; 2]> = (0..ny)
        .flat_map(|j| {
            (0..nx).map(move |i| {
                [
                    s.rect[0] + (i as f64 + 0.5) * x / nx as f64,
                    s.rect[1] + (j as f64 + 0.5) * y / ny as f64,
                ]
            })
        })
        .collect();
    let mut r = LightResult {
        rect: s.rect,
        height: s.height,
        work: s.work,
        target: s.target,
        flux: s.flux,
        watt: s.watt,
        m: s.m,
        k,
        u,
        count: nx * ny,
        nx,
        ny,
        avg_lumen: s.flux * u * s.m * (nx * ny) as f64 / (x * y),
        avg: 0.0,
        min: f64::INFINITY,
        max: 0.0,
        points,
    };
    // 1 m 格子の中心で評価
    let (mut sum, mut n) = (0.0, 0);
    for j in 0..y.ceil() as usize {
        for i in 0..x.ceil() as usize {
            let e = lux_at(&r, s.rect[0] + i as f64 + 0.5, s.rect[1] + j as f64 + 0.5);
            sum += e;
            n += 1;
            r.min = r.min.min(e);
            r.max = r.max.max(e);
        }
    }
    r.avg = sum / n.max(1) as f64;
    r
}
