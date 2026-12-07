//! 引数フォームのモデル(egui 非依存)。文字列表現はコマンド側のパースに合わせ、コマンドの実装は変えない。

use daidalos_command::{Arg, ArgType, Column, Item};
use serde_json::{Map, Value, json};

/// 部品フォームの 1 部品(`op` の種類と、その欄の値)
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub op: String,
    pub cells: Vec<String>,
}

/// 1 引数の入力値
#[derive(Clone, Debug, PartialEq)]
pub enum Val {
    Text(String),
    Flag(bool),
    /// `format = "table"`: 行 × 列(文字列)
    Table(Vec<Vec<String>>),
    /// `format = "parts"`: 部品の配列
    Parts(Vec<Part>),
}

pub struct Form {
    pub args: Vec<Arg>,
    pub vals: Vec<Val>,
}

fn label(a: &Arg) -> &str {
    if a.title.is_empty() { &a.name } else { &a.title }
}

pub fn is_table(a: &Arg) -> bool {
    a.format.as_deref() == Some("table") && !a.columns.is_empty() && a.ty == ArgType::String
}

pub fn is_parts(a: &Arg) -> bool {
    a.format.as_deref() == Some("parts") && !a.item.is_empty() && a.ty == ArgType::Json
}

fn show(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        v => v.to_string(),
    }
}

fn num_list(v: &Value) -> Option<String> {
    let a = v.as_array()?;
    let mut out = Vec::new();
    for x in a {
        match x {
            Value::Array(_) => out.push(num_list(x)?),
            _ => out.push(x.as_f64().map(|_| x.to_string())?),
        }
    }
    Some(out.join(if a.first().is_some_and(|x| x.is_array()) {
        " "
    } else {
        ","
    }))
}

/// 欄の文字列を JSON の値にする。`xy`・`xyz` などの書式は `x,y,z` と空白区切りの点列も受ける
pub fn cell_json(c: &Column, t: &str) -> Result<Value, String> {
    let t = t.trim();
    let name = if c.title.is_empty() { &c.name } else { &c.title };
    match c.ty {
        ArgType::String => Ok(json!(t)),
        ArgType::Number => t
            .parse::<f64>()
            .map(|x| json!(x))
            .map_err(|_| format!("{name} は数値にしてください")),
        ArgType::Integer => t
            .parse::<i64>()
            .map(|x| json!(x))
            .map_err(|_| format!("{name} は整数にしてください")),
        ArgType::Boolean => Ok(json!(matches!(t, "true" | "1" | "はい" | "○"))),
        ArgType::Json => json_text(c.format.as_deref(), t).map_err(|e| format!("{name}: {e}")),
    }
}

fn json_text(format: Option<&str>, t: &str) -> Result<Value, String> {
    if t.starts_with(['[', '{', '"']) || !matches!(format, Some("xy" | "xyz" | "xy-list" | "xyz-list")) {
        return serde_json::from_str(t).map_err(|e| format!("JSON にしてください({e})"));
    }
    let n = |s: &str| s.trim().parse::<f64>().map_err(|_| format!("数値にしてください: {s}"));
    let row = |s: &str| -> Result<Vec<f64>, String> { s.split(',').map(n).collect() };
    match format {
        Some("xy" | "xyz") => Ok(json!(row(t)?)),
        _ => Ok(json!(t.split_whitespace().map(row).collect::<Result<Vec<_>, _>>()?)),
    }
}

/// JSON の値を欄の文字列にする(`cell_json` の逆)
pub fn cell_text(c: &Column, v: &Value) -> String {
    match c.ty {
        ArgType::Json => match c.format.as_deref() {
            Some("xy" | "xyz" | "xy-list" | "xyz-list") => num_list(v).unwrap_or_else(|| v.to_string()),
            _ => v.to_string(),
        },
        _ => show(v),
    }
}

fn new_cells(item: &Item) -> Vec<String> {
    item.fields
        .iter()
        .map(|f| f.default.as_ref().map_or(String::new(), show))
        .collect()
}

impl Form {
    pub fn new(args: &[Arg]) -> Self {
        let vals = args
            .iter()
            .map(|a| {
                if a.ty == ArgType::Boolean {
                    Val::Flag(a.default == Some(json!(true)))
                } else if is_table(a) {
                    Val::Table(Vec::new())
                } else if is_parts(a) {
                    Val::Parts(Vec::new())
                } else {
                    Val::Text(a.default.as_ref().map_or(String::new(), show))
                }
            })
            .collect();
        Self {
            args: args.to_vec(),
            vals,
        }
    }

