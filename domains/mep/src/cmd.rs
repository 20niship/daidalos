//! `mep.*` コマンド。書き込みは `plugin.toml` の `permissions.write` に宣言した component だけ。
//! 図面を切り替える `mep.system` は結果に `"view": "mep:system"` を返す(ビューアがもう一度呼ぶと平面図に戻す)。

use daidalos_command::{CommandError, Exec, Handler};
use daidalos_contrib::NativePlugin;
use daidalos_core::components::Kind;
use daidalos_core::{Document, ElementId};
use daidalos_geom::{Aabb, Geometry};
use daidalos_testkit::{Diameter, Line, Size, System};
use serde_json::{Value, json};

use crate::net::*;
use crate::phys::*;
use crate::route::{Opts, route};
use crate::{DuctCalc, HvacLoad, Load, MepClash, Terminal, hvac};

pub const COMMANDS: [&str; 18] = [
    "mep.move",
    "mep.tap",
    "mep.connect",
    "mep.disconnect",
    "mep.rotate",
    "mep.select.connected",
    "mep.connections",
    "mep.fixture",
    "mep.fittings",
    "mep.duct",
    "mep.pipe",
    "mep.terminal",
    "mep.size",
    "mep.pressure",
    "mep.load",
    "mep.route",
    "mep.clash",
    "mep.system",
];

type R = Result<Value, CommandError>;

fn fail<T>(msg: impl Into<String>) -> Result<T, CommandError> {
    Err(CommandError::Failed(msg.into()))
}

/// `selection` は画面の選択(`ids` を省略したときの対象)
#[derive(Default)]
pub struct Mep {
    selection: Option<std::sync::Arc<std::sync::Mutex<Vec<ElementId>>>>,
}

impl Mep {
    pub fn new(selection: std::sync::Arc<std::sync::Mutex<Vec<ElementId>>>) -> Self {
        Self {
            selection: Some(selection),
        }
    }
}

impl NativePlugin for Mep {}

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

/// `"x,y,z"`(m)
fn point(s: &str) -> Result<[f64; 3], CommandError> {
    let v: Vec<f64> = s.split(',').filter_map(|t| t.trim().parse().ok()).collect();
    match v[..] {
        [x, y, z] => Ok([x, y, z]),
        _ => fail(format!("点 {s:?} は \"x,y,z\"(m)の形で渡してください")),
    }
}

