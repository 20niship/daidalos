//! ビューアの状態機械。窓(winit)からもスクリプトからも同じ [`Input`] を [`App::event`] に入れて動かす。

mod plugins;
pub mod script;

pub use plugins::IMPLEMENTED;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use daidalos_command::{Context, Source, kind_label};
use daidalos_contrib::{Dispatch, Host};
use daidalos_core::components::{Kind, Name};
use daidalos_core::{Document, ElementId};
use daidalos_dag::Dag;
use daidalos_geom::{Aabb, Geom};
use daidalos_render::{Frame, Rect, Renderer, Scene, Sheet, Xform2};
use daidalos_view::{Anchor, Drawing, Preset, Style, ViewKind, ViewState};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Left,
    Middle,
    Right,
}

/// 入力。winit のイベントもスクリプトの行もこれに直す
#[derive(Clone, Debug, PartialEq)]
pub enum Input {
    Down(Button, f64, f64),
    Up(Button, f64, f64),
    Move(f64, f64),
    /// 上に回すと正
    Wheel(f64, f64, f64),
    Modifiers {
        shift: bool,
        ctrl: bool,
    },
    /// 正規化したキー名(`F`、`Esc`、`Ctrl Z`、`Shift 1` など)
    Key(String),
    Resize(u32, u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    ThreeD,
    Plan,
    /// 上 60% が 3D、下 40% が平面図
    Split,
}

/// カテゴリの表示切替(Shift + 1〜6)
pub const CATEGORIES: [&str; 6] = ["構造柱", "構造フレーム", "外壁", "生産設備", "配管", "通り芯"];

pub const SCALE: f64 = 200.0;

#[derive(Default)]
struct Mouse {
    down: Option<(Button, [f64; 2])>,
    last: [f64; 2],
    dragged: bool,
    shift: bool,
    ctrl: bool,
}

pub struct App {
    pub title: String,
    pub doc: Document,
    dag: Dag,
    pub geom: Geom,
    host: Host,
    /// 今のワークスペース(when の `workspace` に入る)
    pub workspace: String,
    /// struct.section に渡す選択(コマンドの引数に選択はないので共有する)
    selection: Arc<Mutex<Vec<ElementId>>>,
    pub view: ViewState,
    pub scene: Scene,
    scene_dirty: bool,
    pub layout: Layout,
    pub plan: Option<Drawing>,
    pub sheet: Option<Xform2>,
    /// 2D 図面の配色(シェルがテーマから入れる)
    pub palette: daidalos_render::DrawingPalette,
    pub size: (u32, u32),
    mouse: Mouse,
    pending_pick: Option<([f64; 2], bool)>,
    pub status: String,
    /// 直前のフレームの描画時間(ms、GPU の完了まで)
    pub frame_ms: f64,
    pub overlay: bool,
    view_index: usize,
    /// 開いた時点の Undo の数。モデルを作った Tx までは戻さない
    base_undo: usize,
}

impl App {
    pub fn new(title: &str, doc: Document, dag: Dag, geom: Geom, size: (u32, u32)) -> App {
        let selection = Arc::new(Mutex::new(Vec::new()));
        let mut host = Host::load(&[repo().join("domains"), repo().join("plugins")]);
        host.set_loader(
            daidalos_command::Tier::Native,
            Arc::new(plugins::Builtin {
                selection: selection.clone(),
                geom: geom.clone(),
            }),
        );
        daidalos_py::register(&mut host);
        let scene = Scene::build(&doc);
        let doc_undo = doc.undo_len();
        let mut view = ViewState::default();
        view.camera.fit(&scene.bounds, size.0 as f64 / size.1 as f64);
        App {
            title: title.into(),
            doc,
            dag,
            geom,
            host,
            workspace: "struct".into(),
            selection,
            view,
            scene,
            scene_dirty: false,
            layout: Layout::ThreeD,
            plan: None,
            sheet: None,
            palette: Default::default(),
            size,
            mouse: Mouse::default(),
            pending_pick: None,
            status: "クリックで選択、Shift+クリックで追加、Esc で解除".into(),
            frame_ms: 0.0,
            overlay: true,
            view_index: 0,
            base_undo: doc_undo,
        }
    }

