//! 動的な断面の UI: 3D の切断線とグリップ(ドラッグ)、矢印キー、プロパティ欄。

use daidalos_arch::cutview;
use daidalos_viewer::livecut::CutMode;
use daidalos_viewer::{Button, Input};
use egui::{Stroke, Ui, pos2};

use crate::app::Shell;
use crate::theme::Theme;

/// ドラッグ中のグリップ
#[derive(Clone, Copy, PartialEq)]
pub enum Grip {
    /// 切断位置(法線方向 / 水平断面は高さ)
    Move,
    /// 奥行き
    Depth,
}

#[derive(Default)]
pub struct CutUi {
    drag: Option<(Grip, [f64; 2])>,
}

/// 軸の向き `dir` に `dpx`(画面 px)動かしたときの移動量(m)
fn along(cam: &daidalos_view::Camera, at: [f64; 3], dir: [f64; 3], w: f64, h: f64, dpx: [f64; 2]) -> f64 {
    let q = [at[0] + dir[0], at[1] + dir[1], at[2] + dir[2]];
    let (Some(a), Some(b)) = (cam.project(at, w, h), cam.project(q, w, h)) else {
        return 0.0;
    };
    let d = [b[0] - a[0], b[1] - a[1]];
    let n = d[0] * d[0] + d[1] * d[1];
    if n < 1e-9 {
        0.0
    } else {
        (dpx[0] * d[0] + dpx[1] * d[1]) / n
    }
}

impl Shell {
    /// グリップの 3D 位置: (種類, 位置, 動かす向き)
    fn cut_grips(&self) -> Vec<(Grip, [f64; 3], [f64; 3])> {
        let b = self.app.scene_bounds();
        let zc = (b.min[2] + b.max[2]) / 2.0;
        let ext = self.app.cut_ext();
        match self.app.cut_mode() {
            Some(CutMode::Vertical(a, e)) => {
                let (o, end, n) = self.app.cut_overlay_geom().unwrap_or((a, e, [0.0, 1.0]));
                let m = [(o[0] + end[0]) / 2.0, (o[1] + end[1]) / 2.0];
                let dir = [n[0], n[1], 0.0];
                vec![
                    (Grip::Move, [m[0], m[1], zc], dir),
                    (Grip::Depth, [m[0] + n[0] * ext.depth, m[1] + n[1] * ext.depth, zc], dir),
                ]
            }
            Some(CutMode::Horizontal(z)) => {
                let c = [(b.min[0] + b.max[0]) / 2.0, (b.min[1] + b.max[1]) / 2.0];
                vec![(Grip::Move, [c[0], c[1], z], [0.0, 0.0, 1.0])]
            }
            None => vec![],
        }
    }

    /// 3D のグリップのドラッグ。処理したら真(ビューの回転などへ渡さない)
    pub fn cut_event(&mut self, i: &Input) -> bool {
        let Some(r) = self.app.rects().0 else { return false };
        if self.app.cut_mode().is_none() {
            return false;
        }
        match *i {
            Input::Down(Button::Left, x, y) if self.app.tool.is_none() => {
                let cam = self.app.view.camera;
                let hit = self.cut_grips().into_iter().find(|(_, p, _)| {
                    cam.project(*p, r.w as f64, r.h as f64)
                        .is_some_and(|s| (s[0] + r.x as f64 - x).hypot(s[1] + r.y as f64 - y) < 12.0)
                });
                self.cut.drag = hit.map(|(g, ..)| (g, [x, y]));
                self.cut.drag.is_some()
            }
            Input::Move(x, y) => {
                let Some((g, last)) = self.cut.drag else {
                    return false;
                };
                let grip = self.cut_grips().into_iter().find(|c| c.0 == g);
                if let Some((_, at, dir)) = grip {
                    let d = along(
                        &self.app.view.camera,
                        at,
                        dir,
                        r.w as f64,
                        r.h as f64,
                        [x - last[0], y - last[1]],
                    );
                    match g {
                        Grip::Move => self.app.cut_move(d, true),
                        Grip::Depth => {
                            let mut e = self.app.cut_ext();
                            e.depth = (e.depth + d).max(0.1);
                            self.app.view.ext.cut = Some(e);
                            self.app.cut_drag = true;
                            self.app.cut_apply();
                        }
                    }
                }
                self.cut.drag = Some((g, [x, y]));
                true
            }
            Input::Up(Button::Left, ..) if self.cut.drag.is_some() => {
                self.cut.drag = None;
                self.app.cut_commit();
                true
            }
            _ => false,
        }
    }

