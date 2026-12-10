//! シート(用紙)とビューポート。図面は用紙 mm(原点は左下、y 上向き)で組む。

use daidalos_core::bevy_ecs::component::Component;
use daidalos_core::components::{Category, Name};
use daidalos_core::{ComponentInfo, Document, ElementId, Op, Source, bevy_ecs};
use serde::{Deserialize, Serialize};

use crate::drawing::{Anchor, Drawing, Item, Shape};
use crate::{ViewDef, register};

pub const SHEET_CATEGORY: &str = "シート";
pub const STD_SCALES: [u32; 10] = [20, 50, 100, 200, 250, 300, 500, 1000, 2000, 5000];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Paper {
    A4,
    #[default]
    A3,
    A2,
    A1,
    A0,
}

impl Paper {
    pub const ALL: [Paper; 5] = [Paper::A4, Paper::A3, Paper::A2, Paper::A1, Paper::A0];

    pub fn label(self) -> &'static str {
        match self {
            Paper::A4 => "A4",
            Paper::A3 => "A3",
            Paper::A2 => "A2",
            Paper::A1 => "A1",
            Paper::A0 => "A0",
        }
    }

    /// 縦置きの (幅, 高さ) mm
    fn portrait(self) -> [f64; 2] {
        match self {
            Paper::A4 => [210.0, 297.0],
            Paper::A3 => [297.0, 420.0],
            Paper::A2 => [420.0, 594.0],
            Paper::A1 => [594.0, 841.0],
            Paper::A0 => [841.0, 1189.0],
        }
    }
}

/// シート上に置いたビュー。`at` は用紙 mm でのビューの中心
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Viewport {
    pub view: ElementId,
    pub at: [f64; 2],
    pub scale: u32,
    pub title: String,
}

/// シートに置いた表(集計表・凡例)。置いた時点の内容の写し。`at` は左上(用紙 mm)
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SheetTable {
    pub title: String,
    pub at: [f64; 2],
    pub rows: Vec<Vec<String>>,
}

#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sheet {
    #[serde(default)]
    pub tables: Vec<SheetTable>,
    pub number: String,
    pub paper: Paper,
    pub landscape: bool,
    pub viewports: Vec<Viewport>,
    pub project: String,
    pub drawn_by: String,
    pub date: String,
}

impl Sheet {
    pub fn new(number: &str, paper: Paper, landscape: bool) -> Self {
        Sheet {
            number: number.into(),
            paper,
            landscape,
            viewports: Vec::new(),
            tables: Vec::new(),
            project: String::new(),
            drawn_by: String::new(),
            date: String::new(),
        }
    }

    /// 用紙の (幅, 高さ) mm
    pub fn size(&self) -> [f64; 2] {
        let [w, h] = self.paper.portrait();
        if self.landscape { [h, w] } else { [w, h] }
    }
}

fn reg(doc: &mut Document) {
    register(doc);
    if doc.component_info("Sheet").is_none() {
        doc.register::<Sheet>(ComponentInfo::new("Sheet", crate::PLUGIN))
            .expect("Sheet は 1 回だけ登録する");
    }
}

pub fn create_sheet(doc: &mut Document, name: &str, sheet: Sheet) -> ElementId {
    reg(doc);
    let mut tx = doc.begin("シートを作成");
    let id = tx.spawn();
    let _ = tx.set(id, Name(name.into()));
    let _ = tx.set(id, Category(SHEET_CATEGORY.into()));
    let _ = tx.set(id, sheet);
    tx.commit(Op::new("core.view.sheet.create", Source::Ui));
    id
}

pub fn update_sheet(doc: &mut Document, id: ElementId, sheet: Sheet) {
    reg(doc);
    let mut tx = doc.begin("シートを変更");
    let _ = tx.set(id, sheet);
    tx.commit(Op::new("core.view.sheet.update", Source::Ui));
}

pub fn sheets(doc: &Document) -> Vec<(ElementId, String, Sheet)> {
    if doc.component_info("Sheet").is_none() {
        return Vec::new();
    }
    let mut v: Vec<_> = doc
        .query::<(&ElementId, &Name, &Sheet)>()
        .iter()
        .map(|(i, n, s)| (*i, n.0.clone(), s.clone()))
        .collect();
    v.sort_by_key(|x| x.0);
    v
}

/// 用紙に収まる縮尺(標準の縮尺のうち最小の分母)。`wh` はビューの幅・高さ(m)
pub fn fit_scale(wh: [f64; 2], paper: [f64; 2]) -> u32 {
    STD_SCALES
        .into_iter()
        .find(|s| wh[0] * 1000.0 / *s as f64 <= paper[0] * 0.7 && wh[1] * 1000.0 / *s as f64 <= paper[1] * 0.6)
        .unwrap_or(STD_SCALES[STD_SCALES.len() - 1])
}

