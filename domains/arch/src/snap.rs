//! スナップ。マウスからもコマンドからも呼べる純関数。候補の優先順は 端点 > 交点 > 直角 > 通り芯・壁の線上。

type P = [f64; 2];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnapKind {
    Endpoint,
    Intersection,
    /// 直前の点から線へ下ろした垂線の足
    Perpendicular,
    /// 通り芯・壁の線上の最寄り点
    Line,
    /// 線分の中点
    Midpoint,
    /// 直前の点からの極角度(増分)の延長線上
    Polar,
    /// 直前の点から水平・垂直
    Ortho,
    /// 格子の点
    Grid,
    /// スナップしなかった(カーソルそのまま)
    None,
}

impl SnapKind {
    pub fn label(self) -> &'static str {
        match self {
            SnapKind::Endpoint => "端点",
            SnapKind::Intersection => "交点",
            SnapKind::Perpendicular => "直角",
            SnapKind::Line => "線上",
            SnapKind::Midpoint => "中点",
            SnapKind::Polar => "極角度",
            SnapKind::Ortho => "直交",
            SnapKind::Grid => "格子",
            SnapKind::None => "なし",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Snap {
    pub point: P,
    pub kind: SnapKind,
}

fn dist(a: P, b: P) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// 線分 ab 上の p の最寄り点
fn nearest(p: P, a: P, b: P) -> P {
    let (ab, ap) = ([b[0] - a[0], b[1] - a[1]], [p[0] - a[0], p[1] - a[1]]);
    let l2 = ab[0] * ab[0] + ab[1] * ab[1];
    let t = if l2 < 1e-18 {
        0.0
    } else {
        ((ap[0] * ab[0] + ap[1] * ab[1]) / l2).clamp(0.0, 1.0)
    };
    [a[0] + ab[0] * t, a[1] + ab[1] * t]
}

/// 線分どうしの交点(端点で接するだけのものも含む)
pub fn intersect(a: (P, P), b: (P, P)) -> Option<P> {
    let (r, s) = ([a.1[0] - a.0[0], a.1[1] - a.0[1]], [b.1[0] - b.0[0], b.1[1] - b.0[1]]);
    let d = r[0] * s[1] - r[1] * s[0];
    if d.abs() < 1e-12 {
        return None;
    }
    let q = [b.0[0] - a.0[0], b.0[1] - a.0[1]];
    let (t, u) = ((q[0] * s[1] - q[1] * s[0]) / d, (q[0] * r[1] - q[1] * r[0]) / d);
    let e = 1e-9;
    ((-e..=1.0 + e).contains(&t) && (-e..=1.0 + e).contains(&u)).then(|| [a.0[0] + r[0] * t, a.0[1] + r[1] * t])
}

/// 追加のスナップ設定
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Opts {
    pub midpoint: bool,
    /// 極角度の増分(度)。`None` で無効
    pub polar_deg: Option<f64>,
    /// 直前の点から水平・垂直に限る
    pub ortho: bool,
    /// 格子の間隔(m)。`None` で無効
    pub grid: Option<f64>,
}

impl Default for Opts {
    fn default() -> Self {
        Opts {
            midpoint: true,
            polar_deg: Some(45.0),
            ortho: false,
            grid: None,
        }
    }
}

/// 汎用のスナップ。線分は壁・梁・配管・通り芯など、平面に投影した線ならなんでもよい。
/// 優先順は 端点 > 中点 > 交点 > 直角 > 直交/極角度 > 線上 > 格子
pub fn snap_with(prev: Option<P>, points: &[P], lines: &[(P, P)], cursor: P, tol: f64, o: &Opts) -> Snap {
    let base = snap(prev, points, &[], lines, cursor, tol);
    let mid_first = |kind: SnapKind| matches!(kind, SnapKind::Endpoint);
    if mid_first(base.kind) {
        return base;
    }
    if o.midpoint {
        let mids: Vec<P> = lines
            .iter()
            .map(|l| [(l.0[0] + l.1[0]) / 2.0, (l.0[1] + l.1[1]) / 2.0])
            .collect();
        if let Some(p) = mids
            .into_iter()
            .filter(|p| dist(*p, cursor) <= tol)
            .min_by(|a, b| dist(*a, cursor).total_cmp(&dist(*b, cursor)))
        {
            return Snap {
                point: p,
                kind: SnapKind::Midpoint,
            };
        }
    }
    if matches!(base.kind, SnapKind::Intersection | SnapKind::Perpendicular) {
        return base;
    }
    if let Some(q) = prev {
        let (dx, dy) = (cursor[0] - q[0], cursor[1] - q[1]);
        let r = dx.hypot(dy);
        if r > 1e-9 {
            let ang = dy.atan2(dx).to_degrees();
            if o.ortho {
                let a = (ang / 90.0).round() * 90.0;
                let a = a.to_radians();
                return Snap {
                    point: [q[0] + r * a.cos(), q[1] + r * a.sin()],
                    kind: SnapKind::Ortho,
                };
            }
            if let Some(step) = o.polar_deg.filter(|s| *s > 0.0) {
                let a = (ang / step).round() * step;
                // 3 度以内なら極角度の線に乗せる
                if (ang - a).abs() <= 3.0 {
                    let a = a.to_radians();
                    return Snap {
                        point: [q[0] + r * a.cos(), q[1] + r * a.sin()],
                        kind: SnapKind::Polar,
                    };
                }
            }
        }
    }
    if base.kind != SnapKind::None {
        return base;
    }
    if let Some(g) = o.grid.filter(|g| *g > 0.0) {
        return Snap {
            point: [(cursor[0] / g).round() * g, (cursor[1] / g).round() * g],
            kind: SnapKind::Grid,
        };
    }
    base
}

/// `cursor` に最も合うスナップ点。`points` は既存の点、`grids`・`walls` は線分(始点・終点)、
/// `prev` は連続入力の直前の点(直角の基準)、`tol` は許容距離(m)
pub fn snap(prev: Option<P>, points: &[P], grids: &[(P, P)], walls: &[(P, P)], cursor: P, tol: f64) -> Snap {
    let best = |c: Vec<P>| {
        c.into_iter()
            .filter(|p| dist(*p, cursor) <= tol)
            .min_by(|a, b| dist(*a, cursor).total_cmp(&dist(*b, cursor)))
    };
    let lines: Vec<(P, P)> = grids.iter().chain(walls).copied().collect();

    // 端点: 既存の点と壁の両端
    let ends: Vec<P> = points
        .iter()
        .copied()
        .chain(walls.iter().flat_map(|w| [w.0, w.1]))
        .collect();
    if let Some(p) = best(ends) {
        return Snap {
            point: p,
            kind: SnapKind::Endpoint,
        };
    }
    // 交点: 通り芯と壁をあわせた全線分の組
    let mut xs = Vec::new();
    for (i, a) in lines.iter().enumerate() {
        for b in &lines[i + 1..] {
            xs.extend(intersect(*a, *b));
        }
    }
    if let Some(p) = best(xs) {
        return Snap {
            point: p,
            kind: SnapKind::Intersection,
        };
    }
    // 直角: 直前の点から線へ下ろした垂線の足
    if let Some(q) = prev {
        let feet: Vec<P> = lines
            .iter()
            .filter(|l| dist(l.0, l.1) > 1e-9)
            .map(|l| nearest(q, l.0, l.1))
            .filter(|f| dist(*f, q) > 1e-6)
            .collect();
        if let Some(p) = best(feet) {
            return Snap {
                point: p,
                kind: SnapKind::Perpendicular,
            };
        }
    }
    // 線上: 通り芯・壁の最寄り点
    if let Some(p) = best(lines.iter().map(|l| nearest(cursor, l.0, l.1)).collect()) {
        return Snap {
            point: p,
            kind: SnapKind::Line,
        };
    }
    Snap {
        point: cursor,
        kind: SnapKind::None,
    }
}

#[cfg(test)]
mod ext_tests {
    use super::*;

    #[test]
    fn midpoint_polar_ortho_and_grid() {
        let o = Opts::default();
        let line = [([0.0, 0.0], [4.0, 0.0])];
        assert_eq!(
            snap_with(None, &[], &line, [2.05, 0.1], 0.3, &o).kind,
            SnapKind::Midpoint
        );
        // 45 度の延長線(カーソルは 44 度の方向)
        let s = snap_with(Some([0.0, 5.0]), &[], &[], [3.0, 8.0 - 0.05], 0.3, &o);
        assert_eq!(s.kind, SnapKind::Polar);
        assert!((s.point[0] - s.point[1] + 5.0).abs() < 1e-9);
        let or = Opts { ortho: true, ..o };
        let s = snap_with(Some([0.0, 0.0]), &[], &[], [5.0, 1.0], 0.3, &or);
        assert_eq!((s.kind, s.point[1].abs() < 1e-9), (SnapKind::Ortho, true));
        let g = Opts {
            grid: Some(0.5),
            polar_deg: None,
            ..o
        };
        assert_eq!(snap_with(None, &[], &[], [1.1, 0.8], 0.3, &g).point, [1.0, 1.0]);
    }
}
