//! 橋梁一般図・配筋図・擁壁構造図・排水構造図(M14)。

use daidalos_core::Document;
use daidalos_view::Item;

use crate::Road;
use crate::sheets::{BLUE, BROWN, CONC, GRAY, GREEN, INK_C, LIGHT, P, RED, S, sys_color, zc};
use crate::works::{self, Stability, dims, stability};

fn no_data(title: &str, no: &str, msg: &str) -> Vec<Item> {
    let mut s = S::new(1.0);
    s.tl(INK_C, [0.0, 0.0], 5.0, msg);
    s.frame(title, no, "NONE")
}

fn name_of(i: usize, n: usize) -> String {
    if i == 0 {
        "A1".into()
    } else if i == n {
        "A2".into()
    } else {
        format!("P{i}")
    }
}

/// 橋梁一般図: 側面図(1:300)・平面図・断面図(1:100)・構造諸元
pub fn bridge(doc: &Document, r: &Road) -> Vec<Item> {
    let Some(b) = r.bridges.first() else {
        return no_data("橋梁一般図", "C-05", "橋梁がありません(civil.bridge)");
    };
    let mut s = S::new(0.3).road(r);
    let t = s.t;
    let gh = dims(&b.girder).first().copied().unwrap_or(1.8);
    let sup = works::supports(b);
    let foot_min = b.foot.iter().cloned().fold(f64::INFINITY, f64::min) - 2.0;
    let l = b.to - b.from;
    let xy = |x: f64, z: f64| [x - b.from, z - foot_min];
    let zg = |x: f64| zc(r, x) - b.pave_t - b.deck_t - gh;
    // 地盤線
    let n = (l / 2.0).ceil() as usize + 20;
    let gpts: Vec<P> = (0..=n)
        .map(|i| {
            let x = b.from - 20.0 + (l + 40.0) * i as f64 / n as f64;
            let p = r.align.at(x.clamp(0.0, r.align.length)).0;
            xy(x, r.ground.z(p[0], p[1]).unwrap_or(foot_min))
        })
        .collect();
    let mut ring = gpts.clone();
    ring.push(xy(b.to + 20.0, foot_min - 1.0));
    ring.push(xy(b.from - 20.0, foot_min - 1.0));
    s.fill([0.85, 0.8, 0.7, 0.8], ring);
    s.poly(BROWN, &gpts, 0.4);
    // 桁・床版・舗装
    let top: Vec<P> = (0..=n.min(60))
        .map(|i| {
            xy(
                b.from + l * i as f64 / n.min(60) as f64,
                zc(r, b.from + l * i as f64 / n.min(60) as f64),
            )
        })
        .collect();
    let deck_b: Vec<P> = (0..=n.min(60))
        .map(|i| {
            let x = b.from + l * i as f64 / n.min(60) as f64;
            xy(x, zc(r, x) - b.pave_t - b.deck_t)
        })
        .collect();
    let girder_b: Vec<P> = (0..=n.min(60))
        .map(|i| {
            xy(
                b.from + l * i as f64 / n.min(60) as f64,
                zg(b.from + l * i as f64 / n.min(60) as f64) - gh / 2.0,
            )
        })
        .collect();
    let mut ring = deck_b.clone();
    ring.extend(girder_b.iter().rev());
    s.fill([0.62, 0.7, 0.85, 1.0], ring);
    let mut ring = top.clone();
    ring.extend(deck_b.iter().rev());
    s.fill(CONC, ring);
    s.poly(INK_C, &top, 0.5);
    s.poly(INK_C, &deck_b, 0.25);
    s.poly(INK_C, &girder_b, 0.5);
    // 高欄
    let ph: Vec<P> = top.iter().map(|p| [p[0], p[1] + 1.1]).collect();
    s.poly(INK_C, &ph, 0.3);
    // 下部工
    for (i, x) in sup.iter().enumerate() {
        let end = i == 0 || i == b.spans.len();
        let foot = b.foot[i];
        let zb = zg(*x) - gh / 2.0 - 0.2;
        let (w, fw, fh) = if end { (2.4, 2.4, 0.0) } else { (1.4, 4.2, 1.5) };
        let sh = if i == 0 {
            -2.0
        } else if end {
            2.0
        } else {
            0.0
        };
        let cx = x + sh;
        if end {
            s.fill(
                CONC,
                vec![
                    xy(cx - w / 2.0, foot),
                    xy(cx + w / 2.0, foot),
                    xy(cx + w / 2.0, zb),
                    xy(cx - w / 2.0, zb),
                ],
            );
            s.rect(INK_C, xy(cx - w / 2.0, foot), xy(cx + w / 2.0, zb), 0.4);
        } else {
            s.fill(
                [0.7, 0.74, 0.8, 1.0],
                vec![
                    xy(cx - w / 2.0, foot),
                    xy(cx + w / 2.0, foot),
                    xy(cx + w / 2.0, zb),
                    xy(cx - w / 2.0, zb),
                ],
            );
            s.rect(INK_C, xy(cx - w / 2.0, foot), xy(cx + w / 2.0, zb), 0.4);
            s.fill(
                CONC,
                vec![
                    xy(cx - fw / 2.0, foot - fh),
                    xy(cx + fw / 2.0, foot - fh),
                    xy(cx + fw / 2.0, foot),
                    xy(cx - fw / 2.0, foot),
                ],
            );
            s.rect(INK_C, xy(cx - fw / 2.0, foot - fh), xy(cx + fw / 2.0, foot), 0.4);
            s.dim_v(
                xy(*x, foot)[1],
                xy(*x, zb)[1],
                xy(cx + fw / 2.0 + 3.0, 0.0)[0],
                &format!("H={:.2}", zb - foot),
            );
        }
        s.rect(INK_C, xy(x - 0.3, zb), xy(x + 0.3, zb + 0.2), 0.3);
        s.tx(
            BLUE,
            [xy(*x, 0.0)[0], xy(0.0, zc(r, *x) + 5.0)[1]],
            3.5,
            &name_of(i, b.spans.len()),
        );
        s.ln(GRAY, xy(*x, foot_min), xy(*x, zc(r, *x) + 3.5), 0.15);
        s.tx(
            INK_C,
            [xy(*x, 0.0)[0], xy(0.0, foot - fh - 1.4)[1]],
            2.4,
            &format!("EL {:.2}", foot - fh),
        );
        s.tx(
            INK_C,
            [xy(*x, 0.0)[0], xy(0.0, zc(r, *x) + 3.0)[1]],
            2.4,
            &format!("FH {:.2}", zc(r, *x)),
        );
    }
    let ytop = xy(0.0, zc(r, b.from).max(zc(r, b.to)) + 7.5)[1];
    for w in sup.windows(2) {
        s.dim_h(w[0] - b.from, w[1] - b.from, ytop, &format!("{:.2}", w[1] - w[0]));
    }
    s.dim_h(0.0, l, ytop + 8.0 * t, &format!("橋長 L = {l:.2} m"));
    s.tl(
        INK_C,
        [0.0, ytop + 22.0 * t],
        5.0,
        &format!("{} 側面図(S = 1:300)", b.name),
    );
    // 平面図
    let py = -40.0 * t - b.width;
    let pl = |x: f64, o: f64| [x - b.from, py + o];
    s.fill(
        [0.9, 0.9, 0.92, 1.0],
        vec![
            pl(b.from, -b.width / 2.0),
            pl(b.to, -b.width / 2.0),
            pl(b.to, b.width / 2.0),
            pl(b.from, b.width / 2.0),
        ],
    );
    s.rect(INK_C, pl(b.from, -b.width / 2.0), pl(b.to, b.width / 2.0), 0.5);
    for og in [-b.girder_off, b.girder_off] {
        s.ln(BLUE, pl(b.from, og), pl(b.to, og), 0.6);
    }
    for (i, x) in sup.iter().enumerate() {
        s.ln(INK_C, pl(*x, -b.width / 2.0 - 1.5), pl(*x, b.width / 2.0 + 1.5), 0.6);
        s.tx(BLUE, pl(*x, b.width / 2.0 + 4.0), 3.0, &name_of(i, b.spans.len()));
        for og in [-b.girder_off, b.girder_off] {
            s.rect(INK_C, pl(x - 0.3, og - 0.25), pl(x + 0.3, og + 0.25), 0.3);
        }
    }
    s.dim_v(
        py - b.girder_off,
        py + b.girder_off,
        l + 3.0,
        &format!("{:.2}", 2.0 * b.girder_off),
    );
    s.dim_v(
        py - b.width / 2.0,
        py + b.width / 2.0,
        l + 12.0,
        &format!("幅員 {:.2}", b.width),
    );
    s.tl(INK_C, [0.0, py + b.width / 2.0 + 24.0 * t], 5.0, "平面図(S = 1:300)");
    // 断面図(1:100 = 3 倍)
    let k = 3.0;
    let ox = l + 30.0;
    let oy = py;
    let sx = |o: f64, z: f64| [ox + o * k, oy + z * k];
    let w2 = b.width / 2.0;
    let (pt, dt) = (b.pave_t, b.deck_t);
    s.fill(
        [0.25, 0.25, 0.28, 1.0],
        vec![
            sx(-w2 + 0.5, pt),
            sx(w2 - 0.5, pt),
            sx(w2 - 0.5, 0.0),
            sx(-w2 + 0.5, 0.0),
        ],
    );
    s.fill(CONC, vec![sx(-w2, 0.0), sx(w2, 0.0), sx(w2, -dt), sx(-w2, -dt)]);
    s.ring(INK_C, &[sx(-w2, 0.0), sx(w2, 0.0), sx(w2, -dt), sx(-w2, -dt)], 0.4);
    for og in [-b.girder_off, b.girder_off] {
        let fb = dims(&b.girder);
        let (bw, tw, tf) = (
            fb.get(1).copied().unwrap_or(0.5),
            fb.get(2).copied().unwrap_or(0.016),
            fb.get(3).copied().unwrap_or(0.036),
        );
        let y0 = -dt - gh;
        let pts = [
            [og - bw / 2.0, -dt],
            [og + bw / 2.0, -dt],
            [og + bw / 2.0, -dt - tf],
            [og + tw / 2.0, -dt - tf],
            [og + tw / 2.0, y0 + tf],
            [og + bw / 2.0, y0 + tf],
            [og + bw / 2.0, y0],
            [og - bw / 2.0, y0],
            [og - bw / 2.0, y0 + tf],
            [og - tw / 2.0, y0 + tf],
            [og - tw / 2.0, -dt - tf],
            [og - bw / 2.0, -dt - tf],
        ]
        .map(|p| sx(p[0], p[1]));
        s.fill([0.62, 0.7, 0.85, 1.0], pts.to_vec());
        s.ring(INK_C, &pts, 0.4);
    }
    for o in [-w2, w2 - 0.4] {
        s.rect(INK_C, sx(o, pt), sx(o + 0.4, pt + 1.1), 0.4);
    }
    s.dim_h(
        sx(-w2, 0.0)[0],
        sx(w2, 0.0)[0],
        sx(0.0, 3.0)[1],
        &format!("{:.2}", b.width),
    );
    s.dim_h(
        sx(-b.girder_off, 0.0)[0],
        sx(b.girder_off, 0.0)[0],
        sx(0.0, -dt - gh - 1.2)[1],
        &format!("{:.2}", 2.0 * b.girder_off),
    );
    s.dim_v(
        sx(0.0, -dt - gh)[1],
        sx(0.0, 0.0)[1],
        sx(w2 + 0.8, 0.0)[0],
        &format!("桁高 {gh:.2}+床版 {dt:.2}"),
    );
    s.tx(INK_C, sx(0.0, pt + 4.4), 3.0, "横断面(S = 1:100)");
    s.tl(
        GRAY,
        sx(-w2, -dt - gh - 3.2),
        2.4,
        &format!(
            "主桁 {} / 床版 RC t={:.0} mm / 舗装 t={:.0} mm / 高欄 400×1100",
            b.girder,
            dt * 1e3,
            pt * 1e3
        ),
    );
    // 構造諸元と検定
    let mut chk: Vec<(String, f64)> = doc
        .query::<(&daidalos_core::components::Category, &daidalos_struct::Check)>()
        .iter()
        .filter(|(c, _)| matches!(c.0.as_str(), "主桁" | "橋脚" | "橋台"))
        .map(|(c, k)| (c.0.clone(), k.ratio))
        .collect();
    chk.sort_by(|a, b| a.0.cmp(&b.0));
    let worst = |cat: &str| {
        chk.iter()
            .filter(|c| c.0 == cat)
            .map(|c| c.1)
            .fold(None, |a: Option<f64>, v| Some(a.map_or(v, |x| x.max(v))))
            .map_or("未検定(struct.frame → struct.check)".to_string(), |v| {
                format!("{v:.2} {}", if v <= 1.0 { "OK" } else { "NG" })
            })
    };
    let rows = vec![
        vec!["構造諸元".to_string(), "".into()],
        vec!["形式".into(), format!("鋼 2 主桁 {} 径間連続", b.spans.len())],
        vec![
            "橋長 / 支間".into(),
            format!(
                "{l:.1} m / {}",
                b.spans
                    .iter()
                    .map(|x| format!("{x:.1}"))
                    .collect::<Vec<_>>()
                    .join(" + ")
            ),
        ],
        vec![
            "幅員".into(),
            format!("{:.2} m(車道 2×{:.2} + 路肩・地覆)", b.width, r.corridor.lane),
        ],
        vec!["主桁".into(), b.girder.clone()],
        vec!["橋脚(鋼製)".into(), b.pier.clone()],
        vec!["活荷重".into(), "B 活荷重(p1 = 10・p2 = 3.5 kN/m²)".into()],
        vec!["主桁の検定比".into(), worst("主桁")],
        vec!["橋脚の検定比".into(), worst("橋脚")],
        vec!["橋台柱の検定比".into(), worst("橋台")],
    ];
    s.table([0.0, py - b.width - 14.0 * t], &[34.0, 110.0], 7.0, &rows, 2.8);
    s.frame("橋梁一般図", "C-05", "1:300 / 1:100")
}

