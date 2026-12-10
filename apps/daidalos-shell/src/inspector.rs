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
    /// CAD 図形・文書・平面の専用グループ(`daidalos_io::cadprops`)
    pub cad: Vec<daidalos_io::cadprops::Prop>,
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
    groups.extend(domain_groups(doc, &ids));
    let cad = daidalos_io::cadprops::props(doc, &ids);
    let (summary, kinds) = match cad.first().filter(|_| kinds.is_empty()) {
        Some(p) => {
            let k = format!("CAD {}", p.value.clone().unwrap_or_else(|| "複数".into()));
            (format!("{k} × {}", ids.len()), BTreeMap::from([(k, ids.len())]))
        }
        None => (summary, kinds),
    };
    Some(Model {
        summary,
        kinds: kinds.into_iter().collect(),
        groups,
        cad,
    })
}

fn ro(label: &'static str, v: impl Into<String>) -> Field {
    Field {
        label,
        value: Val::One(v.into()),
        choices: vec![],
        apply: None,
    }
}

/// 編集できる値。選択肢から選んで「適用」すると `arch.edit` が走る(値は 2 桁の m)
fn edit(label: &'static str, vals: impl Iterator<Item = f64>, choices: &[f64], arg: &'static str) -> Field {
    let f = |v: &f64| format!("{v:.2}");
    Field {
        label,
        value: common(vals.map(|v| f(&v))),
        choices: choices.iter().map(f).collect(),
        apply: Some(("arch.edit", arg)),
    }
}

