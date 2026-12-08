//! `plant.add` の部品づくり(すべて段 A の押し出し `Shape` の集まり。座標は m)。

use std::collections::BTreeMap;
use std::f64::consts::PI;

use daidalos_command::{CommandError, Exec};
use daidalos_core::ElementId;
use daidalos_core::components::{GridLine, Kind, Level, Name, Tint, Transform};
use daidalos_factory::{Equipment, catalog_item};
use daidalos_geom::Profile;
use daidalos_struct::BeamLoad;
use daidalos_testkit::{Diameter, Line, Mass, Section, Size, System};
use serde::Deserialize;
use serde_json::Value;

use crate::model::*;

pub type V3 = [f64; 3];
type R<T = ()> = Result<T, CommandError>;

fn fail<T>(m: impl Into<String>) -> R<T> {
    Err(CommandError::Failed(m.into()))
}

pub fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
pub fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
pub fn mul(a: V3, s: f64) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}
pub fn len(a: V3) -> f64 {
    (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt()
}
pub fn unit(a: V3) -> V3 {
    let l = len(a).max(1e-12);
    mul(a, 1.0 / l)
}
fn lerp(a: V3, b: V3, t: f64) -> V3 {
    add(a, mul(sub(b, a), t))
}

/// 配管の呼び径(A)→ 外径(mm)。JIS の配管用炭素鋼鋼管
pub fn od_mm(dn: f64) -> f64 {
    const T: [(f64, f64); 17] = [
        (15.0, 21.7),
        (20.0, 27.2),
        (25.0, 34.0),
        (32.0, 42.7),
        (40.0, 48.6),
        (50.0, 60.5),
        (65.0, 76.3),
        (80.0, 89.1),
        (100.0, 114.3),
        (125.0, 139.8),
        (150.0, 165.2),
        (200.0, 216.3),
        (250.0, 267.4),
        (300.0, 318.5),
        (350.0, 355.6),
        (400.0, 406.4),
        (500.0, 508.0),
    ];
    T.iter().find(|t| t.0 >= dn).map_or(dn * 1.04, |t| t.1)
}

/// 流体ごとの配管の色
pub fn fluid_color(f: &str) -> [f32; 4] {
    let c = |h: u32| {
        [
            (h >> 16 & 255) as f32 / 255.0,
            (h >> 8 & 255) as f32 / 255.0,
            (h & 255) as f32 / 255.0,
            1.0,
        ]
    };
    c(match f {
        "CW" => 0x3b9ad9,
        "STM" => 0xe0533f,
        "COND" => 0x8fc7e8,
        "VENT" => 0xa0a6ad,
        "FLARE" => 0xc23fb5,
        "N2" => 0x7cbf4a,
        _ => 0xe08a2e,
    })
}

/// 配管の単位質量(kg/m、SGP/STPG の概算。外径と肉厚 schedule 相当 = 外径の約 3.5%)
pub fn pipe_kg_per_m(dn: f64) -> f64 {
    let (d, t) = (od_mm(dn) / 1e3, (od_mm(dn) * 0.035).max(2.8) / 1e3);
    PI * (d - t) * t * 7850.0
}

#[derive(Deserialize, Clone, Debug)]
pub struct Noz {
    pub m: String,
    pub dn: f64,
    #[serde(default = "r150")]
    pub r: String,
    #[serde(default)]
    pub svc: String,
    /// 付く位置: side(胴の横)・top(上の鏡)・skirt(スカートを貫く)
    #[serde(default = "side")]
    pub k: String,
    /// 角度(度)。縦: +x から反時計回り、横: 上から +perp 側へ
    #[serde(default)]
    pub ang: f64,
    /// 縦: 下の接線からの高さ。横: 胴の始端からの距離
    #[serde(default)]
    pub s: f64,
    /// 鏡の上のノズルの軸からの距離
    #[serde(default)]
    pub rr: f64,
    #[serde(default)]
    pub proj: f64,
}

fn r150() -> String {
    "150".into()
}
fn side() -> String {
    "side".into()
}

#[derive(Deserialize, Clone, Debug)]
pub struct Valve {
    /// 始点からの距離(m)
    pub s: f64,
    /// gate・globe・check・ball・ctrl・psv
    pub t: String,
    #[serde(default)]
    pub tag: String,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(tag = "op", rename_all = "lowercase")]
pub enum Op {
    /// 図面の表題欄に出す情報(title・pid_title など)。1 つだけ置く
    Meta {
        #[serde(default)]
        attrs: BTreeMap<String, String>,
    },
    Steel {
        k: String,
        sec: String,
        a: V3,
        b: V3,
        #[serde(default)]
        mark: String,
        #[serde(default)]
        name: String,
        #[serde(default)]
        dead: f64,
        #[serde(default)]
        live: f64,
        #[serde(default)]
        roll: f64,
        #[serde(default)]
        lv: String,
    },
    Slab {
        name: String,
        poly: Vec<[f64; 2]>,
        z: f64,
        t: f64,
        cls: String,
        #[serde(default)]
        cat: String,
        #[serde(default)]
        tag: String,
    },
    Bx {
        name: String,
        cls: String,
        #[serde(default)]
        tag: String,
        c: V3,
        s: V3,
        #[serde(default)]
        rot: f64,
        #[serde(default)]
        cat: String,
        #[serde(default)]
        attrs: BTreeMap<String, String>,
    },
    Cyl {
        name: String,
        cls: String,
        #[serde(default)]
        tag: String,
        a: V3,
        b: V3,
        d: f64,
        #[serde(default)]
        cat: String,
        #[serde(default)]
        attrs: BTreeMap<String, String>,
    },
    Wall {
        name: String,
        a: V3,
        b: V3,
        h: f64,
        t: f64,
        cat: String,
    },
    Stair {
        name: String,
        a: V3,
        dir: [f64; 2],
        rise: f64,
        #[serde(default = "one")]
        w: f64,
    },
    Ladder {
        name: String,
        a: V3,
        dir: [f64; 2],
        h: f64,
        #[serde(default)]
        cage: bool,
    },
    Rail {
        name: String,
        pts: Vec<[f64; 2]>,
        z: f64,
        #[serde(default)]
        open: bool,
    },
    Vessel {
        tag: String,
        typ: String,
        c: V3,
        d: f64,
        tl: f64,
        #[serde(default)]
        sup: f64,
        #[serde(default)]
        ax: String,
        #[serde(default)]
        attrs: BTreeMap<String, String>,
        #[serde(default)]
        nozzles: Vec<Noz>,
        #[serde(default)]
        pid: Option<[f64; 2]>,
    },
    Equip {
        tag: String,
        catalog: String,
        /// 底面の中心
        c: V3,
        #[serde(default)]
        rot: f64,
        #[serde(default)]
        attrs: BTreeMap<String, String>,
        #[serde(default)]
        nozzles: Vec<Noz>,
        #[serde(default)]
        pid: Option<[f64; 2]>,
    },
    Line {
        no: String,
        spec: String,
        dn: f64,
        fluid: String,
        from: String,
        to: String,
        pts: Vec<V3>,
        #[serde(default)]
        valves: Vec<Valve>,
        #[serde(default)]
        insul: String,
        #[serde(default)]
        temp: f64,
        #[serde(default)]
        press: f64,
        /// サポートの間隔(m)。0 で付けない
        #[serde(default)]
        sup: f64,
        /// サポートの受け面の高さ(m)。省略は 0(地面)
        #[serde(default)]
        seat: f64,
        /// 枝の元のライン番号(元のライン上の点で、ティーを置く)
        #[serde(default)]
        branch: String,
        /// 真なら終点が元のラインに合流する(偽なら始点で分岐する)
        #[serde(default)]
        join: bool,
    },
    Tray {
        name: String,
        pts: Vec<V3>,
        w: f64,
        h: f64,
        #[serde(default)]
        sup: f64,
        #[serde(default)]
        seat: f64,
    },
    Instr {
        tag: String,
        func: String,
        line: String,
        at: V3,
    },
    Grid {
        name: String,
        a: [f64; 2],
        b: [f64; 2],
    },
}

fn one() -> f64 {
    1.0
}

/// 要素 1 つを作る共通の処理
struct B<'a, 'b> {
    cx: &'a mut Exec<'b>,
    n: usize,
}

impl B<'_, '_> {
    fn part(&mut self, kind: Kind, name: &str, cat: &str, cls: &str, tag: &str, shape: Shape) -> R<ElementId> {
        let id = self.cx.create(Some(kind), name, cat, None)?;
        self.cx.set(
            id,
            Part {
                cls: cls.into(),
                tag: tag.into(),
                attrs: BTreeMap::new(),
            },
        )?;
        self.cx.set(id, shape)?;
        self.n += 1;
        Ok(id)
    }

    fn attrs(&mut self, id: ElementId, extra: &BTreeMap<String, String>) -> R {
        if extra.is_empty() {
            return Ok(());
        }
        let mut p = self.cx.doc().get::<Part>(id).cloned().expect("直前に作った");
        p.attrs.extend(extra.clone());
        self.cx.set(id, p)
    }

    fn cyl(&mut self, name: &str, cat: &str, cls: &str, tag: &str, a: V3, b: V3, d: f64) -> R<ElementId> {
        self.part(
            Kind::Equipment,
            name,
            cat,
            cls,
            tag,
            Shape {
                profile: Profile::Circle { d },
                a,
                b,
                roll: 0.0,
            },
        )
    }

    /// 鉛直の箱。`c` は底面の中心、`s` は幅(局所 x)×奥行(局所 y)×高さ
    fn bx(&mut self, name: &str, cat: &str, cls: &str, tag: &str, c: V3, s: V3, rot: f64) -> R<ElementId> {
        self.part(
            Kind::Equipment,
            name,
            cat,
            cls,
            tag,
            Shape {
                profile: Profile::Rect { w: s[0], h: s[1] },
                a: c,
                b: [c[0], c[1], c[2] + s[2]],
                roll: rot,
            },
        )
    }

    /// 任意の向きの角材(局所 x は水平に直交、局所 y は上向き)
    fn bar(&mut self, name: &str, cat: &str, cls: &str, tag: &str, a: V3, b: V3, w: f64, h: f64) -> R<ElementId> {
        self.part(
            Kind::Equipment,
            name,
            cat,
            cls,
            tag,
            Shape {
                profile: Profile::Rect { w, h },
                a,
                b,
                roll: 0.0,
            },
        )
    }

    fn steel(&mut self, o: &Op) -> R {
        let Op::Steel {
            k,
            sec,
            a,
            b,
            mark,
            name,
            dead,
            live,
            roll,
            lv,
        } = o
        else {
            unreachable!()
        };
        let (kind, cat, nm) = match k.as_str() {
            "col" => (Kind::Column, "構造柱", "柱"),
            "beam" => (Kind::Beam, "構造フレーム", "梁"),
            "brace" => (Kind::Brace, "構造フレーム", "ブレース"),
            _ => return fail(format!("steel の k は col / beam / brace です: {k}")),
        };
        if daidalos_struct::section::lookup(sec).is_none() {
            return fail(format!("断面 {sec} を読めません"));
        }
        let name = if name.is_empty() {
            format!("{nm} {mark}")
        } else {
            name.clone()
        };
        let level = (!lv.is_empty())
            .then(|| level_id(self.cx.doc(), lv))
            .transpose()?
            .flatten();
        let id = self.cx.create(Some(kind), &name, cat, level)?;
        self.cx.set(id, Line { start: *a, end: *b })?;
        self.cx.set(id, Section(sec.clone()))?;
        self.cx.set(
            id,
            Part {
                cls: "steel".into(),
                tag: mark.clone(),
                attrs: BTreeMap::new(),
            },
        )?;
        if *roll != 0.0 {
            self.cx.set(
                id,
                Transform {
                    translation: *a,
                    rotation_z: *roll,
                },
            )?;
        }
        if kind == Kind::Beam && (*dead != 0.0 || *live != 0.0) {
            self.cx.set(
                id,
                BeamLoad {
                    dead: *dead,
                    live: *live,
                    crane: 0.0,
                },
            )?;
        }
        self.n += 1;
        Ok(())
    }

    fn nozzle(&mut self, equip: &str, nz: &Noz, p: V3, dir: V3) -> R {
        let od = od_mm(nz.dn) / 1e3;
        let proj = if nz.proj > 0.0 { nz.proj } else { 0.35 + od };
        let d = unit(dir);
        let end = add(p, mul(d, proj));
        let tag = format!("{equip}-{}", nz.m);
        let neck = self.cyl(
            &format!("ノズル {tag}"),
            "ノズル",
            "nozzle",
            &tag,
            sub(p, mul(d, 0.12)),
            sub(end, mul(d, 0.05)),
            od,
        )?;
        self.cx.set(
            neck,
            Nozzle {
                mark: nz.m.clone(),
                dn: nz.dn,
                rating: nz.r.clone(),
                equip: equip.into(),
                at: end,
                dir: d,
                service: nz.svc.clone(),
            },
        )?;
        self.cyl(
            &format!("フランジ {tag}"),
            "ノズル",
            "nozzle-flange",
            &tag,
            sub(end, mul(d, 0.05)),
            end,
            od * 1.7,
        )?;
        Ok(())
    }

    fn rail(&mut self, name: &str, pts: &[[f64; 2]], z: f64, open: bool) -> R {
        let n = pts.len();
        let segs = if open { n - 1 } else { n };
        for i in 0..segs {
            let (p, q) = (pts[i], pts[(i + 1) % n]);
            let l = ((q[0] - p[0]).powi(2) + (q[1] - p[1]).powi(2)).sqrt();
            let k = (l / 1.5).ceil().max(1.0) as usize;
            for j in 0..=k {
                // 隣の辺と角が重なる点は 1 回だけ
                if j == k && (!open || i + 1 < segs) {
                    continue;
                }
                let t = j as f64 / k as f64;
                let c = [p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t];
                self.cyl(
                    &format!("手摺支柱 {name}"),
                    "手摺",
                    "rail-post",
                    name,
                    [c[0], c[1], z],
                    [c[0], c[1], z + 1.1],
                    0.04,
                )?;
            }
            for (h, d, cl) in [(1.1, 0.045, "rail"), (0.55, 0.032, "rail")] {
                self.cyl(
                    &format!("手摺 {name}"),
                    "手摺",
                    cl,
                    name,
                    [p[0], p[1], z + h],
                    [q[0], q[1], z + h],
                    d,
                )?;
            }
            self.bar(
                &format!("幅木 {name}"),
                "手摺",
                "toeplate",
                name,
                [p[0], p[1], z + 0.05],
                [q[0], q[1], z + 0.05],
                0.006,
                0.1,
            )?;
        }
        Ok(())
    }

    fn stair(&mut self, name: &str, a: V3, dir: [f64; 2], rise: f64, w: f64) -> R {
        let steps = (rise / 0.2).round().max(2.0) as usize;
        let (r, g) = (rise / steps as f64, 0.25);
        let d = unit([dir[0], dir[1], 0.0]);
        let side = [-d[1], d[0], 0.0];
        let run = g * steps as f64;
        let top = add(a, [d[0] * run, d[1] * run, rise]);
        for s in [-1.0, 1.0] {
            let off = mul(side, s * w / 2.0);
            self.bar(
                &format!("階段ささら {name}"),
                "階段",
                "stair-stringer",
                name,
                add(add(a, off), [0.0, 0.0, 0.0]),
                add(top, off),
                0.006 + 0.004,
                0.22,
            )?;
        }
        for i in 0..steps {
            let c = add(
                a,
                [
                    d[0] * (g * i as f64 + g / 2.0),
                    d[1] * (g * i as f64 + g / 2.0),
                    r * (i + 1) as f64 - 0.03,
                ],
            );
            let rot = d[1].atan2(d[0]);
            self.bx(
                &format!("踏板 {name}"),
                "階段",
                "stair-tread",
                name,
                c,
                [g, w, 0.03],
                rot,
            )?;
        }
        // 手摺(両側、傾斜)
        for s in [-1.0, 1.0] {
            let off = mul(side, s * (w / 2.0 + 0.02));
            let (p, q) = (add(add(a, off), [0.0, 0.0, 0.0]), add(top, off));
            for h in [0.9, 0.45] {
                self.cyl(
                    &format!("階段手摺 {name}"),
                    "手摺",
                    "rail",
                    name,
                    add(p, [0.0, 0.0, h]),
                    add(q, [0.0, 0.0, h]),
                    0.04,
                )?;
            }
            for t in [0.0, 0.5, 1.0] {
                let c = lerp(p, q, t);
                self.cyl(
                    &format!("手摺支柱 {name}"),
                    "手摺",
                    "rail-post",
                    name,
                    c,
                    add(c, [0.0, 0.0, 0.9]),
                    0.04,
                )?;
            }
        }
        Ok(())
    }

    fn ladder(&mut self, name: &str, a: V3, dir: [f64; 2], h: f64, cage: bool) -> R {
        // dir: はしごが向く(昇る人が見る壁の)向き。幅 0.5
        let d = unit([dir[0], dir[1], 0.0]);
        let side = [-d[1], d[0], 0.0];
        for s in [-0.25, 0.25] {
            let p = add(a, mul(side, s));
            self.bar(
                &format!("梯子縦材 {name}"),
                "梯子",
                "ladder-rail",
                name,
                p,
                add(p, [0.0, 0.0, h]),
                0.04,
                0.01,
            )?;
        }
        let n = (h / 0.3).floor() as usize;
        for i in 1..=n {
            let z = 0.3 * i as f64;
            self.cyl(
                &format!("梯子踏桟 {name}"),
                "梯子",
                "ladder-rung",
                name,
                add(add(a, mul(side, -0.25)), [0.0, 0.0, z]),
                add(add(a, mul(side, 0.25)), [0.0, 0.0, z]),
                0.022,
            )?;
        }
        if cage {
            // 背かご: 2.2 m から上に、1.2 m ごとの輪(3 辺)と縦材
            let back = mul(d, -0.4);
            let mut z = 2.2;
            while z < h {
                let o = add(a, [0.0, 0.0, z]);
                let pts = [
                    add(o, mul(side, 0.35)),
                    add(add(o, mul(side, 0.35)), back),
                    add(add(o, mul(side, -0.35)), back),
                    add(o, mul(side, -0.35)),
                ];
                for i in 0..3 {
                    self.cyl(
                        &format!("梯子背かご {name}"),
                        "梯子",
                        "ladder-cage",
                        name,
                        pts[i],
                        pts[i + 1],
                        0.025,
                    )?;
                }
                z += 1.2;
            }
            for s in [-0.35, 0.0, 0.35] {
                let p = add(add(a, mul(side, s)), back);
                self.cyl(
                    &format!("梯子背かご {name}"),
                    "梯子",
                    "ladder-cage",
                    name,
                    add(p, [0.0, 0.0, 2.2]),
                    add(p, [0.0, 0.0, h + 1.0]),
                    0.02,
                )?;
            }
        }
        Ok(())
    }

    /// 縦の容器(塔・反応器・タンク)と横の容器(ドラム・熱交換器)
    #[allow(clippy::too_many_arguments)]
    fn vessel(
        &mut self,
        tag: &str,
        typ: &str,
        c: V3,
        d: f64,
        tl: f64,
        sup: f64,
        ax: &str,
        attrs: &BTreeMap<String, String>,
        nozzles: &[Noz],
        pid: Option<[f64; 2]>,
    ) -> R {
        let cat = match typ {
            "column" => "塔",
            "reactor" => "反応器",
            "tank" => "タンク",
            "hx" => "熱交換器",
            _ => "ドラム",
        };
        let hh = if typ == "tank" { 0.0 } else { d * 0.25 };
        let vertical = matches!(typ, "column" | "reactor" | "tank" | "vdrum");
        let mut at = attrs.clone();
        at.entry("dim".into())
            .or_insert_with(|| format!("φ{:.0}×{:.0}T/T", d * 1e3, tl * 1e3));
        let ph = |p: V3| p;
        let body;
        if vertical {
            let a = [c[0], c[1], c[2] + sup];
            let b = [c[0], c[1], c[2] + sup + tl];
            body = self.cyl(&format!("{typ} {tag}"), cat, typ, tag, a, b, d)?;
            if typ == "tank" {
                // 円錐屋根を 2 段で
                self.cyl(
                    &format!("屋根 {tag}"),
                    cat,
                    "head",
                    tag,
                    b,
                    add(b, [0.0, 0.0, 0.25]),
                    d * 0.92,
                )?;
                self.cyl(
                    &format!("屋根 {tag}"),
                    cat,
                    "head",
                    tag,
                    add(b, [0.0, 0.0, 0.25]),
                    add(b, [0.0, 0.0, 0.5]),
                    d * 0.45,
                )?;
            } else {
                for (s, z0) in [(1.0, b[2]), (-1.0, a[2])] {
                    let p = |z: f64| [c[0], c[1], z0 + s * z];
                    self.cyl(
                        &format!("鏡板 {tag}"),
                        cat,
                        "head",
                        tag,
                        ph(p(0.0)),
                        p(hh * 0.45),
                        d * 0.94,
                    )?;
                    self.cyl(&format!("鏡板 {tag}"), cat, "head", tag, p(hh * 0.45), p(hh), d * 0.6)?;
                }
            }
            if sup > 0.0 {
                if typ == "column" || typ == "reactor" || typ == "tank" {
                    // スカート
                    self.cyl(&format!("スカート {tag}"), cat, "skirt", tag, c, a, d * 0.98)?;
                } else {
                    for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                        self.bx(
                            &format!("脚 {tag}"),
                            cat,
                            "leg",
                            tag,
                            [c[0] + sx * d * 0.36, c[1] + sy * d * 0.36, c[2]],
                            [0.15, 0.15, sup],
                            0.0,
                        )?;
                    }
                }
            }
        } else {
            let u = if ax == "y" { [0.0, 1.0, 0.0] } else { [1.0, 0.0, 0.0] };
            let za = c[2] + sup + d / 2.0;
            let mid = [c[0], c[1], za];
            let a = sub(mid, mul(u, tl / 2.0));
            let b = add(mid, mul(u, tl / 2.0));
            body = self.cyl(&format!("{typ} {tag}"), cat, typ, tag, a, b, d)?;
            for (s, e) in [(1.0, b), (-1.0, a)] {
                let q = |t: f64| add(e, mul(u, s * t));
                self.cyl(&format!("鏡板 {tag}"), cat, "head", tag, e, q(hh * 0.45), d * 0.94)?;
                self.cyl(&format!("鏡板 {tag}"), cat, "head", tag, q(hh * 0.45), q(hh), d * 0.6)?;
            }
            if typ == "hx" {
                let e = sub(a, mul(u, hh));
                self.cyl(
                    &format!("チャンネル {tag}"),
                    cat,
                    "channel",
                    tag,
                    sub(e, mul(u, 0.7)),
                    e,
                    d * 0.9,
                )?;
                self.cyl(
                    &format!("フランジ {tag}"),
                    cat,
                    "channel",
                    tag,
                    sub(e, mul(u, 0.08)),
                    e,
                    d * 1.12,
                )?;
            }
            for s in [-0.3, 0.3] {
                let cc = add(mid, mul(u, s * tl));
                let (w, dp) = if ax == "y" { (d * 0.8, 0.3) } else { (0.3, d * 0.8) };
                self.bx(
                    &format!("サドル {tag}"),
                    cat,
                    "saddle",
                    tag,
                    [cc[0], cc[1], c[2]],
                    [w, dp, sup + d * 0.35],
                    0.0,
                )?;
            }
        }
        self.attrs(body, &at)?;
        if let Some(kg) = at.get("kg").and_then(|k| k.parse::<f64>().ok()) {
            self.cx.set(body, Mass(kg))?;
        }
        let is_h = !vertical;
        // ノズル
        let (u, p) = if ax == "y" {
            ([0.0, 1.0, 0.0], [-1.0, 0.0, 0.0])
        } else {
            ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0])
        };
        let za = c[2] + sup + d / 2.0;
        for nz in nozzles {
            let rad = nz.ang.to_radians();
            if is_h {
                let (up, ct) = ([0.0, 0.0, 1.0], [c[0], c[1], za]);
                let dir = add(mul(up, rad.cos()), mul(p, rad.sin()));
                let origin = add(add(ct, mul(u, nz.s - tl / 2.0)), mul(dir, d / 2.0));
                self.nozzle(tag, nz, origin, dir)?;
            } else {
                let z0 = c[2] + sup;
                match nz.k.as_str() {
                    "top" => {
                        let top = z0 + tl + hh * 0.9 + if typ == "tank" { 0.45 } else { 0.0 };
                        let o = [c[0] + nz.rr * rad.cos(), c[1] + nz.rr * rad.sin(), top];
                        self.nozzle(tag, nz, o, [0.0, 0.0, 1.0])?;
                    }
                    "skirt" => {
                        let dir = [rad.cos(), rad.sin(), 0.0];
                        let o = [c[0] + dir[0] * d / 2.0, c[1] + dir[1] * d / 2.0, c[2] + nz.s];
                        self.nozzle(tag, nz, o, dir)?;
                    }
                    _ => {
                        let dir = [rad.cos(), rad.sin(), 0.0];
                        let o = [c[0] + dir[0] * d / 2.0, c[1] + dir[1] * d / 2.0, z0 + nz.s];
                        self.nozzle(tag, nz, o, dir)?;
                    }
                }
            }
        }
        if let Some(q) = pid {
            self.cx.set(body, Pid { x: q[0], y: q[1] })?;
        }
        Ok(())
    }

    fn equip(
        &mut self,
        tag: &str,
        catalog: &str,
        c: V3,
        rot: f64,
        attrs: &BTreeMap<String, String>,
        nozzles: &[Noz],
        pid: Option<[f64; 2]>,
    ) -> R {
        let Some(item) = catalog_item(catalog) else {
            return fail(format!("カタログ {catalog} がありません"));
        };
        let s = item.size;
        let rad = rot.to_radians();
        let (cs, sn) = (rad.cos(), rad.sin());
        let ax = [cs, sn, 0.0];
        let pp = [-sn, cs, 0.0];
        let at = |u: f64, v: f64, z: f64| add(add(c, add(mul(ax, u), mul(pp, v))), [0.0, 0.0, z]);
        let id = self
            .cx
            .create(Some(Kind::Equipment), &format!("{} {tag}", item.name), "生産設備", None)?;
        self.cx.set(
            id,
            Equipment {
                catalog_id: catalog.into(),
                tag: tag.into(),
                size: s,
            },
        )?;
        self.cx.set(
            id,
            Transform {
                translation: c,
                rotation_z: rad,
            },
        )?;
        let mut at_attrs = attrs.clone();
        at_attrs
            .entry("dim".into())
            .or_insert_with(|| format!("{:.1}×{:.1}×{:.1}", s[0], s[1], s[2]));
        at_attrs.entry("kw".into()).or_insert_with(|| format!("{}", item.power));
        at_attrs.entry("kg".into()).or_insert_with(|| format!("{}", item.mass));
        let cls = if catalog.starts_with("pump") { "pump" } else { "comp" };
        self.cx.set(
            id,
            Part {
                cls: cls.into(),
                tag: tag.into(),
                attrs: at_attrs,
            },
        )?;
        // 共通ベース(形状)
        self.cx.set(
            id,
            Shape {
                profile: Profile::Rect { w: s[0], h: s[1] },
                a: c,
                b: [c[0], c[1], c[2] + 0.25],
                roll: rad,
            },
        )?;
        self.n += 1;
        if let Some(q) = pid {
            self.cx.set(id, Pid { x: q[0], y: q[1] })?;
        }
        self.cx.set(id, Mass(item.mass))?;
        let (l, w, h) = (s[0], s[1], s[2]);
        if cls == "pump" {
            // 遠心ポンプ: ケーシング(軸方向に横置き)と電動機
            self.cyl(
                &format!("ケーシング {tag}"),
                "生産設備",
                "pump-part",
                tag,
                at(-l * 0.30, 0.0, 0.25 + h * 0.33),
                at(-l * 0.05, 0.0, 0.25 + h * 0.33),
                h * 0.55,
            )?;
            self.cyl(
                &format!("電動機 {tag}"),
                "生産設備",
                "pump-part",
                tag,
                at(-l * 0.05, 0.0, 0.25 + h * 0.33),
                at(l * 0.45, 0.0, 0.25 + h * 0.33),
                h * 0.55,
            )?;
        } else {
            self.cyl(
                &format!("シリンダ {tag}"),
                "生産設備",
                "pump-part",
                tag,
                at(-l * 0.1, -w * 0.25, 0.25 + h * 0.4),
                at(-l * 0.1, w * 0.25, 0.25 + h * 0.4),
                h * 0.5,
            )?;
            self.cyl(
                &format!("電動機 {tag}"),
                "生産設備",
                "pump-part",
                tag,
                at(l * 0.2, 0.0, 0.25 + h * 0.4),
                at(l * 0.5, 0.0, 0.25 + h * 0.4),
                h * 0.55,
            )?;
            self.bx(
                &format!("クランク {tag}"),
                "生産設備",
                "pump-part",
                tag,
                at(-l * 0.1, 0.0, 0.25),
                [l * 0.4, w * 0.45, h * 0.6],
                rad,
            )?;
        }
        for nz in nozzles {
            // 局所座標: s = 軸方向(-l/2〜l/2)、rr = 幅方向、ang = 向き(度、ローカル +x から反時計回り)、k = top / side
            let a = nz.ang.to_radians();
            let (o, dir) = if nz.k == "top" {
                (at(nz.s, nz.rr, h * 0.9), [0.0, 0.0, 1.0])
            } else {
                let dl = [a.cos(), a.sin(), 0.0];
                let dw = add(mul(ax, dl[0]), mul(pp, dl[1]));
                (add(at(nz.s, nz.rr, 0.25 + h * 0.4), mul(dw, w * 0.35)), dw)
            };
            self.nozzle(tag, nz, o, dir)?;
        }
        Ok(())
    }

    /// 元ライン `line` の直管のうち点 `p` に最も近いものの (向き, 外径, DN)
    fn host_run(&self, line: &str, p: V3) -> Option<(V3, f64, f64)> {
        let doc = self.cx.doc();
        let mut best: Option<(f64, V3, f64, f64)> = None;
        for (l, pi, pt, d) in doc.query::<(&Line, &PipeInfo, &Part, &Diameter)>().iter() {
            if pi.line != line || pt.cls != "pipe" {
                continue;
            }
            let v = sub(l.end, l.start);
            let tt = (dot(sub(p, l.start), v) / dot(v, v).max(1e-12)).clamp(0.0, 1.0);
            let dist = len(sub(p, add(l.start, mul(v, tt))));
            if best.is_none_or(|b| dist < b.0) {
                best = Some((dist, unit(v), d.0, pi.dn));
            }
        }
        best.filter(|b| b.0 < 0.05).map(|b| (b.1, b.2, b.3))
    }

    /// 配管ライン: 直管・エルボ・ティー・弁(本体 + ハンドル)・サポート。`pts` は中心線の折れ点
    #[allow(clippy::too_many_arguments)]
    fn line(&mut self, o: &Op) -> R {
        let Op::Line {
            no,
            spec,
            dn,
            fluid,
            from,
            to,
            pts,
            valves,
            insul,
            temp,
            press,
            sup,
            seat,
            branch,
            join,
        } = o
        else {
            unreachable!()
        };
        if pts.len() < 2 {
            return fail(format!("ライン {no} は 2 点以上が必要です"));
        }
        let od = od_mm(*dn) / 1e3;
        let info = PipeInfo {
            line: no.clone(),
            spec: spec.clone(),
            dn: *dn,
            fluid: fluid.clone(),
            from: from.clone(),
            to: to.clone(),
            insul: insul.clone(),
            temp: *temp,
            press: *press,
        };
        let rr = (1.5 * od).max(0.1);
        // 中心線の長さと、各折れ点での逃げ(エルボ)
        let n = pts.len();
        let mut a: Vec<V3> = vec![pts[0]];
        let mut elbows: Vec<(V3, V3, V3)> = Vec::new();
        for i in 1..n - 1 {
            let (p, u0, u1) = (pts[i], unit(sub(pts[i], pts[i - 1])), unit(sub(pts[i + 1], pts[i])));
            let lim = (len(sub(pts[i], pts[i - 1])).min(len(sub(pts[i + 1], pts[i]))) / 2.0).max(0.01);
            let r = rr.min(lim);
            let (e0, e1) = (sub(p, mul(u0, r)), add(p, mul(u1, r)));
            a.push(e0);
            a.push(e1);
            elbows.push((e0, e1, p));
        }
        a.push(pts[n - 1]);
        // 直管: a[0]-a[1], a[2]-a[3], ...(エルボ間は連続)
        let mut straight: Vec<(V3, V3)> = a.chunks(2).map(|c| (c[0], c[1])).collect();
        // 弁の位置(折れ点でなく直管の上)に直管を割る
        let mut cum = Vec::new();
        let mut acc = 0.0;
        for i in 0..n - 1 {
            cum.push(acc);
            acc += len(sub(pts[i + 1], pts[i]));
        }
        let total = acc;
        let mut vlist: Vec<(V3, V3, &Valve)> = Vec::new();
        for v in valves {
            // 中心線上の距離 s の点がどの辺か
            let mut s = v.s.clamp(0.0, total);
            let mut ei = 0;
            while ei + 1 < n - 1 && cum[ei + 1] <= s {
                ei += 1;
            }
            s = s.clamp(cum[ei], cum[ei] + len(sub(pts[ei + 1], pts[ei])));
            let u = unit(sub(pts[ei + 1], pts[ei]));
            let p = add(pts[ei], mul(u, s - cum[ei]));
            vlist.push((p, u, v));
        }
        let vlen = |t: &str| match t {
            "gate" => (0.35 + od * 1.2).max(0.3),
            "check" => (0.3 + od).max(0.28),
            "ctrl" | "globe" => (0.4 + od * 1.4).max(0.4),
            "psv" => (0.25 + od).max(0.25),
            _ => (0.3 + od).max(0.28),
        };
        let mut pieces: Vec<(V3, V3)> = Vec::new();
        for (sa, sb) in straight.drain(..) {
            let mut cuts: Vec<(f64, f64)> = Vec::new();
            let seg = sub(sb, sa);
            let l = len(seg);
            if l < 1e-6 {
                continue;
            }
            let u = unit(seg);
            for (p, uu, v) in &vlist {
                // 同じ辺の上の弁だけ
                let t = dot(sub(*p, sa), u);
                let off = len(sub(sub(*p, sa), mul(u, t)));
                if off < 1e-3 && (-1e-6..=l + 1e-6).contains(&t) && dot(*uu, u) > 0.99 {
                    let h = vlen(&v.t) / 2.0;
                    cuts.push(((t - h).max(0.0), (t + h).min(l)));
                }
            }
            cuts.sort_by(|x, y| x.0.total_cmp(&y.0));
            let mut cur = 0.0;
            for (c0, c1) in cuts {
                if c0 > cur + 0.02 {
                    pieces.push((add(sa, mul(u, cur)), add(sa, mul(u, c0))));
                }
                cur = c1;
            }
            if l > cur + 0.02 {
                pieces.push((add(sa, mul(u, cur)), sb));
            }
        }
        let sysname = fluid.clone();
        let tint = Tint(fluid_color(fluid));
        for (p, q) in &pieces {
            let id = self.cx.create(Some(Kind::Pipe), no, "プロセス配管", None)?;
            self.cx.set(id, Line { start: *p, end: *q })?;
            self.cx.set(id, Diameter(od))?;
            self.cx.set(id, System(sysname.clone()))?;
            self.cx.set(id, info.clone())?;
            self.cx.set(id, tint)?;
            self.cx.set(
                id,
                Part {
                    cls: "pipe".into(),
                    tag: no.clone(),
                    attrs: BTreeMap::new(),
                },
            )?;
            self.n += 1;
        }
        // エルボ: 曲がりが小さければ弦の円柱 1 本、大きければ円弧を折れ線で近似する。
        // 先頭の 1 本だけ cls=elbow(個数・アイソ・MTO はこれで数える。attrs.end = 弧の終点)、残りは elbow-arc
        for (e0, e1, p) in &elbows {
            let pts_arc = elbow_arc(*e0, *p, *e1);
            let th = dot(unit(sub(*p, *e0)), unit(sub(*e1, *p))).clamp(-1.0, 1.0).acos();
            let n_seg = pts_arc.len() - 1;
            for k in 0..n_seg {
                let first = k == 0;
                let id = self.cyl(
                    &format!("エルボ {no}"),
                    "プロセス配管",
                    if first { "elbow" } else { "elbow-arc" },
                    no,
                    pts_arc[k],
                    pts_arc[k + 1],
                    od * 1.15,
                )?;
                if first {
                    let e = pts_arc[n_seg];
                    let mut at = BTreeMap::new();
                    at.insert("end".into(), format!("{} {} {}", e[0], e[1], e[2]));
                    at.insert("angle".into(), format!("{:.0}", th.to_degrees()));
                    self.attrs(id, &at)?;
                }
                self.cx.set(id, info.clone())?;
                self.cx.set(id, tint)?;
            }
        }
        // 弁
        for (p, u, v) in &vlist {
            let l = vlen(&v.t);
            let (a0, a1) = (sub(*p, mul(*u, l / 2.0)), add(*p, mul(*u, l / 2.0)));
            let bd = match v.t.as_str() {
                "gate" | "ball" => od * 1.35,
                _ => od * 1.55,
            };
            let tag = if v.tag.is_empty() {
                format!("V-{no}")
            } else {
                v.tag.clone()
            };
            let id = self.cyl(&format!("弁({}) {tag}", v.t), "弁", "valve", &tag, a0, a1, bd)?;
            self.cx.set(id, info.clone())?;
            let mut at = BTreeMap::new();
            at.insert("type".into(), v.t.clone());
            self.attrs(id, &at)?;
            // ハンドル・アクチュエータ(上向き)
            let (stem, wheel) = match v.t.as_str() {
                "ctrl" => (0.55, od * 1.9),
                "psv" => (0.7, od * 0.9),
                "check" => (0.1, od * 0.5),
                _ => (0.45 + od * 0.8, (od * 1.5).max(0.25)),
            };
            let top = add(*p, [0.0, 0.0, bd / 2.0]);
            let h = self.cyl(
                &format!("弁操作部 {tag}"),
                "弁",
                "valve-op",
                &tag,
                top,
                add(top, [0.0, 0.0, stem]),
                0.04,
            )?;
            self.cx.set(h, info.clone())?;
            let hw = self.cyl(
                &format!("弁操作部 {tag}"),
                "弁",
                "valve-op",
                &tag,
                add(top, [0.0, 0.0, stem]),
                add(top, [0.0, 0.0, stem + if v.t == "ctrl" { 0.3 } else { 0.04 }]),
                wheel,
            )?;
            self.cx.set(hw, info.clone())?;
        }
        // ティー / タップ / レジューサ(枝の始点)。本管の向きは元ラインの直管から求める
        if !branch.is_empty() {
            let (p, u) = if *join {
                (pts[n - 1], unit(sub(pts[n - 1], pts[n - 2])))
            } else {
                (pts[0], unit(sub(pts[1], pts[0])))
            };
            let out = if *join { mul(u, -1.0) } else { u };
            let host = self.host_run(branch, p);
            // 本管の向き: 見つからなければ枝に直交する水平(鉛直なら x)方向
            let (t, odh, dnh) = match host {
                Some((hu, hod, hdn)) if dot(hu, out).abs() < 0.99 => (hu, hod, hdn),
                _ => (
                    if u[2].abs() > 0.9 {
                        [1.0, 0.0, 0.0]
                    } else {
                        [0.0, 0.0, 1.0]
                    },
                    od,
                    *dn,
                ),
            };
            if *dn * 2.0 <= dnh {
                // 取り出し口(本管より十分細い): 枝向きの短い座
                let id = self.cyl(
                    &format!("タップ {no}"),
                    "プロセス配管",
                    "tap",
                    no,
                    p,
                    add(p, mul(out, od * 1.0)),
                    od * 1.5,
                )?;
                self.cx.set(id, info.clone())?;
                self.cx.set(id, tint)?;
            } else {
                let id = self.cyl(
                    &format!("ティー {no}"),
                    "プロセス配管",
                    "tee",
                    no,
                    sub(p, mul(t, odh * 0.8)),
                    add(p, mul(t, odh * 0.8)),
                    odh.max(od) * 1.25,
                )?;
                self.cx.set(id, info.clone())?;
                self.cx.set(id, tint)?;
                if *dn < dnh {
                    // 径違い: 本管の外径から枝の外径へ。段付きの短い円柱で表す
                    let (r0, r1) = (add(p, mul(out, odh * 0.7)), add(p, mul(out, odh * 0.7 + od * 1.2)));
                    let id = self.cyl(
                        &format!("レジューサ {no}"),
                        "プロセス配管",
                        "reducer",
                        no,
                        r0,
                        r1,
                        (od + odh) / 2.0 * 1.1,
                    )?;
                    let mut at = BTreeMap::new();
                    at.insert("dn_from".into(), format!("{dnh:.0}"));
                    self.attrs(id, &at)?;
                    self.cx.set(id, info.clone())?;
                    self.cx.set(id, tint)?;
                }
            }
        }
        // サポート
        if *sup > 0.0 {
            let mut s = *sup / 2.0;
            while s < total {
                let mut ei = 0;
                while ei + 1 < n - 1 && cum[ei + 1] <= s {
                    ei += 1;
                }
                let u = unit(sub(pts[ei + 1], pts[ei]));
                let p = add(pts[ei], mul(u, s - cum[ei]));
                // 弁・エルボに重ならない
                let free = vlist.iter().all(|(q, _, v)| len(sub(*q, p)) > vlen(&v.t) / 2.0 + 0.15)
                    && elbows.iter().all(|(_, _, q)| len(sub(*q, p)) > rr + 0.1);
                if free && u[2].abs() < 0.5 {
                    let zb = p[2] - od / 2.0;
                    if zb - *seat > 0.03 {
                        let id = self.bx(
                            &format!("サポート {no}"),
                            "配管サポート",
                            "support",
                            no,
                            [p[0], p[1], *seat],
                            [0.1, 0.1, zb - *seat],
                            0.0,
                        )?;
                        self.cx.set(id, info.clone())?;
                    }
                } else if free && u[2].abs() >= 0.5 {
                    let id = self.cyl(
                        &format!("ガイド {no}"),
                        "配管サポート",
                        "support",
                        no,
                        sub(p, [0.0, 0.0, 0.03]),
                        add(p, [0.0, 0.0, 0.03]),
                        od * 1.35,
                    )?;
                    self.cx.set(id, info.clone())?;
                }
                s += *sup;
            }
        }
        self.tag_ifc(no)
    }

    /// ライン `no` の直管・継手・弁に IFC 書き出し用のクラス(`IfcType`)と属性(`IfcProps`)を付ける。
    /// 継手は IfcPipeFitting(BEND / JUNCTION / TRANSITION)、弁は IfcValve
    fn tag_ifc(&mut self, no: &str) -> R {
        let items: Vec<(ElementId, Part, PipeInfo)> = self
            .cx
            .doc()
            .query::<(&ElementId, &Part, &PipeInfo)>()
            .iter()
            .filter(|(_, _, pi)| pi.line == no)
            .map(|(i, p, pi)| (*i, p.clone(), pi.clone()))
            .collect();
        for (id, p, pi) in items {
            let t = match p.cls.as_str() {
                "elbow" | "elbow-arc" => Some(("IFCPIPEFITTING", "BEND")),
                "tee" | "tap" => Some(("IFCPIPEFITTING", "JUNCTION")),
                "reducer" => Some(("IFCPIPEFITTING", "TRANSITION")),
                "valve" => Some((
                    "IFCVALVE",
                    match p.attrs.get("type").map_or("", String::as_str) {
                        "check" => "CHECK",
                        "ctrl" => "REGULATING",
                        "psv" => "PRESSURERELIEF",
                        _ => "ISOLATING",
                    },
                )),
                _ => None,
            };
            if let Some((c, d)) = t {
                self.cx.set(
                    id,
                    daidalos_io::IfcType {
                        class: c.into(),
                        predefined: d.into(),
                    },
                )?;
            }
            let mut m = BTreeMap::new();
            m.insert("LineNo".to_string(), pi.line.clone());
            m.insert("Spec".into(), pi.spec.clone());
            m.insert("NominalDiameter".into(), format!("{:.0}", pi.dn));
            m.insert("Fluid".into(), pi.fluid.clone());
            m.insert("FittingClass".into(), p.cls.clone());
            for (k, v) in &p.attrs {
                m.insert(format!("Attr_{k}"), v.clone());
            }
            self.cx.set(id, daidalos_io::IfcProps(m))?;
        }
        Ok(())
    }

    fn tray(&mut self, name: &str, pts: &[V3], w: f64, h: f64, sup: f64, seat: f64) -> R {
        for (i, ab) in pts.windows(2).enumerate() {
            let id = self.bar(
                &format!("ケーブルラック {name}"),
                "ケーブルラック",
                "tray",
                name,
                ab[0],
                ab[1],
                w,
                h,
            )?;
            let mut at = BTreeMap::new();
            at.insert("w".into(), format!("{:.0}", w * 1e3));
            at.insert("seg".into(), format!("{}", i + 1));
            self.attrs(id, &at)?;
            let l = len(sub(ab[1], ab[0]));
            if sup > 0.0 && l > 0.5 {
                let k = (l / sup).ceil() as usize;
                for j in 0..k {
                    let p = lerp(ab[0], ab[1], (j as f64 + 0.5) / k as f64);
                    let zb = p[2] - h / 2.0;
                    if zb - seat > 0.05 {
                        self.bx(
                            &format!("ラック支持 {name}"),
                            "ケーブルラック",
                            "tray-support",
                            name,
                            [p[0], p[1], seat],
                            [0.08, 0.08, zb - seat],
                            0.0,
                        )?;
                    }
                }
            }
        }
        Ok(())
    }
}

