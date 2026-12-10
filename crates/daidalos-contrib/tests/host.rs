use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use daidalos_command::{CommandError, Context, Exec, Handler, Source, Tier};
use daidalos_contrib::{Conflict, Dispatch, Host, HostError, Loader, Manifest, NativePlugin, write_dummy_plugins};
use daidalos_core::components::Name;
use daidalos_core::{ChangeSet, Document, ElementId, Op, Snapshot};
use daidalos_job::{JobCtx, JobError, Output, Status};
use serde_json::{Value, json};

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn roots() -> Vec<PathBuf> {
    vec![repo().join("domains"), repo().join("plugins")]
}

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("daidalos-contrib-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn write(dir: &Path, name: &str, toml: &str) {
    std::fs::create_dir_all(dir.join(name)).unwrap();
    std::fs::write(dir.join(name).join("plugin.toml"), toml).unwrap();
}

fn manifest(toml: &str) -> (PathBuf, Manifest) {
    let p = PathBuf::from("test/plugin.toml");
    let m = Manifest::parse(toml, &p).unwrap();
    (p, m)
}

/// モックの 20 プラグイン + テスト用のもの
fn host_with(extra: &[&str]) -> Host {
    let mut ms: Vec<_> = daidalos_contrib::discover(&roots())
        .into_iter()
        .map(|p| {
            let m = Manifest::read(&p).unwrap();
            (p, m)
        })
        .collect();
    ms.extend(extra.iter().map(|t| manifest(t)));
    Host::new(ms)
}

#[test]
fn mock_plugins_all_registered() {
    let h = Host::load(&roots());
    assert!(h.broken().is_empty(), "{:?}", h.broken());
    assert_eq!(h.plugins().len(), 22);
    assert!(
        h.plugins().iter().all(|p| p.is_enabled()),
        "{:?}",
        h.plugins().iter().map(|p| &p.disabled).collect::<Vec<_>>()
    );
    // モックの 128 + core.redo + core.io の追加 6 + arch.edit + core.save 系 3 + civil.landxml + struct.view + M10 の実コマンド化(elec/mep) + M14 の土木 13 + 住宅(arch 4・struct 3)+ 機械(mech 11)+ M14 の dd.plant 6 + dd.rc 6 + qto.rules・core.project + plant.ifc_link・mep.fittings + arch の拘束・永続寸法・ドア反転 10 + io.measure・io.issues + ADS の分割線・領域・申請図書 3 + 集計表・EQ 寸法・文字・タグ・キーノート 5 + arch.sheettable + 通り芯・室の連動 8 + ギズモ(core.place・mech.move・mech.rotate)3
    assert_eq!(h.registry().len(), 320);
    let ws: Vec<&str> = h.workspaces().iter().map(|w| w.id.as_str()).collect();
    assert_eq!(
        ws,
        [
            "arch",
            "struct",
            "mep",
            "elec",
            "civil",
            "mech",
            "cam",
            "cfd",
            "env",
            "render",
            "qto",
            "pc",
            "construct",
            "factory",
            "dev"
        ]
    );
    // ID は hashira.* でなく dd.*
    assert!(h.plugin("dd.struct").is_some() && h.plugins().iter().all(|p| !p.id().starts_with("hashira")));
    // モックのショートカットはぶつからない。Line は dd.mep と dd.struct、Section は dd.struct と acme.beam-opt が書くので表示する
    let w = |c: &str, p: &[&str]| Conflict::Write {
        component: c.into(),
        plugins: p.iter().map(|x| x.to_string()).collect(),
    };
    // 土木(dd.civil)は橋・擁壁・埋設管の形状と、橋の構造モデルのために、既存の形状・構造の component を書く
    assert_eq!(
        h.conflicts(),
        [
            w("BeamLoad", &["dd.civil", "dd.plant", "dd.struct"]),
            w("Diameter", &["dd.civil", "dd.mep", "dd.plant"]),
            w("EndCond", &["dd.civil", "dd.struct"]),
            w("Equipment", &["dd.elec", "dd.factory", "dd.mep", "dd.plant"]),
            w("GridLine", &["dd.arch", "dd.plant"]),
            w("IfcProps", &["dd.mep", "dd.plant"]),
            w("IfcType", &["dd.mep", "dd.plant"]),
            w("Line", &["dd.arch", "dd.civil", "dd.mep", "dd.plant", "dd.struct"]),
            w("Load", &["dd.civil", "dd.struct"]),
            w("Mass", &["dd.civil", "dd.plant"]),
            w("MepClash", &["dd.mep", "dd.plant"]),
            w("Nozzle", &["dd.mep", "dd.plant"]),
            w("RebarSet", &["dd.arch", "dd.rc"]),
            w("Section", &["dd.civil", "dd.plant", "dd.struct", "acme.beam-opt"]),
            w("Shape", &["dd.mep", "dd.plant"]),
            w("Size", &["dd.civil", "dd.mep", "dd.plant"]),
            w("System", &["dd.civil", "dd.elec", "dd.mep", "dd.plant"]),
            w("Tint", &["dd.plant", "dd.pointcloud", "dd.render"]),
            w(
                "Transform",
                &[
                    "dd.arch",
                    "dd.civil",
                    "dd.elec",
                    "dd.factory",
                    "dd.mech",
                    "dd.mep",
                    "dd.plant"
                ]
            ),
            w("ViewDef", &["dd.arch", "dd.render"]),
        ]
    );
    let r = h.registry();
    assert_eq!(r.get("arch.wall").unwrap().key.as_deref(), Some("Shift W"));
    assert_eq!(r.get("dev.reload").unwrap().key.as_deref(), Some("Ctrl Shift R"));
    assert_eq!(r.iter().filter(|c| c.key.is_some()).count(), 14);
    assert_eq!(r.get("jp.fire").unwrap().tier, Tier::Wasm);
    assert_eq!(r.get("acme.beam-opt.run").unwrap().tier, Tier::Python);
    // 全コマンドがどこかのリボンに置かれている
    let menus = h.menus();
    assert!(r.iter().all(|c| menus.iter().any(|(_, m)| m.command == c.id)));
}

