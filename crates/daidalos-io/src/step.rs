//! STEP 物理ファイル(ISO 10303-21)の字句・構文解析と書き出し。IFC のほか構文だけの検査にも使う。

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

#[derive(Debug, thiserror::Error)]
#[error("STEP の {pos} バイト目: {msg}")]
pub struct StepError {
    pub pos: usize,
    pub msg: String,
}

/// エンティティの引数
#[derive(Clone, Debug, PartialEq)]
pub enum P {
    /// `$`
    Null,
    /// `*`
    Derived,
    Int(i64),
    Real(f64),
    Str(String),
    /// `.WALL.`(前後の `.` は除く)
    Enum(String),
    Ref(u32),
    List(Vec<P>),
    /// `IFCLABEL('x')` のような型付きの値
    Typed(String, Vec<P>),
}

impl P {
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            P::Real(v) => Some(*v),
            P::Int(v) => Some(*v as f64),
            P::Typed(_, a) => a.first()?.as_f64(),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            P::Str(s) | P::Enum(s) => Some(s),
            P::Typed(_, a) => a.first()?.as_str(),
            _ => None,
        }
    }

    pub fn as_ref(&self) -> Option<u32> {
        if let P::Ref(r) = self { Some(*r) } else { None }
    }

    pub fn as_list(&self) -> &[P] {
        if let P::List(l) = self { l } else { &[] }
    }

    pub fn refs(&self) -> Vec<u32> {
        self.as_list().iter().filter_map(P::as_ref).collect()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entity {
    pub id: u32,
    /// 大文字のエンティティ名。`#1=(A() B())` のような複合エンティティは `"(COMPLEX)"` で、`args` に各部分を `Typed` で入れる
    pub ty: String,
    pub args: Vec<P>,
}

#[derive(Debug, Default)]
pub struct StepFile {
    /// ヘッダの `FILE_SCHEMA` など(名前は大文字)
    pub header: Vec<(String, Vec<P>)>,
    pub entities: BTreeMap<u32, Entity>,
}

impl StepFile {
    pub fn get(&self, id: u32) -> Option<&Entity> {
        self.entities.get(&id)
    }

    pub fn of_type<'a>(&'a self, ty: &'a str) -> impl Iterator<Item = &'a Entity> {
        self.entities.values().filter(move |e| e.ty == ty)
    }

    pub fn schema(&self) -> Vec<String> {
        self.header
            .iter()
            .filter(|(n, _)| n == "FILE_SCHEMA")
            .flat_map(|(_, a)| a.first().map(|l| l.as_list().to_vec()).unwrap_or_default())
            .filter_map(|p| p.as_str().map(String::from))
            .collect()
    }
}

struct Lexer<'a> {
    s: &'a [u8],
    i: usize,
}

impl<'a> Lexer<'a> {
    fn err<T>(&self, msg: impl Into<String>) -> Result<T, StepError> {
        Err(StepError {
            pos: self.i,
            msg: msg.into(),
        })
    }

    /// 空白とコメント(`/* */`)を読み飛ばす
    fn ws(&mut self) -> Result<(), StepError> {
        loop {
            while self.s.get(self.i).is_some_and(|c| c.is_ascii_whitespace()) {
                self.i += 1;
            }
            if self.s[self.i.min(self.s.len())..].starts_with(b"/*") {
                match self.s[self.i + 2..].windows(2).position(|w| w == b"*/") {
                    Some(n) => self.i += n + 4,
                    None => return self.err("コメントが閉じていません"),
                }
            } else {
                return Ok(());
            }
        }
    }

    fn peek(&mut self) -> Result<Option<u8>, StepError> {
        self.ws()?;
        Ok(self.s.get(self.i).copied())
    }

    fn expect(&mut self, c: u8) -> Result<(), StepError> {
        match self.peek()? {
            Some(x) if x == c => {
                self.i += 1;
                Ok(())
            }
            x => self.err(format!(
                "{:?} が必要ですが {:?} でした",
                c as char,
                x.map(|x| x as char)
            )),
        }
    }

