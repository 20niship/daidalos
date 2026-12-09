//! ADS 風の平面図(敷地・道路・ブロック・測定点・天空図)と、工程メニュー・プロパティ表の宣言的 UI。

use daidalos_core::Document;
use daidalos_view::{Anchor, Drawing, Item, rgb};
use serde_json::{Value, json};

use crate::ads::{self, Block, EdgeKind, Lot, Prism, Region, SkyRow};
use crate::shadow::{self, P2};

type Bounds = (P2, P2);

fn grow(b: &mut Option<Bounds>, p: P2) {
    let (lo, hi) = b.get_or_insert((p, p));
    for k in 0..2 {
        lo[k] = lo[k].min(p[k]);
        hi[k] = hi[k].max(p[k]);
    }
}

fn ring(d: &mut Drawing, c: [f32; 4], poly: &[P2], w: f64, dashed: bool) {
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
        if dashed {
            d.dashed(None, c, a, b, w);
        } else {
            d.line(None, c, a, b, w);
        }
    }
}

fn mid(a: P2, b: P2) -> P2 {
    [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]
}

fn pct(v: f64) -> String {
    format!("{:.2}", v * 100.0)
}

/// 平面図。`kind` が `env:skyrate` なら右に天空図(最も差の小さい測定点の適合・計画)を足す
pub fn sheet(doc: &Document, kind: &str) -> Vec<Item> {
    let mut d = Drawing::default();
    let lot = ads::lot(doc).map(|l| l.1);
    let blocks = ads::blocks(doc);
    let traces = ads::traces(doc);
    let mut bb: Option<Bounds> = None;
    for t in &traces {
        grow(&mut bb, t.start);
        grow(&mut bb, t.end);
    }
    if let Some(l) = &lot {
        l.boundary.iter().for_each(|p| grow(&mut bb, *p));
    }
    for (_, b) in &blocks {
        b.poly.iter().for_each(|p| grow(&mut bb, *p));
    }
    let regs: Vec<Region> = lot
        .as_ref()
        .map(|l| ads::regions(l, &blocks.iter().map(|b| b.1.clone()).collect::<Vec<_>>()))
        .unwrap_or_default();
    for r in &regs {
        r.points.iter().for_each(|p| grow(&mut bb, *p));
    }
    // 最低 40 m × 30 m の作図範囲(クリックで敷地を置ける広さ)。格子は 10 m(広ければ粗く)
    let (mut lo, mut hi) = bb.unwrap_or(([0.0, 0.0], [40.0, 30.0]));
    for k in 0..2 {
        let min = [40.0, 30.0][k];
        let pad = 6.0;
        let (c, w) = ((lo[k] + hi[k]) / 2.0, (hi[k] - lo[k] + 2.0 * pad).max(min));
        (lo[k], hi[k]) = (c - w / 2.0, c + w / 2.0);
    }
    let step = ((hi[0] - lo[0]).max(hi[1] - lo[1]) / 20.0).max(10.0).round();
    let u = ((hi[0] - lo[0]).max(hi[1] - lo[1]) / 32.0).max(0.8); // 文字の大きさ(m)
    let grid = [0.5, 0.5, 0.55, 0.3];
    let (mut x, mut y) = ((lo[0] / step).floor() * step, (lo[1] / step).floor() * step);
    while x <= hi[0] {
        d.line(None, grid, [x, lo[1]], [x, hi[1]], 0.03 * u);
        x += step;
    }
    while y <= hi[1] {
        d.line(None, grid, [lo[0], y], [hi[0], y], 0.03 * u);
        y += step;
    }
    // 下図(DXF)
    for t in &traces {
        d.line(None, [0.62, 0.64, 0.68, 1.0], t.start, t.end, 0.05 * u);
    }
    if let Some(l) = &lot {
        divider_layer(&mut d, l, (lo, hi), u);
        lot_layer(&mut d, l, u);
        north(&mut d, l.north, [hi[0] - 4.0 * u, hi[1] - 6.0 * u], 2.5 * u, u);
    }
    // ブロック: 斜線・日影の対象でないものはピンク
    for (i, (_, b)) in blocks.iter().enumerate() {
        let off = !(b.slant && b.shade) || b.hollow;
        let col = if b.hollow {
            [0.85, 0.85, 0.9, 0.35]
        } else if off {
            [0.96, 0.62, 0.72, 0.8]
        } else {
            [0.55, 0.58, 0.64, 0.85]
        };
        d.fill(None, col, vec![b.poly.clone()]);
        ring(&mut d, rgb(0x2a3140), &b.poly, 0.08 * u, false);
        let c = b.poly.iter().fold([0.0; 2], |a, p| {
            [a[0] + p[0] / b.poly.len() as f64, a[1] + p[1] / b.poly.len() as f64]
        });
        d.text(
            rgb(0x10141c),
            c,
            1.1 * u,
            &format!("B{} H={:.1}", i + 1, b.height()),
            Anchor::Center,
        );
    }
    // 算定領域: 適合建築物(破線)・測定点・位置確認線
    let mut rows: Vec<SkyRow> = Vec::new();
    for r in &regs {
        if let Some(c) = &r.conform {
            ring(&mut d, rgb(0x2f6fd0), &c.poly, 0.07 * u, true);
            d.text(
                rgb(0x2f6fd0),
                mid(c.poly[0], c.poly[2]),
                0.9 * u,
                "適合建築物",
                Anchor::Center,
            );
        }
        rows.extend(ads::sky_rows(r));
    }
    let key = |r: &SkyRow| (r.edge, r.no);
    for r in &rows {
        let col = if r.ok() { rgb(0x1f9d55) } else { rgb(0xd33030) };
        d.circle(None, col, r.p, 0.35 * u, 0.08 * u);
        d.text(
            col,
            [r.p[0], r.p[1] - 1.1 * u],
            0.8 * u,
            &format!("{}", r.no),
            Anchor::Center,
        );
        // 位置確認線: 測定点から最も近い計画建築物の頂点へ
        let near = blocks
            .iter()
            .filter(|b| b.1.slant && !b.1.hollow)
            .flat_map(|b| b.1.poly.iter().copied())
            .min_by(|a, b| {
                (a[0] - r.p[0])
                    .hypot(a[1] - r.p[1])
                    .total_cmp(&(b[0] - r.p[0]).hypot(b[1] - r.p[1]))
            });
        if let Some(n) = near {
            d.dashed(None, [col[0], col[1], col[2], 0.45], r.p, n, 0.03 * u);
        }
    }
    if kind == "env:skyrate"
        && let Some(w) = rows.iter().min_by(|a, b| a.diff().total_cmp(&b.diff()))
        && let Some(r) = regs.iter().find(|r| r.edge + 1 == w.edge && r.kind.label() == w.kind)
    {
        let rad = 7.0 * u;
        let conform: Vec<Prism> = r.conform.iter().cloned().collect();
        let cy = (lo[1] + hi[1]) / 2.0;
        for (k, (title, prisms, rate)) in [("適合建築物", &conform, w.conform), ("計画建築物", &r.plan, w.plan)]
            .into_iter()
            .enumerate()
        {
            let c = [hi[0] + 2.0 * rad + 4.0 * u + k as f64 * (2.0 * rad + 3.0 * u), cy];
            sky_map(&mut d, prisms, [w.p[0], w.p[1], r.base_h], c, rad);
            d.text(
                rgb(0x10141c),
                [c[0], c[1] + rad + 1.8 * u],
                1.2 * u,
                &format!("{title} {}%", pct(rate)),
                Anchor::Center,
            );
        }
        let h = hi[1];
        d.text(
            rgb(0x10141c),
            [hi[0] + 2.0 * rad + 4.0 * u, h - 3.0 * u],
            1.2 * u,
            &format!(
                "天空図: {}斜線 境界線{} 測定点{}(最も差の小さい点 {:+}%)",
                w.kind,
                key(w).0,
                key(w).1,
                pct(w.diff())
            ),
            Anchor::Left,
        );
    }
    d.items
}

