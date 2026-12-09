//! 文字・タグ・キーノート。平面の位置に置く注釈。タグは壁・建具・室の符号/名前に追従する。

use daidalos_core::bevy_ecs::component::Component;
use daidalos_core::components::Name;
use daidalos_core::{Document, ElementId, bevy_ecs};
use serde::{Deserialize, Serialize};

use crate::model::{OpeningDef, RoomDef, WallDef};

#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NoteDef {
    /// text(文字)・tag(要素のタグ)・keynote(キーノート)
    pub kind: String,
    pub at: [f64; 2],
    /// 文字の内容。keynote は「番号: 内容」
    pub text: String,
    /// tag の対象要素(-1 なし)
    pub host: i64,
    /// 引出線の先(tag・keynote)。at と同じなら引出線なし
    pub leader: [f64; 2],
}

/// 表示する文字。タグは対象の今の符号・名前(開口は符号、他は名前)
pub fn label(doc: &Document, n: &NoteDef) -> String {
    if n.kind != "tag" || n.host < 0 {
        return n.text.clone();
    }
    let id = ElementId(n.host as u64);
    match doc.get::<OpeningDef>(id) {
        Some(o) => o.mark.clone(),
        None => doc.get::<Name>(id).map(|x| x.0.clone()).unwrap_or_else(|| "?".into()),
    }
}

/// 点に一番近い壁(基準線)・建具・室の ID(`tol` m 以内)
pub fn nearest(doc: &Document, p: [f64; 2], tol: f64) -> Option<(ElementId, [f64; 2])> {
    let mut best: Option<(f64, ElementId, [f64; 2])> = None;
    let mut cand = |d: f64, id: ElementId, c: [f64; 2]| {
        if d <= tol && best.is_none_or(|b| d < b.0) {
            best = Some((d, id, c));
        }
    };
    for (id, w) in doc.query::<(&ElementId, &WallDef)>().iter() {
        let l = w.length().max(1e-9);
        let t = (((p[0] - w.start[0]) * (w.end[0] - w.start[0]) + (p[1] - w.start[1]) * (w.end[1] - w.start[1])) / l)
            .clamp(0.0, l);
        let q = w.at(t);
        cand((p[0] - q[0]).hypot(p[1] - q[1]), *id, q);
    }
    for (id, o) in doc.query::<(&ElementId, &OpeningDef)>().iter() {
        if let Some(w) = doc.get::<WallDef>(o.host) {
            let q = w.at(o.offset);
            cand((p[0] - q[0]).hypot(p[1] - q[1]), *id, q);
        }
    }
    for (id, r) in doc.query::<(&ElementId, &RoomDef)>().iter() {
        let n = r.boundary.len().max(1) as f64;
        let c = [
            r.boundary.iter().map(|q| q[0]).sum::<f64>() / n,
            r.boundary.iter().map(|q| q[1]).sum::<f64>() / n,
        ];
        cand((p[0] - c[0]).hypot(p[1] - c[1]), *id, c);
    }
    best.map(|b| (b.1, b.2))
}
