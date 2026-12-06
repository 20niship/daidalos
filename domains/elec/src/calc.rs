//! 回路の計算: 電流・遮断器(AT・AF・遮断容量)・ケーブルサイズ・電圧降下・短絡電流(%インピーダンス法)・動作特性と協調。
//! 許容電流・遮断容量の表は概算(内線規程・メーカーカタログで確認すること)。

use crate::model::*;

const SQ3: f64 = 1.732_050_807_568_877_2;

/// 配線用遮断器の定格電流 AT(A)
pub const AT: [f64; 24] = [
    15.0, 20.0, 30.0, 40.0, 50.0, 60.0, 75.0, 100.0, 125.0, 150.0, 175.0, 200.0, 225.0, 250.0, 300.0, 350.0, 400.0,
    500.0, 600.0, 700.0, 800.0, 1000.0, 1250.0, 1600.0,
];

/// CV ケーブル(3 心・架橋ポリエチレン・配管)の公称断面積 mm² と許容電流 A(概算)
pub const CABLE: [(f64, f64); 13] = [
    (2.0, 24.0),
    (3.5, 33.0),
    (5.5, 43.0),
    (8.0, 54.0),
    (14.0, 76.0),
    (22.0, 100.0),
    (38.0, 140.0),
    (60.0, 185.0),
    (100.0, 255.0),
    (150.0, 330.0),
    (200.0, 390.0),
    (250.0, 445.0),
    (325.0, 520.0),
];

/// 銅導体の抵抗(Ω/km。導体温度 60℃)
pub fn r_per_km(sq: f64) -> f64 {
    20.2 / sq
}
/// リアクタンス(Ω/km)
pub const X_PER_KM: f64 = 0.10;

/// 電動機の効率
const EFF: f64 = 0.9;
/// 短絡計算の基準容量(kVA)
pub const BASE_KVA: f64 = 10_000.0;

/// 負荷電流 Ib(A)
pub fn ib(kw: f64, pf: f64) -> f64 {
    kw * 1e3 / (SQ3 * V2 * pf * EFF)
}

/// 遮断器の定格 AT: Ib の 1.25 倍以上の標準値
pub fn pick_at(ib: f64) -> f64 {
    AT.iter().copied().find(|a| *a >= ib * 1.25).unwrap_or(AT[AT.len() - 1])
}

/// (AF フレーム A, 標準形の遮断容量 kA, 高遮断形の遮断容量 kA)
const FRAMES: [(f64, f64, f64, f64); 7] = [
    (50.0, 50.0, 5.0, 25.0),
    (100.0, 100.0, 10.0, 50.0),
    (225.0, 225.0, 15.0, 50.0),
    (400.0, 400.0, 25.0, 50.0),
    (800.0, 800.0, 35.0, 65.0),
    (1250.0, 1250.0, 50.0, 85.0),
    (1600.0, 1600.0, 65.0, 100.0),
];

/// 遮断器の形: (AF, 形 "S"|"H", 遮断容量 kA, 遮断容量が足りるか)。盤の母線の短絡電流 `isc_ka` を遮断できる最小の形
pub fn breaker(at: f64, isc_ka: f64) -> (f64, &'static str, f64, bool) {
    let f = FRAMES.iter().find(|f| f.1 >= at).unwrap_or(&FRAMES[6]);
    if f.2 >= isc_ka {
        (f.0, "S", f.2, true)
    } else {
        (f.0, "H", f.3, f.3 >= isc_ka)
    }
}

/// ケーブルの選定結果
#[derive(Clone, Debug, PartialEq)]
pub struct Pick {
    pub sq: f64,
    pub ampacity: f64,
    pub vd_pct: f64,
    pub ok: bool,
}

/// 電圧降下(%)= √3·Ib·L·(R cosφ + X sinφ) ÷ 線間電圧
pub fn vd_pct(sq: f64, ib: f64, len_m: f64, pf: f64) -> f64 {
    let s = (1.0 - pf * pf).sqrt();
    SQ3 * ib * len_m / 1000.0 * (r_per_km(sq) * pf + X_PER_KM * s) / V2 * 100.0
}

/// 許容電流が AT 以上(遮断器でケーブルを守る)で、電圧降下が `max_vd` % 以下の最小サイズ
pub fn pick_cable(ib: f64, at: f64, len_m: f64, pf: f64, max_vd: f64) -> Pick {
    for (sq, amp) in CABLE {
        let v = vd_pct(sq, ib, len_m, pf);
        if amp >= at && v <= max_vd {
            return Pick {
                sq,
                ampacity: amp,
                vd_pct: v,
                ok: true,
            };
        }
    }
    let (sq, amp) = CABLE[CABLE.len() - 1];
    Pick {
        sq,
        ampacity: amp,
        vd_pct: vd_pct(sq, ib, len_m, pf),
        ok: false,
    }
}

