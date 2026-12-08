//! アプリ内の Python コンソール(A)。
//!
//! CPython は専用スレッドに置き、コードはそこで実行する。ドキュメントを触る操作は [`Bridge`] 経由のクロージャとして
//! UI スレッドに届き、UI がフレームごとに [`Console::pump`] で実行する(Python スレッドは結果が返るまで待つ)。
//! 起動は最初に `run` したとき(遅延)。

use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

use daidalos_command::Context;
use daidalos_contrib::Host;
use daidalos_core::Document;
use pyo3::prelude::*;

use crate::backend::{Bridge, Env, Pump, bridge};

/// 出力 1 行(ペインに流す)
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub text: String,
    /// stderr(トレースバックなど)
    pub err: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    /// まだ起動していない(最初の実行で起動する)
    Idle,
    Starting,
    Ready,
    Running,
    /// 起動に失敗した(Python が見つからない・pyarrow がないなど)
    Failed(String),
}

/// `sys.stdout` / `sys.stderr` の代わりに Python から渡すシンク
#[pyclass(module = "daidalos._native")]
struct Sink {
    tx: Mutex<Sender<Line>>,
    err: bool,
    buf: Mutex<String>,
}

#[pymethods]
impl Sink {
    fn write(&self, s: &str) -> usize {
        let mut b = self.buf.lock().expect("lock");
        b.push_str(s);
        while let Some(i) = b.find('\n') {
            let text: String = b.drain(..=i).collect();
            let _ = self.tx.lock().expect("lock").send(Line {
                text: text.trim_end_matches('\n').into(),
                err: self.err,
            });
        }
        s.chars().count()
    }

    fn flush(&self) {
        let rest = std::mem::take(&mut *self.buf.lock().expect("lock"));
        if !rest.is_empty() {
            let _ = self.tx.lock().expect("lock").send(Line {
                text: rest,
                err: self.err,
            });
        }
    }
}

pub struct Console {
    code: Option<Sender<String>>,
    out_tx: Sender<Line>,
    out: Receiver<Line>,
    bridge: Arc<Bridge>,
    pump: Pump,
    state: Arc<Mutex<State>>,
}

impl Default for Console {
    fn default() -> Self {
        Self::new()
    }
}

impl Console {
    pub fn new() -> Console {
        let (out_tx, out) = channel();
        let (bridge, pump) = bridge();
        Console {
            code: None,
            out_tx,
            out,
            bridge,
            pump,
            state: Arc::new(Mutex::new(State::Idle)),
        }
    }

    pub fn state(&self) -> State {
        self.state.lock().expect("lock").clone()
    }

    /// コードを実行する(別スレッド)。初回は CPython を起動する
    pub fn run(&mut self, code: &str) {
        if self.code.is_none() {
            self.start();
        }
        if let Some(tx) = &self.code {
            let _ = tx.send(code.to_string());
        }
    }

    fn start(&mut self) {
        let (tx, rx) = channel::<String>();
        self.code = Some(tx);
        *self.state.lock().expect("lock") = State::Starting;
        let (state, out_tx, bridge) = (self.state.clone(), self.out_tx.clone(), self.bridge.clone());
        std::thread::Builder::new()
            .name("python-console".into())
            .spawn(move || worker(rx, state, out_tx, bridge))
            .expect("スレッドを作れる");
    }

    /// 溜まった出力を取り出す
    pub fn poll(&self) -> Vec<Line> {
        self.out.try_iter().collect()
    }

    /// 実行中のコードに KeyboardInterrupt を投げる(止まらないコードには効かない)
    pub fn interrupt(&self) {
        if self.state() == State::Running {
            let _ = Python::attach(|py| py.import("daidalos._console")?.call_method0("interrupt").map(|_| ()));
        }
    }

    /// Python から届いて、まだ実行していない操作があるか(なければ `pump` で文書を借りなくてよい)
    pub fn pending(&self) -> bool {
        self.pump.pending()
    }

    /// UI スレッドが毎フレーム呼ぶ。Python から届いた操作を実行し、モデルが変わったら `true`
    pub fn pump(&self, doc: &mut Document, host: &mut Host, cx: &Context, selection: &mut Vec<u64>) -> bool {
        let mut store = None;
        self.pump.pump(&mut Env {
            doc,
            host,
            cx,
            store: &mut store,
            selection,
            changed: false,
        })
    }
}

fn worker(rx: Receiver<String>, state: Arc<Mutex<State>>, out: Sender<Line>, bridge: Arc<Bridge>) {
    let set = |s: State| *state.lock().expect("lock") = s;
    if let Err(e) = crate::runtime::ensure() {
        let _ = out.send(Line {
            text: e.clone(),
            err: true,
        });
        set(State::Failed(e));
        return;
    }
    crate::session::set_active(Some(bridge));
    set(State::Ready);
    let sink = |err| Sink {
        tx: Mutex::new(out.clone()),
        err,
        buf: Mutex::new(String::new()),
    };
    while let Ok(code) = rx.recv() {
        set(State::Running);
        let r = Python::attach(|py| -> PyResult<()> {
            let (o, e) = (Py::new(py, sink(false))?, Py::new(py, sink(true))?);
            py.import("daidalos._console")?.call_method1("run", (code, &o, &e))?;
            o.borrow(py).flush();
            e.borrow(py).flush();
            Ok(())
        });
        if let Err(e) = r {
            let _ = out.send(Line {
                text: e.to_string(),
                err: true,
            });
        }
        set(State::Ready);
    }
    crate::session::set_active(None);
}
