//! 施工図の続き: P&ID・配管アイソメ・基礎伏図・鉄骨詳細・リスト類。

use std::collections::BTreeMap;

use daidalos_core::components::Kind;
use daidalos_core::{Document, ElementId};
use daidalos_geom::Profile;
use daidalos_testkit::Line;
use daidalos_view::{Anchor, Drawing, rgb};

use crate::build::{add, len, mul, od_mm, sub, unit};
use crate::draw::*;
use crate::lists::*;
use crate::model::*;

impl Pen {
    /// 寸法値を指定する寸法線(詳細図の拡大表示用)
    pub fn dim_v(&mut self, a: P2, b: P2, n: P2, off: f64, mm_value: f64) {
        let m = self.mm;
        let at = |p: P2, d: f64| [p[0] + n[0] * d * m, p[1] + n[1] * d * m];
        self.line(INK, at(a, off - 1.5), at(a, off + 1.0), 0.13);
        self.line(INK, at(b, off - 1.5), at(b, off + 1.0), 0.13);
        let (pa, pb) = (at(a, off), at(b, off));
        self.line(INK, pa, pb, 0.13);
        for p in [pa, pb] {
            let d = (pb[0] - pa[0]).hypot(pb[1] - pa[1]).max(1e-9);
            let e = [(pb[0] - pa[0]) / d, (pb[1] - pa[1]) / d];
            let t = 1.0 * m;
            self.line(
                INK,
                [p[0] - (e[0] - e[1]) * t, p[1] - (e[1] + e[0]) * t],
                [p[0] + (e[0] - e[1]) * t, p[1] + (e[1] + e[0]) * t],
                0.3,
            );
        }
        let mid = at([(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0], off + 1.6);
        self.text(
            INK,
            mid,
            2.2,
            &daidalos_view::drawing::thousands(mm_value.round() as i64),
            Anchor::Center,
        );
    }
}

fn capsule(p: &mut Pen, c: P2, w: f64, h: f64, vertical: bool, label: &str) {
    // 短軸の半径 a の半円 2 つを、長軸方向に b - a ずらした中心につなぐ
    let (a, long) = if vertical {
        (w / 2.0, h / 2.0)
    } else {
        (h / 2.0, w / 2.0)
    };
    let (c1, c2) = if vertical {
        ([c[0], c[1] + long - a], [c[0], c[1] - long + a])
    } else {
        ([c[0] + long - a, c[1]], [c[0] - long + a, c[1]])
    };
    let start = if vertical { 0.0 } else { -std::f64::consts::FRAC_PI_2 };
    let n = 14;
    let mut pts: Vec<P2> = Vec::new();
    for (ctr, off) in [(c1, 0.0), (c2, std::f64::consts::PI)] {
        for i in 0..=n {
            let t = start + off + std::f64::consts::PI * i as f64 / n as f64;
            pts.push([ctr[0] + a * t.cos(), ctr[1] + a * t.sin()]);
        }
    }
    pts.push(pts[0]);
    p.poly(INK, &pts, 0.5);
    p.text(BLUE, c, 3.0, label, Anchor::Center);
}

struct Sym {
    c: P2,
    cls: String,
    w: f64,
    h: f64,
}

fn symbol(p: &mut Pen, tag: &str, s: &Sym) {
    let c = s.c;
    match s.cls.as_str() {
        "column" | "reactor" | "vdrum" => capsule(p, c, s.w, s.h, true, tag),
        "hdrum" => capsule(p, c, s.w, s.h, false, tag),
        "hx" => {
            p.ring(INK, c, s.h / 2.0, 0.5, 32);
            p.poly(
                INK,
                &[
                    [c[0] - s.h / 2.0, c[1]],
                    [c[0] - s.h / 5.0, c[1]],
                    [c[0] - s.h / 8.0, c[1] + s.h / 4.0],
                    [c[0] + s.h / 8.0, c[1] - s.h / 4.0],
                    [c[0] + s.h / 5.0, c[1]],
                    [c[0] + s.h / 2.0, c[1]],
                ],
                0.4,
            );
            p.text(BLUE, [c[0], c[1] - s.h / 2.0 - 3.0], 3.0, tag, Anchor::Center);
        }
        "pump" => {
            p.ring(INK, c, s.h / 2.0, 0.5, 28);
            p.poly(
                INK,
                &[
                    [c[0], c[1] + s.h / 2.0],
                    [c[0] + s.h / 2.0, c[1] - s.h * 0.1],
                    [c[0], c[1] - s.h / 2.0],
                ],
                0.4,
            );
            p.text(BLUE, [c[0], c[1] - s.h / 2.0 - 3.0], 3.0, tag, Anchor::Center);
        }
        "comp" => {
            p.ring(INK, c, s.h / 2.0, 0.5, 28);
            p.poly(
                INK,
                &[
                    [c[0] - s.h * 0.35, c[1] + s.h * 0.35],
                    [c[0] + s.h * 0.35, c[1] + s.h * 0.15],
                    [c[0] + s.h * 0.35, c[1] - s.h * 0.15],
                    [c[0] - s.h * 0.35, c[1] - s.h * 0.35],
                ],
                0.4,
            );
            p.text(BLUE, [c[0], c[1] - s.h / 2.0 - 3.0], 3.0, tag, Anchor::Center);
        }
        _ => {
            // タンク: 箱 + 円錐屋根
            let (lo, hi) = (
                [c[0] - s.w / 2.0, c[1] - s.h / 2.0],
                [c[0] + s.w / 2.0, c[1] + s.h / 2.0],
            );
            p.rect(INK, lo, hi, 0.5);
            p.poly(INK, &[[lo[0], hi[1]], [c[0], hi[1] + s.h * 0.2], [hi[0], hi[1]]], 0.5);
            p.text(BLUE, c, 3.0, tag, Anchor::Center);
        }
    }
}

fn symbol_size(cls: &str) -> (f64, f64) {
    match cls {
        "column" => (26.0, 88.0),
        "reactor" => (22.0, 52.0),
        "vdrum" => (18.0, 40.0),
        "hdrum" => (52.0, 22.0),
        "hx" => (30.0, 24.0),
        "pump" => (16.0, 16.0),
        "comp" => (20.0, 20.0),
        _ => (50.0, 34.0),
    }
}

fn valve_symbol(p: &mut Pen, at: P2, horizontal: bool, t: &str) {
    let (a, b) = (2.6, 1.6);
    let pt = |x: f64, y: f64| {
        if horizontal {
            [at[0] + x, at[1] + y]
        } else {
            [at[0] + y, at[1] + x]
        }
    };
    match t {
        "check" => {
            p.poly(INK, &[pt(-a, b), pt(a, 0.0), pt(-a, -b), pt(-a, b)], 0.35);
            p.line(INK, pt(a, b), pt(a, -b), 0.5);
        }
        "psv" => {
            p.poly(INK, &[pt(-a, b), pt(a, 0.0), pt(-a, -b), pt(-a, b)], 0.35);
            p.line(INK, pt(0.0, 0.0), pt(0.0, b * 3.0), 0.35);
        }
        _ => {
            p.poly(INK, &[pt(-a, b), pt(a, -b), pt(a, b), pt(-a, -b), pt(-a, b)], 0.35);
            if t == "ctrl" {
                p.line(INK, pt(0.0, 0.0), pt(0.0, b * 2.4), 0.35);
                p.ring(INK, pt(0.0, b * 3.4), b, 0.35, 12);
            } else if t == "globe" {
                p.ring(INK, at, b * 0.6, 0.3, 10);
            }
        }
    }
}

fn path_len(pts: &[P2]) -> f64 {
    pts.windows(2)
        .map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]))
        .sum()
}

