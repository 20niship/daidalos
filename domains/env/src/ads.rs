//! ADS 風の与条件・建物ブロック・天空率(建築基準法の集団規定)。座標は m、x が東・y が北(図面上)。
//! 敷地(`Lot`)と建物ブロック(`Block`)から、道路斜線の天空率を「適合建築物 vs 計画建築物」で比べる。
//! 形は凸多角形の柱(上面は 1 つの平面)だけを扱う。凹んだ敷地は凸包で近似する。

use daidalos_core::bevy_ecs;
use daidalos_core::bevy_ecs::component::Component;
use daidalos_core::{Document, ElementId};
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

use crate::shadow::{self, P2};

/// 境界線の種別
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EdgeKind {
    Neighbor,
    Road,
    Chamfer,
}

impl EdgeKind {
    pub const ALL: [EdgeKind; 3] = [EdgeKind::Neighbor, EdgeKind::Road, EdgeKind::Chamfer];
    pub fn label(self) -> &'static str {
        match self {
            EdgeKind::Neighbor => "隣地",
            EdgeKind::Road => "道路",
            EdgeKind::Chamfer => "隅切",
        }
    }
    pub fn parse(s: &str) -> Option<EdgeKind> {
        let s = s.trim();
        Self::ALL
            .into_iter()
            .find(|k| k.label() == s || format!("{k:?}").eq_ignore_ascii_case(s))
    }
}

/// 境界線(`boundary[i]` → `boundary[i+1]`)の条件
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Edge {
    pub kind: EdgeKind,
    /// 道路幅員 m(道路のみ)
    pub width: f64,
    /// 隣地・道路の地盤面からの高さ m
    pub height: f64,
}

impl Default for Edge {
    fn default() -> Edge {
        Edge {
            kind: EdgeKind::Neighbor,
            width: 0.0,
            height: 0.0,
        }
    }
}

/// 与条件: 敷地境界・境界線条件・真北・地域・緯度経度
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Lot {
    pub boundary: Vec<P2>,
    pub edges: Vec<Edge>,
    /// 真北が図面の上(+y)から反時計回りに何度か
    pub north: f64,
    pub zone: String,
    /// 高度地区(なし / 第一種 / 第二種 / 第三種)
    pub district: String,
    /// 地盤面の高さ m(GL からの平均地盤面)
    pub ground: f64,
    pub lat: f64,
    pub lon: f64,
    pub city: String,
    /// 天空率の取扱方式
    #[serde(default)]
    pub method: Method,
    /// 日照条件(赤緯・時刻法・計算時間範囲)
    #[serde(default)]
    pub sun: crate::sun::SunCond,
    /// 分割線(2 点を通る直線)。敷地まわりの平面を領域に分ける(日影規制領域・用途地域・地盤面の区分)
    #[serde(default)]
    pub dividers: Vec<[P2; 2]>,
    /// 領域ごとの属性。`at` を含む領域に効く(分割線を足しても領域の番号に依らず保たれる)
    #[serde(default)]
    pub attrs: Vec<RegionAttr>,
}

/// 領域の属性(用途地域と地盤面高)
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RegionAttr {
    pub at: P2,
    pub zone: String,
    pub ground: f64,
}

/// 天空率の取扱方式。測定点の並べ方と、計2 の小数処理が違う
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Method {
    /// 測定点は辺を等分(間隔は上限以下)、計2 は小数第 5 位に四捨五入
    #[default]
    Jcba,
    /// 測定点は上限の間隔で並べ最後に端点を足す、計2 は小数第 5 位を切り捨て
    Tokyo,
}

impl Method {
    pub const ALL: [Method; 2] = [Method::Jcba, Method::Tokyo];
    pub fn label(self) -> &'static str {
        match self {
            Method::Jcba => "JCBA方式",
            Method::Tokyo => "東京方式",
        }
    }
    pub fn parse(s: &str) -> Option<Method> {
        let l = s.to_lowercase();
        if l.contains("jcba") {
            Some(Method::Jcba)
        } else if l.contains("東京") || l.contains("tokyo") {
            Some(Method::Tokyo)
        } else {
            None
        }
    }
    /// 計2 の小数処理(小数第 5 位)
    fn round(self, v: f64) -> f64 {
        match self {
            Method::Jcba => (v * 1e5).round() / 1e5,
            Method::Tokyo => (v * 1e5 + 1e-7).floor() / 1e5,
        }
    }
}

/// 用途地域の一覧(表のプルダウン)
pub const ZONES: [&str; 13] = [
    "第一種低層住居専用地域",
    "第二種低層住居専用地域",
    "第一種中高層住居専用地域",
    "第二種中高層住居専用地域",
    "第一種住居地域",
    "第二種住居地域",
    "準住居地域",
    "田園住居地域",
    "近隣商業地域",
    "商業地域",
    "準工業地域",
    "工業地域",
    "工業専用地域",
];

impl Default for Lot {
    fn default() -> Lot {
        Lot {
            boundary: vec![],
            edges: vec![],
            north: 0.0,
            zone: "第一種住居地域".into(),
            district: "なし".into(),
            ground: 0.0,
            lat: 35.68,
            lon: 139.77,
            city: "東京都".into(),
            method: Method::default(),
            sun: Default::default(),
            dividers: vec![],
            attrs: vec![],
        }
    }
}

/// 建物ブロック(凸多角形の柱)。上面は平面で、`roof_slope` があれば `roof_dir` の向きへ昇る片流れ
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Block {
    pub poly: Vec<P2>,
    /// 中空ブロックは計算に入れない(吹抜け・庇下など)
    pub hollow: bool,
    pub base: f64,
    pub floors: u32,
    pub floor_h: f64,
    /// 絶対高 m。0 なら `floors * floor_h`
    pub top: f64,
    pub slant: bool,
    pub shade: bool,
    /// 片流れの勾配(rise/run)と上がる向き(図面の +x から反時計回りの度)
    pub roof_slope: f64,
    pub roof_dir: f64,
}

