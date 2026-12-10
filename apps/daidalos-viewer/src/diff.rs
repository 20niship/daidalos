//! モデル比較の表示。差分は導出データで、3D のシーンと 2D の図面にだけ載せる(文書には書かない)。

use std::collections::HashMap;

use daidalos_core::{Document, ElementId};
use daidalos_diff::{DiffOpts, DocDiff, Side, Status};
use daidalos_geom::{Aabb, Geom, Geometry, MeshKey};
use daidalos_render::Xform2;
use daidalos_view::{Anchor, Drawing, drawing::Shape};

use crate::App;

pub const GREEN: [f32; 4] = [0.13, 0.66, 0.30, 1.0];
pub const RED: [f32; 4] = [0.86, 0.18, 0.18, 1.0];
pub const BLUE: [f32; 4] = [0.14, 0.40, 0.92, 1.0];
pub const ORANGE: [f32; 4] = [0.96, 0.55, 0.08, 1.0];
pub const GREY: [f32; 4] = [0.50, 0.52, 0.57, 1.0];

pub fn color_of(s: Status) -> [f32; 4] {
    match s {
        Status::Added => GREEN,
        Status::Removed => RED,
        Status::Moved => BLUE,
        Status::Changed => ORANGE,
        Status::Unchanged => GREY,
    }
}

fn alpha(c: [f32; 4], a: f32) -> [f32; 4] {
    [c[0], c[1], c[2], a]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffMode {
    /// 差分の色分け(追加・削除・移動・変更。旧位置のゴースト・移動の矢印)
    Diff,
    OldOnly,
    NewOnly,
    /// 旧(橙)と新(青)を半透明で重ねる
    Overlay,
    /// 2D を旧(左)・新(右)に並べる
    Split,
    /// 2D を境界線で旧(左)と新(右)に切り替える
    Swipe,
}

impl DiffMode {
    pub const ALL: [DiffMode; 6] = [
        DiffMode::Diff,
        DiffMode::OldOnly,
        DiffMode::NewOnly,
        DiffMode::Overlay,
        DiffMode::Split,
        DiffMode::Swipe,
    ];

    pub fn label(self) -> &'static str {
        match self {
            DiffMode::Diff => "色分け(差分)",
            DiffMode::OldOnly => "旧のみ",
            DiffMode::NewOnly => "新のみ",
            DiffMode::Overlay => "重ね合わせ",
            DiffMode::Split => "左右分割",
            DiffMode::Swipe => "スワイプ",
        }
    }
}

type Colorer<'a> = Box<dyn Fn(ElementId) -> [f32; 4] + 'a>;

/// 旧版の要素を描くための偽の ID(旧版の鍵に上位ビットを立てる。新版の ID と衝突しない)
const GHOST: u64 = 1 << 62;

pub fn ghost_id(a: ElementId) -> ElementId {
    ElementId(a.0 | GHOST)
}

pub fn is_ghost(id: ElementId) -> bool {
    id.0 & GHOST != 0
}

pub fn ghost_key(id: ElementId) -> ElementId {
    ElementId(id.0 & !GHOST)
}

/// 比較中の状態
pub struct DiffSession {
    /// 旧版の文書と形状(複数なら、フロアごとのファイルなどを 1 つの旧版として扱う)
    pub old: Vec<(Document, Geom)>,
    pub label: String,
    pub diff: DocDiff,
    pub opts: DiffOpts,
    pub mode: DiffMode,
    /// 追加・削除・移動・変更の表示
    pub vis: [bool; 4],
    pub show_unchanged: bool,
    /// 全フロアの平面図を並べて比較する
    pub floors: bool,
    fit_rev: u64,
    /// 矢印・距離を描くレベル名(平面図の生成中だけ)
    level_filter: Option<String>,
    /// 旧版のゴーストの濃さ
    pub alpha: f32,
    /// スワイプの境界(0〜1)
    pub swipe: f32,
    /// 変更のたびに増える番号(キャッシュの鍵)
    pub rev: u64,
    old_index: Vec<Option<daidalos_view::plan::PlanIndex>>,
}

impl DiffSession {
    pub fn shown(&self, s: Status) -> bool {
        match s {
            Status::Added => self.vis[0],
            Status::Removed => self.vis[1],
            Status::Moved => self.vis[2],
            Status::Changed => self.vis[3],
            Status::Unchanged => self.show_unchanged,
        }
    }

    fn old_geometry(&self, a: ElementId) -> Option<(&Geometry, &Geom)> {
        let (di, id) = daidalos_diff::split(a);
        let (doc, geom) = self.old.get(di)?;
        Some((doc.get::<Geometry>(id)?, geom))
    }

    /// 旧版の要素を新版のゴーストとして描くか(削除・移動・形状変更)
    fn ghost_status(&self, a: ElementId) -> Option<Status> {
        let st = self.diff.status_a(a)?;
        let shape = || {
            self.diff
                .partner_of_a(a)
                .and_then(|b| self.diff.changed_of(b))
                .is_some_and(|c| c.shape.is_some())
        };
        match st {
            Status::Removed | Status::Moved => Some(st),
            Status::Changed if shape() => Some(st),
            _ => None,
        }
    }

