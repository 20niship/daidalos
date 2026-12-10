//! 意匠の component と、形状(`daidalos-geom` の `Spec`)の導出。

use daidalos_core::bevy_ecs::component::Component;
use daidalos_core::{ComponentInfo, Document, ElementId, bevy_ecs, components::Kind};
use daidalos_dag::{Dag, DagError};
use daidalos_geom::tier_b::{Opening, Wall};
use daidalos_geom::{Profile, Spec};
use serde::{Deserialize, Serialize};

pub const PLUGIN: &str = "dd.arch";

/// 壁。基準線(平面)・下端の高さ・高さ・厚さ。壁タイプは `TypeRef` で持つ
#[derive(Component, Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct WallDef {
    pub start: [f64; 2],
    pub end: [f64; 2],
    pub base: f64,
    pub height: f64,
    pub thickness: f64,
}

impl WallDef {
    pub fn length(&self) -> f64 {
        (self.end[0] - self.start[0]).hypot(self.end[1] - self.start[1])
    }

    /// 始点から `t` m の基準線上の点
    pub fn at(&self, t: f64) -> [f64; 2] {
        let l = self.length().max(1e-12);
        [
            self.start[0] + (self.end[0] - self.start[0]) * t / l,
            self.start[1] + (self.end[1] - self.start[1]) * t / l,
        ]
    }
}

/// 壁タイプ(タイプ要素に付ける)。構成は仕上げ + 躯体 + 仕上げ
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WallType {
    pub thickness: f64,
    pub layers: Vec<String>,
}

/// 組み込みの壁タイプ: 名前・厚さ(m)・構成
pub const WALL_TYPES: [(&str, f64, [&str; 3]); 9] = [
    ("RC200", 0.2, ["モルタル 15", "RC 170", "モルタル 15"]),
    ("ALC100", 0.1, ["塗装", "ALC 100", "塗装"]),
    ("CB150", 0.15, ["モルタル 10", "CB 130", "モルタル 10"]),
    ("LGS100", 0.1, ["PB 12.5", "LGS 75", "PB 12.5"]),
    (
        "木外壁",
        0.155,
        ["窯業系サイディング 16", "柱 105・グラスウール 100", "石膏ボード 12.5"],
    ),
    ("木内壁", 0.12, ["石膏ボード 12.5", "間柱 105", "石膏ボード 12.5"]),
    ("基礎立上り", 0.15, ["RC 150", "RC 150", "RC 150"]),
    ("塀", 0.12, ["CB 120", "CB 120", "CB 120"]),
    ("手すり", 0.06, ["アルミ 60", "アルミ 60", "アルミ 60"]),
];

#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SlabDef {
    pub outline: Vec<[f64; 2]>,
    pub holes: Vec<Vec<[f64; 2]>>,
    /// 上端の高さ
    pub top: f64,
    pub thickness: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RoofKind {
    /// 片流れ
    Shed,
    /// 切妻
    Gable,
    /// 陸屋根
    Flat,
    /// 折板
    Folded,
    /// 寄棟
    Hip,
}

impl RoofKind {
    pub fn parse(s: &str) -> Option<RoofKind> {
        Some(match s {
            "Shed" => RoofKind::Shed,
            "Gable" => RoofKind::Gable,
            "Flat" => RoofKind::Flat,
            "Folded" => RoofKind::Folded,
            "Hip" => RoofKind::Hip,
            _ => return None,
        })
    }

    pub fn label(self) -> &'static str {
        match self {
            RoofKind::Shed => "片流れ",
            RoofKind::Gable => "切妻",
            RoofKind::Flat => "陸屋根",
            RoofKind::Folded => "折板",
            RoofKind::Hip => "寄棟",
        }
    }
}

/// 屋根。外形の外接矩形に勾配・軒の出をつける(`ridge_x` なら棟が x 方向)
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RoofDef {
    pub kind: RoofKind,
    pub outline: Vec<[f64; 2]>,
    /// 軒の高さ
    pub base: f64,
    /// 勾配(立ち上がり / 水平、0.2 = 2/10)
    pub slope: f64,
    pub eave: f64,
    pub ridge_x: bool,
    pub thickness: f64,
}

/// 直階段。`origin` は 1 段目の蹴上げの、進行方向に向かって左端。幅は進行方向の右側へ取る
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StairDef {
    pub origin: [f64; 2],
    /// 上る向き(x 軸から反時計回り、rad)
    pub dir: f64,
    pub width: f64,
    /// 蹴上げの数(段数)
    pub risers: u32,
    pub rise: f64,
    pub going: f64,
    /// 下端の床の高さ
    pub base: f64,
}

