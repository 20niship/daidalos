//! IFC 4.3 の書き出し(自作の STEP ライター)。

use std::collections::BTreeMap;

use daidalos_core::components::{Category, Elevation, Family, GridLine, Kind, Level, Name};
use daidalos_core::{Document, ElementId};
use daidalos_geom::{Affine, Geometry, Mesh, MeshLibrary, Profile, Spec, Tier, tier_a};
use daidalos_testkit::{Load, Mass, Section, System};

use crate::ImportedMesh;
use crate::ifc::{SCHEMA, aux_guid, element_guid};
use crate::landxml::{Alignment, LandXml, Pvi, Seg, Tin};
use crate::step::{A, Writer};

/// 書き出しの結果の集計
#[derive(Clone, Debug, Default)]
pub struct Report {
    /// IFC クラス名 → 個数
    pub classes: BTreeMap<String, usize>,
    /// 形状を持たずに書いた要素の数
    pub without_shape: usize,
    /// 書かなかった要素とその理由
    pub skipped: Vec<String>,
}

/// (EPSG, 名前, 測量点, 基準点, 真北の角度)
pub type GeoInfo = (u32, String, [f64; 3], [f64; 3], f64);

/// 書き出しの設定(IFC 書出ダイアログの内容)
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct ExportOpts {
    /// "rv"(Reference View)/ "dtv"(Design Transfer View)/ ""(指定なし)。ヘッダの ViewDefinition に出す
    pub mvd: String,
    /// IFC クラス(大文字)→ Pset 名。ないクラスは `Pset_Daidalos`
    pub pset_map: Vec<(String, String)>,
    /// 座標基準: "internal"(内部原点のまま)/ "base"(プロジェクト基準点)/ "survey"(測量点)。後ろ 2 つは IfcMapConversion を書く
    pub coord_base: String,
    /// 座標系があれば (EPSG, 名前, 測量点, 基準点, 真北の角度)
    #[serde(skip)]
    pub geo: Option<GeoInfo>,
}

struct B {
    ctx: u32,
    opts: ExportOpts,
    w: Writer,
    aux: u64,
    body: u32,
    axis: u32,
    origin: u32,
    zdir: u32,
    xdir: u32,
    world: u32,
    project: u32,
    site: u32,
    report: Report,
}

fn frame(t: &Affine) -> ([f64; 3], [f64; 3], [f64; 3]) {
    // 段 A の変換は局所 z に長さを掛けてある。配置は向きだけ
    let t = t.rigid();
    let m = &t.0;
    (
        [m[0][3], m[1][3], m[2][3]],
        [m[0][2], m[1][2], m[2][2]],
        [m[0][0], m[1][0], m[2][0]],
    )
}

