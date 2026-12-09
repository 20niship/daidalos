//! `struct.*` コマンド。書き込みは `plugin.toml` の `permissions.write` に宣言した component だけ。

use std::sync::{Arc, Mutex};

use daidalos_command::{CommandError, Exec, Handler};
use daidalos_contrib::NativePlugin;
use daidalos_core::components::{Elevation, GridLine, Kind, Name};
use daidalos_core::{ChangeSet, Document, ElementId, Snapshot};
use daidalos_job::{JobCtx, JobError, Output};
use daidalos_testkit::{Line, Load, Section};
use serde_json::{Value, json};

use crate::check;
use crate::fem::V3;
use crate::model::*;
use crate::section;

pub const COMMANDS: [&str; 12] = [
    "struct.bracing",
    "struct.walls",
    "struct.timber",
    "struct.column",
    "struct.beam",
    "struct.brace",
    "struct.section",
    "struct.loads",
    "struct.frame",
    "struct.check",
    "struct.beamload",
    "struct.support",
];

type R = Result<Value, CommandError>;

fn fail<T>(msg: impl Into<String>) -> Result<T, CommandError> {
    Err(CommandError::Failed(msg.into()))
}

/// 画面に出す結果の選択(荷重ケースと軸組図の通り芯)。コマンド `struct.view` が変える
#[derive(Clone, Debug, PartialEq)]
pub struct View {
    pub case: usize,
    /// 軸組図を切る通り芯の名前(YB など)。X 方向の通り芯なら y = 一定の面
    pub grid: String,
    /// 軸組図の色分け: 検定比 / 変位 / M図
    pub show: String,
    /// ビューのカラーマップ設定(シェルが `ViewExt.result` から入れる。なければ既定)
    pub scale: Option<daidalos_view::ColorScale>,
    /// 3D に変形図を重ねる
    pub deform: bool,
    /// 変形図の倍率(0 = 自動)
    pub deform_scale: f64,
    /// 変形図を往復させる(アニメーション)
    pub anim: bool,
}

impl Default for View {
    fn default() -> Self {
        View {
            case: 1,
            grid: "YB".into(),
            show: "検定比".into(),
            scale: None,
            deform: false,
            deform_scale: 0.0,
            anim: false,
        }
    }
}

pub struct Struct {
    selection: Arc<Mutex<Vec<ElementId>>>,
    pub view: Arc<Mutex<View>>,
}