impl Block {
    pub fn new(poly: Vec<P2>, floors: u32, floor_h: f64, top: f64) -> Block {
        Block {
            poly,
            hollow: false,
            base: 0.0,
            floors,
            floor_h,
            top,
            slant: true,
            shade: true,
            roof_slope: 0.0,
            roof_dir: 0.0,
        }
    }
    /// 軒(最も低い所)の高さ m
    pub fn eave(&self) -> f64 {
        if self.top > 0.0 {
            self.top
        } else {
            self.floors as f64 * self.floor_h
        }
    }
    fn dir(&self) -> P2 {
        let a = self.roof_dir.to_radians();
        [a.cos(), a.sin()]
    }
    /// 平面 `h(p) = h0 + g·p`(片流れがなければ g = 0)
    fn plane(&self) -> (f64, P2) {
        let (d, s) = (self.dir(), self.roof_slope);
        let min = self
            .poly
            .iter()
            .map(|p| p[0] * d[0] + p[1] * d[1])
            .fold(f64::MAX, f64::min);
        (self.eave() - s * min, [s * d[0], s * d[1]])
    }
    /// 最も高い所
    pub fn height(&self) -> f64 {
        let (h0, g) = self.plane();
        self.poly
            .iter()
            .map(|p| h0 + g[0] * p[0] + g[1] * p[1])
            .fold(0.0, f64::max)
    }
    pub fn area(&self) -> f64 {
        shadow::area(&self.poly).abs()
    }
}

/// 道路・隣地の測量下図(DXF から取り込んだ線分)。スナップの対象
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Trace {
    pub start: P2,
    pub end: P2,
}

pub fn lot(doc: &Document) -> Option<(ElementId, Lot)> {
    doc.query::<(&ElementId, &Lot)>()
        .iter()
        .min_by_key(|(i, _)| **i)
        .map(|(i, l)| (*i, l.clone()))
}

/// 番号(作成順)つきの建物ブロック
pub fn blocks(doc: &Document) -> Vec<(ElementId, Block)> {
    let mut v: Vec<_> = doc
        .query::<(&ElementId, &Block)>()
        .iter()
        .map(|(i, b)| (*i, b.clone()))
        .collect();
    v.sort_by_key(|x| x.0);
    v
}

pub fn traces(doc: &Document) -> Vec<Trace> {
    doc.query::<&Trace>().iter().cloned().collect()
}

/// 図面の座標を真北が上の座標にする(`north` は真北が図面の上から反時計回りに何度か)
pub fn to_true(p: P2, north: f64) -> P2 {
    let a = -north.to_radians();
    [p[0] * a.cos() - p[1] * a.sin(), p[0] * a.sin() + p[1] * a.cos()]
}

/// 日影の計算に渡す建物(日影対象の実ブロック。真北上の座標)
pub fn shade_buildings(doc: &Document) -> Vec<shadow::Building> {
    let north = lot(doc).map_or(0.0, |l| l.1.north);
    blocks(doc)
        .into_iter()
        .filter(|(_, b)| b.shade && !b.hollow && b.poly.len() >= 3 && b.height() > 0.0)
        .map(|(_, b)| shadow::Building {
            hull: shadow::hull(b.poly.iter().map(|p| to_true(*p, north)).collect()),
            height: b.height(),
        })
        .collect()
}

/// 敷地の面積(符号なし)
pub fn lot_area(l: &Lot) -> f64 {
    shadow::area(&l.boundary).abs()
}

// ---------------------------------------------------------------- 敷地の編集

/// 頂点を足す(クリックで 1 辺ずつ。`from` が今の最後の頂点なら `to` だけ足し、違えば新しい敷地を始める)
pub fn push_edge(l: &mut Lot, from: P2, to: P2) {
    let near = |a: P2, b: P2| (a[0] - b[0]).hypot(a[1] - b[1]) < 1e-6;
    if l.boundary.last().is_none_or(|e| !near(*e, from)) {
        l.boundary = vec![from];
        l.edges = vec![Edge::default()];
    }
    if l.boundary.first().is_some_and(|f| near(*f, to)) || l.boundary.last().is_some_and(|e| near(*e, to)) {
        return; // 始点に戻る・同じ点は無視(閉じるのは暗黙)
    }
    l.boundary.push(to);
    l.edges.push(Edge::default());
}

/// 隅切: 頂点 `v` を、両隣の辺に沿って `c` m 切り落とす(新しい辺は隅切)。切れなければ false
pub fn chamfer(l: &mut Lot, v: usize, c: f64) -> bool {
    let n = l.boundary.len();
    if n < 3 || v >= n || c <= 0.0 {
        return false;
    }
    let (p, a, b) = (l.boundary[v], l.boundary[(v + n - 1) % n], l.boundary[(v + 1) % n]);
    let along = |q: P2| {
        let d = [q[0] - p[0], q[1] - p[1]];
        let len = d[0].hypot(d[1]);
        (len > c).then(|| [p[0] + d[0] / len * c, p[1] + d[1] / len * c])
    };
    let (Some(pa), Some(pb)) = (along(a), along(b)) else {
        return false;
    };
    // v の位置に pa, pb を入れる。辺 pa→pb が隅切、pb→次 は元の辺 v の条件を引き継ぐ
    let keep = l.edges[v].clone();
    l.boundary.splice(v..=v, [pa, pb]);
    l.edges.splice(
        v..=v,
        [
            Edge {
                kind: EdgeKind::Chamfer,
                ..Edge::default()
            },
            keep,
        ],
    );
    true
}

/// 道路に挟まれた(両隣の辺がどちらも道路の)頂点の番号
pub fn road_corners(l: &Lot) -> Vec<usize> {
    let n = l.edges.len();
    (0..n)
        .filter(|&v| l.edges[v].kind == EdgeKind::Road && l.edges[(v + n - 1) % n].kind == EdgeKind::Road)
        .collect()
}

/// 道路の多角形(敷地の外へ幅員だけ張り出した矩形)と、2 本の道路が交わる角の交差点の多角形
pub fn roads(l: &Lot) -> (Vec<Vec<P2>>, Vec<Vec<P2>>) {
    let n = l.boundary.len();
    let sgn = shadow::area(&l.boundary).signum();
    let out_n = |a: P2, b: P2| {
        let d = [b[0] - a[0], b[1] - a[1]];
        let len = d[0].hypot(d[1]).max(1e-12);
        [d[1] / len * sgn, -d[0] / len * sgn] // 外向き
    };
    let mut rs = Vec::new();
    for i in 0..n {
        let e = &l.edges[i];
        if e.kind != EdgeKind::Road || e.width <= 0.0 {
            continue;
        }
        let (a, b) = (l.boundary[i], l.boundary[(i + 1) % n]);
        let o = out_n(a, b);
        rs.push(vec![
            a,
            b,
            [b[0] + o[0] * e.width, b[1] + o[1] * e.width],
            [a[0] + o[0] * e.width, a[1] + o[1] * e.width],
        ]);
    }
    let mut xs = Vec::new();
    for v in road_corners(l) {
        let (p, e0, e1) = (l.boundary[v], &l.edges[(v + n - 1) % n], &l.edges[v]);
        let (a, b) = (l.boundary[(v + n - 1) % n], l.boundary[(v + 1) % n]);
        let (o0, o1) = (out_n(a, p), out_n(p, b));
        let (w0, w1) = (e0.width, e1.width);
        // 角の外側の矩形(幅 w0 と w1 の道路が交わる所)
        xs.push(vec![
            p,
            [p[0] + o0[0] * w0, p[1] + o0[1] * w0],
            [p[0] + o0[0] * w0 + o1[0] * w1, p[1] + o0[1] * w0 + o1[1] * w1],
            [p[0] + o1[0] * w1, p[1] + o1[1] * w1],
        ]);
    }
    (rs, xs)
}

