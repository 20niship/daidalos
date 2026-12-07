//! 汎用の編集コマンド(`core.move`・`core.copy`・`core.array`・`core.mirror`・`core.delete`・`core.select.by`)。
//! 結果の `select` は、操作後に選ぶ要素の ID(UI が選択に反映する)。

use daidalos_command::{CommandError, Exec};
use daidalos_core::components::{Category, Kind, Level, Name};
use daidalos_core::edit::{self, Xf};
use daidalos_core::{Document, ElementId};
use serde_json::{Value, json};

pub const COMMANDS: [&str; 6] = [
    "core.move",
    "core.copy",
    "core.array",
    "core.mirror",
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
    if command == "core.array" {
        return array(cx, selection);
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
            let vertical = cx.args().get("axis").and_then(Value::as_str) != Some("y");
            let at = cx.args().get("at").and_then(Value::as_f64).unwrap_or(0.0);
            let keep = cx.args().get("copy").and_then(Value::as_bool).unwrap_or(true);
            let tx = cx.edit()?;
            let xf = Xf::Mirror { vertical, at };
            for &i in selection {
                if keep {
                    made.push(edit::duplicate(tx, i, Some(&xf))?);
                } else {
                    edit::transform(tx, i, &xf)?;
                }
            }
            format!("{} 要素を鏡像", selection.len())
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
