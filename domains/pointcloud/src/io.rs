//! 点群ファイル(PLY: ASCII・binary little endian、LAS 1.2〜1.4 の非圧縮)の読み書き。

use crate::Cloud;

fn rd<const N: usize>(b: &[u8], at: usize) -> Result<[u8; N], String> {
    b.get(at..at + N)
        .and_then(|s| s.try_into().ok())
        .ok_or_else(|| "ファイルが途中で終わっています".to_string())
}

pub fn read(path: &str) -> Result<Cloud, String> {
    let b = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    let ext = path.rsplit('.').next().unwrap_or("").to_lowercase();
    match ext.as_str() {
        "ply" => read_ply(&b),
        "las" => read_las(&b),
        "laz" => Err("LAZ(圧縮)は未対応です。LAS に展開してください".into()),
        "e57" => crate::e57::read(&b),
        e => Err(format!("拡張子 {e:?} の点群は読めません(ply・las・e57)")),
    }
}

fn read_las(b: &[u8]) -> Result<Cloud, String> {
    if b.get(0..4) != Some(b"LASF") {
        return Err("LAS ではありません".into());
    }
    let off = u32::from_le_bytes(rd(b, 96)?) as usize;
    let fmt = b[104];
    if fmt & 0x80 != 0 {
        return Err("LAZ(圧縮)は未対応です".into());
    }
    let rec = u16::from_le_bytes(rd(b, 105)?) as usize;
    let mut n = u32::from_le_bytes(rd(b, 107)?) as usize;
    if n == 0 && b.len() >= 375 {
        n = u64::from_le_bytes(rd(b, 247)?) as usize;
    }
    let f = |at| rd::<8>(b, at).map(f64::from_le_bytes);
    let (sc, of) = ([f(131)?, f(139)?, f(147)?], [f(155)?, f(163)?, f(171)?]);
    let rgb_at = match fmt {
        2 => Some(20),
        3 | 5 => Some(28),
        7 | 8 | 10 => Some(30),
        _ => None,
    };
    let mut c = Cloud::default();
    for i in 0..n {
        let p = off + i * rec;
        let v = |k: usize| rd::<4>(b, p + 4 * k).map(|x| i32::from_le_bytes(x) as f64);
        c.pts
            .push([v(0)? * sc[0] + of[0], v(1)? * sc[1] + of[1], v(2)? * sc[2] + of[2]]);
        if let Some(r) = rgb_at {
            let u = |k: usize| rd::<2>(b, p + r + 2 * k).map(|x| (u16::from_le_bytes(x) >> 8) as u8);
            c.rgb.push([u(0)?, u(1)?, u(2)?]);
        }
    }
    Ok(c)
}

pub fn write_las(c: &Cloud, path: &str) -> Result<(), String> {
    let mut h = vec![0u8; 227];
    h[0..4].copy_from_slice(b"LASF");
    h[24] = 1;
    h[25] = 2;
    h[94..96].copy_from_slice(&227u16.to_le_bytes());
    h[96..100].copy_from_slice(&227u32.to_le_bytes());
    h[104] = 2;
    h[105..107].copy_from_slice(&26u16.to_le_bytes());
    h[107..111].copy_from_slice(&(c.pts.len() as u32).to_le_bytes());
    let lo = c.bounds().0;
    let scale = 0.001f64;
    for k in 0..3 {
        h[131 + 8 * k..139 + 8 * k].copy_from_slice(&scale.to_le_bytes());
        h[155 + 8 * k..163 + 8 * k].copy_from_slice(&lo[k].floor().to_le_bytes());
    }
    for (i, p) in c.pts.iter().enumerate() {
        let mut r = [0u8; 26];
        for k in 0..3 {
            let v = ((p[k] - lo[k].floor()) / scale).round() as i32;
            r[4 * k..4 * k + 4].copy_from_slice(&v.to_le_bytes());
        }
        let col = c.rgb.get(i).copied().unwrap_or([200, 200, 200]);
        for k in 0..3 {
            r[20 + 2 * k..22 + 2 * k].copy_from_slice(&((col[k] as u16) << 8).to_le_bytes());
        }
        h.extend_from_slice(&r);
    }
    std::fs::write(path, h).map_err(|e| format!("{path}: {e}"))
}

/// 型の名前 → バイト数
fn ply_size(t: &str) -> Option<usize> {
    Some(match t {
        "char" | "uchar" | "int8" | "uint8" => 1,
        "short" | "ushort" | "int16" | "uint16" => 2,
        "int" | "uint" | "float" | "int32" | "uint32" | "float32" => 4,
        "double" | "float64" => 8,
        _ => return None,
    })
}

