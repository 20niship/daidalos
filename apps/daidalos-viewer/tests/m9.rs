//! M9: 構造(骨組解析・断面検定)→ 梁断面最適化(Python プラグイン)→ 適用 → 積算の鉄骨金額 → Undo を、ビューアの経路で通す。GPU は要らない。

use std::time::{Duration, Instant};

use daidalos_core::components::Kind;
use daidalos_struct::{Check, Opt};
use daidalos_testkit::Section;
use daidalos_viewer::{App, Layout};

fn wait(app: &mut App) {
    let t = Instant::now();
    while app.busy() {
        assert!(
            t.elapsed() < Duration::from_secs(60),
            "ジョブが終わりません: {}",
            app.status
        );
        std::thread::sleep(Duration::from_millis(20));
        app.pump_jobs();
    }
    app.pump_jobs();
}

fn steel(app: &App) -> f64 {
    app.qto.estimate(&app.doc, &|_| None).work_total("鉄骨")
}

fn max_ratio(app: &App, k: Kind) -> f64 {
    app.doc
        .query::<(&Kind, &Check)>()
        .iter()
        .filter(|(kind, _)| **kind == k)
        .map(|(_, c)| c.ratio)
        .fold(0.0, f64::max)
}

fn analyze(app: &mut App) {
    app.run_line("cmd struct.frame").unwrap();
    wait(app);
    app.run_line("cmd struct.check").unwrap();
}

