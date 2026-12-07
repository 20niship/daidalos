//! カメラ。z 上向き、注視点のまわりを回る。長さは m。

use daidalos_geom::Aabb;
use glam::{DMat4, DVec3, DVec4};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Camera {
    pub target: [f64; 3],
    /// 注視点から見た視点の方位(rad、+x から反時計回り)
    pub yaw: f64,
    /// 視点の仰角(rad)
    pub pitch: f64,
    pub distance: f64,
    /// 縦の画角(rad)。平行投影では見える高さを `distance` と合わせて決める
    pub fov_y: f64,
    pub ortho: bool,
}

/// ナビゲーションキューブの代わりの視点の切り替え
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preset {
    Top,
    Front,
    Right,
    Iso,
}

const MAX_PITCH: f64 = 89.9_f64.to_radians();

impl Default for Camera {
    fn default() -> Self {
        Camera {
            target: [0.0; 3],
            yaw: (-60.0_f64).to_radians(),
            pitch: 30.0_f64.to_radians(),
            distance: 100.0,
            fov_y: 40.0_f64.to_radians(),
            ortho: false,
        }
    }
}

impl Camera {
    pub fn eye(&self) -> [f64; 3] {
        let (cp, sp) = (self.pitch.cos(), self.pitch.sin());
        let t = self.target;
        let d = self.distance;
        [
            t[0] + d * cp * self.yaw.cos(),
            t[1] + d * cp * self.yaw.sin(),
            t[2] + d * sp,
        ]
    }

    /// 画面の右と上の方向(全体座標)
    fn axes(&self) -> (DVec3, DVec3) {
        let f = (DVec3::from(self.target) - DVec3::from(self.eye())).normalize();
        let r = f.cross(DVec3::Z).normalize();
        (r, r.cross(f))
    }

    /// 全体座標 → クリップ座標(wgpu の深度 0〜1)
    pub fn view_proj(&self, aspect: f64) -> DMat4 {
        let (_, up) = self.axes();
        let view = glam::dcamera::rh::view::look_at_mat4(self.eye().into(), self.target.into(), up);
        let (near, far) = (self.distance * 0.005, self.distance * 50.0);
        let proj = if self.ortho {
            let h = self.distance * (self.fov_y / 2.0).tan();
            glam::dcamera::rh::proj::directx::orthographic(-h * aspect, h * aspect, -h, h, -self.distance * 50.0, far)
        } else {
            glam::dcamera::rh::proj::directx::perspective(self.fov_y, aspect, near, far)
        };
        proj * view
    }

    /// 左ドラッグ: ピクセル単位の移動で回す
    pub fn orbit(&mut self, dx: f64, dy: f64) {
        self.yaw -= dx * 0.008;
        self.pitch = (self.pitch + dy * 0.008).clamp(-MAX_PITCH, MAX_PITCH);
    }

    /// 中・右ドラッグ: カーソルの下の点が付いてくるように注視点を動かす(高さ `h` ピクセルの画面)
    pub fn pan(&mut self, dx: f64, dy: f64, h: f64) {
        let per_px = 2.0 * self.distance * (self.fov_y / 2.0).tan() / h;
        let (r, u) = self.axes();
        let t = DVec3::from(self.target) - r * dx * per_px + u * dy * per_px;
        self.target = t.into();
    }

    /// ホイール: 1 段で 15% 寄る(負で離れる)
    pub fn zoom(&mut self, steps: f64) {
        self.distance = (self.distance * 0.85_f64.powf(steps)).max(0.1);
    }

    /// 外接箱が収まるように寄る(向きは変えない)
    pub fn fit(&mut self, b: &Aabb, aspect: f64) {
        if b.is_empty() {
            return;
        }
        let r = (0..3).map(|k| (b.max[k] - b.min[k]).powi(2)).sum::<f64>().sqrt() / 2.0;
        // 縦と横の画角の狭い方に外接球を収める
        let half = (self.fov_y / 2.0).min(((self.fov_y / 2.0).tan() * aspect).atan());
        self.target = b.center();
        self.distance = (r.max(0.02) / half.sin()) * 0.9;
    }

