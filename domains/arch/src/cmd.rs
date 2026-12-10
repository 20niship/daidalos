//! `arch.*` コマンドの実装。書き込みは `plugin.toml` の `permissions.write` に宣言した component だけ。

use std::sync::{Arc, Mutex};

use daidalos_command::{CommandError, Exec, Handler};
use daidalos_contrib::NativePlugin;
use daidalos_core::components::{Elevation, GridLine, Kind, Name, TypeRef};
use daidalos_core::{Document, ElementId};
use daidalos_view::{Camera, Style, ViewDef, ViewKind};
use serde_json::{Value, json};

use crate::model::*;
use crate::room;
use crate::snap::snap;

/// 実装しているコマンド(シェルの「未実装」表示の判定に使う)
pub const COMMANDS: [&str; 43] = [
    "arch.grid.move",
    "arch.grid.rotate",
    "arch.grid.bind",
    "arch.grid.dim",
    "arch.grid.dimedit",
    "arch.grid.spacing",
    "arch.room.move",
    "arch.room.edge",
    "arch.fschedule",
    "arch.text",
    "arch.tag",
    "arch.keynote",
    "arch.sheettable",
    "arch.dim",
    "arch.dimeq",
    "arch.dimlinear",
    "arch.dimradius",
    "arch.dimangle",
    "arch.lock",
    "arch.eq",
    "arch.dimedit",
    "arch.solve",
    "arch.flip",
    "arch.flipface",
    "arch.rebar",
    "arch.level",
    "arch.grid",
    "arch.stair",
    "arch.wall",
    "arch.slab",
    "arch.roof",
    "arch.opening",
    "arch.door",
    "arch.finish",
    "arch.room",
    "arch.plan",
    "arch.sectionview",
    "arch.schedule",
    "arch.edit",
    "arch.type_edit",
    "arch.offset",
    "arch.align",
    "arch.trim",
];

type P = [f64; 2];
type R = Result<Value, CommandError>;

fn fail<T>(msg: impl Into<String>) -> Result<T, CommandError> {
    Err(CommandError::Failed(msg.into()))
}

pub struct Arch {
    /// 画面で選択している要素(コマンドの引数に選択はないので共有する)
    pub(crate) selection: Arc<Mutex<Vec<ElementId>>>,
}

impl Arch {
    pub fn new(selection: Arc<Mutex<Vec<ElementId>>>) -> Self {
        Self { selection }
    }

    pub(crate) fn selected(&self, doc: &Document, kind: Kind) -> Vec<ElementId> {
        let s = self.selection.lock().expect("lock");
        s.iter()
            .copied()
            .filter(|i| doc.get::<Kind>(*i) == Some(&kind))
            .collect()
    }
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

pub(crate) fn flag(cx: &Exec, k: &str, default: bool) -> bool {
    cx.args().get(k).and_then(Value::as_bool).unwrap_or(default)
}

/// `"x,y x,y ..."` の点列
pub fn parse_points(s: &str) -> Result<Vec<P>, CommandError> {
    s.split_whitespace()
        .map(|t| {
            let (x, y) = t.split_once(',')?;
            Some([x.parse().ok()?, y.parse().ok()?])
        })
        .collect::<Option<Vec<_>>>()
        .filter(|v| v.len() >= 3)
        .ok_or_else(|| CommandError::Failed(format!("点列 {s:?} は \"x,y x,y x,y\" の形で 3 点以上を渡してください")))
}

pub fn by_name(doc: &Document, name: &str) -> Option<ElementId> {
    doc.query::<(&ElementId, &Name)>()
        .iter()
        .find(|(_, n)| n.0 == name)
        .map(|(i, _)| *i)
}

/// 高さ順のレベル
pub fn levels(doc: &Document) -> Vec<(ElementId, String, f64)> {
    let mut v: Vec<_> = doc
        .query::<(&ElementId, &Kind, &Name, &Elevation)>()
        .iter()
        .filter(|(_, k, ..)| **k == Kind::Level)
        .map(|(i, _, n, e)| (*i, n.0.clone(), e.0))
        .collect();
    v.sort_by(|a, b| a.2.total_cmp(&b.2));
    v
}

fn level_arg(cx: &Exec) -> Result<(ElementId, String, f64), CommandError> {
    let ls = levels(cx.doc());
    match text(cx, "level") {
        Some(n) => ls
            .into_iter()
            .find(|l| l.1 == n)
            .ok_or_else(|| CommandError::Failed(format!("レベル {n} がありません"))),
        None => ls
            .into_iter()
            .next()
            .ok_or_else(|| CommandError::Failed("レベルがありません".into())),
    }
}

/// レベルに載っている壁(基準線)。`level` が `None` なら全部
pub fn walls_on(doc: &Document, level: Option<ElementId>) -> Vec<(ElementId, WallDef)> {
    use daidalos_core::components::Level;
    walls(doc)
        .into_iter()
        .filter(|(i, _)| level.is_none_or(|l| doc.get::<Level>(*i).is_some_and(|x| x.0 == l)))
        .collect()
}

/// 点が多角形の内側か
pub(crate) fn inside(poly: &[P], p: P) -> bool {
    let mut c = false;
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
        if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0] {
            c = !c;
        }
    }
    c
}

/// 壁の一覧(ID 順)
pub fn walls(doc: &Document) -> Vec<(ElementId, WallDef)> {
    let mut v: Vec<_> = doc
        .query::<(&ElementId, &WallDef)>()
        .iter()
        .map(|(i, w)| (*i, *w))
        .collect();
    v.sort_by_key(|x| x.0);
    v
}

/// 通り芯の線分
pub fn grid_lines(doc: &Document) -> Vec<(P, P)> {
    doc.query::<&GridLine>().iter().map(|g| (g.start, g.end)).collect()
}

fn count_kind(doc: &Document, kind: Kind) -> usize {
    doc.query::<&Kind>().iter().filter(|k| **k == kind).count()
}

/// 壁タイプ要素を探す。なければ組み込みの表から作る
fn ensure_wall_type(cx: &mut Exec, name: &str) -> Result<(ElementId, WallType), CommandError> {
    let found = cx
        .doc()
        .query::<(&ElementId, &Kind, &Name, &WallType)>()
        .iter()
        .find(|(_, k, n, _)| **k == Kind::Type && n.0 == name)
        .map(|(i, _, _, t)| (*i, t.clone()));
    if let Some(f) = found {
        return Ok(f);
    }
    let Some((_, t, layers)) = WALL_TYPES.iter().find(|w| w.0 == name) else {
        return fail(format!(
            "壁タイプ {name} がありません({})",
            WALL_TYPES.map(|w| w.0).join(" / ")
        ));
    };
    let wt = WallType {
        thickness: *t,
        layers: layers.iter().map(|s| s.to_string()).collect(),
    };
    let id = cx.create(Some(Kind::Type), name, "タイプ", None)?;
    cx.set(id, wt.clone())?;
    Ok((id, wt))
}

fn msg(m: String, id: ElementId) -> R {
    Ok(json!({ "message": m, "id": id.0 }))
}

