//! Revit 風のビュー管理の画面: プロジェクトブラウザの操作・ビューのプロパティ・新規ビュー・VG・フィルタ・ビューテンプレート。
//! 状態の変更は `daidalos_view` の関数を通し、画面はその薄い殻にする。

use daidalos_core::ElementId;
use daidalos_view::sheet::Paper;
use daidalos_view::{
    CatOverride, Detail, NEW_KINDS, PATTERNS, Rule, RuleField, RuleOp, Style, TEMPLATE_FIELDS, ViewFilter, ViewKind,
};
use daidalos_viewer::{Layout as ViewLayout, SCALE};
use egui::{Context, Ui};

use crate::app::{DocTab, Shell};
use crate::theme::Theme;
use crate::tree::VRef;

pub const SCALES: [u32; 9] = [20, 50, 100, 200, 250, 300, 500, 1000, 2000];
const DIRS: [(&str, f64); 4] = [("北", 0.0), ("東", 90.0), ("南", 180.0), ("西", 270.0)];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewAct {
    Open(ElementId),
    Duplicate(ElementId),
    Rename(ElementId),
    Delete(ElementId),
    ApplyTpl(ElementId, ElementId),
    MakeTpl(ElementId),
    RenameTpl(ElementId),
    DeleteTpl(ElementId),
    ManageTpl,
    OpenSheet(ElementId),
    DeleteSheet(ElementId),
    PlaceOn(ElementId, ElementId),
    Pdf(ElementId),
}

/// ブラウザの 1 回の描画の間だけ持つ状態(行の操作を集める)
pub struct TreeCx {
    pub searching: bool,
    pub cur_view: Option<ElementId>,
    pub tpls: Vec<(ElementId, String)>,
    pub sheets: Vec<(ElementId, String)>,
    pub acts: Vec<ViewAct>,
    /// ツリーの行から出たコマンド(Prospector)
    pub cmds: Vec<String>,
}

impl TreeCx {
    pub fn is_current(&self, v: VRef) -> bool {
        matches!(v, VRef::View(id) if Some(id) == self.cur_view)
    }

    /// ビュー・テンプレートの行の操作: ダブルクリックで開く・右クリックメニュー・ドラッグ&ドロップ
    pub fn row(&mut self, resp: &egui::Response, vr: VRef) {
        match vr {
            VRef::View(id) => {
                if resp.double_clicked() {
                    self.acts.push(ViewAct::Open(id));
                }
                resp.dnd_set_drag_payload(id);
                resp.context_menu(|ui| {
                    let mut pick = |ui: &mut Ui, label: &str, a: ViewAct| {
                        if ui.button(label).clicked() {
                            self.acts.push(a);
                            ui.close();
                        }
                    };
                    pick(ui, "開く", ViewAct::Open(id));
                    pick(ui, "複製", ViewAct::Duplicate(id));
                    pick(ui, "名前を変更...(F2)", ViewAct::Rename(id));
                    pick(ui, "削除", ViewAct::Delete(id));
                    ui.separator();
                    pick(ui, "このビューからテンプレートを作成...", ViewAct::MakeTpl(id));
                    ui.menu_button("シートに配置", |ui| {
                        if self.sheets.is_empty() {
                            ui.label("(シートなし)");
                        }
                        for (s, n) in self.sheets.clone() {
                            if ui.button(n).clicked() {
                                self.acts.push(ViewAct::PlaceOn(id, s));
                                ui.close();
                            }
                        }
                    });
                    ui.menu_button("テンプレートを適用", |ui| {
                        if self.tpls.is_empty() {
                            ui.label("(テンプレートなし)");
                        }
                        for (t, n) in self.tpls.clone() {
                            if ui.button(n).clicked() {
                                self.acts.push(ViewAct::ApplyTpl(id, t));
                                ui.close();
                            }
                        }
                    });
                });
            }
            VRef::Sheet(id) => {
                if resp.double_clicked() {
                    self.acts.push(ViewAct::OpenSheet(id));
                }
                // ビューをシートへドロップするとビューポートを置く
                if resp.dnd_hover_payload::<ElementId>().is_some() {
                    resp.ctx.set_cursor_icon(egui::CursorIcon::Copy);
                }
                if let Some(v) = resp.dnd_release_payload::<ElementId>() {
                    self.acts.push(ViewAct::PlaceOn(*v, id));
                }
                resp.context_menu(|ui| {
                    for (label, a) in [
                        ("開く", ViewAct::OpenSheet(id)),
                        ("PDF 出力...", ViewAct::Pdf(id)),
                        ("削除", ViewAct::DeleteSheet(id)),
                    ] {
                        if ui.button(label).clicked() {
                            self.acts.push(a);
                            ui.close();
                        }
                    }
                });
            }
            VRef::Template(id) => {
                if resp.double_clicked() {
                    self.acts.push(ViewAct::ManageTpl);
                }
                // ビューをテンプレートへドロップすると適用
                if resp.dnd_hover_payload::<ElementId>().is_some() {
                    resp.ctx.set_cursor_icon(egui::CursorIcon::Copy);
                }
                if let Some(v) = resp.dnd_release_payload::<ElementId>() {
                    self.acts.push(ViewAct::ApplyTpl(*v, id));
                }
                resp.context_menu(|ui| {
                    for (label, a) in [
                        ("テンプレートを管理...", ViewAct::ManageTpl),
                        ("名前を変更...", ViewAct::RenameTpl(id)),
                        ("削除", ViewAct::DeleteTpl(id)),
                    ] {
                        if ui.button(label).clicked() {
                            self.acts.push(a);
                            ui.close();
                        }
                    }
                });
            }
        }
    }
}

pub struct NewDlg {
    pub kind: usize,
    pub name: String,
    pub level: usize,
    pub dir: usize,
    pub tpl: Option<ElementId>,
}

pub enum PromptKind {
    RenameView(ElementId),
    RenameTpl(ElementId),
    NewTpl(ElementId),
}

pub struct Prompt {
    pub kind: PromptKind,
    pub text: String,
}

