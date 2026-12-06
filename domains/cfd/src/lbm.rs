//! 格子ボルツマン法(D3Q19、BGK + Smagorinsky の LES)。格子単位(Δx = Δt = 1)で解き、物理量への換算は呼び出し側がする。
//! 壁は半格子の bounce-back(動く壁は運動量を足す)、流入は平衡分布の固定、流出は圧力一定(ρ = 1、速度は隣から)。
#![allow(clippy::needless_range_loop)]

use rayon::prelude::*;

pub const Q: usize = 19;

#[rustfmt::skip]
pub const C: [[i32; 3]; Q] = [
    [0, 0, 0],
    [1, 0, 0], [-1, 0, 0], [0, 1, 0], [0, -1, 0], [0, 0, 1], [0, 0, -1],
    [1, 1, 0], [-1, -1, 0], [1, -1, 0], [-1, 1, 0],
    [1, 0, 1], [-1, 0, -1], [1, 0, -1], [-1, 0, 1],
    [0, 1, 1], [0, -1, -1], [0, 1, -1], [0, -1, 1],
];

const W: [f32; Q] = {
    let mut w = [0.0; Q];
    let mut i = 0;
    while i < Q {
        w[i] = if i == 0 {
            1.0 / 3.0
        } else if i < 7 {
            1.0 / 18.0
        } else {
            1.0 / 36.0
        };
        i += 1;
    }
    w
};

const OPP: [usize; Q] = [0, 2, 1, 4, 3, 6, 5, 8, 7, 10, 9, 12, 11, 14, 13, 16, 15, 18, 17];

pub const FLUID: u8 = 0;
pub const SOLID: u8 = 1;
pub const INLET: u8 = 2;
pub const OUTLET: u8 = 3;

pub struct Grid {
    pub n: [usize; 3],
    pub flags: Vec<u8>,
    /// SOLID なら壁の速さ(動く壁)、INLET なら流入速度(格子単位)
    pub vel: Vec<[f32; 3]>,
    pub periodic: [bool; 3],
}

impl Grid {
    pub fn new(n: [usize; 3]) -> Grid {
        let len = n[0] * n[1] * n[2];
        Grid {
            n,
            flags: vec![FLUID; len],
            vel: vec![[0.0; 3]; len],
            periodic: [false; 3],
        }
    }

    pub fn idx(&self, x: usize, y: usize, z: usize) -> usize {
        (z * self.n[1] + y) * self.n[0] + x
    }

    pub fn len(&self) -> usize {
        self.flags.len()
    }

    pub fn is_empty(&self) -> bool {
        self.flags.is_empty()
    }
}

fn feq(i: usize, rho: f32, u: [f32; 3]) -> f32 {
    let cu = C[i][0] as f32 * u[0] + C[i][1] as f32 * u[1] + C[i][2] as f32 * u[2];
    let uu = u[0] * u[0] + u[1] * u[1] + u[2] * u[2];
    W[i] * rho * (1.0 + 3.0 * cu + 4.5 * cu * cu - 1.5 * uu)
}

pub struct Lbm {
    pub grid: Grid,
    f: Vec<f32>,
    tmp: Vec<f32>,
    pub rho: Vec<f32>,
    pub u: Vec<[f32; 3]>,
    uold: Vec<[f32; 3]>,
    /// 緩和時間の基準値(0.5 より大きい)
    pub tau0: f32,
    /// Smagorinsky 定数(0 なら層流)
    pub cs: f32,
    pub steps: usize,
}

impl Lbm {
    pub fn new(grid: Grid, tau0: f32, cs: f32) -> Lbm {
        let len = grid.len();
        let mut f = vec![0.0; len * Q];
        let mut u = vec![[0.0; 3]; len];
        for (c, cell) in f.chunks_mut(Q).enumerate() {
            let v = if grid.flags[c] == INLET { grid.vel[c] } else { [0.0; 3] };
            u[c] = v;
            for (i, x) in cell.iter_mut().enumerate() {
                *x = feq(i, 1.0, v);
            }
        }
        Lbm {
            tmp: f.clone(),
            f,
            rho: vec![1.0; len],
            uold: u.clone(),
            u,
            grid,
            tau0,
            cs,
            steps: 0,
        }
    }

