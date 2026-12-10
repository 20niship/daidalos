//! Revit 風のビュー管理(プロパティ・VG・フィルタ・テンプレート)。GPU・egui には触らない。

use std::collections::{BTreeMap, BTreeSet};

use daidalos_core::bevy_ecs::component::Component;
use daidalos_core::components::{Category, Kind, Name, System};
use daidalos_core::{ComponentInfo, Document, ElementId, Op, Source, bevy_ecs};
use serde::{Deserialize, Serialize};

use crate::{Camera, ViewDef, ViewKind, ViewState, register};

/// 詳細レベル
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Detail {
    Coarse,
    #[default]
    Medium,
    Fine,
}

/// 「粗い」で省くカテゴリ(建具・小物・手すり類)
// ponytail: 固定の表。カテゴリ別の表現(壁の構成層など)は M6 以降で、カテゴリごとの設定にする
const COARSE_HIDES: [&str; 12] = [
    "窓",
    "ドア",
    "手すり",
    "手摺",
    "梯子",
    "コンセント",
    "照明",
    "スイッチ",
    "グレーチング",
    "配管サポート",
    "垂木",
    "小屋束",
];

impl Detail {
    pub const ALL: [Detail; 3] = [Detail::Coarse, Detail::Medium, Detail::Fine];

    pub fn label(self) -> &'static str {
        match self {
            Detail::Coarse => "粗い",
            Detail::Medium => "中",
            Detail::Fine => "詳細",
        }
    }

    /// このカテゴリをこの詳細レベルで描かないか
    pub fn hides(self, category: &str) -> bool {
        self == Detail::Coarse && COARSE_HIDES.contains(&category)
    }
}

/// 1 カテゴリ(またはフィルタ)の見た目の上書き
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CatOverride {
    pub visible: bool,
    /// 線・面の色(0xRRGGBB)。なしなら既定色
    pub color: Option<u32>,
    /// 線の太さ(0 = 既定、1〜16)
    pub line_weight: u8,
    /// 塗りパターン(なしなら既定)
    pub pattern: Option<String>,
    /// 透明度(0〜100 %)
    pub transparency: u8,
    pub halftone: bool,
}

impl Default for CatOverride {
    fn default() -> Self {
        CatOverride {
            visible: true,
            color: None,
            line_weight: 0,
            pattern: None,
            transparency: 0,
            halftone: false,
        }
    }
}

pub const PATTERNS: [&str; 5] = ["ソリッド", "斜線", "格子", "ドット", "なし"];

impl CatOverride {
    /// 既定から変えている項目があるか(表示/非表示は別に持つので見ない)
    pub fn is_default(&self) -> bool {
        self.color.is_none()
            && self.line_weight == 0
            && self.pattern.is_none()
            && self.transparency == 0
            && !self.halftone
    }

    /// 基本色に上書きを掛ける。ハーフトーンは白と半々、透明度は背景(白)へ混ぜる
    // ponytail: 透明度は α ではなく白への混色。重なりの透過は M10(描画)で α にする
    pub fn apply_color(&self, base: [f32; 4]) -> [f32; 4] {
        let mut c = self.color.map_or(base, crate::rgb);
        let mut mix = |t: f32| {
            for v in &mut c[..3] {
                *v += (1.0 - *v) * t;
            }
        };
        if self.halftone {
            mix(0.5);
        }
        mix(self.transparency.min(100) as f32 / 100.0);
        c
    }
}

/// ビュー範囲(レベルからの高さ m)
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ViewRange {
    pub top: f64,
    pub cut: f64,
    pub bottom: f64,
    pub depth: f64,
}

