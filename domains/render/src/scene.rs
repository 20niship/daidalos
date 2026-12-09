//! ドキュメントの形状(共有メッシュ + 変換)からパストレーサのシーンを作る。マテリアルは要素の種類ごとの既定を `Appearance` で上書きする。

use std::collections::HashMap;

use daidalos_core::components::{Category, Kind};
use daidalos_core::{Document, ElementId};
use daidalos_geom::{Aabb, Geom, Geometry};

use crate::trace::{Builder, Camera, Mat, Sky, V3, norm};
use crate::{Appearance, RenderSettings};

fn default_mat(k: Option<Kind>, id: ElementId) -> Mat {
    let m = |c: V3, rough, metal| Mat { color: c, rough, metal };
    match k {
        Some(Kind::Wall) => m([0.80, 0.82, 0.84], 0.85, 0.0),
        Some(Kind::Roof) => m([0.72, 0.74, 0.76], 0.7, 0.1),
        Some(Kind::Slab) => m([0.55, 0.55, 0.55], 0.9, 0.0),
        Some(Kind::Column) => m([0.36, 0.40, 0.45], 0.5, 0.4),
        Some(Kind::Beam | Kind::Brace) => m([0.45, 0.50, 0.56], 0.5, 0.4),
        Some(Kind::Equipment) => [
            m([0.78, 0.18, 0.16], 0.45, 0.1),
            m([0.20, 0.40, 0.70], 0.45, 0.1),
            m([0.86, 0.70, 0.18], 0.5, 0.1),
            m([0.28, 0.30, 0.32], 0.4, 0.3),
        ][(id.0 % 4) as usize],
        Some(Kind::Duct) => m([0.70, 0.72, 0.75], 0.35, 0.7),
        Some(Kind::Pipe) => m([0.20, 0.50, 0.80], 0.4, 0.3),
        Some(Kind::Opening) => m([0.50, 0.56, 0.62], 0.5, 0.2),
        _ => m([0.70, 0.70, 0.70], 0.8, 0.0),
    }
}

/// モデル全体の外接箱(形状のある要素)
pub fn bounds(doc: &Document) -> Aabb {
    doc.query::<&Geometry>()
        .iter()
        .fold(Aabb::EMPTY, |b, g| b.union(&g.bounds))
}

/// シーンを作る。形状がなければ None
pub fn build_scene(doc: &Document, geom: &Geom) -> Option<crate::trace::Scene> {
    let apps: HashMap<String, Appearance> = doc
        .query::<&Appearance>()
        .iter()
        .map(|a| (a.key.clone(), a.clone()))
        .collect();
    let mut b = Builder::default();
    let mut cache: HashMap<(Option<Kind>, String, u64), u32> = HashMap::new();
    let mut rows: Vec<(ElementId, &Geometry)> = doc
        .query::<(&ElementId, &Geometry)>()
        .iter()
        .map(|(i, g)| (*i, g))
        .collect();
    rows.sort_by_key(|r| r.0);
    for (id, g) in rows {
        let Some(mesh) = geom.library.get(g.mesh) else { continue };
        let kind = doc.get::<Kind>(id).copied();
        let cat = doc.get::<Category>(id).map(|c| c.0.clone()).unwrap_or_default();
        let kname = kind.map(|k| format!("{k:?}")).unwrap_or_default();
        let ap = apps.get(&kname).or_else(|| apps.get(&cat));
        let key = (
            kind,
            cat.clone(),
            if matches!(kind, Some(Kind::Equipment)) {
                id.0 % 4
            } else {
                0
            },
        );
        let mat = *cache.entry(key).or_insert_with(|| {
            b.material(match ap {
                Some(a) => Mat {
                    color: a.color,
                    rough: a.rough,
                    metal: a.metal,
                },
                None => default_mat(kind, id),
            })
        });
        for t in &mesh.triangles {
            let p = |i: u32| {
                let q = g.transform.point(mesh.positions[i as usize]);
                [q[0] as f32, q[1] as f32, q[2] as f32]
            };
            b.triangle(p(t[0]), p(t[1]), p(t[2]), mat);
        }
    }
    if b.is_empty() {
        return None;
    }
    // 地面(全体の外接箱より十分広く)
    let bb = bounds(doc);
    let c = [(bb.min[0] + bb.max[0]) / 2.0, (bb.min[1] + bb.max[1]) / 2.0];
    let r = (bb.max[0] - bb.min[0]).hypot(bb.max[1] - bb.min[1]) * 6.0 + 200.0;
    let gm = b.material(Mat {
        color: [0.46, 0.50, 0.42],
        rough: 0.95,
        metal: 0.0,
    });
    let z = bb.min[2] as f32 - 0.02;
    let g = |dx: f64, dy: f64| [(c[0] + dx) as f32, (c[1] + dy) as f32, z];
    b.triangle(g(-r, -r), g(r, -r), g(r, r), gm);
    b.triangle(g(-r, -r), g(r, r), g(-r, r), gm);
    Some(b.build())
}

