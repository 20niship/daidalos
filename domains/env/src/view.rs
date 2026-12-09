//! 環境の表示: 等時間日影図・時刻日影図・天空図・日射量の図面(m 単位のベクタ)と、宣言的 UI のパネル。

use daidalos_core::Document;
use daidalos_view::{Anchor, Drawing, Item, Shape, rgb};
use serde_json::{Value, json};

use crate::shadow::{self, Building, Iso, P2};
use crate::{Site, analysis, site_or_default, solar, sun};

/// 文字の高さの基準(m)
const U: f64 = 3.6;

/// 日影時間の帯(下限 h)と色。凡例と同じ
const BANDS: [(f64, &str, u32); 6] = [
    (1.0, "1–2 時間", 0xe6edfb),
    (2.0, "2–2.5", 0xd0def6),
    (2.5, "2.5–3", 0xb7c9ee),
    (3.0, "3–4", 0x97b0e3),
    (4.0, "4–5", 0x7090d2),
    (5.0, "5 時間以上", 0x4a69be),
];

fn band(h: f64) -> Option<usize> {
    BANDS.iter().rposition(|b| h >= b.0 - 1e-6)
}

fn ink() -> [f32; 4] {
    rgb(daidalos_view::plan::INK)
}

fn alpha(c: [f32; 4], a: f32) -> [f32; 4] {
    [c[0], c[1], c[2], a]
}

/// 外接の軸平行な矩形の塗り(三角形分割を省く)
pub fn rect(d: &mut Drawing, col: [f32; 4], x0: f64, y0: f64, x1: f64, y1: f64) {
    let ring = vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]];
    let tris = vec![[ring[0], ring[1], ring[2]], [ring[0], ring[2], ring[3]]];
    d.items.push(Item {
        id: None,
        color: col,
        shape: Shape::Fill {
            rings: vec![ring],
            tris,
        },
    });
}

fn ring_of(d: &mut Drawing, col: [f32; 4], poly: &[P2], w: f64, dashed: bool) {
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
        if dashed {
            d.dashed(None, col, a, b, w);
        } else {
            d.line(None, col, a, b, w);
        }
    }
}

/// 凸多角形(反時計回り)を `dist` だけ外へ広げた輪郭(角は丸める)
pub fn offset_ring(poly: &[P2], dist: f64) -> Vec<P2> {
    let n = poly.len();
    let mut out = Vec::new();
    for i in 0..n {
        let (p, v, q) = (poly[(i + n - 1) % n], poly[i], poly[(i + 1) % n]);
        let nrm = |a: P2, b: P2| {
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let l = dx.hypot(dy).max(1e-12);
            [dy / l, -dx / l]
        };
        let (n0, n1) = (nrm(p, v), nrm(v, q));
        let (a0, a1) = (n0[1].atan2(n0[0]), n1[1].atan2(n1[0]));
        let mut da = a1 - a0;
        while da < 0.0 {
            da += std::f64::consts::TAU;
        }
        let steps = 8;
        for s in 0..=steps {
            let a = a0 + da * s as f64 / steps as f64;
            out.push([v[0] + dist * a.cos(), v[1] + dist * a.sin()]);
        }
    }
    out
}

/// 測定点の既定: 敷地の北の境界の中央、GL + 1.5 m
pub fn sky_point(s: &Site, b: &Building) -> [f64; 3] {
    if s.sky != [0.0; 3] {
        return s.sky;
    }
    let poly = shadow::site_polygon(s, b);
    let (lo, hi) = shadow::bbox(&poly);
    [(lo[0] + hi[0]) / 2.0, hi[1], 1.5]
}

pub fn summary(iso: &Iso) -> String {
    let judge = |ok: bool| {
        if !iso.target {
            "規制対象外"
        } else if ok {
            "適合"
        } else {
            "超過"
        }
    };
    format!(
        "等時間日影図: 5 m ライン 最大 {:.1} h / 規制 {:.1} h({})、10 m ライン 最大 {:.1} h / 規制 {:.1} h({})",
        iso.max5,
        iso.reg.l5,
        judge(iso.ok5()),
        iso.max10,
        iso.reg.l10,
        judge(iso.ok10())
    )
}

fn dms(deg: f64) -> String {
    let (d, m) = (deg.trunc(), (deg.fract().abs() * 60.0).round());
    format!("{d:.0}°{m:.0}′")
}

