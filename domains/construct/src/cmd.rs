//! `con.*` コマンドの実装。書き込みは `plugin.toml` の `permissions.write` に宣言した component だけ。

use std::sync::{Arc, Mutex};

use daidalos_command::{CommandError, Exec, Handler};
use daidalos_contrib::NativePlugin;
use daidalos_core::components::{Kind, Name};
use daidalos_core::{Document, ElementId};
use daidalos_geom::Geometry;
use daidalos_geom::bvh::Bvh;
use daidalos_testkit::{Line, Mass, Weight};
use serde_json::{Value, json};

use crate::{Clash, Crane, Phase, Schedule, date};

/// 実装しているコマンド(シェルの「未実装」表示の判定に使う)
pub const COMMANDS: [&str; 5] = ["con.4d", "con.play", "con.clash", "con.qty", "con.crane"];

type R = Result<Value, CommandError>;

fn fail<T>(msg: impl Into<String>) -> Result<T, CommandError> {
    Err(CommandError::Failed(msg.into()))
}

pub struct Construct {
    selection: Arc<Mutex<Vec<ElementId>>>,
}

impl Construct {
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

fn kind_name(k: Kind) -> String {
    format!("{k:?}")
}

fn name_of(doc: &Document, id: ElementId) -> String {
    doc.get::<Name>(id).map_or(id.to_string(), |n| n.0.clone())
}

/// `*` だけのワイルドカード
fn glob(pat: &str, s: &str) -> bool {
    let parts: Vec<&str> = pat.split('*').collect();
    if parts.len() == 1 {
        return pat == s;
    }
    let (first, last) = (parts[0], parts[parts.len() - 1]);
    if !s.starts_with(first) || !s.ends_with(last) || s.len() < first.len() + last.len() {
        return false;
    }
    let mut rest = &s[first.len()..s.len() - last.len()];
    for p in &parts[1..parts.len() - 1] {
        match rest.find(p) {
            Some(i) => rest = &rest[i + p.len()..],
            None => return false,
        }
    }
    true
}

/// ルール(`Kind` か `Kind:glob`、`|` 区切り)に合うか
fn matches(rule: &str, kind: Kind, name: &str) -> bool {
    rule.split('|').any(|r| {
        let (k, pat) = r.trim().split_once(':').unwrap_or((r.trim(), "*"));
        k == kind_name(kind) && glob(pat.trim(), name)
    })
}

/// 工程表のタスクを一覧(ID 順)
pub fn tasks(doc: &Document) -> Vec<(ElementId, String, Schedule)> {
    let mut v: Vec<_> = doc
        .query::<(&ElementId, &Schedule)>()
        .iter()
        .map(|(i, s)| (*i, name_of(doc, *i), s.clone()))
        .collect();
    v.sort_by_key(|x| x.0);
    v
}

/// 4D 再生の状態
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Play {
    /// 未施工(非表示にする)
    pub hidden: Vec<ElementId>,
    /// 施工中(色を付ける)
    pub active: Vec<ElementId>,
    pub done: usize,
    pub total: usize,
}

pub fn play_state(doc: &Document, day: i64) -> Play {
    let ts = tasks(doc);
    let mut p = Play::default();
    for (id, ph) in doc.query::<(&ElementId, &Phase)>().iter() {
        let Some((_, _, s)) = ts.iter().find(|t| t.2.code == ph.0) else {
            continue;
        };
        p.total += 1;
        if day < s.start {
            p.hidden.push(*id);
        } else if day <= s.end {
            p.active.push(*id);
        } else {
            p.done += 1;
        }
    }
    p
}

/// 干渉の判定に使う要素
fn physical(k: Kind) -> bool {
    matches!(
        k,
        Kind::Column
            | Kind::Beam
            | Kind::Brace
            | Kind::Wall
            | Kind::Slab
            | Kind::Roof
            | Kind::Equipment
            | Kind::Pipe
            | Kind::Duct
    )
}

/// 既定の除外(部材どうしの接合・壁と柱の取り合い)
pub const DEFAULT_EXCLUDE: &str = "Column-Beam,Column-Wall,Beam-Wall,Column-Brace,Beam-Brace,Beam-Beam,Wall-Wall,Column-Column,Roof-Beam,Roof-Wall,Slab-Wall,Slab-Column,Slab-Beam";

#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub a: ElementId,
    pub b: ElementId,
    pub depth_mm: f64,
    pub at: [f64; 3],
}

