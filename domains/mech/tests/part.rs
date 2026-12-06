//! SolidCore を実際に呼ぶ: フィーチャツリー → B-rep、パラメータ変更の差分再計算、穴の認識、STEP。

use daidalos_mech::*;

fn feat(name: &str, f: Feature) -> Feat {
    Feat {
        name: name.into(),
        suppressed: false,
        f,
    }
}

#[test]
fn ブラケットが作れて体積と穴が合う() {
    let part = template("bracket").unwrap();
    let b = build(&part);
    assert!(b.error.is_none(), "{:?}", b.error);
    let s = b.size();
    assert!(
        (s[0] - 80.0).abs() < 1e-3 && (s[1] - 50.0).abs() < 1e-3 && (s[2] - 12.0).abs() < 1e-3,
        "{s:?}"
    );
    assert_eq!(b.holes.len(), 4, "{:?}", b.holes);
    assert!(b.holes.iter().all(|h| h.through && (h.dia - 6.5).abs() < 1e-6));
    // 体積: 板 − 角の丸み − ポケット − 穴 + ボス を面積から手計算
    let t = 12.0;
    let plate = (80.0 * 50.0 - (4.0 - std::f64::consts::PI) * 36.0) * t;
    let r = 5.0;
    let pocket_area = 44.0 * 30.0 - (4.0 - std::f64::consts::PI) * r * r;
    let pocket = pocket_area * 6.0;
    let holes = 4.0 * std::f64::consts::PI * 3.25 * 3.25 * t;
    let boss = std::f64::consts::PI * 16.0 * 6.0;
    let want = plate - pocket - holes + boss;
    assert!((b.volume_mm3 - want).abs() / want < 0.01, "{} vs {want}", b.volume_mm3);
}

#[test]
fn パラメータを変えると後ろのフィーチャだけ再計算される() {
    let mut part = template("bracket").unwrap();
    // 他のテストとキャッシュを共有しないように、このテストだけの寸法にする
    part.set_param("PD", 6.25);
    let a = build(&part);
    assert_eq!(
        a.recomputed, 6,
        "初回は B-rep を作る 6 フィーチャ(スケッチ 3 は数えない)"
    );
    // 穴径は取付穴だけに効く: 穴とパターンの 2 つだけ再計算
    part.set_param("HD", 5.0);
    let b = build(&part);
    assert_eq!(b.recomputed, 2, "{:?}", b.steps);
    assert!(b.holes.iter().all(|h| (h.dia - 5.0).abs() < 1e-6));
    // 幅 W を変えると全部に効く(ベース以降)
    part.set_param("W", 100.0);
    let c = build(&part);
    assert!(c.recomputed >= 6);
    assert!((c.size()[0] - 100.0).abs() < 1e-3);
    // 元に戻すとキャッシュから(再計算 0)
    part.set_param("W", 80.0);
    part.set_param("HD", 6.5);
    assert_eq!(build(&part).recomputed, 0);
}

#[test]
fn 抑制とパーツの終わりと順序変更() {
    let mut part = template("bracket").unwrap();
    part.features[4].suppressed = true; // ポケットを抑制
    let b = build(&part);
    assert!(b.error.is_none());
    assert_eq!(b.steps[4].state, "抑制");
    let full = build(&template("bracket").unwrap());
    assert!(b.volume_mm3 > full.volume_mm3);
    part.features[4].suppressed = false;
    part.rollback = Some(2);
    let b = build(&part);
    assert_eq!(b.steps[1].state, "ok");
    assert_eq!(b.steps[2].state, "ロールバック");
    assert!(
        (b.volume_mm3 - 80.0 * 50.0 * 12.0).abs() < 1.0,
        "ベースだけ: {}",
        b.volume_mm3
    );
    // 押し出しをスケッチより前に動かすと作れない
    let mut p2 = template("bracket").unwrap();
    let f = p2.features.remove(1);
    p2.features.insert(0, f);
    assert!(build(&p2).error.is_some());
}