/// エルボの中心線の点列。折れ点 `p`、接点 `e0`/`e1`。曲がりが 5° 未満(または折り返し)は弦 1 本(2 点)、
/// それ以外は接線長から曲率半径を決めた円弧を 15° 刻みで折れ線近似する
pub fn elbow_arc(e0: V3, p: V3, e1: V3) -> Vec<V3> {
    let (u0, u1) = (unit(sub(p, e0)), unit(sub(e1, p)));
    let th = dot(u0, u1).clamp(-1.0, 1.0).acos();
    if !(5f64.to_radians()..=175f64.to_radians()).contains(&th) {
        return vec![e0, e1];
    }
    let t = len(sub(p, e0));
    let r = t / (th / 2.0).tan();
    let n = unit(sub(u1, mul(u0, dot(u0, u1))));
    let c = add(e0, mul(n, r));
    let k = ((th.to_degrees() / 15.0).ceil() as usize).max(2);
    (0..=k)
        .map(|i| {
            let f = th * i as f64 / k as f64;
            add(c, add(mul(n, -r * f.cos()), mul(u0, r * f.sin())))
        })
        .collect()
}

fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn level_id(doc: &daidalos_core::Document, name: &str) -> R<Option<ElementId>> {
    Ok(doc
        .query::<(&ElementId, &Kind, &Name)>()
        .iter()
        .find(|(_, k, n)| **k == Kind::Level && n.0 == name)
        .map(|(i, ..)| *i))
}

