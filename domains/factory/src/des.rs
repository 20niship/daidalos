//! 離散事象シミュレーション(DES)。直列の工程 = 設備の並びを、有限バッファ・搬送時間つきで回す。
//! イベント優先度キュー + 固定シードの乱数なので、同じ入力なら同じ結果になる。

use std::cmp::Reverse;
use std::collections::{BinaryHeap, VecDeque};

use daidalos_core::components::Transform;
use daidalos_core::{Document, ElementId};

use crate::cmd::{inside, path_length};
use crate::model::{DesResult, Equipment, FlowPath, catalog_item, equipment, zone};

/// 設備 a の保守エリアで始まり b の保守エリアで終わる動線の長さ
fn flow_between(doc: &Document, a: (&Equipment, &Transform), b: (&Equipment, &Transform)) -> Option<f64> {
    let (za, zb) = (zone(a.0, a.1), zone(b.0, b.1));
    let mut v: Vec<_> = doc
        .query::<(&ElementId, &FlowPath)>()
        .iter()
        .map(|(i, f)| (*i, f.points.clone()))
        .collect();
    v.sort_by_key(|x| x.0);
    v.into_iter()
        .find(|(_, p)| inside(p[0], &za) && inside(*p.last().expect("2 点以上"), &zb))
        .map(|(_, p)| path_length(&p))
}

/// 入力
#[derive(Clone, Debug, PartialEq)]
pub struct Params {
    /// シミュレーションする時間(s)
    pub duration: f64,
    pub seed: u64,
    /// 投入間隔(s)
    pub interval: f64,
    /// 設備の手前のバッファ容量(個)
    pub buffer: usize,
    /// 搬送速度(m/s)
    pub speed: f64,
    /// 工程の並び(タグ)。空なら置いた順
    pub order: Vec<String>,
}

impl Default for Params {
    fn default() -> Self {
        Params {
            duration: 3600.0,
            seed: 1,
            interval: 60.0,
            buffer: 3,
            speed: 1.0,
            order: vec![],
        }
    }
}

/// 小さな乱数(splitmix64)。外部クレートに依存せず、環境が違っても同じ列
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 53) as f64
    }

    /// 正規分布(Box–Muller)
    fn normal(&mut self) -> f64 {
        let (u, v) = (self.next().max(1e-12), self.next());
        (-2.0 * u.ln()).sqrt() * (std::f64::consts::TAU * v).cos()
    }
}

#[derive(Default)]
struct Station {
    mean: f64,
    sd: f64,
    queue: VecDeque<(u32, f64)>,
    busy: Option<u32>,
    blocked: Option<(u32, f64)>,
    inflight: usize,
    busy_time: f64,
    blocked_time: f64,
    wait_sum: f64,
    wait_n: u32,
    done: u32,
    /// 次の設備までの搬送時間(s)
    transport: f64,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Ev {
    Arrive(usize, u32),
    Done(usize),
}

struct Sim {
    st: Vec<Station>,
    cap: usize,
    q: BinaryHeap<Reverse<(u64, u64, Ev)>>,
    seq: u64,
    rng: Rng,
    t_end: f64,
    born: Vec<f64>,
    wip: f64,
    wip_area: f64,
    last: f64,
    finished: u32,
    lead_sum: f64,
    interval: f64,
}

fn tick(t: f64) -> u64 {
    (t * 1e6).round() as u64
}

impl Sim {
    fn push(&mut self, t: f64, e: Ev) {
        self.seq += 1;
        self.q.push(Reverse((tick(t), self.seq, e)));
    }

    fn room(&self, i: usize) -> bool {
        self.st[i].queue.len() + self.st[i].inflight < self.cap
    }

    fn start(&mut self, i: usize, t: f64) {
        let s = &mut self.st[i];
        if s.busy.is_some() || s.blocked.is_some() {
            return;
        }
        let Some((job, tq)) = s.queue.pop_front() else { return };
        s.wait_sum += t - tq;
        s.wait_n += 1;
        // 加工時間は正規分布を平均の 30% 以上に切る
        let (mean, sd) = (s.mean, s.sd);
        let service = (mean + sd * self.rng.normal()).max(mean * 0.3);
        let s = &mut self.st[i];
        s.busy = Some(job);
        s.busy_time += service.min((self.t_end - t).max(0.0));
        self.push(t + service, Ev::Done(i));
        // 手前の枠が空いたので、上流で詰まっていた設備が動ける
        if i > 0 {
            self.unblock(i - 1, t);
        }
    }

    fn send(&mut self, i: usize, job: u32, t: f64) {
        self.st[i + 1].inflight += 1;
        let tt = self.st[i].transport;
        self.push(t + tt, Ev::Arrive(i + 1, job));
    }

    fn unblock(&mut self, i: usize, t: f64) {
        if let Some((job, since)) = self.st[i].blocked
            && self.room(i + 1)
        {
            self.st[i].blocked_time += t.min(self.t_end) - since.min(self.t_end);
            self.st[i].blocked = None;
            self.send(i, job, t);
            self.start(i, t);
        }
    }

    fn wip_to(&mut self, t: f64) {
        let t = t.min(self.t_end);
        self.wip_area += self.wip * (t - self.last).max(0.0);
        self.last = self.last.max(t);
    }

