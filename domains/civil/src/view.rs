//! 土木ワークスペースの図: 平面図(TIN の段彩・等高線・線形・測点)+ 縦断図 + 横断図 + マスカーブを 1 枚に並べる。
//! 座標は平面の m。縦断・横断・マスカーブは平面図の下と右に置く(縦横の倍率は図ごとに違い、図の中に書く)。

use daidalos_view::{Anchor, Drawing, Item};
use serde_json::{Value, json};

use crate::{Road, road};

/// 図面の墨(配色の「ink」に置き換わる色)
fn ink() -> [f32; 4] {
    daidalos_view::rgb(daidalos_view::plan::INK)
}
const MUTE: [f32; 4] = [0.42, 0.45, 0.5, 1.0];
const ALIGN: [f32; 4] = [0.85, 0.12, 0.1, 1.0];
const CUT: [f32; 4] = [0.93, 0.5, 0.2, 0.55];
const FILL: [f32; 4] = [0.25, 0.65, 0.35, 0.55];

/// 標高の段彩(低 = 緑、高 = 茶)。0〜1
fn band(t: f64) -> [f32; 4] {
    let stops = [
        [0.78, 0.9, 0.72],
        [0.93, 0.93, 0.74],
        [0.9, 0.82, 0.62],
        [0.82, 0.7, 0.56],
    ];
    let t = (t.clamp(0.0, 0.999) * 8.0).floor() / 8.0 * 3.0;
    let (i, f) = (t.floor() as usize, t.fract() as f32);
    let (a, b) = (stops[i], stops[(i + 1).min(3)]);
    [
        a[0] + (b[0] - a[0]) * f,
        a[1] + (b[1] - a[1]) * f,
        a[2] + (b[2] - a[2]) * f,
        1.0,
    ]
}

fn poly(d: &mut Drawing, c: [f32; 4], pts: &[[f64; 2]], w: f64) {
    for s in pts.windows(2) {
        d.line(None, c, s[0], s[1], w);
    }
}

/// 縦断・コリドーがまだない間の平面図: 地形(段彩・等高線)と、あれば線形(測点・主要点・IP)
fn partial_sheet(doc: &daidalos_core::Document) -> Option<Vec<Item>> {
    let ground = crate::ground(doc).map(|g| crate::tin::Surface::new(&g.1));
    let built = crate::alignment(doc).and_then(|a| crate::align::build(&a.1).ok().map(|b| (a.1, b)));
    let (lo, hi) = match (&ground, &built) {
        (Some(g), _) => g.bounds(),
        (None, Some((a, _))) => a.ips.iter().fold(([f64::MAX; 2], [f64::MIN; 2]), |(l, h), p| {
            ([l[0].min(p.x), l[1].min(p.y)], [h[0].max(p.x), h[1].max(p.y)])
        }),
        _ => return None,
    };
    let u = ((hi[0] - lo[0]).max(hi[1] - lo[1]) / 60.0).max(0.5);
    let mut d = Drawing::default();
    if let Some(g) = &ground {
        terrain_styled(&mut d, g, &ground_style(doc), u);
    }
    earthwork_map(doc, &mut d, u);
    if let Some((a, b)) = &built {
        poly(&mut d, ALIGN, &b.polyline(2.0), 0.3 * u);
        for (k, s) in b.stations().into_iter().enumerate() {
            d.line(None, ink(), b.point_at(s, -2.5 * u), b.point_at(s, 2.5 * u), 0.1 * u);
            if k % 5 == 0 {
                d.text(ink(), b.point_at(s, 5.0 * u), 1.1 * u, &b.label(s), Anchor::Center);
            }
        }
        for k in &b.keys {
            d.circle(None, ALIGN, k.p, 0.5 * u, 0.15 * u);
            d.text(ALIGN, b.point_at(k.s, 9.0 * u), 1.1 * u, &k.name, Anchor::Center);
        }
        for (i, ip) in a.ips.iter().enumerate() {
            d.text(MUTE, [ip.x, ip.y + 2.0 * u], 1.0 * u, &format!("IP{i}"), Anchor::Center);
        }
    }
    for it in &mut d.items {
        if let daidalos_view::Shape::Text { size, .. } = &mut it.shape {
            *size *= 1.5;
        }
    }
    Some(d.items)
}

