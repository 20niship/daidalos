//! 配管の接続を保った移動・回転・タップ・選択の連鎖。`Host::execute` 経由(UI と同じ経路)で既知の形を検証する。

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use daidalos_command::{Context, Source};
use daidalos_contrib::{Dispatch, Host, Loader, Manifest, NativePlugin};
use daidalos_core::components::Kind;
use daidalos_core::{Document, ElementId};
use daidalos_testkit::{Line, Trim};
use serde_json::{Value, json};

struct L(Arc<Mutex<Vec<ElementId>>>);
impl Loader for L {
    fn load(&self, m: &Manifest, _: &Path) -> Result<Arc<dyn NativePlugin>, String> {
        match m.id.as_str() {
            "dd.mep" => Ok(Arc::new(daidalos_mep::Mep::new(self.0.clone()))),
            id => Err(id.into()),
        }
    }
}

struct T {
    h: Host,
    doc: Document,
}

fn t() -> T {
    let mut h = Host::load(&[PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../domains")]);
    h.set_loader(daidalos_command::Tier::Native, Arc::new(L(Arc::default())));
    let mut doc = daidalos_testkit::factory2();
    daidalos_mep::register(&mut doc);
    daidalos_geom::register(&mut doc);
    daidalos_io::register_components(&mut doc);
    T { h, doc }
}

impl T {
    fn run(&mut self, id: &str, args: Value) -> Value {
        match self
            .h
            .execute(&mut self.doc, &Context::new("mep"), id, args, Source::Api)
        {
            Ok(Dispatch::Done(v)) => v,
            Ok(_) => panic!("ジョブ"),
            Err(e) => panic!("{id}: {e}"),
        }
    }
    fn pipe(&mut self, a: &str, b: &str, sys: &str, dia: f64) -> ElementId {
        let v = self.run(
            "mep.pipe",
            json!({"start": a, "end": b, "system": sys, "diameter": dia}),
        );
        ElementId(v["id"].as_u64().unwrap())
    }
    fn line(&self, id: ElementId) -> ([f64; 3], [f64; 3]) {
        let l = self.doc.get::<Line>(id).unwrap();
        (l.start, l.end)
    }
    fn pipes(&self) -> Vec<ElementId> {
        let mut v: Vec<ElementId> = self
            .doc
            .query::<(&ElementId, &Kind)>()
            .iter()
            .filter(|(_, k)| **k == Kind::Pipe)
            .map(|(i, _)| *i)
            .collect();
        v.sort();
        v
    }
    fn mv(&mut self, ids: &[ElementId], d: [f64; 3], extra: Value) -> Value {
        let mut a = json!({"ids": ids.iter().map(|i| i.0).collect::<Vec<_>>(), "dx": d[0], "dy": d[1], "dz": d[2]});
        for (k, v) in extra.as_object().into_iter().flatten() {
            a[k] = v.clone();
        }
        self.run("mep.move", a)
    }
    fn count(&self, k: &str) -> usize {
        daidalos_mep::fitting_counts(&self.doc).get(k).copied().unwrap_or(0)
    }
}

fn near(a: [f64; 3], b: [f64; 3]) -> bool {
    (0..3).all(|k| (a[k] - b[k]).abs() < 1e-6)
}

fn len(l: ([f64; 3], [f64; 3])) -> f64 {
    (0..3).map(|k| (l.1[k] - l.0[k]).powi(2)).sum::<f64>().sqrt()
}

/// L 字: p1 (0,0,0)→(2,0,0)、p2 (2,0,0)→(2,2,0)
fn l_shape(t: &mut T) -> (ElementId, ElementId) {
    let p1 = t.pipe("0,0,0", "2,0,0", "給水", 50.0);
    let p2 = t.pipe("2,0,0", "2,2,0", "給水", 50.0);
    t.run("mep.fittings", json!({}));
    (p1, p2)
}

#[test]
fn 軸方向の移動で端点がつながる管は伸縮し_曲がりの管は動かない() {
    let mut t = t();
    let (p1, p2) = l_shape(&mut t);
    assert_eq!(t.count("elbow"), 1);
    // p1 を自分の軸方向へ 0.5 m: 曲がり側の端は動かず、自由端だけ動いて 1.5 m に縮む
    let v = t.mv(&[p1], [0.5, 0.0, 0.0], json!({}));
    assert!(
        near(t.line(p1).0, [0.5, 0.0, 0.0]) && near(t.line(p1).1, [2.0, 0.0, 0.0]),
        "{:?}",
        t.line(p1)
    );
    assert!(near(t.line(p2).0, [2.0, 0.0, 0.0]) && near(t.line(p2).1, [2.0, 2.0, 0.0]));
    assert_eq!(t.count("elbow"), 1, "{v}");
    assert!(v["message"].as_str().unwrap().contains("移動"), "{v}");
}

#[test]
fn 軸に垂直な移動で曲がりの先が伸縮し_エルボは新しい角に移る() {
    let mut t = t();
    let (p1, p2) = l_shape(&mut t);
    let before = t.doc.len();
    let v = t.mv(&[p1], [0.0, 0.5, 0.0], json!({}));
    assert!(
        near(t.line(p1).0, [0.0, 0.5, 0.0]) && near(t.line(p1).1, [2.0, 0.5, 0.0]),
        "{v}"
    );
    // p2 は y 方向に 0.5 m 縮む(端点が追従)
    assert!(
        near(t.line(p2).0, [2.0, 0.5, 0.0]) && near(t.line(p2).1, [2.0, 2.0, 0.0]),
        "{v}"
    );
    assert!((len(t.line(p2)) - 1.5).abs() < 1e-9);
    assert_eq!(t.count("elbow"), 1);
    assert_eq!(t.doc.len(), before, "要素は増減しない: {v}");
    // 継手は動いた角にある
    let f = t.doc.query::<&daidalos_mep::Fitting>().iter().next().unwrap().b;
    assert!(near(f, [2.0, 0.5, 0.0]), "{f:?}");
}

#[test]
fn 直線の途中の管を垂直に動かすと両側に迂回の管とエルボが入る() {
    let mut t = t();
    let a = t.pipe("0,0,0", "2,0,0", "給水", 50.0);
    let b = t.pipe("2,0,0", "4,0,0", "給水", 50.0);
    let c = t.pipe("4,0,0", "6,0,0", "給水", 50.0);
    t.run("mep.fittings", json!({}));
    assert_eq!(t.count("elbow"), 0);
    let n0 = t.pipes().len();
    let v = t.mv(&[b], [0.0, 0.0, 0.5], json!({}));
    assert_eq!(t.pipes().len(), n0 + 2, "迂回の管が 2 本: {v}");
    assert!(near(t.line(b).0, [2.0, 0.0, 0.5]) && near(t.line(b).1, [4.0, 0.0, 0.5]));
    assert!(near(t.line(a).1, [2.0, 0.0, 0.0]) && near(t.line(c).0, [4.0, 0.0, 0.0]));
    assert_eq!(t.count("elbow"), 4, "{v}");
    assert_eq!(
        v["added"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|x| x["kind"] == "elbow")
            .count(),
        4
    );
    // undo 1 回で全部戻る
    let doc_len = t.doc.len();
    assert!(t.doc.undo());
    assert_eq!(t.pipes().len(), n0);
    assert_eq!(t.count("elbow"), 0);
    assert!(t.doc.len() < doc_len);
    assert!(near(t.line(b).0, [2.0, 0.0, 0.0]));
}

#[test]
fn trim_は継手に合わせて更新される() {
    let mut t = t();
    let (p1, p2) = l_shape(&mut t);
    assert!(t.doc.get::<Trim>(p1).is_some_and(|x| x.0[1] > 0.0));
    t.mv(&[p1], [0.0, 0.5, 0.0], json!({}));
    assert!(t.doc.get::<Trim>(p2).is_some_and(|x| x.0[0] > 0.0));
}
