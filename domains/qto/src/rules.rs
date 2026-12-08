//! データ駆動の数量ルール。現場・工種に固有の拾い(カテゴリ名・仕様名・数式)は JSON の規則表として外から読む(`qto.rules`)。
//! ここは「要素の集計(`Agg`)→ 式(`expr`)→ 行(`Row`)」の汎用エンジンだけを持つ。規則表の実例は `examples/` にある。

use std::collections::BTreeMap;

use daidalos_arch::{OpeningDef, OpeningKind, RoofDef, RoofKind, RoomDef, SlabDef, StairDef, WallDef, signed_area};
use daidalos_core::components::{Category, Kind, Name};
use daidalos_core::{Document, ElementId};
use daidalos_elec::{Branch, Device};
use daidalos_factory::Equipment;
use daidalos_rebar::RebarSet;
use daidalos_struct::section;
use daidalos_testkit::{Diameter, Line, Section, Size, System};
use serde::Deserialize;

use crate::{Ctx, Origin, Row, len3, row};

/// 要素の絞り込みと集計の 1 項目
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Agg {
    /// wall / slab / room / roof / opening / stair / member(柱・梁・ブレース)/ run(配管・ダクト)/ rebar / equipment / device / branch(以上は意匠・設備の要素)/
    /// element(`Kind` + `Line`・`Size` を持つ汎用の要素。`kinds` で絞る)
    pub on: String,
    /// count / length / area / net_area / volume / volume_rect / hole_area / edge_area / sloped_area / mass_t / line_count /
    /// element: wall_area(線の長さ × 高さ)/ size_area(幅 × 高さ)/ steel_t(鋼材の単位重量 × 長さ)。`max_` `min_` で始まる測度(max_top・min_x など)は和でなく最大・最小
    pub measure: String,
    pub cat: Option<String>,
    pub cats: Vec<String>,
    pub not_cats: Vec<String>,
    pub not_name_prefix: Vec<String>,
    /// member: column / beam / brace、run: pipe / duct、element: wall / opening / column / beam / brace / pipe / duct / equipment
    pub kinds: Vec<String>,
    pub label_prefix: Option<String>,
    pub not_label_prefix: Option<String>,
    pub opening_kind: Vec<String>,
    pub not_opening_kind: Vec<String>,
    pub min_width: Option<f64>,
    pub max_width: Option<f64>,
    pub roof_kind: Option<String>,
    pub catalog_prefix: Option<String>,
    pub has_floor_finish: bool,
    pub has_ceiling_finish: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Rule {
    pub key: String,
    pub work: String,
    pub name: String,
    pub unit: String,
    /// model / derived / manual
    pub origin: String,
    pub note: String,
    /// 単独の集計(`vars` = {"v": agg}、`expr` = "v" の省略形)
    pub agg: Option<Agg>,
    pub vars: BTreeMap<String, Agg>,
    pub expr: String,
    /// 行を分ける軸: dia / w / h / sys / g(`agg` のときだけ)
    pub group_by: Vec<String>,
    /// `g` の値 → 表示名(`{label}`)・単位
    pub labels: BTreeMap<String, String>,
    pub units: BTreeMap<String, String>,
    pub skip_groups: Vec<String>,
}

/// 規則表 1 組。`when` の集計がすべて 0 より大きいモデルに適用する
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RuleSet {
    pub id: String,
    pub title: String,
    pub when: Vec<Agg>,
    /// 適用するとき、汎用の意匠の拾い(`arch`: 壁・床・屋根・建具)と、`fallback` の規則表の代わりにする
    pub replaces_generic: bool,
    /// 建築の拾い。土木など建築の数量を出さないモデル(`register_skip_building`)では使わない
    pub building: bool,
    /// 既定の規則表。`replaces_generic` の規則表が当てはまらないときだけ使う
    pub fallback: bool,
    /// 単価 CSV(規則表のあるフォルダからの相対パス)
    pub prices: String,
    pub rules: Vec<Rule>,
}

impl RuleSet {
    pub fn parse(text: &str) -> Result<RuleSet, String> {
        let s: RuleSet = serde_json::from_str(text).map_err(|e| format!("規則表の JSON: {e}"))?;
        for r in &s.rules {
            if r.key.is_empty() || (r.agg.is_none() && r.vars.is_empty()) {
                return Err(format!("規則 {:?}: key と agg(または vars)が必要です", r.key));
            }
            for a in r.agg.iter().chain(r.vars.values()) {
                check(a).map_err(|e| format!("規則 {}: {e}", r.key))?;
            }
        }
        for a in &s.when {
            check(a)?;
        }
        Ok(s)
    }

    pub fn applies(&self, c: &Ctx) -> bool {
        self.when.iter().all(|a| fold(a, c, &[]).values().any(|v| v.n > 0))
    }

    pub fn rows(&self, c: &Ctx) -> Vec<Row> {
        self.rules.iter().flat_map(|r| rule_rows(r, c)).collect()
    }
}

fn check(a: &Agg) -> Result<(), String> {
    const ON: [&str; 12] = [
        "element",
        "wall",
        "slab",
        "room",
        "roof",
        "opening",
        "stair",
        "member",
        "run",
        "rebar",
        "equipment",
        "device",
    ];
    if !ON.contains(&a.on.as_str()) && a.on != "branch" {
        return Err(format!("on {:?} は {ON:?} か branch のどれかです", a.on));
    }
    if a.measure.is_empty() {
        return Err("measure が必要です".into());
    }
    Ok(())
}

#[derive(Default, Clone, Copy)]
struct Acc {
    v: f64,
    n: usize,
    len: f64,
    init: bool,
}

fn cat(d: &Document, id: ElementId) -> &str {
    d.get::<Category>(id).map_or("", |c| c.0.as_str())
}

fn area(s: &SlabDef) -> f64 {
    signed_area(&s.outline).abs() - s.holes.iter().map(|h| signed_area(h).abs()).sum::<f64>()
}

fn perimeter(p: &[[f64; 2]]) -> f64 {
    (0..p.len())
        .map(|i| {
            let q = p[(i + 1) % p.len()];
            (q[0] - p[i][0]).hypot(q[1] - p[i][1])
        })
        .sum()
}

fn cat_ok(a: &Agg, c: &str) -> bool {
    a.cat.as_ref().is_none_or(|x| x == c)
        && (a.cats.is_empty() || a.cats.iter().any(|x| x == c))
        && !a.not_cats.iter().any(|x| x == c)
}

fn name_ok(a: &Agg, d: &Document, id: ElementId) -> bool {
    a.not_name_prefix.is_empty()
        || !d
            .get::<Name>(id)
            .is_some_and(|n| a.not_name_prefix.iter().any(|p| n.0.starts_with(p.as_str())))
}

/// 集計する。`dims` に挙げた軸ごとに分けて、軸の値の組(`w=800|h=2000` のような文字列)ごとの合計を返す
fn fold(a: &Agg, c: &Ctx, dims: &[String]) -> BTreeMap<Vec<(String, String)>, Acc> {
    let d = c.doc;
    let mut out: BTreeMap<Vec<(String, String)>, Acc> = BTreeMap::new();
    // (軸の値の一覧, 値, 長さ)。max_top / min_bottom は最大・最小で畳む
    let mut push = |all: Vec<(&str, String)>, v: f64, len: f64| {
        let key: Vec<(String, String)> = dims
            .iter()
            .map(|k| {
                (
                    k.clone(),
                    all.iter().find(|x| x.0 == k).map(|x| x.1.clone()).unwrap_or_default(),
                )
            })
            .collect();
        let e = out.entry(key).or_default();
        e.n += 1;
        e.len += len;
        let m = a.measure.as_str();
        match (m.starts_with("max_"), m.starts_with("min_"), e.init) {
            (true, _, true) => e.v = e.v.max(v),
            (_, true, true) => e.v = e.v.min(v),
            (true, _, false) | (_, true, false) => e.v = v,
            _ => e.v += v,
        }
        e.init = true;
    };
    let m = a.measure.as_str();
    match a.on.as_str() {
        "wall" => {
            let mut open: BTreeMap<u64, f64> = BTreeMap::new();
            for o in d.query::<&OpeningDef>().iter() {
                *open.entry(o.host.0).or_default() += o.width * o.height;
            }
            for (id, w) in d.query::<(&ElementId, &WallDef)>().iter() {
                if !cat_ok(a, cat(d, *id)) || !name_ok(a, d, *id) {
                    continue;
                }
                let gross = w.length() * w.height;
                let v = match m {
                    "length" => w.length(),
                    "area" => gross,
                    "net_area" => gross - open.get(&id.0).copied().unwrap_or(0.0),
                    "volume" => gross * w.thickness,
                    _ => 1.0,
                };
                push(vec![("cat", cat(d, *id).into())], v, w.length());
            }
        }
        "slab" => {
            for (id, s) in d.query::<(&ElementId, &SlabDef)>().iter() {
                if !cat_ok(a, cat(d, *id)) || !name_ok(a, d, *id) {
                    continue;
                }
                let v = match m {
                    "area" | "net_area" => area(s),
                    "volume" => area(s) * s.thickness,
                    "hole_area" => s.holes.iter().map(|h| signed_area(h).abs()).sum(),
                    "edge_area" => perimeter(&s.outline) * s.thickness,
                    "max_top" => s.top,
                    "min_bottom" => s.top - s.thickness,
                    _ => 1.0,
                };
                push(vec![("cat", cat(d, *id).into())], v, 0.0);
            }
        }
        "room" => {
            for (id, r) in d.query::<(&ElementId, &RoomDef)>().iter() {
                if !cat_ok(a, cat(d, *id)) {
                    continue;
                }
                let f = d.get::<daidalos_arch::Finish>(*id);
                if (a.has_floor_finish && !f.is_some_and(|f| !f.floor.is_empty()))
                    || (a.has_ceiling_finish && !f.is_some_and(|f| !f.ceiling.is_empty()))
                {
                    continue;
                }
                let ar = signed_area(&r.boundary).abs();
                push(vec![], if m == "count" { 1.0 } else { ar }, 0.0);
            }
        }
        "roof" => {
            for r in d.query::<&RoofDef>().iter() {
                let k = match r.kind {
                    RoofKind::Hip => "hip",
                    RoofKind::Gable => "gable",
                    RoofKind::Flat => "flat",
                    RoofKind::Shed => "shed",
                    RoofKind::Folded => "folded",
                };
                if a.roof_kind.as_ref().is_some_and(|x| x != k) {
                    continue;
                }
                let (lo, hi) = r.outline.iter().fold(([f64::MAX; 2], [f64::MIN; 2]), |a, p| {
                    (
                        [a.0[0].min(p[0]), a.0[1].min(p[1])],
                        [a.1[0].max(p[0]), a.1[1].max(p[1])],
                    )
                });
                let plan = (hi[0] - lo[0] + 2.0 * r.eave) * (hi[1] - lo[1] + 2.0 * r.eave);
                let v = match (m, r.kind) {
                    ("sloped_area", RoofKind::Flat) | ("area", _) => plan,
                    ("sloped_area", _) => plan * (1.0 + r.slope * r.slope).sqrt(),
                    _ => 1.0,
                };
                push(vec![], v, 0.0);
            }
        }
        "opening" => {
            for o in d.query::<&OpeningDef>().iter() {
                let k = match o.kind {
                    OpeningKind::Door => "door",
                    OpeningKind::Window => "window",
                    OpeningKind::Shutter => "shutter",
                    OpeningKind::Void => "void",
                };
                if (!a.opening_kind.is_empty() && !a.opening_kind.iter().any(|x| x == k))
                    || a.not_opening_kind.iter().any(|x| x == k)
                    || a.min_width.is_some_and(|w| o.width < w)
                    || a.max_width.is_some_and(|w| o.width >= w)
                {
                    continue;
                }
                let v = if m == "area" { o.width * o.height } else { 1.0 };
                push(
                    vec![
                        ("w", ((o.width * 1e3).round() as i64).to_string()),
                        ("h", ((o.height * 1e3).round() as i64).to_string()),
                    ],
                    v,
                    0.0,
                );
            }
        }
        "stair" => {
            for _ in d.query::<&StairDef>().iter() {
                push(vec![], 1.0, 0.0);
            }
        }
        "member" => {
            for (id, k, l) in d.query::<(&ElementId, &Kind, &Line)>().iter() {
                let ks = match k {
                    Kind::Column => "column",
                    Kind::Beam => "beam",
                    Kind::Brace => "brace",
                    _ => continue,
                };
                if (!a.kinds.is_empty() && !a.kinds.iter().any(|x| x == ks)) || !cat_ok(a, cat(d, *id)) {
                    continue;
                }
                let len = len3(l);
                let v = match m {
                    "length" => len,
                    "volume_rect" => {
                        let name = (c.section)(*id).or_else(|| d.get_inherited::<Section>(*id).map(|s| s.0.clone()));
                        let Some(p) = name
                            .and_then(|n| section::lookup(&n))
                            .filter(|p| p.shape == section::Shape::Rect)
                        else {
                            continue;
                        };
                        p.a * len
                    }
                    _ => 1.0,
                };
                push(vec![("cat", cat(d, *id).into())], v, len);
            }
        }
        "run" => {
            for (k, l, dia, s) in d.query::<(&Kind, &Line, &Diameter, &System)>().iter() {
                let ks = match k {
                    Kind::Pipe => "pipe",
                    Kind::Duct => "duct",
                    _ => continue,
                };
                if !a.kinds.is_empty() && !a.kinds.iter().any(|x| x == ks) {
                    continue;
                }
                push(
                    vec![
                        ("sys", s.0.clone()),
                        ("dia", ((dia.0 * 1e3).round() as i64).to_string()),
                    ],
                    len3(l),
                    len3(l),
                );
            }
        }
        "rebar" => {
            for s in d.query::<&RebarSet>().iter() {
                for g in &s.groups {
                    if a.label_prefix
                        .as_ref()
                        .is_some_and(|p| !g.label.starts_with(p.as_str()))
                        || a.not_label_prefix
                            .as_ref()
                            .is_some_and(|p| g.label.starts_with(p.as_str()))
                    {
                        continue;
                    }
                    let v = match m {
                        "mass_t" => g.mass() / 1000.0,
                        "line_count" => g.bars.len() as f64,
                        "length" => g.length(),
                        _ => 1.0,
                    };
                    push(vec![("dia", (g.dia as u32).to_string())], v, g.length());
                }
            }
        }
        "equipment" => {
            for e in d.query::<&Equipment>().iter() {
                let Some(g) = a
                    .catalog_prefix
                    .as_deref()
                    .map_or(Some(e.catalog_id.as_str()), |p| e.catalog_id.strip_prefix(p))
                else {
                    continue;
                };
                push(vec![("g", g.into())], 1.0, 0.0);
            }
        }
        "device" => {
            for x in d.query::<&Device>().iter() {
                push(vec![("g", x.kind.clone())], 1.0, 0.0);
            }
        }
        "element" => {
            for (id, k) in d.query::<(&ElementId, &Kind)>().iter() {
                let ks = match k {
                    Kind::Wall => "wall",
                    Kind::Opening => "opening",
                    Kind::Column => "column",
                    Kind::Beam => "beam",
                    Kind::Brace => "brace",
                    Kind::Pipe => "pipe",
                    Kind::Duct => "duct",
                    Kind::Equipment => "equipment",
                    _ => continue,
                };
                if (!a.kinds.is_empty() && !a.kinds.iter().any(|x| x == ks)) || !cat_ok(a, cat(d, *id)) {
                    continue;
                }
                let (line, size) = (d.get::<Line>(*id), d.get::<Size>(*id));
                let v = match (m, line, size) {
                    ("count", ..) => 1.0,
                    ("length", Some(l), _) => len3(l),
                    ("wall_area", Some(l), Some(s)) => len3(l) * s.0[2],
                    ("size_area", _, Some(s)) => s.0[0] * s.0[2],
                    ("min_x", Some(l), _) | ("max_x", Some(l), _) => l.start[0],
                    ("min_y", Some(l), _) | ("max_y", Some(l), _) => l.start[1],
                    ("steel_t", Some(l), _) => {
                        let name = (c.section)(*id).or_else(|| d.get_inherited::<Section>(*id).map(|s| s.0.clone()));
                        let Some(p) = name
                            .and_then(|n| section::lookup(&n))
                            .filter(|p| p.shape != section::Shape::Rect)
                        else {
                            continue;
                        };
                        p.w * len3(l) / 1000.0
                    }
                    _ => continue,
                };
                let one = |x: f64| format!("{x:.1}");
                push(
                    vec![
                        ("cat", cat(d, *id).into()),
                        ("name", d.get::<Name>(*id).map_or(String::new(), |n| n.0.clone())),
                        ("sys", d.get::<System>(*id).map_or(String::new(), |s| s.0.clone())),
                        ("sw", size.map_or(String::new(), |s| one(s.0[0]))),
                        ("sh", size.map_or(String::new(), |s| one(s.0[2]))),
                    ],
                    v,
                    line.map_or(0.0, len3),
                );
            }
        }
        "branch" => {
            for b in d.query::<&Branch>().iter() {
                push(vec![], if m == "length" { b.length } else { 1.0 }, b.length);
            }
        }
        _ => {}
    }
    out
}

fn expr_eval(s: &str, vars: &BTreeMap<String, f64>) -> Result<f64, String> {
    struct P<'a> {
        t: Vec<char>,
        i: usize,
        v: &'a BTreeMap<String, f64>,
    }
    impl P<'_> {
        fn ws(&mut self) {
            while self.t.get(self.i).is_some_and(|c| c.is_whitespace()) {
                self.i += 1;
            }
        }
        fn eat(&mut self, c: char) -> bool {
            self.ws();
            (self.t.get(self.i) == Some(&c)).then(|| self.i += 1).is_some()
        }
        fn sum(&mut self) -> Result<f64, String> {
            let mut a = self.prod()?;
            loop {
                if self.eat('+') {
                    a += self.prod()?;
                } else if self.eat('-') {
                    a -= self.prod()?;
                } else {
                    return Ok(a);
                }
            }
        }
        fn prod(&mut self) -> Result<f64, String> {
            let mut a = self.atom()?;
            loop {
                if self.eat('*') {
                    a *= self.atom()?;
                } else if self.eat('/') {
                    a /= self.atom()?;
                } else {
                    return Ok(a);
                }
            }
        }
        fn atom(&mut self) -> Result<f64, String> {
            if self.eat('-') {
                return Ok(-self.atom()?);
            }
            if self.eat('(') {
                let a = self.sum()?;
                return if self.eat(')') {
                    Ok(a)
                } else {
                    Err("')' がありません".into())
                };
            }
            self.ws();
            let st = self.i;
            while self
                .t
                .get(self.i)
                .is_some_and(|c| c.is_alphanumeric() || matches!(c, '.' | '_'))
            {
                self.i += 1;
            }
            let w: String = self.t[st..self.i].iter().collect();
            if let Ok(x) = w.parse::<f64>() {
                return Ok(x);
            }
            if (w == "max" || w == "min") && self.eat('(') {
                let a = self.sum()?;
                if !self.eat(',') {
                    return Err(format!("{w}( の ',' がありません"));
                }
                let b = self.sum()?;
                if !self.eat(')') {
                    return Err("')' がありません".into());
                }
                return Ok(if w == "max" { a.max(b) } else { a.min(b) });
            }
            self.v
                .get(&w)
                .copied()
                .ok_or_else(|| format!("式の変数 {w:?} がありません"))
        }
    }
    let mut p = P {
        t: s.chars().collect(),
        i: 0,
        v: vars,
    };
    let r = p.sum()?;
    p.ws();
    if p.i < p.t.len() {
        return Err(format!("式 {s:?} を読み切れません"));
    }
    Ok(r)
}

