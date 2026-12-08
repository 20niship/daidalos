//! 描画用にドキュメントから集めた要素の一覧と、共有メッシュの GPU 用の形(面の頂点と輪郭線)。

use std::collections::HashMap;

use daidalos_core::components::{Category, GridLine, Level, System};
use daidalos_core::{Document, ElementId};
use daidalos_geom::{Aabb, Geometry, Mesh, MeshKey};

pub struct SceneItem {
    pub id: ElementId,
    /// `Scene::meshes` の添字
    pub slot: u32,
    /// 行優先 3 行 4 列
    pub transform: [[f32; 4]; 3],
    pub bounds: Aabb,
    /// `Scene::categories` の添字
    pub category: u16,
    /// `Scene::levels` の添字(0 = フロアなし)
    pub level: u16,
    /// `Scene::systems` の添字(0 = 系統なし)
    pub system: u16,
    /// 色の上書き(解析結果の色分け)
    pub tint: Option<[f32; 4]>,
}

/// ドキュメントが変わったときだけ作り直す
pub struct Scene {
    pub items: Vec<SceneItem>,
    pub meshes: Vec<MeshKey>,
    pub categories: Vec<String>,
    /// 先頭は「なし」。属性の表引き用(`SceneItem::level`)
    pub levels: Vec<Option<ElementId>>,
    /// 先頭は「なし」(空文字)
    pub systems: Vec<String>,
    /// 添字ごとの要素数(カテゴリ・フロア・系統。パネルの件数表示用)
    pub category_counts: Vec<u32>,
    pub level_counts: Vec<u32>,
    pub system_counts: Vec<u32>,
    /// 添字ごとの表示色(sRGB。系統の添字 0 は色なし)。`base_color` の表引き用
    pub category_colors: Vec<[f32; 4]>,
    pub system_colors: Vec<[f32; 4]>,
    pub bounds: Aabb,
    pub grids: Vec<(ElementId, GridLine)>,
    /// 床に重ねる領域(保守エリアなど)。凸多角形
    pub zones: Vec<Vec<[f64; 2]>>,
    /// 作るたびに増える番号。GPU 側の常駐データ(`Renderer`)がシーンの作り直しを見分ける
    pub rev: u64,
}

static REV: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

impl Scene {
    pub fn build(doc: &Document) -> Scene {
        let mut s = Scene {
            items: Vec::new(),
            meshes: Vec::new(),
            categories: Vec::new(),
            levels: vec![None],
            systems: vec![String::new()],
            category_counts: Vec::new(),
            level_counts: vec![0],
            system_counts: vec![0],
            category_colors: Vec::new(),
            system_colors: vec![[0.0; 4]],
            bounds: Aabb::EMPTY,
            grids: Vec::new(),
            zones: Vec::new(),
            rev: REV.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        };
        let mut slots: HashMap<MeshKey, u32> = HashMap::new();
        let mut cats: HashMap<&str, u16> = HashMap::new();
        let mut lvls: HashMap<ElementId, u16> = HashMap::new();
        let mut syss: HashMap<&str, u16> = HashMap::new();
        let mut rows: Vec<(ElementId, &Geometry)> = doc
            .query::<(&ElementId, &Geometry)>()
            .iter()
            .map(|(i, g)| (*i, g))
            // 外接箱が有限でない形状は描かず、全体の bounds を壊さない
            .filter(|(_, g)| g.bounds.min.iter().chain(&g.bounds.max).all(|v| v.is_finite()))
            .collect();
        // 同じ入力なら同じ並び(描画結果を比べられるように)
        rows.sort_by_key(|r| r.0);
        for (id, g) in rows {
            let n = slots.len() as u32;
            let slot = *slots.entry(g.mesh).or_insert_with(|| {
                s.meshes.push(g.mesh);
                n
            });
            let c = doc.get::<Category>(id).map_or("", |c| c.0.as_str());
            let n = cats.len() as u16;
            let category = *cats.entry(c).or_insert_with(|| {
                s.categories.push(c.to_string());
                s.category_colors.push(daidalos_view::category_color(c));
                s.category_counts.push(0);
                n
            });
            s.category_counts[category as usize] += 1;
            // 添字は u16。多すぎる分は「なし」に寄せる(個々のフロア・系統は数十まで)
            let level = match doc.get::<Level>(id) {
                Some(l) => {
                    let n = lvls.len() as u16 + 1;
                    *lvls.entry(l.0).or_insert_with(|| {
                        s.levels.push(Some(l.0));
                        s.level_counts.push(0);
                        n
                    })
                }
                None => 0,
            };
            s.level_counts[level as usize] += 1;
            let system = match doc.get::<System>(id) {
                Some(y) => {
                    let n = syss.len() as u16 + 1;
                    *syss.entry(y.0.as_str()).or_insert_with(|| {
                        s.systems.push(y.0.clone());
                        s.system_colors.push(daidalos_view::system_color(&y.0));
                        s.system_counts.push(0);
                        n
                    })
                }
                None => 0,
            };
            s.system_counts[system as usize] += 1;
            s.bounds = s.bounds.union(&g.bounds);
            s.items.push(SceneItem {
                id,
                slot,
                transform: g.transform.0.map(|r| r.map(|v| v as f32)),
                bounds: g.bounds,
                category,
                level,
                system,
                tint: doc.get::<daidalos_core::components::Tint>(id).map(|t| t.0),
            });
        }
        s.grids = doc
            .query::<(&ElementId, &GridLine)>()
            .iter()
            .map(|(i, g)| (*i, *g))
            .collect();
        s.grids.sort_by_key(|g| g.0);
        let mut z: Vec<_> = doc
            .query::<(&ElementId, &daidalos_core::components::Zone)>()
            .iter()
            .map(|(i, z)| (*i, z.0.clone()))
            .collect();
        z.sort_by_key(|z| z.0);
        s.zones = z.into_iter().map(|z| z.1).collect();
        s
    }