/// 図面。`kind` は env:isochrone / env:shadow / env:sky / env:solar。建物がなければ None
pub fn sheet(doc: &Document, kind: &str) -> Option<Vec<Item>> {
    // ADS の平面図・天空率の図は、建物がなくても出す(敷地入力の作図面)
    if matches!(kind, "env:ads" | "env:skyrate") {
        return Some(crate::ads_view::sheet(doc, kind));
    }
    let Some((site, b, iso)) = analysis(doc) else {
        return Some(crate::ads_view::sheet(doc, "env:ads"));
    };
    let mut d = Drawing::default();
    match kind {
        "env:sky" => sky_sheet(&mut d, &site, &b),
        "env:solar" => solar_sheet(&mut d, doc)?,
        _ => map_sheet(&mut d, &site, &b, &iso, kind == "env:shadow"),
    }
    Some(d.items)
}

fn map_sheet(d: &mut Drawing, site: &Site, b: &Building, iso: &Iso, hourly: bool) {
    let poly = shadow::site_polygon(site, b);
    let (lo, hi) = shadow::bbox(&poly);
    // 等時間日影: 同じ帯が横に続くところは 1 枚にまとめる
    if !hourly {
        for iy in 0..iso.ny {
            let mut ix = 0;
            while ix < iso.nx {
                let Some(k) = band(iso.at(ix, iy)) else {
                    ix += 1;
                    continue;
                };
                let s = ix;
                while ix < iso.nx && band(iso.at(ix, iy)) == Some(k) {
                    ix += 1;
                }
                let (x0, y0) = (
                    iso.origin[0] + s as f64 * iso.cell,
                    iso.origin[1] + iy as f64 * iso.cell,
                );
                rect(
                    d,
                    rgb(BANDS[k].2),
                    x0,
                    y0,
                    iso.origin[0] + ix as f64 * iso.cell,
                    y0 + iso.cell,
                );
            }
        }
    }
    // 時刻ごとの日影の外形(8〜16 時)。時刻日影図では 1 時間ごとに薄く塗る
    for h in 8..=16 {
        let Some(sh) = shadow::shadow_at(site, b, h as f64) else {
            continue;
        };
        if hourly {
            let t = (h - 8) as f32 / 8.0;
            let col = [0.25 + 0.4 * t, 0.4 + 0.2 * t, 0.85 - 0.4 * t, 0.16];
            d.fill(None, col, vec![sh.clone()]);
        }
        ring_of(d, rgb(0x5d7aa8), &sh, 0.12, false);
        // 影の先端(北側で一番遠い点)に時刻
        let tip = sh.iter().copied().max_by(|a, c| a[1].total_cmp(&c[1])).unwrap_or(sh[0]);
        d.text(
            rgb(0x5d7aa8),
            [tip[0], tip[1] + 0.9 * U],
            0.8 * U,
            &format!("{h}時"),
            Anchor::Center,
        );
    }
    // 敷地境界・建物
    ring_of(d, ink(), &poly, 0.25, false);
    d.text(ink(), [lo[0] + 1.0, lo[1] + 1.2 * U], U, "敷地境界線", Anchor::Left);
    d.fill(None, rgb(0x9aa0a8), vec![b.hull.clone()]);
    let c = [
        (shadow::bbox(&b.hull).0[0] + shadow::bbox(&b.hull).1[0]) / 2.0,
        (shadow::bbox(&b.hull).0[1] + shadow::bbox(&b.hull).1[1]) / 2.0,
    ];
    d.text(
        rgb(0xffffff),
        c,
        1.4 * U,
        &format!("建物 H = {:.1} m", b.height),
        Anchor::Center,
    );
    // 規制ライン
    let red = rgb(0xd0352b);
    let l5 = offset_ring(&poly, 5.0);
    let l10 = offset_ring(&poly, 10.0);
    ring_of(d, alpha(red, 0.9), &l5, 0.2, true);
    ring_of(d, rgb(0xd98a1c), &l10, 0.2, true);
    let (flo, fhi) = shadow::bbox(&l10);
    let judge = |ok: bool| {
        if !iso.target {
            "対象外"
        } else if ok {
            "適合"
        } else {
            "超過"
        }
    };
    d.text(
        red,
        [(flo[0] + fhi[0]) / 2.0, flo[1] - 3.5 * U],
        U,
        &format!(
            "5 m ライン(規制 {:.1} 時間 / 最大 {:.1} 時間: {})",
            iso.reg.l5,
            iso.max5,
            judge(iso.ok5())
        ),
        Anchor::Center,
    );
    d.text(
        rgb(0xb06a00),
        [(flo[0] + fhi[0]) / 2.0, flo[1] - 6.0 * U],
        U,
        &format!(
            "10 m ライン(規制 {:.1} 時間 / 最大 {:.1} 時間: {})",
            iso.reg.l10,
            iso.max10,
            judge(iso.ok10())
        ),
        Anchor::Center,
    );
    // 凡例(右)
    let lx = fhi[0] + 8.0;
    d.text(ink(), [lx, fhi[1] - 2.0 * U], 1.1 * U, "等時間日影", Anchor::Left);
    for (i, (_, label, col)) in BANDS.iter().enumerate() {
        let y = fhi[1] - (4.6 + 2.0 * i as f64) * U;
        rect(d, rgb(*col), lx, y - 0.7 * U, lx + 1.6 * U, y + 0.7 * U);
        d.text(ink(), [lx + 2.2 * U, y], 0.9 * U, label, Anchor::Left);
    }
    // 方位
    let n = [flo[0] + 3.0 * U, fhi[1] - 2.5 * U];
    d.line(None, ink(), [n[0], n[1] - 2.0 * U], [n[0], n[1] + 2.0 * U], 0.25);
    d.line(
        None,
        ink(),
        [n[0], n[1] + 2.0 * U],
        [n[0] - 0.6 * U, n[1] + 0.8 * U],
        0.25,
    );
    d.line(
        None,
        ink(),
        [n[0], n[1] + 2.0 * U],
        [n[0] + 0.6 * U, n[1] + 0.8 * U],
        0.25,
    );
    d.text(ink(), [n[0], n[1] + 3.2 * U], U, "真北", Anchor::Center);
    // 図の表題
    d.text(
        ink(),
        [(flo[0] + fhi[0]) / 2.0, flo[1] - 9.5 * U],
        1.2 * U,
        &format!(
            "{}  冬至日 真太陽時 8〜16 時  測定面 GL+{:.1} m  北緯 {}  {}",
            if hourly {
                "時刻日影図"
            } else {
                "等時間日影図・時刻日影図"
            },
            iso.reg.plane,
            dms(site.lat),
            site.zone
        ),
        Anchor::Center,
    );
    let _ = hi;
}

