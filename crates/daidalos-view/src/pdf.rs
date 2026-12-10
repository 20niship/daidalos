//! 図面(`Drawing`)の PDF 書き出し(ベクタ、1 図面 = 1 ページ。`daidalos-io`・各ドメインから共通で使う)。日本語は埋め込まずに標準の CJK フォント(UniJIS-UCS2-H)を名前で指す。

use std::fmt::Write;

use crate::drawing::{Anchor, Drawing, Shape};

/// ページの長辺(pt)。A1 横の 2384 pt
const LONG: f64 = 2384.0;
const MARGIN: f64 = 24.0;

fn rgb(c: [f32; 4]) -> String {
    // 透明度は白との合成で表す(PDF の透明を使わず、どのビューアでも同じ見た目にする)
    let a = c[3].clamp(0.0, 1.0);
    let m = |v: f32| 1.0 - a + a * v;
    format!("{:.3} {:.3} {:.3}", m(c[0]), m(c[1]), m(c[2]))
}

/// UCS-2 の 16 進文字列(BMP 外は '?')
fn ucs2(s: &str) -> String {
    s.chars().fold(String::new(), |mut o, c| {
        let _ = write!(o, "{:04X}", if (c as u32) < 0x10000 { c as u32 } else { '?' as u32 });
        o
    })
}

fn text_width(s: &str, size: f64) -> f64 {
    s.chars().map(|c| if c.is_ascii() { 0.55 } else { 1.0 }).sum::<f64>() * size
}

/// ページ 1 枚分の内容ストリームと、MediaBox の幅・高さ
fn page(d: &Drawing) -> (String, f64, f64) {
    let (lo, hi) = d.bounds();
    let (w, h) = ((hi[0] - lo[0]).max(1e-9), (hi[1] - lo[1]).max(1e-9));
    let k = (LONG - 2.0 * MARGIN) / w.max(h);
    let (pw, ph) = (w * k + 2.0 * MARGIN, h * k + 2.0 * MARGIN);
    (content(d, lo, k, MARGIN), pw, ph)
}

/// 図面の座標 `lo` を原点に `k` 倍して `m` pt 内側に置いた内容ストリーム
fn content(d: &Drawing, lo: [f64; 2], k: f64, m: f64) -> String {
    let p = |q: [f64; 2]| format!("{:.2} {:.2}", (q[0] - lo[0]) * k + m, (q[1] - lo[1]) * k + m);
    let mut o = String::new();
    for it in &d.items {
        match &it.shape {
            Shape::Fill { rings, .. } => {
                let _ = writeln!(o, "{} rg", rgb(it.color));
                for r in rings {
                    for (i, q) in r.iter().enumerate() {
                        let _ = writeln!(o, "{} {}", p(*q), if i == 0 { "m" } else { "l" });
                    }
                    o.push_str("h\n");
                }
                o.push_str("f*\n");
            }
            Shape::Line { a, b, width, dashed } => {
                let lw = (width * k).max(0.25);
                let _ = writeln!(o, "{} RG {lw:.2} w", rgb(it.color));
                if *dashed {
                    let _ = writeln!(o, "[{:.1} {:.1}] 0 d", lw * 4.0 + 2.0, lw * 2.0 + 2.0);
                }
                let _ = writeln!(o, "{} m {} l S", p(*a), p(*b));
                if *dashed {
                    o.push_str("[] 0 d\n");
                }
            }
            Shape::Circle { c, r, width } => {
                let (cx, cy, rr) = ((c[0] - lo[0]) * k + m, (c[1] - lo[1]) * k + m, (r * k).max(0.5));
                let kk = 0.5523 * rr;
                let _ = writeln!(o, "{} RG {:.2} w", rgb(it.color), (width * k).max(0.25));
                let _ = writeln!(
                    o,
                    "{:.2} {:.2} m {:.2} {:.2} {:.2} {:.2} {:.2} {:.2} c {:.2} {:.2} {:.2} {:.2} {:.2} {:.2} c {:.2} {:.2} {:.2} {:.2} {:.2} {:.2} c {:.2} {:.2} {:.2} {:.2} {:.2} {:.2} c S",
                    cx + rr,
                    cy,
                    cx + rr,
                    cy + kk,
                    cx + kk,
                    cy + rr,
                    cx,
                    cy + rr,
                    cx - kk,
                    cy + rr,
                    cx - rr,
                    cy + kk,
                    cx - rr,
                    cy,
                    cx - rr,
                    cy - kk,
                    cx - kk,
                    cy - rr,
                    cx,
                    cy - rr,
                    cx + kk,
                    cy - rr,
                    cx + rr,
                    cy - kk,
                    cx + rr,
                    cy,
                );
            }
            Shape::Text {
                at, size, text, anchor, ..
            } => {
                if text.is_empty() {
                    continue;
                }
                let fs = (size * k).max(1.0);
                let (mut x, y) = ((at[0] - lo[0]) * k + m, (at[1] - lo[1]) * k + m - fs * 0.35);
                if *anchor == Anchor::Center {
                    x -= text_width(text, fs) / 2.0;
                }
                let _ = writeln!(
                    o,
                    "{} rg BT /F1 {fs:.2} Tf {x:.2} {y:.2} Td <{}> Tj ET",
                    rgb(it.color),
                    ucs2(text)
                );
            }
        }
    }
    o
}

