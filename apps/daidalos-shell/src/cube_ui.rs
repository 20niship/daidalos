//! ViewCube の拡張(右クリックメニュー・ホーム設定・向き固定)と、3D の断面ボックスの各面ドラッグ。

use daidalos_view::Camera;
use daidalos_viewer::{Button, Input};
use egui::{Stroke, Ui, pos2};

use crate::app::Shell;

#[derive(Default)]
pub struct CubeUi {
    /// ホームのカメラ(`None` は等角)
    pub home: Option<Camera>,
    /// 向き(方位, 仰角)を固定している間は、回転しても戻す
    pub lock: Option<(f64, f64)>,
    /// ドラッグ中の断面ボックスの面(0..6 = 軸 × 最小/最大)と、前回の画面位置
    sec_drag: Option<(usize, [f64; 2])>,
}

/// 箱の 6 面の中心(面の番号 = 軸 * 2 + (最大なら 1))
pub fn face_centers(b: &daidalos_geom::Aabb) -> [[f64; 3]; 6] {
    let c = [0, 1, 2].map(|k| (b.min[k] + b.max[k]) / 2.0);
    std::array::from_fn(|i| {
        let mut p = c;
        p[i / 2] = if i % 2 == 0 { b.min[i / 2] } else { b.max[i / 2] };
        p
    })
}

/// 面をマウスの移動量(画面 px)だけ動かしたときの、その軸の座標の変化(m)。軸の画面上の向きへ射影する
pub fn drag_delta(cam: &Camera, at: [f64; 3], axis: usize, w: f64, h: f64, dpx: [f64; 2]) -> f64 {
    let mut q = at;
    q[axis] += 1.0;
    let (Some(a), Some(b)) = (cam.project(at, w, h), cam.project(q, w, h)) else {
        return 0.0;
    };
    let d = [b[0] - a[0], b[1] - a[1]];
    let n = d[0] * d[0] + d[1] * d[1];
    if n < 1e-9 {
        0.0
    } else {
        (dpx[0] * d[0] + dpx[1] * d[1]) / n
    }
}

impl Shell {
    /// 断面ボックスの面の取っ手の位置(ビューポート内の物理 px)
    pub fn section_handles_pub(&self) -> Vec<(usize, [f64; 2])> {
        self.section_handles()
    }

    fn section_handles(&self) -> Vec<(usize, [f64; 2])> {
        let (Some(b), Some(r)) = (self.app.view.section, self.app.rects().0) else {
            return vec![];
        };
        if self.app.cut_mode().is_some() {
            return vec![];
        }
        face_centers(&b)
            .iter()
            .enumerate()
            .filter_map(|(i, c)| {
                let p = self.app.view.camera.project(*c, r.w as f64, r.h as f64)?;
                Some((i, [p[0] + r.x as f64, p[1] + r.y as f64]))
            })
            .collect()
    }

    /// 取っ手のドラッグ。処理したら真(ビューの回転などへ渡さない)
    pub fn section_event(&mut self, i: &Input) -> bool {
        let Some(r) = self.app.rects().0 else { return false };
        match *i {
            Input::Down(Button::Left, x, y) if self.app.tool.is_none() => {
                let hit = self
                    .section_handles()
                    .into_iter()
                    .find(|(_, p)| (p[0] - x).hypot(p[1] - y) < 12.0);
                self.cube.sec_drag = hit.map(|(k, _)| (k, [x, y]));
                self.cube.sec_drag.is_some()
            }
            Input::Move(x, y) => {
                let Some((k, last)) = self.cube.sec_drag else {
                    return false;
                };
                let Some(mut b) = self.app.view.section else {
                    return true;
                };
                let (axis, max) = (k / 2, k % 2 == 1);
                let at = face_centers(&b)[k];
                let d = drag_delta(
                    &self.app.view.camera,
                    at,
                    axis,
                    r.w as f64,
                    r.h as f64,
                    [x - last[0], y - last[1]],
                );
                if max {
                    b.max[axis] = (b.max[axis] + d).max(b.min[axis] + 0.05);
                } else {
                    b.min[axis] = (b.min[axis] + d).min(b.max[axis] - 0.05);
                }
                self.cube.sec_drag = Some((k, [x, y]));
                self.set_section(b);
                true
            }
            Input::Up(Button::Left, ..) if self.cube.sec_drag.is_some() => {
                self.cube.sec_drag = None;
                true
            }
            _ => false,
        }
    }

    pub fn set_section(&mut self, b: daidalos_geom::Aabb) {
        let _ = self.app.run_line(&format!(
            "section {} {} {} {} {} {}",
            b.min[0], b.min[1], b.min[2], b.max[0], b.max[1], b.max[2]
        ));
    }

    /// 向き固定を保つ(毎フレーム)
    pub fn cube_enforce(&mut self) {
        if let Some((y, p)) = self.cube.lock {
            let c = &mut self.app.view.camera;
            (c.yaw, c.pitch) = (y, p);
        }
    }

    /// 断面ボックスの枠線と各面の取っ手
    pub fn section_overlay(&self, ui: &Ui, rect: egui::Rect) {
        let (Some(b), Some(r)) = (self.app.view.section, self.app.rects().0) else {
            return;
        };
        if self.app.cut_mode().is_some() {
            return;
        }
        let ppp = ui.ctx().pixels_per_point();
        let cam = &self.app.view.camera;
        let q = |p: [f64; 3]| {
            let s = cam.project(p, r.w as f64, r.h as f64)?;
            Some(pos2(
                rect.min.x + (s[0] as f32 + r.x) / ppp,
                rect.min.y + (s[1] as f32 + r.y) / ppp,
            ))
        };
        let col = egui::Color32::from_rgb(255, 170, 40);
        let corner = |c: usize| {
            [
                if c & 1 == 0 { b.min[0] } else { b.max[0] },
                if c & 2 == 0 { b.min[1] } else { b.max[1] },
                if c & 4 == 0 { b.min[2] } else { b.max[2] },
            ]
        };
        let p = ui.painter();
        for a in 0..8usize {
            for k in 0..3 {
                let c = a ^ (1 << k);
                if a < c
                    && let (Some(s), Some(e)) = (q(corner(a)), q(corner(c)))
                {
                    p.line_segment([s, e], Stroke::new(1.5, col));
                }
            }
        }
        for (i, c) in face_centers(&b).iter().enumerate() {
            if let Some(s) = q(*c) {
                let on = self.cube.sec_drag.is_some_and(|d| d.0 == i);
                p.circle(
                    s,
                    if on { 7.0 } else { 5.5 },
                    col,
                    Stroke::new(1.5, egui::Color32::WHITE),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 面のドラッグは軸の向きへ射影される() {
        let cam = Camera::default();
        let at = [0.0; 3];
        // X 軸を画面上で +dx 動かすと、軸の画面ベクトルに沿って座標が増える
        let (w, h) = (800.0, 600.0);
        let a = cam.project(at, w, h).unwrap();
        let b = cam.project([1.0, 0.0, 0.0], w, h).unwrap();
        let d = drag_delta(&cam, at, 0, w, h, [b[0] - a[0], b[1] - a[1]]);
        assert!((d - 1.0).abs() < 1e-9, "{d}");
        // 画面の動きが軸に直交なら変わらない
        let v = [b[1] - a[1], -(b[0] - a[0])];
        assert!(drag_delta(&cam, at, 0, w, h, v).abs() < 1e-9);
    }
}
