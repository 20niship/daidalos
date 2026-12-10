//! `plugin.toml` の型と解析。例は `docs/mock/ui.html` の `#architecture`。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use daidalos_command::{Arg, Expr, Permissions, Tier};
use semver::{Version, VersionReq};
use serde::Deserialize;

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub id: String,
    #[serde(default)]
    pub name: String,
    pub version: Version,
    /// ホスト API の semver
    pub api: VersionReq,
    pub tier: Tier,
    #[serde(default)]
    pub entry: String,
    /// `"dd.struct ^0.1"` の形。版を省くと何でもよい
    #[serde(default)]
    pub requires: Vec<String>,
    /// `onCommand:acme.beam-opt.*` / `onWorkspace:struct` / `onOpen:*.ifc`
    #[serde(default)]
    pub activation: Vec<String>,
    #[serde(default)]
    pub permissions: Permissions,
    #[serde(default)]
    pub contributes: Contributes,
}

/// 貢献点。ホストはこれだけを読んで UI を組み立てる(コードは読まない)
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Contributes {
    pub commands: Vec<CommandDef>,
    pub menus: Vec<MenuDef>,
    pub keybindings: Vec<KeyDef>,
    pub workspaces: Vec<WorkspaceDef>,
    pub inspectors: Vec<InspectorDef>,
    pub panels: Vec<PanelDef>,
    pub workflows: Vec<WorkflowDef>,
    // 以下は読み込んで保持するだけ。中身の型は使う側(M5 以降)で決める
    /// 作図ツール(`command`・`points`・`args`・`chain`)。`apps/daidalos-viewer` が読む。docs/tools.md
    pub tools: Vec<toml::Table>,
    /// スナップ対象の線分(`component`・`start`・`end`)
    pub snaps: Vec<toml::Table>,
    /// 一時寸法(`component`・`from`・`to`・`command`・`arg`)
    pub temp_dims: Vec<toml::Table>,
    /// ギズモのドラッグ確定で呼ぶコマンドを種類ごとに差し替える(docs/tools.md)
    pub move_handlers: Vec<MoveHandlerDef>,
    /// 選択の連鎖(つながっているものを選ぶ)を種類ごとに宣言する(docs/tools.md)
    pub select_expanders: Vec<SelectExpanderDef>,
    pub components: Vec<toml::Table>,
    pub rules: Vec<toml::Table>,
    pub validators: Vec<toml::Table>,
    pub optimizers: Vec<toml::Table>,
    pub solvers: Vec<toml::Table>,
    pub io: Vec<toml::Table>,
    /// 設定スキーマ
    pub settings: toml::Table,
    /// 言語 → (キー → 訳)
    pub l10n: BTreeMap<String, BTreeMap<String, String>>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CommandDef {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub yomi: String,
    #[serde(default)]
    pub group: String,
    #[serde(default = "all_workspaces")]
    pub workspaces: Vec<String>,
    pub when: Option<String>,
    #[serde(default)]
    pub args: Vec<Arg>,
    #[serde(default = "yes")]
    pub undo: bool,
    pub icon: Option<String>,
    #[serde(default)]
    pub ctx: bool,
    /// 常にジョブで実行する
    #[serde(default)]
    pub job: bool,
    /// 引数があっても、ダイアログを出さずに直接始める(クリックで作図するツールなど)
    #[serde(default = "yes")]
    pub dialog: bool,
}

fn all_workspaces() -> Vec<String> {
    vec!["*".into()]
}

fn yes() -> bool {
    true
}

fn one_or_many<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum V {
        One(String),
        Many(Vec<String>),
    }
    Ok(match V::deserialize(d)? {
        V::One(s) => vec![s],
        V::Many(v) => v,
    })
}

/// `[[contributes.move_handlers]]`: 種類(Kind の名前か component 名)ごとの移動・回転コマンド
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MoveHandlerDef {
    #[serde(deserialize_with = "one_or_many")]
    pub kind: Vec<String>,
    pub r#move: String,
    pub rotate: Option<String>,
}

