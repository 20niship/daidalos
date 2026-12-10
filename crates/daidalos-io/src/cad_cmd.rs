//! CAD 図形のコマンド(`io.cad.*`)。要素の変更は Undo で 1 回に戻る。

use std::path::Path;

use acadrust::types::{DxfVersion, Vector3};
use daidalos_command::{CommandError, Exec};
use daidalos_core::ElementId;
use serde_json::{Value, json};

use crate::cadent::{self, CadDoc, CadEntity, CadLayer};

type R = Result<Value, CommandError>;

fn fail<T>(m: impl Into<String>) -> Result<T, CommandError> {
    Err(CommandError::Failed(m.into()))
}

fn s(cx: &Exec, k: &str) -> Option<String> {
    cx.args()
        .get(k)
        .and_then(Value::as_str)
        .filter(|v| !v.is_empty())
        .map(String::from)
}

fn n(cx: &Exec, k: &str) -> Option<f64> {
    cx.args().get(k).and_then(Value::as_f64)
}

fn b(cx: &Exec, k: &str) -> Option<bool> {
    cx.args().get(k).and_then(Value::as_bool)
}

/// 対象の CAD 文書。`doc` を省くと最後に読み込んだもの
fn cad_doc(cx: &Exec) -> Result<(ElementId, CadDoc), CommandError> {
    let all = cadent::docs(cx.doc());
    match n(cx, "doc") {
        Some(i) => all.into_iter().find(|(e, _)| e.0 == i as u64),
        None => all.into_iter().last(),
    }
    .map_or_else(|| fail("CAD 文書がありません(io.cad.open で開く)"), Ok)
}

/// `ids`("3,5,8")の図形要素
fn targets(cx: &Exec) -> Result<Vec<(ElementId, CadEntity)>, CommandError> {
    let ids = s(cx, "ids").unwrap_or_default();
    let v: Vec<(ElementId, CadEntity)> = ids
        .split(',')
        .filter_map(|t| t.trim().parse::<u64>().ok())
        .filter_map(|i| {
            let id = ElementId(i);
            Some((id, cx.doc().get::<CadEntity>(id)?.clone()))
        })
        .collect();
    if v.is_empty() {
        return fail("ids に CAD 図形の要素番号を指定してください(例 \"12,13\")");
    }
    Ok(v)
}

fn version_of(s: &str) -> Option<DxfVersion> {
    Some(match s {
        "R12" => DxfVersion::AC1009,
        "2000" => DxfVersion::AC1015,
        "2004" => DxfVersion::AC1018,
        "2007" => DxfVersion::AC1021,
        "2010" => DxfVersion::AC1024,
        "2013" => DxfVersion::AC1027,
        "2018" => DxfVersion::AC1032,
        _ => return None,
    })
}

pub fn read_file(path: &Path) -> Result<acadrust::CadDocument, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("dxf") => crate::cad::read_dxf(bytes),
        Some("dwg") => crate::cad::read_dwg(bytes),
        _ => Err("拡張子は .dxf か .dwg にしてください".into()),
    }
}

fn open(cx: &mut Exec) -> R {
    let Some(p) = s(cx, "path") else {
        return fail("path に開く DXF・DWG を指定してください");
    };
    let cad = read_file(Path::new(&p)).map_err(CommandError::Failed)?;
    let mut imp =
        cadent::import(cad, &p, &s(cx, "unit").unwrap_or_else(|| "auto".into())).map_err(CommandError::Failed)?;
    let place = s(cx, "place").unwrap_or_else(|| "plan".into());
    imp.doc.plan = place != "plane";
    let rep = cadent::spawn(cx, imp)?;
    if place != "plan" {
        let lv = s(cx, "level");
        crate::cadplane::place_new(cx, ElementId(rep.doc), n(cx, "z").unwrap_or(0.0), lv.as_deref())?;
    }
    Ok(json!({"message": rep.message(), "doc": rep.doc, "entities": rep.entities, "layers": rep.layers}))
}

fn save(cx: &mut Exec) -> R {
    let Some(p) = s(cx, "path") else {
        return fail("path に書き出す DXF・DWG を指定してください");
    };
    let (id, _) = cad_doc(cx)?;
    let mut cad = cadent::export(cx.doc(), id).map_err(CommandError::Failed)?;
    if let Some(v) = s(cx, "version").filter(|v| v != "keep") {
        cad.version = version_of(&v).ok_or_else(|| CommandError::Failed(format!("版 {v} は使えません")))?;
    }
    cadent::write_file(&cad, Path::new(&p)).map_err(CommandError::Failed)?;
    Ok(
        json!({"message": format!("{p} に書き出しました({:?}・図形 {})", cad.version, cad.model_space_entities().count())}),
    )
}

