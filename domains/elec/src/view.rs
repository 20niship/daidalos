//! 電気の表示: 宣言的 UI のパネル、単線結線図・保護協調・照度分布の図面、盤リスト(xlsx)。

use daidalos_core::Document;
use daidalos_view::{Anchor, Drawing, Item};
use serde_json::{Value, json};

use crate::calc::*;
use crate::light::lux_at;
use crate::model::*;

/// 図の線・文字の色。ダークテーマでは描画側が紙の色に合わせて入れ替える
fn ink() -> [f32; 4] {
    daidalos_view::rgb(daidalos_view::plan::INK)
}
const MUTE: [f32; 4] = [0.4, 0.42, 0.47, 1.0];
const RED: [f32; 4] = [0.8, 0.22, 0.18, 1.0];
const GREEN: [f32; 4] = [0.1, 0.5, 0.25, 1.0];
const AMBER: [f32; 4] = [0.85, 0.5, 0.05, 1.0];

fn ring(d: &mut Drawing, col: [f32; 4], c: [f64; 2], r: f64, w: f64) {
    let n = 40;
    for i in 0..n {
        let (a, b) = (
            std::f64::consts::TAU * i as f64 / n as f64,
            std::f64::consts::TAU * (i + 1) as f64 / n as f64,
        );
        d.line(
            None,
            col,
            [c[0] + r * a.cos(), c[1] + r * a.sin()],
            [c[0] + r * b.cos(), c[1] + r * b.sin()],
            w,
        );
    }
}

fn rect(d: &mut Drawing, col: [f32; 4], x0: f64, y0: f64, x1: f64, y1: f64, w: f64) {
    d.outline(None, col, &[vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]]], w);
}

fn status(lf: f64) -> (&'static str, [f32; 4]) {
    if lf > 1.0 {
        ("過負荷", RED)
    } else if lf > 0.85 {
        ("余裕小", AMBER)
    } else {
        ("OK", GREEN)
    }
}

fn pct(v: f64) -> String {
    format!("{:.0} %", v * 100.0)
}

/// 左のサイドパネル: 受電・変圧器ごとの負荷・負荷率
pub fn summary_panel(doc: &Document) -> Value {
    if crate::branch::has_branch_model(doc) {
        return crate::branch::panel(doc);
    }
    let d = distribution(doc);
    let mut ch: Vec<Value> = Vec::new();
    for g in &d.groups {
        let lf = g.load_factor(d.utility.demand);
        let z = source_z(&d.utility, g.kva, g.z_pct);
        ch.push(json!({"type": "section", "title": format!("{} 3φ {:.0} kVA", g.name, g.kva), "children": [{"type": "kv", "rows": [
            ["負荷", format!("{} 回路 · {:.0} kW", g.circuits.len(), g.kw())],
            [format!("負荷率(需要率 {})", d.utility.demand), format!("{} {}", pct(lf), status(lf).0)],
            ["低圧母線の短絡", format!("{:.1} kA", isc_ka(z))],
        ]}]}));
    }
    ch.push(
        json!({"type": "section", "title": "受電", "children": [{"type": "kv", "rows": [
            ["方式", format!("高圧 {} kV 3φ3W 50 Hz", d.utility.kv)],
            ["設備容量", format!("{:.0} kW", d.kw())],
            [format!("最大需要電力(需要率 {})", d.utility.demand), format!("{:.0} kW", d.max_demand_kw())],
            ["契約電力(試算)", format!("{:.0} kW", d.contract_kw())],
            ["受電点の短絡", format!("{:.1} kA", isc_primary_ka(&d.utility))],
        ]}]}),
    );
    ch.push(json!({"type": "button", "label": "負荷計算", "command": "el.load"}));
    ch.push(json!({"type": "button", "label": "ケーブルサイズ", "command": "el.cable"}));
    ch.push(json!({"type": "button", "label": "保護協調", "command": "el.coord"}));
    ch.push(json!({"type": "button", "label": "単線結線図", "command": "el.sld"}));
    ch.push(
        json!({"type": "kv", "rows": [["注", "動力負荷は工場の設備から集計している。設備を追加すると回路が増える"]]}),
    );
    json!({"type": "section", "title": "負荷集計", "children": ch})
}

