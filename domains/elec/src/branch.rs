//! 低圧の分岐回路: 分電盤・分岐回路・コンセント/照明/スイッチの配置、回路表と幹線の計算、単線結線図。
//! 単相 3 線式 100/200 V、引込は電力量計 → 主幹ブレーカ → 分電盤。工場の三相回路(`Circuit`)とは別に持つ。

use daidalos_command::{CommandError, Exec};
use daidalos_core::bevy_ecs::component::Component;
use daidalos_core::components::{Elevation, Kind, Name, Transform};
use daidalos_core::{Document, ElementId, bevy_ecs};
use daidalos_factory::Equipment;
use daidalos_testkit::System;
use daidalos_view::{Anchor, Drawing, Item};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

type R = Result<Value, CommandError>;

fn fail<T>(msg: impl Into<String>) -> Result<T, CommandError> {
    Err(CommandError::Failed(msg.into()))
}

/// 電気の器具(コンセント・照明・スイッチ・分電盤)。`circuit` は分岐回路の名前
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Device {
    pub kind: String,
    pub circuit: String,
    /// 想定負荷(W)。コンセントは差し込み機器の想定、照明は定格
    pub watt: f64,
    /// 電圧(V)。100 か 200
    pub volt: f64,
}

/// 分岐回路の計算結果
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Branch {
    pub panel: String,
    pub circuit: String,
    pub volt: f64,
    pub load_va: f64,
    pub devices: u32,
    pub breaker_a: f64,
    pub cable: String,
    pub length: f64,
    pub vd_pct: f64,
    pub ok: bool,
}

/// 引込・幹線の計算結果
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Feeder {
    pub panel: String,
    pub connected_va: f64,
    pub demand_va: f64,
    pub main_a: f64,
    pub cable: String,
    pub length: f64,
    pub vd_pct: f64,
    pub branches: u32,
}

/// 器具の寸法 幅 × 奥行 × 高さ(m)、取付高さの標準(m)、カテゴリ
fn spec(kind: &str) -> Option<([f64; 3], f64, &'static str, &'static str)> {
    Some(match kind {
        "outlet" => ([0.1, 0.04, 0.12], 0.3, "コンセント", "コンセント"),
        "light" => ([0.4, 0.4, 0.08], 2.32, "照明", "照明器具"),
        "switch" => ([0.1, 0.04, 0.12], 1.2, "スイッチ", "スイッチ"),
        "panel" => ([0.35, 0.12, 0.6], 1.6, "分電盤", "分電盤"),
        _ => return None,
    })
}

fn num(cx: &Exec, k: &str) -> Option<f64> {
    cx.args().get(k).and_then(Value::as_f64)
}

fn text(cx: &Exec, k: &str) -> Option<String> {
    cx.args()
        .get(k)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(String::from)
}

/// `el.device`: 器具を置く
pub fn device(cx: &mut Exec) -> R {
    let Some(kind) = text(cx, "kind") else {
        return fail("kind が必要です(outlet / light / switch / panel)");
    };
    let Some((size, mount, cat, label)) = spec(&kind) else {
        return fail(format!("kind {kind} は outlet / light / switch / panel のどれかです"));
    };
    let (Some(x), Some(y)) = (num(cx, "x"), num(cx, "y")) else {
        return fail("x・y(m)が必要です");
    };
    let lv = text(cx, "level");
    let (lid, lz) = cx
        .doc()
        .query::<(&ElementId, &Kind, &Name, &Elevation)>()
        .iter()
        .filter(|(_, k, n, _)| **k == Kind::Level && lv.as_ref().is_none_or(|l| *l == n.0))
        .map(|(i, _, _, e)| (*i, e.0))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .ok_or_else(|| CommandError::Failed("レベルがありません".into()))?;
    let circuit = text(cx, "circuit").unwrap_or_default();
    let watt = num(cx, "watt").unwrap_or(match kind.as_str() {
        "outlet" => 200.0,
        "light" => 30.0,
        _ => 0.0,
    });
    let n = cx.doc().query::<&Device>().iter().filter(|d| d.kind == kind).count() + 1;
    let tag = text(cx, "name").unwrap_or_else(|| format!("{label} {n}"));
    let id = cx.create(Some(Kind::Equipment), &tag, cat, Some(lid))?;
    cx.set(
        id,
        Transform {
            translation: [x, y, lz + num(cx, "z").unwrap_or(mount)],
            rotation_z: num(cx, "rot").unwrap_or(0.0).to_radians(),
        },
    )?;
    cx.set(
        id,
        Equipment {
            catalog_id: format!("elec-{kind}"),
            tag: tag.clone(),
            size,
        },
    )?;
    cx.set(
        id,
        Device {
            kind: kind.clone(),
            circuit: circuit.clone(),
            watt,
            volt: num(cx, "volt").unwrap_or(100.0),
        },
    )?;
    cx.set(id, System(format!("電気 {circuit}")))?;
    Ok(json!({"message": format!("{tag}({circuit})を配置"), "id": id.0}))
}