impl B {
    fn new(project: &str) -> B {
        let mut w = Writer::new();
        let unit = |w: &mut Writer, ty: &'static str, name: &'static str, prefix: Option<&'static str>| {
            w.add("IFCSIUNIT", vec![A::D, A::E(ty), prefix.map_or(A::N, A::E), A::E(name)])
        };
        let units = vec![
            unit(&mut w, "LENGTHUNIT", "METRE", None),
            unit(&mut w, "AREAUNIT", "SQUARE_METRE", None),
            unit(&mut w, "VOLUMEUNIT", "CUBIC_METRE", None),
            unit(&mut w, "PLANEANGLEUNIT", "RADIAN", None),
            unit(&mut w, "MASSUNIT", "GRAM", Some("KILO")),
        ];
        let ua = w.add("IFCUNITASSIGNMENT", vec![A::refs(units)]);
        let origin = w.add("IFCCARTESIANPOINT", vec![A::reals(&[0.0; 3])]);
        let zdir = w.add("IFCDIRECTION", vec![A::reals(&[0.0, 0.0, 1.0])]);
        let xdir = w.add("IFCDIRECTION", vec![A::reals(&[1.0, 0.0, 0.0])]);
        let wcs = w.add("IFCAXIS2PLACEMENT3D", vec![A::R(origin), A::R(zdir), A::R(xdir)]);
        let ctx = w.add(
            "IFCGEOMETRICREPRESENTATIONCONTEXT",
            vec![A::N, A::s("Model"), A::I(3), A::F(1e-6), A::R(wcs), A::N],
        );
        let sub = |w: &mut Writer, id: &str| {
            w.add(
                "IFCGEOMETRICREPRESENTATIONSUBCONTEXT",
                vec![
                    A::s(id),
                    A::s("Model"),
                    A::D,
                    A::D,
                    A::D,
                    A::D,
                    A::R(ctx),
                    A::N,
                    A::E("MODEL_VIEW"),
                    A::N,
                ],
            )
        };
        let (body, axis) = (sub(&mut w, "Body"), sub(&mut w, "Axis"));
        let mut b = B {
            ctx,
            opts: ExportOpts::default(),
            w,
            aux: 0,
            body,
            axis,
            origin,
            zdir,
            xdir,
            world: 0,
            project: 0,
            site: 0,
            report: Report::default(),
        };
        b.world = b.local(None, [0.0; 3], None, None);
        let p = A::S(project.into());
        b.project = b.w.add(
            "IFCPROJECT",
            vec![
                A::S(aux_guid(0)),
                A::N,
                p,
                A::N,
                A::N,
                A::N,
                A::N,
                A::refs([ctx]),
                A::R(ua),
            ],
        );
        b.aux = 1;
        b.count("IfcProject");
        b
    }

    fn guid(&mut self) -> A {
        self.aux += 1;
        A::S(aux_guid(self.aux))
    }

    fn count(&mut self, class: &str) {
        *self.report.classes.entry(class.into()).or_default() += 1;
    }

    fn pt(&mut self, p: &[f64]) -> u32 {
        self.w.add("IFCCARTESIANPOINT", vec![A::reals(p)])
    }

    fn dir(&mut self, d: [f64; 3]) -> u32 {
        self.w.add("IFCDIRECTION", vec![A::reals(&d)])
    }

    /// 位置と向き(`axis` は z、`x` は x 軸。省略は世界座標の軸)から局所配置
    fn local(&mut self, rel: Option<u32>, loc: [f64; 3], axis: Option<[f64; 3]>, x: Option<[f64; 3]>) -> u32 {
        let l = if loc == [0.0; 3] { self.origin } else { self.pt(&loc) };
        let (z, xd) = (axis.map(|a| self.dir(a)), x.map(|x| self.dir(x)));
        let p3 = self.w.add(
            "IFCAXIS2PLACEMENT3D",
            vec![A::R(l), A::R(z.unwrap_or(self.zdir)), A::R(xd.unwrap_or(self.xdir))],
        );
        self.w.add("IFCLOCALPLACEMENT", vec![A::opt(rel), A::R(p3)])
    }

    fn shape(&mut self, reps: Vec<(u32, &str, &str, Vec<u32>)>) -> u32 {
        let r = reps
            .into_iter()
            .map(|(ctx, id, ty, items)| {
                self.w.add(
                    "IFCSHAPEREPRESENTATION",
                    vec![A::R(ctx), A::s(id), A::s(ty), A::refs(items)],
                )
            })
            .collect::<Vec<_>>();
        self.w.add("IFCPRODUCTDEFINITIONSHAPE", vec![A::N, A::N, A::refs(r)])
    }

    fn profile(&mut self, p: &Profile) -> u32 {
        let area = || A::E("AREA");
        match *p {
            Profile::H { h, b, tw, tf } => self.w.add(
                "IFCISHAPEPROFILEDEF",
                vec![
                    area(),
                    A::N,
                    A::N,
                    A::F(b),
                    A::F(h),
                    A::F(tw),
                    A::F(tf),
                    A::N,
                    A::N,
                    A::N,
                ],
            ),
            Profile::Box { h, b, t } => self.w.add(
                "IFCRECTANGLEHOLLOWPROFILEDEF",
                vec![area(), A::N, A::N, A::F(b), A::F(h), A::F(t), A::N, A::N],
            ),
            Profile::Pipe { d, t } => self.w.add(
                "IFCCIRCLEHOLLOWPROFILEDEF",
                vec![area(), A::N, A::N, A::F(d / 2.0), A::F(t)],
            ),
            Profile::Rect { w, h } => self
                .w
                .add("IFCRECTANGLEPROFILEDEF", vec![area(), A::N, A::N, A::F(w), A::F(h)]),
            Profile::Circle { d } => self
                .w
                .add("IFCCIRCLEPROFILEDEF", vec![area(), A::N, A::N, A::F(d / 2.0)]),
            Profile::Polygon(_) => {
                let ring = p.loops().swap_remove(0);
                let pts: Vec<u32> = ring.iter().chain(ring.first()).map(|q| self.pt(q)).collect();
                let c = self.w.add("IFCPOLYLINE", vec![A::refs(pts)]);
                self.w.add("IFCARBITRARYCLOSEDPROFILEDEF", vec![area(), A::N, A::R(c)])
            }
        }
    }

    fn extrusion(&mut self, p: &Profile, depth: f64) -> u32 {
        let prof = self.profile(p);
        let pos = self.w.add("IFCAXIS2PLACEMENT3D", vec![A::R(self.origin), A::N, A::N]);
        self.w.add(
            "IFCEXTRUDEDAREASOLID",
            vec![A::R(prof), A::R(pos), A::R(self.zdir), A::F(depth)],
        )
    }

    /// メッシュ(`t` で全体座標にする)を `IfcPolygonalFaceSet` に
    fn faceset(&mut self, m: &Mesh, t: &Affine) -> u32 {
        let pts = A::L(m.positions.iter().map(|p| A::reals(&t.point(*p))).collect());
        let list = self.w.add("IFCCARTESIANPOINTLIST3D", vec![pts, A::N]);
        let faces: Vec<u32> = m
            .triangles
            .iter()
            .map(|f| {
                let idx = A::L(f.iter().map(|i| A::I(*i as i64 + 1)).collect());
                self.w.add("IFCINDEXEDPOLYGONALFACE", vec![idx])
            })
            .collect();
        self.w
            .add("IFCPOLYGONALFACESET", vec![A::R(list), A::N, A::refs(faces), A::N])
    }

    /// 座標基準が基準点・測量点なら、IfcProjectedCRS と IfcMapConversion(内部原点の CRS 上の位置と真北)を書く
    fn map_conversion(&mut self) {
        let Some((epsg, name, survey, base, north)) = self.opts.geo.clone() else {
            return;
        };
        let at = match self.opts.coord_base.as_str() {
            "survey" => survey,
            "base" => base,
            _ => return,
        };
        let crs = self.w.add(
            "IFCPROJECTEDCRS",
            vec![A::s(&format!("EPSG:{epsg}")), A::s(&name), A::N, A::N, A::N, A::N, A::N],
        );
        // 真北(+Y から時計回り)を X 軸の向きにする
        let a = north.to_radians();
        self.w.add(
            "IFCMAPCONVERSION",
            vec![
                A::R(self.ctx),
                A::R(crs),
                A::F(at[0]),
                A::F(at[1]),
                A::F(at[2]),
                A::F(a.cos()),
                A::F(a.sin()),
                A::N,
            ],
        );
    }

    fn props(&mut self, owner: u32, set: &str, props: Vec<(&str, A)>) {
        let hp: Vec<u32> = props
            .into_iter()
            .map(|(n, v)| self.w.add("IFCPROPERTYSINGLEVALUE", vec![A::s(n), A::N, v, A::N]))
            .collect();
        let (g1, g2) = (self.guid(), self.guid());
        let ps = self
            .w
            .add("IFCPROPERTYSET", vec![g1, A::N, A::s(set), A::N, A::refs(hp)]);
        self.w.add(
            "IFCRELDEFINESBYPROPERTIES",
            vec![g2, A::N, A::N, A::N, A::refs([owner]), A::R(ps)],
        );
    }

    fn quantities(&mut self, owner: u32, set: &str, q: &[(&str, f64)]) {
        let qs: Vec<u32> = q
            .iter()
            .map(|(n, v)| {
                self.w
                    .add("IFCQUANTITYLENGTH", vec![A::s(n), A::N, A::N, A::F(*v), A::N])
            })
            .collect();
        let (g1, g2) = (self.guid(), self.guid());
        let eq = self
            .w
            .add("IFCELEMENTQUANTITY", vec![g1, A::N, A::s(set), A::N, A::N, A::refs(qs)]);
        self.w.add(
            "IFCRELDEFINESBYPROPERTIES",
            vec![g2, A::N, A::N, A::N, A::refs([owner]), A::R(eq)],
        );
    }

    fn rel(&mut self, ty: &str, a: u32, b: Vec<u32>) {
        let g = self.guid();
        let (first, second) = (A::R(a), A::refs(b));
        // IfcRelAggregates / IfcRelNests / IfcRelContainedInSpatialStructure は (関連する側のリスト, 親) の順が異なる
        let args = if ty == "IFCRELCONTAINEDINSPATIALSTRUCTURE" {
            vec![g, A::N, A::N, A::N, second, first]
        } else {
            vec![g, A::N, A::N, A::N, first, second]
        };
        self.w.add(ty, args);
    }

    /// 敷地・建物と、その中の階。階の ID(`levels` の並び)を返す
    fn spatial(&mut self, levels: &[(u64, String, f64)]) -> (u32, Vec<u32>) {
        let sg = self.guid();
        let site = self.w.add(
            "IFCSITE",
            vec![
                sg,
                A::N,
                A::s("敷地"),
                A::N,
                A::N,
                A::R(self.world),
                A::N,
                A::N,
                A::E("ELEMENT"),
                A::N,
                A::N,
                A::N,
                A::N,
                A::N,
            ],
        );
        self.site = site;
        let bg = self.guid();
        let bpl = self.local(Some(self.world), [0.0; 3], None, None);
        let building = self.w.add(
            "IFCBUILDING",
            vec![
                bg,
                A::N,
                A::s("建物"),
                A::N,
                A::N,
                A::R(bpl),
                A::N,
                A::N,
                A::E("ELEMENT"),
                A::N,
                A::N,
                A::N,
            ],
        );
        self.rel("IFCRELAGGREGATES", self.project, vec![site]);
        self.rel("IFCRELAGGREGATES", site, vec![building]);
        self.count("IfcSite");
        self.count("IfcBuilding");
        let storeys: Vec<u32> = levels
            .iter()
            .map(|(id, name, z)| {
                let pl = self.local(Some(bpl), [0.0, 0.0, *z], None, None);
                self.count("IfcBuildingStorey");
                self.w.add(
                    "IFCBUILDINGSTOREY",
                    vec![
                        A::S(element_guid(*id)),
                        A::N,
                        A::S(name.clone()),
                        A::N,
                        A::N,
                        A::R(pl),
                        A::N,
                        A::N,
                        A::E("ELEMENT"),
                        A::F(*z),
                    ],
                )
            })
            .collect();
        if !storeys.is_empty() {
            self.rel("IFCRELAGGREGATES", building, storeys.clone());
        }
        (building, storeys)
    }

    fn finish(self, name: &str) -> (String, Report) {
        let desc = match self.opts.mvd.as_str() {
            "rv" => "ViewDefinition [ReferenceView]",
            "dtv" => "ViewDefinition [DesignTransferView]",
            _ => "daidalos IFC 4.3 export",
        };
        (self.w.finish(desc, name, SCHEMA, "daidalos"), self.report)
    }
}

