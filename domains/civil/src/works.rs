//! 土木の構造物と付帯工(M14)。形状は testkit の `Line`・`Size`・`Section` を持つ既存の Kind にして、3D・構造・干渉・4D・数量・IFC をそのまま使う。

use daidalos_command::{CommandError, Exec};
use daidalos_core::bevy_ecs::component::Component;
use daidalos_core::components::{Kind, Name, Transform};
use daidalos_core::{Document, ElementId, bevy_ecs};
use daidalos_testkit::{Diameter, Line, Mass, Section as Sec, Size, System};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::align::elevation;
use crate::cmd::{R, fail, num, text};
use crate::{Road, road};

/// 鋼 2 主桁の連続橋。距離はどれも起点からの m。`foot` = 各下部工(橋台・橋脚)のフーチング上面の標高
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bridge {
    pub name: String,
    pub from: f64,
    pub to: f64,
    pub spans: Vec<f64>,
    pub width: f64,
    /// 主桁の中心線からのずれ(左右 ±)
    pub girder_off: f64,
    pub girder: String,
    pub pier: String,
    pub abut: String,
    pub deck_t: f64,
    pub pave_t: f64,
    pub foot: Vec<f64>,
}

/// 擁壁。`side` は +1 = 右・-1 = 左。`kind` は「L型」か「重力式」。寸法 m、土の単位体積重量 kN/m³、内部摩擦角 度、荷重 kN/m²
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RetWall {
    pub kind: String,
    pub from: f64,
    pub to: f64,
    pub side: f64,
    /// 底版の下端から天端までの高さ
    pub h: f64,
    /// 底版の幅(つま先から かかと まで)
    pub b: f64,
    /// 底版の厚さ(L 型)
    pub tb: f64,
    /// たて壁の厚さ(下端、上端)
    pub ts: f64,
    pub tt: f64,
    pub toe: f64,
    pub gamma: f64,
    pub phi: f64,
    pub mu: f64,
    /// 地盤の許容支持力 kN/m²
    pub qa: f64,
    /// 上載荷重 kN/m²
    pub q: f64,
}

/// ボックスカルバート。`at` = 道路の測点(起点から)、`w` `h` は内空、`t` は部材厚、`len` は道路を横切る延長、`invert` は内空の底の標高
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Culvert {
    pub at: f64,
    pub w: f64,
    pub h: f64,
    pub t: f64,
    pub len: f64,
    pub invert: f64,
}

/// 道路照明の計画
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Lamp {
    pub from: f64,
    pub to: f64,
    pub spacing: f64,
    pub height: f64,
    pub lumen: f64,
    pub count: usize,
    pub watt: f64,
    /// 平均路面照度 lx
    pub eav: f64,
}

// ---------------------------------------------------------------- 共通の小物

pub fn bridge_of(doc: &Document) -> Option<(ElementId, Bridge)> {
    doc.query::<(&ElementId, &Bridge)>()
        .iter()
        .max_by_key(|x| *x.0)
        .map(|(i, b)| (*i, b.clone()))
}

fn zc(r: &Road, s: f64) -> f64 {
    elevation(&r.profile, r.align.sta0 + s).unwrap_or(0.0)
}

fn ground_z(r: &Road, p: [f64; 2]) -> f64 {
    r.ground.z(p[0], p[1]).unwrap_or(0.0)
}

/// 断面の名前の寸法(mm → m)。`H-1800×500×16×36` なら `[1.8, 0.5, 0.016, 0.036]`
pub fn dims(name: &str) -> Vec<f64> {
    name.split_once('-')
        .map(|x| x.1)
        .unwrap_or("")
        .split(['×', 'x'])
        .filter_map(|t| t.trim().parse::<f64>().ok())
        .map(|v| v / 1e3)
        .collect()
}

/// H 形・箱形の断面積 m²
pub fn area(name: &str) -> f64 {
    let d = dims(name);
    match (name.chars().next(), d.len()) {
        (Some('H'), 4) => 2.0 * d[1] * d[3] + (d[0] - 2.0 * d[3]) * d[2],
        (Some('□'), 3) => d[0] * d[1] - (d[0] - 2.0 * d[2]) * (d[1] - 2.0 * d[2]),
        _ => 0.0,
    }
}

fn dist(a: [f64; 3], b: [f64; 3]) -> f64 {
    (0..3).map(|k| (b[k] - a[k]).powi(2)).sum::<f64>().sqrt()
}

fn wall(
    cx: &mut Exec,
    name: &str,
    cat: &str,
    a: [f64; 2],
    b: [f64; 2],
    base: f64,
    t: f64,
    h: f64,
) -> Result<ElementId, CommandError> {
    let id = cx.create(Some(Kind::Wall), name, cat, None)?;
    cx.set(
        id,
        Line {
            start: [a[0], a[1], base],
            end: [b[0], b[1], base],
        },
    )?;
    cx.set(id, Size([0.0, t, h]))?;
    Ok(id)
}

fn member(
    cx: &mut Exec,
    kind: Kind,
    name: &str,
    cat: &str,
    a: [f64; 3],
    b: [f64; 3],
    section: &str,
) -> Result<ElementId, CommandError> {
    let id = cx.create(Some(kind), name, cat, None)?;
    cx.set(id, Line { start: a, end: b })?;
    cx.set(id, Sec(section.into()))?;
    Ok(id)
}

fn block(
    cx: &mut Exec,
    name: &str,
    cat: &str,
    at: [f64; 3],
    rot: f64,
    size: [f64; 3],
) -> Result<ElementId, CommandError> {
    let id = cx.create(Some(Kind::Equipment), name, cat, None)?;
    cx.set(
        id,
        Transform {
            translation: at,
            rotation_z: rot,
        },
    )?;
    cx.set(id, Size(size))?;
    Ok(id)
}

