//! IFC 4.3 の読み込み。対応外は ImportedMesh で保持し、読まなかったエンティティは個数で報告する。

use std::collections::{BTreeMap, HashMap, HashSet};

use daidalos_core::components::{Category, Elevation, Family, Kind, Level, Name, Transform, TypeRef};
use daidalos_core::{Document, ElementId, Op, Source};
use daidalos_geom::{Affine, Mesh, Profile, tier_a};
use daidalos_testkit::{Diameter, Host, Line, Load, Mass, Section, Size, System};

use crate::ImportedMesh;
use crate::ifc::{SCHEMA, kind_of_class};
use crate::step::{Entity, P, StepError, StepFile};

#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    #[error(transparent)]
    Step(#[from] StepError),
    #[error("IFC ではありません(FILE_SCHEMA が {0:?})")]
    NotIfc(Vec<String>),
}

#[derive(Debug, Default)]
pub struct ImportReport {
    pub schema: Vec<String>,
    /// Kind ごとの要素数(階・通り芯を含む)
    pub kinds: BTreeMap<String, usize>,
    /// 対応する Kind に変えられず、メッシュで保持した要素(IFC クラス → 個数)
    pub generic: BTreeMap<String, usize>,
    /// 読み込まなかったエンティティ(IFC クラス → 個数)
    pub unsupported: BTreeMap<String, usize>,
    pub warnings: Vec<String>,
}

pub struct Imported {
    pub doc: Document,
    pub report: ImportReport,
}

/// 読み込みで内容を使う(または構造として読み飛ばしてよい)エンティティ
const CONSUMED: &[&str] = &[
    "IFCPROJECT",
    "IFCSITE",
    "IFCBUILDING",
    "IFCBUILDINGSTOREY",
    "IFCGRID",
    "IFCGRIDAXIS",
    "IFCRELAGGREGATES",
    "IFCRELCONTAINEDINSPATIALSTRUCTURE",
    "IFCRELVOIDSELEMENT",
    "IFCRELFILLSELEMENT",
    "IFCRELDEFINESBYPROPERTIES",
    "IFCPROPERTYSET",
    "IFCPROPERTYSINGLEVALUE",
    "IFCELEMENTQUANTITY",
    "IFCQUANTITYLENGTH",
    "IFCLOCALPLACEMENT",
    "IFCAXIS2PLACEMENT3D",
    "IFCAXIS2PLACEMENT2D",
    "IFCCARTESIANPOINT",
    "IFCDIRECTION",
    "IFCPOLYLINE",
    "IFCCARTESIANPOINTLIST3D",
    "IFCPOLYGONALFACESET",
    "IFCINDEXEDPOLYGONALFACE",
    "IFCTRIANGULATEDFACESET",
    "IFCEXTRUDEDAREASOLID",
    "IFCISHAPEPROFILEDEF",
    "IFCRECTANGLEHOLLOWPROFILEDEF",
    "IFCRECTANGLEPROFILEDEF",
    "IFCCIRCLEHOLLOWPROFILEDEF",
    "IFCCIRCLEPROFILEDEF",
    "IFCARBITRARYCLOSEDPROFILEDEF",
    "IFCPRODUCTDEFINITIONSHAPE",
    "IFCSHAPEREPRESENTATION",
    "IFCGEOMETRICREPRESENTATIONCONTEXT",
    "IFCGEOMETRICREPRESENTATIONSUBCONTEXT",
    "IFCUNITASSIGNMENT",
    "IFCSIUNIT",
];

/// 要素ではあるが Kind に対応しない構造・線形(読み込まず報告する)
const NOT_ELEMENTS: &[&str] = &[
    "IFCSITE",
    "IFCBUILDING",
    "IFCBUILDINGSTOREY",
    "IFCGRID",
    "IFCALIGNMENT",
    "IFCALIGNMENTHORIZONTAL",
    "IFCALIGNMENTVERTICAL",
    "IFCALIGNMENTSEGMENT",
];