/// VVF の導体径(mm)・許容電流(A)・抵抗(Ω/km)。許容電流は内線規程の電線管なし・単独敷設の目安
const VVF: [(&str, f64, f64); 4] = [
    ("VVF 1.6", 19.0, 8.74),
    ("VVF 2.0", 24.0, 5.6),
    ("VVF 2.6", 32.0, 3.3),
    ("VVF 3.2", 42.0, 2.1),
];
const BREAKERS: [f64; 8] = [15.0, 20.0, 30.0, 40.0, 50.0, 60.0, 75.0, 100.0];

/// 分岐回路を回路ごとにまとめる。(回路名, 器具の要素, 想定負荷の合計 W, 電圧)
fn circuits(doc: &Document) -> Vec<(String, Vec<ElementId>, f64, f64)> {
    let mut v: Vec<(String, Vec<ElementId>, f64, f64)> = Vec::new();
    for (id, d) in doc.query::<(&ElementId, &Device)>().iter() {
        if d.circuit.is_empty() || d.kind == "panel" {
            continue;
        }
        match v.iter_mut().find(|c| c.0 == d.circuit) {
            Some(c) => {
                c.1.push(*id);
                c.2 += d.watt;
            }
            None => v.push((d.circuit.clone(), vec![*id], d.watt, d.volt)),
        }
    }
    v.sort_by(|a, b| a.0.cmp(&b.0));
    v
}

fn pos(doc: &Document, id: ElementId) -> [f64; 3] {
    doc.get::<Transform>(id).map_or([0.0; 3], |t| t.translation)
}

/// `el.board`: 分岐回路のブレーカ・電線・電圧降下と、引込・幹線を計算する
pub fn board(cx: &mut Exec) -> R {
    let panel_name = text(cx, "panel").unwrap_or_else(|| "分電盤 1".into());
    let panel = cx
        .doc()
        .query::<(&ElementId, &Device, &Name)>()
        .iter()
        .find(|(_, d, n)| d.kind == "panel" && n.0 == panel_name)
        .map(|(i, ..)| *i)
        .ok_or_else(|| CommandError::Failed(format!("分電盤 {panel_name} がありません(el.device kind=panel)")))?;
    let pp = pos(cx.doc(), panel);
    let cs = circuits(cx.doc());
    if cs.is_empty() {
        return fail("回路のある器具がありません(el.device に circuit を付けてください)");
    }
    let service_m = num(cx, "service_length").unwrap_or(8.0);
    let max_vd = num(cx, "max_vd").unwrap_or(2.0);
    let mut out = Vec::new();
    let mut connected = 0.0;
    let mut ng = 0;
    for (name, ids, watt, volt) in &cs {
        // 配線長: 盤から最も遠い器具まで、水平・鉛直に 1.2 倍
        let len = ids
            .iter()
            .map(|i| {
                let p = pos(cx.doc(), *i);
                ((p[0] - pp[0]).abs() + (p[1] - pp[1]).abs() + (p[2] - pp[2]).abs()) * 1.2
            })
            .fold(0.0, f64::max);
        // 想定負荷が小さくても、コンセントの回路は 20 A 回路として扱う(専用回路は負荷で選ぶ)
        let dedicated = ids.len() == 1 && *watt >= 1000.0;
        let load = if dedicated { *watt } else { watt.max(*watt * 1.0) };
        let i_b = load / volt;
        let breaker = if dedicated {
            *BREAKERS
                .iter()
                .find(|b| **b >= i_b * 1.25 && **b >= 20.0)
                .unwrap_or(&100.0)
        } else if name.starts_with('L') {
            15.0
        } else {
            20.0
        };
        // 電圧降下(単相 2 線): 2 · I · R · L。回路の末端で設計電流がまとまって流れると見る。許容電流を満たす最小の電線から、降下が収まるまで太くする
        let i_d = i_b.max(breaker * 0.5);
        let drop = |w: &(&str, f64, f64)| 2.0 * i_d * w.2 * len / 1e3 / volt * 100.0;
        let wire = VVF
            .iter()
            .find(|w| w.1 >= breaker && drop(w) <= max_vd)
            .or_else(|| VVF.iter().find(|w| w.1 >= breaker))
            .unwrap_or(&VVF[VVF.len() - 1]);
        let vd = drop(wire);
        let ok = i_b <= breaker && wire.1 >= breaker && vd <= max_vd;
        if !ok {
            ng += 1;
        }
        connected += load;
        out.push(Branch {
            panel: panel_name.clone(),
            circuit: name.clone(),
            volt: *volt,
            load_va: load,
            devices: ids.len() as u32,
            breaker_a: breaker,
            cable: wire.0.into(),
            length: len,
            vd_pct: vd,
            ok,
        });
    }
    // 幹線: 低圧引込の需要率(最初の 10 kVA は 100%、超過分は 40%。内線規程の目安)
    let demand = connected.min(10_000.0) + (connected - 10_000.0).max(0.0) * 0.4;
    let main_a = *BREAKERS
        .iter()
        .find(|b| **b >= demand / 200.0 * 1.0 && **b >= 30.0)
        .unwrap_or(&100.0);
    let (cable, r) = if main_a <= 40.0 {
        ("CVT 8 sq", 2.3)
    } else if main_a <= 60.0 {
        ("CVT 14 sq", 1.35)
    } else {
        ("CVT 22 sq", 0.87)
    };
    let vd = main_a.min(demand / 200.0) * r * service_m / 1e3 * 2.0 / 200.0 * 100.0;
    let feeder = Feeder {
        panel: panel_name.clone(),
        connected_va: connected,
        demand_va: demand,
        main_a,
        cable: cable.into(),
        length: service_m,
        vd_pct: vd,
        branches: out.len() as u32,
    };
    // 結果の要素(回路ごと・幹線)を作る。同じ名前があれば更新
    let existing: Vec<(ElementId, String)> = cx
        .doc()
        .query::<(&ElementId, &Branch)>()
        .iter()
        .map(|(i, b)| (*i, b.circuit.clone()))
        .collect();
    let n = out.len();
    for b in out {
        let id = match existing.iter().find(|e| e.1 == b.circuit) {
            Some(e) => e.0,
            None => cx.create(None, &format!("回路 {}", b.circuit), "分岐回路", None)?,
        };
        cx.set(id, b)?;
    }
    let fid = match cx.doc().query::<(&ElementId, &Feeder)>().iter().map(|x| *x.0).max() {
        Some(i) => i,
        None => cx.create(None, "引込・幹線", "幹線", None)?,
    };
    let msg = format!(
        "{panel_name}: 分岐 {n} 回路・接続負荷 {:.1} kVA・需要 {:.1} kVA。主幹 {main_a:.0} A(単相 3 線 100/200 V)、引込 {cable} {service_m:.0} m(電圧降下 {vd:.2}%)、分岐の NG {ng} 回路",
        connected / 1e3,
        demand / 1e3,
    );
    cx.set(fid, feeder)?;
    Ok(json!({"message": msg, "branches": n, "ng": ng, "main_a": main_a, "demand_va": demand}))
}

