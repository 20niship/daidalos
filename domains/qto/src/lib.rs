//! 積算 `dd.qto`: 数量ルール(component から数量を出す関数)・単価マスタ・工事費・版の比較・xlsx 出力。

mod cmd;
mod report;
mod rules;

use std::collections::HashMap;
use std::sync::Mutex;

use daidalos_arch::{OpeningDef, OpeningKind, RoofDef, SlabDef, WallDef};
use daidalos_core::components::{Category, Kind, Name, TypeRef};
use daidalos_core::{Document, ElementId};
use daidalos_rc::{Excavation, RcMember, RebarSet};
use daidalos_struct::section;
use daidalos_testkit::{Diameter, Line, Section, Size};

pub use cmd::{COMMANDS, Qto};
pub use report::{center_panel, side_panel, to_xlsx};
pub use rules::{Agg, Rule, RuleSet};

/// 数量の出どころ
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Model,
    Derived,
    Manual,
}

impl Origin {
    pub fn label(self) -> &'static str {
        match self {
            Origin::Model => "モデル",
            Origin::Derived => "導出",
            Origin::Manual => "手入力",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// 単価マスタを引くキー
    pub key: String,
    pub work: String,
    pub name: String,
    pub qty: f64,
    pub unit: String,
    pub origin: Origin,
    /// 出どころの補足(「45 本」「柱から導出」など)
    pub note: String,
}

/// 数量ルールに渡すもの。`section` は断面を差し替えたときの金額を試算するための上書き
pub struct Ctx<'a> {
    pub doc: &'a Document,
    pub section: &'a dyn Fn(ElementId) -> Option<String>,
}

pub type RuleFn = fn(&Ctx) -> Vec<Row>;

static EXTRA: Mutex<Vec<RuleFn>> = Mutex::new(Vec::new());
/// 建築の数量(外壁・屋根・基礎・鉄骨)を出さないモデルの判定(土木など)
type SkipFn = fn(&Document) -> bool;
static SKIP_BUILDING: Mutex<Vec<SkipFn>> = Mutex::new(Vec::new());

pub fn register_skip_building(f: SkipFn) {
    let mut v = SKIP_BUILDING.lock().expect("lock");
    if !v.contains(&f) {
        v.push(f);
    }
}

fn skip_building(doc: &Document) -> bool {
    SKIP_BUILDING.lock().expect("lock").iter().any(|f| f(doc))
}

/// 他のプラグインが数量ルールを足す
pub fn register_rule(f: RuleFn) {
    let mut v = EXTRA.lock().expect("lock");
    if !v.contains(&f) {
        v.push(f);
    }
}

fn row(key: &str, work: &str, name: &str, qty: f64, unit: &str, origin: Origin, note: String) -> Row {
    Row {
        key: key.into(),
        work: work.into(),
        name: name.into(),
        qty,
        unit: unit.into(),
        origin,
        note,
    }
}

fn len3(l: &Line) -> f64 {
    (0..3).map(|k| (l.end[k] - l.start[k]).powi(2)).sum::<f64>().sqrt()
}