    pub fn factory2(size: (u32, u32)) -> App {
        let (doc, dag, geom) = daidalos_testkit::factory2_with_geometry(None);
        App::new("factory2(第2工場)", doc, dag, geom, size)
    }

    pub fn dummy(n: usize, size: (u32, u32)) -> App {
        let (doc, dag, geom) = daidalos_testkit::dummy_factory_with_geometry(n);
        App::new(&format!("ダミー工場 {n} 要素"), doc, dag, geom, size)
    }

    /// 3D と平面図の範囲
    pub fn rects(&self) -> (Option<Rect>, Option<Rect>) {
        let (w, h) = (self.size.0 as f32, self.size.1 as f32);
        let r = |y0: f32, y1: f32| Rect {
            x: 0.0,
            y: y0,
            w,
            h: y1 - y0,
        };
        match self.layout {
            Layout::ThreeD => (Some(r(0.0, h)), None),
            Layout::Plan => (None, Some(r(0.0, h))),
            Layout::Split => (Some(r(0.0, (h * 0.6).round())), Some(r((h * 0.6).round(), h))),
        }
    }

    fn aspect3d(&self) -> f64 {
        self.rects().0.map_or(1.6, |r| r.w as f64 / r.h as f64)
    }

    pub fn host(&self) -> &Host {
        &self.host
    }

    pub fn host_mut(&mut self) -> &mut Host {
        &mut self.host
    }

    /// 開いてから積んだ Undo の数
    pub fn undo_count(&self) -> usize {
        self.doc.undo_len() - self.base_undo
    }

    /// 3D / 平面図 / 分割を切り替える(平面図は作り直す)
    pub fn set_layout(&mut self, l: Layout) {
        if self.layout != l {
            self.layout = l;
            self.plan = None;
            self.sheet = None;
        }
    }

    /// 今の修飾キー (Shift, Ctrl)
    pub fn modifiers(&self) -> (bool, bool) {
        (self.mouse.shift, self.mouse.ctrl)
    }

    pub fn element(&self, name: &str) -> Option<ElementId> {
        self.doc
            .query::<(&ElementId, &Name)>()
            .iter()
            .find(|(_, n)| n.0 == name)
            .map(|(i, _)| *i)
    }

    pub fn event(&mut self, e: Input) {
        match e {
            Input::Resize(w, h) => {
                self.size = (w.max(1), h.max(1));
                self.sheet = None;
            }
            Input::Modifiers { shift, ctrl } => {
                self.mouse.shift = shift;
                self.mouse.ctrl = ctrl;
            }
            Input::Down(b, x, y) => {
                self.mouse.down = Some((b, [x, y]));
                self.mouse.last = [x, y];
                self.mouse.dragged = false;
            }
            Input::Move(x, y) => {
                let (dx, dy) = (x - self.mouse.last[0], y - self.mouse.last[1]);
                self.mouse.last = [x, y];
                let Some((b, p0)) = self.mouse.down else { return };
                if !self.mouse.dragged && (x - p0[0]).hypot(y - p0[1]) < 3.0 {
                    return;
                }
                self.mouse.dragged = true;
                let (r3, r2) = self.rects();
                if r2.is_some_and(|r| r.contains(p0)) {
                    if let Some(s) = &mut self.sheet {
                        s.origin = [s.origin[0] + dx, s.origin[1] + dy];
                    }
                } else if let Some(r) = r3 {
                    if b == Button::Left && !self.mouse.shift {
                        self.view.camera.orbit(dx, dy);
                    } else {
                        self.view.camera.pan(dx, dy, r.h as f64);
                    }
                }
            }
            Input::Up(b, x, y) => {
                let click = self.mouse.down.is_some_and(|(d, _)| d == b) && !self.mouse.dragged;
                self.mouse.down = None;
                if click && b == Button::Left {
                    self.click([x, y]);
                }
            }
            Input::Wheel(x, y, steps) => {
                let (_, r2) = self.rects();
                if r2.is_some_and(|r| r.contains([x, y])) {
                    if let Some(s) = &mut self.sheet {
                        let k = 1.15f64.powf(steps);
                        s.origin = [x - (x - s.origin[0]) * k, y - (y - s.origin[1]) * k];
                        s.scale *= k;
                    }
                } else {
                    self.view.camera.zoom(steps);
                }
            }
            Input::Key(k) => self.key(&k),
        }
    }

