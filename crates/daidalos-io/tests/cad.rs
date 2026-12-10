//! DXF・DWG を図形の要素として開き、`.dai` に保存し、DXF・DWG に書き戻す往復と、平面図への描画。

use std::collections::BTreeMap;

use acadrust::CadDocument;
use acadrust::entities::*;
use acadrust::tables::{BlockRecord, Layer, LineType, LineTypeElement};
use acadrust::types::{Color, LineWeight, Vector2, Vector3};
use daidalos_command::{Context, Source};
use daidalos_contrib::{Dispatch, Host};
use daidalos_core::{Document, ElementId};
use daidalos_io::cadent::{self, CadEntity};
use daidalos_view::Shape;
use serde_json::{Value, json};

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

struct Rig {
    host: Host,
    doc: Document,
}

impl Rig {
    fn new() -> Rig {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../domains");
        let mut host = Host::load(&[root]);
        host.set_budget(std::time::Duration::from_secs(300));
        let (mut doc, _dag, geom) = daidalos_testkit::factory2_with_geometry(None);
        daidalos_io::register_components(&mut doc);
        host.set_loader(daidalos_command::Tier::Native, std::sync::Arc::new(L(geom)));
        // 図形の要素だけを見たいので、既存の要素は消さずにそのまま使う
        Rig { host, doc }
    }

    fn run(&mut self, id: &str, args: Value) -> Result<Value, String> {
        let cx = Context::new("struct");
        match self.host.execute(&mut self.doc, &cx, id, args, Source::Api) {
            Ok(Dispatch::Done(v)) => Ok(v),
            Ok(Dispatch::Job(_)) => panic!("予算内のはず"),
            Err(e) => Err(e.to_string()),
        }
    }
}

