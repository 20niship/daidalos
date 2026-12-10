//! CAD 図形を 3D ビューの「適当な平面」の上に重ねる。平面は水平(レベル + 高さ)・壁の面・3 点で決め、`.dai` に保存する。

use daidalos_command::{CommandError, Exec};
use daidalos_core::bevy_ecs;
use daidalos_core::bevy_ecs::component::Component;
use daidalos_core::components::{Elevation, Kind, Name};
use daidalos_core::{Document, ElementId};
use daidalos_view::Shape;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::cadent::{self, CadDoc};

pub const CAT_PLANE: &str = "CAD 平面";

#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CadPlane {
    /// `CadDoc` の要素番号
    pub doc: u64,
    pub name: String,
    /// 平面の原点(m)。`level` があれば高さはレベルの標高 + `dz`
    pub origin: [f64; 3],
    pub x_axis: [f64; 3],
    pub normal: [f64; 3],
    /// 平面の中での回転(度)
    pub rotation: f64,
    /// 平面の中での倍率
    pub scale: f64,
    /// 平面の原点に合わせる図面の点(図面の単位)
    pub cad_origin: [f64; 2],
    /// 基準にするレベル要素(0 = なし)
    pub level: u64,
    pub dz: f64,
    pub visible: bool,
}

pub fn register(doc: &mut Document) {
    if doc.component_info("CadPlane").is_none() {
        doc.register::<CadPlane>(daidalos_core::ComponentInfo::new("CadPlane", crate::PLUGIN))
            .expect("重複は上で除いた");
    }
}

pub fn planes(doc: &Document) -> Vec<(ElementId, CadPlane)> {
    let mut v: Vec<_> = doc
        .query::<(&ElementId, &CadPlane)>()
        .iter()
        .map(|(i, p)| (*i, p.clone()))
        .collect();
    v.sort_by_key(|x| x.0);
    v
}

pub fn levels(doc: &Document) -> Vec<(ElementId, String, f64)> {
    let mut v: Vec<_> = doc
        .query::<(&ElementId, &Kind, &Name, &Elevation)>()
        .iter()
        .filter(|(_, k, ..)| **k == Kind::Level)
        .map(|(i, _, n, e)| (*i, n.0.clone(), e.0))
        .collect();
    v.sort_by(|a, b| a.2.total_cmp(&b.2));
    v
}

