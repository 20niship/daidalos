//! 施工図レベルの図面一式: 平面・立面・断面・矩計・展開・建具表・基礎伏図・軸組図・設備図(給排水・空調換気・電気)。
//! 座標は m、紙の 1 mm = 縮尺 / 1000 m。どの図にも通り芯・寸法・符号・注記を入れ、図枠と表題欄をつける。

use std::collections::BTreeMap;
use std::path::Path;

use daidalos_arch::{OpeningDef, OpeningKind, RoomDef, SlabDef, StairDef, WALL_TYPES, WallDef};
use daidalos_core::components::{Category, Elevation, GridLine, Kind, Level, Name};
use daidalos_core::{Document, ElementId};
use daidalos_geom::{Geom, Geometry};
use daidalos_testkit::{Diameter, Line, Section, System};
use daidalos_view::{Anchor, Drawing, ViewState};

type P = [f64; 2];

const INK: [f32; 4] = [0.08, 0.09, 0.1, 1.0];
const GRAY: [f32; 4] = [0.45, 0.47, 0.5, 1.0];
const SKIN: [f32; 4] = [0.93, 0.93, 0.9, 1.0];
const BLUE: [f32; 4] = [0.1, 0.35, 0.8, 1.0];
const ORANGE: [f32; 4] = [0.85, 0.4, 0.1, 1.0];
const GREEN: [f32; 4] = [0.1, 0.55, 0.3, 1.0];
const RED: [f32; 4] = [0.8, 0.15, 0.15, 1.0];
const PURPLE: [f32; 4] = [0.5, 0.25, 0.7, 1.0];

/// 図面 1 枚
pub struct Sheet {
    pub no: String,
    pub title: String,
    pub scale: f64,
    pub d: Drawing,
}

fn name_of(doc: &Document, id: ElementId) -> String {
    doc.get::<Name>(id).map_or(String::new(), |n| n.0.clone())
}

fn cat(doc: &Document, id: ElementId) -> &str {
    doc.get::<Category>(id).map_or("", |c| c.0.as_str())
}

fn levels(doc: &Document) -> Vec<(String, f64)> {
    let mut v: Vec<(String, f64)> = doc
        .query::<(&Kind, &Name, &Elevation)>()
        .iter()
        .filter(|(k, ..)| **k == Kind::Level)
        .map(|(_, n, e)| (n.0.clone(), e.0))
        .collect();
    v.sort_by(|a, b| a.1.total_cmp(&b.1));
    v
}

fn level_z(doc: &Document, name: &str) -> f64 {
    levels(doc).iter().find(|l| l.0 == name).map_or(0.0, |l| l.1)
}

fn grids(doc: &Document) -> Vec<(String, GridLine)> {
    let mut v: Vec<_> = doc
        .query::<(&ElementId, &Name, &GridLine)>()
        .iter()
        .map(|(i, n, g)| (*i, n.0.clone(), *g))
        .collect();
    v.sort_by_key(|x| x.0);
    v.into_iter().map(|(_, n, g)| (n, g)).collect()
}

/// 図面の外接範囲。文字は左端・中心から書く幅まで含める(全角 1、半角 0.55)
fn extent(d: &Drawing) -> (P, P) {
    let (mut lo, mut hi) = d.bounds();
    for it in &d.items {
        if let daidalos_view::Shape::Text {
            at, size, text, anchor, ..
        } = &it.shape
        {
            let w: f64 = text.chars().map(|c| if c.is_ascii() { 0.55 } else { 1.0 }).sum::<f64>() * size;
            let (a, b) = if *anchor == Anchor::Center {
                (at[0] - w / 2.0, at[0] + w / 2.0)
            } else {
                (at[0], at[0] + w)
            };
            lo[0] = lo[0].min(a);
            hi[0] = hi[0].max(b);
        }
    }
    (lo, hi)
}

/// 図枠と表題欄をつける
fn frame(doc: &Document, d: &mut Drawing, no: &str, title: &str, scale: f64) {
    let mm = scale / 1000.0;
    let (lo, hi) = extent(d);
    let m = 14.0 * mm;
    let strip = 26.0 * mm;
    let (x0, x1, y0, y1) = (
        lo[0] - m,
        (hi[0] + m).max(lo[0] - m + 260.0 * mm),
        lo[1] - m - strip,
        hi[1] + m,
    );
    let ring = vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]];
    d.outline(None, INK, std::slice::from_ref(&ring), 0.5 * mm);
    let inner = vec![
        [x0 + 3.0 * mm, y0 + 3.0 * mm],
        [x1 - 3.0 * mm, y0 + 3.0 * mm],
        [x1 - 3.0 * mm, y1 - 3.0 * mm],
        [x0 + 3.0 * mm, y1 - 3.0 * mm],
    ];
    d.outline(None, INK, &[inner], 0.25 * mm);
    let (by0, by1) = (y0 + 3.0 * mm, y0 + 3.0 * mm + strip - 3.0 * mm);
    d.line(None, INK, [x0 + 3.0 * mm, by1], [x1 - 3.0 * mm, by1], 0.35 * mm);
    let w = x1 - x0 - 6.0 * mm;
    let proj = daidalos_core::components::project_text(doc, daidalos_core::components::PROJECT_TITLE);
    let cells = [
        ("工事名", proj.as_str(), 0.30),
        ("図面名", title, 0.32),
        ("図面番号", no, 0.1),
        ("縮尺", &format!("1 : {scale:.0}(A3)"), 0.1),
        ("日付", "2027-04-01", 0.1),
        ("設計", "daidalos", 0.08),
    ];
    let mut x = x0 + 3.0 * mm;
    for (k, v, f) in cells {
        d.line(None, INK, [x, by0], [x, by1], 0.25 * mm);
        d.text(GRAY, [x + 1.5 * mm, by1 - 4.0 * mm], 2.4 * mm, k, Anchor::Left);
        d.text(INK, [x + 1.5 * mm, by0 + 7.0 * mm], 4.2 * mm, v, Anchor::Left);
        x += w * f;
    }
}

/// 垂直方向の寸法線の連なり。`z` は高さの列、`x` は線を引く位置、`left` なら左向きに離す
fn height_dims(d: &mut Drawing, zs: &[f64], x: f64, left: bool, mm: f64, off: f64) {
    let n = if left { [-1.0, 0.0] } else { [1.0, 0.0] };
    for w in zs.windows(2) {
        d.dim(INK, [x, w[0]], [x, w[1]], n, off, mm);
    }
    if zs.len() > 2 {
        d.dim(INK, [x, zs[0]], [x, zs[zs.len() - 1]], n, off + 9.0 * mm, mm);
    }
}

/// レベル線(FL・GL・軒高など)と高さの文字
fn level_marks(d: &mut Drawing, doc: &Document, x0: f64, x1: f64, mm: f64, zs: &[(String, f64)]) {
    let _ = doc;
    for (n, z) in zs {
        d.dashed(None, GRAY, [x0, *z], [x1, *z], 0.15 * mm);
        d.line(None, INK, [x1 + 1.0 * mm, *z], [x1 + 8.0 * mm, *z], 0.2 * mm);
        d.text(
            INK,
            [x1 + 9.0 * mm, *z],
            2.6 * mm,
            &format!("{n}  {}", height_text(*z)),
            Anchor::Left,
        );
    }
}

fn height_text(z: f64) -> String {
    if z.abs() < 1e-6 {
        "±0".into()
    } else {
        format!("{}{:.0}", if z > 0.0 { "+" } else { "−" }, z.abs() * 1000.0)
    }
}

/// 通り芯の記号(丸 + 名前)
fn bubble(d: &mut Drawing, c: P, name: &str, mm: f64) {
    d.circle(None, INK, c, 5.0 * mm, 0.25 * mm);
    d.text(INK, c, 3.5 * mm, name, Anchor::Center);
}

fn state() -> ViewState {
    ViewState::default()
}

fn hide(v: &mut ViewState, cats: &[&str]) {
    for c in cats {
        v.toggle_category(c);
    }
}

const MEP_CATS: [&str; 18] = [
    "衛生器具",
    "空調機器",
    "給湯機器",
    "給水管",
    "給湯管",
    "排水管",
    "冷媒管",
    "ダクト",
    "配管",
    "コンセント",
    "照明",
    "スイッチ",
    "分電盤",
    "配筋",
    "アンカーボルト",
    "砕石",
    "捨てコン",
    "地盤",
];
const FRAME_CATS: [&str; 12] = [
    "土台",
    "通し柱",
    "管柱",
    "胴差",
    "床梁",
    "桁",
    "小屋梁",
    "小屋束",
    "棟木",
    "母屋",
    "垂木",
    "構造柱",
];

/// `plan()` が付ける見出し(文字と下線)を取り除く。図ごとに見出しを付け直すため
fn drop_title(d: &mut Drawing) {
    let body_bottom = d
        .items
        .iter()
        .filter_map(|it| match &it.shape {
            daidalos_view::Shape::Text { at, text, .. } if text.ends_with("平面図") => Some(at[1]),
            _ => None,
        })
        .next();
    let Some(y) = body_bottom else { return };
    d.items.retain(|it| match &it.shape {
        daidalos_view::Shape::Text { text, .. } => !(text.ends_with("平面図") || text.starts_with("S =")),
        daidalos_view::Shape::Line { a, b, .. } => {
            !(a[1] < y + 1e-9 && b[1] < y + 1e-9 && a[1] > y - 0.5 * (a[0] - b[0]).abs())
        }
        _ => true,
    });
}

