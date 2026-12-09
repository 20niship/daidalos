//! 取り込み・書き出し・リンク管理・座標系・点群表示の画面。処理は `core.io` / `dd.pointcloud` のコマンド(Undo・台本と共通)で、
//! ここはダイアログ(ネイティブのファイル選択・ドラッグ&ドロップ・名前付きプリセット)と結果の一覧だけを持つ。

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};

use daidalos_io::link::{self, GeoRef, ImportOpts, PLACEMENTS, UNITS};
use daidalos_io::preset::{Presets, default_path};
use egui::{Context, Ui};
use serde_json::{Value, json};

use crate::app::Shell;

/// 取り込み・リンクの形式
const IMPORT_KINDS: [(&str, &str); 4] = [
    ("ifc", "IFC(.ifc)"),
    ("dxf", "DXF(.dxf)"),
    ("dwg", "DWG(.dwg)"),
    ("pointcloud", "点群(.las / .ply / .e57)"),
];
const EXPORT_FMTS: [&str; 5] = ["IFC", "DXF", "DWG", "glTF", "PDF(シート)"];
const MVDS: [(&str, &str); 3] = [
    ("", "指定なし"),
    ("rv", "Reference View"),
    ("dtv", "Design Transfer View"),
];
const COORD_BASES: [(&str, &str); 3] = [
    ("internal", "内部原点"),
    ("base", "プロジェクト基準点"),
    ("survey", "測量点(共有座標)"),
];
const PATH_TYPES: [(&str, &str); 3] = [("absolute", "絶対パス"), ("relative", "相対パス"), ("none", "なし")];
/// よく使う座標系(日本の平面直角座標系・UTM)
const CRS: [(u32, &str); 9] = [
    (6669, "JGD2011 / 平面直角座標系 I 系"),
    (6673, "JGD2011 / 平面直角座標系 V 系"),
    (6676, "JGD2011 / 平面直角座標系 VIII 系"),
    (6677, "JGD2011 / 平面直角座標系 IX 系"),
    (6678, "JGD2011 / 平面直角座標系 X 系"),
    (6680, "JGD2011 / 平面直角座標系 XII 系"),
    (6691, "JGD2011 / 平面直角座標系 XIX 系"),
    (32654, "WGS 84 / UTM zone 54N"),
    (3857, "WGS 84 / Pseudo-Mercator"),
];

pub struct ImportDlg {
    pub kind: String,
    pub path: String,
    pub path_type: String,
    pub opts: ImportOpts,
    pub sel: String,
    pub name: String,
    pub error: String,
    /// 直前の取り込みの結果(メッセージ・変換できなかった要素)
    pub msg: String,
    pub skipped: Vec<String>,
}

pub struct ExportDlg {
    pub fmt: usize,
    pub path: String,
    pub mvd: String,
    pub coord_base: String,
    /// (IFC クラス, Pset 名)
    pub psets: Vec<(String, String)>,
    /// (カテゴリ, レイヤ名, 色番号)
    pub layers: Vec<(String, String, u8)>,
    pub scale: f64,
    pub elevation: f64,
    pub sel: String,
    pub name: String,
    pub error: String,
    pub msg: String,
}

#[derive(Default)]
pub struct LinksDlg {
    pub sel: String,
    pub error: String,
}

/// 点群の読み込み・八分木変換の背景ジョブ(進捗バーとキャンセル)。終わったら `pc.import` が結果を再利用して要素を作る
pub struct PcJob {
    pub path: String,
    pub progress: std::sync::Arc<std::sync::atomic::AtomicU32>,
    pub cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
    rx: Receiver<Result<(), String>>,
}

impl PcJob {
    fn start(path: &str) -> PcJob {
        use std::sync::atomic::Ordering::Relaxed;
        let progress = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0));
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (tx, rx) = channel();
        let (p, c, path2) = (progress.clone(), cancel.clone(), path.to_string());
        std::thread::spawn(move || {
            let r = daidalos_pointcloud::prepare(&path2, &mut |v| {
                p.store((v * 1000.0) as u32, Relaxed);
                !c.load(Relaxed)
            });
            let _ = tx.send(r.map(|_| ()));
        });
        PcJob {
            path: path.into(),
            progress,
            cancel,
            rx,
        }
    }

    pub fn fraction(&self) -> f32 {
        self.progress.load(std::sync::atomic::Ordering::Relaxed) as f32 / 1000.0
    }
}

enum Pick {
    Import,
    Export,
    Relink(String),
}

pub struct IoUi {
    pub import: Option<ImportDlg>,
    pub export: Option<ExportDlg>,
    pub links: Option<LinksDlg>,
    pub coords: Option<GeoRef>,
    pub pc: bool,
    pub job: Option<PcJob>,
    pub presets: Presets,
    presets_path: PathBuf,
    share: String,
    picking: Option<(Pick, Receiver<Option<PathBuf>>)>,
}

impl Default for IoUi {
    fn default() -> Self {
        let presets_path = default_path();
        Self {
            import: None,
            export: None,
            links: None,
            coords: None,
            pc: false,
            job: None,
            presets: Presets::load(&presets_path),
            presets_path,
            share: String::new(),
            picking: None,
        }
    }
}

fn file_dialog(save: bool, current: &str, exts: &[&str]) -> Receiver<Option<PathBuf>> {
    let (tx, rx) = channel();
    let cur = PathBuf::from(current);
    let exts: Vec<String> = exts.iter().map(|s| s.to_string()).collect();
    std::thread::spawn(move || {
        let mut d = rfd::FileDialog::new();
        if let Some(dir) = cur.parent().filter(|p| p.is_dir()) {
            d = d.set_directory(dir);
        }
        if let Some(n) = cur.file_name() {
            d = d.set_file_name(n.to_string_lossy());
        }
        if !exts.is_empty() {
            d = d.add_filter("対応する形式", &exts);
        }
        let _ = tx.send(if save { d.save_file() } else { d.pick_file() });
    });
    rx
}

fn label_of(table: &[(&str, &str)], key: &str) -> String {
    table
        .iter()
        .find(|(k, _)| *k == key)
        .map_or(key.to_string(), |(_, l)| l.to_string())
}

