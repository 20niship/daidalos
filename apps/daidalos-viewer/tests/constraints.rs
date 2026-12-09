//! 寸法ロック・接続壁の追従・ドアの反転・断面ツール。

use daidalos_arch::{DimDef, OpeningDef, WallDef};
use daidalos_core::components::Kind;
use daidalos_viewer::App;
use serde_json::json;

fn walls(a: &App) -> Vec<(daidalos_core::ElementId, WallDef)> {
    let mut v: Vec<_> = a
        .doc
        .query::<(&daidalos_core::ElementId, &WallDef)>()
        .iter()
        .map(|(i, w)| (*i, *w))
        .collect();
    v.sort_by_key(|x| x.0);
    v
}

fn l_shape() -> App {
    let mut a = App::dummy(0, (800, 600));
    a.run_line("new arch").unwrap();
    a.command_args("arch.wall", json!({"x0":0,"y0":0,"x1":4,"y1":0,"snap":false}));
    a.command_args("arch.wall", json!({"x0":4,"y0":0,"x1":4,"y1":3,"snap":false}));
    a
}

#[test]
fn connected_wall_follows_and_locked_length_resists() {
    let mut a = l_shape();
    let w = walls(&a);
    a.view.selection = vec![w[0].0];
    a.command_args("arch.edit", json!({"length": "6"}));
    let w = walls(&a);
    assert_eq!(w[0].1.end, [6.0, 0.0]);
    assert_eq!(w[1].1.start, [6.0, 0.0], "接続壁の始点が追従する");
    // 寸法ロック: 壁を選んでロック → 長さの編集は拒否
    a.view.selection = vec![w[0].0];
    a.command_args("arch.lock", json!({}));
    assert_eq!(a.doc.query::<&DimDef>().iter().count(), 1);
    a.command_args("arch.edit", json!({"length": "9"}));
    assert!(a.last_error.is_some());
    assert_eq!(walls(&a)[0].1.end, [6.0, 0.0]);
    // 壁 2 を動かしても壁 1 の長さは保たれる(壁 1 の終点を共有する壁 2 の始点を動かす)
    a.view.selection = vec![walls(&a)[1].0];
    a.command_args("core.move", json!({"dx": 1.0, "dy": 0.0, "dz": 0.0}));
    let w = walls(&a);
    assert!(
        (w[0].1.length() - 6.0).abs() < 1e-6,
        "ロックした長さを保つ: {:?}",
        w[0].1
    );
    assert_eq!(w[0].1.end, w[1].1.start);
}

#[test]
fn dim_between_walls_edits_value_and_follows() {
    let mut a = l_shape();
    a.command_args("arch.dim", json!({"x0":0,"y0":0,"x1":4,"y1":0}));
    let id = a
        .doc
        .query::<(&daidalos_core::ElementId, &DimDef)>()
        .iter()
        .map(|x| *x.0)
        .next()
        .unwrap();
    a.view.selection = vec![id];
    a.command_args("arch.dimedit", json!({"value": "5"}));
    let w = walls(&a);
    assert_eq!(w[0].1.end, [5.0, 0.0]);
    assert_eq!(w[1].1.start, [5.0, 0.0]);
    assert!(a.temp_dims().len() == 1);
}

#[test]
fn door_flip_toggles_hand_and_facing() {
    let mut a = l_shape();
    let w = walls(&a)[0].0;
    a.command_args(
        "arch.door",
        json!({"host": a.doc.get::<daidalos_core::components::Name>(w).unwrap().0, "offset": 2.0}),
    );
    let d = a
        .doc
        .query::<(&daidalos_core::ElementId, &OpeningDef)>()
        .iter()
        .map(|x| *x.0)
        .next()
        .unwrap();
    a.view.selection = vec![d];
    a.command_args("arch.flip", json!({}));
    a.command_args("arch.flipface", json!({}));
    let o = a.doc.get::<OpeningDef>(d).unwrap();
    assert_eq!(o.swing, "右");
    assert!(o.flip);
    assert_eq!(a.doc.get::<Kind>(d), Some(&Kind::Opening));
}

#[test]
fn section_tool_makes_a_view_from_two_clicks() {
    let mut a = l_shape();
    a.command_args("arch.sectionview", json!({}));
    assert!(a.tool.is_some(), "引数なしなら断面ツールになる");
    a.run_line("wclick 1 -1").unwrap();
    a.run_line("wclick 1 4").unwrap();
    assert!(a.section_cut.is_some());
}

