//! 平面図の自動生成: レベルの上 1 m で 3D モデルを水平に切り、切断面・通り芯・寸法・上部の配管を描く。

use std::collections::HashMap;

use daidalos_core::components::{Category, Elevation, GridLine, Kind, Name};
use daidalos_core::{Document, ElementId};
use daidalos_geom::section::{Cut, Section};
use daidalos_geom::{Geom, Geometry};

use crate::ViewState;
use crate::drawing::{Anchor, Drawing, P2};

/// 切断する高さ(レベルから、m)
pub const CUT_HEIGHT: f64 = 1.0;

pub const INK: u32 = 0x1d2126;
pub const GRID: u32 = 0x8a929c;
/// 設備の塗り・ハッチ・輪郭と文字(表示側が配色を差し替えるときの元の色)
pub const EQUIP_FILL: u32 = 0xe3ebf5;
pub const EQUIP_HATCH: u32 = 0xa9bcd4;
pub const EQUIP_LINE: u32 = 0x4f6f96;

/// 平面図の候補要素を高さで引く索引。要素の高さの範囲を 1 m の層に分け、1 つのフロアの図は
/// そのフロアの高さに掛かる要素だけを触る(全要素を舐めない)。ドキュメントが変わるまで使い回す
pub struct PlanIndex {
    key: (u32, usize, usize),
    slabs: HashMap<i64, Vec<ElementId>>,
    /// 層の数が多すぎる(縦に長い)要素
    tall: Vec<ElementId>,
    /// フロア(`Level` component)ごとの要素(ID 順)。`None` はフロアなし
    by_level: HashMap<Option<ElementId>, Vec<ElementId>>,
    /// 窓つきの図用の平面の格子(`CELL` m 角)。高さの層ごと(平面図)と、フロアごと(設備図)
    cells_z: HashMap<(i64, i32, i32), Vec<ElementId>>,
    cells_l: HashMap<(Option<ElementId>, i32, i32), Vec<ElementId>>,
    /// 格子に載せない要素(形状なし・広い・外接箱が有限でない)。窓つきでも常に候補
    always_l: HashMap<Option<ElementId>, Vec<ElementId>>,
}

/// 窓つきの図の格子の 1 辺(m)と、1 つの要素を入れる格子の数の上限
const CELL: f64 = 8.0;
const MAX_CELLS: i64 = 16;

fn cell_range(lo: f64, hi: f64) -> Option<(i32, i32)> {
    let (a, b) = ((lo / CELL).floor(), (hi / CELL).floor());
    (a.is_finite() && b.is_finite() && b - a < MAX_CELLS as f64 && a.abs() < 1e9 && b.abs() < 1e9)
        .then_some((a as i32, b as i32))
}

/// 見上げの配管・ダクトを拾う、切断面から上の範囲(m)
const LOOK_UP: f64 = 12.0;
/// 1 つの要素を入れる層の数の上限
const MAX_SLABS: i64 = 64;

impl PlanIndex {
    fn key(doc: &Document) -> (u32, usize, usize) {
        (doc.world().read_change_tick().get(), doc.len(), doc.oplog().len())
    }