/// 天空図: 投影円を 20 環 × 48 方向に分け、遮られる(= 建物が見える)所を塗る
fn sky_map(d: &mut Drawing, prisms: &[Prism], p: [f64; 3], c: P2, rad: f64) {
    const K: usize = 20;
    const N: usize = 48;
    d.circle(None, rgb(0x10141c), c, rad, 0.08 * rad / 7.0);
    for k in 0..K {
        let (r0, r1) = ((k as f64 / K as f64).sqrt(), ((k + 1) as f64 / K as f64).sqrt());
        let rm = ((k as f64 + 0.5) / K as f64).sqrt();
        for j in 0..N {
            let (a0, a1) = (
                j as f64 / N as f64 * std::f64::consts::TAU,
                (j + 1) as f64 / N as f64 * std::f64::consts::TAU,
            );
            let am = (a0 + a1) / 2.0;
            let sky = !ads::blocked_at(prisms, p, [rm * am.cos(), rm * am.sin()]);
            let col = if sky {
                [0.72, 0.85, 0.98, 1.0]
            } else {
                [0.35, 0.37, 0.42, 1.0]
            };
            let q = |r: f64, a: f64| [c[0] + rad * r * a.cos(), c[1] + rad * r * a.sin()];
            d.fill(None, col, vec![vec![q(r0, a0), q(r1, a0), q(r1, a1), q(r0, a1)]]);
        }
    }
}

