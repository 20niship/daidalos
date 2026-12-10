//! `civil.*` コマンドの実装。書き込みは `plugin.toml` の `permissions.write` に宣言した component だけ。

use std::path::Path;

use daidalos_command::{CommandError, Exec, Handler};
use daidalos_contrib::NativePlugin;
use serde_json::{Value, json};

use crate::tin::{Surface, delaunay};
use crate::{Alignment, Corridor, Ip, Profile, Pvi, Tin, align, section};

/// 実装しているコマンド(シェルの「未実装」表示の判定に使う)
pub const COMMANDS: [&str; 36] = [
    "civil.surface.pc",
    "civil.surface.style",
    "civil.contour",
    "civil.grading.feature",
    "civil.volume.surface",
    "civil.report",
    "civil.align.pi",
    "civil.align.del",
    "civil.profile.pvi",
    "civil.profile.ground",
    "civil.assembly",
    "civil.landxml.import",
    "civil.sample",
    "civil.align.edit",
    "civil.profile.edit",
    "civil.tin",
    "civil.align",
    "civil.profile",
    "civil.corridor",
    "civil.grading",
    "civil.volume",
    "civil.cross",
    "civil.landxml",
    "civil.bridge",
    "civil.wall",
    "civil.culvert",
    "civil.pipe",
    "civil.clash",
    "civil.lamp",
    "civil.earth",
    "civil.pave",
    "civil.machine",
    "civil.asbuilt",
    "civil.sheet",
    "civil.drawings",
    "civil.ifc",
];

pub(crate) type R = Result<Value, CommandError>;

pub(crate) fn fail<T>(msg: impl Into<String>) -> Result<T, CommandError> {
    Err(CommandError::Failed(msg.into()))
}

#[derive(Default)]
pub struct Civil;

pub fn civil() -> Civil {
    daidalos_qto::register_rule(crate::qty::rules);
    daidalos_qto::register_skip_building(crate::qty::is_civil);
    Civil
}

pub(crate) fn num(cx: &Exec, k: &str) -> Option<f64> {
    cx.args().get(k).and_then(Value::as_f64)
}

pub(crate) fn text(cx: &Exec, k: &str) -> Option<String> {
    cx.args()
        .get(k)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(String::from)
}

/// `"a,b,c a,b,c ..."`(各点の数は `min..=max`。足りない分は 0)
pub(crate) fn rows(s: &str, min: usize, max: usize) -> Result<Vec<Vec<f64>>, CommandError> {
    s.split_whitespace()
        .map(|t| {
            let v: Option<Vec<f64>> = t.split(',').map(|x| x.parse().ok()).collect();
            v.filter(|v| (min..=max).contains(&v.len())).map(|mut v| {
                v.resize(max, 0.0);
                v
            })
        })
        .collect::<Option<Vec<_>>>()
        .ok_or_else(|| {
            CommandError::Failed(format!(
                "{s:?} は {min}〜{max} 個の数をカンマで区切り、点どうしは空白で区切ってください"
            ))
        })
}

impl Handler for Civil {
    fn call(&self, command: &str, cx: &mut Exec<'_>) -> R {
        match command {
            "civil.align.pi" => crate::layout::align_pi(cx),
            "civil.align.del" => crate::layout::align_del(cx),
            "civil.profile.pvi" => crate::layout::profile_pvi(cx),
            "civil.profile.ground" => crate::layout::profile_ground(cx),
            "civil.assembly" => crate::layout::assembly(cx),
            "civil.landxml.import" => crate::layout::landxml_import(cx),
            "civil.sample" => crate::layout::sample(cx),
            "civil.surface.pc" => crate::surf_cmd::surface_pc(cx),
            "civil.surface.style" | "civil.contour" => crate::surf_cmd::surface_style(cx),
            "civil.grading.feature" => crate::surf_cmd::grading_feature(cx),
            "civil.volume.surface" => crate::surf_cmd::volume_surface(cx),
            "civil.report" => crate::surf_cmd::report(cx),
            "civil.tin" => tin(cx),
            "civil.align" => align_cmd(cx),
            "civil.align.edit" => align_edit(cx),
            "civil.profile.edit" => profile_edit(cx),
            "civil.profile" => profile(cx),
            "civil.corridor" => corridor(cx),
            "civil.grading" => grading(cx),
            "civil.volume" => volume(cx),
            "civil.cross" => cross(cx),
            "civil.landxml" => landxml(cx),
            "civil.bridge" => crate::works::bridge(cx),
            "civil.wall" => crate::works::retwall(cx),
            "civil.culvert" => crate::works::culvert(cx),
            "civil.pipe" => crate::works::pipeline(cx),
            "civil.clash" => crate::works::clash(cx),
            "civil.lamp" => crate::works::lamp(cx),
            "civil.earth" => crate::works::earth(cx),
            "civil.pave" => crate::works::pave(cx),
            "civil.machine" => crate::works::machine(cx),
            "civil.asbuilt" => crate::works::asbuilt(cx),
            "civil.sheet" => crate::sheets::sheet_cmd(cx),
            "civil.drawings" => crate::sheets::drawings_cmd(cx),
            "civil.ifc" => ifc(cx),
            _ => Err(CommandError::NotImplemented(command.into())),
        }
    }
}

