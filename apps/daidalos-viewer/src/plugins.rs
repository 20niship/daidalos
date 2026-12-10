//! ビューアに組み込みのコマンド実装。`core.edit` の Undo / Redo と表示系、`dd.struct`・`dd.qto` はドメインのクレートから。

use std::path::Path;
use std::sync::{Arc, Mutex};

use daidalos_command::{CommandError, Exec, Handler};
use daidalos_contrib::{Loader, Manifest, NativePlugin};
use daidalos_core::ElementId;
use serde_json::{Value, json};

/// ビューアが実装しているコマンド。これ以外はレジストリに載るだけで「未実装」
pub const IMPLEMENTED: [&str; 30] = [
    "core.place",
    "mep.compare",
    "view.save",
    "view.apply",
    "view.rename",
    "view.duplicate",
    "view.delete",
    "core.set",
    "core.new",
    "core.sample",
    "core.move",
    "core.copy",
    "core.array",
    "core.mirror",
    "core.rotate",
    "core.delete",
    "core.select.by",
    "core.project",
    "core.select.same",
    "core.measure",
    "core.save",
    "core.saveas",
    "core.open",
    "core.undo",
    "core.redo",
    "core.select.none",
    "core.isolate",
    "core.section",
    "core.cut",
    "core.view.filter",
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
            "core.edit" => Ok(Arc::new(Edit(self.selection.clone()))),
            "core.io" => Ok(daidalos_io::register_with_sheets(
                self.geom.clone(),
                Arc::new(daidalos_drawing::Sheets),
            )),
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
            "dd.mep" => Ok(Arc::new(daidalos_mep::Mep::new(self.selection.clone()))),
            "dd.mech" => Ok(Arc::new(daidalos_mech::Mech)),
            "dd.rc" => Ok(Arc::new(daidalos_rc::Rc)),
            "dd.cam" => Ok(Arc::new(daidalos_cam::Cam)),
            "dd.cfd" => Ok(Arc::new(daidalos_cfd::Cfd)),
            "dd.env" => Ok(Arc::new(daidalos_env::Env)),
            "dd.render" => Ok(Arc::new(self.render.clone())),
            "dd.construct" => Ok(Arc::new(daidalos_construct::Construct::new(self.selection.clone()))),
            id => Err(format!("{id} の実装はビューアにありません")),
        }
    }
}

struct Edit(Arc<Mutex<Vec<ElementId>>>);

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
            // 図面の表題欄に出す工事名・脚注。同じカテゴリの要素があれば名前を書き換える
            "core.project" => {
                use daidalos_core::components::{Category, Name, PROJECT_NOTE, PROJECT_TITLE};
                let get = |k: &str| {
                    cx.args()
                        .get(k)
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                        .map(String::from)
                };
                let (title, note) = (get("title"), get("note"));
                if title.is_none() && note.is_none() {
                    return Err(CommandError::Failed("title(工事名)か note(脚注)が必要です".into()));
                }
                for (cat, v) in [(PROJECT_TITLE, title), (PROJECT_NOTE, note)] {
                    let Some(v) = v else { continue };
                    let old = cx
                        .doc()
                        .query::<(&ElementId, &Category)>()
                        .iter()
                        .find(|(_, c)| c.0 == cat)
                        .map(|(i, _)| *i);
                    match old {
                        Some(id) => cx.set(id, Name(v))?,
                        None => {
                            cx.create(None, &v, cat, None)?;
                        }
                    }
                }
                Ok(json!("工事名・脚注を設定しました"))
            }
            // 表示だけを変えるコマンド。状態はビューアが持つ
            "core.select.none" | "core.select.same" | "core.isolate" | "core.section" | "core.view.filter" => {
                Ok(Value::Null)
            }
            // 選択した 2 要素(1 つなら原点)の外接箱の中心の距離
            "core.measure" => {
                let sel = self.0.lock().expect("lock").clone();
                let c = |id: ElementId| {
                    cx.doc()
                        .get::<daidalos_geom::Geometry>(id)
                        .map(|g| [0, 1, 2].map(|k| (g.bounds.min[k] + g.bounds.max[k]) / 2.0))
                };
                let (a, b) = match sel[..] {
                    [a] => (c(a), Some([0.0; 3])),
                    [a, b] => (c(a), c(b)),
                    _ => {
                        return Err(CommandError::Failed(
                            "要素を 2 つ選んでください(1 つなら原点からの距離)".into(),
                        ));
                    }
                };
                let (Some(a), Some(b)) = (a, b) else {
                    return Err(CommandError::Failed("形状のない要素は測れません".into()));
                };
                let d: [f64; 3] = [0, 1, 2].map(|k| b[k] - a[k]);
                let l = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
                Ok(json!(format!(
                    "距離 {l:.3} m(中心間。ΔX {:.3}・ΔY {:.3}・ΔZ {:.3})",
                    d[0].abs(),
                    d[1].abs(),
                    d[2].abs()
                )))
            }
            _ => {
                let sel = self.0.lock().expect("lock").clone();
                daidalos_core_edit::call(command, cx, &sel)
                    .unwrap_or_else(|| Err(CommandError::NotImplemented(command.into())))
            }
        }
    }
}

impl NativePlugin for Edit {}
