//! DXF・DWG を図形ごとの要素として持つ。座標は往復で劣化させないよう図面の単位のまま持ち、描画時に `CadDoc.unit_m` で m にする。

use std::collections::BTreeMap;
use std::sync::LazyLock;

use acadrust::entities::{EntityCommon, EntityType};
use acadrust::tables::Layer;
use acadrust::types::{Color, LineWeight};
use acadrust::{CadDocument, Handle};
use daidalos_command::{CommandError, Exec};
use daidalos_core::bevy_ecs;
use daidalos_core::bevy_ecs::component::Component;
use daidalos_core::{Document, ElementId};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub const CAT_DOC: &str = "CAD 文書";
pub const CAT_LAYER: &str = "CAD レイヤ";
pub const CAT_LT: &str = "CAD 線種";

/// 読み込んだ CAD ファイル 1 つ(ルート要素)
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CadDoc {
    pub file: String,
    pub version: String,
    /// "m" / "mm" / "cm" / "ft" / "in" / "km" / "yd"
    pub unit: String,
    /// 図面の 1 単位が何 m か
    pub unit_m: f64,
    /// $LTSCALE
    pub ltscale: f64,
    /// モデル空間の図形を除いた CAD 文書全体(JSON)
    pub base: String,
    /// 平面図に重ねて描く(`false` なら 3D の平面にだけ置く)
    #[serde(default = "yes")]
    pub plan: bool,
}

fn yes() -> bool {
    true
}

#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CadLayer {
    /// `CadDoc` の要素番号
    pub doc: u64,
    pub name: String,
    /// 読み込んだときの名前(名前変更の書き戻しに使う。新規は空)
    pub orig: String,
    /// "7"(ACI)・"#rrggbb"
    pub color: String,
    pub linetype: String,
    /// 1/100 mm(-3 は既定)
    pub lineweight: i32,
    pub on: bool,
    pub frozen: bool,
    pub locked: bool,
    pub plot: bool,
    pub description: String,
}

#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CadLinetype {
    pub doc: u64,
    pub name: String,
    pub description: String,
    /// 長さの列。正 = 線、負 = 空き、0 = 点(図面の単位)
    pub pattern: Vec<f64>,
}

#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CadEntity {
    pub doc: u64,
    /// "Line"・"Circle"・"LwPolyline"・"Text" など(acadrust の EntityType の名前)
    pub kind: String,
    pub layer: String,
    /// "ByLayer" / "ByBlock" / "1"〜"255"(ACI) / "#rrggbb"
    pub color: String,
    /// 空 = ByLayer
    pub linetype: String,
    /// 1/100 mm。-1 ByLayer・-2 ByBlock・-3 既定
    pub lineweight: i32,
    pub ltscale: f64,
    pub visible: bool,
    pub handle: u64,
    /// acadrust の EntityType の JSON(共通部分から上の欄を除いた残りだけを持つ)
    pub data: Value,
}

pub fn register(doc: &mut Document) {
    if doc.component_info("CadEntity").is_none() {
        let c = |n: &str| daidalos_core::ComponentInfo::new(n, crate::PLUGIN);
        doc.register::<CadDoc>(c("CadDoc")).expect("重複は上で除いた");
        doc.register::<CadLayer>(c("CadLayer")).expect("重複は上で除いた");
        doc.register::<CadLinetype>(c("CadLinetype")).expect("重複は上で除いた");
        doc.register::<CadEntity>(c("CadEntity")).expect("重複は上で除いた");
    }
}

// ---- 色・線の太さ ----

pub fn color_str(c: Color) -> String {
    match c {
        Color::ByLayer => "ByLayer".into(),
        Color::ByBlock => "ByBlock".into(),
        Color::None => "None".into(),
        Color::Index(i) => i.to_string(),
        Color::Rgb { r, g, b } => format!("#{r:02x}{g:02x}{b:02x}"),
    }
}

