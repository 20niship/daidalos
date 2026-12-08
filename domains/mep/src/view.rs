//! 設備の表示: 平面図への重ね描き(幅つきダクト・中心線・サイズと風量の注記・吹出口の記号・干渉の印・凡例)、系統図、宣言的 UI のパネル。

use daidalos_core::components::Kind;
use daidalos_core::{Document, ElementId};
use daidalos_testkit::{Diameter, Line, System};
use daidalos_view::{Anchor, Drawing, Item, ViewState};
use serde_json::{Value, json};

use crate::net::*;
use crate::{Fitting, HvacLoad, MepClash, Terminal};

/// 図の線・文字の色。ダークテーマでは描画側が紙の色に合わせて入れ替える
fn ink() -> [f32; 4] {
    daidalos_view::rgb(daidalos_view::plan::INK)
}

fn alpha(c: [f32; 4], a: f32) -> [f32; 4] {
    [c[0], c[1], c[2], a]
}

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

fn thousands(v: f64) -> String {
    let s = format!("{:.0}", v.abs());
    let mut o = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            o.push(',');
        }
        o.push(c);
    }
    if v < 0.0 { format!("-{o}") } else { o }
}

/// 平面図に重ねる項目(フィルタなし)
pub fn plan_items(doc: &Document, scale: f64) -> Vec<Item> {
    plan_items_for(doc, scale, &ViewState::default(), None)
}

/// 設備図: 3D と同じ表示フィルタ(フロア・系統・カテゴリ・非表示)で、ダクト・配管・継手・端末を系統色で重ねる。
/// `level` を渡すと、別のフロアに属する要素(`Level` あり)は描かない。そのフロア自体が非表示なら空
pub fn plan_items_for(doc: &Document, scale: f64, view: &ViewState, level: Option<ElementId>) -> Vec<Item> {
    plan_items_in(doc, scale, view, level, None)
}

/// 大規模モデル向けの範囲指定。全要素を舐めず `ids`(図のフロアの候補)だけを触り、`clip`(平面の表示範囲 m)の外の要素は作らない。
/// ネットワーク解析(風量の注記)は全要素に掛かるので、この指定のときは省く(寸法だけ注記)。窓の中の図形は窓なしと同じ
pub struct PlanScope<'a> {
    pub ids: &'a [ElementId],
    pub clip: Option<[[f64; 2]; 2]>,
    /// 画面の 1 m あたりの px(0 なら LOD なし)。画面上 0.5 px 未満の図形は作らない
    pub ppm: f64,
}

/// 図形が窓に掛かるとみなす余白(注記・記号の広がり、m)
const CLIP_MARGIN: f64 = 5.0;

/// `PlanScope::ids` の候補(図のフロアの要素。窓があれば掛かるものだけ)
pub fn plan_ids(
    ix: &daidalos_view::plan::PlanIndex,
    level: Option<ElementId>,
    clip: Option<[[f64; 2]; 2]>,
) -> Vec<ElementId> {
    match clip {
        None => ix.level_ids(level),
        Some([a, b]) => ix.level_ids_clip(
            level,
            [
                [a[0] - CLIP_MARGIN, a[1] - CLIP_MARGIN],
                [b[0] + CLIP_MARGIN, b[1] + CLIP_MARGIN],
            ],
        ),
    }
}

