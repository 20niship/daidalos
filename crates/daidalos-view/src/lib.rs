//! ビュー: カメラ・選択・断面ボックス・表示/非表示・カテゴリ・ビュー定義と、2D 図面(平面図)。GPU には触らない。

pub mod camera;
pub mod colormap;
pub mod drawing;
pub mod gizmo;
pub mod pdf;
pub mod plan;
pub mod sheet;
pub mod vm;

pub use sheet::{Paper, Sheet, Viewport};
pub use vm::*;

use std::collections::BTreeSet;

use daidalos_core::bevy_ecs::component::Component;
use daidalos_core::components::{Category, Level, Name, System};
use daidalos_core::{ComponentInfo, Document, ElementId, Op, Source, bevy_ecs};
use daidalos_geom::Aabb;
use serde::{Deserialize, Serialize};

pub use camera::{Camera, Frustum, Preset};
pub use colormap::{ColorScale, Palette};
pub use drawing::{Anchor, Drawing, Item, Shape, TextTf};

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

/// 3D に重ねる色つきの線(端点 2 つと色)
pub type Line3 = ([f64; 3], [f64; 3], [f32; 4]);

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
    /// 非表示のフロア(`Level` 要素)。3D も 2D 図面も同じ集合で絞る
    pub hidden_levels: BTreeSet<ElementId>,
    /// 非表示の系統(流体の種類。`System` の名前)
    pub hidden_systems: BTreeSet<String>,
    /// 断面ボックス(`core.section`)。箱の外は描かない
    pub section: Option<Aabb>,
    /// ビューのプロパティ(縮尺・詳細度・VG の上書き・フィルタ・クロップ・ビュー範囲・テンプレート)
    pub ext: ViewExt,
    /// 規則ベースのフィルタで隠れる要素(`vm::eval_filters` が毎回作り直す。保存しない)
    pub filter_hidden: BTreeSet<ElementId>,
    /// 日照の表示(太陽の向きで照らす・影の輪郭・サンパス)。保存しない。`None` は既定の照明
    pub sun: Option<SunView>,
    /// 3D に重ねる色つきの線(変形図・流線など。端点 2 つと色)。保存しない
    pub lines3d: Vec<Line3>,
    /// 3D の平面に置いた CAD 図形の線(`io.cad.plane`)。変形図の `lines3d` とは別に持つ。保存しない
    pub cad3d: Vec<Line3>,
    /// 3D の平面に置いた CAD の文字。平面の向きに沿って描く。保存しない
    pub text3d: Vec<Text3>,
}

/// 3D に描く文字 1 つ。`u` は文字の進む向き、`v` は文字の上向き(どちらも単位ベクトル)
#[derive(Clone, Debug, PartialEq)]
pub struct Text3 {
    pub at: [f64; 3],
    pub u: [f64; 3],
    pub v: [f64; 3],
    /// 文字の高さ(m)
    pub size: f64,
    pub text: String,
    pub anchor: Anchor,
    pub color: [f32; 4],
    pub tf: TextTf,
}

