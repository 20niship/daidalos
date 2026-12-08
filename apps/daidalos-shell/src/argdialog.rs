//! ArgSchema から作る引数ダイアログ。全コマンドの引数を `plugin.toml` の宣言どおりに入れられる
//! (数値・選択・要素/通り芯/レベルの候補・表・部品フォーム・ファイル/フォルダ・「図面で指定」)。

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};

use daidalos_command::{Arg, ArgType};
use serde_json::Value;

use crate::argform::{Form, Part, Val, is_parts, is_table};

/// ダイアログの結果
pub enum Action {
    None,
    Run(Value),
    /// 「図面で指定」(引数の添字・モード)
    Pick(usize, String),
}

pub struct ArgDialog {
    pub id: String,
    pub title: String,
    pub form: Form,
    /// 引数ごとの候補(`ref` から取る)
    pub cands: Vec<Vec<String>>,
    /// 「選択から」で入れる、選択中の要素の名前
    pub selected: Vec<String>,
    /// 引数ごとの貼り付け欄・追加する部品の種類
    paste: Vec<String>,
    add_op: Vec<usize>,
    /// 開いているファイルダイアログ(引数の添字と結果の受け口)
    picking: Option<(usize, Receiver<Option<PathBuf>>)>,
    pub error: String,
    /// 1 行欄で Enter が押された(実行する)
    submit: bool,
    /// 「図面で指定」の取り先が部品フォームの欄のとき(部品の番号・欄の番号)
    pick_cell: Option<(usize, usize)>,
}

impl ArgDialog {
    /// 引数が 1 つでもあるコマンドはダイアログにする
    pub fn new(id: &str, title: &str, args: &[Arg]) -> Option<Self> {
        if args.is_empty() {
            return None;
        }
        Some(Self {
            id: id.into(),
            title: title.into(),
            form: Form::new(args),
            cands: vec![Vec::new(); args.len()],
            selected: Vec::new(),
            paste: vec![String::new(); args.len()],
            add_op: vec![0; args.len()],
            picking: None,
            error: String::new(),
            submit: false,
            pick_cell: None,
        })
    }

    pub fn collect(&self) -> Result<Value, String> {
        self.form.collect()
    }

    /// 「図面で指定」の結果を欄に入れる(`point` は `x,y`、`polyline` は `x,y x,y …`、`element` は名前)
    pub fn apply_pick(&mut self, i: usize, text: &str) {
        if let Some((k, j)) = self.pick_cell.take() {
            if let Val::Parts(ps) = &mut self.form.vals[i]
                && let Some(c) = ps.get_mut(k).and_then(|p| p.cells.get_mut(j))
            {
                *c = text.into();
            }
            return;
        }
        match &mut self.form.vals[i] {
            Val::Text(s) => *s = text.into(),
            Val::Table(rows) => {
                *rows = Form::parse_table(&self.form.args[i], text);
            }
            _ => {}
        }
    }

    fn fill_selected(&mut self, i: usize) {
        let joined = self.selected.join(if is_list(&self.form.args[i]) { "," } else { "" });
        let one = self.selected.first().cloned().unwrap_or_default();
        if let Val::Text(s) = &mut self.form.vals[i] {
            *s = if is_list(&self.form.args[i]) { joined } else { one };
        }
    }

