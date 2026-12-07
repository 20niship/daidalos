//! examples の全 `cmd <id> <JSON>` 行を、GUI の引数フォーム(`ArgDialog`)で表現できるか検査する。

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::argdialog::ArgDialog;

fn txts(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            txts(&p, out);
        } else if p.extension().is_some_and(|x| x == "txt") {
            out.push(p);
        }
    }
}

/// 空文字の値はフォームで省略される(省略と空は同じ意味なので無視する)
fn nonblank(m: &serde_json::Map<String, Value>) -> Vec<(&String, &Value)> {
    m.iter().filter(|(_, v)| v.as_str() != Some("")).collect()
}

fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => {
            (x.as_f64().unwrap_or(f64::NAN) - y.as_f64().unwrap_or(f64::NAN)).abs() < 1e-9
        }
        (Value::Array(x), Value::Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(p, q)| same(p, q)),
        (Value::Object(x), Value::Object(y)) => {
            let (x, y) = (nonblank(x), nonblank(y));
            x.len() == y.len() && x.iter().all(|(k, v)| y.iter().any(|(k2, w)| k == k2 && same(v, w)))
        }
        _ => a == b,
    }
}

/// 失敗した行(ファイル:行番号 理由)
pub fn failures() -> (usize, Vec<String>) {
    let host = crate::test_host();
    let mut files = Vec::new();
    txts(&daidalos_viewer::repo().join("examples"), &mut files);
    files.sort();
    let (mut total, mut bad) = (0, Vec::new());
    for f in files {
        let text = std::fs::read_to_string(&f).unwrap_or_default();
        for (n, line) in text.lines().enumerate() {
            let Some(rest) = line.trim().strip_prefix("cmd ") else {
                continue;
            };
            total += 1;
            let (id, json) = rest.split_once(' ').unwrap_or((rest, ""));
            let at = format!(
                "{}:{} {id}",
                f.strip_prefix(daidalos_viewer::repo()).unwrap_or(&f).display(),
                n + 1
            );
            let Some(cmd) = host.registry().get(id) else {
                bad.push(format!("{at}: コマンドが登録されていない"));
                continue;
            };
            let args: Value = if json.trim().is_empty() {
                Value::Null
            } else {
                match serde_json::from_str(json) {
                    Ok(v) => v,
                    Err(e) => {
                        bad.push(format!("{at}: JSON が読めない {e}"));
                        continue;
                    }
                }
            };
            let empty = args.as_object().is_none_or(|m| m.is_empty());
            let Some(mut d) = ArgDialog::new(id, &cmd.title, &cmd.args_schema.0) else {
                if !empty {
                    bad.push(format!("{at}: 引数があるのに宣言がない"));
                }
                continue;
            };
            if let Err(e) = d.form.set_all(&args) {
                bad.push(format!("{at}: フォームに入れられない {e}"));
                continue;
            }
            // 必須の引数が空のままの行(選択から補う・ツールで指定するコマンド)は、収集の前に埋める必要がない
            let got = match d.collect() {
                Ok(v) => v,
                Err(e) if empty || e.contains("入力してください") => {
                    if !empty {
                        bad.push(format!("{at}: 収集できない {e}"));
                    }
                    continue;
                }
                Err(e) => {
                    bad.push(format!("{at}: 収集できない {e}"));
                    continue;
                }
            };
            for (k, v) in args.as_object().into_iter().flatten() {
                if !got.get(k).is_some_and(|g| same(g, v)) {
                    bad.push(format!("{at}: {k} が一致しない 元 {v} → フォーム {:?}", got.get(k)));
                }
            }
            // 元に無い引数は、宣言の既定値と同じでなければならない
            for (k, g) in got.as_object().into_iter().flatten() {
                if args.get(k).is_none() {
                    let def = cmd
                        .args_schema
                        .0
                        .iter()
                        .find(|a| &a.name == k)
                        .and_then(|a| a.default.clone());
                    if !def.as_ref().is_some_and(|d| same(d, g)) && g != &Value::Bool(false) {
                        bad.push(format!("{at}: {k} がフォームの既定値で変わる {g}"));
                    }
                }
            }
            // 検査を通った引数は、実際に引数検査(validate)も通る
            if let Err(e) = cmd.args_schema.validate(&got) {
                bad.push(format!("{at}: 引数検査に落ちる {e}"));
            }
        }
    }
    (total, bad)
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_example_cmd_line_is_expressible_in_the_gui_form() {
        let (total, bad) = super::failures();
        assert!(total > 500, "examples の cmd 行が少なすぎる: {total}");
        assert!(
            bad.is_empty(),
            "{} / {total} 行が GUI フォームで表せない:\n{}",
            bad.len(),
            bad.iter().take(60).cloned().collect::<Vec<_>>().join("\n")
        );
    }
}

