//! E57(ASTM E2807)の最小の読み込み: 非圧縮の bitpack の点(cartesianX/Y/Z が Float か ScaledInteger、色は Integer)。
//! 複数スキャンは連結する。スキャンの姿勢(pose)・強度・無効点フラグ・ページの CRC 検査は扱わない。
// ponytail: 姿勢は無視(スキャナ座標のまま)。必要なら Data3D の pose を点へ掛ける

use crate::Cloud;

const PAGE: usize = 1024;
const PAYLOAD: usize = PAGE - 4;

fn u(b: &[u8], at: usize, n: usize) -> Result<u64, String> {
    let s = b.get(at..at + n).ok_or("E57 が途中で終わっています")?;
    Ok(s.iter().rev().fold(0u64, |a, x| (a << 8) | *x as u64))
}

/// 1 フィールドの符号化
#[derive(Clone, Copy)]
enum Enc {
    F32,
    F64,
    /// ビット幅・最小値・(スケール, オフセット)
    Int(u32, i64, f64, f64),
}

fn field(n: roxmltree::Node) -> Option<Enc> {
    let f = |k: &str| n.attribute(k).and_then(|v| v.parse::<f64>().ok());
    match n.attribute("type")? {
        "Float" => Some(if n.attribute("precision") == Some("single") {
            Enc::F32
        } else {
            Enc::F64
        }),
        t @ ("ScaledInteger" | "Integer") => {
            let (min, max) = (f("minimum").unwrap_or(0.0) as i64, f("maximum").unwrap_or(0.0) as i64);
            let range = (max - min) as u64 + 1;
            let bits = if range <= 1 {
                0
            } else {
                64 - (range - 1).leading_zeros()
            };
            let (sc, of) = if t == "ScaledInteger" {
                (f("scale").unwrap_or(1.0), f("offset").unwrap_or(0.0))
            } else {
                (1.0, 0.0)
            };
            Some(Enc::Int(bits, min, sc, of))
        }
        _ => None,
    }
}

fn bits_of(e: Enc) -> u32 {
    match e {
        Enc::F32 => 32,
        Enc::F64 => 64,
        Enc::Int(b, ..) => b,
    }
}

/// `data`(LSB 先頭の bitpack)の `i` 番目の値
fn value(e: Enc, data: &[u8], i: usize) -> Option<f64> {
    let w = bits_of(e) as usize;
    let mut v = 0u128;
    for k in 0..w {
        let bit = i * w + k;
        let byte = *data.get(bit / 8)?;
        v |= (((byte >> (bit % 8)) & 1) as u128) << k;
    }
    Some(match e {
        Enc::F32 => f32::from_bits(v as u32) as f64,
        Enc::F64 => f64::from_bits(v as u64),
        Enc::Int(_, min, sc, of) => (v as i64 + min) as f64 * sc + of,
    })
}

