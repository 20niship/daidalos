//! 動的な断面(ライブカット): 切り口の座標・面積、切断位置を動かしたときの変化、ビューの保存と再開、書き出し。

use daidalos_view::{Drawing, Shape, ViewKind};
use daidalos_viewer::{App, Layout, livecut::CutMode};
use serde_json::json;

/// 床スラブ(10 × 6 m、厚さ 0.2)・壁(y = 3、厚さ 0.2、高さ 3)・柱(0.4 角の壁、高さ 3)の小さな建物
fn building() -> App {
    let mut a = App::dummy(0, (1000, 700));
    a.run_line("new arch").unwrap();
    a.command_args("arch.slab", json!({"points": "0,0 10,0 10,6 0,6", "thickness": 0.2}));
    a.command_args(
        "arch.wall",
        json!({"x0":0,"y0":3,"x1":10,"y1":3,"thickness":0.2,"height":3.0,"snap":false}),
    );
    a.command_args(
        "arch.wall",
        json!({"x0":7.8,"y0":1,"x1":8.2,"y1":1,"thickness":0.4,"height":3.0,"snap":false}),
    );
    assert!(a.last_error.is_none(), "{:?}", a.last_error);
    a
}

fn area(rings: &[Vec<[f64; 2]>]) -> f64 {
    let a = |r: &Vec<[f64; 2]>| {
        (0..r.len())
            .map(|i| r[i][0] * r[(i + 1) % r.len()][1] - r[(i + 1) % r.len()][0] * r[i][1])
            .sum::<f64>()
            .abs()
            / 2.0
    };
    a(&rings[0]) - rings[1..].iter().map(a).sum::<f64>()
}

/// 塗り(切り口)の (要素, 面積, 外周の範囲)
fn fills(d: &Drawing) -> Vec<(u64, f64, [f64; 4])> {
    d.items
        .iter()
        .filter_map(|i| match &i.shape {
            Shape::Fill { rings, .. } => {
                let (mut lo, mut hi) = ([f64::MAX; 2], [f64::MIN; 2]);
                for p in &rings[0] {
                    for k in 0..2 {
                        lo[k] = lo[k].min(p[k]);
                        hi[k] = hi[k].max(p[k]);
                    }
                }
                Some((i.id.map_or(0, |x| x.0), area(rings), [lo[0], lo[1], hi[0], hi[1]]))
            }
            _ => None,
        })
        .collect()
}

fn sheet(a: &mut App) -> Drawing {
    a.drawing_now().expect("2D の断面図が出ている")
}

#[test]
fn 切り口の座標と面積が理論値と一致する() {
    let mut a = building();
    a.command_args("core.cut", json!({"x0": 5.0, "y0": -1.0, "x1": 5.0, "y1": 7.0}));
    assert_eq!(a.layout, Layout::Split, "3D と 2D の断面図を並べる");
    let f = fills(&sheet(&mut a));
    // 横軸は切断線の始点(5, -1)からの距離 = y + 1
    let slab = f
        .iter()
        .find(|x| (x.1 - 6.0 * 0.2).abs() < 1e-6)
        .expect("スラブの切り口 6 m × 0.2 m");
    assert!(
        (slab.2[0] - 1.0).abs() < 1e-6 && (slab.2[2] - 7.0).abs() < 1e-6,
        "{slab:?}"
    );
    let wall = f
        .iter()
        .find(|x| (x.1 - 0.2 * 3.0).abs() < 1e-6)
        .expect("壁の切り口 0.2 × 3");
    assert!(
        (wall.2[0] - 3.9).abs() < 1e-6 && (wall.2[2] - 4.1).abs() < 1e-6,
        "{wall:?}"
    );
    assert!((wall.2[3] - wall.2[1] - 3.0).abs() < 1e-6, "壁の高さ 3 m");
    assert_eq!(f.len(), 2, "柱(x = 7.8..8.2)は切断線 x = 5 に掛からない: {f:?}");
}