/// 配筋図(主要部): 床版の部分断面と高欄、鉄筋表
pub fn rebar(_doc: &Document, r: &Road) -> Vec<Item> {
    let Some(b) = r.bridges.first() else {
        return no_data("配筋図", "C-06", "橋梁がありません(civil.bridge)");
    };
    let mut s = S::new(0.02).road(r);
    let t = s.t;
    let w = 3.0;
    let dt = b.deck_t;
    let cover = 0.04;
    // 床版の断面(橋軸方向から見る): 主筋は紙面の左右(橋軸直角方向)、配力筋は点
    let p = |x: f64, y: f64| [x, y];
    s.fill(CONC, vec![p(0.0, 0.0), p(w, 0.0), p(w, dt), p(0.0, dt)]);
    s.rect(INK_C, p(0.0, 0.0), p(w, dt), 0.5);
    let (yb, yt) = (cover + 0.0095, dt - cover - 0.0095);
    s.ln(RED, p(0.03, yb), p(w - 0.03, yb), 0.9);
    s.ln(RED, p(0.03, yt), p(w - 0.03, yt), 0.9);
    let mut x = 0.1;
    while x < w - 0.05 {
        for y in [yb + 0.0175, yt - 0.0175] {
            s.circle(RED, p(x, y), 0.35, 0.2);
        }
        x += 0.25;
    }
    s.dim_v(0.0, dt, -0.25, &format!("t = {:.0}", dt * 1e3));
    s.dim_v(0.0, cover, w + 0.2, &format!("かぶり {:.0}", cover * 1e3));
    s.dim_h(0.1, 0.35, dt + 0.12, "@250");
    s.dim_h(0.5, 0.5 + 0.125 * 3.0, -0.18, "@125 × 3");
    s.tl(RED, p(w + 0.25, yt + 0.12), 2.6, "上側 主鉄筋 D19 @125(橋軸直角方向)");
    s.tl(RED, p(w + 0.25, dt / 2.0), 2.6, "配力鉄筋 D16 @250(橋軸方向、上下)");
    s.tl(RED, p(w + 0.25, yb - 0.12), 2.6, "下側 主鉄筋 D19 @125");
    s.tl(INK_C, p(0.0, dt + 0.5), 5.0, "床版 配筋図(部分、S = 1:20)");
    // 高欄の断面(同縮尺)
    let hx = w + 4.6;
    let (hw, hh) = (0.4, 1.1);
    s.fill(CONC, vec![p(hx, 0.0), p(hx + hw, 0.0), p(hx + hw, hh), p(hx, hh)]);
    s.rect(INK_C, p(hx, 0.0), p(hx + hw, hh), 0.5);
    for x in [hx + 0.06, hx + hw - 0.06] {
        s.ln(RED, p(x, 0.05), p(x, hh - 0.05), 0.8);
    }
    for y in [0.15, 0.45, 0.75, 1.0] {
        for x in [hx + 0.06, hx + hw - 0.06] {
            s.circle(RED, p(x, y), 0.3, 0.2);
        }
    }
    s.tl(INK_C, p(hx - 0.2, hh + 0.5), 5.0, "高欄 配筋図");
    s.tl(RED, p(hx + hw + 0.15, 0.9), 2.6, "主筋 D13 @200");
    s.tl(RED, p(hx + hw + 0.15, 0.5), 2.6, "配力筋 D13 × 4 段");
    s.dim_h(hx, hx + hw, -0.18, "400");
    s.dim_v(0.0, hh, hx - 0.25, "1100");
    // 鉄筋表(橋全体)
    let l = b.to - b.from;
    let wt = |d: u32| match d {
        13 => 0.995,
        16 => 1.56,
        _ => 2.25,
    };
    let items = [
        ("A", "床版 主鉄筋(上・下)", 19u32, 2.0 * l / 0.125, b.width - 0.08),
        ("B", "床版 配力鉄筋(上・下)", 16, 2.0 * b.width / 0.25, l),
        ("C", "高欄 主筋", 13, 2.0 * l / 0.2, 1.5),
        ("D", "高欄 配力筋", 13, 2.0 * 4.0, l),
    ];
    let mut rows = vec![
        ["符号", "部位", "径", "本数", "1 本の長さ m", "総延長 m", "質量 kg"]
            .map(String::from)
            .to_vec(),
    ];
    let mut total = 0.0;
    for (k, name, d, n, len) in items {
        let m = n.ceil() * len * wt(d);
        total += m;
        rows.push(vec![
            k.into(),
            name.into(),
            format!("D{d}"),
            format!("{:.0}", n.ceil()),
            format!("{len:.2}"),
            format!("{:.0}", n.ceil() * len),
            format!("{m:.0}"),
        ]);
    }
    rows.push(vec![
        "計".into(),
        "".into(),
        "".into(),
        "".into(),
        "".into(),
        "".into(),
        format!("{total:.0}"),
    ]);
    s.tl(INK_C, p(0.0, -1.0), 5.0, &format!("鉄筋表(橋長 {l:.1} m 全体、SD345)"));
    s.table(
        p(0.0, -1.0 - 8.0 * t),
        &[12.0 * 1.0, 60.0, 14.0, 20.0, 30.0, 26.0, 24.0],
        7.0,
        &rows,
        2.8,
    );
    s.frame("配筋図(床版・高欄)", "C-06", "1:20")
}