pub fn read(b: &[u8]) -> Result<Cloud, String> {
    if b.get(0..8) != Some(b"ASTM-E57") {
        return Err("E57 ではありません".into());
    }
    let (xml_off, xml_len) = (u(b, 24, 8)? as usize, u(b, 32, 8)? as usize);
    // ページの CRC(各 4 バイト)を除いた論理的な並び。物理位置 → 論理位置
    let mut flat = Vec::with_capacity(b.len());
    for p in b.chunks(PAGE) {
        flat.extend_from_slice(&p[..p.len().saturating_sub(4).min(PAYLOAD)]);
    }
    let lg = |phys: usize| phys / PAGE * PAYLOAD + phys % PAGE;
    let xml = flat
        .get(lg(xml_off)..lg(xml_off) + xml_len)
        .ok_or("E57 の XML が読めません")?;
    let xml = std::str::from_utf8(xml).map_err(|e| e.to_string())?;
    let doc = roxmltree::Document::parse(xml).map_err(|e| format!("E57 の XML: {e}"))?;
    let mut out = Cloud::default();
    for pts in doc
        .descendants()
        .filter(|n| n.has_tag_name("points") && n.attribute("type") == Some("CompressedVector"))
    {
        let count = pts
            .attribute("recordCount")
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(0);
        let off = pts
            .attribute("fileOffset")
            .and_then(|v| v.parse::<usize>().ok())
            .ok_or("fileOffset がありません")?;
        let proto = pts
            .children()
            .find(|n| n.has_tag_name("prototype"))
            .ok_or("prototype がありません")?;
        let names = [
            "cartesianX",
            "cartesianY",
            "cartesianZ",
            "colorRed",
            "colorGreen",
            "colorBlue",
        ];
        let fields: Vec<(String, Option<Enc>)> = proto
            .children()
            .filter(|n| n.is_element())
            .map(|n| (n.tag_name().name().to_string(), field(n)))
            .collect();
        if !(0..3).all(|k| fields.iter().any(|f| f.0 == names[k] && f.1.is_some())) {
            return Err("cartesianX/Y/Z が Float か ScaledInteger の E57 だけ読めます".into());
        }
        // 区画ヘッダ: [0]=1, 全長 u64 @8, データ開始(物理) u64 @16
        let sec = lg(off);
        let data0 = lg(u(&flat, sec + 16, 8)? as usize);
        let mut streams: Vec<Vec<u8>> = vec![vec![]; fields.len()];
        let mut at = data0;
        let mut got = 0usize;
        // パケットを順に読む。データパケット(種別 1)の各バイトストリームを連結する
        while got < count && at + 6 <= flat.len() {
            let (ty, len) = (flat[at], u(&flat, at + 2, 2)? as usize + 1);
            if ty == 1 {
                let n = u(&flat, at + 4, 2)? as usize;
                let mut p = at + 6 + 2 * n;
                for s in 0..n.min(streams.len()) {
                    let l = u(&flat, at + 6 + 2 * s, 2)? as usize;
                    streams[s].extend_from_slice(flat.get(p..p + l).ok_or("E57 のパケットが壊れています")?);
                    p += l;
                }
                // 1 パケットあたりの点数は最初のフィールドの幅から数える
                if let Some(Some(e)) = fields.first().map(|f| f.1) {
                    let w = bits_of(e).max(1) as usize;
                    got = streams[0].len() * 8 / w;
                }
            }
            at += len;
        }
        let n = count.min(got);
        let col = |name: &str| fields.iter().position(|f| f.0 == name);
        let (cx, cy, cz) = (col(names[0]), col(names[1]), col(names[2]));
        let rgb = [col(names[3]), col(names[4]), col(names[5])];
        for i in 0..n {
            let g = |c: Option<usize>| c.and_then(|c| fields[c].1.and_then(|e| value(e, &streams[c], i)));
            let (Some(x), Some(y), Some(z)) = (g(cx), g(cy), g(cz)) else {
                continue;
            };
            out.pts.push([x, y, z]);
            if rgb.iter().all(Option::is_some) {
                // 色は 0..255 か 0..65535 のことがある。上限が分からないので 8 bit 以下の値はそのまま、超えるなら 8 bit に丸める
                let c = |k: usize| g(rgb[k]).unwrap_or(0.0).clamp(0.0, 65535.0);
                let big = c(0).max(c(1)).max(c(2)) > 255.0;
                out.rgb
                    .push([0, 1, 2].map(|k| if big { (c(k) / 257.0) as u8 } else { c(k) as u8 }));
            }
        }
    }
    if out.pts.is_empty() {
        return Err("E57 から点を読めませんでした(非圧縮の bitpack だけ対応)".into());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 論理バイト列を E57 のページ(CRC は 0)に包む
    fn paged(logical: &[u8]) -> Vec<u8> {
        let mut o = vec![];
        for c in logical.chunks(PAYLOAD) {
            o.extend_from_slice(c);
            o.resize(o.len() + (PAYLOAD - c.len()) + 4, 0);
        }
        o
    }

    #[test]
    fn 最小のe57を読める() {
        let pts = [[1.0f64, 2.0, 3.0], [4.0, 5.0, 6.5], [-1.0, 0.0, 2.0]];
        let n = pts.len();
        // 論理 0..48 = ファイルヘッダ、64 = 区画ヘッダ(32 バイト)、96 = データパケット(X・Y・Z を Float double で)
        let mut sec = vec![0u8; 32];
        sec[0] = 1;
        sec[16..24].copy_from_slice(&96u64.to_le_bytes());
        let mut pk = vec![1u8, 0, 0, 0];
        pk.extend_from_slice(&3u16.to_le_bytes());
        for _ in 0..3 {
            pk.extend_from_slice(&((n * 8) as u16).to_le_bytes());
        }
        for k in 0..3 {
            for p in &pts {
                pk.extend_from_slice(&p[k].to_le_bytes());
            }
        }
        let len = (pk.len() - 1) as u16;
        pk[2..4].copy_from_slice(&len.to_le_bytes());
        let xml = format!(
            r#"<e57Root><data3D><vectorChild><points type="CompressedVector" fileOffset="64" recordCount="{n}"><prototype><cartesianX type="Float" precision="double"/><cartesianY type="Float" precision="double"/><cartesianZ type="Float" precision="double"/></prototype></points></vectorChild></data3D></e57Root>"#
        );
        let mut logical = vec![0u8; 64];
        logical[..8].copy_from_slice(b"ASTM-E57");
        logical[24..32].copy_from_slice(&(PAGE as u64).to_le_bytes());
        logical[32..40].copy_from_slice(&(xml.len() as u64).to_le_bytes());
        logical.extend_from_slice(&sec);
        logical.extend_from_slice(&pk);
        logical.resize(PAYLOAD, 0);
        logical.extend_from_slice(xml.as_bytes());
        assert_eq!(read(&paged(&logical)).unwrap().pts, pts);
    }
}
