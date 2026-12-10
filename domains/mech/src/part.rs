//! 部品(`.dpt`)のデータ: パラメータとフィーチャツリー。値は mm。

use daidalos_core::bevy_ecs::component::Component;
use daidalos_core::{ComponentInfo, Document, bevy_ecs};
use serde::{Deserialize, Serialize};

use crate::expr::{Params, eval};
use crate::sketch::{Con, Ent, Sketch};

pub const PLUGIN: &str = "dd.mech";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Param {
    pub name: String,
    pub value: f64,
    #[serde(default)]
    pub note: String,
}

/// フィーチャの中身。数値は式(`W/2`・`t`)で書け、パラメータを変えると再計算される
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Feature {
    Sketch(Sketch),
    /// スケッチを法線方向に押し出す。`cut` なら差し引く。`reverse` は法線の逆向き
    Extrude {
        sketch: String,
        depth: String,
        cut: bool,
        reverse: bool,
        symmetric: bool,
    },
    /// スケッチ平面内の軸(`x`: y = at の線、`y`: x = at の線)まわりに回転
    Revolve {
        sketch: String,
        angle: String,
        axis: String,
        at: String,
    },
    /// リブ: 閉じたスケッチを板厚 `thickness` で対称に押し出して足す
    Rib {
        sketch: String,
        thickness: String,
    },
    /// 穴: 高さ `z`(空なら今の最上面)から下へ。`depth` が 0 なら貫通
    Hole {
        z: String,
        x: String,
        y: String,
        dia: String,
        depth: String,
    },
    /// `edges`: all・z・x・y・top・bottom・top_circles(最上面の円・円弧の辺)
    Fillet {
        edges: String,
        radius: String,
    },
    Chamfer {
        edges: String,
        distance: String,
    },
    /// `open`: top・bottom・none(開口する面)
    Shell {
        thickness: String,
        open: String,
    },
    /// 穴・押し出し(XY 平面のスケッチ)を `nx` × `ny` 個に並べる
    Pattern {
        source: String,
        nx: u32,
        ny: u32,
        dx: String,
        dy: String,
    },
    /// 穴・押し出しを面 `about`(YZ: x = at、XZ: y = at)で折り返す
    Mirror {
        source: String,
        about: String,
        at: String,
    },
}

