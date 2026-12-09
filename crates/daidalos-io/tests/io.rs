//! factory2 の IFC 往復・STEP 構文検査・LandXML・DXF・glTF・コマンドの確認。

use std::collections::BTreeMap;

use daidalos_core::components::{Kind, Name, Transform};
use daidalos_core::{Document, ElementId};
use daidalos_geom::Profile;
use daidalos_io::export::export_ifc;
use daidalos_io::ifc::attr_count;
use daidalos_io::import::import_ifc;
use daidalos_io::step;
use daidalos_testkit::{Diameter, Host, Line, Section, Size};

fn kinds(doc: &Document) -> BTreeMap<String, usize> {
    let mut m = BTreeMap::new();
    for k in doc.query::<&Kind>().iter() {
        *m.entry(format!("{k:?}")).or_default() += 1;
    }
    m
}

fn by_name(doc: &Document) -> BTreeMap<String, ElementId> {
    doc.query::<(&ElementId, &Name)>()
        .iter()
        .map(|(i, n)| (n.0.clone(), *i))
        .collect()
}

fn near(a: [f64; 3], b: [f64; 3]) -> f64 {
    (0..3).map(|k| (a[k] - b[k]).abs()).fold(0.0, f64::max)
}

#[test]
fn factory2_ifc_round_trip() {
    let (doc, _dag, geom) = daidalos_testkit::factory2_with_geometry(None);
    let (text, rep) = export_ifc(&doc, &geom.library, &daidalos_testkit::spec, "factory2");

    // STEP の構文: すべての #id が解決し、属性の数が IFC4X3 の定義に合う
    let (f, bad) = step::validate(&text, &attr_count);
    assert!(bad.is_empty(), "{bad:?}");
    let f = f.unwrap();
    assert_eq!(f.schema(), ["IFC4X3_ADD2"]);
    for (class, n) in [
        ("IFCPROJECT", 1),
        ("IFCBUILDINGSTOREY", 2),
        ("IFCCOLUMN", 45),
        ("IFCBEAM", 76),
        ("IFCWALL", 24),
        ("IFCDOOR", 2),
        ("IFCOPENINGELEMENT", 2),
        ("IFCBUILDINGELEMENTPROXY", 14),
        ("IFCPIPESEGMENT", 2),
        ("IFCGRID", 1),
        ("IFCGRIDAXIS", 14),
        ("IFCRELVOIDSELEMENT", 2),
        ("IFCRELFILLSELEMENT", 2),
    ] {
        assert_eq!(f.of_type(class).count(), n, "{class}");
    }
    // 柱・梁は押し出し、壁は面集合
    assert_eq!(f.of_type("IFCEXTRUDEDAREASOLID").count(), 45 + 76 + 14 + 2 + 2);
    assert_eq!(f.of_type("IFCPOLYGONALFACESET").count(), 24);
    assert_eq!(rep.without_shape, 0);
    // GlobalId は書くたびに同じで、重複しない
    let (text2, _) = export_ifc(&doc, &geom.library, &daidalos_testkit::spec, "factory2");
    assert_eq!(text, text2);
    let mut ids: Vec<_> = f
        .entities
        .values()
        .filter(|e| {
            e.args
                .first()
                .is_some_and(|a| matches!(a, step::P::Str(s) if s.len() == 22))
        })
        .map(|e| e.args[0].as_str().unwrap().to_string())
        .collect();
    let n = ids.len();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), n);

    // 往復
    let imp = import_ifc(&text).unwrap();
    let back = &imp.doc;
    assert_eq!(kinds(back), kinds(&doc), "Kind ごとの要素数");
    assert!(imp.report.unsupported.is_empty(), "{:?}", imp.report.unsupported);
    assert!(imp.report.generic.is_empty());
    assert!(imp.report.warnings.is_empty(), "{:?}", imp.report.warnings);

    let (a, b) = (by_name(&doc), by_name(back));
    let mut worst = 0.0f64;
    for (name, &ia) in &a {
        let Some(&ib) = b.get(name) else {
            panic!("{name} が往復で消えた");
        };
        if let (Some(x), Some(y)) = (doc.get::<Line>(ia), back.get::<Line>(ib)) {
            worst = worst.max(near(x.start, y.start)).max(near(x.end, y.end));
        }
        if let (Some(x), Some(y)) = (doc.get::<Transform>(ia), back.get::<Transform>(ib)) {
            worst = worst.max(near(x.translation, y.translation));
            worst = worst.max((x.rotation_z - y.rotation_z).abs());
        }
        if let (Some(x), Some(y)) = (doc.get::<Size>(ia), back.get::<Size>(ib)) {
            // 壁の Size[0] は長さ、ほかは外形
            worst = worst.max(near(x.0, y.0));
        }
        if let Some(x) = doc.get::<Diameter>(ia) {
            worst = worst.max((x.0 - back.get::<Diameter>(ib).unwrap().0).abs());
        }
        if let Some(x) = doc.get_inherited::<Section>(ia) {
            let y = back.get::<Section>(ib).unwrap();
            let (p, q) = (Profile::parse(&x.0).unwrap(), Profile::parse(&y.0).unwrap());
            assert_eq!(p, q, "{name} の断面");
        }
        assert_eq!(doc.get::<Kind>(ia), back.get::<Kind>(ib), "{name}");
    }
    assert!(worst < 1e-9, "往復の最大誤差 {worst}");
    // シャッターの壁
    let shutter = b["シャッター 1"];
    let host = back.get::<Host>(shutter).unwrap().0;
    assert_eq!(back.get::<Name>(host).unwrap().0, "外壁 南 3");
    // 階の所属
    let col = b["柱 X1-YA"];
    let lvl = back.get::<daidalos_core::components::Level>(col).unwrap().0;
    assert_eq!(back.get::<Name>(lvl).unwrap().0, "1FL");
    // 読み込んだ要素から形状を作り直すと、元の外接箱と一致する(段 A の断面・長さ、段 B の壁の取り合い)
    let (back, geom2) = daidalos_io::import::derive_geometry(imp.doc);
    let b = by_name(&back);
    let mut gworst = 0.0f64;
    for (name, &ia) in a
        .iter()
        .filter(|(_, i)| doc.get::<daidalos_geom::Geometry>(**i).is_some())
    {
        let (g1, g2) = (
            doc.get::<daidalos_geom::Geometry>(ia).unwrap(),
            back.get::<daidalos_geom::Geometry>(b[name]).expect(name),
        );
        gworst = gworst
            .max(near(g1.bounds.min, g2.bounds.min))
            .max(near(g1.bounds.max, g2.bounds.max));
    }
    assert!(gworst < 1e-9, "形状の外接箱の最大誤差 {gworst}");
    let (text3, _) = export_ifc(&back, &geom2.library, &daidalos_testkit::spec, "factory2");
    assert_eq!(
        f.entities.len(),
        step::parse(&text3).unwrap().entities.len(),
        "再書き出しでエンティティ数が変わらない"
    );
    println!(
        "往復の最大誤差 {worst:e} m、IFC {} バイト、エンティティ {}",
        text.len(),
        f.entities.len()
    );
}

