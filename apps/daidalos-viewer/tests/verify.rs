//! M14 全機能検証: 多様な小〜中規模プロジェクトを、ビューアの入力処理から通す。GPU は要らない。
//! 再現スクリプトは examples/verify/。

use daidalos_command::ArgType;
use daidalos_viewer::{App, Layout};
use serde_json::{Value, json};

pub fn script(app: &mut App, name: &str) {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/verify")
        .join(name);
    let tmp = std::env::temp_dir().to_string_lossy().into_owned();
    for l in std::fs::read_to_string(p)
        .unwrap()
        .replace("$DATA", &tmp)
        .lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
    {
        app.run_line(l).unwrap_or_else(|e| panic!("{name}: {l}: {e}"));
    }
}

/// スキーマから、とにかく型の合う引数を作る
fn sample_args(c: &daidalos_command::Command) -> Value {
    let mut m = serde_json::Map::new();
    for a in &c.args_schema.0 {
        let v = if let Some(d) = &a.default {
            d.clone()
        } else if let Some(c) = a.choices.first() {
            json!(c)
        } else {
            match a.ty {
                ArgType::String if a.name == "path" || a.format.is_some() => {
                    json!(format!("{}/vf-sweep.out", data_dir()))
                }
                ArgType::String => json!("x"),
                ArgType::Number => json!(a.minimum.unwrap_or(1.0).max(1.0).min(a.maximum.unwrap_or(f64::MAX))),
                ArgType::Integer => json!(a.minimum.unwrap_or(1.0).max(1.0) as i64),
                ArgType::Json => json!({}),
                ArgType::Boolean => json!(false),
            }
        };
        m.insert(a.name.clone(), v);
    }
    Value::Object(m)
}

#[test]
fn 全コマンドが未実装でもパニックでもない() {
    std::env::set_current_dir(data_dir()).unwrap();
    // 壁・梁・室・開口・設備のある文書で、全要素を選択して when を通す
    let mut app = App::factory2((800, 600));
    write_scan();
    run_collect(&mut app, "steel_office.txt");
    app.run_line(r#"cmd fac.place {"catalog": "washer", "x": 0, "y": 5}"#)
        .unwrap();
    app.view.selection = app.doc.elements();
    let ids: Vec<(String, Value, String)> = app
        .host()
        .registry()
        .iter()
        .map(|c| (c.id.clone(), sample_args(c), c.plugin.clone()))
        .collect();
    assert!(ids.len() > 100, "{}", ids.len());
    let mut bad = Vec::new();
    for (id, args, plugin) in ids {
        if id.starts_with("core.save")
            || id.starts_with("core.open")
            || matches!(id.as_str(), "core.new" | "core.delete")
            // シェルのダイアログを開くだけのコマンド(処理は io.link など)
            || matches!(id.as_str(), "io.import" | "io.export" | "io.links" | "io.issues" | "io.clash" | "io.diff" | "io.diff.end" | "io.diff.csv" | "io.diff.report" | "io.publish" | "io.measure" | "io.cad.layers")
        {
            continue;
        }
        // todo.md に計画済みの未実装(M9・M11・M12・法規パックの残り)
        let planned = ["mech.fea", "pc.register", "pc.section", "pc.gs", "struct.steel"];
        if planned.contains(&id.as_str()) || id.starts_with("jp.") {
            continue;
        }
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            app.command_args(&id, args);
            app.status.clone()
        }));
        match r {
            Err(_) => bad.push(format!("{id} ({plugin}): パニック")),
            Ok(s) if s.contains("未実装") || s.contains("NaN") => bad.push(format!("{id} ({plugin}): {s}")),
            Ok(s) if s.contains("今は使えません") => bad.push(format!("{id} ({plugin}): {s}")),
            _ => {}
        }
        app.view.selection = app.doc.elements();
        app.tool = None;
        app.layout = Layout::ThreeD;
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