/// 分岐回路の器具があるか
pub fn has_branch_model(doc: &Document) -> bool {
    doc.query::<&Device>().iter().next().is_some()
}

/// 回路表の行
pub fn rows(doc: &Document) -> Vec<Vec<String>> {
    let mut v: Vec<Branch> = doc.query::<&Branch>().iter().cloned().collect();
    v.sort_by(|a, b| a.circuit.cmp(&b.circuit));
    v.iter()
        .map(|b| {
            vec![
                b.circuit.clone(),
                format!("{:.0}", b.volt),
                b.devices.to_string(),
                format!("{:.0}", b.load_va),
                format!("{:.0} A", b.breaker_a),
                b.cable.clone(),
                format!("{:.1}", b.length),
                format!("{:.2}", b.vd_pct),
                if b.ok { "OK".into() } else { "NG".into() },
            ]
        })
        .collect()
}

pub const COLS: [&str; 9] = [
    "回路",
    "V",
    "器具数",
    "負荷 VA",
    "ブレーカ",
    "電線",
    "長さ m",
    "電圧降下 %",
    "判定",
];

/// 右の表と下の表: 器具の数、引込・幹線、回路表
pub fn panel(doc: &Document) -> Value {
    let count = |k: &str| doc.query::<&Device>().iter().filter(|d| d.kind == k).count();
    let mut ch = vec![json!({"type": "kv", "rows": [
        ["コンセント", format!("{} 個", count("outlet"))],
        ["照明器具", format!("{} 灯", count("light"))],
        ["スイッチ", format!("{} 個", count("switch"))],
        ["分電盤", format!("{} 面", count("panel"))],
    ]})];
    if let Some(f) = doc.query::<&Feeder>().iter().next() {
        ch.push(
            json!({"type": "section", "title": "引込・幹線", "children": [{"type": "kv", "rows": [
                ["方式", "単相 3 線 100/200 V"],
                ["接続負荷", format!("{:.1} kVA", f.connected_va / 1e3)],
                ["需要", format!("{:.1} kVA", f.demand_va / 1e3)],
                ["主幹ブレーカ", format!("{:.0} A", f.main_a)],
                ["引込・幹線", format!("{} · {:.0} m · 降下 {:.2}%", f.cable, f.length, f.vd_pct)],
            ]}]}),
        );
    }
    json!({"type": "section", "title": "電気(低圧分岐)", "children": ch})
}

