//! CAD 図形の画面: プロパティ欄の「CAD 図形」グループ、レイヤ管理、3D の平面の設定。変更はすべて `io.cad.*` コマンド(Undo で戻る)。

use daidalos_core::ElementId;
use daidalos_io::cadent::{self, CadEntity};
use daidalos_io::cadplane;
use daidalos_io::cadprops::Prop;
use egui::{Color32, Context, Ui, vec2};
use serde_json::{Value, json};

use crate::app::Shell;
use crate::style as st;
use crate::theme::Theme;

#[derive(Default)]
pub struct CadUi {
    pub layers: bool,
    pub plane: bool,
    /// 3D の線を作り直すかの判定(文書の版)
    key3d: Option<(u32, usize, usize, usize, usize)>,
    new_layer: String,
    z: f64,
    level: String,
    points: String,
    /// 色・名前の編集中の文字
    edit: std::collections::HashMap<String, String>,
}

fn c32(c: [f32; 4]) -> Color32 {
    Color32::from_rgb((c[0] * 255.0) as u8, (c[1] * 255.0) as u8, (c[2] * 255.0) as u8)
}

impl Shell {
    /// この画面のコマンドなら真
    pub fn cad_open(&mut self, id: &str) -> bool {
        match id {
            "io.cad.layers" => self.cad.layers = true,
            "io.cad.plane" => self.cad.plane = true,
            _ => return false,
        }
        true
    }

