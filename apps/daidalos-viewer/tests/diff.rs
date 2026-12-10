//! モデル比較: 住宅の 2 つの版(旧・新)を作り、差分の分類・統計・図面・シーンへの色の反映を検査する。
//! `DAIDALOS_DIFF_OUT=<dir>` を付けると、旧・新・フロア別の .dai をそこへも書く(画面確認の素材)。

use daidalos_core::components::{Kind, Name};
use daidalos_diff::Status;
use daidalos_viewer::{App, repo};

fn unique_dir() -> std::path::PathBuf {
    let n = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let d = std::env::temp_dir().join(format!("daidalos-diff-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn id_of(app: &App, name: &str) -> daidalos_core::ElementId {
    *app.doc
        .query::<(&daidalos_core::ElementId, &Name)>()
        .iter()
        .find(|(_, n)| n.0 == name)
        .unwrap_or_else(|| panic!("{name} がない"))
        .0
}

fn run(app: &mut App, l: &str) {
    app.run_line(l).unwrap_or_else(|e| panic!("{l}: {e}"));
}

/// 旧版(住宅そのまま)を保存し、変更を加えて新版を保存する。(旧, 新)
pub fn make_versions(dir: &std::path::Path) -> (std::path::PathBuf, std::path::PathBuf) {
    let mut app = App::factory2((1200, 800));
    app.open_sample(&repo(), "house").expect("住宅");
    let (v1, v2) = (dir.join("house_v1.dai"), dir.join("house_v2.dai"));
    app.save_project(Some(&v1)).expect("旧版の保存");
    // 壁の移動・削除・追加
    run(&mut app, "select 1F内壁x5.46");
    run(&mut app, r#"cmd core.move {"dx":0.9,"dy":0.0,"dz":0.0}"#);
    run(&mut app, "select 1F内壁y5.46");
    run(&mut app, "cmd core.delete {}");
    run(
        &mut app,
        r#"cmd arch.wall {"name":"1F内壁 新設","x0":0.0,"y0":2.2,"x1":3.64,"y1":2.2,"type":"木内壁","height":2.9,"level":"1FL","category":"内壁","snap":false}"#,
    );
    // 設備の移動
    run(&mut app, "select キッチン");
    run(&mut app, r#"cmd core.move {"dx":0.6,"dy":-0.4,"dz":0.0}"#);
    // 部屋の改名と拡大・柱断面の変更(コマンドにない編集は文書を直接書く)
    let room = id_of(&app, "LDK");
    let col = id_of(&app, "1F管柱 3.64,4.55");
    let doc = app.doc_mut();
    let rd = doc.get::<daidalos_arch::RoomDef>(room).cloned().expect("室");
    let mut tx = doc.begin("比較用の編集");
    tx.set(room, Name("LDK(拡張)".into())).unwrap();
    let mut b = rd.boundary.clone();
    let xmax = b.iter().map(|p| p[0]).fold(f64::MIN, f64::max);
    for p in &mut b {
        if (p[0] - xmax).abs() < 1e-6 {
            p[0] += 0.9;
        }
    }
    tx.set(room, daidalos_arch::RoomDef { boundary: b, ..rd }).unwrap();
    tx.set(col, daidalos_testkit::Section("木-120×120".into())).unwrap();
    tx.commit(daidalos_core::Op::new("test.edit", daidalos_core::Source::Api));
    app.save_project(Some(&v2)).expect("新版の保存");
    (v1, v2)
}

/// 旧版をフロアごとの 2 つのファイルに分ける(下: BF・GL・1FL、上: 2FL・RFL)。通り芯・レベルは両方に残す
pub fn make_floor_files(v1: &std::path::Path, dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    for (file, keep) in [
        ("house_1F.dai", ["BF", "GL", "1FL"].as_slice()),
        ("house_2F.dai", ["2FL", "RFL"].as_slice()),
    ] {
        let mut app = App::factory2((1200, 800));
        app.open_project(v1).expect("旧版");
        let doc = app.doc_mut();
        let level_name = |doc: &daidalos_core::Document, id| {
            doc.get::<daidalos_core::components::Level>(id)
                .and_then(|l| doc.get::<Name>(l.0))
                .map(|n| n.0.clone())
        };
        let drop: Vec<_> = doc
            .query::<(&daidalos_core::ElementId, &daidalos_core::components::Level)>()
            .iter()
            .map(|(i, _)| *i)
            .filter(|i| doc.get::<Kind>(*i) != Some(&Kind::Level))
            .filter(|i| level_name(doc, *i).is_some_and(|n| !keep.contains(&n.as_str())))
            .collect();
        let mut tx = doc.begin("フロアに分ける");
        for i in drop {
            tx.despawn(i).unwrap();
        }
        tx.commit(daidalos_core::Op::new("test.split", daidalos_core::Source::Api));
        let p = dir.join(file);
        app.save_project(Some(&p)).expect("保存");
        out.push(p);
    }
    out
}

#[test]
fn フロアごとの旧版を重ねて比べても同じ差分になる() {
    let dir = unique_dir();
    let (v1, v2) = make_versions(&dir);
    let floors = make_floor_files(&v1, &dir);
    if let Some(out) = std::env::var_os("DAIDALOS_DIFF_OUT") {
        for f in &floors {
            std::fs::copy(f, std::path::Path::new(&out).join(f.file_name().unwrap())).unwrap();
        }
    }
    let mut app = App::factory2((1200, 800));
    app.open_project(&v2).expect("新版");
    let old: Vec<_> = floors.iter().map(|f| App::diff_open_old(f).expect("旧版")).collect();
    app.diff_start(old, "house_1F.dai + house_2F.dai", Default::default());
    let d = &app.diff.as_ref().unwrap().diff;
    let n = |k| d.elem_b(k).or(d.elem_a(k)).unwrap().name.clone();
    assert_eq!(d.removed.iter().map(|k| n(*k)).collect::<Vec<_>>(), ["1F内壁y5.46"]);
    assert!(d.moved.iter().any(|m| n(m.pair.b) == "2F内壁x5.46"), "2F の壁の移動");
    assert!(d.moved.iter().any(|m| n(m.pair.b) == "キッチン"));
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn 住宅の差分を分類して色を載せる() {
    let dir = unique_dir();
    let (v1, v2) = make_versions(&dir);
    if let Some(out) = std::env::var_os("DAIDALOS_DIFF_OUT") {
        std::fs::create_dir_all(&out).unwrap();
        for f in [&v1, &v2] {
            std::fs::copy(f, std::path::Path::new(&out).join(f.file_name().unwrap())).unwrap();
        }
    }
    let mut app = App::factory2((1200, 800));
    app.open_project(&v2).expect("新版を開く");
    let old = App::diff_open_old(&v1).expect("旧版を開く");
    app.diff_start(vec![old], "house_v1.dai", Default::default());
    let s = app.diff.as_ref().unwrap();
    let d = &s.diff;
    assert!(d.series, "同じ系列(ID が一致)");
    let name = |k| d.elem_b(k).or(d.elem_a(k)).unwrap().name.clone();
    let names = |v: &[daidalos_core::ElementId]| {
        let mut n: Vec<_> = v.iter().map(|k| name(*k)).collect();
        n.sort();
        n
    };
    assert_eq!(names(&d.removed), ["1F内壁y5.46"]);
    assert!(names(&d.added).contains(&"1F内壁 新設".to_string()));
    let moved: Vec<_> = d.moved.iter().map(|m| (name(m.pair.b), m.dist)).collect();
    let w = moved.iter().find(|m| m.0 == "1F内壁x5.46").expect("壁の移動");
    assert!((w.1 - 0.9).abs() < 1e-6, "{moved:?}");
    assert!(moved.iter().any(|m| m.0 == "キッチン"), "{moved:?}");
    let room = d.changed.iter().find(|c| c.1.name.is_some()).expect("室の改名");
    assert_eq!(room.1.name.as_ref().unwrap().1, "LDK(拡張)");
    assert!(room.1.props.iter().any(|p| p.component == "Room"), "{:?}", room.1);
    let col = d
        .changed
        .iter()
        .find(|c| name(c.0.b) == "1F管柱 3.64,4.55")
        .expect("柱の断面");
    assert!(col.1.props.iter().any(|p| p.component == "Section"));
    assert!(d.count(Status::Unchanged) > 100);

    // 3D のシーンに色(追加=緑・削除=赤のゴースト)が付く
    app.diff_patch_scene_for_test();
    let n_ghost = app
        .scene
        .items
        .iter()
        .filter(|i| daidalos_viewer::diff::is_ghost(i.id))
        .count();
    assert!(n_ghost >= 3, "旧位置・削除のゴースト: {n_ghost}");
    let kitchen = id_of(&app, "キッチン");
    eprintln!(
        "KITCHEN {:?} {:?}",
        app.diff.as_ref().unwrap().diff.changed_of(kitchen),
        app.diff.as_ref().unwrap().diff.moved_of(kitchen)
    );
    let it = app.scene.items.iter().find(|i| i.id == kitchen).expect("キッチン");
    assert_eq!(it.tint.map(|t| t[2] > t[0]), Some(true), "移動は青系: {:?}", it.tint);
    let mut by: std::collections::BTreeMap<String, usize> = Default::default();
    for it in &app.scene.items {
        let k = app
            .doc
            .get::<Kind>(it.id)
            .map_or("ghost".to_string(), |k| format!("{k:?}"));
        *by.entry(format!("{k} {:?}", it.tint.map(|t| (t[0] * 10.0) as i32)))
            .or_default() += 1;
    }
    eprintln!("SCENE {by:?}");
    let _ = Kind::Wall;
    std::fs::remove_dir_all(dir).ok();
}
