//! `daidalos-viewer [--big [N]] [--script FILE --out DIR [--headless]] [--size WxH] [--bench [N]]`

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use daidalos_render::{Gpu, Renderer};
use daidalos_viewer::script::{Runner, parse};
use daidalos_viewer::{App, Button, Input};
use winit::application::ApplicationHandler;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{Window, WindowId};

struct Args {
    big: Option<usize>,
    script: Option<PathBuf>,
    out: PathBuf,
    headless: bool,
    size: (u32, u32),
    bench: Option<usize>,
}

fn args() -> Args {
    let mut a = Args {
        big: None,
        script: None,
        out: PathBuf::from("docs/images/m3"),
        headless: false,
        size: (1600, 1000),
        bench: None,
    };
    let v: Vec<String> = std::env::args().skip(1).collect();
    let num = |i: usize| v.get(i + 1).and_then(|s| s.parse::<usize>().ok());
    for (i, s) in v.iter().enumerate() {
        match s.as_str() {
            "--big" => a.big = Some(num(i).unwrap_or(100_000)),
            "--bench" => a.bench = Some(num(i).unwrap_or(100_000)),
            "--script" => a.script = v.get(i + 1).map(PathBuf::from),
            "--out" => a.out = v.get(i + 1).map(PathBuf::from).unwrap_or(a.out),
            "--headless" => a.headless = true,
            "--size" => {
                if let Some((w, h)) = v.get(i + 1).and_then(|s| s.split_once('x')) {
                    a.size = (w.parse().unwrap_or(1600), h.parse().unwrap_or(1000));
                }
            }
            _ => {}
        }
    }
    a
}

fn open(a: &Args) -> App {
    match a.big {
        Some(n) => App::dummy(n, a.size),
        None => App::factory2(a.size),
    }
}

fn main() {
    let a = args();
    if let Some(n) = a.bench {
        bench(n, a.size);
        return;
    }
    let runner = a.script.as_ref().map(|p| {
        let text = std::fs::read_to_string(p).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
        std::fs::create_dir_all(&a.out).expect("出力先を作れる");
        Runner::new(parse(&text).unwrap_or_else(|e| panic!("{e}")), &a.out)
    });
    if a.headless {
        let Some(mut runner) = runner else {
            eprintln!("--headless には --script が要ります");
            std::process::exit(2);
        };
        let gpu = Gpu::headless().unwrap_or_else(|e| panic!("{e}"));
        let mut r = Renderer::new(&gpu, wgpu::TextureFormat::Rgba8UnormSrgb);
        let mut app = open(&a);
        while !runner.done() {
            runner.step(&mut app, &mut r).unwrap_or_else(|e| panic!("{e}"));
        }
        return;
    }
    let runner = runner.map(|mut r| {
        r.realtime = true;
        r
    });
    let ev = EventLoop::new().expect("イベントループ");
    let mut w = Win {
        args: a,
        runner,
        state: None,
    };
    ev.run_app(&mut w).expect("ウィンドウ");
}

/// ダミー工場を 1 周オービットして、フレーム時間を測る(GPU の完了まで)
fn bench(n: usize, size: (u32, u32)) {
    let t = Instant::now();
    let mut app = App::dummy(n, size);
    let load = t.elapsed();
    app.overlay = false;
    let gpu = Gpu::headless().unwrap_or_else(|e| panic!("{e}"));
    let info = gpu.adapter.get_info();
    println!("GPU: {} ({:?})", info.name, info.backend);
    let mut r = Renderer::new(&gpu, wgpu::TextureFormat::Rgba8UnormSrgb);
    let tex = r.offscreen(size.0, size.1);
    let view = tex.create_view(&Default::default());
    for (label, wheel) in [("全体", 0.0), ("寄り", 6.0)] {
        app.event(Input::Key("9".into()));
        app.event(Input::Wheel(800.0, 500.0, wheel));
        for _ in 0..10 {
            app.frame(&mut r, &view);
        }
        let mut ms = Vec::new();
        for _ in 0..360 {
            app.event(Input::Down(Button::Left, 800.0, 500.0));
            app.event(Input::Move(805.0, 500.0));
            app.event(Input::Up(Button::Left, 805.0, 500.0));
            app.frame(&mut r, &view);
            ms.push(app.frame_ms);
        }
        ms.sort_by(f64::total_cmp);
        let avg = ms.iter().sum::<f64>() / ms.len() as f64;
        let s = r.stats;
        println!(
            "{n} 要素 {}x{} {label}: 生成 {:.2} s、平均 {avg:.2} ms({:.0} fps)、中央値 {:.2} ms、95% {:.2} ms、描画 {} / うち箱 {} / カリング {}、ドローコール {}、三角形 {}",
            size.0,
            size.1,
            load.as_secs_f64(),
            1000.0 / avg,
            ms[ms.len() / 2],
            ms[ms.len() * 95 / 100],
            s.drawn,
            s.boxed,
            s.culled,
            s.draw_calls,
            s.triangles
        );
    }
}