/// `IfcType` で指定できるクラス(継手・弁)
const IFC_CLASSES: [&str; 3] = ["IFCPIPEFITTING", "IFCDUCTFITTING", "IFCVALVE"];
/// 上のクラスの PredefinedType(継手: BEND/JUNCTION/TRANSITION ほか、弁: ISOLATING/CHECK/REGULATING/PRESSURERELIEF ほか)
const IFC_PREDEFINED: [&str; 14] = [
    "BEND",
    "JUNCTION",
    "TRANSITION",
    "CONNECTOR",
    "ENTRY",
    "EXIT",
    "OBSTRUCTION",
    "ISOLATING",
    "CHECK",
    "REGULATING",
    "PRESSURERELIEF",
    "SAFETYCUTOFF",
    "MIXING",
    "NOTDEFINED",
];

fn class_and_type(kind: Kind, door_like_window: bool, has_system: bool) -> Option<(&'static str, &'static str)> {
    Some(match kind {
        Kind::Column => ("IFCCOLUMN", "COLUMN"),
        Kind::Beam => ("IFCBEAM", "BEAM"),
        Kind::Brace => ("IFCMEMBER", "BRACE"),
        Kind::Wall => ("IFCWALL", "NOTDEFINED"),
        Kind::Slab => ("IFCSLAB", "FLOOR"),
        Kind::Roof => ("IFCROOF", "NOTDEFINED"),
        Kind::Stair => ("IFCSTAIR", "STRAIGHT_RUN_STAIR"),
        Kind::Rebar => ("IFCREINFORCINGBAR", "MAIN"),
        Kind::Opening if door_like_window => ("IFCWINDOW", "WINDOW"),
        Kind::Opening => ("IFCDOOR", "DOOR"),
        Kind::Duct => ("IFCDUCTSEGMENT", "RIGIDSEGMENT"),
        Kind::Pipe => ("IFCPIPESEGMENT", "RIGIDSEGMENT"),
        Kind::Pile => ("IFCPILE", "BORED"),
        Kind::Footing => ("IFCFOOTING", "PAD_FOOTING"),
        Kind::Equipment if has_system => ("IFCFLOWTERMINAL", "NOTDEFINED"),
        Kind::Equipment => ("IFCBUILDINGELEMENTPROXY", "NOTDEFINED"),
        // 室は形状を持たないので、IfcSpace としては書かない(室の面積は建具表などの属性で持つ)
        Kind::Level | Kind::Grid | Kind::Type | Kind::Room => return None,
    })
}

