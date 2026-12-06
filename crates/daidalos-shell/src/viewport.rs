//! 中央の領域: ドキュメントタブ、ビューポート(縦ツール・ナビゲーションキューブ・座標)、ビューバー。

use daidalos_view::{Style, ViewKind};
use daidalos_viewer::{Button, Input, Layout as ViewLayout, SCALE};
use egui::{
    Align, Align2, Color32, Event, FontId, Key, Layout, Panel, Pos2, Rect, RichText, Sense, Shape, Stroke, Ui,
    load::SizedTexture, vec2,
};

use crate::app::{DocTab, Shell, fill};
use crate::theme::Theme;
use crate::viewgeom;

fn key_name(k: Key, ctrl: bool, shift: bool) -> Option<String> {
    let s = format!("{k:?}");
    let base = match s.strip_prefix("Num") {
        Some(d) if d.len() == 1 => d.to_string(),
        _ if k == Key::Escape => "Esc".into(),
        _ if s.len() == 1 => s,
        _ => return None,
    };
    Some(format!(
        "{}{}{base}",
        if ctrl { "Ctrl " } else { "" },
        if shift { "Shift " } else { "" }
    ))
}

fn kind_of(l: ViewLayout) -> ViewKind {
    match l {
        ViewLayout::ThreeD => ViewKind::ThreeD,
        ViewLayout::Plan | ViewLayout::Split => ViewKind::Plan { elevation: 0.0 },
    }
}

impl Shell {
    /// 開いているタブの今の見え方を保存する
    fn save_tab(&mut self) {
        let def = self.app.view.to_def(kind_of(self.app.layout), SCALE as u32);
        let layout = self.app.layout;
        if let Some(t) = self.tabs.get_mut(self.tab) {
            t.def = def;
            t.layout = layout;
        }
    }

    fn switch_tab(&mut self, i: usize) {
        if i == self.tab || i >= self.tabs.len() {
            return;
        }
        self.save_tab();
        self.tab = i;
        let (def, layout) = (self.tabs[i].def.clone(), self.tabs[i].layout);
        self.app.view.apply_def(&def);
        self.app.set_layout(layout);
        self.app.plan = None;
    }

    /// 今のビューを複製して新しいタブで開く
    fn open_tab(&mut self) {
        self.save_tab();
        let t = &self.tabs[self.tab];
        let tab = DocTab {
            name: format!("{} ({})", t.name, self.tabs.len() + 1),
            def: t.def.clone(),
            layout: t.layout,
        };
        self.tabs.push(tab);
        let n = self.tabs.len() - 1;
        self.switch_tab(n);
    }

    pub fn shot_new_tab(&mut self) {
        self.open_tab();
    }

    fn close_tab(&mut self, i: usize) {
        if self.tabs.len() <= 1 || i >= self.tabs.len() {
            return;
        }
        self.tabs.remove(i);
        let to = if self.tab > i || self.tab >= self.tabs.len() {
            self.tab.saturating_sub(1)
        } else {
            self.tab
        };
        self.tab = usize::MAX;
        self.switch_tab(to.min(self.tabs.len() - 1));
        if self.tab == usize::MAX {
            self.tab = 0;
        }
    }

