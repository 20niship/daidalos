//! パース・日照・結果カラーマップの画面: Sun Settings ダイアログ、レンダーパネル(品質・解像度・照明・背景・露出・進捗)、カラーマップ設定。
//! 設定はビューの `ViewExt.render` / `ViewExt.result` に持つ(ビューごとに保存・テンプレートで共有できる)。

use daidalos_view::{ColorScale, Palette};
use egui::{Context, Ui};
use serde_json::json;

use crate::app::Shell;

#[derive(Default)]
pub struct RenderUi {
    pub sun: bool,
    pub panel: bool,
    pub cmap: bool,
    pub cmap_reset: bool,
    /// 荷重ケースの組合せ係数 [G, P, K] × 3(None は既定)
    pub combo: Option<[[f64; 3]; 3]>,
}

pub const PLACES: [(&str, f64, f64); 5] = [
    ("東京", 35.68, 139.77),
    ("大阪", 34.69, 135.50),
    ("札幌", 43.06, 141.35),
    ("福岡", 33.59, 130.40),
    ("那覇", 26.21, 127.68),
];

/// 品質の既定(サンプル数)
pub fn quality_spp(q: &str) -> u32 {
    match q {
        "Draft" => 8,
        "高" => 128,
        "最高" => 512,
        _ => 32,
    }
}

impl Shell {
    pub fn render_dialogs(&mut self, ctx: &Context) {
        self.sun_dialog(ctx);
        self.render_panel(ctx);
        self.cmap_dialog(ctx);
        self.sync_sun();
    }

    /// 日照の表示(向き・影・サンパス)を 3D のビューに反映する
    pub fn sync_sun(&mut self) {
        let r = &self.app.view.ext.render;
        self.app.view.sun = (r.shadow || r.sunpath).then(|| r.sun_view());
    }

