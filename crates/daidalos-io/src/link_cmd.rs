//! リンク・座標系のコマンド(`io.link*`・`io.coords`)。すべて Undo できる。

use std::path::{Path, PathBuf};

use daidalos_command::{CommandError, Exec};
use daidalos_core::ElementId;
use daidalos_core::components::Name;
use serde_json::{Value, json};

use crate::link::{self, GeoRef, ImportOpts, Link};

type R = Result<Value, CommandError>;

fn fail<T>(m: impl Into<String>) -> Result<T, CommandError> {
    Err(CommandError::Failed(m.into()))
}

fn s(cx: &Exec, k: &str) -> Option<String> {
    cx.args()
        .get(k)
        .and_then(Value::as_str)
        .filter(|v| !v.is_empty())
        .map(String::from)
}

fn n(cx: &Exec, k: &str) -> Option<f64> {
    cx.args().get(k).and_then(Value::as_f64)
}

fn opts(cx: &Exec, mut o: ImportOpts) -> ImportOpts {
    if let Some(v) = s(cx, "placement") {
        o.placement = v;
    }
    if let Some(v) = s(cx, "unit") {
        o.unit = v;
    }
    if let Some(v) = n(cx, "rotation") {
        o.rotation = v;
    }
    for (i, k) in ["ox", "oy", "oz"].iter().enumerate() {
        if let Some(v) = n(cx, k) {
            o.offset[i] = v;
        }
    }
    o
}

fn base(cx: &Exec) -> Option<PathBuf> {
    s(cx, "base").map(PathBuf::from)
}

fn find(cx: &Exec) -> Result<(ElementId, Link), CommandError> {
    let all = link::links(cx.doc());
    let hit = match (s(cx, "name"), n(cx, "id")) {
        (Some(nm), _) => all
            .into_iter()
            .find(|(i, _)| cx.doc().get::<Name>(*i).is_some_and(|x| x.0 == nm)),
        (None, Some(id)) => all.into_iter().find(|(i, _)| i.0 == id as u64),
        _ => return fail("name(リンクの名前)か id が必要です"),
    };
    hit.ok_or_else(|| CommandError::Failed("そのリンクはありません".into()))
}

/// 子要素を消してから、ファイルを読み直して子要素を作る。読めなければ状態だけ変えて子は空のまま
fn load(cx: &mut Exec, id: ElementId, mut l: Link, abs: Option<PathBuf>) -> R {
    for c in link::children(cx.doc(), id) {
        cx.despawn(c)?;
    }
    let geo = link::georef(cx.doc()).map(|g| g.1);
    l.skipped.clear();
    l.count = 0;
    let msg = match abs.filter(|p| p.exists()) {
        None => {
            l.state = "missing".into();
            format!("{} が見つかりません", l.path)
        }
        Some(p) => {
            let mut ld = link::read(&p, &l.kind).map_err(CommandError::Failed)?;
            link::place(&mut ld.parts, &l.opts, geo.as_ref()).map_err(CommandError::Failed)?;
            l.skipped = ld.skipped;
            l.count = link::spawn_parts(cx, id, ld.parts)?;
            l.state = "loaded".into();
            format!(
                "{} を読み込みました: 要素 {}・変換できなかった項目 {}",
                p.file_name().and_then(|x| x.to_str()).unwrap_or(""),
                l.count,
                l.skipped.len()
            )
        }
    };
    let (state, count, skipped) = (l.state.clone(), l.count, l.skipped.clone());
    cx.set(id, l)?;
    Ok(json!({"message": msg, "id": id.0, "state": state, "count": count, "skipped": skipped}))
}

