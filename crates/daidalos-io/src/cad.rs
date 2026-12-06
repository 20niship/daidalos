//! DXF・DWG(acadrust、MPL-2.0)と daidalos の 2D 図面 `Drawing` の相互変換。

use std::collections::BTreeMap;

use acadrust::entities::{BoundaryEdge, EntityType};
use acadrust::types::{Color, Vector2, Vector3};
use acadrust::{CadDocument, DwgReader, DwgWriter, DxfReader};
use daidalos_core::Document;
use daidalos_view::drawing::{Anchor, Drawing, P2, Shape};

/// 読み込みの集計。読めなかった図形は種類ごとの個数で報告する
#[derive(Debug, Default)]
pub struct CadReport {
    pub version: String,
    /// 読み込んだ図形(Line・Circle など)の個数
    pub read: BTreeMap<String, usize>,
    /// 図面に変換しなかった図形の個数
    pub skipped: BTreeMap<String, usize>,
    pub layers: usize,
}

fn name_of(e: &EntityType) -> String {
    format!("{e:?}").split(['(', ' ', '{']).next().unwrap_or("").to_string()
}

fn arc_points(c: P2, r: f64, a0: f64, a1: f64) -> Vec<P2> {
    let mut a1 = a1;
    while a1 <= a0 {
        a1 += std::f64::consts::TAU;
    }
    let n = (((a1 - a0) / std::f64::consts::TAU * 48.0).ceil() as usize).max(2);
    (0..=n)
        .map(|i| {
            let a = a0 + (a1 - a0) * i as f64 / n as f64;
            [c[0] + r * a.cos(), c[1] + r * a.sin()]
        })
        .collect()
}

pub fn drawing_from_cad(cad: &CadDocument) -> (Drawing, CadReport) {
    let mut d = Drawing::default();
    let mut rep = CadReport {
        version: format!("{:?}", cad.version),
        layers: cad.layers.iter().count(),
        ..Default::default()
    };
    let ink = daidalos_view::rgb(daidalos_view::plan::INK);
    let color = |common: &acadrust::entities::EntityCommon| -> [f32; 4] {
        let c = match common.color {
            Color::ByLayer | Color::ByBlock | Color::None => cad.layers.get(&common.layer).map(|l| l.color),
            c => Some(c),
        };
        match c.and_then(|c| c.rgb()) {
            // 白(背景色)は黒として扱う。AutoCAD の ACI 7 と同じ
            Some((255, 255, 255)) | None => ink,
            Some((r, g, b)) => [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, 1.0],
        }
    };
    let p2 = |v: &Vector3| [v.x, v.y];
    let q2 = |v: &Vector2| [v.x, v.y];
    for e in cad.entities() {
        let kind = name_of(e);
        let mut ok = true;
        match e {
            EntityType::Line(l) => d.line(None, color(&l.common), p2(&l.start), p2(&l.end), 0.0),
            EntityType::Circle(c) => d.circle(None, color(&c.common), p2(&c.center), c.radius, 0.0),
            EntityType::Arc(a) => {
                let pts = arc_points(
                    p2(&a.center),
                    a.radius,
                    a.start_angle.to_radians(),
                    a.end_angle.to_radians(),
                );
                for w in pts.windows(2) {
                    d.line(None, color(&a.common), w[0], w[1], 0.0);
                }
            }
            EntityType::LwPolyline(p) => {
                let pts: Vec<P2> = p.vertices.iter().map(|v| q2(&v.location)).collect();
                for i in 0..pts.len().saturating_sub(1) + usize::from(p.is_closed && pts.len() > 2) {
                    d.line(None, color(&p.common), pts[i], pts[(i + 1) % pts.len()], 0.0);
                }
            }
            EntityType::Polyline2D(p) => {
                let pts: Vec<P2> = p.vertices.iter().map(|v| p2(&v.location)).collect();
                let closed = p.flags.is_closed();
                for i in 0..pts.len().saturating_sub(1) + usize::from(closed && pts.len() > 2) {
                    d.line(None, color(&p.common), pts[i], pts[(i + 1) % pts.len()], 0.0);
                }
            }
            EntityType::Text(t) => d.text(
                color(&t.common),
                p2(&t.insertion_point),
                t.height,
                &t.value,
                Anchor::Left,
            ),
            EntityType::MText(t) => d.text(
                color(&t.common),
                p2(&t.insertion_point),
                t.height,
                &t.value,
                Anchor::Left,
            ),
            EntityType::Hatch(h) => {
                let mut rings: Vec<Vec<P2>> = Vec::new();
                for path in &h.paths {
                    let mut ring: Vec<P2> = Vec::new();
                    for edge in &path.edges {
                        match edge {
                            BoundaryEdge::Polyline(p) => ring.extend(p.vertices.iter().map(p2)),
                            BoundaryEdge::Line(l) => {
                                ring.push(q2(&l.start));
                                ring.push(q2(&l.end));
                            }
                            BoundaryEdge::CircularArc(a) => {
                                let (s, e) = (a.start_angle.to_radians(), a.end_angle.to_radians());
                                let mut pts = arc_points(q2(&a.center), a.radius, s, e);
                                if !a.counter_clockwise {
                                    pts.reverse();
                                }
                                ring.extend(pts);
                            }
                            _ => ok = false,
                        }
                    }
                    if ring.len() >= 3 {
                        ring.dedup();
                        rings.push(ring);
                    }
                }
                if rings.is_empty() {
                    ok = false;
                } else {
                    d.fill(None, color(&h.common), rings);
                }
            }
            _ => ok = false,
        }
        *(if ok { &mut rep.read } else { &mut rep.skipped })
            .entry(kind)
            .or_default() += 1;
    }
    (d, rep)
}

