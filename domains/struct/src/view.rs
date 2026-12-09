//! 構造の表示: 伏図の検定比の色分け、軸組図の応力図(M 図)、パネルの内容、インスペクタの値。

use daidalos_core::components::{Kind, Name};
use daidalos_core::{ChangeSet, Document, ElementId};
use daidalos_testkit::Section;
use daidalos_view::{Anchor, Drawing, Item};
use serde_json::{Value, json};

use crate::cmd::View;
use crate::fem::{self, V3};
use crate::model::*;
use crate::section;

/// 検定比の色(共通のカラーマップ。0 が緑、1 以上は赤)
pub fn ratio_color(r: f64) -> [f32; 4] {
    daidalos_view::ColorScale::ratio().color(r)
}

fn top_z(doc: &Document) -> f64 {
    doc.query::<&daidalos_testkit::Line>()
        .iter()
        .map(|l| l.start[2].max(l.end[2]))
        .fold(f64::NEG_INFINITY, f64::max)
}

/// 伏図(最上階)に重ねる: 梁を検定比で色分けし、比の数値を添える。柱は点で出す。検定結果がなければ空
pub fn plan_items(doc: &Document, scale: f64, cs: Option<&daidalos_view::ColorScale>) -> (Vec<Item>, Vec<Item>) {
    let cs = cs.cloned().unwrap_or_else(daidalos_view::ColorScale::ratio);
    let mm = scale / 1000.0;
    let mut over = Drawing::default();
    let top = top_z(doc);
    for (id, k, l, c) in doc
        .query::<(&ElementId, &Kind, &daidalos_testkit::Line, &Check)>()
        .iter()
    {
        let col = cs.color(c.ratio);
        match k {
            Kind::Beam if (l.start[2] - top).abs() < 1e-3 => {
                let (a, b) = ([l.start[0], l.start[1]], [l.end[0], l.end[1]]);
                over.line(Some(*id), col, a, b, 2.2 * mm);
                let n = [-(b[1] - a[1]), b[0] - a[0]];
                let len = n[0].hypot(n[1]).max(1e-9);
                over.text(
                    [0.1, 0.1, 0.1, 1.0],
                    [
                        (a[0] + b[0]) / 2.0 + n[0] / len * 2.2 * mm,
                        (a[1] + b[1]) / 2.0 + n[1] / len * 2.2 * mm,
                    ],
                    2.2 * mm,
                    &format!("{:.2}", c.ratio),
                    Anchor::Center,
                );
            }
            Kind::Column => over.circle(Some(*id), col, [l.start[0], l.start[1]], 2.4 * mm, 1.6 * mm),
            _ => {}
        }
    }
    // 凡例(検定比)。色分けした部材があるときだけ、図の左に出す
    if !over.items.is_empty() {
        let (mut x0, mut y0) = (f64::INFINITY, f64::INFINITY);
        for l in doc.query::<(&Check, &daidalos_testkit::Line)>().iter().map(|(_, l)| l) {
            x0 = x0.min(l.start[0]).min(l.end[0]);
            y0 = y0.min(l.start[1]).min(l.end[1]);
        }
        cs.legend(&mut over, [x0 - 14.0 * mm, y0], [4.0 * mm, 30.0 * mm], 2.6 * mm);
    }
    (Vec::new(), over.items)
}

struct Plane {
    /// true なら y = 一定の面(横軸 = x)
    y_const: bool,
    c: f64,
}

fn plane(doc: &Document, grid: &str) -> Option<Plane> {
    doc.query::<(&Kind, &Name, &daidalos_core::components::GridLine)>()
        .iter()
        .find(|(k, n, _)| **k == Kind::Grid && n.0 == grid)
        .map(|(_, _, g)| {
            let y_const = (g.start[0] - g.end[0]).abs() > 1e-9;
            Plane {
                y_const,
                c: if y_const { g.start[1] } else { g.start[0] },
            }
        })
}

