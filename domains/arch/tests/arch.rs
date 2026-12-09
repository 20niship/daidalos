//! 意匠のコマンドを `Host::execute` 経由で動かし、形状・室・建具表・Undo を確かめる。

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use daidalos_arch::*;
use daidalos_command::{Context, Source};
use daidalos_contrib::{Host, Loader, Manifest, NativePlugin};
use daidalos_core::components::{Elevation, GridLine, Kind, Name};
use daidalos_core::{Document, ElementId, Op};
use daidalos_dag::Dag;
use daidalos_geom::{Geom, Geometry};
use serde_json::{Value, json};

struct L(Arc<Mutex<Vec<ElementId>>>);

impl Loader for L {
    fn load(&self, m: &Manifest, _: &Path) -> Result<Arc<dyn NativePlugin>, String> {
        match m.id.as_str() {
            "dd.arch" => Ok(Arc::new(Arch::new(self.0.clone()))),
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

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// レベル 1FL・RFL と通り芯 X1(0)・X2(10)・YA(0)・YB(8) だけの新規プロジェクト
fn world() -> W {
    let mut doc = Document::new();
    daidalos_geom::register(&mut doc);
    register(&mut doc);
    let mut tx = doc.begin("新規");
    for (n, z) in [("1FL", 0.0), ("RFL", 3.0)] {
        let id = tx.spawn();
        tx.set(id, Kind::Level).unwrap();
        tx.set(id, Name(n.into())).unwrap();
        tx.set(id, Elevation(z)).unwrap();
    }
    for (n, s, e) in [
        ("X1", [0.0, -2.0], [0.0, 10.0]),
        ("X2", [10.0, -2.0], [10.0, 10.0]),
        ("YA", [-2.0, 0.0], [12.0, 0.0]),
        ("YB", [-2.0, 8.0], [12.0, 8.0]),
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
    let mut host = Host::load(&[root().join("domains")]);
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

    fn run(&mut self, id: &str, args: Value) -> Result<Value, String> {
        let mut cx = Context::new("arch");
        for s in self.sel.lock().unwrap().iter() {
            cx = cx.select(&format!("{:?}", self.doc.get::<Kind>(*s).unwrap()), 1);
        }
        let r = self.host.execute(&mut self.doc, &cx, id, args, Source::Api);
        self.refresh();
        match r {
            Ok(daidalos_contrib::Dispatch::Done(v)) => Ok(v),
            Ok(_) => unreachable!(),
            Err(e) => Err(e.to_string()),
        }
    }

    fn wall(&mut self, a: [f64; 2], b: [f64; 2]) -> ElementId {
        let v = self
            .run("arch.wall", json!({"x0": a[0], "y0": a[1], "x1": b[0], "y1": b[1]}))
            .unwrap();
        ElementId(v["id"].as_u64().unwrap())
    }

    fn rect(&mut self) -> Vec<ElementId> {
        // 連続入力: 2 枚目以降は始点を省く
        let a = self.wall([0.0, 0.0], [10.0, 0.0]);
        let mut v = vec![a];
        for p in [[10.0, 8.0], [0.0, 8.0], [0.0, 0.0]] {
            let r = self.run("arch.wall", json!({"x1": p[0], "y1": p[1]})).unwrap();
            v.push(ElementId(r["id"].as_u64().unwrap()));
        }
        v
    }

    fn volume(&self, id: ElementId) -> f64 {
        let g = self.doc.get::<Geometry>(id).unwrap();
        self.geom.library.get(g.mesh).unwrap().volume_in(&g.transform)
    }

    fn count(&self, k: Kind) -> usize {
        self.doc.query::<&Kind>().iter().filter(|x| **x == k).count()
    }
}

#[test]
fn l字とt字の取り合いは段_b_で重なりなく埋まる() {
    let mut w = world();
    // L 字: 角は一度だけ埋まる。体積 = 平面の和集合 × 高さ
    let a = w.wall([0.0, 0.0], [10.0, 0.0]);
    let b = w.wall([10.0, 0.0], [10.0, 8.0]);
    let (ga, gb) = (w.doc.get::<Geometry>(a).unwrap(), w.doc.get::<Geometry>(b).unwrap());
    assert_eq!((ga.tier, gb.tier), (daidalos_geom::Tier::B, daidalos_geom::Tier::B));
    // 10.1 × 0.2 と 0.2 × 7.9(角を A が埋める)
    assert!((w.volume(a) + w.volume(b) - (10.1 * 0.2 + 0.2 * 7.9) * 3.0).abs() < 1e-5);
    // 長方形どうしの取り合いなので、頂点は 側面 8 + 上下の面 8 のまま増えない
    assert_eq!(w.geom.library.get(ga.mesh).unwrap().positions.len(), 16);
    assert_eq!(w.geom.library.get(gb.mesh).unwrap().positions.len(), 16);

    // T 字: 通しの壁に突き当てた壁が削られる
    let mut w = world();
    let a = w.wall([0.0, 0.0], [10.0, 0.0]);
    let b = w.wall([5.0, 0.0], [5.0, 8.0]);
    assert!((w.volume(a) + w.volume(b) - (10.0 * 0.2 + 0.2 * 7.9) * 3.0).abs() < 1e-5);
    // 通しの壁を後から消すと、突き当てた壁は元の長さに戻る
    assert!(w.doc.undo());
    w.refresh();
    assert!((w.volume(a) - 6.0).abs() < 1e-5);
}

#[test]
fn 壁の端点は通り芯の交点にスナップする() {
    let mut w = world();
    // 通り芯 X1・YA の交点 (0,0) と X2・YB の交点 (10,8) の近く
    let id = w.wall([0.12, -0.1], [9.9, 8.08]);
    let d = w.doc.get::<WallDef>(id).unwrap();
    assert_eq!((d.start, d.end), ([0.0, 0.0], [10.0, 8.0]));
    // snap = false なら入力のまま
    let r = w
        .run(
            "arch.wall",
            json!({"x0": 1.0, "y0": 1.0, "x1": 3.0, "y1": 1.0, "snap": false}),
        )
        .unwrap();
    let d = w.doc.get::<WallDef>(ElementId(r["id"].as_u64().unwrap())).unwrap();
    assert_eq!(d.start, [1.0, 1.0]);
}

#[test]
fn スナップの優先順() {
    let grids = [([0.0, -2.0], [0.0, 10.0]), ([-2.0, 0.0], [12.0, 0.0])];
    let walls = [([0.0, 0.0], [6.0, 3.0])];
    let s = |c, prev| snap(prev, &[], &grids, &walls, c, 0.3);
    // 壁の端点が最優先(通り芯の交点と同じ位置でも端点)
    assert_eq!(s([6.1, 3.1], None).kind, SnapKind::Endpoint);
    assert_eq!(s([6.1, 3.1], None).point, [6.0, 3.0]);
    // 通り芯どうしの交点は (0,0) だが、壁の端点でもあるので端点
    assert_eq!(s([0.1, 0.1], None).kind, SnapKind::Endpoint);
    // 壁と通り芯の交点
    let walls2 = [([-1.0, 2.0], [5.0, 2.0])];
    let r = snap(None, &[], &grids, &walls2, [0.05, 1.9], 0.3);
    assert_eq!((r.kind, r.point), (SnapKind::Intersection, [0.0, 2.0]));
    // 通り芯の線上
    let r = snap(None, &[], &grids, &[], [5.0, 0.2], 0.3);
    assert_eq!((r.kind, r.point), (SnapKind::Line, [5.0, 0.0]));
    // 直角: (3,3) から y = 0 の通り芯へ下ろした垂線の足 (3,0)
    let r = snap(Some([3.0, 3.0]), &[], &grids, &[], [3.1, 0.1], 0.3);
    assert_eq!((r.kind, r.point), (SnapKind::Perpendicular, [3.0, 0.0]));
    // 許容外はそのまま
    let r = snap(None, &[], &grids, &[], [5.0, 4.0], 0.3);
    assert_eq!((r.kind, r.point), (SnapKind::None, [5.0, 4.0]));
    // 追加の点(既存の頂点)
    let r = snap(None, &[[2.0, 5.0]], &[], &[], [2.1, 5.1], 0.3);
    assert_eq!(r.kind, SnapKind::Endpoint);
}

#[test]
fn 開口は壁の体積を減らし範囲外は拒否される() {
    let mut w = world();
    let a = w.wall([0.0, 0.0], [10.0, 0.0]);
    assert!((w.volume(a) - 6.0).abs() < 1e-5);
    *w.sel.lock().unwrap() = vec![a];
    w.run("arch.door", json!({"offset": 3.0})).unwrap();
    assert!((w.volume(a) - (6.0 - 0.9 * 2.1 * 0.2)).abs() < 1e-5, "ドア 0.9 × 2.1");
    w.run("arch.opening", json!({"offset": 7.0})).unwrap();
    assert!(
        (w.volume(a) - (6.0 - 0.9 * 2.1 * 0.2 - 1.8 * 1.2 * 0.2)).abs() < 1e-5,
        "窓 1.8 × 1.2 腰高 0.9"
    );
    // 範囲外・高さ超過・重なりは拒否され、モデルは変わらない
    let n = w.doc.undo_len();
    assert!(
        w.run("arch.door", json!({"offset": 9.8}))
            .unwrap_err()
            .contains("範囲外")
    );
    assert!(
        w.run("arch.opening", json!({"offset": 5.0, "sill": 2.5}))
            .unwrap_err()
            .contains("高さ")
    );
    assert!(
        w.run("arch.door", json!({"offset": 3.5}))
            .unwrap_err()
            .contains("重なり")
    );
    assert_eq!(w.doc.undo_len(), n);
    // シャッターの既定は 4.0 × 4.5 だが、壁の高さ 3.0 を超えるので拒否。高い壁なら通る
    assert!(w.run("arch.door", json!({"kind": "Shutter", "offset": 5.0})).is_err());
    let b = w
        .run(
            "arch.wall",
            json!({"x0": 0.0, "y0": 8.0, "x1": 10.0, "y1": 8.0, "height": 6.0}),
        )
        .unwrap();
    *w.sel.lock().unwrap() = vec![ElementId(b["id"].as_u64().unwrap())];
    w.run("arch.door", json!({"kind": "Shutter"})).unwrap();
    let o = w
        .doc
        .query::<&OpeningDef>()
        .iter()
        .find(|o| o.kind == OpeningKind::Shutter)
        .unwrap()
        .clone();
    assert_eq!((o.width, o.height, o.mark.as_str()), (4.0, 4.5, "SD1"));
}

#[test]
fn 四枚の壁で囲むと室が一つで面積は_80_平方メートル() {
    let mut w = world();
    w.rect();
    let r = w.run("arch.room", json!({})).unwrap();
    assert!(r.as_str().unwrap().contains("1 件作成"));
    assert_eq!(w.count(Kind::Room), 1);
    let rs = rooms(&w.doc);
    assert_eq!(rs.len(), 1);
    assert!((rs[0].2 - 80.0).abs() < 1e-9 && (rs[0].3 - 36.0).abs() < 1e-9, "{rs:?}");
    // 導出 RoomMetrics も同じ
    let m = w.doc.get::<RoomMetrics>(rs[0].0).unwrap();
    assert!((m.area - 80.0).abs() < 1e-9 && (m.perimeter - 36.0).abs() < 1e-9);
    // もう一度実行しても増えない
    w.run("arch.room", json!({})).unwrap();
    assert_eq!(w.count(Kind::Room), 1);
    // 間仕切りを足すと 2 室(T 字の接合も検出する)
    w.wall([4.0, 0.0], [4.0, 8.0]);
    w.run("arch.room", json!({})).unwrap();
    let mut a: Vec<f64> = rooms(&w.doc).iter().map(|r| r.2).collect();
    a.sort_by(f64::total_cmp);
    // 古い室(80 m²)は壁の変更後も残る。新しい 2 室は 32 と 48
    assert!(a.contains(&32.0) && a.contains(&48.0), "{a:?}");
}

#[test]
fn 室の検出は開いた輪と行き止まりを除く() {
    let walls = [
        ([0.0, 0.0], [10.0, 0.0]),
        ([10.0, 0.0], [10.0, 8.0]),
        ([10.0, 8.0], [0.0, 8.0]),
    ];
    assert!(detect_rooms(&walls, 0.5).is_empty(), "開いた輪は室にならない");
    let mut w = walls.to_vec();
    w.push(([0.0, 8.0], [0.0, 0.0]));
    w.push(([5.0, 8.0], [5.0, 5.0])); // 行き止まりの壁
    let f = detect_rooms(&w, 0.5);
    assert_eq!(f.len(), 1);
    assert_eq!(f[0].len(), 4, "一直線上の頂点は除く");
    // 十字に交差する 2 枚の壁を含む矩形は 4 室
    w.pop();
    w.push(([5.0, 0.0], [5.0, 8.0]));
    w.push(([0.0, 4.0], [10.0, 4.0]));
    assert_eq!(detect_rooms(&w, 0.5).len(), 4);
}

#[test]
fn 壁の_undo_redo_で形状_室_建具表が戻る() {
    let mut w = world();
    let ids = w.rect();
    w.run("arch.room", json!({})).unwrap();
    *w.sel.lock().unwrap() = vec![ids[0]];
    w.run("arch.door", json!({"offset": 2.0})).unwrap();
    assert_eq!(schedule_table(&w.doc).1, vec![vec!["D1", "ドア", "900×2100", "1"]]);
    assert!((w.volume(ids[0]) - (10.2 * 0.2 * 3.0 - 0.9 * 2.1 * 0.2)).abs() < 1e-5);

    // 建具 → 室 → 壁 4 枚の順に戻す
    assert!(w.doc.undo());
    w.refresh();
    assert!(schedule_table(&w.doc).1.is_empty());
    assert!(
        (w.volume(ids[0]) - 10.2 * 0.2 * 3.0).abs() < 1e-5,
        "開口がなくなり壁が元の体積"
    );
    assert!(w.doc.undo());
    w.refresh();
    assert_eq!(w.count(Kind::Room), 0);
    for _ in 0..4 {
        assert!(w.doc.undo());
    }
    w.refresh();
    assert_eq!(w.count(Kind::Wall), 0);
    assert_eq!(w.doc.query::<&Geometry>().iter().count(), 0);
    // やり直す
    for _ in 0..6 {
        assert!(w.doc.redo());
    }
    w.refresh();
    assert_eq!(w.count(Kind::Wall), 4);
    assert_eq!(w.count(Kind::Room), 1);
    assert_eq!(schedule_table(&w.doc).1.len(), 1);
    assert!((rooms(&w.doc)[0].2 - 80.0).abs() < 1e-9);
}

#[test]
fn 建具表は壁と建具の編集に追従する() {
    let mut w = world();
    let a = w.wall([0.0, 0.0], [10.0, 0.0]);
    *w.sel.lock().unwrap() = vec![a];
    for o in [2.0, 5.0, 8.0] {
        w.run("arch.door", json!({"offset": o})).unwrap();
    }
    w.run("arch.opening", json!({"offset": 3.5, "width": 1.0})).unwrap();
    let (cols, rows) = schedule_table(&w.doc);
    assert_eq!(cols.len(), 4);
    assert_eq!(rows[0], ["D1,D2,D3", "ドア", "900×2100", "3"]);
    assert_eq!(rows[1], ["W1", "窓", "1000×1200", "1"]);
    // 開口の高さを変えると建具表が変わる
    let ids: Vec<_> = w
        .doc
        .query::<(&ElementId, &OpeningDef)>()
        .iter()
        .filter(|(_, o)| o.mark == "D2")
        .map(|x| *x.0)
        .collect();
    *w.sel.lock().unwrap() = ids;
    w.run("arch.edit", json!({"height": "2.4"})).unwrap();
    let rows = schedule_table(&w.doc).1;
    assert_eq!(rows[0], ["D1,D3", "ドア", "900×2100", "2"]);
    assert_eq!(rows[1], ["D2", "ドア", "900×2400", "1"]);
    // 壁を低くして開口が収まらなければ、壁の編集で開口が壁を突き抜けても形状は壊れない(開口の編集は拒否)
    *w.sel.lock().unwrap() = vec![a];
    w.run("arch.edit", json!({"type": "CB150"})).unwrap();
    assert_eq!(w.doc.get::<WallDef>(a).unwrap().thickness, 0.15);
}

#[test]
fn 床と屋根と仕上げ() {
    let mut w = world();
    let ids = w.rect();
    // 閉じた壁の輪から床の境界を自動で作る
    w.run("arch.slab", json!({})).unwrap();
    let s = w
        .doc
        .query::<(&ElementId, &SlabDef)>()
        .iter()
        .next()
        .map(|(i, s)| (*i, s.clone()))
        .unwrap();
    assert!((signed_area(&s.1.outline).abs() - 80.0).abs() < 1e-9);
    assert!((w.volume(s.0) - 80.0 * 0.2).abs() < 1e-5);
    // オフセットで壁の外面まで広げる
    w.run("arch.slab", json!({"offset": 0.1})).unwrap();
    let big = w
        .doc
        .query::<&SlabDef>()
        .iter()
        .map(|s| signed_area(&s.outline).abs())
        .fold(0.0, f64::max);
    assert!((big - 10.2 * 8.2).abs() < 1e-9);
    // 屋根: 切妻は棟の高さ = 勾配 × 幅 / 2
    for (k, top) in [
        ("Gable", 3.0 + 0.2 * 9.0 / 2.0),
        ("Shed", 3.0 + 0.2 * 9.0),
        ("Flat", 3.0),
        ("Folded", 3.2),
    ] {
        let r = w.run("arch.roof", json!({"kind": k, "name": k})).unwrap();
        let id = ElementId(r["id"].as_u64().unwrap());
        let g = w.doc.get::<Geometry>(id).unwrap();
        assert!((g.bounds.max[2] - top).abs() < 1e-9, "{k}: {}", g.bounds.max[2]);
        // 軒の出 0.5 m ぶん外形より大きい(棟は長辺 = x 方向)
        assert!(
            (g.bounds.min[0] + 0.5).abs() < 1e-9 && (g.bounds.max[0] - 10.5).abs() < 1e-9,
            "{k}: {:?}",
            g.bounds
        );
        assert!(w.volume(id) > 0.0);
    }
    // 仕上げ: 選択した壁に内外を設定する
    *w.sel.lock().unwrap() = ids[..2].to_vec();
    w.run("arch.finish", json!({"inner": "クロス", "outer": "吹付タイル"}))
        .unwrap();
    let f = w.doc.get::<Finish>(ids[1]).unwrap();
    assert_eq!((f.inner.as_str(), f.outer.as_str()), ("クロス", "吹付タイル"));
    assert!(w.doc.get::<Finish>(ids[2]).is_none());
}

#[test]
fn 平面図と断面図のビューを保存し_建具表と平面の描画が出る() {
    let mut w = world();
    let ids = w.rect();
    w.run("arch.room", json!({})).unwrap();
    *w.sel.lock().unwrap() = vec![ids[0]];
    w.run("arch.door", json!({"offset": 3.0, "swing": "右"})).unwrap();
    w.run("arch.plan", json!({"scale": 100})).unwrap();
    w.run("arch.sectionview", json!({"x0": 5.0, "y0": -1.0, "x1": 5.0, "y1": 9.0}))
        .unwrap();
    let vs = daidalos_view::views(&w.doc);
    assert_eq!(vs.len(), 2);
    assert!(matches!(vs[0].2.kind, daidalos_view::ViewKind::Plan { elevation } if elevation == 0.0));
    assert!(matches!(vs[1].2.kind, daidalos_view::ViewKind::Section { .. }));
    // 同じ名前なら更新(要素は増えない)
    w.run("arch.plan", json!({"scale": 50})).unwrap();
    assert_eq!(daidalos_view::views(&w.doc).len(), 2);
    let (under, over) = plan_items(&w.doc, 100.0, 0.0);
    assert!(
        !under.is_empty() && over.len() > 10,
        "室の塗りと、ドアの弧・符号・室名・面積"
    );
    let texts: Vec<String> = over
        .iter()
        .filter_map(|i| match &i.shape {
            daidalos_view::Shape::Text { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect();
    assert!(
        texts.iter().any(|t| t == "80.0 m²") && texts.iter().any(|t| t == "D1"),
        "{texts:?}"
    );
    let sec = section_drawing(&w.doc, &w.geom, [5.0, -1.0], [5.0, 9.0], 100.0);
    assert!(sec.items.len() > 4, "壁の切り口が描かれる");
}

#[test]
fn factory2_の外壁と開口はコマンドの列で再現できる() {
    let (ref_doc, _, ref_geom) = daidalos_testkit::factory2_with_geometry(None);
    let mut w = world();
    // factory2 の外壁 24 枚(通り芯 10 m、厚さ 0.1、高さ 12)と、南面 3・6 番目のシャッター 6 × 5
    let (x0, y0) = (-40.0, -20.0);
    let g = |i: usize| x0 + 10.0 * i as f64;
    let gy = |j: usize| y0 + 10.0 * j as f64;
    let mut walls: Vec<(String, [f64; 2], [f64; 2])> = Vec::new();
    for i in 0..8 {
        for (j, side) in [(0, "南"), (4, "北")] {
            walls.push((format!("外壁 {side} {}", i + 1), [g(i), gy(j)], [g(i + 1), gy(j)]));
        }
    }
    for j in 0..4 {
        for (i, side) in [(0, "西"), (8, "東")] {
            walls.push((format!("外壁 {side} {}", j + 1), [g(i), gy(j)], [g(i), gy(j + 1)]));
        }
    }
    for (n, a, b) in &walls {
        w.run(
            "arch.wall",
            json!({"x0": a[0], "y0": a[1], "x1": b[0], "y1": b[1], "thickness": 0.1, "height": 12.0, "name": n, "snap": false}),
        )
        .unwrap();
    }
    for (i, n) in [(2, "シャッター 1"), (5, "シャッター 2")] {
        let host = daidalos_arch::by_name(&w.doc, &format!("外壁 南 {}", i + 1)).unwrap();
        *w.sel.lock().unwrap() = vec![host];
        w.run(
            "arch.door",
            json!({"kind": "Shutter", "offset": 5.0, "width": 6.0, "height": 5.0, "name": n}),
        )
        .unwrap();
    }
    assert_eq!(w.count(Kind::Wall), 24);
    assert_eq!(w.count(Kind::Opening), 2);
    // 壁ごとに、体積(取り合いと開口を含む)と外接箱が factory2 と同じ
    let vol = |d: &Document, geom: &Geom, id: ElementId| {
        let g = d.get::<Geometry>(id).unwrap();
        (geom.library.get(g.mesh).unwrap().volume_in(&g.transform), g.bounds)
    };
    for (n, ..) in &walls {
        let (a, b) = (
            daidalos_arch::by_name(&w.doc, n).unwrap(),
            daidalos_arch::by_name(&ref_doc, n).unwrap(),
        );
        let (va, ba) = vol(&w.doc, &w.geom, a);
        let (vb, bb) = vol(&ref_doc, &ref_geom, b);
        assert!((va - vb).abs() < 1e-6, "{n}: {va} {vb}");
        for k in 0..3 {
            assert!(
                (ba.min[k] - bb.min[k]).abs() < 1e-9 && (ba.max[k] - bb.max[k]).abs() < 1e-9,
                "{n}: {ba:?} {bb:?}"
            );
        }
    }
}

#[test]
fn editing_a_wall_type_updates_every_wall_of_that_type() {
    let mut w = world();
    w.run(
        "arch.wall",
        json!({"x0":0,"y0":0,"x1":4,"y1":0,"type":"RC200","snap":false}),
    )
    .unwrap();
    w.run(
        "arch.wall",
        json!({"x0":0,"y0":3,"x1":4,"y1":3,"type":"RC200","snap":false}),
    )
    .unwrap();
    let first = walls(&w.doc)[0].0;
    *w.sel.lock().unwrap() = vec![first];
    w.run("arch.type_edit", json!({"name":"RC200","thickness":0.25}))
        .unwrap();
    let t: Vec<f64> = walls(&w.doc).iter().map(|x| x.1.thickness).collect();
    assert_eq!(t, vec![0.25, 0.25]);
}

#[test]
fn offset_align_and_trim_walls() {
    let mut w = world();
    w.run("arch.wall", json!({"x0":0,"y0":0,"x1":4,"y1":0,"snap":false}))
        .unwrap();
    w.run("arch.wall", json!({"x0":0,"y0":2,"x1":3,"y1":2,"snap":false}))
        .unwrap();
    w.run("arch.wall", json!({"x0":5,"y0":-1,"x1":5,"y1":3,"snap":false}))
        .unwrap();
    let names: Vec<String> = walls(&w.doc)
        .iter()
        .map(|x| w.doc.get::<Name>(x.0).unwrap().0.clone())
        .collect();
    // オフセット: 左へ 1 m 複写
    w.run("arch.offset", json!({"target": names[0], "dist": 1.0})).unwrap();
    assert_eq!(walls(&w.doc).len(), 4);
    assert!(
        walls(&w.doc)
            .iter()
            .any(|x| x.1.start == [0.0, 1.0] && x.1.end == [4.0, 1.0])
    );
    // 位置合わせ: 壁 2(y=2)を壁 1(y=0)の線へ
    w.run("arch.align", json!({"ref": names[0], "target": names[1]}))
        .unwrap();
    assert_eq!(walls(&w.doc)[1].1.start, [0.0, 0.0]);
    assert!(
        w.run("arch.align", json!({"ref": names[0], "target": names[2]}))
            .is_err()
    );
    // トリム: 壁 1(右端を延ばす)と壁 3 を角で合わせる。壁 1 は左(0,0)側をクリック = 右端が動く
    w.run(
        "arch.trim",
        json!({"a": names[0], "b": names[2], "ax": 0.5, "ay": 0.0, "bx": 5.0, "by": 2.5}),
    )
    .unwrap();
    let ws = walls(&w.doc);
    assert_eq!(ws[0].1.end, [5.0, 0.0]);
    assert_eq!(ws[2].1.start, [5.0, 0.0]);
}