    pub fn preset(&mut self, p: Preset) {
        let (yaw, pitch, ortho) = match p {
            Preset::Top => (-90.0, 89.9, true),
            Preset::Front => (-90.0, 0.0, true),
            Preset::Right => (0.0, 0.0, true),
            Preset::Iso => (-60.0, 30.0, false),
        };
        self.yaw = f64::to_radians(yaw);
        self.pitch = f64::to_radians(pitch);
        self.ortho = ortho;
    }

    /// 画面(`w × h` px)の `(px, py)` が指す、高さ `z` の水平面(作業平面)上の点。水平面と交わらなければ `None`
    pub fn plane_point(&self, w: f64, h: f64, px: f64, py: f64, z: f64) -> Option<[f64; 2]> {
        let inv = self.view_proj(w / h).inverse();
        let (nx, ny) = (px / w * 2.0 - 1.0, 1.0 - py / h * 2.0);
        let un = |d: f64| {
            let p = inv * DVec4::new(nx, ny, d, 1.0);
            DVec3::new(p.x / p.w, p.y / p.w, p.z / p.w)
        };
        let (a, b) = (un(0.0), un(1.0));
        let d = b - a;
        if d.z.abs() < 1e-12 {
            return None;
        }
        let t = (z - a.z) / d.z;
        (t > 0.0).then_some([a.x + d.x * t, a.y + d.y * t])
    }

    /// 全体座標の点の画面上の位置(ピクセル、左上原点)。視点の後ろなら `None`
    pub fn project(&self, p: [f64; 3], w: f64, h: f64) -> Option<[f64; 2]> {
        let c = self.view_proj(w / h) * DVec4::new(p[0], p[1], p[2], 1.0);
        if c.w <= 0.0 {
            return None;
        }
        Some([(c.x / c.w + 1.0) / 2.0 * w, (1.0 - c.y / c.w) / 2.0 * h])
    }
}

/// 視錐台。`view_proj` の行から 6 平面を取り出す(Gribb–Hartmann)
pub struct Frustum([DVec4; 6]);

impl Frustum {
    pub fn new(m: &DMat4) -> Frustum {
        let r = [0, 1, 2, 3].map(|i| m.row(i));
        // wgpu の深度は 0〜1 なので近い面は z ≥ 0
        Frustum([r[3] + r[0], r[3] - r[0], r[3] + r[1], r[3] - r[1], r[2], r[3] - r[2]])
    }

    /// 外接箱が視錐台に少しでも入るか(保守的)
    pub fn intersects(&self, b: &Aabb) -> bool {
        self.0.iter().all(|p| {
            let x = if p.x >= 0.0 { b.max[0] } else { b.min[0] };
            let y = if p.y >= 0.0 { b.max[1] } else { b.min[1] };
            let z = if p.z >= 0.0 { b.max[2] } else { b.min[2] };
            p.x * x + p.y * y + p.z * z + p.w >= 0.0
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_then_project_center() {
        let b = Aabb {
            min: [-40.0, -20.0, 0.0],
            max: [40.0, 20.0, 12.0],
        };
        let mut c = Camera::default();
        c.fit(&b, 1.6);
        let p = c.project(b.center(), 1600.0, 1000.0).unwrap();
        assert!((p[0] - 800.0).abs() < 1e-6 && (p[1] - 500.0).abs() < 1e-6);
        // 8 頂点が全部画面に入る
        for q in daidalos_geom::Mesh::cuboid(&b).positions {
            let s = c.project(q, 1600.0, 1000.0).unwrap();
            assert!(
                (0.0..=1600.0).contains(&s[0]) && (0.0..=1000.0).contains(&s[1]),
                "{s:?}"
            );
        }
        let f = Frustum::new(&c.view_proj(1.6));
        assert!(f.intersects(&b));
        let far = Aabb {
            min: [1e4, 1e4, 0.0],
            max: [1e4 + 1.0, 1e4 + 1.0, 1.0],
        };
        assert!(!f.intersects(&far));
    }
}