    /// 要素の基本色(sRGB)。系統があれば系統色、なければカテゴリ色。選択・`tint` はこの上に重ねる
    pub fn base_color(&self, it: &SceneItem) -> [f32; 4] {
        if it.system > 0 {
            self.system_colors[it.system as usize]
        } else {
            self.category_colors[it.category as usize]
        }
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

/// 面は三角形ごとの法線(平らな陰影)で頂点を分け、輪郭線は折れ角 25° 以上か縁の辺
pub fn gpu_geometry(m: &Mesh) -> (Vec<[f32; 6]>, Vec<[f32; 3]>) {
    let p = |i: u32| m.positions[i as usize];
    let mut faces = Vec::with_capacity(m.triangles.len() * 3);
    let mut normals = Vec::with_capacity(m.triangles.len());
    for t in &m.triangles {
        let [a, b, c] = t.map(p);
        let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let n = [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ];
        let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt().max(1e-30);
        let n = n.map(|x| x / l);
        normals.push(n);
        for q in [a, b, c] {
            faces.push([
                q[0] as f32,
                q[1] as f32,
                q[2] as f32,
                n[0] as f32,
                n[1] as f32,
                n[2] as f32,
            ]);
        }
    }
    // 同じ位置の頂点を同一視して辺に面を集める
    let key = |q: [f64; 3]| q.map(|v| (v * 1e5).round() as i64);
    type Edge = ([i64; 3], [i64; 3]);
    let mut edges: HashMap<Edge, (u32, u32, Vec<usize>)> = HashMap::new();
    for (ti, t) in m.triangles.iter().enumerate() {
        for k in 0..3 {
            let (i, j) = (t[k], t[(k + 1) % 3]);
            let (ki, kj) = (key(p(i)), key(p(j)));
            let e = if ki < kj { (ki, kj) } else { (kj, ki) };
            edges.entry(e).or_insert((i, j, Vec::new())).2.push(ti);
        }
    }
    let cos = 25f64.to_radians().cos();
    let mut lines = Vec::new();
    let mut keys: Vec<_> = edges.into_values().collect();
    keys.sort_by_key(|e| (e.0, e.1));
    for (i, j, ts) in keys {
        let feature = match ts[..] {
            [a, b] => {
                let (na, nb) = (normals[a], normals[b]);
                na[0] * nb[0] + na[1] * nb[1] + na[2] * nb[2] < cos
            }
            _ => true,
        };
        if feature {
            for q in [p(i), p(j)] {
                lines.push([q[0] as f32, q[1] as f32, q[2] as f32]);
            }
        }
    }
    (faces, lines)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn box_has_12_edges() {
        let b = Aabb {
            min: [0.0; 3],
            max: [1.0, 2.0, 3.0],
        };
        let (f, l) = gpu_geometry(&Mesh::cuboid(&b));
        assert_eq!(f.len(), 36);
        assert_eq!(l.len(), 24);
    }

    #[test]
    fn factory2_scene() {
        let (doc, _, _) = daidalos_testkit::factory2_with_geometry(None);
        let s = Scene::build(&doc);
        // 柱 45 + 大梁 76 + 外壁 24 + 設備 14 + 配管 2
        assert_eq!(s.len(), 161);
        assert_eq!(s.grids.len(), 14);
        assert!(s.meshes.len() < s.len());
        assert_eq!(s.category_counts.iter().sum::<u32>() as usize, s.len());
        assert_eq!(s.level_counts.iter().sum::<u32>() as usize, s.len());
        assert_eq!(s.system_counts.iter().sum::<u32>() as usize, s.len());
        // 配管 2 本は系統を持つ
        assert!(s.systems.len() > 1 && s.system_counts[0] < s.len() as u32);
    }
}
