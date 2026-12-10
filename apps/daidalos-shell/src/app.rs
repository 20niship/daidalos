//! シェル本体。中央のビューポートは viewer の `App` と `daidalos-render` を流用する。

use std::collections::HashMap;
use std::sync::mpsc::Receiver;

use daidalos_job::Event;
use daidalos_render::{Gpu, Renderer};
use daidalos_view::ViewDef;
use daidalos_viewer::{App, IMPLEMENTED, Layout as ViewLayout};
use eframe::egui_wgpu::RenderState;
use egui::{Frame, Margin, Panel};

use crate::chrome::work_margin;
use crate::style::GAP;

use crate::theme::{Rgb, Theme, Themes};
use crate::workspace::{self, SideTab, Ws};
use crate::{layout, theme};

pub(crate) const TITLE_H: f32 = 34.0;
pub(crate) const WS_H: f32 = 28.0;
pub(crate) const STATUS_H: f32 = 22.0;
pub(crate) const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

/// ビューポートの描画先。egui には sRGB 変換なしの見え方(Rgba8Unorm)で渡す
pub(crate) struct Target {
    pub tex: wgpu::Texture,
    pub view: wgpu::TextureView,
    pub id: egui::TextureId,
    pub size: (u32, u32),
}

pub(crate) struct DocTab {
    pub name: String,
    pub def: ViewDef,
    pub layout: ViewLayout,
    /// 保存済みのビュー要素(あれば)
    pub vid: Option<daidalos_core::ElementId>,
    /// シートを開いているタブ
    pub sheet: Option<daidalos_core::ElementId>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Bottom {
    Log,
    /// 建具表・DES の結果など、ドメインの表
    Table,
    Python,
    /// 操作履歴(再実行・台本として保存)
    History,
}

pub(crate) struct PaletteState {
    pub query: String,
    pub sel: usize,
}

pub(crate) struct LogEntry {
    pub time_ms: u64,
    pub plugin: String,
    pub msg: String,
}

/// 文書の変更の印(変更 tick・要素数・操作履歴の長さ・意匠か)
pub(crate) type BrowserStamp = (u32, usize, usize, u8);

pub(crate) struct Shell {
    /// 「サンプルを開く」の一覧(`samples.toml`。起動時に読む)
    pub samples: Vec<daidalos_viewer::sample::Sample>,
    /// プロジェクトブラウザのツリー(文書の変更の印と、作ったツリー)
    pub browser_cache: Option<(BrowserStamp, std::rc::Rc<Vec<crate::tree::Node>>)>,
    pub rs: RenderState,
    pub r: Renderer,
    pub app: App,
    pub target: Option<Target>,
    pub dragging: bool,
    pub mods: (bool, bool, bool),
    pub settings: layout::Settings,
    pub saved: layout::Settings,
    pub themes: Themes,
    pub theme: Theme,
    pub wss: Vec<Ws>,
    pub ws_id: String,
    pub side: Option<SideTab>,
    pub ctx_tab: bool,
    /// 今出しているツールのコンテキストタブの名前
    pub tool_ctx_name: Option<String>,
    pub palette: Option<PaletteState>,
    pub dialog: Option<crate::argdialog::ArgDialog>,
    /// 「図面で指定」の間、隠しているダイアログ(取れたら戻す)と、その引数の添字
    pub dialog_hidden: Option<(crate::argdialog::ArgDialog, usize)>,
    /// コマンド ID ごとの前回の引数(ダイアログの初期値)
    pub last_args: HashMap<String, serde_json::Value>,
    /// 実行したコマンドと引数の履歴(操作履歴パネル・再実行・スクリプト書き出し)
    pub history: Vec<(String, serde_json::Value)>,
    /// 画面確認用: 右クリックメニューの項目を窓で見せる
    pub ctx_demo: bool,
    /// アプリボタンのファイルメニューを開いているか
    pub file_menu: bool,
    /// 未保存の変更を捨てる操作の確認待ち(コマンド ID と引数)
    pub confirm: Option<(String, serde_json::Value)>,
    /// ヘルプ(操作体系)を開いているか
    pub help_open: bool,
    pub cmd_query: String,
    pub tabs: Vec<DocTab>,
    pub tab: usize,
    pub bottom: Bottom,
    pub kind_filter: Option<String>,
    pub edits: HashMap<&'static str, String>,
    /// 汎用プロパティ欄の編集中の文字列(`component.field` → 文字列)
    pub gen_edits: HashMap<String, String>,
    pub declui: daidalos_declui::State,
    pub edits_for: Vec<daidalos_core::ElementId>,
    pub log: Vec<LogEntry>,
    pub oplog_seen: usize,
    pub events: Receiver<Event>,
    pub cursor: Option<[f64; 2]>,
    pub vu: crate::views_ui::ViewsUi,
    pub ru: crate::render_ui::RenderUi,
    pub mat: crate::material_ui::MaterialUi,
    /// 取り込み・書き出し・リンク管理などの画面
    pub io: crate::io_ui::IoUi,
    /// CAD 図形のレイヤ管理・3D の平面
    pub cad: crate::cad_ui::CadUi,
    pub publ: crate::publish_ui::PublishUi,
    pub lx: crate::landxml_ui::LxUi,
    pub clash: crate::clash_ui::ClashUi,
    /// モデル比較(ダイアログ・差分パネル)
    pub diff: crate::diff_ui::DiffUi,
    pub cube: crate::cube_ui::CubeUi,
    pub cut: crate::cut_ui::CutUi,
    /// 計測・課題(BCF)
    pub iss: crate::issues_ui::IssuesUi,
    pub py_code: String,
    /// アプリ内の Python コンソール(最初の実行で CPython を起動する)
    pub py: daidalos_py::Console,
    /// コンソールの出力(新しいものが後ろ)
    pub py_out: Vec<daidalos_py::Line>,
    /// マクロ記録中か(`py.record`)
    pub recording: bool,
    pub settings_open: bool,
    pub shots: Option<crate::shots::Shots>,
    pub rb: crate::ribbon::Ribbon,
    pub ws_x: (f32, f32),
    pub gallery: bool,
}

pub(crate) fn implemented(id: &str) -> bool {
    IMPLEMENTED.contains(&id)
        || matches!(id, "py.console" | "py.record" | "py.stubs")
        || daidalos_io::COMMANDS.contains(&id)
        || daidalos_arch::COMMANDS.contains(&id)
        || daidalos_factory::COMMANDS.contains(&id)
        || daidalos_struct::COMMANDS.contains(&id)
        || daidalos_qto::COMMANDS.contains(&id)
        || id == "struct.view"
        || matches!(
            id,
            "view.new"
                | "view.vg"
                | "view.filters"
                | "view.templates"
                | "view.sheet"
                | "view.pdf"
                | "view.tile"
                | "view.closeinactive"
                | "io.import"
                | "io.export"
                | "io.links"
                | "io.cad.layers"
                | "io.issues"
                | "io.clash"
                | "io.diff"
                | "io.diff.end"
                | "io.diff.csv"
                | "io.diff.report"
                | "io.publish"
                | "io.measure"
        )
        || daidalos_civil::COMMANDS.contains(&id)
        || daidalos_pointcloud::COMMANDS.contains(&id)
        || daidalos_construct::COMMANDS.contains(&id)
        || daidalos_elec::COMMANDS.contains(&id)
        || daidalos_mep::COMMANDS.contains(&id)
        || daidalos_mech::COMMANDS.contains(&id)
        || daidalos_cam::COMMANDS.contains(&id)
        || daidalos_rc::COMMANDS.contains(&id)
        || daidalos_cfd::COMMANDS.contains(&id)
        || daidalos_env::COMMANDS.contains(&id)
        || daidalos_rd::COMMANDS.contains(&id)
        || daidalos_plant::COMMANDS.contains(&id)
}

pub(crate) fn fill(c: Rgb) -> Frame {
    Frame::new().fill(c.color())
}

impl Shell {
    fn new(cc: &eframe::CreationContext<'_>) -> Shell {
        let rs = cc.wgpu_render_state.clone().expect("wgpu で動かす");
        let gpu = Gpu {
            instance: rs.instance.clone(),
            adapter: rs.adapter.clone(),
            device: rs.device.clone(),
            queue: rs.queue.clone(),
        };
        let r = Renderer::new(&gpu, FORMAT);
        let mut app = App::factory2((1280, 720));
        app.overlay = false;
        // 起動時に新規プロジェクトを開く(`DAIDALOS_NEW=large` など。性能確認用)
        if let Ok(kind) = std::env::var("DAIDALOS_NEW") {
            app.new_project(&kind);
        }
        let settings = layout::Settings::load(&layout::settings_path());
        let themes = Themes::load(&layout::config_dir());
        let theme = themes.get(&settings.theme).clone();
        theme::install_fonts(&cc.egui_ctx);
        cc.egui_ctx.set_global_style(theme.style());
        let events = app.host_mut().jobs().subscribe();
        let wss = workspace::list(app.host());
        let first = wss.first().cloned().expect("ワークスペースが 1 つはある");
        app.workspace = first.id.clone();
        app.set_layout(first.layout);
        let def = app
            .view
            .to_def(daidalos_view::ViewKind::ThreeD, daidalos_viewer::SCALE as u32);
        let mut sh = Shell {
            browser_cache: None,
            samples: daidalos_viewer::sample::index(&daidalos_viewer::repo()),
            rs,
            r,
            app,
            target: None,
            dragging: false,
            mods: (false, false, false),
            saved: settings.clone(),
            settings,
            themes,
            theme,
            ws_id: first.id.clone(),
            side: Some(first.panel),
            wss,
            ctx_tab: false,
            tool_ctx_name: None,
            palette: None,
            dialog: None,
            dialog_hidden: None,
            last_args: HashMap::new(),
            history: Vec::new(),
            file_menu: false,
            ctx_demo: false,
            confirm: None,
            help_open: false,
            cmd_query: String::new(),
            tabs: vec![DocTab {
                name: first.view.clone(),
                def,
                layout: first.layout,
                vid: None,
                sheet: None,
            }],
            tab: 0,
            bottom: Bottom::Log,
            kind_filter: None,
            edits: HashMap::new(),
            gen_edits: HashMap::new(),
            declui: Default::default(),
            edits_for: Vec::new(),
            log: Vec::new(),
            oplog_seen: 0,
            events,
            cursor: None,
            vu: Default::default(),
            ru: Default::default(),
            mat: Default::default(),
            io: Default::default(),
            cad: Default::default(),
            publ: Default::default(),
            lx: Default::default(),
            clash: Default::default(),
            diff: Default::default(),
            cube: Default::default(),
            cut: Default::default(),
            iss: Default::default(),
            py_code: crate::panels::PY_SAMPLES[0].1.into(),
            py: daidalos_py::Console::new(),
            py_out: Vec::new(),
            recording: false,
            settings_open: false,
            shots: crate::shots::Shots::from_env(),
            rb: Default::default(),
            ws_x: (0.0, 0.0),
            gallery: false,
        };
        sh.oplog_seen = sh.app.doc.oplog().len();
        sh
    }

