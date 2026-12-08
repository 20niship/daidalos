//! MEP の継手(エルボ・径違い・分岐): 生成・形状・集計への影響なし・Undo・保存・IFC の往復。GPU は要らない。

use daidalos_core::Document;
use daidalos_core::components::Kind;
use daidalos_geom::Geometry;
use daidalos_mep::Fitting;
use daidalos_viewer::App;

fn model() -> App {
    let mut app = App::factory2((1000, 700));
    for l in [
        // 矩形ダクト: 直線 → L 字(水平) → 径違い → 立ち上がり、途中で分岐
        r#"cmd mep.duct {"start":"0,0,3","end":"2,0,3","system":"SA-9","width":600,"height":400}"#,
        r#"cmd mep.duct {"start":"2,0,3","end":"4,0,3","system":"SA-9","width":600,"height":400}"#,
        r#"cmd mep.duct {"start":"4,0,3","end":"4,5,3","system":"SA-9","width":600,"height":400}"#,
        r#"cmd mep.duct {"start":"4,5,3","end":"4,8,3","system":"SA-9","width":400,"height":300}"#,
        r#"cmd mep.duct {"start":"2,0,3","end":"2,-3,3","system":"SA-9","width":300,"height":300}"#,
        // 斜めのダクト(45°)
        r#"cmd mep.duct {"start":"4,8,3","end":"7,11,3","system":"SA-9","width":400,"height":300}"#,
        // 丸ダクトと配管の L 字
        r#"cmd mep.duct {"start":"0,20,3","end":"3,20,3","system":"EA-9","diameter":300}"#,
        r#"cmd mep.duct {"start":"3,20,3","end":"3,20,6","system":"EA-9","diameter":300}"#,
        r#"cmd mep.pipe {"start":"0,30,1","end":"2,30,1","system":"冷却水","diameter":80}"#,
        r#"cmd mep.pipe {"start":"2,30,1","end":"2,32,1","system":"冷却水","diameter":80}"#,
    ] {
        app.run_line(l).unwrap_or_else(|e| panic!("{l}: {e}"));
    }
    app
}

fn lens(d: &Document) -> f64 {
    d.query::<(&Kind, &daidalos_testkit::Line)>()
        .iter()
        .filter(|(k, _)| matches!(**k, Kind::Duct | Kind::Pipe))
        .map(|(_, l)| (0..3).map(|k| (l.end[k] - l.start[k]).powi(2)).sum::<f64>().sqrt())
        .sum()
}

#[test]
fn 継手が曲がり_径違い_分岐で作られ区間の集計は変わらない() {
    let mut app = model();
    let len0 = lens(&app.doc);
    let n0 = app.doc.query::<&Kind>().iter().filter(|k| **k == Kind::Duct).count();
    app.run_line("cmd mep.fittings").unwrap();
    assert!(app.status.contains("継手を作成"), "{}", app.status);
    let c = daidalos_mep::fitting_counts(&app.doc);
    // SA-9: 90° 1 + 45° 1 = エルボ 2、径違い 1(600x400→400x300)、分岐 1。EA-9・冷却水: 90° 各 1
    assert_eq!(c.get("elbow"), Some(&4), "{c:?}");
    assert_eq!(c.get("reducer"), Some(&1), "{c:?}");
    assert_eq!(c.get("tee"), Some(&1), "{c:?}");
    // 区間(Kind::Duct)の数と基準線の長さは変わらない(継手は別要素)
    assert_eq!(
        app.doc.query::<&Kind>().iter().filter(|k| **k == Kind::Duct).count(),
        n0
    );
    assert!((lens(&app.doc) - len0).abs() < 1e-9);
    // 継手は形状を持つ(三角形メッシュ)
    let g = app.doc.query::<(&Fitting, &Geometry)>().iter().count();
    assert_eq!(g, 6);
    // 曲がりの両側の区間は継手の分だけ縮む(Trim)
    assert!(
        app.doc
            .query::<&daidalos_testkit::Trim>()
            .iter()
            .any(|t| t.0[0] > 0.1 || t.0[1] > 0.1)
    );
}

