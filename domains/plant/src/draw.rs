//! 施工図: 配置図・各階平面図・立面図・基礎伏図・鉄骨詳細・リスト。共通の部品(通り芯・寸法・表・表題欄)と、図面の振り分け。

use daidalos_core::components::{Elevation, GridLine, Kind, Name};
use daidalos_core::{Document, ElementId};
use daidalos_geom::{Aabb, Geometry};
use daidalos_testkit::Line;
use daidalos_view::{Anchor, Drawing, Item, rgb};

use crate::build::{len, sub};
use crate::lists::*;
use crate::model::*;

pub type P2 = [f64; 2];

pub const INK: u32 = 0x1d2126;
pub const GRAY: u32 = 0x8a929c;
pub const BLUE: u32 = 0x2b5d9e;
pub const RED: u32 = 0xc0392b;
pub const GREEN: u32 = 0x2e7d32;
pub const ORANGE: u32 = 0xc07020;

/// 図面の座標は m、`mm` は紙の 1 mm に当たる長さ(m)
pub struct Pen {
    pub d: Drawing,
    pub mm: f64,
    /// 表題欄の工事名(`core.project`。無ければ空)
    pub project: String,
}

impl Pen {
    pub fn new(scale: f64) -> Pen {
        Pen {
            d: Drawing::default(),
            mm: scale / 1000.0,
            project: String::new(),
        }
    }

    /// 表題欄の工事名を、文書の `meta` から取る
    pub fn with_doc(mut self, doc: &Document) -> Pen {
        self.project = daidalos_core::components::project_text(doc, daidalos_core::components::PROJECT_TITLE);
        self
    }

    pub fn line(&mut self, c: u32, a: P2, b: P2, w: f64) {
        self.d.line(None, rgb(c), a, b, w * self.mm);
    }

    pub fn dash(&mut self, c: u32, a: P2, b: P2, w: f64) {
        self.d.dashed(None, rgb(c), a, b, w * self.mm);
    }

    pub fn text(&mut self, c: u32, at: P2, size: f64, t: &str, anchor: Anchor) {
        self.d.text(rgb(c), at, size * self.mm, t, anchor);
    }

    pub fn circle(&mut self, c: u32, at: P2, r: f64, w: f64) {
        self.d.circle(None, rgb(c), at, r, w * self.mm);
    }

    pub fn rect(&mut self, c: u32, lo: P2, hi: P2, w: f64) {
        let r = [lo, [hi[0], lo[1]], hi, [lo[0], hi[1]]];
        for i in 0..4 {
            self.line(c, r[i], r[(i + 1) % 4], w);
        }
    }

    pub fn fill(&mut self, c: u32, id: Option<ElementId>, ring: Vec<P2>) {
        self.d.fill(id, rgb(c), vec![ring]);
    }

    pub fn fill_rect(&mut self, c: u32, id: Option<ElementId>, lo: P2, hi: P2) {
        self.fill(c, id, vec![lo, [hi[0], lo[1]], hi, [lo[0], hi[1]]]);
    }

    pub fn poly(&mut self, c: u32, pts: &[P2], w: f64) {
        for p in pts.windows(2) {
            self.line(c, p[0], p[1], w);
        }
    }

    /// 円(多角形近似の線)。塗りは `fill`
    pub fn ring(&mut self, c: u32, at: P2, r: f64, w: f64, n: usize) {
        let pts: Vec<P2> = (0..=n)
            .map(|i| {
                let a = std::f64::consts::TAU * i as f64 / n as f64;
                [at[0] + r * a.cos(), at[1] + r * a.sin()]
            })
            .collect();
        self.poly(c, &pts, w);
    }

    pub fn disc(&mut self, c: u32, id: Option<ElementId>, at: P2, r: f64) {
        let pts: Vec<P2> = (0..32)
            .map(|i| {
                let a = std::f64::consts::TAU * i as f64 / 32.0;
                [at[0] + r * a.cos(), at[1] + r * a.sin()]
            })
            .collect();
        self.fill(c, id, pts);
    }