    pub fn build(doc: &Document) -> PlanIndex {
        let mut slabs: HashMap<i64, Vec<ElementId>> = HashMap::new();
        let mut tall = Vec::new();
        let mut by_level: HashMap<Option<ElementId>, Vec<ElementId>> = HashMap::new();
        let mut cells_z: HashMap<(i64, i32, i32), Vec<ElementId>> = HashMap::new();
        let mut cells_l: HashMap<(Option<ElementId>, i32, i32), Vec<ElementId>> = HashMap::new();
        let mut always_l: HashMap<Option<ElementId>, Vec<ElementId>> = HashMap::new();
        // 形状のない要素(端末など)も含める
        for id in doc.query::<&ElementId>().iter() {
            let lv = doc.get::<daidalos_core::components::Level>(*id).map(|l| l.0);
            by_level.entry(lv).or_default().push(*id);
            let cells = doc.get::<Geometry>(*id).and_then(|g| {
                Some((
                    cell_range(g.bounds.min[0], g.bounds.max[0])?,
                    cell_range(g.bounds.min[1], g.bounds.max[1])?,
                ))
            });
            match cells {
                Some(((x0, x1), (y0, y1))) => {
                    for x in x0..=x1 {
                        for y in y0..=y1 {
                            cells_l.entry((lv, x, y)).or_default().push(*id);
                        }
                    }
                }
                None => always_l.entry(lv).or_default().push(*id),
            }
        }
        for (id, g) in doc.query::<(&ElementId, &Geometry)>().iter() {
            let (lo, hi) = (g.bounds.min[2].floor(), g.bounds.max[2].floor());
            if !lo.is_finite() || !hi.is_finite() || hi - lo >= MAX_SLABS as f64 {
                tall.push(*id);
                continue;
            }
            let Some(((x0, x1), (y0, y1))) =
                cell_range(g.bounds.min[0], g.bounds.max[0]).zip(cell_range(g.bounds.min[1], g.bounds.max[1]))
            else {
                tall.push(*id);
                continue;
            };
            for k in lo as i64..=hi as i64 {
                slabs.entry(k).or_default().push(*id);
                for x in x0..=x1 {
                    for y in y0..=y1 {
                        cells_z.entry((k, x, y)).or_default().push(*id);
                    }
                }
            }
        }
        PlanIndex {
            key: Self::key(doc),
            slabs,
            tall,
            cells_z,
            cells_l,
            always_l,
            by_level: by_level
                .into_iter()
                .map(|(k, mut v)| {
                    v.sort();
                    (k, v)
                })
                .collect(),
        }
    }

    /// 文書が変わっていれば作り直す
    pub fn refresh<'a>(doc: &Document, cache: &'a mut Option<PlanIndex>) -> &'a PlanIndex {
        if cache.as_ref().is_none_or(|c| c.key != Self::key(doc)) {
            *cache = Some(Self::build(doc));
        }
        cache.as_ref().expect("作った")
    }

    /// 高さ `z` の切断面に掛かる(または見上げで拾う)候補。ID 順
    fn candidates(&self, z: f64) -> Vec<ElementId> {
        let mut v: Vec<ElementId> = self.tall.clone();
        for k in z.floor() as i64..=(z + LOOK_UP).floor() as i64 {
            v.extend(self.slabs.get(&k).into_iter().flatten());
        }
        v.sort();
        v.dedup();
        v
    }

    /// 図のフロア `level` に属する要素と、フロアを持たない要素(ID 順)。フロアごとの設備図の候補
    pub fn level_ids(&self, level: Option<ElementId>) -> Vec<ElementId> {
        let mut v = self.by_level.get(&level).cloned().unwrap_or_default();
        if level.is_some() {
            v.extend(self.by_level.get(&None).into_iter().flatten());
            v.sort();
        }
        v
    }

    /// `candidates` のうち、平面の窓 `clip` に外接箱が掛かりうるもの(ID 順)
    fn candidates_clip(&self, z: f64, clip: [[f64; 2]; 2]) -> Vec<ElementId> {
        let mut v: Vec<ElementId> = self.tall.clone();
        let (cx, cy) = (
            (clip[0][0] / CELL).floor() as i32..=(clip[1][0] / CELL).floor() as i32,
            (clip[0][1] / CELL).floor() as i32..=(clip[1][1] / CELL).floor() as i32,
        );
        for k in z.floor() as i64..=(z + LOOK_UP).floor() as i64 {
            for x in cx.clone() {
                for y in cy.clone() {
                    v.extend(self.cells_z.get(&(k, x, y)).into_iter().flatten());
                }
            }
        }
        v.sort();
        v.dedup();
        v
    }

    /// `level_ids` のうち、平面の窓 `clip`(外接箱が掛かりうるもの)だけ。形状のない・広い要素は常に入る
    pub fn level_ids_clip(&self, level: Option<ElementId>, clip: [[f64; 2]; 2]) -> Vec<ElementId> {
        let (cx, cy) = (
            (clip[0][0] / CELL).floor() as i32..=(clip[1][0] / CELL).floor() as i32,
            (clip[0][1] / CELL).floor() as i32..=(clip[1][1] / CELL).floor() as i32,
        );
        let mut v = Vec::new();
        for l in [level, None].into_iter().take(if level.is_some() { 2 } else { 1 }) {
            v.extend(self.always_l.get(&l).into_iter().flatten());
            for x in cx.clone() {
                for y in cy.clone() {
                    v.extend(self.cells_l.get(&(l, x, y)).into_iter().flatten());
                }
            }
        }
        v.sort();
        v.dedup();
        v
    }

    /// 高さの範囲 [z0, z1] に掛かる要素の数(索引の確認用)
    pub fn count_in(&self, z0: f64, z1: f64) -> usize {
        let mut v: Vec<ElementId> = self.tall.clone();
        for k in z0.floor() as i64..=z1.floor() as i64 {
            v.extend(self.slabs.get(&k).into_iter().flatten());
        }
        v.sort();
        v.dedup();
        v.len()
    }
}

