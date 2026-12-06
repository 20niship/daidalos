//! CAM の表示: 工具経路図(上から見る)・シミュレーション図・宣言的 UI のパネル・NC 表示・段取り指示書(HTML)。

use daidalos_core::Document;
use daidalos_view::{Anchor, Drawing, Item, rgb};
use serde_json::{Value, json};

use crate::{OpPath, Plan, Post, Sim, kind_label, path::Kind, plan};

const MUTE: [f32; 4] = [0.45, 0.47, 0.52, 1.0];
const COLORS: [[f32; 4]; 6] = [
    [0.15, 0.4, 0.8, 1.0],
    [0.82, 0.3, 0.15, 1.0],
    [0.1, 0.55, 0.3, 1.0],
    [0.6, 0.25, 0.7, 1.0],
    [0.85, 0.55, 0.05, 1.0],
    [0.05, 0.55, 0.6, 1.0],
];

fn mmss(s: f64) -> String {
    format!("{}:{:02}", (s / 60.0) as u32, (s % 60.0) as u32)
}

fn ink() -> [f32; 4] {
    rgb(daidalos_view::plan::INK)
}

fn rect(lo: [f64; 3], hi: [f64; 3]) -> Vec<[f64; 2]> {
    vec![[lo[0], lo[1]], [hi[0], lo[1]], [hi[0], hi[1]], [lo[0], hi[1]]]
}

/// `cam:path`(工具経路)・`cam:sim`(シミュレーション)の図面
pub fn sheet(doc: &Document, kind: &str) -> Option<Vec<Item>> {
    let pl = plan(doc)?.ok()?;
    let mut d = Drawing::default();
    // 素材は点線、部品の辺は薄い線
    for (i, p) in rect(pl.job.stock_min, pl.job.stock_max).iter().enumerate() {
        let q = rect(pl.job.stock_min, pl.job.stock_max)[(i + 1) % 4];
        d.dashed(None, MUTE, *p, q, 0.3);
    }
    if kind == "cam:sim" {
        let s = pl.sim();
        sim_cells(&mut d, &s);
    }
    for e in &pl.built.edges {
        for w in e.windows(2) {
            d.line(
                None,
                if kind == "cam:sim" { ink() } else { MUTE },
                [w[0][0], w[0][1]],
                [w[1][0], w[1][1]],
                0.25,
            );
        }
    }
    if kind != "cam:sim" {
        for (i, (op, p)) in pl.job.ops.iter().zip(&pl.paths).enumerate() {
            path_lines(&mut d, p, COLORS[i % COLORS.len()]);
            let at = [pl.job.stock_min[0] + 2.0, pl.job.stock_max[1] + 6.0 + 5.0 * i as f64];
            d.text(
                COLORS[i % COLORS.len()],
                [at[0], at[1]],
                3.2,
                &format!("{} {} T{} {}", op.name, kind_label(&op.kind), op.tool, mmss(pl.secs[i])),
                Anchor::Left,
            );
        }
    } else {
        let s = pl.sim().summary();
        d.text(
            ink(),
            [pl.job.stock_min[0], pl.job.stock_max[1] + 6.0],
            3.6,
            &format!(
                "削り残し {} セル({:.0} mm³) / 過切削 {} セル({:.0} mm³)   緑: 設計どおり 橙: 削り残し 赤: 過切削",
                s.left_cells, s.left_mm3, s.over_cells, s.over_mm3
            ),
            Anchor::Left,
        );
    }
    // G54 の原点
    let g = pl.job.g54;
    d.line(None, ink(), [g[0] - 4.0, g[1]], [g[0] + 4.0, g[1]], 0.4);
    d.line(None, ink(), [g[0], g[1] - 4.0], [g[0], g[1] + 4.0], 0.4);
    d.text(ink(), [g[0] + 1.0, g[1] - 7.0], 3.0, "G54", Anchor::Left);
    Some(d.items)
}