fn dist(a: [f64; 3], b: [f64; 3]) -> f64 {
    (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f64>().sqrt()
}

impl Handler for Mep {
    fn call(&self, command: &str, cx: &mut Exec<'_>) -> R {
        let sel = self
            .selection
            .as_ref()
            .map(|s| s.lock().expect("lock").clone())
            .unwrap_or_default();
        match command {
            "mep.move" => crate::mv::run(cx, &sel, false),
            "mep.tap" => crate::mv::tap(cx, &sel),
            "mep.connect" => crate::mv::connect(cx, &sel),
            "mep.disconnect" => crate::mv::disconnect(cx, &sel),
            "mep.rotate" => crate::mv::run(cx, &sel, true),
            "mep.select.connected" => crate::mv::select_connected(cx, &sel),
            "mep.connections" => crate::mv::connections(cx, &sel),
            "mep.fixture" => fixture(cx),
            "mep.fittings" => crate::fitting::fittings(cx),
            "mep.duct" => duct(cx),
            "mep.pipe" => pipe(cx),
            "mep.terminal" => terminal(cx),
            "mep.size" => size(cx),
            "mep.pressure" => pressure(cx),
            "mep.load" => load(cx),
            "mep.route" => route_cmd(cx),
            "mep.clash" => clash(cx),
            "mep.system" => {
                let ss = systems(cx.doc());
                if ss.is_empty() {
                    return fail("系統がありません(ダクトか機器を置いてください)");
                }
                let t: Vec<String> = ss
                    .iter()
                    .map(|s| {
                        let a = analyze(cx.doc(), s);
                        format!("{s}({} 区間・{:.0} m³/h)", a.rows.len(), a.flow)
                    })
                    .collect();
                Ok(json!({"message": format!("系統図: {}", t.join(" / ")), "view": "mep:system"}))
            }
            _ => Err(CommandError::NotImplemented(command.into())),
        }
    }
}

/// 器具・機器の寸法 幅 × 奥行 × 高さ(m)、取付高さ(m)、カテゴリ
fn fixture_spec(kind: &str) -> Option<([f64; 3], f64, &'static str, &'static str)> {
    Some(match kind {
        "kitchen" => ([2.55, 0.65, 0.85], 0.0, "衛生器具", "キッチン"),
        "basin" => ([0.75, 0.55, 0.85], 0.0, "衛生器具", "洗面台"),
        "toilet" => ([0.4, 0.7, 0.8], 0.0, "衛生器具", "便器"),
        "bath" => ([1.6, 1.6, 2.2], 0.0, "衛生器具", "ユニットバス"),
        "washer" => ([0.64, 0.6, 1.0], 0.0, "衛生器具", "洗濯機"),
        "heater" => ([0.75, 0.45, 1.9], 0.0, "給湯機器", "給湯器(ヒートポンプ貯湯)"),
        "aircon" => ([0.8, 0.25, 0.3], 2.0, "空調機器", "エアコン室内機"),
        "outdoor" => ([0.8, 0.3, 0.6], 0.0, "空調機器", "エアコン室外機"),
        "hex" => ([0.9, 0.5, 0.3], 0.0, "空調機器", "全熱交換換気ユニット"),
        _ => return None,
    })
}

/// 衛生器具・空調機器を置く(箱で表す。`Equipment` として置くので 3D・IFC・積算に出る)
fn fixture(cx: &mut Exec) -> R {
    let Some(kind) = text(cx, "kind") else {
        return fail("kind が必要です(kitchen / basin / toilet / bath / washer / heater / aircon / outdoor / hex)");
    };
    let Some((size, mount, cat, label)) = fixture_spec(&kind) else {
        return fail(format!(
            "kind {kind} は kitchen / basin / toilet / bath / washer / heater / aircon / outdoor / hex のどれかです"
        ));
    };
    let (Some(x), Some(y)) = (num(cx, "x"), num(cx, "y")) else {
        return fail("x・y(m)が必要です");
    };
    let lv = text(cx, "level");
    let (lid, lz) = cx
        .doc()
        .query::<(
            &ElementId,
            &Kind,
            &daidalos_core::components::Name,
            &daidalos_core::components::Elevation,
        )>()
        .iter()
        .filter(|(_, k, n, _)| **k == Kind::Level && lv.as_ref().is_none_or(|l| *l == n.0))
        .map(|(i, _, _, e)| (*i, e.0))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .ok_or_else(|| CommandError::Failed("レベルがありません(level の名前を確かめてください)".into()))?;
    let z = lz + num(cx, "z").unwrap_or(mount);
    let rot = num(cx, "rot").unwrap_or(0.0).to_radians();
    let tag = text(cx, "name").unwrap_or_else(|| {
        let n = cx
            .doc()
            .query::<&daidalos_factory::Equipment>()
            .iter()
            .filter(|e| e.catalog_id == format!("fixture-{kind}"))
            .count()
            + 1;
        format!("{label} #{n}")
    });
    let id = cx.create(Some(Kind::Equipment), &tag, cat, Some(lid))?;
    cx.set(
        id,
        daidalos_core::components::Transform {
            translation: [x, y, z],
            rotation_z: rot,
        },
    )?;
    cx.set(
        id,
        daidalos_factory::Equipment {
            catalog_id: format!("fixture-{kind}"),
            tag: tag.clone(),
            size,
        },
    )?;
    if let Some(s) = text(cx, "system") {
        cx.set(id, System(s))?;
    }
    Ok(json!({"message": format!("{tag} を ({x:.2}, {y:.2}, {z:.2}) に配置"), "id": id.0}))
}

fn duct(cx: &mut Exec) -> R {
    let (Some(a), Some(b)) = (text(cx, "start"), text(cx, "end")) else {
        return fail("start と end(\"x,y,z\" m)が必要です");
    };
    let (p0, p1) = (point(&a)?, point(&b)?);
    if dist(p0, p1) < 0.05 {
        return fail("始点と終点が同じです");
    }
    let sys = text(cx, "system").unwrap_or_else(|| "SA-1".into());
    let dia = num(cx, "diameter").filter(|d| *d > 0.0);
    let (w, h) = (num(cx, "width").unwrap_or(600.0), num(cx, "height").unwrap_or(400.0));
    let n = cx
        .doc()
        .query::<(&Kind, &System)>()
        .iter()
        .filter(|(k, s)| **k == Kind::Duct && s.0 == sys)
        .count()
        + 1;
    let name = text(cx, "name").unwrap_or_else(|| format!("ダクト {sys} #{n}"));
    let id = cx.create(Some(Kind::Duct), &name, "ダクト", None)?;
    cx.set(id, Line { start: p0, end: p1 })?;
    cx.set(id, System(sys.clone()))?;
    let size = match dia {
        Some(d) => {
            cx.set(id, Diameter(d / 1e3))?;
            format!("φ{d:.0}")
        }
        None => {
            cx.set(id, Size([w / 1e3, 0.1, h / 1e3]))?;
            format!("{w:.0}×{h:.0}")
        }
    };
    Ok(json!({"message": format!("{name}({size}、{:.1} m、{sys})を配置", dist(p0, p1)), "id": id.0}))
}

fn pipe(cx: &mut Exec) -> R {
    let (Some(a), Some(b)) = (text(cx, "start"), text(cx, "end")) else {
        return fail("start と end(\"x,y,z\" m)が必要です");
    };
    let (p0, p1) = (point(&a)?, point(&b)?);
    if dist(p0, p1) < 0.05 {
        return fail("始点と終点が同じです");
    }
    let sys = text(cx, "system").unwrap_or_else(|| "冷却水".into());
    let d = num(cx, "diameter").unwrap_or(80.0);
    let name = text(cx, "name").unwrap_or_else(|| format!("{sys} {d:.0}A"));
    // 住宅の系統は系統ごとのカテゴリ(色・表示の切り替え単位)にする
    let cat = match sys.as_str() {
        "給水" => "給水管",
        "給湯" => "給湯管",
        "排水" => "排水管",
        "冷媒" => "冷媒管",
        _ => "配管",
    };
    let id = cx.create(Some(Kind::Pipe), &name, cat, None)?;
    cx.set(id, Line { start: p0, end: p1 })?;
    cx.set(id, Diameter(d / 1e3))?;
    cx.set(id, System(sys.clone()))?;
    Ok(json!({"message": format!("配管 {name}({:.1} m、{sys})を配置", dist(p0, p1)), "id": id.0}))
}

fn terminal(cx: &mut Exec) -> R {
    let role = text(cx, "role").unwrap_or_else(|| "supply".into());
    let at = match (num(cx, "x"), num(cx, "y"), num(cx, "z")) {
        (Some(x), Some(y), Some(z)) => [x, y, z],
        _ => return fail("x・y・z(m)が必要です"),
    };
    let sys = text(cx, "system").unwrap_or_else(|| "SA-1".into());
    // 同じ系統のダクトの端が 1 m 以内にあれば、そこへ寄せる
    let mut at = at;
    let ends: Vec<[f64; 3]> = segs(cx.doc(), &sys).iter().flat_map(|s| [s.a, s.b]).collect();
    if let Some(e) = ends
        .iter()
        .min_by(|a, b| dist(**a, at).total_cmp(&dist(**b, at)))
        .filter(|e| dist(**e, at) <= 1.0)
    {
        at = *e;
    }
    let flow = num(cx, "flow").unwrap_or(0.0);
    let esp = num(cx, "esp").unwrap_or(if role == "ahu" || role == "fan" { 400.0 } else { 0.0 });
    let n = cx.doc().query::<&Terminal>().iter().filter(|t| t.role == role).count() + 1;
    let default = match role.as_str() {
        "ahu" => format!("AHU-{n}"),
        "fan" => format!("FAN-{n}"),
        "return" => format!("吸込口 {sys} #{n}"),
        "exhaust" => format!("排気口 {sys} #{n}"),
        _ => format!("吹出口 {sys} #{n}"),
    };
    let name = text(cx, "name").unwrap_or(default);
    let cat = if role == "ahu" || role == "fan" {
        "機器"
    } else {
        "吹出口・吸込口"
    };
    let id = cx.create(None, &name, cat, None)?;
    cx.set(
        id,
        Terminal {
            role: role.clone(),
            flow,
            at,
            esp,
        },
    )?;
    cx.set(id, System(sys.clone()))?;
    Ok(
        json!({"message": format!("{name}({role}、{flow:.0} m³/h、{sys})を ({:.1}, {:.1}, {:.1}) に配置", at[0], at[1], at[2]), "id": id.0}),
    )
}

fn limits(cx: &Exec) -> Limits {
    let d = Limits::default();
    Limits {
        rate: num(cx, "friction").unwrap_or(d.rate),
        max_velocity: num(cx, "max_velocity").unwrap_or(d.max_velocity),
        max_aspect: num(cx, "max_aspect").unwrap_or(d.max_aspect),
        max_height: num(cx, "max_height").map_or(d.max_height, |h| h / 1e3),
    }
}

fn target_systems(cx: &Exec) -> Vec<String> {
    match text(cx, "system") {
        Some(s) => vec![s],
        None => systems(cx.doc())
            .into_iter()
            .filter(|s| !segs(cx.doc(), s).is_empty())
            .collect(),
    }
}

fn size(cx: &mut Exec) -> R {
    let lim = limits(cx);
    let shape = text(cx, "shape").unwrap_or_else(|| "keep".into());
    let mut done = Vec::new();
    for sys in target_systems(cx) {
        let mut net = build(cx.doc(), &sys);
        if net.root.is_none() {
            if !net.segs.is_empty() {
                return fail(format!(
                    "{sys}: 機器(AHU・ファン)がダクトにつながっていません。mep.terminal で機器を置いてください"
                ));
            }
            continue;
        }
        let mut changed = 0;
        for e in net.edges.clone() {
            let s = &mut net.segs[e.seg];
            let q = e.flow / 3600.0;
            if q <= 0.0 {
                continue;
            }
            let round = match shape.as_str() {
                "round" => true,
                "rect" => false,
                _ => s.round,
            };
            if round {
                let d = size_round(q, &lim);
                s.w = d;
                s.h = d;
                s.round = true;
                cx.set(s.id, Diameter(d))?;
            } else {
                let (w, h) = size_rect(q, &lim);
                s.w = w;
                s.h = h;
                if s.round {
                    cx.set_value(s.id, "Diameter", None)?;
                }
                s.round = false;
                cx.set(s.id, Size([w, 0.1, h]))?;
            }
            changed += 1;
        }
        let a = analyze_net(net);
        for r in &a.rows {
            cx.set(r.id, calc(r))?;
        }
        let vmax = a.rows.iter().map(|r| r.velocity).fold(0.0, f64::max);
        done.push(format!(
            "{sys}: {changed} 区間(最大風速 {vmax:.1} m/s、最遠経路 {:.0} Pa)",
            a.path_dp
        ));
    }
    if done.is_empty() {
        return fail("サイズを決める系統がありません(ダクトと機器・吹出口を置いてください)");
    }
    Ok(
        json!({"message": format!("ダクトサイズ(等摩擦法 {} Pa/m、風速 {} m/s 以下、辺の比 {} 以下): {}", lim.rate, lim.max_velocity, lim.max_aspect, done.join(" / "))}),
    )
}

fn calc(r: &Row) -> DuctCalc {
    DuctCalc {
        no: r.no as u32,
        flow: r.flow,
        size: r.size.clone(),
        velocity: r.velocity,
        dp_friction: r.dp_f,
        dp_local: r.dp_l,
    }
}

fn pressure(cx: &mut Exec) -> R {
    let mut out = Vec::new();
    let mut worst_ok = true;
    for sys in target_systems(cx) {
        let a = analyze(cx.doc(), &sys);
        if a.net.root.is_none() {
            continue;
        }
        for r in &a.rows {
            cx.set(r.id, calc(r))?;
        }
        let (f, l): (f64, f64) = a
            .path
            .iter()
            .map(|k| (a.rows[*k].dp_f, a.rows[*k].dp_l))
            .fold((0.0, 0.0), |s, x| (s.0 + x.0, s.1 + x.1));
        let end = a.path_end.map_or("—".into(), |i| name_of(cx.doc(), i));
        let ok = a.esp_avail <= 0.0 || a.esp_avail >= a.esp_req;
        worst_ok &= ok;
        out.push(format!(
            "{sys}: 最遠経路 {end} まで {:.0} Pa(直管 {f:.0} + 継手 {l:.0} + 吹出口 {:.0})、必要機外静圧 {:.0} Pa{}",
            a.path_dp,
            a.path_dp - f - l,
            a.esp_req,
            if a.esp_avail > 0.0 {
                format!("(機器 {:.0} Pa: {})", a.esp_avail, if ok { "OK" } else { "不足" })
            } else {
                String::new()
            }
        ));
    }
    if out.is_empty() {
        return fail("圧損を計算する系統がありません(機器につながったダクトが要ります)");
    }
    Ok(json!({"message": format!("静圧計算: {}", out.join(" / ")), "ok": worst_ok}))
}

fn load(cx: &mut Exec) -> R {
    let d = Load::default();
    let p = Load {
        t_out: num(cx, "t_out").unwrap_or(d.t_out),
        t_in: num(cx, "t_in").unwrap_or(d.t_in),
        u_wall: num(cx, "u_wall").unwrap_or(d.u_wall),
        u_roof: num(cx, "u_roof").unwrap_or(d.u_roof),
        use_factor: num(cx, "use_factor").unwrap_or(d.use_factor),
        light: num(cx, "light").unwrap_or(d.light),
        ach: num(cx, "ach").unwrap_or(d.ach),
        supply_dt: num(cx, "supply_dt").unwrap_or(d.supply_dt),
    };
    let Some(r) = hvac(cx.doc(), &p) else {
        return fail("柱が見つからないので床面積を取れません");
    };
    let id = match cx.doc().query::<(&ElementId, &HvacLoad)>().iter().map(|x| *x.0).max() {
        Some(i) => i,
        None => cx.create(None, "空調負荷", "空調", None)?,
    };
    let msg = format!(
        "空調負荷: 床 {:.0} m²。顕熱 {:.0} kW(外皮 {:.0}・設備 {:.0}・照明 {:.0}・人体 {:.0}・外気 {:.0})、潜熱 {:.0} kW、全熱 {:.0} kW。必要風量 {:.0} m³/h(給気温度差 {} K)",
        r.area,
        r.sens_kw,
        r.envelope_kw,
        r.equipment_kw,
        r.light_kw,
        r.people_kw,
        r.vent_sens_kw,
        r.vent_lat_kw,
        r.total_kw,
        r.flow_m3h,
        p.supply_dt
    );
    let out = json!({"message": msg, "sens_kw": r.sens_kw, "total_kw": r.total_kw, "flow_m3h": r.flow_m3h, "equipment_kw": r.equipment_kw});
    cx.set(id, r)?;
    Ok(out)
}

/// 経路探索で避ける障害物: 構造・設備・配管・他の系統のダクト
fn obstacles(doc: &Document, system: &str) -> Vec<Aabb> {
    doc.query::<(&ElementId, &Kind, &Geometry)>()
        .iter()
        .filter(|(i, k, _)| match k {
            Kind::Equipment => doc.get::<crate::Fitting>(**i).is_none(),
            Kind::Beam | Kind::Column | Kind::Brace | Kind::Wall | Kind::Pipe => true,
            Kind::Duct => doc.get::<System>(**i).is_none_or(|s| s.0 != system),
            _ => false,
        })
        .map(|(_, _, g)| g.bounds)
        .collect()
}

fn route_cmd(cx: &mut Exec) -> R {
    let sys = text(cx, "system").unwrap_or_else(|| "SA-1".into());
    let (w, h) = (num(cx, "width").unwrap_or(600.0), num(cx, "height").unwrap_or(400.0));
    let cell = num(cx, "cell").unwrap_or(0.5);
    let obs = obstacles(cx.doc(), &sys);
    let mut jobs: Vec<([f64; 3], [f64; 3], Option<ElementId>)> = Vec::new();
    match (text(cx, "start"), text(cx, "end")) {
        (Some(a), Some(b)) => jobs.push((point(&a)?, point(&b)?, None)),
        (None, None) => {
            let net = build(cx.doc(), &sys);
            let mut starts: Vec<[f64; 3]> = net.nodes.clone();
            let src = cx
                .doc()
                .query::<(&ElementId, &Terminal, &System)>()
                .iter()
                .filter(|(_, t, s)| s.0 == sys && is_source(&t.role))
                .map(|(_, t, _)| t.at)
                .next()
                .ok_or_else(|| CommandError::Failed(format!("{sys}: 機器(AHU・ファン)がありません")))?;
            if starts.is_empty() {
                starts.push(src);
            }
            let mut targets: Vec<(ElementId, Terminal)> = cx
                .doc()
                .query::<(&ElementId, &Terminal, &System)>()
                .iter()
                .filter(|(i, t, s)| s.0 == sys && !is_source(&t.role) && !net.terms.iter().any(|x| x.0 == **i))
                .map(|(i, t, _)| (*i, t.clone()))
                .collect();
            targets.sort_by_key(|t| t.0);
            for (id, t) in targets {
                let s = *starts
                    .iter()
                    .min_by(|a, b| dist(**a, t.at).total_cmp(&dist(**b, t.at)))
                    .expect("空でない");
                jobs.push((s, t.at, Some(id)));
                starts.push(t.at);
            }
        }
        _ => return fail("from と to は両方指定するか、両方省略してください(省略すると機器から未接続の吹出口へ)"),
    }
    if jobs.is_empty() {
        return Ok(json!("つながっていない吹出口はありません"));
    }
    let (mut ducts, mut total) = (0, 0.0);
    let mut msgs = Vec::new();
    let mut n = segs(cx.doc(), &sys).len();
    for (from, to, term) in jobs {
        let z = (
            num(cx, "z_min").unwrap_or(from[2].min(to[2]) - 2.0),
            num(cx, "z_max").unwrap_or(from[2].max(to[2]) + 0.5),
        );
        let o = Opts {
            cell,
            clearance: w.max(h) / 2e3 + 0.1,
            z,
        };
        let r = route(&obs, from, to, &o).map_err(|e| CommandError::Failed(format!("{sys}: {e}")))?;
        for p in r.points.windows(2) {
            n += 1;
            let name = format!("ダクト {sys} #{n}");
            let id = cx.create(Some(Kind::Duct), &name, "ダクト", None)?;
            cx.set(id, Line { start: p[0], end: p[1] })?;
            cx.set(id, System(sys.clone()))?;
            cx.set(id, Size([w / 1e3, 0.1, h / 1e3]))?;
            ducts += 1;
        }
        total += r.length;
        if let (Some(tid), Some(end)) = (term, r.points.last())
            && let Some(mut t) = cx.doc().get::<Terminal>(tid).cloned()
        {
            t.at = *end;
            cx.set(tid, t)?;
        }
        msgs.push(format!("曲がり {} 回・{:.1} m", r.bends, r.length));
    }
    Ok(
        json!({"message": format!("{sys}: 自動ルーティング(格子 {cell} m、障害物 {} 件を回避)でダクト {ducts} 区間・計 {total:.1} m({})", obs.len(), msgs.join(" / ")), "ducts": ducts, "length": total}),
    )
}

/// 干渉 1 件
#[derive(Clone, Debug)]
pub struct Hit {
    pub a: ElementId,
    pub b: ElementId,
    pub depth_mm: f64,
    pub at: [f64; 3],
}

/// ダクト・配管と構造(梁・柱・ブレース)の干渉。外接箱どうしの重なりのうち一番浅い方向の量(mm)を深さとする
pub fn clashes(doc: &Document, tol_mm: f64) -> Vec<Hit> {
    let mut mep: Vec<(ElementId, Aabb)> = Vec::new();
    let mut st: Vec<(ElementId, Aabb)> = Vec::new();
    for (i, k, g) in doc.query::<(&ElementId, &Kind, &Geometry)>().iter() {
        match k {
            Kind::Duct | Kind::Pipe => mep.push((*i, g.bounds)),
            Kind::Beam | Kind::Column | Kind::Brace => st.push((*i, g.bounds)),
            _ => {}
        }
    }
    mep.sort_by_key(|x| x.0);
    st.sort_by_key(|x| x.0);
    let mut out = Vec::new();
    for (a, ba) in &mep {
        for (b, bb) in &st {
            let o: Vec<f64> = (0..3)
                .map(|k| ba.max[k].min(bb.max[k]) - ba.min[k].max(bb.min[k]))
                .collect();
            let depth = o.iter().copied().fold(f64::INFINITY, f64::min) * 1e3;
            if depth > tol_mm {
                out.push(Hit {
                    a: *a,
                    b: *b,
                    depth_mm: depth,
                    at: std::array::from_fn(|k| (ba.max[k].min(bb.max[k]) + ba.min[k].max(bb.min[k])) / 2.0),
                });
            }
        }
    }
    out
}

fn clash(cx: &mut Exec) -> R {
    if let (Some(state), Some(target)) = (text(cx, "state"), num(cx, "target")) {
        let id = ElementId(target as u64);
        let Some(mut c) = cx.doc().get::<MepClash>(id).cloned() else {
            return fail(format!("干渉 {target} がありません"));
        };
        if !["新規", "確認済み", "解決"].contains(&state.as_str()) {
            return fail("state は 新規 / 確認済み / 解決 のどれかです");
        }
        c.state = state.clone();
        cx.set(id, c)?;
        return Ok(json!(format!("干渉 {target} を{state}にしました")));
    }
    let tol = num(cx, "tol_mm").unwrap_or(5.0);
    let hits = clashes(cx.doc(), tol);
    let old: Vec<(ElementId, MepClash)> = cx
        .doc()
        .query::<(&ElementId, &MepClash)>()
        .iter()
        .map(|(i, c)| (*i, c.clone()))
        .collect();
    let (mut new, mut kept) = (0, 0);
    for h in &hits {
        match old.iter().find(|(_, c)| (c.a, c.b) == (h.a.0, h.b.0)) {
            Some((id, c)) => {
                kept += 1;
                let mut c = c.clone();
                c.depth_mm = h.depth_mm;
                c.at = h.at;
                if c.state == "解決" {
                    c.state = "新規".into();
                }
                cx.set(*id, c)?;
            }
            None => {
                new += 1;
                let nm = format!("干渉 {} × {}", name_of(cx.doc(), h.a), name_of(cx.doc(), h.b));
                let id = cx.create(None, &nm, "干渉", None)?;
                cx.set(
                    id,
                    MepClash {
                        a: h.a.0,
                        b: h.b.0,
                        depth_mm: h.depth_mm,
                        at: h.at,
                        state: "新規".into(),
                    },
                )?;
            }
        }
    }
    let mut resolved = 0;
    for (id, c) in &old {
        if c.state != "解決" && !hits.iter().any(|h| (h.a.0, h.b.0) == (c.a, c.b)) {
            let mut c = c.clone();
            c.state = "解決".into();
            cx.set(*id, c)?;
            resolved += 1;
        }
    }
    Ok(json!({
        "message": format!("干渉 {} 件(ダクト・配管 × 構造。新規 {new}、継続 {kept}、解決 {resolved})。許容 {tol} mm", hits.len()),
        "count": hits.len(), "new": new,
    }))
}
