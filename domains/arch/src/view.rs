//! 意匠の表示: 建具表、平面図への重ね描き(室・建具の記号)、断面図、パネルの内容。

use daidalos_core::components::Name;
use daidalos_core::{Document, ElementId};
use daidalos_geom::Geom;
use daidalos_geom::section::{Cut, Section};
use daidalos_view::{Anchor, Drawing, Item};
use serde_json::{Value, json};

use crate::model::*;

type P = [f64; 2];

/// 室の一覧(ID 順): 要素・名前・面積・周長・天井高
pub fn rooms(doc: &Document) -> Vec<(ElementId, String, f64, f64, f64)> {
    let mut v: Vec<_> = doc
        .query::<(&ElementId, &Name, &RoomDef)>()
        .iter()
        .map(|(i, n, r)| {
            (
                *i,
                n.0.clone(),
                signed_area(&r.boundary).abs(),
                perimeter(&r.boundary),
                r.ceiling_h,
            )
        })
        .collect();
    v.sort_by_key(|r| r.0);
    v
}

/// 建具表: (列見出し, 行)。種類・寸法ごとにまとめ、符号と数量を出す。壁を編集するとドキュメントから毎回作り直す
pub fn schedule_table(doc: &Document) -> (Vec<String>, Vec<Vec<String>>) {
    let mut v: Vec<(usize, i64, i64, String)> = doc
        .query::<&OpeningDef>()
        .iter()
        .map(|o| {
            (
                o.kind as usize,
                (o.width * 1e3).round() as i64,
                (o.height * 1e3).round() as i64,
                o.mark.clone(),
            )
        })
        .collect();
    v.sort();
    let kinds = [
        OpeningKind::Door,
        OpeningKind::Window,
        OpeningKind::Shutter,
        OpeningKind::Void,
    ];
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut i = 0;
    while i < v.len() {
        let j = v[i..]
            .iter()
            .position(|x| x.0 != v[i].0 || x.1 != v[i].1 || x.2 != v[i].2)
            .map_or(v.len(), |p| i + p);
        let marks: Vec<&str> = v[i..j].iter().map(|x| x.3.as_str()).collect();
        rows.push(vec![
            marks.join(","),
            kinds[v[i].0].label().to_string(),
            format!("{}×{}", v[i].1, v[i].2),
            (j - i).to_string(),
        ]);
        i = j;
    }
    (["符号", "種類", "寸法 mm", "数量"].map(String::from).to_vec(), rows)
}

/// 建具表の行ごとの建具の要素 ID(`schedule_table` と同じ並び)
pub fn schedule_ids(doc: &Document) -> Vec<Vec<u64>> {
    let mut v: Vec<(usize, i64, i64, String, u64)> = doc
        .query::<(&ElementId, &OpeningDef)>()
        .iter()
        .map(|(i, o)| {
            (
                o.kind as usize,
                (o.width * 1e3).round() as i64,
                (o.height * 1e3).round() as i64,
                o.mark.clone(),
                i.0,
            )
        })
        .collect();
    v.sort();
    let mut rows: Vec<Vec<u64>> = Vec::new();
    let mut last: Option<(usize, i64, i64)> = None;
    for x in v {
        if last == Some((x.0, x.1, x.2)) {
            rows.last_mut().expect("直前の行").push(x.4);
        } else {
            rows.push(vec![x.4]);
            last = Some((x.0, x.1, x.2));
        }
    }
    rows
}

/// 画面の配色が差し替えるので、`daidalos_view::plan::INK`(0x1d2126)と完全に同じ値にする
const INK: [f32; 4] = [29.0 / 255.0, 33.0 / 255.0, 38.0 / 255.0, 1.0];
const ROOM: [f32; 4] = [0.62, 0.78, 0.95, 0.35];

/// 平面図に重ねる項目。室(塗り・名前・面積)を壁の下に、建具の記号(ドアの開き・符号)を壁の上に置く。`scale` は縮尺の分母
/// 要素が `elevation` のレベルに載っているか(レベルのない要素はどの階にも出す)
fn on_level(doc: &Document, id: ElementId, elevation: f64) -> bool {
    doc.get::<daidalos_core::components::Level>(id)
        .and_then(|l| doc.get::<daidalos_core::components::Elevation>(l.0))
        .is_none_or(|e| (e.0 - elevation).abs() < 1e-6)
}

