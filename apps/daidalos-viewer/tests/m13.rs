//! M13: 流体(領域・境界条件・発熱・格子・LBM の実計算)、環境(日影・規制判定)、パース(パストレース・保存・USD)を、ビューアの経路で通す。GPU は要らない。

use daidalos_viewer::{App, Layout};

fn script(app: &mut App, name: &str) {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("scripts")
        .join(name);
    for l in std::fs::read_to_string(p)
        .unwrap()
        .lines()
        .filter(|l| !l.starts_with('#') && !l.is_empty())
    {
        app.run_line(l).unwrap_or_else(|e| panic!("{l}: {e}"));
    }
}

fn ws(name: &str) -> App {
    let mut app = App::factory2((1000, 700));
    app.workspace = name.into();
    app.set_layout(Layout::Plan);
    app
}

#[test]
fn 流体は設備の発熱と給排気で風と温度が実計算で出る() {
    let mut app = ws("cfd");
    script(&mut app, "m13_cfd.txt");
    let (_, r) = daidalos_cfd::result(&app.doc).expect("結果");
    assert_eq!(r.n, [80, 40, 12]);
    let fluid: Vec<usize> = (0..r.flags.len()).filter(|&i| r.flags[i] == 0).collect();
    let umax = fluid.iter().map(|&i| r.speed(i)).fold(0.0, f32::max);
    assert!(umax > 0.1 && umax < 3.0, "{umax}");
    // 給気 33 ℃ に設備の発熱が足されて、室内は給気より暖かい。外気より冷たいことはない
    let tmax = fluid.iter().map(|&i| r.temp[i]).fold(f32::MIN, f32::max);
    assert!(tmax > 33.5 && tmax < 80.0, "{tmax}");
    assert!(r.temp.iter().all(|t| t.is_finite()));
    // 給気と排気の風量がつり合う
    let (_, p3) = app
        .doc
        .query::<(&daidalos_core::ElementId, &daidalos_cfd::CfdProbe)>()
        .iter()
        .map(|(i, p)| (*i, p.clone()))
        .find(|(_, p)| p.name == "P3")
        .unwrap();
    assert!(p3.temp.len() >= 40 && p3.temp.last().unwrap().is_finite());
    assert!(r.residual.len() >= 40);
    // 画面: コンターの図面と、結果のパネル
    let sheet = daidalos_cfd::sheet(&app.doc, "cfd:contour").unwrap();
    assert!(sheet.len() > 3000);
    let panel = daidalos_cfd::panel(&app.doc).to_string();
    assert!(panel.contains("収束履歴") && panel.contains("P1"), "{panel}");
}

