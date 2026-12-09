//! シート(用紙)とビューポート、PDF 出力の画面。図面の組み立ては `daidalos_view::sheet`。

use daidalos_core::ElementId;
use daidalos_view::sheet::{self, Paper, Sheet};
use egui::{Context, Ui};

use crate::app::{DocTab, Shell};
use crate::views_ui::SCALES;
use daidalos_viewer::Layout as ViewLayout;

pub struct NewSheetDlg {
    pub number: String,
    pub name: String,
    pub paper: Paper,
    pub landscape: bool,
}

pub struct PdfDlg {
    pub sheet: ElementId,
    pub path: String,
    pub all: bool,
}

impl Shell {
    pub fn open_sheet(&mut self, id: ElementId) {
        if let Some(i) = self.tabs.iter().position(|t| t.sheet == Some(id)) {
            self.switch_tab(i);
            return;
        }
        let Some((_, name, s)) = sheet::sheets(&self.app.doc).into_iter().find(|x| x.0 == id) else {
            return;
        };
        self.save_tab();
        self.tabs.push(DocTab {
            name: format!("{} {name}", s.number),
            def: Default::default(),
            layout: ViewLayout::Plan,
            vid: None,
            sheet: Some(id),
        });
        let n = self.tabs.len() - 1;
        self.switch_tab(n);
    }

    /// シートの図面を組んで、中央に出す
    pub fn refresh_sheet(&mut self, id: ElementId) {
        let Some((_, name, s)) = sheet::sheets(&self.app.doc).into_iter().find(|x| x.0 == id) else {
            return;
        };
        let views = daidalos_view::views(&self.app.doc);
        let d = sheet::render_sheet(&name, &s, &views, &mut |def, sc| self.app.view_drawing(def, sc));
        self.app.custom_sheet = Some(d);
        self.app.plan = None;
        self.app.sheet = None;
    }

    pub fn new_sheet(&mut self, d: &NewSheetDlg) -> ElementId {
        let s = Sheet::new(&d.number, d.paper, d.landscape);
        let id = sheet::create_sheet(self.app.doc_mut(), d.name.trim(), s);
        self.open_sheet(id);
        id
    }

    /// ビューをシートに置く。縮尺は用紙に収まる標準の縮尺
    pub fn place_viewport(&mut self, view: ElementId, sheet_id: ElementId) {
        let Some((_, _, def)) = daidalos_view::views(&self.app.doc).into_iter().find(|v| v.0 == view) else {
            return;
        };
        let Some((_, _, s)) = sheet::sheets(&self.app.doc).into_iter().find(|x| x.0 == sheet_id) else {
            return;
        };
        let scale = match self.app.view_drawing(&def, 100) {
            Some(d) if !d.items.is_empty() => {
                let (a, b) = d.bounds();
                // 100 分の 1 で組んだ図面の大きさ(用紙 mm)から、ワールドの大きさ(m)へ
                // 2 枚目以降は用紙の半分に収める(重ならないように)
                let k = if s.viewports.is_empty() { 1.0 } else { 0.45 };
                let [pw, ph] = s.size();
                sheet::fit_scale(
                    [(b[0] - a[0]).max(0.1), (b[1] - a[1]).max(0.1)],
                    [pw * k, ph * k.max(0.6)],
                )
            }
            _ => 100,
        };
        sheet::add_viewport(self.app.doc_mut(), sheet_id, view, scale);
        if self.tabs.get(self.tab).is_some_and(|t| t.sheet == Some(sheet_id)) {
            self.refresh_sheet(sheet_id);
        }
        self.app.status = format!("ビューをシートに配置(1 : {scale})");
    }

