//! パースの表示: パストレースの画像(画素を色つきの矩形にして図面に並べる)・進捗バー・履歴のサムネイルと、宣言的 UI のパネル。

use daidalos_core::Document;
use daidalos_view::{Anchor, Drawing, Item, Shape, rgb};
use serde_json::{Value, json};

use crate::{Camera, Render, cameras, history, image, settings};

/// 画面に出す画像の幅(画素)。これを超える画像は縮小して並べる
const SHOW_W: usize = 176;

fn rect(d: &mut Drawing, col: [f32; 4], x0: f64, y0: f64, x1: f64, y1: f64) {
    let ring = vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]];
    let tris = vec![[ring[0], ring[1], ring[2]], [ring[0], ring[2], ring[3]]];
    d.items.push(Item {
        id: None,
        color: col,
        shape: Shape::Fill {
            rings: vec![ring],
            tris,
        },
    });
}

fn px(v: &[u8], i: usize) -> [f32; 4] {
    [
        v[i * 3] as f32 / 255.0,
        v[i * 3 + 1] as f32 / 255.0,
        v[i * 3 + 2] as f32 / 255.0,
        1.0,
    ]
}

fn clock(s: f64) -> String {
    format!("{:02}:{:04.1}", (s / 60.0) as u32, s % 60.0)
}

pub fn sheet(doc: &Document, r: &Render) -> Option<Vec<Item>> {
    let (_, s) = settings(doc);
    let p = r.progress();
    let mut d = Drawing::default();
    let aspect = s.height as f64 / s.width as f64;
    let (dw, dh) = match r.image() {
        Some((w, h, _)) => {
            let dw = w.min(SHOW_W);
            (dw, ((dw * h) as f64 / w as f64).round().max(1.0) as usize)
        }
        None => (SHOW_W, (SHOW_W as f64 * aspect).round() as usize),
    };
    match r.image() {
        Some((w, h, rgb8)) => {
            let t = image::thumb(&rgb8, w, h, dw, dh);
            for y in 0..dh {
                // 同じ色が横に続くところは 1 枚にまとめる
                let mut x = 0;
                while x < dw {
                    let c = px(&t, y * dw + x);
                    let s0 = x;
                    while x < dw && px(&t, y * dw + x) == c {
                        x += 1;
                    }
                    let yy = (dh - 1 - y) as f64;
                    rect(&mut d, c, s0 as f64, yy, x as f64, yy + 1.0);
                }
            }
        }
        None => {
            for y in 0..dh {
                let t = y as f32 / dh as f32;
                rect(
                    &mut d,
                    [0.30 + 0.25 * t, 0.42 + 0.25 * t, 0.62 + 0.18 * t, 1.0],
                    0.0,
                    (dh - 1 - y) as f64,
                    dw as f64,
                    (dh - y) as f64,
                );
            }
            d.text(
                rgb(0xffffff),
                [dw as f64 / 2.0, dh as f64 / 2.0],
                5.0,
                "「レンダリング開始」でパストレースを始めます",
                Anchor::Center,
            );
        }
    }
    // 画像の上の表示(左上)と下の表示(右下)
    let white = rgb(0xffffff);
    let state = if p.running {
        "計算中".to_string()
    } else if p.spp_done > 0 && s.denoise && p.spp_done == p.spp_total {
        "デノイズ済み".into()
    } else if p.spp_done > 0 {
        "完了".into()
    } else {
        "未実行".into()
    };
    let hud = format!(
        "パストレース {} / {} spp ・ {} ・ {}",
        p.spp_done,
        p.spp_total.max(if p.spp_done == 0 { s.spp } else { 0 }),
        clock(p.seconds),
        state
    );
    rect(
        &mut d,
        [0.1, 0.12, 0.15, 0.78],
        2.0,
        dh as f64 - 8.0,
        2.0 + hud.chars().count() as f64 * 2.8 + 3.0,
        dh as f64 - 2.0,
    );
    d.text(white, [3.5, dh as f64 - 5.0], 3.4, &hud, Anchor::Left);
    let cam = camera_of(doc);
    let info = format!(
        "{}×{} ・ {:.0} mm ・ {}-{:02}-{:02} {:.0}:{:02.0} 東京 ・ {}",
        s.width,
        s.height,
        cam.as_ref().map_or(28.0, |c| c.focal),
        2027,
        s.month,
        s.day,
        s.hour.floor(),
        s.hour.fract() * 60.0,
        s.sky
    );
    let w = info.chars().count() as f64 * 2.6 + 4.0;
    rect(
        &mut d,
        [0.1, 0.12, 0.15, 0.78],
        dw as f64 - w - 2.0,
        2.0,
        dw as f64 - 2.0,
        8.0,
    );
    d.text(white, [dw as f64 - w, 5.0], 3.2, &info, Anchor::Left);
    // 進捗バー
    let frac = if p.spp_total > 0 {
        p.spp_done as f64 / p.spp_total as f64
    } else {
        0.0
    };
    rect(&mut d, rgb(0xd5dae0), 0.0, -6.0, dw as f64, -3.5);
    rect(&mut d, rgb(0x1f6fc4), 0.0, -6.0, dw as f64 * frac, -3.5);
    d.text(
        rgb(daidalos_view::plan::INK),
        [0.0, -9.5],
        3.4,
        &format!(
            "{} {} / {} spp({:.0} %)",
            if p.running { "計算中" } else { "完了" },
            p.spp_done,
            p.spp_total,
            frac * 100.0
        ),
        Anchor::Left,
    );
    // 履歴のサムネイル(新しい順に 4 枚まで)
    let hs = history(doc);
    for (k, (_, h)) in hs.iter().rev().take(4).enumerate() {
        let (cell, x0, y0) = (0.7, k as f64 * (h.tw as f64 * 0.7 + 4.0), -16.0);
        for y in 0..h.th {
            for x in 0..h.tw {
                let c = px(&h.thumb, y * h.tw + x);
                rect(
                    &mut d,
                    c,
                    x0 + x as f64 * cell,
                    y0 - (y + 1) as f64 * cell,
                    x0 + (x + 1) as f64 * cell + 0.02,
                    y0 - y as f64 * cell + 0.02,
                );
            }
        }
    }
    Some(d.items)
}