/// `{name}` / `{name:.1}` を埋める
fn fill(tpl: &str, get: &dyn Fn(&str) -> Option<String>, num: &dyn Fn(&str) -> Option<f64>) -> String {
    let mut out = String::new();
    let mut rest = tpl;
    while let Some(i) = rest.find('{') {
        out.push_str(&rest[..i]);
        let Some(j) = rest[i..].find('}') else { break };
        let tag = &rest[i + 1..i + j];
        let (name, prec) = tag
            .split_once(":.")
            .map_or((tag, None), |(n, p)| (n, p.parse::<usize>().ok()));
        match (get(name), num(name)) {
            (Some(s), _) => out.push_str(&s),
            (None, Some(v)) => out.push_str(&format!("{:.*}", prec.unwrap_or(0), v)),
            _ => out.push_str(&rest[i..=i + j]),
        }
        rest = &rest[i + j + 1..];
    }
    out + rest
}

fn origin(s: &str) -> Origin {
    match s {
        "derived" => Origin::Derived,
        "manual" => Origin::Manual,
        _ => Origin::Model,
    }
}

fn rule_rows(r: &Rule, c: &Ctx) -> Vec<Row> {
    let og = origin(&r.origin);
    if !r.group_by.is_empty() {
        let Some(a) = r.agg.as_ref().or_else(|| r.vars.values().next()) else {
            return vec![];
        };
        return fold(a, c, &r.group_by)
            .into_iter()
            .filter(|(_, x)| x.v.is_finite() && x.v > 1e-9)
            .filter_map(|(k, x)| {
                let dim = |n: &str| k.iter().find(|p| p.0 == n).map(|p| p.1.clone());
                let g = dim("g").unwrap_or_default();
                if r.skip_groups.contains(&g) {
                    return None;
                }
                let get = |n: &str| match n {
                    "label" => Some(r.labels.get(&g).cloned().unwrap_or_else(|| g.clone())),
                    "n" => Some(x.n.to_string()),
                    n => dim(n),
                };
                let num = |n: &str| match n {
                    "len" => Some(x.len),
                    _ => None,
                };
                Some(row(
                    &fill(&r.key, &get, &num),
                    &r.work,
                    &fill(&r.name, &get, &num),
                    x.v,
                    r.units.get(&g).unwrap_or(&r.unit),
                    og,
                    fill(&r.note, &get, &num),
                ))
            })
            .collect();
    }
    let mut vars: BTreeMap<String, Acc> = r
        .vars
        .iter()
        .map(|(k, a)| (k.clone(), fold(a, c, &[]).remove(&vec![]).unwrap_or_default()))
        .collect();
    if let Some(a) = &r.agg {
        vars.insert("v".into(), fold(a, c, &[]).remove(&vec![]).unwrap_or_default());
    }
    // 空の集計は max / min のとき「無い」ことを式に伝えるため、無限大にする
    let mut nums: BTreeMap<String, f64> = BTreeMap::new();
    for (k, x) in &vars {
        let a = r.vars.get(k).or(r.agg.as_ref());
        let v = match a.map(|a| a.measure.as_str()) {
            Some(m) if m.starts_with("max_") && !x.init => f64::NEG_INFINITY,
            Some(m) if m.starts_with("min_") && !x.init => f64::INFINITY,
            _ => x.v,
        };
        nums.insert(k.clone(), v);
    }
    let e = if r.expr.is_empty() { "v" } else { r.expr.as_str() };
    let Ok(qty) = expr_eval(e, &nums) else { return vec![] };
    if !qty.is_finite() || qty <= 1e-9 {
        return vec![];
    }
    let num = |n: &str| match n.split_once('.') {
        Some((v, "n")) => vars.get(v).map(|x| x.n as f64),
        Some((v, "len")) => vars.get(v).map(|x| x.len),
        _ => nums.get(n).copied(),
    };
    let none = |_: &str| None;
    vec![row(
        &r.key,
        &r.work,
        &fill(&r.name, &none, &num),
        qty,
        &r.unit,
        og,
        fill(&r.note, &none, &num),
    )]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 式は四則とカッコと_max_min() {
        let v: BTreeMap<String, f64> = [("a".to_string(), 3.0), ("b".to_string(), 4.0)].into();
        assert_eq!(expr_eval("a*2+b", &v).unwrap(), 10.0);
        assert_eq!(expr_eval("(a-b)*-2", &v).unwrap(), 2.0);
        assert_eq!(expr_eval("max(a,b)/2", &v).unwrap(), 2.0);
        assert!(expr_eval("c", &v).is_err());
    }

    #[test]
    fn 規則表の誤りは読み込みで分かる() {
        assert!(RuleSet::parse(r#"{"rules":[{"key":"x","agg":{"on":"nothing","measure":"count"}}]}"#).is_err());
        assert!(RuleSet::parse(r#"{"rules":[{"key":"x"}]}"#).is_err());
        assert!(RuleSet::parse(r#"{"rules":[{"key":"x","agg":{"on":"stair","measure":"count"}}]}"#).is_ok());
    }

    #[test]
    fn テンプレートを埋める() {
        let g = |n: &str| (n == "w").then(|| "800".to_string());
        let nm = |n: &str| (n == "q").then_some(1.234);
        assert_eq!(fill("{w}x {q:.1} {z}", &g, &nm), "800x 1.2 {z}");
    }
}
