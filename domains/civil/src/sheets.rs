//! 施工図の図面一式(M14)。座標は m で、`S::t` = 紙の 1 mm の長さ(縮尺 1:1000 なら 1 m)。橋梁・配筋・擁壁・排水は `sheets2`。

use std::path::Path;

use daidalos_command::CommandError;
use daidalos_view::{Anchor, Drawing, Item};
use serde_json::json;

use crate::cmd::{R, fail, text};
use crate::tin::contours;
use crate::{Road, align, road, sheets2, works};

/// 図面の墨。ビューアは `daidalos_view::plan::INK` と同じ色をテーマの文字色に置き換えるので、同じ式で作る
pub const INK_C: [f32; 4] = [0x1d as f32 / 255.0, 0x21 as f32 / 255.0, 0x26 as f32 / 255.0, 1.0];
pub const RED: [f32; 4] = [0.85, 0.12, 0.1, 1.0];
pub const BLUE: [f32; 4] = [0.1, 0.3, 0.8, 1.0];
pub const GRAY: [f32; 4] = [0.55, 0.57, 0.6, 1.0];
pub const LIGHT: [f32; 4] = [0.8, 0.82, 0.85, 1.0];
pub const BROWN: [f32; 4] = [0.55, 0.38, 0.22, 1.0];
pub const GREEN: [f32; 4] = [0.15, 0.55, 0.3, 1.0];
pub const ORANGE: [f32; 4] = [0.9, 0.5, 0.1, 1.0];
pub const CUT_C: [f32; 4] = [0.97, 0.78, 0.6, 1.0];
pub const FILL_C: [f32; 4] = [0.7, 0.88, 0.72, 1.0];
pub const CONC: [f32; 4] = [0.82, 0.83, 0.85, 1.0];

/// 図面の種類: (id, 図名)
pub const KINDS: [(&str, &str); 9] = [
    ("plan", "平面図"),
    ("profile", "縦断図"),
    ("cross", "横断図"),
    ("earth", "土工数量表・土積曲線"),
    ("bridge", "橋梁一般図"),
    ("rebar", "配筋図(床版・橋脚)"),
    ("wall", "擁壁構造図"),
    ("drain", "排水構造図"),
    ("table", "座標表・測点表"),
];

pub type P = [f64; 2];

/// 図面を組み立てる道具。`t` = 紙の 1 mm の長さ
pub struct S {
    pub d: Drawing,
    pub t: f64,
    /// 表題欄の工事名・脚注
    pub title: String,
    pub note: String,
}

impl S {
    pub fn new(t: f64) -> S {
        S {
            d: Drawing::default(),
            t,
            title: String::new(),
            note: String::new(),
        }
    }

    /// 工事名・脚注を `r` から取る
    pub fn road(mut self, r: &Road) -> S {
        self.title = r.title.clone();
        self.note = r.note.clone();
        self
    }

    /// 線(太さは紙の mm)
    pub fn ln(&mut self, c: [f32; 4], a: P, b: P, mm: f64) {
        self.d.line(None, c, a, b, mm * self.t);
    }

    pub fn dash(&mut self, c: [f32; 4], a: P, b: P, mm: f64) {
        self.d.dashed(None, c, a, b, mm * self.t);
    }

    pub fn poly(&mut self, c: [f32; 4], pts: &[P], mm: f64) {
        for w in pts.windows(2) {
            self.ln(c, w[0], w[1], mm);
        }
    }

    pub fn ring(&mut self, c: [f32; 4], pts: &[P], mm: f64) {
        for i in 0..pts.len() {
            self.ln(c, pts[i], pts[(i + 1) % pts.len()], mm);
        }
    }

    pub fn fill(&mut self, c: [f32; 4], pts: Vec<P>) {
        self.d.fill(None, c, vec![pts]);
    }

    /// 穴あきの塗り(外周と穴)
    pub fn fill_hole(&mut self, c: [f32; 4], outer: Vec<P>, hole: Vec<P>) {
        self.d.fill(None, c, vec![outer, hole]);
    }

    pub fn rect(&mut self, c: [f32; 4], lo: P, hi: P, mm: f64) {
        self.ring(c, &[lo, [hi[0], lo[1]], hi, [lo[0], hi[1]]], mm);
    }

    pub fn circle(&mut self, c: [f32; 4], p: P, r_mm: f64, mm: f64) {
        self.d.circle(None, c, p, r_mm * self.t, mm * self.t);
    }

    /// 文字(高さは紙の mm、中央)
    pub fn tx(&mut self, c: [f32; 4], p: P, mm: f64, s: &str) {
        self.d.text(c, p, mm * self.t, s, Anchor::Center);
    }

    pub fn tl(&mut self, c: [f32; 4], p: P, mm: f64, s: &str) {
        self.d.text(c, p, mm * self.t, s, Anchor::Left);
    }

    /// 水平の寸法線(y に引き、上に文字)
    pub fn dim_h(&mut self, x0: f64, x1: f64, y: f64, label: &str) {
        let t = self.t;
        self.ln(INK_C, [x0, y], [x1, y], 0.18);
        for x in [x0, x1] {
            self.ln(INK_C, [x, y - 1.5 * t], [x, y + 1.5 * t], 0.18);
            self.ln(INK_C, [x - 0.8 * t, y - 0.8 * t], [x + 0.8 * t, y + 0.8 * t], 0.35);
        }
        self.tx(INK_C, [(x0 + x1) / 2.0, y + 2.4 * t], 2.5, label);
    }

    /// 鉛直の寸法線(x に引き、右に文字)
    pub fn dim_v(&mut self, y0: f64, y1: f64, x: f64, label: &str) {
        let t = self.t;
        self.ln(INK_C, [x, y0], [x, y1], 0.18);
        for y in [y0, y1] {
            self.ln(INK_C, [x - 1.5 * t, y], [x + 1.5 * t, y], 0.18);
            self.ln(INK_C, [x - 0.8 * t, y - 0.8 * t], [x + 0.8 * t, y + 0.8 * t], 0.35);
        }
        self.tl(INK_C, [x + 1.8 * t, (y0 + y1) / 2.0], 2.5, label);
    }