    pub fn dim(&mut self, a: P2, b: P2, n: P2, off: f64) {
        self.d.dim(rgb(INK), a, b, n, off * self.mm, self.mm);
    }

    /// 矢印(先端 `to`)
    pub fn arrow(&mut self, c: u32, from: P2, to: P2, head: f64) {
        self.line(c, from, to, 0.25);
        let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
        let l = dx.hypot(dy).max(1e-9);
        let (ux, uy) = (dx / l, dy / l);
        let h = head * self.mm;
        let tri = vec![
            to,
            [to[0] - ux * h + uy * h * 0.35, to[1] - uy * h - ux * h * 0.35],
            [to[0] - ux * h - uy * h * 0.35, to[1] - uy * h + ux * h * 0.35],
        ];
        self.fill(c, None, tri);
    }

    /// 表: 左上 `at`、列幅は紙の mm、行の高さは `rh` mm。見出しの行は太線
    pub fn table(&mut self, at: P2, heads: &[&str], rows: &[Vec<String>], widths: &[f64], rh: f64) -> f64 {
        let mm = self.mm;
        let total: f64 = widths.iter().sum::<f64>() * mm;
        let n = rows.len() + 1;
        let mut xs = vec![at[0]];
        for w in widths {
            xs.push(xs.last().copied().unwrap_or(0.0) + w * mm);
        }
        for i in 0..=n {
            let y = at[1] - i as f64 * rh * mm;
            self.line(
                INK,
                [at[0], y],
                [at[0] + total, y],
                if i <= 1 || i == n { 0.35 } else { 0.13 },
            );
        }
        for x in &xs {
            self.line(INK, [*x, at[1]], [*x, at[1] - n as f64 * rh * mm], 0.18);
        }
        for (j, h) in heads.iter().enumerate() {
            self.text(INK, [xs[j] + 1.0 * mm, at[1] - rh * mm / 2.0], 2.2, h, Anchor::Left);
        }
        for (i, r) in rows.iter().enumerate() {
            for (j, c) in r.iter().enumerate() {
                self.text(
                    INK,
                    [xs[j] + 1.0 * mm, at[1] - (i as f64 + 1.5) * rh * mm],
                    2.0,
                    c,
                    Anchor::Left,
                );
            }
        }
        at[1] - n as f64 * rh * mm
    }

    /// 図枠と表題欄(内容の外接から余白をとる)
    pub fn title_block(&mut self, title: &str, no: &str, scale: f64) {
        let project = self.project.clone();
        let (lo, hi) = self.d.bounds();
        let m = 14.0 * self.mm;
        let (lo, hi) = ([lo[0] - m, lo[1] - m - 22.0 * self.mm], [hi[0] + m, hi[1] + m]);
        self.rect(INK, lo, hi, 0.5);
        let w = 110.0 * self.mm;
        let x0 = hi[0] - w;
        let y1 = lo[1] + 22.0 * self.mm;
        self.line(INK, [x0, lo[1]], [x0, y1], 0.35);
        self.line(INK, [x0, y1], [hi[0], y1], 0.35);
        self.line(INK, [x0, lo[1] + 11.0 * self.mm], [hi[0], lo[1] + 11.0 * self.mm], 0.18);
        self.text(
            INK,
            [x0 + 2.0 * self.mm, lo[1] + 16.5 * self.mm],
            4.0,
            title,
            Anchor::Left,
        );
        self.text(
            INK,
            [x0 + 2.0 * self.mm, lo[1] + 5.5 * self.mm],
            2.5,
            &format!("図番 {no}   縮尺 1:{scale:.0}   A3"),
            Anchor::Left,
        );
        self.text(
            INK,
            [lo[0] + 2.0 * self.mm, lo[1] + 11.0 * self.mm],
            2.5,
            &project,
            Anchor::Left,
        );
        self.text(
            INK,
            [lo[0] + 2.0 * self.mm, lo[1] + 5.0 * self.mm],
            2.2,
            "寸法は mm、標高は EL(m)。ライン番号は P-系統-呼び径-仕様-保温",
            Anchor::Left,
        );
    }
}

