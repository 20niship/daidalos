//! 建物(壁の外形の凸包 + 高さ)の日影・等時間日影図・規制の判定・天空率。座標は m、x が東、y が北。

use daidalos_core::Document;
use daidalos_core::components::Kind;
use daidalos_testkit::{Line, Size};

use crate::Site;

pub type P2 = [f64; 2];

/// 日影を測る時間帯(真太陽時)と刻み
pub const T0: f64 = 8.0;
pub const T1: f64 = 16.0;
pub const STEP_MIN: f64 = 10.0;

/// 建物。外形は壁の端点の凸包(凹んだ形は包んで安全側に)、高さは壁の上端の最大
#[derive(Clone, Debug, PartialEq)]
pub struct Building {
    pub hull: Vec<P2>,
    pub height: f64,
}

pub fn building(doc: &Document) -> Option<Building> {
    let mut pts = Vec::new();
    let mut h: f64 = 0.0;
    for (k, l, s) in doc.query::<(&Kind, &Line, &Size)>().iter() {
        if *k != Kind::Wall {
            continue;
        }
        pts.push([l.start[0], l.start[1]]);
        pts.push([l.end[0], l.end[1]]);
        h = h.max(l.start[2].max(l.end[2]) + s.0[2]);
    }
    // 住宅: 意匠の外壁(別棟の別棟を除く)と屋根の棟の高さ
    for (w, c, n) in doc
        .query::<(
            &daidalos_arch::WallDef,
            &daidalos_core::components::Category,
            &daidalos_core::components::Name,
        )>()
        .iter()
    {
        if c.0 == "外壁" && !daidalos_core::components::is_annex(&n.0) {
            pts.push(w.start);
            pts.push(w.end);
            h = h.max(w.base + w.height);
        }
    }
    for r in doc.query::<&daidalos_arch::RoofDef>().iter() {
        if r.base > 2.0 {
            let (lo, hi) = r.outline.iter().fold(([f64::MAX; 2], [f64::MIN; 2]), |a, p| {
                (
                    [a.0[0].min(p[0]), a.0[1].min(p[1])],
                    [a.1[0].max(p[0]), a.1[1].max(p[1])],
                )
            });
            let span = (hi[0] - lo[0]).min(hi[1] - lo[1]) + 2.0 * r.eave;
            h = h.max(r.base + r.slope * span / 2.0);
        }
    }
    (pts.len() >= 3 && h > 0.0).then(|| Building {
        hull: hull(pts),
        height: h,
    })
}

/// 凸包(反時計回り)
pub fn hull(mut p: Vec<P2>) -> Vec<P2> {
    p.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    p.dedup();
    if p.len() < 3 {
        return p;
    }
    let cross = |o: P2, a: P2, b: P2| (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0]);
    let mut h: Vec<P2> = Vec::new();
    for pass in 0..2 {
        let start = h.len();
        let it: Box<dyn Iterator<Item = &P2>> = if pass == 0 {
            Box::new(p.iter())
        } else {
            Box::new(p.iter().rev())
        };
        for &q in it {
            while h.len() >= start + 2 && cross(h[h.len() - 2], h[h.len() - 1], q) <= 1e-12 {
                h.pop();
            }
            h.push(q);
        }
        h.pop();
    }
    h
}

pub fn area(poly: &[P2]) -> f64 {
    (0..poly.len())
        .map(|i| {
            let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
            a[0] * b[1] - b[0] * a[1]
        })
        .sum::<f64>()
        / 2.0
}

/// 凸多角形(反時計回り)の内側か
pub fn inside(poly: &[P2], p: P2) -> bool {
    (0..poly.len()).all(|i| {
        let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
        (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]) >= -1e-9
    })
}

