//! Python に見せるドキュメントのハンドル `daidalos._native.Session`。
//! 各メソッドは [`Backend`] にクロージャを渡して、持ち主のスレッドで実行する(その間 GIL は手放す)。

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use daidalos_command::{Arg, ArgSchema, ArgType, Command, Exec, Handler, Source, Tier};
use daidalos_contrib::{Dispatch, Manifest};
use daidalos_core::ElementId;
use pyo3::prelude::*;
use pyo3_arrow::PyRecordBatch;
use serde_json::{Value, json};

use crate::backend::{Backend, Env, call};
use crate::error::{self, DaidalosError};
use crate::plugin::PyPlugin;

/// `dd.active()` が返す、アプリが渡したドキュメント
static ACTIVE: Mutex<Option<Arc<dyn Backend>>> = Mutex::new(None);

pub fn set_active(b: Option<Arc<dyn Backend>>) {
    *ACTIVE.lock().expect("lock") = b;
}

#[pyclass(module = "daidalos._native", frozen)]
pub struct Session {
    pub(crate) b: Arc<dyn Backend>,
}

impl Session {
    pub fn new(b: Arc<dyn Backend>) -> Self {
        Session { b }
    }

    fn go<R: Send + 'static>(
        &self,
        py: Python<'_>,
        f: impl for<'a, 'b> FnOnce(&'a mut Env<'b>) -> PyResult<R> + Send + 'static,
    ) -> PyResult<R> {
        py.detach(|| call(&*self.b, f)).map_err(error::any)?
    }
}

fn parse(s: &str) -> PyResult<Value> {
    serde_json::from_str(s).map_err(error::any)
}

/// `py.tx` の実装。Python が溜めた書き込みを 1 つの Tx で適用する
struct TxHandler(Vec<(u64, String, Value)>);

impl Handler for TxHandler {
    fn call(&self, _: &str, cx: &mut Exec<'_>) -> Result<Value, daidalos_command::CommandError> {
        for (id, c, v) in &self.0 {
            cx.set_value(ElementId(*id), c, Some(v.clone()).filter(|v| !v.is_null()))?;
        }
        Ok(json!(self.0.len()))
    }
}

#[pymethods]
impl Session {
    /// `(name, py_name, plugin, unit)` の一覧
    fn components(&self, py: Python<'_>) -> PyResult<Vec<(String, String, String, String)>> {
        self.go(py, |e| {
            Ok(e.doc
                .components()
                .map(|c| {
                    (
                        c.name.clone(),
                        c.py_name.clone(),
                        c.plugin.clone(),
                        c.unit.map(|u| u.symbol().to_string()).unwrap_or_default(),
                    )
                })
                .collect())
        })
    }

