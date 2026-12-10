//! Prospector の下に出る Item View(選んだ土木オブジェクトの中身)。表のセルはその場で編集でき、`civil.*.edit` を通る。

use daidalos_core::components::Name;
use daidalos_core::{Document, ElementId};
use serde_json::{Value, json};

use crate::{Alignment, Corridor, Profile, Tin, align};

fn btn(label: &str, command: &str) -> Value {
    json!({"type": "button", "label": label, "command": command})
}

/// 選択に土木オブジェクトがあれば、その Item View
pub fn item_view(doc: &Document, sel: &[ElementId]) -> Option<Value> {
    sel.iter().find_map(|&id| {
        let name = doc.get::<Name>(id).map_or(String::new(), |n| n.0.clone());
        if let Some(t) = doc.get::<Tin>(id) {
            return Some(tin_view(&name, t, &crate::style_of(doc, id)));
        }
        if let Some(e) = doc.get::<crate::Earthwork>(id) {
            return Some(earthwork_view(doc, &name, e));
        }
        if let Some(a) = doc.get::<Alignment>(id) {
            return Some(align_view(&name, a));
        }
        if let Some(p) = doc.get::<Profile>(id) {
            return Some(profile_view(doc, &name, p));
        }
        doc.get::<Corridor>(id).map(|c| corridor_view(doc, &name, c))
    })
}

fn tin_view(name: &str, t: &Tin, st: &crate::SurfaceStyle) -> Value {
    let s = crate::tin::Surface::new(t);
    let (lo, hi) = s.z_range();
    let (b0, b1) = s.bounds();
    let area: f64 = t
        .triangles
        .iter()
        .map(|f| {
            let p = f.map(|i| t.points[i as usize]);
            ((p[1][0] - p[0][0]) * (p[2][1] - p[0][1]) - (p[2][0] - p[0][0]) * (p[1][1] - p[0][1])).abs() / 2.0
        })
        .sum();
    json!({"type": "section", "title": format!("Item View: サーフェス {name}"), "children": [
        {"type": "kv", "rows": [
            ["点", t.points.len().to_string()],
            ["三角形", t.triangles.len().to_string()],
            ["標高", format!("{lo:.2} 〜 {hi:.2} m")],
            ["範囲", format!("{:.0} × {:.0} m", b1[0] - b0[0], b1[1] - b0[1])],
            ["平面面積", format!("{area:.0} m²")],
        ]},
        {"type": "section", "title": "サーフェススタイル", "children": [{"type": "kv", "rows": [
            ["面", st.mode.clone()],
            ["等高線", if st.contours { format!("{} m ごと、主曲線 {} 本ごと{}", st.interval, st.major, if st.smooth > 0 { format!("、平滑化 {}", st.smooth) } else { String::new() }) } else { "なし".into() }],
            ["等高線の本数", crate::contour::lines(t, st).len().to_string()],
        ]},
            btn("面の表示を変える(標高・勾配・斜面方向・三角網)", "civil.surface.style"),
            btn("等高線を設定", "civil.contour"),
            btn("このサーフェスを計画面に土量を出す", "civil.volume.surface")]},
        btn("点群からサーフェスを作成", "civil.surface.pc"),
        btn("フィーチャラインで造成", "civil.grading.feature"),
        btn("地形を作成(点・等高線・LandXML・境界)", "civil.tin"),
        btn("LandXML を読み込む", "civil.landxml.import"),
    ]})
}

