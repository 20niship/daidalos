//! M8: 意匠・工場のコマンドを、ビューアの入力処理(平面図のクリック・スナップ・ジョブ)から動かす。GPU は要らない。

use std::time::{Duration, Instant};

use daidalos_arch::{OpeningDef, RoomDef, WallDef, rooms, schedule_table};
use daidalos_core::components::{Kind, Tint};
use daidalos_factory::{DesResult, Equipment};
use daidalos_viewer::{App, Layout};

fn arch() -> App {
    let mut app = App::factory2((1000, 700));
    app.new_project("arch");
    app.workspace = "arch".into();
    app.set_layout(Layout::Plan);
    app
}

fn walls(app: &App) -> Vec<WallDef> {
    daidalos_arch::walls(&app.doc).into_iter().map(|w| w.1).collect()
}

#[test]
fn 平面図のクリックで壁を描き_通り芯の交点にスナップする() {
    let mut app = arch();
    app.run_line("cmd arch.wall").unwrap();
    assert!(app.tool.is_some() && app.status.contains("始点"));
    // 交点 (0,0)・(10,0)・(10,8)・(0,8) の近くをクリックする。許容は 0.3 m
    for (x, y) in [(0.15, -0.1), (9.9, 0.1), (10.1, 7.9), (-0.1, 8.1), (0.1, 0.1)] {
        app.run_line(&format!("wclick {x} {y}")).unwrap();
    }
    let ws = walls(&app);
    assert_eq!(ws.len(), 4, "{}", app.status);
    assert_eq!((ws[0].start, ws[0].end), ([0.0, 0.0], [10.0, 0.0]));
    assert_eq!(
        (ws[1].start, ws[1].end),
        ([10.0, 0.0], [10.0, 8.0]),
        "連続入力: 前の終点が次の始点"
    );
    assert_eq!((ws[3].start, ws[3].end), ([0.0, 8.0], [0.0, 0.0]));
    assert_eq!(app.undo_count(), 4, "壁 1 枚が 1 つの Undo");
    // ホバーでスナップの記号が出る
    app.run_line("whover 5.1 0.05").unwrap();
    assert_eq!(
        app.tool.as_ref().unwrap().hover.unwrap().kind,
        daidalos_arch::SnapKind::Line
    );
    // Esc でツールを終える
    app.run_line("key Esc").unwrap();
    assert!(app.tool.is_none());
    // 室 → 面積 80 m²、ドア → 建具表、Undo で戻る
    app.run_line("cmd arch.room").unwrap();
    assert!((rooms(&app.doc)[0].2 - 80.0).abs() < 1e-9, "{}", app.status);
    app.run_line("select 壁 1").unwrap();
    app.run_line(r#"cmd arch.door {"offset": 3.0}"#).unwrap();
    assert_eq!(schedule_table(&app.doc).1.len(), 1);
    assert_eq!(app.doc.query::<&OpeningDef>().iter().count(), 1);
    app.run_line("key Ctrl Z").unwrap();
    assert_eq!(schedule_table(&app.doc).1.len(), 0);
    app.run_line("key Ctrl Z").unwrap();
    assert_eq!(app.doc.query::<&RoomDef>().iter().count(), 0);
    // 平面図に室・建具の記号が重なる
    app.run_line("key Ctrl Y").unwrap();
    app.run_line("key Ctrl Y").unwrap();
    app.run_line("select 壁 1").unwrap();
    app.run_line(r#"cmd arch.door {"offset": 3.0}"#).unwrap();
    app.run_line(r#"cmd arch.sectionview {"x0": 5.0, "y0": -2.0, "x1": 5.0, "y1": 10.0}"#)
        .unwrap();
    assert!(app.section_cut.is_some());
    app.run_line("cmd arch.plan").unwrap();
    assert!(app.section_cut.is_none());
}

#[test]
fn カタログの設備を平面図に置き_des_はジョブで走って色が付く() {
    let mut app = App::factory2((1000, 700));
    app.new_project("factory");
    app.workspace = "factory".into();
    app.set_layout(Layout::Plan);
    // カタログのボタン相当(座標なし)でツールが始まり、クリックで置く
    app.run_line(r#"cmd fac.place {"catalog": "nc-lathe"}"#).unwrap();
    assert!(app.tool.is_some());
    for (x, y) in [(-30.0, 5.0), (-20.0, 5.0), (-10.0, 5.0), (0.0, 5.0)] {
        app.run_line(&format!("wclick {x} {y}")).unwrap();
    }
    app.run_line("key Esc").unwrap();
    let eq = |app: &App| app.doc.query::<(&Kind, &Equipment)>().iter().count();
    assert_eq!(eq(&app), 4, "{}", app.status);
    let before = app.undo_count();
    app.run_line(r#"cmd fac.des {"duration": 3600, "seed": 5, "interval": 90}"#)
        .unwrap();
    assert!(app.busy(), "ジョブで実行中: {}", app.status);
    let t = Instant::now();
    while app.busy() && t.elapsed() < Duration::from_secs(10) {
        app.pump_jobs();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!app.busy());
    assert!(app.status.contains("DES 完了"), "{}", app.status);
    assert_eq!(app.doc.query::<&DesResult>().iter().count(), 4);
    assert_eq!(app.doc.query::<&Tint>().iter().count(), 4, "稼働率の色");
    assert_eq!(app.undo_count(), before + 1, "結果の適用は 1 つの Undo");
    app.run_line("key Ctrl Z").unwrap();
    assert_eq!(app.doc.query::<&DesResult>().iter().count(), 0);
}
