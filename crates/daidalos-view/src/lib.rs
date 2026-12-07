//! ビュー: カメラ・選択・断面ボックス・表示/非表示・カテゴリ・ビュー定義と、2D 図面(平面図)。GPU には触らない。

pub mod camera;
pub mod drawing;
pub mod pdf;
pub mod plan;

use std::collections::BTreeSet;

use daidalos_core::bevy_ecs::component::Component;
use daidalos_core::components::{Category, Name};
use daidalos_core::{ComponentInfo, Document, ElementId, Op, Source, bevy_ecs};
use daidalos_geom::Aabb;
use serde::{Deserialize, Serialize};

pub use camera::{Camera, Frustum, Preset};
pub use drawing::{Anchor, Drawing, Item, Shape};

/// 表示スタイル(キー 1〜5)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Style {
    #[default]
    Shaded,
    ShadedEdges,
    Wireframe,
    HiddenLine,
    XRay,
}

impl Style {
    pub const ALL: [Style; 5] = [
        Style::Shaded,
        Style::ShadedEdges,
        Style::Wireframe,
        Style::HiddenLine,
        Style::XRay,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Style::Shaded => "シェーディング",
            Style::ShadedEdges => "シェーディング + エッジ",
            Style::Wireframe => "ワイヤフレーム",
            Style::HiddenLine => "隠線",
            Style::XRay => "半透明",
        }
    }
}

/// 1 つのビューの見え方。選択は 3D と 2D で共有する
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ViewState {
    pub camera: Camera,
    pub style: Style,
    /// 選択(選んだ順)
    pub selection: Vec<ElementId>,
    /// 一時非表示
    pub hidden: BTreeSet<ElementId>,
    /// 選択要素だけ表示(`core.isolate`)
    pub isolated: Option<BTreeSet<ElementId>>,
    pub hidden_categories: BTreeSet<String>,
    /// 断面ボックス(`core.section`)。箱の外は描かない
    pub section: Option<Aabb>,
}

impl ViewState {
    /// クリックで選ぶ。`add` なら追加(選択済みなら外す)、何もない所なら(追加でなければ)解除
    pub fn click(&mut self, id: Option<ElementId>, add: bool) {
        match (id, add) {
            (Some(id), true) => {
                if let Some(i) = self.selection.iter().position(|s| *s == id) {
                    self.selection.remove(i);
                } else {
                    self.selection.push(id);
                }
            }
            (Some(id), false) => self.selection = vec![id],
            (None, true) => {}
            (None, false) => self.selection.clear(),
        }
    }

    pub fn is_selected(&self, id: ElementId) -> bool {
        self.selection.contains(&id)
    }

    /// 選択要素だけ表示する。表示中なら元に戻す
    pub fn toggle_isolate(&mut self) {
        self.isolated = match self.isolated {
            Some(_) => None,
            None if self.selection.is_empty() => None,
            None => Some(self.selection.iter().copied().collect()),
        };
    }

    pub fn hide_selection(&mut self) {
        self.hidden.extend(self.selection.drain(..));
    }

    pub fn toggle_category(&mut self, c: &str) {
        if !self.hidden_categories.remove(c) {
            self.hidden_categories.insert(c.into());
        }
    }

    /// 断面ボックスの切り替え。既定は全体から東側 1/4 と上側 4 割をはがした箱
    pub fn toggle_section(&mut self, model: &Aabb) {
        self.section = match self.section {
            Some(_) => None,
            None => {
                let mut b = model.inflate(0.01);
                b.max[0] = model.min[0] + (model.max[0] - model.min[0]) * 0.75;
                b.max[2] = model.min[2] + (model.max[2] - model.min[2]) * 0.6;
                Some(b)
            }
        };
    }

    /// 要素を描くか(カテゴリ・一時非表示・選択要素だけ表示)
    pub fn visible(&self, id: ElementId, category: Option<&str>) -> bool {
        !self.hidden.contains(&id)
            && self.isolated.as_ref().is_none_or(|s| s.contains(&id))
            && category.is_none_or(|c| !self.hidden_categories.contains(c))
    }