/// 永続寸法の描画(寸法線・補助線・止め記号・値・ロックの錠・EQ)
fn dim_items(over: &mut Drawing, doc: &Document, id: ElementId, d: &crate::dim::DimDef, mm: f64) {
    const BLUE: [f32; 4] = [0.05, 0.3, 0.65, 1.0];
    let p = d.points(doc);
    if p.len() < 2 {
        return;
    }
    let (w, tick) = (0.15 * mm, 1.2 * mm);
    let txt = d.text(d.measure(&p));
    let (a, b) = (p[0], p[1]);
    let mid = match d.kind.as_str() {
        "radius" => {
            over.line(Some(id), BLUE, a, b, w);
            [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]
        }
        "angle" if p.len() >= 3 => {
            let (c, u, v) = (a, p[1], p[2]);
            let (a0, a1) = ((u[1] - c[1]).atan2(u[0] - c[0]), (v[1] - c[1]).atan2(v[0] - c[0]));
            let mut da = a1 - a0;
            while da > std::f64::consts::PI {
                da -= std::f64::consts::TAU;
            }
            while da < -std::f64::consts::PI {
                da += std::f64::consts::TAU;
            }
            let r = d.offset.max(0.3);
            let at = |t: f64| [c[0] + r * (a0 + da * t).cos(), c[1] + r * (a0 + da * t).sin()];
            for i in 0..16 {
                over.line(Some(id), BLUE, at(i as f64 / 16.0), at((i + 1) as f64 / 16.0), w);
            }
            over.line(Some(id), BLUE, c, u, w * 0.6);
            over.line(Some(id), BLUE, c, v, w * 0.6);
            at(0.5)
        }
        _ => {
            let (a, b) = if d.kind == "linear" {
                if (b[0] - a[0]).abs() >= (b[1] - a[1]).abs() {
                    (a, [b[0], a[1]])
                } else {
                    (a, [a[0], b[1]])
                }
            } else {
                (a, b)
            };
            let l = (b[0] - a[0]).hypot(b[1] - a[1]).max(1e-9);
            let n = [-(b[1] - a[1]) / l, (b[0] - a[0]) / l];
            let at = |q: P, k: f64| [q[0] + n[0] * k, q[1] + n[1] * k];
            let o = d.offset;
            let e = o + o.signum() * mm;
            over.line(Some(id), BLUE, at(a, 0.3 * o.signum()), at(a, e), w);
            over.line(Some(id), BLUE, at(b, 0.3 * o.signum()), at(b, e), w);
            over.line(Some(id), BLUE, at(a, o), at(b, o), w);
            let u = [(b[0] - a[0]) / l, (b[1] - a[1]) / l];
            let mut ticks = vec![at(a, o), at(b, o)];
            if d.kind == "aligned" && p.len() == 3 {
                let t = (p[1][0] - a[0]) * u[0] + (p[1][1] - a[1]) * u[1];
                ticks.push(at([a[0] + u[0] * t, a[1] + u[1] * t], o));
            }
            for q in ticks {
                let t = [(u[0] + u[1]) * tick / 2.0, (u[1] - u[0]) * tick / 2.0];
                over.line(
                    Some(id),
                    BLUE,
                    [q[0] - t[0], q[1] - t[1]],
                    [q[0] + t[0], q[1] + t[1]],
                    2.0 * w,
                );
            }
            at([(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0], o + o.signum() * 1.6 * mm)
        }
    };
    over.text(BLUE, mid, 2.5 * mm, &txt, Anchor::Center);
    if d.lock {
        // 錠: 本体の箱と、つる
        let c = [mid[0] + 4.0 * mm, mid[1]];
        let (hw, hh) = (0.9 * mm, 0.7 * mm);
        let r = [
            [c[0] - hw, c[1] - hh],
            [c[0] + hw, c[1] - hh],
            [c[0] + hw, c[1] + hh],
            [c[0] - hw, c[1] + hh],
        ];
        for i in 0..4 {
            over.line(Some(id), BLUE, r[i], r[(i + 1) % 4], w);
        }
        over.line(
            Some(id),
            BLUE,
            [c[0] - 0.5 * mm, c[1] + hh],
            [c[0] - 0.5 * mm, c[1] + 1.6 * mm],
            w,
        );
        over.line(
            Some(id),
            BLUE,
            [c[0] + 0.5 * mm, c[1] + hh],
            [c[0] + 0.5 * mm, c[1] + 1.6 * mm],
            w,
        );
        over.line(
            Some(id),
            BLUE,
            [c[0] - 0.5 * mm, c[1] + 1.6 * mm],
            [c[0] + 0.5 * mm, c[1] + 1.6 * mm],
            w,
        );
    }
}

pub fn plan_items(doc: &Document, scale: f64, elevation: f64) -> (Vec<Item>, Vec<Item>) {
    let mm = scale / 1000.0;
    let (mut under, mut over) = (Drawing::default(), Drawing::default());
    for (id, name, area, _, _) in rooms(doc).into_iter().filter(|r| on_level(doc, r.0, elevation)) {
        let Some(r) = doc.get::<RoomDef>(id) else { continue };
        under.fill(Some(id), ROOM, vec![r.boundary.clone()]);
        let n = r.boundary.len() as f64;
        let c = [
            r.boundary.iter().map(|p| p[0]).sum::<f64>() / n,
            r.boundary.iter().map(|p| p[1]).sum::<f64>() / n,
        ];
        over.text(INK, [c[0], c[1] + 2.0 * mm], 3.5 * mm, &name, Anchor::Center);
        over.text(
            [0.2, 0.25, 0.3, 1.0],
            [c[0], c[1] - 2.5 * mm],
            3.0 * mm,
            &format!("{area:.1} m²"),
            Anchor::Center,
        );
    }
    for (id, d) in doc.query::<(&ElementId, &crate::dim::DimDef)>().iter() {
        dim_items(&mut over, doc, *id, d, mm);
    }
    for (id, g) in doc.query::<(&ElementId, &crate::grid::GridDim)>().iter() {
        if let Some((a, b, _)) = g.points(doc) {
            let d = crate::dim::DimDef {
                kind: "aligned".into(),
                pts: vec![a, b],
                hosts: vec![-1; 2],
                ends: vec![0; 2],
                offset: 0.0,
                lock: false,
                eq: false,
                value: 0.0,
                style: "mm".into(),
                prefix: String::new(),
            };
            dim_items(&mut over, doc, *id, &d, mm);
        }
    }
    for (id, n) in doc.query::<(&ElementId, &crate::note::NoteDef)>().iter() {
        let t = crate::note::label(doc, n);
        if n.leader != n.at {
            over.line(Some(*id), INK, n.leader, n.at, 0.15 * mm);
            over.circle(Some(*id), INK, n.leader, 0.6 * mm, 0.15 * mm);
        }
        match n.kind.as_str() {
            "text" => over.text(INK, n.at, 3.0 * mm, &t, Anchor::Left),
            // タグ・キーノートは記号(六角形・菱形に見立てた箱)で囲む
            _ => {
                let h = 1.8 * mm;
                let w = (t.chars().count() as f64 * 1.3 * mm).max(2.4 * mm) + 1.0 * mm;
                let r = [
                    [n.at[0] - w / 2.0, n.at[1] - h],
                    [n.at[0] + w / 2.0, n.at[1] - h],
                    [n.at[0] + w / 2.0, n.at[1] + h],
                    [n.at[0] - w / 2.0, n.at[1] + h],
                ];
                for i in 0..4 {
                    over.line(Some(*id), INK, r[i], r[(i + 1) % 4], 0.2 * mm);
                }
                over.text(INK, [n.at[0], n.at[1] - 0.9 * mm], 2.6 * mm, &t, Anchor::Center);
            }
        }
    }
    for (id, o) in doc.query::<(&ElementId, &OpeningDef)>().iter() {
        let Some(w) = doc.get::<WallDef>(o.host) else { continue };
        if !on_level(doc, o.host, elevation) {
            continue;
        }
        let l = w.length().max(1e-9);
        let d = [(w.end[0] - w.start[0]) / l, (w.end[1] - w.start[1]) / l];
        let sg = if o.flip { -1.0 } else { 1.0 };
        let n = [-d[1] * sg, d[0] * sg];
        let at = |t: f64, s: f64| [w.start[0] + d[0] * t + n[0] * s, w.start[1] + d[1] * t + n[1] * s];
        let (a, b) = (o.offset - o.width / 2.0, o.offset + o.width / 2.0);
        let lw = 0.25 * mm;
        match o.kind {
            OpeningKind::Door => {
                // ちょうつがいは開き勝手の側。扉は壁の法線側へ 90° 開いた位置、弧が軌跡
                let (h, dir) = if o.swing == "右" { (b, -1.0) } else { (a, 1.0) };
                let tip = at(h, o.width);
                over.line(Some(*id), INK, at(h, 0.0), tip, lw);
                let pts: Vec<P> = (0..=12)
                    .map(|i| {
                        let th = std::f64::consts::FRAC_PI_2 * i as f64 / 12.0;
                        let (c, s) = (th.cos(), th.sin());
                        [
                            w.start[0] + d[0] * (h + dir * o.width * c) + n[0] * o.width * s,
                            w.start[1] + d[1] * (h + dir * o.width * c) + n[1] * o.width * s,
                        ]
                    })
                    .collect();
                for p in pts.windows(2) {
                    over.line(Some(*id), INK, p[0], p[1], lw * 0.7);
                }
            }
            OpeningKind::Window => {
                for s in [-w.thickness / 4.0, w.thickness / 4.0] {
                    over.line(Some(*id), INK, at(a, s), at(b, s), lw * 0.7);
                }
            }
            OpeningKind::Shutter => over.dashed(Some(*id), INK, at(a, 0.0), at(b, 0.0), lw),
            OpeningKind::Void => {}
        }
        over.text(
            INK,
            at(o.offset, w.thickness / 2.0 + 2.2 * mm),
            2.6 * mm,
            &o.mark,
            Anchor::Center,
        );
    }
    (under.items, over.items)
}

/// 断面図: 切断線 a→b で全要素を鉛直に切り、切り口を塗る(横軸は a からの距離、縦軸は高さ)
pub fn section_drawing(doc: &Document, geom: &Geom, a: P, b: P, scale: f64) -> Drawing {
    let mm = scale / 1000.0;
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let len = dx.hypot(dy).max(1e-9);
    let cut = Cut::Vertical {
        origin: a,
        dir: [dx, dy],
    };
    let mut d = Drawing::default();
    let mut ids: Vec<ElementId> = doc
        .query::<(&ElementId, &daidalos_geom::Geometry)>()
        .iter()
        .map(|x| *x.0)
        .collect();
    ids.sort();
    for id in ids {
        match geom.section(doc, id, &cut) {
            Some(Section::Polygons(mp)) => {
                for p in mp.iter() {
                    let rings: Vec<Vec<P>> = std::iter::once(p.exterior())
                        .chain(p.interiors())
                        .map(|r| r.0[..r.0.len().saturating_sub(1)].iter().map(|c| [c.x, c.y]).collect())
                        .collect();
                    // 切断線の範囲(a から b まで)だけ描く
                    let in_range = rings[0].iter().any(|q| q[0] >= -1e-6 && q[0] <= len + 1e-6);
                    if in_range {
                        d.fill(Some(id), INK, rings.clone());
                        d.outline(Some(id), INK, &rings, 0.3 * mm);
                    }
                }
            }
            Some(Section::Lines(segs)) => {
                for s in segs.iter().filter(|s| s[0][0] >= -1e-6 && s[0][0] <= len + 1e-6) {
                    d.line(Some(id), INK, s[0], s[1], 0.5 * mm);
                }
            }
            _ => {}
        }
    }
    d.text(INK, [0.0, -4.0 * mm], 5.0 * mm, "断面図 A-A'", Anchor::Left);
    d.text(
        INK,
        [0.0, -8.5 * mm],
        3.0 * mm,
        &format!("S = 1 : {scale}"),
        Anchor::Left,
    );
    d
}

/// 立面図・アクソメ図(`section` の箱の外の要素は描かない): 要素の外接箱を `vd`(見る側を向く単位ベクトル)の向きから見て、見える 3 面を奥から塗る。
/// 横軸は見る人の右、縦軸は上。屋根の勾配や開口は出ない(外形のみ)
pub fn box_drawing(
    doc: &Document,
    vd: [f64; 3],
    scale: f64,
    title: &str,
    section: Option<daidalos_geom::Aabb>,
) -> Drawing {
    let mm = scale / 1000.0;
    let n = vd.iter().map(|x| x * x).sum::<f64>().sqrt().max(1e-9);
    let vd = [vd[0] / n, vd[1] / n, vd[2] / n];
    let h = vd[0].hypot(vd[1]).max(1e-9);
    let r = [-vd[1] / h, vd[0] / h, 0.0];
    let u = [
        vd[1] * r[2] - vd[2] * r[1],
        vd[2] * r[0] - vd[0] * r[2],
        vd[0] * r[1] - vd[1] * r[0],
    ];
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let mut boxes: Vec<(f64, ElementId, daidalos_geom::Aabb)> = doc
        .query::<(&ElementId, &daidalos_geom::Geometry)>()
        .iter()
        .filter(|(_, g)| !g.bounds.is_empty() && section.is_none_or(|s| s.intersects(&g.bounds)))
        .map(|(i, g)| (dot(g.bounds.center(), vd), *i, g.bounds))
        .collect();
    boxes.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let mut d = Drawing::default();
    let white = [1.0, 1.0, 1.0, 1.0];
    let proj = |p: [f64; 3]| [dot(p, r), dot(p, u)];
    for (_, id, b) in boxes {
        let (lo, hi) = (b.min, b.max);
        let c = |i: usize, x: bool| if x { hi[i] } else { lo[i] };
        // 軸ごとに、見る側を向く面(法線 ±e_i・vd > 0)
        for i in 0..3 {
            let pos = vd[i] > 0.0;
            if vd[i].abs() < 1e-9 {
                continue;
            }
            let (j, k) = ((i + 1) % 3, (i + 2) % 3);
            let mut ring = Vec::new();
            for (a, bb) in [(false, false), (true, false), (true, true), (false, true)] {
                let mut q = [0.0; 3];
                q[i] = c(i, pos);
                q[j] = c(j, a);
                q[k] = c(k, bb);
                ring.push(proj(q));
            }
            d.fill(Some(id), white, vec![ring.clone()]);
            d.outline(Some(id), INK, &[ring], 0.3 * mm);
        }
    }
    d.text(INK, [0.0, -4.0 * mm], 5.0 * mm, title, Anchor::Left);
    d
}

/// 宣言的 UI のパネル(意匠): 概要・室の一覧・建具表
pub fn panel(doc: &Document) -> Value {
    let rs = rooms(doc);
    let walls = doc.query::<&WallDef>().iter().count();
    let total: f64 = doc.query::<&WallDef>().iter().map(|w| w.length()).sum();
    let (cols, rows) = schedule_table(doc);
    let n_open = doc.query::<&OpeningDef>().iter().count();
    let mut ch = vec![json!({"type": "kv", "rows": [
        ["壁", format!("{walls} 枚 / 延べ {total:.1} m")],
        ["開口・建具", format!("{n_open} 箇所")],
        ["室", format!("{} 室 / 計 {:.1} m²", rs.len(), rs.iter().map(|r| r.2).sum::<f64>() + 0.0)],
    ]})];
    if !rs.is_empty() {
        ch.push(json!({"type": "section", "title": "室", "children": [{"type": "table",
            "columns": ["室名", "面積 m²", "周長 m", "天井高 m"],
            "rows": rs.iter().map(|r| vec![r.1.clone(), format!("{:.2}", r.2), format!("{:.1}", r.3), format!("{:.1}", r.4)]).collect::<Vec<_>>()}]}));
    }
    // 寸法の列は書き換えられる(同じ寸法の建具をまとめて変える)。行の建具を選んで `arch.edit` を実行する
    let select = schedule_ids(doc);
    ch.push(
        json!({"type": "section", "title": "建具表", "children": [{"type": "table", "columns": cols, "rows": rows,
        "edit": {"command": "arch.edit", "args": [null, null, "dim", null], "select": select}}]}),
    );
    for (_, name, def) in crate::schedule::all(doc) {
        let (cols, rows, _) = crate::schedule::table(doc, &def);
        ch.push(
            json!({"type": "section", "title": name, "children": [{"type": "table", "columns": cols, "rows": rows}]}),
        );
    }
    json!({"type": "section", "title": "意匠", "children": ch})
}
