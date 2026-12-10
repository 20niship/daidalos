//! モデル比較(Revit の Compare 相当)。2 つの版 A(旧)・B(新)の要素を対応づけ、追加・削除・移動・回転・形状変更・
//! プロパティ変更・名前/カテゴリ/レベルの変更に分類する。結果は導出データ(`DocDiff`)で、文書には書かない。
//! 対応づけ: 手動 → 同じ ID(同じ系列と判定したとき) → 種類+名前+近さ → 種類+カテゴリ+近さ(改名)。複数文書の鍵は `key(文書番号, ID)`。

mod stats;

use std::collections::{BTreeMap, BTreeSet, HashMap};

use daidalos_core::components::{Category, Elevation, Kind, Level, Name, Transform, TypeRef};
use daidalos_core::{Coord, Document, ElementId};
use daidalos_geom::{Geometry, MeshLibrary};
use serde_json::Value;

pub use stats::{GroupBy, StatRow, Stats, csv, stats, stats_csv};

/// 複数文書の側で、要素の鍵に文書番号を載せるビット位置
const SHIFT: u32 = 48;

/// 文書番号 `doc` の要素 `id` の鍵。文書が 1 つ(番号 0)なら ID そのまま
pub fn key(doc: usize, id: ElementId) -> ElementId {
    ElementId(((doc as u64) << SHIFT) | id.0)
}

/// 鍵から (文書番号, 元の ID)
pub fn split(k: ElementId) -> (usize, ElementId) {
    ((k.0 >> SHIFT) as usize, ElementId(k.0 & ((1 << SHIFT) - 1)))
}

/// 比較の片側。文書(と、数量を測る形状のメッシュ置き場)の並び
#[derive(Default)]
pub struct Side<'a> {
    pub docs: Vec<(&'a Document, Option<&'a MeshLibrary>)>,
}

impl<'a> Side<'a> {
    pub fn one(doc: &'a Document, lib: Option<&'a MeshLibrary>) -> Self {
        Self { docs: vec![(doc, lib)] }
    }
}

/// 比較の設定
#[derive(Clone, Debug, PartialEq)]
pub struct DiffOpts {
    /// 移動とみなす最小の距離(m)。既定 5 mm
    pub move_tol: f64,
    /// 回転とみなす最小の角度(rad)。既定 0.5°
    pub rot_tol: f64,
    /// 外形寸法の許容(m)。既定 1 mm
    pub size_tol: f64,
    /// プロパティの数値の許容(component の値の差)。既定 1e-6
    pub num_tol: f64,
    /// 名前による対応づけで、同じ要素とみなす最大の距離(m)
    pub match_radius: f64,
    /// 改名した要素を位置で対応づける最大の距離(m)
    pub rename_radius: f64,
    pub id_mode: IdMode,
    /// 比較する範囲(None は全部)
    pub categories: Option<BTreeSet<String>>,
    pub levels: Option<BTreeSet<String>>,
    /// 手動の対応づけ(A の鍵, B の鍵)
    pub manual: Vec<(ElementId, ElementId)>,
}

impl DiffOpts {
    /// 「この 2 つは同じ要素」を足した設定
    pub fn with_manual(&self, a: ElementId, b: ElementId) -> DiffOpts {
        let mut o = self.clone();
        o.manual.retain(|m| m.0 != a && m.1 != b);
        o.manual.push((a, b));
        o
    }
}

