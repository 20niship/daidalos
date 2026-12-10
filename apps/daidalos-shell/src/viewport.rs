//! 中央の領域: ドキュメントタブ、ビューポート(縦ツール・ナビゲーションキューブ・座標)、ビューバー。

use daidalos_view::{Style, ViewKind};
use daidalos_viewer::{Button, Input, SCALE};
use egui::{Align2, Event, Key, Pos2, Rect, Sense, Shape, Stroke, Ui, load::SizedTexture, pos2, vec2};

use crate::app::{DocTab, Shell};
use crate::icons;
use crate::style::{self as st, R, R_SM, body, mono, text, text_w};
use crate::theme::Theme;
use crate::viewgeom;

fn key_name(k: Key, ctrl: bool, shift: bool) -> Option<String> {
    let s = format!("{k:?}");
    let base = match s.strip_prefix("Num") {
        Some(d) if d.len() == 1 => d.to_string(),
        _ if k == Key::Escape => "Esc".into(),
        _ if k == Key::F3 => "F3".into(),
        _ if k == Key::F8 => "F8".into(),
        _ if k == Key::F10 => "F10".into(),
        _ if k == Key::Delete => "Delete".into(),
        _ if k == Key::Backspace => "Backspace".into(),
        _ if k == Key::Tab => "Tab".into(),
        _ if k == Key::Period => ".".into(),
        _ if k == Key::Minus => "-".into(),
        _ if k == Key::Enter => "Enter".into(),
        _ if k == Key::Space => "Space".into(),
        _ if s.len() == 1 => s,
        _ => return None,
    };
    Some(format!(
        "{}{}{base}",
        if ctrl { "Ctrl " } else { "" },
        if shift { "Shift " } else { "" }
    ))
}

impl Shell {
    /// 開いているタブの今の見え方を保存する
    pub(crate) fn save_tab(&mut self) {
        let layout = self.app.layout;
        let plan_level = self.app.plan_level;
        if let Some(t) = self.tabs.get_mut(self.tab) {
            let kind = match self.app.section_cut {
                Some((a, b)) if matches!(t.def.kind, ViewKind::Section { .. }) => ViewKind::Section { a, b },
                _ => crate::views_ui::kind_for(&t.def.kind, layout, plan_level),
            };
            let def = self.app.view.to_def(kind, SCALE as u32);
            t.def = def;
            t.layout = layout;
        }
    }

    pub(crate) fn switch_tab(&mut self, i: usize) {
        if i == self.tab || i >= self.tabs.len() {
            return;
        }
        self.save_tab();
        self.tab = i;
        let (def, layout) = (self.tabs[i].def.clone(), self.tabs[i].layout);
        self.app.view.apply_def(&def);
        self.app.set_layout(layout);
        if let Some(e) = def.kind.elevation() {
            self.app.plan_level = e;
        }
        self.app.section_cut = match def.kind {
            ViewKind::Section { a, b } => Some((a, b)),
            _ => None,
        };
        if self.app.section_cut.is_some() {
            self.app.cut_resume(self.tabs[i].vid);
        }
        self.app.plan = None;
        if self.app.custom_sheet.take().is_some() || self.tabs[i].sheet.is_some() {
            self.app.sheet = None;
        }
        if let Some(s) = self.tabs[i].sheet {
            self.refresh_sheet(s);
        }
    }

    /// 今のビューを複製して新しいタブで開く
    fn open_tab(&mut self) {
        self.save_tab();
        let t = &self.tabs[self.tab];
        let tab = DocTab {
            name: format!("{} ({})", t.name, self.tabs.len() + 1),
            def: t.def.clone(),
            layout: t.layout,
            vid: None,
            sheet: None,
        };
        self.tabs.push(tab);
        let n = self.tabs.len() - 1;
        self.switch_tab(n);
    }

    pub fn shot_new_tab(&mut self) {
        self.open_tab();
    }

