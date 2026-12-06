//! `cam.*` コマンド。工程を足すたびに工具経路を作って確かめ、作れなければ元に戻す。

use daidalos_command::{CommandError, Exec, Handler};
use daidalos_contrib::NativePlugin;
use serde_json::{Value, json};

use crate::model::*;
use crate::{Post, plan_of};
use daidalos_mech::{Feature, Part, part_of};

pub const COMMANDS: [&str; 10] = [
    "cam.setup",
    "cam.tool",
    "cam.face",
    "cam.contour",
    "cam.pocket",
    "cam.drill",
    "cam.delete",
    "cam.sim",
    "cam.post",
    "cam.sheet",
];

type R = Result<Value, CommandError>;

fn fail<T>(msg: impl Into<String>) -> Result<T, CommandError> {
    Err(CommandError::Failed(msg.into()))
}

#[derive(Default)]
pub struct Cam;

impl NativePlugin for Cam {}

fn text(cx: &Exec, k: &str) -> Option<String> {
    cx.args()
        .get(k)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
}

fn num(cx: &Exec, k: &str) -> Option<f64> {
    cx.args().get(k).and_then(Value::as_f64)
}

fn flag(cx: &Exec, k: &str) -> Option<bool> {
    cx.args().get(k).and_then(Value::as_bool)
}

fn need_job(cx: &Exec) -> Result<(daidalos_core::ElementId, CamJob), CommandError> {
    job_of(cx.doc()).map_or_else(|| fail("段取りがありません(cam.setup)"), Ok)
}

fn secs_text(s: f64) -> String {
    format!("{}:{:02}", (s / 60.0) as u32, (s % 60.0) as u32)
}

/// 工程を足して経路を確かめ、保存する
fn add_op(cx: &mut Exec, op: impl FnOnce(&CamJob, &Plan0) -> Result<Op, String>) -> R {
    let (id, mut job) = need_job(cx)?;
    let part = cx
        .doc()
        .get::<Part>(job.part)
        .ok_or_else(|| CommandError::Failed("部品がありません".into()))?
        .clone();
    let built = daidalos_mech::build(&part);
    let p0 = Plan0 {
        part: &part,
        built: &built,
    };
    let o = op(&job, &p0).map_err(CommandError::Failed)?;
    job.ops.push(o);
    let pl = plan_of(cx.doc(), job.clone()).map_err(CommandError::Failed)?;
    let n = job.ops.len() - 1;
    let (name, label) = (job.ops[n].name.clone(), kind_label(&job.ops[n].kind));
    let total: f64 = pl.secs.iter().sum();
    cx.set(id, job)?;
    Ok(json!({
        "message": format!("工程 {name}({label})を追加。この工程 {}、全体 {}", secs_text(pl.secs[n]), secs_text(total)),
        "op": name, "seconds": pl.secs[n], "total_seconds": total, "moves": pl.paths[n].moves.len(),
    }))
}

pub struct Plan0<'a> {
    part: &'a Part,
    built: &'a daidalos_mech::Built,
}

pub fn kind_label(k: &OpKind) -> &'static str {
    match k {
        OpKind::Face { .. } => "面削り",
        OpKind::Contour { .. } => "輪郭",
        OpKind::Pocket { .. } => "ポケット",
        OpKind::Drill { .. } => "穴あけ",
    }
}

impl Plan0<'_> {
    /// 最初のカット(押し出し)から、ポケットのスケッチ・床の高さ・島(それより後に足した押し出しのスケッチ)
    fn pocket(&self) -> Option<(String, f64, Vec<String>)> {
        let p = self.part.params_map();
        let (i, f) = self
            .part
            .features
            .iter()
            .enumerate()
            .find(|(_, f)| matches!(f.f, Feature::Extrude { cut: true, .. }))?;
        let Feature::Extrude {
            sketch, depth, reverse, ..
        } = &f.f
        else {
            return None;
        };
        let top = self.built.sketches.get(sketch)?.offset;
        let d = daidalos_mech::eval(depth, &p).ok()?;
        let floor = if *reverse { top - d } else { top };
        let islands = self.part.features[i + 1..]
            .iter()
            .filter_map(|g| match &g.f {
                Feature::Extrude { sketch, cut: false, .. } => Some(sketch.clone()),
                _ => None,
            })
            .collect();
        Some((sketch.clone(), floor, islands))
    }
}

