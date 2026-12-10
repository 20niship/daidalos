//! `mech.*` コマンド。すべて部品(`Part`)を書き換え、フィーチャツリーを B-rep に作って確かめる。
//! 作れない編集(拘束が矛盾・形が壊れる)は失敗にして元に戻す。

use daidalos_command::{CommandError, Exec, Handler};
use daidalos_contrib::NativePlugin;
use daidalos_core::{Document, ElementId};
use serde_json::{Value, json};

use crate::build::{Built, build};
use crate::part::{Feat, Feature, Part, template};
use crate::sketch::{Con, Sketch};

pub const COMMANDS: [&str; 24] = [
    "mech.move",
    "mech.rotate",
    "mech.new",
    "mech.param",
    "mech.sketch",
    "mech.constraint",
    "mech.extrude",
    "mech.revolve",
    "mech.rib",
    "mech.hole",
    "mech.fillet",
    "mech.chamfer",
    "mech.shell",
    "mech.pattern",
    "mech.mirror",
    "mech.suppress",
    "mech.reorder",
    "mech.rollback",
    "mech.delete",
    "mech.dpt",
    "mech.drawing",
    "mech.fea",
    "mech.step",
    "mech.info",
];

type R = Result<Value, CommandError>;

fn fail<T>(msg: impl Into<String>) -> Result<T, CommandError> {
    Err(CommandError::Failed(msg.into()))
}

#[derive(Default)]
pub struct Mech;

impl NativePlugin for Mech {}

fn text(cx: &Exec, k: &str) -> Option<String> {
    cx.args()
        .get(k)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
}

fn flag(cx: &Exec, k: &str) -> bool {
    cx.args().get(k).and_then(Value::as_bool).unwrap_or(false)
}

fn int(cx: &Exec, k: &str) -> Option<i64> {
    cx.args().get(k).and_then(Value::as_i64)
}

/// 文書の部品(最初の 1 つ)
pub fn part_of(doc: &Document) -> Option<(ElementId, Part)> {
    doc.query::<(&ElementId, &Part)>()
        .iter()
        .map(|(i, p)| (*i, p.clone()))
        .min_by_key(|(i, _)| *i)
}

fn need(cx: &Exec) -> Result<(ElementId, Part), CommandError> {
    part_of(cx.doc()).map_or_else(|| fail("部品がありません(mech.new で作ってください)"), Ok)
}

/// 部品を書き換えて作り直し、作れたら保存する
fn commit(cx: &mut Exec, id: ElementId, part: Part, msg: String) -> R {
    let b = build(&part);
    if let Some((_, e)) = &b.error {
        return fail(format!("作れませんでした(元に戻します): {e}"));
    }
    let n = part.features.len();
    cx.set(id, part)?;
    Ok(report(&msg, &b, n))
}

fn report(msg: &str, b: &Built, n: usize) -> Value {
    let cached = b.steps.iter().filter(|s| s.cached).count();
    json!({
        "message": format!("{msg}(B-rep を再計算 {} / 全 {n} フィーチャ、キャッシュ {cached})", b.recomputed),
        "recomputed": b.recomputed,
        "features": n,
        "volume_mm3": b.volume_mm3,
        "bbox": [b.bbox.0, b.bbox.1],
        "holes": b.holes.len(),
    })
}

fn push(part: &mut Part, name: Option<String>, base: &str, f: Feature) -> String {
    let name = name.unwrap_or_else(|| part.fresh(base));
    // ロールバック中に足すと、その位置に入る
    let at = part.active();
    part.features.insert(
        at,
        Feat {
            name: name.clone(),
            suppressed: false,
            f,
        },
    );
    if part.rollback.is_some() {
        part.rollback = Some(at + 1);
    }
    name
}