impl Handler for Arch {
    fn call(&self, command: &str, cx: &mut Exec<'_>) -> R {
        match command {
            "arch.rebar" => crate::rebar::command(cx),
            "arch.level" => self.level(cx),
            "arch.grid" => self.grid(cx),
            "arch.grid.move" => self.grid_move(cx),
            "arch.grid.rotate" => self.grid_rotate(cx),
            "arch.grid.bind" => self.grid_bind(cx),
            "arch.grid.dim" => self.grid_dim(cx),
            "arch.grid.dimedit" => self.grid_dimedit(cx),
            "arch.grid.spacing" => self.grid_spacing(cx),
            "arch.room.move" => self.room_move(cx),
            "arch.room.edge" => self.room_edge(cx),
            "arch.stair" => self.stair(cx),
            "arch.wall" => self.wall(cx),
            "arch.slab" => self.slab(cx),
            "arch.roof" => self.roof(cx),
            "arch.opening" => self.opening(cx, OpeningKind::Window),
            "arch.door" => {
                let k = if text(cx, "kind").as_deref() == Some("Shutter") {
                    OpeningKind::Shutter
                } else {
                    OpeningKind::Door
                };
                self.opening(cx, k)
            }
            "arch.finish" => self.finish(cx),
            "arch.type_edit" => self.type_edit(cx),
            "arch.offset" => self.offset_walls(cx),
            "arch.align" => self.align_wall(cx),
            "arch.trim" => self.trim_walls(cx),
            "arch.room" => self.room(cx),
            "arch.plan" | "arch.sectionview" => self.view(cx, command == "arch.sectionview"),
            "arch.schedule" => {
                let (_, rows) = crate::view::schedule_table(cx.doc());
                let n: usize = rows.iter().filter_map(|r| r[3].parse::<usize>().ok()).sum();
                Ok(json!({ "message": format!("建具表: {} 種類 {n} 箇所", rows.len()), "rows": rows }))
            }
            "arch.sheettable" => self.sheettable(cx),
            "arch.text" | "arch.tag" | "arch.keynote" => self.note(cx, &command[5..]),
            "arch.edit" => self.edit(cx),
            "arch.fschedule" => self.fschedule(cx),
            "arch.dim" => self.dim(cx, None),
            "arch.dimeq" => self.dim(cx, Some("eq")),
            "arch.dimlinear" => self.dim(cx, Some("linear")),
            "arch.dimradius" => self.dim(cx, Some("radius")),
            "arch.dimangle" => self.dim(cx, Some("angle")),
            "arch.lock" | "arch.eq" => self.lock(cx, command == "arch.eq"),
            "arch.dimedit" => self.dimedit(cx),
            "arch.solve" => self.solve_cmd(cx),
            "arch.flip" | "arch.flipface" => self.flip(cx, command == "arch.flipface"),
            _ => Err(CommandError::NotImplemented(command.into())),
        }
    }
}

impl NativePlugin for Arch {}

impl Arch {
    fn wall(&self, cx: &mut Exec) -> R {
        let doc = cx.doc();
        let ws = walls(doc);
        let lines: Vec<(P, P)> = ws.iter().map(|w| (w.1.start, w.1.end)).collect();
        let grids = grid_lines(doc);
        let (snap_on, tol) = (flag(cx, "snap", true), num(cx, "tol").unwrap_or(0.25));
        let sn = |p: P, prev: Option<P>| {
            if snap_on {
                snap(prev, &[], &grids, &lines, p, tol).point
            } else {
                p
            }
        };
        let (Some(x1), Some(y1)) = (num(cx, "x1"), num(cx, "y1")) else {
            return fail("終点 x1・y1 が必要です(画面では始点と終点をクリック)");
        };
        // 連続入力: 始点を省くと、直前に作った壁の終点から続ける
        let start = match (num(cx, "x0"), num(cx, "y0")) {
            (Some(x), Some(y)) => [x, y],
            _ => ws
                .last()
                .map(|w| w.1.end)
                .ok_or_else(|| CommandError::Failed("始点 x0・y0 が必要です".into()))?,
        };
        let start = sn(start, None);
        let end = sn([x1, y1], Some(start));
        if (end[0] - start[0]).hypot(end[1] - start[1]) < 0.01 {
            return fail("壁の長さが 0 です");
        }
        let (lv, _, z) = level_arg(cx)?;
        let tname = text(cx, "type").unwrap_or_else(|| "RC200".into());
        let (tid, wt) = ensure_wall_type(cx, &tname)?;
        let w = WallDef {
            start,
            end,
            base: z,
            height: num(cx, "height").unwrap_or(3.0),
            thickness: num(cx, "thickness").unwrap_or(wt.thickness),
        };
        if w.height <= 0.0 || w.thickness <= 0.0 {
            return fail("壁の高さと厚さは正の値にしてください");
        }
        let name = text(cx, "name").unwrap_or_else(|| format!("壁 {}", count_kind(cx.doc(), Kind::Wall) + 1));
        let cat = text(cx, "category").unwrap_or_else(|| "外壁".into());
        let id = cx.create(Some(Kind::Wall), &name, &cat, Some(lv))?;
        cx.set(id, w)?;
        cx.set(id, TypeRef(tid))?;
        if snap_on {
            let gs = crate::grid::grids(cx.doc());
            let pins = crate::grid::GridPins {
                start: crate::grid::pins_at(&gs, start, 1e-6),
                end: crate::grid::pins_at(&gs, end, 1e-6),
            };
            if !(pins.start.is_empty() && pins.end.is_empty()) {
                let mut refs = pins.start.clone();
                refs.extend(pins.end.iter().filter(|g| !pins.start.contains(g)));
                cx.set(id, daidalos_core::components::GridRef(refs))?;
                cx.set(id, pins)?;
            }
        }
        msg(
            format!(
                "{name} を作成({:.2} m、厚 {:.0} mm、{tname})",
                w.length(),
                w.thickness * 1e3
            ),
            id,
        )
    }

    /// 壁の基準線で囲まれた最大の閉領域(選択した壁、なければ全部の壁)
    fn outline_from_walls(&self, doc: &Document, level: Option<ElementId>) -> Option<Vec<P>> {
        let sel = self.selected(doc, Kind::Wall);
        let lines: Vec<(P, P)> = walls_on(doc, level)
            .into_iter()
            .filter(|(i, _)| sel.is_empty() || sel.contains(i))
            .map(|(_, w)| (w.start, w.end))
            .collect();
        room::detect(&lines, 0.5)
            .into_iter()
            .max_by(|a, b| signed_area(a).total_cmp(&signed_area(b)))
    }

    fn slab(&self, cx: &mut Exec) -> R {
        let outline = match text(cx, "points") {
            Some(s) => parse_points(&s)?,
            None => self
                .outline_from_walls(cx.doc(), level_arg(cx).ok().map(|l| l.0))
                .ok_or_else(|| {
                    CommandError::Failed("壁が閉じていません。points を渡すか、閉じた壁を選んでください".into())
                })?,
        };
        let outline = offset(&outline, num(cx, "offset").unwrap_or(0.0));
        let (lv, lname, z) = level_arg(cx)?;
        // `holes`: "x,y x,y x,y;x,y x,y x,y"(穴ごとに `;` で区切る)。階段や吹き抜け
        let holes = match text(cx, "holes") {
            Some(h) => h.split(';').map(parse_points).collect::<Result<Vec<_>, _>>()?,
            None => vec![],
        };
        let s = SlabDef {
            outline,
            holes,
            top: num(cx, "top").unwrap_or(z),
            thickness: num(cx, "thickness").unwrap_or(0.2),
        };
        let area = signed_area(&s.outline).abs();
        let name = text(cx, "name").unwrap_or_else(|| format!("床 {}", count_kind(cx.doc(), Kind::Slab) + 1));
        let id = cx.create(
            Some(Kind::Slab),
            &name,
            &text(cx, "category").unwrap_or_else(|| "床".into()),
            Some(lv),
        )?;
        cx.set(id, s)?;
        msg(format!("{name} を作成({lname}、{area:.1} m²)"), id)
    }

