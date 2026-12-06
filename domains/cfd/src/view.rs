//! 流体の表示: 断面のコンター(turbo)・流線・プローブ・境界条件の図面と、宣言的 UI のパネル。座標は m、y が上。

use daidalos_core::{Document, ElementId};
use daidalos_view::{Anchor, Drawing, Item, Shape, rgb};
use serde_json::{Value, json};

use crate::lbm::{FLUID, SOLID};
use crate::{BoundaryCondition, CfdDomain, CfdProbe, CfdResult, HeatSource, domain, result};

/// Google の turbo カラーマップ(多項式近似)。`t` は 0〜1
pub fn turbo(t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    let t2 = t * t;
    let t3 = t2 * t;
    let t4 = t2 * t2;
    let t5 = t4 * t;
    [
        0.13572138 + 4.6153926 * t - 42.66032 * t2 + 132.13108 * t3 - 152.94239 * t4 + 59.28638 * t5,
        0.09140261 + 2.19418 * t + 4.84296 * t2 - 14.18503 * t3 + 4.27805 * t4 + 2.53377 * t5,
        0.1066733 + 12.64194 * t - 60.58204 * t2 + 110.36277 * t3 - 89.9031 * t4 + 27.34824 * t5,
    ]
    .map(|v| v.clamp(0.0, 1.0))
}

fn ink() -> [f32; 4] {
    rgb(daidalos_view::plan::INK)
}

fn cell_rect(d: &mut Drawing, col: [f32; 4], x0: f64, y0: f64, x1: f64, y1: f64) {
    let ring = vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]];
    let tris = vec![[ring[0], ring[1], ring[2]], [ring[0], ring[2], ring[3]]];
    d.items.push(Item {
        id: None,
        color: col,
        shape: Shape::Fill {
            rings: vec![ring],
            tris,
        },
    });
}

/// 区切りのよい上限(1・2・2.5・5 × 10^n)
fn nice_ceil(v: f64) -> f64 {
    if v <= 0.0 {
        return 1.0;
    }
    let e = 10f64.powf(v.log10().floor());
    [1.0, 1.2, 1.5, 2.0, 2.5, 3.0, 4.0, 5.0, 6.0, 8.0, 10.0]
        .iter()
        .map(|m| m * e)
        .find(|x| *x >= v * 0.999)
        .unwrap_or(10.0 * e)
}

/// 断面(高さ `z`)の格子番号
fn layer(r: &CfdResult, z: f64) -> usize {
    (((z - r.origin[2]) / r.cell).floor().max(0.0) as usize).min(r.n[2] - 1)
}

/// 断面の (u, v) を位置(m)で双一次補間。障害物の格子は 0 として扱う
fn sample_uv(r: &CfdResult, k: usize, p: [f64; 2]) -> Option<[f64; 2]> {
    let fx = (p[0] - r.origin[0]) / r.cell - 0.5;
    let fy = (p[1] - r.origin[1]) / r.cell - 0.5;
    if fx < -0.5 || fy < -0.5 || fx > r.n[0] as f64 - 0.5 || fy > r.n[1] as f64 - 0.5 {
        return None;
    }
    let (x0, y0) = (fx.floor().max(0.0) as usize, fy.floor().max(0.0) as usize);
    let (x1, y1) = ((x0 + 1).min(r.n[0] - 1), (y0 + 1).min(r.n[1] - 1));
    let (tx, ty) = ((fx - x0 as f64).clamp(0.0, 1.0), (fy - y0 as f64).clamp(0.0, 1.0));
    let mut out = [0.0; 2];
    for (xx, yy, w) in [
        (x0, y0, (1.0 - tx) * (1.0 - ty)),
        (x1, y0, tx * (1.0 - ty)),
        (x0, y1, (1.0 - tx) * ty),
        (x1, y1, tx * ty),
    ] {
        let i = r.idx(xx, yy, k);
        if r.flags[i] == SOLID {
            continue;
        }
        out[0] += w * r.u[i] as f64;
        out[1] += w * r.v[i] as f64;
    }
    Some(out)
}