/// 三斜求積表(頂点 0 を共通にした扇形の三角形)。(底辺 m, 高さ m, 面積 m²)。
/// 底辺・高さは小数第 2 位に四捨五入し、面積は積の 1/2 を小数第 2 位に四捨五入する
pub fn triangle_table(poly: &[P2]) -> Vec<(f64, f64, f64)> {
    let r2 = |v: f64| (v * 100.0).round() / 100.0;
    (1..poly.len().saturating_sub(1))
        .map(|i| {
            let (o, a, b) = (poly[0], poly[i], poly[i + 1]);
            let base = (b[0] - a[0]).hypot(b[1] - a[1]);
            let cross = ((a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])).abs();
            let (base, h) = (r2(base), r2(cross / base.max(1e-12)));
            (base, h, r2(base * h / 2.0))
        })
        .collect()
}

/// 主要都市の緯度経度(度)
pub const CITIES: [(&str, f64, f64); 8] = [
    ("東京都", 35.68, 139.77),
    ("大阪府", 34.69, 135.50),
    ("愛知県", 35.18, 136.91),
    ("北海道", 43.06, 141.35),
    ("宮城県", 38.27, 140.87),
    ("福岡県", 33.59, 130.40),
    ("広島県", 34.40, 132.46),
    ("沖縄県", 26.21, 127.68),
];

// ---------------------------------------------------------------- 天空率

/// 上面が平面の凸多角形の柱(高さ = `h0 + g·p`、下面 `base`)
#[derive(Clone, Debug, PartialEq)]
pub struct Prism {
    pub poly: Vec<P2>,
    pub base: f64,
    pub h0: f64,
    pub g: P2,
}

impl Prism {
    pub fn flat(poly: Vec<P2>, base: f64, h: f64) -> Prism {
        Prism {
            poly,
            base,
            h0: h,
            g: [0.0; 2],
        }
    }

    pub fn height_at(&self, p: P2) -> f64 {
        self.h0 + self.g[0] * p[0] + self.g[1] * p[1]
    }

    /// 光線 `p + t d`(t ≥ 0)が柱に当たるか
    pub fn hit(&self, p: [f64; 3], d: [f64; 3]) -> bool {
        let (mut t0, mut t1) = (0.0f64, f64::INFINITY);
        // num + t*den >= 0 で区間を絞る。空になれば false
        let mut clip = |num: f64, den: f64| -> bool {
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
        let s = shadow::area(&self.poly).signum();
        for i in 0..self.poly.len() {
            let (a, c) = (self.poly[i], self.poly[(i + 1) % self.poly.len()]);
            let n = [(c[1] - a[1]) * s, -(c[0] - a[0]) * s]; // 外向き
            if !clip(
                -((p[0] - a[0]) * n[0] + (p[1] - a[1]) * n[1]),
                -(d[0] * n[0] + d[1] * n[1]),
            ) {
                return false;
            }
        }
        // z(t) >= base、z(t) <= h0 + g·(p + t d)
        clip(p[2] - self.base, d[2])
            && clip(
                self.h0 + self.g[0] * p[0] + self.g[1] * p[1] - p[2],
                self.g[0] * d[0] + self.g[1] * d[1] - d[2],
            )
    }
}

impl Prism {
    /// 水平な向き `u` に進む直線が、平面図の上で柱と重なる区間 [t0, t1](t1 は無限大もある)
    fn span(&self, p: [f64; 3], u: P2) -> Option<(f64, f64)> {
        let (mut t0, mut t1) = (1e-9f64, f64::INFINITY);
        let s = shadow::area(&self.poly).signum();
        for i in 0..self.poly.len() {
            let (a, c) = (self.poly[i], self.poly[(i + 1) % self.poly.len()]);
            let n = [(c[1] - a[1]) * s, -(c[0] - a[0]) * s]; // 外向き
            let (num, den) = (
                -((p[0] - a[0]) * n[0] + (p[1] - a[1]) * n[1]),
                -(u[0] * n[0] + u[1] * n[1]),
            );
            if den.abs() < 1e-12 {
                if num < 0.0 {
                    return None;
                }
                continue;
            }
            let t = -num / den;
            if den > 0.0 {
                t0 = t0.max(t);
            } else {
                t1 = t1.min(t);
            }
            if t0 > t1 {
                return None;
            }
        }
        Some((t0, t1))
    }

    /// 向き `u` で測定点 `p` から見て、柱が遮る仰角の範囲 (rad)
    fn elev(&self, p: [f64; 3], u: P2) -> Option<(f64, f64)> {
        let (t0, t1) = self.span(p, u)?;
        let a = self.h0 + self.g[0] * p[0] + self.g[1] * p[1] - p[2];
        let gu = self.g[0] * u[0] + self.g[1] * u[1];
        // 上端の傾き a/t + gu は t について単調なので、端で最大
        let top = if a > 0.0 { a / t0 + gu } else { a / t1 + gu };
        let lo = if self.base > p[2] { (self.base - p[2]) / t1 } else { 0.0 };
        (top > lo).then(|| (lo.atan(), top.atan()))
    }
}

/// 計2: 方位を 1440 に分け、方位ごとに遮られる仰角の範囲から面積(正射影では仰角 φ までが 1 − cos²φ)を求める
pub fn sky_rate2(prisms: &[Prism], p: [f64; 3]) -> f64 {
    const N: usize = 1440;
    let c2 = |x: f64| x.cos().powi(2);
    let mut blocked = 0.0;
    for j in 0..N {
        let th = (j as f64 + 0.5) / N as f64 * std::f64::consts::TAU;
        let mut iv: Vec<(f64, f64)> = prisms.iter().filter_map(|q| q.elev(p, [th.cos(), th.sin()])).collect();
        iv.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut cur: Option<(f64, f64)> = None;
        for (lo, hi) in iv {
            cur = match cur {
                Some((a, b)) if lo <= b => Some((a, b.max(hi))),
                Some((a, b)) => {
                    blocked += c2(a) - c2(b);
                    Some((lo, hi))
                }
                None => Some((lo, hi)),
            };
        }
        if let Some((a, b)) = cur {
            blocked += c2(a) - c2(b);
        }
    }
    1.0 - blocked / N as f64
}

const RINGS: usize = 60;
const SECTORS: usize = 180;

/// 正射影の投影円を等面積の 60 環 × 180 方向に分けた、上半球の方向(東・北・上)
fn rays() -> &'static [[f64; 3]] {
    static R: OnceLock<Vec<[f64; 3]>> = OnceLock::new();
    R.get_or_init(|| {
        (0..RINGS)
            .flat_map(|k| {
                let r = ((k as f64 + 0.5) / RINGS as f64).sqrt();
                (0..SECTORS).map(move |j| {
                    let phi = (j as f64 + 0.5) / SECTORS as f64 * std::f64::consts::TAU;
                    [r * phi.cos(), r * phi.sin(), (1.0 - r * r).max(0.0).sqrt()]
                })
            })
            .collect()
    })
}

