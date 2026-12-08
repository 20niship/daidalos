//! 配管・ダクト・継手のメッシュ共有: 長さ・位置・向きが違っても同じ断面・同じ継手は同じメッシュを使う。
//! `cargo test -p daidalos-mep --test mesh_sharing -- --nocapture --ignored` で 20 万本・5 万継手の鍵数とメモリを出す。

use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;

use daidalos_core::components::Kind;
use daidalos_core::{Document, ElementId};
use daidalos_dag::Dag;
use daidalos_geom::bend::{Station, bend_arc, tube};
use daidalos_geom::{Geom, Geometry, MeshKey, Profile};
use daidalos_mep::Fitting;
use daidalos_testkit::{Diameter, Lcg, Line};

fn setup(doc: &mut Document) -> (Dag, Geom) {
    daidalos_testkit::register(doc);
    daidalos_mep::register(doc);
    daidalos_geom::register(doc);
    let mut dag = Dag::new();
    let g = Geom::new(
        Arc::new(|d, i| daidalos_testkit::spec(d, i).or_else(|| daidalos_mep::spec(d, i))),
        None,
    );
    let inputs: Vec<&str> = daidalos_testkit::GEOM_INPUTS
        .iter()
        .chain(daidalos_mep::GEOM_INPUTS.iter())
        .copied()
        .collect();
    g.rule(&mut dag, doc, &inputs).unwrap();
    (dag, g)
}

fn elbow(a: [f64; 3], b: [f64; 3], c: [f64; 3], w: f64, h: f64, round: bool) -> Fitting {
    Fitting {
        kind: "elbow".into(),
        a,
        b,
        c,
        round,
        w,
        h,
        w2: w,
        h2: h,
    }
}

/// 折れ点 `b`、進入方向 `d0` を水平面内で `deg` 曲げた継手(曲率半径 1.5 倍径)
fn horizontal_elbow(b: [f64; 3], yaw: f64, deg: f64, w: f64, h: f64, round: bool) -> Fitting {
    let th = deg.to_radians();
    let t = 1.5 * w.max(if round { 0.0 } else { h }) * (th / 2.0).tan();
    let (d0, d1) = ([yaw.cos(), yaw.sin()], [(yaw + th).cos(), (yaw + th).sin()]);
    let p = |d: [f64; 2], s: f64| [b[0] + d[0] * s, b[1] + d[1] * s, b[2]];
    elbow(p(d0, -t), b, p(d1, t), w, h, round)
}

fn add(doc: &mut Document, f: Fitting) -> ElementId {
    let mut tx = doc.begin("継手");
    let id = tx.spawn();
    tx.set(id, f).unwrap();
    tx.commit(daidalos_core::Op::new("test", daidalos_core::Source::Api));
    id
}

#[test]
fn 同じ寸法と角度の継手は位置と向きが違っても同じメッシュを共有する() {
    let mut doc = Document::new();
    let (mut dag, g) = setup(&mut doc);
    let w = 0.6;
    let a = add(&mut doc, horizontal_elbow([1.0, 2.0, 3.0], 0.0, 90.0, w, 0.4, false));
    let b = add(&mut doc, horizontal_elbow([-7.0, 5.0, 9.0], 1.0, 90.0, w, 0.4, false));
    // 鉛直面で曲がる継手(幅と高さの割り当てが入れ替わる別の正規形)
    let up = Fitting {
        kind: "elbow".into(),
        a: [0.0, 0.0, 0.0],
        b: [0.0, 0.0, 1.2],
        c: [1.2, 0.0, 1.2],
        round: false,
        w,
        h: 0.4,
        w2: w,
        h2: 0.4,
    };
    let c = add(&mut doc, up);
    dag.recompute(&mut doc);
    let geo = |id| doc.get::<Geometry>(id).unwrap().clone();
    let (ga, gb, gc) = (geo(a), geo(b), geo(c));
    assert_eq!(ga.mesh, gb.mesh);
    assert_ne!(ga.mesh, gc.mesh);
    assert_eq!(g.library.len(), 2);
    // 外接箱は世界座標: 進入点・退出点を含み、継手の寸法(接線長 0.9 + 幅の半分)に収まる
    for (gx, f) in [
        (&ga, horizontal_elbow([1.0, 2.0, 3.0], 0.0, 90.0, w, 0.4, false)),
        (&gb, horizontal_elbow([-7.0, 5.0, 9.0], 1.0, 90.0, w, 0.4, false)),
    ] {
        for p in [f.a, f.c] {
            for k in 0..3 {
                assert!(
                    gx.bounds.min[k] - 0.02 <= p[k] && p[k] <= gx.bounds.max[k] + 0.02,
                    "{p:?} {:?}",
                    gx.bounds
                );
            }
        }
        // 高さ 0.4 の矩形で水平に曲がるので z の厚みは 0.4
        assert!((gx.bounds.max[2] - gx.bounds.min[2] - 0.4).abs() < 0.01);
    }
    // 正規形の体積は回転しても変わらない(剛体)
    assert!((ga.transform.det() - 1.0).abs() < 1e-9 && (gc.transform.det() - 1.0).abs() < 1e-9);
}