    fn sun_dialog(&mut self, ctx: &Context) {
        if !self.ru.sun {
            return;
        }
        let mut open = true;
        let mut r = self.app.view.ext.render.clone();
        let mut apply = false;
        egui::Window::new("Sun Settings(日照設定)")
            .collapsible(false)
            .anchor(egui::Align2::RIGHT_TOP, [-330.0, 90.0])
            .open(&mut open)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    for m in ["静止", "一日", "複数日", "照明"] {
                        ui.selectable_value(&mut r.sun_mode, m.to_string(), m);
                    }
                });
                ui.separator();
                egui::Grid::new("sun").num_columns(2).show(ui, |ui| {
                    ui.label("場所");
                    egui::ComboBox::from_id_salt("place")
                        .selected_text(
                            PLACES
                                .iter()
                                .find(|p| (p.1, p.2) == (r.lat, r.lon))
                                .map_or("(任意)", |p| p.0),
                        )
                        .show_ui(ui, |ui| {
                            for (n, la, lo) in PLACES {
                                if ui.selectable_label((r.lat, r.lon) == (la, lo), n).clicked() {
                                    (r.lat, r.lon) = (la, lo);
                                }
                            }
                        });
                    ui.end_row();
                    ui.label("緯度 / 経度");
                    ui.horizontal(|ui| {
                        ui.add(egui::DragValue::new(&mut r.lat).range(-90.0..=90.0).speed(0.05));
                        ui.add(egui::DragValue::new(&mut r.lon).range(-180.0..=180.0).speed(0.05));
                    });
                    ui.end_row();
                    ui.label("日付");
                    ui.horizontal(|ui| {
                        ui.add(egui::DragValue::new(&mut r.month).range(1..=12).suffix(" 月"));
                        ui.add(egui::DragValue::new(&mut r.day).range(1..=31).suffix(" 日"));
                    });
                    ui.end_row();
                    ui.label("時刻");
                    ui.add(egui::Slider::new(&mut r.hour, 0.0..=23.9).suffix(" 時"));
                    ui.end_row();
                });
                ui.horizontal(|ui| {
                    ui.label("プリセット");
                    for (n, m, d, h) in [
                        ("冬至 12 時", 12, 21, 12.0),
                        ("冬至 8 時", 12, 21, 8.0),
                        ("夏至 12 時", 6, 21, 12.0),
                        ("春秋分 12 時", 3, 21, 12.0),
                    ] {
                        if ui.small_button(n).clicked() {
                            (r.month, r.day, r.hour) = (m, d, h);
                        }
                    }
                });
                ui.separator();
                ui.checkbox(&mut r.shadow, "影を表示(太陽の向きで照らし、地面に影の輪郭)");
                ui.checkbox(&mut r.sunpath, "サンパスを表示");
                ui.separator();
                if ui
                    .button("レンダリングに適用")
                    .on_hover_text("パースの日時・場所(rd.sun)に反映")
                    .clicked()
                {
                    apply = true;
                }
            });
        let changed = r != self.app.view.ext.render;
        self.app.view.ext.render = r.clone();
        if changed {
            self.persist_view();
        }
        if apply {
            self.run_args(
                "rd.sun",
                json!({"month": r.month, "day": r.day, "hour": r.hour, "lat": r.lat, "lon": r.lon}),
            );
        }
        self.ru.sun = open;
    }

    fn render_panel(&mut self, ctx: &Context) {
        if !self.ru.panel {
            return;
        }
        let mut open = true;
        let mut r = self.app.view.ext.render.clone();
        let p = self.app.render.progress();
        let (mut start, mut cancel, mut export) = (false, false, false);
        egui::Window::new("レンダー")
            .collapsible(false)
            .anchor(egui::Align2::RIGHT_TOP, [-330.0, 300.0])
            .open(&mut open)
            .show(ctx, |ui| {
                egui::Grid::new("rp").num_columns(2).show(ui, |ui| {
                    ui.label("品質");
                    egui::ComboBox::from_id_salt("q")
                        .selected_text(format!("{}({} spp)", r.quality, quality_spp(&r.quality)))
                        .show_ui(ui, |ui| {
                            for q in ["Draft", "標準", "高", "最高"] {
                                ui.selectable_value(&mut r.quality, q.to_string(), q);
                            }
                        });
                    ui.end_row();
                    ui.label("解像度");
                    ui.horizontal(|ui| {
                        ui.add(egui::DragValue::new(&mut r.width).range(16..=7680));
                        ui.label("×");
                        ui.add(egui::DragValue::new(&mut r.height).range(16..=4320));
                    });
                    ui.end_row();
                    ui.label("照明");
                    egui::ComboBox::from_id_salt("l")
                        .selected_text(&r.lighting)
                        .show_ui(ui, |ui| {
                            for l in ["太陽のみ", "太陽と空", "人工"] {
                                ui.selectable_value(&mut r.lighting, l.to_string(), l);
                            }
                        });
                    ui.end_row();
                    ui.label("背景");
                    egui::ComboBox::from_id_salt("b")
                        .selected_text(&r.background)
                        .show_ui(ui, |ui| {
                            for l in ["空", "単色", "透明"] {
                                ui.selectable_value(&mut r.background, l.to_string(), l);
                            }
                        });
                    ui.end_row();
                    ui.label("露出");
                    ui.add(egui::Slider::new(&mut r.exposure, 0.2..=4.0));
                    ui.end_row();
                });
                ui.horizontal(|ui| {
                    if ui.button("日照設定...").clicked() {
                        self.ru.sun = true;
                    }
                    if ui
                        .add_enabled(!p.running, egui::Button::new("レンダリング開始"))
                        .clicked()
                    {
                        start = true;
                    }
                    if ui.add_enabled(p.running, egui::Button::new("中止")).clicked() {
                        cancel = true;
                    }
                    if ui.button("書き出し...").clicked() {
                        export = true;
                    }
                });
                let f = if p.spp_total > 0 {
                    p.spp_done as f32 / p.spp_total as f32
                } else {
                    0.0
                };
                ui.add(egui::ProgressBar::new(f).text(format!(
                    "{} {} / {} spp  {:.1} 秒",
                    if p.running { "計算中" } else { "待機" },
                    p.spp_done,
                    p.spp_total,
                    p.seconds
                )));
            });
        let changed = r != self.app.view.ext.render;
        self.app.view.ext.render = r.clone();
        if changed {
            self.persist_view();
        }
        if start {
            // 露出・空は rd.env、品質・解像度は開始の引数で渡す
            self.run_args(
                "rd.env",
                json!({"exposure": r.exposure, "width": r.width, "height": r.height, "spp": quality_spp(&r.quality)}),
            );
            self.run_args("rd.start", json!({}));
        }
        if cancel {
            self.app.render.cancel();
        }
        if export {
            self.run("rd.export");
        }
        self.ru.panel = open;
    }

    /// 結果カラーマップの設定(パレット・範囲・段数・反転)。ビューごとに保存する
    fn cmap_dialog(&mut self, ctx: &Context) {
        if !self.ru.cmap {
            return;
        }
        let mut open = true;
        let mut s = self.app.view.ext.result.clone().unwrap_or_else(ColorScale::ratio);
        egui::Window::new("結果のカラーマップ")
            .collapsible(false)
            .anchor(egui::Align2::RIGHT_TOP, [-330.0, 560.0])
            .open(&mut open)
            .show(ctx, |ui| {
                if self.ws_id == "struct" {
                    self.struct_body(ui);
                    ui.separator();
                }
                self.cmap_body(ui, &mut s);
            });
        // 触っていなければ None のまま(機能ごとの既定の範囲・色を使う)
        if self.ru.cmap_reset {
            self.ru.cmap_reset = false;
            self.app.view.ext.result = None;
            self.persist_view();
        } else if self.app.view.ext.result.as_ref().unwrap_or(&ColorScale::ratio()) != &s {
            self.app.view.ext.result = Some(s);
            self.persist_view();
        }
        self.ru.cmap = open;
    }

    /// 構造: 軸組図の色分け(検定比 / 変位 / M図)・表示する荷重ケース・組合せ係数表(編集して骨組解析を再実行)
    fn struct_body(&mut self, ui: &mut Ui) {
        let (show, case) = {
            let v = self.app.struct_view.lock().expect("lock");
            (v.show.clone(), v.case)
        };
        ui.horizontal(|ui| {
            ui.label("色分け");
            for m in ["検定比", "変位", "M図"] {
                if ui.selectable_label(show == m, m).clicked() {
                    self.run_args("struct.view", json!({"show": m}));
                    self.app.plan = None;
                }
            }
        });
        let mut combo = self
            .ru
            .combo
            .unwrap_or([[1.0, 1.0, 0.0], [1.0, 1.0, 1.0], [1.0, 1.0, -1.0]]);
        ui.label("荷重ケースの組合せ(係数 × 固定 G・積載 P・地震 K)");
        egui::Grid::new("combo").striped(true).show(ui, |ui| {
            for h in ["表示", "ケース", "G", "P", "K"] {
                ui.strong(h);
            }
            ui.end_row();
            for (i, name) in daidalos_struct::CASES.iter().enumerate() {
                if ui.radio(case == i, "").clicked() {
                    self.run_args("struct.view", json!({"case": i.to_string()}));
                    self.app.plan = None;
                }
                ui.label(*name);
                for c in &mut combo[i] {
                    ui.add(egui::DragValue::new(c).speed(0.05).range(-3.0..=3.0));
                }
                ui.end_row();
            }
        });
        self.ru.combo = Some(combo);
        if ui.button("この係数で骨組解析 → 断面検定").clicked() {
            self.run_args("struct.frame", json!({"combo": combo}));
            self.run_args("struct.check", json!({}));
            self.app.plan = None;
        }
    }

    fn cmap_body(&mut self, ui: &mut Ui, s: &mut ColorScale) {
        egui::Grid::new("cm").num_columns(2).show(ui, |ui| {
            ui.label("パレット");
            egui::ComboBox::from_id_salt("pal")
                .selected_text(s.palette.name())
                .show_ui(ui, |ui| {
                    for p in Palette::ALL {
                        ui.selectable_value(&mut s.palette, p, p.name());
                    }
                });
            ui.end_row();
            ui.label("最小 / 最大");
            ui.horizontal(|ui| {
                ui.add(egui::DragValue::new(&mut s.min).speed(0.01));
                ui.add(egui::DragValue::new(&mut s.max).speed(0.01));
            });
            ui.end_row();
            ui.label("段数(0 = 連続)");
            ui.add(egui::DragValue::new(&mut s.steps).range(0..=16));
            ui.end_row();
            ui.label("タイトル / 単位");
            ui.horizontal(|ui| {
                ui.text_edit_singleline(&mut s.title);
                ui.add(egui::TextEdit::singleline(&mut s.unit).desired_width(40.0));
            });
            ui.end_row();
        });
        ui.checkbox(&mut s.reverse, "反転");
        if ui.button("既定に戻す").clicked() {
            self.ru.cmap_reset = true;
        }
    }
}
