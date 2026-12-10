//! ビューアの状態機械。窓(winit)からもスクリプトからも同じ [`Input`] を [`App::event`] に入れて動かす。

pub mod decl;
pub mod diff;
pub mod diff_report;
pub mod domains;
mod gizmo;
pub mod large;
pub mod livecut;
mod modify;
mod plugins;
pub mod sample;
pub mod script;
pub mod tempdim;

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
        alt: bool,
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
    /// 構造: 上 60% が軸組図(応力図)、下 40% が伏図
    Frame,
}

/// カテゴリの表示切替(Shift + 1〜6)
/// `Ctrl 3` → (フロア, 3)、`Ctrl Shift 2` → (系統, 2)。`Ctrl 0` は解除
fn filter_key(k: &str) -> Option<(daidalos_view::FilterKind, usize)> {
    use daidalos_view::FilterKind as K;
    let rest = k.strip_prefix("Ctrl ")?;
    let (kind, d) = match rest.strip_prefix("Shift ") {
        Some(d) => (K::System, d),
        None => (K::Floor, rest),
    };
    (d.len() == 1)
        .then(|| d.parse::<usize>().ok())
        .flatten()
        .map(|n| (kind, n))
}

pub const CATEGORIES: [&str; 6] = ["構造柱", "構造フレーム", "外壁", "生産設備", "配管", "通り芯"];

pub const SCALE: f64 = 200.0;

/// 操作のヘルプ(ヘルプウィンドウとステータスバーの一覧)
pub const HELP_LINES: [&str; 12] = [
    "左ドラッグ: 窓選択(左→右は完全に含むもの、右→左は交差するもの。Shift で追加)",
    "中ドラッグ または Alt+左ドラッグ: 回転(平面図では移動)",
    "Shift+中ドラッグ: 移動(パン)",
    "ホイール: ズーム",
    "クリック: 選択(Shift で追加)、Esc: 解除・作図の取消、右クリック: メニュー(作図中は確定・取消)",
    "Delete: 選択を削除、Enter / Space: 直前のコマンドを繰り返す(前回の値が入る)",
    "Ctrl+Z / Ctrl+Y: 元に戻す・やり直す、Ctrl+K: コマンド検索、Ctrl+N: 新規、Ctrl+S: 保存",
    "F: 全体表示、Z: 選択にズーム、P: 3D・平面図の切替、6〜9: 視点",
    "H: 隠す、I: 分離、U: 戻す、S: 断面ボックス、V: ビューを保存",
    "引数のあるコマンドは、ボタンを押すとダイアログが開く(「図面で指定」で平面図をクリックして入力)",
    "表・部品の引数は表エディタ(行の追加・複製・並べ替え、CSV の貼り付け)で入力する",
    "下の「操作履歴」から再実行と、台本(.txt)としての保存ができる",
];

/// 梁断面最適化のプラグイン ID(結果は確認してから適用する)
pub const OPT_PLUGIN: &str = "acme.beam-opt";

#[derive(Default)]
struct Mouse {
    down: Option<(Button, [f64; 2])>,
    last: [f64; 2],
    dragged: bool,
    shift: bool,
    ctrl: bool,
    alt: bool,
}

/// 別スレッドで作っている平面図
struct PlanJob {
    rev: u64,
    win: Option<[[f64; 2]; 2]>,
    ppm: f64,
    handle: std::thread::JoinHandle<(Drawing, Option<daidalos_view::plan::PlanIndex>)>,
}

/// 文書を書き換える入口。平面図の生成スレッドが文書を持っているので、終わるのを待ってから渡す
fn dm<'a>(doc: &'a mut Arc<Document>, job: &mut Option<PlanJob>) -> &'a mut Document {
    if let Some(j) = job.take() {
        let _ = j.handle.join();
    }
    Arc::get_mut(doc).expect("平面図の生成は止めた")
}

