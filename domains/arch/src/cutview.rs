//! 動的な断面(ライブカット): 切断線・奥行き・向きから 2D の断面図と、3D を切る箱を作る。

use daidalos_core::components::{Category, GridLine, Name};
use daidalos_core::{Document, ElementId};
use daidalos_geom::section::{Cut, Section};
use daidalos_geom::{Aabb, Geom, Geometry};
use daidalos_view::{Anchor, Drawing};

type P = [f64; 2];

const INK: [f32; 4] = [29.0 / 255.0, 33.0 / 255.0, 38.0 / 255.0, 1.0];
const GRAY: [f32; 4] = [0.45, 0.47, 0.5, 1.0];

/// 断面の見え方の設定
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CutOpts {
    /// 切断面から見る奥行き(m)
    pub depth: f64,
    /// 向きの反転(切断線の右側を見る)
    pub flip: bool,
    /// 下書き(切断位置のドラッグ中): 見えがかり・ハッチ・文字を省いて速く作る
    pub draft: bool,
}

impl Default for CutOpts {
    fn default() -> Self {
        CutOpts {
            depth: 6.0,
            flip: false,
            draft: false,
        }
    }
}

/// 切断線の座標系: (始点, 単位方向 e, 見る側の法線 n, 長さ)。`flip` なら始点と終点を入れ替える
pub fn frame(a: P, b: P, flip: bool) -> (P, P, P, f64) {
    let (a, b) = if flip { (b, a) } else { (a, b) };
    let len = (b[0] - a[0]).hypot(b[1] - a[1]).max(1e-9);
    let e = [(b[0] - a[0]) / len, (b[1] - a[1]) / len];
    (a, e, [-e[1], e[0]], len)
}

/// 切断線に直交する向きへ `d`(m)動かした切断線(反転しても同じ側へ動く = 画面の「右」ではなく切断線の左法線)
pub fn shifted(a: P, b: P, d: f64) -> (P, P) {
    let (_, _, n, _) = frame(a, b, false);
    ([a[0] + n[0] * d, a[1] + n[1] * d], [b[0] + n[0] * d, b[1] + n[1] * d])
}

/// 3D を切る箱(軸に平行な箱で近似する。斜めの断面は見る範囲の外接箱)。箱の外の要素は描かない
pub fn cut_box(model: &Aabb, a: P, b: P, opts: CutOpts) -> Aabb {
    let (o, e, n, len) = frame(a, b, opts.flip);
    let mut xy = Aabb::EMPTY;
    for (s, t) in [(0.0, 0.0), (len, 0.0), (len, opts.depth), (0.0, opts.depth)] {
        xy.add([o[0] + e[0] * s + n[0] * t, o[1] + e[1] * s + n[1] * t, 0.0]);
    }
    // 切断面の厚み分(接する要素を残す)
    Aabb {
        min: [xy.min[0] - 1e-3, xy.min[1] - 1e-3, model.min[2]],
        max: [xy.max[0] + 1e-3, xy.max[1] + 1e-3, model.max[2]],
    }
}

/// 水平断面の箱: 高さ `z` より上(`flip` なら下)を取り除く
pub fn cut_box_h(model: &Aabb, z: f64, flip: bool) -> Aabb {
    let (lo, hi) = if flip { (z, 1.0e4) } else { (-1.0e4, z + 1e-3) };
    Aabb {
        min: [model.min[0], model.min[1], lo],
        max: [model.max[0], model.max[1], hi],
    }
}

fn paint(cat: &str) -> (Option<[f32; 4]>, [f32; 4], f64, bool) {
    match cat {
        "基礎" | "砕石" | "捨てコン" | "外構" | "塀" => (Some([0.78, 0.78, 0.76, 1.0]), INK, 0.35, true),
        "外壁" | "内壁" | "床" | "壁" => (Some([0.9, 0.9, 0.87, 1.0]), INK, 0.35, false),
        "屋根" => (Some([0.55, 0.58, 0.64, 1.0]), INK, 0.3, false),
        _ => (Some([0.86, 0.72, 0.5, 1.0]), INK, 0.25, false),
    }
}

