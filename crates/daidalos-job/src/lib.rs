//! ジョブ: 重い処理をスレッドプールで実行する。進捗・ログ・キャンセル・結果を持ち、
//! イベント([`Event`])を購読できる。結果の ChangeSet は確認してから適用する(自動適用も可)。

use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use daidalos_core::{ChangeSet, Document, Op, Proposed, Source};

pub type JobId = u64;

/// ジョブの結果
#[derive(Clone, Debug, PartialEq)]
pub enum Output {
    None,
    /// モデルへの変更。確認してから適用する
    ChangeSet(ChangeSet),
    /// 場のデータ(格子点ごとの値。気流・日影など)
    Field {
        name: String,
        values: Vec<f64>,
    },
    /// 時系列(残差履歴など)
    Series {
        name: String,
        points: Vec<(f64, f64)>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    Running,
    Done,
    Cancelled,
    Failed(String),
}

/// ジョブ・ログのパネルに流す 1 行
#[derive(Clone, Debug, PartialEq)]
pub struct LogLine {
    /// UNIX 時刻(ミリ秒)
    pub time_ms: u64,
    pub plugin: String,
    pub job: Option<JobId>,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Started { id: JobId, name: String, plugin: String },
    Progress { id: JobId, value: f32 },
    Log(LogLine),
    Finished { id: JobId, status: Status },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("キャンセルされました")]
pub struct Cancelled;

#[derive(Clone, Debug)]
pub struct JobInfo {
    pub name: String,
    pub plugin: String,
    pub progress: f32,
    pub status: Status,
}

struct Entry {
    info: JobInfo,
    cancel: Arc<AtomicBool>,
}

#[derive(Default)]
struct Shared {
    subs: Mutex<Vec<Sender<Event>>>,
    jobs: Mutex<BTreeMap<JobId, Entry>>,
    /// 終わったが、まだ `Jobs::poll` で受け取っていない結果
    done: Mutex<Vec<(JobId, Output)>>,
    finished: Condvar,
}

impl Shared {
    fn emit(&self, e: Event) {
        self.subs.lock().unwrap().retain(|s| s.send(e.clone()).is_ok());
    }

    fn log(&self, plugin: &str, job: Option<JobId>, message: String) {
        let time_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64);
        self.emit(Event::Log(LogLine {
            time_ms,
            plugin: plugin.into(),
            job,
            message,
        }));
    }
}

/// 実行中のジョブに渡すハンドル
pub struct JobCtx {
    id: JobId,
    plugin: String,
    cancel: Arc<AtomicBool>,
    shared: Arc<Shared>,
}

impl JobCtx {
    pub fn id(&self) -> JobId {
        self.id
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    /// 進捗(0〜1)を知らせる。キャンセルされていれば `Err` を返すので `?` で抜ける
    pub fn progress(&self, value: f32) -> Result<(), Cancelled> {
        let value = value.clamp(0.0, 1.0);
        if let Some(e) = self.shared.jobs.lock().unwrap().get_mut(&self.id) {
            e.info.progress = value;
        }
        self.shared.emit(Event::Progress { id: self.id, value });
        if self.is_cancelled() { Err(Cancelled) } else { Ok(()) }
    }

    pub fn log(&self, message: impl Into<String>) {
        self.shared.log(&self.plugin, Some(self.id), message.into());
    }
}

/// ジョブの失敗。`Cancelled` は失敗でなくキャンセルとして扱う
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum JobError {
    #[error("キャンセルされました")]
    Cancelled,
    #[error("{0}")]
    Failed(String),
}

impl From<Cancelled> for JobError {
    fn from(_: Cancelled) -> Self {
        JobError::Cancelled
    }
}

impl From<String> for JobError {
    fn from(s: String) -> Self {
        JobError::Failed(s)
    }
}

/// 確認待ちの ChangeSet
#[derive(Clone, Debug)]
pub struct Pending {
    pub job: JobId,
    pub plugin: String,
    pub changes: ChangeSet,
}

pub struct Jobs {
    pool: rayon::ThreadPool,
    shared: Arc<Shared>,
    next: AtomicU64,
    auto_apply: bool,
    pending: BTreeMap<JobId, Pending>,
}

/// 破棄するとき、走っているジョブをキャンセルして終わるまで待つ。
/// rayon のプールは Drop でスレッドを待たないので、待たないとジョブ(Python の pyarrow など)が走ったままプロセスが終わり、
/// 終了処理中の C++ のグローバルと競合して SIGSEGV になる
impl Drop for Jobs {
    fn drop(&mut self) {
        let mut jobs = self.shared.jobs.lock().unwrap();
        for e in jobs.values().filter(|e| e.info.status == Status::Running) {
            e.cancel.store(true, Ordering::Relaxed);
        }
        while jobs.values().any(|e| e.info.status == Status::Running) {
            jobs = self.shared.finished.wait(jobs).unwrap();
        }
    }
}

impl Default for Jobs {
    fn default() -> Self {
        Self::new(0)
    }
}

impl Jobs {
    /// `threads` が 0 なら CPU 数
    pub fn new(threads: usize) -> Self {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .thread_name(|i| format!("daidalos-job-{i}"))
            .build()
            .expect("スレッドプールを作れません");
        Self {
            pool,
            shared: Arc::default(),
            next: AtomicU64::new(1),
            auto_apply: false,
            pending: BTreeMap::new(),
        }
    }

