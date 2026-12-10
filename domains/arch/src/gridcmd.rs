//! 通り芯・室を動かすコマンド(`arch.grid.*`・`arch.room.*`)。計算は `grid::plan`、ここは引数と書き込みと返り値。

use std::collections::BTreeMap;

use daidalos_command::{CommandError, Exec};
use daidalos_core::components::{GridLine, GridRef, Kind, Level, Name};
use daidalos_core::{Document, ElementId};
use serde_json::{Value, json};

use crate::cmd::{Arch, by_name, flag, num, text, walls_on};
use crate::grid::{self, Edit, GridDim, GridPins, Plan};
use crate::model::{RoomDef, WallDef};

type P = [f64; 2];
type R = Result<Value, CommandError>;

fn fail<T>(m: impl Into<String>) -> Result<T, CommandError> {
    Err(CommandError::Failed(m.into()))
}

fn gname(doc: &Document, id: ElementId) -> String {
    doc.get::<Name>(id).map_or_else(|| id.to_string(), |n| n.0.clone())
}

fn mm(v: f64) -> String {
    format!("{:.0} mm", v * 1000.0)
}

impl Arch {
    fn pick(&self, cx: &Exec, k: Kind, id_key: &str, name_key: &str) -> Vec<ElementId> {
        let doc = cx.doc();
        let by_id = cx.args().get(id_key).and_then(Value::as_u64).map(ElementId);
        let named = text(cx, name_key).and_then(|n| by_name(doc, &n));
        match by_id.or(named) {
            Some(i) => vec![i],
            None => self.selected(doc, k),
        }
    }

    /// 書き込み(`dry_run` なら何も書かず結果だけ返す)。返り値: message・moved・added・removed
    fn commit(&self, cx: &mut Exec, p: Plan, what: String, id: Option<ElementId>) -> R {
        let doc = cx.doc();
        let msg = format!("{what}: {}", grid::summary(doc, &p));
        let moved: Vec<Value> = p.moved.iter().map(|(i, d)| json!({"id": i.0, "delta": d})).collect();
        let out = json!({"message": msg, "id": id.map(|i| i.0), "moved": moved, "added": [], "removed": []});
        if flag(cx, "dry_run", false) {
            return Ok(out);
        }
        let rooms: Vec<(ElementId, RoomDef)> = p
            .rooms
            .iter()
            .filter_map(|(i, b)| {
                let mut r = doc.get::<RoomDef>(*i)?.clone();
                r.boundary = b.clone();
                Some((*i, r))
            })
            .collect();
        for (i, g) in &p.grids {
            cx.set(*i, *g)?;
        }
        for (i, w) in &p.walls {
            cx.set(*i, *w)?;
        }
        for (i, l) in &p.lines {
            cx.set_value(*i, "Line", Some(json!({"start": l[0], "end": l[1]})))?;
        }
        for (i, t) in &p.places {
            cx.set(*i, *t)?;
        }
        for (i, r) in rooms {
            cx.set(i, r)?;
        }
        Ok(out)
    }

    fn run_edit(&self, cx: &mut Exec, e: Edit, what: String, id: Option<ElementId>) -> R {
        let p = grid::plan(cx.doc(), &e).map_err(CommandError::Failed)?;
        self.commit(cx, p, what, id)
    }

    /// 通り芯を平行移動(`end` を 0/1 で渡すとその端点だけ)
    pub(crate) fn grid_move(&self, cx: &mut Exec) -> R {
        let ids = self.pick(cx, Kind::Grid, "id", "name");
        if ids.is_empty() {
            return fail("通り芯を選んでください");
        }
        let (dx, dy) = (num(cx, "dx").unwrap_or(0.0), num(cx, "dy").unwrap_or(0.0));
        let end = num(cx, "end").map(|e| e as usize);
        let new: BTreeMap<ElementId, GridLine> = ids
            .iter()
            .filter_map(|i| {
                let mut g = *cx.doc().get::<GridLine>(*i)?;
                if end != Some(1) {
                    g.start = [g.start[0] + dx, g.start[1] + dy];
                }
                if end != Some(0) {
                    g.end = [g.end[0] + dx, g.end[1] + dy];
                }
                Some((*i, g))
            })
            .collect();
        let names: Vec<String> = ids.iter().map(|i| gname(cx.doc(), *i)).collect();
        let what = format!("通り芯 {} を {} 移動", names.join("・"), mm(dx.hypot(dy)));
        self.run_edit(cx, Edit::Grids(new), what, ids.first().copied())
    }

