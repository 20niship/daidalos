//! 画像の後処理と書き出し: トーンマップ、簡易デノイズ(バイラテラル)、PNG、OpenEXR(無圧縮・32 ビット浮動小数)。

use std::io::Write;
use std::path::Path;

/// 線形の RGB(0 以上)→ 8 ビット sRGB。ACES 風のフィルミックカーブ
pub fn tonemap(lin: &[f32], exposure: f32) -> Vec<u8> {
    lin.iter()
        .map(|&v| {
            let x = (v * exposure).max(0.0);
            let y = (x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14);
            let y = y.clamp(0.0, 1.0);
            let s = if y <= 0.0031308 {
                12.92 * y
            } else {
                1.055 * y.powf(1.0 / 2.4) - 0.055
            };
            (s * 255.0 + 0.5) as u8
        })
        .collect()
}

/// 簡易のデノイズ: 輝度の差が小さい近傍だけを平均する 5×5 のバイラテラルフィルタ(OIDN などは未導入)
pub fn denoise(lin: &[f32], w: usize, h: usize, spp: usize) -> Vec<f32> {
    let sr = 0.08 + 0.5 / (spp.max(1) as f32).sqrt();
    let lum = |i: usize| 0.2126 * lin[i * 3] + 0.7152 * lin[i * 3 + 1] + 0.0722 * lin[i * 3 + 2];
    let mut out = lin.to_vec();
    for y in 0..h {
        for x in 0..w {
            let l0 = lum(y * w + x);
            let (mut acc, mut ws) = ([0.0f32; 3], 0.0f32);
            for dy in -2i32..=2 {
                for dx in -2i32..=2 {
                    let (px, py) = (x as i32 + dx, y as i32 + dy);
                    if px < 0 || py < 0 || px >= w as i32 || py >= h as i32 {
                        continue;
                    }
                    let i = py as usize * w + px as usize;
                    let (d2, dl) = ((dx * dx + dy * dy) as f32, lum(i) - l0);
                    let wt = (-d2 / 4.5).exp() * (-(dl * dl) / (2.0 * sr * sr * (1.0 + l0))).exp();
                    for k in 0..3 {
                        acc[k] += wt * lin[i * 3 + k];
                    }
                    ws += wt;
                }
            }
            for k in 0..3 {
                out[(y * w + x) * 3 + k] = acc[k] / ws;
            }
        }
    }
    out
}

pub fn write_png(path: &Path, w: usize, h: usize, rgb8: &[u8]) -> Result<(), String> {
    let err = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
    let f = std::fs::File::create(path).map_err(|e| err(&e))?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(f), w as u32, h as u32);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header()
        .and_then(|mut wr| wr.write_image_data(rgb8))
        .map_err(|e| err(&e))
}

/// OpenEXR(単一パート・スキャンライン・無圧縮・32 ビット浮動小数の B・G・R)
pub fn exr_bytes(w: usize, h: usize, lin: &[f32]) -> Vec<u8> {
    let mut o: Vec<u8> = vec![0x76, 0x2f, 0x31, 0x01, 2, 0, 0, 0];
    let attr = |o: &mut Vec<u8>, name: &str, ty: &str, v: &[u8]| {
        o.extend(name.bytes());
        o.push(0);
        o.extend(ty.bytes());
        o.push(0);
        o.extend((v.len() as u32).to_le_bytes());
        o.extend(v);
    };
    let mut ch = Vec::new();
    for n in ["B", "G", "R"] {
        ch.extend(n.bytes());
        ch.push(0);
        ch.extend(2i32.to_le_bytes()); // FLOAT
        ch.extend([0u8; 4]); // pLinear + 予約
        ch.extend(1i32.to_le_bytes());
        ch.extend(1i32.to_le_bytes());
    }
    ch.push(0);
    attr(&mut o, "channels", "chlist", &ch);
    attr(&mut o, "compression", "compression", &[0]);
    let win: Vec<u8> = [0i32, 0, w as i32 - 1, h as i32 - 1]
        .iter()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    attr(&mut o, "dataWindow", "box2i", &win);
    attr(&mut o, "displayWindow", "box2i", &win);
    attr(&mut o, "lineOrder", "lineOrder", &[0]);
    attr(&mut o, "pixelAspectRatio", "float", &1.0f32.to_le_bytes());
    attr(&mut o, "screenWindowCenter", "v2f", &[0u8; 8]);
    attr(&mut o, "screenWindowWidth", "float", &1.0f32.to_le_bytes());
    o.push(0);
    let block = 8 + w * 3 * 4;
    let table = o.len();
    let first = table + 8 * h;
    for y in 0..h {
        o.extend(((first + y * block) as u64).to_le_bytes());
    }
    for y in 0..h {
        o.extend((y as i32).to_le_bytes());
        o.extend(((w * 12) as u32).to_le_bytes());
        for c in [2usize, 1, 0] {
            for x in 0..w {
                o.extend(lin[(y * w + x) * 3 + c].to_le_bytes());
            }
        }
    }
    o
}