fn sky_sheet(d: &mut Drawing, site: &Site, b: &Building) {
    let p = sky_point(site, b);
    let r = 30.0;
    let cell = r * 2.0 / 36.0 * 0.95;
    for (x, y, hit) in shadow::sky_samples(b, p) {
        let col = if hit { rgb(0x8a929c) } else { rgb(0x9fc4ee) };
        rect(
            d,
            col,
            x * r - cell / 2.0,
            y * r - cell / 2.0,
            x * r + cell / 2.0,
            y * r + cell / 2.0,
        );
    }
    let circle: Vec<P2> = (0..90)
        .map(|i| {
            let a = std::f64::consts::TAU * i as f64 / 90.0;
            [r * a.cos(), r * a.sin()]
        })
        .collect();
    ring_of(d, ink(), &circle, 0.3, false);
    let ratio = shadow::sky_ratio(b, p);
    d.text(
        ink(),
        [0.0, r + 2.0 * U],
        1.4 * U,
        &format!("天空率 {:.1} %", ratio * 100.0),
        Anchor::Center,
    );
    d.text(
        ink(),
        [0.0, r + 5.0 * U],
        U,
        "(上: 北)  灰色: 建物に遮られる方向、青: 空",
        Anchor::Center,
    );
    d.text(
        ink(),
        [0.0, -r - 3.0 * U],
        U,
        &format!("測定点 ({:.1}, {:.1}) GL+{:.1} m  正射影の天空図", p[0], p[1], p[2]),
        Anchor::Center,
    );
}