    fn event(&mut self, t: f64, e: Ev) {
        self.wip_to(t);
        let n = self.st.len();
        match e {
            // 先頭の設備への到着は外部からの投入だけ。手前が満杯なら捨てる(ロス)
            Ev::Arrive(0, job) => {
                self.push(t + self.interval, Ev::Arrive(0, job + 1));
                if self.st[0].queue.len() >= self.cap {
                    return;
                }
                self.born[job as usize] = t;
                self.wip += 1.0;
                self.st[0].queue.push_back((job, t));
                self.start(0, t);
            }
            Ev::Arrive(i, job) => {
                self.st[i].inflight -= 1;
                self.st[i].queue.push_back((job, t));
                self.start(i, t);
            }
            Ev::Done(i) => {
                let job = self.st[i].busy.take().expect("加工中");
                if i + 1 == n {
                    self.st[i].done += 1;
                    self.finished += 1;
                    self.wip -= 1.0;
                    self.lead_sum += t - self.born[job as usize];
                    self.start(i, t);
                } else if self.room(i + 1) {
                    self.st[i].done += 1;
                    self.send(i, job, t);
                    self.start(i, t);
                } else {
                    self.st[i].done += 1;
                    self.st[i].blocked = Some((job, t));
                }
            }
        }
    }
}

/// 設備の並びと入力から結果を出す。`progress` は 0〜1 を渡し、偽を返すと中断する
pub fn simulate(
    doc: &Document,
    p: &Params,
    progress: &dyn Fn(f32) -> bool,
) -> Result<Vec<(ElementId, DesResult)>, String> {
    // 工程 = 加工する設備(cycle.mean > 0)。順序はタグの指定か置いた順
    let all: Vec<_> = equipment(doc)
        .into_iter()
        .filter(|(_, e, _)| catalog_item(&e.catalog_id).is_some_and(|c| c.cycle.mean > 0.0))
        .collect();
    let line: Vec<_> = if p.order.is_empty() {
        all
    } else {
        p.order
            .iter()
            .map(|tag| {
                all.iter()
                    .find(|(_, e, _)| &e.tag == tag)
                    .cloned()
                    .ok_or(format!("工程の設備 {tag} がありません"))
            })
            .collect::<Result<_, _>>()?
    };
    if line.len() < 2 {
        return Err("工程が 2 台以上必要です(加工する設備を置いてください)".into());
    }
    if p.duration <= 0.0 || p.interval <= 0.0 || p.speed <= 0.0 || p.buffer == 0 {
        return Err("duration・interval・speed・buffer は正の値にしてください".into());
    }
    let st: Vec<Station> = line
        .iter()
        .enumerate()
        .map(|(i, (_, e, t))| {
            let c = catalog_item(&e.catalog_id).expect("上で確認");
            let next: &Transform = line.get(i + 1).map_or(t, |n| &n.2);
            // 搬送: 設備 i の保守エリアから i+1 の保守エリアへ描いた動線があればその長さ、なければ直交する通路(マンハッタン距離)
            let d = line
                .get(i + 1)
                .and_then(|n| flow_between(doc, (e, t), (&n.1, &n.2)))
                .unwrap_or(
                    (next.translation[0] - t.translation[0]).abs() + (next.translation[1] - t.translation[1]).abs(),
                );
            Station {
                mean: c.cycle.mean,
                sd: c.cycle.sd,
                transport: d / p.speed,
                ..Default::default()
            }
        })
        .collect();
    let jobs = (p.duration / p.interval).ceil() as usize + 2;
    let mut s = Sim {
        st,
        cap: p.buffer,
        q: BinaryHeap::new(),
        seq: 0,
        rng: Rng(p.seed),
        t_end: p.duration,
        born: vec![0.0; jobs + 1],
        wip: 0.0,
        wip_area: 0.0,
        last: 0.0,
        finished: 0,
        lead_sum: 0.0,
        interval: p.interval,
    };
    s.push(0.0, Ev::Arrive(0, 0));
    let mut n = 0u32;
    while let Some(Reverse((t, _, e))) = s.q.pop() {
        let t = t as f64 / 1e6;
        if t > p.duration {
            break;
        }
        s.event(t, e);
        n += 1;
        if n.is_multiple_of(256) && !progress((t / p.duration) as f32) {
            return Err("中断されました".into());
        }
    }
    s.wip_to(p.duration);
    let h = p.duration / 3600.0;
    let (tph, wip, lead) = (
        s.finished as f64 / h,
        s.wip_area / p.duration,
        if s.finished > 0 {
            s.lead_sum / s.finished as f64
        } else {
            0.0
        },
    );
    Ok(line
        .iter()
        .zip(&s.st)
        .map(|((id, ..), x)| {
            (
                *id,
                DesResult {
                    util: (x.busy_time / p.duration).min(1.0),
                    wait: if x.wait_n > 0 {
                        x.wait_sum / x.wait_n as f64
                    } else {
                        0.0
                    },
                    throughput: x.done as f64 / h,
                    blocked: (x.blocked_time / p.duration).min(1.0),
                    processed: x.done,
                    line_tph: tph,
                    wip,
                    lead,
                    seed: p.seed,
                    duration: p.duration,
                },
            )
        })
        .collect())
}