/// 外接箱どうしのめり込みが `tol_mm` を超える組(BVH で候補を絞る)。`exclude` は `"Kind-Kind,..."`
pub fn clashes(doc: &Document, tol_mm: f64, exclude: &str) -> Vec<Hit> {
    let ex: Vec<(String, String)> = exclude
        .split(',')
        .filter_map(|p| p.trim().split_once('-'))
        .map(|(a, b)| (a.into(), b.into()))
        .collect();
    let bvh = Bvh::new(
        doc.query::<(&ElementId, &Kind, &Geometry)>()
            .iter()
            .filter(|(_, k, _)| physical(**k))
            .map(|(i, _, g)| (*i, g.bounds))
            .collect(),
    );
    let mut out = Vec::new();
    for (a, b) in bvh.pairs() {
        let (Some(ka), Some(kb)) = (doc.get::<Kind>(a), doc.get::<Kind>(b)) else {
            continue;
        };
        let (na, nb) = (kind_name(*ka), kind_name(*kb));
        if ex.iter().any(|(x, y)| (*x == na && *y == nb) || (*x == nb && *y == na)) {
            continue;
        }
        let (Some(ga), Some(gb)) = (doc.get::<Geometry>(a), doc.get::<Geometry>(b)) else {
            continue;
        };
        let (ba, bb) = (ga.bounds, gb.bounds);
        let o: Vec<f64> = (0..3)
            .map(|k| ba.max[k].min(bb.max[k]) - ba.min[k].max(bb.min[k]))
            .collect();
        let depth = o.iter().cloned().fold(f64::INFINITY, f64::min) * 1e3;
        if depth > tol_mm {
            let at = [0, 1, 2].map(|k| (ba.min[k].max(bb.min[k]) + ba.max[k].min(bb.max[k])) / 2.0);
            out.push(Hit {
                a,
                b,
                depth_mm: depth,
                at,
            });
        }
    }
    out
}

/// 揚重物の判定結果
#[derive(Clone, Debug, PartialEq)]
pub struct Lift {
    pub id: ElementId,
    pub name: String,
    pub mass_t: f64,
    pub radius: f64,
    /// 作業半径での定格荷重 t(半径が範囲外なら 0)
    pub rated_t: f64,
    pub ok: bool,
}

fn rated(table: &[[f64; 2]], r: f64) -> f64 {
    if table.is_empty() || r > table[table.len() - 1][0] {
        return 0.0;
    }
    if r <= table[0][0] {
        return table[0][1];
    }
    let w = table.windows(2).find(|w| r <= w[1][0]).expect("範囲内");
    w[0][1] + (w[1][1] - w[0][1]) * (r - w[0][0]) / (w[1][0] - w[0][0])
}

/// 質量(`Mass` か導出の `Weight`、kg)を持つ要素の揚重判定。作業半径が大きいほど定格荷重は小さい
pub fn crane_check(doc: &Document, c: &Crane) -> Vec<Lift> {
    let mut v: Vec<Lift> = doc
        .query::<(&ElementId, &Kind, &Geometry)>()
        .iter()
        .filter(|(_, k, _)| physical(**k))
        .filter_map(|(i, _, g)| {
            let kg = doc
                .get::<Mass>(*i)
                .map(|m| m.0)
                .or_else(|| doc.get::<Weight>(*i).map(|w| w.0))?;
            let ctr = g.bounds.center();
            let radius = (ctr[0] - c.x).hypot(ctr[1] - c.y);
            let r = rated(&c.table, radius);
            Some(Lift {
                id: *i,
                name: name_of(doc, *i),
                mass_t: kg / 1e3,
                radius,
                rated_t: r,
                ok: kg / 1e3 <= r,
            })
        })
        .collect();
    v.sort_by(|a, b| (b.mass_t / b.rated_t.max(1e-9)).total_cmp(&(a.mass_t / a.rated_t.max(1e-9))));
    v
}

