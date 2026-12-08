//! `daidalos-viewer [--big [N]] [--large N [--rooms R] [--floors F]] [--script FILE --out DIR [--headless]] [--size WxH] [--bench [N]] [--bench-large N [--rooms R] [--floors F]]`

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
    large: Option<usize>,
    script: Option<PathBuf>,
    out: PathBuf,
    headless: bool,
    size: (u32, u32),
    bench: Option<usize>,
    bench_large: Option<usize>,
    rooms: usize,
    floors: usize,
}

fn args() -> Args {
    let mut a = Args {
        big: None,
        large: None,
        script: None,
        out: PathBuf::from("docs/images/m3"),
        headless: false,
        size: (1600, 1000),
        bench: None,
        bench_large: None,
        rooms: 100,
        floors: 4,
    };
    let v: Vec<String> = std::env::args().skip(1).collect();
    let num = |i: usize| v.get(i + 1).and_then(|s| s.parse::<usize>().ok());
    for (i, s) in v.iter().enumerate() {
        match s.as_str() {
            "--large" => a.large = Some(num(i).unwrap_or(1_000_000)),
            "--big" => a.big = Some(num(i).unwrap_or(100_000)),
            "--bench" => a.bench = Some(num(i).unwrap_or(100_000)),
            "--bench-large" => a.bench_large = Some(num(i).unwrap_or(100_000)),
            "--rooms" => a.rooms = num(i).unwrap_or(a.rooms),
            "--floors" => a.floors = num(i).unwrap_or(a.floors),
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
    if let Some(n) = a.large {
        let doc = daidalos_viewer::large::large_factory(n, a.rooms, a.floors, 1);
        let (doc, dag, geom) = daidalos_viewer::domains::wire(doc);
        return App::new(&format!("大規模工場 {n} 要素"), doc, dag, geom, a.size);
    }
    match a.big {
        Some(n) => App::dummy(n, a.size),
        None => App::factory2(a.size),
    }
}

fn main() {
    let a = args();
    if let Some(n) = a.bench_large {
        bench_large(n, a.rooms, a.floors, a.size);
        return;
    }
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

/// プロセスの常駐メモリ(GB)。(現在, ピーク)
fn rss_gb() -> (f64, f64) {
    let t = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let f = |k: &str| {
        t.lines()
            .find_map(|l| l.strip_prefix(k))
            .and_then(|v| v.split_whitespace().next()?.parse::<f64>().ok())
            .unwrap_or(0.0)
            / 1048576.0
    };
    (f("VmRSS:"), f("VmHWM:"))
}

/// 大規模の合成工場(`large::large_factory`)の生成・導出・描画・平面図の時間を測って表示する
fn bench_large(n: usize, rooms: usize, floors: usize, size: (u32, u32)) {
    let t = Instant::now();
    let doc = daidalos_viewer::large::large_factory(n, rooms, floors, 1);
    println!("## N={n} rooms={rooms} floors={floors} {}x{}", size.0, size.1);
    println!(
        "要素数 {}、生成 {:.2} s、RSS {:.2} GB",
        doc.len(),
        t.elapsed().as_secs_f64(),
        rss_gb().0
    );
    let t = Instant::now();
    let (doc, dag, geom) = daidalos_viewer::domains::wire(doc);
    println!(
        "形状の導出(dag+Geom) {:.2} s、RSS {:.2} GB",
        t.elapsed().as_secs_f64(),
        rss_gb().0
    );
    let t = Instant::now();
    let scene = daidalos_render::Scene::build(&doc);
    println!(
        "Scene::build {:.2} s、items {}、メッシュ鍵 {}、ライブラリ {} 個(箱 LOD を含む)",
        t.elapsed().as_secs_f64(),
        scene.items.len(),
        scene.meshes.len(),
        geom.library.len()
    );
    let (mut bytes, mut tris) = (0usize, 0usize);
    for k in &scene.meshes {
        if let Some(m) = geom.library.get(*k) {
            bytes += m.positions.len() * 24 + m.triangles.len() * 12;
            tris += m.triangles.len();
        }
    }
    println!(
        "ライブラリの概算 {:.0} MB(詳細メッシュ {tris} 三角形)",
        bytes as f64 / 1e6
    );
    drop(scene);
    let t = Instant::now();
    let mut app = App::new("large", doc, dag, geom, size);
    println!(
        "App::new(Scene::build を含む) {:.2} s、RSS {:.2} GB",
        t.elapsed().as_secs_f64(),
        rss_gb().0
    );
    app.overlay = false;
    // 2D 平面図: 階ごと。従来(索引なし・全体)、索引つき全体、窓(40 m 角)だけ、と設備図(MEP)の重ね描き
    let g = (rooms as f64).sqrt().ceil() as usize;
    let c = (g / 2) as f64 * 16.0 + 7.0;
    let win = [[c - 20.0, c - 20.0], [c + 20.0, c + 20.0]];
    let mut ix = None;
    let t = Instant::now();
    daidalos_view::plan::PlanIndex::refresh(&app.doc, &mut ix);
    println!("平面図の索引 {:.2} s(文書が変わるまで 1 回)", t.elapsed().as_secs_f64());
    let ms = |t: Instant| t.elapsed().as_secs_f64() * 1e3;
    for z in (0..floors).map(|f| f as f64 * 5.0) {
        let t = Instant::now();
        let d = daidalos_view::plan::plan(&app.doc, &app.geom, &app.view, z, 100.0);
        let (t_old, n_old) = (ms(t), d.items.len());
        let level = daidalos_view::plan::level_at(&app.doc, z);
        let mut one = |clip: Option<[[f64; 2]; 2]>| {
            let t = Instant::now();
            let ix = daidalos_view::plan::PlanIndex::refresh(&app.doc, &mut ix);
            let opts = daidalos_view::plan::PlanOpts {
                index: Some(ix),
                clip,
                ..Default::default()
            };
            let d = daidalos_view::plan::plan_with(&app.doc, &app.geom, &app.view, z, 100.0, &opts);
            let t_plan = ms(t);
            let t = Instant::now();
            let ids = daidalos_mep::plan_ids(ix, level, clip);
            let sc = daidalos_mep::PlanScope {
                ids: &ids,
                clip,
                ppm: 0.0,
            };
            let m = daidalos_mep::plan_items_in(&app.doc, 100.0, &app.view, level, Some(&sc));
            (t_plan, ms(t), d.items.len(), m.len())
        };
        let (whole, part) = (one(None), one(Some(win)));
        println!(
            "平面図 z={z} m: 従来(索引なし・全体) {t_old:.0} ms({n_old} 図形) / 索引つき全体 {:.0} ms + 設備図 {:.0} ms({} + {} 図形) / 窓 40 m 角 {:.0} ms + 設備図 {:.0} ms({} + {} 図形)",
            whole.0, whole.1, whole.2, whole.3, part.0, part.1, part.2, part.3
        );
        // 従来の設備図は全系統を解析する(O(n²) 級)ので、小さいモデルか BENCH_OLD_MEP のときだけ測る
        if app.doc.len() <= 20_000 || std::env::var_os("BENCH_OLD_MEP").is_some() {
            let t = Instant::now();
            let m = daidalos_mep::plan_items_for(&app.doc, 100.0, &app.view, level);
            println!(
                "  設備図(従来の plan_items_for・全系統の解析) {:.0} ms({} 図形)",
                ms(t),
                m.len()
            );
        }
    }
    // アプリ経由(設備ワークスペース、平面図のみの画面): 全体の図と、20 m 幅まで拡大して止まったときの窓つきの図の作り直し
    {
        app.workspace = "mep".into();
        app.layout = daidalos_viewer::Layout::Plan;
        let id = app.scene.items.first().map(|i| i.id).expect("要素");
        for z in (0..floors).map(|f| f as f64 * 5.0) {
            app.plan_level = z;
            app.plan = None;
            app.sheet = None;
            let t = Instant::now();
            app.screen_pos(id, true);
            let (whole, n) = (ms(t), app.plan.as_ref().map_or(0, |d| d.items.len()));
            let r = app.rects().1.expect("平面図");
            let s = r.w as f64 / 20.0;
            app.sheet = Some(daidalos_render::Xform2 {
                origin: [
                    r.x as f64 + r.w as f64 / 2.0 - c * s,
                    r.y as f64 + r.h as f64 / 2.0 + c * s,
                ],
                scale: s,
                flip_y: true,
            });
            app.screen_pos(id, true); // 動いている間は作らない
            let t = Instant::now();
            app.screen_pos(id, true);
            let (win, m) = (ms(t), app.plan.as_ref().map_or(0, |d| d.items.len()));
            println!(
                "  アプリ経由 z={z} m: 全体の図 {whole:.0} ms({n} 図形) / 20 m 幅に拡大して止まったあとの窓つきの図 {win:.0} ms({m} 図形)"
            );
        }
    }
    let gpu = Gpu::headless().unwrap_or_else(|e| panic!("{e}"));
    let info = gpu.adapter.get_info();
    println!("GPU: {} ({:?})", info.name, info.backend);
    let mut r = Renderer::new(&gpu, wgpu::TextureFormat::Rgba8UnormSrgb);
    // 3D の描画を測る(上の平面図の測定で Plan のままになっているので戻す)
    app.layout = daidalos_viewer::Layout::ThreeD;
    app.sheet = None;
    app.plan = None;
    // BENCH_NO_CULL=1: GPU 側のカリングを切って CPU の経路で測る(比較用)
    if std::env::var_os("BENCH_NO_CULL").is_some() {
        r.cull_threshold = usize::MAX;
    }
    let tex = r.offscreen(size.0, size.1);
    let view = tex.create_view(&Default::default());
    let aspect = size.0 as f64 / size.1 as f64;
    let b = app.scene.bounds;
    println!("範囲 {:?} - {:?}", b.min, b.max);
    let mut bad: std::collections::BTreeMap<String, usize> = Default::default();
    for it in &app.scene.items {
        if !it.bounds.min.iter().chain(&it.bounds.max).all(|v| v.is_finite()) {
            let k = app.doc.get::<daidalos_core::components::Kind>(it.id);
            *bad.entry(format!("{k:?}")).or_default() += 1;
        }
    }
    println!("範囲が有限でない要素: {bad:?}");
    let room_c = [(g / 2) as f64 * 16.0 + 7.0, (g / 2) as f64 * 16.0 + 7.0, 5.0 + 2.0];
    let hide = "排水配管".to_string();
    for (label, close, orbit, hidden) in [
        ("全体", false, false, false),
        ("部屋の中", true, false, false),
        ("オービット(全体)", false, true, false),
        ("カテゴリ非表示(全体)", false, false, true),
    ] {
        app.view.camera.preset(daidalos_view::Preset::Iso);
        app.view.camera.fit(&b, aspect);
        if close {
            let c = &mut app.view.camera;
            c.target = room_c;
            c.distance = 9.0;
            c.pitch = 0.5;
        }
        app.view.hidden_categories.clear();
        if hidden {
            app.view.hidden_categories.insert(hide.clone());
        }
        // 視点・フィルタを変えた直後の 1 フレーム(GPU 常駐データ・可視表の作り直しを含む)
        app.frame(&mut r, &view);
        let first = app.frame_ms;
        for _ in 0..2 {
            app.frame(&mut r, &view);
        }
        let mut ms = Vec::new();
        let mut stage = [0.0f64; 4];
        for _ in 0..90 {
            if orbit {
                app.view.camera.orbit(8.0, 0.0);
            }
            app.frame(&mut r, &view);
            ms.push(app.frame_ms);
            let s = r.stats;
            for (a, v) in stage.iter_mut().zip([s.prepare_ms, s.upload_ms, s.encode_ms, s.gpu_ms]) {
                *a += v / 90.0;
            }
        }
        ms.sort_by(f64::total_cmp);
        let avg = ms.iter().sum::<f64>() / ms.len() as f64;
        let s = r.stats;
        println!(
            "{label}: 平均 {avg:.2} ms({:.1} fps)、中央値 {:.2} ms、95% {:.2} ms、描画 {} / 箱 {} / カリング {}、ドローコール {}、三角形 {}",
            1000.0 / avg,
            ms[ms.len() / 2],
            ms[ms.len() * 95 / 100],
            s.drawn,
            s.boxed,
            s.culled,
            s.draw_calls,
            s.triangles
        );
        println!(
            "  変更直後の 1 フレーム {first:.1} ms / 段(平均 ms): prepare {:.2}、upload {:.2}、encode {:.2}、gpu 待ち {:.2}",
            stage[0], stage[1], stage[2], stage[3]
        );
    }
    let (now, peak) = rss_gb();
    println!("RSS {now:.2} GB(ピーク {peak:.2} GB)");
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