    fn click(&mut self, p: [f64; 2]) {
        let (_, r2) = self.rects();
        if let (Some(r), Some(d), Some(x)) = (r2, &self.plan, self.sheet)
            && r.contains(p)
        {
            // 2D: 3 ピクセルの許容で図面から拾う。選択は 3D と同じ ViewState
            let id = d.pick(x.inverse(p), 3.0 / x.scale);
            self.view.click(id, self.mouse.shift);
            self.note_selection();
            return;
        }
        self.pending_pick = Some((p, self.mouse.shift));
    }

    fn note_selection(&mut self) {
        *self.selection.lock().expect("lock") = self.view.selection.clone();
    }

    fn key(&mut self, k: &str) {
        let shifted = |n: usize| format!("Shift {n}");
        match k {
            "F" => {
                self.view.camera.fit(&self.scene.bounds, self.aspect3d());
                self.status = "全体表示".into();
            }
            "Z" => self.zoom_selection(),
            "1" | "2" | "3" | "4" | "5" => {
                self.view.style = Style::ALL[k.parse::<usize>().expect("数字") - 1];
                self.status = format!("表示スタイル: {}", self.view.style.label());
            }
            "6" | "7" | "8" | "9" => {
                let p = [Preset::Top, Preset::Front, Preset::Right, Preset::Iso][k.parse::<usize>().expect("数字") - 6];
                self.view.camera.preset(p);
                self.view.camera.fit(&self.scene.bounds, self.aspect3d());
                self.status = format!("視点: {}", ["上", "正面", "右", "アイソメ"][p as usize]);
            }
            "P" => {
                self.layout = match self.layout {
                    Layout::ThreeD => Layout::Plan,
                    Layout::Plan => Layout::Split,
                    Layout::Split => Layout::ThreeD,
                };
                self.sheet = None;
                self.status = match self.layout {
                    Layout::ThreeD => "3D",
                    Layout::Plan => "平面図 1FL(1 : 200)",
                    Layout::Split => "分割表示: 上 3D / 下 平面図",
                }
                .into();
            }
            "H" => {
                let n = self.view.selection.len();
                self.view.hide_selection();
                self.note_selection();
                self.plan = None;
                self.status = format!("{n} 要素を一時非表示");
            }
            "U" => {
                self.view.hidden.clear();
                self.view.isolated = None;
                self.plan = None;
                self.status = "一時非表示と分離をすべて戻した".into();
            }
            "V" => {
                let kind = if self.layout == Layout::Plan {
                    ViewKind::Plan { elevation: 0.0 }
                } else {
                    ViewKind::ThreeD
                };
                let n = daidalos_view::views(&self.doc).len() + 1;
                daidalos_view::save_view(
                    &mut self.doc,
                    &format!("ビュー {n}"),
                    self.view.to_def(kind, SCALE as u32),
                );
                self.status = format!("ビュー {n} を保存(Shift+V で切り替え)");
            }
            "Shift V" => {
                let vs = daidalos_view::views(&self.doc);
                if let Some((_, name, d)) = vs.get(self.view_index % vs.len().max(1)) {
                    self.view.apply_def(d);
                    self.plan = None;
                    self.status = format!("{name} を開いた");
                    self.view_index += 1;
                }
            }
            "I" => self.command("core.isolate"),
            "S" => self.command("core.section"),
            "E" => self.command("struct.section"),
            _ => {
                if let Some(i) = (1..=CATEGORIES.len()).find(|&i| k == shifted(i)) {
                    let c = CATEGORIES[i - 1];
                    self.view.toggle_category(c);
                    self.plan = None;
                    let on = !self.view.hidden_categories.contains(c);
                    self.status = format!("カテゴリ {c}: {}", if on { "表示" } else { "非表示" });
                    return;
                }
                // 残りはコマンドのキー割り当て(Esc、Ctrl Z、Ctrl Y など)
                let cx = self.context();
                let ids: Vec<String> = self
                    .host
                    .registry()
                    .lookup_key(k, &cx)
                    .iter()
                    .map(|c| c.id.clone())
                    .collect();
                if let [id] = &ids[..] {
                    self.command(id);
                }
            }
        }
    }