    pub fn index(&self, name: &str) -> Option<usize> {
        self.args.iter().position(|a| a.name == name)
    }

    #[cfg(test)]
    pub fn text_mut(&mut self, name: &str) -> Option<&mut String> {
        let i = self.index(name)?;
        match &mut self.vals[i] {
            Val::Text(s) => Some(s),
            _ => None,
        }
    }

    pub fn row_sep(a: &Arg) -> &str {
        a.sep.as_deref().unwrap_or(" ")
    }

    pub fn col_sep(a: &Arg) -> &str {
        a.col_sep.as_deref().unwrap_or(",")
    }

    /// 表の文字列(`20,60 170,200,100,40` など)を行 × 列に分ける
    pub fn parse_table(a: &Arg, s: &str) -> Vec<Vec<String>> {
        let (rs, cs) = (Self::row_sep(a), Self::col_sep(a));
        let rows: Vec<&str> = if rs.trim().is_empty() {
            s.split_whitespace().collect()
        } else {
            s.split(rs).map(str::trim).filter(|r| !r.is_empty()).collect()
        };
        rows.into_iter()
            .map(|r| r.split(cs).map(|c| c.trim().to_string()).collect())
            .collect()
    }

    /// 行 × 列を文字列に組み立てる(行末の空の欄は省く)
    pub fn join_table(a: &Arg, rows: &[Vec<String>]) -> String {
        let cs = Self::col_sep(a);
        rows.iter()
            .filter(|r| r.iter().any(|c| !c.trim().is_empty()))
            .map(|r| {
                let n = r.iter().rposition(|c| !c.trim().is_empty()).map_or(0, |i| i + 1);
                r[..n].iter().map(|c| c.trim()).collect::<Vec<_>>().join(cs)
            })
            .collect::<Vec<_>>()
            .join(if Self::row_sep(a).is_empty() {
                " "
            } else {
                Self::row_sep(a)
            })
    }

    /// 既存の引数(例: examples の `cmd` 行や前回の値)を欄に流し込む
    pub fn set_json(&mut self, name: &str, v: &Value) -> Result<(), String> {
        let i = self
            .index(name)
            .ok_or_else(|| format!("{name} という引数はありません"))?;
        let a = self.args[i].clone();
        self.vals[i] = match a.ty {
            ArgType::Boolean => Val::Flag(v.as_bool().ok_or_else(|| format!("{name} は真偽値で"))?),
            _ if is_table(&a) => Val::Table(Self::parse_table(
                &a,
                v.as_str().ok_or_else(|| format!("{name} は文字列で"))?,
            )),
            _ if is_parts(&a) => {
                let list = v.as_array().ok_or_else(|| format!("{name} は配列で"))?;
                let mut parts = Vec::new();
                for o in list {
                    let op = o.get("op").and_then(|x| x.as_str()).ok_or("op がありません")?;
                    let item = a
                        .item
                        .iter()
                        .find(|it| it.op == op)
                        .ok_or_else(|| format!("部品 {op} の定義がありません"))?;
                    if let Some(k) = o.as_object().and_then(|m| {
                        m.keys()
                            .find(|k| *k != "op" && !item.fields.iter().any(|f| &f.name == *k))
                    }) {
                        return Err(format!("{op} の欄 {k} の定義がありません"));
                    }
                    let cells = item
                        .fields
                        .iter()
                        .map(|f| o.get(&f.name).map_or(String::new(), |x| cell_text(f, x)))
                        .collect();
                    parts.push(Part { op: op.into(), cells });
                }
                Val::Parts(parts)
            }
            ArgType::Json => Val::Text(cell_text(
                &Column {
                    ty: ArgType::Json,
                    format: a.format.clone(),
                    ..Default::default()
                },
                v,
            )),
            _ => Val::Text(show(v)),
        };
        Ok(())
    }

    pub fn set_all(&mut self, args: &Value) -> Result<(), String> {
        for (k, v) in args.as_object().into_iter().flatten() {
            self.set_json(k, v)?;
        }
        Ok(())
    }

    pub fn new_part(item: &Item) -> Part {
        Part {
            op: item.op.clone(),
            cells: new_cells(item),
        }
    }

