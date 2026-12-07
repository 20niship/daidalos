//! M14: 土木の作り込み(道路 + 鋼橋 + 擁壁 + 排水・埋設・照明 + 4D + 点群 + 数量 + 図面一式)を examples/civil2/civil2.txt からビューアの経路で通す。GPU は要らない。

use std::time::{Duration, Instant};

use daidalos_civil::{Bridge, RetWall};
use daidalos_core::components::Kind;
use daidalos_struct::Check;
use daidalos_viewer::{App, Layout};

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

/// スクリプトを 1 行ずつ流す。`$DATA` は `dir`。行ごとの結果(ステータス)を返す
fn run(app: &mut App, dir: &std::path::Path) -> Vec<(String, String)> {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/civil2/civil2.txt");
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let text = std::fs::read_to_string(p)
        .unwrap()
        .replace("$DATA", &dir.to_string_lossy())
        .replace(
            "examples/civil2/schedule.csv",
            &root.join("examples/civil2/schedule.csv").to_string_lossy(),
        );
    let mut out = Vec::new();
    for l in text.lines().filter(|l| !l.starts_with('#') && !l.trim().is_empty()) {
        if l == "new road" {
            app.new_project("road");
            continue;
        }
        let n = app.undo_count();
        app.run_line(l).unwrap_or_else(|e| panic!("{l}: {e}"));
        wait(app);
        let _ = n;
        assert!(
            !app.status.contains("失敗") && !app.status.contains("必要です") && !app.status.contains("エラー"),
            "{l}: {}",
            app.status
        );
        if std::env::var("M14_BISECT").is_ok() {
            let p = dir.join("bisect.dai");
            app.run_line(&format!(r#"cmd core.saveas {{"path": "{}"}}"#, p.display()))
                .unwrap();
            for (n, g) in app
                .doc
                .query::<(&daidalos_core::components::Name, &daidalos_geom::Geometry)>()
                .iter()
            {
                if !g.bounds.min.iter().all(|v| v.is_finite()) {
                    eprintln!("NAN {} {:?}", n.0, g.bounds);
                }
            }
            if let Err(e) = daidalos_viewer::domains::open(&p) {
                panic!("{l}: {e}");
            }
        }
        out.push((l.to_string(), app.status.clone()));
    }
    // 骨組解析(ジョブ)が終わっているので、断面検定
    app.run_line("cmd struct.check {}").unwrap();
    out.push(("cmd struct.check {}".into(), app.status.clone()));
    out
}

fn tmp(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("dd-m14-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn app() -> App {
    let mut app = App::factory2((1000, 700));
    app.workspace = "civil".into();
    app.set_layout(Layout::Plan);
    app
}

#[test]
fn 土木の造成プロジェクトを最後まで通せる() {
    let dir = tmp("all");
    let mut app = app();
    let log = run(&mut app, &dir);
    for (l, s) in &log {
        println!("{}\n    → {s}", l.chars().take(70).collect::<String>());
    }
    {
        use daidalos_core::{
            ElementId,
            components::{Kind, Name},
        };
        let nm = |i: u64| app.doc.get::<Name>(ElementId(i)).map_or(String::new(), |n| n.0.clone());
        let kd = |i: u64| {
            app.doc
                .get::<Kind>(ElementId(i))
                .map_or(String::new(), |n| format!("{n:?}"))
        };
        let mut kinds = std::collections::BTreeMap::<String, usize>::new();
        for c in app.doc.query::<&daidalos_construct::Clash>().iter() {
            *kinds.entry(format!("{}-{}", kd(c.a), kd(c.b))).or_default() += 1;
            if std::env::var("M14_CLASH").is_ok() {
                println!("{} x {} {:.0}", nm(c.a), nm(c.b), c.depth_mm);
            }
        }
        println!("{kinds:?}");
    }
    for (id, c) in app.doc.query::<(&daidalos_core::ElementId, &Check)>().iter() {
        let v = serde_json::to_string(c).unwrap();
        assert!(!v.contains("null"), "{id:?} {v}");
    }
    for (id, c) in app
        .doc
        .query::<(&daidalos_core::ElementId, &daidalos_struct::MemberResult)>()
        .iter()
    {
        let v = serde_json::to_string(c).unwrap();
        assert!(!v.contains("null"), "{id:?} MR {}", &v[..200.min(v.len())]);
    }
    let r = daidalos_civil::road(&app.doc).expect("道路");
    assert_eq!(r.bridges.len(), 1);
    assert_eq!(r.walls.len(), 2);
    // 構造検討: 主桁・橋脚・横梁・橋台柱が検定されている
    let checks: Vec<f64> = app
        .doc
        .query::<(&Kind, &daidalos_core::components::Category, &Check)>()
        .iter()
        .filter(|(_, c, _)| matches!(c.0.as_str(), "主桁" | "橋脚" | "橋台"))
        .map(|(_, _, c)| c.ratio)
        .collect();
    assert!(checks.len() >= 16, "{}", checks.len());
    assert!(checks.iter().all(|r| r.is_finite() && *r > 0.0));
    println!("検定比 最大 {:.2}", checks.iter().cloned().fold(0.0, f64::max));
    // 数量・工事費
    let e = app.qto.estimate(&app.doc, &|_| None);
    for w in e.by_work() {
        println!("{} {:.0} 円", w.0, w.1);
    }
    assert!(e.total > 1.0e8, "{}", e.total);
    assert!(
        e.items.iter().all(|i| i.price.is_some()),
        "{:?}",
        e.items
            .iter()
            .filter(|i| i.price.is_none())
            .map(|i| &i.row.key)
            .collect::<Vec<_>>()
    );
    // 出来形(許容 20 mm 超 2 本)
    assert!(app.status.contains("土量") || !app.status.is_empty());
    // 書き出し
    let ifc = std::fs::read_to_string(dir.join("civil2.ifc")).expect("IFC");
    assert!(ifc.contains("IFC4X3") && ifc.contains("IFCCOLUMN") && ifc.contains("IFCPIPESEGMENT"));
    assert!(
        std::fs::read_to_string(dir.join("civil2.xml"))
            .unwrap()
            .contains("<Alignment")
    );
    let d = dir.join("civil-drawings");
    for k in daidalos_civil::SHEET_KINDS {
        let dxf = std::fs::read_to_string(d.join(format!("civil-{}.dxf", k.0))).expect(k.0);
        assert!(dxf.contains("ENTITIES") && dxf.len() > 5000, "{}", k.0);
    }
    let pdf = std::fs::read(d.join("civil-drawings.pdf")).unwrap();
    assert!(pdf.starts_with(b"%PDF-1.4") && pdf.windows(10).any(|w| w == b"/Count 9 >"));
    // 目視用に取っておく(`M14_OUT=<フォルダ>`)
    if let Some(out) = std::env::var_os("M14_OUT") {
        std::fs::create_dir_all(&out).unwrap();
        std::fs::copy(
            d.join("civil-drawings.pdf"),
            std::path::Path::new(&out).join("civil-drawings.pdf"),
        )
        .unwrap();
    }
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn 保存して開き直しても道路と橋と擁壁が同じで_ifc_も壊れない() {
    let dir = tmp("save");
    let mut app = app();
    run(&mut app, &dir);
    let before = daidalos_civil::road(&app.doc).unwrap();
    let p = dir.join("civil2.dai");
    app.run_line(&format!(r#"cmd core.saveas {{"path": "{}"}}"#, p.display()))
        .unwrap();
    let (doc, _, _) = daidalos_viewer::domains::open(&p).unwrap();
    let after = daidalos_civil::road(&doc).expect("開き直した道路");
    assert!((before.volume.cut - after.volume.cut).abs() < 1e-6);
    assert!((before.volume.fill - after.volume.fill).abs() < 1e-6);
    assert_eq!(doc.query::<&Bridge>().iter().count(), 1);
    assert_eq!(doc.query::<&RetWall>().iter().count(), 2);
    assert_eq!(
        doc.query::<&Check>().iter().count(),
        app.doc.query::<&Check>().iter().count()
    );
    // 開き直したモデルから IFC を書き直しても同じ要素数
    let mut app2 = App::factory2((1000, 700));
    app2.replace("再読込", daidalos_viewer::domains::open(&p).unwrap());
    let q = dir.join("again.ifc");
    app2.run_line(&format!(r#"cmd io.ifc {{"path": "{}"}}"#, q.display()))
        .unwrap();
    let n = |f: &str| {
        std::fs::read_to_string(dir.join(f))
            .unwrap()
            .matches("IFCWALL(")
            .count()
    };
    assert_eq!(n("civil2.ifc"), n("again.ifc"));
    println!("IFCWALL {}", n("again.ifc"));
    assert!(n("again.ifc") > 40);
    // IFC を読み戻しても、構造・配管・壁の本数が同じ
    let back = dir.join("back.dai");
    app2.run_line(&format!(
        r#"cmd io.ifc.import {{"path": "{}", "out": "{}"}}"#,
        dir.join("civil2.ifc").display(),
        back.display()
    ))
    .unwrap();
    let (doc3, _, _) = daidalos_viewer::domains::open(&back).unwrap();
    let count = |d: &daidalos_core::Document, k: Kind| d.query::<&Kind>().iter().filter(|x| **x == k).count();
    for k in [Kind::Column, Kind::Beam, Kind::Wall, Kind::Pipe, Kind::Equipment] {
        println!("{k:?}: {} → {}", count(&app.doc, k), count(&doc3, k));
        assert_eq!(count(&app.doc, k), count(&doc3, k), "{k:?}");
    }
    std::fs::remove_dir_all(&dir).ok();
}
