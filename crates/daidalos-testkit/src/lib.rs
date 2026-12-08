//! サンプルモデル。断面・荷重などの component は M8/M9 のドメインプラグインができるまでの代役。

use bevy_ecs::component::Component;
use daidalos_core::components::{
    Category, Elevation, Family, GridLine, GridRef, Kind, Level, Name, Transform, TypeRef,
};
use daidalos_core::{ComponentInfo, Document, ElementId, Op, Source, bevy_ecs};
use daidalos_dag::{Dag, DagError};
use daidalos_geom::tier_b::{Opening, Wall};
use daidalos_geom::{Geom, Profile, Recipe, Spec, TierCSink};
use daidalos_units::Unit;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// 線材・壁の基準線(m)
#[derive(Component, Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Line {
    pub start: [f64; 3],
    pub end: [f64; 3],
}

/// 断面の呼び名(例: `H-500×200`)
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Section(pub String);

/// 外形寸法 [幅, 奥行, 高さ](m)
#[derive(Component, Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Size(pub [f64; 3]);

/// 長期の等分布荷重(N/m)
#[derive(Component, Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Load(pub f64);

#[derive(Component, Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Mass(pub f64);

/// 配管の呼び径(m)
#[derive(Component, Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Diameter(pub f64);

/// 系統名(型は core にある。表示フィルタが描画・図面の層から読むため)
pub use daidalos_core::components::System;

/// 配管・ダクトの始端・終端で、継手(曲がり)に取られる長さ(m)。基準線 `Line` はそのまま(系統のつながりと長さの集計は変わらない)で、
/// 表示・書き出しの形状だけが縮む
#[derive(Component, Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Trim(pub [f64; 2]);

/// 開口が付く壁
#[derive(Component, Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Host(pub ElementId);

/// 導出: 基準線の長さ(m)
#[derive(Component, Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Span(pub f64);

/// 導出: 長期の曲げの検定比
#[derive(Component, Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Ratio(pub f64);

/// 導出: 鋼材重量(kg)
#[derive(Component, Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Weight(pub f64);

pub const PLUGIN: &str = "testkit";

/// H 形鋼の表(モックと同じ): 呼び名、断面係数 Zx(cm³)、単位重量(kg/m)
pub const H_SECTIONS: [(&str, f64, f64); 7] = [
    ("H-200×100", 181.0, 21.3),
    ("H-250×125", 317.0, 29.6),
    ("H-300×150", 481.0, 36.7),
    ("H-350×175", 775.0, 49.6),
    ("H-400×200", 1190.0, 66.0),
    ("H-450×200", 1490.0, 76.0),
    ("H-500×200", 1910.0, 89.6),
];

/// 長期許容曲げ応力度(Pa)。235/1.5 N/mm²
const FB: f64 = 156.7e6;

pub fn h_section(name: &str) -> Option<(f64, f64)> {
    H_SECTIONS.iter().find(|s| s.0 == name).map(|s| (s.1 * 1e-6, s.2))
}

pub fn register(doc: &mut Document) {
    let c = |n: &str| ComponentInfo::new(n, PLUGIN);
    [
        doc.register::<Line>(
            c("Line")
                .unit(Unit::M)
                .coords(&[("start", daidalos_core::Coord::Xyz), ("end", daidalos_core::Coord::Xyz)]),
        ),
        doc.register::<Section>(c("Section")),
        doc.register::<Size>(c("Size").unit(Unit::M)),
        doc.register::<Load>(c("Load").unit(Unit::KN)),
        doc.register::<Mass>(c("Mass").unit(Unit::Ton)),
        doc.register::<Diameter>(c("Diameter").unit(Unit::Mm)),
        doc.register::<System>(c("System")),
        doc.register::<Trim>(c("Trim").unit(Unit::M)),
        doc.register::<Host>(c("Host")),
        doc.register::<Span>(c("Span").unit(Unit::M)),
        doc.register::<Ratio>(c("Ratio")),
        doc.register::<Weight>(c("Weight").unit(Unit::Kg)),
    ]
    .into_iter()
    .collect::<daidalos_core::Result<()>>()
    .expect("testkit の component は重複しない");
}

