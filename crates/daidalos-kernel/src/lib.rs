//! 段 C。ドメインは [`Recipe`] だけを渡し、SolidCore には `solidcraft-kernel-api` の `Modelling` 越しに頼む。

use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use daidalos_core::{Document, ElementId};
use daidalos_geom::section::Cut;
use daidalos_geom::{GeomError, Geometry, Mesh, MeshKey, MeshLibrary, Recipe, TierCSink};
use solidcraft_kernel::{Body, MeshTolerance, Solidcore};
use solidcraft_kernel_api::{BackendError, BoolOp, Loop2, Modelling, Plane, Primitive, Region2, Seg2, Vec2, Vec3};

/// SolidCore は mm、ドキュメントは m
const MM: f64 = 1e3;

/// 作り方から B-rep を作る。カーネルは `Modelling` を実装していれば差し替えられる
pub fn build<B: Modelling>(k: &B, r: &Recipe) -> Result<B::Form, BackendError>
where
    B::Error: Into<BackendError>,
{
    let v = |p: [f64; 3]| Vec3::new(p[0] * MM, p[1] * MM, p[2] * MM);
    let e = |x: B::Error| x.into();
    match r {
        Recipe::Box { min, max } => k.primitive(&Primitive::Box { a: v(*min), b: v(*max) }).map_err(e),
        Recipe::Cylinder {
            base,
            axis,
            radius,
            height,
        } => k
            .primitive(&Primitive::Cylinder {
                base: v(*base),
                axis: Vec3::new(axis[0], axis[1], axis[2]),
                radius: radius * MM,
                height: height * MM,
            })
            .map_err(e),
        Recipe::Extrude {
            origin,
            x,
            y,
            outline,
            depth,
        } => {
            let plane = Plane {
                origin: v(*origin),
                x: Vec3::new(x[0], x[1], x[2]),
                y: Vec3::new(y[0], y[1], y[2]),
            };
            let pts: Vec<Vec2> = outline.iter().map(|p| Vec2::new(p[0] * MM, p[1] * MM)).collect();
            let region = Region2 {
                outer: Loop2::polygon(&pts),
                holes: vec![],
            };
            k.extrude_material(&plane, &[region], 0.0, depth * MM).map_err(e)
        }
        Recipe::Union(a, b) | Recipe::Cut(a, b) | Recipe::Intersect(a, b) => {
            let op = match r {
                Recipe::Union(..) => BoolOp::Union,
                Recipe::Cut(..) => BoolOp::Cut,
                _ => BoolOp::Intersect,
            };
            k.boolean(&build(k, a)?, &build(k, b)?, op)
                .map_err(e)?
                .ok_or_else(|| BackendError::Failed("ブーリアンの結果が空".into()))
        }
    }
}

/// 表示用のメッシュ(m)。弦の誤差は 0.1 mm
// ponytail: テッセレーションは kernel-api にまだトレイトがないので SolidCore の Body を直接使う
pub fn tessellate(body: &Body) -> Result<Mesh, String> {
    let m = body.mesh(&MeshTolerance::chord(0.1)).map_err(|e| e.to_string())?;
    Ok(Mesh {
        positions: m.positions.iter().map(|p| [p.x / MM, p.y / MM, p.z / MM]).collect(),
        triangles: m.triangles.clone(),
    })
}

/// 段 C の計測(ステータスバー・`dev.profile` に出す)
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stats {
    /// 要求の回数(同じ形状の計算中の重複は数えない)
    pub requests: u64,
    pub succeeded: u64,
    pub failed: u64,
    /// ワーカーで B-rep とテッセレーションにかかった時間の合計
    pub total: Duration,
}

struct Job {
    key: MeshKey,
    recipe: Recipe,
}

struct Done {
    key: MeshKey,
    result: Result<Mesh, String>,
    time: Duration,
}

/// 非同期キュー: 要求 → ワーカースレッドで B-rep → テッセレーション → `poll` でメッシュ置き場と要素へ
pub struct Queue {
    jobs: Mutex<Sender<Job>>,
    done: Mutex<Receiver<Done>>,
    /// 計算中の形状と、それを待っている要素(同じ形状の要素は 1 回の計算を共有する)
    inflight: Mutex<HashMap<MeshKey, Vec<ElementId>>>,
    stats: Mutex<Stats>,
    /// 断面を取るために B-rep を残す
    // ponytail: 捨てない。部品が多くなったら最近使ったものだけにする
    bodies: Arc<Mutex<HashMap<MeshKey, Body>>>,
}

impl Queue {
    pub fn start() -> Arc<Queue> {
        let (jobs, rx) = channel::<Job>();
        let (tx, done) = channel::<Done>();
        let bodies: Arc<Mutex<HashMap<MeshKey, Body>>> = Arc::default();
        let kept = bodies.clone();
        std::thread::Builder::new()
            .name("daidalos-kernel".into())
            .stack_size(solidcraft_kernel::KERNEL_STACK)
            .spawn(move || {
                for j in rx {
                    let t = Instant::now();
                    let body = std::panic::catch_unwind(|| build(&Solidcore, &j.recipe))
                        .unwrap_or_else(|_| Err(BackendError::Internal("カーネルが panic した".into())));
                    let result = body.map_err(|e| e.to_string()).and_then(|b| {
                        let m = tessellate(&b);
                        kept.lock().expect("lock").insert(j.key, b);
                        m
                    });
                    let d = Done {
                        key: j.key,
                        result,
                        time: t.elapsed(),
                    };
                    if tx.send(d).is_err() {
                        break;
                    }
                }
            })
            .expect("ワーカーを起動できる");
        Arc::new(Queue {
            jobs: Mutex::new(jobs),
            done: Mutex::new(done),
            inflight: Mutex::default(),
            stats: Mutex::default(),
            bodies,
        })
    }

