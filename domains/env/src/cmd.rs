//! `env.*` コマンド。日影・天空率・日射量は図を切り替える(結果の `view`)。敷地の設定だけが Undo に積まれる。

use daidalos_command::{CommandError, Exec, Handler};
use daidalos_contrib::NativePlugin;
use daidalos_core::components::Kind;
use daidalos_core::{Document, ElementId};
use daidalos_testkit::{Line, Size};
use serde_json::{Value, json};

use crate::shadow::{self, P2};
use crate::{Site, site, site_or_default, solar, view};

pub const COMMANDS: [&str; 19] = [
    "env.lot.point",
    "env.lot.set",
    "env.lot.edge",
    "env.lot.chamfer",
    "env.lot.divide",
    "env.lot.region",
    "env.ads.book",
    "env.lot.clear",
    "env.lot.dxf",
    "env.block.rect",
    "env.block.set",
    "env.block.delete",
    "env.skyrate",
    "env.shadow",
    "env.isochrone",
    "env.sky",
    "env.solar",
    "env.energy",
    "env.report",
];

type R = Result<Value, CommandError>;

fn fail<T>(msg: impl Into<String>) -> Result<T, CommandError> {
    Err(CommandError::Failed(msg.into()))
}

#[derive(Default)]
pub struct Env;

impl NativePlugin for Env {}

fn num(cx: &Exec, k: &str) -> Option<f64> {
    cx.args().get(k).and_then(Value::as_f64)
}

fn text(cx: &Exec, k: &str) -> Option<String> {
    cx.args()
        .get(k)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(String::from)
}

/// 敷地境界: `"x0,y0,x1,y1"`(矩形)か `"x,y;x,y;x,y;…"`(凸多角形、m)
fn boundary(s: &str) -> Result<Vec<P2>, CommandError> {
    let nums = |t: &str| -> Vec<f64> { t.split(',').filter_map(|v| v.trim().parse().ok()).collect() };
    if s.contains(';') {
        let p: Vec<P2> = s
            .split(';')
            .map(|t| match nums(t)[..] {
                [x, y] => Ok([x, y]),
                _ => fail(format!("点 {t:?} は \"x,y\" の形で渡してください")),
            })
            .collect::<Result<_, _>>()?;
        if p.len() < 3 {
            return fail("敷地境界は 3 点以上が要ります");
        }
        return Ok(shadow::hull(p));
    }
    match nums(s)[..] {
        [x0, y0, x1, y1] if x1 > x0 && y1 > y0 => Ok(vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]]),
        _ => fail("boundary は \"x0,y0,x1,y1\"(x1>x0・y1>y0)か \"x,y;x,y;…\" で渡してください"),
    }
}