/// `IfcClass` の表記(`IFCCOLUMN` → `IfcColumn`)。報告用
fn camel(c: &str) -> String {
    let t = [
        "IFCCOLUMN",
        "IfcColumn",
        "IFCBEAM",
        "IfcBeam",
        "IFCMEMBER",
        "IfcMember",
        "IFCWALL",
        "IfcWall",
        "IFCSLAB",
        "IfcSlab",
        "IFCROOF",
        "IfcRoof",
        "IFCSTAIR",
        "IfcStair",
        "IFCREINFORCINGBAR",
        "IfcReinforcingBar",
        "IFCWINDOW",
        "IfcWindow",
        "IFCDOOR",
        "IfcDoor",
        "IFCDUCTSEGMENT",
        "IfcDuctSegment",
        "IFCPIPESEGMENT",
        "IfcPipeSegment",
        "IFCPIPEFITTING",
        "IfcPipeFitting",
        "IFCDUCTFITTING",
        "IfcDuctFitting",
        "IFCVALVE",
        "IfcValve",
        "IFCFLOWTERMINAL",
        "IfcFlowTerminal",
        "IFCBUILDINGELEMENTPROXY",
        "IfcBuildingElementProxy",
    ];
    t.chunks(2).find(|p| p[0] == c).map_or(c.into(), |p| p[1].into())
}

/// ドキュメントを IFC 4.3 にする。`spec` は段 A の断面・押し出しを解析的に書くのに使い、
/// 段 B・C は `library` のメッシュを `IfcPolygonalFaceSet` で書く
pub fn export_ifc(
    doc: &Document,
    library: &MeshLibrary,
    spec: &dyn Fn(&Document, ElementId) -> Option<Spec>,
    project: &str,
) -> (String, Report) {
    export_ifc_with(doc, library, spec, project, &ExportOpts::default())
}

