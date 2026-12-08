//! `plant.*` コマンド。書き込みは `plugin.toml` の `permissions.write` に宣言した component だけ。

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use daidalos_command::{CommandError, Exec, Handler};
use daidalos_contrib::NativePlugin;
use daidalos_core::components::{Kind, Name};
use daidalos_core::{Document, ElementId};
use daidalos_geom::{Geom, Geometry};
use daidalos_mep::MepClash;
use daidalos_view::Item;
use serde_json::{Value, json};

use crate::draw::{drawing, sheet_keys};
use crate::lists::*;
use crate::model::*;

pub const COMMANDS: [&str; 8] = [
    "plant.add",
    "plant.ifc_link",
    "plant.validate",
    "plant.clash",
    "plant.mto",
    "plant.export",
    "plant.sheet",
    "plant.lists",
];

type R = Result<Value, CommandError>;

fn fail<T>(m: impl Into<String>) -> Result<T, CommandError> {
    Err(CommandError::Failed(m.into()))
}

pub struct Plant {
    geom: Arc<Mutex<Geom>>,
}

impl Plant {
    pub fn new(geom: Arc<Mutex<Geom>>) -> Self {
        daidalos_qto::register_rule(crate::lists::qto_rule);
        Self { geom }
    }
}

impl NativePlugin for Plant {}

fn text(cx: &Exec, k: &str) -> Option<String> {
    cx.args()
        .get(k)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(String::from)
}

impl Handler for Plant {
    fn call(&self, command: &str, cx: &mut Exec<'_>) -> R {
        match command {
            "plant.add" => {
                let ops = cx.args().get("ops").cloned().unwrap_or(Value::Null);
                let ops = match ops {
                    Value::Array(a) => a,
                    Value::String(s) => serde_json::from_str::<Vec<Value>>(&s)
                        .map_err(|e| CommandError::Failed(format!("ops の JSON: {e}")))?,
                    _ => return fail("ops は部品の配列(JSON)で渡してください"),
                };
                let n = crate::build::run(cx, &ops)?;
                Ok(json!({"message": format!("{} 部品を追加({} 個の要素)", ops.len(), n), "count": n}))
            }
            "plant.ifc_link" => {
                let n = link_ifc(cx)?;
                Ok(
                    json!({"message": format!("IFC から読み込んだ配管・継手・弁 {n} 個をプラントの部品に戻しました"), "count": n}),
                )
            }
            "plant.clash" => self.clash(cx),
            "plant.validate" => {
                let rows = validate(cx.doc());
                Ok(json!({
                    "message": if rows.is_empty() { "P&ID と 3D の突合: 問題なし".to_string() } else { format!("P&ID と 3D の突合: {} 件", rows.len()) },
                    "rows": rows,
                }))
            }
            "plant.mto" => {
                let rows = mto(cx.doc());
                let kg: f64 = rows.iter().map(|r| r.kg).sum();
                let pipe: f64 = rows.iter().filter(|r| r.item == "直管").map(|r| r.qty).sum();
                if let Some(p) = text(cx, "path") {
                    write(&PathBuf::from(p), mto_csv(cx.doc()))?;
                }
                Ok(json!({
                    "message": format!("配管 MTO {} 品目: 直管 {pipe:.1} m、総重量 {kg:.0} kg", rows.len()),
                    "rows": rows.len(), "pipe_m": pipe, "kg": kg,
                }))
            }
            "plant.lists" => {
                let dir = PathBuf::from(text(cx, "dir").unwrap_or_else(|| ".".into()));
                let d = cx.doc();
                for (f, s) in [
                    ("equipment-list.csv", equip_csv(d)),
                    ("line-list.csv", line_csv(d)),
                    ("mto.csv", mto_csv(d)),
                    ("steel-list.csv", steel_csv(d)),
                ] {
                    write(&dir.join(f), s)?;
                }
                Ok(json!(format!("リスト 4 点を書き出しました → {}", dir.display())))
            }
            "plant.sheet" => {
                let key = text(cx, "key").unwrap_or_else(|| "plot".into());
                if drawing(cx.doc(), &key).is_none() {
                    return fail(format!("図面 {key} がありません"));
                }
                Ok(json!({"message": format!("図面 {key}"), "view": format!("plant:{key}")}))
            }
            "plant.export" => self.export(cx),
            _ => Err(CommandError::NotImplemented(command.into())),
        }
    }
}

