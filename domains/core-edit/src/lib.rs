//! 汎用の編集コマンド(`core.move`・`core.copy`・`core.array`・`core.mirror`・`core.delete`・`core.select.by`)。
//! 結果の `select` は、操作後に選ぶ要素の ID(UI が選択に反映する)。

use daidalos_command::{CommandError, Exec};
use daidalos_core::components::{Category, Kind, Level, Name};
use daidalos_core::edit::{self, Xf};
use daidalos_core::{Document, ElementId};
use serde_json::{Value, json};

pub const COMMANDS: [&str; 9] = [
    "core.place",
    "core.set",
    "core.move",
    "core.copy",
    "core.array",
    "core.mirror",
    "core.rotate",
    "core.delete",
    "core.select.by",
];

fn num(cx: &Exec, k: &str, d: f64) -> f64 {
    cx.args().get(k).and_then(Value::as_f64).unwrap_or(d)
}

fn int(cx: &Exec, k: &str, d: i64) -> i64 {
    cx.args().get(k).and_then(Value::as_i64).unwrap_or(d)
}

fn fail<T>(m: &str) -> Result<T, CommandError> {
    Err(CommandError::Failed(m.into()))
}

fn ids(v: &[ElementId]) -> Value {
    json!(v.iter().map(|i| i.0).collect::<Vec<_>>())
}

/// 条件に合う要素。条件は種類名・レベル名・カテゴリ(完全一致)・名前(部分一致)の AND。指定なしの条件は無視する
pub fn select_by(doc: &Document, kind: &str, level: &str, category: &str, pattern: &str) -> Vec<ElementId> {
    let lv = (!level.is_empty()).then(|| level_named(doc, level));
    let mut v: Vec<ElementId> = doc
        .elements()
        .into_iter()
        .filter(|&i| {
            (kind.is_empty() || doc.get::<Kind>(i).is_some_and(|k| format!("{k:?}") == kind))
                && lv.is_none_or(|l| l.is_some() && doc.get::<Level>(i).map(|x| x.0) == l)
                && (category.is_empty() || doc.get::<Category>(i).is_some_and(|c| c.0 == category))
                && (pattern.is_empty() || doc.get::<Name>(i).is_some_and(|n| n.0.contains(pattern)))
        })
        .collect();
    v.sort();
    v
}

fn level_named(doc: &Document, name: &str) -> Option<ElementId> {
    doc.query::<(&ElementId, &Kind, &Name)>()
        .iter()
        .find(|(_, k, n)| **k == Kind::Level && n.0 == name)
        .map(|(i, ..)| *i)
}

/// 該当するコマンドを実行する。違えば `None`
pub fn call(command: &str, cx: &mut Exec<'_>, selection: &[ElementId]) -> Option<Result<Value, CommandError>> {
    COMMANDS.contains(&command).then(|| run(command, cx, selection))
}

fn run(command: &str, cx: &mut Exec<'_>, selection: &[ElementId]) -> Result<Value, CommandError> {
    if command == "core.select.by" {
        let s = |k: &str| cx.args().get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let v = select_by(cx.doc(), &s("kind"), &s("level"), &s("category"), &s("pattern"));
        return Ok(json!({"message": format!("{} 要素を選択", v.len()), "select": ids(&v)}));
    }
    if selection.is_empty() {
        return fail("要素を選択してください");
    }
    if command == "core.set" {
        return set_field(cx, selection);
    }
    if command == "core.array" {
        return array(cx, selection);
    }
    if command == "core.place" {
        return place(cx, selection);
    }
    let d = [num(cx, "dx", 0.0), num(cx, "dy", 0.0), num(cx, "dz", 0.0)];
    let mut made = Vec::new();
    let msg = match command {
        "core.move" => {
            let tx = cx.edit()?;
            for &i in selection {
                edit::transform(tx, i, &Xf::Move(d)).map_err(CommandError::from)?;
            }
            format!("{} 要素を移動", selection.len())
        }
        "core.copy" => {
            let tx = cx.edit()?;
            for &i in selection {
                made.push(edit::duplicate(tx, i, Some(&Xf::Move(d)))?);
            }
            format!("{} 要素を複写", made.len())
        }
        "core.mirror" => {
            // 2 点(x0 y0 x1 y1)で鏡の線を決める形は、軸に平行でなくてもよい
            let pt = |k: &str| cx.args().get(k).and_then(Value::as_f64);
            let line = match (pt("x0"), pt("y0"), pt("x1"), pt("y1")) {
                (Some(x0), Some(y0), Some(x1), Some(y1)) if (x1 - x0).hypot(y1 - y0) > 1e-9 => Some(Xf::Reflect {
                    p: [x0, y0],
                    rad: (y1 - y0).atan2(x1 - x0),
                }),
                _ => None,
            };
            let vertical = cx.args().get("axis").and_then(Value::as_str) != Some("y");
            let at = cx.args().get("at").and_then(Value::as_f64).unwrap_or(0.0);
            let keep = cx.args().get("copy").and_then(Value::as_bool).unwrap_or(true);
            let tx = cx.edit()?;
            let xf = line.unwrap_or(Xf::Mirror { vertical, at });
            for &i in selection {
                if keep {
                    made.push(edit::duplicate(tx, i, Some(&xf))?);
                } else {
                    edit::transform(tx, i, &xf)?;
                }
            }
            format!("{} 要素を鏡像", selection.len())
        }
        "core.rotate" => {
            let c = [num(cx, "cx", 0.0), num(cx, "cy", 0.0)];
            let rad = num(cx, "angle", 0.0).to_radians();
            let keep = cx.args().get("copy").and_then(Value::as_bool).unwrap_or(false);
            let tx = cx.edit()?;
            let xf = Xf::Rotate { c, rad };
            for &i in selection {
                if keep {
                    made.push(edit::duplicate(tx, i, Some(&xf))?);
                } else {
                    edit::transform(tx, i, &xf)?;
                }
            }
            format!("{} 要素を {:.1}° 回転", selection.len(), rad.to_degrees())
        }
        "core.delete" => {
            let tx = cx.edit()?;
            for &i in selection {
                tx.despawn(i)?;
            }
            return Ok(json!({"message": format!("{} 要素を削除", selection.len()), "select": []}));
        }
        _ => unreachable!("COMMANDS で確認済み"),
    };
    let select = if made.is_empty() { selection.to_vec() } else { made };
    Ok(json!({"message": msg, "select": ids(&select)}))
}