/// 梁の導出: Span ← Line、Ratio ← (Section, TypeRef, Span, Load)、Weight ← (Section, TypeRef, Span)
pub fn rules(dag: &mut Dag, doc: &Document) -> Result<(), DagError> {
    dag.derive(doc, "span", PLUGIN, &["Line"], |d, id| {
        let l = d.get::<Line>(id)?;
        Some(Span(
            (0..3).map(|k| (l.end[k] - l.start[k]).powi(2)).sum::<f64>().sqrt(),
        ))
    })?;
    let section = |d: &Document, id| h_section(&d.get_inherited::<Section>(id)?.0);
    dag.derive(
        doc,
        "ratio",
        PLUGIN,
        &["Section", "TypeRef", "Span", "Load"],
        move |d, id| {
            let (z, _) = section(d, id)?;
            let (l, w) = (d.get::<Span>(id)?.0, d.get::<Load>(id)?.0);
            Some(Ratio(w * l * l / 8.0 / z / FB))
        },
    )?;
    dag.derive(doc, "weight", PLUGIN, &["Section", "TypeRef", "Span"], move |d, id| {
        Some(Weight(section(d, id)?.1 * d.get::<Span>(id)?.0))
    })
}

/// モックの乱数(Park–Miller)。`seed = seed * 16807 % (2³¹ − 1)`
pub struct Lcg(pub u64);

impl Lcg {
    pub fn next_f64(&mut self) -> f64 {
        self.0 = self.0 * 16807 % 2147483647;
        self.0 as f64 / 2147483647.0
    }
}

pub const NX: usize = 8;
pub const NY: usize = 4;
pub const SPAN: f64 = 10.0;
/// 軒高(m)
pub const EAVE: f64 = 12.0;