/// 点から多角形(外周)までの距離。内側は 0
pub fn dist_outside(poly: &[P2], p: P2) -> f64 {
    if inside(poly, p) {
        return 0.0;
    }
    (0..poly.len())
        .map(|i| seg_dist(poly[i], poly[(i + 1) % poly.len()], p))
        .fold(f64::INFINITY, f64::min)
}

fn seg_dist(a: P2, b: P2, p: P2) -> f64 {
    let (d, e) = ([b[0] - a[0], b[1] - a[1]], [p[0] - a[0], p[1] - a[1]]);
    let t = ((d[0] * e[0] + d[1] * e[1]) / (d[0] * d[0] + d[1] * d[1]).max(1e-12)).clamp(0.0, 1.0);
    (e[0] - t * d[0]).hypot(e[1] - t * d[1])
}

/// 太陽が `sun`(東・北・上)にあるときの、測定面(高さ `plane`)の上の影の多角形。太陽が地平線の下なら None
pub fn shadow_polygon(b: &Building, plane: f64, sun: [f64; 3]) -> Option<Vec<P2>> {
    if sun[2] <= 1e-3 {
        return None;
    }
    let reach = ((b.height - plane).max(0.0)) / sun[2];
    let off = [-sun[0] * reach, -sun[1] * reach];
    let mut pts = b.hull.clone();
    pts.extend(b.hull.iter().map(|p| [p[0] + off[0], p[1] + off[1]]));
    Some(hull(pts))
}

