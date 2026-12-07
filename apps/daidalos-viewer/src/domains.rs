//! ドメインプラグイン(意匠・工場)の component・導出・形状を、ビューアのドキュメントに足す。
//! 形状の作り方は 意匠 → 工場 → testkit(factory2 の代役)の順に試す。

use std::sync::Arc;

use daidalos_core::components::{Category, Elevation, GridLine, Kind, Name};
use daidalos_core::{Document, Op, Source};
use daidalos_dag::Dag;
use daidalos_geom::Geom;

/// ドメインの component を登録し、導出と形状を張って一度計算する
pub fn attach(mut doc: Document) -> (Document, Dag, Geom) {
    if doc.component_info("Geometry").is_none() {
        daidalos_geom::register(&mut doc);
    }
    daidalos_arch::register(&mut doc);
    daidalos_factory::register(&mut doc);
    daidalos_struct::register(&mut doc);
    daidalos_civil::register(&mut doc);
    daidalos_pointcloud::register(&mut doc);
    daidalos_construct::register(&mut doc);
    daidalos_elec::register(&mut doc);
    daidalos_mep::register(&mut doc);
    daidalos_mech::register(&mut doc);
    daidalos_cam::register(&mut doc);
    daidalos_rc::register(&mut doc);
    daidalos_cfd::register(&mut doc);
    daidalos_env::register(&mut doc);
    daidalos_rd::register(&mut doc);
    daidalos_plant::register(&mut doc);
    wire(doc)
}

/// 登録済みの component を持つドキュメントに、導出と形状を張って一度計算する
fn wire(mut doc: Document) -> (Document, Dag, Geom) {
    let mut dag = Dag::new();
    daidalos_testkit::rules(&mut dag, &doc).expect("導出は循環しない");
    daidalos_arch::rules(&mut dag, &doc).expect("導出は循環しない");
    daidalos_factory::rules(&mut dag, &doc).expect("導出は循環しない");
    daidalos_elec::rules(&mut dag, &doc).expect("導出は循環しない");
    let geom = Geom::new(
        Arc::new(|d, i| {
            daidalos_arch::spec(d, i)
                .or_else(|| daidalos_plant::spec(d, i))
                .or_else(|| daidalos_factory::spec(d, i))
                .or_else(|| daidalos_mech::spec(d, i))
                .or_else(|| daidalos_rc::spec(d, i))
                .or_else(|| daidalos_testkit::spec(d, i))
        }),
        None,
    );
    let mut inputs: Vec<&str> = daidalos_testkit::GEOM_INPUTS.to_vec();
    for i in daidalos_arch::GEOM_INPUTS
        .iter()
        .chain(&daidalos_factory::GEOM_INPUTS)
        .chain(&daidalos_mech::GEOM_INPUTS)
        .chain(&daidalos_plant::GEOM_INPUTS)
        .chain(&daidalos_rc::GEOM_INPUTS)
    {
        if !inputs.contains(i) {
            inputs.push(i);
        }
    }
    geom.rule(&mut dag, &doc, &inputs).expect("形状の導出は循環しない");
    dag.recompute(&mut doc);
    geom.finish(&mut doc);
    (doc, dag, geom)
}

/// `.dai` を開く。component を先に全部登録してから読み込む(登録の前に読むと、型のない生のデータになる)
pub fn open(path: &std::path::Path) -> Result<(Document, Dag, Geom), String> {
    let mut doc = Document::new();
    daidalos_testkit::register(&mut doc);
    daidalos_geom::register(&mut doc);
    daidalos_arch::register(&mut doc);
    daidalos_factory::register(&mut doc);
    daidalos_civil::register(&mut doc);
    daidalos_pointcloud::register(&mut doc);
    daidalos_construct::register(&mut doc);
    daidalos_struct::register(&mut doc);
    daidalos_elec::register(&mut doc);
    daidalos_mep::register(&mut doc);
    daidalos_mech::register(&mut doc);
    daidalos_cam::register(&mut doc);
    daidalos_rc::register(&mut doc);
    daidalos_cfd::register(&mut doc);
    daidalos_env::register(&mut doc);
    daidalos_rd::register(&mut doc);
    daidalos_plant::register(&mut doc);
    daidalos_io::register_components(&mut doc);
    let mut store = daidalos_store::Store::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    store.load(&mut doc).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(wire(doc))
}

