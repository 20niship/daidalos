//! M5 の UI シェル(枠だけ)。中央のビューポートは viewer の `App` と `daidalos-render` を流用する。

use crate::{layout, theme};
use daidalos_render::{Gpu, Renderer};
use daidalos_viewer::{App, Button, Input};
use eframe::egui_wgpu::RenderState;
use egui::{Color32, Event, Frame, Key, Margin, Panel, RichText, Sense, load::SizedTexture};
use layout::{ACTIVITY, BOTTOM_RANGE, RIGHT_RANGE, SIDE_RANGE, Settings};
use theme::{Theme, Themes};

const TITLE_H: f32 = 34.0;
const STATUS_H: f32 = 22.0;
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

/// ビューポートの描画先。egui には sRGB 変換なしの見え方(Rgba8Unorm)で渡す
struct Target {
    tex: wgpu::Texture,
    view: wgpu::TextureView,
    id: egui::TextureId,
    size: (u32, u32),
}

struct Shell {
    rs: RenderState,
    r: Renderer,
    app: App,
    target: Option<Target>,
    dragging: bool,
    mods: (bool, bool),
    settings: Settings,
    saved: Settings,
    themes: Themes,
    theme: Theme,
}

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

impl Shell {
    fn new(cc: &eframe::CreationContext<'_>) -> Shell {
        let rs = cc.wgpu_render_state.clone().expect("wgpu で動かす");
        let gpu = Gpu {
            instance: rs.instance.clone(),
            adapter: rs.adapter.clone(),
            device: rs.device.clone(),
            queue: rs.queue.clone(),
        };
        let r = Renderer::new(&gpu, FORMAT);
        let mut app = App::factory2((1280, 720));
        app.overlay = false;
        let settings = Settings::load(&layout::settings_path());
        let themes = Themes::load(&layout::config_dir());
        let theme = themes.get(&settings.theme).clone();
        theme::install_fonts(&cc.egui_ctx);
        cc.egui_ctx.set_visuals(theme.visuals());
        Shell {
            rs,
            r,
            app,
            target: None,
            dragging: false,
            mods: (false, false),
            saved: settings.clone(),
            settings,
            themes,
            theme,
        }
    }

    fn save_if_changed(&mut self) {
        if self.settings != self.saved {
            if let Err(e) = self.settings.save(&layout::settings_path()) {
                eprintln!("設定を保存できません: {e}");
            }
            self.saved = self.settings.clone();
        }
    }

    fn set_theme(&mut self, ctx: &egui::Context, name: &str) {
        self.theme = self.themes.get(name).clone();
        self.settings.theme = self.theme.name.clone();
        ctx.set_visuals(self.theme.visuals());
        self.save_if_changed();
    }

