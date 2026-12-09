//! 永続寸法と拘束(寸法ロック・EQ)。寸法は壁の端点を参照し、壁が動けば追従する。
//! ロックした寸法は壁を動かしても値を保つ(壁の端点を動かし、端点を共有する壁も一緒に動く)。

use std::collections::{BTreeMap, BTreeSet};

use daidalos_core::bevy_ecs::component::Component;
use daidalos_core::{Document, ElementId, bevy_ecs};
use serde::{Deserialize, Serialize};

use crate::model::WallDef;

type P = [f64; 2];

/// 永続寸法。`kind` は aligned(整列)・linear(直列=最初の 2 点を水平/鉛直)・radius(半径)・angle(角度)
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DimDef {
    pub kind: String,
    /// 参照点(`hosts[i] >= 0` なら、その壁の `ends[i]`(0 始点・1 終点)の位置を使う)
    pub pts: Vec<P>,
    pub hosts: Vec<i64>,
    pub ends: Vec<u32>,
    /// 寸法線を基準線から離す距離(m)
    pub offset: f64,
    pub lock: bool,
    /// 等間隔(EQ)の表示
    pub eq: bool,
    /// 寸法値(m。角度は度)。ロック時はこの値を保つ
    pub value: f64,
    /// 書式: mm(整数)・m(小数 2 桁)
    pub style: String,
    pub prefix: String,
}

fn wall_pt(w: &WallDef, end: u32) -> P {
    if end == 0 { w.start } else { w.end }
}

impl DimDef {
    /// 参照点の現在位置(壁の端点に追従)
    pub fn points(&self, doc: &Document) -> Vec<P> {
        (0..self.pts.len())
            .map(|i| match self.hosts.get(i) {
                Some(h) if *h >= 0 => doc
                    .get::<WallDef>(ElementId(*h as u64))
                    .map_or(self.pts[i], |w| wall_pt(w, self.ends[i])),
                _ => self.pts[i],
            })
            .collect()
    }

    /// 点列から寸法値(m、角度は度)
    pub fn measure(&self, p: &[P]) -> f64 {
        let d = |a: P, b: P| (b[0] - a[0]).hypot(b[1] - a[1]);
        match (self.kind.as_str(), p) {
            ("angle", [c, a, b, ..]) => {
                let (u, v) = ([a[0] - c[0], a[1] - c[1]], [b[0] - c[0], b[1] - c[1]]);
                (u[0] * v[1] - u[1] * v[0])
                    .atan2(u[0] * v[0] + u[1] * v[1])
                    .abs()
                    .to_degrees()
            }
            ("linear", [a, .., b]) => (b[0] - a[0]).abs().max((b[1] - a[1]).abs()),
            (_, [a, .., b]) => d(*a, *b),
            _ => 0.0,
        }
    }

    pub fn text(&self, v: f64) -> String {
        let body = match (self.kind.as_str(), self.style.as_str()) {
            ("angle", _) => format!("{v:.1}°"),
            (_, "m") => format!("{v:.2} m"),
            _ => format!("{:.0}", v * 1000.0),
        };
        let body = if self.kind == "radius" {
            format!("R{body}")
        } else {
            body
        };
        if self.eq {
            format!("{}EQ", self.prefix)
        } else {
            format!("{}{body}", self.prefix)
        }
    }
}

/// 壁の一覧(ID 順)
fn wall_map(doc: &Document) -> BTreeMap<ElementId, WallDef> {
    doc.query::<(&ElementId, &WallDef)>()
        .iter()
        .map(|(i, w)| (*i, *w))
        .collect()
}

fn near(a: P, b: P) -> bool {
    (a[0] - b[0]).hypot(a[1] - b[1]) < 1e-6
}

fn set_end(w: &mut WallDef, end: u32, p: P) {
    if end == 0 { w.start = p } else { w.end = p }
}

/// 壁の端点を動かし、同じ点を共有する壁(接続壁)の端点も一緒に動かす。変えた壁を `changed` に入れる
fn move_end(
    walls: &mut BTreeMap<ElementId, WallDef>,
    changed: &mut BTreeSet<ElementId>,
    id: ElementId,
    end: u32,
    p: P,
) {
    let old = wall_pt(&walls[&id], end);
    let mut hit = vec![(id, end)];
    for (k, w) in walls.iter() {
        for e in 0..2 {
            if *k != id && near(wall_pt(w, e), old) {
                hit.push((*k, e));
            }
        }
    }
    for (k, e) in hit {
        if let Some(w) = walls.get_mut(&k) {
            set_end(w, e, p);
            changed.insert(k);
        }
    }
}