pub fn read_dxf(bytes: Vec<u8>) -> Result<CadDocument, String> {
    DxfReader::from_reader(std::io::Cursor::new(bytes))
        .and_then(|r| r.read())
        .map_err(|e| e.to_string())
}

pub fn read_dwg(bytes: Vec<u8>) -> Result<CadDocument, String> {
    DwgReader::from_stream(std::io::Cursor::new(bytes))
        .read()
        .map_err(|e| e.to_string())
}

/// `Drawing` から CAD 文書を作る。塗りは閉じた LwPolyline(輪郭)になる
pub fn cad_from_drawing(d: &Drawing, doc: &Document) -> Result<CadDocument, String> {
    use acadrust::entities::{Circle, Line, LwPolyline, LwVertex, Text};
    use acadrust::tables::Layer;
    let mut cad = CadDocument::new();
    let mut seen = std::collections::BTreeSet::new();
    for it in &d.items {
        let layer = crate::dxf::layer_of(doc, it.id);
        if seen.insert(layer.clone()) {
            let mut l = Layer::new(&layer);
            l.color = Color::Index(crate::dxf::aci(it.color));
            let _ = cad.layers.add(l);
        }
        let common_color = Color::ByLayer;
        let v3 = |p: P2| Vector3::new(p[0], p[1], 0.0);
        let e = match &it.shape {
            Shape::Line { a, b, .. } => {
                let mut l = Line::from_coords(a[0], a[1], 0.0, b[0], b[1], 0.0);
                l.common.layer = layer;
                l.common.color = common_color;
                EntityType::Line(l)
            }
            Shape::Circle { c, r, .. } => {
                let mut x = Circle::new();
                x.center = v3(*c);
                x.radius = *r;
                x.common.layer = layer;
                EntityType::Circle(x)
            }
            Shape::Text { at, size, text, .. } => {
                let mut t = Text::new();
                t.value = text.clone();
                t.insertion_point = v3(*at);
                t.height = *size;
                t.common.layer = layer;
                EntityType::Text(t)
            }
            Shape::Fill { rings, .. } => {
                for r in rings {
                    let mut p = LwPolyline::new();
                    p.vertices = r.iter().map(|q| LwVertex::new(Vector2::new(q[0], q[1]))).collect();
                    p.is_closed = true;
                    p.common.layer = layer.clone();
                    cad.add_entity(EntityType::LwPolyline(p)).map_err(|e| e.to_string())?;
                }
                continue;
            }
        };
        cad.add_entity(e).map_err(|e| e.to_string())?;
    }
    Ok(cad)
}

pub fn write_dwg(cad: &CadDocument) -> Result<Vec<u8>, String> {
    DwgWriter::write_to_vec(cad).map_err(|e| e.to_string())
}
