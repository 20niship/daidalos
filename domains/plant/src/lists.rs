//! 機器リスト・配管リスト・配管 MTO・鉄骨リストと、その CSV。積算(qto)の数量ルールにも MTO を足す。

use std::collections::BTreeMap;

use daidalos_core::components::{Kind, Name};
use daidalos_core::{Document, ElementId};
use daidalos_qto::{Ctx, Origin, Row};
use daidalos_testkit::{Line, Section};

use crate::build::{len, od_mm, pipe_kg_per_m, sub};
use crate::model::*;

pub const EQUIP_CLASSES: [&str; 8] = ["column", "reactor", "tank", "hx", "hdrum", "vdrum", "pump", "comp"];

pub fn cls_label(cls: &str) -> &'static str {
    match cls {
        "column" => "塔",
        "reactor" => "反応器",
        "tank" => "タンク",
        "hx" => "熱交換器",
        "hdrum" | "vdrum" => "ドラム",
        "pump" => "ポンプ",
        "comp" => "圧縮機",
        _ => "その他",
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct EquipRow {
    pub id: ElementId,
    pub tag: String,
    pub cls: String,
    pub service: String,
    pub dim: String,
    pub design: String,
    pub material: String,
    pub kg: f64,
    pub kw: f64,
    pub nozzles: usize,
}

/// 機器リスト(符号順)
pub fn equip_list(doc: &Document) -> Vec<EquipRow> {
    let mut nz: BTreeMap<String, usize> = BTreeMap::new();
    for n in doc.query::<&Nozzle>().iter() {
        *nz.entry(n.equip.clone()).or_default() += 1;
    }
    let get = |p: &Part, k: &str| p.attrs.get(k).cloned().unwrap_or_default();
    let num = |p: &Part, k: &str| p.attrs.get(k).and_then(|s| s.parse().ok()).unwrap_or(0.0);
    let mut v: Vec<EquipRow> = doc
        .query::<(&ElementId, &Part)>()
        .iter()
        .filter(|(_, p)| EQUIP_CLASSES.contains(&p.cls.as_str()) && !p.tag.is_empty())
        .map(|(i, p)| EquipRow {
            id: *i,
            tag: p.tag.clone(),
            cls: p.cls.clone(),
            service: get(p, "svc"),
            dim: get(p, "dim"),
            design: get(p, "dp"),
            material: get(p, "mat"),
            kg: num(p, "kg"),
            kw: num(p, "kw"),
            nozzles: nz.get(&p.tag).copied().unwrap_or(0),
        })
        .collect();
    v.sort_by(|a, b| a.tag.cmp(&b.tag));
    v
}

#[derive(Clone, Debug, PartialEq)]
pub struct LineRow {
    pub no: String,
    pub spec: String,
    pub dn: f64,
    pub fluid: String,
    pub from: String,
    pub to: String,
    pub insul: String,
    pub temp: f64,
    pub press: f64,
    pub length: f64,
    pub elbows: usize,
    pub tees: usize,
    pub valves: usize,
    pub supports: usize,
}

/// 配管リスト(ライン番号順)
pub fn line_list(doc: &Document) -> Vec<LineRow> {
    let mut m: BTreeMap<String, LineRow> = BTreeMap::new();
    for (i, p, pi) in doc.query::<(&ElementId, &Part, &PipeInfo)>().iter() {
        let r = m.entry(pi.line.clone()).or_insert_with(|| LineRow {
            no: pi.line.clone(),
            spec: pi.spec.clone(),
            dn: pi.dn,
            fluid: pi.fluid.clone(),
            from: pi.from.clone(),
            to: pi.to.clone(),
            insul: pi.insul.clone(),
            temp: pi.temp,
            press: pi.press,
            length: 0.0,
            elbows: 0,
            tees: 0,
            valves: 0,
            supports: 0,
        });
        match p.cls.as_str() {
            "pipe" => r.length += doc.get::<Line>(*i).map_or(0.0, |l| len(sub(l.end, l.start))),
            "elbow" => r.elbows += 1,
            "tee" | "tap" => r.tees += 1,
            "valve" => r.valves += 1,
            "support" => r.supports += 1,
            _ => {}
        }
    }
    m.into_values().collect()
}

#[derive(Clone, Debug, PartialEq)]
pub struct MtoRow {
    pub key: String,
    pub item: String,
    pub desc: String,
    pub dn: f64,
    pub qty: f64,
    pub unit: &'static str,
    pub kg: f64,
}

fn valve_kg(t: &str, dn: f64) -> f64 {
    let k = match t {
        "ctrl" => 0.0038,
        "globe" => 0.0030,
        "check" => 0.0022,
        "ball" => 0.0016,
        "psv" => 0.0028,
        _ => 0.0027,
    };
    k * dn * dn
}

/// 配管 MTO(品目・呼び径ごとの数量と重量)。直管は直管の長さの合計、継手と弁は個数、フランジは弁 2 枚・ノズル接続 1 枚
pub fn mto(doc: &Document) -> Vec<MtoRow> {
    let mut m: BTreeMap<(String, String, i64), (f64, f64)> = BTreeMap::new();
    let mut put = |item: &str, desc: String, dn: f64, q: f64, kg: f64| {
        let e = m.entry((item.to_string(), desc, dn as i64)).or_default();
        e.0 += q;
        e.1 += kg;
    };
    let mut nozzle_joints = 0usize;
    let nz: Vec<String> = doc
        .query::<&Nozzle>()
        .iter()
        .map(|n| format!("{}.{}", n.equip, n.mark))
        .collect();
    let mut seen = std::collections::BTreeSet::new();
    for (i, p, pi) in doc.query::<(&ElementId, &Part, &PipeInfo)>().iter() {
        let _ = i;
        if seen.insert(pi.line.clone()) {
            nozzle_joints += [&pi.from, &pi.to].iter().filter(|e| nz.contains(e)).count();
            if nz.contains(&pi.from) {
                put(
                    "フランジ",
                    format!("WN {} {}A", rating_of(doc, &pi.from), pi.dn),
                    pi.dn,
                    1.0,
                    0.00036 * pi.dn * pi.dn,
                );
            }
            if nz.contains(&pi.to) {
                put(
                    "フランジ",
                    format!("WN {} {}A", rating_of(doc, &pi.to), pi.dn),
                    pi.dn,
                    1.0,
                    0.00036 * pi.dn * pi.dn,
                );
            }
        }
        let od = od_mm(pi.dn) / 1e3;
        match p.cls.as_str() {
            "pipe" => {
                let l = doc.get::<Line>(*i).map_or(0.0, |l| len(sub(l.end, l.start)));
                put(
                    "直管",
                    format!("{} {}A", pi.spec, pi.dn),
                    pi.dn,
                    l,
                    l * pipe_kg_per_m(pi.dn),
                );
            }
            "elbow" => put(
                "エルボ 90° LR",
                format!("{} {}A", pi.spec, pi.dn),
                pi.dn,
                1.0,
                pipe_kg_per_m(pi.dn) * 1.5 * od * 1.9,
            ),
            "tee" => put(
                "ティー",
                format!("{} {}A", pi.spec, pi.dn),
                pi.dn,
                1.0,
                pipe_kg_per_m(pi.dn) * od * 3.5,
            ),
            "tap" => put(
                "取り出し口(タップ)",
                format!("{} {}A", pi.spec, pi.dn),
                pi.dn,
                1.0,
                pipe_kg_per_m(pi.dn) * od * 1.5,
            ),
            "reducer" => put(
                "レジューサ",
                format!(
                    "{} {}A×{}A",
                    pi.spec,
                    p.attrs.get("dn_from").map_or("?", String::as_str),
                    pi.dn
                ),
                pi.dn,
                1.0,
                pipe_kg_per_m(pi.dn) * od * 2.0,
            ),
            "valve" => {
                let t = p.attrs.get("type").map_or("gate", String::as_str);
                put(
                    &format!("弁 {}", valve_label(t)),
                    format!("{} {}A", pi.spec, pi.dn),
                    pi.dn,
                    1.0,
                    valve_kg(t, pi.dn),
                );
                put(
                    "フランジ",
                    format!("WN 150 {}A(弁用)", pi.dn),
                    pi.dn,
                    2.0,
                    2.0 * 0.00036 * pi.dn * pi.dn,
                );
            }
            "support" => put("配管サポート", format!("{}A", pi.dn), pi.dn, 1.0, 8.0 + pi.dn * 0.05),
            _ => {}
        }
    }
    let _ = nozzle_joints;
    let mut out: Vec<MtoRow> = m
        .into_iter()
        .map(|((item, desc, dn), (q, kg))| {
            let unit = if item == "直管" { "m" } else { "個" };
            MtoRow {
                key: format!("plp.{}.{}", key_of(&item), dn),
                item,
                desc,
                dn: dn as f64,
                qty: q,
                unit,
                kg,
            }
        })
        .collect();
    // ボルト・ガスケットはフランジ 1 枚ごとの 1 組
    let fl: f64 = out.iter().filter(|r| r.item == "フランジ").map(|r| r.qty).sum();
    if fl > 0.0 {
        out.push(MtoRow {
            key: "plp.gasket.0".into(),
            item: "ガスケット・ボルト組".into(),
            desc: "渦巻形ガスケット + スタッドボルト".into(),
            dn: 0.0,
            qty: (fl / 2.0).ceil(),
            unit: "組",
            kg: fl / 2.0 * 3.0,
        });
    }
    out
}

fn rating_of(doc: &Document, tag: &str) -> String {
    doc.query::<&Nozzle>()
        .iter()
        .find(|n| format!("{}.{}", n.equip, n.mark) == tag)
        .map_or("150".into(), |n| format!("{}#", n.rating))
}

pub fn valve_label(t: &str) -> &'static str {
    match t {
        "gate" => "ゲート",
        "globe" => "グローブ",
        "check" => "チェック",
        "ball" => "ボール",
        "ctrl" => "調節",
        "psv" => "安全",
        _ => "その他",
    }
}

