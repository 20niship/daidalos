//! 平面図の自動生成: レベルの上 1 m で 3D モデルを水平に切り、切断面・通り芯・寸法・上部の配管を描く。

use daidalos_core::components::{Category, GridLine, Kind, Name};
use daidalos_core::{Document, ElementId};
use daidalos_geom::section::{Cut, Section};
use daidalos_geom::{Geom, Geometry};

use crate::ViewState;
use crate::drawing::{Anchor, Drawing, P2};

/// 切断する高さ(レベルから、m)
pub const CUT_HEIGHT: f64 = 1.0;

pub const INK: u32 = 0x1d2126;
pub const GRID: u32 = 0x8a929c;
/// 設備の塗り・ハッチ・輪郭と文字(表示側が配色を差し替えるときの元の色)
pub const EQUIP_FILL: u32 = 0xe3ebf5;
pub const EQUIP_HATCH: u32 = 0xa9bcd4;
pub const EQUIP_LINE: u32 = 0x4f6f96;

/// 平面図。`scale` は縮尺の分母(1 : 200 なら 200)
pub fn plan(doc: &Document, geom: &Geom, view: &ViewState, elevation: f64, scale: f64) -> Drawing {
    let mm = scale / 1000.0;
    let z = elevation + CUT_HEIGHT;
    let cut = Cut::Horizontal { z };
    let ink = crate::rgb(INK);
    let mut d = Drawing::default();
    let mut body = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);

    let mut ids: Vec<(ElementId, &Geometry)> = doc
        .query::<(&ElementId, &Geometry)>()
        .iter()
        .map(|(i, g)| (*i, g))
        .collect();
    ids.sort_by_key(|x| x.0);
    for (id, g) in ids {
        let cat = doc.get::<Category>(id).map(|c| c.0.as_str());
        if !view.visible(id, cat) {
            continue;
        }
        let kind = doc.get::<Kind>(id).copied();
        if g.bounds.min[2] > z {
            // 切断面より上の配管・ダクトは見上げの破線
            if matches!(kind, Some(Kind::Pipe | Kind::Duct))
                && let Some(m) = geom.library.get(g.mesh)
            {
                let b = m.bounds();
                let p = |t: f64| {
                    let q = g.transform.point([0.0, 0.0, t]);
                    [q[0], q[1]]
                };
                d.dashed(
                    Some(id),
                    crate::category_color(cat.unwrap_or("")),
                    p(b.min[2]),
                    p(b.max[2]),
                    0.35 * mm,
                );
            }
            continue;
        }
        if g.bounds.max[2] < z {
            continue;
        }
        let rings: Vec<Vec<Vec<P2>>> = match geom.section(doc, id, &cut) {
            Some(Section::Lines(segs)) => vec![loops(&segs)],
            Some(Section::Polygons(mp)) => mp
                .iter()
                .map(|p| {
                    std::iter::once(p.exterior())
                        .chain(p.interiors())
                        .map(|r| r.0[..r.0.len().saturating_sub(1)].iter().map(|c| [c.x, c.y]).collect())
                        .collect()
                })
                .collect(),
            // ponytail: 段 C の断面(カーネル)はまだ描かない。factory2 は段 C が 0 件
            Some(Section::Kernel(_)) | None => continue,
        };
        for r in rings.iter().filter(|r| !r.is_empty()) {
            for p in r.iter().flatten() {
                for k in 0..2 {
                    body.0[k] = body.0[k].min(p[k]);
                    body.1[k] = body.1[k].max(p[k]);
                }
            }
            if kind == Some(Kind::Equipment) {
                // 設備は見えがかりの薄い塗りとハッチ、名前
                d.fill(Some(id), crate::rgb(EQUIP_FILL), r.clone());
                d.hatch(Some(id), crate::rgb(EQUIP_HATCH), r, 2.0 * mm, 0.1 * mm);
                d.outline(Some(id), crate::rgb(EQUIP_LINE), r, 0.25 * mm);
                if let Some(n) = doc.get::<Name>(id) {
                    let c = centroid(&r[0]);
                    d.text(crate::rgb(EQUIP_LINE), c, 2.5 * mm, &n.0, Anchor::Center);
                }
            } else {
                // 切断面は黒く塗る(柱・壁)
                d.fill(Some(id), ink, r.clone());
                d.outline(Some(id), ink, r, 0.35 * mm);
            }
        }
    }

    // 通り芯は要素の下に描き、ピッキングでは要素を優先する
    let mut g = Drawing::default();
    grids(doc, view, &mut g, body, mm);
    d.items.splice(0..0, g.items);
    if body.0[0].is_finite() {
        let name = level_name(doc, elevation).unwrap_or_else(|| "レベル".into());
        // 通り芯の下端(外形から 25 mm)よりさらに下
        let at = [body.0[0], body.0[1] - 40.0 * mm];
        d.text(ink, at, 5.0 * mm, &format!("{name} 平面図"), Anchor::Left);
        d.line(
            None,
            ink,
            [at[0], at[1] - 4.0 * mm],
            [at[0] + 60.0 * mm, at[1] - 4.0 * mm],
            0.35 * mm,
        );
        d.text(
            ink,
            [at[0], at[1] - 8.0 * mm],
            3.0 * mm,
            &format!("S = 1 : {scale}"),
            Anchor::Left,
        );
    }
    d
}