    pub fn context(&self) -> Context {
        let mut cx = Context::new(&self.workspace);
        for id in &self.view.selection {
            if let Some(k) = self.doc.get::<Kind>(*id) {
                cx = cx.select(&format!("{k:?}"), 1);
            }
        }
        cx.sync(&self.doc);
        cx.flags.insert(
            "undo.available".into(),
            daidalos_command::Value::Bool(self.doc.undo_len() > self.base_undo),
        );
        cx
    }

    /// コマンドレジストリを通して実行する(ビューの状態だけを変えるものも when を確かめる)
    pub fn command(&mut self, id: &str) {
        self.command_args(id, serde_json::Value::Null);
    }

    /// 引数付きで実行する(インスペクタの「適用」など)。経路は [`App::command`] と同じ
    pub fn command_args(&mut self, id: &str, args: serde_json::Value) {
        self.note_selection();
        let cx = self.context();
        let r = self.host.execute(&mut self.doc, &cx, id, args, Source::Ui);
        match r {
            Ok(Dispatch::Done(v)) => {
                match id {
                    "core.select.none" => self.view.click(None, false),
                    "core.isolate" => self.view.toggle_isolate(),
                    "core.section" => self.view.toggle_section(&self.scene.bounds),
                    _ => self.model_changed(),
                }
                self.note_selection();
                self.status = match (id, v.as_str()) {
                    (_, Some(s)) => s.to_string(),
                    ("core.isolate", _) if self.view.isolated.is_some() => "選択要素だけを表示".into(),
                    ("core.section", _) if self.view.section.is_some() => "断面ボックス: オン".into(),
                    ("core.section", _) => "断面ボックス: オフ".into(),
                    _ => format!("{id} を実行"),
                };
                if id == "core.isolate" {
                    self.plan = None;
                }
            }
            Ok(Dispatch::Job(j)) => self.status = format!("{id} はジョブ {j:?} で実行中"),
            Err(e) => self.status = e.to_string(),
        }
    }

    /// Python コンソールからの操作を処理する(毎フレーム)。モデルが変わったら導出・形状・選択を反映する
    pub fn pump_python(&mut self, py: &daidalos_py::Console) {
        let cx = self.context();
        let mut sel: Vec<u64> = self.view.selection.iter().map(|i| i.0).collect();
        let before = sel.clone();
        let changed = py.pump(&mut self.doc, &mut self.host, &cx, &mut sel);
        if sel != before {
            self.view.selection = sel.into_iter().map(ElementId).collect();
            self.note_selection();
        }
        if changed {
            self.model_changed();
        }
    }

    /// モデルが変わった: 導出と形状を作り直し、次のフレームでシーンを作り直す
    fn model_changed(&mut self) {
        self.dag.recompute(&mut self.doc);
        self.geom.finish(&mut self.doc);
        self.scene_dirty = true;
        self.plan = None;
    }

    fn zoom_selection(&mut self) {
        let b = self
            .scene
            .items
            .iter()
            .filter(|it| self.view.is_selected(it.id))
            .fold(Aabb::EMPTY, |b, it| b.union(&it.bounds));
        if b.is_empty() {
            self.status = "選択がありません".into();
            return;
        }
        let a = self.aspect3d();
        self.view.camera.fit(&b.inflate(1.0), a);
        self.status = format!("選択にズーム({} 要素)", self.view.selection.len());
    }

    fn ensure_plan(&mut self) {
        let (_, r2) = self.rects();
        let Some(r) = r2 else { return };
        if self.plan.is_none() {
            self.plan = Some(daidalos_view::plan::plan(&self.doc, &self.geom, &self.view, 0.0, SCALE));
        }
        if self.sheet.is_none() {
            let (lo, hi) = self.plan.as_ref().expect("作った").bounds();
            // 重ね表示(上の 2 枚と下の操作一覧)を避けて収める
            let top = if r.y == 0.0 && self.overlay { 165.0 } else { 16.0 };
            let (w, h) = (r.w as f64 - 32.0, r.h as f64 - top - 44.0);
            let s = (w / (hi[0] - lo[0])).min(h / (hi[1] - lo[1]));
            let c = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0];
            self.sheet = Some(Xform2 {
                origin: [
                    r.x as f64 + r.w as f64 / 2.0 - c[0] * s,
                    r.y as f64 + top + h / 2.0 + c[1] * s,
                ],
                scale: s,
                flip_y: true,
            });
        }
    }

