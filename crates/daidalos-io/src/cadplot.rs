//! CAD 図形の平面図への描画。色・線の太さ・線種(破線・一点鎖線など)・文字・塗り・ハッチ・ブロック・寸法を、図面の単位から m に直して `Item` にする。

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use acadrust::CadDocument;
use acadrust::entities::{
    BoundaryEdge, Dimension, EntityType, HorizontalAlignment, TextHorizontalAlignment, TextVerticalAlignment,
    VerticalAlignment,
};
use acadrust::types::{Color, Vector2, Vector3};
use daidalos_core::{Document, ElementId};
use daidalos_view::drawing::{Anchor, Drawing, Item, Shape, TextTf};

use crate::cadtext::{self, Layout, Out, Params};

use crate::cadent::{self, CadDoc, CadEntity, CadLayer};

pub type P = [f64; 2];
const SEG: usize = 64;
const TAU: f64 = std::f64::consts::TAU;
/// ブロックの入れ子の深さ
const DEPTH: usize = 8;

/// 平面図に描く種類(それ以外も要素としては持つ)
pub fn drawn(kind: &str) -> bool {
    matches!(
        kind,
        "Point"
            | "Line"
            | "Circle"
            | "Arc"
            | "Ellipse"
            | "Polyline"
            | "Polyline2D"
            | "Polyline3D"
            | "LwPolyline"
            | "Text"
            | "MText"
            | "Spline"
            | "Hatch"
            | "Solid"
            | "Face3D"
            | "Insert"
            | "Ray"
            | "XLine"
            | "Leader"
            | "MultiLeader"
            | "Dimension"
    )
}

// ---- 幾何 ----

/// 曲線を折れ線にしたもの
#[derive(Clone, Debug, PartialEq)]
pub struct Poly {
    pub pts: Vec<P>,
    pub closed: bool,
}

fn xy(v: &Vector3) -> P {
    [v.x, v.y]
}

fn xy2(v: &Vector2) -> P {
    [v.x, v.y]
}

/// 反時計回りの円弧(ラジアン)。終わりが始めより小さければ 1 周ぶん足す
pub fn arc_pts(c: P, r: f64, a0: f64, a1: f64) -> Vec<P> {
    let mut a1 = a1;
    while a1 <= a0 {
        a1 += TAU;
    }
    let n = (((a1 - a0) / TAU * SEG as f64).ceil() as usize).max(2);
    (0..=n)
        .map(|i| {
            let a = a0 + (a1 - a0) * i as f64 / n as f64;
            [c[0] + r * a.cos(), c[1] + r * a.sin()]
        })
        .collect()
}

/// `p` から `q` へのふくらみ(bulge)つきの線分。`p` は含めない
fn bulge_pts(p: P, q: P, b: f64) -> Vec<P> {
    let (dx, dy) = (q[0] - p[0], q[1] - p[1]);
    let d = dx.hypot(dy);
    if b.abs() < 1e-12 || d < 1e-12 {
        return vec![q];
    }
    let theta = 4.0 * b.atan();
    let off = d / 4.0 * (1.0 / b - b);
    let c = [(p[0] + q[0]) / 2.0 - dy / d * off, (p[1] + q[1]) / 2.0 + dx / d * off];
    let r = d / 4.0 * (1.0 / b + b).abs();
    let a0 = (p[1] - c[1]).atan2(p[0] - c[0]);
    let n = ((theta.abs() / TAU * SEG as f64).ceil() as usize).max(1);
    let mut v: Vec<P> = (1..n)
        .map(|i| {
            let a = a0 + theta * i as f64 / n as f64;
            [c[0] + r * a.cos(), c[1] + r * a.sin()]
        })
        .collect();
    v.push(q);
    v
}

fn bulge_poly(vs: &[(P, f64)], closed: bool) -> Poly {
    let mut pts = Vec::new();
    if let Some(f) = vs.first() {
        pts.push(f.0);
    }
    let n = vs.len();
    for i in 0..n.saturating_sub(1) + usize::from(closed && n > 2) {
        let (p, b) = vs[i];
        let q = vs[(i + 1) % n].0;
        pts.extend(bulge_pts(p, q, b));
    }
    if closed && pts.len() > 1 && pts.first() == pts.last() {
        pts.pop();
    }
    Poly { pts, closed }
}

fn ellipse_pts(c: P, major: P, ratio: f64, t0: f64, t1: f64) -> Vec<P> {
    let minor = [-major[1] * ratio, major[0] * ratio];
    let mut t1 = t1;
    while t1 <= t0 {
        t1 += TAU;
    }
    let n = (((t1 - t0) / TAU * SEG as f64).ceil() as usize).max(2);
    (0..=n)
        .map(|i| {
            let t = t0 + (t1 - t0) * i as f64 / n as f64;
            [
                c[0] + major[0] * t.cos() + minor[0] * t.sin(),
                c[1] + major[1] * t.cos() + minor[1] * t.sin(),
            ]
        })
        .collect()
}

/// NURBS を折れ線にする(Cox-de Boor)。節点が合わなければ制御点・通過点をそのまま結ぶ
fn spline_pts(s: &acadrust::entities::Spline) -> Vec<P> {
    let n = s.control_points.len();
    let p = s.degree.max(1) as usize;
    if n < p + 1 || s.knots.len() != n + p + 1 {
        let src = if s.fit_points.len() >= 2 {
            &s.fit_points
        } else {
            &s.control_points
        };
        return src.iter().map(xy).collect();
    }
    let k = &s.knots;
    let (t0, t1) = (k[p], k[n]);
    let m = (n * 8).clamp(32, 2000);
    let rational = s.weights.len() == n;
    (0..=m)
        .map(|j| {
            let t = (t0 + (t1 - t0) * j as f64 / m as f64).min(t1 - 1e-12 * (t1 - t0).abs());
            let span = (p..n).rev().find(|&i| k[i] <= t).unwrap_or(p);
            let mut nb = vec![0.0; p + 1];
            nb[0] = 1.0;
            let (mut left, mut right) = (vec![0.0; p + 1], vec![0.0; p + 1]);
            for d in 1..=p {
                left[d] = t - k[span + 1 - d];
                right[d] = k[span + d] - t;
                let mut saved = 0.0;
                for r in 0..d {
                    let den = right[r + 1] + left[d - r];
                    let tmp = if den.abs() < 1e-15 { 0.0 } else { nb[r] / den };
                    nb[r] = saved + right[r + 1] * tmp;
                    saved = left[d - r] * tmp;
                }
                nb[d] = saved;
            }
            let (mut x, mut y, mut w) = (0.0, 0.0, 0.0);
            for (i, b) in nb.iter().enumerate() {
                let idx = span - p + i;
                let wt = if rational { s.weights[idx] } else { 1.0 };
                x += b * wt * s.control_points[idx].x;
                y += b * wt * s.control_points[idx].y;
                w += b * wt;
            }
            if w.abs() < 1e-15 { [x, y] } else { [x / w, y / w] }
        })
        .collect()
}