/// 断面図(横軸は切断線の始点からの距離、縦軸は高さ。m)。`scale` は縮尺の分母
pub fn cut_drawing(doc: &Document, geom: &Geom, a: P, b: P, scale: f64, opts: CutOpts) -> Drawing {
    let mm = scale / 1000.0;
    let (o, e, n, len) = frame(a, b, opts.flip);
    let cut = Cut::Vertical { origin: o, dir: e };
    let mut d = Drawing::default();
    let mut ids: Vec<ElementId> = doc.query::<(&ElementId, &Geometry)>().iter().map(|x| *x.0).collect();
    ids.sort();
    let (mut zlo, mut zhi) = (f64::INFINITY, f64::NEG_INFINITY);
    for id in ids {
        let Some(g) = doc.get::<Geometry>(id) else { continue };
        if g.bounds.is_empty() {
            continue;
        }
        let cat = doc.get::<Category>(id).map_or("", |c| c.0.as_str());
        if matches!(cat, "通り芯" | "レベル") {
            continue;
        }
        // 外接箱の切断線からの距離 t と、切断線に沿った位置 s の範囲
        let (mut t0, mut t1, mut s0, mut s1) = (f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY);
        for (x, y) in [
            (g.bounds.min[0], g.bounds.min[1]),
            (g.bounds.max[0], g.bounds.min[1]),
            (g.bounds.max[0], g.bounds.max[1]),
            (g.bounds.min[0], g.bounds.max[1]),
        ] {
            let (dx, dy) = (x - o[0], y - o[1]);
            let (s, t) = (dx * e[0] + dy * e[1], dx * n[0] + dy * n[1]);
            (s0, s1, t0, t1) = (s0.min(s), s1.max(s), t0.min(t), t1.max(t));
        }
        if s1 < -1e-6 || s0 > len + 1e-6 {
            continue;
        }
        if t0 > 1e-6 {
            // 切断面より奥: 奥行きの範囲なら見えがかり(外接箱の細線。ponytail: 外形のみ、奥の要素どうしの隠線処理はしない)
            if !opts.draft && t0 <= opts.depth {
                let (x0, x1) = (s0.max(0.0), s1.min(len));
                let ring = vec![
                    [x0, g.bounds.min[2]],
                    [x1, g.bounds.min[2]],
                    [x1, g.bounds.max[2]],
                    [x0, g.bounds.max[2]],
                ];
                d.outline(Some(id), GRAY, &[ring], 0.13 * mm);
                (zlo, zhi) = (zlo.min(g.bounds.min[2]), zhi.max(g.bounds.max[2]));
            }
            continue;
        }
        if t1 < -1e-6 {
            continue;
        }
        let (fill, line, w, hatch) = paint(cat);
        let sec = match doc.get::<crate::SlabDef>(id) {
            Some(s) => Some(Section::Polygons(daidalos_geom::section::layers(
                &daidalos_geom::tier_b::slab_layers(&s.outline, &s.holes, s.top, s.thickness),
                &cut,
            ))),
            None => geom.section(doc, id, &cut),
        };
        match sec {
            Some(Section::Polygons(mp)) => {
                for p in mp.iter() {
                    let rings: Vec<Vec<P>> = std::iter::once(p.exterior())
                        .chain(p.interiors())
                        .map(|r| r.0[..r.0.len().saturating_sub(1)].iter().map(|c| [c.x, c.y]).collect())
                        .collect();
                    if !rings[0].iter().any(|q| q[0] >= -1e-6 && q[0] <= len + 1e-6) {
                        continue;
                    }
                    for q in &rings[0] {
                        (zlo, zhi) = (zlo.min(q[1]), zhi.max(q[1]));
                    }
                    if let Some(f) = fill {
                        d.fill(Some(id), f, rings.clone());
                    }
                    d.outline(Some(id), line, &rings, w * mm);
                    if hatch && !opts.draft {
                        d.hatch(Some(id), GRAY, &rings, 2.5 * mm, 0.1 * mm);
                    }
                }
            }
            Some(Section::Lines(segs)) => {
                for s in segs.iter().filter(|s| s[0][0] >= -1e-6 && s[0][0] <= len + 1e-6) {
                    d.line(Some(id), line, s[0], s[1], w * mm);
                    (zlo, zhi) = (zlo.min(s[0][1]).min(s[1][1]), zhi.max(s[0][1]).max(s[1][1]));
                }
            }
            _ => {}
        }
    }
    if !zlo.is_finite() {
        (zlo, zhi) = (0.0, 3.0);
    }
    // レベル線(図の高さの範囲内)と、高さ寸法
    let lv: Vec<(String, f64)> = crate::levels(doc)
        .into_iter()
        .filter(|l| l.2 >= zlo - 1e-6 && l.2 <= zhi + 1e-6)
        .map(|l| (l.1, l.2))
        .collect();
    for (name, z) in &lv {
        d.dashed(None, GRAY, [-0.5, *z], [len + 0.5, *z], 0.15 * mm);
        let t = if z.abs() < 1e-6 {
            "±0".to_string()
        } else {
            format!("{:+.0}", z * 1000.0)
        };
        if !opts.draft {
            d.text(
                INK,
                [len + 0.5 + 1.0 * mm, *z],
                2.6 * mm,
                &format!("{name}  {t}"),
                Anchor::Left,
            );
        }
    }
    if !opts.draft {
        let mut zs: Vec<f64> = lv.iter().map(|l| l.1).collect();
        zs.extend([zlo, zhi]);
        zs.sort_by(f64::total_cmp);
        zs.dedup_by(|a, b| (*a - *b).abs() < 1e-3);
        for w in zs.windows(2) {
            d.dim(INK, [-0.5, w[0]], [-0.5, w[1]], [-1.0, 0.0], 8.0 * mm, mm);
        }
        // 全長の寸法と通り芯(切断線と交わるもの)
        d.dim(INK, [0.0, zlo], [len, zlo], [0.0, -1.0], 8.0 * mm, mm);
        let mut grids: Vec<(String, GridLine)> = doc
            .query::<(&Name, &GridLine)>()
            .iter()
            .map(|(n, g)| (n.0.clone(), *g))
            .collect();
        grids.sort_by(|x, y| x.0.cmp(&y.0));
        for (name, g) in grids {
            let gd = [g.end[0] - g.start[0], g.end[1] - g.start[1]];
            let cr = e[0] * gd[1] - e[1] * gd[0];
            if cr.abs() < 1e-9 {
                continue;
            }
            let s = ((g.start[0] - o[0]) * gd[1] - (g.start[1] - o[1]) * gd[0]) / cr;
            if (0.0..=len).contains(&s) {
                d.dashed(None, GRAY, [s, zlo - 3.0 * mm], [s, zhi + 8.0 * mm], 0.12 * mm);
                d.circle(None, INK, [s, zhi + 13.0 * mm], 5.0 * mm, 0.25 * mm);
                d.text(INK, [s, zhi + 13.0 * mm], 3.5 * mm, &name, Anchor::Center);
            }
        }
    }
    // 断面記号(両端)と表題
    for (s, t) in [(0.0, "A"), (len, "A'")] {
        d.circle(None, INK, [s, zhi + 28.0 * mm], 4.0 * mm, 0.3 * mm);
        d.text(INK, [s, zhi + 28.0 * mm], 3.2 * mm, t, Anchor::Center);
    }
    d.text(INK, [0.0, zlo - 22.0 * mm], 5.0 * mm, "断面図 A-A'", Anchor::Left);
    d.text(
        INK,
        [0.0, zlo - 27.0 * mm],
        3.0 * mm,
        &format!("S = 1 : {scale}"),
        Anchor::Left,
    );
    d
}
