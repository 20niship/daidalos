//! M14 の造成プロジェクト(examples/civil2/civil2.txt の civil.* 行)を `Host::execute` で流して確かめる。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use daidalos_civil::*;
use daidalos_command::{Context, Source};
use daidalos_contrib::{Dispatch, Host, Loader, Manifest, NativePlugin};
use daidalos_core::Document;
use serde_json::Value;

struct L;
impl Loader for L {
    fn load(&self, m: &Manifest, _: &Path) -> Result<Arc<dyn NativePlugin>, String> {
        match m.id.as_str() {
            "dd.civil" => Ok(Arc::new(civil())),
            id => Err(id.into()),
        }
    }
}

fn host() -> Host {
    let mut h = Host::load(&[PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../domains")]);
    h.set_loader(daidalos_command::Tier::Native, Arc::new(L));
    h.set_budget(std::time::Duration::from_secs(120));
    h
}

/// スクリプトの `cmd civil.* {json}` 行を順に流す(他のドメインの行は飛ばす)
pub fn project() -> (Host, Document, Vec<String>) {
    let mut h = host();
    let mut doc = daidalos_testkit::factory2();
    register(&mut doc);
    daidalos_struct::register(&mut doc);
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/civil2/civil2.txt");
    let mut log = Vec::new();
    for l in std::fs::read_to_string(p).unwrap().lines() {
        let Some(rest) = l.strip_prefix("cmd civil.") else {
            continue;
        };
        let (id, args) = rest.split_once(' ').unwrap_or((rest, "{}"));
        let id = format!("civil.{id}");
        if id == "civil.drawings" || id == "civil.landxml" || id == "civil.asbuilt" {
            continue;
        }
        let args: Value = serde_json::from_str(args).unwrap_or_else(|e| panic!("{l}: {e}"));
        match h.execute(&mut doc, &Context::new("civil"), &id, args, Source::Api) {
            Ok(Dispatch::Done(v)) => log.push(format!("{id}: {}", v["message"].as_str().unwrap_or(""))),
            Ok(_) => panic!("ジョブ"),
            Err(e) => panic!("{l}: {e}"),
        }
    }
    (h, doc, log)
}

#[test]
fn 造成プロジェクトを作り_橋の区間は土工から外れ_図面が全部出る() {
    let (_, doc, log) = project();
    assert!(log.iter().all(|l| !l.contains("失敗")), "{log:?}");
    for (n, l) in doc
        .query::<(&daidalos_core::components::Name, &daidalos_testkit::Line)>()
        .iter()
    {
        assert!(l.start.iter().chain(&l.end).all(|v| v.is_finite()), "{} {l:?}", n.0);
    }
    let r = road(&doc).expect("道路");
    assert_eq!(r.bridges.len(), 1);
    assert_eq!(r.walls.len(), 2);
    // 谷の盛土は橋になるので、盛土は小さい(橋なしなら 3 万 m³ を超える)
    assert!(
        r.volume.fill < 3000.0 && r.volume.cut > 3000.0,
        "{} {}",
        r.volume.cut,
        r.volume.fill
    );
    let b = &r.bridges[0];
    assert_eq!(works::supports(b).len(), b.spans.len() + 1);
    assert!(b.foot.iter().all(|f| f.is_finite()));
    // 橋台は桁の下に高さがある(逆さにならない)
    let gh = works::dims(&b.girder)[0];
    for i in [0, b.spans.len()] {
        let zg = works::girder_z(&r, b, works::supports(b)[i]);
        assert!(zg - gh / 2.0 - b.foot[i] >= 2.4, "{}", zg - gh / 2.0 - b.foot[i]);
    }
    for k in SHEET_KINDS {
        let items = sheet_of(&doc, k.0).unwrap_or_else(|| panic!("{} の図面", k.0));
        assert!(items.len() > 100, "{}: {}", k.0, items.len());
    }
}

#[test]
fn 擁壁の安定計算は釣り合いと判定が正しい() {
    let w = |kind: &str, h: f64, b: f64| RetWall {
        kind: kind.into(),
        from: 0.0,
        to: 10.0,
        side: 1.0,
        h,
        b,
        tb: 0.5,
        ts: 0.4,
        tt: 0.4,
        toe: 0.6,
        gamma: 18.0,
        phi: 30.0,
        mu: 0.6,
        qa: 250.0,
        q: 10.0,
    };
    // 手計算: Ka = 1/3、Pa = ½·Ka·γ·H² + Ka·q·H(H = 4)= 48 + 13.33 = 61.33 kN/m
    let st = works::stability(&w("L型", 4.0, 3.4));
    assert!((st.pa - 61.333).abs() < 0.01, "{}", st.pa);
    // 底版 3.4×0.5×24.5 + たて壁 0.4×3.5×24.5 + かかと上の土 2.4×3.5×18 + 上載 10×2.4
    let v = 3.4 * 0.5 * 24.5 + 0.4 * 3.5 * 24.5 + 2.4 * 3.5 * 18.0 + 10.0 * 2.4;
    assert!((st.v - v).abs() < 1e-6, "{} {v}", st.v);
    assert!((st.fs_slide - 0.6 * v / st.pa).abs() < 1e-9);
    assert!(st.ok);
    // 底版が狭いと転倒・偏心で NG
    let narrow = works::stability(&w("L型", 4.0, 1.4));
    assert!(!narrow.ok && narrow.fs_overturn < st.fs_overturn);
    assert!(works::stability(&w("重力式", 2.5, 2.15)).ok);
}

#[test]
fn 埋設管の離隔不足はカルバートとの間で見つかり_系統ごとに一件にまとまる() {
    let (_, doc, _) = project();
    let v = works::utility_clashes(&doc, 0.3);
    assert!(v.len() >= 2 && v.len() <= 6, "{v:?}");
    assert!(
        v.iter().any(|h| h.b.contains("カルバート") && h.a.contains("上水")),
        "{v:?}"
    );
    assert!(v.iter().all(|h| h.gap < 0.3));
    // 離隔を 0 にすれば、食い込んでいるものだけ
    assert!(works::utility_clashes(&doc, 0.0).len() < v.len());
}

#[test]
fn 古い_corridor_も読める() {
    // 舗装構成(layers)を持たない旧データ
    let old = r#"{"lane":3.0,"shoulder":0.75,"crossfall":0.02,"cut_slope":1.0,"fill_slope":1.5,"ditch":0.6,"c":0.9,"cross_at":0.0}"#;
    let c: Corridor = serde_json::from_str(old).unwrap();
    assert_eq!(c.layers.len(), 4);
}
