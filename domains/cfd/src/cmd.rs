//! `cfd.*` コマンド。結果の表示を切り替えるものは結果の `view`(`cfd:contour`)を返す。

use daidalos_command::{CommandError, Exec, Handler};
use daidalos_contrib::NativePlugin;
use daidalos_core::components::{Kind, Name};
use daidalos_core::{Document, ElementId};
use serde_json::{Value, json};

use crate::model::{build, equipment_boxes, solve};
use crate::{BoundaryCondition, CfdDomain, CfdProbe, HeatSource, domain, result};

pub const COMMANDS: [&str; 8] = [
    "cfd.domain",
    "cfd.bc",
    "cfd.heat",
    "cfd.mesh",
    "cfd.run",
    "cfd.contour",
    "cfd.stream",
    "cfd.probe",
];

type R = Result<Value, CommandError>;

fn fail<T>(msg: impl Into<String>) -> Result<T, CommandError> {
    Err(CommandError::Failed(msg.into()))
}

#[derive(Default)]
pub struct Cfd;

impl NativePlugin for Cfd {}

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

fn flag(cx: &Exec, k: &str) -> Option<bool> {
    cx.args().get(k).and_then(Value::as_bool)
}

/// `"x,y,z"`(m)
fn point(s: &str) -> Result<[f64; 3], CommandError> {
    let v: Vec<f64> = s.split(',').filter_map(|t| t.trim().parse().ok()).collect();
    match v[..] {
        [x, y, z] => Ok([x, y, z]),
        _ => fail(format!("点 {s:?} は \"x,y,z\"(m)の形で渡してください")),
    }
}

impl Handler for Cfd {
    fn call(&self, command: &str, cx: &mut Exec<'_>) -> R {
        match command {
            "cfd.domain" => domain_cmd(cx),
            "cfd.bc" => bc(cx),
            "cfd.heat" => heat(cx),
            "cfd.mesh" => mesh(cx),
            "cfd.run" => run(cx),
            "cfd.contour" => contour(cx),
            "cfd.stream" => {
                let (id, mut d) = need_domain(cx.doc())?;
                d.stream = flag(cx, "on").unwrap_or(!d.stream);
                let on = d.stream;
                cx.set(id, d)?;
                Ok(json!({"message": format!("流線: {}", if on { "表示" } else { "非表示" }), "view": "cfd:contour"}))
            }
            "cfd.probe" => probe(cx),
            _ => Err(CommandError::NotImplemented(command.into())),
        }
    }
}

fn need_domain(doc: &Document) -> Result<(ElementId, CfdDomain), CommandError> {
    domain(doc).map_or_else(|| fail("解析領域がありません(cfd.domain)"), Ok)
}

fn ids<C: daidalos_core::Data>(doc: &Document) -> Vec<ElementId> {
    doc.query::<(&ElementId, &C)>().iter().map(|(i, _)| *i).collect()
}

