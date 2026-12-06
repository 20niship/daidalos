//! ポストプロセッサ(`.dpost`、JSON)。FANUC 0i-MF 用を組み込みで持つ。座標は G54 原点からの値。

use serde::{Deserialize, Serialize};

use crate::model::{CamJob, Op, OpKind};
use crate::path::{Kind, OpPath};

/// `{t}`=工具番号 `{s}`=回転数 `{name}`=プログラム名 `{o}`=プログラム番号 `{op}`=工程名 `{tool}`=工具名
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Post {
    pub name: String,
    pub start: Vec<String>,
    pub tool_change: Vec<String>,
    pub spindle: String,
    pub coolant_on: String,
    pub end: Vec<String>,
    pub decimals: usize,
}

impl Post {
    pub fn fanuc_0i_mf() -> Post {
        let v = |a: &[&str]| a.iter().map(|s| (*s).to_string()).collect();
        Post {
            name: "FANUC 0i-MF".into(),
            start: v(&["%", "O{o}({name})", "G90 G94 G17 G21 G40 G49 G80"]),
            tool_change: v(&["({op} {tool})", "G91 G28 Z0.", "T{t} M06", "G90 G54"]),
            spindle: "S{s} M03".into(),
            coolant_on: "M08".into(),
            end: v(&["M09", "M05", "G91 G28 Z0.", "G28 X0. Y0.", "M30", "%"]),
            decimals: 3,
        }
    }

    pub fn from_dpost(s: &str) -> Result<Post, String> {
        serde_json::from_str(s).map_err(|e| format!(".dpost を読めません: {e}"))
    }
}

struct W<'a> {
    out: Vec<String>,
    post: &'a Post,
    n: usize,
}

impl W<'_> {
    fn f(&self, v: f64) -> String {
        let s = format!("{:.*}", self.post.decimals, v);
        let s = s.trim_end_matches('0');
        if s == "-0." { "0.".into() } else { s.to_string() }
    }

    fn line(&mut self, s: String) {
        self.out.push(s);
        self.n += 1;
    }
}

fn sub(t: &str, k: &[(&str, String)]) -> String {
    k.iter()
        .fold(t.to_string(), |s, (a, b)| s.replace(&format!("{{{a}}}"), b))
}

/// NC プログラムの本文。`paths` は工程順(`job.ops` と同じ並び)
pub fn nc(job: &CamJob, paths: &[OpPath], post: &Post) -> String {
    let mut w = W {
        out: vec![],
        post,
        n: 0,
    };
    let g = job.g54;
    let k = [("o", "0001".to_string()), ("name", job.name.clone())];
    for l in &post.start {
        w.line(sub(l, &k));
    }
    let mut last_tool = 0;
    for (op, p) in job.ops.iter().zip(paths) {
        let Some(tool) = job.tool(op.tool) else { continue };
        let k = [
            ("t", tool.no.to_string()),
            ("s", format!("{:.0}", tool.rpm)),
            ("op", op.name.clone()),
            ("tool", tool.name.clone()),
        ];
        if tool.no != last_tool {
            for l in &post.tool_change {
                w.line(sub(l, &k));
            }
            last_tool = tool.no;
        }
        w.line(sub(&post.spindle, &k));
        let first = p.moves.first().map_or([0.0; 3], |m| m.p);
        let (x, y) = (first[0] - g[0], first[1] - g[1]);
        w.line(format!("G00 X{} Y{}", w.f(x), w.f(y)));
        w.line(format!(
            "G43 H{} Z{} {}",
            tool.no,
            w.f(job.clearance() - g[2]),
            post.coolant_on
        ));
        emit(&mut w, job, op, p, tool.feed, tool.no);
        w.line("G00 Z".to_string() + &w.f(job.clearance() - g[2]));
    }
    for l in &post.end {
        w.line(sub(l, &k));
    }
    w.out.join("\n") + "\n"
}