pub const PANEL_COLS: [&str; 12] = [
    "盤",
    "回路",
    "kW",
    "Ib A",
    "遮断器",
    "形",
    "ケーブル",
    "長さ m",
    "電圧降下 %",
    "短絡 kA(盤/末端)",
    "判定",
    "備考",
];

/// 盤リスト・回路表の行
pub fn panel_rows(doc: &Document) -> Vec<Vec<String>> {
    let (d, v) = calc_all(doc);
    v.iter()
        .map(|(k, _, c, x)| {
            vec![
                d.groups[*k].panel.clone(),
                c.load.clone(),
                format!("{:.1}", c.kw),
                format!("{:.0}", x.ib),
                format!("{:.0}AT/{:.0}AF", x.at, x.af),
                format!("{} {:.0} kA", x.kind, x.icu),
                format!("CV {}sq", x.pick.sq),
                format!("{:.0}", x.length),
                format!("{:.2}", x.pick.vd_pct),
                format!("{:.1} / {:.1}", x.isc_panel, x.isc_end),
                if x.ok { "OK".into() } else { "NG".into() },
                x.note.clone(),
            ]
        })
        .collect()
}

/// 右の表: 変圧器の一覧
pub fn panel(doc: &Document) -> Value {
    if crate::branch::has_branch_model(doc) {
        return crate::branch::panel(doc);
    }
    let d = distribution(doc);
    if d.groups.is_empty() {
        return json!({"type": "section", "title": "電気", "children": [{"type": "kv", "rows": [["状態", "工場に設備(消費電力のあるもの)がありません"]]}]});
    }
    let trafos: Vec<Vec<String>> = d
        .groups
        .iter()
        .map(|g| {
            let lf = g.load_factor(d.utility.demand);
            vec![
                g.name.clone(),
                format!("{:.0}", g.kva),
                format!("{}", g.circuits.len()),
                format!("{} {}", pct(lf), status(lf).0),
            ]
        })
        .collect();
    json!({"type": "section", "title": "電気", "children": [
        {"type": "table", "columns": ["変圧器", "kVA", "回路", "負荷率"], "rows": trafos},
    ]})
}

/// 下の表(広い): 変圧器の一覧と回路表
pub fn panel_wide(doc: &Document) -> Value {
    if crate::branch::has_branch_model(doc) {
        return crate::branch::panel_wide(doc);
    }
    let mut v = panel(doc);
    let rows = panel_rows(doc);
    if let Some(ch) = v["children"].as_array_mut() {
        ch.push(json!({"type": "section", "title": format!("回路表({} 回路)", rows.len()), "children": [{"type": "table", "columns": PANEL_COLS, "rows": rows}]}));
    }
    v
}

/// 盤リスト・回路表を xlsx に書く
pub fn xlsx(doc: &Document, path: &str) -> Result<(), String> {
    use rust_xlsxwriter::{Format, Workbook};
    let x = |r: rust_xlsxwriter::XlsxError| r.to_string();
    let mut wb = Workbook::new();
    let bold = Format::new().set_bold();
    let ws = wb.add_worksheet();
    ws.set_name("回路表").map_err(x)?;
    for (c, h) in PANEL_COLS.iter().enumerate() {
        ws.write_with_format(0, c as u16, *h, &bold).map_err(x)?;
    }
    for (r, row) in panel_rows(doc).iter().enumerate() {
        for (c, v) in row.iter().enumerate() {
            ws.write(r as u32 + 1, c as u16, v).map_err(x)?;
        }
    }
    ws.set_column_width(1, 22).map_err(x)?;
    let d = distribution(doc);
    let ws = wb.add_worksheet();
    ws.set_name("盤リスト").map_err(x)?;
    for (c, h) in [
        "変圧器",
        "盤",
        "kVA",
        "回路数",
        "設備容量 kW",
        "需要 kVA",
        "負荷率 %",
        "二次主幹 AT",
        "低圧短絡 kA",
    ]
    .iter()
    .enumerate()
    {
        ws.write_with_format(0, c as u16, *h, &bold).map_err(x)?;
    }
    for (r, g) in d.groups.iter().enumerate() {
        let r = r as u32 + 1;
        ws.write(r, 0, &g.name).map_err(x)?;
        ws.write(r, 1, &g.panel).map_err(x)?;
        for (c, v) in [
            g.kva,
            g.circuits.len() as f64,
            g.kw(),
            g.demand_kva(d.utility.demand),
            g.load_factor(d.utility.demand) * 100.0,
            main_at(g),
            isc_ka(source_z(&d.utility, g.kva, g.z_pct)),
        ]
        .iter()
        .enumerate()
        {
            ws.write(r, c as u16 + 2, *v).map_err(x)?;
        }
    }
    wb.save(path).map_err(x)
}

