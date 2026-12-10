//! サンプル住宅で通り芯 X2 を動かし、壁・柱・梁が追従することと undo を確かめる(App 経由)。

use daidalos_core::components::GridLine;
use daidalos_viewer::{App, repo};

fn run(app: &mut App, l: &str) {
    app.run_line(l).unwrap_or_else(|e| panic!("{l}: {e}"));
}

fn house() -> App {
    let mut app = App::factory2((1200, 800));
    app.open_sample(&repo(), "house").expect("住宅");
    app
}

#[test]
fn 住宅で_x2_を動かすと壁_柱_梁が追従して_undo_で戻る() {
    let mut app = house();
    run(&mut app, r#"cmd arch.grid.bind {"tol": 10}"#);
    let before = app.doc.undo_len();
    run(&mut app, "select X2");
    run(&mut app, r#"cmd arch.grid.move {"dx": 0.6, "dy": 0.0, "dz": 0.0}"#);
    eprintln!("{}", app.status);
    assert!(app.status.starts_with("通り芯 X2 を 600 mm 移動: "), "{}", app.status);
    assert_eq!(app.doc.undo_len(), before + 1);
    let x2 = app.element("X2").unwrap();
    assert!((app.doc.get::<GridLine>(x2).unwrap().start[0] - 4.24).abs() < 1e-9);
    assert!(app.doc_mut().undo());
    assert!((app.doc.get::<GridLine>(x2).unwrap().start[0] - 3.64).abs() < 1e-9);
}

#[test]
fn 一時寸法と通り芯の寸法の値を直すと基準を固定して通り芯が動く() {
    let mut app = house();
    run(&mut app, r#"cmd arch.grid.bind {"tol": 10}"#);
    run(&mut app, r#"cmd arch.grid.dim {"a": "X1", "b": "X2", "at": 0.8}"#);
    let x = |app: &App, n: &str| app.doc.get::<GridLine>(app.element(n).unwrap()).unwrap().start[0];
    // 通り芯を選ぶと両隣との一時寸法が出る
    run(&mut app, "select X2");
    let dims = app.temp_dims();
    assert_eq!(dims.len(), 2, "X1 側と X3 側");
    assert!(dims.iter().all(|d| d.command == "arch.grid.dimedit"));
    // 永続寸法を選んで値を直す(X1 固定・X2 が動く)
    run(&mut app, "select 通り芯寸法 X1-X2");
    let d = app.temp_dims().remove(0);
    assert!((d.value - 3.64).abs() < 1e-9);
    app.command_args(&d.command, d.apply(4.5));
    assert!(app.last_error.is_none(), "{:?}", app.last_error);
    assert!((x(&app, "X1") - 0.0).abs() < 1e-9 && (x(&app, "X2") - 4.5).abs() < 1e-9);
    assert!((x(&app, "X3") - 7.28).abs() < 1e-9, "X3 は動かない");
    assert!(app.status.contains("X2 を 4500 mm"), "{}", app.status);
    // 通り芯を選んだまま間隔(基準側の隣から)を直す: X3 を X2 から 3 m に
    run(&mut app, "select X3");
    app.command_args("arch.grid.dimedit", serde_json::json!({"value": "3"}));
    assert!(app.last_error.is_none(), "{:?}", app.last_error);
    assert!((x(&app, "X3") - 7.5).abs() < 1e-9);
}

#[test]
fn 室を動かすと同じ階の壁だけが動く() {
    let mut app = house();
    let walls = |app: &App| -> Vec<_> {
        let mut v: Vec<_> = app
            .doc
            .query::<(&daidalos_core::ElementId, &daidalos_arch::WallDef)>()
            .iter()
            .map(|(i, w)| (*i, *w))
            .collect();
        v.sort_by_key(|x| x.0);
        v
    };
    let before = walls(&app);
    run(&mut app, "select LDK");
    run(&mut app, r#"cmd arch.room.move {"dx": 0.5, "dy": 0.0}"#);
    assert!(app.status.starts_with("室 LDK を 500 mm 移動: 壁 "), "{}", app.status);
    let moved = walls(&app).iter().zip(&before).filter(|(a, b)| a.1 != b.1).count();
    assert!((4..20).contains(&moved), "{moved}");
    // 上の階(2FL)の壁は動かない
    let f2 = app.element("2F外壁S").unwrap();
    assert_eq!(app.doc.get::<daidalos_arch::WallDef>(f2).unwrap().start, [0.0, 0.0]);
    assert!(app.doc_mut().undo());
    assert_eq!(walls(&app), before);
}