    pub fn ws_index(&self) -> usize {
        self.wss.iter().position(|w| w.id == self.ws_id).unwrap_or(0)
    }

    pub fn ws(&self) -> &Ws {
        &self.wss[self.ws_index()]
    }

    pub fn save_if_changed(&mut self) {
        if self.settings != self.saved {
            if let Err(e) = self.settings.save(&layout::settings_path()) {
                eprintln!("設定を保存できません: {e}");
            }
            self.saved = self.settings.clone();
        }
    }

    pub fn set_theme(&mut self, ctx: &egui::Context, name: &str) {
        self.theme = self.themes.get(name).clone();
        self.settings.theme = self.theme.name.clone();
        ctx.set_global_style(self.theme.style());
        self.save_if_changed();
    }

    /// ワークスペースを切り替える。ビューの種類・サイドパネル・ドキュメントタブの名前が変わる
    pub fn set_ws(&mut self, id: &str) {
        let Some(w) = self.wss.iter().find(|w| w.id == id).cloned() else {
            return;
        };
        self.ws_id = w.id.clone();
        self.app.workspace = w.id.clone();
        self.app.set_layout(w.layout);
        self.side = Some(w.panel);
        self.ctx_tab = false;
        self.kind_filter = None;
        if let Some(t) = self.tabs.get_mut(self.tab) {
            t.name = w.view.clone();
            t.layout = w.layout;
        }
        self.app.status = format!("ワークスペース: {}({})", w.title, w.view);
    }

