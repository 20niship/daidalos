//! 通り芯への連動: 乗っている関係(`GridPins`・`GridRef`)と、動いたときの変更を書き込み前に作る [`Plan`](dry_run と本実行で共通)。

use std::collections::BTreeMap;

use daidalos_core::bevy_ecs::component::Component;
use daidalos_core::components::{GridLine, GridRef, Kind, Level, Name, Transform};
use daidalos_core::{Document, ElementId, bevy_ecs};
use serde::{Deserialize, Serialize};

use crate::model::{OpeningDef, RoomDef, WallDef};

type P = [f64; 2];

/// 壁・梁の端点ごとの通り芯(1 本ならその線上、2 本なら交点)
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct GridPins {
    pub start: Vec<ElementId>,
    pub end: Vec<ElementId>,
}

/// 通り芯どうしの永続寸法(平行な 2 本の距離)。`a` が基準(既定で固定)、`b` が動く側。`at` は `a` の始点から寸法線までの距離
#[derive(Component, Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct GridDim {
    pub a: ElementId,
    pub b: ElementId,
    pub at: f64,
}

impl GridDim {
    /// 寸法線の両端(a 上の点・b 上の垂線の足)と距離(m)
    pub fn points(&self, doc: &Document) -> Option<(P, P, f64)> {
        let (ga, gb) = (doc.get::<GridLine>(self.a)?, doc.get::<GridLine>(self.b)?);
        let u = unit(ga)?;
        let pa = [ga.start[0] + u[0] * self.at, ga.start[1] + u[1] * self.at];
        let pb = project(gb, pa);
        Some((pa, pb, (pb[0] - pa[0]).hypot(pb[1] - pa[1])))
    }
}

fn near(a: P, b: P) -> bool {
    (a[0] - b[0]).hypot(a[1] - b[1]) < 1e-6
}

/// 通り芯の向き `u` の法線(座標の和が増える側。X 通りは +x、Y 通りは +y)
pub fn normal(u: P) -> P {
    if u[0] - u[1] < 0.0 {
        [u[1], -u[0]]
    } else {
        [-u[1], u[0]]
    }
}

pub fn unit(g: &GridLine) -> Option<P> {
    let (dx, dy) = (g.end[0] - g.start[0], g.end[1] - g.start[1]);
    let l = dx.hypot(dy);
    (l > 1e-9).then(|| [dx / l, dy / l])
}

/// 無限直線への垂線の足
pub fn project(g: &GridLine, p: P) -> P {
    let u = unit(g).unwrap_or([1.0, 0.0]);
    let t = (p[0] - g.start[0]) * u[0] + (p[1] - g.start[1]) * u[1];
    [g.start[0] + u[0] * t, g.start[1] + u[1] * t]
}

/// 点から無限直線までの距離
pub fn dist(g: &GridLine, p: P) -> f64 {
    let q = project(g, p);
    (p[0] - q[0]).hypot(p[1] - q[1])
}

/// 無限直線どうしの交点(平行なら `None`)
pub fn cross(a: &GridLine, b: &GridLine) -> Option<P> {
    let (ua, ub) = (unit(a)?, unit(b)?);
    let det = ua[0] * ub[1] - ua[1] * ub[0];
    if det.abs() < 1e-9 {
        return None;
    }
    let (dx, dy) = (b.start[0] - a.start[0], b.start[1] - a.start[1]);
    let t = (dx * ub[1] - dy * ub[0]) / det;
    Some([a.start[0] + ua[0] * t, a.start[1] + ua[1] * t])
}

/// 通り芯(ID と形)の一覧
pub fn grids(doc: &Document) -> BTreeMap<ElementId, GridLine> {
    doc.query::<(&ElementId, &Kind, &GridLine)>()
        .iter()
        .filter(|(_, k, _)| **k == Kind::Grid)
        .map(|(i, _, g)| (*i, *g))
        .collect()
}

/// 基準線 `Line`(柱・梁・ブレース。他ドメインの component なので名前で読む)
pub fn line_of(doc: &Document, id: ElementId) -> Option<[[f64; 3]; 2]> {
    let v = doc.get_value(id, "Line").ok()??;
    let pt = |k: &str| {
        let a = v.get(k)?.as_array()?;
        Some([a.first()?.as_f64()?, a.get(1)?.as_f64()?, a.get(2)?.as_f64()?])
    };
    Some([pt("start")?, pt("end")?])
}

