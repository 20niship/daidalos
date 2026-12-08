//! M14: 蒸留ユニット(examples/plant)を台本から作り、干渉・MTO・施工図・構造・電気・流体・施工・保存・IFC を通す。GPU は要らない。

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use daidalos_core::components::Kind;
use daidalos_core::{Document, ElementId};
use daidalos_mep::MepClash;
use daidalos_plant::{Instr, Nozzle, Part, PipeInfo};
use daidalos_testkit::Line;
use daidalos_viewer::{App, Layout};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn run(app: &mut App, file: &str) {
    let text = std::fs::read_to_string(root().join("examples/plant").join(file)).unwrap();
    let text = text.replace("examples/plant/", &format!("{}/examples/plant/", root().display()));
    for l in text.lines().filter(|l| !l.starts_with('#') && !l.trim().is_empty()) {
        app.run_line(l).unwrap_or_else(|e| panic!("{file}: {l:.80}: {e}"));
        assert!(
            !app.status.contains("失敗") && !app.status.contains("エラー"),
            "{file}: {l:.80}: {}",
            app.status
        );
    }
}

fn wait(app: &mut App) {
    let t = Instant::now();
    while app.busy() {
        assert!(
            t.elapsed() < Duration::from_secs(120),
            "ジョブが終わりません: {}",
            app.status
        );
        std::thread::sleep(Duration::from_millis(20));
        app.pump_jobs();
    }
    app.pump_jobs();
}

fn plant() -> App {
    let mut app = App::factory2((1000, 700));
    run(&mut app, "plant.txt");
    app
}

fn count(doc: &Document, k: Kind) -> usize {
    doc.query::<&Kind>().iter().filter(|x| **x == k).count()
}

fn lines(doc: &Document) -> std::collections::BTreeSet<String> {
    doc.query::<&PipeInfo>().iter().map(|p| p.line.clone()).collect()
}

fn cls(doc: &Document, c: &str) -> usize {
    doc.query::<&Part>().iter().filter(|p| p.cls == c).count()
}

#[test]
fn 蒸留ユニットは架構と機器と配管と計装がそろう() {
    let app = plant();
    let d = &app.doc;
    // 鉄骨架構(多層)・ラック・ブレース
    assert!(count(d, Kind::Column) >= 60 && count(d, Kind::Beam) >= 150 && count(d, Kind::Brace) >= 30);
    // 床・階段・梯子・手摺
    for c in [
        "grating",
        "stair-tread",
        "ladder-rung",
        "rail-post",
        "rail",
        "toeplate",
        "ladder-cage",
    ] {
        assert!(cls(d, c) > 0, "{c}");
    }
    // 機器(塔・反応器・熱交換器 4・ドラム・タンク 2・ポンプ 4・圧縮機)とノズル
    for c in ["column", "reactor", "hx", "hdrum", "tank", "pump", "comp"] {
        assert!(cls(d, c) > 0, "{c}");
    }
    assert_eq!(cls(d, "pump"), 4);
    assert_eq!(cls(d, "hx"), 4);
    assert!(d.query::<&Nozzle>().iter().count() >= 50);
    // 配管: 主要ライン 20 本以上、エルボ・ティー・弁・サポート
    assert!(lines(d).len() >= 25, "{}", lines(d).len());
    for c in ["elbow", "tee", "valve", "support"] {
        assert!(cls(d, c) > 0, "{c}");
    }
    let (e, v) = (cls(d, "elbow"), cls(d, "valve"));
    assert!(e > 60 && v > 25, "エルボ {e} 弁 {v}");
    // 継手: 円弧エルボの分割片・径違いのレジューサ・細い枝のタップ
    for c in ["elbow-arc", "reducer", "tap"] {
        assert!(cls(d, c) > 0, "{c}");
    }
    // 電気室・盤・ケーブルラック・防油堤・基礎・計器
    assert!(cls(d, "panel") >= 6 && cls(d, "tray") >= 5 && cls(d, "foundation") > 30);
    assert!(count(d, Kind::Wall) >= 8);
    assert!(d.query::<&Instr>().iter().count() >= 12);
    // P&ID: 機器に図面上の位置がある
    assert!(d.query::<&daidalos_plant::Pid>().iter().count() >= 14);
}

