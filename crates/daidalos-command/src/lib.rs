//! コマンドレジストリ。リボン・パレット・ショートカット・Python・MCP・CLI はすべてここを通る。
//!
//! 実行経路は [`execute`] の 1 つだけ: when の確認 → 引数の検査 → Tx 開始 → 実行(書き込みは権限で制限)
//! → commit → 操作ログ(入口は [`Source`] で記録)。

mod args;
mod search;
mod when;

pub use args::{Arg, ArgSchema, ArgType, Column, Item};
pub use daidalos_core::Source;
pub use search::Hit;
pub use when::{CmpOp, Context, Expr, Value, WhenError, kind_label};

use std::collections::HashMap;

use daidalos_core::{Data, Document, ElementId, Op, Tx};
use serde::{Deserialize, Serialize};

/// プラグインの実行形態
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tier {
    #[default]
    Native,
    Wasm,
    Python,
    Script,
}

/// プラグインの権限。component 単位の読み書き・ネット・ファイル
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Permissions {
    pub read: Vec<String>,
    pub write: Vec<String>,
    pub net: bool,
    pub fs: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct Command {
    pub id: String,
    pub title: String,
    /// 読み(ひらがな)。ローマ字に直して検索にも使う
    pub yomi: String,
    pub group: String,
    /// 出すワークスペース。`*` はすべて
    pub workspaces: Vec<String>,
    /// `None` は常に使える
    pub when: Option<Expr>,
    pub args_schema: ArgSchema,
    /// Undo に積むか。偽のものはモデルを書き換えない(`core.undo` など)
    pub undo: bool,
    pub permissions: Permissions,
    /// ショートカット([`normalize_key`] 済み)
    pub key: Option<String>,
    pub icon: Option<String>,
    /// コンテキストバー・右クリックに出す
    pub ctx: bool,
    pub tier: Tier,
    /// 提供元のプラグイン ID
    pub plugin: String,
    /// 常にジョブで実行する(DES など時間のかかる解析)。結果は `NativePlugin::job` が返す
    pub job: bool,
    /// 引数があるときに引数ダイアログを出す(偽は、ボタンで直接始める作図ツールなど)
    pub dialog: bool,
}

impl Command {
    pub fn new(id: &str, title: &str, plugin: &str) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            yomi: String::new(),
            group: String::new(),
            workspaces: vec!["*".into()],
            when: None,
            args_schema: ArgSchema::default(),
            undo: true,
            permissions: Permissions::default(),
            key: None,
            icon: None,
            ctx: false,
            tier: Tier::Native,
            plugin: plugin.into(),
            job: false,
            dialog: true,
        }
    }

    /// 使えるなら `Ok`、使えないなら理由(パレットとリボンのツールチップに出す)
    pub fn enabled(&self, cx: &Context) -> Result<(), String> {
        self.when.as_ref().map_or(Ok(()), |w| w.eval(cx))
    }

    pub fn in_workspace(&self, ws: &str) -> bool {
        self.workspaces.iter().any(|w| w == "*" || w == ws)
    }

    /// MCP のツール定義
    pub fn mcp_tool(&self) -> serde_json::Value {
        serde_json::json!({ "name": self.id, "description": self.title, "inputSchema": self.args_schema.json_schema() })
    }

    /// Python の関数シグネチャ(`struct.section` → `def struct_section(...)`)
    pub fn python_signature(&self) -> String {
        self.args_schema.python_signature(&self.id.replace(['.', '-'], "_"))
    }
}

#[derive(Debug, thiserror::Error)]
pub enum CommandError {
    #[error("コマンド {0} はありません")]
    Unknown(String),
    #[error("コマンド {0} はすでに登録されています")]
    Duplicate(String),
    #[error("{id} は今は使えません(条件: {reason})")]
    Disabled { id: String, reason: String },
    #[error("{id} の引数が不正です: {msg}")]
    Args { id: String, msg: String },
    #[error("{id} は component {component:?} への書き込みを宣言していません")]
    Permission { id: String, component: String },
    #[error("{0} は未実装です")]
    NotImplemented(String),
    #[error("{0}")]
    Failed(String),
    #[error(transparent)]
    Core(#[from] daidalos_core::Error),
}

/// コマンドの実装。プラグイン 1 つが 1 つ持ち、コマンド ID で振り分ける
pub trait Handler: Send + Sync {
    fn call(&self, command: &str, cx: &mut Exec<'_>) -> Result<serde_json::Value, CommandError>;
}

/// 実装が呼ばれたときに渡すハンドル。書き込みは宣言した component だけ
pub struct Exec<'a> {
    id: &'a str,
    mode: Mode<'a>,
    write: &'a [String],
    args: &'a serde_json::Value,
}

enum Mode<'a> {
    Tx(Tx<'a>),
    /// Undo に積まないコマンド。モデルは書き換えられない
    Doc(&'a mut Document),
}

impl<'a> Exec<'a> {
    pub fn args(&self) -> &serde_json::Value {
        self.args
    }

    pub fn doc(&self) -> &Document {
        match &self.mode {
            Mode::Tx(tx) => tx.doc(),
            Mode::Doc(d) => d,
        }
    }

    /// 任意の component を変換する編集コマンド用。書き込みの宣言が `*`(全 component)のコマンドだけが使える
    pub fn edit(&mut self) -> Result<&mut Tx<'a>, CommandError> {
        self.tx("*")
    }

    fn tx(&mut self, component: &str) -> Result<&mut Tx<'a>, CommandError> {
        if !self.write.iter().any(|w| w == component) {
            return Err(CommandError::Permission {
                id: self.id.into(),
                component: component.into(),
            });
        }
        match &mut self.mode {
            Mode::Tx(tx) => Ok(tx),
            Mode::Doc(_) => Err(CommandError::Failed(format!(
                "{} は Undo を持たないのでモデルを変えられません",
                self.id
            ))),
        }
    }