/// 平面図の生成オプション
#[derive(Default, Clone, Copy)]
pub struct PlanOpts<'a> {
    /// 高さの索引。なければ全要素から選ぶ
    pub index: Option<&'a PlanIndex>,
    /// 平面(m)の表示範囲 [最小, 最大]。外にある要素は作らない
    pub clip: Option<[P2; 2]>,
    /// 配管・ダクト・継手を切断面から外す(設備図が別に描くとき)
    pub skip_mep: bool,
}

/// 高さがほぼ `elevation` のフロア要素
pub fn level_at(doc: &Document, elevation: f64) -> Option<ElementId> {
    crate::floors(doc)
        .into_iter()
        .find(|f| (f.2 - elevation).abs() < 1e-6)
        .map(|f| f.0)
}

/// 平面図。`scale` は縮尺の分母(1 : 200 なら 200)
pub fn plan(doc: &Document, geom: &Geom, view: &ViewState, elevation: f64, scale: f64) -> Drawing {
    plan_with(doc, geom, view, elevation, scale, &PlanOpts::default())
}

/// フロア要素の高さで切る平面図。そのフロアが非表示なら空
pub fn plan_for_level(
    doc: &Document,
    geom: &Geom,
    view: &ViewState,
    level: ElementId,
    scale: f64,
    opts: &PlanOpts,
) -> Drawing {
    let e = doc.get::<Elevation>(level).map_or(0.0, |e| e.0);
    plan_with(doc, geom, view, e, scale, opts)
}