    pub fn collect(&self) -> Result<Value, String> {
        let mut m = Map::new();
        for (a, v) in self.args.iter().zip(&self.vals) {
            let name = label(a);
            let val = match v {
                Val::Flag(b) => json!(b),
                Val::Table(rows) => {
                    let s = Self::join_table(a, rows);
                    if s.is_empty() {
                        if a.required {
                            return Err(format!("{name} を入力してください"));
                        }
                        continue;
                    }
                    json!(s)
                }
                Val::Parts(parts) => {
                    if parts.is_empty() {
                        if a.required {
                            return Err(format!("{name} に部品を 1 つ以上入れてください"));
                        }
                        continue;
                    }
                    let mut out = Vec::new();
                    for (n, p) in parts.iter().enumerate() {
                        let item = a.item.iter().find(|i| i.op == p.op).ok_or("部品の種類が不明です")?;
                        let mut o = Map::new();
                        o.insert("op".into(), json!(p.op));
                        for (f, c) in item.fields.iter().zip(&p.cells) {
                            if c.trim().is_empty() {
                                if f.required {
                                    return Err(format!(
                                        "{name} の {} 番目({})の {} を入力してください",
                                        n + 1,
                                        p.op,
                                        f.title
                                    ));
                                }
                                continue;
                            }
                            o.insert(
                                f.name.clone(),
                                cell_json(f, c).map_err(|e| format!("{} 番目({}): {e}", n + 1, p.op))?,
                            );
                        }
                        out.push(Value::Object(o));
                    }
                    Value::Array(out)
                }
                Val::Text(t) => {
                    let t = t.trim();
                    if t.is_empty() {
                        if a.required {
                            return Err(format!("{name} を入力してください"));
                        }
                        continue;
                    }
                    let col = Column {
                        name: a.name.clone(),
                        ty: a.ty,
                        title: a.title.clone(),
                        format: a.format.clone(),
                        ..Default::default()
                    };
                    let v = cell_json(&col, t)?;
                    if let Some(x) = v.as_f64()
                        && a.ty != ArgType::Json
                        && (a.minimum.is_some_and(|m| x < m) || a.maximum.is_some_and(|m| x > m))
                    {
                        return Err(format!("{name} = {x} は範囲外です"));
                    }
                    if !a.choices.is_empty() && !a.choices.iter().any(|c| v.as_str() == Some(c)) {
                        return Err(format!("{name} は {} のどれかにしてください", a.choices.join(" / ")));
                    }
                    v
                }
            };
            m.insert(a.name.clone(), val);
        }
        Ok(Value::Object(m))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arg(v: Value) -> Arg {
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn table_roundtrips_the_string_form() {
        let a = arg(json!({"name":"ips","type":"string","format":"table","required":true,
            "columns":[{"name":"x"},{"name":"y"},{"name":"r"},{"name":"ls"}]}));
        let mut f = Form::new(&[a]);
        assert!(f.collect().is_err());
        let s = "20,60 170,200,100,40 330,110,100,40 440,170";
        f.set_json("ips", &json!(s)).unwrap();
        let Val::Table(rows) = &f.vals[0] else { panic!() };
        assert_eq!(rows.len(), 4);
        assert_eq!(f.collect().unwrap(), json!({ "ips": s }));
    }

    #[test]
    fn parts_roundtrip_and_validate() {
        let a = arg(
            json!({"name":"ops","type":"json","format":"parts","required":true,"item":[
            {"op":"grid","fields":[{"name":"name","type":"string","title":"名前","required":true},
                {"name":"a","type":"json","format":"xy"},{"name":"b","type":"json","format":"xy"}]}]}),
        );
        let mut f = Form::new(std::slice::from_ref(&a));
        let v = json!([{"op":"grid","name":"X1","a":[0.0,-2.0],"b":[0.0,14.0]}]);
        f.set_json("ops", &v).unwrap();
        assert_eq!(f.collect().unwrap(), json!({ "ops": v }));
        // 必須の欄が空ならエラー
        let mut g = Form::new(&[a]);
        g.vals[0] = Val::Parts(vec![Form::new_part(&g.args[0].item[0])]);
        assert!(g.collect().unwrap_err().contains("名前"));
    }

    #[test]
    fn typed_values_and_ranges() {
        let mut a = arg(json!({"name":"n","type":"number","minimum":1.0}));
        a.default = Some(json!(2.0));
        let b = arg(json!({"name":"k","type":"string","enum":["a","b"]}));
        let mut f = Form::new(&[a, b]);
        assert_eq!(f.collect().unwrap(), json!({"n": 2.0}));
        *f.text_mut("n").unwrap() = "0".into();
        assert!(f.collect().unwrap_err().contains("範囲外"));
        *f.text_mut("n").unwrap() = "3".into();
        *f.text_mut("k").unwrap() = "z".into();
        assert!(f.collect().is_err());
    }
}