/// 橋の下部工の位置: (起点からの距離, 標高(舗装の上面))
pub fn supports(b: &Bridge) -> Vec<f64> {
    let mut v = vec![b.from];
    for l in &b.spans {
        v.push(v.last().copied().unwrap_or(0.0) + l);
    }
    v
}

/// 主桁の中心線の標高(舗装 + 床版 + 桁高の半分だけ下)
pub fn girder_z(r: &Road, b: &Bridge, s: f64) -> f64 {
    let gh = dims(&b.girder).first().copied().unwrap_or(1.5);
    zc(r, s) - b.pave_t - b.deck_t - gh / 2.0
}

// ---------------------------------------------------------------- 橋

pub fn bridge(cx: &mut Exec) -> R {
    let Some(r) = road(cx.doc()) else {
        return fail("地形・線形・縦断・コリドーがそろっていません");
    };
    let n = num(cx, "spans").unwrap_or(3.0).round().max(1.0) as usize;
    let (from, to) = (
        num(cx, "from").unwrap_or(r.align.length * 0.4),
        num(cx, "to").unwrap_or(r.align.length * 0.7),
    );
    if to - from < 10.0 * n as f64 || from < 0.0 || to > r.align.length {
        return fail("from・to(起点からの m)は径間 1 つあたり 10 m 以上、線形の範囲内にしてください");
    }
    let width = num(cx, "width").unwrap_or(2.0 * (r.corridor.lane + r.corridor.shoulder) + 1.5);
    let b = Bridge {
        name: text(cx, "name").unwrap_or_else(|| "橋".into()),
        from,
        to,
        spans: vec![(to - from) / n as f64; n],
        width,
        girder_off: width / 2.0 - 1.9,
        girder: text(cx, "girder").unwrap_or_else(|| "H-1800×500×16×36".into()),
        pier: text(cx, "pier").unwrap_or_else(|| "□-1400×1400×32".into()),
        abut: "□-900×900×28".into(),
        deck_t: 0.25,
        pave_t: 0.08,
        foot: vec![],
    };
    let name = b.name.clone();
    let ss = supports(&b);
    let mut b = b;
    let (gh, off) = (dims(&b.girder)[0], b.girder_off);
    // 柱の位置・標高
    struct Sup {
        s: f64,
        th: f64,
        foot: f64,
        zg: f64,
    }
    let sup: Vec<Sup> = ss
        .iter()
        .enumerate()
        .map(|(i, &s)| {
            let (c, th) = r.align.at(s);
            let end = i == 0 || i == ss.len() - 1;
            let zg = girder_z(&r, &b, s);
            // 橋台は桁の下に 2.5 m 以上の高さを取る(地盤が桁より高い切土の場所でも逆さにならない)
            let foot = if end {
                (ground_z(&r, c) - 1.0).min(zg - gh / 2.0 - 2.5)
            } else {
                ground_z(&r, c) - 1.5
            };
            Sup { s, th, foot, zg }
        })
        .collect();
    b.foot = sup.iter().map(|x| x.foot).collect();
    let last = sup.len() - 1;
    let pt = |s: f64, o: f64, z: f64| {
        let p = r.align.point_at(s, o);
        [p[0], p[1], z]
    };
    let mut ids = Vec::new();
    for (i, x) in sup.iter().enumerate() {
        let end = i == 0 || i == last;
        let tag = if i == 0 {
            "A1".to_string()
        } else if i == last {
            "A2".into()
        } else {
            format!("P{i}")
        };
        let part = if end { "橋台" } else { "橋脚" };
        // 柱(骨組)。橋台は桁を受ける支承台
        for (k, side) in ["左", "右"].iter().enumerate() {
            let o = if k == 0 { -off } else { off };
            let top = pt(x.s, o, x.zg);
            let base = [top[0], top[1], x.foot];
            let sec = if end { &b.abut } else { &b.pier };
            let id = member(
                cx,
                Kind::Column,
                &format!("橋 {tag} {part}柱 {side}"),
                if end { "橋台" } else { "橋脚" },
                base,
                top,
                sec,
            )?;
            ids.push(id);
            // 支承(桁の下)
            block(
                cx,
                &format!("橋 {tag} 支承 {side}"),
                "支承",
                [top[0], top[1], x.zg - gh / 2.0 - 0.2],
                x.th,
                [0.6, 0.5, 0.2],
            )?;
        }
        if !end {
            member(
                cx,
                Kind::Beam,
                &format!("橋 {tag} 横梁"),
                "橋脚",
                pt(x.s, -off, x.zg),
                pt(x.s, off, x.zg),
                "H-900×400×16×28",
            )?;
        }
        // フーチング(橋脚)/ 橋台躯体(胸壁を桁の背面側に)
        let (len, thick, hh, shift) = if end {
            (
                width + 0.8,
                2.4,
                x.zg - gh / 2.0 - 0.4 - x.foot,
                if i == 0 { -2.0 } else { 2.0 },
            )
        } else {
            (7.4, 4.2, 1.5, 0.0)
        };
        let (base_z, t_) = if end { (x.foot, thick) } else { (x.foot - hh, thick) };
        let (a, c) = (
            r.align.point_at(x.s + shift, -len / 2.0),
            r.align.point_at(x.s + shift, len / 2.0),
        );
        wall(
            cx,
            &format!("橋 {tag} {}", if end { "橋台躯体" } else { "フーチング" }),
            if end { "橋台" } else { "フーチング" },
            a,
            c,
            base_z,
            t_,
            hh,
        )?;
    }
    // 主桁(骨組。連続桁)・床版・高欄
    let w_self = |len: f64| area(&b.girder) * len * 7850.0;
    let w = width;
    let dead = (w * b.deck_t * 24.5 + (w - 1.0) * b.pave_t * 22.6 + 2.0 * 0.4 * 1.1 * 24.5) / 2.0 * 1.1 * 1e3;
    let live = (10.0 * 5.5 + 3.5 * (w - 1.0 - 5.5).max(0.0)) / 2.0 * 1e3;
    for k in 0..n {
        for (g, side) in ["G1", "G2"].iter().enumerate() {
            let o = if g == 0 { -off } else { off };
            let (a, c) = (pt(sup[k].s, o, sup[k].zg), pt(sup[k + 1].s, o, sup[k + 1].zg));
            let id = member(
                cx,
                Kind::Beam,
                &format!("橋 主桁 {side}-S{}", k + 1),
                "主桁",
                a,
                c,
                &b.girder,
            )?;
            cx.set(id, Mass(w_self(dist(a, c))))?;
            cx.set(id, daidalos_struct::BeamLoad { dead, live, crane: 0.0 })?;
            cx.set(id, daidalos_testkit::Load(dead + live))?;
            // 端部: 橋台側はピン(可動・固定支承)
            cx.set(
                id,
                daidalos_struct::EndCond {
                    i: k == 0,
                    j: k == n - 1,
                },
            )?;
        }
        // 床版と高欄は 10 m ごとの板
        let (s0, s1) = (sup[k].s, sup[k + 1].s);
        let m = ((s1 - s0) / 10.0).ceil() as usize;
        for j in 0..m {
            let (p, q) = (
                s0 + (s1 - s0) * j as f64 / m as f64,
                s0 + (s1 - s0) * (j + 1) as f64 / m as f64,
            );
            let ztop = zc(&r, (p + q) / 2.0) - b.pave_t;
            let (a, c) = (r.align.point_at(p, 0.0), r.align.point_at(q, 0.0));
            wall(
                cx,
                &format!("橋 床版 S{}-{}", k + 1, j + 1),
                "床版",
                a,
                c,
                ztop - b.deck_t,
                w,
                b.deck_t,
            )?;
            for (side, o) in [("左", -(w / 2.0 - 0.2)), ("右", w / 2.0 - 0.2)] {
                wall(
                    cx,
                    &format!("橋 高欄 {side} S{}-{}", k + 1, j + 1),
                    "高欄",
                    r.align.point_at(p, o),
                    r.align.point_at(q, o),
                    ztop,
                    0.4,
                    1.1,
                )?;
            }
        }
    }
    let id = cx.create(None, &name, "橋梁", None)?;
    cx.set(id, b.clone())?;
    let msg = format!(
        "{name}: 鋼 2 主桁 {n} 径間連続(L = {:.1} m、支間 {:.1} m、幅員 {:.1} m)、橋脚 {} 基・橋台 2 基。主桁 {}、橋脚 {}。\
         荷重(1 主桁): 固定 {:.1} + 活 {:.1} kN/m。骨組解析 struct.frame → struct.check で主桁・橋脚を検定できます",
        to - from,
        b.spans[0],
        width,
        n - 1,
        b.girder,
        b.pier,
        dead / 1e3,
        live / 1e3,
    );
    Ok(json!({"message": msg, "id": id.0, "elements": ids.len()}))
}

