//! リンク(外部ファイルの参照)と座標系。IFC・DXF・DWG を文書へ取り込み、再読込・アンロード・削除・パス種別の変更ができる。
//! リンク先の形状は子要素(`LinkOf`)として文書に持つので、アンロード・削除は子要素を消すだけで Undo できる。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use daidalos_core::bevy_ecs;
use daidalos_core::bevy_ecs::component::Component;
use daidalos_core::{Document, ElementId};
use daidalos_geom::Geometry;
use serde::{Deserialize, Serialize};

use crate::ImportedMesh;

/// 取り込み 1 件(リンク管理の 1 行)
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Link {
    /// "ifc" / "dxf" / "dwg"
    pub kind: String,
    /// `path_type` に従って保存したパス("none" は空)
    pub path: String,
    /// "absolute" / "relative" / "none"
    pub path_type: String,
    /// "loaded" / "unloaded" / "missing"
    pub state: String,
    /// 取り込んだ要素・図形の数
    pub count: usize,
    pub opts: ImportOpts,
    /// 変換できなかった要素(「IFCxxx × 個数」など)
    pub skipped: Vec<String>,
}

/// 子要素(リンク先の形状)が親のリンクを指す
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkOf(pub u64);

/// DXF・DWG のリンクの線(平面図に重ねる)。座標は m・配置済み
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LinkLines {
    pub layer: String,
    pub color: [f32; 4],
    pub lines: Vec<[[f64; 2]; 2]>,
}

/// 取込時の配置・単位
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ImportOpts {
    /// "origin"(ファイルの座標のまま)/ "center"(外接箱の中心を原点へ)/ "base"(プロジェクト基準点へ)/ "survey"(測量点へ)/ "manual"
    pub placement: String,
    pub offset: [f64; 3],
    /// 度。Z 軸まわり
    pub rotation: f64,
    /// "m" / "mm" / "cm" / "ft" / "in"(ファイルの長さの単位)
    pub unit: String,
}

impl Default for ImportOpts {
    fn default() -> Self {
        Self {
            placement: "origin".into(),
            offset: [0.0; 3],
            rotation: 0.0,
            unit: "m".into(),
        }
    }
}

/// プロジェクトの座標系(文書に 1 つ)。測量点・プロジェクト基準点は CRS の座標(m)
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GeoRef {
    pub epsg: u32,
    pub crs_name: String,
    /// 測量点(東・北・標高)
    pub survey: [f64; 3],
    /// プロジェクト基準点(東・北・標高)
    pub base: [f64; 3],
    /// 真北の角度(度。プロジェクトの +Y から時計回り)
    pub true_north: f64,
    /// プロジェクトの表示単位
    pub unit: String,
}

impl Default for GeoRef {
    fn default() -> Self {
        Self {
            epsg: 6677,
            crs_name: "JGD2011 / 平面直角座標系 IX 系".into(),
            survey: [0.0; 3],
            base: [0.0; 3],
            true_north: 0.0,
            unit: "mm".into(),
        }
    }
}

pub const UNITS: [&str; 5] = ["m", "mm", "cm", "ft", "in"];
pub const PLACEMENTS: [(&str, &str); 5] = [
    ("origin", "自動 - 原点から原点"),
    ("center", "自動 - 中心から原点"),
    ("base", "プロジェクト基準点"),
    ("survey", "測量点(共有座標)"),
    ("manual", "手動(オフセット指定)"),
];

pub fn unit_scale(u: &str) -> Option<f64> {
    Some(match u {
        "m" => 1.0,
        "mm" => 0.001,
        "cm" => 0.01,
        "ft" => 0.3048,
        "in" => 0.0254,
        _ => return None,
    })
}

/// 拡張子から種類("ifc" / "dxf" / "dwg" / "las"・"ply"・"e57" は点群)
pub fn kind_of_path(p: &str) -> Option<&'static str> {
    match Path::new(p).extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "ifc" => Some("ifc"),
        "dxf" => Some("dxf"),
        "dwg" => Some("dwg"),
        "las" | "ply" | "e57" => Some("pointcloud"),
        "xml" => Some("landxml"),
        _ => None,
    }
}

pub fn georef(doc: &Document) -> Option<(ElementId, GeoRef)> {
    doc.query::<(&ElementId, &GeoRef)>()
        .iter()
        .next()
        .map(|(i, g)| (*i, g.clone()))
}

/// リンク一覧(要素番号の順)
pub fn links(doc: &Document) -> Vec<(ElementId, Link)> {
    let mut v: Vec<_> = doc
        .query::<(&ElementId, &Link)>()
        .iter()
        .map(|(i, l)| (*i, l.clone()))
        .collect();
    v.sort_by_key(|x| x.0);
    v
}

/// 親リンクの子要素
pub fn children(doc: &Document, id: ElementId) -> Vec<ElementId> {
    let mut v: Vec<_> = doc
        .query::<(&ElementId, &LinkOf)>()
        .iter()
        .filter(|(_, o)| o.0 == id.0)
        .map(|(i, _)| *i)
        .collect();
    v.sort();
    v
}

