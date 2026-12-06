//! LandXML の読み込み(TIN・線形・縦断)。座標は「北 東 標高」の順なので x = 東、y = 北 に直す。

use roxmltree::{Document, Node};

#[derive(Debug, thiserror::Error)]
pub enum LandXmlError {
    #[error("XML を解析できません: {0}")]
    Xml(#[from] roxmltree::Error),
    #[error("LandXML ではありません(ルート要素が {0:?})")]
    NotLandXml(String),
}

/// 三角網の地形
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tin {
    pub name: String,
    /// x = 東、y = 北、z = 標高(m)
    pub points: Vec<[f64; 3]>,
    pub triangles: Vec<[u32; 3]>,
}

/// 平面線形の要素
#[derive(Clone, Debug, PartialEq)]
pub enum Seg {
    Line {
        start: [f64; 2],
        end: [f64; 2],
    },
    Arc {
        start: [f64; 2],
        end: [f64; 2],
        center: [f64; 2],
        radius: f64,
        ccw: bool,
        length: f64,
    },
    /// クロソイド。半径 0 は直線側(無限大の半径)の端
    Spiral {
        start: [f64; 2],
        end: [f64; 2],
        pi: [f64; 2],
        radius_start: f64,
        radius_end: f64,
        ccw: bool,
        length: f64,
    },
}

impl Seg {
    pub fn length(&self) -> f64 {
        match self {
            Seg::Line { start, end } => (end[0] - start[0]).hypot(end[1] - start[1]),
            Seg::Arc { length, .. } | Seg::Spiral { length, .. } => *length,
        }
    }

    pub fn start(&self) -> [f64; 2] {
        match self {
            Seg::Line { start, .. } | Seg::Arc { start, .. } | Seg::Spiral { start, .. } => *start,
        }
    }

    pub fn end(&self) -> [f64; 2] {
        match self {
            Seg::Line { end, .. } | Seg::Arc { end, .. } | Seg::Spiral { end, .. } => *end,
        }
    }

    /// 始点での接線の向き(rad、x 軸から反時計回り)
    pub fn start_direction(&self) -> f64 {
        match self {
            Seg::Line { start, end } => (end[1] - start[1]).atan2(end[0] - start[0]),
            Seg::Arc { start, center, ccw, .. } => {
                let a = (start[1] - center[1]).atan2(start[0] - center[0]);
                a + if *ccw { 1.0 } else { -1.0 } * std::f64::consts::FRAC_PI_2
            }
            Seg::Spiral { start, pi, .. } => (pi[1] - start[1]).atan2(pi[0] - start[0]),
        }
    }
}

/// 縦断の変曲点(PVI)。`curve` は縦曲線の長さ(なければ 0)
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pvi {
    pub station: f64,
    pub elevation: f64,
    pub curve: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProfileLine {
    pub name: String,
    pub pvis: Vec<Pvi>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Alignment {
    pub name: String,
    pub sta_start: f64,
    pub length: f64,
    pub segments: Vec<Seg>,
    pub profiles: Vec<ProfileLine>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LandXml {
    pub surfaces: Vec<Tin>,
    pub alignments: Vec<Alignment>,
    /// 読めなかった・無視した部分(黙って捨てずに報告する)
    pub warnings: Vec<String>,
}

fn nums(n: Node) -> Vec<f64> {
    n.text()
        .unwrap_or("")
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|s| !s.is_empty())
        .filter_map(|s| s.parse().ok())
        .collect()
}

fn attr(n: Node, k: &str) -> Option<f64> {
    let v = n.attribute(k)?;
    if v.eq_ignore_ascii_case("inf") {
        return Some(f64::INFINITY);
    }
    v.parse().ok()
}

fn child<'a>(n: Node<'a, 'a>, name: &str) -> Option<Node<'a, 'a>> {
    n.children().find(|c| c.is_element() && c.tag_name().name() == name)
}

/// 北東の 2 値を [東, 北] にする
fn en(n: Option<Node>) -> Option<[f64; 2]> {
    let v = nums(n?);
    (v.len() >= 2).then(|| [v[1], v[0]])
}

pub fn parse(text: &str) -> Result<LandXml, LandXmlError> {
    let doc = Document::parse(text)?;
    let root = doc.root_element();
    if root.tag_name().name() != "LandXML" {
        return Err(LandXmlError::NotLandXml(root.tag_name().name().into()));
    }
    let mut out = LandXml::default();
    for s in root
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "Surface")
    {
        surface(s, &mut out);
    }
    for a in root
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "Alignment")
    {
        alignment(a, &mut out);
    }
    Ok(out)
}

