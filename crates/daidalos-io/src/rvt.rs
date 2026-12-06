//! Revit ファイル(.rvt / .rfa)の点検。メタデータ・ストリーム・プレビューの有無だけを読む。
//! 建築要素の形状は読み込まない(Revit の IFC 書き出しを使う)。

use rvt::RevitFile;
use serde::Serialize;

#[derive(Debug, Default, Serialize)]
pub struct RvtInfo {
    pub file_size: u64,
    /// Revit のリリース年
    pub version: u32,
    pub build: Option<String>,
    pub original_path: Option<String>,
    pub guid: Option<String>,
    pub locale: Option<String>,
    pub title: Option<String>,
    pub omniclass: Option<String>,
    pub streams: usize,
    /// 必須ストリームのうち無いもの(空なら Revit のファイルの構造をしている)
    pub missing_streams: Vec<String>,
    pub has_preview: bool,
    /// スキーマのクラス名の数(読めたとき)
    pub classes: Option<usize>,
    /// 読めなかった部分とその理由
    pub warnings: Vec<String>,
}

pub fn inspect_rvt(bytes: Vec<u8>) -> Result<RvtInfo, String> {
    let file_size = bytes.len() as u64;
    let mut f = RevitFile::open_bytes(bytes).map_err(|e| e.to_string())?;
    let mut info = RvtInfo {
        file_size,
        streams: f.stream_names().len(),
        missing_streams: f.missing_required_streams().iter().map(|s| s.to_string()).collect(),
        ..Default::default()
    };
    match f.basic_file_info() {
        Ok(b) => {
            info.version = b.version;
            info.build = b.build;
            info.original_path = b.original_path;
            info.guid = b.guid;
            info.locale = b.locale;
        }
        Err(e) => info.warnings.push(format!("BasicFileInfo を読めません: {e}")),
    }
    match f.document_atom() {
        Ok(Some(a)) => {
            info.title = a.title;
            info.omniclass = a.omniclass;
        }
        Ok(None) => {}
        Err(e) => info.warnings.push(format!("プロジェクト情報を読めません: {e}")),
    }
    info.has_preview = f.preview_png().is_ok();
    match f.class_names() {
        Ok(c) => info.classes = Some(c.len()),
        Err(e) => info.warnings.push(format!("スキーマを読めません: {e}")),
    }
    Ok(info)
}

impl RvtInfo {
    pub fn summary(&self) -> String {
        let mut s = format!(
            "Revit {} のファイル({} バイト、ストリーム {})",
            self.version, self.file_size, self.streams
        );
        for (k, v) in [
            ("ビルド", &self.build),
            ("元のパス", &self.original_path),
            ("GUID", &self.guid),
            ("言語", &self.locale),
            ("題名", &self.title),
        ] {
            if let Some(v) = v {
                s += &format!("、{k}: {v}");
            }
        }
        if let Some(c) = self.classes {
            s += &format!("、スキーマのクラス {c}");
        }
        s += if self.has_preview {
            "、プレビューあり"
        } else {
            "、プレビューなし"
        };
        if !self.missing_streams.is_empty() {
            s += &format!("。必須ストリームが無い: {:?}", self.missing_streams);
        }
        s += "。形状は読み込みません(BIM 要素は Revit の IFC 書き出しを使ってください)";
        if !self.warnings.is_empty() {
            s += &format!("。警告: {}", self.warnings.join(" / "));
        }
        s
    }
}
