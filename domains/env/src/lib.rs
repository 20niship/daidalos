//! 環境 `dd.env`: 太陽位置、冬至の日影図・等時間日影図と規制の判定、天空率、日射量と太陽光の設置可能量、省エネ(BEI)の入力集計、日影図の PDF。
//! 日影は建物の形(壁)から表示のたびに計算する(結果は形と敷地のハッシュでキャッシュ)ので、建物が変わると自動で再計算される。

pub mod ads;
mod ads_book;
mod ads_cmd;
mod ads_view;
mod cmd;
pub mod pdf;
mod shadow;
mod solar;
pub mod sun;
mod view;

pub use cmd::{COMMANDS, Env};
pub use shadow::*;
pub use solar::{CLEARNESS, Insolation, Roof, annual, read_weather, roof};
pub use view::{panel, sheet, side_panel};

use daidalos_core::bevy_ecs;
use daidalos_core::bevy_ecs::component::Component;
use daidalos_core::{ComponentInfo, Document, ElementId};
use serde::{Deserialize, Serialize};

pub const PLUGIN: &str = "dd.env";

/// 形状(3D のアイソメ表示)の入力になる component
pub const GEOM_INPUTS: [&str; 2] = ["Block", "Lot"];

/// 建物ブロックは柱(下面〜上面)、敷地は薄い板。中空ブロックは形を作らない
pub fn spec(doc: &Document, id: ElementId) -> Option<daidalos_geom::Spec> {
    if let Some(b) = doc.get::<ads::Block>(id) {
        let (base, top) = (b.base, b.height());
        return (!b.hollow && b.poly.len() >= 3 && top > base).then(|| daidalos_geom::Spec::Slab {
            outline: b.poly.clone(),
            holes: vec![],
            top,
            thickness: top - base,
        });
    }
    let l = doc.get::<ads::Lot>(id)?;
    (l.boundary.len() >= 3).then(|| daidalos_geom::Spec::Slab {
        outline: l.boundary.clone(),
        holes: vec![],
        top: 0.0,
        thickness: 0.05,
    })
}

/// 敷地と日影規制の設定。`plane_h` と `limit5`・`limit10` が 0 なら用途地域の既定を使う
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Site {
    pub lat: f64,
    pub lon: f64,
    pub zone: String,
    pub plane_h: f64,
    pub limit5: f64,
    pub limit10: f64,
    /// 敷地境界(m、凸多角形)。空なら建物の外形を 5 m 広げた矩形
    pub boundary: Vec<[f64; 2]>,
    /// 天空率を測る点(m)。[0, 0, 0] なら敷地の北の境界の中央、GL + 1.5 m
    #[serde(default)]
    pub sky: [f64; 3],
    /// 日射量: 屋根の傾斜角(°)・晴天率・気象データのファイル(空なら晴天モデル)
    #[serde(default)]
    pub tilt: f64,
    #[serde(default = "clearness")]
    pub clearness: f64,
    #[serde(default)]
    pub weather: String,
    /// 日照条件(赤緯・時刻法・計算時間範囲)
    #[serde(default)]
    pub sun: sun::SunCond,
}

fn clearness() -> f64 {
    CLEARNESS
}

pub fn register(doc: &mut Document) {
    doc.register::<Site>(ComponentInfo::new("Site", PLUGIN))
        .expect("環境の component は重複しない");
    doc.register::<ads::Lot>(ComponentInfo::new("Lot", PLUGIN))
        .expect("重複しない");
    doc.register::<ads::Block>(ComponentInfo::new("Block", PLUGIN))
        .expect("重複しない");
    doc.register::<ads::Trace>(ComponentInfo::new("Trace", PLUGIN))
        .expect("重複しない");
}

/// 敷地の要素(なければ None)
pub fn site(doc: &Document) -> Option<(ElementId, Site)> {
    doc.query::<(&ElementId, &Site)>()
        .iter()
        .min_by_key(|(i, _)| **i)
        .map(|(i, s)| (*i, s.clone()))
}

/// 敷地の設定(なければ東京の準工業地域の既定)
pub fn site_or_default(doc: &Document) -> Site {
    let mut s = site_base(doc);
    // 与条件(Lot)があれば、緯度経度・用途地域・敷地境界(真北上の座標)はそちらを使う
    if let Some((_, l)) = ads::lot(doc) {
        s.lat = l.lat;
        s.lon = l.lon;
        s.zone = l.zone.clone();
        s.sun = l.sun;
        if l.boundary.len() >= 3 {
            s.boundary = l.boundary.iter().map(|p| ads::to_true(*p, l.north)).collect();
        }
    }
    s
}

fn site_base(doc: &Document) -> Site {
    site(doc).map(|s| s.1).unwrap_or(Site {
        lat: 35.68,
        lon: 139.77,
        zone: "準工業地域".into(),
        plane_h: 0.0,
        limit5: 0.0,
        limit10: 0.0,
        boundary: vec![],
        sky: [0.0; 3],
        tilt: 0.0,
        clearness: CLEARNESS,
        weather: String::new(),
        sun: sun::SunCond::default(),
    })
}

/// 建物と敷地から計算した日影の結果。キャッシュは 1 つだけ(建物か敷地が変わったら作り直す)
pub fn analysis(doc: &Document) -> Option<(Site, Building, std::sync::Arc<Iso>)> {
    use std::sync::{Arc, Mutex};
    static CACHE: Mutex<Option<(String, Arc<Iso>)>> = Mutex::new(None);
    let mut bs = ads::shade_buildings(doc);
    let b = match bs.len() {
        0 => {
            let b = building(doc)?;
            bs.push(b.clone());
            b
        }
        _ => Building {
            hull: shadow::hull(bs.iter().flat_map(|x| x.hull.clone()).collect()),
            height: bs.iter().map(|x| x.height).fold(0.0, f64::max),
        },
    };
    let s = site_or_default(doc);
    let zones = ads::shade_zones(doc, &s);
    let key = format!("{s:?}{bs:?}{zones:?}");
    let mut c = CACHE.lock().expect("lock");
    if let Some((k, iso)) = c.as_ref()
        && *k == key
    {
        return Some((s, b, iso.clone()));
    }
    let iso = Arc::new(shadow::isochrone_zoned(&s, &b, &bs, &zones, 2.0));
    *c = Some((key, iso.clone()));
    Some((s, b, iso))
}