/// 鉄骨重量(t)。単位重量 × 長さ。`ctx.section` で断面を差し替えられる
fn steel(c: &Ctx) -> Vec<Row> {
    let mut by: HashMap<Kind, (f64, usize)> = HashMap::new();
    for (id, k, l) in c.doc.query::<(&ElementId, &Kind, &Line)>().iter() {
        if !matches!(k, Kind::Column | Kind::Beam | Kind::Brace) {
            continue;
        }
        let name = (c.section)(*id).or_else(|| c.doc.get_inherited::<Section>(*id).map(|s| s.0.clone()));
        let Some(p) = name
            .and_then(|n| section::lookup(&n))
            .filter(|p| p.shape != section::Shape::Rect)
        else {
            continue;
        };
        let e = by.entry(*k).or_default();
        e.0 += p.w * len3(l) / 1000.0;
        e.1 += 1;
    }
    let mut out = Vec::new();
    for (k, key, name) in [
        (Kind::Column, "steel.column", "柱"),
        (Kind::Beam, "steel.beam", "大梁 H形鋼"),
        (Kind::Brace, "steel.brace", "ブレース"),
    ] {
        if let Some((t, n)) = by.get(&k) {
            out.push(row(key, "鉄骨", name, *t, "t", Origin::Model, format!("モデル {n} 本")));
        }
    }
    let total: f64 = by.values().map(|v| v.0).sum();
    if total > 0.0 {
        out.push(row(
            "steel.joint",
            "鉄骨",
            "接合部・ボルト",
            total * 0.08,
            "t",
            Origin::Manual,
            "鋼材の 8%".into(),
        ));
    }
    out
}

/// 外壁面積 = 壁の面積 − 開口、シャッター、屋根・基礎・土間(柱の外形から導出)、配管
fn building(c: &Ctx, pipes_only: bool) -> Vec<Row> {
    let d = c.doc;
    let (mut area, mut walls) = (0.0, 0);
    for (k, l, s) in d.query::<(&Kind, &Line, &Size)>().iter() {
        if *k == Kind::Wall {
            area += len3(l) * s.0[2];
            walls += 1;
        }
    }
    let mut shutters: HashMap<String, usize> = HashMap::new();
    let mut open_area = 0.0;
    for (k, s) in d.query::<(&Kind, &Size)>().iter() {
        if *k == Kind::Opening {
            open_area += s.0[0] * s.0[2];
            *shutters.entry(format!("{:.1}×{:.1}", s.0[0], s.0[2])).or_default() += 1;
        }
    }
    let mut out = Vec::new();
    if walls > 0 {
        out.push(row(
            "ext.wall",
            "外装",
            "ALC 外壁 t100",
            area - open_area,
            "m²",
            Origin::Model,
            format!("モデル 壁 {walls} 面"),
        ));
    }
    let mut sh: Vec<_> = shutters.into_iter().collect();
    sh.sort();
    for (size, n) in sh {
        out.push(row(
            "ext.shutter",
            "外装",
            &format!("シャッター {size}"),
            n as f64,
            "基",
            Origin::Model,
            "モデル 開口".into(),
        ));
    }
    let cols: Vec<[f64; 2]> = d
        .query::<(&Kind, &Line)>()
        .iter()
        .filter(|(k, _)| **k == Kind::Column)
        .map(|(_, l)| [l.start[0], l.start[1]])
        .collect();
    if let (Some(x0), Some(x1), Some(y0), Some(y1)) = (
        cols.iter().map(|p| p[0]).reduce(f64::min),
        cols.iter().map(|p| p[0]).reduce(f64::max),
        cols.iter().map(|p| p[1]).reduce(f64::min),
        cols.iter().map(|p| p[1]).reduce(f64::max),
    ) {
        let foot = (x1 - x0) * (y1 - y0);
        out.push(row(
            "roof.main",
            "屋根",
            "折板屋根+断熱",
            foot,
            "m²",
            Origin::Derived,
            "柱の外形から導出".into(),
        ));
        out.push(row(
            "base.footing",
            "躯体",
            "独立基礎",
            cols.len() as f64,
            "箇所",
            Origin::Derived,
            "柱から導出".into(),
        ));
        out.push(row(
            "base.slab",
            "躯体",
            "土間コンクリート t200",
            foot * 0.2,
            "m³",
            Origin::Derived,
            "床面積 × 厚さ".into(),
        ));
    }
    if pipes_only {
        out.clear();
    }
    let mut pipes: HashMap<String, f64> = HashMap::new();
    let mut system: HashMap<String, String> = HashMap::new();
    for (k, l, n, _, sys, cat) in d
        .query::<(&Kind, &Line, &Name, &Diameter, &daidalos_testkit::System, &Category)>()
        .iter()
    {
        // プラントの配管(プロセス配管)は継手・弁と合わせて配管 MTO の数量ルールで拾う
        if *k == Kind::Pipe && cat.0 == "配管" {
            *pipes.entry(n.0.clone()).or_default() += len3(l);
            system.insert(n.0.clone(), sys.0.clone());
        }
    }
    let mut pv: Vec<_> = pipes.into_iter().collect();
    pv.sort_by(|a, b| a.0.cmp(&b.0));
    for (name, len) in pv {
        let sys = system[&name].clone();
        out.push(row(
            &format!("pipe.{sys}"),
            "設備",
            &name,
            len,
            "m",
            Origin::Model,
            "モデル 配管".into(),
        ));
    }
    out
}