/// 第2工場: 通り芯 X1〜X9 / YA〜YE、柱 45 本、大梁 76 本、外壁 24 枚、シャッター 2 基、設備 14 台、配管 2 本
// 通り芯番号 i, j で座標と通り芯要素の両方を引くので添字ループのほうが読みやすい
#[allow(clippy::needless_range_loop)]
pub fn factory2() -> Document {
    let mut doc = Document::new();
    register(&mut doc);
    let mut tx = doc.begin("factory2 を生成");
    let (x0, y0) = (-(NX as f64) * SPAN / 2.0, -(NY as f64) * SPAN / 2.0);
    let gx = |i: usize| x0 + i as f64 * SPAN;
    let gy = |j: usize| y0 + j as f64 * SPAN;
    let yl = |j: usize| char::from(b'A' + j as u8);

    let el = |tx: &mut daidalos_core::Tx, kind: Kind, name: String, cat: &str| {
        let id = tx.spawn();
        tx.set(id, kind).unwrap();
        tx.set(id, Name(name)).unwrap();
        tx.set(id, Category(cat.into())).unwrap();
        id
    };

    let fl = el(&mut tx, Kind::Level, "1FL".into(), "レベル");
    tx.set(fl, Elevation(0.0)).unwrap();
    let rfl = el(&mut tx, Kind::Level, "RFL".into(), "レベル");
    tx.set(rfl, Elevation(EAVE)).unwrap();

    let gxs: Vec<ElementId> = (0..=NX)
        .map(|i| {
            let id = el(&mut tx, Kind::Grid, format!("X{}", i + 1), "通り芯");
            tx.set(
                id,
                GridLine {
                    start: [gx(i), y0 - 5.0],
                    end: [gx(i), -y0 + 5.0],
                },
            )
            .unwrap();
            id
        })
        .collect();
    let gys: Vec<ElementId> = (0..=NY)
        .map(|j| {
            let id = el(&mut tx, Kind::Grid, format!("Y{}", yl(j)), "通り芯");
            tx.set(
                id,
                GridLine {
                    start: [x0 - 5.0, gy(j)],
                    end: [-x0 + 5.0, gy(j)],
                },
            )
            .unwrap();
            id
        })
        .collect();

    let col_t = el(&mut tx, Kind::Type, "□-400×400×19".into(), "タイプ");
    tx.set(col_t, Family("角形鋼管".into())).unwrap();
    tx.set(col_t, Section("□-400×400×19".into())).unwrap();
    let beam_t = el(&mut tx, Kind::Type, "H-500×200".into(), "タイプ");
    tx.set(beam_t, Family("H形鋼".into())).unwrap();
    tx.set(beam_t, Section("H-500×200".into())).unwrap();

    for i in 0..=NX {
        for j in 0..=NY {
            let id = el(&mut tx, Kind::Column, format!("柱 X{}-Y{}", i + 1, yl(j)), "構造柱");
            tx.set(
                id,
                Transform {
                    translation: [gx(i), gy(j), 0.0],
                    rotation_z: 0.0,
                },
            )
            .unwrap();
            tx.set(id, GridRef(vec![gxs[i], gys[j]])).unwrap();
            tx.set(id, Level(fl)).unwrap();
            tx.set(id, TypeRef(col_t)).unwrap();
            // 柱の軸。形状(段 A)の押し出し範囲
            tx.set(
                id,
                Line {
                    start: [gx(i), gy(j), 0.0],
                    end: [gx(i), gy(j), EAVE],
                },
            )
            .unwrap();
        }
    }

    let beam = |tx: &mut daidalos_core::Tx,
                name: String,
                a: [f64; 2],
                b: [f64; 2],
                grid: ElementId,
                edge: bool,
                crane: bool| {
        let id = el(tx, Kind::Beam, name, "構造フレーム");
        tx.set(
            id,
            Line {
                start: [a[0], a[1], EAVE],
                end: [b[0], b[1], EAVE],
            },
        )
        .unwrap();
        tx.set(id, GridRef(vec![grid])).unwrap();
        tx.set(id, Level(rfl)).unwrap();
        tx.set(id, TypeRef(beam_t)).unwrap();
        // 屋根 1.0 kN/m² × 負担幅、クレーン走行梁は +6 kN/m
        let trib = if edge { SPAN / 2.0 } else { SPAN };
        tx.set(id, Load((1.0 * trib + if crane { 6.0 } else { 0.0 }) * 1e3))
            .unwrap();
    };
    for j in 0..=NY {
        for i in 0..NX {
            let name = format!("大梁 Y{} {}-{}", yl(j), i + 1, i + 2);
            beam(
                &mut tx,
                name,
                [gx(i), gy(j)],
                [gx(i + 1), gy(j)],
                gys[j],
                j == 0 || j == NY,
                i >= 4 && j > 0 && j < NY,
            );
        }
    }
    for i in 0..=NX {
        for j in 0..NY {
            let name = format!("大梁 X{} {}-{}", i + 1, yl(j), yl(j + 1));
            beam(
                &mut tx,
                name,
                [gx(i), gy(j)],
                [gx(i), gy(j + 1)],
                gxs[i],
                i == 0 || i == NX,
                false,
            );
        }
    }

    let wall = |tx: &mut daidalos_core::Tx, name: String, a: [f64; 2], b: [f64; 2]| {
        let id = el(tx, Kind::Wall, name, "外壁");
        tx.set(
            id,
            Line {
                start: [a[0], a[1], 0.0],
                end: [b[0], b[1], 0.0],
            },
        )
        .unwrap();
        tx.set(id, Size([SPAN, 0.1, EAVE])).unwrap();
        tx.set(id, Level(fl)).unwrap();
        id
    };
    for i in 0..NX {
        for j in [0, NY] {
            let side = if j == 0 { "南" } else { "北" };
            let w = wall(
                &mut tx,
                format!("外壁 {side} {}", i + 1),
                [gx(i), gy(j)],
                [gx(i + 1), gy(j)],
            );
            if j == 0 && (i == 2 || i == 5) {
                let s = el(
                    &mut tx,
                    Kind::Opening,
                    format!("シャッター {}", if i == 2 { 1 } else { 2 }),
                    "ドア",
                );
                tx.set(s, Host(w)).unwrap();
                tx.set(s, Size([6.0, 0.1, 5.0])).unwrap();
                tx.set(
                    s,
                    Transform {
                        translation: [gx(i) + SPAN / 2.0, gy(j), 0.0],
                        rotation_z: 0.0,
                    },
                )
                .unwrap();
            }
        }
    }
    for j in 0..NY {
        for i in [0, NX] {
            let side = if i == 0 { "西" } else { "東" };
            wall(
                &mut tx,
                format!("外壁 {side} {}", j + 1),
                [gx(i), gy(j)],
                [gx(i), gy(j + 1)],
            );
        }
    }

    const EQ: [&str; 6] = [
        "NC旋盤",
        "マシニングセンタ",
        "プレス 200t",
        "射出成形機",
        "洗浄機",
        "検査ステーション",
    ];
    let mut rnd = Lcg(11);
    for r in 0..2 {
        for k in 0..7 {
            let (w, d) = (3.0 + rnd.next_f64() * 3.0, 2.5 + rnd.next_f64() * 2.5);
            let t = w * d * (1.5 + rnd.next_f64() * 2.0);
            let id = el(
                &mut tx,
                Kind::Equipment,
                format!("{} #{}", EQ[(r * 2 + k) % 6], r * 7 + k + 1),
                "生産設備",
            );
            let pos = [x0 + 6.0 + k as f64 * 10.5, -9.0 + r as f64 * 15.0, 0.0];
            tx.set(
                id,
                Transform {
                    translation: pos,
                    rotation_z: 0.0,
                },
            )
            .unwrap();
            tx.set(id, Size([w, d, 2.5])).unwrap();
            tx.set(id, Mass((t * 10.0).round() / 10.0 * 1e3)).unwrap();
            tx.set(id, Level(fl)).unwrap();
        }
    }

    for (name, sys, y, dia, z) in [
        ("冷却水 200A", "冷却水", 3.0, 0.2, 8.0),
        ("圧縮空気 80A", "圧縮空気", 4.2, 0.08, 7.7),
    ] {
        let id = el(&mut tx, Kind::Pipe, name.into(), "配管");
        tx.set(
            id,
            Line {
                start: [x0 + 2.0, y0 + y, z],
                end: [-x0 - 2.0, y0 + y, z],
            },
        )
        .unwrap();
        tx.set(id, Diameter(dia)).unwrap();
        tx.set(id, System(sys.into())).unwrap();
    }

    tx.commit(Op::new("testkit.factory2", Source::Api));
    doc
}

