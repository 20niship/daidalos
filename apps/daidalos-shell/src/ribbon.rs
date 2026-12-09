//! リボンの構成(egui 非依存)。`menus`(`at = "ribbon/<ws>/<グループ>"`)とコマンドの `when` から組み立てる。

use daidalos_command::{Command, Context, Tier, kind_label};
use daidalos_contrib::Host;

#[derive(Clone, Debug, PartialEq)]
pub struct Button {
    pub id: String,
    pub title: String,
    pub icon: Option<String>,
    pub large: bool,
    pub tier: Tier,
    /// 使えない理由(when が偽)
    pub disabled: Option<String>,
    pub implemented: bool,
    pub key: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub name: String,
    pub buttons: Vec<Button>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ribbon {
    pub groups: Vec<Group>,
    /// 選択に応じて出る緑のタブ(`修正 | 梁` など)と、その中身
    pub context: Option<(String, Vec<Group>)>,
}

/// 3 つまでのパネルは全部大ボタン。それ以上は先頭の 2 つだけ大きくして、残りを小ボタンにする
pub fn is_large(index: usize, count: usize) -> bool {
    count <= 3 || index < 2
}

fn button(c: &Command, cx: &Context, large: bool, implemented: &dyn Fn(&str) -> bool) -> Button {
    Button {
        id: c.id.clone(),
        title: c.title.clone(),
        icon: c.icon.clone(),
        large,
        tier: c.tier,
        disabled: c.enabled(cx).err(),
        implemented: implemented(&c.id) || c.tier == Tier::Python,
        key: c.key.clone(),
    }
}

fn groups(cmds: Vec<(String, &Command)>, cx: &Context, implemented: &dyn Fn(&str) -> bool) -> Vec<Group> {
    let mut out: Vec<(String, Vec<&Command>)> = Vec::new();
    for (g, c) in cmds {
        match out.iter_mut().find(|(n, _)| *n == g) {
            Some((_, v)) => v.push(c),
            None => out.push((g, vec![c])),
        }
    }
    out.into_iter()
        .map(|(name, v)| {
            let n = v.len();
            Group {
                name,
                buttons: v
                    .into_iter()
                    .enumerate()
                    .map(|(i, c)| button(c, cx, is_large(i, n), implemented))
                    .collect(),
            }
        })
        .collect()
}

/// ツールのコンテキストタブの中身。`items` は (グループ, ID, 名前)
pub fn tool_groups(items: &[(&str, &str, &str)]) -> Vec<Group> {
    let mut out: Vec<Group> = Vec::new();
    for (g, id, title) in items {
        let b = Button {
            id: (*id).into(),
            title: (*title).into(),
            icon: None,
            large: true,
            tier: Tier::Native,
            disabled: None,
            implemented: true,
            key: None,
        };
        match out.iter_mut().find(|x| x.name == *g) {
            Some(x) => x.buttons.push(b),
            None => out.push(Group {
                name: (*g).into(),
                buttons: vec![b],
            }),
        }
    }
    out
}

pub fn build(host: &Host, cx: &Context, implemented: &dyn Fn(&str) -> bool) -> Ribbon {
    let ws = cx.workspace.as_str();
    let reg = host.registry();
    let mut menus: Vec<_> = host.menus().into_iter().map(|(_, m)| m).collect();
    menus.sort_by_key(|m| m.order);
    let mut items = Vec::new();
    for m in menus {
        let mut it = m.at.splitn(3, '/');
        let (Some("ribbon"), Some(w), Some(g)) = (it.next(), it.next(), it.next()) else {
            continue;
        };
        if w != ws && w != "*" {
            continue;
        }
        if let Some(c) = reg.get(&m.command) {
            items.push((g.to_string(), c));
        }
    }
    let ribbon_groups = groups(items, cx, implemented);

    let sel: usize = cx.selection.values().sum();
    let context = if sel == 0 {
        None
    } else {
        let items: Vec<_> = reg
            .iter()
            .filter(|c| c.ctx && c.in_workspace(ws) && c.enabled(cx).is_ok())
            .map(|c| (c.group.clone(), c))
            .collect();
        let kind = cx.selection.iter().max_by_key(|(_, n)| **n).map(|(k, _)| kind_label(k));
        (!items.is_empty()).then(|| {
            (
                format!("修正 | {}", kind.unwrap_or("要素")),
                groups(items, cx, implemented),
            )
        })
    };
    Ribbon {
        groups: ribbon_groups,
        context,
    }
}

/// ラベルを幅 `width`(px)で最大 2 行にする。あふれた分は末尾を「…」にする
pub fn wrap_label(s: &str, width: f32, font: f32) -> Vec<String> {
    let w = |c: char| if c.is_ascii() { font * 0.55 } else { font };
    let mut lines: Vec<String> = vec![String::new()];
    let mut x = 0.0;
    for c in s.chars() {
        if x + w(c) > width {
            if lines.len() == 2 {
                // 2 行目の末尾を「…」に置き換える
                let last = lines.last_mut().expect("2 行ある");
                while last.chars().map(w).sum::<f32>() + w('…') > width {
                    last.pop();
                }
                last.push('…');
                return lines;
            }
            lines.push(String::new());
            x = 0.0;
        }
        if c == ' ' && x == 0.0 {
            continue;
        }
        lines.last_mut().expect("1 行はある").push(c);
        x += w(c);
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_host;

    fn all(_: &str) -> bool {
        true
    }

    #[test]
    fn 意匠のリボンは_menus_のグループ順() {
        let host = test_host();
        let r = build(&host, &Context::new("arch"), &all);
        let names: Vec<_> = r.groups.iter().map(|g| g.name.as_str()).collect();
        assert!(names.contains(&"作成") && names.contains(&"開口"), "{names:?}");
        // どのワークスペースにも出る `ribbon/*/…` も入る
        assert!(names.contains(&"編集"), "{names:?}");
    }

    #[test]
    fn when_が偽なら無効で理由が付く() {
        let host = test_host();
        let r = build(&host, &Context::new("arch"), &all);
        let b = r
            .groups
            .iter()
            .flat_map(|g| &g.buttons)
            .find(|b| b.id == "arch.finish")
            .unwrap();
        assert!(
            b.disabled.as_deref().is_some_and(|s| s.contains("壁")),
            "{:?}",
            b.disabled
        );
        let r = build(&host, &Context::new("arch").select("Wall", 1), &all);
        let b = r
            .groups
            .iter()
            .flat_map(|g| &g.buttons)
            .find(|b| b.id == "arch.finish")
            .unwrap();
        assert_eq!(b.disabled, None);
    }

    #[test]
    fn 梁を選ぶとコンテキストタブが出る() {
        let host = test_host();
        assert!(build(&host, &Context::new("struct"), &all).context.is_none());
        let r = build(&host, &Context::new("struct").select("Beam", 2), &all);
        let (title, groups) = r.context.expect("出る");
        assert_eq!(title, "修正 | 梁");
        assert!(groups.iter().flat_map(|g| &g.buttons).any(|b| b.id == "struct.section"));
    }

    #[test]
    fn 全_15_ワークスペースにリボンがある() {
        let host = test_host();
        let ws = crate::workspace::list(&host);
        assert_eq!(ws.len(), 15);
        for w in ws {
            let r = build(&host, &Context::new(&w.id), &all);
            assert!(!r.groups.is_empty(), "{} のリボンが空", w.id);
        }
    }

    #[test]
    fn 大小ボタンの割り当て() {
        assert!((0..3).all(|i| is_large(i, 3)));
        assert_eq!(
            (0..5).map(|i| is_large(i, 5)).collect::<Vec<_>>(),
            [true, true, false, false, false]
        );
    }

    #[test]
    fn ラベルは_72px_で_2_行まで_あふれは省略() {
        assert_eq!(wrap_label("壁", 72.0, 11.0), ["壁"]);
        let l = wrap_label("ドア / シャッター", 72.0, 11.0);
        assert!(l.len() <= 2 && !l[0].is_empty(), "{l:?}");
        let l = wrap_label("とても長い名前のコマンドがここに入ってしまった場合", 72.0, 11.0);
        assert_eq!(l.len(), 2);
        assert!(l[1].ends_with('…'));
    }
}
