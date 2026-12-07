//! 引数スキーマ(JSON Schema の部分集合)。同じ定義から UI のダイアログ([`Arg`] の一覧)・
//! Python の関数シグネチャ・MCP のツール定義(JSON Schema)を作る。

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ArgType {
    String,
    Number,
    Integer,
    Boolean,
    /// 配列・オブジェクトなど JSON の値そのもの(Python では `Any`)
    Json,
}

impl ArgType {
    fn json(self) -> &'static str {
        match self {
            ArgType::String => "string",
            ArgType::Number => "number",
            ArgType::Integer => "integer",
            ArgType::Boolean => "boolean",
            ArgType::Json => "json",
        }
    }

    fn python(self) -> &'static str {
        match self {
            ArgType::String => "str",
            ArgType::Number => "float",
            ArgType::Integer => "int",
            ArgType::Boolean => "bool",
            ArgType::Json => "Any",
        }
    }

    fn accepts(self, v: &Value) -> bool {
        match self {
            ArgType::String => v.is_string(),
            ArgType::Number => v.is_number(),
            ArgType::Integer => v.is_i64() || v.is_u64(),
            ArgType::Boolean => v.is_boolean(),
            ArgType::Json => true,
        }
    }
}

/// 引数 1 つ。UI ではダイアログの 1 フィールドになる
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Arg {
    pub name: String,
    #[serde(rename = "type")]
    pub ty: ArgType,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub required: bool,
    pub default: Option<Value>,
    pub minimum: Option<f64>,
    pub maximum: Option<f64>,
    /// 選べる値(文字列の列挙)
    #[serde(default, rename = "enum")]
    pub choices: Vec<String>,
    /// 表示のヒント。`path-open`(開くファイル)・`path-save`(保存先)
    #[serde(default)]
    pub format: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ArgSchema(pub Vec<Arg>);

impl ArgSchema {
    /// MCP のツール定義などに使う JSON Schema
    pub fn json_schema(&self) -> Value {
        let mut props = Map::new();
        for a in &self.0 {
            let mut p = Map::new();
            if a.ty != ArgType::Json {
                p.insert("type".into(), json!(a.ty.json()));
            }
            if !a.title.is_empty() {
                p.insert("title".into(), json!(a.title));
            }
            if !a.description.is_empty() {
                p.insert("description".into(), json!(a.description));
            }
            if let Some(d) = &a.default {
                p.insert("default".into(), d.clone());
            }
            if let Some(m) = a.minimum {
                p.insert("minimum".into(), json!(m));
            }
            if let Some(m) = a.maximum {
                p.insert("maximum".into(), json!(m));
            }
            if !a.choices.is_empty() {
                p.insert("enum".into(), json!(a.choices));
            }
            if let Some(f) = &a.format {
                p.insert("format".into(), json!(f));
            }
            props.insert(a.name.clone(), Value::Object(p));
        }
        let required: Vec<_> = self.0.iter().filter(|a| a.required).map(|a| &a.name).collect();
        json!({ "type": "object", "properties": props, "required": required, "additionalProperties": false })
    }

    /// Python の関数シグネチャ(必須の引数を先に並べる)
    pub fn python_signature(&self, func: &str) -> String {
        let (req, opt): (Vec<&Arg>, Vec<&Arg>) = self.0.iter().partition(|a| a.required && a.default.is_none());
        let mut ps: Vec<String> = req.iter().map(|a| format!("{}: {}", a.name, a.ty.python())).collect();
        ps.extend(opt.iter().map(|a| match &a.default {
            Some(d) => format!("{}: {} = {}", a.name, a.ty.python(), py_literal(d)),
            None => format!("{}: {} | None = None", a.name, a.ty.python()),
        }));
        format!("def {func}({}) -> None: ...", ps.join(", "))
    }

    /// 検査して既定値を埋めた引数を返す。`null` は引数なしとみなす
    pub fn validate(&self, args: &Value) -> Result<Value, String> {
        let mut obj = match args {
            Value::Null => Map::new(),
            Value::Object(m) => m.clone(),
            _ => return Err("引数はオブジェクトで渡してください".into()),
        };
        if let Some(k) = obj.keys().find(|k| !self.0.iter().any(|a| &a.name == *k)) {
            return Err(format!("{k} という引数はありません"));
        }
        for a in &self.0 {
            let Some(v) = obj.get(&a.name) else {
                if let Some(d) = &a.default {
                    obj.insert(a.name.clone(), d.clone());
                } else if a.required {
                    return Err(format!("{} は必須です", a.name));
                }
                continue;
            };
            if !a.ty.accepts(v) {
                return Err(format!("{} は {} で渡してください", a.name, a.ty.json()));
            }
            if let Some(x) = v.as_f64()
                && (a.minimum.is_some_and(|m| x < m) || a.maximum.is_some_and(|m| x > m))
            {
                return Err(format!("{} = {x} が範囲外です", a.name));
            }
            if !a.choices.is_empty() && !a.choices.iter().any(|c| v.as_str() == Some(c)) {
                return Err(format!("{} は {} のどれかです", a.name, a.choices.join(" / ")));
            }
        }
        Ok(Value::Object(obj))
    }
}

fn py_literal(v: &Value) -> String {
    match v {
        Value::Bool(true) => "True".into(),
        Value::Bool(false) => "False".into(),
        Value::Null => "None".into(),
        v => v.to_string(),
    }
}