/// ビューポートを足す(位置は中央から少しずつずらす)
pub fn add_viewport(doc: &mut Document, sheet: ElementId, view: ElementId, scale: u32) {
    let Some(mut s) = doc.get::<Sheet>(sheet).cloned() else {
        return;
    };
    let title = crate::views(doc)
        .into_iter()
        .find(|v| v.0 == view)
        .map(|v| v.1)
        .unwrap_or_default();
    let [w, h] = s.size();
    let n = s.viewports.len() as f64;
    s.viewports.push(Viewport {
        view,
        at: [w * (0.3 + 0.35 * (n % 2.0)), h * 0.62 - (n / 2.0).floor() * h * 0.3],
        scale,
        title,
    });
    update_sheet(doc, sheet, s);
}

fn line(d: &mut Drawing, a: [f64; 2], b: [f64; 2], w: f64) {
    d.line(None, [0.0, 0.0, 0.0, 1.0], a, b, w);
}

fn rect(d: &mut Drawing, lo: [f64; 2], hi: [f64; 2], w: f64) {
    let c = [lo, [hi[0], lo[1]], hi, [lo[0], hi[1]], lo];
    for p in c.windows(2) {
        line(d, p[0], p[1], w);
    }
}

fn txt(d: &mut Drawing, at: [f64; 2], size: f64, s: &str) {
    d.text([0.0, 0.0, 0.0, 1.0], at, size, s, Anchor::Left);
}

/// シートの図面(用紙 mm)。`draw` はビュー定義と縮尺から図面(ワールド m・その縮尺で組んだもの)を返す。None なら枠だけ置く
pub fn render_sheet(
    name: &str,
    s: &Sheet,
    views: &[(ElementId, String, ViewDef)],
    draw: &mut dyn FnMut(&ViewDef, u32) -> Option<Drawing>,
) -> Drawing {
    let [pw, ph] = s.size();
    let mut d = Drawing::default();
    d.fill(
        None,
        [1.0, 1.0, 1.0, 1.0],
        vec![vec![[0.0, 0.0], [pw, 0.0], [pw, ph], [0.0, ph]]],
    );
    rect(&mut d, [0.0, 0.0], [pw, ph], 0.3);
    // 図枠(左 20、他 10 mm)
    let (lo, hi) = ([20.0, 10.0], [pw - 10.0, ph - 10.0]);
    rect(&mut d, lo, hi, 0.7);
    for vp in &s.viewports {
        let Some((_, vname, def)) = views.iter().find(|v| v.0 == vp.view) else {
            continue;
        };
        match draw(def, vp.scale) {
            Some(src) if !src.items.is_empty() => {
                let (b0, b1) = src.bounds();
                let c = [(b0[0] + b1[0]) / 2.0, (b0[1] + b1[1]) / 2.0];
                let k = 1000.0 / vp.scale as f64;
                d.items.extend(src.items.iter().map(|it| place(it, c, k, vp.at)));
                let y = vp.at[1] - (b1[1] - b0[1]) / 2.0 * k - 6.0;
                txt(
                    &mut d,
                    [vp.at[0] - 20.0, y],
                    4.0,
                    &format!("{}  1 : {}", vp.title, vp.scale),
                );
            }
            _ => {
                let (a, b) = ([vp.at[0] - 40.0, vp.at[1] - 30.0], [vp.at[0] + 40.0, vp.at[1] + 30.0]);
                rect(&mut d, a, b, 0.25);
                txt(
                    &mut d,
                    [a[0] + 4.0, vp.at[1]],
                    3.5,
                    &format!("{vname}(この種類のビューは図面化未対応)"),
                );
            }
        }
    }
    // 表(列幅は最長の文字数 x 3.2 mm、行高 5 mm)
    for t in &s.tables {
        txt(&mut d, t.at, 4.5, &t.title);
        let n = t.rows.iter().map(Vec::len).max().unwrap_or(0);
        let w: Vec<f64> = (0..n)
            .map(|c| {
                t.rows
                    .iter()
                    .filter_map(|r| r.get(c))
                    .map(|x| x.chars().count())
                    .max()
                    .unwrap_or(1) as f64
                    * 3.2
                    + 4.0
            })
            .collect();
        let (x1, mut y) = (t.at[0] + w.iter().sum::<f64>(), t.at[1] - 3.0);
        line(&mut d, [t.at[0], y], [x1, y], 0.35);
        for r in &t.rows {
            let mut x = t.at[0] + 2.0;
            for (c, v) in r.iter().enumerate() {
                txt(&mut d, [x, y - 4.0], 3.0, v);
                x += w[c];
            }
            y -= 5.0;
            line(&mut d, [t.at[0], y], [x1, y], 0.2);
        }
    }
    // 表題欄(右下 100 x 32 mm)
    let (x0, y0) = (hi[0] - 100.0, lo[1]);
    rect(&mut d, [x0, y0], [hi[0], y0 + 32.0], 0.5);
    line(&mut d, [x0, y0 + 16.0], [hi[0], y0 + 16.0], 0.25);
    line(&mut d, [x0 + 70.0, y0], [x0 + 70.0, y0 + 16.0], 0.25);
    txt(&mut d, [x0 + 3.0, y0 + 24.0], 5.0, name);
    txt(&mut d, [x0 + 3.0, y0 + 10.0], 3.5, &format!("工事: {}", s.project));
    txt(
        &mut d,
        [x0 + 3.0, y0 + 3.0],
        3.0,
        &format!("{}  {}", s.drawn_by, s.date),
    );
    txt(&mut d, [x0 + 73.0, y0 + 6.0], 7.0, &s.number);
    d
}