fn at_dist(pts: &[P2], mut s: f64) -> (P2, bool) {
    for w in pts.windows(2) {
        let l = (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]);
        if s <= l || std::ptr::eq(w, &pts[pts.len() - 2..]) {
            let t = if l > 0.0 { (s / l).min(1.0) } else { 0.0 };
            return (
                [w[0][0] + (w[1][0] - w[0][0]) * t, w[0][1] + (w[1][1] - w[0][1]) * t],
                (w[1][0] - w[0][0]).abs() >= (w[1][1] - w[0][1]).abs(),
            );
        }
        s -= l;
    }
    (pts[0], true)
}

/// P&ID: 機器の記号(`Pid` の位置)、ライン(ライン番号・弁・流れの向き)、計器のバブル
pub fn pid(doc: &Document) -> Drawing {
    let mut p = Pen::new(1000.0).with_doc(doc);
    let eq = equip_list(doc);
    let mut syms: BTreeMap<String, Sym> = BTreeMap::new();
    for e in &eq {
        if let Some(q) = doc.get::<Pid>(e.id) {
            let (w, h) = symbol_size(&e.cls);
            syms.insert(
                e.tag.clone(),
                Sym {
                    c: [q.x, q.y],
                    cls: e.cls.clone(),
                    w,
                    h,
                },
            );
        }
    }
    // ノズル → (機器の向き)
    let nz: BTreeMap<String, [f64; 3]> = doc
        .query::<&Nozzle>()
        .iter()
        .map(|n| (format!("{}.{}", n.equip, n.mark), n.dir))
        .collect();
    let lines = line_list(doc);
    // 各機器の接続数(上下・左右で点をずらす)
    let mut used: BTreeMap<(String, char), usize> = BTreeMap::new();
    let mut anchor = |p0: &str, other: P2| -> Option<(P2, char)> {
        let (tag, _) = p0.split_once('.')?;
        let s = syms.get(tag)?;
        let dir = nz.get(p0).copied().unwrap_or([0.0, 0.0, 0.0]);
        let side = if dir[2] > 0.6 {
            'T'
        } else if dir[2] < -0.6 {
            'B'
        } else if other[0] >= s.c[0] {
            'R'
        } else {
            'L'
        };
        let k = used.entry((tag.to_string(), side)).or_default();
        let off = (*k as f64) * 5.0 - 2.5;
        *k += 1;
        let pt = match side {
            'T' => [s.c[0] + off * 0.6, s.c[1] + s.h / 2.0],
            'B' => [s.c[0] + off * 0.6, s.c[1] - s.h / 2.0],
            'R' => [s.c[0] + s.w / 2.0, s.c[1] + off * 1.4],
            _ => [s.c[0] - s.w / 2.0, s.c[1] + off * 1.4],
        };
        Some((
            if s.cls == "hx" || s.cls == "pump" || s.cls == "comp" {
                adjust(pt, s, side)
            } else {
                pt
            },
            side,
        ))
    };
    let mut paths: BTreeMap<String, Vec<P2>> = BTreeMap::new();
    for (i, l) in lines.iter().enumerate() {
        let (f, t) = (l.from.as_str(), l.to.as_str());
        let sc = |x: &str| x.split_once('.').and_then(|(tg, _)| syms.get(tg)).map(|s| s.c);
        let (fc, tc) = (sc(f), sc(t));
        let fo = tc.unwrap_or([0.0, 0.0]);
        let to_o = fc.unwrap_or([0.0, 0.0]);
        let a0 = anchor(f, fo);
        let a1 = anchor(t, to_o);
        let jit = ((i % 5) as f64 - 2.0) * 4.0;
        let pts = match (a0, a1) {
            (Some((p0, s0)), Some((p1, s1))) => route(p0, s0, p1, s1, jit),
            (Some((p0, s0)), None) => {
                let e = if s0 == 'L' {
                    [p0[0] - 40.0, p0[1]]
                } else if s0 == 'T' {
                    [p0[0], p0[1] + 25.0]
                } else if s0 == 'B' {
                    [p0[0], p0[1] - 25.0]
                } else {
                    [p0[0] + 40.0, p0[1]]
                };
                p.text(INK, [e[0], e[1] + 3.0], 2.4, &format!("→ {t}"), Anchor::Left);
                vec![p0, e]
            }
            (None, Some((p1, s1))) => {
                let e = if s1 == 'L' {
                    [p1[0] - 40.0, p1[1]]
                } else if s1 == 'T' {
                    [p1[0], p1[1] + 25.0]
                } else if s1 == 'B' {
                    [p1[0], p1[1] - 25.0]
                } else {
                    [p1[0] + 40.0, p1[1]]
                };
                p.text(INK, [e[0], e[1] + 3.0], 2.4, &format!("{f} →"), Anchor::Left);
                vec![e, p1]
            }
            _ => continue,
        };
        paths.insert(l.no.clone(), pts);
    }
    for (tag, s) in &syms {
        symbol(&mut p, tag, s);
    }
    // ライン
    let valves_of = |no: &str| -> Vec<String> {
        let mut v: Vec<(ElementId, String)> = doc
            .query::<(&ElementId, &Part, &PipeInfo)>()
            .iter()
            .filter(|(_, pt, pi)| pt.cls == "valve" && pi.line == no)
            .map(|(i, pt, _)| (*i, pt.attrs.get("type").cloned().unwrap_or_default()))
            .collect();
        v.sort_by_key(|x| x.0);
        v.into_iter().map(|x| x.1).collect()
    };
    for l in &lines {
        let Some(pts) = paths.get(&l.no) else { continue };
        p.poly(INK, pts, 0.45);
        let total = path_len(pts);
        // 流れの向き
        if total > 12.0 {
            let (m, h) = at_dist(pts, total * 0.3);
            let d = if h {
                [m[0] + 4.0 * dir_sign(pts, true), m[1]]
            } else {
                [m[0], m[1] + 4.0 * dir_sign(pts, false)]
            };
            p.arrow(INK, m, d, 3.0);
        }
        let vs = valves_of(&l.no);
        for (k, t) in vs.iter().enumerate() {
            let (q, h) = at_dist(
                pts,
                total * (k as f64 + 1.0) / (vs.len() as f64 + 1.0) * 0.9 + total * 0.05,
            );
            valve_symbol(&mut p, q, h, t);
        }
        // ライン番号(最も長い辺の上)
        let seg = pts
            .windows(2)
            .max_by(|a, b| {
                (a[1][0] - a[0][0])
                    .hypot(a[1][1] - a[0][1])
                    .total_cmp(&(b[1][0] - b[0][0]).hypot(b[1][1] - b[0][1]))
            })
            .map(|w| [w[0], w[1]]);
        if let Some(w) = seg {
            let m = [(w[0][0] + w[1][0]) / 2.0, (w[0][1] + w[1][1]) / 2.0];
            let horiz = (w[1][0] - w[0][0]).abs() >= (w[1][1] - w[0][1]).abs();
            let label = format!("{} {}A {}", l.no, l.dn, l.fluid);
            if horiz {
                p.text(BLUE, [m[0], m[1] + 3.2], 2.0, &label, Anchor::Center);
            } else {
                p.text(BLUE, [m[0] + 2.0, m[1]], 2.0, &label, Anchor::Left);
            }
        }
    }
    // 計器のバブル
    let mut by_line: BTreeMap<String, usize> = BTreeMap::new();
    let mut ins: Vec<Instr> = doc.query::<&Instr>().iter().cloned().collect();
    ins.sort_by(|a, b| a.tag.cmp(&b.tag));
    for it in ins {
        let Some(pts) = paths.get(&it.line) else { continue };
        let k = by_line.entry(it.line.clone()).or_default();
        let (q, h) = at_dist(pts, path_len(pts) * (0.15 + 0.22 * *k as f64));
        *k += 1;
        let bub = if h { [q[0], q[1] - 11.0] } else { [q[0] + 11.0, q[1]] };
        p.line(
            INK,
            q,
            if h {
                [bub[0], bub[1] + 4.2]
            } else {
                [bub[0] - 4.2, bub[1]]
            },
            0.18,
        );
        p.circle(INK, bub, 4.2, 0.3);
        let (func, num) = it.tag.split_once('-').unwrap_or((&it.tag, ""));
        p.text(INK, [bub[0], bub[1] + 1.4], 2.0, func, Anchor::Center);
        p.text(INK, [bub[0], bub[1] - 1.4], 2.0, num, Anchor::Center);
    }
    p.text(
        INK,
        [-60.0, 175.0],
        6.0,
        &format!("P&ID {}", meta(doc, "pid_title")),
        Anchor::Left,
    );
    p.title_block("配管計装系統図 P&ID", "PI-01", 1.0);
    p.d
}