impl Struct {
    pub fn new(selection: Arc<Mutex<Vec<ElementId>>>, view: Arc<Mutex<View>>) -> Self {
        Self { selection, view }
    }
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

fn flag(a: &Value, k: &str) -> bool {
    a.get(k).and_then(Value::as_bool).unwrap_or(false)
}

fn levels(doc: &Document) -> Vec<(ElementId, String, f64)> {
    let mut v: Vec<_> = doc
        .query::<(&ElementId, &Kind, &Name, &Elevation)>()
        .iter()
        .filter(|(_, k, ..)| **k == Kind::Level)
        .map(|(i, _, n, e)| (*i, n.0.clone(), e.0))
        .collect();
    v.sort_by(|a, b| a.2.total_cmp(&b.2));
    v
}

fn level(doc: &Document, name: Option<String>, top: bool) -> Result<(ElementId, f64), CommandError> {
    let ls = levels(doc);
    let l = match name {
        Some(n) => ls.iter().find(|l| l.1 == n),
        None if top => ls.last(),
        None => ls.first(),
    };
    l.map(|l| (l.0, l.2))
        .ok_or_else(|| CommandError::Failed("レベルがありません(指定した名前もありません)".into()))
}

/// 通り芯の名前 → (縦の通り芯なら x、横なら y)
fn grid_coord(doc: &Document, name: &str) -> Option<(bool, f64)> {
    doc.query::<(&Kind, &Name, &GridLine)>()
        .iter()
        .find(|(k, n, _)| **k == Kind::Grid && n.0 == name)
        .map(|(_, _, g)| {
            if (g.start[0] - g.end[0]).abs() < 1e-9 {
                (true, g.start[0])
            } else {
                (false, g.start[1])
            }
        })
}

/// `X2/YB`(通り芯の交点)・`X2/YB@RFL`(レベルつき)・`x,y,z`(m)を座標にする
pub fn parse_point(doc: &Document, s: &str, default_z: f64) -> Result<V3, CommandError> {
    let (pos, lv) = s.split_once('@').map_or((s, None), |(a, b)| (a, Some(b)));
    let z = match lv {
        Some(n) => levels(doc)
            .iter()
            .find(|l| l.1 == n)
            .map(|l| l.2)
            .ok_or_else(|| CommandError::Failed(format!("レベル {n} がありません")))?,
        None => default_z,
    };
    if let Some((a, b)) = pos.split_once('/') {
        let (ga, gb) = (grid_coord(doc, a.trim()), grid_coord(doc, b.trim()));
        return match (ga, gb) {
            (Some((true, x)), Some((false, y))) | (Some((false, y)), Some((true, x))) => Ok([x, y, z]),
            _ => fail(format!("通り芯 {pos} の交点がありません(縦と横の通り芯を 1 つずつ)")),
        };
    }
    let v: Vec<f64> = pos.split(',').filter_map(|t| t.trim().parse().ok()).collect();
    match v[..] {
        [x, y] => Ok([x, y, z]),
        [x, y, z] => Ok([x, y, z]),
        _ => fail(format!(
            "点 {s:?} は \"X1/YA\"・\"X1/YA@RFL\"・\"x,y,z\" の形で渡してください"
        )),
    }
}

fn sections_ok(name: &str) -> Result<(), CommandError> {
    section::lookup(name).map(|_| ()).ok_or_else(|| {
        CommandError::Failed(format!(
            "断面 {name} を読めません(例: H-400×200・□-400×400×19・○-165.2×5.0)"
        ))
    })
}

impl Handler for Struct {
    fn call(&self, command: &str, cx: &mut Exec<'_>) -> R {
        match command {
            "struct.column" => self.column(cx),
            "struct.beam" | "struct.brace" => self.line_member(cx, command == "struct.brace"),
            "struct.section" => self.change_section(cx),
            "struct.bracing" => crate::timber::bracing(cx),
            "struct.walls" => crate::timber::walls(cx),
            "struct.timber" => crate::timber::beams(cx),
            "struct.loads" => self.loads(cx),
            "struct.beamload" => self.beam_load(cx),
            "struct.support" => self.support(cx),
            "struct.check" => {
                let res = check::run(cx.doc()).map_err(CommandError::Failed)?;
                let ng = res.iter().filter(|r| r.1.ratio > 1.0).count();
                let top = res
                    .iter()
                    .max_by(|a, b| a.1.ratio.total_cmp(&b.1.ratio))
                    .map(|r| (name_of(cx.doc(), r.0), r.1.ratio, r.1.kind.clone(), r.1.case.clone()));
                let n = res.len();
                for (id, c) in res {
                    cx.set(id, c)?;
                }
                let (name, r, kind, case) = top.unwrap_or_default();
                Ok(json!({
                    "message": format!("断面検定 {n} 本: 最大 {r:.2}({name}・{kind}・{case})、NG {ng} 本"),
                    "max": r, "ng": ng, "count": n,
                }))
            }
            "struct.view" => {
                let mut v = self.view.lock().expect("lock");
                if let Some(c) = text(cx.args(), "case") {
                    let names = case_names(cx.doc());
                    v.case = names
                        .iter()
                        .position(|n| *n == c)
                        .or_else(|| c.parse().ok().filter(|i| *i < names.len()))
                        .ok_or_else(|| CommandError::Failed(format!("荷重ケース {c} がありません")))?;
                }
                if let Some(m) = text(cx.args(), "show") {
                    if !["検定比", "変位", "M図"].contains(&m.as_str()) {
                        return fail("show は 検定比 / 変位 / M図 です");
                    }
                    v.show = m;
                }
                if let Some(b) = cx.args().get("deform").and_then(Value::as_bool) {
                    v.deform = b;
                }
                if let Some(b) = cx.args().get("anim").and_then(Value::as_bool) {
                    v.anim = b;
                }
                if let Some(x) = num(cx.args(), "deform_scale") {
                    v.deform_scale = x.max(0.0);
                }
                if let Some(g) = text(cx.args(), "grid") {
                    v.grid = g;
                }
                Ok(json!(format!(
                    "表示: {} / {} 通り",
                    case_names(cx.doc()).get(v.case).cloned().unwrap_or_default(),
                    v.grid
                )))
            }
            _ => Err(CommandError::NotImplemented(command.into())),
        }
    }
}

/// `combo`: [[G, P, K], ...](名前は自動)か [{"name", "g", "p", "k"}, ...]。`preset` はプリセット名。どれもなければ既定
fn combo_arg(a: &Value) -> Option<Combo> {
    if let Some(p) = a.get("preset").and_then(Value::as_str) {
        return preset(p);
    }
    let rows = a.get("combo")?.as_array()?;
    let mut out = Combo::new();
    for (i, row) in rows.iter().enumerate() {
        if let Some(o) = row.as_object() {
            let f = |k: &str| o.get(k).and_then(Value::as_f64).unwrap_or(0.0);
            let name = o
                .get("name")
                .and_then(Value::as_str)
                .map_or_else(|| format!("ケース{}", i + 1), String::from);
            out.push((name, [f("g"), f("p"), f("k")]));
            continue;
        }
        let v: Vec<f64> = row.as_array()?.iter().filter_map(Value::as_f64).collect();
        let [g, p, k] = v[..] else { return None };
        let name = if k == 0.0 { "長期" } else { "短期" };
        out.push((format!("{name} {g}G+{p}P{k:+}K"), [g, p, k]));
    }
    (!out.is_empty()).then_some(out)
}

fn seismic_args(a: &Value) -> Seismic {
    let d = Seismic::default();
    Seismic {
        z: num(a, "z").unwrap_or(d.z),
        tc: num(a, "tc").unwrap_or(d.tc),
        c0: num(a, "c0").unwrap_or(d.c0),
        combo: combo_arg(a).unwrap_or(d.combo),
    }
}

/// 骨組解析の結果を ChangeSet にする。`(説明, ChangeSet)`
pub fn frame_changes(doc: &Document, args: &Value, progress: &dyn Fn(f32)) -> Result<(String, ChangeSet), String> {
    let fr = build(doc, flag(args, "pin_base"))?;
    progress(0.1);
    let seismic = seismic_args(args);
    let (out, stories) = analyze(&fr, &seismic)?;
    progress(0.8);
    let mut cs = ChangeSet::new("骨組解析");
    for (mi, m) in fr.mem.iter().enumerate() {
        let cases = out
            .iter()
            .zip(&seismic.combo)
            .map(|(o, (name, _))| CaseRes {
                name: name.clone(),
                f: o.members[mi].f.to_vec(),
                u: o.members[mi].u.to_vec(),
            })
            .collect();
        cs.set(doc, m.id, &MemberResult { cases }).map_err(|e| e.to_string())?;
    }
    let q = stories.first().map_or(0.0, |s| s.q);
    let w = stories.first().map_or(0.0, |s| s.w);
    let ci = stories.first().map_or(0.0, |s| s.ci);
    let msg = format!(
        "骨組解析: {} 部材・{} 節点・{} ケース。地震力 Ci={ci:.3}、ΣW={:.0} kN、ベースシア {:.0} kN",
        fr.mem.len(),
        fr.model.nodes.len(),
        seismic.combo.len(),
        w / 1e3,
        q / 1e3
    );
    cs.label = msg.clone();
    Ok((msg, cs))
}

impl NativePlugin for Struct {
    fn job(&self, command: &str, snap: &Snapshot, args: &Value, cx: &JobCtx) -> Result<Output, JobError> {
        if command != "struct.frame" {
            return Err(JobError::Failed(format!("{command} はジョブに対応していません")));
        }
        let (msg, cs) = frame_changes(snap, args, &|v| {
            let _ = cx.progress(v);
        })
        .map_err(JobError::Failed)?;
        cx.log(msg);
        Ok(Output::ChangeSet(cs))
    }
}

impl Struct {
    fn column(&self, cx: &mut Exec) -> R {
        let a = cx.args().clone();
        let doc = cx.doc();
        let Some(at) = text(&a, "at") else {
            return fail("at(通り芯の交点。例: X2/YB)が必要です");
        };
        let (lo, z0) = level(doc, text(&a, "base"), false)?;
        let (_, z1) = level(doc, text(&a, "top"), true)?;
        // 小屋束など、レベルに載らない高さは z0・z1(m)で渡す
        let (z0, z1) = (num(&a, "z0").unwrap_or(z0), num(&a, "z1").unwrap_or(z1));
        if z1 <= z0 {
            return fail("柱の上端が下端より低いです(base・top のレベルを確かめてください)");
        }
        let p = parse_point(doc, &at, z0)?;
        let sec = text(&a, "section").unwrap_or_else(|| "□-400×400×19".into());
        sections_ok(&sec)?;
        let name = text(&a, "name").unwrap_or_else(|| format!("柱 {}", at.replace('/', "-")));
        let id = cx.create(
            Some(Kind::Column),
            &name,
            &text(&a, "category").unwrap_or_else(|| "構造柱".into()),
            Some(lo),
        )?;
        cx.set(
            id,
            Line {
                start: [p[0], p[1], z0],
                end: [p[0], p[1], z1],
            },
        )?;
        cx.set(id, Section(sec.clone()))?;
        if let Some(m) = text(&a, "material") {
            cx.set(id, Material(m))?;
        }
        cx.set(
            id,
            EndCond {
                i: flag(&a, "pin_i"),
                j: flag(&a, "pin_j"),
            },
        )?;
        Ok(json!({"message": format!("{name} を配置({sec}、{z0:.1}→{z1:.1} m)"), "id": id.0}))
    }

