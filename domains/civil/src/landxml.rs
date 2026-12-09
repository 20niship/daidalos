//! LandXML 1.2 の書き出し(地形 TIN・平面線形・縦断)。座標は「北 東 標高」の順。読み込みは `daidalos_io::landxml`。

use std::fmt::Write;

use daidalos_core::components::Name;
use daidalos_core::{Document, ElementId};

use crate::align::{self, ElemKind};
use crate::{Alignment, Profile, Tin};

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('"', "&quot;")
}

/// 2 本の接線(点と向き)の交点
pub(crate) fn cross(p: [f64; 2], a: f64, q: [f64; 2], b: f64) -> [f64; 2] {
    let (d1, d2) = ([a.cos(), a.sin()], [b.cos(), b.sin()]);
    let det = d1[0] * -d2[1] + d1[1] * d2[0];
    if det.abs() < 1e-9 {
        return [(p[0] + q[0]) / 2.0, (p[1] + q[1]) / 2.0];
    }
    let (rx, ry) = (q[0] - p[0], q[1] - p[1]);
    let t = (rx * -d2[1] + ry * d2[0]) / det;
    [p[0] + d1[0] * t, p[1] + d1[1] * t]
}

pub fn write(doc: &Document) -> String {
    write_with(doc, true, true, true)
}

/// 書き出す要素を選ぶ(地形・線形・縦断)。縦断は線形の中に入るので、線形を外すと縦断も出ない
pub fn write_with(doc: &Document, surfaces: bool, alignments: bool, profiles: bool) -> String {
    let mut o = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<LandXML xmlns=\"http://www.landxml.org/schema/LandXML-1.2\" version=\"1.2\">\n  <Units><Metric linearUnit=\"meter\" areaUnit=\"squareMeter\" volumeUnit=\"cubicMeter\"/></Units>\n",
    );
    let name = |i: ElementId| doc.get::<Name>(i).map_or(i.to_string(), |n| n.0.clone());
    let mut tins: Vec<(ElementId, &Tin)> = doc.query::<(&ElementId, &Tin)>().iter().map(|(i, t)| (*i, t)).collect();
    tins.sort_by_key(|t| t.0);
    if surfaces && !tins.is_empty() {
        o += "  <Surfaces>\n";
        for (i, t) in tins {
            let _ = write!(
                o,
                "    <Surface name=\"{}\"><Definition surfType=\"TIN\"><Pnts>",
                esc(&name(i))
            );
            for (k, p) in t.points.iter().enumerate() {
                let _ = write!(o, "<P id=\"{}\">{} {} {}</P>", k + 1, p[1], p[0], p[2]);
            }
            o += "</Pnts><Faces>";
            for f in &t.triangles {
                let _ = write!(o, "<F>{} {} {}</F>", f[0] + 1, f[1] + 1, f[2] + 1);
            }
            o += "</Faces></Definition></Surface>\n";
        }
        o += "  </Surfaces>\n";
    }
    if let Some((id, a)) = crate::alignment(doc).filter(|_| alignments)
        && let Ok(b) = align::build(&a)
    {
        o += "  <Alignments>\n";
        write_alignment(
            &mut o,
            &name(id),
            &a,
            &b,
            crate::profile(doc).filter(|_| profiles).as_ref(),
        );
        o += "  </Alignments>\n";
    }
    o += "</LandXML>\n";
    o
}

fn write_alignment(o: &mut String, name: &str, a: &Alignment, b: &align::Built, pr: Option<&Profile>) {
    let _ = writeln!(
        o,
        "    <Alignment name=\"{}\" length=\"{:.4}\" staStart=\"{}\">\n      <CoordGeom>",
        esc(name),
        b.length,
        a.sta0
    );
    let en = |p: [f64; 2]| format!("{:.4} {:.4}", p[1], p[0]);
    for e in b.elems.iter().filter(|e| e.len > 1e-9) {
        let ((p0, th0), (p1, th1)) = (e.at(0.0), e.at(e.len));
        let rot = if e.k0 + e.k1 > 0.0 { "ccw" } else { "cw" };
        match e.kind {
            ElemKind::Line => {
                let _ = writeln!(
                    o,
                    "        <Line length=\"{:.4}\"><Start>{}</Start><End>{}</End></Line>",
                    e.len,
                    en(p0),
                    en(p1)
                );
            }
            ElemKind::Arc => {
                let r = 1.0 / e.k0;
                let c = [p0[0] - r * th0.sin(), p0[1] + r * th0.cos()];
                let _ = writeln!(
                    o,
                    "        <Curve rot=\"{rot}\" radius=\"{:.4}\" length=\"{:.4}\" crvType=\"arc\"><Start>{}</Start><Center>{}</Center><End>{}</End></Curve>",
                    r.abs(),
                    e.len,
                    en(p0),
                    en(c),
                    en(p1)
                );
            }
            ElemKind::Spiral => {
                let rs = if e.k0 == 0.0 {
                    "INF".to_string()
                } else {
                    format!("{:.4}", 1.0 / e.k0.abs())
                };
                let re = if e.k1 == 0.0 {
                    "INF".to_string()
                } else {
                    format!("{:.4}", 1.0 / e.k1.abs())
                };
                let pi = cross(p0, th0, p1, th1);
                let _ = writeln!(
                    o,
                    "        <Spiral length=\"{:.4}\" radiusStart=\"{rs}\" radiusEnd=\"{re}\" rot=\"{rot}\" spiType=\"clothoid\"><Start>{}</Start><PI>{}</PI><End>{}</End></Spiral>",
                    e.len,
                    en(p0),
                    en(pi),
                    en(p1)
                );
            }
        }
    }
    o.push_str("      </CoordGeom>\n");
    if let Some(p) = pr {
        let _ = writeln!(o, "      <Profile name=\"{} 縦断\"><ProfAlign name=\"FG\">", esc(name));
        for (i, v) in p.pvis.iter().enumerate() {
            if v.curve > 0.0 && i > 0 && i + 1 < p.pvis.len() {
                let _ = writeln!(
                    o,
                    "        <ParaCurve length=\"{}\">{} {}</ParaCurve>",
                    v.curve, v.sta, v.z
                );
            } else {
                let _ = writeln!(o, "        <PVI>{} {}</PVI>", v.sta, v.z);
            }
        }
        o.push_str("      </ProfAlign></Profile>\n");
    }
    o.push_str("    </Alignment>\n");
}