fn combo(ui: &mut Ui, id: &str, cur: &mut String, table: &[(&str, &str)]) {
    egui::ComboBox::from_id_salt(id)
        .selected_text(label_of(table, cur))
        .show_ui(ui, |ui| {
            for (k, l) in table {
                ui.selectable_value(cur, k.to_string(), *l);
            }
        });
}

impl ImportDlg {
    fn new(kind: &str, path: &str) -> Self {
        Self {
            kind: kind.into(),
            path: path.into(),
            path_type: "absolute".into(),
            opts: ImportOpts::default(),
            sel: String::new(),
            name: String::new(),
            error: String::new(),
            msg: String::new(),
            skipped: vec![],
        }
    }

    fn values(&self) -> Value {
        json!({"path_type": self.path_type, "opts": self.opts})
    }

    fn load(&mut self, v: &Value) {
        if let Some(p) = v.get("path_type").and_then(Value::as_str) {
            self.path_type = p.into();
        }
        if let Some(o) = v.get("opts").and_then(|o| serde_json::from_value(o.clone()).ok()) {
            self.opts = o;
        }
    }
}

impl ExportDlg {
    fn new(fmt: usize, dir: &std::path::Path) -> Self {
        let mut d = Self {
            fmt: 0,
            path: String::new(),
            mvd: "rv".into(),
            coord_base: "internal".into(),
            psets: vec![("IFCCOLUMN".into(), "Pset_ColumnCommon".into())],
            layers: vec![],
            scale: 100.0,
            elevation: 0.0,
            sel: String::new(),
            name: String::new(),
            error: String::new(),
            msg: String::new(),
        };
        d.set_fmt(fmt, dir);
        d
    }

    const EXT: [&str; 5] = ["ifc", "dxf", "dwg", "glb", "pdf"];

    fn set_fmt(&mut self, fmt: usize, dir: &std::path::Path) {
        self.fmt = fmt.min(4);
        self.sel.clear();
        self.path = dir
            .join(format!("daidalos.{}", Self::EXT[self.fmt]))
            .to_string_lossy()
            .into_owned();
    }

    fn kind(&self) -> &'static str {
        if self.fmt == 0 { "ifc-export" } else { "dxf-export" }
    }

    fn pset_text(&self) -> String {
        self.psets
            .iter()
            .filter(|(c, p)| !c.trim().is_empty() && !p.trim().is_empty())
            .map(|(c, p)| format!("{}={}", c.trim(), p.trim()))
            .collect::<Vec<_>>()
            .join(",")
    }

    fn layer_text(&self) -> String {
        self.layers
            .iter()
            .filter(|(c, l, _)| !c.is_empty() && !l.trim().is_empty())
            .map(|(c, l, n)| format!("{c}={}:{n}", l.trim()))
            .collect::<Vec<_>>()
            .join(",")
    }

    fn values(&self) -> Value {
        if self.fmt == 0 {
            json!({"mvd": self.mvd, "coord_base": self.coord_base, "pset_map": self.pset_text()})
        } else {
            json!({"layers": self.layer_text(), "scale": self.scale, "elevation": self.elevation})
        }
    }

    fn load(&mut self, v: &Value) {
        let s = |k: &str| v.get(k).and_then(Value::as_str).map(String::from);
        if self.fmt == 0 {
            if let Some(m) = s("mvd") {
                self.mvd = m;
            }
            if let Some(c) = s("coord_base") {
                self.coord_base = c;
            }
            if let Some(p) = s("pset_map") {
                self.psets = p
                    .split(',')
                    .filter_map(|r| r.split_once('='))
                    .map(|(c, p)| (c.into(), p.into()))
                    .collect();
            }
        } else {
            if let Some(l) = s("layers") {
                self.layers = daidalos_io::commands::layer_map(&l);
            }
            self.scale = v.get("scale").and_then(Value::as_f64).unwrap_or(self.scale);
            self.elevation = v.get("elevation").and_then(Value::as_f64).unwrap_or(self.elevation);
        }
    }

    fn args(&self) -> (&'static str, Value) {
        let p = &self.path;
        match self.fmt {
            0 => (
                "io.ifc",
                json!({"path": p, "mvd": self.mvd, "coord_base": self.coord_base, "pset_map": self.pset_text()}),
            ),
            1 => (
                "io.dxf",
                json!({"path": p, "scale": self.scale, "elevation": self.elevation, "layers": self.layer_text()}),
            ),
            2 => (
                "io.dwg",
                json!({"path": p, "scale": self.scale, "elevation": self.elevation}),
            ),
            _ => ("io.gltf", json!({"path": p})),
        }
    }
}

/// 名前付きプリセットの操作行。読み込んだ値を返す
fn preset_bar(
    ui: &mut Ui,
    io: &mut IoUi,
    kind: &str,
    sel: &mut String,
    name: &mut String,
    cur: Value,
) -> Option<Value> {
    let mut loaded = None;
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label("プリセット");
        let before = sel.clone();
        egui::ComboBox::from_id_salt(("preset", kind))
            .selected_text(if sel.is_empty() {
                "(In-Session・未保存)"
            } else {
                sel.as_str()
            })
            .show_ui(ui, |ui| {
                ui.selectable_value(sel, String::new(), "(In-Session・未保存)");
                for n in io.presets.names(kind) {
                    ui.selectable_value(sel, n.clone(), n);
                }
            });
        if *sel != before && !sel.is_empty() {
            *name = sel.clone();
            loaded = io.presets.get(kind, sel).map(|p| p.values.clone());
        }
    });
    ui.horizontal(|ui| {
        ui.add(egui::TextEdit::singleline(name).desired_width(150.0).hint_text("名前"));
        if ui.button("保存").clicked() && !name.trim().is_empty() {
            io.presets.upsert(kind, name.trim(), cur);
            *sel = name.trim().into();
            changed = true;
        }
        if ui.button("複製").clicked()
            && !sel.is_empty()
            && let Some(n) = io.presets.duplicate(kind, sel)
        {
            *name = n.clone();
            *sel = n;
            changed = true;
        }
        if ui.button("名前変更").clicked() && !sel.is_empty() && io.presets.rename(kind, sel, name.trim()).is_ok() {
            *sel = name.trim().into();
            changed = true;
        }
        if ui.button("削除").clicked() && !sel.is_empty() && io.presets.delete(kind, sel) {
            sel.clear();
            changed = true;
        }
    });
    ui.collapsing("共有(JSON)", |ui| {
        ui.horizontal(|ui| {
            if ui.button("選択中を書き出す").clicked()
                && let Some(j) = io.presets.export_one(kind, sel)
            {
                io.share = j;
            }
            if ui.button("読み込む").clicked() && io.presets.import_one(&io.share.clone()).is_ok() {
                changed = true;
            }
        });
        ui.add(
            egui::TextEdit::multiline(&mut io.share)
                .desired_rows(3)
                .desired_width(380.0),
        );
    });
    if changed {
        let _ = io.presets.save(&io.presets_path);
    }
    loaded
}

