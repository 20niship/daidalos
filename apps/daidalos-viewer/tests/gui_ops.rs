//! GUI の新しい操作(新規・複写・配列・鏡像・移動・削除・条件選択・窓選択・図面で指定)が、undo/redo と保存往復で成り立つこと。

use daidalos_viewer::{App, Button, Input};

fn app() -> App {
    let mut a = App::dummy(0, (800, 600));
    a.run_line("new arch").unwrap();
    a
}

fn count(a: &App, kind: &str) -> usize {
    a.candidates(kind).len()
}

fn digest(a: &App) -> Vec<(u64, String, Vec<u8>)> {
    let mut v = Vec::new();
    for id in a.doc.elements() {
        for c in a.doc.component_names(id) {
            if let Some(b) = a.doc.encode(id, &c) {
                v.push((id.0, c, b));
            }
        }
    }
    v.sort();
    v
}

#[test]
fn core_new_makes_each_kind_and_empty_is_really_empty() {
    let mut a = app();
    a.command_args("core.new", serde_json::json!({"kind": "empty"}));
    assert_eq!(a.doc.elements().len(), 0);
    a.command_args("core.new", serde_json::json!({"kind": "arch"}));
    assert!(count(&a, "Grid") >= 4 && count(&a, "Level") >= 2);
}

