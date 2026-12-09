//! 修正ツール(移動・複写・回転・鏡像・配列・オフセット・位置合わせ・トリム)。選択またはクリックで対象を決め、
//! 平面図のクリック(スナップあり)で基点・方向を取って、既存のコマンドに引数として渡す。

use serde_json::{Value, json};

use crate::{App, Tool, ToolKind};

/// 修正ツールのコマンド ID と名前
pub const TOOLS: [(&str, &str); 8] = [
    ("core.move", "移動"),
    ("core.copy", "複写"),
    ("core.rotate", "回転"),
    ("core.mirror", "鏡像"),
    ("core.array", "配列"),
    ("arch.offset", "オフセット"),
    ("arch.align", "位置合わせ"),
    ("arch.trim", "トリム/延長"),
];

pub fn label(id: &str) -> &'static str {
    TOOLS.iter().find(|t| t.0 == id).map_or("修正", |t| t.1)
}

/// 引数が足りないときだけツールにする(`dx` などを渡せば従来どおり即実行)
fn wants_tool(id: &str, has: &dyn Fn(&str) -> bool) -> bool {
    match id {
        "core.move" | "core.copy" | "core.array" => !(has("dx") || has("dy") || has("dz")),
        "core.rotate" => !has("cx"),
        "core.mirror" => !(has("at") || has("x0")),
        "arch.offset" => !has("target"),
        "arch.align" => !has("target"),
        "arch.trim" => !has("a"),
        _ => false,
    }
}

fn hint(id: &str, phase: usize) -> String {
    let h = match (id, phase) {
        ("core.move", 0) | ("core.copy", 0) | ("core.array", 0) => "基点をクリック",
        ("core.move", _) => "移動先をクリック(数値で距離も入れられる)",
        ("core.copy", _) => "複写先をクリック(連続して置ける)",
        ("core.array", _) => "間隔の点をクリック(個数はオプションバー)",
        ("core.rotate", 0) => "回転の中心をクリック",
        ("core.rotate", 1) => "基準の向きをクリック",
        ("core.rotate", _) => "回す先をクリック",
        ("core.mirror", 0) => "鏡の線の 1 点目をクリック",
        ("core.mirror", _) => "鏡の線の 2 点目をクリック",
        ("arch.offset", 0) => "オフセットする壁をクリック",
        ("arch.offset", _) => "ずらす側をクリック(距離はオプションバー)",
        ("arch.align", 0) => "基準の壁をクリック",
        ("arch.align", _) => "合わせる壁をクリック",
        ("arch.trim", 0) => "残す側で 1 枚目の壁をクリック",
        _ => "残す側で 2 枚目の壁をクリック",
    };
    format!("{}: {h}(Esc・右クリックで終了)", label(id))
}

impl App {
    /// 修正ツールを始める。始めたら真(選択が要るツールで選択がなければ理由を出して偽)
    pub(crate) fn modify_start(&mut self, id: &str, args: &Value) -> bool {
        if !TOOLS.iter().any(|t| t.0 == id) || !wants_tool(id, &|k| args.get(k).is_some()) {
            return false;
        }
        let needs_sel = matches!(
            id,
            "core.move" | "core.copy" | "core.rotate" | "core.mirror" | "core.array"
        );
        if needs_sel && self.view.selection.is_empty() {
            self.status = format!("{}: 先に要素を選択してください", label(id));
            return true;
        }
        self.tool = Some(Tool::new(ToolKind::Modify(id.into())));
        self.status = hint(id, 0);
        true
    }