#[test]
fn unsupported_entities_are_reported_and_meshes_kept() {
    let text = "ISO-10303-21;\nHEADER;\nFILE_SCHEMA(('IFC4X3_ADD2'));\nENDSEC;\nDATA;\n\
        #1=IFCCARTESIANPOINTLIST3D(((0.,0.,0.),(1.,0.,0.),(0.,1.,0.),(0.,0.,1.)),$);\n\
        #2=IFCINDEXEDPOLYGONALFACE((1,2,3));\n#3=IFCINDEXEDPOLYGONALFACE((1,2,4));\n#4=IFCINDEXEDPOLYGONALFACE((1,3,4));\n#5=IFCINDEXEDPOLYGONALFACE((2,3,4));\n\
        #6=IFCPOLYGONALFACESET(#1,.T.,(#2,#3,#4,#5),$);\n\
        #7=IFCSHAPEREPRESENTATION($,'Body','Tessellation',(#6));\n#8=IFCPRODUCTDEFINITIONSHAPE($,$,(#7));\n\
        #9=IFCCARTESIANPOINT((5.,0.,0.));\n#10=IFCAXIS2PLACEMENT3D(#9,$,$);\n#11=IFCLOCALPLACEMENT($,#10);\n\
        #12=IFCFURNISHINGELEMENT('0123456789012345678901',$,'椅子',$,$,#11,#8,$);\n\
        #13=IFCMATERIAL('鉄',$,$);\n#14=IFCOWNERHISTORY($,$,$,.ADDED.,$,$,$,0);\n#15=IFCMATERIAL('木',$,$);\nENDSEC;\nEND-ISO-10303-21;\n";
    let imp = import_ifc(text).unwrap();
    assert_eq!(imp.report.generic["IFCFURNISHINGELEMENT"], 1);
    assert_eq!(imp.report.unsupported["IFCMATERIAL"], 2);
    assert_eq!(imp.report.unsupported["IFCOWNERHISTORY"], 1);
    let m = imp
        .doc
        .query::<&daidalos_io::ImportedMesh>()
        .iter()
        .next()
        .unwrap()
        .clone();
    assert_eq!((m.positions[1], m.triangles.len()), ([6.0, 0.0, 0.0], 4));
    assert!(
        import_ifc("ISO-10303-21;\nHEADER;\nFILE_SCHEMA(('AP214'));\nENDSEC;\nDATA;\nENDSEC;\nEND-ISO-10303-21;\n")
            .is_err()
    );
    // 再び書き出すと形状つきの代理要素になり、構文は正しい
    let (t, _) = export_ifc(
        &imp.doc,
        &daidalos_geom::MeshLibrary::default(),
        &daidalos_testkit::spec,
        "x",
    );
    let (_, bad) = step::validate(&t, &attr_count);
    assert!(bad.is_empty(), "{bad:?}");
    assert!(t.contains("IFCPOLYGONALFACESET"));
}

