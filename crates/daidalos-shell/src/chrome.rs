//! タイトルバー・ワークスペースタブ・リボン・アクティビティバー・ステータスバー・コマンドパレット。

use daidalos_command::Tier;
use egui::{
    Align, Align2, Color32, FontId, Key, Layout, Modifiers, Panel, Rect, RichText, Sense, Stroke, StrokeKind, Ui, vec2,
};

use crate::app::{Bottom, PaletteState, STATUS_H, Shell, TITLE_H, WS_H, fill, implemented};
use crate::palette;
use crate::ribbon::{self, Button, Group};
use crate::theme::Theme;
use crate::workspace::SideTab;

const RIBBON_H: f32 = 108.0;
const LABEL_W: f32 = 72.0;

fn tier_badge(t: Tier) -> Option<&'static str> {
    match t {
        Tier::Python => Some("Py"),
        Tier::Wasm => Some("W"),
        Tier::Script => Some("S"),
        Tier::Native => None,
    }
}

impl Shell {
    pub fn title_bar(&mut self, ui: &mut Ui, t: &Theme) {
        let mut next_theme = None;
        let mut open_palette = false;
        let mut quick: Option<&'static str> = None;
        Panel::top("title")
            .exact_size(TITLE_H)
            .frame(fill(t.chrome))
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(46.0, TITLE_H), Sense::hover());
                    ui.painter().rect_filled(r, 0.0, t.accent.color());
                    ui.painter().text(
                        r.center(),
                        Align2::CENTER_CENTER,
                        "D",
                        FontId::proportional(16.0),
                        t.accent_ink.color(),
                    );
                    let view = &self.tabs[self.tab].name;
                    ui.label(
                        RichText::new(format!("Daidalos — {} — {view}", self.app.title)).color(t.chrome_ink.color()),
                    );
                    ui.add_space(12.0);
                    for (id, label, tip) in [
                        ("core.undo", "戻", "元に戻す(Ctrl Z)"),
                        ("core.redo", "進", "やり直し(Ctrl Y)"),
                    ] {
                        let b = ui
                            .button(RichText::new(label).color(t.chrome_ink.color()))
                            .on_hover_text(tip);
                        if b.clicked() {
                            quick = Some(id);
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.add_space(8.0);
                        if ui
                            .button(RichText::new(format!("テーマ: {}", t.name)).color(t.chrome_ink.color()))
                            .on_hover_text("クリックでテーマを切り替える(dark / light / themes/*.toml)")
                            .clicked()
                        {
                            next_theme = Some(self.themes.next(&t.name).to_string());
                        }
                        let n = self.app.host().registry().len();
                        let search = ui.add_sized(
                            [280.0, 22.0],
                            egui::Button::new(
                                RichText::new(format!("コマンドを検索({n} 件)  Ctrl K")).color(t.chrome_mute.color()),
                            )
                            .fill(t.chrome2.color())
                            .stroke(Stroke::new(1.0, t.chrome_line.color())),
                        );
                        open_palette |= search.clicked();
                    });
                });
            });
        if let Some(id) = quick {
            self.run(id);
        }
        if open_palette {
            self.palette = Some(PaletteState {
                query: String::new(),
                sel: 0,
            });
        }
        if let Some(n) = next_theme {
            self.set_theme(ui.ctx(), &n);
        }
    }

    pub fn ws_tabs(&mut self, ui: &mut Ui, t: &Theme) {
        let mut pick = None;
        Panel::top("wstabs")
            .exact_size(WS_H)
            .frame(fill(t.chrome2))
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    for w in &self.wss {
                        let on = w.id == self.ws_id;
                        let txt =
                            RichText::new(&w.title).color(if on { t.accent_ink.color() } else { t.chrome_ink.color() });
                        let b = egui::Button::new(txt)
                            .fill(if on { t.accent.color() } else { Color32::TRANSPARENT })
                            .stroke(Stroke::NONE);
                        if ui.add(b).on_hover_text(format!("{}({})", w.title, w.view)).clicked() {
                            pick = Some(w.id.clone());
                        }
                    }
                });
            });
        if let Some(id) = pick {
            self.set_ws(&id);
        }
    }

    pub fn ribbon(&mut self, ui: &mut Ui, t: &Theme) {
        let cx = self.app.context();
        let rb = ribbon::build(self.app.host(), &cx, &implemented);
        // 選択が外れたらコンテキストタブから戻す
        if rb.context.is_none() {
            self.ctx_tab = false;
        }
        let mut click: Option<String> = None;
        let mut want_ctx = self.ctx_tab;
        Panel::top("ribbon")
            .exact_size(RIBBON_H)
            .frame(fill(t.rib))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = vec2(4.0, 2.0);
                ui.horizontal(|ui| {
                    let title = self.ws().title.clone();
                    if ui.selectable_label(!want_ctx, RichText::new(title).strong()).clicked() {
                        want_ctx = false;
                    }
                    if let Some((name, _)) = &rb.context {
                        let on = want_ctx;
                        let txt = RichText::new(name).color(if on { t.accent_ink.color() } else { t.ctxtab.color() });
                        let b = egui::Button::new(txt).fill(if on { t.ctxtab.color() } else { Color32::TRANSPARENT });
                        if ui.add(b).clicked() {
                            want_ctx = true;
                        }
                    }
                });
                ui.separator();
                let groups: &[Group] = match (&rb.context, want_ctx) {
                    (Some((_, g)), true) => g,
                    _ => &rb.groups,
                };
                egui::ScrollArea::horizontal()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.horizontal_top(|ui| {
                            for g in groups {
                                if let Some(id) = ribbon_group(ui, t, g) {
                                    click = Some(id);
                                }
                                ui.separator();
                            }
                        });
                    });
            });
        self.ctx_tab = want_ctx;
        if let Some(id) = click {
            self.run(&id);
        }
    }

    pub fn status_bar(&mut self, ui: &mut Ui, t: &Theme) {
        let total = self.app.host().plugins().len();
        let on = self.app.host().plugins().iter().filter(|p| p.is_enabled()).count();
        let ws = self.ws().title.clone();
        let mute = t.chrome_mute.color();
        ui.horizontal_centered(|ui| {
            ui.set_height(STATUS_H);
            ui.label(RichText::new(&self.app.status).small().color(t.chrome_ink.color()));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let items = [
                    self.app.title.clone(),
                    format!("描画 {:.1} ms", self.app.frame_ms),
                    format!("Undo {}", self.app.undo_count()),
                    format!("アドイン {on}/{total}"),
                    format!("WS: {ws}"),
                ];
                for s in items {
                    ui.label(RichText::new(s).small().color(mute));
                    ui.separator();
                }
            });
        });
    }

    pub fn activity_bar(&mut self, ui: &mut Ui, t: &Theme) {
        let mut toggle: Option<SideTab> = None;
        let mut py = false;
        let mut settings = false;
        Panel::left("activity")
            .exact_size(crate::layout::ACTIVITY)
            .resizable(false)
            .frame(fill(t.chrome))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = vec2(0.0, 2.0);
                for tab in SideTab::ALL {
                    let on = self.side == Some(tab);
                    let badge = (tab == SideTab::Addins)
                        .then(|| self.app.host().plugins().iter().filter(|p| !p.is_enabled()).count())
                        .filter(|n| *n > 0);
                    if activity_button(ui, t, tab.glyph(), tab.title(), on, badge).clicked() {
                        toggle = Some(tab);
                    }
                }
                ui.with_layout(Layout::bottom_up(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing = vec2(0.0, 2.0);
                    if activity_button(ui, t, "設", "設定(テーマ)", self.settings_open, None).clicked() {
                        settings = true;
                    }
                    if activity_button(ui, t, "Py", "Python コンソール", self.bottom == Bottom::Python, None).clicked()
                    {
                        py = true;
                    }
                });
            });
        if let Some(tab) = toggle {
            // アクティブを再クリックで畳む
            self.side = (self.side != Some(tab)).then_some(tab);
        }
        if py {
            self.bottom = Bottom::Python;
        }
        if settings {
            self.settings_open = !self.settings_open;
        }
        if self.settings_open {
            let ctx = ui.ctx().clone();
            let mut pick = None;
            egui::Window::new("設定")
                .collapsible(false)
                .default_pos([60.0, 600.0])
                .open(&mut self.settings_open)
                .show(&ctx, |ui| {
                    ui.label("テーマ");
                    for n in self.themes.names() {
                        if ui.radio(t.name == n, n).clicked() {
                            pick = Some(n.to_string());
                        }
                    }
                    ui.label(
                        RichText::new("themes/*.toml で追加できる")
                            .small()
                            .color(t.mute.color()),
                    );
                });
            if let Some(n) = pick {
                self.set_theme(&ctx, &n);
            }
        }
    }

    pub fn palette_window(&mut self, ctx: &egui::Context, t: &Theme) {
        let Some(mut st) = self.palette.take() else { return };
        let cx = self.app.context();
        let rows = palette::rows(self.app.host(), &st.query, &cx, &implemented);
        let n = rows.len();
        st.sel = st.sel.min(n.saturating_sub(1));
        let down = ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowDown));
        let up = ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowUp));
        let enter = ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
        let esc = ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
        if down {
            st.sel = (st.sel + 1).min(n.saturating_sub(1));
        }
        if up {
            st.sel = st.sel.saturating_sub(1);
        }
        let mut run: Option<String> = None;
        let mut close = esc;
        let screen = ctx.content_rect();
        egui::Area::new(egui::Id::unique("palette"))
            .order(egui::Order::Foreground)
            .fixed_pos(egui::pos2(screen.center().x - 280.0, screen.top() + 70.0))
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).fill(t.panel.color()).show(ui, |ui| {
                    ui.set_width(560.0);
                    let q = ui.add(
                        egui::TextEdit::singleline(&mut st.query)
                            .hint_text("コマンドを検索(かな・ローマ字・ID)")
                            .desired_width(f32::INFINITY),
                    );
                    q.request_focus();
                    if q.changed() {
                        st.sel = 0;
                    }
                    let usable = rows.iter().filter(|r| r.disabled.is_none()).count();
                    ui.label(
                        RichText::new(format!(
                            "{n} 件(使える {usable} / 使えない {})  ↑↓ 選択  Enter 実行  Esc 閉じる",
                            n - usable
                        ))
                        .small()
                        .color(t.mute.color()),
                    );
                    ui.separator();
                    egui::ScrollArea::vertical()
                        .max_height(420.0)
                        .auto_shrink([false, true])
                        .show_rows(ui, 20.0, n, |ui, range| {
                            for i in range {
                                let r = &rows[i];
                                let on = i == st.sel;
                                let (rect, resp) =
                                    ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::click());
                                if on || resp.hovered() {
                                    ui.painter()
                                        .rect_filled(rect, 3.0, if on { t.hover } else { t.panel2 }.color());
                                }
                                if on && (down || up) {
                                    ui.scroll_to_rect(rect, None);
                                }
                                let dim = r.disabled.is_some();
                                let ink = if dim { t.mute.color() } else { t.ink.color() };
                                let p = ui.painter();
                                p.text(
                                    rect.left_center() + vec2(6.0, 0.0),
                                    Align2::LEFT_CENTER,
                                    &r.title,
                                    FontId::proportional(13.0),
                                    ink,
                                );
                                p.text(
                                    rect.left_center() + vec2(230.0, 0.0),
                                    Align2::LEFT_CENTER,
                                    format!("{} · {}", r.plugin, r.id),
                                    FontId::proportional(10.0),
                                    t.mute.color(),
                                );
                                if let Some(s) = palette::status(r) {
                                    let c = if dim { t.bad } else { t.warn };
                                    p.text(
                                        rect.right_center() - vec2(6.0, 0.0),
                                        Align2::RIGHT_CENTER,
                                        s,
                                        FontId::proportional(10.0),
                                        c.color(),
                                    );
                                } else if let Some(k) = &r.key {
                                    p.text(
                                        rect.right_center() - vec2(6.0, 0.0),
                                        Align2::RIGHT_CENTER,
                                        k,
                                        FontId::proportional(10.0),
                                        t.mute.color(),
                                    );
                                }
                                if resp.clicked() {
                                    run = Some(r.id.clone());
                                }
                            }
                        });
                });
            });
        if enter {
            run = rows.get(st.sel).map(|r| r.id.clone());
        }
        if let Some(id) = run {
            close = true;
            self.run(&id);
        }
        if !close {
            self.palette = Some(st);
        }
    }
}