/// 3D の日照表示。向きは東・北・上の単位ベクトル
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SunView {
    pub dir: [f64; 3],
    /// 軌跡(日ごとの単位ベクトル列)
    pub paths: Vec<Vec<[f64; 3]>>,
    pub show_path: bool,
    /// 実時間のシャドウマップで影をつける
    pub shadow: bool,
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

    /// 属性(フロア・系統・カテゴリ)で描くか。3D(`Scene` の添字ごとの表)と 2D(要素ごと)の両方がこれ 1 つで決める
    pub fn visible_attrs(&self, level: Option<ElementId>, system: Option<&str>, category: Option<&str>) -> bool {
        level.is_none_or(|l| !self.hidden_levels.contains(&l))
            && category.is_none_or(|c| !self.ext.detail.hides(c))
            && system.is_none_or(|s| !self.hidden_systems.contains(s))
            && category.is_none_or(|c| !self.hidden_categories.contains(c))
    }

    /// ドキュメントの要素について `visible`(ID 単位)と `visible_attrs` をまとめて見る(2D 用)
    pub fn element_visible(&self, doc: &Document, id: ElementId) -> bool {
        self.visible(id, None)
            && self.visible_attrs(
                doc.get::<Level>(id).map(|l| l.0),
                doc.get::<System>(id).map(|s| s.0.as_str()),
                doc.get::<Category>(id).map(|c| c.0.as_str()),
            )
    }

    /// 属性フィルタが何かかかっているか
    pub fn has_attr_filter(&self) -> bool {
        !self.hidden_levels.is_empty() || !self.hidden_systems.is_empty() || !self.hidden_categories.is_empty()
    }

    /// 1 つの値の表示・非表示を設定する(`core.view.filter`)
    pub fn set_filter(&mut self, kind: FilterKind, name: &str, level: Option<ElementId>, visible: bool) {
        match (kind, level) {
            (FilterKind::Floor, Some(l)) => set_in(&mut self.hidden_levels, l, visible),
            (FilterKind::Floor, None) => {}
            (FilterKind::System, _) => set_in(&mut self.hidden_systems, name.to_string(), visible),
            (FilterKind::Category, _) => set_in(&mut self.hidden_categories, name.to_string(), visible),
        }
    }

    /// その種類のフィルタをすべて解除する
    pub fn show_all(&mut self, kind: FilterKind) {
        match kind {
            FilterKind::Floor => self.hidden_levels.clear(),
            FilterKind::System => self.hidden_systems.clear(),
            FilterKind::Category => self.hidden_categories.clear(),
        }
    }

    /// 指定の 1 つ以外(`all` の中身)を隠す
    pub fn only_floor(&mut self, keep: ElementId, all: impl IntoIterator<Item = ElementId>) {
        self.hidden_levels = all.into_iter().filter(|l| *l != keep).collect();
    }

    pub fn only_system(&mut self, keep: &str, all: impl IntoIterator<Item = String>) {
        self.hidden_systems = all.into_iter().filter(|s| s != keep).collect();
    }

    pub fn only_category(&mut self, keep: &str, all: impl IntoIterator<Item = String>) {
        self.hidden_categories = all.into_iter().filter(|c| c != keep).collect();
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
            && !self.filter_hidden.contains(&id)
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
            scale: self.ext.scale.unwrap_or(scale),
            hidden_levels: self.hidden_levels.iter().copied().collect(),
            hidden_systems: self.hidden_systems.iter().cloned().collect(),
            ext: self.ext.clone(),
        }
    }

    pub fn apply_def(&mut self, d: &ViewDef) {
        self.camera = d.camera;
        self.section = d.section;
        self.style = d.style;
        self.hidden_categories = d.hidden_categories.iter().cloned().collect();
        self.hidden_levels = d.hidden_levels.iter().copied().collect();
        self.hidden_systems = d.hidden_systems.iter().cloned().collect();
        self.ext = d.ext.clone();
        self.ext.scale = Some(d.scale);
    }
}

fn set_in<T: Ord>(s: &mut BTreeSet<T>, v: T, visible: bool) {
    if visible {
        s.remove(&v);
    } else {
        s.insert(v);
    }
}

/// `core.view.filter` の対象
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilterKind {
    Floor,
    System,
    Category,
}

impl FilterKind {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "floor" => Some(Self::Floor),
            "system" => Some(Self::System),
            "category" => Some(Self::Category),
            _ => None,
        }
    }
}

