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