    pub(crate) fn close_tab(&mut self, i: usize) {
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
        st::dock(ui, t, |ui| {
            self.doc_tabs(ui, t);
            let full = ui.available_rect_before_wrap();
            let bar = Rect::from_min_max(pos2(full.left(), full.bottom() - st::H_HEAD), full.max);
            let vp = Rect::from_min_max(full.min, pos2(full.right(), bar.top()));
            self.diff.vp = vp;
            let mut vui = ui.new_child(egui::UiBuilder::new().max_rect(vp));
            vui.set_clip_rect(vp);
            if self.ws_id == "qto" {
                self.qto_center(&mut vui, t);
            } else {
                self.viewport(&mut vui, t);
            }
            self.view_bar(ui, t, bar);
        });
    }

    fn doc_tabs(&mut self, ui: &mut Ui, t: &Theme) {
        let mut pick = None;
        let mut close = None;
        let mut close_others = None;
        let mut dup = None;
        let mut open = false;
        let (r, _) = st::row(ui, st::H_TAB, Sense::hover());
        let p = ui.painter().clone();
        p.rect_filled(r, 0.0, t.panel2.color());
        st::hline(&p, r, r.bottom() - 0.5, t.line.color());
        let mut x = r.left();
        let f = body(st::F_BODY);
        for (i, tab) in self.tabs.iter().enumerate() {
            let on = i == self.tab;
            let w = 10.0 + text_w(&p, &tab.name, f.clone()) + 8.0 + 11.0 + 10.0;
            let tr = Rect::from_min_size(pos2(x, r.top()), vec2(w, r.height() - 1.0));
            if on {
                p.rect_filled(tr, 0.0, t.plan.color());
                st::top_bar(&p, tr, t.accent.color());
            }
            let resp = ui.interact(tr, ui.scope_id().with(("doctab", i)), Sense::click());
            resp.context_menu(|ui| {
                if ui.button("閉じる").clicked() {
                    close = Some(i);
                    ui.close();
                }
                if ui.button("他のタブをすべて閉じる").clicked() {
                    close_others = Some(i);
                    ui.close();
                }
                if ui.button("複製").clicked() {
                    dup = Some(i);
                    ui.close();
                }
            });
            let cy = tr.center().y + 1.0;
            text(
                &p,
                pos2(tr.left() + 10.0, cy),
                Align2::LEFT_CENTER,
                &tab.name,
                f.clone(),
                if on { t.ink.color() } else { t.mute.color() },
            );
            let xr = Rect::from_center_size(pos2(tr.right() - 15.5, cy), vec2(16.0, 16.0));
            let cresp = ui
                .interact(xr, ui.scope_id().with(("docclose", i)), Sense::click())
                .on_hover_text("タブを閉じる");
            if cresp.hovered() {
                p.rect_filled(xr, R_SM, t.line2.color());
            }
            icons::draw(&p, "close", xr.center(), 11.0, t.mute.color());
            if cresp.clicked() && self.tabs.len() > 1 {
                close = Some(i);
            } else if resp.clicked() {
                pick = Some(i);
            }
            x += w;
            st::vline(&p, x - 0.5, tr, t.line.color());
        }
        let pr = Rect::from_min_size(pos2(x, r.top()), vec2(26.0, r.height() - 1.0));
        let resp = ui
            .interact(pr, ui.scope_id().with("doctab-new"), Sense::click())
            .on_hover_text("今のビューを新しいタブで開く");
        if resp.hovered() {
            p.rect_filled(pr, 0.0, t.hover.color());
        }
        icons::draw(&p, "plus", pr.center(), 13.0, t.mute.color());
        open |= resp.clicked();
        if let Some(i) = close_others {
            self.switch_tab(i);
            let keep = self.tab;
            let mut j = self.tabs.len();
            while j > 0 {
                j -= 1;
                if j != keep && self.tabs.len() > 1 {
                    self.close_tab(j);
                }
            }
        } else if let Some(i) = dup {
            self.switch_tab(i);
            open = true;
        } else if let Some(i) = close {
            self.close_tab(i);
        } else if let Some(i) = pick {
            self.switch_tab(i);
        }
        if open {
            self.open_tab();
        }
    }

