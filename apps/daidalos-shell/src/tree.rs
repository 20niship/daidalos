//! プロジェクトブラウザのツリー(egui 非依存)。レベル・ビュー・シート・ファミリ・グループ。

use std::collections::BTreeMap;

use daidalos_core::components::{Category, Elevation, Family, Kind, Level, Name};
use daidalos_core::{Document, ElementId};

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub label: String,
    pub children: Vec<Node>,
    /// クリックで選ぶ要素(あれば)
    pub id: Option<ElementId>,
    /// ビュー・ビューテンプレートの要素(ダブルクリック・右クリック・ドラッグの対象)
    pub vref: Option<VRef>,
    /// クリックで実行するコマンド(`ID` か `ID {JSON}`)。Prospector のサンプルラインなど
    pub cmd: Option<String>,
    /// 右クリックメニュー(表示名, コマンド)
    pub menu: Vec<(String, String)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VRef {
    View(ElementId),
    Template(ElementId),
    Sheet(ElementId),
}

/// 検索語を含む葉と、それを含む枝だけに絞る
pub fn prune(nodes: &[Node], q: &str) -> Vec<Node> {
    let q = q.to_lowercase();
    nodes.iter().filter_map(|n| prune1(n, &q)).collect()
}

fn prune1(n: &Node, q: &str) -> Option<Node> {
    if n.label.to_lowercase().contains(q) {
        return Some(n.clone());
    }
    let kids: Vec<Node> = n.children.iter().filter_map(|c| prune1(c, q)).collect();
    (!kids.is_empty()).then(|| Node {
        children: kids,
        ..n.clone()
    })
}

fn sheet_nodes(doc: &Document) -> Node {
    node(
        "シート",
        daidalos_view::sheet::sheets(doc)
            .into_iter()
            .map(|(id, name, s)| Node {
                vref: Some(VRef::Sheet(id)),
                ..node(format!("{} - {name}", s.number), vec![])
            })
            .collect(),
    )
}

