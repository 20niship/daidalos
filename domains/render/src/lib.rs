//! パース `dd.render`: カメラ・マテリアル(PBR)・日時から決まる太陽と空、CPU のパストレーサ(段階的に spp を増やし、進捗を出す)、
//! 画像(PNG・EXR)・連番画像の動画・USD の書き出し。レンダリングは別スレッドで進み、画面は `Render::progress` と `Render::image` を見る。

mod cmd;
mod image;
mod scene;
mod trace;
mod usd;
mod view;

pub use cmd::COMMANDS;
pub use scene::{bounds, build_scene, camera_default, sky_of};
pub use view::{panel, sheet, side_panel};

use std::sync::{Arc, Mutex};
use std::time::Instant;

use daidalos_core::bevy_ecs;
use daidalos_core::bevy_ecs::component::Component;
use daidalos_core::{ComponentInfo, Document, ElementId};
use daidalos_geom::Geom;
use serde::{Deserialize, Serialize};

pub const PLUGIN: &str = "dd.render";

/// カメラ。`kind` は 外観・内観・鳥瞰。座標は m、`focal` は 35 mm 判の焦点距離
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Camera {
    pub name: String,
    pub kind: String,
    pub pos: [f64; 3],
    pub target: [f64; 3],
    pub focal: f64,
}

/// レンダー設定(1 つ)。日時は地方標準時
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RenderSettings {
    pub width: usize,
    pub height: usize,
    pub spp: usize,
    pub month: u32,
    pub day: u32,
    pub hour: f64,
    pub lat: f64,
    pub lon: f64,
    /// 晴天・曇天・夕景
    pub sky: String,
    pub exposure: f64,
    pub denoise: bool,
    /// 使うカメラの名前
    pub active: String,
}

impl Default for RenderSettings {
    fn default() -> Self {
        RenderSettings {
            width: 480,
            height: 270,
            spp: 64,
            month: 6,
            day: 21,
            hour: 10.0,
            lat: 35.68,
            lon: 139.77,
            sky: "晴天".into(),
            exposure: 1.0,
            denoise: true,
            active: String::new(),
        }
    }
}

/// マテリアル。`key` は要素の種類(Wall・Roof・Equipment など)かカテゴリ名
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Appearance {
    pub key: String,
    pub color: [f32; 3],
    pub rough: f32,
    pub metal: f32,
    /// テクスチャのファイル名(パストレーサは未対応で、USD にだけ書く)
    pub texture: String,
}

/// 保存した画像の履歴。`thumb` は `tw`×`th` の RGB8
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RenderRecord {
    pub camera: String,
    pub width: usize,
    pub height: usize,
    pub spp: usize,
    pub seconds: f64,
    pub path: String,
    pub tw: usize,
    pub th: usize,
    pub thumb: Vec<u8>,
}

/// ウォークスルーの経路(キーフレーム)。点は m(x, y, 目の高さ)。動画は点を結ぶ折れ線を等速で進む
#[derive(Component, Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Walkthrough {
    pub keys: Vec<[f64; 3]>,
}

impl Walkthrough {
    /// 経路上の位置(t = 0〜1。長さで等速)
    pub fn at(&self, t: f64) -> Option<[f64; 3]> {
        let k = &self.keys;
        let seg: Vec<f64> = k
            .windows(2)
            .map(|w| (0..3).map(|i| (w[1][i] - w[0][i]).powi(2)).sum::<f64>().sqrt())
            .collect();
        let total: f64 = seg.iter().sum();
        if k.len() < 2 || total < 1e-9 {
            return k.first().copied();
        }
        let mut d = t.clamp(0.0, 1.0) * total;
        for (i, l) in seg.iter().enumerate() {
            if d <= *l || i == seg.len() - 1 {
                let u = if *l > 1e-12 { (d / l).min(1.0) } else { 0.0 };
                return Some([0, 1, 2].map(|c| k[i][c] + (k[i + 1][c] - k[i][c]) * u));
            }
            d -= l;
        }
        None
    }
}