    /// 通り芯を `angle`(度、反時計回り)だけ (`cx`,`cy`) まわりに回す
    pub(crate) fn grid_rotate(&self, cx: &mut Exec) -> R {
        let ids = self.pick(cx, Kind::Grid, "id", "name");
        if ids.is_empty() {
            return fail("通り芯を選んでください");
        }
        let a = num(cx, "angle").unwrap_or(0.0).to_radians();
        let (s, c) = a.sin_cos();
        let new: BTreeMap<ElementId, GridLine> = ids
            .iter()
            .filter_map(|i| {
                let g = *cx.doc().get::<GridLine>(*i)?;
                let o = match (num(cx, "cx"), num(cx, "cy")) {
                    (Some(x), Some(y)) => [x, y],
                    _ => [(g.start[0] + g.end[0]) / 2.0, (g.start[1] + g.end[1]) / 2.0],
                };
                let rot = |p: P| {
                    let (x, y) = (p[0] - o[0], p[1] - o[1]);
                    [o[0] + x * c - y * s, o[1] + x * s + y * c]
                };
                Some((
                    *i,
                    GridLine {
                        start: rot(g.start),
                        end: rot(g.end),
                    },
                ))
            })
            .collect();
        let names: Vec<String> = ids.iter().map(|i| gname(cx.doc(), *i)).collect();
        let what = format!("通り芯 {} を {:.1}° 回転", names.join("・"), a.to_degrees());
        self.run_edit(cx, Edit::Grids(new), what, ids.first().copied())
    }

    /// 平行な 2 本の通り芯の距離を `value`(m)にする。`fixed` 側を動かさず `moving` 側を動かす
    fn set_gap(&self, cx: &Exec, fixed: ElementId, moving: ElementId, value: f64) -> Result<Edit, CommandError> {
        let (Some(a), Some(b)) = (cx.doc().get::<GridLine>(fixed), cx.doc().get::<GridLine>(moving)) else {
            return fail("通り芯がありません");
        };
        let u = grid::unit(a).ok_or_else(|| CommandError::Failed("通り芯の長さが 0 です".into()))?;
        if grid::unit(b).is_none_or(|v| (u[0] * v[1] - u[1] * v[0]).abs() > 1e-6) {
            return fail("平行でない通り芯の間隔は編集できません");
        }
        let n = [-u[1], u[0]];
        let cur = (b.start[0] - a.start[0]) * n[0] + (b.start[1] - a.start[1]) * n[1];
        let sign = if cur < 0.0 { -1.0 } else { 1.0 };
        let k = sign * value - cur;
        let sh = |p: P| [p[0] + n[0] * k, p[1] + n[1] * k];
        Ok(Edit::Grids(BTreeMap::from([(
            moving,
            GridLine {
                start: sh(b.start),
                end: sh(b.end),
            },
        )])))
    }