impl Handler for Cam {
    fn call(&self, command: &str, cx: &mut Exec<'_>) -> R {
        match command {
            "cam.setup" => setup(cx),
            "cam.tool" => {
                let (id, mut job) = need_job(cx)?;
                let no = cx.args().get("no").and_then(Value::as_u64).unwrap_or(0) as u32;
                if no == 0 {
                    return fail("no(工具番号 1 以上)が必要です");
                }
                let old = job.tool(no).cloned();
                let kind = text(cx, "kind")
                    .or_else(|| old.as_ref().map(|t| t.kind.clone()))
                    .unwrap_or_else(|| "end_mill".into());
                let t = Tool {
                    no,
                    name: text(cx, "name")
                        .or_else(|| old.as_ref().map(|t| t.name.clone()))
                        .unwrap_or_else(|| format!("工具 T{no}")),
                    kind,
                    dia: num(cx, "dia").or(old.as_ref().map(|t| t.dia)).unwrap_or(10.0),
                    flutes: cx
                        .args()
                        .get("flutes")
                        .and_then(Value::as_u64)
                        .map(|v| v as u32)
                        .or(old.as_ref().map(|t| t.flutes))
                        .unwrap_or(4),
                    rpm: num(cx, "rpm").or(old.as_ref().map(|t| t.rpm)).unwrap_or(3000.0),
                    feed: num(cx, "feed").or(old.as_ref().map(|t| t.feed)).unwrap_or(500.0),
                };
                let m = format!("工具 T{no} {} φ{} {:.0} rpm 送り {:.0}", t.name, t.dia, t.rpm, t.feed);
                job.tools.retain(|x| x.no != no);
                job.tools.push(t);
                job.tools.sort_by_key(|t| t.no);
                cx.set(id, job)?;
                Ok(json!({"message": m}))
            }
            "cam.face" => {
                let (tool, strategy, stepover, step_down) = (
                    cx.args().get("tool").and_then(Value::as_u64).unwrap_or(1) as u32,
                    text(cx, "strategy").unwrap_or_else(|| "zigzag".into()),
                    num(cx, "stepover").unwrap_or(0.7),
                    num(cx, "step_down").unwrap_or(2.0),
                );
                let z = num(cx, "z");
                add_op(cx, |j, p| {
                    j.tool(tool).ok_or(format!("工具 T{tool} がありません"))?;
                    Ok(Op {
                        name: j.next_op_name(),
                        tool,
                        kind: OpKind::Face {
                            strategy,
                            z: z.unwrap_or(p.built.bbox.1[2]),
                            stepover,
                            step_down,
                        },
                    })
                })
            }
            "cam.contour" => {
                let a = (
                    cx.args().get("tool").and_then(Value::as_u64).unwrap_or(2) as u32,
                    text(cx, "source"),
                    text(cx, "side").unwrap_or_else(|| "outside".into()),
                    num(cx, "bottom"),
                    flag(cx, "comp").unwrap_or(true),
                    num(cx, "step_down").unwrap_or(6.0),
                );
                add_op(cx, |j, p| {
                    j.tool(a.0).ok_or(format!("工具 T{} がありません", a.0))?;
                    Ok(Op {
                        name: j.next_op_name(),
                        tool: a.0,
                        kind: OpKind::Contour {
                            source: a.1.unwrap_or_else(|| crate::OUTLINE.into()),
                            side: a.2,
                            bottom: a.3.unwrap_or(p.built.bbox.0[2]),
                            comp: a.4,
                            step_down: a.5,
                        },
                    })
                })
            }
            "cam.pocket" => {
                let a = (
                    cx.args().get("tool").and_then(Value::as_u64).unwrap_or(2) as u32,
                    text(cx, "source"),
                    text(cx, "islands"),
                    num(cx, "floor"),
                    text(cx, "strategy").unwrap_or_else(|| "zigzag".into()),
                    num(cx, "stepover").unwrap_or(0.6),
                    num(cx, "step_down").unwrap_or(3.0),
                );
                add_op(cx, |j, p| {
                    j.tool(a.0).ok_or(format!("工具 T{} がありません", a.0))?;
                    let auto = p.pocket();
                    let source =
                        a.1.or(auto.as_ref().map(|x| x.0.clone()))
                            .ok_or("ポケットにするスケッチがありません(source)")?;
                    let islands = match a.2 {
                        Some(s) => s
                            .split(',')
                            .map(|x| x.trim().to_string())
                            .filter(|x| !x.is_empty())
                            .collect(),
                        None => auto.as_ref().map(|x| x.2.clone()).unwrap_or_default(),
                    };
                    Ok(Op {
                        name: j.next_op_name(),
                        tool: a.0,
                        kind: OpKind::Pocket {
                            source,
                            islands,
                            floor: a.3.or(auto.map(|x| x.1)).ok_or("floor(床の高さ)が必要です")?,
                            strategy: a.4,
                            stepover: a.5,
                            step_down: a.6,
                        },
                    })
                })
            }
            "cam.drill" => {
                let a = (
                    cx.args().get("tool").and_then(Value::as_u64).unwrap_or(4) as u32,
                    text(cx, "cycle"),
                    num(cx, "peck").unwrap_or(3.0),
                    num(cx, "depth").unwrap_or(1.5),
                );
                add_op(cx, |j, _| {
                    let t = j.tool(a.0).ok_or(format!("工具 T{} がありません", a.0))?;
                    let cycle =
                        a.1.unwrap_or_else(|| if t.kind == "drill" { "G83" } else { "G81" }.into());
                    Ok(Op {
                        name: j.next_op_name(),
                        tool: a.0,
                        kind: OpKind::Drill {
                            cycle,
                            peck: a.2,
                            depth: a.3,
                        },
                    })
                })
            }
            "cam.delete" => {
                let (id, mut job) = need_job(cx)?;
                let n = text(cx, "op").ok_or_else(|| CommandError::Failed("op が必要です".into()))?;
                let i = job
                    .ops
                    .iter()
                    .position(|o| o.name == n)
                    .ok_or_else(|| CommandError::Failed(format!("工程 {n} がありません")))?;
                job.ops.remove(i);
                cx.set(id, job)?;
                Ok(json!(format!("工程 {n} を削除")))
            }
            "cam.sim" => {
                let (_, job) = need_job(cx)?;
                let pl = plan_of(cx.doc(), job).map_err(CommandError::Failed)?;
                let s = pl.sim().summary();
                let ok = s.left_cells == 0 && s.over_cells == 0;
                Ok(json!({
                    "message": if ok { "シミュレーション: 削り残し・過切削なし".to_string() } else { format!("シミュレーション: 削り残し {} セル({:.0} mm³)、過切削 {} セル({:.0} mm³)", s.left_cells, s.left_mm3, s.over_cells, s.over_mm3) },
                    "left_cells": s.left_cells, "over_cells": s.over_cells, "left_mm3": s.left_mm3, "over_mm3": s.over_mm3,
                    "view": "cam:sim",
                }))
            }
            "cam.post" => {
                let (_, job) = need_job(cx)?;
                let post = match text(cx, "post") {
                    Some(p) => Post::from_dpost(
                        &std::fs::read_to_string(&p).map_err(|e| CommandError::Failed(format!("{p}: {e}")))?,
                    )
                    .map_err(CommandError::Failed)?,
                    None => Post::fanuc_0i_mf(),
                };
                let pl = plan_of(cx.doc(), job).map_err(CommandError::Failed)?;
                let nc = pl.nc(&post);
                let st = crate::check(&nc).map_err(CommandError::Failed)?;
                if let Some(p) = text(cx, "path") {
                    std::fs::write(&p, &nc).map_err(|e| CommandError::Failed(format!("{p}: {e}")))?;
                }
                Ok(
                    json!({"message": format!("NC({})を出力: {} 行、工具 {} 本、送り {} 行、穴あけサイクル {} 回", post.name, st.lines, st.tools, st.cuts, st.cycles), "lines": st.lines}),
                )
            }
            "cam.sheet" => {
                let (_, job) = need_job(cx)?;
                let pl = plan_of(cx.doc(), job).map_err(CommandError::Failed)?;
                let Some(p) = text(cx, "path") else {
                    return fail("path(書き出し先)が必要です");
                };
                if p.ends_with(".pdf") {
                    return fail("PDF の書き出しは未実装です(.html に書き出して、ブラウザから PDF に印刷できます)");
                }
                std::fs::write(&p, crate::setup_html(&pl)).map_err(|e| CommandError::Failed(format!("{p}: {e}")))?;
                Ok(json!({"message": format!("段取り指示書を {p} に書き出し(HTML)")}))
            }
            _ => Err(CommandError::NotImplemented(command.into())),
        }
    }
}

