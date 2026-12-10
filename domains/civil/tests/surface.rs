//! 点群 → サーフェス → 等高線 → 造成 → 土量。既知の形(平面・円錐・台形)で、理論値と合うか確かめる。

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use daidalos_civil::contour;
use daidalos_civil::earthwork::diff;
use daidalos_civil::grade::{Feature, GradeParams, grade};
use daidalos_civil::surface::{PcParams, from_points};
use daidalos_civil::tin::Surface;
use daidalos_civil::*;
use daidalos_command::{Context, Source};
use daidalos_contrib::{Dispatch, Host, Loader, Manifest, NativePlugin};
use daidalos_core::Document;
use daidalos_pointcloud::synthetic::{terrain_scan, terrain_z};
use serde_json::{Value, json};

struct L;
impl Loader for L {
    fn load(&self, m: &Manifest, _: &Path) -> Result<Arc<dyn NativePlugin>, String> {
        match m.id.as_str() {
            "dd.civil" => Ok(Arc::new(civil())),
            "dd.pointcloud" => Ok(Arc::new(daidalos_pointcloud::Pointcloud)),
            id => Err(id.into()),
        }
    }
}

fn host() -> Host {
    let mut h = Host::load(&[PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../domains")]);
    h.set_loader(daidalos_command::Tier::Native, Arc::new(L));
    h.set_budget(std::time::Duration::from_secs(120));
    h
}

fn run(h: &mut Host, doc: &mut Document, id: &str, args: Value) -> Value {
    match h.execute(doc, &Context::new("civil"), id, args, Source::Api) {
        Ok(Dispatch::Done(v)) => v,
        Ok(_) => panic!("ジョブ"),
        Err(e) => panic!("{id}: {e}"),
    }
}

fn area(t: &Tin) -> f64 {
    t.triangles
        .iter()
        .map(|f| {
            let p = f.map(|i| t.points[i as usize]);
            ((p[1][0] - p[0][0]) * (p[2][1] - p[0][1]) - (p[2][0] - p[0][0]) * (p[1][1] - p[0][1])).abs() / 2.0
        })
        .sum()
}

/// 格子の平らな TIN(`z(x, y)`)
fn grid(w: f64, h: f64, d: f64, z: impl Fn(f64, f64) -> f64) -> Tin {
    let (nx, ny) = ((w / d) as usize, (h / d) as usize);
    let mut points = vec![];
    for j in 0..=ny {
        for i in 0..=nx {
            let (x, y) = (i as f64 * d, j as f64 * d);
            points.push([x, y, z(x, y)]);
        }
    }
    let mut triangles = vec![];
    for j in 0..ny {
        for i in 0..nx {
            let k = |a: usize, b: usize| ((j + b) * (nx + 1) + i + a) as u32;
            triangles.push([k(0, 0), k(1, 0), k(1, 1)]);
            triangles.push([k(0, 0), k(1, 1), k(0, 1)]);
        }
    }
    Tin { points, triangles }
}

#[test]
fn 点群の建物と樹木を除いて地面のサーフェスになる() {
    let c = terrain_scan(300.0, 200.0, 150_000, 1);
    let with_objects = c.pts.len() - 150_000;
    assert!(with_objects > 5000, "建物と樹木の点が入っている");
    let (tin, rep) = from_points(&c.pts, &PcParams::default()).unwrap();
    println!("{rep:?}");
    // どの点も真の地面から大きく浮いていない(建物 7 m 以上・樹木 4 m 以上が残っていない)
    let worst = tin
        .points
        .iter()
        .map(|p| p[2] - terrain_z(p[0], p[1]))
        .fold(f64::MIN, f64::max);
    assert!(worst < 0.8, "地面より {worst:.2} m 高い点が残っている");
    // 三角網の標高が真の地面と合う(内側の格子で比べる)
    let s = Surface::new(&tin);
    let mut err: f64 = 0.0;
    let mut n = 0;
    for i in 1..29 {
        for j in 1..19 {
            let (x, y) = (i as f64 * 10.0 + 0.37, j as f64 * 10.0 + 0.61);
            if let Some(z) = s.z(x, y) {
                err = err.max((z - terrain_z(x, y)).abs());
                n += 1;
            }
        }
    }
    assert!(n > 500 && err < 0.35, "標高の最大誤差 {err:.3} m({n} 点)");
    // 面積は範囲(300 × 200)にほぼ一致
    let a = area(&tin);
    assert!((a / 60000.0 - 1.0).abs() < 0.03, "面積 {a:.0}");
    // 地面の抽出をやめると建物の屋根が入る
    let (raw, _) = from_points(
        &c.pts,
        &PcParams {
            ground: false,
            ..PcParams::default()
        },
    )
    .unwrap();
    assert!(raw.points.iter().any(|p| p[2] - terrain_z(p[0], p[1]) > 4.0));
}

#[test]
fn 範囲と最大辺長と_ブレークラインが効く() {
    let c = terrain_scan(200.0, 200.0, 80_000, 2);
    let b = vec![[50.0, 50.0], [150.0, 50.0], [150.0, 150.0], [50.0, 150.0]];
    let (t, _) = from_points(
        &c.pts,
        &PcParams {
            boundary: Some(b),
            ..PcParams::default()
        },
    )
    .unwrap();
    let a = area(&t);
    assert!((a / 10000.0 - 1.0).abs() < 0.05, "範囲 100×100 の面積 {a:.0}");
    assert!(t.points.iter().all(|p| p[0] > 48.0 && p[0] < 152.0));
    // 平らな点列の中の穴(建物の跡)を最大辺長で除く
    let mut pts = vec![];
    for i in 0..40 {
        for j in 0..40 {
            let (x, y) = (i as f64 * 2.0, j as f64 * 2.0);
            if !((30.0..50.0).contains(&x) && (30.0..50.0).contains(&y)) {
                pts.push([x, y, 5.0]);
            }
        }
    }
    let p0 = PcParams {
        ground: false,
        thin: 0.0,
        ..PcParams::default()
    };
    let (full, _) = from_points(&pts, &p0).unwrap();
    let (cut, rep) = from_points(
        &pts,
        &PcParams {
            max_edge: 4.0,
            ..p0.clone()
        },
    )
    .unwrap();
    assert!(rep.dropped_long > 0 && area(&cut) < area(&full) - 200.0);
    // ブレークライン: 稜線の高さを強制する
    let mut pts = vec![];
    for i in 0..21 {
        for j in 0..21 {
            pts.push([i as f64 * 5.0, j as f64 * 5.0, 0.0]);
        }
    }
    let p1 = PcParams {
        ground: false,
        thin: 0.0,
        breaklines: vec![vec![[0.0, 12.0, 3.0], [100.0, 63.0, 3.0]]],
        ..PcParams::default()
    };
    let (t, _) = from_points(&pts, &p1).unwrap();
    let s = Surface::new(&t);
    let z = s.z(50.0, 37.5).unwrap();
    assert!((z - 3.0).abs() < 1e-6, "ブレークライン上の標高 {z}");
}

#[test]
fn 等高線の本数と高さ() {
    // z = 0.1 x の斜面(100 × 100 m): 標高 0〜10。間隔 1 m で 10 本、長さは 100 m
    let t = grid(100.0, 100.0, 10.0, |x, _| 0.1 * x);
    let st = SurfaceStyle::default();
    let ls = contour::lines(&t, &st);
    assert_eq!(ls.len(), 10, "{:?}", ls.iter().map(|l| l.z).collect::<Vec<_>>());
    assert!(
        ls.iter()
            .all(|l| !l.closed && (contour::length(&l.pts, false) - 100.0).abs() < 1e-6)
    );
    assert_eq!(
        ls.iter()
            .filter(|l| l.major)
            .map(|l| l.z as i64)
            .collect::<Vec<_>>()
            .len(),
        2
    );
    let majors: Vec<i64> = ls.iter().filter(|l| l.major).map(|l| l.z.round() as i64).collect();
    assert!(majors.contains(&5) && majors.contains(&10));
    // 間隔 2.5 m なら 4 本(2.5, 5, 7.5, 10)。範囲で 5〜7.5 に絞ると 2 本
    let st = SurfaceStyle {
        interval: 2.5,
        ..SurfaceStyle::default()
    };
    assert_eq!(contour::lines(&t, &st).len(), 4);
    let st = SurfaceStyle {
        interval: 2.5,
        range: Some([5.0, 7.5]),
        ..SurfaceStyle::default()
    };
    assert_eq!(contour::lines(&t, &st).len(), 2);
    // 円錐の丘: 標高 h = 10 - r/5(r は中心から)。間隔 1 m の輪は、半径 5(10-k) m の閉曲線
    let cone = grid(200.0, 200.0, 4.0, |x, y| 10.0 - (x - 100.0).hypot(y - 100.0) / 5.0);
    let st = SurfaceStyle {
        interval: 1.0,
        ..SurfaceStyle::default()
    };
    let ls = contour::lines(&cone, &st);
    let closed: Vec<_> = ls.iter().filter(|l| l.closed && l.z >= 1.0).collect();
    let n_closed = closed.len();
    assert_eq!(n_closed, 9, "z = 1..9 の 9 本が閉じている");
    for l in closed.into_iter().filter(|l| l.z <= 7.0) {
        let r = 5.0 * (10.0 - l.z);
        let a = contour::area(&l.pts);
        assert!(
            (a / (std::f64::consts::PI * r * r) - 1.0).abs() < 0.04,
            "z={} 面積 {a:.0}",
            l.z
        );
    }
    // 平滑化は点を増やし、最小面積は小さな輪を落とす
    let st = SurfaceStyle {
        smooth: 2,
        min_area: 2000.0,
        ..SurfaceStyle::default()
    };
    let sm = contour::lines(&cone, &st);
    assert!(sm.iter().all(|l| !l.closed || contour::area(&l.pts) >= 2000.0) && sm.len() < ls.len());
}

#[test]
fn 平らな地面に造成した盛土の体積が理論値と合う() {
    let g = Surface::new(&grid(200.0, 200.0, 5.0, |_, _| 10.0));
    let rect = |z: f64| Feature {
        pts: vec![[80.0, 80.0, z], [120.0, 80.0, z], [120.0, 110.0, z], [80.0, 110.0, z]],
        closed: true,
    };
    // 盛土: 計画高 14 m、法面 1:2 → 法尻は縁から 8 m。体積 = 平場 + 4 辺の三角柱 + 隅の円錐(合わせて 1 つ)
    let p = GradeParams {
        cut_slope: 1.5,
        fill_slope: 2.0,
        cell: 1.0,
        margin: 30.0,
    };
    let d = grade(&g, &rect(14.0), &p);
    let ds = Surface::new(&d);
    assert!((ds.z(100.0, 95.0).unwrap() - 14.0).abs() < 1e-9);
    // 縁から 4 m(東)の法面の標高は 12、法尻(8 m)の外は元の地面
    assert!((ds.z(124.0, 95.0).unwrap() - 12.0).abs() < 0.02);
    assert!((ds.z(128.5, 95.0).unwrap() - 10.0).abs() < 1e-9);
    let t = diff(&g, &ds, 0.5, None).totals();
    let theory = 40.0 * 30.0 * 4.0 + 2.0 * (40.0 + 30.0) * 0.5 * 8.0 * 4.0 + std::f64::consts::PI * 64.0 * 4.0 / 3.0;
    assert!(
        t.cut < 1e-6 && (t.fill / theory - 1.0).abs() < 0.01,
        "盛土 {:.0} 理論 {theory:.0}",
        t.fill
    );
    // 切土: 計画高 6 m、法面 1:1 → 法尻は 4 m
    let d = grade(&g, &rect(6.0), &p.clone_with(1.0, 2.0));
    let t = diff(&g, &Surface::new(&d), 0.5, None).totals();
    let theory = 40.0 * 30.0 * 4.0 + 2.0 * (40.0 + 30.0) * 0.5 * 4.0 * 4.0 + std::f64::consts::PI * 16.0 * 4.0 / 3.0;
    assert!(
        t.fill < 1e-6 && (t.cut / theory - 1.0).abs() < 0.01,
        "切土 {:.0} 理論 {theory:.0}",
        t.cut
    );
}

trait With {
    fn clone_with(&self, cut: f64, fill: f64) -> GradeParams;
}
impl With for GradeParams {
    fn clone_with(&self, cut: f64, fill: f64) -> GradeParams {
        GradeParams {
            cut_slope: cut,
            fill_slope: fill,
            ..*self
        }
    }
}

#[test]
fn 傾斜地の造成で法面が地盤と交わる位置() {
    // 地盤 z = 10 + 0.1 x(東に上がる)。計画高 10(x 80〜120 は地盤 18〜22 より低い切土側)。西の縁 x=80 の地盤は 18 m
    let g = Surface::new(&grid(200.0, 100.0, 5.0, |x, _| 10.0 + 0.1 * x));
    let f = Feature {
        pts: vec![
            [80.0, 20.0, 15.0],
            [120.0, 20.0, 15.0],
            [120.0, 80.0, 15.0],
            [80.0, 80.0, 15.0],
        ],
        closed: true,
    };
    let d = grade(
        &g,
        &f,
        &GradeParams {
            cut_slope: 1.0,
            fill_slope: 2.0,
            cell: 0.5,
            margin: 60.0,
        },
    );
    let ds = Surface::new(&d);
    // 東側(地盤が高い・切土): 法面 z = 15 + d。地盤 z = 10 + 0.1(120 + d) = 22 + 0.1d。交点は 15 + d = 22 + 0.1 d → d = 7.78
    let (z7, z9) = (ds.z(127.0, 50.0).unwrap(), ds.z(130.0, 50.0).unwrap());
    assert!((z7 - 22.0).abs() < 0.05, "d=7 の法面 {z7}");
    assert!((z9 - (10.0 + 0.1 * 130.0)).abs() < 1e-6, "法尻の外は地盤 {z9}");
    // 西側(地盤が低い・盛土): 法面 z = 15 - d/2。地盤 z = 10 + 0.1(80 - d) = 18 - 0.1d。交点 15 - d/2 = 18 - 0.1 d → 地盤が高い(切土)側になる: d/2 - 0.1d < 0 なし
    let zw = ds.z(70.0, 50.0).unwrap();
    assert!(zw <= 10.0 + 0.1 * 70.0 + 1e-9, "西は地盤より高くならない: {zw}");
}

#[test]
fn サーフェス間の土量は領域で絞れる() {
    let a = Surface::new(&grid(100.0, 100.0, 10.0, |_, _| 0.0));
    let b = Surface::new(&grid(100.0, 100.0, 10.0, |_, _| -2.0));
    let all = diff(&a, &b, 1.0, None).totals();
    assert!((all.cut - 20_000.0).abs() < 1.0 && all.fill == 0.0);
    let half = [[0.0, 0.0], [50.0, 0.0], [50.0, 100.0], [0.0, 100.0]];
    let h = diff(&a, &b, 1.0, Some(&half)).totals();
    assert!((h.cut - 10_000.0).abs() < 1.0, "{}", h.cut);
}

#[test]
fn 台形断面の道路の切盛面積() {
    let mut h = host();
    let mut doc = daidalos_testkit::factory2();
    register(&mut doc);
    daidalos_pointcloud::register(&mut doc);
    // 平らな地盤(標高 10)に、計画高 12 の道路。盛土のみ
    run(
        &mut h,
        &mut doc,
        "civil.tin",
        json!({"points": "-100,-100,10 400,-100,10 400,100,10 -100,100,10 150,0,10"}),
    );
    run(&mut h, &mut doc, "civil.align", json!({"ips": "0,0 200,0"}));
    run(&mut h, &mut doc, "civil.profile", json!({"pvis": "0,12,0 200,12,0"}));
    run(
        &mut h,
        &mut doc,
        "civil.corridor",
        json!({"lane": 3.0, "shoulder": 0.75, "crossfall": 0.02, "fill_slope": 1.5, "cut_slope": 1.0}),
    );
    let r = road(&doc).unwrap();
    let s = &r.sections[r.sections.len() / 2];
    // 片側: 車道 3 m は 12 → 11.94、路肩 0.75 m は → 11.91、法面 1:1.5 で 1.91 m 下がる(水平 2.865 m)
    let half = (12.0 + 11.94) / 2.0 * 3.0 - 30.0 + (11.94 + 11.91) / 2.0 * 0.75 - 7.5 + 0.5 * 1.91 * 2.865;
    assert!(
        s.cut < 1e-6 && (s.fill / (2.0 * half) - 1.0).abs() < 0.01,
        "盛土面積 {:.3} 理論 {:.3}",
        s.fill,
        2.0 * half
    );
    // 土量 = 断面積 × 延長(200 m)
    assert!((r.volume.fill / (s.fill * 200.0) - 1.0).abs() < 0.01);
}

#[test]
fn 点群から土量まで_gui_と同じコマンドで通る() {
    let mut h = host();
    let mut doc = daidalos_testkit::factory2();
    register(&mut doc);
    daidalos_pointcloud::register(&mut doc);
    run(
        &mut h,
        &mut doc,
        "pc.terrain",
        json!({"points": 60000, "w": 300.0, "h": 200.0}),
    );
    let v = run(
        &mut h,
        &mut doc,
        "civil.surface.pc",
        json!({"name": "現況地盤", "thin": 2.0, "max_edge": 12.0}),
    );
    println!("{}", v["message"]);
    assert!(v["triangles"].as_u64().unwrap() > 5000);
    let v = run(
        &mut h,
        &mut doc,
        "civil.contour",
        json!({"interval": 0.5, "major": 4, "smooth": 1}),
    );
    println!("{}", v["message"]);
    assert!(v["count"].as_u64().unwrap() > 20);
    run(&mut h, &mut doc, "civil.surface.style", json!({"mode": "slope"}));
    assert_eq!(ground(&doc).map(|g| style_of(&doc, g.0).mode).as_deref(), Some("slope"));
    let v = run(
        &mut h,
        &mut doc,
        "civil.grading.feature",
        json!({"line": "100,60 200,60 200,140 100,140", "level": 24.0, "cut_slope": 1.5, "fill_slope": 2.0, "cell": 4.0}),
    );
    println!("{}", v["message"]);
    assert!(v["cut"].as_f64().unwrap() > 100.0 && v["fill"].as_f64().unwrap() > 100.0);
    let v = run(
        &mut h,
        &mut doc,
        "civil.volume.surface",
        json!({"to": "造成面", "cell": 2.0, "c": 0.9}),
    );
    println!("{}", v["message"]);
    let (_, e) = earthwork(&doc).unwrap();
    assert_eq!((e.from.as_str(), e.to.as_str()), ("現況地盤", "造成面"));
    let path = std::env::temp_dir().join(format!(
        "daidalos-civil-report-{}-{:?}.csv",
        std::process::id(),
        Instant::now()
    ));
    run(
        &mut h,
        &mut doc,
        "civil.report",
        json!({"path": path.to_string_lossy()}),
    );
    let csv = std::fs::read_to_string(&path).unwrap();
    assert!(csv.contains("切土 m3") && csv.contains("現況地盤 → 造成面"));
    std::fs::remove_file(&path).ok();
    // 造成面は現況地盤として扱われない
    assert_eq!(surfaces(&doc).len(), 2);
    assert_eq!(name_of_ground(&doc), "現況地盤");
}

fn name_of_ground(doc: &Document) -> String {
    let id = ground(doc).unwrap().0;
    doc.get::<daidalos_core::components::Name>(id).unwrap().0.clone()
}

#[test]
fn 百万点の点群でも実用時間で三角網になる() {
    let c = terrain_scan(1000.0, 1000.0, 1_000_000, 3);
    let n = c.pts.len();
    let t0 = Instant::now();
    let (tin, rep) = from_points(
        &c.pts,
        &PcParams {
            thin: 2.0,
            ..PcParams::default()
        },
    )
    .unwrap();
    let dt = t0.elapsed();
    println!(
        "{n} 点 → 地面 {} → 間引き {} → 三角形 {}: {dt:?}",
        rep.ground,
        rep.thinned,
        tin.triangles.len()
    );
    assert!(n > 1_000_000 && dt.as_secs() < 30, "{dt:?}");
    assert!(tin.triangles.len() > 100_000);
}
