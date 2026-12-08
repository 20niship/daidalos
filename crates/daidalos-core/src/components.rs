//! 全ドメインで共通に使う基本 component。`Document::new` が `core` として登録する。

use bevy_ecs::component::Component;
use serde::{Deserialize, Serialize};

use crate::ElementId;

#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct Name(pub String);

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Kind {
    Level,
    Grid,
    /// ファミリのタイプ(パラメータを持ち、要素が `TypeRef` で参照する)
    Type,
    Wall,
    Slab,
    Roof,
    Opening,
    /// 室(壁で囲まれた領域)
    Room,
    Column,
    Beam,
    Brace,
    Equipment,
    Pipe,
    Duct,
    /// 階段(意匠)
    Stair,
    /// RC の杭
    Pile,
    /// 基礎(パイルキャップ・独立基礎)
    Footing,
    /// 鉄筋・アンカーボルトのまとまり(部材ごと・役割ごとの組)
    Rebar,
}

impl Kind {
    /// 全種類(`ref = "Wall"` のような引数宣言の名前引きに使う)
    pub const ALL: [Kind; 18] = [
        Kind::Level,
        Kind::Grid,
        Kind::Type,
        Kind::Wall,
        Kind::Slab,
        Kind::Roof,
        Kind::Opening,
        Kind::Room,
        Kind::Column,
        Kind::Beam,
        Kind::Brace,
        Kind::Equipment,
        Kind::Pipe,
        Kind::Duct,
        Kind::Stair,
        Kind::Pile,
        Kind::Footing,
        Kind::Rebar,
    ];
}

/// 名前が `別棟` で始まる要素は、主棟とは別の建物(物置・離れなど)として、外形・外壁の集計から外す
pub const ANNEX_PREFIX: &str = "別棟";

pub fn is_annex(name: &str) -> bool {
    name.starts_with(ANNEX_PREFIX)
}

/// 図面の表題欄に出す工事名・脚注を持つ要素のカテゴリ(`core.project` が作る。要素の `Name` が文字列)
pub const PROJECT_TITLE: &str = "工事情報";
pub const PROJECT_NOTE: &str = "図面注記";

/// 工事名(`PROJECT_TITLE`)か脚注(`PROJECT_NOTE`)。無ければ空
pub fn project_text(doc: &crate::Document, category: &str) -> String {
    doc.query::<(&Category, &Name)>()
        .iter()
        .find(|(c, _)| c.0 == category)
        .map(|(_, n)| n.0.clone())
        .unwrap_or_default()
}

/// 配管・ダクト・継手の系統名(流体の種類ごとの表示フィルタに使う)
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct System(pub String);

/// 要素が属するレベル要素
#[derive(Component, Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Level(pub ElementId);

/// レベル要素の高さ(m)
#[derive(Component, Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct Elevation(pub f64);

/// 通り芯要素の基準線(平面、m)
#[derive(Component, Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct GridLine {
    pub start: [f64; 2],
    pub end: [f64; 2],
}

/// 要素が乗る通り芯要素(柱なら交点の 2 本)
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct GridRef(pub Vec<ElementId>);

/// 位置(m)と z 軸まわりの回転(rad)
#[derive(Component, Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct Transform {
    pub translation: [f64; 3],
    pub rotation_z: f64,
}

/// 要素のタイプ要素。タイプの component を継承する(`Document::get_inherited`)
#[derive(Component, Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct TypeRef(pub ElementId);

/// ファミリ名(タイプ要素に付ける。例: `H形鋼`)
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct Family(pub String);

/// 表示・集計のカテゴリ(例: `構造柱`)
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct Category(pub String);

#[derive(Component, Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Visibility(pub bool);

#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct Tag(pub Vec<String>);

/// 導出: 描画色の上書き(RGBA、0〜1)。DES の稼働率の色分けなど、解析結果の表示に使う
#[derive(Component, Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tint(pub [f32; 4]);

/// 導出: 平面上の領域の外周(m)。保守エリアなど、床に重ねて見せる領域。登録はドメインが名前をつけて行う
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Zone(pub Vec<[f64; 2]>);

pub(crate) fn register(doc: &mut crate::Document) {
    use crate::{ComponentInfo as C, Coord};
    use daidalos_units::Unit;
    let r = [
        doc.register::<Name>(C::new("Name", "core")),
        doc.register::<Kind>(C::new("Kind", "core")),
        doc.register::<Level>(C::new("Level", "core")),
        doc.register::<Elevation>(C::new("Elevation", "core").unit(Unit::M).default_value(&Elevation(0.0))),
        doc.register::<GridLine>(
            C::new("GridLine", "core")
                .unit(Unit::M)
                .coords(&[("start", Coord::Xy), ("end", Coord::Xy)]),
        ),
        doc.register::<GridRef>(C::new("GridRef", "core").py_name("grid")),
        doc.register::<Transform>(
            C::new("Transform", "core")
                .unit(Unit::M)
                .coords(&[("translation", Coord::Xyz), ("rotation_z", Coord::RotZ)])
                .default_value(&Transform::default()),
        ),
        doc.register::<TypeRef>(C::new("TypeRef", "core").py_name("type")),
        doc.register::<Family>(C::new("Family", "core")),
        doc.register::<Category>(C::new("Category", "core")),
        doc.register::<Visibility>(C::new("Visibility", "core").default_value(&Visibility(true))),
        doc.register::<Tag>(C::new("Tag", "core")),
        doc.register::<Tint>(C::new("Tint", "core").derived()),
    ];
    r.into_iter()
        .collect::<crate::Result<()>>()
        .expect("core の component は重複しない");
}

/// 種類が `kind` の要素の名前(ID 順)。引数ダイアログの「要素を選ぶ」候補に使う
pub fn names_of(doc: &crate::Document, kind: Kind) -> Vec<String> {
    let mut v: Vec<_> = doc
        .query::<(&crate::ElementId, &Kind, &Name)>()
        .iter()
        .filter(|(_, k, _)| **k == kind)
        .map(|(i, _, n)| (*i, n.0.clone()))
        .collect();
    v.sort_by_key(|x| x.0);
    v.into_iter().map(|x| x.1).collect()
}
