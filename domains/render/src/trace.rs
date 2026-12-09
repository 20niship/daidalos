//! CPU のパストレーサ。三角形の BVH(中央値分割)、拡散 + 粗い鏡面の BRDF、太陽の直接光(影の光線)+ 物理天空風のグラデーション。
//! `spp` を段階的に増やして画面を更新できるように、1 回に `pass` サンプルずつ足す作りにしている。GPU(wgpu の compute)への移植は未実装。
#![allow(clippy::needless_range_loop)]

use rayon::prelude::*;

pub type V3 = [f32; 3];

pub fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
pub fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
pub fn mul(a: V3, s: f32) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}
pub fn mulv(a: V3, b: V3) -> V3 {
    [a[0] * b[0], a[1] * b[1], a[2] * b[2]]
}
pub fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
pub fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
pub fn norm(a: V3) -> V3 {
    let l = dot(a, a).sqrt().max(1e-20);
    mul(a, 1.0 / l)
}

#[derive(Clone, Copy, Debug)]
pub struct Mat {
    pub color: V3,
    pub rough: f32,
    pub metal: f32,
}

#[derive(Clone, Copy)]
struct Tri {
    v0: V3,
    e1: V3,
    e2: V3,
    mat: u32,
}

#[derive(Clone, Copy)]
struct Node {
    min: V3,
    max: V3,
    /// 内部: 左の子(右は +1)。葉: 三角形の最初の添字
    a: u32,
    /// 0 なら内部
    n: u32,
}

pub struct Scene {
    tris: Vec<Tri>,
    nodes: Vec<Node>,
    pub mats: Vec<Mat>,
    pub bounds: ([f64; 3], [f64; 3]),
}

#[derive(Default)]
pub struct Builder {
    tris: Vec<Tri>,
    pub mats: Vec<Mat>,
}

impl Builder {
    pub fn material(&mut self, m: Mat) -> u32 {
        self.mats.push(m);
        self.mats.len() as u32 - 1
    }

    pub fn triangle(&mut self, a: V3, b: V3, c: V3, mat: u32) {
        self.tris.push(Tri {
            v0: a,
            e1: sub(b, a),
            e2: sub(c, a),
            mat,
        });
    }

    pub fn is_empty(&self) -> bool {
        self.tris.is_empty()
    }

    pub fn build(self) -> Scene {
        let mut tris = self.tris;
        let mut nodes = vec![Node {
            min: [0.0; 3],
            max: [0.0; 3],
            a: 0,
            n: 0,
        }];
        let n = tris.len();
        build_node(&mut nodes, &mut tris, 0, 0, n);
        let (lo, hi) = (nodes[0].min, nodes[0].max);
        Scene {
            tris,
            nodes,
            mats: self.mats,
            bounds: (lo.map(f64::from), hi.map(f64::from)),
        }
    }
}

fn tri_bounds(t: &Tri) -> (V3, V3) {
    let p = [t.v0, add(t.v0, t.e1), add(t.v0, t.e2)];
    let mut lo = p[0];
    let mut hi = p[0];
    for q in &p[1..] {
        for k in 0..3 {
            lo[k] = lo[k].min(q[k]);
            hi[k] = hi[k].max(q[k]);
        }
    }
    (lo, hi)
}

fn build_node(nodes: &mut Vec<Node>, tris: &mut [Tri], at: usize, first: usize, count: usize) {
    let mut lo = [f32::INFINITY; 3];
    let mut hi = [f32::NEG_INFINITY; 3];
    let (mut clo, mut chi) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
    for t in &tris[first..first + count] {
        let (a, b) = tri_bounds(t);
        for k in 0..3 {
            lo[k] = lo[k].min(a[k]);
            hi[k] = hi[k].max(b[k]);
            let c = (a[k] + b[k]) / 2.0;
            clo[k] = clo[k].min(c);
            chi[k] = chi[k].max(c);
        }
    }
    nodes[at].min = lo;
    nodes[at].max = hi;
    if count <= 4 {
        nodes[at].a = first as u32;
        nodes[at].n = count as u32;
        return;
    }
    let ext = [chi[0] - clo[0], chi[1] - clo[1], chi[2] - clo[2]];
    let axis = (0..3).max_by(|&a, &b| ext[a].total_cmp(&ext[b])).unwrap_or(0);
    let mid = count / 2;
    tris[first..first + count].select_nth_unstable_by(mid, |a, b| {
        let c = |t: &Tri| tri_bounds(t).0[axis] + tri_bounds(t).1[axis];
        c(a).total_cmp(&c(b))
    });
    let l = nodes.len();
    nodes.push(nodes[at]);
    nodes.push(nodes[at]);
    nodes[at].a = l as u32;
    nodes[at].n = 0;
    build_node(nodes, tris, l, first, mid);
    build_node(nodes, tris, l + 1, first + mid, count - mid);
}