/// 設定つきの書き出し
pub fn export_ifc_with(
    doc: &Document,
    library: &MeshLibrary,
    spec: &dyn Fn(&Document, ElementId) -> Option<Spec>,
    project: &str,
    opts: &ExportOpts,
) -> (String, Report) {
    let mut b = B::new(project);
    b.opts = opts.clone();
    b.map_conversion();
    let mut levels: Vec<(u64, String, f64)> = doc
        .query::<(&ElementId, &Kind, &Name, &Elevation)>()
        .iter()
        .filter(|(_, k, ..)| **k == Kind::Level)
        .map(|(i, _, n, e)| (i.0, n.0.clone(), e.0))
        .collect();
    levels.sort_by_key(|l| l.0);
    let (building, storeys) = b.spatial(&levels);
    let storey_of: BTreeMap<u64, u32> = levels.iter().map(|l| l.0).zip(storeys.iter().copied()).collect();
    let mut contained: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    let mut by_element: BTreeMap<ElementId, u32> = BTreeMap::new();
    let mut opening_of_door: Vec<(ElementId, u32, u32)> = Vec::new();

    let mut ids = doc.elements();
    ids.sort();
    let mut grids = Vec::new();
    for id in ids {
        // リンクの形状・リンク自身・座標系は書き出さない(リンク先のファイルが正)
        if doc.get::<crate::link::LinkOf>(id).is_some()
            || doc.get::<crate::link::Link>(id).is_some()
            || doc.get::<crate::link::GeoRef>(id).is_some()
        {
            continue;
        }
        let Some(kind) = doc.get::<Kind>(id).copied() else {
            b.report.skipped.push(format!("{id}: Kind がありません"));
            continue;
        };
        if kind == Kind::Grid {
            grids.push(id);
            continue;
        }
        let name = doc.get::<Name>(id).map_or(String::new(), |n| n.0.clone());
        let imported = doc.get::<ImportedMesh>(id);
        let is_window = name.contains("窓") || doc.get::<Category>(id).is_some_and(|c| c.0.contains("窓"));
        let Some((mut class, mut predef)) = class_and_type(kind, is_window, doc.get::<System>(id).is_some()) else {
            continue;
        };
        // ドメインが指定した(または読み込みで残した)IFC クラスを優先する
        let ifc_type = doc.get::<crate::IfcType>(id);
        if let Some(t) = ifc_type
            && let Some(c) = IFC_CLASSES.iter().find(|c| **c == t.class)
        {
            class = c;
            predef = IFC_PREDEFINED
                .iter()
                .find(|p| **p == t.predefined)
                .unwrap_or(&"NOTDEFINED");
        }
        let g = doc.get::<Geometry>(id);
        let sp = spec(doc, id);
        let mut axis_rep = None;
        let mut qto: Vec<(&str, f64)> = Vec::new();
        let (placement, body, opening): (u32, Option<u32>, Option<(f64, f64)>) = match (&sp, g, imported) {
            (_, _, Some(im)) => {
                let m = Mesh {
                    positions: im.positions.clone(),
                    triangles: im.triangles.clone(),
                };
                (b.world, Some(b.faceset(&m, &Affine::IDENTITY)), None)
            }
            (
                Some(Spec::Prism {
                    profile, start, end, ..
                }),
                Some(g),
                _,
            ) if g.tier == Tier::A => {
                let (loc, z, x) = frame(&g.transform);
                let pl = b.local(None, loc, Some(z), Some(x));
                (pl, Some(b.extrusion(profile, tier_a::length(*start, *end))), None)
            }
            (
                Some(Spec::Slab {
                    outline,
                    holes,
                    thickness,
                    ..
                }),
                Some(g),
                _,
            ) if holes.is_empty() && g.tier == Tier::A => {
                let (loc, z, x) = frame(&g.transform);
                let pl = b.local(None, loc, Some(z), Some(x));
                (
                    pl,
                    Some(b.extrusion(&Profile::Polygon(outline.clone()), *thickness)),
                    None,
                )
            }
            (Some(Spec::Opening { host, opening }), _, _) => {
                // 開口は壁の向き・厚さで箱にする
                let (dir, thick) = match spec(doc, *host) {
                    Some(Spec::Wall(w)) => {
                        let d = [w.end[0] - w.start[0], w.end[1] - w.start[1]];
                        let l = d[0].hypot(d[1]);
                        ([d[0] / l, d[1] / l, 0.0], w.thickness)
                    }
                    _ => ([1.0, 0.0, 0.0], 0.1),
                };
                let loc = [opening.at[0], opening.at[1], opening.bottom];
                let pl = b.local(None, loc, None, Some(dir));
                let solid = b.extrusion(
                    &Profile::Rect {
                        w: opening.width,
                        h: thick,
                    },
                    opening.height,
                );
                (pl, Some(solid), Some((opening.width, opening.height)))
            }
            (sp, Some(g), _) => {
                if let Some(Spec::Wall(w)) = sp {
                    let p0 = b.pt(&[w.start[0], w.start[1], w.base]);
                    let p1 = b.pt(&[w.end[0], w.end[1], w.base]);
                    axis_rep = Some(b.w.add("IFCPOLYLINE", vec![A::refs([p0, p1])]));
                    qto = vec![
                        ("Length", (w.end[0] - w.start[0]).hypot(w.end[1] - w.start[1])),
                        ("Width", w.thickness),
                        ("Height", w.height),
                    ];
                }
                let body = library
                    .get(g.pending.unwrap_or(g.mesh))
                    .map(|m| b.faceset(&m, &g.transform));
                (b.world, body, None)
            }
            (sp, None, _) => {
                if let Some(Spec::Wall(w)) = sp {
                    let p0 = b.pt(&[w.start[0], w.start[1], w.base]);
                    let p1 = b.pt(&[w.end[0], w.end[1], w.base]);
                    axis_rep = Some(b.w.add("IFCPOLYLINE", vec![A::refs([p0, p1])]));
                }
                (b.world, None, None)
            }
        };
        let mut reps = Vec::new();
        if let Some(s) = body {
            let ty = if b.w.data.contains(&format!("#{s}=IFCEXTRUDEDAREASOLID(")) {
                "SweptSolid"
            } else {
                "Tessellation"
            };
            reps.push((b.body, "Body", ty, vec![s]));
        }
        if let Some(a) = axis_rep {
            reps.push((b.axis, "Axis", "Curve3D", vec![a]));
        }
        let pds = (!reps.is_empty()).then(|| b.shape(reps));
        if pds.is_none() {
            b.report.without_shape += 1;
        }
        let tag = A::S(id.0.to_string());
        let common = |gid: String, pl: u32| {
            vec![
                A::S(gid),
                A::N,
                A::S(name.clone()),
                A::N,
                A::N,
                A::R(pl),
                A::opt(pds),
                tag.clone(),
            ]
        };
        let mut args = common(element_guid(id.0), placement);
        match class {
            "IFCDOOR" | "IFCWINDOW" => {
                let (w, h) = opening.unwrap_or_default();
                args.extend([A::F(h), A::F(w), A::E(predef), A::E("NOTDEFINED"), A::N]);
            }
            // 鉄筋: 鋼種・公称径・断面積・長さ・種別・表面
            "IFCREINFORCINGBAR" => {
                let dia = doc
                    .get::<daidalos_testkit::Diameter>(id)
                    .map_or(A::N, |d| A::F(d.0 * 1e3));
                args.extend([A::N, dia, A::N, A::N, A::E(predef), A::N]);
            }
            _ => args.push(A::E(predef)),
        }
        // ドア・窓は壁の開口(IfcOpeningElement)に嵌める
        let ent = b.w.add(class, args);
        b.count(&camel(class));
        if let (Some(_), Some(Spec::Opening { host, .. })) = (opening, &sp) {
            let og = b.guid();
            let oargs = vec![
                og,
                A::N,
                A::S(format!("{name} 開口")),
                A::N,
                A::N,
                A::R(placement),
                A::opt(pds),
                A::N,
                A::E("OPENING"),
            ];
            let opening_ent = b.w.add("IFCOPENINGELEMENT", oargs);
            b.count("IfcOpeningElement");
            opening_of_door.push((*host, opening_ent, ent));
        }
        if !qto.is_empty() {
            b.quantities(ent, "Qto_WallBaseQuantities", &qto);
        }
        let level = doc.get::<Level>(id).map(|l| l.0);
        let level_name = level.and_then(|l| doc.get::<Name>(l)).map(|n| n.0.clone());
        let ty = doc.get::<daidalos_core::components::TypeRef>(id).map(|t| t.0);
        let mut props: Vec<(&str, A)> = vec![
            ("Kind", A::T("IFCLABEL", Box::new(A::S(format!("{kind:?}"))))),
            ("ElementId", A::T("IFCINTEGER", Box::new(A::I(id.0 as i64)))),
        ];
        if let Some(c) = doc.get::<Category>(id) {
            props.push(("Category", A::T("IFCLABEL", Box::new(A::S(c.0.clone())))));
        }
        if let Some(n) = level_name {
            props.push(("Level", A::T("IFCLABEL", Box::new(A::S(n)))));
        }
        if let Some(t) = ty.and_then(|t| doc.get::<Name>(t)) {
            props.push(("Type", A::T("IFCLABEL", Box::new(A::S(t.0.clone())))));
        }
        if let Some(f) = ty.and_then(|t| doc.get::<Family>(t)) {
            props.push(("Family", A::T("IFCLABEL", Box::new(A::S(f.0.clone())))));
        }
        if let Some(s) = doc.get_inherited::<Section>(id) {
            props.push(("Section", A::T("IFCLABEL", Box::new(A::S(s.0.clone())))));
        }
        if let Some(s) = doc.get::<System>(id) {
            props.push(("System", A::T("IFCLABEL", Box::new(A::S(s.0.clone())))));
        }
        if let Some(m) = doc.get::<Mass>(id) {
            props.push(("Mass", A::T("IFCREAL", Box::new(A::F(m.0)))));
        }
        if let Some(l) = doc.get::<Load>(id) {
            props.push(("Load", A::T("IFCREAL", Box::new(A::F(l.0)))));
        }
        let ifc_props: Vec<(String, String)> = doc
            .get::<crate::IfcProps>(id)
            .map(|p| p.0.iter().map(|(k, v)| (format!("Prop_{k}"), v.clone())).collect())
            .unwrap_or_default();
        for (k, v) in &ifc_props {
            props.push((k.as_str(), A::T("IFCLABEL", Box::new(A::S(v.clone())))));
        }
        if let Some(im) = imported {
            props.push(("IfcClass", A::T("IFCLABEL", Box::new(A::S(im.class.clone())))));
        }
        let pset = b
            .opts
            .pset_map
            .iter()
            .find(|(c, _)| c.as_str() == class)
            .map_or("Pset_Daidalos".to_string(), |(_, p)| p.clone());
        b.props(ent, &pset, props);
        match level.and_then(|l| storey_of.get(&l.0)) {
            Some(s) => contained.entry(*s).or_default().push(ent),
            None => contained.entry(building).or_default().push(ent),
        }
        by_element.insert(id, ent);
    }

    for (host, opening_ent, door) in opening_of_door {
        let Some(wall) = by_element.get(&host) else {
            b.report.skipped.push(format!(
                "{host}: 開口の壁が書き出されていないので IfcRelVoidsElement を省く"
            ));
            continue;
        };
        let (wall, g1, g2) = (*wall, b.guid(), b.guid());
        b.w.add(
            "IFCRELVOIDSELEMENT",
            vec![g1, A::N, A::N, A::N, A::R(wall), A::R(opening_ent)],
        );
        b.w.add(
            "IFCRELFILLSELEMENT",
            vec![g2, A::N, A::N, A::N, A::R(opening_ent), A::R(door)],
        );
        contained.entry(building).or_default().retain(|e| *e != opening_ent);
    }

    if !grids.is_empty() {
        let (mut u, mut v) = (Vec::new(), Vec::new());
        for id in &grids {
            let (Some(gl), Some(n)) = (doc.get::<GridLine>(*id), doc.get::<Name>(*id)) else {
                b.report
                    .skipped
                    .push(format!("{id}: 通り芯に GridLine / Name がありません"));
                continue;
            };
            let p0 = b.pt(&gl.start);
            let p1 = b.pt(&gl.end);
            let c = b.w.add("IFCPOLYLINE", vec![A::refs([p0, p1])]);
            let ax = b.w.add("IFCGRIDAXIS", vec![A::S(n.0.clone()), A::R(c), A::B(true)]);
            if (gl.start[0] - gl.end[0]).abs() < 1e-9 {
                u.push(ax)
            } else {
                v.push(ax)
            }
        }
        let g = b.guid();
        let grid = b.w.add(
            "IFCGRID",
            vec![
                g,
                A::N,
                A::s("通り芯"),
                A::N,
                A::N,
                A::R(b.world),
                A::N,
                A::refs(u),
                A::refs(v),
                A::N,
                A::N,
            ],
        );
        b.count("IfcGrid");
        contained.entry(building).or_default().push(grid);
    }
    for (space, els) in contained {
        b.rel("IFCRELCONTAINEDINSPATIALSTRUCTURE", space, els);
    }
    b.finish(project)
}