/// 規制値(用途地域 → 測定面の高さ・5 m ライン・10 m ライン・規制の対象になる高さ)。ない地域は規制なし
pub fn regulation(zone: &str) -> Option<Reg> {
    let (plane, l5, l10, min_h) = match zone {
        "第一種低層住居専用地域" | "第二種低層住居専用地域" => (1.5, 3.0, 2.0, 7.0),
        "第一種中高層住居専用地域" | "第二種中高層住居専用地域" => (4.0, 4.0, 2.5, 10.0),
        "第一種住居地域" | "第二種住居地域" | "準住居地域" | "近隣商業地域" | "準工業地域" => {
            (4.0, 4.0, 2.5, 10.0)
        }
        _ => return None,
    };
    Some(Reg { plane, l5, l10, min_h })
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reg {
    pub plane: f64,
    pub l5: f64,
    pub l10: f64,
    pub min_h: f64,
}

/// 規制値と測定面は用途地域から決まり、`Site` に 0 以外があればそれを使う
pub fn effective(site: &Site) -> Option<Reg> {
    let base = regulation(&site.zone);
    let pick = |v: f64, d: Option<f64>| if v > 0.0 { Some(v) } else { d };
    Some(Reg {
        plane: pick(site.plane_h, base.map(|r| r.plane))?,
        l5: pick(site.limit5, base.map(|r| r.l5))?,
        l10: pick(site.limit10, base.map(|r| r.l10))?,
        min_h: base.map_or(0.0, |r| r.min_h),
    })
}

/// 等時間日影図。測定面を `cell` m の格子にして、冬至の 8〜16 時の日影の時間(h)を数える
#[derive(Clone, Debug, PartialEq)]
pub struct Iso {
    pub origin: P2,
    pub nx: usize,
    pub ny: usize,
    pub cell: f64,
    pub hours: Vec<f32>,
    pub reg: Reg,
    pub target: bool,
    /// 敷地境界から 5 m 超 10 m 以内・10 m 超の範囲での最大の日影時間(h)
    pub max5: f64,
    pub max10: f64,
}

impl Iso {
    pub fn at(&self, ix: usize, iy: usize) -> f64 {
        self.hours[iy * self.nx + ix] as f64
    }

    pub fn centre(&self, ix: usize, iy: usize) -> P2 {
        [
            self.origin[0] + (ix as f64 + 0.5) * self.cell,
            self.origin[1] + (iy as f64 + 0.5) * self.cell,
        ]
    }

    pub fn ok5(&self) -> bool {
        !self.target || self.max5 <= self.reg.l5 + 1e-9
    }

    pub fn ok10(&self) -> bool {
        !self.target || self.max10 <= self.reg.l10 + 1e-9
    }
}

/// 日影の判定の既定の範囲(敷地の外側に取る距離)
const MARGIN: f64 = 45.0;

pub fn site_polygon(site: &Site, b: &Building) -> Vec<P2> {
    if site.boundary.len() >= 3 {
        return hull(site.boundary.clone());
    }
    // 敷地が未設定なら、建物の外形を 5 m 広げた矩形
    let (lo, hi) = bbox(&b.hull);
    vec![
        [lo[0] - 5.0, lo[1] - 5.0],
        [hi[0] + 5.0, lo[1] - 5.0],
        [hi[0] + 5.0, hi[1] + 5.0],
        [lo[0] - 5.0, hi[1] + 5.0],
    ]
}

pub fn bbox(p: &[P2]) -> (P2, P2) {
    let mut lo = [f64::INFINITY; 2];
    let mut hi = [f64::NEG_INFINITY; 2];
    for q in p {
        for k in 0..2 {
            lo[k] = lo[k].min(q[k]);
            hi[k] = hi[k].max(q[k]);
        }
    }
    (lo, hi)
}

/// 日影規制領域 1 つ(真北上の座標の凸多角形)。`reg` が None なら規制なし。`dground` は平均地盤面との高低差 m
#[derive(Clone, Debug, PartialEq)]
pub struct ZoneCell {
    pub poly: Vec<P2>,
    pub reg: Option<Reg>,
    pub dground: f64,
}

/// 日照条件の時間範囲で、測定面 `plane` の上の日影時間(h)を格子ごとに数える
fn hours_grid(site: &Site, bs: &[Building], plane: f64, origin: P2, n: [usize; 2], cell: f64) -> Vec<f32> {
    let [nx, ny] = n;
    let c = site.sun;
    let steps = ((c.t1 - c.t0).max(0.0) * 60.0 / STEP_MIN).round() as usize;
    let mut hours = vec![0f32; nx * ny];
    for s in 0..steps {
        let t = c.t0 + (s as f64 + 0.5) * STEP_MIN / 60.0;
        let sun = c.dir(site.lat, site.lon, t);
        let shs: Vec<Vec<P2>> = bs.iter().filter_map(|x| shadow_polygon(x, plane, sun)).collect();
        if shs.is_empty() {
            continue;
        }
        let (slo, shi) = bbox(&shs.concat());
        let ix = |v: f64, o: f64| (((v - o) / cell).floor().max(0.0)) as usize;
        let (x0, x1) = (ix(slo[0], origin[0]), (ix(shi[0], origin[0]) + 1).min(nx));
        let (y0, y1) = (ix(slo[1], origin[1]), (ix(shi[1], origin[1]) + 1).min(ny));
        for iy in y0..y1 {
            for ix in x0..x1 {
                let p = [
                    origin[0] + (ix as f64 + 0.5) * cell,
                    origin[1] + (iy as f64 + 0.5) * cell,
                ];
                if shs.iter().any(|sh| inside(sh, p)) {
                    hours[iy * nx + ix] += (STEP_MIN / 60.0) as f32;
                }
            }
        }
    }
    hours
}

/// 冬至日の 8〜16 時の等時間日影。規制がない用途地域でも日影時間は求める(判定だけ対象外)
pub fn isochrone(site: &Site, b: &Building, cell: f64) -> Iso {
    isochrone_multi(site, b, std::slice::from_ref(b), cell)
}

/// 複数の建物ブロックの等時間日影。`b` は全体の外形(凸包・最高の高さ)で、日影はブロックごとの影の和
pub fn isochrone_multi(site: &Site, b: &Building, bs: &[Building], cell: f64) -> Iso {
    isochrone_zoned(site, b, bs, &[], cell)
}

/// 日影規制領域 `zones`(空なら敷地の用途地域だけ)ごとに、測定面の高さ・規制時間を変えた等時間日影。
/// 判定は領域ごとの規制で行い、規制に最も近い(超過が最大の)格子を `max5`・`max10` と `reg` に残す
pub fn isochrone_zoned(site: &Site, b: &Building, bs: &[Building], zones: &[ZoneCell], cell: f64) -> Iso {
    let base = effective(site).unwrap_or(Reg {
        plane: 4.0,
        l5: 4.0,
        l10: 2.5,
        min_h: 0.0,
    });
    let base_target = regulation(&site.zone).is_some() && b.height > base.min_h;
    let poly = site_polygon(site, b);
    let (lo, hi) = bbox(&poly);
    let origin = [lo[0] - MARGIN, lo[1] - MARGIN];
    let nx = ((hi[0] - lo[0] + 2.0 * MARGIN) / cell).ceil() as usize;
    let ny = ((hi[1] - lo[1] + 2.0 * MARGIN) / cell).ceil() as usize;
    // 格子ごとの (領域の規制 or 敷地の既定, 規制の対象か, 測定面)
    let at = |p: P2| -> (Reg, bool, f64) {
        match zones.iter().find(|z| inside(&z.poly, p)) {
            Some(z) => match z.reg {
                Some(r) => (r, b.height > r.min_h, r.plane + z.dground),
                None => (base, false, base.plane + z.dground),
            },
            None => (base, base_target, base.plane),
        }
    };
    let n = nx * ny;
    let info: Vec<(Reg, bool, f64)> = (0..n)
        .map(|i| {
            at([
                origin[0] + ((i % nx) as f64 + 0.5) * cell,
                origin[1] + ((i / nx) as f64 + 0.5) * cell,
            ])
        })
        .collect();
    // 測定面の高さごとに日影時間の格子を作り、格子ごとに自分の測定面のものを取る
    let mut planes: Vec<f64> = Vec::new();
    for (_, _, pl) in &info {
        if !planes.iter().any(|q| (q - pl).abs() < 1e-9) {
            planes.push(*pl);
        }
    }
    let grids: Vec<Vec<f32>> = planes
        .iter()
        .map(|pl| hours_grid(site, bs, *pl, origin, [nx, ny], cell))
        .collect();
    let hours: Vec<f32> = (0..n)
        .map(|i| {
            let k = planes.iter().position(|q| (q - info[i].2).abs() < 1e-9).unwrap_or(0);
            grids[k][i]
        })
        .collect();
    let target = if zones.is_empty() {
        base_target
    } else {
        info.iter().any(|x| x.1)
    };
    let mut iso = Iso {
        origin,
        nx,
        ny,
        cell,
        hours,
        reg: base,
        target,
        max5: 0.0,
        max10: 0.0,
    };
    // (最大の日影時間, 規制時間, 超過の最大) 判定対象の格子だけを比べる。対象がなければ全格子の最大
    let (mut w5, mut w10) = ((0.0f64, base.l5, f64::MIN), (0.0f64, base.l10, f64::MIN));
    let (mut a5, mut a10) = (0.0f64, 0.0f64);
    for iy in 0..ny {
        for ix in 0..nx {
            let d = dist_outside(&poly, iso.centre(ix, iy));
            let h = iso.at(ix, iy);
            let (r, judged, _) = info[iy * nx + ix];
            let (all, w, lim) = if d > 10.0 {
                (&mut a10, &mut w10, r.l10)
            } else if d > 5.0 {
                (&mut a5, &mut w5, r.l5)
            } else {
                continue;
            };
            *all = all.max(h);
            if judged && h - lim > w.2 {
                *w = (h, lim, h - lim);
            }
        }
    }
    iso.max5 = if w5.2 > f64::MIN { w5.0 } else { a5 };
    iso.max10 = if w10.2 > f64::MIN { w10.0 } else { a10 };
    iso.reg.l5 = w5.1;
    iso.reg.l10 = w10.1;
    iso
}

/// 時刻ごとの日影の外形(真太陽時 `hour`)
pub fn shadow_at(site: &Site, b: &Building, hour: f64) -> Option<Vec<P2>> {
    let reg = effective(site).map_or(4.0, |r| r.plane);
    shadow_polygon(b, reg, site.sun.dir(site.lat, site.lon, hour))
}

/// 光線 `p + t d`(t ≥ 0)が、凸多角形の柱(高さ 0〜h)に当たるか(Cyrus–Beck)
fn hits_prism(b: &Building, p: [f64; 3], d: [f64; 3]) -> bool {
    let (mut t0, mut t1) = (0.0f64, f64::INFINITY);
    let mut clip = |num: f64, den: f64| -> bool {
        // num + t * den >= 0 の範囲に絞る
        if den.abs() < 1e-12 {
            return num >= 0.0;
        }
        let t = -num / den;
        if den > 0.0 {
            t0 = t0.max(t);
        } else {
            t1 = t1.min(t);
        }
        t0 <= t1
    };
    for i in 0..b.hull.len() {
        let (a, c) = (b.hull[i], b.hull[(i + 1) % b.hull.len()]);
        let n = [c[1] - a[1], -(c[0] - a[0])]; // 内側が負になる外向き法線
        // 内側: 外向き法線との内積 <= 0
        if !clip(
            -((p[0] - a[0]) * n[0] + (p[1] - a[1]) * n[1]),
            -(d[0] * n[0] + d[1] * n[1]),
        ) {
            return false;
        }
    }
    clip(p[2], d[2]) && clip(b.height - p[2], -d[2])
}

/// 測定点 `p` の天空率(正射影)。上半球を、投影円を等面積に分けた方向でサンプルして、建物に遮られない割合
pub fn sky_ratio(b: &Building, p: [f64; 3]) -> f64 {
    let (open, total) = sky_samples(b, p).fold((0, 0), |(o, t), (_, _, hit)| (o + (!hit) as u32, t + 1));
    open as f64 / total as f64
}

/// 天空図のサンプル(投影円の座標 x・y と、建物に遮られるか)
pub fn sky_samples<'a>(b: &'a Building, p: [f64; 3]) -> impl Iterator<Item = (f64, f64, bool)> + 'a {
    const K: usize = 30;
    (0..K).flat_map(move |k| {
        // 投影円を同じ面積の環 K 個に分け、環の面積の中央の半径で、各環 36 方向
        let r_mid = ((k as f64 + 0.5) / K as f64).sqrt();
        (0..36).map(move |j| {
            let phi = (j as f64 + 0.5) / 36.0 * std::f64::consts::TAU;
            let (x, y) = (r_mid * phi.cos(), r_mid * phi.sin());
            let up = (1.0 - r_mid * r_mid).max(0.0).sqrt();
            (x, y, hits_prism(b, p, [x, y, up]))
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sun;

    fn rect() -> Building {
        Building {
            hull: vec![[-40.0, -20.0], [40.0, -20.0], [40.0, 20.0], [-40.0, 20.0]],
            height: 12.0,
        }
    }

    fn site() -> Site {
        Site {
            lat: 35.68,
            lon: 139.77,
            zone: "準工業地域".into(),
            plane_h: 4.0,
            limit5: 0.0,
            limit10: 0.0,
            boundary: vec![[-45.0, -25.0], [45.0, -25.0], [45.0, 25.0], [-45.0, 25.0]],
            ..crate::site_or_default(&daidalos_core::Document::new())
        }
    }

    #[test]
    fn 凸包は内側の点を落とす() {
        let h = hull(vec![[0.0, 0.0], [4.0, 0.0], [4.0, 4.0], [0.0, 4.0], [2.0, 2.0]]);
        assert_eq!(h.len(), 4);
        assert!((area(&h) - 16.0).abs() < 1e-9);
    }

    #[test]
    fn 影は北に伸び_正午の長さは高さ割る_tan_高度() {
        let b = rect();
        let sun = sun::direction(35.68, sun::WINTER_SOLSTICE_DECL, 12.0);
        let sh = shadow_polygon(&b, 4.0, sun).unwrap();
        let (_, hi) = bbox(&sh);
        let expect = 20.0 + 8.0 / sun::altitude(sun).tan();
        assert!((hi[1] - expect).abs() < 1e-6, "{} {expect}", hi[1]);
        assert!(bbox(&sh).0[1] > -20.0 - 1e-9, "南には出ない");
    }

    #[test]
    fn 準工業地域_12m_の工場は規制の対象で_5m_ラインが超過する() {
        let iso = isochrone(&site(), &rect(), 2.0);
        assert!(iso.target);
        assert!(iso.max5 > 4.0, "{}", iso.max5);
        assert!(!iso.ok5());
        // 建物を低くすれば日影が短くなり、適合する
        let mut low = rect();
        low.height = 9.0;
        let iso = isochrone(&site(), &low, 2.0);
        assert!(!iso.target, "10 m 以下は規制の対象外");
        assert!(iso.ok5() && iso.ok10());
    }

    #[test]
    fn 天空率は何もなければ_1_建物のそばでは小さい() {
        let far = sky_ratio(&rect(), [0.0, 200.0, 1.5]);
        let near = sky_ratio(&rect(), [0.0, 22.0, 1.5]);
        assert!(far > 0.9, "{far}");
        assert!(near < far - 0.1 && near > 0.3, "{near}");
        let inside = sky_ratio(&rect(), [0.0, 0.0, 1.5]);
        assert!(inside < 0.01, "{inside}");
    }

    fn world(reg: Option<Reg>, dground: f64) -> Vec<ZoneCell> {
        vec![ZoneCell {
            poly: vec![[-500.0, -500.0], [500.0, -500.0], [500.0, 500.0], [-500.0, 500.0]],
            reg,
            dground,
        }]
    }

    #[test]
    fn 日照条件の時間範囲を狭めると日影時間は短くなる() {
        let full = isochrone(&site(), &rect(), 2.0);
        let mut s = site();
        s.sun.t0 = 10.0;
        s.sun.t1 = 14.0;
        let part = isochrone(&s, &rect(), 2.0);
        assert!(
            full.max5 > 4.0 && part.max5 <= 4.0 + 1e-3,
            "{} {}",
            full.max5,
            part.max5
        );
    }

    #[test]
    fn 日影規制領域は領域ごとの規制で判定し_規制のない領域は対象外() {
        let b = rect();
        // 全域が規制なし → 判定の対象がない
        let iso = isochrone_zoned(&site(), &b, std::slice::from_ref(&b), &world(None, 0.0), 2.0);
        assert!(!iso.target && iso.ok5());
        // 全域が第一種低層住居専用(測定面 1.5 m、5 m ライン 3 h)→ 12 m は対象(7 m 超)で超過
        let low = regulation("第一種低層住居専用地域");
        let iso = isochrone_zoned(&site(), &b, std::slice::from_ref(&b), &world(low, 0.0), 2.0);
        assert!(iso.target && !iso.ok5());
        assert_eq!(iso.reg.l5, 3.0);
    }

    #[test]
    fn 領域の地盤面が高いと測定面が上がり_日影は短くなる() {
        let b = rect();
        let r = regulation("準工業地域");
        let flat = isochrone_zoned(&site(), &b, std::slice::from_ref(&b), &world(r, 0.0), 2.0);
        let high = isochrone_zoned(&site(), &b, std::slice::from_ref(&b), &world(r, 3.0), 2.0);
        assert!(high.max5 < flat.max5, "{} {}", high.max5, flat.max5);
    }
}