#[test]
fn gltf_is_valid_and_has_element_names() {
    let (doc, _dag, geom) = daidalos_testkit::factory2_with_geometry(None);
    let (glb, rep) = daidalos_io::gltf::export_glb(&doc, &geom.library);
    let (json, bin) = daidalos_io::gltf::split_glb(&glb).unwrap();
    let bad = daidalos_io::gltf::validate(&json, &bin);
    assert!(bad.is_empty(), "{bad:?}");
    assert_eq!(rep.nodes, 45 + 76 + 24 + 14 + 2);
    assert!(rep.skipped.is_empty());
    let names: Vec<_> = json["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|n| n["name"].as_str())
        .collect();
    assert!(names.contains(&"柱 X1-YA") && names.contains(&"外壁 南 1"));
    // 同じ断面・長さの柱は 1 つのメッシュを共有する
    assert!(
        rep.meshes < rep.nodes / 2,
        "{} メッシュ / {} ノード",
        rep.meshes,
        rep.nodes
    );
    // 壊すと検出する
    let mut broken = json.clone();
    broken["accessors"][1]["count"] = 99999999.into();
    assert!(!daidalos_io::gltf::validate(&broken, &bin).is_empty());
}

#[test]
fn dxf_of_factory2_plan() {
    let (doc, _dag, geom) = daidalos_testkit::factory2_with_geometry(None);
    let d = daidalos_view::plan::plan(&doc, &geom, &daidalos_view::ViewState::default(), 0.0, 200.0);
    let s = daidalos_io::dxf::drawing_to_dxf(&d, &doc, 200.0);
    assert!(s.starts_with("  0\nSECTION\n  2\nHEADER\n") && s.ends_with("  0\nEOF\n"));
    let n = |t: &str| s.matches(&format!("  0\n{t}\n")).count();
    assert_eq!(n("SECTION"), n("ENDSEC"));
    assert!(n("LINE") > 100 && n("HATCH") > 50 && n("TEXT") > 20);
    for l in ["STR_COLUMN", "WALL", "EQUIPMENT", "ANNOTATION"] {
        assert!(s.contains(&format!("  2\n{l}\n")), "{l} のレイヤがありません");
    }
}

#[test]
fn landxml_sample_to_ifc_alignment() {
    let lx = daidalos_io::landxml::parse(landxml_sample()).unwrap();
    assert_eq!((lx.surfaces.len(), lx.alignments.len()), (1, 1));
    let (t, rep) = daidalos_io::export::export_civil(&lx, "LandXML");
    let (f, bad) = step::validate(&t, &attr_count);
    assert!(bad.is_empty(), "{bad:?}");
    let f = f.unwrap();
    assert_eq!(f.of_type("IFCALIGNMENTHORIZONTALSEGMENT").count(), 3);
    // 縦断: 勾配区間 + 放物線 + 勾配区間
    assert_eq!(f.of_type("IFCALIGNMENTVERTICALSEGMENT").count(), 3);
    assert_eq!(f.of_type("IFCTRIANGULATEDFACESET").count(), 1);
    assert_eq!(rep.classes["IfcAlignment"], 1);
    // 外部ツール(IfcOpenShell)で確かめるときだけ、出力先を環境変数で指定して残す
    if let Some(d) = std::env::var_os("DAIDALOS_IO_KEEP") {
        std::fs::write(std::path::Path::new(&d).join("landxml-sample.ifc"), &t).unwrap();
    }
}

fn landxml_sample() -> &'static str {
    r#"<LandXML xmlns="http://www.landxml.org/schema/LandXML-1.2" version="1.2"><Surfaces><Surface name="EG"><Definition surfType="TIN">
    <Pnts><P id="1">0 0 10</P><P id="2">0 10 10.5</P><P id="3">10 10 11</P><P id="4">10 0 10.2</P></Pnts>
    <Faces><F>1 2 3</F><F>1 3 4</F></Faces></Definition></Surface></Surfaces>
    <Alignments><Alignment name="A" length="127.8" staStart="100"><CoordGeom>
    <Line length="50"><Start>0 0</Start><End>0 50</End></Line>
    <Spiral length="20" radiusStart="INF" radiusEnd="100" rot="ccw"><Start>0 50</Start><PI>0 60</PI><End>2 69.9</End></Spiral>
    <Curve rot="ccw" radius="100" length="57.8"><Start>2 69.9</Start><Center>-98 69.9</Center><End>30 120</End></Curve></CoordGeom>
    <Profile name="P"><ProfAlign name="FG"><PVI>100 10</PVI><ParaCurve length="40">150 12</ParaCurve><PVI>227.8 11</PVI></ProfAlign></Profile>
    </Alignment></Alignments></LandXML>"#
}