fn key_of(item: &str) -> &'static str {
    match item {
        "直管" => "pipe",
        "エルボ 90° LR" => "elbow",
        "ティー" => "tee",
        "取り出し口(タップ)" => "tap",
        "レジューサ" => "reducer",
        "フランジ" => "flange",
        "配管サポート" => "support",
        i if i.starts_with("弁 ゲート") => "valve.gate",
        i if i.starts_with("弁 グローブ") => "valve.globe",
        i if i.starts_with("弁 チェック") => "valve.check",
        i if i.starts_with("弁 ボール") => "valve.ball",
        i if i.starts_with("弁 調節") => "valve.ctrl",
        i if i.starts_with("弁 安全") => "valve.psv",
        _ => "misc",
    }
}

/// 積算に足す配管 MTO の数量ルール(配管・継手・弁・サポート。直管は呼び径ごとに m)
pub fn qto_rule(c: &Ctx) -> Vec<Row> {
    let mut by: BTreeMap<String, Row> = BTreeMap::new();
    for r in mto(c.doc) {
        let e = by.entry(r.key.clone()).or_insert_with(|| Row {
            key: r.key.clone(),
            work: "プラント配管".into(),
            name: if r.dn > 0.0 {
                format!("{} {:.0}A", r.item, r.dn)
            } else {
                r.item.clone()
            },
            qty: 0.0,
            unit: r.unit.into(),
            origin: Origin::Model,
            note: "配管 MTO".into(),
        });
        e.qty += r.qty;
    }
    by.into_values().collect()
}