/// factory2(第2工場)
pub fn factory2() -> (Document, Dag, Geom) {
    attach(daidalos_testkit::factory2())
}

/// 意匠の新規プロジェクト: レベル 1FL・RFL と、10 m × 8 m の通り芯(X1・X2・YA・YB)だけ
pub fn arch_blank() -> (Document, Dag, Geom) {
    let mut doc = Document::new();
    daidalos_testkit::register(&mut doc);
    let mut tx = doc.begin("新規プロジェクト");
    for (n, z) in [("1FL", 0.0), ("RFL", 3.0)] {
        let id = tx.spawn();
        tx.set(id, Kind::Level).unwrap();
        tx.set(id, Name(n.into())).unwrap();
        tx.set(id, Category("レベル".into())).unwrap();
        tx.set(id, Elevation(z)).unwrap();
    }
    for (n, s, e) in [
        ("X1", [0.0, -3.0], [0.0, 11.0]),
        ("X2", [10.0, -3.0], [10.0, 11.0]),
        ("YA", [-3.0, 0.0], [13.0, 0.0]),
        ("YB", [-3.0, 8.0], [13.0, 8.0]),
    ] {
        let id = tx.spawn();
        tx.set(id, Kind::Grid).unwrap();
        tx.set(id, Name(n.into())).unwrap();
        tx.set(id, Category("通り芯".into())).unwrap();
        tx.set(id, GridLine { start: s, end: e }).unwrap();
    }
    tx.commit(Op::new("新規プロジェクト", Source::Api));
    attach(doc)
}

/// 工場の新規プロジェクト: factory2 の柱・梁・外壁・通り芯はそのままで、設備と配管を除いたもの
pub fn factory_blank() -> (Document, Dag, Geom) {
    let mut doc = daidalos_testkit::factory2();
    let gone: Vec<_> = doc
        .query::<(&daidalos_core::ElementId, &Kind)>()
        .iter()
        .filter(|(_, k)| matches!(**k, Kind::Equipment | Kind::Pipe))
        .map(|(i, _)| *i)
        .collect();
    let mut tx = doc.begin("設備を除く");
    for id in gone {
        tx.despawn(id).expect("ある");
    }
    tx.commit(Op::new("設備を除く", Source::Api));
    attach(doc)
}

/// 土木の新規プロジェクト: 形状のない空のモデル(地形・線形は `civil.*` コマンドで作る)
pub fn road_blank() -> (Document, Dag, Geom) {
    let mut doc = Document::new();
    daidalos_testkit::register(&mut doc);
    attach(doc)
}

/// 機械設計・CAM の新規プロジェクト: 形状のない空のモデル(部品は `mech.new` で作る)
pub fn mech_blank() -> (Document, Dag, Geom) {
    let mut doc = Document::new();
    daidalos_testkit::register(&mut doc);
    attach(doc)
}

/// プラントの新規プロジェクト: 建屋のない空の敷地(レベル・通り芯・形状のない model)。部品は `plant.add` で作る
pub fn plant_blank() -> (Document, Dag, Geom) {
    let mut doc = Document::new();
    daidalos_testkit::register(&mut doc);
    let mut tx = doc.begin("新規プロジェクト");
    for (n, z) in [("GL", 0.0), ("2FL", 4.5), ("3FL", 9.0), ("4FL", 13.5), ("RF", 18.0)] {
        let id = tx.spawn();
        tx.set(id, Kind::Level).unwrap();
        tx.set(id, Name(n.into())).unwrap();
        tx.set(id, Category("レベル".into())).unwrap();
        tx.set(id, Elevation(z)).unwrap();
    }
    tx.commit(Op::new("新規プロジェクト", Source::Api));
    attach(doc)
}