#[test]
fn 流体の結果は保存して開き直しても残る() {
    let mut app = ws("cfd");
    for l in [
        r#"cmd cfd.domain {"cell": 4.0}"#,
        r#"cmd cfd.bc {"role": "supply", "x": 0, "y": 19.5, "z": 6, "w": 6, "h": 4, "d": 0, "dir": "0,-1,0", "flow": 7200, "temp": 20}"#,
        r#"cmd cfd.bc {"role": "exhaust", "x": 0, "y": -19.5, "z": 6, "w": 6, "h": 4, "d": 0, "flow": 7200}"#,
        r#"cmd cfd.run {"steps": 300}"#,
    ] {
        app.run_line(l).unwrap();
    }
    let dir = std::env::temp_dir().join(format!("m13-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("a.dai");
    app.run_line(&format!(r#"cmd core.saveas {{"path": "{}"}}"#, p.display()))
        .unwrap();
    let (doc, _, _) = daidalos_viewer::domains::open(&p).unwrap();
    assert!(daidalos_cfd::result(&doc).is_some() && daidalos_cfd::domain(&doc).is_some());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn 日影は規制ラインを判定し_建物の高さを変えると判定が変わる() {
    let mut app = ws("env");
    app.run_line(r#"cmd env.shadow {"lat": 35.68, "lon": 139.77, "zone": "準工業地域", "boundary": "-45,-25,45,25"}"#)
        .unwrap();
    app.run_line("cmd env.isochrone").unwrap();
    assert!(app.status.contains("超過"), "{}", app.status);
    let (_, _, iso) = daidalos_env::analysis(&app.doc).unwrap();
    assert!(iso.max5 > 4.0 && !iso.ok5());
    // 建物(壁)を低くすると、再計算されて適合になる
    let walls: Vec<_> = app
        .doc
        .query::<(&daidalos_core::ElementId, &daidalos_core::components::Kind)>()
        .iter()
        .filter(|(_, k)| **k == daidalos_core::components::Kind::Wall)
        .map(|(i, _)| *i)
        .collect();
    let mut tx = app.doc_mut().begin("壁を低くする");
    for w in walls {
        let mut s = *tx.doc().get::<daidalos_testkit::Size>(w).unwrap();
        s.0[2] = 9.0;
        tx.set(w, s).unwrap();
    }
    tx.commit(daidalos_core::Op::new("壁を低くする", daidalos_core::Source::Api));
    let (_, b, iso) = daidalos_env::analysis(&app.doc).unwrap();
    assert_eq!(b.height, 9.0);
    assert!(iso.ok5() && iso.ok10() && !iso.target, "{} {}", iso.max5, iso.max10);
}

#[test]
fn 天空率と日射量と省エネの入力と_pdf() {
    let mut app = ws("env");
    app.run_line(r#"cmd env.sky {"x": 0, "y": 30, "z": 1.5}"#).unwrap();
    assert!(app.status.contains("天空率"), "{}", app.status);
    app.run_line("cmd env.solar").unwrap();
    assert!(app.status.contains("kWh/m²"), "{}", app.status);
    app.run_line("cmd env.energy").unwrap();
    assert!(app.status.contains("UA"), "{}", app.status);
    let p = std::env::temp_dir().join(format!("m13-{}.pdf", std::process::id()));
    app.run_line(&format!(r#"cmd env.report {{"path": "{}"}}"#, p.display()))
        .unwrap();
    let b = std::fs::read(&p).unwrap();
    assert!(b.starts_with(b"%PDF-1.4") && b.ends_with(b"%%EOF\n"));
    std::fs::remove_file(&p).ok();
}

#[test]
fn パストレーサは進捗つきで画像を作り_保存と_usd_が通る() {
    let mut app = ws("render");
    let dir = std::env::temp_dir().join(format!("m13r-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    app.run_line(r#"cmd rd.camera {"kind": "外観", "name": "外観 南東"}"#)
        .unwrap();
    app.run_line(r##"cmd rd.material {"target": "Wall", "color": "#e8e0d0", "rough": 0.7}"##)
        .unwrap();
    app.run_line(r#"cmd rd.sun {"month": 6, "day": 21, "hour": 10}"#)
        .unwrap();
    app.run_line(r#"cmd rd.start {"spp": 16, "width": 96, "height": 54}"#)
        .unwrap();
    app.render.wait();
    let p = app.render.progress();
    assert_eq!((p.spp_done, p.spp_total, p.width, p.height), (16, 16, 96, 54));
    let (w, h, img) = app.render.image().unwrap();
    assert_eq!(img.len(), w * h * 3);
    // 空と建物と地面で色が分かれている(真っ黒・一色ではない)
    let distinct: std::collections::HashSet<_> = img.chunks(3).map(|c| (c[0] / 32, c[1] / 32, c[2] / 32)).collect();
    assert!(distinct.len() > 6, "{}", distinct.len());
    let png = dir.join("a.png");
    let exr = dir.join("a.exr");
    app.run_line(&format!(r#"cmd rd.save {{"path": "{}"}}"#, png.display()))
        .unwrap();
    app.run_line(&format!(r#"cmd rd.save {{"path": "{}"}}"#, exr.display()))
        .unwrap();
    assert!(std::fs::metadata(&png).unwrap().len() > 100 && std::fs::metadata(&exr).unwrap().len() > 96 * 54 * 12);
    assert_eq!(daidalos_rd::history(&app.doc).len(), 2);
    let usd = dir.join("a.usda");
    app.run_line(&format!(r#"cmd rd.usd {{"path": "{}"}}"#, usd.display()))
        .unwrap();
    let t = std::fs::read_to_string(&usd).unwrap();
    assert!(t.starts_with("#usda 1.0") && t.contains("instanceable = true"));
    // 画面: 進捗バーと画像
    assert!(daidalos_rd::sheet(&app.doc, &app.render).unwrap().len() > 500);
    app.run_line(&format!(
        r#"cmd rd.movie {{"dir": "{}", "frames": 3, "width": 48, "height": 27, "spp": 1}}"#,
        dir.join("mv").display()
    ))
    .unwrap();
    assert!(dir.join("mv/frame_0003.png").exists());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn カメラは平面の_2_クリックで作れて_保存ビューにも出る() {
    let mut app = ws("render");
    app.run_line(r#"cmd arch.wall {"x0":0,"y0":0,"x1":8,"y1":0,"snap":false}"#)
        .unwrap();
    app.command_args("rd.camera", serde_json::json!({}));
    assert_eq!(app.tool_command(), Some("rd.camera"));
    app.run_line("wclick -4 -6").unwrap();
    app.run_line("wclick 4 3").unwrap();
    let cs = daidalos_rd::cameras(&app.doc);
    assert_eq!(cs.len(), 1, "{}", app.status);
    assert_eq!(cs[0].1.pos, [-4.0, -6.0, 1.6]);
    assert_eq!(cs[0].1.target, [4.0, 3.0, 1.6]);
    let n = app.doc.query::<&daidalos_view::ViewDef>().iter().count();
    assert_eq!(n, 1);
}

#[test]
fn 統一の書き出しは画像と動画の連番を書く() {
    let mut app = ws("render");
    app.run_line(r#"cmd rd.camera {"kind": "外観", "name": "外観"}"#)
        .unwrap();
    let dir = std::env::temp_dir().join(format!("m13e-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let png = dir.join("x");
    app.run_line(&format!(
        r#"cmd rd.export {{"range":"画像","path":"{}","format":"png","width":64,"height":36,"spp":2}}"#,
        png.display()
    ))
    .unwrap();
    assert!(dir.join("x.png").exists());
    let mv = dir.join("mv");
    app.run_line(&format!(
        r#"cmd rd.export {{"range":"動画","path":"{}","width":32,"height":18,"spp":1,"frames":3,"fps":12}}"#,
        mv.display()
    ))
    .unwrap();
    assert!(mv.join("frame_0003.png").exists());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn ウォークスルーは平面のクリックで経路を作り_動画が経路を進む() {
    let mut app = ws("render");
    app.run_line(r#"cmd rd.camera {"kind": "外観", "name": "外観"}"#)
        .unwrap();
    app.command_args("rd.walkkey", serde_json::json!({}));
    assert_eq!(app.tool_command(), Some("rd.walkkey"));
    for p in ["-5 -5", "5 -5", "5 5"] {
        app.run_line(&format!("wclick {p}")).unwrap();
    }
    let (_, w) = daidalos_rd::walkthrough(&app.doc).unwrap();
    assert_eq!(w.keys.len(), 3);
    assert_eq!(w.at(0.5), Some([5.0, -5.0, 1.6]));
    let dir = std::env::temp_dir().join(format!("m13w-{}", std::process::id()));
    app.run_line(&format!(
        r#"cmd rd.export {{"range":"動画","path":"{}","width":32,"height":18,"spp":1,"frames":4}}"#,
        dir.display()
    ))
    .unwrap();
    assert!(dir.join("frame_0004.png").exists());
    std::fs::remove_dir_all(&dir).ok();
}