    /// コマンドを実行する。未実装は理由を出すだけで、実装済みは M4 の単一の経路(`App::command`)を通る
    pub fn run(&mut self, id: &str) {
        let id = if id == "core.save" && self.app.project_path().is_none() {
            "core.saveas"
        } else {
            id
        };
        if id.starts_with("tool.") {
            self.app.tool_action(id);
            return;
        }
        if self.io_open(id)
            || self.cad_open(id)
            || self.iss_open(id)
            || self.clash_open(id)
            || self.diff_open(id)
            || self.lx_open(id)
            || self.pub_open(id)
        {
            return;
        }
        if !self.open_dialog(id, None) {
            self.run_args(id, serde_json::Value::Null);
        }
    }

    /// 引数ダイアログを開く(`preset` があれば欄に入れておく)。ダイアログを出さないコマンドは偽
    pub fn open_dialog(&mut self, id: &str, preset: Option<&serde_json::Value>) -> bool {
        let reg = self.app.host().registry().get(id);
        let schema = reg.map(|c| (c.title.clone(), c.args_schema.0.clone(), c.dialog));
        if let Some((title, args, true)) = schema.filter(|_| implemented(id))
            && let Some(mut d) = crate::argdialog::ArgDialog::new(id, &title, &args)
        {
            for (i, a) in args.iter().enumerate() {
                if let Some(r) = &a.refs {
                    d.cands[i] = self.app.candidates(r);
                }
            }
            d.selected = self.app.selected_names();
            if let Some(last) = self.last_args.get(id).filter(|_| preset.is_none()) {
                // 前回の値が今の宣言で入らなければ、既定値のまま
                let _ = d.form.set_all(last);
            }
            if let Some(p) = preset {
                let _ = d.form.set_all(p);
            }
            self.dialog = Some(d);
            return true;
        }
        false
    }

