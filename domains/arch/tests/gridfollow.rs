//! 通り芯の連動: X2 を動かすと乗っている壁・柱・梁・開口・室が追従する。

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use daidalos_arch::*;
use daidalos_command::{Context, Source};
use daidalos_contrib::{Host, Loader, Manifest, NativePlugin};
use daidalos_core::components::{Elevation, GridLine, GridRef, Kind, Name};
use daidalos_core::{Document, ElementId, Op};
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
    host: Host,
    sel: Arc<Mutex<Vec<ElementId>>>,
    x: Vec<ElementId>,
    y: Vec<ElementId>,
}

fn new_world() -> W {
    let mut doc = Document::new();
    daidalos_testkit::register(&mut doc);
    daidalos_geom::register(&mut doc);
    register(&mut doc);
    let mut tx = doc.begin("新規");
    let el = |tx: &mut daidalos_core::Tx, k: Kind, n: &str| {
        let id = tx.spawn();
        tx.set(id, k).unwrap();
        tx.set(id, Name(n.into())).unwrap();
        id
    };
    let fl = el(&mut tx, Kind::Level, "1FL");
    tx.set(fl, Elevation(0.0)).unwrap();
    let (mut x, mut y) = (vec![], vec![]);
    for (n, v) in [("X1", 0.0), ("X2", 6.0), ("X3", 12.0)] {
        let id = el(&mut tx, Kind::Grid, n);
        tx.set(
            id,
            GridLine {
                start: [v, -2.0],
                end: [v, 10.0],
            },
        )
        .unwrap();
        x.push(id);
    }
    for (n, v) in [("Y1", 0.0), ("Y2", 8.0)] {
        let id = el(&mut tx, Kind::Grid, n);
        tx.set(
            id,
            GridLine {
                start: [-2.0, v],
                end: [14.0, v],
            },
        )
        .unwrap();
        y.push(id);
    }
    // 柱 3 本(X1/Y1・X2/Y1・X3/Y1)と、柱の間の梁 2 本。梁は柱の位置と同じ座標に端点がある
    for (i, g) in x.iter().enumerate() {
        let px = i as f64 * 6.0;
        let id = el(&mut tx, Kind::Column, &format!("柱{}", i + 1));
        tx.set(
            id,
            daidalos_testkit::Line {
                start: [px, 0.0, 0.0],
                end: [px, 0.0, 3.0],
            },
        )
        .unwrap();
        tx.set(id, GridRef(vec![*g, y[0]])).unwrap();
    }
    for i in 0..2 {
        let id = el(&mut tx, Kind::Beam, &format!("梁{}", i + 1));
        let (a, b) = (i as f64 * 6.0, (i + 1) as f64 * 6.0);
        tx.set(
            id,
            daidalos_testkit::Line {
                start: [a, 0.0, 3.0],
                end: [b, 0.0, 3.0],
            },
        )
        .unwrap();
        tx.set(id, GridRef(vec![y[0]])).unwrap();
    }
    tx.commit(Op::new("test.new", Source::Api));
    let mut host = Host::load(&[PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../domains")]);
    let sel = Arc::new(Mutex::new(Vec::new()));
    host.set_loader(daidalos_command::Tier::Native, Arc::new(L(sel.clone())));
    W { doc, host, sel, x, y }
}

impl W {
    fn run(&mut self, id: &str, args: Value) -> Result<Value, String> {
        let mut cx = Context::new("arch");
        for s in self.sel.lock().unwrap().iter() {
            cx = cx.select(&self.doc.get::<Kind>(*s).map_or("Dim".into(), |k| format!("{k:?}")), 1);
        }
        match self.host.execute(&mut self.doc, &cx, id, args, Source::Api) {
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

    fn by(&self, k: Kind, name: &str) -> ElementId {
        self.doc
            .query::<(&ElementId, &Kind, &Name)>()
            .iter()
            .find(|(_, kk, n)| **kk == k && n.0 == name)
            .map(|x| *x.0)
            .unwrap()
    }

    fn line(&self, id: ElementId) -> [[f64; 3]; 2] {
        daidalos_arch::grid::line_of(&self.doc, id).unwrap()
    }

    fn select(&self, ids: &[ElementId]) {
        *self.sel.lock().unwrap() = ids.to_vec();
    }
}

fn move_x2(w: &mut W, dx: f64) -> Result<Value, String> {
    w.select(&[w.x[1]]);
    w.run("arch.grid.move", json!({"dx": dx}))
}

#[test]
fn x2_を動かすと壁_柱_梁_開口が理論値で追従し_undo_は_1_回() {
    let mut w = new_world();
    // 通り芯にスナップして描いた壁は端点ごとに通り芯が付く
    let a = w.wall([0.0, 0.0], [6.0, 0.0]);
    let b = w.wall([6.0, 0.0], [12.0, 0.0]);
    let pins = w.doc.get::<GridPins>(a).unwrap();
    assert_eq!((pins.start.len(), pins.end.len()), (2, 2), "X1/Y1 と X2/Y1");
    assert_eq!(w.doc.get::<GridRef>(a).unwrap().0.len(), 3);
    w.select(&[a]);
    w.run("arch.opening", json!({"offset": 2.0, "width": 1.0})).unwrap();
    let o = *w.doc.query::<(&ElementId, &OpeningDef)>().iter().next().unwrap().0;

    let undo0 = w.doc.undo_len();
    let r = move_x2(&mut w, 0.6).unwrap();
    assert_eq!(w.doc.undo_len(), undo0 + 1, "undo 1 回で戻る単位");
    let msg = r["message"].as_str().unwrap();
    assert!(msg.starts_with("通り芯 X2 を 600 mm 移動: "), "{msg}");
    assert!(
        msg.contains("壁 2") && msg.contains("柱 1") && msg.contains("梁 2"),
        "{msg}"
    );

    let (wa, wb) = (*w.doc.get::<WallDef>(a).unwrap(), *w.doc.get::<WallDef>(b).unwrap());
    assert_eq!((wa.start, wa.end), ([0.0, 0.0], [6.6, 0.0]));
    assert_eq!((wb.start, wb.end), ([6.6, 0.0], [12.0, 0.0]), "接続壁も同じ点へ");
    assert!((wa.length() - 6.6).abs() < 1e-9 && (wb.length() - 5.4).abs() < 1e-9);
    let col = w.by(Kind::Column, "柱2");
    assert_eq!(w.line(col)[0], [6.6, 0.0, 0.0]);
    assert_eq!(w.line(col)[1], [6.6, 0.0, 3.0]);
    assert_eq!(
        w.line(w.by(Kind::Column, "柱1"))[0],
        [0.0, 0.0, 0.0],
        "他の柱は動かない"
    );
    let (b1, b2) = (w.line(w.by(Kind::Beam, "梁1")), w.line(w.by(Kind::Beam, "梁2")));
    assert_eq!((b1[1][0], b2[0][0], b2[1][0]), (6.6, 6.6, 12.0), "梁は柱の位置に追従");
    assert_eq!(b1[1][2], 3.0, "高さは保つ");
    // 開口は壁の始点からの距離を保つ
    assert_eq!(w.doc.get::<OpeningDef>(o).unwrap().offset, 2.0);
    assert_eq!(w.doc.get::<GridLine>(w.x[1]).unwrap().start, [6.6, -2.0]);

    assert!(w.doc.undo());
    assert_eq!(w.doc.get::<WallDef>(a).unwrap().end, [6.0, 0.0]);
    assert_eq!(w.doc.get::<WallDef>(b).unwrap().start, [6.0, 0.0]);
    assert_eq!(w.line(col)[0], [6.0, 0.0, 0.0]);
    assert_eq!(w.line(w.by(Kind::Beam, "梁1"))[1], [6.0, 0.0, 3.0]);
    assert_eq!(w.doc.get::<GridLine>(w.x[1]).unwrap().start, [6.0, -2.0]);
}

#[test]
fn 交差しなくなる移動と開口のはみ出しは拒否されて何も変わらない() {
    let mut w = new_world();
    let a = w.wall([0.0, 0.0], [6.0, 0.0]);
    w.select(&[a]);
    w.run("arch.opening", json!({"offset": 2.0, "width": 1.0})).unwrap();
    let n = w.doc.undo_len();
    // X2 を 90° 回すと Y1 と平行になり、柱 2 の交点がなくなる
    w.select(&[w.x[1]]);
    let e = w.run("arch.grid.rotate", json!({"angle": 90.0})).unwrap_err();
    assert!(e.contains("交差しなくなる"), "{e}");
    // 壁を開口の位置より短くする
    let e = move_x2(&mut w, -5.0).unwrap_err();
    assert!(e.contains("はみ出す"), "{e}");
    assert_eq!(w.doc.undo_len(), n);
    assert_eq!(w.doc.get::<WallDef>(a).unwrap().end, [6.0, 0.0]);
    assert_eq!(w.doc.get::<GridLine>(w.x[1]).unwrap().start, [6.0, -2.0]);
}

#[test]
fn dry_run_は変更せず_moved_を返す() {
    let mut w = new_world();
    let a = w.wall([0.0, 0.0], [6.0, 0.0]);
    let n = w.doc.undo_len();
    w.select(&[w.x[1]]);
    let r = w
        .run(
            "arch.grid.move",
            json!({"dx": 0.6, "dy": 0.0, "dz": 0.0, "dry_run": true}),
        )
        .unwrap();
    assert_eq!(w.doc.undo_len(), n);
    assert_eq!(w.doc.get::<WallDef>(a).unwrap().end, [6.0, 0.0]);
    let moved = r["moved"].as_array().unwrap();
    // 壁 1・柱 1・梁 2・通り芯 1
    assert_eq!(moved.len(), 5, "{r}");
    let m = moved.iter().find(|m| m["id"] == json!(w.x[1].0)).unwrap();
    assert!((m["delta"][0].as_f64().unwrap() - 0.6).abs() < 1e-9);
    assert_eq!(
        (
            r["added"].as_array().unwrap().len(),
            r["removed"].as_array().unwrap().len()
        ),
        (0, 0)
    );
}

#[test]
fn 通り芯の寸法を編集すると_基準を固定して後ろ側が動く() {
    let mut w = new_world();
    let a = w.wall([0.0, 0.0], [6.0, 0.0]);
    w.run("arch.grid.dim", json!({"a": "X1", "b": "X2"})).unwrap();
    let d = *w.doc.query::<(&ElementId, &GridDim)>().iter().next().unwrap().0;
    assert!((w.doc.get::<GridDim>(d).unwrap().points(&w.doc).unwrap().2 - 6.0).abs() < 1e-9);
    w.select(&[d]);
    let r = w.run("arch.grid.dimedit", json!({"value": "7.5"})).unwrap();
    assert!(r["message"].as_str().unwrap().contains("X2 を 7500 mm"));
    assert_eq!(w.doc.get::<GridLine>(w.x[0]).unwrap().start[0], 0.0);
    assert_eq!(w.doc.get::<GridLine>(w.x[1]).unwrap().start[0], 7.5);
    assert_eq!(w.doc.get::<GridLine>(w.x[2]).unwrap().start[0], 12.0, "X3 は動かない");
    assert_eq!(w.doc.get::<WallDef>(a).unwrap().end, [7.5, 0.0]);
    // 基準を入れ替える(b を固定して a が動く)
    w.run("arch.grid.dimedit", json!({"value": "6", "fix": "b"})).unwrap();
    assert_eq!(w.doc.get::<GridLine>(w.x[0]).unwrap().start[0], 1.5);
    // 名前指定(一時寸法の経路)
    w.run(
        "arch.grid.dimedit",
        json!({"fixed": "X2", "moving": "X3", "value": "5"}),
    )
    .unwrap();
    assert_eq!(w.doc.get::<GridLine>(w.x[2]).unwrap().start[0], 12.5);
}

#[test]
fn 間隔表はシリーズの基準から順に決め直す() {
    let mut w = new_world();
    let r = w.run("arch.grid.spacing", json!({"series": "X"})).unwrap();
    assert_eq!(r["spacings"], json!([6.0, 6.0]));
    assert_eq!(r["base"], "X1");
    w.run("arch.grid.spacing", json!({"series": "X", "spacings": "5, 4.5"}))
        .unwrap();
    let xs: Vec<f64> =
        w.x.iter()
            .map(|i| w.doc.get::<GridLine>(*i).unwrap().start[0])
            .collect();
    assert_eq!(xs, vec![0.0, 5.0, 9.5]);
    assert_eq!(w.line(w.by(Kind::Column, "柱3"))[0][0], 9.5);
    assert!(
        w.run("arch.grid.spacing", json!({"series": "X", "spacings": "5"}))
            .is_err()
    );
}

#[test]
fn bind_は既存の壁と柱に参照を付け_許容外は付けない() {
    let mut w = new_world();
    let a = w.wall_unsnapped([0.0, 0.0], [6.0, 0.0]);
    let c = w.wall_unsnapped([6.0, 0.02], [12.0, 0.02]);
    assert!(w.doc.get::<GridPins>(a).is_none());
    // 柱は GridRef を外してから結びつけ直す
    let col = w.by(Kind::Column, "柱2");
    let mut tx = w.doc.begin("x");
    tx.remove::<GridRef>(col).unwrap();
    tx.commit(Op::new("t", Source::Api));
    let r = w.run("arch.grid.bind", json!({"tol": 5.0})).unwrap();
    assert!(r["count"].as_u64().unwrap() >= 4);
    assert_eq!(w.doc.get::<GridPins>(a).unwrap().end, vec![w.x[1], w.y[0]]);
    assert_eq!(
        w.doc.get::<GridPins>(c).unwrap().start,
        vec![w.x[1]],
        "20 mm ずれた端は Y1 に結びつかない"
    );
    assert_eq!(w.doc.get::<GridRef>(col).unwrap().0.len(), 2);
    move_x2(&mut w, 1.0).unwrap();
    assert_eq!(w.doc.get::<WallDef>(a).unwrap().end, [7.0, 0.0]);
    assert!((w.doc.get::<WallDef>(c).unwrap().start[0] - 7.0).abs() < 1e-9);
}

impl W {
    fn wall_unsnapped(&mut self, a: [f64; 2], b: [f64; 2]) -> ElementId {
        let v = self
            .run(
                "arch.wall",
                json!({"x0": a[0], "y0": a[1], "x1": b[0], "y1": b[1], "snap": false}),
            )
            .unwrap();
        ElementId(v["id"].as_u64().unwrap())
    }

    fn rect(&mut self) -> ElementId {
        [
            ([0.0, 0.0], [12.0, 0.0]),
            ([12.0, 0.0], [12.0, 8.0]),
            ([12.0, 8.0], [0.0, 8.0]),
            ([0.0, 8.0], [0.0, 0.0]),
        ]
        .into_iter()
        .for_each(|(a, b)| {
            self.wall(a, b);
        });
        self.run("arch.room", json!({"level": "1FL", "name": "居間"})).unwrap();
        self.by(Kind::Room, "居間")
    }
}

fn area(w: &W, r: ElementId) -> f64 {
    signed_area(&w.doc.get::<RoomDef>(r).unwrap().boundary).abs()
}

#[test]
fn 室を動かすと囲む壁が動き_辺を動かすと面積が変わる() {
    let mut w = new_world();
    let room = w.rect();
    assert!((area(&w, room) - 96.0).abs() < 1e-6);
    let n = w.doc.undo_len();
    w.select(&[room]);
    let r = w
        .run("arch.room.move", json!({"dx": 1.0, "dy": 0.5, "dry_run": true}))
        .unwrap();
    assert_eq!(w.doc.undo_len(), n);
    assert!(r["moved"].as_array().unwrap().len() >= 4);
    w.run("arch.room.move", json!({"dx": 1.0, "dy": 0.5})).unwrap();
    let b = &w.doc.get::<RoomDef>(room).unwrap().boundary;
    assert!(
        b.iter().any(|p| (p[0] - 1.0).abs() < 1e-6 && (p[1] - 0.5).abs() < 1e-6),
        "{b:?}"
    );
    assert!((area(&w, room) - 96.0).abs() < 1e-6);
    assert!(w.doc.undo());
    assert!(
        w.doc
            .get::<RoomDef>(room)
            .unwrap()
            .boundary
            .iter()
            .any(|p| p[0].abs() < 1e-6 && p[1].abs() < 1e-6)
    );
    // 東の辺(x = 12)を外へ 2 m: 面積 96 → 112
    let edge = w
        .doc
        .get::<RoomDef>(room)
        .unwrap()
        .boundary
        .iter()
        .enumerate()
        .find(|(i, p)| {
            let q = w.doc.get::<RoomDef>(room).unwrap().boundary[(i + 1) % 4];
            (p[0] - 12.0).abs() < 1e-6 && (q[0] - 12.0).abs() < 1e-6
        })
        .unwrap()
        .0;
    w.run("arch.room.edge", json!({"edge": edge, "d": 2.0})).unwrap();
    assert!((area(&w, room) - 112.0).abs() < 1e-6, "{}", area(&w, room));
}
