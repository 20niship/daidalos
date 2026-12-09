//! GPU が要るテスト。アダプタがなければ(CI など)飛ばす。

use std::collections::HashSet;

use daidalos_core::ElementId;
use daidalos_core::components::Name;
use daidalos_render::{Frame, Gpu, Rect, Renderer, Scene};
use daidalos_view::ViewState;

const W: u32 = 800;
const H: u32 = 500;

fn gpu() -> Option<Gpu> {
    Gpu::headless()
        .inspect_err(|e| eprintln!("GPU がないので飛ばす: {e}"))
        .ok()
}

fn id_of(doc: &daidalos_core::Document, name: &str) -> ElementId {
    doc.query::<(&ElementId, &Name)>()
        .iter()
        .find(|(_, n)| n.0 == name)
        .map(|(i, _)| *i)
        .unwrap()
}

#[test]
fn pick_and_section_box() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(&gpu, wgpu::TextureFormat::Rgba8UnormSrgb);
    let (doc, _, geom) = daidalos_testkit::factory2_with_geometry(None);
    let scene = Scene::build(&doc);
    let mut view = ViewState::default();
    view.camera.fit(&scene.bounds, W as f64 / H as f64);
    let rect = Rect {
        x: 0.0,
        y: 0.0,
        w: W as f32,
        h: H as f32,
    };

    // 梁の中点を画面に写してピッキング
    let beam = id_of(&doc, "大梁 YC 4-5");
    let g = doc.get::<daidalos_geom::Geometry>(beam).unwrap();
    let c = g.bounds.center();
    let p = view.camera.project(c, W as f64, H as f64).unwrap();
    let f = Frame {
        scene: &scene,
        library: &geom.library,
        view: &view,
        view3d: Some(rect),
        sheet: None,
        sheet2: None,
        overlay: None,
    };
    assert_eq!(r.pick(&f, (W, H), p[0] as u32, p[1] as u32), Some(beam));
    let all: HashSet<u32> = r.id_buffer(&f, (W, H)).into_iter().collect();

    // 断面ボックスで上側をはがすと、屋根の梁は 1 本も描かれない
    view.toggle_section(&scene.bounds);
    let f = Frame {
        scene: &scene,
        library: &geom.library,
        view: &view,
        view3d: Some(rect),
        sheet: None,
        sheet2: None,
        overlay: None,
    };
    let cut: HashSet<u32> = r.id_buffer(&f, (W, H)).into_iter().collect();
    let beams: HashSet<u32> = scene
        .items
        .iter()
        .enumerate()
        .filter(|(_, it)| {
            doc.get::<daidalos_core::components::Kind>(it.id) == Some(&daidalos_core::components::Kind::Beam)
        })
        .map(|(i, _)| i as u32 + 1)
        .collect();
    assert!(all.intersection(&beams).count() > 20);
    assert_eq!(cut.intersection(&beams).count(), 0);
    assert!(cut.len() > 10, "柱・壁・設備は残る");
    assert_eq!(
        r.pick(&f, (W, H), p[0] as u32, p[1] as u32).filter(|i| *i == beam),
        None
    );
}