#[test]
fn 回転_リブ_面取り_シェル_ミラー() {
    let p: Params = Params::new();
    // 回転: 半径 10 の円柱(長方形を回す)
    let mut sk = Sketch::new("XZ", "0");
    sk.add_rect(&p, "0", "0", "10", "30");
    let mut part = Part {
        name: "回転体".into(),
        params: vec![],
        features: vec![
            feat("s", Feature::Sketch(sk)),
            feat(
                "r",
                Feature::Revolve {
                    sketch: "s".into(),
                    angle: "360".into(),
                    axis: "y".into(),
                    at: "0".into(),
                },
            ),
        ],
        ..Default::default()
    };
    let b = build(&part);
    assert!(b.error.is_none(), "{:?}", b.error);
    assert!(
        (b.volume_mm3 - std::f64::consts::PI * 100.0 * 30.0).abs() / b.volume_mm3 < 0.01,
        "{}",
        b.volume_mm3
    );
    // 箱: 面取り
    let mut sk = Sketch::new("XY", "0");
    sk.add_rect(&p, "0", "0", "40", "30");
    part.features = vec![
        feat("s", Feature::Sketch(sk)),
        feat(
            "e",
            Feature::Extrude {
                sketch: "s".into(),
                depth: "20".into(),
                cut: false,
                reverse: false,
                symmetric: false,
            },
        ),
        feat(
            "c",
            Feature::Chamfer {
                edges: "top".into(),
                distance: "2".into(),
            },
        ),
    ];
    let b = build(&part);
    assert!(b.error.is_none(), "{:?}", b.error);
    assert!(b.volume_mm3 < 40.0 * 30.0 * 20.0 - 100.0, "{}", b.volume_mm3);
    // シェル: 上を開けて板厚 2
    part.features[2].f = Feature::Shell {
        thickness: "2".into(),
        open: "top".into(),
    };
    let b = build(&part);
    assert!(b.error.is_none(), "{:?}", b.error);
    let want = 40.0 * 30.0 * 20.0 - 36.0 * 26.0 * 18.0;
    assert!((b.volume_mm3 - want).abs() / want < 0.02, "{} vs {want}", b.volume_mm3);
    // ミラー: 穴を x = 20 で折り返すと 2 個
    part.features[2] = feat(
        "h",
        Feature::Hole {
            z: String::new(),
            x: "8".into(),
            y: "15".into(),
            dia: "5".into(),
            depth: "0".into(),
        },
    );
    part.features.push(feat(
        "m",
        Feature::Mirror {
            source: "h".into(),
            about: "YZ".into(),
            at: "20".into(),
        },
    ));
    let b = build(&part);
    assert!(b.error.is_none(), "{:?}", b.error);
    assert_eq!(b.holes.len(), 2);
    assert!(b.holes.iter().any(|h| (h.x - 32.0).abs() < 1e-6));
    // リブ
    let mut sk = Sketch::new("XZ", "15");
    sk.add_poly(
        &p,
        &[
            ("0".into(), "20".into()),
            ("20".into(), "20".into()),
            ("0".into(), "40".into()),
        ],
    );
    part.features = part.features[..2].to_vec();
    part.features.push(feat("rs", Feature::Sketch(sk)));
    part.features.push(feat(
        "rib",
        Feature::Rib {
            sketch: "rs".into(),
            thickness: "3".into(),
        },
    ));
    let b = build(&part);
    assert!(b.error.is_none(), "{:?}", b.error);
    assert!(b.volume_mm3 > 40.0 * 30.0 * 20.0 + 1.0);
}

#[test]
fn step_を書き出せて読める() {
    let b = build(&template("bracket").unwrap());
    let t = b.step_text().unwrap();
    assert!(t.starts_with("ISO-10303-21"), "{}", &t[..40.min(t.len())]);
    assert!(t.contains("CYLINDRICAL_SURFACE") && t.contains("ADVANCED_FACE"));
    assert!(solidcraft_kernel::step_validate(&t).is_ok());
}
