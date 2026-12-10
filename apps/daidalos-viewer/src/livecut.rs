//! 動的な断面(ライブカット)。状態は `section_cut`(切断線)と `view.ext.cut`(奥行き・向き・水平か)で、保存したビューは `live_view`。

use std::time::{Duration, Instant};

use daidalos_arch::cutview::{self, CutOpts};
use daidalos_core::ElementId;
use daidalos_view::{SectionExt, ViewKind};
use serde_json::{Value, json};

use crate::{App, Layout};

/// ドラッグ中に図面を作り直す最小の間隔
const DRAG_INTERVAL: Duration = Duration::from_millis(40);

/// 切断の種類(UI の切替)
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CutMode {
    /// 鉛直断面: 切断線 a → b
    Vertical([f64; 2], [f64; 2]),
    /// 水平断面: 高さ z
    Horizontal(f64),
}

impl App {
    /// 今のライブカット(なければ `None`)
    pub fn cut_mode(&self) -> Option<CutMode> {
        let ext = self.view.ext.cut?;
        match self.section_cut {
            Some((a, b)) => Some(CutMode::Vertical(a, b)),
            None if ext.horizontal => Some(CutMode::Horizontal(self.plan_level)),
            None => None,
        }
    }

    /// 切断の設定(奥行き・向き)
    pub fn cut_ext(&self) -> SectionExt {
        self.view.ext.cut.unwrap_or_default()
    }

    /// 2D の断面図の作り方(鉛直断面のとき)
    pub fn cut_opts(&self) -> CutOpts {
        let c = self.cut_ext();
        CutOpts {
            depth: c.depth,
            flip: c.flip,
            draft: self.cut_drag,
        }
    }

    /// 切断を始める(または切断線を置き換える)。3D と 2D を並べる
    pub fn cut_start(&mut self, mode: CutMode, ext: SectionExt) {
        let first = self.cut_mode().is_none();
        self.view.ext.cut = Some(SectionExt {
            horizontal: matches!(mode, CutMode::Horizontal(_)),
            ..ext
        });
        match mode {
            CutMode::Vertical(a, b) => self.section_cut = Some((a, b)),
            CutMode::Horizontal(z) => {
                self.section_cut = None;
                self.plan_level = z;
            }
        }
        self.sheet_kind = None;
        self.custom_sheet = None;
        self.set_layout(Layout::Split);
        if first {
            self.sheet = None;
        }
        self.cut_apply();
    }

    /// 切断を終える(3D の切り箱も外す)
    pub fn cut_off(&mut self) {
        if self.view.ext.cut.take().is_some() {
            self.view.section = None;
        }
        self.section_cut = None;
        self.live_view = None;
        self.cut_drag = false;
        self.invalidate_plan();
    }

    /// 保存済みのビュー(断面図)を開いたとき、切断の状態を組み直す
    pub fn cut_resume(&mut self, view: Option<ElementId>) {
        self.live_view = view;
        self.cut_drag = false;
        if let Some((a, b)) = self.section_cut {
            let ext = self.view.ext.cut.unwrap_or_default();
            self.cut_start(
                CutMode::Vertical(a, b),
                SectionExt {
                    horizontal: false,
                    ..ext
                },
            );
        }
    }

    /// 3D の切り箱を作り直し、2D を作り直す印をつける(ドラッグ中は間引く)
    pub fn cut_apply(&mut self) {
        let model = self.scene.bounds;
        let ext = self.cut_ext();
        self.view.section = match self.cut_mode() {
            Some(CutMode::Vertical(a, b)) => Some(cutview::cut_box(&model, a, b, self.cut_opts())),
            Some(CutMode::Horizontal(z)) => Some(cutview::cut_box_h(&model, z, ext.flip)),
            None => self.view.section,
        };
        self.cut_dirty = true;
    }

