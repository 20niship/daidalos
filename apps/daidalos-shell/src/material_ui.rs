//! マテリアルブラウザ: カテゴリ → マテリアル(色・粗さ・金属度・不透明度)を選び、割り当て先(要素の種類・カテゴリ)を選んで適用する。
//! 適用は `rd.material`(実時間の 3D の色とパストレースの両方に効く)。プレビューは球の簡易シェーディング。

use std::collections::BTreeSet;

use daidalos_core::components::{Category, Kind};
use egui::{Color32, Context, Ui};
use serde_json::json;

use crate::app::Shell;

#[derive(Clone, Copy)]
pub struct Preset {
    pub name: &'static str,
    pub color: [u8; 3],
    pub rough: f32,
    pub metal: f32,
    pub opacity: f32,
}

const fn p(name: &'static str, color: [u8; 3], rough: f32, metal: f32, opacity: f32) -> Preset {
    Preset {
        name,
        color,
        rough,
        metal,
        opacity,
    }
}

/// カテゴリごとの標準マテリアル
pub const LIBRARY: [(&str, &[Preset]); 6] = [
    (
        "コンクリート",
        &[
            p("打放し", [170, 170, 166], 0.9, 0.0, 1.0),
            p("磨き", [190, 190, 186], 0.45, 0.0, 1.0),
        ],
    ),
    (
        "金属",
        &[
            p("鋼(青み)", [140, 150, 165], 0.35, 0.9, 1.0),
            p("ステンレス", [200, 202, 205], 0.25, 1.0, 1.0),
            p("アルミ", [215, 217, 220], 0.4, 1.0, 1.0),
        ],
    ),
    (
        "木材",
        &[
            p("杉", [196, 150, 100], 0.75, 0.0, 1.0),
            p("檜", [222, 190, 140], 0.7, 0.0, 1.0),
            p("ウォールナット", [105, 72, 48], 0.6, 0.0, 1.0),
        ],
    ),
    (
        "ガラス",
        &[
            p("透明ガラス", [200, 225, 235], 0.05, 0.0, 0.3),
            p("すりガラス", [225, 235, 238], 0.5, 0.0, 0.6),
        ],
    ),
    (
        "塗装",
        &[
            p("白", [238, 238, 234], 0.7, 0.0, 1.0),
            p("グレー", [150, 152, 155], 0.6, 0.0, 1.0),
            p("赤", [190, 60, 50], 0.5, 0.0, 1.0),
        ],
    ),
    (
        "石・タイル",
        &[
            p("御影石", [120, 118, 118], 0.4, 0.0, 1.0),
            p("タイル(白)", [235, 235, 230], 0.2, 0.0, 1.0),
        ],
    ),
];

pub struct MaterialUi {
    pub open: bool,
    pub cat: usize,
    pub sel: usize,
    pub color: [u8; 3],
    pub rough: f32,
    pub metal: f32,
    pub opacity: f32,
    pub target: String,
    pub search: String,
}

impl Default for MaterialUi {
    fn default() -> Self {
        let m = LIBRARY[0].1[0];
        MaterialUi {
            open: false,
            cat: 0,
            sel: 0,
            color: m.color,
            rough: m.rough,
            metal: m.metal,
            opacity: m.opacity,
            target: String::new(),
            search: String::new(),
        }
    }
}

/// プレビューの球: 拡散の陰影 + 粗さで大きさが変わるハイライト(金属は色つき)
fn sphere(ui: &mut Ui, m: &MaterialUi) {
    let (r, _) = ui.allocate_exact_size(egui::vec2(130.0, 130.0), egui::Sense::hover());
    let (c, rad) = (r.center(), 56.0);
    let p = ui.painter();
    p.rect_filled(r, 4.0, Color32::from_gray(52));
    let base = m.color.map(|v| v as f32 / 255.0);
    let n = 28;
    // 中心から外へ円を重ねて塗る(外側ほど暗い)
    for i in 0..n {
        let t = i as f32 / (n - 1) as f32; // 0 = 外側
        let k = 1.0 - t; // 内側ほど 1
        let shade = 0.25 + 0.75 * k;
        let col = base.map(|v| (v * shade).clamp(0.0, 1.0));
        let a = ((0.35 + 0.65 * m.opacity) * 255.0) as u8;
        let ctr = c + egui::vec2(-0.28, -0.32) * rad * t;
        p.circle_filled(
            ctr,
            rad * (1.0 - t * 0.7),
            Color32::from_rgba_unmultiplied(
                (col[0] * 255.0) as u8,
                (col[1] * 255.0) as u8,
                (col[2] * 255.0) as u8,
                a,
            ),
        );
    }
    // ハイライト: 粗いほど大きく淡い
    let hl = (1.0 - m.rough) * 0.8 + 0.1;
    let hc = if m.metal > 0.5 {
        Color32::from_rgba_unmultiplied(base_u8(base, 0), base_u8(base, 1), base_u8(base, 2), 200)
    } else {
        Color32::from_white_alpha(210)
    };
    p.circle_filled(
        c + egui::vec2(-0.35, -0.4) * rad,
        rad * (0.08 + 0.25 * (1.0 - hl)),
        hc.gamma_multiply(hl),
    );
}