fn emit(w: &mut W, job: &CamJob, op: &Op, p: &OpPath, feed: f64, tno: u32) {
    let g = job.g54;
    if let OpKind::Drill { cycle, peck, .. } = &op.kind {
        for (i, d) in p.drills.iter().enumerate() {
            let xy = format!("X{} Y{}", w.f(d.xy[0] - g[0]), w.f(d.xy[1] - g[1]));
            if i == 0 {
                let q = if cycle == "G83" {
                    format!(" Q{}", w.f(*peck))
                } else {
                    String::new()
                };
                let l = format!(
                    "G99 {cycle} {xy} Z{} R{}{q} F{}",
                    w.f(d.bottom - g[2]),
                    w.f(d.top + 2.0 - g[2]),
                    w.f(feed)
                );
                w.line(l);
            } else {
                w.line(xy);
            }
        }
        w.line("G80".into());
        return;
    }
    let mut modal = "";
    let mut f_last = f64::NAN;
    for m in &p.moves {
        let (x, y) = match m.nom {
            Some(n) => (n[0], n[1]),
            None => (m.p[0], m.p[1]),
        };
        let gc = if m.kind == Kind::Rapid { "G00" } else { "G01" };
        let head = match m.g4x {
            Some("G41") => format!("G01 G41 D{tno}"),
            Some(c) => format!("G01 {c}"),
            None if gc != modal => gc.to_string(),
            None => String::new(),
        };
        modal = if m.g4x.is_some() { "G01" } else { gc };
        let mut words = format!(" X{} Y{} Z{}", w.f(x - g[0]), w.f(y - g[1]), w.f(m.p[2] - g[2]));
        if m.kind != Kind::Rapid {
            let f = if m.kind == Kind::Plunge { feed / 2.0 } else { feed };
            if (f - f_last).abs() > 1e-9 {
                words += &format!(" F{}", w.f(f));
                f_last = f;
            }
        }
        w.line(format!("{head}{words}").trim().to_string());
    }
}

/// NC の文法を確かめて、座標の範囲・工具数・加工行数を数える(外部のシミュレータに渡す前の自前の検査)
pub fn check(text: &str) -> Result<NcStats, String> {
    let mut st = NcStats::default();
    let lines: Vec<&str> = text.lines().collect();
    if lines.first() != Some(&"%") || lines.last() != Some(&"%") {
        return Err("プログラムが % で始まり % で終わっていません".into());
    }
    if !text.contains("M30") {
        return Err("M30 がありません".into());
    }
    let (mut lo, mut hi) = ([f64::MAX; 3], [f64::MIN; 3]);
    for (n, l) in lines.iter().enumerate() {
        if l.starts_with('%') || l.starts_with('O') {
            continue;
        }
        let mut depth = 0;
        let mut code = String::new();
        for c in l.chars() {
            match c {
                '(' => depth += 1,
                ')' => depth -= 1,
                c if depth == 0 => code.push(c),
                _ => {}
            }
        }
        if depth != 0 {
            return Err(format!("{} 行目: 括弧が閉じていません", n + 1));
        }
        for word in code.split_whitespace() {
            let (c, v) = word.split_at(1);
            let ok = c.chars().all(|c| c.is_ascii_uppercase());
            let Ok(x) = v.parse::<f64>() else {
                return Err(format!("{} 行目: {word} を読めません", n + 1));
            };
            if !ok {
                return Err(format!("{} 行目: {word} を読めません", n + 1));
            }
            match c {
                "X" => (lo[0], hi[0]) = (lo[0].min(x), hi[0].max(x)),
                "Y" => (lo[1], hi[1]) = (lo[1].min(x), hi[1].max(x)),
                "Z" => (lo[2], hi[2]) = (lo[2].min(x), hi[2].max(x)),
                "T" => st.tools += 1,
                "G" if x == 1.0 => st.cuts += 1,
                "G" if x == 81.0 || x == 83.0 => st.cycles += 1,
                _ => {}
            }
        }
    }
    st.min = lo;
    st.max = hi;
    st.lines = lines.len();
    Ok(st)
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct NcStats {
    pub lines: usize,
    pub tools: usize,
    pub cuts: usize,
    pub cycles: usize,
    pub min: [f64; 3],
    pub max: [f64; 3],
}
