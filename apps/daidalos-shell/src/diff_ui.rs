//! モデル比較の画面: 比較ダイアログ・差分パネル(一覧・統計・表示)・凡例・プロパティの「比較」グループ。

use daidalos_core::ElementId;
use daidalos_diff::{DiffOpts, GroupBy, Stats, Status, kind_label};
use daidalos_viewer::diff::{self, DiffMode, Focus, color_of};
use egui::{Align2, Color32, Context, FontId, RichText, Sense, Ui, pos2, vec2};

use crate::app::Shell;
use crate::panels::{pcat, prow_text};
use crate::theme::Theme;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Src {
    /// 別の .dai(複数ならフロアごとのファイルを 1 つの旧版にまとめる)
    Files,
    /// 保存しておいた今の状態
    Snapshot,
    /// Undo 履歴の N 手前
    History,
    /// ディスク上の保存済みの版
    Saved,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    List,
    Stats,
    View,
}

pub struct DiffUi {
    pub open: bool,
    pub src: Src,
    pub files: Vec<String>,
    pub steps: usize,
    pub move_mm: f64,
    pub size_mm: f64,
    pub rot_deg: f64,
    pub cats: Vec<(String, bool)>,
    pub levels: Vec<(String, bool)>,
    pub msg: String,
    pub panel: bool,
    pub tab: Tab,
    pub group: GroupBy,
    pub sort: (usize, bool),
    pub filter: String,
    pub only_changed: bool,
    pub snap: Option<(daidalos_core::Document, daidalos_geom::Geom)>,
    stats: Option<(u64, GroupBy, Stats)>,
    /// 手動の対応づけの入力(旧の要素・新の要素)
    pub pair: (Option<ElementId>, Option<ElementId>),
    /// 中央のビューポートの範囲(ウィンドウ・凡例の置き場)
    pub vp: egui::Rect,
    /// 画面確認用: 下ペインを最小にする
    pub clean: bool,
}

impl Default for DiffUi {
    fn default() -> Self {
        Self {
            open: false,
            src: Src::Files,
            files: Vec::new(),
            steps: 1,
            move_mm: 5.0,
            size_mm: 1.0,
            rot_deg: 0.5,
            cats: Vec::new(),
            levels: Vec::new(),
            msg: String::new(),
            panel: false,
            tab: Tab::List,
            group: GroupBy::Kind,
            sort: (9, false),
            filter: String::new(),
            only_changed: true,
            snap: None,
            stats: None,
            pair: (None, None),
            vp: egui::Rect::from_min_size(pos2(300.0, 200.0), vec2(1300.0, 700.0)),
            clean: false,
        }
    }
}

fn short(v: &Option<serde_json::Value>) -> String {
    let s = match v {
        None => "(なし)".to_string(),
        Some(serde_json::Value::String(s)) => s.clone(),
        Some(v) => v.to_string(),
    };
    if s.chars().count() > 36 {
        format!("{}…", s.chars().take(36).collect::<String>())
    } else {
        s
    }
}

fn head(t: &str) -> RichText {
    RichText::new(t).size(13.0)
}

fn mm(v: f64) -> String {
    format!("{:+.0}", v * 1000.0)
}

fn dist_label(d: f64) -> String {
    if d >= 1.0 {
        format!("{d:.2} m")
    } else {
        format!("{:.0} mm", d * 1000.0)
    }
}

fn c32(c: [f32; 4]) -> Color32 {
    Color32::from_rgb((c[0] * 255.0) as u8, (c[1] * 255.0) as u8, (c[2] * 255.0) as u8)
}

impl Shell {
    pub fn diff_open(&mut self, id: &str) -> bool {
        match id {
            "io.diff" => {
                let u = &mut self.diff;
                u.open = true;
                u.cats = self.app.categories().into_iter().map(|c| (c, true)).collect();
                u.levels = self.app.floor_list().into_iter().map(|f| (f.1, true)).collect();
                if self.app.project_path().is_none() && u.src == Src::Saved {
                    u.src = Src::Files;
                }
            }
            "io.diff.end" => self.app.diff_end(),
            "io.diff.csv" => {
                let _ = self.diff_export_csv(None);
            }
            "io.diff.report" => {
                let _ = self.diff_export_report(None);
            }
            _ => return false,
        }
        true
    }

    fn diff_opts(&self) -> DiffOpts {
        let u = &self.diff;
        let pick = |v: &[(String, bool)]| {
            (v.iter().any(|x| !x.1)).then(|| v.iter().filter(|x| x.1).map(|x| x.0.clone()).collect())
        };
        DiffOpts {
            move_tol: u.move_mm / 1000.0,
            size_tol: u.size_mm / 1000.0,
            rot_tol: u.rot_deg.to_radians(),
            categories: pick(&u.cats),
            levels: pick(&u.levels),
            ..Default::default()
        }
    }