/// 鉄骨リスト: 符号ごとの断面・本数・長さ・重量
#[derive(Clone, Debug, PartialEq)]
pub struct SteelRow {
    pub mark: String,
    pub sec: String,
    pub count: usize,
    pub length: f64,
    pub kg: f64,
}

pub fn steel_list(doc: &Document) -> Vec<SteelRow> {
    let mut m: BTreeMap<(String, String), SteelRow> = BTreeMap::new();
    for (p, l, s, k) in doc.query::<(&Part, &Line, &Section, &Kind)>().iter() {
        if p.cls != "steel" || !matches!(k, Kind::Column | Kind::Beam | Kind::Brace) {
            continue;
        }
        let w = daidalos_struct::section::lookup(&s.0).map_or(0.0, |p| p.w);
        let l = len(sub(l.end, l.start));
        let e = m.entry((p.tag.clone(), s.0.clone())).or_insert_with(|| SteelRow {
            mark: p.tag.clone(),
            sec: s.0.clone(),
            count: 0,
            length: 0.0,
            kg: 0.0,
        });
        e.count += 1;
        e.length += l;
        e.kg += w * l;
    }
    m.into_values().collect()
}

fn q(s: &str) -> String {
    if s.contains([',', '"', '\n']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.into()
    }
}

fn csv(head: &[&str], rows: Vec<Vec<String>>) -> String {
    let mut s = head.join(",") + "\n";
    for r in rows {
        s += &r.iter().map(|c| q(c)).collect::<Vec<_>>().join(",");
        s.push('\n');
    }
    s
}

