//! 移動・回転ギズモの数学(ビューに依存しない純関数)。

use daidalos_core::ElementId;
use glam::DVec3;

use crate::Camera;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Move,
    Rotate,
}

/// 軸の向き。ローカルは要素の向き(Transform の z 回転・壁の向き)に合わせる
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Space {
    World,
    Local,
}

/// つかむ場所。2D は `Axis(0)` = X、`Axis(1)` = Y、`Center` = 自由、`Ring(2)` = 回転ハンドル
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handle {
    Axis(usize),
    /// 法線の軸の番号(`Plane(2)` が XY 平面)
    Plane(usize),
    Ring(usize),
    Center,
}

/// ギズモの原点と 3 本の軸(単位ベクトル)
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Basis {
    pub origin: DVec3,
    pub axes: [DVec3; 3],
}

impl Basis {
    pub fn world(origin: [f64; 3]) -> Basis {
        Basis::rotated_z(origin, 0.0)
    }

    pub fn rotated_z(origin: [f64; 3], rad: f64) -> Basis {
        let (s, c) = rad.sin_cos();
        Basis {
            origin: origin.into(),
            axes: [DVec3::new(c, s, 0.0), DVec3::new(-s, c, 0.0), DVec3::Z],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ray {
    pub o: DVec3,
    pub d: DVec3,
}

/// 画面(`w × h` px)の `(px, py)` を通るレイ(視線方向は正規化)
pub fn camera_ray(cam: &Camera, w: f64, h: f64, px: f64, py: f64) -> Ray {
    let inv = cam.view_proj(w / h).inverse();
    let (nx, ny) = (px / w * 2.0 - 1.0, 1.0 - py / h * 2.0);
    let un = |z: f64| {
        let p = inv * glam::DVec4::new(nx, ny, z, 1.0);
        DVec3::new(p.x / p.w, p.y / p.w, p.z / p.w)
    };
    let (a, b) = (un(0.0), un(1.0));
    Ray {
        o: a,
        d: (b - a).normalize(),
    }
}

/// 視線方向(視点 → 注視点)
pub fn view_dir(cam: &Camera) -> DVec3 {
    (DVec3::from(cam.target) - DVec3::from(cam.eye())).normalize()
}

/// `at` の位置で、画面の 1 px が何 m か
pub fn meters_per_px(cam: &Camera, h: f64, at: [f64; 3]) -> f64 {
    let depth = if cam.ortho {
        cam.distance
    } else {
        (DVec3::from(at) - DVec3::from(cam.eye())).dot(view_dir(cam)).max(1e-6)
    };
    2.0 * depth * (cam.fov_y / 2.0).tan() / h
}

/// 画面上で `px` ピクセルの長さに見えるための、`at` での長さ(m)。ギズモの大きさをカメラ距離に依らず一定にする
pub fn screen_size(cam: &Camera, h: f64, at: [f64; 3], px: f64) -> f64 {
    meters_per_px(cam, h, at) * px
}

/// 軸(`o` を通り向き `dir`)上で、レイに最も近い点の媒介変数(`o + dir * t`)。平行なら `None`
pub fn axis_param(ray: &Ray, o: DVec3, dir: DVec3) -> Option<f64> {
    let w = o - ray.o;
    let (b, d, e) = (dir.dot(ray.d), dir.dot(w), ray.d.dot(w));
    let den = 1.0 - b * b;
    (den.abs() > 1e-9).then(|| (b * e - d) / den)
}

/// レイと平面(`o` を通り法線 `n`)の交点
pub fn ray_plane(ray: &Ray, o: DVec3, n: DVec3) -> Option<DVec3> {
    let den = n.dot(ray.d);
    if den.abs() < 1e-9 {
        return None;
    }
    let t = n.dot(o - ray.o) / den;
    (t > 0.0).then(|| ray.o + ray.d * t)
}

/// 軸 `n` に垂直な 2 本の軸(右手系で `u × v = n`)
fn perp(basis: &Basis, i: usize) -> (DVec3, DVec3) {
    (basis.axes[(i + 1) % 3], basis.axes[(i + 2) % 3])
}

/// 軸 `i` まわりの角度(rad)。平面と平行なら `None`
pub fn ring_angle(ray: &Ray, basis: &Basis, i: usize) -> Option<f64> {
    let p = ray_plane(ray, basis.origin, basis.axes[i]).or_else(|| ray_plane(ray, basis.origin, -basis.axes[i]))?;
    let (u, v) = perp(basis, i);
    let r = p - basis.origin;
    Some(r.dot(v).atan2(r.dot(u)))
}

/// -π〜π に収める
pub fn wrap_angle(a: f64) -> f64 {
    let t = std::f64::consts::TAU;
    let r = (a + std::f64::consts::PI).rem_euclid(t) - std::f64::consts::PI;
    if r <= -std::f64::consts::PI { r + t } else { r }
}

pub fn snap_value(v: f64, step: f64) -> f64 {
    if step > 0.0 { (v / step).round() * step } else { v }
}

/// ドラッグの開始時の状態
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drag3 {
    pub handle: Handle,
    pub basis: Basis,
    /// 開始時の値(軸: 媒介変数、平面・中央: 交点、リング: 角度)
    t0: f64,
    p0: DVec3,
    /// 中央(自由移動)の作業平面の法線
    n: DVec3,
}

/// ドラッグ中の量
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Delta {
    Move(DVec3),
    /// 軸 `axis` まわりの角度(rad)
    Rotate {
        axis: usize,
        rad: f64,
    },
}

pub fn drag_start(handle: Handle, basis: Basis, ray: &Ray, cam: &Camera) -> Option<Drag3> {
    let n = view_dir(cam);
    let mut d = Drag3 {
        handle,
        basis,
        t0: 0.0,
        p0: basis.origin,
        n,
    };
    match handle {
        Handle::Axis(i) => d.t0 = axis_param(ray, basis.origin, basis.axes[i])?,
        Handle::Plane(i) => d.p0 = ray_plane(ray, basis.origin, basis.axes[i])?,
        Handle::Center => d.p0 = ray_plane(ray, basis.origin, n)?,
        Handle::Ring(i) => d.t0 = ring_angle(ray, &basis, i)?,
    }
    Some(d)
}

/// 今のレイでの移動量・回転量。軸と平行などで決まらなければ `None`
pub fn drag_update(d: &Drag3, ray: &Ray) -> Option<Delta> {
    let b = &d.basis;
    match d.handle {
        Handle::Axis(i) => {
            let t = axis_param(ray, b.origin, b.axes[i])?;
            Some(Delta::Move(b.axes[i] * (t - d.t0)))
        }
        Handle::Plane(i) => Some(Delta::Move(ray_plane(ray, b.origin, b.axes[i])? - d.p0)),
        Handle::Center => Some(Delta::Move(ray_plane(ray, b.origin, d.n)? - d.p0)),
        Handle::Ring(i) => Some(Delta::Rotate {
            axis: i,
            rad: wrap_angle(ring_angle(ray, b, i)? - d.t0),
        }),
    }
}

/// 増分スナップ(移動は `step` m、回転は `deg_step` 度)。軸・平面の拘束は保ったまま、各軸の成分を丸める
pub fn snap_delta(d: Delta, basis: &Basis, handle: Handle, step: f64, deg_step: f64) -> Delta {
    match d {
        Delta::Rotate { axis, rad } => Delta::Rotate {
            axis,
            rad: snap_value(rad, deg_step.to_radians()),
        },
        Delta::Move(v) => match handle {
            Handle::Axis(i) => Delta::Move(basis.axes[i] * snap_value(v.dot(basis.axes[i]), step)),
            Handle::Plane(i) => {
                let (u, w) = perp(basis, i);
                Delta::Move(u * snap_value(v.dot(u), step) + w * snap_value(v.dot(w), step))
            }
            _ => Delta::Move(DVec3::new(
                snap_value(v.x, step),
                snap_value(v.y, step),
                snap_value(v.z, step),
            )),
        },
    }
}

/// 数値入力の値を、今のドラッグの向きに当てはめる。軸は軸方向、平面・中央は今の移動の向き(動いていなければ平面の第 1 軸)
pub fn numeric_delta(handle: Handle, basis: &Basis, current: Delta, value: f64) -> Delta {
    match (handle, current) {
        (Handle::Ring(i), _) => Delta::Rotate {
            axis: i,
            rad: value.to_radians(),
        },
        (Handle::Axis(i), _) => Delta::Move(basis.axes[i] * value),
        (Handle::Plane(i), Delta::Move(v)) => Delta::Move(dir_or(v, perp(basis, i).0) * value),
        (_, Delta::Move(v)) => Delta::Move(dir_or(v, basis.axes[0]) * value),
        (_, d) => d,
    }
}

fn dir_or(v: DVec3, d: DVec3) -> DVec3 {
    if v.length() > 1e-9 { v.normalize() } else { d }
}

// ---- 3D の拾い -------------------------------------------------------------------------------

/// 形の寸法(`scale` = ギズモの基準長 m に対する比)
pub const ARROW: f64 = 1.0;
pub const PLANE_LO: f64 = 0.3;
pub const PLANE_HI: f64 = 0.6;
pub const RING: f64 = 0.9;
pub const CENTER_PX: f64 = 9.0;
pub const PICK_PX: f64 = 8.0;

/// 平面ハンドル `i`(法線が軸 `i`)の 4 隅
pub fn plane_quad(b: &Basis, i: usize, scale: f64) -> [DVec3; 4] {
    let (u, v) = perp(b, i);
    let c = |s: f64, t: f64| b.origin + u * (s * scale) + v * (t * scale);
    [
        c(PLANE_LO, PLANE_LO),
        c(PLANE_HI, PLANE_LO),
        c(PLANE_HI, PLANE_HI),
        c(PLANE_LO, PLANE_HI),
    ]
}

/// リング `i`(軸 `i` まわり)の折れ線(`n` 分割。閉じるために先頭を末尾にも置く)
pub fn ring_points(b: &Basis, i: usize, scale: f64, n: usize) -> Vec<DVec3> {
    let (u, v) = perp(b, i);
    (0..=n)
        .map(|k| {
            let a = k as f64 / n as f64 * std::f64::consts::TAU;
            b.origin + (u * a.cos() + v * a.sin()) * (RING * scale)
        })
        .collect()
}

fn dist_seg(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let l2 = dx * dx + dy * dy;
    let t = if l2 < 1e-12 {
        0.0
    } else {
        (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l2).clamp(0.0, 1.0)
    };
    (p[0] - (a[0] + t * dx)).hypot(p[1] - (a[1] + t * dy))
}

fn in_quad(p: [f64; 2], q: &[[f64; 2]; 4]) -> bool {
    let s = |a: [f64; 2], b: [f64; 2]| (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]);
    let v = [s(q[0], q[1]), s(q[1], q[2]), s(q[2], q[3]), s(q[3], q[0])];
    v.iter().all(|x| *x >= 0.0) || v.iter().all(|x| *x <= 0.0)
}

/// 3D のギズモの拾い。`cursor` は画面(`w × h`)の px。`rings` は回せる軸。移動モードは中央・軸・平面、回転モードはリングだけ
pub fn hit_3d(
    cam: &Camera,
    (w, h): (f64, f64),
    b: &Basis,
    scale: f64,
    mode: Mode,
    rings: [bool; 3],
    cursor: [f64; 2],
) -> Option<Handle> {
    let pr = |p: DVec3| cam.project(p.into(), w, h);
    let o = pr(b.origin)?;
    match mode {
        Mode::Move => {
            if (cursor[0] - o[0]).hypot(cursor[1] - o[1]) <= CENTER_PX {
                return Some(Handle::Center);
            }
            let mut best: Option<(f64, Handle)> = None;
            for i in 0..3 {
                if let Some(e) = pr(b.origin + b.axes[i] * (ARROW * scale)) {
                    let d = dist_seg(cursor, o, e);
                    if d <= PICK_PX && best.is_none_or(|x| d < x.0) {
                        best = Some((d, Handle::Axis(i)));
                    }
                }
            }
            if let Some((_, hd)) = best {
                return Some(hd);
            }
            (0..3).find_map(|i| {
                let q = plane_quad(b, i, scale);
                let s = [pr(q[0])?, pr(q[1])?, pr(q[2])?, pr(q[3])?];
                in_quad(cursor, &s).then_some(Handle::Plane(i))
            })
        }
        Mode::Rotate => {
            let mut best: Option<(f64, Handle)> = None;
            for i in (0..3).filter(|i| rings[*i]) {
                let pts: Vec<Option<[f64; 2]>> = ring_points(b, i, scale, 48).into_iter().map(pr).collect();
                for s in pts.windows(2) {
                    if let [Some(a), Some(c)] = s {
                        let d = dist_seg(cursor, *a, *c);
                        if d <= PICK_PX && best.is_none_or(|x| d < x.0) {
                            best = Some((d, Handle::Ring(i)));
                        }
                    }
                }
            }
            best.map(|x| x.1)
        }
    }
}

// ---- 2D(平面図・断面図)-----------------------------------------------------------------------

/// 2D の矢印の長さ・自由移動の四角の半分・回転ハンドルまでの距離(px)
pub const LEN2: f64 = 64.0;
pub const SQUARE2: f64 = 7.0;
pub const ROT2: f64 = 52.0;

/// 画面上の 2D ギズモの各点(`c` = 原点の px。画面は y が下向き)
pub struct Shape2 {
    pub c: [f64; 2],
    pub x_tip: [f64; 2],
    pub y_tip: [f64; 2],
    pub rot: [f64; 2],
}

pub fn shape_2d(c: [f64; 2]) -> Shape2 {
    let k = std::f64::consts::FRAC_1_SQRT_2 * ROT2;
    Shape2 {
        c,
        x_tip: [c[0] + LEN2, c[1]],
        y_tip: [c[0], c[1] - LEN2],
        rot: [c[0] - k, c[1] - k],
    }
}

/// 2D の拾い。`rotate` が偽なら回転ハンドルは出さない(断面図)
pub fn hit_2d(c: [f64; 2], p: [f64; 2], rotate: bool) -> Option<Handle> {
    let s = shape_2d(c);
    if rotate && (p[0] - s.rot[0]).hypot(p[1] - s.rot[1]) <= 9.0 {
        return Some(Handle::Ring(2));
    }
    if (p[0] - c[0]).abs() <= SQUARE2 && (p[1] - c[1]).abs() <= SQUARE2 {
        return Some(Handle::Center);
    }
    let dx = dist_seg(p, c, s.x_tip);
    let dy = dist_seg(p, c, s.y_tip);
    match (dx <= 6.0, dy <= 6.0) {
        (true, true) => Some(if dx <= dy { Handle::Axis(0) } else { Handle::Axis(1) }),
        (true, false) => Some(Handle::Axis(0)),
        (false, true) => Some(Handle::Axis(1)),
        _ => None,
    }
}

/// 2D の移動量(図面の単位)。`from` → `to` を、つかんだ軸に拘束する
pub fn move_2d(handle: Handle, from: [f64; 2], to: [f64; 2]) -> [f64; 2] {
    let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
    match handle {
        Handle::Axis(0) => [dx, 0.0],
        Handle::Axis(1) => [0.0, dy],
        _ => [dx, dy],
    }
}

/// 中心 `c` から見た `from` → `to` の回転角(rad、反時計回りが正)
pub fn angle_2d(c: [f64; 2], from: [f64; 2], to: [f64; 2]) -> f64 {
    let a = |p: [f64; 2]| (p[1] - c[1]).atan2(p[0] - c[0]);
    wrap_angle(a(to) - a(from))
}

// ---- 候補の切り替え(Tab)・ローカル軸 ---------------------------------------------------------

/// 重なった候補を Tab で切り替える。`cur` の次(`step` = -1 なら前)、`cur` が候補になければ先頭
pub fn cycle<T: PartialEq + Copy>(cands: &[T], cur: Option<T>, step: i32) -> Option<T> {
    if cands.is_empty() {
        return None;
    }
    let n = cands.len() as i32;
    let i = cur.and_then(|c| cands.iter().position(|x| *x == c));
    Some(
        cands[match i {
            Some(i) => (i as i32 + step).rem_euclid(n) as usize,
            None => 0,
        }],
    )
}

/// レイと外接箱(`lo`〜`hi`)の交差。手前の距離を返す
pub fn ray_aabb(ray: &Ray, lo: [f64; 3], hi: [f64; 3]) -> Option<f64> {
    let (mut t0, mut t1) = (0.0_f64, f64::INFINITY);
    for k in 0..3 {
        let (o, d) = (ray.o[k], ray.d[k]);
        if d.abs() < 1e-12 {
            if o < lo[k] || o > hi[k] {
                return None;
            }
        } else {
            let (a, b) = ((lo[k] - o) / d, (hi[k] - o) / d);
            t0 = t0.max(a.min(b));
            t1 = t1.min(a.max(b));
            if t0 > t1 {
                return None;
            }
        }
    }
    Some(t0)
}

/// 外接箱の 12 辺(8 隅の番号の組)
pub const BOX_EDGES: [(usize, usize); 12] = [
    (0, 1),
    (2, 3),
    (4, 5),
    (6, 7),
    (0, 2),
    (1, 3),
    (4, 6),
    (5, 7),
    (0, 4),
    (1, 5),
    (2, 6),
    (3, 7),
];

pub fn box_corners(lo: [f64; 3], hi: [f64; 3]) -> [[f64; 3]; 8] {
    std::array::from_fn(|c| {
        [
            if c & 1 == 0 { lo[0] } else { hi[0] },
            if c & 2 == 0 { lo[1] } else { hi[1] },
            if c & 4 == 0 { lo[2] } else { hi[2] },
        ]
    })
}

/// 点群の凸包(単調鎖。反時計回り)。選択の塗りに使う
pub fn convex_hull(mut p: Vec<[f64; 2]>) -> Vec<[f64; 2]> {
    p.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    p.dedup();
    if p.len() < 3 {
        return p;
    }
    let cross = |o: [f64; 2], a: [f64; 2], b: [f64; 2]| (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0]);
    let mut h: Vec<[f64; 2]> = Vec::new();
    for pass in 0..2 {
        let start = h.len();
        let it: Box<dyn Iterator<Item = &[f64; 2]>> = if pass == 0 {
            Box::new(p.iter())
        } else {
            Box::new(p.iter().rev())
        };
        for q in it {
            while h.len() >= start + 2 && cross(h[h.len() - 2], h[h.len() - 1], *q) <= 0.0 {
                h.pop();
            }
            h.push(*q);
        }
        h.pop();
    }
    h
}

/// 強調の色(sRGB)。選択は橙、ホバーは水色、連動して選ばれたものは紫
pub const SEL_COLOR: [f32; 4] = [1.0, 0.5, 0.0, 1.0];
pub const HOVER_COLOR: [f32; 4] = [0.1, 0.72, 0.95, 1.0];
pub const LINKED_COLOR: [f32; 4] = [0.72, 0.3, 0.92, 1.0];

/// 2D 図面の強調: `ids` の図形を、太い輪郭と半透明の塗りで重ねる(`px` は 1 px が図面の何単位か)。元の図面は変えない
pub fn highlight_items(d: &crate::Drawing, ids: &[ElementId], color: [f32; 4], px: f64) -> Vec<crate::Item> {
    use crate::{Item, Shape};
    let mut out = Vec::new();
    let a = |c: [f32; 4], k: f32| [c[0], c[1], c[2], c[3] * k];
    for it in d.items.iter().filter(|it| it.id.is_some_and(|i| ids.contains(&i))) {
        let mut push = |color, shape| out.push(Item { id: None, color, shape });
        match &it.shape {
            Shape::Line { a: p, b: q, width, .. } => {
                push(
                    a(color, 0.35),
                    Shape::Line {
                        a: *p,
                        b: *q,
                        width: width + 7.0 * px,
                        dashed: false,
                    },
                );
                push(
                    color,
                    Shape::Line {
                        a: *p,
                        b: *q,
                        width: width.max(2.5 * px),
                        dashed: false,
                    },
                );
            }
            Shape::Fill { rings, tris } => {
                push(
                    a(color, 0.45),
                    Shape::Fill {
                        rings: rings.clone(),
                        tris: tris.clone(),
                    },
                );
                for r in rings {
                    for i in 0..r.len() {
                        push(
                            color,
                            Shape::Line {
                                a: r[i],
                                b: r[(i + 1) % r.len()],
                                width: 2.5 * px,
                                dashed: false,
                            },
                        );
                    }
                }
            }
            Shape::Circle { c, r, .. } => {
                // 円は中を塗らない輪郭だけ(`Circle` の描画は紙色で塗るので、線で描く)
                let n = 32;
                let pt = |k: usize| {
                    let t = k as f64 / n as f64 * std::f64::consts::TAU;
                    [c[0] + r * t.cos(), c[1] + r * t.sin()]
                };
                for k in 0..n {
                    push(
                        color,
                        Shape::Line {
                            a: pt(k),
                            b: pt(k + 1),
                            width: 2.5 * px,
                            dashed: false,
                        },
                    );
                }
            }
            Shape::Text { .. } => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cam() -> Camera {
        Camera {
            target: [0.0, 0.0, 0.0],
            yaw: (-60.0_f64).to_radians(),
            pitch: 30.0_f64.to_radians(),
            distance: 10.0,
            ..Camera::default()
        }
    }

    fn ray_at(c: &Camera, p: DVec3) -> Ray {
        let s = c.project(p.into(), 800.0, 600.0).unwrap();
        camera_ray(c, 800.0, 600.0, s[0], s[1])
    }

    #[test]
    fn 軸ドラッグは軸方向の距離だけ動く() {
        let c = cam();
        let b = Basis::world([0.0; 3]);
        let d = drag_start(Handle::Axis(0), b, &ray_at(&c, DVec3::new(0.5, 0.0, 0.0)), &c).unwrap();
        // カーソルを X 方向 +2 m・Y 方向にずらした位置へ。Y のずれは無視される
        let to = ray_at(&c, DVec3::new(2.5, 1.0, 0.0));
        let Delta::Move(v) = drag_update(&d, &to).unwrap() else {
            panic!()
        };
        assert!(v.y.abs() < 1e-9 && v.z.abs() < 1e-9, "{v:?}");
        assert!(v.x > 1.0 && v.x < 3.5, "{v:?}");
        // 同じ位置なら動かない
        let Delta::Move(z) = drag_update(&d, &ray_at(&c, DVec3::new(0.5, 0.0, 0.0))).unwrap() else {
            panic!()
        };
        assert!(z.length() < 1e-9);
    }

    #[test]
    fn 平面ドラッグは平面の中だけ動く() {
        let c = cam();
        let b = Basis::world([1.0, 1.0, 0.0]);
        let d = drag_start(Handle::Plane(2), b, &ray_at(&c, DVec3::new(1.4, 1.4, 0.0)), &c).unwrap();
        let Delta::Move(v) = drag_update(&d, &ray_at(&c, DVec3::new(3.4, 0.4, 0.0))).unwrap() else {
            panic!()
        };
        assert!(
            (v.x - 2.0).abs() < 1e-6 && (v.y + 1.0).abs() < 1e-6 && v.z.abs() < 1e-9,
            "{v:?}"
        );
    }

    #[test]
    fn 回転角はリングの周りの角度() {
        let c = Camera {
            pitch: 89.0_f64.to_radians(),
            ..cam()
        };
        let b = Basis::world([0.0; 3]);
        let d = drag_start(Handle::Ring(2), b, &ray_at(&c, DVec3::new(2.0, 0.0, 0.0)), &c).unwrap();
        let Delta::Rotate { axis, rad } = drag_update(&d, &ray_at(&c, DVec3::new(0.0, 2.0, 0.0))).unwrap() else {
            panic!()
        };
        assert_eq!(axis, 2);
        assert!((rad - std::f64::consts::FRAC_PI_2).abs() < 1e-6, "{rad}");
    }

    #[test]
    fn 角度は半周を超えると巻き戻る() {
        assert!((wrap_angle(3.0 * std::f64::consts::PI / 2.0) + std::f64::consts::FRAC_PI_2).abs() < 1e-9);
        assert!((wrap_angle(0.3) - 0.3).abs() < 1e-12);
    }

    #[test]
    fn 増分スナップは軸の拘束を保つ() {
        let b = Basis::world([0.0; 3]);
        let Delta::Move(v) = snap_delta(Delta::Move(DVec3::new(1.234, 0.0, 0.0)), &b, Handle::Axis(0), 0.1, 15.0)
        else {
            panic!()
        };
        assert!((v.x - 1.2).abs() < 1e-9 && v.y == 0.0);
        let Delta::Rotate { rad, .. } = snap_delta(Delta::Rotate { axis: 2, rad: 0.5 }, &b, Handle::Ring(2), 0.1, 15.0)
        else {
            panic!()
        };
        assert!((rad.to_degrees() - 30.0).abs() < 1e-9, "{}", rad.to_degrees());
        assert_eq!(snap_value(0.26, 0.25), 0.25);
    }

    #[test]
    fn 数値入力は軸と平面の向きに当てはまる() {
        let b = Basis::rotated_z([0.0; 3], std::f64::consts::FRAC_PI_2);
        let Delta::Move(v) = numeric_delta(Handle::Axis(0), &b, Delta::Move(DVec3::ZERO), 2.0) else {
            panic!()
        };
        // ローカル X はワールドの +Y
        assert!(v.x.abs() < 1e-9 && (v.y - 2.0).abs() < 1e-9);
        let Delta::Move(v) = numeric_delta(Handle::Center, &b, Delta::Move(DVec3::new(3.0, 4.0, 0.0)), 10.0) else {
            panic!()
        };
        assert!((v.x - 6.0).abs() < 1e-9 && (v.y - 8.0).abs() < 1e-9);
        let Delta::Rotate { rad, .. } = numeric_delta(Handle::Ring(2), &b, Delta::Rotate { axis: 2, rad: 0.0 }, 90.0)
        else {
            panic!()
        };
        assert!((rad - std::f64::consts::FRAC_PI_2).abs() < 1e-9);
    }

    #[test]
    fn 画面の大きさはカメラ距離で補正される() {
        let near = Camera { distance: 5.0, ..cam() };
        let far = Camera {
            distance: 50.0,
            ..cam()
        };
        let px = |c: &Camera| {
            let len = screen_size(c, 600.0, c.target, 100.0);
            let a = c.project([0.0, 0.0, 0.0], 800.0, 600.0).unwrap();
            // 画面の右方向に L だけ離れた点が 100 px になる
            let r = view_dir(c).cross(DVec3::Z).normalize();
            let b = c.project((r * len).into(), 800.0, 600.0).unwrap();
            (b[0] - a[0]).hypot(b[1] - a[1])
        };
        assert!((px(&near) - 100.0).abs() < 0.5, "{}", px(&near));
        assert!((px(&far) - 100.0).abs() < 0.5, "{}", px(&far));
        assert!(screen_size(&far, 600.0, far.target, 100.0) > 5.0 * screen_size(&near, 600.0, near.target, 100.0));
    }

    #[test]
    fn 拾いは中央_軸_平面_リングを区別する() {
        let c = cam();
        let b = Basis::world([0.0; 3]);
        let scale = screen_size(&c, 600.0, [0.0; 3], 100.0);
        let at = |p: DVec3| c.project(p.into(), 800.0, 600.0).unwrap();
        let hit = |m, p: [f64; 2]| hit_3d(&c, (800.0, 600.0), &b, scale, m, [false, false, true], p);
        assert_eq!(hit(Mode::Move, at(DVec3::ZERO)), Some(Handle::Center));
        assert_eq!(hit(Mode::Move, at(DVec3::X * scale * 0.8)), Some(Handle::Axis(0)));
        assert_eq!(hit(Mode::Move, at(DVec3::Z * scale * 0.8)), Some(Handle::Axis(2)));
        let q = plane_quad(&b, 2, scale);
        let mid = (q[0] + q[2]) / 2.0;
        assert_eq!(hit(Mode::Move, at(mid)), Some(Handle::Plane(2)));
        assert_eq!(hit(Mode::Move, [5.0, 5.0]), None);
        let ring = ring_points(&b, 2, scale, 48)[7];
        assert_eq!(hit(Mode::Rotate, at(ring)), Some(Handle::Ring(2)));
        assert_eq!(hit(Mode::Rotate, at(DVec3::ZERO)), None);
        // 無効な軸のリングは拾わない
        assert_eq!(
            hit_3d(&c, (800.0, 600.0), &b, scale, Mode::Rotate, [false; 3], at(ring)),
            None
        );
    }

    #[test]
    fn 二次元の拾いとドラッグ() {
        let c = [200.0, 200.0];
        assert_eq!(hit_2d(c, [201.0, 199.0], true), Some(Handle::Center));
        assert_eq!(hit_2d(c, [240.0, 201.0], true), Some(Handle::Axis(0)));
        assert_eq!(hit_2d(c, [201.0, 160.0], true), Some(Handle::Axis(1)));
        let s = shape_2d(c);
        assert_eq!(hit_2d(c, s.rot, true), Some(Handle::Ring(2)));
        assert_eq!(hit_2d(c, s.rot, false), None);
        assert_eq!(hit_2d(c, [300.0, 300.0], true), None);
        assert_eq!(move_2d(Handle::Axis(0), [0.0, 0.0], [3.0, 4.0]), [3.0, 0.0]);
        assert_eq!(move_2d(Handle::Axis(1), [0.0, 0.0], [3.0, 4.0]), [0.0, 4.0]);
        assert_eq!(move_2d(Handle::Center, [1.0, 1.0], [3.0, 4.0]), [2.0, 3.0]);
        let a = angle_2d([0.0, 0.0], [1.0, 0.0], [0.0, 1.0]);
        assert!((a - std::f64::consts::FRAC_PI_2).abs() < 1e-9);
    }

    #[test]
    fn 強調は選択した図形だけに太線と半透明の塗りを重ねる() {
        let mut d = crate::Drawing::default();
        let (a, b) = (ElementId(1), ElementId(2));
        d.line(Some(a), [0.0, 0.0, 0.0, 1.0], [0.0, 0.0], [1.0, 0.0], 0.1);
        d.fill(
            Some(b),
            [0.0, 0.0, 0.0, 1.0],
            vec![vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0]]],
        );
        let h = highlight_items(&d, &[a], SEL_COLOR, 0.01);
        assert_eq!(h.len(), 2);
        assert!(h.iter().all(|i| i.id.is_none()));
        assert!(h[0].color[3] < 1.0 && h[1].color == SEL_COLOR);
        assert!(highlight_items(&d, &[b], SEL_COLOR, 0.01).len() > 2);
        assert!(highlight_items(&d, &[ElementId(9)], SEL_COLOR, 0.01).is_empty());
        let mut e = crate::Drawing::default();
        e.line(Some(a), [0.0; 4], [0.0, 0.0], [2.0, 0.0], 0.1);
        e.line(Some(b), [0.0; 4], [0.0, 0.0], [2.0, 0.0], 0.1);
        assert_eq!(e.pick_all([1.0, 0.0], 0.05), [b, a]);
    }

    #[test]
    fn 重なった候補はtabで巡回する() {
        let v = [10, 20, 30];
        assert_eq!(cycle(&v, None, 1), Some(10));
        assert_eq!(cycle(&v, Some(10), 1), Some(20));
        assert_eq!(cycle(&v, Some(30), 1), Some(10));
        assert_eq!(cycle(&v, Some(10), -1), Some(30));
        assert_eq!(cycle(&v, Some(99), 1), Some(10));
        assert_eq!(cycle::<i32>(&[], None, 1), None);
    }

    #[test]
    fn レイと箱の交差と凸包() {
        let r = Ray {
            o: DVec3::new(-5.0, 0.5, 0.5),
            d: DVec3::X,
        };
        assert_eq!(ray_aabb(&r, [0.0; 3], [1.0; 3]), Some(5.0));
        assert_eq!(ray_aabb(&r, [0.0, 2.0, 0.0], [1.0, 3.0, 1.0]), None);
        let h = convex_hull(vec![[0.0, 0.0], [2.0, 0.0], [1.0, 1.0], [2.0, 2.0], [0.0, 2.0]]);
        assert_eq!(h.len(), 4);
    }
}