fn north(d: &mut Drawing, deg: f64, c: P2, r: f64, u: f64) {
    // 真北は図面の上から反時計回りに `deg` 度
    let a = (90.0 + deg).to_radians();
    let tip = [c[0] + r * a.cos(), c[1] + r * a.sin()];
    let (l, rt) = (a + 2.6, a - 2.6);
    let col = rgb(0x10141c);
    d.circle(None, col, c, r, 0.06 * u);
    d.fill(
        None,
        col,
        vec![vec![
            tip,
            [c[0] + r * 0.45 * l.cos(), c[1] + r * 0.45 * l.sin()],
            c,
            [c[0] + r * 0.45 * rt.cos(), c[1] + r * 0.45 * rt.sin()],
        ]],
    );
    d.text(
        col,
        [tip[0] + 0.3 * r * a.cos(), tip[1] + 0.3 * r * a.sin() + 0.4 * u],
        1.2 * u,
        "N",
        Anchor::Center,
    );
}

/// 分割線(作図範囲いっぱいの破線)と、領域の番号・用途地域
fn divider_layer(d: &mut Drawing, l: &Lot, view: Bounds, u: f64) {
    if l.dividers.is_empty() {
        return;
    }
    let col = rgb(0x8a3fc7);
    for (i, [a, b]) in l.dividers.iter().enumerate() {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let len = dx.hypot(dy).max(1e-9);
        let far = 2.0 * (view.1[0] - view.0[0]).hypot(view.1[1] - view.0[1]) + 100.0;
        let (p, q) = (
            [a[0] - dx / len * far, a[1] - dy / len * far],
            [a[0] + dx / len * far, a[1] + dy / len * far],
        );
        // 作図範囲の枠で切る(Liang–Barsky)
        let (mut t0, mut t1) = (0.0f64, 1.0f64);
        for (pk, qk) in [
            (-(q[0] - p[0]), p[0] - view.0[0]),
            (q[0] - p[0], view.1[0] - p[0]),
            (-(q[1] - p[1]), p[1] - view.0[1]),
            (q[1] - p[1], view.1[1] - p[1]),
        ] {
            if pk.abs() < 1e-12 {
                if qk < 0.0 {
                    t1 = -1.0;
                }
            } else if pk < 0.0 {
                t0 = t0.max(qk / pk);
            } else {
                t1 = t1.min(qk / pk);
            }
        }
        if t0 < t1 {
            let at = |t: f64| [p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t];
            d.dashed(None, col, at(t0), at(t1), 0.07 * u);
            d.text(
                col,
                at(t0 + (t1 - t0) * 0.04),
                0.9 * u,
                &format!("分割線{}", i + 1),
                Anchor::Left,
            );
        }
    }
    for (i, c) in ads::zone_regions(l).iter().enumerate() {
        // 敷地内に入る領域だけ、番号と用途地域を敷地の中に書く
        let cc = c.iter().fold([0.0; 2], |a, p| {
            [a[0] + p[0] / c.len() as f64, a[1] + p[1] / c.len() as f64]
        });
        let (z, g) = ads::attr_at(l, cc);
        let near = l.boundary.iter().any(|p| shadow::inside(c, *p)) || shadow::inside(&l.boundary, cc);
        if near {
            let at = l
                .boundary
                .iter()
                .filter(|p| shadow::inside(c, **p))
                .fold(([0.0; 2], 0.0), |a, p| ([a.0[0] + p[0], a.0[1] + p[1]], a.1 + 1.0));
            let at = if at.1 > 0.0 {
                [at.0[0] / at.1, at.0[1] / at.1]
            } else {
                cc
            };
            d.text(
                col,
                [at[0], at[1] - 2.2 * u],
                0.8 * u,
                &format!("領域{}: {z} 地盤{g:.1}", i + 1),
                Anchor::Center,
            );
        }
    }
}

