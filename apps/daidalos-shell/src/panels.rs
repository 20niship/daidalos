//! サイドパネル(プロジェクトブラウザ・表示とカテゴリ・コマンド検索・アドイン)、下部ペイン、インスペクタ。

use egui::{Align2, Color32, Rect, ScrollArea, Sense, Ui, pos2, vec2};
use serde_json::json;

use crate::app::{Bottom, Shell, implemented};

/// モックの Python サンプル 4 本(`apps/daidalos-shell/samples/`)。コンソールには `dd` と `doc`(= `dd.active()`)が入っている
pub(crate) const PY_SAMPLES: [(&str, &str); 4] = [
    ("1 クエリと集計", include_str!("../samples/01_query.py")),
    ("2 トランザクションで変更", include_str!("../samples/02_transaction.py")),
    ("3 コマンドを登録", include_str!("../samples/03_command.py")),
    ("4 選択への処理", include_str!("../samples/04_selection.py")),
];
use crate::icons;
use crate::inspector::{self, Chip, Val};
use crate::palette;
use crate::style::{self as st, R_SM, body, bold, mono, text, text_w};
use crate::theme::Theme;
use crate::tree::{self, Node};
use crate::workspace::SideTab;
use daidalos_core::ElementId;

fn chip_color(t: &Theme, c: Chip) -> Color32 {
    match c {
        Chip::Ok | Chip::Fit => t.ok.color(),
        Chip::Adjust | Chip::Tight => t.warn.color(),
        Chip::Ng | Chip::Over => t.bad.color(),
    }
}

fn tier_color(t: &Theme, tier: &str) -> Color32 {
    match tier {
        "Native" => t.native,
        "Wasm" => t.wasm,
        "Python" => t.py,
        _ => t.script,
    }
    .color()
}

/// ツリーの行のアイコン(ラベルの語から選ぶ)
fn tree_icon(label: &str, leaf: bool) -> &'static str {
    let has = |s: &str| label.contains(s);
    match () {
        _ if has("集計") || has("建具表") || has("リスト") || has("数量") => "table",
        _ if has("シート") => "docout",
        _ if has("断面") => "secmark",
        _ if has("3D") || has("パース") => "cube",
        _ if has("平面") || has("FL") || has("GL") || has("RFL") || has("立面") || has("伏図") => "plan",
        _ if has("レベル") => "layers",
        _ if has("ファミリ") || has("タイプ") => "cube",
        _ if has("リンク") => "link",
        _ if leaf => "box",
        _ => "folder",
    }
}

/// プロジェクトブラウザの 1 行ずつ(20px)。開閉は egui の記憶領域に持つ
fn tree_ui(
    ui: &mut Ui,
    t: &Theme,
    nodes: &[Node],
    depth: usize,
    cur: &str,
    sel: &[ElementId],
    clicked: &mut Option<ElementId>,
    vx: &mut crate::views_ui::TreeCx,
) {
    for n in nodes {
        let sense = if n.vref.is_some() {
            Sense::click_and_drag()
        } else {
            Sense::click()
        };
        let (r, resp) = st::row(ui, 20.0, sense);
        if let Some(vr) = n.vref {
            vx.row(&resp, vr);
        }
        let id = ui.scope_id().with(("tree", depth, &n.label));
        let leaf = n.children.is_empty();
        let mut open = vx.searching || ui.data_mut(|d| *d.get_persisted_mut_or(id, depth == 0));
        if resp.clicked() && !leaf {
            open = !open;
            ui.data_mut(|d| d.insert_persisted(id, open));
        }
        let is_cur =
            leaf && (n.vref.map_or(n.label == cur, |v| vx.is_current(v)) || n.id.is_some_and(|i| sel.contains(&i)));
        if resp.clicked() && n.id.is_some() {
            *clicked = n.id;
        }
        if let (true, Some(c)) = (resp.clicked(), &n.cmd) {
            vx.cmds.push(c.clone());
        }
        if !n.menu.is_empty() {
            resp.context_menu(|ui| {
                for (label, c) in &n.menu {
                    if ui.button(label).clicked() {
                        vx.cmds.push(c.clone());
                        ui.close();
                    }
                }
            });
        }
        let p = ui.painter();
        let x0 = r.left() + 2.0 + depth as f32 * 12.0;
        let row = Rect::from_min_max(pos2(x0, r.top()), pos2(r.right() - 2.0, r.bottom()));
        if is_cur {
            p.rect_filled(row, R_SM, t.cur_row());
        } else if resp.hovered() {
            p.rect_filled(row, R_SM, t.hover.color());
        }
        let cy = r.center().y;
        let mut x = x0 + 4.0;
        if leaf {
            x += 10.0;
        } else {
            icons::caret(p, open, pos2(x + 4.0, cy), 12.0, t.mute.color());
            x += 14.0;
        }
        icons::draw(p, tree_icon(&n.label, leaf), pos2(x + 7.0, cy), 14.0, t.ic.color());
        x += 19.0;
        let label = if leaf {
            n.label.clone()
        } else {
            format!("{}({})", n.label, n.children.len())
        };
        let f = if is_cur { bold(st::F_BODY) } else { body(st::F_BODY) };
        let s = st::fit(p, &label, &f, r.right() - x - 6.0);
        text(p, pos2(x, cy), Align2::LEFT_CENTER, s, f, t.ink.color());
        if open && !leaf {
            tree_ui(ui, t, &n.children, depth + 1, cur, sel, clicked, vx);
        }
    }
}

/// 小見出し(`.subh`)
fn subhead(ui: &mut Ui, t: &Theme, s: &str) {
    let (r, _) = st::row(ui, 22.0, Sense::hover());
    text(
        ui.painter(),
        pos2(r.left() + 8.0, r.center().y + 2.0),
        Align2::LEFT_CENTER,
        s,
        bold(st::F_XS),
        t.mute.color(),
    );
}

/// `.prow`: 左 44%・右 56% の 2 列。値のセル(左端 8px 余白込み)の矩形を返す
pub(crate) fn prow(ui: &mut Ui, t: &Theme, key: &str, hl: bool) -> Rect {
    let (r, _) = st::row(ui, st::H_ROW, Sense::hover());
    let x = r.left() + (r.width() * 0.44).round();
    let p = ui.painter();
    st::hline(p, r, r.bottom() - 0.5, t.line2.color());
    st::vline(p, x, r, t.line2.color());
    let f = body(st::F_BODY);
    let s = st::fit(p, key, &f, x - r.left() - 16.0);
    text(
        p,
        pos2(r.left() + 8.0, r.center().y),
        Align2::LEFT_CENTER,
        s,
        f,
        t.ink.color(),
    );
    let _ = hl;
    Rect::from_min_max(pos2(x + 1.0, r.top()), pos2(r.right(), r.bottom() - 1.0))
}

pub(crate) fn prow_text(ui: &mut Ui, t: &Theme, key: &str, val: &str, chip: Option<(&str, Color32)>) {
    let cell = prow(ui, t, key, false);
    let p = ui.painter();
    let f = st::auto_font(val, st::F_SM);
    text(
        p,
        pos2(cell.left() + 8.0, cell.center().y),
        Align2::LEFT_CENTER,
        val,
        f,
        t.ink.color(),
    );
    if let Some((l, c)) = chip {
        st::chip_right(p, pos2(cell.right() - 8.0, cell.center().y), l, c);
    }
}