/// 流線(断面の面内成分)。始点から前後に RK2 で追う
fn streamline(r: &CfdResult, k: usize, seed: [f64; 2]) -> Vec<[f64; 2]> {
    let mut line = vec![seed];
    let h = r.cell * 0.4;
    let mut p = seed;
    for _ in 0..900 {
        let Some(v1) = sample_uv(r, k, p) else { break };
        let s1 = v1[0].hypot(v1[1]);
        if s1 < 0.01 {
            break;
        }
        let mid = [p[0] + v1[0] / s1 * h / 2.0, p[1] + v1[1] / s1 * h / 2.0];
        let Some(v2) = sample_uv(r, k, mid) else { break };
        let s2 = v2[0].hypot(v2[1]).max(1e-9);
        p = [p[0] + v2[0] / s2 * h, p[1] + v2[1] / s2 * h];
        let i = r.cell_of([p[0], p[1], r.origin[2] + (k as f64 + 0.5) * r.cell]);
        if i.is_none_or(|i| r.flags[i] == SOLID) {
            break;
        }
        line.push(p);
    }
    line
}

/// 断面コンターの図面(`cfd:contour`)。領域がなければ None。結果がなければ、領域・障害物・境界条件だけ
pub fn sheet(doc: &Document, _kind: &str) -> Option<Vec<Item>> {
    let (_, dom) = domain(doc)?;
    let res = result(doc).map(|r| r.1);
    let mut d = Drawing::default();
    let u = ((dom.max[0] - dom.min[0]) / 52.0).max(0.4);
    let ink = ink();
    let cell = dom.cell;
    let n: [usize; 2] = [0, 1].map(|k| (((dom.max[k] - dom.min[k]) / cell).round() as usize).max(1));
    let speed_mode = dom.quantity == "speed";
    let mut vmax = 1.0;
    let mut vmin = 0.0;
    let k = res.as_ref().map(|r| layer(r, dom.slice_z));
    if let (Some(r), Some(k)) = (&res, k) {
        let vals: Vec<f64> = (0..r.n[0] * r.n[1])
            .map(|c| r.idx(c % r.n[0], c / r.n[0], k))
            .filter(|&i| r.flags[i] != SOLID)
            .map(|i| {
                if speed_mode {
                    r.speed(i) as f64
                } else {
                    r.temp[i] as f64
                }
            })
            .collect();
        if speed_mode {
            let mut s = vals.clone();
            s.sort_by(f64::total_cmp);
            // 噴流の根元の外れ値で全体が暗くならないように、上位 0.5 % は切る
            vmax = nice_ceil(s.get(((s.len() as f64) * 0.995) as usize).copied().unwrap_or(1.0));
        } else {
            let (lo, hi) = vals
                .iter()
                .fold((f64::MAX, f64::MIN), |(a, b), v| (a.min(*v), b.max(*v)));
            vmin = lo.floor();
            vmax = (hi.ceil()).max(vmin + 1.0);
        }
        for iy in 0..r.n[1] {
            for ix in 0..r.n[0] {
                let i = r.idx(ix, iy, k);
                let col = if r.flags[i] == SOLID {
                    rgb(0x3b4350)
                } else {
                    let v = if speed_mode {
                        r.speed(i) as f64
                    } else {
                        r.temp[i] as f64
                    };
                    let c = turbo(((v - vmin) / (vmax - vmin)) as f32);
                    [c[0], c[1], c[2], 1.0]
                };
                let (x0, y0) = (r.origin[0] + ix as f64 * cell, r.origin[1] + iy as f64 * cell);
                cell_rect(
                    &mut d,
                    col,
                    x0 - 0.01 * cell,
                    y0 - 0.01 * cell,
                    x0 + 1.01 * cell,
                    y0 + 1.01 * cell,
                );
            }
        }
    } else {
        cell_rect(&mut d, rgb(0xe9edf2), dom.min[0], dom.min[1], dom.max[0], dom.max[1]);
        let m = crate::build(doc).ok();
        if let Some(m) = &m {
            for iy in 0..m.n[1] {
                for ix in 0..m.n[0] {
                    if m.flags[m.idx(ix, iy, layer_of(&dom, dom.slice_z, m.n[2]))] == SOLID {
                        let (x0, y0) = (m.origin[0] + ix as f64 * cell, m.origin[1] + iy as f64 * cell);
                        cell_rect(&mut d, rgb(0x3b4350), x0, y0, x0 + cell, y0 + cell);
                    }
                }
            }
        }
        d.text(
            ink,
            [
                (dom.min[0] + dom.max[0]) / 2.0,
                (dom.min[1] + dom.max[1]) / 2.0 + 10.0 * u,
            ],
            1.6 * u,
            "まだ解析していません(解析を実行)",
            Anchor::Center,
        );
    }
    // 領域の枠
    let outline = vec![
        [dom.min[0], dom.min[1]],
        [dom.max[0], dom.min[1]],
        [dom.max[0], dom.max[1]],
        [dom.min[0], dom.max[1]],
    ];
    d.outline(None, ink, &[outline], 0.25);
    // 発熱源の kW
    let mut hs: Vec<(ElementId, HeatSource)> = doc
        .query::<(&ElementId, &HeatSource)>()
        .iter()
        .map(|(i, h)| (*i, h.clone()))
        .collect();
    hs.sort_by_key(|h| h.0);
    for (_, h) in &hs {
        if dom.slice_z >= h.at[2] - h.size[2] / 2.0 - 0.01 && dom.slice_z <= h.at[2] + h.size[2] / 2.0 + 0.01 {
            d.text(
                rgb(0xffffff),
                [h.at[0], h.at[1]],
                0.9 * u,
                &format!("{:.0} kW", h.kw),
                Anchor::Center,
            );
        }
    }
    // 流線
    if let (Some(r), Some(k), true) = (&res, k, dom.stream) {
        let mut seeds: Vec<[f64; 2]> = Vec::new();
        let step = (r.cell * 6.0).max(4.0);
        let mut y = dom.min[1] + step / 2.0;
        while y < dom.max[1] {
            let mut x = dom.min[0] + step / 2.0;
            while x < dom.max[0] {
                seeds.push([x, y]);
                x += step;
            }
            y += step;
        }
        for (_, bc) in bcs(doc).iter().filter(|b| b.1.role == "supply") {
            for s in 0..5 {
                seeds.push([
                    bc.at[0] + (s as f64 - 2.0) * bc.size[0].max(cell) / 5.0,
                    bc.at[1]
                        + if bc.at[1] > dom.min[1] + (dom.max[1] - dom.min[1]) / 2.0 {
                            -cell
                        } else {
                            cell
                        },
                ]);
            }
        }
        for s in seeds {
            let l = streamline(r, k, s);
            for w in l.windows(2) {
                d.line(None, [1.0, 1.0, 1.0, 0.85], w[0], w[1], 0.1 * u);
            }
        }
    }
    // 境界条件の注記
    let mid = (dom.min[1] + dom.max[1]) / 2.0;
    for (_, b) in bcs(doc) {
        let up = b.at[1] > mid;
        let y = if up { dom.max[1] + 1.4 * u } else { dom.min[1] - 1.4 * u };
        let (col, txt) = if b.role == "supply" {
            (
                rgb(0x1f6fc4),
                format!("{} {:.1} m³/s {:.0} ℃", b.label, b.flow / 3600.0, b.temp),
            )
        } else {
            (rgb(0xc4372b), format!("{} {:.1} m³/s", b.label, b.flow / 3600.0))
        };
        let w = b.size[0].max(cell);
        d.line(
            None,
            col,
            [b.at[0] - w / 2.0, if up { dom.max[1] } else { dom.min[1] }],
            [b.at[0] + w / 2.0, if up { dom.max[1] } else { dom.min[1] }],
            0.5 * u,
        );
        d.text(col, [b.at[0], y], 1.0 * u, &txt, Anchor::Center);
    }
    // プローブ
    let mut ps: Vec<(ElementId, CfdProbe)> = doc
        .query::<(&ElementId, &CfdProbe)>()
        .iter()
        .map(|(i, p)| (*i, p.clone()))
        .collect();
    ps.sort_by_key(|p| p.0);
    for (_, p) in &ps {
        d.circle(None, rgb(0x000000), [p.at[0], p.at[1]], 0.5 * u, 0.2 * u);
        let val = res.as_ref().and_then(|r| {
            r.cell_of(p.at)
                .map(|c| format!("{} {:.2} m/s {:.1} ℃", p.name, r.speed(c), r.temp[c]))
        });
        d.text(
            ink,
            [p.at[0] + 0.8 * u, p.at[1] + 0.9 * u],
            0.95 * u,
            &val.unwrap_or_else(|| p.name.clone()),
            Anchor::Left,
        );
    }
    // カラーバー(右)
    let (bx, by0, bh) = (dom.max[0] + 3.0 * u, dom.min[1], dom.max[1] - dom.min[1]);
    if res.is_some() {
        let seg = 40;
        for s in 0..seg {
            let c = turbo(s as f32 / (seg - 1) as f32);
            cell_rect(
                &mut d,
                [c[0], c[1], c[2], 1.0],
                bx,
                by0 + bh * s as f64 / seg as f64,
                bx + 1.4 * u,
                by0 + bh * (s + 1) as f64 / seg as f64 + 0.01,
            );
        }
        for t in 0..=5 {
            let v = vmin + (vmax - vmin) * t as f64 / 5.0;
            d.text(
                ink,
                [bx + 2.0 * u, by0 + bh * t as f64 / 5.0],
                0.9 * u,
                &format!("{v:.1}"),
                Anchor::Left,
            );
        }
        d.text(
            ink,
            [bx, by0 + bh + 1.4 * u],
            1.0 * u,
            if speed_mode { "|U| [m/s]" } else { "T [℃]" },
            Anchor::Left,
        );
    }
    // 表題
    let sub = res
        .as_ref()
        .map_or(String::new(), |r| format!("  定常解(t = {:.0} s)", r.physical_s));
    d.text(
        ink,
        [dom.min[0] + (dom.max[0] - dom.min[0]) / 2.0, dom.min[1] - 4.5 * u],
        1.2 * u,
        &format!(
            "断面 Z = {:.1} m  {}{}",
            dom.slice_z,
            if speed_mode { "風速 |U|" } else { "温度 T" },
            sub
        ),
        Anchor::Center,
    );
    let _ = n;
    Some(d.items)
}

