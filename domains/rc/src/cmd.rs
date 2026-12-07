//! `rc.*` コマンド。部材の追加(柱・梁・地下・基礎)と配筋。表示の切り替え(`rc.rebar_view`・`rc.clip`)はビューアが状態を持つ。

use daidalos_arch::SlabDef;
use daidalos_command::{CommandError, Exec, Handler};
use daidalos_contrib::NativePlugin;
use daidalos_core::components::{GridLine, Kind, Name, TypeRef};
use daidalos_core::{Document, ElementId};
use serde_json::{Value, json};

use crate::rebar::{self, Bars};
use crate::{Excavation, RcMember, kind_of};
use daidalos_rebar::{RebarGroup, RebarSet};

pub const COMMANDS: [&str; 6] = [
    "rc.column",
    "rc.beam",
    "rc.basement",
    "rc.rebar",
    "rc.rebar_view",
    "rc.clip",
];

type R = Result<Value, CommandError>;

fn fail<T>(msg: impl Into<String>) -> Result<T, CommandError> {
    Err(CommandError::Failed(msg.into()))
}

#[derive(Default)]
pub struct Rc;

impl NativePlugin for Rc {}

fn num(cx: &Exec, k: &str, d: f64) -> f64 {
    cx.args().get(k).and_then(Value::as_f64).unwrap_or(d)
}

fn text(cx: &Exec, k: &str) -> Option<String> {
    cx.args()
        .get(k)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
}

fn add(cx: &mut Exec, role: &str, name: &str, m: RcMember) -> Result<ElementId, CommandError> {
    let id = cx.create(Some(kind_of(role)), name, role, None)?;
    cx.set(id, m)?;
    Ok(id)
}

fn count(doc: &Document, role: &str) -> usize {
    doc.query::<&RcMember>().iter().filter(|m| m.role == role).count()
}

/// 通り芯の交点(x の通り芯の x 座標一覧、y の通り芯の y 座標一覧)
fn grid_xy(doc: &Document) -> (Vec<f64>, Vec<f64>) {
    let (mut xs, mut ys) = (Vec::new(), Vec::new());
    for (k, g) in doc.query::<(&Kind, &GridLine)>().iter() {
        if *k != Kind::Grid {
            continue;
        }
        if (g.start[0] - g.end[0]).abs() < 1e-9 {
            xs.push(g.start[0]);
        } else {
            ys.push(g.start[1]);
        }
    }
    xs.sort_by(f64::total_cmp);
    ys.sort_by(f64::total_cmp);
    (xs, ys)
}

impl Handler for Rc {
    fn call(&self, command: &str, cx: &mut Exec<'_>) -> R {
        match command {
            "rc.column" => column(cx),
            "rc.beam" => beam(cx),
            "rc.basement" => basement(cx),
            "rc.rebar" => rebar_all(cx),
            // 状態はビューアが持つ
            "rc.rebar_view" | "rc.clip" => Ok(Value::Null),
            _ => Err(CommandError::NotImplemented(command.into())),
        }
    }
}

fn column(cx: &mut Exec) -> R {
    let Some(at) = text(cx, "at") else {
        return fail("at(通り芯の交点。例: X1/YA、または x,y)が必要です");
    };
    let p = daidalos_struct::parse_point(cx.doc(), &at, 0.0)?;
    let (b, d) = (num(cx, "b", 0.6), num(cx, "d", 0.6));
    let (z0, z1) = (num(cx, "base", 0.0), num(cx, "top", 3.0));
    if z1 <= z0 || b <= 0.0 || d <= 0.0 {
        return fail("柱の寸法(b・d は正、top > base)を確かめてください");
    }
    let n = count(cx.doc(), "柱") + 1;
    let name = text(cx, "name").unwrap_or_else(|| format!("RC柱 {n}"));
    add(
        cx,
        "柱",
        &name,
        RcMember {
            role: "柱".into(),
            start: [p[0], p[1], z0],
            end: [p[0], p[1], z1],
            w: b,
            h: d,
            round: false,
        },
    )?;
    Ok(json!(format!("{name} を配置({b:.2}×{d:.2} m、{z0:.1}→{z1:.1} m)")))
}