// ---------------------------------------------------------------- 擁壁

/// 擁壁の安定計算(常時、1 m あたり、ランキン土圧の水平成分)。つま先まわりのモーメント
#[derive(Clone, Debug, PartialEq)]
pub struct Stability {
    /// 鉛直力の合計 kN/m
    pub v: f64,
    /// 土圧の合力(水平)kN/m
    pub pa: f64,
    pub mr: f64,
    pub mo: f64,
    pub fs_overturn: f64,
    pub fs_slide: f64,
    /// 合力の作用位置の偏心 m(底版中央から)
    pub e: f64,
    pub q_max: f64,
    pub q_min: f64,
    pub ok: bool,
    /// 重量の内訳: (名前, kN/m, つま先からの腕 m)
    pub parts: Vec<(String, f64, f64)>,
}

pub fn stability(w: &RetWall) -> Stability {
    const GC: f64 = 24.5;
    let ka = (std::f64::consts::FRAC_PI_4 - w.phi.to_radians() / 2.0).tan().powi(2);
    let h = w.h;
    let mut parts: Vec<(String, f64, f64)> = Vec::new();
    if w.kind == "L型" {
        let (hs, heel) = (h - w.tb, w.b - w.toe - w.ts);
        parts.push(("底版".into(), w.b * w.tb * GC, w.b / 2.0));
        parts.push(("たて壁".into(), w.ts * hs * GC, w.toe + w.ts / 2.0));
        parts.push(("かかと上の土".into(), heel * hs * w.gamma, w.b - heel / 2.0));
        parts.push(("上載荷重".into(), w.q * heel, w.b - heel / 2.0));
    } else {
        let (b, t) = (w.b, w.tt);
        parts.push((
            "堤体".into(),
            0.5 * (b + t) * h * 23.0,
            (b * b + b * t + t * t) / (3.0 * (b + t)),
        ));
        // 背面が傾いているので、傾いた面と仮想背面(鉛直)の間の土の重さも抵抗に入れる
        parts.push((
            "背面の土(くさび)".into(),
            0.5 * (b - t) * h * w.gamma,
            b - (b - t) / 3.0,
        ));
    }
    let v: f64 = parts.iter().map(|p| p.1).sum();
    let mr: f64 = parts.iter().map(|p| p.1 * p.2).sum();
    let pa = 0.5 * ka * w.gamma * h * h + ka * w.q * h;
    let mo = 0.5 * ka * w.gamma * h * h * h / 3.0 + ka * w.q * h * h / 2.0;
    let xbar = (mr - mo) / v;
    let e = w.b / 2.0 - xbar;
    let (q_max, q_min) = if e.abs() <= w.b / 6.0 {
        (v / w.b * (1.0 + 6.0 * e / w.b), v / w.b * (1.0 - 6.0 * e / w.b))
    } else {
        (2.0 * v / (3.0 * xbar.max(1e-6)), 0.0)
    };
    let (fs_overturn, fs_slide) = (mr / mo, w.mu * v / pa);
    Stability {
        v,
        pa,
        mr,
        mo,
        fs_overturn,
        fs_slide,
        e,
        q_max,
        q_min,
        ok: fs_overturn >= 1.5 && fs_slide >= 1.5 && e.abs() <= w.b / 6.0 + 1e-9 && q_max <= w.qa,
        parts,
    }
}