    /// PDF(ベクタ)を書く。`all` なら全シート
    /// `path` が .png ならラスタ(150 dpi・文字なし・1 シート)、それ以外は PDF。`tile` は PDF を 横 x 縦 枚に分けて出す
    pub fn export_pdf(
        &mut self,
        sheet_id: ElementId,
        all: bool,
        path: &str,
        tile: (u32, u32),
    ) -> Result<String, String> {
        let views = daidalos_view::views(&self.app.doc);
        let list: Vec<_> = sheet::sheets(&self.app.doc)
            .into_iter()
            .filter(|x| all || x.0 == sheet_id)
            .collect();
        if list.is_empty() {
            return Err("シートがありません".into());
        }
        let pages: Vec<_> = list
            .iter()
            .map(|(_, name, s)| {
                let d = sheet::render_sheet(name, s, &views, &mut |def, sc| self.app.view_drawing(def, sc));
                (name.clone(), d, s.size())
            })
            .collect();
        if path.ends_with(".png") {
            let (_, d, size) = &pages[0];
            let (w, h, px) = sheet::rasterize(d, *size, 150.0);
            let f = std::fs::File::create(path).map_err(|e| format!("{path}: {e}"))?;
            let mut enc = png::Encoder::new(std::io::BufWriter::new(f), w, h);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            enc.write_header()
                .and_then(|mut w| w.write_image_data(&px))
                .map_err(|e| format!("{path}: {e}"))?;
            return Ok(format!("{}x{} 画素で {path} に出力(ラスタ・文字なし)", w, h));
        }
        let pages: Vec<_> = if tile == (1, 1) {
            pages
        } else {
            pages
                .iter()
                .flat_map(|(n, d, size)| {
                    sheet::tiles(d, *size, tile.0, tile.1)
                        .into_iter()
                        .map(move |(t, d, sz)| (format!("{n} {t}"), d, sz))
                })
                .collect()
        };
        let bytes = daidalos_view::pdf::sheets_to_pdf(&pages);
        std::fs::write(path, bytes).map_err(|e| format!("{path}: {e}"))?;
        Ok(format!("{} 枚のシートを {path} に出力(ベクタ)", pages.len()))
    }

    pub fn sheet_dialogs(&mut self, ctx: &Context) {
        self.new_sheet_dialog(ctx);
        self.pdf_dialog(ctx);
    }