    fn ident(&mut self) -> Result<String, StepError> {
        self.ws()?;
        let st = self.i;
        while self
            .s
            .get(self.i)
            .is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_' || *c == b'-')
        {
            self.i += 1;
        }
        if st == self.i {
            return self.err("名前が必要です");
        }
        Ok(String::from_utf8_lossy(&self.s[st..self.i]).to_uppercase())
    }

    fn uint(&mut self) -> Result<u32, StepError> {
        let st = self.i;
        while self.s.get(self.i).is_some_and(u8::is_ascii_digit) {
            self.i += 1;
        }
        std::str::from_utf8(&self.s[st..self.i])
            .ok()
            .and_then(|t| t.parse().ok())
            .map_or_else(|| self.err("整数が必要です"), Ok)
    }

    fn param(&mut self) -> Result<P, StepError> {
        let Some(c) = self.peek()? else {
            return self.err("引数が途中で終わっています");
        };
        match c {
            b'$' => {
                self.i += 1;
                Ok(P::Null)
            }
            b'*' => {
                self.i += 1;
                Ok(P::Derived)
            }
            b'#' => {
                self.i += 1;
                Ok(P::Ref(self.uint()?))
            }
            b'\'' => self.string().map(P::Str),
            b'.' => {
                self.i += 1;
                let st = self.i;
                while self.s.get(self.i).is_some_and(|c| *c != b'.') {
                    self.i += 1;
                }
                if self.i >= self.s.len() {
                    return self.err("列挙値が閉じていません");
                }
                let v = String::from_utf8_lossy(&self.s[st..self.i]).to_uppercase();
                self.i += 1;
                Ok(P::Enum(v))
            }
            b'(' => self.list().map(P::List),
            b'0'..=b'9' | b'+' | b'-' => {
                let st = self.i;
                while self
                    .s
                    .get(self.i)
                    .is_some_and(|c| c.is_ascii_digit() || matches!(c, b'+' | b'-' | b'.' | b'e' | b'E'))
                {
                    self.i += 1;
                }
                let t = std::str::from_utf8(&self.s[st..self.i]).unwrap_or("");
                if t.contains(['.', 'e', 'E']) {
                    t.parse()
                        .map(P::Real)
                        .or_else(|_| self.err(format!("実数 {t:?} を読めません")))
                } else {
                    t.parse()
                        .map(P::Int)
                        .or_else(|_| self.err(format!("整数 {t:?} を読めません")))
                }
            }
            c if c.is_ascii_alphabetic() => {
                let name = self.ident()?;
                Ok(P::Typed(name, self.list()?))
            }
            c => self.err(format!("想定外の文字 {:?}", c as char)),
        }
    }

    fn list(&mut self) -> Result<Vec<P>, StepError> {
        self.expect(b'(')?;
        let mut v = Vec::new();
        if self.peek()? == Some(b')') {
            self.i += 1;
            return Ok(v);
        }
        loop {
            v.push(self.param()?);
            match self.peek()? {
                Some(b',') => self.i += 1,
                Some(b')') => {
                    self.i += 1;
                    return Ok(v);
                }
                _ => return self.err("`,` か `)` が必要です"),
            }
        }
    }

    fn string(&mut self) -> Result<String, StepError> {
        self.i += 1;
        let mut raw = Vec::new();
        loop {
            match self.s.get(self.i) {
                None => return self.err("文字列が閉じていません"),
                Some(b'\'') if self.s.get(self.i + 1) == Some(&b'\'') => {
                    raw.push(b'\'');
                    self.i += 2;
                }
                Some(b'\'') => {
                    self.i += 1;
                    break;
                }
                Some(c) => {
                    raw.push(*c);
                    self.i += 1;
                }
            }
        }
        Ok(decode_string(&String::from_utf8_lossy(&raw)))
    }
}

