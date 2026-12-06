//! `fac.*` コマンドの実装。書き込みは `plugin.toml` の `permissions.write` に宣言した component だけ。

use std::sync::{Arc, Mutex};

use daidalos_command::{CommandError, Exec, Handler};
use daidalos_contrib::NativePlugin;
use daidalos_core::components::{Elevation, GridLine, Kind, Name, Transform};
use daidalos_core::{ChangeSet, Document, ElementId, Snapshot};
use daidalos_geom::Geometry;
use daidalos_job::{JobCtx, JobError, Output};
use serde_json::{Value, json};

use crate::des::{Params, simulate};
use crate::model::*;

/// 実装しているコマンド(シェルの「未実装」表示の判定に使う)
pub const COMMANDS: [&str; 5] = ["fac.place", "fac.align", "fac.flow", "fac.des", "fac.clear"];

type P = [f64; 2];
type R = Result<Value, CommandError>;

fn fail<T>(msg: impl Into<String>) -> Result<T, CommandError> {
    Err(CommandError::Failed(msg.into()))
}

pub struct Factory {
    /// 画面で選択している要素(コマンドの引数に選択はないので共有する)
    selection: Arc<Mutex<Vec<ElementId>>>,
}

impl Factory {
    pub fn new(selection: Arc<Mutex<Vec<ElementId>>>) -> Self {
        Self { selection }
    }
}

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

/// 干渉・警告の 1 件
#[derive(Clone, Debug, PartialEq)]
pub struct Issue {
    pub kind: &'static str,
    pub a: ElementId,
    pub b: Option<ElementId>,
    pub text: String,
}

fn name_of(doc: &Document, id: ElementId) -> String {
    doc.get::<Name>(id).map_or(id.to_string(), |n| n.0.clone())
}

/// 構造(柱・壁)の外接箱の底面。人の通る高さ(2 m)までにかかるものだけ
fn structures(doc: &Document) -> Vec<(ElementId, [P; 4])> {
    doc.query::<(&ElementId, &Kind, &Geometry)>()
        .iter()
        .filter(|(_, k, g)| matches!(**k, Kind::Column | Kind::Wall) && g.bounds.min[2] < 2.0)
        .map(|(i, _, g)| {
            let (a, b) = (g.bounds.min, g.bounds.max);
            (*i, [[a[0], a[1]], [b[0], a[1]], [b[0], b[1]], [a[0], b[1]]])
        })
        .collect()
}

/// 設備どうしの重なり・保守エリアの干渉・保守エリアと柱・壁の干渉(`only` を指定するとそれに関わるものだけ)
pub fn issues(doc: &Document, only: Option<ElementId>) -> Vec<Issue> {
    let eq = equipment(doc);
    let body: Vec<_> = eq.iter().map(|(_, e, t)| footprint(e, t)).collect();
    let zones: Vec<_> = eq.iter().map(|(_, e, t)| zone(e, t)).collect();
    let nm = |i: usize| name_of(doc, eq[i].0);
    let mut out = Vec::new();
    for i in 0..eq.len() {
        for j in i + 1..eq.len() {
            if only.is_some_and(|o| o != eq[i].0 && o != eq[j].0) {
                continue;
            }
            let (kind, text) = if overlap(&body[i], &body[j]) {
                ("body", format!("{} と {} が重なっています", nm(i), nm(j)))
            } else if overlap(&zones[i], &body[j]) {
                (
                    "zone-body",
                    format!("{} の保守エリアに {} が入っています", nm(i), nm(j)),
                )
            } else if overlap(&zones[j], &body[i]) {
                (
                    "zone-body",
                    format!("{} の保守エリアに {} が入っています", nm(j), nm(i)),
                )
            } else if overlap(&zones[i], &zones[j]) {
                (
                    "zone-zone",
                    format!("{} と {} の保守エリアが重なっています", nm(i), nm(j)),
                )
            } else {
                continue;
            };
            out.push(Issue {
                kind,
                a: eq[i].0,
                b: Some(eq[j].0),
                text,
            });
        }
    }
    for (s, ring) in structures(doc) {
        for i in 0..eq.len() {
            if only.is_some_and(|o| o != eq[i].0) {
                continue;
            }
            if overlap(&zones[i], &ring) {
                out.push(Issue {
                    kind: "zone-struct",
                    a: eq[i].0,
                    b: Some(s),
                    text: format!("{} の保守エリアが {} と干渉しています", nm(i), name_of(doc, s)),
                });
            }
        }
    }
    out
}

