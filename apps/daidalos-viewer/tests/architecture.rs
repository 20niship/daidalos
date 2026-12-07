//! 層の規則を自動で検査する(docs/design/layering.md)。
//! core ← 基盤(geom・command・store …)← 汎用 domain ← apps、examples は最上流のデータで、下の層は examples を知らない。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

/// ワークスペースのクレート: 名前 → (ルートからのフォルダ, 依存(名前, dev か))
fn packages() -> BTreeMap<String, (String, Vec<(String, bool)>)> {
    let out = Command::new(std::env::var("CARGO").unwrap_or("cargo".into()))
        .args(["metadata", "--no-deps", "--format-version", "1"])
        .current_dir(root())
        .output()
        .expect("cargo metadata");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let ps = v["packages"].as_array().unwrap();
    let names: Vec<&str> = ps.iter().map(|p| p["name"].as_str().unwrap()).collect();
    let prefix = format!("{}/", root().display());
    ps.iter()
        .map(|p| {
            let dir = p["manifest_path"].as_str().unwrap().replace(&prefix, "");
            let dir = dir.rsplit_once('/').map_or("", |x| x.0).to_string();
            let deps = p["dependencies"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|d| names.contains(&d["name"].as_str().unwrap()))
                .map(|d| {
                    (
                        d["name"].as_str().unwrap().to_string(),
                        d["kind"].as_str() == Some("dev"),
                    )
                })
                .collect();
            (p["name"].as_str().unwrap().to_string(), (dir, deps))
        })
        .collect()
}

fn layer(dir: &str) -> &str {
    dir.split('/').next().unwrap_or("")
}

/// 基盤(どの domain も知らない)
const FOUNDATION: [&str; 13] = [
    "daidalos-units",
    "daidalos-core",
    "daidalos-dag",
    "daidalos-geom",
    "daidalos-store",
    "daidalos-command",
    "daidalos-job",
    "daidalos-contrib",
    "daidalos-declui",
    "daidalos-testkit",
    "daidalos-view",
    "daidalos-render",
    "daidalos-kernel",
];

/// 今は層を跨いでいるが、直すまで許す依存(増やさない。減ったらここからも消す)
const KNOWN: [(&str, &str); 4] = [
    ("daidalos-io", "daidalos-arch"),
    ("daidalos-io", "daidalos-mep"),
    ("daidalos-py", "daidalos-struct"),
    ("daidalos-shell", "daidalos-viewer"),
];

#[test]
fn examples_に依存するクレートがない() {
    let ps = packages();
    let mut bad = Vec::new();
    for (n, (dir, deps)) in &ps {
        for (d, _) in deps {
            if layer(&ps[d].0) == "examples" && layer(dir) != "examples" && layer(dir) != "apps" {
                bad.push(format!("{n} → {d}"));
            }
        }
    }
    assert!(
        bad.is_empty(),
        "crates・domains が examples のクレートに依存している: {bad:?}"
    );
}

#[test]
fn 層の向きは_core_基盤_domain_apps() {
    let ps = packages();
    let mut bad = Vec::new();
    for (n, (dir, deps)) in &ps {
        for (d, dev) in deps {
            let (dd, from, to) = (&ps[d].0, layer(dir), layer(&ps[d].0));
            let known = KNOWN.contains(&(n.as_str(), d.as_str()));
            let found = FOUNDATION.contains(&n.as_str());
            let why = if n == "daidalos-core" && !dev && d != "daidalos-units" {
                Some("core は units 以外に依存しない")
            } else if found && !dev && to == "domains" {
                Some("基盤が domain に依存している")
            } else if (from == "crates" || from == "domains") && (to == "apps" || to == "examples") && !known {
                Some("crates・domains が apps・examples に依存している")
            } else if from == "domains" && matches!(d.as_str(), "daidalos-shell" | "daidalos-py") {
                Some("domain が UI・Python 連携に依存している")
            } else {
                None
            };
            if let Some(w) = why.filter(|_| !known) {
                bad.push(format!("{n}({dir}) → {d}({dd}): {w}"));
            }
        }
    }
    assert!(bad.is_empty(), "層の規則に反する依存:\n{}", bad.join("\n"));
}

/// 許す例外が残っていることの確認(直したら KNOWN から消す)
#[test]
fn 許す例外は実在する() {
    let ps = packages();
    for (a, b) in KNOWN {
        assert!(
            ps[a].1.iter().any(|d| d.0 == b),
            "{a} → {b} はもう無い。KNOWN から消してください"
        );
    }
}

fn rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            rs_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

/// crates・domains・apps の Cargo.toml と src に examples への参照(パス・include_str!・文字列)がない。コメントは除く
#[test]
fn src_と_cargo_toml_が_examples_を参照しない() {
    let ps = packages();
    let mut bad = Vec::new();
    for (n, (dir, _)) in &ps {
        if !matches!(layer(dir), "crates" | "domains" | "apps") {
            continue;
        }
        let base = root().join(dir);
        let mut files = vec![base.join("Cargo.toml"), base.join("plugin.toml")];
        rs_files(&base.join("src"), &mut files);
        for f in files {
            let Ok(t) = std::fs::read_to_string(&f) else { continue };
            for (i, l) in t.lines().enumerate() {
                let code = l.trim_start();
                if code.starts_with("//") || code.starts_with('#') {
                    continue;
                }
                if code.contains("examples/") || code.contains("/examples") {
                    bad.push(format!(
                        "{n}: {}:{}: {}",
                        f.strip_prefix(root()).unwrap().display(),
                        i + 1,
                        code
                    ));
                }
            }
        }
    }
    assert!(bad.is_empty(), "examples への参照:\n{}", bad.join("\n"));
}

/// 現場固有の名前(寸法・ライン番号・工事名)を domain の src に書かない。例の名前が出たら examples のデータへ
#[test]
fn domain_の_src_に現場固有の名前がない() {
    const SITE: [&str; 6] = ["国道 M14", "蒸留ユニット", "P-1001", "C-101", "木造2階建", "物置"];
    let mut bad = Vec::new();
    for layer in ["crates", "domains"] {
        let mut files = Vec::new();
        rs_files(&root().join(layer), &mut files);
        for f in files {
            let rel = f.strip_prefix(root()).unwrap().to_string_lossy().to_string();
            if rel.contains("/tests/") || rel.contains("/target/") {
                continue;
            }
            let t = std::fs::read_to_string(&f).unwrap();
            // #[cfg(test)] 以降はテストの入力なので見ない
            let body = t.split("#[cfg(test)]").next().unwrap_or("");
            for (i, l) in body.lines().enumerate() {
                if l.trim_start().starts_with("//") {
                    continue;
                }
                if let Some(s) = SITE.iter().find(|s| l.contains(**s)) {
                    bad.push(format!("{rel}:{}: {s}", i + 1));
                }
            }
        }
    }
    assert!(
        bad.is_empty(),
        "現場固有の名前が domain/crates の src にある:\n{}",
        bad.join("\n")
    );
}