    /// 選択中の B の要素に関係する旧版の鍵
    fn selected_a(&self, sel: &[ElementId]) -> Vec<ElementId> {
        sel.iter()
            .filter_map(|s| {
                if is_ghost(*s) {
                    Some(ghost_key(*s))
                } else {
                    self.diff.matched_by.get(s).map(|m| m.0)
                }
            })
            .collect()
    }
}

/// 図面の要素の色を差し替える(ID なしの図形は残す)
fn recolor(d: &mut Drawing, f: impl Fn(ElementId) -> Option<[f32; 4]>) {
    d.items.retain_mut(|it| {
        let Some(id) = it.id else { return true };
        match f(id) {
            Some(c) if c[3] > 0.0 => {
                // 塗りは線より薄くして、下の図形(室の中の設備など)を隠さない
                let k = if matches!(it.shape, Shape::Fill { .. }) {
                    0.5
                } else {
                    1.0
                };
                it.color = [c[0], c[1], c[2], c[3] * it.color[3] * k];
                true
            }
            Some(_) => false,
            None => true,
        }
    });
}

fn translate(d: &mut Drawing, dx: f64) {
    for it in &mut d.items {
        match &mut it.shape {
            Shape::Line { a, b, .. } => {
                a[0] += dx;
                b[0] += dx;
            }
            Shape::Fill { rings, tris } => {
                rings.iter_mut().flatten().for_each(|p| p[0] += dx);
                tris.iter_mut().flatten().for_each(|p| p[0] += dx);
            }
            Shape::Circle { c, .. } => c[0] += dx,
            Shape::Text { at, .. } => at[0] += dx,
        }
    }
}

/// 半平面 x <= xs(left)・x >= xs の多角形を切る
fn clip_ring(r: &[[f64; 2]], xs: f64, left: bool) -> Vec<[f64; 2]> {
    let inside = |p: [f64; 2]| if left { p[0] <= xs } else { p[0] >= xs };
    let mut out = Vec::new();
    for i in 0..r.len() {
        let (p, q) = (r[i], r[(i + 1) % r.len()]);
        let cross = |p: [f64; 2], q: [f64; 2]| {
            let t = (xs - p[0]) / (q[0] - p[0]);
            [xs, p[1] + t * (q[1] - p[1])]
        };
        match (inside(p), inside(q)) {
            (true, true) => out.push(q),
            (true, false) => out.push(cross(p, q)),
            (false, true) => {
                out.push(cross(p, q));
                out.push(q);
            }
            _ => {}
        }
    }
    out
}

/// 図面の x <= xs(left)・x >= xs の部分だけ残す
fn clip_x(d: &Drawing, xs: f64, left: bool) -> Drawing {
    let mut out = Drawing::default();
    let side = |x: f64| if left { x <= xs } else { x >= xs };
    for it in &d.items {
        match &it.shape {
            Shape::Line { a, b, width, dashed } => {
                let (ia, ib) = (side(a[0]), side(b[0]));
                if !ia && !ib {
                    continue;
                }
                let cut = |p: [f64; 2], q: [f64; 2]| {
                    let t = (xs - p[0]) / (q[0] - p[0]);
                    [xs, p[1] + t * (q[1] - p[1])]
                };
                let (a2, b2) = match (ia, ib) {
                    (true, true) => (*a, *b),
                    (true, false) => (*a, cut(*a, *b)),
                    _ => (cut(*b, *a), *b),
                };
                out.items.push(daidalos_view::drawing::Item {
                    id: it.id,
                    color: it.color,
                    shape: Shape::Line {
                        a: a2,
                        b: b2,
                        width: *width,
                        dashed: *dashed,
                    },
                });
            }
            Shape::Fill { rings, .. } => {
                let rs: Vec<_> = rings
                    .iter()
                    .map(|r| clip_ring(r, xs, left))
                    .filter(|r| r.len() >= 3)
                    .collect();
                if !rs.is_empty() {
                    out.fill(it.id, it.color, rs);
                }
            }
            Shape::Circle { c, .. } if side(c[0]) => out.items.push(it.clone()),
            Shape::Text { at, .. } if side(at[0]) => out.items.push(it.clone()),
            _ => {}
        }
    }
    out
}

fn arrow(d: &mut Drawing, id: Option<ElementId>, c: [f32; 4], a: [f64; 2], b: [f64; 2], w: f64, head: f64) {
    d.line(id, c, a, b, w);
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let l = dx.hypot(dy);
    if l < 1e-9 {
        return;
    }
    let (ux, uy) = (dx / l, dy / l);
    let h = head.min(l * 0.6);
    for s in [-1.0, 1.0] {
        let p = [
            b[0] - h * (ux * 0.866 - s * uy * 0.5),
            b[1] - h * (uy * 0.866 + s * ux * 0.5),
        ];
        d.line(id, c, b, p, w);
    }
}

