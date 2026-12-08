//! 形状を要素に結び付ける。段 A・C は導出(`daidalos-dag`)の中で、段 B は取り合いがあるので導出の後にまとめて作る。

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::{Arc, Mutex};

use daidalos_core::bevy_ecs::component::Component;
use daidalos_core::{ComponentInfo, Document, ElementId, bevy_ecs};
use daidalos_dag::{Dag, DagError};
use serde::{Deserialize, Serialize};

use crate::section::{Cut, Section};
use crate::tier_b::{Layer, Opening, Wall};
use crate::{Aabb, Affine, Mesh, MeshKey, MeshLibrary, Profile, Tier, q, section, tier_a, tier_b};

pub const PLUGIN: &str = "core.geom";

/// 要素の形状の作り方。ドメイン側が自分の component から作って渡す
#[derive(Clone, Debug, PartialEq)]
pub enum Spec {
    /// 段 A: 断面を `start`→`end` に押し出す(柱・梁・ブレース・ダクト・配管・設備)
    Prism {
        profile: Profile,
        start: [f64; 3],
        end: [f64; 3],
        roll: f64,
    },
    /// スラブ。穴がなければ段 A、あれば段 B
    Slab {
        outline: Vec<[f64; 2]>,
        holes: Vec<Vec<[f64; 2]>>,
        top: f64,
        thickness: f64,
    },
    /// 段 B: 壁(周りの壁と取り合う)
    Wall(Wall),
    /// 段 B: 壁 `host` に開ける開口。開口自体は形状を持たない
    Opening { host: ElementId, opening: Opening },
    /// 段 C: B-rep の作り方。`daidalos-kernel` が非同期に作る
    Solid(Recipe),
    /// ドメインが自分で作った B-rep のメッシュ(機械設計のフィーチャツリーなど)。`key` が同じなら同じ形状
    Mesh { key: MeshKey, mesh: Arc<Mesh> },
    /// 段 B 扱いのドメインのメッシュ(寄棟屋根など、断面の押し出しでは作れない形)。内容のハッシュで共有する
    Tri(Mesh),
    /// 局所座標の正規形のメッシュを `transform` で置く(継手など)。`key` が同じなら `build` は 1 度だけ呼ばれ、要素は変換だけが違う。
    /// `transform` は向きの反転(鏡像)を含めないこと(三角形の向きが裏返る)
    Instance {
        key: MeshKey,
        build: MeshBuilder,
        transform: Affine,
    },
}

/// [`Spec::Instance`] のメッシュの作り方。鍵が未登録のときだけ呼ばれる
#[derive(Clone)]
pub struct MeshBuilder(pub Arc<dyn Fn() -> Mesh + Send + Sync>);

impl std::fmt::Debug for MeshBuilder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("MeshBuilder")
    }
}

impl PartialEq for MeshBuilder {
    fn eq(&self, o: &Self) -> bool {
        Arc::ptr_eq(&self.0, &o.0)
    }
}

/// 段 C の B-rep の作り方(m)
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Recipe {
    Box {
        min: [f64; 3],
        max: [f64; 3],
    },
    Cylinder {
        base: [f64; 3],
        axis: [f64; 3],
        radius: f64,
        height: f64,
    },
    /// 平面(原点・x 軸・y 軸)上の多角形を法線方向に `depth` 押し出す
    Extrude {
        origin: [f64; 3],
        x: [f64; 3],
        y: [f64; 3],
        outline: Vec<[f64; 2]>,
        depth: f64,
    },
    Union(Box<Recipe>, Box<Recipe>),
    Cut(Box<Recipe>, Box<Recipe>),
    Intersect(Box<Recipe>, Box<Recipe>),
}

