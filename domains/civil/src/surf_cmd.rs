//! サーフェス系のコマンド: 点群からサーフェス・等高線とスタイル・フィーチャラインの造成・サーフェス間の土量・レポート。

use daidalos_command::{CommandError, Exec};
use daidalos_core::ElementId;
use daidalos_core::components::Name;
use serde_json::json;

use crate::cmd::{R, fail, num, rows, text};
use crate::grade::{Feature, GradeParams};
use crate::surface::PcParams;
use crate::tin::Surface;
use crate::{Earthwork, SurfaceStyle, Tin, align};

fn flag(cx: &Exec, k: &str) -> Option<bool> {
    cx.args().get(k).and_then(serde_json::Value::as_bool)
}

fn name_of(cx: &Exec, id: ElementId) -> String {
    cx.doc().get::<Name>(id).map_or(String::new(), |n| n.0.clone())
}

/// `key` 引数の名前のサーフェス。無ければ現況地盤
fn target(cx: &Exec, key: &str) -> Result<(ElementId, Tin), CommandError> {
    match text(cx, key) {
        Some(n) => crate::surface_named(cx.doc(), &n)
            .ok_or_else(|| CommandError::Failed(format!("サーフェス {n} がありません"))),
        None => crate::ground(cx.doc()).ok_or_else(|| CommandError::Failed("先にサーフェスを作ってください".into())),
    }
}

/// `"x,y(,z) x,y(,z) ..."`。z が無い点は `NaN`
fn poly3(s: &str) -> Result<Vec<[f64; 3]>, CommandError> {
    s.split_whitespace()
        .map(|t| {
            let v: Option<Vec<f64>> = t.split(',').map(|x| x.parse().ok()).collect();
            match v.as_deref() {
                Some([x, y]) => Ok([*x, *y, f64::NAN]),
                Some([x, y, z]) => Ok([*x, *y, *z]),
                _ => Err(CommandError::Failed(format!(
                    "{t:?} は x,y か x,y,z の形にしてください"
                ))),
            }
        })
        .collect()
}

fn find_cloud(cx: &Exec) -> Result<daidalos_pointcloud::PointCloud, CommandError> {
    let doc = cx.doc();
    let found = match text(cx, "cloud") {
        Some(n) => doc
            .query::<(&Name, &daidalos_pointcloud::PointCloud)>()
            .iter()
            .find(|(m, _)| m.0 == n)
            .map(|(_, p)| p.clone())
            .ok_or_else(|| CommandError::Failed(format!("点群 {n} がありません")))?,
        None => daidalos_pointcloud::latest(doc)
            .map(|x| x.1)
            .ok_or_else(|| CommandError::Failed("先に点群を読み込んでください(pc.import)".into()))?,
    };
    Ok(found)
}

/// 点群からサーフェス(TIN)を作る
pub(crate) fn surface_pc(cx: &mut Exec) -> R {
    let pc = find_cloud(cx)?;
    let cloud = daidalos_pointcloud::io::read(&pc.source).map_err(CommandError::Failed)?;
    let d = PcParams::default();
    let mut p = PcParams {
        ground: flag(cx, "ground").unwrap_or(d.ground),
        tol: num(cx, "tol").unwrap_or(d.tol).max(0.0),
        object: num(cx, "object").unwrap_or(d.object).max(1.0),
        thin: num(cx, "thin").unwrap_or(d.thin).max(0.0),
        max_edge: num(cx, "max_edge").unwrap_or(0.0).max(0.0),
        ..d
    };
    if let Some(b) = text(cx, "boundary") {
        p.boundary = Some(rows(&b, 2, 2)?.into_iter().map(|v| [v[0], v[1]]).collect());
    }
    if let Some(b) = text(cx, "breaklines") {
        p.breaklines = b.split('|').map(poly3).collect::<Result<_, _>>()?;
    }
    if flag(cx, "breakline_align") == Some(true) {
        let (_, a) = crate::alignment(cx.doc())
            .ok_or_else(|| CommandError::Failed("ブレークラインにする線形がありません".into()))?;
        let b = align::build(&a).map_err(CommandError::Failed)?;
        p.breaklines
            .push(b.polyline(2.0).into_iter().map(|q| [q[0], q[1], f64::NAN]).collect());
    }
    let (tin, rep) = crate::surface::from_points(&cloud.pts, &p).map_err(CommandError::Failed)?;
    let name = text(cx, "name").unwrap_or_else(|| "サーフェス".into());
    let (lo, hi) = Surface::new(&tin).z_range();
    let msg = format!(
        "{name}: 点群 {} 点 → 地面 {} → 間引き {} 点 → 三角形 {}(長い辺で {} 除去)、標高 {lo:.2}〜{hi:.2} m、{} ms",
        rep.input, rep.ground, rep.thinned, rep.triangles, rep.dropped_long, rep.ms
    );
    let id = cx.create(None, &name, "地形", None)?;
    cx.set(id, tin)?;
    cx.set(id, SurfaceStyle::default())?;
    Ok(
        json!({"message": msg, "id": id.0, "input": rep.input, "ground": rep.ground, "thinned": rep.thinned,
        "triangles": rep.triangles, "ms": rep.ms}),
    )
}