    /// 表。左上 `org`、列幅・行高は紙の mm。先頭行は見出し(薄い塗り)
    pub fn table(&mut self, org: P, cols: &[f64], rh: f64, rows: &[Vec<String>], mm: f64) -> f64 {
        let t = self.t;
        let w: f64 = cols.iter().sum();
        for (i, row) in rows.iter().enumerate() {
            let y = org[1] - i as f64 * rh * t;
            if i == 0 {
                self.fill(
                    [0.9, 0.92, 0.95, 1.0],
                    vec![
                        [org[0], y],
                        [org[0] + w * t, y],
                        [org[0] + w * t, y - rh * t],
                        [org[0], y - rh * t],
                    ],
                );
            }
            self.ln(GRAY, [org[0], y], [org[0] + w * t, y], 0.15);
            let mut x = org[0];
            for (j, cell) in row.iter().enumerate() {
                self.tx(INK_C, [x + cols[j] * t / 2.0, y - rh * t / 2.0], mm, cell);
                x += cols[j] * t;
            }
        }
        let yb = org[1] - rows.len() as f64 * rh * t;
        self.ln(GRAY, [org[0], yb], [org[0] + w * t, yb], 0.15);
        let mut x = org[0];
        for c in cols.iter().chain(std::iter::once(&0.0)) {
            self.ln(GRAY, [x, org[1]], [x, yb], 0.15);
            x += c * t;
        }
        yb
    }

    /// 枠と表題欄。図の範囲を囲む
    pub fn frame(&mut self, title: &str, no: &str, scale: &str) -> Vec<Item> {
        let t = self.t;
        let (proj, foot) = (self.title.clone(), self.note.clone());
        let (lo, hi) = self.d.bounds();
        let (x0, x1) = (lo[0] - 14.0 * t, hi[0].max(lo[0] + 190.0 * t) + 40.0 * t);
        let (y1, y0) = (hi[1] + 14.0 * t, lo[1] - 50.0 * t);
        self.rect(INK_C, [x0, y0], [x1, y1], 0.7);
        self.rect(INK_C, [x0 + 4.0 * t, y0 + 4.0 * t], [x1 - 4.0 * t, y1 - 4.0 * t], 0.25);
        let (bx, by) = (x1 - 4.0 * t - 190.0 * t, y0 + 4.0 * t);
        self.rect(INK_C, [bx, by], [x1 - 4.0 * t, by + 40.0 * t], 0.5);
        self.ln(INK_C, [bx, by + 20.0 * t], [x1 - 4.0 * t, by + 20.0 * t], 0.25);
        self.ln(INK_C, [bx + 105.0 * t, by], [bx + 105.0 * t, by + 20.0 * t], 0.25);
        self.ln(INK_C, [bx + 150.0 * t, by], [bx + 150.0 * t, by + 20.0 * t], 0.25);
        self.tl(GRAY, [bx + 3.0 * t, by + 36.0 * t], 2.5, "工事名");
        self.tl(
            INK_C,
            [bx + 3.0 * t, by + 28.0 * t],
            4.0,
            &proj,
        );
        self.tl(GRAY, [bx + 3.0 * t, by + 16.0 * t], 2.5, "図名");
        self.tl(INK_C, [bx + 3.0 * t, by + 8.0 * t], 5.0, title);
        self.tl(GRAY, [bx + 108.0 * t, by + 16.0 * t], 2.5, "縮尺");
        self.tl(INK_C, [bx + 108.0 * t, by + 8.0 * t], 3.0, scale);
        self.tl(GRAY, [bx + 153.0 * t, by + 16.0 * t], 2.5, "図面番号");
        self.tl(INK_C, [bx + 153.0 * t, by + 8.0 * t], 4.0, no);
        self.tl(
            GRAY,
            [x0 + 8.0 * t, y0 + 8.0 * t],
            2.5,
            &foot,
        );
        std::mem::take(&mut self.d.items)
    }
}

/// 線分を矩形に切る(Liang–Barsky)
pub fn clip(a: P, b: P, lo: P, hi: P) -> Option<(P, P)> {
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    let d = [b[0] - a[0], b[1] - a[1]];
    for (p, q) in [
        (-d[0], a[0] - lo[0]),
        (d[0], hi[0] - a[0]),
        (-d[1], a[1] - lo[1]),
        (d[1], hi[1] - a[1]),
    ] {
        if p == 0.0 {
            if q < 0.0 {
                return None;
            }
        } else {
            let r = q / p;
            if p < 0.0 {
                t0 = t0.max(r);
            } else {
                t1 = t1.min(r);
            }
        }
    }
    (t0 <= t1).then(|| {
        (
            [a[0] + d[0] * t0, a[1] + d[1] * t0],
            [a[0] + d[0] * t1, a[1] + d[1] * t1],
        )
    })
}

/// 起点から `s` の計画高。縦断の範囲の外は端の高さにそろえる
pub fn zc(r: &Road, s: f64) -> f64 {
    let v = &r.profile.pvis;
    let sta = (r.align.sta0 + s).clamp(v.first().map_or(0.0, |p| p.sta), v.last().map_or(0.0, |p| p.sta));
    align::elevation(&r.profile, sta).unwrap_or(0.0)
}

pub fn sys_color(sys: &str) -> [f32; 4] {
    match sys {
        "ガス" => [0.9, 0.7, 0.0, 1.0],
        "上水" => BLUE,
        "下水" => BROWN,
        _ => GREEN,
    }
}

// ---------------------------------------------------------------- 平面図(1:1000)