impl StairDef {
    /// 水平に進む長さ(踏面 `risers - 1` 枚分)
    pub fn run(&self) -> f64 {
        self.going * (self.risers.saturating_sub(1)) as f64
    }

    /// 平面での外形(反時計回り)
    pub fn outline(&self) -> Vec<[f64; 2]> {
        let (c, s) = (self.dir.cos(), self.dir.sin());
        let at = |u: f64, v: f64| [self.origin[0] + c * u + s * v, self.origin[1] + s * u - c * v];
        vec![
            at(0.0, 0.0),
            at(self.run(), 0.0),
            at(self.run(), self.width),
            at(0.0, self.width),
        ]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum OpeningKind {
    Door,
    Window,
    Shutter,
    Void,
}

impl OpeningKind {
    pub fn parse(s: &str) -> Option<OpeningKind> {
        Some(match s {
            "Door" => OpeningKind::Door,
            "Window" => OpeningKind::Window,
            "Shutter" => OpeningKind::Shutter,
            "Void" => OpeningKind::Void,
            _ => return None,
        })
    }

    pub fn label(self) -> &'static str {
        match self {
            OpeningKind::Door => "ドア",
            OpeningKind::Window => "窓",
            OpeningKind::Shutter => "シャッター",
            OpeningKind::Void => "開口",
        }
    }

    /// 符号の頭文字
    pub fn prefix(self) -> &'static str {
        match self {
            OpeningKind::Door => "D",
            OpeningKind::Window => "W",
            OpeningKind::Shutter => "SD",
            OpeningKind::Void => "V",
        }
    }
}

/// 壁に開ける開口・建具。`offset` は壁の始点から開口の中心までの距離
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OpeningDef {
    pub host: ElementId,
    pub offset: f64,
    pub width: f64,
    pub height: f64,
    /// 腰高(壁の下端から開口の下端まで)
    pub sill: f64,
    pub kind: OpeningKind,
    /// 開き勝手(左・右・両)。ドア以外は空
    pub swing: String,
    /// 開く向きの反転(true なら壁の法線の逆側=内外を入れ替える)
    #[serde(default)]
    pub flip: bool,
    /// 符号(D1・SD2 など)
    pub mark: String,
}

/// 仕上げ。壁は内・外、床と室は床・天井
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct Finish {
    pub inner: String,
    pub outer: String,
    pub floor: String,
    pub ceiling: String,
}

/// 室。壁の基準線で囲まれた領域
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RoomDef {
    pub boundary: Vec<[f64; 2]>,
    pub ceiling_h: f64,
}

/// 導出: 室の面積(m²)と周長(m)
#[derive(Component, Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct RoomMetrics {
    pub area: f64,
    pub perimeter: f64,
}

/// 多角形の符号つき面積(反時計回りが正)
pub fn signed_area(p: &[[f64; 2]]) -> f64 {
    (0..p.len())
        .map(|i| {
            let (a, b) = (p[i], p[(i + 1) % p.len()]);
            a[0] * b[1] - b[0] * a[1]
        })
        .sum::<f64>()
        / 2.0
}

pub fn perimeter(p: &[[f64; 2]]) -> f64 {
    (0..p.len())
        .map(|i| {
            let (a, b) = (p[i], p[(i + 1) % p.len()]);
            (b[0] - a[0]).hypot(b[1] - a[1])
        })
        .sum()
}

pub fn register(doc: &mut Document) {
    let c = |n: &str| ComponentInfo::new(n, PLUGIN);
    daidalos_view::register(doc);
    [
        doc.register::<WallDef>(
            c("Wall")
                .unit(daidalos_units::Unit::M)
                .coords(&[("start", daidalos_core::Coord::Xy), ("end", daidalos_core::Coord::Xy)]),
        ),
        doc.register::<WallType>(c("WallType")),
        doc.register::<SlabDef>(c("Slab").coords(&[
            ("outline", daidalos_core::Coord::XyList),
            ("holes", daidalos_core::Coord::XyListList),
        ])),
        doc.register::<RoofDef>(c("Roof").coords(&[("outline", daidalos_core::Coord::XyList)])),
        doc.register::<StairDef>(c("Stair").coords(&[
            ("origin", daidalos_core::Coord::Xy),
            ("dir", daidalos_core::Coord::RotZ),
        ])),
        doc.register::<OpeningDef>(c("Opening")),
        doc.register::<crate::grid::GridPins>(c("GridPins")),
        doc.register::<crate::grid::GridDim>(c("GridDim")),
        doc.register::<crate::dim::DimDef>(c("Dim")),
        doc.register::<crate::note::NoteDef>(c("Note")),
        doc.register::<crate::schedule::ScheduleDef>(c("FieldSchedule")),
        doc.register::<Finish>(c("Finish")),
        doc.register::<RoomDef>(c("Room")),
        doc.register::<RoomMetrics>(c("RoomMetrics").unit(daidalos_units::Unit::M)),
    ]
    .into_iter()
    .collect::<daidalos_core::Result<()>>()
    .expect("意匠の component は重複しない");
}