impl Feature {
    pub fn label(&self) -> &'static str {
        match self {
            Feature::Sketch(_) => "スケッチ",
            Feature::Extrude { cut: true, .. } => "押し出しカット",
            Feature::Extrude { .. } => "押し出し",
            Feature::Revolve { .. } => "回転",
            Feature::Rib { .. } => "リブ",
            Feature::Hole { .. } => "穴",
            Feature::Fillet { .. } => "フィレット",
            Feature::Chamfer { .. } => "面取り",
            Feature::Shell { .. } => "シェル",
            Feature::Pattern { .. } => "パターン",
            Feature::Mirror { .. } => "ミラー",
        }
    }

    /// このフィーチャが評価する式(再計算の要否の判定に使う)
    pub fn exprs(&self) -> Vec<&str> {
        match self {
            Feature::Sketch(s) => vec![&s.offset],
            Feature::Extrude { depth, .. } => vec![depth],
            Feature::Revolve { angle, at, .. } => vec![angle, at],
            Feature::Rib { thickness, .. } => vec![thickness],
            Feature::Hole { z, x, y, dia, depth } => vec![z, x, y, dia, depth],
            Feature::Fillet { radius, .. } => vec![radius],
            Feature::Chamfer { distance, .. } => vec![distance],
            Feature::Shell { thickness, .. } => vec![thickness],
            Feature::Pattern { dx, dy, .. } => vec![dx, dy],
            Feature::Mirror { at, .. } => vec![at],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Feat {
    pub name: String,
    #[serde(default)]
    pub suppressed: bool,
    #[serde(flatten)]
    pub f: Feature,
}

/// 部品。要素 1 つにつき 1 部品(`.dpt` はこの JSON)
#[derive(Component, Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Part {
    pub name: String,
    #[serde(default)]
    pub material: String,
    pub params: Vec<Param>,
    pub features: Vec<Feat>,
    /// 「パーツの終わり」: この数のフィーチャまでを有効にする(None なら全部)
    #[serde(default)]
    pub rollback: Option<usize>,
}

pub fn register(doc: &mut Document) {
    doc.register::<Part>(ComponentInfo::new("Part", PLUGIN))
        .expect("Part は重複しない");
}

/// 形状の導出が読む component
pub const GEOM_INPUTS: [&str; 2] = ["Part", "Transform"];

impl Part {
    pub fn params_map(&self) -> Params {
        self.params.iter().map(|p| (p.name.clone(), p.value)).collect()
    }

    pub fn index(&self, name: &str) -> Option<usize> {
        self.features.iter().position(|f| f.name == name)
    }

    pub fn set_param(&mut self, name: &str, value: f64) {
        match self.params.iter_mut().find(|p| p.name == name) {
            Some(p) => p.value = value,
            None => self.params.push(Param {
                name: name.into(),
                value,
                note: String::new(),
            }),
        }
    }

    /// 同じ名前がなくなるような新しい名前(`押し出し1`・`押し出し2`…)
    pub fn fresh(&self, base: &str) -> String {
        (1..)
            .map(|n| format!("{base}{n}"))
            .find(|n| self.index(n).is_none())
            .expect("無限")
    }

    pub fn last_sketch(&self) -> Option<&str> {
        self.features
            .iter()
            .rev()
            .find(|f| matches!(f.f, Feature::Sketch(_)))
            .map(|f| f.name.as_str())
    }

    /// 有効なフィーチャの数(ロールバックを考える)
    pub fn active(&self) -> usize {
        self.rollback
            .map_or(self.features.len(), |r| r.min(self.features.len()))
    }

    pub fn to_dpt(&self) -> String {
        serde_json::to_string_pretty(self).expect("Part は JSON にできる")
    }

    pub fn from_dpt(s: &str) -> Result<Part, String> {
        serde_json::from_str(s).map_err(|e| format!(".dpt を読めません: {e}"))
    }
}

fn pt(p: &Params, x: &str, y: &str) -> [f64; 2] {
    [eval(x, p).unwrap_or(0.0), eval(y, p).unwrap_or(0.0)]
}

fn fix(s: &mut Sketch, p: &Params, x: String, y: String) -> usize {
    s.pts.push(pt(p, &x, &y));
    let i = s.pts.len() - 1;
    s.cons.push(Con::Fix(i, [x, y]));
    i
}

impl Sketch {
    pub fn new(plane: &str, offset: &str) -> Sketch {
        Sketch {
            plane: plane.into(),
            offset: offset.into(),
            ..Default::default()
        }
    }

    /// 矩形。左下の点を固定し、水平・垂直・幅・高さの拘束で組む
    pub fn add_rect(&mut self, p: &Params, x: &str, y: &str, w: &str, h: &str) {
        let n = self.pts.len();
        let (x0, y0) = (pt(p, x, y), [eval(w, p).unwrap_or(0.0), eval(h, p).unwrap_or(0.0)]);
        self.pts.extend([
            x0,
            [x0[0] + y0[0], x0[1]],
            [x0[0] + y0[0], x0[1] + y0[1]],
            [x0[0], x0[1] + y0[1]],
        ]);
        self.cons.push(Con::Fix(n, [x.into(), y.into()]));
        self.cons.extend([
            Con::Horizontal(n, n + 1),
            Con::Vertical(n + 1, n + 2),
            Con::Horizontal(n + 2, n + 3),
            Con::Vertical(n + 3, n),
            Con::Distance(n, n + 1, w.into()),
            Con::Distance(n + 1, n + 2, h.into()),
        ]);
        let e = self.ents.len();
        let _ = e;
        self.ents.extend([
            Ent::Line(n, n + 1),
            Ent::Line(n + 1, n + 2),
            Ent::Line(n + 2, n + 3),
            Ent::Line(n + 3, n),
        ]);
    }

    /// 角を R で丸めた矩形(点はすべて式で固定する)
    pub fn add_rrect(&mut self, p: &Params, x: &str, y: &str, w: &str, h: &str, r: &str) {
        let f = |s: &mut Sketch, ex: String, ey: String| fix(s, p, ex, ey);
        let (xr, xt) = (format!("({x})+({w})"), format!("({y})+({h})"));
        let a = f(self, format!("({x})+({r})"), y.to_string());
        let b = f(self, format!("{xr}-({r})"), y.to_string());
        let bc = f(self, format!("{xr}-({r})"), format!("({y})+({r})"));
        let c = f(self, xr.clone(), format!("({y})+({r})"));
        let d = f(self, xr.clone(), format!("{xt}-({r})"));
        let tc = f(self, format!("{xr}-({r})"), format!("{xt}-({r})"));
        let e = f(self, format!("{xr}-({r})"), xt.clone());
        let g = f(self, format!("({x})+({r})"), xt.clone());
        let lc = f(self, format!("({x})+({r})"), format!("{xt}-({r})"));
        let h2 = f(self, x.to_string(), format!("{xt}-({r})"));
        let i = f(self, x.to_string(), format!("({y})+({r})"));
        let ac = f(self, format!("({x})+({r})"), format!("({y})+({r})"));
        self.ents.extend([
            Ent::Line(a, b),
            Ent::Arc { c: bc, a: b, b: c },
            Ent::Line(c, d),
            Ent::Arc { c: tc, a: d, b: e },
            Ent::Line(e, g),
            Ent::Arc { c: lc, a: g, b: h2 },
            Ent::Line(h2, i),
            Ent::Arc { c: ac, a: i, b: a },
        ]);
    }

    /// 円(直径 `d`)。中心を固定し、直径の拘束で組む
    pub fn add_circle(&mut self, p: &Params, cx: &str, cy: &str, d: &str) {
        let n = self.pts.len();
        let c = pt(p, cx, cy);
        let r = eval(d, p).unwrap_or(0.0) / 2.0;
        self.pts.extend([c, [c[0] + r, c[1]]]);
        self.cons.extend([
            Con::Fix(n, [cx.into(), cy.into()]),
            Con::Radius(self.ents.len(), format!("({d})/2")),
            Con::Horizontal(n, n + 1),
        ]);
        self.ents.push(Ent::Circle { c: n, p: n + 1 });
    }

    /// 閉じた折れ線(点は式で固定)
    pub fn add_poly(&mut self, p: &Params, pts: &[(String, String)]) {
        let ids: Vec<usize> = pts.iter().map(|(x, y)| fix(self, p, x.clone(), y.clone())).collect();
        for i in 0..ids.len() {
            self.ents.push(Ent::Line(ids[i], ids[(i + 1) % ids.len()]));
        }
    }
}

/// 部品のひな形。`bracket`: 板に ポケット・島・穴 4 つ・角の丸みを持つブラケット(BRK-1024)、`blank`: 空
pub fn template(kind: &str) -> Option<Part> {
    let params = |v: &[(&str, f64, &str)]| {
        v.iter()
            .map(|(n, x, note)| Param {
                name: (*n).into(),
                value: *x,
                note: (*note).into(),
            })
            .collect::<Vec<_>>()
    };
    match kind {
        "blank" => Some(Part {
            name: "部品".into(),
            ..Default::default()
        }),
        "bracket" => {
            let pr = params(&[
                ("W", 80.0, "幅"),
                ("D", 50.0, "奥行"),
                ("T", 12.0, "板厚"),
                ("R", 6.0, "角の丸み"),
                ("HD", 6.5, "穴径"),
                ("PD", 6.0, "ポケット深さ"),
            ]);
            let p: Params = pr.iter().map(|p| (p.name.clone(), p.value)).collect();
            let feat = |name: &str, f: Feature| Feat {
                name: name.into(),
                suppressed: false,
                f,
            };
            let mut base = Sketch::new("XY", "0");
            base.add_rect(&p, "0", "0", "W", "D");
            let mut pocket = Sketch::new("XY", "T");
            pocket.add_rrect(&p, "18", "10", "W-36", "D-20", "5");
            let mut boss = Sketch::new("XY", "T-PD");
            boss.add_circle(&p, "W/2", "D/2", "8");
            Some(Part {
                name: "BRK-1024 ブラケット".into(),
                material: "A5052".into(),
                params: pr,
                rollback: None,
                features: vec![
                    feat("ベーススケッチ", Feature::Sketch(base)),
                    feat(
                        "ベース",
                        Feature::Extrude {
                            sketch: "ベーススケッチ".into(),
                            depth: "T".into(),
                            cut: false,
                            reverse: false,
                            symmetric: false,
                        },
                    ),
                    feat(
                        "角フィレット",
                        Feature::Fillet {
                            edges: "z".into(),
                            radius: "R".into(),
                        },
                    ),
                    feat("ポケットスケッチ", Feature::Sketch(pocket)),
                    feat(
                        "ポケット",
                        Feature::Extrude {
                            sketch: "ポケットスケッチ".into(),
                            depth: "PD".into(),
                            cut: true,
                            reverse: true,
                            symmetric: false,
                        },
                    ),
                    feat("ボススケッチ", Feature::Sketch(boss)),
                    feat(
                        "ボス",
                        Feature::Extrude {
                            sketch: "ボススケッチ".into(),
                            depth: "PD".into(),
                            cut: false,
                            reverse: false,
                            symmetric: false,
                        },
                    ),
                    feat(
                        "取付穴",
                        Feature::Hole {
                            z: String::new(),
                            x: "10".into(),
                            y: "10".into(),
                            dia: "HD".into(),
                            depth: "0".into(),
                        },
                    ),
                    feat(
                        "取付穴パターン",
                        Feature::Pattern {
                            source: "取付穴".into(),
                            nx: 2,
                            ny: 2,
                            dx: "W-20".into(),
                            dy: "D-20".into(),
                        },
                    ),
                ],
            })
        }
        _ => None,
    }
}

/// 部品のフィーチャ名(`sketch` なら Sketch だけ)
pub fn feature_names(doc: &Document, sketches_only: bool) -> Vec<String> {
    crate::cmd::part_of(doc)
        .map(|(_, p)| {
            p.features
                .iter()
                .filter(|f| !sketches_only || matches!(f.f, Feature::Sketch(_)))
                .map(|f| f.name.clone())
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dpt_は往復する() {
        let p = template("bracket").unwrap();
        let q = Part::from_dpt(&p.to_dpt()).unwrap();
        assert_eq!(p, q);
        assert_eq!(p.features.len(), 9);
    }
}
