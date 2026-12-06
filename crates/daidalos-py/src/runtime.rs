//! 組み込みの CPython の起動。アプリ(A)で使う。拡張モジュールとして Python から読まれる(C)ときは何もしない。
//!
//! Python は 3.12 以上(abi3-py312)。探す処理はここに閉じる(配布時に同梱へ切り替える)。

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use pyo3::prelude::*;

static INIT: OnceLock<Result<(), String>> = OnceLock::new();

/// `python/`(パッケージ `daidalos` があるディレクトリ)。`DAIDALOS_PYTHONPATH` があればそれ
pub fn package_dir() -> PathBuf {
    std::env::var_os("DAIDALOS_PYTHONPATH")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../python"))
}

/// pyarrow などが入った仮想環境。`DAIDALOS_VENV`、`VIRTUAL_ENV`、`python/.venv` の順
pub fn venv_dir() -> Option<PathBuf> {
    ["DAIDALOS_VENV", "VIRTUAL_ENV"]
        .iter()
        .filter_map(|k| std::env::var_os(k).map(PathBuf::from))
        .chain([package_dir().join(".venv")])
        .find(|p| p.join("pyvenv.cfg").exists())
}

/// `uv python find` で見つかる Python(状態表示用。見つからなければ `None`)
pub fn uv_python() -> Option<String> {
    let o = std::process::Command::new("uv")
        .args(["python", "find", ">=3.12"])
        .output()
        .ok()?;
    o.status
        .success()
        .then(|| String::from_utf8_lossy(&o.stdout).trim().to_string())
}

fn site_packages(venv: &Path) -> Option<PathBuf> {
    std::fs::read_dir(venv.join("lib"))
        .ok()?
        .flatten()
        .map(|e| e.path().join("site-packages"))
        .find(|p| p.is_dir())
}

#[allow(unsafe_code)] // Py_IsInitialized は引数なしの読み取り専用の C 関数
fn hosted() -> bool {
    unsafe { pyo3::ffi::Py_IsInitialized() != 0 }
}

/// 起動して `import daidalos` まで済ませる。何度呼んでもよい
pub fn ensure() -> Result<(), String> {
    INIT.get_or_init(start).clone()
}

fn start() -> Result<(), String> {
    let hosted_before = hosted();
    if !hosted_before {
        pyo3::append_to_inittab!(_native);
        Python::initialize();
    }
    Python::attach(|py| -> PyResult<()> {
        let sys = py.import("sys")?;
        let path = sys.getattr("path")?;
        // システムの dist-packages(別の版の pyarrow・pytz など)を混ぜない。venv と同じ扱いにする
        if !hosted_before {
            let keep: Vec<String> = path
                .try_iter()?
                .filter_map(|p| p.ok()?.extract::<String>().ok())
                .filter(|p| !p.ends_with("dist-packages"))
                .collect();
            sys.setattr("path", keep)?;
        }
        let path = sys.getattr("path")?;
        let add = |p: PathBuf| -> PyResult<()> {
            let s = p.to_string_lossy().to_string();
            if !path.contains(&s)? {
                path.call_method1("insert", (0, s))?;
            }
            Ok(())
        };
        add(package_dir())?;
        if let Some(sp) = venv_dir().as_deref().and_then(site_packages) {
            add(sp)?;
        }
        // 組み込みの _native を daidalos._native として見せる(同じ名前の .so を別に読まない)
        if let Ok(n) = py.import("_native") {
            sys.getattr("modules")?.set_item("daidalos._native", n)?;
        }
        py.import("daidalos")?;
        Ok(())
    })
    .map_err(|e| {
        format!(
            "Python の準備に失敗しました: {e}\n(Python 3.12 以上の環境に pyarrow が要ります: \
             `cd python && uv venv --python 3.12 .venv && uv pip install --python .venv pyarrow numpy`。\
             uv の Python: {})",
            uv_python().unwrap_or_else(|| "見つかりません".into())
        )
    })
}

use crate::_native;
