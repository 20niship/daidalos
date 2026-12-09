//! ADS 風の工程(敷地入力 → 与条件 → 建物 → 日影 → 天空率の合否)が、クリックとコマンドで通ること。

use daidalos_viewer::{App, Input};

fn app() -> App {
    let mut a = App::dummy(0, (1000, 700));
    a.run_line("new empty").unwrap();
    a.workspace = "env".into();
    a.set_layout(daidalos_viewer::Layout::Plan);
    a
}

fn lot(a: &App) -> daidalos_env::ads::Lot {
    daidalos_env::ads::lot(&a.doc).expect("敷地").1
}

/// 10 × 20 m の敷地を 4 回のクリックで入力し、南の辺を幅員 6 m の道路にする
fn site(a: &mut App) {
    a.command_args("env.lot.point", serde_json::json!({}));
    assert_eq!(a.tool_command(), Some("env.lot.point"), "{}", a.status);
    for p in ["0 0", "10 0", "10 20", "0 20"] {
        a.run_line(&format!("wclick {p}")).unwrap();
    }
    a.event(Input::Key("Esc".into()));
    a.run_line(r#"cmd env.lot.edge {"edge":1,"kind":"道路","width":6}"#)
        .unwrap();
}

#[test]
fn 敷地をクリックで入力し_表のセル編集で道路にできる() {
    let mut a = app();
    site(&mut a);
    let l = lot(&a);
    assert_eq!(l.boundary.len(), 4, "{:?}", l.boundary);
    assert!((daidalos_env::ads::lot_area(&l) - 200.0).abs() < 1e-6);
    assert_eq!(l.edges[0].kind, daidalos_env::ads::EdgeKind::Road);
    // 表のセル編集(field/value と文字列の値)
    a.run_line(r#"cmd env.lot.set {"field":"north","value":"30"}"#).unwrap();
    a.run_line(r#"cmd env.lot.edge {"edge":2,"kind":"隣地","height":1.5}"#)
        .unwrap();
    assert_eq!(lot(&a).north, 30.0);
    assert_eq!(lot(&a).edges[1].height, 1.5);
}

#[test]
fn 建物から日影と天空率の合否まで通る() {
    let mut a = app();
    site(&mut a);
    // 建物ブロック: 矩形 2 点(オプション: 階数 3、階高 3)
    a.command_args("env.block.rect", serde_json::json!({}));
    a.run_line("wclick 1 2").unwrap();
    a.run_line("wclick 9 18").unwrap();
    a.event(Input::Key("Esc".into()));
    let bs = daidalos_env::ads::blocks(&a.doc);
    assert_eq!(bs.len(), 1, "{}", a.status);
    // 3 階建て 9 m: 斜線 1.25(6+2)=10 m の内側で、天空率は適合
    a.run_line(r#"cmd env.skyrate"#).unwrap();
    let (_, rows) = daidalos_env::ads::sky_all(&a.doc).unwrap();
    assert!(rows.iter().all(|r| r.ok()), "{rows:?}");
    // 絶対高を 40 m にすると不適合(表のセル編集と同じ入力)
    a.run_line(r#"cmd env.block.set {"block":1,"field":"top","value":"40"}"#)
        .unwrap();
    a.run_line(r#"cmd env.skyrate"#).unwrap();
    let (_, rows) = daidalos_env::ads::sky_all(&a.doc).unwrap();
    assert!(rows.iter().all(|r| !r.ok()), "{rows:?}");
    // ✔ を外す(斜線の対象外)と、計画建築物が空になり適合に戻る
    a.run_line(r#"cmd env.block.set {"block":1,"field":"slant","value":"✖"}"#)
        .unwrap();
    a.run_line(r#"cmd env.skyrate"#).unwrap();
    // 日影: ブロックの形から等時間日影が計算される
    a.run_line(r#"cmd env.block.set {"block":1,"field":"slant","value":"✔"}"#)
        .unwrap();
    a.run_line(r#"cmd env.isochrone {"zone":"第一種中高層住居専用地域"}"#)
        .unwrap();
    let (_, b, iso) = daidalos_env::analysis(&a.doc).unwrap();
    assert!((b.height - 40.0).abs() < 1e-9);
    assert!(iso.max5 > 0.0 || iso.max10 > 0.0);
    // 保存・元に戻す
    a.command("core.undo");
    assert!(daidalos_env::ads::blocks(&a.doc).len() == 1);
}

#[test]
fn 隅切とみなし敷地と道路の面積() {
    let mut a = app();
    site(&mut a);
    a.run_line(r#"cmd env.lot.edge {"edge":4,"kind":"道路","width":4}"#)
        .unwrap();
    a.run_line(r#"cmd env.lot.chamfer {"length":2}"#).unwrap();
    let l = lot(&a);
    assert_eq!(l.boundary.len(), 5);
    assert!((daidalos_env::ads::lot_area(&l) - 198.0).abs() < 1e-6);
}

#[test]
fn dxf_の線分を下図にして_端点にスナップして敷地をトレースできる() {
    let mut a = app();
    // 測量図(mm 単位)の 10 m × 20 m の敷地
    let pts = [[0.0, 0.0], [10000.0, 0.0], [10000.0, 20000.0], [0.0, 20000.0]];
    let mut dxf = String::from("0\nSECTION\n2\nENTITIES\n");
    for i in 0..4 {
        let (p, q) = (pts[i], pts[(i + 1) % 4]);
        dxf += &format!(
            "0\nLINE\n8\n0\n10\n{}\n20\n{}\n30\n0.0\n11\n{}\n21\n{}\n31\n0.0\n",
            p[0], p[1], q[0], q[1]
        );
    }
    dxf += "0\nENDSEC\n0\nEOF\n";
    let path = std::env::temp_dir().join(format!("ads-trace-{}.dxf", std::process::id()));
    std::fs::write(&path, dxf).unwrap();
    a.command_args(
        "env.lot.dxf",
        serde_json::json!({"path": path.to_string_lossy(), "unit": 0.001}),
    );
    let _ = std::fs::remove_file(&path);
    assert_eq!(daidalos_env::ads::traces(&a.doc).len(), 4, "{}", a.status);
    // 端点にスナップしてクリック(少しずれた所を押しても、端点の座標になる)
    a.command_args("env.lot.point", serde_json::json!({}));
    for p in ["0.05 0.04", "10.03 -0.02", "10 20.04", "0.02 19.97"] {
        a.run_line(&format!("wclick {p}")).unwrap();
    }
    a.event(Input::Key("Esc".into()));
    let l = lot(&a);
    assert_eq!(
        l.boundary,
        vec![[0.0, 0.0], [10.0, 0.0], [10.0, 20.0], [0.0, 20.0]],
        "{}",
        a.status
    );
}

#[test]
fn 隣地と北側の斜線の天空率_日照条件_分割線_申請図書まで通る() {
    let mut a = app();
    site(&mut a);
    // 第一種低層住居専用地域: 北側斜線(5 m + 1.25)が効き、隣地斜線は無い。南が道路、東・北・西が隣地
    a.run_line(r#"cmd env.lot.set {"zone":"第一種低層住居専用地域","method":"東京方式"}"#)
        .unwrap();
    assert_eq!(lot(&a).method, daidalos_env::ads::Method::Tokyo);
    a.command_args("env.block.rect", serde_json::json!({"floors": 2, "floor_h": 3.0}));
    a.run_line("wclick 1 2").unwrap();
    a.run_line("wclick 9 12").unwrap();
    a.event(Input::Key("Esc".into()));
    a.run_line("cmd env.skyrate").unwrap();
    let (rs, rows) = daidalos_env::ads::sky_all(&a.doc).unwrap();
    assert!(
        rs.iter().any(|r| r.kind == daidalos_env::ads::SlantKind::North),
        "北側斜線の領域"
    );
    assert!(rs.iter().all(|r| r.kind != daidalos_env::ads::SlantKind::Neighbor));
    assert!(rows.iter().all(|r| r.ok()), "{rows:?}");
    // 北の境界線ぎわまで 12 m の箱にすると北側斜線を超えて不適合
    a.run_line(r#"cmd env.block.set {"block":1,"field":"top","value":"12"}"#)
        .unwrap();
    a.run_line(r#"cmd env.block.set {"block":1,"field":"roof_slope","value":"0"}"#)
        .unwrap();
    a.run_line("cmd env.block.rect {\"x0\":1,\"y0\":10,\"x1\":9,\"y1\":19.5,\"top\":12}")
        .unwrap();
    a.run_line("cmd env.skyrate").unwrap();
    let (_, rows) = daidalos_env::ads::sky_all(&a.doc).unwrap();
    assert!(rows.iter().any(|r| r.kind == "北側" && !r.ok()), "{rows:?}");
    // 日照条件(赤緯・時刻法・時間範囲)と、分割線・領域の用途地域・地盤面
    a.run_line(r#"cmd env.lot.set {"decl":0,"time_method":"日本標準時","t0":9,"t1":15}"#)
        .unwrap();
    let l = lot(&a);
    assert!(l.sun.standard_time && l.sun.decl_deg == 0.0 && (l.sun.t0, l.sun.t1) == (9.0, 15.0));
    assert!(a.run_line(r#"cmd env.lot.set {"t0":20}"#).is_err(), "範囲外は拒否");
    a.run_line(r#"cmd env.lot.divide {"x0":5,"y0":0,"x1":5,"y1":1}"#)
        .unwrap();
    assert_eq!(daidalos_env::ads::zone_regions(&lot(&a)).len(), 2);
    a.run_line(r#"cmd env.lot.region {"region":1,"zone":"商業地域","ground":1.0}"#)
        .unwrap();
    assert!(lot(&a).attrs.len() == 1);
    // 領域ごとの日影規制が計算に入る
    assert!(daidalos_env::analysis(&a.doc).is_some());
    // 申請図書
    let dir = std::env::temp_dir();
    let (pdf, dxf) = (
        dir.join(format!("ads-book-{}.pdf", std::process::id())),
        dir.join(format!("ads-book-{}.dxf", std::process::id())),
    );
    a.run_line(&format!(
        r#"cmd env.ads.book {{"path":"{}","dxf":"{}"}}"#,
        pdf.display(),
        dxf.display()
    ))
    .unwrap();
    let bytes = std::fs::read(&pdf).unwrap();
    let text = String::from_utf8_lossy(&bytes);
    assert!(text.starts_with("%PDF") && text.contains("/Count 6"), "ページ数");
    assert!(std::fs::read_to_string(&dxf).unwrap().contains("LINE"));
    let _ = (std::fs::remove_file(&pdf), std::fs::remove_file(&dxf));
}
