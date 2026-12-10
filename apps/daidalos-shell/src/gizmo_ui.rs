//! ビューポート左上のギズモ切替(移動・回転・座標系)と、位置・向きの数値欄。

use daidalos_view::gizmo::{Mode, Space};
use egui::{Rect, Sense, Ui, pos2, vec2};

use crate::app::Shell;
use crate::style::{self as st, R, R_SM};
use crate::theme::Theme;

impl Shell {
    pub(crate) fn gizmo_bar(&mut self, ui: &mut Ui, t: &Theme, rect: Rect) {
        if self.app.view.selection.is_empty() || self.app.rects().0.is_none() && self.app.rects().1.is_none() {
            return;
        }
        let items: [(&str, bool, &str); 3] = [
            ("移動 W", self.app.gz.mode == Mode::Move, "移動ギズモ(W)"),
            ("回転 E", self.app.gz.mode == Mode::Rotate, "回転ギズモ(E)"),
            (
                if self.app.gz.space == Space::World {
                    "ワールド"
                } else {
                    "ローカル"
                },
                false,
                "ワールド / ローカル座標の切替(L)",
            ),
        ];
        let widths = [64.0, 64.0, 70.0];
        let bar = Rect::from_min_size(rect.min + vec2(8.0, 8.0), vec2(widths.iter().sum::<f32>() + 4.0, 26.0));
        let p = ui.painter().clone();
        p.rect_filled(bar.translate(vec2(0.0, 1.0)).expand(1.0), R, t.shadow());
        st::frame(&p, bar, R, t.panel.color().gamma_multiply(0.94), Some(t.line.color()));
        let mut x = bar.left() + 2.0;
        let mut click = None;
        for (i, ((label, on, tip), w)) in items.into_iter().zip(widths).enumerate() {
            let b = Rect::from_min_size(pos2(x, bar.top() + 2.0), vec2(w, 22.0));
            let r = ui
                .interact(b, ui.scope_id().with(("gz", i)), Sense::click())
                .on_hover_text(tip);
            if on {
                p.rect_filled(b, R_SM, t.cur_row());
            } else if r.hovered() {
                p.rect_filled(b, R_SM, t.hover.color());
            }
            crate::style::text(
                &p,
                b.center(),
                egui::Align2::CENTER_CENTER,
                label,
                crate::style::body(st::F_SM),
                if on { t.accent.color() } else { t.ink.color() },
            );
            if r.clicked() {
                click = Some(i);
            }
            x += w;
        }
        match click {
            Some(0) => self.app.gz.mode = Mode::Move,
            Some(1) => self.app.gz.mode = Mode::Rotate,
            Some(2) => {
                self.app.gz.space = if self.app.gz.space == Space::World {
                    Space::Local
                } else {
                    Space::World
                }
            }
            _ => {}
        }
    }

    /// インスペクタの「位置・向き」: 位置 X/Y/Z(m)と向き Rx/Ry/Rz(度)。Enter かフォーカスを外すと `core.place` が 1 Tx で走る。
    /// Rx・Ry は Transform が持たないので表示だけ(0)
    pub(crate) fn place_editor(&mut self, ui: &mut Ui, t: &Theme) {
        use daidalos_core::components::Transform;
        let ids = crate::inspector::narrowed(&self.app.doc, &self.app.view.selection, self.kind_filter.as_deref());
        let ok = !ids.is_empty()
            && ids.iter().all(|i| {
                self.app.doc.get::<Transform>(*i).is_some()
                    || self.app.doc.component_names(*i).iter().any(|c| c == "Part")
            });
        if !ok {
            return;
        }
        crate::panels::pcat(ui, t, "位置・向き", "core");
        let tr = |i: &daidalos_core::ElementId| self.app.doc.get::<Transform>(*i).copied().unwrap_or_default();
        let vals = |f: &dyn Fn(Transform) -> f64| -> Option<f64> {
            let first = f(tr(&ids[0]));
            ids.iter().all(|i| (f(tr(i)) - first).abs() < 1e-9).then_some(first)
        };
        let rows: [(&str, &str, Option<f64>, bool); 6] = [
            ("X (m)", "x", vals(&|t| t.translation[0]), true),
            ("Y (m)", "y", vals(&|t| t.translation[1]), true),
            ("Z (m)", "z", vals(&|t| t.translation[2]), true),
            ("Rx (度)", "rx", Some(0.0), false),
            ("Ry (度)", "ry", Some(0.0), false),
            ("Rz (度)", "rz", vals(&|t| t.rotation_z.to_degrees()), true),
        ];
        let mut apply = None;
        for (label, key, v, editable) in rows {
            let cell = crate::panels::prow(ui, t, label, false);
            let cur = v.map_or(String::new(), |v| format!("{v:.3}"));
            if !editable {
                crate::style::text(
                    ui.painter(),
                    pos2(cell.left() + 8.0, cell.center().y),
                    egui::Align2::LEFT_CENTER,
                    &format!("{cur}(未対応)"),
                    crate::style::body(st::F_SM),
                    t.mute.color(),
                );
                continue;
            }
            let k = format!("place.{key}");
            let mut buf = self.gen_edits.get(&k).cloned().unwrap_or_else(|| cur.clone());
            let mut cui = ui.new_child(egui::UiBuilder::new().max_rect(cell.shrink2(vec2(4.0, 1.0))));
            let r = cui.add(
                egui::TextEdit::singleline(&mut buf)
                    .desired_width(cell.width() - 8.0)
                    .hint_text(if v.is_none() { "<複数>" } else { "" }),
            );
            if r.has_focus() {
                self.gen_edits.insert(k, buf.clone());
            } else {
                self.gen_edits.remove(&k);
            }
            if r.lost_focus()
                && let Ok(n) = buf.trim().parse::<f64>()
                && buf != cur
            {
                apply = Some((key, n));
            }
        }
        if let Some((k, n)) = apply {
            self.run_args("core.place", serde_json::json!({ k: n }));
            self.gen_edits.clear();
        }
    }
}
