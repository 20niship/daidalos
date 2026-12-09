//! 取込・書出の名前付きプリセット(セットアップ)。IFC・DXF・PDF などで共通。複製・名前変更・削除・JSON での共有ができる。

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Preset {
    pub name: String,
    /// "ifc-export" / "dxf-export" / "import" など、使う場面
    pub kind: String,
    pub values: Value,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Presets {
    pub items: Vec<Preset>,
}

/// 保存先。`DAIDALOS_PRESETS` か `~/.config/daidalos/io-presets.json`
pub fn default_path() -> PathBuf {
    std::env::var_os("DAIDALOS_PRESETS")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            std::env::var_os("HOME")
                .map_or_else(std::env::temp_dir, PathBuf::from)
                .join(".config/daidalos/io-presets.json")
        })
}

impl Presets {
    pub fn load(path: &Path) -> Presets {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        std::fs::write(path, serde_json::to_string_pretty(self).map_err(|e| e.to_string())?)
            .map_err(|e| format!("{}: {e}", path.display()))
    }

    pub fn names(&self, kind: &str) -> Vec<String> {
        self.items
            .iter()
            .filter(|p| p.kind == kind)
            .map(|p| p.name.clone())
            .collect()
    }

    pub fn get(&self, kind: &str, name: &str) -> Option<&Preset> {
        self.items.iter().find(|p| p.kind == kind && p.name == name)
    }

    /// 同じ名前があれば上書き
    pub fn upsert(&mut self, kind: &str, name: &str, values: Value) {
        match self.items.iter_mut().find(|p| p.kind == kind && p.name == name) {
            Some(p) => p.values = values,
            None => self.items.push(Preset {
                name: name.into(),
                kind: kind.into(),
                values,
            }),
        }
    }

    /// 複製(「X のコピー」「X のコピー 2」…)。新しい名前を返す
    pub fn duplicate(&mut self, kind: &str, name: &str) -> Option<String> {
        let values = self.get(kind, name)?.values.clone();
        let mut new = format!("{name} のコピー");
        let mut i = 1;
        while self.get(kind, &new).is_some() {
            i += 1;
            new = format!("{name} のコピー {i}");
        }
        self.upsert(kind, &new, values);
        Some(new)
    }

    pub fn rename(&mut self, kind: &str, from: &str, to: &str) -> Result<(), String> {
        if to.trim().is_empty() || self.get(kind, to).is_some() {
            return Err(format!("名前 {to:?} は使えません(空か、既にあります)"));
        }
        let p = self
            .items
            .iter_mut()
            .find(|p| p.kind == kind && p.name == from)
            .ok_or("プリセットがありません")?;
        p.name = to.into();
        Ok(())
    }

    pub fn delete(&mut self, kind: &str, name: &str) -> bool {
        let n = self.items.len();
        self.items.retain(|p| !(p.kind == kind && p.name == name));
        self.items.len() != n
    }

    /// 共有用の JSON(1 つ)
    pub fn export_one(&self, kind: &str, name: &str) -> Option<String> {
        serde_json::to_string_pretty(self.get(kind, name)?).ok()
    }

    pub fn import_one(&mut self, json: &str) -> Result<String, String> {
        let p: Preset = serde_json::from_str(json).map_err(|e| e.to_string())?;
        let name = p.name.clone();
        self.upsert(&p.kind, &p.name, p.values);
        Ok(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn preset_lifecycle() {
        let mut p = Presets::default();
        p.upsert("ifc-export", "IFC4 RV", json!({"mvd": "rv"}));
        assert_eq!(
            p.duplicate("ifc-export", "IFC4 RV").as_deref(),
            Some("IFC4 RV のコピー")
        );
        assert_eq!(
            p.duplicate("ifc-export", "IFC4 RV").as_deref(),
            Some("IFC4 RV のコピー 2")
        );
        assert!(p.rename("ifc-export", "IFC4 RV のコピー", "IFC4 RV").is_err());
        p.rename("ifc-export", "IFC4 RV のコピー", "DTV").unwrap();
        assert_eq!(p.names("ifc-export").len(), 3);
        assert!(p.names("dxf-export").is_empty());
        let j = p.export_one("ifc-export", "DTV").unwrap();
        assert!(p.delete("ifc-export", "DTV") && !p.delete("ifc-export", "DTV"));
        assert_eq!(p.import_one(&j).unwrap(), "DTV");
        let f = std::env::temp_dir().join(format!("dd-presets-{}.json", std::process::id()));
        p.save(&f).unwrap();
        assert_eq!(Presets::load(&f), p);
        let _ = std::fs::remove_file(f);
    }
}