pub fn plan_items_in(
    doc: &Document,
    scale: f64,
    view: &ViewState,
    level: Option<ElementId>,
    scope: Option<&PlanScope>,
) -> Vec<Item> {
    if level.is_some_and(|l| view.hidden_levels.contains(&l)) {
        return Vec::new();
    }
    // 要素が今の図に出るか(3D と同じ判定 + 図のフロア)
    let show = |id: ElementId| {
        view.element_visible(doc, id)
            && level.is_none_or(|l| doc.get::<daidalos_core::components::Level>(id).is_none_or(|x| x.0 == l))
    };
    let mm = scale / 1000.0;
    let mut d = Drawing::default();
    // 窓に掛かるか(窓なしなら常に真)。`lo`/`hi` は図形の外接箱
    let near = |lo: [f64; 2], hi: [f64; 2]| {
        scope.and_then(|s| s.clip).is_none_or(|[c0, c1]| {
            hi[0] + CLIP_MARGIN >= c0[0]
                && lo[0] - CLIP_MARGIN <= c1[0]
                && hi[1] + CLIP_MARGIN >= c0[1]
                && lo[1] - CLIP_MARGIN <= c1[1]
        })
    };
    // 窓に掛かり、かつ画面上 0.5 px 以上か
    let near2 = |a: [f64; 3], b: [f64; 3]| {
        let ppm = scope.map_or(0.0, |s| s.ppm);
        ((a[0] - b[0]).abs().max((a[1] - b[1]).abs()) * ppm >= 0.5 || ppm == 0.0)
            && near([a[0].min(b[0]), a[1].min(b[1])], [a[0].max(b[0]), a[1].max(b[1])])
    };
    let mut syss: Vec<String> = match scope {
        None => systems(doc),
        Some(sc) => {
            let mut set: std::collections::BTreeSet<String> = Default::default();
            for id in sc.ids {
                let is_src =
                    doc.get::<Kind>(*id).is_some_and(|k| *k == Kind::Duct) || doc.get::<Terminal>(*id).is_some();
                if is_src && let Some(s) = doc.get::<System>(*id) {
                    set.insert(s.0.clone());
                }
            }
            set.into_iter().collect()
        }
    };
    syss.retain(|s| !view.hidden_systems.contains(s));
    // (区間, 系統の色, 風量 m³/h。分からなければ 0)
    let mut duct_rows: Vec<(Seg, [f32; 4], f64)> = Vec::new();
    match scope {
        None => {
            for sys in &syss {
                let col = system_kind(sys).1;
                let a = analyze(doc, sys);
                let flows: std::collections::HashMap<usize, f64> =
                    a.net.edges.iter().map(|e| (e.seg, e.flow)).collect();
                for (si, s) in a.net.segs.iter().enumerate() {
                    duct_rows.push((s.clone(), col, flows.get(&si).copied().unwrap_or(0.0)));
                }
            }
        }
        Some(sc) => {
            for id in sc.ids {
                let (Some(Kind::Duct), Some(l), Some(sy)) =
                    (doc.get::<Kind>(*id), doc.get::<Line>(*id), doc.get::<System>(*id))
                else {
                    continue;
                };
                if view.hidden_systems.contains(&sy.0) || !near2(l.start, l.end) {
                    continue;
                }
                duct_rows.push((seg_of(doc, *id, l), system_kind(&sy.0).1, 0.0));
            }
        }
    }
    {
        for (s, col, flow) in &duct_rows {
            let (col, flow) = (*col, *flow);
            if !show(s.id) {
                continue;
            }
            let (dx, dy) = (s.b[0] - s.a[0], s.b[1] - s.a[1]);
            let l = dx.hypot(dy);
            if l < 0.05 {
                // 鉛直の立ち上がりは四角で示す
                let r = s.w / 2.0;
                d.fill(
                    Some(s.id),
                    alpha(col, 0.5),
                    vec![vec![
                        [s.a[0] - r, s.a[1] - r],
                        [s.a[0] + r, s.a[1] - r],
                        [s.a[0] + r, s.a[1] + r],
                        [s.a[0] - r, s.a[1] + r],
                    ]],
                );
                continue;
            }
            let n = [-dy / l, dx / l];
            let hw = s.w / 2.0;
            let ring_pts = vec![
                [s.a[0] + n[0] * hw, s.a[1] + n[1] * hw],
                [s.b[0] + n[0] * hw, s.b[1] + n[1] * hw],
                [s.b[0] - n[0] * hw, s.b[1] - n[1] * hw],
                [s.a[0] - n[0] * hw, s.a[1] - n[1] * hw],
            ];
            d.fill(Some(s.id), alpha(col, 0.38), vec![ring_pts.clone()]);
            d.outline(Some(s.id), alpha(col, 0.95), &[ring_pts], 0.2 * mm);
            d.dashed(
                Some(s.id),
                alpha(col, 1.0),
                [s.a[0], s.a[1]],
                [s.b[0], s.b[1]],
                0.12 * mm,
            );
            if l >= 2.0 {
                let mid = [(s.a[0] + s.b[0]) / 2.0, (s.a[1] + s.b[1]) / 2.0];
                let label = if flow > 0.0 {
                    format!("{} {} m³/h", s.size_text(), thousands(flow))
                } else {
                    s.size_text()
                };
                // 横向きは上、縦向きは右に注記
                let off = hw + 2.2 * mm;
                let at = if dx.abs() >= dy.abs() {
                    [mid[0], mid[1] + off]
                } else {
                    [mid[0] + off + 5.0 * mm, mid[1]]
                };
                d.text(alpha(col, 1.0), at, 3.0 * mm, &label, Anchor::Center);
            }
        }
    }
    // 配管(太い線 + 名前)
    let pipes: Vec<(&ElementId, &Kind, &Line, &System)> = match scope {
        None => doc.query::<(&ElementId, &Kind, &Line, &System)>().iter().collect(),
        Some(sc) => sc
            .ids
            .iter()
            .filter_map(|i| Some((i, doc.get::<Kind>(*i)?, doc.get::<Line>(*i)?, doc.get::<System>(*i)?)))
            .collect(),
    };
    for (i, k, l, s) in pipes {
        if *k != Kind::Pipe || !show(*i) || !near2(l.start, l.end) {
            continue;
        }
        let col = system_kind(&s.0).1;
        // 線の太さは口径で変える(紙の 0.25 mm + 実寸の 4 割)
        let w = 0.25 * mm + doc.get::<Diameter>(*i).map_or(0.05, |d| d.0) * 0.4;
        d.line(
            Some(*i),
            alpha(col, 0.95),
            [l.start[0], l.start[1]],
            [l.end[0], l.end[1]],
            w,
        );
        let nm = name_of(doc, *i);
        d.text(
            alpha(col, 1.0),
            [
                l.start[0] + 1.5 + nm.chars().count() as f64 * 1.2 * mm,
                l.start[1] + 1.4 * mm,
            ],
            2.2 * mm,
            &nm,
            Anchor::Center,
        );
    }
    // 吹出口・吸込口・機器
    let terms: Vec<(&ElementId, &Terminal, &System)> = match scope {
        None => doc.query::<(&ElementId, &Terminal, &System)>().iter().collect(),
        Some(sc) => sc
            .ids
            .iter()
            .filter_map(|i| Some((i, doc.get::<Terminal>(*i)?, doc.get::<System>(*i)?)))
            .collect(),
    };
    for (i, t, s) in terms {
        if !show(*i) || !near([t.at[0], t.at[1]], [t.at[0], t.at[1]]) {
            continue;
        }
        let col = system_kind(&s.0).1;
        let c = [t.at[0], t.at[1]];
        match t.role.as_str() {
            "ahu" => {
                let (hw, hh) = (2.2, 1.3);
                let b = vec![vec![
                    [c[0] - hw, c[1] - hh],
                    [c[0] + hw, c[1] - hh],
                    [c[0] + hw, c[1] + hh],
                    [c[0] - hw, c[1] + hh],
                ]];
                d.fill(Some(*i), alpha(col, 0.3), b.clone());
                d.outline(Some(*i), alpha(col, 1.0), &b, 0.5 * mm);
                d.text(
                    alpha(col, 1.0),
                    [c[0], c[1] + 0.35 * mm],
                    3.2 * mm,
                    &name_of(doc, *i),
                    Anchor::Center,
                );
                d.text(
                    alpha(col, 1.0),
                    [c[0], c[1] - 2.4 * mm],
                    2.2 * mm,
                    &format!("機外静圧 {:.0} Pa", t.esp),
                    Anchor::Center,
                );
            }
            "fan" => {
                ring(&mut d, alpha(col, 1.0), c, 1.2, 0.5 * mm);
                d.line(
                    Some(*i),
                    alpha(col, 1.0),
                    [c[0] - 0.85, c[1] - 0.85],
                    [c[0] + 0.85, c[1] + 0.85],
                    0.3 * mm,
                );
                d.line(
                    Some(*i),
                    alpha(col, 1.0),
                    [c[0] - 0.85, c[1] + 0.85],
                    [c[0] + 0.85, c[1] - 0.85],
                    0.3 * mm,
                );
                d.text(
                    alpha(col, 1.0),
                    [c[0], c[1] - 3.2 * mm - 1.2],
                    2.6 * mm,
                    &name_of(doc, *i),
                    Anchor::Center,
                );
            }
            _ => {
                // 四角に X(吹出口・吸込口の記号)
                let r = 0.45;
                let b = vec![vec![
                    [c[0] - r, c[1] - r],
                    [c[0] + r, c[1] - r],
                    [c[0] + r, c[1] + r],
                    [c[0] - r, c[1] + r],
                ]];
                d.outline(Some(*i), alpha(col, 1.0), &b, 0.25 * mm);
                d.line(
                    Some(*i),
                    alpha(col, 1.0),
                    [c[0] - r, c[1] - r],
                    [c[0] + r, c[1] + r],
                    0.2 * mm,
                );
                d.line(
                    Some(*i),
                    alpha(col, 1.0),
                    [c[0] - r, c[1] + r],
                    [c[0] + r, c[1] - r],
                    0.2 * mm,
                );
            }
        }
    }
    // 継手の記号(エルボ・ティー・径違い)
    let fit_rows: Vec<(&ElementId, &Fitting, &System)> = match scope {
        None => doc.query::<(&ElementId, &Fitting, &System)>().iter().collect(),
        Some(sc) => sc
            .ids
            .iter()
            .filter_map(|i| Some((i, doc.get::<Fitting>(*i)?, doc.get::<System>(*i)?)))
            .collect(),
    };
    let mut fits: Vec<(ElementId, &Fitting, [f32; 4])> = fit_rows
        .into_iter()
        .filter(|(i, f, _)| show(**i) && near2(f.a, f.c))
        .map(|(i, f, s)| (*i, f, system_kind(&s.0).1))
        .collect();
    fits.sort_by_key(|f| f.0);
    for (i, f, col) in fits {
        fitting_symbol(&mut d, i, f, alpha(col, 1.0), mm);
    }
    // 干渉の印
    let mut cl: Vec<(ElementId, MepClash)> = doc
        .query::<(&ElementId, &MepClash)>()
        .iter()
        .filter(|(_, c)| c.state != "解決")
        .map(|(i, c)| (*i, c.clone()))
        .collect();
    cl.sort_by_key(|c| c.0);
    for (k, (_, c)) in cl.iter().enumerate() {
        let red = if c.state == "新規" {
            [0.85, 0.1, 0.1, 1.0]
        } else {
            [0.9, 0.55, 0.1, 1.0]
        };
        ring(&mut d, red, [c.at[0], c.at[1]], 1.3, 0.5 * mm);
        ring(&mut d, red, [c.at[0], c.at[1]], 0.6, 0.35 * mm);
        d.text(
            red,
            [c.at[0], c.at[1] - 1.3 - 2.2 * mm],
            2.4 * mm,
            &format!(
                "干渉 #{} {}×{} -{:.0} mm",
                k + 1,
                short(doc, c.a),
                short(doc, c.b),
                c.depth_mm
            ),
            Anchor::Center,
        );
    }
    // 凡例: 通り芯の左下
    let (mut x0, mut y0) = (f64::INFINITY, f64::INFINITY);
    for g in doc.query::<&daidalos_core::components::GridLine>().iter() {
        x0 = x0.min(g.start[0].min(g.end[0]));
        y0 = y0.min(g.start[1].min(g.end[1]));
    }
    if x0.is_finite() && !syss.is_empty() {
        let mut x = x0 + 4.0;
        let y = y0 - 5.0;
        for sys in &syss {
            let (kind, col) = system_kind(sys);
            let w = 7.0 * mm;
            d.fill(
                None,
                alpha(col, 0.45),
                vec![vec![
                    [x, y - 1.5 * mm],
                    [x + w, y - 1.5 * mm],
                    [x + w, y + 1.5 * mm],
                    [x, y + 1.5 * mm],
                ]],
            );
            let label = format!("{kind} {sys}");
            d.text(
                col,
                [x + w + 1.0 * mm + label.chars().count() as f64 * 1.3 * mm, y],
                2.6 * mm,
                &label,
                Anchor::Center,
            );
            x += w + 6.0 * mm + label.chars().count() as f64 * 2.6 * mm;
        }
    }
    d.items
}