#[cfg(test)]
mod replay {
    use std::collections::BTreeMap;

    use daidalos_viewer::App;
    use serde_json::Value;

    use crate::argdialog::ArgDialog;

    fn digest(app: &App) -> BTreeMap<(u64, String), Vec<u8>> {
        let mut m = BTreeMap::new();
        for id in app.doc.elements() {
            for c in app.doc.component_names(id) {
                if let Some(b) = app.doc.encode(id, &c) {
                    m.insert((id.0, c), b);
                }
            }
        }
        m
    }

    fn settle(app: &mut App) {
        for _ in 0..2400 {
            if !app.busy() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
            app.pump_jobs();
        }
    }

    fn lines(name: &str, tag: &str) -> Vec<String> {
        let r = daidalos_viewer::repo();
        let data = std::env::temp_dir().join(format!("daidalos-gui-replay-{tag}"));
        std::fs::create_dir_all(&data).unwrap();
        std::fs::read_to_string(r.join("examples").join(name))
            .unwrap()
            .replace("$DATA", &data.to_string_lossy())
            .replace("examples/", &format!("{}/examples/", r.display()))
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .map(String::from)
            .collect()
    }

    /// 台本を、(a) そのまま実行した場合と (b) 各 `cmd` 行をダイアログのフォームに入れて集めた引数で実行した場合で、同じモデルになる
    fn same_model(name: &str, ws: &str, tag: &str) {
        let (mut a, mut b) = (App::factory2((1000, 700)), App::factory2((1000, 700)));
        a.workspace = ws.into();
        b.workspace = ws.into();
        for l in lines(name, &format!("{tag}-a")) {
            let _ = a.run_line(&l);
            settle(&mut a);
        }
        for l in lines(name, &format!("{tag}-b")) {
            let Some(rest) = l.strip_prefix("cmd ") else {
                let _ = b.run_line(&l);
                settle(&mut b);
                continue;
            };
            let (id, json) = rest.split_once(' ').unwrap_or((rest, ""));
            let args: Value = if json.trim().is_empty() {
                Value::Null
            } else {
                serde_json::from_str(json).unwrap()
            };
            let schema = b
                .host()
                .registry()
                .get(id)
                .map(|c| (c.title.clone(), c.args_schema.0.clone()));
            let gui = match schema.and_then(|(t, s)| ArgDialog::new(id, &t, &s)) {
                Some(mut d) if args.as_object().is_some_and(|m| !m.is_empty()) => {
                    d.form.set_all(&args).unwrap();
                    d.collect().unwrap_or(args.clone())
                }
                _ => args.clone(),
            };
            b.command_args(id, gui);
            settle(&mut b);
        }
        assert!(a.doc.elements().len() > 20, "{tag}: 要素が少ない");
        assert_eq!(a.doc.elements().len(), b.doc.elements().len(), "{tag}: 要素数");
        let (da, db) = (digest(&a), digest(&b));
        // 点群は合成スキャンの乱数で毎回違うので比べない(要素数は上で比べている)
        let diff: Vec<_> = da
            .iter()
            .filter(|(k, v)| k.1 != "PointCloud" && db.get(*k) != Some(v))
            .map(|(k, _)| k.clone())
            .take(5)
            .collect();
        assert!(
            diff.is_empty(),
            "{tag}: GUI フォーム経由とスクリプトでモデルが違う {diff:?}"
        );
    }

    #[test]
    fn house_via_forms_equals_script() {
        same_model("house/house.txt", "arch", "house");
    }

    #[test]
    fn plant_via_forms_equals_script() {
        same_model("plant/plant.txt", "factory", "plant");
    }

    #[test]
    fn road_via_forms_equals_script() {
        same_model("civil2/civil2.txt", "civil", "civil2");
    }
}