impl Handler for Mech {
    fn call(&self, command: &str, cx: &mut Exec<'_>) -> R {
        match command {
            "mech.new" => new(cx),
            "mech.move" => place(cx, false),
            "mech.rotate" => place(cx, true),
            "mech.param" => param(cx),
            "mech.sketch" => sketch(cx),
            "mech.constraint" => constraint(cx),
            "mech.extrude" => {
                let (id, mut part) = need(cx)?;
                let sk = text(cx, "sketch")
                    .or_else(|| part.last_sketch().map(String::from))
                    .ok_or_else(|| CommandError::Failed("スケッチがありません".into()))?;
                let cut = flag(cx, "cut");
                let n = push(
                    &mut part,
                    text(cx, "name"),
                    if cut { "カット" } else { "押し出し" },
                    Feature::Extrude {
                        sketch: sk,
                        depth: text(cx, "depth").unwrap_or_else(|| "10".into()),
                        cut,
                        reverse: flag(cx, "reverse"),
                        symmetric: flag(cx, "symmetric"),
                    },
                );
                commit(cx, id, part, format!("押し出し {n} を追加"))
            }
            "mech.revolve" => {
                let (id, mut part) = need(cx)?;
                let sk = text(cx, "sketch")
                    .or_else(|| part.last_sketch().map(String::from))
                    .ok_or_else(|| CommandError::Failed("スケッチがありません".into()))?;
                let n = push(
                    &mut part,
                    text(cx, "name"),
                    "回転",
                    Feature::Revolve {
                        sketch: sk,
                        angle: text(cx, "angle").unwrap_or_else(|| "360".into()),
                        axis: text(cx, "axis").unwrap_or_else(|| "y".into()),
                        at: text(cx, "at").unwrap_or_else(|| "0".into()),
                    },
                );
                commit(cx, id, part, format!("回転 {n} を追加"))
            }
            "mech.rib" => {
                let (id, mut part) = need(cx)?;
                let sk = text(cx, "sketch")
                    .or_else(|| part.last_sketch().map(String::from))
                    .ok_or_else(|| CommandError::Failed("スケッチがありません".into()))?;
                let n = push(
                    &mut part,
                    text(cx, "name"),
                    "リブ",
                    Feature::Rib {
                        sketch: sk,
                        thickness: text(cx, "thickness").unwrap_or_else(|| "3".into()),
                    },
                );
                commit(cx, id, part, format!("リブ {n} を追加"))
            }
            "mech.hole" => {
                let (id, mut part) = need(cx)?;
                let n = push(
                    &mut part,
                    text(cx, "name"),
                    "穴",
                    Feature::Hole {
                        z: text(cx, "z").unwrap_or_default(),
                        x: text(cx, "x").unwrap_or_else(|| "0".into()),
                        y: text(cx, "y").unwrap_or_else(|| "0".into()),
                        dia: text(cx, "dia").unwrap_or_else(|| "6".into()),
                        depth: text(cx, "depth").unwrap_or_else(|| "0".into()),
                    },
                );
                commit(cx, id, part, format!("穴 {n} を追加"))
            }
            "mech.fillet" => {
                let (id, mut part) = need(cx)?;
                let n = push(
                    &mut part,
                    text(cx, "name"),
                    "フィレット",
                    Feature::Fillet {
                        edges: text(cx, "edges").unwrap_or_else(|| "z".into()),
                        radius: text(cx, "radius").unwrap_or_else(|| "2".into()),
                    },
                );
                commit(cx, id, part, format!("フィレット {n} を追加"))
            }
            "mech.chamfer" => {
                let (id, mut part) = need(cx)?;
                let n = push(
                    &mut part,
                    text(cx, "name"),
                    "面取り",
                    Feature::Chamfer {
                        edges: text(cx, "edges").unwrap_or_else(|| "top".into()),
                        distance: text(cx, "distance").unwrap_or_else(|| "1".into()),
                    },
                );
                commit(cx, id, part, format!("面取り {n} を追加"))
            }
            "mech.shell" => {
                let (id, mut part) = need(cx)?;
                let n = push(
                    &mut part,
                    text(cx, "name"),
                    "シェル",
                    Feature::Shell {
                        thickness: text(cx, "thickness").unwrap_or_else(|| "2".into()),
                        open: text(cx, "open").unwrap_or_else(|| "top".into()),
                    },
                );
                commit(cx, id, part, format!("シェル {n} を追加"))
            }
            "mech.pattern" => {
                let (id, mut part) = need(cx)?;
                let src = text(cx, "source")
                    .or_else(|| part.features.last().map(|f| f.name.clone()))
                    .ok_or_else(|| CommandError::Failed("元のフィーチャがありません".into()))?;
                let n = push(
                    &mut part,
                    text(cx, "name"),
                    "パターン",
                    Feature::Pattern {
                        source: src,
                        nx: int(cx, "nx").unwrap_or(2).clamp(1, 50) as u32,
                        ny: int(cx, "ny").unwrap_or(1).clamp(1, 50) as u32,
                        dx: text(cx, "dx").unwrap_or_else(|| "10".into()),
                        dy: text(cx, "dy").unwrap_or_else(|| "10".into()),
                    },
                );
                commit(cx, id, part, format!("パターン {n} を追加"))
            }
            "mech.mirror" => {
                let (id, mut part) = need(cx)?;
                let src = text(cx, "source")
                    .or_else(|| part.features.last().map(|f| f.name.clone()))
                    .ok_or_else(|| CommandError::Failed("元のフィーチャがありません".into()))?;
                let n = push(
                    &mut part,
                    text(cx, "name"),
                    "ミラー",
                    Feature::Mirror {
                        source: src,
                        about: text(cx, "about").unwrap_or_else(|| "YZ".into()),
                        at: text(cx, "at").unwrap_or_else(|| "0".into()),
                    },
                );
                commit(cx, id, part, format!("ミラー {n} を追加"))
            }
            "mech.suppress" => {
                let (id, mut part) = need(cx)?;
                let name = text(cx, "feature").ok_or_else(|| CommandError::Failed("feature が必要です".into()))?;
                let i = part
                    .index(&name)
                    .ok_or_else(|| CommandError::Failed(format!("フィーチャ {name} がありません")))?;
                let off = flag(cx, "off");
                part.features[i].suppressed = !off;
                commit(
                    cx,
                    id,
                    part,
                    format!("{name} を{}", if off { "有効に戻した" } else { "抑制した" }),
                )
            }
            "mech.reorder" => {
                let (id, mut part) = need(cx)?;
                let name = text(cx, "feature").ok_or_else(|| CommandError::Failed("feature が必要です".into()))?;
                let i = part
                    .index(&name)
                    .ok_or_else(|| CommandError::Failed(format!("フィーチャ {name} がありません")))?;
                let to = int(cx, "to").unwrap_or(0).clamp(0, part.features.len() as i64 - 1) as usize;
                let f = part.features.remove(i);
                part.features.insert(to, f);
                commit(cx, id, part, format!("{name} を {} 番目へ移動", to + 1))
            }
            "mech.rollback" => {
                let (id, mut part) = need(cx)?;
                part.rollback = match text(cx, "after") {
                    None => None,
                    Some(n) => Some(
                        part.index(&n)
                            .ok_or_else(|| CommandError::Failed(format!("フィーチャ {n} がありません")))?
                            + 1,
                    ),
                };
                let m = part.rollback.map_or("パーツの終わりを最後に戻した".into(), |r| {
                    format!("パーツの終わりを {} 番目の後ろへ", r)
                });
                commit(cx, id, part, m)
            }
            "mech.delete" => {
                let (id, mut part) = need(cx)?;
                let name = text(cx, "feature").ok_or_else(|| CommandError::Failed("feature が必要です".into()))?;
                let i = part
                    .index(&name)
                    .ok_or_else(|| CommandError::Failed(format!("フィーチャ {name} がありません")))?;
                part.features.remove(i);
                if let Some(r) = part.rollback {
                    part.rollback = Some(r.min(part.features.len()));
                }
                commit(cx, id, part, format!("{name} を削除"))
            }
            "mech.dpt" => dpt(cx),
            "mech.info" => {
                let (_, part) = need(cx)?;
                let b = build(&part);
                Ok(
                    json!({"message": summary(&part, &b), "volume_mm3": b.volume_mm3, "bbox": [b.bbox.0, b.bbox.1], "holes": b.holes.len()}),
                )
            }
            "mech.drawing" => {
                let (_, part) = need(cx)?;
                let b = build(&part);
                if b.body.is_none() {
                    return fail("図面にする形状がありません");
                }
                Ok(json!({"message": "三面図(第三角法)を表示。もう一度呼ぶと元の画面に戻る", "view": "mech:drawing"}))
            }
            "mech.step" => {
                let (_, part) = need(cx)?;
                let b = build(&part);
                let Some(path) = text(cx, "path") else {
                    return fail("path(書き出し先)が必要です");
                };
                let t = b.step_text().map_err(CommandError::Failed)?;
                std::fs::write(&path, &t).map_err(|e| CommandError::Failed(format!("{path}: {e}")))?;
                Ok(
                    json!({"message": format!("STEP AP242 を {path} に書き出し({} KB)", t.len() / 1024 + 1), "bytes": t.len()}),
                )
            }
            "mech.fea" => {
                fail("応力解析(FEA)は未実装です(四面体メッシャのライセンス選定・2 次四面体の線形弾性が残っています)")
            }
            _ => Err(CommandError::NotImplemented(command.into())),
        }
    }
}

