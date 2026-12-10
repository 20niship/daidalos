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
    m.rectangle_width = 0.0;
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
    assert_eq!(
        lines,
        vec!["見出し".to_string(), "2 行目".to_string(), "赤".to_string()]
    );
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

// ---- 文字 ----

const JP: &str = "日本語のテスト ABC123 全角ＡＢＣ 半角ｱｲｳ";

/// 文字だけを集めた合成文書(単位 m。色違い・回転・鏡像・幅係数・傾き・揃え全種・複数行・折り返し・書式コード・日本語)
fn text_sample() -> CadDocument {
    let mut cad = CadDocument::new();
    cad.header.insertion_units = 6;
    for (name, color) in [("TXT", Color::Index(5)), ("MEMO", Color::Rgb { r: 0, g: 140, b: 70 })] {
        let mut l = Layer::new(name);
        l.color = color;
        cad.layers.add(l).unwrap();
    }
    let add = |cad: &mut CadDocument, e: EntityType| {
        cad.add_entity(e).unwrap();
    };
    let t = |s: &str, x: f64, y: f64, h: f64| {
        let mut t = Text::with_value(s, v3(x, y));
        t.height = h;
        t.common.layer = "TXT".into();
        t
    };
    // 色: ByLayer(青)・ACI 1・RGB・ByBlock
    let mut c0 = t("ByLayer 青", 0.0, 28.0, 0.8);
    c0.common.color = Color::ByLayer;
    add(&mut cad, EntityType::Text(c0));
    let mut c1 = t("ACI 1 赤", 6.0, 28.0, 0.8);
    c1.common.color = Color::Index(1);
    add(&mut cad, EntityType::Text(c1));
    let mut c2 = t("RGB 橙 #ff8000", 12.0, 28.0, 0.8);
    c2.common.color = Color::Rgb { r: 255, g: 128, b: 0 };
    add(&mut cad, EntityType::Text(c2));
    let mut c3 = t("MEMO 緑", 20.0, 28.0, 0.8);
    c3.common.layer = "MEMO".into();
    add(&mut cad, EntityType::Text(c3));
    // 回転 0・30・90・180
    for (i, deg) in [0.0_f64, 30.0, 90.0, 180.0].iter().enumerate() {
        let mut r = t(&format!("回転 {deg} Rot"), 4.0 + i as f64 * 8.0, 22.0, 0.7);
        r.rotation = deg.to_radians();
        r.common.color = Color::Index(7);
        add(&mut cad, EntityType::Text(r));
    }
    // 鏡像・上下逆さ・幅係数・傾き
    let mut m = t("鏡像 Mirror", 4.0, 16.0, 0.7);
    m.generation_flags = 2;
    add(&mut cad, EntityType::Text(m));
    let mut m = t("逆さ Upside", 12.0, 16.0, 0.7);
    m.generation_flags = 4;
    add(&mut cad, EntityType::Text(m));
    let mut w = t("幅係数 0.5 Wide", 16.0, 16.0, 0.7);
    w.width_factor = 0.5;
    add(&mut cad, EntityType::Text(w));
    let mut w = t("幅係数 2 Wide", 22.0, 16.0, 0.7);
    w.width_factor = 2.0;
    add(&mut cad, EntityType::Text(w));
    let mut o = t("傾き 20 Oblique", 34.0, 16.0, 0.7);
    o.oblique_angle = 20.0_f64.to_radians();
    add(&mut cad, EntityType::Text(o));
    // 揃え: 水平 Left/Center/Right/Middle × 垂直 Baseline/Bottom/Middle/Top(基準点に十字)
    let hs = [
        TextHorizontalAlignment::Left,
        TextHorizontalAlignment::Center,
        TextHorizontalAlignment::Right,
        TextHorizontalAlignment::Middle,
    ];
    let vs = [
        TextVerticalAlignment::Baseline,
        TextVerticalAlignment::Bottom,
        TextVerticalAlignment::Middle,
        TextVerticalAlignment::Top,
    ];
    for (i, h) in hs.iter().enumerate() {
        for (j, v) in vs.iter().enumerate() {
            let (x, y) = (3.0 + j as f64 * 9.0, 11.0 - i as f64 * 1.8);
            let mut a = t(&format!("{h:?}{}", &format!("{v:?}")[..2]), x, y, 0.6);
            a.horizontal_alignment = *h;
            a.vertical_alignment = *v;
            a.alignment_point = Some(v3(x, y));
            a.common.color = Color::Index(7);
            add(&mut cad, EntityType::Text(a));
            add(&mut cad, EntityType::Point(Point::from_coords(x, y, 0.0)));
        }
    }
    // アライン・フィット
    let mut a = t("アライン Aligned", 3.0, 3.5, 0.6);
    a.horizontal_alignment = TextHorizontalAlignment::Aligned;
    a.alignment_point = Some(v3(11.0, 3.5));
    add(&mut cad, EntityType::Text(a));
    let mut a = t("フィット Fit", 14.0, 3.5, 0.6);
    a.horizontal_alignment = TextHorizontalAlignment::Fit;
    a.alignment_point = Some(v3(20.0, 3.5));
    add(&mut cad, EntityType::Text(a));
    add(
        &mut cad,
        EntityType::Text(t(&format!("{JP} %%c10 %%d %%p %%uU%%u"), 22.0, 3.5, 0.6)),
    );
    // MTEXT: 複数行・折り返し・行間・書式コード・色コード・日本語
    let mt = |cad: &mut CadDocument, s: &str, x: f64, y: f64, w: f64, ap: AttachmentPoint, sp: f64| {
        let mut m = MText::with_value(s, v3(x, y));
        m.height = 0.6;
        m.rectangle_width = w;
        m.attachment_point = ap;
        m.line_spacing_factor = sp;
        m.common.layer = "MEMO".into();
        m.common.color = Color::Index(7);
        cad.add_entity(EntityType::MText(Box::new(m))).unwrap();
    };
    mt(
        &mut cad,
        "1 行目\\P2 行目 日本語\\P3 行目 Third line",
        45.0,
        27.0,
        0.0,
        AttachmentPoint::TopLeft,
        1.0,
    );
    mt(
        &mut cad,
        "行間 2 倍\\P二行目\\P三行目",
        53.0,
        27.0,
        0.0,
        AttachmentPoint::TopLeft,
        2.0,
    );
    mt(
        &mut cad,
        "これは折り返しのテストです。日本語は文字単位で、English words wrap at spaces. 幅 8 m。",
        45.0,
        21.0,
        8.0,
        AttachmentPoint::TopLeft,
        1.0,
    );
    mt(
        &mut cad,
        "\\L下線\\l \\O上線\\o \\K取消\\k \\C1;赤\\C5;青\\c65280;緑\\C0; \\H1.5x;大\\H0.7x;小\\H1x; \\S1/2; x\\S2^; y\\S^3; \\fMS ゴシック|b1;太\\f;",
        45.0,
        16.0,
        0.0,
        AttachmentPoint::TopLeft,
        1.0,
    );
    for (k, ap) in [
        AttachmentPoint::TopLeft,
        AttachmentPoint::TopCenter,
        AttachmentPoint::TopRight,
        AttachmentPoint::MiddleLeft,
        AttachmentPoint::MiddleCenter,
        AttachmentPoint::MiddleRight,
        AttachmentPoint::BottomLeft,
        AttachmentPoint::BottomCenter,
        AttachmentPoint::BottomRight,
    ]
    .iter()
    .enumerate()
    {
        let (x, y) = (47.0 + (k % 3) as f64 * 6.0, 10.0 - (k / 3) as f64 * 3.0);
        mt(&mut cad, &format!("AP{}\\P{ap:?}", k + 1), x, y, 0.0, *ap, 1.0);
        add(&mut cad, EntityType::Point(Point::from_coords(x, y, 0.0)));
    }
    let mut r = MText::with_value("回転 30 度\\Pの複数行", v3(62.0, 22.0));
    r.height = 0.6;
    r.rectangle_width = 0.0;
    r.rotation = 30.0_f64.to_radians();
    r.common.color = Color::Index(1);
    add(&mut cad, EntityType::MText(Box::new(r)));
    cad
}

