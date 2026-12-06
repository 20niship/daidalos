//! M10: 設備(ダクトのサイズ・圧損・干渉・自動ルーティング)と電気(負荷・ケーブル・短絡・協調・結線図)を、ビューアの経路で通す。GPU は要らない。

use daidalos_core::components::Kind;
use daidalos_elec::{Circuit, CircuitCalc, LightResult};
use daidalos_mep::{DuctCalc, HvacLoad, MepClash, Terminal};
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
        app.run_line(l).unwrap();
    }
}

fn mep_app() -> App {
    let mut app = App::factory2((1000, 700));
    app.workspace = "mep".into();
    app.set_layout(Layout::Plan);
    script(&mut app, "m10_mep.txt");
    app
}

#[test]
fn ダクトを等摩擦法でサイズ決めし_圧損と構造との干渉_2_件が出る() {
    let app = mep_app();
    // 21,600 m³/h の幹線: 風速 10 m/s 以下・辺の比 4 以下・摩擦 1 Pa/m 前後
    let a = daidalos_mep::analyze(&app.doc, "SA-1");
    assert_eq!(a.flow, 21600.0);
    assert_eq!(a.rows[0].flow, 21600.0);
    for r in &a.rows {
        assert!(
            r.velocity <= 10.0 + 1e-9,
            "区間 {} {}: {} m/s",
            r.no,
            r.size,
            r.velocity
        );
    }
    let s = &a.net.segs[a.rows[0].seg];
    assert!(s.w >= s.h && s.w / s.h <= 4.0 + 1e-9, "{}", s.size_text());
    assert!((0.6..=1.2).contains(&a.rows[0].friction), "{} Pa/m", a.rows[0].friction);
    // 圧損: 直管 + 継手 + 吹出口。機器の機外静圧 450 Pa に収まる
    assert!(a.path_dp > 80.0 && a.path_dp < 300.0, "{}", a.path_dp);
    assert!(a.esp_req <= a.esp_avail, "{} > {}", a.esp_req, a.esp_avail);
    assert_eq!(app.doc.query::<&DuctCalc>().iter().count(), 17);
    // 干渉: 梁にめり込む枝 2 本
    let mut d: Vec<f64> = app.doc.query::<&MepClash>().iter().map(|c| c.depth_mm).collect();
    d.sort_by(f64::total_cmp);
    assert_eq!(d.len(), 2, "{}", app.status);
    assert!(d[0] > 50.0 && d[1] < 200.0, "{d:?}");
    eprintln!(
        "干渉の深さ(mm): {d:?}、最遠経路 {:.0} Pa、必要機外静圧 {:.0} Pa",
        a.path_dp, a.esp_req
    );
}

