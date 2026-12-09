//! 太陽位置。緯度・赤緯・時角から、太陽の方向(東・北・上の単位ベクトル)を出す。時刻は真太陽時(正午 = 12)。

use std::f64::consts::PI;

/// 冬至の赤緯(日影規制は冬至日の真太陽時 8〜16 時で測る)
pub const WINTER_SOLSTICE_DECL: f64 = -23.4333 * PI / 180.0;

/// 日照条件: 赤緯(°)・時刻法・計算時間範囲。既定は冬至日の真太陽時 8〜16 時
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SunCond {
    pub decl_deg: f64,
    /// true なら日本標準時(経度補正あり)、false なら真太陽時
    pub standard_time: bool,
    pub t0: f64,
    pub t1: f64,
}

impl Default for SunCond {
    fn default() -> SunCond {
        SunCond {
            decl_deg: -23.4333,
            standard_time: false,
            t0: 8.0,
            t1: 16.0,
        }
    }
}

impl SunCond {
    /// 計算時刻 `t`(時刻法の時刻)の太陽の方向。均時差は無視する(ponytail: 日影規制の通常の精度では 15 分以内)
    pub fn dir(&self, lat: f64, lon: f64, t: f64) -> [f64; 3] {
        let solar = if self.standard_time {
            t + (lon - 135.0) / 15.0
        } else {
            t
        };
        direction(lat, self.decl_deg.to_radians(), solar)
    }
}

/// 通日(1〜365)から赤緯(rad)。Spencer の式
pub fn declination(doy: f64) -> f64 {
    let g = 2.0 * PI * (doy - 1.0) / 365.0;
    0.006918 - 0.399912 * g.cos() + 0.070257 * g.sin() - 0.006758 * (2.0 * g).cos() + 0.000907 * (2.0 * g).sin()
        - 0.002697 * (3.0 * g).cos()
        + 0.00148 * (3.0 * g).sin()
}

/// 均時差(時間)。真太陽時 = 地方標準時 + (経度 − 標準子午線)/15 + 均時差
pub fn equation_of_time(doy: f64) -> f64 {
    let b = 2.0 * PI * (doy - 81.0) / 364.0;
    (9.87 * (2.0 * b).sin() - 7.53 * b.cos() - 1.5 * b.sin()) / 60.0
}

/// 地方標準時(時)→ 真太陽時(時)。標準子午線は日本標準時の東経 135°
pub fn solar_time(local_hour: f64, lon_deg: f64, doy: f64) -> f64 {
    local_hour + (lon_deg - 135.0) / 15.0 + equation_of_time(doy)
}

/// 太陽の方向(東・北・上)。`solar_hour` は真太陽時
pub fn direction(lat_deg: f64, decl: f64, solar_hour: f64) -> [f64; 3] {
    let (phi, h) = (lat_deg.to_radians(), (solar_hour - 12.0) * PI / 12.0);
    [
        -decl.cos() * h.sin(),
        decl.sin() * phi.cos() - decl.cos() * phi.sin() * h.cos(),
        decl.sin() * phi.sin() + decl.cos() * phi.cos() * h.cos(),
    ]
}

/// 太陽高度(rad)
pub fn altitude(d: [f64; 3]) -> f64 {
    d[2].clamp(-1.0, 1.0).asin()
}

/// (月, 日) → 通日
pub fn day_of_year(month: u32, day: u32) -> f64 {
    const D: [u32; 12] = [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334];
    (D[(month.clamp(1, 12) - 1) as usize] + day) as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 東京の冬至の南中高度は_31_度() {
        let d = direction(35.68, WINTER_SOLSTICE_DECL, 12.0);
        let alt = altitude(d).to_degrees();
        assert!((alt - (90.0 - 35.68 - 23.4333)).abs() < 0.01, "{alt}");
        assert!(d[1] < 0.0 && d[0].abs() < 1e-9, "正午は真南");
        // 午前は東、午後は西
        assert!(direction(35.68, WINTER_SOLSTICE_DECL, 9.0)[0] > 0.0);
        assert!(direction(35.68, WINTER_SOLSTICE_DECL, 15.0)[0] < 0.0);
    }

    #[test]
    fn 日本標準時は経度補正ぶんずらすと真太陽時と同じ位置() {
        let c = SunCond {
            standard_time: true,
            ..SunCond::default()
        };
        let a = c.dir(35.68, 139.77, 12.0 - (139.77 - 135.0) / 15.0);
        let b = SunCond::default().dir(35.68, 139.77, 12.0);
        assert!((a[0] - b[0]).abs() < 1e-9 && (a[2] - b[2]).abs() < 1e-9);
    }

    #[test]
    fn 赤緯は夏至で正_冬至で負() {
        assert!(declination(172.0).to_degrees() > 23.0);
        assert!(declination(355.0).to_degrees() < -23.0);
        assert!((solar_time(12.0, 135.0, 100.0) - 12.0).abs() < 0.3);
    }
}