/// 平面図(建築): 切断した壁・柱の塗り、通り芯・寸法、室名・面積、建具の記号、階段、断面の切断線、注記
fn plan_sheet(doc: &Document, geom: &Geom, elevation: f64, scale: f64, no: &str, notes: &[&str]) -> Sheet {
    let mm = scale / 1000.0;
    let mut v = state();
    hide(&mut v, &MEP_CATS);
    hide(&mut v, &FRAME_CATS);
    let mut d = daidalos_view::plan::plan(doc, geom, &v, elevation, scale);
    let (under, over) = daidalos_arch::plan_items(doc, scale, elevation);
    d.items.splice(0..0, under);
    d.items.extend(over);
    let (lo, hi) = d.bounds();
    // 階段の段(切断面より下の段は細線)と上り方向・UP 表記
    for (id, s) in doc.query::<(&ElementId, &StairDef)>().iter() {
        if (s.base - elevation).abs() < 0.01 {
            let (c, sn) = (s.dir.cos(), s.dir.sin());
            let at = |u: f64, w: f64| [s.origin[0] + c * u + sn * w, s.origin[1] + sn * u - c * w];
            for i in 0..s.risers {
                let u = s.going * i as f64;
                d.line(Some(*id), INK, at(u, 0.0), at(u, s.width), 0.15 * mm);
            }
            let (a, b) = (at(0.1, s.width / 2.0), at(s.run() - 0.1, s.width / 2.0));
            d.line(None, INK, a, b, 0.25 * mm);
            d.line(
                None,
                INK,
                b,
                [b[0] - c * 0.2 + sn * 0.1, b[1] - sn * 0.2 - c * 0.1],
                0.25 * mm,
            );
            d.line(
                None,
                INK,
                b,
                [b[0] - c * 0.2 - sn * 0.1, b[1] - sn * 0.2 + c * 0.1],
                0.25 * mm,
            );
            d.text(INK, at(0.45, s.width / 2.0 + 0.25), 3.0 * mm, "UP", Anchor::Center);
        }
    }
    // 外側の寸法(下・右): 通り芯の間と全体
    let gs = grids(doc);
    let (mut xs, mut ys) = (Vec::new(), Vec::new());
    for (_, g) in &gs {
        if g.start[0] == g.end[0] {
            xs.push(g.start[0]);
        } else if g.start[1] == g.end[1] {
            ys.push(g.start[1]);
        }
    }
    xs.sort_by(f64::total_cmp);
    ys.sort_by(f64::total_cmp);
    if let (Some(&xa), Some(&xb), Some(&ya), Some(&yb)) = (xs.first(), xs.last(), ys.first(), ys.last()) {
        let (by, rx) = (ya - 1.5, xb + 1.5);
        for w in xs.windows(2) {
            d.dim(INK, [w[0], by], [w[1], by], [0.0, -1.0], 8.0 * mm, mm);
        }
        d.dim(INK, [xa, by], [xb, by], [0.0, -1.0], 16.0 * mm, mm);
        for w in ys.windows(2) {
            d.dim(INK, [rx, w[0]], [rx, w[1]], [1.0, 0.0], 8.0 * mm, mm);
        }
        d.dim(INK, [rx, ya], [rx, yb], [1.0, 0.0], 16.0 * mm, mm);
        // 切断線 A-A'(x = 1.82)・B-B'(y = 2.73)
        let cut_a = [[1.82, ya - 4.2], [1.82, yb + 1.0]];
        let cut_b = [[xa - 4.6, 2.73], [xb + 4.0, 2.73]];
        for (cl, n1, n2) in [(cut_a, "A", "A'"), (cut_b, "B", "B'")] {
            d.line(None, RED, cl[0], cl[1], 0.3 * mm);
            for (p, n) in [(cl[0], n1), (cl[1], n2)] {
                d.circle(None, RED, p, 3.0 * mm, 0.25 * mm);
                d.text(RED, p, 3.0 * mm, n, Anchor::Center);
            }
        }
    }
    let _ = (lo, hi);
    // 注記
    let (lo, hi) = d.bounds();
    let mut y = hi[1] - 2.0 * mm;
    let x = hi[0] + 12.0 * mm;
    d.text(INK, [x, y], 3.6 * mm, "注記", Anchor::Left);
    for n in notes {
        y -= 5.0 * mm;
        d.text(INK, [x, y], 2.8 * mm, n, Anchor::Left);
    }
    // 凡例: 符号
    y -= 8.0 * mm;
    d.text(
        INK,
        [x, y],
        3.0 * mm,
        "符号: D = ドア  W = 窓  SD = シャッター(建具表 A-08 参照)",
        Anchor::Left,
    );
    let _ = lo;
    let title = format!(
        "{}平面図",
        doc.query::<(&Name, &Elevation, &Kind)>()
            .iter()
            .find(|(_, e, k)| **k == Kind::Level && (e.0 - elevation).abs() < 1e-6)
            .map_or("".into(), |(n, ..)| n.0.clone())
    );
    frame(doc, &mut d, no, &title, scale);
    Sheet {
        no: no.into(),
        title,
        scale,
        d,
    }
}