fn rect4(e: &[Vector3; 4]) -> Vec<P> {
    let mut v = vec![xy(&e[0]), xy(&e[1]), xy(&e[3]), xy(&e[2])];
    if v[2] == v[3] {
        v.pop();
    }
    v
}

/// 線で描く図形を折れ線にする(文字・塗り・ブロック・寸法は含まない)
pub fn flatten(e: &EntityType) -> Vec<Poly> {
    let one = |pts: Vec<P>, closed: bool| vec![Poly { pts, closed }];
    match e {
        EntityType::Line(l) => one(vec![xy(&l.start), xy(&l.end)], false),
        EntityType::Circle(c) => {
            let mut v = arc_pts(xy(&c.center), c.radius, 0.0, TAU);
            v.pop();
            one(v, true)
        }
        EntityType::Arc(a) => one(arc_pts(xy(&a.center), a.radius, a.start_angle, a.end_angle), false),
        EntityType::Ellipse(el) => {
            let full =
                (el.end_parameter - el.start_parameter).abs() >= TAU - 1e-9 || el.end_parameter == el.start_parameter;
            let (t0, t1) = if full {
                (0.0, TAU)
            } else {
                (el.start_parameter, el.end_parameter)
            };
            let mut v = ellipse_pts(xy(&el.center), xy(&el.major_axis), el.minor_axis_ratio, t0, t1);
            if full {
                v.pop();
            }
            one(v, full)
        }
        EntityType::LwPolyline(p) => {
            let vs: Vec<(P, f64)> = p.vertices.iter().map(|v| (xy2(&v.location), v.bulge)).collect();
            vec![bulge_poly(&vs, p.is_closed)]
        }
        EntityType::Polyline2D(p) => {
            let vs: Vec<(P, f64)> = p.vertices.iter().map(|v| (xy(&v.location), v.bulge)).collect();
            vec![bulge_poly(&vs, p.flags.is_closed())]
        }
        EntityType::Polyline3D(p) => one(p.vertices.iter().map(|v| xy(&v.position)).collect(), p.flags.closed),
        EntityType::Polyline(p) => one(
            p.vertices.iter().map(|v| xy(&v.location)).collect(),
            p.flags.is_closed(),
        ),
        EntityType::Spline(s) => one(spline_pts(s), s.flags.closed),
        EntityType::Solid(s) => one(
            rect4(&[s.first_corner, s.second_corner, s.third_corner, s.fourth_corner]),
            true,
        ),
        EntityType::Face3D(f) => one(
            vec![
                xy(&f.first_corner),
                xy(&f.second_corner),
                xy(&f.third_corner),
                xy(&f.fourth_corner),
            ],
            true,
        ),
        EntityType::Leader(l) => one(l.vertices.iter().map(xy).collect(), false),
        EntityType::MultiLeader(m) => m
            .context
            .leader_roots
            .iter()
            .flat_map(|r| r.lines.iter())
            .map(|l| Poly {
                pts: l.points.iter().map(xy).collect(),
                closed: false,
            })
            .collect(),
        _ => vec![],
    }
}

pub fn length(ps: &[Poly]) -> f64 {
    ps.iter()
        .map(|p| {
            let n = p.pts.len();
            (0..n.saturating_sub(1) + usize::from(p.closed && n > 2))
                .map(|i| {
                    let (a, b) = (p.pts[i], p.pts[(i + 1) % n]);
                    (b[0] - a[0]).hypot(b[1] - a[1])
                })
                .sum::<f64>()
        })
        .sum()
}

pub fn area(pts: &[P]) -> f64 {
    let n = pts.len();
    (0..n)
        .map(|i| pts[i][0] * pts[(i + 1) % n][1] - pts[(i + 1) % n][0] * pts[i][1])
        .sum::<f64>()
        .abs()
        / 2.0
}

// ---- 変換 ----

/// x' = a x + c y + e、y' = b x + d y + f
#[derive(Clone, Copy, Debug)]
pub struct Xf([f64; 6]);