/// ベンチ用: 梁を `n` 本並べたモデル(1 本あたり component 7 個)
pub fn synthetic_beams(n: usize) -> Document {
    let mut doc = Document::new();
    register(&mut doc);
    let mut tx = doc.begin("梁を生成");
    for i in 0..n {
        let id = tx.spawn();
        let (x, y) = ((i % 1000) as f64 * SPAN, (i / 1000) as f64 * SPAN);
        tx.set(id, Kind::Beam).unwrap();
        tx.set(id, Name(format!("梁 {i}"))).unwrap();
        tx.set(id, Category("構造フレーム".into())).unwrap();
        tx.set(
            id,
            Line {
                start: [x, y, EAVE],
                end: [x + SPAN, y, EAVE],
            },
        )
        .unwrap();
        tx.set(id, Section(H_SECTIONS[i % H_SECTIONS.len()].0.into())).unwrap();
        tx.set(id, Load(10e3)).unwrap();
        tx.set(id, Transform::default()).unwrap();
    }
    tx.commit(Op::new("testkit.synthetic", Source::Api));
    doc
}

/// 描画ベンチ用のダミー工場: 6 m 格子 × 4 層に柱・X 梁・Y 梁・設備を並べ、ちょうど `n` 要素にする
pub fn dummy_factory(n: usize) -> Document {
    const BAY: f64 = 6.0;
    const STORY: f64 = 4.0;
    const LEVELS: usize = 4;
    let mut doc = Document::new();
    register(&mut doc);
    let mut tx = doc.begin("ダミー工場を生成");
    let cells = n.div_ceil(4 * LEVELS);
    let g = (cells as f64).sqrt().ceil() as usize;
    let o = -(g as f64) * BAY / 2.0;
    let mut k = 0;
    'outer: for lv in 0..LEVELS {
        let z = lv as f64 * STORY;
        for c in 0..g * g {
            let (x, y) = (o + (c % g) as f64 * BAY, o + (c / g) as f64 * BAY);
            for part in 0..4 {
                if k == n {
                    break 'outer;
                }
                k += 1;
                let id = tx.spawn();
                let (kind, cat, line, sec) = match part {
                    0 => (Kind::Column, "構造柱", ([x, y, z], [x, y, z + STORY]), "□-300×300×12"),
                    1 => (
                        Kind::Beam,
                        "構造フレーム",
                        ([x, y, z + STORY], [x + BAY, y, z + STORY]),
                        "H-300×150",
                    ),
                    2 => (
                        Kind::Beam,
                        "構造フレーム",
                        ([x, y, z + STORY], [x, y + BAY, z + STORY]),
                        "H-300×150",
                    ),
                    _ => (Kind::Equipment, "生産設備", ([x + 3.0, y + 3.0, z], [0.0; 3]), ""),
                };
                tx.set(id, kind).unwrap();
                tx.set(id, Name(format!("{cat} {k}"))).unwrap();
                tx.set(id, Category(cat.into())).unwrap();
                if kind == Kind::Equipment {
                    tx.set(
                        id,
                        Transform {
                            translation: line.0,
                            rotation_z: 0.0,
                        },
                    )
                    .unwrap();
                    tx.set(id, Size([2.0 + (k % 3) as f64 * 0.5, 1.5, 1.2 + (k % 4) as f64 * 0.4]))
                        .unwrap();
                } else {
                    tx.set(
                        id,
                        Line {
                            start: line.0,
                            end: line.1,
                        },
                    )
                    .unwrap();
                    tx.set(id, Section(sec.into())).unwrap();
                }
            }
        }
    }
    tx.commit(Op::new("testkit.dummy_factory", Source::Api));
    doc
}