fn ply_val(t: &str, b: &[u8]) -> f64 {
    match t {
        "char" | "int8" => b[0] as i8 as f64,
        "uchar" | "uint8" => b[0] as f64,
        "short" | "int16" => i16::from_le_bytes([b[0], b[1]]) as f64,
        "ushort" | "uint16" => u16::from_le_bytes([b[0], b[1]]) as f64,
        "int" | "int32" => i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f64,
        "uint" | "uint32" => u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f64,
        "float" | "float32" => f32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f64,
        _ => f64::from_le_bytes(b[..8].try_into().expect("8 バイト")),
    }
}

fn read_ply(b: &[u8]) -> Result<Cloud, String> {
    let end = b
        .windows(11)
        .position(|w| w == b"end_header\n")
        .map(|i| i + 11)
        .or_else(|| b.windows(12).position(|w| w == b"end_header\r\n").map(|i| i + 12))
        .ok_or("PLY のヘッダが読めません")?;
    let head = String::from_utf8_lossy(&b[..end]).to_string();
    let (mut ascii, mut n, mut props) = (true, 0usize, Vec::<(String, String)>::new());
    let mut in_vertex = false;
    for l in head.lines() {
        let w: Vec<&str> = l.split_whitespace().collect();
        match w[..] {
            ["format", f, _] => ascii = f == "ascii",
            ["element", name, c] => {
                in_vertex = name == "vertex";
                if in_vertex {
                    n = c.parse().map_err(|_| "頂点数が読めません")?;
                }
            }
            ["property", t, name] if in_vertex => props.push((t.into(), name.into())),
            _ => {}
        }
    }
    let idx = |k: &str| props.iter().position(|p| p.1 == k);
    let (ix, iy, iz) = (
        idx("x").ok_or("x がありません")?,
        idx("y").ok_or("y がありません")?,
        idx("z").ok_or("z がありません")?,
    );
    let rgb = [idx("red"), idx("green"), idx("blue")];
    let has_rgb = rgb.iter().all(Option::is_some);
    let mut c = Cloud::default();
    let body = &b[end..];
    if ascii {
        for l in String::from_utf8_lossy(body).lines().take(n) {
            let v: Vec<f64> = l.split_whitespace().filter_map(|s| s.parse().ok()).collect();
            if v.len() < props.len() {
                return Err(format!("点の行が読めません: {l}"));
            }
            c.pts.push([v[ix], v[iy], v[iz]]);
            if has_rgb {
                c.rgb.push(rgb.map(|i| v[i.expect("確認済み")] as u8));
            }
        }
    } else {
        let sizes: Vec<usize> = props
            .iter()
            .map(|p| ply_size(&p.0).ok_or(format!("型 {} は未対応(リスト型など)", p.0)))
            .collect::<Result<_, _>>()?;
        let stride: usize = sizes.iter().sum();
        let offs: Vec<usize> = sizes
            .iter()
            .scan(0, |a, s| {
                let o = *a;
                *a += s;
                Some(o)
            })
            .collect();
        if body.len() < stride * n {
            return Err("PLY の本体が短すぎます".into());
        }
        let v = |row: &[u8], i: usize| ply_val(&props[i].0, &row[offs[i]..]);
        for r in body.chunks_exact(stride).take(n) {
            c.pts.push([v(r, ix), v(r, iy), v(r, iz)]);
            if has_rgb {
                c.rgb.push(rgb.map(|i| v(r, i.expect("確認済み")) as u8));
            }
        }
    }
    Ok(c)
}

/// binary little endian の PLY(x y z は double、色は uchar)
pub fn write_ply(c: &Cloud, path: &str) -> Result<(), String> {
    let rgb = c.rgb.len() == c.pts.len();
    let mut o = format!(
        "ply\nformat binary_little_endian 1.0\nelement vertex {}\nproperty double x\nproperty double y\nproperty double z\n{}end_header\n",
        c.pts.len(),
        if rgb { "property uchar red\nproperty uchar green\nproperty uchar blue\n" } else { "" }
    )
    .into_bytes();
    for (i, p) in c.pts.iter().enumerate() {
        for v in p {
            o.extend_from_slice(&v.to_le_bytes());
        }
        if rgb {
            o.extend_from_slice(&c.rgb[i]);
        }
    }
    if let Some(d) = std::path::Path::new(path).parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    std::fs::write(path, o).map_err(|e| format!("{path}: {e}"))
}