fn align_view(name: &str, a: &Alignment) -> Value {
    let rows: Vec<Vec<String>> = a
        .ips
        .iter()
        .enumerate()
        .map(|(i, p)| {
            vec![
                format!("IP{i}"),
                format!("{:.3}", p.x),
                format!("{:.3}", p.y),
                format!("{:.1}", p.radius),
                format!("{:.1}", p.spiral),
            ]
        })
        .collect();
    let row_args: Vec<Value> = (0..a.ips.len()).map(|i| json!({"index": i})).collect();
    let mut kids = vec![
        json!({"type": "table", "columns": ["PI", "X", "Y", "R", "Ls"], "rows": rows,
        "edit": {"command": "civil.align.edit", "args": [null, "x", "y", "radius", "spiral"], "row_args": row_args}}),
    ];
    match align::build(a) {
        Ok(b) => {
            kids.insert(
                0,
                json!({"type": "kv", "rows": [
                    ["延長", format!("{:.2} m", b.length)],
                    ["起点 / 終点", format!("{} / {}", b.label(0.0), b.label(b.length))],
                ]}),
            );
            let keys: Vec<Vec<String>> = b
                .keys
                .iter()
                .map(|k| vec![k.name.clone(), b.label(k.s), format!("{:.2}", k.s + b.sta0)])
                .collect();
            kids.push(json!({"type": "section", "title": "線形要素(Entities)", "children": [
                {"type": "table", "columns": ["点", "測点", "追加距離 m"], "rows": keys}]}));
        }
        Err(e) => kids.insert(0, json!({"type": "kv", "rows": [["状態", e]]})),
    }
    kids.push(btn("PI を追加(平面をクリック)", "civil.align.pi"));
    kids.push(btn("最後の PI を削除", "civil.align.del"));
    json!({"type": "section", "title": format!("Item View: 線形 {name}"), "children": kids})
}

fn profile_view(doc: &Document, name: &str, p: &Profile) -> Value {
    let rows: Vec<Vec<String>> = p
        .pvis
        .iter()
        .enumerate()
        .map(|(i, v)| {
            vec![
                format!("PVI{i}"),
                format!("{:.2}", v.sta),
                format!("{:.3}", v.z),
                format!("{:.1}", v.curve),
            ]
        })
        .collect();
    let row_args: Vec<Value> = (0..p.pvis.len()).map(|i| json!({"index": i})).collect();
    let grades: Vec<Vec<String>> = align::grades(p)
        .iter()
        .map(|g| vec![format!("{:.1}〜{:.1}", g.0, g.1), format!("{:+.2} %", g.2)])
        .collect();
    let mut kids = vec![
        json!({"type": "table", "columns": ["PVI", "測点", "計画高", "曲線長"], "rows": rows,
        "edit": {"command": "civil.profile.edit", "args": [null, "sta", "z", "curve"], "row_args": row_args}}),
        json!({"type": "section", "title": "勾配", "children": [{"type": "table", "columns": ["区間 m", "勾配"], "rows": grades}]}),
    ];
    if let Some(r) = crate::road(doc) {
        let z: Vec<f64> = r.sections.iter().map(|s| s.zc).collect();
        kids.push(json!({"type": "chart", "kind": "line", "title": "計画高(測点ごと)", "series": z}));
    }
    kids.push(btn("PVI を追加", "civil.profile.pvi"));
    kids.push(btn("地盤線から縦断を作成", "civil.profile.ground"));
    json!({"type": "section", "title": format!("Item View: 縦断 {name}(Profile View は平面図の右)"), "children": kids})
}