fn tri(cx: &Exec, k: &str, cur: bool) -> bool {
    match s(cx, k).as_deref() {
        Some("on") => true,
        Some("off") => false,
        Some("toggle") => !cur,
        _ => cur,
    }
}

fn layer(cx: &mut Exec) -> R {
    let (did, _) = cad_doc(cx)?;
    let op = s(cx, "op").unwrap_or_else(|| "set".into());
    let ls = cadent::layers(cx.doc(), did.0);
    let find = |name: &str| ls.iter().find(|(_, l)| l.name.eq_ignore_ascii_case(name)).cloned();
    match op.as_str() {
        "all_on" | "all_off" => {
            for (id, mut l) in ls.clone() {
                l.on = op == "all_on";
                if l.on {
                    l.frozen = false;
                }
                cx.set(id, l)?;
            }
            return Ok(json!({"message": if op == "all_on" { "全レイヤを表示" } else { "全レイヤを非表示" }}));
        }
        "only" => {
            let keep: Vec<String> = s(cx, "name")
                .unwrap_or_default()
                .split(',')
                .map(|t| t.trim().to_lowercase())
                .collect();
            for (id, mut l) in ls.clone() {
                l.on = keep.contains(&l.name.to_lowercase());
                cx.set(id, l)?;
            }
            return Ok(json!({"message": format!("{} レイヤだけ表示", keep.len())}));
        }
        _ => {}
    }
    let Some(name) = s(cx, "name") else {
        return fail("name にレイヤ名を指定してください");
    };
    if op == "add" {
        if find(&name).is_some() {
            return fail(format!("レイヤ {name} はすでにあります"));
        }
        let l = CadLayer {
            doc: did.0,
            name: name.clone(),
            orig: String::new(),
            color: s(cx, "color").unwrap_or_else(|| "7".into()),
            linetype: s(cx, "linetype").unwrap_or_else(|| "Continuous".into()),
            lineweight: s(cx, "lineweight").and_then(|v| cadent::parse_lw(&v)).unwrap_or(-3),
            on: true,
            frozen: false,
            locked: false,
            plot: true,
            description: s(cx, "description").unwrap_or_default(),
        };
        if cadent::parse_color(&l.color).is_none() {
            return fail("color は 1〜255(ACI)か #rrggbb です");
        }
        let e = cx.create(None, &name, cadent::CAT_LAYER, None)?;
        cx.set(e, l)?;
        return Ok(json!({"message": format!("レイヤ {name} を追加")}));
    }
    let Some((id, mut l)) = find(&name) else {
        return fail(format!("レイヤ {name} はありません"));
    };
    if op == "delete" {
        if l.name == "0" {
            return fail("レイヤ 0 は削除できません");
        }
        let used = cadent::entities(cx.doc(), did.0)
            .iter()
            .filter(|(_, e)| e.layer.eq_ignore_ascii_case(&l.name))
            .count();
        if used > 0 {
            return fail(format!(
                "レイヤ {} は図形 {used} 個が使っています(先に図形のレイヤを変えてください)",
                l.name
            ));
        }
        cx.despawn(id)?;
        return Ok(json!({"message": format!("レイヤ {} を削除", l.name)}));
    }
    if op != "set" && op != "rename" {
        return fail("op は add / set / rename / delete / all_on / all_off / only です");
    }
    let old = l.name.clone();
    if op == "rename" {
        let Some(nn) = s(cx, "new_name") else {
            return fail("new_name に新しい名前を指定してください");
        };
        if old == "0" {
            return fail("レイヤ 0 は名前を変えられません");
        }
        if find(&nn).is_some_and(|(i, _)| i != id) {
            return fail(format!("レイヤ {nn} はすでにあります"));
        }
        l.name = nn.clone();
        for (eid, mut e) in cadent::entities(cx.doc(), did.0) {
            if e.layer.eq_ignore_ascii_case(&old) {
                e.layer = nn.clone();
                cx.set(eid, e)?;
            }
        }
    }
    if let Some(c) = s(cx, "color") {
        if cadent::parse_color(&c).is_none() {
            return fail("color は 1〜255(ACI)か #rrggbb です");
        }
        l.color = c;
    }
    if let Some(t) = s(cx, "linetype") {
        if !cadent::linetypes(cx.doc(), did.0)
            .iter()
            .any(|(_, x)| x.name.eq_ignore_ascii_case(&t))
        {
            return fail(format!("線種 {t} はありません"));
        }
        l.linetype = t;
    }
    if let Some(w) = s(cx, "lineweight") {
        l.lineweight = cadent::parse_lw(&w)
            .ok_or_else(|| CommandError::Failed("lineweight は 0.25 のような mm か 25(1/100 mm)です".into()))?;
    }
    if let Some(d) = s(cx, "description") {
        l.description = d;
    }
    l.on = b(cx, "on").unwrap_or_else(|| tri(cx, "show", l.on));
    l.frozen = b(cx, "frozen").unwrap_or(l.frozen);
    l.locked = b(cx, "locked").unwrap_or(l.locked);
    l.plot = b(cx, "plot").unwrap_or(l.plot);
    let msg = format!("レイヤ {} を更新", l.name);
    cx.set(id, l)?;
    Ok(json!({"message": msg}))
}

