//! プロパティ欄の「接続」グループ: 配管・継手・機器ポートの各ポート(向き・口径・系統・接続先)と、接続の操作。

use daidalos_core::ElementId;
use egui::{Sense, Ui};
use serde_json::{Value, json};

use crate::app::Shell;
use crate::panels::{pcat, prow_text};
use crate::style as st;
use crate::theme::Theme;

fn dir_label(d: &Value) -> String {
    let v: Vec<f64> = d
        .as_array()
        .map(|a| a.iter().filter_map(Value::as_f64).collect())
        .unwrap_or_default();
    if v.len() != 3 {
        return "-".into();
    }
    let k = (0..3).max_by(|&i, &j| v[i].abs().total_cmp(&v[j].abs())).unwrap_or(0);
    if v[k].abs() < 0.9 {
        return format!("({:.2}, {:.2}, {:.2})", v[0], v[1], v[2]);
    }
    format!("{}{}", if v[k] > 0.0 { "+" } else { "-" }, ["X", "Y", "Z"][k])
}

fn size_label(s: &Value) -> String {
    match s {
        Value::Number(n) => format!("φ{:.0}", n.as_f64().unwrap_or(0.0)),
        Value::Array(a) if a.len() == 2 => format!(
            "{:.0}×{:.0}",
            a[0].as_f64().unwrap_or(0.0),
            a[1].as_f64().unwrap_or(0.0)
        ),
        _ => "-".into(),
    }
}

impl Shell {
    pub fn mepconn_properties(&mut self, ui: &mut Ui, t: &Theme) {
        if self.ws_id != "mep" || self.app.diff.is_some() {
            return;
        }
        let sel = self.app.view.selection.clone();
        let Some(&id) = sel.first() else { return };
        let doc = &self.app.doc;
        let g = daidalos_mep::Graph::build(doc, 2.0);
        let info = daidalos_mep::connections(doc, &g, id);
        let ports = info["ports"].as_array().cloned().unwrap_or_default();
        if ports.is_empty() {
            return;
        }
        pcat(ui, t, "接続", "dd.mep");
        let mut jump: Option<u64> = None;
        for p in &ports {
            let end = p["end"].as_str().unwrap_or("");
            let end_l = match end {
                "start" => "始点",
                "end" => "終点",
                "port" => "ポート",
                x => x,
            };
            let sys = p["system"].as_str().unwrap_or("");
            prow_text(
                ui,
                t,
                end_l,
                &format!(
                    "{} {}  向き {} {}",
                    size_label(&p["size_mm"]),
                    sys,
                    dir_label(&p["dir"]),
                    ""
                ),
                None,
            );
            let conn = p["connected"].as_array().cloned().unwrap_or_default();
            if conn.is_empty() {
                prow_text(ui, t, "  接続先", "なし(開放端)", None);
            }
            for c in conn {
                let (cid, name, ce) = (
                    c["id"].as_u64().unwrap_or(0),
                    c["name"].as_str().unwrap_or(""),
                    c["end"].as_str().unwrap_or(""),
                );
                let ce = match ce {
                    "start" => "始点",
                    "end" => "終点",
                    "middle" => "途中",
                    _ => "ポート",
                };
                let r = ui.add(
                    egui::Label::new(
                        egui::RichText::new(format!("    → {name}({ce})"))
                            .color(t.accent.color())
                            .size(st::F_SM),
                    )
                    .sense(Sense::click()),
                );
                if r.clicked() {
                    jump = Some(cid);
                }
            }
        }
        let mut cmd: Option<(&str, Value)> = None;
        ui.horizontal_wrapped(|ui| {
            if st::button(ui, t, "分岐を追加", true, false).clicked() {
                cmd = Some(("mep.tap", json!({"target": id.0, "dir": "0,0,1", "length": 1.0})));
            }
            if st::button(ui, t, "つながっている配管を選択", true, false).clicked() {
                cmd = Some((
                    "mep.select.connected",
                    json!({"ids": sel.iter().map(|i| i.0).collect::<Vec<_>>()}),
                ));
            }
            if st::button(ui, t, "接続を切る", true, false).clicked() {
                cmd = Some((
                    "mep.disconnect",
                    json!({"ids": sel.iter().map(|i| i.0).collect::<Vec<_>>()}),
                ));
            }
            if sel.len() == 2 && st::button(ui, t, "接続する", true, false).clicked() {
                cmd = Some((
                    "mep.connect",
                    json!({"a": sel[0].0, "a_end": "end", "b": sel[1].0, "b_end": "start"}),
                ));
            }
        });
        if let Some(j) = jump {
            self.app.view.selection = vec![ElementId(j)];
        }
        if let Some((c, a)) = cmd {
            self.run_args(c, a);
        }
    }
}
