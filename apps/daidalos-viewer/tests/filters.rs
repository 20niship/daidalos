//! 属性フィルタ(フロア・系統・カテゴリ): 同じ `ViewState` が 3D の描画対象と 2D の図面(平面図・設備図)を同じように絞る。

use daidalos_core::ElementId;
use daidalos_core::components::{Kind, Level};
use daidalos_render::Scene;
use daidalos_testkit::System;
use daidalos_view::plan::{PlanIndex, PlanOpts, plan_with};
use daidalos_viewer::{App, Input};
use serde_json::json;

/// 2 つのフロア(意匠の新規モデル)に、系統の違うダクトと配管を置く
fn model() -> (App, Vec<(ElementId, ElementId, &'static str)>) {
    let mut a = App::dummy(0, (800, 600));
    a.run_line("new arch").unwrap();
    for l in [
        r#"cmd mep.duct {"start":"0,0,3","end":"4,0,3","system":"SA-1","width":600,"height":400}"#,
        r#"cmd mep.duct {"start":"0,0,7","end":"4,0,7","system":"SA-2","width":600,"height":400}"#,
        r#"cmd mep.pipe {"start":"0,5,3","end":"4,5,3","system":"冷却水","diameter":80}"#,
        r#"cmd mep.pipe {"start":"0,5,7","end":"4,5,7","system":"冷却水","diameter":80}"#,
    ] {
        a.run_line(l).unwrap_or_else(|e| panic!("{l}: {e}"));
    }
    a.scene = Scene::build(&a.doc);
    let lv = daidalos_view::floors(&a.doc);
    assert!(lv.len() >= 2, "階が 2 つ以上: {lv:?}");
    // 高さの低い要素は下のフロア、高い要素は上のフロアに属させる
    let mut out = Vec::new();
    let ducts: Vec<_> = a
        .doc
        .query::<(&ElementId, &Kind, &daidalos_testkit::Line)>()
        .iter()
        .filter(|(_, k, _)| matches!(**k, Kind::Duct | Kind::Pipe))
        .map(|(i, _, l)| (*i, l.start[2]))
        .collect();
    let mut tx = a.doc_mut().begin("フロアを付ける");
    for (i, z) in ducts {
        let l = if z < 5.0 { lv[0].0 } else { lv[1].0 };
        tx.set(i, Level(l)).unwrap();
        out.push((i, l, ""));
    }
    tx.commit(daidalos_core::Op::new("test.level", daidalos_core::Source::Ui));
    a.scene = Scene::build(&a.doc);
    (a, out)
}

/// 3D で描く(属性フィルタを通る)要素。`Renderer::prepare` が表で引くのと同じ `visible_attrs`
fn drawn_3d(a: &App) -> Vec<ElementId> {
    let s = &a.scene;
    s.items
        .iter()
        .filter(|it| {
            a.view.visible_attrs(
                s.levels[it.level as usize],
                (it.system > 0).then(|| s.systems[it.system as usize].as_str()),
                Some(&s.categories[it.category as usize]),
            )
        })
        .map(|it| it.id)
        .collect()
}

fn plan_ids(a: &App, elevation: f64) -> Vec<ElementId> {
    let mut cache = None;
    let ix = PlanIndex::refresh(&a.doc, &mut cache);
    let opts = PlanOpts {
        index: Some(ix),
        clip: None,
        skip_mep: false,
    };
    let mut d = plan_with(&a.doc, &a.geom, &a.view, elevation, 100.0, &opts);
    let lv = daidalos_view::plan::level_at(&a.doc, elevation);
    d.items.extend(daidalos_mep::plan_items_for(&a.doc, 100.0, &a.view, lv));
    d.items.iter().filter_map(|i| i.id).collect()
}

fn sys(a: &App, id: ElementId) -> String {
    a.doc.get::<System>(id).map(|s| s.0.clone()).unwrap_or_default()
}

#[test]
fn フロアを隠すと_3d_の描画数が減り_その階の平面図は空() {
    let (mut a, tagged) = model();
    let lv = daidalos_view::floors(&a.doc);
    let (f1, f2) = (lv[0].clone(), lv[1].clone());
    let all = drawn_3d(&a);
    let on_f2: Vec<_> = tagged.iter().filter(|t| t.1 == f2.0).map(|t| t.0).collect();
    assert!(!on_f2.is_empty());
    assert!(on_f2.iter().all(|i| all.contains(i)));
    // 2D: 2 階の図には 2 階の要素が出る(索引経由)
    assert!(plan_ids(&a, f2.2).iter().any(|i| on_f2.contains(i)));
    // コマンドで 2 階を隠す(パネル・キーと同じ入口)
    a.command_args(
        "core.view.filter",
        json!({"kind": "floor", "name": f2.1, "visible": false}),
    );
    let after = drawn_3d(&a);
    let n_f2 = a
        .scene
        .items
        .iter()
        .filter(|it| a.scene.levels[it.level as usize] == Some(f2.0))
        .count();
    assert!(n_f2 >= on_f2.len());
    assert_eq!(after.len(), all.len() - n_f2);
    assert!(on_f2.iter().all(|i| !after.contains(i)));
    // 2D: 2 階の図は空、1 階の図は変わらない
    assert!(plan_ids(&a, f2.2).is_empty());
    assert!(a.plan.is_none(), "フィルタを変えたら図面は作り直す");
    assert!(
        plan_ids(&a, f1.2)
            .iter()
            .any(|i| tagged.iter().any(|t| t.0 == *i && t.1 == f1.0))
    );
    // すべて表示で戻る
    a.command_args("core.view.filter", json!({"kind": "floor", "all": true}));
    assert_eq!(drawn_3d(&a).len(), all.len());
    assert!(!plan_ids(&a, f2.2).is_empty());
}

#[test]
fn 系統を隠すと_3d_と_2d_の両方から同じ配管が消える() {
    let (mut a, _) = model();
    let lv = daidalos_view::floors(&a.doc);
    let pipes: Vec<_> = a
        .doc
        .query::<(&ElementId, &Kind)>()
        .iter()
        .filter(|(_, k)| **k == Kind::Pipe)
        .map(|(i, _)| *i)
        .collect();
    assert_eq!(pipes.len(), 2);
    assert!(pipes.iter().all(|i| sys(&a, *i) == "冷却水"));
    let before3 = drawn_3d(&a);
    // 設備図(1 階)にも 2 階にも冷却水が出ている
    for f in &lv[..2] {
        let p = plan_ids(&a, f.2);
        assert!(pipes.iter().any(|i| p.contains(i)), "{} に配管がない", f.1);
    }
    a.command_args(
        "core.view.filter",
        json!({"kind": "system", "name": "冷却水", "visible": false}),
    );
    let after3 = drawn_3d(&a);
    assert_eq!(before3.len() - after3.len(), 2);
    assert!(pipes.iter().all(|i| !after3.contains(i)));
    for f in &lv[..2] {
        let p = plan_ids(&a, f.2);
        assert!(pipes.iter().all(|i| !p.contains(i)), "{}: 2D に配管が残る", f.1);
    }
    // 他の系統(SA-1・SA-2)は残る
    assert!(after3.iter().any(|i| sys(&a, *i) == "SA-1"));
    // 「これだけ表示」: SA-2 以外の系統をすべて隠す
    a.command_args(
        "core.view.filter",
        json!({"kind": "system", "name": "SA-2", "only": true}),
    );
    let only = drawn_3d(&a);
    assert!(only.iter().all(|i| sys(&a, *i) != "SA-1" && sys(&a, *i) != "冷却水"));
    assert!(only.iter().any(|i| sys(&a, *i) == "SA-2"));
    // 保存したビューにフィルタが入り、適用で戻る
    let def = a.view.to_def(daidalos_view::ViewKind::ThreeD, 100);
    a.command_args("core.view.filter", json!({"kind": "system", "all": true}));
    assert!(!a.view.has_attr_filter());
    a.view.apply_def(&def);
    assert_eq!(drawn_3d(&a), only);
}

#[test]
fn キーで_n_番目のフロアを切り替える() {
    let (mut a, _) = model();
    let n0 = drawn_3d(&a).len();
    a.event(Input::Key("Ctrl 2".into()));
    assert!(drawn_3d(&a).len() < n0 || a.view.hidden_levels.len() == 1);
    a.event(Input::Key("Ctrl 0".into()));
    assert_eq!(drawn_3d(&a).len(), n0);
}

/// 実際の描画(`Renderer::prepare` の添字表)でも、フロアを隠すと描画数が減る。GPU がなければ飛ばす
#[test]
fn 描画器の描画数もフロアで減る() {
    use daidalos_render::{Gpu, Renderer};
    let Ok(gpu) = Gpu::headless() else { return };
    let mut r = Renderer::new(&gpu, wgpu::TextureFormat::Rgba8UnormSrgb);
    let (mut a, _) = model();
    let tex = r.offscreen(800, 600);
    let view = tex.create_view(&Default::default());
    a.layout = daidalos_viewer::Layout::ThreeD;
    a.frame(&mut r, &view);
    let before = r.stats.drawn;
    let f2 = daidalos_view::floors(&a.doc)[1].clone();
    a.command_args(
        "core.view.filter",
        json!({"kind": "floor", "name": f2.1, "visible": false}),
    );
    a.frame(&mut r, &view);
    assert!(r.stats.drawn < before, "{} -> {}", before, r.stats.drawn);
}

#[test]
fn 設備図に継手の記号が出て_系統フィルタで消える() {
    let mut a = App::factory2((1000, 700));
    for l in [
        r#"cmd mep.duct {"start":"0,0,3","end":"4,0,3","system":"SA-9","width":600,"height":400}"#,
        r#"cmd mep.duct {"start":"4,0,3","end":"4,5,3","system":"SA-9","width":400,"height":300}"#,
        r#"cmd mep.duct {"start":"2,0,3","end":"2,-3,3","system":"SA-9","width":300,"height":300}"#,
        "cmd mep.fittings",
    ] {
        a.run_line(l).unwrap_or_else(|e| panic!("{l}: {e}"));
    }
    let fits: Vec<ElementId> = a
        .doc
        .query::<(&ElementId, &daidalos_mep::Fitting)>()
        .iter()
        .map(|(i, _)| *i)
        .collect();
    assert!(!fits.is_empty(), "継手がある");
    let ids = |a: &App| -> Vec<ElementId> {
        daidalos_mep::plan_items_for(&a.doc, 100.0, &a.view, None)
            .iter()
            .filter_map(|i| i.id)
            .collect()
    };
    let shown = ids(&a);
    assert!(fits.iter().all(|f| shown.contains(f)), "継手の記号が全部出る");
    a.command_args(
        "core.view.filter",
        json!({"kind": "system", "name": "SA-9", "visible": false}),
    );
    let shown = ids(&a);
    assert!(fits.iter().all(|f| !shown.contains(f)));
}