/// 形状つきの [`dummy_factory`]
pub fn dummy_factory_with_geometry(n: usize) -> (Document, Dag, Geom) {
    let mut doc = dummy_factory(n);
    let mut dag = Dag::new();
    let g = geometry(&mut dag, &mut doc, None);
    dag.recompute(&mut doc);
    g.finish(&mut doc);
    (doc, dag, g)
}

/// 形状の作り方(`daidalos-geom` に渡す)。読む component は [`GEOM_INPUTS`]
pub fn spec(doc: &Document, id: ElementId) -> Option<Spec> {
    let line = || doc.get::<Line>(id);
    let size = || doc.get::<Size>(id).map(|s| s.0);
    let roll = doc.get::<Transform>(id).map_or(0.0, |t| t.rotation_z);
    let prism = |profile, l: &Line| {
        // 継手に取られる分だけ両端を縮める(配管・ダクトだけ)
        let t = doc.get::<Trim>(id).map_or([0.0; 2], |t| t.0);
        let d: Vec<f64> = (0..3).map(|k| l.end[k] - l.start[k]).collect();
        let len = d.iter().map(|x| x * x).sum::<f64>().sqrt().max(1e-12);
        let at = |s: f64| -> [f64; 3] { std::array::from_fn(|k| l.start[k] + d[k] / len * s) };
        // 退化(長さ 0)を避け、両端の縮め代の合計は区間の 80% まで
        let (s0, s1) = (t[0].min(len * 0.4), (len - t[1]).max(len * 0.6));
        Spec::Prism {
            profile,
            start: at(s0),
            end: at(s1),
            roll,
        }
    };
    match doc.get::<Kind>(id)? {
        Kind::Column | Kind::Beam | Kind::Brace => {
            Some(prism(Profile::parse(&doc.get_inherited::<Section>(id)?.0)?, line()?))
        }
        Kind::Pipe => Some(prism(
            Profile::Circle {
                d: doc.get::<Diameter>(id)?.0,
            },
            line()?,
        )),
        Kind::Duct => {
            let p = match (doc.get::<Diameter>(id), size()) {
                (Some(d), _) => Profile::Circle { d: d.0 },
                (None, Some(s)) => Profile::Rect { w: s[0], h: s[2] },
                _ => return None,
            };
            Some(prism(p, line()?))
        }
        Kind::Equipment => {
            let (t, s) = (doc.get::<Transform>(id)?, size()?);
            let p = t.translation;
            Some(Spec::Prism {
                profile: Profile::Rect { w: s[0], h: s[1] },
                start: p,
                end: [p[0], p[1], p[2] + s[2]],
                roll,
            })
        }
        Kind::Wall => {
            let (l, s) = (line()?, size()?);
            Some(Spec::Wall(Wall {
                start: [l.start[0], l.start[1]],
                end: [l.end[0], l.end[1]],
                base: l.start[2],
                height: s[2],
                thickness: s[1],
            }))
        }
        Kind::Opening => {
            let (t, s) = (doc.get::<Transform>(id)?, size()?);
            Some(Spec::Opening {
                host: doc.get::<Host>(id)?.0,
                opening: Opening {
                    at: [t.translation[0], t.translation[1]],
                    width: s[0],
                    bottom: t.translation[2],
                    height: s[2],
                },
            })
        }
        _ => None,
    }
}

/// [`spec`] が読む component
pub const GEOM_INPUTS: [&str; 9] = [
    "Trim",
    "Kind",
    "Line",
    "Section",
    "TypeRef",
    "Size",
    "Diameter",
    "Transform",
    "Host",
];

/// 形状の導出を登録する。段 C の受け口は `daidalos-kernel` の `Queue::sink` を渡す
pub fn geometry(dag: &mut Dag, doc: &mut Document, tier_c: Option<Arc<TierCSink>>) -> Geom {
    if doc.component_info("Geometry").is_none() {
        daidalos_geom::register(doc);
    }
    let g = Geom::new(Arc::new(spec), tier_c);
    g.rule(dag, doc, &GEOM_INPUTS).expect("形状の導出は循環しない");
    g
}

