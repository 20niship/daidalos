use std::sync::Arc;

use daidalos_core::components::{Kind, Name};
use daidalos_core::{Document, ElementId, Op, Source};
use daidalos_geom::bvh::Bvh;
use daidalos_geom::clash::clash;
use daidalos_geom::section::{Cut, Section};
use daidalos_geom::tier_b::{Opening, Wall, extrude_layers, slab_layers, wall_layers, wall_plan};
use daidalos_geom::{Aabb, Affine, Geometry, Lod, Mesh, Profile, tier_a};
use daidalos_testkit::{EAVE, Section as Sec, Size, factory2_with_geometry};
use geo::{Area, BooleanOps, MultiPolygon};

fn by_name(doc: &Document, name: &str) -> ElementId {
    *doc.query::<(&ElementId, &Name)>()
        .iter()
        .find(|(_, n)| n.0 == name)
        .unwrap()
        .0
}

fn mesh_of(g: &daidalos_geom::Geom, doc: &Document, id: ElementId) -> Arc<Mesh> {
    g.library.get(doc.get::<Geometry>(id).unwrap().mesh).unwrap()
}

fn close(a: f64, b: f64) {
    // 多角形演算(i_overlay)は座標を整数に丸めるので相対 1e-6 まで許す
    assert!((a - b).abs() < 1e-6 * b.abs().max(1.0), "{a} != {b}");
}

#[test]
fn factory2_is_tier_a_and_b_only() {
    let (doc, _, g) = factory2_with_geometry(None);
    let mut tiers = std::collections::BTreeMap::new();
    for (id, k) in doc.query::<(&ElementId, &Kind)>().iter() {
        let shaped = matches!(k, Kind::Column | Kind::Beam | Kind::Wall | Kind::Equipment | Kind::Pipe);
        let geo = doc.get::<Geometry>(*id);
        assert_eq!(geo.is_some(), shaped, "{k:?}");
        if let Some(geo) = geo {
            *tiers.entry(format!("{:?}", geo.tier)).or_insert(0) += 1;
            assert!(geo.pending.is_none());
            assert!(g.library.get(geo.mesh).unwrap().volume() > 0.0);
        }
    }
    // 柱 45 + 梁 76 + 設備 14 + 配管 2 = 段 A、外壁 24 = 段 B、段 C は 0
    assert_eq!(tiers.get("A"), Some(&137));
    assert_eq!(tiers.get("B"), Some(&24));
    assert_eq!(tiers.get("C"), None);

    // 外壁の合計: 外周 240 m × 厚さ 0.1 m × 高さ 12 m からシャッター 2 枚(6 × 5 m)を引いたもの。
    // 角が二重にも欠けにもなっていなければ、ちょうどこの値になる
    let total: f64 = doc
        .query::<(&ElementId, &Kind)>()
        .iter()
        .filter(|(_, k)| **k == Kind::Wall)
        .map(|(id, _)| mesh_of(&g, &doc, *id).volume())
        .sum();
    close(total, 240.0 * 0.1 * EAVE - 2.0 * 6.0 * 5.0 * 0.1);
    close(
        mesh_of(&g, &doc, by_name(&doc, "外壁 南 3")).volume(),
        (10.0 * EAVE - 30.0) * 0.1,
    );
}

#[test]
fn same_section_shares_one_mesh() {
    let (doc, _, g) = factory2_with_geometry(None);
    let keys: std::collections::BTreeSet<_> = doc
        .query::<(&Kind, &Geometry)>()
        .iter()
        .filter(|(k, _)| **k == Kind::Beam)
        .map(|(_, g)| g.mesh)
        .collect();
    // 76 本の梁は同じ断面・同じ長さ
    assert_eq!(keys.len(), 1);
    let a = mesh_of(&g, &doc, by_name(&doc, "大梁 YA 1-2"));
    let b = mesh_of(&g, &doc, by_name(&doc, "大梁 X5 B-C"));
    assert!(Arc::ptr_eq(&a, &b));
    // 変換行列は別
    let ta = doc.get::<Geometry>(by_name(&doc, "大梁 YA 1-2")).unwrap().transform;
    let tb = doc.get::<Geometry>(by_name(&doc, "大梁 X5 B-C")).unwrap().transform;
    assert_ne!(ta, tb);
    // 遠景は箱
    let key = doc.get::<Geometry>(by_name(&doc, "大梁 YA 1-2")).unwrap().mesh;
    assert_eq!(g.library.lod(key, Lod::Box).unwrap().positions.len(), 8);
    assert_eq!(Lod::for_view(0.5, 1000.0), Lod::Box);
}