fn plan(doc: &daidalos_core::Document, r: &Road) -> Vec<Item> {
    use daidalos_core::ElementId;
    use daidalos_core::components::{Category, Kind, Name};
    use daidalos_testkit::{Diameter, Line, System};
    let mut s = S::new(1.0).road(r);
    let t = s.t;
    let (lo, hi) = r.ground.bounds();
    // 等高線(1 m 細、5 m 太 + 標高)
    for (z, a, b) in contours(&r.ground.tin, 1.0) {
        let idx = (z.round() as i64) % 5 == 0;
        s.ln([0.72, 0.6, 0.48, 1.0], a, b, if idx { 0.25 } else { 0.1 });
    }
    let mut seen = std::collections::HashSet::new();
    for (z, a, _) in contours(&r.ground.tin, 5.0) {
        let cell = ((a[0] / 80.0) as i64, (a[1] / 80.0) as i64, z as i64);
        if seen.insert(cell) {
            s.tx(BROWN, a, 2.0, &format!("{z:.0}"));
        }
    }
    // 道路: 切盛の範囲(法尻)と路肩
    let edge = |o: f64| -> Vec<P> { r.sections.iter().map(|x| r.align.point_at(x.s, o)).collect() };
    let toe = |side: usize| -> Vec<P> {
        r.sections
            .iter()
            .map(|x| {
                let o = if side == 0 {
                    x.design[0][0]
                } else {
                    x.design[x.design.len() - 1][0]
                };
                r.align.point_at(x.s, o)
            })
            .collect()
    };
    for i in 0..r.sections.len() - 1 {
        let (a, b) = (&r.sections[i], &r.sections[i + 1]);
        let col = if (a.cut + b.cut) > (a.fill + b.fill) {
            CUT_C
        } else {
            FILL_C
        };
        let (l, rt) = (toe(0), toe(1));
        s.fill([col[0], col[1], col[2], 0.55], vec![l[i], l[i + 1], rt[i + 1], rt[i]]);
    }
    s.poly(GRAY, &toe(0), 0.2);
    s.poly(GRAY, &toe(1), 0.2);
    let e = r.corridor.lane + r.corridor.shoulder;
    s.poly(INK_C, &edge(-e), 0.35);
    s.poly(INK_C, &edge(e), 0.35);
    s.poly(INK_C, &edge(-r.corridor.lane), 0.15);
    s.poly(INK_C, &edge(r.corridor.lane), 0.15);
    s.poly(RED, &r.align.polyline(2.0), 0.5);
    // 測点
    for (k, st) in r.align.stations().into_iter().enumerate() {
        let (a, b) = (r.align.point_at(st, -e - 3.0 * t), r.align.point_at(st, e + 3.0 * t));
        s.ln(INK_C, a, b, 0.15);
        if k % 5 == 0 || st == r.align.length {
            let p = r.align.point_at(st, e + 12.0 * t);
            s.tx(INK_C, p, 2.5, &r.align.label(st));
        }
    }
    for k in &r.align.keys {
        s.circle(RED, k.p, 0.8, 0.25);
        let p = r.align.point_at(k.s, -(e + 14.0 * t));
        s.tx(RED, p, 2.2, &format!("{} {}", k.name, r.align.label(k.s)));
    }
    // 構造物
    for b in &r.bridges {
        let side = |o: f64| -> Vec<P> {
            let m = ((b.to - b.from) / 2.0).ceil() as usize;
            (0..=m)
                .map(|i| r.align.point_at(b.from + (b.to - b.from) * i as f64 / m as f64, o))
                .collect()
        };
        let (l, rt) = (side(-b.width / 2.0), side(b.width / 2.0));
        let mut ring = l.clone();
        ring.extend(rt.iter().rev());
        s.fill([0.4, 0.5, 0.75, 0.5], ring);
        s.poly(BLUE, &l, 0.5);
        s.poly(BLUE, &rt, 0.5);
        for (i, st) in works::supports(b).iter().enumerate() {
            let (a, c) = (
                r.align.point_at(*st, -b.width / 2.0 - 2.0 * t),
                r.align.point_at(*st, b.width / 2.0 + 2.0 * t),
            );
            s.ln(BLUE, a, c, 0.9);
            let name = if i == 0 {
                "A1".to_string()
            } else if i == b.spans.len() {
                "A2".into()
            } else {
                format!("P{i}")
            };
            s.tx(BLUE, r.align.point_at(*st, -b.width / 2.0 - 7.0 * t), 2.5, &name);
        }
        s.tx(
            BLUE,
            r.align.point_at((b.from + b.to) / 2.0, b.width / 2.0 + 9.0 * t),
            3.0,
            &format!("{} L = {:.1} m", b.name, b.to - b.from),
        );
    }
    for w in &r.walls {
        let o = w.side * (e + 0.4);
        let m = ((w.to - w.from) / 2.0).ceil() as usize;
        let pts: Vec<P> = (0..=m)
            .map(|i| r.align.point_at(w.from + (w.to - w.from) * i as f64 / m as f64, o))
            .collect();
        s.poly(ORANGE, &pts, 1.2);
        s.tx(
            ORANGE,
            r.align.point_at((w.from + w.to) / 2.0, w.side * (e + 8.0 * t)),
            2.5,
            &format!("擁壁({}) H={:.1} L={:.0} m", w.kind, w.h, w.to - w.from),
        );
    }
    for (id, k, cat, l) in doc.query::<(&ElementId, &Kind, &Category, &Line)>().iter() {
        match (k, cat.0.as_str()) {
            (Kind::Wall, "カルバート") if doc.get::<Name>(*id).is_some_and(|n| n.0.ends_with("底版")) => {
                s.ln(GREEN, [l.start[0], l.start[1]], [l.end[0], l.end[1]], 1.6);
                s.tx(GREEN, [l.start[0], l.start[1]], 2.5, "BC");
            }
            (Kind::Pipe, _) => {
                let sys = doc.get::<System>(*id).map_or(String::new(), |x| x.0.clone());
                let dia = doc.get::<Diameter>(*id).map_or(0.0, |d| d.0);
                s.dash(
                    sys_color(&sys),
                    [l.start[0], l.start[1]],
                    [l.end[0], l.end[1]],
                    0.35 + dia,
                );
            }
            (Kind::Equipment, "照明") => {
                if let Some(tr) = doc.get::<daidalos_core::components::Transform>(*id) {
                    s.circle(ORANGE, [tr.translation[0], tr.translation[1]], 1.0, 0.3);
                }
            }
            _ => {}
        }
    }
    for h in works::utility_clashes(doc, 0.3) {
        let p = [h.at[0], h.at[1]];
        s.ln(
            RED,
            [p[0] - 3.0 * t, p[1] - 3.0 * t],
            [p[0] + 3.0 * t, p[1] + 3.0 * t],
            0.5,
        );
        s.ln(
            RED,
            [p[0] - 3.0 * t, p[1] + 3.0 * t],
            [p[0] + 3.0 * t, p[1] - 3.0 * t],
            0.5,
        );
    }
    // 方位・縮尺・凡例・座標格子
    let (nx, ny) = (hi[0] + 25.0, hi[1] - 20.0);
    s.ln(INK_C, [nx, ny - 14.0], [nx, ny + 14.0], 0.5);
    s.ln(INK_C, [nx - 4.0, ny + 5.0], [nx, ny + 14.0], 0.5);
    s.ln(INK_C, [nx + 4.0, ny + 5.0], [nx, ny + 14.0], 0.5);
    s.tx(INK_C, [nx, ny + 19.0], 4.0, "N");
    let mut g = (lo[0] / 100.0).ceil() * 100.0;
    while g <= hi[0] {
        s.ln(GRAY, [g, lo[1]], [g, lo[1] - 2.5 * t], 0.2);
        s.tx(GRAY, [g, lo[1] - 6.0 * t], 2.2, &format!("X={g:.0}"));
        g += 100.0;
    }
    let mut g = (lo[1] / 100.0).ceil() * 100.0;
    while g <= hi[1] {
        s.ln(GRAY, [lo[0], g], [lo[0] - 2.5 * t, g], 0.2);
        s.tl(GRAY, [lo[0] - 24.0 * t, g], 2.2, &format!("Y={g:.0}"));
        g += 100.0;
    }
    let sb = [hi[0] + 5.0, lo[1] + 15.0];
    s.ln(INK_C, sb, [sb[0] + 100.0, sb[1]], 0.6);
    for k in 0..=2 {
        s.ln(
            INK_C,
            [sb[0] + 50.0 * k as f64, sb[1]],
            [sb[0] + 50.0 * k as f64, sb[1] + 3.0],
            0.4,
        );
    }
    s.tx(INK_C, [sb[0] + 50.0, sb[1] + 7.0], 2.5, "0     50    100 m");
    let lg = [hi[0] + 5.0, lo[1] + 60.0];
    for (i, (c, n)) in [
        (RED, "道路中心線"),
        (BLUE, "橋梁"),
        (ORANGE, "擁壁・照明"),
        (GREEN, "カルバート・雨水管"),
        (sys_color("ガス"), "ガス管"),
        (sys_color("上水"), "上水管"),
        (sys_color("下水"), "下水管"),
    ]
    .iter()
    .enumerate()
    {
        let y = lg[1] + i as f64 * 6.0;
        s.ln(*c, [lg[0], y], [lg[0] + 10.0, y], 0.8);
        s.tl(INK_C, [lg[0] + 12.0, y], 2.5, n);
    }
    s.tl(
        INK_C,
        [lo[0], hi[1] + 8.0 * t],
        5.0,
        "平面図(等高線 1 m、橙 = 切土、緑 = 盛土)",
    );
    s.frame("平面図", "C-01", "1:1000")
}