/// `\X2\…\X0\`(UTF-16)・`\X4\…\X0\`(UTF-32)・`\X\HH`(Latin-1)・`\\` を元の文字に
fn decode_string(s: &str) -> String {
    if !s.contains('\\') {
        return s.into();
    }
    let mut out = String::new();
    let mut rest = s;
    while let Some(p) = rest.find('\\') {
        out.push_str(&rest[..p]);
        rest = &rest[p..];
        let (consumed, text) = if let Some(r) = rest.strip_prefix("\\\\") {
            (rest.len() - r.len(), "\\".to_string())
        } else if let Some(r) = rest.strip_prefix("\\X2\\").or_else(|| rest.strip_prefix("\\X4\\")) {
            let wide = rest.as_bytes()[2] == b'4';
            let end = r.find("\\X0\\").unwrap_or(r.len());
            let hex = &r[..end];
            let w = if wide { 8 } else { 4 };
            let text = if wide {
                hex.as_bytes()
                    .chunks(w)
                    .filter_map(|c| u32::from_str_radix(std::str::from_utf8(c).ok()?, 16).ok())
                    .filter_map(char::from_u32)
                    .collect()
            } else {
                let u: Vec<u16> = hex
                    .as_bytes()
                    .chunks(w)
                    .filter_map(|c| u16::from_str_radix(std::str::from_utf8(c).ok()?, 16).ok())
                    .collect();
                String::from_utf16_lossy(&u)
            };
            (4 + end + (r.len() - end).min(4), text)
        } else if let Some(r) = rest.strip_prefix("\\X\\") {
            let b = u8::from_str_radix(r.get(..2).unwrap_or("0"), 16).unwrap_or(b'?');
            (3 + r.len().min(2), (b as char).to_string())
        } else {
            (1, "\\".to_string())
        };
        out.push_str(&text);
        rest = &rest[consumed.min(rest.len())..];
    }
    out.push_str(rest);
    out
}

/// STEP 物理ファイルを読む
pub fn parse(text: &str) -> Result<StepFile, StepError> {
    let mut lx = Lexer {
        s: text.as_bytes(),
        i: 0,
    };
    let mut f = StepFile::default();
    let head = lx.ident()?;
    if head != "ISO-10303-21" {
        return lx.err("ISO-10303-21 で始まっていません");
    }
    lx.expect(b';')?;
    if lx.ident()? != "HEADER" {
        return lx.err("HEADER セクションがありません");
    }
    lx.expect(b';')?;
    loop {
        let name = lx.ident()?;
        if name == "ENDSEC" {
            lx.expect(b';')?;
            break;
        }
        let args = lx.list()?;
        lx.expect(b';')?;
        f.header.push((name, args));
    }
    if lx.ident()? != "DATA" {
        return lx.err("DATA セクションがありません");
    }
    // ponytail: DATA の引数(`DATA('name', ...)` のようなもの)は読み飛ばす
    if lx.peek()? == Some(b'(') {
        lx.list()?;
    }
    lx.expect(b';')?;
    while lx.peek()? == Some(b'#') {
        lx.i += 1;
        let id = lx.uint()?;
        lx.expect(b'=')?;
        let ent = if lx.peek()? == Some(b'(') {
            // 複合エンティティ
            lx.i += 1;
            let mut parts = Vec::new();
            while lx.peek()? != Some(b')') {
                let n = lx.ident()?;
                parts.push(P::Typed(n, lx.list()?));
            }
            lx.i += 1;
            Entity {
                id,
                ty: "(COMPLEX)".into(),
                args: parts,
            }
        } else {
            let ty = lx.ident()?;
            let args = lx.list()?;
            Entity { id, ty, args }
        };
        lx.expect(b';')?;
        if f.entities.insert(id, ent).is_some() {
            return lx.err(format!("#{id} が重複しています"));
        }
    }
    if lx.ident()? != "ENDSEC" {
        return lx.err("DATA が ENDSEC で終わっていません");
    }
    lx.expect(b';')?;
    if lx.ident()? != "END-ISO-10303-21" {
        return lx.err("END-ISO-10303-21 がありません");
    }
    lx.expect(b';')?;
    Ok(f)
}