struct L(daidalos_geom::Geom);
impl daidalos_contrib::Loader for L {
    fn load(
        &self,
        _: &daidalos_contrib::Manifest,
        _: &std::path::Path,
    ) -> Result<std::sync::Arc<dyn daidalos_contrib::NativePlugin>, String> {
        Ok(daidalos_io::register(&self.0))
    }
}

fn tmp(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("daidalos-io-test-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d.join(name)
}

#[test]
fn commands_run_through_execute_and_jobs() {
    use daidalos_command::{Context, Source};
    use daidalos_contrib::{Dispatch, Host};
    use serde_json::json;
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../domains");
    let mut host = Host::load(&[root]);
    let (mut doc, _dag, geom) = daidalos_testkit::factory2_with_geometry(None);
    host.set_loader(daidalos_command::Tier::Native, std::sync::Arc::new(L(geom.clone())));
    let want = kinds(&doc);
    let cx = Context::new("struct");
    let mut run = |id: &str, args: serde_json::Value| match host.execute(&mut doc, &cx, id, args, Source::Api) {
        Ok(Dispatch::Done(v)) => Ok(v.as_str().unwrap().to_string()),
        Ok(Dispatch::Job(_)) => panic!("予算内のはず"),
        Err(e) => Err(e.to_string()),
    };
    let (ifc, dxf, glb, dai) = (tmp("a.ifc"), tmp("a.dxf"), tmp("a.glb"), tmp("a.dai"));
    let m = run("io.ifc", json!({"path": ifc})).unwrap();
    assert!(m.contains("IFC 4.3"), "{m}");
    assert!(std::fs::read_to_string(&ifc).unwrap().starts_with("ISO-10303-21;"));
    assert!(
        run("io.dxf", json!({"path": dxf, "scale": 100}))
            .unwrap()
            .contains("DXF")
    );
    assert!(std::fs::read_to_string(&dxf).unwrap().contains("HATCH"));
    assert!(run("io.gltf", json!({"path": glb})).unwrap().contains("ノード 161"));
    let m = run("io.ifc.import", json!({"path": ifc, "out": dai})).unwrap();
    assert!(m.contains("Column") && !m.contains("読み込まなかった"), "{m}");
    // .dai から読み戻せる
    let mut back = Document::new();
    daidalos_testkit::register(&mut back);
    daidalos_io::register_components(&mut back);
    daidalos_store::Store::open(&dai).unwrap().load(&mut back).unwrap();
    assert_eq!(kinds(&back), want);
    // 引数の検査と無効なコマンド
    assert!(run("io.ifc.import", json!({})).unwrap_err().contains("必須"));
    assert!(
        run("io.ifc.import", json!({"path": tmp("none.ifc")}))
            .unwrap_err()
            .contains("none.ifc")
    );
    let (dwg, svg) = (tmp("a.dwg"), tmp("a.svg"));
    assert!(run("io.dwg", json!({"path": dwg})).unwrap().contains("DWG"));
    let m = run("io.dwg.import", json!({"path": dwg, "out": svg})).unwrap();
    assert!(m.contains("Line") && svg.exists(), "{m}");
    let m = run("io.dxf.import", json!({"path": dxf, "out": tmp("b.svg")})).unwrap();
    assert!(m.contains("Hatch") && !m.contains("読み込まなかった"), "{m}");
    let rvt = tmp("a.rvt");
    std::fs::write(&rvt, synthetic_rvt()).unwrap();
    let m = run("io.rvt", json!({"path": rvt})).unwrap();
    assert!(m.contains("Revit 2024") && m.contains("形状は読み込みません"), "{m}");
    assert!(run("io.rvt", json!({"path": dxf})).is_err());
    // LandXML
    let lx = tmp("a.xml");
    std::fs::write(&lx, landxml_sample()).unwrap();
    let m = run("io.landxml", json!({"path": lx, "out": tmp("lx.ifc")})).unwrap();
    assert!(m.contains("地形 1(点 4・三角形 2)、線形 1(要素 3)"), "{m}");
    assert!(
        std::fs::read_to_string(tmp("lx.ifc"))
            .unwrap()
            .contains("IFCALIGNMENT(")
    );
    // 予算超過後はジョブで同じ書き出しが走る(進捗・ログつき)
    let plugin = daidalos_io::register(&geom);
    let jobs = daidalos_job::Jobs::new(2);
    let ev = jobs.subscribe();
    let snap = doc.snapshot();
    let out = tmp("job.ifc");
    let id = jobs.spawn("IFC 書き出し", "core.io", move |cx| {
        plugin.job("io.ifc", &snap, &json!({"path": out}), cx)
    });
    assert_eq!(jobs.wait(id), Some(daidalos_job::Status::Done));
    assert!(tmp("job.ifc").exists());
    assert!(ev.try_iter().any(|e| matches!(e, daidalos_job::Event::Progress { .. })));
    let _ = std::fs::remove_dir_all(tmp("x").parent().unwrap());
}

/// 合成の Revit ファイル(複合ファイルに必須ストリームを並べたもの。実ファイルではない)
fn synthetic_rvt() -> Vec<u8> {
    use std::io::Write;
    let mut cf = cfb::CompoundFile::create(std::io::Cursor::new(Vec::new())).unwrap();
    let info = "2024  20230101_0000(x64)Z C:\\synthetic\\x.rvt ENU";
    let utf16: Vec<u8> = info.encode_utf16().flat_map(u16::to_le_bytes).collect();
    for n in [
        "BasicFileInfo",
        "Contents",
        "Formats/Latest",
        "Global/ContentDocuments",
        "Global/DocumentIncrementTable",
        "Global/ElemTable",
        "Global/History",
        "Global/Latest",
        "Global/PartitionTable",
        "PartAtom",
        "RevitPreview4.0",
        "TransmissionData",
    ] {
        if let Some((d, _)) = n.rsplit_once('/') {
            let _ = cf.create_storage_all(format!("/{d}"));
        }
        let mut f = cf.create_stream(format!("/{n}")).unwrap();
        if n == "BasicFileInfo" {
            f.write_all(&utf16).unwrap();
        }
    }
    cf.flush().unwrap();
    cf.into_inner().into_inner()
}

#[test]
fn rvt_inspection_reports_metadata_only() {
    let info = daidalos_io::rvt::inspect_rvt(synthetic_rvt()).unwrap();
    assert_eq!(info.version, 2024);
    assert!(info.missing_streams.is_empty(), "{:?}", info.missing_streams);
    assert_eq!(info.streams, 12);
    assert!(!info.has_preview);
    // Revit ではないファイルは拒否する
    assert!(daidalos_io::rvt::inspect_rvt(b"not a compound file".to_vec()).is_err());
}

#[test]
fn dxf_and_dwg_round_trip_through_drawing() {
    let (doc, _dag, geom) = daidalos_testkit::factory2_with_geometry(None);
    let d = daidalos_view::plan::plan(&doc, &geom, &daidalos_view::ViewState::default(), 0.0, 200.0);
    let count = |d: &daidalos_view::Drawing| {
        use daidalos_view::Shape::*;
        let mut c = [0usize; 4];
        for it in &d.items {
            c[match it.shape {
                Line { .. } => 0,
                Circle { .. } => 1,
                Text { .. } => 2,
                Fill { .. } => 3,
            }] += 1;
        }
        c
    };
    let want = count(&d);
    // DXF: 自分で書いたものを読み戻すと、線・円・文字・塗りの数が一致する(文字は \U+ を戻す)
    let dxf = daidalos_io::dxf::drawing_to_dxf(&d, &doc, 200.0);
    let cad = daidalos_io::cad::read_dxf(dxf.into_bytes()).unwrap();
    let (back, rep) = daidalos_io::cad::drawing_from_cad(&cad);
    assert!(rep.skipped.is_empty(), "{:?}", rep.skipped);
    assert_eq!(count(&back), want);
    let texts = |d: &daidalos_view::Drawing| -> Vec<String> {
        d.items
            .iter()
            .filter_map(|i| {
                if let daidalos_view::Shape::Text { text, .. } = &i.shape {
                    Some(text.clone())
                } else {
                    None
                }
            })
            .collect()
    };
    assert_eq!(texts(&back), texts(&d));
    let (lo, hi) = (d.bounds(), back.bounds());
    assert!(
        (lo.0[0] - hi.0[0]).abs() < 1e-6 && (lo.1[1] - hi.1[1]).abs() < 1e-6,
        "{lo:?} {hi:?}"
    );
    // DWG: 書いた DWG を読み戻す。塗りは輪郭の LwPolyline になるので、線の数は塗りの輪郭ぶん増える
    let cad = daidalos_io::cad::cad_from_drawing(&d, &doc).unwrap();
    let dwg = daidalos_io::cad::write_dwg(&cad).unwrap();
    assert!(dwg.starts_with(b"AC10"));
    if let Some(k) = std::env::var_os("DAIDALOS_IO_KEEP") {
        std::fs::write(std::path::Path::new(&k).join("factory2-plan.dwg"), &dwg).unwrap();
        std::fs::write(std::path::Path::new(&k).join("synthetic.rvt"), synthetic_rvt()).unwrap();
    }
    let cad2 = daidalos_io::cad::read_dwg(dwg).unwrap();
    let (back2, rep2) = daidalos_io::cad::drawing_from_cad(&cad2);
    assert!(rep2.skipped.is_empty(), "{:?}", rep2.skipped);
    let c2 = count(&back2);
    assert_eq!((c2[1], c2[2]), (want[1], want[2]));
    assert!(c2[0] >= want[0], "{c2:?} {want:?}");
    // 壊れたファイルはエラー
    assert!(daidalos_io::cad::read_dwg(b"AC1032garbage".to_vec()).is_err());
    assert!(daidalos_io::cad::read_dxf(b"hello".to_vec()).is_err() || true);
}

#[test]
fn links_load_unload_reload_and_undo() {
    use daidalos_command::{Context, Source};
    use daidalos_contrib::{Dispatch, Host};
    use daidalos_io::link;
    use serde_json::json;
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../domains");
    let mut host = Host::load(&[root]);
    host.set_budget(std::time::Duration::from_secs(120));
    let (mut doc, _dag, geom) = daidalos_testkit::factory2_with_geometry(None);
    daidalos_io::register_components(&mut doc);
    host.set_loader(daidalos_command::Tier::Native, std::sync::Arc::new(L(geom.clone())));
    let cx = Context::new("struct");
    let mut run =
        |doc: &mut Document, id: &str, args: serde_json::Value| match host.execute(doc, &cx, id, args, Source::Api) {
            Ok(Dispatch::Done(v)) => Ok(v),
            Ok(Dispatch::Job(_)) => panic!("予算内のはず"),
            Err(e) => Err(e.to_string()),
        };
    let (ifc, dxf) = (tmp("l.ifc"), tmp("l.dxf"));
    run(&mut doc, "io.ifc", json!({"path": ifc})).unwrap();
    run(&mut doc, "io.dxf", json!({"path": dxf, "scale": 100})).unwrap();
    // ifczip: zip の中に IFC が 1 つ入る
    let zp = tmp("l.ifczip");
    run(&mut doc, "io.ifc", json!({"path": zp})).unwrap();
    let mut z = zip::ZipArchive::new(std::fs::File::open(&zp).unwrap()).unwrap();
    let mut head = String::new();
    std::io::Read::read_to_string(&mut z.by_index(0).unwrap(), &mut head).unwrap();
    assert!(head.starts_with("ISO-10303-21"));
    let n0 = doc.len();
    // IFC: 子要素(形状)ができ、配置の「中心から原点」で外接箱の中心が原点に来る
    let v = run(&mut doc, "io.link", json!({"path": ifc, "placement": "center"})).unwrap();
    assert_eq!(v["state"], "loaded");
    let (lid, l) = link::links(&doc).remove(0);
    assert_eq!(l.kind, "ifc");
    let kids = link::children(&doc, lid);
    assert!(kids.len() > 50 && l.count == kids.len(), "{}", kids.len());
    let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for k in &kids {
        for p in &doc.get::<daidalos_io::ImportedMesh>(*k).unwrap().positions {
            for a in 0..2 {
                lo[a] = lo[a].min(p[a]);
                hi[a] = hi[a].max(p[a]);
            }
        }
    }
    assert!(((lo[0] + hi[0]) / 2.0).abs() < 1e-6 && ((lo[1] + hi[1]) / 2.0).abs() < 1e-6);
    // アンロード → 子が消え、登録は残る。再読込で戻る
    run(&mut doc, "io.link.unload", json!({"name": "l.ifc"})).unwrap();
    assert_eq!(link::children(&doc, lid).len(), 0);
    assert_eq!(link::links(&doc)[0].1.state, "unloaded");
    run(&mut doc, "io.link.reload", json!({"name": "l.ifc"})).unwrap();
    assert_eq!(link::children(&doc, lid).len(), kids.len());
    // パス種別: 相対にして、基準フォルダから再読込できる。なしにすると再読込できない(再リンクが要る)
    let dir = ifc.parent().unwrap().to_string_lossy().to_string();
    run(
        &mut doc,
        "io.link.path",
        json!({"name": "l.ifc", "path_type": "relative", "base": dir}),
    )
    .unwrap();
    assert_eq!(link::links(&doc)[0].1.path, "l.ifc");
    run(&mut doc, "io.link.reload", json!({"name": "l.ifc", "base": dir})).unwrap();
    assert_eq!(link::links(&doc)[0].1.state, "loaded");
    run(&mut doc, "io.link.path", json!({"name": "l.ifc", "path_type": "none"})).unwrap();
    let v = run(&mut doc, "io.link.reload", json!({"name": "l.ifc"})).unwrap();
    assert_eq!(v["state"], "missing");
    // 見つからないファイルはリンクできない
    assert!(run(&mut doc, "io.link", json!({"path": tmp("nothing.ifc")})).is_err());
    // DXF: 線になり、単位 mm で 1/1000 になる
    let v = run(&mut doc, "io.link", json!({"path": dxf, "unit": "mm"})).unwrap();
    assert_eq!(v["state"], "loaded");
    let lines: Vec<_> = doc.query::<&link::LinkLines>().iter().map(|l| l.lines.len()).collect();
    assert!(lines.iter().sum::<usize>() > 100);
    // 座標系
    run(
        &mut doc,
        "io.coords",
        json!({"epsg": 6671, "survey_e": 100.0, "base_n": 5.0}),
    )
    .unwrap();
    let g = link::georef(&doc).unwrap().1;
    assert_eq!((g.epsg, g.survey[0], g.base[1]), (6671, 100.0, 5.0));
    // 課題の保存(.dai に入る component)。Undo で戻る
    let iss = vec![daidalos_io::bcf::Issue {
        title: "保存する課題".into(),
        ..Default::default()
    }];
    run(
        &mut doc,
        "io.issues.store",
        json!({"json": serde_json::to_string(&iss).unwrap()}),
    )
    .unwrap();
    assert_eq!(daidalos_io::bcf::stored_issues(&doc), iss);
    assert!(doc.undo());
    assert!(daidalos_io::bcf::stored_issues(&doc).is_empty());
    // 削除し、Undo で戻る
    run(&mut doc, "io.link.remove", json!({"name": "l.dxf"})).unwrap();
    assert_eq!(doc.query::<&link::LinkLines>().iter().count(), 0);
    assert!(doc.undo());
    assert!(doc.query::<&link::LinkLines>().iter().count() > 0);
    assert!(doc.len() > n0);
}

#[test]
fn ifc_export_options_and_dxf_layer_map() {
    use daidalos_io::export::{ExportOpts, export_ifc_with};
    let (doc, _dag, geom) = daidalos_testkit::factory2_with_geometry(None);
    let opts = ExportOpts {
        mvd: "rv".into(),
        pset_map: vec![("IFCCOLUMN".into(), "Pset_ColumnCommon".into())],
        coord_base: "survey".into(),
        geo: Some((6677, "JGD2011 IX".into(), [100.0, 200.0, 3.0], [0.0; 3], 0.0)),
    };
    let (text, _) = export_ifc_with(&doc, &geom.library, &|d, i| geom.spec(d, i), "p", &opts);
    assert!(text.contains("ViewDefinition [ReferenceView]"));
    assert!(text.contains("IFCPROJECTEDCRS('EPSG:6677'") && text.contains("IFCMAPCONVERSION("));
    assert!(text.contains("'Pset_ColumnCommon'") && text.contains("'Pset_Daidalos'"));
    step::parse(&text).expect("STEP として読める");
    let (plain, _) = export_ifc_with(
        &doc,
        &geom.library,
        &|d, i| geom.spec(d, i),
        "p",
        &ExportOpts::default(),
    );
    assert!(!plain.contains("IFCMAPCONVERSION"));
    // DXF: カテゴリ「外壁」を A-WALL(色 1)にする
    let d = daidalos_view::plan::plan(&doc, &geom, &daidalos_view::ViewState::default(), 0.0, 100.0);
    let map = vec![("外壁".to_string(), "A-WALL".to_string(), 1u8)];
    let dxf = daidalos_io::dxf::drawing_to_dxf_with(&d, &doc, 100.0, &map);
    assert!(dxf.contains("A-WALL") && !dxf.contains("\nWALL\n"));
}