fn hs(p: &Plane, v: V3) -> f64 {
    if p.y_const { v[0] } else { v[1] }
}

/// 通り芯のない骨組(橋など)の側面図: 節点の水平の広がりが一番大きい向きへ投影し、部材を検定比で色分けする
fn projected(doc: &Document, fr: &Frame, mm: f64) -> Drawing {
    let mut d = Drawing::default();
    let pts: Vec<V3> = fr.mem.iter().flat_map(|m| m.p).collect();
    let n = pts.len().max(1) as f64;
    let c = [
        pts.iter().map(|p| p[0]).sum::<f64>() / n,
        pts.iter().map(|p| p[1]).sum::<f64>() / n,
    ];
    let (mut sxx, mut sxy, mut syy) = (0.0, 0.0, 0.0);
    for p in &pts {
        let (x, y) = (p[0] - c[0], p[1] - c[1]);
        (sxx, sxy, syy) = (sxx + x * x, sxy + x * y, syy + y * y);
    }
    let a = 0.5 * (2.0 * sxy).atan2(sxx - syy);
    let h = |p: V3| (p[0] - c[0]) * a.cos() + (p[1] - c[1]) * a.sin();
    let ink = [0.12, 0.14, 0.18, 1.0];
    let (mut xmin, mut zmax) = (f64::INFINITY, f64::NEG_INFINITY);
    for p in &pts {
        xmin = xmin.min(h(*p));
        zmax = zmax.max(p[2]);
    }
    for m in &fr.mem {
        let ratio = doc.get::<Check>(m.id).map(|k| k.ratio);
        let col = ratio.map_or([0.5, 0.5, 0.55, 1.0], ratio_color);
        let w = if m.kind == Kind::Column { 0.9 } else { 0.6 };
        d.line(
            Some(m.id),
            col,
            [h(m.p[0]), m.p[0][2]],
            [h(m.p[1]), m.p[1][2]],
            w * mm * 2.0,
        );
        if let (Some(r), true) = (ratio, m.kind != Kind::Beam || m.name.contains("G1")) {
            let (x, z) = ((h(m.p[0]) + h(m.p[1])) / 2.0, (m.p[0][2] + m.p[1][2]) / 2.0);
            d.text(ink, [x + 1.2, z + 1.4], 2.4 * mm, &format!("{r:.2}"), Anchor::Center);
        }
    }
    d.text(
        ink,
        [xmin, zmax + 6.0],
        3.2 * mm,
        "側面図(通り芯がないので水平の主方向へ投影、部材は検定比の色)",
        Anchor::Left,
    );
    d
}