/// `.pcat`: 24px のグループ見出し。右端に提供元
pub(crate) fn pcat(ui: &mut Ui, t: &Theme, title: &str, from: &str) {
    let (r, _) = st::row(ui, st::H_HEAD, Sense::hover());
    let p = ui.painter();
    p.rect_filled(r, 0.0, t.panel2.color());
    st::hline(p, r, r.bottom() - 0.5, t.line2.color());
    text(
        p,
        pos2(r.left() + 8.0, r.center().y),
        Align2::LEFT_CENTER,
        title,
        bold(st::F_BODY),
        t.ink.color(),
    );
    if !from.is_empty() {
        text(
            p,
            pos2(r.right() - 8.0, r.center().y),
            Align2::RIGHT_CENTER,
            from,
            mono(10.0),
            t.mute.color(),
        );
    }
}

impl Shell {
    pub fn side_panel(&mut self, ui: &mut Ui, t: &Theme, tab: SideTab) {
        let mut collapse = false;
        st::dock(ui, t, |ui| {
            let h = st::dock_head(ui, t, tab.title(), "", Some(tab.icon()));
            let b = Rect::from_center_size(pos2(h.rect.right() - 13.0, h.rect.center().y), vec2(22.0, 22.0));
            let resp = ui
                .interact(b, ui.scope_id().with("collapse"), Sense::click())
                .on_hover_text("畳む");
            if resp.hovered() {
                ui.painter().rect_filled(b, R_SM, t.line2.color());
            }
            icons::draw(ui.painter(), "chev-left2", b.center(), 14.0, t.mute.color());
            collapse = resp.clicked();
            match tab {
                SideTab::Browser => {
                    // 意匠はレベル → カテゴリ → 要素のツリー、工場は設備カタログ + 通常のツリー
                    // 毎フレーム全要素を舐めないよう、文書が変わったときだけ作り直す(100 万要素で 1 フレーム 100 ms 超だった)
                    let doc = &self.app.doc;
                    let stamp = (
                        doc.world().read_change_tick().get(),
                        doc.len(),
                        doc.oplog().len(),
                        match self.ws_id.as_str() {
                            "arch" => 1,
                            "civil" => 2,
                            _ => 0,
                        },
                    );
                    let nodes = match &self.browser_cache {
                        Some((s, n)) if *s == stamp => n.clone(),
                        _ => {
                            let n = std::rc::Rc::new(match stamp.3 {
                                1 => tree::arch_browser(doc),
                                2 => crate::civil_tree::prospector(doc),
                                _ => tree::browser(doc),
                            });
                            self.browser_cache = Some((stamp, n.clone()));
                            n
                        }
                    };
                    let cur = self.tabs[self.tab].name.clone();
                    let sel = self.app.view.selection.clone();
                    let mut clicked = None;
                    let mut acts = Vec::new();
                    let mut vx = self.tree_cx();
                    let nodes = if vx.searching {
                        std::rc::Rc::new(tree::prune(&nodes, &self.vu.query))
                    } else {
                        nodes
                    };
                    ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                        if self.ws_id == "factory" {
                            self.declui(ui, t, &daidalos_factory::catalog_panel(), &mut acts);
                            if let Some(p) = self.parts_palette("plant.add", "ops", "プラント部品") {
                                self.declui(ui, t, &p, &mut acts);
                            }
                        }
                        if let Some(j) = self.side_domain_panel().or_else(|| {
                            matches!(self.ws_id.as_str(), "pc" | "construct")
                                .then(|| self.domain_panel())
                                .flatten()
                        }) {
                            self.declui(ui, t, &j, &mut acts);
                        }
                        ui.add_space(3.0);
                        self.browser_search(ui);
                        // 土木は Prospector だけで高さを区切り、下に Item View を残す
                        if self.ws_id == "civil" {
                            ScrollArea::vertical()
                                .id_salt("prospector")
                                .max_height(240.0)
                                .show(ui, |ui| tree_ui(ui, t, &nodes, 0, &cur, &sel, &mut clicked, &mut vx));
                        } else {
                            tree_ui(ui, t, &nodes, 0, &cur, &sel, &mut clicked, &mut vx);
                        }
                        // 土木: Prospector の下に Item View(選んだオブジェクトの中身。なければ線形・土量の要約)
                        if self.ws_id == "civil" {
                            ui.add_space(6.0);
                            if let Some(j) =
                                daidalos_civil::item_view(&self.app.doc, &sel).or_else(|| self.domain_panel())
                            {
                                self.declui(ui, t, &j, &mut acts);
                            }
                        }
                    });
                    acts.extend(
                        std::mem::take(&mut vx.cmds)
                            .into_iter()
                            .map(daidalos_declui::Action::Command),
                    );
                    self.tree_done(vx);
                    if let Some(id) = clicked {
                        self.app.view.click(Some(id), false);
                    }
                    self.declui_actions(acts);
                }
                SideTab::Categories => self.categories(ui, t),
                SideTab::Commands => self.command_search(ui, t),
                SideTab::Addins => self.addins(ui, t),
            }
        });
        if collapse {
            self.side = None;
        }
    }

    /// 表示フィルタ: フロア・系統・カテゴリのチェック一覧。操作はすべて `core.view.filter` を通す(3D と 2D 図面が同じ状態を見る)
    fn categories(&mut self, ui: &mut Ui, t: &Theme) {
        let col8 = |c: [f32; 4]| Color32::from_rgb((c[0] * 255.0) as u8, (c[1] * 255.0) as u8, (c[2] * 255.0) as u8);
        // (種類, 名前, 表示中, 件数, 色, 見出しの番号)
        type Row = (&'static str, String, bool, u32, Option<Color32>);
        let view = &self.app.view;
        let floors: Vec<Row> = self
            .app
            .floor_list()
            .into_iter()
            .map(|f| ("floor", f.1, !view.hidden_levels.contains(&f.0), f.3, None))
            .collect();
        let systems: Vec<Row> = self
            .app
            .system_list()
            .into_iter()
            .map(|(s, n)| {
                let c = col8(daidalos_view::system_color(&s));
                ("system", s.clone(), !view.hidden_systems.contains(&s), n, Some(c))
            })
            .collect();
        let cats: Vec<Row> = self
            .app
            .categories()
            .into_iter()
            .map(|c| {
                let col = col8(daidalos_view::category_color(&c));
                let on = !view.hidden_categories.contains(&c);
                ("category", c.clone(), on, self.app.category_count(&c), Some(col))
            })
            .collect();
        let mut act: Option<serde_json::Value> = None;
        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            for (title, kind, rows) in [
                ("フロア(Ctrl+1〜9、Ctrl+0 で全表示)", "floor", &floors),
                ("系統(Ctrl+Shift+1〜9)", "system", &systems),
                ("カテゴリ(Shift+1〜6)", "category", &cats),
            ] {
                if rows.is_empty() {
                    continue;
                }
                subhead(ui, t, title);
                for (k, name, on, n, color) in rows {
                    let (r, resp) = st::row(ui, st::H_ROW, Sense::click());
                    // 右端: 「のみ」ボタン(クリックはその行だけ表示)
                    let only = Rect::from_min_size(pos2(r.right() - 36.0, r.top() + 2.0), vec2(32.0, r.height() - 4.0));
                    let only_resp = ui.interact(only, ui.scope_id().with((*k, name.as_str(), "only")), Sense::click());
                    let p = ui.painter();
                    if resp.hovered() {
                        p.rect_filled(r, 0.0, t.hover.color());
                        st::frame(p, only, R_SM, t.line2.color(), None);
                        text(
                            p,
                            only.center(),
                            Align2::CENTER_CENTER,
                            "のみ",
                            body(st::F_XS),
                            t.ink.color(),
                        );
                    }
                    st::checkbox(p, t, pos2(r.left() + 14.5, r.center().y), *on);
                    let mut x = r.left() + 28.0;
                    if let Some(c) = color {
                        let sw = Rect::from_center_size(pos2(x + 5.5, r.center().y), vec2(11.0, 11.0));
                        st::frame(p, sw, R_SM, *c, Some(t.line.color()));
                        x += 17.0;
                    }
                    let ink = if *on { t.ink.color() } else { t.mute.color() };
                    text(
                        p,
                        pos2(x, r.center().y),
                        Align2::LEFT_CENTER,
                        name,
                        body(st::F_BODY),
                        ink,
                    );
                    text(
                        p,
                        pos2(only.left() - 6.0, r.center().y),
                        Align2::RIGHT_CENTER,
                        n,
                        mono(st::F_XS),
                        t.mute.color(),
                    );
                    if only_resp.clicked() {
                        act = Some(json!({"kind": k, "name": name, "only": true}));
                    } else if resp.clicked() {
                        act = Some(json!({"kind": k, "name": name, "visible": !on}));
                    }
                }
                let (r, resp) = st::row(ui, st::H_ROW, Sense::click());
                if resp.hovered() {
                    ui.painter().rect_filled(r, 0.0, t.hover.color());
                }
                text(
                    ui.painter(),
                    pos2(r.left() + 28.0, r.center().y),
                    Align2::LEFT_CENTER,
                    "すべて表示",
                    body(st::F_BODY),
                    t.accent.color(),
                );
                if resp.clicked() {
                    act = Some(json!({"kind": kind, "all": true}));
                }
            }
        });
        if let Some(a) = act {
            self.app.command_args("core.view.filter", a);
        }
    }

    fn command_search(&mut self, ui: &mut Ui, t: &Theme) {
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            let w = ui.available_width() - 8.0;
            ui.add_sized(
                [w, 26.0],
                egui::TextEdit::singleline(&mut self.cmd_query)
                    .hint_text("コマンドを検索")
                    .margin(egui::Margin::symmetric(8, 0))
                    .align(egui::Align2::LEFT_CENTER),
            );
        });
        ui.add_space(6.0);
        let cx = self.app.context();
        let rows = palette::rows(self.app.host(), &self.cmd_query, &cx, &implemented);
        subhead(ui, t, &format!("{} 件", rows.len()));
        let mut run = None;
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show_rows(ui, st::H_ROW, rows.len(), |ui, range| {
                for r in &rows[range] {
                    let (rect, resp) = st::row(ui, st::H_ROW, Sense::click());
                    let p = ui.painter();
                    if resp.hovered() {
                        p.rect_filled(rect, 0.0, t.hover.color());
                    }
                    let dis = r.disabled.is_some();
                    let ink = if dis { t.mute.color() } else { t.ink.color() };
                    let mut right = rect.right() - 8.0;
                    if let Some(s) = palette::status(r) {
                        let c = if dis { t.bad } else { t.warn };
                        right -= st::chip_right(p, pos2(right, rect.center().y), &s, c.color()) + 6.0;
                    }
                    let f = body(st::F_BODY);
                    let s = st::fit(p, &r.title, &f, right - rect.left() - 16.0);
                    text(
                        p,
                        pos2(rect.left() + 8.0, rect.center().y),
                        Align2::LEFT_CENTER,
                        s,
                        f,
                        ink,
                    );
                    let resp = resp.on_hover_text(&r.id);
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
                let on = p.is_enabled();
                let (r, resp) = st::row(ui, st::H_ROW, Sense::click());
                let pt = ui.painter();
                if resp.hovered() {
                    pt.rect_filled(r, 0.0, t.hover.color());
                }
                st::checkbox(pt, t, pos2(r.left() + 14.5, r.center().y), on);
                let tier = format!("{:?}", m.tier).to_lowercase();
                let tw = st::chip_right(
                    pt,
                    pos2(r.right() - 8.0, r.center().y),
                    &tier,
                    tier_color(t, &format!("{:?}", m.tier)),
                );
                let name = if m.name.is_empty() { p.id() } else { &m.name };
                let f = bold(st::F_BODY);
                let s = st::fit(pt, name, &f, r.width() - 28.0 - tw - 24.0);
                text(
                    pt,
                    pos2(r.left() + 28.0, r.center().y),
                    Align2::LEFT_CENTER,
                    s,
                    f,
                    t.ink.color(),
                );
                if resp.on_hover_text("有効 / 無効").clicked() {
                    toggle = Some((p.id().to_string(), !on));
                }
                let perm = format!(
                    "読 {} / 書 {}{}{}",
                    m.permissions.read.len(),
                    m.permissions.write.len(),
                    if m.permissions.net { " / ネット" } else { "" },
                    if m.permissions.fs.is_empty() {
                        ""
                    } else {
                        " / ファイル"
                    },
                );
                let mut lines = vec![format!("{} · v{} · {state}", p.id(), m.version), format!("権限 {perm}")];
                if p.stat.calls > 0 {
                    lines.push(format!("{} 回 / {:?}", p.stat.calls, p.stat.total));
                }
                for l in lines {
                    let (r, _) = st::row(ui, 16.0, Sense::hover());
                    let f = body(st::F_TINY);
                    let s = st::fit(ui.painter(), &l, &f, r.width() - 37.0);
                    text(
                        ui.painter(),
                        pos2(r.left() + 29.0, r.center().y),
                        Align2::LEFT_CENTER,
                        s,
                        f,
                        t.mute.color(),
                    );
                }
                ui.add_space(3.0);
                let (r, _) = st::row(ui, 1.0, Sense::hover());
                st::hline(ui.painter(), r, r.top(), t.line2.color());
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
        st::dock(ui, t, |ui| {
            let (r, _) = st::row(ui, st::H_HEAD, Sense::hover());
            let p = ui.painter().clone();
            p.rect_filled(r, 0.0, t.panel2.color());
            st::hline(&p, r, r.bottom() - 0.5, t.line.color());
            let mut x = r.left();
            for (b, label) in [
                (Bottom::Log, "ジョブ・ログ"),
                (Bottom::Table, "表・結果"),
                (Bottom::Python, "Python コンソール"),
                (Bottom::History, "操作履歴"),
            ] {
                let on = self.bottom == b;
                let f = if on { bold(st::F_BODY) } else { body(st::F_BODY) };
                let w = text_w(&p, label, f.clone()) + 24.0;
                let tr = Rect::from_min_size(pos2(x, r.top()), vec2(w, r.height() - 1.0));
                if ui.interact(tr, ui.scope_id().with(label), Sense::click()).clicked() {
                    self.bottom = b;
                }
                if on {
                    p.rect_filled(tr, 0.0, t.panel.color());
                    p.rect_filled(
                        Rect::from_min_size(pos2(x, r.bottom() - 1.0), vec2(w, 1.0)),
                        0.0,
                        t.panel.color(),
                    );
                    st::top_bar(&p, tr, t.accent.color());
                }
                text(
                    &p,
                    tr.center(),
                    Align2::CENTER_CENTER,
                    label,
                    f,
                    if on { t.ink.color() } else { t.mute.color() },
                );
                x += w;
                st::vline(&p, x - 0.5, tr, t.line.color());
            }
            match self.bottom {
                Bottom::Log => {
                    ScrollArea::vertical()
                        .auto_shrink([false, false])
                        .stick_to_bottom(true)
                        .show_rows(ui, 19.0, self.log.len(), |ui, range| {
                            for e in &self.log[range] {
                                let (r, _) = st::row(ui, 19.0, Sense::hover());
                                let s = (e.time_ms / 1000) % 86400;
                                let time = format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60);
                                let p = ui.painter();
                                let f = mono(st::F_BODY - 1.0);
                                let cy = r.center().y;
                                let mut x = r.left() + 10.0;
                                text(p, pos2(x, cy), Align2::LEFT_CENTER, &time, f.clone(), t.mute.color());
                                x += 70.0;
                                let pl = format!("[{}]", e.plugin);
                                text(p, pos2(x, cy), Align2::LEFT_CENTER, &pl, f.clone(), t.accent.color());
                                x += text_w(p, &pl, f.clone()) + 10.0;
                                let msg =
                                    st::fit(p, &e.msg, &st::auto_font(&e.msg, st::F_BODY - 1.0), r.right() - x - 8.0);
                                text(
                                    p,
                                    pos2(x, cy),
                                    Align2::LEFT_CENTER,
                                    &msg,
                                    st::auto_font(&msg, st::F_BODY - 1.0),
                                    t.ink.color(),
                                );
                            }
                        });
                }
                Bottom::Table => {
                    let j = self.domain_panel_wide().or_else(|| self.domain_panel()).unwrap_or(serde_json::json!({"type": "kv", "rows": [["表", "意匠・工場ワークスペースで建具表・DES の結果が出ます"]]}));
                    let mut acts = Vec::new();
                    ScrollArea::vertical()
                        .auto_shrink([false, false])
                        .show(ui, |ui| self.declui(ui, t, &j, &mut acts));
                    self.declui_actions(acts);
                }
                Bottom::Python => self.python_pane(ui, t),
                Bottom::History => self.history_pane(ui),
            }
        });
    }

    /// Python コンソール。実行は `daidalos_py::Console`(専用スレッドの CPython)。出力は行単位で右に流す
    fn python_pane(&mut self, ui: &mut Ui, t: &Theme) {
        use daidalos_py::State;
        let full = ui.available_rect_before_wrap();
        let split = full.left() + (full.width() * 1.2 / 2.2).round();
        let left = Rect::from_min_max(full.min, pos2(split, full.bottom()));
        let right = Rect::from_min_max(pos2(split, full.top()), full.max);
        let p = ui.painter().clone();
        p.rect_filled(left, 0.0, t.code_bg());
        p.rect_filled(right, 0.0, t.code_bg());
        st::vline(&p, split - 0.5, full, t.line.color());
        let bar = Rect::from_min_size(left.min, vec2(left.width() - 1.0, 28.0));
        p.rect_filled(bar, 0.0, t.rib.color());
        st::hline(&p, bar, bar.bottom() - 0.5, t.line2.color());
        let mut bui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(bar.shrink2(vec2(6.0, 3.0)))
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        bui.spacing_mut().item_spacing = vec2(4.0, 0.0);
        let (pr, _) = bui.allocate_exact_size(vec2(150.0, 22.0), Sense::hover());
        st::dropdown(&mut bui, t, "py-sample", pr, "サンプルを選ぶ", |ui| {
            for (name, code) in PY_SAMPLES {
                if st::menu_item(ui, t, name, false) {
                    self.py_code = code.into();
                    egui::Popup::close_all(ui.ctx());
                }
            }
        });
        let state = self.py.state();
        let running = state == State::Running || state == State::Starting;
        let ctrl_enter = ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Enter));
        if (st::button(&mut bui, t, "実行(Ctrl Enter)", false, !running).clicked() || ctrl_enter) && !running {
            self.py_out.push(daidalos_py::Line {
                text: ">>> 実行".into(),
                err: false,
            });
            self.py.run(&self.py_code);
        }
        if st::button(&mut bui, t, "中断", false, state == State::Running).clicked() {
            self.py.interrupt();
        }
        if st::button(&mut bui, t, "出力を消す", false, true).clicked() {
            self.py_out.clear();
        }
        let label = match &state {
            State::Idle => "未起動(実行すると起動)".to_string(),
            State::Starting => "起動中…".to_string(),
            State::Ready => "Python 準備完了".to_string(),
            State::Running => "実行中…".to_string(),
            State::Failed(_) => "起動に失敗".to_string(),
        };
        let rr = bui.max_rect();
        text(
            &p,
            pos2(rr.right() - 4.0, rr.center().y),
            Align2::RIGHT_CENTER,
            label,
            body(st::F_SM),
            if matches!(state, State::Failed(_)) {
                t.bad.color()
            } else {
                t.mute.color()
            },
        );
        let code = Rect::from_min_max(pos2(left.left(), bar.bottom()), pos2(left.right() - 1.0, left.bottom()));
        let mut cui = ui.new_child(egui::UiBuilder::new().max_rect(code));
        cui.visuals_mut().extreme_bg_color = t.code_bg();
        egui::TextEdit::multiline(&mut self.py_code)
            .font(mono(st::F_BODY))
            .frame(egui::Frame::NONE)
            .margin(egui::Margin::symmetric(10, 6))
            .desired_width(code.width())
            .desired_rows(8)
            .show(&mut cui);
        // 出力は末尾(新しい行)から、入る行数だけ描く
        let lh = 15.0;
        let rows = (((right.height() - 12.0) / lh) as usize).max(1);
        if self.py_out.is_empty() {
            let msg = "出力: (まだ何も実行していません)";
            text(
                &p,
                right.min + vec2(10.0, 6.0),
                Align2::LEFT_TOP,
                msg,
                mono(st::F_BODY),
                t.mute.color(),
            );
        }
        let from = self.py_out.len().saturating_sub(rows);
        let clip = p.with_clip_rect(right.shrink(2.0));
        for (i, l) in self.py_out[from..].iter().enumerate() {
            let c = if l.err { t.bad.color() } else { t.ink.color() };
            let line: String = l.text.chars().take(200).collect();
            text(
                &clip,
                right.min + vec2(10.0, 6.0 + lh * i as f32),
                Align2::LEFT_TOP,
                line,
                mono(st::F_BODY),
                c,
            );
        }
        if self.py_out.len() > 2000 {
            self.py_out.drain(..1000);
        }
    }

    pub fn inspector(&mut self, ui: &mut Ui, t: &Theme) {
        let sel = self.app.view.selection.clone();
        if sel != self.edits_for {
            self.edits_for = sel.clone();
            self.edits.clear();
            self.gen_edits.clear();
        }
        let model = inspector::build(&self.app.doc, &sel, self.kind_filter.as_deref());
        let mut apply: Option<(&'static str, &'static str, String)> = None;
        let mut can_apply = false;
        let mut do_apply = false;
        st::dock(ui, t, |ui| {
            let h = st::dock_head(ui, t, "プロパティ", "", None);
            let x = Rect::from_center_size(pos2(h.rect.right() - 13.0, h.rect.center().y), vec2(22.0, 22.0));
            icons::draw(ui.painter(), "close", x.center(), 12.0, t.mute.color());
            // 下の 33px は常に「仕組み / 適用」の足
            let full = ui.available_rect_before_wrap();
            let foot = Rect::from_min_max(pos2(full.left(), full.bottom() - 33.0), full.max);
            let mut body_ui = ui.new_child(
                egui::UiBuilder::new().max_rect(Rect::from_min_max(full.min, pos2(full.right(), foot.top()))),
            );
            body_ui.set_clip_rect(body_ui.max_rect());
            ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(&mut body_ui, |ui| {
                    ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                    self.cut_properties(ui, t);
                    self.diff_properties(ui, t);
                    self.mepconn_properties(ui, t);
                    match &model {
                        None => {
                            self.view_properties(ui, t);
                            self.inspector_idle(ui, t)
                        }
                        Some(m) => {
                            apply = self.inspector_model(ui, t, m);
                            can_apply = apply.is_some();
                        }
                    }
                });
            let p = ui.painter();
            st::hline(p, foot, foot.top() + 0.5, t.line.color());
            text(
                p,
                pos2(foot.left() + 8.0, foot.center().y + 0.5),
                Align2::LEFT_CENTER,
                "プロパティの仕組み",
                body(st::F_SM),
                t.accent.color(),
            );
            let w = text_w(p, "適用", body(st::F_BODY)) + 20.0;
            let br = Rect::from_min_size(pos2(foot.right() - 8.0 - w, foot.center().y - 11.0), vec2(w, 22.0));
            let mut fui = ui.new_child(egui::UiBuilder::new().max_rect(br));
            do_apply = st::button(&mut fui, t, "適用", can_apply, false).clicked();
        });
        if let (true, Some((cmd, arg, v))) = (do_apply, apply) {
            // 1 つの Tx として commit される(コマンドの単一経路)
            self.run_args(cmd, json!({ arg: v }));
            self.edits.clear();
        }
    }

    /// 設備・電気は、何も選んでいないときの要約を実際のモデルから作る(他はダミーの表)
    fn live_idle(&self) -> Option<LiveIdle> {
        use inspector::Chip;
        let doc = &self.app.doc;
        match self.ws_id.as_str() {
            "mep" => {
                let sys = daidalos_mep::systems(doc)
                    .into_iter()
                    .find(|s| !daidalos_mep::segs(doc, s).is_empty())?;
                let a = daidalos_mep::analyze(doc, &sys);
                let vmax = a.rows.iter().map(|r| r.velocity).fold(0.0, f64::max);
                let n = doc
                    .query::<&daidalos_mep::MepClash>()
                    .iter()
                    .filter(|c| c.state != "解決")
                    .count();
                Some((
                    format!("系統 {sys}"),
                    vec![
                        ("風量".into(), format!("{:.0} m³/h", a.flow), None),
                        (
                            "最遠経路の圧損".into(),
                            format!("{:.0} Pa", a.path_dp),
                            (a.esp_avail > 0.0).then_some(if a.esp_avail >= a.esp_req {
                                Chip::Fit
                            } else {
                                Chip::Over
                            }),
                        ),
                        (
                            "最大風速".into(),
                            format!("{vmax:.1} m/s"),
                            Some(if vmax > 9.0 { Chip::Tight } else { Chip::Ok }),
                        ),
                        ("干渉".into(), format!("{n} 件"), (n > 0).then_some(Chip::Adjust)),
                    ],
                ))
            }
            "elec" => {
                let d = daidalos_elec::distribution(doc);
                if d.groups.is_empty() {
                    return None;
                }
                let lf = d
                    .groups
                    .iter()
                    .map(|g| g.load_factor(d.utility.demand))
                    .fold(0.0, f64::max);
                Some((
                    "受変電設備".into(),
                    vec![
                        ("設備容量".into(), format!("{:.0} kW", d.kw()), None),
                        ("契約電力(試算)".into(), format!("{:.0} kW", d.contract_kw()), None),
                        (
                            "変圧器".into(),
                            format!("{} 台・最大の負荷率 {:.0} %", d.groups.len(), lf * 100.0),
                            Some(if lf > 1.0 {
                                Chip::Over
                            } else if lf > 0.85 {
                                Chip::Tight
                            } else {
                                Chip::Ok
                            }),
                        ),
                        ("需要率".into(), format!("{:.0} %", d.utility.demand * 100.0), None),
                    ],
                ))
            }
            _ => None,
        }
    }

    fn inspector_idle(&mut self, ui: &mut Ui, t: &Theme) {
        let ws = self.ws().title.clone();
        let (title, rows) = self.live_idle().unwrap_or_else(|| {
            let (t, r) = inspector::idle(&self.ws_id);
            (
                t.to_string(),
                r.into_iter()
                    .map(|(a, b, c)| (a.to_string(), b.to_string(), c))
                    .collect(),
            )
        });
        type_head(
            ui,
            t,
            icons::for_workspace(&self.ws_id),
            &title,
            &format!("{ws}・何も選択していません"),
            "—",
        );
        pcat(ui, t, "ワークスペース", "core");
        for (k, v, c) in &rows {
            prow_text(ui, t, k, v, c.map(|c| (c.label(), chip_color(t, c))));
        }
        let mut acts = Vec::new();
        if let Some(j) = self.domain_panel() {
            self.declui(ui, t, &j, &mut acts);
        } else if let Some(n) = daidalos_declui::sample(&self.ws_id).and_then(|j| serde_json::from_str(j).ok()) {
            self.declui(ui, t, &n, &mut acts);
        }
        self.declui_actions(acts);
        self.workflow_guide(ui, t);
        let (r, _) = st::row(ui, 8.0, Sense::hover());
        let _ = r;
        note(
            ui,
            t,
            "要素を選ぶと、その要素に関係するアドインがそれぞれプロパティのグループを追加する。グループ右端の ID が提供元。",
        );
    }

    /// ドメインの宣言的 UI(意匠: 室と建具表、工場: DES の結果)。ドキュメントから毎回作る
    fn domain_panel(&self) -> Option<serde_json::Value> {
        match self.ws_id.as_str() {
            "arch" => Some(daidalos_arch::panel(&self.app.doc)),
            "factory" => {
                let mut p = daidalos_factory::result_panel(&self.app.doc);
                let rows = daidalos_plant::validate(&self.app.doc);
                if let (false, Some(ch)) = (rows.is_empty(), p.get_mut("children").and_then(|c| c.as_array_mut())) {
                    ch.push(
                        json!({"type": "section", "title": format!("P&ID と 3D の突合({} 件)", rows.len()),
                        "children": [{"type": "table", "columns": ["種類", "対象", "内容"], "rows": rows}]}),
                    );
                }
                Some(p)
            }
            "struct" => Some(self.struct_result_panel()),
            "qto" => Some(self.qto_compare_panel()),
            "civil" => Some(daidalos_civil::panel(&self.app.doc)),
            "pc" => Some(daidalos_pointcloud::panel(&self.app.doc)),
            "construct" => Some(daidalos_construct::panel(&self.app.doc, self.app.play)),
            "mep" => Some(daidalos_mep::panel(&self.app.doc)),
            "elec" => Some(daidalos_elec::panel(&self.app.doc)),
            "mech" => Some(daidalos_mech::panel(&self.app.doc)),
            "cam" => Some(daidalos_cam::panel(&self.app.doc)),
            "cfd" => Some(daidalos_cfd::panel(&self.app.doc)),
            "env" => Some(daidalos_env::panel(&self.app.doc)),
            "render" => Some(daidalos_rd::panel(&self.app.doc, &self.app.render)),
            _ => None,
        }
    }

    /// 下の「表・結果」に出す広い表(電気の回路表)。なければ `domain_panel`
    fn domain_panel_wide(&self) -> Option<serde_json::Value> {
        match self.ws_id.as_str() {
            "elec" => Some(daidalos_elec::panel_wide(&self.app.doc)),
            "cam" => Some(daidalos_cam::panel_wide(&self.app.doc)),
            _ => None,
        }
    }

    /// 左のサイドパネルに出すドメインの操作(構造: 荷重ケースの切替・要約、積算: 工種別)
    fn side_domain_panel(&self) -> Option<serde_json::Value> {
        match self.ws_id.as_str() {
            "struct" => Some(daidalos_struct::panel(
                &self.app.doc,
                &self.app.struct_view.lock().expect("lock"),
            )),
            "qto" => Some(daidalos_qto::side_panel(
                &self.app.qto.estimate(&self.app.doc, &|_| None),
            )),
            "mep" => {
                let mut p = daidalos_mep::side_panel(&self.app.doc);
                if let (false, Some(ch)) = (
                    self.app.route_options.is_empty(),
                    p.get_mut("children").and_then(|c| c.as_array_mut()),
                ) {
                    let rows: Vec<_> = self
                        .app
                        .route_options
                        .iter()
                        .map(|o| vec![o.0.clone(), format!("{:.1} m", o.2), o.3.to_string()])
                        .collect();
                    ch.push(json!({"type": "table", "columns": ["経路案", "追加長さ", "区間"], "rows": rows}));
                    for o in &self.app.route_options {
                        ch.push(json!({"type": "button", "label": format!("確定: {}", o.0), "command": format!("mep.route {}", o.1)}));
                    }
                }
                Some(p)
            }
            "elec" => Some(daidalos_elec::summary_panel(&self.app.doc)),
            "mech" => Some(daidalos_mech::side_panel(&self.app.doc)),
            "cam" => Some(daidalos_cam::side_panel(&self.app.doc)),
            "cfd" => Some(daidalos_cfd::side_panel(&self.app.doc)),
            "env" => Some(daidalos_env::side_panel(&self.app.doc)),
            "render" => Some(daidalos_rd::side_panel(&self.app.doc, &self.app.render)),
            _ => None,
        }
    }

    /// 構造: 最適化の提案(あれば)と、検定比の大きい部材
    fn struct_result_panel(&self) -> serde_json::Value {
        let doc = &self.app.doc;
        let mut ch = Vec::new();
        if let Some(cs) = &self.app.opt_pending {
            let rows = daidalos_struct::opt_rows(doc, cs);
            let extra = self.opt_cost_rows(cs);
            ch.push(daidalos_struct::opt_panel(&rows, &extra));
        }
        let mut worst: Vec<_> = doc
            .query::<(&daidalos_core::ElementId, &daidalos_struct::Check)>()
            .iter()
            .map(|(i, c)| (*i, c.clone()))
            .collect();
        worst.sort_by(|a, b| b.1.ratio.total_cmp(&a.1.ratio));
        let rows: Vec<Vec<String>> = worst
            .iter()
            .take(12)
            .map(|(i, c)| {
                vec![
                    daidalos_struct::name_of(doc, *i),
                    format!("{:.2}", c.ratio),
                    c.kind.clone(),
                    c.case.clone(),
                ]
            })
            .collect();
        ch.push(
            serde_json::json!({"type": "section", "title": "検定比の大きい部材", "children": [
            {"type": "table", "columns": ["部材", "検定比", "項目", "荷重ケース"], "rows": rows}]}),
        );
        serde_json::json!({"type": "section", "title": "検定結果", "children": ch})
    }

    /// 最適化の提案を適用した場合の鉄骨の金額(積算の「適用した場合」)
    fn opt_cost_rows(&self, cs: &daidalos_core::ChangeSet) -> Vec<(String, String)> {
        let (now, after) = self.opt_estimates(cs);
        let d = after.work_total("鉄骨") - now.work_total("鉄骨");
        vec![(
            "鉄骨の金額".into(),
            format!(
                "{:.1} → {:.1} 百万円({}{:.2})",
                now.work_total("鉄骨") / 1e6,
                after.work_total("鉄骨") / 1e6,
                if d < 0.0 { "−" } else { "+" },
                d.abs() / 1e6
            ),
        )]
    }

    fn opt_estimates(&self, cs: &daidalos_core::ChangeSet) -> (daidalos_qto::Estimate, daidalos_qto::Estimate) {
        let ov: std::collections::HashMap<_, _> = cs
            .entries
            .iter()
            .filter(|e| e.component == "Section")
            .filter_map(|e| Some((e.id, e.value.as_ref()?.as_str()?.to_string())))
            .collect();
        let doc = &self.app.doc;
        (
            self.app.qto.estimate(doc, &|_| None),
            self.app.qto.estimate(doc, &|i| ov.get(&i).cloned()),
        )
    }

    /// 積算: 前回の版との差
    fn qto_compare_panel(&self) -> serde_json::Value {
        let now = self.app.qto.estimate(&self.app.doc, &|_| None);
        let mut rows: Vec<Vec<String>> = Vec::new();
        let mut kv = vec![["版の数".to_string(), self.app.qto.versions().len().to_string()]];
        if let Some(old) = self.app.qto.versions().last() {
            for (k, q, m) in daidalos_qto::diff(old, &now) {
                rows.push(vec![k, format!("{q:+.1}"), format!("{m:+.0}")]);
            }
            kv.push(["前回の合計".into(), format!("{:.0} 円", old.total)]);
            kv.push(["今の合計".into(), format!("{:.0} 円", now.total)]);
        }
        serde_json::json!({"type": "section", "title": "前回の版との差", "children": [
            {"type": "kv", "rows": kv},
            {"type": "table", "columns": ["項目", "数量の差", "金額の差(円)"], "rows": rows}]})
    }

    /// 積算ワークスペースの中央: 概算工事費の内訳(最適化の提案があれば適用した場合の金額も)
    pub fn qto_center(&mut self, ui: &mut Ui, t: &Theme) {
        let (now, after) = match &self.app.opt_pending {
            Some(cs) => {
                let (n, a) = self.opt_estimates(cs);
                (n, Some(a))
            }
            None => (self.app.qto.estimate(&self.app.doc, &|_| None), None),
        };
        let j = daidalos_qto::center_panel(&now, after.as_ref());
        let mut acts = Vec::new();
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| self.declui(ui, t, &j, &mut acts));
        self.declui_actions(acts);
    }

    fn declui(&mut self, ui: &mut Ui, t: &Theme, j: &serde_json::Value, acts: &mut Vec<daidalos_declui::Action>) {
        let Ok(n) = serde_json::from_value::<daidalos_declui::Node>(j.clone()) else {
            return;
        };
        let skin = daidalos_declui::Skin {
            accent: t.accent.color(),
            ink: t.ink.color(),
            mute: t.mute.color(),
            line: t.line.color(),
            line2: t.line2.color(),
            panel2: t.panel2.color(),
            radius: t.radius_md(),
        };
        daidalos_declui::show(ui, &n, &mut self.declui, &skin, acts);
    }

    /// ボタンのコマンドは `<id>` か `<id> <JSON の引数>`
    fn declui_actions(&mut self, acts: Vec<daidalos_declui::Action>) {
        for a in acts {
            if let daidalos_declui::Action::TableEdit { command, args, select } = &a {
                if !select.is_empty() {
                    self.app.view.selection = select.iter().map(|i| daidalos_core::ElementId(*i)).collect();
                }
                // 表のセルは文字列。数値の引数には数にして渡す
                let mut args = args.clone();
                let kinds: Vec<(String, daidalos_command::ArgType)> = self
                    .app
                    .host()
                    .registry()
                    .get(command)
                    .map(|c| c.args_schema.0.iter().map(|a| (a.name.clone(), a.ty)).collect())
                    .unwrap_or_default();
                for (k, ty) in kinds {
                    let n = args
                        .get(&k)
                        .and_then(|v| v.as_str())
                        .and_then(|t| t.parse::<f64>().ok());
                    if let (Some(n), true) = (n, matches!(ty, daidalos_command::ArgType::Number)) {
                        args[k.as_str()] = serde_json::json!(n);
                    }
                }
                self.run_args(command, args);
                continue;
            }
            if let daidalos_declui::Action::Command(c) = a {
                // `dialog:<id> <JSON>`: 引数を入れた状態でダイアログを開く(部品パレットなど)
                if let Some(rest) = c.strip_prefix("dialog:") {
                    let (id, j) = rest.split_once(' ').unwrap_or((rest, ""));
                    let preset = serde_json::from_str(j).ok();
                    if !self.open_dialog(id, preset.as_ref()) {
                        self.run(id);
                    }
                    continue;
                }
                match c.split_once(' ').map(|(i, a)| (i, serde_json::from_str(a))) {
                    Some((id, Ok(args))) => self.run_args(id, args),
                    _ => self.run(&c),
                }
            }
        }
    }

    /// 選択中の要素のグループ。適用できる編集があれば返す(足の「適用」で確定する)
    fn inspector_model(
        &mut self,
        ui: &mut Ui,
        t: &Theme,
        m: &inspector::Model,
    ) -> Option<(&'static str, &'static str, String)> {
        let kind = m.kinds.first().map_or("", |(k, _)| daidalos_command::kind_label(k));
        type_head(
            ui,
            t,
            icons::for_kind(kind),
            &m.summary,
            &m.kinds
                .iter()
                .map(|(k, n)| format!("{} {n}", daidalos_command::kind_label(k)))
                .collect::<Vec<_>>()
                .join(" / "),
            "▼",
        );
        // フィルタ行
        let (fr, _) = st::row(ui, 34.0, Sense::hover());
        st::hline(ui.painter(), fr, fr.bottom() - 0.5, t.line.color());
        let btn_w = text_w(ui.painter(), "タイプを編集", body(st::F_BODY)) + 20.0;
        let boxr = Rect::from_min_max(
            pos2(fr.left() + 8.0, fr.center().y - 11.0),
            pos2(fr.right() - 8.0 - btn_w - 4.0, fr.center().y + 11.0),
        );
        let cur = self.kind_filter.clone();
        let mut fui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(boxr)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        if m.kinds.len() > 1 {
            let label = cur
                .as_deref()
                .map_or("すべて".to_string(), |k| daidalos_command::kind_label(k).to_string());
            st::dropdown(&mut fui, t, "kind-filter", boxr, &label, |ui| {
                if st::menu_item(ui, t, "すべて", cur.is_none()) {
                    self.kind_filter = None;
                    egui::Popup::close_all(ui.ctx());
                }
                for (k, n) in &m.kinds {
                    let l = format!("{} ({n})", daidalos_command::kind_label(k));
                    if st::menu_item(ui, t, &l, cur.as_deref() == Some(k)) {
                        self.kind_filter = Some(k.clone());
                        egui::Popup::close_all(ui.ctx());
                    }
                }
            });
        } else {
            st::field_box(ui.painter(), t, boxr, &m.summary, t.ink.color());
        }
        let br = Rect::from_min_size(pos2(fr.right() - 8.0 - btn_w, fr.center().y - 11.0), vec2(btn_w, 22.0));
        let mut bui = ui.new_child(egui::UiBuilder::new().max_rect(br));
        let can_edit_type = self
            .app
            .host()
            .registry()
            .get("arch.type_edit")
            .is_some_and(|c| c.enabled(&self.app.context()).is_ok());
        if st::button(&mut bui, t, "タイプを編集", can_edit_type, false)
            .on_hover_text("壁タイプの厚さ・構成を直す(そのタイプの壁すべてに反映)")
            .clicked()
        {
            // 選んだ壁のタイプ名と厚さを初期値にしてダイアログを開く
            let first = self.app.view.selection.first().copied();
            let ty = first.and_then(|i| {
                let t = self.app.doc.get::<daidalos_core::components::TypeRef>(i)?;
                Some(self.app.doc.get::<daidalos_core::components::Name>(t.0)?.0.clone())
            });
            let th = first
                .and_then(|i| self.app.doc.get::<daidalos_arch::WallDef>(i))
                .map(|w| w.thickness);
            let mut preset = serde_json::Map::new();
            if let Some(n) = ty {
                preset.insert("name".into(), n.into());
            }
            if let Some(v) = th {
                preset.insert("thickness".into(), v.into());
            }
            self.open_dialog("arch.type_edit", Some(&serde_json::Value::Object(preset)));
        }
        let mut out = None;
        for g in &m.groups {
            pcat(ui, t, g.title, g.plugin);
            for f in &g.fields {
                match (&f.apply, f.choices.is_empty()) {
                    (Some((cmd, arg)), false) => {
                        let cur_v = match &f.value {
                            Val::One(s) => s.clone(),
                            Val::Mixed => String::new(),
                        };
                        let edit = self.edits.entry(f.label).or_insert_with(|| cur_v.clone()).clone();
                        let cell = prow(ui, t, f.label, edit != cur_v);
                        let shown = if edit.is_empty() {
                            f.value.text().to_string()
                        } else {
                            edit.clone()
                        };
                        let dr = cell.shrink2(vec2(4.0, 1.0));
                        st::dropdown(ui, t, f.label, dr, &shown, |ui| {
                            for c in &f.choices {
                                if st::menu_item(ui, t, c, *c == edit) {
                                    self.edits.insert(f.label, c.clone());
                                    egui::Popup::close_all(ui.ctx());
                                }
                            }
                        });
                        if edit != cur_v && !edit.is_empty() {
                            out = Some((*cmd, *arg, edit));
                        }
                    }
                    _ => prow_text(ui, t, f.label, f.value.text(), None),
                }
            }
        }
        self.place_editor(ui, t);
        self.cad_props(ui, t, &m.cad);
        self.generic_editor(ui, t);
        note(
            ui,
            t,
            "値を選んで下の「適用」を押すと、1 つの操作(Tx)として反映される。",
        );
        out
    }
}

