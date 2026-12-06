//! コマンドパレットの行(egui 非依存)。検索は `daidalos-command` の順位付けをそのまま使う。

use daidalos_command::Context;
use daidalos_contrib::Host;

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub id: String,
    pub title: String,
    pub plugin: String,
    pub key: Option<String>,
    /// 出すワークスペース(`*` は全部)
    pub ws: String,
    /// 使えない理由
    pub disabled: Option<String>,
    pub implemented: bool,
}

pub fn rows(host: &Host, query: &str, cx: &Context, implemented: &dyn Fn(&str) -> bool) -> Vec<Row> {
    let reg = host.registry();
    reg.search(query, cx)
        .into_iter()
        .filter_map(|h| {
            let c = reg.get(&h.id)?;
            Some(Row {
                id: c.id.clone(),
                title: c.title.clone(),
                plugin: c.plugin.clone(),
                key: c.key.clone(),
                ws: c.workspaces.join(", "),
                disabled: h.disabled,
                implemented: implemented(&c.id) || c.tier == daidalos_command::Tier::Python,
            })
        })
        .collect()
}

/// 行の右端に出す状態の文字
pub fn status(r: &Row) -> Option<String> {
    match (&r.disabled, r.implemented) {
        (Some(why), _) => Some(why.clone()),
        (None, false) => Some("未実装".into()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_host;

    #[test]
    fn 全コマンドが検索できる() {
        let host = test_host();
        let r = rows(&host, "", &Context::new("arch"), &|_| false);
        assert_eq!(r.len(), host.registry().len());
        assert!(r.len() > 100);
    }

    #[test]
    fn 未実装は未実装と出る() {
        let host = test_host();
        let r = rows(&host, "arch.wall", &Context::new("arch"), &|id| id == "core.undo");
        let w = r.iter().find(|r| r.id == "arch.wall").unwrap();
        assert_eq!(status(w).as_deref(), Some("未実装"));
    }

    #[test]
    fn 使えないものは理由付きで下位() {
        let host = test_host();
        let r = rows(&host, "断面", &Context::new("struct"), &|_| true);
        let first_disabled = r.iter().position(|r| r.disabled.is_some()).expect("使えないものがある");
        assert!(r[first_disabled..].iter().all(|r| r.disabled.is_some()));
        let s = r.iter().find(|r| r.id == "struct.section").unwrap();
        assert!(status(s).unwrap().contains("梁"));
    }

    #[test]
    fn かな検索とローマ字() {
        let host = test_host();
        let r = rows(&host, "かべ", &Context::new("arch"), &|_| true);
        assert_eq!(r[0].id, "arch.wall");
    }
}