pub fn call(command: &str, cx: &mut Exec<'_>) -> R {
    match command {
        "io.link" => {
            let Some(p) = s(cx, "path") else {
                return fail("path にリンクするファイルを指定してください");
            };
            let abs = PathBuf::from(&p);
            let Some(kind) = link::kind_of_path(&p).filter(|k| ["ifc", "dxf", "dwg"].contains(k)) else {
                return fail("リンクできるのは IFC・DXF・DWG です(点群は pc.import)");
            };
            if !abs.exists() {
                return fail(format!("{p} が見つかりません"));
            }
            let pt = s(cx, "path_type").unwrap_or_else(|| "absolute".into());
            let l = Link {
                kind: kind.into(),
                path: link::stored_path(&abs, &pt, base(cx).as_deref()),
                path_type: pt,
                state: "unloaded".into(),
                count: 0,
                opts: opts(cx, ImportOpts::default()),
                skipped: vec![],
            };
            let name = abs.file_name().and_then(|x| x.to_str()).unwrap_or("link").to_string();
            let id = cx.create(None, &name, "リンク", None)?;
            load(cx, id, l, Some(abs))
        }
        "io.link.reload" => {
            let (id, mut l) = find(cx)?;
            l.opts = opts(cx, l.opts.clone());
            let abs = s(cx, "path")
                .map(PathBuf::from)
                .or_else(|| link::resolve(&l, base(cx).as_deref()));
            if let Some(a) = s(cx, "path") {
                // 「ここから再読込」: 新しいパスに付け替える
                l.path = link::stored_path(Path::new(&a), &l.path_type, base(cx).as_deref());
            }
            load(cx, id, l, abs)
        }
        "io.link.unload" => {
            let (id, mut l) = find(cx)?;
            for c in link::children(cx.doc(), id) {
                cx.despawn(c)?;
            }
            l.state = "unloaded".into();
            l.count = 0;
            cx.set(id, l)?;
            Ok(json!({"message": "アンロードしました(リンクの登録は残ります)"}))
        }
        "io.link.remove" => {
            let (id, _) = find(cx)?;
            for c in link::children(cx.doc(), id) {
                cx.despawn(c)?;
            }
            cx.despawn(id)?;
            Ok(json!({"message": "リンクを削除しました"}))
        }
        "io.link.path" => {
            let (id, mut l) = find(cx)?;
            let Some(pt) = s(cx, "path_type").filter(|t| ["absolute", "relative", "none"].contains(&t.as_str())) else {
                return fail("path_type は absolute / relative / none です");
            };
            let abs = s(cx, "path")
                .map(PathBuf::from)
                .or_else(|| link::resolve(&l, base(cx).as_deref()));
            let Some(abs) = abs else {
                return fail("パスを保存していないリンクです。path を指定してください");
            };
            l.path = link::stored_path(&abs, &pt, base(cx).as_deref());
            l.path_type = pt;
            cx.set(id, l)?;
            Ok(json!({"message": "パス種別を変更しました"}))
        }
        "io.issues.store" => {
            let j = s(cx, "json").unwrap_or_else(|| "[]".into());
            if serde_json::from_str::<Vec<crate::bcf::Issue>>(&j).is_err() {
                return fail("json が課題の一覧ではありません");
            }
            let old = cx
                .doc()
                .query::<(&daidalos_core::ElementId, &crate::bcf::IssueBook)>()
                .iter()
                .next()
                .map(|(i, _)| *i);
            let id = match old {
                Some(i) => i,
                None => cx.create(None, "課題", "課題", None)?,
            };
            cx.set(id, crate::bcf::IssueBook(j))?;
            Ok(json!({"message": "課題を保存しました"}))
        }
        "io.coords" => {
            let (id, mut g) = match link::georef(cx.doc()) {
                Some(x) => x,
                None => (cx.create(None, "座標系", "座標系", None)?, GeoRef::default()),
            };
            if let Some(v) = n(cx, "epsg") {
                g.epsg = v as u32;
            }
            if let Some(v) = s(cx, "crs_name") {
                g.crs_name = v;
            }
            if let Some(v) = s(cx, "unit") {
                if link::unit_scale(&v).is_none() {
                    return fail(format!("単位 {v} は使えません"));
                }
                g.unit = v;
            }
            if let Some(v) = n(cx, "true_north") {
                g.true_north = v;
            }
            for (i, k) in ["e", "n", "h"].iter().enumerate() {
                if let Some(v) = n(cx, &format!("survey_{k}")) {
                    g.survey[i] = v;
                }
                if let Some(v) = n(cx, &format!("base_{k}")) {
                    g.base[i] = v;
                }
            }
            let msg = format!("座標系 EPSG:{}・測量点 {:?}・基準点 {:?}", g.epsg, g.survey, g.base);
            cx.set(id, g)?;
            Ok(json!({"message": msg}))
        }
        c => Err(CommandError::NotImplemented(c.into())),
    }
}
