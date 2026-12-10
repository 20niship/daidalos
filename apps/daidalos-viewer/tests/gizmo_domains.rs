//! 宣言(`move_handlers`・`select_expanders`)を実際に読み込んだプラグインで、ギズモ相当の操作を通す。

use daidalos_core::components::{GridLine, Kind};
use daidalos_viewer::{App, Layout};

fn run(a: &mut App, l: &str) {
    a.run_line(l).unwrap_or_else(|e| panic!("{l}: {e}"));
}

fn count(a: &App, k: &str) -> usize {
    a.candidates(k).len()
}

fn house() -> App {
    let mut a = App::factory2((1200, 800));
    a.open_sample(&daidalos_viewer::repo(), "house").expect("住宅");
    run(&mut a, r#"cmd arch.grid.bind {"tol": 10}"#);
    a
}

fn pipes() -> App {
    let mut a = App::dummy(0, (1200, 800));
    run(&mut a, "new empty");
    for (n, s, e) in [
        ("A", "0,0,3", "3,0,3"),
        ("B", "3,0,3", "6,0,3"),
        ("C", "6,0,3", "6,4,3"),
    ] {
        run(
            &mut a,
            &format!(r#"cmd mep.pipe {{"start":"{s}","end":"{e}","system":"給水","diameter":50,"name":"{n}"}}"#),
        );
    }
    run(
        &mut a,
        "cmd mep.pipe {\"start\":\"20,0,3\",\"end\":\"23,0,3\",\"system\":\"排水\",\"diameter\":50,\"name\":\"Z\"}",
    );
    run(&mut a, "cmd mep.fittings");
    a.set_layout(Layout::ThreeD);
    run(&mut a, "cam 3 2 3 -60 28 13");
    a.scene = daidalos_render::Scene::build(&a.doc);
    a
}

#[test]
fn 宣言はプラグインから読み込まれる() {
    let a = pipes();
    let hs = a.host().move_handlers();
    let has = |k: &str, m: &str| hs.iter().any(|h| h.kind.iter().any(|x| x == k) && h.r#move == m);
    assert!(has("Grid", "arch.grid.move") && has("Room", "arch.room.move") && has("Pipe", "mep.move"));
    assert!(
        a.host()
            .select_expanders()
            .iter()
            .any(|e| e.command == "mep.select.connected")
    );
}

#[test]
fn 通り芯をギズモで動かすと壁_柱_梁が追従して_undo_1_回() {
    let mut a = house();
    a.set_layout(Layout::Plan);
    run(&mut a, "select X2");
    run(&mut a, "whover 0 0");
    let walls0: Vec<_> = daidalos_arch::walls(&a.doc)
        .iter()
        .map(|w| (w.1.start, w.1.end))
        .collect();
    let n0 = a.doc.undo_len();
    run(&mut a, "gz 2 x 0.6 0 0 hold");
    let (moved, _, _) = a.gizmo_dry_counts().expect("dry_run の結果");
    assert!(moved >= 2, "壁・柱・梁などが追従する予定: {moved}");
    run(&mut a, "gz up");
    let x2 = a.element("X2").unwrap();
    assert!((a.doc.get::<GridLine>(x2).unwrap().start[0] - 4.24).abs() < 0.05);
    let walls1: Vec<_> = daidalos_arch::walls(&a.doc)
        .iter()
        .map(|w| (w.1.start, w.1.end))
        .collect();
    assert_ne!(walls0, walls1, "壁が追従");
    assert_eq!(a.doc.undo_len() - n0, 1);
}

#[test]
fn 配管をギズモで垂直に動かすとエルボが追加され_dry_run_と一致する() {
    let mut a = pipes();
    run(&mut a, "select B");
    let kinds0 = a.doc.elements().len();
    run(&mut a, "gz 3 z 0 0 1 hold");
    let (_, added, _) = a.gizmo_dry_counts().expect("dry_run");
    assert!(added >= 2, "迂回の管とエルボが入る予定: {added}");
    assert_eq!(a.doc.elements().len(), kinds0, "ドラッグ中は文書を変えない");
    run(&mut a, "gz up");
    // added には移し替えたエルボも含む
    let grown = a.doc.elements().len() - kinds0;
    assert!(grown >= added - 2 && grown <= added, "{grown} {added}");
    let _ = Kind::Pipe;
}

#[test]
fn 連鎖選択は連結した配管だけを選ぶ() {
    let mut a = pipes();
    run(&mut a, "select A");
    assert!(a.can_select_connected());
    assert!(a.select_connected());
    let names = a.selected_names();
    assert!(
        names.iter().any(|n| n == "B") && names.iter().any(|n| n == "C"),
        "{names:?}"
    );
    assert!(!names.iter().any(|n| n == "Z"), "別系統は選ばない: {names:?}");
}