fn mul(a: &Affine, b: &Affine) -> Affine {
    let mut m = [[0.0; 4]; 3];
    for (r, row) in m.iter_mut().enumerate() {
        for (c, v) in row.iter_mut().enumerate() {
            *v = (0..3).map(|k| a.0[r][k] * b.0[k][c]).sum::<f64>() + if c == 3 { a.0[r][3] } else { 0.0 };
        }
    }
    Affine(m)
}

fn unit(v: [f64; 3]) -> [f64; 3] {
    let n = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if n < 1e-12 { [0.0, 0.0, 1.0] } else { v.map(|x| x / n) }
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// `tier_a::frame` の既定の向きからのねじれ(rad)
fn roll_of(z: [f64; 3], x: [f64; 3]) -> f64 {
    if z[0].abs() < 1e-9 && z[1].abs() < 1e-9 {
        return x[1].atan2(x[0]);
    }
    let x0 = unit(cross([0.0, 0.0, 1.0], z));
    let y0 = cross(z, x0);
    dot(x, y0).atan2(dot(x, x0))
}

enum Item {
    Extrusion { profile: Profile, depth: f64, pos: Affine },
    Mesh(Mesh),
    Polyline(Vec<[f64; 3]>),
}

struct Ctx<'a> {
    f: &'a StepFile,
    warnings: Vec<String>,
}

