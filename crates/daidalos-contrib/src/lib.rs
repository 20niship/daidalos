//! プラグイン基盤。ライフサイクル: 発見 → 解決(semver)→ 静的な登録 → アクティベーション → 実行。
//!
//! ホストは `plugin.toml` だけを読んでコマンド・メニュー・ワークスペースを登録し、コードは
//! activation の事象(コマンドが呼ばれた・ワークスペースを開いた・ファイルを開いた)で初めて読み込む。
//! 実際の WASM / Python / Rhai のローダは M6・M7。ここには [`Loader`] の口と、ローダがないときの
//! 「未実装」を返す実装だけがある。

mod handlers;
mod manifest;

pub use handlers::{Op, expander_for, resolve as resolve_handler};
pub use manifest::{
    CommandDef, Contributes, InspectorDef, KeyDef, Manifest, ManifestError, MenuDef, MoveHandlerDef, PanelDef,
    SelectExpanderDef, WorkflowDef, WorkflowStep, WorkspaceDef,
};

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use daidalos_command::{Command, CommandError, Context, Expr, Handler, KeyConflict, Registry, Source, Tier};
use daidalos_core::{Document, Snapshot};
use daidalos_job::{JobCtx, JobError, JobId, Jobs, Output};
use semver::Version;
use serde_json::Value;

/// ホスト API の版。manifest の `api` はこれに合う必要がある
pub const API_VERSION: Version = Version::new(0, 1, 0);

/// 読み込まれたプラグインのコード。native はこれを直接実装する
pub trait NativePlugin: Handler {
    /// 常にジョブとして実行するコマンドか(Python の `@dd.optimizer` など)。結果は ChangeSet で、確認してから適用する
    fn runs_as_job(&self, _command: &str) -> bool {
        false
    }

    /// 予算超過でジョブに回されたときの実行。Snapshot を読んで結果(ChangeSet など)を返す
    fn job(&self, command: &str, _snapshot: &Snapshot, _args: &Value, _cx: &JobCtx) -> Result<Output, JobError> {
        Err(JobError::Failed(format!(
            "{command} はジョブでの実行に対応していません"
        )))
    }
}

/// 実行形態ごとのローダ。WASM(M7)・Python(M6)・Rhai はこれを実装して [`Host::set_loader`] で入れる
pub trait Loader: Send + Sync {
    fn load(&self, manifest: &Manifest, dir: &Path) -> Result<Arc<dyn NativePlugin>, String>;
}

/// ローダがないときの実装。どのコマンドも「未実装」を返す
struct Stub;

impl Handler for Stub {
    fn call(&self, command: &str, _: &mut daidalos_command::Exec<'_>) -> Result<Value, CommandError> {
        Err(CommandError::NotImplemented(command.into()))
    }
}

impl NativePlugin for Stub {}

struct StubLoader;

impl Loader for StubLoader {
    fn load(&self, _: &Manifest, _: &Path) -> Result<Arc<dyn NativePlugin>, String> {
        Ok(Arc::new(Stub))
    }
}

/// プラグインごとの実行の計測
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stat {
    pub calls: u64,
    pub total: Duration,
    pub max: Duration,
}

pub struct Plugin {
    pub manifest: Manifest,
    /// `plugin.toml` のパス
    pub path: PathBuf,
    /// 無効の理由(解決できない・利用者が無効にした)。`None` なら有効
    pub disabled: Option<String>,
    user_disabled: bool,
    instance: Option<Arc<dyn NativePlugin>>,
    pub stat: Stat,
    /// 予算を超えたので、以降の実行をジョブに回す
    pub over_budget: bool,
}

impl Plugin {
    pub fn id(&self) -> &str {
        &self.manifest.id
    }

    pub fn is_enabled(&self) -> bool {
        self.disabled.is_none()
    }

