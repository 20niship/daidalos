//! when 式: コマンドが使える条件。
//!
//! ```text
//! expr  = and ("||" and)*
//! and   = unary ("&&" unary)*
//! unary = "!" unary | "(" expr ")" | atom
//! atom  = path "(" [ident] ")"            selection.any() / selection.any(Beam)
//!       | path [("=="|"!="|"<"|"<="|">"|">=") value]
//! value = ident | "文字列" | 数 | true | false
//! ```
//!
//! 変数: `workspace`、`selection.count`、それ以外は [`Context::flags`](例: `undo.available`)。

use std::collections::BTreeMap;
use std::fmt;

use daidalos_core::Document;

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Bool(bool),
    Num(f64),
    Str(String),
}

impl From<bool> for Value {
    fn from(v: bool) -> Self {
        Value::Bool(v)
    }
}

impl From<f64> for Value {
    fn from(v: f64) -> Self {
        Value::Num(v)
    }
}

impl From<&str> for Value {
    fn from(v: &str) -> Self {
        Value::Str(v.into())
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Value::Bool(b) => write!(f, "{b}"),
            Value::Num(n) => write!(f, "{n}"),
            Value::Str(s) => write!(f, "{s}"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CmpOp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

impl CmpOp {
    fn as_str(self) -> &'static str {
        match self {
            CmpOp::Eq => "==",
            CmpOp::Ne => "!=",
            CmpOp::Lt => "<",
            CmpOp::Le => "<=",
            CmpOp::Gt => ">",
            CmpOp::Ge => ">=",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Expr {
    And(Box<Expr>, Box<Expr>),
    Or(Box<Expr>, Box<Expr>),
    Not(Box<Expr>),
    /// 真偽値の変数(`undo.available` など)。ないときは偽
    Flag(String),
    Cmp(String, CmpOp, Value),
    /// `selection.any()`(何か選択中)/ `selection.any(Beam)`(梁を選択中)
    Any(Option<String>),
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[error("when 式 {src:?} の {pos} 文字目: {msg}")]
pub struct WhenError {
    pub src: String,
    pub pos: usize,
    pub msg: String,
}

/// when 式を評価するときの状態
#[derive(Clone, Debug, Default)]
pub struct Context {
    pub workspace: String,
    /// 選択中の要素の数。キーは Kind の名前(`Beam` など)
    pub selection: BTreeMap<String, usize>,
    pub flags: BTreeMap<String, Value>,
}

impl Context {
    pub fn new(workspace: &str) -> Self {
        Self {
            workspace: workspace.into(),
            ..Self::default()
        }
    }

    pub fn select(mut self, kind: &str, n: usize) -> Self {
        *self.selection.entry(kind.into()).or_default() += n;
        self
    }

    pub fn flag(mut self, name: &str, v: impl Into<Value>) -> Self {
        self.flags.insert(name.into(), v.into());
        self
    }

    /// ドキュメントから分かる変数(`undo.available` / `redo.available`)を入れる
    pub fn sync(&mut self, doc: &Document) {
        self.flags
            .insert("undo.available".into(), Value::Bool(doc.undo_len() > 0));
        self.flags
            .insert("redo.available".into(), Value::Bool(doc.redo_len() > 0));
    }

    fn get(&self, path: &str) -> Option<Value> {
        match path {
            "workspace" => Some(Value::Str(self.workspace.clone())),
            "selection.count" => Some(Value::Num(self.selection.values().sum::<usize>() as f64)),
            _ => self.flags.get(path).cloned(),
        }
    }
}

/// 選択の種類の表示名(理由文字列に使う)
pub fn kind_label(kind: &str) -> &str {
    match kind {
        "Beam" => "梁",
        "Column" => "柱",
        "Brace" => "ブレース",
        "Wall" => "壁",
        "Slab" => "床",
        "Roof" => "屋根",
        "Opening" => "開口",
        "Room" => "室",
        "Equipment" => "設備",
        "Pipe" => "配管",
        "Duct" => "ダクト",
        "Pile" => "杭",
        "Footing" => "基礎",
        "Rebar" => "配筋",
        "Level" => "レベル",
        "Grid" => "通り芯",
        k => k,
    }
}

impl Expr {
    pub fn parse(src: &str) -> Result<Expr, WhenError> {
        let toks = lex(src)?;
        let mut p = Parser { src, toks, i: 0 };
        let e = p.or()?;
        match p.toks.get(p.i) {
            None => Ok(e),
            Some((pos, _)) => Err(p.err(*pos, "式の後ろに余分なものがあります")),
        }
    }

    /// 真なら `Ok(())`、偽なら満たしていない条件の説明を返す
    pub fn eval(&self, cx: &Context) -> Result<(), String> {
        match self {
            Expr::And(a, b) => {
                a.eval(cx)?;
                b.eval(cx)
            }
            Expr::Or(a, b) => match (a.eval(cx), b.eval(cx)) {
                (Err(x), Err(y)) => Err(format!("{x} または {y}")),
                _ => Ok(()),
            },
            Expr::Not(e) => match e.eval(cx) {
                Ok(()) => Err(self.describe()),
                Err(_) => Ok(()),
            },
            atom => {
                if atom.atom(cx) {
                    Ok(())
                } else {
                    Err(atom.describe())
                }
            }
        }
    }

    pub fn is_true(&self, cx: &Context) -> bool {
        self.eval(cx).is_ok()
    }

    /// 選択に関係する条件を含むか(検索の順位付けに使う)
    pub fn uses_selection(&self) -> bool {
        match self {
            Expr::And(a, b) | Expr::Or(a, b) => a.uses_selection() || b.uses_selection(),
            Expr::Not(e) => e.uses_selection(),
            Expr::Any(_) => true,
            Expr::Cmp(p, ..) => p.starts_with("selection."),
            Expr::Flag(_) => false,
        }
    }

    /// 人が読む説明(「梁を選択中」など)
    pub fn describe(&self) -> String {
        match self {
            Expr::And(a, b) => format!("{} かつ {}", a.describe(), b.describe()),
            Expr::Or(a, b) => format!("{} または {}", a.describe(), b.describe()),
            Expr::Not(e) => format!("「{}」ではない", e.describe()),
            Expr::Any(None) => "何か選択中".into(),
            Expr::Any(Some(k)) => format!("{}を選択中", kind_label(k)),
            Expr::Flag(f) => match f.as_str() {
                "undo.available" => "元に戻せる変更がある".into(),
                "redo.available" => "やり直せる変更がある".into(),
                "opt.has_result" => "最適化の結果がある".into(),
                f => format!("{f} が真"),
            },
            Expr::Cmp(p, CmpOp::Eq, v) if p == "workspace" => format!("ワークスペースが {v}"),
            Expr::Cmp(p, op, v) => format!("{p} {} {v}", op.as_str()),
        }
    }

    fn atom(&self, cx: &Context) -> bool {
        match self {
            Expr::Any(None) => cx.selection.values().any(|&n| n > 0),
            Expr::Any(Some(k)) => cx.selection.get(k).is_some_and(|&n| n > 0),
            Expr::Flag(f) => cx.get(f) == Some(Value::Bool(true)),
            Expr::Cmp(p, op, v) => {
                let Some(x) = cx.get(p) else { return false };
                let ord = match (&x, v) {
                    (Value::Num(a), Value::Num(b)) => a.partial_cmp(b),
                    (Value::Str(a), Value::Str(b)) => Some(a.cmp(b)),
                    (Value::Bool(a), Value::Bool(b)) => Some(a.cmp(b)),
                    _ => None,
                };
                let Some(o) = ord else { return *op == CmpOp::Ne };
                match op {
                    CmpOp::Eq => o.is_eq(),
                    CmpOp::Ne => o.is_ne(),
                    CmpOp::Lt => o.is_lt(),
                    CmpOp::Le => o.is_le(),
                    CmpOp::Gt => o.is_gt(),
                    CmpOp::Ge => o.is_ge(),
                }
            }
            _ => unreachable!("atom でない式"),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Ident(String),
    Str(String),
    Num(f64),
    Op(&'static str),
}

fn lex(src: &str) -> Result<Vec<(usize, Tok)>, WhenError> {
    let err = |pos, msg: &str| WhenError {
        src: src.into(),
        pos,
        msg: msg.into(),
    };
    let cs: Vec<char> = src.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < cs.len() {
        let c = cs[i];
        let start = i;
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        let two: String = cs[i..(i + 2).min(cs.len())].iter().collect();
        if let Some(op) = ["&&", "||", "==", "!=", "<=", ">="].into_iter().find(|o| *o == two) {
            out.push((start, Tok::Op(op)));
            i += 2;
        } else if let Some(op) = ["!", "(", ")", "<", ">"].into_iter().find(|o| o.starts_with(c)) {
            out.push((start, Tok::Op(op)));
            i += 1;
        } else if c == '"' || c == '\'' {
            let end = cs[i + 1..]
                .iter()
                .position(|&x| x == c)
                .ok_or_else(|| err(start, "文字列が閉じていません"))?;
            out.push((start, Tok::Str(cs[i + 1..i + 1 + end].iter().collect())));
            i += end + 2;
        } else if c.is_ascii_digit() || (c == '-' && cs.get(i + 1).is_some_and(|d| d.is_ascii_digit())) {
            i += 1;
            while i < cs.len() && (cs[i].is_ascii_digit() || cs[i] == '.') {
                i += 1;
            }
            let s: String = cs[start..i].iter().collect();
            let n = s.parse().map_err(|_| err(start, "数として読めません"))?;
            out.push((start, Tok::Num(n)));
        } else if c.is_alphabetic() || c == '_' {
            while i < cs.len() && (cs[i].is_alphanumeric() || "_.:-".contains(cs[i])) {
                i += 1;
            }
            out.push((start, Tok::Ident(cs[start..i].iter().collect())));
        } else {
            return Err(err(start, &format!("使えない文字 {c:?}")));
        }
    }
    Ok(out)
}

struct Parser<'a> {
    src: &'a str,
    toks: Vec<(usize, Tok)>,
    i: usize,
}

impl Parser<'_> {
    fn err(&self, pos: usize, msg: &str) -> WhenError {
        WhenError {
            src: self.src.into(),
            pos,
            msg: msg.into(),
        }
    }

    fn pos(&self) -> usize {
        self.toks.get(self.i).map_or(self.src.chars().count(), |t| t.0)
    }

    fn eat(&mut self, op: &str) -> bool {
        if matches!(self.toks.get(self.i), Some((_, Tok::Op(o))) if *o == op) {
            self.i += 1;
            true
        } else {
            false
        }
    }

    fn next(&mut self) -> Option<Tok> {
        let t = self.toks.get(self.i).map(|t| t.1.clone());
        self.i += 1;
        t
    }

    fn or(&mut self) -> Result<Expr, WhenError> {
        let mut e = self.and()?;
        while self.eat("||") {
            e = Expr::Or(Box::new(e), Box::new(self.and()?));
        }
        Ok(e)
    }

    fn and(&mut self) -> Result<Expr, WhenError> {
        let mut e = self.unary()?;
        while self.eat("&&") {
            e = Expr::And(Box::new(e), Box::new(self.unary()?));
        }
        Ok(e)
    }

    fn unary(&mut self) -> Result<Expr, WhenError> {
        if self.eat("!") {
            return Ok(Expr::Not(Box::new(self.unary()?)));
        }
        if self.eat("(") {
            let e = self.or()?;
            if !self.eat(")") {
                return Err(self.err(self.pos(), "「)」がありません"));
            }
            return Ok(e);
        }
        let pos = self.pos();
        let Some(Tok::Ident(path)) = self.next() else {
            return Err(self.err(pos, "変数名が必要です"));
        };
        if self.eat("(") {
            if path != "selection.any" {
                return Err(self.err(pos, &format!("関数 {path} はありません(使えるのは selection.any)")));
            }
            let arg = match self.toks.get(self.i) {
                Some((_, Tok::Ident(k))) => {
                    let k = k.clone();
                    self.i += 1;
                    Some(k)
                }
                _ => None,
            };
            if !self.eat(")") {
                return Err(self.err(self.pos(), "「)」がありません"));
            }
            return Ok(Expr::Any(arg));
        }
        let op = match self.toks.get(self.i) {
            Some((_, Tok::Op(o))) => match *o {
                "==" => CmpOp::Eq,
                "!=" => CmpOp::Ne,
                "<" => CmpOp::Lt,
                "<=" => CmpOp::Le,
                ">" => CmpOp::Gt,
                ">=" => CmpOp::Ge,
                _ => return Ok(Expr::Flag(path)),
            },
            _ => return Ok(Expr::Flag(path)),
        };
        self.i += 1;
        let pos = self.pos();
        let v = match self.next() {
            Some(Tok::Ident(s)) if s == "true" => Value::Bool(true),
            Some(Tok::Ident(s)) if s == "false" => Value::Bool(false),
            Some(Tok::Ident(s) | Tok::Str(s)) => Value::Str(s),
            Some(Tok::Num(n)) => Value::Num(n),
            _ => return Err(self.err(pos, "比較する値が必要です")),
        };
        Ok(Expr::Cmp(path, op, v))
    }
}