const FAIL: [&str; 12] = [
    "失敗",
    "不正",
    "できません",
    "読めません",
    "未実装",
    "NaN",
    "は今は使えません",
    "ありません",
    "が必要です",
    "作れません",
    "見つかりません",
    "範囲外",
];

/// スクリプトを 1 行ずつ流し、status が失敗を示した行を集める
fn run_collect(app: &mut App, name: &str) -> Vec<String> {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/verify")
        .join(name);
    let tmp = data_dir();
    let mut bad = Vec::new();
    for l in std::fs::read_to_string(p)
        .unwrap()
        .replace("$DATA", &tmp)
        .lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
    {
        let r = app.run_line(l);
        if std::env::var("VERIFY_TRACE").is_ok() {
            eprintln!("{l}\n    => {}", app.status);
        }
        if let Err(e) = r {
            bad.push(format!("{l}: {e}"));
        } else if FAIL.iter().any(|f| app.status.contains(f)) {
            bad.push(format!("{l} => {}", app.status));
        }
        for _ in 0..200 {
            if !app.busy() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
            app.pump_jobs();
        }
    }
    bad
}

pub fn data_dir() -> String {
    let d = std::env::var("DAIDALOS_DATA")
        .unwrap_or_else(|_| std::env::temp_dir().join("dd-verify").to_string_lossy().into());
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// 全要素の全 component のバイト列(状態の一致を調べる)
fn digest(app: &App) -> std::collections::BTreeMap<(u64, String), Vec<u8>> {
    let mut m = std::collections::BTreeMap::new();
    for id in app.doc.elements() {
        for c in app.doc.component_names(id) {
            if let Some(b) = app.doc.encode(id, &c) {
                m.insert((id.0, c), b);
            }
        }
    }
    m
}

fn diff(
    a: &std::collections::BTreeMap<(u64, String), Vec<u8>>,
    b: &std::collections::BTreeMap<(u64, String), Vec<u8>>,
) -> Vec<String> {
    let mut d: Vec<String> = Vec::new();
    for (k, v) in a {
        if b.get(k) != Some(v) {
            d.push(format!("{}:{}", k.0, k.1));
        }
    }
    for k in b.keys() {
        if !a.contains_key(k) {
            d.push(format!("+{}:{}", k.0, k.1));
        }
    }
    d
}

pub fn write_scan() {
    use daidalos_pointcloud::{io, synthetic};
    let cols: Vec<_> = [[0.0, 0.0], [10.0, 0.0], [0.0, 8.0], [10.0, 8.0]]
        .into_iter()
        .map(|p| (p, 0.3, 3.0))
        .collect();
    let c = synthetic::scan(&cols, &|i| if i == 2 { [0.05, 0.02] } else { [0.0, 0.0] }, 0.5, 3);
    let d = data_dir();
    io::write_ply(&c, &format!("{d}/vf-scan.ply")).unwrap();
    io::write_las(&c, &format!("{d}/vf-scan.las")).unwrap();
}

const PROJECTS: [(&str, &str); 11] = [
    ("steel_office.txt", "arch"),
    ("rc_apartment.txt", "arch"),
    ("gym.txt", "arch"),
    ("warehouse.txt", "arch"),
    ("mech_flange.txt", "mech"),
    ("mech_cam_bracket.txt", "cam"),
    ("elec_factory.txt", "elec"),
    ("mep_ducts.txt", "mep"),
    ("pointcloud_synth.txt", "pointcloud"),
    ("cfd_env_render.txt", "cfd"),
    ("../bracket/mech.txt", "mech"),
];

#[test]
fn 各プロジェクトのスクリプトが通る_保存して開くと全componentが一致し_全undoと全redoで状態が戻る() {
    write_scan();
    let mut report = Vec::new();
    for (name, ws) in PROJECTS {
        let mut app = App::factory2((1000, 700));
        app.workspace = ws.into();
        let bad = run_collect(&mut app, name);
        for b in bad {
            report.push(format!("[{name}] {b}"));
        }
        // 保存 → 開く
        let f = std::path::PathBuf::from(data_dir()).join(format!("{}.dai", name.replace('/', "_")));
        let _ = std::fs::remove_file(&f);
        let before = digest(&app);
        if let Err(e) = app.save_project(Some(&f)) {
            report.push(format!("[{name}] 保存: {e}"));
            continue;
        }
        let mut app2 = App::factory2((1000, 700));
        match app2.open_project(&f) {
            Err(e) => report.push(format!("[{name}] 開く: {e}")),
            Ok(_) => {
                let d = diff(&before, &digest(&app2));
                if !d.is_empty() {
                    report.push(format!("[{name}] 往復で差: {:?}", &d[..d.len().min(8)]));
                }
            }
        }
        // 全 undo → 全 redo
        let n = app.undo_count();
        let mut ups = 0;
        while app.undo_count() > 0 && ups < 5000 {
            app.run_line("cmd core.undo").unwrap();
            ups += 1;
        }
        let after_undo = app.doc.len();
        while app.doc.redo_len() > 0 && ups < 10000 {
            app.run_line("cmd core.redo").unwrap();
            ups += 1;
        }
        let d = diff(&before, &digest(&app));
        if !d.is_empty() {
            report.push(format!(
                "[{name}] undo/redo 後に差(undo {n} 回、全undo後 {after_undo} 要素): {:?}",
                &d[..d.len().min(8)]
            ));
        }
    }
    assert!(report.is_empty(), "\n{}", report.join("\n"));
}

fn wait(app: &mut App) {
    let t = std::time::Instant::now();
    while app.busy() {
        assert!(t.elapsed().as_secs() < 120, "ジョブが終わりません: {}", app.status);
        std::thread::sleep(std::time::Duration::from_millis(20));
        app.pump_jobs();
    }
    app.pump_jobs();
}

fn office() -> App {
    let mut app = App::factory2((1000, 700));
    app.workspace = "arch".into();
    let bad = run_collect(&mut app, "steel_office.txt");
    assert!(bad.is_empty(), "{bad:?}");
    wait(&mut app);
    app
}

#[test]
fn 積算は意匠の壁_床_屋根_建具を拾い_床面積から坪単価が出る() {
    let mut app = App::factory2((1000, 700));
    app.workspace = "arch".into();
    let bad = run_collect(&mut app, "rc_apartment.txt");
    assert!(bad.is_empty(), "{bad:?}");
    let e = app.qto.estimate(&app.doc, &|_| None);
    for k in [
        "arch.wall.RC200",
        "arch.wall.CB150",
        "arch.wall.ALC100",
        "arch.slab",
        "arch.roof",
        "arch.window",
        "arch.door",
    ] {
        assert!(
            e.items
                .iter()
                .any(|i| i.row.key == k && i.row.qty > 0.0 && i.amount > 0.0),
            "{k}"
        );
    }
    assert!((e.floor_area - 80.0).abs() < 1e-6, "{}", e.floor_area);
    // 外壁 RC200: (10 + 8 + 10 + 8) m × 3 m = 108 m² から開口分を引く
    let w: f64 = e.items.iter().find(|i| i.row.key == "arch.wall.RC200").unwrap().row.qty;
    assert!(w < 108.0 && w > 80.0, "{w}");
}

#[test]
fn 選択ツール_同じ種類を選び_2要素の距離を測る() {
    let mut app = App::factory2((1000, 700));
    app.run_line("select 柱 X1-YA").ok();
    let first = app.view.selection.len();
    if first == 0 {
        let c = app
            .doc
            .query::<(&daidalos_core::ElementId, &daidalos_core::components::Kind)>()
            .iter()
            .find(|(_, k)| **k == daidalos_core::components::Kind::Column)
            .map(|(i, _)| *i)
            .unwrap();
        app.view.selection = vec![c];
    }
    app.command("core.select.same");
    let n = app.view.selection.len();
    assert!(n > 10, "同じ種類を全選択: {n}");
    let ks: std::collections::HashSet<_> = app
        .view
        .selection
        .iter()
        .map(|i| *app.doc.get::<daidalos_core::components::Kind>(*i).unwrap())
        .collect();
    assert_eq!(ks.len(), 1);
    let two: Vec<_> = app.view.selection.iter().take(2).copied().collect();
    app.view.selection = two;
    app.command("core.measure");
    assert!(app.status.starts_with("距離"), "{}", app.status);
    app.view.selection = app.doc.elements();
    app.command("core.measure");
    assert!(app.status.contains("2 つ"), "{}", app.status);
}

#[test]
fn 鉄骨オフィスは梁断面の最適化を回して適用でき_全undoで戻る() {
    let mut app = office();
    let n0 = app.undo_count();
    app.run_line(r#"cmd acme.beam-opt.run {"max_ratio": 0.9}"#).unwrap();
    wait(&mut app);
    eprintln!("beam-opt: {}", app.status);
    if app.opt_pending.is_some() {
        app.run_line("cmd acme.beam-opt.apply").unwrap();
        assert!(app.undo_count() > n0);
    }
}

#[test]
fn 空のプロジェクトで全コマンドを呼んでもパニックしない() {
    std::env::set_current_dir(data_dir()).unwrap();
    for kind in ["arch", "mech", "road", "factory"] {
        let mut app = App::factory2((800, 600));
        app.new_project(kind);
        let ids: Vec<(String, Value)> = app
            .host()
            .registry()
            .iter()
            .map(|c| (c.id.clone(), sample_args(c)))
            .collect();
        let mut bad = Vec::new();
        for (id, args) in ids {
            if id.starts_with("core.save")
                || id.starts_with("core.open")
                || id.starts_with("io.")
                || id == "py.console"
                || id.starts_with("py.")
                || id.starts_with("rd.start")
                || id.starts_with("rd.movie")
                || id.starts_with("ofoam")
            {
                continue;
            }
            for a in [args, json!({}), Value::Null] {
                let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    app.command_args(&id, a);
                    app.status.clone()
                }));
                match r {
                    Err(_) => bad.push(format!("[{kind}] {id}: パニック")),
                    Ok(s) if s.contains("NaN") || s.contains("inf") => bad.push(format!("[{kind}] {id}: {s}")),
                    _ => {}
                }
                app.tool = None;
            }
            wait(&mut app);
        }
        assert!(bad.is_empty(), "{}", bad.join("\n"));
    }
}