pub fn retwall(cx: &mut Exec) -> R {
    let Some(r) = road(cx.doc()) else {
        return fail("地形・線形・縦断・コリドーがそろっていません");
    };
    let kind = text(cx, "kind").unwrap_or_else(|| "L型".into());
    if kind != "L型" && kind != "重力式" {
        return fail("kind は L型 か 重力式 です");
    }
    let (Some(from), Some(to)) = (num(cx, "from"), num(cx, "to")) else {
        return fail("from・to(起点からの m)が必要です");
    };
    if to <= from || to > r.align.length {
        return fail("from < to で、線形の範囲内にしてください");
    }
    let side = if num(cx, "side").unwrap_or(1.0) < 0.0 {
        -1.0
    } else {
        1.0
    };
    let h = num(cx, "h").unwrap_or(if kind == "L型" { 4.0 } else { 2.5 });
    let g = |k: &str, v: f64| num(cx, k).unwrap_or(v);
    let w = if kind == "L型" {
        let tb = g("tb", 0.5);
        RetWall {
            kind: kind.clone(),
            from,
            to,
            side,
            h,
            b: g("b", 0.7 * h + 0.6),
            tb,
            ts: g("ts", 0.4),
            tt: g("ts", 0.4),
            toe: g("toe", 0.6),
            gamma: 18.0,
            phi: 30.0,
            mu: 0.6,
            qa: 250.0,
            q: 10.0,
        }
    } else {
        RetWall {
            kind: kind.clone(),
            from,
            to,
            side,
            h,
            b: g("b", 0.7 * h + 0.4),
            tb: 0.0,
            ts: g("b", 0.7 * h + 0.4),
            tt: g("tt", 0.4),
            toe: 0.0,
            gamma: 18.0,
            phi: 30.0,
            mu: 0.6,
            qa: 250.0,
            q: 10.0,
        }
    };
    let st = stability(&w);
    let e2 = r.corridor.lane + r.corridor.shoulder;
    let name = text(cx, "name").unwrap_or_else(|| format!("擁壁 {kind}"));
    let n = ((to - from) / 10.0).ceil().max(1.0) as usize;
    for j in 0..n {
        let (p, q) = (
            from + (to - from) * j as f64 / n as f64,
            from + (to - from) * (j + 1) as f64 / n as f64,
        );
        let z = zc(&r, (p + q) / 2.0) - (r.corridor.shoulder * 0.04 + r.corridor.lane * r.corridor.crossfall);
        let base = z - w.h;
        let o = |v: f64| side * v;
        let label = format!("{name} {}", j + 1);
        if kind == "L型" {
            // 外側の面が路肩の端。底版は つま先 → かかと
            let heel = w.b - w.toe - w.ts;
            let (o0, o1) = (e2 - w.ts - heel, e2 + w.toe);
            wall(
                cx,
                &format!("{label} 底版"),
                "擁壁",
                r.align.point_at(p, o((o0 + o1) / 2.0)),
                r.align.point_at(q, o((o0 + o1) / 2.0)),
                base,
                o1 - o0,
                w.tb,
            )?;
            wall(
                cx,
                &format!("{label} たて壁"),
                "擁壁",
                r.align.point_at(p, o(e2 - w.ts / 2.0)),
                r.align.point_at(q, o(e2 - w.ts / 2.0)),
                base + w.tb,
                w.ts,
                w.h - w.tb,
            )?;
        } else {
            let t = (w.b + w.tt) / 2.0;
            wall(
                cx,
                &format!("{label} 堤体"),
                "擁壁",
                r.align.point_at(p, o(e2 - t / 2.0 + w.toe)),
                r.align.point_at(q, o(e2 - t / 2.0 + w.toe)),
                base,
                t,
                w.h,
            )?;
        }
    }
    let id = cx.create(None, &name, "擁壁", None)?;
    cx.set(id, w.clone())?;
    let msg = format!(
        "{name} {} 〜 {}(L = {:.0} m、H = {h} m、B = {:.2} m): 転倒 Fs = {:.2}(≧ 1.5)、滑動 Fs = {:.2}(≧ 1.5)、e = {:.3} m(≦ B/6 = {:.3})、q_max = {:.0} kN/m²(≦ {:.0}) → {}",
        r.align.label(from),
        r.align.label(to),
        to - from,
        w.b,
        st.fs_overturn,
        st.fs_slide,
        st.e,
        w.b / 6.0,
        st.q_max,
        w.qa,
        if st.ok { "OK" } else { "NG" }
    );
    Ok(
        json!({"message": msg, "id": id.0, "ok": st.ok, "fs_overturn": st.fs_overturn, "fs_slide": st.fs_slide, "q_max": st.q_max}),
    )
}