#[test]
fn 切断位置を動かすと図形が変わり_3d_の切り箱も追従する() {
    let mut a = building();
    a.command_args("core.cut", json!({"x0": 5.0, "y0": -1.0, "x1": 5.0, "y1": 7.0}));
    let box0 = a.view.section.expect("3D の切り箱");
    // x = 8 に動かす(切断線の左法線 = 向き (0,1) の左 = -x なので、-3 で x = 8)
    a.command_args("core.cut", json!({"move": -3.0}));
    let Some(CutMode::Vertical(p, q)) = a.cut_mode() else {
        panic!("鉛直断面のまま")
    };
    assert!((p[0] - 8.0).abs() < 1e-9 && (q[0] - 8.0).abs() < 1e-9, "{p:?} {q:?}");
    let f = fills(&sheet(&mut a));
    let col = f
        .iter()
        .filter(|x| (x.2[2] - x.2[0] - 0.4).abs() < 1e-6 && (x.2[3] - x.2[1] - 3.0).abs() < 1e-6)
        .count();
    assert_eq!(col, 1, "柱の切り口 0.4 × 3 が現れる: {f:?}");
    assert!(a.view.section.unwrap().min != box0.min || a.view.section.unwrap().max != box0.max);
    // 反転すると見る向きが逆になり、水平軸は終点からの距離になる
    a.command_args("core.cut", json!({"flip": true}));
    let f = fills(&sheet(&mut a));
    let slab = f.iter().find(|x| (x.1 - 1.2).abs() < 1e-6).unwrap();
    assert!((slab.2[0] - 1.0).abs() < 1e-6, "反転後も全長は同じ: {slab:?}");
    // 範囲の外へ出ると切り口はなくなる
    a.command_args("core.cut", json!({"move": -6.0}));
    assert!(fills(&sheet(&mut a)).is_empty());
}

#[test]
fn 水平断面は高さで切り_3d_は上を取り除く() {
    let mut a = building();
    a.command_args("core.cut", json!({"mode": "horizontal", "z": 1.5}));
    assert!(matches!(a.cut_mode(), Some(CutMode::Horizontal(z)) if (z - 1.5).abs() < 1e-9));
    let b = a.view.section.expect("切り箱");
    assert!((b.max[2] - 1.5).abs() < 0.01, "切断面より上は描かない: {b:?}");
    a.command_args("core.cut", json!({"move": 1.0}));
    assert!((a.plan_level - 2.5).abs() < 1e-9);
    a.command_args("core.cut", json!({"off": true}));
    assert!(a.cut_mode().is_none() && a.view.section.is_none());
}

#[test]
fn 壁の面で切る() {
    let mut a = building();
    a.command_args("core.cut", json!({"along": "壁 1"}));
    let Some(CutMode::Vertical(p, q)) = a.cut_mode() else {
        panic!("{}", a.status)
    };
    assert!((p[1] - 3.0).abs() < 1e-9 && (q[1] - 3.0).abs() < 1e-9, "{p:?} {q:?}");
}

#[test]
fn ビューに保存して開き直すと同じ図になり_位置を直せる() {
    let mut a = building();
    a.command_args(
        "arch.sectionview",
        json!({"x0": 5.0, "y0": -1.0, "x1": 5.0, "y1": 7.0, "depth": 4.0, "name": "A"}),
    );
    let live = sheet(&mut a);
    let (id, _, def) = daidalos_view::views(&a.doc).into_iter().find(|v| v.1 == "A").unwrap();
    assert!(matches!(def.kind, ViewKind::Section { .. }));
    assert_eq!(def.ext.cut.map(|c| c.depth), Some(4.0));
    assert_eq!(a.live_view, Some(id));
    // 保存したビュー定義から図面を作り直すと、ライブの図と同じ
    let saved = a.view_drawing(&def, 200).unwrap();
    assert_eq!(saved.items.len(), live.items.len());
    // 切断位置を動かして確定すると、同じビューが更新される(要素は増えない)
    a.command_args("core.cut", json!({"move": -3.0}));
    a.cut_commit();
    let vs = daidalos_view::views(&a.doc);
    assert_eq!(
        vs.iter()
            .filter(|v| matches!(v.2.kind, ViewKind::Section { .. }))
            .count(),
        1
    );
    let ViewKind::Section { a: p, .. } = vs.iter().find(|v| v.0 == id).unwrap().2.kind else {
        unreachable!()
    };
    assert!((p[0] - 8.0).abs() < 1e-9);
    // 書き出し(SVG)に切り口が入る
    let svg = a
        .view_drawing(&vs.iter().find(|v| v.0 == id).unwrap().2, 200)
        .unwrap()
        .to_svg(200.0);
    assert!(svg.contains("<path") || svg.contains("<polygon") || svg.contains("<line"));
}