impl Default for DiffOpts {
    fn default() -> Self {
        Self {
            move_tol: 0.005,
            rot_tol: 0.5_f64.to_radians(),
            size_tol: 0.001,
            num_tol: 1e-6,
            match_radius: 20.0,
            rename_radius: 0.5,
            id_mode: IdMode::Auto,
            categories: None,
            levels: None,
            manual: Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IdMode {
    /// 同じ ID の要素の種類・名前がほぼ一致するなら ID を信用する
    Auto,
    Always,
    Never,
}

/// 数量(m・m²・m³)
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Qty {
    pub length: f64,
    pub area: f64,
    pub volume: f64,
}

impl std::ops::AddAssign for Qty {
    fn add_assign(&mut self, o: Qty) {
        self.length += o.length;
        self.area += o.area;
        self.volume += o.volume;
    }
}

/// 比較に使う要素の要約(文書から取り出した値。文書への参照は持たない)
#[derive(Clone, Debug, PartialEq)]
pub struct Elem {
    /// 側の鍵(`key(文書番号, ID)`)
    pub id: ElementId,
    pub kind: Option<Kind>,
    pub category: String,
    pub name: String,
    /// レベルの名前(なければ空)
    pub level: String,
    pub level_elev: Option<f64>,
    /// 位置(外接箱の中心)と外形寸法(m)
    pub pos: Option<[f64; 3]>,
    pub size: Option<[f64; 3]>,
    /// Transform の z まわりの回転(rad)
    pub rot: f64,
    pub qty: Qty,
}

/// 対応づけの根拠
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MatchBy {
    Manual,
    Id,
    Name,
    /// 名前が変わった要素を、種類・カテゴリ・位置で
    Position,
}

impl MatchBy {
    pub fn label(self) -> &'static str {
        match self {
            MatchBy::Manual => "手動",
            MatchBy::Id => "ID",
            MatchBy::Name => "名前+位置",
            MatchBy::Position => "位置",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Pair {
    pub a: ElementId,
    pub b: ElementId,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Moved {
    pub pair: Pair,
    pub from: [f64; 3],
    pub to: [f64; 3],
    /// to - from(m)
    pub delta: [f64; 3],
    /// 移動距離(m)
    pub dist: f64,
    /// 回転の変化(rad、新 - 旧)
    pub rot: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PropChange {
    pub component: String,
    pub old: Option<Value>,
    pub new: Option<Value>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Changed {
    pub pair: Option<Pair>,
    pub props: Vec<PropChange>,
    /// 外形寸法の前後(m)
    pub shape: Option<([f64; 3], [f64; 3])>,
    pub name: Option<(String, String)>,
    pub category: Option<(String, String)>,
    pub level: Option<(String, String)>,
}

impl Changed {
    fn is_empty(&self) -> bool {
        self.props.is_empty()
            && self.shape.is_none()
            && self.name.is_none()
            && self.category.is_none()
            && self.level.is_none()
    }
}

/// 要素の状態(色分け・凡例・表のキー)
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Status {
    Added,
    Removed,
    Moved,
    Changed,
    Unchanged,
}

impl Status {
    pub const ALL: [Status; 5] = [
        Status::Added,
        Status::Removed,
        Status::Moved,
        Status::Changed,
        Status::Unchanged,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Status::Added => "追加",
            Status::Removed => "削除",
            Status::Moved => "移動",
            Status::Changed => "変更",
            Status::Unchanged => "変更なし",
        }
    }
}

/// 比較結果
#[derive(Clone, Debug, Default)]
pub struct DocDiff {
    /// B にだけある要素(B の鍵)
    pub added: Vec<ElementId>,
    /// A にだけある要素(A の鍵)
    pub removed: Vec<ElementId>,
    pub moved: Vec<Moved>,
    pub changed: Vec<(Pair, Changed)>,
    pub unchanged: Vec<Pair>,
    /// B の鍵 → (対応する A の鍵, 根拠)
    pub matched_by: HashMap<ElementId, (ElementId, MatchBy)>,
    /// 比較した全要素(A・B)
    pub a: Vec<Elem>,
    pub b: Vec<Elem>,
    /// ID を信用した(2 つの版が同じ系列)か
    pub series: bool,
    pub opts: DiffOpts,
    idx_a: HashMap<ElementId, usize>,
    idx_b: HashMap<ElementId, usize>,
    st_a: HashMap<ElementId, Status>,
    st_b: HashMap<ElementId, Status>,
    pair_of_a: HashMap<ElementId, ElementId>,
}

impl DocDiff {
    pub fn elem_a(&self, k: ElementId) -> Option<&Elem> {
        self.idx_a.get(&k).map(|&i| &self.a[i])
    }

    pub fn elem_b(&self, k: ElementId) -> Option<&Elem> {
        self.idx_b.get(&k).map(|&i| &self.b[i])
    }

    /// B の要素の状態(B の鍵)
    pub fn status_b(&self, k: ElementId) -> Option<Status> {
        self.st_b.get(&k).copied()
    }

    /// A の要素の状態(A の鍵)。対応先がある要素は B と同じ状態
    pub fn status_a(&self, k: ElementId) -> Option<Status> {
        self.st_a.get(&k).copied()
    }

    /// A の要素に対応する B の要素
    pub fn partner_of_a(&self, k: ElementId) -> Option<ElementId> {
        self.pair_of_a.get(&k).copied()
    }

    pub fn moved_of(&self, b: ElementId) -> Option<&Moved> {
        self.moved.iter().find(|m| m.pair.b == b)
    }

    pub fn changed_of(&self, b: ElementId) -> Option<&Changed> {
        self.changed.iter().find(|c| c.0.b == b).map(|c| &c.1)
    }

    pub fn count(&self, s: Status) -> usize {
        match s {
            Status::Added => self.added.len(),
            Status::Removed => self.removed.len(),
            Status::Moved => self.moved.len(),
            Status::Changed => self.changed.len(),
            Status::Unchanged => self.unchanged.len(),
        }
    }
}

// ---- 取り出し ----

struct Info {
    e: Elem,
    comps: BTreeMap<String, Value>,
    positional: BTreeSet<String>,
    /// 座標を持つ component の点(順序つき)。全部が同じだけずれていれば、剛体の移動
    pts: Vec<[f64; 3]>,
    type_name: String,
}

fn coord_points(v: &Value, c: Coord, out: &mut Vec<[f64; 3]>) {
    let num = |v: &Value| v.as_f64();
    let pt = |v: &Value| -> Option<[f64; 3]> {
        let a = v.as_array()?;
        Some([num(a.first()?)?, num(a.get(1)?)?, a.get(2).and_then(num).unwrap_or(0.0)])
    };
    match c {
        Coord::Xy | Coord::Xyz => out.extend(pt(v)),
        Coord::XyList | Coord::XyzList => out.extend(v.as_array().into_iter().flatten().filter_map(pt)),
        Coord::XyListList => out.extend(
            v.as_array()
                .into_iter()
                .flatten()
                .flat_map(|r| r.as_array().into_iter().flatten().filter_map(pt)),
        ),
        Coord::RotZ => {}
    }
}

fn extract(side: &Side, opts: &DiffOpts) -> Vec<Info> {
    let mut out = Vec::new();
    // フロアごとのファイルが共有する要素(レベル・通り芯・工事情報)は、最初のファイルの分だけ数える
    let mut seen: std::collections::HashSet<(u64, Option<Kind>, String)> = Default::default();
    for (di, (doc, lib)) in side.docs.iter().enumerate() {
        let infos: Vec<_> = doc.components().filter(|i| !i.derived).cloned().collect();
        let mut ids: Vec<ElementId> = doc.query::<&ElementId>().iter().copied().collect();
        ids.sort();
        for id in ids {
            let kind = doc.get::<Kind>(id).copied();
            let category = doc.get::<Category>(id).map_or(String::new(), |c| c.0.clone());
            let mut name = doc.get::<Name>(id).map_or(String::new(), |n| n.0.clone());
            // レベルは名前で比べる(版が違うと ID が変わりうる)
            let (level, level_elev) = if kind == Some(Kind::Level) {
                (name.clone(), doc.get::<Elevation>(id).map(|e| e.0))
            } else {
                match doc.get::<Level>(id).map(|l| l.0) {
                    Some(l) => (
                        doc.get::<Name>(l).map_or(String::new(), |n| n.0.clone()),
                        doc.get::<Elevation>(l).map(|e| e.0),
                    ),
                    None => (String::new(), None),
                }
            };
            if opts.categories.as_ref().is_some_and(|s| !s.contains(&category))
                || opts.levels.as_ref().is_some_and(|s| !s.contains(&level))
            {
                continue;
            }
            if name.is_empty() && kind.is_none() && category.is_empty() {
                name = id.to_string();
            }
            if side.docs.len() > 1 && doc.get::<Level>(id).is_none() && !seen.insert((id.0, kind, name.clone())) {
                continue;
            }
            let mut comps = BTreeMap::new();
            let mut positional = BTreeSet::new();
            let mut pts = Vec::new();
            for info in &infos {
                if matches!(
                    info.name.as_str(),
                    "Name" | "Kind" | "Category" | "Level" | "Transform" | "TypeRef"
                ) {
                    continue;
                }
                let Ok(Some(v)) = doc.get_value(id, &info.name) else {
                    continue;
                };
                if !info.coords.is_empty() {
                    positional.insert(info.name.clone());
                    for (f, c) in &info.coords {
                        if let Some(x) = v.get(f.as_str()).or(f.is_empty().then_some(&v)) {
                            coord_points(x, *c, &mut pts);
                        }
                    }
                }
                comps.insert(info.name.clone(), v);
            }
            // 座標の宣言がなくても、輪郭(boundary)を持つ component(室)は位置に使う
            if pts.is_empty() {
                for v in comps.values() {
                    if let Some(b) = v.get("boundary") {
                        coord_points(b, Coord::XyList, &mut pts);
                    }
                }
            }
            let tr = doc.get::<Transform>(id).copied();
            let g = doc.get::<Geometry>(id);
            let (pos, size) = match g {
                Some(g) if g.bounds.min.iter().chain(&g.bounds.max).all(|v| v.is_finite()) => {
                    let b = &g.bounds;
                    (Some(b.center()), Some([0, 1, 2].map(|k| b.max[k] - b.min[k])))
                }
                _ if !pts.is_empty() => {
                    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
                    for p in &pts {
                        for k in 0..3 {
                            lo[k] = lo[k].min(p[k]);
                            hi[k] = hi[k].max(p[k]);
                        }
                    }
                    (
                        Some([0, 1, 2].map(|k| (lo[k] + hi[k]) / 2.0)),
                        Some([0, 1, 2].map(|k| hi[k] - lo[k])),
                    )
                }
                _ => (tr.map(|t| t.translation), None),
            };
            let qty = quantity(doc, *lib, id, kind, g, size);
            let type_name = doc
                .get::<TypeRef>(id)
                .and_then(|t| doc.get::<Name>(t.0))
                .map_or(String::new(), |n| n.0.clone());
            let mut tpts = Vec::new();
            if let Some(t) = tr {
                tpts.push(t.translation);
            }
            tpts.extend(pts.iter().copied());
            out.push(Info {
                pts: tpts,
                e: Elem {
                    id: key(di, id),
                    kind,
                    category,
                    name,
                    level,
                    level_elev,
                    pos,
                    size,
                    rot: tr.map_or(0.0, |t| t.rotation_z),
                    qty,
                },
                comps,
                positional,
                type_name,
            });
        }
    }
    out
}

/// 数量。形状があればメッシュの体積、室は面積(`RoomMetrics`)。長さは線状の部材の長辺、面積は体積 / 厚さ
fn quantity(
    doc: &Document,
    lib: Option<&MeshLibrary>,
    id: ElementId,
    kind: Option<Kind>,
    g: Option<&Geometry>,
    size: Option<[f64; 3]>,
) -> Qty {
    let mut q = Qty::default();
    if kind == Some(Kind::Room)
        && let Ok(Some(m)) = doc.get_value(id, "RoomMetrics")
    {
        q.area = m.get("area").and_then(Value::as_f64).unwrap_or(0.0);
        return q;
    }
    let Some(size) = size else { return q };
    q.volume = g
        .and_then(|g| lib.and_then(|l| l.get(g.mesh)).map(|m| m.volume_in(&g.transform).abs()))
        .unwrap_or(size[0] * size[1] * size[2]);
    let (horiz, dz) = (size[0].max(size[1]), size[2]);
    match kind {
        Some(Kind::Wall | Kind::Beam | Kind::Brace | Kind::Pipe | Kind::Duct) => q.length = horiz.max(dz.min(horiz)),
        Some(Kind::Column | Kind::Pile) => q.length = dz,
        Some(Kind::Slab | Kind::Roof | Kind::Footing) if dz > 1e-9 => q.area = q.volume / dz,
        _ => {}
    }
    q
}

// ---- 比較 ----

fn num_eq(a: f64, b: f64, tol: f64) -> bool {
    (a - b).abs() <= tol
}

/// JSON の値を許容つきで比べる。`remap` があれば、整数は「A の ID → B の ID」の対応でも等しいとみなす(別系列の版の参照)
fn json_eq(a: &Value, b: &Value, tol: f64, remap: Option<&HashMap<u64, u64>>) -> bool {
    json_eq_shift(a, b, tol, remap, None)
}

/// `json_eq` に加えて、2・3 個の数の組(座標)は `shift` だけずれていてもよい(移動した要素の、位置から導出した値)
fn json_eq_shift(a: &Value, b: &Value, tol: f64, remap: Option<&HashMap<u64, u64>>, shift: Option<[f64; 3]>) -> bool {
    if let (Some(sh), Value::Array(x), Value::Array(y)) = (shift, a, b)
        && (2..=3).contains(&x.len())
        && x.len() == y.len()
        && x.iter().chain(y).all(Value::is_number)
    {
        let f = |v: &Value| v.as_f64().unwrap_or(f64::NAN);
        if (0..x.len()).all(|k| num_eq(f(&y[k]), f(&x[k]) + sh[k], tol)) {
            return true;
        }
    }
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => {
            if let (Some(p), Some(q)) = (x.as_u64(), y.as_u64())
                && (p == q || remap.is_some_and(|m| m.get(&p) == Some(&q)))
            {
                return true;
            }
            num_eq(x.as_f64().unwrap_or(f64::NAN), y.as_f64().unwrap_or(f64::NAN), tol)
        }
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(p, q)| json_eq_shift(p, q, tol, remap, shift))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(k, v)| y.get(k).is_some_and(|w| json_eq_shift(v, w, tol, remap, shift)))
        }
        _ => a == b,
    }
}

/// 点の並びがすべて同じベクトルだけずれていれば、そのベクトル(点の数が違う・ずれが一様でない・点がないなら `None`)
fn rigid_delta(a: &[[f64; 3]], b: &[[f64; 3]], tol: f64) -> Option<[f64; 3]> {
    if a.is_empty() || a.len() != b.len() {
        return None;
    }
    let d = [0, 1, 2].map(|k| b[0][k] - a[0][k]);
    a.iter()
        .zip(b)
        .all(|(p, q)| (0..3).all(|k| num_eq(q[k] - p[k], d[k], tol.max(1e-9))))
        .then_some(d)
}

fn dist(a: [f64; 3], b: [f64; 3]) -> f64 {
    (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f64>().sqrt()
}

/// 貪欲な最近傍の対応づけ。`a`・`b` は Info の添字、距離が `radius` 以下の組を近い順に確定する。位置のない要素は距離 0 とみなす
fn greedy(a: &[usize], b: &[usize], pa: &[Info], pb: &[Info], radius: f64) -> Vec<(usize, usize)> {
    let cell = radius.max(1e-6);
    let c = |p: [f64; 3]| ((p[0] / cell).floor() as i64, (p[1] / cell).floor() as i64);
    let mut grid: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    let mut nopos = Vec::new();
    for &j in b {
        match pb[j].e.pos {
            Some(p) => grid.entry(c(p)).or_default().push(j),
            None => nopos.push(j),
        }
    }
    let mut pairs: Vec<(f64, usize, usize)> = Vec::new();
    for &i in a {
        match pa[i].e.pos {
            Some(p) => {
                let (cx, cy) = c(p);
                for dx in -1..=1 {
                    for dy in -1..=1 {
                        for &j in grid.get(&(cx + dx, cy + dy)).into_iter().flatten() {
                            let d = dist(p, pb[j].e.pos.expect("格子には位置あり"));
                            if d <= radius {
                                pairs.push((d, i, j));
                            }
                        }
                    }
                }
                pairs.extend(nopos.iter().map(|&j| (0.0, i, j)));
            }
            None => pairs.extend(b.iter().map(|&j| (0.0, i, j))),
        }
    }
    pairs.sort_by(|x, y| x.0.total_cmp(&y.0).then(x.1.cmp(&y.1)).then(x.2.cmp(&y.2)));
    let (mut ua, mut ub) = (BTreeSet::new(), BTreeSet::new());
    let mut out = Vec::new();
    for (_, i, j) in pairs {
        if ua.insert(i) {
            if ub.insert(j) {
                out.push((i, j));
            } else {
                ua.remove(&i);
            }
        }
    }
    out
}

/// 2 つの側を比べる
pub fn compare(a: &Side, b: &Side, opts: &DiffOpts) -> DocDiff {
    let ia = extract(a, opts);
    let ib = extract(b, opts);
    // 複数文書の側どうしでは、文書番号を除いた ID で比べる(フロアごとのファイルは同じ ID の系列から作られたことが多い)
    let multi = a.docs.len() > 1 || b.docs.len() > 1;
    let loc = |k: ElementId| if multi { split(k).1 } else { k };
    let by_key_b: HashMap<ElementId, usize> = ib.iter().enumerate().map(|(j, x)| (loc(x.e.id), j)).collect();

    // 同じ系列か(同じ ID の要素の種類と名前がほぼ一致するか)
    let same = ia
        .iter()
        .filter(|x| {
            by_key_b
                .get(&loc(x.e.id))
                .is_some_and(|&j| ib[j].e.kind == x.e.kind && ib[j].e.name == x.e.name)
        })
        .count();
    let series = match opts.id_mode {
        IdMode::Always => true,
        IdMode::Never => false,
        IdMode::Auto => !ia.is_empty() && !ib.is_empty() && same * 2 >= ia.len().min(ib.len()),
    };

    let mut ma: Vec<Option<(usize, MatchBy)>> = vec![None; ia.len()];
    let mut mb: Vec<Option<usize>> = vec![None; ib.len()];
    let idx_a: HashMap<ElementId, usize> = ia.iter().enumerate().map(|(i, x)| (x.e.id, i)).collect();
    let set = |i: usize, j: usize, by: MatchBy, ma: &mut Vec<Option<(usize, MatchBy)>>, mb: &mut Vec<Option<usize>>| {
        ma[i] = Some((j, by));
        mb[j] = Some(i);
    };
    for &(x, y) in &opts.manual {
        if let (Some(&i), Some(&j)) = (idx_a.get(&x), by_key_b.get(&loc(y)))
            && ma[i].is_none()
            && mb[j].is_none()
        {
            set(i, j, MatchBy::Manual, &mut ma, &mut mb);
        }
    }
    if series {
        for (i, x) in ia.iter().enumerate() {
            if ma[i].is_none()
                && let Some(&j) = by_key_b.get(&loc(x.e.id))
                && mb[j].is_none()
                && ib[j].e.kind == x.e.kind
                && (!multi || ib[j].e.name == x.e.name)
            {
                set(i, j, MatchBy::Id, &mut ma, &mut mb);
            }
        }
    }
    // 種類 + 名前 → 位置が近いもの
    for (pass, radius) in [
        (MatchBy::Name, opts.match_radius),
        (MatchBy::Position, opts.rename_radius),
    ] {
        let gk = |x: &Info| match pass {
            MatchBy::Name => (x.e.kind, x.e.name.clone()),
            _ => (x.e.kind, x.e.category.clone()),
        };
        let mut ga: HashMap<_, Vec<usize>> = HashMap::new();
        let mut gb: HashMap<_, Vec<usize>> = HashMap::new();
        for (i, x) in ia.iter().enumerate().filter(|(i, _)| ma[*i].is_none()) {
            if pass != MatchBy::Name || !x.e.name.is_empty() {
                ga.entry(gk(x)).or_default().push(i);
            }
        }
        for (j, x) in ib.iter().enumerate().filter(|(j, _)| mb[*j].is_none()) {
            if pass != MatchBy::Name || !x.e.name.is_empty() {
                gb.entry(gk(x)).or_default().push(j);
            }
        }
        let mut keys: Vec<_> = ga.keys().cloned().collect();
        keys.sort_by_key(|k| format!("{k:?}"));
        for k in keys {
            let Some(bs) = gb.get(&k) else { continue };
            // 位置のない要素どうしは、同じ名前が 1 つずつのときだけ対応づける
            if pass == MatchBy::Position && ga[&k].iter().any(|&i| ia[i].e.pos.is_none()) {
                continue;
            }
            for (i, j) in greedy(&ga[&k], bs, &ia, &ib, radius) {
                set(i, j, pass, &mut ma, &mut mb);
            }
        }
    }

    // 別系列の版では、参照(整数の ID)を対応づけの結果で読み替えて比べる
    let remap: Option<HashMap<u64, u64>> = (!series).then(|| {
        ma.iter()
            .enumerate()
            .filter_map(|(i, m)| m.map(|(j, _)| (split(ia[i].e.id).1.0, split(ib[j].e.id).1.0)))
            .collect()
    });

    let mut d = DocDiff {
        series,
        opts: opts.clone(),
        ..Default::default()
    };
    for (i, m) in ma.iter().enumerate() {
        let Some((j, by)) = *m else {
            d.removed.push(ia[i].e.id);
            d.st_a.insert(ia[i].e.id, Status::Removed);
            continue;
        };
        let (x, y) = (&ia[i], &ib[j]);
        let pair = Pair { a: x.e.id, b: y.e.id };
        d.matched_by.insert(y.e.id, (x.e.id, by));
        d.pair_of_a.insert(x.e.id, y.e.id);
        let (mv, ch) = classify(x, y, pair, opts, remap.as_ref());
        let st = match (&mv, ch.as_ref().is_some_and(|c| !c.is_empty())) {
            (_, true) => Status::Changed,
            (Some(_), false) => Status::Moved,
            (None, false) => Status::Unchanged,
        };
        if let Some(m) = mv {
            d.moved.push(m);
        }
        match st {
            Status::Unchanged => d.unchanged.push(pair),
            _ => {
                if let Some(c) = ch.filter(|c| !c.is_empty()) {
                    d.changed.push((pair, c));
                }
            }
        }
        d.st_a.insert(x.e.id, st);
        d.st_b.insert(y.e.id, st);
    }
    for (j, m) in mb.iter().enumerate() {
        if m.is_none() {
            d.added.push(ib[j].e.id);
            d.st_b.insert(ib[j].e.id, Status::Added);
        }
    }
    d.a = ia.into_iter().map(|x| x.e).collect();
    d.b = ib.into_iter().map(|x| x.e).collect();
    d.idx_a = d.a.iter().enumerate().map(|(i, x)| (x.id, i)).collect();
    d.idx_b = d.b.iter().enumerate().map(|(i, x)| (x.id, i)).collect();
    d
}

fn classify(
    x: &Info,
    y: &Info,
    pair: Pair,
    o: &DiffOpts,
    remap: Option<&HashMap<u64, u64>>,
) -> (Option<Moved>, Option<Changed>) {
    let (ea, eb) = (&x.e, &y.e);
    let mut ch = Changed {
        pair: Some(pair),
        ..Default::default()
    };
    let mut moved = None;
    let rot = eb.rot - ea.rot;
    // 座標の点がすべて同じだけずれていれば(ずれ 0 も含む)剛体。外接箱の変化は隣の壁との取り合いなどの導出なので、形状の変更にしない
    let rigid = rigid_delta(&x.pts, &y.pts, o.move_tol);
    let mut shape_changed = false;
    if let (Some(sa), Some(sb)) = (ea.size, eb.size)
        && (0..3).any(|k| !num_eq(sa[k], sb[k], o.size_tol))
        && rigid.is_none()
    {
        ch.shape = Some((sa, sb));
        shape_changed = true;
    }
    let delta = rigid.or_else(|| ea.pos.zip(eb.pos).map(|(p, q)| [0, 1, 2].map(|k| q[k] - p[k])));
    let d = delta.map_or(0.0, |v| (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt());
    // 形が変わっていなければ、中心のずれは移動(形が変わったときのずれは変形の一部)
    let is_move = !shape_changed && d > o.move_tol;
    let is_rot = rot.abs() > o.rot_tol;
    if is_move || is_rot {
        moved = Some(Moved {
            pair,
            from: ea.pos.unwrap_or_default(),
            to: if rigid.is_some() && is_move {
                let p = ea.pos.unwrap_or_default();
                let d = delta.unwrap_or_default();
                [p[0] + d[0], p[1] + d[1], p[2] + d[2]]
            } else {
                eb.pos.unwrap_or_default()
            },
            delta: if is_move { delta.unwrap_or_default() } else { [0.0; 3] },
            dist: if is_move { d } else { 0.0 },
            rot,
        });
    }
    if ea.name != eb.name {
        ch.name = Some((ea.name.clone(), eb.name.clone()));
    }
    if ea.category != eb.category {
        ch.category = Some((ea.category.clone(), eb.category.clone()));
    }
    if ea.level != eb.level {
        ch.level = Some((ea.level.clone(), eb.level.clone()));
    }
    if x.type_name != y.type_name {
        ch.props.push(PropChange {
            component: "TypeRef".into(),
            old: Some(Value::String(x.type_name.clone())),
            new: Some(Value::String(y.type_name.clone())),
        });
    }
    let names: BTreeSet<&String> = x.comps.keys().chain(y.comps.keys()).collect();
    for n in names {
        let (va, vb) = (x.comps.get(n), y.comps.get(n));
        // 位置を持つ component の差は、移動で説明がつくなら移動に任せる
        let pos_c = x.positional.contains(n) || y.positional.contains(n);
        if pos_c && is_move && !shape_changed {
            continue;
        }
        let tol = if pos_c { o.move_tol } else { o.num_tol };
        let eq = match (va, vb) {
            (Some(p), Some(q)) => {
                json_eq(p, q, tol, remap) || (is_move && json_eq_shift(p, q, tol.max(o.move_tol), remap, delta))
            }
            (None, None) => true,
            _ => false,
        };
        if !eq {
            ch.props.push(PropChange {
                component: n.clone(),
                old: va.cloned(),
                new: vb.cloned(),
            });
        }
    }
    (moved, Some(ch))
}

#[cfg(test)]
mod tests;

/// 種類の日本語名
pub fn kind_label(k: Kind) -> &'static str {
    match k {
        Kind::Level => "レベル",
        Kind::Grid => "通り芯",
        Kind::Type => "タイプ",
        Kind::Wall => "壁",
        Kind::Slab => "床",
        Kind::Roof => "屋根",
        Kind::Opening => "開口",
        Kind::Room => "室",
        Kind::Column => "柱",
        Kind::Beam => "梁",
        Kind::Brace => "ブレース",
        Kind::Equipment => "設備機器",
        Kind::Pipe => "配管",
        Kind::Duct => "ダクト",
        Kind::Stair => "階段",
        Kind::Pile => "杭",
        Kind::Footing => "基礎",
        Kind::Rebar => "鉄筋",
    }
}
