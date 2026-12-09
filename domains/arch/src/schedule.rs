//! 任意カテゴリの集計表。カテゴリ(Kind)・フィールド・並べ替え・合計を `ScheduleDef` に持ち、ドキュメントから毎回表を作る。

use std::collections::BTreeSet;

use daidalos_core::bevy_ecs::component::Component;
use daidalos_core::components::{Kind, Name};
use daidalos_core::{Document, ElementId, bevy_ecs};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::model::WallDef;

#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ScheduleDef {
    /// Kind の名前(Wall・Opening・Room など)
    pub category: String,
    pub fields: Vec<String>,
    /// 並べ替えるフィールド(空なら ID 順)
    pub sort: String,
    pub desc: bool,
    /// 合計を出すフィールド
    pub totals: Vec<String>,
}

pub fn kind_of(name: &str) -> Option<Kind> {
    Kind::ALL.into_iter().find(|k| format!("{k:?}") == name)
}

/// 要素の全 component の値を平らにした (フィールド名, 値)。`name`・`length`(壁)・`id` を足す
fn flat(doc: &Document, id: ElementId) -> Vec<(String, Value)> {
    let mut out = vec![
        ("id".to_string(), Value::from(id.0)),
        (
            "name".into(),
            Value::from(doc.get::<Name>(id).map(|n| n.0.clone()).unwrap_or_default()),
        ),
    ];
    if let Some(w) = doc.get::<WallDef>(id) {
        out.push(("length".into(), Value::from(w.length())));
    }
    for c in doc.component_names(id) {
        if let Ok(Some(Value::Object(m))) = doc.get_value(id, &c) {
            out.extend(m);
        }
    }
    out
}

/// カテゴリの要素(ID 順)
pub fn members(doc: &Document, category: &str) -> Vec<ElementId> {
    let Some(k) = kind_of(category) else { return vec![] };
    let mut v: Vec<_> = doc
        .query::<(&ElementId, &Kind)>()
        .iter()
        .filter(|(_, x)| **x == k)
        .map(|(i, _)| *i)
        .collect();
    v.sort();
    v
}

/// 選べるフィールド(カテゴリの要素が持つ名前の和集合)
pub fn available_fields(doc: &Document, category: &str) -> Vec<String> {
    let set: BTreeSet<String> = members(doc, category)
        .into_iter()
        .flat_map(|i| flat(doc, i).into_iter().map(|f| f.0))
        .collect();
    set.into_iter().collect()
}

fn show(v: &Value) -> String {
    match v {
        Value::Number(n) => n.as_f64().map_or(n.to_string(), |x| {
            if x.fract() == 0.0 {
                format!("{x:.0}")
            } else {
                format!("{x:.3}")
            }
        }),
        Value::String(s) => s.clone(),
        Value::Array(a) => a.iter().map(show).collect::<Vec<_>>().join(","),
        Value::Bool(b) => b.to_string(),
        Value::Null => String::new(),
        o => o.to_string(),
    }
}

/// 表: (列見出し, 行, 要素 ID の列)。合計があれば最後に「合計」行を足す(ID は付かない)
pub fn table(doc: &Document, s: &ScheduleDef) -> (Vec<String>, Vec<Vec<String>>, Vec<ElementId>) {
    let mut rows: Vec<(ElementId, Vec<Value>)> = members(doc, &s.category)
        .into_iter()
        .map(|i| {
            let f = flat(doc, i);
            let row = s
                .fields
                .iter()
                .map(|n| f.iter().find(|x| &x.0 == n).map_or(Value::Null, |x| x.1.clone()))
                .collect();
            (i, row)
        })
        .collect();
    if let Some(k) = s.fields.iter().position(|f| *f == s.sort) {
        rows.sort_by(|a, b| match (a.1[k].as_f64(), b.1[k].as_f64()) {
            (Some(x), Some(y)) => x.total_cmp(&y),
            _ => show(&a.1[k]).cmp(&show(&b.1[k])),
        });
        if s.desc {
            rows.reverse();
        }
    }
    let ids = rows.iter().map(|r| r.0).collect();
    let mut out: Vec<Vec<String>> = rows.iter().map(|r| r.1.iter().map(show).collect()).collect();
    if !s.totals.is_empty() {
        let mut t = vec![String::new(); s.fields.len()];
        t[0] = "合計".into();
        for (k, f) in s.fields.iter().enumerate() {
            if s.totals.contains(f) {
                t[k] = format!("{:.3}", rows.iter().filter_map(|r| r.1[k].as_f64()).sum::<f64>());
            }
        }
        out.push(t);
    }
    (s.fields.clone(), out, ids)
}

/// 保存してある集計表(名前順)
pub fn all(doc: &Document) -> Vec<(ElementId, String, ScheduleDef)> {
    let mut v: Vec<_> = doc
        .query::<(&ElementId, &Name, &ScheduleDef)>()
        .iter()
        .map(|(i, n, s)| (*i, n.0.clone(), s.clone()))
        .collect();
    v.sort_by(|a, b| a.1.cmp(&b.1));
    v
}