/// 天空図の各方向が柱に遮られるか(`rays()` と同じ並び)
pub fn blocked(prisms: &[Prism], p: [f64; 3]) -> Vec<bool> {
    rays().iter().map(|d| prisms.iter().any(|q| q.hit(p, *d))).collect()
}

/// 投影円の点 (x, y) の方向が柱に遮られるか(天空図の表示用)
pub fn blocked_at(prisms: &[Prism], p: [f64; 3], xy: P2) -> bool {
    let up = (1.0 - xy[0] * xy[0] - xy[1] * xy[1]).max(0.0).sqrt();
    prisms.iter().any(|q| q.hit(p, [xy[0], xy[1], up]))
}

/// 測定点 `p` の天空率(正射影): 遮られない方向の割合
pub fn sky_rate(prisms: &[Prism], p: [f64; 3]) -> f64 {
    let b = blocked(prisms, p);
    b.iter().filter(|x| !**x).count() as f64 / b.len() as f64
}

/// 投影円の方向(x, y)の並び(`blocked` と同じ順)
pub fn ray_xy() -> impl Iterator<Item = [f64; 2]> {
    rays().iter().map(|d| [d[0], d[1]])
}

/// 道路斜線の勾配と適用距離 m(住居系 1.25、それ以外 1.5。適用距離は容積率 200% 以下の 20 m)
pub fn road_slope(zone: &str) -> (f64, f64) {
    if zone.contains("住居") || zone.contains("田園") {
        (1.25, 20.0)
    } else {
        (1.5, 20.0)
    }
}

/// 斜線の種類
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlantKind {
    Road,
    Neighbor,
    North,
}

impl SlantKind {
    pub fn label(self) -> &'static str {
        match self {
            SlantKind::Road => "道路",
            SlantKind::Neighbor => "隣地",
            SlantKind::North => "北側",
        }
    }
}

/// 隣地斜線の (立ち上がり高さ m, 勾配)。低層住居専用・田園住居にはない。住居系は 20 m・1.25、他は 31 m・2.5
pub fn neighbor_slope(zone: &str) -> Option<(f64, f64)> {
    if zone.contains("低層") || zone.contains("田園") {
        None
    } else if zone.contains("住居") {
        Some((20.0, 1.25))
    } else {
        Some((31.0, 2.5))
    }
}

/// 北側斜線の (立ち上がり高さ m, 勾配)。低層住居専用・田園住居は 5 m、中高層住居専用は 10 m、勾配は 1.25
pub fn north_slope(zone: &str) -> Option<(f64, f64)> {
    if zone.contains("低層") || zone.contains("田園") {
        Some((5.0, 1.25))
    } else if zone.contains("中高層") {
        Some((10.0, 1.25))
    } else {
        None
    }
}

/// 1 つの境界線に対する、1 種類の斜線の算定領域
#[derive(Clone, Debug)]
pub struct Region {
    pub kind: SlantKind,
    /// 境界線の番号(0 始まり)
    pub edge: usize,
    pub width: f64,
    pub k: f64,
    pub reach: f64,
    /// 斜線の立ち上がり高さ m(道路は 0)。測定点の高さでもある
    pub base_h: f64,
    /// 後退距離 m(計画建築物の境界線からの最小距離)
    pub setback: f64,
    pub a: P2,
    pub u: P2,
    pub n: P2,
    pub len: f64,
    /// 適合建築物
    pub conform: Option<Prism>,
    /// 計画建築物(算定領域に入る部分)
    pub plan: Vec<Prism>,
    /// 測定点(境界線の外側の線上)
    pub points: Vec<P2>,
    pub method: Method,
}

fn clip_half(poly: &[P2], n: P2, c: f64) -> Vec<P2> {
    // n·p >= c を残す
    let f = |p: P2| n[0] * p[0] + n[1] * p[1] - c;
    let mut out = Vec::new();
    for i in 0..poly.len() {
        let (p, q) = (poly[i], poly[(i + 1) % poly.len()]);
        let (fp, fq) = (f(p), f(q));
        if fp >= 0.0 {
            out.push(p);
        }
        if (fp >= 0.0) != (fq >= 0.0) {
            let t = fp / (fp - fq);
            out.push([p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t]);
        }
    }
    out
}

// ---------------------------------------------------------------- 領域(分割線)

/// 分割線で分けた領域(図面の座標の凸多角形)。敷地の外接矩形を 300 m 広げた範囲を分ける
pub fn zone_regions(l: &Lot) -> Vec<Vec<P2>> {
    let (lo, hi) = if l.boundary.is_empty() {
        ([0.0; 2], [0.0; 2])
    } else {
        shadow::bbox(&l.boundary)
    };
    let m = 300.0;
    let mut cells = vec![vec![
        [lo[0] - m, lo[1] - m],
        [hi[0] + m, lo[1] - m],
        [hi[0] + m, hi[1] + m],
        [lo[0] - m, hi[1] + m],
    ]];
    for [a, b] in l.dividers.iter().take(20) {
        let n = [-(b[1] - a[1]), b[0] - a[0]];
        if n[0].hypot(n[1]) < 1e-9 {
            continue;
        }
        let c = n[0] * a[0] + n[1] * a[1];
        cells = cells
            .into_iter()
            .flat_map(|p| {
                [clip_half(&p, n, c), clip_half(&p, [-n[0], -n[1]], -c)]
                    .into_iter()
                    .filter(|q| q.len() >= 3 && shadow::area(q).abs() > 1e-6)
            })
            .collect();
    }
    cells
}

