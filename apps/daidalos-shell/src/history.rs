//! 操作履歴。GUI で実行したコマンドを examples の台本と同じ `cmd <id> <JSON>` の形で書き出し、`App::run_line` で再生できる。

use serde_json::Value;

/// 履歴 1 件の台本の行
pub fn line(id: &str, args: &Value) -> String {
    if args.is_null() {
        format!("cmd {id}")
    } else {
        format!("cmd {id} {args}")
    }
}

/// 履歴全体の台本(1 行 1 コマンド)
pub fn script(history: &[(String, Value)]) -> String {
    let mut s = String::from("# daidalos GUI の操作履歴(cmd <id> <JSON> の台本。ファイル・画面の操作は含まない)\n");
    for (id, a) in history
        .iter()
        .filter(|(id, _)| !id.starts_with("core.save") && !id.starts_with("core.open"))
    {
        s.push_str(&line(id, a));
        s.push('\n');
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn history_script_replays_in_the_viewer() {
        let h = vec![
            ("core.new".to_string(), json!({"kind": "arch"})),
            (
                "arch.wall".to_string(),
                json!({"x0": 0.0, "y0": 0.0, "x1": 4.0, "y1": 0.0, "snap": false}),
            ),
            ("core.save".to_string(), json!({"path": "/tmp/x.dai"})),
        ];
        let text = script(&h);
        assert_eq!(text.lines().filter(|l| l.starts_with("cmd")).count(), 2);
        let mut app = daidalos_viewer::App::dummy(0, (800, 600));
        for l in text.lines().filter(|l| l.starts_with("cmd")) {
            app.run_line(l).unwrap();
        }
        assert_eq!(app.candidates("Wall").len(), 1);
    }
}