/// 軸組図: 通り芯 `view.grid` の面にある部材と、`view.case` の M 図(引張側に描く)。スケールは最大の M が柱・梁の短い方の 3 割に収まるよう自動で決める
pub fn elevation(doc: &Document, view: &View, scale: f64) -> Drawing {
    let mm = scale / 1000.0;
    let mut d = Drawing::default();
    let Ok(fr) = build(doc, false) else {
        return d;
    };
    let Some(pl) = plane(doc, &view.grid) else {
        return projected(doc, &fr, mm);
    };
    let inplane: Vec<usize> = (0..fr.mem.len())
        .filter(|i| {
            let m = &fr.mem[*i];
            m.p.iter()
                .all(|p| ((if pl.y_const { p[1] } else { p[0] }) - pl.c).abs() < 1e-3)
        })
        .collect();
    let ink = [0.12, 0.14, 0.18, 1.0];
    let to2 = |p: V3| [hs(&pl, p), p[2]];
    // 図の範囲の通り芯記号
    let xs: Vec<f64> = inplane
        .iter()
        .flat_map(|i| fr.mem[*i].p.iter().map(|p| hs(&pl, *p)))
        .collect();
    let (xmin, xmax) = xs
        .iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |a, v| (a.0.min(*v), a.1.max(*v)));
    let zmin = fr
        .mem
        .iter()
        .flat_map(|m| m.p.iter().map(|p| p[2]))
        .fold(f64::INFINITY, f64::min);
    let zmax = top_z(doc);
    d.line(
        None,
        [0.4, 0.4, 0.4, 1.0],
        [xmin - 3.0, zmin],
        [xmax + 3.0, zmin],
        0.3 * mm,
    );
    d.text(ink, [xmin - 6.0, zmin + 0.6], 2.6 * mm, "GL", Anchor::Left);
    d.text(ink, [xmin - 6.0, zmax + 0.2], 2.6 * mm, "RFL", Anchor::Left);
    for (n, g) in doc
        .query::<(&Name, &Kind, &daidalos_core::components::GridLine)>()
        .iter()
        .filter(|(_, k, _)| **k == Kind::Grid)
        .map(|(n, _, g)| (n, g))
    {
        let vertical = (g.start[0] - g.end[0]).abs() < 1e-9;
        if vertical == pl.y_const {
            let x = if pl.y_const { g.start[0] } else { g.start[1] };
            if x >= xmin - 1e-6 && x <= xmax + 1e-6 {
                d.line(None, [0.8, 0.4, 0.4, 1.0], [x, zmin - 1.5], [x, zmax + 3.0], 0.15 * mm);
                d.circle(None, [0.55, 0.2, 0.2, 1.0], [x, zmax + 4.2], 1.3, 0.2 * mm);
                d.text([0.55, 0.2, 0.2, 1.0], [x, zmax + 4.2], 2.2 * mm, &n.0, Anchor::Center);
            }
        }
    }
    let results: Vec<_> = inplane
        .iter()
        .filter_map(|i| doc.get::<MemberResult>(fr.mem[*i].id).map(|r| (*i, r)))
        .collect();
    let case = view.case.min(case_names(doc).len().saturating_sub(1));
    let mut diag = Vec::new();
    for (i, r) in &results {
        let (m, cr) = (&fr.mem[*i], &r.cases[case]);
        let out = crate::check::to_out(cr);
        let l = m.len();
        let st = fem::stations(&fr.model.members[*i], l, &out, local_q(&fr, *i), 20);
        let ax = fem::axes(m.p[0], m.p[1]);
        // 面内の曲げの軸: ẑ が面内なら強軸、そうでなければ ŷ(弱軸)
        let in_plane = |v: V3| (if pl.y_const { v[1] } else { v[0] }).abs() < 1e-6;
        let (axis, strong) = if in_plane(ax[2]) { (ax[2], true) } else { (ax[1], false) };
        let ms: Vec<f64> = st.iter().map(|s| if strong { s.ms } else { s.mw }).collect();
        diag.push((*i, st, ms, axis));
    }
    let mmax = diag.iter().flat_map(|x| x.2.iter()).fold(0.0f64, |a, v| a.max(v.abs()));
    let short = inplane.iter().map(|i| fr.mem[*i].len()).fold(f64::INFINITY, f64::min);
    let k = if mmax > 0.0 { (0.3 * short).min(3.0) / mmax } else { 0.0 };
    // 部材の色分け: 検定比 / 変位(mm) / 曲げ(kN·m)。範囲と色は View.scale(ビューのカラーマップ設定)、なければ既定
    let val = |i: usize| -> Option<f64> {
        let d = diag.iter().find(|x| x.0 == i)?;
        match view.show.as_str() {
            "変位" => Some(d.1.iter().map(|s| s.dy.hypot(s.dz)).fold(0.0, f64::max) * 1e3),
            "M図" => Some(d.2.iter().fold(0.0f64, |a, v| a.max(v.abs())) / 1e3),
            _ => doc.get::<Check>(fr.mem[i].id).map(|c| c.ratio),
        }
    };
    let (mut cs, unit, title) = match view.show.as_str() {
        "変位" => (daidalos_view::ColorScale::default(), "mm", "変位"),
        "M図" => (daidalos_view::ColorScale::default(), "kN·m", "曲げ M"),
        _ => (daidalos_view::ColorScale::ratio(), "", "検定比"),
    };
    if let Some(u) = &view.scale {
        cs = u.clone();
    } else if view.show != "検定比" {
        cs.fit(inplane.iter().filter_map(|i| val(*i)));
    }
    if cs.title.is_empty() || view.scale.is_none() {
        cs.title = title.into();
        cs.unit = unit.into();
    }
    for i in &inplane {
        let m = &fr.mem[*i];
        let c = val(*i).map_or(ink, |v| {
            let mut col = cs.color(v);
            col[3] = 1.0;
            col
        });
        d.line(
            Some(m.id),
            c,
            to2(m.p[0]),
            to2(m.p[1]),
            if m.kind == Kind::Column { 1.6 } else { 1.2 } * mm,
        );
    }
    if inplane.iter().any(|i| val(*i).is_some()) {
        cs.legend(&mut d, [xmin - 9.0, zmin + 1.0], [1.0, 8.0], 2.2 * mm);
    }
    let red = [0.85, 0.2, 0.2, 1.0];
    for (i, st, ms, axis) in &diag {
        let m = &fr.mem[*i];
        let ax = fem::axes(m.p[0], m.p[1]);
        let pt = |x: f64, v: f64| -> [f64; 2] {
            let t = x / m.len();
            let p: V3 = [0, 1, 2].map(|c| m.p[0][c] + (m.p[1][c] - m.p[0][c]) * t);
            // 引張側(−軸の向き)へ
            let q: V3 = [0, 1, 2].map(|c| p[c] - axis[c] * v * k);
            to2(q)
        };
        let _ = ax;
        let mut poly: Vec<[f64; 2]> = st.iter().zip(ms).map(|(s, v)| pt(s.x, *v)).collect();
        let base: Vec<[f64; 2]> = st.iter().map(|s| pt(s.x, 0.0)).collect();
        let mut ring = base.clone();
        poly.reverse();
        ring.extend(poly.iter().copied());
        d.fill(None, [0.9, 0.3, 0.3, 0.28], vec![ring.clone()]);
        d.outline(None, red, &[ring], 0.25 * mm);
        // 両端と最大点の値(kN·m)
        let imax = (0..ms.len())
            .max_by(|a, b| ms[*a].abs().total_cmp(&ms[*b].abs()))
            .unwrap_or(0);
        for j in [0, imax, ms.len() - 1] {
            if ms[j].abs() > 0.05 * mmax {
                d.text(
                    red,
                    pt(st[j].x, ms[j] * 1.15),
                    2.0 * mm,
                    &format!("{:.0}", ms[j].abs() / 1e3),
                    Anchor::Center,
                );
            }
        }
    }
    d.text(
        ink,
        [(xmin + xmax) / 2.0, zmin - 3.2],
        3.0 * mm,
        &format!(
            "{} 通り軸組図 応力図 M [kN·m] {}",
            view.grid,
            case_names(doc).get(case).cloned().unwrap_or_default()
        ),
        Anchor::Center,
    );
    d
}

