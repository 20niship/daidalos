//! ダクトの流体: 摩擦損失(Darcy-Weisbach・Swamee-Jain)・円形換算・等摩擦法のサイズ。

/// 空気の密度 kg/m³、動粘度 m²/s、ダクトの粗さ m(亜鉛鉄板)
pub const RHO: f64 = 1.2;
pub const NU: f64 = 1.5e-5;
pub const EPS: f64 = 0.00009;

/// 円形ダクトの単位長さあたりの摩擦損失(Pa/m)。`q` は風量 m³/s、`d` は内径 m
pub fn friction_round(q: f64, d: f64) -> f64 {
    let v = q / (std::f64::consts::PI * d * d / 4.0);
    if v < 1e-9 {
        return 0.0;
    }
    let re = (v * d / NU).max(1.0);
    let f = 0.25 / (EPS / (3.7 * d) + 5.74 / re.powf(0.9)).log10().powi(2);
    f / d * RHO * v * v / 2.0
}

/// 矩形ダクトの円形換算径(Huebscher。同じ風量で同じ摩擦損失になる円の直径)
pub fn equiv_dia(a: f64, b: f64) -> f64 {
    1.3 * (a * b).powf(0.625) / (a + b).powf(0.25)
}

pub fn friction_rect(q: f64, w: f64, h: f64) -> f64 {
    friction_round(q, equiv_dia(w, h))
}

/// 動圧 Pa
pub fn dynamic(v: f64) -> f64 {
    RHO * v * v / 2.0
}

/// 摩擦損失が `rate`(Pa/m)になる円の直径 m(二分法)
pub fn round_for(q: f64, rate: f64) -> f64 {
    let (mut lo, mut hi) = (0.05, 5.0);
    for _ in 0..80 {
        let mid = (lo + hi) / 2.0;
        if friction_round(q, mid) > rate {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    (lo + hi) / 2.0
}

/// 50 mm 単位に切り上げ
pub fn ceil50(x: f64) -> f64 {
    ((x - 1e-9) / 0.05).ceil() * 0.05
}

/// サイズの制約
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// 摩擦損失の目標 Pa/m
    pub rate: f64,
    pub max_velocity: f64,
    /// 辺の比(長辺 ÷ 短辺)の上限
    pub max_aspect: f64,
    /// 天井内に収まる高さ m
    pub max_height: f64,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            rate: 1.0,
            max_velocity: 10.0,
            max_aspect: 4.0,
            max_height: 0.8,
        }
    }
}

/// 等摩擦法の矩形サイズ(幅 ≥ 高さ)。風量 `q` m³/s。辺の比と最大風速を満たす最小に近い 50 mm 刻みの寸法
pub fn size_rect(q: f64, lim: &Limits) -> (f64, f64) {
    let de = round_for(q, lim.rate);
    // 辺の比 2 を狙った高さから始める
    let mut h = ceil50((de / 1.523).clamp(0.15, lim.max_height));
    let width_for = |h: f64| {
        let (mut lo, mut hi) = (h, 20.0);
        for _ in 0..80 {
            let mid = (lo + hi) / 2.0;
            if equiv_dia(mid, h) < de {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        ceil50(hi).max(0.2)
    };
    let mut w = width_for(h);
    // 辺の比が上限を超えるなら高さを上げる(高さの上限まで)
    while w > h * lim.max_aspect && h + 0.05 <= lim.max_height + 1e-9 {
        h += 0.05;
        w = width_for(h);
    }
    // 最大風速を超えるなら幅を広げる
    while q / (w * h) > lim.max_velocity && w < 10.0 {
        w += 0.05;
    }
    (w, h)
}

/// 円形(50 mm 刻み、最小 100 mm)
pub fn size_round(q: f64, lim: &Limits) -> f64 {
    let mut d = ceil50(round_for(q, lim.rate)).max(0.1);
    while q / (std::f64::consts::PI * d * d / 4.0) > lim.max_velocity && d < 5.0 {
        d += 0.05;
    }
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 等摩擦法のサイズは_1_pa_m_に近く_風速と辺の比を守る() {
        let q = 21600.0 / 3600.0;
        let (w, h) = size_rect(q, &Limits::default());
        assert!(w >= h && w / h <= 4.0 + 1e-9, "{w}×{h}");
        let rate = friction_rect(q, w, h);
        assert!((0.5..1.2).contains(&rate), "{rate}");
        assert!(q / (w * h) <= 10.0);
        // 円形 0.885 m 前後
        let d = round_for(q, 1.0);
        assert!((0.8..0.95).contains(&d), "{d}");
    }
}
