//! 一時寸法(Revit の temporary dimension)。選択した要素の周りに出し、値をクリックして数値で直す。
//!
//! 他のドメインは `TempDimProvider` を作って `App::add_dim_provider` で登録する。寸法は純粋なデータ
//! (線の両端・値・「その値を入れたときに実行するコマンドと引数」)なので、`plugin.toml` から宣言する形にも伸ばせる。

use daidalos_core::{Document, ElementId};

/// 1 本の一時寸法
#[derive(Clone, Debug, PartialEq)]
pub struct TempDim {
    /// 寸法線の両端(平面の座標。値の文字は中央に出る)
    pub a: [f64; 2],
    pub b: [f64; 2],
    /// 今の値(m)
    pub value: f64,
    /// 値を直したときに選択を対象に実行するコマンド
    pub command: String,
    /// 引数。文字列 `"$v"` は入力値を `scale * 入力 + bias` にして置き換える(`as_string` なら文字列で)
    pub args: serde_json::Value,
    pub scale: f64,
    pub bias: f64,
    pub as_string: bool,
}

impl TempDim {
    /// 入力値 `v` を入れたときのコマンドの引数
    pub fn apply(&self, v: f64) -> serde_json::Value {
        let x = self.scale * v + self.bias;
        let put = |s: &serde_json::Value| match s {
            serde_json::Value::String(t) if t == "$v" => {
                if self.as_string {
                    serde_json::json!(x.to_string())
                } else {
                    serde_json::json!(x)
                }
            }
            o => o.clone(),
        };
        match &self.args {
            serde_json::Value::Object(m) => {
                serde_json::Value::Object(m.iter().map(|(k, v)| (k.clone(), put(v))).collect())
            }
            o => put(o),
        }
    }
}

/// 選択した要素の一時寸法を出すもの。ドメインごとに 1 つ作って登録する
pub trait TempDimProvider: Send + Sync {
    fn dims(&self, doc: &Document, selection: &[ElementId]) -> Vec<TempDim>;
}

fn edit_cmd(command: &str, args: serde_json::Value, a: [f64; 2], b: [f64; 2], value: f64) -> TempDim {
    TempDim {
        a,
        b,
        value,
        command: command.into(),
        args,
        scale: 1.0,
        bias: 0.0,
        as_string: true,
    }
}

/// 意匠: 壁の長さ、開口の両側(壁の端から縁まで)
pub struct ArchDims;

impl TempDimProvider for ArchDims {
    fn dims(&self, doc: &Document, sel: &[ElementId]) -> Vec<TempDim> {
        use daidalos_arch::{OpeningDef, WallDef};
        let [id] = sel[..] else { return Vec::new() };
        let edit = |args: serde_json::Value, a, b, value, scale, bias| TempDim {
            a,
            b,
            value,
            command: "arch.edit".into(),
            args,
            scale,
            bias,
            as_string: true,
        };
        if let Some(d) = doc.get::<daidalos_arch::DimDef>(id)
            && d.kind == "aligned"
            && d.hosts.len() == 2
        {
            // 永続寸法を選ぶと、その値を数値で直せる(壁の端点が動き、接続壁・ロックが追従)
            let p = d.points(doc);
            let l = d.measure(&p);
            return vec![edit_cmd(
                "arch.dimedit",
                serde_json::json!({"value": "$v"}),
                p[0],
                p[1],
                l,
            )];
        }
        let gname = |i: ElementId| doc.get::<daidalos_core::components::Name>(i).map(|n| n.0.clone());
        // 通り芯: 両隣との間隔(値を直すと選んだ通り芯が動く)。通り芯の寸法を選んだら、基準 a を固定して b が動く
        if doc.get::<daidalos_core::components::Kind>(id) == Some(&daidalos_core::components::Kind::Grid) {
            let Some(me) = gname(id) else { return Vec::new() };
            return daidalos_arch::grid::neighbors(doc, id)
                .into_iter()
                .filter_map(|(o, q, p, v)| {
                    let args = serde_json::json!({"fixed": gname(o)?, "moving": me, "value": "$v"});
                    Some(edit_cmd("arch.grid.dimedit", args, q, p, v))
                })
                .collect();
        }
        if let Some(g) = doc.get::<daidalos_arch::GridDim>(id) {
            let (Some((a, b, v)), Some(fa), Some(fb)) = (g.points(doc), gname(g.a), gname(g.b)) else {
                return Vec::new();
            };
            let args = serde_json::json!({"fixed": fa, "moving": fb, "value": "$v"});
            return vec![edit_cmd("arch.grid.dimedit", args, a, b, v)];
        }
        if let Some(w) = doc.get::<WallDef>(id) {
            let l = w.length();
            let (ux, uy) = ((w.end[0] - w.start[0]) / l, (w.end[1] - w.start[1]) / l);
            let k = w.thickness / 2.0 + 1.2;
            let at = |t: f64| [w.start[0] + ux * t - uy * k, w.start[1] + uy * t + ux * k];
            return vec![edit(serde_json::json!({"length": "$v"}), at(0.0), at(l), l, 1.0, 0.0)];
        }
        let Some(o) = doc.get::<OpeningDef>(id) else {
            return Vec::new();
        };
        let Some(w) = doc.get::<WallDef>(o.host) else {
            return Vec::new();
        };
        Self::opening_dims(w, o.offset, o.width)
            .into_iter()
            .enumerate()
            .map(|(i, (a, b, v))| {
                let (scale, bias) = if i == 0 {
                    (1.0, o.width / 2.0)
                } else {
                    (-1.0, w.length() - o.width / 2.0)
                };
                edit(serde_json::json!({"offset": "$v"}), a, b, v, scale, bias)
            })
            .collect()
    }
}

impl ArchDims {
    /// 壁の両端から開口 (`off` = 中心、`width`) の縁までの 2 本。線の両端と値
    pub fn opening_dims(wall: &daidalos_arch::WallDef, off: f64, width: f64) -> [([f64; 2], [f64; 2], f64); 2] {
        let l = wall.length();
        let (ux, uy) = ((wall.end[0] - wall.start[0]) / l, (wall.end[1] - wall.start[1]) / l);
        let k = wall.thickness / 2.0 + 0.6;
        let at = |t: f64| [wall.start[0] + ux * t - uy * k, wall.start[1] + uy * t + ux * k];
        let (a, b) = (off - width / 2.0, off + width / 2.0);
        [(at(0.0), at(a), a), (at(b), at(l), l - b)]
    }
}