impl NativePlugin for Civil {}

fn tin(cx: &mut Exec) -> R {
    let name = text(cx, "name").unwrap_or_else(|| "地形".into());
    let (pts, tris): (Vec<[f64; 3]>, Option<Vec<[u32; 3]>>) = if let Some(path) = text(cx, "landxml") {
        let s = std::fs::read_to_string(&path).map_err(|e| CommandError::Failed(format!("{path}: {e}")))?;
        let lx = daidalos_io::landxml::parse(&s).map_err(|e| CommandError::Failed(e.to_string()))?;
        let t = lx
            .surfaces
            .first()
            .ok_or_else(|| CommandError::Failed("LandXML に Surface がありません".to_string()))?;
        (t.points.clone(), Some(t.triangles.clone()).filter(|t| !t.is_empty()))
    } else if let Some(p) = text(cx, "points") {
        (rows(&p, 3, 3)?.into_iter().map(|v| [v[0], v[1], v[2]]).collect(), None)
    } else if let Some(c) = text(cx, "contours") {
        // 等高線: 折れ線を `|` で区切り、各点は x,y,z。頂点を点群として三角形分割する
        let v: Vec<[f64; 3]> = c
            .split('|')
            .map(|l| rows(l, 3, 3))
            .collect::<Result<Vec<_>, _>>()?
            .into_iter()
            .flatten()
            .map(|v| [v[0], v[1], v[2]])
            .collect();
        (v, None)
    } else if let Some(d) = text(cx, "demo") {
        let v = if d == "valley" {
            crate::valley_terrain(49, 33, 10.0)
        } else {
            crate::synthetic_terrain(36, 12.0)
        };
        (v, None)
    } else {
        return fail("landxml(ファイル)・points(\"x,y,z x,y,z ...\")・demo のどれかが必要です");
    };
    let mut t = match tris {
        Some(triangles) => Tin { points: pts, triangles },
        None => delaunay(&pts),
    };
    // 境界(外部境界): 多角形の外にある三角形(重心で判定)を捨てる
    if let Some(b) = text(cx, "boundary") {
        let poly: Vec<[f64; 2]> = rows(&b, 2, 2)?.into_iter().map(|v| [v[0], v[1]]).collect();
        if poly.len() < 3 {
            return fail("boundary は 3 点以上の x,y 列です");
        }
        t.triangles.retain(|f| {
            let c = f.map(|i| t.points[i as usize]);
            inside(
                &poly,
                [(c[0][0] + c[1][0] + c[2][0]) / 3.0, (c[0][1] + c[1][1] + c[2][1]) / 3.0],
            )
        });
    }
    if t.triangles.is_empty() {
        return fail("三角網を作れませんでした(点が 3 つ未満、または一直線上です)");
    }
    let (lo, hi) = Surface::new(&t).z_range();
    let msg = format!(
        "{name}: 点 {}・三角形 {}、標高 {lo:.2}〜{hi:.2} m",
        t.points.len(),
        t.triangles.len()
    );
    let id = cx.create(None, &name, "地形", None)?;
    cx.set(id, t)?;
    Ok(json!({"message": msg, "id": id.0}))
}

