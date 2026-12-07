//! フィーチャツリーを SolidCore で B-rep にする。フィーチャごとの途中結果を、それまでの内容のハッシュでキャッシュし、
//! パラメータを変えたときは変わったフィーチャ以降だけを再計算する(依存は上から順なので、変わらない前半は使い回す)。

use std::collections::{BTreeMap, HashMap};
use std::hash::{Hash, Hasher};
use std::sync::{Arc, LazyLock, Mutex};

use daidalos_geom::{Mesh, MeshKey};
use solidcraft_kernel::{Body, MeshTolerance, Solidcore};
use solidcraft_kernel_api::{
    Axis2, BoolOp, FilletTurn, Loop2, Modelling, Plane, Primitive, Region2, RevolveSides, Seg2, Vec2, Vec3,
};

use crate::expr::{Params, eval};
use crate::part::{Feat, Feature, Part};
use crate::sketch::{Region, Seg, Sketch};

const K: Solidcore = Solidcore;

#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub name: String,
    /// ok・抑制・ロールバック・エラー
    pub state: &'static str,
    /// キャッシュから使った(再計算しなかった)
    pub cached: bool,
}

/// B-rep の円筒面から見つけた穴(mm)
#[derive(Clone, Debug, PartialEq)]
pub struct HoleInfo {
    pub x: f64,
    pub y: f64,
    pub dia: f64,
    pub top: f64,
    pub bottom: f64,
    pub through: bool,
}

/// 解いたスケッチ(CAM が輪郭・ポケットの元にする)
#[derive(Clone, Debug)]
pub struct SolvedSketch {
    pub plane: String,
    pub offset: f64,
    pub regions: Vec<Region>,
}

pub struct Built {
    pub key: MeshKey,
    /// 表示用(m)
    pub mesh: Arc<Mesh>,
    pub body: Option<Mutex<Body>>,
    /// B-rep の辺(mm の折れ線)
    pub edges: Vec<Vec<[f64; 3]>>,
    /// 外接箱(mm)
    pub bbox: ([f64; 3], [f64; 3]),
    pub volume_mm3: f64,
    pub holes: Vec<HoleInfo>,
    pub steps: Vec<Step>,
    pub sketches: BTreeMap<String, SolvedSketch>,
    /// この呼び出しで B-rep を作り直したフィーチャの数
    pub recomputed: usize,
    pub error: Option<(usize, String)>,
}

impl Built {
    pub fn size(&self) -> [f64; 3] {
        [0, 1, 2].map(|k| self.bbox.1[k] - self.bbox.0[k])
    }

    pub fn step_text(&self) -> Result<String, String> {
        let b = self
            .body
            .as_ref()
            .ok_or("形状がありません")?
            .lock()
            .map_err(|e| e.to_string())?;
        solidcraft_kernel::step_export(&[&*b], "daidalos").map_err(|e| e.to_string())
    }
}

// ponytail: キャッシュは捨てない。部品が多くなったら最近使ったものだけにする
static BODIES: LazyLock<Mutex<HashMap<u64, Body>>> = LazyLock::new(Mutex::default);
static WHOLE: LazyLock<Mutex<HashMap<u64, Arc<Built>>>> = LazyLock::new(Mutex::default);

fn hash(v: &impl Hash) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    v.hash(&mut h);
    h.finish()
}

/// 部品を作る(同じ内容ならキャッシュ)。SolidCore は大きなスタックが要るので専用のスレッドで動かす
pub fn build(part: &Part) -> Arc<Built> {
    let key = hash(&serde_json::to_string(part).expect("JSON"));
    if let Some(b) = WHOLE.lock().expect("lock").get(&key) {
        let mut b = Built::share(b);
        b.recomputed = 0;
        return Arc::new(b);
    }
    let p = part.clone();
    let r = std::thread::Builder::new()
        .name("daidalos-mech".into())
        .stack_size(solidcraft_kernel::KERNEL_STACK)
        .spawn(move || std::panic::catch_unwind(|| run(&p, key)))
        .expect("スレッドを起動できる")
        .join();
    let built = match r {
        Ok(Ok(b)) => b,
        _ => Built::failed(key, "カーネルが panic した"),
    };
    let built = Arc::new(built);
    WHOLE.lock().expect("lock").insert(key, built.clone());
    built
}

