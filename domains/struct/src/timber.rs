//! 木造(在来軸組)の構造検討: 壁量計算(建築基準法施行令 46 条、四分割法)と、梁の曲げ・せん断・たわみの検討。

use daidalos_arch::{OpeningDef, RoofDef, RoofKind, RoomDef, WallDef, signed_area};
use daidalos_command::{CommandError, Exec};
use daidalos_core::bevy_ecs::component::Component;
use daidalos_core::components::{Elevation, Kind, Level, Name, TypeRef};
use daidalos_core::{Document, ElementId, bevy_ecs};
use daidalos_testkit::{Line, Section};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::section::{self, GRAVITY, Shape};

type R = Result<Value, CommandError>;

fn fail<T>(msg: impl Into<String>) -> Result<T, CommandError> {
    Err(CommandError::Failed(msg.into()))
}

fn num(a: &Value, k: &str) -> Option<f64> {
    a.get(k).and_then(Value::as_f64)
}

fn text(a: &Value, k: &str) -> Option<String> {
    a.get(k)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(String::from)
}

/// 耐力壁の壁倍率(筋かい・構造用合板など)
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WallBracing {
    pub ratio: f64,
    pub spec: String,
}

/// 壁量計算の 1 行(階・方向ごと)
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WallRow {
    pub storey: String,
    /// "X" か "Y"(地震力・風圧力を受ける向き。その向きに平行な壁が抵抗する)
    pub dir: String,
    pub floor_area: f64,
    /// 存在壁量・必要壁量(地震)・必要壁量(風)(cm)
    pub existing: f64,
    pub req_seismic: f64,
    pub req_wind: f64,
    /// 存在 / 必要(大きい方)
    pub ratio: f64,
    /// 側端部分の壁量充足率(小さい側・大きい側の 2 つ)と壁率比
    pub quarter: [f64; 2],
    pub balance: f64,
    pub ok: bool,
}

/// 壁量計算の結果(1 要素)
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WallQuantity {
    pub rows: Vec<WallRow>,
    pub roof: String,
}

/// 梁の検討結果
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TimberCheck {
    pub span: f64,
    /// 負担幅(m)と線荷重(N/m。自重を含む)
    pub trib: f64,
    pub w: f64,
    /// 最大曲げ(N·m)・最大せん断(N)
    pub m: f64,
    pub q: f64,
    pub ratio_b: f64,
    pub ratio_s: f64,
    /// たわみ(クリープ 2 倍込み、mm)と制限(mm)
    pub defl: f64,
    pub defl_limit: f64,
    pub ratio_d: f64,
    pub ratio: f64,
    pub ok: bool,
}

fn name_of(doc: &Document, id: ElementId) -> String {
    doc.get::<Name>(id).map_or(id.to_string(), |n| n.0.clone())
}

fn type_name(doc: &Document, id: ElementId) -> Option<String> {
    doc.get::<TypeRef>(id).map(|t| name_of(doc, t.0))
}

/// 壁の抵抗に使える長さ(開口の幅を引く)
fn effective_length(doc: &Document, id: ElementId, w: &WallDef) -> f64 {
    let open: f64 = doc
        .query::<&OpeningDef>()
        .iter()
        .filter(|o| o.host == id)
        .map(|o| o.width)
        .sum();
    (w.length() - open).max(0.0)
}

/// `struct.bracing`: 壁に壁倍率を付ける。`walls`(壁の名前をカンマ区切り)か `type`(壁タイプ名)で対象を決める
pub fn bracing(cx: &mut Exec) -> R {
    let a = cx.args().clone();
    let (Some(ratio), Some(spec)) = (num(&a, "ratio"), text(&a, "spec")) else {
        return fail("ratio(壁倍率)と spec(仕様)が必要です");
    };
    if !(0.0..=7.0).contains(&ratio) {
        return fail("壁倍率は 0〜7 です");
    }
    let names: Vec<String> = text(&a, "walls")
        .map(|s| s.split(',').map(|x| x.trim().to_string()).collect())
        .unwrap_or_default();
    let ty = text(&a, "type");
    let level = text(&a, "level");
    if names.is_empty() && ty.is_none() {
        return fail("walls か type を指定してください");
    }
    let doc = cx.doc();
    let ids: Vec<ElementId> = doc
        .query::<(&ElementId, &Kind, &WallDef)>()
        .iter()
        .filter(|(i, k, _)| {
            **k == Kind::Wall
                && (names.is_empty() || names.contains(&name_of(doc, **i)))
                && ty.as_ref().is_none_or(|t| type_name(doc, **i).as_ref() == Some(t))
                && level
                    .as_ref()
                    .is_none_or(|l| doc.get::<Level>(**i).is_some_and(|x| &name_of(doc, x.0) == l))
        })
        .map(|(i, ..)| *i)
        .collect();
    if ids.is_empty() {
        return fail("対象の壁がありません");
    }
    for id in &ids {
        cx.set(
            *id,
            WallBracing {
                ratio,
                spec: spec.clone(),
            },
        )?;
    }
    Ok(json!({"message": format!("耐力壁 {} 枚に壁倍率 {ratio}({spec})を設定", ids.len())}))
}

