//! 施工の表示: 平面図への重ね描き(施工中の色・干渉・クレーン)と、4D・干渉・揚重のパネル。

use daidalos_core::{Document, ElementId};
use daidalos_geom::Geometry;
use daidalos_view::{Anchor, Drawing, Item};
use serde_json::{Value, json};

use crate::cmd::{crane_check, latest_crane, play_state, quantities, tasks};
use crate::{Clash, date};

/// 円の輪郭(`Drawing::circle` は中を塗るので、下の図が隠れないように線で描く)
fn ring(d: &mut Drawing, id: Option<ElementId>, col: [f32; 4], c: [f64; 2], r: f64, w: f64) {
    let n = 48;
    for i in 0..n {
        let (a, b) = (
            std::f64::consts::TAU * i as f64 / n as f64,
            std::f64::consts::TAU * (i + 1) as f64 / n as f64,
        );
        d.line(
            id,
            col,
            [c[0] + r * a.cos(), c[1] + r * a.sin()],
            [c[0] + r * b.cos(), c[1] + r * b.sin()],
            w,
        );
    }
}

const ACTIVE: [f32; 4] = [0.96, 0.55, 0.12, 0.75];

/// 平面図に重ねる項目(設備の上)。`day` は 4D 再生の日(なければ施工中の色は出さない)
pub fn plan_items(doc: &Document, scale: f64, day: Option<i64>) -> Vec<Item> {
    let mm = scale / 1000.0;
    let mut d = Drawing::default();
    if let Some(day) = day {
        for id in play_state(doc, day).active {
            if let Some(g) = doc.get::<Geometry>(id) {
                let (a, b) = (g.bounds.min, g.bounds.max);
                d.fill(
                    Some(id),
                    ACTIVE,
                    vec![vec![[a[0], a[1]], [b[0], a[1]], [b[0], b[1]], [a[0], b[1]]]],
                );
            }
        }
    }
    for (_, c) in doc
        .query::<(&ElementId, &Clash)>()
        .iter()
        .filter(|(_, c)| c.state != "解決")
    {
        let col = if c.state == "新規" {
            [0.88, 0.1, 0.1, 1.0]
        } else {
            [0.9, 0.55, 0.1, 1.0]
        };
        ring(&mut d, None, col, [c.at[0], c.at[1]], 1.1, 0.5 * mm);
        ring(&mut d, None, col, [c.at[0], c.at[1]], 0.5, 0.5 * mm);
    }
    if let Some(c) = latest_crane(doc) {
        let col = [0.1, 0.35, 0.8, 1.0];
        for [r, _] in &c.table {
            ring(&mut d, None, [0.1, 0.35, 0.8, 0.6], [c.x, c.y], *r, 0.3 * mm);
            d.text(
                col,
                [
                    c.x + r * std::f64::consts::FRAC_1_SQRT_2,
                    c.y + r * std::f64::consts::FRAC_1_SQRT_2,
                ],
                2.8 * mm,
                &format!("R{r:.0}"),
                Anchor::Center,
            );
        }
        ring(&mut d, None, col, [c.x, c.y], 1.0, 0.8 * mm);
        d.text(col, [c.x, c.y - 2.5], 3.4 * mm, "クレーン", Anchor::Center);
        for l in crane_check(doc, &c).iter().filter(|l| !l.ok && l.mass_t >= 5.0) {
            if let Some(g) = doc.get::<Geometry>(l.id) {
                let p = g.bounds.center();
                ring(&mut d, Some(l.id), [0.85, 0.1, 0.1, 1.0], [p[0], p[1]], 2.0, 0.8 * mm);
            }
        }
    }
    d.items
}

/// 宣言的 UI: 工程 4D(日付ボタンで再生)・干渉・数量・揚重
pub fn panel(doc: &Document, day: Option<i64>) -> Value {
    let ts = tasks(doc);
    if ts.is_empty() {
        return json!({"type": "section", "title": "施工", "children": [{"type": "kv", "rows": [["状態", "con.4d の csv で工程表を読み込みます"]]}]});
    }
    let (a, b) = (
        ts.iter().map(|t| t.2.start).min().unwrap_or(0),
        ts.iter().map(|t| t.2.end).max().unwrap_or(0),
    );
    let mut ch: Vec<Value> = vec![];
    let cur = day.unwrap_or(b);
    let p = play_state(doc, cur);
    ch.push(json!({"type": "kv", "rows": [
        ["表示日", date::format(cur)],
        ["未施工 / 施工中 / 完了", format!("{} / {} / {}", p.hidden.len(), p.active.len(), p.done)],
    ]}));
    let mut btn = vec![
        json!({"type": "button", "label": format!("着工前 {}", date::format(a - 1)), "command": format!("con.play {}", json!({"date": date::format(a - 1)}))}),
    ];
    for t in &ts {
        btn.push(json!({"type": "button", "label": format!("{} 完了({})", t.1, date::format(t.2.end)), "command": format!("con.play {}", json!({"date": date::format(t.2.end)}))}));
    }
    ch.push(json!({"type": "section", "title": "4D 再生(日付へ)", "children": btn}));
    ch.push(json!({"type": "table", "columns": ["コード", "工程", "開始", "終了"],
        "rows": ts.iter().map(|t| vec![t.2.code.clone(), t.1.clone(), date::format(t.2.start), date::format(t.2.end)]).collect::<Vec<_>>()}));
    ch.push(json!({"type": "table", "columns": ["コード", "要素", "延長 m", "質量 t"],
        "rows": quantities(doc).iter().map(|r| vec![r.0.clone(), r.2.to_string(), format!("{:.0}", r.3), format!("{:.1}", r.4)]).collect::<Vec<_>>()}));
    let mut cl: Vec<(String, Clash)> = doc
        .query::<(&ElementId, &Clash)>()
        .iter()
        .map(|(i, c)| {
            (
                doc.get::<daidalos_core::components::Name>(*i)
                    .map_or(String::new(), |n| n.0.clone()),
                c.clone(),
            )
        })
        .collect();
    cl.sort_by(|x, y| y.1.depth_mm.total_cmp(&x.1.depth_mm));
    if !cl.is_empty() {
        ch.push(json!({"type": "section", "title": format!("干渉 {} 件", cl.iter().filter(|c| c.1.state != "解決").count()), "children": [{"type": "table",
            "columns": ["干渉", "深さ mm", "状態"],
            "rows": cl.iter().take(10).map(|c| vec![c.0.clone(), format!("{:.0}", c.1.depth_mm), c.1.state.clone()]).collect::<Vec<_>>()}]}));
    }
    if let Some(c) = latest_crane(doc) {
        let l = crane_check(doc, &c);
        ch.push(json!({"type": "section", "title": format!("揚重: 吊れない {} / {}", l.iter().filter(|x| !x.ok).count(), l.len()), "children": [{"type": "table",
            "columns": ["揚重物", "t", "半径 m", "定格 t", "判定"],
            "rows": l.iter().take(8).map(|x| vec![x.name.clone(), format!("{:.1}", x.mass_t), format!("{:.0}", x.radius), format!("{:.1}", x.rated_t), if x.ok { "OK".into() } else { "NG".into() }]).collect::<Vec<_>>()}]}));
    }
    json!({"type": "section", "title": "工程 4D", "children": ch})
}