    fn line_member(&self, cx: &mut Exec, brace: bool) -> R {
        let a = cx.args().clone();
        let doc = cx.doc();
        let (Some(f), Some(t)) = (text(&a, "start"), text(&a, "end")) else {
            return fail("start と end(通り芯の交点。例: X1/YB と X2/YB)が必要です");
        };
        let (lv, z) = level(doc, text(&a, "level"), true)?;
        let (p0, p1) = (parse_point(doc, &f, z)?, parse_point(doc, &t, z)?);
        if (0..3).map(|k| (p1[k] - p0[k]).powi(2)).sum::<f64>() < 1e-8 {
            return fail("始点と終点が同じです");
        }
        let sec = text(&a, "section").unwrap_or_else(|| if brace { "○-165.2×5.0" } else { "H-400×200" }.into());
        sections_ok(&sec)?;
        let (kind, label, cat) = if brace {
            (Kind::Brace, "ブレース", "ブレース")
        } else {
            (Kind::Beam, "大梁", "構造フレーム")
        };
        let name =
            text(&a, "name").unwrap_or_else(|| format!("{label} {}-{}", f.replace('/', "-"), t.replace('/', "-")));
        let id = cx.create(
            Some(kind),
            &name,
            &text(&a, "category").unwrap_or_else(|| cat.into()),
            Some(lv),
        )?;
        cx.set(id, Line { start: p0, end: p1 })?;
        cx.set(id, Section(sec.clone()))?;
        if let Some(m) = text(&a, "material") {
            cx.set(id, Material(m))?;
        }
        cx.set(
            id,
            EndCond {
                i: flag(&a, "pin_i"),
                j: flag(&a, "pin_j"),
            },
        )?;
        Ok(json!({"message": format!("{name} を配置({sec})"), "id": id.0}))
    }