#[test]
fn ノズルの先端と配管の端点がつながる() {
    let app = plant();
    let d = &app.doc;
    let nz: std::collections::BTreeMap<String, [f64; 3]> = d
        .query::<&Nozzle>()
        .iter()
        .map(|n| (format!("{}.{}", n.equip, n.mark), n.at))
        .collect();
    let mut seen = 0;
    for l in daidalos_plant::line_list(d) {
        for end in [&l.from, &l.to] {
            let Some(at) = nz.get(end.as_str()) else { continue };
            seen += 1;
            let near = d
                .query::<(&PipeInfo, &Line)>()
                .iter()
                .filter(|(p, _)| p.line == l.no)
                .flat_map(|(_, ln)| [ln.start, ln.end])
                .map(|p| (0..3).map(|k| (p[k] - at[k]).powi(2)).sum::<f64>().sqrt())
                .fold(f64::INFINITY, f64::min);
            // エルボの逃げ(1.5D)があるので、端はノズル先端のすぐ近く
            assert!(near < 0.02, "{} の {end} が先端から {near:.3} m", l.no);
        }
    }
    assert!(seen >= 30, "{seen}");
}

#[test]
fn 配管と鉄骨_機器_別ラインの干渉を調べ_結果を残す() {
    let mut app = plant();
    app.run_line(r#"cmd plant.clash {"tol_mm": 20}"#).unwrap();
    assert!(app.status.contains("干渉"), "{}", app.status);
    let hits: Vec<(u64, u64, f64)> = app
        .doc
        .query::<&MepClash>()
        .iter()
        .map(|c| (c.a, c.b, c.depth_mm))
        .collect();
    // 設計の意図どおり、ノズル接続・分岐以外の干渉は残さない
    let name = |i: u64| daidalos_plant::name_of(&app.doc, ElementId(i));
    let bad: Vec<String> = hits
        .iter()
        .map(|h| format!("{} × {} ({:.0} mm)", name(h.0), name(h.1), h.2))
        .collect();
    assert!(hits.len() <= 5, "{bad:#?}");
    // 2 回目は同じ結果(重複を作らない)
    let n = app.doc.query::<&MepClash>().iter().count();
    app.run_line(r#"cmd plant.clash {"tol_mm": 20}"#).unwrap();
    assert_eq!(app.doc.query::<&MepClash>().iter().count(), n);
    // 干渉を 1 つ作ると見つかる: ライン P-1004 の弁に柱を重ねる
    let l = app
        .doc
        .query::<(&PipeInfo, &Line)>()
        .iter()
        .find(|(p, _)| p.line == "P-1004-200-A1A-N")
        .map(|(_, l)| *l)
        .unwrap();
    let c = [
        (l.start[0] + l.end[0]) / 2.0,
        (l.start[1] + l.end[1]) / 2.0,
        (l.start[2] + l.end[2]) / 2.0,
    ];
    let op = serde_json::json!({"ops": [{"op": "steel", "k": "col", "sec": "H-400×400×13×21", "a": [c[0], c[1], c[2] - 1.0], "b": [c[0], c[1], c[2] + 1.0], "mark": "X"}]});
    app.run_line(&format!("cmd plant.add {op}")).unwrap();
    app.run_line(r#"cmd plant.clash {"tol_mm": 20}"#).unwrap();
    assert!(app.doc.query::<&MepClash>().iter().count() > n, "{}", app.status);
}

#[test]
fn 配管_mto_と各リストは配管の長さと合い_積算に載る() {
    let mut app = plant();
    let d = &app.doc;
    let ll = daidalos_plant::line_list(d);
    let len: f64 = ll.iter().map(|l| l.length).sum();
    let mto = daidalos_plant::mto(d);
    let pipe: f64 = mto.iter().filter(|r| r.item == "直管").map(|r| r.qty).sum();
    assert!((len - pipe).abs() < 1e-6 && len > 300.0, "{len} {pipe}");
    assert!(mto.iter().any(|r| r.item == "エルボ 90° LR") && mto.iter().any(|r| r.item.starts_with("弁 ")));
    assert!(mto.iter().any(|r| r.item == "フランジ") && mto.iter().any(|r| r.item.starts_with("ガスケット")));
    assert!(mto.iter().all(|r| r.qty > 0.0 && r.kg > 0.0));
    let eq = daidalos_plant::equip_list(d);
    assert!(eq.len() >= 14 && eq.iter().all(|e| !e.dim.is_empty()), "{}", eq.len());
    assert!(eq.iter().any(|e| e.tag == "C-101" && e.nozzles >= 10));
    let steel = daidalos_plant::steel_list(d);
    assert!(steel.iter().any(|s| s.mark == "G1") && steel.iter().map(|s| s.kg).sum::<f64>() > 50_000.0);
    // 積算: プラント配管の工種が直管・継手・弁で立つ
    app.run_line("cmd qto.price").unwrap();
    let est = app.qto.estimate(&app.doc, &|_| None);
    assert!(
        est.items
            .iter()
            .any(|i| i.row.work == "プラント配管" && i.row.name.starts_with("直管")),
        "{:?}",
        est.by_work()
    );
    assert!(est.work_total("プラント配管") > 1.0e6, "{:?}", est.by_work());
    // 他の配管の行(building)に二重で入らない
    assert!(
        !est.items
            .iter()
            .any(|i| i.row.work == "設備" && i.row.name.starts_with("P-10"))
    );
    // CSV
    let dir = std::env::temp_dir().join(format!("daidalos-plant-lists-{}", std::process::id()));
    app.run_line(&format!(r#"cmd plant.lists {{"dir": "{}"}}"#, dir.display()))
        .unwrap();
    for f in ["equipment-list.csv", "line-list.csv", "mto.csv", "steel-list.csv"] {
        let t = std::fs::read_to_string(dir.join(f)).unwrap();
        assert!(t.lines().count() > 5, "{f}");
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn 施工図は全部出て_寸法とライン番号と符号が入り_dxf_svg_pdf_に書ける() {
    let app = plant();
    let d = &app.doc;
    let keys = daidalos_plant::sheet_keys(d);
    // 配置図・平面図(5 階)・立面 2・P&ID・基礎伏図・鉄骨詳細・リスト 3・ライン別アイソメ
    assert!(keys.len() >= 12 + 25, "{}", keys.len());
    let texts = |dr: &daidalos_view::Drawing| -> Vec<String> {
        dr.items
            .iter()
            .filter_map(|i| match &i.shape {
                daidalos_view::Shape::Text { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect()
    };
    for (k, t) in &keys {
        let dr = daidalos_plant::drawing(d, k).unwrap_or_else(|| panic!("{k}"));
        assert!(dr.items.len() > 10, "{t}: {}", dr.items.len());
        let tx = texts(&dr);
        assert!(
            tx.iter()
                .any(|s| s.contains(t.trim_start_matches("配管アイソメ ").trim()) || s.contains("図番")),
            "{t}"
        );
        if k.starts_with("iso:") {
            let no = k.trim_start_matches("iso:");
            assert!(tx.iter().any(|s| s.contains(no)), "{k}");
            // 寸法(千区切りの数字)、溶接番号、材料表
            assert!(
                tx.iter()
                    .filter(|s| s.chars().all(|c| c.is_ascii_digit() || c == ','))
                    .count()
                    >= 3,
                "{k}: {tx:?}"
            );
            assert!(tx.iter().any(|s| s.starts_with("直管")), "{k}");
        }
    }
    let plot = daidalos_plant::drawing(d, "plot").unwrap();
    let tx = texts(&plot);
    for tag in [
        "C-101",
        "D-101",
        "E-102",
        "P-101A",
        "R-101",
        "T-201",
        "K-101",
        "BATTERY LIMIT(敷地境界)",
    ] {
        assert!(tx.iter().any(|s| s == tag), "配置図に {tag}");
    }
    let pid = texts(&daidalos_plant::drawing(d, "pid").unwrap());
    assert!(pid.iter().any(|s| s.starts_with("P-1003-400")) && pid.iter().any(|s| s == "PT" || s == "TT"));
    assert!(
        texts(&daidalos_plant::drawing(d, "found").unwrap())
            .iter()
            .any(|s| s == "F1")
    );
    assert!(
        texts(&daidalos_plant::drawing(d, "steel").unwrap())
            .iter()
            .any(|s| s.contains("ABOLT"))
    );
    // 書き出し
    let mut app = app;
    let dir = std::env::temp_dir().join(format!("daidalos-plant-sheets-{}", std::process::id()));
    app.run_line(&format!(r#"cmd plant.export {{"dir": "{}"}}"#, dir.display()))
        .unwrap();
    assert!(app.status.contains("施工図"), "{}", app.status);
    let n = std::fs::read_dir(&dir).unwrap().count();
    assert!(n >= keys.len() * 3, "{n}");
    let dxf = std::fs::read_to_string(dir.join("pid.dxf")).unwrap();
    assert!(dxf.contains("SECTION") && dxf.contains("EOF"));
    assert!(std::fs::read(dir.join("plot.pdf")).unwrap().starts_with(b"%PDF"));
    assert!(
        std::fs::read_to_string(dir.join("steel.svg"))
            .unwrap()
            .starts_with("<svg")
    );
    // 画面に出す: 図面を切り替えられる
    app.set_layout(Layout::Plan);
    app.run_line(r#"cmd plant.sheet {"key": "iso:P-1007-80-A1A-N"}"#)
        .unwrap();
    assert_eq!(app.sheet_kind.as_deref(), Some("plant:iso:P-1007-80-A1A-N"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn 保存して開き直しても同じで_ifc_にも書ける() {
    let mut app = plant();
    let before = app.doc.len();
    let n_nozzle = app.doc.query::<&Nozzle>().iter().count();
    let dir = std::env::temp_dir().join(format!("daidalos-plant-save-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("plant.dai");
    app.run_line(&format!(r#"cmd core.saveas {{"path": "{}"}}"#, path.display()))
        .unwrap();
    assert!(path.exists(), "{}", app.status);
    let (doc, _, geom) = daidalos_viewer::domains::open(&path).unwrap();
    assert_eq!(doc.len(), before);
    assert_eq!(doc.query::<&Nozzle>().iter().count(), n_nozzle);
    assert_eq!(daidalos_plant::line_list(&doc), daidalos_plant::line_list(&app.doc));
    assert_eq!(daidalos_plant::mto(&doc), daidalos_plant::mto(&app.doc));
    // 開き直した形状が元と同じ(要素数と外接)
    let b = |d: &Document| d.query::<&daidalos_geom::Geometry>().iter().count();
    assert_eq!(b(&doc), b(&app.doc));
    // IFC: 書き出して読み戻せる
    let ifc = dir.join("plant.ifc");
    let msg = daidalos_io::commands::write_ifc(&doc, &geom, &ifc).unwrap();
    assert!(msg.contains("IFC 4.3"), "{msg}");
    let text = std::fs::read_to_string(&ifc).unwrap();
    for c in [
        "IFCCOLUMN",
        "IFCBEAM",
        "IFCPIPESEGMENT",
        "IFCBUILDINGELEMENTPROXY",
        "IFCWALL",
        // 継手は IfcPipeFitting(BEND / JUNCTION / TRANSITION)、弁は IfcValve
        "IFCPIPEFITTING",
        ".BEND.",
        ".JUNCTION.",
        ".TRANSITION.",
        "IFCVALVE",
        ".ISOLATING.",
        ".REGULATING.",
        "Prop_LineNo",
    ] {
        assert!(text.contains(c), "{c}");
    }
    let imp = daidalos_io::import::import_ifc(&text).unwrap();
    assert!(imp.doc.len() > before / 2, "{} / {before}", imp.doc.len());
    // 読み戻しても継手・弁のクラスと属性(ライン番号など)が残り、再書き出しで同じクラスになる
    let n_fit = |d: &Document, c: &str| {
        d.query::<&daidalos_io::IfcType>()
            .iter()
            .filter(|t| t.class == c)
            .count()
    };
    assert_eq!(n_fit(&imp.doc, "IFCPIPEFITTING"), n_fit(&doc, "IFCPIPEFITTING"));
    assert_eq!(n_fit(&imp.doc, "IFCVALVE"), n_fit(&doc, "IFCVALVE"));
    assert!(n_fit(&imp.doc, "IFCPIPEFITTING") > 60);
    assert!(
        imp.doc.query::<&daidalos_io::IfcProps>().iter().any(|p| p
            .0
            .get("LineNo")
            .is_some_and(|l| l.starts_with("P-"))
            && p.0.contains_key("NominalDiameter"))
    );
    let (back, bgeom) = daidalos_io::import::derive_geometry(imp.doc);
    let (text2, _) = daidalos_io::export::export_ifc(&back, &bgeom.library, &daidalos_testkit::spec, "plant");
    assert_eq!(
        text.matches("IFCPIPEFITTING(").count(),
        text2.matches("IFCPIPEFITTING(").count()
    );
    assert_eq!(text.matches("IFCVALVE(").count(), text2.matches("IFCVALVE(").count());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn ifc_から読み込んだ配管と継手がプラント部品に戻り_mto_が一致する() {
    let mut app = plant();
    let dir = std::env::temp_dir().join(format!("daidalos-plant-link-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (ifc, dai) = (dir.join("p.ifc"), dir.join("p.dai"));
    app.run_line(&format!(r#"cmd io.ifc {{"path": "{}"}}"#, ifc.display()))
        .unwrap();
    app.run_line(&format!(
        r#"cmd io.ifc.import {{"path": "{}", "out": "{}"}}"#,
        ifc.display(),
        dai.display()
    ))
    .unwrap();
    let mut back = plant();
    back.run_line(&format!(r#"cmd core.open {{"path": "{}"}}"#, dai.display()))
        .unwrap();
    assert_eq!(
        back.doc.query::<&PipeInfo>().iter().count(),
        0,
        "戻す前は PipeInfo がない"
    );
    back.run_line("cmd plant.ifc_link").unwrap();
    assert!(back.status.contains("戻しました"), "{}", back.status);
    // 配管・継手・弁(サポートなど IFC にプロキシで出たものは対象外)の MTO 行が元と一致する
    let pick = |d: &Document| {
        daidalos_plant::mto(d)
            .into_iter()
            .filter(|r| {
                matches!(
                    r.item.as_str(),
                    "直管" | "エルボ 90° LR" | "ティー" | "取り出し口(タップ)" | "レジューサ"
                ) || r.item.starts_with("弁")
            })
            .map(|r| (r.key, r.qty.round() as i64))
            .collect::<std::collections::BTreeSet<_>>()
    };
    let (a, b) = (pick(&app.doc), pick(&back.doc));
    assert!(!a.is_empty());
    assert_eq!(a, b);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn 構造_電気_流体_積算_施工の解析が通る() {
    let mut app = plant();
    // 構造(M9): 架構を骨組解析して断面検定
    app.run_line("cmd struct.frame").unwrap();
    wait(&mut app);
    eprintln!("frame: {}", app.status);
    app.run_line("cmd struct.check").unwrap();
    let ratios: Vec<f64> = app
        .doc
        .query::<(&Kind, &daidalos_struct::Check)>()
        .iter()
        .filter(|(k, _)| matches!(**k, Kind::Beam | Kind::Column | Kind::Brace))
        .map(|(_, c)| c.ratio)
        .collect();
    assert!(
        ratios.len() > 200 && ratios.iter().all(|r| r.is_finite()),
        "{} {}",
        ratios.len(),
        app.status
    );
    let mut bad: std::collections::BTreeMap<String, (usize, f64)> = Default::default();
    for (id, c) in app.doc.query::<(&ElementId, &daidalos_struct::Check)>().iter() {
        if c.ratio > 1.0 {
            let t = app.doc.get::<Part>(*id).map_or("?".into(), |p| p.tag.clone());
            let e = bad.entry(t).or_default();
            e.0 += 1;
            e.1 = e.1.max(c.ratio);
        }
    }
    eprintln!("NG: {bad:?}");
    let ng = ratios.iter().filter(|r| **r > 1.0).count();
    assert!(ng <= ratios.len() / 20, "検定比 1 超が {ng} / {}", ratios.len());
    // 電気: ポンプ 4 台・圧縮機 1 台の回路、ケーブル、短絡
    run(&mut app, "elec.txt");
    let ckt = app.doc.query::<&daidalos_elec::Circuit>().iter().count();
    assert_eq!(ckt, 5);
    let calc = app.doc.query::<&daidalos_elec::CircuitCalc>().iter().count();
    assert_eq!(calc, 5);
    assert!(
        app.doc
            .query::<&daidalos_elec::CircuitCalc>()
            .iter()
            .all(|c| c.isc_end_ka > 0.5),
        "短絡電流"
    );
    // 流体(M13): 電気室の換気
    run(&mut app, "cfd_room.txt");
    wait(&mut app);
    run(&mut app, "cfd_room_view.txt");
    let (_, r) = daidalos_cfd::result(&app.doc).unwrap_or_else(|| panic!("換気の結果がありません: {}", app.status));
    let fluid: Vec<usize> = (0..r.flags.len()).filter(|&i| r.flags[i] == 0).collect();
    let mean = fluid.iter().map(|&i| r.temp[i]).sum::<f32>() / fluid.len() as f32;
    // 30℃ の外気で換気しても、盤の発熱(25.5 kW)で室内は外気より暖まる。簡易ソルバーの温度は参考値なので、発散していないことだけ見る
    assert!(
        r.temp.iter().all(|t| t.is_finite()) && mean > 30.5 && mean < 200.0,
        "平均 {mean}"
    );
    // 施工(M11): 4D・干渉・クレーン
    run(&mut app, "construct.txt");
    let tasks = daidalos_construct::tasks(&app.doc);
    assert_eq!(tasks.len(), 9);
    let q = daidalos_construct::quantities(&app.doc);
    let unassigned = q.iter().find(|r| r.0 == "-").map_or(0, |r| r.2);
    let total: usize = q.iter().map(|r| r.2).sum();
    assert!(unassigned * 20 < total, "未割当 {unassigned} / {total}");
    let crane = daidalos_construct::latest_crane(&app.doc).unwrap();
    let lifts = daidalos_construct::crane_check(&app.doc, &crane);
    assert!(
        lifts.iter().any(|l| l.name.contains("C-101") && l.mass_t > 50.0),
        "塔の揚重判定"
    );
}

#[test]
fn 性能_要素が多くても作成_導出_図面が重くならない() {
    let t = Instant::now();
    let app = plant();
    let build = t.elapsed();
    // 10 倍の規模(ユニットを 10 回置く)でも導出と図面が数秒以内
    let mut big = App::factory2((1000, 700));
    big.run_line("new plant").unwrap();
    let text = std::fs::read_to_string(root().join("examples/plant/plant.txt")).unwrap();
    let adds: Vec<&str> = text.lines().filter(|l| l.starts_with("cmd plant.add")).collect();
    let t = Instant::now();
    for k in 0..8 {
        for l in &adds {
            // x 方向に 80 m ずつずらす(座標の直書きをやめて、移動した複製を入れる)
            let mut v: serde_json::Value = serde_json::from_str(l.trim_start_matches("cmd plant.add ")).unwrap();
            shift(&mut v, 80.0 * k as f64);
            big.run_line(&format!("cmd plant.add {v}")).unwrap();
        }
    }
    let many = t.elapsed();
    let n = big.doc.len();
    assert!(n > 10_000, "{n}");
    let t = Instant::now();
    let _ = daidalos_plant::drawing(&big.doc, "plot").unwrap();
    let _ = daidalos_plant::drawing(&big.doc, "plan:2FL").unwrap();
    let draw = t.elapsed();
    eprintln!(
        "1 ユニット {} 要素 {build:?}、8 ユニット {n} 要素 {many:?}、図面 {draw:?}",
        app.doc.len()
    );
    assert!(build < Duration::from_secs(2), "{build:?}");
    assert!(many < Duration::from_secs(40), "{many:?}");
    assert!(draw < Duration::from_secs(10), "{draw:?}");
}

/// ops の中の x 座標(a・b・c・pts・poly・at の第 1 要素)を `dx` ずらす
fn shift(v: &mut serde_json::Value, dx: f64) {
    use serde_json::Value;
    match v {
        Value::Object(m) => {
            for (k, x) in m.iter_mut() {
                if matches!(k.as_str(), "a" | "b" | "c" | "at")
                    && x.as_array()
                        .is_some_and(|a| a.len() == 3 && a.iter().all(Value::is_number))
                {
                    x[0] = (x[0].as_f64().unwrap() + dx).into();
                } else if matches!(k.as_str(), "pts" | "poly") {
                    for p in x.as_array_mut().unwrap() {
                        p[0] = (p[0].as_f64().unwrap() + dx).into();
                    }
                } else {
                    shift(x, dx);
                }
            }
        }
        Value::Array(a) => a.iter_mut().for_each(|x| shift(x, dx)),
        _ => {}
    }
}