pub fn parse_color(s: &str) -> Option<Color> {
    let s = s.trim();
    Some(match s.to_ascii_lowercase().as_str() {
        "bylayer" | "" => Color::ByLayer,
        "byblock" => Color::ByBlock,
        "none" => Color::None,
        t => {
            if let Some(h) = t.strip_prefix('#') {
                let v = u32::from_str_radix(h, 16).ok().filter(|_| h.len() == 6)?;
                Color::Rgb {
                    r: (v >> 16) as u8,
                    g: (v >> 8) as u8,
                    b: v as u8,
                }
            } else {
                Color::Index(t.parse::<u8>().ok().filter(|v| *v >= 1)?)
            }
        }
    })
}

/// 画面の色(0〜1)。白(背景色)は黒として扱う(AutoCAD の ACI 7 と同じ)
pub fn rgba(c: Color) -> Option<[f32; 4]> {
    let (r, g, b) = c.rgb()?;
    if (r, g, b) == (255, 255, 255) {
        return Some(daidalos_view::rgb(daidalos_view::plan::INK));
    }
    Some([r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, 1.0])
}

pub fn lw_name(v: i32) -> String {
    match v {
        -1 => "ByLayer".into(),
        -2 => "ByBlock".into(),
        -3 => "既定".into(),
        v => format!("{:.2} mm", v as f64 / 100.0),
    }
}

/// 線の太さの選択肢(1/100 mm)
pub const LINEWEIGHTS: [i32; 24] = [
    -1, -2, -3, 0, 5, 9, 13, 15, 18, 20, 25, 30, 35, 40, 50, 53, 60, 70, 80, 90, 100, 106, 120, 211,
];

pub fn parse_lw(s: &str) -> Option<i32> {
    let t = s.trim();
    match t.to_ascii_lowercase().as_str() {
        "bylayer" => return Some(-1),
        "byblock" => return Some(-2),
        "既定" | "default" => return Some(-3),
        _ => {}
    }
    let t = t.trim_end_matches("mm").trim();
    if let Ok(v) = t.parse::<f64>() {
        // "0.25" は mm、"25" のような大きい値は 1/100 mm
        return Some(if t.contains('.') || v < 3.0 {
            (v * 100.0).round() as i32
        } else {
            v as i32
        });
    }
    None
}

pub fn unit_m(u: &str) -> Option<f64> {
    Some(match u {
        "m" => 1.0,
        "mm" => 0.001,
        "cm" => 0.01,
        "ft" => 0.3048,
        "in" => 0.0254,
        "km" => 1000.0,
        "yd" => 0.9144,
        _ => return None,
    })
}

fn unit_of_insunits(v: i16) -> Option<&'static str> {
    Some(match v {
        1 => "in",
        2 => "ft",
        4 => "mm",
        5 => "cm",
        6 => "m",
        7 => "km",
        10 => "yd",
        _ => return None,
    })
}

// ---- 図形の分解と組み立て ----

static DEFAULT_COMMON: LazyLock<Map<String, Value>> =
    LazyLock::new(|| match serde_json::to_value(EntityCommon::default()) {
        Ok(Value::Object(m)) => m,
        _ => Map::new(),
    });

/// 共通部分(`common`)の JSON ポインタ。Dimension のように入れ子の中にある場合もある
fn common_path(v: &Value) -> Option<String> {
    fn walk(v: &Value, p: &mut String) -> bool {
        let Value::Object(m) = v else { return false };
        if matches!(m.get("common"), Some(Value::Object(_))) {
            p.push_str("/common");
            return true;
        }
        for (k, x) in m {
            let n = p.len();
            p.push('/');
            p.push_str(k);
            if walk(x, p) {
                return true;
            }
            p.truncate(n);
        }
        false
    }
    let mut p = String::new();
    walk(v, &mut p).then_some(p)
}

const FROM_COMMON: [&str; 8] = [
    "layer",
    "color",
    "line_weight",
    "linetype",
    "linetype_scale",
    "invisible",
    "handle",
    "owner_handle",
];

