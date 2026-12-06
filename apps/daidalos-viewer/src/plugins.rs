//! ビューアに組み込みのコマンド実装。`core.edit` の Undo / Redo と表示系、`dd.struct` の `struct.section`。

use std::path::Path;
use std::sync::{Arc, Mutex};

use daidalos_command::{CommandError, Exec, Handler};
use daidalos_contrib::{Loader, Manifest, NativePlugin};
use daidalos_core::ElementId;
use daidalos_core::components::Kind;
use daidalos_testkit::{H_SECTIONS, Section};
use serde_json::{Value, json};

/// ビューアが実装しているコマンド。これ以外はレジストリに載るだけで「未実装」
pub const IMPLEMENTED: [&str; 9] = [
    "core.save",
    "core.saveas",
    "core.open",
    "core.undo",
    "core.redo",
    "core.select.none",
    "core.isolate",
    "core.section",
    "struct.section",
];

pub struct Builtin {
    pub selection: Arc<Mutex<Vec<ElementId>>>,
    /// アプリが開き直すと差し替わる形状の置き場(`App::replace` が更新する)
    pub geom: Arc<Mutex<daidalos_geom::Geom>>,
}

impl Loader for Builtin {
    fn load(&self, m: &Manifest, _: &Path) -> Result<Arc<dyn NativePlugin>, String> {
        match m.id.as_str() {
            "core.edit" => Ok(Arc::new(Edit)),
            "core.io" => Ok(daidalos_io::register_shared(self.geom.clone())),
            // ponytail: dd.struct の本実装(M9)までの代役。断面の変更だけ
            "dd.struct" => Ok(Arc::new(Struct {
                selection: self.selection.clone(),
            })),
            "dd.arch" => Ok(Arc::new(daidalos_arch::Arch::new(self.selection.clone()))),
            "dd.factory" => Ok(Arc::new(daidalos_factory::Factory::new(self.selection.clone()))),
            "dd.civil" => Ok(Arc::new(daidalos_civil::civil())),
            "dd.pointcloud" => Ok(Arc::new(daidalos_pointcloud::Pointcloud)),
            "dd.construct" => Ok(Arc::new(daidalos_construct::Construct::new(self.selection.clone()))),
            id => Err(format!("{id} の実装はビューアにありません")),
        }
    }
}

struct Edit;

impl Handler for Edit {
    fn call(&self, command: &str, cx: &mut Exec<'_>) -> Result<Value, CommandError> {
        match command {
            "core.undo" => Ok(json!(if cx.undo() {
                "元に戻した"
            } else {
                "戻す操作がない"
            })),
            "core.redo" => Ok(json!(if cx.redo() {
                "やり直した"
            } else {
                "やり直す操作がない"
            })),
            // 表示だけを変えるコマンド。状態はビューアが持つ
            "core.select.none" | "core.isolate" | "core.section" => Ok(Value::Null),
            _ => Err(CommandError::NotImplemented(command.into())),
        }
    }
}

impl NativePlugin for Edit {}

struct Struct {
    selection: Arc<Mutex<Vec<ElementId>>>,
}

impl Handler for Struct {
    /// 選択中の梁の断面を引数の断面に、省略なら表で 1 サイズ下に変える
    fn call(&self, command: &str, cx: &mut Exec<'_>) -> Result<Value, CommandError> {
        if command != "struct.section" {
            return Err(CommandError::NotImplemented(command.into()));
        }
        let to = cx.args().get("section").and_then(Value::as_str).map(String::from);
        let beams: Vec<ElementId> = self
            .selection
            .lock()
            .expect("lock")
            .iter()
            .copied()
            .filter(|id| cx.doc().get::<Kind>(*id) == Some(&Kind::Beam))
            .collect();
        let mut msg = Vec::new();
        for id in beams {
            let cur = cx
                .doc()
                .get_inherited::<Section>(id)
                .map(|s| s.0.clone())
                .unwrap_or_default();
            let new = match &to {
                Some(s) => s.clone(),
                None => {
                    let i = H_SECTIONS.iter().position(|s| s.0 == cur).unwrap_or(0);
                    H_SECTIONS[i.saturating_sub(1)].0.to_string()
                }
            };
            msg.push(format!("{cur} → {new}"));
            cx.set(id, Section(new))?;
        }
        Ok(json!(format!("梁の断面を変更: {}", msg.join(", "))))
    }
}

impl NativePlugin for Struct {}