fn path_lines(d: &mut Drawing, p: &OpPath, c: [f32; 4]) {
    let mut cur: Option<[f64; 3]> = None;
    for m in &p.moves {
        if let Some(a) = cur {
            let (s, e) = ([a[0], a[1]], [m.p[0], m.p[1]]);
            match m.kind {
                Kind::Rapid => d.dashed(None, [0.6, 0.6, 0.65, 1.0], s, e, 0.12),
                _ if s != e => d.line(None, c, s, e, 0.3),
                _ => d.circle(None, c, e, 0.6, 0.2),
            }
        }
        cur = Some(m.p);
    }
    for h in &p.drills {
        d.circle(None, c, h.xy, 1.2, 0.3);
    }
}

fn sim_cells(d: &mut Drawing, s: &Sim) {
    let (lo, hi) = s
        .design
        .iter()
        .fold((f32::MAX, f32::MIN), |(a, b), v| (a.min(*v), b.max(*v)));
    for j in 0..s.h {
        let mut i = 0;
        while i < s.w {
            let col = |i: usize| -> u32 {
                let k = j * s.w + i;
                match s.state[k] {
                    1 => 100,
                    2 => 101,
                    _ => ((s.rem[k] - lo) / (hi - lo).max(1.0) * 6.0).round() as u32,
                }
            };
            let c = col(i);
            let mut e = i + 1;
            while e < s.w && col(e) == c {
                e += 1;
            }
            let color = match c {
                100 => [0.95, 0.55, 0.1, 1.0],
                101 => [0.85, 0.1, 0.1, 1.0],
                n => {
                    let t = n as f32 / 6.0;
                    [0.72 - 0.35 * t, 0.9 - 0.3 * t, 0.75 - 0.35 * t, 1.0]
                }
            };
            let (x0, x1) = (s.x0 + i as f64 * crate::CELL, s.x0 + e as f64 * crate::CELL);
            let (y0, y1) = (s.y0 + j as f64 * crate::CELL, s.y0 + (j + 1) as f64 * crate::CELL);
            d.fill(None, color, vec![vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]]]);
            i = e;
        }
    }
}

fn empty(title: &str, why: &str) -> Value {
    json!({"type": "section", "title": title, "children": [{"type": "kv", "rows": [["状態", why]]}]})
}

fn rows(pl: &Plan) -> Vec<Vec<String>> {
    pl.job
        .ops
        .iter()
        .enumerate()
        .map(|(i, o)| {
            let t = pl.job.tool(o.tool);
            vec![
                o.name.clone(),
                format!("{} T{}", kind_label(&o.kind), o.tool),
                format!("{:.0} / {:.0}", t.map_or(0.0, |t| t.rpm), t.map_or(0.0, |t| t.feed)),
                mmss(pl.secs[i]),
            ]
        })
        .collect()
}

const COLS: [&str; 4] = ["工程", "内容", "S / F", "時間"];

/// 左のサイドパネル: 段取りと工具ライブラリ
pub fn side_panel(doc: &Document) -> Value {
    let Some(r) = plan(doc) else {
        return json!({"type": "section", "title": "CAM", "children": [
            {"type": "kv", "rows": [["状態", "段取りがありません"]]},
            {"type": "button", "label": "段取り・原点", "command": "cam.setup"}]});
    };
    let j = match &r {
        Ok(p) => p.job.clone(),
        Err(_) => return empty("CAM", r.err().as_deref().unwrap_or("")),
    };
    let tools: Vec<Vec<String>> = j
        .tools
        .iter()
        .map(|t| {
            vec![
                format!("T{}", t.no),
                t.name.clone(),
                format!("{:.0}", t.rpm),
                format!("{:.0}", t.feed),
            ]
        })
        .collect();
    json!({"type": "section", "title": "段取り", "children": [
        {"type": "kv", "rows": [
            ["素材", format!("{:.0} × {:.0} × {:.0} mm", j.stock_max[0] - j.stock_min[0], j.stock_max[1] - j.stock_min[1], j.stock_max[2] - j.stock_min[2])],
            ["G54", "素材の左手前の上面角".to_string()],
            ["機械", j.machine.clone()],
            ["治具", j.fixture.clone()],
        ]},
        {"type": "section", "title": "工具ライブラリ", "children": [{"type": "table", "columns": ["T", "工具", "S", "F"], "rows": tools}]},
        {"type": "button", "label": "加工シミュレーション", "command": "cam.sim"},
        {"type": "button", "label": "NC 出力", "command": "cam.post"},
    ]})
}