/// 壁が `before` から動いた後の整合: 1) 接続していた壁が追従 2) ロックした寸法の値を保つ。変わった壁の新しい形を返す
pub fn solve(doc: &Document, before: &[(ElementId, WallDef)]) -> BTreeMap<ElementId, WallDef> {
    let mut walls = wall_map(doc);
    let mut changed = BTreeSet::new();
    for (id, old) in before {
        let Some(now) = walls.get(id).copied() else { continue };
        for e in 0..2 {
            let (o, n) = (wall_pt(old, e), wall_pt(&now, e));
            if near(o, n) {
                continue;
            }
            changed.insert(*id);
            for (k, w) in walls.iter_mut() {
                if k == id || before.iter().any(|b| b.0 == *k) {
                    continue;
                }
                for e2 in 0..2 {
                    if near(wall_pt(w, e2), o) {
                        set_end(w, e2, n);
                        changed.insert(*k);
                    }
                }
            }
        }
    }
    // EQ: 3 点の整列寸法(両端 + 中間)は、中間の端点を両端の中点に置く
    for (_, d) in doc.query::<(&ElementId, &DimDef)>().iter() {
        if !d.eq || d.kind != "aligned" || d.hosts.len() != 3 || d.hosts[1] < 0 {
            continue;
        }
        let pt = |i: usize, walls: &BTreeMap<ElementId, WallDef>| -> Option<P> {
            let h = d.hosts[i];
            if h < 0 {
                Some(d.pts[i])
            } else {
                walls.get(&ElementId(h as u64)).map(|w| wall_pt(w, d.ends[i]))
            }
        };
        let (Some(a), Some(b)) = (pt(0, &walls), pt(2, &walls)) else {
            continue;
        };
        let mid = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
        let id = ElementId(d.hosts[1] as u64);
        if walls.get(&id).is_some_and(|w| !near(wall_pt(w, d.ends[1]), mid)) {
            move_end(&mut walls, &mut changed, id, d.ends[1], mid);
        }
    }
    // ponytail: 反復は固定回数(循環するロックは収束しない)。拘束ソルバが要るなら daidalos-dag の導出へ移す
    for _ in 0..8 {
        let mut moved = false;
        for (_, d) in doc.query::<(&ElementId, &DimDef)>().iter() {
            if !d.lock || d.kind != "aligned" || d.hosts.len() != 2 || d.hosts[0] < 0 || d.hosts[1] < 0 {
                continue;
            }
            let (ia, ib) = (ElementId(d.hosts[0] as u64), ElementId(d.hosts[1] as u64));
            let (Some(wa), Some(wb)) = (walls.get(&ia), walls.get(&ib)) else {
                continue;
            };
            let (a, b) = (wall_pt(wa, d.ends[0]), wall_pt(wb, d.ends[1]));
            let len = (b[0] - a[0]).hypot(b[1] - a[1]);
            if (len - d.value).abs() < 1e-7 {
                continue;
            }
            // 動いていない側の端点を動かす。どちらも動いた/動いていないなら終点側
            let move_a = changed.contains(&ib) && !changed.contains(&ia);
            let (fixed, mv, mid, mend) = if move_a {
                (b, a, ia, d.ends[0])
            } else {
                (a, b, ib, d.ends[1])
            };
            let dir = if len > 1e-9 {
                [(mv[0] - fixed[0]) / len, (mv[1] - fixed[1]) / len]
            } else {
                [1.0, 0.0]
            };
            move_end(
                &mut walls,
                &mut changed,
                mid,
                mend,
                [fixed[0] + dir[0] * d.value, fixed[1] + dir[1] * d.value],
            );
            moved = true;
        }
        if !moved {
            break;
        }
    }
    let orig = wall_map(doc);
    walls.into_iter().filter(|(k, w)| orig.get(k) != Some(w)).collect()
}

/// 壁 `id` の長さにロックがかかっているか(同じ壁の両端を結ぶロック寸法)
pub fn length_locked(doc: &Document, id: ElementId) -> bool {
    doc.query::<&DimDef>().iter().any(|d| {
        d.lock && d.hosts.len() >= 2 && d.hosts[0] == d.hosts[1] && d.hosts[0] == id.0 as i64 && d.ends[0] != d.ends[1]
    })
}