pub fn levels(doc: &Document) -> Vec<(String, f64)> {
    let mut v: Vec<(String, f64)> = doc
        .query::<(&Kind, &Name, &Elevation)>()
        .iter()
        .filter(|(k, ..)| **k == Kind::Level)
        .map(|(_, n, e)| (n.0.clone(), e.0))
        .collect();
    v.sort_by(|a, b| a.1.total_cmp(&b.1));
    v
}

pub fn fmt_el(z: f64) -> String {
    format!("EL {}{:.3}", if z >= 0.0 { "+" } else { "-" }, z.abs())
}

/// 通り芯 + 記号 + 通り芯間の寸法(下と左)
pub fn grids(p: &mut Pen, doc: &Document, lo: P2, hi: P2) {
    let mut xs = Vec::new();
    let mut ys = Vec::new();
    for (g, n) in doc.query::<(&GridLine, &Name)>().iter() {
        let vertical = (g.start[0] - g.end[0]).abs() < 1e-9;
        let (a, b) = if vertical {
            (
                [g.start[0], g.start[1].min(g.end[1])],
                [g.start[0], g.start[1].max(g.end[1])],
            )
        } else {
            (
                [g.start[0].min(g.end[0]), g.start[1]],
                [g.start[0].max(g.end[0]), g.start[1]],
            )
        };
        p.dash(GRAY, a, b, 0.15);
        let r = 4.0 * p.mm;
        let c = if vertical { [a[0], b[1] + r] } else { [a[0] - r, a[1]] };
        let _ = (lo, hi);
        p.circle(INK, c, r, 0.25);
        p.text(INK, c, 3.0, &n.0, Anchor::Center);
        if vertical {
            xs.push(g.start[0]);
        } else {
            ys.push(g.start[1]);
        }
    }
    xs.sort_by(f64::total_cmp);
    xs.dedup();
    ys.sort_by(f64::total_cmp);
    ys.dedup();
    let (y0, x0) = (lo[1] - 3.0, lo[0] - 3.0);
    for w in xs.windows(2) {
        p.dim([w[0], y0], [w[1], y0], [0.0, -1.0], 6.0);
    }
    if let (Some(a), Some(b)) = (xs.first(), xs.last())
        && xs.len() > 2
    {
        p.dim([*a, y0], [*b, y0], [0.0, -1.0], 14.0);
    }
    for w in ys.windows(2) {
        p.dim([x0, w[0]], [x0, w[1]], [-1.0, 0.0], 6.0);
    }
    if let (Some(a), Some(b)) = (ys.first(), ys.last())
        && ys.len() > 2
    {
        p.dim([x0, *a], [x0, *b], [-1.0, 0.0], 14.0);
    }
}

pub struct Item3 {
    pub id: ElementId,
    pub part: Part,
    pub kind: Kind,
    pub b: Aabb,
}

/// 形状のある部品の一覧(符号の並びで安定)
pub fn items(doc: &Document) -> Vec<Item3> {
    let mut v: Vec<Item3> = doc
        .query::<(&ElementId, &Part, &Kind, &Geometry)>()
        .iter()
        .map(|(i, p, k, g)| Item3 {
            id: *i,
            part: p.clone(),
            kind: *k,
            b: g.bounds,
        })
        .collect();
    v.sort_by_key(|x| x.id);
    v
}

fn xy(b: &Aabb) -> (P2, P2) {
    ([b.min[0], b.min[1]], [b.max[0], b.max[1]])
}

fn is_main(p: &Part) -> bool {
    EQUIP_CLASSES.contains(&p.cls.as_str())
}

fn center(b: &Aabb) -> P2 {
    [(b.min[0] + b.max[0]) / 2.0, (b.min[1] + b.max[1]) / 2.0]
}

