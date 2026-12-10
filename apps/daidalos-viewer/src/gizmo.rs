//! 移動・回転ギズモと選択の強調・Tab 切替・連鎖選択(数学は `daidalos_view::gizmo`)。

use std::time::{Duration, Instant};

use daidalos_command::Source;
use daidalos_contrib::{Dispatch, Op, resolve_handler};
use daidalos_core::ElementId;
use daidalos_core::components::Kind;
use daidalos_geom::Aabb;
use daidalos_view::gizmo::{self as gz, Basis, Delta, Drag3, Handle, Mode, Space};
use daidalos_view::{Anchor, Drawing, Item, Shape};
use glam::DVec3;
use serde_json::{Value, json};

use crate::{App, Rect, dm};

const COL_X: [f32; 4] = [0.93, 0.26, 0.26, 1.0];
const COL_Y: [f32; 4] = [0.30, 0.78, 0.32, 1.0];
const COL_Z: [f32; 4] = [0.26, 0.47, 0.96, 1.0];
const COL_HOT: [f32; 4] = [1.0, 0.88, 0.15, 1.0];
const COL_GHOST: [f32; 4] = [0.15, 0.55, 1.0, 1.0];
const AXIS_COL: [[f32; 4]; 3] = [COL_X, COL_Y, COL_Z];
/// ギズモの 3D での大きさ(px)
const SIZE_PX: f64 = 110.0;

/// 断面図の 2 軸(横 = 切断線の向き、縦 = 高さ)か、平面図の XY か
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Plane2 {
    Plan,
    Section { a: [f64; 2], u: [f64; 2] },
}

impl Plane2 {
    fn to2(self, p: DVec3) -> [f64; 2] {
        match self {
            Plane2::Plan => [p.x, p.y],
            Plane2::Section { a, u } => [(p.x - a[0]) * u[0] + (p.y - a[1]) * u[1], p.z],
        }
    }