fn activity_button(ui: &mut Ui, t: &Theme, glyph: &str, tip: &str, on: bool, badge: Option<usize>) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(crate::layout::ACTIVITY, 40.0), Sense::click());
    let p = ui.painter();
    if on {
        p.rect_filled(rect, 0.0, t.chrome2.color());
        p.rect_filled(
            Rect::from_min_size(rect.min, vec2(3.0, rect.height())),
            0.0,
            t.accent.color(),
        );
    } else if resp.hovered() {
        p.rect_filled(rect, 0.0, t.chrome2.color().gamma_multiply(0.6));
    }
    let ink = if on { t.chrome_ink } else { t.chrome_mute };
    p.text(
        rect.center(),
        Align2::CENTER_CENTER,
        glyph,
        FontId::proportional(15.0),
        ink.color(),
    );
    if let Some(n) = badge {
        let c = rect.right_top() + vec2(-9.0, 9.0);
        p.circle_filled(c, 7.0, t.warn.color());
        p.text(
            c,
            Align2::CENTER_CENTER,
            n.to_string(),
            FontId::proportional(9.0),
            Color32::BLACK,
        );
    }
    resp.on_hover_text(tip)
}

/// グループ 1 つ。押されたコマンド ID を返す
fn ribbon_group(ui: &mut Ui, t: &Theme, g: &Group) -> Option<String> {
    let mut click = None;
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing = vec2(2.0, 2.0);
        ui.horizontal_top(|ui| {
            for b in g.buttons.iter().filter(|b| b.large) {
                if ribbon_button(ui, t, b, vec2(LABEL_W, 62.0)).clicked() {
                    click = Some(b.id.clone());
                }
            }
            let small: Vec<&Button> = g.buttons.iter().filter(|b| !b.large).collect();
            for col in small.chunks(3) {
                ui.vertical(|ui| {
                    for b in col {
                        if ribbon_button(ui, t, b, vec2(120.0, 20.0)).clicked() {
                            click = Some(b.id.clone());
                        }
                    }
                });
            }
        });
        ui.label(RichText::new(&g.name).small().color(t.mute.color()));
    });
    click
}