/// 図面。`kind` は `sld`・`coord:<変圧器の番号>`・`light`。なければ None
pub fn sheet(doc: &Document, kind: &str) -> Option<Vec<Item>> {
    let (k, arg) = kind.split_once(':').unwrap_or((kind, ""));
    match k {
        "sld" if crate::branch::has_branch_model(doc) => crate::branch::sld(doc),
        "sld" => sld(doc),
        "coord" => coord(doc, arg.parse().unwrap_or(0)),
        "light" => light(doc),
        _ => None,
    }
}

const P: f64 = 20.0;

fn sld(doc: &Document) -> Option<Vec<Item>> {
    let (dist, calcs) = calc_all(doc);
    if dist.groups.is_empty() {
        return None;
    }
    let mut d = Drawing::default();
    let w = 0.25;
    let ts = 4.0;
    let gap = 3.0 * P;
    // 変圧器ごとの幅
    let widths: Vec<f64> = dist
        .groups
        .iter()
        .map(|g| (g.circuits.len() as f64 * P).max(4.0 * P))
        .collect();
    let total: f64 = widths.iter().sum::<f64>() + gap * (widths.len() as f64 - 1.0);
    let mut x0 = 0.0;
    let centers: Vec<f64> = widths
        .iter()
        .map(|wd| {
            let c = x0 + wd / 2.0;
            x0 += wd + gap;
            c
        })
        .collect();
    // 受電(左端)
    let ux = centers[0].min(total / 2.0).max(0.0) - 0.0;
    let ux = ux.min(centers[0]);
    d.text(
        ink(),
        [ux - 40.0, 6.0],
        ts * 1.2,
        &format!("電力会社 {} kV 3φ3W 50 Hz", dist.utility.kv),
        Anchor::Left,
    );
    d.line(None, ink(), [ux, 2.0], [ux, -6.0], w);
    // PAS(SOG)
    d.line(None, ink(), [ux, -6.0], [ux + 3.0, -12.0], w);
    d.line(None, ink(), [ux, -12.0], [ux, -18.0], w);
    d.text(ink(), [ux + 6.0, -9.0], ts, "PAS(SOG)", Anchor::Left);
    // VCT
    rect(&mut d, ink(), ux - 3.0, -26.0, ux + 3.0, -20.0, w);
    d.line(None, ink(), [ux, -18.0], [ux, -20.0], w);
    d.text(ink(), [ux + 6.0, -23.0], ts, "VCT 取引用計器", Anchor::Left);
    // VCB
    let kva_total: f64 = dist.groups.iter().map(|g| g.kva).sum();
    let (va, vk) = vcb(&dist.utility, kva_total);
    d.line(None, ink(), [ux, -26.0], [ux, -30.0], w);
    rect(&mut d, ink(), ux - 2.5, -35.0, ux + 2.5, -30.0, w);
    d.line(None, ink(), [ux - 2.5, -30.0], [ux + 2.5, -35.0], w);
    d.line(None, ink(), [ux + 2.5, -30.0], [ux - 2.5, -35.0], w);
    d.text(
        ink(),
        [ux + 6.0, -32.0],
        ts,
        &format!("VCB {va:.0} A {vk} kA"),
        Anchor::Left,
    );
    // 高圧母線
    let by = -44.0;
    let (bx0, bx1) = (ux.min(centers[0]) - 6.0, centers[centers.len() - 1].max(ux) + 6.0);
    d.line(None, ink(), [ux, -35.0], [ux, by], w);
    d.line(None, ink(), [bx0, by], [bx1, by], 0.7);
    d.text(
        ink(),
        [bx1 - 28.0, by + 3.0],
        ts,
        &format!("{} kV 母線", dist.utility.kv),
        Anchor::Left,
    );
    for (gi, g) in dist.groups.iter().enumerate() {
        let cx = centers[gi];
        let lf = g.load_factor(dist.utility.demand);
        let (st, col) = status(lf);
        // 高圧の断路・遮断
        d.line(None, ink(), [cx, by], [cx, -50.0], w);
        rect(&mut d, ink(), cx - 1.5, -53.0, cx + 1.5, -50.0, w);
        d.line(None, ink(), [cx, -53.0], [cx, -58.0], w);
        // 変圧器(二重円)
        ring(&mut d, ink(), [cx, -62.0], 4.5, w);
        ring(&mut d, ink(), [cx, -67.0], 4.5, w);
        d.text(
            ink(),
            [cx + 7.0, -58.0],
            ts * 1.1,
            &format!("{} 3φ {:.0} kVA", g.name, g.kva),
            Anchor::Left,
        );
        d.text(
            MUTE,
            [cx + 7.0, -62.5],
            ts * 0.9,
            &format!("{} kV / {:.0} V", dist.utility.kv, V2),
            Anchor::Left,
        );
        d.text(
            col,
            [cx + 7.0, -67.0],
            ts * 0.9,
            &format!("負荷率 {} {}", pct(lf), st),
            Anchor::Left,
        );
        // 二次主遮断器
        d.line(None, ink(), [cx, -71.5], [cx, -76.0], w);
        rect(&mut d, ink(), cx - 1.5, -79.0, cx + 1.5, -76.0, w);
        d.text(
            ink(),
            [cx + 3.0, -77.5],
            ts * 0.9,
            &format!("{:.0}AT", main_at(g)),
            Anchor::Left,
        );
        // 低圧母線
        let ly = -84.0;
        d.line(None, ink(), [cx, -79.0], [cx, ly], w);
        let n = g.circuits.len();
        let span = widths[gi];
        let (lx0, lx1) = (cx - span / 2.0 - P / 2.0, cx + span / 2.0 + P / 2.0);
        d.line(None, ink(), [lx0, ly], [lx1, ly], 0.7);
        d.text(
            MUTE,
            [lx0, ly + 3.0],
            ts * 0.9,
            &format!("{} 母線", g.panel),
            Anchor::Left,
        );
        let _ = n;
        for (i, (id, c)) in g.circuits.iter().enumerate() {
            let x = cx - span / 2.0 + (i as f64 + 0.5) * span / g.circuits.len() as f64;
            let row = (i % 2) as f64;
            let yb = ly - 8.0 - row * 34.0;
            d.line(None, ink(), [x, ly], [x, yb], w);
            rect(&mut d, ink(), x - 1.2, yb - 3.0, x + 1.2, yb, w);
            let cc = calcs.iter().find(|c| c.1 == *id).map(|c| &c.3);
            let top = yb - 3.0;
            d.line(None, ink(), [x, top], [x, top - 4.0], w);
            let bw = P * 0.88;
            let y1 = top - 4.0;
            let y2 = y1 - 23.0;
            rect(
                &mut d,
                if cc.is_some_and(|c| c.ok) { ink() } else { RED },
                x - bw,
                y2,
                x + bw,
                y1,
                w,
            );
            let (name, no) = c
                .load
                .rsplit_once(" #")
                .map_or((c.load.as_str(), String::new()), |(a, b)| (a, format!("#{b}")));
            d.text(ink(), [x, y1 - 4.2], ts, name, Anchor::Center);
            d.text(ink(), [x, y1 - 8.8], ts, &no, Anchor::Center);
            d.text(
                MUTE,
                [x, y1 - 13.4],
                ts * 0.95,
                &format!("{:.0} kW", c.kw),
                Anchor::Center,
            );
            if let Some(cc) = cc {
                d.text(
                    MUTE,
                    [x, y1 - 18.0],
                    ts * 0.95,
                    &format!("{:.0}AT CV{}sq", cc.at, cc.pick.sq),
                    Anchor::Center,
                );
            }
        }
    }
    d.text(
        ink(),
        [0.0, -190.0],
        ts * 1.3,
        &format!(
            "単線結線図 受変電設備 {} kV 3φ3W 50 Hz / 低圧 {:.0} V",
            dist.utility.kv, V2
        ),
        Anchor::Left,
    );
    d.text(
        MUTE,
        [total - 90.0, -190.0],
        ts,
        "負荷は工場の設備から自動で集計",
        Anchor::Left,
    );
    Some(d.items)
}