    /// 旧版を作って比較を始める
    pub fn diff_run(&mut self) -> Result<String, String> {
        let old = match self.diff.src {
            Src::Files => {
                if self.diff.files.is_empty() {
                    return Err("旧版の .dai を選んでください".into());
                }
                let mut v = Vec::new();
                for f in &self.diff.files {
                    v.push(daidalos_viewer::App::diff_open_old(std::path::Path::new(f))?);
                }
                v
            }
            Src::Snapshot => vec![
                self.diff
                    .snap
                    .take()
                    .ok_or("保存したスナップショットがありません(先に「今の状態を保存」)")?,
            ],
            Src::History => {
                if self.app.doc.undo_len() == 0 {
                    return Err("Undo 履歴がありません".into());
                }
                vec![self.app.diff_snapshot_back(self.diff.steps)]
            }
            Src::Saved => {
                let p = self
                    .app
                    .project_path()
                    .ok_or("保存済みのファイルがありません")?
                    .to_path_buf();
                vec![daidalos_viewer::App::diff_open_old(&p)?]
            }
        };
        let label = match self.diff.src {
            Src::Files => self.diff.files.join(" + "),
            Src::Snapshot => "スナップショット".into(),
            Src::History => format!("Undo {} 手前", self.diff.steps),
            Src::Saved => "保存済みの版".into(),
        };
        let opts = self.diff_opts();
        let msg = self.app.diff_start(old, &label, opts);
        self.diff.panel = true;
        self.diff.open = false;
        self.diff.stats = None;
        self.diff.msg = msg.clone();
        Ok(msg)
    }