pub fn sheet(doc: &daidalos_core::Document) -> Option<Vec<Item>> {
    let Some(r) = road(doc) else { return partial_sheet(doc) };
    let mut d = Drawing::default();
    let (lo, hi) = r.ground.bounds();
    let w = hi[0] - lo[0];
    // 左に平面図、右に上から 縦断図・(横断図 + マスカーブ)
    let wc = r.align.length.max(w * 0.8);
    let u = ((w + wc) / 115.0).max(0.5); // 文字の高さの基準(m)
    plan(&mut d, &r, u, lo, hi);
    earthwork_map(doc, &mut d, u);
    let x0 = hi[0] + 12.0 * u;
    let prof_bottom = profile(&mut d, &r, u, [x0, hi[1] - 2.0 * u], wc * 0.27, wc);
    let y2 = prof_bottom - 14.0 * u;
    cross(&mut d, &r, u, [x0, y2], wc * 0.46);
    mass(&mut d, &r, u, [x0 + wc * 0.54, y2], wc * 0.46, wc * 0.3);
    // 文字は線より一回り大きく(全体を 1 枚に縮めて見るので、そろえると読めない)
    for it in &mut d.items {
        if let daidalos_view::Shape::Text { size, .. } = &mut it.shape {
            *size *= 1.5;
        }
    }
    Some(d.items)
}

/// サーフェスの表示: 面(標高・勾配・斜面方向・三角網)と等高線(主曲線は太く、標高のラベルつき)
pub fn terrain_styled(d: &mut Drawing, g: &crate::tin::Surface, st: &crate::SurfaceStyle, u: f64) {
    use daidalos_view::colormap::{ColorScale, Palette};
    let (z0, z1) = g.z_range();
    let slope_scale = ColorScale::new(Palette::Turbo, 0.0, 12.0, "勾配", "°");
    let aspect_scale = ColorScale::new(Palette::Jet, 0.0, 360.0, "斜面方向", "°");
    for t in &g.tin.triangles {
        let p = t.map(|i| g.tin.points[i as usize]);
        let poly = vec![p.iter().map(|q| [q[0], q[1]]).collect()];
        let color = match st.mode.as_str() {
            "none" => None,
            "triangles" => Some([0.96, 0.97, 0.98, 1.0]),
            "slope" | "aspect" => {
                let (gx, gy) = gradient(&p);
                Some(if st.mode == "slope" {
                    slope_scale.color(gx.hypot(gy).atan().to_degrees())
                } else {
                    aspect_scale.color((-gy).atan2(-gx).to_degrees().rem_euclid(360.0))
                })
            }
            _ => Some(band(((p[0][2] + p[1][2] + p[2][2]) / 3.0 - z0) / (z1 - z0).max(1e-9))),
        };
        if let Some(c) = color {
            d.fill(None, c, poly);
        }
    }
    if st.mode == "triangles" {
        for t in &g.tin.triangles {
            let p = t.map(|i| g.tin.points[i as usize]);
            for e in 0..3 {
                d.line(
                    None,
                    [0.45, 0.5, 0.55, 1.0],
                    [p[e][0], p[e][1]],
                    [p[(e + 1) % 3][0], p[(e + 1) % 3][1]],
                    0.03 * u,
                );
            }
        }
    }
    if !st.contours {
        return;
    }
    let mut label_n = 0;
    for l in crate::contour::lines(&g.tin, st) {
        let (col, w) = if l.major {
            ([0.55, 0.42, 0.3, 1.0], 0.14 * u)
        } else {
            ([0.7, 0.6, 0.5, 1.0], 0.06 * u)
        };
        let n = l.pts.len();
        for i in 0..if l.closed { n } else { n - 1 } {
            d.line(None, col, l.pts[i], l.pts[(i + 1) % n], w);
        }
        if st.labels && l.major && label_n < 400 && crate::contour::length(&l.pts, l.closed) > 12.0 * u {
            label_n += 1;
            d.text(
                [0.4, 0.28, 0.15, 1.0],
                l.pts[n / 2],
                0.9 * u,
                &format!("{:.0}", l.z),
                Anchor::Center,
            );
        }
    }
}

/// 三角形の面の勾配ベクトル (dz/dx, dz/dy)
pub fn gradient(p: &[[f64; 3]; 3]) -> (f64, f64) {
    let (ax, ay, az) = (p[1][0] - p[0][0], p[1][1] - p[0][1], p[1][2] - p[0][2]);
    let (bx, by, bz) = (p[2][0] - p[0][0], p[2][1] - p[0][1], p[2][2] - p[0][2]);
    let d = ax * by - ay * bx;
    if d.abs() < 1e-12 {
        return (0.0, 0.0);
    }
    ((az * by - bz * ay) / d, (ax * bz - bx * az) / d)
}