/// `.tsel`: サムネイル 46px・名前・種類・右端の ▼
fn type_head(ui: &mut Ui, t: &Theme, icon: &str, name: &str, sub: &str, caret: &str) {
    let (r, _) = st::row(ui, 62.0, Sense::hover());
    let p = ui.painter();
    st::hline(p, r, r.bottom() - 0.5, t.line2.color());
    let th = Rect::from_min_size(r.min + vec2(8.0, 8.0), vec2(46.0, 46.0));
    st::frame(p, th, 0.0, t.panel2.color(), Some(t.line.color()));
    icons::draw_w(p, icon, th.center(), 30.0, t.ic.color(), 1.25);
    let x = th.right() + 9.0;
    let cw = r.right() - x - 26.0;
    let f = bold(12.5);
    text(
        p,
        pos2(x, r.center().y - 8.0),
        Align2::LEFT_CENTER,
        st::fit(p, name, &f, cw),
        f,
        t.ink.color(),
    );
    let f = body(st::F_BODY);
    text(
        p,
        pos2(x, r.center().y + 9.0),
        Align2::LEFT_CENTER,
        st::fit(p, sub, &f, cw),
        f,
        t.mute.color(),
    );
    if caret != "—" {
        icons::draw(
            p,
            "chev-down",
            pos2(r.right() - 14.0, r.center().y),
            12.0,
            t.mute.color(),
        );
    }
}