impl Handler for Env {
    fn call(&self, command: &str, cx: &mut Exec<'_>) -> R {
        match command {
            "env.shadow" => {
                settings(cx)?;
                let s = site_or_default(cx.doc());
                let Some(b) = shadow::building(cx.doc()) else {
                    return fail("壁がありません(建物の形が取れません)");
                };
                let h = num(cx, "hour").unwrap_or(12.0);
                let sh = shadow::shadow_at(&s, &b, h);
                let len = sh.map_or(0.0, |p| {
                    shadow::bbox(&p).1[1] - b.hull.iter().map(|p| p[1]).fold(f64::MIN, f64::max)
                });
                Ok(
                    json!({"message": format!("冬至 {h:.0} 時の日影: 北へ {len:.1} m(測定面 GL+{:.1} m、建物高さ {:.1} m)", shadow::effective(&s).map_or(4.0, |r| r.plane), b.height), "view": "env:shadow"}),
                )
            }
            "env.isochrone" => {
                settings(cx)?;
                let Some((s, _, iso)) = crate::analysis(cx.doc()) else {
                    return fail("壁がありません(建物の形が取れません)");
                };
                let _ = s;
                Ok(json!({"message": view::summary(&iso), "view": "env:isochrone",
                    "max5": iso.max5, "max10": iso.max10, "limit5": iso.reg.l5, "limit10": iso.reg.l10,
                    "ok5": iso.ok5(), "ok10": iso.ok10(), "target": iso.target}))
            }
            "env.sky" => {
                settings(cx)?;
                let (s, b) = (site_or_default(cx.doc()), shadow::building(cx.doc()));
                let Some(b) = b else {
                    return fail("壁がありません(建物の形が取れません)");
                };
                let p = view::sky_point(&s, &b);
                let r = shadow::sky_ratio(&b, p);
                Ok(
                    json!({"message": format!("天空率 {:.1} %(測定点 {:.1}, {:.1}, GL+{:.1} m)", r * 100.0, p[0], p[1], p[2]),
                    "view": "env:sky", "ratio": r}),
                )
            }
            "env.solar" => {
                settings(cx)?;
                let r = solar::roof(cx.doc()).map_err(CommandError::Failed)?;
                Ok(
                    json!({"message": format!("屋根 {:.0} m²: 年間日射量 {:.0} kWh/m²({})、太陽光 {:.0} kW・年 {:.0} MWh",
                    r.area, r.insolation.annual, r.insolation.source, r.pv_kw, r.pv_kwh / 1e3),
                    "view": "env:solar", "annual": r.insolation.annual, "pv_kw": r.pv_kw, "pv_kwh": r.pv_kwh}),
                )
            }
            "env.energy" => energy(cx),
            "env.report" => {
                let Some(path) = text(cx, "path") else {
                    return fail("path(出力先の PDF)が必要です");
                };
                let items = view::sheet(cx.doc(), "env:isochrone")
                    .ok_or_else(|| CommandError::Failed("壁がありません(建物の形が取れません)".into()))?;
                let bytes = crate::pdf::sheet(&items, "日影図(冬至日 真太陽時 8〜16 時)");
                std::fs::write(&path, &bytes).map_err(|e| CommandError::Failed(format!("{path}: {e}")))?;
                Ok(json!({"message": format!("日影図を {path} に出力({} KB)", bytes.len() / 1024), "path": path}))
            }
            c if c.starts_with("env.lot.")
                || c == "env.ads.book"
                || c.starts_with("env.block.")
                || c == "env.skyrate" =>
            {
                crate::ads_cmd::call(c, cx)
            }
            _ => Err(CommandError::NotImplemented(command.into())),
        }
    }
}

/// 引数があれば敷地の設定を作る・変える(なければ何もしない)。敷地の要素は 1 つ
fn settings(cx: &mut Exec) -> Result<(), CommandError> {
    let keys = [
        "lat",
        "lon",
        "zone",
        "plane_h",
        "limit5",
        "limit10",
        "boundary",
        "x",
        "y",
        "z",
        "tilt",
        "clearness",
        "weather",
    ];
    if !keys.iter().any(|k| cx.args().get(*k).is_some_and(|v| !v.is_null())) {
        return Ok(());
    }
    let (id, mut s): (Option<ElementId>, Site) = match site(cx.doc()) {
        Some((i, s)) => (Some(i), s),
        None => (None, site_or_default(cx.doc())),
    };
    if let Some(v) = num(cx, "lat") {
        s.lat = v;
    }
    if let Some(v) = num(cx, "lon") {
        s.lon = v;
    }
    if let Some(v) = text(cx, "zone") {
        s.zone = v;
    }
    for (k, f) in [
        ("plane_h", &mut s.plane_h),
        ("limit5", &mut s.limit5),
        ("limit10", &mut s.limit10),
        ("tilt", &mut s.tilt),
        ("clearness", &mut s.clearness),
    ] {
        if let Some(v) = num(cx, k) {
            *f = v;
        }
    }
    if let Some(v) = text(cx, "boundary") {
        s.boundary = boundary(&v)?;
    }
    if let (Some(x), Some(y)) = (num(cx, "x"), num(cx, "y")) {
        s.sky = [x, y, num(cx, "z").unwrap_or(1.5)];
    }
    if cx.args().get("weather").is_some_and(|v| v.is_string()) {
        s.weather = text(cx, "weather").unwrap_or_default();
    }
    if !(-90.0..=90.0).contains(&s.lat) || !(-180.0..=180.0).contains(&s.lon) {
        return fail("緯度は ±90°、経度は ±180° の範囲です");
    }
    let id = match id {
        Some(i) => i,
        None => cx.create(None, "敷地", "敷地", None)?,
    };
    cx.set(id, s)
}