/// 大ボタンは 72 px 幅でラベルを 2 行まで、小ボタンは 1 行。無効なら理由をツールチップに出す
fn ribbon_button(ui: &mut Ui, t: &Theme, b: &Button, size: egui::Vec2) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let usable = b.disabled.is_none();
    let p = ui.painter();
    if resp.hovered() && usable {
        p.rect_filled(rect, 3.0, t.hover.color());
        p.rect_stroke(rect, 3.0, Stroke::new(1.0, t.hover_line.color()), StrokeKind::Inside);
    }
    let ink = if usable {
        t.ink.color()
    } else {
        t.mute.color().gamma_multiply(0.6)
    };
    let ic = if usable {
        t.ic.color()
    } else {
        t.mute.color().gamma_multiply(0.5)
    };
    let initial: String = b.title.chars().next().map(String::from).unwrap_or_default();
    if b.large {
        let c = rect.center_top() + vec2(0.0, 18.0);
        p.circle_filled(c, 13.0, ic.gamma_multiply(0.18));
        p.circle_stroke(c, 13.0, Stroke::new(1.0, ic));
        p.text(c, Align2::CENTER_CENTER, initial, FontId::proportional(13.0), ic);
        for (i, line) in ribbon::wrap_label(&b.title, LABEL_W - 4.0, 11.0).iter().enumerate() {
            p.text(
                rect.center_top() + vec2(0.0, 40.0 + i as f32 * 12.0),
                Align2::CENTER_TOP,
                line,
                FontId::proportional(11.0),
                ink,
            );
        }
    } else {
        let c = rect.left_center() + vec2(10.0, 0.0);
        p.circle_stroke(c, 7.0, Stroke::new(1.0, ic));
        p.text(c, Align2::CENTER_CENTER, initial, FontId::proportional(9.0), ic);
        let line = ribbon::wrap_label(&b.title, size.x - 40.0, 11.0)
            .into_iter()
            .next()
            .unwrap_or_default();
        p.text(
            rect.left_center() + vec2(22.0, 0.0),
            Align2::LEFT_CENTER,
            line,
            FontId::proportional(11.0),
            ink,
        );
    }
    if let Some(tag) = tier_badge(b.tier) {
        let c = rect.right_top() + vec2(-9.0, 7.0);
        let col = match b.tier {
            Tier::Python => t.py,
            Tier::Wasm => t.wasm,
            _ => t.script,
        };
        p.text(c, Align2::CENTER_CENTER, tag, FontId::proportional(8.0), col.color());
    }
    if let Some(why) = &b.disabled {
        resp.on_hover_text(format!("{}\n使えない理由: {why}", b.title))
    } else if !b.implemented {
        resp.on_hover_text(format!("{}\n未実装", b.title))
    } else {
        resp.on_hover_text(match &b.key {
            Some(k) => format!("{}({k})", b.title),
            None => b.title.clone(),
        })
    }
}
