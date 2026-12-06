//! testkit の factory2 を `.dai` にし、IFC / DXF / glTF にも書き出す(出力先は実行時の引数。Git には上げない)。
//! 使い方: `gen-factory2 <出力ディレクトリ> [--dai-only]`

use std::path::PathBuf;

fn main() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let dir = PathBuf::from(
        args.next()
            .ok_or("使い方: gen-factory2 <出力ディレクトリ> [--dai-only]")?,
    );
    let dai_only = args.next().as_deref() == Some("--dai-only");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;

    let (mut doc, _dag, geom) = daidalos_testkit::factory2_with_geometry(None);
    let dai = dir.join("factory2.dai");
    let _ = std::fs::remove_file(&dai);
    let stats = daidalos_store::Store::create(&dai)
        .and_then(|mut s| s.save(&mut doc))
        .map_err(|e| e.to_string())?;
    println!("factory2.dai を保存しました({} 行) → {}", stats.rows, dai.display());
    if dai_only {
        return Ok(());
    }
    println!(
        "{}",
        daidalos_io::commands::write_ifc(&doc, &geom, &dir.join("factory2.ifc"))?
    );
    println!(
        "{}",
        daidalos_io::commands::write_dxf(&doc, &geom, 0.0, 200.0, &dir.join("factory2-plan.dxf"))?
    );
    println!(
        "{}",
        daidalos_io::commands::write_glb(&doc, &geom, &dir.join("factory2.glb"))?
    );
    // 往復: IFC を読み直し、形状を作り直して書き出す(外部ビューアでの見比べ用)
    let ifc = std::fs::read_to_string(dir.join("factory2.ifc")).map_err(|e| e.to_string())?;
    let imp = daidalos_io::import::import_ifc(&ifc).map_err(|e| e.to_string())?;
    let (back, geom2) = daidalos_io::import::derive_geometry(imp.doc);
    println!(
        "{}",
        daidalos_io::commands::write_ifc(&back, &geom2, &dir.join("factory2-roundtrip.ifc"))?
    );
    Ok(())
}