    /// 物理ピクセルの大きさに合わせて描画先を作り直す
    fn ensure_target(&mut self, size: (u32, u32)) {
        if self.target.as_ref().is_some_and(|t| t.size == size) {
            return;
        }
        let mut renderer = self.rs.renderer.write();
        if let Some(old) = self.target.take() {
            renderer.free_texture(&old.id);
            old.tex.destroy();
        }
        let tex = self.rs.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("ビューポート"),
            size: wgpu::Extent3d {
                width: size.0,
                height: size.1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[wgpu::TextureFormat::Rgba8Unorm],
        });
        let view = tex.create_view(&Default::default());
        let raw = tex.create_view(&wgpu::TextureViewDescriptor {
            format: Some(wgpu::TextureFormat::Rgba8Unorm),
            ..Default::default()
        });
        let id = renderer.register_native_texture(&self.rs.device, &raw, wgpu::FilterMode::Linear);
        self.target = Some(Target { tex, view, id, size });
        self.app.event(Input::Resize(size.0, size.1));
    }

    /// egui の入力をビューアの `Input` にして渡す。座標はビューポート左上からの物理ピクセル
    fn viewport(&mut self, ui: &mut egui::Ui) {
        let (rect, resp) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        let ppp = ui.ctx().pixels_per_point();
        let px = |v: f32| (v * ppp).round().max(1.0) as u32;
        self.ensure_target((px(rect.width()), px(rect.height())));
        let rel = |p: egui::Pos2| ((p.x - rect.min.x) * ppp) as f64;
        let rel_y = |p: egui::Pos2| ((p.y - rect.min.y) * ppp) as f64;

        let keys_ok = !ui.ctx().egui_wants_keyboard_input();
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

        if let Some(t) = &self.target {
            self.app.frame(&mut self.r, &t.view);
            let img = SizedTexture::new(t.id, rect.size());
            egui::Image::new(img).paint_at(ui, rect);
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

fn pane(ui: &mut egui::Ui, t: &Theme, title: &str) {
    ui.add_space(6.0);
    ui.label(RichText::new(title).small().color(t.mute.color()));
}

impl eframe::App for Shell {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let t = self.theme.clone();
        let fill = |c: theme::Rgb| Frame::new().fill(c.color());
        let mut next_theme = None;

        Panel::top("title")
            .exact_size(TITLE_H)
            .frame(fill(t.chrome))
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    let (r, _) = ui.allocate_exact_size(egui::vec2(46.0, TITLE_H), Sense::hover());
                    ui.painter().rect_filled(r, 0.0, t.accent.color());
                    ui.painter().text(
                        r.center(),
                        egui::Align2::CENTER_CENTER,
                        "D",
                        egui::FontId::proportional(16.0),
                        t.accent_ink.color(),
                    );
                    ui.label(RichText::new(format!("Daidalos — {}", self.app.title)).color(t.chrome_ink.color()));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add_space(8.0);
                        if ui
                            .button(RichText::new(format!("テーマ: {}", t.name)).color(t.chrome_ink.color()))
                            .on_hover_text("クリックでテーマを切り替える(dark / light / themes/*.toml)")
                            .clicked()
                        {
                            next_theme = Some(self.themes.next(&t.name).to_string());
                        }
                    });
                });
            });
        Panel::bottom("status")
            .exact_size(STATUS_H)
            .frame(fill(t.chrome).inner_margin(Margin::symmetric(8, 0)))
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.label(RichText::new(&self.app.status).small().color(t.chrome_mute.color()));
                });
            });
        Panel::left("activity")
            .exact_size(ACTIVITY)
            .resizable(false)
            .frame(fill(t.chrome))
            .show(ui, |_| {});
        let side = Panel::left("side")
            .default_size(self.settings.layout.side)
            .size_range(SIDE_RANGE.0..=SIDE_RANGE.1)
            .resizable(true)
            .frame(fill(t.panel).inner_margin(Margin::same(8)))
            .show(ui, |ui| pane(ui, &t, "サイドパネル"));
        let right = Panel::right("props")
            .default_size(self.settings.layout.right)
            .size_range(RIGHT_RANGE.0..=RIGHT_RANGE.1)
            .resizable(true)
            .frame(fill(t.panel).inner_margin(Margin::same(8)))
            .show(ui, |ui| pane(ui, &t, "プロパティ"));
        let bottom = Panel::bottom("bottom")
            .default_size(self.settings.layout.bottom)
            .size_range(BOTTOM_RANGE.0..=BOTTOM_RANGE.1)
            .resizable(true)
            .frame(fill(t.panel).inner_margin(Margin::same(8)))
            .show(ui, |ui| pane(ui, &t, "ジョブ・ログ"));
        egui::CentralPanel::default()
            .frame(Frame::new().fill(Color32::BLACK))
            .show(ui, |ui| self.viewport(ui));

        // 境界をつかんでいる間は保存せず、離したときに 1 回だけ書く
        self.settings.layout = layout::Layout {
            side: side.response.rect.width(),
            right: right.response.rect.width(),
            bottom: bottom.response.rect.height(),
        };
        if !ctx.input(|i| i.pointer.any_down()) {
            self.save_if_changed();
        }
        if let Some(n) = next_theme {
            self.set_theme(&ctx, &n);
        }
    }
}

pub fn run() -> eframe::Result {
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1600.0, 1000.0])
            .with_title("Daidalos"),
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };
    eframe::run_native("daidalos-desktop", opts, Box::new(|cc| Ok(Box::new(Shell::new(cc)))))
}