/// LandXML の地形と線形を IFC 4.3(`IfcGeographicElement` の三角網と `IfcAlignment`)にする
pub fn export_civil(lx: &LandXml, project: &str) -> (String, Report) {
    let mut b = B::new(project);
    let _ = b.spatial(&[]);
    let site = b.site;
    let mut in_site = Vec::new();
    for (i, t) in lx.surfaces.iter().enumerate() {
        in_site.push(terrain(&mut b, t, i as u64));
    }
    for (i, a) in lx.alignments.iter().enumerate() {
        in_site.push(alignment(&mut b, a, i as u64));
    }
    if !in_site.is_empty() {
        b.rel("IFCRELCONTAINEDINSPATIALSTRUCTURE", site, in_site);
    }
    b.finish(project)
}

fn terrain(b: &mut B, t: &Tin, n: u64) -> u32 {
    let pts = A::L(t.points.iter().map(|p| A::reals(p)).collect());
    let list = b.w.add("IFCCARTESIANPOINTLIST3D", vec![pts, A::N]);
    let tris = A::L(
        t.triangles
            .iter()
            .map(|f| A::L(f.iter().map(|i| A::I(*i as i64 + 1)).collect()))
            .collect(),
    );
    let fs =
        b.w.add("IFCTRIANGULATEDFACESET", vec![A::R(list), A::N, A::N, tris, A::N]);
    let pds = b.shape(vec![(b.body, "Body", "Tessellation", vec![fs])]);
    b.count("IfcGeographicElement");
    let g = A::S(aux_guid(1_000_000 + n));
    b.w.add(
        "IFCGEOGRAPHICELEMENT",
        vec![
            g,
            A::N,
            A::S(t.name.clone()),
            A::N,
            A::N,
            A::R(b.world),
            A::R(pds),
            A::N,
            A::E("TERRAIN"),
        ],
    )
}

