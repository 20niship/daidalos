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
    /// 荷重ケースの組合せ(名前と係数 [G, P, K]。None は既定)
    pub combo: Option<daidalos_struct::Combo>,
    /// 変形図の自動倍率の控え((荷重ケース, 倍率))。解析し直すと消す
    pub deform_auto: Option<(usize, f64)>,
    /// ウォークスルーの再生(再生中か・今の時刻 秒)
    pub walk_play: bool,
    pub walk_sec: f64,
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
        self.material_browser(ctx);
        self.cmap_dialog(ctx);
        self.sync_sun();
        self.sync_deform(ctx);
        self.sync_walk(ctx);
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
        let mut walk_cmds: Vec<serde_json::Value> = Vec::new();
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
                    if ui.button("マテリアル...").clicked() {
                        self.mat.open = true;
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
                ui.checkbox(&mut r.frame, "撮影範囲の枠(解像度の縦横比でクロップ)を3Dに重ねる");
                egui::CollapsingHeader::new("ウォークスルー")
                    .default_open(true)
                    .show(ui, |ui| {
                        walk_cmds = self.walk_body(ui);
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
        for a in walk_cmds {
            self.run_args("rd.walkkey", a);
        }
        if start {
            // 露出・空は rd.env、品質・解像度は開始の引数で渡す
            self.run_args(
                "rd.env",
                json!({"exposure": r.exposure, "width": r.width, "height": r.height, "spp": quality_spp(&r.quality), "lighting": r.lighting, "background": r.background}),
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
        // 表の初期値: 解析済みのケース名から(標準プリセットにある名前はその係数)
        let mut combo = self.ru.combo.clone().unwrap_or_else(|| {
            let known: Vec<_> = daidalos_struct::PRESETS
                .iter()
                .filter_map(|p| daidalos_struct::preset(p))
                .flatten()
                .collect();
            daidalos_struct::case_names(&self.app.doc)
                .into_iter()
                .map(|n| {
                    let k = known.iter().find(|c| c.0 == n).map_or([1.0, 1.0, 0.0], |c| c.1);
                    (n, k)
                })
                .collect()
        });
        ui.horizontal(|ui| {
            ui.label("プリセット");
            for p in daidalos_struct::PRESETS {
                if ui.small_button(p).clicked() {
                    combo = daidalos_struct::preset(p).unwrap_or_default();
                }
            }
        });
        ui.label(
            "荷重ケースの組合せ(係数 × 固定 G・積載 P・地震 K。名前が「長期」で始まるケースは長期の許容応力度で検定)",
        );
        let mut del = None;
        egui::Grid::new("combo").striped(true).show(ui, |ui| {
            for h in ["表示", "ケース名", "G", "P", "K", ""] {
                ui.strong(h);
            }
            ui.end_row();
            for (i, (name, k)) in combo.iter_mut().enumerate() {
                if ui.radio(case == i, "").clicked() {
                    self.run_args("struct.view", json!({"case": i.to_string()}));
                    self.app.plan = None;
                }
                ui.add_sized([170.0, 18.0], egui::TextEdit::singleline(name));
                for c in k.iter_mut() {
                    ui.add(egui::DragValue::new(c).speed(0.05).range(-3.0..=3.0));
                }
                if ui.small_button("削除").clicked() {
                    del = Some(i);
                }
                ui.end_row();
            }
        });
        if let Some(i) = del.filter(|_| combo.len() > 1) {
            combo.remove(i);
        }
        if ui.button("ケースを追加").clicked() {
            combo.push((format!("ケース{}", combo.len() + 1), [1.0, 1.0, 0.0]));
        }
        let rows: Vec<_> = combo
            .iter()
            .map(|(n, k)| json!({"name": n, "g": k[0], "p": k[1], "k": k[2]}))
            .collect();
        self.ru.combo = Some(combo);
        if ui.button("この組合せで骨組解析 → 断面検定").clicked() {
            self.run_args("struct.frame", json!({"combo": rows}));
            self.run_args("struct.check", json!({}));
            self.ru.deform_auto = None;
            self.app.plan = None;
        }
        ui.separator();
        let (mut deform, mut scale, mut anim) = {
            let v = self.app.struct_view.lock().expect("lock");
            (v.deform, v.deform_scale, v.anim)
        };
        let auto = self.deform_auto(case);
        let before = (deform, scale, anim);
        ui.horizontal(|ui| {
            ui.checkbox(&mut deform, "3D に変形図を重ねる");
            ui.label("倍率");
            ui.add(
                egui::DragValue::new(&mut scale)
                    .speed(1.0)
                    .range(0.0..=1e6)
                    .suffix(" 倍"),
            )
            .on_hover_text("0 は自動");
            ui.label(format!("(自動 {auto:.0} 倍)"));
            ui.checkbox(&mut anim, "アニメーション");
        });
        if (deform, scale, anim) != before {
            self.run_args(
                "struct.view",
                json!({"deform": deform, "deform_scale": scale, "anim": anim}),
            );
        }
    }

    /// ウォークスルーの再生バーとキーフレーム表。キーフレームの値は DragValue のドラッグで直す(離したとき 1 回だけ `rd.walkkey` を出す)
    fn walk_body(&mut self, ui: &mut Ui) -> Vec<serde_json::Value> {
        let mut cmds = Vec::new();
        let w = daidalos_rd::walkthrough(&self.app.doc).map(|x| x.1).unwrap_or_default();
        if w.keys.len() < 2 {
            ui.label("平面図で「ウォークスルー経路」を2点以上クリックすると、ここで再生・編集できます。");
            return cmds;
        }
        let dur = w.duration();
        ui.horizontal(|ui| {
            if ui.button(if self.ru.walk_play { "一時停止" } else { "再生" }).clicked() {
                self.ru.walk_play = !self.ru.walk_play;
                if self.ru.walk_sec >= dur {
                    self.ru.walk_sec = 0.0;
                }
            }
            if ui.button("先頭へ").clicked() {
                self.ru.walk_sec = 0.0;
            }
            if ui
                .add(
                    egui::Slider::new(&mut self.ru.walk_sec, 0.0..=dur)
                        .suffix(" 秒")
                        .fixed_decimals(1),
                )
                .changed()
            {
                self.ru.walk_play = false;
            }
            ui.label(format!("/ {dur:.1} 秒・{:.0} m", w.length()));
        });
        let timed = w.times.len() == w.keys.len();
        let times: Vec<f64> = if timed {
            w.times.clone()
        } else {
            let mut acc = 0.0;
            (0..w.keys.len())
                .map(|k| {
                    if k > 0 {
                        acc += (0..3)
                            .map(|c| (w.keys[k][c] - w.keys[k - 1][c]).powi(2))
                            .sum::<f64>()
                            .sqrt()
                            / daidalos_rd::WALK_SPEED;
                    }
                    acc
                })
                .collect()
        };
        egui::Grid::new("walk-keys").striped(true).show(ui, |ui| {
            for h in ["#", "x m", "y m", "高さ m", "時刻 秒", ""] {
                ui.strong(h);
            }
            ui.end_row();
            for (i, k) in w.keys.iter().enumerate() {
                ui.label((i + 1).to_string());
                let mut v = [k[0], k[1], k[2], times[i]];
                let mut sent = false;
                for (c, name) in ["x0", "y0", "offset", "time"].into_iter().enumerate() {
                    let r = ui.add(egui::DragValue::new(&mut v[c]).speed(if c == 3 { 0.1 } else { 0.05 }));
                    if r.drag_stopped() || (r.changed() && !r.dragged()) {
                        cmds.push(json!({"index": i, name: v[c]}));
                        sent = true;
                    }
                }
                let _ = sent;
                if ui.small_button("削除").clicked() {
                    cmds.push(json!({"index": i, "delete": true}));
                }
                ui.end_row();
            }
        });
        cmds
    }

    /// 再生中のウォークスルーのカメラを 3D のビューに当てる
    fn sync_walk(&mut self, ctx: &Context) {
        if !self.ru.panel {
            self.ru.walk_play = false;
            return;
        }
        let Some((_, w)) = daidalos_rd::walkthrough(&self.app.doc) else {
            return;
        };
        if w.keys.len() < 2 {
            return;
        }
        if self.ru.walk_play {
            self.ru.walk_sec += ctx.input(|i| i.stable_dt) as f64;
            if self.ru.walk_sec >= w.duration() {
                self.ru.walk_sec = w.duration();
                self.ru.walk_play = false;
            }
            ctx.request_repaint();
            if let Some((pos, target)) = w.pose_at(self.ru.walk_sec) {
                let cam = daidalos_rd::camera_view(pos, target, 28.0).camera;
                self.app.view.camera = cam;
            }
        }
    }

    /// 撮影範囲の枠: 解像度の縦横比で 3D の中を切り抜き、外側を暗くする。視野角と解像度を枠の隅に出す
    pub fn crop_frame(&self, painter: &egui::Painter, rect: egui::Rect) {
        let r = &self.app.view.ext.render;
        if !r.frame || r.height == 0 {
            return;
        }
        let asp = r.width as f32 / r.height as f32;
        let mut size = rect.size();
        if size.x / size.y > asp {
            size.x = size.y * asp;
        } else {
            size.y = size.x / asp;
        }
        let f = egui::Rect::from_center_size(rect.center(), size * 0.96);
        let dim = egui::Color32::from_black_alpha(110);
        for part in [
            egui::Rect::from_min_max(rect.min, egui::pos2(rect.max.x, f.min.y)),
            egui::Rect::from_min_max(egui::pos2(rect.min.x, f.max.y), rect.max),
            egui::Rect::from_min_max(egui::pos2(rect.min.x, f.min.y), egui::pos2(f.min.x, f.max.y)),
            egui::Rect::from_min_max(egui::pos2(f.max.x, f.min.y), egui::pos2(rect.max.x, f.max.y)),
        ] {
            painter.rect_filled(part, 0.0, dim);
        }
        painter.rect_stroke(
            f,
            0.0,
            egui::Stroke::new(1.5, egui::Color32::from_rgb(255, 190, 60)),
            egui::StrokeKind::Inside,
        );
        let fov = self.app.view.camera.fov_y.to_degrees();
        painter.text(
            f.left_top() + egui::vec2(6.0, 4.0),
            egui::Align2::LEFT_TOP,
            format!("FOV {fov:.0}°  {}×{}", r.width, r.height),
            egui::FontId::proportional(12.0),
            egui::Color32::from_rgb(255, 210, 120),
        );
    }

    /// 変形図の自動倍率(荷重ケースごとに控える)
    fn deform_auto(&mut self, case: usize) -> f64 {
        match self.ru.deform_auto {
            Some((c, s)) if c == case => s,
            _ => {
                let s = daidalos_struct::auto_deform_scale(&self.app.doc, case);
                self.ru.deform_auto = Some((case, s));
                s
            }
        }
    }

    /// 変形図を 3D のビューに重ねる(アニメーションは時間で ±1 に往復)
    fn sync_deform(&mut self, ctx: &Context) {
        let (on, case, scale, anim) = {
            let v = self.app.struct_view.lock().expect("lock");
            (v.deform, v.case, v.deform_scale, v.anim)
        };
        if !on {
            self.app.view.lines3d.clear();
            return;
        }
        let mut k = if scale > 0.0 { scale } else { self.deform_auto(case) };
        if anim {
            k *= (ctx.input(|i| i.time) * 3.0).sin();
            ctx.request_repaint();
        }
        let (lines, _) = daidalos_struct::deformed(&self.app.doc, case, k, self.app.view.ext.result.as_ref());
        self.app.view.lines3d = lines;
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
