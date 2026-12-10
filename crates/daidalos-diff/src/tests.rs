use super::*;
use daidalos_core::{Op, Source};
use daidalos_geom::{Aabb, Affine, MeshKey, Tier};
use daidalos_testkit::{Line, Section};

struct Spec {
    kind: Kind,
    name: &'static str,
    cat: &'static str,
    level: &'static str,
    a: [f64; 3],
    b: [f64; 3],
    section: Option<&'static str>,
}

fn wall(name: &'static str, a: [f64; 3], b: [f64; 3]) -> Spec {
    Spec {
        kind: Kind::Wall,
        name,
        cat: "外壁",
        level: "1FL",
        a,
        b,
        section: None,
    }
}

/// レベル 1FL・2FL と、`specs` の要素を持つ文書。`skip` は ID をずらす(別系列の版を作る)
fn build(specs: &[Spec], skip: u64) -> Document {
    let mut doc = Document::new();
    daidalos_geom::register(&mut doc);
    daidalos_testkit::register(&mut doc);
    let mut tx = doc.begin("t");
    let pad: Vec<_> = (0..skip).map(|_| tx.spawn()).collect();
    for p in pad {
        tx.despawn(p).unwrap();
    }
    let mut levels = HashMap::new();
    for (n, z) in [("1FL", 0.0), ("2FL", 2.8)] {
        let l = tx.spawn();
        tx.set(l, Kind::Level).unwrap();
        tx.set(l, Name(n.into())).unwrap();
        tx.set(l, Elevation(z)).unwrap();
        levels.insert(n, l);
    }
    for s in specs {
        let id = tx.spawn();
        tx.set(id, s.kind).unwrap();
        tx.set(id, Name(s.name.into())).unwrap();
        tx.set(id, Category(s.cat.into())).unwrap();
        tx.set(id, Level(levels[s.level])).unwrap();
        tx.set(id, Line { start: s.a, end: s.b }).unwrap();
        if let Some(sec) = s.section {
            tx.set(id, Section(sec.into())).unwrap();
        }
        let (mut lo, mut hi) = ([0.0; 3], [0.0; 3]);
        for k in 0..3 {
            lo[k] = s.a[k].min(s.b[k]) - if k == 2 { 0.0 } else { 0.1 };
            hi[k] = s.a[k].max(s.b[k]) + if k == 2 { 2.8 } else { 0.1 };
        }
        tx.set(
            id,
            Geometry {
                tier: Tier::A,
                mesh: MeshKey(1),
                transform: Affine([[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]]),
                bounds: Aabb { min: lo, max: hi },
                pending: None,
            },
        )
        .unwrap();
    }
    tx.commit(Op::new("t", Source::Api));
    doc
}

fn base() -> Vec<Spec> {
    vec![
        wall("W1", [0.0, 0.0, 0.0], [5.0, 0.0, 0.0]),
        wall("W2", [5.0, 0.0, 0.0], [5.0, 4.0, 0.0]),
        wall("W3", [5.0, 4.0, 0.0], [0.0, 4.0, 0.0]),
        wall("W4", [0.0, 4.0, 0.0], [0.0, 0.0, 0.0]),
        Spec {
            kind: Kind::Column,
            name: "C1",
            cat: "柱",
            level: "1FL",
            a: [1.0, 1.0, 0.0],
            b: [1.0, 1.0, 0.0],
            section: Some("H-200"),
        },
    ]
}

fn run(a: &Document, b: &Document, o: &DiffOpts) -> DocDiff {
    compare(&Side::one(a, None), &Side::one(b, None), o)
}

fn names(d: &DocDiff, ids: &[ElementId], b: bool) -> Vec<String> {
    let mut v: Vec<_> = ids
        .iter()
        .map(|k| if b { d.elem_b(*k) } else { d.elem_a(*k) }.unwrap().name.clone())
        .collect();
    v.sort();
    v
}