impl Default for ViewRange {
    fn default() -> Self {
        ViewRange {
            top: 2.3,
            cut: crate::plan::CUT_HEIGHT,
            bottom: 0.0,
            depth: 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RuleField {
    Category,
    Name,
    System,
    Kind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RuleOp {
    Equals,
    NotEquals,
    Contains,
    StartsWith,
}

impl RuleField {
    pub const ALL: [RuleField; 4] = [RuleField::Category, RuleField::Name, RuleField::System, RuleField::Kind];
    pub fn label(self) -> &'static str {
        match self {
            RuleField::Category => "カテゴリ",
            RuleField::Name => "名前",
            RuleField::System => "系統",
            RuleField::Kind => "種類",
        }
    }
}

impl RuleOp {
    pub const ALL: [RuleOp; 4] = [RuleOp::Equals, RuleOp::NotEquals, RuleOp::Contains, RuleOp::StartsWith];
    pub fn label(self) -> &'static str {
        match self {
            RuleOp::Equals => "等しい",
            RuleOp::NotEquals => "等しくない",
            RuleOp::Contains => "含む",
            RuleOp::StartsWith => "で始まる",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rule {
    pub field: RuleField,
    pub op: RuleOp,
    pub value: String,
}

/// 要素の属性(フィルタの判定に使う)
#[derive(Clone, Copy, Default)]
pub struct Attrs<'a> {
    pub category: &'a str,
    pub name: &'a str,
    pub system: &'a str,
    pub kind: &'a str,
}

impl Rule {
    pub fn matches(&self, a: &Attrs) -> bool {
        let v = match self.field {
            RuleField::Category => a.category,
            RuleField::Name => a.name,
            RuleField::System => a.system,
            RuleField::Kind => a.kind,
        };
        match self.op {
            RuleOp::Equals => v == self.value,
            RuleOp::NotEquals => v != self.value,
            RuleOp::Contains => v.contains(&self.value),
            RuleOp::StartsWith => v.starts_with(&self.value),
        }
    }
}

/// 規則ベースのフィルタ。`all` が真なら全規則(AND)、偽ならどれか(OR)。規則が空なら何にも当たらない
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ViewFilter {
    pub name: String,
    pub all: bool,
    pub rules: Vec<Rule>,
    pub over: CatOverride,
}

impl ViewFilter {
    pub fn new(name: &str) -> Self {
        ViewFilter {
            name: name.into(),
            all: true,
            rules: vec![Rule {
                field: RuleField::Category,
                op: RuleOp::Equals,
                value: String::new(),
            }],
            over: CatOverride::default(),
        }
    }

    pub fn matches(&self, a: &Attrs) -> bool {
        !self.rules.is_empty()
            && if self.all {
                self.rules.iter().all(|r| r.matches(a))
            } else {
                self.rules.iter().any(|r| r.matches(a))
            }
    }
}

/// ビューのプロパティ(`ViewDef.ext`)。古い保存データには無いので既定値で読む
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ViewExt {
    /// 縮尺の分母。`None` は `ViewDef.scale`(ビューアの既定)に従う
    #[serde(default)]
    pub scale: Option<u32>,
    #[serde(default)]
    pub detail: Detail,
    /// カテゴリ別の上書き(表示/非表示は `hidden_categories` が正で、ここの `visible` は使わない)
    #[serde(default)]
    pub vg: BTreeMap<String, CatOverride>,
    /// フィルタ。先頭ほど優先
    #[serde(default)]
    pub filters: Vec<ViewFilter>,
    /// クロップ領域(平面の 2 隅 m)と、それを適用するか
    #[serde(default)]
    pub crop: Option<[[f64; 2]; 2]>,
    #[serde(default)]
    pub crop_on: bool,
    #[serde(default)]
    pub view_range: Option<ViewRange>,
    /// 適用したビューテンプレート(要素)
    #[serde(default)]
    pub template: Option<ElementId>,
    /// 結果のカラーマップ設定(構造・日影・CFD・日射の色分けと凡例)。`None` は各機能の既定
    #[serde(default)]
    pub result: Option<crate::colormap::ColorScale>,
    /// ビューごとのレンダー設定(品質・解像度・照明・背景・露出・影・サンパス)
    #[serde(default)]
    pub render: RenderView,
    /// 断面の切断設定(奥行き・向きの反転・水平断面か)。断面図(`ViewKind::Section`)と水平断面で使う
    #[serde(default)]
    pub cut: Option<SectionExt>,
}

/// 断面の切断設定。切断線は `ViewKind::Section { a, b }`、水平断面の高さは平面図のレベル
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SectionExt {
    /// 切断面から見る方向の奥行き(m)。見える範囲
    pub depth: f64,
    /// 見る向きの反転(切断線の右側を見る)
    pub flip: bool,
    /// 水平断面(切断面より上を取り除いて見下ろす)
    pub horizontal: bool,
}

impl Default for SectionExt {
    fn default() -> Self {
        SectionExt {
            depth: 6.0,
            flip: false,
            horizontal: false,
        }
    }
}

/// ビューに持たせるレンダー設定(ビューテンプレートで共有できる)
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RenderView {
    /// Draft / 標準 / 高 / 最高
    pub quality: String,
    pub width: u32,
    pub height: u32,
    /// 照明: 太陽のみ / 太陽と空 / 人工
    pub lighting: String,
    /// 背景: 空 / 単色 / 透明
    pub background: String,
    pub exposure: f64,
    /// 太陽の向きで 3D を照らし、地面に影の輪郭を出す
    pub shadow: bool,
    pub sunpath: bool,
    /// 3D に撮影範囲の枠(解像度の縦横比・視野角)を重ねる
    pub frame: bool,
    /// 静止 / 一日 / 複数日
    pub sun_mode: String,
    /// 太陽の日時(ビューの日照)
    pub month: u32,
    pub day: u32,
    pub hour: f64,
    pub lat: f64,
    pub lon: f64,
}

impl Default for RenderView {
    fn default() -> Self {
        RenderView {
            quality: "標準".into(),
            width: 1280,
            height: 720,
            lighting: "太陽と空".into(),
            background: "空".into(),
            exposure: 1.0,
            shadow: false,
            sunpath: false,
            frame: false,
            sun_mode: "静止".into(),
            month: 12,
            day: 21,
            hour: 12.0,
            lat: 35.68,
            lon: 139.77,
        }
    }
}

impl RenderView {
    /// 太陽の向き(東・北・上)。均時差は省く(±16 分)。lon は標準時の子午線 135° との差で真太陽時にする
    // ponytail: daidalos-env の sun.rs と同じ式の簡略版(view は domain に依存できない)。均時差が要るなら env 側へ寄せる
    pub fn sun_dir(&self, hour: f64) -> [f64; 3] {
        let cum = [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334];
        let doy = (cum[(self.month.clamp(1, 12) - 1) as usize] + self.day) as f64;
        let decl = 23.45_f64.to_radians() * (2.0 * std::f64::consts::PI * (284.0 + doy) / 365.0).sin();
        let solar = hour + (self.lon - 135.0) / 15.0;
        let (phi, h) = (self.lat.to_radians(), (solar - 12.0) * std::f64::consts::PI / 12.0);
        [
            -decl.cos() * h.sin(),
            decl.sin() * phi.cos() - decl.cos() * phi.sin() * h.cos(),
            decl.sin() * phi.sin() + decl.cos() * phi.cos() * h.cos(),
        ]
    }

    /// 日照の表示用: 今の太陽と、その日(複数日は 3 日分)の軌跡
    pub fn sun_view(&self) -> crate::SunView {
        let arc = |r: &RenderView| -> Vec<[f64; 3]> {
            (0..=48)
                .map(|i| r.sun_dir(4.0 + i as f64 * 0.3))
                .filter(|d| d[2] > 0.0)
                .collect()
        };
        let mut paths = vec![arc(self)];
        if self.sun_mode == "複数日" {
            for (m, d) in [(6, 21), (12, 21)] {
                paths.push(arc(&RenderView {
                    month: m,
                    day: d,
                    ..self.clone()
                }));
            }
        }
        crate::SunView {
            dir: self.sun_dir(self.hour),
            paths,
            show_path: self.sunpath,
            shadow: self.shadow,
        }
    }
}

impl ViewExt {
    /// カテゴリの色(上書きがあれば掛ける)
    pub fn color_for(&self, cat: &str, base: [f32; 4]) -> [f32; 4] {
        self.vg.get(cat).map_or(base, |o| o.apply_color(base))
    }

    /// クロップ領域を断面ボックスにしたもの(高さは無制限)。3D も 2D もこれで切る
    pub fn crop_box(&self) -> Option<daidalos_geom::Aabb> {
        let [a, b] = self.crop.filter(|_| self.crop_on)?;
        Some(daidalos_geom::Aabb {
            min: [a[0].min(b[0]), a[1].min(b[1]), -1.0e4],
            max: [a[0].max(b[0]), a[1].max(b[1]), 1.0e4],
        })
    }

    pub fn range(&self) -> ViewRange {
        self.view_range.unwrap_or_default()
    }

    /// 色などの見た目の上書きが 1 つでもあるか(なければ描画側は何もしない)
    pub fn has_color_overrides(&self) -> bool {
        self.vg.values().any(|o| !o.is_default()) || !self.filters.is_empty()
    }
}

/// フィルタを要素に当てて、隠す要素と色を変える要素を返す(優先は先頭のフィルタ)
pub fn eval_filters(doc: &Document, ext: &ViewExt) -> (BTreeSet<ElementId>, Vec<(ElementId, CatOverride)>) {
    let mut hidden = BTreeSet::new();
    let mut tints = Vec::new();
    if ext.filters.is_empty() {
        return (hidden, tints);
    }
    for (id, cat) in doc.query::<(&ElementId, &Category)>().iter() {
        if cat.0 == "ビュー" || cat.0 == TEMPLATE_CATEGORY {
            continue;
        }
        let kind = doc.get::<Kind>(*id).map(|k| format!("{k:?}")).unwrap_or_default();
        let a = Attrs {
            category: &cat.0,
            name: doc.get::<Name>(*id).map_or("", |n| n.0.as_str()),
            system: doc.get::<System>(*id).map_or("", |s| s.0.as_str()),
            kind: &kind,
        };
        if let Some(f) = ext.filters.iter().find(|f| f.matches(&a)) {
            if !f.over.visible {
                hidden.insert(*id);
            } else if !f.over.is_default() {
                tints.push((*id, f.over.clone()));
            }
        }
    }
    (hidden, tints)
}

impl ViewState {
    /// フィルタの結果を `filter_hidden` に入れ、色を変える要素を返す。毎フレーム呼んでよいが、フィルタが無ければ何もしない
    pub fn sync_filters(&mut self, doc: &Document) -> Vec<(ElementId, CatOverride)> {
        if self.ext.filters.is_empty() {
            self.filter_hidden.clear();
            return Vec::new();
        }
        let (h, t) = eval_filters(doc, &self.ext);
        self.filter_hidden = h;
        t
    }
}

/// 2D 図面の色・線の太さへ VG の上書きとフィルタの上書きを掛ける(要素 ID の付いた図形だけ)
pub fn recolor_drawing(d: &mut crate::Drawing, doc: &Document, view: &ViewState, tints: &[(ElementId, CatOverride)]) {
    if !view.ext.has_color_overrides() {
        return;
    }
    let by_id: std::collections::HashMap<_, _> = tints.iter().map(|(i, o)| (*i, o)).collect();
    for it in &mut d.items {
        let Some(id) = it.id else { continue };
        let o = by_id
            .get(&id)
            .copied()
            .or_else(|| doc.get::<Category>(id).and_then(|c| view.ext.vg.get(&c.0)));
        let Some(o) = o else { continue };
        it.color = o.apply_color(it.color);
        if o.line_weight > 0 {
            let k = 1.0 + o.line_weight as f64 / 4.0;
            match &mut it.shape {
                crate::Shape::Line { width, .. } | crate::Shape::Circle { width, .. } => *width *= k,
                _ => {}
            }
        }
    }
}

// ---- ビューの管理(保存・複製・名前変更・削除) ----

/// 保存済みのビューの定義を置き換える(1 つの Undo)
pub fn update_view(doc: &mut Document, id: ElementId, def: ViewDef) {
    register(doc);
    let mut tx = doc.begin("ビューのプロパティを変更");
    let _ = tx.set(id, def);
    tx.commit(Op::new("core.view.update", Source::Ui));
}

pub fn rename_view(doc: &mut Document, id: ElementId, to: &str) {
    let mut tx = doc.begin("ビュー名の変更");
    let _ = tx.set(id, Name(to.into()));
    tx.commit(Op::new("view.rename", Source::Ui));
}

pub fn delete_view(doc: &mut Document, id: ElementId) {
    let mut tx = doc.begin("ビューを削除");
    let _ = tx.despawn(id);
    tx.commit(Op::new("view.delete", Source::Ui));
}

/// 重複しない名前にする(`名前`、`名前 (2)`、…)
pub fn unique_name(doc: &Document, base: &str) -> String {
    let names: BTreeSet<String> = crate::views(doc)
        .into_iter()
        .map(|v| v.1)
        .chain(templates(doc).into_iter().map(|t| t.1))
        .collect();
    if !names.contains(base) {
        return base.into();
    }
    (2..)
        .map(|n| format!("{base} ({n})"))
        .find(|n| !names.contains(n))
        .expect("無限")
}

pub fn duplicate_view(doc: &mut Document, id: ElementId) -> Option<ElementId> {
    let (_, n, d) = crate::views(doc).into_iter().find(|v| v.0 == id)?;
    let name = unique_name(doc, &format!("{n} コピー"));
    Some(crate::save_view(doc, &name, d))
}

/// 新規ビューの種類(ダイアログの並び)
pub const NEW_KINDS: [&str; 7] = [
    "平面図",
    "天井伏図",
    "立面図",
    "断面図",
    "3D ビュー",
    "詳細ビュー",
    "凡例",
];

/// 新規ビューの定義。`level` は平面・天井の高さ、`dir` は立面の方位(度)・断面の向き
pub fn new_view_def(kind: &str, elevation: f64, bounds: Option<([f64; 3], [f64; 3])>, dir: f64) -> ViewDef {
    let (lo, hi) = bounds.unwrap_or(([-10.0, -10.0, 0.0], [10.0, 10.0, 6.0]));
    let c = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0, (lo[2] + hi[2]) / 2.0];
    let span = (hi[0] - lo[0]).max(hi[1] - lo[1]).max(1.0);
    let mut cam = Camera {
        target: c,
        distance: span * 1.8,
        ..Camera::default()
    };
    let mut d = ViewDef {
        scale: 100,
        ..ViewDef::default()
    };
    d.kind = match kind {
        "平面図" => ViewKind::Plan { elevation },
        "天井伏図" => ViewKind::Ceiling { elevation },
        "立面図" => {
            // 方位 dir の側から見る(0 = 北 = +y 側から南向きに見る)
            let a = dir.to_radians();
            cam.yaw = std::f64::consts::FRAC_PI_2 - a;
            cam.pitch = 0.0;
            cam.ortho = true;
            ViewKind::Elevation { azimuth: dir }
        }
        "断面図" => {
            cam.yaw = -std::f64::consts::FRAC_PI_2;
            cam.pitch = 0.0;
            cam.ortho = true;
            // 中央を東西に切る線
            ViewKind::Section {
                a: [lo[0], c[1]],
                b: [hi[0], c[1]],
            }
        }
        "詳細ビュー" => {
            d.scale = 50;
            ViewKind::Detail {
                a: [c[0] - span / 6.0, c[1] - span / 6.0],
                b: [c[0] + span / 6.0, c[1] + span / 6.0],
            }
        }
        "凡例" => ViewKind::Legend,
        _ => ViewKind::ThreeD,
    };
    if let ViewKind::Detail { a, b } = d.kind {
        d.ext.crop = Some([a, b]);
        d.ext.crop_on = true;
    }
    d.camera = cam;
    d
}

// ---- ビューテンプレート ----

pub const TEMPLATE_CATEGORY: &str = "ビューテンプレート";

/// テンプレートに含められる項目(キー, 表示名)
pub const TEMPLATE_FIELDS: [(&str, &str); 8] = [
    ("scale", "縮尺"),
    ("detail", "詳細レベル"),
    ("style", "表示スタイル"),
    ("categories", "カテゴリの表示"),
    ("vg", "VG の上書き(線・色・透明度)"),
    ("filters", "フィルタ"),
    ("view_range", "ビュー範囲"),
    ("crop", "クロップ領域"),
];

/// ビューテンプレート。`def` のうち `include` に挙げた項目だけが適用される
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ViewTemplate {
    pub include: Vec<String>,
    pub def: ViewDef,
}

impl ViewTemplate {
    pub fn includes(&self, key: &str) -> bool {
        self.include.iter().any(|k| k == key)
    }

    /// ビュー定義へ含める項目だけを写す
    pub fn apply_to(&self, v: &mut ViewDef) {
        let s = &self.def;
        if self.includes("scale") {
            v.scale = s.scale;
            v.ext.scale = Some(s.scale);
        }
        if self.includes("detail") {
            v.ext.detail = s.ext.detail;
        }
        if self.includes("style") {
            v.style = s.style;
        }
        if self.includes("categories") {
            v.hidden_categories = s.hidden_categories.clone();
        }
        if self.includes("vg") {
            v.ext.vg = s.ext.vg.clone();
        }
        if self.includes("filters") {
            v.ext.filters = s.ext.filters.clone();
        }
        if self.includes("view_range") {
            v.ext.view_range = s.ext.view_range;
        }
        if self.includes("crop") {
            v.ext.crop = s.ext.crop;
            v.ext.crop_on = s.ext.crop_on;
        }
    }
}

fn register_template(doc: &mut Document) {
    register(doc);
    if doc.component_info("ViewTemplate").is_none() {
        doc.register::<ViewTemplate>(ComponentInfo::new("ViewTemplate", crate::PLUGIN))
            .expect("ViewTemplate は 1 回だけ登録する");
    }
}

/// ビューテンプレートの一覧(ID 順)
pub fn templates(doc: &Document) -> Vec<(ElementId, String, ViewTemplate)> {
    if doc.component_info("ViewTemplate").is_none() {
        return Vec::new();
    }
    let mut v: Vec<_> = doc
        .query::<(&ElementId, &Name, &ViewTemplate)>()
        .iter()
        .map(|(i, n, t)| (*i, n.0.clone(), t.clone()))
        .collect();
    v.sort_by_key(|x| x.0);
    v
}

/// ビューの設定からテンプレートを作る(全項目を含める。含める項目は後で管理ダイアログで変える)
pub fn create_template(doc: &mut Document, name: &str, def: ViewDef) -> ElementId {
    register_template(doc);
    let include = TEMPLATE_FIELDS.iter().map(|f| f.0.to_string()).collect();
    let mut tx = doc.begin("ビューテンプレートを作成");
    let id = tx.spawn();
    let _ = tx.set(id, Name(name.into()));
    let _ = tx.set(id, Category(TEMPLATE_CATEGORY.into()));
    let _ = tx.set(id, ViewTemplate { include, def });
    tx.commit(Op::new("core.view.template.create", Source::Ui));
    id
}

pub fn update_template(doc: &mut Document, id: ElementId, t: ViewTemplate) {
    register_template(doc);
    let mut tx = doc.begin("ビューテンプレートを変更");
    let _ = tx.set(id, t);
    tx.commit(Op::new("core.view.template.update", Source::Ui));
}

/// テンプレートをビュー(保存済みの要素)へ適用する
pub fn apply_template(doc: &mut Document, view: ElementId, template: ElementId) -> bool {
    let Some(t) = doc.get::<ViewTemplate>(template).cloned() else {
        return false;
    };
    let Some(mut d) = doc.get::<ViewDef>(view).cloned() else {
        return false;
    };
    t.apply_to(&mut d);
    d.ext.template = Some(template);
    update_view(doc, view, d);
    true
}

/// 平面の標高(`Level` 要素)の一覧。(名前, 高さ)
pub fn level_list(doc: &Document) -> Vec<(String, f64)> {
    crate::floors(doc).into_iter().map(|f| (f.1, f.2)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Style;

    #[test]
    fn 上書きの色() {
        let o = CatOverride {
            color: Some(0xff0000),
            halftone: true,
            ..Default::default()
        };
        let c = o.apply_color([0.0; 4]);
        assert!(c[0] > 0.99 && (c[1] - 0.5).abs() < 1e-6);
        assert_eq!(
            CatOverride::default().apply_color([0.2, 0.3, 0.4, 1.0]),
            [0.2, 0.3, 0.4, 1.0]
        );
    }

    #[test]
    fn フィルタの規則() {
        let mut f = ViewFilter::new("壁");
        f.rules = vec![
            Rule {
                field: RuleField::Category,
                op: RuleOp::Equals,
                value: "外壁".into(),
            },
            Rule {
                field: RuleField::Name,
                op: RuleOp::Contains,
                value: "W1".into(),
            },
        ];
        let a = Attrs {
            category: "外壁",
            name: "W10",
            ..Default::default()
        };
        assert!(f.matches(&a));
        f.all = true;
        assert!(!f.matches(&Attrs {
            category: "外壁",
            name: "X",
            ..Default::default()
        }));
        f.all = false;
        assert!(f.matches(&Attrs {
            category: "外壁",
            name: "X",
            ..Default::default()
        }));
    }

    #[test]
    fn テンプレートは含める項目だけ写す() {
        let mut d = ViewDef::default();
        let mut tdef = ViewDef {
            scale: 50,
            style: Style::Wireframe,
            ..ViewDef::default()
        };
        tdef.ext.detail = Detail::Fine;
        let t = ViewTemplate {
            include: vec!["scale".into(), "detail".into()],
            def: tdef,
        };
        t.apply_to(&mut d);
        assert_eq!((d.scale, d.ext.detail, d.style), (50, Detail::Fine, Style::Shaded));
    }

    #[test]
    fn 新規ビューと管理() {
        let mut doc = daidalos_testkit::factory2();
        let d = new_view_def("天井伏図", 3.0, None, 0.0);
        let id = crate::save_view(&mut doc, "C1", d.clone());
        let t = create_template(&mut doc, "T1", ViewDef { scale: 50, ..d.clone() });
        let v2 = crate::save_view(&mut doc, "C2", d);
        assert!(apply_template(&mut doc, v2, t));
        let got = crate::views(&doc).into_iter().find(|v| v.0 == v2).unwrap().2;
        assert_eq!((got.scale, got.ext.template), (50, Some(t)));
        let dup = duplicate_view(&mut doc, id).unwrap();
        rename_view(&mut doc, dup, "X");
        delete_view(&mut doc, id);
        let names: Vec<_> = crate::views(&doc).into_iter().map(|v| v.1).collect();
        assert!(names.contains(&"X".to_string()) && !names.contains(&"C1".to_string()));
        assert_eq!(templates(&doc).len(), 1);
    }
}

#[cfg(test)]
mod render_view_tests {
    use super::*;

    #[test]
    fn 冬至正午の東京は高度約_31_度で南から照らす() {
        let r = RenderView::default();
        let d = r.sun_dir(12.0 - (r.lon - 135.0) / 15.0);
        let alt = d[2].asin().to_degrees();
        assert!((alt - 31.0).abs() < 1.5, "{alt}");
        assert!(d[1] < 0.0, "南(北向きが負)");
        let mut r2 = r.clone();
        r2.sun_mode = "複数日".into();
        r2.sunpath = true;
        assert_eq!(r2.sun_view().paths.len(), 3);
        // 旧データ(render なし)でも読める
        let e: ViewExt = serde_json::from_str("{}").unwrap();
        assert_eq!(e.render, RenderView::default());
    }
}