fn solar_sheet(d: &mut Drawing, doc: &Document) -> Option<()> {
    let r = solar::roof(doc).ok()?;
    let max = r.insolation.monthly.iter().copied().fold(1.0, f64::max);
    let (w, h) = (6.0, 50.0);
    // 共通のカラーマップ(月の日射量で色分けし、凡例を右に出す)
    let mut cs = daidalos_view::ColorScale::new(daidalos_view::Palette::Turbo, 0.0, max, "日射量", "kWh/m²");
    cs.fit(r.insolation.monthly.iter().copied());
    for (m, v) in r.insolation.monthly.iter().enumerate() {
        let x = m as f64 * (w + 2.0);
        rect(d, cs.color(*v), x, 0.0, x + w, v / max * h);
        d.text(
            ink(),
            [x + w / 2.0, -2.0 * U],
            0.9 * U,
            &format!("{}月", m + 1),
            Anchor::Center,
        );
        d.text(
            ink(),
            [x + w / 2.0, v / max * h + U],
            0.8 * U,
            &format!("{v:.0}"),
            Anchor::Center,
        );
    }
    d.line(None, ink(), [-1.0, 0.0], [12.0 * 8.0, 0.0], 0.2);
    cs.legend(d, [12.0 * 8.0 + 4.0, 0.0], [3.0, h], 1.2 * U);
    d.text(
        ink(),
        [48.0, h + 6.0 * U],
        1.3 * U,
        &format!("屋根の月別日射量 kWh/m²(年間 {:.0} kWh/m²)", r.insolation.annual),
        Anchor::Center,
    );
    d.text(
        ink(),
        [48.0, h + 3.5 * U],
        U,
        &format!(
            "{}  屋根 {:.0} m² → 太陽光 約 {:.0} kW・年 {:.0} MWh",
            r.insolation.source,
            r.area,
            r.pv_kw,
            r.pv_kwh / 1e3
        ),
        Anchor::Center,
    );
    Some(())
}

/// 右(プロパティ)の宣言的 UI。建物の形が変わると、次の描画で自動で再計算される
pub fn panel(doc: &Document) -> Value {
    let mut tabs = crate::ads_view::tables(doc);
    let Some((site, b, iso)) = analysis(doc) else {
        tabs.push(json!({"type": "section", "title": "日影規制", "children": [
            {"type": "kv", "rows": [["建物", "建物ブロックがありません(工程メニュー: 建物)"]]}]}));
        return json!({"type": "section", "title": "プロパティ表", "children": tabs});
    };
    let judge = |ok: bool| {
        if !iso.target {
            "対象外"
        } else if ok {
            "適合"
        } else {
            "超過"
        }
    };
    let mut ch = vec![json!({"type": "kv", "rows": [
        ["用途地域", site.zone],
        ["測定面", format!("GL + {:.1} m", iso.reg.plane)],
        ["建物高さ", format!("{:.1} m({})", b.height, if iso.target { "規制の対象" } else { "規制の対象外" })],
        ["5 m ライン", format!("{:.1} / {:.1} 時間 {}", iso.max5, iso.reg.l5, judge(iso.ok5()))],
        ["10 m ライン", format!("{:.1} / {:.1} 時間 {}", iso.max10, iso.reg.l10, judge(iso.ok10()))],
    ]})];
    if let Ok(r) = solar::roof(doc) {
        ch.push(json!({"type": "kv", "rows": [
            ["屋根の年間日射量", format!("{:.0} kWh/m²", r.insolation.annual)],
            ["太陽光の設置可能量", format!("約 {:.0} kW", r.pv_kw)],
        ]}));
        ch.push(json!({"type": "chart", "kind": "bar", "title": "月別日射量 kWh/m²", "series": r.insolation.monthly}));
    }
    tabs.push(json!({"type": "section", "title": "日影規制", "children": ch}));
    json!({"type": "section", "title": "プロパティ表", "children": tabs})
}

/// 左のサイドパネル: 設定・操作
pub fn side_panel(doc: &Document) -> Value {
    let menu = crate::ads_view::process_menu(doc);
    let s = site_or_default(doc);
    let mut ch = vec![json!({"type": "kv", "rows": [
        ["緯度・経度", format!("北緯 {} ・ 東経 {}", dms(s.lat), dms(s.lon))],
        ["用途地域", s.zone],
        ["日射", if s.weather.is_empty() { format!("晴天モデル × {:.2}", s.clearness) } else { s.weather }],
    ]})];
    if let Some(b) = shadow::building(doc) {
        let d = sun::direction(site_or_default(doc).lat, sun::WINTER_SOLSTICE_DECL, 12.0);
        ch.push(json!({"type": "kv", "rows": [
            ["冬至の南中高度", format!("{:.1}°", sun::altitude(d).to_degrees())],
            ["建物の外形", format!("{:.0} m²", shadow::area(&b.hull))],
        ]}));
    }
    for (l, c) in [
        ("天空率(1 点)", "env.sky"),
        ("日射量", "env.solar"),
        ("省エネ入力値を集計", "env.energy"),
    ] {
        ch.push(json!({"type": "button", "label": l, "command": c}));
    }
    json!({"type": "section", "title": "日影・環境", "children": [menu, json!({"type": "section", "title": "環境", "children": ch})]})
}