/// 全体の外接(形状のある要素の平面)
pub fn extent(doc: &Document) -> (P2, P2) {
    let mut lo = [f64::INFINITY; 2];
    let mut hi = [f64::NEG_INFINITY; 2];
    for g in doc.query::<&Geometry>().iter() {
        for k in 0..2 {
            lo[k] = lo[k].min(g.bounds.min[k]);
            hi[k] = hi[k].max(g.bounds.max[k]);
        }
    }
    if lo[0] > hi[0] { ([0.0; 2], [1.0; 2]) } else { (lo, hi) }
}

const PLOT_SCALE: f64 = 200.0;
pub const PLAN_SCALE: f64 = 100.0;

/// 機器の平面形(縦の円筒は円、それ以外は矩形)
fn footprint(p: &mut Pen, it: &Item3, fill: u32, line: u32) {
    let (lo, hi) = xy(&it.b);
    let (w, h) = (hi[0] - lo[0], hi[1] - lo[1]);
    let tall = it.b.max[2] - it.b.min[2] > w.max(h) * 0.9
        && matches!(it.part.cls.as_str(), "column" | "reactor" | "tank" | "vdrum");
    if tall || it.part.cls == "tank" {
        let c = center(&it.b);
        p.disc(fill, Some(it.id), c, w.min(h) / 2.0);
        p.ring(line, c, w.min(h) / 2.0, 0.35, 48);
    } else {
        p.fill_rect(fill, Some(it.id), lo, hi);
        p.rect(line, lo, hi, 0.35);
    }
}

/// 配置図
pub fn plot_plan(doc: &Document) -> Drawing {
    let mut p = Pen::new(PLOT_SCALE).with_doc(doc);
    let its = items(doc);
    let (lo, hi) = extent(doc);
    let (bl_lo, bl_hi) = ([lo[0] - 4.0, lo[1] - 4.0], [hi[0] + 4.0, hi[1] + 4.0]);
    p.d.dashed(None, rgb(RED), [bl_lo[0], bl_lo[1]], [bl_hi[0], bl_lo[1]], 0.5 * p.mm);
    p.d.dashed(None, rgb(RED), [bl_hi[0], bl_lo[1]], bl_hi, 0.5 * p.mm);
    p.d.dashed(None, rgb(RED), bl_hi, [bl_lo[0], bl_hi[1]], 0.5 * p.mm);
    p.d.dashed(None, rgb(RED), [bl_lo[0], bl_hi[1]], bl_lo, 0.5 * p.mm);
    p.text(
        RED,
        [bl_lo[0], bl_hi[1] + 3.0 * p.mm],
        3.0,
        "BATTERY LIMIT(敷地境界)",
        Anchor::Left,
    );
    grids(&mut p, doc, bl_lo, bl_hi);
    // 構造と架台: 柱を小さな塗り、梁を細線で
    for it in its.iter().filter(|i| i.part.cls == "steel" && i.kind == Kind::Column) {
        let (a, b) = xy(&it.b);
        p.fill_rect(INK, Some(it.id), a, b);
    }
    for it in its.iter().filter(|i| i.part.cls == "foundation") {
        let (a, b) = xy(&it.b);
        p.dash(GRAY, a, [b[0], a[1]], 0.13);
        p.dash(GRAY, [b[0], a[1]], b, 0.13);
        p.dash(GRAY, b, [a[0], b[1]], 0.13);
        p.dash(GRAY, [a[0], b[1]], a, 0.13);
    }
    // 防油堤と電気室(壁の外接)
    for (cls, label, color) in [("bund", "防油堤 BUND", BLUE), ("eroom", "電気室 E-ROOM", GREEN)] {
        let ws: Vec<&Item3> = its.iter().filter(|i| i.part.cls == cls).collect();
        if let (Some(_), true) = (ws.first(), !ws.is_empty()) {
            let (mut a, mut b) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
            for w in &ws {
                for k in 0..2 {
                    a[k] = a[k].min(w.b.min[k]);
                    b[k] = b[k].max(w.b.max[k]);
                }
            }
            p.rect(color, a, b, 0.5);
            p.text(color, [a[0], b[1] + 2.0 * p.mm], 2.6, label, Anchor::Left);
        }
    }
    for it in its.iter().filter(|i| i.part.cls == "tray") {
        let (a, b) = xy(&it.b);
        p.dash(ORANGE, a, b, 0.2);
    }
    // 機器: 外形、符号、座標
    let o = lo;
    for it in its.iter().filter(|i| is_main(&i.part)) {
        footprint(&mut p, it, 0xe3ebf5, BLUE);
        let c = center(&it.b);
        p.text(BLUE, [c[0], c[1] + 1.0 * p.mm], 2.8, &it.part.tag, Anchor::Center);
        p.text(
            INK,
            [c[0], c[1] - 2.2 * p.mm],
            1.8,
            &format!("E{:.1} N{:.1}", c[0] - o[0], c[1] - o[1]),
            Anchor::Center,
        );
    }
    // 全体寸法(外形)
    p.dim([lo[0], bl_lo[1]], [hi[0], bl_lo[1]], [0.0, -1.0], 26.0);
    p.dim([bl_lo[0], lo[1]], [bl_lo[0], hi[1]], [-1.0, 0.0], 26.0);
    let mm = p.mm;
    north_arrow(&mut p, [bl_hi[0] - 10.0 * mm, bl_hi[1] - 18.0 * mm]);
    legend(&mut p, [bl_hi[0] + 6.0 * mm, bl_hi[1]]);
    p.title_block("配置図 PLOT PLAN", "PL-01", PLOT_SCALE);
    p.d
}