pub fn plan_with(
    doc: &Document,
    geom: &Geom,
    view: &ViewState,
    elevation: f64,
    scale: f64,
    opts: &PlanOpts,
) -> Drawing {
    // 非表示のフロアの図は空(3D と同じフィルタ)
    if level_at(doc, elevation).is_some_and(|l| view.hidden_levels.contains(&l)) {
        return Drawing::default();
    }
    let mm = scale / 1000.0;
    let z = elevation + view.ext.view_range.map_or(CUT_HEIGHT, |r| r.cut);
    let cut = Cut::Horizontal { z };
    let ink = crate::rgb(INK);
    let mut d = Drawing::default();
    let mut body = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);

    let ids: Vec<ElementId> = match opts.index {
        Some(ix) => match opts.clip {
            Some(c) => ix.candidates_clip(z, c),
            None => ix.candidates(z),
        },
        None => {
            let mut v: Vec<ElementId> = doc.query::<&ElementId>().iter().copied().collect();
            v.sort();
            v
        }
    };
    for id in ids {
        let Some(g) = doc.get::<Geometry>(id) else { continue };
        if let Some([lo, hi]) = opts.clip
            && (g.bounds.max[0] < lo[0]
                || g.bounds.min[0] > hi[0]
                || g.bounds.max[1] < lo[1]
                || g.bounds.min[1] > hi[1])
        {
            continue;
        }
        let cat = doc.get::<Category>(id).map(|c| c.0.as_str());
        if !view.element_visible(doc, id) {
            continue;
        }
        let kind = doc.get::<Kind>(id).copied();
        if opts.skip_mep && (matches!(kind, Some(Kind::Pipe | Kind::Duct)) || cat.is_some_and(|c| c.ends_with("継手")))
        {
            continue;
        }
        if g.bounds.min[2] > z {
            // 切断面より上の配管・ダクトは見上げの破線
            if matches!(kind, Some(Kind::Pipe | Kind::Duct))
                && let Some(m) = geom.library.get(g.mesh)
            {
                let b = m.bounds();
                let p = |t: f64| {
                    let q = g.transform.point([0.0, 0.0, t]);
                    [q[0], q[1]]
                };
                d.dashed(
                    Some(id),
                    crate::category_color(cat.unwrap_or("")),
                    p(b.min[2]),
                    p(b.max[2]),
                    0.35 * mm,
                );
            }
            continue;
        }
        if g.bounds.max[2] < z {
            continue;
        }
        let rings: Vec<Vec<Vec<P2>>> = match geom.section(doc, id, &cut) {
            Some(Section::Lines(segs)) => vec![loops(&segs)],
            Some(Section::Polygons(mp)) => mp
                .iter()
                .map(|p| {
                    std::iter::once(p.exterior())
                        .chain(p.interiors())
                        .map(|r| r.0[..r.0.len().saturating_sub(1)].iter().map(|c| [c.x, c.y]).collect())
                        .collect()
                })
                .collect(),
            // ponytail: 段 C の断面(カーネル)はまだ描かない。factory2 は段 C が 0 件
            Some(Section::Kernel(_)) | None => continue,
        };
        for r in rings.iter().filter(|r| !r.is_empty()) {
            for p in r.iter().flatten() {
                for k in 0..2 {
                    body.0[k] = body.0[k].min(p[k]);
                    body.1[k] = body.1[k].max(p[k]);
                }
            }
            if kind == Some(Kind::Equipment) {
                // 設備は見えがかりの薄い塗りとハッチ、名前
                d.fill(Some(id), crate::rgb(EQUIP_FILL), r.clone());
                d.hatch(Some(id), crate::rgb(EQUIP_HATCH), r, 2.0 * mm, 0.1 * mm);
                d.outline(Some(id), crate::rgb(EQUIP_LINE), r, 0.25 * mm);
                if let Some(n) = doc.get::<Name>(id) {
                    let c = centroid(&r[0]);
                    d.text(crate::rgb(EQUIP_LINE), c, 2.5 * mm, &n.0, Anchor::Center);
                }
            } else {
                // 切断面は黒く塗る(柱・壁)
                d.fill(Some(id), ink, r.clone());
                d.outline(Some(id), ink, r, 0.35 * mm);
            }
        }
    }

    // 通り芯は要素の下に描き、ピッキングでは要素を優先する
    let mut g = Drawing::default();
    grids(doc, view, &mut g, body, mm);
    d.items.splice(0..0, g.items);
    if body.0[0].is_finite() {
        let name = level_name(doc, elevation).unwrap_or_else(|| "レベル".into());
        // 通り芯の下端(外形から 25 mm)よりさらに下
        let at = [body.0[0], body.0[1] - 40.0 * mm];
        d.text(ink, at, 5.0 * mm, &format!("{name} 平面図"), Anchor::Left);
        d.line(
            None,
            ink,
            [at[0], at[1] - 4.0 * mm],
            [at[0] + 60.0 * mm, at[1] - 4.0 * mm],
            0.35 * mm,
        );
        d.text(
            ink,
            [at[0], at[1] - 8.0 * mm],
            3.0 * mm,
            &format!("S = 1 : {scale}"),
            Anchor::Left,
        );
    }
    d
}