impl Ctx<'_> {
    fn ent(&self, p: Option<&P>, ty: &str) -> Option<&Entity> {
        let e = self.f.get(p?.as_ref()?)?;
        (e.ty == ty).then_some(e)
    }

    fn vec(&self, p: Option<&P>, ty: &str) -> Option<Vec<f64>> {
        Some(
            self.ent(p, ty)?
                .args
                .first()?
                .as_list()
                .iter()
                .filter_map(P::as_f64)
                .collect(),
        )
    }

    fn p3(&self, p: Option<&P>) -> Option<[f64; 3]> {
        let v = self.vec(p, "IFCCARTESIANPOINT")?;
        Some([*v.first()?, *v.get(1)?, v.get(2).copied().unwrap_or(0.0)])
    }

    fn d3(&self, p: Option<&P>) -> Option<[f64; 3]> {
        let v = self.vec(p, "IFCDIRECTION")?;
        Some([*v.first()?, *v.get(1)?, v.get(2).copied().unwrap_or(0.0)])
    }

    fn axis(&self, id: Option<&P>) -> Affine {
        let Some(e) = id.and_then(P::as_ref).and_then(|i| self.f.get(i)) else {
            return Affine::IDENTITY;
        };
        let loc = self.p3(e.args.first()).unwrap_or([0.0; 3]);
        if e.ty == "IFCAXIS2PLACEMENT2D" {
            let x = self.d3(e.args.get(1)).map_or([1.0, 0.0, 0.0], unit);
            return Affine::from_axes(x, [-x[1], x[0], 0.0], [0.0, 0.0, 1.0], loc);
        }
        let z = self.d3(e.args.get(1)).map_or([0.0, 0.0, 1.0], unit);
        let rx = self.d3(e.args.get(2)).unwrap_or([1.0, 0.0, 0.0]);
        let d = dot(rx, z);
        let x = unit([0, 1, 2].map(|k| rx[k] - d * z[k]));
        Affine::from_axes(x, cross(z, x), z, loc)
    }

    fn placement(&self, p: Option<&P>, depth: usize) -> Affine {
        let Some(e) = self.ent(p, "IFCLOCALPLACEMENT") else {
            return Affine::IDENTITY;
        };
        let local = self.axis(e.args.get(1));
        match e.args.first() {
            Some(rel @ P::Ref(_)) if depth < 32 => mul(&self.placement(Some(rel), depth + 1), &local),
            _ => local,
        }
    }

    fn profile(&mut self, id: Option<&P>) -> Option<Profile> {
        let e = self.f.get(id?.as_ref()?)?;
        let n = |i: usize| e.args.get(i).and_then(P::as_f64);
        Some(match e.ty.as_str() {
            "IFCISHAPEPROFILEDEF" => Profile::H {
                b: n(3)?,
                h: n(4)?,
                tw: n(5)?,
                tf: n(6)?,
            },
            "IFCRECTANGLEHOLLOWPROFILEDEF" => Profile::Box {
                b: n(3)?,
                h: n(4)?,
                t: n(5)?,
            },
            "IFCCIRCLEHOLLOWPROFILEDEF" => Profile::Pipe {
                d: n(3)? * 2.0,
                t: n(4)?,
            },
            "IFCRECTANGLEPROFILEDEF" => Profile::Rect { w: n(3)?, h: n(4)? },
            "IFCCIRCLEPROFILEDEF" => Profile::Circle { d: n(3)? * 2.0 },
            "IFCARBITRARYCLOSEDPROFILEDEF" => {
                let c = self.ent(e.args.get(2), "IFCPOLYLINE")?;
                let mut pts: Vec<[f64; 2]> = c
                    .args
                    .first()?
                    .as_list()
                    .iter()
                    .filter_map(|p| self.p3(Some(p)))
                    .map(|p| [p[0], p[1]])
                    .collect();
                if pts.len() > 1 && pts.first() == pts.last() {
                    pts.pop();
                }
                Profile::Polygon(pts)
            }
            t => {
                self.warnings.push(format!("#{} {t}: 断面の種類は未対応です", e.id));
                return None;
            }
        })
    }

    fn mesh(&mut self, e: &Entity) -> Option<Mesh> {
        let (coords, faces, pn): (_, Vec<Vec<i64>>, _) = match e.ty.as_str() {
            "IFCPOLYGONALFACESET" => {
                let fs = e.args.get(2)?.refs();
                let faces = fs
                    .iter()
                    .filter_map(|i| self.f.get(*i))
                    .map(|f| {
                        if f.ty != "IFCINDEXEDPOLYGONALFACE" {
                            self.warnings
                                .push(format!("#{} {}: 穴は無視して外周だけ読みます", f.id, f.ty));
                        }
                        f.args
                            .first()
                            .map(|l| {
                                l.as_list()
                                    .iter()
                                    .filter_map(|p| p.as_f64().map(|v| v as i64))
                                    .collect()
                            })
                            .unwrap_or_default()
                    })
                    .collect();
                (e.args.first()?, faces, e.args.get(3))
            }
            "IFCTRIANGULATEDFACESET" => {
                let faces = e
                    .args
                    .get(3)?
                    .as_list()
                    .iter()
                    .map(|l| {
                        l.as_list()
                            .iter()
                            .filter_map(|p| p.as_f64().map(|v| v as i64))
                            .collect()
                    })
                    .collect();
                (e.args.first()?, faces, e.args.get(4))
            }
            _ => return None,
        };
        let list = self.ent(Some(coords), "IFCCARTESIANPOINTLIST3D")?;
        let positions: Vec<[f64; 3]> = list
            .args
            .first()?
            .as_list()
            .iter()
            .map(|p| {
                let v: Vec<f64> = p.as_list().iter().filter_map(P::as_f64).collect();
                [
                    v.first().copied().unwrap_or(0.0),
                    v.get(1).copied().unwrap_or(0.0),
                    v.get(2).copied().unwrap_or(0.0),
                ]
            })
            .collect();
        let pn: Vec<i64> = pn
            .map(|p| {
                p.as_list()
                    .iter()
                    .filter_map(|x| x.as_f64().map(|v| v as i64))
                    .collect()
            })
            .unwrap_or_default();
        let idx = |i: i64| -> Option<u32> {
            let i = if pn.is_empty() { i } else { *pn.get((i - 1) as usize)? };
            (i >= 1 && (i as usize) <= positions.len()).then(|| (i - 1) as u32)
        };
        let mut triangles = Vec::new();
        for f in faces {
            let v: Option<Vec<u32>> = f.iter().map(|i| idx(*i)).collect();
            let Some(v) = v else {
                self.warnings
                    .push(format!("#{}: 範囲外の頂点番号の面を捨てました", e.id));
                continue;
            };
            // ponytail: 凸多角形として扇形に分ける。凹の面は形が崩れる
            for k in 1..v.len().saturating_sub(1) {
                triangles.push([v[0], v[k], v[k + 1]]);
            }
        }
        Some(Mesh { positions, triangles })
    }

    /// 要素の表現。識別子(`Body` / `Axis`)ごとの項目
    fn items(&mut self, product: &Entity) -> Vec<(String, Item)> {
        let mut out = Vec::new();
        let Some(pds) = self.ent(product.args.get(6), "IFCPRODUCTDEFINITIONSHAPE") else {
            return out;
        };
        let reps = pds.args.get(2).map(P::refs).unwrap_or_default();
        for r in reps {
            let Some(rep) = self.f.get(r) else { continue };
            let ident = rep.args.get(1).and_then(P::as_str).unwrap_or("").to_string();
            for it in rep.args.get(3).map(P::refs).unwrap_or_default() {
                let Some(e) = self.f.get(it).cloned() else { continue };
                match e.ty.as_str() {
                    "IFCEXTRUDEDAREASOLID" => {
                        let dir = self.d3(e.args.get(2)).unwrap_or([0.0, 0.0, 1.0]);
                        let (profile, depth) = (self.profile(e.args.first()), e.args.get(3).and_then(P::as_f64));
                        match (profile, depth) {
                            (Some(profile), Some(depth)) if (dir[2] - 1.0).abs() < 1e-9 => out.push((
                                ident.clone(),
                                Item::Extrusion {
                                    profile,
                                    depth,
                                    pos: self.axis(e.args.get(1)),
                                },
                            )),
                            _ => self.warnings.push(format!("#{}: 押し出しを読めません", e.id)),
                        }
                    }
                    "IFCPOLYGONALFACESET" | "IFCTRIANGULATEDFACESET" => {
                        if let Some(m) = self.mesh(&e) {
                            out.push((ident.clone(), Item::Mesh(m)));
                        }
                    }
                    "IFCPOLYLINE" => {
                        let pts = e.args[0].as_list().iter().filter_map(|p| self.p3(Some(p))).collect();
                        out.push((ident.clone(), Item::Polyline(pts)));
                    }
                    t => self.warnings.push(format!(
                        "#{} {t}: 形状の種類は未対応です(#{} の形状を読みません)",
                        e.id, product.id
                    )),
                }
            }
        }
        out
    }
}