fn surface(s: Node, out: &mut LandXml) {
    let name = s.attribute("name").unwrap_or("").to_string();
    let Some(def) = child(s, "Definition") else {
        out.warnings.push(format!("Surface {name:?}: Definition がありません"));
        return;
    };
    let mut tin = Tin {
        name: name.clone(),
        ..Default::default()
    };
    let mut index = std::collections::HashMap::new();
    for p in def
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "P")
    {
        let v = nums(p);
        if v.len() < 3 {
            out.warnings
                .push(format!("Surface {name:?}: 点 {:?} を読めません", p.attribute("id")));
            continue;
        }
        index.insert(p.attribute("id").unwrap_or("").to_string(), tin.points.len() as u32);
        tin.points.push([v[1], v[0], v[2]]);
    }
    for f in def
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "F")
    {
        if f.attribute("i") == Some("1") {
            continue; // 非表示の面
        }
        let ids: Vec<_> = f
            .text()
            .unwrap_or("")
            .split_whitespace()
            .map(|t| index.get(t).copied())
            .collect();
        match ids[..] {
            [Some(a), Some(b), Some(c)] => tin.triangles.push([a, b, c]),
            _ => out
                .warnings
                .push(format!("Surface {name:?}: 面 {:?} を読めません", f.text())),
        }
    }
    out.surfaces.push(tin);
}

fn alignment(a: Node, out: &mut LandXml) {
    let name = a.attribute("name").unwrap_or("").to_string();
    let mut al = Alignment {
        name: name.clone(),
        sta_start: attr(a, "staStart").unwrap_or(0.0),
        ..Default::default()
    };
    if let Some(cg) = child(a, "CoordGeom") {
        for e in cg.children().filter(Node::is_element) {
            let tag = e.tag_name().name();
            let (start, end) = (en(child(e, "Start")), en(child(e, "End")));
            let ccw = e.attribute("rot").is_some_and(|r| r.eq_ignore_ascii_case("ccw"));
            let seg = match (tag, start, end) {
                ("Line", Some(start), Some(end)) => Some(Seg::Line { start, end }),
                ("Curve", Some(start), Some(end)) => en(child(e, "Center")).map(|center| {
                    let radius =
                        attr(e, "radius").unwrap_or_else(|| (start[0] - center[0]).hypot(start[1] - center[1]));
                    let length = attr(e, "length").unwrap_or_else(|| {
                        let a0 = (start[1] - center[1]).atan2(start[0] - center[0]);
                        let a1 = (end[1] - center[1]).atan2(end[0] - center[0]);
                        let mut d = if ccw { a1 - a0 } else { a0 - a1 };
                        while d < 0.0 {
                            d += std::f64::consts::TAU;
                        }
                        d * radius
                    });
                    Seg::Arc {
                        start,
                        end,
                        center,
                        radius,
                        ccw,
                        length,
                    }
                }),
                ("Spiral", Some(start), Some(end)) => en(child(e, "PI")).map(|pi| {
                    let fin = |v: Option<f64>| v.filter(|r| r.is_finite()).unwrap_or(0.0);
                    Seg::Spiral {
                        start,
                        end,
                        pi,
                        radius_start: fin(attr(e, "radiusStart")),
                        radius_end: fin(attr(e, "radiusEnd")),
                        ccw,
                        length: attr(e, "length").unwrap_or_else(|| (end[0] - start[0]).hypot(end[1] - start[1])),
                    }
                }),
                ("Line" | "Curve" | "Spiral", ..) => None,
                _ => {
                    out.warnings
                        .push(format!("Alignment {name:?}: 要素 {tag} は未対応です"));
                    continue;
                }
            };
            match seg {
                Some(s) => al.segments.push(s),
                None => out
                    .warnings
                    .push(format!("Alignment {name:?}: {tag} の座標が足りません")),
            }
        }
    }
    al.length = attr(a, "length").unwrap_or_else(|| al.segments.iter().map(Seg::length).sum());
    for p in a
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "ProfAlign")
    {
        let mut pl = ProfileLine {
            name: p.attribute("name").unwrap_or("").into(),
            ..Default::default()
        };
        for e in p.children().filter(Node::is_element) {
            let v = nums(e);
            let (curve, ok) = match e.tag_name().name() {
                "PVI" => (0.0, true),
                "ParaCurve" | "UnsymParaCurve" => (attr(e, "length").unwrap_or(0.0), true),
                "CircCurve" => (attr(e, "length").unwrap_or(0.0), true),
                t => {
                    out.warnings
                        .push(format!("ProfAlign {:?}: 要素 {t} は未対応です", pl.name));
                    (0.0, false)
                }
            };
            if ok && v.len() >= 2 {
                pl.pvis.push(Pvi {
                    station: v[0],
                    elevation: v[1],
                    curve,
                });
            } else if ok {
                out.warnings.push(format!("ProfAlign {:?}: PVI を読めません", pl.name));
            }
        }
        al.profiles.push(pl);
    }
    out.alignments.push(al);
}