/// 2D の差分図を組む。`new` は今の版の図、`old[i]` は旧版 i の同じ位置の図、`sel` は選択、`mm` は紙の 1 mm の図面上の長さ(m)
pub fn compose_plan(s: &DiffSession, new: &Drawing, old: &[Drawing], sel: &[ElementId], mm: f64) -> Drawing {
    compose_with(s, new, old, sel, mm, true)
}

/// `arrows` が偽なら、移動の矢印・距離を描かない(平面でない図: アクソメなど)
pub fn compose_with(
    s: &DiffSession,
    new: &Drawing,
    old: &[Drawing],
    sel: &[ElementId],
    mm: f64,
    arrows: bool,
) -> Drawing {
    let d = &s.diff;
    let a = s.alpha;
    let sel_a = s.selected_a(sel);
    let is_sel = |b: ElementId| sel.contains(&b);
    let old_all = |tint: Option<[f32; 4]>| {
        let mut o = Drawing::default();
        for (di, p) in old.iter().enumerate() {
            let mut p = p.clone();
            for it in &mut p.items {
                it.id = it.id.map(|i| ghost_id(daidalos_diff::key(di, i)));
                if let Some(c) = tint
                    && it.id.is_some()
                {
                    it.color = [c[0], c[1], c[2], c[3] * it.color[3]];
                }
            }
            o.items.extend(p.items);
        }
        o
    };
    match s.mode {
        DiffMode::NewOnly => return new.clone(),
        DiffMode::OldOnly => return old_all(None),
        DiffMode::Overlay => {
            let mut n = new.clone();
            recolor(&mut n, |_| Some(alpha(BLUE, 0.55)));
            let mut o = old_all(Some(alpha(ORANGE, 0.55)));
            o.items.extend(n.items);
            return o;
        }
        DiffMode::Split | DiffMode::Swipe => {
            let mut n = new.clone();
            recolor(&mut n, |i| match d.status_b(i) {
                Some(Status::Added) if s.mode == DiffMode::Split => Some(GREEN),
                _ => None,
            });
            let mut o = old_all(None);
            for it in &mut o.items {
                if let Some(id) = it.id
                    && s.mode == DiffMode::Split
                    && d.status_a(ghost_key(id)) == Some(Status::Removed)
                {
                    it.color = [RED[0], RED[1], RED[2], it.color[3]];
                }
            }
            let (lo, hi) = new.bounds();
            let (olo, ohi) = o.bounds();
            let (lo, hi) = (
                [lo[0].min(olo[0]), lo[1].min(olo[1])],
                [hi[0].max(ohi[0]), hi[1].max(ohi[1])],
            );
            if s.mode == DiffMode::Split {
                let w = hi[0] - lo[0];
                translate(&mut n, w * 1.06);
                let mut out = o;
                out.items.extend(n.items);
                out.text(
                    [0.1, 0.1, 0.1, 1.0],
                    [(lo[0] + hi[0]) / 2.0, hi[1] + 3.0 * mm],
                    3.5 * mm,
                    "旧",
                    Anchor::Center,
                );
                out.text(
                    [0.1, 0.1, 0.1, 1.0],
                    [(lo[0] + hi[0]) / 2.0 + w * 1.06, hi[1] + 3.0 * mm],
                    3.5 * mm,
                    "新",
                    Anchor::Center,
                );
                return out;
            }
            let xs = lo[0] + (hi[0] - lo[0]) * s.swipe as f64;
            let mut out = clip_x(&o, xs, true);
            out.items.extend(clip_x(&n, xs, false).items);
            let hot = [1.0, 0.82, 0.12, 1.0];
            out.line(None, hot, [xs, lo[1] - 2.0], [xs, hi[1] + 2.0], 1.2 * mm);
            let (cy, r) = ((lo[1] + hi[1]) / 2.0, 3.0 * mm);
            out.outline(
                None,
                hot,
                &[vec![[xs - r, cy], [xs, cy + r], [xs + r, cy], [xs, cy - r]]],
                1.2 * mm,
            );
            out.text(hot, [xs - 4.0 * mm, hi[1] + 4.0 * mm], 4.0 * mm, "旧", Anchor::Center);
            out.text(hot, [xs + 4.0 * mm, hi[1] + 4.0 * mm], 4.0 * mm, "新", Anchor::Center);
            return out;
        }
        DiffMode::Diff => {}
    }
    // 差分の色分け
    let mut out = new.clone();
    recolor(&mut out, |id| match d.status_b(id) {
        Some(st) if !s.shown(st) => Some([0.0; 4]),
        Some(Status::Unchanged) => Some(alpha(GREY, 0.35)),
        Some(st) => Some(color_of(st)),
        // 比較の範囲外(絞り込みで外れた要素)は薄く
        None if is_ghost(id) => None,
        None => Some(alpha(GREY, 0.2)),
    });
    // 旧版のゴースト(削除・移動前・形状変更前)
    for (di, p) in old.iter().enumerate() {
        for it in &p.items {
            let Some(id) = it.id else { continue };
            let k = daidalos_diff::key(di, id);
            let Some(st) = s.ghost_status(k) else { continue };
            if !s.shown(st) {
                continue;
            }
            let strong = sel_a.contains(&k);
            let c = match st {
                Status::Removed => RED,
                Status::Moved => BLUE,
                _ => ORANGE,
            };
            let al = if strong { 0.85 } else { a };
            let mut g = it.clone();
            g.id = Some(ghost_id(k));
            g.color = [c[0], c[1], c[2], al * it.color[3]];
            out.items.push(g);
        }
    }
    // 移動の矢印と距離
    if s.vis[2] && arrows {
        for m in &d.moved {
            if let Some(l) = &s.level_filter
                && d.elem_b(m.pair.b).is_some_and(|e| &e.level != l)
            {
                continue;
            }
            let sel = is_sel(m.pair.b);
            let c = if sel { [0.05, 0.25, 0.85, 1.0] } else { alpha(BLUE, 0.9) };
            if m.dist > 0.0 {
                let (p, q) = ([m.from[0], m.from[1]], [m.to[0], m.to[1]]);
                arrow(
                    &mut out,
                    Some(m.pair.b),
                    c,
                    p,
                    q,
                    if sel { 0.9 } else { 0.5 } * mm,
                    4.0 * mm,
                );
                let mid = [(p[0] + q[0]) / 2.0, (p[1] + q[1]) / 2.0];
                let label = if m.dist >= 1.0 {
                    format!("{:.2} m", m.dist)
                } else {
                    format!("{:.0} mm", m.dist * 1000.0)
                };
                out.text(c, [mid[0], mid[1] + 3.0 * mm], 2.8 * mm, &label, Anchor::Center);
                if sel {
                    // 旧位置と新位置の目印(四角の枠。円は塗りが下の図を隠す)
                    for at in [p, q] {
                        let r = 2.5 * mm;
                        let ring = vec![
                            [at[0] - r, at[1] - r],
                            [at[0] + r, at[1] - r],
                            [at[0] + r, at[1] + r],
                            [at[0] - r, at[1] + r],
                        ];
                        out.outline(None, c, &[ring], 0.8 * mm);
                    }
                }
            } else {
                let at = [m.to[0], m.to[1] + 3.0 * mm];
                out.text(
                    c,
                    at,
                    2.8 * mm,
                    &format!("回転 {:+.1}°", m.rot.to_degrees()),
                    Anchor::Center,
                );
            }
        }
    }
    out
}