impl Built {
    fn share(b: &Built) -> Built {
        Built {
            key: b.key,
            mesh: b.mesh.clone(),
            body: b.body.as_ref().map(|m| Mutex::new(m.lock().expect("lock").clone())),
            edges: b.edges.clone(),
            bbox: b.bbox,
            volume_mm3: b.volume_mm3,
            holes: b.holes.clone(),
            steps: b
                .steps
                .iter()
                .map(|s| Step {
                    cached: true,
                    ..s.clone()
                })
                .collect(),
            sketches: b.sketches.clone(),
            recomputed: b.recomputed,
            error: b.error.clone(),
        }
    }

    fn failed(key: u64, why: &str) -> Built {
        Built {
            key: MeshKey(key),
            mesh: Arc::default(),
            body: None,
            edges: vec![],
            bbox: ([0.0; 3], [0.0; 3]),
            volume_mm3: 0.0,
            holes: vec![],
            steps: vec![],
            sketches: BTreeMap::new(),
            recomputed: 0,
            error: Some((0, why.into())),
        }
    }
}

fn v3(p: [f64; 3]) -> Vec3 {
    Vec3::new(p[0], p[1], p[2])
}

fn plane_of(s: &Sketch, off: f64) -> Result<Plane, String> {
    Ok(match s.plane.as_str() {
        "XY" => Plane {
            origin: v3([0.0, 0.0, off]),
            x: v3([1.0, 0.0, 0.0]),
            y: v3([0.0, 1.0, 0.0]),
        },
        "XZ" => Plane {
            origin: v3([0.0, off, 0.0]),
            x: v3([1.0, 0.0, 0.0]),
            y: v3([0.0, 0.0, 1.0]),
        },
        "YZ" => Plane {
            origin: v3([off, 0.0, 0.0]),
            x: v3([0.0, 1.0, 0.0]),
            y: v3([0.0, 0.0, 1.0]),
        },
        p => return Err(format!("平面 {p} は XY・XZ・YZ のどれかです")),
    })
}

fn seg2(s: &Seg) -> Seg2 {
    match s {
        Seg::Line(a, b) => Seg2::Line {
            a: Vec2::new(a[0], a[1]),
            b: Vec2::new(b[0], b[1]),
        },
        Seg::Arc { c, r, a0, sweep } => Seg2::Arc {
            center: Vec2::new(c[0], c[1]),
            radius: *r,
            start: *a0,
            sweep: *sweep,
        },
    }
}

fn region2(r: &Region, d: [f64; 2], mirror: [Option<f64>; 2]) -> Region2 {
    // ミラーは向きが逆になるので、外形・穴の向きを戻す
    let flipped = mirror.iter().flatten().count() % 2 == 1;
    let lp = |l: &[Seg]| {
        let mut segs: Vec<Seg> = l.iter().map(|s| s.moved(d, mirror)).collect();
        if flipped {
            segs = segs
                .iter()
                .rev()
                .map(|s| match s {
                    Seg::Line(a, b) => Seg::Line(*b, *a),
                    Seg::Arc { c, r, a0, sweep } => Seg::Arc {
                        c: *c,
                        r: *r,
                        a0: a0 + sweep,
                        sweep: -sweep,
                    },
                })
                .collect();
        }
        Loop2 {
            segs: segs.iter().map(seg2).collect(),
        }
    };
    Region2 {
        outer: lp(&r.outer),
        holes: r.holes.iter().map(|h| lp(h)).collect(),
    }
}

struct Cx<'a> {
    p: &'a Params,
    sketches: BTreeMap<String, SolvedSketch>,
    features: &'a [Feat],
}