/// 継手の平面記号。エルボは曲がり角の丸と両側の短い線、ティーは当て材の線に直角の短い線と丸、径違いは幅が変わる台形
fn fitting_symbol(d: &mut Drawing, id: ElementId, f: &Fitting, col: [f32; 4], mm: f64) {
    let xy = |p: [f64; 3]| [p[0], p[1]];
    let toward = |from: [f64; 2], to: [f64; 2], len: f64| {
        let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
        let l = dx.hypot(dy).max(1e-9);
        [from[0] + dx / l * len, from[1] + dy / l * len]
    };
    let (a, b, c) = (xy(f.a), xy(f.b), xy(f.c));
    match f.kind.as_str() {
        "elbow" => {
            let r = 1.3 * mm;
            ring(d, col, b, r, 0.3 * mm);
            for e in [a, c] {
                d.line(Some(id), col, b, toward(b, e, 3.0 * mm), 0.5 * mm);
            }
        }
        "reducer" => {
            let l = (c[0] - a[0]).hypot(c[1] - a[1]);
            if l < 1e-6 {
                // 鉛直の径違いは二重丸
                ring(d, col, a, f.w / 2.0, 0.3 * mm);
                ring(d, col, a, f.w2 / 2.0, 0.3 * mm);
                return;
            }
            let n = [-(c[1] - a[1]) / l, (c[0] - a[0]) / l];
            let (h1, h2) = (f.w.max(1.0 * mm) / 2.0, f.w2.max(1.0 * mm) / 2.0);
            let poly = vec![
                [a[0] + n[0] * h1, a[1] + n[1] * h1],
                [c[0] + n[0] * h2, c[1] + n[1] * h2],
                [c[0] - n[0] * h2, c[1] - n[1] * h2],
                [a[0] - n[0] * h1, a[1] - n[1] * h1],
            ];
            d.fill(Some(id), alpha(col, 0.35), vec![poly.clone()]);
            d.outline(Some(id), col, &[poly], 0.3 * mm);
        }
        _ => {
            // ティー: 当て材の中点に直角の枝
            let m = [(a[0] + c[0]) / 2.0, (a[1] + c[1]) / 2.0];
            let l = (c[0] - a[0]).hypot(c[1] - a[1]).max(1e-9);
            let n = [-(c[1] - a[1]) / l, (c[0] - a[0]) / l];
            d.line(Some(id), col, a, c, 0.5 * mm);
            d.line(
                Some(id),
                col,
                m,
                [m[0] + n[0] * 3.0 * mm, m[1] + n[1] * 3.0 * mm],
                0.5 * mm,
            );
            ring(d, col, m, 1.0 * mm, 0.3 * mm);
        }
    }
}