fn line_member(k: Kind) -> bool {
    matches!(k, Kind::Column | Kind::Beam | Kind::Brace)
}

fn placed(k: Kind) -> bool {
    matches!(k, Kind::Column | Kind::Pile | Kind::Footing)
}

/// 平面上の「端点の持ち主」。壁・線材の端(`end` 0/1)、配置の要素(`end` 0)
struct Slot {
    id: ElementId,
    end: usize,
    old: P,
    pins: Vec<ElementId>,
    /// 1 本だけの GridRef を持つ線材の端(結びつきが他になければその線上に載せる)
    loose: Option<ElementId>,
}

#[derive(Default, Debug)]
pub struct Plan {
    pub grids: BTreeMap<ElementId, GridLine>,
    pub walls: BTreeMap<ElementId, WallDef>,
    pub lines: BTreeMap<ElementId, [[f64; 3]; 2]>,
    pub places: BTreeMap<ElementId, Transform>,
    pub rooms: BTreeMap<ElementId, Vec<P>>,
    /// 動いた要素と移動量(開口は壁と一緒に動くので壁の移動量)
    pub moved: Vec<(ElementId, [f64; 3])>,
}

pub enum Edit {
    Grids(BTreeMap<ElementId, GridLine>),
    /// 壁を平行移動する(室の移動・辺の移動)
    Walls(BTreeMap<ElementId, P>),
}

fn name_of(doc: &Document, id: ElementId) -> String {
    doc.get::<Name>(id).map_or_else(|| id.to_string(), |n| n.0.clone())
}

fn slots(doc: &Document) -> Vec<Slot> {
    let mut v = Vec::new();
    let pins_of = |id: ElementId| doc.get::<GridPins>(id).cloned();
    for (id, w) in doc.query::<(&ElementId, &WallDef)>().iter() {
        let p = pins_of(*id).unwrap_or_default();
        v.push(Slot {
            id: *id,
            end: 0,
            old: w.start,
            pins: p.start,
            loose: None,
        });
        v.push(Slot {
            id: *id,
            end: 1,
            old: w.end,
            pins: p.end,
            loose: None,
        });
    }
    for (id, k) in doc.query::<(&ElementId, &Kind)>().iter() {
        let refs = doc.get::<GridRef>(*id).map(|g| g.0.clone()).unwrap_or_default();
        if line_member(*k)
            && let Some(l) = line_of(doc, *id)
        {
            let vertical = near([l[0][0], l[0][1]], [l[1][0], l[1][1]]);
            let p = pins_of(*id).unwrap_or_default();
            for (e, pt) in l.iter().enumerate() {
                let old = [pt[0], pt[1]];
                let (pins, loose) = if vertical {
                    (refs.iter().take(2).copied().collect(), None)
                } else {
                    let own = if e == 0 { &p.start } else { &p.end };
                    (own.clone(), (own.is_empty() && refs.len() == 1).then(|| refs[0]))
                };
                v.push(Slot {
                    id: *id,
                    end: e,
                    old,
                    pins,
                    loose,
                });
            }
        } else if placed(*k)
            && let Some(t) = doc.get::<Transform>(*id)
        {
            let old = [t.translation[0], t.translation[1]];
            v.push(Slot {
                id: *id,
                end: 0,
                old,
                pins: refs.iter().take(2).copied().collect(),
                loose: None,
            });
        }
    }
    v
}

/// ピンの通り芯(動いた形があればそれ)に対する `old` の新しい位置。ピンのどれも動かなければ `None`
fn pinned(
    doc: &Document,
    new: &BTreeMap<ElementId, GridLine>,
    pins: &[ElementId],
    old: P,
) -> Result<Option<P>, String> {
    if pins.is_empty() || !pins.iter().any(|p| new.contains_key(p)) {
        return Ok(None);
    }
    let g = |id: &ElementId| new.get(id).or_else(|| doc.get::<GridLine>(*id)).copied();
    let ls: Vec<GridLine> = pins.iter().filter_map(g).collect();
    match &ls[..] {
        [a] => Ok(Some(project(a, old))),
        [a, b, ..] => cross(a, b).map(Some).ok_or_else(|| {
            format!(
                "通り芯 {}・{} が交差しなくなるため動かせません",
                name_of(doc, pins[0]),
                name_of(doc, pins[1])
            )
        }),
        [] => Ok(None),
    }
}

