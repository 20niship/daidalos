//! ドキュメントへの入口。Python からの操作はすべて「`Env` を受け取るクロージャ」にして、
//! 持ち主のスレッドで実行する。持ち主は 2 通り: ヘッドレス([`Local`])は自分で持ち、
//! アプリ内([`Bridge`])は UI スレッドが毎フレーム処理する。

use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use daidalos_command::Context;
use daidalos_contrib::Host;
use daidalos_core::Document;

/// クロージャが触れるもの一式
pub struct Env<'a> {
    pub doc: &'a mut Document,
    pub host: &'a mut Host,
    pub cx: &'a Context,
    /// 保存先(ヘッドレスのみ)
    pub store: &'a mut Option<daidalos_store::Store>,
    /// 選択中の要素(アプリ内ではシェルが毎フレーム入れる)
    pub selection: &'a mut Vec<u64>,
    /// モデルを書き換えたら立てる。持ち主が導出(Dag)と形状を作り直す
    pub changed: bool,
}

pub type Job = Box<dyn for<'a, 'b> FnOnce(&'a mut Env<'b>) + Send>;

pub trait Backend: Send + Sync {
    /// `job` を持ち主のスレッドで実行するよう頼む(終わりは待たない)
    fn submit(&self, job: Job) -> Result<(), String>;
}

/// `f` を持ち主のスレッドで実行して結果を待つ。GIL を持ったまま呼ばないこと
pub fn call<R: Send + 'static>(
    b: &dyn Backend,
    f: impl for<'a, 'b> FnOnce(&'a mut Env<'b>) -> R + Send + 'static,
) -> Result<R, String> {
    let (tx, rx) = channel();
    b.submit(Box::new(move |env| {
        let _ = tx.send(f(env));
    }))?;
    rx.recv_timeout(Duration::from_secs(60))
        .map_err(|_| "ドキュメントの持ち主が応答しません(アプリが閉じた、または 60 秒以上かかっています)".to_string())
}

/// ヘッドレスの持ち主
pub struct Local(Mutex<Owned>);

pub struct Owned {
    pub doc: Document,
    pub host: Host,
    pub cx: Context,
    pub store: Option<daidalos_store::Store>,
    pub selection: Vec<u64>,
    pub dag: daidalos_dag::Dag,
}

impl Owned {
    /// クロージャを実行し、モデルが変わったら導出を作り直す
    pub fn exec(&mut self, job: Job) {
        let mut env = Env {
            doc: &mut self.doc,
            host: &mut self.host,
            cx: &self.cx,
            store: &mut self.store,
            selection: &mut self.selection,
            changed: false,
        };
        job(&mut env);
        if env.changed {
            self.dag.recompute(&mut self.doc);
        }
    }
}

impl Local {
    pub fn new(o: Owned) -> Arc<Local> {
        Arc::new(Local(Mutex::new(o)))
    }
}

impl Backend for Local {
    fn submit(&self, job: Job) -> Result<(), String> {
        self.0
            .lock()
            .map_err(|_| "ドキュメントのロックが壊れています".to_string())?
            .exec(job);
        Ok(())
    }
}

/// アプリ内の持ち主。Python スレッドから届いたクロージャを UI スレッドが [`Pump::pump`] で実行する
pub struct Bridge(Mutex<Sender<Job>>, Arc<std::sync::atomic::AtomicUsize>);

/// 受け取った操作の数を数えて、何も来ていないフレームでは文書を触らずに済むようにする(`pending`)
pub struct Pump(Receiver<Job>, Arc<std::sync::atomic::AtomicUsize>);

pub fn bridge() -> (Arc<Bridge>, Pump) {
    let (tx, rx) = channel();
    let n = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    (Arc::new(Bridge(Mutex::new(tx), n.clone())), Pump(rx, n))
}

impl Backend for Bridge {
    fn submit(&self, job: Job) -> Result<(), String> {
        self.1.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.0
            .lock()
            .map_err(|_| "キューのロックが壊れています".to_string())?
            .send(job)
            .map_err(|_| "アプリが閉じています".to_string())
    }
}

impl Pump {
    /// 実行待ちの操作があるか
    pub fn pending(&self) -> bool {
        self.1.load(std::sync::atomic::Ordering::SeqCst) > 0
    }

    /// 次の操作を待って取り出す。`Bridge` が捨てられたら `None`
    pub fn recv(&self) -> Option<Job> {
        self.0.recv().ok()
    }

    /// 溜まった操作を実行する。モデルが変わったら `true`(呼ぶ側は導出・形状・描画を作り直す)
    pub fn pump(&self, env: &mut Env<'_>) -> bool {
        while let Ok(job) = self.0.try_recv() {
            job(env);
            self.1.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
        }
        env.changed
    }
}
