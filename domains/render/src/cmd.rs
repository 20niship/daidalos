//! `rd.*` コマンド。`rd.start` は別スレッドでレンダリングを始めてすぐ返る(進捗は `Render::progress`)。

use std::path::PathBuf;
use std::time::Instant;

use daidalos_command::{CommandError, Exec, Handler};
use daidalos_contrib::NativePlugin;
use daidalos_core::Document;
use daidalos_core::components::{Category, Kind};
use serde_json::{Value, json};

use crate::image;
use crate::scene::{self, camera_default, to_camera};
use crate::trace::{self, Accum};
use crate::{Appearance, Camera, Render, RenderRecord, RenderSettings, State, cameras, settings};

pub const COMMANDS: [&str; 10] = [
    "rd.camera",
    "rd.material",
    "rd.sun",
    "rd.env",
    "rd.start",
    "rd.save",
    "rd.movie",
    "rd.export",
    "rd.walkkey",
    "rd.usd",
];

type R = Result<Value, CommandError>;

fn fail<T>(msg: impl Into<String>) -> Result<T, CommandError> {
    Err(CommandError::Failed(msg.into()))
}

impl NativePlugin for Render {}

fn num(cx: &Exec, k: &str) -> Option<f64> {
    cx.args().get(k).and_then(Value::as_f64)
}

fn text(cx: &Exec, k: &str) -> Option<String> {
    cx.args()
        .get(k)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(String::from)
}

fn point(s: &str) -> Result<[f64; 3], CommandError> {
    let v: Vec<f64> = s.split(',').filter_map(|t| t.trim().parse().ok()).collect();
    match v[..] {
        [x, y, z] => Ok([x, y, z]),
        _ => fail(format!("点 {s:?} は \"x,y,z\"(m)の形で渡してください")),
    }
}

/// "#rrggbb"(sRGB)→ 線形の色
fn hex(s: &str) -> Result<[f32; 3], CommandError> {
    let t = s.trim_start_matches('#');
    if t.len() != 6 || !t.chars().all(|c| c.is_ascii_hexdigit()) {
        return fail(format!("色 {s:?} は #rrggbb の形で渡してください"));
    }
    let c = |i: usize| u8::from_str_radix(&t[i..i + 2], 16).unwrap_or(0) as f32 / 255.0;
    Ok([c(0), c(2), c(4)].map(|v| v.powf(2.2)))
}

/// 設定の要素を取る(なければ作る)
fn ensure_settings(cx: &mut Exec) -> Result<(daidalos_core::ElementId, RenderSettings), CommandError> {
    match settings(cx.doc()) {
        (Some(i), s) => Ok((i, s)),
        (None, s) => {
            let id = cx.create(None, "レンダー設定", "レンダー設定", None)?;
            Ok((id, s))
        }
    }
}