fn norm(v: [f64; 3]) -> [f64; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if l < 1e-12 {
        [0.0, 0.0, 1.0]
    } else {
        [v[0] / l, v[1] / l, v[2] / l]
    }
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// 平面の原点(レベルを反映)と、平面内の x・y 方向の単位ベクトル(回転を反映)
pub fn basis(doc: &Document, p: &CadPlane) -> ([f64; 3], [f64; 3], [f64; 3]) {
    let mut o = p.origin;
    if p.level != 0
        && let Some(e) = doc.get::<Elevation>(ElementId(p.level))
    {
        o[2] = e.0 + p.dz;
    }
    let n = norm(p.normal);
    // x 軸を法線に直交させる
    let d = p.x_axis[0] * n[0] + p.x_axis[1] * n[1] + p.x_axis[2] * n[2];
    let u0 = norm([p.x_axis[0] - n[0] * d, p.x_axis[1] - n[1] * d, p.x_axis[2] - n[2] * d]);
    let v0 = cross(n, u0);
    let (s, c) = p.rotation.to_radians().sin_cos();
    let u = [u0[0] * c + v0[0] * s, u0[1] * c + v0[1] * s, u0[2] * c + v0[2] * s];
    (o, u, cross(n, u))
}

/// 平面に置いた CAD 図形の 3D の線(色つき)。塗りは輪郭だけ。レイヤの表示・線種・色は平面図と同じ
pub fn lines3d(doc: &Document, scale: f64) -> Vec<daidalos_view::Line3> {
    geometry3d(doc, scale).0
}

/// 線と文字。文字は平面の x 方向・法線に沿って、上から読める向きに置く
pub fn geometry3d(doc: &Document, scale: f64) -> (Vec<daidalos_view::Line3>, Vec<daidalos_view::Text3>) {
    let ps: Vec<(ElementId, CadPlane)> = planes(doc).into_iter().filter(|(_, p)| p.visible).collect();
    if ps.is_empty() {
        return Default::default();
    }
    let docs: Vec<u64> = ps.iter().map(|(_, p)| p.doc).collect();
    let items = crate::cadplot::plane_items(doc, scale, &docs);
    let (mut out, mut texts) = (Vec::with_capacity(items.len()), Vec::new());
    for (_, p) in &ps {
        let Some(d) = doc.get::<CadDoc>(ElementId(p.doc)) else {
            continue;
        };
        let (o, u, v) = basis(doc, p);
        let k = p.scale;
        let co = [p.cad_origin[0] * d.unit_m, p.cad_origin[1] * d.unit_m];
        let dir = |x: f64, y: f64| [u[0] * x + v[0] * y, u[1] * x + v[1] * y, u[2] * x + v[2] * y];
        let map = |q: [f64; 2]| {
            let w = dir((q[0] - co[0]) * k, (q[1] - co[1]) * k);
            [o[0] + w[0], o[1] + w[1], o[2] + w[2]]
        };
        for (_, it) in items.iter().filter(|(i, _)| *i == p.doc) {
            match &it.shape {
                Shape::Line { a, b, .. } => out.push((map(*a), map(*b), it.color)),
                Shape::Fill { rings, .. } => {
                    for r in rings {
                        for i in 0..r.len() {
                            out.push((map(r[i]), map(r[(i + 1) % r.len()]), it.color));
                        }
                    }
                }
                Shape::Text {
                    at,
                    size,
                    text,
                    anchor,
                    rot,
                    tf,
                } => {
                    let (sn, cs) = rot.sin_cos();
                    texts.push(daidalos_view::Text3 {
                        at: map(*at),
                        u: dir(cs, sn),
                        v: dir(-sn, cs),
                        size: size * k,
                        text: text.clone(),
                        anchor: *anchor,
                        color: it.color,
                        tf: *tf,
                    });
                }
                Shape::Circle { .. } => {}
            }
        }
    }
    (out, texts)
}

fn fail<T>(m: impl Into<String>) -> Result<T, CommandError> {
    Err(CommandError::Failed(m.into()))
}

fn vec3(s: &str) -> Option<[f64; 3]> {
    let v: Vec<f64> = s
        .split([',', ' '])
        .filter(|t| !t.is_empty())
        .map(|t| t.parse().ok())
        .collect::<Option<_>>()?;
    (v.len() == 3).then(|| [v[0], v[1], v[2]])
}

/// 平面を作る・更新する(`io.cad.plane`)。`op` は set・horizontal・element・three_points・remove
pub fn command(cx: &mut Exec<'_>) -> Result<Value, CommandError> {
    let a = cx.args().clone();
    apply(cx, &a)
}

fn apply(cx: &mut Exec<'_>, args: &Value) -> Result<Value, CommandError> {
    let s = |k: &str| {
        args.get(k)
            .and_then(Value::as_str)
            .filter(|v| !v.is_empty())
            .map(String::from)
    };
    let n = |k: &str| args.get(k).and_then(Value::as_f64);
    let docs = cadent::docs(cx.doc());
    let did = match n("doc") {
        Some(i) => docs.iter().find(|(e, _)| e.0 == i as u64),
        None => docs.last(),
    }
    .map(|(e, _)| *e)
    .ok_or_else(|| CommandError::Failed("CAD 文書がありません".into()))?;
    let old = planes(cx.doc()).into_iter().find(|(_, p)| p.doc == did.0);
    let op = s("op").unwrap_or_else(|| "set".into());
    if op == "remove" {
        let Some((id, _)) = old else {
            return fail("この CAD 文書に平面はありません");
        };
        cx.despawn(id)?;
        return Ok(json!({"message": "平面を外しました"}));
    }
    if s("unit").is_some() || args.get("plan").is_some() {
        let mut d = cx
            .doc()
            .get::<CadDoc>(did)
            .cloned()
            .ok_or_else(|| CommandError::Failed("CAD 文書がありません".into()))?;
        if let Some(u) = s("unit") {
            d.unit_m = cadent::unit_m(&u).ok_or_else(|| CommandError::Failed(format!("単位 {u} は使えません")))?;
            d.unit = u;
        }
        if let Some(b) = args.get("plan").and_then(Value::as_bool) {
            d.plan = b;
        }
        cx.set(did, d)?;
        if op == "set" && old.is_none() {
            return Ok(json!({"message": "CAD 文書の設定を変更しました"}));
        }
    }
    let name = cx.doc().get::<Name>(did).map_or("CAD".into(), |n| n.0.clone());
    let mut p = old.as_ref().map(|(_, p)| p.clone()).unwrap_or(CadPlane {
        doc: did.0,
        name: format!("平面 {name}"),
        origin: [0.0; 3],
        x_axis: [1.0, 0.0, 0.0],
        normal: [0.0, 0.0, 1.0],
        rotation: 0.0,
        scale: 1.0,
        cad_origin: [0.0; 2],
        level: 0,
        dz: 0.0,
        visible: true,
    });
    match op.as_str() {
        "horizontal" => {
            p.x_axis = [1.0, 0.0, 0.0];
            p.normal = [0.0, 0.0, 1.0];
            let z = n("z").unwrap_or(0.0);
            match s("level").filter(|l| l != "なし") {
                Some(l) => {
                    let Some((id, ..)) = levels(cx.doc()).into_iter().find(|(_, nm, _)| *nm == l) else {
                        return fail(format!("レベル {l} はありません"));
                    };
                    p.level = id.0;
                    p.dz = z;
                }
                None => {
                    p.level = 0;
                    p.dz = 0.0;
                    p.origin[2] = z;
                }
            }
        }
        "element" => {
            let Some(i) = n("id") else {
                return fail("id に壁の要素番号を指定してください");
            };
            let id = ElementId(i as u64);
            let Some(w) = cx.doc().get_value(id, "Wall").ok().flatten() else {
                return fail("壁(Wall)の要素を指定してください(3 点指定は op=three_points)");
            };
            let pt = |k: &str| -> Option<[f64; 2]> {
                let a = w.get(k)?.as_array()?;
                Some([a.first()?.as_f64()?, a.get(1)?.as_f64()?])
            };
            let (Some(a), Some(b)) = (pt("start"), pt("end")) else {
                return fail("壁の位置が読めません");
            };
            let z = cx
                .doc()
                .get::<daidalos_core::components::Level>(id)
                .and_then(|l| cx.doc().get::<Elevation>(l.0))
                .map_or(0.0, |e| e.0);
            let d = [b[0] - a[0], b[1] - a[1]];
            p.origin = [a[0], a[1], z];
            p.x_axis = norm([d[0], d[1], 0.0]);
            p.normal = norm([-d[1], d[0], 0.0]);
            p.level = 0;
            p.dz = 0.0;
        }
        "three_points" => {
            let pts: Vec<[f64; 3]> = s("points").unwrap_or_default().split(';').filter_map(vec3).collect();
            if pts.len() != 3 {
                return fail("points は \"x,y,z;x,y,z;x,y,z\"(原点・x 方向の点・平面上の点)です");
            }
            let a = [pts[1][0] - pts[0][0], pts[1][1] - pts[0][1], pts[1][2] - pts[0][2]];
            let b = [pts[2][0] - pts[0][0], pts[2][1] - pts[0][1], pts[2][2] - pts[0][2]];
            let nn = cross(a, b);
            if nn.iter().all(|v| v.abs() < 1e-12) {
                return fail("3 点が一直線上にあります");
            }
            p.origin = pts[0];
            p.x_axis = norm(a);
            p.normal = norm(nn);
            p.level = 0;
            p.dz = 0.0;
        }
        "set" => {}
        _ => return fail("op は set / horizontal / element / three_points / remove です"),
    }
    if let Some(v) = s("origin").and_then(|t| vec3(&t)) {
        p.origin = v;
    }
    if let Some(v) = n("rotation") {
        p.rotation = v;
    }
    if let Some(v) = n("scale") {
        if v <= 0.0 {
            return fail("scale は正の数です");
        }
        p.scale = v;
    }
    if let Some(v) = n("cad_x") {
        p.cad_origin[0] = v;
    }
    if let Some(v) = n("cad_y") {
        p.cad_origin[1] = v;
    }
    if let Some(v) = args.get("visible").and_then(Value::as_bool) {
        p.visible = v;
    }
    let id = match old {
        Some((id, _)) => id,
        None => cx.create(None, &p.name, CAT_PLANE, None)?,
    };
    let msg = format!(
        "平面 {} を設定(原点 {:?}・法線 {:?})",
        p.name,
        p.origin.map(|v| (v * 1000.0).round() / 1000.0),
        p.normal.map(|v| (v * 1000.0).round() / 1000.0)
    );
    cx.set(id, p)?;
    Ok(json!({"message": msg, "plane": id.0}))
}

/// 取り込み時の「3D の平面に置く」。水平・原点・標高 `z`
pub fn place_new(cx: &mut Exec<'_>, did: ElementId, z: f64, level: Option<&str>) -> Result<(), CommandError> {
    let mut args = json!({"op": "horizontal", "doc": did.0, "z": z});
    if let Some(l) = level {
        args["level"] = l.into();
    }
    apply(cx, &args).map(|_| ())
}