type Res<T> = Result<T, String>;

fn ev(cx: &Cx, s: &str) -> Res<f64> {
    eval(s, cx.p)
}

fn kerr(what: &str, e: impl std::fmt::Display) -> String {
    format!("{what}: {e}")
}

/// 円筒のシームなど接線連続の辺は丸められない。カーネルが「is smooth」と返した辺を外して選び直す(`all`・`z` で穴のある形状を扱えるように)
fn skip_smooth<T, E: std::fmt::Display>(mut pts: Vec<Vec3>, f: impl Fn(&[Vec3]) -> Result<T, E>) -> Result<T, String> {
    loop {
        let e = match f(&pts) {
            Ok(v) => return Ok(v),
            Err(e) => e.to_string(),
        };
        let at = e
            .split_once("the edge at (")
            .and_then(|(_, r)| r.split_once(')'))
            .filter(|_| e.contains("is smooth"));
        let Some(v) = at.map(|(c, _)| {
            c.split(',')
                .filter_map(|x| x.trim().parse::<f64>().ok())
                .collect::<Vec<_>>()
        }) else {
            return Err(e);
        };
        let d = |p: &Vec3| (p.x - v[0]).powi(2) + (p.y - v[1]).powi(2) + (p.z - v[2]).powi(2);
        let Some(i) = (v.len() == 3)
            .then(|| (0..pts.len()).min_by(|&a, &b| d(&pts[a]).total_cmp(&d(&pts[b]))))
            .flatten()
        else {
            return Err(e);
        };
        if d(&pts[i]) > 0.25 || pts.len() == 1 {
            return Err(e);
        }
        pts.remove(i);
    }
}

fn union(body: Option<Body>, tool: Body) -> Res<Body> {
    match body {
        None => Ok(tool),
        Some(b) => K
            .boolean(&b, &tool, BoolOp::Union)
            .map_err(|e| kerr("結合", e))?
            .ok_or("結合の結果が空です".into()),
    }
}

fn cut(body: Option<Body>, tool: Body) -> Res<Body> {
    let b = body.ok_or("差し引く相手の形状がありません")?;
    K.boolean(&b, &tool, BoolOp::Cut)
        .map_err(|e| kerr("カット", e))?
        .ok_or("カットすると何も残りません".into())
}

/// 辺を選ぶ(辺上の点を返す)。直線の辺だけ(`all`・`top_circles` は曲線も)
fn pick_edges(b: &Body, sel: &str) -> Res<Vec<Vec3>> {
    let data = b.edge_faces_and_points();
    let (mut zlo, mut zhi) = (f64::MAX, f64::MIN);
    for (_, pts) in &data {
        for p in pts {
            zlo = zlo.min(p.z);
            zhi = zhi.max(p.z);
        }
    }
    let eps = 1e-3;
    let mut out = Vec::new();
    for (fs, pts) in &data {
        // 面が 1 枚だけの辺は円筒のシーム(接線連続)で、面取り・フィレットの対象にならない
        if pts.len() < 2 || fs.len() < 2 {
            continue;
        }
        let (a, e) = (pts[0], pts[pts.len() - 1]);
        let d = [e.x - a.x, e.y - a.y, e.z - a.z];
        let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        let straight = len > 1e-6
            && pts.iter().all(|p| {
                let w = [p.x - a.x, p.y - a.y, p.z - a.z];
                let c = [
                    w[1] * d[2] - w[2] * d[1],
                    w[2] * d[0] - w[0] * d[2],
                    w[0] * d[1] - w[1] * d[0],
                ];
                (c[0] * c[0] + c[1] * c[1] + c[2] * c[2]).sqrt() / len < eps
            });
        let dir = if straight { d.map(|v| v / len) } else { [0.0; 3] };
        let flat_at = |z: f64| pts.iter().all(|p| (p.z - z).abs() < eps);
        let ok = match sel {
            "all" => true,
            "z" => straight && dir[2].abs() > 0.999,
            "x" => straight && dir[0].abs() > 0.999,
            "y" => straight && dir[1].abs() > 0.999,
            "top" => straight && flat_at(zhi),
            "bottom" => straight && flat_at(zlo),
            "top_circles" => !straight && flat_at(zhi),
            s => {
                return Err(format!(
                    "辺の選び方 {s} は all・z・x・y・top・bottom・top_circles のどれかです"
                ));
            }
        };
        if ok {
            out.push(if straight {
                Vec3::new((a.x + e.x) / 2.0, (a.y + e.y) / 2.0, (a.z + e.z) / 2.0)
            } else {
                pts[pts.len() / 2]
            });
        }
    }
    if out.is_empty() {
        return Err(format!("辺 {sel} が見つかりません"));
    }
    Ok(out)
}