fn wall_section(s: &mut S, w: &crate::RetWall, ox: f64, st: &Stability) {
    let p = |x: f64, y: f64| [ox + x, y];
    let h = w.h;
    // 前面の地盤(根入れ 0.6 m)と背面の盛土
    let top = if w.kind == "L型" { p(w.b, h) } else { p(w.tt, h) };
    s.fill(
        [0.85, 0.8, 0.7, 1.0],
        vec![
            p(-2.5, -0.5),
            p(w.b + 3.5, -0.5),
            p(w.b + 3.5, h),
            top,
            p(w.b, 0.0),
            p(-2.5, 0.0),
        ],
    );
    s.fill(
        [0.88, 0.84, 0.74, 1.0],
        vec![p(-2.5, 0.0), p(0.0, 0.0), p(0.0, 0.6), p(-2.5, 0.6)],
    );
    s.poly(BROWN, &[p(-2.5, 0.6), p(0.0, 0.6)], 0.4);
    let outline: Vec<P> = if w.kind == "L型" {
        vec![
            p(0.0, 0.0),
            p(w.b, 0.0),
            p(w.b, w.tb),
            p(w.toe + w.ts, w.tb),
            p(w.toe + w.ts, h),
            p(w.toe, h),
            p(w.toe, w.tb),
            p(0.0, w.tb),
        ]
    } else {
        vec![p(0.0, 0.0), p(w.b, 0.0), p(w.tt, h), p(0.0, h)]
    };
    s.fill(CONC, outline.clone());
    s.ring(INK_C, &outline, 0.5);
    s.fill(
        [0.7, 0.7, 0.72, 1.0],
        vec![p(-0.2, -0.2), p(w.b + 0.2, -0.2), p(w.b + 0.2, 0.0), p(-0.2, 0.0)],
    );
    s.tl(GRAY, p(w.b + 0.3, -0.1), 2.2, "基礎砕石 t=200");
    // 水抜き孔、鉄筋
    s.circle(INK_C, p(w.toe + w.ts / 2.0, 0.9 + w.tb - 0.5), 1.8, 0.3);
    s.tl(INK_C, p(-2.4, 1.0), 2.2, "水抜き孔 φ75 @3000");
    if w.kind == "L型" {
        s.ln(
            RED,
            p(w.toe + w.ts - 0.07, w.tb + 0.05),
            p(w.toe + w.ts - 0.07, h - 0.1),
            0.8,
        );
        s.ln(RED, p(w.toe + 0.07, w.tb + 0.05), p(w.toe + 0.07, h - 0.1), 0.5);
        s.ln(RED, p(0.07, 0.07), p(w.b - 0.07, 0.07), 0.8);
        s.ln(RED, p(0.07, w.tb - 0.07), p(w.b - 0.07, w.tb - 0.07), 0.5);
        s.tl(RED, p(w.b + 0.3, h * 0.8), 2.2, "たて壁 主筋 D19 @250(背面側)");
        s.tl(
            RED,
            p(w.b + 0.3, h * 0.8 - 0.35),
            2.2,
            "底版 主筋 D19 @250、配力筋 D13 @250",
        );
    }
    // 土圧
    let ka = (std::f64::consts::FRAC_PI_4 - w.phi.to_radians() / 2.0).tan().powi(2);
    let pmax = ka * w.gamma * h;
    let sc = 0.02;
    let (x0, x1) = (w.b + 3.0, w.b + 3.0 + pmax * sc);
    s.fill([0.97, 0.8, 0.8, 0.6], vec![p(x0, 0.0), p(x0, h), p(x1, 0.0)]);
    s.ln(RED, p(x0, h), p(x1, 0.0), 0.5);
    s.tx(
        RED,
        p(x0 + 0.2, h + 0.35),
        2.4,
        &format!("土圧 Pa = {:.1} kN/m(Ka = {ka:.3})", st.pa),
    );
    s.tx(RED, p(w.b - w.toe, h + 0.9), 2.4, &format!("上載 q = {:.0} kN/m²", w.q));
    for k in 0..4 {
        let x = w.toe + w.ts + 0.3 + k as f64 * 0.5;
        s.ln(GRAY, p(x, h + 0.55), p(x, h + 0.05), 0.4);
    }
    // 寸法
    s.dim_v(0.0, h, ox - 0.6, &format!("H = {h:.2}"));
    s.dim_h(ox, ox + w.b, -0.6, &format!("B = {:.2}", w.b));
    if w.kind == "L型" {
        s.dim_h(ox, ox + w.toe, -1.1, &format!("{:.2}", w.toe));
        s.dim_h(ox + w.toe, ox + w.toe + w.ts, -1.1, &format!("{:.2}", w.ts));
        s.dim_h(ox + w.toe + w.ts, ox + w.b, -1.1, &format!("{:.2}", w.b - w.toe - w.ts));
        s.dim_v(0.0, w.tb, ox + w.b + 1.6, &format!("{:.2}", w.tb));
    } else {
        s.dim_h(ox, ox + w.tt, h + 0.35, &format!("{:.2}", w.tt));
    }
    s.tl(
        INK_C,
        p(-2.4, h + 2.0),
        5.0,
        &format!(
            "擁壁({}) 標準断面  S = 1:50  {}",
            w.kind,
            if w.side > 0.0 { "右側" } else { "左側" }
        ),
    );
}