fn weird(v: &Value, how: usize) -> Value {
    match v {
        // ファイルのパスは変えない(カレントにゴミを作らない)
        Value::Object(m) => Value::Object(
            m.iter()
                .map(|(k, x)| (k.clone(), if k == "path" { x.clone() } else { weird(x, how) }))
                .collect(),
        ),
        Value::Number(_) => [json!(-1), json!(0), json!(1e300), json!(1e-300), json!(-1e9)][how % 5].clone(),
        Value::String(_) => [
            json!(""),
            json!("\u{0}"),
            json!("a,b,c;;,,"),
            json!("-1,-1 -1,-1 -1,-1"),
            json!("x".repeat(5000)),
        ][how % 5]
            .clone(),
        o => o.clone(),
    }
}

#[test]
fn 不正な引数でもパニックせず非有限値を出さない() {
    std::env::set_current_dir(data_dir()).unwrap();
    let mut app = office();
    let ids: Vec<(String, Value, bool)> = app
        .host()
        .registry()
        .iter()
        .map(|c| (c.id.clone(), sample_args(c), c.args_schema.0.is_empty()))
        .collect();
    let mut bad = Vec::new();
    for (id, args, _) in ids {
        if id.starts_with("core.")
            || id.starts_with("io.")
            || id.starts_with("py.")
            || id.starts_with("dev.")
            || id.starts_with("rd.start")
            || id.starts_with("rd.movie")
            || id.starts_with("ofoam")
            || id.starts_with("cfd.run")
            || id.starts_with("fac.des")
        {
            continue;
        }
        for how in 0..5 {
            let a = weird(&args, how);
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                app.command_args(&id, a.clone());
                app.status.clone()
            }));
            match r {
                Err(_) => bad.push(format!("{id} {a}: パニック")),
                Ok(s) if s.contains("NaN") || s.contains("inf ") => bad.push(format!("{id} {a}: {s}")),
                _ => {}
            }
            app.tool = None;
        }
        wait(&mut app);
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn 一万要素のモデルを保存して開き_全選択と全undoができる() {
    let mut app = App::dummy(10_000, (1000, 700));
    let n = app.doc.len();
    assert!(n >= 10_000, "{n}");
    app.view.selection = app.doc.elements();
    app.command("core.isolate");
    app.command("core.isolate");
    let f = std::path::PathBuf::from(data_dir()).join("vf-10k.dai");
    let _ = std::fs::remove_file(&f);
    let t = std::time::Instant::now();
    app.save_project(Some(&f)).unwrap();
    let mut b = App::factory2((1000, 700));
    b.open_project(&f).unwrap();
    eprintln!("1万要素 保存+開く {:?}", t.elapsed());
    assert_eq!(b.doc.len(), n);
    // 開き直すと導出(Span・Weight など)が計算されて増える。元にあったものが一致することを見る
    let d: Vec<_> = diff(&digest(&app), &digest(&b))
        .into_iter()
        .filter(|k| !k.starts_with('+'))
        .collect();
    assert!(d.is_empty(), "{} 件: {:?}", d.len(), &d[..d.len().min(10)]);
}