    fn selected(&self, cx: &Exec, kinds: &[Kind]) -> Vec<ElementId> {
        self.selection
            .lock()
            .expect("lock")
            .iter()
            .copied()
            .filter(|i| cx.doc().get::<Kind>(*i).is_some_and(|k| kinds.contains(k)))
            .collect()
    }

    fn change_section(&self, cx: &mut Exec) -> R {
        let to = text(cx.args(), "section");
        if let Some(s) = &to {
            sections_ok(s)?;
        }
        let ids = self.selected(cx, &[Kind::Beam, Kind::Column, Kind::Brace]);
        if ids.is_empty() {
            return fail("柱・梁・ブレースを選んでください");
        }
        let cand = section::beam_candidates();
        let mut msg = Vec::new();
        for id in ids {
            let cur = cx
                .doc()
                .get_inherited::<Section>(id)
                .map(|s| s.0.clone())
                .unwrap_or_default();
            let new = match &to {
                Some(s) => s.clone(),
                None => {
                    let mut by_w: Vec<_> = cand.iter().collect();
                    by_w.sort_by(|a, b| a.w.total_cmp(&b.w));
                    let i = by_w.iter().position(|p| p.name == cur).unwrap_or(0);
                    by_w[i.saturating_sub(1)].name.clone()
                }
            };
            msg.push(format!("{cur} → {new}"));
            cx.set(id, Section(new))?;
        }
        Ok(json!(format!("断面を変更: {}", msg.join(", "))))
    }