/// ビューを種類ごとにまとめた「ビュー」と、「ビューテンプレート」(Revit のブラウザの形)
fn view_nodes(doc: &Document) -> Vec<Node> {
    let mut groups: Vec<(&'static str, Vec<Node>)> = Vec::new();
    for (id, name, d) in daidalos_view::views(doc) {
        let n = Node {
            vref: Some(VRef::View(id)),
            ..node(name, vec![])
        };
        let k = d.kind.label();
        match groups.iter_mut().find(|g| g.0 == k) {
            Some(g) => g.1.push(n),
            None => groups.push((k, vec![n])),
        }
    }
    let mut out = vec![node("ビュー", groups.into_iter().map(|(k, v)| node(k, v)).collect())];
    let tpls: Vec<Node> = daidalos_view::templates(doc)
        .into_iter()
        .map(|(id, n, _)| Node {
            vref: Some(VRef::Template(id)),
            ..node(n, vec![])
        })
        .collect();
    out.push(node("ビューテンプレート", tpls));
    out
}

pub(crate) fn node(label: impl Into<String>, children: Vec<Node>) -> Node {
    Node {
        label: label.into(),
        children,
        id: None,
        vref: None,
        cmd: None,
        menu: vec![],
    }
}

pub(crate) fn leaf(label: impl Into<String>, id: ElementId) -> Node {
    Node {
        id: Some(id),
        ..node(label, vec![])
    }
}

/// 意匠のプロジェクトブラウザ: レベル → カテゴリ → 要素(クリックで選択)。続けてビュー・建具表・壁タイプ
pub fn arch_browser(doc: &Document) -> Vec<Node> {
    let mut levels: Vec<(f64, ElementId, String)> = doc
        .query::<(&ElementId, &Kind, &Name, &Elevation)>()
        .iter()
        .filter(|(_, k, ..)| **k == Kind::Level)
        .map(|(i, _, n, e)| (e.0, *i, n.0.clone()))
        .collect();
    levels.sort_by(|a, b| a.0.total_cmp(&b.0));
    let cats = [
        (Kind::Wall, "壁"),
        (Kind::Opening, "開口"),
        (Kind::Slab, "床"),
        (Kind::Room, "室"),
        (Kind::Roof, "屋根"),
    ];
    let levels: Vec<Node> = levels
        .into_iter()
        .map(|(z, lv, name)| {
            let mut kids = Vec::new();
            for (kind, label) in cats {
                let mut items: Vec<(ElementId, String)> = doc
                    .query::<(&ElementId, &Kind, &Name, &Level)>()
                    .iter()
                    .filter(|(_, k, _, l)| **k == kind && l.0 == lv)
                    .map(|(i, _, n, _)| (*i, n.0.clone()))
                    .collect();
                items.sort();
                if !items.is_empty() {
                    kids.push(node(label, items.into_iter().map(|(i, n)| leaf(n, i)).collect()));
                }
            }
            node(format!("{name}  {z:+.1} m"), kids)
        })
        .collect();
    let mut out = vec![node("レベル", levels)];
    out.extend(view_nodes(doc));
    out.push(sheet_nodes(doc));
    let mut sch = vec![node("建具表", vec![])];
    sch.extend(
        daidalos_arch::schedule::all(doc)
            .into_iter()
            .map(|(i, n, _)| leaf(n, i)),
    );
    out.push(node("集計", sch));
    out.push(node(
        "壁タイプ",
        doc.query::<(&ElementId, &Kind, &Name)>()
            .iter()
            .filter(|(i, k, _)| **k == Kind::Type && doc.get::<daidalos_arch::WallType>(**i).is_some())
            .map(|(i, _, n)| leaf(n.0.clone(), *i))
            .collect(),
    ));
    out
}

pub fn browser(doc: &Document) -> Vec<Node> {
    let mut levels: Vec<(f64, String)> = doc
        .query::<(&Kind, &Name, &Elevation)>()
        .iter()
        .filter(|(k, ..)| **k == Kind::Level)
        .map(|(_, n, e)| (e.0, n.0.clone()))
        .collect();
    levels.sort_by(|a, b| a.0.total_cmp(&b.0));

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

    let mut out = vec![node(
        "レベル",
        levels
            .into_iter()
            .map(|(z, n)| node(format!("{n}  {z:+.1} m"), vec![]))
            .collect(),
    )];
    out.extend(view_nodes(doc));
    out.extend([
        sheet_nodes(doc),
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
    ]);
    out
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
            [
                "レベル",
                "ビュー",
                "ビューテンプレート",
                "シート",
                "ファミリ",
                "グループ"
            ]
        );
        let levels: Vec<_> = t[0].children.iter().map(|n| n.label.as_str()).collect();
        assert!(levels[0].starts_with("1FL") && levels.len() >= 2, "{levels:?}");
        assert!(!t[4].children.is_empty(), "ファミリがある");
        assert!(t[5].children.iter().any(|n| n.label.starts_with("構造柱")));
    }

    #[test]
    fn ビューは種類ごとに並び_検索で絞れる() {
        let mut doc = daidalos_testkit::factory2();
        let d = daidalos_view::new_view_def("天井伏図", 0.0, None, 0.0);
        let v = daidalos_view::save_view(&mut doc, "RCP-1", d.clone());
        let t = daidalos_view::create_template(&mut doc, "躯体", d);
        let tree = browser(&doc);
        let views = &tree[1];
        assert_eq!(views.children[0].label, "天井伏図");
        assert_eq!(views.children[0].children[0].vref, Some(VRef::View(v)));
        assert_eq!(tree[2].children[0].vref, Some(VRef::Template(t)));
        let hit = prune(&tree, "rcp");
        assert_eq!(hit.len(), 1);
        assert_eq!(hit[0].children[0].children[0].label, "RCP-1");
    }
}