/// 立面図: 外壁・屋根・バルコニー・基礎などの面を奥から手前の順に塗り、折れ目の線を引く
fn elevation_sheet(doc: &Document, geom: &Geom, dir: &str, scale: f64, no: &str) -> Sheet {
    let mm = scale / 1000.0;
    // 右向きの軸と、奥へ向かう軸
    let (right, fwd, label, grid_axis) = match dir {
        "S" => ([1.0, 0.0], [0.0, 1.0], "南", 0usize),
        "N" => ([-1.0, 0.0], [0.0, -1.0], "北", 0),
        "E" => ([0.0, 1.0], [-1.0, 0.0], "東", 1),
        _ => ([0.0, -1.0], [1.0, 0.0], "西", 1),
    };
    let sx = |p: [f64; 3]| right[0] * p[0] + right[1] * p[1];
    let depth = |p: [f64; 3]| fwd[0] * p[0] + fwd[1] * p[1];
    let gl = level_z(doc, "GL");
    let skip = [
        "地盤",
        "砕石",
        "捨てコン",
        "配筋",
        "アンカーボルト",
        "衛生器具",
        "給水管",
        "給湯管",
        "排水管",
        "ダクト",
        "配管",
        "コンセント",
        "照明",
        "スイッチ",
        "分電盤",
        "基礎",
        "室",
        "通り芯",
        "レベル",
    ];
    let mut d = Drawing::default();
    let mut elems: Vec<(f64, ElementId)> = Vec::new();
    for (id, g) in doc.query::<(&ElementId, &Geometry)>().iter() {
        let c = cat(doc, *id);
        let n = name_of(doc, *id);
        let indoor_ac = c == "空調機器" && !n.contains("室外機");
        if skip.contains(&c) && !(c == "基礎" && doc.get::<Kind>(*id) == Some(&Kind::Wall))
            || indoor_ac
            || FRAME_CATS.contains(&c)
            || c == "内壁"
            || c == "冷媒管" && false
        {
            continue;
        }
        if matches!(doc.get::<Kind>(*id), Some(Kind::Pipe | Kind::Duct)) && c != "冷媒管" {
            continue;
        }
        let b = g.bounds;
        elems.push((-(depth(b.min) + depth(b.max)) / 2.0, *id));
    }
    elems.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let (mut zlo, mut zhi) = (f64::INFINITY, f64::NEG_INFINITY);
    for (_, id) in &elems {
        let (Some(g), Some(m)) = (
            doc.get::<Geometry>(*id),
            doc.get::<Geometry>(*id).and_then(|g| geom.library.get(g.mesh)),
        ) else {
            continue;
        };
        let c = cat(doc, *id);
        let shade = match c {
            "屋根" => [0.72, 0.75, 0.8, 1.0],
            "外壁" | "塀" => SKIN,
            _ => [0.88, 0.89, 0.9, 1.0],
        };
        let w: Vec<[f64; 3]> = m.positions.iter().map(|p| g.transform.point(*p)).collect();
        let mut edges: BTreeMap<(u32, u32), Vec<[f64; 3]>> = BTreeMap::new();
        for t in &m.triangles {
            let (a, b, cc) = (w[t[0] as usize], w[t[1] as usize], w[t[2] as usize]);
            if a[2].max(b[2]).max(cc[2]) < gl - 1e-6 {
                continue;
            }
            let n = {
                let (u, v) = (
                    [b[0] - a[0], b[1] - a[1], b[2] - a[2]],
                    [cc[0] - a[0], cc[1] - a[1], cc[2] - a[2]],
                );
                let n = [
                    u[1] * v[2] - u[2] * v[1],
                    u[2] * v[0] - u[0] * v[2],
                    u[0] * v[1] - u[1] * v[0],
                ];
                let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt().max(1e-12);
                [n[0] / l, n[1] / l, n[2] / l]
            };
            // 向こうを向いた面は描かない(視線 = fwd)
            if fwd[0] * n[0] + fwd[1] * n[1] > 1e-6 {
                continue;
            }
            let pts = [a, b, cc].map(|p| [sx(p), p[2]]);
            for p in &[a, b, cc] {
                zlo = zlo.min(p[2]);
                zhi = zhi.max(p[2]);
            }
            let up = n[2];
            let k = (0.86 + 0.14 * (up.abs() * 0.5 + 0.5)) as f32;
            let col = [shade[0] * k, shade[1] * k, shade[2] * k, 1.0];
            d.fill(None, col, vec![pts.to_vec()]);
            for (i, j) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                edges.entry((i.min(j), i.max(j))).or_default().push(n);
            }
        }
        // 折れ目と輪郭だけ線にする(2 面の法線が離れているか、片側しかない辺)
        for ((i, j), ns) in edges {
            let sharp = ns.len() == 1
                || ns
                    .iter()
                    .any(|x| x[0] * ns[0][0] + x[1] * ns[0][1] + x[2] * ns[0][2] < 0.985);
            if sharp {
                let (a, b) = (w[i as usize], w[j as usize]);
                if a[2].min(b[2]) < gl - 1e-6 {
                    continue;
                }
                d.line(None, INK, [sx(a), a[2]], [sx(b), b[2]], 0.18 * mm);
            }
        }
    }
    // 建具(外壁の手前側のもの)
    let (mut xlo, mut xhi) = (f64::INFINITY, f64::NEG_INFINITY);
    for (id, w) in doc.query::<(&ElementId, &WallDef)>().iter() {
        if cat(doc, *id) == "外壁" && !name_of(doc, *id).starts_with(daidalos_core::components::ANNEX_PREFIX) {
            for p in [w.start, w.end] {
                xlo = xlo.min(sx([p[0], p[1], 0.0]));
                xhi = xhi.max(sx([p[0], p[1], 0.0]));
            }
        }
    }
    let mid_depth = {
        let ds: Vec<f64> = doc
            .query::<(&ElementId, &WallDef)>()
            .iter()
            .filter(|(i, _)| cat(doc, **i) == "外壁")
            .flat_map(|(_, w)| [depth([w.start[0], w.start[1], 0.0]), depth([w.end[0], w.end[1], 0.0])])
            .collect();
        (ds.iter().cloned().fold(f64::INFINITY, f64::min) + ds.iter().cloned().fold(f64::NEG_INFINITY, f64::max)) / 2.0
    };
    for (id, o) in doc.query::<(&ElementId, &OpeningDef)>().iter() {
        let _ = id;
        let Some(w) = doc.get::<WallDef>(o.host) else { continue };
        if cat(doc, o.host) != "外壁" || name_of(doc, o.host).starts_with(daidalos_core::components::ANNEX_PREFIX) {
            continue;
        }
        let (c, dp) = (w.at(o.offset), depth([w.at(o.offset)[0], w.at(o.offset)[1], 0.0]));
        // 壁が視線に直交し、手前側にあるものだけ
        let along = [w.end[0] - w.start[0], w.end[1] - w.start[1]];
        let l = along[0].hypot(along[1]).max(1e-9);
        if (along[0] * fwd[0] + along[1] * fwd[1]).abs() / l > 0.1 || dp > mid_depth {
            continue;
        }
        let x = sx([c[0], c[1], 0.0]);
        let (z0, z1) = (w.base + o.sill, w.base + o.sill + o.height);
        let (xa, xb) = (x - o.width / 2.0, x + o.width / 2.0);
        d.fill(
            None,
            if o.kind == OpeningKind::Window {
                [0.82, 0.9, 0.95, 1.0]
            } else {
                [0.75, 0.62, 0.5, 1.0]
            },
            vec![vec![[xa, z0], [xb, z0], [xb, z1], [xa, z1]]],
        );
        d.outline(None, INK, &[vec![[xa, z0], [xb, z0], [xb, z1], [xa, z1]]], 0.25 * mm);
        if o.kind == OpeningKind::Window {
            d.line(None, INK, [x, z0], [x, z1], 0.15 * mm);
            if o.width > 1.5 {
                d.line(None, INK, [xa + o.width / 3.0, z0], [xa + o.width / 3.0, z1], 0.15 * mm);
                d.line(
                    None,
                    INK,
                    [xa + 2.0 * o.width / 3.0, z0],
                    [xa + 2.0 * o.width / 3.0, z1],
                    0.15 * mm,
                );
            }
        }
        d.text(INK, [x, z1 + 2.0 * mm], 2.4 * mm, &o.mark, Anchor::Center);
    }
    // 地盤線
    let (xa, xb) = (xlo - 3.0, xhi + 3.0);
    d.line(None, INK, [xa, gl], [xb, gl], 0.7 * mm);
    for i in 0..((xb - xa) / (3.0 * mm)) as usize {
        let x = xa + i as f64 * 3.0 * mm;
        d.line(None, GRAY, [x, gl], [x - 2.0 * mm, gl - 2.0 * mm], 0.12 * mm);
    }
    // 通り芯と記号
    let gs: Vec<(String, GridLine)> = grids(doc)
        .into_iter()
        .filter(|(_, g)| (grid_axis == 0 && g.start[0] == g.end[0]) || (grid_axis == 1 && g.start[1] == g.end[1]))
        .collect();
    let top = zhi + 12.0 * mm;
    for (n, g) in &gs {
        let x = sx([g.start[0], g.start[1], 0.0]);
        d.dashed(None, GRAY, [x, gl - 4.0 * mm], [x, top], 0.12 * mm);
        bubble(&mut d, [x, top + 5.0 * mm], n, mm);
    }
    let xs: Vec<f64> = {
        let mut v: Vec<f64> = gs.iter().map(|(_, g)| sx([g.start[0], g.start[1], 0.0])).collect();
        v.sort_by(f64::total_cmp);
        v
    };
    for w in xs.windows(2) {
        d.dim(
            INK,
            [w[0], gl - 4.0 * mm],
            [w[1], gl - 4.0 * mm],
            [0.0, -1.0],
            8.0 * mm,
            mm,
        );
    }
    // 高さ: レベルと軒・最高高さ
    let lv = levels(doc);
    let eave = doc
        .query::<&daidalos_arch::RoofDef>()
        .iter()
        .find(|r| r.base > 3.0)
        .map_or(5.7, |r| r.base);
    let ridge = zhi;
    let mut zs: Vec<f64> = vec![gl];
    zs.extend(lv.iter().filter(|l| l.1 > gl + 0.01 && l.1 <= eave + 1e-6).map(|l| l.1));
    zs.push(ridge);
    zs.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
    height_dims(&mut d, &zs, xa - 2.0 * mm, true, mm, 8.0 * mm);
    let marks: Vec<(String, f64)> = lv
        .iter()
        .filter(|l| l.1 >= gl)
        .cloned()
        .chain([("最高高さ".to_string(), ridge)])
        .collect();
    level_marks(&mut d, doc, xa, xb, mm, &marks);
    // 仕上げの注記
    let (nx, nz) = (xa + 6.0 * mm, ridge + 28.0 * mm);
    let _ = (nx, nz);
    let mid = (xlo + xhi) / 2.0;
    let mut notes = vec![
        ("屋根: ガルバリウム鋼板 縦ハゼ葺き 勾配 4/10", [mid, eave + 0.4]),
        (
            "外壁: 窯業系サイディング t16 フッ素塗装",
            [mid + 1.0, (eave + level_z(doc, "2FL")) / 2.0 - 0.9],
        ),
        ("基礎: ベタ基礎 立上り t150 モルタル金ゴテ", [mid, gl + 0.2]),
    ];
    notes.sort_by(|a, b| b.1[1].total_cmp(&a.1[1]));
    let mut ny = f64::INFINITY;
    for (t, p) in notes {
        ny = p[1].min(ny - 7.0 * mm);
        d.line(None, INK, p, [xb + 38.0 * mm, ny], 0.2 * mm);
        d.circle(None, INK, p, 0.5 * mm, 0.2 * mm);
        d.text(INK, [xb + 40.0 * mm, ny], 2.8 * mm, t, Anchor::Left);
    }
    let title = format!("{label}立面図");
    d.text(
        INK,
        [(xlo + xhi) / 2.0, gl - 22.0 * mm],
        5.0 * mm,
        &title,
        Anchor::Center,
    );
    d.text(
        INK,
        [(xlo + xhi) / 2.0, gl - 28.0 * mm],
        3.0 * mm,
        &format!("S = 1 : {scale}"),
        Anchor::Center,
    );
    frame(doc, &mut d, no, &title, scale);
    Sheet {
        no: no.into(),
        title,
        scale,
        d,
    }
}

/// 切断線 a→b で切った図(横軸は a からの距離、縦軸は高さ)。地盤は線で表し、コンクリートは塗り・木材と鉄筋は色つきの輪郭
fn cut_section(doc: &Document, geom: &Geom, a: P, b: P, scale: f64) -> Drawing {
    use daidalos_geom::section::{Cut, Section as Sec};
    let mm = scale / 1000.0;
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let len = dx.hypot(dy).max(1e-9);
    let cut = Cut::Vertical {
        origin: a,
        dir: [dx, dy],
    };
    let mut d = Drawing::default();
    let mut ids: Vec<ElementId> = doc.query::<(&ElementId, &Geometry)>().iter().map(|x| *x.0).collect();
    ids.sort();
    let skip = ["地盤", "コンセント", "照明", "スイッチ", "分電盤", "通り芯", "レベル"];
    for id in ids {
        let c = cat(doc, id);
        if skip.contains(&c) {
            continue;
        }
        let (fill, line, w): (Option<[f32; 4]>, [f32; 4], f64) = match c {
            "基礎" | "砕石" | "捨てコン" | "外構" | "塀" => (Some([0.78, 0.78, 0.76, 1.0]), INK, 0.35),
            "配筋" => (None, RED, 0.2),
            "アンカーボルト" => (None, ORANGE, 0.2),
            "外壁" | "内壁" | "床" | "バルコニー" | "階段" | "手すり" => {
                (Some([0.9, 0.9, 0.87, 1.0]), INK, 0.35)
            }
            "屋根" => (Some([0.55, 0.58, 0.64, 1.0]), INK, 0.3),
            "給水管" | "給湯管" | "排水管" | "冷媒管" | "ダクト" => (None, cat_color(c), 0.25),
            _ => (Some([0.86, 0.72, 0.5, 1.0]), INK, 0.2),
        };
        // 床・基礎の底盤は穴の有無によらず層の多角形で切る(段 A の線分では面にならない)
        let sec = match doc.get::<SlabDef>(id) {
            Some(s) => Some(Sec::Polygons(daidalos_geom::section::layers(
                &daidalos_geom::tier_b::slab_layers(&s.outline, &s.holes, s.top, s.thickness),
                &cut,
            ))),
            None => geom.section(doc, id, &cut),
        };
        match sec {
            Some(Sec::Polygons(mp)) => {
                for p in mp.iter() {
                    let rings: Vec<Vec<P>> = std::iter::once(p.exterior())
                        .chain(p.interiors())
                        .map(|r| r.0[..r.0.len().saturating_sub(1)].iter().map(|c| [c.x, c.y]).collect())
                        .collect();
                    if !rings[0].iter().any(|q| q[0] >= -1e-6 && q[0] <= len + 1e-6) {
                        continue;
                    }
                    if let Some(f) = fill {
                        d.fill(Some(id), f, rings.clone());
                    }
                    d.outline(Some(id), line, &rings, w * mm);
                    if matches!(c, "基礎" | "砕石" | "捨てコン") {
                        d.hatch(Some(id), GRAY, &rings, 2.5 * mm, 0.1 * mm);
                    }
                }
            }
            Some(Sec::Lines(segs)) => {
                for s in segs.iter().filter(|s| s[0][0] >= -1e-6 && s[0][0] <= len + 1e-6) {
                    d.line(Some(id), line, s[0], s[1], w * mm);
                }
            }
            _ => {}
        }
    }
    d
}