    /// 描画する。実行するなら引数を返す。閉じるなら `open` を偽にする
    pub fn show(&mut self, ctx: &egui::Context, open: &mut bool) -> Action {
        if let Some((i, rx)) = &self.picking {
            match rx.try_recv() {
                Ok(p) => {
                    let i = *i;
                    if let (Some(p), Val::Text(s)) = (p, &mut self.form.vals[i]) {
                        *s = p.to_string_lossy().into_owned();
                    }
                    self.picking = None;
                }
                Err(_) => ctx.request_repaint_after(std::time::Duration::from_millis(100)),
            }
        }
        let mut act = Action::None;
        let enter = std::mem::take(&mut self.submit);
        egui::Window::new(&self.title)
            .collapsible(false)
            .resizable(true)
            .max_height(ctx.content_rect().height() * 0.85)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .max_height(ctx.content_rect().height() * 0.7)
                    .show(ui, |ui| {
                        egui::Grid::new("args")
                            .num_columns(2)
                            .spacing([8.0, 6.0])
                            .show(ui, |ui| {
                                for i in 0..self.form.args.len() {
                                    let a = self.form.args[i].clone();
                                    let label = if a.title.is_empty() {
                                        a.name.clone()
                                    } else {
                                        a.title.clone()
                                    };
                                    ui.label(if a.required { format!("{label} *") } else { label })
                                        .on_hover_text(&a.description);
                                    ui.vertical(|ui| {
                                        if let Some(p) = self.field(ui, i, &a) {
                                            act = Action::Pick(i, p);
                                        }
                                        if !a.description.is_empty() && (is_table(&a) || is_parts(&a)) {
                                            ui.small(&a.description);
                                        }
                                    });
                                    ui.end_row();
                                }
                            });
                    });
                if !self.error.is_empty() {
                    ui.colored_label(egui::Color32::LIGHT_RED, &self.error);
                }
                ui.horizontal(|ui| {
                    if ui.button("実行").clicked() || enter {
                        match self.collect() {
                            Ok(v) => act = Action::Run(v),
                            Err(e) => self.error = e,
                        }
                    }
                    if ui.button("キャンセル").clicked() {
                        *open = false;
                    }
                });
            });
        act
    }

    /// 1 引数の入力欄。「図面で指定」が押されたらそのモードを返す
    fn field(&mut self, ui: &mut egui::Ui, i: usize, a: &Arg) -> Option<String> {
        let mut pick_mode = None;
        match &mut self.form.vals[i] {
            Val::Flag(b) => {
                ui.checkbox(b, "");
            }
            Val::Table(rows) => {
                table_ui(ui, i, a, rows, &mut self.paste[i]);
                if let Some(m) = &a.pick
                    && ui
                        .button("図面で指定")
                        .on_hover_text("平面図でクリックして入れる")
                        .clicked()
                {
                    pick_mode = Some(m.clone());
                }
            }
            Val::Parts(parts) => {
                let mut cell = None;
                parts_ui(
                    ui,
                    i,
                    a,
                    parts,
                    (&mut self.paste[i], &mut self.add_op[i]),
                    &mut self.error,
                    &mut cell,
                );
                if let Some((k, j, m)) = cell {
                    self.pick_cell = Some((k, j));
                    pick_mode = Some(m);
                }
            }
            Val::Text(_) if !a.choices.is_empty() => {
                let Val::Text(t) = &mut self.form.vals[i] else {
                    unreachable!()
                };
                egui::ComboBox::from_id_salt(("arg", i))
                    .selected_text(t.as_str())
                    .show_ui(ui, |ui| {
                        if !a.required {
                            ui.selectable_value(t, String::new(), "(指定しない)");
                        }
                        for c in &a.choices {
                            ui.selectable_value(t, c.clone(), c);
                        }
                    });
            }
            Val::Text(_) => {
                let multiline = a.ty == ArgType::Json;
                let cands = self.cands[i].clone();
                let has_sel = !self.selected.is_empty() && (a.refs.is_some() || a.pick.as_deref() == Some("element"));
                let mut from_sel = false;
                let mut enter = false;
                // スケッチの図形データ: 図形の種類ごとの欄(寸法は式でもよい)
                let labels: &[&str] = if a.format.as_deref() == Some("sketch") {
                    match self.form.index("shape").map(|k| &self.form.vals[k]) {
                        Some(Val::Text(sh)) if sh == "rect" => &["X", "Y", "幅", "高さ"],
                        Some(Val::Text(sh)) if sh == "rrect" => &["X", "Y", "幅", "高さ", "R"],
                        Some(Val::Text(sh)) if sh == "circle" => &["中心 X", "中心 Y", "直径"],
                        _ => &[],
                    }
                } else {
                    &[]
                };
                let Val::Text(t) = &mut self.form.vals[i] else {
                    unreachable!()
                };
                if !labels.is_empty() {
                    let mut cells: Vec<String> = t.split(',').map(|c| c.trim().to_string()).collect();
                    cells.resize(labels.len().max(cells.len()), String::new());
                    let before = cells.clone();
                    ui.horizontal(|ui| {
                        for (c, l) in cells.iter_mut().zip(labels) {
                            ui.label(*l);
                            ui.add(egui::TextEdit::singleline(c).desired_width(54.0));
                        }
                    });
                    if cells != before {
                        let n = cells.iter().rposition(|c| !c.is_empty()).map_or(0, |k| k + 1);
                        *t = cells[..n].join(",");
                    }
                }
                ui.horizontal(|ui| {
                    if multiline {
                        ui.add(egui::TextEdit::multiline(t).desired_rows(3).desired_width(320.0));
                    } else {
                        let r = ui.add(egui::TextEdit::singleline(t).desired_width(if is_short(a) {
                            120.0
                        } else {
                            320.0
                        }));
                        enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    }
                    if !cands.is_empty() {
                        cand_combo(ui, i, a, t, &cands);
                    }
                    if has_sel
                        && ui
                            .button("選択から")
                            .on_hover_text("選択中の要素の名前を入れる")
                            .clicked()
                    {
                        from_sel = true;
                    }
                    if let Some(m) = &a.pick
                        && ui
                            .button("図面で指定")
                            .on_hover_text("平面図でクリックして入れる")
                            .clicked()
                    {
                        pick_mode = Some(m.clone());
                    }
                });
                let path_mode = a
                    .format
                    .clone()
                    .filter(|f| matches!(f.as_str(), "path-open" | "path-save" | "dir"));
                if let Some(f) = path_mode {
                    let cur = t.clone();
                    if ui
                        .add_enabled(self.picking.is_none(), egui::Button::new("参照…"))
                        .clicked()
                    {
                        self.picking = Some((i, pick(&f, &cur)));
                    }
                }
                self.submit |= enter;
                if from_sel {
                    self.fill_selected(i);
                }
            }
        }
        pick_mode
    }
}

