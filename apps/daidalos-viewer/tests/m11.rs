//! M11: 土木・点群・施工のコマンドを、ビューアの入力処理(`run_line`)から動かす。GPU は要らない。

use daidalos_construct::{Clash, Schedule};
use daidalos_viewer::{App, Layout};

#[test]
fn 工程を読んで_4d_再生すると未施工が隠れて施工中が色づく() {
    let mut app = App::factory2((1000, 700));
    app.workspace = "construct".into();
    app.set_layout(Layout::Plan);
    let csv = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/road/schedule.csv");
    app.run_line(&format!(r#"cmd con.4d {{"csv": {:?}}}"#, csv.to_string_lossy()))
        .unwrap();
    assert_eq!(app.doc.query::<&Schedule>().iter().count(), 6, "{}", app.status);
    app.run_line(r#"cmd con.play {"date": "2026-05-25"}"#).unwrap();
    assert_eq!(
        app.play,
        Some(daidalos_construct::date::parse("2026-05-25").unwrap()),
        "{}",
        app.status
    );
    // 壁 24・設備 14・配管 2 が未施工で隠れる
    assert_eq!(app.view.hidden.len(), 40);
    app.run_line(r#"cmd con.clash {}"#).unwrap();
    assert!(app.doc.query::<&Clash>().iter().count() > 0, "{}", app.status);
    app.run_line(r#"cmd con.crane {"x": 0, "y": 0}"#).unwrap();
    assert!(app.status.contains("クレーン"), "{}", app.status);
}

#[test]
fn 土木は空のプロジェクトに地形から線形_縦断_コリドーを積んで土量が出る() {
    let mut app = App::factory2((1000, 700));
    app.new_project("road");
    app.workspace = "civil".into();
    app.set_layout(Layout::Plan);
    for l in [
        r#"cmd civil.tin {"demo": "x"}"#,
        r#"cmd civil.align {"ips": "20,60 170,200,100,40 330,110,100,40 440,170"}"#,
        r#"cmd civil.profile {"pvis": "0,26,0 150,22,80 330,30,100 600,24,0"}"#,
        r#"cmd civil.corridor {}"#,
    ] {
        app.run_line(l).unwrap();
        assert!(
            !app.status.contains("失敗") && !app.status.contains("必要"),
            "{l}: {}",
            app.status
        );
    }
    assert_eq!(app.undo_count(), 4);
    app.run_line(r#"cmd civil.volume {"c": 0.85}"#).unwrap();
    assert!(app.status.contains("C=0.85"), "{}", app.status);
    assert!(daidalos_civil::sheet(&app.doc).is_some_and(|v| v.len() > 1000));
    let p = std::env::temp_dir().join("dd-m11-road.xml");
    app.run_line(&format!(r#"cmd civil.landxml {{"path": {:?}}}"#, p.to_string_lossy()))
        .unwrap();
    assert!(std::fs::read_to_string(p).unwrap().contains("<Spiral"));
}