pub fn panel_wide(doc: &Document) -> Value {
    let mut v = panel(doc);
    let r = rows(doc);
    if let Some(ch) = v["children"].as_array_mut() {
        ch.push(json!({"type": "section", "title": format!("回路表({} 回路)", r.len()), "children": [{"type": "table", "columns": COLS, "rows": r}]}));
    }
    v
}

/// 単線結線図: 引込 → 電力量計 → 主幹 → 分電盤の母線 → 分岐ブレーカ
pub fn sld(doc: &Document) -> Option<Vec<Item>> {
    let mut bs: Vec<&Branch> = doc.query::<&Branch>().iter().collect();
    if bs.is_empty() {
        return None;
    }
    bs.sort_by(|a, b| a.circuit.cmp(&b.circuit));
    let f = doc.query::<&Feeder>().iter().next()?;
    let ink = daidalos_view::rgb(daidalos_view::plan::INK);
    let mut d = Drawing::default();
    let step = 22.0;
    let w = step * bs.len() as f64;
    d.text(
        ink,
        [0.0, 4.0],
        7.0,
        "単線結線図(単相 3 線 100/200 V)",
        Anchor::Left,
    );
    // 引込から母線まで
    let cx = w / 2.0;
    let box_ = |d: &mut Drawing, c: [f64; 2], hw: f64, hh: f64, label: &str, sub: &str| {
        d.outline(
            None,
            ink,
            &[vec![
                [c[0] - hw, c[1] - hh],
                [c[0] + hw, c[1] - hh],
                [c[0] + hw, c[1] + hh],
                [c[0] - hw, c[1] + hh],
            ]],
            0.5,
        );
        d.text(ink, [c[0], c[1] + 1.5], 4.0, label, Anchor::Center);
        d.text(ink, [c[0], c[1] - 3.0], 3.0, sub, Anchor::Center);
    };
    let ys = [-20.0, -52.0, -84.0];
    d.text(ink, [cx - 40.0, -4.0], 3.5, "引込線(架空/地中)", Anchor::Left);
    d.line(None, ink, [cx, 0.0], [cx, ys[0] + 8.0], 0.5);
    box_(&mut d, [cx, ys[0]], 22.0, 8.0, "電力量計 Wh", "単相 3 線");
    d.line(None, ink, [cx, ys[0] - 8.0], [cx, ys[1] + 8.0], 0.5);
    box_(
        &mut d,
        [cx, ys[1]],
        22.0,
        8.0,
        &format!("主幹 {:.0} A", f.main_a),
        &format!("{} {:.0} m", f.cable, f.length),
    );
    d.line(None, ink, [cx, ys[1] - 8.0], [cx, ys[2] + 4.0], 0.5);
    d.text(
        ink,
        [-6.0, ys[2] + 6.0],
        4.0,
        &format!("{}(母線)", f.panel),
        Anchor::Left,
    );
    d.line(None, ink, [-6.0, ys[2]], [w + 6.0 - step / 2.0 + 10.0, ys[2]], 1.2);
    for (i, b) in bs.iter().enumerate() {
        let x = step / 2.0 + i as f64 * step - 4.0;
        d.line(None, ink, [x, ys[2]], [x, ys[2] - 10.0], 0.5);
        d.outline(
            None,
            ink,
            &[vec![
                [x - 5.0, ys[2] - 18.0],
                [x + 5.0, ys[2] - 18.0],
                [x + 5.0, ys[2] - 10.0],
                [x - 5.0, ys[2] - 10.0],
            ]],
            0.5,
        );
        d.text(
            ink,
            [x, ys[2] - 14.0],
            3.0,
            &format!("{:.0}A", b.breaker_a),
            Anchor::Center,
        );
        d.line(None, ink, [x, ys[2] - 18.0], [x, ys[2] - 40.0], 0.5);
        d.text(ink, [x, ys[2] - 46.0], 3.6, &b.circuit, Anchor::Center);
        d.text(ink, [x, ys[2] - 52.0], 2.6, &b.cable, Anchor::Center);
        d.text(
            ink,
            [x, ys[2] - 57.0],
            2.6,
            &format!("{:.0}VA", b.load_va),
            Anchor::Center,
        );
        d.text(ink, [x, ys[2] - 62.0], 2.6, &format!("{:.0}V", b.volt), Anchor::Center);
    }
    Some(d.items)
}
