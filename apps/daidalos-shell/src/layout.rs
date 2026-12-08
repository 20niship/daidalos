//! シェルのレイアウト寸法(egui 非依存)。境界ドラッグで変えた幅・高さを設定ファイルに残す。

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// アクティビティバーの幅(固定)
pub const ACTIVITY: f32 = 44.0;

/// 各領域の大きさ(論理ピクセル)
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Layout {
    pub side: f32,
    pub right: f32,
    pub bottom: f32,
}

impl Default for Layout {
    fn default() -> Self {
        Layout {
            side: 252.0,
            right: 296.0,
            bottom: 216.0,
        }
    }
}

/// 境界ドラッグで動かせる範囲 (下限, 上限)
pub const SIDE_RANGE: (f32, f32) = (160.0, 480.0);
pub const RIGHT_RANGE: (f32, f32) = (200.0, 560.0);
pub const BOTTOM_RANGE: (f32, f32) = (80.0, 600.0);

impl Layout {
    /// 範囲外・NaN は範囲に収める(壊れた設定ファイルで画面が潰れないように)
    pub fn clamped(self) -> Layout {
        let c = |v: f32, (lo, hi): (f32, f32), d: f32| if v.is_finite() { v.clamp(lo, hi) } else { d };
        let d = Layout::default();
        Layout {
            side: c(self.side, SIDE_RANGE, d.side),
            right: c(self.right, RIGHT_RANGE, d.right),
            bottom: c(self.bottom, BOTTOM_RANGE, d.bottom),
        }
    }
}

/// 設定ファイルの中身(レイアウト寸法とテーマ名)
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub layout: Layout,
    pub theme: String,
    /// クイックアクセスに足したコマンド ID(取り消し・やり直しの後ろに並ぶ)
    pub favorites: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            layout: Layout::default(),
            theme: "dark".into(),
            favorites: Vec::new(),
        }
    }
}

impl Settings {
    /// 読めない・壊れているときは既定値
    pub fn load(path: &Path) -> Settings {
        let mut s = std::fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str::<Settings>(&s).ok())
            .unwrap_or_default();
        s.layout = s.layout.clamped();
        s
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, serde_json::to_string_pretty(self).expect("直列化できる"))
    }
}

/// 設定ディレクトリ。`DAIDALOS_CONFIG_DIR`、なければ `$XDG_CONFIG_HOME` か `~/.config` の下の `daidalos`
pub fn config_dir() -> PathBuf {
    let var = |k: &str| std::env::var_os(k).map(PathBuf::from);
    var("DAIDALOS_CONFIG_DIR")
        .or_else(|| var("XDG_CONFIG_HOME").map(|d| d.join("daidalos")))
        .or_else(|| {
            var("HOME")
                .or_else(|| var("USERPROFILE"))
                .map(|d| d.join(".config/daidalos"))
        })
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn settings_path() -> PathBuf {
    config_dir().join("settings.json")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("daidalos-desktop-{}-{name}", std::process::id()))
    }

    #[test]
    fn 既定値はモックの寸法() {
        let l = Layout::default();
        assert_eq!((ACTIVITY, l.side, l.right, l.bottom), (44.0, 252.0, 296.0, 216.0));
    }

    #[test]
    fn 保存して読み戻せる() {
        let p = tmp("roundtrip").join("sub/settings.json");
        let l = Settings {
            layout: Layout {
                side: 300.0,
                right: 350.5,
                bottom: 120.0,
            },
            theme: "light".into(),
            favorites: vec!["core.save".into()],
        };
        l.save(&p).unwrap();
        assert_eq!(Settings::load(&p), l);
        std::fs::remove_dir_all(p.parent().unwrap().parent().unwrap()).unwrap();
    }

    #[test]
    fn ファイルがない・壊れているなら既定値() {
        let p = tmp("broken.json");
        assert_eq!(Settings::load(&p), Settings::default());
        std::fs::write(&p, "{ not json").unwrap();
        assert_eq!(Settings::load(&p), Settings::default());
        std::fs::remove_file(&p).unwrap();
    }

    #[test]
    fn 一部の項目だけでも読め_範囲外は収める() {
        let p = tmp("partial.json");
        std::fs::write(&p, r#"{ "layout": { "side": 9999, "bottom": 1 } }"#).unwrap();
        let s = Settings::load(&p);
        assert_eq!(s.layout.side, SIDE_RANGE.1);
        assert_eq!(s.layout.bottom, BOTTOM_RANGE.0);
        assert_eq!(s.layout.right, Layout::default().right);
        assert_eq!(s.theme, "dark");
        std::fs::remove_file(&p).unwrap();
    }

    #[test]
    fn nan_は既定値に戻す() {
        let l = Layout {
            side: f32::NAN,
            right: f32::INFINITY,
            bottom: 200.0,
        }
        .clamped();
        assert_eq!((l.side, l.right, l.bottom), (252.0, 296.0, 200.0));
    }
}
