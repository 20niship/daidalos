//! 施工: 工程表 → 4D 再生 → 干渉 → 数量 → クレーンを、factory2 でコマンド経由に通す。

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use daidalos_command::{Context, Source};
use daidalos_construct::*;
use daidalos_contrib::{Dispatch, Host, Loader, Manifest, NativePlugin};
use daidalos_core::Document;
use serde_json::{Value, json};

struct L;
impl Loader for L {
    fn load(&self, m: &Manifest, _: &Path) -> Result<Arc<dyn NativePlugin>, String> {
        match m.id.as_str() {
            "dd.construct" => Ok(Arc::new(Construct::new(Arc::new(Mutex::new(vec![]))))),
            id => Err(id.into()),
        }
    }
}

fn run(h: &mut Host, doc: &mut Document, id: &str, args: Value) -> Value {
    match h.execute(doc, &Context::new("construct"), id, args, Source::Api) {
        Ok(Dispatch::Done(v)) => v,
        Ok(_) => panic!("ジョブ"),
        Err(e) => panic!("{id}: {e}"),
    }
}

pub const CSV: &str = "code,name,start,end,rule
T01,柱 建方,2026-04-01,2026-05-15,Column
T02,大梁 建方,2026-05-18,2026-06-30,Beam
T03,外壁,2026-07-01,2026-08-15,Wall
T04,設備据付,2026-08-18,2026-09-30,Equipment
T05,配管,2026-10-01,2026-10-31,Pipe
";

#[test]
fn 工程表から_4d_再生_干渉_揚重まで() {
    let (mut doc, _dag, _geom) = daidalos_testkit::factory2_with_geometry(None);
    register(&mut doc);
    let mut h = Host::load(&[PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../domains")]);
    h.set_loader(daidalos_command::Tier::Native, Arc::new(L));
    h.set_budget(std::time::Duration::from_secs(60));
    let csv = std::env::temp_dir().join("dd-schedule.csv");
    std::fs::write(&csv, CSV).unwrap();
    let v = run(&mut h, &mut doc, "con.4d", json!({"csv": csv.to_string_lossy()}));
    println!("{}", v["message"]);
    // 柱 45 + 梁 76 + 壁 24 + 設備 14 + 配管 2
    assert_eq!(v["assigned"], 161);
    // 5/20: 柱は完了、大梁は施工中、壁以降は未施工
    let v = run(&mut h, &mut doc, "con.play", json!({"date": "2026-05-20"}));
    println!("{}", v["message"]);
    assert_eq!(
        (v["done"].as_u64(), v["active"].as_u64(), v["hidden"].as_u64()),
        (Some(45), Some(76), Some(40))
    );
    let day = date::parse("2026-05-20").unwrap();
    assert_eq!(play_state(&doc, day).hidden.len(), 40);

    let v = run(&mut h, &mut doc, "con.clash", json!({}));
    println!("{}", v["message"]);
    let n = v["count"].as_u64().unwrap();
    assert!(n > 0, "factory2 は設備と柱の保守・外形で干渉がある");
    // 状態管理: 1 件を確認済みにして再実行しても残る
    let first = doc
        .query::<(&daidalos_core::ElementId, &Clash)>()
        .iter()
        .next()
        .map(|x| *x.0)
        .unwrap();
    run(
        &mut h,
        &mut doc,
        "con.clash",
        json!({"target": first.0, "state": "確認済み"}),
    );
    run(&mut h, &mut doc, "con.clash", json!({}));
    assert_eq!(doc.get::<Clash>(first).unwrap().state, "確認済み");

    let v = run(&mut h, &mut doc, "con.qty", json!({}));
    println!("{}", v["message"]);
    let v = run(&mut h, &mut doc, "con.crane", json!({"x": -45.0, "y": 0.0}));
    println!("{}", v["message"]);
    assert!(v["total"].as_u64().unwrap() > 50);
}
