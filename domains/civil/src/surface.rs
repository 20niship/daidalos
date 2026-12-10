//! 点群 → TIN サーフェス(地面抽出・間引き・範囲・ブレークライン・最大辺長)。

use std::collections::HashMap;
use std::time::Instant;

use rayon::prelude::*;
use spade::{ConstrainedDelaunayTriangulation, HasPosition, Point2, PositionInTriangulation, Triangulation};

use crate::Tin;

type P3 = [f64; 3];

#[derive(Clone, Debug)]
pub struct PcParams {
    /// 地面点だけを使う
    pub ground: bool,
    /// 地面とみなす高さの許容差 m(格子の開処理の下からこれ以内)
    pub tol: f64,
    /// 建物・樹木など、地面から除きたい物体の最大の大きさ m(開処理の窓)
    pub object: f64,
    /// 間引きの格子 m(0 で間引かない)。1 マスに 1 点(地面点の重心)
    pub thin: f64,
    /// 範囲(多角形の外周)。外の点と外の三角形を捨てる
    pub boundary: Option<Vec<[f64; 2]>>,
    /// 三角形の辺の最大長 m(0 で制限なし)
    pub max_edge: f64,
    /// ブレークライン(3 次元の折れ線。z が NaN の点は三角網から補う)
    pub breaklines: Vec<Vec<P3>>,
}