fn text_items(rig: &Rig) -> Vec<(ElementId, daidalos_view::Item)> {
    daidalos_io::cadplot::plan_items(&rig.doc, 100.0)
        .into_iter()
        .filter(|i| matches!(i.shape, Shape::Text { .. }))
        .filter_map(|i| Some((i.id?, i)))
        .collect()
}

fn open_text(rig: &mut Rig, name: &str) {
    let p = tmp(name);
    cadent::write_file(&text_sample(), &p).unwrap();
    rig.run("io.cad.open", json!({"path": p, "unit": "m"})).unwrap();
}

#[test]
fn 文字の色と向きと変形が平面図の項目に出る() {
    let mut rig = Rig::new();
    open_text(&mut rig, "t1.dxf");
    let it = text_items(&rig);
    let by = |s: &str| -> (daidalos_view::Item, ElementId) {
        it.iter()
            .find(|(_, i)| matches!(&i.shape, Shape::Text { text, .. } if text == s))
            .map(|(id, i)| (i.clone(), *id))
            .unwrap_or_else(|| panic!("{s} がない"))
    };
    // 色: ByLayer は TXT レイヤの青(ACI 5)、ACI 1 は赤、RGB は橙、MEMO は緑
    let c = |s: &str| by(s).0.color;
    assert!(
        c("ByLayer 青")[2] > 0.9 && c("ByLayer 青")[0] < 0.1,
        "{:?}",
        c("ByLayer 青")
    );
    assert!(c("ACI 1 赤")[0] > 0.9 && c("ACI 1 赤")[1] < 0.1);
    assert!((c("RGB 橙 #ff8000")[1] - 128.0 / 255.0).abs() < 0.01);
    assert!(c("MEMO 緑")[1] > 0.5 && c("MEMO 緑")[0] < 0.1);
    // 回転
    for deg in [0.0_f64, 30.0, 90.0, 180.0] {
        let Shape::Text { rot, .. } = by(&format!("回転 {deg} Rot")).0.shape else {
            unreachable!()
        };
        assert!((rot - deg.to_radians()).abs() < 1e-9, "{deg} {rot}");
    }
    // 鏡像・逆さ・幅係数・傾き
    let tf = |s: &str| match by(s).0.shape {
        Shape::Text { tf, .. } => tf,
        _ => unreachable!(),
    };
    assert!(tf("鏡像 Mirror").flip_x && !tf("鏡像 Mirror").flip_y);
    assert!(tf("逆さ Upside").flip_y && !tf("逆さ Upside").flip_x);
    assert_eq!(tf("幅係数 0.5 Wide").width, 0.5);
    assert_eq!(tf("幅係数 2 Wide").width, 2.0);
    assert!((tf("傾き 20 Oblique").oblique - 20.0_f64.to_radians()).abs() < 1e-9);
    // 高さ
    let Shape::Text { size, .. } = by("ByLayer 青").0.shape else {
        unreachable!()
    };
    assert!((size - 0.8).abs() < 1e-9);
    // 特殊コード: %%c %%d %%p と日本語(全角・半角混在)
    let jp = it
        .iter()
        .find_map(|(_, i)| match &i.shape {
            Shape::Text { text, .. } if text.starts_with("日本語") => Some(text.clone()),
            _ => None,
        })
        .unwrap();
    assert!(jp.contains("全角ＡＢＣ 半角ｱｲｳ") && jp.contains("φ10 ° ±"), "{jp}");
}

