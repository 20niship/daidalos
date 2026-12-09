//! シートの一括パブリッシュ: 形式(PDF・DXF・SVG・IFC)・縮尺・出力先を「設定セット」(名前付きプリセット)で保存し、
//! 手順を 1 つずつ実行して進捗を出す(途中でキャンセルできる)。図面は `io.drawings`、IFC は `io.ifc` を通る。

use egui::Context;
use serde_json::{Value, json};

use crate::app::Shell;

const FORMATS: [(&str, &str); 4] = [("pdf", "PDF"), ("dxf", "DXF"), ("svg", "SVG"), ("ifc", "IFC")];
const KIND: &str = "publish";

pub struct PublishUi {
    pub open: bool,
    pub dir: String,
    pub scale: f64,
    pub fmts: [bool; 4],
    pub sel: String,
    pub name: String,
    /// 実行待ちの手順(表示名・コマンド・引数)と、完了した数
    steps: Vec<(String, &'static str, Value)>,
    done: usize,
    pub msg: String,
}

impl Default for PublishUi {
    fn default() -> Self {
        Self {
            open: false,
            dir: String::new(),
            scale: 100.0,
            fmts: [true, true, false, false],
            sel: String::new(),
            name: String::new(),
            steps: vec![],
            done: 0,
            msg: String::new(),
        }
    }
}

impl PublishUi {
    fn values(&self) -> Value {
        json!({"dir": self.dir, "scale": self.scale, "fmts": self.fmts})
    }

    fn load(&mut self, v: &Value) {
        self.dir = v["dir"].as_str().unwrap_or("").into();
        self.scale = v["scale"].as_f64().unwrap_or(100.0);
        if let Some(a) = v["fmts"].as_array() {
            for (i, x) in a.iter().take(4).enumerate() {
                self.fmts[i] = x.as_bool().unwrap_or(false);
            }
        }
    }
}

impl Shell {
    pub fn pub_open(&mut self, id: &str) -> bool {
        if id != "io.publish" {
            return false;
        }
        if self.publ.dir.is_empty() {
            self.publ.dir = daidalos_io::commands::export_dir()
                .join("publish")
                .to_string_lossy()
                .into();
        }
        self.publ.open = true;
        true
    }

    /// 手順を組み立てて実行待ちにする
    pub fn pub_start(&mut self) {
        let u = &mut self.publ;
        let draw: Vec<&str> = FORMATS
            .iter()
            .zip(u.fmts)
            .filter(|((k, _), on)| *on && *k != "ifc")
            .map(|((k, _), _)| *k)
            .collect();
        u.steps.clear();
        u.done = 0;
        if !draw.is_empty() {
            u.steps.push((
                format!("図面({})", draw.join("・")),
                "io.drawings",
                json!({"dir": u.dir, "scale": u.scale, "formats": draw.join(",")}),
            ));
        }
        if u.fmts[3] {
            let p = std::path::Path::new(&u.dir).join("model.ifc");
            u.steps
                .push(("IFC".into(), "io.ifc", json!({"path": p.to_string_lossy()})));
        }
        u.msg = if u.steps.is_empty() {
            "形式を選んでください".into()
        } else {
            String::new()
        };
    }

    /// 次の手順を 1 つ実行する(毎フレーム 1 つ。台本では全部)
    pub fn pub_step(&mut self) {
        if self.publ.done >= self.publ.steps.len() {
            return;
        }
        let (label, cmd, args) = self.publ.steps[self.publ.done].clone();
        self.run_args(cmd, args);
        let r = self
            .app
            .last_error
            .take()
            .map_or_else(|| format!("{label}: 完了"), |e| format!("{label}: {e}"));
        self.publ.done += 1;
        self.publ.msg = if self.publ.done == self.publ.steps.len() {
            format!("パブリッシュ完了({} 手順)→ {}", self.publ.steps.len(), self.publ.dir)
        } else {
            r
        };
    }

