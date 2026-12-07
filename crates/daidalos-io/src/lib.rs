//! 入出力 `core.io`。IFC 4.3・LandXML・DXF・glTF と、それをコマンドにするプラグイン。

pub mod cad;
pub mod commands;
pub mod dxf;
pub mod export;
pub mod gltf;
pub mod ifc;
pub mod import;
pub mod landxml;
pub mod pdf;
pub mod rvt;
pub mod step;

pub use commands::{COMMANDS, SheetSet, register, register_shared, register_with_sheets};

use daidalos_core::bevy_ecs::component::Component;
use daidalos_core::{ComponentInfo, Document, bevy_ecs};
use serde::{Deserialize, Serialize};

pub const PLUGIN: &str = "core.io";

/// 読み込んだ IFC の、対応する Kind に変えられなかった形状(全体座標の三角形メッシュ)
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ImportedMesh {
    /// 元の IFC クラス(大文字)
    pub class: String,
    pub positions: Vec<[f64; 3]>,
    pub triangles: Vec<[u32; 3]>,
}

/// このクレートの component を登録する(登録済みなら何もしない)
pub fn register_components(doc: &mut Document) {
    if doc.component_info("ImportedMesh").is_none() {
        doc.register::<ImportedMesh>(ComponentInfo::new("ImportedMesh", PLUGIN))
            .expect("重複は上で除いた");
    }
}