fn seg_cross(a: (P, P), b: (P, P)) -> bool {
    let (r, s) = ([a.1[0] - a.0[0], a.1[1] - a.0[1]], [b.1[0] - b.0[0], b.1[1] - b.0[1]]);
    let d = r[0] * s[1] - r[1] * s[0];
    if d.abs() < 1e-12 {
        return false;
    }
    let q = [b.0[0] - a.0[0], b.0[1] - a.0[1]];
    let (t, u) = ((q[0] * s[1] - q[1] * s[0]) / d, (q[0] * r[1] - q[1] * r[0]) / d);
    // 端点どうしの接触は交差にしない
    (1e-9..1.0 - 1e-9).contains(&t) && (1e-9..1.0 - 1e-9).contains(&u)
}

pub(crate) fn inside(p: P, poly: &[P]) -> bool {
    let mut c = false;
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
        if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0] {
            c = !c;
        }
    }
    c
}

/// 折れ線の長さ
pub fn path_length(p: &[P]) -> f64 {
    p.windows(2).map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1])).sum()
}

/// 動線の集計: 長さ、他の動線との交差の数、保守エリアと交わる設備の数
pub fn flow_stats(doc: &Document, points: &[P], skip: Option<ElementId>) -> (f64, usize, usize) {
    let segs: Vec<(P, P)> = points.windows(2).map(|w| (w[0], w[1])).collect();
    let crossings = doc
        .query::<(&ElementId, &FlowPath)>()
        .iter()
        .filter(|(i, _)| Some(**i) != skip)
        .map(|(_, f)| {
            let other: Vec<(P, P)> = f.points.windows(2).map(|w| (w[0], w[1])).collect();
            segs.iter()
                .flat_map(|s| other.iter().map(move |o| (*s, *o)))
                .filter(|(s, o)| seg_cross(*s, *o))
                .count()
        })
        .sum();
    let zones = equipment(doc)
        .iter()
        .filter(|(_, e, t)| {
            let z = zone(e, t);
            let edges: Vec<(P, P)> = (0..4).map(|i| (z[i], z[(i + 1) % 4])).collect();
            segs.iter().any(|s| edges.iter().any(|e| seg_cross(*s, *e))) || points.iter().any(|p| inside(*p, &z))
        })
        .count();
    (path_length(points), crossings, zones)
}

fn lowest_level(doc: &Document, name: Option<String>) -> Result<(ElementId, f64), CommandError> {
    let mut ls: Vec<_> = doc
        .query::<(&ElementId, &Kind, &Name, &Elevation)>()
        .iter()
        .filter(|(_, k, ..)| **k == Kind::Level)
        .map(|(i, _, n, e)| (*i, n.0.clone(), e.0))
        .collect();
    ls.sort_by(|a, b| a.2.total_cmp(&b.2));
    match name {
        Some(n) => ls
            .into_iter()
            .find(|l| l.1 == n)
            .map(|l| (l.0, l.2))
            .ok_or_else(|| CommandError::Failed(format!("レベル {n} がありません"))),
        None => ls
            .into_iter()
            .next()
            .map(|l| (l.0, l.2))
            .ok_or_else(|| CommandError::Failed("レベルがありません".into())),
    }
}

