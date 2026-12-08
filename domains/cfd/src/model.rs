//! ドキュメントからボクセル格子を作り(建物・設備を障害物として焼き込む)、風と温度を解く。

use std::time::Instant;

use daidalos_core::components::{Kind, Transform};
use daidalos_core::{Document, ElementId};
use daidalos_testkit::Size;

use crate::lbm::{FLUID, Grid, INLET, Lbm, OUTLET, SOLID};
use crate::{BoundaryCondition, CfdDomain, CfdProbe, CfdResult, HeatSource};

const G: f64 = 9.81;
const BETA: f64 = 3.4e-3;
const RHO_CP: f64 = 1.2 * 1006.0;
/// 格子単位での、最大の速さの基準
const U_LAT: f64 = 0.05;
/// 上限(これ以上の格子は解かない)
pub const MAX_CELLS: usize = 600_000;

pub struct Patch {
    pub cells: Vec<usize>,
    /// m³/s
    pub flow: f64,
    pub temp: f64,
    pub dir: [f64; 3],
    pub label: String,
}

pub struct Model {
    pub origin: [f64; 3],
    pub cell: f64,
    pub n: [usize; 3],
    pub flags: Vec<u8>,
    pub inlets: Vec<Patch>,
    pub outlets: Vec<Patch>,
    /// (格子, 発熱 W)
    pub sources: Vec<(Vec<usize>, f64)>,
    pub probes: Vec<(ElementId, CfdProbe)>,
}

impl Model {
    pub fn idx(&self, x: usize, y: usize, z: usize) -> usize {
        (z * self.n[1] + y) * self.n[0] + x
    }

    pub fn fluid(&self) -> usize {
        self.flags.iter().filter(|f| **f == FLUID).count()
    }

    pub fn solid(&self) -> usize {
        self.flags.iter().filter(|f| **f == SOLID).count()
    }

    /// 箱 `at ± size/2` の中心を持つ格子の添字範囲(各軸 [lo, hi])。厚さ 0 の軸は点を含む 1 層
    fn span(&self, at: [f64; 3], size: [f64; 3]) -> [(usize, usize); 3] {
        std::array::from_fn(|k| {
            let c = |p: f64| (((p - self.origin[k]) / self.cell).floor().max(0.0) as usize).min(self.n[k] - 1);
            if size[k] < self.cell * 0.01 {
                let i = c(at[k]);
                (i, i)
            } else {
                let (lo, hi) = (at[k] - size[k] / 2.0, at[k] + size[k] / 2.0);
                // 中心が箱に入る格子。1 つも入らなければ中央の格子
                let a = (((lo - self.origin[k]) / self.cell - 0.5).ceil().max(0.0) as usize).min(self.n[k] - 1);
                let b = ((((hi - self.origin[k]) / self.cell - 0.5).floor()).max(0.0) as usize).min(self.n[k] - 1);
                if a <= b { (a, b) } else { (c(at[k]), c(at[k])) }
            }
        })
    }

    fn cells(&self, at: [f64; 3], size: [f64; 3], pick: impl Fn(u8) -> bool) -> Vec<usize> {
        let s = self.span(at, size);
        let mut v = Vec::new();
        for z in s[2].0..=s[2].1 {
            for y in s[1].0..=s[1].1 {
                for x in s[0].0..=s[0].1 {
                    let i = self.idx(x, y, z);
                    if pick(self.flags[i]) {
                        v.push(i);
                    }
                }
            }
        }
        v
    }
}

/// 設備の箱(中心 x・y、底 z = 0)。向きが 90° なら幅と奥行きを入れ替える
pub fn equipment_boxes(doc: &Document) -> Vec<(ElementId, [f64; 3], [f64; 3])> {
    let mut v: Vec<_> = doc
        .query::<(&ElementId, &Kind, &Transform, &Size)>()
        .iter()
        .filter(|(_, k, _, _)| **k == Kind::Equipment)
        .map(|(i, _, t, s)| {
            let q = (t.rotation_z / std::f64::consts::FRAC_PI_2).round() as i64 % 2 != 0;
            let (w, d) = if q { (s.0[1], s.0[0]) } else { (s.0[0], s.0[1]) };
            (
                *i,
                [t.translation[0], t.translation[1], t.translation[2] + s.0[2] / 2.0],
                [w, d, s.0[2]],
            )
        })
        .collect();
    v.sort_by_key(|x| x.0);
    v
}