    /// `.vcb`: 24px のビューバー。縮尺・詳細度・表示スタイル・日照・断面・一時非表示・座標
    fn view_bar(&mut self, ui: &mut Ui, t: &Theme, bar: Rect) {
        let mut cmd: Option<&'static str> = None;
        let mut redo = false;
        let p = ui.painter().clone();
        p.rect_filled(bar, 0.0, t.panel2.color());
        st::hline(&p, bar, bar.top() + 0.5, t.line.color());
        let scale = format!("縮尺 1 : {}", self.app.view.ext.scale.unwrap_or(SCALE as u32));
        let sw = text_w(&p, &scale, body(st::F_SM));
        text(
            &p,
            pos2(bar.left() + 6.0, bar.center().y),
            Align2::LEFT_CENTER,
            &scale,
            body(st::F_SM),
            t.ink.color(),
        );
        st::vline(
            &p,
            bar.left() + 6.0 + sw + 8.0,
            Rect::from_center_size(pos2(bar.left() + 6.0 + sw + 8.0, bar.center().y), vec2(1.0, 20.0)),
            t.line.color(),
        );
        let inner = Rect::from_min_max(
            pos2(bar.left() + sw + 26.0, bar.top() + 1.0),
            pos2(bar.right() - 150.0, bar.bottom() - 1.0),
        );
        let mut cui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(inner)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        cui.spacing_mut().item_spacing = vec2(2.0, 0.0);
        cui.spacing_mut().interact_size.y = 20.0;
        cui.spacing_mut().button_padding = vec2(6.0, 0.0);
        let (dr, _) = cui.allocate_exact_size(vec2(56.0, 20.0), Sense::hover());
        st::dropdown(&mut cui, t, "detail", dr, self.app.view.ext.detail.label(), |ui| {
            for d in daidalos_view::Detail::ALL {
                if st::menu_item(ui, t, d.label(), self.app.view.ext.detail == d) {
                    self.app.view.ext.detail = d;
                    redo = true;
                    egui::Popup::close_all(ui.ctx());
                }
            }
        });
        let (sr, _) = cui.allocate_exact_size(vec2(124.0, 20.0), Sense::hover());
        st::dropdown(&mut cui, t, "style", sr, self.app.view.style.label(), |ui| {
            for s in Style::ALL {
                if st::menu_item(ui, t, s.label(), self.app.view.style == s) {
                    self.app.view.style = s;
                    egui::Popup::close_all(ui.ctx());
                }
            }
        });
        let (shadow, path) = {
            let r = &self.app.view.ext.render;
            (r.shadow, r.sunpath)
        };
        if flat(&mut cui, t, "影", shadow)
            .on_hover_text("影の表示(太陽の向きで照らし、地面に影の輪郭)")
            .clicked()
        {
            self.app.view.ext.render.shadow = !shadow;
        }
        if flat(&mut cui, t, "サンパス", path)
            .on_hover_text("サンパスの表示")
            .clicked()
        {
            self.app.view.ext.render.sunpath = !path;
        }
        if flat(&mut cui, t, "日照", self.ru.sun)
            .on_hover_text("Sun Settings(日照設定)")
            .clicked()
        {
            self.ru.sun = !self.ru.sun;
        }
        if flat(&mut cui, t, "レンダー", self.ru.panel)
            .on_hover_text("レンダーパネル(品質・解像度・照明・背景・露出)")
            .clicked()
        {
            self.ru.panel = !self.ru.panel;
        }
        if flat(&mut cui, t, "結果色", self.ru.cmap)
            .on_hover_text("結果のカラーマップ(パレット・範囲)")
            .clicked()
        {
            self.ru.cmap = !self.ru.cmap;
        }
        if flat(&mut cui, t, "切り取り", false)
            .on_hover_text("断面ボックス(S)")
            .clicked()
        {
            cmd = Some("core.section");
        }
        if flat(&mut cui, t, "断面線", self.app.cut_mode().is_some())
            .on_hover_text("断面線を引く(3D・平面図で 2 点をクリック。3D と 2D の断面図を並べて表示)")
            .clicked()
        {
            cmd = Some("arch.sectionview");
        }
        if flat(&mut cui, t, "一時非表示", false)
            .on_hover_text("選択を隠す")
            .clicked()
        {
            self.app.view.hide_selection();
            self.app.plan = None;
        }
        if flat(&mut cui, t, "表示", false)
            .on_hover_text("選択だけ表示(I)")
            .clicked()
        {
            cmd = Some("core.isolate");
        }
        let xy = match self.cursor {
            Some([x, y]) => format!("X {x:8.2}  Y {y:8.2}  m"),
            None => "X —  Y —".to_string(),
        };
        text(
            &p,
            pos2(bar.right() - 8.0, bar.center().y),
            Align2::RIGHT_CENTER,
            xy,
            mono(st::F_SM),
            t.mute.color(),
        );
        if let Some(c) = cmd {
            self.run(c);
        }
        if redo {
            self.persist_view();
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
        self.cut_keys(ui, keys_ok);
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
                if matches!(&i, Input::Key(k) if matches!(k.as_str(), "Enter" | "Space")) && self.app.tool.is_none() {
                    self.repeat_last();
                    continue;
                }
                if self.cut_event(&i) || self.section_event(&i) {
                    continue;
                }
                if let Input::Down(Button::Left, x, y) = i
                    && self.iss.measure
                    && let Some(w) = self.world_at(x, y)
                {
                    self.measure_click(w);
                    continue;
                }
                self.app.event(i);
            }
        }

