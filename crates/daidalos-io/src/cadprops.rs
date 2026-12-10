//! プロパティ欄に出す CAD 図形・文書・平面の値(egui 非依存)。値の編集は `Edit` のコマンドで行う(Undo で戻る)。

use daidalos_core::{Document, ElementId};
use serde_json::{Value, json};

use crate::cadent::{self, CadDoc, CadEntity};
use crate::cadplane::{self, CadPlane};
use crate::cadplot;

#[derive(Clone, Debug, PartialEq)]
pub struct Edit {
    pub command: &'static str,
    /// 固定の引数
    pub args: Value,
    /// 新しい値を入れる引数名(`io.cad.entity` は `value`)
    pub arg: &'static str,
}

impl Edit {
    /// コマンドに渡す引数(欄の文字を引数の型に直す)
    pub fn call_args(&self, text: &str) -> Value {
        let mut a = self.args.clone();
        let v = match self.arg {
            "visible" | "plan" => json!(text == "はい"),
            "rotation" | "scale" | "cad_x" | "cad_y" | "z" | "height" | "width_factor" | "oblique" => {
                match text.trim().parse::<f64>() {
                    Ok(n) => json!(n),
                    Err(_) => json!(text),
                }
            }
            _ => json!(text),
        };
        a[self.arg] = v;
        a
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Prop {
    pub group: &'static str,
    pub label: String,
    /// `None` は複数選択で値が違う
    pub value: Option<String>,
    pub choices: Vec<String>,
    pub edit: Option<Edit>,
    /// 複数行の入力欄で編集する(文字の内容)
    pub multiline: bool,
}

fn num(v: f64) -> String {
    let t = format!("{v:.4}");
    t.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn common(vals: impl Iterator<Item = String>) -> Option<String> {
    let mut it = vals;
    let f = it.next()?;
    it.all(|v| v == f).then_some(f)
}

fn ro(group: &'static str, label: &str, v: String) -> Prop {
    Prop {
        group,
        label: label.into(),
        value: Some(v),
        choices: vec![],
        edit: None,
        multiline: false,
    }
}

fn read(e: &CadEntity, ptr: &str) -> String {
    let (p, deg) = ptr.strip_suffix("@deg").map_or((ptr, false), |p| (p, true));
    match e.data.pointer(p) {
        Some(Value::Number(n)) => {
            let v = n.as_f64().unwrap_or(0.0);
            num(if deg { v.to_degrees() } else { v })
        }
        Some(Value::String(s)) if p.ends_with("/MText/value") => s.replace("\\P", "\n"),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Bool(b)) => (if *b { "はい" } else { "いいえ" }).into(),
        _ => String::new(),
    }
}

const H_ALIGN: [&str; 6] = ["Left", "Center", "Right", "Aligned", "Middle", "Fit"];
const V_ALIGN: [&str; 4] = ["Baseline", "Bottom", "Middle", "Top"];
const ATTACH: [&str; 9] = [
    "TopLeft",
    "TopCenter",
    "TopRight",
    "MiddleLeft",
    "MiddleCenter",
    "MiddleRight",
    "BottomLeft",
    "BottomCenter",
    "BottomRight",
];

/// 編集できる欄 1 つ: ラベル・データの位置・選択肢・複数行
type Field = (&'static str, String, Vec<String>, bool);

fn yesno() -> Vec<String> {
    vec!["はい".into(), "いいえ".into()]
}

/// 図形の種類ごとに出す値。`(ラベル, データの位置)` は編集できる
fn editable(kind: &str, styles: &[String]) -> Vec<Field> {
    let f = |l: &'static str, p: &str| -> Field { (l, format!("/{kind}{p}"), vec![], false) };
    let c = |l: &'static str, p: &str, ch: Vec<String>| -> Field { (l, format!("/{kind}{p}"), ch, false) };
    let names = |a: &[&str]| a.iter().map(|x| x.to_string()).collect::<Vec<_>>();
    match kind {
        "Line" => vec![
            f("始点 X", "/start/x"),
            f("始点 Y", "/start/y"),
            f("終点 X", "/end/x"),
            f("終点 Y", "/end/y"),
        ],
        "Circle" => vec![f("中心 X", "/center/x"), f("中心 Y", "/center/y"), f("半径", "/radius")],
        "Arc" => vec![
            f("中心 X", "/center/x"),
            f("中心 Y", "/center/y"),
            f("半径", "/radius"),
            f("開始角(度)", "/start_angle@deg"),
            f("終了角(度)", "/end_angle@deg"),
        ],
        "Ellipse" => vec![
            f("中心 X", "/center/x"),
            f("中心 Y", "/center/y"),
            f("短軸比", "/minor_axis_ratio"),
        ],
        "LwPolyline" => vec![c("閉じている", "/is_closed", yesno())],
        "Text" => vec![
            f("内容", "/value"),
            f("高さ", "/height"),
            f("回転(度)", "/rotation@deg"),
            f("幅係数", "/width_factor"),
            f("傾き(度)", "/oblique_angle@deg"),
            c("水平揃え", "/horizontal_alignment", names(&H_ALIGN)),
            c("垂直揃え", "/vertical_alignment", names(&V_ALIGN)),
            c("文字スタイル", "/style", styles.to_vec()),
            ("鏡像(左右反転)", "text:mirror".into(), yesno(), false),
            ("上下逆さ", "text:upside".into(), yesno(), false),
            f("挿入点 X", "/insertion_point/x"),
            f("挿入点 Y", "/insertion_point/y"),
        ],
        "MText" => vec![
            ("内容", "/MText/value".into(), vec![], true),
            f("高さ", "/height"),
            f("回転(度)", "/rotation@deg"),
            f("折り返し幅", "/rectangle_width"),
            f("行間の係数", "/line_spacing_factor"),
            c("アタッチ点", "/attachment_point", names(&ATTACH)),
            c("文字スタイル", "/style", styles.to_vec()),
            f("挿入点 X", "/insertion_point/x"),
            f("挿入点 Y", "/insertion_point/y"),
        ],
        "Insert" => vec![
            f("ブロック名", "/block_name"),
            f("挿入点 X", "/insert_point/x"),
            f("挿入点 Y", "/insert_point/y"),
            f("回転(度)", "/rotation@deg"),
            f("列数", "/column_count"),
            f("行数", "/row_count"),
        ],
        "Hatch" => vec![
            f("パターン", "/pattern/name"),
            f("角度(度)", "/pattern_angle@deg"),
            f("尺度", "/pattern_scale"),
        ],
        "Point" => vec![f("位置 X", "/location/x"), f("位置 Y", "/location/y")],
        _ => vec![],
    }
}

/// 文字スタイルの名前
pub fn style_names(doc: &Document, cad: u64) -> Vec<String> {
    styles(doc, cad).into_iter().map(|s| s.0).collect()
}

/// 文字スタイル `(名前, フォント, 高さ, 幅係数, 傾き(度))`
pub fn styles(doc: &Document, cad: u64) -> Vec<(String, String, f64, f64, f64)> {
    let Some(d) = doc.get::<CadDoc>(ElementId(cad)) else {
        return vec![];
    };
    let Ok(v) = serde_json::from_str::<Value>(&d.base) else {
        return vec![];
    };
    let Some(Value::Object(m)) = v.pointer("/text_styles/entries") else {
        return vec![];
    };
    let mut out: Vec<_> = m
        .values()
        .filter_map(|e| {
            let font = e["true_type_font"]
                .as_str()
                .filter(|f| !f.is_empty())
                .or(e["font_file"].as_str())
                .unwrap_or("");
            Some((
                e["name"].as_str()?.to_string(),
                font.to_string(),
                e["height"].as_f64().unwrap_or(0.0),
                e["width_factor"].as_f64().unwrap_or(1.0),
                e["oblique_angle"].as_f64().unwrap_or(0.0).to_degrees(),
            ))
        })
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

/// 要素の種類(`CadEntity`・`CadDoc`・`CadPlane`)に応じた値の一覧。選択がそろっていなければ空
pub fn props(doc: &Document, ids: &[ElementId]) -> Vec<Prop> {
    let Some(first) = ids.first() else { return vec![] };
    if doc.get::<CadEntity>(*first).is_some() {
        let es: Vec<(ElementId, &CadEntity)> = ids
            .iter()
            .filter_map(|i| Some((*i, doc.get::<CadEntity>(*i)?)))
            .collect();
        return if es.len() == ids.len() {
            entity_props(doc, &es)
        } else {
            vec![]
        };
    }
    if let Some(d) = doc.get::<CadDoc>(*first) {
        return doc_props(doc, *first, d);
    }
    if let Some(p) = doc.get::<CadPlane>(*first) {
        return plane_props(doc, *first, p);
    }
    vec![]
}

fn entity_props(doc: &Document, es: &[(ElementId, &CadEntity)]) -> Vec<Prop> {
    const G: &str = "CAD 図形";
    let ids = es.iter().map(|(i, _)| i.0.to_string()).collect::<Vec<_>>().join(",");
    let did = es[0].1.doc;
    let edit = |key: &str| Edit {
        command: "io.cad.entity",
        args: json!({"ids": ids, "key": key}),
        arg: "value",
    };
    let c = |f: &dyn Fn(&CadEntity) -> String| common(es.iter().map(|(_, e)| f(e)));
    let prop = |label: &str, value: Option<String>, choices: Vec<String>, key: &str| Prop {
        group: G,
        label: label.into(),
        value,
        choices,
        edit: Some(edit(key)),
        multiline: false,
    };
    let layers: Vec<String> = cadent::layers(doc, did).into_iter().map(|(_, l)| l.name).collect();
    let mut lts = vec!["ByLayer".to_string(), "ByBlock".to_string()];
    lts.extend(cadent::linetypes(doc, did).into_iter().map(|(_, l)| l.name));
    let mut colors: Vec<String> = [
        "ByLayer", "ByBlock", "1", "2", "3", "4", "5", "6", "7", "8", "9", "30", "250",
    ]
    .map(String::from)
    .to_vec();
    if let Some(v) = c(&|e| e.color.clone()).filter(|v| !colors.contains(v)) {
        colors.push(v);
    }
    let mut out = vec![
        ro(G, "種類", c(&|e| e.kind.clone()).unwrap_or_else(|| "複数".into())),
        ro(G, "ハンドル", c(&|e| format!("{:X}", e.handle)).unwrap_or_default()),
        prop("レイヤ", c(&|e| e.layer.clone()), layers, "layer"),
        prop("色", c(&|e| e.color.clone()), colors, "color"),
        prop(
            "線種",
            c(&|e| {
                if e.linetype.is_empty() {
                    "ByLayer".into()
                } else {
                    e.linetype.clone()
                }
            }),
            lts,
            "linetype",
        ),
        prop(
            "線の太さ",
            c(&|e| cadent::lw_name(e.lineweight)),
            cadent::LINEWEIGHTS.iter().map(|v| cadent::lw_name(*v)).collect(),
            "lineweight",
        ),
        prop("線種尺度", c(&|e| num(e.ltscale)), vec![], "ltscale"),
        prop(
            "表示",
            c(&|e| if e.visible { "表示".into() } else { "非表示".into() }),
            vec!["表示".into(), "非表示".into()],
            "visible",
        ),
    ];
    // 種類がそろっているときだけ、図形ごとの値
    let Some(kind) = c(&|e| e.kind.clone()) else { return out };
    let g = "図形の値";
    let styles = style_names(doc, did);
    for (label, ptr, mut choices, multiline) in editable(&kind, &styles) {
        let bool_field = es[0]
            .1
            .data
            .pointer(ptr.trim_end_matches("@deg"))
            .is_some_and(Value::is_boolean);
        if bool_field && choices.is_empty() {
            choices = yesno();
        }
        let flag = |e: &CadEntity, bit: i64| {
            let on = e
                .data
                .pointer("/Text/generation_flags")
                .and_then(Value::as_i64)
                .unwrap_or(0)
                & bit
                != 0;
            (if on { "はい" } else { "いいえ" }).to_string()
        };
        let value = match ptr.as_str() {
            "text:mirror" => c(&|e| flag(e, 2)),
            "text:upside" => c(&|e| flag(e, 4)),
            _ => c(&|e| read(e, &ptr)),
        };
        out.push(Prop {
            group: g,
            label: label.into(),
            value,
            choices,
            edit: Some(edit(&ptr)),
            multiline,
        });
    }
    if es.len() == 1 {
        let e = es[0].1;
        if let Some(t) = cadent::entity(e) {
            out.extend(derived(&kind, e, &t));
        }
    }
    out
}

/// 値から計算する読み取り専用の値(長さ・面積など)
fn derived(kind: &str, e: &CadEntity, t: &acadrust::entities::EntityType) -> Vec<Prop> {
    use acadrust::entities::EntityType as T;
    let g = "計算値";
    let polys = cadplot::flatten(t);
    let len = cadplot::length(&polys);
    let mut v = vec![];
    match t {
        T::Line(l) => {
            v.push(ro(g, "長さ", num(len)));
            v.push(ro(
                g,
                "角度(度)",
                num((l.end.y - l.start.y).atan2(l.end.x - l.start.x).to_degrees()),
            ));
        }
        T::Circle(c) => {
            v.push(ro(g, "直径", num(c.radius * 2.0)));
            v.push(ro(g, "円周", num(c.radius * std::f64::consts::TAU)));
            v.push(ro(g, "面積", num(std::f64::consts::PI * c.radius * c.radius)));
        }
        T::Arc(a) => {
            let mut sw = a.end_angle - a.start_angle;
            while sw <= 0.0 {
                sw += std::f64::consts::TAU;
            }
            v.push(ro(g, "弧長", num(a.radius * sw)));
            v.push(ro(g, "中心角(度)", num(sw.to_degrees())));
        }
        T::Ellipse(el) => v.push(ro(g, "長軸長", num(el.major_axis.x.hypot(el.major_axis.y) * 2.0))),
        T::LwPolyline(_) | T::Polyline2D(_) | T::Polyline3D(_) | T::Polyline(_) => {
            let p = polys.first();
            v.push(ro(g, "頂点数", p.map_or(0, |p| p.pts.len()).to_string()));
            v.push(ro(g, "長さ", num(len)));
            if let Some(p) = p.filter(|p| p.closed) {
                v.push(ro(g, "面積", num(cadplot::area(&p.pts))));
            }
        }
        T::Spline(s) => {
            v.push(ro(g, "次数", s.degree.to_string()));
            v.push(ro(g, "制御点数", s.control_points.len().to_string()));
            v.push(ro(g, "長さ", num(len)));
        }
        T::Hatch(h) => {
            v.push(ro(g, "塗り", (if h.is_solid { "ソリッド" } else { "パターン" }).into()));
            v.push(ro(g, "境界数", h.paths.len().to_string()));
            v.push(ro(g, "パターン線数", h.pattern.lines.len().to_string()));
        }
        T::Dimension(d) => {
            let b = d.base();
            v.push(ro(g, "測定値", num(b.actual_measurement)));
            v.push(ro(
                g,
                "文字",
                b.user_text
                    .clone()
                    .filter(|t| !t.is_empty())
                    .unwrap_or_else(|| b.text.clone()),
            ));
            v.push(ro(g, "寸法スタイル", b.style_name.clone()));
            v.push(ro(g, "ブロック", b.block_name.clone()));
        }
        T::Insert(i) => {
            v.push(ro(g, "X 倍率", num(i.x_scale())));
            v.push(ro(g, "Y 倍率", num(i.y_scale())));
            v.push(ro(g, "属性数", i.attributes.len().to_string()));
        }
        T::Leader(l) => v.push(ro(g, "頂点数", l.vertices.len().to_string())),
        T::MultiLeader(m) => v.push(ro(g, "内容", m.context.text_string.clone())),
        T::Solid(_) | T::Face3D(_) => {
            if let Some(p) = polys.first() {
                v.push(ro(g, "面積", num(cadplot::area(&p.pts))));
            }
        }
        _ => {}
    }
    if !cadplot::drawn(kind) {
        v.push(ro(g, "平面図", "描かない(要素と書き戻しは対応)".into()));
    }
    let _ = e;
    v
}

fn doc_props(doc: &Document, id: ElementId, d: &CadDoc) -> Vec<Prop> {
    const G: &str = "CAD 文書";
    let edit = |arg: &'static str| Edit {
        command: "io.cad.plane",
        args: json!({"doc": id.0}),
        arg,
    };
    let mut v = vec![
        ro(G, "ファイル", d.file.clone()),
        ro(G, "版", d.version.clone()),
        Prop {
            multiline: false,
            group: G,
            label: "図面の単位".into(),
            value: Some(d.unit.clone()),
            choices: ["mm", "m", "cm", "ft", "in", "km", "yd"].map(String::from).to_vec(),
            edit: Some(edit("unit")),
        },
        ro(G, "LTSCALE", num(d.ltscale)),
        ro(G, "図形数", cadent::entities(doc, id.0).len().to_string()),
        ro(G, "レイヤ数", cadent::layers(doc, id.0).len().to_string()),
        Prop {
            multiline: false,
            group: G,
            label: "平面図に重ねる".into(),
            value: Some((if d.plan { "はい" } else { "いいえ" }).into()),
            choices: vec![],
            edit: None,
        },
    ];
    for (name, font, h, wf, ob) in styles(doc, id.0) {
        let st = |label: &str, value: String, arg: &'static str| Prop {
            group: "文字スタイル",
            label: format!("{name} {label}"),
            value: Some(value),
            choices: vec![],
            edit: Some(Edit {
                command: "io.cad.style",
                args: json!({"doc": id.0, "name": name}),
                arg,
            }),
            multiline: false,
        };
        v.push(st("フォント", font.clone(), "font"));
        v.push(st("高さ(0 は図形ごと)", num(h), "height"));
        v.push(st("幅係数", num(wf), "width_factor"));
        v.push(st("傾き(度)", num(ob), "oblique"));
    }
    v
}

fn plane_props(doc: &Document, id: ElementId, p: &CadPlane) -> Vec<Prop> {
    const G: &str = "CAD 平面";
    let ed = |arg: &'static str| {
        Some(Edit {
            command: "io.cad.plane",
            args: json!({"doc": p.doc, "op": "set"}),
            arg,
        })
    };
    let t = |label: &str, v: String, arg: &'static str| Prop {
        group: G,
        label: label.into(),
        value: Some(v),
        choices: vec![],
        edit: ed(arg),
        multiline: false,
    };
    let (o, u, v) = cadplane::basis(doc, p);
    let lv = cadplane::levels(doc);
    let cur = lv
        .iter()
        .find(|(i, ..)| i.0 == p.level)
        .map_or("なし".to_string(), |l| l.1.clone());
    let mut choices = vec!["なし".to_string()];
    choices.extend(lv.iter().map(|l| l.1.clone()));
    let vec3 = |a: [f64; 3]| format!("{},{},{}", num(a[0]), num(a[1]), num(a[2]));
    let _ = id;
    vec![
        ro(G, "名前", p.name.clone()),
        t("原点 x,y,z(m)", vec3(o), "origin"),
        ro(G, "x 方向", vec3(u)),
        ro(G, "y 方向", vec3(v)),
        ro(G, "法線", vec3(p.normal)),
        Prop {
            multiline: false,
            group: G,
            label: "基準レベル".into(),
            value: Some(cur),
            choices,
            edit: Some(Edit {
                command: "io.cad.plane",
                args: json!({"doc": p.doc, "op": "horizontal", "z": p.dz}),
                arg: "level",
            }),
        },
        t("回転(度)", num(p.rotation), "rotation"),
        t("倍率", num(p.scale), "scale"),
        t("図面の基準点 X", num(p.cad_origin[0]), "cad_x"),
        t("図面の基準点 Y", num(p.cad_origin[1]), "cad_y"),
        Prop {
            multiline: false,
            group: G,
            label: "3D に表示".into(),
            value: Some((if p.visible { "はい" } else { "いいえ" }).into()),
            choices: vec!["はい".into(), "いいえ".into()],
            edit: ed("visible"),
        },
    ]
}