fn poly_area(p: &[[f64; 2]]) -> f64 {
    (0..p.len())
        .map(|i| p[i][0] * p[(i + 1) % p.len()][1] - p[(i + 1) % p.len()][0] * p[i][1])
        .sum::<f64>()
        .abs()
        / 2.0
}

/// 意匠の壁(タイプ別の面積 − 開口)・床スラブ・屋根・建具(`Line`・`Size` を持たない意匠の要素)
fn arch(c: &Ctx) -> Vec<Row> {
    let d = c.doc;
    let mut out = Vec::new();
    let mut walls: std::collections::BTreeMap<String, (f64, usize)> = Default::default();
    for (w, t) in d.query::<(&WallDef, &TypeRef)>().iter() {
        let n = d.get::<Name>(t.0).map_or("壁".to_string(), |n| n.0.clone());
        let e = walls.entry(n).or_default();
        e.0 += w.length() * w.height;
        e.1 += 1;
    }
    let mut ops: std::collections::BTreeMap<&str, (f64, usize)> = Default::default();
    let mut open_area = 0.0;
    for o in d.query::<&OpeningDef>().iter() {
        let k = match o.kind {
            OpeningKind::Door => "ドア",
            OpeningKind::Window => "窓",
            OpeningKind::Shutter => "シャッター",
            OpeningKind::Void => continue,
        };
        open_area += o.width * o.height;
        let e = ops.entry(k).or_default();
        e.0 += o.width * o.height;
        e.1 += 1;
    }
    let total: f64 = walls.values().map(|v| v.0).sum();
    for (t, (a, n)) in &walls {
        // 開口は壁面積に比例して各タイプから控除する
        let a = a - open_area * a / total.max(1e-9);
        out.push(row(
            &format!("arch.wall.{t}"),
            "壁",
            &format!("壁 {t}"),
            a,
            "m²",
            Origin::Model,
            format!("モデル 壁 {n} 枚(開口控除)"),
        ));
    }
    let (mut vol, mut sa, mut ns) = (0.0, 0.0, 0);
    for s in d.query::<&SlabDef>().iter().filter(|s| s.top >= -0.01) {
        let a = poly_area(&s.outline) - s.holes.iter().map(|h| poly_area(h)).sum::<f64>();
        vol += a * s.thickness;
        sa += a;
        ns += 1;
    }
    if ns > 0 {
        out.push(row(
            "arch.slab",
            "躯体",
            "床スラブ",
            vol,
            "m³",
            Origin::Model,
            format!("モデル 床 {ns} 枚"),
        ));
        out.push(row(
            "arch.floor",
            "仕上",
            "床仕上げ",
            sa,
            "m²",
            Origin::Model,
            format!("モデル 床 {ns} 枚"),
        ));
    }
    let (mut ra, mut nr) = (0.0, 0);
    for r in d.query::<&RoofDef>().iter() {
        ra += poly_area(&r.outline);
        nr += 1;
    }
    if nr > 0 {
        out.push(row(
            "arch.roof",
            "屋根",
            "屋根(水平投影)",
            ra,
            "m²",
            Origin::Model,
            format!("モデル 屋根 {nr} 枚"),
        ));
    }
    for (k, (_, n)) in ops {
        let key = match k {
            "ドア" => "arch.door",
            "窓" => "arch.window",
            _ => "arch.shutter",
        };
        out.push(row(
            key,
            "建具",
            k,
            n as f64,
            "箇所",
            Origin::Model,
            "モデル 建具".into(),
        ));
    }
    out
}

