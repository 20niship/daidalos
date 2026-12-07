//! 土木の数量ルール(qto に登録)。工事費の概算は `qto.take` / `qto.price` がこの行に単価マスタを掛ける。

use daidalos_core::ElementId;
use daidalos_core::components::{Category, Kind};
use daidalos_qto::{Ctx, Origin, Row};
use daidalos_testkit::{Line, Mass, Size};

use crate::{Alignment, road, works};

fn row(key: &str, work: &str, name: &str, qty: f64, unit: &str, origin: Origin, note: &str) -> Row {
    Row {
        key: key.into(),
        work: work.into(),
        name: name.into(),
        qty,
        unit: unit.into(),
        origin,
        note: note.into(),
    }
}

/// 土木のモデル(線形がある)なら建築の数量を出さない
pub fn is_civil(doc: &daidalos_core::Document) -> bool {
    doc.query::<&Alignment>().iter().next().is_some()
}

fn len(l: &Line) -> f64 {
    (0..3).map(|k| (l.end[k] - l.start[k]).powi(2)).sum::<f64>().sqrt()
}

pub fn rules(c: &Ctx) -> Vec<Row> {
    let d = c.doc;
    let mut out = Vec::new();
    if let Some(r) = road(d) {
        let v = &r.volume;
        out.push(row(
            "civ.cut",
            "土工",
            "切土",
            v.cut,
            "m³",
            Origin::Derived,
            "平均断面法",
        ));
        out.push(row(
            "civ.fill",
            "土工",
            "盛土",
            v.fill,
            "m³",
            Origin::Derived,
            "平均断面法(締固め後)",
        ));
        let w = 2.0 * (r.corridor.lane + r.corridor.shoulder);
        let br: f64 = r.bridges.iter().map(|b| b.to - b.from).sum();
        let a = (r.align.length - br) * w;
        let note = format!("延長 {:.0} m × 幅員 {w:.2} m", r.align.length - br);
        out.push(row(
            "civ.pave.as",
            "舗装",
            "アスファルト舗装(表層・基層)",
            a,
            "m²",
            Origin::Derived,
            &note,
        ));
        out.push(row("civ.pave.base", "舗装", "路盤工", a, "m²", Origin::Derived, &note));
    }
    let mut girder_t = 0.0;
    let mut pier_t = 0.0;
    let (mut deck, mut foot, mut abut, mut wall_c, mut culv) = (0.0, 0.0, 0.0, 0.0, 0.0);
    let (mut parapet, mut bearing, mut lamps) = (0.0, 0.0, 0.0);
    for (id, k, cat, l) in d.query::<(&ElementId, &Kind, &Category, &Line)>().iter() {
        let vol = || d.get::<Size>(*id).map_or(0.0, |s| len(l) * s.0[1] * s.0[2]);
        match (k, cat.0.as_str()) {
            (Kind::Beam, "主桁") => girder_t += d.get::<Mass>(*id).map_or(0.0, |m| m.0) / 1e3,
            (Kind::Beam | Kind::Column, "橋脚" | "橋台") => {
                let a = d
                    .get::<daidalos_testkit::Section>(*id)
                    .map_or(0.0, |s| works::area(&s.0));
                pier_t += a * len(l) * 7.85;
            }
            (Kind::Wall, "床版") => deck += vol(),
            (Kind::Wall, "高欄") => parapet += len(l),
            (Kind::Wall, "フーチング") => foot += vol(),
            (Kind::Wall, "橋台") => abut += vol(),
            (Kind::Wall, "擁壁") => wall_c += vol(),
            (Kind::Wall, "カルバート") => culv += vol(),
            _ => {}
        }
    }
    for (k, cat) in d.query::<(&Kind, &Category)>().iter() {
        if *k == Kind::Equipment && cat.0 == "支承" {
            bearing += 1.0;
        }
        if *k == Kind::Equipment && cat.0 == "照明" {
            lamps += 1.0;
        }
    }
    let mut push = |key: &str, work: &str, name: &str, q: f64, unit: &str, note: &str| {
        if q > 1e-9 {
            out.push(row(key, work, name, q, unit, Origin::Model, note));
        }
    };
    push("civ.br.girder", "橋梁", "鋼主桁", girder_t, "t", "主桁の質量");
    push(
        "civ.br.pier",
        "橋梁",
        "鋼製橋脚・橋台柱・横梁",
        pier_t,
        "t",
        "断面積 × 長さ",
    );
    push("civ.br.deck", "橋梁", "RC 床版", deck, "m³", "床版の板");
    push("civ.br.parapet", "橋梁", "高欄", parapet, "m", "両側");
    push("civ.br.bearing", "橋梁", "支承", bearing, "基", "桁端ごと");
    push("civ.br.foot", "橋梁", "フーチング", foot, "m³", "");
    push("civ.br.abut", "橋梁", "橋台躯体", abut, "m³", "");
    push("civ.wall", "擁壁", "擁壁コンクリート", wall_c, "m³", "底版 + たて壁");
    push(
        "civ.culvert",
        "排水",
        "ボックスカルバート",
        culv,
        "m³",
        "部材のコンクリート",
    );
    push("civ.lamp", "電気", "道路照明(LED 100 W)", lamps, "基", "千鳥配置");
    // 鉄筋は体積あたりの目安(床版 150・擁壁 100・フーチング/躯体/カルバート 90 kg/m³)
    let rebar = (deck * 150.0 + wall_c * 100.0 + (foot + abut + culv) * 90.0) / 1e3;
    push("civ.rebar", "橋梁", "鉄筋(概算)", rebar, "t", "コンクリート体積 × 目安");
    out
}