/// 右の表: 工程一覧と加工時間
pub fn panel(doc: &Document) -> Value {
    match plan(doc) {
        None => empty("CAM", "段取りがありません(cam.setup)"),
        Some(Err(e)) => empty("CAM", &e),
        Some(Ok(pl)) => {
            let total: f64 = pl.secs.iter().sum();
            json!({"type": "section", "title": "工程", "children": [
                {"type": "table", "columns": COLS, "rows": rows(&pl)},
                {"type": "kv", "rows": [["加工時間(見積もり)", mmss(total)], ["穴(B-rep の円筒面)", format!("{} 個", pl.built.holes.len())]]},
            ]})
        }
    }
}

/// 下の「表・結果」: 工程の表と NC プログラム
pub fn panel_wide(doc: &Document) -> Value {
    let mut v = panel(doc);
    if let Some(Ok(pl)) = plan(doc) {
        let nc = pl.nc(&Post::fanuc_0i_mf());
        let text: String = nc.lines().take(160).collect::<Vec<_>>().join("\n");
        if let Some(ch) = v["children"].as_array_mut() {
            ch.push(json!({"type": "section", "title": format!("NC プログラム(FANUC 0i-MF、{} 行)", nc.lines().count()), "children": [{"type": "code", "text": text}]}));
        }
    }
    v
}

/// 段取り指示書(HTML。ブラウザから PDF に印刷できる)
pub fn setup_html(pl: &Plan) -> String {
    let j = &pl.job;
    let mut s = format!(
        "<!doctype html><meta charset=utf-8><title>段取り指示書 {n}</title><style>body{{font-family:sans-serif;margin:24px}}table{{border-collapse:collapse}}td,th{{border:1px solid #888;padding:4px 8px}}</style><h1>段取り指示書: {n}</h1><p>機械: {m} / 治具: {f}</p><p>素材: {sx:.1} × {sy:.1} × {sz:.1} mm / ワーク原点 G54: 素材の左手前の上面角(部品座標 {gx:.1}, {gy:.1}, {gz:.1})</p><h2>工具</h2><table><tr><th>T</th><th>工具</th><th>径</th><th>刃数</th><th>S rpm</th><th>F mm/min</th></tr>",
        n = j.name,
        m = j.machine,
        f = j.fixture,
        sx = j.stock_max[0] - j.stock_min[0],
        sy = j.stock_max[1] - j.stock_min[1],
        sz = j.stock_max[2] - j.stock_min[2],
        gx = j.g54[0],
        gy = j.g54[1],
        gz = j.g54[2],
    );
    for t in &j.tools {
        s += &format!(
            "<tr><td>T{}</td><td>{}</td><td>φ{}</td><td>{}</td><td>{:.0}</td><td>{:.0}</td></tr>",
            t.no, t.name, t.dia, t.flutes, t.rpm, t.feed
        );
    }
    s += "</table><h2>工程</h2><table><tr><th>工程</th><th>種類</th><th>工具</th><th>時間</th></tr>";
    for (i, o) in j.ops.iter().enumerate() {
        s += &format!(
            "<tr><td>{}</td><td>{}</td><td>T{}</td><td>{}</td></tr>",
            o.name,
            kind_label(&o.kind),
            o.tool,
            mmss(pl.secs[i])
        );
    }
    s += &format!("</table><p>加工時間(見積もり): {}</p>", mmss(pl.secs.iter().sum()));
    s
}