/// 保存してあるパスを実パスにする(相対は `base`(プロジェクトのフォルダ)から)
pub fn resolve(l: &Link, base: Option<&Path>) -> Option<PathBuf> {
    match l.path_type.as_str() {
        "none" => None,
        "relative" => Some(base.map_or_else(|| PathBuf::from(&l.path), |b| b.join(&l.path))),
        _ => Some(PathBuf::from(&l.path)),
    }
}

/// `path_type` に従う保存用のパス
pub fn stored_path(abs: &Path, path_type: &str, base: Option<&Path>) -> String {
    match (path_type, base) {
        ("none", _) => String::new(),
        ("relative", Some(b)) => relative(abs, b).to_string_lossy().into_owned(),
        _ => abs.to_string_lossy().into_owned(),
    }
}

fn relative(abs: &Path, base: &Path) -> PathBuf {
    let (a, b): (Vec<_>, Vec<_>) = (abs.components().collect(), base.components().collect());
    let n = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let mut p = PathBuf::new();
    for _ in n..b.len() {
        p.push("..");
    }
    for c in &a[n..] {
        p.push(c);
    }
    p
}

/// 読み込んだ形状 1 つ(子要素になる)
pub struct Part {
    pub name: String,
    pub category: String,
    pub body: Body,
}

pub enum Body {
    Mesh(Vec<[f64; 3]>, Vec<[u32; 3]>),
    Lines(Vec<[[f64; 2]; 2]>, [f32; 4]),
}

/// ファイルから読んだ結果(配置前)
pub struct Loaded {
    pub parts: Vec<Part>,
    pub skipped: Vec<String>,
}

fn aabb(parts: &[Part]) -> Option<([f64; 3], [f64; 3])> {
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    let mut grow = |p: [f64; 3]| {
        for k in 0..3 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    };
    for p in parts {
        match &p.body {
            Body::Mesh(v, _) => v.iter().for_each(|q| grow(*q)),
            Body::Lines(l, _) => l.iter().flatten().for_each(|q| grow([q[0], q[1], 0.0])),
        }
    }
    (lo[0].is_finite()).then_some((lo, hi))
}

/// 単位・回転・配置を掛けた位置の写像を作る(外接箱は単位・回転を掛けたあとで測る)
pub fn place(parts: &mut [Part], o: &ImportOpts, geo: Option<&GeoRef>) -> Result<(), String> {
    let s = unit_scale(&o.unit).ok_or_else(|| format!("単位 {} は使えません({})", o.unit, UNITS.join("・")))?;
    let (sn, cs) = o.rotation.to_radians().sin_cos();
    let tf = |p: [f64; 3]| {
        let q = [p[0] * s, p[1] * s, p[2] * s];
        [q[0] * cs - q[1] * sn, q[0] * sn + q[1] * cs, q[2]]
    };
    for p in parts.iter_mut() {
        match &mut p.body {
            Body::Mesh(v, _) => v.iter_mut().for_each(|q| *q = tf(*q)),
            Body::Lines(l, _) => l.iter_mut().flatten().for_each(|q| {
                let r = tf([q[0], q[1], 0.0]);
                *q = [r[0], r[1]];
            }),
        }
    }
    let off = match o.placement.as_str() {
        "origin" => [0.0; 3],
        "center" => aabb(parts).map_or([0.0; 3], |(lo, hi)| {
            [-(lo[0] + hi[0]) / 2.0, -(lo[1] + hi[1]) / 2.0, -lo[2]]
        }),
        "base" => geo.map_or([0.0; 3], |g| g.base),
        "survey" => geo.map_or([0.0; 3], |g| g.survey),
        "manual" => o.offset,
        p => return Err(format!("配置 {p} は使えません")),
    };
    for p in parts.iter_mut() {
        match &mut p.body {
            Body::Mesh(v, _) => v.iter_mut().for_each(|q| (0..3).for_each(|k| q[k] += off[k])),
            Body::Lines(l, _) => l.iter_mut().flatten().for_each(|q| (0..2).for_each(|k| q[k] += off[k])),
        }
    }
    Ok(())
}

fn count(m: &BTreeMap<String, usize>) -> Vec<String> {
    m.iter().map(|(k, n)| format!("{k} × {n}")).collect()
}

