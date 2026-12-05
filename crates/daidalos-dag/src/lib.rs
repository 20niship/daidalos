//! 導出 component の依存 DAG。変わった (要素, component) から、影響を受ける導出だけを再計算する。

use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

use daidalos_core::{Data, Document, ElementId};

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum DagError {
    #[error("循環しています: {}", .0.join(" → "))]
    Cycle(Vec<String>),
    #[error("component {0:?} は登録されていません")]
    Unregistered(String),
    #[error("component {component:?} にはすでに導出 {rule:?} が書き込みます")]
    Conflict { component: String, rule: String },
}

type Eval = Box<dyn Fn(&mut Document, ElementId) -> bool + Send + Sync>;

struct Rule {
    name: String,
    plugin: String,
    inputs: Vec<String>,
    output: String,
    eval: Eval,
    budget: Option<Duration>,
    deferred: bool,
    stat: Stat,
}

/// 実行回数と合計時間
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stat {
    pub count: u64,
    pub total: Duration,
}

impl Stat {
    fn add(&mut self, dt: Duration) {
        self.count += 1;
        self.total += dt;
    }
}

/// 1 回の再計算の結果
#[derive(Debug, Default)]
pub struct Report {
    /// 再計算した (導出名, 要素)
    pub evaluated: Vec<(String, ElementId)>,
    /// 予算超過のため、ジョブ側で実行すべき (導出名, 要素)。`Dag::run_deferred` に渡す
    pub deferred: Vec<(String, ElementId)>,
    pub per_rule: BTreeMap<String, Stat>,
    pub per_plugin: BTreeMap<String, Stat>,
    pub total: Duration,
}

#[derive(Default)]
pub struct Dag {
    rules: Vec<Rule>,
    /// 入力より先に出力が来ないように並べた rules の添字
    order: Vec<usize>,
}

impl Dag {
    pub fn new() -> Self {
        Self::default()
    }

    /// 導出を宣言する。`f` は同じ要素の `inputs` から `O` を作る(`None` なら `O` を外す)
    pub fn derive<O: Data>(
        &mut self,
        doc: &Document,
        name: &str,
        plugin: &str,
        inputs: &[&str],
        f: impl Fn(&Document, ElementId) -> Option<O> + Send + Sync + 'static,
    ) -> Result<(), DagError> {
        let output = doc
            .name_of::<O>()
            .ok_or_else(|| DagError::Unregistered(std::any::type_name::<O>().into()))?;
        if let Some(i) = inputs.iter().find(|i| doc.component_info(i).is_none()) {
            return Err(DagError::Unregistered((*i).into()));
        }
        if let Some(r) = self.rules.iter().find(|r| r.output == output) {
            return Err(DagError::Conflict {
                component: output.into(),
                rule: r.name.clone(),
            });
        }
        if let Some(path) = self.path(output, inputs) {
            return Err(DagError::Cycle(path));
        }
        let eval: Eval = Box::new(move |doc, id| {
            let new = f(doc, id);
            if new.as_ref() == doc.get::<O>(id) {
                return false;
            }
            doc.set_derived(id, new).expect("登録済みの component");
            true
        });
        self.rules.push(Rule {
            name: name.into(),
            plugin: plugin.into(),
            inputs: inputs.iter().map(|s| s.to_string()).collect(),
            output: output.into(),
            eval,
            budget: None,
            deferred: false,
            stat: Stat::default(),
        });
        self.sort();
        Ok(())
    }

    /// 1 要素あたりの時間の予算。超えた導出は以後ジョブ側に回す
    pub fn set_budget(&mut self, rule: &str, budget: Duration) {
        if let Some(r) = self.rules.iter_mut().find(|r| r.name == rule) {
            r.budget = Some(budget);
        }
    }

    /// 起動からの累計(`dev.profile` 用)
    pub fn stats(&self) -> impl Iterator<Item = (&str, &str, Stat)> {
        self.rules.iter().map(|r| (r.name.as_str(), r.plugin.as_str(), r.stat))
    }

    /// 前回から変わった component に依存する導出だけを、要素ごとに入力→出力の順で再計算する
    pub fn recompute(&mut self, doc: &mut Document) -> Report {
        let mut by_element: BTreeMap<ElementId, BTreeSet<String>> = BTreeMap::new();
        for (id, c) in doc.take_changes() {
            by_element.entry(id).or_default().insert(c);
        }
        let t0 = Instant::now();
        let mut report = Report::default();
        let order = std::mem::take(&mut self.order);
        for (id, mut changed) in by_element {
            if !doc.contains(id) {
                continue;
            }
            for &i in &order {
                if self.rules[i].inputs.iter().any(|c| changed.contains(c)) && self.run(doc, i, id, &mut report) {
                    changed.insert(self.rules[i].output.clone());
                }
            }
        }
        self.order = order;
        report.total = t0.elapsed();
        report
    }

    /// `Report::deferred` をまとめて実行する(ジョブのワーカーから呼ぶ)
    // ponytail: 後段の導出には伝えない。後段が要るなら結果を Tx で書いて次の recompute に乗せる
    pub fn run_deferred(&mut self, doc: &mut Document, work: &[(String, ElementId)]) -> Report {
        let t0 = Instant::now();
        let mut report = Report::default();
        for (name, id) in work {
            if let Some(i) = self.rules.iter().position(|r| &r.name == name)
                && doc.contains(*id)
            {
                self.eval(doc, i, *id, &mut report);
            }
        }
        report.total = t0.elapsed();
        report
    }

    fn run(&mut self, doc: &mut Document, i: usize, id: ElementId, report: &mut Report) -> bool {
        if self.rules[i].deferred {
            report.deferred.push((self.rules[i].name.clone(), id));
            return false;
        }
        self.eval(doc, i, id, report)
    }

    fn eval(&mut self, doc: &mut Document, i: usize, id: ElementId, report: &mut Report) -> bool {
        let r = &mut self.rules[i];
        let t = Instant::now();
        let changed = (r.eval)(doc, id);
        let dt = t.elapsed();
        r.stat.add(dt);
        report.per_rule.entry(r.name.clone()).or_default().add(dt);
        report.per_plugin.entry(r.plugin.clone()).or_default().add(dt);
        report.evaluated.push((r.name.clone(), id));
        if r.budget.is_some_and(|b| dt > b) {
            r.deferred = true;
        }
        changed
    }

    /// `output` から既存の導出をたどって `inputs` のどれかに着くなら、その経路
    fn path(&self, output: &str, inputs: &[&str]) -> Option<Vec<String>> {
        let mut stack = vec![vec![output.to_string()]];
        let mut seen = BTreeSet::new();
        while let Some(p) = stack.pop() {
            let last = p.last().expect("経路は空でない");
            if inputs.contains(&last.as_str()) {
                let mut p = p;
                p.push(output.into());
                return Some(p);
            }
            if !seen.insert(last.clone()) {
                continue;
            }
            for r in self.rules.iter().filter(|r| r.inputs.contains(last)) {
                let mut q = p.clone();
                q.push(r.output.clone());
                stack.push(q);
            }
        }
        None
    }

    fn sort(&mut self) {
        // 循環は追加時に拒否しているので、毎回出力が未確定の入力にならないものを選べば必ず並ぶ
        let mut left: Vec<usize> = (0..self.rules.len()).collect();
        self.order.clear();
        while !left.is_empty() {
            let pos = left
                .iter()
                .position(|&i| {
                    !left
                        .iter()
                        .any(|&j| j != i && self.rules[i].inputs.contains(&self.rules[j].output))
                })
                .expect("DAG に循環はない");
            self.order.push(left.remove(pos));
        }
    }
}