struct State {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    r: Renderer,
    app: App,
    cursor: [f64; 2],
}

struct Win {
    args: Args,
    runner: Option<Runner>,
    state: Option<State>,
}

fn key_name(k: KeyCode) -> Option<String> {
    let s = format!("{k:?}");
    if let Some(c) = s.strip_prefix("Key").or_else(|| s.strip_prefix("Digit")) {
        return Some(c.into());
    }
    (k == KeyCode::Escape).then(|| "Esc".into())
}

impl ApplicationHandler for Win {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.state.is_some() {
            return;
        }
        let (w, h) = self.args.size;
        let window = Arc::new(
            el.create_window(
                Window::default_attributes()
                    .with_title("Daidalos ビューア")
                    .with_inner_size(winit::dpi::PhysicalSize::new(w, h)),
            )
            .expect("ウィンドウを作れる"),
        );
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let surface = instance.create_surface(window.clone()).expect("サーフェス");
        let gpu = Gpu::new(instance, Some(&surface)).unwrap_or_else(|e| panic!("{e}"));
        let size = window.inner_size();
        let mut config = surface
            .get_default_config(&gpu.adapter, size.width.max(1), size.height.max(1))
            .expect("サーフェスに描ける");
        config.format = config.format.add_srgb_suffix();
        if self.runner.is_some() {
            // スクリプトは垂直同期に縛られないようにして、下で 60 fps 相当に間引く(画面が消灯中だと同期待ちで止まるため)
            config.present_mode = wgpu::PresentMode::AutoNoVsync;
        }
        let format = config.format;
        surface.configure(&gpu.device, &config);
        // 窓とスクリプトの撮影(オフスクリーン)は同じレンダラ。撮影用は sRGB の RGBA で読み出す
        let r = Renderer::new(&gpu, format);
        let mut app = open(&self.args);
        app.event(Input::Resize(config.width, config.height));
        window.request_redraw();
        self.state = Some(State {
            window,
            surface,
            config,
            r,
            app,
            cursor: [0.0; 2],
        });
    }

    // 連続して描く(fps の表示とスクリプトの進行のため)
    fn about_to_wait(&mut self, _: &ActiveEventLoop) {
        if let Some(s) = &self.state {
            s.window.request_redraw();
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, e: WindowEvent) {
        let Some(s) = &mut self.state else { return };
        let input = match e {
            WindowEvent::CloseRequested => {
                el.exit();
                return;
            }
            WindowEvent::Resized(p) => {
                s.config.width = p.width.max(1);
                s.config.height = p.height.max(1);
                s.surface.configure(&s.r.device, &s.config);
                Some(Input::Resize(s.config.width, s.config.height))
            }
            WindowEvent::ModifiersChanged(m) => Some(Input::Modifiers {
                shift: m.state().shift_key(),
                ctrl: m.state().control_key(),
                alt: m.state().alt_key(),
            }),
            WindowEvent::CursorMoved { position, .. } => {
                s.cursor = [position.x, position.y];
                Some(Input::Move(position.x, position.y))
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let b = match button {
                    MouseButton::Left => Button::Left,
                    MouseButton::Middle => Button::Middle,
                    MouseButton::Right => Button::Right,
                    _ => return,
                };
                let [x, y] = s.cursor;
                Some(match state {
                    ElementState::Pressed => Input::Down(b, x, y),
                    ElementState::Released => Input::Up(b, x, y),
                })
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let d = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y as f64,
                    MouseScrollDelta::PixelDelta(p) => p.y / 40.0,
                };
                Some(Input::Wheel(s.cursor[0], s.cursor[1], d))
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                let PhysicalKey::Code(code) = event.physical_key else {
                    return;
                };
                key_name(code).map(|k| {
                    let (shift, ctrl) = s.app.modifiers();
                    let mut name = String::new();
                    if ctrl {
                        name += "Ctrl ";
                    }
                    if shift {
                        name += "Shift ";
                    }
                    Input::Key(name + &k)
                })
            }
            WindowEvent::RedrawRequested => {
                if let Some(run) = &mut self.runner {
                    if run.done() {
                        el.exit();
                        return;
                    }
                    run.step(&mut s.app, &mut s.r).unwrap_or_else(|e| panic!("{e}"));
                    std::thread::sleep(std::time::Duration::from_millis(16));
                }
                match s.surface.get_current_texture() {
                    wgpu::CurrentSurfaceTexture::Success(t) | wgpu::CurrentSurfaceTexture::Suboptimal(t) => {
                        s.app.frame(&mut s.r, &t.texture.create_view(&Default::default()));
                        s.window.pre_present_notify();
                        s.r.queue.present(t);
                    }
                    _ => s.surface.configure(&s.r.device, &s.config),
                }
                s.window.request_redraw();
                return;
            }
            _ => None,
        };
        if let Some(i) = input {
            s.app.event(i);
        }
    }
}
