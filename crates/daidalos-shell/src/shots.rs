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
                self.bottom = if v == "python" {
                    crate::app::Bottom::Python
                } else {
                    crate::app::Bottom::Log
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
            "cmd" => self.run(v),
            _ => eprintln!("不明な手順: {step}"),
        }
    }

    /// 毎フレーム呼ぶ。手順を進めて撮り、全部終わったら窓を閉じる
    pub fn drive(&mut self, ctx: &egui::Context) {
        let Some(mut s) = self.shots.take() else { return };
        ctx.request_repaint();
        let got = s.got.lock().expect("lock").take();
        if let Some(img) = got {
            let name =
                s.i.checked_sub(1)
                    .map_or("start".to_string(), |j| s.steps[j].replace([':', '/'], "-"));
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
