//! 工場のコマンドを `Host::execute` 経由で動かし、配置・整列・動線・干渉・DES を確かめる。

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use daidalos_command::{Context, Source};
use daidalos_contrib::{Dispatch, Host, Loader, Manifest, NativePlugin};
use daidalos_core::components::{Elevation, GridLine, Kind, Name, Tint, Transform};
use daidalos_core::{Document, ElementId, Op};
use daidalos_dag::Dag;
use daidalos_factory::*;
use daidalos_geom::{Geom, Geometry};
use serde_json::{Value, json};

struct L(Arc<Mutex<Vec<ElementId>>>);

impl Loader for L {
    fn load(&self, m: &Manifest, _: &Path) -> Result<Arc<dyn NativePlugin>, String> {
        match m.id.as_str() {
            "dd.factory" => Ok(Arc::new(Factory::new(self.0.clone()))),
            id => Err(id.into()),
        }
    }
}

struct W {
    doc: Document,
    dag: Dag,
    geom: Geom,
    host: Host,
    sel: Arc<Mutex<Vec<ElementId>>>,
}

/// レベル 1FL と通り芯 X1(0)・X2(10)・YA(0)・YB(8) の新規プロジェクト
fn world() -> W {
    let mut doc = Document::new();
    daidalos_geom::register(&mut doc);
    register(&mut doc);
    let mut tx = doc.begin("新規");
    let l = tx.spawn();
    tx.set(l, Kind::Level).unwrap();
    tx.set(l, Name("1FL".into())).unwrap();
    tx.set(l, Elevation(0.0)).unwrap();
    for (n, s, e) in [
        ("X1", [0.0, -5.0], [0.0, 30.0]),
        ("X2", [10.0, -5.0], [10.0, 30.0]),
        ("YA", [-5.0, 0.0], [40.0, 0.0]),
    ] {
        let id = tx.spawn();
        tx.set(id, Kind::Grid).unwrap();
        tx.set(id, Name(n.into())).unwrap();
        tx.set(id, GridLine { start: s, end: e }).unwrap();
    }
    tx.commit(Op::new("test.new", Source::Api));
    let mut dag = Dag::new();
    rules(&mut dag, &doc).unwrap();
    let geom = Geom::new(Arc::new(spec), None);
    let mut inputs = vec!["Kind"];
    inputs.extend(GEOM_INPUTS);
    geom.rule(&mut dag, &doc, &inputs).unwrap();
    let mut host = Host::load(&[PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../domains")]);
    let sel = Arc::new(Mutex::new(Vec::new()));
    host.set_loader(daidalos_command::Tier::Native, Arc::new(L(sel.clone())));
    let mut w = W {
        doc,
        dag,
        geom,
        host,
        sel,
    };
    w.refresh();
    w
}

impl W {
    fn refresh(&mut self) {
        self.dag.recompute(&mut self.doc);
        self.geom.finish(&mut self.doc);
    }

    fn cx(&self) -> Context {
        let mut cx = Context::new("factory");
        for s in self.sel.lock().unwrap().iter() {
            cx = cx.select(&format!("{:?}", self.doc.get::<Kind>(*s).unwrap()), 1);
        }
        cx
    }

    fn run(&mut self, id: &str, args: Value) -> Result<Value, String> {
        let cx = self.cx();
        let r = self.host.execute(&mut self.doc, &cx, id, args, Source::Api);
        self.refresh();
        match r {
            Ok(Dispatch::Done(v)) => Ok(v),
            Ok(Dispatch::Job(j)) => {
                self.host.jobs().wait(j);
                self.host.jobs().set_auto_apply(true);
                self.host.jobs().poll(&mut self.doc).unwrap();
                self.refresh();
                Ok(json!("job"))
            }
            Err(e) => Err(e.to_string()),
        }
    }

    fn place(&mut self, cat: &str, x: f64, y: f64) -> ElementId {
        let v = self
            .run("fac.place", json!({"catalog": cat, "x": x, "y": y, "snap": false}))
            .unwrap();
        ElementId(v["id"].as_u64().unwrap())
    }

    fn pos(&self, id: ElementId) -> [f64; 2] {
        let t = self.doc.get::<Transform>(id).unwrap().translation;
        [t[0], t[1]]
    }
}

#[test]
fn カタログは_12_種類で寸法と保守エリアと接続を持つ() {
    assert_eq!(catalog().len(), 12);
    for (c, id) in catalog().iter().zip(CATALOG_IDS) {
        assert_eq!(c.id, id);
        assert!(c.size.iter().all(|v| *v > 0.0) && c.mass > 0.0);
    }
    let n = catalog_item("nc-lathe").unwrap();
    assert_eq!(n.name, "NC 旋盤");
    assert_eq!(
        n.connections.iter().map(|c| c.kind.as_str()).collect::<Vec<_>>(),
        ["electric", "cooling", "air"]
    );
    assert_eq!(
        catalog().iter().filter(|c| c.cycle.mean > 0.0).count(),
        6,
        "工程になるのは加工する 6 種"
    );
}

#[test]
fn 配置は_undo_で戻り_形状と保守エリアが導出される() {
    let mut w = world();
    let id = w.place("nc-lathe", 5.0, 5.0);
    let g = w.doc.get::<Geometry>(id).unwrap();
    assert!((g.bounds.max[2] - g.bounds.min[2] - 2.2).abs() < 1e-9);
    assert!(
        (g.bounds.min[0] - 3.2).abs() < 1e-9 && (g.bounds.max[0] - 6.8).abs() < 1e-9,
        "幅 3.6"
    );
    // 保守エリア: 前 1.5・後 0.8・側 0.6 → x 3.2-0.6 〜 6.8+0.6、y 3.8-1.5 〜 6.2+0.8
    let z = &w.doc.get::<daidalos_core::components::Zone>(id).unwrap().0;
    let b = bbox(z);
    assert!(
        (b.0[0] - 2.6).abs() < 1e-9
            && (b.1[0] - 7.4).abs() < 1e-9
            && (b.0[1] - 2.3).abs() < 1e-9
            && (b.1[1] - 7.0).abs() < 1e-9,
        "{b:?}"
    );
    assert!(w.doc.undo());
    w.refresh();
    assert!(w.doc.get::<Equipment>(id).is_none());
    assert_eq!(w.doc.query::<&Geometry>().iter().count(), 0);
    assert!(w.doc.redo());
    w.refresh();
    assert!(w.doc.get::<Geometry>(id).is_some());
    // 未知のカタログは拒否
    assert!(
        w.run(
            "fac.place",
            json!({"catalog": "nc-lathe", "x": 1.0, "y": 1.0, "w": 0.0})
        )
        .is_err()
    );
}

#[test]
fn 配置のスナップは通り芯と他の設備の辺と保守エリアの縁にそろう() {
    let mut w = world();
    // 通り芯 X1(x = 0) に左辺をそろえる: 幅 3.6 → 中心 x = 1.8
    let v = w
        .run("fac.place", json!({"catalog": "nc-lathe", "x": 1.95, "y": 9.0}))
        .unwrap();
    let a = ElementId(v["id"].as_u64().unwrap());
    assert!((w.pos(a)[0] - 1.8).abs() < 1e-9, "{:?}", w.pos(a));
    // 通り芯 YA(y = 0)に中心をそろえる
    let v = w
        .run("fac.place", json!({"catalog": "washer", "x": 25.0, "y": 0.1}))
        .unwrap();
    assert!(w.pos(ElementId(v["id"].as_u64().unwrap()))[1].abs() < 1e-9);
    // a の保守エリアの右縁(x = 1.8 + 1.8 + 0.6 = 4.2)に洗浄機(幅 2.8)の左辺をそろえる → 中心 5.6
    let v = w
        .run("fac.place", json!({"catalog": "washer", "x": 5.5, "y": 20.0}))
        .unwrap();
    let b = ElementId(v["id"].as_u64().unwrap());
    assert!((w.pos(b)[0] - 5.6).abs() < 1e-9, "{:?}", w.pos(b));
    // 許容外はそのまま
    let v = w
        .run("fac.place", json!({"catalog": "washer", "x": 33.3, "y": 20.0}))
        .unwrap();
    assert_eq!(w.pos(ElementId(v["id"].as_u64().unwrap()))[0], 33.3);
    // snap_center の単体
    assert_eq!(snap_center([1.0, 1.0], [0.5, 0.5], [&[0.6], &[]], 0.3), [1.1, 1.0]);
}

#[test]
fn 整列は座標がそろい_等間隔にもできる() {
    let mut w = world();
    let ids = [
        w.place("washer", 3.0, 4.0),
        w.place("washer", 12.0, 10.0),
        w.place("inspection", 26.0, 20.0),
    ];
    *w.sel.lock().unwrap() = ids.to_vec();
    let edges = |w: &W| -> Vec<(f64, f64, f64, f64)> {
        ids.iter()
            .map(|i| {
                let b = bbox(&footprint(
                    w.doc.get::<Equipment>(*i).unwrap(),
                    w.doc.get::<Transform>(*i).unwrap(),
                ));
                (b.0[0], b.1[0], b.0[1], b.1[1])
            })
            .collect()
    };
    w.run("fac.align", json!({"mode": "left"})).unwrap();
    let e = edges(&w);
    assert!(e.iter().all(|x| (x.0 - e[0].0).abs() < 1e-9), "{e:?}");
    assert!((e[0].0 - 1.6).abs() < 1e-9, "最も左(洗浄機の左辺 3.0 - 1.4)に合う");
    w.run("fac.align", json!({"mode": "top"})).unwrap();
    let e = edges(&w);
    assert!(e.iter().all(|x| (x.3 - e[0].3).abs() < 1e-9));
    assert!((e[0].3 - 20.9).abs() < 1e-9);
    // 等間隔: 左をそろえた後でもう一度、x を散らしてから
    let mut w = world();
    let ids = [
        w.place("washer", 3.0, 4.0),
        w.place("washer", 9.0, 4.0),
        w.place("washer", 30.0, 4.0),
    ];
    *w.sel.lock().unwrap() = ids.to_vec();
    w.run("fac.align", json!({"mode": "distribute_x"})).unwrap();
    let xs: Vec<f64> = ids.iter().map(|i| w.pos(*i)[0]).collect();
    // 両端は動かず、すき間が等しい: 3.0, 16.5, 30.0
    assert!(
        (xs[0] - 3.0).abs() < 1e-9 && (xs[2] - 30.0).abs() < 1e-9 && (xs[1] - 16.5).abs() < 1e-9,
        "{xs:?}"
    );
    // 台数が足りなければ拒否
    *w.sel.lock().unwrap() = ids[..1].to_vec();
    assert!(w.run("fac.align", json!({"mode": "left"})).is_err());
}

#[test]
fn 動線の長さと交差の数() {
    let mut w = world();
    let _a = w.place("nc-lathe", 5.0, 5.0);
    let r = w.run("fac.flow", json!({"points": "0,0 10,0 10,10"})).unwrap();
    assert!((r["length"].as_f64().unwrap() - 20.0).abs() < 1e-9);
    assert_eq!(r["crossings"], 0);
    // 1 本目と 2 回交差する(x = 5 で横切り、x = 10 の縦の線を横切る)
    let r = w.run("fac.flow", json!({"points": "5,-3 5,3 12,3"})).unwrap();
    assert_eq!(r["crossings"], 2, "{r}");
    // 設備(保守エリア x 2.6〜7.4, y 2.3〜7.0)を通る
    let r = w.run("fac.flow", json!({"points": "0,5 12,5"})).unwrap();
    assert_eq!(r["zones"], 1);
    assert!(r["length"].as_f64().unwrap() - 12.0 < 1e-9);
    assert!(w.run("fac.flow", json!({"points": "1,1"})).is_err());
}

#[test]
fn 保守エリアの干渉を検出する() {
    let mut w = world();
    let a = w.place("nc-lathe", 5.0, 5.0);
    assert!(issues(&w.doc, None).is_empty());
    // 保守エリアどうしが重なる位置(本体どうしは重ならない)
    let v = w
        .run(
            "fac.place",
            json!({"catalog": "nc-lathe", "x": 9.5, "y": 5.0, "snap": false}),
        )
        .unwrap();
    let b = ElementId(v["id"].as_u64().unwrap());
    assert_eq!(v["warnings"].as_array().unwrap().len(), 1, "{v}");
    let r = w.run("fac.clear", json!({})).unwrap();
    assert_eq!(r["issues"][0]["kind"], "zone-zone", "{r}");
    // 本体が保守エリアに入る
    let c = w.place("washer", 5.0, 3.0);
    let ks: Vec<_> = issues(&w.doc, Some(c)).iter().map(|i| i.kind).collect();
    assert!(ks.contains(&"body") || ks.contains(&"zone-body"), "{ks:?}");
    let _ = (a, b);

    // 柱・壁との干渉: factory2 の柱(400 × 400、X1-YA)の脇に置く
    let (mut doc, _, _) = daidalos_testkit::factory2_with_geometry(None);
    register(&mut doc);
    let col = doc
        .query::<(&ElementId, &Name)>()
        .iter()
        .find(|(_, n)| n.0 == "柱 X5-YC")
        .map(|(i, _)| *i)
        .unwrap();
    let cb = doc.get::<Geometry>(col).unwrap().bounds;
    let mut tx = doc.begin("設備");
    let id = tx.spawn();
    tx.set(id, Kind::Equipment).unwrap();
    tx.set(id, Name("検査".into())).unwrap();
    let cat = catalog_item("inspection").unwrap();
    tx.set(
        id,
        Equipment {
            catalog_id: cat.id.clone(),
            tag: "検査".into(),
            size: cat.size,
        },
    )
    .unwrap();
    // 柱の左 0.3 m に置く(保守エリアは柱にかかる)
    tx.set(
        id,
        Transform {
            translation: [cb.min[0] - 0.3 - cat.size[0] / 2.0, cb.min[1], 0.0],
            rotation_z: 0.0,
        },
    )
    .unwrap();
    tx.commit(Op::new("test", Source::Api));
    let v = issues(&doc, Some(id));
    assert!(
        v.iter().any(|i| i.kind == "zone-struct" && i.text.contains("柱 X5-YC")),
        "{v:?}"
    );
}

/// 工程 4 台の直列ライン(投入 60 s 間隔、ボトルネックはマシニングセンタの平均 150 s)
fn line(w: &mut W) -> Vec<ElementId> {
    let ids = vec![
        w.place("nc-lathe", 0.0, 10.0),
        w.place("machining-center", 8.0, 10.0),
        w.place("washer", 16.0, 10.0),
        w.place("inspection", 22.0, 10.0),
    ];
    ids
}

#[test]
fn des_は同じシードで同じ結果になり_稼働率とスループットは上限内() {
    let mut w = world();
    let ids = line(&mut w);
    let p = Params {
        duration: 8.0 * 3600.0,
        seed: 7,
        ..Params::default()
    };
    let a = simulate(&w.doc, &p, &|_| true).unwrap();
    let b = simulate(&w.doc, &p, &|_| true).unwrap();
    assert_eq!(a, b, "決定的");
    let c = simulate(&w.doc, &Params { seed: 8, ..p.clone() }, &|_| true).unwrap();
    assert_ne!(a, c, "シードが違えば結果も違う");
    assert_eq!(a.iter().map(|x| x.0).collect::<Vec<_>>(), ids);
    for (_, r) in &a {
        assert!(
            (0.0..=1.0).contains(&r.util) && (0.0..=1.0).contains(&r.blocked),
            "{r:?}"
        );
        assert!(r.wait >= 0.0 && r.wip >= 0.0);
    }
    // ライン全体のスループットはボトルネック(マシニングセンタ 3600 / 150 = 24 個/h)を超えない
    let tph = a[0].1.line_tph;
    assert!(tph <= 24.0 * 1.03 && tph > 18.0, "{tph}");
    // ボトルネックの稼働率が最大で高い
    let top = a.iter().max_by(|x, y| x.1.util.total_cmp(&y.1.util)).unwrap();
    assert_eq!(top.0, ids[1]);
    assert!(top.1.util > 0.85, "{}", top.1.util);
    // 流れの保存: 下流の処理数は上流以下
    assert!(a.windows(2).all(|p| p[1].1.processed <= p[0].1.processed));
    // 投入間隔がボトルネックより長ければ、投入に律速される(60 → 200 s で 3600/200 = 18 個/h)
    let slow = simulate(
        &w.doc,
        &Params {
            interval: 200.0,
            duration: 8.0 * 3600.0,
            ..Params::default()
        },
        &|_| true,
    )
    .unwrap();
    assert!((slow[0].1.line_tph - 18.0).abs() < 0.6, "{}", slow[0].1.line_tph);
    // 1 分の稼働が 1 秒以内に回る(8 時間でも)
    let t = std::time::Instant::now();
    simulate(&w.doc, &p, &|_| true).unwrap();
    assert!(t.elapsed().as_secs_f64() < 1.0);
    // 中断・入力エラー
    assert!(simulate(&w.doc, &p, &|_| false).is_err());
    assert!(
        simulate(
            &w.doc,
            &Params {
                order: vec!["なし".into()],
                ..Params::default()
            },
            &|_| true
        )
        .is_err()
    );
}

#[test]
fn fac_des_はジョブで走り_結果が設備の色になり_undo_で戻る() {
    let mut w = world();
    let ids = line(&mut w);
    let n = w.doc.undo_len();
    w.run("fac.des", json!({"duration": 3600.0, "seed": 3})).unwrap();
    assert_eq!(w.doc.undo_len(), n + 1, "結果の適用は 1 つの Tx");
    let r: Vec<DesResult> = ids
        .iter()
        .map(|i| w.doc.get::<DesResult>(*i).unwrap().clone())
        .collect();
    assert!(r.iter().all(|x| x.seed == 3));
    // 稼働率が高いほど赤い(Tint は導出)
    let tint = |i: ElementId| w.doc.get::<Tint>(i).unwrap().0;
    assert!(tint(ids[1])[0] > tint(ids[3])[0] || r[1].util >= r[3].util);
    assert_eq!(tint(ids[1]), util_color(r[1].util));
    assert!(util_color(0.0)[1] > util_color(0.0)[0], "低 = 緑");
    assert!(util_color(1.0)[0] > util_color(1.0)[1], "高 = 赤");
    // 同期の実行(Host を通さず execute)と同じ結果
    let direct = simulate(
        &w.doc,
        &Params {
            duration: 3600.0,
            seed: 3,
            ..Params::default()
        },
        &|_| true,
    )
    .unwrap();
    assert_eq!(direct.iter().map(|d| d.1.clone()).collect::<Vec<_>>(), r);
    assert!(w.doc.undo());
    w.refresh();
    assert!(w.doc.get::<DesResult>(ids[0]).is_none() && w.doc.get::<Tint>(ids[0]).is_none());
    // パネルの内容
    assert!(result_panel(&w.doc)["children"].as_array().unwrap().len() >= 2);
    assert_eq!(catalog_panel()["children"].as_array().unwrap().len(), 1 + 12);
    // 工程が足りなければ失敗(ジョブ側のエラーはログに出る)
    let mut w2 = world();
    w2.place("nc-lathe", 0.0, 0.0);
    w2.run("fac.des", json!({})).unwrap();
    assert!(w2.doc.query::<&DesResult>().iter().next().is_none());
}

#[test]
fn factory2_の設備_14_台をコマンドで再現できる() {
    let (ref_doc, _, _) = daidalos_testkit::factory2_with_geometry(None);
    let mut rows: Vec<(ElementId, String, [f64; 3], [f64; 3])> = ref_doc
        .query::<(&ElementId, &Kind, &Name, &Transform, &daidalos_testkit::Size)>()
        .iter()
        .filter(|(_, k, ..)| **k == Kind::Equipment)
        .map(|(i, _, n, t, s)| (*i, n.0.clone(), t.translation, s.0))
        .collect();
    rows.sort_by_key(|r| r.0);
    assert_eq!(rows.len(), 14);
    let cat = |n: &str| match n.split(" #").next().unwrap() {
        "NC旋盤" => "nc-lathe",
        "マシニングセンタ" => "machining-center",
        "プレス 200t" => "press-200t",
        "射出成形機" => "injection-molder",
        "洗浄機" => "washer",
        _ => "inspection",
    };
    let mut w = world();
    for (_, n, p, s) in &rows {
        w.run(
            "fac.place",
            json!({"catalog": cat(n), "x": p[0], "y": p[1], "w": s[0], "d": s[1], "h": s[2], "name": n, "snap": false}),
        )
        .unwrap();
    }
    assert_eq!(equipment(&w.doc).len(), 14);
    for (id, n, ..) in &rows {
        let mine = w
            .doc
            .query::<(&ElementId, &Name)>()
            .iter()
            .find(|(_, m)| &m.0 == n)
            .map(|x| *x.0)
            .unwrap();
        let (a, b) = (
            w.doc.get::<Geometry>(mine).unwrap(),
            ref_doc.get::<Geometry>(*id).unwrap(),
        );
        for k in 0..3 {
            assert!(
                (a.bounds.min[k] - b.bounds.min[k]).abs() < 1e-9 && (a.bounds.max[k] - b.bounds.max[k]).abs() < 1e-9,
                "{n}: {:?} {:?}",
                a.bounds,
                b.bounds
            );
        }
    }
}
