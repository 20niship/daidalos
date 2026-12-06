//! インスペクタの中身(egui 非依存)。選択から「型セレクタ・グループ・フィールド」を作る。
//! 複数選択で値が違えば `Mixed`(画面では「<複数>」)。編集は「適用」で 1 つの Tx にする。

use std::collections::BTreeMap;

use daidalos_command::kind_label;
use daidalos_core::components::{Kind, Name};
use daidalos_core::{Document, ElementId};
use daidalos_testkit::{H_SECTIONS, Section};

#[derive(Clone, Debug, PartialEq)]
pub enum Val {
    One(String),
    Mixed,
}

impl Val {
    pub fn text(&self) -> &str {
        match self {
            Val::One(s) => s,
            Val::Mixed => "<複数>",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    pub label: &'static str,
    pub value: Val,
    /// 選択肢(あれば編集できる)。値を選んで「適用」するとコマンドが走る
    pub choices: Vec<String>,
    /// 適用で呼ぶコマンドと、その引数名
    pub apply: Option<(&'static str, &'static str)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub title: &'static str,
    /// 提供元のプラグイン ID(グループの右端に出す)
    pub plugin: &'static str,
    pub fields: Vec<Field>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Model {
    /// タイプセレクタの表示(`梁 × 3`)
    pub summary: String,
    /// 種類ごとの数(フィルタボックスの選択肢)
    pub kinds: Vec<(String, usize)>,
    pub groups: Vec<Group>,
}

fn common(vals: impl Iterator<Item = String>) -> Val {
    let mut it = vals;
    let Some(first) = it.next() else { return Val::Mixed };
    if it.all(|v| v == first) {
        Val::One(first)
    } else {
        Val::Mixed
    }
}

/// フィルタボックスで種類を絞った選択
pub fn narrowed(doc: &Document, sel: &[ElementId], filter: Option<&str>) -> Vec<ElementId> {
    sel.iter()
        .copied()
        .filter(|id| filter.is_none_or(|f| doc.get::<Kind>(*id).is_some_and(|k| format!("{k:?}") == f)))
        .collect()
}

/// 選択が空なら `None`(ワークスペースの既定の内容を出す)
pub fn build(doc: &Document, sel: &[ElementId], filter: Option<&str>) -> Option<Model> {
    if sel.is_empty() {
        return None;
    }
    let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
    for id in sel {
        if let Some(k) = doc.get::<Kind>(*id) {
            *kinds.entry(format!("{k:?}")).or_default() += 1;
        }
    }
    let ids = narrowed(doc, sel, filter);
    let kind_of = |id: &ElementId| doc.get::<Kind>(*id).map_or("?".to_string(), |k| format!("{k:?}"));
    let kind_val = common(ids.iter().map(kind_of));
    let summary = match &kind_val {
        Val::One(k) => format!("{} × {}", kind_label(k), ids.len()),
        Val::Mixed => format!("複数の種類 × {}", ids.len()),
    };
    let mut groups = vec![Group {
        title: "一般",
        plugin: "core",
        fields: vec![
            Field {
                label: "名前",
                value: common(
                    ids.iter()
                        .map(|id| doc.get::<Name>(*id).map_or(String::new(), |n| n.0.clone())),
                ),
                choices: vec![],
                apply: None,
            },
            Field {
                label: "種類",
                value: match &kind_val {
                    Val::One(k) => Val::One(kind_label(k).to_string()),
                    Val::Mixed => Val::Mixed,
                },
                choices: vec![],
                apply: None,
            },
        ],
    }];
    // 梁の断面だけが最初の実データ(struct.section)。他の component は M8 以降で足す
    let beams: Vec<&ElementId> = ids
        .iter()
        .filter(|id| doc.get::<Kind>(**id) == Some(&Kind::Beam))
        .collect();
    if !beams.is_empty() && beams.len() == ids.len() {
        groups.push(Group {
            title: "構造",
            plugin: "dd.struct",
            fields: vec![Field {
                label: "断面",
                value: common(beams.iter().map(|id| {
                    doc.get_inherited::<Section>(**id)
                        .map_or(String::new(), |s| s.0.clone())
                })),
                choices: H_SECTIONS.iter().map(|s| s.0.to_string()).collect(),
                apply: Some(("struct.section", "section")),
            }],
        });
    }
    Some(Model {
        summary,
        kinds: kinds.into_iter().collect(),
        groups,
    })
}

/// 状態チップ
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chip {
    Ok,
    Adjust,
    Ng,
    Over,
    Fit,
    Tight,
}

impl Chip {
    pub fn label(self) -> &'static str {
        match self {
            Chip::Ok => "OK",
            Chip::Adjust => "要調整",
            Chip::Ng => "NG",
            Chip::Over => "超過",
            Chip::Fit => "適合",
            Chip::Tight => "余裕小",
        }
    }
}

/// 何も選んでいないとき、ワークスペースごとに出す内容(数値はダミー)。(見出し, [(項目, 値, チップ)])
pub type IdleRow = (&'static str, &'static str, Option<Chip>);

pub fn idle(ws: &str) -> (&'static str, Vec<IdleRow>) {
    match ws {
        "mep" => (
            "系統 SA-1",
            vec![
                ("風量", "4,200 m³/h", None),
                ("圧損", "182 Pa", Some(Chip::Fit)),
                ("流速", "7.8 m/s", Some(Chip::Tight)),
            ],
        ),
        "elec" => (
            "受変電設備",
            vec![
                ("契約電力", "420 kW", None),
                ("変圧器", "500 kVA", Some(Chip::Ok)),
                ("需要率", "78 %", Some(Chip::Tight)),
            ],
        ),
        "struct" => (
            "構造",
            vec![
                ("検定比 最大", "0.86", Some(Chip::Ok)),
                ("層間変形角", "1/310", Some(Chip::Fit)),
            ],
        ),
        "arch" => (
            "意匠",
            vec![("延べ面積", "1,820 m²", None), ("建ぺい率", "58 %", Some(Chip::Ok))],
        ),
        "env" => (
            "環境",
            vec![
                ("日影時間", "3.2 h", Some(Chip::Over)),
                ("UA 値", "0.54", Some(Chip::Adjust)),
            ],
        ),
        _ => ("プロジェクト", vec![("要素数", "—", None), ("選択", "なし", None)]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use daidalos_core::components::Kind;

    fn beams(doc: &Document) -> Vec<ElementId> {
        doc.query::<(&ElementId, &Kind)>()
            .iter()
            .filter(|(_, k)| **k == Kind::Beam)
            .map(|(i, _)| *i)
            .collect()
    }

    #[test]
    fn 選択なしなら_none() {
        let doc = daidalos_testkit::factory2();
        assert!(build(&doc, &[], None).is_none());
    }

    #[test]
    fn 梁を選ぶと断面が編集できる() {
        let doc = daidalos_testkit::factory2();
        let b = beams(&doc);
        let m = build(&doc, &b[..1], None).unwrap();
        assert!(m.summary.starts_with("梁 × 1"), "{}", m.summary);
        let g = m.groups.iter().find(|g| g.plugin == "dd.struct").expect("構造グループ");
        let f = &g.fields[0];
        assert!(matches!(f.value, Val::One(_)));
        assert_eq!(f.apply, Some(("struct.section", "section")));
        assert_eq!(f.choices.len(), H_SECTIONS.len());
    }

    #[test]
    fn 複数選択で違う値は_複数() {
        let doc = daidalos_testkit::factory2();
        let b = beams(&doc);
        let names: Vec<_> = b.iter().map(|i| doc.get::<Name>(*i).unwrap().0.clone()).collect();
        assert!(names.iter().any(|n| *n != names[0]), "名前が違う梁がある");
        let m = build(&doc, &b, None).unwrap();
        let name = &m.groups[0].fields[0];
        assert_eq!(name.value.text(), "<複数>");
        assert_eq!(m.groups[0].fields[1].value, Val::One("梁".into()));
    }

    #[test]
    fn 種類が混ざればフィルタで絞れる() {
        let doc = daidalos_testkit::factory2();
        let mut sel = beams(&doc);
        let cols: Vec<_> = doc
            .query::<(&ElementId, &Kind)>()
            .iter()
            .filter(|(_, k)| **k == Kind::Column)
            .map(|(i, _)| *i)
            .collect();
        sel.extend(&cols);
        let m = build(&doc, &sel, None).unwrap();
        assert!(m.summary.starts_with("複数の種類"));
        assert_eq!(m.kinds.len(), 2);
        assert!(m.groups.iter().all(|g| g.plugin != "dd.struct"));
        let m = build(&doc, &sel, Some("Beam")).unwrap();
        assert!(m.groups.iter().any(|g| g.plugin == "dd.struct"));
        assert_eq!(narrowed(&doc, &sel, Some("Column")).len(), cols.len());
    }

    #[test]
    fn ワークスペース別の既定の内容() {
        assert_eq!(idle("mep").0, "系統 SA-1");
        assert_eq!(idle("elec").0, "受変電設備");
    }
}