/// "/Circle/radius@deg" の形のキーで、図形の JSON の値を書き換える
fn set_data(e: &mut CadEntity, key: &str, raw: &str) -> Result<(), String> {
    let (ptr, deg) = key.strip_suffix("@deg").map_or((key, false), |k| (k, true));
    let slot = e
        .data
        .pointer_mut(ptr)
        .ok_or_else(|| format!("{} に {ptr} はありません", e.kind))?;
    *slot = match slot {
        Value::Number(_) => {
            let v: f64 = raw.trim().parse().map_err(|_| format!("{raw} は数値ではありません"))?;
            json!(if deg { v.to_radians() } else { v })
        }
        Value::Bool(_) => json!(matches!(raw.trim(), "true" | "1" | "on" | "はい")),
        Value::String(_) if ptr.ends_with("/MText/value") => json!(raw.replace("\r\n", "\n").replace('\n', "\\P")),
        Value::String(_) => json!(raw),
        _ => return Err(format!("{ptr} は編集できません")),
    };
    Ok(())
}

fn entity(cx: &mut Exec) -> R {
    let (did, _) = cad_doc(cx).or_else(|_| fail("CAD 文書がありません"))?;
    let ts = targets(cx)?;
    let Some(key) = s(cx, "key") else {
        return fail(
            "key に編集する欄を指定してください(layer・color・linetype・lineweight・ltscale・visible か /Circle/radius のような位置)",
        );
    };
    let raw = s(cx, "value").unwrap_or_default();
    let layers = cadent::layers(cx.doc(), did.0);
    let lts = cadent::linetypes(cx.doc(), did.0);
    let ms = acadrust::Handle::NULL;
    let k = ts.len();
    for (id, mut e) in ts {
        match key.as_str() {
            "layer" => {
                let Some((_, l)) = layers.iter().find(|(_, l)| l.name.eq_ignore_ascii_case(&raw)) else {
                    return fail(format!("レイヤ {raw} はありません(io.cad.layer で追加)"));
                };
                e.layer = l.name.clone();
            }
            "color" => {
                if cadent::parse_color(&raw).is_none() {
                    return fail("color は ByLayer・ByBlock・1〜255(ACI)・#rrggbb です");
                }
                e.color = cadent::color_str(cadent::parse_color(&raw).unwrap_or_default());
            }
            "linetype" => {
                let t = if raw.eq_ignore_ascii_case("bylayer") {
                    String::new()
                } else {
                    raw.clone()
                };
                if !t.is_empty()
                    && !t.eq_ignore_ascii_case("byblock")
                    && !lts.iter().any(|(_, x)| x.name.eq_ignore_ascii_case(&t))
                {
                    return fail(format!("線種 {t} はありません"));
                }
                e.linetype = t;
            }
            "lineweight" => {
                e.lineweight = cadent::parse_lw(&raw)
                    .ok_or_else(|| CommandError::Failed("lineweight は ByLayer・0.25(mm)・25(1/100 mm)です".into()))?;
            }
            "ltscale" => {
                e.ltscale = raw
                    .trim()
                    .parse()
                    .ok()
                    .filter(|v: &f64| *v > 0.0)
                    .ok_or_else(|| CommandError::Failed("ltscale は正の数です".into()))?;
            }
            "visible" => e.visible = matches!(raw.trim(), "true" | "1" | "on" | "表示"),
            "text:mirror" | "text:upside" => {
                let bit = if key == "text:mirror" { 2 } else { 4 };
                let on = matches!(raw.trim(), "true" | "1" | "on" | "はい");
                let slot = e
                    .data
                    .pointer_mut("/Text/generation_flags")
                    .ok_or_else(|| CommandError::Failed("TEXT ではありません".into()))?;
                let cur = slot.as_i64().unwrap_or(0);
                *slot = json!(if on { cur | bit } else { cur & !bit });
            }
            k if k.starts_with('/') => {
                set_data(&mut e, k, &raw).map_err(CommandError::Failed)?;
                cadent::build(&e, ms).map_err(CommandError::Failed)?;
            }
            _ => return fail(format!("欄 {key} は編集できません")),
        }
        cx.set(id, e)?;
    }
    Ok(json!({"message": format!("{k} 図形の {key} を {raw} にしました")}))
}