fn alignment(b: &mut B, a: &Alignment, n: u64) -> u32 {
    let tag = |b: &mut B, nm: String, params: A| {
        let g = b.guid();
        b.w.add(
            "IFCALIGNMENTSEGMENT",
            vec![g, A::N, A::S(nm), A::N, A::N, A::N, A::N, params],
        )
    };
    let mut hsegs = Vec::new();
    for (i, s) in a.segments.iter().enumerate() {
        let (start, r0, r1, ty) = match s {
            Seg::Line { start, .. } => (*start, 0.0, 0.0, "LINE"),
            Seg::Arc { start, radius, ccw, .. } => (
                *start,
                radius * if *ccw { 1.0 } else { -1.0 },
                radius * if *ccw { 1.0 } else { -1.0 },
                "CIRCULARARC",
            ),
            Seg::Spiral {
                start,
                radius_start,
                radius_end,
                ccw,
                ..
            } => {
                let sg = if *ccw { 1.0 } else { -1.0 };
                (*start, radius_start * sg, radius_end * sg, "CLOTHOID")
            }
        };
        let p = b.pt(&start);
        let hs = b.w.add(
            "IFCALIGNMENTHORIZONTALSEGMENT",
            vec![
                A::N,
                A::N,
                A::R(p),
                A::F(s.start_direction()),
                A::F(r0),
                A::F(r1),
                A::F(s.length()),
                A::N,
                A::E(ty),
            ],
        );
        hsegs.push(tag(b, format!("H{}", i + 1), A::R(hs)));
    }
    let g = b.guid();
    let horiz = b.w.add(
        "IFCALIGNMENTHORIZONTAL",
        vec![g, A::N, A::s("Horizontal"), A::N, A::N, A::N, A::N],
    );
    if !hsegs.is_empty() {
        b.rel("IFCRELNESTS", horiz, hsegs);
    }
    let mut nested = vec![horiz];
    if let Some(p) = a.profiles.first().filter(|p| p.pvis.len() >= 2) {
        let vsegs: Vec<u32> = vertical(&p.pvis, a.sta_start)
            .into_iter()
            .enumerate()
            .map(|(i, (s0, len, z0, g0, g1, r, ty))| {
                let vs = b.w.add(
                    "IFCALIGNMENTVERTICALSEGMENT",
                    vec![
                        A::N,
                        A::N,
                        A::F(s0),
                        A::F(len),
                        A::F(z0),
                        A::F(g0),
                        A::F(g1),
                        A::F(r),
                        A::E(ty),
                    ],
                );
                tag(b, format!("V{}", i + 1), A::R(vs))
            })
            .collect();
        let g = b.guid();
        let vert = b.w.add(
            "IFCALIGNMENTVERTICAL",
            vec![g, A::N, A::S(p.name.clone()), A::N, A::N, A::N, A::N],
        );
        b.rel("IFCRELNESTS", vert, vsegs);
        nested.push(vert);
    }
    b.count("IfcAlignment");
    let g = A::S(aux_guid(2_000_000 + n));
    let al = b.w.add(
        "IFCALIGNMENT",
        vec![
            g,
            A::N,
            A::S(a.name.clone()),
            A::N,
            A::N,
            A::R(b.world),
            A::N,
            A::E("NOTDEFINED"),
        ],
    );
    b.rel("IFCRELNESTS", al, nested);
    al
}