fn lot_layer(d: &mut Drawing, l: &Lot, u: f64) {
    let (rs, xs) = ads::roads(l);
    for p in rs.iter().chain(xs.iter()) {
        d.fill(None, [0.98, 0.86, 0.6, 0.35], vec![p.clone()]);
    }
    if l.boundary.len() >= 3 {
        d.fill(None, [0.93, 0.97, 0.9, 0.5], vec![l.boundary.clone()]);
    }
    let n = l.boundary.len();
    for i in 0..n {
        let (a, b) = (l.boundary[i], l.boundary[(i + 1) % n]);
        let e = &l.edges[i];
        let col = match e.kind {
            EdgeKind::Road => rgb(0xd9731a),
            EdgeKind::Chamfer => rgb(0x2f9d55),
            EdgeKind::Neighbor => rgb(0x10141c),
        };
        d.line(None, col, a, b, 0.14 * u);
        let m = mid(a, b);
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let len = dx.hypot(dy).max(1e-9);
        // 辺の外側に番号と条件
        let sgn = shadow::area(&l.boundary).signum();
        let o = [dy / len * sgn, -dx / len * sgn];
        let label = match e.kind {
            EdgeKind::Road => format!("{} {}  道路 W={:.1}", i + 1, "", e.width),
            k => format!("{} {}", i + 1, k.label()),
        };
        let at = [m[0] + o[0] * 1.6 * u, m[1] + o[1] * 1.6 * u];
        d.text(col, at, 1.0 * u, &label, Anchor::Center);
        d.text(
            rgb(0x6a7280),
            [m[0] - o[0] * 1.0 * u, m[1] - o[1] * 1.0 * u],
            0.8 * u,
            &format!("{len:.2}"),
            Anchor::Center,
        );
    }
    for p in &l.boundary {
        d.circle(None, rgb(0x10141c), *p, 0.3 * u, 0.06 * u);
    }
}

fn doc_method(doc: &Document) -> &'static str {
    ads::lot(doc).map_or(ads::Method::default(), |l| l.1.method).label()
}

fn check(b: bool) -> &'static str {
    if b { "✔" } else { "✖" }
}