pub struct App {
    pub title: String,
    /// 文書。設備図の生成(別スレッド)と共有するので Arc。書き換えは [`App::doc_mut`] か `dm`(生成の終了を待つ)から
    pub doc: Arc<Document>,
    dag: Dag,
    pub geom: Geom,
    /// 書き出しなどのプラグインが見る形状の置き場。`geom` を入れ替えたら同じものを入れる
    geom_handle: Arc<Mutex<Geom>>,
    host: Host,
    /// 今のワークスペース(when の `workspace` に入る)
    pub workspace: String,
    /// struct.section に渡す選択(コマンドの引数に選択はないので共有する)
    selection: Arc<Mutex<Vec<ElementId>>>,
    pub view: ViewState,
    pub scene: Scene,
    scene_dirty: bool,
    /// フィルタの色で書き換えたシーン要素(添字, 元の tint)
    vg_tinted: Vec<(usize, Option<[f32; 4]>)>,
    pub layout: Layout,
    pub plan: Option<Drawing>,
    pub sheet: Option<Xform2>,
    /// 構造の軸組図(`Layout::Frame` の上の図面)と、その座標変換
    pub elev: Option<Drawing>,
    pub elev_sheet: Option<Xform2>,
    /// 構造の結果の表示(荷重ケース・軸組図の通り芯。`struct.view` が変える)
    pub struct_view: Arc<Mutex<daidalos_struct::View>>,
    pub qto: daidalos_qto::Qto,
    /// 梁断面最適化の提案(確認待ち。「最適化結果を適用」で 1 つの Undo として適用する)
    pub opt_pending: Option<daidalos_core::ChangeSet>,
    /// 2D 図面の配色(シェルがテーマから入れる)
    pub palette: daidalos_render::DrawingPalette,
    pub size: (u32, u32),
    mouse: Mouse,
    pending_pick: Option<([f64; 2], bool)>,
    pub status: String,
    /// `core.view.filter` の結果の一言(状態表示に使う)
    filter_status: Option<String>,
    /// 平面図の高さの索引(ドキュメントが変わると作り直す)
    plan_index: Option<daidalos_view::plan::PlanIndex>,
    /// 今の `plan` の窓(None なら全体)と、作ったときの画面の 1 m あたり px(大規模モデルの LOD)
    plan_meta: Option<(Option<[[f64; 2]; 2]>, f64)>,
    /// 全体の図の外接箱(窓つきの図に切り替えても図面の合わせ込みを変えない)
    plan_bounds: Option<([f64; 2], [f64; 2])>,
    /// 窓つき・LOD つきにできる図(標準の平面図・設備図)か
    plan_clippable: bool,
    /// 前のフレームの図面の変換(パン・ズームが止まったかの判定)
    plan_seen: Option<Xform2>,
    /// 別スレッドで作っている平面図(大規模モデル)。文書を書き換える前に `dm` が終わりを待つ
    plan_job: Option<PlanJob>,
    /// 作り直している間、出し続ける前の図
    plan_old: Option<Drawing>,
    /// 無効にするたびに増える番号。古い生成結果を捨てる
    plan_gen: u64,
    /// 直近のコマンドが失敗したときのエラー(成功すると消える。スクリプトの検査用)
    pub last_error: Option<String>,
    /// 平面図で見ているレベルの高さ(m)。`arch.plan` で変わる
    pub plan_level: f64,
    /// 直前のフレームの描画時間(ms、GPU の完了まで)
    pub frame_ms: f64,
    pub overlay: bool,
    /// モデル比較(旧版との差分)。`None` なら比較していない
    pub diff: Option<diff::DiffSession>,
    /// 差分の 2D 図(鍵, 図)
    diff_plan: Option<(u64, Drawing)>,
    diff_sel: u64,
    view_index: usize,
    /// 開いた時点の Undo の数。モデルを作った Tx までは戻さない
    base_undo: usize,
    /// 開いている・保存したプロジェクト(`.dai`)。新規のものは None
    project: Option<(std::path::PathBuf, daidalos_store::Store)>,
    /// 最後に保存・読み込みしたときの Undo の数(今と違えば未保存)
    saved_undo: usize,
    /// アプリが、シェルにファイルダイアログ付きで実行してほしいコマンド(保存先がないときの Ctrl S など)
    want_dialog: Option<String>,
    /// 平面図で動かしている作図ツール(壁・設備の配置)
    pub tool: Option<Tool>,
    /// 断面図を出しているときの切断線
    pub section_cut: Option<([f64; 2], [f64; 2])>,
    /// 編集中の断面が対応する保存済みのビュー(`livecut`)
    pub live_view: Option<ElementId>,
    /// 切断位置をドラッグ中(2D は下書きで間引いて更新する)
    pub cut_drag: bool,
    cut_dirty: bool,
    cut_at: Option<Instant>,
    /// シートなど、平面図の代わりに出す図面(シェルが組む)
    pub custom_sheet: Option<Drawing>,
    /// 実行中のジョブ(DES など)
    jobs: Vec<daidalos_job::JobId>,
    /// 4D 再生の日(`con.play`)。未施工は隠し、施工中は色を付ける
    pub play: Option<i64>,
    /// 平面図の代わりに出している図面(`mep:system`・`elec:sld`・`elec:coord:0`・`elec:light`)。コマンドの結果の `view` で変わる
    pub sheet_kind: Option<String>,
    /// パストレーサ(`dd.render`)。進捗と画像を持つ
    pub render: daidalos_rd::Render,
    render_ver: u64,
    /// `mep.compare` の経路案(ラベル・`mep.route` の引数・追加される長さ m・区間数)
    pub route_options: Vec<(String, serde_json::Value, f64, usize)>,
    /// 土木の平面図で動かしている線形の IP(番号)と、ドラッグ中の位置(平面の座標)
    grip: Option<usize>,
    grip_to: Option<[f64; 2]>,
    /// スナップの入り切り(F3)と、直交(F8・Shift)・極角度(F10)の設定
    pub snap_on: bool,
    pub snap_opts: daidalos_arch::SnapOpts,
    /// 作図ツール中にオプションバーで決めた引数(次の配置の引数に足される)
    pub tool_opts: serde_json::Map<String, serde_json::Value>,
    /// 窓選択・交差選択の矩形(画面の座標。ドラッグ中だけ)
    pub marquee: Option<([f64; 2], [f64; 2])>,
    /// 「図面で指定」の結果。`Some(Some(文字列))` は取れた値、`Some(None)` は取消
    pub pick_result: Option<Option<String>>,
    /// 一時寸法の値を編集中(0 = 壁の始点側、1 = 終点側、入力中の文字列)
    pub dim_edit: Option<(usize, String)>,
    dim_providers: Vec<Box<dyn tempdim::TempDimProvider>>,
    /// 組み込み・テスト用の追加宣言(種類は "tools"・"snaps"・"temp_dims")。プラグインの宣言に足して使う
    pub extra_decls: Vec<(&'static str, toml::Table)>,
    /// Tab で切り替えているスナップ候補の番号(カーソルが動くと 0 に戻る)
    snap_cycle: usize,
    /// 移動・回転ギズモと選択の強調の状態
    pub gz: gizmo::Gizmo,
}

/// コンテキストタブのボタン(グループ・ID・名前)
pub type ToolAction = (&'static str, &'static str, &'static str);

/// 平面図の作図ツール。クリックで点を取り、コマンドに引数として渡す
#[derive(Clone, Debug, PartialEq)]
pub struct Tool {
    pub kind: ToolKind,
    /// 壁: 始点を取ったか
    pub from: Option<[f64; 2]>,
    /// カーソル下のスナップ(平面の座標)
    pub hover: Option<daidalos_arch::Snap>,
    /// `Pick` で取った点(折れ線・矩形)
    pub pts: Vec<[f64; 2]>,
    /// ダイナミック入力: 長さ・角度(度)の入力文字列と、入力中の欄(0 = 長さ、1 = 角度)
    pub input: [String; 2],
    pub field: usize,
    /// ドア・窓: ホバー中の壁の名前と、壁の始点から開口の中心までの距離
    pub opening: Option<(String, f64)>,
    /// 修正ツール: 拾った壁の名前とクリックした点
    pub picks: Vec<(String, [f64; 2])>,
}

impl Tool {
    fn new(kind: ToolKind) -> Tool {
        Tool {
            kind,
            from: None,
            hover: None,
            pts: Vec::new(),
            input: Default::default(),
            field: 0,
            opening: None,
            picks: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum ToolKind {
    /// `arch.wall`: 2 点クリック、連続入力、スナップ
    Wall,
    /// `fac.place`: カタログ ID
    Place(String),
    /// 引数ダイアログの「図面で指定」。モードは `point`・`point3d`・`polyline`・`rect`・`element`
    Pick(String),
    /// `arch.door` / `arch.opening`: 壁にホバーしてクリックで配置(種類は `Door`・`Window`・`Shutter`・`Void`)
    Opening(String),
    /// 修正ツール(`core.move`・`core.copy`・`core.rotate`・`core.mirror`・`core.array`・`arch.offset`・`arch.align`・`arch.trim`)
    Modify(String),
    /// `arch.grid`: 2 点クリックで通り芯(本数・間隔はオプションバーで一括作成)
    Grid,
    /// `plugin.toml` の `[[contributes.tools]]` で宣言したツール(コマンド ID)
    Points(String),
    /// `arch.level`: クリックするたびに階高ぶん上のレベルを作る(階高・層数はオプションバー)
    Level,
}

impl App {
    pub fn new(title: &str, doc: Document, dag: Dag, geom: Geom, size: (u32, u32)) -> App {
        let selection = Arc::new(Mutex::new(Vec::new()));
        let geom_handle = Arc::new(Mutex::new(geom.clone()));
        let mut host = Host::load(&[repo().join("domains"), repo().join("plugins")]);
        let struct_view = Arc::new(Mutex::new(daidalos_struct::View::default()));
        let qto = daidalos_qto::Qto::default();
        let render = daidalos_rd::Render::new(geom_handle.clone());
        host.set_loader(
            daidalos_command::Tier::Native,
            Arc::new(plugins::Builtin {
                selection: selection.clone(),
                geom: geom_handle.clone(),
                view: struct_view.clone(),
                qto: qto.clone(),
                render: render.clone(),
            }),
        );
        daidalos_py::register(&mut host);
        let scene = Scene::build(&doc);
        let doc_undo = doc.undo_len();
        let mut view = ViewState::default();
        view.camera.fit(&scene.bounds, size.0 as f64 / size.1 as f64);
        App {
            title: title.into(),
            doc: Arc::new(doc),
            dag,
            geom,
            geom_handle,
            host,
            workspace: "struct".into(),
            selection,
            view,
            scene,
            scene_dirty: false,
            vg_tinted: Vec::new(),
            layout: Layout::ThreeD,
            plan: None,
            sheet: None,
            elev: None,
            elev_sheet: None,
            struct_view,
            qto,
            opt_pending: None,
            palette: Default::default(),
            size,
            mouse: Mouse::default(),
            pending_pick: None,
            filter_status: None,
            plan_index: None,
            plan_meta: None,
            plan_job: None,
            plan_old: None,
            plan_gen: 0,
            plan_bounds: None,
            plan_clippable: false,
            plan_seen: None,
            status: "クリックで選択、Shift+クリックで追加、Esc で解除".into(),
            last_error: None,
            plan_level: 0.0,
            frame_ms: 0.0,
            overlay: true,
            diff: None,
            diff_plan: None,
            diff_sel: 0,
            view_index: 0,
            base_undo: doc_undo,
            project: None,
            saved_undo: doc_undo,
            want_dialog: None,
            tool: None,
            section_cut: None,
            live_view: None,
            cut_drag: false,
            cut_dirty: false,
            cut_at: None,
            custom_sheet: None,
            jobs: Vec::new(),
            play: None,
            sheet_kind: None,
            render,
            render_ver: 0,
            pick_result: None,
            dim_edit: None,
            dim_providers: vec![Box::new(tempdim::ArchDims)],
            extra_decls: Vec::new(),
            snap_cycle: 0,
            gz: gizmo::Gizmo::default(),
            marquee: None,
            tool_opts: Default::default(),
            snap_on: true,
            grip: None,
            grip_to: None,
            route_options: Vec::new(),
            snap_opts: Default::default(),
        }
        .with_jobs()
    }

    /// DES・骨組解析などのジョブの結果は確認なしでそのまま適用する(適用は 1 つの Undo)。最適化の提案だけは確認待ちに残す
    fn with_jobs(mut self) -> App {
        // 土木・点群・施工のコマンドは要素を作るのでジョブにできない(ChangeSet は要素の追加に未対応)。予算超過でジョブに回さない
        self.host.set_budget(std::time::Duration::from_secs(120));
        self
    }

    pub fn factory2(size: (u32, u32)) -> App {
        let (doc, dag, geom) = domains::factory2();
        App::new("factory2(第2工場)", doc, dag, geom, size)
    }

    /// 開いているモデルを差し替える(新規プロジェクト)
    pub fn replace(&mut self, title: &str, m: (Document, Dag, Geom)) {
        *dm(&mut self.doc, &mut self.plan_job) = m.0;
        (self.dag, self.geom) = (m.1, m.2);
        *self.geom_handle.lock().expect("lock") = self.geom.clone();
        self.title = title.into();
        self.plan_level = 0.0;
        self.base_undo = self.doc.undo_len();
        self.saved_undo = self.base_undo;
        self.project = None;
        self.scene = Scene::build(&self.doc);
        self.scene_dirty = false;
        let a = self.aspect3d();
        if !self.scene.is_empty() {
            self.view.camera.fit(&self.scene.bounds, a);
        }
        self.view.selection.clear();
        self.view.hidden.clear();
        self.view.isolated = None;
        self.tool = None;
        self.section_cut = None;
        self.live_view = None;
        self.view.ext.cut = None;
        self.invalidate_plan();
        self.sheet = None;
        self.play = None;
        self.sheet_kind = None;
        self.note_selection();
    }

    /// ダイアログを開いて実行してほしいコマンドがあれば取り出す(シェルが毎フレーム呼ぶ)
    pub fn take_dialog(&mut self) -> Option<String> {
        self.want_dialog.take()
    }

    /// 保存していない変更があるか
    pub fn unsaved(&self) -> bool {
        self.doc.undo_len() != self.saved_undo
    }

    /// 開いているプロジェクトのパス(新規なら None)
    pub fn project_path(&self) -> Option<&std::path::Path> {
        self.project.as_ref().map(|p| p.0.as_path())
    }

    /// `.dai` に保存する。`path` を渡すと名前を付けて保存、None なら今のファイルに上書き(差分だけ書く)
    pub fn save_project(&mut self, path: Option<&std::path::Path>) -> Result<String, String> {
        if let Some(p) = path {
            let store = daidalos_store::Store::create(p).map_err(|e| format!("{}: {e}", p.display()))?;
            self.project = Some((p.to_path_buf(), store));
        }
        let Some((p, store)) = &mut self.project else {
            return Err("保存先がありません。名前を付けて保存してください".into());
        };
        let st = store
            .save(dm(&mut self.doc, &mut self.plan_job))
            .map_err(|e| format!("{}: {e}", p.display()))?;
        self.saved_undo = self.doc.undo_len();
        self.title = p
            .file_stem()
            .map_or("無題".into(), |n| n.to_string_lossy().into_owned());
        Ok(format!(
            "保存しました({}、{} 行)→ {}",
            if st.full { "全体" } else { "差分" },
            st.rows,
            p.display()
        ))
    }

    /// `.dai` を開く(今のモデルは置き換える)
    pub fn open_project(&mut self, path: &std::path::Path) -> Result<String, String> {
        let m = domains::open(path)?;
        let store = daidalos_store::Store::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let title = path
            .file_stem()
            .map_or("無題".into(), |n| n.to_string_lossy().into_owned());
        self.replace(&title, m);
        self.project = Some((path.to_path_buf(), store));
        Ok(format!("開きました: {} 要素 ← {}", self.doc.len(), path.display()))
    }

    /// 新規プロジェクト: `arch`(通り芯だけ)、`factory`(設備を除いた factory2)
    /// 表示・非表示を切り替えられるカテゴリ。固定の 6 つに続けて、ドキュメントにあるカテゴリを並べる
    pub fn categories(&self) -> Vec<String> {
        // シーンが持つカテゴリ名を使う(毎フレーム呼ばれるので全要素は舐めない)
        let mut v: Vec<String> = CATEGORIES.iter().map(|c| c.to_string()).collect();
        let mut extra: Vec<String> = self
            .scene
            .categories
            .iter()
            .filter(|c| !c.is_empty() && !v.contains(c))
            .cloned()
            .collect();
        extra.sort();
        v.extend(extra);
        v
    }

    /// フロアの一覧(要素・名前・高さ m・要素数)。高さ順。要素を持つフロアだけ(`Scene` の添字から作る)
    pub fn floor_list(&self) -> Vec<(ElementId, String, f64, u32)> {
        use daidalos_core::components::{Elevation, Name};
        let mut v: Vec<_> = self
            .scene
            .levels
            .iter()
            .zip(&self.scene.level_counts)
            .filter_map(|(l, n)| {
                let id = (*l)?;
                let name = self.doc.get::<Name>(id).map_or_else(|| id.to_string(), |n| n.0.clone());
                Some((id, name, self.doc.get::<Elevation>(id).map_or(0.0, |e| e.0), *n))
            })
            .collect();
        v.sort_by(|a, b| a.2.total_cmp(&b.2).then(a.0.cmp(&b.0)));
        v
    }

    /// 系統の一覧(名前・要素数)。名前順
    pub fn system_list(&self) -> Vec<(String, u32)> {
        let mut v: Vec<_> = self
            .scene
            .systems
            .iter()
            .zip(&self.scene.system_counts)
            .skip(1)
            .map(|(s, n)| (s.clone(), *n))
            .collect();
        v.sort();
        v
    }

    /// カテゴリごとの要素数(名前の引きは `Scene::categories`)
    pub fn category_count(&self, name: &str) -> u32 {
        self.scene
            .categories
            .iter()
            .position(|c| c == name)
            .map_or(0, |i| self.scene.category_counts[i])
    }

    /// 表示フィルタの対象の一覧(フロア・系統・カテゴリの名前)。`kind` は floor / system / category
    pub fn filter_names(&self, kind: daidalos_view::FilterKind) -> Vec<String> {
        use daidalos_view::FilterKind as K;
        match kind {
            K::Floor => self.floor_list().into_iter().map(|f| f.1).collect(),
            K::System => self.system_list().into_iter().map(|s| s.0).collect(),
            K::Category => self.categories(),
        }
    }

    /// `core.view.filter`(パネルとキーからも同じ入口)。変えたら 2D の図面も作り直す
    pub fn view_filter(&mut self, args: &serde_json::Value) -> String {
        use daidalos_view::FilterKind as K;
        let get = |k: &str| args.get(k).and_then(|v| v.as_str()).unwrap_or("");
        let flag = |k: &str| args.get(k).and_then(|v| v.as_bool());
        let Some(kind) = K::parse(get("kind")) else {
            return "kind は floor / system / category のどれか".into();
        };
        let name = get("name");
        self.invalidate_plan();
        if flag("all") == Some(true) {
            self.view.show_all(kind);
            return "フィルタを解除".into();
        }
        let floors = self.floor_list();
        let level = floors.iter().find(|f| f.1 == name).map(|f| f.0);
        if kind == K::Floor && level.is_none() {
            return format!("フロア {name} がありません");
        }
        if flag("only") == Some(true) {
            match kind {
                K::Floor => self
                    .view
                    .only_floor(level.expect("確認済み"), floors.iter().map(|f| f.0)),
                K::System => self.view.only_system(name, self.filter_names(kind)),
                K::Category => self.view.only_category(name, self.filter_names(kind)),
            }
            return format!("{name} だけを表示");
        }
        let now = match kind {
            K::Floor => level.is_some_and(|l| !self.view.hidden_levels.contains(&l)),
            K::System => !self.view.hidden_systems.contains(name),
            K::Category => !self.view.hidden_categories.contains(name),
        };
        let visible = flag("visible").unwrap_or(!now);
        self.view.set_filter(kind, name, level, visible);
        format!("{name}: {}", if visible { "表示" } else { "非表示" })
    }

    pub fn new_project(&mut self, kind: &str) {
        let (title, m) = match kind {
            "arch" => ("新規(意匠)", domains::arch_blank()),
            "road" | "civil" => ("新規(土木)", domains::road_blank()),
            "factory" => ("新規(工場)", domains::factory_blank()),
            "mech" => ("新規(機械)", domains::mech_blank()),
            "empty" => ("新規(空)", domains::empty_blank()),
            "plant" => ("新規(プラント)", domains::plant_blank()),
            // 性能確認用の大規模工場(100 室・4 フロア。生成と形状の導出に数十秒かかる)
            "large" => ("大規模工場(100 万要素)", large_model(1_000_000, 100)),
            "large-100k" => ("大規模工場(10 万要素)", large_model(100_000, 25)),
            _ => ("新規(工場)", domains::factory_blank()),
        };
        self.replace(title, m);
        self.status = format!("{title} を開いた");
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
            // 断面を切っている間は、3D(左)と断面図(右)を横に並べる
            Layout::Split if self.cut_mode().is_some() => {
                let x = (w * 0.45).round();
                (
                    Some(Rect {
                        x: 0.0,
                        y: 0.0,
                        w: x,
                        h,
                    }),
                    Some(Rect { x, y: 0.0, w: w - x, h }),
                )
            }
            Layout::Split => (Some(r(0.0, (h * 0.6).round())), Some(r((h * 0.6).round(), h))),
            Layout::Frame => (None, Some(r((h * 0.6).round(), h))),
        }
    }

    /// 軸組図の範囲(`Layout::Frame` のときだけ)
    pub fn elev_rect(&self) -> Option<Rect> {
        (self.layout == Layout::Frame).then(|| Rect {
            x: 0.0,
            y: 0.0,
            w: self.size.0 as f32,
            h: (self.size.1 as f32 * 0.6).round(),
        })
    }

    fn aspect3d(&self) -> f64 {
        self.rects().0.map_or(1.6, |r| r.w as f64 / r.h as f64)
    }

    /// 3D の外接箱(断面の切り箱や UI の位置決めに使う)
    pub fn scene_bounds(&self) -> daidalos_geom::Aabb {
        self.scene.bounds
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
            self.invalidate_plan();
            self.sheet = None;
            self.elev_sheet = None;
        }
    }

    /// 今の修飾キー (Shift, Ctrl)
    pub fn modifiers(&self) -> (bool, bool) {
        (self.mouse.shift, self.mouse.ctrl)
    }

    /// 引数の `ref` 宣言に対する候補(ドキュメントから取る)。種類の名前(`Wall` など)は汎用で、それ以外は domain の関数
    pub fn candidates(&self, refs: &str) -> Vec<String> {
        let d = &self.doc;
        match refs {
            "view" => daidalos_view::views(d).into_iter().map(|v| v.1).collect(),
            "grid" => daidalos_core::components::names_of(d, Kind::Grid),
            "grid-ref" => daidalos_struct::grid_refs(d),
            "level" => daidalos_arch::levels(d).into_iter().map(|l| l.1).collect(),
            "civil.surface" => daidalos_civil::surfaces(d).into_iter().map(|s| s.1).collect(),
            "pc.cloud" => daidalos_pointcloud::cloud_names(d),
            "mech.feature" => daidalos_mech::feature_names(d, false),
            "mech.sketch" => daidalos_mech::feature_names(d, true),
            "cam.op" => daidalos_cam::job_of(d)
                .map(|j| j.1.ops.into_iter().map(|o| o.name).collect())
                .unwrap_or_default(),
            "cam.tool" => daidalos_cam::job_of(d)
                .map(|j| j.1.tools.into_iter().map(|t| t.no.to_string()).collect())
                .unwrap_or_default(),
            // 室・壁・スラブなどは Kind の名前。複数の種類は `Wall|Slab`
            k => k
                .split('|')
                .filter_map(kind_from_name)
                .flat_map(|k| daidalos_core::components::names_of(d, k))
                .collect(),
        }
    }

    /// 選択中の要素の名前
    pub fn selected_names(&self) -> Vec<String> {
        self.view
            .selection
            .iter()
            .filter_map(|i| self.doc.get::<Name>(*i).map(|n| n.0.clone()))
            .collect()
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
            Input::Modifiers { shift, ctrl, alt } => {
                self.mouse.shift = shift;
                self.mouse.ctrl = ctrl;
                self.mouse.alt = alt;
            }
            Input::Down(b, x, y) => {
                if b == Button::Left && self.gizmo_down([x, y]) {
                    self.mouse.down = Some((b, [x, y]));
                    self.mouse.last = [x, y];
                    self.mouse.dragged = true;
                    return;
                }
                if b == Button::Left && self.tool.is_none() {
                    self.grip = self.grip_hit([x, y]);
                }
                self.mouse.down = Some((b, [x, y]));
                self.mouse.last = [x, y];
                self.mouse.dragged = false;
            }
            Input::Move(x, y) => {
                if self.mouse.last != [x, y] {
                    self.snap_cycle = 0;
                }
                let (dx, dy) = (x - self.mouse.last[0], y - self.mouse.last[1]);
                self.mouse.last = [x, y];
                self.tool_hover([x, y]);
                if self.mouse.down.is_none() || self.gz.dragging() {
                    self.gizmo_move([x, y]);
                    if self.gz.dragging() {
                        return;
                    }
                }
                let Some((b, p0)) = self.mouse.down else { return };
                if !self.mouse.dragged && (x - p0[0]).hypot(y - p0[1]) < 3.0 {
                    return;
                }
                self.mouse.dragged = true;
                if self.grip.is_some() {
                    self.grip_to = self.world_at([x, y]);
                    return;
                }
                let (r3, r2) = self.rects();
                let in2d = r2.is_some_and(|r| r.contains(p0));
                // 左ドラッグ = 窓選択(右→左は交差選択)。Alt+左・中ドラッグ = 回転(平面図は移動)、Shift+中ドラッグ = 移動
                let (orbit, pan) = match b {
                    Button::Middle => (!self.mouse.shift, self.mouse.shift),
                    Button::Left if self.mouse.alt => (!self.mouse.shift, self.mouse.shift),
                    _ => (false, false),
                };
                if b == Button::Left
                    && !self.mouse.alt
                    && self.tool.is_none()
                    && (in2d || r3.is_some_and(|r| r.contains(p0)))
                {
                    self.marquee = Some((p0, [x, y]));
                } else if in2d {
                    if (orbit || pan)
                        && let Some(s) = &mut self.sheet
                    {
                        s.origin = [s.origin[0] + dx, s.origin[1] + dy];
                    }
                } else if let Some(r) = r3 {
                    if orbit {
                        self.view.camera.orbit(dx, dy);
                    } else if pan {
                        self.view.camera.pan(dx, dy, r.h as f64);
                    }
                }
            }
            Input::Up(b, x, y) => {
                if b == Button::Left && self.gz.dragging() {
                    self.mouse.down = None;
                    self.gizmo_up();
                    return;
                }
                let click = self.mouse.down.is_some_and(|(d, _)| d == b) && !self.mouse.dragged;
                self.mouse.down = None;
                if let Some(i) = self.grip.take() {
                    if let (Some(w), true) = (self.grip_to.take(), self.mouse.dragged) {
                        let q = |v: f64| (v * 100.0).round() / 100.0;
                        self.command_args(
                            "civil.align.edit",
                            serde_json::json!({"index": i, "x": q(w[0]), "y": q(w[1])}),
                        );
                    }
                    return;
                }
                if let Some((p0, _)) = self.marquee.take() {
                    self.select_marquee(p0, [x, y]);
                    return;
                }
                if click && b == Button::Left {
                    self.click([x, y]);
                } else if click && b == Button::Right && self.tool.is_some() {
                    self.key("Esc");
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

    /// 矩形で要素を選ぶ。左から右へのドラッグは窓選択(収まるもの)、右から左は交差選択(触れるもの)。Shift で追加
    fn select_marquee(&mut self, p0: [f64; 2], p1: [f64; 2]) {
        let crossing = p1[0] < p0[0];
        let (lo, hi) = (
            [p0[0].min(p1[0]), p0[1].min(p1[1])],
            [p0[0].max(p1[0]), p0[1].max(p1[1])],
        );
        let (r3, r2) = self.rects();
        let ids: Vec<ElementId> = if let (Some(r), Some(d), Some(x)) = (r2, self.plan_shown(), self.sheet)
            && r.contains(p0)
        {
            let (a, b) = (x.inverse(lo), x.inverse(hi));
            d.select_rect(
                [a[0].min(b[0]), a[1].min(b[1])],
                [a[0].max(b[0]), a[1].max(b[1])],
                crossing,
            )
        } else if let Some(r) = r3 {
            let cam = self.view.camera;
            self.scene
                .items
                .iter()
                .filter(|it| !self.view.hidden.contains(&it.id))
                .filter_map(|it| {
                    let (a, b) = (it.bounds.min, it.bounds.max);
                    let mut bb = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
                    for c in 0..8 {
                        let q = [
                            if c & 1 == 0 { a[0] } else { b[0] },
                            if c & 2 == 0 { a[1] } else { b[1] },
                            if c & 4 == 0 { a[2] } else { b[2] },
                        ];
                        let p = cam.project(q, r.w as f64, r.h as f64)?;
                        for k in 0..2 {
                            bb.0[k] = bb.0[k].min(p[k] + [r.x, r.y][k] as f64);
                            bb.1[k] = bb.1[k].max(p[k] + [r.x, r.y][k] as f64);
                        }
                    }
                    let hit = if crossing {
                        (0..2).all(|k| bb.0[k] <= hi[k] && bb.1[k] >= lo[k])
                    } else {
                        (0..2).all(|k| bb.0[k] >= lo[k] && bb.1[k] <= hi[k])
                    };
                    hit.then_some(it.id)
                })
                .collect()
        } else {
            return;
        };
        if self.mouse.shift || self.mouse.ctrl {
            for i in ids {
                if !self.view.selection.contains(&i) {
                    self.view.selection.push(i);
                }
            }
        } else {
            self.view.selection = ids;
        }
        self.note_selection();
        self.status = format!(
            "{} 要素を{}で選択",
            self.view.selection.len(),
            if crossing { "交差" } else { "窓" }
        );
    }

    fn click(&mut self, p: [f64; 2]) {
        if self
            .tool
            .as_ref()
            .is_some_and(|t| t.kind == ToolKind::Pick("element".into()))
        {
            let (_, r2) = self.rects();
            if let (Some(r), Some(d), Some(x)) = (r2, self.plan_shown(), self.sheet)
                && r.contains(p)
                && let Some(id) = d.pick(x.inverse(p), 3.0 / x.scale)
            {
                let name = self.doc.get::<Name>(id).map(|n| n.0.clone());
                self.finish_pick(name);
            }
            return;
        }
        if self.tool.is_some() {
            // 平面図では図面の座標、3D ビューでは作業平面(今のレベルの高さ)との交点
            let (r3, _) = self.rects();
            let in3d = r3.and_then(|r| {
                r.contains(p)
                    .then(|| {
                        self.view.camera.plane_point(
                            r.w as f64,
                            r.h as f64,
                            p[0] - r.x as f64,
                            p[1] - r.y as f64,
                            self.plan_level,
                        )
                    })
                    .flatten()
            });
            if let Some(w) = self
                .world_at(p)
                .or(in3d.filter(|_| match self.tool.as_ref().map(|t| &t.kind) {
                    Some(ToolKind::Pick(_)) => true,
                    Some(ToolKind::Points(id)) => id == "arch.sectionview",
                    _ => false,
                }))
            {
                self.tool_click(w);
            } else {
                self.status = "作図は平面図の上でクリックしてください(Esc で終了)".into();
            }
            return;
        }
        if self.click_dim(p) {
            return;
        }
        if self.gizmo_double_click(p) && self.select_connected() {
            return;
        }
        let (_, r2) = self.rects();
        if let (Some(r), Some(d), Some(x)) = (r2, self.plan_shown(), self.sheet)
            && r.contains(p)
        {
            // 2D: 3 ピクセルの許容で図面から拾う。選択は 3D と同じ ViewState
            let id = d.pick(x.inverse(p), 3.0 / x.scale);
            self.view.click(id, self.mouse.shift || self.mouse.ctrl);
            self.note_selection();
            return;
        }
        self.pending_pick = Some((p, self.mouse.shift || self.mouse.ctrl));
    }

    /// 1 行の操作(スクリプト・画面確認用)。`cmd <id> [JSON]`・`select <名前,...>`・`wclick <x> <y>`(平面の座標でクリック)・
    /// `whover <x> <y>`・`new <arch|factory>`・`key <キー>`
    pub fn run_line(&mut self, line: &str) -> Result<(), String> {
        let line = line.trim();
        let (c, rest) = line.split_once(' ').unwrap_or((line, ""));
        let rest = rest.trim();
        let xy = || -> Result<[f64; 2], String> {
            let v: Vec<f64> = rest.split_whitespace().filter_map(|s| s.parse().ok()).collect();
            v.try_into().map_err(|_| format!("座標が読めません: {line}"))
        };
        match c {
            "cmd" => {
                let (id, a) = rest.split_once(' ').unwrap_or((rest, ""));
                let args = if a.trim().is_empty() {
                    serde_json::Value::Null
                } else {
                    serde_json::from_str(a).map_err(|e| format!("{line}: {e}"))?
                };
                self.command_args(id, args);
                if let Some(e) = self.last_error.take() {
                    return Err(format!("{id}: {e}"));
                }
            }
            "select" => {
                let ids: Option<Vec<_>> = rest.split(',').map(|n| self.element(n.trim())).collect();
                self.view.selection = ids.ok_or(format!("要素が見つかりません: {rest}"))?;
                self.note_selection();
            }
            "wclick" | "whover" => {
                let w = xy()?;
                self.ensure_plan();
                let p = self.plan_px(w).ok_or("平面図が出ていません")?;
                self.event(Input::Move(p[0], p[1]));
                if c == "wclick" {
                    self.event(Input::Down(Button::Left, p[0], p[1]));
                    self.event(Input::Up(Button::Left, p[0], p[1]));
                }
            }
            // `wzoom <x> <y> <段>`: 平面の座標を中心にホイールで拡大(上に回すと正)
            "wzoom" => {
                let v: Vec<f64> = rest.split_whitespace().filter_map(|s| s.parse().ok()).collect();
                let [x, y, n] = v[..] else {
                    return Err(format!("wzoom x y 段 の形で書いてください: {line}"));
                };
                self.ensure_plan();
                let p = self.plan_px([x, y]).ok_or("平面図が出ていません")?;
                self.event(Input::Wheel(p[0], p[1], n));
            }
            "new" => self.new_project(rest),
            "key" => self.key(rest),
            // `gz mode move|rotate`・`gz space world|local`・`gz ctrl on|off`・`gz <3|2> <x|y|z|xy|yz|zx|free|rz> <dx> <dy> <dz|度> [hold]`・`gz up`
            "gz" => self.gizmo_script(rest)?,
            // `category <名前>`: そのカテゴリの表示・非表示を切り替える
            "category" => {
                self.view.toggle_category(rest);
                self.invalidate_plan();
                self.scene_dirty = true;
            }
            // `section x0 y0 z0 x1 y1 z1` で断面ボックスを置く。`section off` で外す
            "section" => {
                let v: Vec<f64> = rest.split_whitespace().filter_map(|s| s.parse().ok()).collect();
                self.view.section = match v[..] {
                    [a, b, c, d, e, f] => Some(daidalos_geom::Aabb {
                        min: [a, b, c],
                        max: [d, e, f],
                    }),
                    _ if rest == "off" => None,
                    _ => return Err(format!("section x0 y0 z0 x1 y1 z1 の形で書いてください: {line}")),
                };
                self.invalidate_plan();
            }
            // `cam <注視点 x y z> <方位 度> <仰角 度> <距離 m>`: 3D の視点を決める(画面確認・台本用)
            "cam" => {
                let v: Vec<f64> = rest.split_whitespace().filter_map(|s| s.parse().ok()).collect();
                let [x, y, z, yaw, pitch, dist] = v[..] else {
                    return Err(format!("cam は x y z 方位 仰角 距離 の 6 つです: {line}"));
                };
                let c = &mut self.view.camera;
                (c.target, c.yaw, c.pitch, c.distance) = ([x, y, z], yaw.to_radians(), pitch.to_radians(), dist);
            }
            _ => return Err(format!("不明な操作: {line}")),
        }
        Ok(())
    }

    /// 平面図の画面位置 → 平面の座標(平面図の上でなければ `None`)
    pub fn world_at(&self, p: [f64; 2]) -> Option<[f64; 2]> {
        let (_, r2) = self.rects();
        let (r, x) = (r2?, self.sheet?);
        (self.plan.is_some() && r.contains(p)).then(|| x.inverse(p))
    }

    /// 平面の座標 → 平面図の画面位置
    pub fn plan_px(&self, w: [f64; 2]) -> Option<[f64; 2]> {
        self.sheet.map(|x| x.px(w).map(|v| v as f64))
    }

    /// 作図ツールのスナップ。壁・通り芯に加え、`Line` を持つ梁・配管なども線として拾う
    fn snap_at(&self, w: [f64; 2], prev: Option<[f64; 2]>) -> daidalos_arch::Snap {
        if !self.snap_on {
            return daidalos_arch::Snap {
                point: w,
                kind: daidalos_arch::SnapKind::None,
            };
        }
        let mut lines: Vec<_> = daidalos_arch::walls(&self.doc)
            .iter()
            .map(|x| (x.1.start, x.1.end))
            .collect();
        lines.extend(daidalos_arch::grid_lines(&self.doc));
        lines.extend(
            self.doc
                .query::<&daidalos_testkit::Line>()
                .iter()
                .map(|l| ([l.start[0], l.start[1]], [l.end[0], l.end[1]]))
                .filter(|l| (l.0[0] - l.1[0]).hypot(l.0[1] - l.1[1]) > 1e-9),
        );
        lines.extend(decl::snap_lines(&self.doc, &self.decls("snaps")));
        let mut o = self.snap_opts;
        o.ortho |= self.mouse.shift;
        if self.snap_cycle > 0 {
            let c = daidalos_arch::snap_candidates(prev, &[], &lines, w, 0.3);
            if !c.is_empty() {
                return c[self.snap_cycle % c.len()];
            }
        }
        daidalos_arch::snap_with(prev, &[], &lines, w, 0.3, &o)
    }

    /// スナップの線(壁・通り芯・`Line`)と端点。整列の破線とプレビューに使う
    fn snap_ends(&self) -> Vec<[f64; 2]> {
        let mut v: Vec<_> = daidalos_arch::walls(&self.doc)
            .iter()
            .flat_map(|x| [x.1.start, x.1.end])
            .collect();
        v.extend(
            daidalos_arch::grid_lines(&self.doc)
                .into_iter()
                .flat_map(|l| [l.0, l.1]),
        );
        v
    }

    /// ダイナミック入力。始点を取った後の数字キーで長さ(Tab で角度)を入れ、Enter でその点を取る。処理したら真
    fn dynamic_input(&mut self, k: &str) -> bool {
        let Some(t) = &mut self.tool else { return false };
        let start = match t.kind {
            ToolKind::Wall | ToolKind::Grid | ToolKind::Modify(_) => t.from,
            ToolKind::Points(_) => t.pts.last().copied(),
            ToolKind::Pick(_) => t.pts.last().copied(),
            ToolKind::Place(_) | ToolKind::Opening(_) | ToolKind::Level => None,
        };
        let Some(from) = start else { return false };
        let f = t.field;
        match k {
            "Tab" => t.field = 1 - f,
            "Backspace" => {
                t.input[f].pop();
            }
            _ if k.len() == 1 && k.chars().all(|c| c.is_ascii_digit() || c == '.' || c == '-') => {
                t.input[f].push_str(k)
            }
            "Enter" | "Return" if !t.input[0].is_empty() => {
                let len: Option<f64> = t.input[0].parse().ok();
                let ang: Option<f64> = t.input[1].parse().ok();
                let toward = t.hover.map_or([from[0] + 1.0, from[1]], |h| h.point);
                let Some(len) = len else {
                    self.status = "長さは数値で入れてください".into();
                    return true;
                };
                let end = dynamic_end(from, len, ang, toward);
                t.input = Default::default();
                t.field = 0;
                self.tool_click(end);
            }
            _ => return false,
        }
        self.status = match &self.tool {
            Some(t) => format!("長さ {} m / 角度 {}°(Tab で切替、Enter で確定)", t.input[0], t.input[1]),
            None => String::new(),
        };
        true
    }

    /// 今の作図ツールが使うコマンド(オプションバーの引数の取り先)
    pub fn tool_command(&self) -> Option<&str> {
        match &self.tool.as_ref()?.kind {
            ToolKind::Wall => Some("arch.wall"),
            ToolKind::Place(_) => Some("fac.place"),
            ToolKind::Pick(_) => None,
            ToolKind::Opening(k) if k == "Door" => Some("arch.door"),
            ToolKind::Opening(_) => Some("arch.opening"),
            ToolKind::Points(id) => Some(id),
            ToolKind::Grid => Some("arch.grid"),
            ToolKind::Level => Some("arch.level"),
            ToolKind::Modify(id) => modify::TOOLS.iter().find(|t| t.0 == id).map(|t| t.0),
        }
    }

    /// 作図・修正ツール中に出るコンテキストタブ(`配置 | 壁` など)の名前と、そこに並べる操作(グループ・ID・名前)。
    /// ID が `tool.` で始まるものは `App::tool_action` が処理する
    pub fn tool_context(&self) -> Option<(String, Vec<ToolAction>)> {
        let t = self.tool.as_ref()?;
        let name = match &t.kind {
            ToolKind::Pick(_) => return None,
            ToolKind::Wall => "配置 | 壁".to_string(),
            ToolKind::Place(c) => format!("配置 | {c}"),
            ToolKind::Opening(k) => format!("配置 | {}", if k == "Door" { "ドア" } else { "窓" }),
            ToolKind::Modify(id) => format!("修正 | {}", modify::label(id)),
            ToolKind::Points(id) => format!("配置 | {}", self.command_title(id)),
            ToolKind::Grid => "配置 | 通り芯".to_string(),
            ToolKind::Level => "配置 | レベル".to_string(),
        };
        Some((
            name,
            vec![
                ("ツール", "tool.end", "ツールを終了(Esc)"),
                ("スナップ", "tool.snap", "スナップ入切(F3)"),
                ("スナップ", "tool.ortho", "直交(F8)"),
            ],
        ))
    }

    /// `tool.*` の操作(コンテキストタブのボタン)
    pub fn tool_action(&mut self, id: &str) {
        match id {
            "tool.end" => self.key("Esc"),
            "tool.snap" => self.key("F3"),
            "tool.ortho" => self.key("F8"),
            _ => {}
        }
    }

    /// 開口の既定の幅(オプションバーの値があればそれ)
    fn opening_width(&self, kind: &str) -> f64 {
        self.tool_opts
            .get("width")
            .and_then(|v| v.as_f64())
            .unwrap_or(match kind {
                "Door" => 0.9,
                "Shutter" => 4.0,
                "Void" => 1.0,
                _ => 1.8,
            })
    }

    /// 点 `w` に近い壁と、そこに置く開口の中心の位置(壁の始点から、1 cm 刻み)
    fn opening_hover(&self, w: [f64; 2], kind: &str) -> Option<(String, f64)> {
        let width = self.opening_width(kind);
        daidalos_arch::walls(&self.doc)
            .into_iter()
            .filter_map(|(id, d)| {
                let l = d.length();
                let (ux, uy) = ((d.end[0] - d.start[0]) / l, (d.end[1] - d.start[1]) / l);
                let s = (w[0] - d.start[0]) * ux + (w[1] - d.start[1]) * uy;
                let dist = ((w[0] - d.start[0]) * -uy + (w[1] - d.start[1]) * ux).abs();
                (l >= width && dist <= d.thickness / 2.0 + 0.3 && (-0.3..=l + 0.3).contains(&s)).then(|| {
                    let off = ((s.clamp(width / 2.0, l - width / 2.0)) * 100.0).round() / 100.0;
                    (dist, id, off)
                })
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .and_then(|(_, id, off)| Some((self.doc.get::<Name>(id)?.0.clone(), off)))
    }

    /// 他のドメインの一時寸法を登録する(`tempdim::TempDimProvider`)
    pub fn add_dim_provider(&mut self, p: Box<dyn tempdim::TempDimProvider>) {
        self.dim_providers.push(p);
    }

    /// 今の選択の一時寸法(ツール中は出さない)
    pub fn temp_dims(&self) -> Vec<tempdim::TempDim> {
        if self.tool.is_some() {
            return Vec::new();
        }
        self.dim_providers
            .iter()
            .flat_map(|p| p.dims(&self.doc, &self.view.selection))
            .chain(decl::decl_dims(
                &self.doc,
                &self.view.selection,
                &self.decls("temp_dims"),
            ))
            .collect()
    }

    /// 一時寸法(選択した要素、またはドア・窓ツールのホバー候補)の線・値の文字。平面図の座標
    fn temp_dim_items(&self) -> Vec<daidalos_view::Item> {
        let mut d = Drawing::default();
        let hover = self.tool.as_ref().and_then(|t| match (&t.kind, &t.opening) {
            (ToolKind::Opening(k), Some((h, off))) => {
                let w = *self.doc.get::<daidalos_arch::WallDef>(self.element(h)?)?;
                let width = self.opening_width(k);
                Some(
                    tempdim::ArchDims::opening_dims(&w, *off, width)
                        .into_iter()
                        .collect::<Vec<_>>(),
                )
            }
            _ => None,
        });
        let dims: Vec<_> = hover.unwrap_or_else(|| self.temp_dims().iter().map(|t| (t.a, t.b, t.value)).collect());
        let mm = SCALE / 1000.0;
        let col = [0.1, 0.45, 0.75, 1.0];
        for (i, (a, b, v)) in dims.into_iter().enumerate() {
            d.line(None, col, a, b, 0.25 * mm);
            for p in [a, b] {
                d.circle(None, col, p, 0.8 * mm, 0.25 * mm);
            }
            let txt = match &self.dim_edit {
                Some((side, t)) if *side == i => format!("{t}|"),
                _ => format!("{v:.2}"),
            };
            d.text(
                col,
                [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0],
                3.0 * mm,
                &txt,
                Anchor::Center,
            );
        }
        d.items
    }

    /// 一時寸法の値をクリックしたか(画面の位置)。当たったら編集を始める
    fn click_dim(&mut self, p: [f64; 2]) -> bool {
        for (i, t) in self.temp_dims().into_iter().enumerate() {
            let m = [(t.a[0] + t.b[0]) / 2.0, (t.a[1] + t.b[1]) / 2.0];
            if self
                .plan_px(m)
                .is_some_and(|q| (q[0] - p[0]).hypot(q[1] - p[1]) <= 16.0)
            {
                self.dim_edit = Some((i, String::new()));
                self.status = "一時寸法: 数値(m)を入力して Enter、Esc で取消".into();
                return true;
            }
        }
        false
    }

    /// 一時寸法の編集中のキー。処理したら真
    fn dim_key(&mut self, k: &str) -> bool {
        let Some((i, txt)) = self.dim_edit.as_mut() else {
            return false;
        };
        match k {
            "Esc" => self.dim_edit = None,
            "Backspace" => {
                txt.pop();
            }
            "Enter" | "Return" => {
                let (i, v) = (*i, txt.parse::<f64>());
                self.dim_edit = None;
                let (Ok(v), Some(d)) = (v, self.temp_dims().into_iter().nth(i)) else {
                    self.status = "数値で入れてください".into();
                    return true;
                };
                self.command_args(&d.command, d.apply(v));
            }
            _ if k.len() == 1 && k.chars().all(|c| c.is_ascii_digit() || c == '.') => txt.push_str(k),
            _ => return false,
        }
        true
    }

    /// 自動ルーティングの経路案を比べる。高さの範囲を変えて `mep.route` を試し(結果は Undo で戻す)、追加される長さを表にする。
    /// 確定は案のボタン(`mep.route` をその引数で実行)
    fn route_compare(&mut self, system: &str) {
        // 機器の高さを基準に、制限なし・基準の高さ付近・それより下・それより上の 4 案を試す
        let z0 = self
            .doc
            .query::<(&daidalos_mep::Terminal, &daidalos_testkit::System)>()
            .iter()
            .find(|(t, s)| s.0 == system && matches!(t.role.as_str(), "ahu" | "fan"))
            .map(|(t, _)| t.at[2]);
        let presets: Vec<(&str, serde_json::Value)> = match z0 {
            Some(z) => vec![
                ("制限なし", serde_json::json!({"system": system})),
                (
                    "機器の高さ付近",
                    serde_json::json!({"system": system, "z_min": z - 0.5, "z_max": z + 0.5}),
                ),
                (
                    "機器より下",
                    serde_json::json!({"system": system, "z_min": z - 4.0, "z_max": z + 0.5}),
                ),
                (
                    "機器より上",
                    serde_json::json!({"system": system, "z_min": z - 0.5, "z_max": z + 3.0}),
                ),
            ],
            None => vec![("制限なし", serde_json::json!({"system": system}))],
        };
        let len = |d: &Document| -> (f64, usize) {
            d.query::<(&Kind, &daidalos_testkit::System, &daidalos_testkit::Line)>()
                .iter()
                .filter(|(k, s, _)| matches!(**k, Kind::Duct | Kind::Pipe) && s.0 == system)
                .fold((0.0, 0), |(l, n), (_, _, ln)| {
                    let d: f64 = (0..3).map(|i| (ln.end[i] - ln.start[i]).powi(2)).sum::<f64>().sqrt();
                    (l + d, n + 1)
                })
        };
        let (l0, n0) = len(&self.doc);
        self.route_options.clear();
        let cx = self.context();
        for (label, args) in presets {
            let before = self.doc.undo_len();
            let r = self.host.execute(
                dm(&mut self.doc, &mut self.plan_job),
                &cx,
                "mep.route",
                args.clone(),
                Source::Ui,
            );
            if let Err(e) = r {
                self.status = format!("経路案 {label}: {e}");
                continue;
            }
            let (l1, n1) = len(&self.doc);
            while self.doc.undo_len() > before {
                dm(&mut self.doc, &mut self.plan_job).undo();
            }
            self.route_options.push((label.to_string(), args, l1 - l0, n1 - n0));
        }
        self.model_changed();
        if !self.route_options.is_empty() {
            self.status = format!("経路案 {} 件を比較した(確定は案のボタン)", self.route_options.len());
        }
    }

    /// ビューの管理(`view.save`・`view.apply`・`view.rename`・`view.duplicate`・`view.delete`)。
    /// `view.apply` の `template` が真なら、カメラは変えずに表示(スタイル・カテゴリ・断面)だけを別のビューへ写す
    fn view_command(&mut self, op: &str, args: &serde_json::Value) {
        let s = |k: &str| args.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
        let name = s("name");
        let views = daidalos_view::views(&self.doc);
        let found = views.iter().find(|v| v.1 == name).cloned();
        let kind = match (self.section_cut, self.cut_mode()) {
            (Some((a, b)), _) => ViewKind::Section { a, b },
            (None, Some(livecut::CutMode::Horizontal(z))) => ViewKind::Plan { elevation: z },
            _ if self.layout == Layout::Plan => ViewKind::Plan {
                elevation: self.plan_level,
            },
            _ => ViewKind::ThreeD,
        };
        // 空のモデルでは視点が NaN になり、保存(JSON)できない
        let finite = serde_json::to_value(self.view.to_def(kind, SCALE as u32))
            .and_then(serde_json::from_value::<daidalos_view::ViewDef>)
            .is_ok();
        self.status = match (op, found) {
            ("save" | "duplicate", _) if !finite => "ビューを保存できません(モデルが空で視点が定まっていません)".into(),
            ("save", _) => {
                let n = if name.is_empty() {
                    format!("ビュー {}", views.len() + 1)
                } else {
                    name
                };
                daidalos_view::save_view(
                    dm(&mut self.doc, &mut self.plan_job),
                    &n,
                    self.view.to_def(kind, SCALE as u32),
                );
                format!("ビュー {n} を保存")
            }
            ("apply", Some((_, n, d))) => {
                if args.get("template").and_then(|v| v.as_bool()).unwrap_or(false) {
                    self.view.style = d.style;
                    self.view.section = d.section;
                    self.view.hidden_categories = d.hidden_categories.iter().cloned().collect();
                } else {
                    self.view.apply_def(&d);
                }
                self.invalidate_plan();
                format!("ビュー {n} を適用")
            }
            ("rename", Some((id, ..))) => {
                let to = s("to");
                if to.is_empty() {
                    "新しい名前を入れてください".into()
                } else {
                    let mut tx = dm(&mut self.doc, &mut self.plan_job).begin("ビュー名の変更");
                    let _ = tx.set(id, Name(to.clone()));
                    tx.commit(daidalos_core::Op::new("view.rename", Source::Ui));
                    format!("ビューを {to} に改名")
                }
            }
            ("duplicate", Some((_, n, d))) => {
                let copy = format!("{n} (コピー)");
                daidalos_view::save_view(dm(&mut self.doc, &mut self.plan_job), &copy, d);
                format!("ビュー {copy} を作成")
            }
            ("delete", Some((id, n, _))) => {
                let mut tx = dm(&mut self.doc, &mut self.plan_job).begin("ビューを削除");
                let _ = tx.despawn(id);
                tx.commit(daidalos_core::Op::new("view.delete", Source::Ui));
                format!("ビュー {n} を削除")
            }
            (_, None) => format!("ビュー {name:?} がありません"),
            (o, _) => format!("不明なビュー操作: {o}"),
        };
    }

    /// 引数ダイアログの「図面で指定」を始める。結果は `pick_result` に出る
    pub fn start_pick(&mut self, mode: &str) {
        self.pick_result = None;
        self.tool = Some(Tool::new(ToolKind::Pick(mode.into())));
        // 図面の座標でクリックを受けるので、専用の図面(線形・縦断など)から通常の平面図に戻す
        if self.sheet_kind.take().is_some() {
            self.invalidate_plan();
            self.sheet = None;
        }
        // 3D の点は 3D ビューのまま作業平面上にクリックして取れる。それ以外は平面図に切り替える
        if self.layout == Layout::ThreeD && mode != "point3d" {
            self.set_layout(Layout::Plan);
        }
        self.status = match mode {
            "point3d" => "図面で指定: 点をクリック(3D では作業平面 = 今のレベルの高さ、Esc で取消)",
            "polyline" => "図面で指定: 点を順にクリック、Enter で確定、Esc で取消",
            "rect" => "図面で指定: 対角の 2 点をクリック(Esc で取消)",
            "element" => "図面で指定: 要素をクリック(Esc で取消)",
            _ => "図面で指定: 点をクリック(端点・交点・通り芯にスナップ、Esc で取消)",
        }
        .into();
    }

    fn finish_pick(&mut self, text: Option<String>) {
        self.tool = None;
        self.status = if text.is_some() {
            "図面で指定: 取得した".into()
        } else {
            "図面で指定: 取消".into()
        };
        self.pick_result = Some(text);
    }

    fn tool_hover(&mut self, p: [f64; 2]) {
        let Some(t) = &self.tool else { return };
        let (w, from, wall) = (
            self.world_at(p),
            t.pts.last().copied().or(t.from),
            matches!(
                t.kind,
                ToolKind::Wall | ToolKind::Grid | ToolKind::Pick(_) | ToolKind::Modify(_) | ToolKind::Points(_)
            ),
        );
        if let ToolKind::Opening(k) = &t.kind {
            let op = w.and_then(|w| self.opening_hover(w, k));
            let hv = op.as_ref().and_then(|(h, _)| {
                let d = self.doc.get::<daidalos_arch::WallDef>(self.element(h)?)?;
                Some(daidalos_arch::Snap {
                    point: d.at(op.as_ref()?.1),
                    kind: daidalos_arch::SnapKind::Line,
                })
            });
            if let Some(t) = &mut self.tool {
                t.opening = op;
                t.hover = hv;
            }
            return;
        }
        let hover = w.map(|w| {
            if wall {
                self.snap_at(w, from)
            } else {
                daidalos_arch::Snap {
                    point: w,
                    kind: daidalos_arch::SnapKind::None,
                }
            }
        });
        if let Some(t) = &mut self.tool {
            t.hover = hover;
        }
    }

    fn tool_click(&mut self, w: [f64; 2]) {
        let Some(t) = self.tool.clone() else { return };
        match t.kind {
            ToolKind::Wall => {
                let s = self.snap_at(w, t.from);
                match t.from {
                    None => {
                        self.tool.as_mut().expect("ある").from = Some(s.point);
                        self.status = format!("壁: 終点をクリック({} にスナップ)", s.kind.label());
                    }
                    Some(a) => {
                        // 連続入力: 終点が次の始点
                        let mut args = self.tool_opts.clone();
                        for (k, v) in [("x0", a[0]), ("y0", a[1]), ("x1", s.point[0]), ("y1", s.point[1])] {
                            args.insert(k.into(), serde_json::json!(v));
                        }
                        args.insert("snap".into(), serde_json::json!(false));
                        self.command_args("arch.wall", serde_json::Value::Object(args));
                        self.tool.as_mut().expect("ある").from = Some(s.point);
                    }
                }
            }
            ToolKind::Opening(k) => {
                let Some((host, off)) = self.opening_hover(w, &k) else {
                    self.status = "開口は壁の上でクリックしてください".into();
                    return;
                };
                let mut args = self.tool_opts.clone();
                args.insert("host".into(), serde_json::json!(host));
                args.insert("offset".into(), serde_json::json!(off));
                args.insert("kind".into(), serde_json::json!(k));
                let cmd = if k == "Door" { "arch.door" } else { "arch.opening" };
                self.command_args(cmd, serde_json::Value::Object(args));
                // 置いたものを選ぶ(一時寸法が出る)。ツールは連続して使える
                let last = self
                    .doc
                    .query::<(&ElementId, &daidalos_arch::OpeningDef)>()
                    .iter()
                    .map(|x| *x.0)
                    .max();
                if let (Some(id), None) = (last, &self.last_error) {
                    self.view.selection = vec![id];
                    self.note_selection();
                }
            }
            ToolKind::Modify(id) => self.modify_click(&id, w),
            ToolKind::Points(id) => {
                // 断面線: 「壁・通り芯の面で切る」なら、クリックした壁・通り芯の面をそのまま切断線にする
                if id == "arch.sectionview"
                    && self.tool_opts.get("onface").and_then(|v| v.as_bool()) == Some(true)
                    && let Some((a, b, flip)) = self.face_line_at(w, 0.4)
                {
                    let mut args = self.tool_opts.clone();
                    for (k, v) in [("x0", a[0]), ("y0", a[1]), ("x1", b[0]), ("y1", b[1])] {
                        args.insert(k.into(), serde_json::json!(v));
                    }
                    args.insert("flip".into(), serde_json::json!(flip));
                    self.command_args(&id, serde_json::Value::Object(args));
                    return;
                }
                let s = self.snap_at(w, t.pts.last().copied());
                self.points_click(&id, s.point);
            }
            ToolKind::Level => {
                // 名前と高さを渡す(省略するとコマンドの呼び出しがまたツールを始めてしまう)。2 層目以降はコマンドが積む
                let ls = daidalos_arch::levels(&self.doc);
                let h = self.tool_opts.get("height").and_then(|v| v.as_f64()).unwrap_or(3.0);
                let mut args = self.tool_opts.clone();
                args.insert("name".into(), serde_json::json!(format!("{}FL", ls.len() + 1)));
                args.insert("z".into(), serde_json::json!(ls.last().map_or(0.0, |l| l.2) + h));
                self.command_args("arch.level", serde_json::Value::Object(args));
            }
            ToolKind::Grid => {
                let s = self.snap_at(w, t.from);
                match t.from {
                    None => {
                        self.tool.as_mut().expect("ある").from = Some(s.point);
                        self.status = "通り芯: 終点をクリック(本数・間隔はオプションバー)".into();
                    }
                    Some(a) => {
                        let mut args = self.tool_opts.clone();
                        for (k, v) in [("x0", a[0]), ("y0", a[1]), ("x1", s.point[0]), ("y1", s.point[1])] {
                            args.insert(k.into(), serde_json::json!(v));
                        }
                        self.command_args("arch.grid", serde_json::Value::Object(args));
                        self.tool.as_mut().expect("ある").from = None;
                    }
                }
            }
            ToolKind::Place(c) => {
                let mut args = self.tool_opts.clone();
                for (k, v) in [("x", w[0]), ("y", w[1])] {
                    args.insert(k.into(), serde_json::json!(v));
                }
                args.insert("catalog".into(), serde_json::json!(c));
                self.command_args("fac.place", serde_json::Value::Object(args));
            }
            ToolKind::Pick(mode) => {
                let s = self.snap_at(w, t.pts.last().copied());
                let q = |v: f64| (v * 1000.0).round() / 1000.0;
                let p = [q(s.point[0]), q(s.point[1])];
                let tool = self.tool.as_mut().expect("ある");
                tool.pts.push(p);
                let pts = tool.pts.clone();
                match mode.as_str() {
                    "polyline" => {
                        self.status = format!("図面で指定: {} 点目(Enter で確定)", pts.len());
                    }
                    "rect" if pts.len() == 2 => {
                        self.finish_pick(Some(format!("{},{},{},{}", pts[0][0], pts[0][1], pts[1][0], pts[1][1])));
                    }
                    "rect" => self.status = "図面で指定: 対角の点をクリック".into(),
                    "station" => match daidalos_civil::station_at(&self.doc, p) {
                        Some((st, _)) => self.finish_pick(Some(format!("{st:.1}"))),
                        None => {
                            self.tool.as_mut().expect("ある").pts.clear();
                            self.status = "線形がありません(先に civil.align)".into();
                        }
                    },
                    "point3d" => {
                        let z = self.plan_level;
                        self.finish_pick(Some(format!("{},{},{z}", p[0], p[1])));
                    }
                    _ => self.finish_pick(Some(format!("{},{}", p[0], p[1]))),
                }
            }
        }
    }

    /// 土木の平面図で、画面の位置 `p` にある線形の IP(グリップ)の番号
    fn grip_hit(&self, p: [f64; 2]) -> Option<usize> {
        if self.workspace != "civil" || self.plan.is_none() {
            return None;
        }
        let (_, a) = daidalos_civil::alignment(&self.doc)?;
        a.ips.iter().position(|ip| {
            self.plan_px([ip.x, ip.y])
                .is_some_and(|q| (q[0] - p[0]).hypot(q[1] - p[1]) <= 8.0)
        })
    }

    /// 土木の平面図の IP のグリップ(四角)。ドラッグ中は動かす先も出す
    fn grip_items(&self) -> Vec<daidalos_view::Item> {
        let mut d = Drawing::default();
        if self.workspace != "civil" || self.plan.is_none() || self.sheet_kind.is_some() {
            return d.items;
        }
        let (Some((_, a)), Some(x)) = (daidalos_civil::alignment(&self.doc), self.sheet) else {
            return d.items;
        };
        let r = 5.0 / x.scale;
        let col = [0.9, 0.35, 0.05, 1.0];
        for (i, ip) in a.ips.iter().enumerate() {
            let c = if self.grip == Some(i) {
                self.grip_to.unwrap_or([ip.x, ip.y])
            } else {
                [ip.x, ip.y]
            };
            d.line(None, col, [c[0] - r, c[1] - r], [c[0] + r, c[1] - r], r * 0.3);
            d.line(None, col, [c[0] + r, c[1] - r], [c[0] + r, c[1] + r], r * 0.3);
            d.line(None, col, [c[0] + r, c[1] + r], [c[0] - r, c[1] + r], r * 0.3);
            d.line(None, col, [c[0] - r, c[1] + r], [c[0] - r, c[1] - r], r * 0.3);
        }
        d.items
    }

    /// 作図ツールのプレビュー(ゴム紐の線とスナップ記号)。平面図の座標
    fn tool_preview(&self) -> Option<Vec<daidalos_view::Item>> {
        let t = self.tool.as_ref()?;
        let mm = SCALE / 1000.0;
        let mut d = Drawing::default();
        let col = [0.85, 0.28, 0.06, 1.0];
        if let Some(h) = t.hover {
            let r = 2.2 * mm;
            snap_marker(&mut d, col, h.point, h.kind, r, 0.4 * mm);
            // 整列の破線: x または y がそろう端点から
            for q in self.snap_ends() {
                for k in 0..2 {
                    if (q[k] - h.point[k]).abs() < 1e-6 && (q[1 - k] - h.point[1 - k]).abs() > 1e-6 {
                        dashed(&mut d, [0.3, 0.6, 0.3, 1.0], q, h.point, 0.25 * mm, 3.0 * mm);
                    }
                }
            }
            if h.kind != daidalos_arch::SnapKind::None {
                d.text(
                    col,
                    [h.point[0] + r * 1.4, h.point[1] + r * 1.4],
                    2.8 * mm,
                    h.kind.label(),
                    Anchor::Left,
                );
            }
            if let Some(&a) = t.pts.last() {
                d.line(None, col, a, h.point, 0.5 * mm);
            }
            if let (ToolKind::Wall | ToolKind::Grid | ToolKind::Modify(_), Some(a)) = (&t.kind, t.from) {
                d.line(None, col, a, h.point, 0.5 * mm);
                d.text(
                    col,
                    [h.point[0] + r * 1.4, h.point[1] - r * 2.4],
                    2.8 * mm,
                    &if t.input[0].is_empty() {
                        format!("{:.2} m", (h.point[0] - a[0]).hypot(h.point[1] - a[1]))
                    } else {
                        format!("長さ {}|  角度 {}", t.input[0], t.input[1])
                    },
                    Anchor::Left,
                );
            }
        }
        if let Some(a) = t.from {
            d.circle(None, col, a, 1.6 * mm, 0.4 * mm);
        }
        for w in t.pts.windows(2) {
            d.line(None, col, w[0], w[1], 0.5 * mm);
        }
        for &a in &t.pts {
            d.circle(None, col, a, 1.6 * mm, 0.4 * mm);
        }
        Some(d.items)
    }

    /// 実行中のジョブがあるか(画面を定期的に描き直す目印)
    pub fn busy(&self) -> bool {
        !self.jobs.is_empty() || self.render.running() || self.plan_job.is_some()
    }

    /// 終わったジョブの結果を受け取る。ChangeSet は自動で適用される(1 つの Undo)。描画のたびに呼ばれる
    pub fn pump_jobs(&mut self) {
        // パストレースの画像が更新されたら、パースの図面を作り直す
        let ver = self.render.progress().version;
        if ver != self.render_ver {
            self.render_ver = ver;
            if self.workspace == "render" {
                self.invalidate_plan();
                self.sheet = None;
            }
        }
        if self.jobs.is_empty() {
            return;
        }
        let before = self.doc.oplog().len();
        let jobs = self.host.jobs();
        match jobs.poll(dm(&mut self.doc, &mut self.plan_job)) {
            Ok(_) => {}
            Err(e) => self.status = format!("ジョブの結果を適用できません: {e}"),
        }
        let ready: Vec<_> = jobs
            .pending()
            .map(|p| (p.job, p.plugin.clone(), p.changes.clone()))
            .collect();
        for (id, plugin, cs) in ready {
            if plugin == OPT_PLUGIN {
                self.opt_pending = Some(cs);
            } else if let Err(e) = jobs.confirm(dm(&mut self.doc, &mut self.plan_job), id, |_, _| true) {
                self.status = format!("ジョブの結果を適用できません: {e}");
            }
        }
        let jobs = self.host.jobs();
        let mut failed = None;
        self.jobs.retain(|j| match jobs.info(*j).map(|i| i.status) {
            Some(daidalos_job::Status::Running) => true,
            Some(daidalos_job::Status::Failed(m)) => {
                failed = Some(m);
                false
            }
            _ => false,
        });
        if self.doc.oplog().len() != before {
            self.model_changed();
            if let Some(r) = self.doc.oplog().last() {
                self.status = r.label.clone();
            }
        } else if let Some(m) = failed {
            self.status = format!("ジョブが失敗: {m}");
        } else if let Some(cs) = &self.opt_pending {
            let n = cs.entries.iter().filter(|e| e.component == "Opt").count();
            self.status = format!("梁断面最適化の提案: {n} 本(「最適化結果を適用」で適用、Undo で戻せる)");
        }
    }

    /// 最適化の提案を適用する(1 つの Undo)
    fn apply_opt(&mut self) {
        let Some(cs) = self.opt_pending.take() else {
            self.status = "適用する最適化結果がありません(先に梁断面最適化を実行)".into();
            return;
        };
        let n = cs.entries.iter().filter(|e| e.component == "Opt").count();
        let r = dm(&mut self.doc, &mut self.plan_job).apply(
            &cs,
            daidalos_core::Op::new("acme.beam-opt.apply", Source::Ui),
            |_, _| true,
        );
        match r {
            Ok(()) => {
                // 確認待ちのジョブを片付ける
                let ids: Vec<_> = self
                    .host
                    .jobs()
                    .pending()
                    .filter(|p| p.plugin == OPT_PLUGIN)
                    .map(|p| p.job)
                    .collect();
                for j in ids {
                    self.host.jobs().discard(j);
                }
                self.model_changed();
                self.status = format!("最適化結果を適用: {n} 本の断面を変更(1 つの Undo)");
            }
            Err(e) => {
                self.opt_pending = Some(cs);
                self.status = format!("最適化結果を適用できません: {e}");
            }
        }
    }

    fn note_selection(&mut self) {
        *self.selection.lock().expect("lock") = self.view.selection.clone();
    }

    fn key(&mut self, k: &str) {
        let shifted = |n: usize| format!("Shift {n}");
        if self.dim_key(k) || self.gizmo_key(k) {
            return;
        }
        if k == "Esc"
            && let Some(t) = self.tool.take()
        {
            if matches!(t.kind, ToolKind::Pick(_)) {
                self.pick_result = Some(None);
            }
            self.status = "作図を終了".into();
            return;
        }
        // ドア配置中の Space: 開く向き(内外)を反転。Shift+Space: 開き勝手(左右)
        if matches!(k, "Space" | "Shift Space")
            && let Some(Tool {
                kind: ToolKind::Opening(kk),
                ..
            }) = &self.tool
            && kk == "Door"
        {
            let (key, a, b) = if k == "Space" {
                ("flip", serde_json::json!(false), serde_json::json!(true))
            } else {
                ("swing", serde_json::json!("左"), serde_json::json!("右"))
            };
            let cur = self.tool_opts.get(key).cloned().unwrap_or(a.clone());
            self.tool_opts.insert(key.into(), if cur == a { b } else { a });
            self.status = "ドアの向きを反転(Space: 内外、Shift+Space: 左右)".into();
            return;
        }
        if k == "Tab"
            && self
                .tool
                .as_ref()
                .is_some_and(|t| t.input.iter().all(|i| i.is_empty()) && !matches!(t.kind, ToolKind::Opening(_)))
        {
            self.snap_cycle += 1;
            self.tool_hover(self.mouse.last);
            self.status = "スナップ候補を切り替え(Tab)".into();
            return;
        }
        if self.dynamic_input(k) {
            return;
        }
        // Ctrl + 数字 = フロア、Ctrl Shift + 数字 = 系統の表示切替(0 で解除)。番号はパネルの並び順
        if let Some((kind, n)) = filter_key(k) {
            let label = if kind == daidalos_view::FilterKind::Floor {
                "floor"
            } else {
                "system"
            };
            let args = match (n, self.filter_names(kind).get(n.wrapping_sub(1))) {
                (0, _) => serde_json::json!({"kind": label, "all": true}),
                (_, Some(name)) => serde_json::json!({"kind": label, "name": name}),
                _ => return,
            };
            self.command_args("core.view.filter", args);
            return;
        }
        if matches!(k, "Enter" | "Return")
            && let Some(Tool {
                kind: ToolKind::Pick(m),
                pts,
                ..
            }) = &self.tool
            && m == "polyline"
        {
            let text = (pts.len() >= 2).then(|| {
                pts.iter()
                    .map(|p| format!("{},{}", p[0], p[1]))
                    .collect::<Vec<_>>()
                    .join(" ")
            });
            if text.is_some() {
                self.finish_pick(text);
            } else {
                self.status = "図面で指定: 2 点以上クリックしてください".into();
            }
            return;
        }
        match k {
            "F3" => {
                self.snap_on = !self.snap_on;
                self.status = format!("スナップ: {}", if self.snap_on { "オン" } else { "オフ" });
            }
            "F8" => {
                self.snap_opts.ortho = !self.snap_opts.ortho;
                self.status = format!("直交モード: {}", if self.snap_opts.ortho { "オン" } else { "オフ" });
            }
            "F10" => {
                self.snap_opts.polar_deg = if self.snap_opts.polar_deg.is_some() {
                    None
                } else {
                    Some(45.0)
                };
                self.status = format!(
                    "極角度トラッキング: {}",
                    if self.snap_opts.polar_deg.is_some() {
                        "オン(45°)"
                    } else {
                        "オフ"
                    }
                );
            }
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
                    Layout::Frame => Layout::ThreeD,
                };
                self.sheet = None;
                self.status = match self.layout {
                    Layout::ThreeD => "3D",
                    Layout::Plan => "平面図 1FL(1 : 200)",
                    Layout::Split => "分割表示: 上 3D / 下 平面図",
                    Layout::Frame => "軸組図 + 伏図",
                }
                .into();
            }
            "H" => {
                let n = self.view.selection.len();
                self.view.hide_selection();
                self.note_selection();
                self.invalidate_plan();
                self.status = format!("{n} 要素を一時非表示");
            }
            "U" => {
                self.view.hidden.clear();
                self.view.isolated = None;
                self.invalidate_plan();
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
                    dm(&mut self.doc, &mut self.plan_job),
                    &format!("ビュー {n}"),
                    self.view.to_def(kind, SCALE as u32),
                );
                self.status = format!("ビュー {n} を保存(Shift+V で切り替え)");
            }
            "Shift V" => {
                let vs = daidalos_view::views(&self.doc);
                if let Some((_, name, d)) = vs.get(self.view_index % vs.len().max(1)) {
                    self.view.apply_def(d);
                    self.invalidate_plan();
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
                    self.invalidate_plan();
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
            "opt.has_result".into(),
            daidalos_command::Value::Bool(self.opt_pending.is_some()),
        );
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
        if matches!(id, "core.save" | "core.saveas" | "core.open") {
            let path = args
                .get("path")
                .and_then(|p| p.as_str())
                .filter(|p| !p.is_empty())
                .map(std::path::PathBuf::from);
            if id == "core.save" && path.is_none() && self.project.is_none() {
                self.want_dialog = Some("core.saveas".into());
                return;
            }
            let r = match (id, path) {
                ("core.save", p) => self.save_project(p.as_deref()),
                ("core.saveas", Some(p)) => self.save_project(Some(&p)),
                ("core.open", Some(p)) => self.open_project(&p),
                _ => Err("ファイルのパスが要ります".into()),
            };
            self.status = r.unwrap_or_else(|e| format!("{id} に失敗: {e}"));
            return;
        }
        if id == "mep.compare" {
            self.route_compare(args.get("system").and_then(|v| v.as_str()).unwrap_or("SA-1"));
            return;
        }
        if let Some(op) = id.strip_prefix("view.") {
            self.view_command(op, &args);
            return;
        }
        if id == "core.sample" {
            let name = args.get("id").and_then(|k| k.as_str()).unwrap_or("");
            match self.open_sample(&repo(), name) {
                Ok(m) => self.status = m,
                Err(e) => {
                    self.status = e.clone();
                    self.last_error = Some(e);
                }
            }
            return;
        }
        if id == "core.cut" {
            self.cut_command(&args);
            return;
        }
        if id == "core.new" {
            let kind = args.get("kind").and_then(|k| k.as_str()).unwrap_or("empty");
            self.new_project(kind_id(kind));
            return;
        }
        // 座標のない arch.wall / fac.place は、平面図でクリックして作図するツールを始める
        let has = |k: &str| args.get(k).is_some();
        if self.declared_tool_start(id, &args) {
            if id == "arch.sectionview" {
                // 引いている間は平面図を出す(切断中の断面図の座標ではクリックを受けられない)。3D も並べて、どちらでもクリックできる
                self.section_cut = None;
                self.view.section = None;
                self.invalidate_plan();
                self.set_layout(Layout::Split);
            } else if self.layout == Layout::ThreeD {
                self.set_layout(Layout::Plan);
            }
            return;
        }
        if self.modify_start(id, &args) {
            if self.layout == Layout::ThreeD {
                self.set_layout(Layout::Plan);
            }
            return;
        }
        let tool = match id {
            "arch.wall" if !has("x1") => Some(ToolKind::Wall),
            "arch.grid" if !has("x1") => Some(ToolKind::Grid),
            "arch.level" if !has("z") && !has("name") => Some(ToolKind::Level),
            "arch.door" | "arch.opening" if !has("host") && !has("offset") => {
                let d = if id == "arch.door" { "Door" } else { "Window" };
                Some(ToolKind::Opening(
                    args.get("kind").and_then(|k| k.as_str()).unwrap_or(d).into(),
                ))
            }
            "fac.place" if !has("x") => args
                .get("catalog")
                .and_then(|c| c.as_str())
                .map(|c| ToolKind::Place(c.into())),
            _ => None,
        };
        if let Some(kind) = tool {
            self.tool = Some(Tool::new(kind.clone()));
            self.status = match kind {
                ToolKind::Pick(_) => unreachable!("Pick は start_pick から始める"),
                ToolKind::Wall => "壁: 始点をクリック(端点・交点・通り芯にスナップ、Esc・右クリックで終了)".into(),
                ToolKind::Modify(_) | ToolKind::Points(_) => unreachable!("専用の関数で始める"),
                ToolKind::Grid => "通り芯: 始点をクリック(Esc・右クリックで終了)".into(),
                ToolKind::Level => {
                    "レベル: クリックで 1 つ上のレベルを作る(階高・層数はオプションバー、Esc で終了)".into()
                }
                ToolKind::Opening(k) => format!("{k}: 壁にカーソルを合わせてクリックで配置(Esc・右クリックで終了)"),
                ToolKind::Place(c) => format!("設備 {c}: 平面図をクリックして配置(Esc で終了)"),
            };
            if self.layout == Layout::ThreeD {
                self.set_layout(Layout::Plan);
            }
            return;
        }
        if id == "acme.beam-opt.apply" {
            self.apply_opt();
            return;
        }
        self.note_selection();
        self.last_error = None;
        // 壁を動かす・回す修正ツールの後は、接続壁とロックした寸法を追従させる(動かす前の壁を覚えておく)
        let follow = matches!(id, "core.move" | "core.rotate" | "core.mirror").then(|| {
            self.view
                .selection
                .iter()
                .filter_map(|i| {
                    Some(serde_json::json!([
                        i.0,
                        self.doc.get::<daidalos_arch::WallDef>(*i)?.start,
                        self.doc.get::<daidalos_arch::WallDef>(*i)?.end
                    ]))
                })
                .collect::<Vec<_>>()
        });
        let cx = self.context();
        let args_n = args.clone();
        let r = self
            .host
            .execute(dm(&mut self.doc, &mut self.plan_job), &cx, id, args, Source::Ui);
        if matches!(r, Ok(Dispatch::Done(_))) && follow.as_ref().is_some_and(|f| !f.is_empty()) {
            // ponytail: 追従は別 Tx(Undo は 2 段)。移動と同じ Tx にするなら core.move 側にフックを足す
            let cx = self.context();
            let r2 = self.host.execute(
                dm(&mut self.doc, &mut self.plan_job),
                &cx,
                "arch.solve",
                serde_json::json!({ "before": follow }),
                Source::Ui,
            );
            let _ = r2;
        }
        match r {
            Ok(Dispatch::Done(v)) => {
                match id {
                    "arch.plan" => {
                        self.cut_off();
                        self.sheet = None;
                        let lv = args_n.get("level").and_then(|l| l.as_str());
                        self.plan_level = daidalos_arch::levels(&self.doc)
                            .into_iter()
                            .find(|l| Some(l.1.as_str()) == lv)
                            .map_or(self.plan_level, |l| l.2);
                    }
                    // 流体・環境・パースは専用の図面が主ビュー(切り替えはせず、種類だけ変える)
                    _ if v.get("view").and_then(|x| x.as_str()).is_some_and(|k| {
                        k.starts_with("cfd:")
                            || k.starts_with("env:")
                            || k.starts_with("rd:")
                            || k.starts_with("plant:")
                    }) =>
                    {
                        let kind = v["view"].as_str().map(String::from);
                        // 同じ図のまま作図(敷地入力など)を続けるときは、表示位置を動かさない
                        // (環境の既定の図は ADS の平面図なので、最初の `env:ads` では動かさない)
                        let same = self.sheet_kind == kind
                            || (self.sheet_kind.is_none()
                                && self.workspace == "env"
                                && kind.as_deref() == Some("env:ads"));
                        if !same {
                            self.sheet = None;
                        }
                        self.sheet_kind = kind;
                        self.invalidate_plan();
                    }
                    _ if v.get("view").and_then(|x| x.as_str()).is_some() => {
                        let k = v["view"].as_str().expect("確認済み");
                        // 同じ系統図をもう一度呼ぶと平面図に戻す
                        self.sheet_kind =
                            (self.sheet_kind.as_deref() != Some(k) || k.starts_with("elec")).then(|| k.to_string());
                        // 図面は平面図の枠に出すので、3D のままなら切り替える
                        if k.starts_with("civil:") && self.layout == Layout::ThreeD {
                            self.layout = Layout::Plan;
                        }
                        self.invalidate_plan();
                        self.sheet = None;
                        // 機械設計の図面は 3D の代わりに全面で出す
                        if k.starts_with("mech:") {
                            self.set_layout(if self.sheet_kind.is_some() {
                                Layout::Plan
                            } else {
                                Layout::ThreeD
                            });
                        }
                    }
                    "con.play" => {
                        self.play = v.get("day").and_then(|d| d.as_i64());
                        self.apply_play();
                    }
                    "arch.sectionview" => self.cut_from_command(&args_n),
                    _ => {}
                }
                match id {
                    // 配筋の表示・非表示と、範囲指定の断面クリップ(どちらもモデルは変えない)
                    "rc.rebar_view" => {
                        let show = args_n.get("show").and_then(|v| v.as_bool()).unwrap_or(true);
                        let ids: Vec<_> = self
                            .doc
                            .query::<(&daidalos_core::ElementId, &Kind)>()
                            .iter()
                            .filter(|(_, k)| **k == Kind::Rebar)
                            .map(|(i, _)| *i)
                            .collect();
                        for i in &ids {
                            if show {
                                self.view.hidden.remove(i);
                            } else {
                                self.view.hidden.insert(*i);
                            }
                        }
                        self.invalidate_plan();
                    }
                    "rc.clip" => {
                        let n = |k: &str| args_n.get(k).and_then(|v| v.as_f64());
                        self.view.section = match (n("x0"), n("y0"), n("z0"), n("x1"), n("y1"), n("z1")) {
                            (Some(x0), Some(y0), Some(z0), Some(x1), Some(y1), Some(z1)) => Some(daidalos_geom::Aabb {
                                min: [x0.min(x1), y0.min(y1), z0.min(z1)],
                                max: [x0.max(x1), y0.max(y1), z0.max(z1)],
                            }),
                            _ => None,
                        };
                        self.invalidate_plan();
                    }
                    "core.select.none" => self.view.click(None, false),
                    "core.select.same" => {
                        let kinds: Vec<_> = self
                            .view
                            .selection
                            .iter()
                            .filter_map(|i| self.doc.get::<Kind>(*i).copied())
                            .collect();
                        self.view.selection = self
                            .doc
                            .query::<(&daidalos_core::ElementId, &Kind)>()
                            .iter()
                            .filter(|(_, k)| kinds.contains(k))
                            .map(|(i, _)| *i)
                            .collect();
                    }
                    "core.select.by" => {}
                    "core.isolate" => self.view.toggle_isolate(),
                    "core.view.filter" => self.filter_status = Some(self.view_filter(&args_n)),
                    "core.section" => self.view.toggle_section(&self.scene.bounds),
                    _ => self.model_changed(),
                }
                if let Some(sel) = v.get("select").or_else(|| v.get("ids")).and_then(|s| s.as_array()) {
                    self.view.selection = sel
                        .iter()
                        .filter_map(|i| i.as_u64().map(ElementId))
                        .filter(|i| self.doc.contains(*i))
                        .collect();
                }
                self.note_selection();
                let msg = v.as_str().or_else(|| v.get("message").and_then(|m| m.as_str()));
                self.status = match (id, msg) {
                    (_, Some(s)) => s.to_string(),
                    ("core.view.filter", _) => self.filter_status.take().unwrap_or_default(),
                    ("core.isolate", _) if self.view.isolated.is_some() => "選択要素だけを表示".into(),
                    ("rc.rebar_view", _) => format!(
                        "配筋: {}",
                        if args_n.get("show").and_then(|v| v.as_bool()).unwrap_or(true) {
                            "表示"
                        } else {
                            "非表示"
                        }
                    ),
                    ("rc.clip", _) => {
                        if self.view.section.is_some() {
                            "断面クリップ: オン".into()
                        } else {
                            "断面クリップ: 解除".into()
                        }
                    }
                    ("core.section", _) if self.view.section.is_some() => "断面ボックス: オン".into(),
                    ("core.section", _) => "断面ボックス: オフ".into(),
                    _ => format!("{id} を実行"),
                };
                if id == "core.isolate" {
                    self.invalidate_plan();
                }
            }
            Ok(Dispatch::Job(j)) => {
                if id == "acme.beam-opt.run" {
                    self.opt_pending = None;
                }
                self.jobs.push(j);
                self.status = format!("{id} はジョブ {j} で実行中");
            }
            Err(e) => {
                self.status = e.to_string();
                self.last_error = Some(self.status.clone());
            }
        }
    }

    /// Python コンソールからの操作を処理する(毎フレーム)。モデルが変わったら導出・形状・選択を反映する
    pub fn pump_python(&mut self, py: &daidalos_py::Console) {
        // 何も来ていないフレームで文書を借りると、動いている平面図の生成を毎フレーム待って捨てることになる
        if !py.pending() {
            return;
        }
        let cx = self.context();
        let mut sel: Vec<u64> = self.view.selection.iter().map(|i| i.0).collect();
        let before = sel.clone();
        let changed = py.pump(dm(&mut self.doc, &mut self.plan_job), &mut self.host, &cx, &mut sel);
        if sel != before {
            self.view.selection = sel.into_iter().map(ElementId).collect();
            self.note_selection();
        }
        if changed {
            self.model_changed();
        }
    }

    /// 4D 再生の日に合わせて、未施工の要素を隠す(施工中の色は `patch_play_tint` がシーンに付ける)
    fn apply_play(&mut self) {
        self.view.hidden = match self.play {
            Some(day) => daidalos_construct::play_state(&self.doc, day)
                .hidden
                .into_iter()
                .collect(),
            None => Default::default(),
        };
        self.scene_dirty = true;
        self.invalidate_plan();
    }

    /// ビューの VG 上書き・フィルタを 3D のシーンへ反映する(カテゴリ色とフィルタの色)
    fn apply_view_ext(&mut self) {
        for (i, c) in self.scene.categories.iter().enumerate() {
            self.scene.category_colors[i] = self.view.ext.color_for(c, daidalos_view::category_color(c));
        }
        for (i, old) in self.vg_tinted.drain(..) {
            if let Some(it) = self.scene.items.get_mut(i) {
                it.tint = old;
            }
        }
        let tints = self.view.sync_filters(&self.doc);
        if tints.is_empty() {
            return;
        }
        let map: std::collections::HashMap<_, _> = tints.into_iter().collect();
        for (i, it) in self.scene.items.iter_mut().enumerate() {
            if let Some(o) = map.get(&it.id) {
                let base = it
                    .tint
                    .unwrap_or_else(|| daidalos_view::category_color(&self.scene.categories[it.category as usize]));
                self.vg_tinted.push((i, it.tint));
                it.tint = Some(o.apply_color(base));
            }
        }
    }

    fn patch_play_tint(&mut self) {
        let Some(day) = self.play else { return };
        let active = daidalos_construct::play_state(&self.doc, day).active;
        for it in &mut self.scene.items {
            if active.contains(&it.id) {
                it.tint = Some([0.96, 0.55, 0.12, 1.0]);
            }
        }
    }

    /// モデルが変わった: 導出と形状を作り直し、次のフレームでシーンを作り直す
    fn model_changed(&mut self) {
        self.dag.recompute(dm(&mut self.doc, &mut self.plan_job));
        self.geom.finish(dm(&mut self.doc, &mut self.plan_job));
        self.scene_dirty = true;
        self.invalidate_plan();
        if self.play.is_some() {
            self.apply_play();
        }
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

    /// 図面が収まる拡大率と原点(矩形の中央に置く)
    fn fit_sheet(d: &Drawing, r: Rect, top: f64) -> Xform2 {
        let (lo, hi) = d.bounds();
        let (w, h) = (r.w as f64 - 32.0, r.h as f64 - top - 44.0);
        let s = (w / (hi[0] - lo[0]).max(1e-9)).min(h / (hi[1] - lo[1]).max(1e-9));
        let c = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0];
        Xform2 {
            origin: [
                r.x as f64 + r.w as f64 / 2.0 - c[0] * s,
                r.y as f64 + top + h / 2.0 + c[1] * s,
            ],
            scale: s,
            flip_y: true,
        }
    }

    /// 設備の系統図・電気の単線結線図などの、平面図の代わりに出す図面
    fn domain_sheet(&self) -> Option<Vec<daidalos_view::Item>> {
        let k = self.sheet_kind.as_deref();
        if let Some(k) = k.filter(|k| k.starts_with("plant:") && self.workspace == "factory") {
            return daidalos_plant::sheet(&self.doc, k);
        }
        // 解析(CFD)の結果は、工場など別のワークスペースからでも出す
        if let Some(k) = k.filter(|k| k.starts_with("cfd:") && self.workspace != "cfd") {
            return daidalos_cfd::sheet(&self.doc, k);
        }
        match self.workspace.as_str() {
            "civil" => daidalos_civil::sheet_of(&self.doc, k.filter(|k| k.starts_with("civil:"))?),
            "cfd" => daidalos_cfd::sheet(&self.doc, k.unwrap_or("cfd:contour")),
            "env" => daidalos_env::sheet(&self.doc, k.unwrap_or("env:isochrone")),
            "render" => daidalos_rd::sheet(&self.doc, &self.render),
            "elec" => daidalos_elec::sheet(&self.doc, k.and_then(|k| k.strip_prefix("elec:")).unwrap_or("sld")),
            "mep" if k == Some("mep:system") => daidalos_mep::system_sheet(&self.doc),
            "mech" if k == Some("mech:drawing") => daidalos_mech::drawing(&self.doc),
            "cam" => daidalos_cam::sheet(&self.doc, k.unwrap_or("cam:path")),
            _ => None,
        }
    }

    /// 標準の平面図(切断面・ドメインの重ね描き)。`clip` は平面(m)の表示範囲で、なければ全体
    fn plan_standard(&mut self, clip: Option<[[f64; 2]; 2]>) -> Drawing {
        plan_standard_of(
            &self.doc,
            &self.geom,
            &self.view,
            &self.workspace,
            (self.layout == Layout::Frame, self.plan_level, self.play),
            &mut self.plan_index,
            clip,
            0.0,
        )
    }

    /// 平面図を別スレッドで作り始める(`ppm` は画面の 1 m あたり px。LOD に使う)
    fn spawn_plan(&mut self, win: Option<[[f64; 2]; 2]>, ppm: f64) {
        if std::env::var_os("DAIDALOS_PROFILE").is_some() {
            eprintln!("[plan] 生成を始める 窓 {win:?} ppm {ppm:.3} 要素 {}", self.doc.len());
        }
        let (doc, geom, view, ws) = (
            self.doc.clone(),
            self.geom.clone(),
            self.view.clone(),
            self.workspace.clone(),
        );
        let p = (self.layout == Layout::Frame, self.plan_level, self.play);
        let mut ix = self.plan_index.take();
        let handle = std::thread::spawn(move || {
            let d = plan_standard_of(&doc, &geom, &view, &ws, p, &mut ix, win, ppm);
            (d, ix)
        });
        self.plan_job = Some(PlanJob {
            rev: self.plan_gen,
            win,
            ppm,
            handle,
        });
    }

    /// 終わった生成結果を取り込む(待たない)。古い(文書や表示が変わった)ものは捨てる
    fn poll_plan(&mut self) {
        if self.plan_job.as_ref().is_some_and(|j| j.handle.is_finished()) {
            self.take_plan_job();
        }
    }

    fn take_plan_job(&mut self) {
        let Some(j) = self.plan_job.take() else { return };
        let Ok((d, ix)) = j.handle.join() else { return };
        self.plan_index = ix;
        if std::env::var_os("DAIDALOS_PROFILE").is_some() {
            eprintln!(
                "[plan] 生成が終わった rev {} / 今 {} 図形 {}",
                j.rev,
                self.plan_gen,
                d.items.len()
            );
        }
        if j.rev != self.plan_gen {
            return;
        }
        if j.win.is_none() {
            self.plan_bounds = Some(d.bounds());
        }
        self.plan_meta = Some((j.win, j.ppm));
        self.plan = Some(d);
        self.plan_old = None;
    }

    /// 平面図の生成が終わるまで待つ(スクリプト・テスト用。描画ループでは呼ばない)
    pub fn wait_plan(&mut self) {
        self.take_plan_job();
    }

    /// 平面図の生成を終わらせて、図面の合わせ込みまで進める(撮影の前に呼ぶ)
    pub fn settle_plan(&mut self) {
        for _ in 0..4 {
            self.ensure_plan();
            if self.plan_job.is_none() {
                break;
            }
            self.wait_plan();
        }
    }

    /// 平面図を作り直す。大規模モデルでは、できるまで前の図を出し続ける
    fn invalidate_plan(&mut self) {
        self.plan_gen += 1;
        let old = self.plan.take();
        if self.plan_clippable && old.is_some() {
            self.plan_old = old;
        }
    }

    /// ビュー定義の図面(ワールド m、`scale` で組む)。平面系・断面だけ。立面・3D・凡例は `None`
    pub fn view_drawing(&mut self, def: &daidalos_view::ViewDef, scale: u32) -> Option<Drawing> {
        let mut vs = ViewState::default();
        vs.apply_def(def);
        vs.ext.scale = Some(scale);
        vs.section = def.ext.crop_box().or(def.section);
        let level = def.kind.elevation().unwrap_or(self.plan_level);
        match def.kind {
            ViewKind::Plan { .. } | ViewKind::Ceiling { .. } | ViewKind::Detail { .. } => Some(plan_standard_of(
                &self.doc,
                &self.geom,
                &vs,
                &self.workspace,
                (false, level, None),
                &mut self.plan_index,
                None,
                0.0,
            )),
            ViewKind::Compare { elevation } => self.diff_view_drawing(elevation, scale as f64),
            ViewKind::Section { a, b } => {
                let c = def.ext.cut.unwrap_or_default();
                Some(daidalos_arch::cutview::cut_drawing(
                    &self.doc,
                    &self.geom,
                    a,
                    b,
                    scale as f64,
                    daidalos_arch::cutview::CutOpts {
                        depth: c.depth,
                        flip: c.flip,
                        draft: false,
                    },
                ))
            }
            ViewKind::Elevation { azimuth } => {
                let a = azimuth.to_radians();
                Some(daidalos_arch::box_drawing(
                    &self.doc,
                    [a.sin(), a.cos(), 0.0],
                    scale as f64,
                    "立面図",
                    vs.section,
                ))
            }
            // 北東上から見たアクソメ(外形のみ)
            ViewKind::ThreeD => Some(daidalos_arch::box_drawing(
                &self.doc,
                [0.5, 0.7, 0.55],
                scale as f64,
                "アクソメ図",
                vs.section,
            )),
            _ => None,
        }
    }

    /// 書き換え用の文書(平面図の生成を待ってから)
    pub fn doc_mut(&mut self) -> &mut Document {
        dm(&mut self.doc, &mut self.plan_job)
    }

    /// 今の平面図の窓(平面 m)。大規模モデルの窓つきの図でなければ None
    pub fn plan_window(&self) -> Option<[[f64; 2]; 2]> {
        self.plan_meta.and_then(|m| m.0)
    }

    /// 画面に出す平面図
    fn plan_shown(&self) -> Option<&Drawing> {
        self.diff_plan
            .as_ref()
            .map(|d| &d.1)
            .or(self.plan.as_ref())
            .or(self.plan_old.as_ref())
    }

    pub(crate) fn ensure_plan(&mut self) {
        let (_, r2) = self.rects();
        let Some(r) = r2 else { return };
        if let Some(re) = self.elev_rect() {
            if self.elev.is_none() || self.plan.is_none() {
                let mut view = self.struct_view.lock().expect("lock").clone();
                view.scale = self.view.ext.result.clone();
                self.elev = Some(daidalos_struct::elevation(&self.doc, &view, SCALE));
                self.elev_sheet = None;
            }
            if self.elev_sheet.is_none() {
                let top = if self.overlay { 165.0 } else { 16.0 };
                self.elev_sheet = Some(Self::fit_sheet(self.elev.as_ref().expect("作った"), re, top));
            }
        }
        self.poll_plan();
        if self.plan.is_none() {
            self.plan_seen = None;
            let special = match self.section_cut {
                _ if self.custom_sheet.is_some() => self.custom_sheet.clone(),
                Some(_) if self.view.ext.cut.is_some() => self.cut_sheet(),
                Some((a, b)) => Some(daidalos_arch::section_drawing(&self.doc, &self.geom, a, b, SCALE)),
                None if self.workspace == "civil"
                    && !self.sheet_kind.as_deref().is_some_and(|k| k.starts_with("civil:"))
                    && daidalos_civil::sheet(&self.doc).is_some() =>
                {
                    Some(Drawing {
                        items: daidalos_civil::sheet(&self.doc).expect("確認済み"),
                    })
                }
                None if self.domain_sheet().is_some() => Some(Drawing {
                    items: self.domain_sheet().expect("確認済み"),
                }),
                None => None,
            };
            match special {
                Some(d) => {
                    // 土木: 地形だけの図から縦断・横断・マスカーブが加わって図が広がったら、全体が収まるように掛け直す
                    if self.workspace == "civil"
                        && let Some((lo, hi)) = self.plan_bounds
                        && d.bounds().1[0] - d.bounds().0[0] > 1.3 * (hi[0] - lo[0])
                    {
                        self.sheet = None;
                    }
                    (self.plan_meta, self.plan_bounds, self.plan_clippable, self.plan_old) = (None, None, false, None);
                    self.plan = Some(d);
                }
                // 大規模: 別スレッドで作り、できるまで前の図(`plan_old`)を出す
                None if self.doc.len() >= LARGE_PLAN => {
                    self.plan_clippable = true;
                    if self.plan_job.is_none() {
                        let ppm = self.sheet.map_or_else(|| self.fit_ppm(r), |x| x.scale);
                        self.spawn_plan(None, ppm);
                    }
                }
                None => {
                    (self.plan_meta, self.plan_bounds, self.plan_old) = (None, None, None);
                    self.plan_clippable = true;
                    self.plan = Some(self.plan_standard(None));
                }
            }
        }
        let Some(plan) = self.plan.as_ref() else { return };
        if self.plan_bounds.is_none() {
            self.plan_bounds = Some(plan.bounds());
        }
        if self.sheet.is_none() && self.layout == Layout::Frame {
            self.sheet = Some(Self::fit_sheet(plan, r, 8.0));
        }
        if self.sheet.is_none() {
            let (lo, hi) = self.plan_bounds.expect("全体の図で作った");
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
        self.refresh_plan_window(r);
    }

    /// 最初の図を作るときの 1 m あたり px(全体が収まる倍率を、3D のシーンの外接箱から見積もる)
    fn fit_ppm(&self, r: Rect) -> f64 {
        let b = &self.scene.bounds;
        let (dx, dy) = ((b.max[0] - b.min[0]).max(1.0), (b.max[1] - b.min[1]).max(1.0));
        ((r.w as f64 - 32.0) / dx).min((r.h as f64 - 60.0) / dy).max(1e-3)
    }

    /// 大規模モデルでは、パン・ズームが止まったら、見えている窓(の 3 倍幅)だけを今の拡大率の LOD で作り直す(別スレッド)。
    /// 窓が全体の 40% 以上見えるなら全体。窓の中で動かす間と、拡大率が 1/3〜1.6 倍の間は作り直さない
    fn refresh_plan_window(&mut self, r: Rect) {
        let (Some(x), Some((lo, hi))) = (self.sheet, self.plan_bounds) else {
            return;
        };
        if !self.plan_clippable || self.doc.len() < LARGE_PLAN {
            return;
        }
        // 止まるまでは作り直さない(デバウンス)
        if self.plan_seen.replace(x) != Some(x) || self.plan_job.is_some() {
            return;
        }
        let Some((cur_win, cur_ppm)) = self.plan_meta else {
            return;
        };
        let (p, q) = (
            x.inverse([r.x as f64, r.y as f64]),
            x.inverse([(r.x + r.w) as f64, (r.y + r.h) as f64]),
        );
        let vis = [[p[0].min(q[0]), p[1].min(q[1])], [p[0].max(q[0]), p[1].max(q[1])]];
        let area = |a: [f64; 2], b: [f64; 2]| (b[0] - a[0]) * (b[1] - a[1]);
        let full = area(vis[0], vis[1]) >= 0.4 * area(lo, hi);
        let covered = match cur_win {
            None => true,
            Some(w) => {
                !full && w[0][0] <= vis[0][0] && w[0][1] <= vis[0][1] && vis[1][0] <= w[1][0] && vis[1][1] <= w[1][1]
            }
        };
        let lod_ok = x.scale <= cur_ppm * 1.6 && x.scale >= cur_ppm / 3.0;
        if covered && lod_ok {
            return;
        }
        let win = (!full).then(|| {
            let m = [(vis[1][0] - vis[0][0]) / 2.0, (vis[1][1] - vis[0][1]) / 2.0];
            [
                [vis[0][0] - m[0], vis[0][1] - m[1]],
                [vis[1][0] + m[0], vis[1][1] + m[1]],
            ]
        });
        self.spawn_plan(win, x.scale);
    }

    /// 要素の画面上の位置(3D なら外接箱の中心、平面図なら中心)。スクリプトのクリック用
    pub fn screen_pos(&mut self, id: ElementId, in_plan: bool) -> Option<[f64; 2]> {
        let it = self.scene.items.iter().find(|it| it.id == id)?;
        let c = it.bounds.center();
        let (r3, _) = self.rects();
        if in_plan {
            self.settle_plan();
            return Some(self.sheet?.px([c[0], c[1]]).map(|v| v as f64));
        }
        let r = r3?;
        let p = self.view.camera.project(c, r.w as f64, r.h as f64)?;
        Some([p[0] + r.x as f64, p[1] + r.y as f64])
    }

    /// 1 フレーム描く。保留中のピッキングもここで ID バッファから解決する
    pub fn frame(&mut self, r: &mut Renderer, target: &wgpu::TextureView) {
        let t = Instant::now();
        self.pump_jobs();
        if self.scene_dirty {
            let was_empty = self.scene.is_empty();
            self.scene = Scene::build(&self.doc);
            self.patch_play_tint();
            self.diff_patch_scene();
            r.retain(&self.scene);
            self.scene_dirty = false;
            if was_empty && !self.scene.is_empty() {
                self.view.camera.fit(&self.scene.bounds, self.aspect3d());
            }
        }
        self.apply_view_ext();
        self.cut_tick();
        self.ensure_plan();
        if self.diff.is_some() {
            self.diff_map_selection();
            // 選択が変わったら、旧位置の強調を作り直す
            let sk = self
                .view
                .selection
                .iter()
                .fold(0u64, |h, i| h.wrapping_mul(31).wrapping_add(i.0));
            if sk != self.diff_sel {
                self.diff_sel = sk;
                self.scene_dirty = true;
            }
            self.diff_update_plan();
        }
        // 作図ツールのプレビューは平面図の複製に足して描く(保存する図面は汚さない)
        let preview = self
            .tool_preview()
            .into_iter()
            .chain(Some(self.temp_dim_items()))
            .chain(Some(self.grip_items()))
            .chain(Some(self.gizmo_items_2d()))
            .reduce(|mut a, b| {
                a.extend(b);
                a
            })
            .filter(|p| !p.is_empty())
            .zip(self.plan_shown().cloned())
            .map(|(p, mut d)| {
                d.items.extend(p);
                d
            });
        let (r3, r2) = self.rects();
        if let Some((p, add)) = self.pending_pick.take() {
            let f = Frame {
                scene: &self.scene,
                library: &self.geom.library,
                view: &self.view,
                view3d: r3,
                sheet: None,
                sheet2: None,
                overlay: None,
            };
            let id = r.pick(&f, self.size, p[0] as u32, p[1] as u32);
            self.view.click(id, add);
            self.note_selection();
            if let Some(id) = id {
                self.status = format!("選択: {}", self.describe(id));
            }
        }
        let mut overlay = self.overlay.then(|| self.overlay_drawing(r));
        if let Some(g) = self.gizmo_overlay() {
            overlay.get_or_insert_with(Drawing::default).items.extend(g.items);
        }
        let f =
            Frame {
                scene: &self.scene,
                library: &self.geom.library,
                view: &self.view,
                view3d: r3,
                sheet2: self.elev_rect().zip(self.elev.as_ref()).zip(self.elev_sheet).map(
                    |((rect, drawing), xform)| Sheet {
                        drawing,
                        rect,
                        xform,
                        palette: self.palette,
                    },
                ),
                sheet: r2.zip(preview.as_ref().or(self.plan_shown())).zip(self.sheet).map(
                    |((rect, drawing), xform)| Sheet {
                        drawing,
                        rect,
                        xform,
                        palette: self.palette,
                    },
                ),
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
            (
                format!(
                    "Daidalos ビューア — {}{}",
                    self.title,
                    if self.unsaved() { " *" } else { "" }
                ),
                15.0,
                ink,
            ),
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
        let help = "左ドラッグ 窓選択(右→左は交差選択) | 中ドラッグ / Alt+左ドラッグ 回転 | Shift+中ドラッグ 移動 | ホイール ズーム | クリック 選択(Shift 追加, Esc 解除) | Delete 削除 | Enter 直前のコマンドを繰り返す | F 全体 | Z 選択にズーム | 1-5 表示 | 6-9 上/正面/右/アイソメ | S 断面 | I 分離 | H 隠す U 戻す | P 平面図/分割 | E 梁の断面を下げる | Ctrl+Z / Ctrl+Y | V ビュー保存";
        let y = self.size.1 as f64 - 22.0;
        let hw = r.text.width(help, 12.0) as f64 + 20.0;
        panel(&mut d, 8.0, y - 12.0, 8.0 + hw, y + 12.0);
        d.text(mute, [18.0, y], 12.0, help, Anchor::Left);
        d
    }
}

/// リポジトリの根(`domains/` と `plugins/` の manifest を読む)
fn kind_from_name(n: &str) -> Option<Kind> {
    Kind::ALL.into_iter().find(|k| format!("{k:?}") == n)
}

/// 始点・長さ・角度(度。省略はカーソル方向)から終点を出す
pub fn dynamic_end(from: [f64; 2], len: f64, angle_deg: Option<f64>, toward: [f64; 2]) -> [f64; 2] {
    let a = angle_deg.map_or_else(|| (toward[1] - from[1]).atan2(toward[0] - from[0]), f64::to_radians);
    let q = |v: f64| (v * 1e6).round() / 1e6;
    [q(from[0] + len * a.cos()), q(from[1] + len * a.sin())]
}

/// `core.new` の kind(日本語の種類名や別名)を `new_project` の識別子にする
fn kind_id(kind: &str) -> &str {
    match kind {
        "意匠" => "arch",
        "工場" => "factory",
        "土木" => "road",
        "機械" => "mech",
        "プラント" => "plant",
        "空" => "empty",
        "大規模" => "large",
        k => k,
    }
}

/// `large::large_factory` で作って形状を導出する
fn large_model(n: usize, rooms: usize) -> (Document, Dag, Geom) {
    domains::wire(large::large_factory(n, rooms, 4, 1))
}

pub fn repo() -> PathBuf {
    std::env::var_os("DAIDALOS_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."))
}

/// 大規模モデル(窓つきの図・設備図の候補を階の要素に絞る・LOD)とみなす要素数
const LARGE_PLAN: usize = 50_000;
/// 大規模モデルの 2D 図の図形数の目安(30 fps で描ける量)
const PLAN_BUDGET: usize = 30_000;

/// 標準の平面図(切断面・ドメインの重ね描き)。`clip` は平面(m)の表示範囲で、なければ全体。
/// `ppm`(画面の 1 m あたり px)が正なら LOD(画面上で小さすぎる図形を捨てて、同じ系統の小さな図形をまとめる)
#[allow(clippy::too_many_arguments)]
fn plan_standard_of(
    doc: &Document,
    geom: &Geom,
    view: &ViewState,
    workspace: &str,
    (frame, plan_level, play): (bool, f64, Option<i64>),
    plan_index: &mut Option<daidalos_view::plan::PlanIndex>,
    clip: Option<[[f64; 2]; 2]>,
    ppm: f64,
) -> Drawing {
    let scale = view.ext.scale.map_or(SCALE, |s| s as f64);
    // 構造の伏図は最も高いレベル(屋根)で切る
    let cut = if frame {
        doc.query::<(&Kind, &daidalos_core::components::Elevation)>()
            .iter()
            .filter(|(k, _)| **k == Kind::Level)
            .map(|(_, e)| e.0)
            .fold(0.0, f64::max)
    } else {
        plan_level
    };
    // レベルがなく、切断面(0 + 1 m)が形状の高さの範囲の外(標高の高い土木のモデル)なら、範囲の中ほどで切る
    let no_level = !doc.query::<&Kind>().iter().any(|k| *k == Kind::Level);
    let cut = if no_level {
        let (zlo, zhi) = doc
            .query::<&daidalos_geom::Geometry>()
            .iter()
            .filter(|g| g.bounds.min[2].is_finite())
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), g| {
                (a.min(g.bounds.min[2]), b.max(g.bounds.max[2]))
            });
        if zlo < zhi && !(zlo..=zhi).contains(&(cut + daidalos_view::plan::CUT_HEIGHT)) {
            (zlo + zhi) / 2.0 - daidalos_view::plan::CUT_HEIGHT
        } else {
            cut
        }
    } else {
        cut
    };
    // 高さの索引はドキュメントが変わるまで使い回す(1 フロアの図は、そのフロアの要素だけ触る)
    let ix = daidalos_view::plan::PlanIndex::refresh(doc, plan_index);
    let level = daidalos_view::plan::level_at(doc, cut);
    // 大規模の設備図: 階の要素(窓があれば掛かるものだけ)に絞る(風量の注記は省く)。切断面の図と並べて作る。
    // 設備のワークスペース以外でも、大規模モデルの 2D には設備図(配管・ダクト・継手)を重ねる
    let big = doc.len() >= LARGE_PLAN;
    let big_mep = big && matches!(workspace, "mep" | "struct" | "factory");
    let opts = daidalos_view::plan::PlanOpts {
        index: Some(ix),
        clip,
        skip_mep: big_mep,
    };
    let (mut d, mep) = std::thread::scope(|sc| {
        let job = big_mep.then(|| {
            sc.spawn(move || {
                let ids = daidalos_mep::plan_ids(ix, level, clip);
                let scope = daidalos_mep::PlanScope { ids: &ids, clip, ppm };
                daidalos_mep::plan_items_in(doc, scale, view, level, Some(&scope))
            })
        });
        let d = daidalos_view::plan::plan_with(doc, geom, view, cut, scale, &opts);
        (d, job.map(|j| j.join().expect("設備図")))
    });
    // ドメインの重ね描き: 下(室・保守エリア)と上(建具・動線・DES の色)
    let (a_under, a_over) = daidalos_arch::plan_items(doc, scale, plan_level);
    // 保守エリアや動線は工場の図。意匠の平面図では住宅設備の保守エリアが重なって赤一色になるので出さない
    let (f_under, f_over) = if workspace == "arch" {
        Default::default()
    } else {
        daidalos_factory::plan_items(doc, scale)
    };
    d.items.splice(0..0, a_under.into_iter().chain(f_under));
    d.items.extend(a_over.into_iter().chain(f_over));
    d.items
        .extend(daidalos_struct::plan_items(doc, scale, view.ext.result.as_ref()).1);
    d.items.extend(daidalos_io::link::plan_items(doc, scale));
    d.items.extend(daidalos_io::cadplot::plan_items(doc, scale));
    match workspace {
        "pc" => d.items.extend(daidalos_pointcloud::plan_items(doc, scale)),
        "mep" if mep.is_none() => d.items.extend(daidalos_mep::plan_items_for(doc, scale, view, level)),
        "construct" => d.items.extend(daidalos_construct::plan_items(doc, scale, play)),
        _ => {}
    }
    d.items.extend(mep.into_iter().flatten());
    let tints = daidalos_view::eval_filters(doc, &view.ext).1;
    daidalos_view::recolor_drawing(&mut d, doc, view, &tints);
    if big && ppm > 0.0 { d.lod(ppm, PLAN_BUDGET) } else { d }
}

/// スナップ記号。端点 = 四角、中点 = 三角、交点 = ×、直角 = L 字、平行 = 二本線、整列 = ＋、そのほか = 丸
fn snap_marker(d: &mut Drawing, col: [f32; 4], c: [f64; 2], kind: daidalos_arch::SnapKind, r: f64, w: f64) {
    use daidalos_arch::SnapKind as K;
    let p = |dx: f64, dy: f64| [c[0] + dx * r, c[1] + dy * r];
    let mut seg = |a: [f64; 2], b: [f64; 2]| d.line(None, col, a, b, w);
    match kind {
        K::Endpoint => {
            let q = [p(-1.0, -1.0), p(1.0, -1.0), p(1.0, 1.0), p(-1.0, 1.0)];
            for i in 0..4 {
                seg(q[i], q[(i + 1) % 4]);
            }
        }
        K::Midpoint => {
            let q = [p(-1.0, -0.8), p(1.0, -0.8), p(0.0, 1.0)];
            for i in 0..3 {
                seg(q[i], q[(i + 1) % 3]);
            }
        }
        K::Intersection => {
            seg(p(-1.0, -1.0), p(1.0, 1.0));
            seg(p(-1.0, 1.0), p(1.0, -1.0));
        }
        K::Perpendicular => {
            seg(p(-1.0, -1.0), p(-1.0, 1.0));
            seg(p(-1.0, -1.0), p(1.0, -1.0));
            seg(p(-1.0, 0.0), p(0.0, 0.0));
            seg(p(0.0, 0.0), p(0.0, -1.0));
        }
        K::Parallel => {
            seg(p(-1.0, -0.4), p(1.0, 0.6));
            seg(p(-1.0, -1.0), p(1.0, 0.0));
        }
        K::Align => {
            seg(p(-1.0, 0.0), p(1.0, 0.0));
            seg(p(0.0, -1.0), p(0.0, 1.0));
        }
        _ => d.circle(None, col, c, r, w),
    }
}

/// 破線(長さ `dash` の線と同じ長さの空き)
fn dashed(d: &mut Drawing, col: [f32; 4], a: [f64; 2], b: [f64; 2], w: f64, dash: f64) {
    let l = (b[0] - a[0]).hypot(b[1] - a[1]);
    let n = (l / dash).floor() as usize;
    for i in (0..n).step_by(2) {
        let (t0, t1) = (i as f64 * dash / l, ((i + 1) as f64 * dash / l).min(1.0));
        let at = |t: f64| [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
        d.line(None, col, at(t0), at(t1), w);
    }
}