impl Recipe {
    /// 外接箱(計算中に表示する代替形状)。差は元の箱、積は箱どうしの積
    pub fn bounds(&self) -> Aabb {
        match self {
            Recipe::Box { min, max } => Aabb { min: *min, max: *max },
            Recipe::Cylinder {
                base,
                axis,
                radius,
                height,
            } => {
                let a = crate::unit(*axis);
                let r = a.map(|v| radius * (1.0 - v * v).max(0.0).sqrt());
                let mut b = Aabb::EMPTY;
                for t in [0.0, *height] {
                    let c = [0, 1, 2].map(|k| base[k] + a[k] * t);
                    b.add([0, 1, 2].map(|k| c[k] - r[k]));
                    b.add([0, 1, 2].map(|k| c[k] + r[k]));
                }
                b
            }
            Recipe::Extrude {
                origin,
                x,
                y,
                outline,
                depth,
            } => {
                let n = crate::cross(*x, *y);
                let mut b = Aabb::EMPTY;
                for p in outline {
                    for t in [0.0, *depth] {
                        b.add([0, 1, 2].map(|k| origin[k] + x[k] * p[0] + y[k] * p[1] + n[k] * t));
                    }
                }
                b
            }
            Recipe::Union(a, b) => a.bounds().union(&b.bounds()),
            Recipe::Cut(a, _) => a.bounds(),
            Recipe::Intersect(a, b) => {
                let (a, b) = (a.bounds(), b.bounds());
                Aabb {
                    min: [0, 1, 2].map(|k| a.min[k].max(b.min[k])),
                    max: [0, 1, 2].map(|k| a.max[k].min(b.max[k])),
                }
            }
        }
    }

    pub fn key(&self) -> MeshKey {
        MeshKey::of(&serde_json::to_string(self).expect("Recipe は JSON にできる"))
    }
}

/// 導出: 要素の形状。メッシュ本体は [`MeshLibrary`] にあり、要素は鍵と変換行列だけを持つ
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Geometry {
    pub tier: Tier,
    pub mesh: MeshKey,
    pub transform: Affine,
    /// 全体座標の外接箱
    pub bounds: Aabb,
    /// 段 C の計算中なら結果の鍵(`mesh` は外接箱の代替形状)
    pub pending: Option<MeshKey>,
}

/// 形状を作れなかった理由(問題パネルに出す)
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GeomError(pub String);

pub fn register(doc: &mut Document) {
    [
        doc.register::<Geometry>(ComponentInfo::new("Geometry", PLUGIN).derived()),
        doc.register::<GeomError>(ComponentInfo::new("GeomError", PLUGIN).derived()),
    ]
    .into_iter()
    .collect::<daidalos_core::Result<()>>()
    .expect("形状の component は重複しない");
}

pub type SpecFn = dyn Fn(&Document, ElementId) -> Option<Spec> + Send + Sync;
/// 段 C の要求の受け口: (要素, 結果の鍵, 作り方)
pub type TierCSink = dyn Fn(ElementId, MeshKey, &Recipe) + Send + Sync;

/// 段 B の壁と開口の一覧。導出で変わったものを積んでおき、`Geom::finish` で作り直す
#[derive(Default)]
struct WallState {
    walls: BTreeMap<ElementId, Wall>,
    openings: BTreeMap<ElementId, (ElementId, Opening)>,
    /// 自分の寸法が変わった壁(取り合い相手も作り直す)
    dirty: BTreeSet<ElementId>,
    /// 開口が変わった壁(自分だけ作り直す)
    hosts: BTreeSet<ElementId>,
    /// 前回作ったときの取り合い相手(動いた壁の元の相手も作り直すため)
    joins: HashMap<ElementId, Vec<ElementId>>,
    layers: HashMap<ElementId, Arc<Vec<Layer>>>,
}

/// 形状の再生成。`rule` で導出を登録し、`dag.recompute` の後に `finish` を呼ぶ
#[derive(Clone)]
pub struct Geom {
    pub library: Arc<MeshLibrary>,
    spec: Arc<SpecFn>,
    tier_c: Option<Arc<TierCSink>>,
    walls: Arc<Mutex<WallState>>,
}

impl Geom {
    pub fn new(spec: Arc<SpecFn>, tier_c: Option<Arc<TierCSink>>) -> Self {
        Self {
            library: Arc::default(),
            spec,
            tier_c,
            walls: Arc::default(),
        }
    }

    /// 要素の形状の作り方。アプリに登録された全ドメインの `spec` を合わせたもの(書き出しなどが使う)
    pub fn spec(&self, doc: &Document, id: ElementId) -> Option<Spec> {
        (self.spec)(doc, id)
    }

    /// 導出 `geometry` を登録する。`inputs` は `spec` が読む component の名前
    pub fn rule(&self, dag: &mut Dag, doc: &Document, inputs: &[&str]) -> Result<(), DagError> {
        let g = self.clone();
        dag.derive(doc, "geometry", PLUGIN, inputs, move |doc, id| g.derive(doc, id))
    }

