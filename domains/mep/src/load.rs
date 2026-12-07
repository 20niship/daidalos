//! 空調負荷の概算(最大負荷): 外皮(貫流 + 日射相当温度差)・内部発熱(工場の設備・照明・人体)・外気。結果から必要風量を出す。

use daidalos_core::Document;
use daidalos_core::components::Kind;
use daidalos_elec::Circuit;
use daidalos_testkit::{Line, Size};

use crate::HvacLoad;
use crate::phys::RHO;

#[derive(Clone, Copy, Debug)]
pub struct Load {
    /// 外気・室内の乾球温度 ℃
    pub t_out: f64,
    pub t_in: f64,
    /// 熱貫流率 W/m²K
    pub u_wall: f64,
    pub u_roof: f64,
    /// 設備の発熱の稼働率(消費電力のうち熱になる割合)
    pub use_factor: f64,
    /// 照明 W/m²
    pub light: f64,
    /// 外気量(室の容積あたりの換気回数 回/h)
    pub ach: f64,
    /// 給気と室内の温度差 K
    pub supply_dt: f64,
}

impl Default for Load {
    fn default() -> Self {
        Load {
            t_out: 34.0,
            t_in: 26.0,
            u_wall: 0.6,
            u_roof: 0.5,
            use_factor: 0.6,
            light: 8.0,
            ach: 0.3,
            supply_dt: 10.0,
        }
    }
}

const CP: f64 = 1006.0;
const LATENT: f64 = 2.501e6;
/// 日射相当温度差 K(屋根・南・東西・北)
const TE_ROOF: f64 = 12.0;

/// 柱の範囲(平面の外接矩形)と軒高
fn footprint(doc: &Document) -> Option<([f64; 2], [f64; 2], f64)> {
    // 柱の位置は基準線の始点(工場も住宅も柱は `Line` を持つ)。屋外の別棟などの別棟は名前で除く
    let cols: Vec<[f64; 3]> = doc
        .query::<(&Kind, &Line, &daidalos_core::components::Name)>()
        .iter()
        .filter(|(k, _, n)| **k == Kind::Column && !daidalos_core::components::is_annex(&n.0))
        .map(|(_, l, _)| l.start)
        .collect();
    if cols.len() < 2 {
        return None;
    }
    let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for p in &cols {
        for k in 0..2 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    let top = doc
        .query::<(&Kind, &Line)>()
        .iter()
        .filter(|(k, _)| **k == Kind::Column)
        .map(|(_, l)| l.end[2].max(l.start[2]))
        .fold(0.0, f64::max);
    Some((lo, hi, top))
}

pub fn hvac(doc: &Document, p: &Load) -> Option<HvacLoad> {
    let (lo, hi, h) = footprint(doc)?;
    let area = (hi[0] - lo[0]) * (hi[1] - lo[1]);
    let c = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0];
    let dt = p.t_out - p.t_in;
    let mut env = area * p.u_roof * (dt + TE_ROOF);
    for (k, l, s) in doc.query::<(&Kind, &Line, &Size)>().iter() {
        if *k != Kind::Wall {
            continue;
        }
        let len = ((l.end[0] - l.start[0]).powi(2) + (l.end[1] - l.start[1]).powi(2)).sqrt();
        let (mx, my) = (
            (l.start[0] + l.end[0]) / 2.0 - c[0],
            (l.start[1] + l.end[1]) / 2.0 - c[1],
        );
        // 外向きの向きで日射相当温度差を決める(南 3・東西 5・北 1)
        let te = if my.abs() > mx.abs() {
            if my < 0.0 { 3.0 } else { 1.0 }
        } else {
            5.0
        };
        env += len * s.0[2] * p.u_wall * (dt + te);
    }
    // 住宅: 外壁(`dd.arch` の壁のうち外壁カテゴリ)の面積と向き
    for (w, cat, n) in doc
        .query::<(
            &daidalos_arch::WallDef,
            &daidalos_core::components::Category,
            &daidalos_core::components::Name,
        )>()
        .iter()
    {
        if cat.0 != "外壁" || daidalos_core::components::is_annex(&n.0) {
            continue;
        }
        let (mx, my) = (
            (w.start[0] + w.end[0]) / 2.0 - c[0],
            (w.start[1] + w.end[1]) / 2.0 - c[1],
        );
        let te = if my.abs() > mx.abs() {
            if my < 0.0 { 3.0 } else { 1.0 }
        } else {
            5.0
        };
        env += w.length() * w.height * p.u_wall * (dt + te);
    }
    let equip: f64 = doc.query::<&Circuit>().iter().map(|c| c.kw * p.use_factor).sum::<f64>() * 1e3;
    let light = area * p.light;
    let persons = area / 50.0;
    let (people_s, people_l) = (persons * 70.0, persons * 50.0);
    let q_oa = p.ach * area * h / 3600.0;
    let vent_s = RHO * CP * q_oa * dt;
    let vent_l = RHO * LATENT * q_oa * 0.004;
    let sens = env + equip + light + people_s + vent_s;
    Some(HvacLoad {
        area,
        envelope_kw: env / 1e3,
        equipment_kw: equip / 1e3,
        light_kw: light / 1e3,
        people_kw: people_s / 1e3,
        vent_sens_kw: vent_s / 1e3,
        vent_lat_kw: (vent_l + people_l) / 1e3,
        sens_kw: sens / 1e3,
        total_kw: (sens + vent_l + people_l) / 1e3,
        flow_m3h: sens / (RHO * CP * p.supply_dt) * 3600.0,
    })
}
