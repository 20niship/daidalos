//! 画面確認用の自動操作。`DAIDALOS_SHOTS=<出力先>` と `DAIDALOS_SHOTS_STEPS=ws:arch,select:beam,palette:断面,…` で、
//! 手順ごとに窓のスクリーンショットを PNG に保存して終了する(CI にはない GPU 付きの手元確認用)。

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use daidalos_core::components::Kind;

use crate::app::{PaletteState, Shell};
use crate::workspace::SideTab;

pub struct Shots {
    dir: PathBuf,
    steps: Vec<String>,
    i: usize,
    wait: u32,
    asked: bool,
    got: Arc<Mutex<Option<Arc<egui::ColorImage>>>>,
}

impl Shots {
    pub fn from_env() -> Option<Shots> {
        let dir = PathBuf::from(std::env::var_os("DAIDALOS_SHOTS")?);
        let steps = std::env::var("DAIDALOS_SHOTS_STEPS").unwrap_or_default();
        let steps: Vec<String> = steps.split(',').filter(|s| !s.is_empty()).map(String::from).collect();
        std::fs::create_dir_all(&dir).ok()?;
        Some(Shots {
            dir,
            steps,
            i: 0,
            wait: 0,
            asked: false,
            got: Arc::default(),
        })
    }
}

fn save(path: &std::path::Path, img: &egui::ColorImage) {
    let Ok(f) = std::fs::File::create(path) else { return };
    let mut enc = png::Encoder::new(std::io::BufWriter::new(f), img.size[0] as u32, img.size[1] as u32);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let Ok(mut w) = enc.write_header() else { return };
    let bytes: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_array()).collect();
    let _ = w.write_image_data(&bytes);
}

impl Shell {
    fn apply_step(&mut self, ctx: &egui::Context, step: &str) {
        let (k, v) = step.split_once(':').unwrap_or((step, ""));
        match k {
            "ws" => self.set_ws(v),
            "theme" => self.set_theme(ctx, v),
            // 画面の分割(`layout:3d` / `split` / `plan` / `frame`)
            "layout" => self.app.set_layout(match v {
                "3d" => daidalos_viewer::Layout::ThreeD,
                "plan" => daidalos_viewer::Layout::Plan,
                "frame" => daidalos_viewer::Layout::Frame,
                _ => daidalos_viewer::Layout::Split,
            }),
            "side" => {
                self.side = SideTab::ALL.into_iter().find(|t| format!("{t:?}").to_lowercase() == v);
            }
            "select" => {
                let want = match v {
                    "beam" => Some(Kind::Beam),
                    "wall" => Some(Kind::Wall),
                    _ => None,
                };
                self.app.view.click(None, false);
                if let Some(w) = want {
                    let ids: Vec<_> = self
                        .app
                        .doc
                        .query::<(&daidalos_core::ElementId, &Kind)>()
                        .iter()
                        .filter(|(_, k)| **k == w)
                        .map(|(i, _)| *i)
                        .take(2)
                        .collect();
                    for id in ids {
                        self.app.view.click(Some(id), true);
                    }
                }
            }
            "palette" => {
                self.palette = (v != "close").then(|| PaletteState {
                    query: v.into(),
                    sel: 0,
                })
            }
            "tab" => self.shot_new_tab(),
            "bottom" => {
                self.bottom = match v {
                    "python" => crate::app::Bottom::Python,
                    "table" => crate::app::Bottom::Table,
                    _ => crate::app::Bottom::Log,
                }
            }
            // Python コンソールのサンプル N を実行して、終わるまで待つ(起動に数秒かかる)
            "py" => {
                if let Some((_, code)) = v.parse::<usize>().ok().and_then(|n| crate::panels::PY_SAMPLES.get(n)) {
                    self.py_code = (*code).into();
                    self.bottom = crate::app::Bottom::Python;
                    self.py.run(code);
                    let t0 = std::time::Instant::now();
                    std::thread::sleep(std::time::Duration::from_millis(100));
                    while self.py.state() != daidalos_py::State::Ready && t0.elapsed().as_secs() < 60 {
                        self.app.pump_python(&self.py);
                        std::thread::sleep(std::time::Duration::from_millis(10));
                    }
                    self.app.pump_python(&self.py);
                    self.py_out.extend(self.py.poll());
                }
            }
            // 外から画面を撮るために止める(ミリ秒)
            "hold" => std::thread::sleep(std::time::Duration::from_millis(v.parse().unwrap_or(1000))),
            "icons" => self.gallery = v != "close",
            // ファイルメニューを開く(`menu:file`)・閉じる(`menu:close`)
            "menu" => self.file_menu = v == "file",
            // 右クリックメニューの中身を見せる(`ctxmenu`)。実物の egui メニューは右クリックで開く
            "ctxmenu" => self.ctx_demo = v != "close",
            "cmd" => self.run(v),
            // 日照・レンダー・結果色のダイアログと、影・サンパスの表示(`dlg:sun` / `dlg:panel` / `dlg:cmap` / `dlg:shadow`)
            "dlg" => match v {
                "sun" => self.ru.sun = true,
                "panel" => self.ru.panel = true,
                "mat" => self.mat.open = true,
                "cmap" => self.ru.cmap = true,
                // 構造の変位の色分け(`dlg:disp`)
                "disp" => {
                    self.run_args("struct.view", serde_json::json!({"show": "変位"}));
                    self.app.plan = None;
                }
                "shadow" => {
                    self.app.view.ext.render.shadow = true;
                    self.app.view.ext.render.sunpath = true;
                }
                _ => {}
            },
            // 新規プロジェクト(arch / factory)
            "new" => self.app.new_project(v),
            // 操作の台本(1 行ずつ。`cmd <id> [JSON]`・`select`・`wclick`・`whover`・`key` など)
            "run" => self.run_script(v),
            _ => eprintln!("不明な手順: {step}"),
        }
    }