fn write(path: &std::path::Path, bytes: impl AsRef<[u8]>) -> Result<(), CommandError> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d).map_err(|e| CommandError::Failed(format!("{}: {e}", d.display())))?;
    }
    std::fs::write(path, bytes).map_err(|e| CommandError::Failed(format!("{}: {e}", path.display())))
}

fn file_name(key: &str) -> String {
    key.replace([':', '/', ' ', '.'], "_").replace("__", "_")
}

/// 干渉の相手になる部品
fn obstacle(p: &Part, k: Kind) -> bool {
    matches!(k, Kind::Column | Kind::Beam | Kind::Brace)
        || matches!(
            p.cls.as_str(),
            "column"
                | "reactor"
                | "tank"
                | "hx"
                | "hdrum"
                | "vdrum"
                | "pump"
                | "comp"
                | "head"
                | "skirt"
                | "channel"
                | "saddle"
                | "leg"
                | "pump-part"
                | "tray"
                | "panel"
        )
}

/// 配管・継手・弁と、鉄骨・機器・別ラインの配管の干渉(外接箱 → 凸包の分離軸)。ライン自身がつながる機器・つながるラインは除く。
/// グレーチングは配管が貫通する前提で対象にしない
pub fn clashes(doc: &Document, geom: &Geom, tol_mm: f64) -> Vec<(ElementId, ElementId, f64, [f64; 3])> {
    struct A<'a> {
        id: ElementId,
        g: &'a Geometry,
        pi: &'a PipeInfo,
        pipe: bool,
    }
    let mut a: Vec<A> = Vec::new();
    let mut b: Vec<(ElementId, &Geometry, &str)> = Vec::new();
    for (i, p, k, g) in doc.query::<(&ElementId, &Part, &Kind, &Geometry)>().iter() {
        if matches!(
            p.cls.as_str(),
            "pipe" | "elbow" | "elbow-arc" | "tee" | "tap" | "reducer" | "valve"
        ) && let Some(pi) = doc.get::<PipeInfo>(*i)
        {
            a.push(A {
                id: *i,
                g,
                pi,
                pipe: p.cls == "pipe",
            });
        } else if obstacle(p, *k) {
            b.push((*i, g, p.tag.as_str()));
        }
    }
    a.sort_by_key(|x| x.id);
    b.sort_by_key(|x| x.0);
    let tol = tol_mm / 1e3;
    let overlap = |ga: &Geometry, gb: &Geometry| -> Option<f64> {
        let o: Vec<f64> = (0..3)
            .map(|k| ga.bounds.max[k].min(gb.bounds.max[k]) - ga.bounds.min[k].max(gb.bounds.min[k]))
            .collect();
        if o.iter().any(|v| *v <= tol) {
            return None;
        }
        let d = match (geom.library.get(ga.mesh), geom.library.get(gb.mesh)) {
            (Some(ma), Some(mb)) => daidalos_geom::clash::clash(&ma, &ga.transform, &mb, &gb.transform),
            _ => Some(o.iter().copied().fold(f64::INFINITY, f64::min) * 1e3),
        };
        d.filter(|d| *d > tol_mm)
    };
    let mid = |ga: &Geometry, gb: &Geometry| -> [f64; 3] {
        std::array::from_fn(|k| (ga.bounds.max[k].min(gb.bounds.max[k]) + ga.bounds.min[k].max(gb.bounds.min[k])) / 2.0)
    };
    let mut out = Vec::new();
    for x in &a {
        let ends = (
            x.pi.from.split('.').next().unwrap_or(""),
            x.pi.to.split('.').next().unwrap_or(""),
        );
        for (ib, gb, tag) in &b {
            if !tag.is_empty() && (ends.0 == *tag || ends.1 == *tag) {
                continue;
            }
            if let Some(d) = overlap(x.g, gb) {
                out.push((x.id, *ib, d, mid(x.g, gb)));
            }
        }
    }
    let pipes: Vec<&A> = a.iter().filter(|x| x.pipe).collect();
    for (i, x) in pipes.iter().enumerate() {
        for y in &pipes[i + 1..] {
            let related = x.pi.line == y.pi.line
                || x.pi.from == y.pi.line
                || x.pi.to == y.pi.line
                || y.pi.from == x.pi.line
                || y.pi.to == x.pi.line;
            if !related && let Some(d) = overlap(x.g, y.g) {
                out.push((x.id, y.id, d, mid(x.g, y.g)));
            }
        }
    }
    out
}