pub fn latest_crane(doc: &Document) -> Option<Crane> {
    doc.query::<(&ElementId, &Crane)>()
        .iter()
        .max_by_key(|x| *x.0)
        .map(|x| x.1.clone())
}

/// 工程ごとの数量: (コード, 名前, 要素数, 延長 m, 質量 t)。割り当てのない要素は「未割当」
pub fn quantities(doc: &Document) -> Vec<(String, String, usize, f64, f64)> {
    let mut rows: Vec<(String, String, usize, f64, f64)> =
        tasks(doc).into_iter().map(|t| (t.2.code, t.1, 0, 0.0, 0.0)).collect();
    rows.push(("-".into(), "未割当".into(), 0, 0.0, 0.0));
    for (id, k) in doc.query::<(&ElementId, &Kind)>().iter() {
        if !physical(*k) {
            continue;
        }
        let code = doc.get::<Phase>(*id).map_or("-", |p| p.0.as_str());
        let Some(r) = rows.iter_mut().find(|r| r.0 == code) else {
            continue;
        };
        r.2 += 1;
        if let Some(l) = doc.get::<Line>(*id) {
            r.3 += (0..3).map(|k| (l.end[k] - l.start[k]).powi(2)).sum::<f64>().sqrt();
        }
        r.4 += doc
            .get::<Mass>(*id)
            .map(|m| m.0)
            .or_else(|| doc.get::<Weight>(*id).map(|w| w.0))
            .unwrap_or(0.0)
            / 1e3;
    }
    rows.retain(|r| r.2 > 0 || r.0 != "-");
    rows
}

impl Handler for Construct {
    fn call(&self, command: &str, cx: &mut Exec<'_>) -> R {
        match command {
            "con.4d" => self.four_d(cx),
            "con.play" => play(cx),
            "con.clash" => clash(cx),
            "con.qty" => qty(cx),
            "con.crane" => crane(cx),
            _ => Err(CommandError::NotImplemented(command.into())),
        }
    }
}

impl NativePlugin for Construct {}

impl Construct {
    fn four_d(&self, cx: &mut Exec) -> R {
        if let Some(path) = text(cx, "csv") {
            let s = std::fs::read_to_string(&path).map_err(|e| CommandError::Failed(format!("{path}: {e}")))?;
            let mut made: Vec<(String, Schedule)> = Vec::new();
            for (n, l) in s
                .lines()
                .enumerate()
                .filter(|(_, l)| !l.trim().is_empty() && !l.starts_with('#'))
            {
                let f: Vec<&str> = l.splitn(5, ',').map(str::trim).collect();
                if n == 0 && f[0].eq_ignore_ascii_case("code") {
                    continue;
                }
                let (Some(&code), Some(&name), Some(st), Some(en)) = (
                    f.first(),
                    f.get(1),
                    f.get(2).and_then(|x| date::parse(x)),
                    f.get(3).and_then(|x| date::parse(x)),
                ) else {
                    return fail(format!("{} 行目が読めません(code,name,開始,終了,rule): {l}", n + 1));
                };
                if en < st {
                    return fail(format!("{} 行目: 終了日が開始日より前です", n + 1));
                }
                made.push((
                    name.into(),
                    Schedule {
                        code: code.into(),
                        start: st,
                        end: en,
                        rule: f.get(4).unwrap_or(&"").to_string(),
                    },
                ));
            }
            if made.is_empty() {
                return fail("工程表にタスクがありません");
            }
            // ルールで割り当て(先に合ったタスクが勝つ)
            let els: Vec<(ElementId, Kind, String)> = cx
                .doc()
                .query::<(&ElementId, &Kind, &Name)>()
                .iter()
                .filter(|(_, k, _)| physical(**k))
                .map(|(i, k, n)| (*i, *k, n.0.clone()))
                .collect();
            let mut assigned = 0;
            for (id, k, n) in &els {
                if let Some((_, s)) = made.iter().find(|(_, s)| !s.rule.is_empty() && matches(&s.rule, *k, n)) {
                    cx.set(*id, Phase(s.code.clone()))?;
                    assigned += 1;
                }
            }
            let n = made.len();
            let (a, b) = (
                made.iter().map(|m| m.1.start).min().unwrap_or(0),
                made.iter().map(|m| m.1.end).max().unwrap_or(0),
            );
            for (name, s) in made {
                let id = cx.create(None, &name, "工程", None)?;
                cx.set(id, s)?;
            }
            return Ok(
                json!({"message": format!("工程 {n} 件({} 〜 {})を読み込み、{assigned} 要素に割り当て", date::format(a), date::format(b)), "tasks": n, "assigned": assigned}),
            );
        }
        let Some(code) = text(cx, "task") else {
            return fail("csv(工程表)か task(選択した要素を割り当てるタスクのコード)が必要です");
        };
        if !tasks(cx.doc()).iter().any(|t| t.2.code == code) {
            return fail(format!("タスク {code} がありません"));
        }
        let sel = self.selection.lock().expect("lock").clone();
        if sel.is_empty() {
            return fail("要素を選んでください");
        }
        for id in &sel {
            cx.set(*id, Phase(code.clone()))?;
        }
        Ok(json!(format!("{} 要素をタスク {code} に割り当て", sel.len())))
    }
}

