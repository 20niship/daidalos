//! 整合性の自動検査: 登録漏れ、コマンドごとの undo/redo、保存 → 開く → 再保存の一致、開いた後も解析コマンドが動くこと。
//! 台本は examples/ のデータ(house・plant・civil2)。GPU は要らない。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use daidalos_viewer::App;

type Digest = BTreeMap<(u64, String), Vec<u8>>;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

fn digest(app: &App) -> Digest {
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

fn diff(a: &Digest, b: &Digest) -> Vec<String> {
    let mut d: Vec<String> = a
        .iter()
        .filter(|(k, v)| b.get(*k) != Some(v))
        .map(|(k, _)| format!("{}:{}", k.0, k.1))
        .collect();
    d.extend(
        b.keys()
            .filter(|k| !a.contains_key(*k))
            .map(|k| format!("+{}:{}", k.0, k.1)),
    );
    d
}

/// 台本の行(コメント・空行を除く)。`$DATA` と `examples/` は絶対パスにする
fn script(name: &str, tag: &str) -> Vec<String> {
    let data = std::env::temp_dir().join(format!("daidalos-consistency-{tag}"));
    std::fs::create_dir_all(&data).unwrap();
    let r = root();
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

fn settle(app: &mut App) {
    for _ in 0..2400 {
        if !app.busy() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
        app.pump_jobs();
    }
    panic!("ジョブが終わりません: {}", app.status);
}

/// 保存先を持つ・ファイルを書く・文書そのものを差し替えるコマンドは、1 行ごとの undo の対象にしない
fn replaces_doc(l: &str) -> bool {
    l.starts_with("new ") || l.starts_with("cmd core.open") || l.starts_with("cmd core.save")
}

const SCRIPTS: [(&str, &str, &str); 3] = [
    ("house/house.txt", "arch", "house"),
    ("plant/plant.txt", "factory", "plant"),
    ("civil2/civil2.txt", "civil", "civil2"),
];

fn fresh(name: &str, ws: &str) -> App {
    let mut app = App::factory2((1000, 700));
    app.workspace = ws.into();
    let _ = name;
    app
}

#[test]
fn 全ドメインの_register_が_domains_rs_に呼ばれている() {
    let src = std::fs::read_to_string(root().join("apps/daidalos-viewer/src/domains.rs")).unwrap();
    let body = src
        .split("pub fn register_all")
        .nth(1)
        .unwrap()
        .split("\n}\n")
        .next()
        .unwrap()
        .to_string();
    let mut missing = Vec::new();
    for e in std::fs::read_dir(root().join("domains")).unwrap().flatten() {
        let toml = std::fs::read_to_string(e.path().join("Cargo.toml")).unwrap_or_default();
        let Some(name) = toml
            .lines()
            .find_map(|l| l.strip_prefix("name = \""))
            .map(|n| n.trim_end_matches('"').replace('-', "_"))
        else {
            continue;
        };
        let has_register = ["lib.rs", "model.rs", "part.rs", "regen.rs"].iter().any(|f| {
            std::fs::read_to_string(e.path().join("src").join(f)).is_ok_and(|t| t.contains("pub fn register(doc"))
        });
        if has_register && !body.contains(&format!("{name}::register(")) {
            missing.push(name);
        }
    }
    assert!(missing.is_empty(), "register_all に無い domain: {missing:?}");
}

#[test]
fn コマンドごとに_undo_で戻り_redo_で同じ状態に戻る() {
    let mut report = Vec::new();
    for (name, ws, tag) in SCRIPTS {
        let mut app = fresh(name, ws);
        let mut checked = 0;
        for l in script(name, tag) {
            if replaces_doc(&l) {
                let _ = app.run_line(&l);
                settle(&mut app);
                continue;
            }
            let (before, n0) = (digest(&app), app.undo_count());
            let ok = app.run_line(&l).is_ok();
            settle(&mut app);
            let after = digest(&app);
            if !ok {
                continue;
            }
            let short: String = l.chars().take(70).collect();
            if app.undo_count() > n0 {
                checked += 1;
                let k = app.undo_count() - n0;
                for _ in 0..k {
                    app.run_line("cmd core.undo").unwrap();
                }
                let d = diff(&before, &digest(&app));
                if !d.is_empty() {
                    report.push(format!("[{tag}] undo で戻らない: {short} → {:?}", &d[..d.len().min(5)]));
                }
                for _ in 0..k {
                    app.run_line("cmd core.redo").unwrap();
                }
                let d = diff(&after, &digest(&app));
                if !d.is_empty() {
                    report.push(format!(
                        "[{tag}] redo で同じ状態にならない: {short} → {:?}",
                        &d[..d.len().min(5)]
                    ));
                }
            } else {
                let d = diff(&before, &after);
                if !d.is_empty() {
                    report.push(format!(
                        "[{tag}] undo に積まれないのに文書が変わる: {short} → {:?}",
                        &d[..d.len().min(5)]
                    ));
                }
            }
        }
        assert!(checked > 20, "[{tag}] undo を検査したコマンドが少なすぎる: {checked}");
    }
    assert!(report.is_empty(), "\n{}", report.join("\n"));
}

/// 開いた後に解析コマンドが、元と同じく成功する(キャッシュ・結果表・ビューの再構築)
const ANALYSIS: [&str; 12] = [
    "cmd qto.take",
    "cmd qto.price",
    "cmd el.board",
    "cmd plant.mto",
    "cmd plant.clash",
    "cmd struct.check",
    "cmd mep.clash",
    "cmd con.clash",
    "cmd civil.volume",
    "cmd env.",
    "cmd plant.sheet",
    "cmd civil.sheet",
];

#[test]
fn 保存_開く_再保存で一致し_開いた後も解析コマンドが動く() {
    let mut report = Vec::new();
    for (name, ws, tag) in SCRIPTS {
        let mut app = fresh(name, ws);
        let lines = script(name, tag);
        for l in &lines {
            if !replaces_doc(l) || l.starts_with("new ") {
                let _ = app.run_line(l);
                settle(&mut app);
            }
        }
        assert!(
            app.doc.len() > 50,
            "[{tag}] 台本でモデルができていない: {}",
            app.doc.len()
        );
        let dir = std::env::temp_dir().join(format!("daidalos-consistency-{tag}"));
        let (f1, f2) = (dir.join("a.dai"), dir.join("b.dai"));
        for f in [&f1, &f2] {
            let _ = std::fs::remove_file(f);
        }
        app.save_project(Some(&f1)).unwrap();
        let mut app2 = App::factory2((1000, 700));
        app2.open_project(&f1).unwrap();
        let d = diff(&digest(&app), &digest(&app2));
        if !d.is_empty() {
            report.push(format!("[{tag}] 開いた結果が違う: {:?}", &d[..d.len().min(6)]));
        }
        app2.save_project(Some(&f2)).unwrap();
        let mut app3 = App::factory2((1000, 700));
        app3.open_project(&f2).unwrap();
        let d = diff(&digest(&app2), &digest(&app3));
        if !d.is_empty() {
            report.push(format!("[{tag}] 再保存の結果が違う: {:?}", &d[..d.len().min(6)]));
        }
        // 開いた後の解析(元で成功したものは、開いた後も成功する)
        app2.workspace = ws.into();
        for l in lines.iter().filter(|l| ANALYSIS.iter().any(|a| l.starts_with(a))) {
            if app.run_line(l).is_ok() {
                settle(&mut app);
                if let Err(e) = app2.run_line(l) {
                    report.push(format!("[{tag}] 開いた後に失敗: {l:.60} → {e}"));
                }
                settle(&mut app2);
            }
        }
    }
    assert!(report.is_empty(), "\n{}", report.join("\n"));
}

/// 設計モデルの材質を変えると、レンダ(同じ Geometry・同じ材質)の結果が変わる
#[test]
fn モデルの材質を変えるとレンダの画像が変わる() {
    let mut app = App::factory2((1000, 700));
    app.workspace = "render".into();
    let shot = |app: &mut App, color: &str| {
        app.run_line(&format!(
            r#"cmd rd.material {{"target": "Wall", "color": "{color}", "rough": 0.7}}"#
        ))
        .unwrap();
        app.run_line(r#"cmd rd.start {"spp": 4, "width": 64, "height": 36}"#)
            .unwrap();
        app.render.wait();
        app.render.image().unwrap().2
    };
    let a = shot(&mut app, "#ffffff");
    let b = shot(&mut app, "#c01010");
    assert_ne!(a, b, "壁の材質が画像に反映されない");
}