#[test]
fn copy_array_mirror_move_delete_undo_and_roundtrip() {
    let mut a = app();
    a.run_line(r#"cmd arch.wall {"x0":0,"y0":0,"x1":4,"y1":0,"snap":false}"#)
        .unwrap();
    let w0 = count(&a, "Wall");
    a.run_line("select 壁").ok();
    let first = a
        .doc
        .elements()
        .into_iter()
        .find(|i| a.doc.get::<daidalos_core::components::Kind>(*i) == Some(&daidalos_core::components::Kind::Wall))
        .unwrap();
    a.view.selection = vec![first];
    a.command_args("core.array", serde_json::json!({"nx": 1, "ny": 3, "dy": 2.0}));
    assert_eq!(count(&a, "Wall"), w0 + 2);
    let after_array = digest(&a);
    a.command("core.undo");
    assert_eq!(count(&a, "Wall"), w0);
    a.command("core.redo");
    assert_eq!(digest(&a), after_array);
    // 鏡像の座標: x = 0 の線で反転
    a.view.selection = vec![first];
    a.command_args("core.mirror", serde_json::json!({"axis": "x", "at": 0.0, "copy": true}));
    let walls = daidalos_arch::walls(&a.doc);
    assert!(
        walls
            .iter()
            .any(|w| w.1.start[0].abs() < 1e-9 && (w.1.end[0] + 4.0).abs() < 1e-9)
    );
    // 保存 → 開く → 再保存で一致
    let p = std::env::temp_dir().join("daidalos-gui-ops.dai");
    a.save_project(Some(&p)).unwrap();
    let before = digest(&a);
    let mut b = App::dummy(0, (800, 600));
    b.open_project(&p).unwrap();
    assert_eq!(digest(&b), before);
    // 削除は 1 回の undo で戻る
    let n = a.doc.elements().len();
    a.view.selection = vec![first];
    a.command("core.delete");
    assert_eq!(a.doc.elements().len(), n - 1);
    a.command("core.undo");
    assert_eq!(a.doc.elements().len(), n);
    let _ = std::fs::remove_file(p);
}

#[test]
fn select_by_condition() {
    let mut a = app();
    a.command_args("core.select.by", serde_json::json!({"kind": "Grid", "pattern": "X"}));
    assert_eq!(a.view.selection.len(), 2);
}

#[test]
fn pick_point_and_polyline_in_plan() {
    let mut a = app();
    a.run_line(r#"cmd arch.plan {}"#).ok();
    a.start_pick("polyline");
    a.run_line("wclick 0 0").unwrap();
    a.run_line("wclick 5 0").unwrap();
    a.run_line("key Enter").unwrap();
    let r = a.pick_result.clone().flatten().expect("取れた");
    assert_eq!(r.split(' ').count(), 2, "{r}");
    a.start_pick("point");
    a.run_line("key Esc").unwrap();
    assert_eq!(a.pick_result, Some(None));
}

#[test]
fn left_drag_is_window_select_and_alt_drag_orbits() {
    let mut a = app();
    let yaw0 = a.view.camera.yaw;
    a.event(Input::Down(Button::Left, 100.0, 100.0));
    a.event(Input::Move(300.0, 300.0));
    assert!(a.marquee.is_some());
    a.event(Input::Up(Button::Left, 300.0, 300.0));
    assert!(a.marquee.is_none());
    assert_eq!(a.view.camera.yaw, yaw0, "左ドラッグでは回らない");
    a.event(Input::Down(Button::Middle, 100.0, 100.0));
    a.event(Input::Move(160.0, 100.0));
    a.event(Input::Up(Button::Middle, 160.0, 100.0));
    assert_ne!(a.view.camera.yaw, yaw0, "中ドラッグで回る");
}

#[test]
fn dynamic_input_and_option_bar_make_a_typed_wall() {
    let mut a = app();
    a.command_args("arch.wall", serde_json::json!({}));
    assert_eq!(a.tool_command(), Some("arch.wall"));
    a.tool_opts.insert("type".into(), serde_json::json!("RC200"));
    a.run_line("wclick 1 1").unwrap();
    for k in ["3", ".", "6", "Tab", "9", "0", "Enter"] {
        a.event(Input::Key(k.into()));
    }
    let w = daidalos_arch::walls(&a.doc);
    assert_eq!(w.len(), 1, "{}", a.status);
    let (s, e) = (w[0].1.start, w[0].1.end);
    assert!(
        (s[0] - 1.0).abs() < 1e-6 && (e[0] - 1.0).abs() < 1e-6,
        "90 度 = +y 方向: {s:?} {e:?}"
    );
    assert!((e[1] - 1.0 - 3.6).abs() < 1e-6, "長さ 3.6: {e:?}");
    assert!((w[0].1.thickness - 0.2).abs() < 1e-6, "オプションバーの壁タイプ RC200");
    assert!((daidalos_viewer::dynamic_end([0.0, 0.0], 2.0, Some(0.0), [0.0, 5.0])[0] - 2.0).abs() < 1e-9);
}

#[test]
fn core_set_edits_any_component_field_in_one_tx() {
    let mut a = app();
    a.run_line(r#"cmd arch.wall {"x0":0,"y0":0,"x1":4,"y1":0,"snap":false}"#)
        .unwrap();
    let w = a.element("壁 1").unwrap();
    a.view.selection = vec![w];
    let n = a.undo_count();
    a.command_args(
        "core.set",
        serde_json::json!({"component": "Wall", "field": "thickness", "value": "0.3"}),
    );
    assert_eq!(a.undo_count(), n + 1);
    assert!((a.doc.get::<daidalos_arch::WallDef>(w).unwrap().thickness - 0.3).abs() < 1e-9);
    a.command_args(
        "core.set",
        serde_json::json!({"component": "Wall", "field": "start", "value": "1,2"}),
    );
    assert_eq!(a.doc.get::<daidalos_arch::WallDef>(w).unwrap().start, [1.0, 2.0]);
    a.command("core.undo");
    a.command("core.undo");
    assert!((a.doc.get::<daidalos_arch::WallDef>(w).unwrap().thickness - 0.2).abs() < 1e-9);
}

#[test]
fn schedule_cell_edit_changes_the_doors_and_the_table_follows() {
    let mut a = app();
    a.run_line(r#"cmd arch.wall {"x0":0,"y0":0,"x1":6,"y1":0,"snap":false}"#)
        .unwrap();
    a.view.selection = vec![a.element("壁 1").unwrap()];
    a.command_args(
        "arch.door",
        serde_json::json!({"offset": 2.0, "width": 0.9, "height": 2.1}),
    );
    let panel = daidalos_arch::panel(&a.doc).to_string();
    let node = daidalos_declui::parse(&panel).unwrap();
    assert!(panel.contains("\"edit\""), "{panel}");
    let ids = daidalos_arch::schedule_ids(&a.doc);
    assert_eq!(ids.len(), daidalos_arch::schedule_table(&a.doc).1.len());
    let _ = node;
    a.view.selection = ids[0].iter().map(|i| daidalos_core::ElementId(*i)).collect();
    a.command_args("arch.edit", serde_json::json!({"dim": "1000×2200"}));
    assert_eq!(daidalos_arch::schedule_table(&a.doc).1[0][2], "1000×2200");
}

#[test]
fn feature_tree_right_click_menu_runs_suppress_and_rollback() {
    let mut a = App::dummy(0, (800, 600));
    a.workspace = "mech".into();
    a.run_line("new mech").unwrap();
    a.run_line(r#"cmd mech.new {"template": "bracket"}"#).unwrap();
    let panel = daidalos_mech::side_panel(&a.doc).to_string();
    let v: serde_json::Value = serde_json::from_str(&panel).unwrap();
    // 最初のメニューを持つ木のノードから「抑制」のコマンドを取り出す
    fn menus(v: &serde_json::Value, out: &mut Vec<String>) {
        if let Some(m) = v.get("menu").and_then(|m| m.as_array()) {
            out.extend(m.iter().filter_map(|x| x["command"].as_str().map(String::from)));
        }
        for c in v.get("children").and_then(|c| c.as_array()).into_iter().flatten() {
            menus(c, out);
        }
    }
    let mut cmds = Vec::new();
    menus(&v, &mut cmds);
    assert!(cmds.iter().any(|c| c.starts_with("mech.suppress")), "{cmds:?}");
    let sup = cmds
        .iter()
        .rev()
        .find(|c| c.starts_with("mech.suppress") && c.contains("\"off\":false"))
        .unwrap()
        .clone();
    let (id, args) = sup.split_once(' ').unwrap();
    let before = daidalos_mech::part_of(&a.doc)
        .unwrap()
        .1
        .features
        .iter()
        .filter(|f| f.suppressed)
        .count();
    a.command_args(id, serde_json::from_str(args).unwrap());
    let after = daidalos_mech::part_of(&a.doc)
        .unwrap()
        .1
        .features
        .iter()
        .filter(|f| f.suppressed)
        .count();
    assert_eq!(after, before + 1, "{} / {:?}", a.status, a.last_error);
    a.command("core.undo");
    assert_eq!(
        daidalos_mech::part_of(&a.doc)
            .unwrap()
            .1
            .features
            .iter()
            .filter(|f| f.suppressed)
            .count(),
        before
    );
}

#[test]
fn view_template_copies_display_but_not_camera_and_roundtrips() {
    let mut a = app();
    a.view.toggle_category("通り芯");
    let cam0 = a.view.camera;
    a.command_args("view.save", serde_json::json!({"name": "T1"}));
    a.view.toggle_category("通り芯");
    a.view.camera.yaw += 1.0;
    let cam1 = a.view.camera;
    a.command_args("view.apply", serde_json::json!({"name": "T1", "template": true}));
    assert!(a.view.hidden_categories.contains("通り芯"), "表示は写る");
    assert_eq!(a.view.camera, cam1, "テンプレートは視点を変えない");
    a.command_args("view.apply", serde_json::json!({"name": "T1"}));
    assert_eq!(a.view.camera, cam0);
    a.command_args("view.rename", serde_json::json!({"name": "T1", "to": "T2"}));
    a.command_args("view.duplicate", serde_json::json!({"name": "T2"}));
    assert_eq!(a.candidates("view"), vec!["T2".to_string(), "T2 (コピー)".to_string()]);
    let p = std::env::temp_dir().join("daidalos-view-tpl.dai");
    a.save_project(Some(&p)).unwrap();
    let mut b = App::dummy(0, (800, 600));
    b.open_project(&p).unwrap();
    assert_eq!(b.candidates("view").len(), 2);
    a.command_args("view.delete", serde_json::json!({"name": "T2 (コピー)"}));
    assert_eq!(a.candidates("view").len(), 1);
    a.command("core.undo");
    assert_eq!(a.candidates("view").len(), 2);
    let _ = std::fs::remove_file(p);
}

#[test]
fn plant_validate_finds_unconnected_lines_and_missing_pid_symbols() {
    let mut a = App::dummy(0, (800, 600));
    a.workspace = "factory".into();
    a.run_line("new plant").unwrap();
    let ops = serde_json::json!([
        {"op":"vessel","tag":"V-1","typ":"drum","c":[0.0,0.0,0.0],"d":1.0,"tl":2.0,"nozzles":[{"m":"N1","dn":50,"svc":"x","ang":0,"s":0.5}]},
        {"op":"line","no":"L-1","spec":"A","dn":50,"fluid":"W","from":"V-1.N1","to":"V-9.N1","pts":[[1.0,0.0,0.5],[3.0,0.0,0.5]]},
        {"op":"instr","tag":"FT-1","func":"FT","line":"L-404","at":[2.0,0.0,0.5]}
    ]);
    a.command_args("plant.add", serde_json::json!({ "ops": ops }));
    let rows = daidalos_plant::validate(&a.doc);
    let kinds: Vec<&str> = rows.iter().map(|r| r[0].as_str()).collect();
    assert!(kinds.contains(&"P&ID に記号なし"), "{rows:?}");
    assert!(kinds.contains(&"接続先なし"), "{rows:?}");
    assert!(kinds.contains(&"3D にないライン"), "{rows:?}");
}

#[test]
fn mep_route_compare_lists_options_without_changing_the_model_then_confirms_one() {
    let mut a = App::dummy(0, (800, 600));
    a.workspace = "mep".into();
    a.run_line("new factory").unwrap();
    a.run_line(r#"cmd mep.terminal {"role":"ahu","x":26,"y":3,"z":10.9,"flow":0,"system":"SA-2","esp":450}"#)
        .unwrap();
    a.run_line(r#"cmd mep.terminal {"role":"supply","x":-10,"y":5,"z":10.9,"flow":3000,"system":"SA-2"}"#)
        .unwrap();
    let before = a.doc.elements().len();
    let undo = a.undo_count();
    a.command_args("mep.compare", serde_json::json!({"system": "SA-2"}));
    assert!(!a.route_options.is_empty(), "{}", a.status);
    assert_eq!(a.doc.elements().len(), before, "試した経路は戻す");
    assert_eq!(a.undo_count(), undo);
    let (_, args, len, _) = a.route_options[0].clone();
    assert!(len > 0.0, "{len}");
    a.command_args("mep.route", args);
    assert!(a.doc.elements().len() > before, "{}", a.status);
}

#[test]
fn pick_point3d_in_the_3d_view_lands_on_the_work_plane() {
    let mut a = app();
    a.set_layout(daidalos_viewer::Layout::ThreeD);
    a.start_pick("point3d");
    let (r3, _) = a.rects();
    let r = r3.unwrap();
    let (x, y) = (r.x as f64 + r.w as f64 / 2.0, r.y as f64 + r.h as f64 / 2.0);
    a.event(Input::Move(x, y));
    a.event(Input::Down(Button::Left, x, y));
    a.event(Input::Up(Button::Left, x, y));
    let s = a.pick_result.clone().flatten().expect("取れた");
    let v: Vec<f64> = s.split(',').map(|t| t.parse().unwrap()).collect();
    assert_eq!(v.len(), 3, "{s}");
    assert!(v[2].abs() < 1e-9, "作業平面の高さ(1FL = 0): {s}");
}

#[test]
fn pick_station_returns_the_distance_along_the_alignment() {
    let mut a = App::dummy(0, (1000, 700));
    a.workspace = "civil".into();
    a.run_line("new road").unwrap();
    a.run_line(r#"cmd civil.tin {"demo": "valley", "name": "現況地盤"}"#)
        .unwrap();
    a.run_line(r#"cmd civil.align {"ips": "20,60 170,200,100,40 330,110,100,40 440,170", "name": "本線"}"#)
        .unwrap();
    let (s0, off0) = daidalos_civil::station_at(&a.doc, [20.0, 60.0]).unwrap();
    assert!(s0.abs() < 0.5 && off0.abs() < 0.5, "{s0} {off0}");
    let (s1, _) = daidalos_civil::station_at(&a.doc, [440.0, 170.0]).unwrap();
    assert!(s1 > 400.0, "{s1}");
}

#[test]
fn civil_pi_tool_clicks_build_an_alignment_and_item_view_edits_it() {
    let mut a = App::dummy(0, (1200, 800));
    a.workspace = "civil".into();
    a.run_line("new road").unwrap();
    a.run_line(r#"cmd civil.tin {"demo": "valley", "name": "現況地盤"}"#)
        .unwrap();
    a.set_layout(daidalos_viewer::Layout::Plan);
    a.command_args("civil.align.pi", serde_json::json!({}));
    for p in ["20 60", "170 200", "330 110", "440 170"] {
        a.run_line(&format!("wclick {p}")).unwrap();
    }
    let (id, al) = daidalos_civil::alignment(&a.doc).expect("PI のクリックで線形ができる");
    assert_eq!(al.ips.len(), 4);
    // Item View の表の編集と同じ経路(R の書き換え)
    a.command_args("civil.align.edit", serde_json::json!({"index": 1, "radius": 90.0}));
    assert_eq!(daidalos_civil::alignment(&a.doc).unwrap().1.ips[1].radius, 90.0);
    let v = daidalos_civil::item_view(&a.doc, &[id]).expect("線形の Item View");
    assert!(v.to_string().contains("civil.align.edit"));
}

#[test]
fn dragging_an_ip_grip_moves_the_alignment_in_one_tx_and_undoes() {
    let mut a = App::dummy(0, (1200, 800));
    a.workspace = "civil".into();
    for l in [
        "new road",
        r#"cmd civil.tin {"demo": "valley", "name": "現況地盤"}"#,
        r#"cmd civil.align {"ips": "10,110 150,170,150,50 320,150,200,60 470,230", "name": "本線"}"#,
        r#"cmd civil.profile {"pvis": "0,30.5,0 140,31,60 300,32.5,100 490,28.8,0"}"#,
        r#"cmd civil.corridor {"ditch": 0.6}"#,
    ] {
        a.run_line(l).unwrap();
    }
    a.set_layout(daidalos_viewer::Layout::Plan);
    a.run_line("whover 10 110").unwrap();
    let from = a.plan_px([150.0, 170.0]).expect("平面図が出ている");
    let to = a.plan_px([154.0, 172.0]).unwrap();
    let n = a.undo_count();
    a.event(Input::Down(Button::Left, from[0], from[1]));
    a.event(Input::Move(to[0], to[1]));
    a.event(Input::Up(Button::Left, to[0], to[1]));
    assert_eq!(a.undo_count(), n + 1, "{}", a.status);
    let (_, al) = daidalos_civil::alignment(&a.doc).unwrap();
    assert!(
        (al.ips[1].x - 154.0).abs() < 0.5 && (al.ips[1].y - 172.0).abs() < 0.5,
        "{:?}",
        al.ips[1]
    );
    a.command("core.undo");
    let (_, al) = daidalos_civil::alignment(&a.doc).unwrap();
    assert!((al.ips[1].y - 170.0).abs() < 1e-9);
}

#[test]
fn mech_parameter_table_is_editable_and_drives_the_part() {
    let mut a = App::dummy(0, (800, 600));
    a.workspace = "mech".into();
    a.run_line("new mech").unwrap();
    a.run_line(r#"cmd mech.new {"template": "bracket"}"#).unwrap();
    let j: serde_json::Value = daidalos_mech::side_panel(&a.doc);
    let text = j.to_string();
    assert!(
        text.contains("\"row_args\"") && text.contains("\"command\":\"mech.param\""),
        "{text}"
    );
    daidalos_declui::parse(&text).expect("宣言的 UI として読める");
    let name = j["children"][1]["children"][0]["edit"]["row_args"][0]["name"]
        .as_str()
        .unwrap()
        .to_string();
    let n = a.undo_count();
    // セルの編集は `mech.param {name, value}` になる
    a.command_args("mech.param", serde_json::json!({"name": name, "value": 55.0}));
    assert_eq!(a.undo_count(), n + 1);
    let p = daidalos_mech::part_of(&a.doc).unwrap().1;
    assert!((p.params.iter().find(|x| x.name == name).unwrap().value - 55.0).abs() < 1e-9);
}

#[test]
fn click_only_four_walls_door_window_and_temp_dimension() {
    let mut a = app();
    a.command_args("arch.wall", serde_json::json!({}));
    for (x, y) in [(0, 0), (8, 0), (8, 6), (0, 6), (0, 0)] {
        a.run_line(&format!("wclick {x} {y}")).unwrap();
    }
    a.event(Input::Key("Esc".into()));
    assert_eq!(daidalos_arch::walls(&a.doc).len(), 4);
    // ドア: 南壁(長さ 8)の 2 m 付近にホバーしてクリック。右クリックでツール終了
    a.command_args("arch.door", serde_json::json!({}));
    assert_eq!(a.tool_command(), Some("arch.door"));
    a.run_line("wclick 2 0.05").unwrap();
    a.run_line("wclick 6 0").unwrap(); // 同じ壁にもう 1 つ(連続)
    a.event(Input::Key("Esc".into()));
    let ops: Vec<_> = a
        .doc
        .query::<&daidalos_arch::OpeningDef>()
        .iter()
        .map(|o| o.offset)
        .collect();
    assert_eq!(ops.len(), 2, "{}", a.status);
    // 一時寸法: 選択中の開口の始点側の値をクリックして 1.5 m にする
    let id = a.view.selection[0];
    let (w, off, width) = {
        let o = a.doc.get::<daidalos_arch::OpeningDef>(id).unwrap();
        (*a.doc.get::<daidalos_arch::WallDef>(o.host).unwrap(), o.offset, o.width)
    };
    assert!((off - 6.0).abs() < 1e-9 && (width - 0.9).abs() < 1e-9);
    let k = w.thickness / 2.0 + 0.6;
    let mid = [(off - width / 2.0) / 2.0, k]; // 始点側の寸法線の中央(南壁は +x 向き)
    a.run_line(&format!("wclick {} {}", mid[0], mid[1])).unwrap();
    assert!(a.dim_edit.is_some());
    for k in ["4", ".", "5", "Enter"] {
        a.event(Input::Key(k.into()));
    }
    let o = a.doc.get::<daidalos_arch::OpeningDef>(id).unwrap();
    assert!((o.offset - 4.95).abs() < 1e-9, "{} {}", o.offset, a.status);
}

#[test]
fn tab_cycles_snap_candidates() {
    let mut a = app();
    a.run_line(r#"cmd arch.wall {"x0":0,"y0":0,"x1":4,"y1":0,"snap":false}"#)
        .unwrap();
    a.command_args("arch.wall", serde_json::json!({}));
    // 壁の端点(4,0)の近く: 端点 → 中点なし → 線上 …と切り替わる
    a.run_line("whover 3.9 0.1").unwrap();
    let k0 = a.tool.as_ref().unwrap().hover.unwrap().kind;
    a.event(Input::Key("Tab".into()));
    let k1 = a.tool.as_ref().unwrap().hover.unwrap().kind;
    assert_ne!(k0, k1);
}

#[test]
fn temp_dim_of_a_wall_edits_its_length_and_providers_can_be_added() {
    let mut a = app();
    a.run_line(r#"cmd arch.wall {"x0":0,"y0":0,"x1":4,"y1":0,"snap":false}"#)
        .unwrap();
    a.set_layout(daidalos_viewer::Layout::Plan);
    a.view.selection = vec![a.element("壁 1").unwrap()];
    let d = a.temp_dims();
    assert_eq!(d.len(), 1);
    assert!((d[0].value - 4.0).abs() < 1e-9);
    let mid = [(d[0].a[0] + d[0].b[0]) / 2.0, d[0].a[1]];
    a.run_line(&format!("wclick {} {}", mid[0], mid[1])).unwrap();
    for k in ["5", "Enter"] {
        a.event(Input::Key(k.into()));
    }
    let w = daidalos_arch::walls(&a.doc);
    assert!((w[0].1.length() - 5.0).abs() < 1e-9, "{}", a.status);
}

fn wall_pts(a: &App) -> Vec<([f64; 2], [f64; 2])> {
    daidalos_arch::walls(&a.doc)
        .iter()
        .map(|w| (w.1.start, w.1.end))
        .collect()
}

#[test]
fn modify_tools_work_by_clicks() {
    let mut a = app();
    a.run_line(r#"cmd arch.wall {"x0":0,"y0":0,"x1":4,"y1":0,"snap":false}"#)
        .unwrap();
    a.run_line(r#"cmd arch.wall {"x0":0,"y0":3,"x1":3,"y1":3,"snap":false}"#)
        .unwrap();
    a.run_line(r#"cmd arch.wall {"x0":5,"y0":-1,"x1":5,"y1":2,"snap":false}"#)
        .unwrap();
    a.set_layout(daidalos_viewer::Layout::Plan);
    // 移動: 壁 1 を選んで (0,0) → (0,1)
    a.run_line("select 壁 1").unwrap();
    a.command_args("core.move", serde_json::json!({}));
    assert!(a.tool.is_some(), "{}", a.status);
    a.run_line("wclick 0 0").unwrap();
    a.run_line("wclick 0 1").unwrap();
    assert!(a.tool.is_none());
    assert_eq!(wall_pts(&a)[0], ([0.0, 1.0], [4.0, 1.0]));
    // 複写(連続): 2 回
    a.command_args("core.copy", serde_json::json!({}));
    a.run_line("wclick 0 1").unwrap();
    a.run_line("wclick 0 -4").unwrap();
    a.run_line("wclick 0 -5").unwrap();
    assert_eq!(wall_pts(&a).len(), 5, "{}", a.status);
    a.event(Input::Key("Esc".into()));
    // 回転: 壁 1 を (0,1) まわりに 90 度(基準 (1,1)→(0,2))
    a.run_line("select 壁 1").unwrap();
    a.command_args("core.rotate", serde_json::json!({}));
    for (x, y) in [(0, 1), (1, 1), (0, 2)] {
        a.run_line(&format!("wclick {x} {y}")).unwrap();
    }
    let p = wall_pts(&a)[0];
    assert!((p.1[0] - 0.0).abs() < 1e-6 && (p.1[1] - 5.0).abs() < 1e-6, "{p:?}");
    // 鏡像: 壁 2 を y=3 の水平線に対して(複写)
    a.run_line("select 壁 2").unwrap();
    a.command_args("core.mirror", serde_json::json!({}));
    a.run_line("wclick 0 3").unwrap();
    a.run_line("wclick 1 3").unwrap();
    assert_eq!(wall_pts(&a).len(), 6);
    // 位置合わせ: 壁 2(y=3)を壁 2 の鏡像(同じ位置)へ — 平行なので通る。壁 3 は直角で拒否
    a.command_args("arch.align", serde_json::json!({}));
    a.run_line("wclick 1.5 3").unwrap();
    a.run_line("wclick 5 0").unwrap();
    assert!(a.status.contains("平行"), "{}", a.status);
    a.event(Input::Key("Esc".into()));
}

#[test]
fn offset_and_trim_tools_work_by_clicks() {
    let mut a = app();
    a.run_line(r#"cmd arch.wall {"x0":0,"y0":0,"x1":4,"y1":0,"snap":false}"#)
        .unwrap();
    a.run_line(r#"cmd arch.wall {"x0":5,"y0":-1,"x1":5,"y1":3,"snap":false}"#)
        .unwrap();
    a.set_layout(daidalos_viewer::Layout::Plan);
    a.tool_opts.insert("dist".into(), serde_json::json!(2.0));
    a.command_args("arch.offset", serde_json::json!({}));
    a.run_line("wclick 2 0").unwrap(); // 壁 1
    a.run_line("wclick 2 -1").unwrap(); // 右側(進行方向に向かって右)= 負
    assert_eq!(wall_pts(&a).len(), 3, "{}", a.status);
    assert_eq!(wall_pts(&a)[2], ([0.0, -2.0], [4.0, -2.0]));
    a.event(Input::Key("Esc".into()));
    // トリム: 壁 1 の左側・壁 2 の上側をクリック → 壁 1 の右端が (5,0) へ、壁 2 の始点側が (5,0) へ
    a.command_args("arch.trim", serde_json::json!({}));
    a.run_line("wclick 0.5 0").unwrap();
    a.run_line("wclick 5 2").unwrap();
    let w = wall_pts(&a);
    assert_eq!((w[0].1, w[1].0), ([5.0, 0.0], [5.0, 0.0]), "{}", a.status);
}

#[test]
fn grid_and_level_tools_make_numbered_elements() {
    let mut a = app();
    let n0 = daidalos_arch::levels(&a.doc).len();
    let g0 = daidalos_arch::grid_lines(&a.doc).len();
    a.set_layout(daidalos_viewer::Layout::Plan);
    a.tool_opts.insert("count".into(), serde_json::json!(3));
    a.tool_opts.insert("spacing".into(), serde_json::json!(6.0));
    a.command_args("arch.grid", serde_json::json!({}));
    a.run_line("wclick 0 -1").unwrap();
    a.run_line("wclick 0 7").unwrap(); // 縦線 → X1・X2・X3
    assert_eq!(daidalos_arch::grid_lines(&a.doc).len(), g0 + 3, "{}", a.status);
    a.event(Input::Key("Esc".into()));
    a.tool_opts.clear();
    a.tool_opts.insert("height".into(), serde_json::json!(2.8));
    a.tool_opts.insert("count".into(), serde_json::json!(2));
    a.command_args("arch.level", serde_json::json!({}));
    a.run_line("wclick 1 1").unwrap();
    let ls = daidalos_arch::levels(&a.doc);
    assert_eq!(ls.len(), n0 + 2, "{}", a.status);
    assert!((ls[n0 + 1].2 - ls[n0 - 1].2 - 5.6).abs() < 1e-9);
}

fn decl(s: &str) -> toml::Table {
    s.parse().unwrap()
}

#[test]
fn plugin_toml_declarations_make_a_tool_snap_lines_and_a_temp_dim() {
    let mut a = app();
    a.run_line(r#"cmd arch.wall {"x0":0,"y0":0,"x1":4,"y1":0,"snap":false}"#)
        .unwrap();
    a.set_layout(daidalos_viewer::Layout::Plan);
    // ツール: 通り芯コマンドを「2 点クリック」のツールとして宣言する
    a.extra_decls.push((
        "tools",
        decl(
            r#"command = "arch.grid"
points = 2
args = ["x0", "y0", "x1", "y1"]
chain = false"#,
        ),
    ));
    let g0 = daidalos_arch::grid_lines(&a.doc).len();
    a.command_args("arch.grid", serde_json::json!({}));
    assert_eq!(a.tool_command(), Some("arch.grid"));
    a.run_line("wclick 2 -3").unwrap();
    a.run_line("wclick 2 5").unwrap();
    assert_eq!(daidalos_arch::grid_lines(&a.doc).len(), g0 + 1, "{}", a.status);
    a.event(Input::Key("Esc".into()));
    // スナップ対象: 壁の component の start/end を線として拾う
    let lines = daidalos_viewer::decl::snap_lines(
        &a.doc,
        &[decl(
            r#"component = "Wall"
start = "start"
end = "end""#,
        )],
    );
    assert_eq!(lines, vec![([0.0, 0.0], [4.0, 0.0])]);
    // 一時寸法: 選択した壁の from → to の距離を直すと command に arg が渡る
    let d = daidalos_viewer::decl::decl_dims(
        &a.doc,
        &[a.element("壁 1").unwrap()],
        &[decl(
            r#"component = "Wall"
from = "start"
to = "end"
command = "arch.edit"
arg = "length""#,
        )],
    );
    assert_eq!(d.len(), 1);
    assert!((d[0].value - 4.0).abs() < 1e-9);
    assert_eq!(d[0].apply(5.0), serde_json::json!({"length": 5.0}));
}

#[test]
fn 構造の荷重と境界条件は平面のクリックで梁に配置される() {
    use daidalos_struct::{BeamLoad, EndCond};
    let mut a = App::factory2((1000, 700));
    a.workspace = "struct".into();
    a.set_layout(daidalos_viewer::Layout::Plan);
    let (id, l) = {
        let d = &a.doc;
        let (i, _, l) = d
            .query::<(
                &daidalos_core::ElementId,
                &daidalos_core::components::Kind,
                &daidalos_testkit::Line,
            )>()
            .iter()
            .filter(|(_, k, l)| **k == daidalos_core::components::Kind::Beam && (l.start[2] - l.end[2]).abs() < 1e-6)
            .min_by_key(|(i, ..)| **i)
            .unwrap();
        (*i, *l)
    };
    let mid = [(l.start[0] + l.end[0]) / 2.0, (l.start[1] + l.end[1]) / 2.0];
    a.command_args("struct.beamload", serde_json::json!({}));
    assert_eq!(a.tool_command(), Some("struct.beamload"));
    a.run_line(&format!("wclick {} {}", mid[0], mid[1])).unwrap();
    assert!(
        a.doc.get::<BeamLoad>(id).is_some_and(|b| b.dead >= 10_000.0),
        "{}",
        a.status
    );
    a.event(daidalos_viewer::Input::Key("Esc".into()));
    a.command_args("struct.support", serde_json::json!({}));
    // 始端寄りの梁上(柱の真上は柱が選ばれる)
    let q = [l.start[0] * 0.8 + l.end[0] * 0.2, l.start[1] * 0.8 + l.end[1] * 0.2];
    a.run_line(&format!("wclick {} {}", q[0], q[1])).unwrap();
    assert!(a.doc.get::<EndCond>(id).is_some_and(|e| e.i), "{}", a.status);
}
