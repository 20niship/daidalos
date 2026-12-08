//! component の登録情報と、型を消して扱うための関数表。

use std::any::TypeId;
use std::collections::HashMap;

use arrow_array::RecordBatch;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use daidalos_units::Unit;
use serde_json::Value;

use crate::{Data, Result};

/// component の登録情報
#[derive(Clone, Debug, PartialEq)]
pub struct ComponentInfo {
    /// 保存・Python・ChangeSet で使う名前(ドキュメント内で一意)
    pub name: String,
    /// 提供元プラグイン ID(例: `dd.struct`)
    pub plugin: String,
    /// 数値の component の単位(内部は SI)
    pub unit: Option<Unit>,
    /// 既定値
    pub default: Option<Value>,
    /// Python で公開する名前
    pub py_name: String,
    /// 座標を持つ欄(複写・移動・鏡像が汎用に座標を変換する)
    pub coords: Vec<(String, Coord)>,
    /// 他の component から作り直せる導出(複写の対象にしない)
    pub derived: bool,
}

/// 座標の欄の形(平面は xy、空間は xyz。単位は m)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Coord {
    Xy,
    Xyz,
    XyList,
    XyzList,
    /// 点列の列(開口つきの輪郭など)
    XyListList,
    /// z 軸まわりの回転(rad)
    RotZ,
}

impl ComponentInfo {
    pub fn new(name: &str, plugin: &str) -> Self {
        Self {
            name: name.into(),
            plugin: plugin.into(),
            unit: None,
            default: None,
            py_name: name.to_lowercase(),
            coords: Vec::new(),
            derived: false,
        }
    }

    pub fn coords(mut self, fields: &[(&str, Coord)]) -> Self {
        self.coords = fields.iter().map(|(n, c)| (n.to_string(), *c)).collect();
        self
    }

    pub fn derived(mut self) -> Self {
        self.derived = true;
        self
    }

    pub fn unit(mut self, unit: Unit) -> Self {
        self.unit = Some(unit);
        self
    }

    pub fn default_value<T: Data>(mut self, v: &T) -> Self {
        self.default = serde_json::to_value(v).ok();
        self
    }

    pub fn py_name(mut self, name: &str) -> Self {
        self.py_name = name.into();
        self
    }
}

/// 型ごとの操作をまとめた関数表
#[derive(Clone)]
pub(crate) struct Entry {
    pub info: ComponentInfo,
    pub get: fn(&World, Entity) -> Option<Value>,
    pub set: fn(&mut World, Entity, Value) -> Result<()>,
    pub remove: fn(&mut World, Entity),
    pub encode: fn(&World, Entity) -> Option<Vec<u8>>,
    pub decode: fn(&mut World, Entity, &[u8]) -> Result<()>,
    pub copy: fn(&World, Entity, &mut World, Entity),
    pub arrow: fn(&World) -> Result<Option<RecordBatch>>,
}

#[derive(Clone, Default)]
pub(crate) struct Registry {
    pub entries: Vec<Entry>,
    pub by_name: HashMap<String, usize>,
    pub by_type: HashMap<TypeId, usize>,
}

impl Registry {
    pub fn add<T: Data>(&mut self, info: ComponentInfo) -> Result<()> {
        if self.by_name.contains_key(&info.name) || self.by_type.contains_key(&TypeId::of::<T>()) {
            return Err(crate::Error::Duplicate(info.name));
        }
        let i = self.entries.len();
        self.by_name.insert(info.name.clone(), i);
        self.by_type.insert(TypeId::of::<T>(), i);
        self.entries.push(Entry {
            info,
            get: |w, e| w.get::<T>(e).and_then(|c| serde_json::to_value(c).ok()),
            set: |w, e, v| {
                w.entity_mut(e).insert(serde_json::from_value::<T>(v)?);
                Ok(())
            },
            remove: |w, e| {
                w.entity_mut(e).remove::<T>();
            },
            encode: |w, e| w.get::<T>(e).and_then(|c| serde_json::to_vec(c).ok()),
            decode: |w, e, b| {
                w.entity_mut(e).insert(serde_json::from_slice::<T>(b)?);
                Ok(())
            },
            copy: |src, se, dst, de| {
                if let Some(c) = src.get::<T>(se) {
                    dst.entity_mut(de).insert(c.clone());
                }
            },
            arrow: crate::arrow::export::<T>,
        });
        Ok(())
    }

    pub fn get(&self, name: &str) -> Result<&Entry> {
        self.by_name
            .get(name)
            .map(|&i| &self.entries[i])
            .ok_or_else(|| crate::Error::Unregistered(name.into()))
    }

    pub fn name_of<T: 'static>(&self) -> Option<&str> {
        self.by_type
            .get(&TypeId::of::<T>())
            .map(|&i| self.entries[i].info.name.as_str())
    }
}