fn short(doc: &Document, id: u64) -> String {
    let n = name_of(doc, ElementId(id));
    n.split_whitespace().next().unwrap_or("").to_string()
}

/// 系統図(ツリー)。1 単位 = 紙の 1 mm。系統ごとに縦に並べる
pub fn system_sheet(doc: &Document) -> Option<Vec<Item>> {
    let mut d = Drawing::default();
    let mut y0 = 0.0;
    let mut any = false;
    for sys in systems(doc) {
        let a = analyze(doc, &sys);
        let Some(root) = a.net.root else { continue };
        any = true;
        let (kind, col) = system_kind(&sys);
        let children =
            |n: usize| -> Vec<usize> { (0..a.net.edges.len()).filter(|k| a.net.edges[*k].from == n).collect() };
        // 葉に上から行を割り当て、親は先頭の子と同じ行
        let mut row_of = std::collections::HashMap::new();
        let mut next = 0.0;
        fn assign(
            n: usize,
            a: &Analysis,
            children: &dyn Fn(usize) -> Vec<usize>,
            row_of: &mut std::collections::HashMap<usize, f64>,
            next: &mut f64,
        ) {
            let ch = children(n);
            if ch.is_empty() {
                row_of.insert(n, *next);
                *next += 1.0;
                return;
            }
            for k in &ch {
                assign(a.net.edges[*k].to, a, children, row_of, next);
            }
            row_of.insert(n, row_of[&a.net.edges[ch[0]].to]);
        }
        assign(root, &a, &children, &mut row_of, &mut next);
        let (dx, dy) = (100.0, 32.0);
        let mut depth = std::collections::HashMap::from([(root, 0usize)]);
        for e in &a.net.edges {
            depth.insert(e.to, depth[&e.from] + 1);
        }
        let pos = |n: usize| [18.0 + depth[&n] as f64 * dx, y0 - row_of[&n] * dy];
        d.text(
            col,
            [0.0, y0 + 12.0],
            5.0,
            &format!(
                "{kind} {sys}: {} m³/h・最遠経路 {:.0} Pa・必要機外静圧 {:.0} Pa",
                thousands(a.flow),
                a.path_dp,
                a.esp_req
            ),
            Anchor::Left,
        );
        for (k, e) in a.net.edges.iter().enumerate() {
            let (p, q) = (pos(e.from), pos(e.to));
            let r = &a.rows[k];
            let w = (0.6 + e.flow / a.flow.max(1.0) * 2.0).min(3.0);
            // 枝は縦に降りてから右へ
            d.line(Some(r.id), alpha(col, 1.0), p, [p[0], q[1]], w);
            d.line(Some(r.id), alpha(col, 1.0), [p[0], q[1]], q, w);
            let mid = [(p[0] + q[0]) / 2.0 + 2.0, q[1]];
            d.text(
                ink(),
                [mid[0] + 3.0, mid[1] + 3.2],
                3.0,
                &format!("区間 {} {}", r.no, r.size),
                Anchor::Center,
            );
            d.text(
                [0.35, 0.35, 0.4, 1.0],
                [mid[0] + 3.0, mid[1] - 3.4],
                2.7,
                &format!("{} m³/h {:.1} m/s", thousands(r.flow), r.velocity),
                Anchor::Center,
            );
            if r.fitting != "—" {
                d.text(
                    [0.5, 0.35, 0.1, 1.0],
                    [p[0] - 2.0, q[1] + 3.0],
                    2.4,
                    &r.fitting,
                    Anchor::Left,
                );
            }
        }
        for t in &a.net.terms {
            let p = pos(t.2);
            let src = is_source(&t.1.role);
            let (hw, hh) = if src { (12.0, 6.0) } else { (3.5, 3.5) };
            let b = vec![vec![
                [p[0] - hw, p[1] - hh],
                [p[0] + hw, p[1] - hh],
                [p[0] + hw, p[1] + hh],
                [p[0] - hw, p[1] + hh],
            ]];
            d.fill(Some(t.0), alpha(col, if src { 0.3 } else { 0.15 }), b.clone());
            d.outline(Some(t.0), alpha(col, 1.0), &b, 0.5);
            if src {
                d.text(col, p, 4.4, &t.3, Anchor::Center);
            } else {
                d.text(
                    ink(),
                    [p[0] + 5.0, p[1] + 0.0],
                    2.6,
                    &format!(
                        "{} {} m³/h",
                        t.3.split_whitespace().last().unwrap_or(""),
                        thousands(t.1.flow)
                    ),
                    Anchor::Left,
                );
            }
        }
        y0 -= next * dy + 30.0;
    }
    any.then_some(d.items)
}