    fn roof(&self, cx: &mut Exec) -> R {
        let outline = match text(cx, "points") {
            Some(s) => parse_points(&s)?,
            None => {
                let ws = walls_on(cx.doc(), level_arg(cx).ok().map(|l| l.0));
                if ws.is_empty() {
                    return fail("壁がありません。points を渡してください");
                }
                let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
                for p in ws.iter().flat_map(|w| [w.1.start, w.1.end]) {
                    for k in 0..2 {
                        lo[k] = lo[k].min(p[k]);
                        hi[k] = hi[k].max(p[k]);
                    }
                }
                vec![lo, [hi[0], lo[1]], hi, [lo[0], hi[1]]]
            }
        };
        let kind = text(cx, "kind")
            .and_then(|k| RoofKind::parse(&k))
            .unwrap_or(RoofKind::Gable);
        let top = walls_on(cx.doc(), level_arg(cx).ok().map(|l| l.0))
            .iter()
            .map(|w| w.1.base + w.1.height)
            .fold(f64::NEG_INFINITY, f64::max);
        let (lv, ..) = level_arg(cx)?;
        let (xs, ys) = (extent(&outline, 0), extent(&outline, 1));
        let r = RoofDef {
            kind,
            outline,
            base: num(cx, "base").unwrap_or(if top.is_finite() { top } else { 3.0 }),
            slope: num(cx, "slope").unwrap_or(0.2),
            eave: num(cx, "eave").unwrap_or(0.5),
            // 棟は長辺の方向
            ridge_x: match text(cx, "ridge").as_deref() {
                Some("x") => true,
                Some("y") => false,
                _ => xs >= ys,
            },
            thickness: num(cx, "thickness").unwrap_or(0.2),
        };
        let name = text(cx, "name").unwrap_or_else(|| format!("屋根 {}", count_kind(cx.doc(), Kind::Roof) + 1));
        let id = cx.create(Some(Kind::Roof), &name, "屋根", Some(lv))?;
        let m = format!(
            "{name} を作成({}、勾配 {:.0}/100、軒の出 {:.1} m)",
            kind.label(),
            r.slope * 100.0,
            r.eave
        );
        cx.set(id, r)?;
        msg(m, id)
    }

    /// レベル。`name`・`z` を省略すると最上階の上に `height`(既定 3 m)で `count` 層まとめて作る(名前は `nFL`)
    fn level(&self, cx: &mut Exec) -> R {
        let count = num(cx, "count").map_or(1, |c| c.max(1.0) as usize);
        let ls = levels(cx.doc());
        let top = ls.last().map_or(0.0, |l| l.2);
        let h = num(cx, "height").unwrap_or(3.0);
        let mut last = None;
        for i in 0..count {
            let n = ls.len() + i;
            let name = match (&text(cx, "name"), i) {
                (Some(t), 0) => t.clone(),
                _ => format!("{}FL", n + 1),
            };
            let z = match (num(cx, "z"), i) {
                (Some(z), 0) => z,
                (Some(z), _) => z + h * i as f64,
                (None, _) => top + h * (i + 1) as f64,
            };
            if by_name(cx.doc(), &name).is_some() {
                return fail(format!("レベル {name} はすでにあります"));
            }
            let id = cx.create(Some(Kind::Level), &name, "レベル", None)?;
            cx.set(id, Elevation(z))?;
            last = Some((id, name, z));
        }
        let (id, name, z) = last.expect("1 つはある");
        msg(format!("レベル {name} を作成(高さ {z:.3} m、{count} 層)"), id)
    }

    /// 通り芯。`name` を省略すると縦線は X<n>、横線は Y<n> と番号を振る。`count`・`spacing` で平行に一括作成する
    fn grid(&self, cx: &mut Exec) -> R {
        let (Some(x0), Some(y0), Some(x1), Some(y1)) = (num(cx, "x0"), num(cx, "y0"), num(cx, "x1"), num(cx, "y1"))
        else {
            return fail("x0・y0・x1・y1 が必要です");
        };
        let vertical = (x1 - x0).abs() < (y1 - y0).abs();
        let prefix = if vertical { "X" } else { "Y" };
        let count = num(cx, "count").map_or(1, |c| c.max(1.0) as usize);
        let spacing = num(cx, "spacing").unwrap_or(0.0);
        let mut next = cx
            .doc()
            .query::<(&Kind, &Name)>()
            .iter()
            .filter(|(k, n)| **k == Kind::Grid && n.0.starts_with(prefix))
            .count()
            + 1;
        let mut last = None;
        for i in 0..count {
            let name = match (&text(cx, "name"), i) {
                (Some(t), 0) => t.clone(),
                _ => {
                    while by_name(cx.doc(), &format!("{prefix}{next}")).is_some() {
                        next += 1;
                    }
                    let n = format!("{prefix}{next}");
                    next += 1;
                    n
                }
            };
            if by_name(cx.doc(), &name).is_some() {
                return fail(format!("{name} はすでにあります"));
            }
            let off = spacing * i as f64;
            let (dx, dy) = if vertical { (off, 0.0) } else { (0.0, off) };
            let id = cx.create(Some(Kind::Grid), &name, "通り芯", None)?;
            cx.set(
                id,
                GridLine {
                    start: [x0 + dx, y0 + dy],
                    end: [x1 + dx, y1 + dy],
                },
            )?;
            last = Some((id, name));
        }
        let (id, name) = last.expect("1 つはある");
        msg(format!("通り芯 {name} まで {count} 本を作成"), id)
    }

    /// 直階段。`from`〜`to` のレベルの高さ差を段数で割って蹴上げを決める
    fn stair(&self, cx: &mut Exec) -> R {
        let (Some(x), Some(y)) = (num(cx, "x"), num(cx, "y")) else {
            return fail("1 段目の左端 x・y が必要です");
        };
        let ls = levels(cx.doc());
        let find = |n: Option<String>, last: bool| -> Result<(ElementId, f64), CommandError> {
            match n {
                Some(n) => ls
                    .iter()
                    .find(|l| l.1 == n)
                    .map(|l| (l.0, l.2))
                    .ok_or_else(|| CommandError::Failed(format!("レベル {n} がありません"))),
                None => (if last { ls.last() } else { ls.first() })
                    .map(|l| (l.0, l.2))
                    .ok_or_else(|| CommandError::Failed("レベルがありません".into())),
            }
        };
        let (lv, z0) = find(text(cx, "from"), false)?;
        let (_, z1) = find(text(cx, "to"), true)?;
        if z1 <= z0 {
            return fail("to のレベルが from より低いです");
        }
        let dir = match text(cx, "dir").as_deref() {
            Some("+x") => 0.0,
            Some("+y") | None => 90.0,
            Some("-x") => 180.0,
            Some("-y") => 270.0,
            Some(d) => d
                .parse::<f64>()
                .map_err(|_| CommandError::Failed(format!("dir {d:?} は +x/-x/+y/-y か角度(度)です")))?,
        }
        .to_radians();
        let h = z1 - z0;
        let risers = num(cx, "risers")
            .map_or_else(|| (h / 0.2).ceil() as u32, |n| n as u32)
            .max(2);
        let s = StairDef {
            origin: [x, y],
            dir,
            width: num(cx, "width").unwrap_or(0.91),
            risers,
            rise: h / risers as f64,
            going: num(cx, "going").unwrap_or(0.24),
            base: z0,
        };
        let name = text(cx, "name").unwrap_or_else(|| format!("階段 {}", count_kind(cx.doc(), Kind::Stair) + 1));
        let m = format!(
            "{name} を作成({risers} 段、蹴上げ {:.0} mm・踏面 {:.0} mm、幅 {:.2} m)",
            s.rise * 1e3,
            s.going * 1e3,
            s.width
        );
        let id = cx.create(Some(Kind::Stair), &name, "階段", Some(lv))?;
        cx.set(id, s)?;
        msg(m, id)
    }