pub fn summary(part: &Part, b: &Built) -> String {
    let s = b.size();
    format!(
        "{}: {} フィーチャ、外接箱 {:.1} × {:.1} × {:.1} mm、体積 {:.0} mm³、質量 {:.1} g、穴 {} 個",
        part.name,
        part.features.len(),
        s[0],
        s[1],
        s[2],
        b.volume_mm3,
        crate::mass_g(&part.material, b.volume_mm3),
        b.holes.len()
    )
}

/// ギズモの移動・回転。部品の位置と向き(`Transform`)を書き換える。回転は中心 (cx, cy) まわりで、部品の原点も回る
fn place(cx: &mut Exec, rotate: bool) -> R {
    use daidalos_core::components::Transform;
    let (id, _) = need(cx)?;
    let num = |k: &str| cx.args().get(k).and_then(Value::as_f64);
    let mut t = cx.doc().get::<Transform>(id).copied().unwrap_or_default();
    let msg = if rotate {
        let rad = num("angle").unwrap_or(0.0).to_radians();
        let (c, s) = (rad.cos(), rad.sin());
        let (px, py) = (
            num("cx").unwrap_or(t.translation[0]),
            num("cy").unwrap_or(t.translation[1]),
        );
        let (x, y) = (t.translation[0] - px, t.translation[1] - py);
        t.translation[0] = px + x * c - y * s;
        t.translation[1] = py + x * s + y * c;
        t.rotation_z += rad;
        format!("部品を {:.1}° 回転", rad.to_degrees())
    } else {
        for (k, v) in ["dx", "dy", "dz"].iter().enumerate() {
            t.translation[k] += num(v).unwrap_or(0.0);
        }
        "部品を移動".to_string()
    };
    cx.set(id, t)?;
    Ok(json!({"message": msg, "select": [id.0]}))
}