pub fn walkthrough(doc: &Document) -> Option<(ElementId, Walkthrough)> {
    doc.query::<(&ElementId, &Walkthrough)>()
        .iter()
        .min_by_key(|(i, _)| **i)
        .map(|(i, w)| (*i, w.clone()))
}

pub fn register(doc: &mut Document) {
    let c = |n: &str| ComponentInfo::new(n, PLUGIN);
    [
        doc.register::<Camera>(c("Camera")),
        doc.register::<RenderSettings>(c("RenderSettings")),
        doc.register::<Appearance>(c("Appearance")),
        doc.register::<RenderRecord>(c("RenderRecord")),
        doc.register::<Walkthrough>(c("Walkthrough")),
    ]
    .into_iter()
    .collect::<daidalos_core::Result<()>>()
    .expect("パースの component は重複しない");
}

pub fn settings(doc: &Document) -> (Option<ElementId>, RenderSettings) {
    doc.query::<(&ElementId, &RenderSettings)>()
        .iter()
        .min_by_key(|(i, _)| **i)
        .map_or((None, RenderSettings::default()), |(i, s)| (Some(*i), s.clone()))
}

pub fn cameras(doc: &Document) -> Vec<(ElementId, Camera)> {
    let mut v: Vec<_> = doc
        .query::<(&ElementId, &Camera)>()
        .iter()
        .map(|(i, c)| (*i, c.clone()))
        .collect();
    v.sort_by_key(|c| c.0);
    v
}

pub fn history(doc: &Document) -> Vec<(ElementId, RenderRecord)> {
    let mut v: Vec<_> = doc
        .query::<(&ElementId, &RenderRecord)>()
        .iter()
        .map(|(i, c)| (*i, c.clone()))
        .collect();
    v.sort_by_key(|c| c.0);
    v
}

/// 進行中・直近のレンダリング
#[derive(Clone, Debug, Default)]
pub struct Progress {
    /// 画像が更新されるたびに増える
    pub version: u64,
    pub running: bool,
    pub spp_done: usize,
    pub spp_total: usize,
    pub width: usize,
    pub height: usize,
    pub seconds: f64,
    pub camera: String,
}

#[derive(Default)]
struct State {
    p: Progress,
    /// 線形の平均(RGB)
    lin: Vec<f32>,
    rgb8: Vec<u8>,
    exposure: f32,
    cancel: bool,
    started: Option<Instant>,
}

/// プラグイン本体。形状(メッシュ)は共有の `Geom` から引く。`Clone` は同じ状態を指す
#[derive(Clone)]
pub struct Render {
    geom: Arc<Mutex<Geom>>,
    state: Arc<Mutex<State>>,
}

impl Render {
    pub fn new(geom: Arc<Mutex<Geom>>) -> Render {
        Render {
            geom,
            state: Arc::default(),
        }
    }

    pub fn progress(&self) -> Progress {
        self.state.lock().expect("lock").p.clone()
    }

    pub fn running(&self) -> bool {
        self.state.lock().expect("lock").p.running
    }

    /// 今の画像(幅・高さ・RGB8)。まだ描いていなければ None
    pub fn image(&self) -> Option<(usize, usize, Vec<u8>)> {
        let s = self.state.lock().expect("lock");
        (!s.rgb8.is_empty()).then(|| (s.p.width, s.p.height, s.rgb8.clone()))
    }

    /// 線形の画像(EXR 用)
    pub fn linear(&self) -> Option<(usize, usize, Vec<f32>)> {
        let s = self.state.lock().expect("lock");
        (!s.lin.is_empty()).then(|| (s.p.width, s.p.height, s.lin.clone()))
    }

    pub fn cancel(&self) {
        self.state.lock().expect("lock").cancel = true;
    }

    /// 終わるまで待つ(テスト・スクリプト用)
    pub fn wait(&self) {
        while self.running() {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
}