/// 既知の差: W4 削除、W5 追加、W2 を +1m 移動、C1 の断面変更、2FL の高さ変更
fn modified(skip: u64) -> Document {
    let mut s = base();
    s[1] = wall("W2", [6.0, 0.0, 0.0], [6.0, 4.0, 0.0]);
    s[4].section = Some("H-300");
    s.push(wall("W5", [0.0, 6.0, 0.0], [5.0, 6.0, 0.0]));
    let mut d = build(&s, skip);
    let w4 = d
        .query::<(&ElementId, &Name)>()
        .iter()
        .find(|(_, n)| n.0 == "W4")
        .map(|(i, _)| *i)
        .unwrap();
    let mut tx = d.begin("del");
    tx.despawn(w4).unwrap();
    tx.commit(Op::new("del", Source::Api));
    let l = d
        .query::<(&ElementId, &Name)>()
        .iter()
        .find(|(_, n)| n.0 == "2FL")
        .map(|(i, _)| *i)
        .unwrap();
    let mut tx = d.begin("h");
    tx.set(l, Elevation(3.0)).unwrap();
    tx.commit(Op::new("h", Source::Api));
    d
}

fn check_known(d: &DocDiff) {
    assert_eq!(names(d, &d.removed, false), ["W4"]);
    assert_eq!(names(d, &d.added, true), ["W5"]);
    assert_eq!(d.moved.len(), 1);
    let m = &d.moved[0];
    assert_eq!(d.elem_b(m.pair.b).unwrap().name, "W2");
    assert!((m.dist - 1.0).abs() < 1e-9 && (m.delta[0] - 1.0).abs() < 1e-9, "{m:?}");
    let col = d
        .changed
        .iter()
        .find(|c| d.elem_b(c.0.b).unwrap().name == "C1")
        .unwrap();
    let p = col.1.props.iter().find(|p| p.component == "Section").unwrap();
    assert_eq!(
        (p.old.clone().unwrap(), p.new.clone().unwrap()),
        ("H-200".into(), "H-300".into())
    );
    let lv = d
        .changed
        .iter()
        .find(|c| d.elem_b(c.0.b).unwrap().name == "2FL")
        .unwrap();
    assert_eq!(lv.1.props[0].component, "Elevation");
    // W1・W3・1FL は変わらない
    assert_eq!(d.unchanged.len(), 3);
}

#[test]
fn 既知の差を分類する_同じid() {
    let d = run(&build(&base(), 0), &modified(0), &DiffOpts::default());
    assert!(d.series);
    check_known(&d);
    assert!(d.matched_by.values().all(|m| m.1 == MatchBy::Id));
}

#[test]
fn idが違う版でも名前と位置で照合できる() {
    let d = run(&build(&base(), 0), &modified(100), &DiffOpts::default());
    assert!(!d.series);
    check_known(&d);
    assert!(d.matched_by.values().all(|m| m.1 == MatchBy::Name));
}

#[test]
fn 許容値以下の移動は無視する() {
    let mut s = base();
    s[0] = wall("W1", [0.003, 0.0, 0.0], [5.003, 0.0, 0.0]);
    let (a, b) = (build(&base(), 0), build(&s, 0));
    let d = run(&a, &b, &DiffOpts::default());
    assert!(d.moved.is_empty() && d.changed.is_empty(), "{:?}", d.moved);
    let o = DiffOpts {
        move_tol: 0.001,
        ..Default::default()
    };
    assert_eq!(run(&a, &b, &o).moved.len(), 1);
}

#[test]
fn 室の改名は位置で対応づけて名前の変更にする() {
    let room = |n| Spec {
        kind: Kind::Room,
        name: n,
        cat: "室",
        level: "1FL",
        a: [1.0, 1.0, 0.0],
        b: [3.0, 3.0, 0.0],
        section: None,
    };
    let (a, b) = (build(&[room("居間")], 0), build(&[room("LDK")], 50));
    let d = run(&a, &b, &DiffOpts::default());
    assert_eq!(d.changed.len(), 1);
    assert_eq!(d.changed[0].1.name, Some(("居間".into(), "LDK".into())));
    assert_eq!(d.matched_by[&d.changed[0].0.b].1, MatchBy::Position);
}