/// 図形を 1 つの要素にする分解。空間(モデル空間以外)の図形は呼ばない
pub fn split(doc: u64, e: &EntityType) -> Option<CadEntity> {
    let mut v = serde_json::to_value(e).ok()?;
    let kind = v.as_object()?.keys().next()?.clone();
    let path = common_path(&v)?;
    let c = v.pointer_mut(&path)?.as_object_mut()?;
    let c0 = e.common();
    for (k, d) in DEFAULT_COMMON.iter() {
        if c.get(k) == Some(d) {
            c.remove(k);
        }
    }
    for k in FROM_COMMON {
        c.remove(k);
    }
    Some(CadEntity {
        doc,
        kind,
        layer: c0.layer.clone(),
        color: color_str(c0.color),
        linetype: c0.linetype.clone(),
        lineweight: c0.line_weight.value() as i32,
        ltscale: c0.linetype_scale,
        visible: !c0.invisible,
        handle: c0.handle.value(),
        data: v,
    })
}

/// `split` の逆。`ms` はモデル空間のブロックレコードのハンドル
pub fn build(ce: &CadEntity, ms: Handle) -> Result<EntityType, String> {
    let mut v = ce.data.clone();
    let path = common_path(&v).ok_or("図形の共通部分がありません")?;
    let c = v
        .pointer_mut(&path)
        .and_then(Value::as_object_mut)
        .ok_or("図形の共通部分が読めません")?;
    for (k, d) in DEFAULT_COMMON.iter() {
        c.entry(k.clone()).or_insert_with(|| d.clone());
    }
    let j = |x: Result<Value, serde_json::Error>| x.unwrap_or(Value::Null);
    c.insert("layer".into(), ce.layer.clone().into());
    c.insert(
        "color".into(),
        j(serde_json::to_value(parse_color(&ce.color).unwrap_or_default())),
    );
    c.insert(
        "line_weight".into(),
        j(serde_json::to_value(LineWeight::from_value(ce.lineweight as i16))),
    );
    c.insert("linetype".into(), ce.linetype.clone().into());
    c.insert("linetype_scale".into(), ce.ltscale.into());
    c.insert("invisible".into(), (!ce.visible).into());
    c.insert("handle".into(), ce.handle.into());
    c.insert("owner_handle".into(), ms.value().into());
    serde_json::from_value(v).map_err(|e| format!("{} を組み立てられません: {e}", ce.kind))
}

/// 要素の図形を `EntityType` にする(モデル空間のハンドルは不要な用途向け)
pub fn entity(ce: &CadEntity) -> Option<EntityType> {
    build(ce, Handle::NULL).ok()
}

// ---- 読み込み ----

pub struct Imported {
    pub doc: CadDoc,
    pub layers: Vec<CadLayer>,
    pub linetypes: Vec<CadLinetype>,
    pub ents: Vec<CadEntity>,
    /// モデル空間以外(ブロック定義・ペーパー空間)に残した図形の数
    pub kept: usize,
}

/// 読み込んだ CAD 文書を要素に分ける。`unit` は "auto" か単位名
pub fn import(mut cad: CadDocument, file: &str, unit: &str) -> Result<Imported, String> {
    let ms: Vec<Handle> = cad
        .block_records
        .get("*Model_Space")
        .map(|b| b.entity_handles.clone())
        .unwrap_or_default();
    let mut ents = Vec::with_capacity(ms.len());
    for h in ms {
        let Some(e) = cad.remove_entity_arc(h) else { continue };
        if let Some(c) = split(0, &e) {
            ents.push(c);
        }
    }
    if let Some(b) = cad.block_records.get_mut("*Model_Space") {
        b.entity_handles.clear();
    }
    let kept = cad.entities().count();
    let unit = match unit {
        "" | "auto" => unit_of_insunits(cad.header.insertion_units)
            .map(String::from)
            .unwrap_or_else(|| {
                // 単位なしの図面は、範囲が大きければ mm とみなす
                let m = cad.header.model_space_extents_max;
                if m.x.abs().max(m.y.abs()) < 1e19 && m.x.abs().max(m.y.abs()) > 1000.0 {
                    "mm".into()
                } else {
                    "m".into()
                }
            }),
        u => u.to_string(),
    };
    let unit_m = unit_m(&unit).ok_or_else(|| format!("単位 {unit} は使えません(m・mm・cm・ft・in・km・yd)"))?;
    let layers = cad
        .layers
        .iter()
        .map(|l| CadLayer {
            doc: 0,
            name: l.name.clone(),
            orig: l.name.clone(),
            color: color_str(l.color),
            linetype: l.line_type.clone(),
            lineweight: l.line_weight.value() as i32,
            on: !l.flags.off,
            frozen: l.flags.frozen,
            locked: l.flags.locked,
            plot: l.is_plottable,
            description: l.description.clone(),
        })
        .collect();
    let linetypes = cad
        .line_types
        .iter()
        .map(|t| CadLinetype {
            doc: 0,
            name: t.name.clone(),
            description: t.description.clone(),
            pattern: t.elements.iter().map(|e| e.length).collect(),
        })
        .collect();
    let doc = CadDoc {
        file: file.into(),
        version: format!("{:?}", cad.version),
        unit,
        unit_m,
        ltscale: if cad.header.linetype_scale > 0.0 {
            cad.header.linetype_scale
        } else {
            1.0
        },
        base: serde_json::to_string(&cad).map_err(|e| e.to_string())?,
        plan: true,
    };
    Ok(Imported {
        doc,
        layers,
        linetypes,
        ents,
        kept,
    })
}

