//! 平面線形(IP 法: 直線・クロソイド・円曲線)と縦断(勾配・放物線の縦断曲線)。

use std::f64::consts::{PI, TAU};

use super::{Alignment, Profile};

type P = [f64; 2];

/// 要素の種類
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ElemKind {
    Line,
    Spiral,
    Arc,
}

/// 線形の 1 要素。曲率は始点 `k0` から終点 `k1` まで直線的に変わる(直線は 0、円は一定、クロソイドは 0 から 1/R)
#[derive(Clone, Debug, PartialEq)]
pub struct Elem {
    pub kind: ElemKind,
    pub s0: f64,
    pub len: f64,
    pub p0: P,
    pub th0: f64,
    pub k0: f64,
    pub k1: f64,
}

impl Elem {
    fn heading(&self, t: f64) -> f64 {
        self.th0 + self.k0 * t + (self.k1 - self.k0) * t * t / (2.0 * self.len.max(1e-12))
    }

    /// 要素の始点から距離 `t` の位置と向き
    pub fn at(&self, t: f64) -> (P, f64) {
        let th = self.heading(t);
        let p = match self.kind {
            ElemKind::Line => [self.p0[0] + t * self.th0.cos(), self.p0[1] + t * self.th0.sin()],
            ElemKind::Arc => [
                self.p0[0] + (th.sin() - self.th0.sin()) / self.k0,
                self.p0[1] - (th.cos() - self.th0.cos()) / self.k0,
            ],
            ElemKind::Spiral => {
                // シンプソン則(ステップ約 0.1 m)
                let n = 2 * ((t / 0.2).ceil() as usize).max(1);
                let h = t / n as f64;
                let (mut x, mut y) = (0.0, 0.0);
                for i in 0..=n {
                    let w = if i == 0 || i == n {
                        1.0
                    } else if i % 2 == 1 {
                        4.0
                    } else {
                        2.0
                    };
                    let a = self.heading(h * i as f64);
                    x += w * a.cos();
                    y += w * a.sin();
                }
                [self.p0[0] + x * h / 3.0, self.p0[1] + y * h / 3.0]
            }
        };
        (p, th)
    }
}

/// 主要点(BP・TS・SC・CS・ST・BC・EC・EP)
#[derive(Clone, Debug, PartialEq)]
pub struct Key {
    pub name: String,
    /// 起点からの距離(m)
    pub s: f64,
    pub p: P,
}

/// IP から作った線形
#[derive(Clone, Debug, PartialEq)]
pub struct Built {
    pub elems: Vec<Elem>,
    pub keys: Vec<Key>,
    pub length: f64,
    pub sta0: f64,
    pub pitch: f64,
}

fn unit(a: P, b: P) -> (P, f64) {
    let d = (b[0] - a[0]).hypot(b[1] - a[1]);
    ([(b[0] - a[0]) / d, (b[1] - a[1]) / d], d)
}

fn norm(a: f64) -> f64 {
    let a = a.rem_euclid(TAU);
    if a > PI { a - TAU } else { a }
}

/// 緩和曲線の長さ `ls`・円の半径 `r` の入口での(X, Y)
fn spiral_xy(ls: f64, r: f64) -> (f64, f64) {
    let e = Elem {
        kind: ElemKind::Spiral,
        s0: 0.0,
        len: ls,
        p0: [0.0, 0.0],
        th0: 0.0,
        k0: 0.0,
        k1: 1.0 / r,
    };
    let (p, _) = e.at(ls);
    (p[0], p[1])
}