/// 導出: 室の面積・周長
pub fn rules(dag: &mut Dag, doc: &Document) -> Result<(), DagError> {
    dag.derive(doc, "room_metrics", PLUGIN, &["Room"], |d, id| {
        let b = &d.get::<RoomDef>(id)?.boundary;
        Some(RoomMetrics {
            area: signed_area(b).abs(),
            perimeter: perimeter(b),
        })
    })
}

/// 形状が読む component(`daidalos_geom::Geom::rule` の `inputs` に足す)
pub const GEOM_INPUTS: [&str; 5] = ["Wall", "Slab", "Roof", "Opening", "Stair"];

/// 形状の作り方。壁 → 段 B の壁、開口 → 段 B の開口、床 → スラブ、屋根 → 断面を押し出した段 A
pub fn spec(doc: &Document, id: ElementId) -> Option<Spec> {
    match doc.get::<Kind>(id)? {
        Kind::Wall => {
            let w = doc.get::<WallDef>(id)?;
            Some(Spec::Wall(Wall {
                start: w.start,
                end: w.end,
                base: w.base,
                height: w.height,
                thickness: w.thickness,
            }))
        }
        Kind::Opening => {
            let o = doc.get::<OpeningDef>(id)?;
            let w = doc.get::<WallDef>(o.host)?;
            Some(Spec::Opening {
                host: o.host,
                opening: Opening {
                    at: w.at(o.offset),
                    width: o.width,
                    bottom: w.base + o.sill,
                    height: o.height,
                },
            })
        }
        Kind::Slab => {
            let s = doc.get::<SlabDef>(id)?;
            Some(Spec::Slab {
                outline: s.outline.clone(),
                holes: s.holes.clone(),
                top: s.top,
                thickness: s.thickness,
            })
        }
        Kind::Roof => roof_spec(doc.get::<RoofDef>(id)?),
        Kind::Stair => stair_spec(doc.get::<StairDef>(id)?),
        _ => None,
    }
}

/// 直階段: 段の断面(局所 x = 進行方向、局所 y = 高さ)を幅方向に押し出す
fn stair_spec(s: &StairDef) -> Option<Spec> {
    if s.risers == 0 || s.width <= 0.0 {
        return None;
    }
    let (g, r, n) = (s.going, s.rise, s.risers as usize);
    // 上面ののこぎり波(左から右)
    let mut top = vec![[0.0, 0.0]];
    for i in 1..=n {
        top.push([(i - 1) as f64 * g, i as f64 * r]);
        if i < n {
            top.push([i as f64 * g, i as f64 * r]);
        }
    }
    // 下面は踏面の線から段板の厚さ(鉛直 0.18 m)だけ下がる。反時計回りにするため上面を逆順に戻る
    let end = *top.last()?;
    let mut poly = vec![[0.0, 0.0], [end[0], end[1] - 0.18]];
    poly.extend(top.iter().rev().take(top.len() - 1));
    if signed_area(&poly) < 0.0 {
        poly.reverse();
    }
    // 局所 z(幅方向)は進行方向を時計回りに 90° 回した向き。局所 x が進行方向になる
    let (c, sn) = (s.dir.cos(), s.dir.sin());
    let start = [s.origin[0], s.origin[1], s.base];
    let end3 = [start[0] + sn * s.width, start[1] - c * s.width, s.base];
    Some(Spec::Prism {
        profile: Profile::Polygon(poly),
        start,
        end: end3,
        roll: 0.0,
    })
}