#[test]
fn only_changed_elements_are_regenerated() {
    let (mut doc, mut dag, g) = factory2_with_geometry(None);
    let b = by_name(&doc, "大梁 YB 5-6");
    let other = by_name(&doc, "大梁 YB 4-5");
    let before = doc.get::<Geometry>(other).unwrap().clone();
    let mut tx = doc.begin("断面変更");
    tx.set(b, Sec("H-400×200".into())).unwrap();
    tx.commit(Op::new("struct.section", Source::Api));
    let r = dag.recompute(&mut doc);
    let geo: Vec<_> = r
        .evaluated
        .iter()
        .filter(|(n, _)| n == "geometry")
        .map(|(_, id)| *id)
        .collect();
    assert_eq!(geo, [b]);
    assert!(g.finish(&mut doc).is_empty());
    assert_eq!(doc.get::<Geometry>(other).unwrap(), &before);
    // せいが 500 → 400 mm
    let bz = doc.get::<Geometry>(b).unwrap().bounds;
    close(bz.max[2] - bz.min[2], 0.4);

    // 壁の厚さを変えると、その壁と取り合う両隣だけを作り直す
    let w = by_name(&doc, "外壁 南 3");
    let mut tx = doc.begin("壁厚");
    tx.set(w, Size([10.0, 0.2, EAVE])).unwrap();
    tx.commit(Op::new("arch.wall", Source::Api));
    dag.recompute(&mut doc);
    let mut done = g.finish(&mut doc);
    done.sort();
    let mut want = vec![w, by_name(&doc, "外壁 南 2"), by_name(&doc, "外壁 南 4")];
    want.sort();
    assert_eq!(done, want);

    // 開口を変えると、その壁だけ
    let s = by_name(&doc, "シャッター 2");
    let mut tx = doc.begin("開口");
    tx.set(s, Size([4.0, 0.1, 5.0])).unwrap();
    tx.commit(Op::new("arch.opening", Source::Api));
    dag.recompute(&mut doc);
    let host = by_name(&doc, "外壁 南 6");
    assert_eq!(g.finish(&mut doc), [host]);
    close(mesh_of(&g, &doc, host).volume(), (10.0 * EAVE - 20.0) * 0.1);

    // 開口を消すと壁が元に戻る(Undo で戻しても同じ)
    doc.undo();
    dag.recompute(&mut doc);
    assert_eq!(g.finish(&mut doc), [host]);
    close(mesh_of(&g, &doc, host).volume(), (10.0 * EAVE - 30.0) * 0.1);
    let mut tx = doc.begin("削除");
    tx.despawn(s).unwrap();
    tx.commit(Op::new("core.delete", Source::Api));
    dag.recompute(&mut doc);
    assert_eq!(g.finish(&mut doc), [host]);
    close(mesh_of(&g, &doc, host).volume(), 10.0 * EAVE * 0.1);
}

fn area(m: &MultiPolygon<f64>) -> f64 {
    m.unsigned_area()
}

fn wall(a: [f64; 2], b: [f64; 2]) -> Wall {
    Wall {
        start: a,
        end: b,
        base: 0.0,
        height: 3.0,
        thickness: 0.2,
    }
}

fn plans(walls: &[(u64, Wall)]) -> Vec<MultiPolygon<f64>> {
    walls.iter().map(|(id, w)| wall_plan(*id, w, walls)).collect()
}