    fn derive(&self, doc: &Document, id: ElementId) -> Option<Geometry> {
        let spec = (self.spec)(doc, id);
        {
            let mut st = self.walls.lock().expect("lock");
            let st = &mut *st;
            let wall = match &spec {
                Some(Spec::Wall(w)) => Some(*w),
                _ => None,
            };
            if st.walls.get(&id).copied() != wall {
                st.dirty.insert(id);
                match wall {
                    Some(w) => st.walls.insert(id, w),
                    None => st.walls.remove(&id),
                };
            }
            let opening = match &spec {
                Some(Spec::Opening { host, opening }) => Some((*host, *opening)),
                _ => None,
            };
            let old = st.openings.get(&id).copied();
            if old != opening {
                st.hosts.extend(old.map(|o| o.0));
                st.hosts.extend(opening.map(|o| o.0));
                match opening {
                    Some(o) => st.openings.insert(id, o),
                    None => st.openings.remove(&id),
                };
            }
            match &spec {
                // 段 B は finish で作る。ここでは今の値を変えない
                Some(Spec::Wall(_)) => return doc.get::<Geometry>(id).cloned(),
                Some(Spec::Opening { .. }) => return None,
                _ => {}
            }
        }
        match spec? {
            Spec::Prism {
                profile,
                start,
                end,
                roll,
            } => Some(self.prism(&profile, start, end, roll)),
            Spec::Slab {
                outline,
                holes,
                top,
                thickness,
            } if holes.is_empty() => Some(self.prism(
                &Profile::Polygon(outline),
                [0.0, 0.0, top - thickness],
                [0.0, 0.0, top],
                0.0,
            )),
            Spec::Slab {
                outline,
                holes,
                top,
                thickness,
            } => {
                let layers = tier_b::slab_layers(&outline, &holes, top, thickness);
                let g = self.tier_b(&layers);
                self.walls.lock().expect("lock").layers.insert(id, Arc::new(layers));
                Some(g)
            }
            Spec::Solid(r) => Some(self.solid(id, &r)),
            Spec::Mesh { key, mesh } => {
                let m = self.library.get_or_insert_with(key, || (*mesh).clone());
                Some(Geometry {
                    tier: Tier::C,
                    mesh: key,
                    transform: Affine::IDENTITY,
                    bounds: m.bounds(),
                    pending: None,
                })
            }
            Spec::Tri(m) => Some(self.mesh_b(m)),
            Spec::Instance { key, build, transform } => {
                let m = self.library.get_or_insert_with(key, || (build.0)());
                let mut bounds = Aabb::EMPTY;
                for p in &m.positions {
                    bounds.add(transform.point(*p));
                }
                Some(Geometry {
                    tier: Tier::B,
                    mesh: key,
                    transform,
                    bounds,
                    pending: None,
                })
            }
            Spec::Wall(_) | Spec::Opening { .. } => unreachable!("上で処理済み"),
        }
    }

    fn prism(&self, profile: &Profile, start: [f64; 3], end: [f64; 3], roll: f64) -> Geometry {
        // メッシュは断面ごとに長さ 1 の 1 個だけ。長さは変換の局所 z の拡大で表す(長さが違っても同じメッシュ・同じ描画バッチ)
        let len = tier_a::length(start, end);
        let key = MeshKey::of(&(Tier::A, profile));
        let mesh = self.library.get_or_insert_with(key, || tier_a::prism(profile, 1.0));
        let mut transform = tier_a::frame(start, end, roll);
        for row in &mut transform.0 {
            row[2] *= len;
        }
        Geometry {
            tier: Tier::A,
            mesh: key,
            transform,
            bounds: mesh.bounds().transformed(&transform),
            pending: None,
        }
    }

    fn tier_b(&self, layers: &[Layer]) -> Geometry {
        self.mesh_b(tier_b::extrude_layers(layers))
    }

    fn mesh_b(&self, mesh: Mesh) -> Geometry {
        let key = MeshKey::of(&(
            Tier::B,
            mesh.positions.iter().flatten().map(|v| q(*v)).collect::<Vec<_>>(),
        ));
        let bounds = mesh.bounds();
        self.library.insert(key, mesh);
        Geometry {
            tier: Tier::B,
            mesh: key,
            transform: Affine::IDENTITY,
            bounds,
            pending: None,
        }
    }

    fn solid(&self, id: ElementId, r: &Recipe) -> Geometry {
        let key = r.key();
        if let Some(m) = self.library.get(key) {
            return Geometry {
                tier: Tier::C,
                mesh: key,
                transform: Affine::IDENTITY,
                bounds: m.bounds(),
                pending: None,
            };
        }
        let bounds = r.bounds();
        let placeholder = MeshKey::of(&("placeholder", bounds.min.map(q), bounds.max.map(q)));
        self.library.get_or_insert_with(placeholder, || Mesh::cuboid(&bounds));
        if let Some(sink) = &self.tier_c {
            sink(id, key, r);
        }
        Geometry {
            tier: Tier::C,
            mesh: placeholder,
            transform: Affine::IDENTITY,
            bounds,
            pending: Some(key),
        }
    }