/// 結果の要約(荷重ケースごと)
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Summary {
    pub beam_m: f64,
    pub col_m: f64,
    /// 梁の最大たわみ(m)とスパン(m)
    pub defl: f64,
    pub defl_span: f64,
    pub drift: f64,
    pub ratio: f64,
    pub ratio_name: String,
    pub ng: usize,
    pub n: usize,
}

pub fn summary(doc: &Document, case: usize) -> Option<Summary> {
    let fr = build(doc, false).ok()?;
    let mut s = Summary::default();
    for (i, m) in fr.mem.iter().enumerate() {
        let (Some(r), c) = (doc.get::<MemberResult>(m.id), doc.get::<Check>(m.id)) else {
            continue;
        };
        s.n += 1;
        let out = crate::check::to_out(&r.cases[case.min(r.cases.len() - 1)]);
        let st = fem::stations(&fr.model.members[i], m.len(), &out, local_q(&fr, i), 20);
        let mm = st.iter().fold(0.0f64, |a, x| a.max(x.ms.abs()));
        match m.kind {
            Kind::Beam => {
                s.beam_m = s.beam_m.max(mm);
                let dz = st.iter().fold(0.0f64, |a, x| a.max(x.dz.abs()));
                if dz > s.defl {
                    (s.defl, s.defl_span) = (dz, m.len());
                }
            }
            Kind::Column => {
                s.col_m = s.col_m.max(
                    st[0]
                        .ms
                        .abs()
                        .max(st[20].ms.abs())
                        .max(st[0].mw.abs())
                        .max(st[20].mw.abs()),
                );
                s.drift = s.drift.max((out.u[7] - out.u[1]).hypot(out.u[8] - out.u[2]) / m.len());
            }
            _ => {}
        }
        if let Some(c) = c {
            if c.ratio > s.ratio {
                (s.ratio, s.ratio_name) = (c.ratio, m.name.clone());
            }
            s.ng += usize::from(c.ratio > 1.0);
        }
    }
    (s.n > 0).then_some(s)
}