        self.app.palette = t.drawing_palette();
        self.app.palette.min_text_px = 10.0 * ui.ctx().pixels_per_point();
        if let Some(tg) = &self.target {
            crate::app::prof("viewer_frame", || self.app.frame(&mut self.r, &tg.view));
            let img = SizedTexture::new(tg.id, rect.size());
            egui::Image::new(img).paint_at(ui, rect);
        }
        if let (Some(r3), _) = self.app.rects() {
            let r3 = Rect::from_min_size(
                pos2(rect.min.x + r3.x / ppp, rect.min.y + r3.y / ppp),
                egui::vec2(r3.w / ppp, r3.h / ppp),
            );
            self.crop_frame(ui.painter(), r3);
        }
        if let Some((a, b)) = self.app.marquee {
            let q = |p: [f64; 2]| pos2(rect.min.x + (p[0] as f32) / ppp, rect.min.y + (p[1] as f32) / ppp);
            let r = Rect::from_two_pos(q(a), q(b));
            let crossing = b[0] < a[0];
            let col = if crossing {
                egui::Color32::from_rgb(60, 180, 90)
            } else {
                egui::Color32::from_rgb(70, 130, 220)
            };
            let p = ui.painter();
            p.rect_filled(r, 0.0, col.gamma_multiply(0.15));
            p.rect_stroke(r, 0.0, Stroke::new(1.2, col), egui::StrokeKind::Inside);
        }
        self.cursor = hover.and_then(|p| self.world_at(rel(p), rel_y(p)));
        // 右クリックメニュー: 作図中は確定・取消、それ以外は選択に応じた「修正」のコマンド
        let mut picked: Option<String> = None;
        let mut key: Option<&str> = None;
        let mut connected = false;
        let can_conn = self.app.can_select_connected();
        let tool = self.app.tool.is_some();
        resp.context_menu(|ui| {
            if tool {
                if ui.button("確定(Enter)").clicked() {
                    key = Some("Enter");
                }
                if ui.button("取消(Esc)").clicked() {
                    key = Some("Esc");
                }
            } else {
                for (id, title, ok) in context_items(&self.rb) {
                    if ui.add_enabled(ok, egui::Button::new(title)).clicked() {
                        picked = Some(id);
                    }
                }
                ui.separator();
                if can_conn && ui.button("つながっているものを選択").clicked() {
                    connected = true;
                    ui.close();
                }
                if ui.button("同じ種類をすべて選択").clicked() {
                    picked = Some("core.select.same".into());
                }
                for (k, label) in [
                    ("H", "選択を隠す(H)"),
                    ("I", "選択だけを表示(I)"),
                    ("U", "隠したものを戻す(U)"),
                ] {
                    if ui.button(label).clicked() {
                        key = Some(k);
                    }
                }
            }
            if picked.is_some() || key.is_some() {
                ui.close();
            }
        });
        if connected {
            self.app.select_connected();
        }
        if let Some(k) = key {
            self.app.event(Input::Key(k.into()));
        }
        if let Some(id) = picked {
            self.run(&id);
        }
        self.cube_enforce();
        self.section_overlay(ui, rect);
        self.cut_overlay(ui, rect);
        self.measure_overlay(ui, rect);
        self.vertical_tools(ui, t, rect);
        self.gizmo_bar(ui, t, rect);
        // 断面を並べているときは、ビューキューブを 3D 側の右上に置く
        let nav = match (self.app.cut_mode(), self.app.rects().0) {
            (Some(_), Some(r3)) => Rect::from_min_size(rect.min, vec2(r3.w / ppp, rect.height())),
            _ => rect,
        };
        self.nav_cube(ui, t, nav);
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
        self.app.sheet.map(|s| viewgeom::plan_point(&s, x, y))
    }

    /// 右端の縦ツール(`.navbar`: 全体表示・選択にズーム・ズーム ±)
    fn vertical_tools(&mut self, ui: &mut Ui, t: &Theme, rect: Rect) {
        let mut ev: Vec<Input> = Vec::new();
        let ppp = ui.ctx().pixels_per_point() as f64;
        let c = (rect.width() as f64 * ppp / 2.0, rect.height() as f64 * ppp / 2.0);
        let bar = Rect::from_center_size(
            pos2(rect.right() - 8.0 - 14.5, rect.center().y),
            vec2(30.0, 4.0 * 28.0 + 2.0),
        );
        let p = ui.painter().clone();
        p.rect_filled(bar.translate(vec2(0.0, 1.0)).expand(1.0), R, t.shadow());
        st::frame(&p, bar, R, t.panel.color().gamma_multiply(0.94), Some(t.line.color()));
        for (i, (icon, tip)) in [
            ("target", "選択にズーム(Z)"),
            ("fit", "全体表示(F)"),
            ("plus", "ズームイン"),
            ("minus", "ズームアウト"),
        ]
        .into_iter()
        .enumerate()
        {
            let b = Rect::from_min_size(bar.min + vec2(1.0, 1.0 + i as f32 * 28.0), vec2(28.0, 28.0));
            let resp = ui
                .interact(b, ui.scope_id().with(("nav", i)), Sense::click())
                .on_hover_text(tip);
            if resp.hovered() {
                p.rect_filled(b, R_SM, t.hover.color());
            }
            icons::draw(&p, icon, b.center(), 16.0, t.ic.color());
            if resp.clicked() {
                ev.push(match i {
                    0 => Input::Key("Z".into()),
                    1 => Input::Key("F".into()),
                    2 => Input::Wheel(c.0, c.1, 1.0),
                    _ => Input::Wheel(c.0, c.1, -1.0),
                });
            }
        }
        for e in ev {
            self.app.event(e);
        }
    }

    /// ナビゲーションキューブ。面をクリックするとその向きに切り替える
    fn nav_cube(&mut self, ui: &mut Ui, t: &Theme, rect: Rect) {
        if self.app.rects().0.is_none() {
            return;
        }
        let size = 76.0;
        let origin = rect.right_top() + vec2(-size - 46.0, 10.0);
        let faces = viewgeom::cube_faces(&self.app.view.camera);
        let mut press: Option<&'static str> = None;
        let to = |p: [f64; 2]| origin + vec2(p[0] as f32, p[1] as f32) * size;
        let pointer = ui.input(|i| i.pointer.interact_pos());
        let clicked = ui.input(|i| i.pointer.primary_pressed());
        let painter = ui.painter();
        let home = Rect::from_min_size(origin + vec2(-26.0, 0.0), vec2(22.0, 22.0));
        st::frame(
            painter,
            home,
            R,
            t.panel.color().gamma_multiply(0.94),
            Some(t.line.color()),
        );
        icons::draw(painter, "target", home.center(), 14.0, t.ic.color());
        let mut go_home = false;
        if clicked && pointer.is_some_and(|p| home.contains(p)) {
            go_home = true;
        }
        // 右クリックメニュー(ホーム・向き固定・投影)
        let menu_rect = home.union(Rect::from_min_size(origin, vec2(size, size)));
        let menu_resp = ui.interact(menu_rect, ui.scope_id().with("cube-menu"), Sense::click());
        let mut act: Option<&str> = None;
        menu_resp.context_menu(|ui| {
            for (k, l) in [
                ("home", "ホームに戻る"),
                ("sethome", "現在のビューをホームに設定"),
                ("resethome", "ホームを既定(等角)に戻す"),
                (
                    "lock",
                    if self.cube.lock.is_some() {
                        "向きの固定を解除"
                    } else {
                        "向きを固定"
                    },
                ),
                (
                    "ortho",
                    if self.app.view.camera.ortho {
                        "透視投影にする"
                    } else {
                        "平行投影にする"
                    },
                ),
                ("fit", "全体表示"),
            ] {
                if ui.button(l).clicked() {
                    act = Some(k);
                    ui.close();
                }
            }
        });
        match act {
            Some("home") => go_home = true,
            Some("sethome") => self.cube.home = Some(self.app.view.camera),
            Some("resethome") => self.cube.home = None,
            Some("lock") => {
                let c = &self.app.view.camera;
                self.cube.lock = if self.cube.lock.is_some() {
                    None
                } else {
                    Some((c.yaw, c.pitch))
                };
            }
            Some("ortho") => self.app.view.camera.ortho = !self.app.view.camera.ortho,
            Some("fit") => self.app.event(Input::Key("F".into())),
            _ => {}
        }
        if go_home {
            match self.cube.home {
                Some(h) if self.cube.lock.is_none() => self.app.view.camera = h,
                Some(h) => {
                    self.app.view.camera = h;
                    self.cube.lock = Some((h.yaw, h.pitch));
                }
                None => press = Some("9"),
            }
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
                body(st::F_BODY),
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
        let now = (m.shift, m.ctrl || m.command, m.alt);
        if now != self.mods {
            self.mods = now;
            self.app.event(Input::Modifiers {
                shift: now.0,
                ctrl: now.1,
                alt: now.2,
            });
        }
    }
}