/// 構文検査: 解析でき、すべての `#id` 参照が解決し、`expected` が分かるエンティティの引数の数が合うこと。
/// 問題を全部返す(空なら正しい)
pub fn validate(text: &str, expected: &dyn Fn(&str) -> Option<usize>) -> (Option<StepFile>, Vec<String>) {
    let f = match parse(text) {
        Ok(f) => f,
        Err(e) => return (None, vec![e.to_string()]),
    };
    let mut bad = Vec::new();
    fn refs(p: &P, out: &mut Vec<u32>) {
        match p {
            P::Ref(r) => out.push(*r),
            P::List(l) | P::Typed(_, l) => l.iter().for_each(|x| refs(x, out)),
            _ => {}
        }
    }
    for e in f.entities.values() {
        let mut rs = Vec::new();
        e.args.iter().for_each(|a| refs(a, &mut rs));
        for r in rs {
            if !f.entities.contains_key(&r) {
                bad.push(format!("#{} {}: #{r} が見つかりません", e.id, e.ty));
            }
        }
        if let Some(n) = expected(&e.ty)
            && n != e.args.len()
        {
            bad.push(format!("#{} {}: 引数が {} 個(期待 {n})", e.id, e.ty, e.args.len()));
        }
    }
    (Some(f), bad)
}

/// 書き出す引数
#[derive(Clone, Debug)]
pub enum A {
    N,
    D,
    I(i64),
    F(f64),
    S(String),
    E(&'static str),
    B(bool),
    R(u32),
    L(Vec<A>),
    /// `IFCLABEL('x')` のような型付きの値
    T(&'static str, Box<A>),
}

impl A {
    pub fn s(v: &str) -> A {
        A::S(v.into())
    }

    pub fn refs(ids: impl IntoIterator<Item = u32>) -> A {
        A::L(ids.into_iter().map(A::R).collect())
    }

    pub fn reals(v: &[f64]) -> A {
        A::L(v.iter().map(|x| A::F(*x)).collect())
    }

    /// `$` か参照
    pub fn opt(id: Option<u32>) -> A {
        id.map_or(A::N, A::R)
    }
}

/// STEP の実数表記(必ず `.` を含む)
pub fn real(v: f64) -> String {
    if !v.is_finite() {
        return "0.".into();
    }
    let s = format!("{v:?}");
    match s.split_once('e') {
        Some((m, e)) => format!("{}{}E{e}", m, if m.contains('.') { "" } else { "." }),
        None => s,
    }
}

/// 文字列を `'…'` にする。ASCII 以外は `\X2\…\X0\`
pub fn quote(s: &str) -> String {
    let mut o = String::from("'");
    let mut wide = String::new();
    let flush = |o: &mut String, w: &mut String| {
        if !w.is_empty() {
            o.push_str("\\X2\\");
            o.push_str(w);
            o.push_str("\\X0\\");
            w.clear();
        }
    };
    for c in s.chars() {
        if c.is_ascii() && !c.is_ascii_control() {
            flush(&mut o, &mut wide);
            match c {
                '\'' => o.push_str("''"),
                '\\' => o.push_str("\\\\"),
                c => o.push(c),
            }
        } else {
            let mut b = [0u16; 2];
            for u in c.encode_utf16(&mut b) {
                let _ = write!(wide, "{u:04X}");
            }
        }
    }
    flush(&mut o, &mut wide);
    o.push('\'');
    o
}

impl std::fmt::Display for A {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            A::N => f.write_str("$"),
            A::D => f.write_str("*"),
            A::I(v) => write!(f, "{v}"),
            A::F(v) => f.write_str(&real(*v)),
            A::S(s) => f.write_str(&quote(s)),
            A::E(e) => write!(f, ".{e}."),
            A::B(b) => f.write_str(if *b { ".T." } else { ".F." }),
            A::R(r) => write!(f, "#{r}"),
            A::L(l) => {
                f.write_char('(')?;
                for (i, a) in l.iter().enumerate() {
                    if i > 0 {
                        f.write_char(',')?;
                    }
                    write!(f, "{a}")?;
                }
                f.write_char(')')
            }
            A::T(t, a) => write!(f, "{t}({a})"),
        }
    }
}

/// DATA セクションを組み立てる。`add` が返す番号が次のエンティティの参照になる
#[derive(Default)]
pub struct Writer {
    pub data: String,
    next: u32,
}