/// 与条件・境界線条件・ブロック・天空率の表(プロパティ。セルを直接書き換えられる)
pub fn tables(doc: &Document) -> Vec<Value> {
    let mut out = Vec::new();
    let l = ads::lot(doc).map(|x| x.1);
    let cond = l.clone().unwrap_or_default();
    let strs = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
    let rows = [
        ("用途地域", "zone", cond.zone.clone()),
        ("高度地区", "district", cond.district.clone()),
        ("取扱方式", "method", cond.method.label().to_string()),
        ("真北 °", "north", format!("{:.2}", cond.north)),
        ("地盤面高 m", "ground", format!("{:.2}", cond.ground)),
        ("都市", "city", cond.city.clone()),
        ("北緯 °", "lat", format!("{:.4}", cond.lat)),
        ("東経 °", "lon", format!("{:.4}", cond.lon)),
        ("敷地面積 m²(読み取り)", "area", format!("{:.2}", ads::lot_area(&cond))),
    ];
    let row_choices: Vec<Vec<String>> = rows
        .iter()
        .map(|r| match r.1 {
            "zone" => strs(&ads::ZONES),
            "district" => strs(&["なし", "第一種高度地区", "第二種高度地区", "第三種高度地区"]),
            "method" => ads::Method::ALL.iter().map(|m| m.label().to_string()).collect(),
            "city" => ads::CITIES.iter().map(|c| c.0.to_string()).collect(),
            _ => vec![],
        })
        .collect();
    out.push(json!({"type": "section", "title": "与条件", "children": [{
        "type": "table", "columns": ["項目", "値"],
        "rows": rows.iter().map(|r| vec![r.0.to_string(), r.2.clone()]).collect::<Vec<_>>(),
        "edit": {"command": "env.lot.set", "args": [null, "value"], "row_choices": row_choices,
            "row_args": rows.iter().map(|r| json!({"field": r.1})).collect::<Vec<_>>()}}]}));
    let sun = cond.sun;
    let rows = [
        ("赤緯 °(冬至 -23.43、春秋分 0)", "decl", format!("{:.2}", sun.decl_deg)),
        (
            "時刻法",
            "time_method",
            (if sun.standard_time {
                "日本標準時"
            } else {
                "真太陽時"
            })
            .to_string(),
        ),
        ("計算開始 時", "t0", format!("{:.2}", sun.t0)),
        ("計算終了 時", "t1", format!("{:.2}", sun.t1)),
    ];
    let row_choices: Vec<Vec<String>> = rows
        .iter()
        .map(|r| {
            if r.1 == "time_method" {
                strs(&["真太陽時", "日本標準時"])
            } else {
                vec![]
            }
        })
        .collect();
    out.push(json!({"type": "section", "title": "日照条件", "children": [{
        "type": "table", "columns": ["項目", "値"],
        "rows": rows.iter().map(|r| vec![r.0.to_string(), r.2.clone()]).collect::<Vec<_>>(),
        "edit": {"command": "env.lot.set", "args": [null, "value"], "row_choices": row_choices,
            "row_args": rows.iter().map(|r| json!({"field": r.1})).collect::<Vec<_>>()}}]}));
    if l.is_some() {
        let cells = ads::zone_regions(&cond);
        let rows: Vec<Vec<String>> = cells
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let at = [
                    c.iter().map(|p| p[0]).sum::<f64>() / c.len() as f64,
                    c.iter().map(|p| p[1]).sum::<f64>() / c.len() as f64,
                ];
                let (z, g) = ads::attr_at(&cond, at);
                vec![format!("{}", i + 1), z, format!("{g:.2}")]
            })
            .collect();
        let n = rows.len();
        out.push(json!({"type": "section",
            "title": format!("日影規制領域・用途地域・地盤面({} 本の分割線 → {} 領域)", cond.dividers.len(), n),
            "children": [{
            "type": "table", "columns": ["領域", "用途地域", "地盤面高 m"], "rows": rows,
            "edit": {"command": "env.lot.region", "args": [null, "zone", "ground"],
                "choices": [[], strs(&ads::ZONES), []],
                "row_args": (1..=n).map(|i| json!({"region": i})).collect::<Vec<_>>()}}]}));
        if !cond.dividers.is_empty() {
            let rows: Vec<Vec<String>> = cond
                .dividers
                .iter()
                .enumerate()
                .map(|(i, d)| {
                    vec![
                        format!("{}", i + 1),
                        format!("{:.2}, {:.2}", d[0][0], d[0][1]),
                        format!("{:.2}, {:.2}", d[1][0], d[1][1]),
                    ]
                })
                .collect();
            out.push(
                json!({"type": "section", "title": "分割線(消すには「分割線を消す」)", "children": [{
                "type": "table", "columns": ["No", "通る点 1", "通る点 2"], "rows": rows}]}),
            );
        }
    }
    if let Some(l) = &l {
        let rows: Vec<Vec<String>> = l
            .edges
            .iter()
            .enumerate()
            .map(|(i, e)| {
                vec![
                    format!("{}", i + 1),
                    e.kind.label().into(),
                    format!("{:.2}", e.width),
                    format!("{:.2}", e.height),
                ]
            })
            .collect();
        out.push(
            json!({"type": "section", "title": "境界線条件(種別: 道路・隣地・隅切)", "children": [{
            "type": "table", "columns": ["No", "種別", "幅員 m", "高さ m"], "rows": rows,
            "edit": {"command": "env.lot.edge", "args": [null, "kind", "width", "height"],
                "choices": [[], ["道路", "隣地", "隅切"], [], []],
                "row_args": (1..=l.edges.len()).map(|i| json!({"edge": i})).collect::<Vec<_>>()}}]}),
        );
        let tri = ads::triangle_table(&l.boundary);
        if !tri.is_empty() {
            let mut rows: Vec<Vec<String>> = tri
                .iter()
                .enumerate()
                .map(|(i, t)| {
                    vec![
                        format!("{}", i + 1),
                        format!("{:.2}", t.0),
                        format!("{:.2}", t.1),
                        format!("{:.2}", t.2),
                    ]
                })
                .collect();
            rows.push(vec![
                "計".into(),
                "".into(),
                "".into(),
                format!("{:.2}", tri.iter().map(|t| t.2).sum::<f64>()),
            ]);
            out.push(json!({"type": "section", "title": "三斜求積表(敷地)", "children": [{
                "type": "table", "columns": ["No", "底辺 m", "高さ m", "面積 m²"], "rows": rows}]}));
        }
    }
    let bs = ads::blocks(doc);
    let rows: Vec<Vec<String>> = bs.iter().enumerate().map(|(i, (_, b))| block_row(i, b)).collect();
    let n = rows.len();
    out.push(json!({"type": "section", "title": "建物ブロック(種類: 建物・中空)", "children": [{
        "type": "table",
        "columns": ["No", "種類", "階数", "軒高/絶対高 m", "下面 m", "斜線✔", "日影✔", "屋根勾配", "面積 m²"],
        "rows": rows,
        "edit": {"command": "env.block.set", "args": [null, "kind", "floors", "top", "base", "slant", "shade", "roof_slope", null],
            "choices": [[], ["建物", "中空"], [], [], [], ["✔", "✖"], ["✔", "✖"], [], []],
            "row_args": (1..=n).map(|i| json!({"block": i})).collect::<Vec<_>>()}}]}));
    let at = out.len();
    if let Some((rs, rows)) = ads::sky_all(doc) {
        let bad = rows.iter().filter(|r| !r.ok()).count();
        let sum = rs
            .iter()
            .map(|r| {
                vec![
                    r.kind.label().to_string(),
                    format!("{}", r.edge + 1),
                    format!("{:.2}", r.k),
                    format!("{:.1}", r.base_h),
                    format!("{:.2}", r.setback),
                    format!("{}", r.points.len()),
                ]
            })
            .collect::<Vec<_>>();
        out.push(json!({"type": "section", "title": format!("算定領域(道路・隣地・北側斜線 / {})", doc_method(doc)), "children": [{
            "type": "table", "columns": ["斜線", "境界線", "勾配", "立上り m", "後退距離 m", "測定点"], "rows": sum}]}));
        let rows: Vec<Vec<String>> = rows
            .iter()
            .map(|r| {
                vec![
                    r.kind.to_string(),
                    format!("{}", r.edge),
                    format!("{}", r.no),
                    pct(r.plan),
                    pct(r.conform),
                    format!("{:+.2}", r.diff() * 100.0),
                    pct(r.plan2),
                    pct(r.conform2),
                    format!("{:+.2}", r.diff2() * 100.0),
                    (if r.ok() { "適合" } else { "不適合" }).into(),
                ]
            })
            .collect();
        out.push(json!({"type": "section", "title": format!("天空率の結果: {}", if bad == 0 { "すべて適合".to_string() } else { format!("{bad} 点が不適合") }), "children": [{
            "type": "table", "columns": ["斜線", "境界線", "測定点", "計画 計1%", "適合 計1%", "差1", "計画 計2%", "適合 計2%", "差2", "判定"], "rows": rows}]}));
    }
    // 結果(天空率)は最新の成果なので、表の先頭に出す
    out[at..].reverse();
    out.rotate_left(at);
    out
}