impl Xf {
    pub const ID: Xf = Xf([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);

    fn pt(&self, p: P) -> P {
        let m = &self.0;
        [m[0] * p[0] + m[2] * p[1] + m[4], m[1] * p[0] + m[3] * p[1] + m[5]]
    }

    fn lin(&self, p: P) -> P {
        let m = &self.0;
        [m[0] * p[0] + m[2] * p[1], m[1] * p[0] + m[3] * p[1]]
    }

    fn rot(&self) -> f64 {
        self.0[1].atan2(self.0[0])
    }

    fn scale(&self) -> f64 {
        self.0[0].hypot(self.0[1])
    }

    /// `self` を外側にして `inner` を先に適用する
    fn after(&self, inner: &Xf) -> Xf {
        let (o, i) = (&self.0, &inner.0);
        Xf([
            o[0] * i[0] + o[2] * i[1],
            o[1] * i[0] + o[3] * i[1],
            o[0] * i[2] + o[2] * i[3],
            o[1] * i[2] + o[3] * i[3],
            o[0] * i[4] + o[2] * i[5] + o[4],
            o[1] * i[4] + o[3] * i[5] + o[5],
        ])
    }

    fn insert(at: P, rot: f64, sx: f64, sy: f64, base: P) -> Xf {
        let (s, c) = rot.sin_cos();
        let m = Xf([c * sx, s * sx, -s * sy, c * sy, at[0], at[1]]);
        m.after(&Xf([1.0, 0.0, 0.0, 1.0, -base[0], -base[1]]))
    }
}

// ---- 文字 ----

/// TEXT の揃え → (水平 0 左・1 中・2 右・3 アライン・4 中央・5 フィット, 垂直 0 基線・1 下・2 中・3 上)
fn text_align(h: TextHorizontalAlignment, v: TextVerticalAlignment) -> (u8, u8) {
    let ha = match h {
        TextHorizontalAlignment::Left => 0,
        TextHorizontalAlignment::Center => 1,
        TextHorizontalAlignment::Right => 2,
        TextHorizontalAlignment::Aligned => 3,
        TextHorizontalAlignment::Middle => 4,
        TextHorizontalAlignment::Fit => 5,
    };
    let va = match v {
        TextVerticalAlignment::Baseline => 0,
        TextVerticalAlignment::Bottom => 1,
        TextVerticalAlignment::Middle => 2,
        TextVerticalAlignment::Top => 3,
    };
    (ha, va)
}

fn attr_align(h: HorizontalAlignment, v: VerticalAlignment) -> (u8, u8) {
    let ha = match h {
        HorizontalAlignment::Left => 0,
        HorizontalAlignment::Center => 1,
        HorizontalAlignment::Right => 2,
        HorizontalAlignment::Aligned => 3,
        HorizontalAlignment::Middle => 4,
        HorizontalAlignment::Fit => 5,
    };
    let va = match v {
        VerticalAlignment::Baseline => 0,
        VerticalAlignment::Bottom => 1,
        VerticalAlignment::Middle => 2,
        VerticalAlignment::Top => 3,
    };
    (ha, va)
}

/// MTEXT の書式コードを除いた行ごとの読める文字
pub fn mtext_lines(s: &str) -> Vec<String> {
    cadtext::plain_lines(&cadtext::parse_mtext(s))
}

// ---- 描画 ----

#[derive(Clone)]
struct Sty {
    id: Option<ElementId>,
    layer: String,
    color: [f32; 4],
    /// 1/100 mm
    lw: f64,
    lt: String,
    /// 線種の長さ(図面の単位。LTSCALE 込み)
    pat: Vec<f64>,
}

struct Env<'a> {
    unit: f64,
    k: f64,
    ltg: f64,
    layers: HashMap<String, &'a CadLayer>,
    lts: HashMap<String, Vec<f64>>,
    base: Option<&'a CadDocument>,
}

struct Cx<'a> {
    env: &'a Env<'a>,
    out: Vec<Item>,
}

struct Raw<'a> {
    layer: &'a str,
    color: Color,
    lw: i32,
    lt: &'a str,
    ltscale: f64,
}

impl<'a> Cx<'a> {
    fn resolve(&self, r: &Raw, inh: Option<&Sty>, id: Option<ElementId>) -> Option<Sty> {
        let env = self.env;
        let layer = match inh {
            Some(i) if r.layer == "0" => i.layer.as_str(),
            _ => r.layer,
        };
        let l = env.layers.get(&layer.to_lowercase());
        if l.is_some_and(|l| !l.on || l.frozen) {
            return None;
        }
        let ink = daidalos_view::rgb(daidalos_view::plan::INK);
        let lcolor = l
            .and_then(|l| cadent::parse_color(&l.color))
            .and_then(cadent::rgba)
            .unwrap_or(ink);
        let color = match r.color {
            Color::ByLayer | Color::None => lcolor,
            Color::ByBlock => inh.map_or(lcolor, |i| i.color),
            c => cadent::rgba(c).unwrap_or(ink),
        };
        let lw_layer = l.map_or(-3, |l| l.lineweight);
        let lw = match r.lw {
            -1 => lw_layer,
            -2 => inh.map_or(lw_layer, |i| i.lw as i32),
            v => v,
        };
        let lw = if lw < 0 { 18.0 } else { lw as f64 };
        let lt = match r.lt.to_lowercase().as_str() {
            "" | "bylayer" => l.map_or(String::new(), |l| l.linetype.clone()),
            "byblock" => inh.map_or_else(|| l.map_or(String::new(), |l| l.linetype.clone()), |i| i.lt.clone()),
            _ => r.lt.to_string(),
        };
        let sc = r.ltscale * env.ltg;
        let pat = env
            .lts
            .get(&lt.to_lowercase())
            .map(|p| p.iter().map(|v| v * sc).collect())
            .unwrap_or_default();
        Some(Sty {
            id,
            layer: layer.to_string(),
            color,
            lw,
            lt,
            pat,
        })
    }

    fn resolve_common(&self, c: &acadrust::entities::EntityCommon, inh: &Sty) -> Option<Sty> {
        if c.invisible {
            return None;
        }
        self.resolve(
            &Raw {
                layer: &c.layer,
                color: c.color,
                lw: c.line_weight.value() as i32,
                lt: &c.linetype,
                ltscale: c.linetype_scale,
            },
            Some(inh),
            inh.id,
        )
    }

    fn width(&self, s: &Sty) -> f64 {
        s.lw.max(5.0) / 100.0 * self.env.k
    }

    fn seg(&mut self, a: P, b: P, s: &Sty) {
        let u = self.env.unit;
        let w = self.width(s);
        self.out.push(Item {
            id: s.id,
            color: s.color,
            shape: Shape::Line {
                a: [a[0] * u, a[1] * u],
                b: [b[0] * u, b[1] * u],
                width: w,
                dashed: false,
            },
        });
    }