#[test]
fn wall_joins() {
    // L 字: ID の小さい壁が角を取る。重なりもすき間もない
    let l = plans(&[(1, wall([0.0, 0.0], [5.0, 0.0])), (2, wall([0.0, 0.0], [0.0, 5.0]))]);
    close(area(&l[0]), 5.1 * 0.2);
    close(area(&l[1]), 4.9 * 0.2);
    close(area(&l[0].intersection(&l[1])), 0.0);
    close(area(&l[0].union(&l[1])), 5.1 * 0.2 + 4.9 * 0.2);

    // T 字: ID によらず縦棒が通しの壁の面で止まる
    for (a, b) in [(1, 2), (2, 1)] {
        let t = plans(&[(a, wall([-5.0, 0.0], [5.0, 0.0])), (b, wall([0.0, 0.0], [0.0, 5.0]))]);
        close(area(&t[0]), 10.0 * 0.2);
        close(area(&t[1]), 4.9 * 0.2);
        close(area(&t[0].intersection(&t[1])), 0.0);
    }

    // 十字: ID の大きい壁が 2 つに分かれる
    let x = plans(&[(1, wall([-5.0, 0.0], [5.0, 0.0])), (2, wall([0.0, -5.0], [0.0, 5.0]))]);
    close(area(&x[0]), 2.0);
    assert_eq!(x[1].0.len(), 2);
    close(area(&x[1]), 2.0 - 0.04);
}

#[test]
fn opening_area() {
    let w = wall([0.0, 0.0], [10.0, 0.0]);
    let o = Opening {
        at: [5.0, 0.0],
        width: 2.0,
        bottom: 0.5,
        height: 1.5,
    };
    let layers = wall_layers(&wall_plan(1, &w, &[]), &w, &[o]);
    assert_eq!(layers.len(), 3);
    // 立面(基準線で切った断面)の面積 = 壁の面積 − 開口の面積
    let s = daidalos_geom::section::layers(
        &layers,
        &Cut::Vertical {
            origin: [0.0, 0.0],
            dir: [1.0, 0.0],
        },
    );
    close(area(&s), 10.0 * 3.0 - 2.0 * 1.5);
    close(extrude_layers(&layers).volume(), (10.0 * 3.0 - 2.0 * 1.5) * 0.2);
    // 開口の高さで水平に切ると、開口の幅だけ欠ける
    let s = daidalos_geom::section::layers(&layers, &Cut::Horizontal { z: 1.0 });
    close(area(&s), 8.0 * 0.2);
    assert_eq!(s.0.len(), 2);
}

#[test]
fn slab_with_hole() {
    let sq = |c: f64, r: f64| vec![[c - r, c - r], [c + r, c - r], [c + r, c + r], [c - r, c + r]];
    let layers = slab_layers(&sq(0.0, 5.0), &[sq(1.0, 1.0)], 4.0, 0.25);
    let m = extrude_layers(&layers);
    close(m.volume(), (100.0 - 4.0) * 0.25);
    close(m.bounds().max[2], 4.0);
}

fn perimeter(p: &Profile) -> f64 {
    p.loops()
        .iter()
        .flat_map(|l| (0..l.len()).map(move |i| (l[i], l[(i + 1) % l.len()])))
        .map(|(a, b)| (b[0] - a[0]).hypot(b[1] - a[1]))
        .sum()
}

fn total(s: &Section) -> f64 {
    match s {
        Section::Lines(l) => l.iter().map(|[a, b]| (b[0] - a[0]).hypot(b[1] - a[1])).sum(),
        _ => panic!("線分ではない"),
    }
}