/// 電源側(受電点の短絡容量 + 変圧器)の %インピーダンス(基準 10 MVA)。(%R, %X)
pub fn source_z(u: &Utility, kva: f64, z_pct: f64) -> (f64, f64) {
    let zs = BASE_KVA / (u.sc_mva * 1e3) * 100.0;
    let zt = z_pct * BASE_KVA / kva;
    (zt * 0.2, zs + zt * 0.98)
}

/// ケーブルの %インピーダンス(基準 10 MVA・400 V)。(%R, %X)
pub fn cable_z(sq: f64, len_m: f64) -> (f64, f64) {
    let k = len_m / 1000.0 * BASE_KVA / (10.0 * (V2 / 1e3).powi(2));
    (r_per_km(sq) * k, X_PER_KM * k)
}

/// 三相短絡電流(kA)。`z` は %インピーダンス(基準 10 MVA)
pub fn isc_ka(z: (f64, f64)) -> f64 {
    BASE_KVA / (SQ3 * V2 / 1e3) / (z.0.hypot(z.1) / 100.0) / 1e3
}

/// 受電点の三相短絡電流(kA)
pub fn isc_primary_ka(u: &Utility) -> f64 {
    u.sc_mva / (SQ3 * u.kv)
}

/// 高圧の遮断器(VCB)の定格電流 A と遮断容量 kA
pub fn vcb(u: &Utility, kva_total: f64) -> (f64, f64) {
    let i = kva_total / (SQ3 * u.kv);
    let a = [200.0, 400.0, 600.0, 1200.0]
        .into_iter()
        .find(|a| *a >= i * 1.5)
        .unwrap_or(1200.0);
    let k = [8.0, 12.5, 20.0, 25.0, 31.5]
        .into_iter()
        .find(|k| *k >= isc_primary_ka(u))
        .unwrap_or(40.0);
    (a, k)
}

/// 動作特性の表(定格の倍数, 動作時間 s)。対数で補間する
const THERMAL: [(f64, f64); 8] = [
    (1.05, 1e4),
    (1.3, 3600.0),
    (1.5, 1200.0),
    (2.0, 300.0),
    (3.0, 80.0),
    (5.0, 20.0),
    (8.0, 7.0),
    (10.0, 4.0),
];

fn thermal(m: f64) -> Option<f64> {
    if m < THERMAL[0].0 {
        return None;
    }
    for w in THERMAL.windows(2) {
        if m <= w[1].0 {
            let u = (m / w[0].0).ln() / (w[1].0 / w[0].0).ln();
            return Some((w[0].1.ln() + u * (w[1].1.ln() - w[0].1.ln())).exp());
        }
    }
    Some(THERMAL[7].1)
}

/// 遮断器の種類。`Branch` は配線用遮断器(瞬時 10×AT)、`Main` は変圧器二次の主遮断器(短限時 8×In で 0.25 s、瞬時 20×In)
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Dev {
    Branch(f64),
    Main(f64),
}

impl Dev {
    pub fn rated(self) -> f64 {
        match self {
            Dev::Branch(a) | Dev::Main(a) => a,
        }
    }

    /// 電流 `i`(A)での動作時間(s)。動作しなければ None
    pub fn trip(self, i: f64) -> Option<f64> {
        let m = i / self.rated();
        match self {
            Dev::Branch(_) if m >= 10.0 => Some(0.015),
            Dev::Branch(_) => thermal(m),
            Dev::Main(_) if m >= 20.0 => Some(0.03),
            Dev::Main(_) if m >= 8.0 => Some(0.25),
            Dev::Main(_) => thermal(m),
        }
    }
}

/// 上位 `up` と下位 `dn` の協調。下位の動作電流の 1.5 倍から短絡電流 `isc_a` までを対数で刻み、
/// 上位が下位より 1.3 倍以上遅く動作する最小の比を返す(1.3 未満は選択遮断できない電流がある)
pub fn coordination(up: Dev, dn: Dev, isc_a: f64) -> f64 {
    let lo = dn.rated() * 1.5;
    if isc_a <= lo {
        return f64::INFINITY;
    }
    (0..=80)
        .map(|k| lo * (isc_a / lo).powf(k as f64 / 80.0))
        .filter_map(|i| {
            let d = dn.trip(i)?;
            Some(up.trip(i).unwrap_or(f64::INFINITY) / d)
        })
        .fold(f64::INFINITY, f64::min)
}

/// 協調の判定に使う余裕(上位 ÷ 下位の動作時間)
pub const COORD_MARGIN: f64 = 1.3;

/// 1 回路の計算
pub struct Calc {
    pub ib: f64,
    pub at: f64,
    pub pick: Pick,
    pub af: f64,
    pub kind: &'static str,
    pub icu: f64,
    pub isc_panel: f64,
    pub isc_end: f64,
    pub length: f64,
    pub ok: bool,
    pub note: String,
}