fn dir_sign(pts: &[P2], horiz: bool) -> f64 {
    let (a, b) = (pts[0], pts[pts.len() - 1]);
    let d = if horiz { b[0] - a[0] } else { b[1] - a[1] };
    if d < 0.0 { -1.0 } else { 1.0 }
}

fn adjust(_pt: P2, s: &Sym, side: char) -> P2 {
    let r = s.h / 2.0;
    match side {
        'R' => [s.c[0] + r, s.c[1]],
        'L' => [s.c[0] - r, s.c[1]],
        'T' => [s.c[0], s.c[1] + r],
        _ => [s.c[0], s.c[1] - r],
    }
}

fn route(p0: P2, s0: char, p1: P2, s1: char, jit: f64) -> Vec<P2> {
    let hz = |s: char| s == 'L' || s == 'R';
    let mut v = vec![p0];
    match (hz(s0), hz(s1)) {
        (true, true) => {
            let out0 = if s0 == 'R' { 10.0 } else { -10.0 };
            let out1 = if s1 == 'R' { 10.0 } else { -10.0 };
            let xm = if (s0 == 'R') != (s1 == 'R') {
                (p0[0] + p1[0]) / 2.0 + jit
            } else if s0 == 'R' {
                p0[0].max(p1[0]) + 12.0 + jit.abs()
            } else {
                p0[0].min(p1[0]) - 12.0 - jit.abs()
            };
            let _ = (out0, out1);
            v.push([xm, p0[1]]);
            v.push([xm, p1[1]]);
        }
        (false, false) => {
            let ym = if (s0 == 'T') != (s1 == 'T') {
                (p0[1] + p1[1]) / 2.0 + jit
            } else if s0 == 'T' {
                p0[1].max(p1[1]) + 12.0 + jit.abs()
            } else {
                p0[1].min(p1[1]) - 12.0 - jit.abs()
            };
            v.push([p0[0], ym]);
            v.push([p1[0], ym]);
        }
        (true, false) => {
            let x = if s0 == 'R' {
                p0[0].max(p1[0]) + 8.0
            } else {
                p0[0].min(p1[0]) - 8.0
            };
            let x = if (s0 == 'R' && p1[0] > p0[0]) || (s0 == 'L' && p1[0] < p0[0]) {
                p1[0]
            } else {
                x
            };
            v.push([x, p0[1]]);
            v.push([x, p1[1]]);
            if x != p1[0] {
                v.push([p1[0], p1[1]]);
            }
        }
        (false, true) => {
            let y = if s0 == 'T' { p0[1] + 8.0 } else { p0[1] - 8.0 };
            let y = if (s0 == 'T' && p1[1] > p0[1]) || (s0 == 'B' && p1[1] < p0[1]) {
                p1[1]
            } else {
                y
            };
            v.push([p0[0], y]);
            v.push([p1[0], y]);
            if y != p1[1] {
                v.push([p1[0], p1[1]]);
            }
        }
    }
    v.push(p1);
    v.dedup_by(|a, b| (a[0] - b[0]).abs() < 1e-9 && (a[1] - b[1]).abs() < 1e-9);
    v
}

fn iso_pt(q: [f64; 3]) -> P2 {
    let (c, s) = (0.866_025_403_784_438_6, 0.5);
    [(q[0] - q[1]) * c, q[2] + (q[0] + q[1]) * s]
}

#[derive(Clone)]
struct Seg {
    a: [f64; 3],
    b: [f64; 3],
    kind: &'static str,
    tag: String,
    vt: String,
}

fn key(q: [f64; 3]) -> (i64, i64, i64) {
    (
        (q[0] * 1000.0).round() as i64,
        (q[1] * 1000.0).round() as i64,
        (q[2] * 1000.0).round() as i64,
    )
}