/// 通り芯(一点鎖線)、通り芯記号(丸に名前)、通り芯間の寸法
fn grids(doc: &Document, view: &ViewState, d: &mut Drawing, body: (P2, P2), mm: f64) {
    let (gray, ink) = (crate::rgb(GRID), crate::rgb(INK));
    let r = 5.0 * mm;
    let mut xs = Vec::new();
    let mut ys = Vec::new();
    let mut gs: Vec<(ElementId, GridLine, String)> = doc
        .query::<(&ElementId, &GridLine, &Name)>()
        .iter()
        .map(|(i, g, n)| (*i, *g, n.0.clone()))
        .collect();
    gs.sort_by_key(|g| g.0);
    for (id, g, name) in gs {
        if !view.element_visible(doc, id) {
            continue;
        }
        d.dashed(Some(id), gray, g.start, g.end, 0.18 * mm);
        // 記号は上端か左端(y − x の大きい方)の外側
        let (end, other) = if g.end[1] - g.end[0] >= g.start[1] - g.start[0] {
            (g.end, g.start)
        } else {
            (g.start, g.end)
        };
        let len = (end[0] - other[0]).hypot(end[1] - other[1]);
        let e = [(end[0] - other[0]) / len, (end[1] - other[1]) / len];
        let c = [end[0] + e[0] * r, end[1] + e[1] * r];
        d.circle(Some(id), ink, c, r, 0.25 * mm);
        d.text(ink, c, 3.5 * mm, &name, Anchor::Center);
        if g.start[0] == g.end[0] {
            xs.push(g.start[0]);
        } else if g.start[1] == g.end[1] {
            ys.push(g.start[1]);
        }
    }
    if !body.0[0].is_finite() {
        return;
    }
    xs.sort_by(f64::total_cmp);
    ys.sort_by(f64::total_cmp);
    let top = body.1[1];
    let left = body.0[0];
    for w in xs.windows(2) {
        d.dim(ink, [w[0], top], [w[1], top], [0.0, 1.0], 8.0 * mm, mm);
    }
    if let (Some(a), Some(b)) = (xs.first(), xs.last()) {
        d.dim(ink, [*a, top], [*b, top], [0.0, 1.0], 16.0 * mm, mm);
    }
    for w in ys.windows(2) {
        d.dim(ink, [left, w[0]], [left, w[1]], [-1.0, 0.0], 8.0 * mm, mm);
    }
    if let (Some(a), Some(b)) = (ys.first(), ys.last()) {
        d.dim(ink, [left, *a], [left, *b], [-1.0, 0.0], 16.0 * mm, mm);
    }
}

fn level_name(doc: &Document, elevation: f64) -> Option<String> {
    use daidalos_core::components::Elevation;
    doc.query::<(&Elevation, &Name)>()
        .iter()
        .find(|(e, _)| (e.0 - elevation).abs() < 1e-6)
        .map(|(_, n)| n.0.clone())
}

/// 線分をつないで閉じたループにする。面積の大きい順(最初が外周)
fn loops(segs: &[[P2; 2]]) -> Vec<Vec<P2>> {
    let close = |a: P2, b: P2| (a[0] - b[0]).abs() < 1e-7 && (a[1] - b[1]).abs() < 1e-7;
    let mut rest = segs.to_vec();
    let mut out = Vec::new();
    while let Some([a, b]) = rest.pop() {
        let mut l = vec![a, b];
        while let Some(i) = rest
            .iter()
            .position(|s| close(s[0], *l.last().expect("2 点以上")) || close(s[1], *l.last().expect("2 点以上")))
        {
            let s = rest.swap_remove(i);
            let next = if close(s[0], *l.last().expect("2 点以上")) {
                s[1]
            } else {
                s[0]
            };
            if close(next, l[0]) {
                break;
            }
            l.push(next);
        }
        if l.len() >= 3 {
            out.push(l);
        }
    }
    out.sort_by(|a, b| area(b).abs().total_cmp(&area(a).abs()));
    out
}

fn area(r: &[P2]) -> f64 {
    (0..r.len())
        .map(|i| {
            let (a, b) = (r[i], r[(i + 1) % r.len()]);
            a[0] * b[1] - b[0] * a[1]
        })
        .sum::<f64>()
        / 2.0
}

