//! 取り込んだ IFC・DXF のリンクが平面図に出る。GPU は要らない。

use daidalos_io::link;
use daidalos_viewer::App;
use serde_json::json;

#[test]
fn リンクしたifcとdxfは平面図に出る() {
    let dir = std::env::temp_dir().join(format!("dd-link-plan-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (ifc, dxf) = (dir.join("f.ifc"), dir.join("f.dxf"));
    let mut a = App::factory2((800, 600));
    a.command_args("io.ifc", json!({"path": ifc}));
    a.command_args("io.dxf", json!({"path": dxf, "scale": 100}));
    assert!(ifc.exists() && dxf.exists(), "{}", a.status);
    a.new_project("arch");
    a.command_args("io.link", json!({"path": ifc, "placement": "center"}));
    a.command_args("io.link", json!({"path": dxf}));
    assert!(a.last_error.is_none(), "{:?}", a.last_error);
    let ls = link::links(&a.doc);
    assert_eq!(ls.len(), 2);
    let kids = link::children(&a.doc, ls[0].0);
    assert!(kids.len() > 100);
    let def = daidalos_view::new_view_def("平面図", 0.0, None, 0.0);
    let d = a.view_drawing(&def, 200).expect("平面図");
    let from_ifc = d
        .items
        .iter()
        .filter(|it| it.id.is_some_and(|i| kids.contains(&i)))
        .count();
    assert!(from_ifc > 0, "IFC のリンクが平面図に出ていない");
    let dxf_lines = d.items.len() - from_ifc;
    assert!(dxf_lines > 100, "{dxf_lines}");
}
