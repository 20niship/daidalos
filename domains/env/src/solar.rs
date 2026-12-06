//! 日射量。晴天モデル(Meinel の大気透過率 + 拡散成分)に晴天率を掛ける。気象データ(毎時の水平面全天日射量 W/m²、8760 行)を渡せばそれを使う。

use crate::sun;

/// 晴天率の既定。年間の水平面日射量が東京の平年値(約 1,200 kWh/m²)に近くなる値
pub const CLEARNESS: f64 = 0.62;

#[derive(Clone, Debug, PartialEq)]
pub struct Insolation {
    /// 年間の傾斜面日射量(kWh/m²)
    pub annual: f64,
    /// 月別(kWh/m²)
    pub monthly: [f64; 12],
    pub source: String,
}

/// 毎時の晴天時の (法線面直達, 水平面拡散)(W/m²)。太陽が出ていなければ (0, 0)
fn clear_sky(doy: f64, alt: f64) -> (f64, f64) {
    if alt <= 0.0 {
        return (0.0, 0.0);
    }
    let ecc = 1.0 + 0.033 * (2.0 * std::f64::consts::PI * doy / 365.0).cos();
    let am = 1.0 / (alt.sin() + 0.50572 * (alt.to_degrees() + 6.07995).powf(-1.6364));
    let dni = 1353.0 * ecc * 0.7f64.powf(am.powf(0.678));
    (dni, 0.1 * dni)
}

/// 毎時の水平面全天日射量を読む。各行の最後の数値を W/m² とし、数値でない行(見出し)は飛ばす
pub fn read_weather(text: &str) -> Result<Vec<f64>, String> {
    let v: Vec<f64> = text
        .lines()
        .filter_map(|l| l.rsplit([',', '\t', ' ']).next()?.trim().parse::<f64>().ok())
        .collect();
    if v.len() == 8760 {
        Ok(v)
    } else {
        Err(format!("気象データは 8760 行(毎時)必要です: {} 行でした", v.len()))
    }
}

/// 年間日射量。`tilt` は傾斜角(°、0 で水平)、方位は真南。気象データがあれば水平面の値をそのまま傾斜面の値に使う
pub fn annual(lat: f64, tilt: f64, clearness: f64, weather: Option<&[f64]>) -> Insolation {
    const MD: [usize; 12] = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    let mut monthly = [0.0; 12];
    let (mut day, mut m) = (0usize, 0usize);
    let tl = tilt.to_radians();
    for doy in 1..=365usize {
        while doy > MD[..=m].iter().sum::<usize>() {
            m += 1;
        }
        let decl = sun::declination(doy as f64);
        for h in 0..24 {
            let d = sun::direction(lat, decl, h as f64 + 0.5);
            let alt = sun::altitude(d);
            let w = match weather {
                Some(wx) => wx[day * 24 + h],
                None if alt > 0.0 => {
                    let (dni, dhi) = clear_sky(doy as f64, alt);
                    // 傾斜面(真南向き): 直達 cosθ + 拡散(天空) + 地面反射 0.2
                    let n = [0.0, -tl.sin(), tl.cos()];
                    let cos_i = (d[0] * n[0] + d[1] * n[1] + d[2] * n[2]).max(0.0);
                    let ghi = dni * alt.sin() + dhi;
                    clearness * (dni * cos_i + dhi * (1.0 + tl.cos()) / 2.0 + 0.2 * ghi * (1.0 - tl.cos()) / 2.0)
                }
                None => 0.0,
            };
            monthly[m] += w / 1000.0;
        }
        day += 1;
    }
    Insolation {
        annual: monthly.iter().sum(),
        monthly,
        source: if weather.is_some() {
            "気象データ".into()
        } else {
            format!("晴天モデル × 晴天率 {clearness}")
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 東京の年間水平面日射量は_1000_から_1400() {
        let i = annual(35.68, 0.0, CLEARNESS, None);
        assert!((1000.0..1400.0).contains(&i.annual), "{}", i.annual);
        assert!(i.monthly[5] > i.monthly[11], "夏のほうが多い");
        // 南向きに少し傾けると、水平より多い(緯度に近い傾斜が最大)
        let t = annual(35.68, 30.0, CLEARNESS, None);
        assert!(t.annual > i.annual);
    }

    #[test]
    fn 気象データは_8760_行が要る() {
        assert!(read_weather("ghi\n1\n2\n").is_err());
        let txt: String = (0..8760).map(|i| format!("2020-01-01 {i},{}\n", i % 2 * 100)).collect();
        let w = read_weather(&txt).unwrap();
        let i = annual(35.0, 0.0, 1.0, Some(&w));
        assert!((i.annual - 4380.0 * 100.0 / 1000.0).abs() < 1e-6, "{}", i.annual);
    }
}

/// 屋根の日射と太陽光の設置可能量
#[derive(Clone, Debug, PartialEq)]
pub struct Roof {
    pub area: f64,
    pub insolation: Insolation,
    /// 設置可能な面積(屋根の 6 割)・容量(kW、1 m² あたり 0.2 kW)・年間発電量(kWh、システム効率 0.8)
    pub pv_area: f64,
    pub pv_kw: f64,
    pub pv_kwh: f64,
}

pub fn roof(doc: &daidalos_core::Document) -> Result<Roof, String> {
    let b = crate::shadow::building(doc).ok_or("壁がありません(建物の形が取れません)")?;
    let s = crate::site_or_default(doc);
    let w = if s.weather.is_empty() {
        None
    } else {
        Some(read_weather(
            &std::fs::read_to_string(&s.weather).map_err(|e| format!("{}: {e}", s.weather))?,
        )?)
    };
    let insolation = annual(s.lat, s.tilt, s.clearness, w.as_deref());
    let area = crate::shadow::area(&b.hull);
    let pv_area = area * 0.6;
    Ok(Roof {
        area,
        pv_area,
        pv_kw: pv_area * 0.2,
        pv_kwh: pv_area * insolation.annual * 0.2 * 0.8,
        insolation,
    })
}