fn centroid(r: &[P2]) -> P2 {
    let n = r.len() as f64;
    [
        r.iter().map(|p| p[0]).sum::<f64>() / n,
        r.iter().map(|p| p[1]).sum::<f64>() / n,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Shape;

    #[test]
    fn factory2_plan_matches_mock() {
        let (doc, _, geom) = daidalos_testkit::factory2_with_geometry(None);
        let d = plan(&doc, &geom, &ViewState::default(), 0.0, 200.0);
        let fills_of = |k: Kind| {
            d.items
                .iter()
                .filter(|it| matches!(it.shape, Shape::Fill { .. }))
                .filter(|it| it.id.and_then(|i| doc.get::<Kind>(i).copied()) == Some(k))
                .count()
        };
        // 柱 45 本の切断面(角形鋼管は外周と穴で 1 つの塗り)
        assert_eq!(fills_of(Kind::Column), 45);
        assert_eq!(fills_of(Kind::Equipment), 14);
        assert!(fills_of(Kind::Wall) >= 24);
        let bubbles = d
            .items
            .iter()
            .filter(|it| matches!(it.shape, Shape::Circle { .. }))
            .count();
        assert_eq!(bubbles, 14);
        let labels: Vec<&str> = d
            .items
            .iter()
            .filter_map(|it| match &it.shape {
                Shape::Text { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        for l in [
            "X1",
            "X9",
            "YA",
            "YE",
            "10,000",
            "80,000",
            "40,000",
            "1FL 平面図",
            "S = 1 : 200",
        ] {
            assert!(labels.contains(&l), "{l} がない: {labels:?}");
        }
        // 冷却水・圧縮空気の配管は見上げの破線
        let pipes = d
            .items
            .iter()
            .filter(|it| matches!(it.shape, Shape::Line { dashed: true, .. }))
            .filter(|it| it.id.and_then(|i| doc.get::<Kind>(i).copied()) == Some(Kind::Pipe))
            .count();
        assert_eq!(pipes, 2);
    }

    #[test]
    fn index_and_clip_match_full_scan() {
        let (doc, _, geom) = daidalos_testkit::factory2_with_geometry(None);
        let v = ViewState::default();
        let full = plan(&doc, &geom, &v, 0.0, 200.0);
        let mut cache = None;
        let ix = PlanIndex::refresh(&doc, &mut cache);
        let fast = plan_with(
            &doc,
            &geom,
            &v,
            0.0,
            200.0,
            &PlanOpts {
                index: Some(ix),
                clip: None,
                skip_mep: false,
            },
        );
        assert_eq!(full.items.len(), fast.items.len());
        // 範囲の外だけを指定すると要素は 1 つも作らない(通り芯・表題は残る)
        let far = PlanOpts {
            index: Some(ix),
            clip: Some([[1e6, 1e6], [1e6 + 1.0, 1e6 + 1.0]]),
            skip_mep: false,
        };
        let none = plan_with(&doc, &geom, &v, 0.0, 200.0, &far);
        assert!(
            none.items
                .iter()
                .all(|it| it.id.is_none_or(|i| doc.get::<GridLine>(i).is_some()))
        );
        // 変更がなければ索引は作り直さない
        let k = ix.key;
        assert_eq!(PlanIndex::refresh(&doc, &mut cache).key, k);
    }

    #[test]
    fn pick_column_in_plan() {
        let (doc, _, geom) = daidalos_testkit::factory2_with_geometry(None);
        let d = plan(&doc, &geom, &ViewState::default(), 0.0, 200.0);
        let id = doc
            .query::<(&ElementId, &Name)>()
            .iter()
            .find(|(_, n)| n.0 == "柱 X3-YB")
            .map(|(i, _)| *i)
            .unwrap();
        // X3 = -20 m、YB = -10 m。柱の中心(穴)でも外形の内側として拾う
        assert_eq!(d.pick([-20.0 + 0.19, -10.0], 0.05), Some(id));
        assert_eq!(d.pick([-20.0, -10.0], 0.25), Some(id));
        // 何もない所
        assert_eq!(d.pick([-15.0, -5.0], 0.05), None);
        // 非表示のカテゴリは描かない
        let mut v = ViewState::default();
        v.toggle_category("構造柱");
        let d = plan(&doc, &geom, &v, 0.0, 200.0);
        assert_eq!(d.pick([-20.0 + 0.19, -10.0 + 0.19], 0.05), None);
    }
}
