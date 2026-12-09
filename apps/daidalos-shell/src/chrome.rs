//! タイトルバー・ワークスペースタブ・リボン・オプションバー・アクティビティバー・ステータスバー・コマンドパレット。

use daidalos_command::Tier;
use egui::{Align2, Color32, Id, Key, Modifiers, Panel, Rect, Response, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

use crate::app::{Bottom, PaletteState, Shell, TITLE_H, WS_H, fill, implemented};
use crate::icons;
use crate::palette;
use crate::ribbon::{Button, Group};
use crate::style::{self as st, R, R_LG, R_SM, body, bold, mono, text, text_w};
use crate::theme::Theme;
use crate::workspace::SideTab;

pub const RIBBON_H: f32 = 102.0;
pub const OPT_H: f32 = 30.0;
const LABEL_W: f32 = 72.0;
const GROUP_PAD: f32 = 3.0;

fn tier_badge(t: Tier) -> Option<&'static str> {
    match t {
        Tier::Python => Some("Py"),
        Tier::Wasm => Some("W"),
        Tier::Script => Some("S"),
        Tier::Native => None,
    }
}

fn hit(ui: &Ui, r: Rect, id: impl std::hash::Hash + std::fmt::Debug) -> Response {
    ui.interact(r, ui.scope_id().with(id), Sense::click())
}

