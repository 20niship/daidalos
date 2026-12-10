//! 継手(曲がり・径違い・分岐の当て材)。ダクト・配管の区間の端点がつながる所から作る。
//! 継手は区間とは別の要素(`Kind::Equipment` + [`Fitting`])で、系統の長さ・風量・圧損の集計には入らない。
//! 曲がりの両側の区間は `Trim` で縮め、継手の円弧チューブとつなぐ。形状は [`spec`]、IFC は IfcDuctFitting / IfcPipeFitting。

use std::collections::BTreeMap;
use std::sync::Arc;

use daidalos_command::{CommandError, Exec};
use daidalos_core::components::Kind;
use daidalos_core::{Document, ElementId};
use daidalos_geom::bend::{Station, bend_arc, tube};
use daidalos_geom::{Affine, MeshBuilder, MeshKey, Spec};
use daidalos_testkit::{Diameter, Line, Size, System, Trim};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use daidalos_core::bevy_ecs;
use daidalos_core::bevy_ecs::component::Component;

type V3 = [f64; 3];
type R = Result<Value, CommandError>;

/// 継手 1 個。`kind` は elbow(曲がり)・reducer(径違い)・tee(分岐の当て材)。
/// elbow は `a`=進入側の接点・`b`=折れ点・`c`=退出側の接点、reducer は `a`→`c` を `w,h`→`w2,h2` で結ぶ、tee は `a`→`c` の当て材
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Fitting {
    pub kind: String,
    pub a: V3,
    pub b: V3,
    pub c: V3,
    pub round: bool,
    pub w: f64,
    pub h: f64,
    pub w2: f64,
    pub h2: f64,
}

/// [`spec`] が読む component
pub const GEOM_INPUTS: [&str; 1] = ["Fitting"];

/// 5 mm 刻みの整数(最小 1)
fn q5(v: f64) -> i64 {
    ((v * 200.0).round() as i64).max(1)
}

fn unit3(v: V3) -> V3 {
    let l = dotp(v, v).sqrt().max(1e-12);
    v.map(|x| x / l)
}