/// 図面(用紙 mm)を nx x ny 枚に分けて、1 枚が `size / (nx, ny)` のページにする(PDF の用紙の外は切れる)。
/// 左上から右へ、行ごとに並べる。大判を小さい用紙で出すとき用
pub fn tiles(d: &Drawing, size: [f64; 2], nx: u32, ny: u32) -> Vec<(String, Drawing, [f64; 2])> {
    let (nx, ny) = (nx.max(1), ny.max(1));
    let t = [size[0] / nx as f64, size[1] / ny as f64];
    let mut out = Vec::new();
    for iy in (0..ny).rev() {
        for ix in 0..nx {
            let c = [ix as f64 * t[0], iy as f64 * t[1]];
            let items = d.items.iter().map(|it| place(it, c, 1.0, [0.0, 0.0])).collect();
            out.push((format!("{}-{}", ny - iy, ix + 1), Drawing { items }, t));
        }
    }
    out
}

/// 図面(用紙 mm)をラスタにする。RGBA8、左上原点。文字は描かない(線・塗り・円のみ)
pub fn rasterize(d: &Drawing, size: [f64; 2], dpi: f64) -> (u32, u32, Vec<u8>) {
    let k = dpi / 25.4;
    let (w, h) = (
        (size[0] * k).ceil().max(1.0) as u32,
        (size[1] * k).ceil().max(1.0) as u32,
    );
    let mut px = vec![255u8; (w * h * 4) as usize];
    let mut put = |x: i64, y: i64, c: [f32; 4]| {
        if x >= 0 && y >= 0 && (x as u32) < w && (y as u32) < h {
            let i = ((y as u32 * w + x as u32) * 4) as usize;
            for j in 0..3 {
                px[i + j] = (c[j] * 255.0).round() as u8;
            }
        }
    };
    // 用紙 mm → 画素(y は反転)
    let to = |q: [f64; 2]| [q[0] * k, (size[1] - q[1]) * k];
    let seg_d = |p: [f64; 2], a: [f64; 2], b: [f64; 2]| {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let l2 = (dx * dx + dy * dy).max(1e-12);
        let t = (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l2).clamp(0.0, 1.0);
        (p[0] - a[0] - t * dx).hypot(p[1] - a[1] - t * dy)
    };
    for it in &d.items {
        match &it.shape {
            Shape::Line { a, b, width, .. } => {
                let (a, b) = (to(*a), to(*b));
                let r = (width * k / 2.0).max(0.6);
                for y in (a[1].min(b[1]) - r).floor() as i64..=(a[1].max(b[1]) + r).ceil() as i64 {
                    for x in (a[0].min(b[0]) - r).floor() as i64..=(a[0].max(b[0]) + r).ceil() as i64 {
                        if seg_d([x as f64 + 0.5, y as f64 + 0.5], a, b) <= r {
                            put(x, y, it.color);
                        }
                    }
                }
            }
            Shape::Fill { tris, .. } => {
                for t in tris {
                    let v = [to(t[0]), to(t[1]), to(t[2])];
                    let area = (v[1][0] - v[0][0]) * (v[2][1] - v[0][1]) - (v[2][0] - v[0][0]) * (v[1][1] - v[0][1]);
                    if area.abs() < 1e-9 {
                        continue;
                    }
                    let lo = |i: usize| v.iter().map(|q| q[i]).fold(f64::INFINITY, f64::min).floor() as i64;
                    let hi = |i: usize| v.iter().map(|q| q[i]).fold(f64::NEG_INFINITY, f64::max).ceil() as i64;
                    for y in lo(1)..=hi(1) {
                        for x in lo(0)..=hi(0) {
                            let p = [x as f64 + 0.5, y as f64 + 0.5];
                            let e = |a: [f64; 2], b: [f64; 2]| {
                                (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
                            };
                            let (e0, e1, e2) = (e(v[0], v[1]), e(v[1], v[2]), e(v[2], v[0]));
                            if (e0 >= 0.0 && e1 >= 0.0 && e2 >= 0.0) || (e0 <= 0.0 && e1 <= 0.0 && e2 <= 0.0) {
                                put(x, y, it.color);
                            }
                        }
                    }
                }
            }
            Shape::Circle { c, r, width } => {
                let (c, r, hw) = (to(*c), r * k, (width * k / 2.0).max(0.6));
                for y in (c[1] - r - hw).floor() as i64..=(c[1] + r + hw).ceil() as i64 {
                    for x in (c[0] - r - hw).floor() as i64..=(c[0] + r + hw).ceil() as i64 {
                        let dd = (x as f64 + 0.5 - c[0]).hypot(y as f64 + 0.5 - c[1]);
                        if (dd - r).abs() <= hw {
                            put(x, y, it.color);
                        }
                    }
                }
            }
            Shape::Text { .. } => {}
        }
    }
    (w, h, px)
}

fn place(it: &Item, c: [f64; 2], k: f64, at: [f64; 2]) -> Item {
    let p = |q: [f64; 2]| [at[0] + (q[0] - c[0]) * k, at[1] + (q[1] - c[1]) * k];
    let shape = match &it.shape {
        Shape::Line { a, b, width, dashed } => Shape::Line {
            a: p(*a),
            b: p(*b),
            width: width * k,
            dashed: *dashed,
        },
        Shape::Fill { rings, tris } => Shape::Fill {
            rings: rings.iter().map(|r| r.iter().map(|q| p(*q)).collect()).collect(),
            tris: tris.iter().map(|t| [p(t[0]), p(t[1]), p(t[2])]).collect(),
        },
        Shape::Circle { c: cc, r, width } => Shape::Circle {
            c: p(*cc),
            r: r * k,
            width: width * k,
        },
        Shape::Text {
            at: a,
            size,
            text,
            anchor,
            rot,
            tf,
        } => Shape::Text {
            at: p(*a),
            size: size * k,
            text: text.clone(),
            anchor: *anchor,
            rot: *rot,
            tf: *tf,
        },
    };
    Item {
        id: None,
        color: it.color,
        shape,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn タイルとラスタ() {
        let mut d = Drawing::default();
        d.line(None, [0.0, 0.0, 0.0, 1.0], [0.0, 5.0], [100.0, 5.0], 1.0);
        let t = tiles(&d, [100.0, 50.0], 2, 1);
        assert_eq!(t.len(), 2);
        assert_eq!(t[1].2, [50.0, 50.0]);
        let (w, h, px) = rasterize(&d, [100.0, 50.0], 25.4);
        assert_eq!((w, h), (100, 50));
        let i = ((44 * w + 50) * 4) as usize;
        assert_eq!(px[i], 0, "線の画素は黒");
        assert_eq!(px[0], 255, "余白は白");
    }

    #[test]
    fn ビューポートは縮尺どおりに用紙へ置かれる() {
        let mut doc = daidalos_testkit::factory2();
        let v = crate::save_view(&mut doc, "P", ViewDef::default());
        let mut s = Sheet::new("A-101", Paper::A3, true);
        assert_eq!(s.size(), [420.0, 297.0]);
        s.viewports.push(Viewport {
            view: v,
            at: [200.0, 150.0],
            scale: 100,
            title: "P".into(),
        });
        let sid = create_sheet(&mut doc, "平面", s.clone());
        assert_eq!(sheets(&doc)[0].0, sid);
        let views = crate::views(&doc);
        // 10 m の線は 1:100 で 100 mm
        let mut src = Drawing::default();
        src.line(None, [0.0; 4], [0.0, 0.0], [10.0, 0.0], 0.1);
        let d = render_sheet("平面", &s, &views, &mut |_, _| Some(src.clone()));
        let hit = d
            .items
            .iter()
            .find_map(|i| match i.shape {
                Shape::Line { a, b, .. } if (b[0] - a[0] - 100.0).abs() < 1e-9 => Some(a),
                _ => None,
            })
            .expect("100 mm の線");
        assert_eq!(hit, [150.0, 150.0]);
        assert_eq!(fit_scale([40.0, 20.0], [420.0, 297.0]), 200);
        let pdf = crate::pdf::sheets_to_pdf(&[("a".into(), d, s.size())]);
        assert!(String::from_utf8_lossy(&pdf).contains("/MediaBox [0 0 1190.6 841.9]"));
    }
}
