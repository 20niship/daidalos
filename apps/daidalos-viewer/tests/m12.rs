//! M12: 機械設計(フィーチャツリー・パラメータ・図面・STEP)と CAM(工程・NC・シミュレーション)を、ビューアの入力処理から動かす。GPU は要らない。

use daidalos_viewer::{App, Layout};

fn script(app: &mut App, name: &str) {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/bracket")
        .join(name);
    let tmp = std::env::temp_dir().to_string_lossy().into_owned();
    for l in std::fs::read_to_string(p)
        .unwrap()
        .replace("$DATA", &tmp)
        .lines()
        .filter(|l| !l.starts_with('#') && !l.is_empty())
    {
        app.run_line(l).unwrap();
        assert!(
            !app.status.contains("失敗") && !app.status.contains("作れません") && !app.status.contains("必要"),
            "{l}: {}",
            app.status
        );
    }
}

fn mech_app() -> App {
    let mut app = App::factory2((1000, 700));
    app.new_project("mech");
    app.workspace = "mech".into();
    app.set_layout(Layout::ThreeD);
    app
}

#[test]
fn ブラケットがフィーチャツリーから作られ_パラメータ変更で再生成される() {
    let mut app = mech_app();
    app.run_line(r#"cmd mech.new {"template": "bracket"}"#).unwrap();
    assert!(app.status.contains("BRK-1024"), "{}", app.status);
    let (_, part) = daidalos_mech::part_of(&app.doc).unwrap();
    assert_eq!(part.features.len(), 9);
    // 形状が文書に入り、3D の対象になる
    let g = app.doc.query::<&daidalos_geom::Geometry>().iter().count();
    assert_eq!(g, 1);
    app.run_line(r#"cmd mech.param {"name": "HD", "value": 8}"#).unwrap();
    assert!(app.status.contains("再計算 2 / 全 9"), "{}", app.status);
    app.run_line(r#"cmd mech.param {"name": "W", "value": 90}"#).unwrap();
    let b = daidalos_mech::build(&daidalos_mech::part_of(&app.doc).unwrap().1);
    assert!((b.size()[0] - 90.0).abs() < 1e-3);
    // 元に戻せる
    app.run_line("cmd core.undo").unwrap();
    let b = daidalos_mech::build(&daidalos_mech::part_of(&app.doc).unwrap().1);
    assert!((b.size()[0] - 80.0).abs() < 1e-3);
    // 作れない編集は拒否して元のまま
    let n = app.undo_count();
    app.run_line(r#"cmd mech.param {"name": "R", "value": 40}"#)
        .unwrap_err();
    assert_eq!(app.undo_count(), n, "{}", app.status);
}

#[test]
fn 三面図_step_dpt_が出る() {
    let mut app = mech_app();
    script(&mut app, "mech.txt");
    app.run_line("cmd mech.drawing").unwrap();
    assert_eq!(app.sheet_kind.as_deref(), Some("mech:drawing"));
    assert_eq!(app.layout, Layout::Plan);
    let t = std::env::temp_dir();
    let (step, dpt) = (t.join("dd-m12.step"), t.join("dd-m12.dpt"));
    app.run_line(&format!(r#"cmd mech.step {{"path": {:?}}}"#, step.to_string_lossy()))
        .unwrap();
    assert!(std::fs::read_to_string(&step).unwrap().starts_with("ISO-10303-21"));
    app.run_line(&format!(
        r#"cmd mech.dpt {{"op": "save", "path": {:?}}}"#,
        dpt.to_string_lossy()
    ))
    .unwrap();
    app.run_line("cmd mech.new {\"template\": \"blank\"}").unwrap();
    app.run_line(&format!(
        r#"cmd mech.dpt {{"op": "open", "path": {:?}}}"#,
        dpt.to_string_lossy()
    ))
    .unwrap();
    assert_eq!(
        daidalos_mech::part_of(&app.doc).unwrap().1.features.len(),
        9,
        "{}",
        app.status
    );
    let e = app.run_line("cmd mech.fea").unwrap_err();
    assert!(e.contains("未実装"), "{e}");
}

#[test]
fn 拘束_抑制_パーツの終わり() {
    let mut app = mech_app();
    app.run_line(r#"cmd mech.new {"template": "blank"}"#).unwrap();
    app.run_line(r#"cmd mech.param {"name": "W", "value": 60}"#).unwrap();
    app.run_line(r#"cmd mech.sketch {"shape": "poly", "data": "0,0 W,0 W,30 0,30", "name": "S"}"#)
        .unwrap();
    // 辺の長さを拘束で変える(点 2 と 3 の距離)
    app.run_line(r#"cmd mech.constraint {"sketch": "S", "type": "distance", "a": 0, "b": 3, "value": "30"}"#)
        .unwrap();
    app.run_line(r#"cmd mech.extrude {"depth": "10"}"#).unwrap();
    app.run_line(r#"cmd mech.hole {"x": "10", "y": "10", "dia": "5"}"#)
        .unwrap();
    app.run_line(r#"cmd mech.suppress {"feature": "穴1"}"#).unwrap();
    let b = daidalos_mech::build(&daidalos_mech::part_of(&app.doc).unwrap().1);
    assert!(b.holes.is_empty());
    app.run_line(r#"cmd mech.suppress {"feature": "穴1", "off": true}"#)
        .unwrap();
    app.run_line(r#"cmd mech.rollback {"after": "S"}"#).unwrap();
    let (_, part) = daidalos_mech::part_of(&app.doc).unwrap();
    assert_eq!(part.rollback, Some(1));
    // 矛盾した拘束は拒否される
    let n = app.undo_count();
    app.run_line(r#"cmd mech.rollback {}"#).unwrap();
    app.run_line(r#"cmd mech.constraint {"sketch": "S", "type": "distance", "a": 0, "b": 3, "value": "50"}"#)
        .unwrap_err();
    assert!(app.undo_count() <= n + 1);
}

#[test]
fn 同じ部品から_cam_の工程を作り_nc_を出し_削り残しがない() {
    let mut app = mech_app();
    app.workspace = "cam".into();
    app.set_layout(Layout::Plan);
    script(&mut app, "cam.txt");
    let (_, job) = daidalos_cam::job_of(&app.doc).unwrap();
    assert_eq!(job.ops.len(), 5);
    let nc = std::fs::read_to_string(std::env::temp_dir().join("bracket.nc")).unwrap();
    let st = daidalos_cam::check(&nc).unwrap();
    assert_eq!(st.tools, 5);
    assert!(app.status.contains("削り残し・過切削なし"), "{}", app.status);
    assert_eq!(app.sheet_kind.as_deref(), Some("cam:sim"));
}