fn extent(b: &Body) -> ([f64; 3], [f64; 3]) {
    let (mut lo, mut hi) = ([f64::MAX; 3], [f64::MIN; 3]);
    for (_, pts) in b.edge_faces_and_points() {
        for p in pts {
            for (k, v) in [p.x, p.y, p.z].into_iter().enumerate() {
                lo[k] = lo[k].min(v);
                hi[k] = hi[k].max(v);
            }
        }
    }
    (lo, hi)
}

/// スケッチを押し出す・穴を開けるなど、平行移動とミラーを受けられる操作(パターン・ミラーの元にもなる)
fn apply(cx: &Cx, f: &Feature, body: Option<Body>, d: [f64; 2], mirror: [Option<f64>; 2]) -> Res<Body> {
    let moved = d != [0.0; 2] || mirror.iter().any(Option::is_some);
    match f {
        Feature::Extrude {
            sketch,
            depth,
            cut: is_cut,
            reverse,
            symmetric,
        } => {
            let sk = cx
                .sketches
                .get(sketch)
                .ok_or(format!("スケッチ {sketch} がありません"))?;
            if moved && sk.plane != "XY" {
                return Err("パターン・ミラーは XY 平面のスケッチだけに対応しています".into());
            }
            let depth = ev(cx, depth)?;
            let (s, e) = match (*symmetric, *reverse, *is_cut) {
                (true, _, _) => (-depth / 2.0, depth / 2.0),
                // カットは平面の側に 1 mm はみ出させて、面が重ならないようにする
                (_, true, true) => (-depth, 1.0),
                (_, true, false) => (-depth, 0.0),
                (_, false, true) => (-1.0, depth),
                (_, false, false) => (0.0, depth),
            };
            let regions: Vec<Region2> = sk.regions.iter().map(|r| region2(r, d, mirror)).collect();
            let plane = plane_of(&Sketch::new(&sk.plane, ""), sk.offset)?;
            let tool = K
                .extrude_material(&plane, &regions, s, e)
                .map_err(|e| kerr("押し出し", e))?;
            if *is_cut { cut(body, tool) } else { union(body, tool) }
        }
        Feature::Hole { z, x, y, dia, depth } => {
            let zt = if z.trim().is_empty() {
                extent(body.as_ref().ok_or("穴を開ける形状がありません")?).1[2]
            } else {
                ev(cx, z)?
            };
            let (mut x, y, dia, depth) = (ev(cx, x)?, ev(cx, y)?, ev(cx, dia)?, ev(cx, depth)?);
            let mut y = y;
            if let Some(a) = mirror[0] {
                x = 2.0 * a - x;
            }
            if let Some(a) = mirror[1] {
                y = 2.0 * a - y;
            }
            let h = if depth <= 0.0 { 2000.0 } else { depth } + 1.0;
            let tool = K
                .primitive(&Primitive::Cylinder {
                    base: v3([x + d[0], y + d[1], zt + 1.0]),
                    axis: v3([0.0, 0.0, -1.0]),
                    radius: dia / 2.0,
                    height: h,
                })
                .map_err(|e| kerr("穴", e))?;
            cut(body, tool)
        }
        _ => Err(format!("{} はパターン・ミラーの元にできません", f.label())),
    }
}

