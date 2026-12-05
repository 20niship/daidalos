//! コマンドの検索。あいまい一致(ID・タイトル・読み・ローマ字読み)と順位付け
//! (ワークスペース一致・選択との一致・最近の利用)。使えないものは理由付きで下位に出す。

use crate::{Context, Registry};

#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub id: String,
    pub score: i32,
    /// 使えないときの理由
    pub disabled: Option<String>,
}

/// `needle` が `hay` に部分列として含まれればスコアを返す(前方一致 > 部分一致 > 飛び飛び)
fn fuzzy(hay: &str, needle: &str) -> Option<i32> {
    if hay.starts_with(needle) {
        return Some(300);
    }
    if hay.contains(needle) {
        return Some(200);
    }
    let mut it = hay.chars().enumerate();
    let mut gaps = 0;
    let mut last = None;
    for n in needle.chars() {
        let (i, _) = it.by_ref().find(|(_, h)| *h == n)?;
        if last.is_some_and(|l| i != l + 1) {
            gaps += 1;
        }
        last = Some(i);
    }
    Some(100 - gaps.min(90))
}

/// カタカナをひらがなに、英字を小文字にする
fn normalize(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'ァ'..='ヶ' => char::from_u32(c as u32 - 0x60).unwrap_or(c),
            c => c.to_ascii_lowercase(),
        })
        .collect()
}

impl Registry {
    /// クエリに合うコマンドを順位順に返す。空のクエリは全件
    pub fn search(&self, query: &str, cx: &Context) -> Vec<Hit> {
        let q = normalize(query.trim());
        let words: Vec<&str> = q.split_whitespace().collect();
        let mut hits: Vec<Hit> = Vec::new();
        for (c, romaji) in self.commands.iter().zip(&self.romaji) {
            let fields = [
                normalize(&c.title),
                normalize(&c.yomi),
                romaji.clone(),
                c.id.to_lowercase(),
                normalize(&c.group),
            ];
            // 空白で区切った語がすべてどこかに合うこと
            let mut score = 0;
            let mut ok = true;
            for w in &words {
                match fields.iter().filter_map(|f| fuzzy(f, w)).max() {
                    Some(s) => score += s,
                    None => {
                        ok = false;
                        break;
                    }
                }
            }
            if !ok {
                continue;
            }
            let disabled = c.enabled(cx).err();
            if c.in_workspace(&cx.workspace) {
                score += if c.workspaces.iter().any(|w| w == "*") { 20 } else { 50 };
            }
            if disabled.is_none() && c.when.as_ref().is_some_and(|w| w.uses_selection()) {
                score += 40;
            }
            if let Some(i) = self.recent.iter().position(|r| *r == c.id) {
                score += 60 - 2 * i as i32;
            }
            hits.push(Hit {
                id: c.id.clone(),
                score,
                disabled,
            });
        }
        hits.sort_by(|a, b| (a.disabled.is_some(), -a.score, &a.id).cmp(&(b.disabled.is_some(), -b.score, &b.id)));
        hits
    }
}