// ---------------------------------------------------------------- 縦断図(H 1:1000、V 1:200)

fn profile(r: &Road) -> Vec<Item> {
    let mut s = S::new(1.0).road(r);
    let t = s.t;
    let ve = 5.0;
    let sta: Vec<f64> = (0..=(r.align.length / 2.0).ceil() as usize)
        .map(|i| (i as f64 * 2.0).min(r.align.length))
        .collect();
    let gr: Vec<(f64, f64)> = sta
        .iter()
        .filter_map(|&x| {
            let p = r.align.at(x).0;
            r.ground.z(p[0], p[1]).map(|z| (x, z))
        })
        .collect();
    let de: Vec<(f64, f64)> = sta.iter().map(|&x| (x, zc(r, x))).collect();
    let all: Vec<f64> = gr.iter().chain(&de).map(|x| x.1).collect();
    let zmin = (all.iter().cloned().fold(f64::INFINITY, f64::min) - 3.0).floor();
    let zmax = (all.iter().cloned().fold(f64::NEG_INFINITY, f64::max) + 3.0).ceil();
    let xy = |x: f64, z: f64| [x, (z - zmin) * ve];
    let mut z = zmin;
    while z <= zmax + 1e-9 {
        s.ln(LIGHT, xy(0.0, z), xy(r.align.length, z), 0.12);
        s.tx(GRAY, [-8.0 * t, xy(0.0, z)[1]], 2.5, &format!("{z:.0}"));
        z += 5.0;
    }
    // 切盛の塗り
    for k in 0..gr.len().min(de.len()) - 1 {
        let c = if gr[k].1 + gr[k + 1].1 > de[k].1 + de[k + 1].1 {
            CUT_C
        } else {
            FILL_C
        };
        s.fill(
            [c[0], c[1], c[2], 0.7],
            vec![
                xy(gr[k].0, gr[k].1),
                xy(gr[k + 1].0, gr[k + 1].1),
                xy(de[k + 1].0, de[k + 1].1),
                xy(de[k].0, de[k].1),
            ],
        );
    }
    s.poly(INK_C, &gr.iter().map(|p| xy(p.0, p.1)).collect::<Vec<_>>(), 0.35);
    s.poly(RED, &de.iter().map(|p| xy(p.0, p.1)).collect::<Vec<_>>(), 0.7);
    // PVI・縦断曲線・勾配
    let n = r.profile.pvis.len();
    for (j, p) in r.profile.pvis.iter().enumerate() {
        let st = p.sta - r.align.sta0;
        if st < -1e-6 || st > r.align.length + 1e-6 {
            continue;
        }
        s.ln(RED, xy(st, p.z), xy(st, p.z + 6.0 / ve * 5.0), 0.25);
        s.tx(
            RED,
            [st, xy(st, p.z)[1] + 38.0 * t],
            2.3,
            &format!("PVI {} EL {:.2}", r.align.label(st), p.z),
        );
        if p.curve > 0.0 && j > 0 && j < n - 1 {
            let (a, b) = (st - p.curve / 2.0, st + p.curve / 2.0);
            s.ln(RED, xy(a, zc(r, a)), xy(a, zc(r, a) - 4.0), 0.3);
            s.ln(RED, xy(b, zc(r, b)), xy(b, zc(r, b) - 4.0), 0.3);
            s.tx(
                RED,
                [st, xy(st, p.z)[1] - 24.0 * t],
                2.3,
                &format!(
                    "縦断曲線 VCL = {:.0} m  (BVC {} / EVC {})",
                    p.curve,
                    r.align.label(a),
                    r.align.label(b)
                ),
            );
        }
    }
    for (a, b, g) in align::grades(&r.profile) {
        let (sa, sb) = ((a - r.align.sta0).max(0.0), (b - r.align.sta0).min(r.align.length));
        if sb <= sa {
            continue;
        }
        let m = (sa + sb) / 2.0;
        s.tx(
            RED,
            [m, xy(m, zc(r, m))[1] - 14.0 * t],
            2.5,
            &format!("i = {g:+.2}%  L = {:.1} m", b - a),
        );
    }
    // 構造物
    for b in &r.bridges {
        let gh = works::dims(&b.girder).first().copied().unwrap_or(1.5);
        let (a, c) = (b.from, b.to);
        let mut top = vec![];
        let mut bot = vec![];
        let m = ((c - a) / 2.0).ceil() as usize;
        for i in 0..=m {
            let x = a + (c - a) * i as f64 / m as f64;
            top.push(xy(x, zc(r, x)));
            bot.push(xy(x, zc(r, x) - b.pave_t - b.deck_t - gh));
        }
        let mut ring = top.clone();
        ring.extend(bot.iter().rev());
        s.fill([0.4, 0.5, 0.75, 0.6], ring);
        for (i, st) in works::supports(b).iter().enumerate() {
            let foot = b.foot.get(i).copied().unwrap_or(zmin);
            let zb = zc(r, *st) - b.pave_t - b.deck_t - gh;
            let w = if i == 0 || i == b.spans.len() { 3.0 } else { 1.4 };
            s.fill(
                CONC,
                vec![
                    xy(st - w / 2.0, foot),
                    xy(st + w / 2.0, foot),
                    xy(st + w / 2.0, zb),
                    xy(st - w / 2.0, zb),
                ],
            );
            s.rect(INK_C, xy(st - w / 2.0, foot), xy(st + w / 2.0, zb), 0.3);
            let name = if i == 0 {
                "A1".to_string()
            } else if i == b.spans.len() {
                "A2".into()
            } else {
                format!("P{i}")
            };
            s.tx(BLUE, [*st, xy(*st, foot)[1] - 6.0 * t], 2.5, &name);
        }
        s.tx(
            BLUE,
            [(a + c) / 2.0, xy(a, zc(r, a))[1] + 12.0 * t],
            3.0,
            &format!("{}  L = {:.1} m  鋼 {} 径間連続 2 主桁", b.name, c - a, b.spans.len()),
        );
    }
    for w in &r.walls {
        let y = xy(0.0, zmin)[1] + 4.0 * t;
        s.ln(ORANGE, [w.from, y], [w.to, y], 1.4);
        s.tx(
            ORANGE,
            [(w.from + w.to) / 2.0, y + 4.0 * t],
            2.3,
            &format!(
                "擁壁({}){} H={:.1}",
                w.kind,
                if w.side > 0.0 { "右" } else { "左" },
                w.h
            ),
        );
    }
    // 下の表
    let rows = ["追加距離", "測点", "地盤高", "計画高", "切盛高", "勾配", "平面線形"];
    let rh = 7.0 * t;
    let y0 = -2.0 * t;
    for (i, name) in rows.iter().enumerate() {
        let y = y0 - (i as f64 + 0.5) * rh;
        s.tl(INK_C, [-30.0 * t, y], 2.5, name);
        s.ln(
            GRAY,
            [-32.0 * t, y0 - i as f64 * rh],
            [r.align.length + 10.0 * t, y0 - i as f64 * rh],
            0.15,
        );
    }
    let yb = y0 - rows.len() as f64 * rh;
    s.ln(GRAY, [-32.0 * t, yb], [r.align.length + 10.0 * t, yb], 0.15);
    for sc in &r.sections {
        let col = |i: usize| y0 - (i as f64 + 0.5) * rh;
        let cutv = sc.zg - sc.zc;
        let vals = [
            format!("{:.1}", sc.s),
            sc.label.clone(),
            format!("{:.2}", sc.zg),
            format!("{:.2}", sc.zc),
            format!("{}{:.2}", if cutv > 0.0 { "切 " } else { "盛 " }, cutv.abs()),
        ];
        for (i, v) in vals.iter().enumerate() {
            let c = if i == 4 {
                if cutv > 0.0 { ORANGE } else { GREEN }
            } else {
                INK_C
            };
            s.tx(c, [sc.s, col(i)], 1.6, v);
        }
        s.ln(GRAY, [sc.s, y0], [sc.s, yb], 0.1);
        let g = align::grade(
            sc.s - 5.0 + r.align.sta0,
            zc(r, (sc.s - 5.0).max(0.0)),
            sc.s + 5.0 + r.align.sta0,
            zc(r, (sc.s + 5.0).min(r.align.length)),
        );
        s.tx(RED, [sc.s, col(5)], 1.6, &format!("{:+.2}%", g * 100.0));
    }
    // 平面線形(直線・曲線)
    let yl = y0 - 6.5 * rh;
    for e in &r.align.elems {
        let (a, b) = (e.s0, e.s0 + e.len);
        match e.kind {
            align::ElemKind::Line => s.ln(INK_C, [a, yl], [b, yl], 0.5),
            _ => {
                let up = if e.k1 + e.k0 > 0.0 { -1.0 } else { 1.0 };
                let yy = yl + up * 2.0 * t;
                s.ln(INK_C, [a, yl], [a, yy], 0.3);
                s.ln(INK_C, [a, yy], [b, yy], 0.5);
                s.ln(INK_C, [b, yy], [b, yl], 0.3);
                if e.kind == align::ElemKind::Arc {
                    s.tx(
                        INK_C,
                        [(a + b) / 2.0, yy + up * 2.0 * t],
                        1.8,
                        &format!("R={:.0}", 1.0 / e.k0.abs().max(1e-9)),
                    );
                } else {
                    s.tx(
                        INK_C,
                        [(a + b) / 2.0, yy + up * 2.0 * t],
                        1.6,
                        &format!("Ls={:.0}", e.len),
                    );
                }
            }
        }
    }
    s.tl(
        INK_C,
        [0.0, xy(0.0, zmax)[1] + 10.0 * t],
        5.0,
        &format!("縦断図  H = 1:1000   V = 1:{:.0}(縦 {ve} 倍)", 1000.0 / ve),
    );
    s.frame("縦断図", "C-02", "H 1:1000 V 1:200")
}