    /// 床の荷重(kN/m²)を、隣り合う平行な梁の間隔の半分(負担幅)で梁に配る。クレーン荷重は選択した梁に足す
    /// クリックした点(x0, y0)に一番近い部材と、近い側の端(0 = 始端, 1 = 終端)。2 m 以内
    fn nearest(&self, cx: &Exec, kinds: &[Kind]) -> Option<(ElementId, Line, usize)> {
        let (x, y) = (num(cx.args(), "x0")?, num(cx.args(), "y0")?);
        cx.doc()
            .query::<(&ElementId, &Kind, &Line)>()
            .iter()
            .filter(|(_, k, _)| kinds.contains(k))
            .map(|(i, _, l)| {
                let (a, b) = ([l.start[0], l.start[1]], [l.end[0], l.end[1]]);
                let d = [b[0] - a[0], b[1] - a[1]];
                let len2 = (d[0] * d[0] + d[1] * d[1]).max(1e-12);
                let t = (((x - a[0]) * d[0] + (y - a[1]) * d[1]) / len2).clamp(0.0, 1.0);
                let dist = (a[0] + d[0] * t - x).hypot(a[1] + d[1] * t - y);
                (dist, *i, *l, usize::from(t > 0.5))
            })
            .filter(|c| c.0 < 2.0)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|c| (c.1, c.2, c.3))
    }

    /// 荷重の配置(平面でクリックした梁に線荷重 kN/m を足す)
    fn beam_load(&self, cx: &mut Exec) -> R {
        let Some((id, ..)) = self.nearest(cx, &[Kind::Beam]) else {
            return fail("クリックした点の近く(2 m 以内)に梁がありません");
        };
        let w = num(cx.args(), "load").unwrap_or(10.0) * 1e3;
        let kind = text(cx.args(), "kind").unwrap_or_else(|| "固定".into());
        let mut b = cx.doc().get::<BeamLoad>(id).copied().unwrap_or_default();
        match kind.as_str() {
            "固定" => b.dead += w,
            "積載" => b.live += w,
            "クレーン" => b.crane += w,
            _ => return fail("kind は 固定 / 積載 / クレーン です"),
        }
        cx.set(id, Load(b.dead + b.live + b.crane))?;
        cx.set(id, b)?;
        Ok(json!(format!(
            "{} に {kind}荷重 {:.1} kN/m を配置",
            name_of(cx.doc(), id),
            w / 1e3
        )))
    }

    /// 境界条件の配置(クリックした梁・柱の近い側の端を、剛接合 / ピンにする)
    fn support(&self, cx: &mut Exec) -> R {
        let Some((id, _, end)) = self.nearest(cx, &[Kind::Beam, Kind::Column, Kind::Brace]) else {
            return fail("クリックした点の近く(2 m 以内)に部材がありません");
        };
        let pin = text(cx.args(), "cond").as_deref() != Some("剛");
        let mut e = cx.doc().get::<EndCond>(id).copied().unwrap_or_default();
        if end == 0 {
            e.i = pin;
        } else {
            e.j = pin;
        }
        cx.set(id, e)?;
        Ok(json!(format!(
            "{} の{}を{}にしました",
            name_of(cx.doc(), id),
            if end == 0 { "始端" } else { "終端" },
            if pin { "ピン" } else { "剛接合" }
        )))
    }