// ---------------------------------------------------------------- 排水

/// 盛土が一番高い測点(橋の区間は除く)。カルバートの既定の位置
fn deepest_fill(r: &Road) -> f64 {
    r.sections
        .iter()
        .filter(|s| !r.bridges.iter().any(|b| s.s > b.from - 10.0 && s.s < b.to + 10.0))
        .max_by(|a, b| (a.zc - a.zg).total_cmp(&(b.zc - b.zg)))
        .map_or(0.0, |s| s.s)
}

pub fn culvert(cx: &mut Exec) -> R {
    let Some(r) = road(cx.doc()) else {
        return fail("地形・線形・縦断・コリドーがそろっていません");
    };
    let at = num(cx, "at").unwrap_or_else(|| deepest_fill(&r));
    let (w, h, t) = (
        num(cx, "w").unwrap_or(2.0),
        num(cx, "h").unwrap_or(2.0),
        num(cx, "t").unwrap_or(0.3),
    );
    let zr = zc(&r, at);
    let invert = zr - 1.5 - h - t;
    let c = Culvert {
        at,
        w,
        h,
        t,
        len: num(cx, "len").unwrap_or(2.0 * (r.corridor.lane + r.corridor.shoulder) + 2.0 * 1.5 * (zr - invert)),
        invert,
    };
    let seg = |ds: f64| {
        (
            r.align.point_at(at + ds, -c.len / 2.0),
            r.align.point_at(at + ds, c.len / 2.0),
        )
    };
    let name = text(cx, "name").unwrap_or_else(|| "ボックスカルバート".into());
    for (part, ds, base, tw, hh) in [
        ("底版", 0.0, invert - t, w + 2.0 * t, t),
        ("頂版", 0.0, invert + h, w + 2.0 * t, t),
        ("側壁 前", -(w / 2.0 + t / 2.0), invert, t, h),
        ("側壁 後", w / 2.0 + t / 2.0, invert, t, h),
    ] {
        let (a, b) = seg(ds);
        wall(cx, &format!("{name} {part}"), "カルバート", a, b, base, tw, hh)?;
    }
    let id = cx.create(None, &name, "カルバート", None)?;
    cx.set(id, c.clone())?;
    Ok(json!({"message": format!(
        "{name} {w}×{h} m(部材厚 {t} m、延長 {:.1} m)を {} に設置。内空の底 {invert:.2} m、土被り 1.5 m",
        c.len, r.align.label(at)), "id": id.0, "at": at, "invert": invert}))
}

/// 管路(排水・埋設)。道路に沿って測点ごとの直線で作る。`depth` は路面から管の上端までの深さ、`slope` は管底の勾配(‰、下流へ下がる。0 なら路面なり)
pub fn pipeline(cx: &mut Exec) -> R {
    let Some(r) = road(cx.doc()) else {
        return fail("地形・線形・縦断・コリドーがそろっていません");
    };
    let sys = text(cx, "system").unwrap_or_else(|| "雨水".into());
    let (from, to) = (num(cx, "from").unwrap_or(0.0), num(cx, "to").unwrap_or(r.align.length));
    let off = num(cx, "offset").unwrap_or(5.0);
    let dia = num(cx, "diameter").unwrap_or(300.0);
    let depth = num(cx, "depth").unwrap_or(1.2);
    let slope = num(cx, "slope").unwrap_or(0.0) / 1e3;
    let skip_bridge = cx.args().get("on_bridge").and_then(Value::as_bool) != Some(true);
    let name = text(cx, "name").unwrap_or_else(|| format!("{sys}管 φ{dia:.0}"));
    let mut cuts: Vec<f64> = r
        .align
        .stations()
        .into_iter()
        .filter(|s| *s > from && *s < to)
        .collect();
    cuts.insert(0, from);
    cuts.push(to);
    let (mut n, mut len) = (0, 0.0);
    let z_at = |s: f64| {
        if slope != 0.0 {
            zc(&r, from) - depth - dia / 2e3 - slope * (s - from)
        } else {
            zc(&r, s) - depth - dia / 2e3
        }
    };
    for w in cuts.windows(2) {
        if skip_bridge && r.bridges.iter().any(|b| w[0] < b.to - 1e-6 && w[1] > b.from + 1e-6) {
            continue;
        }
        let (a, b) = (r.align.point_at(w[0], off), r.align.point_at(w[1], off));
        let id = cx.create(Some(Kind::Pipe), &name, "埋設管", None)?;
        let (za, zb) = (z_at(w[0]), z_at(w[1]));
        cx.set(
            id,
            Line {
                start: [a[0], a[1], za],
                end: [b[0], b[1], zb],
            },
        )?;
        cx.set(id, Diameter(dia / 1e3))?;
        cx.set(id, System(sys.clone()))?;
        n += 1;
        len += dist([a[0], a[1], za], [b[0], b[1], zb]);
    }
    if n == 0 {
        return fail("管を置ける区間がありません(橋にかかる区間は除きます)");
    }
    Ok(json!({"message": format!(
        "{sys}管 φ{dia:.0}: {n} 区間・{len:.0} m(offset {off} m、土被り {depth} m{})",
        if slope != 0.0 { format!("、勾配 {:.1}‰", slope * 1e3) } else { String::new() }),
        "count": n, "length": len}))
}

// ---------------------------------------------------------------- 干渉(埋設管)

