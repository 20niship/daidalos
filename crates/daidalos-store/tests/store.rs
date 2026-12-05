use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use daidalos_core::components::Name;
use daidalos_core::{Document, ElementId, Op, Source};
use daidalos_store::{AutoSave, SCHEMA_VERSION, Store, StoreError};
use daidalos_testkit::{Ratio, Section, factory2_with_rules};

/// 一時ファイル。テストの終わりに消す
struct Tmp(PathBuf);

impl Tmp {
    fn new(name: &str) -> Self {
        Tmp(std::env::temp_dir().join(format!("daidalos-{}-{name}.dai", std::process::id())))
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

type Dump = BTreeMap<(ElementId, String), String>;

fn dump(doc: &Document) -> Dump {
    doc.elements()
        .into_iter()
        .flat_map(|id| {
            doc.component_names(id)
                .into_iter()
                .map(move |c| ((id, c.clone()), String::from_utf8(doc.encode(id, &c).unwrap()).unwrap()))
        })
        .collect()
}

fn registered() -> Document {
    let mut d = Document::new();
    daidalos_testkit::register(&mut d);
    d
}

fn reload(path: &Tmp) -> Document {
    let mut d = registered();
    Store::open(&path.0).unwrap().load(&mut d).unwrap();
    d
}

fn beams(doc: &Document) -> Vec<ElementId> {
    doc.query::<(&ElementId, &Name)>()
        .iter()
        .filter(|(_, n)| n.0.starts_with("大梁"))
        .map(|(id, _)| *id)
        .collect()
}

fn set_section(doc: &mut Document, ids: &[ElementId], s: &str) {
    let mut tx = doc.begin("断面変更");
    for &id in ids {
        tx.set(id, Section(s.into())).unwrap();
    }
    tx.commit(Op::new("struct.section", Source::Ui));
}

/// M1 完了条件: 梁の断面変更 → Undo → Redo → 保存 → 読み込みで同じ状態に戻る
#[test]
fn undo_redo_save_load_round_trip() {
    let f = Tmp::new("roundtrip");
    let (mut doc, mut dag) = factory2_with_rules();
    let b = beams(&doc)[10];
    let original = dump(&doc);

    set_section(&mut doc, &[b], "H-300×150");
    dag.recompute(&mut doc);
    let changed = dump(&doc);
    assert_ne!(changed, original);

    doc.undo();
    dag.recompute(&mut doc);
    assert_eq!(dump(&doc), original);

    doc.redo();
    dag.recompute(&mut doc);
    assert_eq!(dump(&doc), changed);

    Store::create(&f.0).unwrap().save(&mut doc).unwrap();
    let loaded = reload(&f);
    assert_eq!(dump(&loaded), changed);
    assert_eq!(loaded.next_id(), doc.next_id());
    assert_eq!(loaded.oplog(), doc.oplog());
    assert_eq!(loaded.get::<Section>(b).unwrap().0, "H-300×150");
    assert!(loaded.get::<Ratio>(b).unwrap().0 > 1.0);
}

#[test]
fn differential_save_writes_only_changed_rows() {
    let f = Tmp::new("diff");
    let (mut doc, mut dag) = factory2_with_rules();
    let mut store = Store::create(&f.0).unwrap();
    assert!(store.save(&mut doc).unwrap().full);

    let ten = &beams(&doc)[..10];
    set_section(&mut doc, ten, "H-400×200");
    dag.recompute(&mut doc);
    let s = store.save(&mut doc).unwrap();
    assert!(!s.full);
    // 断面・検定比・重量 × 10 本
    assert_eq!(s.rows, 30);
    assert_eq!(dump(&reload(&f)), dump(&doc));

    // 削除と、その Undo も差分で書ける
    let mut tx = doc.begin("削除");
    tx.despawn(ten[0]).unwrap();
    tx.commit(Op::new("core.delete", Source::Ui));
    store.save(&mut doc).unwrap();
    assert!(!reload(&f).contains(ten[0]));
    doc.undo();
    store.save(&mut doc).unwrap();
    assert_eq!(dump(&reload(&f)), dump(&doc));
}

#[test]
fn unknown_components_survive_without_their_plugin() {
    let (a, b) = (Tmp::new("unknown-a"), Tmp::new("unknown-b"));
    let (mut doc, _) = factory2_with_rules();
    Store::create(&a.0).unwrap().save(&mut doc).unwrap();

    // testkit を登録していないアプリで開いて編集し、別名で保存する
    let mut bare = Document::new();
    Store::open(&a.0).unwrap().load(&mut bare).unwrap();
    assert!(bare.plugins().contains_key("testkit"));
    let col = beams(&bare)[0];
    let mut tx = bare.begin("名前");
    tx.set(col, Name("改名".into())).unwrap();
    tx.commit(Op::new("test", Source::Api));
    Store::create(&b.0).unwrap().save(&mut bare).unwrap();

    let back = reload(&b);
    let mut expected = dump(&doc);
    expected.insert((col, "Name".into()), "\"改名\"".into());
    assert_eq!(dump(&back), expected);
    assert!(back.get::<Ratio>(col).is_some());
    assert_eq!(back.get::<Ratio>(col), doc.get::<Ratio>(col));
}

#[test]
fn schema_versions() {
    let f = Tmp::new("schema");
    // 空の SQLite(版 0)は最新版へ移行される
    std::fs::File::create(&f.0).unwrap();
    drop(Store::open(&f.0).unwrap());
    assert_eq!(user_version(&f), SCHEMA_VERSION);

    set_user_version(&f, SCHEMA_VERSION + 1);
    assert!(matches!(Store::open(&f.0), Err(StoreError::TooNew { .. })));
}

fn user_version(f: &Tmp) -> u32 {
    let c = rusqlite::Connection::open(&f.0).unwrap();
    c.pragma_query_value(None, "user_version", |r| r.get(0)).unwrap()
}

fn set_user_version(f: &Tmp, v: u32) {
    rusqlite::Connection::open(&f.0)
        .unwrap()
        .pragma_update(None, "user_version", v)
        .unwrap();
}

#[test]
fn mesh_cache_and_autosave() {
    let f = Tmp::new("mesh");
    let (mut doc, _) = factory2_with_rules();
    let mut store = Store::create(&f.0).unwrap();
    let mut auto = AutoSave::new(Duration::ZERO);
    assert!(auto.tick(&mut store, &mut doc).unwrap());
    assert!(!auto.tick(&mut store, &mut doc).unwrap());

    let b = beams(&doc)[0];
    store.put_mesh(b, 0, 42, &[1, 2, 3]).unwrap();
    assert_eq!(store.mesh(b, 0).unwrap(), Some((42, vec![1, 2, 3])));
    assert_eq!(store.mesh(b, 1).unwrap(), None);
}