fn plan(d: &mut Drawing, r: &Road, u: f64, lo: [f64; 2], hi: [f64; 2]) {
    terrain_styled(d, &r.ground, &r.style, u);
    // 切土・盛土の範囲(法尻の間)
    let strip = |side: usize| -> Vec<[f64; 2]> {
        r.sections
            .iter()
            .map(|s| {
                r.align.point_at(
                    s.s,
                    if side == 0 {
                        s.design[0][0]
                    } else {
                        s.design[s.design.len() - 1][0]
                    },
                )
            })
            .collect()
    };
    let (l, rt) = (strip(0), strip(1));
    for i in 0..r.sections.len() - 1 {
        let mid =
            (r.sections[i].cut + r.sections[i + 1].cut) / 2.0 - (r.sections[i].fill + r.sections[i + 1].fill) / 2.0;
        let c = if mid > 0.0 { CUT } else { FILL };
        d.fill(None, c, vec![vec![l[i], l[i + 1], rt[i + 1], rt[i]]]);
    }
    poly(d, [0.3, 0.3, 0.3, 1.0], &l, 0.1 * u);
    poly(d, [0.3, 0.3, 0.3, 1.0], &rt, 0.1 * u);
    // 線形
    let line = r.align.polyline(2.0);
    poly(d, ALIGN, &line, 0.3 * u);
    // 測点(ピッチごとの横線、5 つごとに No.)
    for (k, s) in r.align.stations().into_iter().enumerate() {
        let (a, b) = (r.align.point_at(s, -2.5 * u), r.align.point_at(s, 2.5 * u));
        d.line(None, ink(), a, b, 0.1 * u);
        if k % 5 == 0 || s == r.align.length {
            let p = r.align.point_at(s, 5.0 * u);
            d.text(ink(), p, 1.1 * u, &r.align.label(s), Anchor::Center);
        }
    }
    // 主要点
    for k in &r.align.keys {
        d.circle(None, ALIGN, k.p, 0.5 * u, 0.15 * u);
        let o = if k.name.starts_with(['B', 'T', 'S']) && k.name != "BP" {
            -1.0
        } else {
            1.0
        };
        let p = r.align.point_at(k.s, o * 9.0 * u);
        d.text(
            ALIGN,
            p,
            1.1 * u,
            &format!("{} {}", k.name, r.align.label(k.s)),
            Anchor::Center,
        );
    }
    // 横断図の位置
    let at = r.corridor.cross_at;
    d.line(
        None,
        [0.1, 0.3, 0.8, 1.0],
        r.align.point_at(at, -30.0),
        r.align.point_at(at, 30.0),
        0.2 * u,
    );
    d.text(
        ink(),
        [lo[0], hi[1] + 4.0 * u],
        1.6 * u,
        "平面図(段彩・等高線 1 m、赤 = 線形、橙 = 切土、緑 = 盛土)",
        Anchor::Left,
    );
}