/// 点が多角形の中にあるか(偶奇則)
fn inside(poly: &[[f64; 2]], p: [f64; 2]) -> bool {
    let mut c = false;
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
        if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0] {
            c = !c;
        }
    }
    c
}

fn align_cmd(cx: &mut Exec) -> R {
    let Some(s) = text(cx, "ips") else {
        return fail("ips が必要です(\"x,y,R,Ls x,y,R,Ls ...\"。始点と終点は x,y だけ)");
    };
    let ips: Vec<Ip> = rows(&s, 2, 4)?
        .into_iter()
        .map(|v| Ip {
            x: v[0],
            y: v[1],
            radius: v[2],
            spiral: v[3],
        })
        .collect();
    let a = Alignment {
        ips,
        sta0: num(cx, "sta0").unwrap_or(0.0),
        pitch: num(cx, "pitch").unwrap_or(20.0),
    };
    let b = align::build(&a).map_err(CommandError::Failed)?;
    let keys: Vec<String> = b.keys.iter().map(|k| format!("{} {}", k.name, b.label(k.s))).collect();
    let name = text(cx, "name").unwrap_or_else(|| "本線".into());
    let msg = format!(
        "{name}: 延長 {:.2} m(EP {})。{}",
        b.length,
        b.label(b.length),
        keys.join(" / ")
    );
    let id = cx.create(None, &name, "線形", None)?;
    cx.set(id, a)?;
    Ok(json!({"message": msg, "id": id.0, "length": b.length,
        "keys": b.keys.iter().map(|k| json!({"name": k.name, "s": k.s, "sta": b.label(k.s), "x": k.p[0], "y": k.p[1]})).collect::<Vec<_>>()}))
}

fn profile(cx: &mut Exec) -> R {
    let Some(s) = text(cx, "pvis") else {
        return fail("pvis が必要です(\"測点,計画高,縦断曲線長 ...\")");
    };
    let pvis: Vec<Pvi> = rows(&s, 2, 3)?
        .into_iter()
        .map(|v| Pvi {
            sta: v[0],
            z: v[1],
            curve: v[2],
        })
        .collect();
    if pvis.len() < 2 || pvis.windows(2).any(|w| w[1].sta <= w[0].sta) {
        return fail("PVI は 2 点以上で、測点は増えていく順にしてください");
    }
    for j in 1..pvis.len() - 1 {
        let l = pvis[j].curve / 2.0;
        if pvis[j].sta - l < pvis[j - 1].sta - 1e-9 || pvis[j].sta + l > pvis[j + 1].sta + 1e-9 {
            return fail(format!(
                "PVI{j}: 縦断曲線の長さ {} m が隣の PVI にかかっています",
                pvis[j].curve
            ));
        }
    }
    let p = Profile { pvis };
    let g: Vec<String> = align::grades(&p).iter().map(|g| format!("{:+.2}%", g.2)).collect();
    let msg = format!("縦断 PVI {} 点、勾配 {}", p.pvis.len(), g.join(" / "));
    let id = cx.create(None, "縦断", "線形", None)?;
    cx.set(id, p)?;
    Ok(json!({"message": msg, "id": id.0}))
}

fn corridor(cx: &mut Exec) -> R {
    let d = Corridor::default();
    let n = |k: &str, v: f64| num(cx, k).unwrap_or(v);
    let c = Corridor {
        lane: n("lane", d.lane),
        shoulder: n("shoulder", d.shoulder),
        crossfall: n("crossfall", d.crossfall),
        cut_slope: n("cut_slope", d.cut_slope),
        fill_slope: n("fill_slope", d.fill_slope),
        ditch: n("ditch", d.ditch),
        c: n("c", d.c),
        l: n("l", d.l),
        cross_at: 0.0,
        layers: d.layers.clone(),
    };
    if c.lane <= 0.0 || c.cut_slope <= 0.0 || c.fill_slope <= 0.0 || c.c <= 0.0 {
        return fail("車道幅・法面勾配・土量変化率は正の数にしてください");
    }
    let id = cx.create(None, "コリドー", "線形", None)?;
    cx.set(id, c)?;
    let msg = match crate::road(cx.doc()) {
        Some(r) => format!(
            "コリドー: 横断 {} 断面、切土 {:.0} m³・盛土 {:.0} m³(差引 {:+.0} m³)",
            r.sections.len(),
            r.volume.cut,
            r.volume.fill,
            r.volume.balance
        ),
        None => "コリドーを作成(地形・線形・縦断がそろうと土量を計算します)".into(),
    };
    Ok(json!({"message": msg, "id": id.0}))
}