/// 擁壁構造図: 断面と安定計算表
pub fn wall(r: &Road) -> Vec<Item> {
    if r.walls.is_empty() {
        return no_data("擁壁構造図", "C-07", "擁壁がありません(civil.wall)");
    }
    let mut s = S::new(0.05).road(r);
    let t = s.t;
    let mut ox = 0.0;
    for w in &r.walls {
        let st = stability(w);
        wall_section(&mut s, w, ox, &st);
        let rows = vec![
            vec![
                "安定計算(常時)".to_string(),
                "計算値".into(),
                "基準".into(),
                "判定".into(),
            ],
            vec![
                "転倒 Fs".into(),
                format!("{:.2}", st.fs_overturn),
                "≧ 1.5".into(),
                ok(st.fs_overturn >= 1.5),
            ],
            vec![
                "滑動 Fs (μ = ".to_string() + &format!("{:.2})", w.mu),
                format!("{:.2}", st.fs_slide),
                "≧ 1.5".into(),
                ok(st.fs_slide >= 1.5),
            ],
            vec![
                "偏心 e m".into(),
                format!("{:.3}", st.e),
                format!("≦ B/6 = {:.3}", w.b / 6.0),
                ok(st.e.abs() <= w.b / 6.0),
            ],
            vec![
                "最大地盤反力 kN/m²".into(),
                format!("{:.1}", st.q_max),
                format!("≦ {:.0}", w.qa),
                ok(st.q_max <= w.qa),
            ],
            vec!["Σ鉛直力 kN/m".into(), format!("{:.1}", st.v), "".into(), "".into()],
            vec![
                "抵抗モーメント kNm/m".into(),
                format!("{:.1}", st.mr),
                "".into(),
                "".into(),
            ],
            vec![
                "転倒モーメント kNm/m".into(),
                format!("{:.1}", st.mo),
                "".into(),
                "".into(),
            ],
            vec![
                "区間".into(),
                format!("{} 〜 {}", r.align.label(w.from), r.align.label(w.to)),
                "".into(),
                "".into(),
            ],
        ];
        s.table([ox - 2.4, -3.0], &[58.0, 40.0, 40.0, 14.0], 6.5, &rows, 2.6);
        let mut y = -3.0 - 9.0 * 6.5 * t - 0.4;
        s.tl(INK_C, [ox - 2.4, y], 2.6, "荷重の内訳(つま先まわり、kN/m・腕 m)");
        for (n, v, x) in &st.parts {
            y -= 0.35;
            s.tl(INK_C, [ox - 2.4, y], 2.4, &format!("{n}  W = {v:.1}  x = {x:.2}"));
        }
        ox += w.b + 22.0;
    }
    s.frame("擁壁構造図", "C-07", "1:50")
}

