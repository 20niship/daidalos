//! 計測(距離・角度・面積、スナップ付き)と課題(Issues / BCF)の画面。
//! 課題はアプリのメモリに持ち、BCF ファイルで入出力する。計測の点はビューポートのクリックと台本の `iss click` が同じ関数を通る。

use daidalos_io::bcf::{self, Comment, Issue, STATUSES, Viewpoint};
use daidalos_pointcloud::PointCloud;
use egui::{Context, Pos2, Stroke, pos2};

use crate::app::Shell;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Mode {
    #[default]
    Dist,
    Angle,
    Area,
}

impl Mode {
    fn label(self) -> &'static str {
        match self {
            Mode::Dist => "距離",
            Mode::Angle => "角度",
            Mode::Area => "面積",
        }
    }
    fn parse(s: &str) -> Option<Mode> {
        [Mode::Dist, Mode::Angle, Mode::Area]
            .into_iter()
            .find(|m| m.label() == s || format!("{m:?}").eq_ignore_ascii_case(s))
    }
}

/// 計測の結果(確定したもの)
#[derive(Clone, Debug, PartialEq)]
pub struct Measurement {
    pub mode: Mode,
    pub pts: Vec<[f64; 3]>,
    pub text: String,
}

#[derive(Default)]
pub struct IssuesUi {
    pub open: bool,
    pub measure: bool,
    pub mode: Mode,
    pub snap: bool,
    pub pts: Vec<[f64; 3]>,
    pub results: Vec<Measurement>,
    /// 直近のスナップの種類(状況表示用)
    pub snap_kind: String,
    pub issues: Vec<Issue>,
    pub sel: usize,
    pub comment: String,
    pub path: String,
    pub msg: String,
    /// 文書へ最後に保存した(または文書から読んだ)課題の JSON
    pub stored: String,
}