#[test]
fn analytic_sections() {
    let (doc, _, g) = factory2_with_geometry(None);
    // 柱を水平に切ると角形鋼管の外周と内周
    let col = by_name(&doc, "柱 X1-YA");
    let s = g.section(&doc, col, &Cut::Horizontal { z: 1.0 }).unwrap();
    let pc = Profile::parse("□-400×400×19").unwrap();
    close(total(&s), perimeter(&pc));
    // 梁を材軸に直交する鉛直面で切ると H の外形
    let beam = by_name(&doc, "大梁 YA 1-2");
    let x = doc.get::<Geometry>(beam).unwrap().transform.0[0][3];
    let s = g
        .section(
            &doc,
            beam,
            &Cut::Vertical {
                origin: [x + 5.0, 0.0],
                dir: [0.0, 1.0],
            },
        )
        .unwrap();
    let ph = Profile::parse("H-500×200").unwrap();
    close(total(&s), perimeter(&ph));
    if let Section::Lines(l) = &s {
        let zs: Vec<f64> = l.iter().flat_map(|[a, b]| [a[1], b[1]]).collect();
        close(zs.iter().cloned().fold(f64::INFINITY, f64::min), EAVE - 0.25);
        close(zs.iter().cloned().fold(f64::NEG_INFINITY, f64::max), EAVE + 0.25);
    }
    // 梁を材軸を含む水平面で切るとウェブの 2 本と端の 2 本
    let s = g.section(&doc, beam, &Cut::Horizontal { z: EAVE }).unwrap();
    close(total(&s), 2.0 * 10.0 + 2.0 * 0.010);
    // 外れたところは空
    assert_eq!(total(&g.section(&doc, beam, &Cut::Horizontal { z: 0.0 }).unwrap()), 0.0);
    // 壁は多角形
    let w = by_name(&doc, "外壁 南 3");
    match g.section(&doc, w, &Cut::Horizontal { z: 1.0 }).unwrap() {
        Section::Polygons(p) => close(area(&p), 4.0 * 0.1),
        s => panic!("{s:?}"),
    }
}

fn boxed(min: [f64; 3], max: [f64; 3]) -> Mesh {
    Mesh::cuboid(&Aabb { min, max })
}

#[test]
fn clash_depth() {
    let i = Affine::IDENTITY;
    // 設備(2 m 角)にダクトが 120 mm めり込む
    let eq = boxed([0.0, 0.0, 0.0], [2.0, 2.0, 2.0]);
    let duct = boxed([1.88, 0.5, 0.5], [5.0, 1.0, 1.0]);
    close(clash(&eq, &i, &duct, &i).unwrap(), 120.0);
    // 接しているだけ・離れているものは干渉しない
    assert_eq!(clash(&eq, &i, &boxed([2.0, 0.0, 0.0], [3.0, 1.0, 1.0]), &i), None);
    assert_eq!(clash(&eq, &i, &boxed([2.5, 0.0, 0.0], [3.0, 1.0, 1.0]), &i), None);
    // 中に丸ごと入っている
    assert!(clash(&eq, &i, &boxed([0.5, 0.5, 0.5], [1.0, 1.0, 1.0]), &i).is_some());

    // H 形鋼のフランジの間を通る細い棒は、凸包は重なるが干渉しない
    let h = tier_a::prism(&Profile::parse("H-500×200").unwrap(), 10.0);
    let rod = tier_a::prism(&Profile::Circle { d: 0.02 }, 1.0);
    let t = tier_a::frame([0.05, 0.0, 5.0], [0.05, 0.0, 6.0], 0.0);
    assert_eq!(clash(&h, &i, &rod, &t), None);
    // ウェブを貫くと干渉
    let t = tier_a::frame([-0.5, 0.0, 5.0], [0.5, 0.0, 5.0], 0.0);
    assert!(clash(&h, &i, &rod, &t).is_some());

    // factory2: 配管と梁は離れている、柱と梁は柱頭で重なる
    let (doc, _, g) = factory2_with_geometry(None);
    let pair = |a: &str, b: &str| {
        let (a, b) = (by_name(&doc, a), by_name(&doc, b));
        let (ga, gb) = (doc.get::<Geometry>(a).unwrap(), doc.get::<Geometry>(b).unwrap());
        clash(
            &mesh_of(&g, &doc, a),
            &ga.transform,
            &mesh_of(&g, &doc, b),
            &gb.transform,
        )
    };
    assert_eq!(pair("冷却水 200A", "大梁 YA 1-2"), None);
    assert!(pair("柱 X1-YA", "大梁 YA 1-2").is_some());
}