/// `.note`: 11.5px・mute・折り返し
fn note(ui: &mut Ui, t: &Theme, s: &str) {
    let w = ui.available_width() - 16.0;
    let g = ui.painter().layout(s.to_string(), body(st::F_SM), t.mute.color(), w);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), g.size().y + 16.0), Sense::hover());
    ui.painter().galley(r.min + vec2(8.0, 8.0), g, t.mute.color());
}

/// 何も選んでいないときの見出しと行(名前・値・チップ)
type LiveIdle = (String, Vec<(String, String, Option<inspector::Chip>)>);

impl Shell {
    /// 操作履歴: 再実行・台本として保存(examples と同じ `cmd <id> <JSON>` の形)
    fn history_pane(&mut self, ui: &mut Ui) {
        let mut rerun: Option<usize> = None;
        ui.horizontal(|ui| {
            if ui.button("台本として保存…").clicked()
                && let Some(p) = rfd::FileDialog::new().set_file_name("session.txt").save_file()
            {
                let r = std::fs::write(&p, crate::history::script(&self.history));
                self.app.status = match r {
                    Ok(()) => format!("操作履歴を {} に保存した", p.display()),
                    Err(e) => format!("保存できない: {e}"),
                };
            }
            if ui.button("履歴を消す").clicked() {
                self.history.clear();
            }
            ui.label(format!("{} 件", self.history.len()));
        });
        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            for (i, (id, a)) in self.history.iter().enumerate().rev() {
                ui.horizontal(|ui| {
                    if ui.small_button("再実行").clicked() {
                        rerun = Some(i);
                    }
                    ui.monospace(crate::history::line(id, a));
                });
            }
        });
        if let Some(i) = rerun {
            let (id, a) = self.history[i].clone();
            self.run_args(&id, a);
        }
    }
}

