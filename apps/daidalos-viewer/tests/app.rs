//! 画面の操作をスクリプトで流すテスト(窓と同じ入力処理)。GPU がなければ飛ばす。

use daidalos_core::components::Name;
use daidalos_render::{Gpu, Renderer};
use daidalos_testkit::Section;
use daidalos_viewer::App;
use daidalos_viewer::script::{Runner, parse};

const SIZE: (u32, u32) = (800, 500);

fn setup() -> Option<(Renderer, App)> {
    let gpu = Gpu::headless()
        .inspect_err(|e| eprintln!("GPU がないので飛ばす: {e}"))
        .ok()?;
    let r = Renderer::new(&gpu, wgpu::TextureFormat::Rgba8UnormSrgb);
    let mut app = App::factory2(SIZE);
    // 重ね表示は fps と状態の文字が変わるので消して比べる
    app.overlay = false;
    Some((r, app))
}

fn run(app: &mut App, r: &mut Renderer, text: &str) {
    let mut run = Runner::new(parse(text).unwrap(), &std::env::temp_dir());
    while !run.done() {
        run.step(app, r).unwrap();
    }
}

fn image(app: &mut App, r: &mut Renderer) -> Vec<u8> {
    let tex = r.offscreen(SIZE.0, SIZE.1);
    app.frame(r, &tex.create_view(&Default::default()));
    r.read_rgba(&tex)
}

fn differing(a: &[u8], b: &[u8]) -> usize {
    a.chunks(4).zip(b.chunks(4)).filter(|(p, q)| p != q).count()
}

fn name(app: &App, i: usize) -> String {
    app.doc.get::<Name>(app.view.selection[i]).unwrap().0.clone()
}

#[test]
fn edit_then_undo_restores_image() {
    let Some((mut r, mut app)) = setup() else { return };
    run(&mut app, &mut r, "click_el 大梁 YC 4-5\nkey Z\nwheel 400 250 -1");
    assert_eq!(name(&app, 0), "大梁 YC 4-5");
    let before = image(&mut app, &mut r);
    run(&mut app, &mut r, "key E\nkey E\nkey E");
    let beam = app.view.selection[0];
    assert_eq!(app.doc.get::<Section>(beam).unwrap().0, "H-350×175");
    let edited = image(&mut app, &mut r);
    assert!(differing(&before, &edited) > 100, "断面を変えると見た目が変わる");
    run(&mut app, &mut r, "key Ctrl Z\nkey Ctrl Z\nkey Ctrl Z");
    assert_eq!(app.doc.get_inherited::<Section>(beam).unwrap().0, "H-500×200");
    let undone = image(&mut app, &mut r);
    assert_eq!(differing(&before, &undone), 0, "Undo で描画が元に戻る");
    // モデルを作った Tx までは戻さない
    run(&mut app, &mut r, "key Ctrl Z");
    assert_eq!(differing(&before, &image(&mut app, &mut r)), 0);
    run(&mut app, &mut r, "key Ctrl Y\nkey Ctrl Y\nkey Ctrl Y");
    assert_eq!(differing(&edited, &image(&mut app, &mut r)), 0, "Redo で編集後に戻る");
}

#[test]
fn selection_syncs_between_plan_and_3d() {
    let Some((mut r, mut app)) = setup() else { return };
    // 分割表示(P を 2 回)で、平面図の柱をクリック
    run(&mut app, &mut r, "key P\nkey P\nclick_plan_el 柱 X3-YB");
    assert_eq!(app.view.selection.len(), 1);
    assert_eq!(name(&app, 0), "柱 X3-YB");
    // 3D(上から)で設備をクリックすると、平面図の同じ設備が選択色になる
    run(&mut app, &mut r, "key 6\nclick_el NC旋盤 #1");
    assert_eq!(name(&app, 0), "NC旋盤 #1");
    let id = app.view.selection[0];
    let p = app.screen_pos(id, true).unwrap();
    // ギズモの中央の四角が選択の色を隠すので、色の確認では出さない
    app.gz.on = false;
    let img = image(&mut app, &mut r);
    let px = &img[((p[1] as u32 * SIZE.0 + p[0] as u32) * 4) as usize..][..4];
    // 選択色 #f0a040
    assert!(px[0] > 200 && (120..200).contains(&px[1]) && px[2] < 110, "{px:?}");
    // Shift で追加、Esc で解除
    run(&mut app, &mut r, "shift_click_plan_el 柱 X3-YB");
    assert_eq!(app.view.selection.len(), 2);
    run(&mut app, &mut r, "key Esc");
    assert!(app.view.selection.is_empty());
}

#[test]
fn section_box_and_isolate_keys() {
    let Some((mut r, mut app)) = setup() else { return };
    let full = image(&mut app, &mut r);
    run(&mut app, &mut r, "key S");
    assert!(app.view.section.is_some());
    assert!(differing(&full, &image(&mut app, &mut r)) > 1000);
    run(&mut app, &mut r, "key S\nkey I");
    // 選択がないので core.isolate の when で止まる
    assert!(app.view.isolated.is_none());
    assert!(app.status.contains("使えません"), "{}", app.status);
    run(&mut app, &mut r, "click_el 大梁 YC 4-5\nkey I");
    assert_eq!(app.view.isolated.as_ref().map(|s| s.len()), Some(1));
}