/// 保護協調の図(両対数): 変圧器 `gi` の二次主遮断器と、分岐の遮断器(AT ごとに代表 1 本)
fn coord(doc: &Document, gi: usize) -> Option<Vec<Item>> {
    let (dist, calcs) = calc_all(doc);
    let g = dist.groups.get(gi)?;
    let mut d = Drawing::default();
    let (px, py) = (220.0, 132.0);
    let (ix0, ix1, ty0, ty1) = (10f64.log10(), 1e5f64.log10(), (0.01f64).log10(), 1e4f64.log10());
    let fx = |i: f64| (i.log10() - ix0) / (ix1 - ix0) * px;
    let fy = |t: f64| (t.log10() - ty0) / (ty1 - ty0) * py;
    let grid = [0.8, 0.8, 0.82, 1.0];
    for e in 1..=5 {
        let x = fx(10f64.powi(e));
        d.line(None, grid, [x, 0.0], [x, py], 0.15);
        let lab = match e {
            1 => "10",
            2 => "100",
            3 => "1k",
            4 => "10k",
            _ => "100k",
        };
        d.text(MUTE, [x, -5.0], 4.2, lab, Anchor::Center);
    }
    for e in -2..=4 {
        let y = fy(10f64.powi(e));
        d.line(None, grid, [0.0, y], [px, y], 0.15);
        let lab = match e {
            -2 => "0.01",
            -1 => "0.1",
            0 => "1",
            1 => "10",
            2 => "100",
            3 => "1k",
            _ => "10k",
        };
        d.text(MUTE, [-14.0, y], 4.2, lab, Anchor::Left);
    }
    rect(&mut d, ink(), 0.0, 0.0, px, py, 0.4);
    d.text(ink(), [px / 2.0, -13.0], 4.6, "電流 A(400 V 換算)", Anchor::Center);
    d.text(ink(), [-14.0, py + 8.0], 4.6, "動作時間 s", Anchor::Left);
    let curve = |d: &mut Drawing, dev: Dev, col: [f32; 4], wd: f64| {
        let mut prev: Option<[f64; 2]> = None;
        for k in 0..=240 {
            let i = 10f64 * 1e4f64.powf(k as f64 / 240.0);
            let p = dev.trip(i).map(|t| [fx(i), fy(t.clamp(0.01, 1e4))]);
            if let (Some(a), Some(b)) = (prev, p) {
                d.line(None, col, a, b, wd);
            }
            prev = p;
        }
    };
    let main = Dev::Main(main_at(g));
    let isc = isc_ka(source_z(&dist.utility, g.kva, g.z_pct)) * 1e3;
    curve(&mut d, main, RED, 0.6);
    let mut ats: Vec<f64> = calcs.iter().filter(|c| c.0 == gi).map(|c| c.3.at).collect();
    ats.sort_by(f64::total_cmp);
    ats.dedup();
    let pick: Vec<f64> = match ats.len() {
        0..=3 => ats.clone(),
        n => vec![ats[0], ats[n / 2], ats[n - 1]],
    };
    let cols = [[0.1, 0.4, 0.8, 1.0], [0.1, 0.55, 0.35, 1.0], [0.5, 0.3, 0.75, 1.0]];
    let mut ly = py - 6.0;
    d.line(None, RED, [px + 6.0, ly], [px + 14.0, ly], 0.6);
    d.text(
        ink(),
        [px + 16.0, ly],
        4.0,
        &format!("{} 主遮断器 {:.0} AT", g.panel, main.rated()),
        Anchor::Left,
    );
    let mut all_ok = true;
    for (k, at) in pick.iter().enumerate() {
        curve(&mut d, Dev::Branch(*at), cols[k], 0.5);
        let m = coordination(main, Dev::Branch(*at), isc);
        all_ok &= m >= COORD_MARGIN;
        ly -= 9.0;
        d.line(None, cols[k], [px + 6.0, ly], [px + 14.0, ly], 0.5);
        d.text(
            ink(),
            [px + 16.0, ly],
            4.0,
            &format!(
                "分岐 {:.0} AT: 余裕 {} {}",
                at,
                if m.is_finite() {
                    format!("{m:.1} 倍")
                } else {
                    "—".into()
                },
                if m >= COORD_MARGIN { "OK" } else { "NG" }
            ),
            Anchor::Left,
        );
    }
    let x = fx(isc);
    d.dashed(None, AMBER, [x, 0.0], [x, py], 0.4);
    d.text(
        AMBER,
        [x - 2.0, py - 5.0],
        4.0,
        &format!("短絡 {:.1} kA", isc / 1e3),
        Anchor::Left,
    );
    d.text(
        if all_ok { GREEN } else { RED },
        [0.0, py + 20.0],
        5.4,
        &format!(
            "保護協調 {}({}): 短絡電流まで上位が 1.3 倍以上遅く動作 → {}",
            g.name,
            g.panel,
            if all_ok { "協調 OK" } else { "協調 NG" }
        ),
        Anchor::Left,
    );
    Some(d.items)
}