/// サーフェスのスタイル(等高線・面の色分け)。`civil.contour` も同じ
pub(crate) fn surface_style(cx: &mut Exec) -> R {
    let (id, _) = target(cx, "name")?;
    let mut st = crate::style_of(cx.doc(), id);
    if let Some(m) = text(cx, "mode") {
        if !["elevation", "slope", "aspect", "triangles", "none"].contains(&m.as_str()) {
            return fail("mode は elevation / slope / aspect / triangles / none です");
        }
        st.mode = m;
    }
    if let Some(v) = flag(cx, "contours") {
        st.contours = v;
    }
    if let Some(v) = num(cx, "interval") {
        if v <= 0.0 {
            return fail("等高線の間隔は正の数にしてください");
        }
        st.interval = v;
    }
    if let Some(v) = num(cx, "major") {
        st.major = (v as u32).max(1);
    }
    if let Some(v) = flag(cx, "labels") {
        st.labels = v;
    }
    if let Some(v) = num(cx, "smooth") {
        st.smooth = (v as u32).min(4);
    }
    st.min_len = num(cx, "min_len").unwrap_or(st.min_len).max(0.0);
    st.min_area = num(cx, "min_area").unwrap_or(st.min_area).max(0.0);
    match (num(cx, "z_lo"), num(cx, "z_hi")) {
        (Some(a), Some(b)) => st.range = Some([a.min(b), a.max(b)]),
        _ if flag(cx, "clear_range") == Some(true) => st.range = None,
        _ => {}
    }
    let tin = target(cx, "name")?.1;
    let n = crate::contour::lines(&tin, &st);
    let msg = format!(
        "{}: 面 {}、等高線 {}(間隔 {} m、主曲線 {} 本ごと): {} 本({} 本が主曲線)",
        name_of(cx, id),
        st.mode,
        if st.contours { "あり" } else { "なし" },
        st.interval,
        st.major,
        n.len(),
        n.iter().filter(|l| l.major).count()
    );
    cx.set(id, st)?;
    Ok(json!({"message": msg, "count": n.len()}))
}

