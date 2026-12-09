//! `plugin.toml` から宣言する作図ツール・スナップ対象・一時寸法(`[[contributes.tools]]`・`snaps`・`temp_dims`)。
//! 書式は docs/tools.md。コードを書かずに、他ドメインがこの基盤に載れる最小の形。

use daidalos_core::{Document, ElementId};
use serde_json::Value;

use crate::tempdim::TempDim;
use crate::{App, Tool, ToolKind};

/// 点をクリックしてコマンドに渡すツール
#[derive(Clone, Debug, PartialEq)]
pub struct ToolDecl {
    pub command: String,
    /// クリックする点の数
    pub points: usize,
    /// 点の x, y を入れる引数名(点 1 の x, y, 点 2 の x, y, ... の順)
    pub args: Vec<String>,
    /// 実行後、最後の点を次の最初の点にして続ける
    pub chain: bool,
}

fn s(t: &toml::Table, k: &str) -> Option<String> {
    t.get(k)?.as_str().map(String::from)
}

impl ToolDecl {
    pub fn parse(t: &toml::Table) -> Option<ToolDecl> {
        let args: Vec<String> = t
            .get("args")?
            .as_array()?
            .iter()
            .filter_map(|v| v.as_str().map(String::from))
            .collect();
        let points = t.get("points").and_then(|p| p.as_integer()).unwrap_or(1).max(1) as usize;
        if args.len() < points * 2 {
            return None;
        }
        Some(ToolDecl {
            command: s(t, "command")?,
            points,
            args,
            chain: t.get("chain").and_then(|c| c.as_bool()).unwrap_or(false),
        })
    }
}

fn xy(v: &Value, k: &str) -> Option<[f64; 2]> {
    let a = v.get(k)?.as_array()?;
    Some([a.first()?.as_f64()?, a.get(1)?.as_f64()?])
}

/// `snaps` の宣言から、全要素の線分を集める(`component` の `start`・`end` の欄)
pub fn snap_lines(doc: &Document, decls: &[toml::Table]) -> Vec<([f64; 2], [f64; 2])> {
    let mut out = Vec::new();
    for d in decls {
        let (Some(c), Some(a), Some(b)) = (s(d, "component"), s(d, "start"), s(d, "end")) else {
            continue;
        };
        // ponytail: 全要素を走査する。数万要素で遅ければ component 索引を使う
        for id in doc.elements() {
            if let Ok(Some(v)) = doc.get_value(id, &c)
                && let (Some(p), Some(q)) = (xy(&v, &a), xy(&v, &b))
                && (p[0] - q[0]).hypot(p[1] - q[1]) > 1e-9
            {
                out.push((p, q));
            }
        }
    }
    out
}

/// `temp_dims` の宣言から、選択した 1 要素の一時寸法を作る(`from` → `to` の距離。値を直すと `command` に `arg` を渡す)
pub fn decl_dims(doc: &Document, sel: &[ElementId], decls: &[toml::Table]) -> Vec<TempDim> {
    let [id] = sel[..] else { return Vec::new() };
    let mut out = Vec::new();
    for d in decls {
        let (Some(c), Some(f), Some(t), Some(cmd), Some(arg)) = (
            s(d, "component"),
            s(d, "from"),
            s(d, "to"),
            s(d, "command"),
            s(d, "arg"),
        ) else {
            continue;
        };
        let Ok(Some(v)) = doc.get_value(id, &c) else { continue };
        let (Some(a), Some(b)) = (xy(&v, &f), xy(&v, &t)) else {
            continue;
        };
        let l = (b[0] - a[0]).hypot(b[1] - a[1]);
        if l < 1e-9 {
            continue;
        }
        let (nx, ny) = (-(b[1] - a[1]) / l * 0.8, (b[0] - a[0]) / l * 0.8);
        out.push(TempDim {
            a: [a[0] + nx, a[1] + ny],
            b: [b[0] + nx, b[1] + ny],
            value: l,
            command: cmd,
            args: serde_json::json!({ arg: "$v" }),
            scale: 1.0,
            bias: 0.0,
            as_string: false,
        });
    }
    out
}

impl App {
    /// 宣言(`kind` = "tools" / "snaps" / "temp_dims")。ホストのプラグイン + `extra_decls`(組み込み・テスト用)
    pub fn decls(&self, kind: &str) -> Vec<toml::Table> {
        let h = self.host();
        let v = match kind {
            "tools" => h.tool_decls(),
            "snaps" => h.snap_decls(),
            _ => h.dim_decls(),
        };
        v.into_iter()
            .cloned()
            .chain(self.extra_decls.iter().filter(|e| e.0 == kind).map(|e| e.1.clone()))
            .collect()
    }

    /// 宣言したツールを、引数が足りないコマンドの呼び出しで始める。始めたら真
    pub(crate) fn declared_tool_start(&mut self, id: &str, args: &Value) -> bool {
        let Some(d) = self
            .decls("tools")
            .iter()
            .filter_map(ToolDecl::parse)
            .find(|d| d.command == id)
        else {
            return false;
        };
        // `index`(キーフレームなど既存の点の編集)・`clear` はクリックを待たずに実行する
        if d.args.iter().any(|a| args.get(a).is_some()) || args.get("index").is_some() || args.get("clear").is_some() {
            return false;
        }
        self.tool = Some(Tool::new(ToolKind::Points(id.into())));
        self.status = format!("{}: 1 点目をクリック(Esc・右クリックで終了)", self.command_title(id));
        true
    }

    pub(crate) fn command_title(&self, id: &str) -> String {
        self.host()
            .registry()
            .get(id)
            .map_or_else(|| id.to_string(), |c| c.title.clone())
    }

    /// `Points` ツールのクリック(スナップ済みの点を渡す)
    pub(crate) fn points_click(&mut self, id: &str, p: [f64; 2]) {
        let Some(d) = self
            .decls("tools")
            .iter()
            .filter_map(ToolDecl::parse)
            .find(|d| d.command == id)
        else {
            return;
        };
        let q = |v: f64| (v * 1000.0).round() / 1000.0;
        let p = [q(p[0]), q(p[1])];
        let Some(t) = self.tool.as_mut() else { return };
        t.pts.push(p);
        t.from = Some(p);
        if t.pts.len() < d.points {
            let n = t.pts.len() + 1;
            self.status = format!("{}: {n} 点目をクリック", self.command_title(id));
            return;
        }
        let pts = std::mem::take(&mut t.pts);
        let mut args = self.tool_opts.clone();
        for (i, pt) in pts.iter().enumerate() {
            args.insert(d.args[i * 2].clone(), serde_json::json!(pt[0]));
            args.insert(d.args[i * 2 + 1].clone(), serde_json::json!(pt[1]));
        }
        self.command_args(id, Value::Object(args));
        if let Some(t) = self.tool.as_mut() {
            // 1 点のツールは連続しても前の点を引き継がない(引き継ぐと次のクリックで点が 2 つになる)
            if d.chain && d.points > 1 {
                t.pts = vec![p];
                t.from = Some(p);
            } else {
                t.from = None;
            }
        }
    }
}