    /// 直前のコマンドを同じ引数で開き直す(Enter / Space)。ダイアログがあるコマンドは前回の値が入る
    pub fn repeat_last(&mut self) {
        let Some((id, args)) = self.history.last().cloned() else {
            return;
        };
        if self.dialog.is_some() || self.dialog_hidden.is_some() {
            return;
        }
        let has_dialog = self
            .app
            .host()
            .registry()
            .get(&id)
            .is_some_and(|c| c.dialog && !c.args_schema.0.is_empty());
        if has_dialog {
            self.run(&id);
        } else {
            self.run_args(&id, args);
        }
    }

    pub fn run_args(&mut self, id: &str, args: serde_json::Value) {
        if !args.is_null() {
            self.last_args.insert(id.into(), args.clone());
        }
        if !matches!(id, "core.undo" | "core.redo") {
            self.history.push((id.into(), args.clone()));
        }
        let (title, plugin) = self
            .app
            .host()
            .registry()
            .get(id)
            .map_or((id.to_string(), String::new()), |c| (c.title.clone(), c.plugin.clone()));
        if self.run_view_command(id) {
        } else if let Some(msg) = self.run_python_command(id) {
            self.app.status = msg;
        } else if !implemented(id)
            && self
                .app
                .host()
                .registry()
                .get(id)
                .is_none_or(|c| c.tier != daidalos_command::Tier::Python)
        {
            self.app.status = format!("{title} は未実装です");
        } else {
            self.app.command_args(id, args);
        }
        // 建具表・DES・干渉の結果は下の「表・結果」に出す
        if matches!(
            id,
            "arch.schedule"
                | "arch.fschedule"
                | "plant.validate"
                | "arch.room"
                | "fac.des"
                | "fac.clear"
                | "struct.frame"
                | "struct.check"
                | "acme.beam-opt.run"
                | "qto.compare"
                | "civil.volume"
                | "pc.compare"
                | "pc.fit"
                | "con.clash"
                | "con.crane"
                | "con.qty"
                | "mep.size"
                | "mep.pressure"
                | "mep.clash"
                | "mep.load"
                | "el.load"
                | "el.cable"
                | "el.short"
                | "el.coord"
                | "el.light"
                | "el.panel"
                | "cfd.run"
                | "env.isochrone"
                | "env.energy"
        ) {
            self.bottom = Bottom::Table;
        }
        let msg = format!("{id}: {}", self.app.status);
        self.push_log(&plugin, msg);
    }