    fn loads(&self, cx: &mut Exec) -> R {
        let a = cx.args().clone();
        let (dead, live) = (num(&a, "dead").unwrap_or(0.6), num(&a, "live").unwrap_or(0.4));
        let crane = num(&a, "crane").unwrap_or(0.0);
        let sel = self.selected(cx, &[Kind::Beam]);
        let doc = cx.doc();
        let beams: Vec<(ElementId, Line)> = doc
            .query::<(&ElementId, &Kind, &Line)>()
            .iter()
            .filter(|(_, k, l)| **k == Kind::Beam && (l.start[2] - l.end[2]).abs() < 1e-6)
            .map(|(i, _, l)| (*i, *l))
            .collect();
        // 梁の向き(0 = X 方向・1 = Y 方向)と、高さ・直交座標ごとのグループ
        let dir = |l: &Line| usize::from((l.end[0] - l.start[0]).abs() < (l.end[1] - l.start[1]).abs());
        let key = |v: f64| (v * 1000.0).round() as i64;
        let mut updates = Vec::new();
        for (id, l) in &beams {
            let d = dir(l);
            let perp = l.start[1 - d];
            let mut lines: Vec<i64> = beams
                .iter()
                .filter(|(_, o)| dir(o) == d && key(o.start[2]) == key(l.start[2]))
                .map(|(_, o)| key(o.start[1 - d]))
                .collect();
            lines.sort_unstable();
            lines.dedup();
            let k = lines.iter().position(|v| *v == key(perp)).unwrap_or(0);
            let at = |i: usize| lines[i] as f64 / 1000.0;
            let width = match (k.checked_sub(1), lines.get(k + 1)) {
                (Some(p), Some(_)) => (at(k + 1) - at(p)) / 2.0,
                (Some(p), None) => (at(k) - at(p)) / 2.0,
                (None, Some(_)) => (at(k + 1) - at(k)) / 2.0,
                (None, None) => 0.0,
            };
            // 2 方向のスラブとして、X・Y 方向の梁に半分ずつ配る
            let share = 0.5;
            let old = doc.get::<BeamLoad>(*id).copied().unwrap_or_default();
            let c = if sel.contains(id) { crane * 1e3 } else { old.crane };
            updates.push((
                *id,
                BeamLoad {
                    dead: dead * 1e3 * width * share,
                    live: live * 1e3 * width * share,
                    crane: c,
                },
            ));
        }
        let n = updates.len();
        let total: f64 = updates
            .iter()
            .zip(&beams)
            .map(|((_, b), (_, l))| {
                (b.dead + b.live + b.crane) * (0..3).map(|k| (l.end[k] - l.start[k]).powi(2)).sum::<f64>().sqrt()
            })
            .sum();
        for (id, b) in updates {
            cx.set(id, Load(b.dead + b.live + b.crane))?;
            cx.set(id, b)?;
        }
        Ok(json!(format!(
            "荷重を {n} 本の梁に配布(固定 {dead} + 積載 {live} kN/m²、クレーン {crane} kN/m を選択した梁に)。合計 {:.0} kN",
            total / 1e3
        )))
    }
}

/// 通り芯の交点の候補(`X1/YA` の形。縦の通り芯 × 横の通り芯)
pub fn grid_refs(doc: &Document) -> Vec<String> {
    let mut v = Vec::new();
    let mut h = Vec::new();
    let mut names: Vec<_> = doc
        .query::<(&Kind, &Name, &GridLine)>()
        .iter()
        .filter(|(k, ..)| **k == Kind::Grid)
        .map(|(_, n, g)| (n.0.clone(), (g.start[0] - g.end[0]).abs() < 1e-9))
        .collect();
    names.sort();
    for (n, vert) in names {
        if vert { v.push(n) } else { h.push(n) }
    }
    v.iter()
        .flat_map(|a| h.iter().map(move |b| format!("{a}/{b}")))
        .collect()
}
