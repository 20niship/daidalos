//! 工場の表示: 平面図への重ね描き(保守エリア・動線・接続点・DES の色)と、パネルの内容。

use daidalos_core::components::Transform;
use daidalos_core::{Document, ElementId};
use daidalos_view::{Anchor, Drawing, Item};
use serde_json::{Value, json};

use crate::cmd::issues;
use crate::model::*;

const ZONE: [f32; 4] = [0.96, 0.62, 0.20, 0.22];
const ZONE_BAD: [f32; 4] = [0.88, 0.20, 0.16, 0.34];
const FLOW: [f32; 4] = [0.10, 0.36, 0.72, 1.0];

/// 平面図に重ねる項目: (設備の下に敷くもの、設備の上に重ねるもの)。`scale` は縮尺の分母
pub fn plan_items(doc: &Document, scale: f64) -> (Vec<Item>, Vec<Item>) {
    let mm = scale / 1000.0;
    let (mut under, mut over) = (Drawing::default(), Drawing::default());
    let bad: Vec<ElementId> = issues(doc, None)
        .iter()
        .flat_map(|i| std::iter::once(i.a).chain(i.b))
        .collect();
    for (id, e, t) in equipment(doc) {
        let z = zone(&e, &t).to_vec();
        let c = if bad.contains(&id) { ZONE_BAD } else { ZONE };
        under.fill(None, c, vec![z.clone()]);
        for i in 0..z.len() {
            under.dashed(None, [c[0], c[1], c[2], 0.9], z[i], z[(i + 1) % z.len()], 0.2 * mm);
        }
        let fp = footprint(&e, &t);
        // 結果の色(稼働率)。設備の塗りに重ねる
        if let Some(r) = doc.get::<DesResult>(id) {
            let col = util_color(r.util);
            over.fill(Some(id), [col[0], col[1], col[2], 0.85], vec![fp.to_vec()]);
            over.outline(Some(id), [0.2, 0.2, 0.2, 1.0], &[fp.to_vec()], 0.3 * mm);
            over.text(
                [0.1, 0.1, 0.1, 1.0],
                [t.translation[0], t.translation[1] - 4.2 * mm],
                2.8 * mm,
                &format!("{:.0}%", r.util * 100.0),
                Anchor::Center,
            );
        }
        // 前面(局所 -Y)に太線
        over.line(Some(id), [0.15, 0.2, 0.28, 1.0], fp[0], fp[1], 0.7 * mm);
        // 接続点: 電気 = 黄、冷却水 = 青、圧縮空気 = 灰
        if let Some(cat) = catalog_item(&e.catalog_id) {
            for cn in &cat.connections {
                let (cs, sn) = (t.rotation_z.cos(), t.rotation_z.sin());
                let p = [
                    t.translation[0] + cn.pos[0] * cs - cn.pos[1] * sn,
                    t.translation[1] + cn.pos[0] * sn + cn.pos[1] * cs,
                ];
                let col = match cn.kind.as_str() {
                    "electric" => [0.92, 0.72, 0.05, 1.0],
                    "cooling" => [0.2, 0.5, 0.9, 1.0],
                    _ => [0.5, 0.55, 0.6, 1.0],
                };
                over.circle(None, col, p, 0.9 * mm, 0.5 * mm);
            }
        }
    }
    for (id, f) in doc.query::<(&ElementId, &FlowPath)>().iter() {
        for w in f.points.windows(2) {
            over.dashed(Some(*id), FLOW, w[0], w[1], 0.5 * mm);
        }
        if let [.., a, b] = f.points[..] {
            // 矢じり
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let l = dx.hypot(dy).max(1e-9);
            let (u, n) = ([dx / l, dy / l], [-dy / l, dx / l]);
            let k = 3.0 * mm;
            for s in [-1.0, 1.0] {
                over.line(
                    Some(*id),
                    FLOW,
                    b,
                    [
                        b[0] - u[0] * k + n[0] * k * 0.5 * s,
                        b[1] - u[1] * k + n[1] * k * 0.5 * s,
                    ],
                    0.5 * mm,
                );
            }
            over.text(
                FLOW,
                [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0 + 2.5 * mm],
                2.6 * mm,
                &format!("{:.1} m", crate::cmd::path_length(&f.points)),
                Anchor::Center,
            );
        }
    }
    (under.items, over.items)
}