fn same_profile(a: &Profile, b: &Profile) -> bool {
    let (la, lb) = (a.loops(), b.loops());
    la.len() == lb.len()
        && la.iter().zip(&lb).all(|(x, y)| {
            x.len() == y.len()
                && x.iter()
                    .zip(y)
                    .all(|(p, q)| (p[0] - q[0]).abs() < 1e-9 && (p[1] - q[1]).abs() < 1e-9)
        })
}

fn mm(v: f64) -> String {
    format!("{}", (v * 1e4).round() / 10.0)
}

/// 断面の呼び名。元の呼び名が同じ断面ならそれを使う
fn section_name(p: &Profile, original: Option<&str>) -> Option<String> {
    if let Some(o) = original
        && Profile::parse(o).is_some_and(|q| same_profile(&q, p))
    {
        return Some(o.into());
    }
    Some(match *p {
        Profile::H { h, b, tw, tf } => format!("H-{}×{}×{}×{}", mm(h), mm(b), mm(tw), mm(tf)),
        Profile::Box { h, b, t } => format!("□-{}×{}×{}", mm(h), mm(b), mm(t)),
        Profile::Pipe { d, t } => format!("○-{}×{}", mm(d), mm(t)),
        _ => return None,
    })
}

fn category_of(kind: Kind) -> &'static str {
    match kind {
        Kind::Column => "構造柱",
        Kind::Beam | Kind::Brace => "構造フレーム",
        Kind::Wall => "外壁",
        Kind::Roof => "屋根",
        Kind::Stair => "階段",
        Kind::Rebar => "配筋",
        Kind::Equipment => "生産設備",
        Kind::Pipe => "配管",
        Kind::Duct => "ダクト",
        Kind::Opening => "ドア",
        _ => "",
    }
}