    fn opening(&self, cx: &mut Exec, kind: OpeningKind) -> R {
        let doc = cx.doc();
        let host = match text(cx, "host") {
            Some(n) => by_name(doc, &n).ok_or_else(|| CommandError::Failed(format!("壁 {n} がありません")))?,
            None => *self
                .selected(doc, Kind::Wall)
                .first()
                .ok_or_else(|| CommandError::Failed("壁を選ぶか host を渡してください".into()))?,
        };
        let w = *doc
            .get::<WallDef>(host)
            .ok_or_else(|| CommandError::Failed("host は壁ではありません".into()))?;
        let (dw, dh, dsill) = match kind {
            OpeningKind::Door => (0.9, 2.1, 0.0),
            OpeningKind::Shutter => (4.0, 4.5, 0.0),
            OpeningKind::Window => (1.8, 1.2, 0.9),
            OpeningKind::Void => (1.0, 1.0, 0.0),
        };
        let (width, height) = (num(cx, "width").unwrap_or(dw), num(cx, "height").unwrap_or(dh));
        let sill = num(cx, "sill").unwrap_or(dsill);
        let offset = num(cx, "offset").unwrap_or(w.length() / 2.0);
        // 壁の範囲外は拒否する
        if width <= 0.0 || height <= 0.0 || sill < 0.0 {
            return fail("開口の幅・高さは正、腰高は 0 以上にしてください");
        }
        if offset - width / 2.0 < -1e-9 || offset + width / 2.0 > w.length() + 1e-9 {
            return fail(format!(
                "開口が壁の範囲外です(壁の長さ {:.2} m、開口 {:.2}〜{:.2} m)",
                w.length(),
                offset - width / 2.0,
                offset + width / 2.0
            ));
        }
        if sill + height > w.height + 1e-9 {
            return fail(format!("開口が壁の高さ {:.2} m を超えます", w.height));
        }
        let mut n = 1;
        for (_, o) in doc
            .query::<(&ElementId, &OpeningDef)>()
            .iter()
            .filter(|(_, o)| o.host == host)
        {
            if (o.offset - offset).abs() < (o.width + width) / 2.0 - 1e-9 {
                return fail(format!("{} と重なります", o.mark));
            }
        }
        n += doc.query::<&OpeningDef>().iter().filter(|o| o.kind == kind).count();
        let mark = format!("{}{n}", kind.prefix());
        let swing = if kind == OpeningKind::Door {
            text(cx, "swing").unwrap_or_else(|| "左".into())
        } else {
            String::new()
        };
        let lv = doc.get::<daidalos_core::components::Level>(host).map(|l| l.0);
        let name = text(cx, "name").unwrap_or_else(|| format!("{} {mark}", kind.label()));
        let cat = if kind == OpeningKind::Window { "窓" } else { "ドア" };
        let id = cx.create(Some(Kind::Opening), &name, cat, lv)?;
        cx.set(
            id,
            OpeningDef {
                host,
                offset,
                width,
                height,
                sill,
                kind,
                swing,
                flip: flag(cx, "flip", false),
                mark: mark.clone(),
            },
        )?;
        msg(format!("{name} を配置({width:.2} × {height:.2} m、符号 {mark})"), id)
    }

    fn wall_arg(&self, cx: &Exec, k: &str) -> Result<(ElementId, WallDef), CommandError> {
        let n = text(cx, k).ok_or_else(|| CommandError::Failed(format!("{k} に壁の名前を渡してください")))?;
        let id = by_name(cx.doc(), &n).ok_or_else(|| CommandError::Failed(format!("壁 {n} がありません")))?;
        let w = *cx
            .doc()
            .get::<WallDef>(id)
            .ok_or_else(|| CommandError::Failed(format!("{n} は壁ではありません")))?;
        Ok((id, w))
    }

    /// 壁を左(基準線の進行方向に向かって左)へ `dist` m ずらして複写する(負で右。`copy` が偽なら動かす)
    fn offset_walls(&self, cx: &mut Exec) -> R {
        let dist = num(cx, "dist").unwrap_or(0.5);
        let keep = cx.args().get("copy").and_then(Value::as_bool).unwrap_or(true);
        let ids = match text(cx, "target") {
            Some(_) => vec![self.wall_arg(cx, "target")?.0],
            None => self.selected(cx.doc(), Kind::Wall),
        };
        if ids.is_empty() {
            return fail("壁を選ぶか target を渡してください");
        }
        let mut made = Vec::new();
        for id in ids {
            let mut w = *cx.doc().get::<WallDef>(id).expect("壁");
            let l = w.length();
            let d = [-(w.end[1] - w.start[1]) / l * dist, (w.end[0] - w.start[0]) / l * dist];
            for p in [&mut w.start, &mut w.end] {
                *p = [p[0] + d[0], p[1] + d[1]];
            }
            if keep {
                let name = format!("壁 {}", count_kind(cx.doc(), Kind::Wall) + 1);
                let lv = cx.doc().get::<daidalos_core::components::Level>(id).map(|l| l.0);
                let ty = cx.doc().get::<TypeRef>(id).copied();
                let new = cx.create(Some(Kind::Wall), &name, "外壁", lv)?;
                cx.set(new, w)?;
                if let Some(t) = ty {
                    cx.set(new, t)?;
                }
                made.push(new.0);
            } else {
                cx.set(id, w)?;
            }
        }
        Ok(json!({"message": format!("壁を {dist:.2} m オフセット"), "select": made}))
    }

    /// `target` の壁を、`ref` の壁の基準線の上に平行移動する(平行でなければ拒否)
    fn align_wall(&self, cx: &mut Exec) -> R {
        let (_, r) = self.wall_arg(cx, "ref")?;
        let (id, t) = self.wall_arg(cx, "target")?;
        let (lr, lt) = (r.length(), t.length());
        let (u, v) = (
            [(r.end[0] - r.start[0]) / lr, (r.end[1] - r.start[1]) / lr],
            [(t.end[0] - t.start[0]) / lt, (t.end[1] - t.start[1]) / lt],
        );
        if (u[0] * v[1] - u[1] * v[0]).abs() > 1e-3 {
            return fail("位置合わせは平行な壁どうしだけです");
        }
        let d = (t.start[0] - r.start[0]) * -u[1] + (t.start[1] - r.start[1]) * u[0];
        let mv = [u[1] * d, -u[0] * d];
        let mut t = t;
        for p in [&mut t.start, &mut t.end] {
            *p = [p[0] + mv[0], p[1] + mv[1]];
        }
        cx.set(id, t)?;
        Ok(json!(format!("壁を {:.3} m 動かして位置を合わせた", d.abs())))
    }

