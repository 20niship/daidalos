//! CAM `dd.cam`: 段取り・工具ライブラリ・面削り/輪郭/ポケット/穴あけの工具経路・高さマップでの加工シミュレーション・FANUC ポスト。
//! 部品は機械設計 `dd.mech` のフィーチャツリー(B-rep・スケッチ)から読む。

mod cmd;
mod model;
mod path;
mod post;
mod sim;
mod view;

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};

use daidalos_core::Document;
use daidalos_mech::Built;

pub use cmd::{COMMANDS, Cam, kind_label};
pub use model::{CamJob, Op, OpKind, PLUGIN, Tool, default_tools, job_of, register};
pub use path::{OUTLINE, DrillPt, Kind, Move, OpPath, offset, seconds};
pub use post::{NcStats, Post, check, nc};
pub use sim::{CELL, Sim, Summary};
pub use view::{panel, panel_wide, setup_html, sheet, side_panel};

/// 段取りから作った工具経路など(部品と段取りが変わると作り直す)
pub struct Plan {
    pub job: CamJob,
    pub built: Arc<Built>,
    pub paths: Vec<OpPath>,
    /// 工程ごとの加工時間(秒)
    pub secs: Vec<f64>,
}

pub fn plan(doc: &Document) -> Option<Result<Plan, String>> {
    let (_, job) = job_of(doc)?;
    Some(plan_of(doc, job))
}

pub fn plan_of(doc: &Document, job: CamJob) -> Result<Plan, String> {
    let part = doc
        .get::<daidalos_mech::Part>(job.part)
        .ok_or("部品がありません(機械設計で作った部品が必要です)")?;
    let built = daidalos_mech::build(part);
    if let Some((_, e)) = &built.error {
        return Err(format!("部品を作れません: {e}"));
    }
    let mut paths = Vec::new();
    let mut secs = Vec::new();
    for op in &job.ops {
        let p = path::generate(&job, &built, op).map_err(|e| format!("{}: {e}", op.name))?;
        secs.push(job.tool(op.tool).map_or(0.0, |t| path::seconds(t, &p)));
        paths.push(p);
    }
    Ok(Plan {
        job,
        built,
        paths,
        secs,
    })
}

impl Plan {
    pub fn nc(&self, post: &Post) -> String {
        post::nc(&self.job, &self.paths, post)
    }

    /// 加工シミュレーション(同じ内容ならキャッシュ)
    pub fn sim(&self) -> Arc<Sim> {
        // ponytail: キャッシュは捨てない。段取りを何度も変えるなら最近のものだけにする
        static CACHE: LazyLock<Mutex<HashMap<String, Arc<Sim>>>> = LazyLock::new(Mutex::default);
        let key = format!("{:?}{:?}", self.job, self.built.key);
        if let Some(s) = CACHE.lock().expect("lock").get(&key) {
            return s.clone();
        }
        let ps: Vec<(f64, &OpPath)> = self
            .job
            .ops
            .iter()
            .zip(&self.paths)
            .map(|(o, p)| (self.job.tool(o.tool).map_or(1.0, |t| t.dia / 2.0), p))
            .collect();
        let s = Arc::new(sim::run(&self.job, &self.built, &ps));
        CACHE.lock().expect("lock").insert(key, s.clone());
        s
    }
}