/// 断面図(または矩計図): 切断線で全体を切った図に、レベル・高さ寸法・通り芯・仕上げの注記を足す
fn section_sheet(doc: &Document, geom: &Geom, a: P, b: P, scale: f64, no: &str, title: &str, kanakeru: bool) -> Sheet {
    let mm = scale / 1000.0;
    let mut d = cut_section(doc, geom, a, b, scale);
    // 元の見出しを消し(後で付け直す)、地盤を描く
    d.items.retain(|it| !matches!(&it.shape, daidalos_view::Shape::Text { text, .. } if text.starts_with("断面図") || text.starts_with("S =")));
    let len = (b[0] - a[0]).hypot(b[1] - a[1]);
    let (lo, hi) = d.bounds();
    let (x0, x1) = (lo[0].min(-0.5), hi[0].max(len + 0.5));
    let gl = level_z(doc, "GL");
    d.line(None, INK, [x0, gl], [x1, gl], 0.7 * mm);
    for i in 0..((x1 - x0) / (3.0 * mm)) as usize {
        let x = x0 + i as f64 * 3.0 * mm;
        d.line(None, GRAY, [x, gl], [x - 2.0 * mm, gl - 2.0 * mm], 0.12 * mm);
    }
    let lv = levels(doc);
    let ridge = hi[1];
    let eave = doc
        .query::<&daidalos_arch::RoofDef>()
        .iter()
        .find(|r| r.base > 3.0)
        .map_or(5.7, |r| r.base);
    let mut zs: Vec<f64> = vec![gl];
    zs.extend(lv.iter().filter(|l| l.1 > gl + 0.01 && l.1 <= eave + 1e-6).map(|l| l.1));
    zs.push(ridge);
    zs.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
    height_dims(&mut d, &zs, x0 - 4.0 * mm, true, mm, 8.0 * mm);
    let marks: Vec<(String, f64)> = lv
        .iter()
        .filter(|l| l.1 >= gl)
        .cloned()
        .chain([("最高高さ".to_string(), ridge)])
        .collect();
    level_marks(&mut d, doc, x0, x1, mm, &marks);
    // 切断線上の通り芯(切断線と交わる通り芯)
    let dir = [(b[0] - a[0]) / len, (b[1] - a[1]) / len];
    for (n, g) in grids(doc) {
        let (gd, ga) = ([g.end[0] - g.start[0], g.end[1] - g.start[1]], g.start);
        let cr = dir[0] * gd[1] - dir[1] * gd[0];
        if cr.abs() < 1e-9 {
            continue;
        }
        let t = ((ga[0] - a[0]) * gd[1] - (ga[1] - a[1]) * gd[0]) / cr;
        if (0.0..=len).contains(&t) {
            d.dashed(None, GRAY, [t, gl - 4.0 * mm], [t, ridge + 8.0 * mm], 0.12 * mm);
            bubble(&mut d, [t, ridge + 13.0 * mm], &n, mm);
        }
    }
    // 仕上げ・構成の注記
    let f2 = level_z(doc, "2FL");
    let wt = |n: &str| {
        WALL_TYPES
            .iter()
            .find(|w| w.0 == n)
            .map(|w| format!("{} + {} + {}", w.2[0], w.2[1], w.2[2]))
            .unwrap_or_default()
    };
    let nx = x1 + 40.0 * mm;
    let notes = [
        (
            "屋根: ガルバリウム鋼板 t0.4 / ルーフィング / 野地板 t12 / 垂木 45×105@455".to_string(),
            [len * 0.3, eave + 0.5],
        ),
        (format!("外壁: {}", wt("木外壁")), [0.1, (eave + f2) / 2.0]),
        (
            "2 階床: フローリング t12 / 構造用合板 t24 / 床梁 105×270@1,820 / 天井 PB t9.5".to_string(),
            [len * 0.4, f2 - 0.1],
        ),
        (
            "1 階床: フローリング t12 / 構造用合板 t24 / 大引・根太 / 土台 105×105".to_string(),
            [len * 0.4, 0.0],
        ),
        (
            "基礎: ベタ基礎 底盤 t150(D13@200 ダブル)/ 立上り 150(主筋 D13・あばら D10@300)".to_string(),
            [len * 0.25, -0.5],
        ),
        (
            "地業: 砕石 t100 / 捨てコンクリート t50 / 防湿シート".to_string(),
            [len * 0.15, -0.78],
        ),
    ];
    // 引出線は水平に近くなるよう、対象の高さの順に注記の高さを割り当てる(重ならない間隔を空ける)
    let mut sorted: Vec<(String, P)> = notes.into_iter().collect();
    sorted.sort_by(|a, b| b.1[1].total_cmp(&a.1[1]));
    let mut y = f64::INFINITY;
    for (t, p) in sorted {
        y = p[1].min(y - 7.0 * mm);
        d.line(None, INK, p, [nx - 2.0 * mm, y], 0.2 * mm);
        d.circle(None, INK, p, 0.5 * mm, 0.2 * mm);
        d.text(INK, [nx, y], 2.8 * mm, &t, Anchor::Left);
    }
    // 室の天井高(切断線上の室)
    let ch: Vec<(String, f64)> = doc
        .query::<(&Name, &RoomDef)>()
        .iter()
        .map(|(n, r)| (n.0.clone(), r.ceiling_h))
        .collect();
    if kanakeru {
        d.text(
            INK,
            [x0, gl - 28.0 * mm],
            3.0 * mm,
            &format!(
                "天井高 CH = {:.0}(1・2 階とも)",
                ch.first().map_or(2400.0, |c| c.1 * 1000.0)
            ),
            Anchor::Left,
        );
    }
    d.text(INK, [x0, gl - 18.0 * mm], 5.0 * mm, title, Anchor::Left);
    d.text(
        INK,
        [x0, gl - 23.0 * mm],
        3.0 * mm,
        &format!("S = 1 : {scale}"),
        Anchor::Left,
    );
    frame(doc, &mut d, no, title, scale);
    Sheet {
        no: no.into(),
        title: title.into(),
        scale,
        d,
    }
}