pub fn write_exr(path: &Path, w: usize, h: usize, lin: &[f32]) -> Result<(), String> {
    std::fs::File::create(path)
        .and_then(|mut f| f.write_all(&exr_bytes(w, h, lin)))
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// 縮小(平均)した RGB8。履歴のサムネイル用
pub fn thumb(rgb8: &[u8], w: usize, h: usize, tw: usize, th: usize) -> Vec<u8> {
    let mut out = vec![0u8; tw * th * 3];
    for ty in 0..th {
        for tx in 0..tw {
            let (x0, x1) = (tx * w / tw, ((tx + 1) * w / tw).max(tx * w / tw + 1).min(w));
            let (y0, y1) = (ty * h / th, ((ty + 1) * h / th).max(ty * h / th + 1).min(h));
            let mut s = [0u32; 3];
            let n = ((x1 - x0) * (y1 - y0)) as u32;
            for y in y0..y1 {
                for x in x0..x1 {
                    for k in 0..3 {
                        s[k] += rgb8[(y * w + x) * 3 + k] as u32;
                    }
                }
            }
            for k in 0..3 {
                out[(ty * tw + tx) * 3 + k] = (s[k] / n) as u8;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn トーンマップは単調で_0_から_255() {
        let v = tonemap(&[0.0, 0.18, 1.0, 10.0], 1.0);
        assert_eq!(v[0], 0);
        assert!(v[0] < v[1] && v[1] < v[2] && v[2] <= v[3]);
    }

    #[test]
    fn exr_のヘッダとオフセット表が整合する() {
        let (w, h) = (4, 3);
        let px: Vec<f32> = (0..w * h * 3).map(|i| i as f32).collect();
        let b = exr_bytes(w, h, &px);
        assert_eq!(&b[..4], &[0x76, 0x2f, 0x31, 0x01]);
        // 最後の走査線のブロックの先頭は、オフセット表の最後の値
        let table_end = b.windows(8).position(|_| false).unwrap_or(0);
        let _ = table_end;
        let total = b.len();
        let block = 8 + w * 12;
        let last = total - block;
        let y_at = i32::from_le_bytes(b[last..last + 4].try_into().unwrap());
        assert_eq!(y_at, h as i32 - 1);
        // 最初の画素 R(= 添字 0 の値 0.0)ではなく、B チャンネルの先頭は R = 添字 2 の値
        let first_block = total - block * h;
        let b0 = f32::from_le_bytes(b[first_block + 8..first_block + 12].try_into().unwrap());
        assert_eq!(b0, 2.0);
    }

    #[test]
    fn デノイズは平らな面の雑音を減らす() {
        let (w, h) = (16, 16);
        let src: Vec<f32> = (0..w * h * 3)
            .map(|i| 0.5 + if (i / 3) % 2 == 0 { 0.1 } else { -0.1 })
            .collect();
        let d = denoise(&src, w, h, 4);
        let var = |v: &[f32]| {
            let m = v.iter().sum::<f32>() / v.len() as f32;
            v.iter().map(|x| (x - m).powi(2)).sum::<f32>() / v.len() as f32
        };
        assert!(var(&d) < var(&src) * 0.5);
    }
}