fn base_u8(b: [f32; 3], i: usize) -> u8 {
    ((b[i] * 0.5 + 0.5) * 255.0) as u8
}

impl Shell {
    pub fn material_browser(&mut self, ctx: &Context) {
        if !self.mat.open {
            return;
        }
        // 割り当て先の候補: ドキュメントにある要素の種類とカテゴリ
        let mut targets: BTreeSet<String> = BTreeSet::new();
        for (k, c) in self.app.doc.query::<(Option<&Kind>, Option<&Category>)>().iter() {
            if let Some(k) = k {
                targets.insert(format!("{k:?}"));
            }
            if let Some(c) = c.filter(|c| !c.0.is_empty()) {
                targets.insert(c.0.clone());
            }
        }
        if self.mat.target.is_empty() {
            self.mat.target = targets.iter().next().cloned().unwrap_or_default();
        }
        let mut open = true;
        let mut apply = false;
        egui::Window::new("マテリアルブラウザ")
            .collapsible(false)
            .default_width(560.0)
            .open(&mut open)
            .show(ctx, |ui| {
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(190.0);
                        ui.add(egui::TextEdit::singleline(&mut self.mat.search).hint_text("検索"));
                        let q = self.mat.search.trim().to_string();
                        egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                            for (ci, (cat, items)) in LIBRARY.iter().enumerate() {
                                egui::CollapsingHeader::new(*cat)
                                    .id_salt(("matcat", ci))
                                    .default_open(ci == self.mat.cat || !q.is_empty())
                                    .show(ui, |ui| {
                                        for (i, it) in items.iter().enumerate() {
                                            if !q.is_empty() && !it.name.contains(&q) && !cat.contains(&q) {
                                                continue;
                                            }
                                            let on = self.mat.cat == ci && self.mat.sel == i;
                                            if ui.selectable_label(on, it.name).clicked() {
                                                self.mat.cat = ci;
                                                self.mat.sel = i;
                                                (self.mat.color, self.mat.rough, self.mat.metal, self.mat.opacity) =
                                                    (it.color, it.rough, it.metal, it.opacity);
                                            }
                                        }
                                    });
                            }
                        });
                    });
                    ui.separator();
                    ui.vertical(|ui| {
                        sphere(ui, &self.mat);
                        egui::Grid::new("matprops").num_columns(2).show(ui, |ui| {
                            ui.label("色");
                            ui.color_edit_button_srgb(&mut self.mat.color);
                            ui.end_row();
                            ui.label("粗さ");
                            ui.add(egui::Slider::new(&mut self.mat.rough, 0.0..=1.0));
                            ui.end_row();
                            ui.label("金属度");
                            ui.add(egui::Slider::new(&mut self.mat.metal, 0.0..=1.0));
                            ui.end_row();
                            ui.label("不透明度");
                            ui.add(egui::Slider::new(&mut self.mat.opacity, 0.0..=1.0));
                            ui.end_row();
                            ui.label("割り当て先");
                            egui::ComboBox::from_id_salt("mattarget")
                                .selected_text(&self.mat.target)
                                .show_ui(ui, |ui| {
                                    for t in &targets {
                                        ui.selectable_value(&mut self.mat.target, t.clone(), t);
                                    }
                                });
                            ui.end_row();
                        });
                        if ui.button("割り当てる(3D とレンダーに反映)").clicked() {
                            apply = true;
                        }
                    });
                });
            });
        if apply {
            let c = self.mat.color;
            self.run_args(
                "rd.material",
                json!({
                    "target": self.mat.target,
                    "color": format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]),
                    "rough": self.mat.rough,
                    "metal": self.mat.metal,
                    "opacity": self.mat.opacity,
                }),
            );
        }
        self.mat.open = open;
    }
}