/// 展開図: 室の壁面を 1 枚ずつ内側から見た図を横に並べる(開口・符号・寸法・仕上げ)
fn development_sheet(doc: &Document, rooms: &[&str], scale: f64, no: &str) -> Sheet {
    let mm = scale / 1000.0;
    let mut d = Drawing::default();
    let mut y0 = 0.0;
    for rn in rooms {
        let Some((rid, r)) = doc
            .query::<(&ElementId, &RoomDef)>()
            .iter()
            .find(|(i, _)| name_of(doc, **i) == *rn)
            .map(|(i, r)| (*i, r.clone()))
        else {
            continue;
        };
        let fin = doc.get::<daidalos_arch::Finish>(rid).cloned().unwrap_or_default();
        let b = &r.boundary;
        let mut x = 0.0;
        let h = r.ceiling_h;
        let lvz = doc
            .get::<Level>(rid)
            .and_then(|l| doc.get::<Elevation>(l.0))
            .map_or(0.0, |e| e.0);
        d.text(
            INK,
            [0.0, y0 + h + 14.0 * mm],
            5.0 * mm,
            &format!("{rn} 展開図"),
            Anchor::Left,
        );
        for i in 0..b.len() {
            let (p, q) = (b[i], b[(i + 1) % b.len()]);
            let l = (q[0] - p[0]).hypot(q[1] - p[1]);
            if l < 0.3 {
                continue;
            }
            let t = [(q[0] - p[0]) / l, (q[1] - p[1]) / l];
            // 室の内側は進行方向の左。そこから壁を見るので、見た目の右は進行方向の逆
            let nin = [-t[1], t[0]];
            let face = if nin[1] > 0.7 {
                "南"
            } else if nin[1] < -0.7 {
                "北"
            } else if nin[0] > 0.7 {
                "西"
            } else {
                "東"
            };
            let ring = vec![[x, y0], [x + l, y0], [x + l, y0 + h], [x, y0 + h]];
            d.fill(None, SKIN, vec![ring.clone()]);
            d.outline(None, INK, &[ring], 0.35 * mm);
            d.line(None, INK, [x - 3.0 * mm, y0], [x + l + 3.0 * mm, y0], 0.6 * mm);
            // この辺に載る開口
            for (_, o) in doc.query::<(&ElementId, &OpeningDef)>().iter() {
                let Some(w) = doc.get::<WallDef>(o.host) else { continue };
                let c = w.at(o.offset);
                let (rx, ry) = (c[0] - p[0], c[1] - p[1]);
                let s = rx * t[0] + ry * t[1];
                let off = rx * nin[0] + ry * nin[1];
                let wz = w.base;
                if off.abs() > 0.12 || s < -0.01 || s > l + 0.01 || (wz - lvz).abs() > 0.01 {
                    continue;
                }
                let cx = x + (l - s);
                let (xa, xb) = (cx - o.width / 2.0, cx + o.width / 2.0);
                let (z0, z1) = (y0 + o.sill, y0 + o.sill + o.height);
                let rect = vec![[xa, z0], [xb, z0], [xb, z1], [xa, z1]];
                d.fill(
                    None,
                    if o.kind == OpeningKind::Window {
                        [0.85, 0.92, 0.97, 1.0]
                    } else {
                        [0.88, 0.8, 0.7, 1.0]
                    },
                    vec![rect.clone()],
                );
                d.outline(None, INK, &[rect], 0.3 * mm);
                if o.kind == OpeningKind::Door {
                    // 開き勝手の三角記号
                    let (hx, tx) = if o.swing == "右" { (xb, xa) } else { (xa, xb) };
                    d.line(None, INK, [hx, z0], [tx, (z0 + z1) / 2.0], 0.15 * mm);
                    d.line(None, INK, [hx, z1], [tx, (z0 + z1) / 2.0], 0.15 * mm);
                } else {
                    d.line(None, INK, [cx, z0], [cx, z1], 0.15 * mm);
                }
                d.text(
                    INK,
                    [cx, z1 + 2.5 * mm],
                    2.6 * mm,
                    &format!("{}  {:.0}×{:.0}", o.mark, o.width * 1e3, o.height * 1e3),
                    Anchor::Center,
                );
                if z0 > y0 + 0.01 {
                    d.dim(INK, [xb, y0], [xb, z0], [1.0, 0.0], 3.0 * mm, mm);
                }
            }
            d.dim(INK, [x, y0 + h], [x + l, y0 + h], [0.0, 1.0], 6.0 * mm, mm);
            d.text(
                INK,
                [x + l / 2.0, y0 - 6.0 * mm],
                3.2 * mm,
                &format!("({})  {}面", i + 1, face),
                Anchor::Center,
            );
            x += l + 10.0 * mm;
        }
        // 高さ寸法と仕上げ表
        d.dim(INK, [-4.0 * mm, y0], [-4.0 * mm, y0 + h], [-1.0, 0.0], 4.0 * mm, mm);
        d.text(
            INK,
            [0.0, y0 - 14.0 * mm],
            2.8 * mm,
            &format!(
                "壁: PB t12.5 + ビニルクロス    床: {}    天井: {}    CH = {:.0}",
                fin.floor,
                fin.ceiling,
                h * 1000.0
            ),
            Anchor::Left,
        );
        y0 -= h + 34.0 * mm;
    }
    let title = "展開図(主要な室)".to_string();
    frame(doc, &mut d, no, &title, scale);
    Sheet {
        no: no.into(),
        title,
        scale,
        d,
    }
}

/// 表を描く(列見出し・行、列幅は mm)
fn table(d: &mut Drawing, x0: f64, y0: f64, mm: f64, cols: &[(&str, f64)], rows: &[Vec<String>], row_h: f64) -> f64 {
    let w: f64 = cols.iter().map(|c| c.1).sum::<f64>() * mm;
    let n = rows.len() + 1;
    let h = row_h * mm * n as f64;
    d.outline(
        None,
        INK,
        &[vec![[x0, y0], [x0 + w, y0], [x0 + w, y0 - h], [x0, y0 - h]]],
        0.35 * mm,
    );
    let mut x = x0;
    for (i, (t, cw)) in cols.iter().enumerate() {
        d.text(INK, [x + 1.5 * mm, y0 - row_h * mm / 2.0], 2.8 * mm, t, Anchor::Left);
        x += cw * mm;
        if i + 1 < cols.len() {
            d.line(None, INK, [x, y0], [x, y0 - h], 0.2 * mm);
        }
    }
    for (ri, r) in rows.iter().enumerate() {
        let y = y0 - row_h * mm * (ri + 1) as f64;
        d.line(
            None,
            INK,
            [x0, y],
            [x0 + w, y],
            if ri == 0 { 0.35 * mm } else { 0.12 * mm },
        );
        let mut x = x0;
        for (ci, (_, cw)) in cols.iter().enumerate() {
            d.text(
                INK,
                [x + 1.5 * mm, y - row_h * mm / 2.0],
                2.6 * mm,
                r.get(ci).map_or("", |s| s.as_str()),
                Anchor::Left,
            );
            x += cw * mm;
        }
    }
    h
}

/// 建具表: 符号ごとに種類・寸法・腰高・位置・開き勝手・仕様。図面の符号と対応する
fn schedule_sheet(doc: &Document, scale: f64, no: &str) -> Sheet {
    let mm = scale / 1000.0;
    let mut d = Drawing::default();
    let mut v: Vec<(String, OpeningDef)> = doc
        .query::<&OpeningDef>()
        .iter()
        .map(|o| (name_of(doc, o.host), o.clone()))
        .collect();
    v.sort_by_key(|a| (a.1.kind as usize, num_of(&a.1.mark)));
    let rows: Vec<Vec<String>> = v
        .iter()
        .map(|(host, o)| {
            let spec = match o.kind {
                OpeningKind::Window => "アルミ樹脂複合サッシ Low-E 複層ガラス",
                OpeningKind::Door if o.width >= 0.95 => "断熱玄関ドア(親子)",
                OpeningKind::Door => "室内ドア(フラッシュ)",
                OpeningKind::Shutter => "シャッター",
                OpeningKind::Void => "開口",
            };
            vec![
                o.mark.clone(),
                o.kind.label().into(),
                format!("{:.0}", o.width * 1e3),
                format!("{:.0}", o.height * 1e3),
                format!("{:.0}", o.sill * 1e3),
                host.clone(),
                o.swing.clone(),
                spec.into(),
            ]
        })
        .collect();
    d.text(INK, [0.0, 10.0 * mm], 5.0 * mm, "建具表", Anchor::Left);
    let cols = [
        ("符号", 16.0),
        ("種類", 16.0),
        ("幅 mm", 18.0),
        ("高さ mm", 20.0),
        ("腰高 mm", 20.0),
        ("取り付く壁", 40.0),
        ("開き", 14.0),
        ("仕様", 70.0),
    ];
    let h = table(&mut d, 0.0, 0.0, mm, &cols, &rows, 6.0);
    // 種類ごとの集計
    let (mut kinds, mut cnt): (Vec<String>, BTreeMap<String, usize>) = (Vec::new(), BTreeMap::new());
    for (_, o) in &v {
        *cnt.entry(format!("{} {:.0}×{:.0}", o.kind.label(), o.width * 1e3, o.height * 1e3))
            .or_default() += 1;
    }
    for (k, n) in cnt {
        kinds.push(format!("{k}  {n} か所"));
    }
    let mut y = -h - 10.0 * mm;
    d.text(INK, [0.0, y], 3.6 * mm, "集計(種類・寸法ごとの数量)", Anchor::Left);
    for k in kinds {
        y -= 5.0 * mm;
        d.text(INK, [2.0 * mm, y], 2.8 * mm, &k, Anchor::Left);
    }
    // 図面の符号の凡例
    d.text(
        INK,
        [200.0 * mm, -h - 10.0 * mm],
        2.8 * mm,
        "符号: D = ドア  W = 窓  SD = シャッター。平面図・立面図・展開図の符号と一致する",
        Anchor::Left,
    );
    frame(doc, &mut d, no, "建具表", scale);
    Sheet {
        no: no.into(),
        title: "建具表".into(),
        scale,
        d,
    }
}

fn num_of(mark: &str) -> u32 {
    mark.chars()
        .filter(|c| c.is_ascii_digit())
        .collect::<String>()
        .parse()
        .unwrap_or(0)
}