/// 選択に対する焦点(図面・3D の中心)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Focus {
    /// 新版の位置
    New,
    /// 旧版の位置
    Old,
    /// 旧と新の両方が入る範囲
    Both,
}

impl App {
    /// 比較を始める。`old` は旧版(複数なら 1 つの旧版にまとめる)。今の文書が新版
    pub fn diff_start(&mut self, old: Vec<(Document, Geom)>, label: &str, opts: DiffOpts) -> String {
        let n = old.len();
        let old_index = (0..n).map(|_| None).collect();
        let diff = daidalos_diff::compare(
            &Side {
                docs: old.iter().map(|o| (&o.0, Some(&*o.1.library))).collect(),
            },
            &Side::one(&self.doc, Some(&*self.geom.library)),
            &opts,
        );
        let msg = format!(
            "比較: 追加 {}・削除 {}・移動 {}・変更 {}・変更なし {}",
            diff.added.len(),
            diff.removed.len(),
            diff.moved.len(),
            diff.changed.len(),
            diff.unchanged.len()
        );
        self.diff = Some(DiffSession {
            old,
            label: label.into(),
            diff,
            opts,
            mode: DiffMode::Diff,
            vis: [true; 4],
            show_unchanged: true,
            floors: false,
            fit_rev: 0,
            level_filter: None,
            alpha: 0.35,
            swipe: 0.5,
            rev: 1,
            old_index,
        });
        self.diff_changed();
        self.status = msg.clone();
        msg
    }

    /// 設定(許容値・対応づけ)を変えて比べ直す
    pub fn diff_recompute(&mut self) {
        let Some(s) = &mut self.diff else { return };
        s.diff = daidalos_diff::compare(
            &Side {
                docs: s.old.iter().map(|o| (&o.0, Some(&*o.1.library))).collect(),
            },
            &Side::one(&self.doc, Some(&*self.geom.library)),
            &s.opts,
        );
        self.diff_changed();
    }

    pub fn diff_end(&mut self) {
        if self.diff.take().is_some() {
            self.diff_plan = None;
            self.view.lines3d.clear();
            self.scene_dirty = true;
            self.invalidate_plan();
            self.status = "比較を終了".into();
        }
    }

    /// 表示の設定が変わった: 3D のシーンと 2D の図を作り直す
    pub fn diff_changed(&mut self) {
        if let Some(s) = &mut self.diff {
            s.rev += 1;
        }
        self.diff_plan = None;
        self.scene_dirty = true;
        self.invalidate_plan();
    }