impl Handler for Render {
    fn call(&self, command: &str, cx: &mut Exec<'_>) -> R {
        match command {
            "rd.camera" => self.camera(cx),
            "rd.material" => {
                let Some(key) = text(cx, "target") else {
                    return fail("target(Wall・Roof・Equipment などの種類か、カテゴリ名)が必要です");
                };
                let color = hex(&text(cx, "color").unwrap_or_else(|| "#cccccc".into()))?;
                let (rough, metal) = (
                    num(cx, "rough").unwrap_or(0.6) as f32,
                    num(cx, "metal").unwrap_or(0.0) as f32,
                );
                if !(0.0..=1.0).contains(&rough) || !(0.0..=1.0).contains(&metal) {
                    return fail("rough と metal は 0〜1 です");
                }
                let texture = text(cx, "texture").unwrap_or_default();
                // 同じ対象は上書きする
                let old = cx
                    .doc()
                    .query::<(&daidalos_core::ElementId, &Appearance)>()
                    .iter()
                    .find(|(_, a)| a.key == key)
                    .map(|(i, _)| *i);
                let id = match old {
                    Some(i) => i,
                    None => cx.create(None, &format!("マテリアル {key}"), "マテリアル", None)?,
                };
                cx.set(
                    id,
                    Appearance {
                        key: key.clone(),
                        color,
                        rough,
                        metal,
                        texture,
                        opacity: num(cx, "opacity").unwrap_or(1.0).clamp(0.0, 1.0) as f32,
                    },
                )?;
                // 実時間の 3D にも色を反映する: 種類名かカテゴリ名が一致する要素に Tint(sRGB)を付ける
                let srgb = {
                    let t = text(cx, "color").unwrap_or_else(|| "#cccccc".into());
                    let t = t.trim_start_matches('#');
                    let c = |i: usize| u8::from_str_radix(&t[i..i + 2], 16).unwrap_or(0) as f32 / 255.0;
                    [c(0), c(2), c(4), 1.0]
                };
                let hits: Vec<_> = cx
                    .doc()
                    .query::<(&daidalos_core::ElementId, Option<&Kind>, Option<&Category>)>()
                    .iter()
                    .filter(|(_, k, c)| k.is_some_and(|k| format!("{k:?}") == key) || c.is_some_and(|c| c.0 == key))
                    .map(|(i, _, _)| *i)
                    .collect();
                for id in &hits {
                    cx.set(*id, daidalos_core::components::Tint(srgb))?;
                }
                Ok(
                    json!({"message": format!("{key} のマテリアル: 粗さ {rough}・金属 {metal}({} 要素に色を適用)", hits.len())}),
                )
            }
            "rd.sun" => {
                let (id, mut s) = ensure_settings(cx)?;
                if let Some(v) = num(cx, "month") {
                    s.month = v as u32;
                }
                if let Some(v) = num(cx, "day") {
                    s.day = v as u32;
                }
                if let Some(v) = num(cx, "hour") {
                    s.hour = v;
                }
                if let Some(v) = num(cx, "lat") {
                    s.lat = v;
                }
                if let Some(v) = num(cx, "lon") {
                    s.lon = v;
                }
                if !(1..=12).contains(&s.month) || !(1..=31).contains(&s.day) || !(0.0..24.0).contains(&s.hour) {
                    return fail("月は 1〜12、日は 1〜31、時刻は 0〜24 です");
                }
                let sky = scene::sky_of(&s);
                cx.set(id, s.clone())?;
                Ok(
                    json!({"message": format!("{}月{}日 {:.0}:{:02.0}(緯度 {:.1}°): 太陽高度 {:.0}°", s.month, s.day, s.hour.floor(), s.hour.fract() * 60.0, s.lat, (sky.sun[2] as f64).asin().to_degrees())}),
                )
            }
            "rd.env" => {
                let (id, mut s) = ensure_settings(cx)?;
                if let Some(v) = text(cx, "sky") {
                    if !["晴天", "曇天", "夕景"].contains(&v.as_str()) {
                        return fail("sky は 晴天 / 曇天 / 夕景 のどれかです");
                    }
                    s.sky = v;
                }
                if let Some(v) = text(cx, "lighting") {
                    if !["太陽と空", "太陽のみ", "人工"].contains(&v.as_str()) {
                        return fail("lighting は 太陽と空 / 太陽のみ / 人工 のどれかです");
                    }
                    s.lighting = v;
                }
                if let Some(v) = text(cx, "background") {
                    if !["空", "単色", "透明"].contains(&v.as_str()) {
                        return fail("background は 空 / 単色 / 透明 のどれかです");
                    }
                    s.background = v;
                }
                if let Some(v) = num(cx, "exposure") {
                    s.exposure = v;
                }
                if let Some(v) = num(cx, "width") {
                    s.width = (v as usize).clamp(16, 7680);
                }
                if let Some(v) = num(cx, "height") {
                    s.height = (v as usize).clamp(16, 4320);
                }
                if let Some(v) = num(cx, "spp") {
                    s.spp = (v as usize).clamp(1, 65536);
                }
                if let Some(v) = cx.args().get("denoise").and_then(Value::as_bool) {
                    s.denoise = v;
                }
                cx.set(id, s.clone())?;
                Ok(
                    json!({"message": format!("{}、露出 {}、{}×{}・{} spp", s.sky, s.exposure, s.width, s.height, s.spp)}),
                )
            }
            "rd.start" => self.start(cx),
            "rd.save" => self.save(cx),
            "rd.movie" => self.movie(cx),
            "rd.export" => self.export(cx),
            "rd.walkkey" => {
                // 経路のキーフレームを 1 つ足す(平面のクリック)。clear = true で経路を消す
                let id = match crate::walkthrough(cx.doc()) {
                    Some((i, _)) => i,
                    None => cx.create(None, "ウォークスルー", "ウォークスルー", None)?,
                };
                let mut w = crate::walkthrough(cx.doc()).map(|x| x.1).unwrap_or_default();
                // 時刻が揃っていないときは作り直す(キーの数に合わせる)
                if w.times.len() != w.keys.len() {
                    w.times.clear();
                }
                let timed = !w.times.is_empty();
                if cx.args().get("clear").and_then(Value::as_bool).unwrap_or(false) {
                    w.keys.clear();
                    w.times.clear();
                } else if let Some(i) = num(cx, "index").map(|i| i as usize) {
                    // キーフレームの編集: 位置(x0・y0・offset)・時刻(time 秒)・削除(delete)
                    if i >= w.keys.len() {
                        return fail(format!("キーフレーム {i} がありません({} 点)", w.keys.len()));
                    }
                    if cx.args().get("delete").and_then(Value::as_bool).unwrap_or(false) {
                        w.keys.remove(i);
                        if timed {
                            w.times.remove(i);
                        }
                    } else {
                        if let Some(x) = num(cx, "x0") {
                            w.keys[i][0] = x;
                        }
                        if let Some(y) = num(cx, "y0") {
                            w.keys[i][1] = y;
                        }
                        if let Some(z) = num(cx, "offset") {
                            w.keys[i][2] = z;
                        }
                        if let Some(t) = num(cx, "time") {
                            if !timed {
                                // 初めて時刻を決めるとき、今の等速の時刻を全キーに入れる
                                let mut acc = 0.0;
                                w.times = (0..w.keys.len())
                                    .map(|k| {
                                        if k > 0 {
                                            acc += (0..3)
                                                .map(|c| (w.keys[k][c] - w.keys[k - 1][c]).powi(2))
                                                .sum::<f64>()
                                                .sqrt()
                                                / crate::WALK_SPEED;
                                        }
                                        acc
                                    })
                                    .collect();
                            }
                            w.times[i] = t;
                        }
                    }
                } else {
                    let (Some(x), Some(y)) = (num(cx, "x0"), num(cx, "y0")) else {
                        return fail("x0・y0(平面のクリック)が必要です");
                    };
                    w.keys.push([x, y, num(cx, "offset").unwrap_or(1.6)]);
                    if timed {
                        // 時刻つきの経路への追加は、直前の時刻 + 区間の長さ / 歩行速度
                        let n = w.keys.len();
                        let l = (0..3)
                            .map(|c| (w.keys[n - 1][c] - w.keys[n - 2][c]).powi(2))
                            .sum::<f64>()
                            .sqrt();
                        w.times.push(w.times[n - 2] + (l / crate::WALK_SPEED).max(0.1));
                    }
                }
                let n = w.keys.len();
                cx.set(id, w)?;
                Ok(json!({"message": format!("ウォークスルーのキーフレーム {n} 点")}))
            }
            "rd.usd" => {
                let Some(p) = text(cx, "path") else {
                    return fail("path(出力先の .usda)が必要です");
                };
                let geom = self.geom.lock().expect("lock");
                let (np, ni) =
                    crate::usd::write(cx.doc(), &geom, std::path::Path::new(&p)).map_err(CommandError::Failed)?;
                Ok(
                    json!({"message": format!("USD に書き出し: 形状の原型 {np} 個を {ni} 個の要素がインスタンスで参照({p})"), "path": p}),
                )
            }
            _ => Err(CommandError::NotImplemented(command.into())),
        }
    }
}