fn camera_of(doc: &Document) -> Option<Camera> {
    let (_, s) = settings(doc);
    let cs = cameras(doc);
    cs.iter()
        .find(|c| c.1.name == s.active)
        .or(cs.first())
        .map(|c| c.1.clone())
}

/// 右(プロパティ): カメラと出力
pub fn panel(doc: &Document, r: &Render) -> Value {
    let (_, s) = settings(doc);
    let p = r.progress();
    let mut ch = Vec::new();
    if let Some(c) = camera_of(doc) {
        ch.push(json!({"type": "kv", "rows": [
            ["カメラ", c.name],
            ["焦点距離", format!("{:.0} mm", c.focal)],
            ["視点高さ", format!("{:.1} m", c.pos[2])],
        ]}));
    }
    ch.push(json!({"type": "kv", "rows": [
        ["解像度", format!("{} × {}", s.width, s.height)],
        ["サンプル", format!("{} spp", s.spp)],
        ["デノイズ", if s.denoise { "オン(簡易)" } else { "オフ" }],
        ["形式", "PNG / EXR"],
    ]}));
    if p.spp_total > 0 {
        ch.push(json!({"type": "kv", "rows": [
            ["進捗", format!("{} / {} spp", p.spp_done, p.spp_total)],
            ["経過", clock(p.seconds)],
        ]}));
    }
    json!({"type": "section", "title": "レンダー", "children": ch})
}

/// 左: カメラ一覧・設定・操作・履歴
pub fn side_panel(doc: &Document, r: &Render) -> Value {
    let (_, s) = settings(doc);
    let p = r.progress();
    let cams: Vec<Vec<String>> = cameras(doc)
        .iter()
        .map(|(_, c)| {
            vec![
                if c.name == s.active {
                    format!("● {}", c.name)
                } else {
                    c.name.clone()
                },
                c.kind.clone(),
                format!("{:.0} mm", c.focal),
            ]
        })
        .collect();
    let mut ch = vec![json!({"type": "table", "columns": ["カメラ", "種類", "焦点"], "rows": cams})];
    ch.push(json!({"type": "kv", "rows": [
        ["解像度", format!("{} × {}", s.width, s.height)],
        ["サンプル", format!("{} spp", s.spp)],
        ["日時", format!("{}月{}日 {:.0}:{:02.0}", s.month, s.day, s.hour.floor(), s.hour.fract() * 60.0)],
        ["空", s.sky.clone()],
        ["露出", format!("{}", s.exposure)],
    ]}));
    ch.push(json!({"type": "kv", "rows": [[
        "進捗",
        if p.spp_total == 0 { "未実行".to_string() } else { format!("{} / {} spp({:.0} %){}", p.spp_done, p.spp_total, p.spp_done as f64 / p.spp_total as f64 * 100.0, if p.running { " 計算中" } else { "" }) }
    ]]}));
    for (l, c) in [("レンダリング開始", "rd.start"), ("画像を保存", "rd.save")] {
        ch.push(json!({"type": "button", "label": l, "command": c}));
    }
    let hs: Vec<Vec<String>> = history(doc)
        .iter()
        .rev()
        .map(|(_, h)| {
            vec![
                h.camera.clone(),
                format!("{}×{}", h.width, h.height),
                format!("{}", h.spp),
            ]
        })
        .collect();
    if !hs.is_empty() {
        ch.push(json!({"type": "table", "columns": ["履歴", "解像度", "spp"], "rows": hs}));
    }
    json!({"type": "section", "title": "レンダー設定", "children": ch})
}
