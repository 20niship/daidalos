//! 統計(種類・カテゴリ・レベルごとの件数と数量の増減)と CSV。

use std::collections::BTreeMap;

use serde_json::Value;

use crate::{DocDiff, Elem, Qty, Status, kind_label};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupBy {
    Kind,
    Category,
    Level,
}

impl GroupBy {
    pub fn label(self) -> &'static str {
        match self {
            GroupBy::Kind => "種類",
            GroupBy::Category => "カテゴリ",
            GroupBy::Level => "レベル",
        }
    }

    fn of(self, e: &Elem) -> String {
        let s = match self {
            GroupBy::Kind => e.kind.map_or(String::new(), |k| kind_label(k).to_string()),
            GroupBy::Category => e.category.clone(),
            GroupBy::Level => e.level.clone(),
        };
        if s.is_empty() { "(なし)".into() } else { s }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct StatRow {
    pub group: String,
    pub added: usize,
    pub removed: usize,
    pub moved: usize,
    pub changed: usize,
    pub unchanged: usize,
    /// 旧・新の要素数
    pub count_a: usize,
    pub count_b: usize,
    pub qty_a: Qty,
    pub qty_b: Qty,
}

impl StatRow {
    pub fn delta(&self) -> Qty {
        Qty {
            length: self.qty_b.length - self.qty_a.length,
            area: self.qty_b.area - self.qty_a.area,
            volume: self.qty_b.volume - self.qty_a.volume,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stats {
    pub rows: Vec<StatRow>,
    pub total: StatRow,
}

pub fn stats(d: &DocDiff, by: GroupBy) -> Stats {
    let mut m: BTreeMap<String, StatRow> = BTreeMap::new();
    let mut total = StatRow {
        group: "合計".into(),
        ..Default::default()
    };
    let mut add = |g: String, f: &dyn Fn(&mut StatRow)| {
        f(m.entry(g.clone()).or_insert_with(|| StatRow {
            group: g,
            ..Default::default()
        }));
        f(&mut total);
    };
    for e in &d.a {
        add(by.of(e), &|r| {
            r.count_a += 1;
            r.qty_a += e.qty;
        });
    }
    for e in &d.b {
        add(by.of(e), &|r| {
            r.count_b += 1;
            r.qty_b += e.qty;
        });
    }
    for (e, s) in d.b.iter().filter_map(|e| d.status_b(e.id).map(|s| (e, s))).chain(
        d.removed
            .iter()
            .filter_map(|k| d.elem_a(*k).map(|e| (e, Status::Removed))),
    ) {
        add(by.of(e), &|r| match s {
            Status::Added => r.added += 1,
            Status::Removed => r.removed += 1,
            Status::Moved => r.moved += 1,
            Status::Changed => r.changed += 1,
            Status::Unchanged => r.unchanged += 1,
        });
    }
    Stats {
        rows: m.into_values().collect(),
        total,
    }
}

fn q(s: &str) -> String {
    if s.contains([',', '"', '\n']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

fn short(v: &Option<Value>) -> String {
    match v {
        None => "(なし)".into(),
        Some(v) => v.to_string(),
    }
}

/// 差分の CSV(要素・状態・旧値・新値・移動距離)。1 要素 1 行(変更は項目ごとに 1 行)
pub fn csv(d: &DocDiff) -> String {
    let mut o = String::from(
        "状態,種類,カテゴリ,名前,レベル,旧ID,新ID,項目,旧値,新値,移動距離mm,移動X mm,移動Y mm,移動Z mm,対応づけ\n",
    );
    let mut row = |st: &str,
                   e: &Elem,
                   a: Option<&Elem>,
                   item: &str,
                   old: &str,
                   new: &str,
                   mv: Option<([f64; 3], f64)>,
                   by: &str| {
        let (ida, idb) = match st {
            "追加" => (String::new(), e.id.0.to_string()),
            "削除" => (e.id.0.to_string(), String::new()),
            _ => (a.map_or(String::new(), |a| a.id.0.to_string()), e.id.0.to_string()),
        };
        let mmv = |v: f64| format!("{:.1}", v * 1000.0);
        let (dist, x, y, z) = mv.map_or(Default::default(), |(v, dd)| (mmv(dd), mmv(v[0]), mmv(v[1]), mmv(v[2])));
        o += &format!(
            "{st},{},{},{},{},{ida},{idb},{},{},{},{dist},{x},{y},{z},{by}\n",
            q(&e.kind.map_or(String::new(), |k| kind_label(k).to_string())),
            q(&e.category),
            q(&e.name),
            q(&e.level),
            q(item),
            q(old),
            q(new),
        );
    };
    for k in &d.added {
        if let Some(e) = d.elem_b(*k) {
            row("追加", e, None, "", "", "", None, "");
        }
    }
    for k in &d.removed {
        if let Some(e) = d.elem_a(*k) {
            row("削除", e, None, "", "", "", None, "");
        }
    }
    for m in &d.moved {
        if let (Some(e), a) = (d.elem_b(m.pair.b), d.elem_a(m.pair.a)) {
            let by = d.matched_by.get(&m.pair.b).map_or("", |x| x.1.label());
            if m.dist > 0.0 {
                row(
                    "移動",
                    e,
                    a,
                    "位置",
                    &fmt3(m.from),
                    &fmt3(m.to),
                    Some((m.delta, m.dist)),
                    by,
                );
            }
            if m.rot.abs() > 0.0 {
                row(
                    "移動",
                    e,
                    a,
                    "回転(度)",
                    "",
                    &format!("{:+.2}", m.rot.to_degrees()),
                    None,
                    by,
                );
            }
        }
    }
    for (p, c) in &d.changed {
        let (Some(e), a) = (d.elem_b(p.b), d.elem_a(p.a)) else {
            continue;
        };
        let by = d.matched_by.get(&p.b).map_or("", |x| x.1.label());
        if let Some((x, y)) = &c.name {
            row("変更", e, a, "名前", x, y, None, by);
        }
        if let Some((x, y)) = &c.category {
            row("変更", e, a, "カテゴリ", x, y, None, by);
        }
        if let Some((x, y)) = &c.level {
            row("変更", e, a, "レベル", x, y, None, by);
        }
        if let Some((x, y)) = &c.shape {
            row("変更", e, a, "外形寸法", &fmt3(*x), &fmt3(*y), None, by);
        }
        for pc in &c.props {
            row("変更", e, a, &pc.component, &short(&pc.old), &short(&pc.new), None, by);
        }
    }
    o
}

fn fmt3(v: [f64; 3]) -> String {
    format!("({:.3} {:.3} {:.3})", v[0], v[1], v[2])
}

/// 統計の CSV
pub fn stats_csv(s: &Stats, by: GroupBy) -> String {
    let mut o = format!(
        "{},追加,削除,移動,変更,変更なし,旧件数,新件数,延長増減m,面積増減m2,体積増減m3\n",
        by.label()
    );
    for r in s.rows.iter().chain(Some(&s.total)) {
        let d = r.delta();
        o += &format!(
            "{},{},{},{},{},{},{},{},{:.2},{:.2},{:.3}\n",
            q(&r.group),
            r.added,
            r.removed,
            r.moved,
            r.changed,
            r.unchanged,
            r.count_a,
            r.count_b,
            d.length,
            d.area,
            d.volume
        );
    }
    o
}