    /// 矢印キー(← →)で切断位置を動かす。Shift で 1 m、Alt で 1 cm、何もなしで 10 cm
    pub fn cut_keys(&mut self, ui: &Ui, keys_ok: bool) {
        if !keys_ok || self.app.tool.is_some() || self.app.cut_mode().is_none() {
            return;
        }
        let step = ui.input(|i| {
            if i.modifiers.shift {
                1.0
            } else if i.modifiers.alt {
                0.01
            } else {
                0.1
            }
        });
        let mut d = 0.0;
        ui.input_mut(|i| {
            for (k, s) in [(egui::Key::ArrowRight, 1.0), (egui::Key::ArrowLeft, -1.0)] {
                while i.consume_key(egui::Modifiers::NONE, k)
                    || i.consume_key(egui::Modifiers::SHIFT, k)
                    || i.consume_key(egui::Modifiers::ALT, k)
                {
                    d += s * step;
                }
            }
        });
        if d != 0.0 {
            self.app.cut_move(d, false);
            self.app.cut_commit();
        }
    }

    /// 3D に重ねる切断線・見る向きの矢印・グリップ
    pub fn cut_overlay(&self, ui: &Ui, rect: egui::Rect) {
        let (Some(mode), Some(r)) = (self.app.cut_mode(), self.app.rects().0) else {
            return;
        };
        let ppp = ui.ctx().pixels_per_point();
        let cam = &self.app.view.camera;
        let q = |p: [f64; 3]| {
            let s = cam.project(p, r.w as f64, r.h as f64)?;
            Some(pos2(
                rect.min.x + (s[0] as f32 + r.x) / ppp,
                rect.min.y + (s[1] as f32 + r.y) / ppp,
            ))
        };
        let b = self.app.scene_bounds();
        let col = egui::Color32::from_rgb(230, 70, 60);
        let p = ui.painter();
        let line = |a: [f64; 3], c: [f64; 3]| {
            if let (Some(s), Some(e)) = (q(a), q(c)) {
                p.line_segment([s, e], Stroke::new(2.0, col));
            }
        };
        match mode {
            CutMode::Vertical(..) => {
                if let Some((o, end, n)) = self.app.cut_overlay_geom() {
                    let d = self.app.cut_ext().depth;
                    let (z0, z1) = (b.min[2], b.max[2]);
                    // 切断面の枠(鉛直の四角)と、見る側の奥行きの底辺
                    for (a, c) in [
                        ([o[0], o[1], z0], [end[0], end[1], z0]),
                        ([end[0], end[1], z0], [end[0], end[1], z1]),
                        ([end[0], end[1], z1], [o[0], o[1], z1]),
                        ([o[0], o[1], z1], [o[0], o[1], z0]),
                        ([o[0], o[1], z0], [o[0] + n[0] * d, o[1] + n[1] * d, z0]),
                        ([end[0], end[1], z0], [end[0] + n[0] * d, end[1] + n[1] * d, z0]),
                    ] {
                        line(a, c);
                    }
                    // 見る向きの矢印(切断線の中央から奥行きの端まで)と、A・A' の記号
                    let zc = (z0 + z1) / 2.0;
                    let m = [(o[0] + end[0]) / 2.0, (o[1] + end[1]) / 2.0];
                    let tip = [m[0] + n[0] * d, m[1] + n[1] * d];
                    line([m[0], m[1], zc], [tip[0], tip[1], zc]);
                    for s in [-1.0, 1.0] {
                        let back = [
                            tip[0] - n[0] * 0.3 * d.min(2.0) + s * -n[1] * 0.15 * d.min(2.0),
                            tip[1] - n[1] * 0.3 * d.min(2.0) + s * n[0] * 0.15 * d.min(2.0),
                        ];
                        line([tip[0], tip[1], zc], [back[0], back[1], zc]);
                    }
                    for (pt, name) in [(o, "A"), (end, "A'")] {
                        if let Some(s) = q([pt[0], pt[1], z1]) {
                            p.circle(s, 9.0, egui::Color32::WHITE, Stroke::new(1.5, col));
                            p.text(
                                s,
                                egui::Align2::CENTER_CENTER,
                                name,
                                egui::FontId::proportional(11.0),
                                col,
                            );
                        }
                    }
                }
            }
            CutMode::Horizontal(z) => {
                let c = [
                    [b.min[0], b.min[1], z],
                    [b.max[0], b.min[1], z],
                    [b.max[0], b.max[1], z],
                    [b.min[0], b.max[1], z],
                ];
                for i in 0..4 {
                    line(c[i], c[(i + 1) % 4]);
                }
            }
        }
        for (g, at, _) in self.cut_grips() {
            if let Some(s) = q(at) {
                let on = self.cut.drag.is_some_and(|d| d.0 == g);
                let r = if on { 7.5 } else { 6.0 };
                let rc = egui::Rect::from_center_size(s, egui::vec2(2.0 * r, 2.0 * r));
                if g == Grip::Move {
                    p.rect(
                        rc,
                        1.5,
                        col,
                        Stroke::new(1.5, egui::Color32::WHITE),
                        egui::StrokeKind::Inside,
                    );
                } else {
                    p.circle(
                        s,
                        r,
                        egui::Color32::from_rgb(255, 170, 40),
                        Stroke::new(1.5, egui::Color32::WHITE),
                    );
                }
            }
        }
    }

