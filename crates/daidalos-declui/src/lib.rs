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
        /// セルの編集。指定した列のセルを書き換えると、行の要素を選んでコマンドを実行する
        #[serde(default)]
        edit: Option<TableEdit>,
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
        /// 右クリックメニュー(`コマンド ID` か `コマンド ID {JSON 引数}`)
        #[serde(default)]
        menu: Vec<MenuItem>,
    },
    Code {
        text: String,
    },
}

/// 画面の操作。ホストが受け取って処理する
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Command(String),
    Set {
        id: String,
        value: String,
    },
    /// 表のセル編集: `select` の要素を選んで `command` を `args` で実行する
    TableEdit {
        command: String,
        args: serde_json::Value,
        select: Vec<u64>,
    },
}

/// 入力欄・ラジオ・チェックの今の値(id → 文字列)
pub type State = HashMap<String, String>;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MenuItem {
    pub label: String,
    pub command: String,
}

/// 表のセル編集の宣言。`args` は列ごとの引数名(`null` の列は編集できない)、`select` は行ごとの対象要素の ID
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TableEdit {
    pub command: String,
    pub args: Vec<Option<String>>,
    #[serde(default)]
    pub select: Vec<Vec<u64>>,
    /// 行ごとに引数へ足す値(例: `{"name": "W"}`)。要素を選ばずに行の対象を示すときに使う
    #[serde(default)]
    pub row_args: Vec<serde_json::Value>,
    /// 列ごとの選択肢(空でない列はプルダウンで選ぶ)
    #[serde(default)]
    pub choices: Vec<Vec<String>>,
    /// 行ごとの選択肢(空でない行はその行の編集できる列をプルダウンにする。列の選択肢より優先)
    #[serde(default)]
    pub row_choices: Vec<Vec<String>>,
}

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
        Node::Table { columns, rows, .. } => match rows.iter().position(|r| r.len() != columns.len()) {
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

/// 描画に使う色(ホストのテーマから渡す)。角丸・余白はシェルの Style と同じ値
#[derive(Clone, Copy, Debug)]
pub struct Skin {
    pub accent: Color32,
    pub ink: Color32,
    pub mute: Color32,
    pub line: Color32,
    pub line2: Color32,
    pub panel2: Color32,
    pub radius: f32,
}

const ROW: f32 = 22.0;

fn mono_if_ascii(s: &str, size: f32) -> egui::FontId {
    if s.is_ascii() {
        egui::FontId::monospace(size)
    } else {
        egui::FontId::proportional(size)
    }
}

pub fn show(ui: &mut Ui, n: &Node, st: &mut State, skin: &Skin, out: &mut Vec<Action>) {
    let accent = skin.accent;
    match n {
        Node::Section { title, children } => {
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), egui::Sense::hover());
            let p = ui.painter();
            p.rect_filled(r, 0.0, skin.panel2);
            p.line_segment([r.left_bottom(), r.right_bottom()], Stroke::new(1.0, skin.line2));
            p.text(
                r.left_center() + vec2(8.0, 0.0),
                egui::Align2::LEFT_CENTER,
                title,
                egui::FontId::new(12.0, egui::FontFamily::Name("bold".into())),
                skin.ink,
            );
            for c in children {
                show(ui, c, st, skin, out);
            }
        }
        Node::Kv { rows } => {
            for (k, v) in rows {
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), egui::Sense::hover());
                let x = r.left() + r.width() * 0.44;
                let p = ui.painter();
                p.line_segment([r.left_bottom(), r.right_bottom()], Stroke::new(1.0, skin.line2));
                p.line_segment(
                    [egui::pos2(x, r.top()), egui::pos2(x, r.bottom())],
                    Stroke::new(1.0, skin.line2),
                );
                p.text(
                    r.left_center() + vec2(8.0, 0.0),
                    egui::Align2::LEFT_CENTER,
                    k,
                    egui::FontId::proportional(12.0),
                    skin.ink,
                );
                p.text(
                    egui::pos2(x + 8.0, r.center().y),
                    egui::Align2::LEFT_CENTER,
                    v,
                    mono_if_ascii(v, 11.5),
                    skin.ink,
                );
            }
        }
        Node::Table { columns, rows, edit } => {
            let w = ui.available_width() - 16.0;
            let nc = columns.len().max(1);
            let first = (w * 0.34).max(60.0).min(w);
            let other = (w - first) / (nc.max(2) - 1) as f32;
            let width = |i: usize| if i == 0 { first } else { other };
            let mut draw_row = |ui: &mut Ui, cells: &[String], head: bool, ri: usize| {
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), egui::Sense::hover());
                let mut x = r.left() + 8.0;
                let p = ui.painter().clone();
                if head {
                    p.rect_filled(
                        egui::Rect::from_min_size(egui::pos2(x, r.top()), vec2(w, 20.0)),
                        0.0,
                        skin.panel2,
                    );
                }
                p.line_segment(
                    [
                        egui::pos2(r.left() + 8.0, r.bottom()),
                        egui::pos2(r.left() + 8.0 + w, r.bottom()),
                    ],
                    Stroke::new(1.0, skin.line2),
                );
                for (i, c) in cells.iter().enumerate() {
                    let cw = width(i);
                    let f = if head {
                        egui::FontId::new(11.0, egui::FontFamily::Name("bold".into()))
                    } else {
                        mono_if_ascii(c, 11.0)
                    };
                    let col_arg = edit
                        .as_ref()
                        .filter(|_| !head)
                        .and_then(|e| e.args.get(i).cloned().flatten());
                    if let (Some(e), Some(arg)) = (edit.as_ref(), col_arg) {
                        let cell = egui::Rect::from_min_size(egui::pos2(x + 2.0, r.top() + 1.0), vec2(cw - 4.0, 18.0));
                        let key = format!("{:x}:{ri}:{i}", ui.scope_id().value());
                        let opts = e
                            .row_choices
                            .get(ri)
                            .filter(|o| !o.is_empty())
                            .or_else(|| e.choices.get(i).filter(|o| !o.is_empty()));
                        if let Some(opts) = opts {
                            let mut pick: Option<String> = None;
                            let cell = egui::Rect::from_min_size(cell.min, vec2(cw - 4.0, 18.0));
                            ui.put(cell, |ui: &mut egui::Ui| {
                                egui::ComboBox::from_id_salt(&key)
                                    .selected_text(c.as_str())
                                    .width(cw - 12.0)
                                    .show_ui(ui, |ui| {
                                        for o in opts {
                                            if ui.selectable_label(o == c, o).clicked() && o != c {
                                                pick = Some(o.clone());
                                            }
                                        }
                                    })
                                    .response
                            });
                            if let Some(v) = pick {
                                out.push(Action::TableEdit {
                                    command: e.command.clone(),
                                    args: {
                                        let mut a = e
                                            .row_args
                                            .get(ri)
                                            .cloned()
                                            .filter(|v| v.is_object())
                                            .unwrap_or_else(|| serde_json::json!({}));
                                        a[arg.as_str()] = serde_json::json!(v);
                                        a
                                    },
                                    select: e.select.get(ri).cloned().unwrap_or_default(),
                                });
                            }
                            x += cw;
                            continue;
                        }
                        let mut buf = st.get(&key).cloned().unwrap_or_else(|| c.clone());
                        let resp = ui.put(
                            cell,
                            egui::TextEdit::singleline(&mut buf)
                                .font(f.clone())
                                .align(egui::Align2::RIGHT_CENTER)
                                .desired_width(cw - 4.0),
                        );
                        if resp.has_focus() {
                            st.insert(key, buf.clone());
                        } else {
                            st.remove(&key);
                        }
                        if resp.lost_focus() && buf != *c && !buf.trim().is_empty() {
                            out.push(Action::TableEdit {
                                command: e.command.clone(),
                                args: {
                                    let mut a = e
                                        .row_args
                                        .get(ri)
                                        .cloned()
                                        .filter(|v| v.is_object())
                                        .unwrap_or_else(|| serde_json::json!({}));
                                    a[arg.as_str()] = serde_json::json!(buf.trim());
                                    a
                                },
                                select: e.select.get(ri).cloned().unwrap_or_default(),
                            });
                        }
                    } else if i == 0 {
                        let f = if head { f } else { egui::FontId::proportional(11.0) };
                        p.text(
                            egui::pos2(x + 5.0, r.center().y),
                            egui::Align2::LEFT_CENTER,
                            c,
                            f,
                            skin.ink,
                        );
                    } else {
                        p.text(
                            egui::pos2(x + cw - 5.0, r.center().y),
                            egui::Align2::RIGHT_CENTER,
                            c,
                            f,
                            skin.ink,
                        );
                    }
                    x += cw;
                }
            };
            ui.add_space(6.0);
            draw_row(ui, columns, true, 0);
            for (ri, r) in rows.iter().enumerate() {
                draw_row(ui, r, false, ri);
            }
            ui.add_space(6.0);
        }
        Node::Chart { kind, series, title } => {
            if !title.is_empty() {
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), egui::Sense::hover());
                ui.painter().text(
                    r.left_center() + vec2(8.0, 0.0),
                    egui::Align2::LEFT_CENTER,
                    title,
                    egui::FontId::proportional(11.0),
                    skin.mute,
                );
            }
            let size = if *kind == ChartKind::Spark {
                vec2(ui.available_width() - 16.0, 40.0)
            } else {
                vec2(ui.available_width() - 16.0, 60.0)
            };
            let (outer, _) = ui.allocate_exact_size(vec2(ui.available_width(), size.y + 8.0), egui::Sense::hover());
            let r = egui::Rect::from_min_size(outer.min + vec2(8.0, 2.0), size);
            let pts: Vec<Pos2> = chart_points(*kind, series)
                .iter()
                .map(|p| Pos2::new(r.left() + p[0] * r.width(), r.top() + 2.0 + p[1] * (r.height() - 4.0)))
                .collect();
            let p = ui.painter();
            p.line_segment([r.left_bottom(), r.right_bottom()], Stroke::new(1.0, skin.line));
            match kind {
                ChartKind::Bar => {
                    let w = r.width() / pts.len().max(1) as f32 * 0.6;
                    for q in &pts {
                        p.rect_filled(
                            egui::Rect::from_min_max(
                                Pos2::new(q.x - w / 2.0, q.y),
                                Pos2::new(q.x + w / 2.0, r.bottom()),
                            ),
                            0.0,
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
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                if ui.add(egui::Button::new(label).min_size(vec2(0.0, 22.0))).clicked() {
                    out.push(Action::Command(command.clone()));
                }
            });
            ui.add_space(6.0);
        }
        Node::Radio { id, options, value } => {
            let cur: usize = st.get(id).and_then(|s| s.parse().ok()).unwrap_or(*value);
            for (i, o) in options.iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.add_space(8.0);
                    if ui.radio(cur == i, o).clicked() {
                        st.insert(id.clone(), i.to_string());
                        out.push(Action::Set {
                            id: id.clone(),
                            value: i.to_string(),
                        });
                    }
                });
            }
        }
        Node::Check { id, label, value } => {
            let mut on = st.get(id).map_or(*value, |s| s == "true");
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                if ui.checkbox(&mut on, label).changed() {
                    st.insert(id.clone(), on.to_string());
                    out.push(Action::Set {
                        id: id.clone(),
                        value: on.to_string(),
                    });
                }
            });
        }
        Node::Input { id, label, value } => {
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                let (r, _) = ui.allocate_exact_size(vec2(96.0, 22.0), egui::Sense::hover());
                ui.painter().text(
                    r.left_center(),
                    egui::Align2::LEFT_CENTER,
                    label,
                    egui::FontId::proportional(12.0),
                    skin.mute,
                );
                let s = st.entry(id.clone()).or_insert_with(|| value.clone());
                let e = egui::TextEdit::singleline(s)
                    .align(egui::Align2::LEFT_CENTER)
                    .margin(egui::Margin::symmetric(6, 0))
                    .desired_width(ui.available_width() - 8.0);
                if ui.add_sized([ui.available_width() - 8.0, 22.0], e).changed() {
                    out.push(Action::Set {
                        id: id.clone(),
                        value: s.clone(),
                    });
                }
            });
        }
        Node::Tree { label, children, menu } => {
            let ctx_menu = |r: &egui::Response, out: &mut Vec<Action>| {
                if !menu.is_empty() {
                    r.context_menu(|ui| {
                        for m in menu {
                            if ui.button(&m.label).clicked() {
                                out.push(Action::Command(m.command.clone()));
                                ui.close();
                            }
                        }
                    });
                }
            };
            if children.is_empty() {
                let r = ui
                    .horizontal(|ui| {
                        ui.add_space(8.0);
                        ui.add(egui::Label::new(label).sense(egui::Sense::click()))
                    })
                    .inner;
                ctx_menu(&r, out);
            } else {
                let r = egui::CollapsingHeader::new(label)
                    .id_salt(label)
                    .default_open(true)
                    .show(ui, |ui| {
                        for c in children {
                            show(ui, c, st, skin, out);
                        }
                    });
                ctx_menu(&r.header_response, out);
            }
        }
        Node::Code { text } => {
            let f = egui::FontId::monospace(11.0);
            let g = ui
                .painter()
                .layout(text.clone(), f, skin.ink, ui.available_width() - 28.0);
            let (r, _) = ui.allocate_exact_size(
                vec2(ui.available_width() - 16.0, g.size().y + 12.0),
                egui::Sense::hover(),
            );
            let r = r.translate(vec2(8.0, 0.0));
            ui.painter().rect_filled(r, skin.radius, skin.panel2);
            ui.painter().galley(r.min + vec2(8.0, 6.0), g, skin.ink);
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