/// 平らなテキストボタン(ビューバー用、高さ 20px)
fn flat(ui: &mut Ui, t: &Theme, label: &str, on: bool) -> egui::Response {
    let w = text_w(ui.painter(), label, body(st::F_SM)) + 12.0;
    let (r, resp) = ui.allocate_exact_size(vec2(w, 20.0), Sense::click());
    let p = ui.painter();
    if on {
        p.rect_filled(r, R_SM, t.cur_row());
    } else if resp.hovered() {
        p.rect_filled(r, R_SM, t.hover.color());
    }
    text(
        p,
        r.center(),
        Align2::CENTER_CENTER,
        label,
        body(st::F_SM),
        if on { t.accent.color() } else { t.mute.color() },
    );
    resp
}

/// 右クリックメニューの項目(コマンド ID・名前・使えるか)。選択に応じた「修正」のコマンドと共通の編集
pub fn context_items(rb: &crate::ribbon::Ribbon) -> Vec<(String, String, bool)> {
    rb.context
        .iter()
        .flat_map(|(_, gs)| gs.iter().flat_map(|g| g.buttons.iter()))
        .filter(|b| !matches!(b.id.as_str(), "core.undo" | "core.redo"))
        .map(|b| (b.id.clone(), b.title.clone(), b.implemented && b.disabled.is_none()))
        .collect()
}