impl Plant {
    fn clash(&self, cx: &mut Exec) -> R {
        let tol = cx.args().get("tol_mm").and_then(Value::as_f64).unwrap_or(20.0);
        let hits = {
            let g = self.geom.lock().expect("lock");
            clashes(cx.doc(), &g, tol)
        };
        let old: Vec<(ElementId, MepClash)> = cx
            .doc()
            .query::<(&ElementId, &MepClash)>()
            .iter()
            .map(|(i, c)| (*i, c.clone()))
            .collect();
        let (mut new, mut kept) = (0, 0);
        let nm = |d: &Document, i: ElementId| -> String {
            let p = d.get::<Part>(i);
            let line = d.get::<PipeInfo>(i).map(|x| x.line.clone());
            match (line, p) {
                (Some(l), _) => l,
                (None, Some(p)) if !p.tag.is_empty() => p.tag.clone(),
                _ => d.get::<Name>(i).map_or(i.to_string(), |n| n.0.clone()),
            }
        };
        for (ia, ib, depth, at) in &hits {
            match old.iter().find(|(_, c)| (c.a, c.b) == (ia.0, ib.0)) {
                Some((id, c)) => {
                    kept += 1;
                    let mut c = c.clone();
                    c.depth_mm = *depth;
                    c.at = *at;
                    if c.state == "解決" {
                        c.state = "新規".into();
                    }
                    cx.set(*id, c)?;
                }
                None => {
                    new += 1;
                    let name = format!("干渉 {} × {}", nm(cx.doc(), *ia), nm(cx.doc(), *ib));
                    let id = cx.create(None, &name, "干渉", None)?;
                    cx.set(
                        id,
                        MepClash {
                            a: ia.0,
                            b: ib.0,
                            depth_mm: *depth,
                            at: *at,
                            state: "新規".into(),
                        },
                    )?;
                }
            }
        }
        let mut resolved = 0;
        for (id, c) in &old {
            if c.state != "解決" && !hits.iter().any(|h| (h.0.0, h.1.0) == (c.a, c.b)) {
                let mut c = c.clone();
                c.state = "解決".into();
                cx.set(*id, c)?;
                resolved += 1;
            }
        }
        Ok(json!({
            "message": format!("干渉 {} 件(配管 × 鉄骨・機器。新規 {new}、継続 {kept}、解決 {resolved})。許容 {tol} mm", hits.len()),
            "count": hits.len(), "new": new,
        }))
    }

    fn export(&self, cx: &mut Exec) -> R {
        let dir = PathBuf::from(text(cx, "dir").ok_or(CommandError::Failed("dir(出力先)が必要です".into()))?);
        let doc = cx.doc();
        let mut n = 0;
        for (key, title) in sheet_keys(doc) {
            let Some(d) = drawing(doc, &key) else { continue };
            let base = dir.join(file_name(&key));
            write(
                &base.with_extension("dxf"),
                daidalos_io::dxf::drawing_to_dxf(&d, doc, 100.0),
            )?;
            write(&base.with_extension("svg"), d.to_svg(100.0))?;
            write(&base.with_extension("pdf"), daidalos_env::pdf::sheet(&d.items, &title))?;
            n += 1;
        }
        for (f, s) in [
            ("equipment-list.csv", equip_csv(doc)),
            ("line-list.csv", line_csv(doc)),
            ("mto.csv", mto_csv(doc)),
            ("steel-list.csv", steel_csv(doc)),
        ] {
            write(&dir.join(f), s)?;
        }
        Ok(
            json!({"message": format!("施工図 {n} 枚(DXF・SVG・PDF)とリスト 4 点を書き出しました → {}", dir.display()), "sheets": n}),
        )
    }
}