/// 格子の作成。領域・境界条件・発熱源がドキュメントになければエラー
pub fn build(doc: &Document) -> Result<Model, String> {
    let (_, d): (_, CfdDomain) = crate::domain(doc).ok_or("解析領域がありません(cfd.domain)")?;
    let n: [usize; 3] = std::array::from_fn(|k| (((d.max[k] - d.min[k]) / d.cell).round() as usize).max(1));
    let len = n[0] * n[1] * n[2];
    if len > MAX_CELLS {
        return Err(format!(
            "格子が {len} 個あります(上限 {MAX_CELLS})。cfd.mesh で間隔を大きくしてください"
        ));
    }
    let mut m = Model {
        origin: d.min,
        cell: d.cell,
        n,
        flags: vec![FLUID; len],
        inlets: vec![],
        outlets: vec![],
        sources: vec![],
        probes: vec![],
    };
    // 設備を障害物にする(中心が箱に入る格子。1 つも入らない小さな設備は中央の 1 格子)
    for (_, c, s) in equipment_boxes(doc) {
        // 領域の外の設備は障害物にしない(格子の端に押し込まれて給排気の口をふさぐ)
        if (0..3).any(|k| c[k] + s[k] / 2.0 < d.min[k] || c[k] - s[k] / 2.0 > d.max[k]) {
            continue;
        }
        for i in m.cells(c, s, |_| true) {
            m.flags[i] = SOLID;
        }
    }
    let mut bcs: Vec<(ElementId, BoundaryCondition)> = doc
        .query::<(&ElementId, &BoundaryCondition)>()
        .iter()
        .map(|(i, b)| (*i, b.clone()))
        .collect();
    bcs.sort_by_key(|b| b.0);
    for (_, b) in bcs {
        let cells = m.cells(b.at, b.size, |f| f == FLUID);
        if cells.is_empty() {
            return Err(format!(
                "境界条件 {} の位置に流体の格子がありません(領域の外か設備の中)",
                b.label
            ));
        }
        let flag = if b.role == "supply" { INLET } else { OUTLET };
        for &i in &cells {
            m.flags[i] = flag;
        }
        let p = Patch {
            cells,
            flow: b.flow / 3600.0,
            temp: b.temp,
            dir: b.dir,
            label: b.label,
        };
        if b.role == "supply" {
            m.inlets.push(p)
        } else {
            m.outlets.push(p)
        }
    }
    if m.inlets.is_empty() {
        return Err("給気の境界条件がありません(cfd.bc)".into());
    }
    if m.outlets.is_empty() {
        return Err("排気の境界条件がありません(cfd.bc)".into());
    }
    // 発熱源: 箱を 1 格子ぶん広げた範囲の流体の格子に分ける
    let mut hs: Vec<(ElementId, HeatSource)> = doc
        .query::<(&ElementId, &HeatSource)>()
        .iter()
        .map(|(i, h)| (*i, h.clone()))
        .collect();
    hs.sort_by_key(|h| h.0);
    for (_, h) in hs {
        let grown = h.size.map(|v| v + 2.0 * d.cell);
        let cells = m.cells(h.at, grown, |f| f == FLUID);
        if !cells.is_empty() {
            m.sources.push((cells, h.kw * 1e3));
        }
    }
    m.probes = doc
        .query::<(&ElementId, &CfdProbe)>()
        .iter()
        .map(|(i, p)| (*i, p.clone()))
        .collect();
    m.probes.sort_by_key(|p| p.0);
    Ok(m)
}

pub struct Run {
    pub result: CfdResult,
    /// プローブごとの履歴(速さ・温度)。`Model::probes` と同じ順
    pub series: Vec<(Vec<f32>, Vec<f32>)>,
    pub diverged: bool,
    /// 格子単位の速さ 1 が何 m/s か
    pub speed_scale: f64,
}