fn cross(cx: &mut Exec) -> R {
    let Some((id, mut c)) = crate::corridor(cx.doc()) else {
        return fail("先に civil.corridor でコリドーを作ってください");
    };
    let Some(r) = crate::road(cx.doc()) else {
        return fail("地形・線形・縦断・コリドーがそろっていません");
    };
    let s = num(cx, "at").unwrap_or(0.0).clamp(0.0, r.align.length);
    // 一番近い測点にそろえる
    let st = r.align.stations();
    c.cross_at = st
        .iter()
        .copied()
        .min_by(|a, b| (a - s).abs().total_cmp(&(b - s).abs()))
        .unwrap_or(s);
    let sec = r.sections.iter().find(|x| (x.s - c.cross_at).abs() < 1e-6);
    let msg = sec.map_or("横断図の測点を変更".into(), |x| {
        format!(
            "横断図 {}: 切土断面積 {:.2} m²・盛土断面積 {:.2} m²、計画高 {:.2} m",
            x.label, x.cut, x.fill, x.zc
        )
    });
    cx.set(id, c)?;
    Ok(json!({"message": msg}))
}

fn volume(cx: &mut Exec) -> R {
    let Some(r) = crate::road(cx.doc()) else {
        return fail("地形・線形・縦断・コリドーがそろっていません");
    };
    let c = num(cx, "c").unwrap_or(r.corridor.c);
    let v = section::volume(&r.sections, c);
    let msg = format!(
        "土量(平均断面法、C={c}): 切土 {:.0} m³、盛土 {:.0} m³(地山換算 {:.0} m³)、差引 {:+.0} m³{}",
        v.cut,
        v.fill,
        v.fill_natural,
        v.balance,
        if v.balance < 0.0 { "(不足)" } else { "(余剰)" }
    );
    Ok(
        json!({"message": msg, "cut": v.cut, "fill": v.fill, "fill_natural": v.fill_natural, "balance": v.balance,
        "rows": v.rows.iter().map(|x| json!({"from": x.from, "to": x.to, "cut": x.cut, "fill": x.fill, "mass": x.mass})).collect::<Vec<_>>()}),
    )
}

fn grading(cx: &mut Exec) -> R {
    let Some((_, g)) = crate::ground(cx.doc()) else {
        return fail("先に civil.tin で地形を作ってください");
    };
    let (Some(x0), Some(y0), Some(x1), Some(y1), Some(level)) = (
        num(cx, "x0"),
        num(cx, "y0"),
        num(cx, "x1"),
        num(cx, "y1"),
        num(cx, "level"),
    ) else {
        return fail("x0・y0・x1・y1(造成する矩形)と level(計画高)が必要です");
    };
    let (cs, fs) = (
        num(cx, "cut_slope").unwrap_or(1.0),
        num(cx, "fill_slope").unwrap_or(1.5),
    );
    if cs <= 0.0 || fs <= 0.0 {
        return fail("法面勾配は正の数にしてください");
    }
    let r = section::grading(
        &Surface::new(&g),
        [x0, y0, x1, y1],
        level,
        cs,
        fs,
        num(cx, "cell").unwrap_or(4.0).max(0.5),
    );
    let msg = format!(
        "造成 FH={level:.2} m: 切土 {:.0} m³・盛土 {:.0} m³(差引 {:+.0} m³)",
        r.cut,
        r.fill,
        r.cut - r.fill
    );
    let id = cx.create(None, "造成面", "地形", None)?;
    cx.set(id, r.design)?;
    Ok(json!({"message": msg, "cut": r.cut, "fill": r.fill, "id": id.0}))
}