pub fn build(a: &Alignment) -> Result<Built, String> {
    let ips = &a.ips;
    if ips.len() < 2 {
        return Err("IP が 2 点以上必要です".into());
    }
    let pt = |i: usize| [ips[i].x, ips[i].y];
    let mut elems: Vec<Elem> = Vec::new();
    let mut keys = vec![Key {
        name: "BP".into(),
        s: 0.0,
        p: pt(0),
    }];
    let mut cur = pt(0);
    let u0 = unit(pt(0), pt(1)).0;
    let mut th = u0[1].atan2(u0[0]);
    let mut s = 0.0;
    let push = |elems: &mut Vec<Elem>, kind, s: &mut f64, p0, th0, len: f64, k0, k1| {
        elems.push(Elem {
            kind,
            s0: *s,
            len,
            p0,
            th0,
            k0,
            k1,
        });
        *s += len;
    };
    #[allow(clippy::needless_range_loop)] // i は IP の番号(メッセージ)と pt(i ± 1) の両方に使う
    for i in 1..ips.len() - 1 {
        let ((u_in, d_in), (u_out, d_out)) = (unit(pt(i - 1), pt(i)), unit(pt(i), pt(i + 1)));
        if d_in < 1e-9 || d_out < 1e-9 {
            return Err(format!("IP{i} と隣の IP が同じ位置です"));
        }
        let (r, ls) = (ips[i].radius, ips[i].spiral.max(0.0));
        let delta = norm(u_out[1].atan2(u_out[0]) - u_in[1].atan2(u_in[0]));
        if r <= 0.0 {
            return Err(format!("IP{i}: 半径 R が必要です"));
        }
        if delta.abs() < 1e-9 {
            continue; // 一直線上の IP
        }
        let sgn = delta.signum();
        let da = delta.abs();
        let ths = ls / (2.0 * r);
        if da < 2.0 * ths - 1e-12 {
            return Err(format!(
                "IP{i}: 緩和曲線 Ls={ls} が長すぎます(交角 {:.1}°)",
                da.to_degrees()
            ));
        }
        let (x, y) = if ls > 0.0 { spiral_xy(ls, r) } else { (0.0, 0.0) };
        let (p, k) = if ls > 0.0 {
            (y - r * (1.0 - ths.cos()), x - r * ths.sin())
        } else {
            (0.0, 0.0)
        };
        let ts = (r + p) * (da / 2.0).tan() + k;
        let lc = r * (da - 2.0 * ths);
        let ts_pt = [pt(i)[0] - ts * u_in[0], pt(i)[1] - ts * u_in[1]];
        let st_pt = [pt(i)[0] + ts * u_out[0], pt(i)[1] + ts * u_out[1]];
        let straight = (ts_pt[0] - cur[0]) * th.cos() + (ts_pt[1] - cur[1]) * th.sin();
        if straight < -1e-6 {
            return Err(format!("IP{i}: 曲線が前の曲線と重なります(直線部 {straight:.2} m)"));
        }
        push(&mut elems, ElemKind::Line, &mut s, cur, th, straight.max(0.0), 0.0, 0.0);
        let th_in = u_in[1].atan2(u_in[0]);
        let k = sgn / r;
        let n = |name: &str| format!("{name}{i}");
        let mut cp = ts_pt;
        let mut cth = th_in;
        if ls > 0.0 {
            keys.push(Key {
                name: n("TS"),
                s,
                p: cp,
            });
            let e = Elem {
                kind: ElemKind::Spiral,
                s0: s,
                len: ls,
                p0: cp,
                th0: cth,
                k0: 0.0,
                k1: k,
            };
            (cp, cth) = e.at(ls);
            elems.push(e);
            s += ls;
            keys.push(Key {
                name: n("SC"),
                s,
                p: cp,
            });
        } else {
            keys.push(Key {
                name: n("BC"),
                s,
                p: cp,
            });
        }
        let e = Elem {
            kind: ElemKind::Arc,
            s0: s,
            len: lc,
            p0: cp,
            th0: cth,
            k0: k,
            k1: k,
        };
        (cp, cth) = e.at(lc);
        elems.push(e);
        s += lc;
        if ls > 0.0 {
            keys.push(Key {
                name: n("CS"),
                s,
                p: cp,
            });
            let e = Elem {
                kind: ElemKind::Spiral,
                s0: s,
                len: ls,
                p0: cp,
                th0: cth,
                k0: k,
                k1: 0.0,
            };
            elems.push(e);
            s += ls;
            keys.push(Key {
                name: n("ST"),
                s,
                p: st_pt,
            });
        } else {
            keys.push(Key {
                name: n("EC"),
                s,
                p: st_pt,
            });
        }
        cur = st_pt;
        th = u_out[1].atan2(u_out[0]);
    }
    let last = pt(ips.len() - 1);
    let straight = (last[0] - cur[0]) * th.cos() + (last[1] - cur[1]) * th.sin();
    if straight < -1e-6 {
        return Err("最後の曲線が終点を越えています".into());
    }
    push(&mut elems, ElemKind::Line, &mut s, cur, th, straight.max(0.0), 0.0, 0.0);
    keys.push(Key {
        name: "EP".into(),
        s,
        p: last,
    });
    Ok(Built {
        elems,
        keys,
        length: s,
        sta0: a.sta0,
        pitch: if a.pitch > 0.0 { a.pitch } else { 20.0 },
    })
}