/// ラインの部材(直管・エルボ・弁)を端点でつないで順に並べる
fn chain(doc: &Document, no: &str) -> Vec<Seg> {
    let mut segs: Vec<Seg> = Vec::new();
    let mut ids: Vec<(ElementId, &'static str)> = Vec::new();
    for (i, p, pi) in doc.query::<(&ElementId, &Part, &PipeInfo)>().iter() {
        if pi.line == no {
            match p.cls.as_str() {
                "pipe" => ids.push((*i, "pipe")),
                "elbow" => ids.push((*i, "elbow")),
                "valve" => ids.push((*i, "valve")),
                _ => {}
            }
        }
    }
    ids.sort_by_key(|x| x.0);
    for (id, k) in ids {
        let ends = match k {
            "pipe" => doc.get::<Line>(id).map(|l| (l.start, l.end)),
            _ => doc.get::<Shape>(id).map(|s| {
                // 円弧エルボは先頭の 1 本が弧全体の終点を attrs.end に持つ
                let end = doc.get::<Part>(id).and_then(|p| p.attrs.get("end")).and_then(|e| {
                    let v: Vec<f64> = e.split(' ').filter_map(|x| x.parse().ok()).collect();
                    (v.len() == 3).then(|| [v[0], v[1], v[2]])
                });
                (s.a, end.unwrap_or(s.b))
            }),
        };
        if let Some((a, b)) = ends {
            let vt = doc
                .get::<Part>(id)
                .and_then(|p| p.attrs.get("type").cloned())
                .unwrap_or_default();
            segs.push(Seg {
                a,
                b,
                kind: k,
                tag: doc.get::<Part>(id).map(|p| p.tag.clone()).unwrap_or_default(),
                vt,
            });
        }
    }
    // 端点の次数 1 から辿る
    let mut deg: BTreeMap<(i64, i64, i64), usize> = BTreeMap::new();
    for s in &segs {
        *deg.entry(key(s.a)).or_default() += 1;
        *deg.entry(key(s.b)).or_default() += 1;
    }
    let start = segs
        .iter()
        .position(|s| deg[&key(s.a)] == 1)
        .or_else(|| segs.iter().position(|s| deg[&key(s.b)] == 1));
    let mut out = Vec::new();
    let mut used = vec![false; segs.len()];
    let Some(i0) = start else { return segs };
    let mut cur = i0;
    let mut head = if deg[&key(segs[i0].a)] == 1 {
        segs[i0].a
    } else {
        segs[i0].b
    };
    loop {
        used[cur] = true;
        let mut s = segs[cur].clone();
        if key(s.a) != key(head) {
            std::mem::swap(&mut s.a, &mut s.b);
        }
        head = s.b;
        out.push(s);
        match segs
            .iter()
            .enumerate()
            .find(|(j, t)| !used[*j] && (key(t.a) == key(head) || key(t.b) == key(head)))
        {
            Some((j, _)) => cur = j,
            None => break,
        }
    }
    out
}

/// 経路の折れ点: 直線の連続を 1 本にまとめ、エルボの前後の延長線の交点を角とする
fn vertices(c: &[Seg]) -> (Vec<[f64; 3]>, Vec<(usize, usize)>) {
    // run: (開始 index, 終了 index) のうち直管と弁
    let mut runs: Vec<(usize, usize)> = Vec::new();
    let mut i = 0;
    while i < c.len() {
        if c[i].kind == "elbow" {
            i += 1;
            continue;
        }
        let u = unit(sub(c[i].b, c[i].a));
        let mut j = i;
        while j + 1 < c.len() && c[j + 1].kind != "elbow" && len(sub(unit(sub(c[j + 1].b, c[j + 1].a)), u)) < 1e-6 {
            j += 1;
        }
        runs.push((i, j));
        i = j + 1;
    }
    let mut v = vec![c[runs[0].0].a];
    for w in runs.windows(2) {
        let (e0, u0) = (c[w[0].1].b, unit(sub(c[w[0].1].b, c[w[0].0].a)));
        let e1 = c[w[1].0].a;
        let r = (sub(e1, e0)[0] * u0[0] + sub(e1, e0)[1] * u0[1] + sub(e1, e0)[2] * u0[2]).max(0.0);
        v.push(add(e0, mul(u0, r)));
    }
    v.push(c[runs[runs.len() - 1].1].b);
    (v, runs)
}

/// 配管アイソメ図(等角投影、寸法・溶接番号・流れ・弁・材料表つき)
pub fn iso(doc: &Document, no: &str) -> Option<Drawing> {
    let ll = line_list(doc).into_iter().find(|l| l.no == no)?;
    let c = chain(doc, no);
    if c.is_empty() {
        return None;
    }
    let (v, runs) = vertices(&c);
    let ip: Vec<P2> = v.iter().map(|q| iso_pt(*q)).collect();
    let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for q in &ip {
        for k in 0..2 {
            lo[k] = lo[k].min(q[k]);
            hi[k] = hi[k].max(q[k]);
        }
    }
    let ext = (hi[0] - lo[0] + 3.0).max(hi[1] - lo[1] + 3.0 + 0.0);
    let scale = [10.0, 15.0, 20.0, 25.0, 30.0, 40.0, 50.0, 75.0, 100.0, 150.0, 200.0]
        .into_iter()
        .find(|s| ext / (s / 1000.0) < 200.0)
        .unwrap_or(250.0);
    let mut p = Pen::new(scale).with_doc(doc);
    let m = p.mm;
    let od = od_mm(ll.dn) / 1e3;
    // 配管本体
    p.poly(INK, &ip, (od / m).clamp(0.5, 1.0));
    for (k, &(a, b)) in runs.iter().enumerate() {
        let (qa, qb) = (ip[k], ip[k + 1]);
        let u = [(qb[0] - qa[0]), (qb[1] - qa[1])];
        let l = u[0].hypot(u[1]).max(1e-9);
        let (ux, uy) = (u[0] / l, u[1] / l);
        // 寸法線(経路の左上側へ)
        let mut n = [-uy, ux];
        if n[1] < -1e-9 || (n[1].abs() < 1e-9 && n[0] > 0.0) {
            n = [-n[0], -n[1]];
        }
        p.dim(qa, qb, n, 9.0);
        // 弁
        for s in &c[a..=b] {
            if s.kind == "valve" {
                let mid = iso_pt(mul(add(s.a, s.b), 0.5));
                let vl = len(sub(s.b, s.a));
                let (h1, h2) = (
                    [mid[0] - ux * vl / 2.0, mid[1] - uy * vl / 2.0],
                    [mid[0] + ux * vl / 2.0, mid[1] + uy * vl / 2.0],
                );
                let t = [-uy * vl * 0.35, ux * vl * 0.35];
                p.fill(
                    INK,
                    None,
                    vec![h1, [mid[0] + t[0], mid[1] + t[1]], [mid[0] - t[0], mid[1] - t[1]]],
                );
                p.fill(
                    INK,
                    None,
                    vec![h2, [mid[0] + t[0], mid[1] + t[1]], [mid[0] - t[0], mid[1] - t[1]]],
                );
                p.line(INK, mid, [mid[0], mid[1] + vl * 1.1], 0.3);
                if s.vt == "ctrl" {
                    p.ring(INK, [mid[0], mid[1] + vl * 1.5], vl * 0.4, 0.3, 14);
                } else {
                    p.line(
                        INK,
                        [mid[0] - vl * 0.4, mid[1] + vl * 1.1],
                        [mid[0] + vl * 0.4, mid[1] + vl * 1.1],
                        0.4,
                    );
                }
                p.text(
                    RED,
                    [mid[0] + 2.0 * m, mid[1] + vl * 1.5 + 2.5 * m],
                    2.0,
                    &format!("{} {}", valve_label(&s.vt), s.tag),
                    Anchor::Left,
                );
            }
        }
    }
    // 溶接番号
    for (i, q) in ip.iter().enumerate() {
        let r = 2.0 * m;
        let off = [q[0] + 3.0 * m, q[1] - 3.0 * m];
        p.line(GRAY, *q, off, 0.13);
        p.circle(INK, off, r, 0.2);
        p.text(INK, off, 1.8, &format!("{}", i + 1), Anchor::Center);
    }
    // 流れの向き(最初の辺)
    {
        let (qa, qb) = (ip[0], ip[1]);
        let m1 = [(qa[0] * 2.0 + qb[0]) / 3.0, (qa[1] * 2.0 + qb[1]) / 3.0];
        let m2 = [m1[0] + (qb[0] - qa[0]) * 0.12, m1[1] + (qb[1] - qa[1]) * 0.12];
        p.arrow(RED, m1, m2, 3.0);
    }
    // 端点の座標と接続先
    let mut tag_at = |q: [f64; 3], iq: P2, label: &str, left: bool| {
        p.text(
            BLUE,
            [iq[0] + if left { -3.0 } else { 3.0 } * m, iq[1] + 4.0 * m],
            2.2,
            label,
            if left { Anchor::Center } else { Anchor::Left },
        );
        p.text(
            INK,
            [iq[0] + if left { -3.0 } else { 3.0 } * m, iq[1] + 7.0 * m],
            1.8,
            &format!("E{:.3} N{:.3} {}", q[0], q[1], fmt_el(q[2])),
            if left { Anchor::Center } else { Anchor::Left },
        );
    };
    tag_at(v[0], ip[0], &format!("FROM {}", ll.from), true);
    tag_at(v[v.len() - 1], ip[ip.len() - 1], &format!("TO {}", ll.to), false);
    // ヘッダ表と材料表
    let right = hi[0] + 30.0 * m;
    let top = hi[1] + 6.0 * m;
    let hdr = vec![
        vec!["LINE NO.".into(), ll.no.clone()],
        vec!["配管仕様".into(), ll.spec.clone()],
        vec!["流体".into(), ll.fluid.clone()],
        vec!["呼び径/外径".into(), format!("{:.0}A / φ{:.1}", ll.dn, od * 1e3)],
        vec![
            "保温".into(),
            if ll.insul.is_empty() {
                "なし".into()
            } else {
                ll.insul.clone()
            },
        ],
        vec!["設計 T/P".into(), format!("{:.0}℃ / {:.0} kPaG", ll.temp, ll.press)],
        vec!["耐圧試験".into(), format!("{:.0} kPaG(水)", ll.press * 1.5)],
        vec!["総延長".into(), format!("{:.2} m", ll.length)],
    ];
    let y = p.table([right, top], &["項目", "内容"], &hdr, &[24.0, 56.0], 5.5);
    let mut bom: Vec<Vec<String>> = Vec::new();
    let mut q: BTreeMap<String, f64> = BTreeMap::new();
    for (pt, pi, id) in doc
        .query::<(&Part, &PipeInfo, &ElementId)>()
        .iter()
        .filter(|(_, pi, _)| pi.line == no)
    {
        let k = match pt.cls.as_str() {
            "pipe" => format!("直管 {:.0}A|m", pi.dn),
            "elbow" => format!("エルボ 90°LR {:.0}A|個", pi.dn),
            "tee" => format!("ティー {:.0}A|個", pi.dn),
            "tap" => format!("取り出し口 {:.0}A|個", pi.dn),
            "reducer" => format!("レジューサ {:.0}A|個", pi.dn),
            "valve" => format!(
                "弁 {} {:.0}A|個",
                valve_label(pt.attrs.get("type").map_or("", String::as_str)),
                pi.dn
            ),
            "support" => "配管サポート|個".into(),
            _ => continue,
        };
        let n = if pt.cls == "pipe" {
            doc.get::<Line>(*id).map_or(0.0, |l| len(sub(l.end, l.start)))
        } else {
            1.0
        };
        *q.entry(k).or_default() += n;
    }
    for (i, (k, n)) in q.iter().enumerate() {
        let (name, u) = k.split_once('|').unwrap_or((k, ""));
        bom.push(vec![(i + 1).to_string(), name.into(), format!("{n:.2}"), u.into()]);
    }
    let y2 = p.table(
        [right, y - 6.0 * m],
        &["#", "品目", "数量", "単位"],
        &bom,
        &[8.0, 50.0, 14.0, 8.0],
        5.0,
    );
    let _ = y2;
    // アイソメの軸記号
    let o = [lo[0] - 12.0 * m, lo[1] - 4.0 * m];
    for (label, d) in [
        ("N(+Y)", iso_pt([0.0, 1.0, 0.0])),
        ("E(+X)", iso_pt([1.0, 0.0, 0.0])),
        ("UP(+Z)", iso_pt([0.0, 0.0, 1.0])),
    ] {
        let e = [o[0] + d[0] * 9.0 * m, o[1] + d[1] * 9.0 * m];
        p.arrow(INK, o, e, 2.5);
        p.text(
            INK,
            [e[0] + d[0].signum() * 1.5 * m, e[1] + 2.0 * m],
            2.0,
            label,
            Anchor::Center,
        );
    }
    let sheet_no = format!("ISO-{}", ll.no.trim_start_matches("P-"));
    p.title_block(&format!("配管アイソメ図 {}", ll.no), &sheet_no, scale);
    Some(p.d)
}

/// 基礎伏図(基礎・柱脚アンカー・寸法・基礎リスト)
pub fn foundation(doc: &Document) -> Drawing {
    let mut p = Pen::new(PLAN_SCALE).with_doc(doc);
    let its = items(doc);
    let (lo, hi) = extent(doc);
    grids(&mut p, doc, lo, hi);
    let mut sizes: BTreeMap<String, (usize, [f64; 3])> = BTreeMap::new();
    let mut xs: Vec<f64> = Vec::new();
    let mut ys: Vec<f64> = Vec::new();
    for it in its.iter().filter(|i| i.part.cls == "foundation") {
        let (a, b) = ([it.b.min[0], it.b.min[1]], [it.b.max[0], it.b.max[1]]);
        let mark = it
            .part
            .attrs
            .get("mark")
            .cloned()
            .unwrap_or_else(|| it.part.tag.clone());
        let c = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
        let round = it.part.attrs.get("shape").is_some_and(|s| s == "round");
        if round {
            p.disc(0xe9ecef, Some(it.id), c, (b[0] - a[0]) / 2.0);
            p.ring(INK, c, (b[0] - a[0]) / 2.0, 0.35, 40);
        } else {
            p.fill_rect(0xe9ecef, Some(it.id), a, b);
            p.d.hatch(
                Some(it.id),
                rgb(0xc4cad1),
                &[vec![a, [b[0], a[1]], b, [a[0], b[1]]]],
                1.2 * p.mm,
                0.08 * p.mm,
            );
            p.rect(INK, a, b, 0.35);
        }
        p.text(RED, [c[0], b[1] + 1.5 * p.mm], 2.4, &mark, Anchor::Center);
        let e = sizes
            .entry(mark)
            .or_insert((0, [b[0] - a[0], b[1] - a[1], it.b.max[2] - it.b.min[2]]));
        e.0 += 1;
        for (v, arr) in [(c[0], &mut xs), (c[1], &mut ys)] {
            if !arr.iter().any(|x| (x - v).abs() < 0.05) {
                arr.push(v);
            }
        }
    }
    // 柱脚のアンカーボルト(柱の外接の四隅)
    for it in its
        .iter()
        .filter(|i| i.part.cls == "steel" && i.kind == Kind::Column && i.b.min[2] < 0.5)
    {
        let (a, b) = ([it.b.min[0], it.b.min[1]], [it.b.max[0], it.b.max[1]]);
        let pl = 0.08;
        p.rect(INK, [a[0] - pl, a[1] - pl], [b[0] + pl, b[1] + pl], 0.25);
        for (x, y) in [
            (a[0] - 0.03, a[1] - 0.03),
            (b[0] + 0.03, a[1] - 0.03),
            (b[0] + 0.03, b[1] + 0.03),
            (a[0] - 0.03, b[1] + 0.03),
        ] {
            p.circle(INK, [x, y], 0.02, 0.2);
        }
        p.fill_rect(INK, Some(it.id), a, b);
    }
    xs.sort_by(f64::total_cmp);
    ys.sort_by(f64::total_cmp);
    for w in xs.windows(2) {
        p.dim([w[0], lo[1] - 6.0], [w[1], lo[1] - 6.0], [0.0, -1.0], 22.0);
    }
    for w in ys.windows(2) {
        p.dim([lo[0] - 6.0, w[0]], [lo[0] - 6.0, w[1]], [-1.0, 0.0], 22.0);
    }
    // 基礎リスト
    let rows: Vec<Vec<String>> = sizes
        .iter()
        .map(|(m, (n, s))| {
            vec![
                m.clone(),
                format!("{:.0}×{:.0}×{:.0}", s[0] * 1e3, s[1] * 1e3, s[2] * 1e3),
                n.to_string(),
                format!("{:.2}", s[0] * s[1] * s[2] * *n as f64),
            ]
        })
        .collect();
    let y0 = hi[1] + 12.0;
    p.table(
        [hi[0] + 14.0, y0],
        &["符号", "寸法 W×D×H(mm)", "数", "コンクリート m³"],
        &rows,
        &[16.0, 40.0, 10.0, 24.0],
        5.0,
    );
    for (i, t) in [
        "基礎天端 GL+0.150(機器基礎は GL+0.300)。",
        "コンクリート Fc24、捨てコン t=50、鉄筋 SD345。",
        "アンカーボルト M24(SS400)、ベースプレート下はグラウト t=30。",
    ]
    .iter()
    .enumerate()
    {
        p.text(
            INK,
            [hi[0] + 14.0, y0 - (rows.len() as f64 + 4.0 + i as f64) * 5.0 * p.mm],
            2.2,
            t,
            Anchor::Left,
        );
    }
    p.text(
        INK,
        [lo[0], lo[1] - 36.0 * p.mm],
        5.0,
        "基礎伏図 FOUNDATION PLAN",
        Anchor::Left,
    );
    p.title_block("基礎伏図", "FD-01", PLAN_SCALE);
    p.d
}

/// 鉄骨詳細図: 伏図(1 つの階)・柱脚詳細・梁接合詳細・部材表
pub fn steel_detail(doc: &Document) -> Drawing {
    let mut p = Pen::new(PLAN_SCALE).with_doc(doc);
    let its = items(doc);
    let lv = levels(doc);
    let (lo, hi) = ([-0.5, -0.5], [18.5, 12.5]);
    grids(&mut p, doc, lo, hi);
    let z = lv.get(2).map_or(0.0, |l| l.1);
    let in_st = |i: &Item3| i.b.min[0] > -0.6 && i.b.max[0] < 18.6 && i.b.min[1] > -0.6 && i.b.max[1] < 12.6;
    for it in its
        .iter()
        .filter(|i| i.part.cls == "steel" && i.kind != Kind::Brace && in_st(i))
    {
        let (a, b) = ([it.b.min[0], it.b.min[1]], [it.b.max[0], it.b.max[1]]);
        match it.kind {
            Kind::Column if it.b.min[2] <= z + 0.1 && it.b.max[2] >= z - 0.1 => p.fill_rect(INK, Some(it.id), a, b),
            Kind::Beam if (it.b.max[2] - z).abs() < 0.6 => {
                p.rect(INK, a, b, 0.25);
                let c = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
                let sec = doc
                    .get::<daidalos_testkit::Section>(it.id)
                    .map_or(String::new(), |s| s.0.clone());
                let horiz = (b[0] - a[0]) > (b[1] - a[1]);
                if horiz {
                    p.text(
                        BLUE,
                        [c[0], c[1] + 0.3],
                        1.7,
                        &format!("{} {}", it.part.tag, sec),
                        Anchor::Center,
                    );
                } else {
                    p.text(
                        BLUE,
                        [c[0] + 0.3, c[1]],
                        1.7,
                        &format!("{} {}", it.part.tag, sec),
                        Anchor::Left,
                    );
                }
            }
            _ => {}
        }
    }
    p.text(
        INK,
        [lo[0], lo[1] - 26.0 * p.mm],
        5.0,
        &format!(
            "鉄骨伏図({} {}) S=1:{PLAN_SCALE:.0}",
            lv.get(2).map_or("", |l| l.0.as_str()),
            fmt_el(z)
        ),
        Anchor::Left,
    );
    // 詳細は 1:20(伏図の縮尺の 5 倍に拡大して描く)
    let f = PLAN_SCALE / 20.0;
    let col_sec = its
        .iter()
        .find(|i| i.part.cls == "steel" && i.kind == Kind::Column)
        .and_then(|i| doc.get::<daidalos_testkit::Section>(i.id).map(|s| s.0.clone()))
        .unwrap_or_else(|| "H-300×300×10×15".into());
    let (ch, cb, ctw, ctf) = match Profile::parse(&col_sec) {
        Some(Profile::H { h, b, tw, tf }) => (h, b, tw, tf),
        _ => (0.3, 0.3, 0.01, 0.015),
    };
    let (bp, bpt) = ((cb + 0.15).max(0.45), 0.025);
    let ox = hi[0] + 12.0;
    let oy = hi[1];
    let s = |x: f64| x * f;
    // (1) 柱脚 平面
    p.text(INK, [ox, oy + s(0.2)], 3.5, "柱脚詳細(平面)S=1:20", Anchor::Left);
    let c0 = [ox + s(bp / 2.0), oy - s(bp / 2.0) - 2.0];
    let rect_c = |p: &mut Pen, c: P2, w: f64, h: f64, col: u32, wd: f64| {
        p.rect(
            col,
            [c[0] - s(w / 2.0), c[1] - s(h / 2.0)],
            [c[0] + s(w / 2.0), c[1] + s(h / 2.0)],
            wd,
        )
    };
    rect_c(&mut p, c0, bp, bp, INK, 0.5);
    // H 形の断面
    let hp = [
        [-cb / 2.0, -ch / 2.0],
        [cb / 2.0, -ch / 2.0],
        [cb / 2.0, -ch / 2.0 + ctf],
        [ctw / 2.0, -ch / 2.0 + ctf],
        [ctw / 2.0, ch / 2.0 - ctf],
        [cb / 2.0, ch / 2.0 - ctf],
        [cb / 2.0, ch / 2.0],
        [-cb / 2.0, ch / 2.0],
        [-cb / 2.0, ch / 2.0 - ctf],
        [-ctw / 2.0, ch / 2.0 - ctf],
        [-ctw / 2.0, -ch / 2.0 + ctf],
        [-cb / 2.0, -ch / 2.0 + ctf],
        [-cb / 2.0, -ch / 2.0],
    ];
    let pts: Vec<P2> = hp.iter().map(|q| [c0[0] + s(q[0]), c0[1] + s(q[1])]).collect();
    p.fill(0x8b95a1, None, pts.clone());
    p.poly(INK, &pts, 0.4);
    let g = bp / 2.0 - 0.06;
    for (x, y) in [(-g, -g), (g, -g), (g, g), (-g, g)] {
        p.circle(INK, [c0[0] + s(x), c0[1] + s(y)], s(0.012), 0.3);
        p.circle(INK, [c0[0] + s(x), c0[1] + s(y)], s(0.024), 0.15);
    }
    p.dim_v(
        [c0[0] - s(bp / 2.0), c0[1] - s(bp / 2.0)],
        [c0[0] + s(bp / 2.0), c0[1] - s(bp / 2.0)],
        [0.0, -1.0],
        8.0,
        bp * 1e3,
    );
    p.dim_v(
        [c0[0] - s(g), c0[1] - s(bp / 2.0)],
        [c0[0] + s(g), c0[1] - s(bp / 2.0)],
        [0.0, -1.0],
        15.0,
        2.0 * g * 1e3,
    );
    p.dim_v(
        [c0[0] + s(bp / 2.0), c0[1] - s(bp / 2.0)],
        [c0[0] + s(bp / 2.0), c0[1] + s(bp / 2.0)],
        [1.0, 0.0],
        8.0,
        bp * 1e3,
    );
    p.text(
        INK,
        [c0[0] + s(bp / 2.0) + 14.0 * p.mm, c0[1]],
        2.0,
        &format!("PL-{:.0}x{:.0}x{:.0}", bpt * 1e3, bp * 1e3, bp * 1e3),
        Anchor::Left,
    );
    p.text(
        INK,
        [c0[0] + s(bp / 2.0) + 14.0 * p.mm, c0[1] - 4.0 * p.mm],
        2.0,
        "ABOLT 4-M24 (L=600)",
        Anchor::Left,
    );
    p.text(
        INK,
        [c0[0] + s(bp / 2.0) + 14.0 * p.mm, c0[1] - 8.0 * p.mm],
        2.0,
        &format!("COL {col_sec}"),
        Anchor::Left,
    );
    // (2) 柱脚 断面
    let sy = oy - s(bp) - 38.0 * p.mm;
    p.text(INK, [ox, sy + 8.0 * p.mm], 3.5, "柱脚詳細(断面)S=1:20", Anchor::Left);
    let base = [ox + s(bp / 2.0), sy - s(0.45)];
    // 基礎の上面
    p.fill_rect(
        0xe9ecef,
        None,
        [base[0] - s(0.55), base[1] - s(0.5)],
        [base[0] + s(0.55), base[1]],
    );
    p.rect(
        INK,
        [base[0] - s(0.55), base[1] - s(0.5)],
        [base[0] + s(0.55), base[1]],
        0.4,
    );
    // グラウトとベースプレート、柱
    p.rect(
        GRAY,
        [base[0] - s(bp / 2.0), base[1]],
        [base[0] + s(bp / 2.0), base[1] + s(0.03)],
        0.3,
    );
    p.fill_rect(
        0x8b95a1,
        None,
        [base[0] - s(bp / 2.0), base[1] + s(0.03)],
        [base[0] + s(bp / 2.0), base[1] + s(0.03 + bpt)],
    );
    p.rect(
        INK,
        [base[0] - s(bp / 2.0), base[1] + s(0.03)],
        [base[0] + s(bp / 2.0), base[1] + s(0.03 + bpt)],
        0.4,
    );
    p.fill_rect(
        0x8b95a1,
        None,
        [base[0] - s(cb / 2.0), base[1] + s(0.03 + bpt)],
        [base[0] + s(cb / 2.0), base[1] + s(0.03 + bpt + 0.5)],
    );
    p.rect(
        INK,
        [base[0] - s(cb / 2.0), base[1] + s(0.03 + bpt)],
        [base[0] + s(cb / 2.0), base[1] + s(0.03 + bpt + 0.5)],
        0.4,
    );
    for sgn in [-1.0, 1.0] {
        let x = base[0] + sgn * s(g);
        p.line(INK, [x, base[1] - s(0.4)], [x, base[1] + s(0.03 + bpt + 0.04)], 0.5);
    }
    p.dim_v(
        [base[0] + s(bp / 2.0), base[1]],
        [base[0] + s(bp / 2.0), base[1] + s(0.03)],
        [1.0, 0.0],
        6.0,
        30.0,
    );
    p.dim_v(
        [base[0] + s(bp / 2.0), base[1] + s(0.03)],
        [base[0] + s(bp / 2.0), base[1] + s(0.03 + bpt)],
        [1.0, 0.0],
        6.0,
        bpt * 1e3,
    );
    p.text(
        INK,
        [base[0] + s(bp / 2.0) + 12.0 * p.mm, base[1] + s(0.02)],
        2.0,
        "グラウト t30(無収縮)",
        Anchor::Left,
    );
    p.text(
        INK,
        [base[0] + s(bp / 2.0) + 12.0 * p.mm, base[1] - s(0.2)],
        2.0,
        "基礎コンクリート Fc24",
        Anchor::Left,
    );
    // (3) 梁接合(せん断プレート)
    let bx = ox + 150.0 * p.mm;
    p.text(INK, [bx, oy + s(0.2)], 3.5, "梁接合詳細 S=1:20", Anchor::Left);
    let (bh, bbw) = (0.4, 0.2);
    let cx0 = bx + s(0.1);
    p.fill_rect(0x8b95a1, None, [cx0, oy - s(1.0)], [cx0 + s(0.03), oy + s(0.0)]);
    p.rect(INK, [cx0, oy - s(1.0)], [cx0 + s(0.03), oy], 0.4);
    p.rect(
        INK,
        [cx0 + s(0.03), oy - s(0.1) - s(bh)],
        [cx0 + s(0.03) + s(0.7), oy - s(0.1)],
        0.4,
    );
    p.rect(
        INK,
        [cx0 + s(0.03), oy - s(0.1) - s(bh) + s(0.02)],
        [cx0 + s(0.03) + s(0.7), oy - s(0.1) - s(0.02)],
        0.2,
    );
    let pl = [cx0 + s(0.03), oy - s(0.1) - s(bh) + s(0.06)];
    p.rect(RED, pl, [pl[0] + s(0.12), pl[1] + s(0.28)], 0.4);
    for k in 0..3 {
        p.circle(INK, [pl[0] + s(0.06), pl[1] + s(0.05 + 0.09 * k as f64)], s(0.011), 0.3);
    }
    p.dim_v(
        [cx0 + s(0.73), oy - s(0.1)],
        [cx0 + s(0.73), oy - s(0.1) - s(bh)],
        [1.0, 0.0],
        6.0,
        bh * 1e3,
    );
    p.text(
        INK,
        [cx0 + s(0.2), oy - s(0.1) - s(bh) - 4.0 * p.mm],
        2.0,
        &format!("BEAM H-{:.0}×{:.0}  SHEAR PL-9 3-M20(F10T)", bh * 1e3, bbw * 1e3),
        Anchor::Left,
    );
    // 部材表
    let rows: Vec<Vec<String>> = steel_list(doc)
        .into_iter()
        .map(|r| {
            vec![
                r.mark,
                r.sec,
                r.count.to_string(),
                format!("{:.1}", r.length),
                format!("{:.0}", r.kg),
            ]
        })
        .collect();
    p.table(
        [ox, sy - s(0.9) - 10.0 * p.mm],
        &["符号", "断面", "本数", "長さ m", "重量 kg"],
        &rows,
        &[16.0, 52.0, 12.0, 18.0, 20.0],
        4.6,
    );
    p.title_block("鉄骨詳細図", "ST-01", PLAN_SCALE);
    p.d
}

fn sheet_table(
    doc: &Document,
    title: &str,
    no: &str,
    heads: &[&str],
    rows: Vec<Vec<String>>,
    widths: &[f64],
) -> Drawing {
    let mut p = Pen::new(1000.0).with_doc(doc);
    p.text(INK, [0.0, 8.0], 6.0, title, Anchor::Left);
    p.table([0.0, 0.0], heads, &rows, widths, 6.0);
    p.title_block(title, no, 1.0);
    p.d
}

pub fn equip_sheet(doc: &Document) -> Drawing {
    let rows = equip_list(doc)
        .into_iter()
        .map(|e| {
            vec![
                e.tag,
                cls_label(&e.cls).into(),
                e.service,
                e.dim,
                e.design,
                e.material,
                format!("{:.0}", e.kg),
                format!("{:.1}", e.kw),
                e.nozzles.to_string(),
            ]
        })
        .collect();
    sheet_table(
        doc,
        "機器リスト EQUIPMENT LIST",
        "LS-01",
        &[
            "符号",
            "種別",
            "サービス",
            "寸法",
            "設計 T/P",
            "材質",
            "質量 kg",
            "電力 kW",
            "ノズル",
        ],
        rows,
        &[18.0, 20.0, 46.0, 40.0, 34.0, 22.0, 18.0, 18.0, 14.0],
    )
}

pub fn lines_sheet(doc: &Document) -> Drawing {
    let rows = line_list(doc)
        .into_iter()
        .map(|l| {
            vec![
                l.no,
                l.spec,
                format!("{:.0}", l.dn),
                l.fluid,
                l.from,
                l.to,
                format!("{:.0}/{:.0}", l.temp, l.press),
                l.insul,
                format!("{:.1}", l.length),
                format!("{}/{}/{}", l.elbows, l.tees, l.valves),
            ]
        })
        .collect();
    sheet_table(
        doc,
        "配管リスト LINE LIST",
        "LS-02",
        &[
            "ライン番号",
            "仕様",
            "DN",
            "流体",
            "FROM",
            "TO",
            "T℃/PkPa",
            "保温",
            "長さ m",
            "L/T/V",
        ],
        rows,
        &[56.0, 14.0, 10.0, 16.0, 22.0, 22.0, 22.0, 12.0, 14.0, 16.0],
    )
}

pub fn mto_sheet(doc: &Document) -> Drawing {
    let rows = mto(doc)
        .into_iter()
        .map(|r| {
            vec![
                r.item,
                r.desc,
                format!("{:.0}", r.dn),
                format!("{:.1}", r.qty),
                r.unit.into(),
                format!("{:.0}", r.kg),
            ]
        })
        .collect();
    sheet_table(
        doc,
        "配管 MTO(材料集計)",
        "LS-03",
        &["品目", "規格", "DN", "数量", "単位", "質量 kg"],
        rows,
        &[44.0, 46.0, 12.0, 18.0, 10.0, 18.0],
    )
}