/// 図面の画面表示用(`plant:<key>`)
pub fn sheet(doc: &Document, kind: &str) -> Option<Vec<Item>> {
    drawing(doc, kind.strip_prefix("plant:")?).map(|d| d.items)
}

/// P&ID と 3D の突合。機器に P&ID の記号がない・ラインの接続先がノズルにない・計器のラインが 3D にない、を `[種類, 対象, 内容]` の行で返す
pub fn validate(doc: &Document) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let nozzles: std::collections::BTreeSet<String> = doc
        .query::<&Nozzle>()
        .iter()
        .map(|n| format!("{}.{}", n.equip, n.mark))
        .collect();
    let lines: std::collections::BTreeSet<String> = doc.query::<&PipeInfo>().iter().map(|p| p.line.clone()).collect();
    const EQUIP: [&str; 7] = ["column", "drum", "hx", "tank", "pump", "comp", "reactor"];
    for (id, p) in doc.query::<(&ElementId, &Part)>().iter() {
        if EQUIP.contains(&p.cls.as_str()) && doc.get::<Pid>(*id).is_none() {
            rows.push(vec![
                "P&ID に記号なし".into(),
                p.tag.clone(),
                "機器の P&ID 位置(pid)が未設定".into(),
            ]);
        }
    }
    let mut seen = std::collections::BTreeSet::new();
    for p in doc.query::<&PipeInfo>().iter() {
        if !seen.insert(p.line.clone()) {
            continue;
        }
        for (end, to) in [("始点", &p.from), ("終点", &p.to)] {
            if !to.is_empty() && !nozzles.contains(to) {
                rows.push(vec![
                    "接続先なし".into(),
                    p.line.clone(),
                    format!("{end}の接続先 {to} がノズルにない"),
                ]);
            }
        }
    }
    for i in doc.query::<&Instr>().iter() {
        if !lines.contains(&i.line) {
            rows.push(vec![
                "3D にないライン".into(),
                i.tag.clone(),
                format!("計器のライン {} が 3D にない", i.line),
            ]);
        }
    }
    rows.sort();
    rows
}

/// IFC から読み込んだ配管・継手・弁(`IfcProps` に `FittingClass` を持つ要素)を、プラントの部品(`Part` + `PipeInfo`)に戻す。
/// 戻すと材料表・ライン表・図面の集計に乗る。すでに `Part` がある要素は触らない。戻した個数を返す
fn link_ifc(cx: &mut Exec<'_>) -> Result<usize, CommandError> {
    let todo: Vec<(ElementId, BTreeMap<String, String>)> = cx
        .doc()
        .query::<(&ElementId, &daidalos_io::IfcProps)>()
        .iter()
        .filter(|(i, p)| p.0.contains_key("FittingClass") && cx.doc().get::<Part>(**i).is_none())
        .map(|(i, p)| (*i, p.0.clone()))
        .collect();
    for (id, m) in &todo {
        let g = |k: &str| m.get(k).cloned().unwrap_or_default();
        let num = |k: &str| m.get(k).and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
        let attrs = m
            .iter()
            .filter_map(|(k, v)| Some((k.strip_prefix("Attr_")?.to_string(), v.clone())))
            .collect();
        cx.set(
            *id,
            Part {
                cls: g("FittingClass"),
                tag: g("Tag"),
                attrs,
            },
        )?;
        cx.set(
            *id,
            PipeInfo {
                line: g("LineNo"),
                spec: g("Spec"),
                dn: num("NominalDiameter"),
                fluid: g("Fluid"),
                from: g("From"),
                to: g("To"),
                insul: g("Insulation"),
                temp: num("Temp"),
                press: num("Press"),
            },
        )?;
    }
    Ok(todo.len())
}