fn new(cx: &mut Exec) -> R {
    let kind = text(cx, "template").unwrap_or_else(|| "bracket".into());
    let mut part =
        template(&kind).ok_or_else(|| CommandError::Failed(format!("ひな形 {kind} はありません(bracket・blank)")))?;
    if let Some(n) = text(cx, "name") {
        part.name = n;
    }
    let id = match part_of(cx.doc()) {
        Some((id, _)) => id,
        None => cx.create(None, &part.name, "部品", None)?,
    };
    let msg = format!("部品 {} を作成", part.name);
    let b = build(&part);
    if let Some((_, e)) = &b.error {
        return fail(format!("作れませんでした: {e}"));
    }
    let n = part.features.len();
    let m = summary(&part, &b);
    cx.set(id, part)?;
    let mut r = report(&msg, &b, n);
    r["message"] = json!(format!("{msg}。{m}"));
    r["id"] = json!(id.0);
    Ok(r)
}

fn param(cx: &mut Exec) -> R {
    let (id, mut part) = need(cx)?;
    let name = text(cx, "name").ok_or_else(|| CommandError::Failed("name が必要です".into()))?;
    let Some(v) = cx.args().get("value").and_then(Value::as_f64) else {
        return fail("value(数値)が必要です");
    };
    if !name.chars().all(|c| c.is_alphanumeric() || c == '_') || name.chars().next().is_some_and(char::is_numeric) {
        return fail("パラメータ名は英数字と _ だけです(数字で始められません)");
    }
    let old = part.params_map().get(&name).copied();
    part.set_param(&name, v);
    let msg = match old {
        Some(o) => format!("{name}: {o} → {v}"),
        None => format!("パラメータ {name} = {v} を追加"),
    };
    commit(cx, id, part, msg)
}

