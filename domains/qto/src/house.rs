//! 木造住宅の数量ルール: 木材・基礎・配筋・外装・内装・建具・屋根・設備・電気。数量の元はモデルの要素で、内訳(部位・寸法・本数)を備考に残す。

use std::collections::BTreeMap;

use daidalos_arch::{
    OpeningDef, OpeningKind, RebarSet, RoofDef, RoofKind, RoomDef, SlabDef, StairDef, WallDef, signed_area,
};
use daidalos_core::components::{Category, Kind, Name};
use daidalos_core::{Document, ElementId};
use daidalos_elec::{Branch, Device};
use daidalos_factory::Equipment;
use daidalos_struct::section;
use daidalos_testkit::{Diameter, Line, Section, System};

use crate::{Ctx, Origin, Row, len3, row};

/// 木造住宅のモデルか(意匠の壁と、木造の軸組の土台がある)。RC の集合住宅などは意匠の汎用の拾いにする
pub fn is_house(doc: &Document) -> bool {
    doc.query::<&WallDef>().iter().next().is_some() && doc.query::<&Category>().iter().any(|c| c.0 == "土台")
}

fn cat(doc: &Document, id: ElementId) -> &str {
    doc.get::<Category>(id).map_or("", |c| c.0.as_str())
}

fn area(s: &SlabDef) -> f64 {
    signed_area(&s.outline).abs() - s.holes.iter().map(|h| signed_area(h).abs()).sum::<f64>()
}