impl Render {
    fn camera(&self, cx: &mut Exec) -> R {
        let kind = text(cx, "kind").unwrap_or_else(|| "外観".into());
        if !["外観", "内観", "鳥瞰"].contains(&kind.as_str()) {
            return fail("kind は 外観 / 内観 / 鳥瞰 のどれかです");
        }
        let b = scene::bounds(cx.doc());
        if b.is_empty() && (text(cx, "pos").is_none() || text(cx, "target").is_none()) {
            return fail("形状がありません。pos と target(\"x,y,z\" m)を指定してください");
        }
        let d = if b.is_empty() {
            scene::Camera3 {
                pos: [0.0; 3],
                target: [0.0; 3],
                focal: 28.0,
            }
        } else {
            camera_default(&kind, &b)
        };
        let mut pos = text(cx, "pos").map_or(Ok(d.pos), |s| point(&s))?;
        let mut target = text(cx, "target").map_or(Ok(d.target), |s| point(&s))?;
        // 平面の 2 クリック(視点 → 目標点)。高さは offset(目の高さ)
        if let (Some(x0), Some(y0), Some(x1), Some(y1)) = (num(cx, "x0"), num(cx, "y0"), num(cx, "x1"), num(cx, "y1")) {
            if (x1 - x0).hypot(y1 - y0) < 1e-6 {
                return fail("視点と目標点が同じ位置です");
            }
            let h = num(cx, "offset").unwrap_or(1.6);
            pos = [x0, y0, h];
            target = [x1, y1, h];
        }
        let focal = num(cx, "focal").unwrap_or(d.focal);
        if focal < 8.0 || focal > 400.0 {
            return fail("焦点距離は 8〜400 mm です");
        }
        let n = cameras(cx.doc()).len();
        let name = text(cx, "name").unwrap_or_else(|| format!("{kind} {}", n + 1));
        let id = cx.create(None, &format!("カメラ {name}"), "カメラ", None)?;
        cx.set(
            id,
            Camera {
                name: name.clone(),
                kind,
                pos,
                target,
                focal,
            },
        )?;
        let (sid, mut s) = ensure_settings(cx)?;
        s.active = name.clone();
        cx.set(sid, s.clone())?;
        // ビュー一覧(プロジェクトブラウザ)に出る保存ビューも作る
        let vid = cx.create(None, &name, "ビュー", None)?;
        let mut vw = camera_view(pos, target, focal);
        // 保存ビューにレンダー設定(解像度・日時・照明・背景・露出)を持たせる
        let r = &mut vw.ext.render;
        r.width = s.width as u32;
        r.height = s.height as u32;
        r.exposure = s.exposure;
        (r.month, r.day, r.hour, r.lat, r.lon) = (s.month, s.day, s.hour, s.lat, s.lon);
        if !s.lighting.is_empty() {
            r.lighting = s.lighting.clone();
        }
        if !s.background.is_empty() {
            r.background = s.background.clone();
        }
        cx.set(vid, vw)?;
        Ok(json!({"message": format!("カメラ {name}({focal:.0} mm)を追加"), "view": "rd:render", "id": id.0}))
    }