    /// 要素の画面上の位置(3D なら外接箱の中心、平面図なら中心)。スクリプトのクリック用
    pub fn screen_pos(&mut self, id: ElementId, in_plan: bool) -> Option<[f64; 2]> {
        let it = self.scene.items.iter().find(|it| it.id == id)?;
        let c = it.bounds.center();
        let (r3, _) = self.rects();
        if in_plan {
            self.ensure_plan();
            return Some(self.sheet?.px([c[0], c[1]]).map(|v| v as f64));
        }
        let r = r3?;
        let p = self.view.camera.project(c, r.w as f64, r.h as f64)?;
        Some([p[0] + r.x as f64, p[1] + r.y as f64])
    }

    /// 1 フレーム描く。保留中のピッキングもここで ID バッファから解決する
    pub fn frame(&mut self, r: &mut Renderer, target: &wgpu::TextureView) {
        let t = Instant::now();
        if self.scene_dirty {
            self.scene = Scene::build(&self.doc);
            r.retain(&self.scene);
            self.scene_dirty = false;
        }
        self.ensure_plan();
        let (r3, r2) = self.rects();
        if let Some((p, add)) = self.pending_pick.take() {
            let f = Frame {
                scene: &self.scene,
                library: &self.geom.library,
                view: &self.view,
                view3d: r3,
                sheet: None,
                overlay: None,
            };
            let id = r.pick(&f, self.size, p[0] as u32, p[1] as u32);
            self.view.click(id, add);
            self.note_selection();
            if let Some(id) = id {
                self.status = format!("選択: {}", self.describe(id));
            }
        }
        let overlay = self.overlay.then(|| self.overlay_drawing(r));
        let f = Frame {
            scene: &self.scene,
            library: &self.geom.library,
            view: &self.view,
            view3d: r3,
            sheet: r2
                .zip(self.plan.as_ref())
                .zip(self.sheet)
                .map(|((rect, drawing), xform)| Sheet {
                    drawing,
                    rect,
                    xform,
                    palette: self.palette,
                }),
            overlay: overlay.as_ref(),
        };
        r.render(target, self.size, &f);
        r.wait();
        self.frame_ms = t.elapsed().as_secs_f64() * 1e3;
    }

    fn describe(&self, id: ElementId) -> String {
        let name = self.doc.get::<Name>(id).map_or(id.to_string(), |n| n.0.clone());
        let kind = self
            .doc
            .get::<Kind>(id)
            .map(|k| kind_label(&format!("{k:?}")).to_string());
        let sec = self
            .doc
            .get_inherited::<daidalos_testkit::Section>(id)
            .map(|s| s.0.clone());
        match (kind, sec) {
            (Some(k), Some(s)) => format!("{name}({k}、{s})"),
            (Some(k), None) => format!("{name}({k})"),
            _ => name,
        }
    }