// ---------------------------------------------------------------- 横断図(1:100、全測点)

fn cross(r: &Road) -> Vec<Item> {
    let mut s = S::new(0.1).road(r);
    let (cw, cols) = (34.0, 5usize);
    // 行ごとに高さをそろえる(切土・盛土の高さ + 上の注記の余白)
    let span = |sc: &crate::section::Section| {
        let (mut lo, mut hi) = (sc.zc - 1.5, sc.zc + 3.0);
        for p in sc.ground.iter().chain(&sc.design).filter(|p| p[0].abs() <= cw / 2.0) {
            lo = lo.min(p[1]);
            hi = hi.max(p[1]);
        }
        (lo, hi)
    };
    let spans: Vec<(f64, f64)> = r.sections.iter().map(span).collect();
    let mut ytop = 0.0;
    for (row, chunk) in r.sections.chunks(cols).enumerate() {
        let h = spans[row * cols..row * cols + chunk.len()]
            .iter()
            .map(|(a, b)| b - a)
            .fold(0.0, f64::max)
            + 5.0;
        let ybot = ytop - h;
        for (i, sc) in chunk.iter().enumerate() {
            let cx = i as f64 * (cw + 3.0);
            let (lo, hi) = ([cx - cw / 2.0, ybot], [cx + cw / 2.0, ytop]);
            let zlo = spans[row * cols + i].0;
            let map = |o: f64, z: f64| [cx + o, ybot + 0.8 + (z - zlo)];
            let draw = |s: &mut S, pts: &[[f64; 2]], c: [f32; 4], mm: f64| {
                for w in pts.windows(2) {
                    if let Some((a, b)) = clip(map(w[0][0], w[0][1]), map(w[1][0], w[1][1]), lo, hi) {
                        s.ln(c, a, b, mm);
                    }
                }
            };
            s.rect(LIGHT, lo, hi, 0.15);
            let bridge = r.bridges.iter().find(|b| sc.s > b.from - 1e-6 && sc.s < b.to + 1e-6);
            for k in 0..sc.ground.len().saturating_sub(1) {
                if bridge.is_some() {
                    break;
                }
                let (a, b) = (sc.ground[k], sc.ground[k + 1]);
                if a[0].abs() > cw / 2.0 || b[0].abs() > cw / 2.0 {
                    continue;
                }
                let (da, db) = (
                    crate::section::interp_pub(&sc.design, a[0]),
                    crate::section::interp_pub(&sc.design, b[0]),
                );
                let c = if a[1] + b[1] > da + db { CUT_C } else { FILL_C };
                s.fill(
                    [c[0], c[1], c[2], 0.85],
                    vec![map(a[0], a[1]), map(b[0], b[1]), map(b[0], db), map(a[0], da)],
                );
            }
            draw(&mut s, &sc.ground, INK_C, 0.25);
            if let Some(b) = bridge {
                let gh = works::dims(&b.girder).first().copied().unwrap_or(1.5);
                let top = sc.zc;
                let (w2, dt, pt) = (b.width / 2.0, b.deck_t, b.pave_t);
                s.fill(
                    CONC,
                    vec![
                        map(-w2, top - pt),
                        map(w2, top - pt),
                        map(w2, top - pt - dt),
                        map(-w2, top - pt - dt),
                    ],
                );
                s.fill(
                    [0.2, 0.2, 0.22, 1.0],
                    vec![
                        map(-w2 + 0.5, top),
                        map(w2 - 0.5, top),
                        map(w2 - 0.5, top - pt),
                        map(-w2 + 0.5, top - pt),
                    ],
                );
                for og in [-b.girder_off, b.girder_off] {
                    s.rect(
                        INK_C,
                        map(og - 0.25, top - pt - dt - gh),
                        map(og + 0.25, top - pt - dt),
                        0.3,
                    );
                }
                for o in [-w2, w2 - 0.4] {
                    s.rect(INK_C, map(o, top - pt), map(o + 0.4, top + 1.1 - pt), 0.25);
                }
                s.dim_h(
                    map(-w2, 0.0)[0],
                    map(w2, 0.0)[0],
                    map(0.0, top + 2.0)[1],
                    &format!("幅員 {:.2}", b.width),
                );
                s.tx(
                    BLUE,
                    map(0.0, top + 3.2),
                    2.6,
                    &format!("{}(L = {:.1} m)", b.name, b.to - b.from),
                );
            } else {
                draw(&mut s, &sc.design, RED, 0.5);
                let mut z = 0.0;
                for (_, th) in &r.corridor.layers {
                    z += th;
                    let ys = |o: f64| sc.zc - o.abs() * r.corridor.crossfall - z;
                    let l = r.corridor.lane;
                    s.ln(GRAY, map(-l, ys(-l)), map(0.0, ys(0.0)), 0.15);
                    s.ln(GRAY, map(0.0, ys(0.0)), map(l, ys(l)), 0.15);
                }
                let e = r.corridor.lane + r.corridor.shoulder;
                let yd = map(0.0, sc.zc + 2.0)[1];
                for (a, b, v) in [
                    (-e, -r.corridor.lane, r.corridor.shoulder),
                    (-r.corridor.lane, 0.0, r.corridor.lane),
                    (0.0, r.corridor.lane, r.corridor.lane),
                    (r.corridor.lane, e, r.corridor.shoulder),
                ] {
                    s.dim_h(map(a, 0.0)[0], map(b, 0.0)[0], yd, &format!("{v:.2}"));
                }
                s.tx(
                    RED,
                    map(-r.corridor.lane / 2.0, sc.zc + 0.55),
                    2.0,
                    &format!("{:.0}%", r.corridor.crossfall * 100.0),
                );
                s.tx(
                    RED,
                    map(r.corridor.lane / 2.0, sc.zc + 0.55),
                    2.0,
                    &format!("{:.0}%", r.corridor.crossfall * 100.0),
                );
                for side in [-1.0, 1.0] {
                    let pts: Vec<_> = sc.design.iter().filter(|p| p[0] * side > e + 0.1).collect();
                    if let (Some(a), Some(b)) = (pts.first(), pts.last())
                        && (b[0] - a[0]).abs() > 1.5
                        && (b[1] - a[1]).abs() > 0.3
                    {
                        let n = ((b[0] - a[0]) / (b[1] - a[1])).abs();
                        let m = map((a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0);
                        s.tx(INK_C, [m[0] + side * 2.0, m[1] + 0.8], 2.0, &format!("1:{n:.1}"));
                    }
                }
                for w in &r.walls {
                    if sc.s >= w.from - 1e-6 && sc.s <= w.to + 1e-6 {
                        let (a, b) = (map(w.side * e, sc.zc - 0.3), map(w.side * e, sc.zc - w.h));
                        s.ln(ORANGE, a, b, 1.2);
                        s.tx(
                            ORANGE,
                            [a[0] + w.side * 4.5, (a[1] + b[1]) / 2.0],
                            2.2,
                            &format!("擁壁 H={:.1}", w.h),
                        );
                    }
                }
            }
            s.ln(RED, map(0.0, sc.zc - 1.0), map(0.0, sc.zc + 1.5), 0.15);
            s.tl(INK_C, [lo[0] + 0.6, hi[1] - 1.3], 3.2, &sc.label);
            s.tl(
                INK_C,
                [lo[0] + 0.6, hi[1] - 2.6],
                1.9,
                &format!("FH {:.2}  GH {:.2}", sc.zc, sc.zg),
            );
            s.tl(
                INK_C,
                [lo[0] + 0.6, hi[1] - 3.6],
                1.9,
                &format!("切土 {:.2} m²  盛土 {:.2} m²", sc.cut, sc.fill),
            );
        }
        ytop = ybot - 3.0;
    }
    s.frame("横断図(全測点)", "C-03", "1:100")
}

// ---------------------------------------------------------------- 土工数量表・土積曲線

fn earth(r: &Road) -> Vec<Item> {
    let mut s = S::new(1.0).road(r);
    let v = &r.volume;
    let mut rows = vec![
        [
            "測点",
            "追加距離 m",
            "切土断面積 m²",
            "盛土断面積 m²",
            "区間 m",
            "切土量 m³",
            "盛土量 m³",
            "累加土量 m³",
        ]
        .map(String::from)
        .to_vec(),
    ];
    for (i, sc) in r.sections.iter().enumerate() {
        let (len, c, f, m) = if i == 0 {
            (0.0, 0.0, 0.0, 0.0)
        } else {
            let x = &v.rows[i - 1];
            (x.len, x.cut, x.fill, x.mass)
        };
        rows.push(vec![
            sc.label.clone(),
            format!("{:.2}", sc.s),
            format!("{:.2}", sc.cut),
            format!("{:.2}", sc.fill),
            format!("{len:.2}"),
            format!("{c:.1}"),
            format!("{f:.1}"),
            format!("{m:.1}"),
        ]);
    }
    rows.push(vec![
        "計".into(),
        "".into(),
        "".into(),
        "".into(),
        format!("{:.1}", r.align.length),
        format!("{:.1}", v.cut),
        format!("{:.1}", v.fill),
        format!("{:+.1}", v.balance),
    ]);
    let cols = [26.0, 24.0, 28.0, 28.0, 20.0, 26.0, 26.0, 30.0];
    s.tl(INK_C, [0.0, 10.0], 5.0, "土工数量表(平均断面法)");
    s.table([0.0, 0.0], &cols, 6.0, &rows, 2.6);
    let x0 = 220.0;
    let bridge_len: f64 = r.bridges.iter().map(|b| b.to - b.from).sum();
    let wall_sum: Vec<String> = r
        .walls
        .iter()
        .map(|w| format!("擁壁 {}({:.0} m)", w.kind, w.to - w.from))
        .collect();
    let sum = vec![
        vec!["項目".to_string(), "数量".into(), "備考".into()],
        vec![
            "切土(地山)".into(),
            format!("{:.0} m³", v.cut),
            "のり面・側溝を含む".into(),
        ],
        vec![
            "盛土(締固め後)".into(),
            format!("{:.0} m³", v.fill),
            format!("土量変化率 C = {}", v.c),
        ],
        vec![
            "盛土の地山換算".into(),
            format!("{:.0} m³", v.fill_natural),
            "盛土 ÷ C".into(),
        ],
        vec![
            if v.balance >= 0.0 {
                "残土(流用後)"
            } else {
                "購入土(不足)"
            }
            .into(),
            format!("{:.0} m³", v.balance.abs()),
            "切土 − 盛土 ÷ C".into(),
        ],
        vec!["橋梁区間".into(), format!("{bridge_len:.0} m"), "土工から除く".into()],
        vec!["擁壁区間".into(), wall_sum.join(" / "), "垂直面で打切り".into()],
    ];
    s.tl(INK_C, [x0, 10.0], 5.0, "土工集計");
    s.table([x0, 0.0], &[40.0, 70.0, 80.0], 7.0, &sum, 2.8);
    // 土積曲線
    let m: Vec<(f64, f64)> = std::iter::once((0.0, 0.0))
        .chain(
            v.rows
                .iter()
                .zip(r.sections.iter().skip(1))
                .map(|(row, sc)| (sc.s, row.mass)),
        )
        .collect();
    let (lo, hi) = m.iter().fold((0.0f64, 0.0f64), |(a, b), p| (a.min(p.1), b.max(p.1)));
    let (gx, gy, gw, gh) = (x0, -70.0, 190.0, 80.0);
    let map = |x: f64, y: f64| {
        [
            gx + x / r.align.length * gw,
            gy - gh + (y - lo) / (hi - lo).max(1.0) * gh,
        ]
    };
    s.tl(INK_C, [gx, gy + 8.0], 5.0, "土積曲線(マスカーブ)");
    s.rect(GRAY, [gx, gy - gh], [gx + gw, gy], 0.2);
    s.ln(BLUE, map(0.0, 0.0), map(r.align.length, 0.0), 0.3);
    s.tl(GRAY, [gx - 14.0, map(0.0, 0.0)[1]], 2.4, "0");
    for p in &m {
        if (p.0 / 20.0).fract() < 1e-9 {
            s.ln(LIGHT, map(p.0, lo), map(p.0, hi), 0.1);
        }
    }
    let pts: Vec<P> = m.iter().map(|p| map(p.0, p.1)).collect();
    s.poly(RED, &pts, 0.6);
    for (name, val) in [("最大", hi), ("最小", lo)] {
        if let Some(p) = m.iter().find(|p| p.1 == val) {
            s.circle(RED, map(p.0, p.1), 1.2, 0.3);
            s.tx(
                INK_C,
                [map(p.0, p.1)[0], map(p.0, p.1)[1] + 5.0],
                2.6,
                &format!("{name} {val:+.0} m³ @{:.0} m", p.0),
            );
        }
    }
    s.tl(
        INK_C,
        [gx, gy - gh - 8.0],
        2.6,
        &format!(
            "終点 {:+.0} m³(正 = 余る、負 = 不足)  縦軸 m³ / 横軸 起点からの距離 {:.0} m",
            v.balance, r.align.length
        ),
    );
    s.frame("土工数量表・土積曲線", "C-04", "縮尺なし")
}

// ---------------------------------------------------------------- 座標表・測点表

fn table(r: &Road, doc: &daidalos_core::Document) -> Vec<Item> {
    let mut s = S::new(1.0).road(r);
    let a = crate::alignment(doc).map(|x| x.1);
    s.tl(INK_C, [0.0, 10.0], 5.0, "IP 座標表・線形要素表");
    let mut ip = vec![
        ["点", "X (東) m", "Y (北) m", "R m", "Ls m", "交角"]
            .map(String::from)
            .to_vec(),
    ];
    if let Some(a) = &a {
        for (i, p) in a.ips.iter().enumerate() {
            let defl = if i > 0 && i + 1 < a.ips.len() {
                let (u, w) = (
                    [p.x - a.ips[i - 1].x, p.y - a.ips[i - 1].y],
                    [a.ips[i + 1].x - p.x, a.ips[i + 1].y - p.y],
                );
                let d = (u[0] * w[1] - u[1] * w[0])
                    .atan2(u[0] * w[0] + u[1] * w[1])
                    .to_degrees();
                format!("{}{:.3}°", if d >= 0.0 { "L " } else { "R " }, d.abs())
            } else {
                String::new()
            };
            let nm = if i == 0 {
                "BP".to_string()
            } else if i + 1 == a.ips.len() {
                "EP".into()
            } else {
                format!("IP{i}")
            };
            ip.push(vec![
                nm,
                format!("{:.3}", p.x),
                format!("{:.3}", p.y),
                format!("{:.0}", p.radius),
                format!("{:.0}", p.spiral),
                defl,
            ]);
        }
    }
    let yb = s.table([0.0, 0.0], &[22.0, 34.0, 34.0, 20.0, 20.0, 34.0], 7.0, &ip, 2.8);
    let mut keys = vec![
        ["主要点", "測点", "追加距離 m", "X (東) m", "Y (北) m", "計画高 m"]
            .map(String::from)
            .to_vec(),
    ];
    for k in &r.align.keys {
        keys.push(vec![
            k.name.clone(),
            r.align.label(k.s),
            format!("{:.3}", k.s),
            format!("{:.3}", k.p[0]),
            format!("{:.3}", k.p[1]),
            format!("{:.3}", zc(r, k.s)),
        ]);
    }
    s.tl(INK_C, [0.0, yb - 8.0], 5.0, "線形主要点(座標表)");
    let yb2 = s.table([0.0, yb - 12.0], &[22.0, 40.0, 28.0, 34.0, 34.0, 28.0], 7.0, &keys, 2.8);
    // 構造物の座標
    let mut st = vec![["構造物", "測点", "X (東) m", "Y (北) m"].map(String::from).to_vec()];
    for b in &r.bridges {
        for (i, x) in works::supports(b).iter().enumerate() {
            let p = r.align.at(*x).0;
            let nm = if i == 0 {
                "橋台 A1".to_string()
            } else if i == b.spans.len() {
                "橋台 A2".into()
            } else {
                format!("橋脚 P{i}")
            };
            st.push(vec![
                nm,
                r.align.label(*x),
                format!("{:.3}", p[0]),
                format!("{:.3}", p[1]),
            ]);
        }
    }
    for w in &r.walls {
        for (n, x) in [("起点", w.from), ("終点", w.to)] {
            let p = r.align.point_at(x, w.side * (r.corridor.lane + r.corridor.shoulder));
            st.push(vec![
                format!("擁壁({}) {n}", w.kind),
                r.align.label(x),
                format!("{:.3}", p[0]),
                format!("{:.3}", p[1]),
            ]);
        }
    }
    s.tl(INK_C, [0.0, yb2 - 8.0], 5.0, "構造物座標");
    s.table([0.0, yb2 - 12.0], &[44.0, 40.0, 34.0, 34.0], 7.0, &st, 2.8);
    // 測点表
    let x0 = 260.0;
    s.tl(INK_C, [x0, 10.0], 5.0, "測点表(中心線)");
    let mut tb = vec![
        [
            "測点",
            "追加距離 m",
            "X (東) m",
            "Y (北) m",
            "方位角",
            "計画高 m",
            "地盤高 m",
        ]
        .map(String::from)
        .to_vec(),
    ];
    for sc in &r.sections {
        let (p, th) = r.align.at(sc.s);
        let az = (90.0 - th.to_degrees()).rem_euclid(360.0);
        tb.push(vec![
            sc.label.clone(),
            format!("{:.2}", sc.s),
            format!("{:.3}", p[0]),
            format!("{:.3}", p[1]),
            format!("{az:.3}°"),
            format!("{:.3}", sc.zc),
            format!("{:.3}", sc.zg),
        ]);
    }
    s.table([x0, 0.0], &[30.0, 26.0, 32.0, 32.0, 26.0, 26.0, 26.0], 6.2, &tb, 2.6);
    s.frame("座標表・測点表", "C-09", "縮尺なし")
}

// ---------------------------------------------------------------- 入口

/// 図面の種類 `kind` の図形。`civil:plan` のように接頭辞があってもよい
pub fn build(doc: &daidalos_core::Document, kind: &str) -> Option<Vec<Item>> {
    let r = road(doc)?;
    Some(match kind.trim_start_matches("civil:") {
        "plan" => plan(doc, &r),
        "profile" => profile(&r),
        "cross" => cross(&r),
        "earth" => earth(&r),
        "bridge" => sheets2::bridge(doc, &r),
        "rebar" => sheets2::rebar(doc, &r),
        "wall" => sheets2::wall(&r),
        "drain" => sheets2::drain(doc, &r),
        "table" => table(&r, doc),
        _ => return None,
    })
}

/// 図面の縮尺の分母(DXF の線の太さに使う)。`t` = 1 mm あたりの m
fn scale_of(kind: &str) -> f64 {
    match kind {
        "plan" | "profile" | "earth" | "table" | "drain" => 1000.0,
        "cross" => 100.0,
        "bridge" => 300.0,
        "rebar" => 20.0,
        "wall" => 50.0,
        _ => 100.0,
    }
}

pub fn sheet_cmd(cx: &mut daidalos_command::Exec) -> R {
    let k = text(cx, "kind").unwrap_or_else(|| "plan".into());
    let Some((_, name)) = KINDS.iter().find(|x| x.0 == k) else {
        return fail(format!(
            "kind は {} のどれかです",
            KINDS.iter().map(|x| x.0).collect::<Vec<_>>().join(" / ")
        ));
    };
    if road(cx.doc()).is_none() {
        return fail("地形・線形・縦断・コリドーがそろっていません");
    }
    Ok(json!({"message": format!("図面を表示: {name}"), "view": format!("civil:{k}")}))
}

/// 図面一式を DXF と PDF に書き出す
pub fn drawings_cmd(cx: &mut daidalos_command::Exec) -> R {
    let dir = text(cx, "dir").unwrap_or_else(|| {
        daidalos_io::commands::export_dir()
            .join("civil-drawings")
            .to_string_lossy()
            .into()
    });
    std::fs::create_dir_all(&dir).map_err(|e| CommandError::Failed(format!("{dir}: {e}")))?;
    let mut pages = Vec::new();
    let mut files = Vec::new();
    for (k, name) in KINDS {
        let Some(items) = build(cx.doc(), k) else {
            return fail("地形・線形・縦断・コリドーがそろっていません");
        };
        let d = Drawing { items };
        let dxf = daidalos_io::dxf::drawing_to_dxf(&d, cx.doc(), scale_of(k));
        let p = Path::new(&dir).join(format!("civil-{k}.dxf"));
        std::fs::write(&p, dxf).map_err(|e| CommandError::Failed(format!("{}: {e}", p.display())))?;
        files.push(p.to_string_lossy().to_string());
        pages.push((name.to_string(), d));
    }
    let pdf = daidalos_io::pdf::drawings_to_pdf(&pages);
    let p = Path::new(&dir).join("civil-drawings.pdf");
    std::fs::write(&p, &pdf).map_err(|e| CommandError::Failed(format!("{}: {e}", p.display())))?;
    let landxml = crate::landxml::write(cx.doc());
    let lp = Path::new(&dir).join("civil.xml");
    std::fs::write(&lp, landxml).map_err(|e| CommandError::Failed(format!("{}: {e}", lp.display())))?;
    Ok(json!({"message": format!(
        "図面 {} 枚を DXF({} ファイル)と PDF({} バイト)、LandXML に書き出しました → {dir}",
        KINDS.len(), files.len(), pdf.len()), "dir": dir, "dxf": files, "pdf": p.to_string_lossy()}))
}
