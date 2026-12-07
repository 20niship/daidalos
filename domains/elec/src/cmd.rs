//! `el.*` コマンド。書き込みは `plugin.toml` の `permissions.write` に宣言した component だけ。
//! 図面を切り替えるコマンドは結果に `"view": "elec:<図>"` を返す(ビューアがその図を出す)。

use daidalos_command::{CommandError, Exec, Handler};
use daidalos_contrib::NativePlugin;
use daidalos_core::components::{Kind, Transform};
use daidalos_core::{Document, ElementId};
use serde_json::{Value, json};

use crate::calc::*;
use crate::light::{Spec, calc};
use crate::model::*;
use crate::{LightResult, xlsx};

pub const COMMANDS: [&str; 10] = [
    "el.device",
    "el.board",
    "el.place",
    "el.sld",
    "el.load",
    "el.cable",
    "el.short",
    "el.coord",
    "el.light",
    "el.panel",
];

type R = Result<Value, CommandError>;

fn fail<T>(msg: impl Into<String>) -> Result<T, CommandError> {
    Err(CommandError::Failed(msg.into()))
}

#[derive(Default)]
pub struct Elec;

impl NativePlugin for Elec {}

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

/// 受電点(なければ作る)を `f` で変える
fn utility(cx: &mut Exec, f: impl FnOnce(&mut Utility)) -> Result<(), CommandError> {
    let (id, mut u) = match distribution(cx.doc()) {
        d if d.utility_id.is_some() => (d.utility_id.expect("確認済み"), d.utility),
        d => (cx.create(None, "受電点", "受電", None)?, d.utility),
    };
    f(&mut u);
    cx.set(id, u)
}

impl Handler for Elec {
    fn call(&self, command: &str, cx: &mut Exec<'_>) -> R {
        match command {
            "el.device" => crate::branch::device(cx),
            "el.board" => crate::branch::board(cx),
            "el.place" => place(cx),
            "el.load" => load(cx),
            "el.cable" => cable(cx),
            "el.short" => short(cx),
            "el.coord" => coord(cx),
            "el.light" => light(cx),
            "el.sld" if crate::branch::has_branch_model(cx.doc()) => {
                if crate::branch::sld(cx.doc()).is_none() {
                    return fail("分岐回路の計算がありません(el.board を先に)");
                }
                Ok(
                    json!({"message": "単線結線図(低圧分岐): 引込 → 電力量計 → 主幹 → 分電盤 → 分岐回路", "view": "elec:sld"}),
                )
            }
            "el.sld" => {
                let d = distribution(cx.doc());
                if d.groups.is_empty() {
                    return fail("回路がありません(消費電力のある設備を工場に置いてください)");
                }
                Ok(json!({"message": format!(
                    "単線結線図: 受電 {} kV → 変圧器 {} 台 → 回路 {}(設備容量 {:.0} kW)",
                    d.utility.kv, d.groups.len(), d.circuits(), d.kw()), "view": "elec:sld"}))
            }
            "el.panel" => {
                let rows = crate::panel_rows(cx.doc());
                if let Some(p) = text(cx, "path") {
                    xlsx(cx.doc(), &p).map_err(|e| CommandError::Failed(format!("{p}: {e}")))?;
                    return Ok(
                        json!({"message": format!("盤リスト・回路表 {} 回路を {p} に書き出しました", rows.len())}),
                    );
                }
                Ok(json!({"message": format!("盤リスト: {} 回路(表・結果に表示)", rows.len())}))
            }
            _ => Err(CommandError::NotImplemented(command.into())),
        }
    }
}

fn place(cx: &mut Exec) -> R {
    match text(cx, "type").as_deref().unwrap_or("transformer") {
        "source" => {
            let (kv, sc) = (num(cx, "kv"), num(cx, "sc_mva"));
            utility(cx, |u| {
                u.kv = kv.unwrap_or(u.kv);
                u.sc_mva = sc.unwrap_or(u.sc_mva);
            })?;
            Ok(json!(format!(
                "受電点: 高圧 {} kV・短絡容量 {} MVA",
                kv.unwrap_or(6.6),
                sc.unwrap_or(250.0)
            )))
        }
        "transformer" => {
            let n = cx.doc().query::<&Trafo>().iter().count() + 1;
            let name = text(cx, "name").unwrap_or_else(|| format!("TR{n}"));
            let kva = num(cx, "kva").unwrap_or(200.0);
            if !KVA.contains(&kva) {
                return fail(format!("容量 {kva} kVA は標準にありません({KVA:?})"));
            }
            let z = num(cx, "z").unwrap_or_else(|| default_z(kva));
            let at = [num(cx, "x").unwrap_or(0.0), num(cx, "y").unwrap_or(0.0)];
            let id = cx.create(None, &name, "変圧器", None)?;
            cx.set(id, Trafo { kva, z_pct: z, at })?;
            Ok(
                json!({"message": format!("変圧器 {name} {kva} kVA(%Z {z})を ({:.1}, {:.1}) に配置", at[0], at[1]), "id": id.0}),
            )
        }
        t => fail(format!("type は source / transformer のどちらかです({t})")),
    }
}