    fn new_sheet_dialog(&mut self, ctx: &Context) {
        let Some(mut d) = self.vu.new_sheet.take() else { return };
        let (mut open, mut ok) = (true, false);
        egui::Window::new("新規シート")
            .collapsible(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .open(&mut open)
            .show(ctx, |ui| {
                egui::Grid::new("newsheet")
                    .num_columns(2)
                    .spacing([8.0, 6.0])
                    .show(ui, |ui| {
                        ui.label("シート番号");
                        ui.text_edit_singleline(&mut d.number);
                        ui.end_row();
                        ui.label("シート名");
                        ui.text_edit_singleline(&mut d.name);
                        ui.end_row();
                        ui.label("用紙");
                        egui::ComboBox::from_id_salt("ns-paper")
                            .selected_text(d.paper.label())
                            .show_ui(ui, |ui| {
                                for p in Paper::ALL {
                                    ui.selectable_value(&mut d.paper, p, p.label());
                                }
                            });
                        ui.end_row();
                        ui.label("向き");
                        ui.horizontal(|ui| {
                            ui.selectable_value(&mut d.landscape, true, "横");
                            ui.selectable_value(&mut d.landscape, false, "縦");
                        });
                        ui.end_row();
                    });
                ok = ui.button("作成").clicked();
            });
        if ok && !d.name.trim().is_empty() {
            self.new_sheet(&d);
        } else if open {
            self.vu.new_sheet = Some(d);
        }
    }

    fn pdf_dialog(&mut self, ctx: &Context) {
        let Some(mut d) = self.vu.pdf.take() else { return };
        let (mut open, mut go) = (true, false);
        let mut changed = false;
        let cur = sheet::sheets(&self.app.doc).into_iter().find(|x| x.0 == d.sheet);
        egui::Window::new("印刷 / PDF 出力")
            .collapsible(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .open(&mut open)
            .show(ctx, |ui| {
                let Some((_, name, s)) = &cur else {
                    ui.label("シートを開いてください");
                    return;
                };
                let mut s2 = s.clone();
                egui::Grid::new("pdf")
                    .num_columns(2)
                    .spacing([8.0, 6.0])
                    .show(ui, |ui| {
                        ui.label("シート");
                        ui.label(format!("{} {name}", s.number));
                        ui.end_row();
                        ui.label("用紙");
                        egui::ComboBox::from_id_salt("pdf-paper")
                            .selected_text(s2.paper.label())
                            .show_ui(ui, |ui| {
                                for p in Paper::ALL {
                                    ui.selectable_value(&mut s2.paper, p, p.label());
                                }
                            });
                        ui.end_row();
                        ui.label("向き");
                        ui.horizontal(|ui| {
                            ui.selectable_value(&mut s2.landscape, true, "横");
                            ui.selectable_value(&mut s2.landscape, false, "縦");
                        });
                        ui.end_row();
                        ui.label("縮尺");
                        ui.label("各ビューポートの縮尺(原寸 100 %)");
                        ui.end_row();
                        ui.label("方式");
                        ui.label("ベクタ(拡張子 .png ならラスタ・文字なし)");
                        ui.end_row();
                        ui.label("範囲");
                        ui.horizontal(|ui| {
                            ui.selectable_value(&mut d.all, false, "このシート");
                            ui.selectable_value(&mut d.all, true, "すべてのシート");
                        });
                        ui.end_row();
                        ui.label("出力先");
                        ui.text_edit_singleline(&mut d.path);
                        ui.end_row();
                    });
                if s2 != *s {
                    sheet::update_sheet(self.app.doc_mut(), d.sheet, s2);
                    changed = true;
                }
                go = ui.button("出力").clicked();
            });
        if changed {
            self.refresh_sheet(d.sheet);
        }
        if go {
            self.app.status = match self.export_pdf(d.sheet, d.all, &d.path, (1, 1)) {
                Ok(m) | Err(m) => m,
            };
        }
        if open && !go {
            self.vu.pdf = Some(d);
        }
    }

    /// シートのタブのプロパティ
    pub fn sheet_properties(&mut self, ui: &mut Ui, id: ElementId) {
        let Some((_, name, s)) = sheet::sheets(&self.app.doc).into_iter().find(|x| x.0 == id) else {
            return;
        };
        let views = daidalos_view::views(&self.app.doc);
        let mut s2 = s.clone();
        let mut place = None;
        let mut pdf = false;
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new(format!("シート: {name}"))
                    .strong()
                    .color(ui.visuals().text_color()),
            );
            egui::Grid::new("sheetprops")
                .num_columns(2)
                .spacing([8.0, 4.0])
                .min_col_width(96.0)
                .show(ui, |ui| {
                    ui.label("　シート番号");
                    ui.text_edit_singleline(&mut s2.number);
                    ui.end_row();
                    ui.label("　用紙");
                    egui::ComboBox::from_id_salt("sp-paper")
                        .selected_text(s2.paper.label())
                        .show_ui(ui, |ui| {
                            for p in Paper::ALL {
                                ui.selectable_value(&mut s2.paper, p, p.label());
                            }
                        });
                    ui.end_row();
                    ui.label("　向き");
                    ui.horizontal(|ui| {
                        ui.selectable_value(&mut s2.landscape, true, "横");
                        ui.selectable_value(&mut s2.landscape, false, "縦");
                    });
                    ui.end_row();
                    ui.label("　工事名");
                    ui.text_edit_singleline(&mut s2.project);
                    ui.end_row();
                    ui.label("　作成者");
                    ui.text_edit_singleline(&mut s2.drawn_by);
                    ui.end_row();
                    ui.label("　日付");
                    ui.text_edit_singleline(&mut s2.date);
                    ui.end_row();
                });
            ui.label("　ビューポート");
            let mut del = None;
            for (i, vp) in s2.viewports.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    ui.label(&vp.title);
                    egui::ComboBox::from_id_salt(("vp-scale", i))
                        .selected_text(format!("1 : {}", vp.scale))
                        .show_ui(ui, |ui| {
                            for sc in SCALES {
                                ui.selectable_value(&mut vp.scale, sc, format!("1 : {sc}"));
                            }
                        });
                    ui.add(egui::DragValue::new(&mut vp.at[0]).speed(1.0).prefix("X "));
                    ui.add(egui::DragValue::new(&mut vp.at[1]).speed(1.0).prefix("Y "));
                    if ui.small_button("×").clicked() {
                        del = Some(i);
                    }
                });
            }
            if let Some(i) = del {
                s2.viewports.remove(i);
            }
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt("sp-add")
                    .selected_text("ビューを配置...")
                    .show_ui(ui, |ui| {
                        for v in &views {
                            if ui.selectable_label(false, &v.1).clicked() {
                                place = Some(v.0);
                            }
                        }
                    });
                pdf = ui.button("PDF 出力...").clicked();
            });
            ui.add_space(6.0);
        });
        if s2 != s {
            sheet::update_sheet(self.app.doc_mut(), id, s2);
            self.refresh_sheet(id);
        }
        if let Some(v) = place {
            self.place_viewport(v, id);
        }
        if pdf {
            self.open_pdf_dialog(id);
        }
    }

    pub fn open_pdf_dialog(&mut self, id: ElementId) {
        let num = sheet::sheets(&self.app.doc)
            .into_iter()
            .find(|x| x.0 == id)
            .map_or("sheet".into(), |x| x.2.number);
        let dir = self
            .app
            .project_path()
            .and_then(|p| p.parent())
            .map_or(std::path::PathBuf::from("."), |p| p.to_path_buf());
        self.vu.pdf = Some(PdfDlg {
            sheet: id,
            path: dir.join(format!("{num}.pdf")).to_string_lossy().into_owned(),
            all: false,
        });
    }
}