#[derive(Default)]
pub struct ViewsUi {
    pub query: String,
    pub new: Option<NewDlg>,
    pub prompt: Option<Prompt>,
    /// VG ダイアログ(0 = モデルカテゴリ、1 = フィルタ)
    pub vg: Option<u8>,
    pub filt_sel: usize,
    pub tpl: Option<Option<ElementId>>,
    pub new_sheet: Option<crate::sheets_ui::NewSheetDlg>,
    pub pdf: Option<crate::sheets_ui::PdfDlg>,
}

fn layout_of(k: &ViewKind) -> ViewLayout {
    match k {
        ViewKind::ThreeD | ViewKind::Elevation { .. } | ViewKind::Legend => ViewLayout::ThreeD,
        ViewKind::Plan { .. }
        | ViewKind::Ceiling { .. }
        | ViewKind::Detail { .. }
        | ViewKind::Section { .. }
        | ViewKind::Compare { .. } => ViewLayout::Plan,
    }
}

/// 今の表示から保存するビューの種類(元の種類が表示と合うなら引き継ぐ)
pub fn kind_for(old: &ViewKind, layout: ViewLayout, plan_level: f64) -> ViewKind {
    if layout_of(old) == layout_of_now(layout) {
        return match old {
            ViewKind::Plan { .. } => ViewKind::Plan { elevation: plan_level },
            ViewKind::Ceiling { .. } => ViewKind::Ceiling { elevation: plan_level },
            k => *k,
        };
    }
    match layout {
        ViewLayout::ThreeD => ViewKind::ThreeD,
        _ => ViewKind::Plan { elevation: plan_level },
    }
}

fn layout_of_now(l: ViewLayout) -> ViewLayout {
    match l {
        ViewLayout::ThreeD => ViewLayout::ThreeD,
        _ => ViewLayout::Plan,
    }
}

impl Shell {
    pub fn tree_cx(&self) -> TreeCx {
        TreeCx {
            searching: !self.vu.query.trim().is_empty(),
            cur_view: self.tabs.get(self.tab).and_then(|t| t.vid),
            tpls: daidalos_view::templates(&self.app.doc)
                .into_iter()
                .map(|t| (t.0, t.1))
                .collect(),
            sheets: daidalos_view::sheet::sheets(&self.app.doc)
                .into_iter()
                .map(|s| (s.0, format!("{} {}", s.2.number, s.1)))
                .collect(),
            acts: Vec::new(),
            cmds: Vec::new(),
        }
    }