/// 通り芯(一点鎖線)、通り芯記号(丸に名前)、通り芯間の寸法
fn grids(doc: &Document, view: &ViewState, d: &mut Drawing, body: (P2, P2), mm: f64) {
    let (gray, ink) = (crate::rgb(GRID), crate::rgb(INK));
    let r = 5.0 * mm;
    let mut xs = Vec::new();
    let mut ys = Vec::new();
    let mut gs: Vec<(ElementId, GridLine, String)> = doc
        .query::<(&ElementId, &GridLine, &Name)>()
        .iter()
        .map(|(i, g, n)| (*i, *g, n.0.clone()))
        .collect();
    gs.sort_by_key(|g| g.0);
    for (id, g, name) in gs {
        if !view.visible(id, doc.get::<Category>(id).map(|c| c.0.as_str())) {
            continue;
        }
        d.dashed(Some(id), gray, g.start, g.end, 0.18 * mm);
        // 記号は上端か左端(y − x の大きい方)の外側
        let (end, other) = if g.end[1] - g.end[0] >= g.start[1] - g.start[0] {
            (g.end, g.start)
        } else {
            (g.start, g.end)
        };
        let len = (end[0] - other[0]).hypot(end[1] - other[1]);
        let e = [(end[0] - other[0]) / len, (end[1] - other[1]) / len];
        let c = [end[0] + e[0] * r, end[1] + e[1] * r];
        d.circle(Some(id), ink, c, r, 0.25 * mm);
        d.text(ink, c, 3.5 * mm, &name, Anchor::Center);
        if g.start[0] == g.end[0] {
            xs.push(g.start[0]);
        } else if g.start[1] == g.end[1] {
            ys.push(g.start[1]);
        }
    }
    if !body.0[0].is_finite() {
        return;
    }
    xs.sort_by(f64::total_cmp);
    ys.sort_by(f64::total_cmp);
    let top = body.1[1];
    let left = body.0[0];
    for w in xs.windows(2) {
        d.dim(ink, [w[0], top], [w[1], top], [0.0, 1.0], 8.0 * mm, mm);
    }
    if let (Some(a), Some(b)) = (xs.first(), xs.last()) {
        d.dim(ink, [*a, top], [*b, top], [0.0, 1.0], 16.0 * mm, mm);
    }
    for w in ys.windows(2) {
        d.dim(ink, [left, w[0]], [left, w[1]], [-1.0, 0.0], 8.0 * mm, mm);
    }
    if let (Some(a), Some(b)) = (ys.first(), ys.last()) {
        d.dim(ink, [left, *a], [left, *b], [-1.0, 0.0], 16.0 * mm, mm);
    }
}

fn level_name(doc: &Document, elevation: f64) -> Option<String> {
    use daidalos_core::components::Elevation;
    doc.query::<(&Elevation, &Name)>()
        .iter()
        .find(|(e, _)| (e.0 - elevation).abs() < 1e-6)
        .map(|(_, n)| n.0.clone())
}

