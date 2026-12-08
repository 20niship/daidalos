//! 大規模モデルの設備図・平面図の窓つき生成: 窓の中の図形が窓なしと同じ。GPU は要らない。

use daidalos_core::ElementId;
use daidalos_render::Xform2;
use daidalos_view::Item;
use daidalos_view::plan::{PlanIndex, PlanOpts, level_at, plan_with};
use daidalos_viewer::large::large_factory;
use daidalos_viewer::{App, Layout, domains};

/// 窓に外接箱が掛かる要素の図形だけ
fn inside(a: &App, items: &[Item], win: [[f64; 2]; 2]) -> Vec<Item> {
    items
        .iter()
        .filter(|it| {
            it.id.is_some_and(|i| {
                a.doc.get::<daidalos_geom::Geometry>(i).is_some_and(|g| {
                    g.bounds.max[0] >= win[0][0]
                        && g.bounds.min[0] <= win[1][0]
                        && g.bounds.max[1] >= win[0][1]
                        && g.bounds.min[1] <= win[1][1]
                })
            })
        })
        .cloned()
        .collect()
}

#[test]
fn 窓つきの設備図と平面図は窓の中で窓なしと同じ() {
    let (doc, dag, geom) = domains::wire(large_factory(8000, 6, 2, 3));
    let a = App::new("large", doc, dag, geom, (800, 600));
    let z = 0.0;
    let level = level_at(&a.doc, z);
    assert!(level.is_some());
    let mut cache = None;
    let ix = PlanIndex::refresh(&a.doc, &mut cache);
    let b = a.scene.bounds;
    let win = [
        [(b.min[0] + b.max[0]) / 2.0 - 6.0, (b.min[1] + b.max[1]) / 2.0 - 6.0],
        [(b.min[0] + b.max[0]) / 2.0 + 6.0, (b.min[1] + b.max[1]) / 2.0 + 6.0],
    ];
    // 設備図: 階の要素に絞った図は、全系統の従来の図と同じ(合成工場に端末はなく風量の注記もない)
    let ids = daidalos_mep::plan_ids(ix, level, None);
    let sc = |clip, ids: &[ElementId]| {
        daidalos_mep::plan_items_in(
            &a.doc,
            100.0,
            &a.view,
            level,
            Some(&daidalos_mep::PlanScope { ids, clip, ppm: 0.0 }),
        )
    };
    let whole = sc(None, &ids);
    // (従来は系統ごと、絞った図は ID 順に並ぶので、並びは問わない)
    let sorted = |v: &[Item]| {
        let mut s: Vec<String> = v.iter().map(|i| format!("{i:?}")).collect();
        s.sort();
        s
    };
    assert!(sorted(&whole) == sorted(&daidalos_mep::plan_items_for(&a.doc, 100.0, &a.view, level)));
    let cids = daidalos_mep::plan_ids(ix, level, Some(win));
    assert!(
        cids.len() < ids.len() * 9 / 10,
        "窓で候補が減る: {} / {}",
        cids.len(),
        ids.len()
    );
    let part = sc(Some(win), &cids);
    assert!(part.len() < whole.len() * 9 / 10);
    // 窓の中の要素(Geometry の箱が窓に掛かるもの)の図形は同じで、順序も同じ
    let (w, p) = (inside(&a, &whole, win), inside(&a, &part, win));
    assert!(!w.is_empty());
    assert_eq!(w, p);
    // 平面図(切断面)も同じ
    let opts = |clip| PlanOpts {
        index: Some(ix),
        clip,
        ..Default::default()
    };
    let (pw, pp) = (
        plan_with(&a.doc, &a.geom, &a.view, z, 100.0, &opts(None)),
        plan_with(&a.doc, &a.geom, &a.view, z, 100.0, &opts(Some(win))),
    );
    assert!(pp.items.len() < pw.items.len());
    assert_eq!(inside(&a, &pw.items, win), inside(&a, &pp.items, win));
}

#[test]
fn 拡大が止まると窓だけの図に差し替わり_引くと全体に戻る() {
    // 要素数が大規模の下限(5 万)を超えるモデルで、設備ワークスペースの平面図
    let (doc, dag, geom) = domains::wire(large_factory(60_000, 9, 1, 5));
    let mut a = App::new("large", doc, dag, geom, (800, 600));
    a.workspace = "mep".into();
    a.layout = Layout::Plan;
    let some = *a.scene.items.first().map(|i| &i.id).unwrap();
    a.screen_pos(some, true);
    let whole = a.plan.as_ref().unwrap().items.len();
    let fit = a.sheet.unwrap();
    // 拡大(ホイールと同じ変換)。1 フレーム目は作り直さず、止まった 2 フレーム目で窓だけにする
    a.sheet = Some(Xform2 {
        origin: [
            400.0 - (400.0 - fit.origin[0]) * 24.0,
            300.0 - (300.0 - fit.origin[1]) * 24.0,
        ],
        scale: fit.scale * 24.0,
        flip_y: true,
    });
    a.screen_pos(some, true);
    assert!(a.plan_window().is_none(), "動いている間は作り直さない");
    a.screen_pos(some, true);
    let win = a.plan_window().expect("止まったら窓だけの図");
    // 図形数は LOD の上限(大規模の 2D は 3 万程度)で頭打ちになるので、窓の大きさで確かめる
    assert!(a.plan.as_ref().unwrap().items.len() <= whole);
    // 窓の中で少し動かしても作り直さない(窓は表示範囲より広い)
    let s = a.sheet.unwrap();
    a.sheet = Some(Xform2 {
        origin: [s.origin[0] + 20.0, s.origin[1]],
        ..s
    });
    a.screen_pos(some, true);
    a.screen_pos(some, true);
    assert_eq!(a.plan_window(), Some(win));
    // 引く: 全体の図に戻る
    a.sheet = Some(fit);
    a.screen_pos(some, true);
    a.screen_pos(some, true);
    assert!(a.plan_window().is_none());
}
