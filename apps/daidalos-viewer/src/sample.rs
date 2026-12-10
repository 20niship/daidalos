//! 「サンプルを開く」: `<root>/samples.toml` の一覧と、台本(`new`・`cmd`・`select` の行)を実行して開く。
//! コアやドメインは例のデータを参照しない。アプリが実行時にファイルを読む(置き場は samples.toml の `base`)。

use std::path::Path;

use serde::Deserialize;

use crate::App;

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Sample {
    pub id: String,
    pub title: String,
    /// `base` からの相対パスの台本
    #[serde(default)]
    pub script: Option<String>,
    /// 新規プロジェクトの種類(`core.new` の kind)
    #[serde(default)]
    pub new: Option<String>,
}

#[derive(Deserialize)]
struct Index {
    /// 台本の置き場(`root` からの相対)
    #[serde(default)]
    base: String,
    #[serde(default)]
    sample: Vec<Sample>,
}

fn read(root: &Path) -> Option<Index> {
    toml::from_str(&std::fs::read_to_string(root.join("samples.toml")).ok()?).ok()
}

/// `<root>/samples.toml` の一覧。なければ空
pub fn index(root: &Path) -> Vec<Sample> {
    read(root).map(|i| i.sample).unwrap_or_default()
}

/// 台本の `new`・`cmd`・`select` の行だけを取り出す。`$DATA` を含む行(書き出し・生成データの読み込み)と、
/// `base/` で始まるパスは `root` からの絶対パスにする
pub fn script_lines(text: &str, root: &Path, base: &str) -> Vec<String> {
    let abs = format!("\"{}/{base}/", root.display());
    text.lines()
        .map(str::trim)
        .filter(|l| {
            (l.starts_with("new ") || l.starts_with("cmd ") || l.starts_with("select ")) && !l.contains("$DATA")
        })
        .map(|l| l.replace(&format!("\"{base}/"), &abs))
        .collect()
}

impl App {
    /// サンプルを開く。台本の途中で失敗したら、その行を添えて返す
    pub fn open_sample(&mut self, root: &Path, id: &str) -> Result<String, String> {
        let idx = read(root).ok_or_else(|| format!("{}/samples.toml を読めません", root.display()))?;
        let s = idx
            .sample
            .iter()
            .find(|s| s.id == id || s.title == id)
            .ok_or_else(|| format!("サンプル {id} が {}/samples.toml にありません", root.display()))?;
        if let Some(kind) = &s.new {
            self.new_project(kind);
            return Ok(format!("サンプル「{}」を開いた", s.title));
        }
        let path = root
            .join(&idx.base)
            .join(s.script.as_deref().ok_or("script か new が要ります")?);
        let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let lines = script_lines(&text, root, &idx.base);
        // 書き出しや生成データの読み込みを飛ばした結果、それに頼る後ろの行(点群の当てはめなど)は失敗することがある。
        // 失敗した行は飛ばして続け、個数を知らせる。1 行も通らなければ失敗にする
        let mut failed: Vec<String> = Vec::new();
        for (i, l) in lines.iter().enumerate() {
            if let Err(e) = self.run_line(l) {
                failed.push(format!("{} 行目: {e}", i + 1));
            }
        }
        self.last_error = None;
        // 台本の最後の解析(日射など)が専用の図面を残すので、開いた直後は標準の平面図に戻す
        self.sheet_kind = None;
        self.invalidate_plan();
        self.sheet = None;
        if failed.len() == lines.len() {
            return Err(format!(
                "サンプル「{}」を開けません: {}",
                s.title,
                failed.first().cloned().unwrap_or_default()
            ));
        }
        self.title = s.title.clone();
        let note = if failed.is_empty() {
            String::new()
        } else {
            format!("、書き出しなどに頼る {} 操作は飛ばした", failed.len())
        };
        Ok(format!(
            "サンプル「{}」を開いた({} 操作{note})",
            s.title,
            lines.len() - failed.len()
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 台本から_new_と_cmd_だけを取り_data_の行は飛ばしてパスを絶対にする() {
        let t =
            "# コメント\nnew empty\ncmd a {\"p\":\"dir/x/y.csv\"}\nshot a.png\ncmd io.ifc {\"path\":\"$DATA/a.ifc\"}\n";
        let v = script_lines(t, Path::new("/r"), "dir");
        assert_eq!(v, vec!["new empty", "cmd a {\"p\":\"/r/dir/x/y.csv\"}"]);
    }
}
