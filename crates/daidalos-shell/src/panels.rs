//! サイドパネル(プロジェクトブラウザ・表示とカテゴリ・コマンド検索・アドイン)、下部ペイン、インスペクタ。

use egui::{Align, Color32, Layout, RichText, ScrollArea, Sense, Ui, vec2};
use serde_json::json;

use crate::app::{Bottom, Shell, implemented};
use crate::inspector::{self, Chip, Val};
use crate::palette;
use crate::theme::Theme;
use crate::tree::{self, Node};
use crate::workspace::SideTab;

fn chip_color(t: &Theme, c: Chip) -> Color32 {
    match c {
        Chip::Ok | Chip::Fit => t.ok.color(),
        Chip::Adjust | Chip::Tight => t.warn.color(),
        Chip::Ng | Chip::Over => t.bad.color(),
    }
}

fn chip(ui: &mut Ui, t: &Theme, c: Chip) {
    let col = chip_color(t, c);
    ui.label(
        RichText::new(c.label())
            .small()
            .color(Color32::WHITE)
            .background_color(col),
    );
}

fn tree_ui(ui: &mut Ui, nodes: &[Node], depth: usize) {
    for n in nodes {
        if n.children.is_empty() {
            ui.label(&n.label);
        } else {
            egui::CollapsingHeader::new(format!("{}({})", n.label, n.children.len()))
                .id_salt((depth, &n.label))
                .default_open(depth == 0)
                .show(ui, |ui| tree_ui(ui, &n.children, depth + 1));
        }
    }
}

fn heading(ui: &mut Ui, t: &Theme, s: &str) {
    ui.label(RichText::new(s).strong().color(t.ink.color()));
    ui.separator();
}