#[test]
fn 梁断面最適化から適用_積算の鉄骨が下がり_undo_で戻る() {
    let mut app = App::factory2((1000, 700));
    app.workspace = "struct".into();
    app.set_layout(Layout::Frame);
    analyze(&mut app);
    assert!(app.status.contains("断面検定"), "{}", app.status);
    assert_eq!(app.doc.query::<&Check>().iter().count(), 121);

    app.run_line("cmd qto.price").unwrap();
    assert!(app.status.contains("版 1"), "{}", app.status);
    let before = steel(&app);
    let undo0 = app.undo_count();

    app.run_line(r#"cmd acme.beam-opt.run {"max_ratio": 0.9}"#).unwrap();
    wait(&mut app);
    let cs = app.opt_pending.clone().expect("提案が確認待ちに残る");
    assert_eq!(app.undo_count(), undo0, "適用するまでモデルは変わらない");
    assert_eq!(steel(&app), before);
    let proposed = app.qto.estimate(&app.doc, &|i| {
        cs.entries
            .iter()
            .find(|e| e.id == i && e.component == "Section")
            .and_then(|e| Some(e.value.as_ref()?.as_str()?.to_string()))
    });
    assert!(proposed.work_total("鉄骨") < before, "適用した場合の金額が下がる");

    app.run_line("cmd acme.beam-opt.apply").unwrap();
    assert_eq!(app.undo_count(), undo0 + 1, "適用は 1 つの Undo");
    assert!(app.opt_pending.is_none());
    let after = steel(&app);
    assert!(after < before * 0.9, "鉄骨 {before} → {after}");
    assert!((after - proposed.work_total("鉄骨")).abs() < 1.0);
    let opts = app.doc.query::<&Opt>().iter().count();
    assert!(opts > 50, "{opts}");

    // 断面が変わった後に解析し直すと、梁の検定比は 1 以下
    analyze(&mut app);
    let r = max_ratio(&app, Kind::Beam);
    eprintln!(
        "最適化後の梁の最大検定比 {r:.3}、鉄骨 {:.1} → {:.1} 百万円",
        before / 1e6,
        after / 1e6
    );
    assert!(r <= 1.0, "梁の検定比 {r}");

    // 積算の比較(前回 = 最適化前)
    app.run_line("cmd qto.compare").unwrap();
    assert!(app.status.contains("−"), "{}", app.status);

    // Undo: 検定・解析の分を戻したあと、適用も戻せる
    while app.undo_count() > undo0 + 1 {
        app.run_line("key Ctrl Z").unwrap();
    }
    app.run_line("key Ctrl Z").unwrap();
    assert_eq!(app.undo_count(), undo0);
    assert!((steel(&app) - before).abs() < 1.0, "Undo で鉄骨が戻る");
    let h500 = app
        .doc
        .query::<(&Kind, &Section)>()
        .iter()
        .filter(|(k, _)| **k == Kind::Beam)
        .count();
    assert_eq!(
        h500, 0,
        "梁は型(TypeRef)から断面を継承しているので、個別の Section は消える"
    );
    assert_eq!(app.doc.query::<&Opt>().iter().count(), 0);
}

#[test]
fn 構造の部材を作り_荷重を配り_軸組図が描ける() {
    let mut app = App::factory2((1000, 700));
    app.workspace = "struct".into();
    app.run_line(r#"cmd struct.column {"at": "X1/YA", "section": "□-300×300×12"}"#)
        .unwrap();
    assert!(app.status.contains("柱 X1-YA"), "{}", app.status);
    app.run_line(r#"cmd struct.beam {"start": "X1/YA", "end": "X2/YA", "section": "H-400×200", "pin_i": true}"#)
        .unwrap();
    app.run_line(r#"cmd struct.brace {"start": "X1/YB@1FL", "end": "X2/YB@RFL"}"#)
        .unwrap();
    assert!(app.status.contains("ブレース"), "{}", app.status);
    app.run_line(r#"cmd struct.loads {"dead": 0.6, "live": 0.4}"#).unwrap();
    assert!(app.status.contains("荷重を"), "{}", app.status);
    analyze(&mut app);
    let d = daidalos_struct::elevation(&app.doc, &daidalos_struct::View::default(), 200.0);
    assert!(d.items.len() > 100, "{}", d.items.len());
}

#[test]
fn 組合せ係数の編集で結果が変わり_変位と_m図の色分けと凡例が出る() {
    let mut app = App::factory2((1000, 700));
    app.workspace = "struct".into();
    app.set_layout(Layout::Frame);
    analyze(&mut app);
    let m = |app: &App| {
        app.doc
            .query::<&daidalos_struct::MemberResult>()
            .iter()
            .map(|r| r.cases[0].f.iter().fold(0.0f64, |a, v| a.max(v.abs())))
            .fold(0.0, f64::max)
    };
    let base = m(&app);
    // 長期ケースの固定荷重(自重)を 2 倍にすると部材力が増える
    app.run_line(r#"cmd struct.frame {"combo": [[2,1,0],[1,1,1],[1,1,-1]]}"#)
        .unwrap();
    wait(&mut app);
    assert!(m(&app) > base * 1.05, "{} {}", m(&app), base);
    let texts = |d: &daidalos_view::Drawing| -> Vec<String> {
        d.items
            .iter()
            .filter_map(|i| match &i.shape {
                daidalos_view::Shape::Text { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect()
    };
    for (show, title) in [("検定比", "検定比"), ("変位", "変位 [mm]"), ("M図", "曲げ M [kN·m]")] {
        let v = daidalos_struct::View {
            show: show.into(),
            ..Default::default()
        };
        let d = daidalos_struct::elevation(&app.doc, &v, 200.0);
        assert!(texts(&d).iter().any(|t| t == title), "{show}: {:?}", texts(&d));
    }
    // ビューのカラーマップ設定(範囲・タイトル)が凡例に出る
    let v = daidalos_struct::View {
        scale: Some(daidalos_view::ColorScale::new(
            daidalos_view::Palette::Viridis,
            0.0,
            50.0,
            "独自",
            "X",
        )),
        ..Default::default()
    };
    assert!(
        texts(&daidalos_struct::elevation(&app.doc, &v, 200.0))
            .iter()
            .any(|t| t == "独自 [X]")
    );
}

#[test]
fn ケース数と名前を増やし_プリセットで組合せを入れ_変形図の線が倍率で伸びる() {
    let mut app = App::factory2((1000, 700));
    app.workspace = "struct".into();
    app.set_layout(Layout::Frame);
    app.run_line(r#"cmd struct.frame {"combo": [{"name": "長期 固定のみ", "g": 1, "p": 0, "k": 0}, {"name": "短期 地震", "g": 1, "p": 1, "k": 1}, {"name": "短期 逆", "g": 1, "p": 1, "k": -1}, {"name": "特別", "g": 1.25, "p": 1.5, "k": 0}]}"#)
        .unwrap();
    wait(&mut app);
    app.run_line("cmd struct.check").unwrap();
    assert_eq!(daidalos_struct::case_names(&app.doc).len(), 4);
    assert_eq!(daidalos_struct::case_names(&app.doc)[3], "特別");
    // 名前でケースを選べる
    app.run_line(r#"cmd struct.view {"case": "特別"}"#).unwrap();
    assert_eq!(app.struct_view.lock().unwrap().case, 3);
    // プリセット(標準 + 終局)は 4 ケース
    app.run_line(r#"cmd struct.frame {"preset": "標準+終局(1.25G+1.5P)"}"#)
        .unwrap();
    wait(&mut app);
    assert_eq!(
        daidalos_struct::case_names(&app.doc).last().unwrap(),
        "短期 終局 1.25G+1.5P"
    );
    // 変形図: 倍率を上げると、無変形の骨組より線の端が動く量が増える
    let len = |k: f64| {
        let (l, _) = daidalos_struct::deformed(&app.doc, 1, k, None);
        assert!(l.len() > 100, "{}", l.len());
        l.iter().map(|(a, b, _)| (a[2] - b[2]).abs()).sum::<f64>()
    };
    assert!((len(200.0) - len(0.0)).abs() > 1e-3);
    assert!(daidalos_struct::auto_deform_scale(&app.doc, 1) >= 1.0);
}