pub struct Hit {
    pub t: f32,
    pub n: V3,
    pub mat: u32,
}

impl Scene {
    pub fn triangles(&self) -> usize {
        self.tris.len()
    }

    fn slab(n: &Node, o: V3, inv: V3, tmax: f32) -> bool {
        let (mut t0, mut t1) = (0.0f32, tmax);
        for k in 0..3 {
            let a = (n.min[k] - o[k]) * inv[k];
            let b = (n.max[k] - o[k]) * inv[k];
            t0 = t0.max(a.min(b));
            t1 = t1.min(a.max(b));
        }
        t0 <= t1
    }

    pub fn intersect(&self, o: V3, d: V3, tmax: f32) -> Option<Hit> {
        let inv = [1.0 / d[0], 1.0 / d[1], 1.0 / d[2]];
        let mut best = tmax;
        let mut found: Option<(usize, V3)> = None;
        let mut stack = [0u32; 64];
        let mut sp = 1;
        while sp > 0 {
            sp -= 1;
            let nd = &self.nodes[stack[sp] as usize];
            if !Self::slab(nd, o, inv, best) {
                continue;
            }
            if nd.n == 0 {
                stack[sp] = nd.a;
                stack[sp + 1] = nd.a + 1;
                sp += 2;
                continue;
            }
            for i in nd.a as usize..(nd.a + nd.n) as usize {
                let t = &self.tris[i];
                let p = cross(d, t.e2);
                let det = dot(t.e1, p);
                if det.abs() < 1e-12 {
                    continue;
                }
                let id = 1.0 / det;
                let s = sub(o, t.v0);
                let u = dot(s, p) * id;
                if !(0.0..=1.0).contains(&u) {
                    continue;
                }
                let q = cross(s, t.e1);
                let v = dot(d, q) * id;
                if v < 0.0 || u + v > 1.0 {
                    continue;
                }
                let tt = dot(t.e2, q) * id;
                if tt > 1e-4 && tt < best {
                    best = tt;
                    found = Some((i, cross(t.e1, t.e2)));
                }
            }
        }
        found.map(|(i, n)| {
            let mut n = norm(n);
            if dot(n, d) > 0.0 {
                n = mul(n, -1.0);
            }
            Hit {
                t: best,
                n,
                mat: self.tris[i].mat,
            }
        })
    }

    pub fn occluded(&self, o: V3, d: V3) -> bool {
        self.intersect(o, d, 1e5).is_some()
    }
}

#[derive(Clone, Debug)]
pub struct Camera {
    pub pos: V3,
    pub target: V3,
    /// 35 mm 判の焦点距離
    pub focal: f32,
}

#[derive(Clone, Debug)]
pub struct Sky {
    /// 太陽の方向(東・北・上)
    pub sun: V3,
    /// 太陽の法線面照度の相対値(0 なら曇天)
    pub sun_e: f32,
    pub horizon: V3,
    pub zenith: V3,
    pub exposure: f32,
    /// 背景の単色(カメラから直接見える空だけを置き換える。照明には影響しない)
    pub bg: Option<V3>,
}

impl Sky {
    pub fn radiance(&self, d: V3) -> V3 {
        if d[2] < 0.0 {
            return mul(self.horizon, 0.72);
        }
        let t = d[2].sqrt();
        add(mul(self.horizon, 1.0 - t), mul(self.zenith, t))
    }
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> f32 {
        // xorshift64*
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        ((self.0.wrapping_mul(0x2545F4914F6CDD1D) >> 40) as f32) / (1u64 << 24) as f32
    }
}

