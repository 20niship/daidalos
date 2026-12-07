//! Daidalos のコアモデル。外へは bevy の Entity でなく永続の [`ElementId`] だけを見せる。

mod arrow;
pub mod components;
mod document;
pub mod edit;
mod registry;

pub use bevy_ecs;
pub use document::{Change, ChangeSet, Dirty, DocQuery, Document, Op, OpRecord, Proposed, Snapshot, Source, Tx};
pub use registry::{ComponentInfo, Coord};

use bevy_ecs::component::Component;
use serde::{Deserialize, Serialize, de::DeserializeOwned};

/// 要素 ID。ドキュメント内で永続で、削除しても再利用しない
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ElementId(pub u64);

impl std::fmt::Display for ElementId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "#{}", self.0)
    }
}

/// ドキュメントに登録できる component の条件
pub trait Data: Component + Clone + PartialEq + Serialize + DeserializeOwned {}
impl<T: Component + Clone + PartialEq + Serialize + DeserializeOwned> Data for T {}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("要素 {0} がありません")]
    NoElement(ElementId),
    #[error("component {0:?} は登録されていません")]
    Unregistered(String),
    #[error("component {0:?} はすでに登録されています")]
    Duplicate(String),
    #[error("component の変換に失敗しました: {0}")]
    Json(#[from] serde_json::Error),
    #[error("Arrow への変換に失敗しました: {0}")]
    Arrow(String),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;