impl Shell {
    pub fn title_bar(&mut self, ui: &mut Ui, t: &Theme) {
        let mut next_theme = None;
        let mut open_palette = false;
        let mut toggle_file = false;
        let mut quick_fav: Option<String> = None;
        let mut unfav: Option<String> = None;
        let mut quick: Option<&'static str> = None;
        Panel::top("title")
            .exact_size(TITLE_H)
            .frame(fill(t.chrome))
            .show(ui, |ui| {
                let r = ui.max_rect();
                let cy = r.center().y;
                let ink = t.chrome_ink.color();
                let mute = t.chrome_mute.color();
                st::hline(ui.painter(), r, r.bottom() - 0.5, t.chrome_line.color());
                // アプリボタン 46x34
                let app = Rect::from_min_size(r.min, vec2(46.0, TITLE_H));
                ui.painter().rect_filled(app, 0.0, t.accent.color());
                text(
                    ui.painter(),
                    app.center(),
                    Align2::CENTER_CENTER,
                    "D",
                    bold(16.0),
                    t.accent_ink.color(),
                );
                if hit(ui, app, "appbtn").on_hover_text("ファイルメニュー").clicked() {
                    toggle_file = true;
                }
                // クイックアクセス: 26x26、間 1px
                let mut x = app.right() + 8.0;
                for (id, icon, tip) in [
                    ("core.undo", "undo", "元に戻す(Ctrl Z)"),
                    ("core.redo", "redo", "やり直し(Ctrl Y)"),
                ] {
                    let b = Rect::from_center_size(pos2(x + 13.0, cy), vec2(26.0, 26.0));
                    let resp = hit(ui, b, id).on_hover_text(tip);
                    if resp.hovered() {
                        ui.painter().rect_filled(b, R, t.chrome2.color());
                    }
                    icons::draw(ui.painter(), icon, b.center(), 16.0, ink);
                    if resp.clicked() {
                        quick = Some(id);
                    }
                    x += 27.0;
                }
                let favs = self.settings.favorites.clone();
                for id in &favs {
                    let b = Rect::from_center_size(pos2(x + 13.0, cy), vec2(26.0, 26.0));
                    let tip = self
                        .app
                        .host()
                        .registry()
                        .get(id)
                        .map_or(id.clone(), |c| c.title.clone());
                    let resp = hit(ui, b, ("fav", id)).on_hover_text(format!("{tip}(右クリックで外す)"));
                    if resp.hovered() {
                        ui.painter().rect_filled(b, R, t.chrome2.color());
                    }
                    icons::draw(ui.painter(), &icons::for_command(id, None), b.center(), 16.0, ink);
                    if resp.clicked() {
                        quick_fav = Some(id.clone());
                    }
                    if resp.secondary_clicked() {
                        unfav = Some(id.clone());
                    }
                    x += 27.0;
                }
                // 右端から: コマンド検索 250x24、テーマ切替(vtabs)
                let n = self.app.host().registry().len();
                let pal = Rect::from_min_size(pos2(r.right() - 8.0 - 250.0, cy - 12.0), vec2(250.0, 24.0));
                let resp = hit(ui, pal, "palbtn");
                let line = if resp.hovered() { t.chrome_mute } else { t.chrome_line };
                st::frame(ui.painter(), pal, R, t.chrome_input(), Some(line.color()));
                icons::draw(ui.painter(), "search", pal.left_center() + vec2(16.0, 0.0), 14.0, mute);
                text(
                    ui.painter(),
                    pal.left_center() + vec2(30.0, 0.0),
                    Align2::LEFT_CENTER,
                    format!("コマンドを検索({n})"),
                    body(st::F_BODY),
                    mute,
                );
                let kbd = Rect::from_min_size(pal.right_top() + vec2(-48.0, 4.0), vec2(42.0, 16.0));
                ui.painter()
                    .rect_stroke(kbd, R, Stroke::new(1.0, t.chrome_line.color()), StrokeKind::Inside);
                text(
                    ui.painter(),
                    kbd.center(),
                    Align2::CENTER_CENTER,
                    "Ctrl K",
                    mono(10.0),
                    mute,
                );
                open_palette |= resp.clicked();
                let names: Vec<String> = self.themes.names().map(String::from).collect();
                let seg_w: Vec<f32> = names
                    .iter()
                    .map(|n| text_w(ui.painter(), n, body(st::F_BODY)) + 20.0)
                    .collect();
                let total: f32 = seg_w.iter().sum();
                let vt = Rect::from_min_size(pos2(pal.left() - 8.0 - total - 2.0, cy - 12.0), vec2(total + 2.0, 24.0));
                ui.painter()
                    .rect_stroke(vt, R, Stroke::new(1.0, t.chrome_line.color()), StrokeKind::Inside);
                let mut sx = vt.left() + 1.0;
                for (nm, w) in names.iter().zip(&seg_w) {
                    let seg = Rect::from_min_size(pos2(sx, vt.top() + 1.0), vec2(*w, 22.0));
                    let cur = *nm == t.name;
                    let resp = hit(ui, seg, ("theme", nm)).on_hover_text("テーマを切り替える(themes/*.toml で追加)");
                    if cur {
                        ui.painter().rect_filled(seg, R_SM, t.chrome2.color());
                    }
                    text(
                        ui.painter(),
                        seg.center(),
                        Align2::CENTER_CENTER,
                        nm,
                        body(st::F_BODY),
                        if cur { ink } else { mute },
                    );
                    if resp.clicked() {
                        next_theme = Some(nm.clone());
                    }
                    sx += w;
                }
                // タイトル: 残りの中央
                let view = &self.tabs[self.tab].name;
                let (a, b) = (
                    "Daidalos",
                    format!(
                        "  ·  {}{} · {view}",
                        self.app.title,
                        if self.app.unsaved() { " *" } else { "" }
                    ),
                );
                let (wa, wb) = (
                    text_w(ui.painter(), a, bold(st::F_BODY)),
                    text_w(ui.painter(), &b, body(st::F_BODY)),
                );
                let (lo, hi) = (x + 8.0, vt.left() - 8.0);
                let sx = ((lo + hi) / 2.0 - (wa + wb) / 2.0).max(lo);
                let p = ui.painter().with_clip_rect(Rect::from_x_y_ranges(lo..=hi, r.y_range()));
                text(&p, pos2(sx, cy), Align2::LEFT_CENTER, a, bold(st::F_BODY), ink);
                text(&p, pos2(sx + wa, cy), Align2::LEFT_CENTER, b, body(st::F_BODY), mute);
            });
        if toggle_file {
            self.file_menu = !self.file_menu;
        }
        if let Some(id) = quick {
            self.run(id);
        }
        if let Some(id) = quick_fav {
            self.run(&id);
        }
        if let Some(id) = unfav {
            self.settings.favorites.retain(|f| *f != id);
            self.save_if_changed();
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
        let mut want_ctx = self.ctx_tab;
        let ctx_name = self.rb.context.as_ref().map(|(n, _)| n.clone());
        let mut active_x = (0.0, 0.0);
        Panel::top("wstabs").exact_size(WS_H).frame(fill(t.rib)).show(ui, |ui| {
            let r = ui.max_rect();
            let top = r.top() + 3.0;
            let mut x = r.left() + 6.0;
            let tab = |ui: &mut Ui, x: f32, label: &str, f: egui::FontId| {
                let w = text_w(ui.painter(), label, f) + 28.0;
                (Rect::from_min_max(pos2(x, top), pos2(x + w, r.bottom())), w)
            };
            for w in &self.wss {
                let on = w.id == self.ws_id && !want_ctx;
                let f = if on { bold(12.5) } else { body(12.5) };
                let (b, wd) = tab(ui, x, &w.title, f.clone());
                let resp = hit(ui, b, ("ws", &w.id)).on_hover_text(format!("{}({})", w.title, w.view));
                let p = ui.painter();
                if on {
                    active_x = (b.left(), b.right());
                    p.rect_filled(b, 0.0, t.panel.color());
                    let c = t.line.color();
                    p.line_segment([b.left_top(), b.left_bottom()], Stroke::new(1.0, c));
                    p.line_segment([b.right_top(), b.right_bottom()], Stroke::new(1.0, c));
                    p.line_segment([b.left_top(), b.right_top()], Stroke::new(1.0, c));
                }
                let ink = if on {
                    t.ink.color()
                } else if resp.hovered() {
                    t.accent.color()
                } else {
                    t.ink.color()
                };
                text(
                    p,
                    pos2(b.center().x, b.center().y + 0.5),
                    Align2::CENTER_CENTER,
                    &w.title,
                    f,
                    ink,
                );
                if resp.clicked() {
                    pick = Some(w.id.clone());
                }
                x += wd;
            }
            if let Some(name) = &ctx_name {
                x += 12.0;
                let f = bold(12.5);
                let (b, _) = tab(ui, x, name, f.clone());
                let resp = hit(ui, b, "ctxtab");
                let p = ui.painter();
                p.rect_filled(
                    b,
                    egui::CornerRadius {
                        nw: R_SM as u8,
                        ne: R_SM as u8,
                        sw: 0,
                        se: 0,
                    },
                    t.ctx_fill(),
                );
                let c = Stroke::new(1.0, t.ctxtab.color());
                for (a, bb) in [
                    (b.left_bottom(), b.left_top()),
                    (b.left_top(), b.right_top()),
                    (b.right_top(), b.right_bottom()),
                ] {
                    p.line_segment([a, bb], c);
                }
                if want_ctx {
                    active_x = (b.left(), b.right());
                }
                text(
                    p,
                    pos2(b.center().x, b.center().y + 0.5),
                    Align2::CENTER_CENTER,
                    name,
                    f,
                    t.ctxtab.color(),
                );
                if resp.clicked() {
                    want_ctx = true;
                }
            }
        });
        if let Some(id) = pick {
            want_ctx = false;
            self.set_ws(&id);
        }
        self.ctx_tab = want_ctx;
        self.ws_x = active_x;
    }

    pub fn ribbon(&mut self, ui: &mut Ui, t: &Theme) {
        if self.rb.context.is_none() {
            self.ctx_tab = false;
        }
        let ctxp = self.ctx_tab && self.rb.context.is_some();
        let groups: Vec<Group> = match (&self.rb.context, ctxp) {
            (Some((_, g)), true) => g.clone(),
            _ => self.rb.groups.clone(),
        };
        let mut click: Option<String> = None;
        let mut fav: Option<String> = None;
        let ws_x = self.ws_x;
        Panel::top("ribbon")
            .exact_size(RIBBON_H)
            .frame(fill(t.panel))
            .show(ui, |ui| {
                let r = ui.max_rect();
                let line = t.line.color();
                let p = ui.painter();
                // 上の線は選択中のタブの下だけ途切れる
                let y = r.top() + 0.5;
                p.line_segment([pos2(r.left(), y), pos2(ws_x.0, y)], Stroke::new(1.0, line));
                p.line_segment([pos2(ws_x.1, y), pos2(r.right(), y)], Stroke::new(1.0, line));
                st::hline(p, r, r.bottom() - 0.5, line);
                let inner = Rect::from_min_max(r.min + vec2(6.0, 4.0), r.max - vec2(6.0, 4.0));
                let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(inner));
                egui::ScrollArea::horizontal()
                    .auto_shrink([false, false])
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .show(&mut ui, |ui| {
                        ui.spacing_mut().item_spacing = vec2(4.0, 0.0);
                        ui.horizontal_top(|ui| {
                            for g in &groups {
                                if let Some(id) = ribbon_group(ui, t, g, ctxp, &mut fav) {
                                    click = Some(id);
                                }
                            }
                        });
                    });
            });
        if let Some(id) = click {
            self.run(&id);
        }
        if let Some(id) = fav {
            if let Some(i) = self.settings.favorites.iter().position(|f| *f == id) {
                self.settings.favorites.remove(i);
            } else {
                self.settings.favorites.push(id);
            }
            self.save_if_changed();
        }
    }

