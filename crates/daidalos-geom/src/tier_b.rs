//! 段 B: 押し出し方向が一定の 2.5D 形状。平面多角形の演算(geo / i_overlay)で壁の取り合い・開口・床の穴を作る。

use geo::orient::Direction;
use geo::{BooleanOps, Coord, LineString, MultiPolygon, Orient, Polygon};
use serde::{Deserialize, Serialize};

use crate::tier_a::{cap, side};
use crate::{Aabb, Mesh};

const EPS: f64 = 1e-6;

/// 壁: 基準線(平面)、下端の高さ、高さ、厚さ(基準線の両側に半分ずつ)
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Wall {
    pub start: [f64; 2],
    pub end: [f64; 2],
    pub base: f64,
    pub height: f64,
    pub thickness: f64,
}

/// 開口(ドア・窓・シャッター): 平面上の中心、幅、下端の高さ(絶対)、高さ
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Opening {
    pub at: [f64; 2],
    pub width: f64,
    pub bottom: f64,
    pub height: f64,
}

/// z0〜z1 の範囲で断面が `area` の層。段 B の形状はこれを積んだもの
#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    pub z0: f64,
    pub z1: f64,
    pub area: MultiPolygon<f64>,
}

impl Wall {
    fn dir(&self) -> ([f64; 2], f64) {
        let d = [self.end[0] - self.start[0], self.end[1] - self.start[1]];
        let l = d[0].hypot(d[1]);
        ([d[0] / l, d[1] / l], l)
    }

    /// 始点・終点が `o` の厚みの中にあるか
    fn ends_on(&self, o: &Wall) -> [bool; 2] {
        [self.start, self.end].map(|p| dist_to_segment(p, o.start, o.end) <= o.thickness / 2.0 + EPS)
    }

    /// 端を `ext` だけ延ばした平面の長方形(反時計回り)
    fn rect(&self, ext: [f64; 2]) -> Polygon<f64> {
        let (d, _) = self.dir();
        let h = self.thickness / 2.0;
        let n = [-d[1] * h, d[0] * h];
        let s = [self.start[0] - d[0] * ext[0], self.start[1] - d[1] * ext[0]];
        let e = [self.end[0] + d[0] * ext[1], self.end[1] + d[1] * ext[1]];
        ring(&[
            [s[0] - n[0], s[1] - n[1]],
            [e[0] - n[0], e[1] - n[1]],
            [e[0] + n[0], e[1] + n[1]],
            [s[0] + n[0], s[1] + n[1]],
        ])
    }

    /// 取り合い相手を探すための外接箱(厚さぶん広げる)
    pub fn bounds(&self) -> Aabb {
        let mut b = Aabb::EMPTY;
        b.add([self.start[0], self.start[1], self.base]);
        b.add([self.end[0], self.end[1], self.base + self.height]);
        b.inflate(self.thickness + EPS)
    }

    /// 下端と高さがそろっているか。取り合い(L 字・T 字)は同じ高さの壁どうしだけで、床版の上の高欄のように積んだ壁・高さの違う壁は削り合わない
    fn shares_height(&self, o: &Wall) -> bool {
        (self.base - o.base).abs() < EPS && (self.height - o.height).abs() < EPS
    }

    /// 接する壁の厚さの半分だけ端を延ばす(L 字・T 字の角を埋める)
    fn extension(&self, me: u64, others: &[(u64, Wall)]) -> [f64; 2] {
        let mut ext = [0.0; 2];
        for (_, o) in others.iter().filter(|(j, o)| *j != me && self.shares_height(o)) {
            for (k, on) in self.ends_on(o).into_iter().enumerate() {
                if on {
                    ext[k] = f64::max(ext[k], o.thickness / 2.0);
                }
            }
        }
        ext
    }
}

/// 壁 `me` の平面形状。周りの壁 `others`(自分を含んでよい)との取り合いを処理する。
/// 端が相手の中にある壁が相手に削られる(T 字の縦棒)。両方とも端(L 字)か両方とも通し(十字)なら ID の大きい方が削られる
pub fn wall_plan(me: u64, wall: &Wall, others: &[(u64, Wall)]) -> MultiPolygon<f64> {
    let mut plan = MultiPolygon(vec![wall.rect(wall.extension(me, others))]);
    let bounds = wall.bounds();
    for (j, o) in others.iter().filter(|(j, _)| *j != me) {
        if !wall.shares_height(o) || !bounds.intersects(&o.bounds()) {
            continue;
        }
        let (i_on, j_on) = (wall.ends_on(o).contains(&true), o.ends_on(wall).contains(&true));
        if (i_on && !j_on) || (i_on == j_on && *j < me) {
            plan = plan.difference(&MultiPolygon(vec![o.rect(o.extension(*j, others))]));
        }
    }
    plan
}