/// `plant.add` の本体。作った要素の数を返す
pub fn run(cx: &mut Exec, ops: &[Value]) -> R<usize> {
    let mut b = B { cx, n: 0 };
    for (i, v) in ops.iter().enumerate() {
        let op: Op = serde_json::from_value(v.clone()).map_err(|e| CommandError::Failed(format!("ops[{i}]: {e}")))?;
        match &op {
            Op::Meta { attrs } => {
                let id = b.cx.create(None, "プラント情報", "プロジェクト", None)?;
                b.cx.set(
                    id,
                    Part {
                        cls: "meta".into(),
                        tag: String::new(),
                        attrs: attrs.clone(),
                    },
                )?;
                b.n += 1;
            }
            Op::Steel { .. } => b.steel(&op)?,
            Op::Slab {
                name,
                poly,
                z,
                t,
                cls,
                cat,
                tag,
            } => {
                let cat = if cat.is_empty() { "グレーチング" } else { cat };
                b.part(
                    Kind::Equipment,
                    name,
                    cat,
                    cls,
                    tag,
                    Shape {
                        profile: Profile::Polygon(poly.clone()),
                        a: [0.0, 0.0, z - t],
                        b: [0.0, 0.0, *z],
                        roll: 0.0,
                    },
                )?;
            }
            Op::Bx {
                name,
                cls,
                tag,
                c,
                s,
                rot,
                cat,
                attrs,
            } => {
                let id = b.bx(
                    name,
                    if cat.is_empty() { "その他" } else { cat },
                    cls,
                    tag,
                    *c,
                    *s,
                    rot.to_radians(),
                )?;
                b.attrs(id, attrs)?;
                if cls == "panel" {
                    b.cx.set(id, Size(*s))?;
                    b.cx.set(
                        id,
                        Transform {
                            translation: *c,
                            rotation_z: rot.to_radians(),
                        },
                    )?;
                }
            }
            Op::Cyl {
                name,
                cls,
                tag,
                a,
                b: bb,
                d,
                cat,
                attrs,
            } => {
                let id = b.cyl(name, if cat.is_empty() { "その他" } else { cat }, cls, tag, *a, *bb, *d)?;
                b.attrs(id, attrs)?;
            }
            Op::Wall {
                name,
                a,
                b: bb,
                h,
                t,
                cat,
            } => {
                let id = b.cx.create(Some(Kind::Wall), name, cat, None)?;
                b.cx.set(id, Line { start: *a, end: *bb })?;
                b.cx.set(id, Size([len(sub(*bb, *a)), *t, *h]))?;
                b.cx.set(
                    id,
                    Part {
                        cls: "wall".into(),
                        tag: name.clone(),
                        attrs: BTreeMap::new(),
                    },
                )?;
                b.n += 1;
            }
            Op::Stair { name, a, dir, rise, w } => b.stair(name, *a, *dir, *rise, *w)?,
            Op::Ladder { name, a, dir, h, cage } => b.ladder(name, *a, *dir, *h, *cage)?,
            Op::Rail { name, pts, z, open } => b.rail(name, pts, *z, *open)?,
            Op::Vessel {
                tag,
                typ,
                c,
                d,
                tl,
                sup,
                ax,
                attrs,
                nozzles,
                pid,
            } => b.vessel(tag, typ, *c, *d, *tl, *sup, ax, attrs, nozzles, *pid)?,
            Op::Equip {
                tag,
                catalog,
                c,
                rot,
                attrs,
                nozzles,
                pid,
            } => b.equip(tag, catalog, *c, *rot, attrs, nozzles, *pid)?,
            Op::Line { .. } => b.line(&op)?,
            Op::Tray {
                name,
                pts,
                w,
                h,
                sup,
                seat,
            } => b.tray(name, pts, *w, *h, *sup, *seat)?,
            Op::Grid { name, a, b: bb } => {
                let id = b.cx.create(Some(Kind::Grid), name, "通り芯", None)?;
                b.cx.set(id, GridLine { start: *a, end: *bb })?;
                b.n += 1;
            }
            Op::Instr { tag, func, line, at } => {
                let id = b.cyl(
                    &format!("計器 {tag}"),
                    "計装",
                    "instrument",
                    tag,
                    *at,
                    add(*at, [0.0, 0.0, 0.22]),
                    0.16,
                )?;
                b.cx.set(
                    id,
                    Instr {
                        tag: tag.clone(),
                        func: func.clone(),
                        line: line.clone(),
                        at: *at,
                    },
                )?;
            }
        }
    }
    let _ = Level(ElementId(0));
    Ok(b.n)
}