fn centroid(poly: &[P2]) -> P2 {
    let n = poly.len().max(1) as f64;
    poly.iter().fold([0.0; 2], |a, p| [a[0] + p[0] / n, a[1] + p[1] / n])
}

/// 点 `p` の領域の (用途地域, 地盤面高)。属性がなければ与条件の既定
pub fn attr_at(l: &Lot, p: P2) -> (String, f64) {
    if l.dividers.is_empty() && l.attrs.is_empty() {
        return (l.zone.clone(), l.ground);
    }
    let cells = zone_regions(l);
    let Some(c) = cells.iter().find(|c| shadow::inside(c, p)) else {
        return (l.zone.clone(), l.ground);
    };
    l.attrs
        .iter()
        .rev()
        .find(|a| shadow::inside(c, a.at))
        .map_or((l.zone.clone(), l.ground), |a| (a.zone.clone(), a.ground))
}

/// 領域 `i`(0 始まり)の属性を直す
pub fn set_region(l: &mut Lot, i: usize, zone: Option<String>, ground: Option<f64>) -> bool {
    let cells = zone_regions(l);
    let Some(c) = cells.get(i) else {
        return false;
    };
    let at = centroid(c);
    let (z0, g0) = attr_at(l, at);
    l.attrs.retain(|a| !shadow::inside(c, a.at));
    l.attrs.push(RegionAttr {
        at,
        zone: zone.unwrap_or(z0),
        ground: ground.unwrap_or(g0),
    });
    true
}

/// 日影の計算に渡す領域(真北上の座標)。用途地域ごとの規制と、平均地盤面との高低差
pub fn shade_zones(doc: &Document, site: &crate::Site) -> Vec<shadow::ZoneCell> {
    let Some((_, l)) = lot(doc) else {
        return vec![];
    };
    if l.dividers.is_empty() && l.attrs.is_empty() {
        return vec![];
    }
    zone_regions(&l)
        .into_iter()
        .map(|c| {
            let (zone, ground) = attr_at(&l, centroid(&c));
            let reg = if zone == l.zone {
                shadow::effective(site) // 敷地の用途地域は、日影の設定の上書きを尊重する
            } else {
                shadow::regulation(&zone)
            };
            shadow::ZoneCell {
                poly: c.iter().map(|p| to_true(*p, l.north)).collect(),
                reg: reg.filter(|_| shadow::regulation(&zone).is_some()),
                dground: ground - l.ground,
            }
        })
        .collect()
}

/// ブロックの高さを、そのブロックがある領域の地盤面と敷地の平均地盤面(`Lot.ground`)の差だけずらす
fn shifted(l: &Lot, bs: &[Block]) -> Vec<Block> {
    bs.iter()
        .map(|b| {
            let d = attr_at(l, centroid(&b.poly)).1 - l.ground;
            let mut b = b.clone();
            if d != 0.0 {
                b.top = b.eave() + d;
                b.base += d;
            }
            b
        })
        .collect()
}

/// 道路 `edge` に対する算定領域(道路斜線)。幅員のない道路は None
pub fn region(l: &Lot, bs: &[Block], edge: usize) -> Option<Region> {
    region_kind(l, bs, edge, SlantKind::Road)
}

/// 境界線 `edge` に対する、`kind` の斜線の算定領域・適合建築物・計画建築物・測定点を作る。その斜線がない境界線は None
pub fn region_kind(l: &Lot, bs: &[Block], edge: usize, kind: SlantKind) -> Option<Region> {
    let n = l.boundary.len();
    let e = l.edges.get(edge)?;
    if n < 3 {
        return None;
    }
    let (a, b) = (l.boundary[edge], l.boundary[(edge + 1) % n]);
    let len = (b[0] - a[0]).hypot(b[1] - a[1]);
    if len < 1e-6 {
        return None;
    }
    let u = [(b[0] - a[0]) / len, (b[1] - a[1]) / len];
    let sgn = shadow::area(&l.boundary).signum();
    let nn = [-u[1] * sgn, u[0] * sgn]; // 敷地の内向き
    let zone = attr_at(l, [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]).0;
    // (斜線の勾配, 立ち上がり高さ, 適用距離, 反対側までの距離)
    let (k, base_h, reach, off0) = match kind {
        SlantKind::Road if e.kind == EdgeKind::Road && e.width > 0.0 => {
            let (k, reach) = road_slope(&zone);
            (k, 0.0, reach, e.width)
        }
        SlantKind::Neighbor if e.kind == EdgeKind::Neighbor => {
            let (h, k) = neighbor_slope(&zone)?;
            (k, h, 1e3, 0.0)
        }
        SlantKind::North if matches!(e.kind, EdgeKind::Neighbor | EdgeKind::Road) => {
            let (h, k) = north_slope(&zone)?;
            // 真北に向いた境界線だけ(外向きの法線が真北から 45° 以内)。ponytail: 距離は真北方向ではなく境界線の法線で測る
            let north = to_true([0.0, 1.0], -l.north);
            if -(nn[0] * north[0] + nn[1] * north[1]) < std::f64::consts::FRAC_1_SQRT_2 {
                return None;
            }
            (k, h, 1e3, if e.kind == EdgeKind::Road { e.width } else { 0.0 })
        }
        _ => return None,
    };
    let w = |p: P2| {
        (
            (p[0] - a[0]) * u[0] + (p[1] - a[1]) * u[1],
            (p[0] - a[0]) * nn[0] + (p[1] - a[1]) * nn[1],
        )
    };
    // 辺に沿う範囲 [0, len] に切る
    let strip = |poly: &[P2], s0: f64, s1: f64, d0: f64, d1: f64| -> Vec<P2> {
        let mut p = poly.to_vec();
        for (nv, c) in [
            (u, a[0] * u[0] + a[1] * u[1] + s0),
            ([-u[0], -u[1]], -(a[0] * u[0] + a[1] * u[1] + s1)),
            (nn, a[0] * nn[0] + a[1] * nn[1] + d0),
            ([-nn[0], -nn[1]], -(a[0] * nn[0] + a[1] * nn[1] + d1)),
        ] {
            p = clip_half(&p, nv, c);
            if p.len() < 3 {
                return vec![];
            }
        }
        p
    };
    let lot_poly = shadow::hull(l.boundary.clone());
    // 計画建築物: 辺に沿う範囲で、適用距離までの部分
    let live: Vec<&Block> = bs
        .iter()
        .filter(|b| b.slant && !b.hollow && b.poly.len() >= 3)
        .collect();
    let mut plan = Vec::new();
    let mut setback = f64::MAX;
    for b in &live {
        let cl = strip(&shadow::hull(b.poly.clone()), 0.0, len, -1e9, 1e9);
        if cl.len() < 3 {
            continue;
        }
        setback = setback.min(cl.iter().map(|p| w(*p).1).fold(f64::MAX, f64::min).max(0.0));
        let (h0, g) = b.plane();
        plan.push((cl, b.base, h0, g));
    }
    let setback = if setback == f64::MAX { 0.0 } else { setback };
    let plan: Vec<Prism> = plan
        .into_iter()
        .filter_map(|(cl, base, h0, g)| {
            let cl = strip(&cl, 0.0, len, 0.0, setback + reach);
            (cl.len() >= 3).then_some(Prism { poly: cl, base, h0, g })
        })
        .collect();
    // 適合建築物: 後退距離だけ下がった所から適用距離まで、高さ = 立ち上がり + k (境界線からの距離 + 反対側までの距離 + 後退距離)
    let foot = strip(&lot_poly, 0.0, len, setback, setback + reach);
    let conform = (foot.len() >= 3).then(|| {
        let g = [k * nn[0], k * nn[1]];
        let h0 = base_h + k * (-(a[0] * nn[0] + a[1] * nn[1]) + off0 + setback);
        Prism {
            poly: foot,
            base: 0.0,
            h0,
            g,
        }
    });
    // 測定点: 反対側の線(後退距離ぶん外へずらした線)上。道路は幅員、隣地・北側は 立ち上がり高さ / 勾配 だけ外側
    let dist = off0 + base_h / k;
    let off = dist + setback;
    let step = (dist / 2.0).max(0.5);
    let ss: Vec<f64> = match l.method {
        Method::Jcba => {
            let cnt = (len / step).ceil().max(1.0) as usize;
            (0..=cnt).map(|i| len * i as f64 / cnt as f64).collect()
        }
        Method::Tokyo => {
            let mut v: Vec<f64> = (0..).map(|i| i as f64 * step).take_while(|s| *s < len - 1e-9).collect();
            v.push(len);
            v
        }
    };
    let points = ss
        .into_iter()
        .map(|s| [a[0] + u[0] * s - nn[0] * off, a[1] + u[1] * s - nn[1] * off])
        .collect();
    Some(Region {
        kind,
        edge,
        width: e.width,
        k,
        reach,
        base_h,
        setback,
        a,
        u,
        n: nn,
        len,
        conform,
        plan,
        points,
        method: l.method,
    })
}