    /// 2 枚の壁を角で合わせる(コーナーにトリム/延長)。クリックした側を残し、遠い方の端を交点へ動かす
    fn trim_walls(&self, cx: &mut Exec) -> R {
        let (ia, mut a) = self.wall_arg(cx, "a")?;
        let (ib, mut b) = self.wall_arg(cx, "b")?;
        let at = |cx: &Exec, x: &str, y: &str| [num(cx, x).unwrap_or(f64::NAN), num(cx, y).unwrap_or(f64::NAN)];
        let (ca, cb) = (at(cx, "ax", "ay"), at(cx, "bx", "by"));
        let (r, s) = (
            [a.end[0] - a.start[0], a.end[1] - a.start[1]],
            [b.end[0] - b.start[0], b.end[1] - b.start[1]],
        );
        let den = r[0] * s[1] - r[1] * s[0];
        if den.abs() < 1e-9 {
            return fail("平行な壁はトリムできません");
        }
        let q = [b.start[0] - a.start[0], b.start[1] - a.start[1]];
        let t = (q[0] * s[1] - q[1] * s[0]) / den;
        let p = [a.start[0] + r[0] * t, a.start[1] + r[1] * t];
        let far = |w: &mut WallDef, c: [f64; 2]| {
            let d = |e: [f64; 2], o: [f64; 2]| (e[0] - o[0]).hypot(e[1] - o[1]);
            // クリックがあれば遠い端、なければ交点に近い端を交点へ動かす
            let move_start = if c[0].is_nan() {
                d(w.start, p) < d(w.end, p)
            } else {
                d(w.start, c) > d(w.end, c)
            };
            if move_start {
                w.start = p;
            } else {
                w.end = p;
            }
        };
        far(&mut a, ca);
        far(&mut b, cb);
        cx.set(ia, a)?;
        cx.set(ib, b)?;
        Ok(json!(format!(
            "{} と {} を角で合わせた",
            text(cx, "a").unwrap_or_default(),
            text(cx, "b").unwrap_or_default()
        )))
    }

    /// タイププロパティの編集。壁タイプの厚さ・構成を直し、そのタイプの壁すべてに反映する(1 つの Undo)
    fn type_edit(&self, cx: &mut Exec) -> R {
        let sel = self.selection.lock().expect("lock").clone();
        let name = match text(cx, "name").filter(|n| !n.is_empty()) {
            Some(n) => n,
            None => sel
                .iter()
                .find_map(|i| {
                    let t = cx.doc().get::<TypeRef>(*i)?;
                    Some(cx.doc().get::<Name>(t.0)?.0.clone())
                })
                .ok_or_else(|| CommandError::Failed("タイプ名を渡すか、タイプを持つ壁を選んでください".into()))?,
        };
        let (tid, mut wt) = ensure_wall_type(cx, &name)?;
        if let Some(t) = num(cx, "thickness") {
            if t <= 0.0 {
                return fail("厚さは正にしてください");
            }
            wt.thickness = t;
        }
        if let Some(l) = text(cx, "layers").filter(|l| !l.is_empty()) {
            wt.layers = l
                .split(['/', ','])
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
        }
        cx.set(tid, wt.clone())?;
        let users: Vec<ElementId> = cx
            .doc()
            .query::<(&ElementId, &TypeRef, &WallDef)>()
            .iter()
            .filter(|(_, t, _)| t.0 == tid)
            .map(|(i, _, _)| *i)
            .collect();
        for id in &users {
            let mut w = *cx.doc().get::<WallDef>(*id).expect("壁");
            w.thickness = wt.thickness;
            cx.set(*id, w)?;
        }
        Ok(json!(format!(
            "タイプ {name}: 厚さ {:.3} m、{} 枚の壁に反映",
            wt.thickness,
            users.len()
        )))
    }

    fn finish(&self, cx: &mut Exec) -> R {
        let mut targets = Vec::new();
        if let Some(n) = text(cx, "target") {
            targets.push(by_name(cx.doc(), &n).ok_or_else(|| CommandError::Failed(format!("要素 {n} がありません")))?);
        } else {
            let sel = self.selection.lock().expect("lock").clone();
            targets.extend(
                sel.into_iter()
                    .filter(|i| matches!(cx.doc().get::<Kind>(*i), Some(Kind::Wall | Kind::Slab | Kind::Room))),
            );
        }
        if targets.is_empty() {
            return fail("壁・床・室を選ぶか target を渡してください");
        }
        for id in &targets {
            let mut f = cx.doc().get::<Finish>(*id).cloned().unwrap_or_default();
            for (k, slot) in [
                ("inner", &mut f.inner),
                ("outer", &mut f.outer),
                ("floor", &mut f.floor),
                ("ceiling", &mut f.ceiling),
            ] {
                if let Some(v) = text(cx, k) {
                    *slot = v;
                }
            }
            cx.set(*id, f)?;
        }
        Ok(json!(format!("{} 要素の仕上げを設定", targets.len())))
    }

