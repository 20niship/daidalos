//! ワークスペース(15 個)。プラグインの `contributes.workspaces` から作り、ビューの種類と既定のサイドパネルを決める。

use daidalos_contrib::Host;
use daidalos_viewer::Layout;

/// コアのサイドパネル(アクティビティバーの上側)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SideTab {
    Browser,
    Categories,
    Commands,
    Addins,
}

impl SideTab {
    pub const ALL: [SideTab; 4] = [
        SideTab::Browser,
        SideTab::Categories,
        SideTab::Commands,
        SideTab::Addins,
    ];

    pub fn title(self) -> &'static str {
        match self {
            SideTab::Browser => "プロジェクトブラウザ",
            SideTab::Categories => "表示とカテゴリ",
            SideTab::Commands => "コマンド検索",
            SideTab::Addins => "アドイン",
        }
    }

    pub(crate) fn icon(self) -> &'static str {
        match self {
            SideTab::Browser => "folder",
            SideTab::Categories => "layers",
            SideTab::Commands => "search",
            SideTab::Addins => "puzzle",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Ws {
    pub id: String,
    pub title: String,
    /// ドキュメントタブとタイトルバーに出すビュー名
    pub view: String,
    pub layout: Layout,
    pub panel: SideTab,
}

/// ワークスペースごとのビューの種類。`plan` 系は平面図、`struct` は 3D + 平面図、残りは 3D
pub fn default_layout(id: &str) -> Layout {
    match id {
        "arch" | "mep" | "elec" | "civil" | "qto" | "pc" | "construct" | "factory" | "dev" | "cfd" | "env"
        | "render" | "cam" => Layout::Plan,
        "struct" => Layout::Frame,
        _ => Layout::ThreeD,
    }
}

/// ワークスペースを切り替えたときに開くサイドパネル
pub fn default_panel(id: &str) -> SideTab {
    match id {
        "struct" | "arch" => SideTab::Categories,
        "dev" => SideTab::Commands,
        _ => SideTab::Browser,
    }
}

/// 有効なプラグインのワークスペース(`order` 順)
pub fn list(host: &Host) -> Vec<Ws> {
    host.workspaces()
        .into_iter()
        .map(|w| Ws {
            id: w.id.clone(),
            title: w.title.clone(),
            view: w.view.clone().unwrap_or_else(|| "3D ビュー".into()),
            layout: default_layout(&w.id),
            panel: default_panel(&w.id),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_host;

    #[test]
    fn 十五個のワークスペースが順番どおり() {
        let ws = list(&test_host());
        assert_eq!(ws.len(), 15);
        assert_eq!(ws[0].id, "arch");
        assert_eq!(ws[0].title, "意匠");
        assert_eq!(ws[0].layout, Layout::Plan);
    }

    #[test]
    fn ビューの種類は_3d_平面_分割の_3_通り() {
        let ws = list(&test_host());
        let n = |l: Layout| ws.iter().filter(|w| w.layout == l).count();
        assert!(n(Layout::ThreeD) > 0 && n(Layout::Plan) > 0 && n(Layout::Frame) > 0);
    }
}