    /// 折れ線を、線種に従って破線などに分けて描く(角で位相を持ち越す)
    fn polyline(&mut self, pts: &[P], closed: bool, xf: &Xf, s: &Sty) {
        let mut v: Vec<P> = pts.iter().map(|p| xf.pt(*p)).collect();
        if closed && v.len() > 2 {
            v.push(v[0]);
        }
        let total: f64 = v.windows(2).map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1])).sum();
        let plen: f64 = s.pat.iter().map(|x| x.abs()).sum();
        if plen < 1e-12 || total / plen > 4000.0 || s.pat.len() < 2 {
            for w in v.windows(2) {
                self.seg(w[0], w[1], s);
            }
            return;
        }
        let dot = (self.width(s) / self.env.unit).max(plen * 1e-3);
        let (mut idx, mut rem) = (0usize, s.pat[0].abs());
        for w in v.windows(2) {
            let (a, b) = (w[0], w[1]);
            let len = (b[0] - a[0]).hypot(b[1] - a[1]);
            if len < 1e-12 {
                continue;
            }
            let (ux, uy) = ((b[0] - a[0]) / len, (b[1] - a[1]) / len);
            let at = |t: f64| [a[0] + ux * t, a[1] + uy * t];
            let mut pos = 0.0;
            let mut guard = 0;
            while pos < len && guard < 100_000 {
                guard += 1;
                let e = s.pat[idx];
                if e == 0.0 {
                    self.seg(at(pos), at((pos + dot).min(len)), s);
                    idx = (idx + 1) % s.pat.len();
                    rem = s.pat[idx].abs();
                    continue;
                }
                let take = rem.min(len - pos);
                if e > 0.0 {
                    self.seg(at(pos), at(pos + take), s);
                }
                pos += take;
                rem -= take;
                if rem <= 1e-12 {
                    idx = (idx + 1) % s.pat.len();
                    rem = s.pat[idx].abs();
                }
            }
        }
    }

    fn fill(&mut self, rings: Vec<Vec<P>>, xf: &Xf, s: &Sty) {
        let u = self.env.unit;
        let rings: Vec<Vec<P>> = rings
            .into_iter()
            .map(|r| {
                r.into_iter()
                    .map(|p| {
                        let q = xf.pt(p);
                        [q[0] * u, q[1] * u]
                    })
                    .collect::<Vec<_>>()
            })
            .filter(|r| r.len() >= 3)
            .collect();
        if rings.is_empty() {
            return;
        }
        let mut d = Drawing::default();
        d.fill(s.id, s.color, rings);
        self.out.extend(d.items);
    }

    /// 配置した文字の塊を項目にする。`o` は塊の原点(図面の座標・変換済み)、`rot` は全体の回転。
    /// `(dx, dy)` は塊の中での平行移動、`flip` は鏡像、`ob` は本文の傾き
    #[allow(clippy::too_many_arguments)]
    fn place(&mut self, lay: &Layout, o: P, rot: f64, sc: f64, flip: (bool, bool), ob: f64, d: P, s: &Sty) {
        let u = self.env.unit;
        let (sn, cs) = rot.sin_cos();
        let to = |x: f64, y: f64| -> P {
            let (mut lx, mut ly) = (x + d[0], y + d[1]);
            if flip.0 {
                lx = -lx;
            }
            if flip.1 {
                ly = -ly;
            }
            let (lx, ly) = (lx * sc, ly * sc);
            [o[0] + cs * lx - sn * ly, o[1] + sn * lx + cs * ly]
        };
        for it in &lay.items {
            match it {
                Out::Text {
                    x,
                    y,
                    h,
                    text,
                    wf,
                    oblique,
                    color,
                } => {
                    // 画面側は文字の縦の中央に置くので、基線から 0.35 h 上へ
                    let yc = if flip.1 { y - 0.35 * h } else { y + 0.35 * h };
                    let p = to(*x, yc);
                    let col = color.and_then(cadent::rgba).unwrap_or(s.color);
                    self.out.push(Item {
                        id: s.id,
                        color: col,
                        shape: Shape::Text {
                            at: [p[0] * u, p[1] * u],
                            size: h * sc * u,
                            text: text.clone(),
                            anchor: Anchor::Left,
                            rot,
                            tf: TextTf {
                                width: *wf,
                                oblique: ob + oblique,
                                flip_x: flip.0,
                                flip_y: flip.1,
                            },
                        },
                    });
                }
                Out::Rule { x0, x1, y, color } => {
                    let thin = Sty {
                        lw: 9.0,
                        pat: vec![],
                        color: color.and_then(cadent::rgba).unwrap_or(s.color),
                        ..s.clone()
                    };
                    self.seg(to(*x0, *y), to(*x1, *y), &thin);
                }
            }
        }
    }

    /// 1 行の文字(寸法の文字など)。`ha` は 0 左・1 中・2 右、`va` は 0 基線・1 下・2 中・3 上
    #[allow(clippy::too_many_arguments)]
    fn text(&mut self, at: P, h: f64, rot: f64, text: &str, ha: u8, va: u8, s: &Sty) {
        if text.trim().is_empty() || h <= 0.0 {
            return;
        }
        let lay = cadtext::layout(
            &cadtext::parse_text(text),
            &Params {
                h,
                wf: 1.0,
                width: 0.0,
                spacing: 1.0,
                col: 0,
            },
        );
        self.place_line(&lay, at, h, rot, 1.0, (false, false), 0.0, ha, va, s);
    }

    #[allow(clippy::too_many_arguments)]
    fn place_line(
        &mut self,
        lay: &Layout,
        at: P,
        h: f64,
        rot: f64,
        sc: f64,
        flip: (bool, bool),
        ob: f64,
        ha: u8,
        va: u8,
        s: &Sty,
    ) {
        let dx = [0.0, -lay.box_w / 2.0, -lay.box_w][ha.min(2) as usize];
        let base = [0.0, 0.2 * h, -0.35 * h, -0.7 * h][va.min(3) as usize];
        self.place(lay, at, rot, sc, flip, ob, [dx, base + 0.7 * h], s);
    }

    /// TEXT・ATTRIB の共通部分。`ha` は DXF の水平揃え(0 左・1 中・2 右・3 アライン・4 中央(上下とも)・5 フィット)、`va` は垂直揃え
    #[allow(clippy::too_many_arguments)]
    fn text_entity(
        &mut self,
        value: &str,
        ins: P,
        align: Option<P>,
        h: f64,
        rot: f64,
        wf: f64,
        oblique: f64,
        gen_flags: i16,
        ha: u8,
        va: u8,
        xf: &Xf,
        s: &Sty,
    ) {
        if value.trim().is_empty() || h <= 0.0 {
            return;
        }
        let lines = cadtext::parse_text(value);
        let wf = if wf > 0.0 { wf } else { 1.0 };
        let lay = |h: f64, wf: f64| {
            cadtext::layout(
                &lines,
                &Params {
                    h,
                    wf,
                    width: 0.0,
                    spacing: 1.0,
                    col: 0,
                },
            )
        };
        let flip = (gen_flags & 2 != 0, gen_flags & 4 != 0);
        let (mut h, mut wf, mut rot) = (h, wf, rot);
        let (at, ha_, va_) = if ha == 3 || ha == 5 {
            let Some(a) = align else { return };
            let l = (a[0] - ins[0]).hypot(a[1] - ins[1]);
            let w0 = lay(h, 1.0).box_w / h;
            if w0 > 1e-12 && l > 1e-12 {
                if ha == 5 {
                    wf = l / (w0 * h);
                } else {
                    h = l / (w0 * wf);
                }
            }
            rot = (a[1] - ins[1]).atan2(a[0] - ins[0]);
            (ins, 0, va)
        } else if ha == 4 {
            (align.unwrap_or(ins), 1, 2)
        } else if ha != 0 || va != 0 {
            (align.unwrap_or(ins), ha, va)
        } else {
            (ins, 0, 0)
        };
        let l = lay(h, wf);
        let o = xf.pt(at);
        self.place_line(&l, o, h, rot + xf.rot(), xf.scale(), flip, oblique, ha_, va_, s);
    }

    #[allow(clippy::too_many_arguments)]
    fn mtext_block(
        &mut self,
        value: &str,
        at: P,
        h: f64,
        rot: f64,
        width: f64,
        spacing: f64,
        attach: i32,
        xf: &Xf,
        s: &Sty,
    ) {
        if h <= 0.0 {
            return;
        }
        let (col, row) = (((attach - 1).rem_euclid(3)) as u8, ((attach - 1) / 3).clamp(0, 2));
        let lay = cadtext::layout(
            &cadtext::parse_mtext(value),
            &Params {
                h,
                wf: 1.0,
                width,
                spacing: if spacing > 0.0 { spacing } else { 1.0 },
                col,
            },
        );
        let dy = match row {
            0 => 0.0,
            1 => lay.height / 2.0,
            _ => lay.height,
        };
        self.place(
            &lay,
            xf.pt(at),
            rot + xf.rot(),
            xf.scale(),
            (false, false),
            0.0,
            [0.0, dy],
            s,
        );
    }

    fn mtext(&mut self, m: &acadrust::entities::MText, xf: &Xf, s: &Sty) {
        let rot = match m.dwg_x_direction {
            Some(d) if d.x != 0.0 || d.y != 0.0 => d.y.atan2(d.x),
            _ => m.rotation,
        };
        self.mtext_block(
            &m.value,
            xy(&m.insertion_point),
            m.height,
            rot,
            m.rectangle_width,
            m.line_spacing_factor,
            m.attachment_point as i32,
            xf,
            s,
        );
    }

    fn draw(&mut self, e: &EntityType, xf: &Xf, s: &Sty, depth: usize) {
        let env = self.env;
        match e {
            EntityType::Point(p) => {
                let q = xy(&p.location);
                let r = 1.0 * env.k / env.unit;
                self.polyline(&[[q[0] - r, q[1]], [q[0] + r, q[1]]], false, xf, &plain(s));
                self.polyline(&[[q[0], q[1] - r], [q[0], q[1] + r]], false, xf, &plain(s));
            }
            EntityType::Ray(r) => {
                let (b, d) = (xy(&r.base_point), xy(&r.direction));
                let l = 50.0 / env.unit / d[0].hypot(d[1]).max(1e-12);
                self.polyline(&[b, [b[0] + d[0] * l, b[1] + d[1] * l]], false, xf, s);
            }
            EntityType::XLine(r) => {
                let (b, d) = (xy(&r.base_point), xy(&r.direction));
                let l = 50.0 / env.unit / d[0].hypot(d[1]).max(1e-12);
                self.polyline(
                    &[[b[0] - d[0] * l, b[1] - d[1] * l], [b[0] + d[0] * l, b[1] + d[1] * l]],
                    false,
                    xf,
                    s,
                );
            }
            EntityType::Solid(_) => {
                for p in flatten(e) {
                    self.fill(vec![p.pts], xf, s);
                }
            }
            EntityType::Text(t) => {
                let (ha, va) = text_align(t.horizontal_alignment, t.vertical_alignment);
                self.text_entity(
                    &t.value,
                    xy(&t.insertion_point),
                    t.alignment_point.as_ref().map(xy),
                    t.height,
                    t.rotation,
                    t.width_factor,
                    t.oblique_angle,
                    t.generation_flags,
                    ha,
                    va,
                    xf,
                    s,
                );
            }
            EntityType::MText(m) => self.mtext(m, xf, s),
            EntityType::Hatch(h) => self.hatch(h, xf, s),
            EntityType::Insert(i) => self.insert(i, xf, s, depth),
            EntityType::Dimension(d) => self.dimension(d, xf, s, depth),
            EntityType::Leader(l) => {
                for p in flatten(e) {
                    self.polyline(&p.pts, false, xf, s);
                }
                if l.arrow_enabled && l.vertices.len() >= 2 {
                    let (a, b) = (xy(&l.vertices[0]), xy(&l.vertices[1]));
                    self.arrow(a, b, xf, s);
                }
            }
            EntityType::MultiLeader(m) => {
                for p in flatten(e) {
                    self.polyline(&p.pts, false, xf, s);
                }
                let c = &m.context;
                if !c.text_string.is_empty() {
                    let h = if c.text_height > 0.0 {
                        c.text_height
                    } else {
                        m.text_height
                    };
                    self.mtext_block(
                        &c.text_string,
                        xy(&c.text_location),
                        h,
                        c.text_rotation,
                        c.text_width,
                        c.line_spacing_factor,
                        1,
                        xf,
                        s,
                    );
                }
            }
            _ => {
                for p in flatten(e) {
                    self.polyline(&p.pts, p.closed, xf, s);
                }
            }
        }
    }

    /// `a` の先端を `b` の向きに向けた矢じり(塗り)
    fn arrow(&mut self, a: P, b: P, xf: &Xf, s: &Sty) {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let d = dx.hypot(dy);
        if d < 1e-12 {
            return;
        }
        let sz = 2.5 * self.env.k / self.env.unit;
        let (ux, uy) = (dx / d, dy / d);
        let tip = a;
        let base = [a[0] + ux * sz, a[1] + uy * sz];
        let w = sz / 6.0;
        self.fill(
            vec![vec![
                tip,
                [base[0] - uy * w, base[1] + ux * w],
                [base[0] + uy * w, base[1] - ux * w],
            ]],
            xf,
            s,
        );
    }

    fn block_entities(&mut self, name: &str, xf: &Xf, s: &Sty, depth: usize) {
        let Some(base) = self.env.base else { return };
        if depth >= DEPTH {
            return;
        }
        let Some(br) = base.block_records.get(name) else { return };
        for h in &br.entity_handles {
            let Some(e) = base.get_entity(*h) else { continue };
            if let Some(es) = self.resolve_common(e.common(), s) {
                self.draw(e, xf, &es, depth + 1);
            }
        }
    }

    fn insert(&mut self, i: &acadrust::entities::Insert, xf: &Xf, s: &Sty, depth: usize) {
        let Some(base) = self.env.base else { return };
        let bp = base
            .block_records
            .get(&i.block_name)
            .and_then(|b| base.get_entity(b.block_entity_handle))
            .and_then(|e| match e {
                EntityType::Block(b) => Some(xy(&b.base_point)),
                _ => None,
            })
            .unwrap_or([0.0, 0.0]);
        let (cols, rows) = (i.column_count.max(1) as usize, i.row_count.max(1) as usize);
        let (sn, cs) = i.rotation.sin_cos();
        for r in 0..rows.min(200) {
            for c in 0..cols.min(200) {
                let (ox, oy) = (c as f64 * i.column_spacing, r as f64 * i.row_spacing);
                let at = [
                    i.insert_point.x + ox * cs - oy * sn,
                    i.insert_point.y + ox * sn + oy * cs,
                ];
                let m = xf.after(&Xf::insert(at, i.rotation, i.x_scale(), i.y_scale(), bp));
                self.block_entities(&i.block_name, &m, s, depth);
            }
        }
        for a in &i.attributes {
            if a.flags.invisible || a.value.is_empty() {
                continue;
            }
            let Some(es) = self.resolve_common(&a.common, s) else {
                continue;
            };
            if let Some(m) = &a.embedded_mtext {
                self.mtext(m, xf, &es);
                continue;
            }
            let (ha, va) = attr_align(a.horizontal_alignment, a.vertical_alignment);
            self.text_entity(
                &a.value,
                xy(&a.insertion_point),
                Some(xy(&a.alignment_point)),
                a.height,
                a.rotation,
                a.width_factor,
                a.oblique_angle,
                a.text_generation_flags,
                ha,
                va,
                xf,
                &es,
            );
        }
    }

    fn dimension(&mut self, d: &Dimension, xf: &Xf, s: &Sty, depth: usize) {
        let b = d.base();
        if !b.block_name.is_empty()
            && self
                .env
                .base
                .is_some_and(|c| c.block_records.get(&b.block_name).is_some())
        {
            self.block_entities(&b.block_name.clone(), xf, s, depth);
            return;
        }
        let env = self.env;
        let style = env.base.and_then(|c| c.dim_styles.get(&b.style_name));
        let sc = style.map_or(1.0, |d| if d.dimscale > 0.0 { d.dimscale } else { 1.0 });
        let th = style.map_or(0.0, |d| d.dimtxt * sc);
        let th = if th > 0.0 { th } else { 2.5 * env.k / env.unit };
        let measure = |v: f64| {
            let t = format!("{v:.4}");
            t.trim_end_matches('0').trim_end_matches('.').to_string()
        };
        let label = |m: f64, prefix: &str| {
            let t = b
                .user_text
                .clone()
                .filter(|t| !t.is_empty())
                .unwrap_or_else(|| b.text.clone());
            if t.is_empty() {
                format!("{prefix}{}", measure(m))
            } else {
                t.replace("<>", &format!("{prefix}{}", measure(m)))
            }
        };
        let tm = xy(&b.text_middle_point);
        match d {
            Dimension::Linear(_) | Dimension::Aligned(_) => {
                let (p1, p2, dp, ang) = match d {
                    Dimension::Linear(l) => (
                        xy(&l.first_point),
                        xy(&l.second_point),
                        xy(&l.definition_point),
                        Some(l.rotation),
                    ),
                    Dimension::Aligned(l) => (xy(&l.first_point), xy(&l.second_point), xy(&l.definition_point), None),
                    _ => unreachable!("上で絞った"),
                };
                let u = match ang {
                    Some(a) => [a.cos(), a.sin()],
                    None => {
                        let (dx, dy) = (p2[0] - p1[0], p2[1] - p1[1]);
                        let l = dx.hypot(dy).max(1e-12);
                        [dx / l, dy / l]
                    }
                };
                let n = [-u[1], u[0]];
                let off = |p: P| (dp[0] - p[0]) * n[0] + (dp[1] - p[1]) * n[1];
                let a = [p1[0] + n[0] * off(p1), p1[1] + n[1] * off(p1)];
                let c = [p2[0] + n[0] * off(p2), p2[1] + n[1] * off(p2)];
                let ext = 1.25 * env.k / env.unit;
                for (p, q) in [(p1, a), (p2, c)] {
                    let l = (q[0] - p[0]).hypot(q[1] - p[1]).max(1e-12);
                    let e = [q[0] + (q[0] - p[0]) / l * ext, q[1] + (q[1] - p[1]) / l * ext];
                    self.polyline(&[p, e], false, xf, s);
                }
                self.polyline(&[a, c], false, xf, s);
                self.arrow(a, c, xf, s);
                self.arrow(c, a, xf, s);
                let m = (c[0] - a[0]) * u[0] + (c[1] - a[1]) * u[1];
                let at = if tm == [0.0, 0.0] {
                    [
                        (a[0] + c[0]) / 2.0 + n[0] * th * 0.8,
                        (a[1] + c[1]) / 2.0 + n[1] * th * 0.8,
                    ]
                } else {
                    tm
                };
                let mut rot = u[1].atan2(u[0]);
                if rot.abs() > std::f64::consts::FRAC_PI_2 + 1e-9 {
                    rot -= std::f64::consts::PI.copysign(rot);
                }
                let m = if b.actual_measurement > 0.0 {
                    b.actual_measurement
                } else {
                    m.abs()
                };
                self.text(xf.pt(at), th * xf.scale(), rot + xf.rot(), &label(m, ""), 1, 2, s);
            }
            _ => {
                let dp = xy(&b.definition_point);
                if tm != [0.0, 0.0] && tm != dp {
                    self.polyline(&[dp, tm], false, xf, s);
                }
                let prefix = match d {
                    Dimension::Radius(_) => "R",
                    Dimension::Diameter(_) => "φ",
                    _ => "",
                };
                let at = if tm == [0.0, 0.0] { dp } else { tm };
                self.text(
                    xf.pt(at),
                    th * xf.scale(),
                    b.text_rotation + xf.rot(),
                    &label(b.actual_measurement, prefix),
                    1,
                    2,
                    s,
                );
            }
        }
    }

    fn hatch(&mut self, h: &acadrust::entities::Hatch, xf: &Xf, s: &Sty) {
        let mut rings: Vec<Vec<P>> = Vec::new();
        for path in &h.paths {
            let mut ring: Vec<P> = Vec::new();
            for edge in &path.edges {
                match edge {
                    BoundaryEdge::Polyline(p) => {
                        let vs: Vec<(P, f64)> = p.vertices.iter().map(|v| ([v.x, v.y], v.z)).collect();
                        ring.extend(bulge_poly(&vs, p.is_closed).pts);
                    }
                    BoundaryEdge::Line(l) => {
                        ring.push(xy2(&l.start));
                        ring.push(xy2(&l.end));
                    }
                    BoundaryEdge::CircularArc(a) => {
                        let (a0, a1) = (a.start_angle, a.end_angle);
                        let mut v = if a.counter_clockwise {
                            arc_pts(xy2(&a.center), a.radius, a0, a1)
                        } else {
                            let mut v = arc_pts(xy2(&a.center), a.radius, a1, a0);
                            v.reverse();
                            v
                        };
                        ring.append(&mut v);
                    }
                    BoundaryEdge::EllipticArc(a) => {
                        let (t0, t1) = if a.counter_clockwise {
                            (a.start_angle, a.end_angle)
                        } else {
                            (a.end_angle, a.start_angle)
                        };
                        let mut v =
                            ellipse_pts(xy2(&a.center), xy2(&a.major_axis_endpoint), a.minor_axis_ratio, t0, t1);
                        if !a.counter_clockwise {
                            v.reverse();
                        }
                        ring.append(&mut v);
                    }
                    BoundaryEdge::Spline(sp) => {
                        let src: Vec<P> = if sp.fit_points.len() >= 2 {
                            sp.fit_points.iter().map(xy2).collect()
                        } else {
                            sp.control_points.iter().map(xy).collect()
                        };
                        ring.extend(src);
                    }
                }
            }
            ring.dedup();
            if ring.len() >= 3 {
                rings.push(ring);
            }
        }
        if rings.is_empty() {
            return;
        }
        let solid = h.is_solid || h.pattern.name.eq_ignore_ascii_case("SOLID");
        if solid {
            self.fill(rings, xf, s);
        } else if h.pattern.lines.is_empty() {
            for r in &rings {
                self.polyline(r, true, xf, s);
            }
        } else {
            self.hatch_lines(&h.pattern, &rings, xf, s);
        }
    }

    /// ハッチの線。線族ごとに、境界(偶奇規則)の内側にある区間を線種の破線で切って描く
    fn hatch_lines(&mut self, pat: &acadrust::entities::HatchPattern, rings: &[Vec<P>], xf: &Xf, s: &Sty) {
        let rings: Vec<Vec<P>> = rings.iter().map(|r| r.iter().map(|p| xf.pt(*p)).collect()).collect();
        let sc = xf.scale();
        let thin = Sty {
            lw: 9.0,
            pat: vec![],
            ..s.clone()
        };
        let mut budget = 20_000usize;
        for pl in &pat.lines {
            let ang = pl.angle + xf.rot();
            let (d, n) = ([ang.cos(), ang.sin()], [-ang.sin(), ang.cos()]);
            let base = xf.pt(xy2(&pl.base_point));
            let off = xf.lin(xy2(&pl.offset));
            let step_n = off[0] * n[0] + off[1] * n[1];
            if step_n.abs() < 1e-12 {
                continue;
            }
            let dots = |p: P| p[0] * n[0] + p[1] * n[1];
            let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
            for p in rings.iter().flatten() {
                lo = lo.min(dots(*p));
                hi = hi.max(dots(*p));
            }
            let b0 = dots(base);
            let (k0, k1) = {
                let (a, b) = ((lo - b0) / step_n, (hi - b0) / step_n);
                (a.min(b).ceil() as i64, a.max(b).floor() as i64)
            };
            if k1 - k0 > 3000 {
                for r in &rings {
                    self.polyline(r, true, &Xf::ID, s);
                }
                return;
            }
            let dashes: Vec<f64> = pl.dash_lengths.iter().map(|v| v * sc).collect();
            for k in k0..=k1 {
                let kk = k as f64;
                let o = [base[0] + off[0] * kk, base[1] + off[1] * kk];
                let to = o[0] * d[0] + o[1] * d[1];
                let mut ts: Vec<f64> = Vec::new();
                for r in &rings {
                    for i in 0..r.len() {
                        let (p, q) = (r[i], r[(i + 1) % r.len()]);
                        let (sp, sq) = (dots(p) - dots(o), dots(q) - dots(o));
                        if (sp < 0.0) != (sq < 0.0) {
                            let f = sp / (sp - sq);
                            let x = [p[0] + (q[0] - p[0]) * f, p[1] + (q[1] - p[1]) * f];
                            ts.push(x[0] * d[0] + x[1] * d[1]);
                        }
                    }
                }
                ts.sort_by(f64::total_cmp);
                for w in ts.as_chunks::<2>().0.iter().map(|c| &c[..]) {
                    let (t0, t1) = (w[0], w[1]);
                    let mut spans = vec![(t0, t1)];
                    let plen: f64 = dashes.iter().map(|x| x.abs()).sum();
                    if dashes.len() >= 2 && plen > 1e-12 && (t1 - t0) / plen < 2000.0 {
                        spans.clear();
                        let mut t = to + ((t0 - to) / plen).floor() * plen;
                        'outer: loop {
                            for e in &dashes {
                                let (a, b) = (t, t + e.abs());
                                if *e >= 0.0 {
                                    let (a, b) =
                                        (a.max(t0), b.min(t1).max(a.max(t0) + if *e == 0.0 { 1e-9 } else { 0.0 }));
                                    if b >= a && b > t0 && a < t1 {
                                        spans.push((a, b));
                                    }
                                }
                                t = b;
                                if t >= t1 {
                                    break 'outer;
                                }
                            }
                        }
                    }
                    for (a, b) in spans {
                        if budget == 0 {
                            return;
                        }
                        budget -= 1;
                        let pt = |t: f64| {
                            let along = t - dots_d(o, d);
                            [o[0] + d[0] * along, o[1] + d[1] * along]
                        };
                        self.seg(pt(a), pt(b), &thin);
                    }
                }
            }
        }
    }
}

