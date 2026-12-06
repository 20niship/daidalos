//! 宣言的 UI。プラグインはこのスキーマ(JSON)だけでパネルを書く。自由な描画は native だけの特権。
//! 描画は [`show`]。操作は [`Action`] で返すので、コマンド実行はホストが M4 の経路で行う。

use std::collections::HashMap;

use egui::{Color32, Pos2, Stroke, Ui, vec2};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChartKind {
    Line,
    Bar,
    Spark,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Node {
    Section {
        title: String,
        #[serde(default)]
        children: Vec<Node>,
    },
    /// キーと値の表
    Kv {
        rows: Vec<(String, String)>,
    },
    Table {
        columns: Vec<String>,
        rows: Vec<Vec<String>>,
    },
    Chart {
        kind: ChartKind,
        series: Vec<f64>,
        #[serde(default)]
        title: String,
    },
    Button {
        label: String,
        command: String,
    },
    Radio {
        id: String,
        options: Vec<String>,
        #[serde(default)]
        value: usize,
    },
    Check {
        id: String,
        label: String,
        #[serde(default)]
        value: bool,
    },
    Input {
        id: String,
        label: String,
        #[serde(default)]
        value: String,
    },
    Tree {
        label: String,
        #[serde(default)]
        children: Vec<Node>,
    },
    Code {
        text: String,
    },
}

/// 画面の操作。ホストが受け取って処理する
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Command(String),
    Set { id: String, value: String },
}

/// 入力欄・ラジオ・チェックの今の値(id → 文字列)
pub type State = HashMap<String, String>;

pub fn parse(json: &str) -> Result<Node, serde_json::Error> {
    serde_json::from_str(json)
}

/// ボタンが呼ぶコマンド ID を全部集める(ホストが登録済みか確かめる用)
pub fn commands(n: &Node) -> Vec<&str> {
    match n {
        Node::Button { command, .. } => vec![command],
        Node::Section { children, .. } | Node::Tree { children, .. } => children.iter().flat_map(commands).collect(),
        _ => vec![],
    }
}

/// 表の行の列数が列見出しと合っているか
pub fn check_tables(n: &Node) -> Result<(), String> {
    match n {
        Node::Table { columns, rows } => match rows.iter().position(|r| r.len() != columns.len()) {
            Some(i) => Err(format!("表の {} 行目の列数が見出しと違います", i + 1)),
            None => Ok(()),
        },
        Node::Section { children, .. } | Node::Tree { children, .. } => children.iter().try_for_each(check_tables),
        _ => Ok(()),
    }
}

/// 折れ線・棒・スパークラインの点(0〜1 の箱の中、y は上向きが小さい)
pub fn chart_points(kind: ChartKind, series: &[f64]) -> Vec<[f32; 2]> {
    if series.is_empty() {
        return vec![];
    }
    let (lo, hi) = series
        .iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), v| (l.min(*v), h.max(*v)));
    let span = (hi - lo).max(1e-12);
    let n = series.len();
    series
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let x = match (kind, n) {
                (_, 1) => 0.5,
                (ChartKind::Bar, _) => (i as f32 + 0.5) / n as f32,
                _ => i as f32 / (n - 1) as f32,
            };
            [x, 1.0 - ((v - lo) / span) as f32]
        })
        .collect()
}

pub fn show(ui: &mut Ui, n: &Node, st: &mut State, accent: Color32, out: &mut Vec<Action>) {
    match n {
        Node::Section { title, children } => {
            ui.label(egui::RichText::new(title).strong());
            ui.separator();
            for c in children {
                show(ui, c, st, accent, out);
            }
        }
        Node::Kv { rows } => {
            egui::Grid::new(rows.as_ptr() as usize).num_columns(2).show(ui, |ui| {
                for (k, v) in rows {
                    ui.label(egui::RichText::new(k).weak());
                    ui.label(v);
                    ui.end_row();
                }
            });
        }
        Node::Table { columns, rows } => {
            egui::Grid::new(rows.as_ptr() as usize).striped(true).show(ui, |ui| {
                for c in columns {
                    ui.label(egui::RichText::new(c).strong().small());
                }
                ui.end_row();
                for r in rows {
                    for c in r {
                        ui.label(egui::RichText::new(c).small());
                    }
                    ui.end_row();
                }
            });
        }
        Node::Chart { kind, series, title } => {
            if !title.is_empty() {
                ui.label(egui::RichText::new(title).small());
            }
            let size = if *kind == ChartKind::Spark {
                vec2(120.0, 24.0)
            } else {
                vec2(ui.available_width().min(260.0), 70.0)
            };
            let (r, _) = ui.allocate_exact_size(size, egui::Sense::hover());
            let pts: Vec<Pos2> = chart_points(*kind, series)
                .iter()
                .map(|p| Pos2::new(r.left() + p[0] * r.width(), r.top() + 2.0 + p[1] * (r.height() - 4.0)))
                .collect();
            let p = ui.painter();
            match kind {
                ChartKind::Bar => {
                    let w = r.width() / pts.len().max(1) as f32 * 0.7;
                    for q in &pts {
                        p.rect_filled(
                            egui::Rect::from_min_max(
                                Pos2::new(q.x - w / 2.0, q.y),
                                Pos2::new(q.x + w / 2.0, r.bottom()),
                            ),
                            1.0,
                            accent,
                        );
                    }
                }
                _ => {
                    p.add(egui::Shape::line(pts, Stroke::new(1.5, accent)));
                }
            }
        }
        Node::Button { label, command } => {
            if ui.button(label).clicked() {
                out.push(Action::Command(command.clone()));
            }
        }
        Node::Radio { id, options, value } => {
            let cur: usize = st.get(id).and_then(|s| s.parse().ok()).unwrap_or(*value);
            for (i, o) in options.iter().enumerate() {
                if ui.radio(cur == i, o).clicked() {
                    st.insert(id.clone(), i.to_string());
                    out.push(Action::Set {
                        id: id.clone(),
                        value: i.to_string(),
                    });
                }
            }
        }
        Node::Check { id, label, value } => {
            let mut on = st.get(id).map_or(*value, |s| s == "true");
            if ui.checkbox(&mut on, label).changed() {
                st.insert(id.clone(), on.to_string());
                out.push(Action::Set {
                    id: id.clone(),
                    value: on.to_string(),
                });
            }
        }
        Node::Input { id, label, value } => {
            ui.horizontal(|ui| {
                ui.label(label);
                let s = st.entry(id.clone()).or_insert_with(|| value.clone());
                if ui.text_edit_singleline(s).changed() {
                    out.push(Action::Set {
                        id: id.clone(),
                        value: s.clone(),
                    });
                }
            });
        }
        Node::Tree { label, children } => {
            if children.is_empty() {
                ui.label(label);
            } else {
                egui::CollapsingHeader::new(label).id_salt(label).show(ui, |ui| {
                    for c in children {
                        show(ui, c, st, accent, out);
                    }
                });
            }
        }
        Node::Code { text } => {
            ui.add(egui::Label::new(egui::RichText::new(text).monospace().size(11.0)));
        }
    }
}