fn is_list(a: &Arg) -> bool {
    a.name == "walls" || a.name == "exclude" || a.name == "only" || a.name.ends_with("s") && a.refs.is_some()
}

fn is_short(a: &Arg) -> bool {
    matches!(a.ty, ArgType::Number | ArgType::Integer) && a.format.is_none()
}

/// 候補を選ぶとテキストに入る。`grid-ref` は交点とレベルを別に選んで `X1/YA@RFL` に組み立てる
fn cand_combo(ui: &mut egui::Ui, i: usize, a: &Arg, t: &mut String, cands: &[String]) {
    egui::ComboBox::from_id_salt(("cand", i))
        .selected_text("候補")
        .width(60.0)
        .show_ui(ui, |ui| {
            for c in cands {
                if ui.selectable_label(false, c).clicked() {
                    if a.format.as_deref() == Some("grid-ref")
                        && let Some((_, lv)) = t.split_once('@')
                    {
                        *t = format!("{c}@{lv}");
                    } else if a.format.as_deref() == Some("element-list") && !t.trim().is_empty() {
                        t.push(',');
                        t.push_str(c);
                    } else {
                        *t = c.clone();
                    }
                }
            }
        });
}

fn table_ui(ui: &mut egui::Ui, i: usize, a: &Arg, rows: &mut Vec<Vec<String>>, paste: &mut String) {
    let n = a.columns.len();
    for r in rows.iter_mut() {
        r.resize(n.max(r.len()), String::new());
    }
    egui::Grid::new(("table", i)).spacing([4.0, 3.0]).show(ui, |ui| {
        ui.label("");
        for c in &a.columns {
            ui.label(if c.title.is_empty() { &c.name } else { &c.title });
        }
        ui.end_row();
        let (mut del, mut dup, mut up) = (None, None, None);
        for (k, r) in rows.iter_mut().enumerate() {
            ui.label(format!("{}", k + 1));
            for c in r.iter_mut() {
                ui.add_sized([72.0, 20.0], egui::TextEdit::singleline(c));
            }
            ui.horizontal(|ui| {
                if ui.small_button("✕").on_hover_text("行を削除").clicked() {
                    del = Some(k);
                }
                if ui.small_button("複").on_hover_text("行を複製").clicked() {
                    dup = Some(k);
                }
                if k > 0 && ui.small_button("↑").on_hover_text("上へ").clicked() {
                    up = Some(k);
                }
            });
            ui.end_row();
        }
        if let Some(k) = del {
            rows.remove(k);
        }
        if let Some(k) = dup {
            let r = rows[k].clone();
            rows.insert(k + 1, r);
        }
        if let Some(k) = up {
            rows.swap(k, k - 1);
        }
    });
    ui.horizontal(|ui| {
        if ui.button("行を追加").clicked() {
            rows.push(vec![String::new(); n]);
        }
    });
    ui.collapsing("貼り付け(1 行 = 1 行、タブ・カンマ区切り)", |ui| {
        ui.add(egui::TextEdit::multiline(paste).desired_rows(3).desired_width(320.0));
        if ui.button("表に追加").clicked() {
            for line in paste.lines().filter(|l| !l.trim().is_empty()) {
                let mut r: Vec<String> = line.split(['\t', ',', ';']).map(|c| c.trim().to_string()).collect();
                r.resize(n.max(r.len()), String::new());
                rows.push(r);
            }
            paste.clear();
        }
    });
}