/// 向きを入れた底面の半分の寸法
fn half(size: [f64; 3], rot: f64) -> P {
    let (c, s) = (rot.cos().abs(), rot.sin().abs());
    [(size[0] * c + size[1] * s) / 2.0, (size[0] * s + size[1] * c) / 2.0]
}

fn parse_path(s: &str) -> Result<Vec<P>, CommandError> {
    s.split_whitespace()
        .map(|t| {
            let (x, y) = t.split_once(',')?;
            Some([x.parse().ok()?, y.parse().ok()?])
        })
        .collect::<Option<Vec<_>>>()
        .filter(|v| v.len() >= 2)
        .ok_or_else(|| CommandError::Failed(format!("点列 {s:?} は \"x,y x,y\" の形で 2 点以上を渡してください")))
}

fn des_params(args: &Value) -> Params {
    let d = Params::default();
    let n = |k: &str| args.get(k).and_then(Value::as_f64);
    Params {
        duration: n("duration").unwrap_or(d.duration),
        seed: n("seed").map_or(d.seed, |s| s as u64),
        interval: n("interval").unwrap_or(d.interval),
        buffer: n("buffer").map_or(d.buffer, |b| b as usize),
        speed: n("speed").unwrap_or(d.speed),
        order: args
            .get("order")
            .and_then(Value::as_str)
            .map(|s| {
                s.split(',')
                    .map(|t| t.trim().to_string())
                    .filter(|t| !t.is_empty())
                    .collect()
            })
            .unwrap_or_default(),
    }
}

/// 結果の 1 行説明(ステータス・ジョブの適用ログ用)
fn summary(doc: &Document, res: &[(ElementId, DesResult)]) -> String {
    let top = res
        .iter()
        .max_by(|a, b| a.1.util.total_cmp(&b.1.util))
        .expect("1 台以上");
    format!(
        "DES 完了: スループット {:.1} 個/h、仕掛り {:.1}、稼働率最大 {} {:.0}%(ボトルネック)",
        top.1.line_tph,
        top.1.wip,
        name_of(doc, top.0),
        top.1.util * 100.0
    )
}

impl Handler for Factory {
    fn call(&self, command: &str, cx: &mut Exec<'_>) -> R {
        match command {
            "fac.place" => self.place(cx),
            "fac.align" => self.align(cx),
            "fac.flow" => self.flow(cx),
            "fac.clear" => {
                let v = issues(cx.doc(), None);
                let n = v.len();
                Ok(json!({
                    "message": if n == 0 { "保守エリアの干渉はありません".to_string() } else { format!("保守エリアの問題 {n} 件") },
                    "issues": v.iter().map(|i| json!({"kind": i.kind, "text": i.text, "a": i.a.0, "b": i.b.map(|b| b.0)})).collect::<Vec<_>>(),
                }))
            }
            "fac.des" => {
                let res = simulate(cx.doc(), &des_params(cx.args()), &|_| true).map_err(CommandError::Failed)?;
                let msg = summary(cx.doc(), &res);
                for (id, r) in res {
                    cx.set(id, r)?;
                }
                Ok(json!(msg))
            }
            _ => Err(CommandError::NotImplemented(command.into())),
        }
    }
}

impl NativePlugin for Factory {
    /// `fac.des` はジョブで回す。進捗とキャンセルに対応し、結果は ChangeSet で返す
    fn job(&self, command: &str, snap: &Snapshot, args: &Value, cx: &JobCtx) -> Result<Output, JobError> {
        if command != "fac.des" {
            return Err(JobError::Failed(format!("{command} はジョブに対応していません")));
        }
        let p = des_params(args);
        cx.log(format!(
            "DES 開始: {:.0} s、シード {}、投入間隔 {:.0} s",
            p.duration, p.seed, p.interval
        ));
        let res = simulate(snap, &p, &|v| cx.progress(v).is_ok()).map_err(|m| {
            if cx.is_cancelled() {
                JobError::Cancelled
            } else {
                JobError::Failed(m)
            }
        })?;
        let mut cs = ChangeSet::new(&summary(snap, &res));
        for (id, r) in &res {
            cs.set(snap, *id, r).map_err(|e| JobError::Failed(e.to_string()))?;
        }
        cx.log(cs.label.clone());
        Ok(Output::ChangeSet(cs))
    }
}