    fn room(&self, cx: &mut Exec) -> R {
        let (lv, ..) = level_arg(cx)?;
        // 同じレベルの壁だけで室を作る(上下階の壁を混ぜない)
        let lines: Vec<(P, P)> = walls_on(cx.doc(), Some(lv))
            .into_iter()
            .map(|(_, w)| (w.start, w.end))
            .collect();
        let faces = room::detect(&lines, 0.5);
        if faces.is_empty() {
            return fail("壁で囲まれた領域がありません");
        }
        let ceiling = num(cx, "ceiling_h").unwrap_or(3.0);
        // `names`: "x,y=室名;x,y=室名"。点を含む室にその名前を付ける
        let named: Vec<(P, String)> = text(cx, "names")
            .map(|s| {
                s.split(';')
                    .filter_map(|t| {
                        let (p, n) = t.split_once('=')?;
                        let (x, y) = p.split_once(',')?;
                        Some(([x.trim().parse().ok()?, y.trim().parse().ok()?], n.trim().to_string()))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let centroid = |p: &[P]| {
            [
                p.iter().map(|q| q[0]).sum::<f64>() / p.len() as f64,
                p.iter().map(|q| q[1]).sum::<f64>() / p.len() as f64,
            ]
        };
        let existing: Vec<(ElementId, P)> = cx
            .doc()
            .query::<(&ElementId, &RoomDef)>()
            .iter()
            .map(|(i, r)| (*i, centroid(&r.boundary)))
            .collect();
        let (mut made, mut kept) = (0, 0);
        for (k, f) in faces.into_iter().enumerate() {
            let c = centroid(&f);
            // 重心が同じ室は名前を残して外形だけ更新する
            let old = existing
                .iter()
                .find(|(_, e)| (e[0] - c[0]).hypot(e[1] - c[1]) < 1e-3)
                .map(|e| e.0);
            let id = match old {
                Some(id) => {
                    kept += 1;
                    id
                }
                None => {
                    made += 1;
                    let n = count_kind(cx.doc(), Kind::Room) + 1;
                    let name = match (text(cx, "name"), k) {
                        _ if named.iter().any(|(p, _)| inside(&f, *p)) => named
                            .iter()
                            .find(|(p, _)| inside(&f, *p))
                            .map(|x| x.1.clone())
                            .unwrap_or_default(),
                        (Some(n), 0) => n,
                        _ => format!("室 {n}"),
                    };
                    cx.create(Some(Kind::Room), &name, "室", Some(lv))?
                }
            };
            let h = cx.doc().get::<RoomDef>(id).map_or(ceiling, |r| r.ceiling_h);
            cx.set(
                id,
                RoomDef {
                    boundary: f,
                    ceiling_h: if old.is_some() { h } else { ceiling },
                },
            )?;
        }
        Ok(json!(format!("室を {made} 件作成、{kept} 件を更新")))
    }

    /// 平面図・断面図のビュー定義をドキュメントに保存する
    fn view(&self, cx: &mut Exec, section: bool) -> R {
        let (_, lname, z) = level_arg(cx)?;
        let (kind, name) = if section {
            let (Some(x0), Some(y0), Some(x1), Some(y1)) = (num(cx, "x0"), num(cx, "y0"), num(cx, "x1"), num(cx, "y1"))
            else {
                return fail("切断線 x0・y0・x1・y1 が必要です");
            };
            let n = daidalos_view::views(cx.doc())
                .iter()
                .filter(|v| matches!(v.2.kind, ViewKind::Section { .. }))
                .count()
                + 1;
            (
                ViewKind::Section {
                    a: [x0, y0],
                    b: [x1, y1],
                },
                text(cx, "name").unwrap_or_else(|| format!("断面図 {n}")),
            )
        } else {
            (
                ViewKind::Plan { elevation: z },
                text(cx, "name").unwrap_or_else(|| format!("平面図: {lname}")),
            )
        };
        let def = ViewDef {
            kind,
            camera: Camera::default(),
            section: None,
            style: Style::default(),
            hidden_categories: vec![],
            scale: num(cx, "scale").unwrap_or(100.0) as u32,
            hidden_levels: vec![],
            hidden_systems: vec![],
            ext: daidalos_view::ViewExt {
                cut: section.then(|| daidalos_view::SectionExt {
                    depth: num(cx, "depth").unwrap_or(6.0).max(0.01),
                    flip: flag(cx, "flip", false),
                    horizontal: false,
                }),
                ..Default::default()
            },
        };
        let msg_ = format!("{name} を作成(1 : {})", def.scale);
        let id = match daidalos_view::views(cx.doc()).into_iter().find(|v| v.1 == name) {
            Some(v) => v.0,
            None => cx.create(None, &name, "ビュー", None)?,
        };
        cx.set(id, def)?;
        msg(msg_, id)
    }

    /// 任意カテゴリの集計表を作る(同名なら更新)。表は結果パネルとプロジェクトブラウザに出る
    fn fschedule(&self, cx: &mut Exec) -> R {
        use crate::schedule::*;
        let category = text(cx, "category").unwrap_or_else(|| "Wall".into());
        if kind_of(&category).is_none() {
            return fail(format!("カテゴリ {category} がありません"));
        }
        let list = |k: &str| -> Vec<String> {
            text(cx, k)
                .map(|s| {
                    s.split([',', '、'])
                        .map(|t| t.trim().to_string())
                        .filter(|t| !t.is_empty())
                        .collect()
                })
                .unwrap_or_default()
        };
        let mut fields = list("fields");
        if fields.is_empty() {
            fields = vec!["name".into()];
        }
        let avail = available_fields(cx.doc(), &category);
        if let Some(bad) = fields.iter().find(|f| !avail.contains(f)) {
            return fail(format!("フィールド {bad} はありません(選べる: {})", avail.join("・")));
        }
        let def = ScheduleDef {
            sort: text(cx, "sort").unwrap_or_default(),
            desc: flag(cx, "desc", false),
            totals: list("totals"),
            category: category.clone(),
            fields,
        };
        let (cols, rows, _) = table(cx.doc(), &def);
        let name = text(cx, "name").unwrap_or_else(|| format!("集計表: {category}"));
        let id = match all(cx.doc()).into_iter().find(|s| s.1 == name) {
            Some(s) => s.0,
            None => cx.create(None, &name, "集計表", None)?,
        };
        cx.set(id, def)?;
        Ok(json!({ "message": format!("{name}: {} 行", rows.len()), "columns": cols, "rows": rows, "id": id.0 }))
    }

    /// 集計表(`schedule`)か凡例(`legend`=true: 壁タイプと建具符号)をシートの (x, y) に置く。置いた時点の写し
    fn sheettable(&self, cx: &mut Exec) -> R {
        use daidalos_view::sheet::{Sheet, SheetTable, sheets};
        let Some(sname) = text(cx, "sheet") else {
            return fail("sheet にシート名を渡してください");
        };
        let Some((sid, _, mut sh)) = sheets(cx.doc()).into_iter().find(|s| s.1 == sname) else {
            return fail(format!("シート {sname} がありません"));
        };
        let (title, rows) = if flag(cx, "legend", false) {
            let mut r = vec![vec!["符号".to_string(), "内容".to_string()]];
            for (_, o) in cx.doc().query::<(&ElementId, &OpeningDef)>().iter() {
                r.push(vec![o.mark.clone(), format!("{:?} {}x{}", o.kind, o.width, o.height)]);
            }
            r.dedup();
            ("凡例".to_string(), r)
        } else {
            let Some(n) = text(cx, "schedule") else {
                return fail("schedule に集計表名を渡すか legend を true にしてください");
            };
            let Some(d) = crate::schedule::all(cx.doc()).into_iter().find(|s| s.1 == n) else {
                return fail(format!("集計表 {n} がありません"));
            };
            let (cols, mut rows, _) = crate::schedule::table(cx.doc(), &d.2);
            rows.insert(0, cols);
            (n, rows)
        };
        let at = [num(cx, "x0").unwrap_or(30.0), num(cx, "y0").unwrap_or(250.0)];
        let n = rows.len();
        sh.tables.push(SheetTable {
            title: title.clone(),
            at,
            rows,
        });
        let _: &Sheet = &sh;
        cx.set(sid, sh)?;
        msg(format!("{title} を {sname} に置いた({n} 行)"), sid)
    }

    /// 文字・タグ・キーノートを置く。タグは一番近い壁・建具・室(1.5 m 以内)に付き、符号・名前に追従する
    fn note(&self, cx: &mut Exec, kind: &str) -> R {
        let (Some(x), Some(y)) = (num(cx, "x0"), num(cx, "y0")) else {
            return fail("位置 x0・y0 が必要です");
        };
        let at = [x, y];
        let (mut host, mut leader) = (-1, at);
        let mut body = text(cx, "text").unwrap_or_default();
        if kind == "tag" {
            let Some((id, c)) = crate::note::nearest(cx.doc(), at, 1.5) else {
                return fail("タグを付ける壁・建具・室が近くにありません");
            };
            (host, leader) = (id.0 as i64, c);
        } else if kind == "keynote" {
            if let Some(k) = text(cx, "key") {
                body = format!("{k}: {body}");
            }
            if let (Some(lx), Some(ly)) = (num(cx, "lx"), num(cx, "ly")) {
                leader = [lx, ly];
            }
        } else if body.is_empty() {
            return fail("text に文字を渡してください");
        }
        let k = cx.doc().query::<&crate::note::NoteDef>().iter().count() + 1;
        let label = match kind {
            "tag" => "タグ",
            "keynote" => "キーノート",
            _ => "文字",
        };
        let id = cx.create(None, &format!("{label} {k}"), "注釈", None)?;
        cx.set(
            id,
            crate::note::NoteDef {
                kind: kind.into(),
                at,
                text: body,
                host,
                leader,
            },
        )?;
        msg(format!("{label} {k} を配置"), id)
    }

    /// 永続寸法を置く。点は壁の端点の近く(0.25 m)なら壁に結びつき、壁が動くと追従する
    fn dim(&self, cx: &mut Exec, kind: Option<&str>) -> R {
        let eqmode = kind == Some("eq");
        let kind = kind
            .filter(|k| *k != "eq")
            .map(String::from)
            .or_else(|| text(cx, "kind"))
            .unwrap_or_else(|| "aligned".into());
        let n = if kind == "angle" || eqmode || (kind == "aligned" && num(cx, "x2").is_some()) {
            3
        } else {
            2
        };
        let mut pts = Vec::new();
        for i in 0..n {
            let (Some(x), Some(y)) = (num(cx, &format!("x{i}")), num(cx, &format!("y{i}"))) else {
                return fail(format!("寸法の点 x{i}・y{i} が必要です"));
            };
            pts.push([x, y]);
        }
        let (mut hosts, mut ends) = (Vec::new(), Vec::new());
        for p in &pts {
            let hit = walls(cx.doc()).into_iter().find_map(|(id, w)| {
                [(0u32, w.start), (1, w.end)]
                    .into_iter()
                    .find(|(_, q)| (q[0] - p[0]).hypot(q[1] - p[1]) < 0.25)
                    .map(|(e, _)| (id.0 as i64, e))
            });
            hosts.push(hit.map_or(-1, |h| h.0));
            ends.push(hit.map_or(0, |h| h.1));
        }
        let mut d = crate::dim::DimDef {
            kind,
            pts: pts.clone(),
            hosts,
            ends,
            offset: num(cx, "offset").unwrap_or(0.8),
            lock: flag(cx, "lock", false),
            eq: eqmode || flag(cx, "eq", false),
            value: 0.0,
            style: text(cx, "style").unwrap_or_else(|| "mm".into()),
            prefix: text(cx, "prefix").unwrap_or_default(),
        };
        d.value = d.measure(&d.points(cx.doc()));
        if d.value < 1e-9 {
            return fail("寸法の 2 点が同じ位置です");
        }
        let k = cx.doc().query::<&crate::dim::DimDef>().iter().count() + 1;
        let name = text(cx, "name").unwrap_or_else(|| format!("寸法 {k}"));
        let msg_ = format!("{name} を配置({})", d.text(d.value));
        let id = cx.create(None, &name, "寸法", None)?;
        cx.set(id, d)?;
        msg(msg_, id)
    }

    /// 寸法のロック・EQ を切り替える。壁を選んでいれば、その壁の長さをロックする寸法を作る
    fn lock(&self, cx: &mut Exec, eq: bool) -> R {
        let sel = self.selection.lock().expect("lock").clone();
        let mut n = 0;
        for id in sel {
            if let Some(mut d) = cx.doc().get::<crate::dim::DimDef>(id).cloned() {
                if eq {
                    d.eq = !d.eq;
                } else {
                    d.lock = flag(cx, "lock", !d.lock);
                }
                cx.set(id, d)?;
                n += 1;
            } else if !eq && let Some(w) = cx.doc().get::<WallDef>(id).copied() {
                let k = cx.doc().query::<&crate::dim::DimDef>().iter().count() + 1;
                let nm = by_name_of(cx.doc(), id);
                let d = crate::dim::DimDef {
                    kind: "aligned".into(),
                    pts: vec![w.start, w.end],
                    hosts: vec![id.0 as i64; 2],
                    ends: vec![0, 1],
                    offset: w.thickness / 2.0 + 0.8,
                    lock: true,
                    eq: false,
                    value: w.length(),
                    style: "mm".into(),
                    prefix: String::new(),
                };
                let did = cx.create(None, &format!("寸法 {k}({nm}の長さ)"), "寸法", None)?;
                cx.set(did, d)?;
                n += 1;
            }
        }
        if n == 0 {
            return fail("寸法か壁を選んでください");
        }
        Ok(json!(format!("{n} 件のロック・EQ を切り替え")))
    }

    /// 寸法の値を直す: 終点側の壁の端点を動かし、接続壁・ロックした寸法を追従させる
    fn dimedit(&self, cx: &mut Exec) -> R {
        let v = text(cx, "value")
            .and_then(|s| s.trim_end_matches(" m").parse::<f64>().ok())
            .or_else(|| num(cx, "value"))
            .filter(|v| *v > 1e-6)
            .ok_or_else(|| CommandError::Failed("value に正の数(m)を渡してください".into()))?;
        let sel = self.selection.lock().expect("lock").clone();
        for id in sel {
            let Some(mut d) = cx.doc().get::<crate::dim::DimDef>(id).cloned() else {
                continue;
            };
            if d.kind != "aligned" || d.hosts.len() != 2 || d.hosts[1] < 0 {
                return fail("壁の端点に結びついた整列寸法だけ値を直せます");
            }
            let p = d.points(cx.doc());
            let len = (p[1][0] - p[0][0]).hypot(p[1][1] - p[0][1]).max(1e-9);
            let wid = ElementId(d.hosts[1] as u64);
            let mut w = *cx
                .doc()
                .get::<WallDef>(wid)
                .ok_or_else(|| CommandError::Failed("壁がありません".into()))?;
            let before = vec![(wid, w)];
            let np = [
                p[0][0] + (p[1][0] - p[0][0]) / len * v,
                p[0][1] + (p[1][1] - p[0][1]) / len * v,
            ];
            if d.ends[1] == 0 {
                w.start = np
            } else {
                w.end = np
            }
            cx.set(wid, w)?;
            d.value = v;
            cx.set(id, d)?;
            self.apply_solve(cx, &before)?;
            return Ok(json!(format!("寸法を {v:.3} m に変更")));
        }
        fail("寸法を選んでください")
    }

    /// 壁が動いた後の追従(接続壁・ロック寸法)を書き込む
    fn apply_solve(&self, cx: &mut Exec, before: &[(ElementId, WallDef)]) -> Result<usize, CommandError> {
        let ch = crate::dim::solve(cx.doc(), before);
        let n = ch.len();
        for (id, w) in ch {
            cx.set(id, w)?;
        }
        Ok(n)
    }

    /// 動かす前の壁(`before`: [[id, [sx,sy], [ex,ey]], ...])を渡して追従だけを行う(移動・回転ツールの後に呼ぶ)
    fn solve_cmd(&self, cx: &mut Exec) -> R {
        let arr = cx
            .args()
            .get("before")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let before: Vec<(ElementId, WallDef)> = arr
            .iter()
            .filter_map(|e| {
                let id = ElementId(e.get(0)?.as_u64()?);
                let pt = |k: usize| Some([e.get(k)?.get(0)?.as_f64()?, e.get(k)?.get(1)?.as_f64()?]);
                let w = *cx.doc().get::<WallDef>(id)?;
                Some((
                    id,
                    WallDef {
                        start: pt(1)?,
                        end: pt(2)?,
                        ..w
                    },
                ))
            })
            .collect();
        let n = self.apply_solve(cx, &before)?;
        Ok(json!(format!("接続壁・ロック寸法の追従: {n} 壁")))
    }

    /// 選択したドアの開き勝手(`hand`: 左右)・開く向き(`facing`: 内外)を反転する
    fn flip(&self, cx: &mut Exec, face: bool) -> R {
        let axis = if face {
            "facing".to_string()
        } else {
            text(cx, "axis").unwrap_or_else(|| "hand".into())
        };
        let sel = self.selection.lock().expect("lock").clone();
        let mut n = 0;
        for id in sel {
            let Some(mut o) = cx.doc().get::<OpeningDef>(id).cloned() else {
                continue;
            };
            if o.kind != OpeningKind::Door {
                continue;
            }
            match axis.as_str() {
                "hand" => o.swing = if o.swing == "右" { "左".into() } else { "右".into() },
                "facing" => o.flip = !o.flip,
                a => return fail(format!("axis は hand か facing です: {a}")),
            }
            cx.set(id, o)?;
            n += 1;
        }
        if n == 0 {
            return fail("ドアを選んでください");
        }
        Ok(json!(format!(
            "{n} 個のドアの{}を反転",
            if axis == "hand" {
                "開き勝手(左右)"
            } else {
                "開く向き(内外)"
            }
        )))
    }

    /// インスペクタからの編集。選択した壁・開口・室に値を適用する(値は文字列で渡る)
    fn edit(&self, cx: &mut Exec) -> R {
        let sel = self.selection.lock().expect("lock").clone();
        let get = |k: &str| -> Result<Option<f64>, CommandError> {
            text(cx, k)
                .map(|s| {
                    s.trim_end_matches(" m")
                        .parse::<f64>()
                        .map_err(|_| CommandError::Failed(format!("{k} = {s:?} は数値ではありません")))
                })
                .transpose()
        };
        let (thickness, height, width, sill, ceiling) = (
            get("thickness")?,
            get("height")?,
            get("width")?,
            get("sill")?,
            get("ceiling_h")?,
        );
        // 建具表のセル編集: `dim` は「幅×高さ」(mm)
        let (width, height) = match text(cx, "dim") {
            Some(d) => {
                let v: Vec<f64> = d
                    .split(['×', 'x', 'X'])
                    .filter_map(|t| t.trim().parse::<f64>().ok())
                    .collect();
                let [w, h] = v[..] else {
                    return fail("寸法は 幅×高さ(mm、例: 900×2100)で入れてください");
                };
                (Some(w / 1000.0), Some(h / 1000.0))
            }
            None => (width, height),
        };
        let offset = get("offset")?;
        let length = get("length")?;
        let tname = text(cx, "type");
        let mut n = 0;
        for id in sel {
            match cx.doc().get::<Kind>(id).copied() {
                Some(Kind::Wall) => {
                    let mut w = *cx
                        .doc()
                        .get::<WallDef>(id)
                        .ok_or_else(|| CommandError::Failed("壁の定義がありません".into()))?;
                    if let Some(t) = &tname {
                        let (tid, wt) = ensure_wall_type(cx, t)?;
                        w.thickness = wt.thickness;
                        cx.set(id, TypeRef(tid))?;
                    }
                    w.thickness = thickness.unwrap_or(w.thickness);
                    w.height = height.unwrap_or(w.height);
                    if let Some(l) = length.filter(|l| *l > 1e-6) {
                        let k = l / w.length();
                        w.end = [
                            w.start[0] + (w.end[0] - w.start[0]) * k,
                            w.start[1] + (w.end[1] - w.start[1]) * k,
                        ];
                    }
                    if length.is_some() && crate::dim::length_locked(cx.doc(), id) {
                        return fail("長さは寸法ロック中です(ロックを外すか、寸法の値を編集してください)");
                    }
                    let old = *cx.doc().get::<WallDef>(id).expect("確認済み");
                    cx.set(id, w)?;
                    self.apply_solve(cx, &[(id, old)])?;
                }
                Some(Kind::Opening) => {
                    let mut o = cx
                        .doc()
                        .get::<OpeningDef>(id)
                        .cloned()
                        .ok_or_else(|| CommandError::Failed("開口の定義がありません".into()))?;
                    let host = *cx
                        .doc()
                        .get::<WallDef>(o.host)
                        .ok_or_else(|| CommandError::Failed("壁がありません".into()))?;
                    o.width = width.unwrap_or(o.width);
                    o.offset = offset.unwrap_or(o.offset);
                    o.height = height.unwrap_or(o.height);
                    o.sill = sill.unwrap_or(o.sill);
                    if o.offset - o.width / 2.0 < -1e-9
                        || o.offset + o.width / 2.0 > host.length() + 1e-9
                        || o.sill + o.height > host.height + 1e-9
                    {
                        return fail("開口が壁の範囲外になります");
                    }
                    if let Some((_, other)) = cx.doc().query::<(&ElementId, &OpeningDef)>().iter().find(|(i, p)| {
                        **i != id && p.host == o.host && (p.offset - o.offset).abs() < (p.width + o.width) / 2.0 - 1e-9
                    }) {
                        return fail(format!("{} と重なります", other.mark));
                    }
                    cx.set(id, o)?;
                }
                Some(Kind::Room) => {
                    let mut r = cx
                        .doc()
                        .get::<RoomDef>(id)
                        .cloned()
                        .ok_or_else(|| CommandError::Failed("室の定義がありません".into()))?;
                    r.ceiling_h = ceiling.unwrap_or(r.ceiling_h);
                    cx.set(id, r)?;
                }
                _ => continue,
            }
            n += 1;
        }
        if n == 0 {
            return fail("壁・開口・室を選んでください");
        }
        Ok(json!(format!("{n} 要素を更新")))
    }
}

fn extent(p: &[P], k: usize) -> f64 {
    let v = p.iter().map(|q| q[k]);
    v.clone().fold(f64::NEG_INFINITY, f64::max) - v.fold(f64::INFINITY, f64::min)
}

/// 多角形を `d` だけ外側へ広げる(各頂点を二等分線方向へ。凸でも凹でも壁の閉じた輪には十分)
pub fn offset(p: &[P], d: f64) -> Vec<P> {
    if d == 0.0 {
        return p.to_vec();
    }
    let ccw = signed_area(p) > 0.0;
    let n = p.len();
    (0..n)
        .map(|i| {
            let (a, b, c) = (p[(i + n - 1) % n], p[i], p[(i + 1) % n]);
            let nrm = |u: P, v: P| {
                let (dx, dy) = (v[0] - u[0], v[1] - u[1]);
                let l = dx.hypot(dy);
                // 外向き法線(反時計回りなら進行方向の右)
                let s = if ccw { 1.0 } else { -1.0 };
                [dy / l * s, -dx / l * s]
            };
            let (n1, n2) = (nrm(a, b), nrm(b, c));
            let m = [n1[0] + n2[0], n1[1] + n2[1]];
            let k = d / (1.0 + n1[0] * n2[0] + n1[1] * n2[1]);
            [b[0] + m[0] * k, b[1] + m[1] * k]
        })
        .collect()
}

fn by_name_of(doc: &Document, id: ElementId) -> String {
    doc.get::<Name>(id).map(|n| n.0.clone()).unwrap_or_default()
}