/// 障害物(橋脚・橋台・カルバート・擁壁など)の簡易形状
enum Obs {
    /// 壁(平面の線分 + 厚さ + 高さ)
    Wall {
        a: [f64; 2],
        b: [f64; 2],
        t: f64,
        z0: f64,
        z1: f64,
    },
    Col {
        c: [f64; 2],
        half: f64,
        z0: f64,
        z1: f64,
    },
}

fn seg_pt(a: [f64; 2], b: [f64; 2], p: [f64; 2]) -> f64 {
    let (d, e) = ([b[0] - a[0], b[1] - a[1]], [p[0] - a[0], p[1] - a[1]]);
    let l2 = d[0] * d[0] + d[1] * d[1];
    let t = if l2 > 0.0 {
        ((d[0] * e[0] + d[1] * e[1]) / l2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (p[0] - a[0] - t * d[0]).hypot(p[1] - a[1] - t * d[1])
}

impl Obs {
    /// 点から表面までの距離(内側は負)
    fn gap(&self, p: [f64; 3]) -> f64 {
        let (d2, z0, z1, hw) = match self {
            Obs::Wall { a, b, t, z0, z1 } => (seg_pt(*a, *b, [p[0], p[1]]), *z0, *z1, t / 2.0),
            Obs::Col { c, half, z0, z1 } => (((p[0] - c[0]).abs().max((p[1] - c[1]).abs())).max(0.0), *z0, *z1, *half),
        };
        let (dh, dz) = (d2 - hw, (z0 - p[2]).max(p[2] - z1));
        if dh <= 0.0 && dz <= 0.0 {
            dh.max(dz)
        } else {
            dh.max(0.0).hypot(dz.max(0.0))
        }
    }
}

fn obstacles(doc: &Document) -> Vec<(ElementId, Obs)> {
    let mut v = Vec::new();
    for (id, k, cat, l) in doc
        .query::<(&ElementId, &Kind, &daidalos_core::components::Category, &Line)>()
        .iter()
    {
        let c = cat.0.as_str();
        match k {
            Kind::Wall if matches!(c, "橋台" | "フーチング" | "カルバート" | "擁壁") => {
                let t = doc.get::<Size>(*id).map_or(0.5, |s| s.0[1]);
                let h = doc.get::<Size>(*id).map_or(1.0, |s| s.0[2]);
                v.push((
                    *id,
                    Obs::Wall {
                        a: [l.start[0], l.start[1]],
                        b: [l.end[0], l.end[1]],
                        t,
                        z0: l.start[2],
                        z1: l.start[2] + h,
                    },
                ));
            }
            Kind::Column if matches!(c, "橋台" | "橋脚") => {
                let half = doc
                    .get::<Sec>(*id)
                    .map_or(0.5, |s| dims(&s.0).first().copied().unwrap_or(1.0) / 2.0);
                v.push((
                    *id,
                    Obs::Col {
                        c: [l.start[0], l.start[1]],
                        half,
                        z0: l.start[2].min(l.end[2]),
                        z1: l.start[2].max(l.end[2]),
                    },
                ));
            }
            _ => {}
        }
    }
    v
}

#[derive(Clone, Debug, PartialEq)]
pub struct UHit {
    pub a: String,
    pub b: String,
    /// 管の外面と相手の表面の離隔 m(負 = 食い込み)
    pub gap: f64,
    pub at: [f64; 3],
}

fn seg_seg(p: [f64; 3], q: [f64; 3], r: [f64; 3], s: [f64; 3]) -> f64 {
    // 離れた 2 線分の最短距離(標本化。管は長さ 20 m 以下なので 0.25 m 刻みで足りる)
    let n = (dist(p, q).max(dist(r, s)) / 0.25).ceil().max(1.0) as usize;
    let at = |a: [f64; 3], b: [f64; 3], t: f64| [0, 1, 2].map(|k| a[k] + (b[k] - a[k]) * t);
    // 粗い標本 → 近傍を細かく
    let mut best = (f64::INFINITY, 0.0, 0.0);
    for i in 0..=n {
        for j in 0..=n {
            let (u, v) = (i as f64 / n as f64, j as f64 / n as f64);
            let d = dist(at(p, q, u), at(r, s, v));
            if d < best.0 {
                best = (d, u, v);
            }
        }
    }
    best.0
}

/// 埋設管どうし(別の系統)と、管 × 構造物の離隔。`clearance` 未満を返す。管の外面で測る
pub fn utility_clashes(doc: &Document, clearance: f64) -> Vec<UHit> {
    let mut pipes: Vec<(ElementId, String, String, Line, f64)> = doc
        .query::<(&ElementId, &Kind, &Name, &Line, &Diameter, &System)>()
        .iter()
        .filter(|(_, k, ..)| **k == Kind::Pipe)
        .map(|(i, _, n, l, d, s)| (*i, n.0.clone(), s.0.clone(), *l, d.0 / 2.0))
        .collect();
    pipes.sort_by_key(|p| p.0);
    let obs = obstacles(doc);
    let nm = |i: ElementId| doc.get::<Name>(i).map_or(i.to_string(), |n| n.0.clone());
    let mut out = Vec::new();
    for (i, a) in pipes.iter().enumerate() {
        for b in &pipes[i + 1..] {
            if a.2 == b.2 {
                continue;
            }
            let g = seg_seg(a.3.start, a.3.end, b.3.start, b.3.end) - a.4 - b.4;
            if g < clearance {
                let at = [0, 1, 2].map(|k| (a.3.start[k] + a.3.end[k] + b.3.start[k] + b.3.end[k]) / 4.0);
                out.push(UHit {
                    a: format!("{}({})", a.1, a.2),
                    b: format!("{}({})", b.1, b.2),
                    gap: g,
                    at,
                });
            }
        }
        let n = (dist(a.3.start, a.3.end) / 0.25).ceil().max(1.0) as usize;
        for (id, o) in &obs {
            let mut best = (f64::INFINITY, [0.0; 3]);
            for k in 0..=n {
                let t = k as f64 / n as f64;
                let p = [0, 1, 2].map(|c| a.3.start[c] + (a.3.end[c] - a.3.start[c]) * t);
                let g = o.gap(p) - a.4;
                if g < best.0 {
                    best = (g, p);
                }
            }
            if best.0 < clearance {
                out.push(UHit {
                    a: format!("{}({})", a.1, a.2),
                    b: nm(*id),
                    gap: best.0,
                    at: best.1,
                });
            }
        }
    }
    // 同じ組(管の系統 × 相手)は一番近い 1 件だけ
    out.sort_by(|x, y| (&x.a, &x.b).cmp(&(&y.a, &y.b)).then(x.gap.total_cmp(&y.gap)));
    out.dedup_by(|y, x| x.a == y.a && x.b == y.b);
    out
}

pub fn clash(cx: &mut Exec) -> R {
    let clr = num(cx, "clearance").unwrap_or(0.3);
    let v = utility_clashes(cx.doc(), clr);
    let worst = v.iter().map(|h| h.gap).fold(f64::INFINITY, f64::min);
    let list: Vec<String> = v
        .iter()
        .take(6)
        .map(|h| format!("{} × {} 離隔 {:.2} m", h.a, h.b, h.gap))
        .collect();
    Ok(json!({"message": format!(
        "埋設管の干渉・離隔不足(離隔 {clr} m 未満): {} 件{}",
        v.len(),
        if v.is_empty() { String::new() } else { format!("(最小 {worst:.2} m。{})", list.join(" / ")) }),
        "count": v.len(),
        "hits": v.iter().map(|h| json!({"a": h.a, "b": h.b, "gap": h.gap, "at": h.at})).collect::<Vec<_>>()}))
}

// ---------------------------------------------------------------- 道路照明

pub fn lamp(cx: &mut Exec) -> R {
    let Some(r) = road(cx.doc()) else {
        return fail("地形・線形・縦断・コリドーがそろっていません");
    };
    let (from, to) = (num(cx, "from").unwrap_or(0.0), num(cx, "to").unwrap_or(r.align.length));
    let spacing = num(cx, "spacing").unwrap_or(30.0).max(5.0);
    let height = num(cx, "height").unwrap_or(10.0);
    let lumen = num(cx, "lumen").unwrap_or(14000.0);
    let watt = num(cx, "watt").unwrap_or(100.0);
    let off = r.corridor.lane + r.corridor.shoulder + 0.8;
    let width = 2.0 * (r.corridor.lane + r.corridor.shoulder);
    let (mut n, mut s) = (0usize, from);
    while s <= to + 1e-6 {
        let side = if n % 2 == 0 { 1.0 } else { -1.0 };
        let p = r.align.point_at(s, side * off);
        let z = zc(&r, s) - 0.15;
        let (_, th) = r.align.at(s);
        block(
            cx,
            &format!("道路照明 LP{}", n + 1),
            "照明",
            [p[0], p[1], z],
            th,
            [0.3, 0.3, height],
        )?;
        n += 1;
        s += spacing;
    }
    // 千鳥配置: 1 灯あたりの受け持ち面積 = (間隔 / 2) × 幅員。照明率 0.35、保守率 0.75
    let eav = lumen * 0.35 * 0.75 / (spacing / 2.0 * width);
    let l = Lamp {
        from,
        to,
        spacing,
        height,
        lumen,
        count: n,
        watt,
        eav,
    };
    let id = cx.create(None, "道路照明", "照明", None)?;
    cx.set(id, l)?;
    Ok(json!({"message": format!(
        "道路照明: {n} 基(千鳥、間隔 {spacing} m、高さ {height} m、{lumen:.0} lm / {watt:.0} W)。平均路面照度 {eav:.1} lx(目安 10 lx 以上: {})、電力 {:.1} kW",
        if eav >= 10.0 { "OK" } else { "NG" }, n as f64 * watt / 1e3), "count": n, "eav": eav, "kw": n as f64 * watt / 1e3}))
}

// ---------------------------------------------------------------- 土工・舗装の要素(4D と数量用)

pub fn earth(cx: &mut Exec) -> R {
    let Some(r) = road(cx.doc()) else {
        return fail("地形・線形・縦断・コリドーがそろっていません");
    };
    let step = num(cx, "step").unwrap_or(40.0).max(10.0);
    let w = 2.0 * (r.corridor.lane + r.corridor.shoulder) + 4.0;
    let mut n = 0;
    let mut s = 0.0;
    while s < r.align.length - 1e-6 {
        let e = (s + step).min(r.align.length);
        if r.bridges.iter().any(|b| s >= b.from - 1e-6 && e <= b.to + 1e-6) {
            s = e;
            continue;
        }
        // 区間の切土・盛土の差引で名前を決め、地盤と計画高の間を箱で表す
        let (mut cut, mut fill) = (0.0, 0.0);
        let mut dz = 0.0;
        let mut m = 0;
        for sc in r.sections.iter().filter(|x| x.s >= s - 1e-6 && x.s <= e + 1e-6) {
            cut += sc.cut;
            fill += sc.fill;
            dz += sc.zg - sc.zc;
            m += 1;
        }
        let dz = dz / m.max(1) as f64;
        let (kind, h, base) = if cut > fill {
            ("切土", dz.abs().max(0.3), zc(&r, (s + e) / 2.0))
        } else {
            ("盛土", dz.abs().max(0.3), zc(&r, (s + e) / 2.0) - dz.abs().max(0.3))
        };
        wall(
            cx,
            &format!("土工 {kind} {}〜{}", r.align.label(s), r.align.label(e)),
            "土工",
            r.align.point_at(s, 0.0),
            r.align.point_at(e, 0.0),
            base,
            w,
            h,
        )?;
        n += 1;
        s = e;
    }
    Ok(json!({"message": format!("土工の区間 {n} 個を作成(4D の工程と数量に使う)"), "count": n}))
}

pub fn pave(cx: &mut Exec) -> R {
    let Some(r) = road(cx.doc()) else {
        return fail("地形・線形・縦断・コリドーがそろっていません");
    };
    let step = num(cx, "step").unwrap_or(40.0).max(10.0);
    let t: f64 = r.corridor.layers.iter().map(|l| l.1).sum();
    let w = 2.0 * (r.corridor.lane + r.corridor.shoulder);
    let (mut n, mut s) = (0, 0.0);
    while s < r.align.length - 1e-6 {
        let e = (s + step).min(r.align.length);
        if !r.bridges.iter().any(|b| s >= b.from - 1e-6 && e <= b.to + 1e-6) {
            wall(
                cx,
                &format!("舗装 {}〜{}", r.align.label(s), r.align.label(e)),
                "舗装",
                r.align.point_at(s, 0.0),
                r.align.point_at(e, 0.0),
                zc(&r, (s + e) / 2.0) - t,
                w,
                t,
            )?;
            n += 1;
        }
        s = e;
    }
    Ok(json!({"message": format!("舗装の区間 {n} 個を作成(合計厚 {:.0} cm)", t * 100.0), "count": n}))
}

/// 重機を置く(干渉・クレーンの検討用)。位置は起点からの測点と道路中心からのずれ
pub fn machine(cx: &mut Exec) -> R {
    let Some(r) = road(cx.doc()) else {
        return fail("地形・線形・縦断・コリドーがそろっていません");
    };
    let at = num(cx, "at").unwrap_or(0.0);
    let off = num(cx, "offset").unwrap_or(0.0);
    let name = text(cx, "name").unwrap_or_else(|| "重機 バックホウ".into());
    let size = [
        num(cx, "w").unwrap_or(2.8),
        num(cx, "l").unwrap_or(7.0),
        num(cx, "h").unwrap_or(3.0),
    ];
    let p = r.align.point_at(at, off);
    let (_, th) = r.align.at(at);
    let z = ground_z(&r, p);
    let id = block(cx, &name, "重機", [p[0], p[1], z], th, size)?;
    cx.set(id, Mass(num(cx, "mass_t").unwrap_or(20.0) * 1e3))?;
    Ok(json!({"message": format!("{name} を {} に配置", r.align.label(at)), "id": id.0}))
}

// ---------------------------------------------------------------- 出来形の合成点群

/// 橋脚・橋台の柱を実測したつもりの合成点群(PLY)を書く。一部の柱を設計から少しずらす
pub fn asbuilt(cx: &mut Exec) -> R {
    let path = text(cx, "path").unwrap_or_else(|| {
        std::env::temp_dir()
            .join("daidalos-civil-asbuilt.ply")
            .to_string_lossy()
            .into()
    });
    let seed = num(cx, "seed").unwrap_or(7.0) as u64;
    let mut cols: Vec<(ElementId, [f64; 2], f64, f64, f64)> = cx
        .doc()
        .query::<(&ElementId, &Kind, &Name, &Line)>()
        .iter()
        .filter(|(_, k, n, _)| **k == Kind::Column && n.0.starts_with("橋 "))
        .map(|(i, _, _, l)| {
            let side = cx
                .doc()
                .get::<Sec>(*i)
                .map_or(1.0, |s| dims(&s.0).first().copied().unwrap_or(1.0));
            (
                *i,
                [l.start[0], l.start[1]],
                side,
                (l.end[2] - l.start[2]).abs(),
                l.start[2].min(l.end[2]),
            )
        })
        .collect();
    if cols.is_empty() {
        return fail("橋脚・橋台の柱がありません(先に civil.bridge)");
    }
    cols.sort_by_key(|c| c.0);
    // 柱ごとの実際のずれ(m): ほとんどは 10 mm 以内、2 本だけ許容を超える
    let shifts: Vec<[f64; 2]> = (0..cols.len())
        .map(|i| match i {
            2 => [0.045, -0.02],
            5 => [-0.012, 0.062],
            _ => [0.004 * ((i % 3) as f64 - 1.0), 0.003 * ((i % 2) as f64)],
        })
        .collect();
    let mut cloud = daidalos_pointcloud::Cloud::default();
    for (i, c) in cols.iter().enumerate() {
        let one = daidalos_pointcloud::synthetic::scan(&[(c.1, c.2, c.3)], &|_| shifts[i], 1.5, seed + i as u64);
        for (p, rgb) in one.pts.iter().zip(&one.rgb) {
            cloud.pts.push([p[0], p[1], p[2] + c.4]);
            cloud.rgb.push(*rgb);
        }
    }
    daidalos_pointcloud::io::write_ply(&cloud, &path).map_err(CommandError::Failed)?;
    Ok(json!({"message": format!(
        "出来形の合成点群を書き出しました({} 本の柱、{} 点、一部の柱は設計から意図的にずらしてある)→ {path}。pc.import → pc.fit → pc.compare で設計と比べます",
        cols.len(), cloud.pts.len()), "path": path, "count": cloud.pts.len()}))
}