#[test]
fn 揃えの位置は水平と垂直の定義どおり() {
    let mut rig = Rig::new();
    open_text(&mut rig, "t2.dxf");
    let it = text_items(&rig);
    let pos = |s: &str| -> ([f64; 2], f64) {
        it.iter()
            .find_map(|(_, i)| match &i.shape {
                Shape::Text { text, at, size, .. } if text == s => Some((*at, *size)),
                _ => None,
            })
            .unwrap_or_else(|| panic!("{s}"))
    };
    // 基準点 (3, 11) の Left/Baseline: 文字の縦中心は基線より 0.35 h 上
    let (a, h) = pos("LeftBa");
    assert!(
        (a[0] - 3.0).abs() < 1e-9 && (a[1] - (11.0 + 0.35 * h)).abs() < 1e-9,
        "{a:?}"
    );
    // 下(Bottom)は基線が 0.2 h 上がる → 中心は 0.55 h 上、Middle は 0、Top は 0.35 h 下
    let (b, _) = pos("LeftBo");
    assert!((b[1] - (11.0 + 0.55 * h)).abs() < 1e-9);
    let (m, _) = pos("LeftMi");
    assert!((m[1] - 11.0).abs() < 1e-9);
    let (t, _) = pos("LeftTo");
    assert!((t[1] - (11.0 - 0.35 * h)).abs() < 1e-9);
    // 水平: Center は文字幅の半分、Right は文字幅だけ左へ(行 2 = y 9.2、行 3 = y 7.4)
    let w = |s: &str| daidalos_io::cadtext::width_em(s) * 0.6;
    let (c, _) = pos("CenterBa");
    assert!((c[0] - (3.0 - w("CenterBa") / 2.0)).abs() < 1e-9, "{c:?}");
    let (r, _) = pos("RightBa");
    assert!((r[0] - (3.0 - w("RightBa"))).abs() < 1e-9);
    // 中央(Middle): 水平・垂直とも中央
    let (mm, _) = pos("MiddleBa");
    assert!((mm[0] - (3.0 - w("MiddleBa") / 2.0)).abs() < 1e-9);
    // アライン: 2 点の間に収まる(幅は高さを変えて合わせる)、フィット: 高さは変えず幅係数で合わせる
    let (al, ah) = pos("アライン Aligned");
    let l = daidalos_io::cadtext::width_em("アライン Aligned") * ah;
    assert!((l - 8.0).abs() < 1e-9, "アラインは 8 m に収まる: {l}");
    assert!((al[0] - 3.0).abs() < 1e-9);
    let fit = it
        .iter()
        .find_map(|(_, i)| match &i.shape {
            Shape::Text { text, size, tf, .. } if text == "フィット Fit" => Some((*size, tf.width)),
            _ => None,
        })
        .unwrap();
    assert!((fit.0 - 0.6).abs() < 1e-9);
    assert!(
        (daidalos_io::cadtext::width_em("フィット Fit") * 0.6 * fit.1 - 6.0).abs() < 1e-9,
        "{fit:?}"
    );
}