/// 全境界線の算定領域(道路・隣地・北側の斜線)。ブロックの高さは領域ごとの地盤面で直してから使う
pub fn regions(l: &Lot, bs: &[Block]) -> Vec<Region> {
    let bs = shifted(l, bs);
    (0..l.edges.len())
        .flat_map(|i| {
            [SlantKind::Road, SlantKind::Neighbor, SlantKind::North]
                .into_iter()
                .filter_map(|k| region_kind(l, &bs, i, k))
                .collect::<Vec<_>>()
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq)]
pub struct SkyRow {
    pub kind: &'static str,
    /// 境界線の番号(1 始まり)と測定点の番号(1 始まり)
    pub edge: usize,
    pub no: usize,
    pub p: P2,
    /// 計1(方向の格子を数えるシステム計算)
    pub plan: f64,
    pub conform: f64,
    /// 計2(方位ごとの仰角から面積を求め、方式の小数処理をしたもの)
    pub plan2: f64,
    pub conform2: f64,
}

impl SkyRow {
    pub fn diff(&self) -> f64 {
        self.plan - self.conform
    }
    pub fn diff2(&self) -> f64 {
        self.plan2 - self.conform2
    }
    /// 計1・計2 のどちらも計画が適合以上
    pub fn ok(&self) -> bool {
        self.diff() >= -1e-9 && self.diff2() >= -1e-9
    }
}

/// 領域の全測定点の天空率(測定点の高さは道路面 = GL、隣地・北側は斜線の立ち上がり高さ)
pub fn sky_rows(r: &Region) -> Vec<SkyRow> {
    let conform: Vec<Prism> = r.conform.iter().cloned().collect();
    r.points
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let q = [p[0], p[1], r.base_h];
            SkyRow {
                kind: r.kind.label(),
                edge: r.edge + 1,
                no: i + 1,
                p: *p,
                plan: sky_rate(&r.plan, q),
                conform: sky_rate(&conform, q),
                plan2: r.method.round(sky_rate2(&r.plan, q)),
                conform2: r.method.round(sky_rate2(&conform, q)),
            }
        })
        .collect()
}