#[cfg(test)]
pub(crate) const SAMPLE: &str = r#"<?xml version="1.0"?>
<LandXML xmlns="http://www.landxml.org/schema/LandXML-1.2" version="1.2">
  <Units><Metric linearUnit="meter"/></Units>
  <Surfaces>
    <Surface name="EG">
      <Definition surfType="TIN">
        <Pnts>
          <P id="1">0 0 10.0</P><P id="2">0 10 10.5</P><P id="5">10 10 11.0</P><P id="7">10 0 10.2</P>
        </Pnts>
        <Faces><F>1 2 5</F><F>1 5 7</F><F i="1">1 2 7</F></Faces>
      </Definition>
    </Surface>
  </Surfaces>
  <Alignments>
    <Alignment name="Road A" length="127.8" staStart="100.0">
      <CoordGeom>
        <Line length="50"><Start>0 0</Start><End>0 50</End></Line>
        <Spiral length="20" radiusStart="INF" radiusEnd="100" rot="ccw" spiType="clothoid">
          <Start>0 50</Start><PI>0 60</PI><End>2 69.9</End></Spiral>
        <Curve rot="ccw" radius="100" length="57.8" crvType="arc">
          <Start>2 69.9</Start><Center>-98 69.9</Center><End>30 120</End></Curve>
      </CoordGeom>
      <Profile name="Road A profile">
        <ProfAlign name="FG">
          <PVI>100 10</PVI><ParaCurve length="40">150 12</ParaCurve><PVI>227.8 11</PVI>
        </ProfAlign>
      </Profile>
    </Alignment>
  </Alignments>
</LandXML>"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_counts() {
        let lx = parse(SAMPLE).unwrap();
        assert!(lx.warnings.is_empty(), "{:?}", lx.warnings);
        assert_eq!(lx.surfaces.len(), 1);
        let t = &lx.surfaces[0];
        assert_eq!((t.points.len(), t.triangles.len()), (4, 2));
        // 北 東 標高 → x = 東
        assert_eq!(t.points[1], [10.0, 0.0, 10.5]);
        assert_eq!(t.triangles[1], [0, 2, 3]);
        let a = &lx.alignments[0];
        assert_eq!((a.name.as_str(), a.sta_start, a.length), ("Road A", 100.0, 127.8));
        assert_eq!(a.segments.len(), 3);
        assert!(matches!(a.segments[0], Seg::Line { .. }));
        assert!(
            matches!(a.segments[1], Seg::Spiral { radius_start, radius_end, .. } if radius_start == 0.0 && radius_end == 100.0)
        );
        assert!(matches!(a.segments[2], Seg::Arc { ccw: true, radius, .. } if radius == 100.0));
        assert_eq!(a.profiles[0].pvis.len(), 3);
        assert_eq!(a.profiles[0].pvis[1].curve, 40.0);
        assert!(a.segments[0].start_direction().abs() < 1e-12);
    }

    #[test]
    fn rejects_other_xml_and_reports_unknown() {
        assert!(matches!(parse("<foo/>"), Err(LandXmlError::NotLandXml(_))));
        assert!(parse("<LandXML><a></LandXML>").is_err());
        let lx = parse("<LandXML><Alignments><Alignment><CoordGeom><Chain/><Line><Start>1 2</Start></Line></CoordGeom></Alignment></Alignments></LandXML>").unwrap();
        assert_eq!(lx.warnings.len(), 2);
    }
}