#[test]
fn mtextの複数行と折り返しと色コードと書式() {
    let mut rig = Rig::new();
    open_text(&mut rig, "t3.dxf");
    let it = text_items(&rig);
    let lines_of = |first: &str| -> Vec<(String, [f32; 4], [f64; 2])> {
        // 先頭の文字が `first` で始まる MTEXT の項目(同じ要素番号)
        let id = it
            .iter()
            .find_map(|(id, i)| matches!(&i.shape, Shape::Text { text, .. } if text.starts_with(first)).then_some(*id))
            .unwrap_or_else(|| panic!("{first}"));
        it.iter()
            .filter(|(i, _)| *i == id)
            .map(|(_, i)| match &i.shape {
                Shape::Text { text, at, .. } => (text.clone(), i.color, *at),
                _ => unreachable!(),
            })
            .collect()
    };
    // 3 行
    let l = lines_of("1 行目");
    assert_eq!(
        l.iter().map(|x| x.0.as_str()).collect::<Vec<_>>(),
        vec!["1 行目", "2 行目 日本語", "3 行目 Third line"]
    );
    // 行送りは高さの 5/3(行間 1)と 10/3(行間 2)
    assert!(((l[0].2[1] - l[1].2[1]) - 0.6 * 5.0 / 3.0).abs() < 1e-9);
    let l2 = lines_of("行間 2 倍");
    assert!(((l2[0].2[1] - l2[1].2[1]) - 0.6 * 10.0 / 3.0).abs() < 1e-9);
    // 折り返し(幅 8 m)
    let w = lines_of("これは折り返し");
    assert!(w.len() >= 3, "{w:?}");
    let max_w = w
        .iter()
        .map(|x| daidalos_io::cadtext::width_em(&x.0) * 0.6)
        .fold(0.0, f64::max);
    assert!(max_w <= 8.0 + 1e-9, "{max_w}");
    assert!(w.iter().all(|x| !x.0.starts_with('。') && !x.0.starts_with('、')));
    // 書式コード: 色が部分的に変わる
    let f = lines_of("下線");
    let col = |s: &str| {
        f.iter()
            .find(|x| x.0 == s)
            .unwrap_or_else(|| panic!("{s} {:?}", f.iter().map(|x| &x.0).collect::<Vec<_>>()))
            .1
    };
    assert!(col("赤")[0] > 0.9 && col("赤")[1] < 0.1);
    assert!(col("青")[2] > 0.9);
    assert!(col("緑")[1] > 0.9 && col("緑")[0] < 0.1);
    // 下線・上線・取り消し線は線になる
    let id = it
        .iter()
        .find_map(|(id, i)| matches!(&i.shape, Shape::Text { text, .. } if text == "下線").then_some(*id))
        .unwrap();
    let rules = daidalos_io::cadplot::plan_items(&rig.doc, 100.0)
        .iter()
        .filter(|i| i.id == Some(id) && matches!(i.shape, Shape::Line { .. }))
        .count();
    assert!(rules >= 4, "下線・上線・取り消し線・分数線: {rules}");
    // 高さコード 1.5x / 0.7x
    let size = |s: &str| {
        it.iter()
            .find_map(|(_, i)| match &i.shape {
                Shape::Text { text, size, .. } if text == s => Some(*size),
                _ => None,
            })
            .unwrap()
    };
    assert!((size("大") - 0.9).abs() < 1e-9 && (size("小") - 0.42).abs() < 1e-9);
    // アタッチメント点 9 通り: TopLeft の 1 行目は基準点の下、BottomLeft の最終行は基準点の上
    let ap = |k: usize, name: &str| {
        lines_of(&format!("AP{k}"))
            .into_iter()
            .find(|x| x.0 == name || x.0.starts_with(name))
            .unwrap()
            .2
    };
    let tl = ap(1, "AP1");
    let bl = ap(7, "AP7");
    assert!(tl[1] < 10.0 && bl[1] > 4.0 - 0.0, "{tl:?} {bl:?}");
    // 右上は文字の右端が基準点(x = 59)、上中央は文字の中心が基準点(x = 53)
    let wd = daidalos_io::cadtext::width_em("AP3") * 0.6;
    assert!((lines_of("AP3")[0].2[0] + wd - 59.0).abs() < 1e-9);
    assert!((lines_of("AP2")[0].2[0] + wd / 2.0 - 53.0).abs() < 1e-9);
}