/// 結果表: 全行と、全部適合か。結果は (敷地, ブロック) のキャッシュ(1 つ)
pub fn sky_all(doc: &Document) -> Option<(Vec<Region>, Vec<SkyRow>)> {
    use std::sync::{Arc, Mutex};
    type Cache = Option<(String, Arc<(Vec<Region>, Vec<SkyRow>)>)>;
    static CACHE: Mutex<Cache> = Mutex::new(None);
    let (_, l) = lot(doc)?;
    let bs: Vec<Block> = blocks(doc).into_iter().map(|b| b.1).collect();
    let key = format!("{l:?}{bs:?}");
    let mut c = CACHE.lock().expect("lock");
    if let Some((k, v)) = c.as_ref()
        && *k == key
    {
        return Some((v.0.clone(), v.1.clone()));
    }
    let rs = regions(&l, &bs);
    if rs.is_empty() {
        return None;
    }
    let rows: Vec<SkyRow> = rs.iter().flat_map(sky_rows).collect();
    let v = Arc::new((rs, rows));
    *c = Some((key, v.clone()));
    Some((v.0.clone(), v.1.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<P2> {
        vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
    }

    fn lot10x20() -> Lot {
        // 10 m × 20 m の敷地。南の辺(0→1)が幅員 6 m の道路
        let mut l = Lot::default();
        for (a, b) in [
            ([0.0, 0.0], [10.0, 0.0]),
            ([10.0, 0.0], [10.0, 20.0]),
            ([10.0, 20.0], [0.0, 20.0]),
        ] {
            push_edge(&mut l, a, b);
        }
        l.edges[0] = Edge {
            kind: EdgeKind::Road,
            width: 6.0,
            height: 0.0,
        };
        l
    }

    #[test]
    fn 天空率_何もなければ1_高い壁なら半分() {
        let p = [0.0, 0.0, 0.0];
        assert_eq!(sky_rate(&[], p), 1.0);
        let wall = Prism::flat(rect(-1e5, 10.0, 1e5, 20.0), 0.0, 1e7);
        assert!((sky_rate(&[wall], p) - 0.5).abs() < 0.005);
    }

    #[test]
    fn 天空率_距離と同じ高さの無限壁は_1から_半_1引く_1_root2_を引いた値() {
        // 壁まで d = 10 m、高さ h = 10 m(仰角 45°)。遮られる割合 = (1 - 1/√2)/2 = 0.14645
        let p = [0.0, 0.0, 0.0];
        let wall = Prism::flat(rect(-1e5, 10.0, 1e5, 20.0), 0.0, 10.0);
        let want = 1.0 - 0.5 * (1.0 - 1.0 / 2f64.sqrt());
        assert!((sky_rate(&[wall], p) - want).abs() < 0.005, "{}", sky_rate(&[], p));
    }

    #[test]
    fn 三斜求積_10x6の矩形は_60() {
        let t = triangle_table(&rect(0.0, 0.0, 10.0, 6.0));
        assert_eq!(t.len(), 2);
        assert!((t.iter().map(|x| x.2).sum::<f64>() - 60.0).abs() < 1e-9);
    }

    #[test]
    fn 隅切は面積を_c二乗_割る2_だけ減らす() {
        let mut l = lot10x20();
        let a0 = lot_area(&l);
        assert!(chamfer(&mut l, 0, 2.0));
        assert_eq!(l.boundary.len(), 5);
        assert_eq!(l.edges.len(), 5);
        assert!((a0 - lot_area(&l) - 2.0).abs() < 1e-9);
        assert_eq!(l.edges[0].kind, EdgeKind::Chamfer);
    }

    #[test]
    fn 道路は敷地の外へ幅員だけ張り出す() {
        let (rs, xs) = roads(&lot10x20());
        assert_eq!(rs.len(), 1);
        assert!(xs.is_empty());
        let (lo, hi) = shadow::bbox(&rs[0]);
        assert!((lo[1] + 6.0).abs() < 1e-9 && hi[1].abs() < 1e-9, "{lo:?} {hi:?}");
    }

    #[test]
    fn 適合建築物は斜線どおり_高さは_1_25_かける_距離と幅員の和() {
        let l = lot10x20();
        let r = region(&l, &[], 0).unwrap();
        assert_eq!(r.setback, 0.0);
        let c = r.conform.as_ref().unwrap();
        // 道路境界(y=0)で 1.25×6 = 7.5 m、y=8 で 1.25×14 = 17.5 m
        assert!((c.height_at([5.0, 0.0]) - 7.5).abs() < 1e-9);
        assert!((c.height_at([5.0, 8.0]) - 17.5).abs() < 1e-9);
        // 測定点は反対側境界(y = -6)に、幅員の半分(3 m)以下の間隔: 10/3 → 4 区間で 5 点
        assert_eq!(r.points.len(), 5);
        assert!(r.points.iter().all(|p| (p[1] + 6.0).abs() < 1e-9));
    }

    #[test]
    fn 斜線いっぱいの計画は同じ天空率_ひと回り大きいと不適合() {
        let l = lot10x20();
        // 計画 = 高さ 7.5 m の箱(道路境界から奥行き 20 m)。適合建築物の方が高く天空が小さい → 適合
        let low = Block::new(rect(0.0, 0.0, 10.0, 20.0), 0, 0.0, 7.5);
        let rows = sky_rows(&region(&l, &[low], 0).unwrap());
        assert!(rows.iter().all(|r| r.ok()), "{rows:?}");
        // 計画 = 高さ 40 m の箱: 斜線を超えるので天空率が小さく不適合
        let tall = Block::new(rect(0.0, 0.0, 10.0, 20.0), 0, 0.0, 40.0);
        let rows = sky_rows(&region(&l, &[tall], 0).unwrap());
        assert!(rows.iter().all(|r| !r.ok()), "{rows:?}");
    }

    #[test]
    fn 後退距離は計画建築物の最小距離() {
        let l = lot10x20();
        let b = Block::new(rect(1.0, 3.0, 9.0, 15.0), 3, 3.0, 0.0);
        let r = region(&l, &[b], 0).unwrap();
        assert!((r.setback - 3.0).abs() < 1e-9);
        let c = r.conform.unwrap();
        // 適合建築物は 3 m 下がった所から。手前の高さ = 1.25 (6 + 3 + 3)
        assert!((c.height_at([5.0, 3.0]) - 1.25 * 12.0).abs() < 1e-9);
    }

    #[test]
    fn 片流れ屋根の最高部は軒_足す_勾配_かける_奥行き() {
        let mut b = Block::new(rect(0.0, 0.0, 10.0, 4.0), 0, 0.0, 6.0);
        b.roof_slope = 0.5;
        b.roof_dir = 90.0; // 北へ昇る
        assert!((b.height() - 8.0).abs() < 1e-9);
        assert!((b.eave() - 6.0).abs() < 1e-9);
    }

    fn lot_with(kinds: [EdgeKind; 4], zone: &str) -> Lot {
        // 10 m × 20 m。辺 0=南 1=東 2=北 3=西
        let mut l = lot10x20();
        push_edge(&mut l, [0.0, 20.0], [0.0, 0.0]);
        l.zone = zone.into();
        for (e, k) in l.edges.iter_mut().zip(kinds) {
            e.kind = k;
            e.width = if k == EdgeKind::Road { 6.0 } else { 0.0 };
        }
        l
    }

    #[test]
    fn 隣地斜線の適合建築物は_20m_足す_1_25_かける_距離() {
        let l = lot_with([EdgeKind::Neighbor; 4], "第一種住居地域");
        let r = region_kind(&l, &[], 1, SlantKind::Neighbor).unwrap(); // 東の辺
        assert_eq!((r.base_h, r.k), (20.0, 1.25));
        let c = r.conform.as_ref().unwrap();
        // 東の境界線(x=10)で 20 m、そこから西へ 8 m(x=2)で 20 + 1.25×8 = 30 m
        assert!((c.height_at([10.0, 5.0]) - 20.0).abs() < 1e-9);
        assert!((c.height_at([2.0, 5.0]) - 30.0).abs() < 1e-9);
        // 測定点は境界線の外 16 m(= 20/1.25)、高さ 20 m。間隔は 8 m 以下: 20/8 → 3 区間で 4 点
        assert_eq!(r.points.len(), 4);
        assert!(r.points.iter().all(|p| (p[0] - 26.0).abs() < 1e-9));
        assert_eq!(r.base_h, 20.0);
    }

    #[test]
    fn 隣地斜線は低層住居専用になく_商業は_31m_と_2_5() {
        let l = lot_with([EdgeKind::Neighbor; 4], "第一種低層住居専用地域");
        assert!(region_kind(&l, &[], 1, SlantKind::Neighbor).is_none());
        let l = lot_with([EdgeKind::Neighbor; 4], "商業地域");
        let r = region_kind(&l, &[], 1, SlantKind::Neighbor).unwrap();
        assert_eq!((r.base_h, r.k), (31.0, 2.5));
        assert!((r.points[0][0] - 10.0 - 12.4).abs() < 1e-9);
    }

    #[test]
    fn 北側斜線は真北の辺だけで_5m_足す_1_25_かける_距離() {
        let l = lot_with([EdgeKind::Neighbor; 4], "第一種低層住居専用地域");
        let regs = regions(&l, &[]);
        let north: Vec<_> = regs.iter().filter(|r| r.kind == SlantKind::North).collect();
        assert_eq!(north.len(), 1);
        let r = north[0];
        assert_eq!(r.edge, 2); // 北の辺(y = 20)
        let c = r.conform.as_ref().unwrap();
        // 北の境界線で 5 m、南へ 8 m(y=12)で 5 + 1.25×8 = 15 m
        assert!((c.height_at([5.0, 20.0]) - 5.0).abs() < 1e-9);
        assert!((c.height_at([5.0, 12.0]) - 15.0).abs() < 1e-9);
        // 測定点は北の境界線の 4 m(= 5/1.25)北、高さ 5 m
        assert!(r.points.iter().all(|p| (p[1] - 24.0).abs() < 1e-9));
        // 真北が 90° 回った図面では、北側は図面の東向きの辺になる
        let mut l2 = l.clone();
        l2.north = 90.0;
        let regs = regions(&l2, &[]);
        let n = regs.iter().find(|r| r.kind == SlantKind::North).unwrap();
        assert_eq!(
            n.edge, 3,
            "north=90 のとき真北は図面の西(+x から反時計回りに 90° 回した向き)"
        );
    }

    #[test]
    fn 北側斜線の天空率_斜線いっぱいの箱は適合_高い箱は不適合() {
        let l = lot_with([EdgeKind::Neighbor; 4], "第一種低層住居専用地域");
        // 計画 = 北端から 8 m 南まで、高さ 12 m(斜線 5 + 1.25×d は d=8 で 15 m 以上)
        let ok = Block::new(rect(0.0, 12.0, 10.0, 20.0), 0, 0.0, 5.0);
        let r = region_kind(&l, &[ok], 2, SlantKind::North).unwrap();
        assert!(sky_rows(&r).iter().all(|x| x.ok()));
        let tall = Block::new(rect(0.0, 12.0, 10.0, 20.0), 0, 0.0, 30.0);
        let r = region_kind(&l, &[tall], 2, SlantKind::North).unwrap();
        assert!(sky_rows(&r).iter().all(|x| !x.ok()));
    }

    #[test]
    fn 計2は計1と近く_無限壁の理論値に合う() {
        let wall = Prism::flat(rect(-1e5, 10.0, 1e5, 20.0), 0.0, 10.0);
        let want = 1.0 - 0.5 * (1.0 - 1.0 / 2f64.sqrt());
        let p = [0.0, 0.0, 0.0];
        assert!((sky_rate2(std::slice::from_ref(&wall), p) - want).abs() < 1e-3);
        assert!(
            (sky_rate2(&[wall], p) - sky_rate(&[Prism::flat(rect(-1e5, 10.0, 1e5, 20.0), 0.0, 10.0)], p)).abs() < 0.005
        );
        assert_eq!(sky_rate2(&[], p), 1.0);
        // 測定点より低い壁は遮らない
        let low = Prism::flat(rect(-1e5, 10.0, 1e5, 20.0), 0.0, 5.0);
        assert!((sky_rate2(&[low], [0.0, 0.0, 6.0]) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn 取扱方式で測定点の並びと計2の小数処理が変わる() {
        let mut l = lot10x20(); // 道路 W6 → 間隔 3 m、辺の長さ 10 m
        let jc = region(&l, &[], 0).unwrap();
        assert_eq!(jc.points.len(), 5); // 等分: 0, 2.5, 5, 7.5, 10
        l.method = Method::Tokyo;
        let tk = region(&l, &[], 0).unwrap();
        assert_eq!(tk.points.len(), 5); // 0, 3, 6, 9, 10
        assert!((tk.points[3][0] - 9.0).abs() < 1e-9 && (tk.points[4][0] - 10.0).abs() < 1e-9);
        assert!((Method::Jcba.round(0.123456) - 0.12346).abs() < 1e-12);
        assert!((Method::Tokyo.round(0.123456) - 0.12345).abs() < 1e-12);
        assert_eq!(Method::parse("東京方式"), Some(Method::Tokyo));
    }

    #[test]
    fn 分割線で領域が分かれ_領域ごとの用途地域と地盤面が引ける() {
        let mut l = lot10x20();
        l.dividers.push([[5.0, 0.0], [5.0, 1.0]]); // x = 5 の縦線
        assert_eq!(zone_regions(&l).len(), 2);
        assert!(set_region(&mut l, 0, Some("商業地域".into()), Some(1.5)));
        let (z0, g0) = attr_at(&l, [2.0, 10.0]);
        let (z1, g1) = attr_at(&l, [8.0, 10.0]);
        assert_ne!(z0, z1);
        assert_eq!((g0 == 1.5) as u8 + (g1 == 1.5) as u8, 1);
        // 分割線を足しても属性は点で保たれる
        l.dividers.push([[0.0, 10.0], [1.0, 10.0]]);
        assert_eq!(zone_regions(&l).len(), 4);
        let want = if z0 == "商業地域" { [2.0, 10.0] } else { [8.0, 10.0] };
        assert_eq!(attr_at(&l, want).0, "商業地域");
    }

    #[test]
    fn 地盤面が高いブロックは高さがその分高い扱いになる() {
        let mut l = lot10x20();
        l.dividers.push([[5.0, 0.0], [5.0, 1.0]]);
        let cells = zone_regions(&l);
        let i = cells.iter().position(|c| shadow::inside(c, [8.0, 10.0])).unwrap();
        set_region(&mut l, i, None, Some(2.0));
        let b = Block::new(rect(6.0, 2.0, 9.0, 10.0), 0, 0.0, 6.0);
        let s = shifted(&l, &[b]);
        assert!((s[0].eave() - 8.0).abs() < 1e-9 && (s[0].base - 2.0).abs() < 1e-9);
    }
}