    /// 通り芯どうしの寸法を編集する。`value` は m。`fixed`・`moving` で通り芯を指すか、寸法(`GridDim`)を選ぶ(既定は a が基準)
    pub(crate) fn grid_dimedit(&self, cx: &mut Exec) -> R {
        let v = text(cx, "value")
            .and_then(|s| s.trim_end_matches(" m").parse::<f64>().ok())
            .or_else(|| num(cx, "value"))
            .filter(|v| *v > 1e-6)
            .ok_or_else(|| CommandError::Failed("value に正の数(m)を渡してください".into()))?;
        let one = |k: &str| {
            cx.args()
                .get(k)
                .and_then(Value::as_u64)
                .map(ElementId)
                .or_else(|| text(cx, k).and_then(|n| by_name(cx.doc(), &n)))
        };
        let (fixed, moving) = match (one("fixed"), one("moving")) {
            (Some(f), Some(m)) => (f, m),
            _ => {
                let sel = self.selection.lock().expect("lock").clone();
                let doc = cx.doc();
                if let Some(d) = sel.iter().find_map(|i| doc.get::<GridDim>(*i).copied()) {
                    if text(cx, "fix").as_deref() == Some("b") {
                        (d.b, d.a)
                    } else {
                        (d.a, d.b)
                    }
                } else if let Some(g) = self.selected(doc, Kind::Grid).first().copied() {
                    // 通り芯を選んだときは、基準側の隣との間隔を直す
                    match grid::toward_base(doc, g) {
                        Some((f, _)) => (f, g),
                        None => return fail("基準の通り芯は間隔では動かせません(隣の通り芯を選んでください)"),
                    }
                } else {
                    return fail("通り芯か通り芯の寸法を選ぶか、fixed と moving を渡してください");
                }
            }
        };
        let e = self.set_gap(cx, fixed, moving, v)?;
        let what = format!(
            "通り芯 {} を {} に変更({} を基準)",
            gname(cx.doc(), moving),
            mm(v),
            gname(cx.doc(), fixed)
        );
        self.run_edit(cx, e, what, Some(moving))
    }

    /// 通り芯どうしの永続寸法を作る(`a` が基準)
    pub(crate) fn grid_dim(&self, cx: &mut Exec) -> R {
        let sel = self.selected(cx.doc(), Kind::Grid);
        let pick = |k: &str, i: usize| {
            text(cx, k)
                .and_then(|n| by_name(cx.doc(), &n))
                .or_else(|| sel.get(i).copied())
        };
        let (Some(a), Some(b)) = (pick("a", 0), pick("b", 1)) else {
            return fail("通り芯 a・b(名前)か、通り芯 2 本の選択が必要です");
        };
        let d = GridDim {
            a,
            b,
            at: num(cx, "at").unwrap_or(0.8),
        };
        let Some((_, _, v)) = d.points(cx.doc()) else {
            return fail("通り芯がありません");
        };
        if v < 1e-6 {
            return fail("2 本の通り芯が同じ位置です");
        }
        let nm = format!("通り芯寸法 {}-{}", gname(cx.doc(), a), gname(cx.doc(), b));
        let id = cx.create(None, &nm, "寸法", None)?;
        cx.set(id, d)?;
        Ok(json!({"message": format!("{nm} を配置({})", mm(v)), "id": id.0}))
    }

    /// シリーズ(`series`: 名前の頭文字。例 X)の通り芯の間隔を、基準(最初の通り芯)から順に決め直す。`spacings` を省くと現在の間隔を返す
    pub(crate) fn grid_spacing(&self, cx: &mut Exec) -> R {
        let from_sel = self.selected(cx.doc(), Kind::Grid).first().map(|g| {
            gname(cx.doc(), *g)
                .trim_end_matches(|c: char| c.is_ascii_digit())
                .to_string()
        });
        let Some(prefix) = text(cx, "series").or(from_sel) else {
            return fail("series(通り芯の頭文字。例: X)を渡すか、通り芯を選んでください");
        };
        let doc = cx.doc();
        let all = grid::grids(doc);
        let mut ser: Vec<(ElementId, GridLine)> = all
            .into_iter()
            .filter(|(i, _)| {
                let n = gname(doc, *i);
                n.starts_with(&prefix) && n[prefix.len()..].chars().next().is_some_and(|c| c.is_ascii_digit())
            })
            .collect();
        let Some(first) = ser.first().map(|s| s.1) else {
            return fail(format!("{prefix} の通り芯がありません"));
        };
        let u = grid::unit(&first).ok_or_else(|| CommandError::Failed("通り芯の長さが 0 です".into()))?;
        let n = grid::normal(u);
        let off = |g: &GridLine| (g.start[0] - first.start[0]) * n[0] + (g.start[1] - first.start[1]) * n[1];
        if ser
            .iter()
            .any(|s| grid::unit(&s.1).is_none_or(|v| (u[0] * v[1] - u[1] * v[0]).abs() > 1e-6))
        {
            return fail(format!("{prefix} の通り芯が平行ではありません"));
        }
        ser.sort_by(|a, b| off(&a.1).total_cmp(&off(&b.1)));
        let cur: Vec<f64> = ser.windows(2).map(|w| off(&w[1].1) - off(&w[0].1)).collect();
        let names: Vec<String> = ser.iter().map(|s| gname(doc, s.0)).collect();
        let Some(sp) = text(cx, "spacings") else {
            return Ok(json!({"message": "間隔を返しました", "names": names, "spacings": cur, "base": names[0]}));
        };
        let want: Vec<f64> = sp
            .split([',', ' ', ';'])
            .filter(|s| !s.is_empty())
            .map(|s| {
                s.parse::<f64>().map(|v| {
                    v * if text(cx, "unit").as_deref() == Some("mm") {
                        1e-3
                    } else {
                        1.0
                    }
                })
            })
            .collect::<Result<_, _>>()
            .map_err(|_| CommandError::Failed(format!("間隔 {sp:?} を数値の並びにしてください")))?;
        if want.len() != ser.len() - 1 || want.iter().any(|v| *v <= 1e-6) {
            return fail(format!(
                "間隔は正の数を {} 個({} 本の間)渡してください",
                ser.len() - 1,
                ser.len()
            ));
        }
        let mut pos = off(&ser[0].1);
        let mut new = BTreeMap::new();
        for (k, (id, g)) in ser.iter().enumerate().skip(1) {
            pos += want[k - 1];
            let d = pos - off(g);
            let sh = |p: P| [p[0] + n[0] * d, p[1] + n[1] * d];
            new.insert(
                *id,
                GridLine {
                    start: sh(g.start),
                    end: sh(g.end),
                },
            );
        }
        let what = format!("通り芯 {prefix} の間隔を変更({} を基準)", names[0]);
        self.run_edit(cx, Edit::Grids(new), what, ser.first().map(|s| s.0))
    }