/// 変更の計算。矛盾(交差しない・壁の長さが 0・開口がはみ出す・ロックした寸法が保てない)は `Err` で、何も書かない
pub fn plan(doc: &Document, edit: &Edit) -> Result<Plan, String> {
    let (new_grids, wall_delta) = match edit {
        Edit::Grids(g) => (g.clone(), BTreeMap::new()),
        Edit::Walls(d) => (BTreeMap::new(), d.clone()),
    };
    // 壁の平行移動(室・辺)は、動かした壁と同じレベルの壁だけが追従する。柱・梁・他の階は動かさない
    let level_of = |i: ElementId| doc.get::<Level>(i).map(|l| l.0);
    let scope: Option<Vec<Option<ElementId>>> = match edit {
        Edit::Walls(d) => Some(d.keys().map(|i| level_of(*i)).collect()),
        Edit::Grids(_) => None,
    };
    let in_scope = |i: ElementId| {
        scope
            .as_ref()
            .is_none_or(|s| doc.get::<WallDef>(i).is_some() && s.contains(&level_of(i)))
    };
    let all: Vec<Slot> = slots(doc).into_iter().filter(|s| in_scope(s.id)).collect();
    // 1. 直接決まる端点(ピン・平行移動)
    let mut new: Vec<Option<P>> = Vec::new();
    let mut map: Vec<(P, P)> = Vec::new();
    for s in &all {
        let direct = match wall_delta.get(&s.id) {
            Some(d) if doc.get::<WallDef>(s.id).is_some() => Some([s.old[0] + d[0], s.old[1] + d[1]]),
            _ => pinned(doc, &new_grids, &s.pins, s.old)?,
        };
        if let Some(p) = direct
            && !near(p, s.old)
        {
            map.push((s.old, p));
        }
        new.push(direct);
    }
    // 2. 他の端点: 動いた点に重なっていれば一緒に動く(接続壁・柱に載る梁)。残りの 1 本参照の線材は線上へ
    for (i, s) in all.iter().enumerate() {
        if new[i].is_some() {
            continue;
        }
        let hit = map.iter().find(|(o, _)| near(*o, s.old)).map(|(_, n)| *n);
        new[i] = hit.or_else(|| {
            let g = new_grids.get(&s.loose?)?;
            Some(project(g, s.old))
        });
    }
    let mut p = Plan {
        grids: new_grids,
        ..Plan::default()
    };
    let shift = |a: P, b: P| [b[0] - a[0], b[1] - a[1], 0.0];
    let mut by_id: BTreeMap<ElementId, Vec<(usize, P, P)>> = BTreeMap::new();
    for (i, s) in all.iter().enumerate() {
        if let Some(n) = new[i].filter(|n| !near(*n, s.old)) {
            by_id.entry(s.id).or_default().push((s.end, s.old, n));
        }
    }
    for (id, ch) in &by_id {
        let mean = {
            let k = ch.len() as f64;
            let d: [f64; 3] = ch.iter().fold([0.0; 3], |a, c| {
                let s = shift(c.1, c.2);
                [a[0] + s[0], a[1] + s[1], 0.0]
            });
            [d[0] / k, d[1] / k, 0.0]
        };
        if let Some(mut w) = doc.get::<WallDef>(*id).copied() {
            for (e, _, n) in ch {
                if *e == 0 { w.start = *n } else { w.end = *n }
            }
            if w.length() < 0.01 {
                return Err(format!("{} の長さが 0 になるため動かせません", name_of(doc, *id)));
            }
            p.walls.insert(*id, w);
        } else if let Some(mut l) = line_of(doc, *id) {
            for (e, _, n) in ch {
                l[*e][0] = n[0];
                l[*e][1] = n[1];
            }
            p.lines.insert(*id, l);
        } else if let Some(mut t) = doc.get::<Transform>(*id).copied() {
            t.translation[0] = ch[0].2[0];
            t.translation[1] = ch[0].2[1];
            p.places.insert(*id, t);
        }
        p.moved.push((*id, mean));
    }
    for (id, g) in &p.grids {
        if let Some(o) = doc.get::<GridLine>(*id) {
            p.moved
                .push((*id, [g.start[0] - o.start[0], g.start[1] - o.start[1], 0.0]));
        }
    }
    check_openings(doc, &mut p)?;
    check_locks(doc, &p)?;
    rooms(doc, &mut p, &map, &|i| {
        scope.as_ref().is_none_or(|s| s.contains(&level_of(i)))
    });
    Ok(p)
}