    /// 名前で値を設定する。宣言外の component なら拒否し、Tx ごと元に戻る
    pub fn set_value(
        &mut self,
        id: ElementId,
        component: &str,
        value: Option<serde_json::Value>,
    ) -> Result<(), CommandError> {
        Ok(self.tx(component)?.set_value(id, component, value)?)
    }

    pub fn set<T: Data>(&mut self, id: ElementId, value: T) -> Result<(), CommandError> {
        let name = self
            .doc()
            .name_of::<T>()
            .ok_or_else(|| daidalos_core::Error::Unregistered(std::any::type_name::<T>().into()))?
            .to_string();
        self.set_value(
            id,
            &name,
            Some(serde_json::to_value(value).map_err(daidalos_core::Error::from)?),
        )
    }

    /// 種類(ビューなどは持たない)・名前・カテゴリ・レベルを持つ要素を作る。これらは全ドメイン共通なので書き込みの宣言は要らない
    pub fn create(
        &mut self,
        kind: Option<daidalos_core::components::Kind>,
        name: &str,
        category: &str,
        level: Option<ElementId>,
    ) -> Result<ElementId, CommandError> {
        use daidalos_core::components::{Category, Level, Name};
        let Mode::Tx(tx) = &mut self.mode else {
            return Err(CommandError::Failed(format!(
                "{} は Undo を持たないので要素を作れません",
                self.id
            )));
        };
        let id = tx.spawn();
        if let Some(k) = kind {
            tx.set(id, k)?;
        }
        tx.set(id, Name(name.into()))?;
        tx.set(id, Category(category.into()))?;
        if let Some(l) = level {
            tx.set(id, Level(l))?;
        }
        Ok(id)
    }

    /// 要素を消す(Undo で戻る)
    pub fn despawn(&mut self, id: ElementId) -> Result<(), CommandError> {
        match &mut self.mode {
            Mode::Tx(tx) => Ok(tx.despawn(id)?),
            Mode::Doc(_) => Err(CommandError::Failed(format!(
                "{} は Undo を持たないので要素を消せません",
                self.id
            ))),
        }
    }

    /// `core.undo` 用。Undo を持たないコマンドからだけ呼べる
    pub fn undo(&mut self) -> bool {
        match &mut self.mode {
            Mode::Doc(d) => d.undo(),
            Mode::Tx(_) => false,
        }
    }

    pub fn redo(&mut self) -> bool {
        match &mut self.mode {
            Mode::Doc(d) => d.redo(),
            Mode::Tx(_) => false,
        }
    }
}

/// 唯一の実行経路。入口(UI・Python・MCP・CLI)に関係なくここを通る
pub fn execute(
    cmd: &Command,
    handler: &dyn Handler,
    doc: &mut Document,
    cx: &Context,
    args: serde_json::Value,
    source: Source,
) -> Result<serde_json::Value, CommandError> {
    cmd.enabled(cx).map_err(|reason| CommandError::Disabled {
        id: cmd.id.clone(),
        reason,
    })?;
    let args = cmd.args_schema.validate(&args).map_err(|msg| CommandError::Args {
        id: cmd.id.clone(),
        msg,
    })?;
    let mode = if cmd.undo {
        Mode::Tx(doc.begin(&cmd.title))
    } else {
        Mode::Doc(doc)
    };
    let mut ex = Exec {
        id: &cmd.id,
        mode,
        write: &cmd.permissions.write,
        args: &args,
    };
    // 失敗したら ex と一緒に Tx が捨てられ、変更は元に戻る
    let out = handler.call(&cmd.id, &mut ex)?;
    if let Mode::Tx(tx) = ex.mode {
        tx.commit(Op::new(&cmd.id, source).args(args.clone()));
    }
    Ok(out)
}

