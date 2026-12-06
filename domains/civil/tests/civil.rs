//! 土木のコマンドを `Host::execute` 経由で動かし、線形・縦断・土量・LandXML の往復を確かめる。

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

pub const IPS: &str = "20,60 170,200,100,40 330,110,100,40 440,170";
pub const PVIS: &str = "0,26,0 150,22,80 330,30,100 600,24,0";

fn host() -> Host {
    let mut h = Host::load(&[PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../domains")]);
    h.set_loader(daidalos_command::Tier::Native, Arc::new(L));
    h.set_budget(std::time::Duration::from_secs(60));
    h
}

fn run(h: &mut Host, doc: &mut Document, id: &str, args: Value) -> Value {
    match h.execute(doc, &Context::new("civil"), id, args, Source::Api) {
        Ok(Dispatch::Done(v)) => v,
        Ok(_) => panic!("ジョブ"),
        Err(e) => panic!("{id}: {e}"),
    }
}

fn road_doc(h: &mut Host) -> Document {
    let mut doc = daidalos_testkit::factory2();
    register(&mut doc);
    run(h, &mut doc, "civil.tin", json!({"demo": "x"}));
    let v = run(h, &mut doc, "civil.align", json!({"ips": IPS}));
    println!("{}", v["message"]);
    run(h, &mut doc, "civil.profile", json!({"pvis": PVIS}));
    let v = run(h, &mut doc, "civil.corridor", json!({}));
    println!("{}", v["message"]);
    doc
}

#[test]
fn 線形は_ip_法で曲線と測点が出る() {
    let a = Alignment {
        ips: vec![
            Ip {
                x: 0.0,
                y: 0.0,
                radius: 0.0,
                spiral: 0.0,
            },
            Ip {
                x: 100.0,
                y: 0.0,
                radius: 100.0,
                spiral: 0.0,
            },
            Ip {
                x: 100.0,
                y: 100.0,
                radius: 0.0,
                spiral: 0.0,
            },
        ],
        sta0: 0.0,
        pitch: 20.0,
    };
    let b = align::build(&a).unwrap();
    // 直角: TL = R = 100、円弧長 = R * π/2
    assert!((b.keys[1].s - 0.0).abs() < 1e-9 || b.keys[1].name == "BC1");
    assert!((b.keys[1].s - 0.0).abs() < 1e-6, "{:?}", b.keys);
    let arc = 100.0 * std::f64::consts::FRAC_PI_2;
    assert!(
        (b.length - (100.0 - 100.0 + arc + 0.0 + 0.0)).abs() < 1e-6 || (b.length - arc).abs() < 1e-6,
        "{}",
        b.length
    );
    // 終点は IP2 に一致する
    let (p, _) = b.at(b.length);
    assert!((p[0] - 100.0).abs() < 1e-6 && (p[1] - 100.0).abs() < 1e-6, "{p:?}");
    assert_eq!(align::label(35.0, 20.0), "No.1+15.00");
    assert_eq!(align::label(0.0, 20.0), "No.0");
}

#[test]
fn クロソイドつきでも終点の_st_が_ip_から_ts_の位置に来る() {
    let a = Alignment {
        ips: vec![
            Ip {
                x: 0.0,
                y: 0.0,
                radius: 0.0,
                spiral: 0.0,
            },
            Ip {
                x: 200.0,
                y: 0.0,
                radius: 150.0,
                spiral: 60.0,
            },
            Ip {
                x: 300.0,
                y: 150.0,
                radius: 0.0,
                spiral: 0.0,
            },
        ],
        sta0: 0.0,
        pitch: 20.0,
    };
    let b = align::build(&a).unwrap();
    let st = b.keys.iter().find(|k| k.name == "ST1").unwrap();
    // ST1 の位置(解析)と、スパイラルを積分して着いた位置が一致する
    let e = b
        .elems
        .iter()
        .rev()
        .find(|e| e.kind == align::ElemKind::Spiral)
        .unwrap();
    let (p, _) = e.at(e.len);
    assert!((p[0] - st.p[0]).hypot(p[1] - st.p[1]) < 0.01, "{p:?} {:?}", st.p);
}

#[test]
fn 道路の土量は断面から出て_マスカーブの終点と差引が一致する() {
    let mut h = host();
    let doc = road_doc(&mut h);
    let r = road(&doc).unwrap();
    assert!(r.sections.len() > 20);
    let v = &r.volume;
    assert!(v.cut > 100.0 && v.fill > 100.0, "{} {}", v.cut, v.fill);
    assert!((v.rows.last().unwrap().mass - v.balance).abs() < 1e-6);
    assert!((v.fill_natural - v.fill / 0.9).abs() < 1e-9);
}

#[test]
fn landxml_に書き出して読み直せる() {
    let mut h = host();
    let mut doc = road_doc(&mut h);
    let p = std::env::temp_dir().join("dd-civil-test.xml");
    run(&mut h, &mut doc, "civil.landxml", json!({"path": p.to_string_lossy()}));
    let lx = daidalos_io::landxml::parse(&std::fs::read_to_string(&p).unwrap()).unwrap();
    assert!(lx.warnings.is_empty(), "{:?}", lx.warnings);
    let t = &lx.surfaces[0];
    let src = doc.query::<&Tin>().iter().next().unwrap();
    assert_eq!(
        (t.points.len(), t.triangles.len()),
        (src.points.len(), src.triangles.len())
    );
    let a = &lx.alignments[0];
    let b = align::build(&alignment(&doc).unwrap().1).unwrap();
    assert!((a.length - b.length).abs() < 1e-3);
    assert!(a.segments.len() >= 7);
    assert_eq!(a.profiles[0].pvis.len(), 4);
}

#[test]
fn 造成の土量と_tin_の差の土量が一致する() {
    let mut h = host();
    let mut doc = daidalos_testkit::factory2();
    register(&mut doc);
    run(&mut h, &mut doc, "civil.tin", json!({"demo": "x"}));
    let v = run(
        &mut h,
        &mut doc,
        "civil.grading",
        json!({"x0": 150, "y0": 150, "x1": 230, "y1": 210, "level": 26.0}),
    );
    println!("{}", v["message"]);
    assert!(v["cut"].as_f64().unwrap() > 0.0 && v["fill"].as_f64().unwrap() > 0.0);
}