fn translate(cx: &mut Exec) -> R {
    let ts = targets(cx)?;
    let v = Vector3::new(n(cx, "dx").unwrap_or(0.0), n(cx, "dy").unwrap_or(0.0), 0.0);
    let copy = b(cx, "copy").unwrap_or(false);
    let mut next = cx
        .doc()
        .query::<&CadEntity>()
        .iter()
        .map(|e| e.handle)
        .max()
        .unwrap_or(0)
        + 1;
    let mut made = Vec::new();
    let k = ts.len();
    for (id, ce) in ts {
        let Some(mut e) = cadent::entity(&ce) else {
            return fail(format!("{} は動かせません", ce.kind));
        };
        e.as_entity_mut().translate(v);
        let Some(mut n2) = cadent::split(ce.doc, &e) else {
            return fail(format!("{} は動かせません", ce.kind));
        };
        if copy {
            n2.handle = next;
            next += 1;
            let nid = cx.create(None, &format!("{} {:X}", n2.kind, n2.handle), "CAD 図形", None)?;
            cx.set(nid, n2)?;
            made.push(nid.0);
        } else {
            cx.set(id, n2)?;
        }
    }
    Ok(json!({"message": format!("{k} 図形を{}", if copy { "複写" } else { "移動" }), "select": made}))
}