    /// 偽の ID(旧版の要素)を選んだら、対応する新版の要素の選択にする。削除された要素はそのまま
    pub(crate) fn diff_map_selection(&mut self) {
        let Some(s) = &self.diff else { return };
        let mut changed = false;
        let sel: Vec<ElementId> = self
            .view
            .selection
            .iter()
            .map(|&i| {
                if is_ghost(i)
                    && let Some(b) = s.diff.partner_of_a(ghost_key(i))
                {
                    changed = true;
                    return b;
                }
                i
            })
            .collect();
        if changed {
            let mut seen = Vec::new();
            self.view.selection = sel
                .into_iter()
                .filter(|i| {
                    !seen.contains(i) && {
                        seen.push(*i);
                        true
                    }
                })
                .collect();
            self.note_selection();
        }
    }

    /// 3D のシーンに差分を載せる(`Scene::build` の直後に呼ぶ)
    pub(crate) fn diff_patch_scene(&mut self) {
        let Some(s) = &self.diff else { return };
        let sel_key = self.view.selection.clone();
        let sel_a = s.selected_a(&sel_key);
        let mut tints: HashMap<ElementId, Option<[f32; 4]>> = HashMap::new();
        let mut hide = Vec::new();
        for it in &self.scene.items {
            let st = s.diff.status_b(it.id);
            match (s.mode, st) {
                (DiffMode::OldOnly, _) => hide.push(it.id),
                (DiffMode::NewOnly, _) | (DiffMode::Split | DiffMode::Swipe, _) => {}
                (DiffMode::Overlay, _) => {
                    tints.insert(it.id, Some(alpha(BLUE, 0.6)));
                }
                (DiffMode::Diff, Some(st)) if !s.shown(st) => hide.push(it.id),
                (DiffMode::Diff, Some(Status::Unchanged)) => {
                    tints.insert(it.id, Some(alpha(GREY, 0.3)));
                }
                (DiffMode::Diff, Some(st)) => {
                    tints.insert(it.id, Some(color_of(st)));
                }
                (DiffMode::Diff, None) => {
                    tints.insert(it.id, Some(alpha(GREY, 0.12)));
                }
            }
        }
        // ゴーストにする旧版の要素
        let mut ghosts: Vec<(ElementId, [f32; 4])> = Vec::new();
        let (old_list, color): (Vec<ElementId>, Colorer) = match s.mode {
            DiffMode::OldOnly => (
                s.diff.a.iter().map(|e| e.id).collect(),
                Box::new(|_| [0.0, 0.0, 0.0, 0.0]),
            ),
            DiffMode::Overlay => (
                s.diff.a.iter().map(|e| e.id).collect(),
                Box::new(|_| alpha(ORANGE, 0.5)),
            ),
            DiffMode::Diff => {
                let alpha_g = s.alpha;
                let sel_a = sel_a.clone();
                (
                    s.diff
                        .a
                        .iter()
                        .map(|e| e.id)
                        .filter(|k| s.ghost_status(*k).is_some())
                        .collect(),
                    Box::new(move |k| {
                        let st = s.ghost_status(k);
                        let c = match st {
                            Some(Status::Removed) => RED,
                            Some(Status::Moved) => BLUE,
                            _ => ORANGE,
                        };
                        alpha(c, if sel_a.contains(&k) { 0.85 } else { alpha_g })
                    }),
                )
            }
            _ => (Vec::new(), Box::new(|_| [0.0; 4])),
        };
        for k in old_list {
            if s.mode == DiffMode::Diff && !s.diff.status_a(k).is_some_and(|st| s.shown(st)) {
                continue;
            }
            ghosts.push((k, color(k)));
        }
        // ここから可変
        let mut add = Vec::new();
        for (k, c) in &ghosts {
            let Some((g, geom)) = s.old_geometry(*k) else { continue };
            if !self.geom.library.contains(g.mesh)
                && let Some(m) = geom.library.get(g.mesh)
            {
                self.geom.library.insert(g.mesh, (*m).clone());
            }
            let e = s.diff.elem_a(*k);
            add.push((
                *k,
                g.mesh,
                g.transform.0,
                g.bounds,
                e.map_or(String::new(), |e| e.category.clone()),
                *c,
            ));
        }
        let mode = s.mode;
        let items = &mut self.scene.items;
        if mode == DiffMode::OldOnly {
            items.clear();
        } else {
            items.retain(|it| !hide.contains(&it.id));
            for it in items.iter_mut() {
                if let Some(t) = tints.get(&it.id) {
                    it.tint = *t;
                }
            }
        }
        let mut slots: HashMap<MeshKey, u32> = self
            .scene
            .meshes
            .iter()
            .enumerate()
            .map(|(i, k)| (*k, i as u32))
            .collect();
        for (k, mesh, tr, b, cat, c) in add {
            let n = slots.len() as u32;
            let slot = *slots.entry(mesh).or_insert_with(|| {
                self.scene.meshes.push(mesh);
                n
            });
            let category = match self.scene.categories.iter().position(|x| *x == cat) {
                Some(i) => i as u16,
                None => {
                    self.scene.categories.push(cat.clone());
                    self.scene.category_colors.push(daidalos_view::category_color(&cat));
                    self.scene.category_counts.push(0);
                    (self.scene.categories.len() - 1) as u16
                }
            };
            self.scene.bounds = self.scene.bounds.union(&b);
            self.scene.items.push(daidalos_render::SceneItem {
                id: ghost_id(k),
                slot,
                transform: tr.map(|r| r.map(|v| v as f32)),
                bounds: b,
                category,
                level: 0,
                system: 0,
                tint: (c[3] > 0.0).then_some(c),
            });
        }
        // 保守エリアなど、床に重ねる領域の塗りは、比較の色を邪魔するので出さない
        self.scene.zones.clear();
        // 移動の矢印(3D)
        let s = self.diff.as_ref().expect("あり");
        self.view.lines3d.clear();
        if matches!(s.mode, DiffMode::Diff) && s.vis[2] {
            for m in &s.diff.moved {
                if m.dist <= 0.0 {
                    continue;
                }
                let sel = sel_key.contains(&m.pair.b);
                let c = if sel {
                    [0.05, 0.25, 0.85, 1.0]
                } else {
                    alpha(BLUE, 0.95)
                };
                let (p, q) = (m.from, m.to);
                self.view.lines3d.push((p, q, c));
                let d = [q[0] - p[0], q[1] - p[1], q[2] - p[2]];
                let l = m.dist;
                let (ux, uy) = (d[0] / l, d[1] / l);
                let h = (0.4_f64).min(l * 0.5);
                for sgn in [-1.0, 1.0] {
                    let r = [
                        q[0] - h * (ux * 0.866 - sgn * uy * 0.5),
                        q[1] - h * (uy * 0.866 + sgn * ux * 0.5),
                        q[2] - h * d[2] / l * 0.866,
                    ];
                    self.view.lines3d.push((q, r, c));
                }
            }
        }
    }