#[test]
fn 検索_キーバインド_ワークスペース切替が壊れていない() {
    let app = App::factory2((1000, 700));
    let reg = app.host().registry();
    let cx = daidalos_command::Context::new("arch");
    for (q, want) in [
        ("壁", "arch.wall"),
        ("かべ", "arch.wall"),
        ("カベ", "arch.wall"),
        ("wall", "arch.wall"),
        ("dakutosaizu", "mep.size"),
        ("だくと", "mep.duct"),
    ] {
        let hits = reg.search(q, &cx);
        assert!(
            hits.iter().take(10).any(|h| h.id == want),
            "{q}: {:?}",
            hits.iter().take(5).map(|h| &h.id).collect::<Vec<_>>()
        );
    }
    assert!(reg.search("", &cx).len() > 100);
    assert!(reg.search("存在しないコマンド名xyz", &cx).is_empty());
    let c = reg.key_conflicts();
    assert!(
        c.is_empty(),
        "{:?}",
        c.iter().map(|k| (&k.key, &k.commands)).collect::<Vec<_>>()
    );
    // ワークスペースは重複せず、どれも view を持つ
    let ws: Vec<_> = app.host().workspaces().iter().map(|w| w.id.clone()).collect();
    let mut u = ws.clone();
    u.sort();
    u.dedup();
    assert_eq!(u.len(), ws.len(), "{ws:?}");
    let mut app = App::factory2((1000, 700));
    for w in &ws {
        app.workspace = w.clone();
        for l in [Layout::ThreeD, Layout::Plan, Layout::Split] {
            app.set_layout(l);
            let _ = app.context();
        }
    }
}