#[test]
fn 自動ルーティングは構造を避けて干渉を増やさず_undo_で戻り_負荷計算は設備の発熱を使う() {
    let mut app = mep_app();
    let ducts = |app: &App| app.doc.query::<&Kind>().iter().filter(|k| **k == Kind::Duct).count();
    let n0 = ducts(&app);
    for l in [
        r#"cmd mep.terminal {"role": "ahu", "x": -38, "y": -5, "z": 10.9, "system": "SA-2", "esp": 300}"#,
        r#"cmd mep.terminal {"role": "supply", "x": 32, "y": -15, "z": 10.9, "flow": 3000, "system": "SA-2"}"#,
        r#"cmd mep.terminal {"role": "supply", "x": -20, "y": -14, "z": 10.4, "flow": 3000, "system": "SA-2"}"#,
    ] {
        app.run_line(l).unwrap();
    }
    let undo0 = app.undo_count();
    app.run_line(r#"cmd mep.route {"system": "SA-2"}"#).unwrap();
    assert!(app.status.contains("自動ルーティング"), "{}", app.status);
    assert_eq!(app.undo_count(), undo0 + 1, "ルーティングは 1 つの Undo");
    assert!(ducts(&app) > n0 + 2);
    app.run_line("cmd mep.size").unwrap();
    app.run_line("cmd mep.clash").unwrap();
    let live = app
        .doc
        .query::<&MepClash>()
        .iter()
        .filter(|c| c.state != "解決")
        .count();
    assert_eq!(live, 2, "ルーティングした経路は構造に当たらない: {}", app.status);
    let a = daidalos_mep::analyze(&app.doc, "SA-2");
    assert_eq!(a.net.detached.len(), 0, "{:?}", a.net.detached);
    assert_eq!(a.flow, 6000.0);
    // Undo(clash・size・route の順に戻す)でルーティング前に戻る
    while app.undo_count() > undo0 {
        app.run_line("key Ctrl Z").unwrap();
    }
    assert_eq!(ducts(&app), n0);

    // 干渉を確認済みにする
    let id = app
        .doc
        .query::<(&daidalos_core::ElementId, &MepClash)>()
        .iter()
        .next()
        .map(|x| x.0.0)
        .unwrap();
    app.run_line(&format!(r#"cmd mep.clash {{"state": "確認済み", "target": {id}}}"#))
        .unwrap();
    assert_eq!(
        app.doc
            .query::<&MepClash>()
            .iter()
            .filter(|c| c.state == "確認済み")
            .count(),
        1
    );

    // 空調負荷: 設備の消費電力(回路)から発熱を取る
    app.run_line("cmd mep.load").unwrap();
    let h = app.doc.query::<&HvacLoad>().iter().next().cloned().expect("負荷");
    let kw: f64 = app.doc.query::<&Circuit>().iter().map(|c| c.kw).sum();
    assert!(
        (h.equipment_kw - kw * 0.6).abs() < 1e-6,
        "{} vs {}",
        h.equipment_kw,
        kw * 0.6
    );
    assert!(h.flow_m3h > 20_000.0, "{}", h.flow_m3h);
    // 系統図に切り替わり、もう一度で平面図に戻る
    app.run_line("cmd mep.system").unwrap();
    assert_eq!(app.sheet_kind.as_deref(), Some("mep:system"));
    assert!(daidalos_mep::system_sheet(&app.doc).is_some_and(|v| v.len() > 100));
    app.run_line("cmd mep.system").unwrap();
    assert_eq!(app.sheet_kind, None);
}

#[test]
fn 設備と電気の要素は保存して開き直しても残る() {
    let mut app = mep_app();
    script(&mut app, "m10_elec.txt");
    let (t, c, k, e) = (
        app.doc.query::<&Terminal>().iter().count(),
        app.doc.query::<&MepClash>().iter().count(),
        app.doc.query::<&DuctCalc>().iter().count(),
        app.doc.query::<&CircuitCalc>().iter().count(),
    );
    assert!(t == 9 && c == 2 && k == 17 && e == 14, "{t} {c} {k} {e}");
    let file = std::env::temp_dir().join("dd-m10-save.dai");
    let _ = std::fs::remove_file(&file);
    app.run_line(&format!(r#"cmd core.saveas {{"path": "{}"}}"#, file.display()))
        .unwrap();
    let mut b = App::factory2((1000, 700));
    b.run_line(&format!(r#"cmd core.open {{"path": "{}"}}"#, file.display()))
        .unwrap();
    assert_eq!(b.doc.query::<&Terminal>().iter().count(), t, "{}", b.status);
    assert_eq!(b.doc.query::<&MepClash>().iter().count(), c);
    assert_eq!(b.doc.query::<&DuctCalc>().iter().count(), k);
    assert_eq!(b.doc.query::<&CircuitCalc>().iter().count(), e);
    assert_eq!(b.doc.query::<&Circuit>().iter().count(), 14);
}

#[test]
fn 電気は工場の設備から回路を集計し_設備を足すと回路と負荷率が更新される() {
    let mut app = App::factory2((1000, 700));
    app.workspace = "elec".into();
    app.set_layout(Layout::Plan);
    assert_eq!(app.doc.query::<&Circuit>().iter().count(), 14);
    let before = daidalos_elec::distribution(&app.doc);
    let lf0: Vec<f64> = before
        .groups
        .iter()
        .map(|g| g.load_factor(before.utility.demand))
        .collect();
    script(&mut app, "m10_elec.txt");
    assert!(app.status.contains("保護協調"), "{}", app.status);
    assert_eq!(app.doc.query::<&CircuitCalc>().iter().count(), 14);
    assert!(
        app.doc
            .query::<&CircuitCalc>()
            .iter()
            .all(|c| c.vd_pct <= 2.0 + 1e-9 && c.ampacity >= c.at)
    );
    // 設備を 1 台足す → 回路 15、変圧器の負荷が増える
    app.run_line(r#"cmd fac.place {"catalog": "press-200t", "x": -35, "y": -5}"#)
        .unwrap();
    assert_eq!(app.doc.query::<&Circuit>().iter().count(), 15, "{}", app.status);
    let after = daidalos_elec::distribution(&app.doc);
    assert_eq!(after.circuits(), 15);
    assert!(after.kw() > before.kw() + 44.0);
    // 負荷率の合計(変圧器が自動で決まる場合は台数・容量も変わりうる)が、追加した分だけ増える
    let tot = |d: &daidalos_elec::Dist| d.groups.iter().map(|g| g.demand_kva(d.utility.demand)).sum::<f64>();
    assert!(tot(&after) > tot(&before) + 30.0);
    assert!(!lf0.is_empty());
}

#[test]
fn 単線結線図_協調図_照度分布と盤リストが出る() {
    let mut app = App::factory2((1000, 700));
    app.workspace = "elec".into();
    app.set_layout(Layout::Plan);
    app.run_line("cmd el.sld").unwrap();
    assert_eq!(app.sheet_kind.as_deref(), Some("elec:sld"));
    assert!(daidalos_elec::sheet(&app.doc, "sld").is_some_and(|v| v.len() > 300));
    app.run_line("cmd el.coord").unwrap();
    assert!(daidalos_elec::sheet(&app.doc, "coord:0").is_some_and(|v| v.len() > 200));
    app.run_line("cmd el.light").unwrap();
    assert_eq!(app.doc.query::<&LightResult>().iter().count(), 1, "{}", app.status);
    let p = std::env::temp_dir().join("dd-m10-panel.xlsx");
    app.run_line(&format!(r#"cmd el.panel {{"path": {:?}}}"#, p.to_string_lossy()))
        .unwrap();
    assert!(std::fs::metadata(&p).unwrap().len() > 1000, "{}", app.status);
}