/// 宣言的 UI: 構造解析パネル(荷重ケースの切替・結果の要約・ボタン)
pub fn panel(doc: &Document, view: &View) -> Value {
    let mut ch: Vec<Value> = vec![json!({"type": "kv", "rows": [["荷重ケース", "(下で切替)"]]})];
    for (i, n) in case_names(doc).iter().enumerate() {
        ch.push(json!({"type": "button",
            "label": format!("{} {n}", if i == view.case { "●" } else { "○" }),
            "command": format!("struct.view {}", json!({"case": i}))}));
    }
    ch.push(json!({"type": "section", "title": format!("結果({} 通り)", view.grid), "children": match summary(doc, view.case) {
        Some(s) => vec![json!({"type": "kv", "rows": [
            ["梁 最大 M", format!("{:.0} kN·m", s.beam_m / 1e3)],
            ["柱 最大 M", format!("{:.0} kN·m", s.col_m / 1e3)],
            ["最大たわみ", format!("{:.1} mm (1/{:.0})", s.defl * 1e3, if s.defl > 0.0 { s.defl_span / s.defl } else { 0.0 })],
            ["層間変形角", format!("1/{:.0} {}", if s.drift > 0.0 { 1.0 / s.drift } else { 0.0 }, if s.drift <= 1.0 / 200.0 { "(≤ 1/200 OK)" } else { "(NG)" })],
            ["最大検定比", format!("{:.2} {} {}", s.ratio, s.ratio_name, if s.ratio <= 1.0 { "OK" } else { "NG" })],
            ["NG の部材", format!("{} / {} 本", s.ng, s.n)],
        ]})],
        None => vec![json!({"type": "kv", "rows": [["状態", "未解析(骨組解析を実行)"]]})],
    }}));
    for (l, c) in [
        ("骨組解析を実行", "struct.frame"),
        ("断面検定", "struct.check"),
        ("荷重を推定", "struct.loads"),
        ("梁断面最適化へ", "acme.beam-opt.run"),
    ] {
        ch.push(json!({"type": "button", "label": l, "command": c}));
    }
    json!({"type": "section", "title": "構造解析", "children": ch})
}

/// 最適化の提案 1 本分
#[derive(Clone, Debug, PartialEq)]
pub struct OptRow {
    pub id: ElementId,
    pub name: String,
    pub before: String,
    pub after: String,
    pub ratio_before: f64,
    pub ratio_after: f64,
    pub saved_kg: f64,
}

/// 適用前の ChangeSet(`Section` と `Opt`)を表の行にする
pub fn opt_rows(doc: &Document, cs: &ChangeSet) -> Vec<OptRow> {
    cs.entries
        .iter()
        .filter(|p| p.component == "Opt")
        .filter_map(|p| {
            let o: Opt = serde_json::from_value(p.value.clone()?).ok()?;
            Some(OptRow {
                id: p.id,
                name: name_of(doc, p.id),
                before: doc
                    .get_inherited::<Section>(p.id)
                    .map(|s| s.0.clone())
                    .unwrap_or_default(),
                after: o.section,
                ratio_before: doc.get::<Check>(p.id).map_or(0.0, |c| c.ratio),
                ratio_after: o.ratio,
                saved_kg: o.saved_kg,
            })
        })
        .collect()
}