impl Default for PcParams {
    fn default() -> Self {
        PcParams {
            ground: true,
            tol: 0.3,
            object: 30.0,
            thin: 1.0,
            boundary: None,
            max_edge: 0.0,
            breaklines: vec![],
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct PcReport {
    pub input: usize,
    pub ground: usize,
    pub thinned: usize,
    pub triangles: usize,
    pub dropped_long: usize,
    pub ms: u128,
}

struct V {
    p: Point2<f64>,
    z: f64,
}

impl HasPosition for V {
    type Scalar = f64;
    fn position(&self) -> Point2<f64> {
        self.p
    }
}

pub fn inside(poly: &[[f64; 2]], p: [f64; 2]) -> bool {
    let mut c = false;
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
        if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0] {
            c = !c;
        }
    }
    c
}

/// 格子の最小(`min`)/ 最大フィルタ(正方の窓、半径 `r` マス。`NaN` は空き)。分離して行・列の順にかける
fn window(g: &[f64], nx: usize, ny: usize, r: usize, min: bool) -> Vec<f64> {
    let pick = |a: f64, b: f64| match (a.is_nan(), b.is_nan()) {
        (true, _) => b,
        (_, true) => a,
        _ => {
            if min == (b < a) {
                b
            } else {
                a
            }
        }
    };
    let mut tmp = vec![f64::NAN; g.len()];
    tmp.par_chunks_mut(nx).enumerate().for_each(|(j, row)| {
        for (i, o) in row.iter_mut().enumerate() {
            let (i0, i1) = (i.saturating_sub(r), (i + r).min(nx - 1));
            *o = (i0..=i1).fold(f64::NAN, |a, k| pick(a, g[j * nx + k]));
        }
    });
    let mut out = vec![f64::NAN; g.len()];
    out.par_chunks_mut(nx).enumerate().for_each(|(j, row)| {
        let (j0, j1) = (j.saturating_sub(r), (j + r).min(ny - 1));
        for (i, o) in row.iter_mut().enumerate() {
            *o = (j0..=j1).fold(f64::NAN, |a, k| pick(a, tmp[k * nx + i]));
        }
    });
    out
}

/// 地面点の抽出。格子ごとの最低点の面を、窓(物体の大きさ)で開処理(最小 → 最大)し、その面から `tol`(+ 窓に比例した勾配の余裕)以内の点を残す
pub fn ground_filter(pts: &[P3], tol: f64, object: f64, cell: f64) -> Result<Vec<P3>, String> {
    if pts.is_empty() {
        return Ok(vec![]);
    }
    let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for p in pts {
        for k in 0..2 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    let cell = cell.max(1e-3);
    let (nx, ny) = (
        ((hi[0] - lo[0]) / cell) as usize + 1,
        ((hi[1] - lo[1]) / cell) as usize + 1,
    );
    if nx.saturating_mul(ny) > 40_000_000 {
        return Err(format!(
            "地面の格子が大きすぎます({nx}×{ny})。格子(間引き)を粗くしてください"
        ));
    }
    let ix = |p: &P3| (((p[1] - lo[1]) / cell) as usize) * nx + ((p[0] - lo[0]) / cell) as usize;
    let mut minz = vec![f64::NAN; nx * ny];
    for p in pts {
        let c = &mut minz[ix(p)];
        if c.is_nan() || p[2] < *c {
            *c = p[2];
        }
    }
    let r = ((object / 2.0 / cell).ceil() as usize).clamp(1, 200);
    let open = window(&window(&minz, nx, ny, r, true), nx, ny, r, false);
    let thr = tol + 0.03 * r as f64 * cell;
    Ok(pts
        .par_iter()
        .filter(|p| {
            let o = open[ix(p)];
            !o.is_nan() && p[2] - o <= thr
        })
        .copied()
        .collect())
}

/// 格子 `h` ごとに 1 点(重心)にする
pub fn thin(pts: &[P3], h: f64) -> Vec<P3> {
    if h <= 0.0 {
        return pts.to_vec();
    }
    let mut m: HashMap<(i64, i64), (f64, f64, f64, u32)> = HashMap::new();
    for p in pts {
        let e = m
            .entry(((p[0] / h).floor() as i64, (p[1] / h).floor() as i64))
            .or_default();
        *e = (e.0 + p[0], e.1 + p[1], e.2 + p[2], e.3 + 1);
    }
    let mut v: Vec<_> = m.into_iter().collect();
    v.sort_by_key(|x| x.0);
    v.into_iter()
        .map(|(_, (x, y, z, n))| {
            let n = n as f64;
            [x / n, y / n, z / n]
        })
        .collect()
}

fn tin_of(t: &ConstrainedDelaunayTriangulation<V>, max_edge: f64, boundary: Option<&[[f64; 2]]>) -> (Tin, usize) {
    let points: Vec<P3> = t
        .vertices()
        .map(|v| [v.position().x, v.position().y, v.data().z])
        .collect();
    let mut triangles = Vec::new();
    let mut dropped = 0;
    for f in t.inner_faces() {
        let [a, b, c] = f.vertices().map(|v| v.fix().index());
        let q = [points[a], points[b], points[c]];
        if max_edge > 0.0 && (0..3).any(|e| (q[e][0] - q[(e + 1) % 3][0]).hypot(q[e][1] - q[(e + 1) % 3][1]) > max_edge)
        {
            dropped += 1;
            continue;
        }
        if let Some(b) = boundary
            && !inside(
                b,
                [(q[0][0] + q[1][0] + q[2][0]) / 3.0, (q[0][1] + q[1][1] + q[2][1]) / 3.0],
            )
        {
            continue;
        }
        triangles.push([a as u32, b as u32, c as u32]);
    }
    (Tin { points, triangles }, dropped)
}

fn load(pts: &[P3]) -> Result<ConstrainedDelaunayTriangulation<V>, String> {
    let vs = pts
        .iter()
        .filter(|p| p.iter().all(|v| v.is_finite()))
        .map(|p| V {
            p: Point2::new(p[0], p[1]),
            z: p[2],
        })
        .collect();
    ConstrainedDelaunayTriangulation::bulk_load_cdt(vs, vec![]).map_err(|e| format!("三角形分割に失敗: {e:?}"))
}

/// 点列から TIN(ドロネー。`max_edge` と `boundary` の絞り込みなし)。
pub fn triangulate(pts: &[P3]) -> Result<Tin, String> {
    Ok(tin_of(&load(pts)?, 0.0, None).0)
}

/// 点群から TIN サーフェスを作る
pub fn from_points(pts: &[P3], p: &PcParams) -> Result<(Tin, PcReport), String> {
    let t0 = Instant::now();
    let mut rep = PcReport {
        input: pts.len(),
        ..Default::default()
    };
    // 範囲の外を先に捨てる(以降の処理が軽くなる)
    let clipped: Vec<P3>;
    let src: &[P3] = match &p.boundary {
        Some(b) if b.len() >= 3 => {
            let (lo, hi) = b.iter().fold(([f64::MAX; 2], [f64::MIN; 2]), |(l, h), q| {
                ([l[0].min(q[0]), l[1].min(q[1])], [h[0].max(q[0]), h[1].max(q[1])])
            });
            clipped = pts
                .par_iter()
                .filter(|q| q[0] >= lo[0] && q[0] <= hi[0] && q[1] >= lo[1] && q[1] <= hi[1] && inside(b, [q[0], q[1]]))
                .copied()
                .collect();
            &clipped
        }
        _ => pts,
    };
    let g = if p.ground {
        ground_filter(src, p.tol, p.object, p.thin.max(1.0))?
    } else {
        src.to_vec()
    };
    rep.ground = g.len();
    let mut th = thin(&g, p.thin);
    rep.thinned = th.len();
    if th.len() < 3 {
        return Err("三角網を作れません(地面点が 3 点未満です。許容差・物体の大きさ・範囲を見直してください)".into());
    }
    // ブレークライン: z が無い点は、いったん作った三角網から補う
    let mut lines: Vec<Vec<P3>> = vec![];
    if !p.breaklines.is_empty() {
        let base = Surface0::new(&th)?;
        for l in &p.breaklines {
            let v: Vec<P3> = l
                .iter()
                .filter_map(|q| {
                    let z = if q[2].is_nan() { base.z(q[0], q[1])? } else { q[2] };
                    Some([q[0], q[1], z])
                })
                .collect();
            if v.len() >= 2 {
                th.extend(v.iter().copied());
                lines.push(v);
            }
        }
    }
    let mut t = load(&th)?;
    for l in &lines {
        for s in l.windows(2) {
            let h = |q: P3| match t.locate(Point2::new(q[0], q[1])) {
                PositionInTriangulation::OnVertex(v) => Some(v),
                _ => None,
            };
            let (Some(a), Some(b)) = (h(s[0]), h(s[1])) else {
                continue;
            };
            if a == b {
                continue;
            }
            let (p0, p1) = (s[0], s[1]);
            let len = (p1[0] - p0[0]).hypot(p1[1] - p0[1]).max(1e-12);
            t.add_constraint_and_split(a, b, |q| V {
                p: q,
                z: p0[2] + (p1[2] - p0[2]) * ((q.x - p0[0]).hypot(q.y - p0[1]) / len).clamp(0.0, 1.0),
            });
        }
    }
    let (tin, dropped) = tin_of(&t, p.max_edge, p.boundary.as_deref().filter(|b| b.len() >= 3));
    rep.triangles = tin.triangles.len();
    rep.dropped_long = dropped;
    rep.ms = t0.elapsed().as_millis();
    if tin.triangles.is_empty() {
        return Err("三角形が残りませんでした(最大辺長・範囲を見直してください)".into());
    }
    Ok((compact(tin), rep))
}

/// 使われない頂点を除く
fn compact(t: Tin) -> Tin {
    let mut map = vec![u32::MAX; t.points.len()];
    let mut points = Vec::new();
    let triangles = t
        .triangles
        .iter()
        .map(|f| {
            f.map(|i| {
                let m = &mut map[i as usize];
                if *m == u32::MAX {
                    *m = points.len() as u32;
                    points.push(t.points[i as usize]);
                }
                *m
            })
        })
        .collect();
    Tin { points, triangles }
}

/// ブレークラインの z を補うための標高の問い合わせ(三角網を作って、`Surface` の索引で引く)
struct Surface0(crate::tin::Surface);

impl Surface0 {
    fn new(pts: &[P3]) -> Result<Self, String> {
        Ok(Surface0(crate::tin::Surface::new(&triangulate(pts)?)))
    }

    fn z(&self, x: f64, y: f64) -> Option<f64> {
        self.0.z(x, y)
    }
}