/// 縦断図。戻り値は図の下端の y
fn profile(d: &mut Drawing, r: &Road, u: f64, org: [f64; 2], h: f64, w: f64) -> f64 {
    let sta: Vec<f64> = (0..=(r.align.length / 2.0).ceil() as usize)
        .map(|i| (i as f64 * 2.0).min(r.align.length))
        .collect();
    let ground: Vec<(f64, f64)> = sta
        .iter()
        .filter_map(|&s| {
            let p = r.align.at(s).0;
            r.ground.z(p[0], p[1]).map(|z| (s, z))
        })
        .collect();
    let design: Vec<(f64, f64)> = sta
        .iter()
        .filter_map(|&s| crate::align::elevation(&r.profile, r.align.sta0 + s).map(|z| (s, z)))
        .collect();
    let all: Vec<f64> = ground.iter().chain(&design).map(|x| x.1).collect();
    let (zmin, zmax) = (
        (all.iter().cloned().fold(f64::INFINITY, f64::min) - 1.0).floor(),
        (all.iter().cloned().fold(f64::NEG_INFINITY, f64::max) + 1.0).ceil(),
    );
    let ve = h / (zmax - zmin);
    let (x0, ytop) = (org[0], org[1]);
    let ybase = ytop - h; // 標高 zmin の y
    let xy = |s: f64, z: f64| [x0 + s, ybase + (z - zmin) * ve];
    d.text(
        ink(),
        [x0, ytop + 3.0 * u],
        1.6 * u,
        &format!("縦断図 H = 1 : 1  V = 1 : {:.2}(縦 {:.1} 倍)", 1.0 / ve, ve),
        Anchor::Left,
    );
    let mut z = zmin;
    while z <= zmax + 1e-9 {
        d.line(None, [0.82, 0.84, 0.87, 1.0], xy(0.0, z), xy(w, z), 0.05 * u);
        d.text(
            MUTE,
            [x0 - 1.0 * u, xy(0.0, z)[1]],
            1.0 * u,
            &format!("{z:.0}"),
            Anchor::Center,
        );
        z += ((zmax - zmin) / 5.0).max(1.0).round();
    }
    // 切土・盛土の塗り(地盤と計画の間)
    for k in 0..ground.len().min(design.len()) - 1 {
        let (g0, g1, d0, d1) = (ground[k], ground[k + 1], design[k], design[k + 1]);
        let c = if (g0.1 + g1.1) > (d0.1 + d1.1) { CUT } else { FILL };
        d.fill(
            None,
            c,
            vec![vec![xy(g0.0, g0.1), xy(g1.0, g1.1), xy(d1.0, d1.1), xy(d0.0, d0.1)]],
        );
    }
    poly(
        d,
        ink(),
        &ground.iter().map(|g| xy(g.0, g.1)).collect::<Vec<_>>(),
        0.15 * u,
    );
    poly(
        d,
        ALIGN,
        &design.iter().map(|g| xy(g.0, g.1)).collect::<Vec<_>>(),
        0.3 * u,
    );
    for p in &r.profile.pvis {
        let s = p.sta - r.align.sta0;
        if s > r.align.length + 1e-6 {
            continue;
        }
        let pt = xy(s, p.z);
        d.circle(None, ALIGN, pt, 0.8 * u, 0.2 * u);
        d.text(
            ALIGN,
            [pt[0], pt[1] + 2.2 * u],
            1.0 * u,
            &format!("PVI EL {:.2}", p.z),
            Anchor::Center,
        );
    }
    // 勾配
    for (a, b, g) in crate::align::grades(&r.profile) {
        let (sa, sb) = (a - r.align.sta0, b - r.align.sta0);
        let zm = (crate::align::elevation(&r.profile, (a + b) / 2.0).unwrap_or(zmin) - zmin) * ve;
        d.text(
            ALIGN,
            [x0 + (sa + sb) / 2.0, ybase + zm - 3.0 * u],
            1.0 * u,
            &format!("i = {g:+.2}%  L = {:.1} m", b - a),
            Anchor::Center,
        );
    }
    // 下の表: 測点・地盤高・計画高・切盛
    let rows = ["測点", "地盤高", "計画高", "切盛"];
    let rh = 2.0 * u;
    for (i, name) in rows.iter().enumerate() {
        let y = ybase - 2.0 * u - (i as f64 + 0.5) * rh;
        d.text(MUTE, [x0 - 1.0 * u, y], 1.0 * u, name, Anchor::Left);
        d.line(
            None,
            [0.8, 0.82, 0.85, 1.0],
            [x0, y - rh / 2.0],
            [x0 + w, y - rh / 2.0],
            0.05 * u,
        );
    }
    for (k, sc) in r
        .sections
        .iter()
        .enumerate()
        .filter(|(k, s)| k % 5 == 0 || s.s == r.align.length)
    {
        let _ = k;
        let vals = [
            sc.label.clone(),
            format!("{:.2}", sc.zg),
            format!("{:.2}", sc.zc),
            format!(
                "{}{:.2}",
                if sc.zg > sc.zc { "切 " } else { "盛 " },
                (sc.zg - sc.zc).abs()
            ),
        ];
        for (i, v) in vals.iter().enumerate() {
            let c = match (i, sc.zg > sc.zc) {
                (3, true) => [0.8, 0.4, 0.1, 1.0],
                (3, false) => [0.15, 0.5, 0.25, 1.0],
                _ => ink(),
            };
            d.text(
                c,
                [x0 + sc.s, ybase - 2.0 * u - (i as f64 + 0.5) * rh],
                0.9 * u,
                v,
                Anchor::Center,
            );
        }
    }
    ybase - 2.0 * u - rows.len() as f64 * rh
}