    /// `py.*` コマンド(コンソールの操作)。該当すれば状態の文を返す
    fn run_python_command(&mut self, id: &str) -> Option<String> {
        let (code, msg) = match id {
            "py.console" => ("", "Python コンソールを開きました(実行で CPython を起動します)"),
            "py.record" if !self.recording => ("_rec = dd.record()", "マクロ記録を開始しました"),
            "py.record" => (
                "print(_rec.stop('scripts/macro.py'))",
                "マクロ記録を終了しました(scripts/macro.py に保存、コードはコンソールに出力)",
            ),
            "py.stubs" => (
                "print(*dd.stubs.generate(doc, '.daidalos/stubs'), sep='\\n')",
                "型スタブを .daidalos/stubs に生成します",
            ),
            _ => return None,
        };
        self.bottom = Bottom::Python;
        if id == "py.record" {
            self.recording = !self.recording;
        }
        if !code.is_empty() {
            self.py.run(code);
        }
        Some(msg.into())
    }

    pub fn push_log(&mut self, plugin: &str, msg: String) {
        let time_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64);
        self.log.push(LogEntry {
            time_ms,
            plugin: plugin.into(),
            msg,
        });
    }

    /// ジョブのログと、新しく積まれた操作ログをログ欄に流す
    fn pump_logs(&mut self) {
        while let Ok(e) = self.events.try_recv() {
            match e {
                Event::Log(l) => self.log.push(LogEntry {
                    time_ms: l.time_ms,
                    plugin: l.plugin,
                    msg: l.message,
                }),
                Event::Started { name, plugin, .. } => self.push_log(&plugin, format!("ジョブ開始: {name}")),
                Event::Finished { id, status } => self.push_log("job", format!("ジョブ {id:?} 終了: {status:?}")),
                Event::Progress { .. } => {}
            }
        }
        let n = self.app.doc.oplog().len();
        for i in self.oplog_seen.min(n)..n {
            let r = &self.app.doc.oplog()[i];
            let e = LogEntry {
                time_ms: r.time_ms,
                plugin: "tx".into(),
                msg: format!("commit: {}", r.label),
            };
            self.log.push(e);
        }
        self.oplog_seen = n;
        if self.log.len() > 500 {
            self.log.drain(..self.log.len() - 500);
        }
    }

    /// 物理ピクセルの大きさに合わせて描画先を作り直す
    pub fn ensure_target(&mut self, size: (u32, u32)) {
        if self.target.as_ref().is_some_and(|t| t.size == size) {
            return;
        }
        let mut renderer = self.rs.renderer.write();
        if let Some(old) = self.target.take() {
            renderer.free_texture(&old.id);
            old.tex.destroy();
        }
        let tex = self.rs.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("ビューポート"),
            size: wgpu::Extent3d {
                width: size.0,
                height: size.1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[wgpu::TextureFormat::Rgba8Unorm],
        });
        let view = tex.create_view(&Default::default());
        let raw = tex.create_view(&wgpu::TextureViewDescriptor {
            format: Some(wgpu::TextureFormat::Rgba8Unorm),
            ..Default::default()
        });
        let id = renderer.register_native_texture(&self.rs.device, &raw, wgpu::FilterMode::Linear);
        self.target = Some(Target { tex, view, id, size });
        self.app.event(daidalos_viewer::Input::Resize(size.0, size.1));
    }
}