    /// プロパティ欄の「断面」(切断の種類・位置・奥行き・向き・保存・書き出し)
    pub fn cut_properties(&mut self, ui: &mut Ui, t: &Theme) {
        let Some(mode) = self.app.cut_mode() else { return };
        let mut ext = self.app.cut_ext();
        let b = self.app.scene_bounds();
        let (mut commit, mut live) = (false, false);
        let _ = &mut live;
        let mut act: Option<&str> = None;
        let mut start: Option<CutMode> = None;
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.add_space(6.0);
                ui.label(egui::RichText::new("断面").strong().color(t.ink.color()));
                let v = self.app.live_view.is_some();
                ui.label(egui::RichText::new(if v { "(保存済みのビュー)" } else { "(未保存)" }).color(t.mute.color()));
            });
            ui.horizontal(|ui| {
                ui.add_space(6.0);
                let h = matches!(mode, CutMode::Horizontal(_));
                if ui.selectable_label(!h, "鉛直断面").clicked() && h {
                    let c = [(b.min[0] + b.max[0]) / 2.0, (b.min[1] + b.max[1]) / 2.0];
                    start = Some(CutMode::Vertical([c[0], b.min[1]], [c[0], b.max[1]]));
                }
                if ui.selectable_label(h, "水平断面").clicked() && !h {
                    start = Some(CutMode::Horizontal((b.min[2] + b.max[2]) / 2.0));
                }
            });
            egui::Grid::new("cutprops")
                .num_columns(2)
                .spacing([8.0, 4.0])
                .min_col_width(96.0)
                .show(ui, |ui| {
                    match mode {
                        CutMode::Vertical(a, e) => {
                            let (_, _, n, _) = cutview::frame(a, e, false);
                            let pos = a[0] * n[0] + a[1] * n[1];
                            let mut v = pos;
                            ui.label("　切断位置");
                            let r = ui.add(egui::DragValue::new(&mut v).speed(0.05).suffix(" m"));
                            if v != pos {
                                self.app.cut_move(v - pos, r.dragged());
                                live = true;
                            }
                            commit |= r.drag_stopped() || (r.lost_focus() && v != pos);
                            ui.end_row();
                            let mut p = [a[0], a[1], e[0], e[1]];
                            for (k, l) in ["　始点 X", "　始点 Y", "　終点 X", "　終点 Y"].into_iter().enumerate()
                            {
                                ui.label(l);
                                let r = ui.add(egui::DragValue::new(&mut p[k]).speed(0.05).suffix(" m"));
                                commit |= r.drag_stopped() || r.lost_focus();
                                ui.end_row();
                            }
                            if p != [a[0], a[1], e[0], e[1]] {
                                start = Some(CutMode::Vertical([p[0], p[1]], [p[2], p[3]]));
                            }
                            ui.label("　奥行き");
                            let r = ui.add(
                                egui::DragValue::new(&mut ext.depth)
                                    .speed(0.1)
                                    .range(0.1..=1000.0)
                                    .suffix(" m"),
                            );
                            live |= r.changed();
                            commit |= r.drag_stopped() || r.lost_focus();
                            ui.end_row();
                        }
                        CutMode::Horizontal(z) => {
                            let mut v = z;
                            ui.label("　高さ");
                            let r = ui.add(egui::Slider::new(&mut v, b.min[2] - 1.0..=b.max[2] + 1.0).suffix(" m"));
                            if v != z {
                                self.app.cut_move(v - z, r.dragged());
                                live = true;
                            }
                            commit |= r.drag_stopped() || r.lost_focus();
                            ui.end_row();
                        }
                    }
                    ui.label("　向き");
                    live |= ui
                        .checkbox(
                            &mut ext.flip,
                            if matches!(mode, CutMode::Horizontal(_)) {
                                "下から見る"
                            } else {
                                "反転"
                            },
                        )
                        .changed();
                    commit |= live;
                    ui.end_row();
                });
            ui.horizontal_wrapped(|ui| {
                ui.add_space(6.0);
                for (id, label) in [
                    ("save", "ビューとして保存"),
                    ("dxf", "DXF"),
                    ("pdf", "PDF"),
                    ("svg", "SVG"),
                    ("off", "断面を外す"),
                ] {
                    if ui.button(label).clicked() {
                        act = Some(id);
                    }
                }
            });
            ui.label(
                egui::RichText::new("　← → キーで 10 cm(Shift 1 m・Alt 1 cm)、3D のグリップをドラッグでも動かせます")
                    .small()
                    .color(t.mute.color()),
            );
            ui.add_space(6.0);
        });
        if let Some(m) = start {
            self.app.cut_start(m, ext);
            commit = true;
        }
        if ext != self.app.cut_ext() {
            self.app.view.ext.cut = Some(ext);
            self.app.cut_apply();
        }
        if commit {
            self.app.cut_commit();
        }
        match act {
            Some("save") => self.app.cut_save(),
            Some("off") => self.run_args("core.cut", serde_json::json!({"off": true})),
            Some(f) => {
                let dir = daidalos_io::commands::export_dir();
                let path = dir.join(format!("断面図.{f}"));
                self.run_args("core.cut", serde_json::json!({"export": path.to_string_lossy()}));
            }
            None => {}
        }
    }
}