fn tmpdir() -> std::path::PathBuf {
    let n = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let d = std::env::temp_dir().join(format!("daidalos-livecut-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn 断面図を_dxf_svg_pdf_に書き出せる() {
    let mut a = building();
    a.command_args("core.cut", json!({"x0": 5.0, "y0": -1.0, "x1": 5.0, "y1": 7.0}));
    let dir = tmpdir();
    for (ext, head) in [("dxf", "SECTION"), ("svg", "<svg"), ("pdf", "%PDF")] {
        let p = dir.join(format!("cut.{ext}"));
        a.command_args("core.cut", json!({"export": p.to_str().unwrap()}));
        assert!(a.last_error.is_none(), "{ext}: {:?}", a.last_error);
        let t = std::fs::read(&p).unwrap();
        assert!(String::from_utf8_lossy(&t).contains(head), "{ext}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn 数千要素でも切断位置の移動が速い() {
    let mut a = building();
    for i in 0..3000 {
        let (x, y) = ((i % 60) as f64 * 3.0, (i / 60) as f64 * 3.0 + 10.0);
        a.command_args(
            "arch.wall",
            json!({"x0": x, "y0": y, "x1": x + 2.0, "y1": y, "thickness": 0.2, "height": 3.0, "snap": false}),
        );
    }
    a.command_args("core.cut", json!({"x0": 30.0, "y0": -1.0, "x1": 30.0, "y1": 200.0}));
    let t = std::time::Instant::now();
    for k in 0..10 {
        a.command_args("core.cut", json!({"move": 0.5}));
        let _ = sheet(&mut a);
        let _ = k;
    }
    let per = t.elapsed().as_secs_f64() / 10.0;
    // ponytail: 閾値は緩く(開発機の最適化ビルドで数 ms)。厳しくするなら要素の索引を使う
    assert!(per < 0.5, "1 回あたり {per:.3} 秒");
    eprintln!("精密版 1 回あたり {per:.4} 秒(要素 {})", a.doc.len());
    // ドラッグ中は下書き(見えがかり・ハッチなし)で、図形数が減る
    let full = sheet(&mut a).items.len();
    a.cut_move(0.5, true);
    std::thread::sleep(std::time::Duration::from_millis(50));
    let draft = sheet(&mut a).items.len();
    assert!(draft < full, "下書き {draft} < 精密 {full}");
}

#[test]
fn 断面線は_3d_のビューをクリックして引ける() {
    use daidalos_viewer::{Button, Input};
    let mut a = building();
    a.ensure_scene_for_test();
    a.command_args("arch.sectionview", json!({}));
    assert!(a.tool.is_some());
    assert_eq!(a.layout, Layout::Split, "3D も並べて、どちらでもクリックできる");
    let (r3, _) = a.rects();
    let r = r3.expect("3D のビュー");
    for fx in [0.35, 0.65] {
        let (x, y) = (r.x as f64 + r.w as f64 * fx, r.y as f64 + r.h as f64 * 0.7);
        a.event(Input::Move(x, y));
        a.event(Input::Down(Button::Left, x, y));
        a.event(Input::Up(Button::Left, x, y));
    }
    assert!(a.section_cut.is_some(), "{}", a.status);
    assert!(a.tool.is_none(), "1 本引いたらツールは終わる");
    // 3D(左)と断面図(右)が横に並ぶ
    let (r3, r2) = a.rects();
    assert!(r3.unwrap().x < r2.unwrap().x);
}

#[test]
fn 壁の面をクリックしてその面で切る() {
    let mut a = building();
    a.command_args("arch.sectionview", json!({}));
    a.tool_opts.insert("onface".into(), json!(true));
    // 壁(y = 3、厚さ 0.2)の北側(y = 3.3)をクリックすると、北面(y = 3.1)が切断線になる
    a.run_line("wclick 4 3.3").unwrap();
    let Some(CutMode::Vertical(p, q)) = a.cut_mode() else {
        panic!("{}", a.status)
    };
    assert!((p[1] - 3.1).abs() < 1e-6 && (q[1] - 3.1).abs() < 1e-6, "{p:?} {q:?}");
    assert!(a.cut_ext().flip, "クリックした側から壁を見る向き");
}
