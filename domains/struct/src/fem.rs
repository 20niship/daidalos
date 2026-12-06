//! 3D 骨組の剛性マトリクス法(1 節点 6 自由度、部材は Euler-Bernoulli 梁)。純粋な数値計算で、ドキュメントを知らない。部材端力は `f = K u − fe`(節点が部材に及ぼす力)。

pub type V3 = [f64; 3];

#[derive(Clone, Debug)]
pub struct Member {
    pub i: usize,
    pub j: usize,
    pub a: f64,
    /// 局所 y まわりの断面二次モーメント(局所 z 方向の曲げ)。梁・柱では強軸
    pub iy: f64,
    /// 局所 z まわり(局所 y 方向の曲げ)
    pub iz: f64,
    pub jt: f64,
    pub e: f64,
    pub g: f64,
    /// 端部のピン(曲げを伝えない)。ねじりは伝える
    pub pin_i: bool,
    pub pin_j: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Model {
    pub nodes: Vec<V3>,
    pub members: Vec<Member>,
    /// 支持する節点と、拘束する自由度(ux uy uz rx ry rz)
    pub supports: Vec<(usize, [bool; 6])>,
}

/// 荷重ケース。`q` は部材ごとの等分布荷重(全体座標、N/m)、`nodal` は節点荷重(N・N·m)
#[derive(Clone, Debug, Default)]
pub struct Case {
    pub q: Vec<V3>,
    pub nodal: Vec<(usize, [f64; 6])>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MemOut {
    /// 部材端力(局所 12 成分)
    pub f: [f64; 12],
    /// 部材端変位(局所 12 成分。ピンで解放した回転も含む)
    pub u: [f64; 12],
}

#[derive(Clone, Debug)]
pub struct CaseOut {
    pub disp: Vec<[f64; 6]>,
    pub members: Vec<MemOut>,
    /// 支持反力(全体座標)
    pub reactions: Vec<(usize, [f64; 6])>,
}

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn norm(a: V3) -> f64 {
    (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt()
}
fn unit(a: V3) -> V3 {
    let n = norm(a);
    [a[0] / n, a[1] / n, a[2] / n]
}

/// 局所軸(行 = x̂, ŷ, ẑ)。水平な部材は ẑ が上向き、鉛直な部材は ŷ = 全体 Y・ẑ = 全体 −X
pub fn axes(p0: V3, p1: V3) -> [V3; 3] {
    let x = unit(sub(p1, p0));
    let y = if x[0].abs() < 1e-9 && x[1].abs() < 1e-9 {
        [0.0, 1.0, 0.0]
    } else {
        unit(cross([0.0, 0.0, 1.0], x))
    };
    [x, y, cross(x, y)]
}

/// 12 成分のベクトルを全体 → 局所
pub fn to_local(r: &[V3; 3], v: &[f64; 12]) -> [f64; 12] {
    let mut o = [0.0; 12];
    for b in 0..4 {
        for (k, row) in r.iter().enumerate() {
            o[3 * b + k] = row[0] * v[3 * b] + row[1] * v[3 * b + 1] + row[2] * v[3 * b + 2];
        }
    }
    o
}

/// 局所 → 全体
pub fn to_global(r: &[V3; 3], v: &[f64; 12]) -> [f64; 12] {
    let mut o = [0.0; 12];
    for b in 0..4 {
        for c in 0..3 {
            o[3 * b + c] = r[0][c] * v[3 * b] + r[1][c] * v[3 * b + 1] + r[2][c] * v[3 * b + 2];
        }
    }
    o
}

type M12 = [[f64; 12]; 12];

/// 局所剛性マトリクス
pub fn k_local(m: &Member, l: f64) -> M12 {
    let mut k = [[0.0; 12]; 12];
    let ea = m.e * m.a / l;
    let gj = m.g * m.jt / l;
    k[0][0] = ea;
    k[6][6] = ea;
    k[0][6] = -ea;
    k[6][0] = -ea;
    k[3][3] = gj;
    k[9][9] = gj;
    k[3][9] = -gj;
    k[9][3] = -gj;
    // (dof 順, 符号)。x-y 面は (v1, θz1, v2, θz2)、x-z 面は (w1, θy1, w2, θy2)
    let bend = |k: &mut M12, d: [usize; 4], ei: f64, s: f64| {
        let (a, b, c) = (ei / l.powi(3), l, 1.0);
        let t = [
            [12.0, 6.0 * b * s, -12.0, 6.0 * b * s],
            [6.0 * b * s, 4.0 * b * b, -6.0 * b * s, 2.0 * b * b],
            [-12.0, -6.0 * b * s, 12.0, -6.0 * b * s],
            [6.0 * b * s, 2.0 * b * b, -6.0 * b * s, 4.0 * b * b],
        ];
        for p in 0..4 {
            for q in 0..4 {
                k[d[p]][d[q]] += a * c * t[p][q];
            }
        }
    };
    bend(&mut k, [1, 5, 7, 11], m.e * m.iz, 1.0);
    bend(&mut k, [2, 4, 8, 10], m.e * m.iy, -1.0);
    k
}

/// 等分布荷重(局所、N/m)の等価節点荷重
pub fn fe_local(q: V3, l: f64) -> [f64; 12] {
    let (h, m) = (l / 2.0, l * l / 12.0);
    [
        q[0] * h,
        q[1] * h,
        q[2] * h,
        0.0,
        -q[2] * m,
        q[1] * m,
        q[0] * h,
        q[1] * h,
        q[2] * h,
        0.0,
        q[2] * m,
        -q[1] * m,
    ]
}

/// `a x = b` を解く(`a` は n×n、`b` は n×m の行優先)。特異なら `None`
pub fn lu_solve(mut a: Vec<f64>, mut b: Vec<f64>, n: usize, m: usize) -> Option<Vec<f64>> {
    let scale = a.iter().fold(0.0f64, |s, v| s.max(v.abs())).max(1e-300);
    for c in 0..n {
        let p = (c..n).max_by(|&x, &y| a[x * n + c].abs().total_cmp(&a[y * n + c].abs()))?;
        if a[p * n + c].abs() < 1e-14 * scale {
            return None;
        }
        if p != c {
            for k in 0..n {
                a.swap(p * n + k, c * n + k);
            }
            for k in 0..m {
                b.swap(p * m + k, c * m + k);
            }
        }
        let d = a[c * n + c];
        for r in c + 1..n {
            let f = a[r * n + c] / d;
            if f == 0.0 {
                continue;
            }
            for k in c..n {
                a[r * n + k] -= f * a[c * n + k];
            }
            for k in 0..m {
                b[r * m + k] -= f * b[c * m + k];
            }
        }
    }
    for c in (0..n).rev() {
        for k in 0..m {
            let mut s = b[c * m + k];
            for j in c + 1..n {
                s -= a[c * n + j] * b[j * m + k];
            }
            b[c * m + k] = s / a[c * n + c];
        }
    }
    Some(b)
}

fn released(m: &Member) -> Vec<usize> {
    let mut r = Vec::new();
    if m.pin_i {
        r.extend([4, 5]);
    }
    if m.pin_j {
        r.extend([10, 11]);
    }
    r
}

/// 解放した自由度を静的縮約した (K', fe')。解放した行・列は 0
fn condense(k: &M12, fe: &[f64; 12], r: &[usize]) -> Option<(M12, [f64; 12])> {
    if r.is_empty() {
        return Some((*k, *fe));
    }
    let c: Vec<usize> = (0..12).filter(|i| !r.contains(i)).collect();
    let n = r.len();
    let krr: Vec<f64> = r.iter().flat_map(|&i| r.iter().map(move |&j| k[i][j])).collect();
    // [Krc | fe_r] を Krr で解く
    let mut rhs = Vec::new();
    for &i in r {
        rhs.extend(c.iter().map(|&j| k[i][j]));
        rhs.push(fe[i]);
    }
    let x = lu_solve(krr, rhs, n, c.len() + 1)?;
    let mut ko = [[0.0; 12]; 12];
    let mut fo = [0.0; 12];
    for (ci, &i) in c.iter().enumerate() {
        for (cj, &j) in c.iter().enumerate() {
            let s: f64 = (0..n).map(|p| k[i][r[p]] * x[p * (c.len() + 1) + cj]).sum();
            ko[i][j] = k[i][j] - s;
        }
        let s: f64 = (0..n).map(|p| k[i][r[p]] * x[p * (c.len() + 1) + c.len()]).sum();
        fo[i] = fe[i] - s;
        let _ = ci;
    }
    Some((ko, fo))
}

struct Prep {
    l: f64,
    r: [V3; 3],
    k: M12,
    kc: M12,
    rel: Vec<usize>,
}

fn matvec(k: &M12, u: &[f64; 12]) -> [f64; 12] {
    let mut o = [0.0; 12];
    for i in 0..12 {
        o[i] = (0..12).map(|j| k[i][j] * u[j]).sum();
    }
    o
}

pub fn solve(model: &Model, cases: &[Case]) -> Result<Vec<CaseOut>, String> {
    let nn = model.nodes.len();
    let nd = 6 * nn;
    // 拘束
    let mut fixed = vec![false; nd];
    for (n, f) in &model.supports {
        for k in 0..6 {
            fixed[6 * n + k] |= f[k];
        }
    }
    let free: Vec<usize> = (0..nd).filter(|d| !fixed[*d]).collect();
    let mut pos = vec![usize::MAX; nd];
    for (i, d) in free.iter().enumerate() {
        pos[*d] = i;
    }
    let nf = free.len();
    let mut prep = Vec::new();
    for m in &model.members {
        let (p0, p1) = (model.nodes[m.i], model.nodes[m.j]);
        let l = norm(sub(p1, p0));
        if l < 1e-9 {
            return Err("長さ 0 の部材があります".into());
        }
        let k = k_local(m, l);
        let rel = released(m);
        let (kc, _) =
            condense(&k, &[0.0; 12], &rel).ok_or("ピン端の縮約に失敗しました(部材の両端がピンでねじれ・曲げが不定)")?;
        prep.push(Prep {
            l,
            r: axes(p0, p1),
            k,
            kc,
            rel,
        });
    }
    // 全体剛性(縮約後)
    let mut kg = vec![0.0; nf * nf];
    let dofs = |m: &Member| -> [usize; 12] {
        let mut d = [0; 12];
        for k in 0..6 {
            d[k] = 6 * m.i + k;
            d[6 + k] = 6 * m.j + k;
        }
        d
    };
    for (m, p) in model.members.iter().zip(&prep) {
        // Kg = Tᵀ Kc T を、T の列ごとに作る
        let d = dofs(m);
        let mut kt = [[0.0; 12]; 12];
        for c in 0..12 {
            let mut e = [0.0; 12];
            e[c] = 1.0;
            let col = matvec(&p.kc, &to_local(&p.r, &e));
            let g = to_global(&p.r, &col);
            for rw in 0..12 {
                kt[rw][c] = g[rw];
            }
        }
        for a in 0..12 {
            if pos[d[a]] == usize::MAX {
                continue;
            }
            for b in 0..12 {
                if pos[d[b]] != usize::MAX {
                    kg[pos[d[a]] * nf + pos[d[b]]] += kt[a][b];
                }
            }
        }
    }
    // 回転の自由度に微小なばね(ピン接合だけが集まる節点の不定を避ける)
    let maxd = (0..nf).map(|i| kg[i * nf + i]).fold(0.0, f64::max);
    for (i, d) in free.iter().enumerate() {
        if d % 6 >= 3 {
            kg[i * nf + i] += 1e-12 * maxd;
        }
    }
    // 荷重
    let nc = cases.len();
    let mut rhs = vec![0.0; nf * nc.max(1)];
    let mut fe_all: Vec<Vec<[f64; 12]>> = Vec::new();
    for (ci, c) in cases.iter().enumerate() {
        let mut fes = Vec::new();
        for (mi, (m, p)) in model.members.iter().zip(&prep).enumerate() {
            let q = c.q.get(mi).copied().unwrap_or([0.0; 3]);
            let ql = [
                p.r[0][0] * q[0] + p.r[0][1] * q[1] + p.r[0][2] * q[2],
                p.r[1][0] * q[0] + p.r[1][1] * q[1] + p.r[1][2] * q[2],
                p.r[2][0] * q[0] + p.r[2][1] * q[1] + p.r[2][2] * q[2],
            ];
            let fe = fe_local(ql, p.l);
            let (_, fec) = condense(&p.k, &fe, &p.rel).ok_or("縮約に失敗しました")?;
            let g = to_global(&p.r, &fec);
            let d = dofs(m);
            for a in 0..12 {
                if pos[d[a]] != usize::MAX {
                    rhs[pos[d[a]] * nc + ci] += g[a];
                }
            }
            fes.push(fe);
        }
        for (n, f) in &c.nodal {
            for k in 0..6 {
                if pos[6 * n + k] != usize::MAX {
                    rhs[pos[6 * n + k] * nc + ci] += f[k];
                }
            }
        }
        fe_all.push(fes);
    }
    let x = if nf == 0 {
        Vec::new()
    } else {
        lu_solve(kg, rhs, nf, nc).ok_or("骨組が不安定です(機構になっている。支持か接合を確かめてください)")?
    };
    let mut out = Vec::new();
    for ci in 0..nc {
        let mut disp = vec![[0.0; 6]; nn];
        for (i, d) in free.iter().enumerate() {
            disp[d / 6][d % 6] = x[i * nc + ci];
        }
        if disp.iter().flatten().any(|v| v.abs() > 1e3) {
            return Err("骨組が不安定です(変位が大きすぎる。機構の可能性)".into());
        }
        let mut mem = Vec::new();
        let mut react = vec![[0.0; 6]; nn];
        for (mi, (m, p)) in model.members.iter().zip(&prep).enumerate() {
            let mut ug = [0.0; 12];
            ug[..6].copy_from_slice(&disp[m.i]);
            ug[6..].copy_from_slice(&disp[m.j]);
            let mut u = to_local(&p.r, &ug);
            let fe = fe_all[ci][mi];
            if !p.rel.is_empty() {
                // 解放した自由度: u_r = Krr⁻¹ (fe_r − Krc u_c)
                let c: Vec<usize> = (0..12).filter(|i| !p.rel.contains(i)).collect();
                let krr: Vec<f64> = p
                    .rel
                    .iter()
                    .flat_map(|&i| p.rel.iter().map(move |&j| p.k[i][j]))
                    .collect();
                let b: Vec<f64> = p
                    .rel
                    .iter()
                    .map(|&i| fe[i] - c.iter().map(|&j| p.k[i][j] * u[j]).sum::<f64>())
                    .collect();
                let ur = lu_solve(krr, b, p.rel.len(), 1).ok_or("ピン端の回転を戻せません")?;
                for (k, &i) in p.rel.iter().enumerate() {
                    u[i] = ur[k];
                }
            }
            let ku = matvec(&p.k, &u);
            let mut f = [0.0; 12];
            for i in 0..12 {
                f[i] = ku[i] - fe[i];
            }
            let fg = to_global(&p.r, &f);
            for k in 0..6 {
                react[m.i][k] += fg[k];
                react[m.j][k] += fg[6 + k];
            }
            mem.push(MemOut { f, u });
        }
        let mut reactions = Vec::new();
        for (n, fl) in &model.supports {
            let mut r = react[*n];
            for (k, on) in fl.iter().enumerate() {
                if !on {
                    r[k] = 0.0;
                }
            }
            // 節点荷重が支持点にあるときは差し引く
            for (cn, f) in &cases[ci].nodal {
                if cn == n {
                    for k in 0..6 {
                        if fl[k] {
                            r[k] -= f[k];
                        }
                    }
                }
            }
            reactions.push((*n, r));
        }
        out.push(CaseOut {
            disp,
            members: mem,
            reactions,
        });
    }
    Ok(out)
}

/// 部材の断面力の分布の 1 点。`n` は引張が正、`ms` は強軸まわりの曲げ(下側が引張になる向きが正 = 「正の曲げ」)、
/// `mw` は弱軸まわり、`vy` `vz` はせん断力、`dy` `dz` は弦(両端を結ぶ線)からのたわみ(m)
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Station {
    pub x: f64,
    pub n: f64,
    pub vy: f64,
    pub vz: f64,
    pub ms: f64,
    pub mw: f64,
    pub dy: f64,
    pub dz: f64,
}

/// 部材の断面力とたわみを `n` 分割で出す。`q` は局所の等分布荷重(N/m)
pub fn stations(m: &Member, l: f64, out: &MemOut, q: V3, n: usize) -> Vec<Station> {
    let (f, u) = (&out.f, &out.u);
    (0..=n)
        .map(|i| {
            let x = l * i as f64 / n as f64;
            let xi = x / l;
            // Hermite(端の変位と回転)+ 両端固定の荷重項。たわみ角 w' は z 面で −θy、y 面で +θz
            let h = |w1: f64, s1: f64, w2: f64, s2: f64| {
                w1 * (1.0 - 3.0 * xi * xi + 2.0 * xi.powi(3))
                    + s1 * l * (xi - 2.0 * xi * xi + xi.powi(3))
                    + w2 * (3.0 * xi * xi - 2.0 * xi.powi(3))
                    + s2 * l * (xi.powi(3) - xi * xi)
            };
            let chord = |a: f64, b: f64| a + (b - a) * xi;
            let part = |qq: f64, ei: f64| qq * x * x * (l - x) * (l - x) / (24.0 * ei);
            let dy = h(u[1], u[5], u[7], u[11]) + part(q[1], m.e * m.iz) - chord(u[1], u[7]);
            let dz = h(u[2], -u[4], u[8], -u[10]) + part(q[2], m.e * m.iy) - chord(u[2], u[8]);
            Station {
                x,
                n: -f[0] - q[0] * x,
                vy: -f[1] - q[1] * x,
                vz: -f[2] - q[2] * x,
                ms: f[4] + x * f[2] + q[2] * x * x / 2.0,
                mw: -f[5] + x * f[1] + q[1] * x * x / 2.0,
                dy,
                dz,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const E: f64 = 205e9;

    fn mem(i: usize, j: usize, a: f64, iy: f64, iz: f64) -> Member {
        Member {
            i,
            j,
            a,
            iy,
            iz,
            jt: 1e-6,
            e: E,
            g: 79e9,
            pin_i: false,
            pin_j: false,
        }
    }

    fn fix() -> [bool; 6] {
        [true; 6]
    }

    #[test]
    fn 片持ち梁は_pl3_3ei_と_pl2_2ei_に一致する() {
        let (l, p, i) = (3.0, 10e3, 1.0e-4);
        let m = Model {
            nodes: vec![[0.0, 0.0, 0.0], [l, 0.0, 0.0]],
            members: vec![mem(0, 1, 1e-2, i, i)],
            supports: vec![(0, fix())],
        };
        let c = Case {
            q: vec![[0.0; 3]],
            nodal: vec![(1, [0.0, 0.0, -p, 0.0, 0.0, 0.0])],
        };
        let r = &solve(&m, &[c]).unwrap()[0];
        let d = r.disp[1];
        assert!((d[2] + p * l.powi(3) / (3.0 * E * i)).abs() < 1e-9 * 4.39e-3, "{d:?}");
        // たわみ角は θy = −dw/dx。下向きの荷重で先端は +θy(x から z の向きに回る)
        assert!((d[4] - p * l * l / (2.0 * E * i)).abs() < 1e-9 * 2.2e-3, "{d:?}");
        // 根元の反力モーメント = P L(強軸まわり: 上向きの正の曲げ = 負)、反力 = P
        assert!((r.reactions[0].1[2] - p).abs() < 1e-2);
        let st = stations(&m.members[0], l, &r.members[0], [0.0; 3], 4);
        assert!((st[0].ms + p * l).abs() < 1e-2, "{:?}", st[0]);
        assert!(st[4].ms.abs() < 1e-2);
        assert!((st[2].vz + p).abs() < 1e-2);
    }

    #[test]
    fn 単純梁の等分布荷重は_5wl4_384ei_と_wl2_8() {
        let (l, w, i) = (6.0, 12e3, 5.0e-4);
        let mut b = mem(0, 1, 1e-2, i, i);
        b.pin_i = true;
        b.pin_j = true;
        // 支持: 左は 3 方向、右は上下方向だけ(材軸方向の拘束は左だけ)+ ねじり・面外
        let sup = |x: bool| [x, true, true, true, false, false];
        let m = Model {
            nodes: vec![[0.0, 0.0, 0.0], [l, 0.0, 0.0]],
            members: vec![b],
            supports: vec![(0, sup(true)), (1, sup(false))],
        };
        let c = Case {
            q: vec![[0.0, 0.0, -w]],
            nodal: vec![],
        };
        let r = &solve(&m, &[c]).unwrap()[0];
        let st = stations(&m.members[0], l, &r.members[0], [0.0, 0.0, -w], 2);
        assert!(
            (st[1].ms - w * l * l / 8.0).abs() / (w * l * l / 8.0) < 1e-9,
            "{:?}",
            st[1]
        );
        let d = 5.0 * w * l.powi(4) / (384.0 * E * i);
        assert!((st[1].dz + d).abs() / d < 1e-9, "{} {d}", st[1].dz);
        assert!(st[0].ms.abs() < 1e-6 && st[2].ms.abs() < 1e-6);
        // 反力の合計 = 荷重
        let rz: f64 = r.reactions.iter().map(|x| x.1[2]).sum();
        assert!((rz - w * l).abs() < 1e-6, "{rz}");
    }

    #[test]
    fn 両端固定梁の端部モーメントは_wl2_12() {
        let (l, w, i) = (5.0, 8e3, 3.0e-4);
        let m = Model {
            nodes: vec![[0.0, 0.0, 0.0], [l, 0.0, 0.0]],
            members: vec![mem(0, 1, 1e-2, i, i)],
            supports: vec![(0, fix()), (1, fix())],
        };
        let c = Case {
            q: vec![[0.0, 0.0, -w]],
            nodal: vec![],
        };
        let r = &solve(&m, &[c]).unwrap()[0];
        let st = stations(&m.members[0], l, &r.members[0], [0.0, 0.0, -w], 2);
        assert!((st[0].ms + w * l * l / 12.0).abs() < 1e-6, "{:?}", st[0]);
        assert!((st[1].ms - w * l * l / 24.0).abs() < 1e-6, "{:?}", st[1]);
        // 固定端どうしでは弦からのたわみ = 荷重項のみ = wl⁴/(384EI)
        assert!((st[1].dz + w * l.powi(4) / (384.0 * E * i)).abs() < 1e-12);
    }

    #[test]
    fn 門形ラーメンの水平変位は理論解に一致する() {
        // 柱脚固定。梁の曲げ剛性比 k = (Ib/L)/(Ic/h)。δ = H h² (4a+b) / (24 a (a+b)), a = EIc/h, b = 6EIb/L
        let (h, l) = (4.0, 6.0);
        let (ic, ib) = (4.0e-4, 8.0e-4);
        let hload = 20e3;
        // X 方向の水平力。柱の強軸(局所 z = −X)まわりに曲げる = 局所 iy
        let m = Model {
            nodes: vec![[0.0, 0.0, 0.0], [0.0, 0.0, h], [l, 0.0, h], [l, 0.0, 0.0]],
            members: vec![mem(0, 1, 1e3, ic, ic), mem(1, 2, 1e3, ib, ib), mem(3, 2, 1e3, ic, ic)],
            supports: vec![(0, fix()), (3, fix())],
        };
        let c = Case {
            q: vec![[0.0; 3]; 3],
            nodal: vec![(1, [hload, 0.0, 0.0, 0.0, 0.0, 0.0])],
        };
        let r = &solve(&m, &[c]).unwrap()[0];
        let (a, b) = (E * ic / h, 6.0 * E * ib / l);
        let want = hload * h * h * (4.0 * a + b) / (24.0 * a * (a + b));
        let got = r.disp[1][0];
        assert!((got - want).abs() / want < 1e-5, "{got} vs {want}");
        // 柱脚の水平反力は H/2 ずつ
        for (_, rx) in &r.reactions {
            assert!((rx[0] + hload / 2.0).abs() < 1.0, "{rx:?}");
        }
    }

    #[test]
    fn トラス部材の軸力と伸び() {
        let (l, p, a) = (4.0, 50e3, 8e-4);
        let mut bar = mem(0, 1, a, 1e-9, 1e-9);
        bar.pin_i = true;
        bar.pin_j = true;
        let m = Model {
            nodes: vec![[0.0, 0.0, 0.0], [0.0, 0.0, l]],
            members: vec![bar],
            supports: vec![(0, fix()), (1, [true, true, false, false, false, false])],
        };
        let c = Case {
            q: vec![[0.0; 3]],
            nodal: vec![(1, [0.0, 0.0, p, 0.0, 0.0, 0.0])],
        };
        let r = &solve(&m, &[c]).unwrap()[0];
        assert!((r.disp[1][2] - p * l / (E * a)).abs() < 1e-12);
        let st = stations(&m.members[0], l, &r.members[0], [0.0; 3], 2);
        assert!((st[1].n - p).abs() < 1e-6, "{:?}", st[1]);
    }

    #[test]
    fn 機構はエラーになる() {
        let mut bar = mem(0, 1, 1e-2, 1e-4, 1e-4);
        bar.pin_i = true;
        bar.pin_j = true;
        let m = Model {
            nodes: vec![[0.0, 0.0, 0.0], [4.0, 0.0, 0.0]],
            members: vec![bar],
            supports: vec![(0, [true, true, true, false, false, false])],
        };
        let c = Case {
            q: vec![[0.0, 0.0, -1e3]],
            nodal: vec![],
        };
        assert!(solve(&m, &[c]).is_err());
    }
}