fn play(cx: &mut Exec) -> R {
    let ts = tasks(cx.doc());
    if ts.is_empty() {
        return fail("先に con.4d で工程表(csv)を読み込んでください");
    }
    let (a, b) = (
        ts.iter().map(|t| t.2.start).min().unwrap_or(0),
        ts.iter().map(|t| t.2.end).max().unwrap_or(0),
    );
    let day = match text(cx, "date") {
        Some(d) => date::parse(&d)
            .ok_or_else(|| CommandError::Failed(format!("日付 {d:?} は YYYY-MM-DD で指定してください")))?,
        None => b,
    }
    .clamp(a, b + 1);
    let p = play_state(cx.doc(), day);
    Ok(json!({
        "message": format!("{}: 未施工 {} / 施工中 {} / 完了 {}(割り当て {} 要素)", date::format(day), p.hidden.len(), p.active.len(), p.done, p.total),
        "day": day, "date": date::format(day), "hidden": p.hidden.len(), "active": p.active.len(), "done": p.done,
    }))
}

fn clash(cx: &mut Exec) -> R {
    // 状態の更新(確認済み・解決)
    if let (Some(state), Some(target)) = (text(cx, "state"), num(cx, "target")) {
        let id = ElementId(target as u64);
        let Some(mut c) = cx.doc().get::<Clash>(id).cloned() else {
            return fail(format!("干渉 {target} がありません"));
        };
        if !["新規", "確認済み", "解決"].contains(&state.as_str()) {
            return fail("state は 新規 / 確認済み / 解決 のどれかです");
        }
        c.state = state.clone();
        cx.set(id, c)?;
        return Ok(json!(format!("干渉 {target} を{state}にしました")));
    }
    let tol = num(cx, "tol_mm").unwrap_or(5.0);
    let ex = text(cx, "exclude").unwrap_or_else(|| DEFAULT_EXCLUDE.into());
    let mut hits = clashes(cx.doc(), tol, &ex);
    // `only`(名前のワイルドカード)があれば、その名前の要素が絡む干渉だけ(重機 × 構造物など)
    if let Some(pat) = text(cx, "only") {
        let doc = cx.doc();
        hits.retain(|h| glob(&pat, &name_of(doc, h.a)) || glob(&pat, &name_of(doc, h.b)));
    }
    let old: Vec<(ElementId, Clash)> = cx
        .doc()
        .query::<(&ElementId, &Clash)>()
        .iter()
        .map(|(i, c)| (*i, c.clone()))
        .collect();
    let (mut new, mut kept) = (0, 0);
    for h in &hits {
        match old.iter().find(|(_, c)| (c.a, c.b) == (h.a.0, h.b.0)) {
            Some((id, c)) => {
                kept += 1;
                let mut c = c.clone();
                c.depth_mm = h.depth_mm;
                if c.state == "解決" {
                    c.state = "新規".into();
                }
                cx.set(*id, c)?;
            }
            None => {
                new += 1;
                let nm = format!("干渉 {} × {}", name_of(cx.doc(), h.a), name_of(cx.doc(), h.b));
                let id = cx.create(None, &nm, "干渉", None)?;
                cx.set(
                    id,
                    Clash {
                        a: h.a.0,
                        b: h.b.0,
                        depth_mm: h.depth_mm,
                        at: h.at,
                        state: "新規".into(),
                    },
                )?;
            }
        }
    }
    // 消えた干渉は解決にする
    let mut resolved = 0;
    for (id, c) in &old {
        if c.state != "解決" && !hits.iter().any(|h| (h.a.0, h.b.0) == (c.a, c.b)) {
            let mut c = c.clone();
            c.state = "解決".into();
            cx.set(*id, c)?;
            resolved += 1;
        }
    }
    Ok(json!({
        "message": format!("干渉 {} 件(新規 {new}、継続 {kept}、解決 {resolved})。許容 {tol} mm・除外 {}", hits.len(), ex.split(',').count()),
        "count": hits.len(), "new": new,
    }))
}