    /// 2D の図面を差分図に差し替える(`ensure_plan` の後に毎フレーム呼ぶ。入力が変わらなければ作り直さない)
    pub(crate) fn diff_update_plan(&mut self) {
        let Some(s) = &self.diff else {
            self.diff_plan = None;
            return;
        };
        let Some(new) = self.plan.as_ref() else { return };
        let key = (
            self.plan_gen,
            s.rev,
            self.view
                .selection
                .iter()
                .fold(0u64, |h, i| h.wrapping_mul(31).wrapping_add(i.0)),
            self.plan_level.to_bits(),
            self.section_cut.map_or(0, |c| c.0[0].to_bits() ^ c.1[1].to_bits()),
        );
        let k64 = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            key.hash(&mut h);
            h.finish()
        };
        if self.diff_plan.as_ref().is_some_and(|p| p.0 == k64) {
            return;
        }
        let scale = self.view.ext.scale.map_or(crate::SCALE, |s| s as f64);
        let mm = scale / 1000.0;
        let new = new.clone();
        let sel = self.view.selection.clone();
        let cut = self.section_cut;
        let cut_opts = self.cut_opts();
        let live = self.view.ext.cut.is_some();
        let level_name = |doc: &Document, elev: f64| {
            daidalos_view::plan::level_at(doc, elev)
                .and_then(|l| doc.get::<daidalos_core::components::Name>(l))
                .map(|n| n.0.clone())
        };
        // 旧版 i の、新版のレベル(名前)に対応する図
        let old_plans = |s: &mut DiffSession, doc: &Document, ws: &str, view: &daidalos_view::ViewState, level: f64| {
            let name = level_name(doc, level);
            let mut olds = Vec::new();
            for (i, (od, og)) in s.old.iter().enumerate() {
                let lv = name
                    .as_ref()
                    .and_then(|n| {
                        s.diff
                            .a
                            .iter()
                            .find(|e| {
                                e.kind == Some(daidalos_core::components::Kind::Level)
                                    && &e.name == n
                                    && daidalos_diff::split(e.id).0 == i
                            })
                            .and_then(|e| e.level_elev)
                    })
                    .unwrap_or(level);
                olds.push(match cut {
                    Some((a, b)) if live => daidalos_arch::cutview::cut_drawing(od, og, a, b, crate::SCALE, cut_opts),
                    Some((a, b)) => daidalos_arch::section_drawing(od, og, a, b, scale),
                    None => {
                        crate::plan_standard_of(od, og, view, ws, (false, lv, None), &mut s.old_index[i], None, 0.0)
                    }
                });
            }
            olds
        };
        let s = self.diff.as_mut().expect("あり");
        let d = if s.floors && cut.is_none() {
            // 全フロアの平面図を横に並べる(レベルの名前・標高で旧版と対応づける)
            let mut floors: Vec<(String, f64)> = daidalos_view::floors(&self.doc)
                .into_iter()
                .filter(|f| {
                    !self.view.hidden_levels.contains(&f.0)
                        && s.diff
                            .b
                            .iter()
                            .any(|e| e.level == f.1 && e.kind != Some(daidalos_core::components::Kind::Level))
                })
                .map(|f| (f.1, f.2))
                .collect();
            floors.sort_by(|a, b| a.1.total_cmp(&b.1));
            let mut out = Drawing::default();
            let mut x = 0.0;
            for (name, elev) in floors {
                let n = crate::plan_standard_of(
                    &self.doc,
                    &self.geom,
                    &self.view,
                    &self.workspace,
                    (false, elev, None),
                    &mut self.plan_index,
                    None,
                    0.0,
                );
                let olds = old_plans(s, &self.doc, &self.workspace, &self.view, elev);
                s.level_filter = Some(name.clone());
                let mut c = compose_plan(s, &n, &olds, &sel, mm);
                s.level_filter = None;
                let (lo, hi) = c.bounds();
                let w = (hi[0] - lo[0]).max(1.0);
                translate(&mut c, x - lo[0]);
                out.text(
                    [0.85, 0.88, 0.92, 1.0],
                    [x + w / 2.0, hi[1] + 4.0 * mm],
                    4.5 * mm,
                    &format!("{name} 平面図"),
                    Anchor::Center,
                );
                out.items.extend(c.items);
                x += w + 6.0;
            }
            out
        } else {
            let olds = old_plans(s, &self.doc, &self.workspace, &self.view, self.plan_level);
            // 断面図では、平面の座標の矢印は意味がないので描かない
            s.level_filter = level_name(&self.doc, self.plan_level);
            let r = compose_with(s, &new, &olds, &sel, mm, cut.is_none());
            s.level_filter = None;
            r
        };
        if s.floors && cut.is_none() && s.fit_rev != s.rev {
            s.fit_rev = s.rev;
            self.plan_bounds = Some(d.bounds());
            if let (_, Some(r)) = self.rects() {
                self.sheet = Some(Self::fit_sheet(&d, r, 8.0));
            }
        }
        self.diff_plan = Some((k64, d));
    }

    /// 比較ビュー(シートに置く図): 比較中なら、その高さの平面図の差分。比較していなければ `None`
    pub fn diff_view_drawing(&mut self, elevation: f64, scale: f64) -> Option<Drawing> {
        let s = self.diff.as_mut()?;
        let n = crate::plan_standard_of(
            &self.doc,
            &self.geom,
            &self.view,
            &self.workspace,
            (false, elevation, None),
            &mut self.plan_index,
            None,
            0.0,
        );
        let name = daidalos_view::plan::level_at(&self.doc, elevation)
            .and_then(|l| self.doc.get::<daidalos_core::components::Name>(l))
            .map(|n| n.0.clone());
        let mut olds = Vec::new();
        for (i, (od, og)) in s.old.iter().enumerate() {
            let lv = name
                .as_ref()
                .and_then(|nm| {
                    s.diff
                        .a
                        .iter()
                        .find(|e| {
                            e.kind == Some(daidalos_core::components::Kind::Level)
                                && &e.name == nm
                                && daidalos_diff::split(e.id).0 == i
                        })
                        .and_then(|e| e.level_elev)
                })
                .unwrap_or(elevation);
            olds.push(crate::plan_standard_of(
                od,
                og,
                &self.view,
                &self.workspace,
                (false, lv, None),
                &mut s.old_index[i],
                None,
                0.0,
            ));
        }
        let mode = std::mem::replace(&mut s.mode, DiffMode::Diff);
        s.level_filter = name.clone();
        let d = compose_plan(s, &n, &olds, &[], scale / 1000.0);
        s.level_filter = None;
        s.mode = mode;
        Some(d)
    }

    /// 差分レポートの図(見出し, SVG): 各フロアの平面図の差分と、アクソメの差分(2 方向)
    pub fn diff_figures(&mut self) -> Vec<(String, String)> {
        let Some(s0) = &self.diff else { return Vec::new() };
        let mut floors: Vec<(String, f64)> = daidalos_view::floors(&self.doc)
            .into_iter()
            .filter(|f| {
                s0.diff
                    .b
                    .iter()
                    .any(|e| e.level == f.1 && e.kind != Some(daidalos_core::components::Kind::Level))
            })
            .map(|f| (f.1, f.2))
            .collect();
        floors.sort_by(|a, b| a.1.total_cmp(&b.1));
        let scale = crate::SCALE;
        let mm = scale / 1000.0;
        let mut out = Vec::new();
        let s = self.diff.as_mut().expect("あり");
        let mode = std::mem::replace(&mut s.mode, DiffMode::Diff);
        for (name, elev) in floors {
            let n = crate::plan_standard_of(
                &self.doc,
                &self.geom,
                &self.view,
                &self.workspace,
                (false, elev, None),
                &mut self.plan_index,
                None,
                0.0,
            );
            let mut olds = Vec::new();
            for (i, (od, og)) in s.old.iter().enumerate() {
                let lv = s
                    .diff
                    .a
                    .iter()
                    .find(|e| {
                        e.kind == Some(daidalos_core::components::Kind::Level)
                            && e.name == name
                            && daidalos_diff::split(e.id).0 == i
                    })
                    .and_then(|e| e.level_elev)
                    .unwrap_or(elev);
                olds.push(crate::plan_standard_of(
                    od,
                    og,
                    &self.view,
                    &self.workspace,
                    (false, lv, None),
                    &mut s.old_index[i],
                    None,
                    0.0,
                ));
            }
            s.level_filter = Some(name.clone());
            let d = compose_plan(s, &n, &olds, &[], mm);
            s.level_filter = None;
            out.push((format!("{name} 平面図の差分"), d.to_svg(scale)));
        }
        for (label, dir) in [
            ("アクソメの差分(北東から)", [0.5, 0.7, 0.55]),
            ("アクソメの差分(南西から)", [-0.5, -0.7, 0.55]),
        ] {
            let n = daidalos_arch::box_drawing(&self.doc, dir, scale, "", None);
            let olds: Vec<Drawing> = s
                .old
                .iter()
                .map(|(d, _)| daidalos_arch::box_drawing(d, dir, scale, "", None))
                .collect();
            let d = compose_with(s, &n, &olds, &[], mm, false);
            out.push((label.to_string(), d.to_svg(scale)));
        }
        s.mode = mode;
        out
    }

    /// 要素(新版の鍵、または旧版の偽の ID)を選んで、`focus` の位置へ 3D・2D を寄せる
    pub fn diff_select(&mut self, id: ElementId, focus: Focus) {
        let Some(s) = &self.diff else { return };
        let (b_key, a_key) = if is_ghost(id) {
            (s.diff.partner_of_a(ghost_key(id)), Some(ghost_key(id)))
        } else {
            (Some(id), s.diff.matched_by.get(&id).map(|m| m.0))
        };
        let pick = |e: Option<&daidalos_diff::Elem>| e.and_then(|e| e.pos.map(|p| (p, e.size.unwrap_or([1.0; 3]))));
        let new = pick(b_key.and_then(|k| s.diff.elem_b(k)));
        let old = pick(a_key.and_then(|k| s.diff.elem_a(k)));
        let boxes: Vec<([f64; 3], [f64; 3])> = match focus {
            Focus::New => new.into_iter().chain(old.filter(|_| new.is_none())).collect(),
            Focus::Old => old.into_iter().chain(new.filter(|_| old.is_none())).collect(),
            Focus::Both => new.into_iter().chain(old).collect(),
        };
        self.view.selection = vec![b_key.unwrap_or(ghost_id(a_key.unwrap_or(id)))];
        self.note_selection();
        if boxes.is_empty() {
            return;
        }
        let mut b = Aabb::EMPTY;
        for (p, sz) in &boxes {
            b.add([0, 1, 2].map(|k| p[k] - sz[k] / 2.0));
            b.add([0, 1, 2].map(|k| p[k] + sz[k] / 2.0));
        }
        let a = self.aspect3d();
        self.view.camera.fit(&b.inflate(3.5), a);
        if let (_, Some(r)) = self.rects() {
            let (w, h) = (
                (b.max[0] - b.min[0] + 3.0).max(3.0),
                (b.max[1] - b.min[1] + 3.0).max(3.0),
            );
            let sc = ((r.w as f64 - 40.0) / w).min((r.h as f64 - 40.0) / h).clamp(5.0, 70.0);
            let c = b.center();
            self.sheet = Some(Xform2 {
                origin: [
                    r.x as f64 + r.w as f64 / 2.0 - c[0] * sc,
                    r.y as f64 + r.h as f64 / 2.0 + c[1] * sc,
                ],
                scale: sc,
                flip_y: true,
            });
        }
        self.scene_dirty = true;
        self.invalidate_plan();
    }

    /// テスト用: GPU なしで 3D のシーンを作り直して差分を載せる
    pub fn diff_patch_scene_for_test(&mut self) {
        self.scene = daidalos_render::Scene::build(&self.doc);
        self.diff_patch_scene();
    }

    /// 旧版を .dai から読む
    pub fn diff_open_old(path: &std::path::Path) -> Result<(Document, Geom), String> {
        crate::domains::open(path).map(|(d, _, g)| (d, g))
    }

    /// 今の状態の複製(以降の編集と比べる)
    pub fn diff_snapshot_now(&self) -> (Document, Geom) {
        (self.doc.snapshot().into_document(), self.geom.clone())
    }

    /// Undo を `steps` 手戻した状態(導出は作り直す)
    pub fn diff_snapshot_back(&self, steps: usize) -> (Document, Geom) {
        let doc = self.doc.snapshot_back(steps).into_document();
        let (d, _, g) = crate::domains::wire(doc);
        (d, g)
    }
}