#[test]
fn when_conditions_of_mock() {
    let h = Host::load(&roots());
    let r = h.registry();
    let none = Context::new("struct");
    // [コマンド, 選択の種類, 偽のときの理由]
    let cases = [
        ("core.select.none", "Pipe", "何か選択中"),
        ("struct.section", "Beam", "梁を選択中"),
        ("fac.align", "Equipment", "設備を選択中"),
    ];
    for (id, kind, reason) in cases {
        let c = r.get(id).unwrap();
        assert_eq!(c.enabled(&none), Err(reason.to_string()), "{id}");
        assert_eq!(c.enabled(&Context::new("struct").select(kind, 2)), Ok(()), "{id}");
        assert!(c.enabled(&Context::new("struct").select("Slab", 1)).is_err() || id == "core.select.none");
    }
    // 常に
    assert_eq!(r.get("arch.wall").unwrap().enabled(&none), Ok(()));
    // 柱を選択中(モックでは使うコマンドがないので式で確かめる)
    let col = daidalos_command::Expr::parse("selection.any(Column)").unwrap();
    assert_eq!(col.eval(&none), Err("柱を選択中".into()));
    assert!(col.is_true(&Context::new("x").select("Column", 1)));
    // 元に戻せる変更がある
    let undo = r.get("core.undo").unwrap();
    let mut doc = Document::new();
    let mut cx = Context::new("arch");
    cx.sync(&doc);
    assert_eq!(undo.enabled(&cx), Err("元に戻せる変更がある".into()));
    let mut tx = doc.begin("t");
    tx.spawn();
    tx.commit(Op::new("t", Source::Api));
    cx.sync(&doc);
    assert_eq!(undo.enabled(&cx), Ok(()));
    // 最適化の結果がある
    let apply = r.get("acme.beam-opt.apply").unwrap();
    assert_eq!(apply.enabled(&none), Err("最適化の結果がある".into()));
    assert_eq!(apply.enabled(&none.clone().flag("opt.has_result", true)), Ok(()));
}