    pub fn center(&mut self, ui: &mut Ui, t: &Theme) {
        self.doc_tabs(ui, t);
        Panel::bottom("viewbar")
            .exact_size(26.0)
            .frame(fill(t.panel2).inner_margin(egui::Margin::symmetric(8, 0)))
            .show(ui, |ui| self.view_bar(ui, t));
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(Color32::BLACK))
            .show(ui, |ui| self.viewport(ui, t));
    }

    fn doc_tabs(&mut self, ui: &mut Ui, t: &Theme) {
        let mut pick = None;
        let mut close = None;
        let mut open = false;
        Panel::top("doctabs")
            .exact_size(26.0)
            .frame(fill(t.panel2))
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    let many = self.tabs.len() > 1;
                    for (i, tab) in self.tabs.iter().enumerate() {
                        let on = i == self.tab;
                        if ui.selectable_label(on, &tab.name).clicked() {
                            pick = Some(i);
                        }
                        if many && ui.small_button("×").on_hover_text("タブを閉じる").clicked() {
                            close = Some(i);
                        }
                    }
                    if ui
                        .small_button("＋")
                        .on_hover_text("今のビューを新しいタブで開く")
                        .clicked()
                    {
                        open = true;
                    }
                });
            });
        if let Some(i) = close {
            self.close_tab(i);
        } else if let Some(i) = pick {
            self.switch_tab(i);
        }
        if open {
            self.open_tab();
        }
    }

    fn view_bar(&mut self, ui: &mut Ui, t: &Theme) {
        let mut cmd: Option<&'static str> = None;
        ui.horizontal_centered(|ui| {
            ui.label(RichText::new(format!("縮尺 1 : {}", SCALE as u32)).small());
            egui::ComboBox::from_id_salt("detail")
                .selected_text(["粗い", "中", "詳細"][self.detail])
                .width(60.0)
                .show_ui(ui, |ui| {
                    for (i, n) in ["粗い", "中", "詳細"].into_iter().enumerate() {
                        ui.selectable_value(&mut self.detail, i, n);
                    }
                });
            egui::ComboBox::from_id_salt("style")
                .selected_text(self.app.view.style.label())
                .width(150.0)
                .show_ui(ui, |ui| {
                    for s in Style::ALL {
                        ui.selectable_value(&mut self.app.view.style, s, s.label());
                    }
                });
            ui.toggle_value(&mut self.sun, "日照")
                .on_hover_text("日照の表示は M10(環境)で入る");
            if ui.button("切り取り").on_hover_text("断面ボックス(S)").clicked() {
                cmd = Some("core.section");
            }
            if ui.button("一時非表示").on_hover_text("選択を隠す").clicked() {
                self.app.view.hide_selection();
                self.app.plan = None;
            }
            if ui.button("表示").on_hover_text("選択だけ表示(I)").clicked() {
                cmd = Some("core.isolate");
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| match self.cursor {
                Some([x, y]) => {
                    ui.label(RichText::new(format!("X {x:8.2}  Y {y:8.2} m")).monospace().size(11.0));
                }
                None => {
                    ui.label(RichText::new("X —  Y —").monospace().size(11.0).color(t.mute.color()));
                }
            });
        });
        if let Some(c) = cmd {
            self.run(c);
        }
    }

    /// egui の入力をビューアの `Input` にして渡す。座標はビューポート左上からの物理ピクセル
    fn viewport(&mut self, ui: &mut Ui, t: &Theme) {
        let (rect, resp) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        let ppp = ui.ctx().pixels_per_point();
        let px = |v: f32| (v * ppp).round().max(1.0) as u32;
        self.ensure_target((px(rect.width()), px(rect.height())));
        let rel = |p: Pos2| ((p.x - rect.min.x) * ppp) as f64;
        let rel_y = |p: Pos2| ((p.y - rect.min.y) * ppp) as f64;

        let keys_ok = !ui.ctx().egui_wants_keyboard_input() && self.palette.is_none();
        let events = ui.ctx().input(|i| i.events.clone());
        let hover = resp.hover_pos();
        for e in events {
            let input = match e {
                Event::PointerMoved(p) if self.dragging || rect.contains(p) => Some(Input::Move(rel(p), rel_y(p))),
                Event::PointerButton {
                    pos,
                    button,
                    pressed,
                    modifiers,
                } => {
                    let b = match button {
                        egui::PointerButton::Primary => Button::Left,
                        egui::PointerButton::Middle => Button::Middle,
                        egui::PointerButton::Secondary => Button::Right,
                        _ => continue,
                    };
                    self.sync_modifiers(modifiers);
                    if pressed && resp.hovered() {
                        self.dragging = true;
                        Some(Input::Down(b, rel(pos), rel_y(pos)))
                    } else if !pressed && self.dragging {
                        self.dragging = false;
                        Some(Input::Up(b, rel(pos), rel_y(pos)))
                    } else {
                        None
                    }
                }
                Event::MouseWheel { unit, delta, .. } => hover.map(|p| {
                    let d = match unit {
                        egui::MouseWheelUnit::Line => delta.y,
                        egui::MouseWheelUnit::Point => delta.y / 40.0,
                        egui::MouseWheelUnit::Page => delta.y * 10.0,
                    };
                    Input::Wheel(rel(p), rel_y(p), d as f64)
                }),
                Event::Key {
                    key,
                    pressed: true,
                    repeat: false,
                    modifiers,
                    ..
                } if keys_ok => {
                    self.sync_modifiers(modifiers);
                    key_name(key, modifiers.ctrl || modifiers.command, modifiers.shift).map(Input::Key)
                }
                _ => None,
            };
            if let Some(i) = input {
                self.app.event(i);
            }
        }

        if let Some(tg) = &self.target {
            self.app.frame(&mut self.r, &tg.view);
            let img = SizedTexture::new(tg.id, rect.size());
            egui::Image::new(img).paint_at(ui, rect);
        }
        self.cursor = hover.and_then(|p| self.world_at(rel(p), rel_y(p)));
        self.vertical_tools(ui, t, rect);
        self.nav_cube(ui, t, rect);
    }

    /// カーソル(物理ピクセル)の指す位置(m)。3D は地面(z = 0)、平面図は縮尺から戻す
    fn world_at(&self, x: f64, y: f64) -> Option<[f64; 2]> {
        let (r3, r2) = self.app.rects();
        let inside = |r: daidalos_render::Rect| {
            (x >= r.x as f64 && x < (r.x + r.w) as f64 && y >= r.y as f64 && y < (r.y + r.h) as f64).then_some(r)
        };
        if let Some(r) = r3.and_then(inside) {
            return viewgeom::ground_point(
                &self.app.view.camera,
                r.w as f64,
                r.h as f64,
                x - r.x as f64,
                y - r.y as f64,
            );
        }
        r2.and_then(inside)?;
        self.app.sheet.map(|s| viewgeom::plan_point(&s, SCALE, x, y))
    }

    /// 右端の縦ツール(全体表示・選択にズーム・ズーム ±)
    fn vertical_tools(&mut self, ui: &mut Ui, t: &Theme, rect: Rect) {
        let mut ev: Vec<Input> = Vec::new();
        let (w, h) = (rect.width() as f64, rect.height() as f64);
        let ppp = ui.ctx().pixels_per_point() as f64;
        let c = (w * ppp / 2.0, h * ppp / 2.0);
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(Rect::from_min_size(
                    rect.right_top() + vec2(-34.0, 90.0),
                    vec2(30.0, 150.0),
                ))
                .layout(Layout::top_down(Align::Center)),
            |ui| {
                ui.visuals_mut().widgets.inactive.weak_bg_fill = t.panel.color().gamma_multiply(0.9);
                let b = |ui: &mut Ui, s: &str, tip: &str| {
                    ui.add_sized([26.0, 26.0], egui::Button::new(s))
                        .on_hover_text(tip)
                        .clicked()
                };
                if b(ui, "全", "全体表示(F)") {
                    ev.push(Input::Key("F".into()));
                }
                if b(ui, "選", "選択にズーム(Z)") {
                    ev.push(Input::Key("Z".into()));
                }
                if b(ui, "＋", "ズームイン") {
                    ev.push(Input::Wheel(c.0, c.1, 1.0));
                }
                if b(ui, "－", "ズームアウト") {
                    ev.push(Input::Wheel(c.0, c.1, -1.0));
                }
                ui.label(RichText::new("パン: 中ボタン").size(9.0).color(Color32::GRAY));
            },
        );
        for e in ev {
            self.app.event(e);
        }
    }

    /// ナビゲーションキューブ。面をクリックするとその向きに切り替える
    fn nav_cube(&mut self, ui: &mut Ui, t: &Theme, rect: Rect) {
        if self.app.rects().0.is_none() {
            return;
        }
        let size = 64.0;
        let origin = rect.right_top() + vec2(-size - 44.0, 12.0);
        let faces = viewgeom::cube_faces(&self.app.view.camera);
        let mut press: Option<&'static str> = None;
        let to = |p: [f64; 2]| origin + vec2(p[0] as f32, p[1] as f32) * size;
        let pointer = ui.input(|i| i.pointer.interact_pos());
        let clicked = ui.input(|i| i.pointer.primary_pressed());
        let painter = ui.painter();
        let home = Rect::from_min_size(origin + vec2(-26.0, 0.0), vec2(22.0, 22.0));
        painter.rect_filled(home, 3.0, t.panel.color().gamma_multiply(0.9));
        painter.text(
            home.center(),
            Align2::CENTER_CENTER,
            "家",
            FontId::proportional(14.0),
            t.ink.color(),
        );
        if clicked && pointer.is_some_and(|p| home.contains(p)) {
            press = Some("9");
        }
        for f in &faces {
            let pts: Vec<Pos2> = f.poly.iter().map(|p| to(*p)).collect();
            let hot = pointer.is_some_and(|p| egui::Rect::from_points(&pts).contains(p));
            let fill = if hot { t.hover } else { t.panel };
            painter.add(Shape::convex_polygon(
                pts.clone(),
                fill.color().gamma_multiply(0.92),
                Stroke::new(1.0, t.line.color()),
            ));
            let center = pts.iter().fold(vec2(0.0, 0.0), |a, p| a + p.to_vec2()) / pts.len() as f32;
            painter.text(
                center.to_pos2(),
                Align2::CENTER_CENTER,
                f.label,
                FontId::proportional(12.0),
                t.ink.color(),
            );
            if hot && clicked {
                press = Some(match f.preset {
                    daidalos_view::Preset::Top => "6",
                    daidalos_view::Preset::Front => "7",
                    daidalos_view::Preset::Right => "8",
                    daidalos_view::Preset::Iso => "9",
                });
            }
        }
        if let Some(k) = press {
            self.app.event(Input::Key(k.into()));
        }
    }

    fn sync_modifiers(&mut self, m: egui::Modifiers) {
        let now = (m.shift, m.ctrl || m.command);
        if now != self.mods {
            self.mods = now;
            self.app.event(Input::Modifiers {
                shift: now.0,
                ctrl: now.1,
            });
        }
    }
}
