//! TEXT・MTEXT の書式の解析と行の配置(折り返し・行間・揃え)。描画には依存せず、単体でテストする。

use acadrust::types::Color;

/// 文字の高さの指定。`Mul` は本文の高さに対する倍率、`Abs` は絶対値
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hs {
    Mul(f64),
    Abs(f64),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Style {
    /// `None` は図形の色
    pub color: Option<Color>,
    pub h: Hs,
    /// 幅係数(本文の幅係数にかける)
    pub wf: f64,
    /// 傾き(ラジアン)
    pub oblique: f64,
    /// 字間の倍率
    pub track: f64,
    pub under: bool,
    pub over: bool,
    pub strike: bool,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            color: None,
            h: Hs::Mul(1.0),
            wf: 1.0,
            oblique: 0.0,
            track: 1.0,
            under: false,
            over: false,
            strike: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Piece {
    Text(String),
    /// 積み重ね(分数・上下の文字)。`bar` は分数線あり
    Stack {
        top: String,
        bottom: String,
        bar: bool,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    pub piece: Piece,
    pub st: Style,
    /// 1 = 上付き、-1 = 下付き
    pub sup: i8,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Line {
    pub spans: Vec<Span>,
    /// 段落の揃え(`\pq` の l / c / r)。`None` は MTEXT の揃えに従う
    pub align: Option<u8>,
}

struct Parser {
    lines: Vec<Line>,
    st: Style,
    stack: Vec<Style>,
    sup: i8,
    buf: String,
}

fn aci(n: i32) -> Option<Color> {
    match n {
        0 | 256 => None,
        1..=255 => Some(Color::Index(n as u8)),
        _ => None,
    }
}

impl Parser {
    fn new() -> Self {
        Parser {
            lines: vec![Line::default()],
            st: Style::default(),
            stack: vec![],
            sup: 0,
            buf: String::new(),
        }
    }

    fn flush(&mut self) {
        if self.buf.is_empty() {
            return;
        }
        let t = std::mem::take(&mut self.buf);
        self.add(Piece::Text(t));
    }

    fn add(&mut self, piece: Piece) {
        let sp = Span {
            piece,
            st: self.st,
            sup: self.sup,
        };
        let l = self.lines.last_mut().expect("1 行はある");
        // 同じ書式が続くなら 1 つにまとめる
        if let (
            Some(Span {
                piece: Piece::Text(a),
                st,
                sup,
            }),
            Piece::Text(b),
        ) = (l.spans.last_mut(), &sp.piece)
            && *st == sp.st
            && *sup == sp.sup
        {
            a.push_str(b);
            return;
        }
        l.spans.push(sp);
    }

    fn newline(&mut self) {
        self.flush();
        self.lines.push(Line::default());
    }

    /// 書式を変える前に、たまった文字を今の書式で確定する
    fn set(&mut self, f: impl FnOnce(&mut Style)) {
        self.flush();
        f(&mut self.st);
    }

    fn push_char(&mut self, c: char) {
        self.buf.push(c);
    }

    /// `%%d` などの特殊コードを含む文字列
    fn text(&mut self, s: &str) {
        let cs: Vec<char> = s.chars().collect();
        let mut i = 0;
        while i < cs.len() {
            if cs[i] == '%' && cs.get(i + 1) == Some(&'%') && i + 2 < cs.len() {
                let c = cs[i + 2].to_ascii_lowercase();
                match c {
                    'd' => self.push_char('°'),
                    'p' => self.push_char('±'),
                    'c' => self.push_char('φ'),
                    '%' => self.push_char('%'),
                    'u' => self.set(|s| s.under = !s.under),
                    'o' => self.set(|s| s.over = !s.over),
                    'k' => self.set(|s| s.strike = !s.strike),
                    c if c.is_ascii_digit() => {
                        let n: String = cs[i + 2..].iter().take_while(|c| c.is_ascii_digit()).take(3).collect();
                        if let Some(ch) = n.parse::<u32>().ok().and_then(char::from_u32) {
                            self.push_char(ch);
                        }
                        i += 2 + n.len();
                        continue;
                    }
                    o => self.push_char(o),
                }
                i += 3;
            } else {
                self.push_char(cs[i]);
                i += 1;
            }
        }
    }

    fn mtext(&mut self, s: &str) {
        let cs: Vec<char> = s.chars().collect();
        let mut i = 0;
        let mut plain = String::new();
        // `;` までの引数を読む
        let arg = |i: &mut usize| -> String {
            let st = *i;
            while *i < cs.len() && cs[*i] != ';' {
                *i += 1;
            }
            let a: String = cs[st..(*i).min(cs.len())].iter().collect();
            *i += 1;
            a
        };
        while i < cs.len() {
            match cs[i] {
                '{' => {
                    self.text(&std::mem::take(&mut plain));
                    self.flush();
                    self.stack.push(self.st);
                    i += 1;
                }
                '}' => {
                    self.text(&std::mem::take(&mut plain));
                    self.flush();
                    if let Some(s) = self.stack.pop() {
                        self.st = s;
                    }
                    i += 1;
                }
                '\n' => {
                    self.text(&std::mem::take(&mut plain));
                    self.newline();
                    i += 1;
                }
                '\t' => {
                    plain.push(' ');
                    i += 1;
                }
                '\\' if i + 1 < cs.len() => {
                    let c = cs[i + 1];
                    i += 2;
                    match c {
                        '\\' | '{' | '}' => plain.push(c),
                        '~' => plain.push('\u{a0}'),
                        'P' | 'N' | 'X' => {
                            self.text(&std::mem::take(&mut plain));
                            self.newline();
                        }
                        _ => {
                            self.text(&std::mem::take(&mut plain));
                            self.flush();
                            self.code(c, &mut i, &cs, &arg);
                        }
                    }
                }
                c => {
                    plain.push(c);
                    i += 1;
                }
            }
        }
        self.text(&plain);
        self.flush();
    }

    fn code(&mut self, c: char, i: &mut usize, cs: &[char], arg: &dyn Fn(&mut usize) -> String) {
        match c {
            'L' => self.set(|s| s.under = true),
            'l' => self.set(|s| s.under = false),
            'O' => self.set(|s| s.over = true),
            'o' => self.set(|s| s.over = false),
            'K' => self.set(|s| s.strike = true),
            'k' => self.set(|s| s.strike = false),
            'H' => {
                let a = arg(i);
                let v = a.trim_end_matches('x').parse::<f64>().ok().filter(|v| *v > 0.0);
                let rel = a.ends_with('x');
                if let Some(v) = v {
                    self.set(|s| s.h = if rel { Hs::Mul(v) } else { Hs::Abs(v) });
                }
            }
            'W' => {
                let v = arg(i).trim_end_matches('x').parse::<f64>().ok().filter(|v| *v > 0.0);
                if let Some(v) = v {
                    self.set(|s| s.wf = v);
                }
            }
            'Q' => {
                let v = arg(i).parse::<f64>().unwrap_or(0.0);
                self.set(|s| s.oblique = v.to_radians());
            }
            'T' => {
                let v = arg(i).trim_end_matches('x').parse::<f64>().ok().filter(|v| *v > 0.0);
                if let Some(v) = v {
                    self.set(|s| s.track = v);
                }
            }
            'C' => {
                let v = arg(i).parse::<f64>().unwrap_or(0.0) as i32;
                self.set(|s| s.color = aci(v));
            }
            'c' => {
                let v = arg(i).parse::<f64>().unwrap_or(-1.0);
                if v >= 0.0 {
                    let v = v as u32;
                    // 24 ビット整数: 下位から R・G・B
                    self.set(|s| {
                        s.color = Some(Color::Rgb {
                            r: (v & 255) as u8,
                            g: ((v >> 8) & 255) as u8,
                            b: ((v >> 16) & 255) as u8,
                        })
                    });
                }
            }
            'S' => {
                let a = arg(i);
                self.stacked(&a);
            }
            'U' if cs.get(*i) == Some(&'+') => {
                let h: String = cs[*i + 1..(*i + 5).min(cs.len())].iter().collect();
                if let Some(ch) = u32::from_str_radix(&h, 16).ok().and_then(char::from_u32) {
                    self.push_char(ch);
                }
                *i = (*i + 5).min(cs.len());
            }
            'p' => {
                let a = arg(i);
                // 段落の揃え `q?`(l 左・c 中・r 右)
                if let Some(k) = a.find('q') {
                    let al = match a[k + 1..].chars().next() {
                        Some('c') => Some(1),
                        Some('r') => Some(2),
                        Some('l') => Some(0),
                        _ => None,
                    };
                    self.lines.last_mut().expect("1 行はある").align = al;
                }
            }
            // フォント・色・縦揃え・カラム: 書式の引数だけ読み捨てる
            'f' | 'F' | 'A' | 'M' | 'a' => {
                let _ = arg(i);
            }
            o => self.push_char(o),
        }
    }

    fn stacked(&mut self, a: &str) {
        let (sep, bar) = if let Some(p) = a.find('^') {
            (p, false)
        } else if let Some(p) = a.find(['/', '#']) {
            (p, true)
        } else {
            self.push_char_str(a);
            return;
        };
        let (top, bottom) = (a[..sep].to_string(), a[sep + 1..].to_string());
        self.flush();
        if !bar && bottom.is_empty() {
            // 上付き
            self.sup = 1;
            self.push_char_str(&top);
            self.flush();
            self.sup = 0;
        } else if !bar && top.is_empty() {
            self.sup = -1;
            self.push_char_str(&bottom);
            self.flush();
            self.sup = 0;
        } else {
            self.add(Piece::Stack { top, bottom, bar });
        }
    }

    fn push_char_str(&mut self, s: &str) {
        self.buf.push_str(s);
    }
}

/// MTEXT の文字列を行ごとの書式つきの文字にする
pub fn parse_mtext(s: &str) -> Vec<Line> {
    let mut p = Parser::new();
    p.mtext(s);
    p.lines
}

/// TEXT の文字列(`%%` のコードだけ)
pub fn parse_text(s: &str) -> Vec<Line> {
    let mut p = Parser::new();
    p.text(s);
    p.flush();
    p.lines
}

/// 行ごとの読める文字(書式を除いたもの)
pub fn plain_lines(lines: &[Line]) -> Vec<String> {
    lines
        .iter()
        .map(|l| {
            l.spans
                .iter()
                .map(|s| match &s.piece {
                    Piece::Text(t) => t.clone(),
                    Piece::Stack { top, bottom, bar } => format!("{top}{}{bottom}", if *bar { "/" } else { "^" }),
                })
                .collect()
        })
        .collect()
}

// ---- 配置 ----

/// 文字 1 つの幅(高さに対する比)。半角は 0.55、全角は 1
pub fn adv(c: char) -> f64 {
    match c {
        ' ' | '\u{a0}' => 0.3,
        'i' | 'l' | 'j' | '.' | ',' | ';' | ':' | '\'' | '!' | '|' | '`' => 0.3,
        'm' | 'w' | 'M' | 'W' => 0.8,
        '\u{ff61}'..='\u{ff9f}' => 0.5,
        c if c.is_ascii() => 0.55,
        '°' | '±' => 0.55,
        _ => 1.0,
    }
}

pub fn width_em(s: &str) -> f64 {
    s.chars().map(adv).sum()
}

/// 文字の並びの最小単位。積み重ねは 1 つの塊として扱う
#[derive(Clone, Debug)]
struct Atom {
    ch: char,
    span: usize,
    /// 積み重ね: 幅(高さに対する比)
    stack: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Out {
    /// 左端 `x`・基線 `y`(上が正)の文字。`h` は文字の高さ
    Text {
        x: f64,
        y: f64,
        h: f64,
        text: String,
        wf: f64,
        oblique: f64,
        color: Option<Color>,
    },
    /// 下線・上線・取り消し線・分数線
    Rule {
        x0: f64,
        x1: f64,
        y: f64,
        color: Option<Color>,
    },
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    pub items: Vec<Out>,
    /// 折り返しの結果の行数
    pub lines: usize,
    /// 枠の幅(折り返し幅があればその幅、なければ最長の行)
    pub box_w: f64,
    /// 先頭行の上端から最終行の下端まで
    pub height: f64,
}

pub struct Params {
    /// 本文の高さ
    pub h: f64,
    pub wf: f64,
    /// 折り返し幅(0 なら折り返さない)
    pub width: f64,
    /// 行間の係数(1 で標準 = 高さの 5/3)
    pub spacing: f64,
    /// 0 左・1 中・2 右
    pub col: u8,
}

const CAP: f64 = 0.7;

fn hs(st: &Style, base: f64) -> f64 {
    match st.h {
        Hs::Mul(m) => base * m,
        Hs::Abs(a) => a,
    }
}

fn breakable(prev: char, c: char) -> bool {
    const NO_HEAD: &str = "、。，．）」』】〉》!?!?:;,.)]}";
    const NO_TAIL: &str = "（「『【〈《([{";
    if prev == ' ' {
        return true;
    }
    let wide = |c: char| !c.is_ascii() && !('\u{ff61}'..='\u{ff9f}').contains(&c);
    (wide(prev) || wide(c)) && !NO_HEAD.contains(c) && !NO_TAIL.contains(prev)
}

fn atoms(l: &Line) -> Vec<Atom> {
    let mut v = Vec::new();
    for (i, s) in l.spans.iter().enumerate() {
        match &s.piece {
            Piece::Text(t) => v.extend(t.chars().map(|ch| Atom {
                ch,
                span: i,
                stack: None,
            })),
            Piece::Stack { top, bottom, .. } => v.push(Atom {
                ch: '\0',
                span: i,
                stack: Some(width_em(top).max(width_em(bottom)) * 0.7),
            }),
        }
    }
    v
}

fn atom_w(a: &Atom, l: &Line, p: &Params) -> f64 {
    let st = &l.spans[a.span].st;
    let h = hs(st, p.h) * if l.spans[a.span].sup != 0 { 0.6 } else { 1.0 };
    let k = h * p.wf * st.wf * st.track;
    match a.stack {
        Some(w) => w * h * p.wf * st.wf,
        None => adv(a.ch) * k,
    }
}

/// 行を折り返し幅に収まるように分ける。切れる所(空白・全角の前後)で切り、なければ文字の途中で切る
fn wrap(l: &Line, p: &Params) -> Vec<Vec<Atom>> {
    let at = atoms(l);
    if p.width <= 0.0 || at.is_empty() {
        return vec![at];
    }
    let mut out: Vec<Vec<Atom>> = vec![];
    let mut cur: Vec<Atom> = vec![];
    let mut w = 0.0;
    let mut last_break: Option<usize> = None;
    for a in at {
        let aw = atom_w(&a, l, p);
        if cur.last().is_some_and(|prev| breakable(prev.ch, a.ch)) {
            last_break = Some(cur.len());
        }
        if w + aw > p.width + 1e-9 && !cur.is_empty() && a.ch != ' ' {
            let cut = last_break.filter(|k| *k > 0 && *k <= cur.len()).unwrap_or(cur.len());
            let rest = cur.split_off(cut);
            out.push(std::mem::take(&mut cur));
            cur = rest;
            w = cur.iter().map(|x| atom_w(x, l, p)).sum();
            last_break = None;
        }
        w += aw;
        cur.push(a);
    }
    out.push(cur);
    out
}

/// 行を並べる。原点は先頭行の上端の左(`x` は右、`y` は上が正)で、枠は `p.col` の揃えに従って原点のまわりに置く
pub fn layout(lines: &[Line], p: &Params) -> Layout {
    // 折り返した行(元の行への参照つき)
    let mut rows: Vec<(usize, Vec<Atom>)> = Vec::new();
    for (i, l) in lines.iter().enumerate() {
        for r in wrap(l, p) {
            rows.push((i, r));
        }
    }
    let width_of = |li: usize, r: &[Atom]| -> f64 {
        // 行末の空白は幅に入れない
        let mut end = r.len();
        while end > 0 && r[end - 1].ch == ' ' {
            end -= 1;
        }
        r[..end].iter().map(|a| atom_w(a, &lines[li], p)).sum()
    };
    let widths: Vec<f64> = rows.iter().map(|(li, r)| width_of(*li, r)).collect();
    let max_w = widths.iter().cloned().fold(0.0, f64::max);
    let box_w = if p.width > 0.0 { p.width } else { max_w };
    let box_x0 = [0.0, -box_w / 2.0, -box_w][p.col.min(2) as usize];
    let pitch = p.h * 5.0 / 3.0 * p.spacing.max(0.25);
    let mut out = Layout {
        lines: rows.len(),
        box_w,
        height: (rows.len().saturating_sub(1)) as f64 * pitch + p.h,
        ..Default::default()
    };
    for (n, (li, r)) in rows.iter().enumerate() {
        let l = &lines[*li];
        let al = l.align.unwrap_or(p.col).min(2);
        let w = widths[n];
        let mut x = box_x0 + [0.0, (box_w - w) / 2.0, box_w - w][al as usize];
        let top = -(n as f64) * pitch;
        let line_h = r.iter().map(|a| hs(&l.spans[a.span].st, p.h)).fold(p.h, f64::max);
        let base = top - CAP * line_h;
        let mut i = 0;
        while i < r.len() {
            let sp = r[i].span;
            let sps = &l.spans[sp];
            let h = hs(&sps.st, p.h);
            let hh = h * if sps.sup != 0 { 0.6 } else { 1.0 };
            let y = base
                + match sps.sup {
                    1 => 0.5 * h,
                    -1 => -0.25 * h,
                    _ => 0.0,
                };
            if let Some(sw) = r[i].stack {
                let Piece::Stack { top: t, bottom: b, bar } = &sps.piece else {
                    unreachable!("積み重ねの塊")
                };
                let sw = sw * hh * p.wf * sps.st.wf;
                let sh = h * 0.7;
                let cx = |s: &str| x + (sw - width_em(s) * sh * p.wf * sps.st.wf) / 2.0;
                for (s, yy) in [(t, y + 0.5 * h), (b, y - 0.45 * h)] {
                    out.items.push(Out::Text {
                        x: cx(s),
                        y: yy,
                        h: sh,
                        text: s.clone(),
                        wf: p.wf * sps.st.wf,
                        oblique: sps.st.oblique,
                        color: sps.st.color,
                    });
                }
                if *bar {
                    out.items.push(Out::Rule {
                        x0: x,
                        x1: x + sw,
                        y: y + 0.35 * h,
                        color: sps.st.color,
                    });
                }
                x += sw;
                i += 1;
                continue;
            }
            let mut j = i;
            let mut s = String::new();
            let mut sw = 0.0;
            while j < r.len() && r[j].span == sp && r[j].stack.is_none() {
                s.push(r[j].ch);
                sw += atom_w(&r[j], l, p);
                j += 1;
            }
            let shown = s.trim_end_matches(' ');
            let shown_w = if shown.len() == s.len() {
                sw
            } else {
                width_em(shown) * hh * p.wf * sps.st.wf * sps.st.track
            };
            let text = shown.replace('\u{a0}', " ");
            if !text.is_empty() {
                let c = sps.st.color;
                out.items.push(Out::Text {
                    x,
                    y,
                    h: hh,
                    text,
                    wf: p.wf * sps.st.wf * sps.st.track,
                    oblique: sps.st.oblique,
                    color: c,
                });
                if sps.st.under {
                    out.items.push(Out::Rule {
                        x0: x,
                        x1: x + shown_w,
                        y: y - 0.12 * hh,
                        color: c,
                    });
                }
                if sps.st.over {
                    out.items.push(Out::Rule {
                        x0: x,
                        x1: x + shown_w,
                        y: y + 0.85 * hh,
                        color: c,
                    });
                }
                if sps.st.strike {
                    out.items.push(Out::Rule {
                        x0: x,
                        x1: x + shown_w,
                        y: y + 0.35 * hh,
                        color: c,
                    });
                }
            }
            x += sw;
            i = j;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(width: f64) -> Params {
        Params {
            h: 10.0,
            wf: 1.0,
            width,
            spacing: 1.0,
            col: 0,
        }
    }

    #[test]
    fn 書式コードを除き行に分ける() {
        let l = parse_mtext("{\\fMS ゴシック|b0;見出し}\\P2 行目 \\C1;赤\\c255;青");
        assert_eq!(plain_lines(&l), vec!["見出し", "2 行目 赤青"]);
        let red = &l[1].spans[1];
        assert_eq!(red.st.color, Some(Color::Index(1)));
        assert_eq!(l[1].spans[2].st.color, Some(Color::Rgb { r: 255, g: 0, b: 0 }));
    }

    #[test]
    fn 特殊コードと下線上線() {
        assert_eq!(plain_lines(&parse_text("%%c10 %%d %%p")), vec!["φ10 ° ±"]);
        let l = parse_text("a%%ub%%uc");
        assert_eq!(l[0].spans.len(), 3);
        assert!(l[0].spans[1].st.under && !l[0].spans[2].st.under);
        let l = parse_mtext("\\Lx\\l\\Oy\\o\\Kz\\k\\U+3042\\~a");
        assert_eq!(plain_lines(&l), vec!["xyzあ\u{a0}a"]);
        assert!(l[0].spans[0].st.under && l[0].spans[1].st.over && l[0].spans[2].st.strike);
    }

    #[test]
    fn 分数と上付き下付きと高さ() {
        let l = parse_mtext("\\S1/2;x\\S2^;\\S^3;");
        assert!(matches!(&l[0].spans[0].piece, Piece::Stack { bar: true, .. }));
        assert_eq!((l[0].spans[2].sup, l[0].spans[3].sup), (1, -1));
        let l = parse_mtext("a\\H2x;b\\H5;c");
        assert_eq!(l[0].spans[1].st.h, Hs::Mul(2.0));
        assert_eq!(l[0].spans[2].st.h, Hs::Abs(5.0));
        // 波括弧の外では元に戻る
        let l = parse_mtext("{\\H2x;a}b");
        assert_eq!(l[0].spans[1].st.h, Hs::Mul(1.0));
    }

    #[test]
    fn 折り返しは単語と全角で切る() {
        // 半角 abc def ghi は 0.55 * 10 * 3 + 空白 3 = 19.5 ずつ。幅 45 なら 2 語まで
        let lay = layout(&parse_mtext("abc def ghi jkl"), &p(45.0));
        assert_eq!(lay.lines, 2);
        // 全角は 1 文字 10。幅 35 なら 3 文字ずつ(句読点は行頭に来ない)
        let lay = layout(&parse_mtext("あいうえおかきくけこ"), &p(35.0));
        assert_eq!(lay.lines, 4);
        let lay = layout(&parse_mtext("あいう。えお"), &p(30.0));
        let heads: Vec<&str> = lay
            .items
            .iter()
            .filter_map(|o| match o {
                Out::Text { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert!(heads.iter().all(|t| !t.starts_with('。')), "{heads:?}");
        // 長い 1 語は文字の途中で切る
        let lay = layout(&parse_mtext("abcdefghijklmnop"), &p(30.0));
        assert!(lay.lines >= 3);
    }

    #[test]
    fn 行間と揃えの位置() {
        let lines = parse_mtext("ab\\Pcdef");
        let l0 = layout(&lines, &p(0.0));
        assert_eq!(l0.lines, 2);
        let ys: Vec<f64> = l0
            .items
            .iter()
            .filter_map(|o| match o {
                Out::Text { y, .. } => Some(*y),
                _ => None,
            })
            .collect();
        // 行送りは高さの 5/3
        assert!((ys[0] - ys[1] - 10.0 * 5.0 / 3.0).abs() < 1e-9);
        // 行間の係数 2
        let l2 = layout(&lines, &Params { spacing: 2.0, ..p(0.0) });
        assert!((l2.height - (10.0 * 5.0 / 3.0 * 2.0 + 10.0)).abs() < 1e-9);
        // 中央揃え: 短い行が枠の中央に来る(枠幅 = 最長の行 = 4 * 5.5)
        let c = layout(&lines, &Params { col: 1, ..p(0.0) });
        let xs: Vec<f64> = c
            .items
            .iter()
            .filter_map(|o| match o {
                Out::Text { x, .. } => Some(*x),
                _ => None,
            })
            .collect();
        assert!((xs[1] + 11.0).abs() < 1e-9, "{xs:?}");
        assert!((xs[0] + 5.5).abs() < 1e-9, "{xs:?}");
        // 右揃え
        let r = layout(&lines, &Params { col: 2, ..p(0.0) });
        let xr: Vec<f64> = r
            .items
            .iter()
            .filter_map(|o| match o {
                Out::Text { x, .. } => Some(*x),
                _ => None,
            })
            .collect();
        assert!((xr[0] + 11.0).abs() < 1e-9 && (xr[1] + 22.0).abs() < 1e-9, "{xr:?}");
    }
}