/// 読み込み結果の集計
#[derive(Debug, Default, Clone)]
pub struct CadReport {
    pub doc: u64,
    pub version: String,
    pub unit: String,
    pub entities: usize,
    pub kinds: BTreeMap<String, usize>,
    pub layers: usize,
    pub linetypes: usize,
    /// 図形として描けない種類(要素としては持つ)
    pub undrawn: BTreeMap<String, usize>,
    /// モデル空間以外に残した図形(ブロック定義の中身など)
    pub kept: usize,
}

impl CadReport {
    pub fn message(&self) -> String {
        let k = |m: &BTreeMap<String, usize>| m.iter().map(|(a, b)| format!("{a}×{b}")).collect::<Vec<_>>().join("・");
        let mut s = format!(
            "CAD を読み込みました({}・単位 {}): 図形 {}({})、レイヤ {}、線種 {}、ブロック内などに保持した図形 {}",
            self.version,
            self.unit,
            self.entities,
            k(&self.kinds),
            self.layers,
            self.linetypes,
            self.kept
        );
        if !self.undrawn.is_empty() {
            s += &format!("。平面図に描かない種類(要素と書き戻しは対応): {}", k(&self.undrawn));
        }
        s
    }
}

/// 文書に要素を作る(Undo は 1 回で全部戻る)
pub fn spawn(cx: &mut Exec<'_>, imp: Imported) -> Result<CadReport, CommandError> {
    let name = std::path::Path::new(&imp.doc.file)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("CAD")
        .to_string();
    let mut rep = CadReport {
        version: imp.doc.version.clone(),
        unit: imp.doc.unit.clone(),
        entities: imp.ents.len(),
        layers: imp.layers.len(),
        linetypes: imp.linetypes.len(),
        kept: imp.kept,
        ..Default::default()
    };
    let id = cx.create(None, &name, CAT_DOC, None)?;
    rep.doc = id.0;
    cx.set(id, imp.doc)?;
    for mut l in imp.layers {
        l.doc = id.0;
        let e = cx.create(None, &l.name, CAT_LAYER, None)?;
        cx.set(e, l)?;
    }
    for mut t in imp.linetypes {
        t.doc = id.0;
        let e = cx.create(None, &t.name, CAT_LT, None)?;
        cx.set(e, t)?;
    }
    for mut c in imp.ents {
        c.doc = id.0;
        *rep.kinds.entry(c.kind.clone()).or_default() += 1;
        if !crate::cadplot::drawn(&c.kind) {
            *rep.undrawn.entry(c.kind.clone()).or_default() += 1;
        }
        let e = cx.create(None, &format!("{} {:X}", c.kind, c.handle), "CAD 図形", None)?;
        cx.set(e, c)?;
    }
    Ok(rep)
}

// ---- 文書の中の CAD 要素 ----