    /// 設定と使うカメラ(名前の指定 → 設定の active → 先頭 → 既定の外観)
    fn pick(&self, doc: &Document, name: Option<String>) -> Result<(RenderSettings, Camera), String> {
        let (_, s) = settings(doc);
        let cams = cameras(doc);
        let want = name.unwrap_or_else(|| s.active.clone());
        if let Some((_, c)) = cams.iter().find(|(_, c)| c.name == want).or(cams.first()) {
            return Ok((s, c.clone()));
        }
        let b = scene::bounds(doc);
        if b.is_empty() {
            return Err("形状がありません".into());
        }
        let d = camera_default("外観", &b);
        Ok((
            s,
            Camera {
                name: "外観 南東".into(),
                kind: "外観".into(),
                pos: d.pos,
                target: d.target,
                focal: d.focal,
            },
        ))
    }

    fn start(&self, cx: &mut Exec) -> R {
        let wait = cx.args().get("wait").and_then(Value::as_bool).unwrap_or(false);
        self.render_now_opt(cx, wait)
    }

    fn render_now(&self, cx: &mut Exec) -> R {
        self.render_now_opt(cx, true)
    }

    fn render_now_opt(&self, cx: &mut Exec, wait: bool) -> R {
        if self.running() {
            return fail("レンダリング中です(終わるのを待つか、中止してください)");
        }
        let (mut s, cam) = self.pick(cx.doc(), text(cx, "camera")).map_err(CommandError::Failed)?;
        if let Some(v) = num(cx, "spp") {
            s.spp = (v as usize).clamp(1, 65536);
        }
        if let Some(v) = num(cx, "width") {
            s.width = (v as usize).clamp(16, 7680);
        }
        if let Some(v) = num(cx, "height") {
            s.height = (v as usize).clamp(16, 4320);
        }
        let sc = {
            let geom = self.geom.lock().expect("lock");
            scene::build_scene(cx.doc(), &geom).ok_or_else(|| CommandError::Failed("形状がありません".into()))?
        };
        let sky = scene::sky_of(&s);
        let tcam = to_camera(&cam);
        {
            let mut st = self.state.lock().expect("lock");
            *st = State {
                p: crate::Progress {
                    version: st.p.version + 1,
                    running: true,
                    spp_done: 0,
                    spp_total: s.spp,
                    width: s.width,
                    height: s.height,
                    seconds: 0.0,
                    camera: cam.name.clone(),
                },
                exposure: s.exposure as f32 * 0.5,
                started: Some(Instant::now()),
                ..State::default()
            };
        }
        let state = self.state.clone();
        let (w, h, spp, dn) = (s.width, s.height, s.spp, s.denoise);
        let tris = sc.triangles();
        std::thread::spawn(move || {
            let mut acc = Accum::new(w, h);
            let mut next = 1;
            while acc.spp < spp {
                if state.lock().expect("lock").cancel {
                    break;
                }
                let n = next.min(spp - acc.spp);
                trace::pass(&sc, &tcam, &sky, &mut acc, n);
                next = (next * 2).min(16.max(spp / 8));
                let lin = acc.mean();
                let mut st = state.lock().expect("lock");
                st.rgb8 = image::tonemap(&lin, st.exposure);
                st.lin = lin;
                st.p.spp_done = acc.spp;
                st.p.version += 1;
                st.p.seconds = st.started.map_or(0.0, |t| t.elapsed().as_secs_f64());
            }
            let mut st = state.lock().expect("lock");
            if dn && acc.spp == spp {
                st.lin = image::denoise(&st.lin, w, h, spp);
                st.rgb8 = image::tonemap(&st.lin, st.exposure);
            }
            st.p.running = false;
            st.p.version += 1;
            st.p.seconds = st.started.map_or(0.0, |t| t.elapsed().as_secs_f64());
        });
        if wait {
            self.wait();
        }
        Ok(
            json!({"message": format!("パストレース開始: {} {}×{}・{} spp({} 三角形)", cam.name, w, h, spp, tris), "view": "rd:render"}),
        )
    }