/// `[[contributes.select_expanders]]`: 種類ごとの連鎖選択コマンド(結果の `ids`)
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SelectExpanderDef {
    #[serde(deserialize_with = "one_or_many")]
    pub kind: Vec<String>,
    pub command: String,
    #[serde(default)]
    pub title: String,
}

/// リボン・右クリックメニューへの配置。`at` は `ribbon/<ワークスペース>/<グループ>`
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MenuDef {
    pub command: String,
    pub at: String,
    #[serde(default)]
    pub order: i32,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeyDef {
    pub key: String,
    pub command: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkspaceDef {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub order: u32,
    /// 既定のビュー
    pub view: Option<String>,
    /// 既定で開くサイドパネル
    pub panel: Option<String>,
    /// 表示スタイル
    pub style: Option<String>,
    /// 選択フィルタ(Kind の名前)
    #[serde(default)]
    pub select: Vec<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InspectorDef {
    pub component: String,
    pub title: String,
    #[serde(default)]
    pub fields: Vec<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PanelDef {
    pub id: String,
    pub title: String,
    #[serde(default = "all_workspaces")]
    pub workspaces: Vec<String>,
    pub icon: Option<String>,
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[error("{}: {msg}", path.display())]
pub struct ManifestError {
    pub path: PathBuf,
    pub msg: String,
}

impl Manifest {
    /// 解析して、requires・activation・when の書式も確かめる
    pub fn parse(text: &str, path: &Path) -> Result<Manifest, ManifestError> {
        let err = |msg: String| ManifestError { path: path.into(), msg };
        let m: Manifest = toml::from_str(text).map_err(|e| err(e.to_string()))?;
        for r in &m.requires {
            parse_requirement(r).map_err(err)?;
        }
        for a in &m.activation {
            let ok = ["onCommand:", "onWorkspace:", "onOpen:"]
                .iter()
                .any(|p| a.strip_prefix(p).is_some_and(|x| !x.is_empty()));
            if !ok {
                return Err(err(format!(
                    "activation {a:?} は onCommand: / onWorkspace: / onOpen: のどれかで始めてください"
                )));
            }
        }
        for c in &m.contributes.commands {
            if let Some(w) = &c.when {
                Expr::parse(w).map_err(|e| err(e.to_string()))?;
            }
        }
        Ok(m)
    }

    pub fn read(path: &Path) -> Result<Manifest, ManifestError> {
        if path.extension().is_some_and(|e| e == "dpk") {
            return Err(ManifestError {
                path: path.into(),
                msg: "署名付き .dpk の読み込みは未実装(M7 で署名検証と合わせて入れる)".into(),
            });
        }
        let text = std::fs::read_to_string(path).map_err(|e| ManifestError {
            path: path.into(),
            msg: e.to_string(),
        })?;
        Self::parse(&text, path)
    }

    /// `requires` を (プラグイン ID, 版の条件) にしたもの
    pub fn requirements(&self) -> impl Iterator<Item = (&str, VersionReq)> {
        self.requires.iter().filter_map(|r| parse_requirement(r).ok())
    }
}

fn parse_requirement(r: &str) -> Result<(&str, VersionReq), String> {
    let (id, req) = r.trim().split_once(char::is_whitespace).unwrap_or((r.trim(), "*"));
    let req = VersionReq::parse(req.trim()).map_err(|e| format!("requires {r:?} の版が読めません: {e}"))?;
    Ok((id, req))
}

/// 手順のガイド。コマンド ID を順に並べるだけの汎用の宣言(現場固有の値は書かない)
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkflowDef {
    pub id: String,
    pub title: String,
    pub workspace: String,
    pub steps: Vec<WorkflowStep>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkflowStep {
    pub command: String,
    #[serde(default)]
    pub title: String,
}
