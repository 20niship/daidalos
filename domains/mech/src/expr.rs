//! パラメータを使える数式。`W/2 + 3`・`(t - 1) * 2`・`-D` のような + - * / と括弧と変数名だけ。

use std::collections::BTreeMap;

pub type Params = BTreeMap<String, f64>;

pub fn eval(s: &str, p: &Params) -> Result<f64, String> {
    let t: Vec<char> = s.chars().filter(|c| !c.is_whitespace()).collect();
    if t.is_empty() {
        return Err("式が空です".into());
    }
    let mut i = 0;
    let v = sum(&t, &mut i, p)?;
    if i < t.len() {
        return Err(format!("式 {s} の {} 文字目が読めません", i + 1));
    }
    Ok(v)
}

fn sum(t: &[char], i: &mut usize, p: &Params) -> Result<f64, String> {
    let mut v = product(t, i, p)?;
    while let Some(&c) = t.get(*i).filter(|c| **c == '+' || **c == '-') {
        *i += 1;
        let r = product(t, i, p)?;
        v = if c == '+' { v + r } else { v - r };
    }
    Ok(v)
}

fn product(t: &[char], i: &mut usize, p: &Params) -> Result<f64, String> {
    let mut v = atom(t, i, p)?;
    while let Some(&c) = t.get(*i).filter(|c| **c == '*' || **c == '/') {
        *i += 1;
        let r = atom(t, i, p)?;
        if c == '/' && r == 0.0 {
            return Err("0 で割っています".into());
        }
        v = if c == '*' { v * r } else { v / r };
    }
    Ok(v)
}

fn atom(t: &[char], i: &mut usize, p: &Params) -> Result<f64, String> {
    match t.get(*i) {
        Some('-') => {
            *i += 1;
            Ok(-atom(t, i, p)?)
        }
        Some('(') => {
            *i += 1;
            let v = sum(t, i, p)?;
            if t.get(*i) != Some(&')') {
                return Err("括弧が閉じていません".into());
            }
            *i += 1;
            Ok(v)
        }
        Some(c) if c.is_ascii_digit() || *c == '.' => {
            let s = *i;
            while t.get(*i).is_some_and(|c| c.is_ascii_digit() || *c == '.') {
                *i += 1;
            }
            t[s..*i]
                .iter()
                .collect::<String>()
                .parse()
                .map_err(|_| "数が読めません".to_string())
        }
        Some(c) if c.is_alphabetic() || *c == '_' => {
            let s = *i;
            while t.get(*i).is_some_and(|c| c.is_alphanumeric() || *c == '_') {
                *i += 1;
            }
            let n: String = t[s..*i].iter().collect();
            p.get(&n).copied().ok_or(format!("パラメータ {n} がありません"))
        }
        _ => Err("式が途中で終わっています".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 四則演算と変数と括弧() {
        let p = Params::from([("W".into(), 80.0), ("t".into(), 2.0)]);
        assert_eq!(eval("W/2 + 3", &p).unwrap(), 43.0);
        assert_eq!(eval("(W - t) * 2", &p).unwrap(), 156.0);
        assert_eq!(eval("-t", &p).unwrap(), -2.0);
        assert!(eval("X", &p).is_err());
        assert!(eval("1/0", &p).is_err());
        assert!(eval("(1", &p).is_err());
    }
}