fn check_openings(doc: &Document, p: &mut Plan) -> Result<(), String> {
    for (id, o) in doc.query::<(&ElementId, &OpeningDef)>().iter() {
        let Some(w) = p.walls.get(&o.host) else { continue };
        if o.offset - o.width / 2.0 < -1e-9 || o.offset + o.width / 2.0 > w.length() + 1e-9 {
            return Err(format!(
                "{} が {} からはみ出すため動かせません",
                name_of(doc, *id),
                name_of(doc, o.host)
            ));
        }
        let d = p.moved.iter().find(|m| m.0 == o.host).map_or([0.0; 3], |m| m.1);
        p.moved.push((*id, d));
    }
    Ok(())
}

fn check_locks(doc: &Document, p: &Plan) -> Result<(), String> {
    for (id, d) in doc.query::<(&ElementId, &crate::dim::DimDef)>().iter() {
        if !d.lock || d.kind != "aligned" || d.hosts.len() != 2 || d.hosts.iter().any(|h| *h < 0) {
            continue;
        }
        let pt = |i: usize| {
            let h = ElementId(d.hosts[i] as u64);
            let w = p.walls.get(&h).or_else(|| doc.get::<WallDef>(h))?;
            Some(if d.ends[i] == 0 { w.start } else { w.end })
        };
        if let (Some(a), Some(b)) = (pt(0), pt(1))
            && ((b[0] - a[0]).hypot(b[1] - a[1]) - d.value).abs() > 1e-6
        {
            return Err(format!(
                "ロックした寸法 {} を保てないため動かせません",
                name_of(doc, *id)
            ));
        }
    }
    Ok(())
}

/// 室の境界を、動いた壁で検出し直した領域に差し替える(動いた頂点の平均が入る領域。見つからなければ頂点だけ写す)
// ponytail: 室は壁から再検出する。T 字で壁の途中に頂点がある室も、領域の内点で対応づける
fn rooms(doc: &Document, p: &mut Plan, map: &[(P, P)], in_scope: &dyn Fn(ElementId) -> bool) {
    if p.walls.is_empty() {
        return;
    }
    for (id, r) in doc.query::<(&ElementId, &RoomDef)>().iter() {
        if !in_scope(*id) {
            continue;
        }
        let mapped: Vec<P> = r
            .boundary
            .iter()
            .map(|v| map.iter().find(|(o, _)| near(*o, *v)).map_or(*v, |m| m.1))
            .collect();
        let k = mapped.len() as f64;
        let c = [
            mapped.iter().map(|q| q[0]).sum::<f64>() / k,
            mapped.iter().map(|q| q[1]).sum::<f64>() / k,
        ];
        let level = doc.get::<Level>(*id).map(|l| l.0);
        let lines: Vec<(P, P)> = crate::cmd::walls_on(doc, level)
            .into_iter()
            .map(|(i, w)| {
                let w = p.walls.get(&i).unwrap_or(&w);
                (w.start, w.end)
            })
            .collect();
        let face = crate::room::detect(&lines, 0.5)
            .into_iter()
            .find(|f| crate::cmd::inside(f, c));
        let b = face.unwrap_or(mapped);
        if b.len() != r.boundary.len() || b.iter().zip(&r.boundary).any(|(a, c)| !near(*a, *c)) {
            p.rooms.insert(*id, b);
        }
    }
}

/// 要素ごとの追従数(状態表示用)。(壁, 柱, 梁, その他)
pub fn counts(doc: &Document, p: &Plan) -> (usize, usize, usize, usize) {
    let (mut col, mut beam, mut other) = (0, 0, 0);
    for id in p.lines.keys().chain(p.places.keys()) {
        match doc.get::<Kind>(*id) {
            Some(Kind::Column) => col += 1,
            Some(Kind::Beam) => beam += 1,
            _ => other += 1,
        }
    }
    (p.walls.len(), col, beam, other)
}

pub fn summary(doc: &Document, p: &Plan) -> String {
    let (w, c, b, o) = counts(doc, p);
    let mut parts = Vec::new();
    for (n, k) in [("壁", w), ("柱", c), ("梁", b), ("他", o)] {
        if k > 0 {
            parts.push(format!("{n} {k}"));
        }
    }
    let r = p.rooms.len();
    if r > 0 {
        parts.push(format!("室 {r}"));
    }
    if parts.is_empty() {
        "追従する要素なし".into()
    } else {
        format!("{} が追従", parts.join("・"))
    }
}

