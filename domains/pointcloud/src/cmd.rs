//! `pc.*` コマンドの実装。書き込みは `plugin.toml` の `permissions.write` に宣言した component だけ。

use std::collections::HashMap;
use std::path::PathBuf;

use daidalos_command::{CommandError, Exec, Handler};
use daidalos_contrib::NativePlugin;
use daidalos_core::components::{Kind, Tint};
use daidalos_core::{Document, ElementId};
use daidalos_geom::Aabb;
use daidalos_geom::bvh::Bvh;
use serde_json::{Value, json};

use crate::fit::{Shape, fit_columns};
use crate::{Cloud, PcColumn, PcDeviation, PointCloud, filter, io, latest, octree};

/// 実装しているコマンド(シェルの「未実装」表示の判定に使う)
pub const COMMANDS: [&str; 7] = [
    "pc.terrain",
    "pc.import",
    "pc.filter",
    "pc.fit",
    "pc.compare",
    "pc.display",
    "pc.remove",
];

type R = Result<Value, CommandError>;

fn fail<T>(msg: impl Into<String>) -> Result<T, CommandError> {
    Err(CommandError::Failed(msg.into()))
}

#[derive(Default)]
pub struct Pointcloud;

/// 八分木・フィルタ後の点群の置き場。`DAIDALOS_PC_DIR` か、一時ディレクトリの下
pub fn pc_dir() -> PathBuf {
    std::env::var_os("DAIDALOS_PC_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("daidalos-pointcloud"))
}

fn num(cx: &Exec, k: &str) -> Option<f64> {
    cx.args().get(k).and_then(Value::as_f64)
}

fn text(cx: &Exec, k: &str) -> Option<String> {
    cx.args()
        .get(k)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(String::from)
}

/// 差の色: 0 = 青、許容 = 黄、許容の 2 倍以上 = 赤
pub fn heat_color(d: f64, tol: f64) -> [f32; 4] {
    let t = (d / tol / 2.0).clamp(0.0, 1.0) as f32;
    let (a, b, u) = if t < 0.5 {
        ([0.2, 0.5, 0.9], [0.96, 0.8, 0.18], t * 2.0)
    } else {
        ([0.96, 0.8, 0.18], [0.86, 0.15, 0.12], (t - 0.5) * 2.0)
    };
    [
        a[0] + (b[0] - a[0]) * u,
        a[1] + (b[1] - a[1]) * u,
        a[2] + (b[2] - a[2]) * u,
        1.0,
    ]
}

/// 設計の柱(`Category` が「点群」でない `Kind::Column`)の外接箱
pub fn design_columns(doc: &Document) -> Vec<(ElementId, Aabb)> {
    doc.query::<(&ElementId, &Kind, &daidalos_geom::Geometry)>()
        .iter()
        .filter(|(_, k, _)| **k == Kind::Column)
        .map(|(i, _, g)| (*i, g.bounds))
        .collect()
}

/// 点から設計の柱までの水平の距離(外側は外接箱まで、内側は一番近い面まで)の索引
pub struct Heat {
    bvh: Bvh,
    boxes: HashMap<ElementId, Aabb>,
}

impl Heat {
    pub fn new(doc: &Document) -> Heat {
        let v = design_columns(doc);
        Heat {
            boxes: v.iter().cloned().collect(),
            bvh: Bvh::new(v),
        }
    }

    /// 0.3 m 以内に設計の柱がなければ `None`
    pub fn dist(&self, p: [f64; 3]) -> Option<f64> {
        let r = 0.3;
        let q = Aabb {
            min: [p[0] - r, p[1] - r, p[2]],
            max: [p[0] + r, p[1] + r, p[2]],
        };
        self.bvh
            .query(&q)
            .into_iter()
            .map(|id| {
                let b = &self.boxes[&id];
                let e = [
                    (b.min[0] - p[0]).max(p[0] - b.max[0]),
                    (b.min[1] - p[1]).max(p[1] - b.max[1]),
                ];
                if e[0] > 0.0 || e[1] > 0.0 {
                    e[0].max(0.0).hypot(e[1].max(0.0))
                } else {
                    -e[0].max(e[1])
                }
            })
            .min_by(f64::total_cmp)
    }
}

impl Handler for Pointcloud {
    fn call(&self, command: &str, cx: &mut Exec<'_>) -> R {
        match command {
            "pc.terrain" => terrain(cx),
            "pc.import" => import(cx),
            "pc.filter" => filter_cmd(cx),
            "pc.fit" => fit(cx),
            "pc.compare" => compare(cx),
            "pc.display" => display(cx),
            "pc.remove" => remove(cx),
            _ => Err(CommandError::NotImplemented(command.into())),
        }
    }
}

impl NativePlugin for Pointcloud {}

fn make_ref(c: &Cloud, source: &str, tol: f64) -> Result<PointCloud, CommandError> {
    let stem = std::path::Path::new(source)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("cloud");
    let oct = pc_dir().join(format!("{stem}.ddoct")).to_string_lossy().to_string();
    octree::write(c, &oct).map_err(CommandError::Failed)?;
    let (min, max) = c.bounds();
    Ok(PointCloud {
        source: source.into(),
        octree: oct,
        count: c.pts.len() as u64,
        min,
        max,
        tol,
        heat: false,
        display: Default::default(),
    })
}

fn stamp(path: &str) -> Option<(u64, u64)> {
    let m = std::fs::metadata(path).ok()?;
    let t = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
    Some((t, m.len()))
}

/// 読み込み + 八分木への変換(重い処理。別スレッドから呼べる)。同じファイルの変換結果が残っていれば再利用する。
/// `prog` は進捗(0〜1)を受け、偽を返すとキャンセル。戻り値の bool は色の有無
pub fn prepare(path: &str, prog: &mut dyn FnMut(f32) -> bool) -> Result<(PointCloud, bool), String> {
    let stem = std::path::Path::new(path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("cloud");
    let oct = pc_dir().join(format!("{stem}.ddoct")).to_string_lossy().to_string();
    let meta = format!("{oct}.json");
    let st = stamp(path);
    if let Some(v) = std::fs::read(&meta)
        .ok()
        .and_then(|b| serde_json::from_slice::<(PointCloud, bool, Option<(u64, u64)>)>(&b).ok())
        && v.2 == st
        && v.0.source == path
        && std::path::Path::new(&oct).exists()
    {
        prog(1.0);
        return Ok((v.0, v.1));
    }
    if !prog(0.02) {
        return Err("キャンセルしました".into());
    }
    let c = io::read(path)?;
    if c.pts.is_empty() {
        return Err("点が 0 件です".into());
    }
    if !prog(0.1) {
        return Err("キャンセルしました".into());
    }
    octree::write_with(&c, &oct, &mut |v| prog(0.1 + v * 0.9))?;
    let (min, max) = c.bounds();
    let r = PointCloud {
        source: path.into(),
        octree: oct,
        count: c.pts.len() as u64,
        min,
        max,
        tol: 0.02,
        heat: false,
        display: Default::default(),
    };
    let rgb = !c.rgb.is_empty();
    if let Ok(b) = serde_json::to_vec(&(&r, rgb, st)) {
        let _ = std::fs::write(&meta, b);
    }
    Ok((r, rgb))
}

fn import(cx: &mut Exec) -> R {
    let Some(path) = text(cx, "path") else {
        return fail("path が必要です(ply・las)");
    };
    let (r, rgb) = prepare(&path, &mut |_| true).map_err(CommandError::Failed)?;
    let name = text(cx, "name").unwrap_or_else(|| {
        format!(
            "点群 {}",
            std::path::Path::new(&path)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("")
        )
    });
    let msg = format!(
        "{name}: {} 点を読み込み、八分木へ変換(範囲 {:.1}×{:.1}×{:.1} m、色{})",
        r.count,
        r.max[0] - r.min[0],
        r.max[1] - r.min[1],
        r.max[2] - r.min[2],
        if rgb { "あり" } else { "なし" }
    );
    let n = r.count;
    let id = cx.create(None, &name, "点群", None)?;
    cx.set(id, r)?;
    Ok(json!({"message": msg, "id": id.0, "count": n}))
}

/// 点群のリンク(要素)を削除する(Undo で戻る)。八分木のファイルは残す(再読み込みで再利用される)
fn remove(cx: &mut Exec) -> R {
    let Some(n) = text(cx, "name") else {
        return fail("name(点群の名前)が必要です");
    };
    let id = cx
        .doc()
        .query::<(&ElementId, &daidalos_core::components::Name, &PointCloud)>()
        .iter()
        .find(|(_, x, _)| x.0 == n)
        .map(|(i, _, _)| *i)
        .ok_or_else(|| CommandError::Failed(format!("点群 {n} がありません")))?;
    cx.despawn(id)?;
    Ok(json!({"message": format!("点群 {n} を削除しました")}))
}

/// 表示設定(`name` の点群。省略すると最新)。指定した項目だけ変える。`clear_z`・`clear_region` で制限を外す
fn display(cx: &mut Exec) -> R {
    let (id, mut r) = match text(cx, "name") {
        Some(n) => cx
            .doc()
            .query::<(&ElementId, &daidalos_core::components::Name, &PointCloud)>()
            .iter()
            .find(|(_, x, _)| x.0 == n)
            .map(|(i, _, p)| (*i, p.clone()))
            .ok_or_else(|| CommandError::Failed(format!("点群 {n} がありません")))?,
        None => latest(cx.doc()).ok_or_else(|| CommandError::Failed("点群がありません".into()))?,
    };
    let d = &mut r.display;
    let a = cx.args();
    if let Some(v) = a.get("visible").and_then(Value::as_bool) {
        d.visible = v;
    }
    if let Some(v) = text(cx, "color_mode") {
        if !["rgb", "height", "mono"].contains(&v.as_str()) {
            return fail("color_mode は rgb / height / mono です");
        }
        d.color_mode = v;
    }
    if let Some(v) = num(cx, "point_size") {
        d.point_size = v.max(0.005);
    }
    if let Some(v) = num(cx, "density") {
        d.density = (v as usize).clamp(1_000, 2_000_000);
    }
    match (num(cx, "z_lo"), num(cx, "z_hi")) {
        (Some(lo), Some(hi)) => d.z_clip = Some([lo.min(hi), lo.max(hi)]),
        _ if cx.args().get("clear_z") == Some(&Value::Bool(true)) => d.z_clip = None,
        _ => {}
    }
    match (num(cx, "x0"), num(cx, "y0"), num(cx, "x1"), num(cx, "y1")) {
        (Some(x0), Some(y0), Some(x1), Some(y1)) => d.region = Some([x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1)]),
        _ if cx.args().get("clear_region") == Some(&Value::Bool(true)) => d.region = None,
        _ => {}
    }
    cx.set(id, r)?;
    Ok(json!({"message": "点群の表示設定を変えました"}))
}

fn current(cx: &Exec) -> Result<(ElementId, PointCloud, Cloud), CommandError> {
    let (id, r) =
        latest(cx.doc()).ok_or_else(|| CommandError::Failed("先に pc.import で点群を読み込んでください".into()))?;
    let c = io::read(&r.source).map_err(CommandError::Failed)?;
    Ok((id, r, c))
}

fn filter_cmd(cx: &mut Exec) -> R {
    let (id, r, c) = current(cx)?;
    let mode = text(cx, "mode").unwrap_or_else(|| "outlier".into());
    let (out, what) = match mode.as_str() {
        "outlier" => {
            let (o, n) = filter::outliers(
                &c,
                num(cx, "k").unwrap_or(8.0) as usize,
                num(cx, "sigma").unwrap_or(3.0),
            );
            (o, format!("統計的外れ値 {n} 点を除去"))
        }
        "voxel" => {
            let h = num(cx, "voxel").unwrap_or(0.05);
            (filter::voxel(&c, h), format!("ボクセル {h} m でダウンサンプリング"))
        }
        "ground" => {
            let z = crate::fit::floor_z(&c) + num(cx, "above").unwrap_or(0.3);
            (
                filter::crop_z(&c, z, f64::INFINITY),
                format!("高さ {z:.2} m 以下(床)を除去"),
            )
        }
        m => return fail(format!("mode {m} は outlier / voxel / ground のどれかです")),
    };
    let stem = std::path::Path::new(&r.source)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("cloud");
    let src = pc_dir()
        .join(format!("{stem}.{mode}.ply"))
        .to_string_lossy()
        .to_string();
    io::write_ply(&out, &src).map_err(CommandError::Failed)?;
    let mut n = make_ref(&out, &src, r.tol)?;
    n.heat = r.heat;
    let msg = format!("{what}: {} → {} 点", c.pts.len(), out.pts.len());
    cx.set(id, n)?;
    Ok(json!({"message": msg, "before": c.pts.len(), "after": out.pts.len()}))
}

fn fit(cx: &mut Exec) -> R {
    let (_, _, c) = current(cx)?;
    let tol = num(cx, "tol").unwrap_or(0.02);
    let cols = fit_columns(&c, tol, num(cx, "min_pts").unwrap_or(300.0) as usize);
    if cols.is_empty() {
        return fail("柱を見つけられませんでした(床を含む点群か、点数・許容を確かめてください)");
    }
    let mut desc = Vec::new();
    for (i, col) in cols.iter().enumerate() {
        let name = format!("点群の柱 {}", i + 1);
        let id = cx.create(None, &name, "点群", None)?;
        let (shape, w, d, rot) = match &col.shape {
            Shape::Box { w, d, rot } => ("box", *w, *d, *rot),
            Shape::Cylinder { r } => ("cylinder", r * 2.0, r * 2.0, 0.0),
        };
        cx.set(
            id,
            PcColumn {
                center: col.center,
                z0: col.z0,
                z1: col.z1,
                shape: shape.into(),
                w,
                d,
                rot,
                score: col.score,
            },
        )?;
        desc.push(json!({"id": id.0, "name": name, "x": col.center[0], "y": col.center[1], "shape": shape, "w": w, "d": d, "score": col.score}));
    }
    let boxes = cols.iter().filter(|c| matches!(c.shape, Shape::Box { .. })).count();
    Ok(json!({
        "message": format!("柱を {} 本当てはめ(角柱 {boxes}・円柱 {})", cols.len(), cols.len() - boxes),
        "columns": desc,
    }))
}

fn compare(cx: &mut Exec) -> R {
    let tol_mm = num(cx, "tol_mm").unwrap_or(20.0);
    let fitted: Vec<(ElementId, [f64; 2], String)> = cx
        .doc()
        .query::<(&ElementId, &PcColumn, &daidalos_core::components::Name)>()
        .iter()
        .map(|(i, c, n)| (*i, c.center, n.0.clone()))
        .collect();
    if fitted.is_empty() {
        return fail("先に pc.fit で柱を当てはめてください");
    }
    let designs: Vec<(ElementId, [f64; 2])> = design_columns(cx.doc())
        .into_iter()
        .map(|(i, b)| (i, [(b.min[0] + b.max[0]) / 2.0, (b.min[1] + b.max[1]) / 2.0]))
        .collect();
    if designs.is_empty() {
        return fail("比べる設計の柱(形状つき)がありません");
    }
    let mut over = Vec::new();
    let mut n = 0;
    for (_, p, name) in &fitted {
        let Some((id, c)) = designs.iter().min_by(|a, b| {
            (a.1[0] - p[0])
                .hypot(a.1[1] - p[1])
                .total_cmp(&(b.1[0] - p[0]).hypot(b.1[1] - p[1]))
        }) else {
            continue;
        };
        let (dx, dy) = ((p[0] - c[0]) * 1e3, (p[1] - c[1]) * 1e3);
        if dx.hypot(dy) > 500.0 {
            continue; // 近くに設計の柱がない(別の物)
        }
        let mag = dx.hypot(dy);
        n += 1;
        cx.set(
            *id,
            PcDeviation {
                dx_mm: dx,
                dy_mm: dy,
                mag_mm: mag,
                tol_mm,
            },
        )?;
        cx.set(*id, Tint(heat_color(mag, tol_mm)))?;
        if mag > tol_mm {
            let dn = cx
                .doc()
                .get::<daidalos_core::components::Name>(*id)
                .map_or(String::new(), |x| x.0.clone());
            over.push(json!({"design": dn, "fitted": name, "dx_mm": dx, "dy_mm": dy, "mag_mm": mag}));
        }
    }
    if let Some((id, mut r)) = latest(cx.doc()) {
        r.heat = true;
        r.tol = tol_mm / 1e3;
        cx.set(id, r)?;
    }
    over.sort_by(|a, b| {
        b["mag_mm"]
            .as_f64()
            .partial_cmp(&a["mag_mm"].as_f64())
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let list: Vec<String> = over
        .iter()
        .map(|o| {
            format!(
                "{} {:.0} mm",
                o["design"].as_str().unwrap_or(""),
                o["mag_mm"].as_f64().unwrap_or(0.0)
            )
        })
        .collect();
    Ok(json!({
        "message": format!("設計との差: {n} 本を比較、許容 {tol_mm} mm 超 {} 本{}", over.len(), if list.is_empty() { String::new() } else { format!("({})", list.join("、")) }),
        "exceed": over,
    }))
}

/// 試験・手順確認用の合成の地形点群(うねる地面 + 建物・樹木)を作って読み込む
fn terrain(cx: &mut Exec) -> R {
    let (w, h) = (
        num(cx, "w").unwrap_or(400.0).clamp(20.0, 2000.0),
        num(cx, "h").unwrap_or(300.0).clamp(20.0, 2000.0),
    );
    let n = num(cx, "points").unwrap_or(200_000.0).clamp(1000.0, 5_000_000.0) as usize;
    let c = crate::synthetic::terrain_scan(w, h, n, 7);
    let path = pc_dir().join(format!("terrain-{n}.ply")).to_string_lossy().to_string();
    io::write_ply(&c, &path).map_err(CommandError::Failed)?;
    let r = make_ref(&c, &path, 0.02)?;
    let name = text(cx, "name").unwrap_or_else(|| "地形点群".into());
    let msg = format!(
        "{name}: 合成の地形点群 {} 点({w:.0}×{h:.0} m。建物 5・樹木 40 を含む)",
        c.pts.len()
    );
    let id = cx.create(None, &name, "点群", None)?;
    cx.set(id, r)?;
    Ok(json!({"message": msg, "id": id.0, "count": c.pts.len()}))
}