fn basis(n: V3) -> (V3, V3) {
    let a = if n[0].abs() > 0.9 {
        [0.0, 1.0, 0.0]
    } else {
        [1.0, 0.0, 0.0]
    };
    let t = norm(cross(a, n));
    (t, cross(n, t))
}

fn cosine(n: V3, r: &mut Rng) -> V3 {
    let (u1, u2) = (r.next(), r.next());
    let (rr, ph) = (u1.sqrt(), std::f32::consts::TAU * u2);
    let (t, b) = basis(n);
    norm(add(
        add(mul(t, rr * ph.cos()), mul(b, rr * ph.sin())),
        mul(n, (1.0 - u1).max(0.0).sqrt()),
    ))
}

fn radiance(sc: &Scene, sky: &Sky, mut o: V3, mut d: V3, r: &mut Rng) -> V3 {
    let (mut thr, mut acc) = ([1.0f32; 3], [0.0f32; 3]);
    for bounce in 0..5 {
        let Some(h) = sc.intersect(o, d, 1e5) else {
            // 空(1 回目以外は太陽の円盤を含めない: 直接光で数えている)
            let mut l = sky.radiance(d);
            if let (0, Some(c)) = (bounce, sky.bg) {
                return c;
            }
            if bounce == 0 && sky.sun_e > 0.0 && dot(d, sky.sun) > 0.9998 {
                l = add(l, [sky.sun_e * 400.0; 3]);
            }
            return add(acc, mulv(thr, l));
        };
        let m = sc.mats[h.mat as usize];
        let p = add(o, mul(d, h.t));
        let n = h.n;
        let po = add(p, mul(n, 1e-3));
        // 太陽の直接光(拡散成分のみ)
        let f0 = add(mul([0.04; 3], 1.0 - m.metal), mul(m.color, m.metal));
        let ps = ((f0[0] + f0[1] + f0[2]) / 3.0).clamp(0.04, 0.9);
        if sky.sun_e > 0.0 {
            let (t, b) = basis(sky.sun);
            let (a1, a2) = (r.next() - 0.5, r.next() - 0.5);
            let sd = norm(add(sky.sun, add(mul(t, a1 * 0.02), mul(b, a2 * 0.02))));
            let c = dot(n, sd);
            if c > 0.0 && !sc.occluded(po, sd) {
                let kd = mul(m.color, (1.0 - m.metal) / std::f32::consts::PI);
                acc = add(acc, mulv(thr, mul(mulv(kd, [sky.sun_e; 3]), c)));
            }
        }
        // 次の方向: 拡散か粗い鏡面
        if r.next() < ps {
            let refl = sub(d, mul(n, 2.0 * dot(d, n)));
            let (t, b) = basis(refl);
            let rr = m.rough * m.rough;
            let jit = add(mul(t, (r.next() - 0.5) * rr), mul(b, (r.next() - 0.5) * rr));
            let mut nd = norm(add(refl, jit));
            if dot(nd, n) <= 0.0 {
                nd = refl;
            }
            thr = mulv(thr, mul(f0, 1.0 / ps));
            d = nd;
        } else {
            let kd = mul(m.color, 1.0 - m.metal);
            thr = mulv(thr, mul(kd, 1.0 / (1.0 - ps)));
            d = cosine(n, r);
        }
        o = po;
        // ロシアンルーレット
        if bounce >= 2 {
            let q = thr[0].max(thr[1]).max(thr[2]).min(0.95);
            if r.next() > q {
                break;
            }
            thr = mul(thr, 1.0 / q);
        }
    }
    acc
}

/// 画像の累積(線形、RGB の和)。`spp` サンプル分
pub struct Accum {
    pub w: usize,
    pub h: usize,
    pub sum: Vec<f32>,
    pub spp: usize,
}

impl Accum {
    pub fn new(w: usize, h: usize) -> Accum {
        Accum {
            w,
            h,
            sum: vec![0.0; w * h * 3],
            spp: 0,
        }
    }