/// 領域: 既定は建物の内部(壁の外形の矩形・床から軒まで)。`min`・`max` で指定もできる
fn domain_cmd(cx: &mut Exec) -> R {
    let (lo, hi) = match (text(cx, "min"), text(cx, "max")) {
        (Some(a), Some(b)) => (point(&a)?, point(&b)?),
        _ => {
            let mut lo = [f64::INFINITY; 3];
            let mut hi = [f64::NEG_INFINITY; 3];
            for (k, l, s) in cx
                .doc()
                .query::<(&Kind, &daidalos_testkit::Line, &daidalos_testkit::Size)>()
                .iter()
            {
                if *k != Kind::Wall {
                    continue;
                }
                for p in [l.start, l.end] {
                    for a in 0..2 {
                        lo[a] = lo[a].min(p[a]);
                        hi[a] = hi[a].max(p[a]);
                    }
                    lo[2] = lo[2].min(p[2]);
                    hi[2] = hi[2].max(p[2] + s.0[2]);
                }
            }
            if !lo[0].is_finite() {
                return fail("壁がありません。min と max(\"x,y,z\" m)で領域を指定してください");
            }
            (lo, hi)
        }
    };
    if (0..3).any(|k| hi[k] <= lo[k]) {
        return fail("max は min より大きくしてください");
    }
    let cell = num(cx, "cell").unwrap_or(2.0);
    if cell <= 0.0 {
        return fail("cell は正の値です");
    }
    let id = match domain(cx.doc()) {
        Some((i, _)) => i,
        None => cx.create(None, "解析領域", "解析領域", None)?,
    };
    let old = domain(cx.doc()).map(|d| d.1);
    cx.set(
        id,
        CfdDomain {
            min: lo,
            max: hi,
            cell,
            quantity: old.as_ref().map_or("speed".into(), |d| d.quantity.clone()),
            slice_z: old.as_ref().map_or(1.5, |d| d.slice_z),
            stream: old.is_some_and(|d| d.stream),
        },
    )?;
    let n: Vec<usize> = (0..3)
        .map(|k| ((hi[k] - lo[k]) / cell).round().max(1.0) as usize)
        .collect();
    Ok(
        json!({"message": format!("解析領域 {:.1}×{:.1}×{:.1} m、格子 {cell} m({}×{}×{} = {} セル)",
        hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2], n[0], n[1], n[2], n.iter().product::<usize>())}),
    )
}

fn bc(cx: &mut Exec) -> R {
    if flag(cx, "auto").unwrap_or(false) {
        // 設備の吹出口・排気口から作る(今ある境界条件は置き換える)
        let t_sup = num(cx, "supply_temp").unwrap_or(20.0);
        let mut terms: Vec<(ElementId, daidalos_mep::Terminal)> = cx
            .doc()
            .query::<(&ElementId, &daidalos_mep::Terminal)>()
            .iter()
            .map(|(i, t)| (*i, t.clone()))
            .collect();
        terms.sort_by_key(|t| t.0);
        for i in ids::<BoundaryCondition>(cx.doc()) {
            cx.despawn(i)?;
        }
        let (mut ns, mut ne) = (0, 0);
        for (i, t) in terms {
            let (role, dir) = match t.role.as_str() {
                "supply" => ("supply", [0.0, 0.0, -1.0]),
                "return" | "exhaust" | "fan" => ("exhaust", [0.0, 0.0, 1.0]),
                _ => continue,
            };
            let label = cx
                .doc()
                .get::<Name>(i)
                .map_or_else(|| format!("{role} {}", i.0), |n| n.0.clone());
            let id = cx.create(None, &format!("境界条件 {label}"), "境界条件", None)?;
            cx.set(
                id,
                BoundaryCondition {
                    role: role.into(),
                    label,
                    at: t.at,
                    size: [1.0, 1.0, 0.0],
                    dir,
                    flow: t.flow,
                    temp: t_sup,
                },
            )?;
            if role == "supply" { ns += 1 } else { ne += 1 }
        }
        if ns + ne == 0 {
            return fail("設備の吹出口・排気口(mep.terminal)がありません");
        }
        return Ok(json!({"message": format!("設備から境界条件を設定: 給気 {ns}・排気 {ne}(給気温度 {t_sup} ℃)")}));
    }
    let role = text(cx, "role").unwrap_or_else(|| "supply".into());
    if !["supply", "exhaust"].contains(&role.as_str()) {
        return fail("role は supply(給気)か exhaust(排気)です");
    }
    let at = [num(cx, "x"), num(cx, "y"), num(cx, "z")];
    let [Some(x), Some(y), Some(z)] = at else {
        return fail("位置 x・y・z(m)が必要です(設備から作るなら auto を true に)");
    };
    let flow = num(cx, "flow").unwrap_or(0.0);
    if flow <= 0.0 {
        return fail("flow(風量 m³/h)は正の値です");
    }
    let size = [
        num(cx, "w").unwrap_or(1.0),
        num(cx, "d").unwrap_or(1.0),
        num(cx, "h").unwrap_or(0.0),
    ];
    let dir = match text(cx, "dir") {
        Some(s) => point(&s)?,
        None => [0.0, 0.0, if role == "supply" { -1.0 } else { 1.0 }],
    };
    let label = text(cx, "label").unwrap_or_else(|| {
        format!(
            "{} {}",
            if role == "supply" { "給気" } else { "排気" },
            ids::<BoundaryCondition>(cx.doc()).len() + 1
        )
    });
    let id = cx.create(None, &format!("境界条件 {label}"), "境界条件", None)?;
    let temp = num(cx, "temp").unwrap_or(20.0);
    cx.set(
        id,
        BoundaryCondition {
            role: role.clone(),
            label: label.clone(),
            at: [x, y, z],
            size,
            dir,
            flow,
            temp,
        },
    )?;
    Ok(
        json!({"message": format!("{label}: {} {flow:.0} m³/h{}", if role == "supply" { "給気" } else { "排気" }, if role == "supply" { format!("、{temp} ℃") } else { String::new() }), "id": id.0}),
    )
}

