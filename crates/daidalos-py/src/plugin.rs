//! `Tier::Python` のプラグイン。コマンドの実装は Python の関数で、`daidalos._host` が呼ぶ。
//!
//! ホストの責務は「読める component を Arrow の表で渡し、返ってきた書き込みを `Exec` で適用する」だけ。
//! 書き込みの権限は既存の `Exec::set_value`(manifest の `write`)が見る。

use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;

use daidalos_command::{CommandError, Exec, Handler};
use daidalos_contrib::{Loader, Manifest, NativePlugin};
use daidalos_core::{ChangeSet, Document, ElementId, Proposed, Snapshot};
use daidalos_job::{JobCtx, JobError, Output};
use pyo3::prelude::*;
use pyo3::types::PyDict;
use pyo3_arrow::PyRecordBatch;
use serde::Deserialize;
use serde_json::Value;

pub struct PyPlugin {
    pub id: String,
    /// 渡す component の名前(`*` はすべて)。`rep:Load` の形は `Load` として読む
    pub read: Vec<String>,
    /// 常にジョブで実行するコマンド
    pub jobs: HashSet<String>,
}

#[derive(Deserialize)]
struct Edit {
    id: u64,
    component: String,
    value: Value,
}

#[derive(Deserialize, Default)]
struct Reply {
    #[serde(default)]
    result: Value,
    #[serde(default)]
    edits: Vec<Edit>,
    #[serde(default)]
    label: String,
    #[serde(default)]
    log: Vec<String>,
}

impl PyPlugin {
    /// Python の関数を呼ぶ。`doc` から `read` の component を表にして渡す
    fn invoke(&self, command: &str, doc: &Document, args: &Value) -> Result<Reply, String> {
        crate::runtime::ensure()?;
        Python::attach(|py| {
            let run = || -> PyResult<Reply> {
                let tables = PyDict::new(py);
                let all = self.read.iter().any(|r| r == "*");
                let mut comps = Vec::new();
                for c in doc.components() {
                    comps.push((c.name.clone(), c.py_name.clone()));
                    let want = all
                        || matches!(c.name.as_str(), "Kind" | "Name" | "TypeRef")
                        || self.read.iter().any(|r| r.strip_prefix("rep:").unwrap_or(r) == c.name);
                    if want {
                        let b = doc.to_arrow(&c.name).map_err(crate::error::any)?;
                        tables.set_item(&c.name, PyRecordBatch::new(b).into_pyarrow(py)?)?;
                    }
                }
                let host = py.import("daidalos._host")?;
                let out: String = host
                    .call_method1("call", (&self.id, command, tables, comps, args.to_string()))?
                    .extract()?;
                serde_json::from_str(&out).map_err(crate::error::any)
            };
            run().map_err(|e| {
                // トレースバックまで出す。プラグイン作者が原因を追えるように
                let tb = py
                    .import("traceback")
                    .and_then(|t| t.call_method1("format_exception", (e.value(py),)))
                    .and_then(|l| l.extract::<Vec<String>>())
                    .map(|l| l.concat())
                    .unwrap_or_else(|_| e.to_string());
                format!("Python プラグイン {} の {command} が失敗しました:\n{tb}", self.id)
            })
        })
    }
}

impl Handler for PyPlugin {
    fn call(&self, command: &str, cx: &mut Exec<'_>) -> Result<Value, CommandError> {
        let args = cx.args().clone();
        let r = self.invoke(command, cx.doc(), &args).map_err(CommandError::Failed)?;
        for e in r.edits {
            cx.set_value(ElementId(e.id), &e.component, Some(e.value).filter(|v| !v.is_null()))?;
        }
        Ok(r.result)
    }
}

impl NativePlugin for PyPlugin {
    fn runs_as_job(&self, command: &str) -> bool {
        self.jobs.contains(command)
    }

    fn job(&self, command: &str, snapshot: &Snapshot, args: &Value, cx: &JobCtx) -> Result<Output, JobError> {
        let r = self.invoke(command, snapshot, args).map_err(JobError::Failed)?;
        for l in &r.log {
            cx.log(l.clone());
        }
        cx.progress(1.0)?;
        let mut cs = ChangeSet::new(&r.label);
        cs.entries = r
            .edits
            .into_iter()
            .map(|e| Proposed {
                id: ElementId(e.id),
                component: e.component,
                value: Some(e.value).filter(|v| !v.is_null()),
            })
            .collect();
        Ok(Output::ChangeSet(cs))
    }
}

/// `Tier::Python` のローダ。`entry = "module:attr"` の module を、プラグインのディレクトリを `sys.path` に足して import する
pub struct PyLoader;

impl Loader for PyLoader {
    fn load(&self, m: &Manifest, dir: &Path) -> Result<Arc<dyn NativePlugin>, String> {
        crate::runtime::ensure()?;
        let module = m.entry.split(':').next().unwrap_or_default().to_string();
        if module.is_empty() {
            return Err("entry に module:attr の形で Python のモジュールを書いてください".into());
        }
        let jobs: Vec<String> = Python::attach(|py| {
            let h = py.import("daidalos._host")?;
            h.call_method1("load_plugin", (&m.id, module, dir.to_string_lossy().to_string()))?
                .extract()
        })
        .map_err(|e: PyErr| format!("{} を import できません: {e}", m.entry))?;
        Ok(Arc::new(PyPlugin {
            id: m.id.clone(),
            read: m.permissions.read.clone(),
            jobs: jobs.into_iter().collect(),
        }))
    }
}