fn str_arg(e: &Entity, i: usize) -> String {
    e.args.get(i).and_then(P::as_str).unwrap_or("").to_string()
}

pub fn import_ifc(text: &str) -> Result<Imported, ImportError> {
    let f = crate::step::parse(text)?;
    let schema = f.schema();
    if !schema.iter().any(|s| s.to_uppercase().starts_with("IFC")) {
        return Err(ImportError::NotIfc(schema));
    }
    let mut rep = ImportReport {
        schema: schema.clone(),
        ..Default::default()
    };
    if !schema.iter().any(|s| s == SCHEMA) {
        rep.warnings.push(format!(
            "FILE_SCHEMA が {schema:?} です({SCHEMA} 以外は属性の並びが違うことがあります)"
        ));
    }
    let mut cx = Ctx {
        f: &f,
        warnings: Vec::new(),
    };

    // 関係: 包含・開口・嵌め込み・属性
    let mut storey_of: HashMap<u32, u32> = HashMap::new();
    for r in f.of_type("IFCRELCONTAINEDINSPATIALSTRUCTURE") {
        let Some(s) = r.args.get(5).and_then(P::as_ref) else {
            continue;
        };
        for e in r.args.get(4).map(P::refs).unwrap_or_default() {
            storey_of.insert(e, s);
        }
    }
    let pair = |ty: &str| -> Vec<(u32, u32)> {
        f.of_type(ty)
            .filter_map(|r| Some((r.args.get(4)?.as_ref()?, r.args.get(5)?.as_ref()?)))
            .collect()
    };
    let voids: HashMap<u32, u32> = pair("IFCRELVOIDSELEMENT").into_iter().map(|(w, o)| (o, w)).collect();
    let fills: HashMap<u32, u32> = pair("IFCRELFILLSELEMENT").into_iter().map(|(o, d)| (d, o)).collect();
    let filled: HashSet<u32> = fills.values().copied().collect();
    let mut props: HashMap<u32, HashMap<String, P>> = HashMap::new();
    for r in f.of_type("IFCRELDEFINESBYPROPERTIES") {
        let Some(def) = r.args.get(5).and_then(P::as_ref).and_then(|i| f.get(i)) else {
            continue;
        };
        let mut kv = HashMap::new();
        match def.ty.as_str() {
            "IFCPROPERTYSET" => {
                for p in def
                    .args
                    .get(4)
                    .map(P::refs)
                    .unwrap_or_default()
                    .iter()
                    .filter_map(|i| f.get(*i))
                {
                    if let Some(v) = p.args.get(2) {
                        kv.insert(str_arg(p, 0), v.clone());
                    }
                }
            }
            "IFCELEMENTQUANTITY" => {
                for q in def
                    .args
                    .get(5)
                    .map(P::refs)
                    .unwrap_or_default()
                    .iter()
                    .filter_map(|i| f.get(*i))
                {
                    if let Some(v) = q.args.get(3) {
                        kv.insert(str_arg(q, 0), v.clone());
                    }
                }
            }
            _ => continue,
        }
        for o in r.args.get(4).map(P::refs).unwrap_or_default() {
            props.entry(o).or_default().extend(kv.clone());
        }
    }

    let mut doc = Document::new();
    daidalos_testkit::register(&mut doc);
    crate::register_components(&mut doc);
    let mut tx = doc.begin("IFC を読み込む");
    let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
    let mut note = |k: Kind| *kinds.entry(format!("{k:?}")).or_default() += 1;

    // 階
    let mut levels: HashMap<u32, ElementId> = HashMap::new();
    for s in f.of_type("IFCBUILDINGSTOREY") {
        let id = tx.spawn();
        tx.set(id, Kind::Level).expect("登録済み");
        tx.set(id, Name(str_arg(s, 2))).expect("登録済み");
        tx.set(id, Category("レベル".into())).expect("登録済み");
        tx.set(id, Elevation(s.args.get(9).and_then(P::as_f64).unwrap_or(0.0)))
            .expect("登録済み");
        levels.insert(s.id, id);
        note(Kind::Level);
    }
    // 通り芯
    for g in f.of_type("IFCGRID") {
        for ax in g.args.iter().skip(7).take(2).flat_map(P::refs).filter_map(|i| f.get(i)) {
            let Some(c) = cx.ent(ax.args.get(1), "IFCPOLYLINE") else {
                continue;
            };
            let pts: Vec<[f64; 3]> = c.args[0].as_list().iter().filter_map(|p| cx.p3(Some(p))).collect();
            let (Some(a), Some(b)) = (pts.first(), pts.last()) else {
                continue;
            };
            let id = tx.spawn();
            tx.set(id, Kind::Grid).expect("登録済み");
            tx.set(id, Name(str_arg(ax, 0))).expect("登録済み");
            tx.set(id, Category("通り芯".into())).expect("登録済み");
            tx.set(
                id,
                daidalos_core::components::GridLine {
                    start: [a[0], a[1]],
                    end: [b[0], b[1]],
                },
            )
            .expect("登録済み");
            note(Kind::Grid);
        }
    }

    // 要素の一覧(IFC の番号順)
    let mut products: Vec<(&Entity, Option<Kind>)> = Vec::new();
    for e in f.entities.values() {
        let has_shape_attrs = e.args.len() >= 7
            && matches!(e.args.get(5), Some(P::Ref(r)) if f.get(*r).is_some_and(|p| p.ty == "IFCLOCALPLACEMENT"));
        match kind_of_class(&e.ty) {
            Some(Kind::Opening) if e.ty == "IFCOPENINGELEMENT" && filled.contains(&e.id) => {}
            Some(k) => products.push((e, Some(k))),
            None if has_shape_attrs && !NOT_ELEMENTS.contains(&e.ty.as_str()) => products.push((e, None)),
            None => {}
        }
    }
    let mut types: HashMap<String, ElementId> = HashMap::new();
    let eids: HashMap<u32, ElementId> = products.iter().map(|(e, _)| (e.id, tx.spawn())).collect();

    for (e, k) in &products {
        let id = eids[&e.id];
        let pr = props.get(&e.id);
        let prop_s = |n: &str| pr.and_then(|m| m.get(n)).and_then(P::as_str).map(String::from);
        let prop_f = |n: &str| pr.and_then(|m| m.get(n)).and_then(P::as_f64);
        let items = cx.items(e);
        let world = cx.placement(e.args.get(5), 0);
        let body: Vec<&Item> = items.iter().filter(|(i, _)| i != "Axis").map(|(_, it)| it).collect();
        let axis = items.iter().find_map(|(i, it)| match (i.as_str(), it) {
            ("Axis", Item::Polyline(p)) => Some(p.clone()),
            _ => None,
        });
        let ext = body.iter().find_map(|it| match it {
            Item::Extrusion { profile, depth, pos } => Some((profile, *depth, mul(&world, pos))),
            _ => None,
        });
        let mut kind = k.unwrap_or(Kind::Equipment);
        let mut generic = k.is_none();
        let mut name = str_arg(e, 2);
        if name.is_empty() {
            name = e.ty.clone();
        }
        // 開口の大きさの既定
        let sz = |i: usize| e.args.get(i).and_then(P::as_f64);
        match kind {
            Kind::Column | Kind::Beam | Kind::Brace | Kind::Pipe | Kind::Duct => match ext {
                Some((profile, depth, t)) if body.len() == 1 => {
                    let (z, x) = (unit(t.vector([0.0, 0.0, 1.0])), t.vector([1.0, 0.0, 0.0]));
                    let start = t.point([0.0; 3]);
                    let end = [0, 1, 2].map(|i| start[i] + z[i] * depth);
                    let roll = roll_of(z, x);
                    let ok = match kind {
                        Kind::Pipe | Kind::Duct => match profile {
                            Profile::Circle { d } | Profile::Pipe { d, .. } => {
                                tx.set(id, Diameter(*d)).expect("登録済み");
                                true
                            }
                            Profile::Rect { w, h } if kind == Kind::Duct => {
                                tx.set(id, Size([*w, 0.0, *h])).expect("登録済み");
                                true
                            }
                            _ => false,
                        },
                        _ => match section_name(profile, prop_s("Section").as_deref()) {
                            Some(s) => {
                                tx.set(id, Section(s)).expect("登録済み");
                                true
                            }
                            None => false,
                        },
                    };
                    if ok {
                        tx.set(id, Line { start, end }).expect("登録済み");
                        if kind == Kind::Column || roll.abs() > 1e-12 {
                            tx.set(
                                id,
                                Transform {
                                    translation: start,
                                    rotation_z: roll,
                                },
                            )
                            .expect("登録済み");
                        }
                    } else {
                        generic = true;
                    }
                }
                _ => generic = true,
            },
            Kind::Wall => match (&axis, prop_f("Width"), prop_f("Height")) {
                (Some(a), Some(w), Some(h)) if a.len() >= 2 => {
                    let (s, en) = (a[0], a[a.len() - 1]);
                    let (s, en) = (world.point(s), world.point(en));
                    tx.set(id, Line { start: s, end: en }).expect("登録済み");
                    tx.set(
                        id,
                        Size([prop_f("Length").unwrap_or((en[0] - s[0]).hypot(en[1] - s[1])), w, h]),
                    )
                    .expect("登録済み");
                }
                _ => generic = true,
            },
            Kind::Equipment => match ext {
                Some((Profile::Rect { w, h }, depth, t)) if body.len() == 1 => {
                    let (z, x) = (unit(t.vector([0.0, 0.0, 1.0])), t.vector([1.0, 0.0, 0.0]));
                    tx.set(
                        id,
                        Transform {
                            translation: t.point([0.0; 3]),
                            rotation_z: roll_of(z, x),
                        },
                    )
                    .expect("登録済み");
                    tx.set(id, Size([*w, *h, depth])).expect("登録済み");
                }
                _ => generic = true,
            },
            Kind::Opening => {
                let (size, tr) = match ext {
                    Some((Profile::Rect { w, h }, depth, t)) => (
                        [*w, *h, depth],
                        Transform {
                            translation: t.point([0.0; 3]),
                            rotation_z: roll_of(unit(t.vector([0.0, 0.0, 1.0])), t.vector([1.0, 0.0, 0.0])),
                        },
                    ),
                    _ => (
                        [sz(9).unwrap_or(1.0), 0.1, sz(8).unwrap_or(2.0)],
                        Transform {
                            translation: world.point([0.0; 3]),
                            rotation_z: 0.0,
                        },
                    ),
                };
                tx.set(id, Size(size)).expect("登録済み");
                tx.set(id, tr).expect("登録済み");
                let opening = if e.ty == "IFCOPENINGELEMENT" {
                    Some(e.id)
                } else {
                    fills.get(&e.id).copied()
                };
                match opening.and_then(|o| voids.get(&o)).and_then(|w| eids.get(w)) {
                    Some(w) => tx.set(id, Host(*w)).expect("登録済み"),
                    None => cx
                        .warnings
                        .push(format!("#{} {}: 開口の壁を特定できません", e.id, e.ty)),
                }
            }
            Kind::Slab | Kind::Roof => generic = true,
            _ => {}
        }
        if generic {
            let mut m = Mesh::default();
            for it in &body {
                let (part, t) = match it {
                    Item::Extrusion { profile, depth, pos } => (tier_a::prism(profile, *depth), mul(&world, pos)),
                    Item::Mesh(m) => (m.clone(), world),
                    Item::Polyline(_) => continue,
                };
                let o = m.positions.len() as u32;
                m.positions.extend(part.positions.iter().map(|p| t.point(*p)));
                m.triangles.extend(part.triangles.iter().map(|f| f.map(|i| i + o)));
            }
            if m.triangles.is_empty() && body.is_empty() {
                cx.warnings.push(format!("#{} {}: 形状がありません", e.id, e.ty));
            }
            if k.is_none() || !matches!(kind, Kind::Slab | Kind::Roof) {
                *rep.generic.entry(e.ty.clone()).or_default() += 1;
            }
            tx.set(
                id,
                ImportedMesh {
                    class: e.ty.clone(),
                    positions: m.positions,
                    triangles: m.triangles,
                },
            )
            .expect("登録済み");
        }
        if k.is_none() {
            kind = Kind::Equipment;
        }
        tx.set(id, kind).expect("登録済み");
        tx.set(id, Name(name)).expect("登録済み");
        tx.set(
            id,
            Category(prop_s("Category").unwrap_or_else(|| category_of(kind).into())),
        )
        .expect("登録済み");
        if let Some(l) = storey_of.get(&e.id).and_then(|s| levels.get(s)) {
            tx.set(id, Level(*l)).expect("登録済み");
        }
        if let Some(tn) = prop_s("Type") {
            let tid = match types.get(&tn) {
                Some(t) => *t,
                None => {
                    let t = tx.spawn();
                    tx.set(t, Kind::Type).expect("登録済み");
                    tx.set(t, Name(tn.clone())).expect("登録済み");
                    tx.set(t, Category("タイプ".into())).expect("登録済み");
                    if let Some(f) = prop_s("Family") {
                        tx.set(t, Family(f)).expect("登録済み");
                    }
                    if let Some(s) = prop_s("Section") {
                        tx.set(t, Section(s)).expect("登録済み");
                    }
                    note(Kind::Type);
                    types.insert(tn, t);
                    t
                }
            };
            tx.set(id, TypeRef(tid)).expect("登録済み");
        }
        if let Some(s) = prop_s("System") {
            tx.set(id, System(s)).expect("登録済み");
        }
        // 継手・弁などは IFC クラスと PredefinedType を残す(再書き出しでクラスが落ちない)
        if matches!(e.ty.as_str(), "IFCPIPEFITTING" | "IFCDUCTFITTING" | "IFCVALVE") {
            let predefined = e.args.get(8).and_then(P::as_str).unwrap_or("NOTDEFINED").to_string();
            tx.set(
                id,
                crate::IfcType {
                    class: e.ty.clone(),
                    predefined,
                },
            )
            .expect("登録済み");
        }
        if let Some(pr) = pr {
            let m: std::collections::BTreeMap<String, String> = pr
                .iter()
                .filter_map(|(k, v)| Some((k.strip_prefix("Prop_")?.to_string(), v.as_str()?.to_string())))
                .collect();
            if !m.is_empty() {
                tx.set(id, crate::IfcProps(m)).expect("登録済み");
            }
        }
        if let Some(m) = prop_f("Mass") {
            tx.set(id, Mass(m)).expect("登録済み");
        }
        if let Some(l) = prop_f("Load") {
            tx.set(id, Load(l)).expect("登録済み");
        }
        note(kind);
    }
    tx.commit(Op::new("io.ifc.import", Source::Api));

    // 報告: 内容を使わなかったエンティティ
    let handled: HashSet<&str> = CONSUMED.iter().copied().collect();
    for e in f.entities.values() {
        let supported = kind_of_class(&e.ty).is_some()
            || products.iter().any(|(p, _)| p.id == e.id)
            || handled.contains(e.ty.as_str());
        if !supported {
            *rep.unsupported.entry(e.ty.clone()).or_default() += 1;
        }
    }
    rep.kinds = kinds;
    rep.warnings.extend(cx.warnings);
    Ok(Imported { doc, report: rep })
}

/// 読み込んだドキュメントの形状(段 A・B)を testkit の `spec` から作る。往復の確認と再書き出しに使う
pub fn derive_geometry(mut doc: Document) -> (Document, daidalos_geom::Geom) {
    let mut dag = daidalos_dag::Dag::new();
    let geom = daidalos_testkit::geometry(&mut dag, &mut doc, None);
    dag.recompute(&mut doc);
    geom.finish(&mut doc);
    (doc, geom)
}