fn corridor_view(doc: &Document, name: &str, c: &Corridor) -> Value {
    let rows: Vec<Vec<String>> = [
        ("lane", "車道幅(片側) m", c.lane),
        ("shoulder", "路肩 m", c.shoulder),
        ("crossfall", "横断勾配", c.crossfall),
        ("cut_slope", "切土法面 1:n", c.cut_slope),
        ("fill_slope", "盛土法面 1:n", c.fill_slope),
        ("ditch", "側溝底幅 m", c.ditch),
        ("c", "土量変化率 C", c.c),
    ]
    .iter()
    .map(|(_, t, v)| vec![t.to_string(), format!("{v}")])
    .collect();
    let row_args: Vec<Value> = ["lane", "shoulder", "crossfall", "cut_slope", "fill_slope", "ditch", "c"]
        .iter()
        .map(|k| json!({"name": k}))
        .collect();
    let mut kids = vec![
        json!({"type": "section", "title": "アセンブリ(サブアセンブリ: 車道・路肩・法面・側溝)", "children": [
            {"type": "table", "columns": ["パラメータ", "値"], "rows": rows,
             "edit": {"command": "civil.assembly", "args": [null, "value"], "row_args": row_args}}]}),
    ];
    if let Some(r) = crate::road(doc) {
        let v = &r.volume;
        let st: Vec<Vec<String>> = r
            .sections
            .iter()
            .map(|s| {
                vec![
                    format!("{}{}", s.label, if (s.s - c.cross_at).abs() < 1e-6 { " *" } else { "" }),
                    format!("{:.2}", s.zc),
                    format!("{:.1}", s.cut),
                    format!("{:.1}", s.fill),
                ]
            })
            .collect();
        kids.push(json!({"type": "section", "title": format!("サンプルライン({} 本、* = 横断図)", r.sections.len()), "children": [
            {"type": "table", "columns": ["測点", "計画高", "切土 m²", "盛土 m²"], "rows": st},
            btn("前の測点", &format!("civil.sample {}", json!({"step": -1}))),
            btn("次の測点", &format!("civil.sample {}", json!({"step": 1}))),
        ]}));
        kids.push(json!({"type": "section", "title": "土量・マスカーブ", "children": [
            {"type": "kv", "rows": [
                ["切土", format!("{:.0} m³", v.cut)],
                ["盛土(地山換算)", format!("{:.0} m³", v.fill_natural)],
                ["差引", format!("{:+.0} m³", v.balance)],
            ]},
            {"type": "chart", "kind": "line", "title": "マスカーブ(累加 m³)", "series": std::iter::once(0.0).chain(v.rows.iter().map(|x| x.mass)).collect::<Vec<_>>()},
            btn("土量を計算", "civil.volume"),
        ]}));
    } else {
        kids.push(json!({"type": "kv", "rows": [["状態", "地形・線形・縦断がそろうと横断・土量を計算します"]]}));
    }
    json!({"type": "section", "title": format!("Item View: コリドー {name}"), "children": kids})
}

fn earthwork_view(doc: &Document, name: &str, e: &crate::Earthwork) -> Value {
    let (Some(a), Some(b)) = (crate::surface_named(doc, &e.from), crate::surface_named(doc, &e.to)) else {
        return json!({"type": "section", "title": format!("Item View: 土量 {name}"), "children": [
            {"type": "kv", "rows": [["状態", format!("サーフェス {} / {} がありません", e.from, e.to)]]}]});
    };
    let region = Some(&e.region[..]).filter(|r| r.len() >= 3);
    let m = crate::earthwork::diff(
        &crate::tin::Surface::new(&a.1),
        &crate::tin::Surface::new(&b.1),
        e.cell,
        region,
    );
    let t = m.totals();
    let (lo, hi) = m.extent();
    let bal = t.cut - t.fill / e.c;
    json!({"type": "section", "title": format!("Item View: 土量 {name}({} → {})", e.from, e.to), "children": [
        {"type": "table", "columns": ["項目", "体積 m³", "面積 m²"], "rows": [
            ["切土", format!("{:.0}", t.cut), format!("{:.0}", t.cut_area)],
            ["盛土", format!("{:.0}", t.fill), format!("{:.0}", t.fill_area)],
            ["差引(切土 - 盛土)", format!("{:+.0}", t.cut - t.fill), String::new()],
            [format!("切土のほぐし(L={})", e.l), format!("{:.0}", t.cut * e.l), String::new()],
            [format!("盛土の地山換算(C={})", e.c), format!("{:.0}", t.fill / e.c), String::new()],
            ["地山換算の差引", format!("{:+.0}{}", bal, if bal < 0.0 { "(不足)" } else { "(余剰)" }), String::new()],
        ]},
        {"type": "kv", "rows": [
            ["最大の切土の深さ", format!("{hi:.2} m")],
            ["最大の盛土の高さ", format!("{:.2} m", -lo)],
            ["格子", format!("{} m", e.cell)],
            ["領域", if e.region.is_empty() { "全体".to_string() } else { format!("多角形 {} 点", e.region.len()) }],
        ]},
        btn("土量を計算し直す(領域・L・C)", "civil.volume.surface"),
        btn("レポート(CSV)を書き出す", "civil.report"),
    ]})
}