/// RC 躯体: 根切り・山留め・コンクリート(部材別)・杭・鉄筋(径別、実形状の折れ線の長さ × 単位質量)
fn rc(c: &Ctx) -> Vec<Row> {
    let d = c.doc;
    let mut out = Vec::new();
    let ex: f64 = d
        .query::<&Excavation>()
        .iter()
        .map(|e| poly_area(&e.outline) * e.depth)
        .sum();
    if ex > 0.0 {
        out.push(row(
            "rc.excavation",
            "土工",
            "根切り",
            ex,
            "m³",
            Origin::Model,
            "モデル 根切り".into(),
        ));
    }
    let mut conc: std::collections::BTreeMap<String, (f64, usize)> = Default::default();
    let (mut shoring, mut pile) = (0.0, 0.0);
    for m in d.query::<&RcMember>().iter() {
        let l = (0..3).map(|k| (m.end[k] - m.start[k]).powi(2)).sum::<f64>().sqrt();
        match m.role.as_str() {
            "山留め" => shoring += l * m.h,
            "杭" => {
                pile += l;
                let e = conc.entry("杭".into()).or_default();
                e.0 += std::f64::consts::PI * m.w * m.w / 4.0 * l;
                e.1 += 1;
            }
            r => {
                let e = conc.entry(r.into()).or_default();
                e.0 += m.w * m.h * l;
                e.1 += 1;
            }
        }
    }
    if shoring > 0.0 {
        out.push(row(
            "rc.shoring",
            "土工",
            "山留め壁",
            shoring,
            "m²",
            Origin::Model,
            "モデル 山留め".into(),
        ));
    }
    if pile > 0.0 {
        out.push(row(
            "rc.pile",
            "基礎",
            "場所打ち杭",
            pile,
            "m",
            Origin::Model,
            "モデル 杭".into(),
        ));
    }
    for (r, (v, n)) in conc {
        out.push(row(
            &format!("rc.conc.{r}"),
            "躯体",
            &format!("コンクリート {r}"),
            v,
            "m³",
            Origin::Model,
            format!("モデル {n} 本"),
        ));
    }
    let mut bars: std::collections::BTreeMap<i64, (f64, usize)> = Default::default();
    for r in d.query::<&RebarSet>().iter() {
        let e = bars.entry((r.dia * 1000.0).round() as i64).or_default();
        e.0 += daidalos_rc::rebar::mass(&r.bars, r.dia) / 1000.0;
        e.1 += r.bars.len();
    }
    for (dia, (t, n)) in bars {
        out.push(row(
            &format!("rc.rebar.D{dia}"),
            "鉄筋",
            &format!("異形鉄筋 D{dia}"),
            t,
            "t",
            Origin::Model,
            format!("モデル {n} 本"),
        ));
    }
    out
}

/// 数量を拾う(汎用ルールと、他のプラグインが足したルール)
pub fn take(doc: &Document, section: &dyn Fn(ElementId) -> Option<String>) -> Vec<Row> {
    take_with(doc, section, &[])
}