/// 宣言的 UI: 最適化の結果(梁ごとの変更前後・合計の削減量)
pub fn opt_panel(rows: &[OptRow], extra: &[(String, String)]) -> Value {
    let changed: Vec<_> = rows.iter().filter(|r| r.before != r.after).collect();
    let total: f64 = rows.iter().map(|r| r.saved_kg).sum();
    let mut kv: Vec<[String; 2]> = vec![
        ["変更する梁".into(), format!("{} / {} 本", changed.len(), rows.len())],
        ["削減重量".into(), format!("{:.2} t", total / 1e3)],
    ];
    kv.extend(extra.iter().map(|(a, b)| [a.clone(), b.clone()]));
    json!({"type": "section", "title": "梁断面最適化の結果", "children": [
        {"type": "kv", "rows": kv},
        {"type": "table", "columns": ["梁", "変更前", "変更後", "検定比", "削減 kg"],
         "rows": changed.iter().map(|r| vec![r.name.clone(), r.before.clone(), r.after.clone(),
             format!("{:.2} → {:.2}", r.ratio_before, r.ratio_after), format!("{:.0}", r.saved_kg)]).collect::<Vec<_>>()},
        {"type": "button", "label": "最適化結果を適用", "command": "acme.beam-opt.apply"},
    ]})
}

/// インスペクタ用: 構造の値 (断面・端部・検定)
pub fn describe(doc: &Document, id: ElementId) -> Option<Vec<(&'static str, String)>> {
    let k = doc.get::<Kind>(id)?;
    if !matches!(k, Kind::Column | Kind::Beam | Kind::Brace) {
        return None;
    }
    let sec = doc.get_inherited::<Section>(id)?;
    let p = section::lookup(&sec.0);
    let mut v = vec![("断面", sec.0.clone())];
    if let Some(p) = p {
        v.push(("単位重量", format!("{:.1} kg/m", p.w)));
        v.push(("Zx / A", format!("{:.0} cm³ / {:.1} cm²", p.zx * 1e6, p.a * 1e4)));
    }
    let e = doc.get::<EndCond>(id).copied().unwrap_or_default();
    let end = |b| if b { "ピン" } else { "剛" };
    v.push(("端部 i / j", format!("{} / {}", end(e.i), end(e.j))));
    if let Some(c) = doc.get::<Check>(id) {
        v.push(("検定比", format!("{:.2}({}・{})", c.ratio, c.kind, c.case)));
        v.push(("曲げ / せん断", format!("{:.2} / {:.2}", c.bend, c.shear)));
        if c.defl > 0.0 {
            v.push(("たわみ", format!("{:.2}(1/300 比)", c.defl)));
        }
        if c.drift > 0.0 {
            v.push(("層間変形角", format!("1/{:.0}", 1.0 / c.drift)));
        }
    }
    Some(v)
}

/// インスペクタ用: 最適化結果(`opt.section`・`opt.ratio`・`opt.saved_kg`)
pub fn describe_opt(doc: &Document, id: ElementId) -> Option<Vec<(&'static str, String)>> {
    let o = doc.get::<Opt>(id)?;
    Some(vec![
        ("opt.section", o.section.clone()),
        ("opt.ratio", format!("{:.2}", o.ratio)),
        ("opt.saved_kg", format!("{:.0}", o.saved_kg)),
    ])
}

