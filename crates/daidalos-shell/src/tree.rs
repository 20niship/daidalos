//! プロジェクトブラウザのツリー(egui 非依存)。レベル・ビュー・シート・ファミリ・グループ。

use std::collections::BTreeMap;

use daidalos_core::Document;
use daidalos_core::components::{Category, Elevation, Family, Kind, Name};

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub label: String,
    pub children: Vec<Node>,
}

fn node(label: impl Into<String>, children: Vec<Node>) -> Node {
    Node {
        label: label.into(),
        children,
    }
}

pub fn browser(doc: &Document) -> Vec<Node> {
    let mut levels: Vec<(f64, String)> = doc
        .query::<(&Kind, &Name, &Elevation)>()
        .iter()
        .filter(|(k, ..)| **k == Kind::Level)
        .map(|(_, n, e)| (e.0, n.0.clone()))
        .collect();
    levels.sort_by(|a, b| a.0.total_cmp(&b.0));

    let views: Vec<Node> = daidalos_view::views(doc)
        .into_iter()
        .map(|(_, name, _)| node(name, vec![]))
        .collect();

    let mut families: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (k, n, f) in doc.query::<(&Kind, &Name, &Family)>().iter() {
        if *k == Kind::Type {
            families.entry(f.0.clone()).or_default().push(n.0.clone());
        }
    }

    let mut groups: BTreeMap<String, usize> = BTreeMap::new();
    for c in doc.query::<&Category>().iter() {
        *groups.entry(c.0.clone()).or_default() += 1;
    }

    vec![
        node(
            "レベル",
            levels
                .into_iter()
                .map(|(z, n)| node(format!("{n}  {z:+.1} m"), vec![]))
                .collect(),
        ),
        node("ビュー", views),
        // ponytail: シートは図面出力(M8 以降)まで空
        node("シート", vec![node("(なし)", vec![])]),
        node(
            "ファミリ",
            families
                .into_iter()
                .map(|(f, mut t)| {
                    t.sort();
                    node(f, t.into_iter().map(|n| node(n, vec![])).collect())
                })
                .collect(),
        ),
        node(
            "グループ",
            groups
                .into_iter()
                .map(|(c, n)| node(format!("{c}({n})"), vec![]))
                .collect(),
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn factory2_のツリー() {
        let doc = daidalos_testkit::factory2();
        let t = browser(&doc);
        assert_eq!(
            t.iter().map(|n| n.label.as_str()).collect::<Vec<_>>(),
            ["レベル", "ビュー", "シート", "ファミリ", "グループ"]
        );
        let levels: Vec<_> = t[0].children.iter().map(|n| n.label.as_str()).collect();
        assert!(levels[0].starts_with("1FL") && levels.len() >= 2, "{levels:?}");
        assert!(!t[3].children.is_empty(), "ファミリがある");
        assert!(t[4].children.iter().any(|n| n.label.starts_with("構造柱")));
    }
}
