//! LandXML の取り込み・書き出しダイアログ。取り込みはファイルを読んで、サーフェス・線形・縦断を一覧にしてチェックで選ぶ。

use daidalos_io::landxml::{self, LandXml};
use egui::Context;
use serde_json::json;

use crate::app::Shell;

#[derive(Default)]
pub struct LxUi {
    pub open: bool,
    pub export: bool,
    pub path: String,
    parsed: Option<Result<LandXml, String>>,
    parsed_for: String,
    /// サーフェスごとのチェック(`parsed` と同じ順)
    pub surf: Vec<bool>,
    pub align: bool,
    pub prof: bool,
    pub msg: String,
}

impl Shell {
    pub fn lx_open(&mut self, id: &str) -> bool {
        if !matches!(id, "civil.landxml.import" | "civil.landxml") {
            return false;
        }
        let u = &mut self.lx;
        u.open = true;
        u.export = id == "civil.landxml";
        u.align = true;
        u.prof = true;
        if u.surf.is_empty() {
            u.surf = vec![true; 1];
        }
        true
    }

    fn lx_reparse(&mut self) {
        let u = &mut self.lx;
        if u.export || u.parsed_for == u.path {
            return;
        }
        u.parsed_for = u.path.clone();
        u.parsed = (!u.path.is_empty()).then(|| {
            std::fs::read_to_string(&u.path)
                .map_err(|e| format!("{}: {e}", u.path))
                .and_then(|t| landxml::parse(&t).map_err(|e| e.to_string()))
        });
        u.surf = match &u.parsed {
            Some(Ok(l)) => vec![true; l.surfaces.len()],
            _ => vec![],
        };
    }

    pub fn lx_go(&mut self) {
        self.lx_reparse();
        let u = &self.lx;
        let (id, args) = if u.export {
            (
                "civil.landxml",
                json!({"path": u.path, "surfaces": u.surf.first().copied().unwrap_or(true), "alignments": u.align, "profiles": u.prof && u.align}),
            )
        } else {
            let names: Vec<String> = match &u.parsed {
                Some(Ok(l)) => l
                    .surfaces
                    .iter()
                    .zip(&u.surf)
                    .filter(|(_, on)| **on)
                    .map(|(t, _)| {
                        if t.name.is_empty() {
                            "地形".to_string()
                        } else {
                            t.name.clone()
                        }
                    })
                    .collect(),
                _ => vec![],
            };
            (
                "civil.landxml.import",
                json!({"path": u.path, "surfaces": if names.is_empty() { "-".to_string() } else { names.join(",") },
                    "alignments": u.align, "profiles": u.prof}),
            )
        };
        self.run_args(id, args);
        self.lx.msg = self.app.last_error.take().unwrap_or_else(|| self.app.status.clone());
    }

    pub fn lx_dialog(&mut self, ctx: &Context) {
        if !self.lx.open {
            return;
        }
        self.lx_reparse();
        let mut open = true;
        let mut go = false;
        let u = &mut self.lx;
        let title = if u.export {
            "LandXML 書き出し"
        } else {
            "LandXML 取り込み"
        };
        egui::Window::new(title)
            .collapsible(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .open(&mut open)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label("ファイル");
                    ui.text_edit_singleline(&mut u.path);
                    if ui.button("参照...").clicked() {
                        let d = rfd::FileDialog::new().add_filter("LandXML", &["xml"]);
                        let p = if u.export { d.save_file() } else { d.pick_file() };
                        if let Some(p) = p {
                            u.path = p.to_string_lossy().into_owned();
                        }
                    }
                });
                if u.export {
                    ui.label("書き出す要素");
                    if u.surf.is_empty() {
                        u.surf = vec![true];
                    }
                    ui.checkbox(&mut u.surf[0], "地形(サーフェス)");
                } else {
                    match &u.parsed {
                        Some(Err(e)) => {
                            ui.colored_label(egui::Color32::LIGHT_RED, e);
                        }
                        Some(Ok(l)) => {
                            ui.label("サーフェス");
                            for (i, t) in l.surfaces.iter().enumerate() {
                                let n = if t.name.is_empty() { "地形" } else { &t.name };
                                ui.checkbox(&mut u.surf[i], format!("{n}(点 {})", t.points.len()));
                            }
                        }
                        None => {
                            ui.label("ファイルを指定すると、含まれる要素を一覧します");
                        }
                    }
                }
                let a_label = match &u.parsed {
                    Some(Ok(l)) if !u.export => l.alignments.first().map_or("線形".to_string(), |a| {
                        format!("線形 {}(要素 {})", a.name, a.segments.len())
                    }),
                    _ => "線形".into(),
                };
                ui.checkbox(&mut u.align, a_label);
                ui.add_enabled(u.align, egui::Checkbox::new(&mut u.prof, "縦断"));
                go = ui.button(if u.export { "書き出し" } else { "取り込み" }).clicked();
                if let Some(Ok(l)) = &u.parsed
                    && !u.export
                {
                    for w in &l.warnings {
                        ui.label(format!("注意: {w}"));
                    }
                }
                ui.label(&u.msg);
            });
        self.lx.open = open;
        if go {
            self.lx_go();
        }
    }

    pub fn lx_script(&mut self, rest: &str) -> Result<(), String> {
        let (verb, arg) = rest.split_once(' ').map_or((rest, ""), |(a, b)| (a, b.trim()));
        match verb {
            "open" => {
                self.lx_open(if arg == "export" {
                    "civil.landxml"
                } else {
                    "civil.landxml.import"
                });
            }
            "path" => {
                self.lx.path = arg.into();
                self.lx_reparse();
            }
            // `lx surf <番号> on|off`
            "surf" => {
                let (i, v) = arg.split_once(' ').ok_or("lx surf <番号> on|off")?;
                let i: usize = i.parse().map_err(|_| "番号が数値ではありません")?;
                *self.lx.surf.get_mut(i).ok_or("その番号のサーフェスはありません")? = v.trim() == "on";
            }
            "align" => self.lx.align = arg == "on",
            "prof" => self.lx.prof = arg == "on",
            "go" => self.lx_go(),
            v => return Err(format!("lx の動詞: {v}")),
        }
        Ok(())
    }
}