fn block_row(i: usize, b: &Block) -> Vec<String> {
    vec![
        format!("{}", i + 1),
        (if b.hollow { "中空" } else { "建物" }).into(),
        format!("{}", b.floors),
        format!("{:.2}", b.eave()),
        format!("{:.2}", b.base),
        check(b.slant).into(),
        check(b.shade).into(),
        format!("{:.2}", b.roof_slope),
        format!("{:.1}", b.area()),
    ]
}

/// 左の工程メニュー(与条件 → 建物 → 斜線 → 日影 → 天空率)
pub fn process_menu(doc: &Document) -> Value {
    let lot = ads::lot(doc).map(|x| x.1);
    let n = ads::blocks(doc).len();
    let btn = |l: &str, c: &str| json!({"type": "button", "label": l, "command": c});
    let step = |t: &str, done: bool, ch: Vec<Value>| json!({"type": "section", "title": format!("{} {t}", if done { "✔" } else { "○" }), "children": ch});
    json!({"type": "section", "title": "工程メニュー(ADS)", "children": [
        step("1 与条件", lot.as_ref().is_some_and(|l| l.boundary.len() >= 3), vec![
            btn("敷地を入力(頂点をクリック)", "env.lot.point"),
            btn("DXF を下図に取り込む", "env.lot.dxf"),
            btn("隅切(みなし敷地)", "env.lot.chamfer"),
            btn("分割線を引く(2 点クリック)", "env.lot.divide"),
            btn("敷地・下図を消す", "env.lot.clear"),
        ]),
        step("2 建物", n > 0, vec![btn("ブロックを作図(矩形 2 点)", "env.block.rect")]),
        step("3 斜線(道路・隣地・北側)", lot.as_ref().is_some_and(|l| l.edges.iter().any(|e| e.kind != EdgeKind::Chamfer)), vec![
            json!({"type": "kv", "rows": [["種別", "境界線条件の表で 道路(幅員)・隣地 を選ぶ。用途地域で隣地・北側の斜線が決まる"]]}),
        ]),
        step("4 日影", false, vec![btn("等時間日影図", "env.isochrone"), btn("時刻日影図", "env.shadow")]),
        step("5 天空率", false, vec![btn("一括計算(判定)", "env.skyrate")]),
        step("6 申請図書", false, vec![btn("申請図書を PDF に出力", "env.ads.book")]),
    ]})
}
