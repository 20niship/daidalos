//! 高さマップによる除去シミュレーション。素材の高さ(上から見た各セル)を工具の平らな底で削り、
//! 部品の設計高さと比べて削り残しと過切削を出す。

use daidalos_mech::Built;

use crate::model::CamJob;
use crate::path::{Kind, OpPath};

pub const CELL: f64 = 0.5;
/// これ以上の高さの差を削り残し・過切削とする(mm)
pub const TOL: f64 = 0.05;

pub struct Sim {
    pub x0: f64,
    pub y0: f64,
    pub w: usize,
    pub h: usize,
    pub rem: Vec<f32>,
    pub design: Vec<f32>,
    /// 0 = 合っている、1 = 削り残し、2 = 過切削
    pub state: Vec<u8>,
    pub floor: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Summary {
    pub left_cells: usize,
    pub over_cells: usize,
    pub left_mm3: f64,
    pub over_mm3: f64,
    pub removed_mm3: f64,
}

impl Sim {
    fn idx(&self, x: usize, y: usize) -> usize {
        y * self.w + x
    }

    pub fn summary(&self) -> Summary {
        let mut s = Summary::default();
        let a = CELL * CELL;
        for i in 0..self.rem.len() {
            let d = (self.rem[i] - self.design[i]) as f64;
            match self.state[i] {
                1 => {
                    s.left_cells += 1;
                    s.left_mm3 += d * a;
                }
                2 => {
                    s.over_cells += 1;
                    s.over_mm3 -= d * a;
                }
                _ => {}
            }
        }
        s
    }
}

/// 設計の高さ: 部品の上向きの面を各セルの中心で拾う。何もなければ素材の底(穴・外側)
fn design_map(sim: &mut Sim, b: &Built) {
    let m = &b.mesh;
    for t in &m.triangles {
        let p: Vec<[f64; 3]> = t.iter().map(|i| m.positions[*i as usize].map(|v| v * 1e3)).collect();
        let n = (p[1][0] - p[0][0]) * (p[2][1] - p[0][1]) - (p[1][1] - p[0][1]) * (p[2][0] - p[0][0]);
        if n <= 1e-9 {
            continue;
        }
        let (xl, xh) = (
            p.iter().map(|q| q[0]).fold(f64::MAX, f64::min),
            p.iter().map(|q| q[0]).fold(f64::MIN, f64::max),
        );
        let (yl, yh) = (
            p.iter().map(|q| q[1]).fold(f64::MAX, f64::min),
            p.iter().map(|q| q[1]).fold(f64::MIN, f64::max),
        );
        let cx = |v: f64, o: f64| ((v - o) / CELL).floor();
        let (i0, i1) = (
            cx(xl, sim.x0).max(0.0) as usize,
            (cx(xh, sim.x0).max(0.0) as usize).min(sim.w - 1),
        );
        let (j0, j1) = (
            cx(yl, sim.y0).max(0.0) as usize,
            (cx(yh, sim.y0).max(0.0) as usize).min(sim.h - 1),
        );
        for j in j0..=j1 {
            for i in i0..=i1 {
                let (x, y) = (sim.x0 + (i as f64 + 0.5) * CELL, sim.y0 + (j as f64 + 0.5) * CELL);
                let w0 = ((p[1][0] - x) * (p[2][1] - y) - (p[1][1] - y) * (p[2][0] - x)) / n;
                let w1 = ((p[2][0] - x) * (p[0][1] - y) - (p[2][1] - y) * (p[0][0] - x)) / n;
                let w2 = 1.0 - w0 - w1;
                if w0 >= -1e-9 && w1 >= -1e-9 && w2 >= -1e-9 {
                    let z = (w0 * p[0][2] + w1 * p[1][2] + w2 * p[2][2]) as f32;
                    let k = sim.idx(i, j);
                    sim.design[k] = sim.design[k].max(z);
                }
            }
        }
    }
}

pub fn run(job: &CamJob, b: &Built, paths: &[(f64, &OpPath)]) -> Sim {
    let (lo, hi) = (job.stock_min, job.stock_max);
    let w = ((hi[0] - lo[0]) / CELL).ceil() as usize;
    let h = ((hi[1] - lo[1]) / CELL).ceil() as usize;
    let mut sim = Sim {
        x0: lo[0],
        y0: lo[1],
        w,
        h,
        rem: vec![hi[2] as f32; w * h],
        design: vec![lo[2] as f32; w * h],
        state: vec![0; w * h],
        floor: lo[2],
    };
    design_map(&mut sim, b);
    for (r, p) in paths {
        let mut cur: Option<[f64; 3]> = None;
        for m in &p.moves {
            if let (Some(c), Kind::Feed | Kind::Plunge) = (cur, m.kind) {
                cut(&mut sim, *r, c, m.p);
            }
            cur = Some(m.p);
        }
    }
    for i in 0..sim.rem.len() {
        let d = (sim.rem[i] - sim.design[i]) as f64;
        sim.state[i] = if d > TOL {
            1
        } else if d < -TOL {
            2
        } else {
            0
        };
    }
    // 1 セル幅だけの食い違いは、境界のセル割りの誤差として無視する
    let s = sim.state.clone();
    for y in 0..h {
        for x in 0..w {
            let k = sim.idx(x, y);
            if s[k] != 0 {
                let same = |dx: i64, dy: i64| {
                    let (a, c) = (x as i64 + dx, y as i64 + dy);
                    a >= 0 && c >= 0 && (a as usize) < w && (c as usize) < h && s[c as usize * w + a as usize] == s[k]
                };
                let horiz = same(-1, 0) || same(1, 0);
                let vert = same(0, -1) || same(0, 1);
                if !(horiz && vert) {
                    sim.state[k] = 0;
                }
            }
        }
    }
    sim
}

fn cut(sim: &mut Sim, r: f64, a: [f64; 3], b: [f64; 3]) {
    let len = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2) + (b[2] - a[2]).powi(2)).sqrt();
    let n = (len / (CELL * 0.5)).ceil().max(1.0) as usize;
    let rr = r * r;
    for k in 0..=n {
        let t = k as f64 / n as f64;
        let p = [
            a[0] + (b[0] - a[0]) * t,
            a[1] + (b[1] - a[1]) * t,
            a[2] + (b[2] - a[2]) * t,
        ];
        let (i0, i1) = (
            ((p[0] - r - sim.x0) / CELL).floor().max(0.0) as usize,
            (((p[0] + r - sim.x0) / CELL).floor().max(0.0) as usize).min(sim.w - 1),
        );
        let (j0, j1) = (
            ((p[1] - r - sim.y0) / CELL).floor().max(0.0) as usize,
            (((p[1] + r - sim.y0) / CELL).floor().max(0.0) as usize).min(sim.h - 1),
        );
        for j in j0..=j1 {
            let y = sim.y0 + (j as f64 + 0.5) * CELL;
            for i in i0..=i1 {
                let x = sim.x0 + (i as f64 + 0.5) * CELL;
                if (x - p[0]).powi(2) + (y - p[1]).powi(2) <= rr {
                    let k = sim.idx(i, j);
                    let z = p[2].max(sim.floor) as f32;
                    if z < sim.rem[k] {
                        sim.rem[k] = z;
                    }
                }
            }
        }
    }
}
