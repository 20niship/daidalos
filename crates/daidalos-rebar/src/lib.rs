//! 配筋の共通の component。意匠(`dd.arch`: 基礎の配筋)と RC(`dd.rc`: 躯体の配筋)は同じ `RebarSet` を作り、
//! 積算・図面・形状は 1 種類だけを読む。鉄筋は 1 本ずつの折れ線(m)、径は mm。

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use daidalos_core::bevy_ecs::component::Component;
use daidalos_core::{ComponentInfo, Document, ElementId, bevy_ecs};
use daidalos_geom::{Mesh, MeshKey, Spec};
use serde::{Deserialize, Serialize};

pub const PLUGIN: &str = "dd.rebar";
/// component の登録名
pub const COMPONENT: &str = "RebarSet";

pub type V = [f64; 3];
pub type Bars = Vec<Vec<V>>;

/// 同じ径・役割の鉄筋の組。`bars` は鉄筋 1 本ずつの折れ線(m)
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RebarGroup {
    /// 役割(主筋・帯筋・ベース筋・アンカーボルトなど)
    pub label: String,
    /// 径(mm)
    pub dia: f64,
    /// ピッチ(mm)。ピッチを持たない組は 0
    pub pitch: f64,
    pub bars: Bars,
}

/// 配筋(1 つの部材・部位の分)
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RebarSet {
    pub host: ElementId,
    /// かぶり厚さ(mm)
    pub cover: f64,
    pub groups: Vec<RebarGroup>,
}

/// 鉄筋の呼び径(mm)→ 単位質量(kg/m)
pub fn unit_mass(dia_mm: f64) -> f64 {
    match dia_mm.round() as i64 {
        ..=10 => 0.56,
        11..=13 => 0.995,
        14..=16 => 1.56,
        17..=19 => 2.25,
        20..=22 => 3.04,
        _ => 3.98,
    }
}

pub fn length(b: &[V]) -> f64 {
    b.windows(2)
        .map(|w| (0..3).map(|k| (w[1][k] - w[0][k]).powi(2)).sum::<f64>().sqrt())
        .sum()
}

impl RebarGroup {
    pub fn length(&self) -> f64 {
        self.bars.iter().map(|b| length(b)).sum()
    }

    /// 質量(kg)
    pub fn mass(&self) -> f64 {
        self.length() * unit_mass(self.dia)
    }
}

impl RebarSet {
    pub fn length(&self) -> f64 {
        self.groups.iter().map(RebarGroup::length).sum()
    }

    pub fn mass(&self) -> f64 {
        self.groups.iter().map(RebarGroup::mass).sum()
    }

    /// 鉄筋の本数
    pub fn count(&self) -> usize {
        self.groups.iter().map(|g| g.bars.len()).sum()
    }
}

pub fn register(doc: &mut Document) {
    doc.register::<RebarSet>(ComponentInfo::new(COMPONENT, PLUGIN))
        .expect("重複しない");
}

/// 形状の導出が読む component
pub const GEOM_INPUTS: [&str; 1] = [COMPONENT];

/// 折れ線に太さ(径 `dia` m)をつけたメッシュ(断面は正六角形、折れ点は各区間を別の柱として継ぐ)
pub fn sweep(bars: &[Vec<V>], dia: f64) -> Mesh {
    let r = dia / 2.0;
    let mut m = Mesh::default();
    for b in bars {
        for w in b.windows(2) {
            let (p, q) = (w[0], w[1]);
            let d = [q[0] - p[0], q[1] - p[1], q[2] - p[2]];
            let l = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
            if l < 1e-9 {
                continue;
            }
            let z = d.map(|v| v / l);
            let a = if z[2].abs() < 0.9 {
                [0.0, 0.0, 1.0]
            } else {
                [1.0, 0.0, 0.0]
            };
            let x = {
                let c = [
                    z[1] * a[2] - z[2] * a[1],
                    z[2] * a[0] - z[0] * a[2],
                    z[0] * a[1] - z[1] * a[0],
                ];
                let n = (c[0] * c[0] + c[1] * c[1] + c[2] * c[2]).sqrt();
                c.map(|v| v / n)
            };
            let y = [
                z[1] * x[2] - z[2] * x[1],
                z[2] * x[0] - z[0] * x[2],
                z[0] * x[1] - z[1] * x[0],
            ];
            let base = m.positions.len() as u32;
            for end in [p, q] {
                for i in 0..6 {
                    let t = std::f64::consts::TAU * i as f64 / 6.0;
                    m.positions
                        .push([0, 1, 2].map(|k| end[k] + r * (t.cos() * x[k] + t.sin() * y[k])));
                }
            }
            for i in 0..6u32 {
                let j = (i + 1) % 6;
                m.triangles.push([base + i, base + j, base + 6 + j]);
                m.triangles.push([base + i, base + 6 + j, base + 6 + i]);
            }
            for i in 1..5u32 {
                m.triangles.push([base, base + i + 1, base + i]);
                m.triangles.push([base + 6, base + 6 + i, base + 6 + i + 1]);
            }
        }
    }
    m
}

/// 配筋のメッシュ(局所座標 = ワールド座標)
pub fn mesh(set: &RebarSet) -> Mesh {
    let mut m = Mesh::default();
    for g in &set.groups {
        let part = sweep(&g.bars, g.dia / 1e3);
        let o = m.positions.len() as u32;
        m.positions.extend(part.positions);
        m.triangles.extend(part.triangles.iter().map(|t| t.map(|i| i + o)));
    }
    m
}

/// 配筋の形状(`Kind::Rebar` の要素)。同じ配筋は作り直さない
pub fn spec(doc: &Document, id: ElementId) -> Option<Spec> {
    static CACHE: Mutex<Option<HashMap<MeshKey, Arc<Mesh>>>> = Mutex::new(None);
    let r = doc.get::<RebarSet>(id)?;
    let q: Vec<i64> = r
        .groups
        .iter()
        .flat_map(|g| {
            std::iter::once(g.dia)
                .chain(g.bars.iter().flatten().flatten().copied())
                .map(|v| (v * 1e6).round() as i64)
                .chain(g.bars.iter().map(|b| b.len() as i64))
                .chain(std::iter::once(-1))
        })
        .collect();
    let key = MeshKey::of(&q);
    let mut c = CACHE.lock().expect("lock");
    let map = c.get_or_insert_with(HashMap::new);
    if map.len() > 4096 {
        map.clear();
    }
    let mesh = map.entry(key).or_insert_with(|| Arc::new(mesh(r))).clone();
    Some(Spec::Mesh { key, mesh })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 質量は長さと径の単位質量() {
        let g = RebarGroup {
            label: "主筋".into(),
            dia: 13.0,
            pitch: 0.0,
            bars: vec![vec![[0.0; 3], [2.0, 0.0, 0.0]], vec![[0.0; 3], [0.0, 0.0, 1.0]]],
        };
        assert!((g.length() - 3.0).abs() < 1e-12);
        assert!((g.mass() - 3.0 * 0.995).abs() < 1e-12);
    }
}
