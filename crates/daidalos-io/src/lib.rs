//! 入出力 `core.io`。IFC 4.3・LandXML・DXF・glTF と、それをコマンドにするプラグイン。

pub mod bcf;
pub mod cad;
mod cad_cmd;
pub mod cadent;
pub mod cadplane;
pub mod cadplot;
pub mod cadprops;
pub mod cadtext;
pub mod commands;
pub mod dxf;
pub mod export;
pub mod gltf;
pub mod ifc;
pub mod import;
pub mod landxml;
pub mod link;
mod link_cmd;
pub mod pdf;
pub mod preset;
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

/// IFC での書き出し先クラス(`IFCPIPEFITTING` など)と PredefinedType。ドメインが要素に付けると、書き出しでこのクラスになる。
/// 読み込みでも継手・弁などのクラスと PredefinedType をここに残すので、再書き出しで失われない
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct IfcType {
    /// 大文字のクラス名
    pub class: String,
    pub predefined: String,
}

/// IFC の `Pset_Daidalos` に `Prop_` 付きで書く文字列属性(ライン番号・呼び径・継手の曲がり角など)
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct IfcProps(pub std::collections::BTreeMap<String, String>);

/// このクレートの component を登録する(登録済みなら何もしない)
pub fn register_components(doc: &mut Document) {
    if doc.component_info("ImportedMesh").is_none() {
        doc.register::<ImportedMesh>(ComponentInfo::new("ImportedMesh", PLUGIN))
            .expect("重複は上で除いた");
    }
    if doc.component_info("Link").is_none() {
        let c = |n: &str| ComponentInfo::new(n, PLUGIN);
        doc.register::<link::Link>(c("Link")).expect("重複は上で除いた");
        doc.register::<link::LinkOf>(c("LinkOf")).expect("重複は上で除いた");
        doc.register::<link::LinkLines>(c("LinkLines"))
            .expect("重複は上で除いた");
        doc.register::<link::GeoRef>(c("GeoRef")).expect("重複は上で除いた");
    }
    cadent::register(doc);
    cadplane::register(doc);
    if doc.component_info("IssueBook").is_none() {
        doc.register::<bcf::IssueBook>(ComponentInfo::new("IssueBook", PLUGIN))
            .expect("重複は上で除いた");
    }
    if doc.component_info("IfcType").is_none() {
        doc.register::<IfcType>(ComponentInfo::new("IfcType", PLUGIN))
            .expect("重複は上で除いた");
        doc.register::<IfcProps>(ComponentInfo::new("IfcProps", PLUGIN))
            .expect("重複は上で除いた");
    }
}

/// [`spec`] が読む component
pub const GEOM_INPUTS: [&str; 1] = ["ImportedMesh"];

/// 読み込んだ IFC の形状(対応する Kind に変えられなかったもの・継手・弁など)を、そのまま三角形メッシュで表示する
pub fn spec(doc: &Document, id: daidalos_core::ElementId) -> Option<daidalos_geom::Spec> {
    let m = doc.get::<ImportedMesh>(id)?;
    (!m.triangles.is_empty()).then(|| {
        daidalos_geom::Spec::Tri(daidalos_geom::Mesh {
            positions: m.positions.clone(),
            triangles: m.triangles.clone(),
        })
    })
}