    pub fn diff_dialog(&mut self, ctx: &Context) {
        if !self.diff.open {
            return;
        }
        let vp = self.diff.vp;
        let mut open = true;
        let (mut run, mut snap) = (false, false);
        let has_proj = self.app.project_path().is_some();
        let undo = self.app.doc.undo_len();
        let u = &mut self.diff;
        egui::Window::new("モデルを比較")
            .collapsible(false)
            .default_width(520.0)
            .pivot(Align2::CENTER_CENTER)
            .default_pos(vp.center())
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label(head("比較元(旧版)"));
                ui.horizontal(|ui| {
                    ui.radio_value(&mut u.src, Src::Files, "別の .dai ファイル");
                    ui.radio_value(&mut u.src, Src::Snapshot, "スナップショット");
                    ui.radio_value(&mut u.src, Src::History, "履歴の時点");
                    ui.add_enabled_ui(has_proj, |ui| ui.radio_value(&mut u.src, Src::Saved, "保存済みの版"));
                });
                match u.src {
                    Src::Files => {
                        ui.label("複数の .dai(フロアごとの平面図など)を選ぶと、1 つの旧版にまとめ、レベル名・標高で対応づけます。");
                        let mut del = None;
                        for (i, f) in u.files.iter().enumerate() {
                            ui.horizontal(|ui| {
                                if ui.small_button("✕").clicked() {
                                    del = Some(i);
                                }
                                ui.label(f);
                            });
                        }
                        if let Some(i) = del {
                            u.files.remove(i);
                        }
                        if ui.button("ファイルを追加…").clicked()
                            && let Some(p) = rfd::FileDialog::new().add_filter("Daidalos", &["dai"]).pick_file()
                        {
                            u.files.push(p.to_string_lossy().into_owned());
                        }
                    }
                    Src::Snapshot => {
                        ui.horizontal(|ui| {
                            snap = ui.button("今の状態を保存").clicked();
                            ui.label(if u.snap.is_some() {
                                "保存済み(以降の編集と比べます)"
                            } else {
                                "まだ保存していません"
                            });
                        });
                    }
                    Src::History => {
                        ui.horizontal(|ui| {
                            ui.label("Undo で戻す手数");
                            ui.add(egui::DragValue::new(&mut u.steps).range(1..=undo.max(1)));
                            ui.label(format!("(履歴 {undo} 手)"));
                        });
                    }
                    Src::Saved => {
                        ui.label("ディスク上の .dai(最後に保存した版)と今のモデルを比べます。");
                    }
                }
                ui.separator();
                ui.label(head("許容値"));
                ui.horizontal(|ui| {
                    ui.label("移動");
                    ui.add(egui::DragValue::new(&mut u.move_mm).range(0.0..=1000.0).suffix(" mm"));
                    ui.label("寸法");
                    ui.add(egui::DragValue::new(&mut u.size_mm).range(0.0..=1000.0).suffix(" mm"));
                    ui.label("回転");
                    ui.add(egui::DragValue::new(&mut u.rot_deg).range(0.0..=45.0).suffix(" °"));
                });
                ui.separator();
                ui.label(head("比較対象の絞り込み"));
                for (title, list) in [("カテゴリ", &mut u.cats), ("レベル", &mut u.levels)] {
                    egui::CollapsingHeader::new(format!(
                        "{title}({}/{})",
                        list.iter().filter(|x| x.1).count(),
                        list.len()
                    ))
                    .id_salt(title)
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            for (n, on) in list.iter_mut() {
                                ui.checkbox(on, if n.is_empty() { "(なし)" } else { n.as_str() });
                            }
                        });
                    });
                }
                ui.separator();
                ui.horizontal(|ui| {
                    run = ui.button("比較する").clicked();
                    ui.label(&u.msg);
                });
            });
        self.diff.open = open && self.diff.open;
        if snap {
            self.diff.snap = Some(self.app.diff_snapshot_now());
        }
        if run && let Err(e) = self.diff_run() {
            self.diff.msg = e;
        }
    }

    /// ビューポート上の凡例(色の意味と件数)
    pub fn diff_legend(&mut self, ctx: &Context) {
        let Some(s) = &self.app.diff else { return };
        let rows: Vec<(Status, usize)> = Status::ALL.iter().map(|st| (*st, s.diff.count(*st))).collect();
        let mode = s.mode;
        egui::Area::new(egui::Id::unique("diff-legend"))
            .pivot(Align2::LEFT_BOTTOM)
            .fixed_pos(self.diff.vp.left_bottom() + vec2(14.0, -44.0))
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.label(head(&format!("比較: {}", mode.label())));
                    for (st, n) in rows {
                        ui.horizontal(|ui| {
                            let (r, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                            ui.painter().rect_filled(r, 2.0, c32(color_of(st)));
                            ui.label(format!("{}  {n}", st.label()));
                        });
                    }
                    ui.label(RichText::new("→ 旧位置から新位置").small());
                });
            });
    }

    pub fn diff_panel(&mut self, ctx: &Context) {
        if self.app.diff.is_none() || !self.diff.panel {
            return;
        }
        let mut open = true;
        let mut end = false;
        egui::Window::new("モデル比較")
            .collapsible(true)
            .default_width(400.0)
            .default_height(600.0)
            .pivot(Align2::RIGHT_TOP)
            .default_pos(self.diff.vp.right_top() + vec2(-12.0, 12.0))
            .open(&mut open)
            .show(ctx, |ui| {
                let label = self.app.diff.as_ref().map(|s| s.label.clone()).unwrap_or_default();
                ui.label(RichText::new(format!("旧: {label}")).small());
                ui.horizontal(|ui| {
                    for (t, l) in [(Tab::List, "変更点"), (Tab::Stats, "統計"), (Tab::View, "表示")] {
                        ui.selectable_value(&mut self.diff.tab, t, l);
                    }
                    if ui.button("比較を終了").clicked() {
                        end = true;
                    }
                });
                ui.separator();
                match self.diff.tab {
                    Tab::List => self.diff_list(ui),
                    Tab::Stats => self.diff_stats(ui),
                    Tab::View => self.diff_view_tab(ui),
                }
            });
        if end || !open {
            self.app.diff_end();
            self.diff.panel = false;
        }
    }

    fn diff_list(&mut self, ui: &mut Ui) {
        let Some(s) = &mut self.app.diff else { return };
        let mut changed = false;
        ui.horizontal_wrapped(|ui| {
            for (i, st) in [Status::Added, Status::Removed, Status::Moved, Status::Changed]
                .iter()
                .enumerate()
            {
                let n = s.diff.count(*st);
                let c = c32(color_of(*st));
                changed |= ui
                    .checkbox(&mut s.vis[i], RichText::new(format!("{} {n}", st.label())).color(c))
                    .changed();
            }
            let n = s.diff.count(Status::Unchanged);
            changed |= ui.checkbox(&mut s.show_unchanged, format!("変更なし {n}")).changed();
        });
        ui.horizontal(|ui| {
            ui.label("絞り込み");
            ui.text_edit_singleline(&mut self.diff.filter);
        });
        let f = self.diff.filter.to_lowercase();
        let d = &s.diff;
        // (状態, カテゴリ) ごとの行(クリックで選択)
        type Row = (ElementId, String, String, Focus);
        let mut groups: std::collections::BTreeMap<(usize, String), Vec<Row>> = Default::default();
        let mut add = |st: Status, rank: usize, cat: &str, name: &str, id: ElementId, detail: String, fo: Focus| {
            if !s.shown(st) || (!f.is_empty() && !format!("{name}{detail}{cat}").to_lowercase().contains(&f)) {
                return;
            }
            groups
                .entry((rank, cat.to_string()))
                .or_default()
                .push((id, name.to_string(), detail, fo));
        };
        for k in &d.added {
            if let Some(e) = d.elem_b(*k) {
                add(Status::Added, 0, &e.category, &e.name, *k, kind_of(e), Focus::New);
            }
        }
        for k in &d.removed {
            if let Some(e) = d.elem_a(*k) {
                add(
                    Status::Removed,
                    1,
                    &e.category,
                    &e.name,
                    diff::ghost_id(*k),
                    kind_of(e),
                    Focus::Old,
                );
            }
        }
        for m in &d.moved {
            if let Some(e) = d.elem_b(m.pair.b) {
                let det = if m.dist > 0.0 {
                    format!(
                        "{}  Δ({}, {}, {}) mm",
                        dist_label(m.dist),
                        mm(m.delta[0]),
                        mm(m.delta[1]),
                        mm(m.delta[2])
                    )
                } else {
                    format!("回転 {:+.1}°", m.rot.to_degrees())
                };
                add(Status::Moved, 2, &e.category, &e.name, m.pair.b, det, Focus::Both);
            }
        }
        for (p, c) in &d.changed {
            if let Some(e) = d.elem_b(p.b) {
                let det = if let Some((a, b)) = &c.name {
                    format!("名前 {a} → {b}")
                } else if let Some(pc) = c.props.first() {
                    format!("{}: {} → {}", pc.component, short(&pc.old), short(&pc.new))
                } else if let Some((a, b)) = &c.shape {
                    format!(
                        "寸法 {:.2}×{:.2}×{:.2} → {:.2}×{:.2}×{:.2}",
                        a[0], a[1], a[2], b[0], b[1], b[2]
                    )
                } else if let Some((a, b)) = &c.level {
                    format!("レベル {a} → {b}")
                } else if let Some((a, b)) = &c.category {
                    format!("カテゴリ {a} → {b}")
                } else {
                    String::new()
                };
                add(Status::Changed, 3, &e.category, &e.name, p.b, det, Focus::New);
            }
        }
        let sel = self.app.view.selection.clone();
        let mut pick = None;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .max_height(470.0)
            .show(ui, |ui| {
                let st_of = [Status::Added, Status::Removed, Status::Moved, Status::Changed];
                let mut cur = usize::MAX;
                for ((rank, cat), rows) in &groups {
                    if *rank != cur {
                        cur = *rank;
                        let n: usize = groups.iter().filter(|(k, _)| k.0 == *rank).map(|(_, v)| v.len()).sum();
                        ui.label(
                            RichText::new(format!("■ {}  {n}", st_of[*rank].label()))
                                .color(c32(color_of(st_of[*rank])))
                                .strong(),
                        );
                    }
                    let title = format!(
                        "{}  ({})",
                        if cat.is_empty() { "(カテゴリなし)" } else { cat },
                        rows.len()
                    );
                    egui::CollapsingHeader::new(title)
                        .id_salt((rank, cat))
                        .default_open(rows.len() <= 12)
                        .show(ui, |ui| {
                            for (id, name, detail, fo) in rows.iter().take(300) {
                                let on = sel.contains(id) || sel.contains(&diff::ghost_key(*id)) && diff::is_ghost(*id);
                                let r = ui.selectable_label(on, format!("{name}   {detail}"));
                                if r.clicked() {
                                    pick = Some((*id, *fo));
                                }
                            }
                            if rows.len() > 300 {
                                ui.label(format!("…ほか {} 件(絞り込みで探す)", rows.len() - 300));
                            }
                        });
                }
                if groups.is_empty() {
                    ui.label("表示する変更点がありません");
                }
            });
        if let Some((id, fo)) = pick {
            self.app.diff_select(id, fo);
        }
        if changed {
            self.app.diff_changed();
        }
    }

    fn diff_stats(&mut self, ui: &mut Ui) {
        let Some(s) = &self.app.diff else { return };
        let gen_ = s.rev;
        ui.horizontal(|ui| {
            ui.label("集計");
            for g in [GroupBy::Kind, GroupBy::Category, GroupBy::Level] {
                ui.selectable_value(&mut self.diff.group, g, g.label());
            }
            ui.label("絞り込み");
            ui.add(egui::TextEdit::singleline(&mut self.diff.filter).desired_width(90.0));
            ui.checkbox(&mut self.diff.only_changed, "変更のある行だけ");
        });
        let g = self.diff.group;
        if self.diff.stats.as_ref().is_none_or(|c| c.0 != gen_ || c.1 != g) {
            let st = daidalos_diff::stats(&s.diff, g);
            self.diff.stats = Some((gen_, g, st));
        }
        let st = &self.diff.stats.as_ref().expect("作った").2;
        let f = self.diff.filter.to_lowercase();
        let mut rows: Vec<&daidalos_diff::StatRow> = st
            .rows
            .iter()
            .filter(|r| f.is_empty() || r.group.to_lowercase().contains(&f))
            .filter(|r| !self.diff.only_changed || r.added + r.removed + r.moved + r.changed > 0)
            .collect();
        let (col, asc) = self.diff.sort;
        let key = |r: &daidalos_diff::StatRow| -> f64 {
            let d = r.delta();
            match col {
                1 => r.added as f64,
                2 => r.removed as f64,
                3 => r.moved as f64,
                4 => r.changed as f64,
                5 => r.unchanged as f64,
                6 => d.length,
                7 => d.area,
                8 => d.volume,
                9 => (r.added + r.removed + r.moved + r.changed) as f64,
                _ => 0.0,
            }
        };
        if col == 0 {
            rows.sort_by(|a, b| a.group.cmp(&b.group));
        } else {
            rows.sort_by(|a, b| key(a).total_cmp(&key(b)));
        }
        if !asc {
            rows.reverse();
        }
        // 積み上げ棒グラフ(追加・削除・移動・変更の件数)
        let top: Vec<_> = {
            let mut t = rows.clone();
            t.sort_by_key(|r| std::cmp::Reverse(r.added + r.removed + r.moved + r.changed));
            t.into_iter()
                .filter(|r| r.added + r.removed + r.moved + r.changed > 0)
                .take(10)
                .collect()
        };
        let max = top
            .iter()
            .map(|r| r.added + r.removed + r.moved + r.changed)
            .max()
            .unwrap_or(1)
            .max(1) as f32;
        let (rect, _) = ui.allocate_exact_size(
            vec2(ui.available_width(), 16.0 * top.len().max(1) as f32 + 4.0),
            Sense::hover(),
        );
        let p = ui.painter();
        let lw = 76.0;
        for (i, r) in top.iter().enumerate() {
            let y = rect.top() + 2.0 + i as f32 * 16.0;
            p.text(
                pos2(rect.left(), y + 7.0),
                Align2::LEFT_CENTER,
                &r.group,
                FontId::proportional(11.0),
                ui.visuals().text_color(),
            );
            let mut x = rect.left() + lw;
            let w = rect.width() - lw - 36.0;
            for (n, st) in [
                (r.added, Status::Added),
                (r.removed, Status::Removed),
                (r.moved, Status::Moved),
                (r.changed, Status::Changed),
            ] {
                let dx = w * n as f32 / max;
                if dx > 0.0 {
                    p.rect_filled(
                        egui::Rect::from_min_size(pos2(x, y + 1.0), vec2(dx, 12.0)),
                        1.0,
                        c32(color_of(st)),
                    );
                    x += dx;
                }
            }
            p.text(
                pos2(x + 4.0, y + 7.0),
                Align2::LEFT_CENTER,
                format!("{}", r.added + r.removed + r.moved + r.changed),
                FontId::proportional(10.5),
                ui.visuals().weak_text_color(),
            );
        }
        ui.add_space(4.0);
        let heads = [
            "",
            "追加",
            "削除",
            "移動",
            "変更",
            "不変",
            "延長Δm",
            "面積Δm²",
            "体積Δm³",
            "変更計",
        ];
        egui::ScrollArea::both()
            .auto_shrink([false, true])
            .max_height(300.0)
            .show(ui, |ui| {
                egui::Grid::new("diff-stats")
                    .striped(true)
                    .num_columns(10)
                    .show(ui, |ui| {
                        for (i, h) in heads.iter().enumerate() {
                            let l = if i == col {
                                format!("{h}{}", if asc { "▲" } else { "▼" })
                            } else {
                                h.to_string()
                            };
                            let l = if i == 0 {
                                format!(
                                    "{}{}",
                                    g.label(),
                                    if col == 0 { if asc { "▲" } else { "▼" } } else { "" }
                                )
                            } else {
                                l
                            };
                            if ui
                                .add(
                                    egui::Label::new(RichText::new(l).color(ui.visuals().text_color()))
                                        .sense(Sense::click()),
                                )
                                .clicked()
                            {
                                self.diff.sort = (i, if i == col { !asc } else { i == 0 });
                            }
                        }
                        ui.end_row();
                        let fmt = |v: f64, d: usize| {
                            if v.abs() < 5e-4 {
                                "0".to_string()
                            } else {
                                format!("{v:+.d$}")
                            }
                        };
                        for r in rows.iter().copied().chain(Some(&st.total)) {
                            let d = r.delta();
                            ui.label(&r.group);
                            for n in [r.added, r.removed, r.moved, r.changed, r.unchanged] {
                                ui.label(n.to_string());
                            }
                            ui.label(fmt(d.length, 1));
                            ui.label(fmt(d.area, 1));
                            ui.label(fmt(d.volume, 2));
                            ui.label((r.added + r.removed + r.moved + r.changed).to_string());
                            ui.end_row();
                        }
                    });
            });
        ui.horizontal(|ui| {
            if ui.button("統計を CSV に書き出す").clicked()
                && let Some(p) = rfd::FileDialog::new().set_file_name("diff-stats.csv").save_file()
            {
                let _ = std::fs::write(p, format!("\u{feff}{}", daidalos_diff::stats_csv(st, g)));
            }
        });
    }

    fn diff_view_tab(&mut self, ui: &mut Ui) {
        let Some(s) = &mut self.app.diff else { return };
        let mut changed = false;
        ui.label(head("表示モード"));
        for m in DiffMode::ALL {
            changed |= ui.radio_value(&mut s.mode, m, m.label()).changed();
        }
        changed |= ui
            .add(egui::Slider::new(&mut s.alpha, 0.05..=1.0).text("旧版の透明度"))
            .changed();
        if s.mode == DiffMode::Swipe {
            changed |= ui
                .add(egui::Slider::new(&mut s.swipe, 0.0..=1.0).text("境界"))
                .changed();
        }
        changed |= ui
            .checkbox(&mut s.show_unchanged, "変更のない要素を表示(薄いグレー)")
            .changed();
        ui.separator();
        ui.label(head("許容値(比べ直す)"));
        let mut recompute = false;
        ui.horizontal(|ui| {
            let mut mmv = s.opts.move_tol * 1000.0;
            if ui
                .add(egui::DragValue::new(&mut mmv).range(0.0..=1000.0).suffix(" mm"))
                .changed()
            {
                s.opts.move_tol = mmv / 1000.0;
                recompute = true;
            }
            ui.label("移動");
        });
        ui.separator();
        ui.label(head("対応づけの修正"));
        ui.label("追加と削除を 1 つずつ選び「同じ要素」にすると、移動・変更として比べ直します。");
        let sel = self.app.view.selection.clone();
        let dff = &s.diff;
        let added = sel.iter().find(|i| dff.status_b(**i) == Some(Status::Added)).copied();
        let removed = sel
            .iter()
            .find(|i| diff::is_ghost(**i) && dff.status_a(diff::ghost_key(**i)) == Some(Status::Removed))
            .map(|i| diff::ghost_key(*i));
        ui.horizontal(|ui| {
            if ui.button("追加と削除をひもづける").clicked() {
                self.diff.pair = (removed.or(self.diff.pair.0), added.or(self.diff.pair.1));
            }
            ui.label(format!(
                "旧 {} / 新 {}",
                self.diff.pair.0.map_or("-".to_string(), |i| dff
                    .elem_a(i)
                    .map_or("?".into(), |e| e.name.clone())),
                self.diff.pair.1.map_or("-".to_string(), |i| dff
                    .elem_b(i)
                    .map_or("?".into(), |e| e.name.clone()))
            ));
        });
        if let (Some(a), Some(b)) = self.diff.pair {
            s.opts = s.opts.with_manual(a, b);
            self.diff.pair = (None, None);
            recompute = true;
        }
        ui.separator();
        let mut save_view = false;
        ui.horizontal(|ui| {
            save_view = ui.button("比較ビューとして保存(シートに置ける)").clicked();
        });
        ui.horizontal(|ui| {
            if ui.button("差分を CSV に書き出す").clicked() {
                let _ = self.diff_export_csv(None);
            }
            if ui.button("差分レポート(HTML)").clicked() {
                let _ = self.diff_export_report(None);
            }
        });
        if save_view {
            let _ = self.diff_save_view();
        }
        if recompute {
            self.app.diff_recompute();
            self.diff.stats = None;
        } else if changed {
            self.app.diff_changed();
        }
    }

    /// 今のレベルの差分図を「比較ビュー」として保存する(シートの配置に使える)
    pub fn diff_save_view(&mut self) -> Result<String, String> {
        let s = self.app.diff.as_ref().ok_or("比較していません")?;
        let def = daidalos_view::ViewDef {
            kind: daidalos_view::ViewKind::Compare {
                elevation: self.app.plan_level,
            },
            scale: 100,
            ..Default::default()
        };
        let name = daidalos_view::unique_name(
            &self.app.doc,
            &format!("比較: {}", s.label.rsplit('/').next().unwrap_or("")),
        );
        daidalos_view::save_view(self.app.doc_mut(), &name, def);
        self.app.status = format!("比較ビュー {name} を保存(比較中だけ図が出ます)");
        Ok(name)
    }

    pub fn diff_export_csv(&mut self, path: Option<&str>) -> Result<String, String> {
        let s = self.app.diff.as_ref().ok_or("比較していません")?;
        let text = format!("\u{feff}{}", daidalos_diff::csv(&s.diff));
        let p = match path {
            Some(p) => std::path::PathBuf::from(p),
            None => rfd::FileDialog::new()
                .set_file_name("diff.csv")
                .save_file()
                .ok_or("取り消しました")?,
        };
        std::fs::write(&p, text).map_err(|e| e.to_string())?;
        Ok(format!("差分 CSV を書き出しました: {}", p.display()))
    }

    pub fn diff_export_report(&mut self, path: Option<&str>) -> Result<String, String> {
        if self.app.diff.is_none() {
            return Err("比較していません".into());
        }
        let figs = self.app.diff_figures();
        let s = self.app.diff.as_ref().ok_or("比較していません")?;
        let html = daidalos_viewer::diff_report::html(s, &self.app.doc, Some(&figs));
        let p = match path {
            Some(p) => std::path::PathBuf::from(p),
            None => rfd::FileDialog::new()
                .set_file_name("diff-report.html")
                .save_file()
                .ok_or("取り消しました")?,
        };
        std::fs::write(&p, html).map_err(|e| e.to_string())?;
        Ok(format!("差分レポートを書き出しました: {}", p.display()))
    }

    /// プロパティ欄の「比較」グループ(選択した要素の差分)
    pub fn diff_properties(&mut self, ui: &mut Ui, t: &Theme) {
        let Some(s) = &self.app.diff else { return };
        let Some(&id) = self.app.view.selection.first() else {
            return;
        };
        let d = &s.diff;
        let (a_key, b_key) = if diff::is_ghost(id) {
            (Some(diff::ghost_key(id)), None)
        } else {
            (d.matched_by.get(&id).map(|m| m.0), Some(id))
        };
        let st = b_key
            .and_then(|b| d.status_b(b))
            .or_else(|| a_key.and_then(|a| d.status_a(a)));
        let Some(st) = st else { return };
        pcat(ui, t, "比較", "daidalos-diff");
        let chip = (st.label(), c32(color_of(st)));
        let name = b_key
            .and_then(|b| d.elem_b(b))
            .or_else(|| a_key.and_then(|a| d.elem_a(a)))
            .map(|e| e.name.clone())
            .unwrap_or_default();
        prow_text(ui, t, "状態", &name, Some(chip));
        if let Some(m) = b_key.and_then(|b| d.matched_by.get(&b)) {
            prow_text(ui, t, "対応づけ", m.1.label(), None);
        }
        let mut focus = None;
        if let Some(m) = b_key.and_then(|b| d.moved_of(b)) {
            if m.dist > 0.0 {
                prow_text(ui, t, "移動距離", &dist_label(m.dist), None);
                prow_text(
                    ui,
                    t,
                    "移動ベクトル",
                    &format!("({}, {}, {}) mm", mm(m.delta[0]), mm(m.delta[1]), mm(m.delta[2])),
                    None,
                );
                let ang = m.delta[1].atan2(m.delta[0]).to_degrees();
                prow_text(ui, t, "方向(東から)", &format!("{ang:.1}°"), None);
            }
            if m.rot.abs() > 0.0 {
                prow_text(ui, t, "回転", &format!("{:+.2}°", m.rot.to_degrees()), None);
            }
            prow_text(
                ui,
                t,
                "旧位置",
                &format!("{:.2}, {:.2}, {:.2} m", m.from[0], m.from[1], m.from[2]),
                None,
            );
            prow_text(
                ui,
                t,
                "新位置",
                &format!("{:.2}, {:.2}, {:.2} m", m.to[0], m.to[1], m.to[2]),
                None,
            );
        }
        if let Some(c) = b_key.and_then(|b| d.changed_of(b)) {
            if let Some((a, b)) = &c.name {
                prow_text(ui, t, "名前", &format!("{a} → {b}"), None);
            }
            if let Some((a, b)) = &c.category {
                prow_text(ui, t, "カテゴリ", &format!("{a} → {b}"), None);
            }
            if let Some((a, b)) = &c.level {
                prow_text(ui, t, "レベル", &format!("{a} → {b}"), None);
            }
            if let Some((a, b)) = &c.shape {
                prow_text(
                    ui,
                    t,
                    "外形寸法(旧)",
                    &format!("{:.3} × {:.3} × {:.3}", a[0], a[1], a[2]),
                    None,
                );
                prow_text(
                    ui,
                    t,
                    "外形寸法(新)",
                    &format!("{:.3} × {:.3} × {:.3}", b[0], b[1], b[2]),
                    None,
                );
            }
            for p in c.props.iter().take(12) {
                prow_text(
                    ui,
                    t,
                    &p.component,
                    &format!("{} → {}", short(&p.old), short(&p.new)),
                    None,
                );
            }
        }
        // 室・床などの面積の増減
        if let (Some(a), Some(b)) = (a_key.and_then(|a| d.elem_a(a)), b_key.and_then(|b| d.elem_b(b)))
            && (a.qty.area - b.qty.area).abs() > 1e-6
        {
            prow_text(
                ui,
                t,
                "面積",
                &format!("{:.2} → {:.2} m²", a.qty.area, b.qty.area),
                None,
            );
        }
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            if a_key.is_some() && ui.button("旧位置を表示").clicked() {
                focus = Some(Focus::Old);
            }
            if b_key.is_some() && ui.button("新位置を表示").clicked() {
                focus = Some(Focus::New);
            }
        });
        if let Some(f) = focus {
            self.app.diff_select(id, f);
        }
    }

    /// 台本の `diff <動詞>`
    pub fn diff_script(&mut self, rest: &str) -> Result<(), String> {
        let (verb, arg) = rest.split_once(' ').map_or((rest, ""), |(a, b)| (a, b.trim()));
        match verb {
            "open" => {
                self.diff_open("io.diff");
            }
            "file" => self.diff.files.push(arg.into()),
            "clear" => self.diff.files.clear(),
            "src" => {
                self.diff.src = match arg {
                    "snap" => Src::Snapshot,
                    "history" => Src::History,
                    "saved" => Src::Saved,
                    _ => Src::Files,
                }
            }
            "clean" => {
                self.diff.clean = arg != "off";
                self.side = None;
            }
            "fit" => {
                self.app.sheet = None;
                self.app.diff_changed();
            }
            "snapshot" => self.diff.snap = Some(self.app.diff_snapshot_now()),
            "tol" => self.diff.move_mm = arg.parse().map_err(|_| "mm の数値ではありません")?,
            "run" => {
                self.diff_run()?;
            }
            "panel" => self.diff.panel = arg != "off",
            "tab" => {
                self.diff.tab = match arg {
                    "stats" => Tab::Stats,
                    "view" => Tab::View,
                    _ => Tab::List,
                }
            }
            "group" => {
                self.diff.group = match arg {
                    "cat" => GroupBy::Category,
                    "level" => GroupBy::Level,
                    _ => GroupBy::Kind,
                };
                self.diff.stats = None;
            }
            "end" => self.app.diff_end(),
            "mode" => {
                let m = DiffMode::ALL
                    .iter()
                    .find(|m| m.label() == arg || format!("{m:?}").to_lowercase() == arg.to_lowercase())
                    .ok_or_else(|| format!("モード {arg} がありません"))?;
                if let Some(s) = &mut self.app.diff {
                    s.mode = *m;
                }
                self.app.diff_changed();
            }
            "swipe" => {
                if let Some(s) = &mut self.app.diff {
                    s.swipe = arg.parse().map_err(|_| "0〜1 の数値ではありません")?;
                }
                self.app.diff_changed();
            }
            "alpha" => {
                if let Some(s) = &mut self.app.diff {
                    s.alpha = arg.parse().map_err(|_| "数値ではありません")?;
                }
                self.app.diff_changed();
            }
            "floors" => {
                if let Some(s) = &mut self.app.diff {
                    s.floors = arg != "off";
                }
                self.app.diff_changed();
            }
            "unchanged" => {
                if let Some(s) = &mut self.app.diff {
                    s.show_unchanged = arg != "off";
                }
                self.app.diff_changed();
            }
            // 名前で要素を選んでズーム: `select <old|new|both> <名前>`
            "select" => {
                let (fo, name) = arg.split_once(' ').ok_or("select <old|new|both> <名前>")?;
                let focus = match fo {
                    "old" => Focus::Old,
                    "new" => Focus::New,
                    _ => Focus::Both,
                };
                let s = self.app.diff.as_ref().ok_or("比較していません")?;
                let id = s
                    .diff
                    .b
                    .iter()
                    .find(|e| e.name == name.trim())
                    .map(|e| e.id)
                    .or_else(|| {
                        s.diff
                            .a
                            .iter()
                            .find(|e| e.name == name.trim())
                            .map(|e| diff::ghost_id(e.id))
                    })
                    .ok_or_else(|| format!("要素 {name} がありません"))?;
                self.app.diff_select(id, focus);
            }
            "saveview" => {
                self.diff_save_view()?;
            }
            "csv" => {
                self.diff_export_csv(Some(arg))?;
            }
            "report" => {
                self.diff_export_report(Some(arg))?;
            }
            v => return Err(format!("diff の動詞: {v}")),
        }
        Ok(())
    }
}

fn kind_of(e: &daidalos_diff::Elem) -> String {
    e.kind.map_or(String::new(), |k| kind_label(k).to_string())
}