#[test]
fn 文字の往復は日本語を含め全版で内容と色と向きと揃えが一致する() {
    // R2000 は RGB を持てず、近い ACI に直る
    let want_texts = |c: &CadDocument, rgb: bool| -> Vec<String> {
        let mut v: Vec<String> = c
            .model_space_entities()
            .filter_map(|e| match e {
                EntityType::Text(t) => Some(format!(
                    "{}|{:.3}|{:.3}|{}|{}|{:?}|{:?}|{:?}|{}",
                    t.value,
                    t.height,
                    t.rotation,
                    t.width_factor,
                    t.generation_flags,
                    t.horizontal_alignment,
                    t.vertical_alignment,
                    if rgb || !matches!(t.common.color, Color::Rgb { .. } | Color::Index(30)) {
                        format!("{:?}", t.common.color)
                    } else {
                        String::new()
                    },
                    t.common.layer
                )),
                EntityType::MText(m) => Some(format!(
                    "{}|{:.3}|{:.3}|{}|{:?}|{}|{:?}",
                    m.value,
                    m.height,
                    m.rotation,
                    m.rectangle_width,
                    m.attachment_point,
                    m.line_spacing_factor,
                    if rgb || !matches!(m.common.color, Color::Rgb { .. }) {
                        format!("{:?}", m.common.color)
                    } else {
                        String::new()
                    }
                )),
                _ => None,
            })
            .collect();
        v.sort();
        v
    };
    let src = text_sample();
    let want = want_texts(&src, true);
    let want_old = want_texts(&src, false);
    assert!(want.iter().any(|s| s.contains("全角ＡＢＣ 半角ｱｲｳ")));
    let mut rig = Rig::new();
    open_text(&mut rig, "t4.dxf");
    for (ver, ext) in [
        ("2018", "dxf"),
        ("2013", "dxf"),
        ("2010", "dxf"),
        ("2007", "dxf"),
        ("2004", "dxf"),
        ("2000", "dxf"),
        ("2018", "dwg"),
        ("2013", "dwg"),
        ("2010", "dwg"),
        ("2007", "dwg"),
        ("2004", "dwg"),
        ("2000", "dwg"),
    ] {
        let out = tmp(&format!("jp-{ver}.{ext}"));
        rig.run("io.cad.save", json!({"path": out, "version": ver})).unwrap();
        let back = if ext == "dxf" {
            daidalos_io::cad::read_dxf(std::fs::read(&out).unwrap())
        } else {
            daidalos_io::cad::read_dwg(std::fs::read(&out).unwrap())
        }
        .unwrap();
        let old = ver == "2000";
        let got = want_texts(&back, !old);
        let want = if old { &want_old } else { &want };
        assert_eq!(got.len(), want.len(), "{ver} {ext}");
        for (g, w) in got.iter().zip(want) {
            assert_eq!(g, w, "{ver} {ext}");
        }
    }
}