fn dots_d(o: P, d: P) -> f64 {
    o[0] * d[0] + o[1] * d[1]
}

fn plain(s: &Sty) -> Sty {
    Sty {
        pat: vec![],
        ..s.clone()
    }
}

// ---- 全体 ----

/// `want` が真の CAD 文書の図形を、文書の要素番号つきで項目にする
fn build_all(doc: &Document, scale: f64, want: &dyn Fn(u64, &CadDoc) -> bool) -> Vec<(u64, Item)> {
    let mut out = Vec::new();
    for (did, d) in cadent::docs(doc) {
        if !want(did.0, &d) {
            continue;
        }
        let ents = cadent::entities(doc, did.0);
        let ls = cadent::layers(doc, did.0);
        let lts = cadent::linetypes(doc, did.0);
        let needs_base = ents
            .iter()
            .any(|(_, e)| matches!(e.kind.as_str(), "Insert" | "Dimension" | "Hatch" | "Text" | "MText"));
        let base: Option<CadDocument> = needs_base.then(|| serde_json::from_str(&d.base).ok()).flatten();
        let env = Env {
            unit: d.unit_m,
            k: scale / 1000.0,
            ltg: d.ltscale,
            layers: ls.iter().map(|(_, l)| (l.name.to_lowercase(), l)).collect(),
            lts: lts
                .iter()
                .filter(|(_, t)| t.pattern.iter().any(|v| *v != 0.0) || t.pattern.len() == 1)
                .map(|(_, t)| (t.name.to_lowercase(), t.pattern.clone()))
                .collect(),
            base: base.as_ref(),
        };
        let ms = base
            .as_ref()
            .map_or(acadrust::Handle::NULL, |b| b.header.model_space_block_handle);
        let mut cx = Cx {
            env: &env,
            out: Vec::new(),
        };
        for (id, ce) in &ents {
            if !ce.visible || !drawn(&ce.kind) {
                continue;
            }
            let Ok(e) = cadent::build(ce, ms) else { continue };
            let raw = Raw {
                layer: &ce.layer,
                color: cadent::parse_color(&ce.color).unwrap_or_default(),
                lw: ce.lineweight,
                lt: &ce.linetype,
                ltscale: ce.ltscale,
            };
            if let Some(s) = cx.resolve(&raw, None, Some(*id)) {
                cx.draw(&e, &Xf::ID, &s, 0);
            }
        }
        out.extend(cx.out.into_iter().map(|i| (did.0, i)));
    }
    out
}