fn heat(cx: &mut Exec) -> R {
    if let (Some(x), Some(y), Some(z), Some(kw)) = (num(cx, "x"), num(cx, "y"), num(cx, "z"), num(cx, "kw")) {
        let size = [
            num(cx, "w").unwrap_or(1.0),
            num(cx, "d").unwrap_or(1.0),
            num(cx, "h").unwrap_or(1.0),
        ];
        let id = cx.create(None, "発熱源", "発熱源", None)?;
        cx.set(
            id,
            HeatSource {
                kw,
                at: [x, y, z],
                size,
            },
        )?;
        return Ok(json!({"message": format!("発熱源 {kw} kW を ({x}, {y}, {z}) に置きました"), "id": id.0}));
    }
    // 工場の設備の消費電力 × 発熱率
    let factor = num(cx, "factor").unwrap_or(0.6);
    for i in ids::<HeatSource>(cx.doc()) {
        cx.despawn(i)?;
    }
    let (mut n, mut total) = (0, 0.0);
    for (i, c, s) in equipment_boxes(cx.doc()) {
        let Some(kw) = daidalos_elec::rated_kw(cx.doc(), i) else {
            continue;
        };
        let name = cx.doc().get::<Name>(i).map_or_else(String::new, |n| n.0.clone());
        let id = cx.create(None, &format!("発熱 {name}"), "発熱源", None)?;
        cx.set(
            id,
            HeatSource {
                kw: kw * factor,
                at: c,
                size: s,
            },
        )?;
        n += 1;
        total += kw * factor;
    }
    if n == 0 {
        return fail("消費電力のわかる設備がありません(カタログの設備を置いてください)");
    }
    Ok(json!({"message": format!("設備 {n} 台の発熱を設定(消費電力 × {factor}、計 {total:.0} kW)")}))
}

fn mesh(cx: &mut Exec) -> R {
    let (id, mut d) = need_domain(cx.doc())?;
    if let Some(c) = num(cx, "cell") {
        if c <= 0.0 {
            return fail("cell は正の値です");
        }
        d.cell = c;
        cx.set(id, d)?;
    }
    match build(cx.doc()) {
        Ok(m) => Ok(
            json!({"message": format!("格子 {}×{}×{} = {} セル(流体 {}・障害物 {}・給気 {} 面・排気 {} 面)、間隔 {} m",
            m.n[0], m.n[1], m.n[2], m.flags.len(), m.fluid(), m.solid(),
            m.inlets.iter().map(|p| p.cells.len()).sum::<usize>(), m.outlets.iter().map(|p| p.cells.len()).sum::<usize>(), m.cell)}),
        ),
        Err(e) => fail(e),
    }
}