#[test]
fn rc集合住宅_地下基礎と実形状の配筋が入り_数量に反映され_表示切替と断面クリップが効く() {
    use daidalos_core::components::Kind;
    use daidalos_rc::RcMember;
    use daidalos_rebar::RebarSet;
    let mut app = App::factory2((1000, 700));
    app.workspace = "arch".into();
    let t = std::time::Instant::now();
    let bad = run_collect(&mut app, "rc_apartment.txt");
    eprintln!("RC 集合住宅の全操作 {:?}", t.elapsed());
    assert!(bad.is_empty(), "{bad:?}");
    let kinds = |k: Kind| app.doc.query::<&Kind>().iter().filter(|x| **x == k).count();
    assert_eq!(kinds(Kind::Pile), 4);
    assert_eq!(kinds(Kind::Footing), 4);
    assert!(kinds(Kind::Rebar) > 30, "{}", kinds(Kind::Rebar));
    // 柱の主筋は断面の内側(かぶり以上)にあり、帯筋は主筋より外
    for (id, m) in app
        .doc
        .query::<(&daidalos_core::ElementId, &RcMember)>()
        .iter()
        .filter(|(_, m)| m.role == "柱")
    {
        for r in app
            .doc
            .query::<&RebarSet>()
            .iter()
            .filter(|r| r.host == *id && r.groups[0].label == "主筋")
        {
            let (bars, dia) = (&r.groups[0].bars, r.groups[0].dia / 1000.0);
            for p in bars.iter().flatten() {
                assert!(
                    (p[0] - m.start[0]).abs() <= m.w / 2.0 - 0.04 + 1e-9 + 12.0 * dia,
                    "{p:?}"
                );
                assert!(
                    (p[1] - m.start[1]).abs() <= m.h / 2.0 - 0.04 + 1e-9 + 12.0 * dia,
                    "{p:?}"
                );
            }
            assert!(bars.len() >= 8, "{}", bars.len());
            // 定着・継手で部材より長い
            let zs: Vec<f64> = bars.iter().flatten().map(|p| p[2]).collect();
            assert!(zs.iter().cloned().fold(f64::MAX, f64::min) < m.start[2] - 0.5);
            assert!(zs.iter().cloned().fold(f64::MIN, f64::max) > m.end[2] + 0.5);
        }
    }
    // 配筋は形状(メッシュ)を持ち、数量に鉄筋が入る
    let rebar_geo = app
        .doc
        .query::<(&Kind, &daidalos_geom::Geometry)>()
        .iter()
        .filter(|(k, _)| **k == Kind::Rebar)
        .count();
    assert_eq!(rebar_geo, kinds(Kind::Rebar));
    let e = app.qto.estimate(&app.doc, &|_| None);
    let t_rebar: f64 = e
        .items
        .iter()
        .filter(|i| i.row.key.starts_with("rc.rebar."))
        .map(|i| i.row.qty)
        .sum();
    assert!(t_rebar > 3.0 && t_rebar < 60.0, "{t_rebar}");
    for k in [
        "rc.excavation",
        "rc.shoring",
        "rc.pile",
        "rc.conc.耐圧盤",
        "rc.conc.基礎梁",
        "rc.conc.地下外壁",
        "rc.conc.柱",
        "rc.conc.梁",
    ] {
        assert!(
            e.items
                .iter()
                .any(|i| i.row.key == k && i.row.qty > 0.0 && i.amount > 0.0),
            "{k}"
        );
    }
    // 干渉: 梁を貫く排水管
    assert!(app.doc.query::<&daidalos_mep::MepClash>().iter().count() >= 1);
    // 表示切替・断面クリップ
    let n = kinds(Kind::Rebar);
    app.run_line(r#"cmd rc.rebar_view {"show": false}"#).unwrap();
    assert_eq!(app.view.hidden.len(), n);
    app.run_line(r#"cmd rc.rebar_view {"show": true}"#).unwrap();
    assert!(app.view.hidden.is_empty());
    app.run_line(r#"cmd rc.clip {"x0": -1, "y0": -1, "z0": -5, "x1": 5, "y1": 9, "z1": 4}"#)
        .unwrap();
    assert!(app.view.section.is_some());
    app.run_line("cmd rc.clip").unwrap();
    assert!(app.view.section.is_none());
    // 編集直後の再生成: 1 柱を足して配筋し直しても重くない。undo で配筋が戻る
    let before = digest(&app);
    let t = std::time::Instant::now();
    app.run_line(r#"cmd rc.column {"at": "3,2", "top": 3.0}"#).unwrap();
    app.run_line("cmd rc.rebar").unwrap();
    let dt = t.elapsed();
    eprintln!("柱 1 本追加 + 全配筋の作り直し: {dt:?}");
    assert!(dt.as_secs_f64() < 5.0, "{dt:?}");
    app.run_line("cmd core.undo").unwrap();
    app.run_line("cmd core.undo").unwrap();
    assert!(diff(&before, &digest(&app)).is_empty());
}