    /// 点 `w` の近くの壁(名前と基準線)
    fn wall_at(&self, w: [f64; 2]) -> Option<(String, daidalos_arch::WallDef)> {
        daidalos_arch::walls(&self.doc)
            .into_iter()
            .filter_map(|(id, d)| {
                let l = d.length();
                let (ux, uy) = ((d.end[0] - d.start[0]) / l, (d.end[1] - d.start[1]) / l);
                let s = (w[0] - d.start[0]) * ux + (w[1] - d.start[1]) * uy;
                let dist = ((w[0] - d.start[0]) * -uy + (w[1] - d.start[1]) * ux).abs();
                (dist <= d.thickness / 2.0 + 0.3 && (-0.3..=l + 0.3).contains(&s)).then_some((dist, id, d))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .and_then(|(_, id, d)| Some((self.doc.get::<daidalos_core::components::Name>(id)?.0.clone(), d)))
    }

    /// クリック(スナップ済みの点 `s`、生の点 `w`)を受ける
    pub(crate) fn modify_click(&mut self, id: &str, w: [f64; 2]) {
        let Some(t) = self.tool.clone() else { return };
        let q = |v: f64| (v * 1000.0).round() / 1000.0;
        let opt_f = |k: &str, d: f64| self.tool_opts.get(k).and_then(Value::as_f64).unwrap_or(d);
        let opt_b = |k: &str, d: bool| self.tool_opts.get(k).and_then(Value::as_bool).unwrap_or(d);
        // 壁を拾うツール
        if matches!(id, "arch.offset" | "arch.align" | "arch.trim") {
            // オフセットの 2 回目は「ずらす側」のクリックなので、壁の上でなくてよい
            let second_side = id == "arch.offset" && !t.picks.is_empty();
            let found = self.wall_at(w);
            if found.is_none() && !second_side {
                self.status = format!("{}: 壁の上でクリックしてください", label(id));
                return;
            }
            let name = found.map(|f| f.0).unwrap_or_default();
            let tool = self.tool.as_mut().expect("ある");
            match id {
                "arch.offset" if tool.picks.is_empty() => tool.picks.push((name, w)),
                "arch.offset" => {
                    let (target, _) = tool.picks.remove(0);
                    let Some(d0) = self
                        .element(&target)
                        .and_then(|e| self.doc.get::<daidalos_arch::WallDef>(e))
                        .copied()
                    else {
                        return;
                    };
                    let side = (d0.end[0] - d0.start[0]) * (w[1] - d0.start[1])
                        - (d0.end[1] - d0.start[1]) * (w[0] - d0.start[0]);
                    let dist = opt_f("dist", 0.5).abs() * if side >= 0.0 { 1.0 } else { -1.0 };
                    self.command_args(
                        "arch.offset",
                        json!({"target": target, "dist": dist, "copy": opt_b("copy", true)}),
                    );
                }
                "arch.align" if tool.picks.is_empty() => tool.picks.push((name, w)),
                "arch.align" => {
                    let r = tool.picks[0].0.clone();
                    self.command_args("arch.align", json!({"ref": r, "target": name}));
                }
                _ if tool.picks.is_empty() => tool.picks.push((name, w)),
                _ => {
                    let (a, ca) = tool.picks.remove(0);
                    self.command_args(
                        "arch.trim",
                        json!({"a": a, "b": name, "ax": ca[0], "ay": ca[1], "bx": w[0], "by": w[1]}),
                    );
                }
            }
            let phase = self.tool.as_ref().map_or(0, |t| t.picks.len());
            if self.last_error.is_none() {
                self.status = format!("{} ({})", hint(id, phase), self.status);
            }
            return;
        }
        // 点を取るツール
        let s = self.snap_at(w, t.pts.last().copied());
        let p = [q(s.point[0]), q(s.point[1])];
        let tool = self.tool.as_mut().expect("ある");
        tool.pts.push(p);
        tool.from = Some(p);
        let pts = tool.pts.clone();
        let sel = self.view.selection.clone();
        let done = match (id, pts.len()) {
            ("core.move" | "core.copy", 2) => {
                let (dx, dy) = (q(p[0] - pts[0][0]), q(p[1] - pts[0][1]));
                self.command_args(id, json!({"dx": dx, "dy": dy}));
                if id == "core.copy" {
                    // 連続して複写: 元を選び直し、基点はそのまま
                    self.view.selection = sel;
                    self.note_selection();
                    let t = self.tool.as_mut().expect("ある");
                    t.pts.truncate(1);
                    t.from = Some(pts[0]);
                    false
                } else {
                    true
                }
            }
            ("core.array", 2) => {
                let n = opt_f("nx", 2.0).max(1.0) as i64;
                self.command_args(
                    id,
                    json!({"nx": n, "dx": q(p[0] - pts[0][0]), "dy": q(p[1] - pts[0][1])}),
                );
                true
            }
            ("core.rotate", 3) => {
                let ang = |a: [f64; 2]| (a[1] - pts[0][1]).atan2(a[0] - pts[0][0]);
                let deg = q((ang(pts[2]) - ang(pts[1])).to_degrees());
                self.command_args(
                    id,
                    json!({"angle": deg, "cx": pts[0][0], "cy": pts[0][1], "copy": opt_b("copy", false)}),
                );
                true
            }
            ("core.mirror", 2) => {
                self.command_args(
                    id,
                    json!({"x0": pts[0][0], "y0": pts[0][1], "x1": p[0], "y1": p[1], "copy": opt_b("copy", true)}),
                );
                true
            }
            _ => false,
        };
        if done {
            self.tool = None;
        } else if let Some(t) = &self.tool {
            self.status = hint(id, t.pts.len());
        }
    }
}