fn parts_ui(
    ui: &mut egui::Ui,
    i: usize,
    a: &Arg,
    parts: &mut Vec<Part>,
    (paste, add_op): (&mut String, &mut usize),
    error: &mut String,
    pick: &mut Option<(usize, usize, String)>,
) {
    let (mut del, mut dup) = (None, None);
    for (k, p) in parts.iter_mut().enumerate() {
        let Some(item) = a.item.iter().find(|it| it.op == p.op) else {
            continue;
        };
        let head = format!(
            "{}. {}",
            k + 1,
            if item.title.is_empty() { &item.op } else { &item.title }
        );
        egui::CollapsingHeader::new(head)
            .id_salt(("part", i, k))
            .default_open(parts_len_small(item.fields.len()))
            .show(ui, |ui| {
                egui::Grid::new(("partgrid", i, k)).num_columns(2).show(ui, |ui| {
                    for (j, (f, c)) in item.fields.iter().zip(p.cells.iter_mut()).enumerate() {
                        ui.label(if f.required {
                            format!("{} *", f.title)
                        } else {
                            f.title.clone()
                        });
                        if f.choices.is_empty() {
                            ui.horizontal(|ui| {
                                ui.add(egui::TextEdit::singleline(c).desired_width(190.0));
                                let mode = match f.format.as_deref() {
                                    Some("xyz") => Some("point3d"),
                                    Some("xy") => Some("point"),
                                    _ => None,
                                };
                                if let Some(m) = mode
                                    && ui
                                        .small_button("図面")
                                        .on_hover_text("平面図でクリックして入れる")
                                        .clicked()
                                {
                                    *pick = Some((k, j, m.into()));
                                }
                            });
                        } else {
                            egui::ComboBox::from_id_salt(("pc", i, k, &f.name))
                                .selected_text(c.as_str())
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(c, String::new(), "(指定しない)");
                                    for ch in &f.choices {
                                        ui.selectable_value(c, ch.clone(), ch);
                                    }
                                });
                        }
                        ui.end_row();
                    }
                });
                ui.horizontal(|ui| {
                    if ui.small_button("削除").clicked() {
                        del = Some(k);
                    }
                    if ui.small_button("複製").clicked() {
                        dup = Some(k);
                    }
                });
            });
    }
    if let Some(k) = del {
        parts.remove(k);
    }
    if let Some(k) = dup {
        let p = parts[k].clone();
        parts.insert(k + 1, p);
    }
    ui.horizontal(|ui| {
        *add_op = (*add_op).min(a.item.len().saturating_sub(1));
        egui::ComboBox::from_id_salt(("addop", i))
            .selected_text(label_of(&a.item[*add_op]))
            .show_ui(ui, |ui| {
                for (n, it) in a.item.iter().enumerate() {
                    ui.selectable_value(add_op, n, label_of(it));
                }
            });
        if ui.button("部品を追加").clicked() {
            parts.push(Form::new_part(&a.item[*add_op]));
        }
    });
    ui.collapsing("JSON の貼り付け(部品の配列)", |ui| {
        ui.add(egui::TextEdit::multiline(paste).desired_rows(4).desired_width(320.0));
        if ui.button("取り込む").clicked() {
            let mut f = Form::new(std::slice::from_ref(a));
            match serde_json::from_str::<Value>(paste.trim())
                .map_err(|e| e.to_string())
                .and_then(|v| f.set_json(&a.name, &v))
            {
                Ok(()) => {
                    if let Val::Parts(ps) = f.vals.remove(0) {
                        parts.extend(ps);
                    }
                    paste.clear();
                    error.clear();
                }
                Err(e) => *error = format!("取り込めません: {e}"),
            }
        }
    });
}