/// 横断図(選んだ測点)。戻り値は図の高さ
fn cross(d: &mut Drawing, r: &Road, u: f64, org: [f64; 2], w: f64) -> f64 {
    let Some(sc) = r
        .sections
        .iter()
        .find(|s| (s.s - r.corridor.cross_at).abs() < 1e-6)
        .or(r.sections.first())
    else {
        return 0.0;
    };
    let (o0, o1) = (sc.design[0][0], sc.design[sc.design.len() - 1][0]);
    let (zmin, zmax) = sc
        .ground
        .iter()
        .chain(&sc.design)
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), p| {
            (a.min(p[1]), b.max(p[1]))
        });
    let k = w / (o1 - o0).max(10.0); // 縦横同じ倍率
    let h = (zmax - zmin) * k;
    let xy = |o: f64, z: f64| [org[0] + (o - o0) * k, org[1] - 4.0 * u - h + (z - zmin) * k];
    d.text(
        ink(),
        [org[0], org[1]],
        1.6 * u,
        &format!("横断図 {}(縮尺 実寸の {:.1} 倍)", sc.label, k),
        Anchor::Left,
    );
    for k2 in 0..sc.ground.len() - 1 {
        let (a, b) = (sc.ground[k2], sc.ground[k2 + 1]);
        let (da, db) = (
            crate::section::interp_pub(&sc.design, a[0]),
            crate::section::interp_pub(&sc.design, b[0]),
        );
        let c = if a[1] + b[1] > da + db { CUT } else { FILL };
        d.fill(
            None,
            c,
            vec![vec![xy(a[0], a[1]), xy(b[0], b[1]), xy(b[0], db), xy(a[0], da)]],
        );
    }
    poly(
        d,
        ink(),
        &sc.ground.iter().map(|p| xy(p[0], p[1])).collect::<Vec<_>>(),
        0.15 * u,
    );
    poly(
        d,
        ALIGN,
        &sc.design.iter().map(|p| xy(p[0], p[1])).collect::<Vec<_>>(),
        0.3 * u,
    );
    d.text(
        ink(),
        [org[0], org[1] - 6.5 * u - h],
        1.0 * u,
        &format!("CH {:.2} m  切土 {:.2} m²  盛土 {:.2} m²", sc.zc, sc.cut, sc.fill),
        Anchor::Left,
    );
    h + 8.0 * u
}

/// マスカーブ(土量の累加)
fn mass(d: &mut Drawing, r: &Road, u: f64, org: [f64; 2], w: f64, h: f64) {
    let m: Vec<(f64, f64)> = std::iter::once((0.0, 0.0))
        .chain(
            r.volume
                .rows
                .iter()
                .zip(r.sections.iter().skip(1))
                .map(|(row, s)| (s.s, row.mass)),
        )
        .collect();
    let (lo, hi) = m.iter().fold((0.0f64, 0.0f64), |(a, b), p| (a.min(p.1), b.max(p.1)));
    let span = (hi - lo).max(1.0);
    let xy = |s: f64, v: f64| {
        [
            org[0] + s / r.align.length * w,
            org[1] - 3.0 * u - h + (v - lo) / span * h,
        ]
    };
    d.text(
        ink(),
        [org[0], org[1]],
        1.6 * u,
        &format!("マスカーブ(累加土量 m³、C = {})", r.volume.c),
        Anchor::Left,
    );
    d.line(None, MUTE, xy(0.0, 0.0), xy(r.align.length, 0.0), 0.1 * u);
    d.text(MUTE, [org[0] - 0.5 * u, xy(0.0, 0.0)[1]], 1.0 * u, "0", Anchor::Left);
    poly(
        d,
        [0.1, 0.3, 0.75, 1.0],
        &m.iter().map(|p| xy(p.0, p.1)).collect::<Vec<_>>(),
        0.35 * u,
    );
    for (name, v) in [("最大", hi), ("最小", lo)] {
        if let Some(p) = m.iter().find(|p| p.1 == v) {
            d.circle(None, [0.1, 0.3, 0.75, 1.0], xy(p.0, p.1), 0.6 * u, 0.15 * u);
            d.text(
                ink(),
                [xy(p.0, p.1)[0], xy(p.0, p.1)[1] + 1.6 * u],
                0.9 * u,
                &format!("{name} {v:+.0}"),
                Anchor::Center,
            );
        }
    }
    let end = m.last().copied().unwrap_or((0.0, 0.0));
    d.text(
        ink(),
        [org[0], org[1] - 6.0 * u - h],
        1.0 * u,
        &format!("終点 {:+.0} m³(正 = 余る、負 = 不足)", end.1),
        Anchor::Left,
    );
}

