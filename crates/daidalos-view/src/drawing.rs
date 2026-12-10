//! 2D のベクタ図面。座標・線幅・文字の高さは図面の単位(平面図なら m、紙の 1 mm = 縮尺 / 1000 m)。

use std::fmt::Write;

use daidalos_core::ElementId;
use geo::{LineString, Polygon, TriangulateEarcut};

pub type P2 = [f64; 2];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Anchor {
    Center,
    /// 左端・上下中央
    Left,
}

/// 文字の変形(幅係数・傾き・鏡像)。回転は `Shape::Text::rot`
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextTf {
    /// 幅係数(1 = 通常)
    pub width: f64,
    /// 傾き(ラジアン。右に倒れる向きが正)
    pub oblique: f64,
    /// 文字の並びを左右反転(鏡像)
    pub flip_x: bool,
    /// 文字を上下逆さにする
    pub flip_y: bool,
}

impl Default for TextTf {
    fn default() -> Self {
        Self {
            width: 1.0,
            oblique: 0.0,
            flip_x: false,
            flip_y: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    /// 太さは最低 1 ピクセルで描く
    Line {
        a: P2,
        b: P2,
        width: f64,
        dashed: bool,
    },
    /// 塗り。`rings` は外周と穴、`tris` は描画用の三角形分割
    Fill {
        rings: Vec<Vec<P2>>,
        tris: Vec<[P2; 3]>,
    },
    Circle {
        c: P2,
        r: f64,
        width: f64,
    },
    Text {
        at: P2,
        size: f64,
        text: String,
        anchor: Anchor,
        /// 反時計回りの回転(ラジアン。`at` を中心に回す)
        rot: f64,
        tf: TextTf,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    /// ピッキングで返す要素
    pub id: Option<ElementId>,
    /// sRGB の RGBA(0〜1)
    pub color: [f32; 4],
    pub shape: Shape,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Drawing {
    pub items: Vec<Item>,
}

/// `Drawing::lod` が残す文字の数の上限
const MAX_TEXTS: usize = 400;

impl Drawing {
    fn push(&mut self, id: Option<ElementId>, color: [f32; 4], shape: Shape) {
        self.items.push(Item { id, color, shape });
    }

    /// 縮小表示用の間引き。`ppm` は 1 m あたりの画面 px、`budget` は残す図形数の上限の目安。
    /// 画面上 0.5 px 未満の図形と 8 px 未満の文字と 400 個を超える文字は捨て、2 px 未満の図形は同じ色・同じ種類のものを 2 px 格子ごとに 1 つにまとめる。
    /// それでも `budget` を超えるときは、画面上の大きい順に `budget` 個だけ残す(塗りは大きく数える。ピッキングの ID は残ったものだけ)
    pub fn lod(self, ppm: f64, budget: usize) -> Drawing {
        let mut seen = std::collections::HashSet::new();
        let mut size = Vec::new();
        let mut texts = 0;
        let mut items: Vec<Item> = self
            .items
            .into_iter()
            .filter(|it| {
                let (lo, hi, kind) = match &it.shape {
                    Shape::Text { size: h, .. } => {
                        // 文字は描くのが重いので、読める大きさのものを先着 `MAX_TEXTS` 個まで
                        let keep = *h * ppm >= 8.0 && texts < MAX_TEXTS;
                        if keep {
                            texts += 1;
                            size.push(*h * ppm * 2.0);
                        }
                        return keep;
                    }
                    Shape::Line { a, b, width, dashed } => (
                        [a[0].min(b[0]), a[1].min(b[1])],
                        [a[0].max(b[0]), a[1].max(b[1])],
                        (*width * ppm >= 2.0) as u8 * 2 + *dashed as u8,
                    ),
                    Shape::Circle { c, r, .. } => ([c[0] - r, c[1] - r], [c[0] + r, c[1] + r], 4),
                    Shape::Fill { rings, .. } => {
                        let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
                        for p in rings.iter().flatten() {
                            for k in 0..2 {
                                lo[k] = lo[k].min(p[k]);
                                hi[k] = hi[k].max(p[k]);
                            }
                        }
                        (lo, hi, 5)
                    }
                };
                let mut ext = (hi[0] - lo[0]).max(hi[1] - lo[1]) * ppm;
                if ext < 0.5 {
                    return false;
                }
                if ext < 2.0 {
                    let cell = |k: usize| ((lo[k] + hi[k]) * 0.5 * ppm / 2.0).floor() as i64;
                    if !seen.insert((it.color.map(|c| (c * 255.0) as u8), kind, cell(0), cell(1))) {
                        return false;
                    }
                }
                if kind == 5 {
                    ext *= 4.0;
                }
                size.push(ext);
                true
            })
            .collect();
        if items.len() > budget {
            let mut s = size.clone();
            let (_, t, _) = s.select_nth_unstable_by(items.len() - budget, f64::total_cmp);
            let t = *t;
            // しきい値と同じ大きさのものは、上限まで先着順に残す
            let mut ties = budget - size.iter().filter(|v| **v > t).count();
            let mut k = size.iter();
            items.retain(|_| {
                let v = *k.next().expect("同数");
                v > t
                    || (v == t && ties > 0 && {
                        ties -= 1;
                        true
                    })
            });
        }
        Drawing { items }
    }

    pub fn line(&mut self, id: Option<ElementId>, color: [f32; 4], a: P2, b: P2, width: f64) {
        self.push(
            id,
            color,
            Shape::Line {
                a,
                b,
                width,
                dashed: false,
            },
        );
    }

    pub fn dashed(&mut self, id: Option<ElementId>, color: [f32; 4], a: P2, b: P2, width: f64) {
        self.push(
            id,
            color,
            Shape::Line {
                a,
                b,
                width,
                dashed: true,
            },
        );
    }

    pub fn circle(&mut self, id: Option<ElementId>, color: [f32; 4], c: P2, r: f64, width: f64) {
        self.push(id, color, Shape::Circle { c, r, width });
    }

    pub fn text(&mut self, color: [f32; 4], at: P2, size: f64, text: &str, anchor: Anchor) {
        self.push(
            None,
            color,
            Shape::Text {
                at,
                size,
                text: text.into(),
                anchor,
                rot: 0.0,
                tf: TextTf::default(),
            },
        );
    }

    /// 塗り。`rings[0]` が外周、残りが穴
    pub fn fill(&mut self, id: Option<ElementId>, color: [f32; 4], rings: Vec<Vec<P2>>) {
        if rings.is_empty() {
            return;
        }
        let ls = |r: &Vec<P2>| LineString::from(r.clone());
        let t = Polygon::new(ls(&rings[0]), rings[1..].iter().map(ls).collect()).earcut_triangulation();
        let v = |i: usize| t.vertices[i];
        let tris = t
            .triangle_indices
            .as_chunks::<3>()
            .0
            .iter()
            .map(|c| [v(c[0]), v(c[1]), v(c[2])])
            .collect();
        self.push(id, color, Shape::Fill { rings, tris });
    }

    /// 輪郭線
    pub fn outline(&mut self, id: Option<ElementId>, color: [f32; 4], rings: &[Vec<P2>], width: f64) {
        for r in rings {
            for i in 0..r.len() {
                self.line(id, color, r[i], r[(i + 1) % r.len()], width);
            }
        }
    }

    /// 45° のハッチング(偶奇規則で多角形の内側だけ)
    pub fn hatch(&mut self, id: Option<ElementId>, color: [f32; 4], rings: &[Vec<P2>], spacing: f64, width: f64) {
        // u = x - y が一定の線で切る
        let us = rings.iter().flatten().map(|p| p[0] - p[1]);
        let (lo, hi) = us.fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), u| (a.min(u), b.max(u)));
        let mut u = (lo / spacing).ceil() * spacing;
        while u < hi {
            // 線 x - y = u と辺の交点を、線に沿った位置 s = x + y で並べる
            let mut s: Vec<f64> = Vec::new();
            for r in rings {
                for i in 0..r.len() {
                    let (a, b) = (r[i], r[(i + 1) % r.len()]);
                    let (fa, fb) = (a[0] - a[1] - u, b[0] - b[1] - u);
                    if (fa > 0.0) != (fb > 0.0) {
                        let t = fa / (fa - fb);
                        s.push(a[0] + a[1] + t * (b[0] + b[1] - a[0] - a[1]));
                    }
                }
            }
            s.sort_by(f64::total_cmp);
            for c in s.as_chunks::<2>().0 {
                let p = |s: f64| [(s + u) / 2.0, (s - u) / 2.0];
                self.line(id, color, p(c[0]), p(c[1]), width);
            }
            u += spacing;
        }
    }

    /// 寸法線: `a`→`b` を、法線 `n`(単位ベクトル)の向きに `off` 離して引く。値は mm
    pub fn dim(&mut self, color: [f32; 4], a: P2, b: P2, n: P2, off: f64, mm: f64) {
        let at = |p: P2, d: f64| [p[0] + n[0] * d, p[1] + n[1] * d];
        let (w, tick) = (0.13 * mm, 1.2 * mm);
        self.line(None, color, at(a, off - 1.5 * mm), at(a, off + mm), w);
        self.line(None, color, at(b, off - 1.5 * mm), at(b, off + mm), w);
        let (pa, pb) = (at(a, off), at(b, off));
        self.line(None, color, pa, pb, w);
        let e = [(pb[0] - pa[0]).signum(), (pb[1] - pa[1]).signum()];
        for p in [pa, pb] {
            // 斜めの止め記号
            let d = [(e[0] + e[1]) * tick / 2.0, (e[1] - e[0]) * tick / 2.0];
            self.line(
                None,
                color,
                [p[0] - d[0], p[1] - d[1]],
                [p[0] + d[0], p[1] + d[1]],
                2.0 * w,
            );
        }
        let len = (b[0] - a[0]).hypot(b[1] - a[1]) * 1000.0;
        let mid = at([(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0], off + 1.6 * mm);
        self.text(color, mid, 2.5 * mm, &thousands(len.round() as i64), Anchor::Center);
    }

    /// 全体の範囲 (min, max)
    pub fn bounds(&self) -> (P2, P2) {
        let mut lo = [f64::INFINITY; 2];
        let mut hi = [f64::NEG_INFINITY; 2];
        let mut add = |p: P2, r: f64| {
            for k in 0..2 {
                lo[k] = lo[k].min(p[k] - r);
                hi[k] = hi[k].max(p[k] + r);
            }
        };
        for it in &self.items {
            match &it.shape {
                Shape::Line { a, b, .. } => {
                    add(*a, 0.0);
                    add(*b, 0.0);
                }
                Shape::Fill { rings, .. } => rings.iter().flatten().for_each(|p| add(*p, 0.0)),
                Shape::Circle { c, r, .. } => add(*c, *r),
                Shape::Text { at, size, .. } => add(*at, *size),
            }
        }
        (lo, hi)
    }

    /// 矩形 `lo`〜`hi` で選ぶ要素。窓選択(`crossing` が偽)は外接箱が矩形に収まるもの、交差選択は外接箱が触れるもの
    pub fn select_rect(&self, lo: P2, hi: P2, crossing: bool) -> Vec<ElementId> {
        let mut boxes: Vec<(ElementId, P2, P2)> = Vec::new();
        for it in &self.items {
            let Some(id) = it.id else { continue };
            let mut pts: Vec<P2> = Vec::new();
            let mut pad = 0.0;
            match &it.shape {
                Shape::Line { a, b, .. } => pts.extend([*a, *b]),
                Shape::Fill { rings, .. } => pts.extend(rings.iter().flatten().copied()),
                Shape::Circle { c, r, .. } => {
                    pts.push(*c);
                    pad = *r;
                }
                Shape::Text { .. } => continue,
            }
            if pts.is_empty() {
                continue;
            }
            let (mut a, mut b) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
            for p in pts {
                for k in 0..2 {
                    a[k] = a[k].min(p[k] - pad);
                    b[k] = b[k].max(p[k] + pad);
                }
            }
            match boxes.iter_mut().find(|x| x.0 == id) {
                Some(x) => {
                    for k in 0..2 {
                        x.1[k] = x.1[k].min(a[k]);
                        x.2[k] = x.2[k].max(b[k]);
                    }
                }
                None => boxes.push((id, a, b)),
            }
        }
        boxes
            .into_iter()
            .filter(|(_, a, b)| {
                if crossing {
                    (0..2).all(|k| a[k] <= hi[k] && b[k] >= lo[k])
                } else {
                    (0..2).all(|k| a[k] >= lo[k] && b[k] <= hi[k])
                }
            })
            .map(|x| x.0)
            .collect()
    }

    /// `p` の要素。手前(後に描いたもの)から探す。`tol` は図面の単位
    pub fn pick(&self, p: P2, tol: f64) -> Option<ElementId> {
        self.items.iter().rev().filter(|it| it.id.is_some()).find_map(|it| {
            let hit = match &it.shape {
                Shape::Line { a, b, width, .. } => dist_seg(p, *a, *b) <= tol + width / 2.0,
                Shape::Fill { rings, .. } => inside(rings, p),
                Shape::Circle { c, r, .. } => (p[0] - c[0]).hypot(p[1] - c[1]) <= r + tol,
                Shape::Text { .. } => false,
            };
            hit.then_some(it.id).flatten()
        })
    }

    /// `p` に重なる要素すべて(手前から。重複なし)。Tab で候補を切り替えるのに使う
    pub fn pick_all(&self, p: P2, tol: f64) -> Vec<ElementId> {
        let mut out: Vec<ElementId> = Vec::new();
        for it in self.items.iter().rev() {
            let Some(id) = it.id else { continue };
            let hit = match &it.shape {
                Shape::Line { a, b, width, .. } => dist_seg(p, *a, *b) <= tol + width / 2.0,
                Shape::Fill { rings, .. } => inside(rings, p),
                Shape::Circle { c, r, .. } => (p[0] - c[0]).hypot(p[1] - c[1]) <= r + tol,
                Shape::Text { .. } => false,
            };
            if hit && !out.contains(&id) {
                out.push(id);
            }
        }
        out
    }

    /// SVG(1 単位 = 1 mm の紙。`scale` は縮尺の分母)
    pub fn to_svg(&self, scale: f64) -> String {
        let k = 1000.0 / scale;
        let (lo, hi) = self.bounds();
        let (w, h) = ((hi[0] - lo[0]) * k, (hi[1] - lo[1]) * k);
        let x = |p: P2| (p[0] - lo[0]) * k;
        let y = |p: P2| (hi[1] - p[1]) * k;
        let col = |c: [f32; 4]| {
            format!(
                "#{:02x}{:02x}{:02x}",
                (c[0] * 255.0) as u8,
                (c[1] * 255.0) as u8,
                (c[2] * 255.0) as u8
            )
        };
        let mut s = format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w:.1}mm\" height=\"{h:.1}mm\" viewBox=\"0 0 {w:.2} {h:.2}\">\n<rect width=\"100%\" height=\"100%\" fill=\"#fff\"/>\n"
        );
        for it in &self.items {
            // 半透明の色(比較の旧版のゴーストなど)は不透明度を付ける
            let c = col(it.color);
            let c = if it.color[3] < 0.999 {
                format!("{c}\" opacity=\"{:.2}", it.color[3])
            } else {
                c
            };
            let _ = match &it.shape {
                Shape::Line { a, b, width, dashed } => writeln!(
                    s,
                    "<line x1=\"{:.2}\" y1=\"{:.2}\" x2=\"{:.2}\" y2=\"{:.2}\" stroke=\"{c}\" stroke-width=\"{:.2}\"{}/>",
                    x(*a),
                    y(*a),
                    x(*b),
                    y(*b),
                    width * k,
                    if *dashed { " stroke-dasharray=\"4 1 1 1\"" } else { "" }
                ),
                Shape::Fill { rings, .. } => {
                    let d: String = rings
                        .iter()
                        .map(|r| {
                            let pts: Vec<String> = r.iter().map(|p| format!("{:.2},{:.2}", x(*p), y(*p))).collect();
                            format!("M{}Z", pts.join("L"))
                        })
                        .collect();
                    writeln!(s, "<path d=\"{d}\" fill=\"{c}\" fill-rule=\"evenodd\"/>")
                }
                Shape::Circle { c: o, r, width } => writeln!(
                    s,
                    "<circle cx=\"{:.2}\" cy=\"{:.2}\" r=\"{:.2}\" fill=\"#fff\" stroke=\"{c}\" stroke-width=\"{:.2}\"/>",
                    x(*o),
                    y(*o),
                    r * k,
                    width * k
                ),
                Shape::Text {
                    at,
                    size,
                    text,
                    anchor,
                    rot,
                    ..
                } => writeln!(
                    s,
                    "<text x=\"{:.2}\" y=\"{:.2}\" font-size=\"{:.2}\" fill=\"{c}\" text-anchor=\"{}\" dominant-baseline=\"central\"{}>{}</text>",
                    x(*at),
                    y(*at),
                    size * k,
                    if *anchor == Anchor::Center { "middle" } else { "start" },
                    if *rot == 0.0 {
                        String::new()
                    } else {
                        format!(
                            " transform=\"rotate({:.2} {:.2} {:.2})\"",
                            -rot.to_degrees(),
                            x(*at),
                            y(*at)
                        )
                    },
                    text.replace('&', "&amp;").replace('<', "&lt;")
                ),
            };
        }
        s + "</svg>\n"
    }
}

/// 12345 → "12,345"
pub fn thousands(v: i64) -> String {
    let s = v.abs().to_string();
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    if v < 0 { format!("-{out}") } else { out }
}

fn dist_seg(p: P2, a: P2, b: P2) -> f64 {
    let (ab, ap) = ([b[0] - a[0], b[1] - a[1]], [p[0] - a[0], p[1] - a[1]]);
    let l2 = ab[0] * ab[0] + ab[1] * ab[1];
    let t = if l2 > 0.0 {
        ((ap[0] * ab[0] + ap[1] * ab[1]) / l2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (ap[0] - ab[0] * t).hypot(ap[1] - ab[1] * t)
}

/// 偶奇規則の内外判定
fn inside(rings: &[Vec<P2>], p: P2) -> bool {
    let mut c = false;
    for r in rings {
        for i in 0..r.len() {
            let (a, b) = (r[i], r[(i + 1) % r.len()]);
            if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < a[0] + (p[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0]) {
                c = !c;
            }
        }
    }
    c
}

#[cfg(test)]
mod lod_tests {
    use super::*;

    #[test]
    fn lod_drops_tiny_and_merges_small() {
        let mut d = Drawing::default();
        let c = [1.0, 0.0, 0.0, 1.0];
        d.line(None, c, [0.0, 0.0], [0.1, 0.0], 0.0); // 0.1 px
        d.line(None, c, [0.0, 0.0], [1.0, 0.0], 0.0); // 1 px
        d.line(None, c, [0.1, 0.0], [1.1, 0.0], 0.0); // 同じ格子
        d.line(None, c, [0.0, 0.0], [10.0, 0.0], 0.0); // 10 px
        d.text(c, [0.0, 0.0], 1.0, "x", Anchor::Center); // 1 px の文字
        assert_eq!(d.clone().lod(1.0, 100).items.len(), 2);
        assert_eq!(d.lod(1.0, 1).items.len(), 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fill_pick_hatch() {
        let sq = |s: f64| vec![[-s, -s], [s, -s], [s, s], [-s, s]];
        let mut d = Drawing::default();
        d.fill(Some(ElementId(1)), [0.0; 4], vec![sq(2.0), sq(1.0)]);
        // 穴のある正方形は 8 三角形
        let Shape::Fill { tris, .. } = &d.items[0].shape else {
            unreachable!()
        };
        assert_eq!(tris.len(), 8);
        assert_eq!(d.pick([1.5, 0.0], 0.0), Some(ElementId(1)));
        assert_eq!(d.pick([0.0, 0.0], 0.0), None);
        d.hatch(None, [0.0; 4], &[sq(1.0)], 0.5, 0.01);
        assert!(d.items.len() > 3);
        assert_eq!(thousands(80000), "80,000");
        assert!(d.to_svg(200.0).contains("evenodd"));
    }
}