    pub fn is_active(&self) -> bool {
        self.instance.is_some()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Conflict {
    /// 同じキーに、ワークスペースの重なるコマンドが割り当てられている
    Key(KeyConflict),
    /// 同じ component に複数のプラグインが書き込む
    Write { component: String, plugins: Vec<String> },
    /// 同じコマンド ID。後のプラグインのものは登録しない
    Command { id: String, plugins: Vec<String> },
    /// 存在しないコマンドへのメニュー・キー割り当て
    Dangling { plugin: String, command: String },
}

#[derive(Debug, thiserror::Error)]
pub enum HostError {
    #[error("プラグイン {0} はありません")]
    UnknownPlugin(String),
    #[error("プラグイン {id} は無効です: {reason}")]
    Disabled { id: String, reason: String },
    #[error("プラグイン {id} を読み込めません: {msg}")]
    Activation { id: String, msg: String },
    #[error(transparent)]
    Command(#[from] CommandError),
    #[error(transparent)]
    Manifest(#[from] ManifestError),
}

/// 実行の結果。予算超過のプラグインはジョブに回る
#[derive(Debug, Clone, PartialEq)]
pub enum Dispatch {
    Done(Value),
    Job(JobId),
}

/// `roots` の直下のディレクトリにある `plugin.toml` と `.dpk` を探す
pub fn discover(roots: &[PathBuf]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for root in roots {
        let Ok(rd) = std::fs::read_dir(root) else { continue };
        let mut found: Vec<PathBuf> = rd
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter_map(|p| {
                if p.extension().is_some_and(|e| e == "dpk") {
                    Some(p)
                } else {
                    Some(p.join("plugin.toml")).filter(|m| m.is_file())
                }
            })
            .collect();
        found.sort();
        out.extend(found);
    }
    out
}

/// 利用者のプラグインディレクトリ。`DAIDALOS_PLUGIN_DIR`、なければ `~/.daidalos/plugins`
pub fn user_plugin_dir() -> Option<PathBuf> {
    std::env::var_os("DAIDALOS_PLUGIN_DIR")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".daidalos/plugins")))
}

fn glob(pat: &str, s: &str) -> bool {
    if let Some(p) = pat.strip_suffix('*') {
        s.starts_with(p)
    } else if let Some(p) = pat.strip_prefix('*') {
        s.ends_with(p)
    } else {
        pat == s
    }
}

pub struct Host {
    plugins: Vec<Plugin>,
    index: HashMap<String, usize>,
    /// 読めなかった manifest
    broken: Vec<ManifestError>,
    registry: Registry,
    conflicts: Vec<Conflict>,
    loaders: HashMap<Tier, Arc<dyn Loader>>,
    budget: Duration,
    jobs: Option<Jobs>,
}

impl Host {
    /// 発見から静的な登録まで(起動時の処理)
    pub fn load(roots: &[PathBuf]) -> Host {
        let mut ok = Vec::new();
        let mut broken = Vec::new();
        for path in discover(roots) {
            match Manifest::read(&path) {
                Ok(m) => ok.push((path, m)),
                Err(e) => broken.push(e),
            }
        }
        let mut h = Host::new(ok);
        h.broken = broken;
        h
    }

    pub fn new(manifests: Vec<(PathBuf, Manifest)>) -> Host {
        let plugins = manifests
            .into_iter()
            .map(|(path, manifest)| Plugin {
                manifest,
                path,
                disabled: None,
                user_disabled: false,
                instance: None,
                stat: Stat::default(),
                over_budget: false,
            })
            .collect();
        let mut h = Host {
            plugins,
            index: HashMap::new(),
            broken: Vec::new(),
            registry: Registry::new(),
            conflicts: Vec::new(),
            loaders: HashMap::new(),
            budget: Duration::from_millis(16),
            jobs: None,
        };
        h.rebuild();
        h
    }

    /// semver の解決と静的な登録をやり直す
    fn rebuild(&mut self) {
        self.resolve();
        self.register();
    }