/// 風(LBM)と温度(対流拡散)を `steps` ステップ解く。100 ステップごとに温度を更新して浮力を風に返し、残差を記録する。
/// `progress` は 0〜1 の進み具合
pub fn solve(m: &Model, steps: usize, progress: &dyn Fn(f32)) -> Run {
    let t0 = Instant::now();
    let dx = m.cell;
    let inlet_q = |p: &Patch| p.flow / (p.cells.len() as f64 * dx * dx);
    let u_ref = m.inlets.iter().map(inlet_q).fold(0.5, f64::max);
    let dt = dx * U_LAT / u_ref;
    let scale = u_ref / U_LAT;
    let mut g = Grid::new(m.n);
    g.flags.clone_from(&m.flags);
    for p in &m.inlets {
        let v = inlet_q(p) / scale;
        let nrm = p.dir.iter().map(|x| x * x).sum::<f64>().sqrt().max(1e-9);
        for &i in &p.cells {
            g.vel[i] = std::array::from_fn(|k| (p.dir[k] / nrm * v) as f32);
        }
    }
    let t_in = m.inlets.iter().map(|p| p.temp).sum::<f64>() / m.inlets.len() as f64;
    let mut lbm = Lbm::new(g, 0.52, 0.17);
    let n = m.flags.len();
    let mut temp = vec![t_in as f32; n];
    let mut accel = vec![[0f32; 3]; n];
    let (mut residual, mut series) = (Vec::new(), vec![(Vec::new(), Vec::new()); m.probes.len()]);
    let mut prev = lbm.u.clone();
    let mut diverged = false;
    // 浮力 g β ΔT の加速度を格子単位にする係数
    let a_scale = G * BETA * dt * dt / dx;
    for s in 1..=steps {
        lbm.step(Some(&accel));
        if s % 100 == 0 || s == steps {
            let umax = lbm.umax();
            if !umax.is_finite() || umax > 0.5 {
                diverged = true;
                break;
            }
            thermal(m, &lbm, scale, &mut temp, t_in);
            for (i, a) in accel.iter_mut().enumerate() {
                a[2] = if m.flags[i] == FLUID {
                    (a_scale * (temp[i] as f64 - t_in)) as f32
                } else {
                    0.0
                };
            }
            let (mut d2, mut n2) = (0.0f64, 0.0f64);
            for (a, b) in lbm.u.iter().zip(&prev) {
                for k in 0..3 {
                    d2 += ((a[k] - b[k]) as f64).powi(2);
                    n2 += (a[k] as f64).powi(2);
                }
            }
            prev.clone_from(&lbm.u);
            residual.push((d2 / n2.max(1e-30)).sqrt() as f32);
            for (k, (_, p)) in m.probes.iter().enumerate() {
                let c = cell_of(m, p.at);
                let sp = c.map_or(0.0, |c| speed(&lbm.u[c]) * scale as f32);
                series[k].0.push(sp);
                series[k].1.push(c.map_or(f32::NAN, |c| temp[c]));
            }
            progress(s as f32 / steps as f32);
        }
    }
    // 最後にもう一度、温度を十分に収束させる
    thermal_sweeps(m, &lbm, scale, &mut temp, t_in, 400);
    let sc = scale as f32;
    let r3 = |x: f32| (x * 1000.0).round() / 1000.0;
    let converged = residual.last().is_some_and(|r| *r < 1e-3) && !diverged;
    Run {
        result: CfdResult {
            n: m.n,
            origin: m.origin,
            cell: m.cell,
            flags: m.flags.clone(),
            u: lbm.u.iter().map(|u| r3(u[0] * sc)).collect(),
            v: lbm.u.iter().map(|u| r3(u[1] * sc)).collect(),
            w: lbm.u.iter().map(|u| r3(u[2] * sc)).collect(),
            temp: temp.iter().map(|t| r3(*t)).collect(),
            residual,
            steps: lbm.steps,
            seconds: t0.elapsed().as_secs_f64(),
            converged,
            physical_s: lbm.steps as f64 * dt,
        },
        series,
        diverged,
        speed_scale: scale,
    }
}

fn speed(u: &[f32; 3]) -> f32 {
    (u[0] * u[0] + u[1] * u[1] + u[2] * u[2]).sqrt()
}