    pub fn option_bar(&mut self, ui: &mut Ui, t: &Theme) {
        Panel::top("options")
            .exact_size(OPT_H)
            .frame(fill(t.rib))
            .show(ui, |ui| {
                let r = ui.max_rect();
                let p = ui.painter();
                st::hline(p, r, r.bottom() - 0.5, t.line.color());
                let cy = r.center().y;
                let mut x = r.left() + 10.0;
                let mode = if self.ctx_tab { "修正" } else { "選択" };
                let on = self.ctx_tab;
                let c = if on { t.ctxtab } else { t.ink };
                text(p, pos2(x, cy), Align2::LEFT_CENTER, mode, bold(st::F_BODY), c.color());
                x += text_w(p, mode, bold(st::F_BODY)) + 10.0;
                let ws = self.ws().title.clone();
                let view = self.tabs[self.tab].name.clone();
                for (label, val) in [("ビュー", view), ("ワークスペース", ws)] {
                    text(
                        p,
                        pos2(x, cy),
                        Align2::LEFT_CENTER,
                        label,
                        body(st::F_BODY),
                        t.mute.color(),
                    );
                    x += text_w(p, label, body(st::F_BODY)) + 6.0;
                    let w = (text_w(p, &val, body(st::F_BODY)) + 14.0).max(96.0);
                    st::field_box(
                        p,
                        t,
                        Rect::from_min_size(pos2(x, cy - 11.0), vec2(w, 22.0)),
                        &val,
                        t.ink.color(),
                    );
                    x += w + 10.0;
                }
                st::vline(
                    p,
                    x + 0.5,
                    Rect::from_center_size(pos2(x, cy), vec2(1.0, 18.0)),
                    t.line.color(),
                );
                x += 11.0;
                let bar_x = x;
                if self.app.tool_command().is_none() {
                    text(
                        p,
                        pos2(x, cy),
                        Align2::LEFT_CENTER,
                        "図面の要素をクリックして選択。Shift+クリックで追加、Esc で解除",
                        body(st::F_BODY),
                        t.mute.color(),
                    );
                } else if let Some(cmd) = self.app.tool_command().map(String::from) {
                    let args: Vec<_> = self
                        .app
                        .host()
                        .registry()
                        .get(&cmd)
                        .map(|c| c.args_schema.0.iter().filter(|a| a.option).cloned().collect())
                        .unwrap_or_default();
                    let cands: Vec<Vec<String>> = args
                        .iter()
                        .map(|a| a.refs.as_deref().map(|r| self.app.candidates(r)).unwrap_or_default())
                        .collect();
                    let bar = Rect::from_min_max(pos2(bar_x, r.top()), r.max);
                    let mut child = ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(bar)
                            .layout(egui::Layout::left_to_right(egui::Align::Center)),
                    );
                    option_widgets(&mut child, &args, &cands, &mut self.app.tool_opts);
                }
            });
    }

    pub fn status_bar(&mut self, ui: &mut Ui, t: &Theme) {
        let total = self.app.host().plugins().len();
        let on = self.app.host().plugins().iter().filter(|p| p.is_enabled()).count();
        let ws = self.ws().title.clone();
        let r = ui.max_rect();
        let p = ui.painter().clone();
        st::hline(&p, r, r.top() + 0.5, t.line.color());
        let cy = r.center().y + 0.5;
        let f = body(st::F_SM);
        let mut x = r.right();
        let items = [
            (self.app.title.clone(), false),
            (format!("描画 {:.1} ms", self.app.frame_ms), true),
            (format!("Undo {}", self.app.undo_count()), false),
            (format!("アドイン {on}/{total}"), false),
            (format!("ワークスペース: {ws}"), false),
        ];
        for (s, dot) in items {
            let w = text_w(&p, &s, f.clone()) + 20.0 + if dot { 12.0 } else { 0.0 };
            x -= w;
            st::vline(&p, x + 0.5, r.shrink2(vec2(0.0, 1.0)), t.line.color());
            let tx = x + 10.0;
            if dot {
                p.circle_filled(pos2(tx + 3.5, cy), 3.5, t.ok.color());
            }
            text(
                &p,
                pos2(tx + if dot { 12.0 } else { 0.0 }, cy),
                Align2::LEFT_CENTER,
                s,
                f.clone(),
                t.mute.color(),
            );
        }
        let msg = st::fit(&p, &self.app.status, &f, (x - r.left() - 16.0).max(0.0));
        text(&p, pos2(r.left() + 8.0, cy), Align2::LEFT_CENTER, msg, f, t.ink.color());
    }

    pub fn activity_bar(&mut self, ui: &mut Ui, t: &Theme) {
        let mut toggle: Option<SideTab> = None;
        let mut py = false;
        let mut settings = false;
        Panel::left("activity")
            .exact_size(crate::layout::ACTIVITY + 6.0)
            .resizable(false)
            .frame(egui::Frame::new().fill(t.bg.color()).inner_margin(work_margin(3, 3)))
            .show(ui, |ui| {
                let r = ui.max_rect();
                ui.painter().rect_filled(r, 0.0, t.chrome.color());
                let mut y = r.top() + 4.0;
                let cx = r.center().x;
                let btn = |ui: &mut Ui, y: f32, icon: &str, tip: &str, on: bool, badge: Option<usize>| {
                    let b = Rect::from_center_size(pos2(cx, y + 19.0), vec2(38.0, 38.0));
                    let resp = hit(ui, b, tip).on_hover_text(tip);
                    let p = ui.painter();
                    if on || resp.hovered() {
                        p.rect_filled(b, R, t.chrome2.color());
                    }
                    if on {
                        p.rect_filled(Rect::from_min_size(b.min, vec2(3.0, b.height())), 0.0, t.accent.color());
                    }
                    let c = if on || resp.hovered() {
                        t.chrome_ink
                    } else {
                        t.chrome_mute
                    };
                    icons::draw(p, icon, b.center(), 22.0, c.color());
                    if let Some(n) = badge {
                        let c = pos2(b.right() - 8.0, b.top() + 9.0);
                        p.circle_filled(c, 7.5, t.opt.color());
                        text(p, c, Align2::CENTER_CENTER, n, mono(9.0), t.accent_ink.color());
                    }
                    resp
                };
                for tab in SideTab::ALL {
                    let badge = (tab == SideTab::Addins)
                        .then(|| self.app.host().plugins().iter().filter(|p| !p.is_enabled()).count())
                        .filter(|n| *n > 0);
                    if btn(ui, y, tab.icon(), tab.title(), self.side == Some(tab), badge).clicked() {
                        toggle = Some(tab);
                    }
                    y += 40.0;
                }
                let bottom = r.bottom() - 4.0;
                let yy = bottom - 38.0;
                if btn(ui, yy, "gear", "設定(テーマ)", self.settings_open, None).clicked() {
                    settings = true;
                }
                if btn(
                    ui,
                    yy - 40.0,
                    "term",
                    "Python コンソール",
                    self.bottom == Bottom::Python,
                    None,
                )
                .clicked()
                {
                    py = true;
                }
            });
        if let Some(tab) = toggle {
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
                .frame(egui::Frame::window(&ctx.global_style()).inner_margin(10))
                .open(&mut self.settings_open)
                .show(&ctx, |ui| {
                    ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
                    ui.label("テーマ");
                    for n in self.themes.names() {
                        if ui.radio(t.name == n, n).clicked() {
                            pick = Some(n.to_string());
                        }
                    }
                    ui.label(
                        egui::RichText::new("themes/*.toml で追加できる")
                            .size(st::F_SM)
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
        ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, Id::unique("pal-dim")))
            .rect_filled(screen, 0.0, t.scrim());
        let w = 640.0_f32.min(screen.width() - 32.0);
        egui::Area::new(Id::unique("palette"))
            .order(egui::Order::Foreground)
            .fixed_pos(pos2(screen.center().x - w / 2.0, screen.top() + screen.height() * 0.09))
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(t.panel.color())
                    .stroke(Stroke::new(1.0, t.line.color()))
                    .corner_radius(t.radius_lg())
                    .shadow(ctx.global_style().visuals.window_shadow)
                    .show(ui, |ui| {
                        ui.set_width(w - 2.0);
                        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                        let (qr, _) = ui.allocate_exact_size(vec2(w - 2.0, 44.0), Sense::hover());
                        let q = ui.put(
                            qr.shrink2(vec2(14.0, 6.0)),
                            egui::TextEdit::singleline(&mut st.query)
                                .frame(egui::Frame::NONE)
                                .font(body(15.0))
                                .align(egui::Align2::LEFT_CENTER)
                                .hint_text("コマンドを検索(かな・ローマ字・ID)")
                                .desired_width(f32::INFINITY),
                        );
                        q.request_focus();
                        if q.changed() {
                            st.sel = 0;
                        }
                        st::hline(ui.painter(), qr, qr.bottom() - 0.5, t.line.color());
                        egui::ScrollArea::vertical()
                            .max_height(420.0)
                            .auto_shrink([false, true])
                            .show_rows(ui, 44.0, n, |ui, range| {
                                for i in range {
                                    let r = &rows[i];
                                    let on = i == st.sel;
                                    let (rect, resp) = st::row(ui, 44.0, Sense::click());
                                    let p = ui.painter();
                                    if on {
                                        p.rect_filled(rect, 0.0, t.hover.color());
                                        p.rect_filled(
                                            Rect::from_min_size(rect.min, vec2(3.0, 44.0)),
                                            0.0,
                                            t.accent.color(),
                                        );
                                    } else if resp.hovered() {
                                        p.rect_filled(rect, 0.0, t.panel2.color());
                                    }
                                    if on && (down || up) {
                                        ui.scroll_to_rect(rect, None);
                                    }
                                    let dis = r.disabled.is_some();
                                    let a = if dis { 0.7 } else { 1.0 };
                                    let ink = if dis { t.mute.color() } else { t.ink.color() };
                                    let ic = pos2(rect.left() + 28.0, rect.center().y);
                                    icons::draw(
                                        p,
                                        &icons::for_command(&r.id, None),
                                        ic,
                                        20.0,
                                        t.ic.color().gamma_multiply(a),
                                    );
                                    let tx = rect.left() + 52.0;
                                    text(
                                        p,
                                        pos2(tx, rect.center().y - 9.0),
                                        Align2::LEFT_CENTER,
                                        &r.title,
                                        body(13.5),
                                        ink.gamma_multiply(a),
                                    );
                                    text(
                                        p,
                                        pos2(tx, rect.center().y + 9.5),
                                        Align2::LEFT_CENTER,
                                        format!("{} · {}", r.plugin, r.id),
                                        body(st::F_SM),
                                        t.mute.color(),
                                    );
                                    let right = pos2(rect.right() - 14.0, rect.center().y);
                                    if let Some(s) = palette::status(r) {
                                        let c = if dis { t.bad } else { t.warn };
                                        st::chip_right(p, right, &s, c.color());
                                    } else if let Some(k) = &r.key {
                                        let kw = text_w(p, k, mono(10.5)) + 10.0;
                                        let kr = Rect::from_min_size(pos2(right.x - kw, right.y - 8.0), vec2(kw, 16.0));
                                        st::frame(p, kr, R, t.panel.color(), Some(t.line.color()));
                                        text(p, kr.center(), Align2::CENTER_CENTER, k, mono(10.5), t.mute.color());
                                    }
                                    if resp.clicked() {
                                        run = Some(r.id.clone());
                                    }
                                }
                            });
                        let (fr, _) = ui.allocate_exact_size(vec2(w - 2.0, 28.0), Sense::hover());
                        let p = ui.painter();
                        p.rect_filled(
                            fr,
                            egui::CornerRadius {
                                nw: 0,
                                ne: 0,
                                sw: R_LG as u8 - 1,
                                se: R_LG as u8 - 1,
                            },
                            t.rib.color(),
                        );
                        st::hline(p, fr, fr.top() + 0.5, t.line.color());
                        let usable = rows.iter().filter(|r| r.disabled.is_none()).count();
                        text(
                            p,
                            pos2(fr.left() + 14.0, fr.center().y),
                            Align2::LEFT_CENTER,
                            format!(
                                "{n} 件(使える {usable} / 使えない {})   ↑↓ 選択   Enter 実行   Esc 閉じる",
                                n - usable
                            ),
                            body(st::F_SM),
                            t.mute.color(),
                        );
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

impl Shell {
    /// 開発用のアイコン一覧(`DAIDALOS_SHOTS_STEPS` の `icons` 手順で出す)。全アイコンを 40px と 16px で並べる
    pub fn icon_gallery(&mut self, ctx: &egui::Context, t: &Theme) {
        if !self.gallery {
            return;
        }
        let screen = ctx.content_rect();
        egui::Area::new(Id::unique("icon-gallery"))
            .order(egui::Order::Foreground)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                let (r, _) = ui.allocate_exact_size(screen.size(), Sense::hover());
                let p = ui.painter();
                p.rect_filled(r, 0.0, t.panel.color());
                let names: Vec<&str> = icons::all().collect();
                let (cw, ch) = (96.0, 84.0);
                let cols = ((r.width() - 20.0) / cw) as usize;
                for (i, n) in names.iter().enumerate() {
                    let (cx, cy) = ((i % cols) as f32, (i / cols) as f32);
                    let o = r.min + vec2(10.0 + cx * cw, 10.0 + cy * ch);
                    let cell = Rect::from_min_size(o, vec2(cw - 6.0, ch - 6.0));
                    st::frame(p, cell, R_SM, t.panel.color(), Some(t.line2.color()));
                    icons::draw_w(p, n, o + vec2(30.0, 24.0), 36.0, t.ic.color(), 1.3);
                    icons::draw(p, n, o + vec2(70.0, 24.0), 16.0, t.ic.color());
                    text(
                        p,
                        o + vec2((cw - 6.0) / 2.0, 58.0),
                        Align2::CENTER_CENTER,
                        n,
                        mono(9.5),
                        t.mute.color(),
                    );
                }
            });
    }
}

/// 作業領域のパネルの外側の余白(左右の隙間 `l`・`r`、上下は 3px)
pub fn work_margin(l: i8, r: i8) -> egui::Margin {
    egui::Margin {
        left: l,
        right: r,
        top: st::GAP,
        bottom: st::GAP,
    }
}

/// グループ 1 つ(`.rpanel`)。押されたコマンド ID を返す
fn ribbon_group(ui: &mut Ui, t: &Theme, g: &Group, ctxp: bool, fav: &mut Option<String>) -> Option<String> {
    let f = body(st::F_SM);
    let large: Vec<&Button> = g.buttons.iter().filter(|b| b.large).collect();
    let small: Vec<&Button> = g.buttons.iter().filter(|b| !b.large).collect();
    let cols: Vec<&[&Button]> = small.chunks(3).collect();
    let col_w: Vec<f32> = cols
        .iter()
        .map(|c| {
            c.iter()
                .map(|b| text_w(ui.painter(), &b.title, f.clone()).min(120.0) + 4.0 + 16.0 + 6.0 + 8.0 + 2.0)
                .fold(0.0, f32::max)
        })
        .collect();
    let n = large.len() + cols.len();
    let body_w =
        GROUP_PAD * 2.0 + large.len() as f32 * LABEL_W + col_w.iter().sum::<f32>() + n.saturating_sub(1) as f32;
    let title_w = text_w(ui.painter(), &g.name, body(st::F_XS)) + 16.0;
    let w = body_w.max(title_w) + 2.0;
    let h = ui.available_height();
    let (r, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    let p = ui.painter().clone();
    let (border, bg) = if ctxp {
        (t.ctxtab.color(), t.ctx_panel())
    } else {
        (t.line2.color(), t.panel.color())
    };
    st::frame(&p, r, R, bg, Some(border));
    let inner = r.shrink(1.0);
    let title = Rect::from_min_max(pos2(inner.left(), inner.bottom() - 18.0), inner.max);
    let (tbg, tink) = if ctxp {
        (t.ctxtab.color(), t.accent_ink.color())
    } else {
        (t.panel2.color(), t.mute.color())
    };
    p.rect_filled(
        title,
        egui::CornerRadius {
            nw: 0,
            ne: 0,
            sw: R as u8 - 1,
            se: R as u8 - 1,
        },
        tbg,
    );
    st::hline(&p, title, title.top() + 0.5, border);
    text(
        &p,
        title.center(),
        Align2::CENTER_CENTER,
        &g.name,
        if ctxp { bold(st::F_XS) } else { body(st::F_XS) },
        tink,
    );
    let mut click = None;
    let mut x = inner.left() + GROUP_PAD;
    let top = inner.top() + GROUP_PAD;
    let bh = inner.height() - 18.0 - GROUP_PAD;
    for b in &large {
        let br = Rect::from_min_size(pos2(x, top), vec2(LABEL_W, bh));
        let resp = ribbon_large(ui, t, b, br);
        fav_menu(&resp, &b.id, fav);
        if resp.clicked() {
            click = Some(b.id.clone());
        }
        x += LABEL_W + 1.0;
    }
    for (c, cw) in cols.iter().zip(&col_w) {
        for (i, b) in c.iter().enumerate() {
            let br = Rect::from_min_size(pos2(x, top + i as f32 * 24.0), vec2(*cw, 24.0));
            let resp = ribbon_small(ui, t, b, br);
            fav_menu(&resp, &b.id, fav);
            if resp.clicked() {
                click = Some(b.id.clone());
            }
        }
        x += cw + 1.0;
    }
    click
}

/// ボタンの右クリックメニュー(クイックアクセスへの追加・削除)
fn fav_menu(resp: &Response, id: &str, fav: &mut Option<String>) {
    resp.context_menu(|ui| {
        if ui.button("クイックアクセスに追加 / 外す").clicked() {
            *fav = Some(id.to_string());
            ui.close();
        }
    });
}

fn button_bg(ui: &Ui, t: &Theme, b: &Button, r: Rect, resp: &Response) {
    if b.disabled.is_none() && resp.hovered() {
        let fill = if resp.is_pointer_button_down_on() {
            t.pressed()
        } else {
            t.hover.color()
        };
        st::frame(ui.painter(), r, R, fill, Some(t.hover_line.color()));
    }
}

fn tooltip(resp: Response, b: &Button) -> Response {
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

fn tier_color(t: &Theme, tier: Tier) -> Color32 {
    match tier {
        Tier::Python => t.py,
        Tier::Wasm => t.wasm,
        _ => t.script,
    }
    .color()
}

/// 大ボタン(`.rb.L`): 72px 幅、上 5px、アイコン 30px、間 4px、ラベル 2 行
fn ribbon_large(ui: &mut Ui, t: &Theme, b: &Button, r: Rect) -> Response {
    let sense = if b.disabled.is_none() {
        Sense::click()
    } else {
        Sense::hover()
    };
    let resp = ui.interact(r, ui.scope_id().with(("rbL", &b.id)), sense);
    button_bg(ui, t, b, r, &resp);
    let on = b.disabled.is_none();
    let p = ui.painter();
    let ic = st::dim(t.ic.color(), on);
    let ink = st::dim(t.ink.color(), on);
    let c = pos2(r.center().x, r.top() + 5.0 + 15.0);
    icons::draw_w(p, &icons::for_command(&b.id, b.icon.as_deref()), c, 30.0, ic, 1.3);
    if let Some(tag) = tier_badge(b.tier) {
        let w = text_w(p, tag, bold(8.0)) + 4.0;
        let br = Rect::from_min_size(pos2(c.x + 15.0 + 6.0 - w, c.y + 15.0 + 3.0 - 10.0), vec2(w, 10.0));
        p.rect_filled(br, R_SM, st::dim(tier_color(t, b.tier), on));
        text(
            p,
            br.center(),
            Align2::CENTER_CENTER,
            tag,
            bold(8.0),
            t.accent_ink.color(),
        );
    }
    let f = body(st::F_SM);
    for (i, line) in st::wrap2(p, &b.title, &f, LABEL_W - 6.0).iter().enumerate() {
        text(
            p,
            pos2(r.center().x, r.top() + 5.0 + 30.0 + 4.0 + i as f32 * 14.0),
            Align2::CENTER_TOP,
            line,
            f.clone(),
            ink,
        );
    }
    tooltip(resp, b)
}

/// 小ボタン(`.rb.S`): 高さ 24px、アイコン 16px、間 6px
fn ribbon_small(ui: &mut Ui, t: &Theme, b: &Button, r: Rect) -> Response {
    let sense = if b.disabled.is_none() {
        Sense::click()
    } else {
        Sense::hover()
    };
    let resp = ui.interact(r, ui.scope_id().with(("rbS", &b.id)), sense);
    button_bg(ui, t, b, r, &resp);
    let on = b.disabled.is_none();
    let p = ui.painter();
    icons::draw(
        p,
        &icons::for_command(&b.id, b.icon.as_deref()),
        pos2(r.left() + 4.0 + 8.0, r.center().y),
        16.0,
        st::dim(t.ic.color(), on),
    );
    let f = body(st::F_SM);
    let s = st::fit(p, &b.title, &f, r.width() - 4.0 - 16.0 - 6.0 - 8.0);
    text(
        p,
        pos2(r.left() + 4.0 + 16.0 + 6.0, r.center().y),
        Align2::LEFT_CENTER,
        s,
        f,
        st::dim(t.ink.color(), on),
    );
    tooltip(resp, b)
}

/// ファイルメニューの項目(表示名・コマンド ID・引数)。`None` の ID は区切り
pub fn file_menu_items() -> Vec<(&'static str, Option<(&'static str, serde_json::Value)>)> {
    use serde_json::json;
    let mut v = vec![];
    for (n, k) in [
        ("意匠", "arch"),
        ("工場", "factory"),
        ("土木", "road"),
        ("機械", "mech"),
        ("プラント", "plant"),
        ("空", "empty"),
    ] {
        v.push((n, Some(("core.new", json!({"kind": k})))));
    }
    v.push(("", None));
    v.push(("開く…", Some(("core.open", serde_json::Value::Null))));
    v.push(("保存", Some(("core.save", serde_json::Value::Null))));
    v.push(("名前を付けて保存…", Some(("core.saveas", serde_json::Value::Null))));
    v.push(("", None));
    for (n, id) in [
        ("IFC を書き出す…", "io.ifc"),
        ("DXF を書き出す…", "io.dxf"),
        ("glTF を書き出す…", "io.gltf"),
        ("図面一式を書き出す…", "io.drawings"),
    ] {
        v.push((n, Some((id, serde_json::Value::Null))));
    }
    v
}

impl Shell {
    /// 未保存の変更を捨てる操作は確認してから実行する
    pub fn request(&mut self, id: &str, args: serde_json::Value) {
        if matches!(id, "core.new" | "core.open") && self.app.unsaved() {
            self.confirm = Some((id.into(), args));
        } else if args.is_null() {
            self.run(id);
        } else {
            self.run_args(id, args);
        }
    }

    pub fn file_menu_ui(&mut self, ctx: &egui::Context) {
        let mut act: Option<(String, serde_json::Value)> = None;
        let mut help = false;
        if self.file_menu {
            let r = egui::Area::new(Id::unique("file_menu"))
                .order(egui::Order::Foreground)
                .fixed_pos(pos2(0.0, TITLE_H))
                .show(ctx, |ui| {
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        ui.set_min_width(190.0);
                        ui.label("新規プロジェクト");
                        let mut samples_done = false;
                        for (name, a) in file_menu_items() {
                            // 新規の項目の次に、サンプル(examples/index.toml)を並べる
                            if !samples_done && a.is_none() {
                                samples_done = true;
                                ui.separator();
                                ui.label("サンプルを開く");
                                for s in &self.samples {
                                    if ui.button(format!("   {}", s.title)).clicked() {
                                        act = Some(("core.sample".into(), serde_json::json!({"id": s.id})));
                                    }
                                }
                            }
                            match a {
                                None => {
                                    ui.separator();
                                }
                                Some((id, args)) => {
                                    let label = if id == "core.new" {
                                        format!("   {name}")
                                    } else {
                                        name.to_string()
                                    };
                                    if ui.button(label).clicked() {
                                        act = Some((id.into(), args));
                                    }
                                }
                            }
                        }
                        ui.separator();
                        if ui.button("操作のヘルプ").clicked() {
                            help = true;
                        }
                    });
                });
            if act.is_some()
                || help
                || (ctx.input(|i| i.pointer.any_click()) && !r.response.contains_pointer() && !r.response.clicked())
            {
                // 開いた直後のクリック(アプリボタン)では閉じない
                if act.is_some() || help || ctx.input(|i| i.pointer.interact_pos().is_some_and(|p| p.y > TITLE_H)) {
                    self.file_menu = false;
                }
            }
        }
        if help {
            self.help_open = true;
        }
        if let Some((id, args)) = act {
            self.request(&id, args);
        }
        if self.ctx_demo {
            egui::Window::new("右クリックメニュー(中身)")
                .anchor(Align2::CENTER_CENTER, [0.0, -200.0])
                .show(ctx, |ui| {
                    for (_, title, ok) in crate::viewport::context_items(&self.rb) {
                        ui.add_enabled(ok, egui::Button::new(title));
                    }
                    ui.separator();
                    for l in ["選択を隠す(H)", "選択だけを表示(I)", "隠したものを戻す(U)"] {
                        let _ = ui.button(l);
                    }
                });
        }
        if self.help_open {
            let mut open = true;
            egui::Window::new("操作のヘルプ")
                .open(&mut open)
                .collapsible(false)
                .show(ctx, |ui| {
                    for l in daidalos_viewer::HELP_LINES {
                        ui.label(l);
                    }
                });
            self.help_open = open;
        }
        if let Some((id, args)) = self.confirm.clone() {
            let mut done = false;
            egui::Window::new("未保存の変更があります")
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.label("今のモデルには保存していない変更があります。破棄して続けますか?");
                    ui.horizontal(|ui| {
                        if ui.button("破棄して続ける").clicked() {
                            done = true;
                            if args.is_null() {
                                self.run(&id);
                            } else {
                                self.run_args(&id, args.clone());
                            }
                        }
                        if ui.button("先に保存").clicked() {
                            done = true;
                            self.run("core.save");
                        }
                        if ui.button("キャンセル").clicked() {
                            done = true;
                        }
                    });
                });
            if done {
                self.confirm = None;
            }
        }
    }
}