    /// 外接箱が断面ボックスで全部切り取られるか
    pub fn clipped(&self, b: &Aabb) -> bool {
        self.section.is_some_and(|s| !s.intersects(b))
    }

    pub fn to_def(&self, kind: ViewKind, scale: u32) -> ViewDef {
        ViewDef {
            kind,
            camera: self.camera,
            section: self.section,
            style: self.style,
            hidden_categories: self.hidden_categories.iter().cloned().collect(),
            scale,
        }
    }

    pub fn apply_def(&mut self, d: &ViewDef) {
        self.camera = d.camera;
        self.section = d.section;
        self.style = d.style;
        self.hidden_categories = d.hidden_categories.iter().cloned().collect();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum ViewKind {
    ThreeD,
    /// 平面図。レベルの高さ(m)
    Plan {
        elevation: f64,
    },
    /// 断面図。切断線の始点・終点(平面、m)
    Section {
        a: [f64; 2],
        b: [f64; 2],
    },
}

/// ドキュメントに保存するビュー定義(種類・カメラ・切断・表示スタイル・カテゴリ・縮尺)
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ViewDef {
    pub kind: ViewKind,
    pub camera: Camera,
    pub section: Option<Aabb>,
    pub style: Style,
    pub hidden_categories: Vec<String>,
    /// 縮尺の分母(1 : 200 なら 200)
    pub scale: u32,
}

pub const PLUGIN: &str = "core.view";

pub fn register(doc: &mut Document) {
    if doc.component_info("ViewDef").is_none() {
        doc.register::<ViewDef>(ComponentInfo::new("ViewDef", PLUGIN))
            .expect("ViewDef は 1 回だけ登録する");
    }
}

/// ビューを名前付きの要素として保存する(1 つの Undo)
// ponytail: コマンドの Exec に要素の生成がないので Tx を直接使う。Exec に spawn が入ったら `core.view.save` にする
pub fn save_view(doc: &mut Document, name: &str, def: ViewDef) -> ElementId {
    register(doc);
    let mut tx = doc.begin("ビューを保存");
    let id = tx.spawn();
    tx.set(id, Name(name.into())).expect("Name は core");
    tx.set(id, Category("ビュー".into())).expect("Category は core");
    tx.set(id, def).expect("登録済み");
    tx.commit(Op::new("core.view.save", Source::Ui));
    id
}

/// 保存されたビュー(ID 順)
pub fn views(doc: &Document) -> Vec<(ElementId, String, ViewDef)> {
    if doc.component_info("ViewDef").is_none() {
        return Vec::new();
    }
    let mut v: Vec<_> = doc
        .query::<(&ElementId, &Name, &ViewDef)>()
        .iter()
        .map(|(id, n, d)| (*id, n.0.clone(), d.clone()))
        .collect();
    v.sort_by_key(|x| x.0);
    v
}

/// sRGB の 0xRRGGBB を 0〜1 の RGBA に
pub fn rgb(hex: u32) -> [f32; 4] {
    let c = |s: u32| ((hex >> s) & 255) as f32 / 255.0;
    [c(16), c(8), c(0), 1.0]
}

/// カテゴリの表示色(`docs/mock/factory-3d.html` と同じ)
pub fn category_color(c: &str) -> [f32; 4] {
    rgb(match c {
        "構造柱" => 0x9aa7b4,
        "構造フレーム" => 0xb3bdc7,
        "外壁" => 0xd9dcd5,
        "屋根" => 0x8c99a6,
        "床" => 0xc4c8cc,
        "窓" => 0x7fb2d6,
        "生産設備" => 0x4f86c6,
        "配管" => 0xd08b3a,
        "ダクト" => 0x5aa57b,
        "給水管" => 0x3b7fd0,
        "給湯管" => 0xd9553f,
        "排水管" => 0x7d7f86,
        "冷媒管" => 0xb78ad6,
        "配筋" => 0xc4472b,
        "アンカーボルト" => 0xe0a21b,
        "基礎" => 0xb8b6ae,
        "地盤" => 0x8f7b5c,
        "砕石" => 0x9d9d98,
        "捨てコン" => 0xcfcdc4,
        "衛生器具" => 0xeef2f5,
        "空調機器" => 0x9ec6e6,
        "給湯機器" => 0xe5ece8,
        "内壁" => 0xe8e4d8,
        "バルコニー" => 0xc9ccd0,
        "階段" => 0xb08a5a,
        "外構" => 0xb9bdb0,
        "敷地" => 0x9aa88a,
        "塀" => 0xcfc9bd,
        "手すり" => 0x6b7681,
        "土台" => 0xb68a54,
        "管柱" => 0xc9a26a,
        "通し柱" => 0xc9a26a,
        "胴差" => 0xd0aa6f,
        "床梁" => 0xd0aa6f,
        "桁" => 0xd0aa6f,
        "小屋梁" => 0xd0aa6f,
        "小屋束" => 0xc9a26a,
        "棟木" => 0xd0aa6f,
        "母屋" => 0xd0aa6f,
        "垂木" => 0xddb985,
        "コンセント" => 0xf0c040,
        "照明" => 0xf5e08a,
        "スイッチ" => 0xb0b8c0,
        "分電盤" => 0x6f7d8c,
        "ドア" => 0x6d7884,
        // プラント(蒸留ユニット)
        "蒸留塔" => 0x8fa4bd,
        "反応器" => 0x7fa68e,
        "タンク" => 0xcfd3d8,
        "熱交換器" => 0xc08f5f,
        "ドラム" => 0x9d93bd,
        "ノズル" => 0xc9a24a,
        "弁" => 0xc0392b,
        "プロセス配管" => 0xd08b3a,
        "配管サポート" => 0x7a8794,
        "グレーチング" => 0xb9bec4,
        "手摺" => 0xe0b23a,
        "梯子" => 0xd6a52f,
        "ケーブルラック" => 0xe0b04a,
        "計装" => 0xd23f3f,
        "電気盤" => 0x4fa36b,
        "電気室" => 0xdfe1da,
        "防油堤" => 0xb4b8be,
        _ => 0xa0a8b0,
    })
}

/// 選択の色
pub const SELECTED: u32 = 0xf0a040;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn click_shift_esc() {
        let mut v = ViewState::default();
        let (a, b) = (ElementId(1), ElementId(2));
        v.click(Some(a), false);
        v.click(Some(b), true);
        assert_eq!(v.selection, [a, b]);
        v.click(Some(a), true);
        assert_eq!(v.selection, [b]);
        v.click(Some(a), false);
        assert_eq!(v.selection, [a]);
        v.click(None, false);
        assert!(v.selection.is_empty());
    }

    #[test]
    fn isolate_hide_category() {
        let mut v = ViewState::default();
        let (a, b) = (ElementId(1), ElementId(2));
        v.click(Some(a), false);
        v.toggle_isolate();
        assert!(v.visible(a, None) && !v.visible(b, None));
        v.toggle_isolate();
        assert!(v.visible(b, None));
        v.toggle_category("外壁");
        assert!(!v.visible(b, Some("外壁")) && v.visible(b, Some("構造柱")));
        v.hide_selection();
        assert!(!v.visible(a, None) && v.selection.is_empty());
    }

    #[test]
    fn saved_view_survives_store() {
        let mut doc = daidalos_testkit::factory2();
        let mut v = ViewState {
            style: Style::HiddenLine,
            ..Default::default()
        };
        v.toggle_category("外壁");
        let def = v.to_def(ViewKind::Plan { elevation: 0.0 }, 200);
        let id = save_view(&mut doc, "平面図: 1FL", def.clone());
        let path = std::env::temp_dir().join(format!("daidalos-view-{}.dai", std::process::id()));
        daidalos_store::Store::create(&path).unwrap().save(&mut doc).unwrap();
        let mut back = Document::new();
        daidalos_testkit::register(&mut back);
        register(&mut back);
        daidalos_store::Store::open(&path).unwrap().load(&mut back).unwrap();
        assert_eq!(views(&back), vec![(id, "平面図: 1FL".to_string(), def)]);
        // 保存は 1 つの Undo
        assert!(doc.undo());
        assert!(views(&doc).is_empty());
        let _ = std::fs::remove_file(&path);
    }
}