/// 基礎伏図: 立上りを切る高さの平面に、底盤・砕石の外形、アンカーボルト、配筋の注記
fn foundation_sheet(doc: &Document, geom: &Geom, scale: f64, no: &str) -> Sheet {
    let mm = scale / 1000.0;
    let mut v = state();
    hide(
        &mut v,
        &[
            "外壁",
            "内壁",
            "屋根",
            "床",
            "バルコニー",
            "手すり",
            "階段",
            "外構",
            "塀",
            "衛生器具",
            "空調機器",
            "給湯機器",
            "給水管",
            "給湯管",
            "排水管",
            "冷媒管",
            "ダクト",
            "配筋",
            "アンカーボルト",
        ],
    );
    hide(&mut v, &FRAME_CATS);
    hide(
        &mut v,
        &[
            "コンセント",
            "照明",
            "スイッチ",
            "分電盤",
            "地盤",
            "砕石",
            "捨てコン",
            "基礎",
        ],
    );
    // 立上りだけを切断面で出す(底盤はハッチで別に描く)
    let bf = level_z(doc, "BF");
    let mut d = daidalos_view::plan::plan(doc, geom, &state_only(doc, &["基礎"]), bf - 0.0 + 0.2 - 1.0, scale);
    drop_title(&mut d);
    let _ = v;
    // 底盤・捨てコン・砕石の外形(破線)
    for (id, s) in doc.query::<(&ElementId, &SlabDef)>().iter() {
        let c = cat(doc, *id);
        if matches!(c, "基礎" | "捨てコン" | "砕石") {
            let w = if c == "基礎" { 0.3 } else { 0.18 };
            let ring = &s.outline;
            for i in 0..ring.len() {
                d.dashed(
                    None,
                    if c == "基礎" { BLUE } else { GRAY },
                    ring[i],
                    ring[(i + 1) % ring.len()],
                    w * mm,
                );
            }
            let top = ring
                .iter()
                .cloned()
                .fold([f64::MIN; 2], |a, p| [a[0].max(p[0]), a[1].max(p[1])]);
            let n = match c {
                "基礎" => "ベタ基礎 底盤 t150",
                "捨てコン" => "捨てコン t50",
                _ => "砕石 t100",
            };
            let k = match c {
                "基礎" => 0.0,
                "捨てコン" => 1.0,
                _ => 2.0,
            };
            d.text(
                if c == "基礎" { BLUE } else { GRAY },
                [top[0] + 3.0 * mm, top[1] - 4.0 * mm - k * 4.0 * mm],
                2.6 * mm,
                n,
                Anchor::Left,
            );
        }
    }
    // アンカーボルト
    for (id, set) in doc.query::<(&ElementId, &daidalos_rebar::RebarSet)>().iter() {
        let _ = id;
        for g in &set.groups {
            if g.label.starts_with("アンカー") {
                for l in g.bars.iter().filter(|l| l.len() >= 2) {
                    d.circle(None, ORANGE, [l[0][0], l[0][1]], 1.2 * mm, 0.2 * mm);
                    d.line(
                        None,
                        ORANGE,
                        [l[0][0] - 1.2 * mm, l[0][1]],
                        [l[0][0] + 1.2 * mm, l[0][1]],
                        0.15 * mm,
                    );
                    d.line(
                        None,
                        ORANGE,
                        [l[0][0], l[0][1] - 1.2 * mm],
                        [l[0][0], l[0][1] + 1.2 * mm],
                        0.15 * mm,
                    );
                }
            }
        }
    }
    // 外周の寸法(通り芯)
    let gs = grids(doc);
    let (mut xs, mut ys) = (Vec::new(), Vec::new());
    for (_, g) in &gs {
        if g.start[0] == g.end[0] {
            xs.push(g.start[0]);
        } else {
            ys.push(g.start[1]);
        }
    }
    xs.sort_by(f64::total_cmp);
    ys.sort_by(f64::total_cmp);
    if let (Some(&ya), Some(&xb)) = (ys.first(), xs.last()) {
        for w in xs.windows(2) {
            d.dim(INK, [w[0], ya - 1.0], [w[1], ya - 1.0], [0.0, -1.0], 8.0 * mm, mm);
        }
        for w in ys.windows(2) {
            d.dim(INK, [xb + 1.0, w[0]], [xb + 1.0, w[1]], [1.0, 0.0], 8.0 * mm, mm);
        }
    }
    let (_, hi) = d.bounds();
    let x = hi[0] + 14.0 * mm;
    let mut y = hi[1];
    d.text(INK, [x, y], 3.6 * mm, "配筋・基礎の注記", Anchor::Left);
    for t in [
        "ベタ基礎: 底盤 t150、ベース筋 D13@200 ダブル(上端・下端、縦横)",
        "立上り: 幅 150、主筋 D13(上端・下端 各 2 本)、あばら筋 D10@300",
        "縦筋 D13@600(底盤へ定着、先端 L 形 250 mm)",
        "かぶり: 底盤の下面・側面 60 mm、立上り 40 mm",
        "アンカーボルト M12 L=350: 両端 300 mm 以内・間隔 2.0 m 以下、土台継手・柱脚の近く",
        "コンクリート Fc24、SD295A、地業: 砕石 t100 + 捨てコン t50 + 防湿シート",
        "設備スリーブ: 排水 φ100/φ75(基礎貫通部は補強筋 D10 を 2 本)",
    ] {
        y -= 5.5 * mm;
        d.text(INK, [x, y], 2.7 * mm, t, Anchor::Left);
    }
    let (lo, _) = d.bounds();
    d.text(INK, [lo[0], lo[1] - 22.0 * mm], 5.0 * mm, "基礎伏図", Anchor::Left);
    d.text(
        INK,
        [lo[0], lo[1] - 27.0 * mm],
        3.0 * mm,
        &format!("S = 1 : {scale}"),
        Anchor::Left,
    );
    frame(doc, &mut d, no, "基礎伏図", scale);
    Sheet {
        no: no.into(),
        title: "基礎伏図".into(),
        scale,
        d,
    }
}

/// `keep` 以外のカテゴリを隠した表示状態
fn state_only(doc: &Document, keep: &[&str]) -> ViewState {
    let mut v = state();
    let mut cats: Vec<String> = doc.query::<&Category>().iter().map(|c| c.0.clone()).collect();
    cats.sort();
    cats.dedup();
    for c in cats {
        if !keep.contains(&c.as_str()) && c != "通り芯" {
            v.toggle_category(&c);
        }
    }
    v
}

