//! M11 の例のデータを作る。使い方: `gen-road [出力ディレクトリ]`(既定は target/example-data)。
//! terrain.xml(LandXML の合成地形)、scan.ply・scan.las(factory2 の柱 45 本のスキャン。3 本は設計からずれている)。

use daidalos_core::components::{Kind, Transform};
use daidalos_core::{ElementId, Op};

fn main() -> Result<(), String> {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).unwrap_or_else(|| "target/example-data".into()));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;

    // 地形: 格子の点をドロネー三角形分割して LandXML に書く
    let mut doc = daidalos_testkit::factory2();
    daidalos_civil::register(&mut doc);
    let tin = daidalos_civil::tin::delaunay(&daidalos_civil::synthetic_terrain(36, 12.0));
    let mut tx = doc.begin("地形");
    let id = tx.spawn();
    tx.set(id, daidalos_core::components::Name("地形".into()))
        .map_err(|e| e.to_string())?;
    tx.set(id, tin).map_err(|e| e.to_string())?;
    tx.commit(Op::new("gen-road", daidalos_command::Source::Api));
    let xml = daidalos_civil::landxml::write(&doc);
    std::fs::write(dir.join("terrain.xml"), &xml).map_err(|e| e.to_string())?;
    println!("terrain.xml: {} バイト", xml.len());

    // 点群: factory2 の柱をスキャンしたもの
    let mut cols: Vec<_> = doc
        .query::<(&ElementId, &Kind, &Transform)>()
        .iter()
        .filter(|(_, k, _)| **k == Kind::Column)
        .map(|(i, _, t)| (*i, [t.translation[0], t.translation[1]]))
        .collect();
    cols.sort_by_key(|x| x.0);
    let cols: Vec<_> = cols.into_iter().map(|(_, p)| (p, 0.4, 12.0)).collect();
    let shift = |i: usize| match i {
        7 => [0.06, 0.0],
        19 => [-0.045, 0.05],
        33 => [0.0, 0.09],
        _ => [0.0, 0.0],
    };
    let c = daidalos_pointcloud::synthetic::scan(&cols, &shift, 0.5, 7);
    daidalos_pointcloud::io::write_ply(&c, &dir.join("scan.ply").to_string_lossy())?;
    daidalos_pointcloud::io::write_las(&c, &dir.join("scan.las").to_string_lossy())?;
    println!("scan.ply・scan.las: {} 点", c.pts.len());
    Ok(())
}