/// 空と太陽(日時と緯度経度から)
pub fn sky_of(s: &RenderSettings) -> Sky {
    let doy = daidalos_env::sun::day_of_year(s.month, s.day);
    let solar = daidalos_env::sun::solar_time(s.hour, s.lon, doy);
    let d = daidalos_env::sun::direction(s.lat, daidalos_env::sun::declination(doy), solar);
    let sun = norm([d[0] as f32, d[1] as f32, d[2] as f32]);
    let up = sun[2] > 0.02;
    let (horizon, zenith, e) = match s.sky.as_str() {
        "曇天" => ([0.62, 0.64, 0.68], [0.50, 0.53, 0.58], 0.0),
        "夕景" => ([1.0, 0.62, 0.36], [0.22, 0.30, 0.58], 2.0),
        _ => (
            [0.76, 0.86, 0.97],
            [0.20, 0.44, 0.86],
            4.0 * sun[2].clamp(0.0, 1.0).sqrt(),
        ),
    };
    let dim = if up { 1.0 } else { 0.04 };
    // 照明: 太陽のみ = 空の明るさを落とす / 人工 = 太陽なしの均一な環境光
    let (sun_e, dim, horizon, zenith) = match s.lighting.as_str() {
        "太陽のみ" => (if up { e } else { 0.0 }, dim * 0.15, horizon, zenith),
        "人工" => (0.0, 1.0, [0.8; 3], [0.7; 3]),
        _ => (if up { e } else { 0.0 }, dim, horizon, zenith),
    };
    Sky {
        sun,
        sun_e,
        horizon: horizon.map(|v: f32| v * dim),
        zenith: zenith.map(|v: f32| v * dim),
        exposure: s.exposure as f32,
        bg: (s.background == "単色").then_some([0.85; 3]),
    }
}

/// 種類ごとの既定のカメラ。外観は南東の斜め上、鳥瞰は真上に近い高さ、内観は室内の目の高さ
pub fn camera_default(kind: &str, b: &Aabb) -> Camera3 {
    let c = [
        (b.min[0] + b.max[0]) / 2.0,
        (b.min[1] + b.max[1]) / 2.0,
        (b.min[2] + b.max[2]) / 2.0,
    ];
    let ext = [b.max[0] - b.min[0], b.max[1] - b.min[1], b.max[2] - b.min[2]];
    let r = ext[0].hypot(ext[1]).max(ext[2]);
    match kind {
        "内観" => Camera3 {
            pos: [b.min[0] + ext[0] * 0.12, b.min[1] + ext[1] * 0.3, b.min[2] + 1.6],
            target: [c[0] + ext[0] * 0.2, c[1], b.min[2] + 2.4],
            focal: 20.0,
        },
        "鳥瞰" => Camera3 {
            pos: [c[0] + r * 0.45, c[1] - r * 0.75, b.max[2] + r * 0.85],
            target: [c[0], c[1], b.min[2]],
            focal: 24.0,
        },
        _ => Camera3 {
            pos: [c[0] + r * 0.62, c[1] - r * 0.78, b.min[2] + r * 0.33],
            target: [c[0], c[1], b.min[2] + ext[2] * 0.4],
            focal: 28.0,
        },
    }
}

pub struct Camera3 {
    pub pos: [f64; 3],
    pub target: [f64; 3],
    pub focal: f64,
}

pub(crate) fn to_camera(c: &crate::Camera) -> Camera {
    Camera {
        pos: c.pos.map(|v| v as f32),
        target: c.target.map(|v| v as f32),
        focal: c.focal as f32,
    }
}
