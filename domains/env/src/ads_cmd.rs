//! ADS 風コマンド: 与条件(`env.lot.*`)、建物ブロック(`env.block.*`)、天空率(`env.skyrate`・`env.skymap`)。

use daidalos_command::{CommandError, Exec};
use daidalos_core::ElementId;
use serde_json::{Value, json};

use crate::ads::{self, Block, EdgeKind, Lot, Trace};
use crate::shadow::P2;

type R = Result<Value, CommandError>;

fn fail<T>(msg: impl Into<String>) -> Result<T, CommandError> {
    Err(CommandError::Failed(msg.into()))
}

/// 数(数値でも、表のセルの文字列でも受ける)
fn num(cx: &Exec, k: &str) -> Option<f64> {
    match cx.args().get(k)? {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

fn text(cx: &Exec, k: &str) -> Option<String> {
    cx.args()
        .get(k)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(String::from)
}

/// ✔ 列: 数・真偽・「✔/○/はい」を真に、「✖/×/いいえ/0」を偽にする
fn flag(v: &Value) -> Option<bool> {
    match v {
        Value::Bool(b) => Some(*b),
        Value::Number(n) => Some(n.as_f64()? != 0.0),
        Value::String(s) => match s.trim() {
            "✔" | "○" | "はい" | "1" | "true" | "yes" => Some(true),
            "" | "✖" | "×" | "いいえ" | "0" | "false" | "no" | "-" => Some(false),
            _ => None,
        },
        _ => None,
    }
}

fn index(cx: &Exec, k: &str, n: usize) -> Result<usize, CommandError> {
    match num(cx, k) {
        Some(v) if v >= 1.0 && (v as usize) <= n => Ok(v as usize - 1),
        _ => fail(format!("{k} は 1〜{n} の番号で指定してください")),
    }
}

fn the_lot(cx: &Exec) -> Result<(ElementId, Lot), CommandError> {
    ads::lot(cx.doc())
        .ok_or_else(|| CommandError::Failed("敷地がありません(与条件 → 敷地入力で境界をクリックしてください)".into()))
}

fn view(msg: String) -> R {
    Ok(json!({"message": msg, "view": "env:ads"}))
}

pub fn call(command: &str, cx: &mut Exec<'_>) -> R {
    match command {
        "env.lot.point" => {
            let (Some(x0), Some(y0), Some(x1), Some(y1)) = (num(cx, "x0"), num(cx, "y0"), num(cx, "x1"), num(cx, "y1"))
            else {
                return fail("x0, y0, x1, y1(敷地の辺の両端 m)が必要です");
            };
            let (id, mut l) = match ads::lot(cx.doc()) {
                Some(x) => x,
                None => (cx.create(None, "与条件", "敷地", None)?, Lot::default()),
            };
            ads::push_edge(&mut l, [x0, y0], [x1, y1]);
            let n = l.boundary.len();
            cx.set(id, l)?;
            view(format!("敷地: 頂点 {n} 点(続けてクリック。Esc で終了。閉じるのは自動)"))
        }
        "env.lot.clear" => {
            if let Some((id, _)) = ads::lot(cx.doc()) {
                cx.despawn(id)?;
            }
            let t: Vec<ElementId> = cx.doc().query::<(&ElementId, &Trace)>().iter().map(|x| *x.0).collect();
            for id in t {
                cx.despawn(id)?;
            }
            view("敷地と下図を消しました".into())
        }
        "env.lot.set" => {
            let (id, mut l) = match ads::lot(cx.doc()) {
                Some(x) => x,
                None => (cx.create(None, "与条件", "敷地", None)?, Lot::default()),
            };
            // 表のセル編集は field / value の形で来る
            let mut kv: Vec<(String, Value)> = cx
                .args()
                .as_object()
                .map(|o| {
                    o.iter()
                        .filter(|(k, _)| *k != "field" && *k != "value")
                        .map(|(k, v)| (k.clone(), v.clone()))
                        .collect()
                })
                .unwrap_or_default();
            if let (Some(f), Some(v)) = (text(cx, "field"), cx.args().get("value")) {
                kv.push((f, v.clone()));
            }
            let n = |v: &Value| match v {
                Value::Number(n) => n.as_f64(),
                Value::String(s) => s.trim().parse().ok(),
                _ => None,
            };
            let s = |v: &Value| v.as_str().unwrap_or_default().trim().to_string();
            for (k, v) in kv {
                let bad = || CommandError::Failed(format!("{k} の値 {v} は使えません"));
                match k.as_str() {
                    "north" => l.north = n(&v).ok_or_else(bad)?,
                    "ground" => l.ground = n(&v).ok_or_else(bad)?,
                    "lat" => l.lat = n(&v).ok_or_else(bad)?,
                    "lon" => l.lon = n(&v).ok_or_else(bad)?,
                    "zone" => l.zone = s(&v),
                    "method" => {
                        l.method = ads::Method::parse(&s(&v))
                            .ok_or_else(|| CommandError::Failed("取扱方式は JCBA方式・東京方式".into()))?
                    }
                    "decl" => l.sun.decl_deg = n(&v).ok_or_else(bad)?,
                    "time_method" => l.sun.standard_time = s(&v).contains("標準") || s(&v) == "standard",
                    "t0" => l.sun.t0 = n(&v).ok_or_else(bad)?,
                    "t1" => l.sun.t1 = n(&v).ok_or_else(bad)?,
                    "district" => l.district = s(&v),
                    "city" => {
                        let c = ads::CITIES.iter().find(|c| c.0 == s(&v)).ok_or_else(bad)?;
                        (l.city, l.lat, l.lon) = (c.0.into(), c.1, c.2);
                    }
                    "boundary" => {
                        let pts: Vec<P2> = s(&v)
                            .split(';')
                            .filter_map(|t| {
                                let n: Vec<f64> = t.split(',').filter_map(|x| x.trim().parse().ok()).collect();
                                (n.len() == 2).then(|| [n[0], n[1]])
                            })
                            .collect();
                        if pts.len() < 3 {
                            return fail("boundary は \"x,y;x,y;…\"(3 点以上)で渡してください");
                        }
                        l.edges = pts.iter().map(|_| ads::Edge::default()).collect();
                        l.boundary = pts;
                    }
                    _ => {}
                }
            }
            if !(-90.0..=90.0).contains(&l.lat) || !(-180.0..=180.0).contains(&l.lon) {
                return fail("緯度は ±90°、経度は ±180° の範囲です");
            }
            if !(-24.0..=24.0).contains(&l.sun.decl_deg)
                || !(l.sun.t0 >= 0.0 && l.sun.t0 < l.sun.t1 && l.sun.t1 <= 24.0)
            {
                return fail("赤緯は ±24°、計算時間は 0 ≦ 開始 < 終了 ≦ 24 時の範囲です");
            }
            let msg = format!(
                "与条件を更新: {} ・ 真北 {:.1}° ・ 地盤面 {:.2} m",
                l.zone, l.north, l.ground
            );
            cx.set(id, l)?;
            view(msg)
        }
        "env.lot.edge" => {
            let (id, mut l) = the_lot(cx)?;
            let i = index(cx, "edge", l.edges.len())?;
            let e = &mut l.edges[i];
            // 表のセル編集は field / value の形でも来る
            if let (Some(f), Some(v)) = (text(cx, "field"), cx.args().get("value")) {
                let w = v.as_f64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()));
                match (f.as_str(), w) {
                    ("kind", _) => {
                        e.kind = v
                            .as_str()
                            .and_then(EdgeKind::parse)
                            .ok_or_else(|| CommandError::Failed("種別は 道路・隣地・隅切".into()))?
                    }
                    ("width", Some(w)) => e.width = w,
                    ("height", Some(w)) => e.height = w,
                    _ => return fail(format!("{f} は直せません")),
                }
            }
            if let Some(k) = text(cx, "kind") {
                e.kind = EdgeKind::parse(&k).ok_or_else(|| CommandError::Failed("種別は 道路・隣地・隅切".into()))?;
            }
            if let Some(w) = num(cx, "width") {
                e.width = w.max(0.0);
            }
            if let Some(h) = num(cx, "height") {
                e.height = h;
            }
            if e.kind == EdgeKind::Road && e.width <= 0.0 {
                // 幅員がないと道路にならないので既定の 6 m
                e.width = 6.0;
            }
            let msg = format!(
                "境界線 {}: {} 幅員 {:.1} m 高さ {:.1} m",
                i + 1,
                e.kind.label(),
                e.width,
                e.height
            );
            cx.set(id, l)?;
            view(msg)
        }
        "env.lot.divide" => {
            let (id, mut l) = the_lot(cx)?;
            if let Some(i) = num(cx, "delete") {
                let i = (i as usize).saturating_sub(1);
                if i >= l.dividers.len() {
                    return fail("その番号の分割線がありません");
                }
                l.dividers.remove(i);
            } else {
                let (Some(x0), Some(y0), Some(x1), Some(y1)) =
                    (num(cx, "x0"), num(cx, "y0"), num(cx, "x1"), num(cx, "y1"))
                else {
                    return fail("x0, y0, x1, y1(分割線が通る 2 点 m)か delete(消す分割線の番号)が必要です");
                };
                if (x1 - x0).hypot(y1 - y0) < 0.01 {
                    return fail("2 点が近すぎます");
                }
                if l.dividers.len() >= 20 {
                    return fail("分割線は 20 本までです");
                }
                l.dividers.push([[x0, y0], [x1, y1]]);
            }
            let (nd, nr) = (l.dividers.len(), ads::zone_regions(&l).len());
            cx.set(id, l)?;
            view(format!("分割線 {nd} 本 → 領域 {nr}(領域の表で用途地域と地盤面を設定)"))
        }
        "env.lot.region" => {
            let (id, mut l) = the_lot(cx)?;
            let i = index(cx, "region", ads::zone_regions(&l).len())?;
            let (mut zone, mut ground) = (text(cx, "zone"), num(cx, "ground"));
            if let (Some(f), Some(v)) = (text(cx, "field"), cx.args().get("value")) {
                match f.as_str() {
                    "zone" => zone = v.as_str().map(String::from),
                    "ground" => ground = v.as_f64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok())),
                    _ => return fail(format!("{f} は直せません")),
                }
            }
            if zone.is_none() && ground.is_none() {
                return fail("zone(用途地域)か ground(地盤面高 m)が必要です");
            }
            ads::set_region(&mut l, i, zone, ground);
            let (z, g) = ads::attr_at(&l, {
                let c = &ads::zone_regions(&l)[i];
                [
                    c.iter().map(|p| p[0]).sum::<f64>() / c.len() as f64,
                    c.iter().map(|p| p[1]).sum::<f64>() / c.len() as f64,
                ]
            });
            cx.set(id, l)?;
            view(format!("領域 {}: {z}・地盤面 {g:.2} m", i + 1))
        }
        "env.ads.book" => crate::ads_book::call(cx),
        "env.lot.chamfer" => {
            let (id, mut l) = the_lot(cx)?;
            let c = num(cx, "length").unwrap_or(2.0);
            // 指定がなければ、両隣が道路の角すべて(後ろの頂点から切ると番号がずれない)
            let vs = match num(cx, "vertex") {
                Some(v) => vec![(v as usize).saturating_sub(1)],
                None => ads::road_corners(&l).into_iter().rev().collect(),
            };
            let n = vs.into_iter().filter(|v| ads::chamfer(&mut l, *v, c)).count();
            if n == 0 {
                return fail("隅切できる角がありません(道路が 2 辺続く角か vertex を指定。length が辺より短いこと)");
            }
            let a = ads::lot_area(&l);
            cx.set(id, l)?;
            view(format!("{n} か所を隅切(各 {c:.2} m)。みなし敷地の面積 {a:.2} m²"))
        }
        "env.lot.dxf" => {
            let Some(path) = text(cx, "path") else {
                return fail("path(DXF ファイル)が必要です");
            };
            let unit = num(cx, "unit").unwrap_or(1.0);
            let bytes = std::fs::read(&path).map_err(|e| CommandError::Failed(format!("{path}: {e}")))?;
            let cad = daidalos_io::cad::read_dxf(bytes).map_err(CommandError::Failed)?;
            let (d, _) = daidalos_io::cad::drawing_from_cad(&cad);
            let old: Vec<ElementId> = cx.doc().query::<(&ElementId, &Trace)>().iter().map(|x| *x.0).collect();
            for id in old {
                cx.despawn(id)?;
            }
            let mut n = 0;
            for it in &d.items {
                if let daidalos_view::Shape::Line { a, b, .. } = &it.shape {
                    if n >= 5000 {
                        break;
                    }
                    let id = cx.create(None, "下図", "下図", None)?;
                    cx.set(
                        id,
                        Trace {
                            start: [a[0] * unit, a[1] * unit],
                            end: [b[0] * unit, b[1] * unit],
                        },
                    )?;
                    n += 1;
                }
            }
            view(format!(
                "DXF の線分 {n} 本を下図にしました(端点にスナップしてクリックで敷地を入力できます)"
            ))
        }
        "env.block.rect" => {
            let (Some(x0), Some(y0), Some(x1), Some(y1)) = (num(cx, "x0"), num(cx, "y0"), num(cx, "x1"), num(cx, "y1"))
            else {
                return fail("x0, y0, x1, y1(矩形の対角 m)が必要です");
            };
            let (lo, hi) = ([x0.min(x1), y0.min(y1)], [x0.max(x1), y0.max(y1)]);
            if hi[0] - lo[0] < 0.01 || hi[1] - lo[1] < 0.01 {
                return fail("矩形が小さすぎます");
            }
            let poly = vec![lo, [hi[0], lo[1]], hi, [lo[0], hi[1]]];
            let b = Block::new(
                poly,
                num(cx, "floors").unwrap_or(3.0) as u32,
                num(cx, "floor_h").unwrap_or(3.0),
                num(cx, "top").unwrap_or(0.0),
            );
            let msg = format!(
                "ブロック: {:.1} m × {:.1} m・高さ {:.1} m",
                hi[0] - lo[0],
                hi[1] - lo[1],
                b.eave()
            );
            let id = cx.create(None, "ブロック", "建物ブロック", None)?;
            cx.set(id, b)?;
            view(msg)
        }
        "env.block.set" => {
            let bs = ads::blocks(cx.doc());
            let i = index(cx, "block", bs.len())?;
            let (id, mut b) = bs[i].clone();
            let mut kv: Vec<(String, Value)> = cx
                .args()
                .as_object()
                .map(|o| {
                    o.iter()
                        .filter(|(k, _)| !matches!(k.as_str(), "block" | "field" | "value"))
                        .map(|(k, v)| (k.clone(), v.clone()))
                        .collect()
                })
                .unwrap_or_default();
            if let (Some(f), Some(v)) = (text(cx, "field"), cx.args().get("value")) {
                kv.push((f, v.clone()));
            }
            for (k, v) in kv {
                let n = v.as_f64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()));
                let bad = || CommandError::Failed(format!("{k} の値 {v} は使えません"));
                match k.as_str() {
                    "floors" => b.floors = n.ok_or_else(bad)?.max(0.0) as u32,
                    "floor_h" => b.floor_h = n.ok_or_else(bad)?.max(0.0),
                    "top" => b.top = n.ok_or_else(bad)?.max(0.0),
                    "base" => b.base = n.ok_or_else(bad)?,
                    "roof_slope" => b.roof_slope = n.ok_or_else(bad)?,
                    "roof_dir" => b.roof_dir = n.ok_or_else(bad)?,
                    "slant" => b.slant = flag(&v).ok_or_else(bad)?,
                    "shade" => b.shade = flag(&v).ok_or_else(bad)?,
                    "kind" => b.hollow = v.as_str().is_some_and(|s| s.contains("中空") || s == "hollow"),
                    _ => {}
                }
            }
            let msg = format!(
                "ブロック {}: 高さ {:.1} m(斜線 {}・日影 {})",
                i + 1,
                b.height(),
                b.slant,
                b.shade
            );
            cx.set(id, b)?;
            view(msg)
        }
        "env.block.delete" => {
            let bs = ads::blocks(cx.doc());
            let i = index(cx, "block", bs.len())?;
            cx.despawn(bs[i].0)?;
            view(format!("ブロック {} を削除しました", i + 1))
        }
        "env.skyrate" => {
            let Some((_, rows)) = ads::sky_all(cx.doc()) else {
                return fail("道路の算定領域がありません(境界線条件で道路(幅員)か隣地を設定してください)");
            };
            let bad = rows.iter().filter(|r| !r.ok()).count();
            let min = rows.iter().map(|r| r.diff().min(r.diff2())).fold(f64::MAX, f64::min);
            let by = |k: &str| rows.iter().filter(|r| r.kind == k).count();
            Ok(
                json!({"message": format!("天空率 {} 点(道路 {}・隣地 {}・北側 {}): {}(最小の差 {:+.2} %)", rows.len(), by("道路"), by("隣地"), by("北側"), if bad == 0 { "すべて適合".to_string() } else { format!("{bad} 点が不適合") }, min * 100.0),
                "view": "env:skyrate", "points": rows.len(), "ng": bad, "min_diff": min, "ok": bad == 0}),
            )
        }
        _ => Err(CommandError::NotImplemented(command.into())),
    }
}