fn source<'a>(cx: &'a Cx, name: &str) -> Res<&'a Feature> {
    cx.features
        .iter()
        .find(|f| f.name == name)
        .map(|f| &f.f)
        .ok_or(format!("フィーチャ {name} がありません"))
}

fn run_feature(cx: &Cx, f: &Feature, body: Option<Body>) -> Res<Body> {
    match f {
        Feature::Sketch(_) => body.ok_or("スケッチだけでは形状になりません".into()),
        Feature::Extrude { .. } | Feature::Hole { .. } => apply(cx, f, body, [0.0; 2], [None; 2]),
        Feature::Revolve {
            sketch,
            angle,
            axis,
            at,
        } => {
            let sk = cx
                .sketches
                .get(sketch)
                .ok_or(format!("スケッチ {sketch} がありません"))?;
            let at = ev(cx, at)?;
            let axis = match axis.as_str() {
                "y" => Axis2 {
                    origin: Vec2::new(at, 0.0),
                    dir: Vec2::new(0.0, 1.0),
                },
                "x" => Axis2 {
                    origin: Vec2::new(0.0, at),
                    dir: Vec2::new(1.0, 0.0),
                },
                a => return Err(format!("回転軸 {a} は x か y です")),
            };
            let deg = ev(cx, angle)?;
            let regions: Vec<Region2> = sk.regions.iter().map(|r| region2(r, [0.0; 2], [None; 2])).collect();
            let plane = plane_of(&Sketch::new(&sk.plane, ""), sk.offset)?;
            let parts = K
                .revolve(
                    &plane,
                    &regions,
                    axis,
                    deg.to_radians(),
                    deg >= 360.0,
                    RevolveSides::AsDrawn,
                )
                .map_err(|e| kerr("回転", e))?;
            let mut b = body;
            for t in parts {
                b = Some(union(b, t)?);
            }
            b.ok_or("回転の結果が空です".into())
        }
        Feature::Rib { sketch, thickness } => {
            let sk = cx
                .sketches
                .get(sketch)
                .ok_or(format!("スケッチ {sketch} がありません"))?;
            let t = ev(cx, thickness)?;
            let regions: Vec<Region2> = sk.regions.iter().map(|r| region2(r, [0.0; 2], [None; 2])).collect();
            let plane = plane_of(&Sketch::new(&sk.plane, ""), sk.offset)?;
            let tool = K
                .extrude_material(&plane, &regions, -t / 2.0, t / 2.0)
                .map_err(|e| kerr("リブ", e))?;
            union(body, tool)
        }
        Feature::Fillet { edges, radius } => {
            let b = body.ok_or("丸める形状がありません")?;
            let pts = pick_edges(&b, edges)?;
            let r = ev(cx, radius)?;
            skip_smooth(pts, |p| K.fillet(&b, p, r, FilletTurn::Mitre)).map_err(|e| kerr("フィレット", e))
        }
        Feature::Chamfer { edges, distance } => {
            let b = body.ok_or("面取りする形状がありません")?;
            let pts = pick_edges(&b, edges)?;
            let d = ev(cx, distance)?;
            skip_smooth(pts, |p| K.chamfer(&b, p, d)).map_err(|e| kerr("面取り", e))
        }
        Feature::Shell { thickness, open } => {
            let b = body.ok_or("シェルにする形状がありません")?;
            let (lo, hi) = extent(&b);
            let c = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0];
            let pts = match open.as_str() {
                "top" => vec![v3([c[0], c[1], hi[2]])],
                "bottom" => vec![v3([c[0], c[1], lo[2]])],
                "none" => vec![],
                o => return Err(format!("開口 {o} は top・bottom・none のどれかです")),
            };
            K.shell(&b, &pts, ev(cx, thickness)?).map_err(|e| kerr("シェル", e))
        }
        Feature::Pattern {
            source: s,
            nx,
            ny,
            dx,
            dy,
        } => {
            let src = source(cx, s)?;
            let (dx, dy) = (ev(cx, dx)?, ev(cx, dy)?);
            let mut b = body;
            for i in 0..(*nx).max(1) {
                for j in 0..(*ny).max(1) {
                    if i + j > 0 {
                        b = Some(apply(cx, src, b, [i as f64 * dx, j as f64 * dy], [None; 2])?);
                    }
                }
            }
            b.ok_or("形状がありません".into())
        }
        Feature::Mirror { source: s, about, at } => {
            let src = source(cx, s)?;
            let a = ev(cx, at)?;
            let m = match about.as_str() {
                "YZ" => [Some(a), None],
                "XZ" => [None, Some(a)],
                o => return Err(format!("ミラー面 {o} は YZ か XZ です")),
            };
            apply(cx, src, body, [0.0; 2], m).map_err(|e| e.to_string())
        }
    }
}