/// 通り芯 `g` に乗っている要素(ピン・GridRef で参照している要素)の数
pub fn riders(doc: &Document, g: ElementId) -> usize {
    let a = doc
        .query::<(&ElementId, &GridRef)>()
        .iter()
        .filter(|(_, r)| r.0.contains(&g))
        .count();
    let b = doc
        .query::<(&ElementId, &GridPins)>()
        .iter()
        .filter(|(i, p)| {
            (p.start.contains(&g) || p.end.contains(&g)) && doc.get::<GridRef>(**i).is_none_or(|r| !r.0.contains(&g))
        })
        .count();
    a + b
}

/// 点 `p` が乗っている通り芯(許容 `tol` m。最大 2 本。1 本目と平行でないものを 2 本目にする)
pub fn pins_at(gs: &BTreeMap<ElementId, GridLine>, p: P, tol: f64) -> Vec<ElementId> {
    let mut out: Vec<ElementId> = Vec::new();
    for (id, g) in gs {
        if dist(g, p) > tol {
            continue;
        }
        match out.first().and_then(|f| gs.get(f)) {
            None => out.push(*id),
            Some(f) if out.len() == 1 && cross(f, g).is_some() => out.push(*id),
            _ => {}
        }
    }
    out
}

/// 通り芯 `id` の両隣(平行で最も近い 2 本)との間隔。(隣の ID、隣の線上の点、`id` 上の点、距離 m)。点は始点から 0.8 m
pub fn neighbors(doc: &Document, id: ElementId) -> Vec<(ElementId, P, P, f64)> {
    let all = grids(doc);
    let Some(g) = all.get(&id) else { return Vec::new() };
    let Some(u) = unit(g) else { return Vec::new() };
    let at = [g.start[0] + u[0] * 0.8, g.start[1] + u[1] * 0.8];
    let n = [-u[1], u[0]];
    let mut side: [Option<(ElementId, P, f64)>; 2] = [None, None];
    for (o, h) in &all {
        if *o == id || unit(h).is_none_or(|v| (u[0] * v[1] - u[1] * v[0]).abs() > 1e-6) {
            continue;
        }
        let q = project(h, at);
        let s = (q[0] - at[0]) * n[0] + (q[1] - at[1]) * n[1];
        let k = usize::from(s > 0.0);
        if s.abs() > 1e-6 && side[k].is_none_or(|b| s.abs() < b.2) {
            side[k] = Some((*o, q, s.abs()));
        }
    }
    side.into_iter().flatten().map(|(o, q, d)| (o, q, at, d)).collect()
}

/// 基準の通り芯(同じ向きに並ぶ通り芯のうち、名前の頭文字が同じシリーズの最初のもの)
pub fn base_of(doc: &Document, id: ElementId) -> Option<ElementId> {
    let all = grids(doc);
    let g = all.get(&id)?;
    let u = unit(g)?;
    let n = normal(u);
    all.iter()
        .filter(|(_, h)| unit(h).is_some_and(|v| (u[0] * v[1] - u[1] * v[0]).abs() < 1e-6))
        .min_by(|a, b| {
            let k = |h: &GridLine| h.start[0] * n[0] + h.start[1] * n[1];
            k(a.1).total_cmp(&k(b.1))
        })
        .map(|x| *x.0)
}

/// 基準側の隣の通り芯と、その間隔(m)。基準自身なら `None`
pub fn toward_base(doc: &Document, id: ElementId) -> Option<(ElementId, f64)> {
    let all = grids(doc);
    let base = all.get(&base_of(doc, id)?)?;
    let me = neighbors(doc, id);
    let mine = dist(base, me.first()?.2);
    me.into_iter()
        .find(|n| dist(base, n.1) < mine - 1e-6)
        .map(|n| (n.0, n.3))
}

/// 基準から順に並ぶ同じ向きの通り芯とその間隔(m)
pub fn series(doc: &Document, id: ElementId) -> Vec<(ElementId, f64)> {
    let all = grids(doc);
    let Some(base) = base_of(doc, id).and_then(|b| all.get(&b)) else {
        return Vec::new();
    };
    let Some(u) = unit(base) else { return Vec::new() };
    let mut v: Vec<(ElementId, f64)> = all
        .iter()
        .filter(|(_, h)| unit(h).is_some_and(|w| (u[0] * w[1] - u[1] * w[0]).abs() < 1e-6))
        .map(|(i, h)| (*i, dist(base, h.start)))
        .collect();
    v.sort_by(|a, b| a.1.total_cmp(&b.1));
    v
}