    fn run_script(&mut self, path: &str) {
        let Ok(text) = std::fs::read_to_string(path) else {
            eprintln!("台本 {path} を読めません");
            return;
        };
        // `$DATA` は例のデータの置き場(`DAIDALOS_DATA`、なければ target/example-data)
        let data = std::env::var("DAIDALOS_DATA").unwrap_or_else(|_| "target/example-data".into());
        let text = text.replace("$DATA", &data);
        for line in text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
        {
            // GUI の経路(ダイアログのフォーム → 実行)で台本を再生する行。`open <id>`・`fill <引数> <文字列>`・`fillj <引数> <JSON>`・`submit`
            let (verb, rest) = line.split_once(' ').unwrap_or((line, ""));
            match verb {
                "open" => {
                    self.run(rest.trim());
                    continue;
                }
                "fill" | "fillj" => {
                    let (name, v) = rest.split_once(' ').unwrap_or((rest, ""));
                    let Some(d) = self.dialog.as_mut() else {
                        eprintln!("{line}: ダイアログが開いていません");
                        continue;
                    };
                    let r = if verb == "fill" {
                        d.form.set_json(name, &serde_json::Value::String(v.trim().into()))
                    } else {
                        serde_json::from_str(v)
                            .map_err(|e| e.to_string())
                            .and_then(|j| d.form.set_json(name, &j))
                    };
                    if let Err(e) = r {
                        eprintln!("{line}: {e}");
                    }
                    continue;
                }
                // 候補のコンボから N 番目を選ぶ(`pickc <引数> <N>`)。表の行は `rows <引数> 行|行|…`(各行は列をカンマ区切り)
                "pickc" | "rows" => {
                    let (name, v) = rest.split_once(' ').unwrap_or((rest, ""));
                    let Some(d) = self.dialog.as_mut() else { continue };
                    let Some(i) = d.form.index(name) else { continue };
                    if verb == "pickc" {
                        let c = v.trim().parse::<usize>().ok().and_then(|n| d.cands[i].get(n).cloned());
                        match c {
                            Some(c) => {
                                let _ = d.form.set_json(name, &serde_json::Value::String(c));
                            }
                            None => eprintln!("{line}: 候補がありません"),
                        }
                    } else {
                        let rows = v
                            .split('|')
                            .map(|r| r.split(',').map(|c| c.trim().to_string()).collect())
                            .collect();
                        d.form.vals[i] = crate::argform::Val::Table(rows);
                    }
                    continue;
                }
                // 「図面で指定」を押す(`pick <引数>`)。3D の中央をクリックする(`click3`)・平面図の座標でクリックする(`wclick` と同じ)
                "pick" => {
                    if let Some(d) = self.dialog.take() {
                        let mode = d
                            .form
                            .index(rest.trim())
                            .and_then(|i| d.form.args[i].pick.clone().map(|m| (i, m)));
                        match mode {
                            Some((i, m)) => {
                                self.app.start_pick(&m);
                                self.dialog_hidden = Some((d, i));
                            }
                            None => self.dialog = Some(d),
                        }
                    }
                    continue;
                }
                "click3" => {
                    let (r3, _) = self.app.rects();
                    if let Some(r) = r3 {
                        let (x, y) = (r.x as f64 + r.w as f64 / 2.0, r.y as f64 + r.h as f64 / 2.0);
                        use daidalos_viewer::{Button, Input};
                        self.app.event(Input::Move(x, y));
                        self.app.event(Input::Down(Button::Left, x, y));
                        self.app.event(Input::Up(Button::Left, x, y));
                    }
                    continue;
                }
                // ジョブ(骨組解析など)が終わるまで待つ
                "waitjob" => {
                    let t0 = std::time::Instant::now();
                    while self.app.busy() && t0.elapsed().as_secs() < 60 {
                        std::thread::sleep(std::time::Duration::from_millis(20));
                        self.app.pump_jobs();
                    }
                    self.app.pump_jobs();
                    continue;
                }
                "submit" => {
                    if let Some(d) = self.dialog.take() {
                        match d.collect() {
                            Ok(a) => {
                                self.run_args(&d.id, a);
                                if let Some(e) = self.app.last_error.take() {
                                    eprintln!("{}: {e}", d.id);
                                }
                            }
                            Err(e) => eprintln!("{}: {e}", d.id),
                        }
                    }
                    continue;
                }
                _ => {}
            }
            if verb == "pub" {
                if let Err(e) = self.pub_script(rest) {
                    eprintln!("{line}: {e}");
                }
                continue;
            }
            if verb == "lx" {
                if let Err(e) = self.lx_script(rest) {
                    eprintln!("{line}: {e}");
                }
                continue;
            }
            if verb == "diff" {
                if let Err(e) = self.diff_script(rest) {
                    eprintln!("{line}: {e}");
                }
                continue;
            }
            if verb == "clash" {
                if let Err(e) = self.clash_script(rest) {
                    eprintln!("{line}: {e}");
                }
                continue;
            }
            if verb == "cad" {
                if let Err(e) = self.cad_script(rest) {
                    eprintln!("{line}: {e}");
                }
                continue;
            }
            if verb == "iss" {
                if let Err(e) = self.iss_script(rest) {
                    eprintln!("{line}: {e}");
                }
                continue;
            }
            if verb == "io" {
                if let Err(e) = self.io_script(rest) {
                    eprintln!("{line}: {e}");
                }
                continue;
            }
            if matches!(
                verb,
                "vnew"
                    | "vopen"
                    | "vdup"
                    | "vdel"
                    | "vvg"
                    | "vprop"
                    | "vfilter"
                    | "vtpl"
                    | "vapply"
                    | "vsheet"
                    | "vsheetopen"
                    | "vplace"
                    | "vpdf"
            ) {
                if let Err(e) = self.view_script(verb, rest) {
                    eprintln!("{line}: {e}");
                }
                continue;
            }
            match line.strip_prefix("cmd ") {
                // コマンドはシェルの経路(ログ・下ペインの切替)を通す
                Some(rest) => {
                    let (id, a) = rest.split_once(' ').unwrap_or((rest, ""));
                    let args = if a.trim().is_empty() {
                        serde_json::Value::Null
                    } else {
                        serde_json::from_str(a).unwrap_or_default()
                    };
                    self.run_args(id, args);
                    if let Some(e) = self.app.last_error.take() {
                        eprintln!("{id}: {e}");
                    }
                }
                None => {
                    if let Err(e) = self.app.run_line(line) {
                        eprintln!("{line}: {e}");
                    }
                }
            }
        }
    }

    /// 毎フレーム呼ぶ。手順を進めて撮り、全部終わったら窓を閉じる
    pub fn drive(&mut self, ctx: &egui::Context) {
        let Some(mut s) = self.shots.take() else { return };
        ctx.request_repaint();
        let got = s.got.lock().expect("lock").take();
        if let Some(img) = got {
            let name = s.i.checked_sub(1).map_or("start".to_string(), |j| {
                s.steps[j].rsplit('/').next().unwrap_or("").replace([':', '/'], "-")
            });
            save(&s.dir.join(format!("{:02}-{name}.png", s.i)), &img);
            s.i += 1;
            s.asked = false;
            s.wait = 0;
        }
        if s.i > s.steps.len() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        } else if !s.asked {
            if s.wait == 0 && s.i > 0 {
                let step = s.steps[s.i - 1].clone();
                self.apply_step(ctx, &step);
            }
            s.wait += 1;
            if s.wait > 12 {
                let slot = s.got.clone();
                ctx.request_screenshot(move |img| *slot.lock().expect("lock") = Some(img));
                s.asked = true;
            }
        }
        self.shots = Some(s);
    }
}