thread_local! {
    static PROF: std::cell::RefCell<(std::collections::BTreeMap<&'static str, f64>, u32, std::time::Instant)> =
        std::cell::RefCell::new((Default::default(), 0, std::time::Instant::now()));
}

/// `DAIDALOS_PROFILE=1` のとき、UI の各区間の平均時間(ms)を 2 秒ごとに標準エラーへ出す(重い所を探すための計測)
pub(crate) fn prof<T>(name: &'static str, f: impl FnOnce() -> T) -> T {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if !*ON.get_or_init(|| std::env::var_os("DAIDALOS_PROFILE").is_some()) {
        return f();
    }
    let t = std::time::Instant::now();
    let r = f();
    let ms = t.elapsed().as_secs_f64() * 1e3;
    PROF.with(|p| *p.borrow_mut().0.entry(name).or_default() += ms);
    r
}

fn prof_frame() {
    PROF.with(|p| {
        let mut p = p.borrow_mut();
        p.1 += 1;
        if p.2.elapsed().as_secs_f64() >= 2.0 {
            let n = p.1 as f64;
            let line: Vec<String> = p.0.iter().map(|(k, v)| format!("{k} {:.1}", v / n)).collect();
            eprintln!(
                "[prof] {} フレーム / {:.1} fps: {} (ms/フレーム)",
                p.1,
                n / p.2.elapsed().as_secs_f64(),
                line.join(" | ")
            );
            p.0.clear();
            p.1 = 0;
            p.2 = std::time::Instant::now();
        }
    });
}