fn beam(cx: &mut Exec) -> R {
    let (Some(s), Some(e)) = (text(cx, "start"), text(cx, "end")) else {
        return fail("start・end(通り芯の交点。例: X1/YA)が必要です");
    };
    let z = num(cx, "z", 3.0);
    let (b, d) = (num(cx, "b", 0.3), num(cx, "d", 0.6));
    let (s, e) = (
        daidalos_struct::parse_point(cx.doc(), &s, z)?,
        daidalos_struct::parse_point(cx.doc(), &e, z)?,
    );
    let role = if num(cx, "foundation", 0.0) > 0.0 {
        "基礎梁"
    } else {
        "梁"
    };
    let n = count(cx.doc(), role) + 1;
    let name = text(cx, "name").unwrap_or_else(|| format!("RC{role} {n}"));
    // 天端を z にそろえる
    let c = z - d / 2.0;
    add(
        cx,
        role,
        &name,
        RcMember {
            role: role.into(),
            start: [s[0], s[1], c],
            end: [e[0], e[1], c],
            w: b,
            h: d,
            round: false,
        },
    )?;
    Ok(json!(format!("{name} を配置({b:.2}×{d:.2} m、天端 {z:.2} m)")))
}

/// 地下階・基礎: 根切り、山留め、地下外壁、耐圧盤、基礎梁、杭またはパイルキャップ・独立基礎、地下柱
fn basement(cx: &mut Exec) -> R {
    let (xs, ys) = grid_xy(cx.doc());
    if xs.len() < 2 || ys.len() < 2 {
        return fail("通り芯が足りません(縦横それぞれ 2 本以上)");
    }
    let (depth, margin) = (num(cx, "depth", 3.0), num(cx, "margin", 0.8));
    let (wall_t, mat_t) = (num(cx, "wall_t", 0.3), num(cx, "mat_t", 0.6));
    let pile = text(cx, "foundation").is_none_or(|f| f == "pile");
    let (pd, pl) = (num(cx, "pile_dia", 0.6), num(cx, "pile_len", 15.0));
    if depth <= 0.0 || depth > 20.0 {
        return fail("depth は 0 より大きく 20 m 以下にしてください");
    }
    let (x0, x1, y0, y1) = (xs[0], xs[xs.len() - 1], ys[0], ys[ys.len() - 1]);
    let rect = |m: f64| vec![[x0 - m, y0 - m], [x1 + m, y0 - m], [x1 + m, y1 + m], [x0 - m, y1 + m]];
    let ex = cx.create(None, "根切り", "根切り", None)?;
    cx.set(
        ex,
        Excavation {
            outline: rect(margin),
            depth: depth + mat_t,
        },
    )?;
    let (zb, zt) = (-depth - mat_t - 0.5, 0.0);
    let mut made = 1;
    // 山留め(親杭・鋼矢板の代わりの連続壁)と地下外壁
    for (k, (a, b)) in [
        ([x0, y0], [x1, y0]),
        ([x1, y0], [x1, y1]),
        ([x1, y1], [x0, y1]),
        ([x0, y1], [x0, y0]),
    ]
    .into_iter()
    .enumerate()
    {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let l = dx.hypot(dy);
        let n = [dy / l, -dx / l];
        let off = |p: [f64; 2], m: f64, z: f64| [p[0] + n[0] * m, p[1] + n[1] * m, z];
        let sh = margin + 0.25;
        let (zc, h) = ((zb + zt) / 2.0, zt - zb);
        add(
            cx,
            "山留め",
            &format!("山留め {}", k + 1),
            RcMember {
                role: "山留め".into(),
                start: off(a, sh, zc),
                end: off(b, sh, zc),
                w: 0.5,
                h,
                round: false,
            },
        )?;
        let (zc, h) = (-depth / 2.0, depth);
        add(
            cx,
            "地下外壁",
            &format!("地下外壁 {}", k + 1),
            RcMember {
                role: "地下外壁".into(),
                start: off(a, 0.0, zc),
                end: off(b, 0.0, zc),
                w: wall_t,
                h,
                round: false,
            },
        )?;
        made += 2;
    }
    // 耐圧盤(底盤): 上端 -depth、厚さ mat_t
    let (mw, mh, cxy) = (x1 - x0, y1 - y0, [(x0 + x1) / 2.0, (y0 + y1) / 2.0]);
    let m = RcMember {
        role: "耐圧盤".into(),
        start: [cxy[0], cxy[1], -depth - mat_t],
        end: [cxy[0], cxy[1], -depth],
        w: mw,
        h: mh,
        round: false,
    };
    add(cx, "耐圧盤", "耐圧盤", m)?;
    made += 1;
    // 基礎梁: 耐圧盤の下面から立ち上がる(天端 -depth)
    let zbeam = -depth - 0.6;
    for &x in &xs {
        add(
            cx,
            "基礎梁",
            &format!("基礎梁 X{x:.1}"),
            RcMember {
                role: "基礎梁".into(),
                start: [x, y0, zbeam],
                end: [x, y1, zbeam],
                w: 0.5,
                h: 1.2,
                round: false,
            },
        )?;
        made += 1;
    }
    for &y in &ys {
        add(
            cx,
            "基礎梁",
            &format!("基礎梁 Y{y:.1}"),
            RcMember {
                role: "基礎梁".into(),
                start: [x0, y, zbeam],
                end: [x1, y, zbeam],
                w: 0.5,
                h: 1.2,
                round: false,
            },
        )?;
        made += 1;
    }
    // 柱ごとの基礎と地下柱
    for &x in &xs {
        for &y in &ys {
            let cap = if pile {
                ("パイルキャップ", 1.6, 1.0)
            } else {
                ("独立基礎", 2.2, 0.8)
            };
            let top = -depth - mat_t;
            add(
                cx,
                cap.0,
                &format!("{} {x:.1},{y:.1}", cap.0),
                RcMember {
                    role: cap.0.into(),
                    start: [x, y, top - cap.2],
                    end: [x, y, top],
                    w: cap.1,
                    h: cap.1,
                    round: false,
                },
            )?;
            if pile {
                add(
                    cx,
                    "杭",
                    &format!("杭 {x:.1},{y:.1}"),
                    RcMember {
                        role: "杭".into(),
                        start: [x, y, top - cap.2 - pl],
                        end: [x, y, top - cap.2],
                        w: pd,
                        h: pd,
                        round: true,
                    },
                )?;
                made += 1;
            }
            add(
                cx,
                "柱",
                &format!("地下柱 {x:.1},{y:.1}"),
                RcMember {
                    role: "柱".into(),
                    start: [x, y, -depth - mat_t],
                    end: [x, y, 0.0],
                    w: 0.7,
                    h: 0.7,
                    round: false,
                },
            )?;
            made += 2;
        }
    }
    Ok(json!(format!(
        "地下 {depth:.1} m を作成({} 要素: 根切り・山留め・地下外壁・耐圧盤・基礎梁・{}・地下柱)",
        made,
        if pile {
            "杭 + パイルキャップ"
        } else {
            "独立基礎"
        }
    )))
}