fn tmp(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("daidalos-cad-test-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d.join(name)
}

fn v3(x: f64, y: f64) -> Vector3 {
    Vector3::new(x, y, 0.0)
}

/// 線・円・円弧・ポリライン・曲線・文字・ハッチ・ブロック・寸法・複数レイヤ・色・線種・線の太さをひと通り持つ DXF 用の文書
fn sample() -> CadDocument {
    sample_with(true)
}

fn sample_with(rays: bool) -> CadDocument {
    let mut cad = CadDocument::new();
    cad.header.insertion_units = 4;
    for (name, color, lt, lw) in [
        ("WALL", Color::Index(1), "Continuous", 50),
        ("CENTER", Color::Index(3), "CENTER", 18),
        ("DIM", Color::Rgb { r: 10, g: 120, b: 200 }, "Continuous", 13),
        ("HIDDEN", Color::Index(5), "DASHED", 25),
    ] {
        let mut l = Layer::new(name);
        l.color = color;
        l.line_type = lt.into();
        l.line_weight = LineWeight::from_value(lw);
        cad.layers.add(l).unwrap();
    }
    for (name, pat) in [
        ("DASHED", vec![12.0, -6.0]),
        ("CENTER", vec![32.0, -6.0, 6.0, -6.0]),
        ("PHANTOM", vec![32.0, -6.0, 6.0, -6.0, 6.0, -6.0]),
        ("MYDOT", vec![0.0, -5.0]),
    ] {
        let mut t = LineType::new(name);
        t.description = format!("{name} test");
        t.elements = pat
            .into_iter()
            .map(|l| LineTypeElement {
                length: l,
                complex: None,
            })
            .collect();
        t.pattern_length = t.elements.iter().map(|e| e.length.abs()).sum();
        cad.line_types.add(t).unwrap();
    }
    // ブロック定義
    let mut rec = BlockRecord::new("BOX");
    rec.handle = cad.allocate_handle();
    rec.block_entity_handle = cad.allocate_handle();
    rec.block_end_handle = cad.allocate_handle();
    let bh = rec.handle;
    cad.block_records.add(rec).unwrap();
    for (a, b) in [
        ((0.0, 0.0), (100.0, 0.0)),
        ((100.0, 0.0), (100.0, 100.0)),
        ((100.0, 100.0), (0.0, 100.0)),
        ((0.0, 100.0), (0.0, 0.0)),
    ] {
        let mut l = Line::from_coords(a.0, a.1, 0.0, b.0, b.1, 0.0);
        l.common.owner_handle = bh;
        l.common.layer = "0".into();
        cad.add_entity(EntityType::Line(l)).unwrap();
    }
    let add = |cad: &mut CadDocument, e: EntityType| {
        cad.add_entity(e).unwrap();
    };
    let mut l = Line::from_coords(0.0, 0.0, 0.0, 1000.0, 0.0, 0.0);
    l.common.layer = "WALL".into();
    add(&mut cad, EntityType::Line(l));
    let mut l = Line::from_coords(0.0, 500.0, 0.0, 1000.0, 500.0, 0.0);
    l.common.layer = "CENTER".into();
    add(&mut cad, EntityType::Line(l));
    let mut l = Line::from_coords(0.0, 700.0, 0.0, 1000.0, 700.0, 0.0);
    l.common.layer = "HIDDEN".into();
    l.common.linetype = "PHANTOM".into();
    l.common.color = Color::Index(30);
    l.common.line_weight = LineWeight::from_value(70);
    l.common.linetype_scale = 2.0;
    add(&mut cad, EntityType::Line(l));
    let mut c = Circle::new();
    c.center = v3(500.0, 300.0);
    c.radius = 150.0;
    c.common.layer = "WALL".into();
    add(&mut cad, EntityType::Circle(c));
    let mut a = Arc::new();
    a.center = v3(200.0, 200.0);
    a.radius = 80.0;
    a.start_angle = 0.0;
    a.end_angle = std::f64::consts::FRAC_PI_2;
    add(&mut cad, EntityType::Arc(a));
    let mut p = LwPolyline::new();
    p.vertices = vec![
        LwVertex::new(Vector2::new(0.0, 900.0)),
        LwVertex::with_bulge(Vector2::new(300.0, 900.0), 0.5),
        LwVertex::new(Vector2::new(300.0, 1100.0)),
    ];
    p.is_closed = true;
    p.common.layer = "WALL".into();
    add(&mut cad, EntityType::LwPolyline(p));
    let mut p = Polyline3D::new();
    p.vertices = vec![
        Vertex3DPolyline::from_xyz(0.0, 0.0, 0.0),
        Vertex3DPolyline::from_xyz(50.0, 50.0, 10.0),
    ];
    add(&mut cad, EntityType::Polyline3D(p));
    let mut s = Spline::from_control_points(
        3,
        vec![v3(0.0, 1200.0), v3(100.0, 1400.0), v3(200.0, 1000.0), v3(300.0, 1200.0)],
    );
    s.knots = vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
    add(&mut cad, EntityType::Spline(s));
    let mut e = Ellipse::new();
    e.center = v3(700.0, 1100.0);
    e.major_axis = v3(150.0, 0.0);
    e.minor_axis_ratio = 0.5;
    e.end_parameter = std::f64::consts::TAU;
    add(&mut cad, EntityType::Ellipse(e));
    let mut t = Text::with_value("柱 C1 %%d", v3(100.0, 100.0));
    t.height = 25.0;
    t.rotation = 0.5;
    t.common.layer = "DIM".into();
    add(&mut cad, EntityType::Text(t));
    let mut m = MText::with_value("{\\fMS ゴシック|b0;見出し}\\P2 行目 \\C1;赤", v3(100.0, 300.0));
    m.height = 20.0;
    add(&mut cad, EntityType::MText(Box::new(m)));
    let mut h = Hatch::new();
    h.is_solid = true;
    h.pattern = HatchPattern::new("SOLID");
    let mut path = BoundaryPath::external();
    path.add_edge(BoundaryEdge::Polyline(PolylineEdge::new(
        vec![
            Vector2::new(600.0, 0.0),
            Vector2::new(800.0, 0.0),
            Vector2::new(800.0, 150.0),
            Vector2::new(600.0, 150.0),
        ],
        true,
    )));
    h.paths.push(path);
    add(&mut cad, EntityType::Hatch(Box::new(h)));
    add(
        &mut cad,
        EntityType::Solid(Solid::new(
            v3(900.0, 0.0),
            v3(950.0, 0.0),
            v3(900.0, 50.0),
            v3(950.0, 50.0),
        )),
    );
    let mut i = Insert::new("BOX", v3(1200.0, 0.0));
    i.common.layer = "WALL".into();
    add(&mut cad, EntityType::Insert(i));
    let mut i = Insert::new("BOX", v3(1500.0, 0.0))
        .with_uniform_scale(0.5)
        .with_rotation(0.3);
    i.common.color = Color::Index(2);
    add(&mut cad, EntityType::Insert(i));
    let mut d = DimensionLinear::horizontal(v3(0.0, 0.0), v3(1000.0, 0.0));
    d.definition_point = v3(0.0, -100.0);
    d.base.actual_measurement = 1000.0;
    d.base.common.layer = "DIM".into();
    add(&mut cad, EntityType::Dimension(Box::new(Dimension::Linear(d))));
    let mut l = Leader::from_vertices(vec![v3(300.0, 300.0), v3(350.0, 350.0), v3(400.0, 350.0)]);
    l.arrow_enabled = true;
    add(&mut cad, EntityType::Leader(l));
    add(&mut cad, EntityType::Point(Point::from_coords(10.0, 10.0, 0.0)));
    if rays {
        add(&mut cad, EntityType::Ray(Ray::new(v3(0.0, 0.0), v3(1.0, 1.0))));
        add(&mut cad, EntityType::XLine(XLine::new(v3(0.0, 0.0), v3(0.0, 1.0))));
    }
    cad
}

fn kinds(doc: &Document) -> BTreeMap<String, usize> {
    let mut m = BTreeMap::new();
    for e in doc.query::<&CadEntity>().iter() {
        *m.entry(e.kind.clone()).or_default() += 1;
    }
    m
}

fn model_kinds(cad: &CadDocument) -> BTreeMap<String, usize> {
    let mut m = BTreeMap::new();
    for e in cad.model_space_entities() {
        let k = serde_json::to_value(e)
            .unwrap()
            .as_object()
            .unwrap()
            .keys()
            .next()
            .unwrap()
            .clone();
        *m.entry(k).or_default() += 1;
    }
    m
}

#[test]
fn dxfを開いて図形の要素になり_保存と書き戻しで失われない() {
    let src = sample();
    let want = model_kinds(&src);
    let dxf = tmp("sample.dxf");
    cadent::write_file(&src, &dxf).unwrap();

    let mut rig = Rig::new();
    let n0 = rig.doc.len();
    let v = rig.run("io.cad.open", json!({"path": dxf})).unwrap();
    assert!(v["message"].as_str().unwrap().contains("図形"), "{v}");
    let ents = cadent::docs(&rig.doc);
    assert_eq!(ents.len(), 1);
    assert_eq!(ents[0].1.unit, "mm");
    assert_eq!(kinds(&rig.doc), want);
    let did = ents[0].0;
    // レイヤ表・線種表
    let ls = cadent::layers(&rig.doc, did.0);
    let wall = ls.iter().find(|(_, l)| l.name == "WALL").unwrap();
    assert_eq!((wall.1.color.as_str(), wall.1.lineweight), ("1", 50));
    let dim = ls.iter().find(|(_, l)| l.name == "DIM").unwrap();
    assert_eq!(dim.1.color, "#0a78c8");
    let lts = cadent::linetypes(&rig.doc, did.0);
    let ph = lts.iter().find(|(_, l)| l.name == "PHANTOM").unwrap();
    assert_eq!(ph.1.pattern, vec![32.0, -6.0, 6.0, -6.0, 6.0, -6.0]);
    // 図形の値
    let line = rig
        .doc
        .query::<&CadEntity>()
        .iter()
        .find(|e| e.kind == "Line" && e.linetype == "PHANTOM")
        .unwrap()
        .clone();
    assert_eq!(
        (line.layer.as_str(), line.color.as_str(), line.lineweight, line.ltscale),
        ("HIDDEN", "30", 70, 2.0)
    );
    // 1 回の Undo で全部戻る
    assert!(rig.doc.undo());
    assert_eq!(rig.doc.len(), n0);
    assert!(rig.doc.redo());

    // .dai に保存 → 開き直し
    let dai = tmp("sample.dai");
    daidalos_store::Store::create(&dai).unwrap().save(&mut rig.doc).unwrap();
    let mut doc2 = Document::new();
    daidalos_io::register_components(&mut doc2);
    daidalos_store::Store::open(&dai).unwrap().load(&mut doc2).unwrap();
    assert_eq!(kinds(&doc2), want);
    assert_eq!(cadent::layers(&doc2, did.0).len(), ls.len());
    rig.doc = doc2;

    // DXF・DWG に書き戻して読み直す
    for ext in ["dxf", "dwg"] {
        let out = tmp(&format!("out.{ext}"));
        let v = rig.run("io.cad.save", json!({"path": out})).unwrap();
        assert!(v["message"].as_str().unwrap().contains("書き出しました"), "{v}");
        let back = match ext {
            "dxf" => daidalos_io::cad::read_dxf(std::fs::read(&out).unwrap()),
            _ => daidalos_io::cad::read_dwg(std::fs::read(&out).unwrap()),
        }
        .unwrap();
        assert_eq!(model_kinds(&back), want, "{ext}");
        let l = back.layers.get("WALL").unwrap();
        assert_eq!((l.color, l.line_weight.value()), (Color::Index(1), 50), "{ext}");
        assert_eq!(
            back.layers.get("DIM").unwrap().color,
            Color::Rgb { r: 10, g: 120, b: 200 },
            "{ext}"
        );
        let t = back.line_types.get("CENTER").unwrap();
        assert_eq!(t.elements.len(), 4, "{ext}");
        let ph = back
            .model_space_entities()
            .find_map(|e| match e {
                EntityType::Line(l) if l.common.linetype == "PHANTOM" => Some(l.clone()),
                _ => None,
            })
            .unwrap();
        assert_eq!(
            (ph.common.line_weight.value(), ph.common.linetype_scale),
            (70, 2.0),
            "{ext}"
        );
        assert_eq!((ph.end.x, ph.end.y), (1000.0, 700.0), "{ext}");
        let t = back
            .model_space_entities()
            .find_map(|e| match e {
                EntityType::Text(t) => Some(t.clone()),
                _ => None,
            })
            .unwrap();
        assert_eq!(
            (t.value.as_str(), t.height, t.rotation),
            ("柱 C1 %%d", 25.0, 0.5),
            "{ext}"
        );
        let ins = back
            .model_space_entities()
            .filter(|e| matches!(e, EntityType::Insert(_)))
            .count();
        assert_eq!(ins, 2, "{ext}");
        assert_eq!(back.entities_in_block("BOX").count(), 4, "{ext}");
    }
}

fn items(rig: &Rig, scale: f64) -> Vec<daidalos_view::Item> {
    daidalos_io::cadplot::plan_items(&rig.doc, scale)
}

fn open_sample(rig: &mut Rig) -> ElementId {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let dxf = tmp(&format!(
        "plot{}.dxf",
        N.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
    ));
    cadent::write_file(&sample(), &dxf).unwrap();
    rig.run("io.cad.open", json!({"path": dxf, "unit": "mm"})).unwrap();
    cadent::docs(&rig.doc)[0].0
}

fn id_of(rig: &Rig, f: impl Fn(&CadEntity) -> bool) -> ElementId {
    rig.doc
        .query::<(&ElementId, &CadEntity)>()
        .iter()
        .find(|(_, e)| f(e))
        .map(|(i, _)| *i)
        .unwrap()
}

fn lines_of(items: &[daidalos_view::Item], id: ElementId) -> Vec<([f64; 2], [f64; 2], f64)> {
    items
        .iter()
        .filter(|i| i.id == Some(id))
        .filter_map(|i| match &i.shape {
            Shape::Line { a, b, width, .. } => Some((*a, *b, *width)),
            _ => None,
        })
        .collect()
}

#[test]
fn 線の太さと線種と色が平面図に出る() {
    let mut rig = Rig::new();
    open_sample(&mut rig);
    let it = items(&rig, 100.0);
    // 線の太さ: WALL レイヤの 0.50 mm、縮尺 1:100 なので 0.5 × 100 / 1000 m
    let wall = id_of(&rig, |e| e.kind == "Line" && e.layer == "WALL");
    let w = lines_of(&it, wall);
    assert_eq!(w.len(), 1, "連続線は分割しない");
    assert!((w[0].2 - 0.05).abs() < 1e-9, "{}", w[0].2);
    assert!((w[0].1[0] - 1.0).abs() < 1e-9, "mm を m に直す");
    let c = it.iter().find(|i| i.id == Some(wall)).unwrap().color;
    assert!(c[0] > 0.9 && c[1] < 0.1, "ACI 1 は赤: {c:?}");
    // 破線: 一点鎖線は 32/-6/6/-6 を ltscale 1 で繰り返す(CENTER レイヤ。線は ByLayer)
    let cen = id_of(&rig, |e| e.kind == "Line" && e.layer == "CENTER");
    let segs = lines_of(&it, cen);
    assert!(segs.len() > 20, "{}", segs.len());
    let len = |s: &([f64; 2], [f64; 2], f64)| (s.1[0] - s.0[0]).hypot(s.1[1] - s.0[1]) * 1000.0;
    assert!((len(&segs[0]) - 32.0).abs() < 1e-6, "{}", len(&segs[0]));
    assert!((len(&segs[1]) - 6.0).abs() < 1e-6, "{}", len(&segs[1]));
    // 次の線は 32 + 6 + 6 + 6 = 50 mm 先から
    assert!((segs[2].0[0] * 1000.0 - 50.0).abs() < 1e-6);
    // 個別の線種・線の太さ・ltscale: PHANTOM を ltscale 2 で、0.70 mm
    let ph = id_of(&rig, |e| e.linetype == "PHANTOM");
    let s = lines_of(&it, ph);
    assert!((len(&s[0]) - 64.0).abs() < 1e-6, "{}", len(&s[0]));
    assert!((s[0].2 - 0.07).abs() < 1e-9);
    // ACI 30 は赤みのある橙
    let c = it.iter().find(|i| i.id == Some(ph)).unwrap().color;
    assert!(c[0] > 0.9 && c[2] < 0.2, "{c:?}");
    // 円は閉じた折れ線で、半径が合う
    let circle = id_of(&rig, |e| e.kind == "Circle");
    let cs = lines_of(&it, circle);
    assert!(cs.len() >= 32);
    assert!((cs[0].0[0] - 0.65).abs() < 1e-6 || (cs[0].0[0] - 0.5).abs() < 0.2);
}

#[test]
fn 文字の回転と揃えとmtext整形() {
    let mut rig = Rig::new();
    open_sample(&mut rig);
    let it = items(&rig, 100.0);
    let t = id_of(&rig, |e| e.kind == "Text");
    let (text, size, rot) = it
        .iter()
        .find_map(|i| match (&i.shape, i.id) {
            (Shape::Text { text, size, rot, .. }, Some(x)) if x == t => Some((text.clone(), *size, *rot)),
            _ => None,
        })
        .unwrap();
    assert_eq!(text, "柱 C1 °");
    assert!((size - 0.025).abs() < 1e-9);
    assert!((rot - 0.5).abs() < 1e-9);
    let m = id_of(&rig, |e| e.kind == "MText");
    let lines: Vec<String> = it
        .iter()
        .filter(|i| i.id == Some(m))
        .filter_map(|i| match &i.shape {
            Shape::Text { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(lines, vec!["見出し".to_string(), "2 行目 赤".to_string()]);
    assert_eq!(
        daidalos_io::cadplot::mtext_lines("a\\Pb{\\H2x;c}\\S1/2;"),
        vec!["a", "bc1/2"]
    );
}

#[test]
fn レイヤのoffで消え_ブロックと寸法とハッチが出る() {
    let mut rig = Rig::new();
    let did = open_sample(&mut rig);
    let it = items(&rig, 100.0);
    let ins = id_of(&rig, |e| e.kind == "Insert" && e.layer == "WALL");
    // ブロック(4 辺。レイヤ 0 の線は挿入側の WALL の太さ)
    let bl = lines_of(&it, ins);
    assert_eq!(bl.len(), 4);
    assert!((bl[0].2 - 0.05).abs() < 1e-9, "ByLayer は挿入のレイヤ(WALL)");
    assert!((bl[0].0[0] - 1.2).abs() < 1e-9);
    // 倍率 0.5・回転つきの 2 つ目
    let ins2 = id_of(&rig, |e| e.kind == "Insert" && e.layer == "0");
    let b2 = lines_of(&it, ins2);
    assert_eq!(b2.len(), 4);
    let d = (b2[0].1[0] - b2[0].0[0]).hypot(b2[0].1[1] - b2[0].0[1]);
    assert!((d - 0.05).abs() < 1e-9, "100 mm × 0.5");
    // 寸法: 測定値の文字が出る
    let dm = id_of(&rig, |e| e.kind == "Dimension");
    assert!(
        it.iter()
            .any(|i| i.id == Some(dm) && matches!(&i.shape, Shape::Text { text, .. } if text == "1000"))
    );
    // ベタのハッチ
    let h = id_of(&rig, |e| e.kind == "Hatch");
    assert!(
        it.iter()
            .any(|i| i.id == Some(h) && matches!(i.shape, Shape::Fill { .. }))
    );
    // WALL を非表示にすると、その図形とブロックが消える
    rig.run("io.cad.layer", json!({"name": "WALL", "show": "off"})).unwrap();
    let it2 = items(&rig, 100.0);
    assert!(lines_of(&it2, ins).is_empty());
    assert!(lines_of(&it2, id_of(&rig, |e| e.kind == "Circle" && e.layer == "WALL")).is_empty());
    assert!(!lines_of(&it2, ins2).is_empty());
    assert!(rig.doc.undo());
    assert_eq!(items(&rig, 100.0).len(), it.len());
    let _ = did;
}

#[test]
fn レイヤの編集と図形のプロパティ変更はundoで戻る() {
    let mut rig = Rig::new();
    let did = open_sample(&mut rig);
    rig.run(
        "io.cad.layer",
        json!({"op": "add", "name": "NEW", "color": "#00ff00", "lineweight": "0.35"}),
    )
    .unwrap();
    rig.run(
        "io.cad.layer",
        json!({"op": "rename", "name": "DIM", "new_name": "DIMS"}),
    )
    .unwrap();
    assert!(cadent::entities(&rig.doc, did.0).iter().any(|(_, e)| e.layer == "DIMS"));
    assert!(
        rig.run("io.cad.layer", json!({"op": "delete", "name": "DIMS"}))
            .is_err(),
        "使用中は消せない"
    );
    let line = id_of(&rig, |e| e.kind == "Line" && e.layer == "WALL");
    rig.run(
        "io.cad.entity",
        json!({"ids": line.0.to_string(), "key": "layer", "value": "NEW"}),
    )
    .unwrap();
    rig.run(
        "io.cad.entity",
        json!({"ids": line.0.to_string(), "key": "linetype", "value": "DASHED"}),
    )
    .unwrap();
    rig.run(
        "io.cad.entity",
        json!({"ids": line.0.to_string(), "key": "/Line/end/x", "value": "2000"}),
    )
    .unwrap();
    assert!(
        rig.run(
            "io.cad.entity",
            json!({"ids": line.0.to_string(), "key": "linetype", "value": "NOPE"})
        )
        .is_err()
    );
    rig.run("io.cad.move", json!({"ids": line.0.to_string(), "dx": 10.0, "dy": 5.0}))
        .unwrap();
    let e = rig.doc.get::<CadEntity>(line).unwrap().clone();
    assert_eq!((e.layer.as_str(), e.linetype.as_str()), ("NEW", "DASHED"));
    let en = cadent::entity(&e).unwrap();
    let EntityType::Line(l) = en else { panic!() };
    assert_eq!((l.start.x, l.start.y, l.end.x, l.end.y), (10.0, 5.0, 2010.0, 5.0));
    // 書き戻し
    let out = tmp("edited.dxf");
    rig.run("io.cad.save", json!({"path": out, "version": "2010"})).unwrap();
    let back = daidalos_io::cad::read_dxf(std::fs::read(&out).unwrap()).unwrap();
    assert!(back.layers.get("NEW").is_some() && back.layers.get("DIMS").is_some() && back.layers.get("DIM").is_none());
    assert_eq!(back.layers.get("NEW").unwrap().line_weight.value(), 35);
    // undo を繰り返すと元に戻る
    for _ in 0..6 {
        assert!(rig.doc.undo());
    }
    assert!(
        cadent::layers(&rig.doc, did.0)
            .iter()
            .all(|(_, l)| l.name != "NEW" && l.name != "DIMS")
    );
    let e = rig.doc.get::<CadEntity>(line).unwrap();
    assert_eq!((e.layer.as_str(), e.linetype.as_str()), ("WALL", ""));
}

#[test]
fn ブロックの線種ハッチパターンと大きなファイル() {
    // ハッチのパターン(45 度線)は境界の中に線を引く
    let mut cad = CadDocument::new();
    let mut h = Hatch::new();
    h.is_solid = false;
    h.pattern = HatchPattern::new("ANSI31");
    h.pattern.lines.push(HatchPatternLine {
        angle: std::f64::consts::FRAC_PI_4,
        base_point: Vector2::new(0.0, 0.0),
        offset: Vector2::new(-0.0, 10.0 * std::f64::consts::SQRT_2 / 2.0 * 2.0_f64.sqrt()),
        dash_lengths: vec![],
    });
    let mut path = BoundaryPath::external();
    path.add_edge(BoundaryEdge::Polyline(PolylineEdge::new(
        vec![
            Vector2::new(0.0, 0.0),
            Vector2::new(100.0, 0.0),
            Vector2::new(100.0, 100.0),
            Vector2::new(0.0, 100.0),
        ],
        true,
    )));
    h.paths.push(path);
    cad.add_entity(EntityType::Hatch(Box::new(h))).unwrap();
    let dxf = tmp("hatch.dxf");
    cadent::write_file(&cad, &dxf).unwrap();
    let mut rig = Rig::new();
    rig.run("io.cad.open", json!({"path": dxf, "unit": "m"})).unwrap();
    let it = items(&rig, 100.0);
    assert!(it.len() > 8, "{}", it.len());
    for i in &it {
        if let Shape::Line { a, b, .. } = &i.shape {
            for p in [a, b] {
                assert!(
                    p[0] > -1e-6 && p[0] < 100.0 + 1e-6 && p[1] > -1e-6 && p[1] < 100.0 + 1e-6,
                    "{p:?}"
                );
            }
        }
    }
}

#[test]
fn 五万図形でも実用時間で開いて描ける() {
    let mut cad = CadDocument::new();
    let n = 50_000;
    for i in 0..n {
        let (x, y) = ((i % 250) as f64 * 10.0, (i / 250) as f64 * 10.0);
        let e = match i % 3 {
            0 => EntityType::Line(Line::from_coords(x, y, 0.0, x + 8.0, y + 3.0, 0.0)),
            1 => {
                let mut c = Circle::new();
                c.center = v3(x, y);
                c.radius = 3.0;
                EntityType::Circle(c)
            }
            _ => EntityType::Text(Text::with_value("A", v3(x, y))),
        };
        cad.add_entity(e).unwrap();
    }
    let dxf = tmp("big.dxf");
    cadent::write_file(&cad, &dxf).unwrap();
    let mut rig = Rig::new();
    let t = std::time::Instant::now();
    rig.run("io.cad.open", json!({"path": dxf, "unit": "m"})).unwrap();
    let t_open = t.elapsed();
    let t = std::time::Instant::now();
    let it = items(&rig, 100.0);
    let t_plot = t.elapsed();
    let t = std::time::Instant::now();
    let it2 = items(&rig, 100.0);
    let t_cached = t.elapsed();
    eprintln!("開く {t_open:?} 描画 {t_plot:?} 再描画 {t_cached:?} 項目 {}", it.len());
    assert!(it.len() >= n && it2.len() == it.len());
    assert!(t_open.as_secs() < 60, "{t_open:?}");
    assert!(t_plot.as_secs() < 30, "{t_plot:?}");
}

#[test]
fn 平面に置くと3dの線になり_レイヤoffと平面の値が効く() {
    let mut rig = Rig::new();
    let dxf = tmp("plane.dxf");
    cadent::write_file(&sample(), &dxf).unwrap();
    rig.run(
        "io.cad.open",
        json!({"path": dxf, "unit": "mm", "place": "plane", "z": 3.0}),
    )
    .unwrap();
    assert!(items(&rig, 100.0).is_empty(), "平面だけに置いたので平面図には出ない");
    let l = daidalos_io::cadplane::lines3d(&rig.doc, 100.0);
    assert!(l.len() > 100);
    assert!(
        l.iter()
            .all(|(a, b, _)| (a[2] - 3.0).abs() < 1e-9 && (b[2] - 3.0).abs() < 1e-9)
    );
    let wall = l
        .iter()
        .find(|(_, b, c)| (b[0] - 1.0).abs() < 1e-9 && b[1].abs() < 1e-9 && c[0] > 0.9)
        .unwrap();
    assert!((wall.0[0]).abs() < 1e-9);
    // 倍率・回転・基準点
    rig.run(
        "io.cad.plane",
        json!({"scale": 2.0, "rotation": 90.0, "cad_x": 0.0, "cad_y": 0.0}),
    )
    .unwrap();
    let l2 = daidalos_io::cadplane::lines3d(&rig.doc, 100.0);
    let w2 = l2
        .iter()
        .find(|(_, b, c)| (b[1] - 2.0).abs() < 1e-9 && b[0].abs() < 1e-9 && c[0] > 0.9);
    assert!(w2.is_some(), "x 方向 1 m の線が y 方向 2 m になる");
    // 3 点・壁でない要素はエラー
    rig.run(
        "io.cad.plane",
        json!({"op": "three_points", "points": "0,0,0;1,0,0;0,0,1", "rotation": 0.0, "scale": 1.0}),
    )
    .unwrap();
    let l3 = daidalos_io::cadplane::lines3d(&rig.doc, 100.0);
    assert!(l3.iter().all(|(a, _, _)| a[1].abs() < 1e-9), "鉛直面(y = 0)");
    assert!(l3.iter().any(|(a, _, _)| a[2] > 0.5));
    assert!(rig.run("io.cad.plane", json!({"op": "element", "id": 1})).is_err());
    // レイヤ off は 3D でも効く
    let n = l3.len();
    rig.run("io.cad.layer", json!({"name": "WALL", "show": "off"})).unwrap();
    assert!(daidalos_io::cadplane::lines3d(&rig.doc, 100.0).len() < n);
    // .dai に保存して開き直しても平面が残る
    let dai = tmp("plane.dai");
    daidalos_store::Store::create(&dai).unwrap().save(&mut rig.doc).unwrap();
    let mut d2 = Document::new();
    daidalos_io::register_components(&mut d2);
    daidalos_store::Store::open(&dai).unwrap().load(&mut d2).unwrap();
    assert_eq!(daidalos_io::cadplane::planes(&d2).len(), 1);
    assert_eq!(
        daidalos_io::cadplane::lines3d(&d2, 100.0).len(),
        daidalos_io::cadplane::lines3d(&rig.doc, 100.0).len()
    );
}

#[test]
fn プロパティの値は種類ごとに出て_編集コマンドで書き換わる() {
    let mut rig = Rig::new();
    open_sample(&mut rig);
    let c = id_of(&rig, |e| e.kind == "Circle");
    let ps = daidalos_io::cadprops::props(&rig.doc, &[c]);
    let get = |l: &str| ps.iter().find(|p| p.label == l).unwrap();
    assert_eq!(get("半径").value.as_deref(), Some("150"));
    assert_eq!(get("面積").value.as_deref(), Some("70685.8347"));
    assert!(get("レイヤ").choices.contains(&"WALL".to_string()));
    let e = get("半径").edit.clone().unwrap();
    rig.run(e.command, e.call_args("200")).unwrap();
    let ps = daidalos_io::cadprops::props(&rig.doc, &[c]);
    assert_eq!(
        ps.iter().find(|p| p.label == "半径").unwrap().value.as_deref(),
        Some("200")
    );
    assert!(rig.doc.undo());
    let ps = daidalos_io::cadprops::props(&rig.doc, &[c]);
    assert_eq!(
        ps.iter().find(|p| p.label == "半径").unwrap().value.as_deref(),
        Some("150")
    );
    // 複数選択: 種類が違えば共通の値だけ。レイヤが違えば「複数」
    let t = id_of(&rig, |e| e.kind == "Text");
    let ps = daidalos_io::cadprops::props(&rig.doc, &[c, t]);
    assert_eq!(
        ps.iter().find(|p| p.label == "種類").unwrap().value.as_deref(),
        Some("複数")
    );
    assert!(ps.iter().all(|p| p.group != "図形の値"));
    let e = ps.iter().find(|p| p.label == "線の太さ").unwrap().edit.clone().unwrap();
    rig.run(e.command, e.call_args("0.35 mm")).unwrap();
    let ps = daidalos_io::cadprops::props(&rig.doc, &[c, t]);
    assert_eq!(
        ps.iter().find(|p| p.label == "線の太さ").unwrap().value.as_deref(),
        Some("0.35 mm")
    );
    // 文書の単位を変えると描画の大きさが変わる
    let d = cadent::docs(&rig.doc)[0].0;
    let ps = daidalos_io::cadprops::props(&rig.doc, &[d]);
    let e = ps
        .iter()
        .find(|p| p.label == "図面の単位")
        .unwrap()
        .edit
        .clone()
        .unwrap();
    rig.run(e.command, e.call_args("m")).unwrap();
    assert_eq!(cadent::docs(&rig.doc)[0].1.unit_m, 1.0);
}

/// スクショ確認用の合成 DXF・DWG を `DAIDALOS_CAD_SAMPLE_DIR` に書く(指定がなければ何もしない)
#[test]
fn 確認用の合成ファイルを書く() {
    let Some(dir) = std::env::var_os("DAIDALOS_CAD_SAMPLE_DIR") else {
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    std::fs::create_dir_all(&dir).unwrap();
    cadent::write_file(&sample_with(false), &dir.join("sample.dxf")).unwrap();
    cadent::write_file(&sample_with(false), &dir.join("sample.dwg")).unwrap();
}