    /// 1 ステップ(流して・衝突)。`accel` があれば格子ごとの加速度(格子単位)を体積力として加える
    pub fn step(&mut self, accel: Option<&[[f32; 3]]>) {
        self.uold.copy_from_slice(&self.u);
        let g = &self.grid;
        let [nx, ny, nz] = g.n;
        let (tau0, cs) = (self.tau0, self.cs);
        let (f, flags, vel, uprev) = (&self.f, &g.flags, &g.vel, &self.uold);
        let per = g.periodic;
        let big = g.len() >= 20_000;
        #[allow(clippy::type_complexity)]
        let row_fn = |(row, ((tmp, rho_o), u_o)): (usize, ((&mut [f32], &mut [f32]), &mut [[f32; 3]]))| {
            let (y, z) = (row % ny, row / ny);
            for x in 0..nx {
                let c = (z * ny + y) * nx + x;
                let o = &mut tmp[x * Q..(x + 1) * Q];
                if flags[c] == SOLID {
                    o.copy_from_slice(&f[c * Q..(c + 1) * Q]);
                    rho_o[x] = 1.0;
                    u_o[x] = [0.0; 3];
                    continue;
                }
                // 流れてくる(pull)
                let mut fi = [0f32; Q];
                for i in 0..Q {
                    let p = [x as i32 - C[i][0], y as i32 - C[i][1], z as i32 - C[i][2]];
                    let n = [nx as i32, ny as i32, nz as i32];
                    let mut q = [0usize; 3];
                    let mut inside = true;
                    for k in 0..3 {
                        if p[k] < 0 || p[k] >= n[k] {
                            if per[k] {
                                q[k] = p[k].rem_euclid(n[k]) as usize;
                            } else {
                                inside = false;
                            }
                        } else {
                            q[k] = p[k] as usize;
                        }
                    }
                    let s = if inside {
                        (q[2] * ny + q[1]) * nx + q[0]
                    } else {
                        usize::MAX
                    };
                    if s != usize::MAX && flags[s] != SOLID {
                        fi[i] = f[s * Q + i];
                    } else {
                        // 壁: 自分の反対向きの分布を折り返す(動く壁なら運動量を足す)
                        let uw = if s != usize::MAX { vel[s] } else { [0.0; 3] };
                        let cu = C[i][0] as f32 * uw[0] + C[i][1] as f32 * uw[1] + C[i][2] as f32 * uw[2];
                        fi[i] = f[c * Q + OPP[i]] + 6.0 * W[i] * cu;
                    }
                }
                // 流入・流出は平衡分布に固定
                if flags[c] == INLET {
                    for i in 0..Q {
                        o[i] = feq(i, 1.0, vel[c]);
                    }
                    rho_o[x] = 1.0;
                    u_o[x] = vel[c];
                    continue;
                }
                if flags[c] == OUTLET {
                    let mut s = [0.0f32; 3];
                    let mut n = 0.0;
                    for d in [[1i32, 0, 0], [-1, 0, 0], [0, 1, 0], [0, -1, 0], [0, 0, 1], [0, 0, -1]] {
                        let (px, py, pz) = (x as i32 + d[0], y as i32 + d[1], z as i32 + d[2]);
                        if px < 0 || py < 0 || pz < 0 || px >= nx as i32 || py >= ny as i32 || pz >= nz as i32 {
                            continue;
                        }
                        let s2 = (pz as usize * ny + py as usize) * nx + px as usize;
                        if flags[s2] == FLUID {
                            for k in 0..3 {
                                s[k] += uprev[s2][k];
                            }
                            n += 1.0;
                        }
                    }
                    let uo = if n > 0.0 {
                        [s[0] / n, s[1] / n, s[2] / n]
                    } else {
                        [0.0; 3]
                    };
                    for i in 0..Q {
                        o[i] = feq(i, 1.0, uo);
                    }
                    rho_o[x] = 1.0;
                    u_o[x] = uo;
                    continue;
                }
                // 巨視量
                let mut rho = 0.0;
                let mut m = [0.0f32; 3];
                for i in 0..Q {
                    rho += fi[i];
                    for k in 0..3 {
                        m[k] += C[i][k] as f32 * fi[i];
                    }
                }
                let a = accel.map_or([0.0; 3], |a| a[c]);
                // 力は速度に半ステップ分(Guo)を足して表示用の速度にする
                let u = [m[0] / rho, m[1] / rho, m[2] / rho];
                let ue = [u[0] + 0.5 * a[0], u[1] + 0.5 * a[1], u[2] + 0.5 * a[2]];
                // Smagorinsky: 非平衡の応力から、渦粘性の分だけ緩和時間を伸ばす
                let mut tau = tau0;
                if cs > 0.0 {
                    let mut pi = [[0.0f32; 3]; 3];
                    for i in 0..Q {
                        let ne = fi[i] - feq(i, rho, u);
                        for a in 0..3 {
                            for b in 0..3 {
                                pi[a][b] += C[i][a] as f32 * C[i][b] as f32 * ne;
                            }
                        }
                    }
                    let q: f32 = pi.iter().flatten().map(|v| v * v).sum::<f32>().sqrt();
                    tau = 0.5 * (tau0 + (tau0 * tau0 + 18.0 * std::f32::consts::SQRT_2 * cs * cs * q / rho).sqrt());
                }
                let inv = 1.0 / tau;
                for i in 0..Q {
                    let cf = C[i][0] as f32 * a[0] + C[i][1] as f32 * a[1] + C[i][2] as f32 * a[2];
                    o[i] = fi[i] - inv * (fi[i] - feq(i, rho, u)) + 3.0 * W[i] * rho * cf * (1.0 - 0.5 * inv);
                }
                rho_o[x] = rho;
                u_o[x] = ue;
            }
        };
        // 小さい格子(検証用のキャビティなど)は、スレッドの起動のほうが高くつくので直列で回す
        if big {
            self.tmp
                .par_chunks_mut(Q * nx)
                .zip(self.rho.par_chunks_mut(nx))
                .zip(self.u.par_chunks_mut(nx))
                .enumerate()
                .for_each(row_fn);
        } else {
            self.tmp
                .chunks_mut(Q * nx)
                .zip(self.rho.chunks_mut(nx))
                .zip(self.u.chunks_mut(nx))
                .enumerate()
                .for_each(row_fn);
        }
        std::mem::swap(&mut self.f, &mut self.tmp);
        self.steps += 1;
    }

