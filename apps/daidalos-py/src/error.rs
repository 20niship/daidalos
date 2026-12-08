//! Rust のエラーを Python の例外にする。基底は `DaidalosError`。

use daidalos_command::CommandError;
use daidalos_contrib::HostError;
use pyo3::PyErr;
use pyo3::create_exception;
use pyo3::exceptions::PyException;

create_exception!(_native, DaidalosError, PyException, "daidalos のエラーの基底");
create_exception!(
    _native,
    PermissionError,
    DaidalosError,
    "宣言していない component への書き込み"
);
create_exception!(_native, NotImplementedCommand, DaidalosError, "実装のないコマンド");
create_exception!(_native, ArgsError, DaidalosError, "コマンドの引数が不正");
create_exception!(
    _native,
    CommandDisabled,
    DaidalosError,
    "when の条件を満たさず今は使えないコマンド"
);
create_exception!(_native, UnknownCommand, DaidalosError, "登録のないコマンド");

pub fn command(e: CommandError) -> PyErr {
    let m = e.to_string();
    match e {
        CommandError::Permission { .. } => PermissionError::new_err(m),
        CommandError::NotImplemented(_) => NotImplementedCommand::new_err(m),
        CommandError::Args { .. } => ArgsError::new_err(m),
        CommandError::Disabled { .. } => CommandDisabled::new_err(m),
        CommandError::Unknown(_) => UnknownCommand::new_err(m),
        _ => DaidalosError::new_err(m),
    }
}

pub fn host(e: HostError) -> PyErr {
    match e {
        HostError::Command(c) => command(c),
        e => DaidalosError::new_err(e.to_string()),
    }
}

pub fn any(e: impl std::fmt::Display) -> PyErr {
    DaidalosError::new_err(e.to_string())
}