impl Shell {
    /// 「次の手順」: ワークスペースの手順を、実行済み(✓)・次(▶)・未着手で並べ、押すとコマンドを開く
    fn workflow_guide(&mut self, ui: &mut Ui, t: &Theme) {
        let wfs: Vec<_> = self
            .app
            .host()
            .workflows()
            .into_iter()
            .filter(|w| w.workspace == self.ws_id)
            .cloned()
            .collect();
        let mut run: Option<String> = None;
        for w in wfs {
            pcat(ui, t, &format!("次の手順: {}", w.title), "workflow");
            let ids: Vec<String> = w.steps.iter().map(|s| s.command.clone()).collect();
            let done = |id: &str| self.history.iter().any(|(h, _)| h == id);
            let st = crate::workflow::progress(&ids, &done);
            for (s, st) in w.steps.iter().zip(st) {
                let mark = match st {
                    crate::workflow::State::Done => "✓",
                    crate::workflow::State::Next => "▶",
                    crate::workflow::State::Todo => "・",
                };
                if ui
                    .add(egui::Button::new(format!("{mark} {}", s.title)).frame(false))
                    .clicked()
                {
                    run = Some(s.command.clone());
                }
            }
        }
        if let Some(id) = run {
            self.run(&id);
        }
    }
}