fn pairs(s: &str) -> Vec<(String, String)> {
    s.split_whitespace()
        .filter_map(|p| p.split_once(','))
        .map(|(x, y)| (x.into(), y.into()))
        .collect()
}

fn sketch(cx: &mut Exec) -> R {
    let (id, mut part) = need(cx)?;
    let p = part.params_map();
    let mut sk = Sketch::new(
        &text(cx, "plane").unwrap_or_else(|| "XY".into()),
        &text(cx, "offset").unwrap_or_else(|| "0".into()),
    );
    let shape = text(cx, "shape").unwrap_or_else(|| "rect".into());
    let data = text(cx, "data").ok_or_else(|| CommandError::Failed("data(図形の数値)が必要です".into()))?;
    for item in data.split(';').map(str::trim).filter(|s| !s.is_empty()) {
        let v: Vec<&str> = item.split(',').map(str::trim).collect();
        match (shape.as_str(), v.len()) {
            ("rect", 4) => sk.add_rect(&p, v[0], v[1], v[2], v[3]),
            ("rrect", 5) => sk.add_rrect(&p, v[0], v[1], v[2], v[3], v[4]),
            ("circle", 3) => sk.add_circle(&p, v[0], v[1], v[2]),
            ("poly", _) => {
                let pts = pairs(item);
                if pts.len() < 3 {
                    return fail("poly は 3 点以上({x,y x,y x,y})が必要です");
                }
                sk.add_poly(&p, &pts);
            }
            ("rect", _) => return fail("rect は x,y,幅,高さ"),
            ("rrect", _) => return fail("rrect は x,y,幅,高さ,R"),
            ("circle", _) => return fail("circle は 中心x,中心y,直径"),
            (s, _) => return fail(format!("shape {s} は rect・rrect・circle・poly のどれかです")),
        }
    }
    let name = match text(cx, "name").filter(|n| part.index(n).is_some()) {
        // 同じ名前のスケッチには図形を足す
        Some(n) => {
            let i = part.index(&n).expect("確認済み");
            let Feature::Sketch(old) = &mut part.features[i].f else {
                return fail(format!("{n} はスケッチではありません"));
            };
            let k = old.pts.len();
            let e = old.ents.len();
            old.pts.extend(sk.pts.iter().copied());
            old.ents.extend(sk.ents.iter().map(|x| shift_ent(x, k)));
            old.cons.extend(sk.cons.iter().map(|c| shift_con(c, k, e)));
            n
        }
        None => push(&mut part, text(cx, "name"), "スケッチ", Feature::Sketch(sk)),
    };
    commit(cx, id, part, format!("スケッチ {name}({shape})を更新"))
}

fn shift_ent(e: &crate::sketch::Ent, k: usize) -> crate::sketch::Ent {
    use crate::sketch::Ent::*;
    match e {
        Line(a, b) => Line(a + k, b + k),
        Arc { c, a, b } => Arc {
            c: c + k,
            a: a + k,
            b: b + k,
        },
        Circle { c, p } => Circle { c: c + k, p: p + k },
    }
}