fn run(cx: &mut Exec) -> R {
    let m = build(cx.doc()).map_err(CommandError::Failed)?;
    let steps = num(cx, "steps").unwrap_or(3000.0).clamp(100.0, 200_000.0) as usize;
    let run = solve(&m, steps, &|_| {});
    if run.diverged {
        return fail("計算が発散しました。格子を粗く(cfd.mesh の cell を大きく)するか、風量を下げてください");
    }
    let (id, _) = need_domain(cx.doc())?;
    let r = run.result.clone();
    let (umax, tmax) = (
        (0..r.flags.len())
            .filter(|&i| r.flags[i] == 0)
            .map(|i| r.speed(i))
            .fold(0.0, f32::max),
        r.temp.iter().copied().fold(f32::MIN, f32::max),
    );
    let msg = format!(
        "解析完了: {} ステップ({:.0} 秒相当)、{:.1} 秒で計算。最大風速 {umax:.2} m/s、最高温度 {tmax:.1} ℃、残差 {:.1e}({})",
        r.steps,
        r.physical_s,
        r.seconds,
        r.residual.last().copied().unwrap_or(0.0),
        if r.converged { "収束" } else { "打ち切り" }
    );
    cx.set(id, run.result)?;
    for ((pid, mut p), (sp, tp)) in m.probes.into_iter().zip(run.series) {
        p.speed = sp;
        p.temp = tp;
        cx.set(pid, p)?;
    }
    Ok(
        json!({"message": msg, "view": "cfd:contour", "steps": r.steps, "converged": r.converged, "umax": umax, "tmax": tmax}),
    )
}

fn contour(cx: &mut Exec) -> R {
    let (id, mut d) = need_domain(cx.doc())?;
    // 何も指定しなければ風速と温度を切り替える
    if text(cx, "quantity").is_none() && num(cx, "z").is_none() {
        d.quantity = if d.quantity == "speed" {
            "temp".into()
        } else {
            "speed".into()
        };
    }
    if let Some(q) = text(cx, "quantity") {
        if !["speed", "temp"].contains(&q.as_str()) {
            return fail("quantity は speed(風速)か temp(温度)です");
        }
        d.quantity = q;
    }
    if let Some(z) = num(cx, "z") {
        if z < d.min[2] || z > d.max[2] {
            return fail(format!("断面の高さは {:.1}〜{:.1} m の範囲です", d.min[2], d.max[2]));
        }
        d.slice_z = z;
    }
    let msg = format!(
        "断面コンター: Z = {:.1} m、{}",
        d.slice_z,
        if d.quantity == "speed" { "風速" } else { "温度" }
    );
    cx.set(id, d)?;
    if result(cx.doc()).is_none() {
        return Ok(json!({"message": format!("{msg}(まだ解析していません: cfd.run)"), "view": "cfd:contour"}));
    }
    Ok(json!({"message": msg, "view": "cfd:contour"}))
}

fn probe(cx: &mut Exec) -> R {
    let (Some(x), Some(y), Some(z)) = (num(cx, "x"), num(cx, "y"), num(cx, "z")) else {
        return fail("位置 x・y・z(m)が必要です");
    };
    let n = ids::<CfdProbe>(cx.doc()).len() + 1;
    let name = text(cx, "name").unwrap_or_else(|| format!("P{n}"));
    let id = cx.create(None, &format!("プローブ {name}"), "プローブ", None)?;
    let (mut sp, mut tp) = (vec![], vec![]);
    let mut msg = format!("プローブ {name} を ({x}, {y}, {z}) に置きました");
    if let Some((_, r)) = result(cx.doc())
        && let Some(c) = r.cell_of([x, y, z])
    {
        sp.push(r.speed(c));
        tp.push(r.temp[c]);
        msg = format!("{msg}: {:.2} m/s、{:.1} ℃", r.speed(c), r.temp[c]);
    }
    cx.set(
        id,
        CfdProbe {
            name,
            at: [x, y, z],
            speed: sp,
            temp: tp,
        },
    )?;
    Ok(json!({"message": msg, "id": id.0}))
}