fn landxml(cx: &mut Exec) -> R {
    let flag = |cx: &Exec, k: &str| cx.args().get(k).and_then(Value::as_bool).unwrap_or(true);
    let xml = crate::landxml::write_with(
        cx.doc(),
        flag(cx, "surfaces"),
        flag(cx, "alignments"),
        flag(cx, "profiles"),
    );
    let path = text(cx, "path").unwrap_or_else(|| {
        daidalos_io::commands::export_dir()
            .join("civil.xml")
            .to_string_lossy()
            .into()
    });
    if let Some(d) = Path::new(&path).parent() {
        std::fs::create_dir_all(d).map_err(|e| CommandError::Failed(format!("{}: {e}", d.display())))?;
    }
    std::fs::write(&path, &xml).map_err(|e| CommandError::Failed(format!("{path}: {e}")))?;
    Ok(json!({"message": format!("LandXML を書き出しました({} バイト) → {path}", xml.len()), "path": path}))
}

/// 地形(IfcGeographicElement)と線形・縦断(IfcAlignment)を IFC 4.3 で書き出す。橋・擁壁などの要素は `io.ifc`
fn ifc(cx: &mut Exec) -> R {
    let lx = daidalos_io::landxml::parse(&crate::landxml::write(cx.doc()))
        .map_err(|e| CommandError::Failed(e.to_string()))?;
    let (ifc, _) = daidalos_io::export::export_civil(&lx, "道路");
    let path = text(cx, "path").unwrap_or_else(|| {
        daidalos_io::commands::export_dir()
            .join("civil-road.ifc")
            .to_string_lossy()
            .into()
    });
    if let Some(d) = Path::new(&path).parent() {
        std::fs::create_dir_all(d).map_err(|e| CommandError::Failed(format!("{}: {e}", d.display())))?;
    }
    std::fs::write(&path, &ifc).map_err(|e| CommandError::Failed(format!("{path}: {e}")))?;
    Ok(
        json!({"message": format!("道路の IFC 4.3(地形・線形・縦断)を書き出しました({} バイト) → {path}", ifc.len()), "path": path}),
    )
}

/// 線形の IP を動かす(グリップ編集)。`index` 番目の IP の位置を (x, y) にし、線形は作り直す
fn align_edit(cx: &mut Exec) -> R {
    let Some((id, mut a)) = crate::alignment(cx.doc()) else {
        return fail("線形がありません(先に civil.align)");
    };
    let i = num(cx, "index").unwrap_or(-1.0);
    if i < 0.0 || i as usize >= a.ips.len() {
        return fail(format!("IP {i} はありません(0〜{})", a.ips.len().saturating_sub(1)));
    }
    let ip = &mut a.ips[i as usize];
    let (x, y) = (num(cx, "x").unwrap_or(ip.x), num(cx, "y").unwrap_or(ip.y));
    (ip.x, ip.y) = (x, y);
    ip.radius = num(cx, "radius").unwrap_or(ip.radius);
    ip.spiral = num(cx, "spiral").unwrap_or(ip.spiral);
    let built = align::build(&a).map_err(CommandError::Failed)?;
    cx.set(id, a)?;
    Ok(json!({"message": format!("IP{} を ({x:.2}, {y:.2}) に動かした。延長 {:.2} m", i as usize, built.length)}))
}

/// 縦断の PVI を動かす。`index` 番目の PVI の測点と計画高を変える
fn profile_edit(cx: &mut Exec) -> R {
    let Some((id, mut p)) = latest_profile(cx.doc()) else {
        return fail("縦断がありません(先に civil.profile)");
    };
    let i = num(cx, "index").unwrap_or(-1.0);
    if i < 0.0 || i as usize >= p.pvis.len() {
        return fail(format!("PVI {i} はありません(0〜{})", p.pvis.len().saturating_sub(1)));
    }
    let v = &mut p.pvis[i as usize];
    v.sta = num(cx, "sta").unwrap_or(v.sta);
    v.z = num(cx, "z").unwrap_or(v.z);
    v.curve = num(cx, "curve").unwrap_or(v.curve);
    if p.pvis.windows(2).any(|w| w[1].sta <= w[0].sta) {
        return fail("PVI の測点は増えていく順にしてください");
    }
    cx.set(id, p)?;
    Ok(json!({"message": format!("PVI{} を動かした", i as usize)}))
}

fn latest_profile(doc: &daidalos_core::Document) -> Option<(daidalos_core::ElementId, Profile)> {
    doc.query::<(&daidalos_core::ElementId, &Profile)>()
        .iter()
        .max_by_key(|x| *x.0)
        .map(|(i, p)| (*i, p.clone()))
}