fn north_arrow(p: &mut Pen, at: P2) {
    let r = 6.0 * p.mm;
    p.circle(INK, at, r, 0.25);
    p.arrow(INK, [at[0], at[1] - r], [at[0], at[1] + r * 1.4], 3.0);
    p.text(INK, [at[0], at[1] + r * 1.4 + 3.0 * p.mm], 3.5, "N", Anchor::Center);
}

fn legend(p: &mut Pen, at: P2) {
    let mm = p.mm;
    let rows = [
        (BLUE, "機器(塔・槽・熱交・ポンプ)"),
        (INK, "鉄骨柱"),
        (GREEN, "電気室"),
        (BLUE, "防油堤"),
        (ORANGE, "ケーブルラック"),
        (RED, "BATTERY LIMIT"),
    ];
    p.text(INK, at, 3.0, "凡例", Anchor::Left);
    for (i, (c, t)) in rows.iter().enumerate() {
        let y = at[1] - (i as f64 + 1.5) * 5.0 * mm;
        p.line(*c, [at[0], y], [at[0] + 8.0 * mm, y], 0.5);
        p.text(INK, [at[0] + 10.0 * mm, y], 2.4, t, Anchor::Left);
    }
}

/// 各階平面図
pub fn plan_level(doc: &Document, level: &str) -> Option<Drawing> {
    let lv = levels(doc);
    let i = lv.iter().position(|l| l.0 == level)?;
    let (z0, z1) = (lv[i].1, lv.get(i + 1).map_or(lv[i].1 + 5.0, |n| n.1));
    let (band_lo, band_hi) = (z0 - 0.45, z1 - 0.2);
    let mut p = Pen::new(PLAN_SCALE).with_doc(doc);
    let its = items(doc);
    let inb = |b: &Aabb| b.max[2] > band_lo && b.min[2] < band_hi;
    // この階にある要素の平面の外接(図枠・通り芯の寸法の位置に使う)
    let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for it in its.iter().filter(|i| {
        inb(&i.b) && matches!(i.part.cls.as_str(), "steel" | "grating") || is_main_cls(&i.part.cls) && inb(&i.b)
    }) {
        for k in 0..2 {
            lo[k] = lo[k].min(it.b.min[k]);
            hi[k] = hi[k].max(it.b.max[k]);
        }
    }
    if lo[0] > hi[0] {
        (lo, hi) = extent(doc);
    }
    grids(&mut p, doc, lo, hi);
    for it in its.iter().filter(|i| inb(&i.b)) {
        let (a, b) = xy(&it.b);
        match (it.part.cls.as_str(), it.kind) {
            ("grating", _) => {
                if it.b.max[2] > z0 - 0.1 && it.b.max[2] < z1 - 0.5 {
                    p.fill_rect(0xdde2e8, Some(it.id), a, b);
                    p.d.hatch(
                        Some(it.id),
                        rgb(0xb5bec9),
                        &[vec![a, [b[0], a[1]], b, [a[0], b[1]]]],
                        1.5 * p.mm,
                        0.08 * p.mm,
                    );
                }
            }
            ("steel", Kind::Column) => p.fill_rect(INK, Some(it.id), a, b),
            ("steel", Kind::Beam) => {
                if (it.b.max[2] - z0).abs() < 0.6 {
                    p.rect(INK, a, b, 0.2);
                }
            }
            ("steel", Kind::Brace) => {}
            (cls, _) if is_main_cls(cls) => {
                footprint(&mut p, it, 0xe3ebf5, BLUE);
                let c = center(&it.b);
                p.text(BLUE, c, 2.8, &it.part.tag, Anchor::Center);
            }
            ("head" | "skirt" | "channel" | "saddle" | "leg" | "pump-part", _) => {}
            ("rail", _) => {
                if it.b.min[2] > z0 && it.b.max[2] < z0 + 1.3 {
                    p.line(GREEN, a, b, 0.13);
                }
            }
            ("stair-tread", _) => p.rect(GRAY, a, b, 0.1),
            ("wall", _) => p.fill_rect(0xcfd3d8, Some(it.id), a, b),
            ("foundation", _) => p.rect(GRAY, a, b, 0.1),
            ("ladder-rail", _) => p.rect(GRAY, a, b, 0.12),
            ("tray", _) => p.rect(ORANGE, a, b, 0.2),
            ("pipe", _) => {
                if let Some(pi) = doc.get::<PipeInfo>(it.id) {
                    let od = crate::build::od_mm(pi.dn) / 1e3;
                    let w = (od / p.mm).max(0.35);
                    let vertical = it.b.max[2] - it.b.min[2] > 0.5 && (b[0] - a[0]) < 0.3 && (b[1] - a[1]) < 0.3;
                    if vertical {
                        p.ring(BLUE, center(&it.b), od / 2.0 + 0.02, 0.3, 16);
                    } else {
                        p.line(BLUE, center_line(&it.b, a, b).0, center_line(&it.b, a, b).1, w);
                    }
                }
            }
            ("elbow" | "elbow-arc" | "tee" | "tap" | "reducer", _) => {}
            ("valve", _) => {
                let c = center(&it.b);
                p.disc(ORANGE, Some(it.id), c, 0.16);
            }
            ("instrument", _) => p.ring(RED, center(&it.b), 0.2, 0.2, 12),
            ("nozzle", _) => {}
            _ => {}
        }
    }
    // 部材符号(梁)と線番号の注記
    for it in its
        .iter()
        .filter(|i| i.part.cls == "steel" && i.kind == Kind::Beam && (i.b.max[2] - z0).abs() < 0.6)
    {
        let c = center(&it.b);
        let (a, b) = xy(&it.b);
        let horiz = (b[0] - a[0]) > (b[1] - a[1]);
        let _ = horiz;
        p.text(GRAY, c, 1.6, &it.part.tag, Anchor::Center);
    }
    let mut tagged = std::collections::BTreeSet::new();
    for it in its.iter().filter(|i| i.part.cls == "pipe" && inb(&i.b)) {
        if let Some(pi) = doc.get::<PipeInfo>(it.id)
            && tagged.insert(pi.line.clone())
            && let Some(l) = doc.get::<Line>(it.id)
        {
            let m = [(l.start[0] + l.end[0]) / 2.0, (l.start[1] + l.end[1]) / 2.0];
            p.text(
                BLUE,
                [m[0], m[1] + 0.7],
                1.6,
                &format!("{} EL{:+.2}", pi.line, l.start[2]),
                Anchor::Center,
            );
        }
    }
    p.text(
        INK,
        [lo[0], lo[1] - 26.0 * p.mm],
        5.0,
        &format!("{level}({}) 平面図", fmt_el(z0)),
        Anchor::Left,
    );
    north_arrow(&mut p, [hi[0] + 6.0, hi[1] + 6.0]);
    p.title_block(&format!("{level} 平面図"), &format!("PL-{:02}", i + 2), PLAN_SCALE);
    Some(p.d)
}

