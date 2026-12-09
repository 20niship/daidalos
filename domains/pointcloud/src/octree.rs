//! ディスク上の八分木(LOD)。各節点が「その範囲を粗く代表する点」を持ち、浅い節点ほど粗い。
//! 表示は予算(点数)に収まるまで浅い節点から順に読む。ファイルは 見出し(JSON)+ 節点ごとの点の塊 で、塊は読むときだけ読み込む。
// ponytail: 構築はメモリ上(全点を一度持つ)。数億点は、入力を分割して節点ごとのファイルに追記する外部メモリ方式に替える

use std::collections::HashSet;
use std::io::{Read, Seek, SeekFrom};

use serde::{Deserialize, Serialize};

use crate::Cloud;

const CAP: usize = 4000;
const GRID: i64 = 24;
const MAX_DEPTH: u32 = 14;

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Node {
    pub min: [f64; 3],
    pub size: f64,
    pub depth: u32,
    pub children: Vec<usize>,
    pub n: usize,
    pub off: u64,
}

struct Build {
    node: Node,
    pts: Vec<([f64; 3], [u8; 3])>,
    cells: HashSet<i64>,
    kids: [Option<usize>; 8],
}

fn insert(nodes: &mut Vec<Build>, at: usize, p: ([f64; 3], [u8; 3])) {
    let (min, size, depth) = (nodes[at].node.min, nodes[at].node.size, nodes[at].node.depth);
    let cell = |k: usize| (((p.0[k] - min[k]) / size * GRID as f64) as i64).clamp(0, GRID - 1);
    let key = (cell(0) * GRID + cell(1)) * GRID + cell(2);
    if depth >= MAX_DEPTH || (nodes[at].pts.len() < CAP && nodes[at].cells.insert(key)) {
        nodes[at].pts.push(p);
        return;
    }
    let h = size / 2.0;
    let oct = (0..3).fold(0, |a, k| a | (((p.0[k] >= min[k] + h) as usize) << k));
    let child = match nodes[at].kids[oct] {
        Some(c) => c,
        None => {
            let m = [0, 1, 2].map(|k| min[k] + if oct >> k & 1 == 1 { h } else { 0.0 });
            nodes.push(Build {
                node: Node {
                    min: m,
                    size: h,
                    depth: depth + 1,
                    children: vec![],
                    n: 0,
                    off: 0,
                },
                pts: vec![],
                cells: HashSet::new(),
                kids: [None; 8],
            });
            let c = nodes.len() - 1;
            nodes[at].kids[oct] = Some(c);
            c
        }
    };
    insert(nodes, child, p);
}

/// 点群を八分木のファイルに書く。戻り値は節点数
pub fn write(c: &Cloud, path: &str) -> Result<usize, String> {
    write_with(c, path, &mut |_| true)
}

/// 進捗(0〜1)を `prog` に知らせながら書く。`prog` が偽を返したら中止して `Err("キャンセルしました")`
pub fn write_with(c: &Cloud, path: &str, prog: &mut dyn FnMut(f32) -> bool) -> Result<usize, String> {
    let (lo, hi) = c.bounds();
    let size = (0..3).map(|k| hi[k] - lo[k]).fold(1e-6, f64::max) * 1.0001;
    let mut nodes = vec![Build {
        node: Node {
            min: lo,
            size,
            depth: 0,
            children: vec![],
            n: 0,
            off: 0,
        },
        pts: vec![],
        cells: HashSet::new(),
        kids: [None; 8],
    }];
    let step = (c.pts.len() / 50).max(1);
    for (i, p) in c.pts.iter().enumerate() {
        if i % step == 0 && !prog(i as f32 / c.pts.len() as f32 * 0.9) {
            return Err("キャンセルしました".into());
        }
        insert(&mut nodes, 0, (*p, c.rgb.get(i).copied().unwrap_or([180, 180, 190])));
    }
    let mut off = 0u64;
    let mut blob = Vec::new();
    for b in nodes.iter_mut() {
        b.node.children = b.kids.iter().flatten().copied().collect();
        b.node.n = b.pts.len();
        b.node.off = off;
        for (p, col) in &b.pts {
            for k in 0..3 {
                blob.extend_from_slice(&(p[k] as f32 - b.node.min[k] as f32).to_le_bytes());
            }
            blob.extend_from_slice(col);
            off += 15;
        }
    }
    let head = serde_json::to_vec(&nodes.iter().map(|b| &b.node).collect::<Vec<_>>()).map_err(|e| e.to_string())?;
    let mut out = b"DDOCT1\n".to_vec();
    out.extend_from_slice(&(head.len() as u32).to_le_bytes());
    out.extend_from_slice(&head);
    out.extend_from_slice(&blob);
    if let Some(d) = std::path::Path::new(path).parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    // 読んでいる最中の別の処理に壊れたファイルを見せないよう、書いてから置き換える
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let tmp = format!(
        "{path}.{}.{}.tmp",
        std::process::id(),
        SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    );
    std::fs::write(&tmp, out).map_err(|e| format!("{tmp}: {e}"))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("{path}: {e}"))?;
    Ok(nodes.len())
}

/// 八分木のファイル。見出しだけ読み、点の塊は `select` のときに読む
pub struct Octree {
    path: String,
    pub nodes: Vec<Node>,
    base: u64,
}

impl Octree {
    pub fn open(path: &str) -> Result<Octree, String> {
        let mut f = std::fs::File::open(path).map_err(|e| format!("{path}: {e}"))?;
        let mut h = [0u8; 11];
        f.read_exact(&mut h).map_err(|e| e.to_string())?;
        if &h[..7] != b"DDOCT1\n" {
            return Err("八分木のファイルではありません".into());
        }
        let n = u32::from_le_bytes(h[7..11].try_into().expect("4")) as usize;
        let mut j = vec![0u8; n];
        f.read_exact(&mut j).map_err(|e| e.to_string())?;
        Ok(Octree {
            path: path.into(),
            nodes: serde_json::from_slice(&j).map_err(|e| e.to_string())?,
            base: 11 + n as u64,
        })
    }

    pub fn len(&self) -> usize {
        self.nodes.iter().map(|n| n.n).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// 範囲 `view`(min, max)にかかる節点を、浅い順に点数の予算まで読む。範囲外の枝は読まない
    pub fn select(&self, view: Option<([f64; 3], [f64; 3])>, budget: usize) -> Result<Cloud, String> {
        let mut f = std::fs::File::open(&self.path).map_err(|e| e.to_string())?;
        let mut out = Cloud::default();
        let mut queue = std::collections::VecDeque::from([0usize]);
        while let Some(i) = queue.pop_front() {
            let n = &self.nodes[i];
            if let Some((a, b)) = view
                && (0..3).any(|k| n.min[k] > b[k] || n.min[k] + n.size < a[k])
            {
                continue;
            }
            if out.pts.len() + n.n > budget {
                break;
            }
            let mut buf = vec![0u8; n.n * 15];
            f.seek(SeekFrom::Start(self.base + n.off)).map_err(|e| e.to_string())?;
            f.read_exact(&mut buf).map_err(|e| e.to_string())?;
            for r in buf.as_chunks::<15>().0 {
                let v = |k: usize| f32::from_le_bytes(r[4 * k..4 * k + 4].try_into().expect("4")) as f64 + n.min[k];
                out.pts.push([v(0), v(1), v(2)]);
                out.rgb.push([r[12], r[13], r[14]]);
            }
            queue.extend(n.children.iter().copied());
        }
        Ok(out)
    }
}