#[test]
fn semver_failure_disables_with_reason() {
    let h = host_with(&[
        r#"id = "x.needs-new-struct"
version = "1.0.0"
api = "^0.1"
tier = "python"
requires = ["dd.struct ^2"]
[[contributes.commands]]
id = "x.a"
title = "A""#,
        r#"id = "x.chain"
version = "1.0.0"
api = "^0.1"
tier = "native"
requires = ["x.needs-new-struct"]"#,
        r#"id = "x.missing"
version = "1.0.0"
api = "^0.1"
tier = "native"
requires = ["nobody ^1"]"#,
        r#"id = "x.newapi"
version = "1.0.0"
api = "^0.2"
tier = "wasm""#,
    ]);
    let reason = |id: &str| h.plugin(id).unwrap().disabled.clone().unwrap();
    assert_eq!(
        reason("x.needs-new-struct"),
        "依存先 dd.struct 0.1.0 が ^2 に合いません"
    );
    assert_eq!(reason("x.chain"), "依存先 x.needs-new-struct が無効です");
    assert_eq!(reason("x.missing"), "依存先 nobody がありません");
    assert!(reason("x.newapi").contains("api = \"^0.2\""));
    assert!(h.registry().get("x.a").is_none());
    assert!(h.plugin("acme.beam-opt").unwrap().is_enabled());
}

#[test]
fn bad_manifest_is_reported() {
    let d = tmp("bad");
    write(
        &d,
        "a",
        "id = \"a\"\nversion = \"1.0.0\"\napi = \"^0.1\"\ntier = \"native\"\n[[contributes.commands]]\nid=\"a.x\"\ntitle=\"x\"\nwhen=\"selection.any(\"",
    );
    write(
        &d,
        "b",
        "id = \"b\"\nversion = \"1\"\napi = \"^0.1\"\ntier = \"native\"",
    );
    write(
        &d,
        "c",
        "id = \"c\"\nversion = \"1.0.0\"\napi = \"^0.1\"\ntier = \"native\"\nactivation = [\"onBoot\"]",
    );
    std::fs::write(d.join("signed.dpk"), b"PK").unwrap();
    let h = Host::load(&[d]);
    assert_eq!(h.plugins().len(), 0);
    let msgs: Vec<String> = h.broken().iter().map(|e| e.to_string()).collect();
    assert_eq!(msgs.len(), 4, "{msgs:?}");
    assert!(msgs.iter().any(|m| m.contains("「)」がありません")));
    assert!(msgs.iter().any(|m| m.contains("onBoot")));
    assert!(msgs.iter().any(|m| m.contains(".dpk") && m.contains("M7")));
}