impl Shell {
    pub fn side_panel(&mut self, ui: &mut Ui, t: &Theme, tab: SideTab) {
        heading(ui, t, tab.title());
        match tab {
            SideTab::Browser => {
                let nodes = tree::browser(&self.app.doc);
                ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| tree_ui(ui, &nodes, 0));
            }
            SideTab::Categories => self.categories(ui, t),
            SideTab::Commands => self.command_search(ui, t),
            SideTab::Addins => self.addins(ui, t),
        }
    }

    fn categories(&mut self, ui: &mut Ui, t: &Theme) {
        ui.label(RichText::new("Shift+1〜6 と同じ切り替え").small().color(t.mute.color()));
        let mut toggle = None;
        for c in daidalos_viewer::CATEGORIES {
            ui.horizontal(|ui| {
                let mut on = !self.app.view.hidden_categories.contains(c);
                if ui.checkbox(&mut on, c).changed() {
                    toggle = Some(c);
                }
                let col = daidalos_view::category_color(c);
                let to8 = |v: f32| (v * 255.0) as u8;
                let (r, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                ui.painter()
                    .rect_filled(r, 2.0, Color32::from_rgb(to8(col[0]), to8(col[1]), to8(col[2])));
            });
        }
        if let Some(c) = toggle {
            self.app.view.toggle_category(c);
            self.app.plan = None;
        }
    }

    fn command_search(&mut self, ui: &mut Ui, t: &Theme) {
        ui.add(
            egui::TextEdit::singleline(&mut self.cmd_query)
                .hint_text("コマンドを検索")
                .desired_width(f32::INFINITY),
        );
        let cx = self.app.context();
        let rows = palette::rows(self.app.host(), &self.cmd_query, &cx, &implemented);
        ui.label(
            RichText::new(format!("{} 件", rows.len()))
                .small()
                .color(t.mute.color()),
        );
        let mut run = None;
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show_rows(ui, 20.0, rows.len(), |ui, range| {
                for r in &rows[range] {
                    let st = palette::status(r);
                    let mut text = RichText::new(&r.title);
                    if r.disabled.is_some() {
                        text = text.color(t.mute.color());
                    }
                    let resp = ui.add_sized(
                        [ui.available_width(), 18.0],
                        egui::Button::new(text).frame(false).truncate(),
                    );
                    let resp = match st {
                        Some(s) => resp.on_hover_text(format!("{}\n{s}", r.id)),
                        None => resp.on_hover_text(&r.id),
                    };
                    if resp.clicked() {
                        run = Some(r.id.clone());
                    }
                }
            });
        if let Some(id) = run {
            self.run(&id);
        }
    }

    fn addins(&mut self, ui: &mut Ui, t: &Theme) {
        let mut toggle: Option<(String, bool)> = None;
        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            for p in self.app.host().plugins() {
                let m = &p.manifest;
                let state = match (&p.disabled, p.is_active()) {
                    (Some(why), _) => format!("無効: {why}"),
                    (None, true) => "有効・読み込み済み".to_string(),
                    (None, false) => "有効".to_string(),
                };
                ui.horizontal(|ui| {
                    let mut on = p.is_enabled();
                    if ui.checkbox(&mut on, "").on_hover_text("有効 / 無効").changed() {
                        toggle = Some((p.id().to_string(), on));
                    }
                    ui.vertical(|ui| {
                        let name = if m.name.is_empty() { p.id() } else { &m.name };
                        ui.label(RichText::new(name).strong());
                        ui.label(
                            RichText::new(format!("{} · {:?} · v{}", p.id(), m.tier, m.version))
                                .small()
                                .color(t.mute.color()),
                        );
                        let perm = format!(
                            "権限 読 {} / 書 {}{}{}",
                            m.permissions.read.len(),
                            m.permissions.write.len(),
                            if m.permissions.net { " / ネット" } else { "" },
                            if m.permissions.fs.is_empty() {
                                ""
                            } else {
                                " / ファイル"
                            },
                        );
                        ui.label(RichText::new(format!("{state}  {perm}")).small().color(t.mute.color()));
                        if p.stat.calls > 0 {
                            ui.label(
                                RichText::new(format!("{} 回 / {:?}", p.stat.calls, p.stat.total))
                                    .small()
                                    .color(t.mute.color()),
                            );
                        }
                    });
                });
                ui.separator();
            }
        });
        if let Some((id, on)) = toggle {
            match self.app.host_mut().set_enabled(&id, on) {
                Ok(()) => self.push_log("host", format!("{id} を{}にした", if on { "有効" } else { "無効" })),
                Err(e) => self.app.status = e.to_string(),
            }
        }
    }

    pub fn bottom_pane(&mut self, ui: &mut Ui, t: &Theme) {
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.bottom, Bottom::Log, "ジョブ・ログ");
            ui.selectable_value(&mut self.bottom, Bottom::Python, "Python コンソール");
        });
        ui.separator();
        match self.bottom {
            Bottom::Log => {
                ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        for e in &self.log {
                            let s = (e.time_ms / 1000) % 86400;
                            let time = format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60);
                            ui.label(
                                RichText::new(format!("{time}  [{}]  {}", e.plugin, e.msg))
                                    .monospace()
                                    .size(11.0)
                                    .color(t.ink.color()),
                            );
                        }
                    });
            }
            Bottom::Python => {
                // ponytail: 枠だけ。実行は M6(daidalos-py)で配線する
                ui.horizontal(|ui| {
                    egui::ComboBox::from_id_salt("py-sample")
                        .selected_text("サンプル")
                        .show_ui(ui, |ui| {
                            for (name, code) in [
                                ("梁の本数", "import dd\nprint(len(dd.active().query('Beam')))\n"),
                                (
                                    "断面を変更",
                                    "with doc.transaction('断面') as tx:\n    tx.set(e, section='H-300×150')\n",
                                ),
                            ] {
                                if ui.selectable_label(false, name).clicked() {
                                    self.py_code = code.into();
                                }
                            }
                        });
                    ui.add_enabled(false, egui::Button::new("実行(Ctrl Enter)"))
                        .on_disabled_hover_text("Python の実行は M6 で入る");
                    ui.label(RichText::new("起動状態: 未起動(M6)").small().color(t.mute.color()));
                });
                ui.add(
                    egui::TextEdit::multiline(&mut self.py_code)
                        .code_editor()
                        .desired_rows(5)
                        .desired_width(f32::INFINITY),
                );
                ui.label(
                    RichText::new("出力: (まだ何も実行していません)")
                        .small()
                        .color(t.mute.color()),
                );
            }
        }
    }

    pub fn inspector(&mut self, ui: &mut Ui, t: &Theme) {
        heading(ui, t, "プロパティ");
        let sel = self.app.view.selection.clone();
        // 選択が変わったら編集中の値は捨てる
        if sel != self.edits_for {
            self.edits_for = sel.clone();
            self.edits.clear();
        }
        let Some(m) = inspector::build(&self.app.doc, &sel, self.kind_filter.as_deref()) else {
            let ws = self.ws().title.clone();
            let (title, rows) = inspector::idle(&self.ws_id);
            ui.label(RichText::new(format!("{ws}: {title}")).strong());
            ui.label(RichText::new("何も選択していません").small().color(t.mute.color()));
            ui.add_space(6.0);
            for (k, v, c) in rows {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(k).color(t.mute.color()));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if let Some(c) = c {
                            chip(ui, t, c);
                        }
                        ui.label(v);
                    });
                });
            }
            if let Some(n) = daidalos_declui::sample(&self.ws_id).and_then(|j| daidalos_declui::parse(j).ok()) {
                ui.add_space(8.0);
                let mut acts = Vec::new();
                ScrollArea::vertical().show(ui, |ui| {
                    daidalos_declui::show(ui, &n, &mut self.declui, t.accent.color(), &mut acts)
                });
                for a in acts {
                    if let daidalos_declui::Action::Command(c) = a {
                        self.run(&c);
                    }
                }
            }
            return;
        };
        egui::Frame::new()
            .fill(t.panel2.color())
            .inner_margin(6)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&m.summary).strong());
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.add_enabled(false, egui::Button::new("タイプを編集"))
                            .on_disabled_hover_text("M8 以降");
                    });
                });
                if m.kinds.len() > 1 {
                    let cur = self.kind_filter.clone();
                    egui::ComboBox::from_id_salt("kind-filter")
                        .selected_text(
                            cur.as_deref()
                                .map_or("すべて".to_string(), |k| daidalos_command::kind_label(k).to_string()),
                        )
                        .show_ui(ui, |ui| {
                            if ui.selectable_label(cur.is_none(), "すべて").clicked() {
                                self.kind_filter = None;
                            }
                            for (k, n) in &m.kinds {
                                let l = format!("{} ({n})", daidalos_command::kind_label(k));
                                if ui.selectable_label(cur.as_deref() == Some(k), l).clicked() {
                                    self.kind_filter = Some(k.clone());
                                }
                            }
                        });
                }
            });
        let mut apply: Option<(&'static str, &'static str, String)> = None;
        for g in &m.groups {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(g.title).strong());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new(g.plugin).small().color(t.mute.color()));
                });
            });
            ui.separator();
            for f in &g.fields {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(f.label).color(t.mute.color()));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        match (&f.apply, f.choices.is_empty()) {
                            (Some((cmd, arg)), false) => {
                                let cur = match &f.value {
                                    Val::One(s) => s.clone(),
                                    Val::Mixed => String::new(),
                                };
                                let edit = self.edits.entry(f.label).or_insert_with(|| cur.clone()).clone();
                                let changed = edit != cur && !edit.is_empty();
                                if ui.add_enabled(changed, egui::Button::new("適用")).clicked() {
                                    apply = Some((cmd, arg, edit.clone()));
                                }
                                let shown = if edit.is_empty() {
                                    f.value.text().to_string()
                                } else {
                                    edit
                                };
                                egui::ComboBox::from_id_salt(f.label)
                                    .selected_text(shown)
                                    .show_ui(ui, |ui| {
                                        for c in &f.choices {
                                            if ui.selectable_label(false, c).clicked() {
                                                self.edits.insert(f.label, c.clone());
                                            }
                                        }
                                    });
                            }
                            _ => {
                                ui.label(f.value.text());
                            }
                        }
                    });
                });
            }
        }
        if let Some((cmd, arg, v)) = apply {
            // 1 つの Tx として commit される(コマンドの単一経路)
            self.run_args(cmd, json!({ arg: v }));
            self.edits.clear();
        }
    }
}
