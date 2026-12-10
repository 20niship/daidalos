//! ギズモ(3D・平面図)のドラッグがコマンドになり、Undo 1 回で戻ること。ハンドラの解決・ドライラン・Tab 切替・連鎖選択。

use daidalos_core::ElementId;
use daidalos_viewer::{App, Layout};
use serde_json::json;

fn app_with_wall() -> (App, ElementId) {
    let mut a = App::dummy(0, (900, 700));
    a.run_line("new arch").unwrap();
    a.run_line(r#"cmd arch.wall {"x0":0,"y0":0,"x1":4,"y1":0,"snap":false}"#)
        .unwrap();
    let id = daidalos_arch::walls(&a.doc).last().unwrap().0;
    a.view.selection = vec![id];
    a.scene = daidalos_render::Scene::build(&a.doc);
    a.run_line("cam 2 0 1 -60 30 12").unwrap();
    (a, id)
}

fn wall(a: &App, id: ElementId) -> ([f64; 2], [f64; 2]) {
    let w = a.doc.get::<daidalos_arch::WallDef>(id).unwrap();
    (w.start, w.end)
}

#[test]
fn 三次元の軸ドラッグで壁が動き_undo_は_1_回() {
    let (mut a, id) = app_with_wall();
    a.set_layout(Layout::ThreeD);
    let n0 = a.doc.undo_len();
    a.run_line("gz 3 x 2 0 0").unwrap();
    let (s, e) = wall(&a, id);
    assert!(
        (s[0] - 2.0).abs() < 0.3 && s[1].abs() < 1e-6,
        "{s:?} {e:?} {}",
        a.status
    );
    assert!((e[0] - s[0] - 4.0).abs() < 1e-9);
    assert_eq!(a.doc.undo_len() - n0, 1, "Undo は 1 回");
    a.command("core.undo");
    assert_eq!(wall(&a, id).0, [0.0, 0.0]);
}

#[test]
fn 平面ドラッグは_xy_だけ動かす() {
    let (mut a, id) = app_with_wall();
    a.set_layout(Layout::ThreeD);
    a.run_line("gz 3 xy 1 2 0").unwrap();
    let s = wall(&a, id).0;
    assert!(s[0].abs() > 0.3 && s[1].abs() > 0.3, "{s:?}");
    let z = a.doc.get::<daidalos_arch::WallDef>(id).unwrap().base;
    assert!(z.abs() < 1e-9 || z == 0.0);
}

#[test]
fn z_まわりの回転リングで壁が回る() {
    let (mut a, id) = app_with_wall();
    a.set_layout(Layout::ThreeD);
    a.run_line("gz mode rotate").unwrap();
    a.run_line("cam 2 0 1 -90 80 12").unwrap();
    a.run_line("gz 3 rz 90").unwrap();
    let (s, e) = wall(&a, id);
    // 壁は中心 (2, 0) まわりに回る。90° で x 方向 → y 方向
    assert!(
        (e[0] - s[0]).abs() < 0.2 && ((e[1] - s[1]).abs() - 4.0).abs() < 0.2,
        "{s:?} {e:?}"
    );
}

#[test]
fn esc_で取り消すと何も変わらない() {
    let (mut a, id) = app_with_wall();
    a.set_layout(Layout::ThreeD);
    a.run_line("gz 3 x 2 0 0 hold").unwrap();
    assert!(a.gz.dragging());
    a.run_line("key Esc").unwrap();
    a.run_line("gz up").unwrap();
    assert_eq!(wall(&a, id).0, [0.0, 0.0]);
    assert!(!a.gz.dragging());
}

#[test]
fn 数値入力で距離を決めて確定する() {
    let (mut a, id) = app_with_wall();
    a.set_layout(Layout::ThreeD);
    a.run_line("gz 3 x 0.5 0 0 hold").unwrap();
    for k in ["Tab", "3", ".", "5", "Enter"] {
        a.run_line(&format!("key {k}")).unwrap();
    }
    let s = wall(&a, id).0;
    assert!((s[0] - 3.5).abs() < 1e-6, "{s:?}");
}

#[test]
fn ctrl_で増分スナップ() {
    let (mut a, id) = app_with_wall();
    a.set_layout(Layout::ThreeD);
    a.run_line("gz ctrl on").unwrap();
    a.run_line("gz 3 x 1.234 0 0").unwrap();
    let s = wall(&a, id).0;
    assert!(
        ((s[0] * 10.0).round() / 10.0 - s[0]).abs() < 1e-6 && s[0] > 0.5,
        "{s:?}"
    );
}

#[test]
fn 平面図のギズモで移動と回転() {
    let (mut a, id) = app_with_wall();
    a.set_layout(Layout::Plan);
    a.run_line("whover 0 0").unwrap();
    a.run_line("gz 2 y 0 1.5 0").unwrap();
    let s = wall(&a, id).0;
    assert!(s[0].abs() < 1e-6 && (s[1] - 1.5).abs() < 0.1, "{s:?}");
    a.run_line("gz 2 free 1 0 0").unwrap();
    assert!((wall(&a, id).0[0] - 1.0).abs() < 0.1);
    a.run_line("gz 2 rz 90").unwrap();
    let (s, e) = wall(&a, id);
    assert!((e[0] - s[0]).abs() < 0.1, "{s:?} {e:?}");
}

#[test]
fn 移動ハンドラの宣言は種類で解決され_未宣言は既定() {
    let (a, _) = app_with_wall();
    // 壁には宣言がないので core.move
    let hs = a.host().move_handlers();
    assert!(hs.iter().any(|h| h.r#move == "mech.move"), "機械の部品の宣言");
    assert!(hs.iter().all(|h| !h.kind.contains(&"Wall".to_string())));
}

#[test]
fn 重なった候補を_tab_で切り替える() {
    let mut a = App::dummy(0, (900, 700));
    a.run_line("new arch").unwrap();
    a.run_line(r#"cmd arch.wall {"x0":0,"y0":0,"x1":4,"y1":0,"snap":false}"#)
        .unwrap();
    a.run_line(r#"cmd arch.wall {"x0":0,"y0":0,"x1":4,"y1":0,"snap":false}"#)
        .unwrap();
    a.set_layout(Layout::Plan);
    a.run_line("whover 0 0").unwrap();
    a.run_line("whover 2 0").unwrap();
    assert_eq!(daidalos_arch::walls(&a.doc).len(), 2);
    assert_eq!(a.candidates_at(a.plan_px([2.0, 0.0]).unwrap()).len(), 2, "{}", a.status);
    a.run_line("key Tab").unwrap();
    let first = a.view.selection.clone();
    a.run_line("key Tab").unwrap();
    assert_eq!(first.len(), 1);
    assert_ne!(first, a.view.selection);
}

#[test]
fn 連鎖選択は宣言と結果の_ids_で選択を置き換える() {
    let (mut a, id) = app_with_wall();
    // 宣言がなければ何もしない
    assert!(!a.select_connected());
    assert_eq!(a.view.selection, vec![id]);
    let _ = json!(null);
}