fn center_line(b: &Aabb, a: P2, c: P2) -> (P2, P2) {
    // 外接箱の対角のうち長い向きの中心線(水平の直管は x か y に沿う)
    let (w, h) = (c[0] - a[0], c[1] - a[1]);
    let m = center(b);
    if w >= h {
        ([a[0], m[1]], [c[0], m[1]])
    } else {
        ([m[0], a[1]], [m[0], c[1]])
    }
}

fn is_main_cls(c: &str) -> bool {
    EQUIP_CLASSES.contains(&c)
}

/// 立面図(`dir` は s: 南から見る(x が右)、e: 東から見る(y が右))
pub fn elevation(doc: &Document, dir: char) -> Drawing {
    let mut p = Pen::new(PLAN_SCALE).with_doc(doc);
    let its = items(doc);
    let h = |b: &Aabb| -> (f64, f64) {
        if dir == 'e' {
            (b.min[1], b.max[1])
        } else {
            (b.min[0], b.max[0])
        }
    };
    let (lo, hi) = extent(doc);
    let (x0, x1) = if dir == 'e' { (lo[1], hi[1]) } else { (lo[0], hi[0]) };
    let zmax = its.iter().map(|i| i.b.max[2]).fold(0.0, f64::max);
    // 地盤と標高線
    p.line(INK, [x0 - 4.0, 0.0], [x1 + 4.0, 0.0], 0.6);
    p.text(INK, [x1 + 5.0, 0.0], 2.6, "GL ±0.000", Anchor::Left);
    for (n, z) in levels(doc).into_iter().filter(|l| l.1 > 0.0) {
        p.dash(GRAY, [x0 - 4.0, z], [x1 + 4.0, z], 0.15);
        p.text(INK, [x1 + 5.0, z], 2.6, &format!("{n} {}", fmt_el(z)), Anchor::Left);
    }
    // 奥行きの順(遠い方から)に描く
    let depth = |b: &Aabb| {
        if dir == 'e' {
            -(b.min[0] + b.max[0])
        } else {
            b.min[1] + b.max[1]
        }
    };
    let mut order: Vec<&Item3> = its.iter().filter(|i| !is_detail(&i.part.cls)).collect();
    order.sort_by(|a, b| depth(&b.b).total_cmp(&depth(&a.b)));
    for it in order {
        let (a, b) = h(&it.b);
        let (z0, z1) = (it.b.min[2], it.b.max[2]);
        let (lo2, hi2) = ([a, z0], [b, z1]);
        match (it.part.cls.as_str(), it.kind) {
            ("steel", Kind::Brace) => {
                if let Some(l) = doc.get::<Line>(it.id) {
                    let f = |q: [f64; 3]| if dir == 'e' { q[1] } else { q[0] };
                    p.line(GRAY, [f(l.start), l.start[2]], [f(l.end), l.end[2]], 0.25);
                }
            }
            ("steel", _) => {
                p.fill_rect(0xf2f4f6, Some(it.id), lo2, hi2);
                p.rect(INK, lo2, hi2, 0.2);
            }
            (c, _) if is_main_cls(c) || matches!(c, "head" | "skirt" | "saddle" | "leg" | "channel" | "pump-part") => {
                p.fill_rect(0xe3ebf5, Some(it.id), lo2, hi2);
                p.rect(BLUE, lo2, hi2, 0.3);
                if is_main_cls(c) && it.b.max[2] - it.b.min[2] > 2.0 {
                    p.text(
                        BLUE,
                        [(a + b) / 2.0, z0 + (z1 - z0) / 2.0],
                        2.6,
                        &it.part.tag,
                        Anchor::Center,
                    );
                }
            }
            ("pipe", _) => p.line(
                ORANGE,
                [(a + b) / 2.0 - (b - a) / 2.0, (z0 + z1) / 2.0],
                [(a + b) / 2.0 + (b - a) / 2.0, (z0 + z1) / 2.0],
                0.3,
            ),
            ("grating", _) => p.line(GRAY, [a, z1], [b, z1], 0.35),
            ("bund" | "foundation" | "eroom", _) => p.rect(GRAY, lo2, hi2, 0.2),
            _ => {}
        }
    }
    // 高さ寸法(右)
    let mut zs: Vec<f64> = levels(doc).into_iter().map(|l| l.1).collect();
    zs.sort_by(f64::total_cmp);
    for w in zs.windows(2) {
        p.dim([x0 - 4.0, w[0]], [x0 - 4.0, w[1]], [-1.0, 0.0], 6.0);
    }
    if zs.len() > 2 {
        p.dim(
            [x0 - 4.0, zs[0]],
            [x0 - 4.0, *zs.last().unwrap_or(&0.0)],
            [-1.0, 0.0],
            16.0,
        );
    }
    p.text(
        INK,
        [x0, zmax + 3.0],
        4.0,
        if dir == 'e' { "東立面図" } else { "南立面図" },
        Anchor::Left,
    );
    p.title_block(
        if dir == 'e' {
            "東立面図 ELEVATION E"
        } else {
            "南立面図 ELEVATION S"
        },
        if dir == 'e' { "EL-02" } else { "EL-01" },
        PLAN_SCALE,
    );
    p.d
}