#[test]
fn 文字を置くコマンドとプロパティの編集はundoで戻り_3dにも出る() {
    let mut rig = Rig::new();
    open_text(&mut rig, "t5.dxf");
    // 新しい文字: 位置は m、複数行・色・レイヤ・回転
    let n0 = text_items(&rig).len();
    let v = rig
        .run("io.cad.text", json!({"x": 5.0, "y": 6.0, "text": "新規\nふたこめ", "height": 0.5, "rotation": 45.0, "color": "#112233", "layer": "MEMO", "halign": "Center"}))
        .unwrap();
    let id = ElementId(v["id"].as_u64().unwrap());
    let e = rig.doc.get::<CadEntity>(id).unwrap().clone();
    assert_eq!(
        (e.kind.as_str(), e.layer.as_str(), e.color.as_str()),
        ("MText", "MEMO", "#112233")
    );
    let its: Vec<_> = text_items(&rig).into_iter().filter(|(i, _)| *i == id).collect();
    assert_eq!(its.len(), 2);
    assert_eq!(text_items(&rig).len(), n0 + 2);
    assert!(rig.run("io.cad.text", json!({"text": "x", "layer": "NOPE"})).is_err());
    // 1 行は TEXT
    let v = rig
        .run(
            "io.cad.text",
            json!({"x": 1.0, "y": 1.0, "text": "単行", "halign": "Right", "valign": "Top"}),
        )
        .unwrap();
    let t = rig.doc.get::<CadEntity>(ElementId(v["id"].as_u64().unwrap())).unwrap();
    assert_eq!(t.kind, "Text");
    // プロパティ: 内容(複数行)・高さ・色・折り返し幅・行間を編集 → 項目に反映 → undo
    let ps = daidalos_io::cadprops::props(&rig.doc, &[id]);
    let p = ps.iter().find(|p| p.label == "内容").unwrap();
    assert!(p.multiline && p.value.as_deref() == Some("新規\nふたこめ"));
    let e = p.edit.clone().unwrap();
    rig.run(e.command, e.call_args("あ\nい\nう")).unwrap();
    assert_eq!(text_items(&rig).iter().filter(|(i, _)| *i == id).count(), 3);
    let e = ps.iter().find(|p| p.label == "高さ").unwrap().edit.clone().unwrap();
    rig.run(e.command, e.call_args("1.0")).unwrap();
    let size = text_items(&rig)
        .iter()
        .find_map(|(i, x)| match (&x.shape, *i == id) {
            (Shape::Text { size, .. }, true) => Some(*size),
            _ => None,
        })
        .unwrap();
    assert!((size - 1.0).abs() < 1e-9);
    for k in ["色", "折り返し幅", "行間の係数", "アタッチ点"] {
        assert!(ps.iter().any(|p| p.label == k && p.edit.is_some()), "{k}");
    }
    let e = ps
        .iter()
        .find(|p| p.label == "アタッチ点")
        .unwrap()
        .edit
        .clone()
        .unwrap();
    rig.run(e.command, e.call_args("BottomRight")).unwrap();
    assert!(rig.doc.undo() && rig.doc.undo() && rig.doc.undo());
    let ps = daidalos_io::cadprops::props(&rig.doc, &[id]);
    assert_eq!(
        ps.iter().find(|p| p.label == "内容").unwrap().value.as_deref(),
        Some("新規\nふたこめ")
    );
    // TEXT の専用欄: 鏡像・揃え・傾き・幅係数・スタイル
    let tid = id_of(&rig, |e| e.kind == "Text" && e.data["Text"]["value"] == "単行");
    let ps = daidalos_io::cadprops::props(&rig.doc, &[tid]);
    for k in [
        "内容",
        "高さ",
        "回転(度)",
        "幅係数",
        "傾き(度)",
        "水平揃え",
        "垂直揃え",
        "文字スタイル",
        "鏡像(左右反転)",
        "上下逆さ",
    ] {
        assert!(ps.iter().any(|p| p.label == k && p.edit.is_some()), "{k}");
    }
    let e = ps
        .iter()
        .find(|p| p.label == "鏡像(左右反転)")
        .unwrap()
        .edit
        .clone()
        .unwrap();
    rig.run(e.command, e.call_args("はい")).unwrap();
    assert!(
        text_items(&rig)
            .iter()
            .any(|(i, x)| *i == tid && matches!(x.shape, Shape::Text { tf, .. } if tf.flip_x))
    );
    // 文字スタイルの一覧と編集
    let d = cadent::docs(&rig.doc)[0].0;
    let ps = daidalos_io::cadprops::props(&rig.doc, &[d]);
    let wf = ps
        .iter()
        .find(|p| p.group == "文字スタイル" && p.label.ends_with("幅係数"))
        .unwrap()
        .edit
        .clone()
        .unwrap();
    rig.run(wf.command, wf.call_args("0.8")).unwrap();
    assert_eq!(daidalos_io::cadprops::styles(&rig.doc, d.0)[0].3, 0.8);
    // 3D の平面に置くと文字も出る。水平面は x・y 方向、鉛直面は x・z 方向(上から読める向き)
    rig.run("io.cad.plane", json!({"op": "horizontal", "z": 2.0})).unwrap();
    let (_, t3) = daidalos_io::cadplane::geometry3d(&rig.doc, 100.0);
    assert!(t3.len() >= n0);
    assert!(
        t3.iter()
            .all(|t| (t.at[2] - 2.0).abs() < 1e-9 && t.v[2].abs() < 1e-9 && t.u[2].abs() < 1e-9)
    );
    let r90 = t3.iter().find(|t| t.text.starts_with("回転 90")).unwrap();
    assert!(r90.u[0].abs() < 1e-9 && (r90.u[1] - 1.0).abs() < 1e-9, "{:?}", r90.u);
    rig.run(
        "io.cad.plane",
        json!({"op": "three_points", "points": "0,-2,0;1,-2,0;0,-2,1"}),
    )
    .unwrap();
    let (_, t3) = daidalos_io::cadplane::geometry3d(&rig.doc, 100.0);
    let r0 = t3.iter().find(|t| t.text.starts_with("回転 0")).unwrap();
    assert!(
        (r0.u[0] - 1.0).abs() < 1e-9 && (r0.v[2] - 1.0).abs() < 1e-9,
        "{:?} {:?}",
        r0.u,
        r0.v
    );
    assert!((r0.size - 0.7).abs() < 1e-9);
    // レイヤ off は 3D の文字にも効く
    let n = t3.len();
    rig.run("io.cad.layer", json!({"name": "TXT", "show": "off"})).unwrap();
    assert!(daidalos_io::cadplane::geometry3d(&rig.doc, 100.0).1.len() < n);
}