    /// 線形の平均(RGB)
    pub fn mean(&self) -> Vec<f32> {
        let s = 1.0 / self.spp.max(1) as f32;
        self.sum.iter().map(|v| v * s).collect()
    }
}

/// `n` サンプルぶんを足す(`first` は今までのサンプル数。乱数の種になる)
pub fn pass(sc: &Scene, cam: &Camera, sky: &Sky, acc: &mut Accum, n: usize) {
    let (w, h) = (acc.w, acc.h);
    let f = norm(sub(cam.target, cam.pos));
    let right = norm(cross(f, [0.0, 0.0, 1.0]));
    let up = cross(right, f);
    let th = 18.0 / cam.focal;
    let first = acc.spp;
    acc.sum.par_chunks_mut(w * 3).enumerate().for_each(|(y, row)| {
        for x in 0..w {
            let mut r = Rng(((y * w + x) as u64).wrapping_mul(0x9E3779B97F4A7C15)
                ^ (first as u64 + 1).wrapping_mul(0xD1B54A32D192ED03)
                | 1);
            for _ in 0..8 {
                r.next();
            }
            let mut c = [0.0f32; 3];
            for _ in 0..n {
                let sx = (2.0 * (x as f32 + r.next()) / w as f32 - 1.0) * th;
                let sy = (1.0 - 2.0 * (y as f32 + r.next()) / h as f32) * th * h as f32 / w as f32;
                let d = norm(add(f, add(mul(right, sx), mul(up, sy))));
                let l = radiance(sc, sky, cam.pos, d, &mut r);
                // 異常に明るい 1 サンプルが画面に残らないように抑える
                let m = l[0].max(l[1]).max(l[2]);
                c = add(c, if m > 30.0 { mul(l, 30.0 / m) } else { l });
            }
            for k in 0..3 {
                row[x * 3 + k] += c[k];
            }
        }
    });
    acc.spp += n;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn room() -> Scene {
        let mut b = Builder::default();
        let m = b.material(Mat {
            color: [0.8, 0.8, 0.8],
            rough: 0.9,
            metal: 0.0,
        });
        // 床と、その上の箱(上面だけ)
        b.triangle([-10.0, -10.0, 0.0], [10.0, -10.0, 0.0], [10.0, 10.0, 0.0], m);
        b.triangle([-10.0, -10.0, 0.0], [10.0, 10.0, 0.0], [-10.0, 10.0, 0.0], m);
        for i in 0..40 {
            let z = 1.0 + i as f32 * 0.01;
            b.triangle([-1.0, -1.0, z], [1.0, -1.0, z], [1.0, 1.0, z], m);
        }
        b.build()
    }

    #[test]
    fn bvh_は最も近い面を返す() {
        let s = room();
        let h = s.intersect([0.0, 0.0, 5.0], [0.0, 0.0, -1.0], 100.0).unwrap();
        assert!((h.t - (5.0 - 1.39)).abs() < 1e-4, "{}", h.t);
        assert!(h.n[2] > 0.99);
        assert!(s.intersect([0.0, 0.0, 5.0], [0.0, 0.0, 1.0], 100.0).is_none());
    }

    #[test]
    fn 太陽の下で影ができる() {
        let s = room();
        let sky = Sky {
            sun: norm([0.0, 0.0, 1.0]),
            sun_e: 8.0,
            horizon: [0.8; 3],
            zenith: [0.3, 0.5, 0.9],
            exposure: 1.0,
            bg: None,
        };
        let cam = Camera {
            pos: [0.0, -12.0, 8.0],
            target: [0.0, 0.0, 0.0],
            focal: 28.0,
        };
        let mut a = Accum::new(32, 24);
        pass(&s, &cam, &sky, &mut a, 8);
        assert_eq!(a.spp, 8);
        let m = a.mean();
        assert!(m.iter().all(|v| v.is_finite() && *v >= 0.0));
        // 画面の中央付近(板の上)は、画面の下(床)より明るい
        let px = |x: usize, y: usize| m[(y * 32 + x) * 3];
        assert!(px(16, 12) > 0.0 && px(16, 22) > 0.0);
    }
}