    fn resolve(&mut self) {
        self.index.clear();
        for i in 0..self.plugins.len() {
            let p = &mut self.plugins[i];
            p.disabled = if self.index.contains_key(&p.manifest.id) {
                Some("同じ ID のプラグインが先に入っています".into())
            } else if p.user_disabled {
                Some("無効にされています".into())
            } else if !p.manifest.api.matches(&API_VERSION) {
                Some(format!(
                    "ホスト API {API_VERSION} が api = \"{}\" に合いません",
                    p.manifest.api
                ))
            } else {
                None
            };
            self.index.entry(p.manifest.id.clone()).or_insert(i);
        }
        // 依存が循環していると activate が再帰し続けるので、循環に入っているものは無効にする
        for i in 0..self.plugins.len() {
            if self.plugins[i].is_enabled() && self.in_cycle(i) {
                self.plugins[i].disabled = Some("依存が循環しています".into());
            }
        }
        // 依存先が無効なら依存元も無効にする。変わらなくなるまで繰り返す
        loop {
            let mut changed = false;
            for i in 0..self.plugins.len() {
                if !self.plugins[i].is_enabled() {
                    continue;
                }
                let reason = self.plugins[i].manifest.requirements().find_map(|(id, req)| {
                    let Some(&j) = self.index.get(id) else {
                        return Some(format!("依存先 {id} がありません"));
                    };
                    let d = &self.plugins[j];
                    if !req.matches(&d.manifest.version) {
                        Some(format!("依存先 {id} {} が {req} に合いません", d.manifest.version))
                    } else if !d.is_enabled() {
                        Some(format!("依存先 {id} が無効です"))
                    } else {
                        None
                    }
                });
                if reason.is_some() {
                    self.plugins[i].disabled = reason;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        for p in &mut self.plugins {
            if !p.is_enabled() {
                p.instance = None;
            }
        }
    }

    /// `start` から依存をたどって `start` に戻るか
    fn in_cycle(&self, start: usize) -> bool {
        let mut seen = vec![false; self.plugins.len()];
        let mut stack = vec![start];
        while let Some(i) = stack.pop() {
            for (id, _) in self.plugins[i].manifest.requirements() {
                let Some(&j) = self.index.get(id) else { continue };
                if j == start {
                    return true;
                }
                if !std::mem::replace(&mut seen[j], true) {
                    stack.push(j);
                }
            }
        }
        false
    }

    /// 有効なプラグインの貢献点をレジストリに入れる。コードは読まない
    fn register(&mut self) {
        self.registry = Registry::new();
        self.conflicts.clear();
        let mut owner: HashMap<String, String> = HashMap::new();
        let mut writers: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for p in self.plugins.iter().filter(|p| p.is_enabled()) {
            let m = &p.manifest;
            for c in &m.contributes.commands {
                if let Some(first) = owner.get(&c.id) {
                    self.conflicts.push(Conflict::Command {
                        id: c.id.clone(),
                        plugins: vec![first.clone(), m.id.clone()],
                    });
                    continue;
                }
                owner.insert(c.id.clone(), m.id.clone());
                let cmd = Command {
                    id: c.id.clone(),
                    title: c.title.clone(),
                    yomi: c.yomi.clone(),
                    group: c.group.clone(),
                    workspaces: c.workspaces.clone(),
                    // 書式は読み込み時に確かめてある
                    when: c.when.as_deref().and_then(|w| Expr::parse(w).ok()),
                    args_schema: daidalos_command::ArgSchema(c.args.clone()),
                    undo: c.undo,
                    permissions: m.permissions.clone(),
                    key: None,
                    icon: c.icon.clone(),
                    ctx: c.ctx,
                    tier: m.tier,
                    plugin: m.id.clone(),
                    job: c.job,
                    dialog: c.dialog,
                };
                self.registry.add(cmd).expect("ID の重複は上で除いた");
            }
            for w in &m.permissions.write {
                writers.entry(w.clone()).or_default().push(m.id.clone());
            }
        }
        for p in self.plugins.iter().filter(|p| p.is_enabled()) {
            for k in &p.manifest.contributes.keybindings {
                if self.registry.bind_key(&k.command, &k.key).is_err() {
                    self.conflicts.push(Conflict::Dangling {
                        plugin: p.manifest.id.clone(),
                        command: k.command.clone(),
                    });
                }
            }
            for menu in &p.manifest.contributes.menus {
                if self.registry.get(&menu.command).is_none() {
                    self.conflicts.push(Conflict::Dangling {
                        plugin: p.manifest.id.clone(),
                        command: menu.command.clone(),
                    });
                }
            }
        }
        self.conflicts
            .extend(self.registry.key_conflicts().into_iter().map(Conflict::Key));
        self.conflicts.extend(
            writers
                .into_iter()
                .filter(|(_, ps)| ps.len() > 1)
                .map(|(component, plugins)| Conflict::Write { component, plugins }),
        );
    }

    pub fn registry(&self) -> &Registry {
        &self.registry
    }

    pub fn plugins(&self) -> &[Plugin] {
        &self.plugins
    }

    pub fn plugin(&self, id: &str) -> Option<&Plugin> {
        self.index.get(id).map(|&i| &self.plugins[i])
    }

    pub fn broken(&self) -> &[ManifestError] {
        &self.broken
    }

    pub fn conflicts(&self) -> &[Conflict] {
        &self.conflicts
    }

    fn enabled(&self) -> impl Iterator<Item = &Plugin> {
        self.plugins.iter().filter(|p| p.is_enabled())
    }

    /// 有効なプラグインのワークスペース(順番どおり)
    pub fn workspaces(&self) -> Vec<&WorkspaceDef> {
        let mut ws: Vec<_> = self
            .enabled()
            .flat_map(|p| &p.manifest.contributes.workspaces)
            .collect();
        ws.sort_by_key(|w| w.order);
        ws
    }

    /// 有効なプラグインのメニュー項目と提供元
    pub fn menus(&self) -> Vec<(&str, &MenuDef)> {
        self.enabled()
            .flat_map(|p| p.manifest.contributes.menus.iter().map(move |m| (p.id(), m)))
            .collect()
    }

    pub fn inspectors(&self) -> Vec<(&str, &InspectorDef)> {
        self.enabled()
            .flat_map(|p| p.manifest.contributes.inspectors.iter().map(move |m| (p.id(), m)))
            .collect()
    }

    pub fn workflows(&self) -> Vec<&WorkflowDef> {
        self.enabled()
            .flat_map(|p| p.manifest.contributes.workflows.iter())
            .collect()
    }

    /// 有効なプラグインが宣言した作図ツール・スナップ対象・一時寸法(`[[contributes.tools]]` など)
    pub fn tool_decls(&self) -> Vec<&toml::Table> {
        self.enabled().flat_map(|p| &p.manifest.contributes.tools).collect()
    }

    pub fn snap_decls(&self) -> Vec<&toml::Table> {
        self.enabled().flat_map(|p| &p.manifest.contributes.snaps).collect()
    }

    pub fn dim_decls(&self) -> Vec<&toml::Table> {
        self.enabled().flat_map(|p| &p.manifest.contributes.temp_dims).collect()
    }

    pub fn move_handlers(&self) -> Vec<&MoveHandlerDef> {
        self.enabled()
            .flat_map(|p| &p.manifest.contributes.move_handlers)
            .collect()
    }

    pub fn select_expanders(&self) -> Vec<&SelectExpanderDef> {
        self.enabled()
            .flat_map(|p| &p.manifest.contributes.select_expanders)
            .collect()
    }

    pub fn panels(&self) -> Vec<(&str, &PanelDef)> {
        self.enabled()
            .flat_map(|p| p.manifest.contributes.panels.iter().map(move |m| (p.id(), m)))
            .collect()
    }

    /// 有効 / 無効の切替。無効にすると、そのプラグインと依存元の貢献物がすぐに消える
    pub fn set_enabled(&mut self, id: &str, on: bool) -> Result<(), HostError> {
        let &i = self.index.get(id).ok_or_else(|| HostError::UnknownPlugin(id.into()))?;
        self.plugins[i].user_disabled = !on;
        self.rebuild();
        Ok(())
    }

    pub fn set_loader(&mut self, tier: Tier, loader: Arc<dyn Loader>) {
        self.loaders.insert(tier, loader);
    }

    /// 1 回の実行の予算。超えたプラグインは以降ジョブに回す
    pub fn set_budget(&mut self, budget: Duration) {
        self.budget = budget;
    }

    pub fn jobs(&mut self) -> &mut Jobs {
        self.jobs.get_or_insert_with(Jobs::default)
    }

    /// 実行時にプラグインを足す(Python コンソールの `@dd.command` など)。同じ ID があれば置き換える。
    /// `instance` を渡すと読み込み済みとして扱い、ローダを呼ばない
    pub fn add_plugin(&mut self, manifest: Manifest, path: PathBuf, instance: Option<Arc<dyn NativePlugin>>) {
        self.plugins.retain(|p| p.manifest.id != manifest.id);
        self.plugins.push(Plugin {
            manifest,
            path,
            disabled: None,
            user_disabled: false,
            instance,
            stat: Stat::default(),
            over_budget: false,
        });
        self.rebuild();
    }

    /// プラグインを外し、コマンドを登録から消す
    pub fn remove_plugin(&mut self, id: &str) -> bool {
        let n = self.plugins.len();
        self.plugins.retain(|p| p.manifest.id != id);
        self.rebuild();
        self.plugins.len() != n
    }

    /// コードを読み込む(依存先を先に)。読み込み済みなら何もしない
    pub fn activate(&mut self, id: &str) -> Result<Arc<dyn NativePlugin>, HostError> {
        let &i = self.index.get(id).ok_or_else(|| HostError::UnknownPlugin(id.into()))?;
        let p = &self.plugins[i];
        if let Some(reason) = &p.disabled {
            return Err(HostError::Disabled {
                id: id.into(),
                reason: reason.clone(),
            });
        }
        if let Some(inst) = &p.instance {
            return Ok(inst.clone());
        }
        let deps: Vec<String> = p.manifest.requirements().map(|(d, _)| d.to_string()).collect();
        for d in deps {
            self.activate(&d)?;
        }
        let p = &self.plugins[i];
        let loader = self
            .loaders
            .get(&p.manifest.tier)
            .cloned()
            .unwrap_or_else(|| Arc::new(StubLoader));
        let dir = p.path.parent().unwrap_or(Path::new("."));
        let inst = loader
            .load(&p.manifest, dir)
            .map_err(|msg| HostError::Activation { id: id.into(), msg })?;
        self.plugins[i].instance = Some(inst.clone());
        Ok(inst)
    }

    fn activate_matching(&mut self, event: &str, value: &str) -> Vec<String> {
        let ids: Vec<String> = self
            .enabled()
            .filter(|p| !p.is_active())
            .filter(|p| {
                p.manifest
                    .activation
                    .iter()
                    .any(|a| a.strip_prefix(event).is_some_and(|pat| glob(pat, value)))
            })
            .map(|p| p.id().to_string())
            .collect();
        ids.into_iter().filter(|id| self.activate(id).is_ok()).collect()
    }

    /// ワークスペースを開いた(`onWorkspace:*`)。読み込んだプラグインの ID を返す
    pub fn on_workspace(&mut self, ws: &str) -> Vec<String> {
        self.activate_matching("onWorkspace:", ws)
    }

    /// ファイルを開いた(`onOpen:*.ifc` など)
    pub fn on_open(&mut self, path: &str) -> Vec<String> {
        self.activate_matching("onOpen:", path)
    }

    /// コマンドを実行する。必要ならプラグインを読み込み(`onCommand:*`)、計測し、予算超過ならジョブに回す
    pub fn execute(
        &mut self,
        doc: &mut Document,
        cx: &Context,
        id: &str,
        args: Value,
        source: Source,
    ) -> Result<Dispatch, HostError> {
        let cmd = self
            .registry
            .get(id)
            .ok_or_else(|| CommandError::Unknown(id.into()))?
            .clone();
        // 使えないコマンドではコードを読み込まない
        cmd.enabled(cx)
            .map_err(|reason| CommandError::Disabled { id: id.into(), reason })?;
        self.activate_matching("onCommand:", id);
        let inst = self.activate(&cmd.plugin)?;
        let i = self.index[&cmd.plugin];
        self.registry.note_used(id);
        if (self.plugins[i].over_budget || inst.runs_as_job(id) || cmd.job) && cmd.undo {
            let args = cmd
                .args_schema
                .validate(&args)
                .map_err(|msg| CommandError::Args { id: id.into(), msg })?;
            let snap = doc.snapshot();
            let cid = cmd.id.clone();
            let job = self
                .jobs()
                .spawn(&cmd.title, &cmd.plugin, move |jcx| inst.job(&cid, &snap, &args, jcx));
            return Ok(Dispatch::Job(job));
        }
        let t = Instant::now();
        let r = daidalos_command::execute(&cmd, &*inst, doc, cx, args, source);
        let dt = t.elapsed();
        let p = &mut self.plugins[i];
        p.stat.calls += 1;
        p.stat.total += dt;
        p.stat.max = p.stat.max.max(dt);
        if dt > self.budget {
            p.over_budget = true;
            let msg = format!(
                "{id} が {dt:?} かかり予算 {:?} を超えたので、以降はジョブで実行します",
                self.budget
            );
            self.jobs().log(&cmd.plugin, msg);
        }
        Ok(Dispatch::Done(r?))
    }

    /// ホットリロード(`dev.reload`)。manifest を読み直して登録し直し、読み込み済みならコードも読み直す
    pub fn reload(&mut self, id: &str) -> Result<(), HostError> {
        let &i = self.index.get(id).ok_or_else(|| HostError::UnknownPlugin(id.into()))?;
        let m = Manifest::read(&self.plugins[i].path)?;
        let p = &mut self.plugins[i];
        let was_active = p.instance.take().is_some();
        p.manifest = m;
        p.over_budget = false;
        self.rebuild();
        if was_active {
            self.activate(id)?;
        }
        Ok(())
    }
}

/// ベンチ・テスト用: 各 5 コマンドのダミープラグインを `dir` に `n` 個書く
#[doc(hidden)]
pub fn write_dummy_plugins(dir: &Path, n: usize) -> std::io::Result<()> {
    for i in 0..n {
        let d = dir.join(format!("dummy-{i:03}"));
        std::fs::create_dir_all(&d)?;
        let mut s = format!(
            "id = \"dummy.p{i:03}\"\nname = \"ダミー {i}\"\nversion = \"1.{i}.0\"\napi = \"^0.1\"\ntier = \"native\"\n\
             requires = [\"dd.struct ^0.1\"]\nactivation = [\"onCommand:dummy.p{i:03}.*\"]\n\n\
             [permissions]\nread = [\"Beam\"]\nwrite = [\"dummy:P{i}\"]\n\n"
        );
        for j in 0..5 {
            s += &format!(
                "[[contributes.commands]]\nid = \"dummy.p{i:03}.c{j}\"\ntitle = \"ダミーコマンド {i}-{j}\"\nyomi = \"だみー\"\n\
                 group = \"ダミー\"\nworkspaces = [\"struct\"]\nwhen = \"selection.any(Beam) && !opt.has_result\"\n\n\
                 [[contributes.menus]]\ncommand = \"dummy.p{i:03}.c{j}\"\nat = \"ribbon/struct/ダミー\"\n\n"
            );
        }
        std::fs::write(d.join("plugin.toml"), s)?;
    }
    Ok(())
}