/// フィーチャラインから計画面(造成)を作る。ついでに既存地盤との土量の設定(Earthwork)も作る
pub(crate) fn grading_feature(cx: &mut Exec) -> R {
    let (gid, gtin) = target(cx, "ground")?;
    let g = Surface::new(&gtin);
    let Some(line) = text(cx, "line") else {
        return fail("line(フィーチャライン。\"x,y x,y ...\" か \"x,y,z ...\")が要ります");
    };
    let closed = flag(cx, "closed").unwrap_or(true);
    let (level, grade) = (num(cx, "level"), num(cx, "grade").unwrap_or(0.0) / 100.0);
    let mut pts = poly3(&line)?;
    if pts.len() < if closed { 3 } else { 2 } {
        return fail("フィーチャラインの点が足りません(閉じるなら 3 点以上)");
    }
    let mut s = 0.0;
    for i in 0..pts.len() {
        if i > 0 {
            s += (pts[i][0] - pts[i - 1][0]).hypot(pts[i][1] - pts[i - 1][1]);
        }
        if pts[i][2].is_nan() {
            pts[i][2] = match level {
                Some(l) => l + grade * s,
                None => g.z(pts[i][0], pts[i][1]).ok_or_else(|| {
                    CommandError::Failed(format!("点 {} が地盤の外です(level を入れてください)", i + 1))
                })?,
            };
        }
    }
    let d = GradeParams {
        cut_slope: num(cx, "cut_slope").unwrap_or(1.5),
        fill_slope: num(cx, "fill_slope").unwrap_or(2.0),
        cell: num(cx, "cell").unwrap_or(4.0),
        margin: num(cx, "margin").unwrap_or(60.0),
    };
    if d.cut_slope <= 0.0 || d.fill_slope <= 0.0 {
        return fail("法面勾配は正の数にしてください");
    }
    let design = crate::grade::grade(&g, &Feature { pts, closed }, &d);
    if design.triangles.is_empty() {
        return fail("計画面ができませんでした(フィーチャラインが地盤の外です)");
    }
    let name = text(cx, "name").unwrap_or_else(|| "造成面".into());
    let gname = name_of(cx, gid);
    let t = crate::earthwork::diff(&g, &Surface::new(&design), (d.cell / 2.0).max(0.5), None).totals();
    let msg = format!(
        "{name}: 法面 切土 1:{} 盛土 1:{}、切土 {:.0} m³・盛土 {:.0} m³(差引 {:+.0} m³)",
        d.cut_slope,
        d.fill_slope,
        t.cut,
        t.fill,
        t.cut - t.fill
    );
    let id = cx.create(None, &name, "地形", None)?;
    cx.set(id, design)?;
    cx.set(
        id,
        SurfaceStyle {
            interval: 0.5,
            major: 4,
            ..SurfaceStyle::default()
        },
    )?;
    let eid = cx.create(None, &format!("土量 {name}"), "土量", None)?;
    cx.set(
        eid,
        Earthwork {
            from: gname,
            to: name,
            cell: (d.cell / 2.0).max(0.5),
            region: vec![],
            l: 1.2,
            c: 0.9,
        },
    )?;
    Ok(json!({"message": msg, "id": id.0, "cut": t.cut, "fill": t.fill}))
}

/// サーフェス間の土量の設定を作る(同じ from → to があれば更新)
pub(crate) fn volume_surface(cx: &mut Exec) -> R {
    let from = target(cx, "from")?;
    let Some(to) = text(cx, "to") else {
        return fail("to(計画面の名前)が要ります");
    };
    let from_name = name_of(cx, from.0);
    let (_, to_tin) = crate::surface_named(cx.doc(), &to)
        .ok_or_else(|| CommandError::Failed(format!("サーフェス {to} がありません")))?;
    let region = match text(cx, "region") {
        Some(r) => rows(&r, 2, 2)?.into_iter().map(|v| [v[0], v[1]]).collect(),
        None => vec![],
    };
    let ew = Earthwork {
        from: from_name,
        to,
        cell: num(cx, "cell").unwrap_or(2.0).max(0.1),
        region,
        l: num(cx, "l").unwrap_or(1.2),
        c: num(cx, "c").unwrap_or(0.9),
    };
    if ew.l <= 0.0 || ew.c <= 0.0 {
        return fail("土量変化率 L・C は正の数にしてください");
    }
    let t = crate::earthwork::diff(
        &Surface::new(&from.1),
        &Surface::new(&to_tin),
        ew.cell,
        Some(&ew.region).filter(|r| r.len() >= 3).map(|r| &r[..]),
    )
    .totals();
    let msg = format!(
        "土量 {} → {}: 切土 {:.0} m³(ほぐし {:.0})・盛土 {:.0} m³(地山換算 {:.0})、差引 {:+.0} m³",
        ew.from,
        ew.to,
        t.cut,
        t.cut * ew.l,
        t.fill,
        t.fill / ew.c,
        t.cut - t.fill / ew.c
    );
    let old = cx
        .doc()
        .query::<(&ElementId, &Earthwork)>()
        .iter()
        .find(|(_, e)| e.from == ew.from && e.to == ew.to)
        .map(|(i, _)| *i);
    let id = match old {
        Some(i) => i,
        None => cx.create(None, &format!("土量 {}", ew.to), "土量", None)?,
    };
    cx.set(id, ew)?;
    Ok(json!({"message": msg, "cut": t.cut, "fill": t.fill, "id": id.0}))
}