impl Built {
    /// 起点から距離 `s` の位置と向き(範囲外は端)
    pub fn at(&self, s: f64) -> (P, f64) {
        let s = s.clamp(0.0, self.length);
        let e = self
            .elems
            .iter()
            .rev()
            .find(|e| e.s0 <= s + 1e-12 && e.len > 0.0)
            .or(self.elems.first())
            .expect("要素がある");
        e.at((s - e.s0).min(e.len))
    }

    /// 点と垂直方向(右向き)の法線
    pub fn point_at(&self, s: f64, offset: f64) -> P {
        let (p, th) = self.at(s);
        [p[0] + offset * th.sin(), p[1] - offset * th.cos()]
    }

    /// 測点の表記。`No.0`、`No.1+15.00`
    pub fn label(&self, s: f64) -> String {
        label(self.sta0 + s, self.pitch)
    }

    /// 測点(ピッチごと)の起点からの距離。起点と終点も含む
    pub fn stations(&self) -> Vec<f64> {
        let mut v = vec![0.0];
        let mut k = ((self.sta0 / self.pitch).floor() + 1.0) * self.pitch;
        while k - self.sta0 < self.length - 1e-6 {
            if k - self.sta0 > 1e-6 {
                v.push(k - self.sta0);
            }
            k += self.pitch;
        }
        v.push(self.length);
        v
    }

    pub fn polyline(&self, step: f64) -> Vec<P> {
        let n = (self.length / step).ceil().max(1.0) as usize;
        (0..=n).map(|i| self.at(self.length * i as f64 / n as f64).0).collect()
    }
}

/// `No.n` と `+余り`(ピッチ 20 m)
pub fn label(sta: f64, pitch: f64) -> String {
    let n = (sta / pitch + 1e-9).floor();
    let rem = sta - n * pitch;
    if rem < 0.005 || pitch - rem < 0.005 {
        format!("No.{}", (sta / pitch).round())
    } else {
        format!("No.{n:.0}+{rem:.2}")
    }
}

/// 縦断の計画高(測点 `sta` は線形と同じ全体の測点)。範囲外は `None`
pub fn elevation(p: &Profile, sta: f64) -> Option<f64> {
    let v = &p.pvis;
    if v.len() < 2 || sta < v[0].sta - 1e-9 || sta > v[v.len() - 1].sta + 1e-9 {
        return None;
    }
    // 縦断曲線の中なら放物線
    for j in 1..v.len() - 1 {
        let (g1, g2) = (
            grade(v[j - 1].sta, v[j - 1].z, v[j].sta, v[j].z),
            grade(v[j].sta, v[j].z, v[j + 1].sta, v[j + 1].z),
        );
        let l = v[j].curve;
        if l > 0.0 && sta >= v[j].sta - l / 2.0 && sta <= v[j].sta + l / 2.0 {
            let t = sta - v[j].sta + l / 2.0;
            return Some(v[j].z + g1 * (sta - v[j].sta) + (g2 - g1) / (2.0 * l) * t * t);
        }
    }
    let i = v.windows(2).position(|w| sta <= w[1].sta).unwrap_or(v.len() - 2);
    Some(v[i].z + grade(v[i].sta, v[i].z, v[i + 1].sta, v[i + 1].z) * (sta - v[i].sta))
}

pub fn grade(s0: f64, z0: f64, s1: f64, z1: f64) -> f64 {
    (z1 - z0) / (s1 - s0)
}

/// 勾配(%)の区間: (始点の測点, 終点の測点, 勾配 %)
pub fn grades(p: &Profile) -> Vec<(f64, f64, f64)> {
    p.pvis
        .windows(2)
        .map(|w| (w[0].sta, w[1].sta, grade(w[0].sta, w[0].z, w[1].sta, w[1].z) * 100.0))
        .collect()
}