/// 盤から設備までの配線長(m)= 平面の縦横の距離 + 立ち上がり 6 m
pub fn cable_length(from: [f64; 2], c: &Circuit) -> f64 {
    (from[0] - c.x).abs() + (from[1] - c.y).abs() + 6.0
}

pub fn circuit_calc(u: &Utility, g: &Group, c: &Circuit, max_vd: f64) -> Calc {
    let i = ib(c.kw, c.pf);
    let at = pick_at(i);
    let len = cable_length(g.at, c);
    let pick = pick_cable(i, at, len, c.pf, max_vd);
    let zs = source_z(u, g.kva, g.z_pct);
    let isc_panel = isc_ka(zs);
    let zc = cable_z(pick.sq, len);
    let isc_end = isc_ka((zs.0 + zc.0, zs.1 + zc.1));
    let (af, kind, icu, icu_ok) = breaker(at, isc_panel);
    let mut note = Vec::new();
    if !pick.ok {
        note.push("ケーブルが足りない(並列か幹線の見直し)".to_string());
    }
    if !icu_ok {
        note.push(format!("遮断容量 {icu} kA < 短絡 {isc_panel:.1} kA"));
    }
    // 末端の短絡で瞬時(10×AT)に動作できるか
    let inst = isc_end * 1e3 >= 10.0 * at;
    if !inst {
        note.push("末端短絡が瞬時動作に届かない".into());
    }
    Calc {
        ib: i,
        at,
        af,
        kind,
        icu,
        isc_panel,
        isc_end,
        length: len,
        ok: pick.ok && icu_ok && inst,
        note: note.join(" / "),
        pick,
    }
}

/// 変圧器二次の主遮断器の AT(定格電流以上の標準値)
pub fn main_at(g: &Group) -> f64 {
    let i = g.rated_a();
    AT.iter().copied().find(|a| *a >= i).unwrap_or(AT[AT.len() - 1])
}

/// 全回路の計算(盤・設備・回路・結果)。分電盤ごとに並べる
pub fn calc_all(doc: &daidalos_core::Document) -> (Dist, Vec<(usize, daidalos_core::ElementId, Circuit, Calc)>) {
    let d = distribution(doc);
    let mut v = Vec::new();
    for (k, g) in d.groups.iter().enumerate() {
        for (id, c) in &g.circuits {
            v.push((k, *id, c.clone(), circuit_calc(&d.utility, g, c, d.utility.max_vd)));
        }
    }
    (d, v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 短絡電流は_200kva_4_パーセントで約_7_キロアンペア() {
        let u = Utility::default();
        let i = isc_ka(source_z(&u, 200.0, 4.0));
        assert!((6.8..7.3).contains(&i), "{i}");
        // ケーブルを足すと小さくなる
        let z = source_z(&u, 200.0, 4.0);
        let c = cable_z(5.5, 30.0);
        assert!(isc_ka((z.0 + c.0, z.1 + c.1)) < i / 2.0);
        // 受電点 250 MVA・6.6 kV で 21.9 kA
        assert!((isc_primary_ka(&u) - 21.87).abs() < 0.05);
    }

    #[test]
    fn ケーブルは_at_以上の許容電流で電圧降下の上限を守る() {
        let i = ib(55.0, 0.85);
        let at = pick_at(i);
        assert!(at >= i * 1.25);
        let p = pick_cable(i, at, 60.0, 0.85, 2.0);
        assert!(p.ok && p.ampacity >= at && p.vd_pct <= 2.0, "{p:?}");
        // 距離が伸びると電圧降下でサイズが上がる
        let far = pick_cable(i, at, 300.0, 0.85, 2.0);
        assert!(far.sq > p.sq);
    }

    #[test]
    fn 協調は上位が十分大きければ取れ_同じ定格なら取れない() {
        let isc = 6000.0;
        assert!(coordination(Dev::Main(300.0), Dev::Branch(100.0), isc) >= COORD_MARGIN);
        assert!(coordination(Dev::Main(100.0), Dev::Branch(100.0), isc) < COORD_MARGIN);
        // 動作特性は電流が大きいほど速い
        let t = |i| Dev::Branch(100.0).trip(i).unwrap();
        assert!(t(300.0) > t(600.0) && t(600.0) > t(2000.0));
        assert!(Dev::Branch(100.0).trip(100.0).is_none());
    }

    #[test]
    fn 遮断容量が足りなければ高遮断形になる() {
        assert_eq!(breaker(30.0, 4.0).1, "S");
        assert_eq!(breaker(30.0, 6.0).1, "H");
        assert!(!breaker(30.0, 30.0).3);
    }
}