pub fn rows(c: &Ctx) -> Vec<Row> {
    let d = c.doc;
    let mut out = Vec::new();
    let mut push = |key: &str, work: &str, name: String, qty: f64, unit: &str, origin: Origin, note: String| {
        if qty > 1e-9 {
            out.push(row(key, work, &name, qty, unit, origin, note));
        }
    };

    // 延べ床面積(室の面積の合計。壁芯)
    let floor: f64 = d
        .query::<&RoomDef>()
        .iter()
        .map(|r| signed_area(&r.boundary).abs())
        .sum();
    push(
        "floor.total",
        "面積",
        "延べ床面積(室の合計)".into(),
        floor,
        "m²",
        Origin::Derived,
        "室の面積の合計".into(),
    );

    // 木材: 部材の断面積 × 長さ(m³)
    let mut wood: BTreeMap<&str, (f64, usize, f64)> = BTreeMap::new();
    for (id, k, l) in d.query::<(&ElementId, &Kind, &Line)>().iter() {
        if !matches!(k, Kind::Column | Kind::Beam) {
            continue;
        }
        let name = (c.section)(*id).or_else(|| d.get_inherited::<Section>(*id).map(|s| s.0.clone()));
        let Some(p) = name
            .and_then(|n| section::lookup(&n))
            .filter(|p| p.shape == section::Shape::Rect)
        else {
            continue;
        };
        let key = match cat(d, *id) {
            "垂木" => "wood.rafter",
            "管柱" | "通し柱" | "小屋束" => "wood.column",
            _ => "wood.beam",
        };
        let e = wood.entry(key).or_default();
        e.0 += p.a * len3(l);
        e.1 += 1;
        e.2 += len3(l);
    }
    for (key, label) in [
        ("wood.column", "柱・小屋束(集成材・杉)"),
        ("wood.beam", "土台・梁・桁・母屋・棟木"),
        ("wood.rafter", "垂木 45×105"),
    ] {
        if let Some((v, n, l)) = wood.get(key) {
            push(
                key,
                "木工事",
                label.into(),
                *v,
                "m³",
                Origin::Model,
                format!("{n} 本・延べ {l:.0} m"),
            );
        }
    }

    // 基礎・地業
    let (mut conc, mut form, mut gravel, mut lean) = (0.0, 0.0, 0.0, 0.0);
    let mut excav_area = 0.0;
    let mut gravel_bottom = f64::INFINITY;
    let mut site_top = f64::NEG_INFINITY;
    for (id, s) in d.query::<(&ElementId, &SlabDef)>().iter() {
        match cat(d, *id) {
            "基礎" => {
                conc += area(s) * s.thickness;
                form += signed_area(&s.outline).abs().sqrt() * 4.0 * s.thickness;
            }
            "砕石" => {
                gravel += area(s) * s.thickness;
                gravel_bottom = gravel_bottom.min(s.top - s.thickness);
            }
            "捨てコン" => lean += area(s) * s.thickness,
            "地盤" => {
                excav_area += s.holes.iter().map(|h| signed_area(h).abs()).sum::<f64>();
                site_top = site_top.max(s.top);
            }
            _ => {}
        }
    }
    let mut stand = 0.0;
    for (id, w) in d.query::<(&ElementId, &WallDef)>().iter() {
        if cat(d, *id) == "基礎" {
            conc += w.length() * w.height * w.thickness;
            form += w.length() * w.height * 2.0;
            stand += w.length();
        }
    }
    if excav_area > 0.0 && gravel_bottom.is_finite() {
        let depth = site_top - gravel_bottom;
        push(
            "found.excavation",
            "基礎",
            "根切り".into(),
            excav_area * depth,
            "m³",
            Origin::Derived,
            format!("根切り面積 {excav_area:.1} m² × 深さ {depth:.2} m"),
        );
    }
    push(
        "found.gravel",
        "基礎",
        "砕石 t100".into(),
        gravel,
        "m³",
        Origin::Model,
        "地業".into(),
    );
    push(
        "found.lean",
        "基礎",
        "捨てコンクリート t50".into(),
        lean,
        "m³",
        Origin::Model,
        "地業".into(),
    );
    push(
        "found.concrete",
        "基礎",
        "ベタ基礎 コンクリート Fc24".into(),
        conc,
        "m³",
        Origin::Model,
        format!("底盤 + 立上り(延べ {stand:.1} m)"),
    );
    push(
        "found.formwork",
        "基礎",
        "基礎 型枠".into(),
        form,
        "m²",
        Origin::Derived,
        "立上りの両面 + 底盤の側面".into(),
    );

    // 配筋(径ごとの質量)と、アンカーボルトの本数
    let mut by_dia: BTreeMap<u32, (f64, f64)> = BTreeMap::new();
    let mut anchors = 0usize;
    for s in d.query::<&RebarSet>().iter() {
        for g in &s.groups {
            if g.label.starts_with("アンカー") {
                anchors += g.lines.len();
                continue;
            }
            let e = by_dia.entry(g.dia as u32).or_default();
            e.0 += g.mass() / 1000.0;
            e.1 += g.length();
        }
    }
    for (dia, (t, l)) in by_dia {
        push(
            &format!("rebar.D{dia}"),
            "鉄筋",
            format!("異形鉄筋 D{dia}(加工・組立共)"),
            t,
            "t",
            Origin::Model,
            format!("延べ {l:.0} m(配筋の要素から)"),
        );
    }
    push(
        "anchor.bolt",
        "基礎",
        "アンカーボルト M12 L=350".into(),
        anchors as f64,
        "本",
        Origin::Model,
        "立上りの天端、2.0 m 以下ごと".into(),
    );

    // 外壁・内壁(開口を引く)
    let (mut ext, mut int) = (0.0, 0.0);
    let mut open_area: BTreeMap<usize, f64> = BTreeMap::new();
    for (id, o) in d.query::<(&ElementId, &OpeningDef)>().iter() {
        let _ = id;
        *open_area.entry(o.host.0 as usize).or_default() += o.width * o.height;
    }
    for (id, w) in d.query::<(&ElementId, &WallDef)>().iter() {
        let a = w.length() * w.height - open_area.get(&(id.0 as usize)).copied().unwrap_or(0.0);
        match cat(d, *id) {
            "外壁" if !d.get::<Name>(*id).is_some_and(|n| n.0.starts_with("物置")) => ext += a,
            "内壁" => int += a,
            _ => {}
        }
    }
    push(
        "ext.siding",
        "外装",
        "窯業系サイディング t16 + 断熱 + 透湿防水シート".into(),
        ext,
        "m²",
        Origin::Model,
        "外壁の面積 − 開口".into(),
    );
    push(
        "int.wall",
        "内装",
        "壁 PB t12.5 + クロス(両面)".into(),
        (int * 2.0) + ext,
        "m²",
        Origin::Derived,
        "内壁は両面、外壁は室内側 1 面".into(),
    );

    // 屋根(斜面の面積)
    for r in d.query::<&RoofDef>().iter() {
        let (lo, hi) = r.outline.iter().fold(([f64::MAX; 2], [f64::MIN; 2]), |a, p| {
            (
                [a.0[0].min(p[0]), a.0[1].min(p[1])],
                [a.1[0].max(p[0]), a.1[1].max(p[1])],
            )
        });
        let (w, h) = (hi[0] - lo[0] + 2.0 * r.eave, hi[1] - lo[1] + 2.0 * r.eave);
        let plan = w * h;
        let a = match r.kind {
            RoofKind::Flat => plan,
            _ => plan * (1.0 + r.slope * r.slope).sqrt(),
        };
        let key = if r.kind == RoofKind::Hip {
            "roof.hip"
        } else {
            "roof.gable"
        };
        let label = if r.kind == RoofKind::Hip {
            "寄棟屋根 ガルバリウム鋼板 縦葺き"
        } else {
            "切妻屋根 ガルバリウム鋼板 縦葺き"
        };
        push(
            key,
            "屋根",
            label.into(),
            a,
            "m²",
            Origin::Model,
            format!("勾配 {:.1}/10・軒の出 {:.1} m", r.slope * 10.0, r.eave),
        );
    }

    // 内装の床・天井
    let (mut fl, mut ce) = (0.0, 0.0);
    for (id, r) in d.query::<(&ElementId, &RoomDef)>().iter() {
        let a = signed_area(&r.boundary).abs();
        if let Some(f) = d.get::<daidalos_arch::Finish>(*id) {
            if !f.floor.is_empty() {
                fl += a;
            }
            if !f.ceiling.is_empty() {
                ce += a;
            }
        }
    }
    push(
        "int.floor",
        "内装",
        "床仕上げ(フローリング・畳・タイル等)".into(),
        fl,
        "m²",
        Origin::Derived,
        "室の仕上げから".into(),
    );
    push(
        "int.ceiling",
        "内装",
        "天井 PB t9.5 + クロス".into(),
        ce,
        "m²",
        Origin::Derived,
        "室の仕上げから".into(),
    );

    // 建具(種類・寸法ごと)
    let mut doors: BTreeMap<(String, i64, i64), usize> = BTreeMap::new();
    for o in d.query::<&OpeningDef>().iter() {
        let k = match o.kind {
            OpeningKind::Window => "sash.window",
            _ if o.width >= 0.95 => "door.entrance",
            _ => "door.inside",
        };
        *doors
            .entry((
                k.into(),
                (o.width * 1e3).round() as i64,
                (o.height * 1e3).round() as i64,
            ))
            .or_default() += 1;
    }
    for ((k, w, h), n) in doors {
        let label = match k.as_str() {
            "sash.window" => "アルミ樹脂複合サッシ(複層ガラス)",
            "door.entrance" => "玄関・勝手口ドア(断熱)",
            _ => "室内ドア",
        };
        push(
            &k,
            "建具",
            format!("{label} {w}×{h}"),
            n as f64,
            "か所",
            Origin::Model,
            "建具表の符号の数".into(),
        );
    }
    let stairs = d.query::<&StairDef>().iter().count();
    push(
        "stair",
        "木工事",
        "階段(木製ストレート)".into(),
        stairs as f64,
        "か所",
        Origin::Model,
        "段数・寸法は階段の要素から".into(),
    );
    let balcony: f64 = d
        .query::<(&ElementId, &SlabDef)>()
        .iter()
        .filter(|(i, _)| cat(d, **i) == "バルコニー")
        .map(|(_, s)| area(s))
        .sum();
    push(
        "balcony",
        "外装",
        "バルコニー(FRP 防水)".into(),
        balcony,
        "m²",
        Origin::Model,
        "".into(),
    );
    let site: f64 = d
        .query::<(&ElementId, &SlabDef)>()
        .iter()
        .filter(|(i, _)| cat(d, **i) == "外構")
        .map(|(_, s)| area(s))
        .sum();
    push(
        "exterior.paving",
        "外構",
        "駐車場・アプローチ(土間コンクリート)".into(),
        site,
        "m²",
        Origin::Model,
        "".into(),
    );
    let fence: f64 = d
        .query::<(&ElementId, &WallDef)>()
        .iter()
        .filter(|(i, _)| cat(d, **i) == "塀")
        .map(|(_, w)| w.length())
        .sum();
    push(
        "exterior.fence",
        "外構",
        "ブロック塀 H1200".into(),
        fence,
        "m",
        Origin::Model,
        "".into(),
    );

    // 設備: 配管(系統・径ごと)、ダクト、器具
    let mut pipes: BTreeMap<(String, i64), f64> = BTreeMap::new();
    for (k, l, dia, s) in d.query::<(&Kind, &Line, &Diameter, &System)>().iter() {
        if matches!(k, Kind::Pipe | Kind::Duct) {
            let pre = if *k == Kind::Pipe { "pipe" } else { "duct" };
            *pipes
                .entry((format!("{pre}.{}", s.0), (dia.0 * 1e3).round() as i64))
                .or_default() += len3(l);
        }
    }
    for ((key, dia), l) in pipes {
        let (what, sys) = key.split_once('.').unwrap_or(("pipe", ""));
        push(
            &key,
            "設備",
            format!("{sys}{} φ{dia}", if what == "pipe" { "配管" } else { "ダクト" }),
            l,
            "m",
            Origin::Model,
            "モデルの配管・ダクトの長さ".into(),
        );
    }
    let mut fix: BTreeMap<String, usize> = BTreeMap::new();
    for e in d.query::<&Equipment>().iter() {
        if let Some(k) = e.catalog_id.strip_prefix("house-") {
            *fix.entry(k.into()).or_default() += 1;
        }
    }
    for (k, n) in fix {
        if matches!(k.as_str(), "outlet" | "light" | "switch" | "panel") {
            continue;
        }
        let label = match k.as_str() {
            "kitchen" => "システムキッチン",
            "basin" => "洗面化粧台",
            "toilet" => "便器(温水洗浄便座つき)",
            "bath" => "ユニットバス 1616",
            "washer" => "洗濯機パン・水栓",
            "heater" => "ヒートポンプ給湯機(370 L)",
            "aircon" => "ルームエアコン(室内機)",
            "outdoor" => "ルームエアコン(室外機)",
            "hex" => "全熱交換換気ユニット",
            _ => &k,
        };
        push(
            &format!("fixture.{k}"),
            "設備",
            label.into(),
            n as f64,
            "台",
            Origin::Model,
            "".into(),
        );
    }
    // 電気
    let mut dev: BTreeMap<String, usize> = BTreeMap::new();
    for x in d.query::<&Device>().iter() {
        *dev.entry(x.kind.clone()).or_default() += 1;
    }
    for (k, n) in dev {
        let (label, unit) = match k.as_str() {
            "outlet" => ("コンセント・専用回路の端末", "個"),
            "light" => ("照明器具(LED)", "灯"),
            "switch" => ("スイッチ", "個"),
            _ => ("分電盤(主幹 + 分岐)", "面"),
        };
        push(
            &format!("elec.{k}"),
            "電気",
            label.into(),
            n as f64,
            unit,
            Origin::Model,
            "".into(),
        );
    }
    let wire: f64 = d.query::<&Branch>().iter().map(|b| b.length).sum();
    push(
        "elec.wire",
        "電気",
        "VVF 電線(分岐回路、実長)".into(),
        wire,
        "m",
        Origin::Derived,
        "盤から最遠の器具までの長さ × 1.2 を回路ごとに".into(),
    );
    out
}