/// PVI の列から縦断の区間(始点の距離程・水平長・始点の高さ・始点の勾配・終点の勾配・半径・種類)
#[allow(clippy::type_complexity)]
pub(crate) fn vertical(p: &[Pvi], sta0: f64) -> Vec<(f64, f64, f64, f64, f64, f64, &'static str)> {
    let grade = |i: usize| (p[i + 1].elevation - p[i].elevation) / (p[i + 1].station - p[i].station);
    let mut out = Vec::new();
    let (mut s, mut z) = (p[0].station, p[0].elevation);
    for i in 0..p.len() - 1 {
        let g0 = grade(i);
        let next = &p[i + 1];
        let last = i + 2 == p.len();
        let half = if last { 0.0 } else { next.curve / 2.0 };
        let s_end = next.station - half;
        if s_end - s > 1e-9 {
            out.push((s - sta0, s_end - s, z, g0, g0, 0.0, "CONSTANTGRADIENT"));
        }
        z += g0 * (s_end - s);
        s = s_end;
        if !last && next.curve > 0.0 {
            let g1 = grade(i + 1);
            let r = if (g1 - g0).abs() > 1e-12 {
                next.curve / (g1 - g0)
            } else {
                0.0
            };
            out.push((s - sta0, next.curve, z, g0, g1, r, "PARABOLICARC"));
            z += (g0 + g1) / 2.0 * next.curve;
            s += next.curve;
        }
    }
    out
}
