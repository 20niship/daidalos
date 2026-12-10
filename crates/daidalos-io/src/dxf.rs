//! 図面(`Drawing`)の DXF 書き出し(AutoCAD 2000 形式の ASCII)。レイヤは要素のカテゴリごと。

use std::collections::BTreeMap;
use std::fmt::Write;

use daidalos_core::Document;
use daidalos_core::components::Category;
use daidalos_view::drawing::{Anchor, Drawing, Shape};

/// 注記・通り芯など要素に結び付かない図形のレイヤ
const ANNOTATION: &str = "ANNOTATION";

/// カテゴリ名 → レイヤ名(DXF R2000 は文字コードに依存するので ASCII にする)
fn layer_name(cat: Option<&str>) -> String {
    match cat {
        Some("構造柱") => "STR_COLUMN",
        Some("構造フレーム") => "STR_FRAME",
        Some("外壁") => "WALL",
        Some("屋根") => "ROOF",
        Some("生産設備") => "EQUIPMENT",
        Some("配管") => "PIPE",
        Some("ダクト") => "DUCT",
        Some("ドア") => "DOOR",
        Some("通り芯") => "GRID",
        Some(_) => "OTHER",
        None => ANNOTATION,
    }
    .into()
}

/// AutoCAD の色番号(ACI)のうち近似に使うもの
const ACI: [(u8, [u8; 3]); 14] = [
    (1, [255, 0, 0]),
    (2, [255, 255, 0]),
    (3, [0, 255, 0]),
    (4, [0, 255, 255]),
    (5, [0, 0, 255]),
    (6, [255, 0, 255]),
    (7, [0, 0, 0]),
    (8, [128, 128, 128]),
    (9, [192, 192, 192]),
    (250, [51, 51, 51]),
    (251, [80, 80, 80]),
    (252, [105, 105, 105]),
    (253, [130, 130, 130]),
    (254, [190, 190, 190]),
];

pub(crate) fn aci(c: [f32; 4]) -> u8 {
    let rgb = [0, 1, 2].map(|i| (c[i] * 255.0).round() as i32);
    ACI.iter()
        .min_by_key(|(_, p)| (0..3).map(|i| (p[i] as i32 - rgb[i]).pow(2)).sum::<i32>())
        .map_or(7, |(n, _)| *n)
}

/// 標準の線の太さ(1/100 mm)から近いもの
fn lineweight(width_m: f64, scale: f64) -> i32 {
    const W: [i32; 24] = [
        0, 5, 9, 13, 15, 18, 20, 25, 30, 35, 40, 50, 53, 60, 70, 80, 90, 100, 106, 120, 140, 158, 200, 211,
    ];
    let hundredths = width_m / (scale / 1000.0) * 100.0;
    *W.iter()
        .min_by_key(|w| ((**w as f64) - hundredths).abs() as i64)
        .unwrap_or(&25)
}

/// ASCII 以外は `\U+XXXX`(R2000 の文字列の書き方)
fn text(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_ascii() && !c.is_ascii_control() {
                c.to_string()
            } else {
                format!("\\U+{:04X}", c as u32)
            }
        })
        .collect()
}

/// 図形が結び付く要素のカテゴリからレイヤ名
pub(crate) fn layer_of(doc: &Document, id: Option<daidalos_core::ElementId>) -> String {
    layer_name(id.map(|i| doc.get::<Category>(i).map_or("", |c| c.0.as_str())))
}

struct W {
    out: String,
    handle: u32,
}

impl W {
    fn t(&mut self, code: i32, v: impl std::fmt::Display) {
        let _ = write!(self.out, "{code:>3}\n{v}\n");
    }

    fn h(&mut self) -> String {
        self.handle += 1;
        format!("{:X}", self.handle)
    }

    fn section(&mut self, name: &str) {
        self.t(0, "SECTION");
        self.t(2, name);
    }

    fn end(&mut self) {
        self.t(0, "ENDSEC");
    }

    /// 表の入り口。表のハンドルを返す
    fn table(&mut self, name: &str, n: usize) -> String {
        let h = self.h();
        self.t(0, "TABLE");
        self.t(2, name);
        self.t(5, &h);
        self.t(330, 0);
        self.t(100, "AcDbSymbolTable");
        self.t(70, n);
        h
    }