pub fn equip_csv(doc: &Document) -> String {
    csv(
        &[
            "tag",
            "class",
            "service",
            "dimension",
            "design_PT",
            "material",
            "mass_kg",
            "power_kW",
            "nozzles",
        ],
        equip_list(doc)
            .into_iter()
            .map(|e| {
                vec![
                    e.tag,
                    cls_label(&e.cls).into(),
                    e.service,
                    e.dim,
                    e.design,
                    e.material,
                    format!("{:.0}", e.kg),
                    format!("{:.1}", e.kw),
                    e.nozzles.to_string(),
                ]
            })
            .collect(),
    )
}

pub fn line_csv(doc: &Document) -> String {
    csv(
        &[
            "line_no",
            "spec",
            "DN",
            "fluid",
            "from",
            "to",
            "insulation",
            "temp_C",
            "press_kPaG",
            "length_m",
            "elbows",
            "tees",
            "valves",
            "supports",
        ],
        line_list(doc)
            .into_iter()
            .map(|l| {
                vec![
                    l.no,
                    l.spec,
                    format!("{:.0}", l.dn),
                    l.fluid,
                    l.from,
                    l.to,
                    l.insul,
                    format!("{:.0}", l.temp),
                    format!("{:.0}", l.press),
                    format!("{:.2}", l.length),
                    l.elbows.to_string(),
                    l.tees.to_string(),
                    l.valves.to_string(),
                    l.supports.to_string(),
                ]
            })
            .collect(),
    )
}

pub fn mto_csv(doc: &Document) -> String {
    csv(
        &["item", "description", "DN", "qty", "unit", "mass_kg"],
        mto(doc)
            .into_iter()
            .map(|r| {
                vec![
                    r.item,
                    r.desc,
                    format!("{:.0}", r.dn),
                    format!("{:.2}", r.qty),
                    r.unit.into(),
                    format!("{:.1}", r.kg),
                ]
            })
            .collect(),
    )
}

pub fn steel_csv(doc: &Document) -> String {
    csv(
        &["mark", "section", "count", "length_m", "mass_kg"],
        steel_list(doc)
            .into_iter()
            .map(|r| {
                vec![
                    r.mark,
                    r.sec,
                    r.count.to_string(),
                    format!("{:.2}", r.length),
                    format!("{:.0}", r.kg),
                ]
            })
            .collect(),
    )
}

/// 要素の名前
pub fn name_of(doc: &Document, id: ElementId) -> String {
    doc.get::<Name>(id).map_or(id.to_string(), |n| n.0.clone())
}