/// 照度分布(逐点法・直射のみ)の色
fn lux_color(e: f64, target: f64) -> [f32; 4] {
    let t = (e / (target * 1.6)).clamp(0.0, 1.0) as f32;
    let (a, b, u) = if t < 0.5 {
        ([0.25, 0.35, 0.8], [0.2, 0.75, 0.4], t * 2.0)
    } else {
        ([0.2, 0.75, 0.4], [0.95, 0.8, 0.2], (t - 0.5) * 2.0)
    };
    [
        a[0] + (b[0] - a[0]) * u,
        a[1] + (b[1] - a[1]) * u,
        a[2] + (b[2] - a[2]) * u,
        1.0,
    ]
}

fn light(doc: &Document) -> Option<Vec<Item>> {
    let r = doc
        .query::<(&daidalos_core::ElementId, &crate::LightResult)>()
        .iter()
        .max_by_key(|x| *x.0)
        .map(|x| x.1.clone())?;
    let mut d = Drawing::default();
    let cell = 2.0;
    let (w, h) = (r.rect[2] - r.rect[0], r.rect[3] - r.rect[1]);
    let (nx, ny) = ((w / cell).ceil() as usize, (h / cell).ceil() as usize);
    for j in 0..ny {
        for i in 0..nx {
            let (x, y) = (r.rect[0] + i as f64 * cell, r.rect[1] + j as f64 * cell);
            let e = lux_at(&r, x + cell / 2.0, y + cell / 2.0);
            d.fill(
                None,
                lux_color(e, r.target),
                vec![vec![[x, y], [x + cell, y], [x + cell, y + cell], [x, y + cell]]],
            );
        }
    }
    let s = w / 70.0;
    for p in &r.points {
        d.line(None, ink(), [p[0] - 0.5 * s, p[1]], [p[0] + 0.5 * s, p[1]], 0.15 * s);
        d.line(None, ink(), [p[0], p[1] - 0.5 * s], [p[0], p[1] + 0.5 * s], 0.15 * s);
    }
    // 凡例
    let ly = r.rect[1] - 4.0 * s;
    for k in 0..8 {
        let e = r.target * 1.6 * (k as f64 + 0.5) / 8.0;
        let x = r.rect[0] + k as f64 * 6.0 * s;
        d.fill(
            None,
            lux_color(e, r.target),
            vec![vec![
                [x, ly],
                [x + 6.0 * s, ly],
                [x + 6.0 * s, ly - 2.0 * s],
                [x, ly - 2.0 * s],
            ]],
        );
        d.text(
            ink(),
            [x + 3.0 * s, ly - 4.0 * s],
            1.6 * s,
            &format!("{e:.0}"),
            Anchor::Center,
        );
    }
    d.text(
        ink(),
        [r.rect[0], r.rect[3] + 5.0 * s],
        2.4 * s,
        &format!(
            "照度分布(逐点法・直射のみ) 灯具 {} 台({}×{}、{:.0} lm / {:.0} W、高さ {:.1} m)",
            r.count, r.nx, r.ny, r.flux, r.watt, r.height
        ),
        Anchor::Left,
    );
    d.text(
        ink(),
        [r.rect[0], r.rect[3] + 9.5 * s],
        2.4 * s,
        &format!(
            "光束法の平均 {:.0} lx(目標 {:.0})  逐点法 平均 {:.0} / 最小 {:.0} / 最大 {:.0} lx",
            r.avg_lumen, r.target, r.avg, r.min, r.max
        ),
        Anchor::Left,
    );
    Some(d.items)
}