    pub fn pub_dialog(&mut self, ctx: &Context) {
        if !self.publ.open {
            return;
        }
        let running = self.publ.done < self.publ.steps.len();
        if running {
            self.pub_step();
            ctx.request_repaint();
        }
        let mut open = true;
        let (mut go, mut cancel, mut loaded) = (false, false, None);
        let mut save = false;
        let io = &self.io;
        let names = io.presets.names(KIND);
        let u = &mut self.publ;
        egui::Window::new("シートを一括パブリッシュ")
            .collapsible(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .open(&mut open)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label("設定セット");
                    let before = u.sel.clone();
                    egui::ComboBox::from_id_salt("pubset")
                        .selected_text(if u.sel.is_empty() {
                            "(未保存)"
                        } else {
                            u.sel.as_str()
                        })
                        .show_ui(ui, |ui| {
                            for n in &names {
                                ui.selectable_value(&mut u.sel, n.clone(), n);
                            }
                        });
                    if u.sel != before {
                        loaded = Some(u.sel.clone());
                    }
                    ui.add(
                        egui::TextEdit::singleline(&mut u.name)
                            .desired_width(120.0)
                            .hint_text("名前"),
                    );
                    save = ui.button("保存").clicked();
                });
                ui.horizontal(|ui| {
                    for (i, (_, l)) in FORMATS.iter().enumerate() {
                        ui.checkbox(&mut u.fmts[i], *l);
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("縮尺 1 :");
                    ui.add(egui::DragValue::new(&mut u.scale).range(10.0..=2000.0));
                });
                ui.horizontal(|ui| {
                    ui.label("出力先");
                    ui.text_edit_singleline(&mut u.dir);
                });
                if running || u.done > 0 {
                    ui.add(egui::ProgressBar::new(u.done as f32 / u.steps.len().max(1) as f32).show_percentage());
                }
                ui.horizontal(|ui| {
                    go = ui.add_enabled(!running, egui::Button::new("パブリッシュ")).clicked();
                    cancel = ui.add_enabled(running, egui::Button::new("キャンセル")).clicked();
                });
                ui.label(&u.msg);
            });
        self.publ.open = open;
        if let Some(n) = loaded
            && let Some(p) = self.io.presets.get(KIND, &n)
        {
            let v = p.values.clone();
            self.publ.load(&v);
            self.publ.name = n;
        }
        if save && !self.publ.name.trim().is_empty() {
            let (n, v) = (self.publ.name.trim().to_string(), self.publ.values());
            self.io.presets.upsert(KIND, &n, v);
            self.io_save_presets();
            self.publ.sel = n;
        }
        if cancel {
            self.publ.steps.truncate(self.publ.done);
            self.publ.msg = "キャンセルしました".into();
        }
        if go {
            self.pub_start();
        }
    }

    pub fn pub_script(&mut self, rest: &str) -> Result<(), String> {
        let (verb, arg) = rest.split_once(' ').map_or((rest, ""), |(a, b)| (a, b.trim()));
        match verb {
            "open" => {
                self.pub_open("io.publish");
            }
            "dir" => self.publ.dir = arg.into(),
            "scale" => self.publ.scale = arg.parse().map_err(|_| "数値ではありません")?,
            // `pub fmt pdf on|off`
            "fmt" => {
                let (k, v) = arg.split_once(' ').ok_or("pub fmt <形式> on|off")?;
                let i = FORMATS
                    .iter()
                    .position(|f| f.0 == k)
                    .ok_or("形式は pdf / dxf / svg / ifc")?;
                self.publ.fmts[i] = v.trim() == "on";
            }
            "save" => {
                let v = self.publ.values();
                self.io.presets.upsert(KIND, arg, v);
                self.io_save_presets();
                self.publ.sel = arg.into();
                self.publ.name = arg.into();
            }
            "load" => {
                let v = self
                    .io
                    .presets
                    .get(KIND, arg)
                    .ok_or("設定セットがありません")?
                    .values
                    .clone();
                self.publ.load(&v);
                self.publ.sel = arg.into();
            }
            "go" => {
                self.pub_start();
                while self.publ.done < self.publ.steps.len() {
                    self.pub_step();
                }
            }
            v => return Err(format!("pub の動詞: {v}")),
        }
        Ok(())
    }
}