impl eframe::App for Shell {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        // ワークスペースはプラグインの有効 / 無効で変わる
        self.wss = prof("workspaces", || workspace::list(self.app.host()));
        if !self.wss.iter().any(|w| w.id == self.ws_id) {
            let id = self.wss.first().map(|w| w.id.clone()).unwrap_or_default();
            self.set_ws(&id);
        }
        self.pump_logs();
        self.app.pump_python(&self.py);
        self.py_out.extend(self.py.poll());
        if matches!(
            self.py.state(),
            daidalos_py::State::Starting | daidalos_py::State::Running
        ) {
            ctx.request_repaint_after(std::time::Duration::from_millis(30));
        }
        prof("jobs", || self.app.pump_jobs());
        prof("drive", || self.drive(&ctx));
        if let Some(id) = self.app.take_dialog() {
            self.run(&id);
        }
        // 実行中のジョブ(DES)の結果を拾うために、画面を描き直し続ける
        if self.app.busy() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::K)) {
            self.palette = match self.palette {
                Some(_) => None,
                None => Some(PaletteState {
                    query: String::new(),
                    sel: 0,
                }),
            };
        }
        let t = self.theme.clone();

        let cx = self.app.context();
        self.rb = prof("ribbon_build", || {
            crate::ribbon::build(self.app.host(), &cx, &implemented)
        });

        // ツール中は「配置 | 壁」などのコンテキストタブを出す(始めたときに開く)
        let tool_ctx = self.app.tool_context();
        if let Some((title, items)) = &tool_ctx {
            if self.tool_ctx_name.as_deref() != Some(title) {
                self.ctx_tab = true;
            }
            self.rb.context = Some((title.clone(), crate::ribbon::tool_groups(items)));
        } else if self.tool_ctx_name.is_some() {
            self.ctx_tab = false;
        }
        self.tool_ctx_name = tool_ctx.map(|c| c.0);

        prof("title+tabs", || {
            self.title_bar(ui, &t);
            self.ws_tabs(ui, &t);
        });
        prof("ribbon", || self.ribbon(ui, &t));
        prof("option_bar", || self.option_bar(ui, &t));
        Panel::bottom("status")
            .exact_size(STATUS_H)
            .frame(fill(t.rib))
            .show(ui, |ui| prof("status", || self.status_bar(ui, &t)));
        self.activity_bar(ui, &t);
        let gap = GAP as f32;
        let bgf = |l, r| Frame::new().fill(t.bg.color()).inner_margin(work_margin(l, r));
        let mut side_w = self.settings.layout.side;
        if let Some(tab) = self.side {
            let side = Panel::left("side")
                .default_size(self.settings.layout.side + gap)
                .size_range(layout::SIDE_RANGE.0 + gap..=layout::SIDE_RANGE.1 + gap)
                .resizable(true)
                .frame(bgf(0, GAP))
                .show(ui, |ui| prof("side_panel", || self.side_panel(ui, &t, tab)));
            side_w = side.response.rect.width() - gap;
        }
        let right = Panel::right("props")
            .default_size(self.settings.layout.right + 2.0 * gap)
            .size_range(layout::RIGHT_RANGE.0 + 2.0 * gap..=layout::RIGHT_RANGE.1 + 2.0 * gap)
            .resizable(true)
            .frame(bgf(GAP, GAP))
            .show(ui, |ui| prof("inspector", || self.inspector(ui, &t)));
        let bottom = Panel::bottom("bottom")
            .default_size(self.settings.layout.bottom + 2.0 * gap)
            .size_range(layout::BOTTOM_RANGE.0 + 2.0 * gap..=layout::BOTTOM_RANGE.1 + 2.0 * gap)
            .resizable(true)
            .frame(bgf(0, 0));
        // 画面確認用: 下ペインを最小にして、図面・3D を広く撮る
        let bottom = if self.diff.clean {
            bottom.exact_size(28.0)
        } else {
            bottom
        };
        let bottom = bottom.show(ui, |ui| prof("bottom", || self.bottom_pane(ui, &t)));
        egui::CentralPanel::default()
            .frame(Frame::new().fill(t.bg.color()).inner_margin(Margin {
                left: 0,
                right: 0,
                top: GAP,
                bottom: 0,
            }))
            .show(ui, |ui| prof("center", || self.center(ui, &t)));
        self.palette_window(&ctx, &t);
        self.views_dialogs(&ctx, &t);
        self.render_dialogs(&ctx);
        self.io_dialogs(&ctx);
        self.cad_dialogs(&ctx, &t);
        self.iss_dialogs(&ctx);
        self.clash_dialog(&ctx);
        self.diff_dialog(&ctx);
        self.diff_panel(&ctx);
        self.diff_legend(&ctx);
        self.lx_dialog(&ctx);
        self.pub_dialog(&ctx);
        self.sheet_dialogs(&ctx);
        self.file_menu_ui(&ctx);
        if let Some(mut d) = self.dialog.take() {
            let mut open = true;
            match d.show(&ctx, &mut open) {
                crate::argdialog::Action::Run(args) => self.run_args(&d.id, args),
                crate::argdialog::Action::Pick(i, mode) => {
                    self.app.start_pick(&mode);
                    self.dialog_hidden = Some((d, i));
                }
                crate::argdialog::Action::None if open => self.dialog = Some(d),
                crate::argdialog::Action::None => {}
            }
        }
        // 「図面で指定」が終わったらダイアログを戻す
        if self.dialog_hidden.is_some()
            && let Some(r) = self.app.pick_result.take()
            && let Some((mut d, i)) = self.dialog_hidden.take()
        {
            if let Some(t) = r {
                d.apply_pick(i, &t);
            }
            self.dialog = Some(d);
        }
        self.icon_gallery(&ctx, &t);
        // この描画の中で始まった生成(大規模モデルの平面図など)の結果を拾うために、終わるまで描き直し続ける
        if self.app.busy() {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }
        // 計測のときは描き続けて、実際に出せる fps を測る
        if std::env::var_os("DAIDALOS_PROFILE").is_some() {
            ctx.request_repaint();
        }
        prof_frame();

        // 境界をつかんでいる間は保存せず、離したときに 1 回だけ書く
        self.settings.layout = layout::Layout {
            side: side_w,
            right: right.response.rect.width() - 2.0 * gap,
            bottom: bottom.response.rect.height() - 2.0 * gap,
        };
        if !ctx.input(|i| i.pointer.any_down()) {
            self.save_if_changed();
        }
    }
}

pub fn run() -> eframe::Result {
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1600.0, 1000.0])
            .with_title("Daidalos"),
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };
    eframe::run_native("daidalos-desktop", opts, Box::new(|cc| Ok(Box::new(Shell::new(cc)))))
}
