//! 土木の Prospector(Civil 3D 風のオブジェクトツリー)。クリックで選ぶと、下の Item View に中身が出る。右クリックで作成・編集コマンド。

use daidalos_civil::{Alignment, Corridor, Profile, Tin};
use daidalos_core::components::Name;
use daidalos_core::{Document, ElementId};

use crate::tree::{Node, leaf, node};

fn items<T: daidalos_core::Data>(
    doc: &Document,
    label: impl Fn(&str, &T) -> String,
    menu: &[(&str, &str)],
) -> Vec<Node> {
    let mut v: Vec<(ElementId, String)> = doc
        .query::<(&ElementId, &T)>()
        .iter()
        .map(|(i, t)| {
            (
                *i,
                label(&doc.get::<Name>(*i).map_or(String::new(), |n| n.0.clone()), t),
            )
        })
        .collect();
    v.sort_by_key(|x| x.0);
    v.into_iter()
        .map(|(i, l)| Node {
            menu: menu.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect(),
            ..leaf(l, i)
        })
        .collect()
}

fn group(label: &str, kids: Vec<Node>, menu: &[(&str, &str)]) -> Node {
    Node {
        menu: menu.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect(),
        ..node(label, kids)
    }
}

pub fn prospector(doc: &Document) -> Vec<Node> {
    let surfaces = items::<Tin>(
        doc,
        |n, t| format!("{n}({} 点・{} 三角形)", t.points.len(), t.triangles.len()),
        &[
            ("点群からサーフェスを作成...", "civil.surface.pc"),
            ("等高線を設定...", "civil.contour"),
            ("サーフェスのスタイル...", "civil.surface.style"),
            ("地形を作成...", "civil.tin"),
            ("LandXML を読み込む...", "civil.landxml.import"),
        ],
    );
    let earth = items::<daidalos_civil::Earthwork>(
        doc,
        |n, e| format!("{n}({} → {})", e.from, e.to),
        &[
            ("土量を再計算...", "civil.volume.surface"),
            ("レポート(CSV)", "civil.report"),
        ],
    );
    let aligns = items::<Alignment>(
        doc,
        |n, a| format!("{n}(IP {})", a.ips.len()),
        &[
            ("PI を追加(平面をクリック)", "civil.align.pi"),
            ("最後の PI を削除", "civil.align.del"),
        ],
    );
    let profiles = items::<Profile>(
        doc,
        |n, p| format!("{n}(PVI {})", p.pvis.len()),
        &[
            ("PVI を追加...", "civil.profile.pvi"),
            ("地盤線から作成", "civil.profile.ground"),
        ],
    );
    let asm = items::<Corridor>(
        doc,
        |_, c| format!("標準断面(車道 {} m・路肩 {} m)", c.lane, c.shoulder),
        &[],
    );
    let corr = items::<Corridor>(
        doc,
        |n, _| n.to_string(),
        &[("土量を計算", "civil.volume"), ("書き出す(LandXML)", "civil.landxml")],
    );
    let mut out = vec![
        group(
            "サーフェス",
            surfaces,
            &[
                ("点群からサーフェスを作成...", "civil.surface.pc"),
                ("フィーチャラインで造成...", "civil.grading.feature"),
                ("地形を作成...", "civil.tin"),
                ("LandXML を読み込む...", "civil.landxml.import"),
            ],
        ),
        group(
            "線形",
            aligns,
            &[
                ("線形を作成(PI をクリック)", "civil.align.pi"),
                ("IP 法で作成...", "civil.align"),
            ],
        ),
        group(
            "縦断",
            profiles,
            &[
                ("地盤線から作成", "civil.profile.ground"),
                ("PVI を追加...", "civil.profile.pvi"),
            ],
        ),
        group("アセンブリ", asm, &[("アセンブリ(コリドー)を作成", "civil.corridor")]),
        group("コリドー", corr, &[("コリドーを作成", "civil.corridor")]),
    ];
    out.push(group(
        "土量(サーフェス間)",
        earth,
        &[
            ("サーフェス間の土量...", "civil.volume.surface"),
            ("レポート(CSV)", "civil.report"),
        ],
    ));
    // サンプルライン: 測点ごと。クリックでその測点の横断図にする
    if let Some(r) = daidalos_civil::road(doc) {
        let kids: Vec<Node> = r
            .sections
            .iter()
            .map(|s| Node {
                cmd: Some(format!("civil.sample {}", serde_json::json!({"at": s.s}))),
                ..node(
                    format!(
                        "{}{}",
                        s.label,
                        if (s.s - r.corridor.cross_at).abs() < 1e-6 {
                            " (横断図)"
                        } else {
                            ""
                        }
                    ),
                    vec![],
                )
            })
            .collect();
        out.push(group("サンプルライン", kids, &[]));
        out.push(group(
            "土量",
            vec![Node {
                cmd: Some("civil.volume".into()),
                ..node(
                    format!(
                        "切土 {:.0} / 盛土 {:.0} m³(差引 {:+.0})",
                        r.volume.cut, r.volume.fill_natural, r.volume.balance
                    ),
                    vec![],
                )
            }],
            &[],
        ));
    }
    out
}
