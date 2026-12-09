//! 点群の表示: 平面図への重ね描き(点・ヒートマップ・当てはめた柱・差の注記)と、パネル。

use daidalos_core::components::{Name, Transform};
use daidalos_core::{Document, ElementId};
use daidalos_view::{Anchor, Drawing, Item};
use serde_json::{Value, json};

use crate::cmd::{Heat, heat_color};
use crate::{PcColumn, PcDeviation, latest, open_octree};

/// 平面図に重ねる項目(設備の上)。`scale` は縮尺の分母。LOD の予算は 4 万点
pub fn plan_items(doc: &Document, scale: f64) -> Vec<Item> {
    let mm = scale / 1000.0;
    let mut d = Drawing::default();
    let mut clouds: Vec<_> = doc
        .query::<(&ElementId, &crate::PointCloud)>()
        .iter()
        .map(|(i, p)| (*i, p.clone()))
        .collect();
    clouds.sort_by_key(|c| c.0);
    for (_, r) in clouds.iter().filter(|(_, r)| r.display.visible) {
        let dp = &r.display;
        let view = dp
            .region
            .map(|g| ([g[0], g[1], f64::NEG_INFINITY], [g[2], g[3], f64::INFINITY]));
        let Ok(c) = open_octree(&r.octree).and_then(|o| o.select(view, dp.density)) else {
            continue;
        };
        let heat = r.heat.then(|| Heat::new(doc));
        let (zlo, zhi) = (r.min[2], r.max[2].max(r.min[2] + 1e-6));
        for (i, p) in c.pts.iter().enumerate().filter(|(_, p)| !r.heat || p[2] > 0.4) {
            if dp.z_clip.is_some_and(|z| p[2] < z[0] || p[2] > z[1]) {
                continue;
            }
            if let Some(g) = dp.region
                && (p[0] < g[0] || p[0] > g[2] || p[1] < g[1] || p[1] > g[3])
            {
                continue;
            }
            let col = match heat.as_ref().and_then(|h| h.dist(*p)) {
                Some(v) => heat_color(v.abs(), r.tol),
                None if r.heat => [0.62, 0.64, 0.68, 0.5],
                None => match dp.color_mode.as_str() {
                    "mono" => [0.25, 0.3, 0.4, 1.0],
                    "height" => height_color((p[2] - zlo) / (zhi - zlo)),
                    _ => c.rgb.get(i).map_or([0.4, 0.4, 0.45, 1.0], |c| {
                        [c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0, 1.0]
                    }),
                },
            };
            d.line(None, col, [p[0], p[1]], [p[0] + dp.point_size, p[1]], dp.point_size);
        }
    }
    // 当てはめた柱(点線の輪郭)と、設計との差
    for (_, c) in doc.query::<(&ElementId, &PcColumn)>().iter() {
        let ring: Vec<[f64; 2]> = if c.shape == "cylinder" {
            (0..24)
                .map(|i| {
                    let a = std::f64::consts::TAU * i as f64 / 24.0;
                    [c.center[0] + c.w / 2.0 * a.cos(), c.center[1] + c.w / 2.0 * a.sin()]
                })
                .collect()
        } else {
            let (cs, sn) = (c.rot.cos(), c.rot.sin());
            [[-c.w, -c.d], [c.w, -c.d], [c.w, c.d], [-c.w, c.d]]
                .iter()
                .map(|p| {
                    [
                        c.center[0] + (p[0] * cs - p[1] * sn) / 2.0,
                        c.center[1] + (p[0] * sn + p[1] * cs) / 2.0,
                    ]
                })
                .collect()
        };
        for i in 0..ring.len() {
            d.dashed(
                None,
                [0.1, 0.1, 0.1, 1.0],
                ring[i],
                ring[(i + 1) % ring.len()],
                0.5 * mm,
            );
        }
    }
    for (id, dv, g) in doc
        .query::<(&ElementId, &PcDeviation, &daidalos_geom::Geometry)>()
        .iter()
    {
        let (a, b) = (g.bounds.min, g.bounds.max);
        d.fill(
            Some(*id),
            heat_color(dv.mag_mm, dv.tol_mm),
            vec![vec![[a[0], a[1]], [b[0], a[1]], [b[0], b[1]], [a[0], b[1]]]],
        );
    }
    for (_, dv, t) in doc.query::<(&ElementId, &PcDeviation, &Transform)>().iter() {
        if dv.mag_mm > dv.tol_mm {
            for i in 0..32 {
                let (a, b) = (
                    std::f64::consts::TAU * i as f64 / 32.0,
                    std::f64::consts::TAU * (i + 1) as f64 / 32.0,
                );
                let c = [t.translation[0], t.translation[1]];
                d.line(
                    None,
                    [0.85, 0.1, 0.1, 1.0],
                    [c[0] + a.cos(), c[1] + a.sin()],
                    [c[0] + b.cos(), c[1] + b.sin()],
                    0.6 * mm,
                );
            }
            d.text(
                [0.85, 0.1, 0.1, 1.0],
                [t.translation[0], t.translation[1] + 2.0],
                4.2 * mm,
                &format!("{:.0} mm", dv.mag_mm),
                Anchor::Center,
            );
        }
    }
    d.items
}

