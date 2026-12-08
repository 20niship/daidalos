//! 木造 2 階建て住宅(examples/house/house.txt)を作り、各ドメインの結果・保存・IFC・図面を検査する。
//! GPU は要らない(モデルと計算だけ)。

use std::path::PathBuf;

use daidalos_core::components::{Kind, Name};
use daidalos_viewer::App;

fn script() -> String {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/house/house.txt");
    std::fs::read_to_string(p)
        .expect("house.txt")
        .replace(
            "$DATA",
            &std::env::temp_dir().join("daidalos-house-test").to_string_lossy(),
        )
        .replace(
            "examples/house/",
            concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/house/"),
        )
}

/// 台本を 1 行ずつ流す。失敗したコマンドは一覧で返す
pub fn build(app: &mut App) -> Vec<String> {
    let mut errs = Vec::new();
    for l in script()
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
    {
        if let Err(e) = app.run_line(l) {
            errs.push(e);
        } else if [
            "struct.walls",
            "struct.timber",
            "mep.",
            "el.board",
            "qto.price",
            "con.",
            "env.",
            "arch.rebar",
        ]
        .iter()
        .any(|k| l.contains(k))
        {
            eprintln!("{}: {}", l.split(' ').nth(1).unwrap_or(""), app.status);
        }
    }
    errs
}

fn count(app: &App, k: Kind) -> usize {
    app.doc.query::<&Kind>().iter().filter(|x| **x == k).count()
}

#[test]
fn house_builds_without_errors() {
    let mut app = App::factory2((800, 500));
    let errs = build(&mut app);
    assert!(errs.is_empty(), "{errs:#?}");
    assert!(count(&app, Kind::Wall) > 40);
    assert!(count(&app, Kind::Column) > 60);
    assert_eq!(count(&app, Kind::Stair), 1);
    let geo = app
        .doc
        .query::<(&Kind, &daidalos_geom::Geometry)>()
        .iter()
        .filter(|(k, _)| **k == Kind::Wall)
        .count();
    assert!(geo > 40, "壁の形状が出ていない: {geo}");
    let names = |id: u64| {
        app.doc
            .get::<Name>(daidalos_core::ElementId(id))
            .map_or(id.to_string(), |n| n.0.clone())
    };
    for c in app.doc.query::<&daidalos_mep::MepClash>().iter() {
        eprintln!(
            "MEPCLASH {} x {} {:.0}mm {}",
            names(c.a),
            names(c.b),
            c.depth_mm,
            c.state
        );
    }
    for (id, b) in app
        .doc
        .query::<(&daidalos_core::ElementId, &daidalos_elec::Branch)>()
        .iter()
    {
        if !b.ok {
            eprintln!("BRANCH NG {:?} {}", id, serde_json::to_string(b).unwrap_or_default());
        }
    }
    for (id, b) in app
        .doc
        .query::<(&daidalos_core::ElementId, &daidalos_struct::TimberCheck)>()
        .iter()
    {
        if !b.ok {
            eprintln!(
                "TIMBER NG {} {:.2}/{:.2}/{:.2} span {:.2}",
                names(id.0),
                b.ratio_b,
                b.ratio_s,
                b.ratio_d,
                b.span
            );
        }
    }
    let kind = |id: u64| {
        app.doc
            .get::<Kind>(daidalos_core::ElementId(id))
            .map_or("?".to_string(), |k| format!("{k:?}"))
    };
    let mut pairs: std::collections::BTreeMap<String, usize> = Default::default();
    for c in app.doc.query::<&daidalos_construct::Clash>().iter() {
        *pairs.entry(format!("{}-{}", kind(c.a), kind(c.b))).or_default() += 1;
        if c.depth_mm > 0.0 {
            eprintln!("CCLASH {} x {} {:.0}", names(c.a), names(c.b), c.depth_mm);
        }
    }
    eprintln!("CCLASH pairs {pairs:?}");
    let bad: Vec<String> = app
        .doc
        .query::<(&Name, &Kind, &daidalos_geom::Geometry)>()
        .iter()
        .filter(|(_, _, g)| {
            let b = g.bounds;
            !(0..3).all(|i| b.min[i].is_finite() && b.max[i] >= b.min[i]) || b.max[0] - b.min[0] > 50.0
        })
        .map(|(n, k, g)| format!("{} {k:?} {:?}", n.0, g.bounds))
        .collect();
    assert!(bad.is_empty(), "{bad:#?}");
}

/// 数量ルールは examples/house/qto_rules.json(データ)から読む。ドメインのコードには住宅の名前も単価もない
#[test]
fn house_の数量は規則表から出て_全項目に単価がある() {
    let mut app = App::factory2((800, 500));
    let errs = build(&mut app);
    assert!(errs.is_empty(), "{errs:#?}");
    let e = app.qto.estimate(&app.doc, &|_| None);
    let q = |k: &str| e.items.iter().find(|i| i.row.key == k).map(|i| i.row.qty);
    assert!(q("floor.total").is_some_and(|a| a > 100.0), "延べ床面積");
    for k in [
        "wood.column",
        "wood.beam",
        "found.concrete",
        "ext.siding",
        "int.wall",
        "roof.hip",
        "stair",
        "elec.wire",
    ] {
        assert!(q(k).is_some_and(|v| v > 0.0), "{k} が拾えていない");
    }
    assert!(
        e.items.iter().all(|i| i.price.is_some()),
        "単価のない項目: {:?}",
        e.items
            .iter()
            .filter(|i| i.price.is_none())
            .map(|i| &i.row.key)
            .collect::<Vec<_>>()
    );
    assert!(e.floor_area > 100.0 && e.total > 1e6);
}
