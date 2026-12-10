//! ギズモの移動・回転コマンドと連鎖選択の解決(宣言は `[[contributes.move_handlers]]` / `[[contributes.select_expanders]]`)。

use crate::manifest::{MoveHandlerDef, SelectExpanderDef};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Move,
    Rotate,
}

impl Op {
    pub fn default_command(self) -> &'static str {
        match self {
            Op::Move => "core.move",
            Op::Rotate => "core.rotate",
        }
    }
}

/// 選択の各要素の名前(種類名と、持っている component 名)から、呼ぶコマンドを決める。
/// 宣言のある種類を含むなら、その最初のハンドラで選択全体を 1 回で動かす。無ければ既定の `core.move` / `core.rotate`。
/// ハンドラに `rotate` がなければ回転は既定にする
pub fn resolve(handlers: &[&MoveHandlerDef], tags: &[Vec<String>], op: Op) -> String {
    let found = tags
        .iter()
        .find_map(|t| handlers.iter().find(|h| h.kind.iter().any(|k| t.contains(k))));
    match (found, op) {
        (Some(h), Op::Move) => h.r#move.clone(),
        (Some(MoveHandlerDef { rotate: Some(r), .. }), Op::Rotate) => r.clone(),
        _ => op.default_command().into(),
    }
}

/// 選択の要素に合う連鎖選択の宣言
pub fn expander_for<'a>(expanders: &[&'a SelectExpanderDef], tags: &[String]) -> Option<&'a SelectExpanderDef> {
    expanders
        .iter()
        .copied()
        .find(|e| e.kind.iter().any(|k| tags.contains(k)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn h(kind: &[&str], mv: &str, rot: Option<&str>) -> MoveHandlerDef {
        MoveHandlerDef {
            kind: kind.iter().map(|s| s.to_string()).collect(),
            r#move: mv.into(),
            rotate: rot.map(String::from),
        }
    }

    fn t(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn 宣言がなければ既定のコマンド() {
        assert_eq!(resolve(&[], &[t(&["Wall"])], Op::Move), "core.move");
        assert_eq!(resolve(&[], &[t(&["Wall"])], Op::Rotate), "core.rotate");
    }

    #[test]
    fn 宣言した種類はそのハンドラ_rotate_がなければ既定() {
        let pipe = h(&["Pipe", "Duct"], "mep.move", None);
        let hs = [&pipe];
        assert_eq!(resolve(&hs, &[t(&["Pipe"])], Op::Move), "mep.move");
        assert_eq!(resolve(&hs, &[t(&["Duct"])], Op::Rotate), "core.rotate");
        let with = h(&["Pipe"], "mep.move", Some("mep.rotate"));
        assert_eq!(resolve(&[&with], &[t(&["Pipe"])], Op::Rotate), "mep.rotate");
    }

    #[test]
    fn 種類が混ざるときは連動を持つ種類のハンドラを優先() {
        let pipe = h(&["Pipe"], "mep.move", None);
        let tags = [t(&["Wall"]), t(&["Pipe"]), t(&["Column"])];
        assert_eq!(resolve(&[&pipe], &tags, Op::Move), "mep.move");
        assert_eq!(resolve(&[&pipe], &tags[..1], Op::Move), "core.move");
    }

    #[test]
    fn component_名でも解決できる() {
        let part = h(&["Part"], "mech.move", Some("mech.rotate"));
        assert_eq!(resolve(&[&part], &[t(&["Part"])], Op::Move), "mech.move");
    }

    #[test]
    fn 連鎖選択の宣言を種類で引く() {
        let e = SelectExpanderDef {
            kind: t(&["Pipe"]),
            command: "mep.select.connected".into(),
            title: String::new(),
        };
        assert!(expander_for(&[&e], &t(&["Pipe"])).is_some());
        assert!(expander_for(&[&e], &t(&["Wall"])).is_none());
    }

    #[test]
    fn plugin_toml_の宣言は_kind_が文字列でも配列でも読める() {
        let m: crate::manifest::Contributes = toml::from_str(
            "[[move_handlers]]\nkind = \"Pipe\"\nmove = \"mep.move\"\n[[move_handlers]]\nkind = [\"A\", \"B\"]\nmove = \"x.move\"\nrotate = \"x.rot\"\n[[select_expanders]]\nkind = \"Pipe\"\ncommand = \"mep.select.connected\"\n",
        )
        .unwrap();
        assert_eq!(m.move_handlers[0].kind, ["Pipe"]);
        assert_eq!(m.move_handlers[1].kind, ["A", "B"]);
        assert_eq!(m.select_expanders[0].command, "mep.select.connected");
    }
}