fn load(cx: &mut Exec) -> R {
    if let Some(df) = num(cx, "demand") {
        if !(0.1..=1.0).contains(&df) {
            return fail("需要率は 0.1〜1.0 です");
        }
        utility(cx, |u| u.demand = df)?;
    }
    let d = distribution(cx.doc());
    if d.groups.is_empty() {
        return fail("回路がありません(消費電力のある設備を工場に置いてください)");
    }
    let tr: Vec<String> = d
        .groups
        .iter()
        .map(|g| {
            format!(
                "{} {:.0} kVA 負荷率 {:.0}%",
                g.name,
                g.kva,
                g.load_factor(d.utility.demand) * 100.0
            )
        })
        .collect();
    Ok(json!({
        "message": format!("負荷計算: 回路 {}・設備容量 {:.0} kW、最大需要電力 {:.0} kW(需要率 {})、契約電力(試算) {:.0} kW。{}",
            d.circuits(), d.kw(), d.max_demand_kw(), d.utility.demand, d.contract_kw(), tr.join(" / ")),
        "circuits": d.circuits(), "kw": d.kw(), "max_demand_kw": d.max_demand_kw(), "contract_kw": d.contract_kw(),
        "load_factors": d.groups.iter().map(|g| g.load_factor(d.utility.demand)).collect::<Vec<_>>(),
    }))
}

fn cable(cx: &mut Exec) -> R {
    if let Some(v) = num(cx, "max_vd") {
        utility(cx, |u| u.max_vd = v)?;
    }
    let (d, v) = calc_all(cx.doc());
    if v.is_empty() {
        return fail("回路がありません(消費電力のある設備を工場に置いてください)");
    }
    let ng = v.iter().filter(|x| !x.3.ok).count();
    let big = v.iter().map(|x| x.3.pick.sq).fold(0.0, f64::max);
    for (k, id, _, x) in &v {
        cx.set(
            *id,
            CircuitCalc {
                panel: d.groups[*k].panel.clone(),
                ib: x.ib,
                at: x.at,
                af: x.af,
                breaker: x.kind.into(),
                icu_ka: x.icu,
                cable: format!("CV {}sq", x.pick.sq),
                length: x.length,
                ampacity: x.pick.ampacity,
                vd_pct: x.pick.vd_pct,
                isc_panel_ka: x.isc_panel,
                isc_end_ka: x.isc_end,
                ok: x.ok,
                note: x.note.clone(),
            },
        )?;
    }
    Ok(json!({
        "message": format!("ケーブル・遮断器: {} 回路(電圧降下 {}% 以下)、最大 CV {big}sq、NG {ng} 回路", v.len(), d.utility.max_vd),
        "count": v.len(), "ng": ng,
    }))
}

fn short(cx: &mut Exec) -> R {
    let (d, v) = calc_all(cx.doc());
    if d.groups.is_empty() {
        return fail("回路がありません");
    }
    let prim = isc_primary_ka(&d.utility);
    let each: Vec<String> = d
        .groups
        .iter()
        .map(|g| format!("{} 二次 {:.1} kA", g.name, isc_ka(source_z(&d.utility, g.kva, g.z_pct))))
        .collect();
    // 回路がなければ最小値は無限大になる。表示と JSON には出さない
    let end_min_ka = v.iter().map(|x| x.3.isc_end).fold(f64::INFINITY, f64::min);
    let end_min = if end_min_ka.is_finite() {
        format!("{end_min_ka:.2} kA")
    } else {
        "なし(回路がない)".into()
    };
    let end_min_ka = end_min_ka.is_finite().then_some(end_min_ka);
    let (vk, ng) = (
        vcb(&d.utility, d.groups.iter().map(|g| g.kva).sum()),
        v.iter().filter(|x| !x.3.ok).count(),
    );
    Ok(json!({
        "message": format!("短絡電流(%インピーダンス法・基準 10 MVA): 受電点 {prim:.1} kA(VCB {} kA)、{}、回路末端の最小 {end_min}、遮断器の NG {ng} 回路",
            vk.1, each.join(" / ")),
        "primary_ka": prim, "end_min_ka": end_min_ka,
        "secondary_ka": d.groups.iter().map(|g| isc_ka(source_z(&d.utility, g.kva, g.z_pct))).collect::<Vec<_>>(),
    }))
}