/// 土量のレポート(CSV): サーフェス間の土量と、コリドーの測点ごとの切盛・累加
pub(crate) fn report(cx: &mut Exec) -> R {
    let mut out = String::from("\u{feff}土量レポート\n");
    if let Some((_, e)) = crate::earthwork(cx.doc())
        && let (Some(a), Some(b)) = (
            crate::surface_named(cx.doc(), &e.from),
            crate::surface_named(cx.doc(), &e.to),
        )
    {
        {
            let t = crate::earthwork::diff(
                &Surface::new(&a.1),
                &Surface::new(&b.1),
                e.cell,
                Some(&e.region).filter(|r| r.len() >= 3).map(|r| &r[..]),
            )
            .totals();
            out += &format!(
                "\nサーフェス間の土量,{} → {}\n項目,値\n切土 m3,{:.1}\n盛土 m3,{:.1}\n差引(切土-盛土) m3,{:.1}\n切土 ほぐし(L={}) m3,{:.1}\n盛土 地山換算(C={}) m3,{:.1}\n切土面積 m2,{:.1}\n盛土面積 m2,{:.1}\n",
                e.from,
                e.to,
                t.cut,
                t.fill,
                t.cut - t.fill,
                e.l,
                t.cut * e.l,
                e.c,
                t.fill / e.c,
                t.cut_area,
                t.fill_area
            );
        }
    }
    if let Some(r) = crate::road(cx.doc()) {
        out += "\n測点ごとの土量(平均断面法)\n測点,計画高 m,切土断面積 m2,盛土断面積 m2,区間 切土 m3,区間 盛土 m3,累加(差引) m3\n";
        for (i, s) in r.sections.iter().enumerate() {
            let row = i.checked_sub(1).map(|k| &r.volume.rows[k]);
            out += &format!(
                "{},{:.3},{:.2},{:.2},{},{},{}\n",
                s.label,
                s.zc,
                s.cut,
                s.fill,
                row.map_or(String::new(), |v| format!("{:.1}", v.cut)),
                row.map_or(String::new(), |v| format!("{:.1}", v.fill)),
                row.map_or(String::new(), |v| format!("{:.1}", v.mass))
            );
        }
        out += &format!(
            "合計,,,,{:.1},{:.1},{:.1}\n切土 ほぐし(L={}),{:.1}\n",
            r.volume.cut,
            r.volume.fill,
            r.volume.balance,
            r.corridor.l,
            r.volume.cut * r.corridor.l
        );
    }
    if out.lines().count() <= 1 {
        return fail("出力する土量がありません(サーフェス間の土量かコリドーを先に作ってください)");
    }
    let path = text(cx, "path").unwrap_or_else(|| {
        daidalos_io::commands::export_dir()
            .join("civil-earthwork.csv")
            .to_string_lossy()
            .into()
    });
    if let Some(d) = std::path::Path::new(&path).parent() {
        std::fs::create_dir_all(d).map_err(|e| CommandError::Failed(format!("{}: {e}", d.display())))?;
    }
    std::fs::write(&path, &out).map_err(|e| CommandError::Failed(format!("{path}: {e}")))?;
    Ok(json!({"message": format!("土量レポートを書き出しました({} 行) → {path}", out.lines().count()), "path": path}))
}