/// 左のパネル: 系統の一覧・負荷・ボタン
pub fn side_panel(doc: &Document) -> Value {
    let mut ch: Vec<Value> = Vec::new();
    let mut rows: Vec<Vec<String>> = Vec::new();
    for s in systems(doc) {
        let (kind, _) = system_kind(&s);
        let a = analyze(doc, &s);
        let unit =
            if kind.starts_with('給') || kind.starts_with('排') || kind.starts_with('還') || kind.starts_with('外')
            {
                format!("{} m³/h", thousands(a.flow))
            } else {
                let n = doc
                    .query::<(&Kind, &System)>()
                    .iter()
                    .filter(|(k, y)| **k == Kind::Pipe && y.0 == s)
                    .count();
                format!("配管 {n} 本")
            };
        rows.push(vec![format!("{s} {kind}"), unit]);
    }
    ch.push(json!({"type": "table", "columns": ["系統", "量"], "rows": rows}));
    if let Some(h) = doc.query::<&HvacLoad>().iter().next() {
        ch.push(json!({"type": "kv", "rows": [
            ["空調負荷(顕熱 / 全熱)", format!("{:.0} / {:.0} kW", h.sens_kw, h.total_kw)],
            ["必要風量", format!("{} m³/h", thousands(h.flow_m3h))],
        ]}));
    }
    let n = doc.query::<&MepClash>().iter().filter(|c| c.state != "解決").count();
    ch.push(json!({"type": "kv", "rows": [["干渉", format!("{n} 件")]]}));
    for (l, c) in [
        ("自動ルーティング", "mep.route"),
        ("サイズ計算", "mep.size"),
        ("静圧計算", "mep.pressure"),
        ("干渉チェック", "mep.clash"),
        ("空調負荷計算", "mep.load"),
        ("系統図に切り替え", "mep.system"),
    ] {
        ch.push(json!({"type": "button", "label": l, "command": c}));
    }
    json!({"type": "section", "title": "設備系統", "children": ch})
}