/// フロア(`Kind::Level`)の一覧。高さ順(ID 順で安定)。(要素, 名前, 高さ m)
pub fn floors(doc: &Document) -> Vec<(ElementId, String, f64)> {
    use daidalos_core::components::{Elevation, Kind};
    let mut v: Vec<_> = doc
        .query::<(&ElementId, &Kind, &Name, Option<&Elevation>)>()
        .iter()
        .filter(|(_, k, ..)| **k == Kind::Level)
        .map(|(i, _, n, e)| (*i, n.0.clone(), e.map_or(0.0, |e| e.0)))
        .collect();
    v.sort_by(|a, b| a.2.total_cmp(&b.2).then(a.0.cmp(&b.0)));
    v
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
    /// 天井伏図(レベルの高さ m。天井面の下から見上げる)
    Ceiling {
        elevation: f64,
    },
    /// 立面図。見る方位(度。0 = +y 向きから見る = 北立面)
    Elevation {
        azimuth: f64,
    },
    /// 詳細ビュー(コールアウト)。平面の範囲の 2 隅(m)
    Detail {
        a: [f64; 2],
        b: [f64; 2],
    },
    /// 凡例(モデルを持たない注記用のビュー)
    Legend,
    /// 比較ビュー: 比較(`daidalos-diff`)中の差分図(平面。レベルの高さ m)。比較していないときは空
    Compare {
        elevation: f64,
    },
}

impl ViewKind {
    pub fn label(&self) -> &'static str {
        match self {
            ViewKind::ThreeD => "3D ビュー",
            ViewKind::Plan { .. } => "平面図",
            ViewKind::Section { .. } => "断面図",
            ViewKind::Ceiling { .. } => "天井伏図",
            ViewKind::Elevation { .. } => "立面図",
            ViewKind::Detail { .. } => "詳細ビュー",
            ViewKind::Legend => "凡例",
            ViewKind::Compare { .. } => "比較ビュー",
        }
    }

    /// 平面図の描画(2D の図面)で見るか
    pub fn is_plan(&self) -> bool {
        matches!(
            self,
            ViewKind::Plan { .. } | ViewKind::Ceiling { .. } | ViewKind::Detail { .. }
        )
    }

    /// 平面系のビューの高さ(m)
    pub fn elevation(&self) -> Option<f64> {
        match self {
            ViewKind::Plan { elevation } | ViewKind::Ceiling { elevation } | ViewKind::Compare { elevation } => {
                Some(*elevation)
            }
            _ => None,
        }
    }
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
    /// 以降は後から足した欄。古い保存データには無いので既定値で読む
    #[serde(default)]
    pub hidden_levels: Vec<ElementId>,
    #[serde(default)]
    pub hidden_systems: Vec<String>,
    #[serde(default)]
    pub ext: ViewExt,
}