    /// `daidalos_geom::Geom::new` に渡す受け口
    pub fn sink(self: &Arc<Self>) -> Arc<TierCSink> {
        let q = self.clone();
        Arc::new(move |id, key, r: &Recipe| q.request(id, key, r.clone()))
    }

    pub fn request(&self, id: ElementId, key: MeshKey, recipe: Recipe) {
        let mut inflight = self.inflight.lock().expect("lock");
        if let Some(ids) = inflight.get_mut(&key) {
            if !ids.contains(&id) {
                ids.push(id);
            }
            return;
        }
        inflight.insert(key, vec![id]);
        self.stats.lock().expect("lock").requests += 1;
        let _ = self.jobs.lock().expect("lock").send(Job { key, recipe });
    }

    pub fn stats(&self) -> Stats {
        *self.stats.lock().expect("lock")
    }

    pub fn busy(&self) -> bool {
        !self.inflight.lock().expect("lock").is_empty()
    }

    /// 終わった計算を反映する。成功なら代替形状を差し替え、失敗なら要素に `GeomError` を付ける
    pub fn poll(&self, doc: &mut Document, library: &MeshLibrary) -> Vec<ElementId> {
        let done: Vec<Done> = self.done.lock().expect("lock").try_iter().collect();
        let mut out = Vec::new();
        for d in done {
            let ids = self.inflight.lock().expect("lock").remove(&d.key).unwrap_or_default();
            {
                let mut s = self.stats.lock().expect("lock");
                s.total += d.time;
                match &d.result {
                    Ok(_) => s.succeeded += 1,
                    Err(_) => s.failed += 1,
                }
            }
            let mesh = d.result.map(|m| library.insert(d.key, m));
            for id in ids {
                // 計算中に作り方が変わった要素には反映しない(新しい要求が別に来ている)
                let Some(g) = doc.get::<Geometry>(id).filter(|g| g.pending == Some(d.key)).cloned() else {
                    continue;
                };
                let (g, err) = match &mesh {
                    Ok(m) => (
                        Geometry {
                            mesh: d.key,
                            bounds: m.bounds(),
                            pending: None,
                            ..g
                        },
                        None,
                    ),
                    Err(e) => (Geometry { pending: None, ..g }, Some(GeomError(e.clone()))),
                };
                doc.set_derived(id, Some(g)).expect("Geometry は登録済み");
                doc.set_derived(id, err).expect("GeomError は登録済み");
                out.push(id);
            }
        }
        out
    }

    /// 計算がすべて終わるまで待って反映する(テスト・ヘッドレス用)
    pub fn wait(&self, doc: &mut Document, library: &MeshLibrary, timeout: Duration) -> bool {
        let t = Instant::now();
        loop {
            self.poll(doc, library);
            if !self.busy() {
                return true;
            }
            if t.elapsed() > timeout {
                return false;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// 段 C の断面: カーネルで B-rep を切った領域の境界(折れ線、`cut` の 2D 座標、m)
    pub fn section(&self, key: MeshKey, cut: &Cut) -> Option<Result<Vec<Vec<[f64; 2]>>, String>> {
        let bodies = self.bodies.lock().expect("lock");
        let body = bodies.get(&key)?;
        let plane = match *cut {
            Cut::Horizontal { z } => Plane {
                origin: Vec3::new(0.0, 0.0, z * MM),
                x: Vec3::new(1.0, 0.0, 0.0),
                y: Vec3::new(0.0, 1.0, 0.0),
            },
            Cut::Vertical { origin, dir } => {
                let l = dir[0].hypot(dir[1]);
                Plane {
                    origin: Vec3::new(origin[0] * MM, origin[1] * MM, 0.0),
                    x: Vec3::new(dir[0] / l, dir[1] / l, 0.0),
                    y: Vec3::new(0.0, 0.0, 1.0),
                }
            }
        };
        Some(
            solidcraft_kernel::plane_section_regions(body, &plane, 1e-3)
                .map_err(|e| e.to_string())
                .map(|rs| {
                    rs.iter()
                        .flat_map(|r| r.loops())
                        .map(|l| polyline(l).into_iter().map(|p| [p[0] / MM, p[1] / MM]).collect())
                        .collect()
                }),
        )
    }
}

/// ループを折れ線にする。円弧は 10° ごと
// ponytail: ベジェ・円錐曲線は端点を結ぶだけ。図面で粗ければカーネルの曲線評価を使う
fn polyline(l: &Loop2) -> Vec<[f64; 2]> {
    let mut out = Vec::new();
    for s in &l.segs {
        match *s {
            Seg2::Line { a, .. } => out.push([a.x, a.y]),
            Seg2::Arc {
                center,
                radius,
                start,
                sweep,
            } => {
                let n = ((sweep.abs() / 10f64.to_radians()).ceil() as usize).max(1);
                out.extend((0..n).map(|i| {
                    let a = start + sweep * i as f64 / n as f64;
                    [center.x + radius * a.cos(), center.y + radius * a.sin()]
                }));
            }
            Seg2::Cubic { p0, .. } => out.push([p0.x, p0.y]),
            Seg2::Conic { a, .. } => out.push([a.x, a.y]),
            Seg2::Bezier { p, .. } => out.push([p[0].x, p[0].y]),
        }
    }
    out
}
