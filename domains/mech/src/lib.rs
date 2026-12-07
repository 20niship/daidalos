//! 機械設計 `dd.mech`: 部品(`Part`、`.dpt`)のフィーチャツリーを、SolidCore(段 C)の B-rep 操作で作る。
//! スケッチの拘束、パラメータ変更での差分再計算、三面図、STEP 書き出しを持つ。

mod build;
mod cmd;
mod expr;
mod part;
mod sketch;
mod view;

use std::sync::Arc;

use daidalos_core::{Document, ElementId};
use daidalos_geom::Spec;

pub use build::{Built, HoleInfo, SolvedSketch, Step, build};
pub use cmd::{COMMANDS, Mech, part_of, summary};
pub use expr::{Params, eval};
pub use part::{Feat, Feature, GEOM_INPUTS, PLUGIN, Param, Part, feature_names, register, template};
pub use sketch::{Con, Ent, Region, Seg, Sketch, area, inside, poly};
pub use view::{drawing, panel, side_panel};

/// 材料の密度(g/cm³)。名前が合わなければアルミ
pub fn density(material: &str) -> f64 {
    match material {
        "S45C" | "SS400" => 7.85,
        "SUS304" => 7.93,
        "C1100" => 8.9,
        _ => 2.7,
    }
}

pub fn mass_g(material: &str, volume_mm3: f64) -> f64 {
    volume_mm3 / 1000.0 * density(material)
}

/// 形状の作り方(部品 → B-rep のメッシュ)
pub fn spec(doc: &Document, id: ElementId) -> Option<Spec> {
    let part = doc.get::<Part>(id)?;
    let b = build(part);
    b.body.as_ref()?;
    Some(Spec::Mesh {
        key: b.key,
        mesh: Arc::clone(&b.mesh),
    })
}
