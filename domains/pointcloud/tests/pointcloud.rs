//! 点群: 読み込み → 外れ値除去 → 柱の当てはめ → 設計との差分を、コマンド経由で通す。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use daidalos_command::{Context, Source};
use daidalos_contrib::{Dispatch, Host, Loader, Manifest, NativePlugin};
use daidalos_core::components::{Kind, Tint, Transform};
use daidalos_core::{Document, ElementId};
use daidalos_pointcloud::*;
use serde_json::{Value, json};

struct L;
impl Loader for L {
    fn load(&self, m: &Manifest, _: &Path) -> Result<Arc<dyn NativePlugin>, String> {
        match m.id.as_str() {
            "dd.pointcloud" => Ok(Arc::new(Pointcloud)),
            id => Err(id.into()),
        }
    }
}

fn run(h: &mut Host, doc: &mut Document, id: &str, args: Value) -> Value {
    match h.execute(doc, &Context::new("pc"), id, args, Source::Api) {
        Ok(Dispatch::Done(v)) => v,
        Ok(_) => panic!("ジョブ"),
        Err(e) => panic!("{id}: {e}"),
    }
}

#[test]
fn 柱を当てはめ_ずれた柱だけ許容を超える() {
    let (mut doc, _dag, _geom) = daidalos_testkit::factory2_with_geometry(None);
    register(&mut doc);
    let cols: Vec<([f64; 2], f64, f64)> = {
        let mut v: Vec<_> = doc
            .query::<(&ElementId, &Kind, &Transform)>()
            .iter()
            .filter(|(_, k, _)| **k == Kind::Column)
            .map(|(i, _, t)| (*i, [t.translation[0], t.translation[1]]))
            .collect();
        v.sort_by_key(|x| x.0);
        v.into_iter().map(|(_, p)| (p, 0.4, 12.0)).collect()
    };
    assert_eq!(cols.len(), 45);
    let shift = |i: usize| match i {
        7 => [0.06, 0.0],
        19 => [-0.045, 0.05],
        33 => [0.0, 0.09],
        _ => [0.0, 0.0],
    };
    let c = synthetic::scan(&cols, &shift, 0.5, 7);
    let dir = std::env::temp_dir().join("dd-pc-test");
    let ply = dir.join("scan.ply").to_string_lossy().to_string();
    io::write_ply(&c, &ply).unwrap();
    let back = io::read(&ply).unwrap();
    assert_eq!(back.pts.len(), c.pts.len());
    let las = dir.join("scan.las").to_string_lossy().to_string();
    io::write_las(&c, &las).unwrap();
    let l = io::read(&las).unwrap();
    assert_eq!(l.pts.len(), c.pts.len());
    assert!((l.pts[10][0] - c.pts[10][0]).abs() < 1.5e-3);

    let mut h = Host::load(&[PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../domains")]);
    h.set_loader(daidalos_command::Tier::Native, Arc::new(L));
    h.set_budget(std::time::Duration::from_secs(60));
    let v = run(&mut h, &mut doc, "pc.import", json!({"path": ply}));
    println!("{}", v["message"]);
    // リンク(要素)の削除は Undo で戻る
    let n = doc.query::<&PointCloud>().iter().count();
    run(&mut h, &mut doc, "pc.remove", json!({"name": "点群 scan"}));
    assert_eq!(doc.query::<&PointCloud>().iter().count(), n - 1);
    assert!(doc.undo());
    assert_eq!(doc.query::<&PointCloud>().iter().count(), n);
    let v = run(&mut h, &mut doc, "pc.filter", json!({"mode": "outlier"}));
    println!("{}", v["message"]);
    assert!(
        v["after"].as_u64().unwrap() < v["before"].as_u64().unwrap(),
        "外れ値が除かれる"
    );
    let v = run(&mut h, &mut doc, "pc.fit", json!({}));
    println!("{}", v["message"]);
    assert_eq!(v["columns"].as_array().unwrap().len(), 45);
    let v = run(&mut h, &mut doc, "pc.compare", json!({"tol_mm": 20}));
    println!("{}", v["message"]);
    let ex = v["exceed"].as_array().unwrap();
    assert_eq!(ex.len(), 3, "{ex:?}");
    let mut mags: Vec<f64> = ex.iter().map(|e| e["mag_mm"].as_f64().unwrap()).collect();
    mags.sort_by(f64::total_cmp);
    assert!((mags[2] - 90.0).abs() < 8.0 && (mags[0] - 60.0).abs() < 8.0, "{mags:?}");
    assert!(doc.query::<&Tint>().iter().count() >= 45);
    let (_, r) = latest(&doc).unwrap();
    let o = open_octree(&r.octree).unwrap();
    assert_eq!(o.len() as u64, r.count);
    assert!(o.select(None, 5000).unwrap().pts.len() <= 5000);
}

#[test]
fn 表示設定は色モード_標高クリップ_領域で平面図の点を変える() {
    let mut doc = Document::new();
    register(&mut doc);
    let mut h = Host::load(&[PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../domains")]);
    h.set_loader(daidalos_command::Tier::Native, Arc::new(L));
    let mut c = Cloud::default();
    for i in 0..400 {
        c.pts.push([(i % 20) as f64, (i / 20) as f64, (i % 7) as f64]);
        c.rgb.push([200, 10, 10]);
    }
    let dir = std::env::temp_dir().join("dd-pc-display");
    let ply = dir.join("d.ply").to_string_lossy().to_string();
    io::write_ply(&c, &ply).unwrap();
    run(&mut h, &mut doc, "pc.import", json!({"path": ply, "name": "D"}));
    let n = |doc: &Document| plan_items(doc, 100.0).len();
    let all = n(&doc);
    assert!(all > 300, "{all}");
    run(&mut h, &mut doc, "pc.display", json!({"z_lo": 0.0, "z_hi": 2.0}));
    let clipped = n(&doc);
    assert!(clipped < all && clipped > 0, "{clipped}");
    run(
        &mut h,
        &mut doc,
        "pc.display",
        json!({"clear_z": true, "x0": 0.0, "y0": 0.0, "x1": 4.5, "y1": 19.0}),
    );
    assert!(n(&doc) < all);
    run(&mut h, &mut doc, "pc.display", json!({"visible": false}));
    assert_eq!(n(&doc), 0);
    run(
        &mut h,
        &mut doc,
        "pc.display",
        json!({"visible": true, "clear_region": true, "color_mode": "height"}),
    );
    assert_eq!(n(&doc), all);
    assert!(
        h.execute(
            &mut doc,
            &Context::new("pc"),
            "pc.display",
            json!({"color_mode": "x"}),
            Source::Api
        )
        .is_err()
    );
}

#[test]
fn 百万点超の変換は数秒で終わり_キャンセルでき_再利用される() {
    let dir = std::env::temp_dir().join("dd_pc_big");
    let _ = std::fs::create_dir_all(&dir);
    let mut c = Cloud::default();
    let n = 1_200_000usize;
    for i in 0..n {
        let t = i as f64;
        c.pts.push([
            (t * 0.618).fract() * 50.0,
            (t * 0.414).fract() * 50.0,
            (t * 0.732).fract() * 5.0,
        ]);
        c.rgb.push([(i % 256) as u8, 100, 100]);
    }
    let las = dir.join("big.las");
    io::write_las(&c, las.to_str().unwrap()).unwrap();
    let p = las.to_str().unwrap();
    // キャンセル
    let mut k = 0;
    let r = prepare(p, &mut |_| {
        k += 1;
        k < 3
    });
    assert!(r.is_err());
    // 本番(時間を測る)と、再利用
    let t = std::time::Instant::now();
    let (r, rgb) = prepare(p, &mut |_| true).unwrap();
    let first = t.elapsed();
    assert_eq!(r.count, n as u64);
    assert!(rgb);
    let t = std::time::Instant::now();
    prepare(p, &mut |_| true).unwrap();
    let second = t.elapsed();
    eprintln!("1.2M 点: 初回 {first:?} / 再利用 {second:?}");
    assert!(first < std::time::Duration::from_secs(30));
    assert!(second < first / 5 || second < std::time::Duration::from_millis(50));
}