#[test]
fn 継手は_undo_で戻り_ifc_に継手クラスで出て読み戻せる() {
    let mut app = model();
    let before = app.doc.len();
    app.run_line("cmd mep.fittings").unwrap();
    assert!(app.doc.len() > before);
    app.run_line("cmd core.undo").unwrap();
    assert_eq!(app.doc.len(), before);
    app.run_line("cmd core.redo").unwrap();
    // 作り直しても重ならない
    app.run_line("cmd mep.fittings").unwrap();
    assert_eq!(daidalos_mep::fitting_counts(&app.doc).get("elbow"), Some(&4));

    let dir = std::env::temp_dir().join(format!("daidalos-fit-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let ifc = dir.join("f.ifc");
    app.run_line(&format!(r#"cmd io.ifc {{"path": "{}"}}"#, ifc.display()))
        .unwrap();
    let text = std::fs::read_to_string(&ifc).unwrap();
    assert_eq!(
        text.matches("IFCDUCTFITTING(").count(),
        5,
        "ダクト継手: エルボ 3 + 径違い 1 + 分岐 1"
    );
    assert_eq!(text.matches("IFCPIPEFITTING(").count(), 1);
    assert!(text.contains(".BEND.") && text.contains(".TRANSITION.") && text.contains(".JUNCTION."));
    assert!(text.contains("Prop_Angle"));

    // 読み戻すと、継手は形状つきで入り、クラスが残る
    let imp = daidalos_io::import::import_ifc(&text).unwrap();
    let n = |c: &str| {
        imp.doc
            .query::<&daidalos_io::IfcType>()
            .iter()
            .filter(|t| t.class == c)
            .count()
    };
    assert_eq!(n("IFCDUCTFITTING"), 5);
    assert_eq!(n("IFCPIPEFITTING"), 1);
    // 読み込んだ形状はビューアでも表示できる(Geometry になる)
    let (doc, _, _) = daidalos_viewer::domains::attach(imp.doc);
    let shown = doc
        .query::<(&daidalos_io::ImportedMesh, &Geometry)>()
        .iter()
        .filter(|(m, _)| m.class.ends_with("FITTING"))
        .count();
    assert_eq!(shown, 6);

    // 保存して開き直しても継手が残る
    let dai = dir.join("f.dai");
    app.run_line(&format!(r#"cmd core.saveas {{"path": "{}"}}"#, dai.display()))
        .unwrap();
    let (re, _, _) = daidalos_viewer::domains::open(&dai).unwrap();
    assert_eq!(daidalos_mep::fitting_counts(&re).get("elbow"), Some(&4));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn 短い区間の両端がエルボでも長さ0の形状にならず_boundsは有限() {
    let mut app = App::factory2((1000, 700));
    for l in [
        // 0.2 m の区間の両端が 90° の曲がり(φ300)
        r#"cmd mep.duct {"start":"0,0,3","end":"2,0,3","system":"EA-S","diameter":300}"#,
        r#"cmd mep.duct {"start":"2,0,3","end":"2,0.2,3","system":"EA-S","diameter":300}"#,
        r#"cmd mep.duct {"start":"2,0.2,3","end":"4,0.2,3","system":"EA-S","diameter":300}"#,
    ] {
        app.run_line(l).unwrap();
    }
    app.run_line("cmd mep.fittings").unwrap();
    assert_eq!(daidalos_mep::fitting_counts(&app.doc).get("elbow"), Some(&2));
    for g in app.doc.query::<&Geometry>().iter() {
        assert!(g.bounds.min.iter().chain(&g.bounds.max).all(|v| v.is_finite()), "{g:?}");
    }
    let short = app
        .doc
        .query::<(&daidalos_testkit::Line, &daidalos_testkit::Trim, &Geometry)>()
        .iter()
        .find(|(l, _, _)| (l.end[1] - l.start[1] - 0.2).abs() < 1e-9)
        .map(|(_, t, g)| (t.0, g.bounds))
        .expect("短い区間");
    assert!(short.0[0] + short.0[1] <= 0.2 * 0.8 + 1e-9, "{short:?}");
    assert!(short.1.max[1] - short.1.min[1] > 0.01, "長さが残る: {short:?}");
    assert!(daidalos_render::Scene::build(&app.doc).bounds.max[0].is_finite());
}