pub fn dist3(a: [f64; 3], b: [f64; 3]) -> f64 {
    (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f64>().sqrt()
}

/// `b` を頂点とする `a`-`b`-`c` の角(度)
pub fn angle_deg(a: [f64; 3], b: [f64; 3], c: [f64; 3]) -> f64 {
    let u: Vec<f64> = (0..3).map(|k| a[k] - b[k]).collect();
    let v: Vec<f64> = (0..3).map(|k| c[k] - b[k]).collect();
    let d: f64 = u.iter().zip(&v).map(|(x, y)| x * y).sum();
    let l = u.iter().map(|x| x * x).sum::<f64>().sqrt() * v.iter().map(|x| x * x).sum::<f64>().sqrt();
    if l == 0.0 {
        0.0
    } else {
        (d / l).clamp(-1.0, 1.0).acos().to_degrees()
    }
}

/// 平面(XY)に投影した多角形の面積(靴ひも公式)
pub fn area_xy(p: &[[f64; 3]]) -> f64 {
    let n = p.len();
    (0..n)
        .map(|i| p[i][0] * p[(i + 1) % n][1] - p[(i + 1) % n][0] * p[i][1])
        .sum::<f64>()
        .abs()
        / 2.0
}

pub fn measure_text(mode: Mode, p: &[[f64; 3]]) -> String {
    match mode {
        Mode::Dist => {
            let h = (p[1][0] - p[0][0]).hypot(p[1][1] - p[0][1]);
            format!(
                "距離 {:.3} m(水平 {h:.3} m、高低差 {:.3} m)",
                dist3(p[0], p[1]),
                p[1][2] - p[0][2]
            )
        }
        Mode::Angle => format!("角度 {:.2}°", angle_deg(p[0], p[1], p[2])),
        Mode::Area => {
            let per: f64 = (0..p.len()).map(|i| dist3(p[i], p[(i + 1) % p.len()])).sum();
            format!("面積 {:.3} m²(周長 {per:.3} m)", area_xy(p))
        }
    }
}

impl Mode {
    fn need(self) -> usize {
        match self {
            Mode::Dist => 2,
            Mode::Angle => 3,
            Mode::Area => 3,
        }
    }
}

impl IssuesUi {
    /// 点を 1 つ置く。距離・角度は点が揃えば確定、面積は `finish` で確定
    pub fn add_point(&mut self, p: [f64; 3]) {
        self.pts.push(p);
        if self.mode != Mode::Area && self.pts.len() == self.mode.need() {
            self.finish();
        }
    }

    pub fn finish(&mut self) {
        if self.pts.len() >= self.mode.need() {
            let pts = std::mem::take(&mut self.pts);
            self.results.push(Measurement {
                mode: self.mode,
                text: measure_text(self.mode, &pts),
                pts,
            });
        }
    }
}

fn now() -> String {
    let s = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    // ponytail: 日付のみ(UTC)。時刻・タイムゾーンが要るなら chrono 等
    let (mut y, mut d) = (1970, s / 86400);
    loop {
        let n = if y % 4 == 0 && (y % 100 != 0 || y % 400 == 0) {
            366
        } else {
            365
        };
        if d < n {
            break;
        }
        d -= n;
        y += 1;
    }
    let leap = y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
    let ml = [31, if leap { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    let mut m = 0;
    while d >= ml[m] {
        d -= ml[m];
        m += 1;
    }
    format!("{y}-{:02}-{:02}", m + 1, d + 1)
}

impl Shell {
    pub fn iss_open(&mut self, id: &str) -> bool {
        match id {
            "io.issues" => self.iss.open = true,
            "io.measure" => {
                self.iss.measure = true;
                self.iss.snap = true;
                self.app.status = "計測: ビューポートをクリックして点を置く(Esc で取り消し)".into();
            }
            _ => return false,
        }
        true
    }

    /// 現在のカメラ
    fn viewpoint(&self) -> Viewpoint {
        let c = &self.app.view.camera;
        Viewpoint {
            target: c.target,
            yaw: c.yaw,
            pitch: c.pitch,
            distance: c.distance,
            ortho: c.ortho,
        }
    }

    fn goto_viewpoint(&mut self, v: &Viewpoint) {
        let c = &mut self.app.view.camera;
        (c.target, c.yaw, c.pitch, c.distance, c.ortho) = (v.target, v.yaw, v.pitch, v.distance, v.ortho);
    }

    /// 点群・要素の角にスナップした座標(ground は 2D のカーソル位置)。近くに何もなければ z = 0
    pub fn snap_point(&mut self, w: [f64; 2]) -> [f64; 3] {
        self.iss.snap_kind = "なし".into();
        if !self.iss.snap {
            return [w[0], w[1], 0.0];
        }
        let r = 0.5;
        let mut best: Option<(f64, [f64; 3], &str)> = None;
        let mut offer = |p: [f64; 3], kind| {
            let d = (p[0] - w[0]).hypot(p[1] - w[1]);
            if d <= r && best.is_none_or(|b| d < b.0) {
                best = Some((d, p, kind));
            }
        };
        for (g,) in self.app.doc.query::<(&daidalos_geom::Geometry,)>().iter() {
            let b = &g.bounds;
            for i in 0..8 {
                offer(
                    [
                        if i & 1 == 0 { b.min[0] } else { b.max[0] },
                        if i & 2 == 0 { b.min[1] } else { b.max[1] },
                        if i & 4 == 0 { b.min[2] } else { b.max[2] },
                    ],
                    "端点",
                );
            }
        }
        for (pc,) in self.app.doc.query::<(&PointCloud,)>().iter() {
            let Ok(o) = daidalos_pointcloud::octree::Octree::open(&pc.octree) else {
                continue;
            };
            let v = ([w[0] - r, w[1] - r, pc.min[2]], [w[0] + r, w[1] + r, pc.max[2]]);
            if let Ok(c) = o.select(Some(v), 400_000) {
                for p in c.pts {
                    offer(p, "点群");
                }
            }
        }
        match best {
            Some((_, p, k)) => {
                self.iss.snap_kind = k.into();
                p
            }
            None => [w[0], w[1], 0.0],
        }
    }

    /// ビューポートのクリック(計測中なら真で、ツールへは渡さない)
    pub fn measure_click(&mut self, w: [f64; 2]) -> bool {
        if !self.iss.measure {
            return false;
        }
        let p = self.snap_point(w);
        self.iss.add_point(p);
        self.app.status = format!(
            "計測 {}: 点 {} 個(スナップ: {})",
            self.iss.mode.label(),
            self.iss.pts.len(),
            self.iss.snap_kind
        );
        true
    }

    /// 平面図の上に計測の点と線を重ねる
    pub fn measure_overlay(&self, ui: &egui::Ui, rect: egui::Rect) {
        if !self.iss.measure && self.iss.results.is_empty() {
            return;
        }
        let ppp = ui.ctx().pixels_per_point();
        let q = |p: [f64; 3]| -> Option<Pos2> {
            let s = self.app.plan_px([p[0], p[1]])?;
            Some(pos2(rect.min.x + s[0] as f32 / ppp, rect.min.y + s[1] as f32 / ppp))
        };
        let pt = ui.painter();
        let draw = |ps: &[[f64; 3]], closed: bool, col: egui::Color32, label: Option<&str>, row: f32| {
            let v: Vec<Pos2> = ps.iter().filter_map(|p| q(*p)).collect();
            for w in v.windows(2) {
                pt.line_segment([w[0], w[1]], Stroke::new(2.0, col));
            }
            if closed && v.len() > 2 {
                pt.line_segment([v[v.len() - 1], v[0]], Stroke::new(2.0, col));
            }
            for p in &v {
                pt.circle(*p, 4.0, col, Stroke::new(1.0, egui::Color32::WHITE));
            }
            if let (Some(l), Some(m)) = (label, v.first()) {
                pt.text(
                    *m + egui::vec2(8.0, -10.0 - 15.0 * row),
                    egui::Align2::LEFT_BOTTOM,
                    l,
                    egui::FontId::proportional(13.0),
                    col,
                );
            }
        };
        for (i, m) in self.iss.results.iter().enumerate() {
            draw(
                &m.pts,
                m.mode == Mode::Area,
                egui::Color32::from_rgb(230, 120, 20),
                Some(&m.text),
                i as f32,
            );
        }
        draw(&self.iss.pts, false, egui::Color32::from_rgb(20, 150, 230), None, 0.0);
    }

    /// 課題をプロジェクトの文書(.dai)と同期する。文書が変わっていれば(開く・Undo)読み直し、編集があれば(入力中でなければ)保存する
    fn iss_sync(&mut self, ctx: &Context) {
        let d = serde_json::to_string(&daidalos_io::bcf::stored_issues(&self.app.doc)).unwrap_or_default();
        if d != self.iss.stored {
            self.iss.issues = daidalos_io::bcf::stored_issues(&self.app.doc);
            self.iss.sel = self.iss.sel.min(self.iss.issues.len().saturating_sub(1));
            self.iss.stored = d;
            return;
        }
        let cur = serde_json::to_string(&self.iss.issues).unwrap_or_default();
        if cur != self.iss.stored && ctx.memory(|m| m.focused().is_none()) {
            self.iss.stored = cur.clone();
            self.run_args("io.issues.store", serde_json::json!({"json": cur}));
            // 保存の通知で状態欄を上書きしない
        }
    }

    pub fn iss_dialogs(&mut self, ctx: &Context) {
        self.iss_sync(ctx);
        if self.iss.measure {
            let mut open = true;
            egui::Window::new("計測")
                .collapsible(false)
                .anchor(egui::Align2::RIGHT_TOP, [-12.0, 80.0])
                .open(&mut open)
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        for m in [Mode::Dist, Mode::Angle, Mode::Area] {
                            if ui.selectable_label(self.iss.mode == m, m.label()).clicked() {
                                self.iss.mode = m;
                                self.iss.pts.clear();
                            }
                        }
                    });
                    ui.checkbox(&mut self.iss.snap, "スナップ(点群・要素の端点)");
                    ui.label(format!(
                        "置いた点 {} / {}{}",
                        self.iss.pts.len(),
                        self.iss.mode.need(),
                        if self.iss.mode == Mode::Area { " 以上" } else { "" }
                    ));
                    ui.horizontal(|ui| {
                        if ui.button("確定").clicked() {
                            self.iss.finish();
                        }
                        if ui.button("取り消し").clicked() {
                            self.iss.pts.clear();
                        }
                        if ui.button("結果を消す").clicked() {
                            self.iss.results.clear();
                        }
                    });
                    ui.separator();
                    for m in &self.iss.results {
                        ui.label(&m.text);
                    }
                });
            if !open {
                self.iss.measure = false;
                self.iss.pts.clear();
            }
        }
        if self.iss.open {
            self.issues_window(ctx);
        }
    }

    fn issues_window(&mut self, ctx: &Context) {
        let mut open = true;
        let vp = self.viewpoint();
        let mut goto: Option<Viewpoint> = None;
        let iss = &mut self.iss;
        let notes: Vec<String> = iss.results.iter().map(|m| m.text.clone()).collect();
        egui::Window::new("課題(Issues / BCF)")
            .collapsible(false)
            .default_width(440.0)
            .anchor(egui::Align2::LEFT_TOP, [80.0, 120.0])
            .open(&mut open)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if ui.button("新規課題").clicked() {
                        iss.issues.push(Issue {
                            guid: bcf::new_guid(iss.issues.len() as u64),
                            title: format!("課題 {}", iss.issues.len() + 1),
                            status: STATUSES[0].into(),
                            priority: "Normal".into(),
                            created: now(),
                            viewpoint: Some(vp.clone()),
                            note: notes.join(" / "),
                            ..Default::default()
                        });
                        iss.sel = iss.issues.len() - 1;
                    }
                    if ui.button("選択を削除").clicked() && iss.sel < iss.issues.len() {
                        iss.issues.remove(iss.sel);
                        iss.sel = iss.sel.saturating_sub(1);
                    }
                });
                egui::ScrollArea::vertical().max_height(110.0).show(ui, |ui| {
                    for (i, s) in iss.issues.iter().enumerate() {
                        if ui
                            .selectable_label(iss.sel == i, format!("[{}] {}", s.status, s.title))
                            .clicked()
                        {
                            iss.sel = i;
                        }
                    }
                });
                ui.separator();
                if let Some(s) = iss.issues.get_mut(iss.sel) {
                    ui.horizontal(|ui| {
                        ui.label("題名");
                        ui.text_edit_singleline(&mut s.title);
                    });
                    ui.horizontal(|ui| {
                        ui.label("状態");
                        for st in STATUSES {
                            ui.selectable_value(&mut s.status, st.to_string(), st);
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("優先度");
                        for p in ["Low", "Normal", "High"] {
                            ui.selectable_value(&mut s.priority, p.to_string(), p);
                        }
                        ui.label("担当");
                        ui.text_edit_singleline(&mut s.assignee);
                    });
                    ui.label("説明");
                    ui.text_edit_multiline(&mut s.description);
                    if !s.note.is_empty() {
                        ui.label(format!("計測: {}", s.note));
                    }
                    ui.horizontal(|ui| {
                        if ui.button("現在のビューを保存").clicked() {
                            s.viewpoint = Some(vp.clone());
                        }
                        if ui
                            .add_enabled(s.viewpoint.is_some(), egui::Button::new("このビューへ移動"))
                            .clicked()
                        {
                            goto = s.viewpoint.clone();
                        }
                        if ui.button("計測結果を添付").clicked() {
                            s.note = notes.join(" / ");
                        }
                    });
                    ui.separator();
                    for c in &s.comments {
                        ui.label(format!("{} {}: {}", c.date, c.author, c.text));
                    }
                    ui.horizontal(|ui| {
                        ui.text_edit_singleline(&mut iss.comment);
                        if ui.button("コメント追加").clicked() && !iss.comment.is_empty() {
                            s.comments.push(Comment {
                                author: "me".into(),
                                date: now(),
                                text: std::mem::take(&mut iss.comment),
                            });
                        }
                    });
                }
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label("BCF");
                    ui.text_edit_singleline(&mut iss.path);
                });
                ui.horizontal(|ui| {
                    if ui.button("BCF 書き出し").clicked() {
                        iss.msg = match bcf::write_bcf(&iss.path, &iss.issues) {
                            Ok(()) => format!("{} 件を書き出しました", iss.issues.len()),
                            Err(e) => e,
                        };
                    }
                    if ui.button("BCF 読み込み").clicked() {
                        iss.msg = match bcf::read_bcf(&iss.path) {
                            Ok(v) => {
                                let n = v.len();
                                iss.issues.extend(v);
                                format!("{n} 件を読み込みました")
                            }
                            Err(e) => e,
                        };
                    }
                });
                if !iss.msg.is_empty() {
                    ui.label(&iss.msg);
                }
            });
        self.iss.open = open;
        if let Some(v) = goto {
            self.goto_viewpoint(&v);
        }
    }

    /// 台本の `iss <動詞> …`
    pub fn iss_script(&mut self, rest: &str) -> Result<(), String> {
        let (verb, arg) = rest.split_once(' ').map_or((rest, ""), |(a, b)| (a, b.trim()));
        let n = |s: &str| s.parse::<f64>().map_err(|_| format!("{s} は数値ではありません"));
        match verb {
            "open" => {
                self.iss_open(if arg == "measure" { "io.measure" } else { "io.issues" });
            }
            "close" => {
                self.iss.open = false;
                self.iss.measure = false;
            }
            "mode" => self.iss.mode = Mode::parse(arg).ok_or("mode: dist / angle / area")?,
            "snap" => self.iss.snap = arg != "off",
            "click" => {
                let v: Vec<&str> = arg.split_whitespace().collect();
                if v.len() < 2 {
                    return Err("iss click <x> <y>".into());
                }
                if !self.measure_click([n(v[0])?, n(v[1])?]) {
                    return Err("計測を開いてください".into());
                }
            }
            "finish" => self.iss.finish(),
            // ViewCube の操作(右クリックメニューと同じ状態を直接変える)
            "cube" => match arg {
                "sethome" => self.cube.home = Some(self.app.view.camera),
                "resethome" => self.cube.home = None,
                "home" => {
                    if let Some(h) = self.cube.home {
                        self.app.view.camera = h;
                    }
                }
                "lock" => {
                    let c = &self.app.view.camera;
                    self.cube.lock = Some((c.yaw, c.pitch));
                }
                "unlock" => self.cube.lock = None,
                "ortho" => self.app.view.camera.ortho = !self.app.view.camera.ortho,
                a => return Err(format!("cube: {a}")),
            },
            // `iss secdrag <面 0-5> <dx px> <dy px>`: 断面ボックスの面の取っ手をドラッグする(マウスと同じ経路)
            "secdrag" => {
                let v: Vec<&str> = arg.split_whitespace().collect();
                if v.len() < 3 {
                    return Err("iss secdrag <面> <dx> <dy>".into());
                }
                let k = n(v[0])? as usize;
                let h = self
                    .section_handles_pub()
                    .into_iter()
                    .find(|h| h.0 == k)
                    .ok_or("その面の取っ手がありません")?;
                let (dx, dy) = (n(v[1])?, n(v[2])?);
                use daidalos_viewer::{Button, Input};
                self.section_event(&Input::Down(Button::Left, h.1[0], h.1[1]));
                self.section_event(&Input::Move(h.1[0] + dx, h.1[1] + dy));
                self.section_event(&Input::Up(Button::Left, h.1[0] + dx, h.1[1] + dy));
            }
            "new" => {
                let k = self.iss.issues.len();
                self.iss.issues.push(Issue {
                    guid: bcf::new_guid(k as u64),
                    title: arg.into(),
                    status: STATUSES[0].into(),
                    priority: "Normal".into(),
                    created: now(),
                    viewpoint: Some(self.viewpoint()),
                    note: self
                        .iss
                        .results
                        .iter()
                        .map(|m| m.text.clone())
                        .collect::<Vec<_>>()
                        .join(" / "),
                    ..Default::default()
                });
                self.iss.sel = k;
            }
            "status" | "comment" | "desc" | "assignee" => {
                let s = self.iss.issues.get_mut(self.iss.sel).ok_or("課題がありません")?;
                match verb {
                    "status" => s.status = arg.into(),
                    "desc" => s.description = arg.into(),
                    "assignee" => s.assignee = arg.into(),
                    _ => s.comments.push(Comment {
                        author: "me".into(),
                        date: now(),
                        text: arg.into(),
                    }),
                }
            }
            "export" => {
                bcf::write_bcf(arg, &self.iss.issues)?;
                self.iss.path = arg.into();
                self.iss.msg = format!("{} 件を書き出しました", self.iss.issues.len());
            }
            "import" => {
                let v = bcf::read_bcf(arg)?;
                self.iss.msg = format!("{} 件を読み込みました", v.len());
                self.iss.issues.extend(v);
                self.iss.path = arg.into();
            }
            v => return Err(format!("iss の動詞: {v}")),
        }
        // 台本では描画を待たずに保存する
        let cur = serde_json::to_string(&self.iss.issues).unwrap_or_default();
        if cur != self.iss.stored {
            self.iss.stored = cur.clone();
            self.run_args("io.issues.store", serde_json::json!({"json": cur}));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 計測の値() {
        assert!((dist3([0.0; 3], [3.0, 4.0, 0.0]) - 5.0).abs() < 1e-9);
        assert!((angle_deg([1.0, 0.0, 0.0], [0.0; 3], [0.0, 1.0, 0.0]) - 90.0).abs() < 1e-9);
        assert!((area_xy(&[[0.0; 3], [4.0, 0.0, 0.0], [4.0, 3.0, 0.0], [0.0, 3.0, 0.0]]) - 12.0).abs() < 1e-9);
    }

    #[test]
    fn 点が揃えば確定する() {
        let mut u = IssuesUi::default();
        u.add_point([0.0; 3]);
        assert!(u.results.is_empty());
        u.add_point([1.0, 0.0, 0.0]);
        assert_eq!(u.results.len(), 1);
        assert!(u.results[0].text.contains("1.000"));
        u.mode = Mode::Area;
        for p in [[0.0; 3], [2.0, 0.0, 0.0], [0.0, 2.0, 0.0]] {
            u.add_point(p);
        }
        assert_eq!(u.results.len(), 1);
        u.finish();
        assert!(u.results[1].text.contains("2.000 m²"));
    }
}
