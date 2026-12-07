//! `qto.*` コマンド。どれも Undo を持たない(モデルを書き換えない)。版(`qto.price` の結果)はプラグインが保持する。

use std::sync::{Arc, Mutex};

use daidalos_command::{CommandError, Exec, Handler};
use daidalos_contrib::NativePlugin;
use daidalos_core::{Document, ElementId};
use serde_json::{Value, json};

use crate::*;

pub const COMMANDS: [&str; 4] = ["qto.take", "qto.price", "qto.compare", "qto.excel"];

struct Inner {
    master: Master,
    overhead: f64,
    /// `qto.price` で確定した版(古い順)
    versions: Vec<Estimate>,
}

/// 積算の状態(単価マスタ・諸経費率・版)。UI と共有する
#[derive(Clone)]
pub struct Qto(Arc<Mutex<Inner>>);

impl Default for Qto {
    fn default() -> Self {
        Qto(Arc::new(Mutex::new(Inner {
            master: builtin_master(),
            overhead: 0.12,
            versions: Vec::new(),
        })))
    }
}

type Over<'a> = &'a dyn Fn(ElementId) -> Option<String>;

impl Qto {
    /// 今のモデルの概算(断面を `over` で差し替えた場合の試算にも使う)
    pub fn estimate(&self, doc: &Document, over: Over) -> Estimate {
        let i = self.0.lock().expect("lock");
        price(take(doc, over), &i.master, i.overhead)
    }

    pub fn versions(&self) -> Vec<Estimate> {
        self.0.lock().expect("lock").versions.clone()
    }

    pub fn set_overhead(&self, r: f64) {
        self.0.lock().expect("lock").overhead = r;
    }
}

fn yen(v: f64) -> String {
    format!("{} 円", thousands(v))
}

impl Handler for Qto {
    fn call(&self, command: &str, cx: &mut Exec<'_>) -> Result<Value, CommandError> {
        let fail = |m: String| CommandError::Failed(m);
        let a = cx.args().clone();
        if let Some(r) = a.get("overhead").and_then(Value::as_f64) {
            self.set_overhead(r);
        }
        if let Some(p) = a.get("master").and_then(Value::as_str).filter(|p| !p.is_empty()) {
            let t = std::fs::read_to_string(p).map_err(|e| fail(format!("単価マスタ {p} を読めません: {e}")))?;
            self.0.lock().expect("lock").master = parse_master(&t).map_err(fail)?;
        }
        let e = self.estimate(cx.doc(), &|_| None);
        match command {
            "qto.take" => Ok(json!({
                "message": format!("数量を {} 項目拾いました(鉄骨 {:.1} t)", e.items.len(),
                    e.items.iter().filter(|i| i.row.work == "鉄骨").map(|i| i.row.qty).sum::<f64>() + 0.0),
                "rows": e.items.iter().map(|i| json!({"work": i.row.work, "name": i.row.name, "qty": i.row.qty, "unit": i.row.unit, "origin": i.row.origin.label()})).collect::<Vec<_>>(),
            })),
            "qto.price" => {
                let n = {
                    let mut i = self.0.lock().expect("lock");
                    i.versions.push(e.clone());
                    i.versions.len()
                };
                Ok(json!({
                    "message": format!("版 {n}: 概算工事費(税抜){}、{:.0} 円/m²({})", yen(e.total), e.per_m2(), e.master),
                    "total": e.total, "direct": e.direct, "version": n,
                    "unpriced": e.items.iter().filter(|i| i.price.is_none()).count(),
                }))
            }
            "qto.compare" => {
                let Some(old) = self.versions().pop() else {
                    return Err(fail(
                        "前回の版がありません(先に「単価を適用」で版を作ってください)".into(),
                    ));
                };
                let d = diff(&old, &e);
                let sum = e.total - old.total;
                Ok(json!({
                    "message": format!("前回の版との差: 合計 {}{}({} 項目)", if sum >= 0.0 { "+" } else { "" }, yen(sum), d.len()),
                    "delta": sum,
                    "diff": d.iter().map(|(k, q, m)| json!({"name": k, "qty": q, "amount": m})).collect::<Vec<_>>(),
                }))
            }
            "qto.excel" => {
                let path = a
                    .get("path")
                    .and_then(Value::as_str)
                    .filter(|p| !p.is_empty())
                    .unwrap_or("qto-estimate.xlsx");
                let old = self.versions().pop();
                to_xlsx(&e, old.as_ref(), path).map_err(fail)?;
                Ok(json!(format!(
                    "内訳書を {path} に出力しました({} 項目、合計 {})",
                    e.items.len(),
                    yen(e.total)
                )))
            }
            _ => Err(CommandError::NotImplemented(command.into())),
        }
    }
}

impl NativePlugin for Qto {}
