//! M6・M8 の統合: 意匠・工場で作ったモデルが、入出力(IFC・DXF・glTF)にそのまま出ること。GPU は要らない。

use daidalos_viewer::{App, Layout};

fn arch() -> App {
    let mut app = App::factory2((1000, 700));
    app.new_project("arch");
    app.workspace = "arch".into();
    app.set_layout(Layout::Plan);
    app
}

fn walls_and_door(app: &mut App) {
    app.run_line("cmd arch.wall").unwrap();
    for (x, y) in [(0.1, 0.1), (9.9, 0.1), (10.1, 7.9), (-0.1, 8.1), (0.1, 0.1)] {
        app.run_line(&format!("wclick {x} {y}")).unwrap();
    }
    app.run_line("key Esc").unwrap();
    app.run_line("select 壁 1").unwrap();
    app.run_line(r#"cmd arch.door {"offset": 3.0}"#).unwrap();
}

#[test]
fn 意匠で作った壁が_ifc_と_gltf_に出る() {
    let dir = std::env::temp_dir().join(format!("daidalos-integ-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut app = arch();
    walls_and_door(&mut app);
    let ifc = dir.join("a.ifc");
    app.run_line(&format!(r#"cmd io.ifc {{"path": "{}"}}"#, ifc.display()))
        .unwrap();
    let text = std::fs::read_to_string(&ifc).unwrap();
    assert_eq!(text.matches("IFCWALL(").count(), 4, "{text}");
    assert!(
        text.contains("IFCEXTRUDEDAREASOLID") || text.contains("IFCPOLYGONALFACESET"),
        "壁の形状がない"
    );

    let ng = app.doc.query::<&daidalos_geom::Geometry>().iter().count();
    assert!(ng >= 4, "Geometry は {ng} 個");
    let glb = dir.join("a.glb");
    app.run_line(&format!(r#"cmd io.gltf {{"path": "{}"}}"#, glb.display()))
        .unwrap();
    assert!(!app.status.contains("ノード 0"), "{}", app.status);
    assert!(!app.status.contains("メッシュ 0"), "{}", app.status);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn 意匠のモデルは_ifc_に出して読み戻せる() {
    let dir = std::env::temp_dir().join(format!("daidalos-integ-rt-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut app = arch();
    walls_and_door(&mut app);
    let (ifc, dai) = (dir.join("r.ifc"), dir.join("r.dai"));
    app.run_line(&format!(r#"cmd io.ifc {{"path": "{}"}}"#, ifc.display()))
        .unwrap();
    app.run_line(&format!(
        r#"cmd io.ifc.import {{"path": "{}", "out": "{}"}}"#,
        ifc.display(),
        dai.display()
    ))
    .unwrap();
    assert!(app.status.contains("Wall"), "{}", app.status);
    assert!(dai.exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn 工場で置いた設備が_ifc_と_dxf_に出る() {
    let dir = std::env::temp_dir().join(format!("daidalos-integ-f-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut app = App::factory2((1000, 700));
    app.new_project("factory");
    app.workspace = "factory".into();
    app.set_layout(Layout::Plan);
    app.run_line(r#"cmd fac.place {"catalog": "machining-center", "x": -8, "y": 5}"#)
        .unwrap();
    app.run_line(r#"cmd fac.place {"catalog": "washer", "x": 0, "y": 5}"#)
        .unwrap();
    let (ifc, dxf) = (dir.join("f.ifc"), dir.join("f.dxf"));
    app.run_line(&format!(r#"cmd io.ifc {{"path": "{}"}}"#, ifc.display()))
        .unwrap();
    app.run_line(&format!(r#"cmd io.dxf {{"path": "{}", "scale": 100}}"#, dxf.display()))
        .unwrap();
    let text = std::fs::read_to_string(&ifc).unwrap();
    // 設備(柱・梁・外壁は factory2 のまま)
    assert!(
        text.contains("IFCBUILDINGELEMENTPROXY") || text.contains("IFCFLOWTERMINAL"),
        "設備がない"
    );
    assert!(text.matches("IFCCOLUMN(").count() == 45);
    assert!(std::fs::read_to_string(&dxf).unwrap().contains("HATCH"));
    let _ = std::fs::remove_dir_all(&dir);
}