impl Writer {
    pub fn new() -> Self {
        Self {
            data: String::new(),
            next: 1,
        }
    }

    pub fn add(&mut self, ty: &str, args: Vec<A>) -> u32 {
        let id = self.next;
        self.next += 1;
        let _ = write!(self.data, "#{id}={ty}(");
        for (i, a) in args.iter().enumerate() {
            if i > 0 {
                self.data.push(',');
            }
            let _ = write!(self.data, "{a}");
        }
        self.data.push_str(");\n");
        id
    }

    pub fn len(&self) -> usize {
        (self.next - 1) as usize
    }

    pub fn is_empty(&self) -> bool {
        self.next <= 1
    }

    /// ヘッダ付きの完成したファイル
    pub fn finish(self, description: &str, file_name: &str, schema: &str, author: &str) -> String {
        let mut o = String::from("ISO-10303-21;\nHEADER;\n");
        let _ = writeln!(o, "FILE_DESCRIPTION(({}),'2;1');", quote(description));
        let _ = writeln!(
            o,
            "FILE_NAME({},'2026-01-01T00:00:00',({}),(''),'daidalos-io','daidalos','');",
            quote(file_name),
            quote(author)
        );
        let _ = writeln!(o, "FILE_SCHEMA(({}));", quote(schema));
        o.push_str("ENDSEC;\nDATA;\n");
        o.push_str(&self.data);
        o.push_str("ENDSEC;\nEND-ISO-10303-21;\n");
        o
    }
}

/// 参照されていないエンティティ(根)の一覧。構造の確認に使う
pub fn unreferenced(f: &StepFile) -> BTreeSet<u32> {
    fn refs(p: &P, out: &mut BTreeSet<u32>) {
        match p {
            P::Ref(r) => {
                out.insert(*r);
            }
            P::List(l) | P::Typed(_, l) => l.iter().for_each(|x| refs(x, out)),
            _ => {}
        }
    }
    let mut seen = BTreeSet::new();
    f.entities
        .values()
        .for_each(|e| e.args.iter().for_each(|a| refs(a, &mut seen)));
    f.entities.keys().filter(|k| !seen.contains(k)).copied().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn real_and_string_formats() {
        assert_eq!(real(1.0), "1.0");
        assert_eq!(real(1e-7), "1.E-7");
        assert_eq!(real(1.5e300), "1.5E300");
        assert_eq!(quote("a'b\\c"), "'a''b\\\\c'");
        let q = quote("柱 X1");
        assert_eq!(q, "'\\X2\\67F1\\X0\\ X1'");
        assert_eq!(decode_string(&q[1..q.len() - 1]), "柱 X1");
        assert_eq!(decode_string("a\\X\\E9b"), "aéb");
    }

    #[test]
    fn parse_small_file() {
        let t = "ISO-10303-21;\nHEADER;\nFILE_SCHEMA(('IFC4X3_ADD2'));\nENDSEC;\nDATA;\n/* c */\n\
                 #1=IFCCARTESIANPOINT((0.,1.5E-1,-2));\n#2=IFCLABEL_HOLDER(IFCLABEL('x'),.T.,$,*,#1,'it''s');\n\
                 #3=(FOO(1)BAR('a'));\nENDSEC;\nEND-ISO-10303-21;\n";
        let f = parse(t).unwrap();
        assert_eq!(f.schema(), ["IFC4X3_ADD2"]);
        assert_eq!(f.get(1).unwrap().args[0].as_list()[1], P::Real(0.15));
        let e = &f.get(2).unwrap().args;
        assert_eq!(e[0], P::Typed("IFCLABEL".into(), vec![P::Str("x".into())]));
        assert_eq!(e[5], P::Str("it's".into()));
        assert_eq!(f.get(3).unwrap().ty, "(COMPLEX)");
        let (_, bad) = validate(&t.replace("#1,", "#9,"), &|_| None);
        assert_eq!(bad.len(), 1, "{bad:?}");
        assert!(parse("ISO-10303-21;\nHEADER;\nENDSEC;\nDATA;\n#1=A(;\n").is_err());
    }
}