    pub fn browser_search(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.add_space(6.0);
            let w = ui.available_width() - 8.0;
            ui.add_sized(
                [w, 22.0],
                egui::TextEdit::singleline(&mut self.vu.query).hint_text("ビューを検索"),
            );
        });
        ui.add_space(3.0);
    }

    pub fn tree_done(&mut self, vx: TreeCx) {
        for a in vx.acts {
            self.view_act(a);
        }
    }

    pub fn view_act(&mut self, a: ViewAct) {
        let views = daidalos_view::views(&self.app.doc);
        let name_of = |id| {
            views
                .iter()
                .find(|v| v.0 == id)
                .map(|v| v.1.clone())
                .unwrap_or_default()
        };
        match a {
            ViewAct::Open(id) => self.open_view(id),
            ViewAct::Duplicate(id) => {
                self.persist_view();
                if let Some(n) = daidalos_view::duplicate_view(self.app.doc_mut(), id) {
                    self.app.status = format!("ビュー {} を複製", name_of(id));
                    self.open_view(n);
                }
            }
            ViewAct::Rename(id) => {
                self.vu.prompt = Some(Prompt {
                    text: name_of(id),
                    kind: PromptKind::RenameView(id),
                })
            }
            ViewAct::Delete(id) => {
                if let Some(i) = self.tabs.iter().position(|t| t.vid == Some(id)) {
                    self.close_tab(i);
                }
                if let Some(t) = self.tabs.get_mut(self.tab).filter(|t| t.vid == Some(id)) {
                    t.vid = None;
                }
                daidalos_view::delete_view(self.app.doc_mut(), id);
                self.app.status = format!("ビュー {} を削除", name_of(id));
            }
            ViewAct::ApplyTpl(v, t) => self.apply_template(v, t),
            ViewAct::MakeTpl(v) => {
                self.vu.prompt = Some(Prompt {
                    text: daidalos_view::unique_name(&self.app.doc, &format!("{} テンプレート", name_of(v))),
                    kind: PromptKind::NewTpl(v),
                })
            }
            ViewAct::RenameTpl(t) => {
                let n = daidalos_view::templates(&self.app.doc)
                    .into_iter()
                    .find(|x| x.0 == t)
                    .map(|x| x.1)
                    .unwrap_or_default();
                self.vu.prompt = Some(Prompt {
                    text: n,
                    kind: PromptKind::RenameTpl(t),
                })
            }
            ViewAct::DeleteTpl(t) => {
                daidalos_view::delete_view(self.app.doc_mut(), t);
                self.vu.tpl = self.vu.tpl.map(|_| None);
            }
            ViewAct::ManageTpl => self.vu.tpl = Some(self.vu.tpl.flatten()),
            ViewAct::OpenSheet(id) => self.open_sheet(id),
            ViewAct::DeleteSheet(id) => {
                if let Some(i) = self.tabs.iter().position(|t| t.sheet == Some(id)) {
                    self.close_tab(i);
                }
                daidalos_view::delete_view(self.app.doc_mut(), id);
            }
            ViewAct::PlaceOn(v, s) => self.place_viewport(v, s),
            ViewAct::Pdf(s) => self.open_pdf_dialog(s),
        }
    }

    /// 3D と平面図を並べて出す(ビューアの分割表示)。もう一度で戻す
    // ponytail: 任意のビューを N 枚並べるには、ビューポートごとに描画先を持つ必要がある(今は 3D + 平面の 2 枚)
    pub fn toggle_tile(&mut self) {
        let l = if self.app.layout == ViewLayout::Split {
            self.tabs[self.tab].layout
        } else {
            ViewLayout::Split
        };
        self.app.set_layout(l);
        self.app.status = if l == ViewLayout::Split {
            "タイル表示(3D + 平面)".into()
        } else {
            "タイル表示を解除".into()
        };
    }

    /// 開いているタブ以外をすべて閉じる
    pub fn close_inactive(&mut self) {
        let keep = self.tab;
        for j in (0..self.tabs.len()).rev() {
            if j != keep && self.tabs.len() > 1 {
                self.close_tab(j);
            }
        }
    }

    /// 保存済みのビューを開く(開いていればそのタブへ)
    pub fn open_view(&mut self, id: ElementId) {
        let Some((_, name, def)) = daidalos_view::views(&self.app.doc).into_iter().find(|v| v.0 == id) else {
            return;
        };
        if let Some(i) = self.tabs.iter().position(|t| t.vid == Some(id)) {
            self.switch_tab(i);
            return;
        }
        self.save_tab();
        let layout = layout_of(&def.kind);
        self.tabs.push(DocTab {
            name,
            def,
            layout,
            vid: Some(id),
            sheet: None,
        });
        let n = self.tabs.len() - 1;
        self.switch_tab(n);
    }

    /// 開いているビューの変更を、保存済みの要素と描画へ反映する
    pub fn persist_view(&mut self) {
        self.app.plan = None;
        self.save_tab();
        if let Some((vid, def)) = self.tabs.get(self.tab).and_then(|t| t.vid.map(|v| (v, t.def.clone()))) {
            daidalos_view::update_view(self.app.doc_mut(), vid, def);
        }
    }

    pub fn apply_template(&mut self, view: ElementId, tpl: ElementId) {
        // 開いているビューは、画面の状態を保存してから適用し直す
        if self.tabs.get(self.tab).is_some_and(|t| t.vid == Some(view)) {
            self.persist_view();
        }
        if !daidalos_view::apply_template(self.app.doc_mut(), view, tpl) {
            return;
        }
        if let Some(i) = self.tabs.iter().position(|t| t.vid == Some(view))
            && let Some((_, _, d)) = daidalos_view::views(&self.app.doc).into_iter().find(|v| v.0 == view)
        {
            self.tabs[i].def = d.clone();
            if i == self.tab {
                self.app.view.apply_def(&d);
                self.app.plan = None;
            }
        }
        self.app.status = "ビューテンプレートを適用".into();
    }

    /// リボンの `view.*` コマンド。該当すれば真
    pub fn run_view_command(&mut self, id: &str) -> bool {
        match id {
            "view.new" => {
                let base = daidalos_view::unique_name(&self.app.doc, "新規ビュー");
                self.vu.new = Some(NewDlg {
                    kind: 0,
                    name: base,
                    level: 0,
                    dir: 0,
                    tpl: None,
                });
            }
            "view.vg" => {
                self.vu.vg = Some(0);
                self.app.status = "表示/グラフィックスの上書きを開いた".into();
            }
            "view.filters" => {
                self.vu.vg = Some(1);
                self.app.status = "ビューのフィルタを開いた".into();
            }
            "view.templates" => {
                self.vu.tpl = Some(self.vu.tpl.flatten());
                self.app.status = "ビューテンプレートの管理を開いた".into();
            }
            "view.sheet" => {
                let n = daidalos_view::sheet::sheets(&self.app.doc).len() + 1;
                self.vu.new_sheet = Some(crate::sheets_ui::NewSheetDlg {
                    number: format!("A-{:03}", 100 + n),
                    name: format!("シート {n}"),
                    paper: Default::default(),
                    landscape: true,
                });
            }
            "view.pdf" => {
                match self
                    .tabs
                    .get(self.tab)
                    .and_then(|t| t.sheet)
                    .or_else(|| daidalos_view::sheet::sheets(&self.app.doc).first().map(|s| s.0))
                {
                    Some(s) => self.open_pdf_dialog(s),
                    None => self.app.status = "シートがありません(ビュー > 新規シート)".into(),
                }
            }
            "view.tile" => self.toggle_tile(),
            "view.closeinactive" => self.close_inactive(),
            _ => return false,
        }
        true
    }

    pub fn views_dialogs(&mut self, ctx: &Context, t: &Theme) {
        let _ = t;
        self.new_view_dialog(ctx);
        self.prompt_dialog(ctx);
        self.vg_dialog(ctx);
        self.template_dialog(ctx);
    }

    fn new_view_dialog(&mut self, ctx: &Context) {
        let Some(mut d) = self.vu.new.take() else { return };
        let levels = daidalos_view::level_list(&self.app.doc);
        let tpls = daidalos_view::templates(&self.app.doc);
        let (mut open, mut create) = (true, false);
        egui::Window::new("新規ビューを作成")
            .collapsible(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .open(&mut open)
            .show(ctx, |ui| {
                egui::Grid::new("newview")
                    .num_columns(2)
                    .spacing([8.0, 6.0])
                    .show(ui, |ui| {
                        ui.label("種類");
                        egui::ComboBox::from_id_salt("nv-kind")
                            .selected_text(NEW_KINDS[d.kind])
                            .show_ui(ui, |ui| {
                                for (i, k) in NEW_KINDS.iter().enumerate() {
                                    if ui.selectable_value(&mut d.kind, i, *k).clicked()
                                        && d.name.starts_with("新規ビュー")
                                    {
                                        d.name = daidalos_view::unique_name(&self.app.doc, k);
                                    }
                                }
                            });
                        ui.end_row();
                        ui.label("名前");
                        ui.text_edit_singleline(&mut d.name);
                        ui.end_row();
                        if matches!(NEW_KINDS[d.kind], "平面図" | "天井伏図") {
                            ui.label("レベル");
                            egui::ComboBox::from_id_salt("nv-level")
                                .selected_text(
                                    levels
                                        .get(d.level)
                                        .map_or("(レベルなし)".into(), |l| format!("{}  {:+.1} m", l.0, l.1)),
                                )
                                .show_ui(ui, |ui| {
                                    for (i, l) in levels.iter().enumerate() {
                                        ui.selectable_value(&mut d.level, i, format!("{}  {:+.1} m", l.0, l.1));
                                    }
                                });
                            ui.end_row();
                        }
                        if NEW_KINDS[d.kind] == "立面図" {
                            ui.label("見る方位");
                            egui::ComboBox::from_id_salt("nv-dir")
                                .selected_text(DIRS[d.dir].0)
                                .show_ui(ui, |ui| {
                                    for (i, x) in DIRS.iter().enumerate() {
                                        ui.selectable_value(&mut d.dir, i, x.0);
                                    }
                                });
                            ui.end_row();
                        }
                        ui.label("ビューテンプレート");
                        let cur = tpls
                            .iter()
                            .find(|x| Some(x.0) == d.tpl)
                            .map_or("<なし>", |x| x.1.as_str());
                        egui::ComboBox::from_id_salt("nv-tpl")
                            .selected_text(cur)
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut d.tpl, None, "<なし>");
                                for x in &tpls {
                                    ui.selectable_value(&mut d.tpl, Some(x.0), &x.1);
                                }
                            });
                        ui.end_row();
                    });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    create = ui.button("作成").clicked();
                });
            });
        if create {
            self.create_new_view(&d);
        } else if open {
            self.vu.new = Some(d);
        }
    }

    /// 新規ビューダイアログの「作成」(台本からも同じ経路)
    pub fn create_new_view(&mut self, d: &NewDlg) {
        let levels = daidalos_view::level_list(&self.app.doc);
        let b = &self.app.scene.bounds;
        let bounds = (!b.is_empty()).then_some((b.min, b.max));
        let elev = levels.get(d.level).map_or(0.0, |l| l.1);
        let mut def = daidalos_view::new_view_def(NEW_KINDS[d.kind], elev, bounds, DIRS[d.dir].1);
        if matches!(def.kind, ViewKind::Ceiling { .. }) {
            def.ext.view_range = Some(daidalos_view::ViewRange {
                top: 3.0,
                cut: 2.4,
                bottom: 0.0,
                depth: 0.0,
            });
        }
        let name = daidalos_view::unique_name(&self.app.doc, d.name.trim());
        let id = daidalos_view::save_view(self.app.doc_mut(), &name, def);
        if let Some(t) = d.tpl {
            self.apply_template(id, t);
        }
        self.open_view(id);
        self.app.status = format!("{name} を作成");
    }

    /// 台本の `vnew 種類 名前 [レベル番号]` / `vvg カテゴリ key=値…` / `vprop key=値…` / `vtpl 名前` / `vapply ビュー名 テンプレ名` / `vopen 名前` / `vfilter 名前 カテゴリ [色hex]`
    pub fn view_script(&mut self, verb: &str, rest: &str) -> Result<(), String> {
        let words: Vec<&str> = rest.split_whitespace().collect();
        let kv = |k: &str| words.iter().find_map(|w| w.strip_prefix(&format!("{k}=")));
        let vid_of = |me: &Self, n: &str| {
            daidalos_view::views(&me.app.doc)
                .into_iter()
                .find(|v| v.1 == n)
                .map(|v| v.0)
        };
        match verb {
            "vnew" => {
                let kind = NEW_KINDS
                    .iter()
                    .position(|k| words.first().is_some_and(|w| k.starts_with(w)))
                    .ok_or("種類が不明")?;
                let level = words.get(2).and_then(|l| l.parse().ok()).unwrap_or(0);
                self.create_new_view(&NewDlg {
                    kind,
                    name: words.get(1).map_or(NEW_KINDS[kind].to_string(), |s| s.to_string()),
                    level,
                    dir: 0,
                    tpl: None,
                });
            }
            "vopen" => {
                let id = vid_of(self, rest.trim()).ok_or("ビューがありません")?;
                self.view_act(ViewAct::Open(id));
            }
            "vdup" | "vdel" => {
                let id = vid_of(self, rest.trim()).ok_or("ビューがありません")?;
                self.view_act(if verb == "vdup" {
                    ViewAct::Duplicate(id)
                } else {
                    ViewAct::Delete(id)
                });
            }
            "vvg" => {
                let cat = words.first().ok_or("カテゴリが必要")?.to_string();
                let mut o = self.app.view.ext.vg.get(&cat).cloned().unwrap_or_default();
                if let Some(c) = kv("color") {
                    o.color = u32::from_str_radix(c, 16).ok();
                }
                if let Some(v) = kv("halftone") {
                    o.halftone = v == "1";
                }
                if let Some(v) = kv("transparency") {
                    o.transparency = v.parse().unwrap_or(0);
                }
                if let Some(v) = kv("weight") {
                    o.line_weight = v.parse().unwrap_or(0);
                }
                if kv("hide") == Some("1") {
                    self.app.view.hidden_categories.insert(cat.clone());
                }
                self.app.view.ext.vg.insert(cat, o);
                self.persist_view();
            }
            "vprop" => {
                if let Some(v) = kv("scale") {
                    self.app.view.ext.scale = v.parse().ok();
                }
                if let Some(v) = kv("detail") {
                    self.app.view.ext.detail = Detail::ALL.into_iter().find(|d| d.label() == v).unwrap_or_default();
                }
                if let Some(v) = kv("style") {
                    self.app.view.style = Style::ALL.into_iter().find(|s| s.label() == v).unwrap_or_default();
                }
                self.persist_view();
            }
            "vfilter" => {
                let mut f = ViewFilter::new(words.first().ok_or("名前が必要")?);
                f.rules[0].value = words.get(1).unwrap_or(&"").to_string();
                f.over.color = words.get(2).and_then(|c| u32::from_str_radix(c, 16).ok());
                self.app.view.ext.filters.push(f);
                self.persist_view();
            }
            "vsheet" => {
                let paper = Paper::ALL
                    .into_iter()
                    .find(|p| Some(p.label()) == words.get(2).copied())
                    .unwrap_or_default();
                self.new_sheet(&crate::sheets_ui::NewSheetDlg {
                    number: words.first().ok_or("番号が必要")?.to_string(),
                    name: words.get(1).unwrap_or(&"シート").to_string(),
                    paper,
                    landscape: words.get(3) != Some(&"縦"),
                });
            }
            "vsheetopen" => {
                let id = daidalos_view::sheet::sheets(&self.app.doc)
                    .into_iter()
                    .find(|s| s.1 == rest.trim())
                    .ok_or("シートがありません")?
                    .0;
                self.open_sheet(id);
                self.refresh_sheet(id);
            }
            "vplace" => {
                let (v, s) = rest.split_once(' ').ok_or("vplace ビュー名 シート名")?;
                let v = vid_of(self, v.trim()).ok_or("ビューがありません")?;
                let s = daidalos_view::sheet::sheets(&self.app.doc)
                    .into_iter()
                    .find(|x| x.1 == s.trim())
                    .ok_or("シートがありません")?
                    .0;
                self.view_act(ViewAct::PlaceOn(v, s));
            }
            "vpdf" => {
                let s = self.tabs[self.tab].sheet.ok_or("シートを開いていません")?;
                let tile = kv("tile")
                    .and_then(|t| t.split_once('x'))
                    .and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?)))
                    .unwrap_or((1, 1));
                let m = self.export_pdf(s, kv("all") == Some("1"), words.first().ok_or("出力先が必要")?, tile)?;
                self.app.status = m;
            }
            "vtpl" => {
                let v = self.tabs[self.tab].vid.ok_or("保存済みのビューを開いていません")?;
                self.persist_view();
                let d = daidalos_view::views(&self.app.doc)
                    .into_iter()
                    .find(|x| x.0 == v)
                    .ok_or("ビューなし")?
                    .2;
                let n = daidalos_view::unique_name(&self.app.doc, rest.trim());
                daidalos_view::create_template(self.app.doc_mut(), &n, d);
            }
            "vapply" => {
                let (v, t) = rest.split_once(' ').ok_or("vapply ビュー名 テンプレート名")?;
                let v = vid_of(self, v.trim()).ok_or("ビューがありません")?;
                let t = daidalos_view::templates(&self.app.doc)
                    .into_iter()
                    .find(|x| x.1 == t.trim())
                    .ok_or("テンプレートがありません")?
                    .0;
                self.view_act(ViewAct::ApplyTpl(v, t));
            }
            _ => return Err(format!("不明な動詞 {verb}")),
        }
        Ok(())
    }

    fn prompt_dialog(&mut self, ctx: &Context) {
        let Some(mut p) = self.vu.prompt.take() else { return };
        let (mut open, mut ok) = (true, false);
        egui::Window::new(match p.kind {
            PromptKind::RenameView(_) => "ビューの名前を変更",
            PromptKind::RenameTpl(_) => "テンプレートの名前を変更",
            PromptKind::NewTpl(_) => "ビューテンプレートを作成",
        })
        .collapsible(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .open(&mut open)
        .show(ctx, |ui| {
            let r = ui.text_edit_singleline(&mut p.text);
            ui.horizontal(|ui| {
                ok = ui.button("OK").clicked() || (r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)));
            });
        });
        if ok && !p.text.trim().is_empty() {
            let n = p.text.trim().to_string();
            match p.kind {
                PromptKind::RenameView(id) => {
                    daidalos_view::rename_view(self.app.doc_mut(), id, &n);
                    if let Some(t) = self.tabs.iter_mut().find(|t| t.vid == Some(id)) {
                        t.name = n;
                    }
                }
                PromptKind::RenameTpl(id) => daidalos_view::rename_view(self.app.doc_mut(), id, &n),
                PromptKind::NewTpl(v) => {
                    if self.tabs.get(self.tab).is_some_and(|t| t.vid == Some(v)) {
                        self.persist_view();
                    }
                    if let Some((_, _, d)) = daidalos_view::views(&self.app.doc).into_iter().find(|x| x.0 == v) {
                        let n = daidalos_view::unique_name(&self.app.doc, &n);
                        let t = daidalos_view::create_template(self.app.doc_mut(), &n, d);
                        self.vu.tpl = Some(Some(t));
                        self.app.status = format!("ビューテンプレート {n} を作成");
                    }
                }
            }
        } else if open && !ok {
            self.vu.prompt = Some(p);
        }
    }

    /// 表示/グラフィックスの上書きとフィルタ(今のビューが対象)
    fn vg_dialog(&mut self, ctx: &Context) {
        let Some(mut tab) = self.vu.vg else { return };
        let mut open = true;
        let mut changed = false;
        let cats = self.app.categories();
        let title = format!("表示/グラフィックスの上書き - {}", self.tabs[self.tab].name);
        let locked = self.locked_keys();
        egui::Window::new(title)
            .collapsible(false)
            .default_width(720.0)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .open(&mut open)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut tab, 0, "モデルカテゴリ");
                    ui.selectable_value(&mut tab, 1, "フィルタ");
                });
                ui.separator();
                if locked.iter().any(|k| *k == "vg" || *k == "filters") {
                    ui.colored_label(
                        egui::Color32::from_rgb(160, 90, 200),
                        "ビューテンプレートが制御しています(テンプレート側で変更)",
                    );
                }
                ui.add_enabled_ui(!locked.contains(&if tab == 0 { "vg" } else { "filters" }), |ui| {
                    if tab == 0 {
                        changed |= self.vg_table(ui, &cats);
                    } else {
                        changed |= self.filter_tab(ui, &cats);
                    }
                });
            });
        self.vu.vg = open.then_some(tab);
        if changed {
            self.persist_view();
        }
    }

    fn vg_table(&mut self, ui: &mut Ui, cats: &[String]) -> bool {
        let mut changed = false;
        egui::ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
            egui::Grid::new("vg")
                .striped(true)
                .num_columns(8)
                .spacing([10.0, 4.0])
                .show(ui, |ui| {
                    for h in [
                        "カテゴリ",
                        "表示",
                        "線の色",
                        "線の太さ",
                        "パターン",
                        "透明度 %",
                        "ハーフトーン",
                        "",
                    ] {
                        strong(ui, h);
                    }
                    ui.end_row();
                    for c in cats {
                        ui.label(c);
                        let mut vis = !self.app.view.hidden_categories.contains(c);
                        if ui.checkbox(&mut vis, "").changed() {
                            self.app.view.toggle_category(c);
                            changed = true;
                        }
                        let mut o = self.app.view.ext.vg.get(c).cloned().unwrap_or_default();
                        let before = o.clone();
                        let base = daidalos_view::category_color(c);
                        let mut rgb = o.color.map_or(
                            [
                                (base[0] * 255.0) as u8,
                                (base[1] * 255.0) as u8,
                                (base[2] * 255.0) as u8,
                            ],
                            |v| [(v >> 16) as u8, (v >> 8) as u8, v as u8],
                        );
                        ui.horizontal(|ui| {
                            if ui.color_edit_button_srgb(&mut rgb).changed() {
                                o.color = Some(((rgb[0] as u32) << 16) | ((rgb[1] as u32) << 8) | rgb[2] as u32);
                            }
                            if o.color.is_some() && ui.small_button("×").on_hover_text("既定色に戻す").clicked()
                            {
                                o.color = None;
                            }
                        });
                        ui.add(
                            egui::DragValue::new(&mut o.line_weight)
                                .range(0..=16)
                                .custom_formatter(|v, _| if v == 0.0 { "既定".into() } else { format!("{v}") }),
                        );
                        let cur = o.pattern.clone().unwrap_or_else(|| "既定".into());
                        egui::ComboBox::from_id_salt(("pat", c))
                            .selected_text(cur)
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut o.pattern, None, "既定");
                                for p in PATTERNS {
                                    ui.selectable_value(&mut o.pattern, Some(p.to_string()), p);
                                }
                            });
                        ui.add(egui::Slider::new(&mut o.transparency, 0..=100));
                        ui.checkbox(&mut o.halftone, "");
                        if ui.small_button("リセット").clicked() {
                            o = CatOverride::default();
                            self.app.view.hidden_categories.remove(c);
                            changed = true;
                        }
                        if o != before {
                            changed = true;
                            if o.is_default() {
                                self.app.view.ext.vg.remove(c);
                            } else {
                                self.app.view.ext.vg.insert(c.clone(), o);
                            }
                        }
                        ui.end_row();
                    }
                });
        });
        changed
    }

    fn filter_tab(&mut self, ui: &mut Ui, cats: &[String]) -> bool {
        let mut changed = false;
        let sel = &mut self.vu.filt_sel;
        let fs = &mut self.app.view.ext.filters;
        ui.horizontal(|ui| {
            if ui.button("フィルタを追加").clicked() {
                fs.push(ViewFilter::new(&format!("フィルタ {}", fs.len() + 1)));
                *sel = fs.len() - 1;
                changed = true;
            }
            if ui.add_enabled(*sel < fs.len(), egui::Button::new("削除")).clicked() {
                fs.remove(*sel);
                *sel = sel.saturating_sub(1);
                changed = true;
            }
            if ui
                .add_enabled(*sel > 0 && *sel < fs.len(), egui::Button::new("優先を上げる"))
                .clicked()
            {
                fs.swap(*sel, *sel - 1);
                *sel -= 1;
                changed = true;
            }
            if ui
                .add_enabled(*sel + 1 < fs.len(), egui::Button::new("優先を下げる"))
                .clicked()
            {
                fs.swap(*sel, *sel + 1);
                *sel += 1;
                changed = true;
            }
        });
        ui.separator();
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_min_width(140.0);
                for (i, f) in fs.iter().enumerate() {
                    ui.selectable_value(sel, i, format!("{}. {}", i + 1, f.name));
                }
                if fs.is_empty() {
                    ui.weak("(フィルタなし)");
                }
            });
            ui.add_space(12.0);
            let Some(f) = fs.get_mut(*sel) else { return };
            ui.vertical(|ui| {
                let before = f.clone();
                ui.horizontal(|ui| {
                    ui.label("名前");
                    ui.text_edit_singleline(&mut f.name);
                    ui.selectable_value(&mut f.all, true, "すべてに一致(AND)");
                    ui.selectable_value(&mut f.all, false, "どれかに一致(OR)");
                });
                let mut del = None;
                for (i, r) in f.rules.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        egui::ComboBox::from_id_salt(("rf", i))
                            .selected_text(r.field.label())
                            .show_ui(ui, |ui| {
                                for x in RuleField::ALL {
                                    ui.selectable_value(&mut r.field, x, x.label());
                                }
                            });
                        egui::ComboBox::from_id_salt(("ro", i))
                            .selected_text(r.op.label())
                            .show_ui(ui, |ui| {
                                for x in RuleOp::ALL {
                                    ui.selectable_value(&mut r.op, x, x.label());
                                }
                            });
                        ui.text_edit_singleline(&mut r.value);
                        if r.field == RuleField::Category {
                            egui::ComboBox::from_id_salt(("rc", i))
                                .selected_text("候補")
                                .show_ui(ui, |ui| {
                                    for c in cats {
                                        if ui.selectable_label(false, c).clicked() {
                                            r.value = c.clone();
                                        }
                                    }
                                });
                        }
                        if ui.small_button("×").clicked() {
                            del = Some(i);
                        }
                    });
                }
                if let Some(i) = del {
                    f.rules.remove(i);
                }
                if ui.button("規則を追加").clicked() {
                    f.rules.push(Rule {
                        field: RuleField::Category,
                        op: RuleOp::Equals,
                        value: String::new(),
                    });
                }
                ui.separator();
                ui.label("当てはまる要素の見え方");
                ui.horizontal(|ui| {
                    ui.checkbox(&mut f.over.visible, "表示");
                    let mut rgb = f
                        .over
                        .color
                        .map_or([255, 0, 0], |v| [(v >> 16) as u8, (v >> 8) as u8, v as u8]);
                    let mut use_c = f.over.color.is_some();
                    if ui.checkbox(&mut use_c, "色").changed() {
                        f.over.color = use_c.then_some(0xff0000);
                    }
                    if use_c && ui.color_edit_button_srgb(&mut rgb).changed() {
                        f.over.color = Some(((rgb[0] as u32) << 16) | ((rgb[1] as u32) << 8) | rgb[2] as u32);
                    }
                    ui.checkbox(&mut f.over.halftone, "ハーフトーン");
                    ui.add(egui::Slider::new(&mut f.over.transparency, 0..=100).text("透明度 %"));
                });
                if *f != before {
                    changed = true;
                }
            });
        });
        changed
    }

    /// 適用中のテンプレートが制御している項目
    pub fn locked_keys(&self) -> Vec<&'static str> {
        let Some(t) = self.app.view.ext.template else {
            return Vec::new();
        };
        daidalos_view::templates(&self.app.doc)
            .into_iter()
            .find(|x| x.0 == t)
            .map(|x| {
                TEMPLATE_FIELDS
                    .iter()
                    .map(|f| f.0)
                    .filter(|k| x.2.includes(k))
                    .collect()
            })
            .unwrap_or_default()
    }

    fn template_dialog(&mut self, ctx: &Context) {
        let Some(sel) = self.vu.tpl else { return };
        let mut sel = sel;
        let mut open = true;
        let tpls = daidalos_view::templates(&self.app.doc);
        if sel.is_none_or(|s| !tpls.iter().any(|t| t.0 == s)) {
            sel = tpls.first().map(|t| t.0);
        }
        let mut acts = Vec::new();
        let mut upd: Option<(ElementId, daidalos_view::ViewTemplate)> = None;
        egui::Window::new("ビューテンプレートの管理")
            .collapsible(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .default_width(520.0)
            .max_width(560.0)
            .max_height(360.0)
            .resizable(false)
            .open(&mut open)
            .show(ctx, |ui| {
                ui.set_max_width(540.0);
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        ui.set_min_width(170.0);
                        for t in &tpls {
                            ui.selectable_value(&mut sel, Some(t.0), &t.1);
                        }
                        if tpls.is_empty() {
                            ui.weak("(テンプレートなし)");
                        }
                        ui.separator();
                        if let Some(v) = self.tabs.get(self.tab).and_then(|t| t.vid)
                            && ui.button("今のビューから作成...").clicked()
                        {
                            acts.push(ViewAct::MakeTpl(v));
                        }
                        if let Some(s) = sel {
                            if ui.button("名前を変更...").clicked() {
                                acts.push(ViewAct::RenameTpl(s));
                            }
                            if ui.button("削除").clicked() {
                                acts.push(ViewAct::DeleteTpl(s));
                            }
                        }
                    });
                    ui.add_space(12.0);
                    let Some((id, t)) = sel
                        .and_then(|s| tpls.iter().find(|t| t.0 == s))
                        .map(|t| (t.0, t.2.clone()))
                    else {
                        return;
                    };
                    ui.vertical(|ui| {
                        let mut t2 = t.clone();
                        egui::Grid::new("tplf")
                            .striped(true)
                            .num_columns(3)
                            .spacing([12.0, 4.0])
                            .show(ui, |ui| {
                                strong(ui, "含める");
                                strong(ui, "項目");
                                strong(ui, "値");
                                ui.end_row();
                                for (k, label) in TEMPLATE_FIELDS {
                                    let mut on = t2.includes(k);
                                    if ui.checkbox(&mut on, "").changed() {
                                        t2.include.retain(|x| x != k);
                                        if on {
                                            t2.include.push(k.to_string());
                                        }
                                    }
                                    ui.label(label);
                                    ui.label(template_value(&t2.def, k));
                                    ui.end_row();
                                }
                            });
                        ui.horizontal(|ui| {
                            if let Some(v) = self.tabs.get(self.tab).and_then(|t| t.vid) {
                                if ui.button("このビューに適用").clicked() {
                                    acts.push(ViewAct::ApplyTpl(v, id));
                                }
                                if ui.button("このビューの設定で更新").clicked() {
                                    t2.def = self.tabs[self.tab].def.clone();
                                }
                            }
                        });
                        if t2 != t {
                            upd = Some((id, t2));
                        }
                    });
                });
            });
        if let Some((id, t)) = upd {
            daidalos_view::update_template(self.app.doc_mut(), id, t);
        }
        self.vu.tpl = open.then_some(sel);
        for a in acts {
            self.view_act(a);
        }
    }

    /// 何も選んでいないときのプロパティ: 今のビューの設定
    pub fn view_properties(&mut self, ui: &mut Ui, t: &Theme) {
        if let Some(s) = self.tabs[self.tab].sheet {
            return self.sheet_properties(ui, s);
        }
        let locked = self.locked_keys();
        let tpls = daidalos_view::templates(&self.app.doc);
        let tab = self.tab;
        let kind = kind_for(&self.tabs[tab].def.kind, self.app.layout, self.app.plan_level);
        let mut changed = false;
        let mut rename = None;
        let mut open_tpl = false;
        let mut open_vg = false;
        let mut apply = None;
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new(format!("ビュー: {}", kind.label()))
                        .strong()
                        .color(t.ink.color()),
                );
            });
            egui::Grid::new("viewprops")
                .num_columns(2)
                .spacing([8.0, 4.0])
                .min_col_width(96.0)
                .show(ui, |ui| {
                    ui.label("　名前");
                    let mut n = self.tabs[tab].name.clone();
                    if ui.text_edit_singleline(&mut n).lost_focus() && n != self.tabs[tab].name && !n.trim().is_empty()
                    {
                        rename = Some(n.trim().to_string());
                    }
                    ui.end_row();
                    let ext = &mut self.app.view.ext;
                    let lock = |k: &str| locked.contains(&k.to_string().as_str());
                    ui.label("　縮尺");
                    ui.add_enabled_ui(!lock("scale"), |ui| {
                        let cur = ext.scale.unwrap_or(SCALE as u32);
                        egui::ComboBox::from_id_salt("p-scale")
                            .selected_text(format!("1 : {cur}"))
                            .show_ui(ui, |ui| {
                                for s in SCALES {
                                    if ui.selectable_label(cur == s, format!("1 : {s}")).clicked() {
                                        ext.scale = Some(s);
                                        changed = true;
                                    }
                                }
                            });
                    });
                    ui.end_row();
                    ui.label("　詳細レベル");
                    ui.add_enabled_ui(!lock("detail"), |ui| {
                        egui::ComboBox::from_id_salt("p-detail")
                            .selected_text(ext.detail.label())
                            .show_ui(ui, |ui| {
                                for d in Detail::ALL {
                                    changed |= ui.selectable_value(&mut ext.detail, d, d.label()).changed();
                                }
                            });
                    });
                    ui.end_row();
                    ui.label("　表示スタイル");
                    ui.add_enabled_ui(!lock("style"), |ui| {
                        egui::ComboBox::from_id_salt("p-style")
                            .selected_text(self.app.view.style.label())
                            .show_ui(ui, |ui| {
                                for s in Style::ALL {
                                    changed |= ui.selectable_value(&mut self.app.view.style, s, s.label()).changed();
                                }
                            });
                    });
                    ui.end_row();
                    let ext = &mut self.app.view.ext;
                    if matches!(kind, ViewKind::Plan { .. } | ViewKind::Ceiling { .. }) {
                        ui.label("　ビュー範囲");
                        ui.add_enabled_ui(!lock("view_range"), |ui| {
                            let mut r = ext.range();
                            let before = r;
                            ui.vertical(|ui| {
                                for (label, v) in [
                                    ("上", &mut r.top),
                                    ("切断", &mut r.cut),
                                    ("下", &mut r.bottom),
                                    ("深さ", &mut r.depth),
                                ] {
                                    ui.horizontal(|ui| {
                                        ui.label(format!("{label} (m)"));
                                        ui.add(egui::DragValue::new(v).speed(0.05).suffix(" m"));
                                    });
                                }
                            });
                            if r != before {
                                ext.view_range = Some(r);
                                changed = true;
                            }
                        });
                        ui.end_row();
                    }
                    ui.label("　クロップ領域");
                    ui.add_enabled_ui(!lock("crop"), |ui| {
                        ui.vertical(|ui| {
                            let b = self.app.scene.bounds;
                            let mut on = ext.crop_on;
                            if ui.checkbox(&mut on, "クロップを使う").changed() {
                                ext.crop_on = on;
                                if on && ext.crop.is_none() && !b.is_empty() {
                                    ext.crop = Some([[b.min[0], b.min[1]], [b.max[0], b.max[1]]]);
                                }
                                changed = true;
                            }
                            if let (true, Some(c)) = (ext.crop_on, ext.crop.as_mut()) {
                                let before = *c;
                                ui.horizontal(|ui| {
                                    ui.add(egui::DragValue::new(&mut c[0][0]).speed(0.1).prefix("X0 "));
                                    ui.add(egui::DragValue::new(&mut c[0][1]).speed(0.1).prefix("Y0 "));
                                });
                                ui.horizontal(|ui| {
                                    ui.add(egui::DragValue::new(&mut c[1][0]).speed(0.1).prefix("X1 "));
                                    ui.add(egui::DragValue::new(&mut c[1][1]).speed(0.1).prefix("Y1 "));
                                });
                                changed |= *c != before;
                            }
                        });
                    });
                    ui.end_row();
                    ui.label("　ビューテンプレート");
                    ui.vertical(|ui| {
                        let cur = tpls
                            .iter()
                            .find(|x| Some(x.0) == ext.template)
                            .map_or("<なし>", |x| x.1.as_str());
                        egui::ComboBox::from_id_salt("p-tpl")
                            .selected_text(cur)
                            .show_ui(ui, |ui| {
                                if ui.selectable_label(ext.template.is_none(), "<なし>").clicked() {
                                    ext.template = None;
                                    changed = true;
                                }
                                for x in &tpls {
                                    if ui.selectable_label(Some(x.0) == ext.template, &x.1).clicked() {
                                        apply = Some(x.0);
                                    }
                                }
                            });
                        open_tpl = ui.button("テンプレートを管理...").clicked();
                    });
                    ui.end_row();
                });
            ui.horizontal(|ui| {
                ui.add_space(6.0);
                open_vg = ui.button("表示/グラフィックスの上書き...").clicked();
            });
            ui.add_space(6.0);
        });
        if let Some(n) = rename
            && let Some(vid) = self.tabs[tab].vid
        {
            daidalos_view::rename_view(self.app.doc_mut(), vid, &n);
            self.tabs[tab].name = n;
        }
        if changed {
            self.sync_crop();
            self.persist_view();
        }
        if let (Some(t), Some(v)) = (apply, self.tabs[tab].vid) {
            self.apply_template(v, t);
        }
        if open_tpl {
            self.vu.tpl = Some(self.vu.tpl.flatten());
        }
        if open_vg {
            self.vu.vg = Some(0);
        }
    }

    /// クロップ領域を 3D・2D 共通の切り取り(断面ボックス)へ反映する
    pub fn sync_crop(&mut self) {
        self.app.view.section = self.app.view.ext.crop_box();
    }
}

fn strong(ui: &mut Ui, s: &str) {
    ui.label(egui::RichText::new(s).strong().color(ui.visuals().text_color()));
}

fn template_value(d: &daidalos_view::ViewDef, key: &str) -> String {
    match key {
        "scale" => format!("1 : {}", d.scale),
        "detail" => d.ext.detail.label().into(),
        "style" => d.style.label().into(),
        "categories" => format!("非表示 {} 件", d.hidden_categories.len()),
        "vg" => format!("上書き {} 件", d.ext.vg.len()),
        "filters" => format!("{} 件", d.ext.filters.len()),
        "view_range" => d
            .ext
            .view_range
            .map_or("既定".into(), |r| format!("切断 {:.1} m", r.cut)),
        "crop" => if d.ext.crop_on { "あり" } else { "なし" }.into(),
        _ => String::new(),
    }
}