/// 位置(`x`・`y`・`z` m)と向き(`rz` 度)を絶対値で置く。指定した欄だけ書き換え、`Transform` がなければ作る
fn place(cx: &mut Exec<'_>, selection: &[ElementId]) -> Result<Value, CommandError> {
    use daidalos_core::components::Transform;
    let get = |k: &str| cx.args().get(k).and_then(Value::as_f64);
    let (x, y, z, rz) = (get("x"), get("y"), get("z"), get("rz"));
    let tx = cx.edit()?;
    for &i in selection {
        let mut t = tx.doc().get::<Transform>(i).copied().unwrap_or_default();
        for (k, v) in [x, y, z].into_iter().enumerate() {
            if let Some(v) = v {
                t.translation[k] = v;
            }
        }
        if let Some(v) = rz {
            t.rotation_z = v.to_radians();
        }
        tx.set(i, t).map_err(CommandError::from)?;
    }
    Ok(json!({"message": format!("{} 要素の位置・向きを設定", selection.len()), "select": ids(selection)}))
}

/// 矩形・直方体の配列。個数は元を含む。`nx`・`ny`・`nz`(既定 1)と間隔 `dx`・`dy`・`dz`
fn array(cx: &mut Exec<'_>, selection: &[ElementId]) -> Result<Value, CommandError> {
    let (nx, ny, nz) = (
        int(cx, "nx", 1).max(1),
        int(cx, "ny", 1).max(1),
        int(cx, "nz", 1).max(1),
    );
    let d = [num(cx, "dx", 0.0), num(cx, "dy", 0.0), num(cx, "dz", 0.0)];
    if nx * ny * nz > 10_000 {
        return fail("配列の個数が多すぎます(1 万まで)");
    }
    let tx = cx.edit()?;
    let mut made = Vec::new();
    for k in 0..nz {
        for j in 0..ny {
            for i in 0..nx {
                if (i, j, k) == (0, 0, 0) {
                    continue;
                }
                let off = [d[0] * i as f64, d[1] * j as f64, d[2] * k as f64];
                for &s in selection {
                    made.push(edit::duplicate(tx, s, Some(&Xf::Move(off)))?);
                }
            }
        }
    }
    Ok(json!({"message": format!("{} 要素を配列複写", made.len()), "select": ids(&made)}))
}

/// 選択要素の component の欄(`a.b` の位置)を書き換える。値は JSON として読め、読めなければ文字列
fn set_field(cx: &mut Exec<'_>, selection: &[ElementId]) -> Result<Value, CommandError> {
    let comp = cx
        .args()
        .get("component")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let path = cx.args().get("field").and_then(Value::as_str).unwrap_or("").to_string();
    let raw = cx
        .args()
        .get("value")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    if comp.is_empty() || path.is_empty() {
        return fail("component と field が要ります");
    }
    let val: Value = serde_json::from_str(&raw)
        .ok()
        .filter(|v: &Value| !v.is_object())
        .unwrap_or_else(|| {
            // 「0.0,1.5」のような数の並びは配列にする
            let parts: Vec<f64> = raw.split(',').filter_map(|t| t.trim().parse().ok()).collect();
            if parts.len() > 1 && raw.split(',').count() == parts.len() {
                json!(parts)
            } else {
                json!(raw)
            }
        });
    let tx = cx.edit()?;
    for &id in selection {
        let Some(mut v) = tx.doc().get_value(id, &comp).map_err(CommandError::from)? else {
            continue;
        };
        let mut cur = &mut v;
        for k in path.split('.') {
            cur = cur
                .get_mut(k)
                .ok_or_else(|| CommandError::Failed(format!("{comp}.{path} がありません")))?;
        }
        // 元が数値・真偽値の欄に、同じ型の値を入れる(型違いは書き込み時の検査でも落ちる)
        *cur = match (&*cur, &val) {
            (Value::Number(_), Value::String(s)) => json!(
                s.parse::<f64>()
                    .map_err(|_| CommandError::Failed(format!("{path} は数値にしてください")))?
            ),
            _ => val.clone(),
        };
        tx.set_value(id, &comp, Some(v))?;
    }
    Ok(json!({"message": format!("{comp}.{path} を {} 要素で書き換えた", selection.len())}))
}
