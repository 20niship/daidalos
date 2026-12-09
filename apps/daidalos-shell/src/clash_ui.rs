//! 干渉チェックの画面: 2 つのセット(カテゴリ)を選び、結果の表の行をクリックすると該当箇所へズームする。

use daidalos_core::ElementId;
use daidalos_core::components::{Category, Name};
use daidalos_geom::bvh::Bvh;
use daidalos_geom::{Aabb, Geometry};
use egui::Context;

use crate::app::Shell;

pub struct Row {
    pub a: ElementId,
    pub b: ElementId,
    pub na: String,
    pub nb: String,
    pub depth_mm: f64,
    pub at: [f64; 3],
}

pub struct ClashUi {
    pub open: bool,
    pub set_a: String,
    pub set_b: String,
    pub tol_mm: f64,
    pub rows: Vec<Row>,
    pub sel: Option<usize>,
    pub msg: String,
}

impl Default for ClashUi {
    fn default() -> Self {
        Self {
            open: false,
            set_a: String::new(),
            set_b: String::new(),
            tol_mm: 5.0,
            rows: vec![],
            sel: None,
            msg: String::new(),
        }
    }
}

/// カテゴリ `a` の要素と `b` の要素の外接箱の干渉(めり込み `tol_mm` 超)。同じセット同士なら重複を除く
pub fn find(doc: &daidalos_core::Document, a: &str, b: &str, tol_mm: f64) -> Vec<Row> {
    let all: Vec<(ElementId, String, String, Aabb)> = doc
        .query::<(&ElementId, &Category, &Name, &Geometry)>()
        .iter()
        .map(|(i, c, n, g)| (*i, c.0.clone(), n.0.clone(), g.bounds))
        .collect();
    let bvh = Bvh::new(all.iter().filter(|x| x.1 == b).map(|x| (x.0, x.3)).collect());
    let info = |i: ElementId| all.iter().find(|x| x.0 == i).expect("検索済み");
    let mut out = Vec::new();
    for x in all.iter().filter(|x| x.1 == a) {
        for o in bvh.query(&x.3) {
            if o == x.0 || (a == b && o < x.0) {
                continue;
            }
            let y = info(o);
            let ov: Vec<f64> = (0..3)
                .map(|k| x.3.max[k].min(y.3.max[k]) - x.3.min[k].max(y.3.min[k]))
                .collect();
            let depth = ov.iter().cloned().fold(f64::INFINITY, f64::min) * 1e3;
            if depth > tol_mm {
                out.push(Row {
                    a: x.0,
                    b: o,
                    na: x.2.clone(),
                    nb: y.2.clone(),
                    depth_mm: depth,
                    at: [0, 1, 2].map(|k| (x.3.min[k].max(y.3.min[k]) + x.3.max[k].min(y.3.max[k])) / 2.0),
                });
            }
        }
    }
    out.sort_by(|p, q| q.depth_mm.total_cmp(&p.depth_mm));
    out
}

impl Shell {
    pub fn clash_open(&mut self, id: &str) -> bool {
        if id != "io.clash" {
            return false;
        }
        let c = self.app.categories();
        let u = &mut self.clash;
        u.open = true;
        if u.set_a.is_empty() {
            u.set_a = c.first().cloned().unwrap_or_default();
            u.set_b = c.get(1).cloned().unwrap_or_default();
        }
        true
    }

    pub fn clash_run(&mut self) {
        let u = &self.clash;
        let rows = find(&self.app.doc, &u.set_a, &u.set_b, u.tol_mm);
        self.clash.msg = format!("{} 件の干渉({} × {})", rows.len(), self.clash.set_a, self.clash.set_b);
        self.clash.rows = rows;
        self.clash.sel = None;
    }

    /// 行を選ぶ: 2 要素を選択してその位置へズーム
    pub fn clash_pick(&mut self, i: usize) {
        let Some(r) = self.clash.rows.get(i) else { return };
        let (a, b, at) = (r.a, r.b, r.at);
        self.clash.sel = Some(i);
        self.app.view.selection = vec![a, b];
        let c = &mut self.app.view.camera;
        c.target = at;
        c.distance = 6.0;
    }

    pub fn clash_dialog(&mut self, ctx: &Context) {
        if !self.clash.open {
            return;
        }
        let cats = self.app.categories();
        let mut open = true;
        let (mut run, mut pick) = (false, None);
        let u = &mut self.clash;
        egui::Window::new("干渉チェック")
            .collapsible(false)
            .default_width(460.0)
            .anchor(egui::Align2::LEFT_BOTTOM, [80.0, -60.0])
            .open(&mut open)
            .show(ctx, |ui| {
                for (label, v) in [("セット A", &mut u.set_a), ("セット B", &mut u.set_b)] {
                    ui.horizontal(|ui| {
                        ui.label(label);
                        egui::ComboBox::from_id_salt(label)
                            .selected_text(v.clone())
                            .show_ui(ui, |ui| {
                                for c in &cats {
                                    ui.selectable_value(v, c.clone(), c);
                                }
                            });
                    });
                }
                ui.horizontal(|ui| {
                    ui.label("許容(mm)");
                    ui.add(egui::DragValue::new(&mut u.tol_mm).range(0.0..=500.0));
                    run = ui.button("チェック実行").clicked();
                });
                ui.label(&u.msg);
                egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                    for (i, r) in u.rows.iter().enumerate() {
                        let t = format!("{} × {}   {:.0} mm", r.na, r.nb, r.depth_mm);
                        if ui.selectable_label(u.sel == Some(i), t).clicked() {
                            pick = Some(i);
                        }
                    }
                });
            });
        self.clash.open = open;
        if run {
            self.clash_run();
        }
        if let Some(i) = pick {
            self.clash_pick(i);
        }
    }

    /// 台本の `clash <動詞>`
    pub fn clash_script(&mut self, rest: &str) -> Result<(), String> {
        let (verb, arg) = rest.split_once(' ').map_or((rest, ""), |(a, b)| (a, b.trim()));
        match verb {
            "open" => {
                self.clash_open("io.clash");
            }
            "a" => self.clash.set_a = arg.into(),
            "b" => self.clash.set_b = arg.into(),
            "tol" => self.clash.tol_mm = arg.parse().map_err(|_| "数値ではありません")?,
            "run" => self.clash_run(),
            "pick" => self.clash_pick(arg.parse().map_err(|_| "行番号が数値ではありません")?),
            v => return Err(format!("clash の動詞: {v}")),
        }
        Ok(())
    }
}