    /// 通り芯の上にある壁・梁の端点、柱・杭・基礎の位置に、通り芯の参照を付ける(`tol` は mm)
    pub(crate) fn grid_bind(&self, cx: &mut Exec) -> R {
        let tol = num(cx, "tol").unwrap_or(10.0) / 1000.0;
        let doc = cx.doc();
        let gs = grid::grids(doc);
        let mut todo: Vec<(ElementId, Option<GridPins>, Vec<ElementId>)> = Vec::new();
        for (id, w) in doc.query::<(&ElementId, &WallDef)>().iter() {
            let p = GridPins {
                start: grid::pins_at(&gs, w.start, tol),
                end: grid::pins_at(&gs, w.end, tol),
            };
            if !(p.start.is_empty() && p.end.is_empty()) {
                let u = union(&p);
                todo.push((*id, Some(p), u));
            }
        }
        for (id, k) in doc.query::<(&ElementId, &Kind)>().iter() {
            if let (Kind::Column | Kind::Beam | Kind::Brace, Some(l)) = (k, grid::line_of(doc, *id)) {
                let (a, b) = ([l[0][0], l[0][1]], [l[1][0], l[1][1]]);
                if (a[0] - b[0]).hypot(a[1] - b[1]) < 1e-6 {
                    let r = grid::pins_at(&gs, a, tol);
                    if !r.is_empty() {
                        todo.push((*id, None, r));
                    }
                } else {
                    let p = GridPins {
                        start: grid::pins_at(&gs, a, tol),
                        end: grid::pins_at(&gs, b, tol),
                    };
                    if !(p.start.is_empty() && p.end.is_empty()) {
                        let u = union(&p);
                        todo.push((*id, Some(p), u));
                    }
                }
            } else if matches!(k, Kind::Column | Kind::Pile | Kind::Footing)
                && let Some(t) = doc.get::<daidalos_core::components::Transform>(*id)
            {
                let r = grid::pins_at(&gs, [t.translation[0], t.translation[1]], tol);
                if !r.is_empty() {
                    todo.push((*id, None, r));
                }
            }
        }
        let n = todo.len();
        for (id, pins, refs) in todo {
            if let Some(p) = pins {
                cx.set(id, p)?;
            }
            cx.set(id, GridRef(refs))?;
        }
        Ok(json!({"message": format!("{n} 要素を通り芯に結びつけました(許容 {:.0} mm)", tol * 1000.0), "count": n}))
    }

