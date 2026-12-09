//! Civil 3D 風の縦スライス: LandXML 読み込み → TIN(境界)→ PI の追加 → 地盤線から縦断 → アセンブリ → 横断 → 土量。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use daidalos_civil::*;
use daidalos_command::{Context, Source};
use daidalos_contrib::{Dispatch, Host, Loader, Manifest, NativePlugin};
use daidalos_core::Document;
use serde_json::{Value, json};

struct L;
impl Loader for L {
    fn load(&self, m: &Manifest, _: &Path) -> Result<Arc<dyn NativePlugin>, String> {
        match m.id.as_str() {
            "dd.civil" => Ok(Arc::new(civil())),
            id => Err(id.into()),
        }
    }
}

fn run(h: &mut Host, doc: &mut Document, id: &str, args: Value) -> Value {
    match h.execute(doc, &Context::new("civil"), id, args, Source::Api) {
        Ok(Dispatch::Done(v)) => v,
        Ok(_) => panic!("ジョブ"),
        Err(e) => panic!("{id}: {e}"),
    }
}

#[test]
fn landxml_から_corridor_まで_gui_と同じコマンドで通る() {
    let mut h = Host::load(&[PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../domains")]);
    h.set_loader(daidalos_command::Tier::Native, Arc::new(L));
    h.set_budget(std::time::Duration::from_secs(120));
    let mut doc = daidalos_testkit::factory2();
    register(&mut doc);
    // 地形と線形・縦断を持つ LandXML を作り、読み込み直す
    let dir = std::env::temp_dir().join("daidalos-civil3");
    std::fs::create_dir_all(&dir).unwrap();
    let f = dir.join("a.xml").to_string_lossy().to_string();
    run(
        &mut h,
        &mut doc,
        "civil.tin",
        json!({"demo": "valley", "name": "現況地盤"}),
    );
    run(
        &mut h,
        &mut doc,
        "civil.align",
        json!({"ips": "20,60 170,200,100,40 330,110,100,40 440,170"}),
    );
    run(
        &mut h,
        &mut doc,
        "civil.profile",
        json!({"pvis": "0,26,0 150,22,80 330,30,100 600,24,0"}),
    );
    run(&mut h, &mut doc, "civil.landxml", json!({"path": f}));
    let mut doc = daidalos_testkit::factory2();
    register(&mut doc);
    let m = run(&mut h, &mut doc, "civil.landxml.import", json!({"path": f}));
    assert!(m["message"].as_str().unwrap().contains("サーフェス 1・線形 1"), "{m}");
    let (_, a) = alignment(&doc).unwrap();
    assert_eq!(a.ips.len(), 4, "IP は 4 点に戻る: {:?}", a.ips);
    assert!((a.ips[1].radius - 100.0).abs() < 1e-3 && (a.ips[1].spiral - 40.0).abs() < 1e-3);
    assert!(profile(&doc).is_some_and(|p| p.pvis.len() == 4));
    run(&mut h, &mut doc, "civil.corridor", json!({}));
    run(
        &mut h,
        &mut doc,
        "civil.assembly",
        json!({"name": "lane", "value": 3.5}),
    );
    assert_eq!(corridor(&doc).unwrap().1.lane, 3.5);
    let v = run(&mut h, &mut doc, "civil.volume", json!({}));
    assert!(
        v["cut"].as_f64().unwrap() > 0.0 && v["fill"].as_f64().unwrap() > 0.0,
        "{v}"
    );
    run(&mut h, &mut doc, "civil.sample", json!({"at": 200}));
    run(&mut h, &mut doc, "civil.sample", json!({"step": 1}));
    assert!(corridor(&doc).unwrap().1.cross_at >= 200.0);
}

#[test]
fn pi_をクリックで足して線形を作り_地盤線から縦断_境界で三角形が減る() {
    let mut h = Host::load(&[PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../domains")]);
    h.set_loader(daidalos_command::Tier::Native, Arc::new(L));
    h.set_budget(std::time::Duration::from_secs(120));
    let mut doc = daidalos_testkit::factory2();
    register(&mut doc);
    run(&mut h, &mut doc, "civil.tin", json!({"demo": "valley"}));
    let n0 = ground(&doc).unwrap().1.triangles.len();
    run(
        &mut h,
        &mut doc,
        "civil.tin",
        json!({"demo": "valley", "boundary": "0,0 200,0 200,200 0,200"}),
    );
    assert!(ground(&doc).unwrap().1.triangles.len() < n0);
    run(&mut h, &mut doc, "civil.tin", json!({"demo": "valley"}));
    for (x, y) in [(20.0, 60.0), (170.0, 200.0), (330.0, 110.0), (440.0, 170.0)] {
        run(
            &mut h,
            &mut doc,
            "civil.align.pi",
            json!({"x": x, "y": y, "radius": 100.0, "spiral": 40.0}),
        );
    }
    let (_, a) = alignment(&doc).unwrap();
    assert_eq!(a.ips.len(), 4);
    assert!(a.ips[1].radius > 0.0 && a.ips[3].radius == 0.0);
    run(
        &mut h,
        &mut doc,
        "civil.align.edit",
        json!({"index": 1, "radius": 90.0}),
    );
    assert_eq!(alignment(&doc).unwrap().1.ips[1].radius, 90.0);
    run(&mut h, &mut doc, "civil.profile.ground", json!({"step": 100.0}));
    assert!(profile(&doc).unwrap().pvis.len() >= 3);
    run(
        &mut h,
        &mut doc,
        "civil.profile.pvi",
        json!({"sta": 200.0, "z": 20.0, "curve": 40.0}),
    );
    run(&mut h, &mut doc, "civil.corridor", json!({}));
    assert!(road(&doc).is_some());
    assert!(sheet(&doc).is_some());
    run(&mut h, &mut doc, "civil.align.del", json!({}));
    assert_eq!(alignment(&doc).unwrap().1.ips.len(), 3);
}