impl Factory {
    fn place(&self, cx: &mut Exec) -> R {
        let Some(cid) = text(cx, "catalog") else {
            return fail("catalog が必要です");
        };
        let cat = catalog_item(&cid)
            .ok_or_else(|| CommandError::Failed(format!("カタログ {cid} がありません({})", CATALOG_IDS.join(" / "))))?;
        let size = [
            num(cx, "w").unwrap_or(cat.size[0]),
            num(cx, "d").unwrap_or(cat.size[1]),
            num(cx, "h").unwrap_or(cat.size[2]),
        ];
        let rot = num(cx, "rot").unwrap_or(0.0).to_radians();
        let hf = half(size, rot);
        let doc = cx.doc();
        // 位置を省くと、今ある設備の右に並べる
        let eq = equipment(doc);
        let mut c = match (num(cx, "x"), num(cx, "y")) {
            (Some(x), Some(y)) => [x, y],
            _ => match eq.last() {
                None => [0.0, 0.0],
                Some(l) => {
                    let right = eq
                        .iter()
                        .map(|(_, e, t)| bbox(&zone(e, t)).1[0])
                        .fold(f64::NEG_INFINITY, f64::max);
                    [right + cat.clearance.side + hf[0] + 0.5, l.2.translation[1]]
                }
            },
        };
        if cx.args().get("snap").and_then(Value::as_bool).unwrap_or(true) {
            // スナップの基準: 通り芯・柱と壁の面・他の設備の辺・保守エリアの縁
            let (mut rx, mut ry) = (Vec::new(), Vec::new());
            for g in doc.query::<&GridLine>().iter() {
                if (g.start[0] - g.end[0]).abs() < 1e-9 {
                    rx.push(g.start[0]);
                } else if (g.start[1] - g.end[1]).abs() < 1e-9 {
                    ry.push(g.start[1]);
                }
            }
            for (_, s) in structures(doc) {
                let b = bbox(&s);
                rx.extend([b.0[0], b.1[0]]);
                ry.extend([b.0[1], b.1[1]]);
            }
            for (_, e, t) in &eq {
                for ring in [footprint(e, t), zone(e, t)] {
                    let b = bbox(&ring);
                    rx.extend([b.0[0], b.1[0]]);
                    ry.extend([b.0[1], b.1[1]]);
                }
            }
            c = snap_center(c, hf, [&rx, &ry], num(cx, "tol").unwrap_or(0.3));
        }
        let (lv, z) = lowest_level(doc, text(cx, "level"))?;
        let n = eq.iter().filter(|e| e.1.catalog_id == cid).count() + 1;
        let tag = text(cx, "name").unwrap_or_else(|| format!("{} #{n}", cat.name));
        let id = cx.create(Some(Kind::Equipment), &tag, "生産設備", Some(lv))?;
        cx.set(
            id,
            Transform {
                translation: [c[0], c[1], z],
                rotation_z: rot,
            },
        )?;
        cx.set(
            id,
            Equipment {
                catalog_id: cid,
                tag: tag.clone(),
                size,
            },
        )?;
        let warns = issues(cx.doc(), Some(id));
        let mut m = format!("{tag} を配置({:.2}, {:.2})", c[0], c[1]);
        if !warns.is_empty() {
            m += &format!(
                "。警告 {} 件: {}",
                warns.len(),
                warns.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" / ")
            );
        }
        Ok(json!({ "message": m, "id": id.0, "warnings": warns.iter().map(|w| w.text.clone()).collect::<Vec<_>>() }))
    }

    fn align(&self, cx: &mut Exec) -> R {
        let sel = self.selection.lock().expect("lock").clone();
        let mut items: Vec<(ElementId, Transform, P, P)> = Vec::new();
        for id in sel {
            if let (Some(e), Some(t)) = (cx.doc().get::<Equipment>(id), cx.doc().get::<Transform>(id)) {
                let b = bbox(&footprint(e, t));
                items.push((id, *t, b.0, b.1));
            }
        }
        let mode = text(cx, "mode").unwrap_or_else(|| "left".into());
        let min_n = if mode.starts_with("distribute") { 3 } else { 2 };
        if items.len() < min_n {
            return fail(format!("設備を {min_n} 台以上選んでください"));
        }
        // 軸(0 = x、1 = y)と、移動量の求め方
        let ax = match mode.as_str() {
            "left" | "right" | "center_x" | "distribute_x" => 0,
            "top" | "bottom" | "center_y" | "distribute_y" => 1,
            m => {
                return fail(format!(
                    "mode {m} は left / right / top / bottom / center_x / center_y / distribute_x / distribute_y のどれかです"
                ));
            }
        };
        let lo = items.iter().map(|i| i.2[ax]).fold(f64::INFINITY, f64::min);
        let hi = items.iter().map(|i| i.3[ax]).fold(f64::NEG_INFINITY, f64::max);
        let mut delta: Vec<(ElementId, f64)> = Vec::new();
        match mode.as_str() {
            "left" | "bottom" => delta.extend(items.iter().map(|i| (i.0, lo - i.2[ax]))),
            "right" | "top" => delta.extend(items.iter().map(|i| (i.0, hi - i.3[ax]))),
            "center_x" | "center_y" => {
                delta.extend(items.iter().map(|i| (i.0, (lo + hi) / 2.0 - (i.2[ax] + i.3[ax]) / 2.0)))
            }
            _ => {
                // 等間隔: 両端は動かさず、すき間をそろえる
                items.sort_by(|a, b| a.2[ax].total_cmp(&b.2[ax]));
                let total: f64 = items.iter().map(|i| i.3[ax] - i.2[ax]).sum();
                let gap = (hi - lo - total) / (items.len() - 1) as f64;
                let mut at = lo;
                for i in &items {
                    delta.push((i.0, at - i.2[ax]));
                    at += i.3[ax] - i.2[ax] + gap;
                }
            }
        }
        for (id, d) in &delta {
            let mut t = *cx.doc().get::<Transform>(*id).expect("上で確認");
            t.translation[ax] += d;
            cx.set(*id, t)?;
        }
        let warns = issues(cx.doc(), None).len();
        Ok(json!(format!(
            "{} 台を整列({mode})。保守エリアの問題 {warns} 件",
            delta.len()
        )))
    }

    fn flow(&self, cx: &mut Exec) -> R {
        let Some(s) = text(cx, "points") else {
            return fail("points が必要です(\"x,y x,y ...\")");
        };
        let pts = parse_path(&s)?;
        let kind = text(cx, "kind").unwrap_or_else(|| "搬送".into());
        let (len, crossings, zones) = flow_stats(cx.doc(), &pts, None);
        let (lv, _) = lowest_level(cx.doc(), None)?;
        let n = cx.doc().query::<&FlowPath>().iter().count() + 1;
        let name = text(cx, "name").unwrap_or_else(|| format!("動線 {n}"));
        let id = cx.create(None, &name, "動線", Some(lv))?;
        cx.set(id, FlowPath { points: pts, kind })?;
        Ok(json!({
            "message": format!("{name}: 長さ {len:.1} m、動線どうしの交差 {crossings} 箇所、保守エリアとの交差 {zones} 台"),
            "id": id.0, "length": len, "crossings": crossings, "zones": zones,
        }))
    }
}