    /// 毎フレーム: 変更があれば 2D を作り直す。ドラッグ中は一定の間隔で間引く
    pub(crate) fn cut_tick(&mut self) {
        if !self.cut_dirty {
            return;
        }
        if self.cut_drag && self.cut_at.is_some_and(|t| t.elapsed() < DRAG_INTERVAL) {
            return;
        }
        self.cut_dirty = false;
        self.cut_at = Some(Instant::now());
        self.invalidate_plan();
    }

    /// 切断位置を切断線の法線方向に `d`(m)動かす(水平断面なら高さ)。`drag` ならドラッグ中(下書きの図)
    pub fn cut_move(&mut self, d: f64, drag: bool) {
        match self.cut_mode() {
            Some(CutMode::Vertical(a, b)) => {
                let (a, b) = cutview::shifted(a, b, d);
                self.section_cut = Some((a, b));
            }
            Some(CutMode::Horizontal(z)) => self.plan_level = z + d,
            None => return,
        }
        self.cut_drag = drag;
        self.cut_apply();
    }

    /// ドラッグの終わり: 精密な図を作り、保存したビューがあれば切断位置を書き戻す(1 つの Undo)
    pub fn cut_commit(&mut self) {
        self.cut_drag = false;
        self.cut_apply();
        let (Some(id), Some(CutMode::Vertical(a, b))) = (self.live_view, self.cut_mode()) else {
            return;
        };
        let Some(name) = daidalos_view::views(&self.doc)
            .into_iter()
            .find(|v| v.0 == id)
            .map(|v| v.1)
        else {
            return;
        };
        let c = self.cut_ext();
        let saved = daidalos_view::views(&self.doc)
            .into_iter()
            .find(|v| v.0 == id)
            .map(|v| v.2);
        let same = saved.is_some_and(|d| {
            d.kind == ViewKind::Section { a, b } && d.ext.cut.map(|x| (x.depth, x.flip)) == Some((c.depth, c.flip))
        });
        if same {
            return;
        }
        self.command_args(
            "arch.sectionview",
            json!({"x0": a[0], "y0": a[1], "x1": b[0], "y1": b[1], "depth": c.depth, "flip": c.flip, "name": name}),
        );
    }

    /// `arch.sectionview` の実行後(ビューを保存した後)に、そのビューをライブカットとして開く
    pub(crate) fn cut_from_command(&mut self, args: &Value) {
        let n = |k: &str| args.get(k).and_then(Value::as_f64).unwrap_or(0.0);
        let ext = SectionExt {
            depth: args
                .get("depth")
                .and_then(Value::as_f64)
                .unwrap_or(self.cut_ext().depth)
                .max(0.01),
            flip: args.get("flip").and_then(Value::as_bool).unwrap_or(false),
            horizontal: false,
        };
        let (a, b) = ([n("x0"), n("y0")], [n("x1"), n("y1")]);
        self.live_view = args
            .get("name")
            .and_then(Value::as_str)
            .and_then(|nm| daidalos_view::views(&self.doc).into_iter().find(|v| v.1 == nm))
            .or_else(|| {
                daidalos_view::views(&self.doc)
                    .into_iter()
                    .filter(|v| matches!(v.2.kind, ViewKind::Section { .. }))
                    .max_by_key(|v| v.0)
            })
            .map(|v| v.0);
        self.cut_start(CutMode::Vertical(a, b), ext);
        // 断面線は 1 本ずつ引く(続けて引くときはもう一度ツールを呼ぶ)
        self.tool = None;
    }