impl Shell {
    pub fn io_save_presets(&self) {
        let _ = self.io.presets.save(&self.io.presets_path);
    }

    fn project_dir(&self) -> PathBuf {
        self.app
            .project_path()
            .and_then(|p| p.parent())
            .map_or_else(daidalos_io::commands::export_dir, |p| p.to_path_buf())
    }

    /// リボンなどから呼ぶ。この画面のコマンドなら真
    pub fn io_open(&mut self, id: &str) -> bool {
        // 取り込みと書き出しは同時に開かない
        if id.starts_with("io.") || id == "pc.import" {
            if id != "io.import" && id != "io.link" && id != "pc.import" {
                self.io.import = None;
            }
            if !id.starts_with("io.") || matches!(id, "io.import" | "io.link") {
                self.io.export = None;
            }
        }
        match id {
            "io.import" | "io.link" => {
                self.io.import = Some(ImportDlg::new("ifc", ""));
            }
            "pc.import" => self.io.import = Some(ImportDlg::new("pointcloud", "")),
            "io.export" => self.io.export = Some(ExportDlg::new(0, &self.project_dir())),
            "io.ifc" => self.io.export = Some(ExportDlg::new(0, &self.project_dir())),
            "io.dxf" => self.io.export = Some(ExportDlg::new(1, &self.project_dir())),
            "io.dwg" => self.io.export = Some(ExportDlg::new(2, &self.project_dir())),
            "io.gltf" => self.io.export = Some(ExportDlg::new(3, &self.project_dir())),
            "io.links" => self.io.links = Some(LinksDlg::default()),
            // 選択中のリンクに対する操作。選んでいなければ管理画面を開く
            "io.link.reload" | "io.link.unload" | "io.link.remove" | "io.link.path" => {
                match self.io.links.as_ref().map(|l| l.sel.clone()).filter(|s| !s.is_empty()) {
                    Some(n) if id != "io.link.path" => self.link_act(id, &n, Value::Null),
                    _ => {
                        self.io.links.get_or_insert_with(Default::default);
                        self.app.status = "リンク管理で対象のリンクを選んでください".into();
                    }
                }
            }
            "io.coords" => self.io.coords = Some(link::georef(&self.app.doc).map_or_else(Default::default, |g| g.1)),
            "pc.display" => self.io.pc = true,
            _ => return false,
        }
        true
    }

    /// リンクの操作(再読込・アンロード・削除・パス種別)。ボタンと台本の共通の経路
    pub fn link_act(&mut self, cmd: &str, name: &str, extra: Value) {
        let mut a = json!({"name": name, "base": self.project_dir().to_string_lossy()});
        if let (Some(o), Some(e)) = (a.as_object_mut(), extra.as_object()) {
            o.extend(e.clone());
        }
        self.run_args(cmd, a);
        let err = self.app.last_error.take();
        if let Some(d) = self.io.links.as_mut() {
            d.error = err.unwrap_or_default();
        }
    }

    pub fn import_go(&mut self) {
        let Some(mut d) = self.io.import.take() else { return };
        d.error.clear();
        d.skipped.clear();
        if d.path.trim().is_empty() {
            d.error = "ファイルを選んでください".into();
            self.io.import = Some(d);
            return;
        }
        let (id, args) = if d.kind == "pointcloud" {
            // 重いので背景で読み、完了時に `io_job_poll` が要素を作る
            if self.io.job.is_some() {
                d.error = "別の点群を読み込み中です".into();
            } else {
                self.io.job = Some(PcJob::start(&d.path));
                d.msg = "読み込み中…".into();
            }
            self.io.import = Some(d);
            return;
        } else {
            let o = &d.opts;
            (
                "io.link",
                json!({"path": d.path, "path_type": d.path_type, "placement": o.placement, "unit": o.unit,
                    "rotation": o.rotation, "ox": o.offset[0], "oy": o.offset[1], "oz": o.offset[2],
                    "base": self.project_dir().to_string_lossy()}),
            )
        };
        self.run_args(id, args);
        match self.app.last_error.take() {
            Some(e) => d.error = e,
            None => {
                d.msg = self.app.status.clone();
                let name = PathBuf::from(&d.path)
                    .file_name()
                    .map(|s| s.to_string_lossy().into_owned());
                d.skipped = link::links(&self.app.doc)
                    .into_iter()
                    .rev()
                    .find(|(i, _)| {
                        self.app.doc.get::<daidalos_core::components::Name>(*i).map(|n| &n.0) == name.as_ref()
                    })
                    .map(|(_, l)| l.skipped)
                    .unwrap_or_default();
            }
        }
        self.io.import = Some(d);
    }

    /// 背景ジョブの完了を調べる。完了なら要素を作って結果をダイアログに出す(毎フレーム)
    pub fn io_job_poll(&mut self) {
        let Some(j) = self.io.job.as_ref() else { return };
        let Ok(r) = j.rx.try_recv() else { return };
        let j = self.io.job.take().expect("job");
        let msg = match r {
            Ok(()) => {
                self.run_args("pc.import", json!({"path": j.path}));
                match self.app.last_error.take() {
                    Some(e) => e,
                    None => self.app.status.clone(),
                }
            }
            Err(e) => e,
        };
        self.app.status = msg.clone();
        if let Some(d) = self.io.import.as_mut() {
            d.msg = msg;
        }
    }

    pub fn export_go(&mut self) {
        let Some(mut d) = self.io.export.take() else { return };
        d.error.clear();
        if d.fmt == 4 {
            self.run_view_command("view.pdf");
        } else {
            let (id, args) = d.args();
            self.run_args(id, args);
            match self.app.last_error.take() {
                Some(e) => d.error = e,
                None => d.msg = self.app.status.clone(),
            }
        }
        self.io.export = Some(d);
    }