/// `ctrl+shift+r` → `Ctrl Shift R`。修飾キーの順番をそろえる
pub fn normalize_key(key: &str) -> String {
    const MODS: [&str; 4] = ["Ctrl", "Shift", "Alt", "Meta"];
    let mut mods = [false; 4];
    let mut rest = Vec::new();
    for part in key
        .split(|c: char| c == '+' || c.is_whitespace())
        .filter(|p| !p.is_empty())
    {
        let lower = part.to_lowercase();
        let m = match lower.as_str() {
            "ctrl" | "control" => Some(0),
            "shift" => Some(1),
            "alt" | "option" => Some(2),
            "meta" | "cmd" | "super" => Some(3),
            _ => None,
        };
        match m {
            Some(i) => mods[i] = true,
            None if part.chars().count() == 1 => rest.push(part.to_uppercase()),
            None => rest.push(lower[..1].to_uppercase() + &lower[1..]),
        }
    }
    let mut out: Vec<String> = MODS
        .iter()
        .zip(mods)
        .filter(|(_, on)| *on)
        .map(|(m, _)| m.to_string())
        .collect();
    out.extend(rest);
    out.join(" ")
}

/// 同じキーに割り当てられ、ワークスペースが重なるコマンド
#[derive(Clone, Debug, PartialEq)]
pub struct KeyConflict {
    pub key: String,
    pub commands: Vec<String>,
}

#[derive(Default)]
pub struct Registry {
    commands: Vec<Command>,
    /// 検索用のローマ字読み(commands と同じ並び)
    romaji: Vec<String>,
    index: HashMap<String, usize>,
    /// 最近使ったコマンド(新しい順)
    recent: Vec<String>,
}

impl Registry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&mut self, mut cmd: Command) -> Result<(), CommandError> {
        if self.index.contains_key(&cmd.id) {
            return Err(CommandError::Duplicate(cmd.id));
        }
        cmd.key = cmd.key.as_deref().map(normalize_key);
        self.index.insert(cmd.id.clone(), self.commands.len());
        self.romaji.push(if cmd.yomi.is_empty() {
            String::new()
        } else {
            wana_kana::ConvertJapanese::to_romaji(cmd.yomi.as_str())
        });
        self.commands.push(cmd);
        Ok(())
    }

    pub fn get(&self, id: &str) -> Option<&Command> {
        self.index.get(id).map(|&i| &self.commands[i])
    }

    pub fn len(&self) -> usize {
        self.commands.len()
    }

    pub fn is_empty(&self) -> bool {
        self.commands.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = &Command> {
        self.commands.iter()
    }

    /// プラグインのコマンドをすべて外す(プラグインを無効にしたとき)
    pub fn remove_plugin(&mut self, plugin: &str) -> usize {
        let before = self.commands.len();
        let keep: Vec<bool> = self.commands.iter().map(|c| c.plugin != plugin).collect();
        let mut k = keep.iter();
        self.commands.retain(|_| *k.next().unwrap());
        let mut k = keep.iter();
        self.romaji.retain(|_| *k.next().unwrap());
        self.index = self
            .commands
            .iter()
            .enumerate()
            .map(|(i, c)| (c.id.clone(), i))
            .collect();
        before - self.commands.len()
    }

    /// ショートカットキーを割り当てる。衝突しても上書きせず、[`Registry::key_conflicts`] で検出する
    pub fn bind_key(&mut self, command: &str, key: &str) -> Result<(), CommandError> {
        let i = *self
            .index
            .get(command)
            .ok_or_else(|| CommandError::Unknown(command.into()))?;
        self.commands[i].key = Some(normalize_key(key));
        Ok(())
    }

    pub fn key_conflicts(&self) -> Vec<KeyConflict> {
        let mut by_key: std::collections::BTreeMap<&str, Vec<&Command>> = Default::default();
        for c in &self.commands {
            if let Some(k) = &c.key {
                by_key.entry(k).or_default().push(c);
            }
        }
        let mut out = Vec::new();
        for (key, cs) in by_key {
            let mut hit: Vec<String> = Vec::new();
            for (i, a) in cs.iter().enumerate() {
                for b in &cs[i + 1..] {
                    if a.workspaces.iter().any(|w| b.in_workspace(w)) || b.workspaces.iter().any(|w| a.in_workspace(w))
                    {
                        for id in [&a.id, &b.id] {
                            if !hit.contains(id) {
                                hit.push(id.clone());
                            }
                        }
                    }
                }
            }
            if !hit.is_empty() {
                out.push(KeyConflict {
                    key: key.into(),
                    commands: hit,
                });
            }
        }
        out
    }

    /// キーに割り当てられ、今のワークスペースで使えるコマンド。2 つ以上なら衝突なので、呼ぶ側はどれも実行しない
    pub fn lookup_key(&self, key: &str, cx: &Context) -> Vec<&Command> {
        let key = normalize_key(key);
        self.commands
            .iter()
            .filter(|c| {
                c.key.as_deref() == Some(key.as_str()) && c.in_workspace(&cx.workspace) && c.enabled(cx).is_ok()
            })
            .collect()
    }

    /// 最近使ったものとして記録する(検索の順位付けに使う)
    pub fn note_used(&mut self, id: &str) {
        self.recent.retain(|r| r != id);
        self.recent.insert(0, id.into());
        self.recent.truncate(20);
    }

    pub fn recent(&self) -> &[String] {
        &self.recent
    }
}