    /// 近くの壁・通り芯の線(始点・終点・クリック側へ寄せた面の線)。壁なら厚みの半分だけクリック側に寄せる
    pub fn face_line_at(&self, w: [f64; 2], tol: f64) -> Option<([f64; 2], [f64; 2], bool)> {
        let near = |a: [f64; 2], b: [f64; 2]| {
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let l2 = (dx * dx + dy * dy).max(1e-12);
            let t = (((w[0] - a[0]) * dx + (w[1] - a[1]) * dy) / l2).clamp(0.0, 1.0);
            let q = [a[0] + dx * t, a[1] + dy * t];
            (
                (w[0] - q[0]).hypot(w[1] - q[1]),
                (dx * (w[1] - a[1]) - dy * (w[0] - a[0])).signum(),
            )
        };
        let walls = daidalos_arch::walls(&self.doc)
            .into_iter()
            .map(|x| (x.1.start, x.1.end, x.1.thickness / 2.0));
        let grids = daidalos_arch::grid_lines(&self.doc)
            .into_iter()
            .map(|g| (g.0, g.1, 0.0));
        walls
            .chain(grids)
            .map(|(a, b, h)| (near(a, b), a, b, h))
            .filter(|x| x.0.0 <= tol.max(x.3))
            .min_by(|x, y| x.0.0.total_cmp(&y.0.0))
            .map(|((_, side), a, b, h)| {
                // 面の線: クリック側(左なら +法線)へ h 寄せる。見る向きはクリック側から壁へ(左側のクリックなら反転)
                let (a2, b2) = cutview::shifted(a, b, h * side);
                (a2, b2, side > 0.0)
            })
    }

    /// `core.cut`: 断面の操作。`mode`(vertical / horizontal)・`x0 y0 x1 y1`・`z`・`depth`・`flip`・`move`・`along`(壁・通り芯の名前)・`save`・`off`
    pub(crate) fn cut_command(&mut self, args: &Value) {
        let num = |k: &str| args.get(k).and_then(Value::as_f64);
        if args.get("off").and_then(Value::as_bool) == Some(true) {
            self.cut_off();
            self.status = "断面: オフ".into();
            return;
        }
        let mut ext = self.cut_ext();
        if let Some(d) = num("depth") {
            ext.depth = d.max(0.01);
        }
        if let Some(f) = args.get("flip").and_then(Value::as_bool) {
            ext.flip = f;
        }
        let along = args.get("along").and_then(Value::as_str).and_then(|nm| {
            let id = self.element(nm)?;
            let w = self.doc.get::<daidalos_arch::WallDef>(id).map(|w| (w.start, w.end));
            let g = self
                .doc
                .get::<daidalos_core::components::GridLine>(id)
                .map(|g| (g.start, g.end));
            w.or(g)
        });
        let two = |a: &str, b: &str| Some([num(a)?, num(b)?]);
        if let Some((a, b)) = along.or_else(|| Some((two("x0", "y0")?, two("x1", "y1")?))) {
            self.cut_start(CutMode::Vertical(a, b), ext);
            self.live_view = None;
        } else if args.get("mode").and_then(Value::as_str) == Some("horizontal") || num("z").is_some() {
            let z = num("z").unwrap_or(self.plan_level);
            self.cut_start(CutMode::Horizontal(z), ext);
        } else if self.cut_mode().is_some() {
            self.view.ext.cut = Some(ext);
            if let Some(d) = num("move") {
                self.cut_move(d, false);
            }
            self.cut_apply();
        } else {
            self.status = "断面がありません(断面線を引くか、mode / z / x0 y0 x1 y1 を指定)".into();
            return;
        }
        if args.get("save").and_then(Value::as_bool) == Some(true) {
            self.cut_save_as(args.get("name").and_then(Value::as_str));
        }
        if let Some(path) = args.get("export").and_then(Value::as_str).filter(|p| !p.is_empty()) {
            match self.cut_export(std::path::Path::new(path)) {
                Ok(m) => self.status = m,
                Err(e) => {
                    self.status = e.clone();
                    self.last_error = Some(e);
                }
            }
            return;
        }
        self.status = match self.cut_mode() {
            Some(CutMode::Vertical(a, b)) => format!(
                "鉛直断面 ({:.2}, {:.2}) → ({:.2}, {:.2}) 奥行き {:.1} m{}",
                a[0],
                a[1],
                b[0],
                b[1],
                ext.depth,
                if ext.flip { "(反転)" } else { "" }
            ),
            Some(CutMode::Horizontal(z)) => format!("水平断面 z = {z:.2} m"),
            None => "断面: オフ".into(),
        };
    }