fn coord(cx: &mut Exec) -> R {
    let (d, v) = calc_all(cx.doc());
    if d.groups.is_empty() {
        return fail("回路がありません");
    }
    let gi = match text(cx, "group") {
        Some(g) => d
            .groups
            .iter()
            .position(|x| x.name == g)
            .or_else(|| {
                g.parse::<usize>()
                    .ok()
                    .and_then(|n| n.checked_sub(1))
                    .filter(|n| *n < d.groups.len())
            })
            .ok_or_else(|| CommandError::Failed(format!("変圧器 {g} がありません")))?,
        None => 0,
    };
    let mut worst = f64::INFINITY;
    let mut per = Vec::new();
    for (k, g) in d.groups.iter().enumerate() {
        let isc = isc_ka(source_z(&d.utility, g.kva, g.z_pct)) * 1e3;
        let m = v
            .iter()
            .filter(|x| x.0 == k)
            .map(|x| coordination(Dev::Main(main_at(g)), Dev::Branch(x.3.at), isc))
            .fold(f64::INFINITY, f64::min);
        worst = worst.min(m);
        per.push(format!(
            "{} 余裕 {} 倍 {}",
            g.name,
            if m.is_finite() { format!("{m:.1}") } else { "—".into() },
            if m >= COORD_MARGIN { "OK" } else { "NG" }
        ));
    }
    Ok(json!({
        "message": format!("保護協調(上位が下位より {COORD_MARGIN} 倍以上遅く動作): {}。{}", per.join(" / "),
            if worst >= COORD_MARGIN { "全変圧器で協調 OK" } else { "協調が取れない組合せがある" }),
        "ok": worst >= COORD_MARGIN, "worst": if worst.is_finite() { worst } else { -1.0 },
        "view": format!("elec:coord:{gi}"),
    }))
}

fn room(doc: &Document) -> Option<[f64; 4]> {
    let cols: Vec<[f64; 2]> = doc
        .query::<(&Kind, &Transform)>()
        .iter()
        .filter(|(k, _)| **k == Kind::Column)
        .map(|(_, t)| [t.translation[0], t.translation[1]])
        .collect();
    let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for p in &cols {
        for k in 0..2 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    (cols.len() >= 2).then_some([lo[0], lo[1], hi[0], hi[1]])
}

fn light(cx: &mut Exec) -> R {
    let rect = match (num(cx, "x0"), num(cx, "y0"), num(cx, "x1"), num(cx, "y1")) {
        (Some(a), Some(b), Some(c), Some(d)) => [a.min(c), b.min(d), a.max(c), b.max(d)],
        _ => room(cx.doc())
            .ok_or_else(|| CommandError::Failed("室の範囲(x0 y0 x1 y1)が要ります(柱から取れませんでした)".into()))?,
    };
    if rect[2] - rect[0] < 1.0 || rect[3] - rect[1] < 1.0 {
        return fail("室が小さすぎます");
    }
    let s = Spec {
        rect,
        height: num(cx, "height").unwrap_or(10.0),
        work: num(cx, "work").unwrap_or(0.85),
        target: num(cx, "target").unwrap_or(300.0),
        flux: num(cx, "flux").unwrap_or(21_000.0),
        watt: num(cx, "watt").unwrap_or(150.0),
        m: num(cx, "m").unwrap_or(0.7),
    };
    if s.height <= s.work + 0.5 {
        return fail("取付高さが作業面に近すぎます");
    }
    let r: LightResult = calc(&s);
    let old: Option<ElementId> = cx
        .doc()
        .query::<(&ElementId, &LightResult)>()
        .iter()
        .map(|x| *x.0)
        .max();
    let id = match old {
        Some(i) => i,
        None => cx.create(None, "照度計算", "照明", None)?,
    };
    let msg = format!(
        "照度計算: 室 {:.0}×{:.0} m、室指数 {:.2}・照明率 {:.2}。目標 {:.0} lx に灯具 {} 台({}×{}、{:.1} kW)。光束法の平均 {:.0} lx、逐点法(直射のみ)の平均 {:.0}・最小 {:.0}・最大 {:.0} lx",
        rect[2] - rect[0],
        rect[3] - rect[1],
        r.k,
        r.u,
        r.target,
        r.count,
        r.nx,
        r.ny,
        r.count as f64 * r.watt / 1e3,
        r.avg_lumen,
        r.avg,
        r.min,
        r.max
    );
    let out = json!({"message": msg, "count": r.count, "avg_lumen": r.avg_lumen, "avg": r.avg, "min": r.min, "view": "elec:light"});
    cx.set(id, r)?;
    Ok(out)
}