fn qty(cx: &mut Exec) -> R {
    let rows = quantities(cx.doc());
    let msg: Vec<String> = rows
        .iter()
        .map(|r| format!("{} {} 要素 {:.1} t", r.0, r.2, r.4))
        .collect();
    Ok(json!({"message": format!("工程ごとの数量: {}", msg.join(" / ")),
        "rows": rows.iter().map(|r| json!({"code": r.0, "name": r.1, "count": r.2, "length": r.3, "mass_t": r.4})).collect::<Vec<_>>()}))
}

fn crane(cx: &mut Exec) -> R {
    let (Some(x), Some(y)) = (num(cx, "x"), num(cx, "y")) else {
        return fail("x・y(クレーンの位置 m)が必要です");
    };
    let spec = text(cx, "table").unwrap_or_else(|| "10:120,20:70,30:45,40:30".into());
    let table: Option<Vec<[f64; 2]>> = spec
        .split(',')
        .map(|p| {
            let (r, w) = p.split_once(':')?;
            Some([r.trim().parse().ok()?, w.trim().parse().ok()?])
        })
        .collect();
    let table = table
        .filter(|t| !t.is_empty() && t.windows(2).all(|w| w[1][0] > w[0][0]))
        .ok_or_else(|| {
            CommandError::Failed(format!(
                "table {spec:?} は \"半径:定格荷重t,...\" の形で、半径を増える順に書いてください"
            ))
        })?;
    let c = Crane { x, y, table };
    let r = crane_check(cx.doc(), &c);
    let ng: Vec<&Lift> = r.iter().filter(|l| !l.ok).collect();
    let msg = format!(
        "クレーン({x:.1}, {y:.1})、最大半径 {:.0} m: 判定 {} 件、吊れない {} 件{}",
        c.table.last().map_or(0.0, |t| t[0]),
        r.len(),
        ng.len(),
        if ng.is_empty() {
            String::new()
        } else {
            format!(
                "({})",
                ng.iter()
                    .take(3)
                    .map(|l| format!("{} {:.1} t / 定格 {:.1} t", l.name, l.mass_t, l.rated_t))
                    .collect::<Vec<_>>()
                    .join("、")
            )
        }
    );
    let id = cx.create(None, "クレーン", "仮設", None)?;
    cx.set(id, c)?;
    Ok(json!({"message": msg, "ng": ng.len(), "total": r.len(), "id": id.0}))
}