/// 意匠・工場のグループ。選択がすべて同じ種類のときだけ出す
fn domain_groups(doc: &Document, ids: &[ElementId]) -> Vec<Group> {
    use daidalos_arch::{OpeningDef, RoomDef, WALL_TYPES, WallDef};
    let kinds: Vec<Kind> = ids.iter().filter_map(|i| doc.get::<Kind>(*i).copied()).collect();
    let Some(&k) = kinds.first().filter(|k| kinds.iter().all(|x| x == *k)) else {
        return vec![];
    };
    match k {
        Kind::Wall => {
            let ws: Vec<(ElementId, WallDef)> = ids
                .iter()
                .filter_map(|i| Some((*i, *doc.get::<WallDef>(*i)?)))
                .collect();
            if ws.len() != ids.len() {
                return vec![];
            }
            let ty = |i: &ElementId| {
                doc.get::<daidalos_core::components::TypeRef>(*i)
                    .and_then(|t| doc.get::<Name>(t.0))
                    .map_or(String::new(), |n| n.0.clone())
            };
            let fin = |f: fn(&daidalos_arch::Finish) -> &String| {
                common(ws.iter().map(|w| {
                    doc.get::<daidalos_arch::Finish>(w.0)
                        .map_or(String::new(), |x| f(x).clone())
                }))
            };
            vec![Group {
                title: "壁",
                plugin: "dd.arch",
                fields: vec![
                    edit(
                        "厚さ m",
                        ws.iter().map(|w| w.1.thickness),
                        &[0.1, 0.15, 0.2, 0.25, 0.3],
                        "thickness",
                    ),
                    edit(
                        "高さ m",
                        ws.iter().map(|w| w.1.height),
                        &[2.7, 3.0, 3.6, 4.0, 5.0, 6.0, 12.0],
                        "height",
                    ),
                    Field {
                        label: "壁タイプ",
                        value: common(ws.iter().map(|w| ty(&w.0))),
                        choices: WALL_TYPES.iter().map(|t| t.0.to_string()).collect(),
                        apply: Some(("arch.edit", "type")),
                    },
                    ro(
                        "長さ m",
                        common(ws.iter().map(|w| format!("{:.2}", w.1.length()))).text(),
                    ),
                    Field {
                        label: "仕上げ(内)",
                        value: fin(|f| &f.inner),
                        choices: vec![],
                        apply: None,
                    },
                    Field {
                        label: "仕上げ(外)",
                        value: fin(|f| &f.outer),
                        choices: vec![],
                        apply: None,
                    },
                ],
            }]
        }
        Kind::Opening => {
            let os: Vec<OpeningDef> = ids.iter().filter_map(|i| doc.get::<OpeningDef>(*i).cloned()).collect();
            if os.len() != ids.len() {
                return vec![];
            }
            vec![Group {
                title: "開口・建具",
                plugin: "dd.arch",
                fields: vec![
                    edit(
                        "幅 m",
                        os.iter().map(|o| o.width),
                        &[0.8, 0.9, 1.2, 1.8, 2.4, 4.0, 6.0],
                        "width",
                    ),
                    edit(
                        "高さ m",
                        os.iter().map(|o| o.height),
                        &[1.2, 2.1, 2.4, 4.5, 5.0],
                        "height",
                    ),
                    edit("腰高 m", os.iter().map(|o| o.sill), &[0.0, 0.9, 1.1], "sill"),
                    // タイプ(幅×高さ mm)を選ぶと両方が変わる
                    Field {
                        label: "タイプ",
                        value: common(
                            os.iter()
                                .map(|o| format!("{:.0}×{:.0}", o.width * 1000.0, o.height * 1000.0)),
                        ),
                        choices: [
                            "800×2000",
                            "900×2100",
                            "1000×2100",
                            "1650×1100",
                            "1800×1200",
                            "2400×2100",
                        ]
                        .map(String::from)
                        .to_vec(),
                        apply: Some(("arch.edit", "dim")),
                    },
                    ro("種類", common(os.iter().map(|o| o.kind.label().to_string())).text()),
                    ro("符号", common(os.iter().map(|o| o.mark.clone())).text()),
                    ro("開き勝手", common(os.iter().map(|o| o.swing.clone())).text()),
                ],
            }]
        }
        Kind::Grid if ids.len() == 1 => {
            let g = ids[0];
            let Some(l) = doc.get::<daidalos_core::components::GridLine>(g) else {
                return vec![];
            };
            let name = |i: ElementId| doc.get::<Name>(i).map_or(String::new(), |n| n.0.clone());
            let pos = if (l.end[0] - l.start[0]).abs() < (l.end[1] - l.start[1]).abs() {
                format!("X = {:.3}", l.start[0])
            } else {
                format!("Y = {:.3}", l.start[1])
            };
            let (gap, prev) = daidalos_arch::grid::toward_base(doc, g)
                .map_or((String::new(), None), |(p, d)| (format!("{d:.2}"), Some(p)));
            let table: Vec<String> = daidalos_arch::grid::series(doc, g)
                .windows(2)
                .map(|w| format!("{:.2}", w[1].1 - w[0].1))
                .collect();
            let table = table.join(", ");
            let base = daidalos_arch::grid::base_of(doc, g).map_or(String::new(), name);
            let mut gaps: Vec<String> = [1.82, 2.73, 3.64, 4.55, 5.46, 6.0, 7.2, 8.0, 9.1]
                .iter()
                .map(|v| format!("{v:.2}"))
                .collect();
            if prev.is_some() && !gaps.contains(&gap) {
                gaps.insert(0, gap.clone());
            }
            vec![Group {
                title: "通り芯",
                plugin: "dd.arch",
                fields: vec![
                    ro("位置 m", pos),
                    ro("基準通り芯", base),
                    Field {
                        label: "間隔 m(基準側の隣から)",
                        value: Val::One(gap),
                        choices: if prev.is_some() { gaps } else { vec![] },
                        apply: Some(("arch.grid.dimedit", "value")),
                    },
                    Field {
                        label: "間隔表 m(基準から順に)",
                        value: Val::One(table.clone()),
                        choices: vec![table],
                        apply: Some(("arch.grid.spacing", "spacings")),
                    },
                    ro("乗っている要素", format!("{}", daidalos_arch::grid::riders(doc, g))),
                ],
            }]
        }
        Kind::Room => {
            let rs: Vec<RoomDef> = ids.iter().filter_map(|i| doc.get::<RoomDef>(*i).cloned()).collect();
            if rs.len() != ids.len() {
                return vec![];
            }
            let m = |f: fn(&RoomDef) -> f64| common(rs.iter().map(|r| format!("{:.2}", f(r))));
            vec![Group {
                title: "室",
                plugin: "dd.arch",
                fields: vec![
                    ro("面積 m²", m(|r| daidalos_arch::signed_area(&r.boundary).abs()).text()),
                    ro("周長 m", m(|r| daidalos_arch::perimeter(&r.boundary)).text()),
                    edit(
                        "天井高 m",
                        rs.iter().map(|r| r.ceiling_h),
                        &[2.4, 2.7, 3.0, 3.5, 4.0],
                        "ceiling_h",
                    ),
                ],
            }]
        }
        Kind::Beam | Kind::Column | Kind::Brace => {
            let one = ids.first().filter(|_| ids.len() == 1).copied();
            let mut v = Vec::new();
            if let Some(rows) = one.and_then(|i| daidalos_struct::describe(doc, i)) {
                v.push(Group {
                    title: "構造",
                    plugin: "dd.struct",
                    fields: rows.into_iter().map(|(l, x)| ro(l, x)).collect(),
                });
            }
            if let Some(rows) = one.and_then(|i| daidalos_struct::describe_opt(doc, i)) {
                v.push(Group {
                    title: "最適化結果",
                    plugin: "acme.beam-opt",
                    fields: rows.into_iter().map(|(l, x)| ro(l, x)).collect(),
                });
            }
            v
        }
        Kind::Equipment => ids
            .first()
            .filter(|_| ids.len() == 1)
            .and_then(|i| daidalos_factory::describe(doc, *i))
            .map(|rows| {
                vec![Group {
                    title: "設備",
                    plugin: "dd.factory",
                    fields: rows.into_iter().map(|(l, v)| ro(l, v)).collect(),
                }]
            })
            .unwrap_or_default(),
        _ => vec![],
    }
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

/// 汎用のプロパティ欄 1 つ(component の葉の値)。編集は `core.set` で 1 つの Tx にする
#[derive(Clone, Debug, PartialEq)]
pub struct GField {
    pub component: String,
    /// `a.b` の形の欄の位置
    pub path: String,
    pub value: Val,
}

fn leaves(v: &serde_json::Value, path: &str, depth: usize, out: &mut Vec<(String, String)>) {
    use serde_json::Value as J;
    match v {
        J::Number(_) | J::Bool(_) => out.push((path.into(), v.to_string())),
        J::String(s) => out.push((path.into(), s.clone())),
        J::Array(a) if a.len() <= 4 && !a.is_empty() && a.iter().all(|x| x.is_number()) => out.push((
            path.into(),
            a.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(","),
        )),
        J::Object(m) if depth < 2 => {
            for (k, x) in m {
                let p = if path.is_empty() {
                    k.clone()
                } else {
                    format!("{path}.{k}")
                };
                leaves(x, &p, depth + 1, out);
            }
        }
        _ => {}
    }
}

/// 選択要素の component の葉の値(どの domain の component でも、宣言を知らずに編集できる)。
/// 複数選択は同じ component・欄だけを出し、値が違えば `Mixed`
pub fn generic_fields(doc: &Document, ids: &[ElementId]) -> Vec<GField> {
    let Some(first) = ids.first() else { return vec![] };
    let mut out = Vec::new();
    for comp in doc.component_names(*first) {
        if matches!(comp.as_str(), "Kind" | "Name")
            || comp.starts_with("Cad")
            || doc.component_info(&comp).is_none_or(|i| i.derived)
        {
            continue;
        }
        let vals: Vec<Option<serde_json::Value>> =
            ids.iter().map(|i| doc.get_value(*i, &comp).ok().flatten()).collect();
        let Some(Some(v0)) = vals.first() else { continue };
        let mut ls = Vec::new();
        leaves(v0, "", 0, &mut ls);
        // 位置のない値(Level・Category のような 1 つだけの値)は `core.set` の対象にできないので出さない
        for (path, text) in ls.into_iter().filter(|(p, _)| !p.is_empty()) {
            let same = vals.iter().all(|v| {
                let mut l = Vec::new();
                if let Some(v) = v {
                    leaves(v, "", 0, &mut l);
                }
                l.iter().any(|(p, t)| *p == path && *t == text)
            });
            out.push(GField {
                component: comp.clone(),
                path,
                value: if same { Val::One(text) } else { Val::Mixed },
            });
        }
    }
    out
}

#[cfg(test)]
mod generic_tests {
    use super::*;

    #[test]
    fn components_of_any_domain_show_leaf_fields() {
        let mut app = daidalos_viewer::App::dummy(0, (100, 100));
        app.run_line("new arch").unwrap();
        app.run_line(r#"cmd arch.wall {"x0":0,"y0":0,"x1":4,"y1":0,"snap":false}"#)
            .unwrap();
        let w = app.element("壁 1").unwrap();
        let f = generic_fields(&app.doc, &[w]);
        assert!(
            f.iter().any(|g| g.component == "Wall" && g.path == "thickness"),
            "{f:?}"
        );
        assert!(
            f.iter()
                .any(|g| g.component == "Wall" && g.path == "start" && g.value == Val::One("0.0,0.0".into()))
        );
        assert!(!f.iter().any(|g| g.component == "Geometry"));
    }
}

#[cfg(test)]
mod cad_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn cad_figures_show_a_dedicated_group_and_edit_with_undo() {
        let dxf = std::env::temp_dir().join(format!("dd-inspector-cad-{}.dxf", std::process::id()));
        let text = "0\nSECTION\n2\nENTITIES\n0\nCIRCLE\n8\n0\n10\n1.0\n20\n2.0\n30\n0.0\n40\n3.0\n0\nENDSEC\n0\nEOF\n";
        std::fs::write(&dxf, text).unwrap();
        let mut app = daidalos_viewer::App::dummy(0, (100, 100));
        app.run_line("new arch").unwrap();
        app.command_args("io.cad.open", json!({"path": dxf, "unit": "m"}));
        assert!(app.last_error.is_none(), "{:?}", app.last_error);
        let c = app
            .doc
            .query::<(&ElementId, &daidalos_io::cadent::CadEntity)>()
            .iter()
            .next()
            .map(|(i, _)| *i)
            .unwrap();
        let m = build(&app.doc, &[c], None).unwrap();
        assert!(m.summary.starts_with("CAD Circle"), "{}", m.summary);
        let r = m.cad.iter().find(|p| p.label == "半径").unwrap();
        assert_eq!(r.value.as_deref(), Some("3"));
        // 汎用の欄には出ない(専用のグループだけ)
        assert!(
            !generic_fields(&app.doc, &[c])
                .iter()
                .any(|g| g.component.starts_with("Cad"))
        );
        let e = r.edit.clone().unwrap();
        app.command_args(e.command, e.call_args("5"));
        let m = build(&app.doc, &[c], None).unwrap();
        assert_eq!(
            m.cad.iter().find(|p| p.label == "半径").unwrap().value.as_deref(),
            Some("5")
        );
        app.command("core.undo");
        let m = build(&app.doc, &[c], None).unwrap();
        assert_eq!(
            m.cad.iter().find(|p| p.label == "半径").unwrap().value.as_deref(),
            Some("3")
        );
        let _ = std::fs::remove_file(&dxf);
    }
}
