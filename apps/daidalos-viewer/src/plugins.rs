//! ビューアに組み込みのコマンド実装。`core.edit` の Undo / Redo と表示系、`dd.struct`・`dd.qto` はドメインのクレートから。

use std::path::Path;
use std::sync::{Arc, Mutex};

use daidalos_command::{CommandError, Exec, Handler};
use daidalos_contrib::{Loader, Manifest, NativePlugin};
use daidalos_core::ElementId;
use serde_json::{Value, json};

/// ビューアが実装しているコマンド。これ以外はレジストリに載るだけで「未実装」
pub const IMPLEMENTED: [&str; 8] = [
    "core.save",
    "core.saveas",
    "core.open",
    "core.undo",
    "core.redo",
    "core.select.none",
    "core.isolate",
    "core.section",
];

pub struct Builtin {
    pub selection: Arc<Mutex<Vec<ElementId>>>,
    /// アプリが開き直すと差し替わる形状の置き場(`App::replace` が更新する)
    pub geom: Arc<Mutex<daidalos_geom::Geom>>,
    /// 構造の結果の表示(荷重ケース・軸組図の通り芯)
    pub view: Arc<Mutex<daidalos_struct::View>>,
    pub qto: daidalos_qto::Qto,
    pub render: daidalos_rd::Render,
}

impl Loader for Builtin {
    fn load(&self, m: &Manifest, _: &Path) -> Result<Arc<dyn NativePlugin>, String> {
        match m.id.as_str() {
            "core.edit" => Ok(Arc::new(Edit)),
            "core.io" => Ok(daidalos_io::register_shared(self.geom.clone())),
            "dd.struct" => Ok(Arc::new(daidalos_struct::Struct::new(
                self.selection.clone(),
                self.view.clone(),
            ))),
            "dd.qto" => Ok(Arc::new(self.qto.clone())),
            "dd.arch" => Ok(Arc::new(daidalos_arch::Arch::new(self.selection.clone()))),
            "dd.factory" => Ok(Arc::new(daidalos_factory::Factory::new(self.selection.clone()))),
            "dd.civil" => Ok(Arc::new(daidalos_civil::civil())),
            "dd.pointcloud" => Ok(Arc::new(daidalos_pointcloud::Pointcloud)),
            "dd.elec" => Ok(Arc::new(daidalos_elec::Elec)),
            "dd.plant" => Ok(Arc::new(daidalos_plant::Plant::new(self.geom.clone()))),
            "dd.mep" => Ok(Arc::new(daidalos_mep::Mep)),
            "dd.mech" => Ok(Arc::new(daidalos_mech::Mech)),
            "dd.cam" => Ok(Arc::new(daidalos_cam::Cam)),
            "dd.cfd" => Ok(Arc::new(daidalos_cfd::Cfd)),
            "dd.env" => Ok(Arc::new(daidalos_env::Env)),
            "dd.render" => Ok(Arc::new(self.render.clone())),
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