fn energy(cx: &mut Exec) -> R {
    let doc: &Document = cx.doc();
    let Some(b) = shadow::building(doc) else {
        return fail("壁がありません(建物の形が取れません)");
    };
    let (uw, ur) = (num(cx, "u_wall").unwrap_or(0.6), num(cx, "u_roof").unwrap_or(0.5));
    let light = num(cx, "light").unwrap_or(8.0);
    let wall: f64 = doc
        .query::<(&Kind, &Line, &Size)>()
        .iter()
        .filter(|(k, _, _)| **k == Kind::Wall)
        .map(|(_, l, s)| ((l.end[0] - l.start[0]).powi(2) + (l.end[1] - l.start[1]).powi(2)).sqrt() * s.0[2])
        .sum();
    let wall = wall
        + doc
            .query::<(
                &daidalos_arch::WallDef,
                &daidalos_core::components::Category,
                &daidalos_core::components::Name,
            )>()
            .iter()
            .filter(|(_, c, n)| c.0 == "外壁" && !daidalos_core::components::is_annex(&n.0))
            .map(|(w, ..)| w.length() * w.height)
            .sum::<f64>();
    let roof = shadow::area(&b.hull);
    let ua = (uw * wall + ur * roof) / (wall + roof);
    let hvac = doc
        .query::<&daidalos_mep::HvacLoad>()
        .iter()
        .map(|h| h.total_kw)
        .fold(0.0, f64::max);
    let equip: f64 = doc.query::<&daidalos_elec::Circuit>().iter().map(|c| c.kw).sum();
    // 概算の前提: 空調は冷房の等価全負荷運転 1,200 h・COP 3.5、照明は年 3,000 h。基準は同じ前提の 工場 標準値の仮置き
    let (e_hvac, e_light) = (hvac * 1200.0 / 3.5, roof * light / 1e3 * 3000.0);
    let (std_hvac, std_light) = (roof * 45.0, roof * 30.0);
    let bei = (e_hvac + e_light) / (std_hvac + std_light);
    let v = json!({
        "version": 1,
        "note": "公式の省エネ計算プログラムへの入力値の集計と、概算の BEI(基準値は仮置き。申請には公式プログラムで再計算してください)",
        "建物": {"床面積_m2": roof, "外壁面積_m2": wall, "屋根面積_m2": roof, "高さ_m": b.height},
        "外皮": {"壁U_W_m2K": uw, "屋根U_W_m2K": ur, "UA_W_m2K": ua},
        "設備": {"空調負荷_kW": hvac, "照明_W_m2": light, "設備容量_kW": equip},
        "一次エネルギー概算_kWh": {"空調": e_hvac, "照明": e_light, "基準": std_hvac + std_light},
        "BEI": bei,
    });
    if let Some(path) = text(cx, "path") {
        std::fs::write(&path, serde_json::to_vec_pretty(&v).expect("JSON にできる"))
            .map_err(|e| CommandError::Failed(format!("{path}: {e}")))?;
    }
    let mut out = v.clone();
    out["message"] = json!(format!(
        "省エネ入力値: UA {ua:.2} W/m²K、空調 {hvac:.0} kW、照明 {light:.0} W/m²、BEI(概算) {bei:.2}"
    ));
    Ok(out)
}