/// 段 C の代表ケースのブラケット(m): 底板 100×60×8、立板 100×8×60、底板の穴 φ10 × 2、三角のリブ 32×32×6
pub fn bracket() -> Recipe {
    let b = |min, max| Box::new(Recipe::Box { min, max });
    let hole = |x: f64| {
        Box::new(Recipe::Cylinder {
            base: [x, 0.035, -0.001],
            axis: [0.0, 0.0, 1.0],
            radius: 0.005,
            height: 0.010,
        })
    };
    let plates = Recipe::Union(
        b([0.0, 0.0, 0.0], [0.1, 0.06, 0.008]),
        b([0.0, 0.0, 0.0], [0.1, 0.008, 0.06]),
    );
    let rib = Recipe::Extrude {
        origin: [0.047, 0.0, 0.0],
        x: [0.0, 1.0, 0.0],
        y: [0.0, 0.0, 1.0],
        outline: vec![[0.008, 0.008], [0.04, 0.008], [0.008, 0.04]],
        depth: 0.006,
    };
    let holed = Recipe::Cut(Box::new(Recipe::Cut(Box::new(plates), hole(0.025))), hole(0.075));
    Recipe::Union(Box::new(holed), Box::new(rib))
}

/// 導出と形状つきの factory2。一度全部計算した状態で返す
pub fn factory2_with_geometry(tier_c: Option<Arc<TierCSink>>) -> (Document, Dag, Geom) {
    let mut doc = factory2();
    let mut dag = Dag::new();
    rules(&mut dag, &doc).expect("サンプルの導出は循環しない");
    let g = geometry(&mut dag, &mut doc, tier_c);
    dag.recompute(&mut doc);
    g.finish(&mut doc);
    (doc, dag, g)
}

/// 導出つきの factory2。導出は一度全部計算した状態で返す
pub fn factory2_with_rules() -> (Document, Dag) {
    let mut doc = factory2();
    let mut dag = Dag::new();
    rules(&mut dag, &doc).expect("サンプルの導出は循環しない");
    dag.recompute(&mut doc);
    (doc, dag)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn count(doc: &Document, kind: Kind) -> usize {
        doc.query::<&Kind>().iter().filter(|k| **k == kind).count()
    }

    #[test]
    fn factory2_matches_mock() {
        let (doc, _) = factory2_with_rules();
        assert_eq!(count(&doc, Kind::Grid), 14);
        assert_eq!(count(&doc, Kind::Column), 45);
        assert_eq!(count(&doc, Kind::Beam), 76);
        assert_eq!(count(&doc, Kind::Wall), 24);
        assert_eq!(count(&doc, Kind::Opening), 2);
        assert_eq!(count(&doc, Kind::Equipment), 14);
        assert_eq!(count(&doc, Kind::Pipe), 2);

        let col = doc
            .query::<(&ElementId, &Kind)>()
            .iter()
            .find(|(_, k)| **k == Kind::Column)
            .unwrap()
            .0;
        assert_eq!(doc.get_inherited::<Section>(*col).unwrap().0, "□-400×400×19");

        // 内側の梁: w = 10 kN/m、M = 125 kN·m、σ = 125e3 / 1910e-6 = 65.4 MPa → 0.418
        let r = doc
            .query::<(&Name, &Ratio)>()
            .iter()
            .find(|(n, _)| n.0 == "大梁 X2 A-B")
            .unwrap()
            .1
            .0;
        assert!((r - 125e3 / 1910e-6 / FB).abs() < 1e-9);
    }

    #[test]
    fn dummy_factory_has_n() {
        let (doc, _, _) = dummy_factory_with_geometry(1000);
        assert_eq!(doc.query::<&daidalos_geom::Geometry>().iter().count(), 1000);
    }

    #[test]
    fn seed_is_reproducible() {
        let a: Vec<_> = factory2()
            .query::<(&Name, &Mass)>()
            .iter()
            .map(|(n, m)| (n.0.clone(), m.0))
            .collect();
        let b: Vec<_> = factory2()
            .query::<(&Name, &Mass)>()
            .iter()
            .map(|(n, m)| (n.0.clone(), m.0))
            .collect();
        assert_eq!(a, b);
        // モックと同じ数列(seed = 11)の最初の値
        assert_eq!(Lcg(11).next_f64(), 184877.0 / 2147483647.0);
    }
}