    fn room_walls(doc: &Document, room: ElementId) -> Result<(RoomDef, Vec<ElementId>), CommandError> {
        let r = doc
            .get::<RoomDef>(room)
            .ok_or_else(|| CommandError::Failed("室を選んでください".into()))?
            .clone();
        let lv = doc.get::<Level>(room).map(|l| l.0);
        let ws = walls_on(doc, lv);
        let mut ids = Vec::new();
        for i in 0..r.boundary.len() {
            let (a, b) = (r.boundary[i], r.boundary[(i + 1) % r.boundary.len()]);
            ids.extend(edge_walls(&ws, a, b));
        }
        ids.sort();
        ids.dedup();
        Ok((r, ids))
    }

    /// 室を動かす: 囲む壁を平行移動し、接続する壁は伸び縮みする
    pub(crate) fn room_move(&self, cx: &mut Exec) -> R {
        let ids = self.pick(cx, Kind::Room, "id", "name");
        let Some(room) = ids.first().copied() else {
            return fail("室を選んでください");
        };
        let (dx, dy) = (num(cx, "dx").unwrap_or(0.0), num(cx, "dy").unwrap_or(0.0));
        let (_, ws) = Self::room_walls(cx.doc(), room)?;
        if ws.is_empty() {
            return fail("室を囲む壁がありません");
        }
        let what = format!("室 {} を {} 移動", gname(cx.doc(), room), mm(dx.hypot(dy)));
        let e = Edit::Walls(ws.into_iter().map(|w| (w, [dx, dy])).collect());
        self.run_edit(cx, e, what, Some(room))
    }

    /// 室の境界の辺 `edge`(頂点 edge → edge+1)を外向きに `d`(m)動かす(壁の位置の変更。面積が変わる)
    pub(crate) fn room_edge(&self, cx: &mut Exec) -> R {
        let ids = self.pick(cx, Kind::Room, "id", "name");
        let Some(room) = ids.first().copied() else {
            return fail("室を選んでください");
        };
        let (r, _) = Self::room_walls(cx.doc(), room)?;
        let n = r.boundary.len();
        let i = num(cx, "edge").unwrap_or(0.0) as usize;
        if i >= n {
            return fail(format!("辺は 0〜{} です", n - 1));
        }
        let (a, b) = (r.boundary[i], r.boundary[(i + 1) % n]);
        let l = (b[0] - a[0]).hypot(b[1] - a[1]).max(1e-9);
        let d = num(cx, "d").unwrap_or(0.0);
        // 境界は反時計回りなので、進行方向の右が外
        let (nx, ny) = ((b[1] - a[1]) / l * d, -(b[0] - a[0]) / l * d);
        let lv = cx.doc().get::<Level>(room).map(|l| l.0);
        let ws = edge_walls(&walls_on(cx.doc(), lv), a, b);
        if ws.is_empty() {
            return fail("その辺の壁がありません");
        }
        let what = format!("室 {} の辺 {i} を {} 動かす", gname(cx.doc(), room), mm(d));
        let e = Edit::Walls(ws.into_iter().map(|w| (w, [nx, ny])).collect());
        self.run_edit(cx, e, what, Some(room))
    }
}

fn union(p: &GridPins) -> Vec<ElementId> {
    let mut v = p.start.clone();
    for g in &p.end {
        if !v.contains(g) {
            v.push(*g);
        }
    }
    v
}

/// 辺 a-b が基準線の上に載っている壁
fn edge_walls(ws: &[(ElementId, WallDef)], a: P, b: P) -> Vec<ElementId> {
    let on = |w: &WallDef, p: P| {
        let g = GridLine {
            start: w.start,
            end: w.end,
        };
        let t = (p[0] - w.start[0]) * (w.end[0] - w.start[0]) + (p[1] - w.start[1]) * (w.end[1] - w.start[1]);
        grid::dist(&g, p) < 1e-6 && t > -1e-6 && t < w.length().powi(2) + 1e-6
    };
    ws.iter()
        .filter(|(_, w)| on(w, a) && on(w, b))
        .map(|(i, _)| *i)
        .collect()
}