#[test]
fn bvh_query() {
    let (doc, _, _) = factory2_with_geometry(None);
    let bvh = Bvh::from_doc(&doc);
    assert_eq!(bvh.len(), 161);
    let items: Vec<(ElementId, Aabb)> = doc
        .query::<(&ElementId, &Geometry)>()
        .iter()
        .map(|(id, g)| (*id, g.bounds))
        .collect();
    let q = Aabb {
        min: [-10.0, -10.0, 0.0],
        max: [10.0, 10.0, 13.0],
    };
    let mut got = bvh.query(&q);
    got.sort();
    let mut want: Vec<_> = items
        .iter()
        .filter(|(_, b)| b.intersects(&q))
        .map(|(id, _)| *id)
        .collect();
    want.sort();
    assert!(!want.is_empty());
    assert_eq!(got, want);
    let mut want = Vec::new();
    for (i, (a, ba)) in items.iter().enumerate() {
        for (b, bb) in &items[i + 1..] {
            if ba.intersects(bb) {
                want.push((*a.min(b), *a.max(b)));
            }
        }
    }
    want.sort();
    assert_eq!(bvh.pairs(), want);
}

#[test]
fn meshes_go_into_mesh_cache() {
    let (doc, _, g) = factory2_with_geometry(None);
    let path = std::env::temp_dir().join(format!("daidalos-geom-{}.dai", std::process::id()));
    let mut doc = doc;
    let mut store = daidalos_store::Store::create(&path).unwrap();
    store.save(&mut doc).unwrap();
    let ids: Vec<_> = doc
        .query::<(&ElementId, &Geometry)>()
        .iter()
        .map(|(id, g)| (*id, g.mesh))
        .collect();
    for (id, key) in &ids {
        store
            .put_mesh(*id, 0, key.0 as i64, &g.library.get(*key).unwrap().encode())
            .unwrap();
    }
    drop(store);
    let store = daidalos_store::Store::open(&path).unwrap();
    for (id, key) in &ids {
        let (hash, bytes) = store.mesh(*id, 0).unwrap().unwrap();
        assert_eq!(hash, key.0 as i64);
        assert_eq!(Mesh::decode(&bytes).unwrap(), *g.library.get(*key).unwrap());
    }
    std::fs::remove_file(&path).unwrap();
    assert_eq!(Mesh::decode(&[1, 2, 3]), None);
}

#[test]
fn tier_a_frame_and_mesh() {
    let m = tier_a::prism(&Profile::parse("○-216.3×8.2").unwrap(), 2.0);
    assert!(m.volume() > 0.0);
    // 中実の矩形の体積は厳密
    close(tier_a::prism(&Profile::Rect { w: 0.3, h: 0.5 }, 4.0).volume(), 0.6);
    let h = Profile::parse("H-500×200").unwrap();
    close(
        tier_a::prism(&h, 1.0).volume(),
        0.2 * 0.016 * 2.0 + (0.5 - 0.032) * 0.010,
    );
    // 斜めのブレースも端が基準線の両端に来る
    let t = tier_a::frame([0.0, 0.0, 0.0], [3.0, 4.0, 12.0], 0.0);
    let end = t.point([0.0, 0.0, 13.0]);
    close(end[0], 3.0);
    close(end[1], 4.0);
    close(end[2], 12.0);
}

#[test]
fn 床版の上に載せた高欄は床版に削られない() {
    // 高欄の端が床版の厚みの中にあっても、高さが重ならない(積んである)壁は取り合わない
    let deck = Wall {
        start: [0.0, 0.0],
        end: [10.0, 0.0],
        base: 0.0,
        height: 0.25,
        thickness: 9.0,
    };
    let rail = Wall {
        start: [0.0, 4.0],
        end: [10.0, 4.0],
        base: 0.25,
        height: 1.1,
        thickness: 0.4,
    };
    let w = [(1, deck), (2, rail)];
    close(area(&wall_plan(2, &rail, &w)), 10.0 * 0.4);
    close(area(&wall_plan(1, &deck, &w)), 10.0 * 9.0);
}

#[test]
fn 高さの違う壁は重なっても削り合わない() {
    // 高さの違う壁は、端が相手の厚みの中でも T 字として削らない
    let wide = Wall {
        start: [0.0, 0.0],
        end: [10.0, 0.0],
        base: 0.0,
        height: 1.0,
        thickness: 9.0,
    };
    let thin = Wall {
        start: [0.0, 4.0],
        end: [10.0, 4.0],
        base: 0.0,
        height: 2.0,
        thickness: 0.4,
    };
    let w = [(1, wide), (2, thin)];
    close(area(&wall_plan(2, &thin, &w)), 10.0 * 0.4);
}