impl Default for ViewDef {
    fn default() -> Self {
        ViewDef {
            kind: ViewKind::ThreeD,
            camera: Camera::default(),
            section: None,
            style: Style::default(),
            hidden_categories: Vec::new(),
            scale: 100,
            hidden_levels: Vec::new(),
            hidden_systems: Vec::new(),
            ext: ViewExt::default(),
        }
    }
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

/// 流体系統の表示色(3D・左パネル・2D 設備図で共通)。名前から決まる(既知の系統は固定色、未知は名前の hash で色相を決める)
pub fn system_color(name: &str) -> [f32; 4] {
    let known = |k: &str| name.contains(k);
    let hex = if known("冷却水") {
        0x2e9e5b // 緑
    } else if known("圧縮空気") {
        0x17a2b8 // 青緑
    } else if known("給湯") {
        0xe0523f
    } else if known("給水") {
        0x2f6fd0 // 青
    } else if known("排水") {
        0x8a5a2b // 茶
    } else if known("蒸気") {
        0xd03a2f // 赤
    } else if known("N2") || known("窒素") {
        0x8e4fc4 // 紫
    } else if known("排気") || name.starts_with("EA") {
        0xe58a1f // 橙
    } else if known("給気") || name.starts_with("SA") {
        0xd9b200 // 黄
    } else if name.starts_with("RA") {
        0x4d994d
    } else if name.starts_with("OA") {
        0x7399bf
    } else {
        // FNV-1a の hash を色相に(彩度・明度は固定)
        let h = name.bytes().fold(0xcbf2_9ce4_8422_2325u64, |a, b| {
            (a ^ b as u64).wrapping_mul(0x100_0000_01b3)
        });
        return hsl((h % 360) as f32, 0.55, 0.45);
    };
    rgb(hex)
}

fn hsl(h: f32, s: f32, l: f32) -> [f32; 4] {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = l - c / 2.0;
    let (r, g, b) = match (h / 60.0) as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    [r + m, g + m, b + m, 1.0]
}

/// カテゴリの表示色(`docs/mock/factory-3d.html` と同じ)。「○○配管」「○○ダクト」で未登録のものは系統 ○○ の色
pub fn category_color(c: &str) -> [f32; 4] {
    if let Some(s) = c
        .strip_suffix("配管")
        .or_else(|| c.strip_suffix("ダクト"))
        .filter(|s| !s.is_empty() && !CATEGORY_NAMES.contains(&c))
    {
        return system_color(s);
    }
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

/// `category_color` に固定色のあるカテゴリのうち、「配管」「ダクト」で終わるもの
const CATEGORY_NAMES: [&str; 2] = ["プロセス配管", "配管"];

/// 選択の色
pub const SELECTED: u32 = 0xf0a040;

#[cfg(test)]
mod system_color_tests {
    use super::*;

    #[test]
    fn 系統の色は決まっていて区別できる() {
        let names = ["給水", "排水", "蒸気", "圧縮空気", "冷却水", "N2", "排気", "給気"];
        for (i, a) in names.iter().enumerate() {
            assert_eq!(system_color(a), system_color(a));
            for b in &names[i + 1..] {
                assert_ne!(system_color(a), system_color(b), "{a} {b}");
            }
        }
        // 未知の名前は hash で決まる。カテゴリ「○○配管」は系統 ○○ の色
        assert_eq!(system_color("謎"), system_color("謎"));
        assert_eq!(category_color("蒸気配管"), system_color("蒸気"));
        assert_eq!(category_color("プロセス配管"), rgb(0xd08b3a));
    }
}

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
    fn attr_filters() {
        let mut v = ViewState::default();
        let (l1, l2) = (ElementId(10), ElementId(11));
        assert!(v.visible_attrs(Some(l1), Some("冷却水"), Some("配管")));
        v.set_filter(FilterKind::Floor, "", Some(l2), false);
        assert!(v.visible_attrs(Some(l1), None, None) && !v.visible_attrs(Some(l2), None, None));
        // 属性の無い要素はフロア・系統の絞り込みでは消えない
        assert!(v.visible_attrs(None, None, None));
        v.set_filter(FilterKind::System, "SA-1", None, false);
        assert!(!v.visible_attrs(None, Some("SA-1"), None) && v.visible_attrs(None, Some("SA-2"), None));
        v.only_system("SA-2", ["SA-1".to_string(), "SA-2".to_string(), "EA-1".to_string()]);
        assert!(v.visible_attrs(None, Some("SA-2"), None) && !v.visible_attrs(None, Some("EA-1"), None));
        v.show_all(FilterKind::System);
        v.set_filter(FilterKind::Floor, "", Some(l2), true);
        assert!(!v.has_attr_filter());
        // 保存して戻すと同じ
        v.set_filter(FilterKind::Floor, "", Some(l1), false);
        v.set_filter(FilterKind::System, "SA-1", None, false);
        let def = v.to_def(ViewKind::ThreeD, 100);
        let mut w = ViewState::default();
        w.apply_def(&def);
        assert_eq!((w.hidden_levels, w.hidden_systems), (v.hidden_levels, v.hidden_systems));
        // 古い保存(欄がない JSON)も読める
        let mut j = serde_json::to_value(&def).unwrap();
        j.as_object_mut().unwrap().remove("hidden_levels");
        j.as_object_mut().unwrap().remove("hidden_systems");
        let old: ViewDef = serde_json::from_value(j).unwrap();
        assert!(old.hidden_levels.is_empty() && old.hidden_systems.is_empty());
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