fn setup(cx: &mut Exec) -> R {
    let Some((pid, part)) = part_of(cx.doc()) else {
        return fail("部品がありません(機械設計で部品を作ってください)");
    };
    let b = daidalos_mech::build(&part);
    let (m, top) = (num(cx, "margin").unwrap_or(4.0), num(cx, "top").unwrap_or(2.0));
    let (lo, hi) = b.bbox;
    let (smin, smax) = ([lo[0] - m, lo[1] - m, lo[2]], [hi[0] + m, hi[1] + m, hi[2] + top]);
    let old = job_of(cx.doc());
    let job = CamJob {
        name: text(cx, "name").unwrap_or_else(|| part.name.clone()),
        part: pid,
        stock_min: smin,
        stock_max: smax,
        g54: [smin[0], smin[1], smax[2]],
        machine: text(cx, "machine").unwrap_or_else(|| "FANUC 0i-MF 立形マシニングセンタ".into()),
        fixture: text(cx, "fixture").unwrap_or_else(|| "機械バイス(つかみ代 10 mm)".into()),
        tools: old.as_ref().map_or_else(default_tools, |o| o.1.tools.clone()),
        ops: old.as_ref().map_or(vec![], |o| o.1.ops.clone()),
    };
    let id = match old {
        Some((id, _)) => id,
        None => cx.create(None, &job.name, "CAM", None)?,
    };
    let msg = format!(
        "素材 {:.0} × {:.0} × {:.0} mm、ワーク原点 G54 = 素材の左手前の上面角",
        smax[0] - smin[0],
        smax[1] - smin[1],
        smax[2] - smin[2]
    );
    cx.set(id, job)?;
    Ok(json!({"message": msg}))
}