/// 数量を拾う。`sets`(`qto.rules` で読んだ規則表)のうち、モデルに当てはまるものも使う
pub fn take_with(doc: &Document, section: &dyn Fn(ElementId) -> Option<String>, sets: &[RuleSet]) -> Vec<Row> {
    let c = Ctx { doc, section };
    let civil = skip_building(doc);
    let mut rows = if civil { Vec::new() } else { steel(&c) };
    let hit: Vec<&RuleSet> = sets.iter().filter(|s| !civil && s.applies(&c)).collect();
    if hit.iter().any(|s| s.replaces_generic) {
        for s in &hit {
            rows.extend(s.rows(&c));
        }
    } else {
        rows.extend(building(&c, civil));
        if !civil {
            rows.extend(arch(&c));
        }
        for s in &hit {
            rows.extend(s.rows(&c));
        }
    }
    rows.extend(rc(&c));
    for f in EXTRA.lock().expect("lock").iter() {
        rows.extend(f(&c));
    }
    rows
}

/// 単価マスタ(地域・時期つき)
#[derive(Clone, Debug, PartialEq)]
pub struct Master {
    pub title: String,
    pub price: HashMap<String, (String, f64)>,
}

pub fn parse_master(text: &str) -> Result<Master, String> {
    let mut m = Master {
        title: String::new(),
        price: HashMap::new(),
    };
    for l in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if let Some(t) = l.strip_prefix('#') {
            if m.title.is_empty() {
                m.title = t.trim().split('(').next().unwrap_or("").trim().into();
            }
        } else if !l.starts_with("key,") {
            let f: Vec<&str> = l.split(',').collect();
            let p = f
                .get(4)
                .and_then(|s| s.trim().parse::<f64>().ok())
                .ok_or_else(|| format!("単価マスタの行を読めません: {l}"))?;
            m.price.insert(f[0].trim().into(), (f[3].trim().into(), p));
        }
    }
    Ok(m)
}

impl Master {
    /// `other` の単価で上書きして足す(規則表に付く単価など)
    pub fn merge(&mut self, other: Master) {
        self.price.extend(other.price);
    }
}

pub fn builtin_master() -> Master {
    parse_master(include_str!("../../../catalog/prices/kanto-2026-10.csv")).expect("組み込みの単価マスタ")
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub row: Row,
    pub price: Option<f64>,
    pub amount: f64,
}

/// 概算工事費
#[derive(Clone, Debug, PartialEq)]
pub struct Estimate {
    pub items: Vec<Item>,
    pub direct: f64,
    pub overhead_rate: f64,
    pub overhead: f64,
    pub total: f64,
    pub floor_area: f64,
    pub master: String,
}

impl Estimate {
    pub fn work_total(&self, work: &str) -> f64 {
        self.items.iter().filter(|i| i.row.work == work).map(|i| i.amount).sum()
    }

    /// 工種(順序は初出順)ごとの金額
    pub fn by_work(&self) -> Vec<(String, f64)> {
        let mut v: Vec<(String, f64)> = Vec::new();
        for i in &self.items {
            match v.iter_mut().find(|w| w.0 == i.row.work) {
                Some(w) => w.1 += i.amount,
                None => v.push((i.row.work.clone(), i.amount)),
            }
        }
        v
    }

    /// 坪単価(円/坪)
    pub fn per_tsubo(&self) -> f64 {
        if self.floor_area > 0.0 {
            self.total / (self.floor_area / 3.305785)
        } else {
            0.0
        }
    }

    pub fn per_m2(&self) -> f64 {
        if self.floor_area > 0.0 {
            self.total / self.floor_area
        } else {
            0.0
        }
    }
}

/// 数量に単価を掛ける。単価のない項目は金額 0 で `price: None`
pub fn price(rows: Vec<Row>, m: &Master, overhead_rate: f64) -> Estimate {
    let items: Vec<Item> = rows
        .into_iter()
        .map(|r| {
            let p = m.price.get(&r.key).map(|p| p.1);
            Item {
                amount: p.map_or(0.0, |p| p * r.qty),
                price: p,
                row: r,
            }
        })
        .collect();
    let direct: f64 = items.iter().map(|i| i.amount).sum();
    let floor_area = items
        .iter()
        .find(|i| i.row.key == "floor.total")
        .or_else(|| {
            items
                .iter()
                .find(|i| i.row.key == "roof.main" || i.row.key == "arch.floor")
        })
        .map_or(0.0, |i| i.row.qty);
    Estimate {
        direct,
        overhead_rate,
        overhead: direct * overhead_rate,
        total: direct * (1.0 + overhead_rate),
        floor_area,
        master: m.title.clone(),
        items,
    }
}