/// 宣言的 UI: 線形の主要点・土量・マスカーブ
pub fn panel(doc: &daidalos_core::Document) -> Value {
    let Some(r) = road(doc) else {
        return json!({"type": "section", "title": "土木", "children": [{"type": "kv", "rows": [
            ["状態", "地形(civil.tin)→ 線形(civil.align)→ 縦断(civil.profile)→ コリドー(civil.corridor)の順に作ります"]]}]});
    };
    let v = &r.volume;
    let keys: Vec<Vec<String>> = r
        .align
        .keys
        .iter()
        .map(|k| vec![k.name.clone(), r.align.label(k.s), format!("{:.2}", k.s + r.align.sta0)])
        .collect();
    json!({"type": "section", "title": "線形・土量", "children": [
        {"type": "kv", "rows": [
            ["延長", format!("{:.2} m", r.align.length)],
            ["起点 / 終点", format!("{} / {}", r.align.label(0.0), r.align.label(r.align.length))],
            ["横断", format!("{} 断面", r.sections.len())],
        ]},
        {"type": "section", "title": "線形要素", "children": [{"type": "table", "columns": ["点", "測点", "追加距離 m"], "rows": keys}]},
        {"type": "section", "title": "土量(平均断面法)", "children": [
            {"type": "kv", "rows": [
                ["切土", format!("{:.0} m³", v.cut)],
                ["盛土", format!("{:.0} m³", v.fill)],
                [format!("盛土の地山換算(C={})", v.c), format!("{:.0} m³", v.fill_natural)],
                ["差引", format!("{:+.0} m³ {}", v.balance, if v.balance < 0.0 { "不足" } else { "余剰" })],
            ]},
            {"type": "chart", "kind": "spark", "title": "土量累加曲線 m³", "series": std::iter::once(0.0).chain(v.rows.iter().map(|x| x.mass)).collect::<Vec<_>>()},
        ]},
    ]})
}

fn ground_style(doc: &daidalos_core::Document) -> crate::SurfaceStyle {
    crate::ground(doc)
        .map(|g| crate::style_of(doc, g.0))
        .unwrap_or_default()
}

/// 切盛の色分けマップ(既存地盤 - 計画面。青 = 盛土、赤 = 切土)と凡例。サーフェス間の土量の設定があるときだけ
fn earthwork_map(doc: &daidalos_core::Document, d: &mut Drawing, u: f64) {
    use daidalos_view::colormap::{ColorScale, Palette};
    let Some((_, e)) = crate::earthwork(doc) else { return };
    let (Some(a), Some(b)) = (crate::surface_named(doc, &e.from), crate::surface_named(doc, &e.to)) else {
        return;
    };
    let region = Some(&e.region[..]).filter(|r| r.len() >= 3);
    let m = crate::earthwork::diff(
        &crate::tin::Surface::new(&a.1),
        &crate::tin::Surface::new(&b.1),
        e.cell,
        region,
    );
    let (lo, hi) = m.extent();
    let r = lo.abs().max(hi.abs()).max(0.1);
    // 差の符号: 切土(正)を赤、盛土(負)を青にするため、盛土 → 切土の順に並べる
    let scale = ColorScale::new(Palette::Diverging, -r, r, "切土(+)/盛土(-)", "m");
    for j in 0..m.ny {
        for i in 0..m.nx {
            let z = m.dz[j * m.nx + i];
            if z.is_nan() || z.abs() < 0.02 {
                continue;
            }
            let (x, y) = (m.lo[0] + i as f64 * m.cell, m.lo[1] + j as f64 * m.cell);
            let mut c = scale.color(z);
            c[3] = 0.75;
            d.fill(
                None,
                c,
                vec![vec![[x, y], [x + m.cell, y], [x + m.cell, y + m.cell], [x, y + m.cell]]],
            );
        }
    }
    let t = m.totals();
    let (g0, g1) = crate::tin::Surface::new(&a.1).bounds();
    scale.legend(d, [g1[0] + 3.0 * u, g0[1]], [3.0 * u, 20.0 * u], 1.4 * u);
    d.text(
        ink(),
        [g0[0], g0[1] - 5.0 * u],
        1.6 * u,
        &format!(
            "切盛マップ {} → {}: 切土 {:.0} m³ / 盛土 {:.0} m³ / 差引 {:+.0} m³",
            e.from,
            e.to,
            t.cut,
            t.fill,
            t.cut - t.fill
        ),
        Anchor::Left,
    );
}