pub fn docs(doc: &Document) -> Vec<(ElementId, CadDoc)> {
    let mut v: Vec<_> = doc
        .query::<(&ElementId, &CadDoc)>()
        .iter()
        .map(|(i, d)| (*i, d.clone()))
        .collect();
    v.sort_by_key(|x| x.0);
    v
}

pub fn layers(doc: &Document, cad: u64) -> Vec<(ElementId, CadLayer)> {
    let mut v: Vec<_> = doc
        .query::<(&ElementId, &CadLayer)>()
        .iter()
        .filter(|(_, l)| l.doc == cad)
        .map(|(i, l)| (*i, l.clone()))
        .collect();
    v.sort_by_key(|x| x.0);
    v
}

pub fn linetypes(doc: &Document, cad: u64) -> Vec<(ElementId, CadLinetype)> {
    let mut v: Vec<_> = doc
        .query::<(&ElementId, &CadLinetype)>()
        .iter()
        .filter(|(_, l)| l.doc == cad)
        .map(|(i, l)| (*i, l.clone()))
        .collect();
    v.sort_by_key(|x| x.0);
    v
}

pub fn entities(doc: &Document, cad: u64) -> Vec<(ElementId, CadEntity)> {
    let mut v: Vec<_> = doc
        .query::<(&ElementId, &CadEntity)>()
        .iter()
        .filter(|(_, e)| e.doc == cad)
        .map(|(i, e)| (*i, e.clone()))
        .collect();
    v.sort_by_key(|x| x.0);
    v
}

/// 書き戻し。レイヤは要素のほうを正にし、図形は要素番号の順(= 読み込んだ順)に戻す
pub fn export(doc: &Document, id: ElementId) -> Result<CadDocument, String> {
    let d = doc.get::<CadDoc>(id).ok_or("CAD 文書の要素ではありません")?;
    let mut cad: CadDocument = serde_json::from_str(&d.base).map_err(|e| format!("CAD 文書を復元できません: {e}"))?;
    let ls = layers(doc, id.0);
    if !ls.is_empty() {
        let keep: Vec<String> = ls.iter().map(|(_, l)| l.orig.clone()).collect();
        let gone: Vec<String> = cad
            .layers
            .iter()
            .map(|l| l.name.clone())
            .filter(|n| n != "0" && !keep.contains(n))
            .collect();
        for n in gone {
            cad.layers.remove(&n);
        }
    }
    for (_, l) in &ls {
        if !l.orig.is_empty() && l.orig != l.name {
            let _ = cad.rename_layer(&l.orig, &l.name);
        }
        if cad.layers.get(&l.name).is_none() {
            let _ = cad.layers.add(Layer::new(&l.name));
        }
        if let Some(t) = cad.layers.get_mut(&l.name) {
            t.color = parse_color(&l.color).unwrap_or(Color::Index(7));
            t.line_type = l.linetype.clone();
            t.line_weight = LineWeight::from_value(l.lineweight as i16);
            t.flags.off = !l.on;
            t.flags.frozen = l.frozen;
            t.flags.locked = l.locked;
            t.is_plottable = l.plot;
            t.description = l.description.clone();
        }
    }
    let ms = cad.header.model_space_block_handle;
    cad.reserve_entities(0);
    for (_, c) in entities(doc, id.0) {
        let e = build(&c, ms)?;
        cad.add_entity(e).map_err(|e| e.to_string())?;
    }
    Ok(cad)
}

/// 図形の拡張子ごとの書き出し(`.dxf` は DXF、`.dwg` は DWG)
pub fn write_file(cad: &CadDocument, path: &std::path::Path) -> Result<(), String> {
    use acadrust::{DwgWriter, DxfWriter};
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let bytes = match ext.as_str() {
        "dwg" => DwgWriter::write_to_vec(cad).map_err(|e| e.to_string())?,
        "dxf" => DxfWriter::new(cad).write_to_vec().map_err(|e| e.to_string())?,
        _ => return Err("拡張子は .dxf か .dwg にしてください".into()),
    };
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    std::fs::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))
}