/// GPU 側のカリング(常駐データ + compute + 間接描画)が、CPU の経路と同じ要素を描く
#[test]
fn gpu_culling_draws_same_ids() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(&gpu, wgpu::TextureFormat::Rgba8UnormSrgb);
    let (doc, _, geom) = daidalos_testkit::factory2_with_geometry(None);
    let scene = Scene::build(&doc);
    let rect = Rect {
        x: 0.0,
        y: 0.0,
        w: W as f32,
        h: H as f32,
    };
    let mut view = ViewState::default();
    view.camera.fit(&scene.bounds, W as f64 / H as f64);
    let run = |r: &mut Renderer, view: &ViewState| {
        let f = Frame {
            scene: &scene,
            library: &geom.library,
            view,
            view3d: Some(rect),
            sheet: None,
            sheet2: None,
            overlay: None,
        };
        r.cull_threshold = usize::MAX;
        let plain = r.id_buffer(&f, (W, H));
        r.cull_threshold = 0;
        let culled = r.id_buffer(&f, (W, H));
        (plain, culled)
    };
    let set = |v: &[u32]| v.iter().copied().collect::<HashSet<u32>>();
    let check = |r: &mut Renderer, view: &ViewState, what: &str| {
        let (plain, culled) = run(r, view);
        if !r.culling() {
            eprintln!("GPU 側のカリングが使えないので飛ばす");
            return;
        }
        assert!(set(&plain).len() > 10, "{what}: 描かれている");
        assert_eq!(set(&plain), set(&culled), "{what}");
        // 画素もほぼ一致(同じ深さの面の勝ち負けだけがぶれうる)
        let diff = plain.iter().zip(&culled).filter(|(a, b)| a != b).count();
        assert!(diff * 100 < plain.len(), "{what}: 画素の違い {diff}");
    };
    check(&mut r, &view, "全体");
    // 同じシーン・同じフィルタで続けて描いても常駐データを使い回す(結果は変わらない)
    check(&mut r, &view, "2 回目");
    view.camera.orbit(40.0, -10.0);
    view.camera.zoom(3.0);
    check(&mut r, &view, "寄った視点");
    view.camera.fit(&scene.bounds, W as f64 / H as f64);
    view.hidden_categories.insert(scene.categories[0].clone());
    check(&mut r, &view, "カテゴリ非表示");
    view.hidden_categories.clear();
    view.hidden.insert(scene.items[3].id);
    view.hidden.insert(scene.items[7].id);
    check(&mut r, &view, "要素の一時非表示");
    view.hidden.clear();
    view.selection = vec![scene.items[5].id, scene.items[20].id];
    check(&mut r, &view, "選択");
    view.isolated = Some(view.selection.iter().copied().collect());
    let (plain, culled) = run(&mut r, &view);
    if r.culling() {
        assert_eq!(set(&plain), set(&culled), "アイソレート");
        assert!(set(&culled).len() <= 3);
    }
    view.isolated = None;
    view.toggle_section(&scene.bounds);
    check(&mut r, &view, "断面ボックス");
}

/// 実時間のシャドウマップ: 影をつけると、日向のままの絵より暗い画素が出る(地面に建物の影が落ちる)
#[test]
fn shadow_map_darkens_ground() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(&gpu, wgpu::TextureFormat::Rgba8UnormSrgb);
    let (doc, _, geom) = daidalos_testkit::factory2_with_geometry(None);
    let scene = Scene::build(&doc);
    let mut view = ViewState::default();
    view.camera.fit(&scene.bounds, W as f64 / H as f64);
    let rect = Rect {
        x: 0.0,
        y: 0.0,
        w: W as f32,
        h: H as f32,
    };
    let mut shot = |shadow: bool| {
        view.sun = Some(daidalos_view::SunView {
            dir: [0.5, 0.3, 0.6],
            shadow,
            ..Default::default()
        });
        let f = Frame {
            scene: &scene,
            library: &geom.library,
            view: &view,
            view3d: Some(rect),
            sheet: None,
            sheet2: None,
            overlay: None,
        };
        let tex = r.offscreen(W, H);
        r.render(&tex.create_view(&Default::default()), (W, H), &f);
        r.read_rgba(&tex)
    };
    let (off, on) = (shot(false), shot(true));
    if let Some(d) = std::env::var_os("DAIDALOS_TEST_SHOTS") {
        let d = std::path::Path::new(&d);
        daidalos_render::write_png(&d.join("shadow_on.png"), W, H, &on).unwrap();
        daidalos_render::write_png(&d.join("shadow_off.png"), W, H, &off).unwrap();
    }
    let darker = off
        .chunks(4)
        .zip(on.chunks(4))
        .filter(|(a, b)| (a[0] as i32 - b[0] as i32) > 25)
        .count();
    assert!(darker > 500, "影の画素が少ない: {darker}");
}