#[cfg(test)]
mod fitting_tests {
    use super::*;

    #[test]
    fn エルボは円弧で近似され始点と終点が接点に一致する() {
        // 90°: 折れ点 (1,0,0)、接線長 0.3 → 曲率半径 0.3
        let (e0, p, e1) = ([0.7, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 0.3, 0.0]);
        let a = elbow_arc(e0, p, e1);
        assert!(a.len() >= 4, "{}", a.len());
        assert!(len(sub(a[0], e0)) < 1e-9 && len(sub(*a.last().unwrap(), e1)) < 1e-9);
        // 弧上の点は中心 (0.7,0.3,0) から半径 0.3
        for q in &a {
            assert!((len(sub(*q, [0.7, 0.3, 0.0])) - 0.3).abs() < 1e-9);
        }
        // 斜め配管(45°)も弧になる
        let u1 = unit([1.0, 1.0, 0.0]);
        let (p, e0) = ([0.0, 0.0, 0.0], [-0.2, 0.0, 0.0]);
        let a = elbow_arc(e0, p, add(p, mul(u1, 0.2)));
        assert!(a.len() >= 3);
        // ほぼ直線なら弦 1 本
        assert_eq!(elbow_arc([0.0; 3], [1.0, 0.0, 0.0], [2.0, 0.01, 0.0]).len(), 2);
    }
}