/// 平面形状を壁の高さで押し出す層。開口のある高さの層は、開口の幅の帯を平面形状から引く
pub fn wall_layers(plan: &MultiPolygon<f64>, wall: &Wall, openings: &[Opening]) -> Vec<Layer> {
    let (d, _) = wall.dir();
    let n = [-d[1] * wall.thickness, d[0] * wall.thickness];
    let (lo, hi) = (wall.base, wall.base + wall.height);
    let mut zs = vec![lo, hi];
    for o in openings {
        zs.push(o.bottom.clamp(lo, hi));
        zs.push((o.bottom + o.height).clamp(lo, hi));
    }
    zs.sort_by(f64::total_cmp);
    zs.dedup_by(|a, b| (*a - *b).abs() < EPS);
    zs.windows(2)
        .map(|z| {
            let mid = (z[0] + z[1]) / 2.0;
            let strips: Vec<_> = openings
                .iter()
                .filter(|o| o.bottom < mid && mid < o.bottom + o.height)
                .map(|o| {
                    let u = (o.at[0] - wall.start[0]) * d[0] + (o.at[1] - wall.start[1]) * d[1];
                    let p = |t: f64, s: f64| [wall.start[0] + d[0] * t + n[0] * s, wall.start[1] + d[1] * t + n[1] * s];
                    let (a, b) = (u - o.width / 2.0, u + o.width / 2.0);
                    ring(&[p(a, -1.0), p(b, -1.0), p(b, 1.0), p(a, 1.0)])
                })
                .collect();
            Layer {
                z0: z[0],
                z1: z[1],
                area: if strips.is_empty() {
                    plan.clone()
                } else {
                    plan.difference(&MultiPolygon(strips))
                },
            }
        })
        .collect()
}

/// 床: 外形から穴を引いて厚さぶん押し出す(上端が `top`)
pub fn slab_layers(outline: &[[f64; 2]], holes: &[Vec<[f64; 2]>], top: f64, thickness: f64) -> Vec<Layer> {
    let area = MultiPolygon(vec![ring(outline)]).difference(&MultiPolygon(holes.iter().map(|h| ring(h)).collect()));
    vec![Layer {
        z0: top - thickness,
        z1: top,
        area,
    }]
}

/// 層を積んでメッシュにする。上下の面は隣の層との差だけを張るので、層の境目に内部の面は残らない
pub fn extrude_layers(layers: &[Layer]) -> Mesh {
    let mut m = Mesh::default();
    let empty = MultiPolygon(vec![]);
    for (k, l) in layers.iter().enumerate() {
        for p in &l.area.orient(Direction::Default) {
            for r in std::iter::once(p.exterior()).chain(p.interiors()) {
                side(&mut m, &open_ring(r), l.z0, l.z1);
            }
        }
        let below = k.checked_sub(1).map_or(&empty, |i| &layers[i].area);
        let above = layers.get(k + 1).map_or(&empty, |l| &l.area);
        for p in &l.area.difference(below) {
            cap(&mut m, p, l.z0, false);
        }
        for p in &l.area.difference(above) {
            cap(&mut m, p, l.z1, true);
        }
    }
    m
}

pub(crate) fn ring(pts: &[[f64; 2]]) -> Polygon<f64> {
    Polygon::new(LineString::from(pts.to_vec()), vec![])
}

/// 閉じた LineString の最後の点(始点の重複)を除く
pub(crate) fn open_ring(r: &LineString<f64>) -> Vec<[f64; 2]> {
    let n = r.0.len().saturating_sub(1);
    r.0[..n].iter().map(|c: &Coord<f64>| [c.x, c.y]).collect()
}

fn dist_to_segment(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let (ab, ap) = ([b[0] - a[0], b[1] - a[1]], [p[0] - a[0], p[1] - a[1]]);
    let t = ((ap[0] * ab[0] + ap[1] * ab[1]) / (ab[0] * ab[0] + ab[1] * ab[1])).clamp(0.0, 1.0);
    (ap[0] - ab[0] * t).hypot(ap[1] - ab[1] * t)
}