#[test]
fn 同じ断面の配管は長さが違っても同じメッシュで長さは変換にある() {
    let mut doc = Document::new();
    let (mut dag, g) = setup(&mut doc);
    let mut ids = Vec::new();
    for (i, len) in [1.0, 2.5, 7.123].into_iter().enumerate() {
        let mut tx = doc.begin("配管");
        let id = tx.spawn();
        tx.set(id, Kind::Pipe).unwrap();
        tx.set(
            id,
            Line {
                start: [0.0, i as f64, 0.0],
                end: [len, i as f64, 0.0],
            },
        )
        .unwrap();
        tx.set(id, Diameter(0.1)).unwrap();
        tx.commit(daidalos_core::Op::new("test", daidalos_core::Source::Api));
        ids.push((id, len));
    }
    dag.recompute(&mut doc);
    assert_eq!(g.library.len(), 1);
    for (id, len) in ids {
        let geo = doc.get::<Geometry>(id).unwrap();
        let m = g.library.get(geo.mesh).unwrap();
        assert!(
            (m.volume_in(&geo.transform) - std::f64::consts::PI * 0.05f64.powi(2) * len * 0.9745).abs()
                < 0.01 * len * 0.0079 + 1e-4
        );
        assert!((geo.bounds.max[0] - len).abs() < 1e-9);
    }
}

fn bytes(m: &daidalos_geom::Mesh) -> usize {
    m.positions.len() * 24 + m.triangles.len() * 12
}

/// 20 万本の配管・ダクト(長さ・口径がばらばら)と 5 万の継手の鍵数とメモリ
#[test]
#[ignore = "計測用"]
fn 計測_メッシュの鍵数とライブラリのメモリ() {
    let mut doc = Document::new();
    let (mut dag, g) = setup(&mut doc);
    let mut rng = Lcg(12345);
    let sizes = [
        0.015, 0.02, 0.025, 0.032, 0.04, 0.05, 0.065, 0.08, 0.1, 0.125, 0.15, 0.2, 0.25, 0.3, 0.4,
    ];
    let mut old_pipe: HashSet<(i64, i64)> = HashSet::new();
    let mut old_pipe_bytes = 0usize;
    let mut tx = doc.begin("計測");
    for i in 0..200_000 {
        let id = tx.spawn();
        let d = sizes[(rng.next_f64() * sizes.len() as f64) as usize];
        let len = 0.3 + rng.next_f64() * 5.7;
        let (x, y) = ((i % 500) as f64 * 7.0, (i / 500) as f64 * 7.0);
        tx.set(id, Kind::Pipe).unwrap();
        tx.set(
            id,
            Line {
                start: [x, y, 0.0],
                end: [x + len, y, 0.0],
            },
        )
        .unwrap();
        tx.set(id, Diameter(d)).unwrap();
        // 変更前の鍵: (断面, 長さ µm)
        if old_pipe.insert(((d * 1e6).round() as i64, (len * 1e6).round() as i64)) {
            old_pipe_bytes += bytes(&daidalos_geom::tier_a::prism(&Profile::Circle { d }, len));
        }
    }
    let angles = [15.0, 22.5, 30.0, 45.0, 60.0, 75.0, 90.0, 120.0];
    let mut old_fit_bytes = 0usize;
    for i in 0..50_000 {
        let id = tx.spawn();
        let w = sizes[(rng.next_f64() * sizes.len() as f64) as usize];
        let deg = angles[(rng.next_f64() * angles.len() as f64) as usize];
        let b = [rng.next_f64() * 3000.0, rng.next_f64() * 3000.0, (i % 10) as f64 * 3.0];
        let f = horizontal_elbow(b, rng.next_f64() * std::f64::consts::TAU, deg, w, w, true);
        // 変更前: 世界座標の頂点のハッシュで鍵が決まるので 1 個ずつ別のメッシュ
        let st: Vec<Station> = bend_arc(f.a, f.b, f.c, 10.0)
            .into_iter()
            .map(|at| Station { at, w, h: w })
            .collect();
        old_fit_bytes += bytes(&tube(&st, true));
        tx.set(id, f).unwrap();
    }
    tx.commit(daidalos_core::Op::new("test", daidalos_core::Source::Api));
    let t0 = std::time::Instant::now();
    dag.recompute(&mut doc);
    let dt = t0.elapsed();
    let keys: BTreeSet<MeshKey> = doc.query::<&Geometry>().iter().map(|g| g.mesh).collect();
    let fit: BTreeSet<MeshKey> = doc
        .query::<(&Geometry, &Fitting)>()
        .iter()
        .map(|(g, _)| g.mesh)
        .collect();
    let new_bytes: usize = keys.iter().map(|k| bytes(&g.library.get(*k).unwrap())).sum();
    println!("derive {dt:?}");
    println!(
        "配管 20 万本: 変更前 {} 鍵 {} KB → 変更後 {} 鍵",
        old_pipe.len(),
        old_pipe_bytes / 1024,
        keys.len() - fit.len()
    );
    println!(
        "継手 5 万個: 変更前 50000 鍵 {} KB → 変更後 {} 鍵",
        old_fit_bytes / 1024,
        fit.len()
    );
    println!("ライブラリ合計(変更後) {} 鍵 {} KB", g.library.len(), new_bytes / 1024);
}
