//! ビューポート周りの幾何(egui 非依存): カーソルの座標、ナビゲーションキューブ。

use daidalos_view::{Camera, Preset};
use daidalos_render::Xform2;
use glam::{DVec3, DVec4};

/// 3D ビュー(画面 `w × h` px)のカーソルが指す、地面(z = 0)の点(m)。地面と交わらなければ `None`
pub fn ground_point(cam: &Camera, w: f64, h: f64, px: f64, py: f64) -> Option<[f64; 2]> {
    let inv = cam.view_proj(w / h).inverse();
    let (nx, ny) = (px / w * 2.0 - 1.0, 1.0 - py / h * 2.0);
    let un = |z: f64| {
        let p = inv * DVec4::new(nx, ny, z, 1.0);
        DVec3::new(p.x / p.w, p.y / p.w, p.z / p.w)
    };
    let (a, b) = (un(0.0), un(1.0));
    let d = b - a;
    if d.z.abs() < 1e-12 {
        return None;
    }
    let t = -a.z / d.z;
    (t > 0.0).then(|| {
        let p = a + d * t;
        [p.x, p.y]
    })
}

/// 平面図(縮尺 `scale` の分母)のカーソルの位置(m)。図面は用紙の mm
pub fn plan_point(sheet: &Xform2, scale: f64, px: f64, py: f64) -> [f64; 2] {
    let x = (px - sheet.origin[0]) / sheet.scale;
    let y = if sheet.flip_y {
        (sheet.origin[1] - py) / sheet.scale
    } else {
        (py - sheet.origin[1]) / sheet.scale
    };
    [x * scale / 1000.0, y * scale / 1000.0]
}

#[derive(Clone, Debug, PartialEq)]
pub struct Face {
    pub label: &'static str,
    /// 画面の 4 頂点(箱の中の座標 0〜1)
    pub poly: [[f64; 2]; 4],
    pub preset: Preset,
}

/// ナビゲーションキューブの、視点から見える面。箱は 1 × 1 の正方形に収める
pub fn cube_faces(cam: &Camera) -> Vec<Face> {
    let mut c = *cam;
    c.target = [0.0; 3];
    c.distance = 6.0;
    c.ortho = false;
    let eye = DVec3::from(c.eye());
    // (ラベル, 外向き法線, プリセット)。+z 上、-y が正面、+x が右
    let faces = [
        ("上", DVec3::Z, Preset::Top),
        ("前", -DVec3::Y, Preset::Front),
        ("右", DVec3::X, Preset::Right),
        ("下", -DVec3::Z, Preset::Top),
        ("後", DVec3::Y, Preset::Front),
        ("左", -DVec3::X, Preset::Right),
    ];
    faces
        .into_iter()
        .filter(|(_, n, _)| eye.dot(*n) > 1.0)
        .filter_map(|(label, n, preset)| {
            let (u, v) = if n.z.abs() > 0.5 {
                (DVec3::X, DVec3::Y)
            } else if n.y.abs() > 0.5 {
                (DVec3::X, DVec3::Z)
            } else {
                (DVec3::Y, DVec3::Z)
            };
            let q = |a: f64, b: f64| {
                let p = n + u * a + v * b;
                c.project([p.x, p.y, p.z], 1.0, 1.0)
            };
            Some(Face {
                label,
                poly: [q(-1.0, -1.0)?, q(1.0, -1.0)?, q(1.0, 1.0)?, q(-1.0, 1.0)?],
                preset,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 画面中央は注視点の下の地面() {
        let cam = Camera::default();
        let p = ground_point(&cam, 800.0, 600.0, 400.0, 300.0).unwrap();
        assert!(p[0].abs() < 1e-6 && p[1].abs() < 1e-6, "{p:?}");
    }

    #[test]
    fn 空を向く画素は地面と交わらない() {
        let cam = Camera {
            pitch: 5.0_f64.to_radians(),
            ..Camera::default()
        };
        assert!(ground_point(&cam, 800.0, 600.0, 400.0, 0.0).is_none());
    }

    #[test]
    fn 平面図の座標は縮尺で_m_に戻る() {
        let s = Xform2 {
            origin: [100.0, 500.0],
            scale: 2.0,
            flip_y: true,
        };
        // 用紙 50 mm × 50 mm = 1 : 200 で 10 m × 10 m
        let p = plan_point(&s, 200.0, 200.0, 400.0);
        assert!((p[0] - 10.0).abs() < 1e-9 && (p[1] - 10.0).abs() < 1e-9, "{p:?}");
    }

    #[test]
    fn キューブは見える面だけ_上からなら上だけ() {
        let mut cam = Camera::default();
        cam.preset(Preset::Top);
        let f = cube_faces(&cam);
        assert_eq!(f.iter().map(|f| f.label).collect::<Vec<_>>(), ["上"]);
        cam.preset(Preset::Iso);
        assert_eq!(cube_faces(&cam).len(), 3);
    }
}