/// フィーチャの指紋: 内容と、評価した式の値と、参照する先(スケッチ・元のフィーチャ)の指紋
fn fingerprint(cx: &Cx, f: &Feature, depth: usize) -> Res<String> {
    let mut s = serde_json::to_string(f).map_err(|e| e.to_string())?;
    for e in f.exprs() {
        if !e.trim().is_empty() {
            s += &format!("|{}", ev(cx, e)?);
        }
    }
    match f {
        Feature::Extrude { sketch, .. } | Feature::Revolve { sketch, .. } | Feature::Rib { sketch, .. } => {
            if let Some(k) = cx.sketches.get(sketch) {
                s += &format!("|{:?}|{}", k.regions, k.offset);
            }
        }
        Feature::Pattern { source: n, .. } | Feature::Mirror { source: n, .. } if depth < 4 => {
            s += &format!("|{}", fingerprint(cx, source(cx, n)?, depth + 1)?);
            // 元がスケッチを使うなら、そのスケッチの形も入る
            if let Ok(Feature::Extrude { sketch, .. }) = source(cx, n)
                && let Some(k) = cx.sketches.get(sketch)
            {
                s += &format!("|{:?}", k.regions);
            }
        }
        _ => {}
    }
    Ok(s)
}

fn tessellate(b: &Body) -> Res<Mesh> {
    let m = b.mesh(&MeshTolerance::chord(0.1)).map_err(|e| e.to_string())?;
    Ok(Mesh {
        positions: m.positions.iter().map(|p| [p.x / 1e3, p.y / 1e3, p.z / 1e3]).collect(),
        triangles: m.triangles.clone(),
    })
}

/// B-rep の円筒面のうち、軸が z で、中が空洞のもの(穴)
fn find_holes(b: &Body, zmin: f64) -> Vec<HoleInfo> {
    use solidcraft_kernel_api::record::brep::Surface;
    let mut out: Vec<HoleInfo> = Vec::new();
    for i in 0.. {
        let Some(fe) = b.face_exact(i) else { break };
        let Surface::Cylinder { frame, radius } = fe.surface else {
            continue;
        };
        let (xa, ya) = (frame.x_axis, frame.y_axis);
        let az = xa[0] * ya[1] - xa[1] * ya[0];
        if az.abs() < 0.999 {
            continue;
        }
        let loops = b.face_edge_polylines(i);
        // 閉じた円の辺を持つ面だけ(ポケットの角の丸みなどの部分円筒は穴にしない)
        let closed = |l: &Vec<solidcraft_kernel_api::Vec3>| {
            l.len() >= 8 && {
                let (a, e) = (l[0], l[l.len() - 1]);
                ((a.x - e.x).powi(2) + (a.y - e.y).powi(2) + (a.z - e.z).powi(2)).sqrt() < 1e-3
            }
        };
        if !loops.iter().any(closed) {
            continue;
        }
        let zs: Vec<f64> = loops.iter().flatten().map(|p| p.z).collect();
        let (Some(lo), Some(hi)) = (zs.iter().copied().reduce(f64::min), zs.iter().copied().reduce(f64::max)) else {
            continue;
        };
        // 軸上の点に材料があれば穴ではなく丸み(凸)
        if b.contains(v3([frame.origin[0], frame.origin[1], (lo + hi) / 2.0])) {
            continue;
        }
        let h = HoleInfo {
            x: frame.origin[0],
            y: frame.origin[1],
            dia: radius * 2.0,
            top: hi,
            bottom: lo,
            through: (lo - zmin).abs() < 1e-3,
        };
        let same = |o: &HoleInfo| {
            (o.x - h.x).abs() < 1e-3
                && (o.y - h.y).abs() < 1e-3
                && (o.dia - h.dia).abs() < 1e-3
                && (o.top - h.top).abs() < 1e-3
        };
        if !out.iter().any(same) {
            out.push(h);
        }
    }
    out.sort_by(|a, b| (a.y, a.x).partial_cmp(&(b.y, b.x)).unwrap_or(std::cmp::Ordering::Equal));
    out
}