fn parts_len_small(n: usize) -> bool {
    n <= 4
}

fn label_of(it: &daidalos_command::Item) -> &str {
    if it.title.is_empty() { &it.op } else { &it.title }
}

/// OS のファイルダイアログを別スレッドで開く(閉じるまで UI を止めない)
fn pick(mode: &str, current: &str) -> Receiver<Option<PathBuf>> {
    let (tx, rx) = channel();
    let cur = PathBuf::from(current);
    let mode = mode.to_string();
    std::thread::spawn(move || {
        let mut d = rfd::FileDialog::new();
        if let Some(dir) = cur.parent().filter(|p| p.is_dir()) {
            d = d.set_directory(dir);
        }
        if let Some(n) = cur.file_name() {
            d = d.set_file_name(n.to_string_lossy());
        }
        let _ = tx.send(match mode.as_str() {
            "path-save" => d.save_file(),
            "dir" => d.pick_folder(),
            _ => d.pick_file(),
        });
    });
    rx
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn arg(name: &str, ty: ArgType, format: Option<&str>, required: bool, default: Option<Value>) -> Arg {
        serde_json::from_value(json!({"name": name, "type": match ty {
            ArgType::String => "string", ArgType::Number => "number", ArgType::Integer => "integer", ArgType::Boolean => "boolean", ArgType::Json => "json" },
            "format": format, "required": required, "default": default})).unwrap()
    }

    #[test]
    fn every_command_with_args_gets_a_dialog_and_collects_typed_values() {
        let args = [
            arg("path", ArgType::String, Some("path-save"), true, None),
            arg("scale", ArgType::Number, None, false, Some(json!(200.0))),
            arg("n", ArgType::Integer, None, false, None),
            arg("flag", ArgType::Boolean, None, false, Some(json!(true))),
        ];
        assert!(ArgDialog::new("x", "x", &args[1..]).is_some());
        assert!(ArgDialog::new("x", "x", &[]).is_none());
        let mut d = ArgDialog::new("x", "x", &args).unwrap();
        assert!(d.collect().unwrap_err().contains("path"));
        *d.form.text_mut("path").unwrap() = "/tmp/a.ifc".into();
        assert_eq!(
            d.collect().unwrap(),
            json!({"path": "/tmp/a.ifc", "scale": 200.0, "flag": true})
        );
        *d.form.text_mut("n").unwrap() = "1.5".into();
        assert!(d.collect().is_err());
    }
}