/// 変形図の 1 部材分: 変形後の折れ線(10 分割)と、各点の変位の大きさ(m)。`scale` は倍率(1 = 実寸)
fn deformed_member(fr: &Frame, mi: usize, cr: &CaseRes, scale: f64) -> Vec<([f64; 3], f64)> {
    let m = &fr.mem[mi];
    let out = crate::check::to_out(cr);
    let r = fem::axes(m.p[0], m.p[1]);
    let st = fem::stations(&fr.model.members[mi], m.len(), &out, local_q(fr, mi), 10);
    let u = &out.u;
    st.iter()
        .enumerate()
        .map(|(i, s)| {
            let xi = i as f64 / 10.0;
            let ch = |a: usize| u[a] + (u[a + 6] - u[a]) * xi;
            let d = [ch(0), ch(1) + s.dy, ch(2) + s.dz];
            let g: V3 = [0, 1, 2].map(|c| r[0][c] * d[0] + r[1][c] * d[1] + r[2][c] * d[2]);
            let p: V3 = [0, 1, 2].map(|c| m.p[0][c] + (m.p[1][c] - m.p[0][c]) * xi + g[c] * scale);
            (p, g.iter().map(|v| v * v).sum::<f64>().sqrt())
        })
        .collect()
}

/// 変形図で最大の変位(m)。解析していなければ 0
pub fn max_displacement(doc: &Document, case: usize) -> f64 {
    let Ok(fr) = build(doc, false) else { return 0.0 };
    (0..fr.mem.len())
        .filter_map(|mi| {
            let r = doc.get::<MemberResult>(fr.mem[mi].id)?;
            let cr = r.cases.get(case.min(r.cases.len().saturating_sub(1)))?;
            Some(
                deformed_member(&fr, mi, cr, 0.0)
                    .iter()
                    .map(|p| p.1)
                    .fold(0.0, f64::max),
            )
        })
        .fold(0.0, f64::max)
}

/// 倍率を自動で決める(最大変位が建物の大きさの 5% になる倍率)
pub fn auto_deform_scale(doc: &Document, case: usize) -> f64 {
    let d = max_displacement(doc, case);
    let Ok(fr) = build(doc, false) else { return 1.0 };
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for m in &fr.mem {
        for p in m.p {
            for c in 0..3 {
                (lo[c], hi[c]) = (lo[c].min(p[c]), hi[c].max(p[c]));
            }
        }
    }
    let size = (0..3).map(|c| (hi[c] - lo[c]).max(0.0).powi(2)).sum::<f64>().sqrt();
    if d > 1e-9 && size.is_finite() {
        (0.05 * size / d).round().max(1.0)
    } else {
        1.0
    }
}

/// 3D に重ねる変形図。部材を変位の大きさ(mm)でカラーマップに塗る。`cs` の範囲は呼び出し側が決める(`None` なら最大変位に合わせる)
pub fn deformed(
    doc: &Document,
    case: usize,
    scale: f64,
    cs: Option<&daidalos_view::ColorScale>,
) -> (Vec<daidalos_view::Line3>, daidalos_view::ColorScale) {
    let mut cs = cs.cloned().unwrap_or_default();
    let fit = cs.max <= cs.min || cs.title.is_empty();
    let Ok(fr) = build(doc, false) else {
        return (Vec::new(), cs);
    };
    let mut polys = Vec::new();
    for mi in 0..fr.mem.len() {
        let Some(r) = doc.get::<MemberResult>(fr.mem[mi].id) else {
            continue;
        };
        let Some(cr) = r.cases.get(case.min(r.cases.len().saturating_sub(1))) else {
            continue;
        };
        polys.push(deformed_member(&fr, mi, cr, scale));
    }
    cs.title = "変位".into();
    cs.unit = "mm".into();
    let mm = |d: f64| d * 1e3;
    let all: Vec<f64> = polys.iter().flatten().map(|p| mm(p.1)).collect();
    if fit {
        cs.fit(all.iter().copied());
    }
    let mut lines = Vec::new();
    for poly in &polys {
        for w in poly.windows(2) {
            let mut c = cs.color(mm((w[0].1 + w[1].1) / 2.0));
            c[3] = 1.0;
            lines.push((w[0].0, w[1].0, c));
        }
    }
    (lines, cs)
}