    fn record(&mut self, ty: &str, sub: &str, owner: &str) -> String {
        let h = self.h();
        self.t(0, ty);
        self.t(5, &h);
        self.t(330, owner);
        self.t(100, "AcDbSymbolTableRecord");
        self.t(100, sub);
        h
    }
}

/// 図面を DXF にする。`scale` は縮尺の分母(線の太さを紙の mm に直すのに使う)。座標は m(`$INSUNITS` = 6)
pub fn drawing_to_dxf(d: &Drawing, doc: &Document, scale: f64) -> String {
    drawing_to_dxf_with(d, doc, scale, &[])
}

/// レイヤ対応表(カテゴリ → レイヤ名・色番号)。`rows` は (カテゴリ, レイヤ名, ACI 色番号 0 = 図形の色)
pub type LayerMap = [(String, String, u8)];

/// 対応表つきの書き出し。表にないカテゴリは既定のレイヤ名
pub fn drawing_to_dxf_with(d: &Drawing, doc: &Document, scale: f64, map: &LayerMap) -> String {
    // (レイヤ名, 指定の色番号)
    let layer_info = |id: Option<daidalos_core::ElementId>| -> (String, Option<u8>) {
        let cat = id.and_then(|i| doc.get::<Category>(i)).map(|c| c.0.as_str());
        match map.iter().find(|(c, l, _)| Some(c.as_str()) == cat && !l.is_empty()) {
            Some((_, l, n)) => (l.clone(), (*n > 0).then_some(*n)),
            None => (layer_of(doc, id), None),
        }
    };
    let layer_of = |id| layer_info(id).0;
    let mut layers: BTreeMap<String, u8> = BTreeMap::new();
    layers.insert(ANNOTATION.into(), aci(daidalos_view::rgb(daidalos_view::plan::INK)));
    for it in &d.items {
        let (l, n) = layer_info(it.id);
        layers.entry(l).or_insert(n.unwrap_or_else(|| aci(it.color)));
    }
    let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    let mut grow = |p: [f64; 2]| {
        for k in 0..2 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    };
    for it in &d.items {
        match &it.shape {
            Shape::Line { a, b, .. } => {
                grow(*a);
                grow(*b);
            }
            Shape::Fill { rings, .. } => rings.iter().flatten().for_each(|p| grow(*p)),
            Shape::Circle { c, r, .. } => {
                grow([c[0] - r, c[1] - r]);
                grow([c[0] + r, c[1] + r]);
            }
            Shape::Text { at, .. } => grow(*at),
        }
    }
    if lo[0] > hi[0] {
        (lo, hi) = ([0.0; 2], [0.0; 2]);
    }

    let mut w = W {
        out: String::new(),
        handle: 0x10,
    };
    w.section("HEADER");
    w.t(9, "$ACADVER");
    w.t(1, "AC1015");
    w.t(9, "$INSUNITS");
    w.t(70, 6);
    w.t(9, "$EXTMIN");
    w.t(10, lo[0]);
    w.t(20, lo[1]);
    w.t(30, 0);
    w.t(9, "$EXTMAX");
    w.t(10, hi[0]);
    w.t(20, hi[1]);
    w.t(30, 0);
    w.t(9, "$HANDSEED");
    let seed_at = w.out.len();
    w.t(5, "FFFFFF");
    w.end();
    w.section("CLASSES");
    w.end();

    w.section("TABLES");
    let vport = w.table("VPORT", 1);
    w.record("VPORT", "AcDbViewportTableRecord", &vport);
    w.t(2, "*Active");
    w.t(70, 0);
    w.t(0, "ENDTAB");
    let lt = w.table("LTYPE", 4);
    for (name, desc, dashed) in [
        ("ByBlock", "", false),
        ("ByLayer", "", false),
        ("CONTINUOUS", "Solid line", false),
        ("DASHED", "Dashed __ __ __", true),
    ] {
        w.record("LTYPE", "AcDbLinetypeTableRecord", &lt);
        w.t(2, name);
        w.t(70, 0);
        w.t(3, desc);
        w.t(72, 65);
        w.t(73, if dashed { 2 } else { 0 });
        w.t(40, if dashed { 0.75 } else { 0.0 });
        if dashed {
            for l in [0.5, -0.25] {
                w.t(49, l);
                w.t(74, 0);
            }
        }
    }
    w.t(0, "ENDTAB");
    let lay = w.table("LAYER", layers.len() + 1);
    w.record("LAYER", "AcDbLayerTableRecord", &lay);
    w.t(2, "0");
    w.t(70, 0);
    w.t(62, 7);
    w.t(6, "CONTINUOUS");
    for (name, c) in &layers {
        w.record("LAYER", "AcDbLayerTableRecord", &lay);
        w.t(2, name);
        w.t(70, 0);
        w.t(62, *c);
        w.t(6, "CONTINUOUS");
    }
    w.t(0, "ENDTAB");
    let st = w.table("STYLE", 1);
    w.record("STYLE", "AcDbTextStyleTableRecord", &st);
    w.t(2, "STANDARD");
    w.t(70, 0);
    w.t(40, 0.0);
    w.t(41, 1.0);
    w.t(50, 0.0);
    w.t(71, 0);
    w.t(42, 0.2);
    w.t(3, "txt");
    w.t(4, "");
    w.t(0, "ENDTAB");
    let ap = w.table("APPID", 1);
    w.record("APPID", "AcDbRegAppTableRecord", &ap);
    w.t(2, "ACAD");
    w.t(70, 0);
    w.t(0, "ENDTAB");
    let br = w.table("BLOCK_RECORD", 2);
    let ms = w.record("BLOCK_RECORD", "AcDbBlockTableRecord", &br);
    w.t(2, "*Model_Space");
    let ps = w.record("BLOCK_RECORD", "AcDbBlockTableRecord", &br);
    w.t(2, "*Paper_Space");
    w.t(0, "ENDTAB");
    w.end();

    w.section("BLOCKS");
    for (name, owner) in [("*Model_Space", &ms), ("*Paper_Space", &ps)] {
        let h = w.h();
        w.t(0, "BLOCK");
        w.t(5, &h);
        w.t(330, owner);
        w.t(100, "AcDbEntity");
        w.t(8, "0");
        w.t(100, "AcDbBlockBegin");
        w.t(2, name);
        w.t(70, 0);
        w.t(10, 0);
        w.t(20, 0);
        w.t(30, 0);
        w.t(3, name);
        w.t(1, "");
        let h = w.h();
        w.t(0, "ENDBLK");
        w.t(5, &h);
        w.t(330, owner);
        w.t(100, "AcDbEntity");
        w.t(8, "0");
        w.t(100, "AcDbBlockEnd");
    }
    w.end();

    w.section("ENTITIES");
    for it in &d.items {
        let layer = layer_of(it.id);
        let c = layer_info(it.id).1.unwrap_or_else(|| aci(it.color));
        let head = |w: &mut W, ty: &str| {
            let h = w.h();
            w.t(0, ty);
            w.t(5, &h);
            w.t(330, &ms);
            w.t(100, "AcDbEntity");
            w.t(8, &layer);
            w.t(62, c);
        };
        match &it.shape {
            Shape::Line { a, b, width, dashed } => {
                head(&mut w, "LINE");
                if *dashed {
                    w.t(6, "DASHED");
                }
                w.t(370, lineweight(*width, scale));
                w.t(100, "AcDbLine");
                for (k, p) in [a, b].into_iter().enumerate() {
                    w.t(10 + k as i32, p[0]);
                    w.t(20 + k as i32, p[1]);
                    w.t(30 + k as i32, 0);
                }
            }
            Shape::Circle { c: ctr, r, width } => {
                head(&mut w, "CIRCLE");
                w.t(370, lineweight(*width, scale));
                w.t(100, "AcDbCircle");
                w.t(10, ctr[0]);
                w.t(20, ctr[1]);
                w.t(30, 0);
                w.t(40, r);
            }
            Shape::Text {
                at,
                size,
                text: s,
                anchor,
                ..
            } => {
                head(&mut w, "TEXT");
                w.t(100, "AcDbText");
                w.t(10, at[0]);
                w.t(20, at[1]);
                w.t(30, 0);
                w.t(40, size);
                w.t(1, text(s));
                w.t(7, "STANDARD");
                w.t(72, if *anchor == Anchor::Center { 1 } else { 0 });
                w.t(11, at[0]);
                w.t(21, at[1]);
                w.t(31, 0);
                w.t(100, "AcDbText");
                w.t(73, 2);
            }
            Shape::Fill { rings, .. } => {
                head(&mut w, "HATCH");
                w.t(100, "AcDbHatch");
                w.t(10, 0);
                w.t(20, 0);
                w.t(30, 0);
                w.t(210, 0);
                w.t(220, 0);
                w.t(230, 1);
                w.t(2, "SOLID");
                w.t(70, 1);
                w.t(71, 0);
                w.t(91, rings.len());
                for (k, r) in rings.iter().enumerate() {
                    w.t(92, if k == 0 { 3 } else { 2 });
                    w.t(72, 0);
                    w.t(73, 1);
                    w.t(93, r.len());
                    for p in r {
                        w.t(10, p[0]);
                        w.t(20, p[1]);
                    }
                    w.t(97, 0);
                }
                w.t(75, 0);
                w.t(76, 1);
                w.t(98, 0);
            }
        }
    }
    w.end();

    w.section("OBJECTS");
    let root = w.h();
    w.t(0, "DICTIONARY");
    w.t(5, &root);
    w.t(330, 0);
    w.t(100, "AcDbDictionary");
    w.t(281, 1);
    w.end();
    w.t(0, "EOF");

    let seed = format!("{:X}", w.handle + 1);
    let mut out = w.out;
    out.replace_range(seed_at..seed_at + "  5\nFFFFFF\n".len(), &format!("  5\n{seed}\n"));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// DXF を (グループコード, 値) の列にする
    pub fn pairs(s: &str) -> Vec<(i32, String)> {
        let l: Vec<&str> = s.lines().collect();
        l.chunks(2)
            .map(|c| (c[0].trim().parse().unwrap(), c[1].to_string()))
            .collect()
    }

    fn sample() -> (Drawing, Document) {
        let doc = daidalos_testkit::factory2();
        let mut d = Drawing::default();
        let col = [0.5, 0.5, 0.5, 1.0];
        d.line(None, col, [0.0, 0.0], [1.0, 0.0], 0.0007);
        d.dashed(None, col, [0.0, 1.0], [1.0, 1.0], 0.0007);
        d.circle(None, col, [2.0, 2.0], 0.5, 0.0007);
        d.text(col, [0.0, 3.0], 0.1, "柱 X1 'a'", Anchor::Center);
        d.fill(
            None,
            col,
            vec![
                vec![[0.0, 0.0], [4.0, 0.0], [4.0, 4.0], [0.0, 4.0]],
                vec![[1.0, 1.0], [1.0, 2.0], [2.0, 2.0]],
            ],
        );
        (d, doc)
    }

    #[test]
    fn structure_is_well_formed() {
        let (d, doc) = sample();
        let s = drawing_to_dxf(&d, &doc, 200.0);
        let p = pairs(&s);
        // SECTION / ENDSEC が対になり、入れ子にならない
        let mut open = false;
        let mut names = Vec::new();
        for (i, (c, v)) in p.iter().enumerate() {
            match (*c, v.as_str()) {
                (0, "SECTION") => {
                    assert!(!open);
                    open = true;
                    names.push(p[i + 1].1.clone());
                }
                (0, "ENDSEC") => {
                    assert!(open);
                    open = false;
                }
                _ => {}
            }
        }
        assert!(!open);
        assert_eq!(names, ["HEADER", "CLASSES", "TABLES", "BLOCKS", "ENTITIES", "OBJECTS"]);
        assert_eq!(p.last().unwrap(), &(0, "EOF".to_string()));
        // TABLE / ENDTAB も対
        assert_eq!(
            p.iter().filter(|x| **x == (0, "TABLE".into())).count(),
            p.iter().filter(|x| **x == (0, "ENDTAB".into())).count()
        );
        // ハンドル(5)は重複せず、所有者(330)は存在するハンドル
        let handles: Vec<_> = p.iter().filter(|x| x.0 == 5).map(|x| x.1.clone()).collect();
        let uniq: std::collections::BTreeSet<_> = handles.iter().collect();
        assert_eq!(uniq.len(), handles.len());
        for (c, v) in &p {
            if *c == 330 && v != "0" {
                assert!(handles.contains(v), "所有者 {v} がありません");
            }
        }
        // 図形の数
        let n = |t: &str| p.iter().filter(|x| **x == (0, t.to_string())).count();
        assert_eq!((n("LINE"), n("CIRCLE"), n("TEXT"), n("HATCH")), (2, 1, 1, 1));
        assert!(s.contains("\\U+67F1"));
        assert!(p.contains(&(6, "DASHED".into())));
    }
}