/// 軸組図: 通り芯の面にある柱・梁・桁・垂木を、断面寸法の輪郭で描く。部材の符号と寸法、高さ寸法つき
fn frame_sheet(doc: &Document, gname: &str, scale: f64, no: &str) -> Option<Sheet> {
    let mm = scale / 1000.0;
    let (_, g) = grids(doc).into_iter().find(|(n, _)| n == gname)?;
    let along_x = g.start[1] == g.end[1];
    let c0 = if along_x { g.start[1] } else { g.start[0] };
    let sx = |p: [f64; 3]| if along_x { p[0] } else { p[1] };
    let on = |p: [f64; 3]| ((if along_x { p[1] } else { p[0] }) - c0).abs() < 0.06;
    let mut d = Drawing::default();
    let mut tags: BTreeMap<String, usize> = BTreeMap::new();
    let (mut xlo, mut xhi, mut zhi) = (f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    let mut items: Vec<(ElementId, Kind, Line, String)> = doc
        .query::<(&ElementId, &Kind, &Line)>()
        .iter()
        .filter(|(_, k, l)| matches!(k, Kind::Column | Kind::Beam) && on(l.start) && on(l.end))
        .map(|(i, k, l)| {
            (
                *i,
                *k,
                *l,
                doc.get_inherited::<Section>(*i)
                    .map(|s| s.0.clone())
                    .unwrap_or_default(),
            )
        })
        .collect();
    items.sort_by_key(|x| x.0);
    for (id, k, l, sec) in &items {
        let dims: Vec<f64> = sec.split_once('-').map_or(vec![], |(_, v)| {
            v.split(['×', 'x']).filter_map(|t| t.parse::<f64>().ok()).collect()
        });
        let (w, h) = (
            dims.first().copied().unwrap_or(105.0) / 1e3,
            dims.get(1).copied().unwrap_or(105.0) / 1e3,
        );
        let (a, b) = ([sx(l.start), l.start[2]], [sx(l.end), l.end[2]]);
        let ring = if *k == Kind::Column {
            let x = a[0];
            let (z0, z1) = (a[1].min(b[1]), a[1].max(b[1]));
            vec![
                [x - w / 2.0, z0],
                [x + w / 2.0, z0],
                [x + w / 2.0, z1],
                [x - w / 2.0, z1],
            ]
        } else {
            // 梁の見えがかりは、面内のせい(縦)方向。傾いた部材は法線方向にずらす
            let (dx, dz) = (b[0] - a[0], b[1] - a[1]);
            let ln = dx.hypot(dz).max(1e-9);
            let n = [-dz / ln * h / 2.0, dx / ln * h / 2.0];
            vec![
                [a[0] + n[0], a[1] + n[1]],
                [b[0] + n[0], b[1] + n[1]],
                [b[0] - n[0], b[1] - n[1]],
                [a[0] - n[0], a[1] - n[1]],
            ]
        };
        for p in &ring {
            xlo = xlo.min(p[0]);
            xhi = xhi.max(p[0]);
            zhi = zhi.max(p[1]);
        }
        let col = match cat(doc, *id) {
            "通し柱" | "管柱" | "小屋束" => [0.9, 0.82, 0.68, 1.0],
            "垂木" => [0.95, 0.9, 0.78, 1.0],
            _ => [0.85, 0.72, 0.52, 1.0],
        };
        d.fill(Some(*id), col, vec![ring.clone()]);
        d.outline(Some(*id), INK, &[ring], 0.2 * mm);
        *tags.entry(format!("{}  {}", cat(doc, *id), sec)).or_default() += 1;
    }
    if items.is_empty() {
        return None;
    }
    let gl = level_z(doc, "GL");
    let (xa, xb) = (xlo - 1.0, xhi + 1.0);
    d.line(None, INK, [xa, gl], [xb, gl], 0.7 * mm);
    // 基礎・壁のシルエット(外壁)
    for (id, w) in doc.query::<(&ElementId, &WallDef)>().iter() {
        let on_p = |p: P| ((if along_x { p[1] } else { p[0] }) - c0).abs() < 0.06;
        if on_p(w.start) && on_p(w.end) {
            let (a, b) = (sx([w.start[0], w.start[1], 0.0]), sx([w.end[0], w.end[1], 0.0]));
            let ring = vec![
                [a.min(b), w.base],
                [a.max(b), w.base],
                [a.max(b), w.base + w.height],
                [a.min(b), w.base + w.height],
            ];
            if cat(doc, *id) == "基礎" {
                d.fill(None, [0.8, 0.8, 0.78, 1.0], vec![ring.clone()]);
                d.outline(None, INK, &[ring], 0.25 * mm);
            } else {
                d.dashed(
                    None,
                    GRAY,
                    [a.min(b), w.base + w.height],
                    [a.max(b), w.base + w.height],
                    0.12 * mm,
                );
            }
        }
    }
    let lv = levels(doc);
    let marks: Vec<(String, f64)> = lv.iter().filter(|l| l.1 >= gl).cloned().collect();
    level_marks(&mut d, doc, xa, xb, mm, &marks);
    let mut zs: Vec<f64> = marks.iter().map(|m| m.1).collect();
    zs.push(zhi);
    zs.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
    height_dims(&mut d, &zs, xa - 3.0 * mm, true, mm, 8.0 * mm);
    // 通り芯(直交する通り芯)
    let gs: Vec<(String, GridLine)> = grids(doc)
        .into_iter()
        .filter(|(_, g)| {
            if along_x {
                g.start[0] == g.end[0]
            } else {
                g.start[1] == g.end[1]
            }
        })
        .collect();
    let top = zhi + 10.0 * mm;
    let mut xsv = Vec::new();
    for (n, gl_) in &gs {
        let x = if along_x { gl_.start[0] } else { gl_.start[1] };
        d.dashed(None, GRAY, [x, gl - 3.0 * mm], [x, top], 0.12 * mm);
        bubble(&mut d, [x, top + 5.0 * mm], n, mm);
        xsv.push(x);
    }
    xsv.sort_by(f64::total_cmp);
    for w in xsv.windows(2) {
        d.dim(
            INK,
            [w[0], gl - 3.0 * mm],
            [w[1], gl - 3.0 * mm],
            [0.0, -1.0],
            8.0 * mm,
            mm,
        );
    }
    // 部材表
    let x = xb + 40.0 * mm;
    let mut y = zhi;
    d.text(INK, [x, y], 3.6 * mm, "部材リスト", Anchor::Left);
    for (k, n) in tags {
        y -= 5.0 * mm;
        d.text(INK, [x, y], 2.7 * mm, &format!("{k}  × {n}"), Anchor::Left);
    }
    let title = format!("{gname} 通り 軸組図");
    d.text(INK, [xa, gl - 20.0 * mm], 5.0 * mm, &title, Anchor::Left);
    d.text(
        INK,
        [xa, gl - 25.0 * mm],
        3.0 * mm,
        &format!("S = 1 : {scale}"),
        Anchor::Left,
    );
    frame(doc, &mut d, no, &title, scale);
    Some(Sheet {
        no: no.into(),
        title,
        scale,
        d,
    })
}

fn cat_color(c: &str) -> [f32; 4] {
    match c {
        "給水管" => BLUE,
        "給湯管" => RED,
        "排水管" => [0.35, 0.35, 0.4, 1.0],
        "冷媒管" => PURPLE,
        "ダクト" => GREEN,
        _ => INK,
    }
}

/// 文字の置き場所の重なりを避ける。すでに置いた文字と重なるなら上下にずらし、置き場がなければ `false`(置かない)
fn place_text(
    d: &mut Drawing,
    placed: &mut Vec<([f64; 2], [f64; 2])>,
    color: [f32; 4],
    at: [f64; 2],
    size: f64,
    text: &str,
    anchor: Anchor,
    must: bool,
) -> bool {
    let w: f64 = text.chars().map(|c| if c.is_ascii() { 0.55 } else { 1.0 }).sum::<f64>() * size;
    let x0 = match anchor {
        Anchor::Left => at[0],
        _ => at[0] - w / 2.0,
    };
    let hit = |y: f64, placed: &[([f64; 2], [f64; 2])]| {
        placed
            .iter()
            .any(|(lo, hi)| x0 < hi[0] && x0 + w > lo[0] && y - 0.2 * size < hi[1] && y + size > lo[1])
    };
    for k in [0.0, 1.0, -1.0, 2.0, -2.0, 3.0, -3.0] {
        let y = at[1] + k * 1.2 * size;
        if !hit(y, placed) {
            placed.push(([x0, y - 0.2 * size], [x0 + w, y + size]));
            d.text(color, [at[0], y], size, text, anchor);
            return true;
        }
    }
    if must {
        d.text(color, at, size, text, anchor);
    }
    must
}

/// 設備図(給排水・空調換気): 平面図の上に、配管・ダクト・器具を系統の色で重ねる
fn mep_sheet(
    doc: &Document,
    geom: &Geom,
    elevation: f64,
    zrange: (f64, f64),
    electrical: bool,
    scale: f64,
    no: &str,
    title: &str,
) -> Sheet {
    let mm = scale / 1000.0;
    let mut v = state();
    hide(&mut v, &MEP_CATS);
    hide(&mut v, &FRAME_CATS);
    let mut d = daidalos_view::plan::plan(doc, geom, &v, elevation, scale);
    drop_title(&mut d);
    let (under, over) = daidalos_arch::plan_items(doc, scale, elevation);
    d.items.splice(0..0, under);
    d.items.extend(over);
    let in_range = |z: f64| z >= zrange.0 && z < zrange.1;
    let mut legend: BTreeMap<String, [f32; 4]> = BTreeMap::new();
    // 室名などすでにある文字の場所を除ける
    let mut placed: Vec<([f64; 2], [f64; 2])> = d
        .items
        .iter()
        .filter_map(|i| match &i.shape {
            daidalos_view::Shape::Text {
                at, size, text, anchor, ..
            } => {
                let w: f64 = text.chars().map(|c| if c.is_ascii() { 0.55 } else { 1.0 }).sum::<f64>() * size;
                let x0 = if *anchor == Anchor::Left {
                    at[0]
                } else {
                    at[0] - w / 2.0
                };
                Some(([x0, at[1] - 0.2 * size], [x0 + w, at[1] + size]))
            }
            _ => None,
        })
        .collect();
    if !electrical {
        // 器具・給排気口の名前を先に置く(配管の注記より優先する)。配管の注記は重なるなら省く
        let mut notes: Vec<([f32; 4], [f64; 2], String)> = Vec::new();
        // 配管・ダクト
        for (id, k, l) in doc.query::<(&ElementId, &Kind, &Line)>().iter() {
            if !matches!(k, Kind::Pipe | Kind::Duct) || !in_range((l.start[2] + l.end[2]) / 2.0) {
                continue;
            }
            let c = cat(doc, *id);
            let col = cat_color(c);
            let dia = doc.get::<Diameter>(*id).map_or(0.05, |d| d.0);
            let (a, b) = ([l.start[0], l.start[1]], [l.end[0], l.end[1]]);
            let len = (a[0] - b[0]).hypot(a[1] - b[1]);
            let w = (dia * 1000.0 * 0.01).clamp(0.3, 1.2) * mm;
            if len < 0.05 {
                // 立管・立上り: 丸
                d.circle(Some(*id), col, a, 2.0 * mm, 0.3 * mm);
                d.circle(Some(*id), col, a, 0.7 * mm, 0.3 * mm);
            } else if *k == Kind::Pipe && c == "排水管" {
                d.dashed(Some(*id), col, a, b, w);
            } else {
                d.line(Some(*id), col, a, b, w);
            }
            if len >= 0.8 {
                let sys = doc.get::<System>(*id).map_or("", |s| s.0.as_str());
                let mid = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0 + 2.5 * mm];
                notes.push((col, mid, format!("{sys} φ{:.0}", dia * 1000.0)));
            }
            legend.insert(c.to_string(), col);
        }
        // 器具・機器
        for (id, g) in doc.query::<(&ElementId, &Geometry)>().iter() {
            let c = cat(doc, *id);
            if !matches!(c, "衛生器具" | "空調機器" | "給湯機器")
                || !in_range(g.bounds.min[2] + 0.01) && !in_range(g.bounds.max[2] - 0.01)
            {
                continue;
            }
            let b = g.bounds;
            let ring = vec![
                [b.min[0], b.min[1]],
                [b.max[0], b.min[1]],
                [b.max[0], b.max[1]],
                [b.min[0], b.max[1]],
            ];
            d.fill(Some(*id), [0.93, 0.95, 0.98, 1.0], vec![ring.clone()]);
            d.outline(Some(*id), BLUE, &[ring], 0.3 * mm);
            place_text(
                &mut d,
                &mut placed,
                BLUE,
                [(b.min[0] + b.max[0]) / 2.0, (b.min[1] + b.max[1]) / 2.0],
                2.4 * mm,
                &name_of(doc, *id),
                Anchor::Center,
                true,
            );
        }
        // 給気口・排気口・換気ファン
        for t in doc.query::<(&ElementId, &daidalos_mep::Terminal)>().iter() {
            let (id, t) = t;
            if !in_range(t.at[2]) {
                continue;
            }
            let c = [t.at[0], t.at[1]];
            d.circle(Some(*id), GREEN, c, 3.0 * mm, 0.3 * mm);
            d.line(
                None,
                GREEN,
                [c[0] - 2.1 * mm, c[1] - 2.1 * mm],
                [c[0] + 2.1 * mm, c[1] + 2.1 * mm],
                0.2 * mm,
            );
            d.line(
                None,
                GREEN,
                [c[0] - 2.1 * mm, c[1] + 2.1 * mm],
                [c[0] + 2.1 * mm, c[1] - 2.1 * mm],
                0.2 * mm,
            );
            place_text(
                &mut d,
                &mut placed,
                GREEN,
                [c[0], c[1] - 5.0 * mm],
                2.2 * mm,
                &format!("{}  {:.0} m³/h", name_of(doc, *id), t.flow),
                Anchor::Center,
                true,
            );
        }
        for (col, at, t) in notes {
            place_text(&mut d, &mut placed, col, at, 2.2 * mm, &t, Anchor::Center, false);
        }
    } else {
        // 電気: 照明・コンセント・スイッチ・分電盤を記号で
        for (id, g) in doc.query::<(&ElementId, &Geometry)>().iter() {
            let c = cat(doc, *id);
            if !matches!(c, "照明" | "コンセント" | "スイッチ" | "分電盤") {
                continue;
            }
            let z = (g.bounds.min[2] + g.bounds.max[2]) / 2.0;
            if z < elevation - 0.01 || z > elevation + 3.0 {
                continue;
            }
            let p = [
                (g.bounds.min[0] + g.bounds.max[0]) / 2.0,
                (g.bounds.min[1] + g.bounds.max[1]) / 2.0,
            ];
            let circuit = doc.get::<System>(*id).map_or("", |s| s.0.trim_start_matches("電気 "));
            match c {
                "照明" => {
                    d.circle(Some(*id), AMB, p, 3.0 * mm, 0.3 * mm);
                    d.line(None, AMB, [p[0] - 3.0 * mm, p[1]], [p[0] + 3.0 * mm, p[1]], 0.2 * mm);
                    d.line(None, AMB, [p[0], p[1] - 3.0 * mm], [p[0], p[1] + 3.0 * mm], 0.2 * mm);
                }
                "コンセント" => {
                    d.circle(Some(*id), RED, p, 2.0 * mm, 0.3 * mm);
                    d.line(
                        None,
                        RED,
                        [p[0] - 1.0 * mm, p[1] + 0.8 * mm],
                        [p[0] - 1.0 * mm, p[1] - 0.8 * mm],
                        0.25 * mm,
                    );
                    d.line(
                        None,
                        RED,
                        [p[0] + 1.0 * mm, p[1] + 0.8 * mm],
                        [p[0] + 1.0 * mm, p[1] - 0.8 * mm],
                        0.25 * mm,
                    );
                }
                "スイッチ" => {
                    d.circle(Some(*id), INK, p, 1.2 * mm, 0.4 * mm);
                    d.text(INK, [p[0] + 3.0 * mm, p[1] + 1.5 * mm], 2.0 * mm, "S", Anchor::Center);
                }
                _ => {
                    d.fill(
                        Some(*id),
                        [0.85, 0.88, 0.92, 1.0],
                        vec![vec![
                            [p[0] - 0.2, p[1] - 0.06],
                            [p[0] + 0.2, p[1] - 0.06],
                            [p[0] + 0.2, p[1] + 0.06],
                            [p[0] - 0.2, p[1] + 0.06],
                        ]],
                    );
                    d.text(INK, [p[0], p[1] - 6.0 * mm], 3.0 * mm, "分電盤 DB-1", Anchor::Center);
                }
            }
            if c != "分電盤" && c != "スイッチ" {
                d.text(GRAY, [p[0], p[1] - 4.0 * mm], 1.9 * mm, circuit, Anchor::Center);
            }
        }
        legend.insert("照明".into(), AMB);
        legend.insert("コンセント".into(), RED);
    }
    // 凡例
    let (lo, hi) = d.bounds();
    let x = hi[0] + 14.0 * mm;
    let mut y = hi[1];
    d.text(INK, [x, y], 3.6 * mm, "凡例", Anchor::Left);
    for (c, col) in legend {
        y -= 6.0 * mm;
        d.line(None, col, [x, y], [x + 12.0 * mm, y], 0.8 * mm);
        d.text(INK, [x + 15.0 * mm, y], 2.8 * mm, &c, Anchor::Left);
    }
    if electrical {
        for t in [
            "○+(十字) 照明器具",
            "(二重線の円) コンセント",
            "● S スイッチ",
            "回路名: L = 照明、C = コンセント、AC = エアコン専用、IH・HP = 専用回路",
            "電線: VVF 1.6/2.0/2.6、天井・壁内配線。引込: 単相 3 線 100/200 V",
        ] {
            y -= 5.0 * mm;
            d.text(INK, [x, y], 2.6 * mm, t, Anchor::Left);
        }
    } else {
        for t in [
            "給水 = 青実線、給湯 = 赤実線、排水 = 灰色破線、冷媒 = 紫",
            "ダクト = 緑(φ150 給気、φ100 排気)、○× = 給排気口",
            "配管の高さ: 1 階は床下(GL-… 基礎内)、2 階は 2 階床下の天井内",
        ] {
            y -= 5.0 * mm;
            d.text(INK, [x, y], 2.6 * mm, t, Anchor::Left);
        }
    }
    d.text(INK, [lo[0], lo[1] - 22.0 * mm], 5.0 * mm, title, Anchor::Left);
    d.text(
        INK,
        [lo[0], lo[1] - 27.0 * mm],
        3.0 * mm,
        &format!("S = 1 : {scale}"),
        Anchor::Left,
    );
    frame(doc, &mut d, no, title, scale);
    Sheet {
        no: no.into(),
        title: title.into(),
        scale,
        d,
    }
}