    fn overlay_drawing(&self, r: &mut Renderer) -> Drawing {
        let mut d = Drawing::default();
        let ink = [0.11, 0.13, 0.15, 1.0];
        let mute = [0.35, 0.38, 0.42, 1.0];
        let panel = |d: &mut Drawing, x0: f64, y0: f64, x1: f64, y1: f64| {
            d.fill(
                None,
                [1.0, 1.0, 1.0, 0.9],
                vec![vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]]],
            );
            d.outline(
                None,
                [0.75, 0.78, 0.82, 1.0],
                &[vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]]],
                1.0,
            );
        };
        let sel = match &self.view.selection[..] {
            [] => "なし".to_string(),
            [id] => self.describe(*id),
            s => format!(
                "{} 要素(最後: {})",
                s.len(),
                self.describe(*s.last().expect("2 つ以上"))
            ),
        };
        let fps = if self.frame_ms > 0.0 {
            1000.0 / self.frame_ms
        } else {
            0.0
        };
        let mut flags = Vec::new();
        if self.view.section.is_some() {
            flags.push("断面ボックス".to_string());
        }
        if self.view.isolated.is_some() {
            flags.push("選択要素だけ表示".into());
        }
        if !self.view.hidden.is_empty() {
            flags.push(format!("一時非表示 {}", self.view.hidden.len()));
        }
        let lines = [
            (format!("Daidalos ビューア — {}", self.title), 15.0, ink),
            (
                format!(
                    "要素 {} | 描画 {} | 表示: {} | {:.0} fps ({:.2} ms) | Undo {} / Redo {}",
                    self.scene.len(),
                    r.stats.drawn,
                    self.view.style.label(),
                    fps,
                    self.frame_ms,
                    self.doc.undo_len() - self.base_undo,
                    self.doc.redo_len()
                ),
                13.0,
                mute,
            ),
            (
                format!("選択: {sel}"),
                14.0,
                if self.view.selection.is_empty() {
                    mute
                } else {
                    [0.75, 0.33, 0.02, 1.0]
                },
            ),
            (format!("▶ {}", self.status), 13.0, ink),
        ];
        let w = lines
            .iter()
            .map(|(s, px, _)| r.text.width(s, *px as f32) as f64)
            .fold(320.0, f64::max)
            + 24.0;
        let h = 14.0 + lines.len() as f64 * 22.0 + if flags.is_empty() { 0.0 } else { 22.0 };
        panel(&mut d, 8.0, 8.0, 8.0 + w, 8.0 + h);
        let mut y = 8.0 + 18.0;
        for (s, px, c) in &lines {
            d.text(*c, [20.0, y], *px, s, Anchor::Left);
            y += 22.0;
        }
        if !flags.is_empty() {
            d.text(
                [0.85, 0.28, 0.06, 1.0],
                [20.0, y],
                13.0,
                &flags.join(" / "),
                Anchor::Left,
            );
        }
        // 右上: カテゴリ(Shift + 番号で切替)
        let (sw, _) = (self.size.0 as f64, self.size.1 as f64);
        let x0 = sw - 200.0;
        panel(&mut d, x0, 8.0, sw - 8.0, 8.0 + 30.0 + CATEGORIES.len() as f64 * 20.0);
        d.text(ink, [x0 + 12.0, 24.0], 13.0, "カテゴリ(Shift+番号)", Anchor::Left);
        for (i, c) in CATEGORIES.iter().enumerate() {
            let y = 46.0 + i as f64 * 20.0;
            let on = !self.view.hidden_categories.contains(*c);
            let col = if *c == "通り芯" {
                [0.82, 0.38, 0.38, 1.0]
            } else {
                daidalos_view::category_color(c)
            };
            let sq = vec![vec![
                [x0 + 12.0, y - 6.0],
                [x0 + 24.0, y - 6.0],
                [x0 + 24.0, y + 6.0],
                [x0 + 12.0, y + 6.0],
            ]];
            if on {
                d.fill(None, col, sq.clone());
            }
            d.outline(None, mute, &sq, 1.0);
            let t = format!("{} {c}", i + 1);
            d.text(
                if on { ink } else { [0.6, 0.62, 0.65, 1.0] },
                [x0 + 32.0, y],
                13.0,
                &t,
                Anchor::Left,
            );
        }
        // 下: 操作の一覧
        let help = "左ドラッグ 回転 | 右・中ドラッグ / Shift+左 移動 | ホイール ズーム | クリック 選択(Shift 追加, Esc 解除) | F 全体 | Z 選択にズーム | 1-5 表示 | 6-9 上/正面/右/アイソメ | S 断面 | I 分離 | H 隠す U 戻す | P 平面図/分割 | E 梁の断面を下げる | Ctrl+Z / Ctrl+Y | V ビュー保存";
        let y = self.size.1 as f64 - 22.0;
        let hw = r.text.width(help, 12.0) as f64 + 20.0;
        panel(&mut d, 8.0, y - 12.0, 8.0 + hw, y + 12.0);
        d.text(mute, [18.0, y], 12.0, help, Anchor::Left);
        d
    }
}

/// リポジトリの根(`domains/` と `plugins/` の manifest を読む)
pub fn repo() -> PathBuf {
    std::env::var_os("DAIDALOS_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."))
}