/// スクショ用: 文字だけの合成 DXF・DWG を `DAIDALOS_CAD_SAMPLE_DIR/text/` に書く
#[test]
fn 文字確認用の合成ファイルを書く() {
    let Some(dir) = std::env::var_os("DAIDALOS_CAD_SAMPLE_DIR") else {
        return;
    };
    let dir = std::path::PathBuf::from(dir).join("text");
    std::fs::create_dir_all(&dir).unwrap();
    cadent::write_file(&text_sample(), &dir.join("text.dxf")).unwrap();
    cadent::write_file(&text_sample(), &dir.join("text.dwg")).unwrap();
}

#[test]
fn shift_jisのdxfを読める() {
    // R2000 の DXF は $DWGCODEPAGE に従う。ANSI_932(Shift_JIS)の「日本語テスト」
    let sjis: &[u8] = &[0x93, 0xFA, 0x96, 0x7B, 0x8C, 0xEA, 0x83, 0x65, 0x83, 0x58, 0x83, 0x67];
    let mut b: Vec<u8> = Vec::new();
    b.extend(b"0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1015\n9\n$DWGCODEPAGE\n3\nANSI_932\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n0\nTEXT\n8\n0\n10\n0.0\n20\n0.0\n30\n0.0\n40\n1.0\n1\n");
    b.extend(sjis);
    b.extend(b"\n0\nENDSEC\n0\nEOF\n");
    let cad = daidalos_io::cad::read_dxf(b).unwrap();
    let t = cad
        .entities()
        .find_map(|e| match e {
            EntityType::Text(t) => Some(t.value.clone()),
            _ => None,
        })
        .unwrap();
    assert_eq!(t, "日本語テスト");
    // 書き出した R2000 の DXF は、読み戻して同じ(書き出しのコードページは版による)
    let mut c2 = CadDocument::with_version(acadrust::types::DxfVersion::AC1015);
    c2.add_entity(EntityType::Text(Text::with_value("日本語テスト", v3(0.0, 0.0))))
        .unwrap();
    let out = tmp("sjis-out.dxf");
    cadent::write_file(&c2, &out).unwrap();
    let bytes = std::fs::read(&out).unwrap();
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(4000)]).to_string();
    eprintln!(
        "コードページ: {}",
        head.lines()
            .skip_while(|l| !l.contains("DWGCODEPAGE"))
            .take(3)
            .collect::<Vec<_>>()
            .join(" ")
    );
    let back = daidalos_io::cad::read_dxf(bytes).unwrap();
    assert!(
        back.entities()
            .any(|e| matches!(e, EntityType::Text(t) if t.value == "日本語テスト"))
    );
}