/// ワークスペースごとのサンプル(モックのドメインパネルをスキーマだけで書いたもの。数値はダミー)
pub fn sample(ws: &str) -> Option<&'static str> {
    Some(match ws {
        "mep" => MEP,
        "cam" => CAM,
        "civil" => CIVIL,
        "elec" => ELEC,
        _ => return None,
    })
}

pub const MEP: &str = r#"{"type":"section","title":"設備系統 SA-1","children":[
 {"type":"table","columns":["区間","風量 m³/h","口径","圧損 Pa"],"rows":[["AHU-1→D1","4200","600×400","82"],["D1→D2","2800","500×350","64"],["D2→吹出口","1400","400×300","36"]]},
 {"type":"kv","rows":[["総圧損","182 Pa"],["送風機余裕","12 %"]]},
 {"type":"chart","kind":"bar","title":"区間別 圧損","series":[82,64,36]},
 {"type":"button","label":"系統を計算","command":"mep.calc"}]}"#;

pub const CAM: &str = r#"{"type":"section","title":"CAM 工程","children":[
 {"type":"tree","label":"BRK-1024","children":[{"type":"tree","label":"荒加工 φ12 エンドミル"},{"type":"tree","label":"仕上げ φ6 エンドミル"},{"type":"tree","label":"穴あけ φ8 ドリル"}]},
 {"type":"radio","id":"post","options":["FANUC","Mazak","Heidenhain"],"value":0},
 {"type":"code","text":"G90 G54 G00 X0 Y0\nM03 S8000\nG01 Z-5.0 F300\nM30"}]}"#;

pub const CIVIL: &str = r#"{"type":"section","title":"マスカーブ","children":[
 {"type":"chart","kind":"spark","title":"累積土量 m³","series":[0,120,340,520,480,300,90,-40]},
 {"type":"kv","rows":[["切土","1,820 m³"],["盛土","1,640 m³"],["残土","180 m³"]]},
 {"type":"check","id":"haul","label":"運搬距離を考慮","value":true}]}"#;

pub const ELEC: &str = r#"{"type":"section","title":"負荷集計","children":[
 {"type":"table","columns":["盤","負荷 kVA","需要率"],"rows":[["LP-1","42","0.8"],["LP-2","36","0.7"],["MCC-1","128","0.9"]]},
 {"type":"input","id":"margin","label":"余裕率 %","value":"10"},
 {"type":"button","label":"幹線を選定","command":"el.trunk"}]}"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn モックの代表パネルはスキーマだけで書けて読める() {
        for ws in ["mep", "cam", "civil", "elec"] {
            let n = parse(sample(ws).unwrap()).unwrap_or_else(|e| panic!("{ws}: {e}"));
            check_tables(&n).unwrap();
        }
    }

    #[test]
    fn 直列化して戻せる() {
        let n = parse(MEP).unwrap();
        assert_eq!(parse(&serde_json::to_string(&n).unwrap()).unwrap(), n);
    }

    #[test]
    fn ボタンのコマンドを集める() {
        assert_eq!(commands(&parse(MEP).unwrap()), ["mep.calc"]);
        assert_eq!(commands(&parse(ELEC).unwrap()), ["el.trunk"]);
    }

    #[test]
    fn 列数が合わない表は弾く() {
        let n = parse(r#"{"type":"table","columns":["a","b"],"rows":[["1"]]}"#).unwrap();
        assert!(check_tables(&n).unwrap_err().contains("1 行目"));
    }

    #[test]
    fn 未知の種類は読めない() {
        assert!(parse(r#"{"type":"canvas"}"#).is_err());
    }

    #[test]
    fn スパークラインの点は箱の中() {
        let p = chart_points(ChartKind::Spark, &[0.0, 10.0, 5.0]);
        assert_eq!(p[0], [0.0, 1.0]);
        assert_eq!(p[1], [0.5, 0.0]);
        assert!(chart_points(ChartKind::Line, &[]).is_empty());
    }
}