    /// 速度場の最大の大きさ(発散の検出にも使う)
    pub fn umax(&self) -> f32 {
        self.u
            .iter()
            .map(|u| (u[0] * u[0] + u[1] * u[1] + u[2] * u[2]).sqrt())
            .fold(0.0, f32::max)
    }
}

/// 蓋駆動キャビティ(2 次元。z は 1 層で周期)。蓋の速さ `u_lid`(格子単位)・格子数 `n`・レイノルズ数 `re` から、
/// 鉛直中心線(x = 中央)上の u(y) を下から上へ返す。y は 0〜1、u は蓋の速さで割る。
pub fn cavity(re: f32, n: usize, steps: usize) -> Vec<(f32, f32)> {
    let u_lid = 0.1;
    let mut g = Grid::new([n, n + 2, 1]);
    g.periodic = [false, false, true];
    for x in 0..n {
        // 上の層を蓋にする(動く壁)
        let top = g.idx(x, n + 1, 0);
        g.flags[top] = SOLID;
        g.vel[top] = [u_lid, 0.0, 0.0];
        let bottom = g.idx(x, 0, 0);
        g.flags[bottom] = SOLID;
    }
    let nu = u_lid * n as f32 / re;
    let mut s = Lbm::new(g, 3.0 * nu + 0.5, 0.0);
    for _ in 0..steps {
        s.step(None);
    }
    // 流体は y = 1..=n。鉛直中心線は x の中央 2 列の平均
    let (a, b) = (n / 2 - 1, n / 2);
    (1..=n)
        .map(|y| {
            let i = |x| s.grid.idx(x, y, 0);
            (
                ((y - 1) as f32 + 0.5) / n as f32,
                (s.u[i(a)][0] + s.u[i(b)][0]) / 2.0 / u_lid,
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ghia, Ghia & Shin (1982) の鉛直中心線の u/U。(y, Re=100, Re=1000)
    const GHIA: [(f32, f32, f32); 9] = [
        (0.9531, 0.68717, 0.46604),
        (0.8516, 0.23151, 0.33304),
        (0.7344, 0.00332, 0.18719),
        (0.6172, -0.13641, 0.05702),
        (0.5, -0.20581, -0.06080),
        (0.4531, -0.21090, -0.10648),
        (0.2813, -0.15662, -0.27805),
        (0.1719, -0.10150, -0.38289),
        (0.1016, -0.06434, -0.29730),
    ];

    fn at(prof: &[(f32, f32)], y: f32) -> f32 {
        let i = prof.iter().position(|p| p.0 >= y).unwrap().max(1);
        let (a, b) = (prof[i - 1], prof[i]);
        a.1 + (b.1 - a.1) * (y - a.0) / (b.0 - a.0)
    }

    fn worst(p: &[(f32, f32)], col: usize) -> f32 {
        GHIA.iter()
            .map(|g| (at(p, g.0) - if col == 0 { g.1 } else { g.2 }).abs())
            .fold(0.0, |a, b| if b.is_nan() { f32::INFINITY } else { f32::max(a, b) })
    }

    #[test]
    fn 蓋駆動キャビティ_re_100_は文献値と一致する() {
        let p = cavity(100.0, 64, 12000);
        let e = worst(&p, 0);
        eprintln!("Re=100 の最大誤差 {e}");
        assert!(e < 0.015, "{e}");
    }

    #[test]
    fn 蓋駆動キャビティ_re_1000_は文献値と一致する() {
        let p = cavity(1000.0, 80, 25000);
        let e = worst(&p, 1);
        eprintln!("Re=1000 の最大誤差 {e}");
        assert!(e < 0.03, "{e}");
    }
}
