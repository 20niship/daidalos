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
    base: Vec<ElementId>,
}

fn t() -> T {
    let mut h = Host::load(&[PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../domains")]);
    h.set_loader(daidalos_command::Tier::Native, Arc::new(L(Arc::default())));
    let mut doc = daidalos_testkit::factory2();
    daidalos_mep::register(&mut doc);
    daidalos_geom::register(&mut doc);
    daidalos_io::register_components(&mut doc);
    let base = doc
        .query::<(&ElementId, &Kind)>()
        .iter()
        .filter(|(_, k)| **k == Kind::Pipe)
        .map(|(i, _)| *i)
        .collect();
    T { h, doc, base }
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
            .filter(|(i, k)| **k == Kind::Pipe && !self.base.contains(i))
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

fn fit_ids(t: &T, k: &str) -> Vec<ElementId> {
    t.doc
        .query::<(&ElementId, &daidalos_mep::Fitting)>()
        .iter()
        .filter(|(_, f)| f.kind == k)
        .map(|(i, _)| *i)
        .collect()
}

/// ティー: 主管 m1・m2 (y=0)、分岐 b (2,0,0)→(2,2,0)
fn tee_shape(t: &mut T) -> (ElementId, ElementId, ElementId) {
    let m1 = t.pipe("0,0,0", "2,0,0", "給水", 50.0);
    let m2 = t.pipe("2,0,0", "4,0,0", "給水", 50.0);
    let b = t.pipe("2,0,0", "2,2,0", "給水", 50.0);
    t.run("mep.fittings", json!({}));
    (m1, m2, b)
}

#[test]
fn ティーを主管の沿線で動かすと主管は伸縮し_分岐は迂回で追従する() {
    let mut t = t();
    let (m1, m2, b) = tee_shape(&mut t);
    assert_eq!(t.count("tee"), 1);
    let tee = fit_ids(&t, "tee")[0];
    let v = t.mv(&[tee], [0.5, 0.0, 0.0], json!({}));
    assert!(
        near(t.line(m1).1, [2.5, 0.0, 0.0]) && near(t.line(m2).0, [2.5, 0.0, 0.0]),
        "{v}"
    );
    assert!(near(t.line(m1).0, [0.0; 3]) && near(t.line(m2).1, [4.0, 0.0, 0.0]));
    // 分岐の先(2,2,0)は動かない。ティーに接する側は新しい位置から出る
    let all: Vec<_> = t.pipes().into_iter().map(|p| t.line(p)).collect();
    assert!(
        all.iter()
            .any(|l| near(l.0, [2.5, 0.0, 0.0]) && near(l.1, [2.5, 1.0, 0.0])),
        "{all:?} {v}"
    );
    assert!(
        all.iter()
            .any(|l| near(l.1, [2.0, 2.0, 0.0]) || near(l.0, [2.0, 2.0, 0.0]))
    );
    assert_eq!(t.count("tee"), 1);
    let _ = b;
}

#[test]
fn タップで主管が二分割されティーと分岐の管ができる() {
    let mut t = t();
    let m = t.pipe("0,0,0", "4,0,0", "給水", 80.0);
    let v = t.run(
        "mep.tap",
        json!({"target": m.0, "at": 1.0, "dir": "0,1,0", "length": 1.5, "diameter": 25}),
    );
    assert_eq!(t.pipes().len(), 3, "{v}");
    assert!(near(t.line(m).1, [1.0, 0.0, 0.0]));
    assert_eq!(t.count("tee"), 1, "{v}");
    let all: Vec<_> = t.pipes().into_iter().map(|p| t.line(p)).collect();
    assert!(
        all.iter()
            .any(|l| near(l.0, [1.0, 0.0, 0.0]) && near(l.1, [1.0, 1.5, 0.0])),
        "{all:?}"
    );
    assert!(v["message"].as_str().unwrap().contains("ティー"), "{v}");
    assert!(t.doc.undo());
    assert_eq!(t.pipes().len(), 1);
}

#[test]
fn 動かして一直線に戻ると迂回の管とエルボが消えて一本にまとまる() {
    let mut t = t();
    let a = t.pipe("0,0,0", "2,0,0", "給水", 50.0);
    let b = t.pipe("2,0,0", "4,0,0", "給水", 50.0);
    let c = t.pipe("4,0,0", "6,0,0", "給水", 50.0);
    t.mv(&[b], [0.0, 0.0, 0.5], json!({}));
    assert_eq!(t.pipes().len(), 5);
    t.mv(&[b], [0.0, 0.0, -0.5], json!({}));
    assert_eq!(t.count("elbow"), 0);
    assert_eq!(
        t.pipes().len(),
        1,
        "{:?}",
        t.pipes().into_iter().map(|p| t.line(p)).collect::<Vec<_>>()
    );
    let _ = (a, c);
}

#[test]
fn 斜めの移動は既定で軸平行の迂回になり_許可すると斜め配管になる() {
    let mut t = t();
    let _a = t.pipe("0,0,0", "2,0,0", "給水", 50.0);
    let b = t.pipe("2,0,0", "4,0,0", "給水", 50.0);
    let _c = t.pipe("4,0,0", "6,0,0", "給水", 50.0);
    t.mv(&[b], [0.0, 0.3, 0.4], json!({}));
    let ortho = |t: &T| {
        t.pipes()
            .into_iter()
            .map(|p| t.line(p))
            .all(|l| (0..3).filter(|k| (l.1[*k] - l.0[*k]).abs() > 1e-6).count() == 1)
    };
    assert!(ortho(&t));
    assert!(t.pipes().len() > 5);
    let mut t2 = self::t();
    let _a = t2.pipe("0,0,0", "2,0,0", "給水", 50.0);
    let b = t2.pipe("2,0,0", "4,0,0", "給水", 50.0);
    let _c = t2.pipe("4,0,0", "6,0,0", "給水", 50.0);
    t2.mv(&[b], [0.0, 0.3, 0.4], json!({"diagonal": true}));
    assert_eq!(t2.pipes().len(), 5);
    assert!(!ortho(&t2));
}

#[test]
fn 長さがゼロ以下になる移動は警告して動かさず_force_なら実行する() {
    let mut t = t();
    let (p1, p2) = l_shape(&mut t);
    let before = t.line(p2);
    // p1 を +y に 2 m: p2 (長さ 2) が 0 になる
    let v = t.mv(&[p1], [0.0, 2.0, 0.0], json!({}));
    assert_eq!(v["blocked"], true, "{v}");
    assert!(!v["warnings"].as_array().unwrap().is_empty());
    assert_eq!(t.line(p2), before);
    assert_eq!(t.line(p1), ([0.0; 3], [2.0, 0.0, 0.0]));
    let v = t.mv(&[p1], [0.0, 2.0, 0.0], json!({"force": true}));
    assert_eq!(v["blocked"], false);
    assert!(near(t.line(p1).0, [0.0, 2.0, 0.0]));
}

#[test]
fn 系統が違う配管につながる移動は警告する() {
    let mut t = t();
    let p1 = t.pipe("0,0,0", "2,0,0", "給水", 50.0);
    let _p2 = t.pipe("2,0,0", "2,2,0", "排水", 50.0);
    let v = t.mv(&[p1], [0.0, 0.5, 0.0], json!({"dry_run": true}));
    assert!(
        v["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|w| w.as_str().unwrap().contains("系統")),
        "{v}"
    );
}

#[test]
fn 試算は何も変えず実行結果と一覧が一致する() {
    let mut t = t();
    let a = t.pipe("0,0,0", "2,0,0", "給水", 50.0);
    let b = t.pipe("2,0,0", "4,0,0", "給水", 50.0);
    let _c = t.pipe("4,0,0", "6,0,0", "給水", 50.0);
    let n = t.doc.len();
    let lines: Vec<_> = t.pipes().into_iter().map(|p| t.line(p)).collect();
    let d = t.mv(&[b], [0.0, 0.0, 0.5], json!({"dry_run": true}));
    assert_eq!(t.doc.len(), n);
    assert_eq!(lines, t.pipes().into_iter().map(|p| t.line(p)).collect::<Vec<_>>());
    let r = t.mv(&[b], [0.0, 0.0, 0.5], json!({}));
    let kinds = |v: &Value, k: &str| -> Vec<String> {
        let mut x: Vec<String> = v[k]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["kind"].as_str().unwrap_or("").to_string())
            .collect();
        x.sort();
        x
    };
    assert_eq!(kinds(&d, "added"), kinds(&r, "added"));
    assert_eq!(kinds(&d, "removed"), kinds(&r, "removed"));
    let ids = |v: &Value| -> Vec<u64> {
        v["moved"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["id"].as_u64().unwrap())
            .collect()
    };
    assert_eq!(ids(&d), ids(&r));
    assert!(ids(&d).contains(&a.0) || ids(&d).contains(&b.0));
    assert_eq!(d["moved"], r["moved"]);
}

#[test]
fn 回転で接続が追従する() {
    let mut t = t();
    let (p1, p2) = l_shape(&mut t);
    // p2 を (2,0) まわりに 90° 回す: p2 の先 (2,2) が (0,0) 側へ → p1 の端が追従
    t.run(
        "mep.rotate",
        json!({"ids": [p2.0], "cx": 2.0, "cy": 0.0, "angle": 90.0}),
    );
    assert!(
        near(t.line(p2).1, [0.0, 0.0, 0.0]) || near(t.line(p2).1, [4.0, 0.0, 0.0]),
        "{:?}",
        t.line(p2)
    );
    let _ = p1;
}

#[test]
fn 機器のポートを動かすとつながる配管が追従する() {
    let mut t = t();
    let p = t.pipe("0,0,0", "3,0,0", "SA-1", 100.0);
    let v = t.run(
        "mep.terminal",
        json!({"role": "supply", "x": 3.0, "y": 0.0, "z": 0.0, "flow": 100.0, "system": "SA-1"}),
    );
    let term = ElementId(v["id"].as_u64().unwrap());
    t.mv(&[term], [1.0, 0.0, 0.0], json!({}));
    assert!(near(t.line(p).1, [4.0, 0.0, 0.0]), "{:?}", t.line(p));
    t.mv(&[term], [0.0, 1.0, 0.0], json!({}));
    assert!(near(t.line(p).1, [4.0, 0.0, 0.0]) || t.pipes().len() > 1);
    assert!(t.pipes().len() > 1, "垂直には迂回が入る");
}

#[test]
fn つながっている配管の選択は系統内の連結成分を返す() {
    let mut t = t();
    let (p1, p2) = l_shape(&mut t);
    let other = t.pipe("10,0,0", "12,0,0", "給水", 50.0);
    let diff = t.pipe("2,2,0", "2,4,0", "排水", 50.0);
    let v = t.run("mep.select.connected", json!({"ids": [p1.0]}));
    let ids: Vec<u64> = v["ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_u64().unwrap())
        .collect();
    assert!(ids.contains(&p1.0) && ids.contains(&p2.0));
    assert!(!ids.contains(&other.0) && !ids.contains(&diff.0));
    assert!(
        ids.iter().any(|i| fit_ids(&t, "elbow").iter().any(|f| f.0 == *i)),
        "継手も含む"
    );
    let v = t.run("mep.select.connected", json!({"ids": [p1.0], "same_system": false}));
    assert!(v["ids"].as_array().unwrap().iter().any(|x| x.as_u64() == Some(diff.0)));
}

#[test]
fn 接続を切ると縮み_接続すると継手つきの管でつながる() {
    let mut t = t();
    let (p1, p2) = l_shape(&mut t);
    let v = t.run("mep.disconnect", json!({"ids": [p1.0, p2.0]}));
    println!("{v} {:?} {:?}", t.line(p1), t.line(p2));
    assert_eq!(t.count("elbow"), 0);
    let g = daidalos_mep::Graph::build(&t.doc, 2.0);
    assert!(
        g.connected_ids(&[p1], daidalos_mep::Scope::All, true)
            .iter()
            .all(|i| *i != p2)
    );
    let v = t.run(
        "mep.connect",
        json!({"a": p1.0, "a_end": "end", "b": p2.0, "b_end": "start"}),
    );
    assert_eq!(t.count("elbow"), 1, "{v}");
    let g = daidalos_mep::Graph::build(&t.doc, 2.0);
    assert!(g.connected_ids(&[p1], daidalos_mep::Scope::All, true).contains(&p2));
}

#[test]
fn 数千本の連なりでも速く動く() {
    let mut t = t();
    let mut ids = Vec::new();
    for i in 0..3000 {
        let (x0, x1) = (i as f64 * 2.0, i as f64 * 2.0 + 2.0);
        ids.push(t.pipe(&format!("{x0},0,0"), &format!("{x1},0,0"), "給水", 50.0));
    }
    let s = std::time::Instant::now();
    t.mv(&[ids[1500]], [0.0, 0.5, 0.0], json!({}));
    let e = s.elapsed();
    println!("3000 本の移動: {e:?}");
    assert!(e.as_secs_f64() < 5.0, "{e:?}");
}
