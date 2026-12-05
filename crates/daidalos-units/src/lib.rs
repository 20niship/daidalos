//! 単位系と書式。内部の値はすべて SI(m・kg・s・N)で持ち、表示と入力のときだけ単位を変換する。

use std::fmt;

/// 表示・入力に使う単位
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Unit {
    Mm,
    M,
    M2,
    M3,
    Kg,
    Ton,
    N,
    KN,
    KNm,
    /// 応力(N/mm² = MPa)
    NPerMm2,
    M3PerH,
    S,
    Hour,
}

const ALL: [Unit; 13] = [
    Unit::Mm,
    Unit::M,
    Unit::M2,
    Unit::M3,
    Unit::Kg,
    Unit::Ton,
    Unit::N,
    Unit::KN,
    Unit::KNm,
    Unit::NPerMm2,
    Unit::M3PerH,
    Unit::S,
    Unit::Hour,
];

impl Unit {
    pub fn symbol(self) -> &'static str {
        match self {
            Unit::Mm => "mm",
            Unit::M => "m",
            Unit::M2 => "m²",
            Unit::M3 => "m³",
            Unit::Kg => "kg",
            Unit::Ton => "t",
            Unit::N => "N",
            Unit::KN => "kN",
            Unit::KNm => "kN·m",
            Unit::NPerMm2 => "N/mm²",
            Unit::M3PerH => "m³/h",
            Unit::S => "s",
            Unit::Hour => "h",
        }
    }

    /// 1 表示単位あたりの SI 値
    pub fn factor(self) -> f64 {
        match self {
            Unit::Mm => 1e-3,
            Unit::M | Unit::M2 | Unit::M3 | Unit::Kg | Unit::N | Unit::S => 1.0,
            Unit::Ton | Unit::KN | Unit::KNm => 1e3,
            Unit::NPerMm2 => 1e6,
            Unit::M3PerH => 1.0 / 3600.0,
            Unit::Hour => 3600.0,
        }
    }

    pub fn to_si(self, v: f64) -> f64 {
        v * self.factor()
    }

    pub fn from_si(self, si: f64) -> f64 {
        si / self.factor()
    }

    /// 記号から単位を引く。`m3` や `kNm` のような ASCII の書き方も受け付ける
    pub fn from_symbol(s: &str) -> Option<Unit> {
        let s = s.trim();
        let ascii = |u: Unit| u.symbol().replace('²', "2").replace('³', "3").replace('·', "");
        ALL.into_iter().find(|&u| u.symbol() == s || ascii(u) == s)
    }
}

impl fmt::Display for Unit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.symbol())
    }
}

/// SI 値を表示単位に変換し、3 桁区切りで書く。例: `format(6.0, Unit::M3PerH, 0)` → `21,600 m³/h`
pub fn format(si: f64, unit: Unit, decimals: usize) -> String {
    format!("{} {}", group(unit.from_si(si), decimals), unit)
}

/// 3 桁区切りの数値
pub fn group(v: f64, decimals: usize) -> String {
    let s = format!("{:.*}", decimals, v.abs());
    let (int, frac) = s.split_once('.').map_or((s.as_str(), None), |(i, f)| (i, Some(f)));
    let mut out = String::new();
    for (i, c) in int.chars().enumerate() {
        if i > 0 && (int.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    if let Some(f) = frac {
        out.push('.');
        out.push_str(f);
    }
    // 丸めて 0 になった負数は符号を付けない
    if v < 0.0 && out.chars().any(|c| matches!(c, '1'..='9')) {
        out.insert(0, '-');
    }
    out
}

/// 比を `1/543` の形で書く(たわみ・層間変形角)。0 以下は `0`
pub fn ratio(r: f64) -> String {
    if r > 0.0 {
        format!("1/{}", (1.0 / r).round())
    } else {
        "0".into()
    }
}

/// H 形鋼の呼び名。例: `H-300×150`
pub fn h_section(h_mm: f64, b_mm: f64) -> String {
    format!("H-{h_mm}×{b_mm}")
}

/// 角形鋼管の呼び名。例: `□-400×400×19`
pub fn box_section(h_mm: f64, b_mm: f64, t_mm: f64) -> String {
    format!("□-{h_mm}×{b_mm}×{t_mm}")
}

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum ParseError {
    #[error("数値がありません: {0:?}")]
    NoNumber(String),
    #[error("不明な単位です: {0:?}")]
    UnknownUnit(String),
}

/// 文字列を SI 値に変換する。単位がなければ `default` の単位とみなす。
/// 例: `parse("8 m", Unit::Mm)` → 8.0、`parse("8000", Unit::Mm)` → 8.0
pub fn parse(s: &str, default: Unit) -> Result<f64, ParseError> {
    let s = s.trim();
    let end = s
        .char_indices()
        .find(|&(_, c)| !(c.is_ascii_digit() || matches!(c, '.' | ',' | '-' | '+')))
        .map_or(s.len(), |(i, _)| i);
    let (num, rest) = s.split_at(end);
    let v: f64 = num
        .replace(',', "")
        .parse()
        .map_err(|_| ParseError::NoNumber(s.into()))?;
    let rest = rest.trim();
    let unit = if rest.is_empty() {
        default
    } else {
        Unit::from_symbol(rest).ok_or_else(|| ParseError::UnknownUnit(rest.into()))?
    };
    Ok(unit.to_si(v))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mock_notations() {
        assert_eq!(format(6.0, Unit::M3PerH, 0), "21,600 m³/h");
        assert_eq!(format(463e3, Unit::KNm, 0), "463 kN·m");
        assert_eq!(format(-1234.5, Unit::M, 1), "-1,234.5 m");
        assert_eq!(format(-0.01, Unit::M, 0), "0 m");
        assert_eq!(ratio(1.0 / 543.0), "1/543");
        assert_eq!(h_section(300.0, 150.0), "H-300×150");
        assert_eq!(box_section(400.0, 400.0, 19.0), "□-400×400×19");
    }

    #[test]
    fn parsing() {
        assert_eq!(parse("8 m", Unit::Mm), Ok(8.0));
        assert_eq!(parse("8000", Unit::Mm), Ok(8.0));
        assert!((parse("21,600 m³/h", Unit::M).unwrap() - 6.0).abs() < 1e-12);
        assert_eq!(parse("463kNm", Unit::M), Ok(463e3));
        assert!(matches!(parse("8 furlong", Unit::M), Err(ParseError::UnknownUnit(_))));
        assert!(matches!(parse("m", Unit::M), Err(ParseError::NoNumber(_))));
    }
}