/// 文字の図形を新しく作る(`io.cad.text`)。`x`・`y` は平面図の座標(m)、`height` は図面の単位
fn text(cx: &mut Exec) -> R {
    use acadrust::entities::{
        AttachmentPoint as Ap, EntityType, MText, Text, TextHorizontalAlignment as Ha, TextVerticalAlignment as Va,
    };
    let (did, d) = cad_doc(cx)?;
    let Some(value) = s(cx, "text") else {
        return fail("text に文字を指定してください");
    };
    let (x, y) = (
        n(cx, "x").unwrap_or(0.0) / d.unit_m,
        n(cx, "y").unwrap_or(0.0) / d.unit_m,
    );
    let h = n(cx, "height").filter(|h| *h > 0.0).unwrap_or(0.25 / d.unit_m);
    let rot = n(cx, "rotation").unwrap_or(0.0).to_radians();
    let layer = s(cx, "layer").unwrap_or_else(|| "0".into());
    let Some((_, l)) = cadent::layers(cx.doc(), did.0)
        .into_iter()
        .find(|(_, l)| l.name.eq_ignore_ascii_case(&layer))
    else {
        return fail(format!("レイヤ {layer} はありません"));
    };
    let color = cadent::parse_color(&s(cx, "color").unwrap_or_default())
        .ok_or_else(|| CommandError::Failed("color は ByLayer・1〜255・#rrggbb です".into()))?;
    let style = s(cx, "style").unwrap_or_else(|| "Standard".into());
    let (ha, va) = (
        s(cx, "halign").unwrap_or_else(|| "Left".into()),
        s(cx, "valign").unwrap_or_else(|| "Baseline".into()),
    );
    let width = n(cx, "width").unwrap_or(0.0).max(0.0);
    let multi = value.contains('\n') || value.contains("\\P") || width > 0.0;
    let pos = Vector3::new(x, y, 0.0);
    let handle = cx
        .doc()
        .query::<&CadEntity>()
        .iter()
        .map(|e| e.handle)
        .max()
        .unwrap_or(0)
        + 1;
    let mut e = if multi {
        let mut m = MText::with_value(value.replace("\r\n", "\n").replace('\n', "\\P"), pos).with_height(h);
        m.rotation = rot;
        m.rectangle_width = width;
        m.style = style;
        if let Some(sp) = n(cx, "line_spacing") {
            m.line_spacing_factor = sp;
        }
        let col = ["Left", "Center", "Right"].iter().position(|c| *c == ha).unwrap_or(0);
        let row = match va.as_str() {
            "Middle" => 1,
            "Bottom" => 2,
            _ => 0,
        };
        let all = [
            Ap::TopLeft,
            Ap::TopCenter,
            Ap::TopRight,
            Ap::MiddleLeft,
            Ap::MiddleCenter,
            Ap::MiddleRight,
            Ap::BottomLeft,
            Ap::BottomCenter,
            Ap::BottomRight,
        ];
        m.attachment_point = all[row * 3 + col];
        EntityType::MText(Box::new(m))
    } else {
        let mut t = Text::with_value(value, pos).with_height(h).with_rotation(rot);
        t.style = style;
        t.width_factor = n(cx, "width_factor").filter(|v| *v > 0.0).unwrap_or(1.0);
        t.oblique_angle = n(cx, "oblique").unwrap_or(0.0).to_radians();
        t.horizontal_alignment = match ha.as_str() {
            "Center" => Ha::Center,
            "Right" => Ha::Right,
            _ => Ha::Left,
        };
        t.vertical_alignment = match va.as_str() {
            "Bottom" => Va::Bottom,
            "Middle" => Va::Middle,
            "Top" => Va::Top,
            _ => Va::Baseline,
        };
        if t.horizontal_alignment != Ha::Left || t.vertical_alignment != Va::Baseline {
            t.alignment_point = Some(pos);
        }
        EntityType::Text(t)
    };
    let c = e.common_mut();
    c.layer = l.name.clone();
    c.color = color;
    c.handle = acadrust::Handle::new(handle);
    let Some(ce) = cadent::split(did.0, &e) else {
        return fail("文字を作れませんでした");
    };
    let id = cx.create(None, &format!("{} {:X}", ce.kind, ce.handle), "CAD 図形", None)?;
    cx.set(id, ce)?;
    Ok(
        json!({"message": format!("{}を置きました", if multi { "複数行の文字" } else { "文字" }), "id": id.0, "select": [id.0]}),
    )
}

/// 文字スタイルの値を書き換える(`io.cad.style`)
fn style(cx: &mut Exec) -> R {
    let (did, mut d) = cad_doc(cx)?;
    let Some(name) = s(cx, "name") else {
        return fail("name に文字スタイルの名前を指定してください");
    };
    let mut v: Value = serde_json::from_str(&d.base).map_err(|e| CommandError::Failed(e.to_string()))?;
    let Some(Value::Object(m)) = v.pointer_mut("/text_styles/entries") else {
        return fail("文字スタイルがありません");
    };
    let Some(e) = m
        .values_mut()
        .find(|e| e["name"].as_str().is_some_and(|x| x.eq_ignore_ascii_case(&name)))
    else {
        return fail(format!("文字スタイル {name} はありません"));
    };
    if let Some(f) = s(cx, "font") {
        e["true_type_font"] = json!(f);
    }
    if let Some(h) = n(cx, "height") {
        e["height"] = json!(h.max(0.0));
    }
    if let Some(w) = n(cx, "width_factor").filter(|w| *w > 0.0) {
        e["width_factor"] = json!(w);
    }
    if let Some(o) = n(cx, "oblique") {
        e["oblique_angle"] = json!(o.to_radians());
    }
    d.base = serde_json::to_string(&v).map_err(|e| CommandError::Failed(e.to_string()))?;
    cx.set(did, d)?;
    Ok(json!({"message": format!("文字スタイル {name} を更新")}))
}

pub fn call(command: &str, cx: &mut Exec<'_>) -> R {
    match command {
        "io.cad.text" => text(cx),
        "io.cad.style" => style(cx),
        "io.cad.open" => open(cx),
        "io.cad.save" => save(cx),
        "io.cad.layer" => layer(cx),
        "io.cad.entity" => entity(cx),
        "io.cad.move" => translate(cx),
        "io.cad.plane" => crate::cadplane::command(cx),
        c => Err(CommandError::NotImplemented(c.into())),
    }
}