fn shift_con(c: &Con, k: usize, e: usize) -> Con {
    match c {
        Con::Coincident(a, b) => Con::Coincident(a + k, b + k),
        Con::Horizontal(a, b) => Con::Horizontal(a + k, b + k),
        Con::Vertical(a, b) => Con::Vertical(a + k, b + k),
        Con::Parallel(a, b) => Con::Parallel(a + e, b + e),
        Con::Perpendicular(a, b) => Con::Perpendicular(a + e, b + e),
        Con::Tangent(a, b) => Con::Tangent(a + e, b + e),
        Con::Distance(a, b, v) => Con::Distance(a + k, b + k, v.clone()),
        Con::Radius(a, v) => Con::Radius(a + e, v.clone()),
        Con::Fix(a, v) => Con::Fix(a + k, v.clone()),
    }
}

fn constraint(cx: &mut Exec) -> R {
    let (id, mut part) = need(cx)?;
    let name = text(cx, "sketch")
        .or_else(|| part.last_sketch().map(String::from))
        .ok_or_else(|| CommandError::Failed("スケッチがありません".into()))?;
    let i = part
        .index(&name)
        .ok_or_else(|| CommandError::Failed(format!("スケッチ {name} がありません")))?;
    let Feature::Sketch(sk) = &mut part.features[i].f else {
        return fail(format!("{name} はスケッチではありません"));
    };
    let a = int(cx, "a").unwrap_or(0).max(0) as usize;
    let b = int(cx, "b").unwrap_or(0).max(0) as usize;
    let v = text(cx, "value");
    let ty = text(cx, "type").ok_or_else(|| CommandError::Failed("type が必要です".into()))?;
    let need_v = |v: Option<String>| v.ok_or_else(|| CommandError::Failed("value が必要です".into()));
    let c = match ty.as_str() {
        "coincident" => Con::Coincident(a, b),
        "horizontal" => Con::Horizontal(a, b),
        "vertical" => Con::Vertical(a, b),
        "parallel" => Con::Parallel(a, b),
        "perpendicular" => Con::Perpendicular(a, b),
        "tangent" => Con::Tangent(a, b),
        "distance" => Con::Distance(a, b, need_v(v)?),
        "radius" => Con::Radius(a, need_v(v)?),
        "fix" => {
            let v = need_v(v)?;
            let (x, y) = v
                .split_once(',')
                .ok_or_else(|| CommandError::Failed("fix の value は x,y".into()))?;
            Con::Fix(a, [x.trim().into(), y.trim().into()])
        }
        t => return fail(format!("拘束 {t} はありません")),
    };
    sk.cons.push(c);
    let msg = format!("スケッチ {name} に拘束 {ty} を追加");
    // 解いた点を保存して、ソルバの結果を見せる
    let p = part.params_map();
    let Feature::Sketch(sk) = &mut part.features[i].f else {
        unreachable!()
    };
    let s = sk.solve(&p).map_err(CommandError::Failed)?;
    let mut r = commit(
        cx,
        id,
        part,
        format!("{msg}(残差 {:.1e}、自由度 {})", s.residual, s.dof),
    )?;
    r["dof"] = json!(s.dof);
    Ok(r)
}

fn dpt(cx: &mut Exec) -> R {
    let path = text(cx, "path").ok_or_else(|| CommandError::Failed("path が必要です".into()))?;
    match text(cx, "op").as_deref().unwrap_or("save") {
        "save" => {
            let (_, part) = need(cx)?;
            std::fs::write(&path, part.to_dpt()).map_err(|e| CommandError::Failed(format!("{path}: {e}")))?;
            Ok(json!({"message": format!("部品 {} を {path} に保存(.dpt)", part.name)}))
        }
        "open" => {
            let s = std::fs::read_to_string(&path).map_err(|e| CommandError::Failed(format!("{path}: {e}")))?;
            let part = Part::from_dpt(&s).map_err(CommandError::Failed)?;
            let id = match part_of(cx.doc()) {
                Some((id, _)) => id,
                None => cx.create(None, &part.name, "部品", None)?,
            };
            let msg = format!("{path} を開いた");
            commit(cx, id, part, msg)
        }
        o => fail(format!("op {o} は save か open です")),
    }
}