/// 寄棟の屋根(軒の外形 `lo`〜`hi`、軒の高さ `base`)。棟は長辺の向きで、4 面とも同じ勾配
fn hip_mesh(lo: [f64; 2], hi: [f64; 2], base: f64, slope: f64, t: f64) -> daidalos_geom::Mesh {
    let (dx, dy) = (hi[0] - lo[0], hi[1] - lo[1]);
    let a = dx.min(dy) / 2.0;
    let z = base + slope * a;
    let mid = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0];
    let (r0, r1) = if dx >= dy {
        ([lo[0] + a, mid[1]], [hi[0] - a, mid[1]])
    } else {
        ([mid[0], lo[1] + a], [mid[0], hi[1] - a])
    };
    let e = [lo, [hi[0], lo[1]], hi, [lo[0], hi[1]]];
    let p = |q: [f64; 2], h: f64| [q[0], q[1], h];
    // 面(上から見て反時計回り)。棟の端が重なるとき(正方形)は三角形になる
    let faces: Vec<Vec<[f64; 2]>> = if dx >= dy {
        vec![
            vec![e[0], e[1], r1, r0],
            vec![e[1], e[2], r1],
            vec![e[2], e[3], r0, r1],
            vec![e[3], e[0], r0],
        ]
    } else {
        vec![
            vec![e[0], e[1], r0],
            vec![e[1], e[2], r1, r0],
            vec![e[2], e[3], r1],
            vec![e[3], e[0], r0, r1],
        ]
    };
    let mut m = daidalos_geom::Mesh::default();
    let tri = |m: &mut daidalos_geom::Mesh, a: [f64; 3], b: [f64; 3], c: [f64; 3]| {
        let n = [
            (b[1] - a[1]) * (c[2] - a[2]) - (b[2] - a[2]) * (c[1] - a[1]),
            (b[2] - a[2]) * (c[0] - a[0]) - (b[0] - a[0]) * (c[2] - a[2]),
            (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]),
        ];
        if n.iter().map(|v| v * v).sum::<f64>() < 1e-18 {
            return;
        }
        let o = m.positions.len() as u32;
        m.positions.extend([a, b, c]);
        m.triangles.push([o, o + 1, o + 2]);
    };
    for f in &faces {
        let top: Vec<[f64; 3]> = f.iter().map(|q| p(*q, if e.contains(q) { base } else { z })).collect();
        for k in 1..top.len() - 1 {
            tri(&mut m, top[0], top[k], top[k + 1]);
            tri(
                &mut m,
                p([top[0][0], top[0][1]], top[0][2] - t),
                p([top[k + 1][0], top[k + 1][1]], top[k + 1][2] - t),
                p([top[k][0], top[k][1]], top[k][2] - t),
            );
        }
    }
    for i in 0..4 {
        let (a, b) = (e[i], e[(i + 1) % 4]);
        tri(&mut m, p(a, base), p(a, base - t), p(b, base - t));
        tri(&mut m, p(a, base), p(b, base - t), p(b, base));
    }
    m
}

/// 屋根の断面(軸に直交する面、局所 x = 軸まわりの横方向、局所 y = 高さ)を棟の方向に押し出す
fn roof_spec(r: &RoofDef) -> Option<Spec> {
    let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for p in &r.outline {
        for k in 0..2 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    if r.outline.len() < 3 {
        return None;
    }
    let e = r.eave;
    let (lo, hi) = ([lo[0] - e, lo[1] - e], [hi[0] + e, hi[1] + e]);
    if r.kind == RoofKind::Hip {
        return Some(Spec::Tri(hip_mesh(lo, hi, r.base, r.slope, r.thickness)));
    }
    // ridge_x: 局所 x = 世界 y、軸 = 世界 x。そうでなければ局所 x = 世界 -x、軸 = 世界 y
    let (a0, a1, c0, c1) = if r.ridge_x {
        (lo[0], hi[0], lo[1], hi[1])
    } else {
        (lo[1], hi[1], -hi[0], -lo[0])
    };
    let (w, b, t) = (c1 - c0, r.base, r.thickness);
    // 上面の折れ線(左から右)。下面は t だけ下
    let top: Vec<[f64; 2]> = match r.kind {
        RoofKind::Flat => vec![[c0, b], [c1, b]],
        RoofKind::Shed => vec![[c0, b], [c1, b + r.slope * w]],
        RoofKind::Gable => vec![[c0, b], [(c0 + c1) / 2.0, b + r.slope * w / 2.0], [c1, b]],
        RoofKind::Hip => unreachable!("上で処理済み"),
        RoofKind::Folded => {
            // 山の幅 0.6 m、高さ 0.2 m の折板
            let n = (w / 0.6).round().max(1.0) as usize;
            (0..=2 * n)
                .map(|i| {
                    [
                        c0 + w * i as f64 / (2 * n) as f64,
                        b + if i % 2 == 1 { 0.2 } else { 0.0 },
                    ]
                })
                .collect()
        }
    };
    // 下面を左から右、上面を右から左にたどると反時計回り
    let mut poly: Vec<[f64; 2]> = top.iter().map(|p| [p[0], p[1] - t]).collect();
    poly.extend(top.iter().rev());
    let (start, end) = if r.ridge_x {
        ([a0, 0.0, 0.0], [a1, 0.0, 0.0])
    } else {
        ([0.0, a0, 0.0], [0.0, a1, 0.0])
    };
    Some(Spec::Prism {
        profile: Profile::Polygon(poly),
        start,
        end,
        roll: 0.0,
    })
}