#[test]
fn eq_dim_keeps_the_middle_wall_end_centered() {
    let mut a = App::dummy(0, (800, 600));
    a.run_line("new arch").unwrap();
    a.command_args("arch.wall", json!({"x0":0,"y0":0,"x1":3,"y1":0,"snap":false}));
    a.command_args("arch.wall", json!({"x0":3,"y0":0,"x1":6,"y1":0,"snap":false}));
    a.command_args("arch.dimeq", json!({"x0":0,"y0":0,"x1":3,"y1":0,"x2":6,"y2":0}));
    let w = walls(&a);
    a.view.selection = vec![w[1].0];
    a.command_args("arch.edit", json!({"length": "5"}));
    // 壁 2 の終点が 8 に動くと、中間(壁 1 の終点 = 壁 2 の始点)は 0〜8 の中央 4 に来る
    let w = walls(&a);
    assert_eq!(w[1].1.end, [8.0, 0.0]);
    assert_eq!(w[0].1.end, [4.0, 0.0]);
    assert_eq!(w[1].1.start, [4.0, 0.0]);
}

#[test]
fn schedule_note_and_tag() {
    let mut a = l_shape();
    a.command_args(
        "arch.fschedule",
        json!({"category":"Wall","fields":"name,length,thickness","sort":"length","desc":true,"totals":"length"}),
    );
    assert!(a.last_error.is_none(), "{:?}", a.last_error);
    let s = daidalos_arch::schedule::all(&a.doc);
    assert_eq!(s.len(), 1);
    let (_, rows, _) = daidalos_arch::schedule::table(&a.doc, &s[0].2);
    assert_eq!(rows.len(), 3, "2 壁 + 合計行");
    assert_eq!(rows[0][1], "4");
    assert_eq!(rows[2][1], "7.000");
    a.command_args("arch.fschedule", json!({"category":"Wall","fields":"nothing"}));
    assert!(a.last_error.is_some());
    a.command_args("arch.text", json!({"x0":1,"y0":1,"text":"メモ"}));
    a.command_args("arch.tag", json!({"x0":2,"y0":0.3}));
    a.command_args(
        "arch.keynote",
        json!({"x0":1,"y0":2,"key":"K1","text":"外壁 RC","lx":2,"ly":0}),
    );
    assert_eq!(a.doc.query::<&daidalos_arch::note::NoteDef>().iter().count(), 3);
}

#[test]
fn schedule_and_legend_go_on_a_sheet() {
    use daidalos_view::sheet::{Paper, Sheet, create_sheet, sheets};
    let mut a = l_shape();
    create_sheet(a.doc_mut(), "A-01", Sheet::new("A-01", Paper::A3, true));
    a.command_args(
        "arch.fschedule",
        json!({"category":"Wall","fields":"name,length","name":"壁表"}),
    );
    a.command_args("arch.sheettable", json!({"sheet":"A-01","schedule":"壁表"}));
    assert!(a.last_error.is_none(), "{:?}", a.last_error);
    a.command_args(
        "arch.sheettable",
        json!({"sheet":"A-01","legend":true,"x0":200,"y0":250}),
    );
    let s = sheets(&a.doc);
    assert_eq!(s[0].2.tables.len(), 2);
    assert_eq!(s[0].2.tables[0].rows.len(), 3, "見出し + 2 壁");
}

#[test]
fn elevation_and_axonometric_have_drawings() {
    use daidalos_view::{ViewDef, ViewKind};
    let mut a = l_shape();
    let mut d = ViewDef {
        kind: ViewKind::Elevation { azimuth: 0.0 },
        ..ViewDef::default()
    };
    assert!(!a.view_drawing(&d, 100).unwrap().items.is_empty());
    d.kind = ViewKind::ThreeD;
    assert!(!a.view_drawing(&d, 100).unwrap().items.is_empty());
}

#[test]
fn section_box_hides_outside_elements_from_elevation() {
    use daidalos_view::{ViewDef, ViewKind};
    let mut a = l_shape();
    let all = a
        .view_drawing(
            &ViewDef {
                kind: ViewKind::Elevation { azimuth: 0.0 },
                ..ViewDef::default()
            },
            100,
        )
        .unwrap()
        .items
        .len();
    let far = daidalos_geom::Aabb {
        min: [100.0; 3],
        max: [101.0; 3],
    };
    let none = a
        .view_drawing(
            &ViewDef {
                kind: ViewKind::Elevation { azimuth: 0.0 },
                section: Some(far),
                ..ViewDef::default()
            },
            100,
        )
        .unwrap()
        .items
        .len();
    assert!(none < all, "{none} < {all}");
}