fn ok(b: bool) -> String {
    if b { "OK" } else { "NG" }.into()
}

/// 排水構造図: 側溝・ボックスカルバート・管路縦断(紙の mm で描く。側溝 1:20、カルバート 1:50 と 1:100、管路縦断は横 1:500・縦 1:100)
pub fn drain(doc: &Document, r: &Road) -> Vec<Item> {
    use daidalos_core::components::Kind;
    use daidalos_testkit::{Diameter, Line, System};
    let mut s = S::new(1.0).road(r);
    // 1 U 型側溝(1 m = 50 mm)
    let k = 50.0;
    let d = r.corridor.ditch.max(0.3);
    let (wt, bt, dp) = (0.1, 0.1, 0.45);
    let p = |x: f64, y: f64| [x * k, y * k];
    let outer = vec![
        p(-wt, -bt),
        p(d + wt, -bt),
        p(d + wt, dp),
        p(d, dp),
        p(d, 0.0),
        p(0.0, 0.0),
        p(0.0, dp),
        p(-wt, dp),
    ];
    s.fill(CONC, outer.clone());
    s.ring(INK_C, &outer, 0.5);
    s.ln(INK_C, p(-wt - 0.1, dp), p(d + wt + 0.1, dp), 0.7);
    s.fill(
        [0.7, 0.7, 0.72, 1.0],
        vec![
            p(-wt - 0.1, -bt - 0.1),
            p(d + wt + 0.1, -bt - 0.1),
            p(d + wt + 0.1, -bt),
            p(-wt - 0.1, -bt),
        ],
    );
    s.dim_h(0.0, d * k, -bt * k - 12.0, &format!("内幅 {:.0}", d * 1e3));
    s.dim_v(0.0, dp * k, (d + wt + 0.25) * k, "深さ 450");
    s.tl(
        INK_C,
        [-6.0, dp * k + 28.0],
        4.5,
        &format!("U 型側溝 {:.0}(S = 1:20)", d * 1e3),
    );
    s.tl(
        GRAY,
        [-6.0, dp * k + 20.0],
        2.6,
        "壁厚 100・底版 100、蓋 グレーチング T-14",
    );
    s.tl(GRAY, [-6.0, dp * k + 14.0], 2.6, "基礎砕石 t=100、継目 目地 10 mm");
    // 2 ボックスカルバート断面(1 m = 20 mm)と、道路を横切る方向の断面(1 m = 10 mm)
    let cul = doc.query::<&works::Culvert>().iter().next().cloned();
    let ox = 95.0;
    if let Some(c) = &cul {
        let k = 20.0;
        let q = |x: f64, y: f64| [ox + x * k, y * k];
        let (w, h, tt) = (c.w, c.h, c.t);
        s.fill_hole(
            CONC,
            vec![q(-tt, -tt), q(w + tt, -tt), q(w + tt, h + tt), q(-tt, h + tt)],
            vec![q(0.0, 0.0), q(0.0, h), q(w, h), q(w, 0.0)],
        );
        s.rect(INK_C, q(-tt, -tt), q(w + tt, h + tt), 0.5);
        s.rect(INK_C, q(0.0, 0.0), q(w, h), 0.5);
        s.rect(RED, q(-tt + 0.06, -tt + 0.06), q(w + tt - 0.06, h + tt - 0.06), 0.7);
        s.dim_h(
            q(0.0, 0.0)[0],
            q(w, 0.0)[0],
            q(0.0, -tt)[1] - 10.0,
            &format!("内幅 {:.0}", w * 1e3),
        );
        s.dim_v(
            q(0.0, 0.0)[1],
            q(0.0, h)[1],
            q(-tt, 0.0)[0] - 8.0,
            &format!("内高 {:.0}", h * 1e3),
        );
        s.tl(
            INK_C,
            [q(-tt, 0.0)[0] - 10.0, q(0.0, h + tt)[1] + 28.0],
            4.5,
            &format!("ボックスカルバート {:.1}×{:.1}(S = 1:50)", w, h),
        );
        let tx = q(w + tt, 0.0)[0] + 8.0;
        s.tl(RED, [tx, q(0.0, h * 0.7)[1]], 2.6, "主鉄筋 D16 @150(内外 2 段)");
        s.tl(RED, [tx, q(0.0, h * 0.7)[1] - 6.0], 2.6, "配力筋 D13 @250、かぶり 50");
        s.tl(
            GRAY,
            [tx, q(0.0, h * 0.7)[1] - 12.0],
            2.6,
            &format!("部材厚 {:.0}、内空底 EL {:.2}", tt * 1e3, c.invert),
        );
        let lx = ox + 225.0;
        let zr = zc(r, c.at);
        let z0 = c.invert - tt - 1.0;
        let m = |x: f64, z: f64| [lx + x * 10.0, (z - z0) * 10.0];
        let half = c.len / 2.0 + 4.0;
        if let Some(sc) = r
            .sections
            .iter()
            .min_by(|a, b| (a.s - c.at).abs().total_cmp(&(b.s - c.at).abs()))
        {
            let g: Vec<P> = sc
                .ground
                .iter()
                .filter(|p| p[0].abs() <= half)
                .map(|p| m(p[0], p[1]))
                .collect();
            let dsg: Vec<P> = sc
                .design
                .iter()
                .filter(|p| p[0].abs() <= half)
                .map(|p| m(p[0], p[1]))
                .collect();
            let mut ring = dsg.clone();
            ring.extend(g.iter().rev());
            s.fill([0.8, 0.9, 0.8, 0.8], ring);
            s.poly(BROWN, &g, 0.4);
            s.poly(RED, &dsg, 0.7);
        }
        let x0 = -c.len / 2.0;
        s.fill_hole(
            CONC,
            vec![
                m(x0, c.invert - tt),
                m(-x0, c.invert - tt),
                m(-x0, c.invert + h + tt),
                m(x0, c.invert + h + tt),
            ],
            vec![
                m(x0, c.invert),
                m(x0, c.invert + h),
                m(-x0, c.invert + h),
                m(-x0, c.invert),
            ],
        );
        s.rect(INK_C, m(x0, c.invert - tt), m(-x0, c.invert + h + tt), 0.5);
        s.dim_v(
            m(0.0, c.invert + h + tt)[1],
            m(0.0, zr)[1],
            m(x0, 0.0)[0] - 8.0,
            &format!("土被り {:.2}", zr - (c.invert + h + tt)),
        );
        s.dim_h(
            m(x0, 0.0)[0],
            m(-x0, 0.0)[0],
            m(0.0, c.invert - tt)[1] - 10.0,
            &format!("延長 {:.1} m", c.len),
        );
        s.tl(
            INK_C,
            [m(x0, 0.0)[0], m(0.0, zr)[1] + 28.0],
            4.5,
            &format!("カルバート縦断(道路横断方向、{}、S = 1:100)", r.align.label(c.at)),
        );
    } else {
        s.tl(GRAY, [ox, 2.0], 3.0, "ボックスカルバートなし(civil.culvert)");
    }
    // 3 管路縦断図
    let mut pipes: Vec<(f64, f64, f64, f64, f64, String)> = Vec::new();
    for (kd, l, dia, sys) in doc
        .query::<(&Kind, &Line, &Diameter, &System)>()
        .iter()
        .map(|(k, l, d, s)| (*k, *l, d.0, s.0.clone()))
    {
        if kd != Kind::Pipe {
            continue;
        }
        let st = |p: [f64; 3]| {
            (0..=(r.align.length * 2.0) as usize)
                .map(|i| i as f64 / 2.0)
                .min_by(|a, b| {
                    let (pa, pb) = (r.align.at(*a).0, r.align.at(*b).0);
                    (pa[0] - p[0])
                        .hypot(pa[1] - p[1])
                        .total_cmp(&(pb[0] - p[0]).hypot(pb[1] - p[1]))
                })
                .unwrap_or(0.0)
        };
        pipes.push((st(l.start), st(l.end), l.start[2], l.end[2], dia, sys));
    }
    let rain: Vec<_> = pipes.iter().filter(|p| p.5 == "雨水").cloned().collect();
    let (a, b) = if rain.is_empty() {
        (0.0, r.align.length)
    } else {
        (
            rain.iter().map(|p| p.0.min(p.1)).fold(f64::INFINITY, f64::min) - 30.0,
            rain.iter().map(|p| p.0.max(p.1)).fold(0.0, f64::max) + 30.0,
        )
    };
    let (a, b) = (a.max(0.0), b.min(r.align.length));
    let zlo = {
        let mut m = f64::INFINITY;
        for p in pipes.iter().filter(|p| p.0.max(p.1) >= a && p.0.min(p.1) <= b) {
            m = m.min(p.2.min(p.3) - p.4);
        }
        for sc in r.sections.iter().filter(|x| x.s >= a && x.s <= b) {
            m = m.min(sc.zg);
        }
        (m - 1.0).floor()
    };
    let top = r
        .sections
        .iter()
        .filter(|x| x.s >= a && x.s <= b)
        .map(|x| x.zc)
        .fold(zlo, f64::max);
    let sy = -60.0 - (top - zlo) * 10.0;
    let hx = |x: f64| (x - a) * 2.0;
    let zy = |z: f64| sy + (z - zlo) * 10.0;
    let secs: Vec<_> = r
        .sections
        .iter()
        .filter(|x| x.s >= a - 1e-6 && x.s <= b + 1e-6)
        .collect();
    let gd: Vec<P> = secs.iter().map(|x| [hx(x.s), zy(x.zg)]).collect();
    let fh: Vec<P> = secs.iter().map(|x| [hx(x.s), zy(x.zc)]).collect();
    s.poly(BROWN, &gd, 0.5);
    s.poly(RED, &fh, 0.6);
    s.tl(
        BROWN,
        [hx(a) + 2.0, gd.first().map_or(sy, |p| p[1]) - 5.0],
        2.6,
        "地盤線",
    );
    s.tl(
        RED,
        [hx(a) + 2.0, fh.first().map_or(sy, |p| p[1]) + 4.0],
        2.6,
        "計画高(路面)",
    );
    for (s0, s1, z0, z1, dia, sys) in &pipes {
        if s0.max(*s1) < a || s0.min(*s1) > b || (s1 - s0).abs() < 1e-9 {
            continue;
        }
        // 表示範囲 [a, b] からはみ出す分は切って、端の高さは線形に補う
        let zat = |s: f64| z0 + (z1 - z0) * (s - s0) / (s1 - s0);
        let (c0, c1) = (s0.clamp(a, b), s1.clamp(a, b));
        let (s0, s1, z0, z1) = (&c0, &c1, &zat(c0), &zat(c1));
        let c = sys_color(sys);
        if sys == "雨水" {
            let (za0, za1) = (z0 - dia / 2.0, z1 - dia / 2.0);
            s.fill(
                [c[0], c[1], c[2], 0.5],
                vec![
                    [hx(*s0), zy(za0)],
                    [hx(*s1), zy(za1)],
                    [hx(*s1), zy(za1 + dia)],
                    [hx(*s0), zy(za0 + dia)],
                ],
            );
            s.ln(c, [hx(*s0), zy(za0)], [hx(*s1), zy(za1)], 0.6);
            s.ln(c, [hx(*s0), zy(za0 + dia)], [hx(*s1), zy(za1 + dia)], 0.6);
        } else {
            s.ln(c, [hx(*s0), zy(*z0)], [hx(*s1), zy(*z1)], 0.8);
        }
    }
    if let (Some(f), Some(l)) = (rain.first(), rain.last()) {
        let len = (l.1 - f.0).abs();
        let (zf, zl) = (f.2 - f.4 / 2.0, l.3 - l.4 / 2.0);
        s.tx(
            GREEN,
            [(hx(f.0) + hx(l.1)) / 2.0, zy(zf.max(zl)) + 18.0],
            3.0,
            &format!(
                "雨水管 φ{:.0}  L = {len:.1} m  勾配 {:.1}‰",
                f.4 * 1e3,
                (zf - zl) / len.max(1e-9) * 1e3
            ),
        );
        for (x, zi) in [(f.0, f.2 - f.4), (l.1, l.3 - l.4)] {
            let xx = hx(x);
            s.rect(GREEN, [xx - 2.5, zy(zi) - 3.0], [xx + 2.5, zy(zc(r, x))], 0.6);
            s.tx(
                GREEN,
                [xx, zy(zc(r, x)) + 5.0],
                2.6,
                &format!("MH {}", r.align.label(x)),
            );
        }
    }
    for (i, (c, n)) in [
        ("ガス", "ガス管"),
        ("上水", "上水管"),
        ("下水", "下水管"),
        ("雨水", "雨水管"),
    ]
    .iter()
    .enumerate()
    {
        let x = hx(a) + i as f64 * 36.0;
        s.ln(sys_color(c), [x, zy(zlo) - 10.0], [x + 14.0, zy(zlo) - 10.0], 0.9);
        s.tl(INK_C, [x + 16.0, zy(zlo) - 10.0], 2.6, n);
    }
    // 表(測点・地盤高・計画高・管底高・土被り)
    let rows_y = zy(zlo) - 18.0;
    for (i, n) in ["測点", "地盤高", "計画高", "管底高(雨水)", "土被り"]
        .iter()
        .enumerate()
    {
        s.tl(INK_C, [hx(a) - 34.0, rows_y - (i as f64 + 0.5) * 7.0], 2.6, n);
        s.ln(
            GRAY,
            [hx(a) - 36.0, rows_y - i as f64 * 7.0],
            [hx(b) + 6.0, rows_y - i as f64 * 7.0],
            0.15,
        );
    }
    s.ln(GRAY, [hx(a) - 36.0, rows_y - 35.0], [hx(b) + 6.0, rows_y - 35.0], 0.15);
    for sc in &secs {
        let inv = rain
            .iter()
            .find(|p| sc.s >= p.0.min(p.1) - 1e-6 && sc.s <= p.0.max(p.1) + 1e-6)
            .map(|p| {
                let u = (sc.s - p.0) / (p.1 - p.0).abs().max(1e-9) * (p.1 - p.0).signum();
                (p.2 + (p.3 - p.2) * u - p.4 / 2.0, p.4)
            });
        let cells = [
            sc.label.clone(),
            format!("{:.2}", sc.zg),
            format!("{:.2}", sc.zc),
            inv.map_or("-".into(), |v| format!("{:.2}", v.0)),
            inv.map_or("-".into(), |v| format!("{:.2}", sc.zc - (v.0 + v.1))),
        ];
        for (i, c) in cells.iter().enumerate() {
            s.tx(INK_C, [hx(sc.s), rows_y - (i as f64 + 0.5) * 7.0], 2.2, c);
        }
        s.ln(LIGHT, [hx(sc.s), rows_y], [hx(sc.s), rows_y - 35.0], 0.1);
    }
    s.tl(
        INK_C,
        [hx(a) - 34.0, zy(top) + 14.0],
        4.5,
        "管路縦断図(H 1:500、V 1:100)",
    );
    s.frame("排水構造図", "C-08", "1:20 / 1:50 / 1:100 / 1:500")
}