    pub fn spawn<F>(&self, name: &str, plugin: &str, f: F) -> JobId
    where
        F: FnOnce(&JobCtx) -> Result<Output, JobError> + Send + 'static,
    {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let cancel = Arc::new(AtomicBool::new(false));
        let info = JobInfo {
            name: name.into(),
            plugin: plugin.into(),
            progress: 0.0,
            status: Status::Running,
        };
        self.shared.jobs.lock().unwrap().insert(
            id,
            Entry {
                info,
                cancel: cancel.clone(),
            },
        );
        self.shared.emit(Event::Started {
            id,
            name: name.into(),
            plugin: plugin.into(),
        });
        let cx = JobCtx {
            id,
            plugin: plugin.into(),
            cancel,
            shared: self.shared.clone(),
        };
        self.pool.spawn(move || {
            // ジョブが panic してもホストは落とさない
            let r = catch_unwind(AssertUnwindSafe(|| f(&cx)))
                .unwrap_or_else(|_| Err(JobError::Failed("panic しました".into())));
            let status = match r {
                Ok(_) if cx.is_cancelled() => Status::Cancelled,
                Ok(out) => {
                    cx.shared.done.lock().unwrap().push((id, out));
                    Status::Done
                }
                Err(JobError::Cancelled) => Status::Cancelled,
                Err(JobError::Failed(m)) => Status::Failed(m),
            };
            if let Some(e) = cx.shared.jobs.lock().unwrap().get_mut(&id) {
                e.info.status = status.clone();
                if status == Status::Done {
                    e.info.progress = 1.0;
                }
            }
            cx.shared.emit(Event::Finished { id, status });
            cx.shared.finished.notify_all();
        });
        id
    }

    pub fn cancel(&self, id: JobId) -> bool {
        self.shared.jobs.lock().unwrap().get(&id).is_some_and(|e| {
            e.cancel.store(true, Ordering::Relaxed);
            true
        })
    }

    pub fn info(&self, id: JobId) -> Option<JobInfo> {
        self.shared.jobs.lock().unwrap().get(&id).map(|e| e.info.clone())
    }

    /// ジョブとログのイベントを受け取る
    pub fn subscribe(&self) -> Receiver<Event> {
        let (tx, rx) = channel();
        self.shared.subs.lock().unwrap().push(tx);
        rx
    }

    /// ホストやプラグインからのログ(ジョブに属さない行)
    pub fn log(&self, plugin: &str, message: impl Into<String>) {
        self.shared.log(plugin, None, message.into());
    }

    /// ジョブが終わるまで待つ(テスト・ヘッドレス用)
    pub fn wait(&self, id: JobId) -> Option<Status> {
        let mut jobs = self.shared.jobs.lock().unwrap();
        loop {
            match jobs.get(&id).map(|e| &e.info.status) {
                None => return None,
                Some(Status::Running) => jobs = self.shared.finished.wait(jobs).unwrap(),
                Some(s) => return Some(s.clone()),
            }
        }
    }

    /// 真なら、結果の ChangeSet を確認せずに `poll` で適用する
    pub fn set_auto_apply(&mut self, on: bool) {
        self.auto_apply = on;
    }

    /// 終わったジョブの結果を受け取る。ChangeSet は確認待ちに入れる(自動適用なら適用する)。
    /// それ以外の結果(場・時系列)はそのまま返す
    pub fn poll(&mut self, doc: &mut Document) -> Result<Vec<(JobId, Output)>, daidalos_core::Error> {
        let done = std::mem::take(&mut *self.shared.done.lock().unwrap());
        let mut out = Vec::new();
        for (id, o) in done {
            let Output::ChangeSet(changes) = o else {
                out.push((id, o));
                continue;
            };
            let plugin = self.info(id).map(|i| i.plugin).unwrap_or_default();
            self.pending.insert(
                id,
                Pending {
                    job: id,
                    plugin,
                    changes,
                },
            );
            if self.auto_apply {
                self.confirm(doc, id, |_, _| true)?;
            }
        }
        Ok(out)
    }

    pub fn pending(&self) -> impl Iterator<Item = &Pending> {
        self.pending.values()
    }

    /// 確認待ちの ChangeSet のうち `keep` が真のものを 1 つの Tx で適用する
    pub fn confirm(
        &mut self,
        doc: &mut Document,
        id: JobId,
        keep: impl Fn(usize, &Proposed) -> bool,
    ) -> Result<bool, daidalos_core::Error> {
        let Some(p) = self.pending.remove(&id) else {
            return Ok(false);
        };
        doc.apply(&p.changes, Op::new(&p.plugin, Source::Plugin), keep)?;
        self.shared
            .log(&p.plugin, Some(id), format!("「{}」を適用しました", p.changes.label));
        Ok(true)
    }

    pub fn discard(&mut self, id: JobId) -> bool {
        self.pending.remove(&id).is_some()
    }
}
