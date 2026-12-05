use arrow_array::types::UInt32Type;
use arrow_array::{Array, DictionaryArray, LargeStringArray, UInt64Array};
use bevy_ecs::component::Component;
use daidalos_core::components::{Kind, Name, TypeRef};
use daidalos_core::{Change, ChangeSet, ComponentInfo, Document, ElementId, Op, Source};
use daidalos_units::Unit;
use serde::{Deserialize, Serialize};

#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Section {
    name: String,
    area: f64,
}

fn doc() -> Document {
    let mut d = Document::new();
    d.register::<Section>(ComponentInfo::new("Section", "dd.struct").unit(Unit::M2))
        .unwrap();
    d
}

fn op() -> Op {
    Op::new("test", Source::Api)
}

fn sec(name: &str) -> Section {
    Section {
        name: name.into(),
        area: 1e-2,
    }
}

fn beam(d: &mut Document, s: &str) -> ElementId {
    let mut tx = d.begin("梁");
    let id = tx.spawn();
    tx.set(id, Kind::Beam).unwrap();
    tx.set(id, sec(s)).unwrap();
    tx.commit(op());
    id
}

#[test]
fn undo_redo_and_despawn() {
    let mut d = doc();
    let b = beam(&mut d, "H-500×200");
    let mut tx = d.begin("断面変更");
    tx.set(b, sec("H-400×200")).unwrap();
    tx.commit(op().args(serde_json::json!({"section": "H-400×200"})));
    assert_eq!(d.get::<Section>(b).unwrap().name, "H-400×200");

    assert!(d.undo());
    assert_eq!(d.get::<Section>(b).unwrap().name, "H-500×200");
    assert!(d.redo());
    assert_eq!(d.get::<Section>(b).unwrap().name, "H-400×200");

    let mut tx = d.begin("削除");
    tx.despawn(b).unwrap();
    tx.commit(op());
    assert!(!d.contains(b));
    d.undo();
    assert_eq!(d.get::<Kind>(b), Some(&Kind::Beam));
    assert_eq!(d.oplog().len(), 3);
    assert_eq!(d.oplog()[1].op.args["section"], "H-400×200");

    // 全部戻すと要素はなく、ID は再利用しない
    while d.undo() {}
    assert!(d.is_empty());
    assert_eq!(beam(&mut d, "x"), ElementId(b.0 + 1));
}

#[test]
fn dropped_tx_rolls_back() {
    let mut d = doc();
    let b = beam(&mut d, "a");
    {
        let mut tx = d.begin("捨てる");
        tx.set(b, sec("b")).unwrap();
        tx.spawn();
    }
    assert_eq!(d.get::<Section>(b).unwrap().name, "a");
    assert_eq!(d.len(), 1);
    assert_eq!(d.undo_len(), 1);
}

#[test]
fn type_parameters_are_inherited_and_overridable() {
    let mut d = doc();
    let t = beam(&mut d, "H-500×200");
    let b = {
        let mut tx = d.begin("梁");
        let b = tx.spawn();
        tx.set(b, TypeRef(t)).unwrap();
        tx.commit(op());
        b
    };
    assert_eq!(d.get_inherited::<Section>(b).unwrap().name, "H-500×200");
    let mut tx = d.begin("上書き");
    tx.set(b, sec("H-300×150")).unwrap();
    tx.commit(op());
    assert_eq!(d.get_inherited::<Section>(b).unwrap().name, "H-300×150");
}

#[test]
fn changeset_diff_and_partial_apply() {
    let mut d = doc();
    let a = beam(&mut d, "a");
    let b = beam(&mut d, "b");
    let snap = d.snapshot();
    let cs = std::thread::scope(|s| {
        s.spawn(|| {
            let mut cs = ChangeSet::new("最適化");
            cs.set(&snap, a, &sec("a")).unwrap(); // 変化なし
            cs.set(&snap, b, &sec("B")).unwrap();
            cs.set(&snap, a, &Name("梁A".into())).unwrap();
            cs
        })
        .join()
        .unwrap()
    });
    let diff = cs.diff(&d).unwrap();
    assert_eq!(diff.len(), 2);
    assert!(matches!(&diff[0], Change::Set { id, before: Some(_), .. } if *id == b));

    d.apply(&cs, op(), |_, p| p.component == "Section").unwrap();
    assert_eq!(d.get::<Section>(b).unwrap().name, "B");
    assert_eq!(d.get::<Name>(a), None);
    d.undo();
    assert_eq!(d.get::<Section>(b).unwrap().name, "b");
}

#[test]
fn query_and_arrow() {
    let mut d = doc();
    for i in 0..5 {
        beam(&mut d, &format!("H-{i}"));
    }
    let n = d
        .query::<(&ElementId, &Section)>()
        .iter()
        .filter(|(_, s)| s.name.as_str() > "H-2")
        .count();
    assert_eq!(n, 2);

    let t = d.to_arrow("Section").unwrap();
    assert_eq!(t.num_rows(), 5);
    let names: Vec<_> = t.schema().fields().iter().map(|f| f.name().clone()).collect();
    assert_eq!(names, ["id", "name", "area"]);
    let ids = t.column(0).as_any().downcast_ref::<UInt64Array>().unwrap();
    assert_eq!(ids.len(), 5);

    let k = d.to_arrow("Kind").unwrap();
    // 値のない enum は辞書符号化した文字列になる
    let kind = k
        .column(1)
        .as_any()
        .downcast_ref::<DictionaryArray<UInt32Type>>()
        .unwrap();
    let values = kind.values().as_any().downcast_ref::<LargeStringArray>().unwrap();
    assert_eq!(values.value(kind.keys().value(0) as usize), "Beam");
    assert_eq!(d.to_arrow("Name").unwrap().num_rows(), 0);
}