fn rebar_set(
    cx: &mut Exec,
    host: ElementId,
    hname: &str,
    role: &str,
    dia: f64,
    bars: Bars,
) -> Result<(), CommandError> {
    if bars.is_empty() {
        return Ok(());
    }
    let id = cx.create(Some(Kind::Rebar), &format!("{hname} {role}"), "配筋", None)?;
    cx.set(
        id,
        RebarSet {
            host,
            cover: rebar::COVER * 1000.0,
            groups: vec![RebarGroup {
                label: role.into(),
                dia: dia * 1000.0,
                pitch: 0.0,
                bars,
            }],
        },
    )
}

/// すべての RC 部材・スラブ・壁に配筋する(前の配筋は作り直す)
fn rebar_all(cx: &mut Exec) -> R {
    let old: Vec<ElementId> = cx
        .doc()
        .query::<(&ElementId, &RebarSet)>()
        .iter()
        .map(|(i, _)| *i)
        .collect();
    for i in old {
        cx.despawn(i)?;
    }
    let doc = cx.doc();
    let members: Vec<(ElementId, String, RcMember)> = doc
        .query::<(&ElementId, &Name, &RcMember)>()
        .iter()
        .map(|(i, n, m)| (*i, n.0.clone(), m.clone()))
        .collect();
    let slabs: Vec<(ElementId, String, SlabDef)> = doc
        .query::<(&ElementId, &Name, &SlabDef)>()
        .iter()
        .map(|(i, n, s)| (*i, n.0.clone(), s.clone()))
        .collect();
    // RC のタイプの壁(RC200 など)
    let walls: Vec<(ElementId, String, daidalos_arch::WallDef)> = doc
        .query::<(&ElementId, &Name, &daidalos_arch::WallDef, &TypeRef)>()
        .iter()
        .filter(|(_, _, _, t)| doc.get::<Name>(t.0).is_some_and(|n| n.0.starts_with("RC")))
        .map(|(i, n, w, _)| (*i, n.0.clone(), *w))
        .collect();
    let mut sets = 0;
    let mut kg = 0.0;
    let mut total = |b: &Bars, d: f64| kg += rebar::mass(b, d);
    let mut plan: Vec<(ElementId, String, &str, f64, Bars)> = Vec::new();
    for (id, n, m) in &members {
        match m.role.as_str() {
            "柱" => {
                let (main, hoop) =
                    rebar::column([m.start[0], m.start[1]], m.w, m.h, m.start[2], m.end[2], 0.022, 0.010);
                plan.push((*id, n.clone(), "主筋", 0.022, main));
                plan.push((*id, n.clone(), "帯筋", 0.010, hoop));
            }
            "梁" | "基礎梁" => {
                let (s, e) = (m.start, [m.end[0], m.end[1], m.end[2]]);
                let (main, stir) = rebar::beam(s, e, m.w, m.h, 0.022, 0.010);
                plan.push((*id, n.clone(), "主筋", 0.022, main));
                plan.push((*id, n.clone(), "あばら筋", 0.010, stir));
            }
            "耐圧盤" => {
                let (c, top) = ([m.start[0], m.start[1]], m.end[2]);
                let o = [
                    [c[0] - m.w / 2.0, c[1] - m.h / 2.0],
                    [c[0] + m.w / 2.0, c[1] - m.h / 2.0],
                    [c[0] + m.w / 2.0, c[1] + m.h / 2.0],
                    [c[0] - m.w / 2.0, c[1] + m.h / 2.0],
                ];
                plan.push((
                    *id,
                    n.clone(),
                    "スラブ筋",
                    0.019,
                    rebar::slab(&o, top, top - m.start[2], 0.019, 0.2),
                ));
            }
            "地下外壁" => {
                let z0 = m.start[2] - m.h / 2.0;
                let b = rebar::wall(
                    [m.start[0], m.start[1]],
                    [m.end[0], m.end[1]],
                    z0,
                    z0 + m.h,
                    m.w,
                    0.016,
                    0.2,
                );
                plan.push((*id, n.clone(), "壁筋", 0.016, b));
            }
            _ => {}
        }
    }
    for (id, n, s) in &slabs {
        let (d, pitch) = if s.thickness > 0.4 { (0.019, 0.2) } else { (0.010, 0.2) };
        plan.push((
            *id,
            n.clone(),
            "スラブ筋",
            d,
            rebar::slab(&s.outline, s.top, s.thickness, d, pitch),
        ));
    }
    for (id, n, w) in &walls {
        let b = rebar::wall(w.start, w.end, w.base, w.base + w.height, w.thickness, 0.010, 0.2);
        plan.push((*id, n.clone(), "壁筋", 0.010, b));
    }
    for (_, _, _, d, b) in &plan {
        total(b, *d);
    }
    for (id, n, role, d, b) in plan {
        rebar_set(cx, id, &n, role, d, b)?;
        sets += 1;
    }
    Ok(json!(format!("配筋を作成: {sets} 組、鉄筋 {:.2} t", kg / 1000.0)))
}