/// `(題名, 図面)` を 1 ページずつの PDF にする
pub fn drawings_to_pdf(pages: &[(String, Drawing)]) -> Vec<u8> {
    let pages: Vec<(String, String, f64, f64)> = pages
        .iter()
        .map(|(t, d)| {
            let (c, w, h) = page(d);
            (t.clone(), c, w, h)
        })
        .collect();
    write_pdf(&pages)
}

/// 用紙 mm の座標で作ったシート(原点は左下)を、実寸(1 mm = 72/25.4 pt)の用紙サイズのページにする
pub fn sheets_to_pdf(pages: &[(String, Drawing, [f64; 2])]) -> Vec<u8> {
    let k = 72.0 / 25.4;
    let pages: Vec<(String, String, f64, f64)> = pages
        .iter()
        .map(|(t, d, mm)| (t.clone(), content(d, [0.0, 0.0], k, 0.0), mm[0] * k, mm[1] * k))
        .collect();
    write_pdf(&pages)
}

fn write_pdf(pages: &[(String, String, f64, f64)]) -> Vec<u8> {
    // オブジェクト: 1 = Catalog、2 = Pages、3 = Type0 フォント、4 = CIDFont、5 = 記述子、6 以降 = ページと内容
    let mut objs: Vec<String> = vec![String::new(); 5];
    let mut kids = Vec::new();
    for (title, content, w, h) in pages {
        let n = objs.len() + 1;
        objs.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {w:.1} {h:.1}] /Resources << /Font << /F1 3 0 R >> >> /Contents {} 0 R >>",
            n + 1
        ));
        objs.push(format!("<< /Length {} >>\nstream\n{content}endstream", content.len()));
        kids.push(format!("{n} 0 R"));
        let _ = title;
    }
    objs[0] = "<< /Type /Catalog /Pages 2 0 R >>".into();
    objs[1] = format!("<< /Type /Pages /Kids [{}] /Count {} >>", kids.join(" "), pages.len());
    objs[2] = "<< /Type /Font /Subtype /Type0 /BaseFont /HeiseiKakuGo-W5 /Encoding /UniJIS-UCS2-H /DescendantFonts [4 0 R] >>".into();
    objs[3] = "<< /Type /Font /Subtype /CIDFontType0 /BaseFont /HeiseiKakuGo-W5 /CIDSystemInfo << /Registry (Adobe) /Ordering (Japan1) /Supplement 2 >> /FontDescriptor 5 0 R /DW 1000 /W [1 94 500] >>".into();
    objs[4] = "<< /Type /FontDescriptor /FontName /HeiseiKakuGo-W5 /Flags 4 /FontBBox [-92 -250 1010 922] /ItalicAngle 0 /Ascent 752 /Descent -271 /CapHeight 737 /StemV 114 >>".into();
    let mut out: Vec<u8> = b"%PDF-1.4\n".to_vec();
    let mut offs = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offs.push(out.len());
        out.extend(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
    }
    let x = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
    for o in offs {
        out.extend(format!("{o:010} 00000 n \n").as_bytes());
    }
    out.extend(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{x}\n%%EOF\n",
            objs.len() + 1
        )
        .as_bytes(),
    );
    out
}

/// 1 枚の図面を題名つきで PDF にする(題名は図面の上に置く)
pub fn sheet(items: &[crate::Item], title: &str) -> Vec<u8> {
    let mut d = Drawing { items: items.to_vec() };
    let (lo, hi) = d.bounds();
    let h = (hi[1] - lo[1]).max(1e-9);
    d.text(
        [0.0, 0.0, 0.0, 1.0],
        [lo[0], hi[1] + 0.02 * h],
        0.025 * h,
        title,
        Anchor::Left,
    );
    drawings_to_pdf(&[(title.to_string(), d)])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 図面を_pdf_にでき_ページ数とフォントが入る() {
        let mut d = Drawing::default();
        d.line(None, [0.0; 4], [0.0, 0.0], [10.0, 5.0], 0.1);
        d.text([0.0, 0.0, 0.0, 1.0], [1.0, 1.0], 1.0, "平面図 No.3", Anchor::Left);
        let b = drawings_to_pdf(&[("a".into(), d.clone()), ("b".into(), d)]);
        let s = String::from_utf8_lossy(&b);
        assert!(s.starts_with("%PDF-1.4") && s.contains("/Count 2") && s.contains("UniJIS-UCS2-H"));
        assert!(s.contains("<5E735A62") || s.contains("5E73"));
    }
}