fn layer_of(d: &CfdDomain, z: f64, nz: usize) -> usize {
    (((z - d.min[2]) / d.cell).floor().max(0.0) as usize).min(nz - 1)
}

fn bcs(doc: &Document) -> Vec<(ElementId, BoundaryCondition)> {
    let mut v: Vec<_> = doc
        .query::<(&ElementId, &BoundaryCondition)>()
        .iter()
        .map(|(i, b)| (*i, b.clone()))
        .collect();
    v.sort_by_key(|b| b.0);
    v
}

fn probes(doc: &Document) -> Vec<CfdProbe> {
    let mut v: Vec<_> = doc
        .query::<(&ElementId, &CfdProbe)>()
        .iter()
        .map(|(i, p)| (*i, p.clone()))
        .collect();
    v.sort_by_key(|p| p.0);
    v.into_iter().map(|p| p.1).collect()
}

/// 残差の履歴(log10)。チャート用
fn residual_series(r: &CfdResult) -> Vec<f64> {
    r.residual.iter().map(|v| (*v as f64).max(1e-9).log10()).collect()
}

fn conditions(doc: &Document) -> Value {
    let b = bcs(doc);
    let sup: Vec<_> = b.iter().filter(|b| b.1.role == "supply").collect();
    let ex: Vec<_> = b.iter().filter(|b| b.1.role != "supply").collect();
    let q = |v: &[&(ElementId, BoundaryCondition)]| v.iter().map(|b| b.1.flow).sum::<f64>() / 3600.0;
    let heat: Vec<f64> = doc.query::<&HeatSource>().iter().map(|h| h.kw).collect();
    json!({"type": "kv", "rows": [
        ["給気", format!("{} 口 計 {:.1} m³/s{}", sup.len(), q(&sup), sup.first().map_or(String::new(), |s| format!("・{:.0} ℃", s.1.temp)))],
        ["排気", format!("{} 口 計 {:.1} m³/s", ex.len(), q(&ex))],
        ["発熱", format!("{} 台・計 {:.0} kW", heat.len(), heat.iter().sum::<f64>())],
        ["壁", "断熱・滑りなし"],
    ]})
}

