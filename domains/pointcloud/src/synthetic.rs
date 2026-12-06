//! 試験・例用の合成スキャン(実機のスキャンを Git に上げないため)。柱の表面と床の点に、ノイズと外れ値を足す。

use crate::Cloud;

struct Lcg(u64);
impl Lcg {
    fn f(&mut self) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
    fn n(&mut self, sd: f64) -> f64 {
        (self.f() + self.f() + self.f() - 1.5) * 2.0 * sd
    }
}

/// 角柱の柱 `(中心 xy, 辺の長さ, 高さ)` の表面と、床(間隔 `floor_step`)のスキャン。`shift` は柱ごとの実際のずれ(m)
pub fn scan(cols: &[([f64; 2], f64, f64)], shift: &dyn Fn(usize) -> [f64; 2], floor_step: f64, seed: u64) -> Cloud {
    let mut r = Lcg(seed);
    let mut c = Cloud::default();
    let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for (i, (p, s, h)) in cols.iter().enumerate() {
        let (d, hs) = (shift(i), s / 2.0);
        let ctr = [p[0] + d[0], p[1] + d[1]];
        for k in 0..2 {
            lo[k] = lo[k].min(p[k] - 3.0);
            hi[k] = hi[k].max(p[k] + 3.0);
        }
        let (nu, nz) = ((s / 0.04) as usize, (h / 0.12) as usize);
        for f in 0..4 {
            for a in 0..=nu {
                let u = -hs + s * a as f64 / nu as f64;
                for b in 0..nz {
                    let z = h * (b as f64 + r.f()) / nz as f64;
                    let (x, y) = match f {
                        0 => (u, -hs),
                        1 => (hs, u),
                        2 => (-u, hs),
                        _ => (-hs, -u),
                    };
                    c.pts
                        .push([ctr[0] + x + r.n(0.003), ctr[1] + y + r.n(0.003), z + r.n(0.003)]);
                    c.rgb.push([170, 175, 185]);
                }
            }
        }
    }
    let (nx, ny) = (
        ((hi[0] - lo[0]) / floor_step) as usize,
        ((hi[1] - lo[1]) / floor_step) as usize,
    );
    for j in 0..ny {
        for i in 0..nx {
            c.pts.push([
                lo[0] + i as f64 * floor_step + r.f() * 0.2,
                lo[1] + j as f64 * floor_step + r.f() * 0.2,
                r.n(0.004),
            ]);
            c.rgb.push([120, 125, 130]);
        }
    }
    // 外れ値(空中のノイズ)
    for _ in 0..200 {
        c.pts.push([
            lo[0] + r.f() * (hi[0] - lo[0]),
            lo[1] + r.f() * (hi[1] - lo[1]),
            0.5 + r.f() * 8.0,
        ]);
        c.rgb.push([255, 0, 255]);
    }
    c
}