    /// ライブカットをビューとして保存(なければ新規、あれば切断位置を更新)
    pub fn cut_save(&mut self) {
        self.cut_save_as(None);
    }

    /// 名前を付けて保存(`None` は自動の名前)
    pub fn cut_save_as(&mut self, name: Option<&str>) {
        match self.cut_mode() {
            Some(CutMode::Vertical(..)) if self.live_view.is_some() => self.cut_commit(),
            Some(CutMode::Vertical(a, b)) => {
                let c = self.cut_ext();
                let mut args =
                    json!({"x0": a[0], "y0": a[1], "x1": b[0], "y1": b[1], "depth": c.depth, "flip": c.flip});
                if let Some(n) = name {
                    args["name"] = json!(n);
                }
                self.command_args("arch.sectionview", args);
            }
            Some(CutMode::Horizontal(z)) => {
                let name = name.map_or_else(|| format!("水平断面 z={z:.2}"), String::from);
                let mut def = self.view.to_def(ViewKind::Plan { elevation: z }, crate::SCALE as u32);
                def.ext.cut = self.view.ext.cut;
                daidalos_view::save_view(crate::dm(&mut self.doc, &mut self.plan_job), &name, def);
                self.status = format!("ビュー {name} を保存");
            }
            None => {}
        }
    }

    /// 2D の断面図(今の切断設定)。水平断面や切断なしなら `None`
    pub(crate) fn cut_sheet(&self) -> Option<daidalos_view::Drawing> {
        let CutMode::Vertical(a, b) = self.cut_mode()? else {
            return None;
        };
        Some(cutview::cut_drawing(
            &self.doc,
            &self.geom,
            a,
            b,
            crate::SCALE,
            self.cut_opts(),
        ))
    }

    /// 2D の断面図を書き出す。形式は拡張子(dxf・svg・pdf)で決める
    pub fn cut_export(&mut self, path: &std::path::Path) -> Result<String, String> {
        let drag = std::mem::replace(&mut self.cut_drag, false);
        let d = match self.cut_mode() {
            Some(CutMode::Vertical(..)) => self.cut_sheet(),
            _ => self.drawing_now(),
        }
        .ok_or("書き出す断面がありません")?;
        self.cut_drag = drag;
        let bytes = match path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_lowercase)
            .as_deref()
        {
            Some("dxf") => daidalos_io::dxf::drawing_to_dxf(&d, &self.doc, crate::SCALE).into_bytes(),
            Some("svg") => d.to_svg(crate::SCALE).into_bytes(),
            Some("pdf") => daidalos_view::pdf::drawings_to_pdf(&[("断面図".to_string(), d.clone())]),
            _ => return Err("拡張子は .dxf・.svg・.pdf のどれかにしてください".into()),
        };
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        std::fs::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(format!(
            "断面図を書き出しました: 図形 {} → {}",
            d.items.len(),
            path.display()
        ))
    }

    /// テスト用: シーンを作ってカメラを合わせる(画面なしで 3D のクリックを試すため)
    pub fn ensure_scene_for_test(&mut self) {
        self.scene = daidalos_render::Scene::build(&self.doc);
        self.scene_dirty = false;
        let asp = self.rects().0.map_or(1.6, |r| r.w as f64 / r.h as f64);
        self.view.camera.fit(&self.scene.bounds, asp);
    }

    /// 今の 2D の図面を(必要なら作り直して)取り出す。テスト・書き出し用
    pub fn drawing_now(&mut self) -> Option<daidalos_view::Drawing> {
        self.cut_tick();
        self.ensure_plan();
        self.plan.clone()
    }

    /// 3D に重ねる切断線の描画用: (始点, 終点, 見る向きの法線)
    pub fn cut_overlay_geom(&self) -> Option<([f64; 2], [f64; 2], [f64; 2])> {
        let CutMode::Vertical(a, b) = self.cut_mode()? else {
            return None;
        };
        let (o, e, n, len) = cutview::frame(a, b, self.cut_ext().flip);
        Some((o, [o[0] + e[0] * len, o[1] + e[1] * len], n))
    }
}