fn solver(doc: &Document) -> Value {
    let d = domain(doc).map(|d| d.1);
    let rows: Vec<Vec<String>> = match result(doc) {
        Some((_, r)) => vec![
            vec!["手法".into(), "LBM D3Q19 + Smagorinsky LES(CPU)".into()],
            vec![
                "格子".into(),
                format!("{} m・{} セル", r.cell, r.n[0] * r.n[1] * r.n[2]),
            ],
            vec![
                "計算時間".into(),
                format!("{:.1} 秒({} ステップ・物理 {:.0} 秒)", r.seconds, r.steps, r.physical_s),
            ],
            vec![
                "収束".into(),
                format!(
                    "残差 {:.1e} {}",
                    r.residual.last().copied().unwrap_or(0.0),
                    if r.converged { "(収束)" } else { "(打ち切り)" }
                ),
            ],
        ],
        None => vec![
            vec!["手法".into(), "LBM D3Q19 + Smagorinsky LES(CPU)".into()],
            vec!["格子".into(), d.map_or("領域なし".into(), |d| format!("{} m", d.cell))],
            vec!["状態".into(), "未解析".into()],
        ],
    };
    json!({"type": "table", "columns": ["ソルバー", ""], "rows": rows})
}

/// 右(プロパティ・結果)の宣言的 UI
pub fn panel(doc: &Document) -> Value {
    let mut ch = vec![conditions(doc), solver(doc)];
    if let Some((_, r)) = result(doc) {
        let n_fluid = r.flags.iter().filter(|f| **f == FLUID).count().max(1) as f64;
        let mean_t = (0..r.flags.len())
            .filter(|&i| r.flags[i] == FLUID)
            .map(|i| r.temp[i] as f64)
            .sum::<f64>()
            / n_fluid;
        let mean_u = (0..r.flags.len())
            .filter(|&i| r.flags[i] == FLUID)
            .map(|i| r.speed(i) as f64)
            .sum::<f64>()
            / n_fluid;
        ch.push(json!({"type": "kv", "rows": [
            ["室内の平均風速", format!("{mean_u:.2} m/s")],
            ["室内の平均温度", format!("{mean_t:.1} ℃")],
        ]}));
        if !r.residual.is_empty() {
            ch.push(json!({"type": "chart", "kind": "line", "title": "収束履歴(残差 log10)", "series": residual_series(&r)}));
        }
    }
    let ps = probes(doc);
    if !ps.is_empty() {
        let rows: Vec<Vec<String>> = ps
            .iter()
            .map(|p| {
                vec![
                    p.name.clone(),
                    format!("({:.0}, {:.0}, {:.1})", p.at[0], p.at[1], p.at[2]),
                    p.speed.last().map_or("—".into(), |v| format!("{v:.2}")),
                    p.temp.last().map_or("—".into(), |v| format!("{v:.1}")),
                ]
            })
            .collect();
        ch.push(json!({"type": "table", "columns": ["プローブ", "位置 m", "m/s", "℃"], "rows": rows}));
        if let Some(p) = ps.iter().find(|p| p.temp.len() > 1) {
            ch.push(json!({"type": "chart", "kind": "line", "title": format!("{} の温度の時系列 ℃", p.name), "series": p.temp}));
        }
    }
    json!({"type": "section", "title": "気流解析", "children": ch})
}

/// 左のサイドパネル: 表示する量・境界条件・操作
pub fn side_panel(doc: &Document) -> Value {
    let d = domain(doc).map(|d| d.1);
    let mut ch = Vec::new();
    if let Some(d) = &d {
        ch.push(json!({"type": "kv", "rows": [
            ["表示する量", if d.quantity == "speed" { "風速 |U| [m/s]" } else { "温度 T [℃]" }],
            ["断面の高さ", format!("Z = {:.1} m", d.slice_z)],
            ["流線", if d.stream { "表示" } else { "非表示" }],
        ]}));
    }
    ch.push(conditions(doc));
    if let Some((_, r)) = result(doc)
        && !r.residual.is_empty()
    {
        ch.push(
            json!({"type": "chart", "kind": "line", "title": "収束履歴(残差 log10)", "series": residual_series(&r)}),
        );
    }
    for (l, c) in [
        ("解析を実行", "cfd.run"),
        ("風速 / 温度を切り替え", "cfd.contour"),
        ("流線", "cfd.stream"),
        ("OpenFOAM で詳細解析", "ofoam.run"),
    ] {
        ch.push(json!({"type": "button", "label": l, "command": c}));
    }
    json!({"type": "section", "title": "気流解析", "children": ch})
}