/// 2 つの版の差(新 − 旧)。キーごとに数量差と金額差。どちらかにしかない項目も含む
pub fn diff(old: &Estimate, new: &Estimate) -> Vec<(String, f64, f64)> {
    let mut keys: Vec<String> = new.items.iter().map(|i| i.row.name.clone()).collect();
    for i in &old.items {
        if !keys.contains(&i.row.name) {
            keys.push(i.row.name.clone());
        }
    }
    let at = |e: &Estimate, k: &str| {
        e.items
            .iter()
            .find(|i| i.row.name == k)
            .map_or((0.0, 0.0), |i| (i.row.qty, i.amount))
    };
    keys.into_iter()
        .filter_map(|k| {
            let (a, b) = (at(old, &k), at(new, &k));
            ((a.1 - b.1).abs() > 0.5 || (a.0 - b.0).abs() > 1e-9).then(|| (k.clone(), b.0 - a.0, b.1 - a.1))
        })
        .collect()
}

pub(crate) fn thousands(v: f64) -> String {
    let n = v.round() as i64;
    let s = n.abs().to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    if n < 0 { format!("−{out}") } else { out }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn est() -> Estimate {
        let doc = daidalos_testkit::factory2();
        price(take(&doc, &|_| None), &builtin_master(), 0.12)
    }

    #[test]
    fn factory2_の数量はモデルから出て_面積は_3200_m2() {
        let e = est();
        let q = |k: &str| e.items.iter().find(|i| i.row.key == k).unwrap().row.qty;
        assert!((q("roof.main") - 3200.0).abs() < 1e-9);
        assert!((q("base.slab") - 640.0).abs() < 1e-9);
        assert_eq!(q("base.footing"), 45.0);
        assert_eq!(q("ext.shutter"), 2.0);
        // 外壁: 80 m × 2 + 40 m × 2 = 240 m × 12 m = 2,880 m² から開口 6.0 × 5.0 × 2 = 60 m² を引く
        assert!((q("ext.wall") - 2820.0).abs() < 1e-6, "{}", q("ext.wall"));
        // 柱: □-400×400×19 の単位重量 × 12 m × 45 本
        let w = section::lookup("□-400×400×19").unwrap().w;
        assert!((q("steel.column") - w * 12.0 * 45.0 / 1000.0).abs() < 1e-9);
        assert!((q("steel.joint") - 0.08 * (q("steel.column") + q("steel.beam"))).abs() < 1e-9);
        assert!(e.items.iter().all(|i| i.price.is_some()), "単価のない項目がある");
        assert!((e.total - e.direct * 1.12).abs() < 1e-6);
    }

    #[test]
    fn 断面を差し替えると鉄骨の金額が変わる() {
        let doc = daidalos_testkit::factory2();
        let beam = doc
            .query::<(&ElementId, &Kind)>()
            .iter()
            .find(|(_, k)| **k == Kind::Beam)
            .unwrap()
            .0;
        let e2 = price(
            take(&doc, &|i| (i == *beam).then(|| "H-400×200".to_string())),
            &builtin_master(),
            0.12,
        );
        let d = diff(&est(), &e2);
        let b = d.iter().find(|x| x.0 == "大梁 H形鋼").unwrap();
        assert!(b.2 < 0.0 && b.1 < 0.0, "{b:?}");
    }

    #[test]
    fn 桁区切り() {
        assert_eq!(thousands(45780120.0), "45,780,120");
        assert_eq!(thousands(-1234.0), "−1,234");
    }
}