#[test]
fn key_conflict_detected() {
    let mut h = host_with(&[r#"id = "x.keys"
version = "1.0.0"
api = "^0.1"
tier = "native"
[[contributes.commands]]
id = "x.wall2"
title = "別の壁"
workspaces = ["arch"]
[[contributes.commands]]
id = "x.mech-only"
title = "機械だけ"
workspaces = ["mech"]
[[contributes.keybindings]]
key = "shift+w"
command = "x.wall2"
[[contributes.keybindings]]
key = "W shift"
command = "x.mech-only"
[[contributes.keybindings]]
key = "F9"
command = "nothing""#]);
    let keys: Vec<_> = h.conflicts().iter().filter(|c| matches!(c, Conflict::Key(_))).collect();
    // 機械のワークスペースのものは重ならない
    assert_eq!(keys.len(), 1);
    let Conflict::Key(k) = keys[0] else { unreachable!() };
    assert_eq!(k.key, "Shift W");
    assert_eq!(k.commands, ["arch.wall", "x.wall2"]);
    assert!(h.conflicts().contains(&Conflict::Dangling {
        plugin: "x.keys".into(),
        command: "nothing".into()
    }));
    // 後から入れたものが黙って勝たない: どちらも候補として返る
    let cx = Context::new("arch");
    assert_eq!(h.registry().lookup_key("Shift+W", &cx).len(), 2);
    assert_eq!(h.registry().lookup_key("Shift W", &Context::new("mech")).len(), 1);
    h.set_enabled("x.keys", false).unwrap();
    assert!(!h.conflicts().iter().any(|c| matches!(c, Conflict::Key(_))));
}

#[test]
fn duplicate_command_id_is_not_overwritten() {
    let h = host_with(&[r#"id = "x.dup"
version = "1.0.0"
api = "^0.1"
tier = "native"
[[contributes.commands]]
id = "arch.wall"
title = "乗っ取り""#]);
    assert_eq!(h.registry().get("arch.wall").unwrap().title, "壁");
    assert!(h.conflicts().contains(&Conflict::Command {
        id: "arch.wall".into(),
        plugins: vec!["dd.arch".into(), "x.dup".into()]
    }));
}

#[test]
fn lazy_activation() {
    let mut h = Host::load(&roots());
    assert!(h.plugins().iter().all(|p| !p.is_active()));
    let mut on = h.on_workspace("struct");
    on.sort();
    assert_eq!(on, ["acme.beam-opt", "dd.struct"]);
    assert_eq!(h.on_open("C:/data/工場.ifc"), ["core.io"]);
    assert_eq!(h.on_open("scan.e57"), ["dd.pointcloud"]);
    assert!(!h.plugin("dd.mech").unwrap().is_active());
    // 実装はまだないので「未実装」。呼ぶとプラグインが読み込まれる
    let mut doc = Document::new();
    let r = h.execute(&mut doc, &Context::new("mech"), "mech.hole", Value::Null, Source::Ui);
    assert!(
        matches!(r, Err(HostError::Command(CommandError::NotImplemented(ref id))) if id == "mech.hole"),
        "{r:?}"
    );
    assert!(h.plugin("dd.mech").unwrap().is_active());
    // ext.openfoam は dd.cfd に依存するので一緒に読み込まれる
    let _ = h.execute(&mut doc, &Context::new("cfd"), "ofoam.run", Value::Null, Source::Python);
    assert!(h.plugin("dd.cfd").unwrap().is_active());
    let active = h.plugins().iter().filter(|p| p.is_active()).count();
    assert_eq!(active, 7);
}

#[test]
fn disabling_removes_contributions() {
    let mut h = Host::load(&roots());
    let n = h.registry().len();
    h.set_enabled("dd.struct", false).unwrap();
    // dd.struct の 13 と、依存する acme.beam-opt の 2 つが消える
    assert_eq!(h.registry().len(), n - 16);
    assert!(h.registry().get("struct.beam").is_none());
    assert!(h.registry().get("acme.beam-opt.run").is_none());
    assert_eq!(
        h.plugin("acme.beam-opt").unwrap().disabled.as_deref(),
        Some("依存先 dd.struct が無効です")
    );
    assert!(h.workspaces().iter().all(|w| w.id != "struct"));
    assert!(h.menus().iter().all(|(p, _)| *p != "dd.struct"));
    // ほかのワークスペースの arch.sectionview の構造タブ分のメニューは dd.arch のものなので残る
    assert!(h.menus().iter().any(|(_, m)| m.at == "ribbon/struct/図面"));
    // dd.struct を外すと、構造の component を書く重なりは消える(形状の component は土木・設備・工場の重なりが残る)
    assert!(
        h.conflicts().iter().all(|c| match c {
            Conflict::Write { plugins, .. } => !plugins.iter().any(|p| p == "dd.struct"),
            _ => false,
        }),
        "{:?}",
        h.conflicts()
    );
    let mut doc = Document::new();
    assert!(
        h.execute(
            &mut doc,
            &Context::new("struct"),
            "struct.beam",
            Value::Null,
            Source::Ui
        )
        .is_err()
    );
    h.set_enabled("dd.struct", true).unwrap();
    assert_eq!(h.registry().len(), n);
}

/// テスト用の native プラグイン: Name を書く・Tag を書く(宣言外)・遅い
struct Writer {
    loads: Arc<AtomicUsize>,
}

impl Handler for Writer {
    fn call(&self, command: &str, cx: &mut Exec<'_>) -> Result<Value, CommandError> {
        let id = ElementId(cx.args()["id"].as_u64().unwrap());
        match command {
            "w.name" => cx.set(id, Name("書いた".into()))?,
            "w.tag" => cx.set_value(id, "Tag", Some(json!(["x"])))?,
            "w.slow" => std::thread::sleep(Duration::from_millis(20)),
            _ => return Err(CommandError::NotImplemented(command.into())),
        }
        Ok(json!({ "loads": self.loads.load(Ordering::Relaxed) }))
    }
}

impl NativePlugin for Writer {
    fn job(&self, _: &str, snapshot: &Snapshot, args: &Value, cx: &JobCtx) -> Result<Output, JobError> {
        let id = ElementId(args["id"].as_u64().unwrap());
        cx.progress(0.5)?;
        let mut cs = ChangeSet::new("ジョブで書いた");
        cs.set(snapshot, id, &Name("ジョブ".into()))
            .map_err(|e| JobError::Failed(e.to_string()))?;
        Ok(Output::ChangeSet(cs))
    }
}

struct WriterLoader(Arc<AtomicUsize>);

impl Loader for WriterLoader {
    fn load(&self, _: &Manifest, _: &Path) -> Result<Arc<dyn NativePlugin>, String> {
        self.0.fetch_add(1, Ordering::Relaxed);
        Ok(Arc::new(Writer { loads: self.0.clone() }))
    }
}

const WRITER: &str = r#"id = "w"
version = "1.0.0"
api = "^0.1"
tier = "native"
[permissions]
write = ["Name"]
[[contributes.commands]]
id = "w.name"
title = "名前を書く"
[[contributes.commands.args]]
name = "id"
type = "integer"
required = true
[[contributes.commands]]
id = "w.tag"
title = "タグを書く"
[[contributes.commands.args]]
name = "id"
type = "integer"
required = true
[[contributes.commands]]
id = "w.slow"
title = "遅い"
[[contributes.commands.args]]
name = "id"
type = "integer"
required = true"#;

fn writer_host(loads: &Arc<AtomicUsize>) -> (Host, Document, ElementId) {
    let mut h = Host::new(vec![manifest(WRITER)]);
    h.set_loader(Tier::Native, Arc::new(WriterLoader(loads.clone())));
    let mut doc = Document::new();
    let mut tx = doc.begin("要素");
    let e = tx.spawn();
    tx.commit(Op::new("t", Source::Api));
    (h, doc, e)
}

#[test]
fn single_path_permission_and_oplog() {
    let loads = Arc::new(AtomicUsize::new(0));
    let (mut h, mut doc, e) = writer_host(&loads);
    let cx = Context::new("arch");
    let r = h
        .execute(&mut doc, &cx, "w.name", json!({ "id": e.0 }), Source::Mcp)
        .unwrap();
    assert_eq!(r, Dispatch::Done(json!({ "loads": 1 })));
    assert_eq!(doc.get::<Name>(e), Some(&Name("書いた".into())));
    let last = doc.oplog().last().unwrap();
    assert_eq!((last.op.command.as_str(), last.op.source), ("w.name", Source::Mcp));
    assert_eq!(last.op.args, json!({ "id": e.0 }));
    // 宣言外の component への書き込みは拒否され、Tx ごと戻る
    let undo = doc.undo_len();
    let r = h.execute(&mut doc, &cx, "w.tag", json!({ "id": e.0 }), Source::Python);
    assert!(
        matches!(r, Err(HostError::Command(CommandError::Permission { ref component, .. })) if component == "Tag"),
        "{r:?}"
    );
    assert_eq!(doc.undo_len(), undo);
    assert_eq!(doc.get_value(e, "Tag").unwrap(), None);
    // 引数の検査
    let r = h.execute(&mut doc, &cx, "w.name", json!({}), Source::Cli);
    assert!(matches!(r, Err(HostError::Command(CommandError::Args { .. }))), "{r:?}");
    assert_eq!(h.plugin("w").unwrap().stat.calls, 3);
}

#[test]
fn over_budget_goes_to_job_and_changeset_is_confirmed() {
    let loads = Arc::new(AtomicUsize::new(0));
    let (mut h, mut doc, e) = writer_host(&loads);
    h.set_budget(Duration::from_millis(5));
    let log = h.jobs().subscribe();
    let cx = Context::new("arch");
    let args = json!({ "id": e.0 });
    assert!(matches!(
        h.execute(&mut doc, &cx, "w.slow", args.clone(), Source::Ui),
        Ok(Dispatch::Done(_))
    ));
    assert!(h.plugin("w").unwrap().over_budget);
    assert!(h.plugin("w").unwrap().stat.max >= Duration::from_millis(20));
    let Ok(Dispatch::Job(job)) = h.execute(&mut doc, &cx, "w.name", args, Source::Ui) else {
        panic!()
    };
    assert_eq!(h.jobs().wait(job), Some(Status::Done));
    assert!(h.jobs().poll(&mut doc).unwrap().is_empty());
    // 確認するまでは適用されない
    assert_eq!(doc.get::<Name>(e), None);
    assert_eq!(h.jobs().pending().count(), 1);
    assert!(h.jobs().confirm(&mut doc, job, |_, _| true).unwrap());
    assert_eq!(doc.get::<Name>(e), Some(&Name("ジョブ".into())));
    let lines: Vec<_> = log.try_iter().collect();
    assert!(
        lines
            .iter()
            .any(|ev| matches!(ev, daidalos_job::Event::Log(l) if l.message.contains("予算")))
    );
}

#[test]
fn hot_reload() {
    let d = tmp("reload");
    write(&d, "w", WRITER);
    let loads = Arc::new(AtomicUsize::new(0));
    let mut h = Host::load(std::slice::from_ref(&d));
    h.set_loader(Tier::Native, Arc::new(WriterLoader(loads.clone())));
    h.activate("w").unwrap();
    std::fs::write(d.join("w/plugin.toml"), WRITER.replace("名前を書く", "名前を書き込む")).unwrap();
    h.reload("w").unwrap();
    assert_eq!(loads.load(Ordering::Relaxed), 2);
    assert_eq!(h.registry().get("w.name").unwrap().title, "名前を書き込む");
    // 壊れた manifest では今のものを残す
    std::fs::write(d.join("w/plugin.toml"), "id = ").unwrap();
    assert!(h.reload("w").is_err());
    assert!(h.registry().get("w.name").is_some());
}

#[test]
fn two_hundred_dummy_plugins_load_fast() {
    let d = tmp("dummy");
    write_dummy_plugins(&d, 200).unwrap();
    let mut roots = roots();
    roots.push(d);
    let t = Instant::now();
    let h = Host::load(&roots);
    let dt = t.elapsed();
    assert_eq!(h.plugins().len(), 222);
    assert_eq!(h.registry().len(), 320 + 1000);
    assert!(h.broken().is_empty());
    // 起動全体の予算 1.5 秒のうち、ここに使ってよいのは一部。デバッグビルドでも余裕を持って収まること
    assert!(dt < Duration::from_millis(500), "{dt:?}");
}

#[test]
fn dependency_cycle_is_disabled() {
    let m = |id: &str, dep: &str| {
        manifest(&format!(
            "id = \"{id}\"\nversion = \"1.0.0\"\napi = \"^0.1\"\ntier = \"native\"\nrequires = [\"{dep}\"]\n"
        ))
    };
    let mut h = Host::new(vec![m("x.a", "x.b"), m("x.b", "x.a")]);
    assert!(h.plugin("x.a").unwrap().disabled.as_deref().unwrap().contains("循環"));
    assert!(h.activate("x.a").is_err());
}