fn run(part: &Part, key: u64) -> Built {
    let params = part.params_map();
    let mut cx = Cx {
        p: &params,
        sketches: BTreeMap::new(),
        features: &part.features,
    };
    let mut steps = Vec::new();
    let mut body: Option<Body> = None;
    let mut recomputed = 0;
    let mut chain = 0u64;
    let mut error: Option<(usize, String)> = None;
    let active = part.active();
    for (i, feat) in part.features.iter().enumerate() {
        let mut state = "ok";
        let mut cached = false;
        if i >= active {
            state = "ロールバック";
        } else if feat.suppressed {
            state = "抑制";
        } else if error.is_none() {
            let r: Res<()> = (|| {
                if let Feature::Sketch(s) = &feat.f {
                    let mut s = s.clone();
                    let off = s.offset_mm(&params)?;
                    s.solve(&params)?;
                    cx.sketches.insert(
                        feat.name.clone(),
                        SolvedSketch {
                            plane: s.plane.clone(),
                            offset: off,
                            regions: s.regions()?,
                        },
                    );
                    return Ok(());
                }
                let fp = fingerprint(&cx, &feat.f, 0)?;
                // 前のフィーチャまでの結果のキーを連ねる(前が変わると以降すべて変わる)
                let k = hash(&(chain, &fp));
                if let Some(b) = BODIES.lock().expect("lock").get(&k) {
                    body = Some(b.clone());
                    cached = true;
                } else {
                    let b = run_feature(&cx, &feat.f, body.take())?;
                    BODIES.lock().expect("lock").insert(k, b.clone());
                    body = Some(b);
                    recomputed += 1;
                }
                chain = k;
                Ok(())
            })();
            if let Err(e) = r {
                error = Some((i, format!("{}: {e}", feat.name)));
                state = "エラー";
            }
        } else {
            state = "未評価";
        }
        steps.push(Step {
            name: feat.name.clone(),
            state,
            cached,
        });
    }
    let mut b = Built {
        key: MeshKey(key),
        mesh: Arc::default(),
        body: None,
        edges: vec![],
        bbox: ([0.0; 3], [0.0; 3]),
        volume_mm3: 0.0,
        holes: vec![],
        steps,
        sketches: cx.sketches,
        recomputed,
        error,
    };
    if let Some(body) = body {
        match tessellate(&body) {
            Ok(m) => {
                let bb = m.bounds();
                b.bbox = (bb.min.map(|v| v * 1e3), bb.max.map(|v| v * 1e3));
                b.volume_mm3 = m.volume() * 1e9;
                b.mesh = Arc::new(m);
            }
            Err(e) => b.error = b.error.or(Some((part.features.len(), e))),
        }
        b.edges = body
            .edge_faces_and_points()
            .into_iter()
            .map(|(_, p)| p.iter().map(|v| [v.x, v.y, v.z]).collect())
            .collect();
        b.holes = find_holes(&body, b.bbox.0[2]);
        b.body = Some(Mutex::new(body));
    }
    b
}