    /// component 1 つの表(pyarrow の RecordBatch)。列は `id` と component のフィールド
    fn table<'py>(&self, py: Python<'py>, component: String) -> PyResult<Bound<'py, PyAny>> {
        let b = self.go(py, move |e| e.doc.to_arrow(&component).map_err(error::any))?;
        PyRecordBatch::new(b).into_pyarrow(py)
    }

    /// 登録されたコマンドの定義(JSON)。型スタブとパレットの元
    fn commands(&self, py: Python<'_>) -> PyResult<String> {
        self.go(py, |e| {
            let v: Vec<Value> = e
                .host
                .registry()
                .iter()
                .map(|c| {
                    json!({
                        "id": c.id, "title": c.title, "group": c.group, "plugin": c.plugin,
                        "undo": c.undo, "tier": format!("{:?}", c.tier).to_lowercase(),
                        "args": c.args_schema.0, "signature": c.python_signature(),
                    })
                })
                .collect();
            Ok(Value::Array(v).to_string())
        })
    }

    /// コマンドを実行する(`Source::Python`)。`("done", 結果の JSON)` か `("job", ジョブ ID)`
    fn run(&self, py: Python<'_>, id: String, args: String) -> PyResult<(String, String)> {
        let args = parse(&args)?;
        self.go(py, move |e| {
            e.changed = true;
            match e
                .host
                .execute(e.doc, e.cx, &id, args, Source::Python)
                .map_err(error::host)?
            {
                Dispatch::Done(v) => Ok(("done".into(), v.to_string())),
                Dispatch::Job(j) => Ok(("job".into(), j.to_string())),
            }
        })
    }

    /// 書き込みを 1 つの Undo(コマンド `py.tx`)として適用する。`sets` は `[[id, component, 値], ...]` の JSON
    fn tx(&self, py: Python<'_>, name: String, sets: String) -> PyResult<usize> {
        let sets: Vec<(u64, String, Value)> = serde_json::from_value(parse(&sets)?).map_err(error::any)?;
        self.go(py, move |e| {
            let mut cmd = Command::new("py.tx", &name, "py.console");
            cmd.tier = Tier::Python;
            // コンソールの既定の権限: 登録されたすべての component を書ける
            cmd.permissions.write = e.doc.components().map(|c| c.name.clone()).collect();
            // 操作ログ(マクロ記録)に書き込みの中身が残るよう、JSON を文字列の引数にして渡す
            cmd.args_schema = ArgSchema(vec![Arg {
                name: "sets".into(),
                ty: ArgType::String,
                title: String::new(),
                description: String::new(),
                required: true,
                default: None,
                minimum: None,
                maximum: None,
                choices: Vec::new(),
                format: None,
            }]);
            let args = json!({ "sets": serde_json::to_string(&sets).map_err(error::any)? });
            let n = sets.len();
            e.changed = true;
            daidalos_command::execute(&cmd, &TxHandler(sets), e.doc, e.cx, args, Source::Python)
                .map_err(error::command)?;
            Ok(n)
        })
    }

    fn undo(&self, py: Python<'_>) -> PyResult<bool> {
        self.go(py, |e| {
            e.changed = true;
            Ok(e.doc.undo())
        })
    }

    fn redo(&self, py: Python<'_>) -> PyResult<bool> {
        self.go(py, |e| {
            e.changed = true;
            Ok(e.doc.redo())
        })
    }

    /// `(undo の数, redo の数)`
    fn history(&self, py: Python<'_>) -> PyResult<(usize, usize)> {
        self.go(py, |e| Ok((e.doc.undo_len(), e.doc.redo_len())))
    }

    fn len(&self, py: Python<'_>) -> PyResult<usize> {
        self.go(py, |e| Ok(e.doc.len()))
    }

    /// 保存する。ファイルがまだなければ `path` に作る(`dd.new()` で作った文書)
    #[pyo3(signature = (path=None))]
    fn save(&self, py: Python<'_>, path: Option<String>) -> PyResult<()> {
        self.go(py, move |e| {
            if e.store.is_none() {
                let p =
                    path.ok_or_else(|| DaidalosError::new_err("保存先がありません(save(path) で指定してください)"))?;
                *e.store = Some(daidalos_store::Store::create(p).map_err(error::any)?);
            }
            e.store.as_mut().expect("上で作った").save(e.doc).map_err(error::any)?;
            Ok(())
        })
    }

    /// 操作ログ(マクロ記録の元)。`[{label, command, args, source}]` の JSON
    fn oplog(&self, py: Python<'_>) -> PyResult<String> {
        self.go(py, |e| {
            let v: Vec<Value> = e
                .doc
                .oplog()
                .iter()
                .map(|r| {
                    json!({"label": r.label, "command": r.op.command, "args": r.op.args,
                           "source": format!("{:?}", r.op.source)})
                })
                .collect();
            Ok(Value::Array(v).to_string())
        })
    }

    /// Python で書いたコマンドをプラグインとして登録する(パレットとリボンに並ぶ)。`manifest` は plugin.toml と同じ形の JSON
    fn add_plugin(&self, py: Python<'_>, manifest: String, read: Vec<String>, jobs: Vec<String>) -> PyResult<()> {
        let m: Manifest = serde_json::from_str(&manifest).map_err(error::any)?;
        self.go(py, move |e| {
            let plugin = Arc::new(PyPlugin {
                id: m.id.clone(),
                read,
                jobs: jobs.into_iter().collect(),
            });
            e.host.add_plugin(m, PathBuf::from("<python>"), Some(plugin));
            Ok(())
        })
    }

    fn remove_plugin(&self, py: Python<'_>, id: String) -> PyResult<bool> {
        self.go(py, move |e| Ok(e.host.remove_plugin(&id)))
    }

    /// `("running" | "done" | "cancelled" | "failed", 進捗, 失敗の理由)`
    fn job_status(&self, py: Python<'_>, id: u64) -> PyResult<(String, f32, String)> {
        use daidalos_job::Status;
        self.go(py, move |e| {
            let i = e
                .host
                .jobs()
                .info(id)
                .ok_or_else(|| DaidalosError::new_err(format!("ジョブ {id} はありません")))?;
            let (s, why) = match i.status {
                Status::Running => ("running", String::new()),
                Status::Done => ("done", String::new()),
                Status::Cancelled => ("cancelled", String::new()),
                Status::Failed(m) => ("failed", m),
            };
            Ok((s.to_string(), i.progress, why))
        })
    }

    /// 終わったジョブの ChangeSet の差分(適用前に確認する)。`{label, changes}` の JSON。結果がまだなければ `None`
    fn job_changes(&self, py: Python<'_>, id: u64) -> PyResult<Option<String>> {
        self.go(py, move |e| {
            e.host.jobs().poll(e.doc).map_err(error::any)?;
            let Some(p) = e.host.jobs().pending().find(|p| p.job == id).cloned() else {
                return Ok(None);
            };
            let changes = p.changes.diff(e.doc).map_err(error::any)?;
            Ok(Some(json!({"label": p.changes.label, "changes": changes}).to_string()))
        })
    }

    /// 確認待ちの ChangeSet を 1 つの Undo として適用する
    fn job_confirm(&self, py: Python<'_>, id: u64) -> PyResult<bool> {
        self.go(py, move |e| {
            e.changed = true;
            e.host.jobs().poll(e.doc).map_err(error::any)?;
            e.host.jobs().confirm(e.doc, id, |_, _| true).map_err(error::any)
        })
    }

    fn job_discard(&self, py: Python<'_>, id: u64) -> PyResult<bool> {
        self.go(py, move |e| Ok(e.host.jobs().discard(id)))
    }

    fn job_cancel(&self, py: Python<'_>, id: u64) -> PyResult<bool> {
        self.go(py, move |e| Ok(e.host.jobs().cancel(id)))
    }

    fn selection(&self, py: Python<'_>) -> PyResult<Vec<u64>> {
        self.go(py, |e| Ok(e.selection.clone()))
    }

    fn set_selection(&self, py: Python<'_>, ids: Vec<u64>) -> PyResult<()> {
        self.go(py, move |e| {
            *e.selection = ids;
            Ok(())
        })
    }
}

/// アプリが渡したドキュメント(`dd.active()`)
#[pyfunction]
pub fn active() -> PyResult<Session> {
    ACTIVE
        .lock()
        .expect("lock")
        .clone()
        .map(Session::new)
        .ok_or_else(|| DaidalosError::new_err("アプリ内のドキュメントはありません(dd.open(path) で開いてください)"))
}