    fn save(&self, cx: &mut Exec) -> R {
        let n = crate::history(cx.doc()).len() + 1;
        let path = PathBuf::from(text(cx, "path").unwrap_or_else(|| format!("renders/render-{n:03}.png")));
        self.save_to(cx, path)
    }

    fn save_to(&self, cx: &mut Exec, path: PathBuf) -> R {
        if self.running() {
            return fail("レンダリング中です。終わってから保存してください");
        }
        let (Some((w, h, rgb)), Some((_, _, lin))) = (self.image(), self.linear()) else {
            return fail("保存する画像がありません(先に rd.start)");
        };
        let p = self.progress();
        let n = crate::history(cx.doc()).len() + 1;
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir).map_err(|e| CommandError::Failed(format!("{}: {e}", dir.display())))?;
        }
        match path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_lowercase)
            .as_deref()
        {
            Some("exr") => image::write_exr(&path, w, h, &lin),
            Some("png") | None => image::write_png(&path, w, h, &rgb),
            Some(e) => Err(format!("拡張子 .{e} は書けません(png か exr)")),
        }
        .map_err(CommandError::Failed)?;
        let (tw, th) = (48, (48 * h / w).max(1));
        let id = cx.create(None, &format!("画像 {n}"), "パース履歴", None)?;
        cx.set(
            id,
            RenderRecord {
                camera: p.camera,
                width: w,
                height: h,
                spp: p.spp_done,
                seconds: p.seconds,
                path: path.display().to_string(),
                tw,
                th,
                thumb: image::thumb(&rgb, w, h, tw, th),
            },
        )?;
        Ok(
            json!({"message": format!("画像を保存: {}({w}×{h}・{} spp)", path.display(), p.spp_done), "path": path.display().to_string()}),
        )
    }

    /// 画像・動画の統一の書き出し。画像は描いて(完了まで待って)保存、動画は連番 + mp4
    fn export(&self, cx: &mut Exec) -> R {
        let Some(path) = text(cx, "path") else {
            return fail("path(画像はファイル、動画はフォルダ)が必要です");
        };
        if text(cx, "range").as_deref() == Some("動画") {
            return self.movie(cx);
        }
        let fmt = text(cx, "format").unwrap_or_else(|| "png".into());
        let path = if std::path::Path::new(&path).extension().is_some() {
            path
        } else {
            format!("{path}.{fmt}")
        };
        self.render_now(cx)?;
        self.save_to(cx, PathBuf::from(path))
    }

    /// 使うカメラを中心の周りに回して、連番画像(PNG)を書き、ffmpeg があれば mp4 にする
    fn movie(&self, cx: &mut Exec) -> R {
        if self.running() {
            return fail("レンダリング中です");
        }
        let Some(dir) = text(cx, "dir").or_else(|| text(cx, "path")) else {
            return fail("dir(連番画像を書くフォルダ)が必要です");
        };
        let (mut s, cam) = self.pick(cx.doc(), text(cx, "camera")).map_err(CommandError::Failed)?;
        let fps = num(cx, "fps").unwrap_or(24.0).clamp(1.0, 120.0);
        let walk = crate::walkthrough(cx.doc()).map(|w| w.1).filter(|w| w.keys.len() >= 2);
        // 枚数の既定: 経路があれば 再生時間 × fps、なければ 24 枚
        let frames = num(cx, "frames")
            .or_else(|| walk.as_ref().map(|w| (w.duration() * fps).round()))
            .unwrap_or(24.0)
            .clamp(2.0, 3600.0) as usize;
        s.spp = num(cx, "spp").unwrap_or(4.0).clamp(1.0, 4096.0) as usize;
        s.width = num(cx, "width").unwrap_or(320.0).clamp(16.0, 3840.0) as usize;
        s.height = num(cx, "height").unwrap_or(180.0).clamp(16.0, 2160.0) as usize;
        let sc = {
            let geom = self.geom.lock().expect("lock");
            scene::build_scene(cx.doc(), &geom).ok_or_else(|| CommandError::Failed("形状がありません".into()))?
        };
        std::fs::create_dir_all(&dir).map_err(|e| CommandError::Failed(format!("{dir}: {e}")))?;
        let sky = scene::sky_of(&s);
        let b = scene::bounds(cx.doc());
        let c = [(b.min[0] + b.max[0]) / 2.0, (b.min[1] + b.max[1]) / 2.0];
        let (dx, dy) = (cam.pos[0] - c[0], cam.pos[1] - c[1]);
        let (r, a0) = (dx.hypot(dy), dy.atan2(dx));
        // 経路があればその上を等速で、なければ 90° の弧
        for f in 0..frames {
            let t = f as f64 / (frames - 1) as f64;
            let cam2 = match &walk {
                Some(w) => {
                    // 時刻つきの経路は時刻どおりの速さ、なければ等速
                    let (pos, target) = w.pose_at(t * w.duration()).expect("2 点以上");
                    Camera {
                        pos,
                        target,
                        ..cam.clone()
                    }
                }
                None => {
                    let a = a0 + std::f64::consts::FRAC_PI_2 * t;
                    Camera {
                        pos: [c[0] + r * a.cos(), c[1] + r * a.sin(), cam.pos[2]],
                        ..cam.clone()
                    }
                }
            };
            let tcam = to_camera(&cam2);
            let mut acc = Accum::new(s.width, s.height);
            trace::pass(&sc, &tcam, &sky, &mut acc, s.spp);
            let rgb = image::tonemap(&acc.mean(), s.exposure as f32 * 0.5);
            image::write_png(
                &PathBuf::from(&dir).join(format!("frame_{:04}.png", f + 1)),
                s.width,
                s.height,
                &rgb,
            )
            .map_err(CommandError::Failed)?;
        }
        let out = PathBuf::from(&dir).join("walkthrough.mp4");
        let enc = std::process::Command::new("ffmpeg")
            .args(["-y", "-loglevel", "error", "-framerate", &fps.to_string(), "-i"])
            .arg(PathBuf::from(&dir).join("frame_%04d.png"))
            .args(["-vf", "scale=trunc(iw/2)*2:trunc(ih/2)*2", "-pix_fmt", "yuv420p"])
            .stderr(std::process::Stdio::null())
            .arg(&out)
            .status();
        let video = match enc {
            Ok(st) if st.success() => format!("、{} にエンコード", out.display()),
            Ok(_) => "(ffmpeg が失敗: 連番画像だけ書きました)".into(),
            Err(_) => "(ffmpeg が見つからないので連番画像だけ書きました)".into(),
        };
        Ok(
            json!({"message": format!("ウォークスルー {frames} 枚を {dir} に書き出し{video}"), "frames": frames, "video": out.exists()}),
        )
    }
}

/// カメラ(視点・目標・35 mm 判の焦点距離)を、保存ビューの 3D カメラにする
pub fn camera_view(pos: [f64; 3], target: [f64; 3], focal: f64) -> daidalos_view::ViewDef {
    let d = [pos[0] - target[0], pos[1] - target[1], pos[2] - target[2]];
    let dist = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt().max(1e-6);
    let mut v = daidalos_view::ViewDef::default();
    v.camera.target = target;
    v.camera.distance = dist;
    v.camera.yaw = d[1].atan2(d[0]);
    v.camera.pitch = (d[2] / dist).asin();
    v.camera.fov_y = 2.0 * (12.0 / focal).atan();
    v
}
