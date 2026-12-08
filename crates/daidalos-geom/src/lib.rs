//! 形状の段 A・B と BVH・断面・干渉(`docs/design/geometry-tiers.md`)。長さは m、干渉量だけ mm。

pub mod bend;
pub mod bvh;
pub mod clash;
pub mod profile;
mod regen;
pub mod section;
pub mod tier_a;
pub mod tier_b;

use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::sync::{Arc, RwLock};

use serde::{Deserialize, Serialize};

pub use profile::Profile;
pub use regen::{Geom, GeomError, Geometry, MeshBuilder, Recipe, Spec, SpecFn, TierCSink, register};

/// 形状を作った段
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Tier {
    A,
    B,
    C,
}

/// 表示の詳細度。遠景は外接箱、近景は断面形状
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Lod {
    Box,
    Detail,
}

impl Lod {
    /// 画面上の大きさの目安(大きさ / 視点からの距離)で選ぶ
    // ponytail: 閾値は固定。M3 で描画負荷を見て設定にする
    pub fn for_view(size: f64, distance: f64) -> Lod {
        if size < distance * 0.01 { Lod::Box } else { Lod::Detail }
    }
}

/// 三角形メッシュ。三角形は外から見て反時計回り
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mesh {
    pub positions: Vec<[f64; 3]>,
    pub triangles: Vec<[u32; 3]>,
}

impl Mesh {
    pub fn bounds(&self) -> Aabb {
        let mut b = Aabb::EMPTY;
        for p in &self.positions {
            b.add(*p);
        }
        b
    }

    /// 体積(閉じたメッシュのとき)
    pub fn volume(&self) -> f64 {
        self.triangles
            .iter()
            .map(|t| {
                let [a, b, c] = t.map(|i| self.positions[i as usize]);
                dot(a, cross(b, c)) / 6.0
            })
            .sum()
    }

    /// 変換 `t` で置いたときの体積(段 A は単位長のメッシュに長さを掛けた変換で置く)
    pub fn volume_in(&self, t: &Affine) -> f64 {
        self.volume() * t.det().abs()
    }

    /// 三角形の頂点(変換後)
    pub fn triangle(&self, i: usize, t: &Affine) -> [[f64; 3]; 3] {
        self.triangles[i].map(|k| t.point(self.positions[k as usize]))
    }

    /// `mesh_cache` に入れるバイト列: 頂点数・三角形数(u32 LE)、座標(f64 LE)、添字(u32 LE)
    pub fn encode(&self) -> Vec<u8> {
        let mut b = Vec::with_capacity(8 + self.positions.len() * 24 + self.triangles.len() * 12);
        b.extend((self.positions.len() as u32).to_le_bytes());
        b.extend((self.triangles.len() as u32).to_le_bytes());
        for v in self.positions.iter().flatten() {
            b.extend(v.to_le_bytes());
        }
        for i in self.triangles.iter().flatten() {
            b.extend(i.to_le_bytes());
        }
        b
    }

    pub fn decode(b: &[u8]) -> Option<Mesh> {
        let u32_at = |o: usize| Some(u32::from_le_bytes(b.get(o..o + 4)?.try_into().ok()?));
        let f64_at = |o: usize| Some(f64::from_le_bytes(b.get(o..o + 8)?.try_into().ok()?));
        let (nv, nt) = (u32_at(0)? as usize, u32_at(4)? as usize);
        if b.len() != 8 + nv * 24 + nt * 12 {
            return None;
        }
        let positions = (0..nv)
            .map(|i| Some([f64_at(8 + i * 24)?, f64_at(16 + i * 24)?, f64_at(24 + i * 24)?]))
            .collect::<Option<Vec<_>>>()?;
        let o = 8 + nv * 24;
        let triangles = (0..nt)
            .map(|i| Some([u32_at(o + i * 12)?, u32_at(o + i * 12 + 4)?, u32_at(o + i * 12 + 8)?]))
            .collect::<Option<Vec<_>>>()?;
        if triangles.iter().flatten().any(|&i| i as usize >= nv) {
            return None;
        }
        Some(Mesh { positions, triangles })
    }

    /// 外接箱の 12 三角形メッシュ(LOD の遠景、段 C の計算中の代替形状)
    pub fn cuboid(b: &Aabb) -> Mesh {
        let p = |i: usize| {
            [
                if i & 1 == 0 { b.min[0] } else { b.max[0] },
                if i & 2 == 0 { b.min[1] } else { b.max[1] },
                if i & 4 == 0 { b.min[2] } else { b.max[2] },
            ]
        };
        Mesh {
            positions: (0..8).map(p).collect(),
            triangles: vec![
                [0, 2, 1],
                [1, 2, 3],
                [4, 5, 6],
                [5, 7, 6],
                [0, 1, 4],
                [1, 5, 4],
                [2, 6, 3],
                [3, 6, 7],
                [0, 4, 2],
                [2, 4, 6],
                [1, 3, 5],
                [3, 7, 5],
            ],
        }
    }
}

/// 軸に平行な外接箱
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Aabb {
    pub min: [f64; 3],
    pub max: [f64; 3],
}

impl Aabb {
    pub const EMPTY: Aabb = Aabb {
        min: [f64::INFINITY; 3],
        max: [f64::NEG_INFINITY; 3],
    };

    pub fn add(&mut self, p: [f64; 3]) {
        for k in 0..3 {
            self.min[k] = self.min[k].min(p[k]);
            self.max[k] = self.max[k].max(p[k]);
        }
    }

    pub fn union(&self, o: &Aabb) -> Aabb {
        let mut b = *self;
        b.add(o.min);
        b.add(o.max);
        b
    }

    pub fn is_empty(&self) -> bool {
        (0..3).any(|k| self.min[k] > self.max[k])
    }