/// 標高の割合(0〜1)から青→緑→黄→赤
pub fn height_color(t: f64) -> [f32; 4] {
    let t = t.clamp(0.0, 1.0) as f32;
    let (r, g, b) = if t < 0.5 {
        (0.0, t * 2.0, 1.0 - t * 2.0)
    } else {
        ((t - 0.5) * 2.0, 1.0 - (t - 0.5) * 0.6, 0.0)
    };
    [r, g, b, 1.0]
}

/// 宣言的 UI: 点群の概要と、設計との差の一覧
pub fn panel(doc: &Document) -> Value {
    let Some((_, r)) = latest(doc) else {
        return json!({"type": "section", "title": "点群", "children": [{"type": "kv", "rows": [["状態", "pc.import で PLY・LAS を読み込みます"]]}]});
    };
    let mut rows: Vec<(String, f64, f64, f64)> = doc
        .query::<(&ElementId, &PcDeviation)>()
        .iter()
        .map(|(i, d)| {
            (
                doc.get::<Name>(*i).map_or(String::new(), |n| n.0.clone()),
                d.dx_mm,
                d.dy_mm,
                d.mag_mm,
            )
        })
        .collect();
    rows.sort_by(|a, b| b.3.total_cmp(&a.3));
    let over = rows.iter().filter(|r2| r2.3 > r.tol * 1e3).count();
    let fitted = doc.query::<&PcColumn>().iter().count();
    let mut ch = vec![json!({"type": "kv", "rows": [
        ["点数", format!("{}", r.count)],
        ["範囲", format!("{:.1} × {:.1} × {:.1} m", r.max[0] - r.min[0], r.max[1] - r.min[1], r.max[2] - r.min[2])],
        ["当てはめた柱", format!("{fitted} 本")],
        ["許容", format!("{:.0} mm(超過 {over} 本)", r.tol * 1e3)],
    ]})];
    if !rows.is_empty() {
        ch.push(json!({"type": "table", "columns": ["設計の柱", "dx mm", "dy mm", "差 mm"],
            "rows": rows.iter().take(12).map(|x| vec![x.0.clone(), format!("{:+.0}", x.1), format!("{:+.0}", x.2), format!("{:.0}", x.3)]).collect::<Vec<_>>()}));
        ch.push(json!({"type": "chart", "kind": "bar", "title": "差(大きい順 mm)", "series": rows.iter().take(12).map(|x| x.3).collect::<Vec<_>>()}));
    }
    json!({"type": "section", "title": "点群", "children": ch})
}