/// 宣言的 UI: 設備カタログ(ボタンで配置)
pub fn catalog_panel() -> Value {
    let mut ch: Vec<Value> = vec![
        json!({"type": "kv", "rows": [["配置", "ボタン → 平面図をクリック"], ["スナップ", "通り芯・壁面・設備の辺・保守エリア"]]}),
    ];
    for c in catalog() {
        ch.push(json!({"type": "button",
            "label": format!("{}  {:.1}×{:.1} m  {:.0} kW", c.name, c.size[0], c.size[1], c.power),
            "command": format!("fac.place {}", json!({"catalog": c.id}))}));
    }
    json!({"type": "section", "title": "設備カタログ", "children": ch})
}

/// 宣言的 UI: DES の結果(表・稼働率の棒グラフ)と、保守エリアの問題
pub fn result_panel(doc: &Document) -> Value {
    let mut rows: Vec<(ElementId, Equipment, DesResult)> = doc
        .query::<(&ElementId, &Equipment, &DesResult)>()
        .iter()
        .map(|(i, e, r)| (*i, e.clone(), r.clone()))
        .collect();
    rows.sort_by_key(|r| r.0);
    let mut ch: Vec<Value> = vec![];
    if let Some(r) = rows.first() {
        let top = rows
            .iter()
            .max_by(|a, b| a.2.util.total_cmp(&b.2.util))
            .expect("1 件以上");
        ch.push(json!({"type": "kv", "rows": [
            ["スループット", format!("{:.1} 個/h", r.2.line_tph)],
            ["仕掛り(平均)", format!("{:.1} 個", r.2.wip)],
            ["リードタイム", format!("{:.0} s", r.2.lead)],
            ["ボトルネック", format!("{} ({:.0}%)", top.1.tag, top.2.util * 100.0)],
            ["条件", format!("{:.0} s / シード {}", r.2.duration, r.2.seed)],
        ]}));
        ch.push(json!({"type": "table", "columns": ["設備", "稼働率", "待ち s", "個/h"],
            "rows": rows.iter().map(|r| vec![r.1.tag.clone(), format!("{:.0}%", r.2.util * 100.0), format!("{:.0}", r.2.wait), format!("{:.1}", r.2.throughput)]).collect::<Vec<_>>()}));
        ch.push(json!({"type": "chart", "kind": "bar", "title": "稼働率(赤 = 高い)", "series": rows.iter().map(|r| r.2.util).collect::<Vec<_>>()}));
    } else {
        ch.push(json!({"type": "kv", "rows": [["DES", "未実行(設備を 2 台以上置いて「離散事象シミュレーション」)"]]}));
    }
    let is = issues(doc, None);
    let issue_rows: Vec<Value> = is
        .iter()
        .map(|i| json!({"type": "tree", "label": i.text.clone()}))
        .collect();
    ch.push(json!({"type": "section", "title": format!("保守エリアの問題 {} 件", is.len()), "children": issue_rows}));
    json!({"type": "section", "title": "DES 結果", "children": ch})
}

/// 設備の寸法と位置(インスペクタ用)
pub fn describe(doc: &Document, id: ElementId) -> Option<Vec<(&'static str, String)>> {
    let (e, t) = (doc.get::<Equipment>(id)?, doc.get::<Transform>(id)?);
    let c = catalog_item(&e.catalog_id);
    let mut v = vec![
        ("カタログ", c.map_or(e.catalog_id.clone(), |c| c.name.clone())),
        (
            "寸法 W×D×H",
            format!("{:.2} × {:.2} × {:.2} m", e.size[0], e.size[1], e.size[2]),
        ),
        ("位置", format!("{:.2}, {:.2} m", t.translation[0], t.translation[1])),
        ("向き", format!("{:.0}°", t.rotation_z.to_degrees())),
    ];
    if let Some(c) = c {
        v.push(("質量", format!("{:.1} t", c.mass / 1e3)));
        v.push(("消費電力", format!("{:.1} kW", c.power)));
        v.push((
            "保守エリア 前/後/側",
            format!(
                "{:.1} / {:.1} / {:.1} m",
                c.clearance.front, c.clearance.back, c.clearance.side
            ),
        ));
        if c.cycle.mean > 0.0 {
            v.push(("加工時間", format!("{:.0} ± {:.0} s", c.cycle.mean, c.cycle.sd)));
        }
    }
    if let Some(r) = doc.get::<DesResult>(id) {
        v.push(("稼働率(DES)", format!("{:.0}%", r.util * 100.0)));
        v.push(("待ち時間", format!("{:.0} s", r.wait)));
    }
    Some(v)
}