    /// 重なるか(接するだけでも真)
    pub fn intersects(&self, o: &Aabb) -> bool {
        (0..3).all(|k| self.min[k] <= o.max[k] && o.min[k] <= self.max[k])
    }

    pub fn center(&self) -> [f64; 3] {
        [0, 1, 2].map(|k| (self.min[k] + self.max[k]) / 2.0)
    }

    pub fn inflate(&self, d: f64) -> Aabb {
        Aabb {
            min: self.min.map(|v| v - d),
            max: self.max.map(|v| v + d),
        }
    }

    /// 変換した 8 頂点の外接箱
    pub fn transformed(&self, t: &Affine) -> Aabb {
        let mut b = Aabb::EMPTY;
        for p in Mesh::cuboid(self).positions {
            b.add(t.point(p));
        }
        b
    }
}

/// 変換行列(3 行 4 列、最後の列が平行移動)。要素のインスタンスはこれだけを持つ
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Affine(pub [[f64; 4]; 3]);

impl Affine {
    pub const IDENTITY: Affine = Affine([[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]]);

    /// 局所座標の x・y・z 軸と原点から
    pub fn from_axes(x: [f64; 3], y: [f64; 3], z: [f64; 3], origin: [f64; 3]) -> Affine {
        Affine([0, 1, 2].map(|r| [x[r], y[r], z[r], origin[r]]))
    }

    pub fn point(&self, p: [f64; 3]) -> [f64; 3] {
        self.0.map(|r| r[0] * p[0] + r[1] * p[1] + r[2] * p[2] + r[3])
    }

    pub fn vector(&self, v: [f64; 3]) -> [f64; 3] {
        self.0.map(|r| r[0] * v[0] + r[1] * v[1] + r[2] * v[2])
    }

    /// 3x3 部分の行列式(体積の拡大率)
    pub fn det(&self) -> f64 {
        let m = &self.0;
        m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1]) - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
            + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0])
    }

    /// 各軸の長さを 1 にした変換(スケールを除いた回転と平行移動)。IFC の配置・断面の逆変換が使う
    pub fn rigid(&self) -> Affine {
        let mut r = self.0;
        for c in 0..3 {
            let l = (self.0[0][c].powi(2) + self.0[1][c].powi(2) + self.0[2][c].powi(2)).sqrt();
            if l > 1e-12 {
                for row in &mut r {
                    row[c] /= l;
                }
            }
        }
        Affine(r)
    }

    /// 回転と平行移動だけの変換の逆
    pub fn rigid_inverse(&self) -> Affine {
        let m = &self.0;
        let rt = [0, 1, 2].map(|r| [m[0][r], m[1][r], m[2][r]]);
        let t = [m[0][3], m[1][3], m[2][3]];
        Affine([0, 1, 2].map(|r| [rt[r][0], rt[r][1], rt[r][2], -dot(rt[r], t)]))
    }
}

/// 共有メッシュの鍵。形状パラメータのハッシュで、`mesh_cache` の `hash` 列にもそのまま入れる
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct MeshKey(pub u64);

impl MeshKey {
    pub fn of(v: &impl Hash) -> MeshKey {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        v.hash(&mut h);
        MeshKey(h.finish())
    }

    /// 遠景用の外接箱メッシュの鍵
    fn boxed(self) -> MeshKey {
        MeshKey::of(&("box", self.0))
    }
}

/// 長さを µm の整数にする(ハッシュ用)
pub(crate) fn q(v: f64) -> i64 {
    (v * 1e6).round() as i64
}

/// 共有メッシュの置き場。同じ形状の要素は同じ `Arc<Mesh>` を指す
#[derive(Default)]
pub struct MeshLibrary {
    meshes: RwLock<HashMap<MeshKey, Arc<Mesh>>>,
}

impl MeshLibrary {
    pub fn get(&self, key: MeshKey) -> Option<Arc<Mesh>> {
        self.meshes.read().expect("lock").get(&key).cloned()
    }

    pub fn contains(&self, key: MeshKey) -> bool {
        self.meshes.read().expect("lock").contains_key(&key)
    }

    pub fn insert(&self, key: MeshKey, mesh: Mesh) -> Arc<Mesh> {
        let m = Arc::new(mesh);
        self.meshes.write().expect("lock").insert(key, m.clone());
        m
    }

    pub fn get_or_insert_with(&self, key: MeshKey, f: impl FnOnce() -> Mesh) -> Arc<Mesh> {
        if let Some(m) = self.get(key) {
            return m;
        }
        self.meshes
            .write()
            .expect("lock")
            .entry(key)
            .or_insert_with(|| Arc::new(f()))
            .clone()
    }

    /// LOD を選んだメッシュ。遠景の箱は詳細メッシュの外接箱から作って共有する
    pub fn lod(&self, key: MeshKey, lod: Lod) -> Option<Arc<Mesh>> {
        let detail = self.get(key)?;
        Some(match lod {
            Lod::Detail => detail,
            Lod::Box => self.get_or_insert_with(key.boxed(), || Mesh::cuboid(&detail.bounds())),
        })
    }

    pub fn len(&self) -> usize {
        self.meshes.read().expect("lock").len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// 使っていないメッシュを捨てる(`keep` の鍵とその遠景の箱だけ残す)
    pub fn retain(&self, keep: &HashSet<MeshKey>) {
        let boxes: HashSet<_> = keep.iter().map(|k| k.boxed()).collect();
        self.meshes
            .write()
            .expect("lock")
            .retain(|k, _| keep.contains(k) || boxes.contains(k));
    }
}

pub(crate) fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(crate) fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub(crate) fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub(crate) fn unit(a: [f64; 3]) -> [f64; 3] {
    let n = dot(a, a).sqrt();
    a.map(|v| v / n)
}