    /// ファイルのドロップ(ウィンドウへの D&D)。対応する拡張子なら取り込みダイアログに入れる
    pub fn io_drop(&mut self, path: &str) {
        match link::kind_of_path(path) {
            Some(k) if k != "landxml" && k != "e57" => {
                let mut d = ImportDlg::new(k, path);
                if let Some(old) = self.io.import.take() {
                    d.opts = old.opts;
                    d.path_type = old.path_type;
                }
                self.io.import = Some(d);
                self.app.status = format!("{path} をドロップしました。設定して取り込みます");
            }
            _ => self.app.status = format!("{path}: 取り込めない形式です(IFC・DXF・DWG・LAS・PLY)"),
        }
    }

    pub fn io_dialogs(&mut self, ctx: &Context) {
        // D&D
        let hovering = ctx.input(|i| !i.raw.hovered_files.is_empty());
        if hovering {
            let r = ctx.content_rect();
            egui::Area::new(egui::Id::unique("drop-hint"))
                .fixed_pos(r.center() - egui::vec2(150.0, 20.0))
                .show(ctx, |ui| {
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        ui.heading("ここにドロップして取り込み");
                    });
                });
        }
        let dropped: Vec<String> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_string_lossy().into_owned())
                .collect()
        });
        if let Some(p) = dropped.first() {
            self.io_drop(p);
        }
        // ファイルダイアログの結果
        if let Some((what, rx)) = self.io.picking.take() {
            match rx.try_recv() {
                Ok(Some(p)) => {
                    let p = p.to_string_lossy().into_owned();
                    match what {
                        Pick::Import => {
                            if let Some(d) = self.io.import.as_mut() {
                                if let Some(k) =
                                    link::kind_of_path(&p).filter(|k| IMPORT_KINDS.iter().any(|x| x.0 == *k))
                                {
                                    d.kind = k.into();
                                }
                                d.path = p;
                            }
                        }
                        Pick::Export => {
                            if let Some(d) = self.io.export.as_mut() {
                                d.path = p;
                            }
                        }
                        Pick::Relink(n) => self.link_act("io.link.reload", &n, json!({"path": p})),
                    }
                }
                Ok(None) | Err(std::sync::mpsc::TryRecvError::Disconnected) => {}
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    self.io.picking = Some((what, rx));
                    ctx.request_repaint_after(std::time::Duration::from_millis(100));
                }
            }
        }
        self.io_job_poll();
        if let Some(j) = &self.io.job {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
            let f = j.fraction();
            let mut cancel = false;
            egui::Window::new("点群を読み込み中")
                .collapsible(false)
                .anchor(egui::Align2::CENTER_BOTTOM, [0.0, -60.0])
                .show(ctx, |ui| {
                    ui.label(&j.path);
                    ui.add(egui::ProgressBar::new(f).show_percentage());
                    cancel = ui.button("キャンセル").clicked();
                });
            if cancel {
                j.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
            }
        }
        self.import_dialog(ctx);
        self.export_dialog(ctx);
        self.links_dialog(ctx);
        self.coords_dialog(ctx);
        self.pc_dialog(ctx);
    }

    fn import_dialog(&mut self, ctx: &Context) {
        let Some(mut d) = self.io.import.take() else { return };
        let (mut open, mut go, mut browse) = (true, false, false);
        egui::Window::new("取り込み・リンク")
            .collapsible(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .open(&mut open)
            .show(ctx, |ui| {
                egui::Grid::new("imp")
                    .num_columns(2)
                    .spacing([8.0, 6.0])
                    .show(ui, |ui| {
                        ui.label("形式");
                        egui::ComboBox::from_id_salt("imp-kind")
                            .selected_text(IMPORT_KINDS.iter().find(|k| k.0 == d.kind).map_or("", |k| k.1))
                            .show_ui(ui, |ui| {
                                for (k, l) in IMPORT_KINDS {
                                    ui.selectable_value(&mut d.kind, k.to_string(), l);
                                }
                            });
                        ui.end_row();
                        ui.label("ファイル");
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut d.path)
                                    .desired_width(280.0)
                                    .hint_text("ここへ D&D・または参照"),
                            );
                            browse = ui.button("参照...").clicked();
                        });
                        ui.end_row();
                        if d.kind != "pointcloud" {
                            ui.label("配置");
                            egui::ComboBox::from_id_salt("imp-place")
                                .selected_text(label_of(&PLACEMENTS, &d.opts.placement))
                                .show_ui(ui, |ui| {
                                    for (k, l) in PLACEMENTS {
                                        ui.selectable_value(&mut d.opts.placement, k.to_string(), l);
                                    }
                                });
                            ui.end_row();
                            if d.opts.placement == "manual" {
                                ui.label("オフセット(m)");
                                ui.horizontal(|ui| {
                                    for (k, v) in d.opts.offset.iter_mut().enumerate() {
                                        ui.label(["X", "Y", "Z"][k]);
                                        ui.add(egui::DragValue::new(v).speed(0.1));
                                    }
                                });
                                ui.end_row();
                            }
                            ui.label("回転(度)");
                            ui.add(egui::DragValue::new(&mut d.opts.rotation).speed(0.5));
                            ui.end_row();
                            ui.label("ファイルの単位");
                            egui::ComboBox::from_id_salt("imp-unit")
                                .selected_text(d.opts.unit.clone())
                                .show_ui(ui, |ui| {
                                    for u in UNITS {
                                        ui.selectable_value(&mut d.opts.unit, u.to_string(), u);
                                    }
                                });
                            ui.end_row();
                            ui.label("パスの種類");
                            combo(ui, "imp-pt", &mut d.path_type, &PATH_TYPES);
                            ui.end_row();
                        } else {
                            ui.label("");
                            ui.weak("点群は 3D ビューでの確認を推奨します(取り込み後、点群の表示設定へ)");
                            ui.end_row();
                        }
                    });
                ui.separator();
                let (mut sel, mut name) = (std::mem::take(&mut d.sel), std::mem::take(&mut d.name));
                if let Some(v) = preset_bar(ui, &mut self.io, "import", &mut sel, &mut name, d.values()) {
                    d.load(&v);
                }
                (d.sel, d.name) = (sel, name);
                ui.separator();
                if ui
                    .button(if d.kind == "pointcloud" {
                        "点群を取り込む"
                    } else {
                        "リンクとして取り込む"
                    })
                    .clicked()
                {
                    go = true;
                }
                if !d.error.is_empty() {
                    ui.colored_label(egui::Color32::from_rgb(220, 80, 80), &d.error);
                }
                if !d.msg.is_empty() {
                    ui.label(&d.msg);
                }
                if !d.skipped.is_empty() {
                    egui::CollapsingHeader::new(format!("変換できなかった要素({})", d.skipped.len()))
                        .default_open(true)
                        .show(ui, |ui| {
                            egui::ScrollArea::vertical().max_height(120.0).show(ui, |ui| {
                                for s in &d.skipped {
                                    ui.label(s);
                                }
                            });
                        });
                }
            });
        if browse {
            self.io.picking = Some((
                Pick::Import,
                file_dialog(false, &d.path, &["ifc", "dxf", "dwg", "las", "ply", "e57"]),
            ));
        }
        self.io.import = open.then_some(d);
        if go {
            self.import_go();
        }
    }

    fn export_dialog(&mut self, ctx: &Context) {
        let Some(mut d) = self.io.export.take() else { return };
        let (mut open, mut go, mut browse) = (true, false, false);
        let cats = self.app.categories();
        let dir = self.project_dir();
        egui::Window::new("書き出し")
            .collapsible(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .open(&mut open)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    for (i, f) in EXPORT_FMTS.iter().enumerate() {
                        if ui.selectable_label(d.fmt == i, *f).clicked() && d.fmt != i {
                            d.set_fmt(i, &dir);
                        }
                    }
                });
                ui.separator();
                if d.fmt == 4 {
                    ui.label(
                        "シートの PDF は、シートのタブを開いて「印刷 / PDF 出力」で用紙・範囲・出力先を設定します。",
                    );
                } else {
                    egui::Grid::new("exp")
                        .num_columns(2)
                        .spacing([8.0, 6.0])
                        .show(ui, |ui| {
                            ui.label("出力先");
                            ui.horizontal(|ui| {
                                ui.add(egui::TextEdit::singleline(&mut d.path).desired_width(280.0));
                                browse = ui.button("参照...").clicked();
                            });
                            ui.end_row();
                            if d.fmt == 0 {
                                ui.label("MVD");
                                combo(ui, "exp-mvd", &mut d.mvd, &MVDS);
                                ui.end_row();
                                ui.label("座標基準");
                                combo(ui, "exp-cb", &mut d.coord_base, &COORD_BASES);
                                ui.end_row();
                            }
                            if matches!(d.fmt, 1 | 2) {
                                ui.label("縮尺(1:n)");
                                ui.add(egui::DragValue::new(&mut d.scale).range(1.0..=5000.0));
                                ui.end_row();
                                ui.label("レベルの高さ(m)");
                                ui.add(egui::DragValue::new(&mut d.elevation).speed(0.1));
                                ui.end_row();
                            }
                        });
                    if d.fmt == 0 {
                        ui.label("Pset マッピング(IFC クラス → Pset 名)");
                        let mut del = None;
                        for (i, (c, p)) in d.psets.iter_mut().enumerate() {
                            ui.horizontal(|ui| {
                                ui.add(
                                    egui::TextEdit::singleline(c)
                                        .desired_width(130.0)
                                        .hint_text("IFCCOLUMN"),
                                );
                                ui.add(egui::TextEdit::singleline(p).desired_width(170.0).hint_text("Pset_..."));
                                if ui.small_button("x").clicked() {
                                    del = Some(i);
                                }
                            });
                        }
                        if let Some(i) = del {
                            d.psets.remove(i);
                        }
                        if ui.small_button("+ 行を追加").clicked() {
                            d.psets.push((String::new(), String::new()));
                        }
                    }
                    if d.fmt == 1 {
                        ui.label("レイヤ対応表(カテゴリ → レイヤ名・色番号 0 = 図形の色)");
                        egui::ScrollArea::vertical().max_height(180.0).show(ui, |ui| {
                            for c in &cats {
                                let i = match d.layers.iter().position(|l| &l.0 == c) {
                                    Some(i) => i,
                                    None => {
                                        d.layers.push((c.clone(), String::new(), 0));
                                        d.layers.len() - 1
                                    }
                                };
                                ui.horizontal(|ui| {
                                    ui.add_sized([110.0, 18.0], egui::Label::new(c));
                                    ui.add(
                                        egui::TextEdit::singleline(&mut d.layers[i].1)
                                            .desired_width(120.0)
                                            .hint_text("(既定)"),
                                    );
                                    ui.add(egui::DragValue::new(&mut d.layers[i].2).range(0..=255));
                                });
                            }
                        });
                    }
                    ui.separator();
                    if matches!(d.fmt, 0 | 1) {
                        let kind = d.kind();
                        let (mut sel, mut name) = (std::mem::take(&mut d.sel), std::mem::take(&mut d.name));
                        if let Some(v) = preset_bar(ui, &mut self.io, kind, &mut sel, &mut name, d.values()) {
                            d.load(&v);
                        }
                        (d.sel, d.name) = (sel, name);
                        ui.separator();
                    }
                }
                if ui
                    .button(if d.fmt == 4 {
                        "PDF 出力設定を開く"
                    } else {
                        "書き出す"
                    })
                    .clicked()
                {
                    go = true;
                }
                if !d.error.is_empty() {
                    ui.colored_label(egui::Color32::from_rgb(220, 80, 80), &d.error);
                }
                if !d.msg.is_empty() {
                    ui.label(&d.msg);
                }
            });
        if browse {
            self.io.picking = Some((Pick::Export, file_dialog(true, &d.path, &[])));
        }
        self.io.export = open.then_some(d);
        if go {
            self.export_go();
        }
    }

    fn links_dialog(&mut self, ctx: &Context) {
        let Some(mut d) = self.io.links.take() else { return };
        let mut open = true;
        let base = self.project_dir();
        let rows: Vec<(String, link::Link)> = link::links(&self.app.doc)
            .into_iter()
            .map(|(i, l)| {
                (
                    self.app
                        .doc
                        .get::<daidalos_core::components::Name>(i)
                        .map_or(String::new(), |n| n.0.clone()),
                    l,
                )
            })
            .collect();
        let clouds: Vec<(String, u64, bool)> = self
            .app
            .doc
            .query::<(
                &daidalos_core::ElementId,
                &daidalos_core::components::Name,
                &daidalos_pointcloud::PointCloud,
            )>()
            .iter()
            .map(|(_, n, p)| (n.0.clone(), p.count, p.display.visible))
            .collect();
        let mut act: Option<(String, String, Value)> = None;
        let mut relink = None;
        let mut pc_toggle = None;
        let mut pc_remove: Option<String> = None;
        egui::Window::new("リンクを管理")
            .collapsible(false)
            .default_width(640.0)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .open(&mut open)
            .show(ctx, |ui| {
                if rows.is_empty() && clouds.is_empty() {
                    ui.label("リンクがありません(取り込み・リンクから IFC・DXF・DWG・点群を追加)");
                }
                egui::Grid::new("lk")
                    .striped(true)
                    .num_columns(6)
                    .spacing([10.0, 4.0])
                    .show(ui, |ui| {
                        for h in ["名前", "種類", "状態", "要素", "パスの種類", "保存パス"] {
                            ui.strong(h);
                        }
                        ui.end_row();
                        for (n, l) in &rows {
                            if ui.selectable_label(d.sel == *n, n).clicked() {
                                d.sel = n.clone();
                            }
                            ui.label(l.kind.to_uppercase());
                            let (txt, col) = match l.state.as_str() {
                                "loaded" => ("読み込み済み", egui::Color32::from_rgb(80, 170, 100)),
                                "missing" => ("見つかりません", egui::Color32::from_rgb(220, 80, 80)),
                                _ => ("アンロード", egui::Color32::GRAY),
                            };
                            ui.colored_label(col, txt);
                            ui.label(l.count.to_string());
                            let mut pt = l.path_type.clone();
                            combo(ui, &format!("lk-pt-{n}"), &mut pt, &PATH_TYPES);
                            if pt != l.path_type {
                                act = Some(("io.link.path".into(), n.clone(), json!({"path_type": pt})));
                            }
                            ui.label(if l.path.is_empty() {
                                "(保存しない)"
                            } else {
                                l.path.as_str()
                            });
                            ui.end_row();
                        }
                        for (n, count, vis) in &clouds {
                            ui.label(n);
                            ui.label("点群");
                            ui.colored_label(
                                egui::Color32::from_rgb(80, 170, 100),
                                if *vis { "表示" } else { "非表示" },
                            );
                            ui.label(count.to_string());
                            if ui.small_button(if *vis { "隠す" } else { "表示" }).clicked() {
                                pc_toggle = Some((n.clone(), !*vis));
                            }
                            if ui.small_button("削除").clicked() {
                                pc_remove = Some(n.clone());
                            }
                            ui.end_row();
                        }
                    });
                if let Some((n, l)) = rows.iter().find(|r| r.0 == d.sel) {
                    ui.separator();
                    ui.horizontal(|ui| {
                        if ui.button("再読込").clicked() {
                            act = Some(("io.link.reload".into(), n.clone(), Value::Null));
                        }
                        if ui.button("ここから再読込...").clicked() {
                            relink = Some(n.clone());
                        }
                        if ui
                            .add_enabled(l.state == "loaded", egui::Button::new("アンロード"))
                            .clicked()
                        {
                            act = Some(("io.link.unload".into(), n.clone(), Value::Null));
                        }
                        if ui.button("削除").clicked() {
                            act = Some(("io.link.remove".into(), n.clone(), Value::Null));
                        }
                    });
                    if !l.skipped.is_empty() {
                        egui::CollapsingHeader::new(format!("変換できなかった要素({})", l.skipped.len()))
                            .default_open(true)
                            .show(ui, |ui| {
                                egui::ScrollArea::vertical().max_height(110.0).show(ui, |ui| {
                                    for s in &l.skipped {
                                        ui.label(s);
                                    }
                                });
                            });
                    }
                }
                ui.weak(format!("相対パスの基準: {}", base.display()));
                if !d.error.is_empty() {
                    ui.colored_label(egui::Color32::from_rgb(220, 80, 80), &d.error);
                }
            });
        self.io.links = open.then_some(d);
        if let Some(n) = relink {
            self.io.picking = Some((Pick::Relink(n), file_dialog(false, "", &["ifc", "dxf", "dwg"])));
        }
        if let Some(n) = pc_remove {
            self.run_args("pc.remove", json!({"name": n}));
        }
        if let Some((n, v)) = pc_toggle {
            self.run_args("pc.display", json!({"name": n, "visible": v}));
        }
        if let Some((cmd, n, extra)) = act {
            self.link_act(&cmd, &n, extra);
        }
    }

    fn coords_dialog(&mut self, ctx: &Context) {
        let Some(mut g) = self.io.coords.take() else { return };
        let (mut open, mut apply) = (true, false);
        egui::Window::new("座標系・基準点")
            .collapsible(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .open(&mut open)
            .show(ctx, |ui| {
                egui::Grid::new("crd")
                    .num_columns(2)
                    .spacing([8.0, 6.0])
                    .show(ui, |ui| {
                        ui.label("座標系(EPSG)");
                        egui::ComboBox::from_id_salt("crd-crs")
                            .width(300.0)
                            .selected_text(format!("EPSG:{}  {}", g.epsg, g.crs_name))
                            .show_ui(ui, |ui| {
                                for (e, n) in CRS {
                                    if ui.selectable_label(g.epsg == e, format!("EPSG:{e}  {n}")).clicked() {
                                        g.epsg = e;
                                        g.crs_name = n.into();
                                    }
                                }
                            });
                        ui.end_row();
                        ui.label("EPSG コード");
                        ui.add(egui::DragValue::new(&mut g.epsg).range(1..=999_999));
                        ui.end_row();
                        for (label, v) in [("測量点(m)", &mut g.survey), ("プロジェクト基準点(m)", &mut g.base)]
                        {
                            ui.label(label);
                            ui.horizontal(|ui| {
                                for (k, c) in v.iter_mut().enumerate() {
                                    ui.label(["東", "北", "標高"][k]);
                                    ui.add(egui::DragValue::new(c).speed(0.1));
                                }
                            });
                            ui.end_row();
                        }
                        ui.label("真北の角度(度)");
                        ui.add(egui::DragValue::new(&mut g.true_north).speed(0.1));
                        ui.end_row();
                        ui.label("プロジェクトの単位");
                        egui::ComboBox::from_id_salt("crd-unit")
                            .selected_text(g.unit.clone())
                            .show_ui(ui, |ui| {
                                for u in UNITS {
                                    ui.selectable_value(&mut g.unit, u.to_string(), u);
                                }
                            });
                        ui.end_row();
                    });
                ui.weak(
                    "取り込みの配置「プロジェクト基準点」「測量点」と、IFC 書き出しの IfcMapConversion に使います。",
                );
                apply = ui.button("適用").clicked();
            });
        if apply {
            self.run_args(
                "io.coords",
                json!({"epsg": g.epsg, "crs_name": g.crs_name, "unit": g.unit, "true_north": g.true_north,
                    "survey_e": g.survey[0], "survey_n": g.survey[1], "survey_h": g.survey[2],
                    "base_e": g.base[0], "base_n": g.base[1], "base_h": g.base[2]}),
            );
        }
        self.io.coords = open.then_some(g);
    }

    fn pc_dialog(&mut self, ctx: &Context) {
        if !self.io.pc {
            return;
        }
        let mut open = true;
        let clouds: Vec<(String, daidalos_pointcloud::PointCloud)> = self
            .app
            .doc
            .query::<(&daidalos_core::components::Name, &daidalos_pointcloud::PointCloud)>()
            .iter()
            .map(|(n, p)| (n.0.clone(), p.clone()))
            .collect();
        let mut runs: Vec<(&str, Value)> = Vec::new();
        egui::Window::new("点群の表示設定")
            .collapsible(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .open(&mut open)
            .show(ctx, |ui| {
                if clouds.is_empty() {
                    ui.label("点群がありません(取り込み・リンクから LAS・PLY を取り込む)");
                }
                for (n, p) in &clouds {
                    let mut dp = p.display.clone();
                    ui.strong(format!("{n}({} 点)", p.count));
                    let mut chg = false;
                    ui.horizontal(|ui| {
                        chg |= ui.checkbox(&mut dp.visible, "表示").changed();
                        ui.label("色");
                        for (k, l) in [("rgb", "RGB"), ("height", "標高"), ("mono", "単色")] {
                            chg |= ui.selectable_value(&mut dp.color_mode, k.to_string(), l).changed();
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("点の大きさ(m)");
                        chg |= ui
                            .add(egui::DragValue::new(&mut dp.point_size).speed(0.005).range(0.005..=2.0))
                            .changed();
                        ui.label("密度(点数)");
                        chg |= ui
                            .add(
                                egui::DragValue::new(&mut dp.density)
                                    .speed(1000.0)
                                    .range(1000..=2_000_000),
                            )
                            .changed();
                    });
                    let mut a = json!({"name": n, "visible": dp.visible, "color_mode": dp.color_mode,
                        "point_size": dp.point_size, "density": dp.density});
                    ui.horizontal(|ui| {
                        let mut z_on = dp.z_clip.is_some();
                        let mut z = dp.z_clip.unwrap_or([p.min[2], p.max[2]]);
                        let c1 = ui.checkbox(&mut z_on, "標高クリップ").changed();
                        let c2 = ui
                            .add(egui::DragValue::new(&mut z[0]).speed(0.05).prefix("下 "))
                            .changed()
                            | ui.add(egui::DragValue::new(&mut z[1]).speed(0.05).prefix("上 "))
                                .changed();
                        if c1 || (c2 && z_on) {
                            chg = true;
                            if z_on {
                                a["z_lo"] = json!(z[0]);
                                a["z_hi"] = json!(z[1]);
                            } else {
                                a["clear_z"] = json!(true);
                            }
                        }
                    });
                    ui.horizontal(|ui| {
                        let mut r_on = dp.region.is_some();
                        let mut r = dp.region.unwrap_or([p.min[0], p.min[1], p.max[0], p.max[1]]);
                        let c1 = ui.checkbox(&mut r_on, "領域").changed();
                        let mut c2 = false;
                        for (k, l) in ["x0 ", "y0 ", "x1 ", "y1 "].iter().enumerate() {
                            c2 |= ui.add(egui::DragValue::new(&mut r[k]).speed(0.1).prefix(*l)).changed();
                        }
                        if c1 || (c2 && r_on) {
                            chg = true;
                            if r_on {
                                (a["x0"], a["y0"], a["x1"], a["y1"]) =
                                    (json!(r[0]), json!(r[1]), json!(r[2]), json!(r[3]));
                            } else {
                                a["clear_region"] = json!(true);
                            }
                        }
                    });
                    if chg {
                        runs.push(("pc.display", a));
                    }
                    ui.horizontal(|ui| {
                        ui.label("ノイズ除去");
                        if ui.button("統計的外れ値").clicked() {
                            runs.push(("pc.filter", json!({"mode": "outlier"})));
                        }
                        if ui.button("ボクセル間引き 5 cm").clicked() {
                            runs.push(("pc.filter", json!({"mode": "voxel", "voxel": 0.05})));
                        }
                    });
                    ui.separator();
                }
            });
        self.io.pc = open;
        for (id, a) in runs {
            self.run_args(id, a);
        }
    }

    /// 台本の `io <動詞> …`。ボタンと同じ関数を通る
    pub fn io_script(&mut self, rest: &str) -> Result<(), String> {
        let (verb, arg) = rest.split_once(' ').map_or((rest, ""), |(a, b)| (a, b.trim()));
        let num = |s: &str| s.parse::<f64>().map_err(|_| format!("{s} は数値ではありません"));
        match verb {
            "open" => {
                let id = match arg {
                    "import" => "io.import",
                    "export" => "io.export",
                    "links" => "io.links",
                    "coords" => "io.coords",
                    "pc" => "pc.display",
                    a => return Err(format!("開けない画面: {a}")),
                };
                self.io_open(id);
            }
            "drop" => self.io_drop(arg),
            "close" => {
                self.io.import = None;
                self.io.export = None;
                self.io.links = None;
                self.io.coords = None;
                self.io.pc = false;
            }
            "wait" => {
                while self.io.job.is_some() {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                    self.io_job_poll();
                }
            }
            "cancel" => {
                if let Some(j) = &self.io.job {
                    j.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                }
            }
            "go" => {
                if self.io.import.is_some() {
                    self.import_go();
                    // 台本では完了まで待つ(`io cancel` を使う台本は `io go` の代わりに `io gonow` ではなく import を直接呼ぶ)
                    if arg != "async" {
                        let _ = self.io_script("wait");
                    }
                } else {
                    self.export_go();
                }
            }
            "pcremove" => self.run_args("pc.remove", json!({"name": arg})),
            "sel" => self.io.links.get_or_insert_with(Default::default).sel = arg.into(),
            "link" => {
                let (v, x) = arg.split_once(' ').map_or((arg, ""), |(a, b)| (a, b.trim()));
                let n = self.io.links.as_ref().map(|l| l.sel.clone()).unwrap_or_default();
                match v {
                    "reload" => self.link_act(
                        "io.link.reload",
                        &n,
                        if x.is_empty() { Value::Null } else { json!({"path": x}) },
                    ),
                    "unload" => self.link_act("io.link.unload", &n, Value::Null),
                    "remove" => self.link_act("io.link.remove", &n, Value::Null),
                    "path" => self.link_act("io.link.path", &n, json!({"path_type": x})),
                    _ => return Err(format!("link の動詞: {v}")),
                }
            }
            "preset" => {
                let (v, x) = arg.split_once(' ').map_or((arg, ""), |(a, b)| (a, b.trim()));
                let (kind, cur) = match (&self.io.import, &self.io.export) {
                    (Some(d), _) => ("import".to_string(), d.values()),
                    (_, Some(d)) => (d.kind().to_string(), d.values()),
                    _ => return Err("取り込み・書き出しの画面を開いてください".into()),
                };
                let p = &mut self.io.presets;
                let sel = self
                    .io
                    .import
                    .as_ref()
                    .map(|d| d.sel.clone())
                    .or_else(|| self.io.export.as_ref().map(|d| d.sel.clone()))
                    .unwrap_or_default();
                let new_sel = match v {
                    "save" => {
                        p.upsert(&kind, x, cur);
                        x.to_string()
                    }
                    "dup" => p.duplicate(&kind, &sel).ok_or("複製するプリセットを選んでください")?,
                    "rename" => {
                        p.rename(&kind, &sel, x)?;
                        x.to_string()
                    }
                    "del" => {
                        p.delete(&kind, &sel);
                        String::new()
                    }
                    "load" => {
                        let vals = p.get(&kind, x).ok_or("プリセットがありません")?.values.clone();
                        if let Some(d) = self.io.import.as_mut() {
                            d.load(&vals);
                        }
                        if let Some(d) = self.io.export.as_mut() {
                            d.load(&vals);
                        }
                        x.to_string()
                    }
                    _ => return Err(format!("preset の動詞: {v}")),
                };
                let _ = self.io.presets.save(&self.io.presets_path);
                if let Some(d) = self.io.import.as_mut() {
                    d.sel = new_sel.clone();
                    d.name = new_sel.clone();
                }
                if let Some(d) = self.io.export.as_mut() {
                    d.sel = new_sel.clone();
                    d.name = new_sel;
                }
            }
            "set" => {
                let (k, x) = arg.split_once(' ').ok_or("io set <項目> <値>")?;
                let x = x.trim();
                let dir = self.project_dir();
                if let Some(d) = self.io.import.as_mut() {
                    match k {
                        "path" => d.path = x.into(),
                        "kind" => d.kind = x.into(),
                        "path_type" => d.path_type = x.into(),
                        "placement" => d.opts.placement = x.into(),
                        "unit" => d.opts.unit = x.into(),
                        "rotation" => d.opts.rotation = num(x)?,
                        "ox" => d.opts.offset[0] = num(x)?,
                        "oy" => d.opts.offset[1] = num(x)?,
                        "oz" => d.opts.offset[2] = num(x)?,
                        _ => return Err(format!("取り込みに項目 {k} はありません")),
                    }
                } else if let Some(d) = self.io.export.as_mut() {
                    match k {
                        "fmt" => d.set_fmt(
                            EXPORT_FMTS
                                .iter()
                                .position(|f| f.eq_ignore_ascii_case(x))
                                .ok_or("形式が違います")?,
                            &dir,
                        ),
                        "path" => d.path = x.into(),
                        "mvd" => d.mvd = x.into(),
                        "coord_base" => d.coord_base = x.into(),
                        "pset" => {
                            d.psets = x
                                .split(',')
                                .filter_map(|r| r.split_once('='))
                                .map(|(a, b)| (a.into(), b.into()))
                                .collect()
                        }
                        "layers" => d.layers = daidalos_io::commands::layer_map(x),
                        "scale" => d.scale = num(x)?,
                        "elevation" => d.elevation = num(x)?,
                        _ => return Err(format!("書き出しに項目 {k} はありません")),
                    }
                } else if let Some(g) = self.io.coords.as_mut() {
                    match k {
                        "epsg" => g.epsg = num(x)? as u32,
                        "crs" => g.crs_name = x.into(),
                        "north" => g.true_north = num(x)?,
                        "survey" | "base" => {
                            let v: Vec<f64> = x.split_whitespace().map(|s| s.parse().unwrap_or(0.0)).collect();
                            let t = if k == "survey" { &mut g.survey } else { &mut g.base };
                            for (i, c) in v.iter().take(3).enumerate() {
                                t[i] = *c;
                            }
                        }
                        _ => return Err(format!("座標系に項目 {k} はありません")),
                    }
                } else {
                    return Err("画面が開いていません".into());
                }
            }
            "apply" => {
                if let Some(g) = self.io.coords.clone() {
                    self.run_args(
                        "io.coords",
                        json!({"epsg": g.epsg, "crs_name": g.crs_name, "unit": g.unit, "true_north": g.true_north,
                            "survey_e": g.survey[0], "survey_n": g.survey[1], "survey_h": g.survey[2],
                            "base_e": g.base[0], "base_n": g.base[1], "base_h": g.base[2]}),
                    );
                }
            }
            v => return Err(format!("io の動詞: {v}")),
        }
        if let Some(e) = self.app.last_error.take() {
            return Err(e);
        }
        Ok(())
    }
}