fn is_detail(c: &str) -> bool {
    matches!(
        c,
        "rail-post"
            | "rail"
            | "toeplate"
            | "stair-tread"
            | "stair-stringer"
            | "ladder-rung"
            | "ladder-rail"
            | "ladder-cage"
            | "elbow"
            | "elbow-arc"
            | "tee"
            | "tap"
            | "reducer"
            | "valve-op"
            | "support"
            | "tray-support"
            | "nozzle-flange"
            | "instrument"
            | "wall"
    )
}

/// 図面の一覧(キー、題名)
pub fn sheet_keys(doc: &Document) -> Vec<(String, String)> {
    let mut v = vec![("plot".to_string(), "配置図".to_string())];
    for (n, _) in levels(doc) {
        v.push((format!("plan:{n}"), format!("{n} 平面図")));
    }
    v.push(("elev:s".into(), "南立面図".into()));
    v.push(("elev:e".into(), "東立面図".into()));
    v.push(("pid".into(), "P&ID".into()));
    v.push(("found".into(), "基礎伏図".into()));
    v.push(("steel".into(), "鉄骨詳細図".into()));
    v.push(("equip".into(), "機器リスト".into()));
    v.push(("lines".into(), "配管リスト".into()));
    v.push(("mto".into(), "配管 MTO".into()));
    for l in line_list(doc) {
        v.push((format!("iso:{}", l.no), format!("配管アイソメ {}", l.no)));
    }
    v
}

/// 図面 1 枚。`key` は [`sheet_keys`] のもの
pub fn drawing(doc: &Document, key: &str) -> Option<Drawing> {
    let (k, arg) = key.split_once(':').unwrap_or((key, ""));
    Some(match k {
        "plot" => plot_plan(doc),
        "plan" => plan_level(doc, arg)?,
        "elev" => elevation(doc, arg.chars().next().unwrap_or('s')),
        "pid" => crate::draw2::pid(doc),
        "found" => crate::draw2::foundation(doc),
        "steel" => crate::draw2::steel_detail(doc),
        "equip" => crate::draw2::equip_sheet(doc),
        "lines" => crate::draw2::lines_sheet(doc),
        "mto" => crate::draw2::mto_sheet(doc),
        "iso" => crate::draw2::iso(doc, arg)?,
        _ => return None,
    })
}

pub fn items_of(d: Drawing) -> Vec<Item> {
    d.items
}

pub fn dist3(a: [f64; 3], b: [f64; 3]) -> f64 {
    len(sub(a, b))
}