    /// プロパティ欄の CAD の値(`prop`)。値の編集は Enter かフォーカスを外したときにコマンドが走る
    pub fn cad_props(&mut self, ui: &mut Ui, t: &Theme, props: &[Prop]) {
        let mut last = "";
        let mut run: Option<(&'static str, Value)> = None;
        for (n, p) in props.iter().enumerate() {
            if p.group != last {
                crate::panels::pcat(ui, t, p.group, "dd.io");
                last = p.group;
            }
            let cur = p.value.clone().unwrap_or_default();
            let Some(e) = &p.edit else {
                crate::panels::prow_text(ui, t, &p.label, &cur, None);
                continue;
            };
            if p.multiline {
                // 複数行の内容: ラベルの下に全幅の入力欄を出す。フォーカスを外すと 1 つの操作で確定する
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.add_space(8.0);
                    ui.label(&p.label);
                });
                let key = format!("cad.{}.{}", p.group, p.label);
                let mut buf = self.gen_edits.get(&key).cloned().unwrap_or_else(|| cur.clone());
                let r = ui
                    .horizontal(|ui| {
                        ui.add_space(8.0);
                        ui.add(
                            egui::TextEdit::multiline(&mut buf)
                                .desired_rows(4)
                                .desired_width(ui.available_width() - 8.0)
                                .hint_text(if p.value.is_none() { "<複数>" } else { "" }),
                        )
                    })
                    .inner;
                if r.has_focus() {
                    self.gen_edits.insert(key, buf.clone());
                } else {
                    self.gen_edits.remove(&key);
                }
                if r.lost_focus() && buf != cur {
                    run = Some((e.command, e.call_args(&buf)));
                }
                ui.add_space(4.0);
                continue;
            }
            let cell = crate::panels::prow(ui, t, &p.label, false);
            if !p.choices.is_empty() {
                let shown = if p.value.is_none() {
                    "<複数>".to_string()
                } else {
                    cur.clone()
                };
                st::dropdown(
                    ui,
                    t,
                    ("cad", n, &p.label),
                    cell.shrink2(vec2(4.0, 1.0)),
                    &shown,
                    |ui| {
                        for c in &p.choices {
                            if st::menu_item(ui, t, c, *c == cur) {
                                run = Some((e.command, e.call_args(c)));
                                egui::Popup::close_all(ui.ctx());
                            }
                        }
                    },
                );
                continue;
            }
            let key = format!("cad.{}.{}", p.group, p.label);
            let mut buf = self.gen_edits.get(&key).cloned().unwrap_or_else(|| cur.clone());
            let mut cui = ui.new_child(egui::UiBuilder::new().max_rect(cell.shrink2(vec2(4.0, 1.0))));
            let r = cui.add(
                egui::TextEdit::singleline(&mut buf)
                    .desired_width(cell.width() - 8.0)
                    .hint_text(if p.value.is_none() { "<複数>" } else { "" }),
            );
            if r.has_focus() {
                self.gen_edits.insert(key, buf.clone());
            } else {
                self.gen_edits.remove(&key);
            }
            if r.lost_focus() && !buf.is_empty() && buf != cur {
                run = Some((e.command, e.call_args(&buf)));
            }
        }
        if let Some((c, a)) = run {
            self.run_args(c, a);
            self.gen_edits.clear();
        }
    }

    fn cad_layer_cmd(&mut self, args: Value) {
        self.run_args("io.cad.layer", args);
    }

    /// 毎フレーム: 3D の平面に置いた CAD 図形の線を更新し、開いているパネルを描く
    pub fn cad_dialogs(&mut self, ctx: &Context, t: &Theme) {
        self.sync_cad3d();
        if self.cad.layers {
            self.cad_layers_window(ctx, t);
        }
        if self.cad.plane {
            self.cad_plane_window(ctx, t);
        }
    }

    pub fn sync_cad3d(&mut self) {
        let d = &self.app.doc;
        let key = (
            d.world().read_change_tick().get(),
            d.len(),
            d.oplog().len(),
            d.undo_len(),
            d.redo_len(),
        );
        if self.cad.key3d == Some(key) {
            return;
        }
        self.cad.key3d = Some(key);
        let (l, t) = cadplane::geometry3d(d, 100.0);
        self.app.view.cad3d = l;
        self.app.view.text3d = t;
    }

    fn cad_layers_window(&mut self, ctx: &Context, _t: &Theme) {
        let docs = cadent::docs(&self.app.doc);
        let Some((did, _)) = docs.last().cloned() else {
            self.cad.layers = false;
            self.app.status = "CAD 文書がありません(io.cad.open で開く)".into();
            return;
        };
        let doc = &self.app.doc;
        let layers = cadent::layers(doc, did.0);
        let lts: Vec<String> = cadent::linetypes(doc, did.0).into_iter().map(|(_, l)| l.name).collect();
        let mut counts = std::collections::HashMap::<String, usize>::new();
        for (_, e) in doc
            .query::<(&ElementId, &CadEntity)>()
            .iter()
            .filter(|(_, e)| e.doc == did.0)
        {
            *counts.entry(e.layer.to_lowercase()).or_default() += 1;
        }
        let sel_layers: Vec<String> = self
            .app
            .view
            .selection
            .iter()
            .filter_map(|i| doc.get::<CadEntity>(*i).map(|e| e.layer.clone()))
            .collect();
        let mut cmds: Vec<Value> = Vec::new();
        let mut open = true;
        let mut new_name = std::mem::take(&mut self.cad.new_layer);
        let mut edits = std::mem::take(&mut self.cad.edit);
        egui::Window::new("CAD レイヤ")
            .collapsible(false)
            .default_width(640.0)
            .anchor(egui::Align2::LEFT_TOP, [330.0, 250.0])
            .open(&mut open)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if ui.button("全表示").clicked() {
                        cmds.push(json!({"op": "all_on"}));
                    }
                    if ui.button("全非表示").clicked() {
                        cmds.push(json!({"op": "all_off"}));
                    }
                    if ui
                        .add_enabled(!sel_layers.is_empty(), egui::Button::new("選択図形のレイヤだけ表示"))
                        .clicked()
                    {
                        cmds.push(json!({"op": "only", "name": sel_layers.join(",")}));
                    }
                    ui.separator();
                    ui.add(
                        egui::TextEdit::singleline(&mut new_name)
                            .desired_width(110.0)
                            .hint_text("新規レイヤ名"),
                    );
                    if ui
                        .add_enabled(!new_name.is_empty(), egui::Button::new("追加"))
                        .clicked()
                    {
                        cmds.push(json!({"op": "add", "name": std::mem::take(&mut new_name)}));
                    }
                });
                ui.separator();
                egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                    egui::Grid::new("cad-layers")
                        .striped(true)
                        .num_columns(9)
                        .show(ui, |ui| {
                            for h in ["表示", "凍結", "ロック", "色", "名前", "線種", "線の太さ", "図形", ""]
                            {
                                ui.label(h);
                            }
                            ui.end_row();
                            for (_, l) in &layers {
                                let n = l.name.clone();
                                let mut on = l.on;
                                if ui.checkbox(&mut on, "").on_hover_text("表示 / 非表示").changed() {
                                    cmds.push(json!({"name": n, "show": if on { "on" } else { "off" }}));
                                }
                                let mut fr = l.frozen;
                                if ui.checkbox(&mut fr, "").changed() {
                                    cmds.push(json!({"name": n, "frozen": fr}));
                                }
                                let mut lk = l.locked;
                                if ui.checkbox(&mut lk, "").changed() {
                                    cmds.push(json!({"name": n, "locked": lk}));
                                }
                                // 色の見本と、ACI・#rrggbb の入力
                                ui.horizontal(|ui| {
                                    let col = cadent::parse_color(&l.color)
                                        .and_then(cadent::rgba)
                                        .unwrap_or([0.0, 0.0, 0.0, 1.0]);
                                    let (r, _) = ui.allocate_exact_size(vec2(14.0, 14.0), egui::Sense::hover());
                                    ui.painter().rect_filled(r, 2.0, c32(col));
                                    let k = format!("c:{n}");
                                    let buf = edits.entry(k.clone()).or_insert_with(|| l.color.clone());
                                    let rsp = ui.add_sized([64.0, 20.0], egui::TextEdit::singleline(buf));
                                    if rsp.lost_focus() {
                                        if *buf != l.color && cadent::parse_color(buf).is_some() {
                                            cmds.push(json!({"name": n, "color": buf.clone()}));
                                        }
                                        edits.remove(&k);
                                    }
                                });
                                let k = format!("n:{n}");
                                let buf = edits.entry(k.clone()).or_insert_with(|| l.name.clone());
                                let rsp = ui.add_sized([150.0, 20.0], egui::TextEdit::singleline(buf));
                                if rsp.lost_focus() {
                                    if *buf != l.name && !buf.is_empty() {
                                        cmds.push(json!({"op": "rename", "name": n, "new_name": buf.clone()}));
                                    }
                                    edits.remove(&k);
                                }
                                egui::ComboBox::from_id_salt(("lt", &n))
                                    .width(110.0)
                                    .selected_text(l.linetype.clone())
                                    .show_ui(ui, |ui| {
                                        for t in &lts {
                                            if ui.selectable_label(*t == l.linetype, t).clicked() {
                                                cmds.push(json!({"name": n, "linetype": t}));
                                            }
                                        }
                                    });
                                egui::ComboBox::from_id_salt(("lw", &n))
                                    .width(90.0)
                                    .selected_text(cadent::lw_name(l.lineweight))
                                    .show_ui(ui, |ui| {
                                        for w in cadent::LINEWEIGHTS
                                            .iter()
                                            .filter(|w| **w >= -3 && **w != -1 && **w != -2)
                                        {
                                            if ui.selectable_label(*w == l.lineweight, cadent::lw_name(*w)).clicked() {
                                                cmds.push(json!({"name": n, "lineweight": w.to_string()}));
                                            }
                                        }
                                    });
                                ui.label(counts.get(&l.name.to_lowercase()).copied().unwrap_or(0).to_string());
                                if ui
                                    .small_button("×")
                                    .on_hover_text("削除(図形がないレイヤだけ)")
                                    .clicked()
                                {
                                    cmds.push(json!({"op": "delete", "name": n}));
                                }
                                ui.end_row();
                            }
                        });
                });
            });
        self.cad.layers = open;
        self.cad.new_layer = new_name;
        self.cad.edit = edits;
        for c in cmds {
            let mut c = c;
            if c.get("op").is_none() {
                c["op"] = "set".into();
            }
            self.cad_layer_cmd(c);
            if let Some(e) = self.app.last_error.take() {
                self.app.status = e;
            }
        }
    }

    fn cad_plane_window(&mut self, ctx: &Context, t: &Theme) {
        let docs = cadent::docs(&self.app.doc);
        let Some((did, d)) = docs.last().cloned() else {
            self.cad.plane = false;
            self.app.status = "CAD 文書がありません(io.cad.open で開く)".into();
            return;
        };
        let levels = cadplane::levels(&self.app.doc);
        let plane = cadplane::planes(&self.app.doc)
            .into_iter()
            .find(|(_, p)| p.doc == did.0);
        let wall = self.app.view.selection.first().copied();
        let mut cmds: Vec<(String, Value)> = Vec::new();
        let mut open = true;
        let mut state = std::mem::take(&mut self.cad);
        let props = cadplane_props(&self.app.doc, did, plane.as_ref().map(|p| p.0));
        let mut ui_props = false;
        egui::Window::new("CAD を 3D の平面に置く")
            .collapsible(false)
            .default_width(380.0)
            .anchor(egui::Align2::RIGHT_TOP, [-300.0, 215.0])
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label(format!("{}({})", d.file.rsplit('/').next().unwrap_or(&d.file), d.unit));
                ui.separator();
                ui.label("水平面");
                ui.horizontal(|ui| {
                    ui.label("レベル");
                    egui::ComboBox::from_id_salt("cad-plane-level")
                        .selected_text(if state.level.is_empty() { "なし" } else { &state.level })
                        .show_ui(ui, |ui| {
                            if ui.selectable_label(state.level.is_empty(), "なし").clicked() {
                                state.level.clear();
                            }
                            for (_, n, e) in &levels {
                                if ui
                                    .selectable_label(*n == state.level, format!("{n}({e:.2} m)"))
                                    .clicked()
                                {
                                    state.level = n.clone();
                                }
                            }
                        });
                    ui.label("高さ z(m)");
                    ui.add(egui::DragValue::new(&mut state.z).speed(0.05));
                    if ui.button("水平面に置く").clicked() {
                        let mut a = json!({"op": "horizontal", "doc": did.0, "z": state.z});
                        if !state.level.is_empty() {
                            a["level"] = state.level.clone().into();
                        }
                        cmds.push(("io.cad.plane".into(), a));
                    }
                });
                ui.separator();
                ui.label("鉛直面");
                ui.horizontal(|ui| {
                    let ok = wall.is_some_and(|w| self.app.doc.get_value(w, "Wall").ok().flatten().is_some());
                    if ui
                        .add_enabled(ok, egui::Button::new("選択した壁の面に置く"))
                        .on_hover_text("3D ビューで壁をクリックしてから押す")
                        .clicked()
                        && let Some(w) = wall
                    {
                        cmds.push(("io.cad.plane".into(), json!({"op": "element", "doc": did.0, "id": w.0})));
                    }
                });
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut state.points)
                            .desired_width(250.0)
                            .hint_text("原点;x 方向の点;平面上の点 例 0,0,0;1,0,0;0,0,1"),
                    );
                    if ui.button("3 点で置く").clicked() {
                        cmds.push((
                            "io.cad.plane".into(),
                            json!({"op": "three_points", "doc": did.0, "points": state.points}),
                        ));
                    }
                });
                ui.separator();
                ui_props = plane.is_some();
                if plane.is_some() {
                    if ui.button("平面を外す").clicked() {
                        cmds.push(("io.cad.plane".into(), json!({"op": "remove", "doc": did.0})));
                    }
                } else {
                    ui.label("まだ平面に置いていません");
                }
            });
        let docid = did;
        self.cad = state;
        self.cad.plane = open;
        if ui_props {
            // 平面の値(原点・回転・倍率・単位)は右のプロパティ欄でも編集できるよう、ここにも並べる
            egui::Window::new("平面の値")
                .collapsible(false)
                .default_width(340.0)
                .anchor(egui::Align2::RIGHT_TOP, [-300.0, 405.0])
                .show(ctx, |ui| {
                    ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                    self.cad_props(ui, t, &props);
                });
        }
        let _ = docid;
        for (c, a) in cmds {
            self.run_args(&c, a);
            if let Some(e) = self.app.last_error.take() {
                self.app.status = e;
            }
        }
    }

    /// 台本の `cad <動詞>`
    pub fn cad_script(&mut self, rest: &str) -> Result<(), String> {
        let (verb, arg) = rest.split_once(' ').map_or((rest, ""), |(a, b)| (a, b.trim()));
        match verb {
            "layers" => self.cad.layers = true,
            "plane" => self.cad.plane = true,
            "close" => {
                self.cad.layers = false;
                self.cad.plane = false;
            }
            // `select <種類>`: その種類の最初の図形を選ぶ(`select Text 2` は 2 番目)
            "select" => {
                let (kind, nth) = arg.split_once(' ').map_or((arg, "1"), |(a, b)| (a, b.trim()));
                let nth: usize = nth.parse().map_err(|_| "番号が数値ではありません")?;
                let mut v: Vec<ElementId> = self
                    .app
                    .doc
                    .query::<(&ElementId, &CadEntity)>()
                    .iter()
                    .filter(|(_, e)| e.kind == kind)
                    .map(|(i, _)| *i)
                    .collect();
                v.sort();
                let id = v.get(nth.saturating_sub(1)).ok_or("その図形がありません")?;
                self.app.view.selection = vec![*id];
            }
            "level" => self.cad.level = arg.into(),
            "z" => self.cad.z = arg.parse().map_err(|_| "数値ではありません")?,
            v => return Err(format!("cad の動詞: {v}")),
        }
        Ok(())
    }
}

fn cadplane_props(doc: &daidalos_core::Document, _did: ElementId, plane: Option<ElementId>) -> Vec<Prop> {
    plane
        .map(|p| daidalos_io::cadprops::props(doc, &[p]))
        .unwrap_or_default()
}
