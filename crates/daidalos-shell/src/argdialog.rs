//! ArgSchema から作る引数ダイアログ。`format` が path-open / path-save の引数には「参照…」でファイルダイアログを出す。

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};

use daidalos_command::{Arg, ArgType};
use serde_json::{Map, Value, json};

pub struct ArgDialog {
    pub id: String,
    pub title: String,
    args: Vec<Arg>,
    text: Vec<String>,
    flag: Vec<bool>,
    /// 開いているファイルダイアログ(引数の添字と結果の受け口)
    picking: Option<(usize, Receiver<Option<PathBuf>>)>,
    error: String,
}

impl ArgDialog {
    /// パス用の引数を 1 つでも持つコマンドだけダイアログにする
    pub fn new(id: &str, title: &str, args: &[Arg]) -> Option<Self> {
        if !args.iter().any(|a| a.format.is_some()) {
            return None;
        }
        let show = |v: &Option<Value>| match v {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Null) | None => String::new(),
            Some(v) => v.to_string(),
        };
        Some(Self {
            id: id.into(),
            title: title.into(),
            text: args.iter().map(|a| show(&a.default)).collect(),
            flag: args.iter().map(|a| a.default == Some(json!(true))).collect(),
            args: args.to_vec(),
            picking: None,
            error: String::new(),
        })
    }

    fn collect(&self) -> Result<Value, String> {
        let mut m = Map::new();
        for (i, a) in self.args.iter().enumerate() {
            let t = self.text[i].trim();
            let label = if a.title.is_empty() { &a.name } else { &a.title };
            let v = match a.ty {
                ArgType::Boolean => json!(self.flag[i]),
                _ if t.is_empty() => {
                    if a.required {
                        return Err(format!("{label} を入力してください"));
                    }
                    continue;
                }
                ArgType::String => json!(t),
                ArgType::Number => json!(t.parse::<f64>().map_err(|_| format!("{label} は数値にしてください"))?),
                ArgType::Integer => json!(t.parse::<i64>().map_err(|_| format!("{label} は整数にしてください"))?),
                ArgType::Json => serde_json::from_str(t).map_err(|e| format!("{label} は JSON にしてください({e})"))?,
            };
            m.insert(a.name.clone(), v);
        }
        Ok(Value::Object(m))
    }

    /// 描画する。実行するなら引数を返す。閉じるなら `open` を偽にする
    pub fn show(&mut self, ctx: &egui::Context, open: &mut bool) -> Option<Value> {
        if let Some((i, rx)) = &self.picking {
            match rx.try_recv() {
                Ok(p) => {
                    if let Some(p) = p {
                        self.text[*i] = p.to_string_lossy().into_owned();
                    }
                    self.picking = None;
                }
                Err(_) => ctx.request_repaint_after(std::time::Duration::from_millis(100)),
            }
        }
        let mut run = None;
        egui::Window::new(&self.title)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                egui::Grid::new("args")
                    .num_columns(2)
                    .spacing([8.0, 6.0])
                    .show(ui, |ui| {
                        for i in 0..self.args.len() {
                            let a = self.args[i].clone();
                            let label = if a.title.is_empty() {
                                a.name.clone()
                            } else {
                                a.title.clone()
                            };
                            ui.label(if a.required { format!("{label} *") } else { label })
                                .on_hover_text(&a.description);
                            match a.ty {
                                ArgType::Boolean => {
                                    ui.checkbox(&mut self.flag[i], "");
                                }
                                _ if !a.choices.is_empty() => {
                                    egui::ComboBox::from_id_salt(("arg", i))
                                        .selected_text(&self.text[i])
                                        .show_ui(ui, |ui| {
                                            for c in &a.choices {
                                                ui.selectable_value(&mut self.text[i], c.clone(), c);
                                            }
                                        });
                                }
                                _ => {
                                    ui.horizontal(|ui| {
                                        ui.add(egui::TextEdit::singleline(&mut self.text[i]).desired_width(320.0));
                                        if let Some(f) = &a.format
                                            && ui
                                                .add_enabled(self.picking.is_none(), egui::Button::new("参照…"))
                                                .clicked()
                                        {
                                            self.picking = Some((i, pick(f == "path-save", &self.text[i])));
                                        }
                                    });
                                }
                            }
                            ui.end_row();
                        }
                    });
                if !self.error.is_empty() {
                    ui.colored_label(egui::Color32::LIGHT_RED, &self.error);
                }
                ui.horizontal(|ui| {
                    if ui.button("実行").clicked() {
                        match self.collect() {
                            Ok(v) => run = Some(v),
                            Err(e) => self.error = e,
                        }
                    }
                    if ui.button("キャンセル").clicked() {
                        *open = false;
                    }
                });
            });
        run
    }
}

/// OS のファイルダイアログを別スレッドで開く(閉じるまで UI を止めない)
fn pick(save: bool, current: &str) -> Receiver<Option<PathBuf>> {
    let (tx, rx) = channel();
    let cur = PathBuf::from(current);
    std::thread::spawn(move || {
        let mut d = rfd::FileDialog::new();
        if let Some(dir) = cur.parent().filter(|p| p.is_dir()) {
            d = d.set_directory(dir);
        }
        if let Some(n) = cur.file_name() {
            d = d.set_file_name(n.to_string_lossy());
        }
        let _ = tx.send(if save { d.save_file() } else { d.pick_file() });
    });
    rx
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arg(name: &str, ty: ArgType, format: Option<&str>, required: bool, default: Option<Value>) -> Arg {
        serde_json::from_value(json!({"name": name, "type": match ty {
            ArgType::String => "string", ArgType::Number => "number", ArgType::Integer => "integer", ArgType::Boolean => "boolean", ArgType::Json => "json" },
            "format": format, "required": required, "default": default})).unwrap()
    }

    #[test]
    fn collects_typed_values_and_skips_blank_optionals() {
        let args = [
            arg("path", ArgType::String, Some("path-save"), true, None),
            arg("scale", ArgType::Number, None, false, Some(json!(200.0))),
            arg("n", ArgType::Integer, None, false, None),
            arg("flag", ArgType::Boolean, None, false, Some(json!(true))),
        ];
        assert!(ArgDialog::new("x", "x", &args[1..]).is_none());
        let mut d = ArgDialog::new("x", "x", &args).unwrap();
        assert!(d.collect().unwrap_err().contains("path"));
        d.text[0] = "/tmp/a.ifc".into();
        assert_eq!(
            d.collect().unwrap(),
            json!({"path": "/tmp/a.ifc", "scale": 200.0, "flag": true})
        );
        d.text[2] = "1.5".into();
        assert!(d.collect().is_err());
    }
}