fn cross3(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// 継手の形状。正規形(局所座標)のメッシュを寸法・角度を量子化した鍵で共有し、位置と向きは変換で置く。
/// 寸法は 5 mm・曲がり角は 5°・曲率半径比は 0.25 刻みに丸めるので、曲がりの出口は実際の位置から数 mm〜1 cm ずれることがある。
/// 矩形の向きは直線のダクトと同じ(幅が水平、高さが鉛直)。曲がりの面が鉛直に近いときは幅と高さを入れ替えて作る
pub fn spec(doc: &Document, id: ElementId) -> Option<Spec> {
    let f = doc.get::<Fitting>(id)?;
    let (round, w, h) = (f.round, q5(f.w), if f.round { q5(f.w) } else { q5(f.h) });
    let (d0, d1) = (unit3(sub3(f.b, f.a)), unit3(sub3(f.c, f.b)));
    let th = (dotp(d0, d1)).clamp(-1.0, 1.0).acos();
    if f.kind == "elbow" && (5f64.to_radians()..=175f64.to_radians()).contains(&th) {
        let n = unit3(cross3(d0, d1));
        // 面が水平に近ければ幅は面内、鉛直に近ければ面の法線方向
        let swap = !round && n[2].abs() < 0.5;
        let (w, h) = if swap { (h, w) } else { (w, h) };
        let s = w.max(if round { 0 } else { h }) as f64 * 0.005;
        let t = dist(f.a, f.b);
        let ratio = t / (th / 2.0).tan() / s;
        let (deg, rho) = (
            (th.to_degrees() / 5.0).round() as i64 * 5,
            ((ratio * 4.0).round() as i64).max(1),
        );
        let key = MeshKey::of(&("elbow", round, w, h, deg, rho));
        let (xb, yb) = (unit3([0, 1, 2].map(|k| d0[k] + d1[k])), unit3(sub3(d1, d0)));
        let transform = Affine::from_axes(xb, yb, cross3(xb, yb), f.b);
        let build = move || {
            let (half, r) = ((deg as f64).to_radians() / 2.0, rho as f64 / 4.0 * s);
            let t = r * half.tan();
            let (e0, e1) = (
                [-t * half.cos(), t * half.sin(), 0.0],
                [t * half.cos(), t * half.sin(), 0.0],
            );
            let st: Vec<Station> = bend_arc(e0, [0.0; 3], e1, 10.0)
                .into_iter()
                .map(|at| Station {
                    at,
                    w: w as f64 * 0.005,
                    h: h as f64 * 0.005,
                })
                .collect();
            tube(&st, round)
        };
        return Some(Spec::Instance {
            key,
            build: MeshBuilder(Arc::new(build)),
            transform,
        });
    }
    // 径違い・分岐の当て材: x 方向の単位長のチューブを a→c の長さに伸ばして置く(局所 y が水平、z が上)
    let (w2, h2) = if round {
        (q5(f.w2), q5(f.w2))
    } else {
        (q5(f.w2), q5(f.h2))
    };
    let (len, x) = (dist(f.a, f.c), unit3(sub3(f.c, f.a)));
    let y = if cross3([0.0, 0.0, 1.0], x).iter().map(|v| v * v).sum::<f64>() > 1e-6 {
        unit3(cross3([0.0, 0.0, 1.0], x))
    } else {
        [1.0, 0.0, 0.0]
    };
    let mut transform = Affine::from_axes(x, y, unit3(cross3(x, y)), f.a);
    for row in &mut transform.0 {
        row[0] *= len;
    }
    let key = MeshKey::of(&("tube", round, w, h, w2, h2));
    let build = move || {
        let q = |v: i64| v as f64 * 0.005;
        let st = [
            Station {
                at: [0.0; 3],
                w: q(w),
                h: q(h),
            },
            Station {
                at: [1.0, 0.0, 0.0],
                w: q(w2),
                h: q(h2),
            },
        ];
        tube(&st, round)
    };
    Some(Spec::Instance {
        key,
        build: MeshBuilder(Arc::new(build)),
        transform,
    })
}

fn sub3(a: V3, b: V3) -> V3 {
    [0, 1, 2].map(|k| a[k] - b[k])
}

pub(crate) struct Seg {
    pub id: ElementId,
    pub kind: Kind,
    pub a: V3,
    pub b: V3,
    pub w: f64,
    pub h: f64,
    pub round: bool,
    pub sys: String,
}

impl Seg {
    fn len(&self) -> f64 {
        dist(self.a, self.b)
    }
    /// 代表寸法(円は直径、矩形は長辺)
    fn size(&self) -> f64 {
        if self.round { self.w } else { self.w.max(self.h) }
    }
}

fn dist(a: V3, b: V3) -> f64 {
    (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f64>().sqrt()
}
fn dir(from: V3, to: V3) -> V3 {
    let l = dist(from, to).max(1e-12);
    std::array::from_fn(|k| (to[k] - from[k]) / l)
}
fn dotp(a: V3, b: V3) -> f64 {
    (0..3).map(|k| a[k] * b[k]).sum()
}
fn along(p: V3, d: V3, s: f64) -> V3 {
    std::array::from_fn(|k| p[k] + d[k] * s)
}
fn key(p: V3) -> (i64, i64, i64) {
    (
        (p[0] * 1e3).round() as i64,
        (p[1] * 1e3).round() as i64,
        (p[2] * 1e3).round() as i64,
    )
}

fn segs(doc: &Document, system: Option<&str>) -> Vec<Seg> {
    let mut v: Vec<Seg> = doc
        .query::<(&ElementId, &Kind, &Line, &System)>()
        .iter()
        .filter(|(_, k, _, s)| matches!(**k, Kind::Duct | Kind::Pipe) && system.is_none_or(|x| x == s.0))
        .filter_map(|(i, k, l, s)| {
            let (w, h, round) = match (doc.get::<Diameter>(*i), doc.get::<Size>(*i)) {
                (Some(d), _) => (d.0, d.0, true),
                (None, Some(z)) => (z.0[0], z.0[2], false),
                _ => return None,
            };
            Some(Seg {
                id: *i,
                kind: *k,
                a: l.start,
                b: l.end,
                w,
                h,
                round,
                sys: s.0.clone(),
            })
        })
        .collect();
    v.sort_by_key(|s| s.id);
    v
}

/// 継手の生成計画(要素は作らない): 継手の一覧と、各区間の両端の縮め代
pub(crate) struct Plan {
    pub fittings: Vec<(Fitting, Kind, String, f64)>,
    pub trims: BTreeMap<ElementId, [f64; 2]>,
}

pub(crate) fn plan(segs: &[Seg]) -> Plan {
    let mut nodes: BTreeMap<(i64, i64, i64), Vec<(usize, usize)>> = BTreeMap::new();
    for (i, s) in segs.iter().enumerate() {
        nodes.entry(key(s.a)).or_default().push((i, 0));
        nodes.entry(key(s.b)).or_default().push((i, 1));
    }
    let mut out = Plan {
        fittings: Vec::new(),
        trims: BTreeMap::new(),
    };
    for ends in nodes.values() {
        let at = |(i, e): (usize, usize)| if e == 0 { segs[i].a } else { segs[i].b };
        let far = |(i, e): (usize, usize)| if e == 0 { segs[i].b } else { segs[i].a };
        let node = at(ends[0]);
        // 同じ系統・同じ種類の区間だけを継手でつなぐ
        let same = ends
            .iter()
            .all(|x| segs[x.0].sys == segs[ends[0].0].sys && segs[x.0].kind == segs[ends[0].0].kind);
        if !same {
            continue;
        }
        let (kind, sys) = (segs[ends[0].0].kind, segs[ends[0].0].sys.clone());
        let mk = |kind_s: &str, a: V3, b: V3, c: V3, s0: &Seg, s1: &Seg| Fitting {
            kind: kind_s.into(),
            a,
            b,
            c,
            round: s0.round,
            w: s0.w,
            h: s0.h,
            w2: s1.w,
            h2: s1.h,
        };
        match ends.len() {
            2 => {
                let (e0, e1) = (ends[0], ends[1]);
                if e0.0 == e1.0 {
                    continue;
                }
                let (s0, s1) = (&segs[e0.0], &segs[e1.0]);
                let (d0, d1) = (dir(node, far(e0)), dir(node, far(e1)));
                let th = (-dotp(d0, d1)).clamp(-1.0, 1.0).acos();
                if (5f64.to_radians()..=175f64.to_radians()).contains(&th) {
                    // 曲率半径 1.5 倍径。接線長 = R·tan(θ/2)。区間の 40% より長くしない(両端で合計 80% まで)
                    let t = (1.5 * s0.size() * (th / 2.0).tan())
                        .min(s0.len() * 0.4)
                        .min(s1.len() * 0.4);
                    let (p0, p1) = (along(node, d0, t), along(node, d1, t));
                    out.fittings
                        .push((mk("elbow", p0, node, p1, s0, s1), kind, sys.clone(), th.to_degrees()));
                    for e in [e0, e1] {
                        out.trims.entry(segs[e.0].id).or_default()[e.1] = t;
                    }
                } else if th < 5f64.to_radians() {
                    // 直線上で寸法が変わる所は径違い(区間の端から端へ、短い段で結ぶ)
                    let sz = |s: &Seg| (s.w, s.h);
                    if (sz(s0).0 - sz(s1).0).abs() > 1e-4 || (sz(s0).1 - sz(s1).1).abs() > 1e-4 {
                        let l = (1.0 * s0.size().max(s1.size())).min(s0.len() * 0.4).min(s1.len() * 0.4);
                        // ここでは区間の向き(s0→s1)に並べる
                        let (a, c) = (along(node, d0, l), along(node, d1, l));
                        out.fittings
                            .push((mk("reducer", a, node, c, s0, s1), kind, sys.clone(), 0.0));
                        for e in [e0, e1] {
                            out.trims.entry(segs[e.0].id).or_default()[e.1] = l;
                        }
                    }
                }
            }
            n if n >= 3 => {
                // 3 本以上: いちばん一直線に近い 2 本の上に当て材(寸法 1.1 倍)を置く
                let mut best = (f64::INFINITY, ends[0], ends[1]);
                for i in 0..ends.len() {
                    for j in i + 1..ends.len() {
                        let c = dotp(dir(node, far(ends[i])), dir(node, far(ends[j])));
                        if c < best.0 {
                            best = (c, ends[i], ends[j]);
                        }
                    }
                }
                let (s0, s1) = (&segs[best.1.0], &segs[best.2.0]);
                let l = (0.6 * s0.size()).max(0.12).min(s0.len() * 0.4).min(s1.len() * 0.4);
                let (a, c) = (
                    along(node, dir(node, far(best.1)), l / 2.0),
                    along(node, dir(node, far(best.2)), l / 2.0),
                );
                let mut f = mk("tee", a, node, c, s0, s0);
                (f.w, f.h, f.w2, f.h2) = (s0.w * 1.1, s0.h * 1.1, s0.w * 1.1, s0.h * 1.1);
                out.fittings.push((f, kind, sys.clone(), 0.0));
            }
            _ => {}
        }
    }
    out
}

/// `mep.fittings`: 系統(省略で全系統)の継手を作り直す。既存の継手と縮め代はいったん消す
pub fn fittings(cx: &mut Exec<'_>) -> R {
    let system = cx
        .args()
        .get("system")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(String::from);
    let old: Vec<ElementId> = cx
        .doc()
        .query::<(&ElementId, &Fitting, Option<&System>)>()
        .iter()
        .filter(|(_, _, s)| system.as_deref().is_none_or(|x| s.is_some_and(|s| s.0 == x)))
        .map(|(i, _, _)| *i)
        .collect();
    for id in old {
        cx.despawn(id)?;
    }
    let all = segs(cx.doc(), system.as_deref());
    for s in &all {
        if cx.doc().get::<Trim>(s.id).is_some() {
            cx.set(s.id, Trim([0.0, 0.0]))?;
        }
    }
    let p = plan(&all);
    for (id, t) in &p.trims {
        cx.set(*id, Trim(*t))?;
    }
    let (mut elbows, mut reducers, mut tees) = (0, 0, 0);
    for (f, kind, sys, angle) in &p.fittings {
        match f.kind.as_str() {
            "elbow" => elbows += 1,
            "reducer" => reducers += 1,
            _ => tees += 1,
        }
        create_fitting(cx, f, *kind, sys, *angle)?;
    }
    Ok(json!({
        "message": format!("継手を作成: エルボ {elbows}・径違い {reducers}・分岐 {tees}(区間 {} 本)", all.len()),
        "elbows": elbows, "reducers": reducers, "tees": tees,
    }))
}

/// 継手 1 個の要素を作る(`mep.fittings` と `mep.move` などの局所の作り直しで共通)
pub(crate) fn create_fitting(
    cx: &mut Exec<'_>,
    f: &Fitting,
    kind: Kind,
    sys: &str,
    angle: f64,
) -> Result<ElementId, CommandError> {
    let (cat, class, name) = match (&kind, f.kind.as_str()) {
        (&Kind::Duct, "elbow") => ("ダクト継手", "IFCDUCTFITTING", "ダクトエルボ"),
        (&Kind::Duct, "reducer") => ("ダクト継手", "IFCDUCTFITTING", "ダクト径違い"),
        (&Kind::Duct, _) => ("ダクト継手", "IFCDUCTFITTING", "ダクト分岐"),
        (_, "elbow") => ("配管継手", "IFCPIPEFITTING", "配管エルボ"),
        (_, "reducer") => ("配管継手", "IFCPIPEFITTING", "配管レジューサ"),
        _ => ("配管継手", "IFCPIPEFITTING", "配管ティー"),
    };
    let predefined = match f.kind.as_str() {
        "elbow" => "BEND",
        "reducer" => "TRANSITION",
        _ => "JUNCTION",
    };
    let id = cx.create(Some(Kind::Equipment), &format!("{name} {sys}"), cat, None)?;
    cx.set(id, f.clone())?;
    cx.set(id, System(sys.to_string()))?;
    cx.set(
        id,
        daidalos_io::IfcType {
            class: class.into(),
            predefined: predefined.into(),
        },
    )?;
    let mut m = BTreeMap::new();
    m.insert("FittingClass".to_string(), f.kind.clone());
    m.insert("System".into(), sys.to_string());
    m.insert(
        "Size".into(),
        if f.round {
            format!("φ{:.0}", f.w * 1e3)
        } else {
            format!("{:.0}x{:.0}", f.w * 1e3, f.h * 1e3)
        },
    );
    if f.kind == "elbow" {
        m.insert("Angle".into(), format!("{angle:.0}"));
    }
    if f.kind == "reducer" {
        m.insert(
            "SizeTo".into(),
            if f.round {
                format!("φ{:.0}", f.w2 * 1e3)
            } else {
                format!("{:.0}x{:.0}", f.w2 * 1e3, f.h2 * 1e3)
            },
        );
    }
    cx.set(id, daidalos_io::IfcProps(m))?;
    Ok(id)
}

/// 継手の個数(種類別)。集計・テスト用
pub fn counts(doc: &Document) -> BTreeMap<String, usize> {
    let mut m = BTreeMap::new();
    for f in doc.query::<&Fitting>().iter() {
        *m.entry(f.kind.clone()).or_default() += 1;
    }
    m
}