    fn to_world(self, d: [f64; 2]) -> DVec3 {
        match self {
            Plane2::Plan => DVec3::new(d[0], d[1], 0.0),
            Plane2::Section { u, .. } => DVec3::new(u[0] * d[0], u[1] * d[0], d[1]),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum View {
    D3,
    D2,
}

struct Active {
    view: View,
    handle: Handle,
    basis: Basis,
    d3: Option<Drag3>,
    plane: Plane2,
    start2: [f64; 2],
    ang0: f64,
    delta: Delta,
    numeric: Option<String>,
    cmd: String,
    snap: Option<&'static str>,
}

/// ドライランの結果(`moved` の要素ごとの移動量)
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Dry {
    pub moved: Vec<(ElementId, [f64; 3])>,
    pub added: usize,
    pub removed: Vec<ElementId>,
    /// 新しい位置の線(`moved` の `start`・`end` と、`added` の管の `start`・`end`)。ゴーストの線にする
    pub lines: Vec<([f64; 3], [f64; 3])>,
    /// `added` の継手などの位置(`at`)
    pub points: Vec<[f64; 3]>,
    /// 線で出す `moved` の要素(箱のゴーストは出さない)
    pub line_ids: Vec<ElementId>,
}

fn p3(v: Option<&Value>) -> Option<[f64; 3]> {
    let a = v?.as_array()?;
    let f = |k: usize| a.get(k).and_then(Value::as_f64);
    Some([f(0)?, f(1)?, f(2).unwrap_or(0.0)])
}

/// `{"moved": [{"id", "delta"}], "added": [...], "removed": [id]}` を読む。形が違えば `None`
pub fn parse_dry(v: &Value) -> Option<Dry> {
    let moved = v.get("moved")?.as_array()?;
    let mut d = Dry::default();
    for m in moved {
        let id = ElementId(m.get("id")?.as_u64()?);
        let Some(dl) = m.get("delta").and_then(Value::as_array) else {
            continue;
        };
        let f = |k: usize| dl.get(k).and_then(Value::as_f64).unwrap_or(0.0);
        d.moved.push((id, [f(0), f(1), f(2)]));
        if let (Some(a), Some(b)) = (p3(m.get("start")), p3(m.get("end"))) {
            d.lines.push((a, b));
            d.line_ids.push(id);
        }
    }
    let added = v.get("added").and_then(Value::as_array);
    d.added = added.map_or(0, Vec::len);
    for a in added.into_iter().flatten() {
        match (p3(a.get("start")), p3(a.get("end")), p3(a.get("at"))) {
            (Some(s), Some(e), _) => d.lines.push((s, e)),
            (_, _, Some(at)) => d.points.push(at),
            _ => {}
        }
    }
    d.removed = v
        .get("removed")
        .and_then(Value::as_array)
        .map(|r| {
            r.iter()
                .filter_map(|i| i.as_u64().or_else(|| i.get("id")?.as_u64()).map(ElementId))
                .collect()
        })
        .unwrap_or_default();
    Some(d)
}

pub struct Gizmo {
    pub mode: Mode,
    pub space: Space,
    pub on: bool,
    /// ホバー中のハンドルと、そのビュー
    hover: Option<(View, Handle)>,
    drag: Option<Active>,
    pub hover_el: Option<ElementId>,
    /// 連鎖選択で足された要素と、そのときの選択(選択が変わったら強調をやめる)
    linked: Option<(Vec<ElementId>, Vec<ElementId>)>,
    tab_at: Option<[f64; 2]>,
    last_click: Option<(Instant, [f64; 2])>,
    dry: Option<(String, Option<Dry>)>,
    dry_at: Option<Instant>,
    /// Ctrl の増分スナップ: 移動(m)・回転(度)
    pub step: f64,
    pub step_deg: f64,
}

impl Default for Gizmo {
    fn default() -> Self {
        Gizmo {
            mode: Mode::Move,
            space: Space::World,
            on: true,
            hover: None,
            drag: None,
            hover_el: None,
            linked: None,
            tab_at: None,
            last_click: None,
            dry: None,
            dry_at: None,
            step: 0.1,
            step_deg: 15.0,
        }
    }
}

impl Gizmo {
    pub fn dragging(&self) -> bool {
        self.drag.is_some()
    }
}

fn px_dist(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

fn round6(v: f64) -> f64 {
    (v * 1e6).round() / 1e6
}

/// 絶対 px の図形を Drawing に積む。3D は px のまま、2D は図面の座標に直して `k` 倍の太さで置く
struct Pen<'a> {
    d: &'a mut Drawing,
    map: &'a dyn Fn([f64; 2]) -> [f64; 2],
    k: f64,
}

impl Pen<'_> {
    fn line(&mut self, c: [f32; 4], a: [f64; 2], b: [f64; 2], w: f64) {
        self.d.line(None, c, (self.map)(a), (self.map)(b), w * self.k);
    }

    fn fill(&mut self, c: [f32; 4], pts: &[[f64; 2]]) {
        if pts.len() >= 3 {
            self.d.fill(None, c, vec![pts.iter().map(|p| (self.map)(*p)).collect()]);
        }
    }

    fn poly(&mut self, c: [f32; 4], pts: &[[f64; 2]], w: f64) {
        for i in 0..pts.len() {
            self.line(c, pts[i], pts[(i + 1) % pts.len()], w);
        }
    }

    fn label(&mut self, at: [f64; 2], text: &str) {
        let size = 13.0;
        let w: f64 = text.chars().map(|c| if c.is_ascii() { 0.58 } else { 1.0 }).sum::<f64>() * size + 12.0;
        let (x, y) = (at[0], at[1]);
        let bg = [[x, y - 10.0], [x + w, y - 10.0], [x + w, y + 10.0], [x, y + 10.0]];
        self.fill([0.08, 0.1, 0.14, 0.88], &bg);
        self.d.text(
            [1.0, 1.0, 1.0, 1.0],
            (self.map)([x + 6.0, y]),
            size * self.k,
            text,
            Anchor::Left,
        );
    }
}

fn with_alpha(c: [f32; 4], a: f32) -> [f32; 4] {
    [c[0], c[1], c[2], a]
}

impl App {
    /// ドライランの結果の件数(moved・added・removed)。テスト・台本の確認用
    pub fn gizmo_dry_counts(&self) -> Option<(usize, usize, usize)> {
        let d = self.gz.dry.as_ref()?.1.as_ref()?;
        Some((d.moved.len(), d.added, d.removed.len()))
    }

    // ---- 選択の基準 ---------------------------------------------------------------------------

    /// 要素ごとの外接箱。形状を持たない要素は通り芯の線・平面図の図形から作る
    pub(crate) fn element_bounds(&self, ids: &[ElementId]) -> Vec<(ElementId, Aabb)> {
        let want: std::collections::HashSet<ElementId> = ids.iter().copied().collect();
        let mut out: Vec<(ElementId, Aabb)> = Vec::new();
        for it in self.scene.items.iter().filter(|it| want.contains(&it.id)) {
            out.push((it.id, it.bounds));
        }
        for id in ids {
            if out.iter().any(|(i, _)| i == id) {
                continue;
            }
            let mut b = Aabb::EMPTY;
            if let Some(g) = self.doc.get::<daidalos_core::components::GridLine>(*id) {
                b.add([g.start[0], g.start[1], 0.0]);
                b.add([g.end[0], g.end[1], 0.0]);
            } else if let Some(d) = self.plan_shown() {
                let z = self.plan_level;
                for it in d.items.iter().filter(|it| it.id == Some(*id)) {
                    match &it.shape {
                        Shape::Line { a, b: e, .. } => [*a, *e].iter().for_each(|p| b.add([p[0], p[1], z])),
                        Shape::Fill { rings, .. } => rings.iter().flatten().for_each(|p| b.add([p[0], p[1], z])),
                        Shape::Circle { c, r, .. } => {
                            b.add([c[0] - r, c[1] - r, z]);
                            b.add([c[0] + r, c[1] + r, z]);
                        }
                        Shape::Text { .. } => {}
                    }
                }
            }
            if !b.is_empty() {
                out.push((*id, b));
            }
        }
        out
    }

    fn pivot(&self) -> Option<DVec3> {
        let mut b = Aabb::EMPTY;
        for (_, x) in self.element_bounds(&self.view.selection) {
            b = b.union(&x);
        }
        (!b.is_empty()).then(|| b.center().into())
    }

    /// ローカル軸の向き(Transform の z 回転、壁・線形の要素ならその向き)
    fn local_rot(&self) -> f64 {
        let Some(id) = self.view.selection.first() else {
            return 0.0;
        };
        if let Some(t) = self.doc.get::<daidalos_core::components::Transform>(*id) {
            return t.rotation_z;
        }
        if let Some(w) = self.doc.get::<daidalos_arch::WallDef>(*id) {
            return (w.end[1] - w.start[1]).atan2(w.end[0] - w.start[0]);
        }
        if let Some(l) = self.doc.get::<daidalos_testkit::Line>(*id) {
            return (l.end[1] - l.start[1]).atan2(l.end[0] - l.start[0]);
        }
        0.0
    }

    fn gizmo_basis(&self, o: DVec3) -> Basis {
        let rot = if self.gz.space == Space::Local {
            self.local_rot()
        } else {
            0.0
        };
        Basis::rotated_z(o.into(), rot)
    }

    fn gizmo_active(&self) -> bool {
        self.gz.on && self.tool.is_none() && self.diff.is_none() && !self.view.selection.is_empty()
    }

    fn rect3_at(&self, p: [f64; 2]) -> Option<Rect> {
        self.rects().0.filter(|r| r.contains(p))
    }

    /// 2D のギズモを出せる図面か(平面図、または切断線だけの単純な断面図)
    fn plane2(&self) -> Option<Plane2> {
        if self.sheet_kind.is_some() || self.custom_sheet.is_some() || self.layout == crate::Layout::Frame {
            return None;
        }
        self.sheet?;
        self.plan.as_ref()?;
        match self.section_cut {
            None => Some(Plane2::Plan),
            Some((a, b)) if self.view.ext.cut.is_none() => {
                let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
                let l = dx.hypot(dy).max(1e-9);
                Some(Plane2::Section { a, u: [dx / l, dy / l] })
            }
            Some(_) => None,
        }
    }

    fn rotate_ok(&self, view: View) -> bool {
        view == View::D3 || self.plane2() == Some(Plane2::Plan)
    }

    // ---- ハンドラの解決・コマンド -------------------------------------------------------------

    fn handler_cmd(&self, op: Op) -> String {
        let tags: Vec<Vec<String>> = self
            .view
            .selection
            .iter()
            .map(|id| {
                let mut t: Vec<String> = self
                    .doc
                    .get::<Kind>(*id)
                    .map(|k| format!("{k:?}"))
                    .into_iter()
                    .collect();
                t.extend(self.doc.component_names(*id));
                t
            })
            .collect();
        resolve_handler(&self.host.move_handlers(), &tags, op)
    }

    fn op_args(&self, d: Delta, pivot: DVec3) -> (Op, Value) {
        match d {
            Delta::Move(v) => (
                Op::Move,
                json!({"dx": round6(v.x), "dy": round6(v.y), "dz": round6(v.z)}),
            ),
            Delta::Rotate { rad, .. } => (
                Op::Rotate,
                json!({"angle": round6(rad.to_degrees()), "cx": round6(pivot.x), "cy": round6(pivot.y)}),
            ),
        }
    }

    /// ドラッグの確定。1 回のコマンド(連動の Tx もまとめて Undo 1 回)
    fn gizmo_commit(&mut self, a: &Active) {
        let Some(pivot) = self.pivot() else { return };
        let zero = match a.delta {
            Delta::Move(v) => v.length() < 1e-9,
            Delta::Rotate { rad, .. } => rad.abs() < 1e-9,
        };
        if zero {
            return;
        }
        let (op, args) = self.op_args(a.delta, pivot);
        let cmd = self.handler_cmd(op);
        let before = self.doc.undo_len();
        self.command_args(&cmd, args);
        let n = self.doc.undo_len().saturating_sub(before);
        if n > 1 {
            dm(&mut self.doc, &mut self.plan_job).merge_last_undo(n);
        }
    }

    /// ドライラン: コマンドが `dry_run` を宣言しているときだけ、`dry_run = true` で呼んで変更の一覧をもらう。
    /// 宣言がなければ呼ばない(未対応のコマンドを本当に実行してしまわないため)
    fn gizmo_dry(&mut self, cmd: &str, delta: Delta, pivot: DVec3) {
        let declared = self
            .host
            .registry()
            .get(cmd)
            .is_some_and(|c| c.args_schema.0.iter().any(|a| a.name == "dry_run"));
        if !declared || self.gz.dry_at.is_some_and(|t| t.elapsed() < Duration::from_millis(60)) {
            return;
        }
        self.gz.dry_at = Some(Instant::now());
        let (_, mut args) = self.op_args(delta, pivot);
        args["dry_run"] = json!(true);
        self.note_selection();
        let cx = self.context();
        let r = self
            .host
            .execute(dm(&mut self.doc, &mut self.plan_job), &cx, cmd, args, Source::Ui);
        let dry = match r {
            Ok(Dispatch::Done(v)) => parse_dry(&v),
            _ => None,
        };
        self.gz.dry = Some((cmd.to_string(), dry));
    }

    // ---- 入力 ---------------------------------------------------------------------------------

    /// 左ボタンを押した。ギズモをつかんだら真(ドラッグを始める)
    pub(crate) fn gizmo_down(&mut self, p: [f64; 2]) -> bool {
        if !self.gizmo_active() {
            return false;
        }
        // 一時寸法の値(壁の中点)がギズモの中央と重なるときは、寸法の編集を優先する
        let on_dim = self.temp_dims().iter().any(|t| {
            let m = [(t.a[0] + t.b[0]) / 2.0, (t.a[1] + t.b[1]) / 2.0];
            self.plan_px(m).is_some_and(|q| px_dist(q, p) <= 16.0)
        });
        let Some(pivot) = self.pivot() else { return false };
        let basis = self.gizmo_basis(pivot);
        if let Some(r) = self.rect3_at(p) {
            let (w, h) = (r.w as f64, r.h as f64);
            let local = [p[0] - r.x as f64, p[1] - r.y as f64];
            let cam = self.view.camera;
            let scale = gz::screen_size(&cam, h, pivot.into(), SIZE_PX);
            let rings = [false, false, true];
            let Some(handle) = gz::hit_3d(&cam, (w, h), &basis, scale, self.gz.mode, rings, local) else {
                return false;
            };
            let ray = gz::camera_ray(&cam, w, h, local[0], local[1]);
            let Some(d3) = gz::drag_start(handle, basis, &ray, &cam) else {
                return false;
            };
            let ang0 = if let Handle::Ring(i) = handle {
                gz::ring_angle(&ray, &basis, i).unwrap_or(0.0)
            } else {
                0.0
            };
            let op = if matches!(handle, Handle::Ring(_)) {
                Op::Rotate
            } else {
                Op::Move
            };
            self.gz.dry = None;
            self.gz.drag = Some(Active {
                view: View::D3,
                handle,
                basis,
                d3: Some(d3),
                plane: Plane2::Plan,
                start2: [0.0; 2],
                ang0,
                delta: if op == Op::Move {
                    Delta::Move(DVec3::ZERO)
                } else {
                    Delta::Rotate { axis: 2, rad: 0.0 }
                },
                numeric: None,
                cmd: self.handler_cmd(op),
                snap: None,
            });
            return true;
        }
        let (Some(plane), Some(x), Some(r2)) = (self.plane2(), self.sheet, self.rects().1) else {
            return false;
        };
        if !r2.contains(p) {
            return false;
        }
        let c = x.px(plane.to2(pivot)).map(f64::from);
        let Some(handle) = gz::hit_2d(c, p, self.rotate_ok(View::D2)) else {
            return false;
        };
        if on_dim {
            return false;
        }
        let w = x.inverse(p);
        let op = if matches!(handle, Handle::Ring(_)) {
            Op::Rotate
        } else {
            Op::Move
        };
        let basis = match plane {
            Plane2::Plan => Basis::world(pivot.into()),
            Plane2::Section { u, .. } => Basis {
                origin: pivot,
                axes: [DVec3::new(u[0], u[1], 0.0), DVec3::Z, DVec3::new(-u[1], u[0], 0.0)],
            },
        };
        self.gz.dry = None;
        self.gz.drag = Some(Active {
            view: View::D2,
            handle,
            basis,
            d3: None,
            plane,
            start2: w,
            ang0: 0.0,
            delta: if op == Op::Move {
                Delta::Move(DVec3::ZERO)
            } else {
                Delta::Rotate { axis: 2, rad: 0.0 }
            },
            numeric: None,
            cmd: self.handler_cmd(op),
            snap: None,
        });
        true
    }

    pub(crate) fn gizmo_move(&mut self, p: [f64; 2]) {
        let Some(mut a) = self.gz.drag.take() else {
            self.gizmo_hover(p);
            return;
        };
        if a.numeric.is_none() {
            self.gizmo_drag_to(&mut a, p);
            if let Some(pv) = self.pivot() {
                let cmd = a.cmd.clone();
                self.gizmo_dry(&cmd, a.delta, pv);
            }
        }
        self.gz.drag = Some(a);
    }

    /// カーソル位置から今の移動量・回転量を決める(スナップ込み)
    fn gizmo_drag_to(&mut self, a: &mut Active, p: [f64; 2]) {
        let ctrl = self.mouse.ctrl;
        a.snap = None;
        let mut delta = match a.view {
            View::D3 => {
                let Some(r) = self.rects().0 else { return };
                let (w, h) = (r.w as f64, r.h as f64);
                let ray = gz::camera_ray(&self.view.camera, w, h, p[0] - r.x as f64, p[1] - r.y as f64);
                let Some(d) = a.d3.as_ref().and_then(|d| gz::drag_update(d, &ray)) else {
                    return;
                };
                d
            }
            View::D2 => {
                let Some(x) = self.sheet else { return };
                let cur = x.inverse(p);
                match a.handle {
                    Handle::Ring(_) => Delta::Rotate {
                        axis: 2,
                        rad: gz::angle_2d([a.basis.origin.x, a.basis.origin.y], a.start2, cur),
                    },
                    h => {
                        let m = gz::move_2d(h, a.start2, cur);
                        Delta::Move(a.plane.to_world(m))
                    }
                }
            }
        };
        if ctrl {
            delta = gz::snap_delta(delta, &a.basis, a.handle, self.gz.step, self.gz.step_deg);
        } else if let Delta::Move(v) = delta
            && self.snap_on
            && let Some((nv, label)) = self.gizmo_snap(a, v)
        {
            delta = Delta::Move(nv);
            a.snap = Some(label);
        }
        a.delta = delta;
    }

    /// 端点・交点などへのスナップ。XY の移動だけ(平面図と、3D の XY 平面・水平な軸・自由移動)
    fn gizmo_snap(&self, a: &Active, v: DVec3) -> Option<(DVec3, &'static str)> {
        let xy_move = match (a.view, a.handle) {
            (View::D3, Handle::Plane(2) | Handle::Axis(0 | 1) | Handle::Center) => true,
            (View::D2, _) => a.plane == Plane2::Plan,
            _ => false,
        };
        if !xy_move {
            return None;
        }
        let o = a.basis.origin;
        let tgt = [o.x + v.x, o.y + v.y];
        let s = self.snap_at(tgt, None);
        if s.kind == daidalos_arch::SnapKind::None {
            return None;
        }
        let diff = DVec3::new(s.point[0] - o.x, s.point[1] - o.y, 0.0);
        let out = match a.handle {
            Handle::Axis(i) => a.basis.axes[i] * diff.dot(a.basis.axes[i]),
            _ => DVec3::new(diff.x, diff.y, v.z),
        };
        Some((out, s.kind.label()))
    }

    fn gizmo_hover(&mut self, p: [f64; 2]) {
        self.gz.hover = None;
        self.gz.hover_el = None;
        if self.tool.is_some() {
            return;
        }
        if self.gizmo_active()
            && let Some(pivot) = self.pivot()
        {
            let basis = self.gizmo_basis(pivot);
            if let Some(r) = self.rect3_at(p) {
                let cam = self.view.camera;
                let scale = gz::screen_size(&cam, r.h as f64, pivot.into(), SIZE_PX);
                let local = [p[0] - r.x as f64, p[1] - r.y as f64];
                self.gz.hover = gz::hit_3d(
                    &cam,
                    (r.w as f64, r.h as f64),
                    &basis,
                    scale,
                    self.gz.mode,
                    [false, false, true],
                    local,
                )
                .map(|h| (View::D3, h));
            } else if let (Some(plane), Some(x)) = (self.plane2(), self.sheet) {
                let c = x.px(plane.to2(pivot)).map(f64::from);
                self.gz.hover = gz::hit_2d(c, p, self.rotate_ok(View::D2)).map(|h| (View::D2, h));
            }
        }
        if self.gz.hover.is_none() {
            self.gz.hover_el = self.candidates_at(p).first().copied();
        }
    }

    pub(crate) fn gizmo_up(&mut self) {
        if let Some(a) = self.gz.drag.take() {
            self.gizmo_commit(&a);
            self.gz.dry = None;
        }
    }

    /// ギズモ・数値入力・Tab 切替のキー。処理したら真
    pub(crate) fn gizmo_key(&mut self, k: &str) -> bool {
        if let Some(mut a) = self.gz.drag.take() {
            let mut keep = true;
            match k {
                "Esc" => {
                    keep = false;
                    self.gz.dry = None;
                    self.status = "ギズモ: 取消".into();
                }
                "Tab" => {
                    a.numeric = if a.numeric.is_some() { None } else { Some(String::new()) };
                    self.status = "距離・角度を数値で入力(Enter で確定、Tab で戻す)".into();
                }
                "Enter" if a.numeric.is_some() => {
                    self.gizmo_commit(&a);
                    keep = false;
                    self.gz.dry = None;
                }
                "Backspace" if a.numeric.is_some() => {
                    a.numeric.as_mut().expect("確認済み").pop();
                    self.gizmo_numeric(&mut a);
                }
                "." | "-" | "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" if a.numeric.is_some() => {
                    a.numeric.as_mut().expect("確認済み").push_str(k);
                    self.gizmo_numeric(&mut a);
                }
                _ => {}
            }
            if keep {
                self.gz.drag = Some(a);
            }
            return true;
        }
        if k == "Tab" && self.tool.is_none() {
            return self.tab_cycle();
        }
        if self.view.selection.is_empty() {
            return false;
        }
        match k {
            "W" => {
                self.gz.mode = Mode::Move;
                self.status = "ギズモ: 移動(W)".into();
                true
            }
            "E" if !matches!(self.workspace.as_str(), "mech" | "struct") => {
                self.gz.mode = Mode::Rotate;
                self.status = "ギズモ: 回転(E)".into();
                true
            }
            "L" => {
                self.gz.space = if self.gz.space == Space::World {
                    Space::Local
                } else {
                    Space::World
                };
                self.status = format!(
                    "ギズモ: {}座標(L)",
                    if self.gz.space == Space::World {
                        "ワールド"
                    } else {
                        "ローカル"
                    }
                );
                true
            }
            _ => false,
        }
    }

    fn gizmo_numeric(&mut self, a: &mut Active) {
        let v = a.numeric.as_deref().and_then(|s| s.parse::<f64>().ok());
        if let Some(v) = v {
            a.delta = gz::numeric_delta(a.handle, &a.basis, a.delta, v);
        }
    }

    // ---- Tab 切替・連鎖選択 -------------------------------------------------------------------

    /// カーソル位置に重なる要素(手前から)。非表示は除く
    pub fn candidates_at(&self, p: [f64; 2]) -> Vec<ElementId> {
        let (_, r2) = self.rects();
        let mut v: Vec<ElementId> = if let (Some(r), Some(d), Some(x)) = (r2, self.plan_shown(), self.sheet)
            && r.contains(p)
        {
            d.pick_all(x.inverse(p), 3.0 / x.scale)
        } else if let Some(r) = self.rect3_at(p) {
            if self.scene.items.len() > 200_000 {
                return Vec::new();
            }
            let ray = gz::camera_ray(
                &self.view.camera,
                r.w as f64,
                r.h as f64,
                p[0] - r.x as f64,
                p[1] - r.y as f64,
            );
            let mut hits: Vec<(f64, ElementId)> = self
                .scene
                .items
                .iter()
                .filter(|it| self.view.visible(it.id, None))
                .filter_map(|it| gz::ray_aabb(&ray, it.bounds.min, it.bounds.max).map(|t| (t, it.id)))
                .collect();
            hits.sort_by(|a, b| a.0.total_cmp(&b.0));
            hits.into_iter().map(|h| h.1).collect()
        } else {
            Vec::new()
        };
        v.retain(|i| !self.view.hidden.contains(i));
        v
    }

    /// Tab: カーソルに重なる候補を順に選ぶ(Shift Tab は逆順)
    fn tab_cycle(&mut self) -> bool {
        let p = self.mouse.last;
        let c = self.candidates_at(p);
        if c.is_empty() {
            return false;
        }
        let cur = if self.gz.tab_at == Some(p) {
            self.view.selection.last().copied()
        } else {
            None
        };
        self.gz.tab_at = Some(p);
        if let Some(id) = gz::cycle(&c, cur, 1) {
            self.view.selection = vec![id];
            self.note_selection();
            let i = c.iter().position(|x| *x == id).unwrap_or(0);
            self.status = format!("候補 {}/{}: {}(Tab で次へ)", i + 1, c.len(), self.describe(id));
        }
        true
    }

    /// 選択の連鎖。選択の種類に `[[contributes.select_expanders]]` があれば、そのコマンドの結果の `ids` を選択にする
    pub fn select_connected(&mut self) -> bool {
        let Some(&first) = self.view.selection.first() else {
            return false;
        };
        let mut tags: Vec<String> = self
            .doc
            .get::<Kind>(first)
            .map(|k| format!("{k:?}"))
            .into_iter()
            .collect();
        tags.extend(self.doc.component_names(first));
        let Some(cmd) = daidalos_contrib::expander_for(&self.host.select_expanders(), &tags).map(|e| e.command.clone())
        else {
            return false;
        };
        if self.host.registry().get(&cmd).is_none() {
            return false;
        }
        let before = self.view.selection.clone();
        self.command_args(&cmd, Value::Null);
        if self.view.selection != before {
            let rest: Vec<ElementId> = self.view.selection.iter().copied().filter(|i| *i != first).collect();
            self.gz.linked = Some((rest, self.view.selection.clone()));
        }
        true
    }

    /// 選択に連鎖選択の宣言があるか(右クリックメニューの出し分け)
    pub fn can_select_connected(&self) -> bool {
        let Some(&first) = self.view.selection.first() else {
            return false;
        };
        let mut tags: Vec<String> = self
            .doc
            .get::<Kind>(first)
            .map(|k| format!("{k:?}"))
            .into_iter()
            .collect();
        tags.extend(self.doc.component_names(first));
        daidalos_contrib::expander_for(&self.host.select_expanders(), &tags)
            .is_some_and(|e| self.host.registry().get(&e.command).is_some())
    }

    /// クリックが 2 回続いたか(ダブルクリックで連鎖選択)
    pub(crate) fn gizmo_double_click(&mut self, p: [f64; 2]) -> bool {
        let now = Instant::now();
        let dbl = self
            .gz
            .last_click
            .is_some_and(|(t, q)| now.duration_since(t) < Duration::from_millis(450) && px_dist(p, q) < 5.0);
        self.gz.last_click = if dbl { None } else { Some((now, p)) };
        dbl
    }

    /// 連鎖選択で足された要素(選択が変わっていなければ)
    fn linked_ids(&self) -> Vec<ElementId> {
        self.gz
            .linked
            .as_ref()
            .filter(|(_, sel)| *sel == self.view.selection)
            .map(|(l, _)| l.clone())
            .unwrap_or_default()
    }

    // ---- 描画 ---------------------------------------------------------------------------------

    /// 今の移動量・回転量で動かした外接箱の 8 隅
    fn moved_corners(&self, b: &Aabb, d: Delta, pivot: DVec3) -> [[f64; 3]; 8] {
        gz::box_corners(b.min, b.max).map(|c| {
            let mut p = DVec3::from(c);
            match d {
                Delta::Move(v) => p += v,
                Delta::Rotate { rad, .. } => {
                    let (s, k) = rad.sin_cos();
                    let (x, y) = (p.x - pivot.x, p.y - pivot.y);
                    p = DVec3::new(pivot.x + x * k - y * s, pivot.y + x * s + y * k, p.z);
                }
            }
            p.into()
        })
    }

    /// 3D の外接箱を重ねる(太い輪郭 + 半透明の塗り)
    fn draw_box3(&self, pen: &mut Pen, r: Rect, corners: &[[f64; 3]; 8], color: [f32; 4], fill: f32, w: f64) {
        let cam = &self.view.camera;
        let pts: Option<Vec<[f64; 2]>> = corners
            .iter()
            .map(|c| {
                cam.project(*c, r.w as f64, r.h as f64)
                    .map(|p| [p[0] + r.x as f64, p[1] + r.y as f64])
            })
            .collect();
        let Some(p) = pts else { return };
        if fill > 0.0 {
            pen.fill(with_alpha(color, fill), &gz::convex_hull(p.clone()));
        }
        for (a, b) in gz::BOX_EDGES {
            pen.line(color, p[a], p[b], w);
        }
    }

    /// 3D ビューに重ねるもの(選択・ホバー・連動の強調、ギズモ、ドラッグ中のゴースト)。無ければ `None`
    pub(crate) fn gizmo_overlay(&self) -> Option<Drawing> {
        let r = self.rects().0?;
        let mut d = Drawing::default();
        let ident = |p: [f64; 2]| p;
        let mut pen = Pen {
            d: &mut d,
            map: &ident,
            k: 1.0,
        };
        let sel = &self.view.selection;
        let linked = self.linked_ids();
        let only_sel: Vec<ElementId> = sel.iter().copied().filter(|i| !linked.contains(i)).collect();
        for (ids, col) in [
            (only_sel.as_slice(), daidalos_view::gizmo::SEL_COLOR),
            (&linked[..], daidalos_view::gizmo::LINKED_COLOR),
        ] {
            for (_, b) in self.element_bounds(ids) {
                self.draw_box3(&mut pen, r, &gz::box_corners(b.min, b.max), col, 0.22, 3.0);
            }
        }
        if let Some(h) = self.gz.hover_el.filter(|h| !sel.contains(h)) {
            for (_, b) in self.element_bounds(&[h]) {
                self.draw_box3(
                    &mut pen,
                    r,
                    &gz::box_corners(b.min, b.max),
                    daidalos_view::gizmo::HOVER_COLOR,
                    0.15,
                    2.5,
                );
            }
        }
        let pivot = self.pivot().filter(|_| self.gizmo_active())?;
        self.draw_ghost3(&mut pen, r, pivot);
        self.draw_handles3(&mut pen, r, pivot);
        Some(d)
    }

    fn draw_ghost3(&self, pen: &mut Pen, r: Rect, pivot: DVec3) {
        let Some(a) = self.gz.drag.as_ref().filter(|a| a.view == View::D3) else {
            return;
        };
        let dry = self
            .gz
            .dry
            .as_ref()
            .filter(|(c, _)| *c == a.cmd)
            .and_then(|(_, d)| d.as_ref());
        let mut ids: Vec<(ElementId, Option<[f64; 3]>)> = dry
            .map(|d| {
                d.moved
                    .iter()
                    .filter(|m| !d.line_ids.contains(&m.0))
                    .map(|m| (m.0, Some(m.1)))
                    .collect()
            })
            .unwrap_or_default();
        for i in &self.view.selection {
            if !dry.is_some_and(|d| d.moved.iter().any(|m| m.0 == *i)) {
                ids.push((*i, None));
            }
        }
        for (id, b) in self.element_bounds(&ids.iter().map(|x| x.0).collect::<Vec<_>>()) {
            let extra = ids.iter().find(|x| x.0 == id).and_then(|x| x.1);
            let dl = extra.map_or(a.delta, |e| Delta::Move(DVec3::from(e)));
            let c = self.moved_corners(&b, dl, pivot);
            self.draw_box3(pen, r, &c, with_alpha(COL_GHOST, 0.95), 0.25, 2.0);
            // 元の位置の薄いゴースト
            self.draw_box3(
                pen,
                r,
                &gz::box_corners(b.min, b.max),
                with_alpha(COL_GHOST, 0.35),
                0.0,
                1.0,
            );
        }
        let to_px = |p: DVec3| {
            self.view
                .camera
                .project(p.into(), r.w as f64, r.h as f64)
                .map(|q| [q[0] + r.x as f64, q[1] + r.y as f64])
        };
        for (s, e) in dry.map(|d| d.lines.as_slice()).unwrap_or_default() {
            if let (Some(p0), Some(p1)) = (to_px((*s).into()), to_px((*e).into())) {
                pen.line(with_alpha(COL_GHOST, 0.95), p0, p1, 4.0);
            }
        }
        for at in dry.map(|d| d.points.as_slice()).unwrap_or_default() {
            if let Some(p) = to_px((*at).into()) {
                let q = [
                    [p[0], p[1] - 7.0],
                    [p[0] + 7.0, p[1]],
                    [p[0], p[1] + 7.0],
                    [p[0] - 7.0, p[1]],
                ];
                pen.fill(with_alpha(COL_HOT, 0.85), &q);
                pen.poly(COL_GHOST, &q, 1.5);
            }
        }
        if let Delta::Move(v) = a.delta
            && let (Some(p0), Some(p1)) = (to_px(pivot), to_px(pivot + v))
        {
            pen.line(with_alpha(COL_GHOST, 0.9), p0, p1, 1.5);
        }
        let at = self.mouse.last;
        pen.label([at[0] + 18.0, at[1] + 18.0], &self.gizmo_label(a));
    }

    fn gizmo_label(&self, a: &Active) -> String {
        let mut s = match a.delta {
            Delta::Move(v) => format!(
                "ΔX {:.3}  ΔY {:.3}  ΔZ {:.3} m   距離 {:.3} m",
                v.x,
                v.y,
                v.z,
                v.length()
            ),
            Delta::Rotate { rad, .. } => format!("回転 {:.1}°", rad.to_degrees()),
        };
        if let Some(n) = &a.numeric {
            s += &format!("   入力: {n}|");
        }
        if let Some(k) = a.snap {
            s += &format!("   [{k}]");
        }
        s
    }

    #[allow(clippy::needless_range_loop)]
    fn draw_handles3(&self, pen: &mut Pen, r: Rect, pivot: DVec3) {
        let cam = self.view.camera;
        let basis = self.gizmo_basis(pivot);
        let scale = gz::screen_size(&cam, r.h as f64, pivot.into(), SIZE_PX);
        let px = |p: DVec3| {
            cam.project(p.into(), r.w as f64, r.h as f64)
                .map(|q| [q[0] + r.x as f64, q[1] + r.y as f64])
        };
        let Some(o) = px(pivot) else { return };
        let active = self.gz.drag.as_ref().map(|a| a.handle);
        let hot = |h: Handle| active == Some(h) || (active.is_none() && self.gz.hover == Some((View::D3, h)));
        match self.gz.mode {
            Mode::Move => {
                for i in 0..3 {
                    let c = if hot(Handle::Axis(i)) { COL_HOT } else { AXIS_COL[i] };
                    let Some(e) = px(pivot + basis.axes[i] * scale) else {
                        continue;
                    };
                    pen.line(c, o, e, 3.0);
                    let (dx, dy) = (e[0] - o[0], e[1] - o[1]);
                    let l = dx.hypot(dy).max(1e-6);
                    let (u, n) = ([dx / l, dy / l], [-dy / l, dx / l]);
                    pen.fill(
                        c,
                        &[
                            [e[0] + u[0] * 12.0, e[1] + u[1] * 12.0],
                            [e[0] + n[0] * 5.5, e[1] + n[1] * 5.5],
                            [e[0] - n[0] * 5.5, e[1] - n[1] * 5.5],
                        ],
                    );
                    pen.d.text(
                        c,
                        (pen.map)([e[0] + u[0] * 22.0, e[1] + u[1] * 22.0]),
                        13.0 * pen.k,
                        ["X", "Y", "Z"][i],
                        Anchor::Center,
                    );
                }
                for i in 0..3 {
                    let q = gz::plane_quad(&basis, i, scale);
                    let s: Option<Vec<[f64; 2]>> = q.iter().map(|p| px(*p)).collect();
                    let Some(s) = s else { continue };
                    let c = if hot(Handle::Plane(i)) { COL_HOT } else { AXIS_COL[i] };
                    pen.fill(with_alpha(c, if hot(Handle::Plane(i)) { 0.55 } else { 0.3 }), &s);
                    pen.poly(c, &s, 1.5);
                }
                let c = if hot(Handle::Center) {
                    COL_HOT
                } else {
                    [0.95, 0.95, 0.95, 1.0]
                };
                let ring: Vec<[f64; 2]> = (0..16)
                    .map(|k| {
                        let t = k as f64 / 16.0 * std::f64::consts::TAU;
                        [o[0] + 7.0 * t.cos(), o[1] + 7.0 * t.sin()]
                    })
                    .collect();
                pen.fill(with_alpha(c, 0.9), &ring);
                pen.poly([0.1, 0.1, 0.1, 1.0], &ring, 1.5);
            }
            Mode::Rotate => {
                for i in 0..3 {
                    let enabled = i == 2;
                    let c = if hot(Handle::Ring(i)) { COL_HOT } else { AXIS_COL[i] };
                    let c = if enabled { c } else { with_alpha(c, 0.3) };
                    let pts: Vec<Option<[f64; 2]>> =
                        gz::ring_points(&basis, i, scale, 64).into_iter().map(px).collect();
                    for w in pts.windows(2) {
                        if let [Some(a), Some(b)] = w {
                            pen.line(c, *a, *b, if enabled { 3.0 } else { 1.5 });
                        }
                    }
                }
                if let Some(a) = self.gz.drag.as_ref().filter(|a| a.view == View::D3)
                    && let (Handle::Ring(i), Delta::Rotate { rad, .. }) = (a.handle, a.delta)
                {
                    let (u, v) = (basis.axes[(i + 1) % 3], basis.axes[(i + 2) % 3]);
                    let mut fan = vec![o];
                    for k in 0..=24 {
                        let t = a.ang0 + rad * k as f64 / 24.0;
                        if let Some(p) = px(pivot + (u * t.cos() + v * t.sin()) * (gz::RING * scale)) {
                            fan.push(p);
                        }
                    }
                    pen.fill(with_alpha(COL_HOT, 0.3), &fan);
                }
            }
        }
    }

    /// 平面図・断面図に重ねるもの(強調・ギズモ・ゴースト)。図面の座標
    pub(crate) fn gizmo_items_2d(&self) -> Vec<Item> {
        let (Some(x), Some(plan), Some(plane)) = (self.sheet, self.plan_shown(), self.plane2()) else {
            return Vec::new();
        };
        if self.rects().1.is_none() {
            return Vec::new();
        }
        let mut items = Vec::new();
        let px = 1.0 / x.scale;
        let sel = &self.view.selection;
        let linked = self.linked_ids();
        let only: Vec<ElementId> = sel.iter().copied().filter(|i| !linked.contains(i)).collect();
        items.extend(daidalos_view::gizmo::highlight_items(
            plan,
            &only,
            daidalos_view::gizmo::SEL_COLOR,
            px,
        ));
        items.extend(daidalos_view::gizmo::highlight_items(
            plan,
            &linked,
            daidalos_view::gizmo::LINKED_COLOR,
            px,
        ));
        if let Some(h) = self.gz.hover_el.filter(|h| !sel.contains(h)) {
            items.extend(daidalos_view::gizmo::highlight_items(
                plan,
                &[h],
                daidalos_view::gizmo::HOVER_COLOR,
                px,
            ));
        }
        if !self.gizmo_active() {
            return items;
        }
        let Some(pivot) = self.pivot() else { return items };
        let mut d = Drawing::default();
        let map = |p: [f64; 2]| x.inverse(p);
        let mut pen = Pen {
            d: &mut d,
            map: &map,
            k: px,
        };
        let c = x.px(plane.to2(pivot)).map(f64::from);
        let s = gz::shape_2d(c);
        let active = self.gz.drag.as_ref().map(|a| a.handle);
        let hot = |h: Handle| active == Some(h) || (active.is_none() && self.gz.hover == Some((View::D2, h)));
        // ゴースト: 動かした図形
        if let Some(a) = self.gz.drag.as_ref().filter(|a| a.view == View::D2) {
            let dry = self
                .gz
                .dry
                .as_ref()
                .filter(|(c, _)| *c == a.cmd)
                .and_then(|(_, d)| d.as_ref());
            let mut groups: Vec<(ElementId, Delta)> = dry
                .map(|d| {
                    d.moved
                        .iter()
                        .map(|(i, v)| (*i, Delta::Move(DVec3::from(*v))))
                        .collect()
                })
                .unwrap_or_default();
            for i in sel {
                if !groups.iter().any(|g| g.0 == *i) {
                    groups.push((*i, a.delta));
                }
            }
            for (id, dl) in groups {
                items.extend(ghost_items(plan, id, dl, [pivot.x, pivot.y], plane));
            }
            for (s, e) in dry.map(|d| d.lines.as_slice()).unwrap_or_default() {
                let (p, q) = (plane.to2(DVec3::from(*s)), plane.to2(DVec3::from(*e)));
                d_line(&mut items, p, q, px * 4.0);
            }
            for at in dry.map(|d| d.points.as_slice()).unwrap_or_default() {
                let c = plane.to2(DVec3::from(*at));
                let r = 5.0 * px;
                for (u, v) in [
                    ([-r, 0.0], [0.0, -r]),
                    ([0.0, -r], [r, 0.0]),
                    ([r, 0.0], [0.0, r]),
                    ([0.0, r], [-r, 0.0]),
                ] {
                    d_line(
                        &mut items,
                        [c[0] + u[0], c[1] + u[1]],
                        [c[0] + v[0], c[1] + v[1]],
                        px * 3.0,
                    );
                }
            }
            let at = self.mouse.last;
            pen.label([at[0] + 18.0, at[1] + 18.0], &self.gizmo_label(a));
        }
        let col = |h: Handle, base: [f32; 4]| if hot(h) { COL_HOT } else { base };
        for (h, tip, base) in [(Handle::Axis(0), s.x_tip, COL_X), (Handle::Axis(1), s.y_tip, COL_Y)] {
            let cc = col(h, base);
            pen.line(cc, c, tip, 3.0);
            let (dx, dy) = (tip[0] - c[0], tip[1] - c[1]);
            let l = dx.hypot(dy);
            let (u, n) = ([dx / l, dy / l], [-dy / l, dx / l]);
            pen.fill(
                cc,
                &[
                    [tip[0] + u[0] * 12.0, tip[1] + u[1] * 12.0],
                    [tip[0] + n[0] * 5.5, tip[1] + n[1] * 5.5],
                    [tip[0] - n[0] * 5.5, tip[1] - n[1] * 5.5],
                ],
            );
        }
        let sq = gz::SQUARE2;
        let quad = [
            [c[0] - sq, c[1] - sq],
            [c[0] + sq, c[1] - sq],
            [c[0] + sq, c[1] + sq],
            [c[0] - sq, c[1] + sq],
        ];
        let cc = col(Handle::Center, [0.95, 0.95, 0.95, 1.0]);
        pen.fill(with_alpha(cc, 0.85), &quad);
        pen.poly([0.1, 0.1, 0.1, 1.0], &quad, 1.5);
        if self.rotate_ok(View::D2) {
            let rc = col(Handle::Ring(2), COL_Z);
            pen.line(with_alpha(rc, 0.6), c, s.rot, 1.5);
            let ring: Vec<[f64; 2]> = (0..16)
                .map(|k| {
                    let t = k as f64 / 16.0 * std::f64::consts::TAU;
                    [s.rot[0] + 7.0 * t.cos(), s.rot[1] + 7.0 * t.sin()]
                })
                .collect();
            pen.fill(with_alpha(rc, 0.4), &ring);
            pen.poly(rc, &ring, 2.0);
        }
        items.extend(d.items);
        items
    }
}

fn d_line(items: &mut Vec<Item>, a: [f64; 2], b: [f64; 2], width: f64) {
    items.push(Item {
        id: None,
        color: with_alpha(COL_GHOST, 0.95),
        shape: Shape::Line {
            a,
            b,
            width,
            dashed: false,
        },
    });
}

/// 図面の中の要素 `id` の図形を、動かした位置に半透明で複製する(ゴースト)
fn ghost_items(plan: &Drawing, id: ElementId, d: Delta, pivot: [f64; 2], plane: Plane2) -> Vec<Item> {
    let f = move |p: [f64; 2]| -> [f64; 2] {
        match d {
            Delta::Move(v) => {
                let (m, o) = (plane.to2(v), plane.to2(DVec3::ZERO));
                [p[0] + m[0] - o[0], p[1] + m[1] - o[1]]
            }
            Delta::Rotate { rad, .. } => {
                let (s, k) = rad.sin_cos();
                let (x, y) = (p[0] - pivot[0], p[1] - pivot[1]);
                [pivot[0] + x * k - y * s, pivot[1] + x * s + y * k]
            }
        }
    };
    plan.items
        .iter()
        .filter(|it| it.id == Some(id))
        .filter_map(|it| {
            let shape = match &it.shape {
                Shape::Line { a, b, width, dashed } => Shape::Line {
                    a: f(*a),
                    b: f(*b),
                    width: *width,
                    dashed: *dashed,
                },
                Shape::Fill { rings, tris } => Shape::Fill {
                    rings: rings.iter().map(|r| r.iter().map(|p| f(*p)).collect()).collect(),
                    tris: tris.iter().map(|t| t.map(f)).collect(),
                },
                Shape::Circle { .. } | Shape::Text { .. } => return None,
            };
            let a = if matches!(shape, Shape::Fill { .. }) { 0.35 } else { 0.9 };
            Some(Item {
                id: None,
                color: with_alpha(COL_GHOST, a),
                shape,
            })
        })
        .collect()
}

/// 台本の `gz` 行(画面確認・GUI 台本用)。実際のマウス入力と同じ経路(`App::event`)でギズモを動かす
impl App {
    pub(crate) fn gizmo_script(&mut self, rest: &str) -> Result<(), String> {
        use crate::{Button, Input};
        let w: Vec<&str> = rest.split_whitespace().collect();
        let num = |i: usize| w.get(i).and_then(|s| s.parse::<f64>().ok()).unwrap_or(0.0);
        match w.first().copied() {
            Some("mode") => {
                self.gz.mode = if w.get(1) == Some(&"rotate") {
                    Mode::Rotate
                } else {
                    Mode::Move
                }
            }
            Some("space") => {
                self.gz.space = if w.get(1) == Some(&"local") {
                    Space::Local
                } else {
                    Space::World
                }
            }
            Some("ctrl") => {
                let on = w.get(1) == Some(&"on");
                self.event(Input::Modifiers {
                    shift: false,
                    ctrl: on,
                    alt: false,
                });
            }
            Some("connected") => {
                if !self.select_connected() {
                    return Err("連鎖選択の宣言がありません".into());
                }
            }
            Some("up") => {
                let p = self.mouse.last;
                self.event(Input::Up(Button::Left, p[0], p[1]));
            }
            Some(v @ ("3" | "2")) => {
                self.ensure_plan();
                let name = w.get(1).copied().unwrap_or("");
                let handle = match name {
                    "x" => Handle::Axis(0),
                    "y" => Handle::Axis(1),
                    "z" => Handle::Axis(2),
                    "yz" => Handle::Plane(0),
                    "zx" => Handle::Plane(1),
                    "xy" => Handle::Plane(2),
                    "free" => Handle::Center,
                    "rz" => Handle::Ring(2),
                    _ => return Err(format!("ハンドル名が読めません: {name}")),
                };
                let d = [num(2), num(3), num(4)];
                let (from, to) = self.script_points(v == "3", handle, d)?;
                self.event(Input::Move(from[0], from[1]));
                self.event(Input::Down(Button::Left, from[0], from[1]));
                if self.gz.drag.is_none() {
                    self.event(Input::Up(Button::Left, from[0], from[1]));
                    return Err(format!("ギズモをつかめません: {rest}"));
                }
                // 途中の位置を経由して、実際のドラッグに近づける
                for k in 1..=4 {
                    if k == 4 {
                        self.gz.dry_at = None;
                    }
                    let t = k as f64 / 4.0;
                    self.event(Input::Move(
                        from[0] + (to[0] - from[0]) * t,
                        from[1] + (to[1] - from[1]) * t,
                    ));
                }
                if !w.contains(&"hold") {
                    self.event(Input::Up(Button::Left, to[0], to[1]));
                }
            }
            _ => return Err(format!("gz の形が読めません: {rest}")),
        }
        Ok(())
    }

    /// 台本のドラッグの始点・終点(画面の px)。`d` は移動量(m。回転は 1 つ目が度)
    fn script_points(&self, d3: bool, handle: Handle, d: [f64; 3]) -> Result<([f64; 2], [f64; 2]), String> {
        let pivot = self.pivot().ok_or("選択がありません")?;
        let basis = self.gizmo_basis(pivot);
        let rot = |p: DVec3, deg: f64| {
            let (s, c) = deg.to_radians().sin_cos();
            let (x, y) = (p.x - pivot.x, p.y - pivot.y);
            DVec3::new(pivot.x + x * c - y * s, pivot.y + x * s + y * c, p.z)
        };
        if d3 {
            let r = self.rects().0.ok_or("3D が出ていません")?;
            let cam = self.view.camera;
            let scale = gz::screen_size(&cam, r.h as f64, pivot.into(), SIZE_PX);
            let g = match handle {
                Handle::Axis(i) => pivot + basis.axes[i] * scale * 0.6,
                Handle::Plane(i) => {
                    let q = gz::plane_quad(&basis, i, scale);
                    (q[0] + q[2]) / 2.0
                }
                Handle::Center => pivot,
                Handle::Ring(i) => gz::ring_points(&basis, i, scale, 48)[6],
            };
            let t = match handle {
                Handle::Ring(_) => rot(g, d[0]),
                _ => g + DVec3::from(d),
            };
            let px = |p: DVec3| {
                cam.project(p.into(), r.w as f64, r.h as f64)
                    .map(|q| [q[0] + r.x as f64, q[1] + r.y as f64])
                    .ok_or_else(|| "視点の後ろです".to_string())
            };
            Ok((px(g)?, px(t)?))
        } else {
            let (plane, x) = self.plane2().zip(self.sheet).ok_or_else(|| {
                format!(
                    "平面図が出ていません(sheet_kind={:?} plan={} layout={:?})",
                    self.sheet_kind,
                    self.plan.is_some(),
                    self.layout
                )
            })?;
            let c = x.px(plane.to2(pivot)).map(f64::from);
            let s = gz::shape_2d(c);
            let g = match handle {
                Handle::Axis(0) => [c[0] + 40.0, c[1]],
                Handle::Axis(1) => [c[0], c[1] - 40.0],
                Handle::Ring(_) => s.rot,
                _ => c,
            };
            let gw = x.inverse(g);
            let tw = match handle {
                Handle::Ring(_) => {
                    let p = rot(DVec3::new(gw[0], gw[1], 0.0), d[0]);
                    [p.x, p.y]
                }
                _ => {
                    let m = plane.to2(DVec3::from(d));
                    let o = plane.to2(DVec3::ZERO);
                    [gw[0] + m[0] - o[0], gw[1] + m[1] - o[1]]
                }
            };
            Ok((g, x.px(tw).map(f64::from)))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ドライランの返り値を読む() {
        let v = json!({"moved": [{"id": 3, "delta": [1.0, 2.0, 0.0]}, {"id": 4, "delta": [1.0, 2.0]}], "added": [{"id": 9}], "removed": [7]});
        let d = parse_dry(&v).unwrap();
        assert_eq!(
            d.moved,
            [(ElementId(3), [1.0, 2.0, 0.0]), (ElementId(4), [1.0, 2.0, 0.0])]
        );
        assert_eq!((d.added, d.removed.len()), (1, 1));
        assert!(parse_dry(&json!({"message": "x"})).is_none());
        assert!(parse_dry(&json!({"moved": [{"id": "a"}]})).is_none());
    }

    #[test]
    fn 配管の移動結果は線と継手の位置も読む() {
        let v = json!({"moved": [{"id": 1, "delta": [0.0, 0.0, 1.0], "start": [0, 0, 4], "end": [3, 0, 4]}],
            "added": [{"kind": "pipe", "start": [0, 0, 3], "end": [0, 0, 4]}, {"kind": "elbow", "at": [0, 0, 4]}],
            "removed": [{"id": 7, "kind": "pipe"}]});
        let d = parse_dry(&v).unwrap();
        assert_eq!((d.lines.len(), d.points.len(), d.added), (2, 1, 2));
        assert_eq!((d.line_ids, d.removed), (vec![ElementId(1)], vec![ElementId(7)]));
    }

    #[test]
    fn 断面の座標変換は往復できる() {
        let p = Plane2::Section {
            a: [1.0, 1.0],
            u: [0.0, 1.0],
        };
        let w = DVec3::new(1.0, 4.0, 2.5);
        assert_eq!(p.to2(w), [3.0, 2.5]);
        assert_eq!(p.to_world([3.0, 2.5]), DVec3::new(0.0, 3.0, 2.5));
    }
}