/// 下・右の表: 系統ごとの区間表、干渉一覧
pub fn panel(doc: &Document) -> Value {
    let mut ch: Vec<Value> = Vec::new();
    for s in systems(doc) {
        let a = analyze(doc, &s);
        if a.rows.is_empty() {
            continue;
        }
        let (kind, _) = system_kind(&s);
        let rows: Vec<Vec<String>> = a
            .rows
            .iter()
            .map(|r| {
                vec![
                    r.no.to_string(),
                    thousands(r.flow),
                    r.size.clone(),
                    format!("{:.1}", r.velocity),
                    format!("{:.0}", r.dp_f + r.dp_l),
                ]
            })
            .collect();
        let end = a.path_end.map_or("—".into(), |i| name_of(doc, i));
        let status = if a.esp_avail <= 0.0 {
            "未設定".to_string()
        } else if a.esp_avail >= a.esp_req {
            "OK".into()
        } else {
            "不足".into()
        };
        ch.push(json!({"type": "section", "title": format!("ダクト区間({s} {kind})"), "children": [
            {"type": "kv", "rows": [
                ["風量", format!("{} m³/h", thousands(a.flow))],
                ["最遠経路", format!("{end}まで {:.0} Pa", a.path_dp)],
                ["必要機外静圧", format!("{:.0} Pa(機器 {:.0} Pa: {status})", a.esp_req, a.esp_avail)],
                ["未接続", if a.net.detached.is_empty() { "なし".into() } else { a.net.detached.join("、") }],
            ]},
            {"type": "table", "columns": ["区間", "m³/h", "サイズ", "m/s", "Pa"], "rows": rows},
            {"type": "chart", "kind": "bar", "title": format!("区間別 圧損 Pa: {}", a.rows.iter().map(|r| format!("{} {:.0}", r.no, r.dp_f + r.dp_l)).collect::<Vec<_>>().join(" / ")),
                "series": a.rows.iter().map(|r| r.dp_f + r.dp_l).collect::<Vec<_>>()},
        ]}));
    }
    let mut cl: Vec<(ElementId, MepClash)> = doc
        .query::<(&ElementId, &MepClash)>()
        .iter()
        .map(|(i, c)| (*i, c.clone()))
        .collect();
    cl.sort_by_key(|c| c.0);
    if !cl.is_empty() {
        let rows: Vec<Vec<String>> = cl
            .iter()
            .enumerate()
            .map(|(k, (_, c))| {
                vec![
                    format!("#{}", k + 1),
                    name_of(doc, ElementId(c.a)),
                    name_of(doc, ElementId(c.b)),
                    format!("-{:.0} mm", c.depth_mm),
                    c.state.clone(),
                ]
            })
            .collect();
        ch.push(json!({"type": "section", "title": format!("干渉 {} 件", cl.iter().filter(|c| c.1.state != "解決").count()), "children": [
            {"type": "table", "columns": ["干渉", "ダクト・配管", "構造", "めり込み", "状態"], "rows": rows}]}));
    }
    if ch.is_empty() {
        ch.push(json!({"type": "kv", "rows": [["状態", "mep.duct・mep.terminal で系統を作ります(区間表と干渉がここに出ます)"]]}));
    }
    json!({"type": "section", "title": "設備", "children": ch})
}
