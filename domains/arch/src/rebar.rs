//! 配筋: 基礎の底盤(ベース筋)と立上り(主筋・あばら筋・縦筋)、アンカーボルトを、かぶり・ピッチ・定着つきの実形状の鉄筋にする。
//! 1 つの要素に同じ部位の鉄筋をまとめ(`RebarSet`)、メッシュ 1 枚で描く。だから本数が多くても重くならない。

use daidalos_command::{CommandError, Exec};
use daidalos_core::components::{Kind, Level};
use daidalos_rebar::{RebarGroup, RebarSet};
use serde_json::{Value, json};

use crate::cmd::by_name;
use crate::model::{SlabDef, WallDef};

type V = daidalos_rebar::V;

/// 生成の途中の鉄筋の組(直線の鉄筋)。できあがりは共通の `daidalos_rebar::RebarGroup`
struct Grp {
    label: String,
    dia: f64,
    pitch: f64,
    lines: Vec<[V; 2]>,
}

impl From<Grp> for RebarGroup {
    fn from(g: Grp) -> RebarGroup {
        RebarGroup {
            label: g.label,
            dia: g.dia,
            pitch: g.pitch,
            bars: g.lines.into_iter().map(|l| l.to_vec()).collect(),
        }
    }
}

fn steps(from: f64, to: f64, pitch: f64) -> Vec<f64> {
    let n = ((to - from) / pitch + 1e-9).floor() as usize;
    (0..=n).map(|i| from + pitch * i as f64).collect()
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

/// ベタ基礎の底盤: 上下 2 段・縦横 2 方向のベース筋。かぶりは下面・側面とも 60 mm(既定)
fn slab_groups(s: &SlabDef, dia: f64, pitch: f64, cover: f64) -> Vec<Grp> {
    let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for p in &s.outline {
        for k in 0..2 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    let (c, d) = (cover / 1e3, dia / 1e3);
    let bottom = s.top - s.thickness;
    // 下端は下から、上端は上から、まず X 方向の筋、その内側に Y 方向の筋
    let layers = [
        ("下端 X", bottom + c + d / 2.0, 0usize),
        ("下端 Y", bottom + c + d * 1.5, 1),
        ("上端 X", s.top - c - d * 1.5, 0),
        ("上端 Y", s.top - c - d / 2.0, 1),
    ];
    layers
        .iter()
        .map(|(label, z, dir)| {
            let other = 1 - dir;
            let lines = steps(lo[*dir] + c, hi[*dir] - c, pitch / 1e3)
                .into_iter()
                .map(|t| {
                    let mut a = [0.0, 0.0, *z];
                    let mut b = a;
                    a[*dir] = t;
                    b[*dir] = t;
                    a[other] = lo[other] + c;
                    b[other] = hi[other] - c;
                    [a, b]
                })
                .collect();
            Grp {
                label: format!("ベース筋 {label}"),
                dia,
                pitch,
                lines,
            }
        })
        .collect()
}

/// 立上り: 上下の主筋(両面)、あばら筋、底盤へ定着する縦筋(曲げ上げ・曲げ下げの L 形)
fn wall_groups(w: &WallDef, dia: f64, pitch: f64, cover: f64, stirrup: f64, spitch: f64, slab_t: f64) -> Vec<Grp> {
    let l = w.length();
    let d = [(w.end[0] - w.start[0]) / l, (w.end[1] - w.start[1]) / l];
    let n = [-d[1], d[0]];
    let (c, bd, sd) = (cover / 1e3, dia / 1e3, stirrup / 1e3);
    let at = |s: f64, off: f64, z: f64| {
        [
            w.start[0] + d[0] * s + n[0] * off,
            w.start[1] + d[1] * s + n[1] * off,
            z,
        ]
    };
    let (z0, z1) = (w.base + c, w.base + w.height - c);
    // 主筋は あばら筋の内側に置く
    let off = w.thickness / 2.0 - c - sd - bd / 2.0;
    let mut main = Vec::new();
    for z in [w.base + c + sd + bd / 2.0, w.base + w.height - c - sd - bd / 2.0] {
        for o in [-off, off] {
            main.push([at(c, o, z), at(l - c, o, z)]);
        }
    }
    let half = w.thickness / 2.0 - c;
    let stirrups: Vec<[V; 2]> = steps(c + 0.05, l - c, spitch / 1e3)
        .into_iter()
        .flat_map(|s| {
            let p = [at(s, -half, z0), at(s, half, z0), at(s, half, z1), at(s, -half, z1)];
            (0..4).map(move |i| [p[i], p[(i + 1) % 4]])
        })
        .collect();
    // 縦筋: 底盤の下端筋の上まで下ろし、水平に 12d 以上(ここでは 0.25 m)折り曲げて定着する
    let toe = 0.25;
    let z_low = w.base - slab_t + c + 0.02;
    let verts: Vec<[V; 2]> = steps(0.15, l - 0.1, pitch * 2.0 / 1e3)
        .into_iter()
        .enumerate()
        .flat_map(|(i, s)| {
            let o = if i % 2 == 0 { -off + sd } else { off - sd };
            let dir = if o < 0.0 { -1.0 } else { 1.0 };
            [
                [at(s, o, w.base + w.height - c - 0.05), at(s, o, z_low)],
                [at(s, o, z_low), at(s, o + dir * toe, z_low)],
            ]
        })
        .collect();
    vec![
        Grp {
            label: "主筋(上端・下端、両面)".into(),
            dia,
            pitch: 0.0,
            lines: main,
        },
        Grp {
            label: "あばら筋".into(),
            dia: stirrup,
            pitch: spitch,
            lines: stirrups,
        },
        Grp {
            label: "縦筋(底盤へ定着、先端 L 形)".into(),
            dia,
            pitch: pitch * 2.0,
            lines: verts,
        },
    ]
}

/// アンカーボルト: 立上りの天端から 250 mm 埋め込み、土台を貫いて 20 mm 出す。両端から 300 mm、間隔は 2.0 m 以下
fn anchor_groups(w: &WallDef, dia: f64) -> Vec<Grp> {
    let l = w.length();
    let d = [(w.end[0] - w.start[0]) / l, (w.end[1] - w.start[1]) / l];
    let n = ((l - 0.6) / 2.0).ceil().max(1.0) as usize;
    let top = w.base + w.height;
    let lines = (0..=n)
        .map(|i| {
            let s = 0.3 + (l - 0.6) * i as f64 / n as f64;
            let p = [w.start[0] + d[0] * s, w.start[1] + d[1] * s];
            [[p[0], p[1], top - 0.25], [p[0], p[1], top + 0.105 + 0.02]]
        })
        .collect();
    vec![Grp {
        label: format!("アンカーボルト M{dia:.0}"),
        dia,
        pitch: 0.0,
        lines,
    }]
}

/// `arch.rebar`: 躯体(底盤・立上り)に配筋する。`kind` は base(底盤)・wall(立上り)・anchor(アンカーボルト)
pub fn command(cx: &mut Exec) -> Result<Value, CommandError> {
    let fail = |m: String| Err(CommandError::Failed(m));
    let (Some(host), Some(kind)) = (text(cx, "host"), text(cx, "kind")) else {
        return fail("host(躯体の名前)と kind(base / wall / anchor)が必要です".into());
    };
    let Some(hid) = by_name(cx.doc(), &host) else {
        return fail(format!("躯体 {host} がありません"));
    };
    let (dia, pitch) = (num(cx, "dia"), num(cx, "pitch"));
    let (groups, cover, cat) = match kind.as_str() {
        "base" => {
            let Some(s) = cx.doc().get::<SlabDef>(hid).cloned() else {
                return fail(format!("{host} は床(底盤)ではありません"));
            };
            let cover = num(cx, "cover").unwrap_or(60.0);
            (
                slab_groups(&s, dia.unwrap_or(13.0), pitch.unwrap_or(200.0), cover),
                cover,
                "配筋",
            )
        }
        "wall" => {
            let Some(w) = cx.doc().get::<WallDef>(hid).copied() else {
                return fail(format!("{host} は壁(立上り)ではありません"));
            };
            let cover = num(cx, "cover").unwrap_or(40.0);
            let t = num(cx, "slab_thickness").unwrap_or(0.15);
            (
                wall_groups(
                    &w,
                    dia.unwrap_or(13.0),
                    pitch.unwrap_or(300.0),
                    cover,
                    num(cx, "stirrup_dia").unwrap_or(10.0),
                    num(cx, "stirrup_pitch").unwrap_or(300.0),
                    t,
                ),
                cover,
                "配筋",
            )
        }
        "anchor" => {
            let Some(w) = cx.doc().get::<WallDef>(hid).copied() else {
                return fail(format!("{host} は壁(立上り)ではありません"));
            };
            (anchor_groups(&w, dia.unwrap_or(12.0)), 0.0, "アンカーボルト")
        }
        k => return fail(format!("kind {k} は base / wall / anchor のどれかです")),
    };
    if groups.iter().all(|g| g.lines.is_empty()) {
        return fail("鉄筋が 1 本も入りません(寸法・かぶりを確かめてください)".into());
    }
    let set = RebarSet {
        host: hid,
        cover,
        groups: groups.into_iter().map(RebarGroup::from).collect(),
    };
    let name =
        text(cx, "name").unwrap_or_else(|| format!("{}配筋 {host}", if kind == "anchor" { "アンカー" } else { "" }));
    let lv = cx.doc().get::<Level>(hid).map(|l| l.0);
    let (n, mass, length) = (set.count(), set.mass(), set.length());
    let id = cx.create(Some(Kind::Rebar), &name, cat, lv)?;
    cx.set(id, set)?;
    Ok(
        json!({"message": format!("{name}: {n} 本・延べ {length:.0} m・{mass:.0} kg(かぶり {cover:.0} mm)"), "id": id.0, "kg": mass}),
    )
}