impl Shell {
    /// どの domain の component でも、葉の値をその場で書き換える(Enter かフォーカスを外すと `core.set` が 1 つの Tx で走る)
    fn generic_editor(&mut self, ui: &mut Ui, t: &Theme) {
        let ids = inspector::narrowed(&self.app.doc, &self.app.view.selection, self.kind_filter.as_deref());
        let fields = inspector::generic_fields(&self.app.doc, &ids);
        let mut last = String::new();
        let mut apply: Option<(String, String, String)> = None;
        for f in fields {
            if f.component != last {
                pcat(ui, t, &f.component, "値");
                last = f.component.clone();
            }
            let cur = f.value.text().to_string();
            let cell = prow(ui, t, &f.path, false);
            let key = format!("{}.{}", f.component, f.path);
            let mut buf = self.gen_edits.get(&key).cloned().unwrap_or_else(|| {
                if f.value == Val::Mixed {
                    String::new()
                } else {
                    cur.clone()
                }
            });
            let mut cui = ui.new_child(egui::UiBuilder::new().max_rect(cell.shrink2(vec2(4.0, 1.0))));
            let r = cui.add(
                egui::TextEdit::singleline(&mut buf)
                    .desired_width(cell.width() - 8.0)
                    .hint_text(if f.value == Val::Mixed { "<複数>" } else { "" }),
            );
            if r.has_focus() {
                self.gen_edits.insert(key.clone(), buf.clone());
            } else {
                self.gen_edits.remove(&key);
            }
            if r.lost_focus() && !buf.is_empty() && buf != cur {
                apply = Some((f.component.clone(), f.path.clone(), buf));
            }
        }
        if let Some((c, p, v)) = apply {
            self.run_args("core.set", json!({"component": c, "field": p, "value": v}));
            self.gen_edits.clear();
        }
    }
}

impl Shell {
    /// 部品パレット: `format = "parts"` の引数が宣言する部品の種類を並べ、押すとその部品を 1 つ入れたダイアログを開く
    fn parts_palette(&self, cmd: &str, arg: &str, title: &str) -> Option<serde_json::Value> {
        let c = self.app.host().registry().get(cmd)?;
        let a = c.args_schema.0.iter().find(|a| a.name == arg)?;
        let buttons: Vec<_> = a
            .item
            .iter()
            .map(|it| {
                json!({"type": "button", "label": if it.title.is_empty() { it.op.clone() } else { it.title.clone() },
                    "command": format!("dialog:{cmd} {}", json!({arg: [{"op": it.op}]}))})
            })
            .collect();
        (!buttons.is_empty()).then(|| json!({"type": "section", "title": title, "children": buttons}))
    }
}
