//! 図面(ベクタ)を A3 横の PDF 1 枚にする。文字は埋め込まずに、標準の日本語フォント(HeiseiKakuGo-W5、UCS2 の文字コード)を指す
//! ので、ビューアが手元の日本語フォントで描く。

use daidalos_view::{Anchor, Drawing, Item, Shape};

const W: f64 = 1190.55;
const H: f64 = 841.89;
const MARGIN: f64 = 40.0;

fn color(c: [f32; 4]) -> [f32; 3] {
    // 透明度は白い紙に混ぜる
    [0, 1, 2].map(|k| c[k] * c[3] + (1.0 - c[3]))
}

fn hex16(s: &str) -> String {
    s.encode_utf16().map(|u| format!("{u:04X}")).collect()
}

/// 文字列の幅の見積もり(全角 1 em、半角 0.5 em)
fn text_w(s: &str, size: f64) -> f64 {
    s.chars().map(|c| if c.is_ascii() { 0.5 } else { 1.0 }).sum::<f64>() * size
}

pub fn sheet(items: &[Item], title: &str) -> Vec<u8> {
    let d = Drawing { items: items.to_vec() };
    let (lo, hi) = d.bounds();
    let top = 30.0;
    let s = ((W - 2.0 * MARGIN) / (hi[0] - lo[0]).max(1e-9)).min((H - 2.0 * MARGIN - top) / (hi[1] - lo[1]).max(1e-9));
    let px = |p: [f64; 2]| ((p[0] - lo[0]) * s + MARGIN, (p[1] - lo[1]) * s + MARGIN);
    let mut c = String::new();
    c.push_str(&format!(
        "BT /F1 14 Tf {MARGIN} {} Td <{}> Tj ET\n",
        H - MARGIN,
        hex16(title)
    ));
    for it in items {
        let col = color(it.color);
        match &it.shape {
            Shape::Line { a, b, width, dashed } => {
                let ((x0, y0), (x1, y1)) = (px(*a), px(*b));
                let dash = if *dashed { "[4 3] 0 d" } else { "[] 0 d" };
                c.push_str(&format!(
                    "{dash} {:.3} {:.3} {:.3} RG {:.3} w {x0:.2} {y0:.2} m {x1:.2} {y1:.2} l S\n",
                    col[0],
                    col[1],
                    col[2],
                    (width * s).max(0.3)
                ));
            }
            Shape::Fill { rings, .. } => {
                c.push_str(&format!("{:.3} {:.3} {:.3} rg\n", col[0], col[1], col[2]));
                for r in rings {
                    for (i, p) in r.iter().enumerate() {
                        let (x, y) = px(*p);
                        c.push_str(&format!("{x:.2} {y:.2} {}\n", if i == 0 { "m" } else { "l" }));
                    }
                    c.push_str("h\n");
                }
                c.push_str("f*\n");
            }
            Shape::Circle { c: ce, r, width } => {
                let ((x, y), r) = (px(*ce), r * s);
                // 4 つのベジェで円
                let k = 0.5523 * r;
                c.push_str(&format!(
                    "{:.3} {:.3} {:.3} RG {:.3} w {:.2} {y:.2} m {:.2} {:.2} {:.2} {:.2} {x:.2} {:.2} c {:.2} {:.2} {:.2} {:.2} {:.2} {y:.2} c {:.2} {:.2} {:.2} {:.2} {x:.2} {:.2} c {:.2} {:.2} {:.2} {:.2} {:.2} {y:.2} c S\n",
                    col[0], col[1], col[2], (width * s).max(0.3),
                    x + r,
                    x + r, y + k, x + k, y + r, y + r,
                    x - k, y + r, x - r, y + k, x - r,
                    x - r, y - k, x - k, y - r, y - r,
                    x + k, y - r, x + r, y - k, x + r,
                ));
            }
            Shape::Text { at, size, text, anchor } => {
                let fs = (size * s).max(2.0);
                let (x, y) = px(*at);
                let x = match anchor {
                    Anchor::Center => x - text_w(text, fs) / 2.0,
                    Anchor::Left => x,
                };
                c.push_str(&format!(
                    "{:.3} {:.3} {:.3} rg BT /F1 {fs:.2} Tf {x:.2} {:.2} Td <{}> Tj ET\n",
                    col[0],
                    col[1],
                    col[2],
                    y - fs * 0.35,
                    hex16(text)
                ));
            }
        }
    }
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {W} {H}] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>"),
        format!("<< /Length {} >>\nstream\n{c}endstream", c.len()),
        "<< /Type /Font /Subtype /Type0 /BaseFont /HeiseiKakuGo-W5 /Encoding /UniJIS-UCS2-H /DescendantFonts [6 0 R] >>".into(),
        "<< /Type /Font /Subtype /CIDFontType0 /BaseFont /HeiseiKakuGo-W5 /CIDSystemInfo << /Registry (Adobe) /Ordering (Japan1) /Supplement 2 >> /FontDescriptor 7 0 R /DW 1000 /W [1 95 500] >>".into(),
        "<< /Type /FontDescriptor /FontName /HeiseiKakuGo-W5 /Flags 4 /FontBBox [-92 -250 1010 922] /ItalicAngle 0 /Ascent 752 /Descent -271 /CapHeight 737 /StemV 114 >>".into(),
    ];
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offs = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offs.push(out.len());
        out.extend(format!("{} 0 obj\n{o}\nendobj\n", i + 1).bytes());
    }
    let xref = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).bytes());
    for o in offs {
        out.extend(format!("{o:010} 00000 n \n").bytes());
    }
    out.extend(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objs.len() + 1
        )
        .bytes(),
    );
    out
}