const AMB: [f32; 4] = [0.8, 0.55, 0.05, 1.0];

/// 図面リスト
fn index_sheet(doc: &Document, sheets: &[Sheet], scale: f64) -> Sheet {
    let mm = scale / 1000.0;
    let mut d = Drawing::default();
    d.text(INK, [0.0, 10.0 * mm], 5.0 * mm, "図面リスト", Anchor::Left);
    let rows: Vec<Vec<String>> = sheets
        .iter()
        .map(|s| vec![s.no.clone(), s.title.clone(), format!("1 : {}", s.scale)])
        .collect();
    table(
        &mut d,
        0.0,
        0.0,
        mm,
        &[("図面番号", 24.0), ("図面名", 120.0), ("縮尺", 20.0)],
        &rows,
        6.0,
    );
    frame(doc, &mut d, "A-00", "図面リスト", scale);
    Sheet {
        no: "A-00".into(),
        title: "図面リスト".into(),
        scale,
        d,
    }
}

/// 図面一式を作る
pub fn all(doc: &Document, geom: &Geom, scale: f64) -> Vec<Sheet> {
    let z1 = level_z(doc, "1FL");
    let z2 = level_z(doc, "2FL");
    let notes = [
        "壁量・柱: 木造在来軸組。柱 105 角(通し柱 120 角)@1,820 以下",
        "外壁: 窯業系サイディング t16 + 通気層 + 構造用合板 t9 + GW100 + PB t12.5",
        "床: フローリング t12 他(室ごとの仕上げは各室の仕上げ表による)",
        "天井高 CH = 2,400(1・2 階とも)、階段 蹴上 223 以下・踏面 210 以上",
        "寸法は通り芯から(mm)。寸法の単位は mm、高さは FL からの mm",
    ];
    // 平面・基礎・設備の図は 1 : 50(指定の縮尺の半分)、立面・断面・軸組は指定の縮尺
    let s50 = (scale / 2.0).round().max(10.0);
    let mut v = vec![
        plan_sheet(doc, geom, z1, s50, "A-01", &notes),
        plan_sheet(doc, geom, z2, s50, "A-02", &notes),
    ];
    for (i, dir) in ["S", "N", "E", "W"].iter().enumerate() {
        v.push(elevation_sheet(doc, geom, dir, scale, &format!("A-{:02}", 3 + i)));
    }
    v.push(section_sheet(
        doc,
        geom,
        [1.82, -3.0],
        [1.82, 8.5],
        scale,
        "A-07",
        "断面図 A-A'",
        false,
    ));
    v.push(section_sheet(
        doc,
        geom,
        [-1.5, 2.73],
        [11.0, 2.73],
        scale,
        "A-08",
        "断面図 B-B'",
        false,
    ));
    v.push(section_sheet(
        doc,
        geom,
        [1.8, -2.2],
        [1.8, 3.6],
        30.0,
        "A-09",
        "矩計図(南面 バルコニー・掃出し窓)",
        true,
    ));
    v.push(development_sheet(doc, &["LDK", "主寝室"], 50.0, "A-10"));
    v.push(schedule_sheet(doc, 50.0, "A-11"));
    v.push(foundation_sheet(doc, geom, s50, "S-01"));
    for (i, g) in ["Y1", "Y3", "X1"].iter().enumerate() {
        if let Some(s) = frame_sheet(doc, g, scale, &format!("S-{:02}", 2 + i)) {
            v.push(s);
        }
    }
    v.push(mep_sheet(
        doc,
        geom,
        z1,
        (-1.0, 2.7),
        false,
        s50,
        "M-01",
        "1階 給排水・空調換気設備図",
    ));
    v.push(mep_sheet(
        doc,
        geom,
        z2,
        (2.7, 6.0),
        false,
        s50,
        "M-02",
        "2階 給排水・空調換気設備図",
    ));
    v.push(mep_sheet(
        doc,
        geom,
        z1,
        (-1.0, 2.7),
        true,
        s50,
        "E-01",
        "1階 電気設備図",
    ));
    v.push(mep_sheet(
        doc,
        geom,
        z2,
        (2.7, 6.0),
        true,
        s50,
        "E-02",
        "2階 電気設備図",
    ));
    let idx = index_sheet(doc, &v, scale);
    v.insert(0, idx);
    v
}

/// 図面一式を SVG・DXF・PDF で `dir` に書く。書いたファイルの数を返す
pub fn write_all(
    doc: &Document,
    geom: &Geom,
    scale: f64,
    dir: &Path,
    formats: &[&str],
) -> Result<(usize, Vec<String>), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let sheets = all(doc, geom, scale);
    let mut n = 0;
    for s in &sheets {
        let stem = s.no.to_string();
        for f in formats {
            let path = dir.join(format!("{stem}.{f}"));
            let bytes: Vec<u8> = match *f {
                "svg" => s.d.to_svg(1000.0 / s.scale * 1000.0).into_bytes(),
                "dxf" => daidalos_io::dxf::drawing_to_dxf(&s.d, doc, s.scale).into_bytes(),
                "pdf" => daidalos_view::pdf::sheet(&s.d.items, &format!("{} {}", s.no, s.title)),
                _ => continue,
            };
            std::fs::write(&path, bytes).map_err(|e| format!("{}: {e}", path.display()))?;
            n += 1;
        }
    }
    Ok((n, sheets.iter().map(|s| format!("{} {}", s.no, s.title)).collect()))
}

/// `io.drawings` の実装(`daidalos_io::SheetSet`)。アプリが `core.io` に渡す
pub struct Sheets;

impl daidalos_io::SheetSet for Sheets {
    fn write_all(
        &self,
        doc: &Document,
        geom: &Geom,
        scale: f64,
        dir: &Path,
        formats: &[&str],
    ) -> Result<(usize, Vec<String>), String> {
        write_all(doc, geom, scale, dir, formats)
    }
}