/// IFC を読む。形状を持つ要素ごとに 1 つの `Part`(全体座標の三角形メッシュ)
pub fn read_ifc(path: &Path) -> Result<Loaded, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let imp = crate::import::import_ifc(&text).map_err(|e| e.to_string())?;
    let rep = imp.report;
    let (doc, geom) = crate::import::derive_geometry(imp.doc);
    let mut parts = Vec::new();
    let mut ids = doc.elements();
    ids.sort();
    for id in ids {
        let name = doc
            .get::<daidalos_core::components::Name>(id)
            .map_or(format!("#{}", id.0), |n| n.0.clone());
        let cat = doc
            .get::<crate::IfcType>(id)
            .map(|t| t.class.clone())
            .or_else(|| doc.get::<daidalos_core::components::Kind>(id).map(|k| format!("{k:?}")))
            .unwrap_or_default();
        let (pos, tri) = if let Some(m) = doc.get::<ImportedMesh>(id) {
            (m.positions.clone(), m.triangles.clone())
        } else if let Some(g) = doc.get::<Geometry>(id) {
            let Some(m) = geom.library.get(g.pending.unwrap_or(g.mesh)) else {
                continue;
            };
            (
                m.positions.iter().map(|p| g.transform.point(*p)).collect(),
                m.triangles.clone(),
            )
        } else {
            continue;
        };
        if !tri.is_empty() {
            parts.push(Part {
                name,
                category: cat,
                body: Body::Mesh(pos, tri),
            });
        }
    }
    let mut skipped = count(
        &rep.unsupported
            .iter()
            .map(|(k, v)| (format!("未対応 {k}"), *v))
            .collect(),
    );
    skipped.extend(rep.warnings);
    Ok(Loaded { parts, skipped })
}

/// DXF・DWG を読む。レイヤごとに 1 つの `Part`(線)。座標は図面単位のまま(`place` で単位を掛ける)
pub fn read_cad(path: &Path, dwg: bool) -> Result<Loaded, String> {
    use daidalos_view::drawing::Shape;
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let cad = if dwg {
        crate::cad::read_dwg(bytes)?
    } else {
        crate::cad::read_dxf(bytes)?
    };
    let (d, rep) = crate::cad::drawing_from_cad(&cad);
    let mut lines: Vec<[[f64; 2]; 2]> = Vec::new();
    let mut color = [0.1, 0.1, 0.1, 1.0];
    let mut dropped = 0usize;
    for it in &d.items {
        color = it.color;
        match &it.shape {
            Shape::Line { a, b, .. } => lines.push([*a, *b]),
            Shape::Circle { c, r, .. } => {
                let n = 32;
                for i in 0..n {
                    let (a0, a1) = (
                        std::f64::consts::TAU * i as f64 / n as f64,
                        std::f64::consts::TAU * (i + 1) as f64 / n as f64,
                    );
                    lines.push([
                        [c[0] + r * a0.cos(), c[1] + r * a0.sin()],
                        [c[0] + r * a1.cos(), c[1] + r * a1.sin()],
                    ]);
                }
            }
            Shape::Fill { rings, .. } => {
                for r in rings {
                    for i in 0..r.len() {
                        lines.push([r[i], r[(i + 1) % r.len()]]);
                    }
                }
            }
            Shape::Text { .. } => dropped += 1,
        }
    }
    let mut skipped = count(&rep.skipped.iter().map(|(k, v)| (format!("未対応 {k}"), *v)).collect());
    if dropped > 0 {
        skipped.push(format!("文字(リンクでは表示しない) × {dropped}"));
    }
    let parts = vec![Part {
        name: format!("{} の図形", path.file_name().and_then(|s| s.to_str()).unwrap_or("")),
        category: "DXF/DWG".into(),
        body: Body::Lines(lines, color),
    }];
    Ok(Loaded { parts, skipped })
}

pub fn read(path: &Path, kind: &str) -> Result<Loaded, String> {
    match kind {
        "ifc" => read_ifc(path),
        "dxf" => read_cad(path, false),
        "dwg" => read_cad(path, true),
        k => Err(format!("{k} はリンクできません(IFC・DXF・DWG)")),
    }
}

/// 子要素を作る(`add` は親の要素から子を作る関数)。`place` 済みの `Loaded` を文書に入れる
pub fn spawn_parts(
    cx: &mut daidalos_command::Exec<'_>,
    parent: ElementId,
    parts: Vec<Part>,
) -> Result<usize, daidalos_command::CommandError> {
    let n = parts.len();
    for p in parts {
        let id = cx.create(None, &p.name, &p.category, None)?;
        cx.set(id, LinkOf(parent.0))?;
        match p.body {
            Body::Mesh(positions, triangles) => cx.set(
                id,
                ImportedMesh {
                    class: p.category.to_ascii_uppercase(),
                    positions,
                    triangles,
                },
            )?,
            Body::Lines(lines, color) => cx.set(
                id,
                LinkLines {
                    layer: p.category,
                    color,
                    lines,
                },
            )?,
        }
    }
    Ok(n)
}

/// DXF・DWG のリンクの線を平面図の項目にする(`scale` は縮尺の分母。線の太さは紙の 0.18 mm)
pub fn plan_items(doc: &Document, scale: f64) -> Vec<daidalos_view::Item> {
    let mut d = daidalos_view::Drawing::default();
    for (_, l) in doc.query::<(&ElementId, &LinkLines)>().iter() {
        for [a, b] in &l.lines {
            d.line(None, l.color, *a, *b, 0.18 * scale / 1000.0);
        }
    }
    d.items
}
