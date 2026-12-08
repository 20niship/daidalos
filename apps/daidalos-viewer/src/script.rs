//! 操作スクリプト(書式は `apps/daidalos-viewer/scripts/m3.txt`)。窓と同じ [`Input`] を [`App::event`] に入れ、1 手ごとに 1 フレーム描く。

use std::path::{Path, PathBuf};

use daidalos_render::{Renderer, write_png};

use crate::{App, Button, Input};

/// 1 手
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    Input(Vec<Input>),
    /// 要素をクリック(名前、Shift、平面図で)
    ClickElement(String, bool, bool),
    /// `App::run_line` の 1 行
    Do(String),
    Shot(String),
    Rec(Option<String>),
    Wait(usize),
}

pub fn parse(text: &str) -> Result<Vec<Step>, String> {
    let mut out = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (cmd, rest) = line.split_once(' ').unwrap_or((line, ""));
        let rest = rest.trim();
        let nums: Vec<f64> = rest.split_whitespace().filter_map(|s| s.parse().ok()).collect();
        let err = || format!("{} 行目が読めません: {line}", n + 1);
        let step = match cmd {
            "key" => Step::Input(vec![Input::Key(rest.into())]),
            "click" | "shift_click" => {
                let &[x, y] = &nums[..] else { return Err(err()) };
                let shift = cmd == "shift_click";
                Step::Input(vec![
                    Input::Modifiers {
                        shift,
                        ctrl: false,
                        alt: false,
                    },
                    Input::Down(Button::Left, x, y),
                    Input::Up(Button::Left, x, y),
                    Input::Modifiers {
                        shift: false,
                        ctrl: false,
                        alt: false,
                    },
                ])
            }
            "click_el" => Step::ClickElement(rest.into(), false, false),
            "shift_click_el" => Step::ClickElement(rest.into(), true, false),
            "click_plan_el" => Step::ClickElement(rest.into(), false, true),
            "shift_click_plan_el" => Step::ClickElement(rest.into(), true, true),
            "drag" => {
                let mut it = rest.split_whitespace();
                let b = match it.next() {
                    Some("left") => Button::Left,
                    Some("middle") => Button::Middle,
                    Some("right") => Button::Right,
                    _ => return Err(err()),
                };
                let v: Vec<f64> = it.filter_map(|s| s.parse().ok()).collect();
                let (p0, p1, steps) = match v[..] {
                    [a, b, c, d] => ([a, b], [c, d], 10),
                    [a, b, c, d, s] => ([a, b], [c, d], s as usize),
                    _ => return Err(err()),
                };
                out.push(Step::Input(vec![Input::Down(b, p0[0], p0[1])]));
                for i in 1..=steps {
                    let t = i as f64 / steps as f64;
                    out.push(Step::Input(vec![Input::Move(
                        p0[0] + (p1[0] - p0[0]) * t,
                        p0[1] + (p1[1] - p0[1]) * t,
                    )]));
                }
                Step::Input(vec![Input::Up(b, p1[0], p1[1])])
            }
            "wheel" => {
                let &[x, y, s] = &nums[..] else { return Err(err()) };
                Step::Input(vec![Input::Wheel(x, y, s)])
            }
            "do" => Step::Do(rest.into()),
            "shot" => Step::Shot(rest.into()),
            "rec" => Step::Rec((rest != "off").then(|| rest.to_string())),
            "wait" => Step::Wait(nums.first().copied().unwrap_or(1.0) as usize),
            _ => return Err(err()),
        };
        out.push(step);
    }
    Ok(out)
}

/// スクリプトを進める。窓でも 1 手ずつ呼べるように状態を持つ
pub struct Runner {
    pub steps: Vec<Step>,
    pub next: usize,
    out: PathBuf,
    rec: Option<(PathBuf, usize)>,
    /// 窓で動かすとき: `wait N` を実時間の N フレームにする(撮影と録画以外はオフスクリーンに描かない)
    pub realtime: bool,
}

impl Runner {
    pub fn new(steps: Vec<Step>, out: &Path) -> Runner {
        Runner {
            steps,
            next: 0,
            out: out.into(),
            rec: None,
            realtime: false,
        }
    }

    pub fn done(&self) -> bool {
        self.next >= self.steps.len()
    }

    /// 1 手進めて、オフスクリーンに 1 フレーム描く(撮影・録画も)
    pub fn step(&mut self, app: &mut App, r: &mut Renderer) -> Result<(), String> {
        let Some(step) = self.steps.get(self.next).cloned() else {
            return Ok(());
        };
        self.next += 1;
        let mut frames = 1;
        let mut shot = None;
        match step {
            Step::Input(es) => es.into_iter().for_each(|e| app.event(e)),
            Step::ClickElement(name, shift, plan) => {
                let id = app.element(&name).ok_or(format!("要素 {name} がありません"))?;
                let p = app.screen_pos(id, plan).ok_or(format!("{name} は画面の外です"))?;
                for e in [
                    Input::Modifiers {
                        shift,
                        ctrl: false,
                        alt: false,
                    },
                    Input::Down(Button::Left, p[0], p[1]),
                    Input::Up(Button::Left, p[0], p[1]),
                    Input::Modifiers {
                        shift: false,
                        ctrl: false,
                        alt: false,
                    },
                ] {
                    app.event(e);
                }
            }
            Step::Do(l) => app.run_line(&l)?,
            Step::Shot(f) => shot = Some(f),
            Step::Rec(name) => {
                self.rec = name.map(|n| (self.out.join(n), 0));
                if let Some((d, _)) = &self.rec {
                    std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
                }
            }
            Step::Wait(n) if self.realtime => {
                if n > 1 {
                    self.next -= 1;
                    self.steps[self.next] = Step::Wait(n - 1);
                }
                frames = 0;
            }
            Step::Wait(n) => frames = n,
        }
        if self.realtime && shot.is_none() && self.rec.is_none() {
            frames = 0;
        }
        if frames > 0 {
            // 別スレッドの平面図ができてから撮る(窓では描画ループが拾う)
            app.settle_plan();
        }
        for _ in 0..frames {
            let (w, h) = app.size;
            let tex = r.offscreen(w, h);
            app.frame(r, &tex.create_view(&Default::default()));
            let save = |p: PathBuf| write_png(&p, w, h, &r.read_rgba(&tex)).map_err(|e| e.to_string());
            if let Some((d, i)) = &mut self.rec {
                save(d.join(format!("{i:04}.png")))?;
                *i += 1;
            }
            if let Some(f) = shot.take() {
                save(self.out.join(f))?;
            }
        }
        Ok(())
    }
}
