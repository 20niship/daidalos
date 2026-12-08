//! 大規模の合成工場(性能ベンチ用)。`large_factory(n, rooms, floors, seed)` は同じ引数なら同じ文書を返す。
//! 室の格子 × 階ごとに柱・梁・壁・スラブ・設備と、端点がつながった配管・ダクトの経路(直交と 45°)を置き、
//! 継手とトリムは `daidalos_mep::fitting` の計画(エルボ・径違い・ティー)と同じ式で作る。
//! 階層の都合: mep が testkit に依存するので、このジェネレータは testkit ではなくビューアに置く。

use daidalos_arch::SlabDef;
use daidalos_core::components::{Category, Elevation, Kind, Level, Name, Transform};
use daidalos_core::{Document, ElementId, Op, Source};
use daidalos_mep::Fitting;
use daidalos_testkit::{Diameter, Line, Section, Size, System, Trim};

type V3 = [f64; 3];

/// 配管の呼び径(mm)
pub const DIAMETERS: [f64; 18] = [
    15.0, 20.0, 25.0, 32.0, 40.0, 50.0, 65.0, 80.0, 100.0, 125.0, 150.0, 200.0, 250.0, 300.0, 350.0, 400.0, 500.0,
    600.0,
];
/// 配管の系統とカテゴリ
pub const PIPE_SYSTEMS: [(&str, &str); 6] = [
    ("給水", "給水配管"),
    ("排水", "排水配管"),
    ("蒸気", "蒸気配管"),
    ("圧縮空気", "圧縮空気配管"),
    ("冷却水", "冷却水配管"),
    ("N2", "N2配管"),
];
/// ダクトの系統とカテゴリ
pub const DUCT_SYSTEMS: [(&str, &str); 2] = [("排気", "排気ダクト"), ("給気", "給気ダクト")];