/// オプションバーの入力欄(`option = true` の引数)。値は `opts` に入り、次の配置の引数になる
fn option_widgets(
    ui: &mut Ui,
    args: &[daidalos_command::Arg],
    cands: &[Vec<String>],
    opts: &mut serde_json::Map<String, serde_json::Value>,
) {
    use daidalos_command::ArgType;
    for (a, c) in args.iter().zip(cands) {
        ui.label(if a.title.is_empty() { &a.name } else { &a.title });
        let mut cur = opts
            .get(&a.name)
            .map(|v| v.as_str().map_or(v.to_string(), String::from))
            .unwrap_or_default();
        let before = cur.clone();
        let choices: Vec<String> = if a.choices.is_empty() {
            c.clone()
        } else {
            a.choices.clone()
        };
        if choices.is_empty() {
            ui.add(egui::TextEdit::singleline(&mut cur).desired_width(56.0));
        } else {
            egui::ComboBox::from_id_salt(("opt", &a.name))
                .selected_text(if cur.is_empty() { "既定" } else { cur.as_str() })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut cur, String::new(), "既定");
                    for x in &choices {
                        ui.selectable_value(&mut cur, x.clone(), x);
                    }
                });
        }
        if cur != before {
            let t = cur.trim();
            if t.is_empty() {
                opts.remove(&a.name);
            } else {
                let v = match a.ty {
                    ArgType::Number => t.parse::<f64>().ok().map(|x| serde_json::json!(x)),
                    ArgType::Integer => t.parse::<i64>().ok().map(|x| serde_json::json!(x)),
                    _ => Some(serde_json::json!(t)),
                };
                if let Some(v) = v {
                    opts.insert(a.name.clone(), v);
                }
            }
        }
        ui.add_space(8.0);
    }
}