    /// 段 B: 入力が変わった壁・開口と、その取り合い相手(前回と今回)の壁を作り直す。作り直した壁を返す
    pub fn finish(&self, doc: &mut Document) -> Vec<ElementId> {
        let mut st = self.walls.lock().expect("lock");
        let st = &mut *st;
        // 削除された要素は導出に来ないのでここで拾う
        let gone: Vec<_> = st.walls.keys().filter(|id| !doc.contains(**id)).copied().collect();
        for id in gone {
            st.walls.remove(&id);
            st.dirty.insert(id);
        }
        let gone: Vec<_> = st.openings.keys().filter(|id| !doc.contains(**id)).copied().collect();
        for id in gone {
            let (host, _) = st.openings.remove(&id).expect("あった");
            st.hosts.insert(host);
        }

        let mut todo = std::mem::take(&mut st.hosts);
        for id in std::mem::take(&mut st.dirty) {
            todo.extend(st.joins.remove(&id).into_iter().flatten());
            if let Some(w) = st.walls.get(&id) {
                let b = w.bounds();
                todo.extend(
                    st.walls
                        .iter()
                        .filter(|(_, o)| o.bounds().intersects(&b))
                        .map(|(j, _)| *j),
                );
            }
        }
        let mut done = Vec::new();
        for id in todo {
            let Some(w) = st.walls.get(&id).copied() else {
                st.layers.remove(&id);
                continue;
            };
            // ponytail: 壁と開口を線形に探す。壁が数千を超えたら BVH で引く
            let b = w.bounds();
            let near: Vec<(u64, Wall)> = st
                .walls
                .iter()
                .filter(|(_, o)| o.bounds().intersects(&b))
                .map(|(j, o)| (j.0, *o))
                .collect();
            let openings: Vec<Opening> = st
                .openings
                .values()
                .filter(|(h, _)| *h == id)
                .map(|(_, o)| *o)
                .collect();
            let layers = tier_b::wall_layers(&tier_b::wall_plan(id.0, &w, &near), &w, &openings);
            let g = self.tier_b(&layers);
            st.layers.insert(id, Arc::new(layers));
            st.joins.insert(
                id,
                near.iter().map(|(j, _)| ElementId(*j)).filter(|j| *j != id).collect(),
            );
            doc.set_derived(id, Some(g)).expect("Geometry は登録済み");
            done.push(id);
        }
        done
    }

    /// 断面。段 A は解析的に線分、段 B は多角形、段 C はカーネルに任せる(`Section::Kernel`)
    pub fn section(&self, doc: &Document, id: ElementId, cut: &Cut) -> Option<Section> {
        let g = doc.get::<Geometry>(id)?;
        match g.tier {
            Tier::A => {
                let (profile, len) = match (self.spec)(doc, id)? {
                    Spec::Prism {
                        profile, start, end, ..
                    } => (profile, tier_a::length(start, end)),
                    Spec::Slab { outline, thickness, .. } => (Profile::Polygon(outline), thickness),
                    _ => return None,
                };
                Some(Section::Lines(section::prism(&profile, len, &g.transform.rigid(), cut)))
            }
            Tier::B => {
                // 壁・穴あきの床は層から多角形に。ドメインのメッシュ(寄棟屋根・鉄筋)は三角形の切り口の線にする
                let layers = self.walls.lock().expect("lock").layers.get(&id).cloned();
                match layers {
                    Some(l) => Some(Section::Polygons(section::layers(&l, cut))),
                    None => {
                        let m = self.library.get(g.mesh)?;
                        Some(Section::Lines(section::mesh(&m, &g.transform, cut)))
                    }
                }
            }
            Tier::C => Some(Section::Kernel(g.pending.unwrap_or(g.mesh))),
        }
    }

    /// 使われていないメッシュを捨てる
    pub fn collect_garbage(&self, doc: &Document) {
        let keep: HashSet<MeshKey> = doc
            .query::<&Geometry>()
            .iter()
            .flat_map(|g| [Some(g.mesh), g.pending])
            .flatten()
            .collect();
        self.library.retain(&keep);
    }
}