const PITCH: f64 = 16.0;
const ROOM: f64 = 14.0;
const STORY: f64 = 5.0;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn f(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
    fn range(&mut self, a: f64, b: f64) -> f64 {
        a + (b - a) * self.f()
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

#[derive(Clone)]
struct Seg {
    a: V3,
    b: V3,
    w: f64,
    h: f64,
    round: bool,
    duct: bool,
    sys: usize,
    trim: [f64; 2],
}

impl Seg {
    fn len(&self) -> f64 {
        dist(self.a, self.b)
    }
    fn size(&self) -> f64 {
        if self.round { self.w } else { self.w.max(self.h) }
    }
}

fn dist(a: V3, b: V3) -> f64 {
    (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f64>().sqrt()
}
fn dir(from: V3, to: V3) -> V3 {
    let l = dist(from, to).max(1e-12);
    std::array::from_fn(|k| (to[k] - from[k]) / l)
}
fn dotp(a: V3, b: V3) -> f64 {
    (0..3).map(|k| a[k] * b[k]).sum()
}
fn along(p: V3, d: V3, s: f64) -> V3 {
    std::array::from_fn(|k| p[k] + d[k] * s)
}
fn mm(p: V3) -> V3 {
    p.map(|v| (v * 1e3).round() / 1e3)
}

fn dirs() -> Vec<V3> {
    let h = std::f64::consts::FRAC_1_SQRT_2;
    let mut v = vec![
        [1., 0., 0.],
        [-1., 0., 0.],
        [0., 1., 0.],
        [0., -1., 0.],
        [0., 0., 1.],
        [0., 0., -1.],
    ];
    for (a, b) in [(h, h), (h, -h), (-h, h), (-h, -h)] {
        v.push([a, b, 0.0]); // 水平の 45°
        v.push([a, 0.0, b]); // 立ち面の 45°
        v.push([0.0, a, b]);
    }
    v
}

/// 箱の中で `p` から `d` へ進める最大の長さ
fn room_t(p: V3, d: V3, lo: V3, hi: V3) -> f64 {
    (0..3)
        .filter(|&k| d[k].abs() > 1e-9)
        .map(|k| {
            if d[k] > 0.0 {
                (hi[k] - p[k]) / d[k]
            } else {
                (lo[k] - p[k]) / d[k]
            }
        })
        .fold(f64::INFINITY, f64::min)
}

/// 継手の計画の 1 結び目(`daidalos_mep::fitting::plan` の 2 本・3 本の場合と同じ式)。縮め代は `trim` に足す
fn elbow_or_reducer(segs: &mut [Seg], i: usize, node: V3) -> Option<(Fitting, f64)> {
    let (s0, s1) = (&segs[i], &segs[i + 1]);
    let (d0, d1) = (dir(node, s0.a), dir(node, s1.b));
    let th = (-dotp(d0, d1)).clamp(-1.0, 1.0).acos();
    let mk = |k: &str, a: V3, c: V3| Fitting {
        kind: k.into(),
        a,
        b: node,
        c,
        round: s0.round,
        w: s0.w,
        h: s0.h,
        w2: s1.w,
        h2: s1.h,
    };
    let (f, t, ang) = if (5f64.to_radians()..=175f64.to_radians()).contains(&th) {
        let t = (1.5 * s0.size() * (th / 2.0).tan())
            .min(s0.len() / 2.0)
            .min(s1.len() / 2.0);
        (mk("elbow", along(node, d0, t), along(node, d1, t)), t, th.to_degrees())
    } else if th < 5f64.to_radians() && ((s0.w - s1.w).abs() > 1e-4 || (s0.h - s1.h).abs() > 1e-4) {
        let l = s0.size().max(s1.size()).min(s0.len() / 2.0).min(s1.len() / 2.0);
        (mk("reducer", along(node, d0, l), along(node, d1, l)), l, 0.0)
    } else {
        return None;
    };
    segs[i].trim[1] = t;
    segs[i + 1].trim[0] = t;
    Some((f, ang))
}

fn tee(segs: &[Seg], i: usize, node: V3) -> Fitting {
    let (s0, s1) = (&segs[i], &segs[i + 1]);
    let l = (0.6 * s0.size()).max(0.12).min(s0.len() / 2.0).min(s1.len() / 2.0);
    Fitting {
        kind: "tee".into(),
        a: along(node, dir(node, s0.a), l / 2.0),
        b: node,
        c: along(node, dir(node, s1.b), l / 2.0),
        round: s0.round,
        w: s0.w * 1.1,
        h: s0.h * 1.1,
        w2: s0.w * 1.1,
        h2: s0.h * 1.1,
    }
}

/// 1 本の経路(つながった区間、継手、分岐の枝)を作る。`lo`・`hi` は経路を収める箱
fn route(r: &mut Rng, dirs: &[V3], lo: V3, hi: V3, fittings: &mut Vec<(Fitting, usize, bool)>) -> Vec<Seg> {
    let duct = r.f() < 0.25;
    let (sys, round) = if duct {
        (r.below(DUCT_SYSTEMS.len()), r.f() < 0.5)
    } else {
        (r.below(PIPE_SYSTEMS.len()), true)
    };
    let pick = |r: &mut Rng, round: bool| -> (f64, f64) {
        if round {
            let n = if duct { 12 } else { DIAMETERS.len() }; // ダクトは φ600 まで
            let d = DIAMETERS[((r.f() * r.f() * n as f64) as usize).min(n - 1)] / 1e3;
            (if duct { d.max(0.15) } else { d }, 0.0)
        } else {
            let w = [0.2, 0.3, 0.4, 0.6, 0.8][r.below(5)];
            (w, [0.15, 0.2, 0.3, 0.4][r.below(4)])
        }
    };
    let (mut w, mut h) = pick(r, round);
    if round {
        h = w;
    }
    let mut p = mm([r.range(lo[0], hi[0]), r.range(lo[1], hi[1]), r.range(lo[2], hi[2])]);
    let mut d = dirs[r.below(dirs.len())];
    let target = 2 + r.below(6);
    let mut segs: Vec<Seg> = Vec::new();
    let mut stubs: Vec<(usize, Seg)> = Vec::new();
    let mut tee_at: Vec<usize> = Vec::new();
    'run: while segs.len() < target {
        // 向きを選ぶ(最初の区間以外は、変えるか、まっすぐ続ける)
        let mut ok = None;
        for _ in 0..12 {
            let straight = !segs.is_empty() && r.f() < 0.15;
            let nd = if straight { d } else { dirs[r.below(dirs.len())] };
            if !segs.is_empty() && !straight && dotp(nd, d).abs() > 0.99 {
                continue;
            }
            let tmax = room_t(p, nd, lo, hi);
            if tmax < 0.3 {
                continue;
            }
            let sz = if round { w } else { w.max(h) };
            let l = (0.3 * (12.0f64 / 0.3).powf(r.f())).max(4.0 * sz).min(tmax);
            ok = Some((nd, l, straight));
            break;
        }
        let Some((nd, l, straight)) = ok else { break 'run };
        let (mut w2, mut h2) = (w, h);
        let mut stub = false;
        if straight {
            if r.f() < 0.5 {
                (w2, h2) = pick(r, round);
                if round {
                    h2 = w2;
                }
            } else {
                stub = true;
            }
        }
        let q = mm(along(p, nd, l));
        if dist(p, q) < 0.2 {
            break;
        }
        if stub {
            tee_at.push(segs.len() - 1);
        }
        segs.push(Seg {
            a: p,
            b: q,
            w: w2,
            h: h2,
            round,
            duct,
            sys,
            trim: [0.0; 2],
        });
        (w, h) = (w2, h2);
        p = q;
        d = nd;
    }
    // 継手(結び目ごと)
    for i in 0..segs.len().saturating_sub(1) {
        let node = segs[i].b;
        if let Some((f, _)) = elbow_or_reducer(&mut segs, i, node) {
            fittings.push((f, sys, duct));
        }
    }
    // 分岐の枝: 同じ寸法のまっすぐな結び目に、直交する枝を付ける
    for &i in &tee_at {
        let node = segs[i].b;
        let m = &segs[i];
        let m1 = &segs[i + 1];
        if (m.w - m1.w).abs() > 1e-4 || (m.h - m1.h).abs() > 1e-4 {
            continue;
        }
        let dm = dir(m.a, m.b);
        let Some(bd) = (0..8)
            .map(|_| dirs[r.below(dirs.len())])
            .find(|c| dotp(*c, dm).abs() < 0.05)
        else {
            continue;
        };
        let tmax = room_t(node, bd, lo, hi);
        if tmax < 0.3 {
            continue;
        }
        let e = mm(along(node, bd, (0.3 + r.f() * 1.7).min(tmax)));
        let (bw, bh) = if m.round {
            let x = m.w.min(DIAMETERS[r.below(DIAMETERS.len())] / 1e3);
            (x, x)
        } else {
            (m.w, m.h)
        };
        stubs.push((
            i,
            Seg {
                a: node,
                b: e,
                w: bw,
                h: bh,
                round: m.round,
                duct,
                sys,
                trim: [0.0; 2],
            },
        ));
        fittings.push((tee(&segs, i, node), sys, duct));
    }
    segs.extend(stubs.into_iter().map(|(_, s)| s));
    // 継手が区間を食い尽くす経路(長さ 0 の形状になる)は捨てる
    if segs.iter().any(|s| s.trim[0] + s.trim[1] > s.len() - 0.02) {
        fittings.clear();
        segs.clear();
    }
    segs
}

/// 合成工場。要素数はおよそ `n`(室 × 階ごとに予算を等分し、配管の経路を置き続ける)
pub fn large_factory(n: usize, rooms: usize, floors: usize, seed: u64) -> Document {
    large_factory_with(n, rooms, floors, seed, true)
}

/// `fittings=false` なら継手とトリムを作らない(`mep.fittings` コマンドとの突き合わせ用)
pub fn large_factory_with(n: usize, rooms: usize, floors: usize, seed: u64, fittings: bool) -> Document {
    let mut doc = Document::new();
    crate::domains::register_all(&mut doc);
    let mut r = Rng(seed ^ 0xDA1D_A105);
    let dirs = dirs();
    let mut tx = doc.begin("大規模工場を生成");
    let mut made = 0usize;
    let mut level_ids: Vec<ElementId> = Vec::new();
    for f in 0..floors {
        let id = tx.spawn();
        tx.set(id, Kind::Level).unwrap();
        tx.set(id, Name(format!("{}F", f + 1))).unwrap();
        tx.set(id, Category("レベル".into())).unwrap();
        tx.set(id, Elevation(f as f64 * STORY)).unwrap();
        level_ids.push(id);
        made += 1;
    }
    let g = (rooms as f64).sqrt().ceil() as usize;
    let cells = rooms * floors;
    let mut cell = 0usize;
    let mut serial = 0usize;
    for (f, &lv) in level_ids.iter().enumerate() {
        let z0 = f as f64 * STORY;
        for room in 0..rooms {
            let (ox, oy) = ((room % g) as f64 * PITCH, (room / g) as f64 * PITCH);
            cell += 1;
            let target = n * cell / cells; // ここまでに作る総数
            let mut el = |tx: &mut daidalos_core::Tx, kind: Kind, cat: &str| {
                serial += 1;
                let id = tx.spawn();
                tx.set(id, kind).unwrap();
                tx.set(id, Name(format!("{cat} {serial}"))).unwrap();
                tx.set(id, Category(cat.into())).unwrap();
                tx.set(id, Level(lv)).unwrap();
                id
            };
            let corners = [[ox, oy], [ox + ROOM, oy], [ox + ROOM, oy + ROOM], [ox, oy + ROOM]];
            for c in corners {
                let id = el(&mut tx, Kind::Column, "構造柱");
                tx.set(
                    id,
                    Line {
                        start: [c[0], c[1], z0],
                        end: [c[0], c[1], z0 + STORY],
                    },
                )
                .unwrap();
                tx.set(id, Section("□-300×300×12".into())).unwrap();
                made += 1;
            }
            for k in 0..4 {
                let (a, b) = (corners[k], corners[(k + 1) % 4]);
                let id = el(&mut tx, Kind::Beam, "構造フレーム");
                tx.set(
                    id,
                    Line {
                        start: [a[0], a[1], z0 + STORY],
                        end: [b[0], b[1], z0 + STORY],
                    },
                )
                .unwrap();
                tx.set(id, Section("H-300×150".into())).unwrap();
                let id = el(&mut tx, Kind::Wall, "外壁");
                tx.set(
                    id,
                    Line {
                        start: [a[0], a[1], z0],
                        end: [b[0], b[1], z0],
                    },
                )
                .unwrap();
                tx.set(id, Size([ROOM, 0.2, STORY])).unwrap();
                made += 2;
            }
            let id = el(&mut tx, Kind::Slab, "床");
            tx.set(
                id,
                SlabDef {
                    outline: corners.to_vec(),
                    holes: vec![],
                    top: z0,
                    thickness: 0.2,
                },
            )
            .unwrap();
            made += 1;
            for _ in 0..3 + r.below(4) {
                let id = el(&mut tx, Kind::Equipment, "生産設備");
                let t = [ox + r.range(1.0, ROOM - 3.0), oy + r.range(1.0, ROOM - 3.0), z0];
                tx.set(
                    id,
                    Transform {
                        translation: t,
                        rotation_z: 0.0,
                    },
                )
                .unwrap();
                tx.set(id, Size([r.range(0.8, 2.5), r.range(0.8, 2.0), r.range(0.8, 2.5)]))
                    .unwrap();
                made += 1;
            }
            let lo = [ox + 0.5, oy + 0.5, z0 + 0.4];
            let hi = [ox + ROOM - 0.5, oy + ROOM - 0.5, z0 + STORY - 0.4];
            while made < target {
                let mut fs = Vec::new();
                let mut segs = Vec::new();
                for _ in 0..50 {
                    fs.clear();
                    segs = route(&mut r, &dirs, lo, hi, &mut fs);
                    if !segs.is_empty() {
                        break;
                    }
                }
                for s in &segs {
                    let (sys, cat) = if s.duct {
                        DUCT_SYSTEMS[s.sys]
                    } else {
                        PIPE_SYSTEMS[s.sys]
                    };
                    let id = el(&mut tx, if s.duct { Kind::Duct } else { Kind::Pipe }, cat);
                    tx.set(id, Line { start: s.a, end: s.b }).unwrap();
                    if s.round {
                        tx.set(id, Diameter(s.w)).unwrap();
                    } else {
                        tx.set(id, Size([s.w, 0.0, s.h])).unwrap();
                    }
                    tx.set(id, System(sys.into())).unwrap();
                    if fittings && (s.trim[0] > 0.0 || s.trim[1] > 0.0) {
                        tx.set(id, Trim(s.trim)).unwrap();
                    }
                    made += 1;
                }
                if !fittings {
                    made += fs.len(); // 予算と乱数列を同じに保つ
                    continue;
                }
                for (fi, sys_i, duct) in fs {
                    let (sys, _) = if duct { DUCT_SYSTEMS[sys_i] } else { PIPE_SYSTEMS[sys_i] };
                    let (cat, class, name) = match (duct, fi.kind.as_str()) {
                        (true, "elbow") => ("ダクト継手", "IFCDUCTFITTING", "ダクトエルボ"),
                        (true, "reducer") => ("ダクト継手", "IFCDUCTFITTING", "ダクト径違い"),
                        (true, _) => ("ダクト継手", "IFCDUCTFITTING", "ダクト分岐"),
                        (_, "elbow") => ("配管継手", "IFCPIPEFITTING", "配管エルボ"),
                        (_, "reducer") => ("配管継手", "IFCPIPEFITTING", "配管レジューサ"),
                        _ => ("配管継手", "IFCPIPEFITTING", "配管ティー"),
                    };
                    let predefined = match fi.kind.as_str() {
                        "elbow" => "BEND",
                        "reducer" => "TRANSITION",
                        _ => "JUNCTION",
                    };
                    let id = el(&mut tx, Kind::Equipment, cat);
                    tx.set(id, Name(format!("{name} {sys}"))).unwrap();
                    tx.set(id, fi).unwrap();
                    tx.set(id, System(sys.into())).unwrap();
                    tx.set(
                        id,
                        daidalos_io::IfcType {
                            class: class.into(),
                            predefined: predefined.into(),
                        },
                    )
                    .unwrap();
                    made += 1;
                }
            }
        }
    }
    tx.commit(Op::new("large_factory", Source::Api));
    doc
}