/// 線分をつないで閉じたループにする。面積の大きい順(最初が外周)
fn loops(segs: &[[P2; 2]]) -> Vec<Vec<P2>> {
    let close = |a: P2, b: P2| (a[0] - b[0]).abs() < 1e-7 && (a[1] - b[1]).abs() < 1e-7;
    let mut rest = segs.to_vec();
    let mut out = Vec::new();
    while let Some([a, b]) = rest.pop() {
        let mut l = vec![a, b];
        while let Some(i) = rest
            .iter()
            .position(|s| close(s[0], *l.last().expect("2 点以上")) || close(s[1], *l.last().expect("2 点以上")))
        {
            let s = rest.swap_remove(i);
            let next = if close(s[0], *l.last().expect("2 点以上")) {
                s[1]
            } else {
                s[0]
            };
            if close(next, l[0]) {
                break;
            }
            l.push(next);
        }
        if l.len() >= 3 {
            out.push(l);
        }
    }
    out.sort_by(|a, b| area(b).abs().total_cmp(&area(a).abs()));
    out
}

fn area(r: &[P2]) -> f64 {
    (0..r.len())
        .map(|i| {
            let (a, b) = (r[i], r[(i + 1) % r.len()]);
            a[0] * b[1] - b[0] * a[1]
        })
        .sum::<f64>()
        / 2.0
}

fn centroid(r: &[P2]) -> P2 {
    let n = r.len() as f64;
    [
        r.iter().map(|p| p[0]).sum::<f64>() / n,
        r.iter().map(|p| p[1]).sum::<f64>() / n,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Shape;

    #[test]
    fn factory2_plan_matches_mock() {
        let (doc, _, geom) = daidalos_testkit::factory2_with_geometry(None);
        let d = plan(&doc, &geom, &ViewState::default(), 0.0, 200.0);
        let fills_of = |k: Kind| {
            d.items
                .iter()
                .filter(|it| matches!(it.shape, Shape::Fill { .. }))
                .filter(|it| it.id.and_then(|i| doc.get::<Kind>(i).copied()) == Some(k))
                .count()
        };
        // 柱 45 本の切断面(角形鋼管は外周と穴で 1 つの塗り)
        assert_eq!(fills_of(Kind::Column), 45);
        assert_eq!(fills_of(Kind::Equipment), 14);
        assert!(fills_of(Kind::Wall) >= 24);
        let bubbles = d
            .items
            .iter()
            .filter(|it| matches!(it.shape, Shape::Circle { .. }))
            .count();
        assert_eq!(bubbles, 14);
        let labels: Vec<&str> = d
            .items
            .iter()
            .filter_map(|it| match &it.shape {
                Shape::Text { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        for l in [
            "X1",
            "X9",
            "YA",
            "YE",
            "10,000",
            "80,000",
            "40,000",
            "1FL 平面図",
            "S = 1 : 200",
        ] {
            assert!(labels.contains(&l), "{l} がない: {labels:?}");
        }
        // 冷却水・圧縮空気の配管は見上げの破線
        let pipes = d
            .items
            .iter()
            .filter(|it| matches!(it.shape, Shape::Line { dashed: true, .. }))
            .filter(|it| it.id.and_then(|i| doc.get::<Kind>(i).copied()) == Some(Kind::Pipe))
            .count();
        assert_eq!(pipes, 2);
    }

    #[test]
    fn pick_column_in_plan() {
        let (doc, _, geom) = daidalos_testkit::factory2_with_geometry(None);
        let d = plan(&doc, &geom, &ViewState::default(), 0.0, 200.0);
        let id = doc
            .query::<(&ElementId, &Name)>()
            .iter()
            .find(|(_, n)| n.0 == "柱 X3-YB")
            .map(|(i, _)| *i)
            .unwrap();
        // X3 = -20 m、YB = -10 m。柱の中心(穴)でも外形の内側として拾う
        assert_eq!(d.pick([-20.0 + 0.19, -10.0], 0.05), Some(id));
        assert_eq!(d.pick([-20.0, -10.0], 0.25), Some(id));
        // 何もない所
        assert_eq!(d.pick([-15.0, -5.0], 0.05), None);
        // 非表示のカテゴリは描かない
        let mut v = ViewState::default();
        v.toggle_category("構造柱");
        let d = plan(&doc, &geom, &v, 0.0, 200.0);
        assert_eq!(d.pick([-20.0 + 0.19, -10.0 + 0.19], 0.05), None);
    }
}