type Key = (u64, usize, usize, usize, usize, usize, usize, u64, u64);
type Slot = Mutex<Option<(Key, Arc<Vec<(u64, Item)>>)>>;

static PLAN: Slot = Mutex::new(None);
static PLANE: Slot = Mutex::new(None);

/// 文書が変わらない間は前の結果を使い回す
fn cached(
    slot: &Slot,
    doc: &Document,
    scale: f64,
    extra: usize,
    want: &dyn Fn(u64, &CadDoc) -> bool,
) -> Arc<Vec<(u64, Item)>> {
    let (mut n, mut sum) = (0usize, 0u64);
    for (_, e) in doc.query::<(&ElementId, &CadEntity)>().iter() {
        n += 1;
        sum = sum.wrapping_add(e.handle);
    }
    if n == 0 {
        return Arc::default();
    }
    let key: Key = (
        doc.world().read_change_tick().get() as u64,
        doc.len(),
        doc.oplog().len(),
        doc.undo_len(),
        doc.redo_len(),
        n,
        extra,
        sum,
        scale.to_bits(),
    );
    let mut g = slot.lock().expect("lock");
    if let Some((k, v)) = g.as_ref()
        && *k == key
    {
        return v.clone();
    }
    let v = Arc::new(build_all(doc, scale, want));
    *g = Some((key, v.clone()));
    v
}

/// 平面図に出す CAD 図形の項目(`scale` は縮尺の分母)
pub fn plan_items(doc: &Document, scale: f64) -> Vec<Item> {
    cached(&PLAN, doc, scale, 0, &|_, d| d.plan)
        .iter()
        .map(|(_, i)| i.clone())
        .collect()
}

/// 3D の平面に置く CAD 図形(文書の要素番号つき。座標は m・図面の原点基準)
pub fn plane_items(doc: &Document, scale: f64, docs: &[u64]) -> Vec<(u64, Item)> {
    let extra = docs
        .iter()
        .fold(docs.len(), |a, d| a.wrapping_mul(31).wrapping_add(*d as usize));
    (*cached(&PLANE, doc, scale, extra, &|id, _| docs.contains(&id))).clone()
}