/// 令 46 条 4 項の必要壁量(cm/m²)。`heavy` は瓦などの重い屋根。`n` は階数、`i` は下から数えた階(0 起点)
fn unit_required(heavy: bool, n: usize, i: usize) -> f64 {
    let t: &[f64] = match (heavy, n) {
        (false, 1) => &[11.0],
        (false, 2) => &[29.0, 15.0],
        (false, _) => &[46.0, 34.0, 18.0],
        (true, 1) => &[15.0],
        (true, 2) => &[33.0, 21.0],
        (true, _) => &[50.0, 39.0, 24.0],
    };
    t[i.min(t.len() - 1)]
}

/// 壁量計算。`heavy` は重い屋根、`wind` は風圧力に対する必要壁量(cm/m²、一般地域は 50)
pub fn wall_quantity(doc: &Document, heavy: bool, wind: f64) -> Result<Vec<WallRow>, String> {
    // 耐力壁のある階(下から)
    let mut storeys: Vec<(ElementId, String, f64)> = Vec::new();
    for (id, _) in doc.query::<(&ElementId, &WallBracing)>().iter() {
        if let Some(lv) = doc.get::<Level>(*id)
            && !storeys.iter().any(|s| s.0 == lv.0)
            && let Some(z) = doc.get::<Elevation>(lv.0)
        {
            storeys.push((lv.0, name_of(doc, lv.0), z.0));
        }
    }
    storeys.sort_by(|a, b| a.2.total_cmp(&b.2));
    if storeys.is_empty() {
        return Err("耐力壁がありません(struct.bracing で壁倍率を付けてください)".into());
    }
    let n = storeys.len();
    let rooms = |lv: ElementId| -> Vec<Vec<[f64; 2]>> {
        doc.query::<(&ElementId, &RoomDef)>()
            .iter()
            .filter(|(i, _)| doc.get::<Level>(**i).is_some_and(|l| l.0 == lv))
            .map(|(_, r)| r.boundary.clone())
            .collect()
    };
    // 建物の外形(最下階の室の外接矩形)。見付面積に使う
    let ext = |lv: ElementId| {
        let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
        for p in rooms(lv).iter().flatten() {
            for k in 0..2 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
        (lo, hi)
    };
    let roof = doc
        .query::<&RoofDef>()
        .iter()
        .next()
        .map(|r| (r.kind, r.base, r.slope, r.ridge_x, r.eave));
    let top_wall = doc
        .query::<(&Kind, &WallDef)>()
        .iter()
        .filter(|(k, _)| **k == Kind::Wall)
        .map(|(_, w)| w.base + w.height)
        .fold(f64::NEG_INFINITY, f64::max);
    let mut rows = Vec::new();
    for (si, (lv, sname, z0)) in storeys.iter().enumerate() {
        let area: f64 = rooms(*lv).iter().map(|b| signed_area(b).abs()).sum();
        let (lo, hi) = ext(*lv);
        for dir in ["X", "Y"] {
            let along = usize::from(dir == "Y");
            // 向きに平行な壁(基準線の向きで判定)
            let walls: Vec<(f64, f64)> = doc
                .query::<(&ElementId, &WallDef, &WallBracing)>()
                .iter()
                .filter(|(i, w, _)| {
                    doc.get::<Level>(**i).is_some_and(|l| l.0 == *lv)
                        && ((w.end[0] - w.start[0]).abs() >= (w.end[1] - w.start[1]).abs()) == (dir == "X")
                })
                .map(|(i, w, b)| {
                    let mid = (w.start[1 - along] + w.end[1 - along]) / 2.0;
                    (mid, b.ratio * effective_length(doc, *i, w) * 100.0)
                })
                .collect();
            let existing: f64 = walls.iter().map(|x| x.1).sum();
            let unit = unit_required(heavy, n, si);
            let req_seismic = area * unit;
            // 風: 風を受ける面(向きに直交する面)の、床から 1.35 m 以上の見付面積
            let perp = (hi[along] - lo[along]).max(0.0);
            let span_dir = (hi[1 - along] - lo[1 - along]).max(0.0);
            let _ = span_dir;
            let wall_h = (top_wall - (z0 + 1.35)).max(0.0);
            let mut wind_area = perp * wall_h;
            if let Some((kind, base, slope, ridge_x, eave)) = roof {
                let (w_ridge, w_span) = if ridge_x {
                    (hi[0] - lo[0] + 2.0 * eave, hi[1] - lo[1] + 2.0 * eave)
                } else {
                    (hi[1] - lo[1] + 2.0 * eave, hi[0] - lo[0] + 2.0 * eave)
                };
                let rise = if matches!(kind, RoofKind::Flat) {
                    0.0
                } else {
                    slope * w_span / 2.0
                };
                // 風を妻面から受けるか(風の向きが棟と平行)、屋根の勾配面から受けるか
                let parallel = (dir == "X") == ridge_x;
                wind_area += if parallel { 0.5 * w_span * rise } else { w_ridge * rise };
                let _ = base;
            }
            let req_wind = wind_area * wind;
            let req = req_seismic.max(req_wind);
            // 四分割法: 外側の 1/4 ずつの側端部分の壁量充足率
            let q = (hi[along] - lo[along]) / 4.0;
            let quarter = |from: f64, to: f64| {
                let ex: f64 = walls
                    .iter()
                    .filter(|(m, _)| *m >= from - 1e-6 && *m <= to + 1e-6)
                    .map(|x| x.1)
                    .sum();
                let need = area / 4.0 * unit;
                if need > 0.0 { ex / need } else { 1.0 }
            };
            let (qa, qb) = (quarter(lo[along], lo[along] + q), quarter(hi[along] - q, hi[along]));
            let (mn, mx) = (qa.min(qb), qa.max(qb));
            let balance = if mx > 0.0 { mn / mx } else { 0.0 };
            let q_ok = (qa >= 1.0 && qb >= 1.0) || balance >= 0.5;
            rows.push(WallRow {
                storey: sname.clone(),
                dir: dir.into(),
                floor_area: area,
                existing,
                req_seismic,
                req_wind,
                ratio: if req > 0.0 { existing / req } else { f64::INFINITY },
                quarter: [mn, mx],
                balance,
                ok: existing >= req && q_ok,
            });
        }
    }
    Ok(rows)
}

/// `struct.walls`: 壁量計算を行い、結果を要素に保存する
pub fn walls(cx: &mut Exec) -> R {
    let a = cx.args().clone();
    let heavy = text(&a, "roof").as_deref() == Some("heavy");
    let wind = num(&a, "wind").unwrap_or(50.0);
    let rows = wall_quantity(cx.doc(), heavy, wind).map_err(CommandError::Failed)?;
    let ng = rows.iter().filter(|r| !r.ok).count();
    let lines: Vec<String> = rows
        .iter()
        .map(|r| {
            format!(
                "{}{}方向 存在 {:.0} / 必要 {:.0} cm(充足率 {:.2}、側端 {:.2}・{:.2}、壁率比 {:.2}){}",
                r.storey,
                r.dir,
                r.existing,
                r.req_seismic.max(r.req_wind),
                r.ratio,
                r.quarter[0],
                r.quarter[1],
                r.balance,
                if r.ok { " OK" } else { " NG" }
            )
        })
        .collect();
    let id = match cx
        .doc()
        .query::<(&ElementId, &WallQuantity)>()
        .iter()
        .map(|x| *x.0)
        .max()
    {
        Some(i) => i,
        None => cx.create(None, "壁量計算", "構造計算", None)?,
    };
    let min = rows.iter().map(|r| r.ratio).fold(f64::INFINITY, f64::min);
    cx.set(
        id,
        WallQuantity {
            rows,
            roof: if heavy { "重い屋根" } else { "軽い屋根" }.into(),
        },
    )?;
    Ok(json!({
        "message": format!("壁量計算({}、風 {wind} cm/m²): {}。NG {ng} 件", if heavy { "重い屋根" } else { "軽い屋根" }, lines.join(" / ")),
        "ng": ng, "min_ratio": min,
    }))
}

/// 集成材 E105-F300 の許容応力度(長期、N/m²)とヤング係数(Pa)。令 89 条: 長期 = 1.1 / 3 × 基準強度
const FB: f64 = 1.1 / 3.0 * 30e6;
const FS: f64 = 1.1 / 3.0 * 3.6e6;
const E_WOOD: f64 = 10.5e9;

/// `struct.timber`: 水平な木の梁を単純梁として、曲げ・せん断・たわみ(クリープ 2 倍、スパンの 1/250 以下)を検討する
pub fn beams(cx: &mut Exec) -> R {
    let a = cx.args().clone();
    let (dead_f, live_f) = (
        num(&a, "floor_dead").unwrap_or(1.0),
        num(&a, "floor_live").unwrap_or(1.8),
    );
    let (dead_r, live_r) = (num(&a, "roof_dead").unwrap_or(0.8), num(&a, "roof_live").unwrap_or(0.6));
    let doc = cx.doc();
    let z_floor = doc
        .query::<(&Kind, &Name, &Elevation)>()
        .iter()
        .filter(|(k, n, _)| **k == Kind::Level && n.0.ends_with("FL") && n.0.starts_with(['2', '3']))
        .map(|(_, _, z)| z.0)
        .fold(f64::INFINITY, f64::min);
    struct B {
        id: ElementId,
        l: Line,
        w: f64,
        h: f64,
        horiz: bool,
    }
    let all: Vec<B> = doc
        .query::<(&ElementId, &Kind, &Line)>()
        .iter()
        .filter(|(_, k, _)| **k == Kind::Beam)
        .filter_map(|(i, _, l)| {
            // 土台は基礎の上に連続して載るので、曲げ・たわみの検討の対象にしない
            if doc
                .get::<daidalos_core::components::Category>(*i)
                .is_some_and(|c| c.0 == "土台")
            {
                return None;
            }
            let p = section::lookup(&doc.get_inherited::<Section>(*i)?.0)?;
            (p.shape == Shape::Rect).then_some(B {
                id: *i,
                l: *l,
                w: p.b,
                h: p.h,
                horiz: (l.end[2] - l.start[2]).abs() < 1e-6,
            })
        })
        .collect();
    let horiz: Vec<&B> = all.iter().filter(|b| b.horiz).collect();
    if horiz.is_empty() {
        return fail("木の梁(断面 木-幅×せい)がありません");
    }
    let dir = |l: &Line| usize::from((l.end[0] - l.start[0]).abs() < (l.end[1] - l.start[1]).abs());
    let key = |v: f64| (v * 1000.0).round() as i64;
    let mut results = Vec::new();
    for b in &horiz {
        let d = dir(&b.l);
        let z = b.l.start[2];
        let perp = b.l.start[1 - d];
        let mut lines: Vec<i64> = horiz
            .iter()
            .filter(|o| dir(&o.l) == d && key(o.l.start[2]) == key(z))
            .map(|o| key(o.l.start[1 - d]))
            .collect();
        lines.sort_unstable();
        lines.dedup();
        let k = lines.iter().position(|v| *v == key(perp)).unwrap_or(0);
        let at = |i: usize| lines[i] as f64 / 1000.0;
        // 隣の梁までの距離の半分ずつ。端の梁は片側だけ(外壁・軒の荷重分に 0.455 m 見込む)
        let trib = match (k.checked_sub(1), lines.get(k + 1)) {
            (Some(p), Some(_)) => (at(k + 1) - at(p)) / 2.0,
            (Some(p), None) => (at(k) - at(p)) / 2.0 + 0.455,
            (None, Some(_)) => (at(k + 1) - at(k)) / 2.0 + 0.455,
            (None, None) => 0.455,
        };
        let floor = z_floor.is_finite() && (z - z_floor).abs() < 0.6;
        let (g, p) = if floor { (dead_f, live_f) } else { (dead_r, live_r) };
        let (bw, bh) = (b.w, b.h);
        let span = (0..3).map(|k| (b.l.end[k] - b.l.start[k]).powi(2)).sum::<f64>().sqrt();
        let w = (g + p) * 1e3 * trib + 450.0 * GRAVITY * bw * bh;
        let (zmod, area, inertia) = (bw * bh * bh / 6.0, bw * bh, bw * bh.powi(3) / 12.0);
        let m = w * span * span / 8.0;
        let q = w * span / 2.0;
        let (fb, fs) = (m / zmod, 1.5 * q / area);
        let defl = 2.0 * 5.0 * w * span.powi(4) / (384.0 * E_WOOD * inertia) * 1e3;
        let limit = span * 1e3 / 250.0;
        let (rb, rs, rd) = (fb / FB, fs / FS, defl / limit);
        let ratio = rb.max(rs).max(rd);
        results.push((
            b.id,
            TimberCheck {
                span,
                trib,
                w,
                m,
                q,
                ratio_b: rb,
                ratio_s: rs,
                defl,
                defl_limit: limit,
                ratio_d: rd,
                ratio,
                ok: ratio <= 1.0,
            },
        ));
    }
    let n = results.len();
    let ng = results.iter().filter(|r| !r.1.ok).count();
    let top = results
        .iter()
        .max_by(|a, b| a.1.ratio.total_cmp(&b.1.ratio))
        .map(|r| (r.0, r.1.ratio, r.1.span));
    let msg = match top {
        Some((id, r, l)) => format!(
            "木造梁の検討 {n} 本(集成材 E105-F300、長期、たわみ L/250 クリープ 2 倍): 最大検定比 {r:.2}({}、スパン {l:.2} m)、NG {ng} 本",
            name_of(cx.doc(), id)
        ),
        None => String::new(),
    };
    for (id, c) in results {
        cx.set(id, c)?;
    }
    Ok(json!({"message": msg, "count": n, "ng": ng, "max": top.map_or(0.0, |t| t.1)}))
}