fn cell_of(m: &Model, p: [f64; 3]) -> Option<usize> {
    let mut c = [0usize; 3];
    for k in 0..3 {
        let f = ((p[k] - m.origin[k]) / m.cell).floor();
        if f < 0.0 || f >= m.n[k] as f64 {
            return None;
        }
        c[k] = f as usize;
    }
    Some(m.idx(c[0], c[1], c[2]))
}

fn thermal(m: &Model, lbm: &Lbm, scale: f64, temp: &mut [f32], t_in: f64) {
    thermal_sweeps(m, lbm, scale, temp, t_in, 40);
}

/// 温度の定常の対流拡散(風上差分、Gauss–Seidel)。流入は給気温度に固定、流出は上流の値、壁・設備は断熱
fn thermal_sweeps(m: &Model, lbm: &Lbm, scale: f64, temp: &mut [f32], t_in: f64, sweeps: usize) {
    let [nx, ny, nz] = m.n;
    let dx = m.cell;
    for p in &m.inlets {
        for &i in &p.cells {
            temp[i] = p.temp as f32;
        }
    }
    let mut q = vec![0f64; temp.len()];
    for (cells, w) in &m.sources {
        for &i in cells {
            q[i] += w / cells.len() as f64 / RHO_CP;
        }
    }
    let _ = t_in;
    let nb: [[i32; 3]; 6] = [[1, 0, 0], [-1, 0, 0], [0, 1, 0], [0, -1, 0], [0, 0, 1], [0, 0, -1]];
    for sweep in 0..sweeps {
        let rev = sweep % 2 == 1;
        for k in 0..nx * ny * nz {
            let c = if rev { nx * ny * nz - 1 - k } else { k };
            if m.flags[c] != FLUID {
                continue;
            }
            let (x, y, z) = (c % nx, (c / nx) % ny, c / (nx * ny));
            let (mut sa, mut sat) = (0.0f64, 0.0f64);
            for d in nb {
                let (px, py, pz) = (x as i32 + d[0], y as i32 + d[1], z as i32 + d[2]);
                if px < 0 || py < 0 || pz < 0 || px >= nx as i32 || py >= ny as i32 || pz >= nz as i32 {
                    continue;
                }
                let j = (pz as usize * ny + py as usize) * nx + px as usize;
                if m.flags[j] == SOLID {
                    continue;
                }
                // 面を外へ通る流量(m³/s)
                let un = ((lbm.u[c][0] + lbm.u[j][0]) * d[0] as f32
                    + (lbm.u[c][1] + lbm.u[j][1]) * d[1] as f32
                    + (lbm.u[c][2] + lbm.u[j][2]) * d[2] as f32) as f64
                    / 2.0
                    * scale;
                let f = un * dx * dx;
                // 実効の拡散係数(m²/s)。分子拡散(2e-5)ではなく室内の乱れによる混合の目安。風が弱い所(盤の周りの淀み)で温度が現実離れしないように下限を持つ
                let kappa = 0.05 + 0.05 * speed(&lbm.u[c]) as f64 * scale * dx;
                let a = kappa * dx + (-f).max(0.0);
                sa += a;
                sat += a * temp[j] as f64;
            }
            if sa > 0.0 {
                temp[c] = ((sat + q[c]) / sa) as f32;
            }
        }
        // 流出の格子は隣(流体)の平均
        for p in &m.outlets {
            for &i in &p.cells {
                let (x, y, z) = (i % nx, (i / nx) % ny, i / (nx * ny));
                let (mut s, mut n) = (0.0, 0.0);
                for d in nb {
                    let (px, py, pz) = (x as i32 + d[0], y as i32 + d[1], z as i32 + d[2]);
                    if px < 0 || py < 0 || pz < 0 || px >= nx as i32 || py >= ny as i32 || pz >= nz as i32 {
                        continue;
                    }
                    let j = (pz as usize * ny + py as usize) * nx + px as usize;
                    if m.flags[j] == FLUID {
                        s += temp[j];
                        n += 1.0;
                    }
                }
                if n > 0.0 {
                    temp[i] = s / n;
                }
            }
        }
    }
}