#[test]
fn 手動の対応づけで追加と削除が同一要素になる() {
    let (a, b) = (
        build(&[wall("A", [0.0; 3], [2.0, 0.0, 0.0])], 0),
        build(&[wall("B", [0.0, 20.0, 0.0], [2.0, 20.0, 0.0])], 40),
    );
    let d0 = run(&a, &b, &DiffOpts::default());
    assert_eq!((d0.added.len(), d0.removed.len()), (1, 1));
    let o = d0.opts.with_manual(d0.removed[0], d0.added[0]);
    let d = run(&a, &b, &o);
    assert_eq!((d.added.len(), d.removed.len()), (0, 0));
    assert_eq!(d.matched_by[&d0.added[0]].1, MatchBy::Manual);
    assert!((d.moved[0].dist - 20.0).abs() < 1e-9);
}

#[test]
fn 複数文書の側を結合して比べる() {
    let f1 = [wall("1F-W", [0.0; 3], [4.0, 0.0, 0.0])];
    let f2 = [Spec {
        level: "2FL",
        ..wall("2F-W", [0.0, 0.0, 2.8], [4.0, 0.0, 2.8])
    }];
    let (a1, a2) = (build(&f1, 0), build(&f2, 0));
    let b = build(
        &[
            wall("1F-W", [0.0; 3], [4.0, 0.0, 0.0]),
            Spec {
                level: "2FL",
                ..wall("2F-W", [1.0, 0.0, 2.8], [5.0, 0.0, 2.8])
            },
        ],
        7,
    );
    let s = Side {
        docs: vec![(&a1, None), (&a2, None)],
    };
    let d = compare(&s, &Side::one(&b, None), &DiffOpts::default());
    assert_eq!(d.moved.len(), 1);
    assert_eq!(d.elem_b(d.moved[0].pair.b).unwrap().level, "2FL");
    assert_eq!(split(d.moved[0].pair.a).0, 1);
}

#[test]
fn 統計とcsv() {
    let d = run(&build(&base(), 0), &modified(0), &DiffOpts::default());
    let s = stats(&d, GroupBy::Kind);
    let wall = s.rows.iter().find(|r| r.group == "壁").unwrap();
    assert_eq!((wall.added, wall.removed, wall.moved, wall.unchanged), (1, 1, 1, 2));
    assert_eq!((wall.count_a, wall.count_b), (4, 4));
    assert_eq!(
        s.total.added + s.total.removed + s.total.moved + s.total.changed + s.total.unchanged,
        8
    );
    let c = csv(&d);
    assert!(c.starts_with("状態,種類"));
    assert!(
        c.lines()
            .any(|l| l.starts_with("移動,壁,外壁,W2") && l.contains("1000.0")),
        "{c}"
    );
    assert!(c.lines().any(|l| l.contains("Section") && l.contains("H-300")));
    assert!(stats_csv(&s, GroupBy::Level).contains("合計"));
}

#[test]
fn 大規模でも数秒以内() {
    let many = |dx: f64| -> Vec<Spec> {
        (0..30_000)
            .map(|i| {
                let n: &'static str = Box::leak(format!("W{i}").into_boxed_str());
                let (x, y) = ((i % 200) as f64 * 3.0 + dx, (i / 200) as f64 * 3.0);
                wall(n, [x, y, 0.0], [x + 2.0, y, 0.0])
            })
            .collect()
    };
    let (a, b) = (build(&many(0.0), 0), build(&many(0.5), 3));
    let t = std::time::Instant::now();
    let d = run(&a, &b, &DiffOpts::default());
    assert_eq!(d.moved.len(), 30_000);
    eprintln!("30000 要素の比較: {:?}", t.elapsed());
    assert!(t.elapsed().as_secs_f64() < 5.0, "{:?}", t.elapsed());
}
