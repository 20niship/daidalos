//! 計画([`Plan`])を純粋に作り、dry_run は返すだけ・実行は同じ計画を書くので、プレビューと結果が一致する。

use std::collections::{BTreeMap, BTreeSet, HashMap};

use daidalos_command::{CommandError, Exec};
use daidalos_core::components::{Category, Kind, Level, Name};
use daidalos_core::edit::{self, Xf};
use daidalos_core::{Document, ElementId};
use daidalos_geom::Geometry;
use daidalos_testkit::{Diameter, Line, Size, System, Trim};
use serde_json::{Value, json};

use crate::Fitting;
use crate::conn::*;
use crate::fitting::{self, Seg};

const TEMP: u64 = 1 << 62;

#[derive(Clone, Copy, Debug)]
pub enum Xform {
    Move(V3),
    Rotate { c: [f64; 2], rad: f64 },
}

impl Xform {
    fn disp(&self, p: V3) -> V3 {
        match *self {
            Xform::Move(d) => d,
            Xform::Rotate { c, rad } => {
                let (s, co) = rad.sin_cos();
                let (x, y) = (p[0] - c[0], p[1] - c[1]);
                [c[0] + x * co - y * s - p[0], c[1] + x * s + y * co - p[1], 0.0]
            }
        }
    }
    fn xf(&self) -> Xf {
        match *self {
            Xform::Move(d) => Xf::Move(d),
            Xform::Rotate { c, rad } => Xf::Rotate { c, rad },
        }
    }
}

#[derive(Clone, Debug)]
pub struct Opts {
    pub tol_mm: f64,
    pub diagonal: bool,
    pub min_len: f64,
    pub force: bool,
}

impl Default for Opts {
    fn default() -> Self {
        Opts {
            tol_mm: 2.0,
            diagonal: false,
            min_len: 0.05,
            force: false,
        }
    }
}

#[derive(Clone, Debug)]
struct W {
    id: ElementId,
    tmpl: ElementId,
    kind: Kind,
    a: V3,
    b: V3,
    w: f64,
    h: f64,
    round: bool,
    sys: String,
    sel: bool,
    dead: bool,
    new: bool,
    trim: [f64; 2],
    orig: (V3, V3),
}

#[derive(Clone, Debug, Default)]
struct N {
    pos: V3,
    ends: Vec<(usize, u8)>,
    onto: Vec<usize>,
    fit_sel: bool,
    d: V3,
    moving: bool,
}

#[derive(Clone, Debug)]
pub struct NewSeg {
    pub temp: ElementId,
    pub tmpl: ElementId,
    pub kind: Kind,
    pub a: V3,
    pub b: V3,
    pub w: f64,
    pub h: f64,
    pub round: bool,
    pub sys: String,
}

#[derive(Clone, Debug, Default)]
pub struct Plan {
    pub moved: Vec<(ElementId, V3, Option<[V3; 2]>)>,
    pub seg_set: Vec<(ElementId, V3, V3)>,
    pub seg_new: Vec<NewSeg>,
    pub seg_del: Vec<(ElementId, Kind)>,
    pub fit_del: Vec<(ElementId, String)>,
    pub fit_new: Vec<(Fitting, Kind, String, f64)>,
    pub trims: Vec<(ElementId, [f64; 2])>,
    /// 座標をそのまま変換する要素(機器・床置きの継手など)
    pub others: Vec<ElementId>,
    pub xf: Option<Xform>,
    pub warnings: Vec<String>,
    pub notes: Vec<String>,
    pub stretched: usize,
    pub select: Vec<ElementId>,
}

impl Plan {
    pub fn blocked(&self, o: &Opts) -> bool {
        !o.force && !self.warnings.is_empty()
    }
    fn count_fit(v: impl Iterator<Item = String>) -> BTreeMap<String, i64> {
        let mut m = BTreeMap::new();
        for k in v {
            *m.entry(k).or_default() += 1;
        }
        m
    }
    /// 状態バーに出す 1 行
    pub fn summary(&self, what: &str) -> String {
        let add = Self::count_fit(self.fit_new.iter().map(|f| f.0.kind.clone()));
        let del = Self::count_fit(self.fit_del.iter().map(|f| f.1.clone()));
        let g = |m: &BTreeMap<String, i64>, k: &str| m.get(k).copied().unwrap_or(0);
        let mut parts = Vec::new();
        if self.stretched > 0 {
            parts.push(format!("配管 {} 本が伸縮", self.stretched));
        }
        if !self.seg_new.is_empty() {
            parts.push(format!("配管 {} 本を追加", self.seg_new.len()));
        }
        if !self.seg_del.is_empty() {
            parts.push(format!("配管 {} 本を削除", self.seg_del.len()));
        }
        for (k, n) in [("elbow", "エルボ"), ("tee", "ティー"), ("reducer", "径違い")] {
            let (a, d) = (g(&add, k), g(&del, k));
            let moved = a.min(d);
            if moved > 0 {
                parts.push(format!("{n} {moved} 個を移動"));
            }
            if a > moved {
                parts.push(format!("{n} {} 個を追加", a - moved));
            }
            if d > moved {
                parts.push(format!("{n} {} 個を削除", d - moved));
            }
        }
        let tail = if parts.is_empty() {
            "接続先に変更なし".into()
        } else {
            parts.join("・")
        };
        format!("{what}: {tail}")
    }

    pub fn to_json(&self, added_ids: &HashMap<ElementId, ElementId>, fit_ids: &[ElementId]) -> Value {
        let mut moved: Vec<Value> = self
            .moved
            .iter()
            .map(|(id, d, line)| {
                let mut v = json!({"id": id.0, "delta": d});
                if let Some(l) = line {
                    v["start"] = json!(l[0]);
                    v["end"] = json!(l[1]);
                }
                v
            })
            .collect();
        moved.sort_by_key(|v| v["id"].as_u64());
        let mut added: Vec<Value> = Vec::new();
        for s in &self.seg_new {
            let mut v = json!({"kind": if s.kind == Kind::Duct {"duct"} else {"pipe"}, "start": s.a, "end": s.b, "system": s.sys,
                "size_mm": if s.round { json!(s.w * 1e3) } else { json!([s.w * 1e3, s.h * 1e3]) }});
            if let Some(r) = added_ids.get(&s.temp) {
                v["id"] = json!(r.0);
            }
            added.push(v);
        }
        for (i, (f, _, sys, _)) in self.fit_new.iter().enumerate() {
            let mut v = json!({"kind": f.kind, "at": f.b, "a": f.a, "c": f.c, "system": sys});
            if let Some(r) = fit_ids.get(i) {
                v["id"] = json!(r.0);
            }
            added.push(v);
        }
        let mut removed: Vec<Value> = self
            .seg_del
            .iter()
            .map(|(i, k)| json!({"id": i.0, "kind": if *k == Kind::Duct {"duct"} else {"pipe"}}))
            .collect();
        removed.extend(self.fit_del.iter().map(|(i, k)| json!({"id": i.0, "kind": k})));
        json!({"moved": moved, "added": added, "removed": removed, "warnings": self.warnings, "notes": self.notes})
    }
}

pub struct Ctx<'a> {
    doc: &'a Document,
    g: &'a Graph,
    o: &'a Opts,
    ws: Vec<W>,
    nodes: Vec<N>,
    sn: Vec<[usize; 2]>,
    next: u64,
    plan: Plan,
    sel_holders: Vec<bool>,
}

fn axes(v: V3, diag: bool) -> Vec<V3> {
    if diag {
        return if len(v) > 1e-4 { vec![v] } else { Vec::new() };
    }
    let mut ax = [0usize, 1, 2];
    ax.sort_by(|i, j| v[*j].abs().total_cmp(&v[*i].abs()));
    ax.iter()
        .filter(|&&k| v[k].abs() > 1e-4)
        .map(|&k| {
            let mut s = [0.0; 3];
            s[k] = v[k];
            s
        })
        .collect()
}

fn chain(pts: &mut Vec<V3>, to: V3, diag: bool) {
    let from = *pts.last().expect("始点");
    let mut p = from;
    for s in axes(sub(to, from), diag) {
        p = add(p, s);
        pts.push(p);
    }
    if let Some(l) = pts.last_mut()
        && dist(*l, to) < 1e-3
    {
        *l = to;
    }
}

fn parallel(a: V3, b: V3) -> bool {
    dot(unit(a), unit(b)).abs() > 0.999
}

impl<'a> Ctx<'a> {
    pub fn new(doc: &'a Document, g: &'a Graph, o: &'a Opts) -> Self {
        let ws = g
            .segs
            .iter()
            .map(|s| W {
                id: s.id,
                tmpl: s.id,
                kind: s.kind,
                a: s.a,
                b: s.b,
                w: s.w,
                h: s.h,
                round: s.round,
                sys: s.sys.clone(),
                sel: false,
                dead: false,
                new: false,
                trim: s.trim,
                orig: (s.a, s.b),
            })
            .collect();
        let nodes = g
            .nodes
            .iter()
            .map(|n| N {
                pos: n.pos,
                ends: n.ends.clone(),
                onto: n.onto.clone(),
                ..N::default()
            })
            .collect();
        Ctx {
            doc,
            g,
            o,
            ws,
            nodes,
            sn: g.seg_node.clone(),
            next: TEMP,
            plan: Plan::default(),
            sel_holders: vec![false; g.holders.len()],
        }
    }

    fn inward(&self, wi: usize, e: u8) -> V3 {
        let w = &self.ws[wi];
        if e == 0 {
            unit(sub(w.b, w.a))
        } else {
            unit(sub(w.a, w.b))
        }
    }

    fn name(&self, id: ElementId) -> String {
        crate::net::name_of(self.doc, id)
    }

    fn new_w(&mut self, tmpl: usize) -> usize {
        let mut w = self.ws[tmpl].clone();
        self.next += 1;
        w.id = ElementId(self.next);
        w.tmpl = self.ws[tmpl].tmpl;
        w.new = true;
        w.sel = false;
        w.trim = [0.0; 2];
        self.ws.push(w);
        self.sn.push([0, 0]);
        self.ws.len() - 1
    }

    /// 直管 `m` を点 `p` で 2 つに割る(後半は新しい直管)。`p` の節の番号を返す
    fn split(&mut self, m: usize, p: V3, node: Option<usize>) -> (usize, usize) {
        let nb = self.sn[m][1];
        let n2 = self.new_w(m);
        self.ws[n2].a = p;
        self.ws[n2].orig = (p, self.ws[m].b);
        self.ws[n2].new = true;
        self.ws[m].b = p;
        let ni = node.unwrap_or_else(|| {
            self.nodes.push(N { pos: p, ..N::default() });
            self.nodes.len() - 1
        });
        self.nodes[ni].ends.push((m, 1));
        self.nodes[ni].ends.push((n2, 0));
        for e in &mut self.nodes[nb].ends {
            if *e == (m, 1) {
                *e = (n2, 1);
            }
        }
        self.sn[m][1] = ni;
        self.sn[n2] = [ni, nb];
        (n2, ni)
    }

    /// 選択を直管・継手・機器ポート・機器本体に振り分ける
    pub fn select(&mut self, ids: &[ElementId], xf: &Xform) {
        let g = self.g;
        let mut groups: BTreeSet<String> = BTreeSet::new();
        for &id in ids {
            if let Some(&i) = g.seg_ix.get(&id) {
                self.ws[i].sel = true;
                self.plan.select.push(id);
                continue;
            }
            if let Some(ni) = g.nodes.iter().position(|n| n.fittings.contains(&id)) {
                self.nodes[ni].fit_sel = true;
                self.plan.select.push(id);
                continue;
            }
            if let Some(&h) = g.holder_ix.get(&id) {
                self.sel_holders[h] = true;
            }
            self.plan.others.push(id);
            self.plan.select.push(id);
            if let Some(t) = group_tag(self.doc, id) {
                groups.insert(t);
            }
        }
        if !groups.is_empty() {
            for id in self.doc.elements() {
                if let Some(t) = element_tag(self.doc, id)
                    && groups.iter().any(|g| t == *g || t.starts_with(&format!("{g}-")))
                    && !self.plan.others.contains(&id)
                {
                    self.plan.others.push(id);
                }
            }
            for (i, h) in g.holders.iter().enumerate() {
                if h.nozzle && groups.contains(&h.equip) {
                    self.sel_holders[i] = true;
                }
            }
        }
        self.plan.xf = Some(*xf);
    }

    fn node_disp(&mut self, xf: &Xform) {
        let rotate = matches!(xf, Xform::Rotate { .. });
        for ni in 0..self.nodes.len() {
            let n = &self.nodes[ni];
            let g = self.g;
            let holders: Vec<usize> = if ni < g.nodes.len() {
                g.nodes[ni].holders.clone()
            } else {
                Vec::new()
            };
            let sels: Vec<(usize, u8)> = n
                .ends
                .iter()
                .copied()
                .filter(|(w, _)| self.ws[*w].sel && !self.ws[*w].dead)
                .collect();
            let onto_sel = n.onto.iter().any(|m| self.ws[*m].sel);
            let sel_h = holders.iter().any(|h| self.sel_holders[*h]);
            let un_h = holders.iter().any(|h| !self.sel_holders[*h]);
            let moving = !sels.is_empty() || sel_h || n.fit_sel || onto_sel;
            if !moving {
                continue;
            }
            let base = xf.disp(n.pos);
            // 動かさない側の向き。T 字の主管は両向きの仮想の端として数える
            let mut uns: Vec<V3> = n
                .ends
                .iter()
                .filter(|(w, _)| !self.ws[*w].sel && !self.ws[*w].dead)
                .map(|&(w, e)| self.inward(w, e))
                .collect();
            for &m in &n.onto {
                if !self.ws[m].sel {
                    let ax = self.ws[m].b;
                    let u = unit(sub(ax, self.ws[m].a));
                    uns.push(u);
                    uns.push(mul(u, -1.0));
                }
            }
            let mut pass: Option<V3> = None;
            'p: for i in 0..uns.len() {
                for j in i + 1..uns.len() {
                    if dot(uns[i], uns[j]) < -0.999 {
                        pass = Some(uns[i]);
                        break 'p;
                    }
                }
            }
            let mut note = None;
            let d = if un_h && !sel_h {
                [0.0; 3]
            } else if rotate || onto_sel {
                base
            } else if sel_h || n.fit_sel {
                match pass {
                    Some(m) if len(sub(base, mul(m, dot(base, m)))) > 1e-6 => {
                        note = Some(
                            "ティー(分岐)は主管の上でしか動かせないので、主管に沿う成分だけを適用しました".to_string(),
                        );
                        mul(m, dot(base, m))
                    }
                    _ => base,
                }
            } else {
                let e0 = self.inward(sels[0].0, sels[0].1);
                let all_par = sels.iter().all(|&(w, e)| parallel(self.inward(w, e), e0));
                let mut d = base;
                if all_par && uns.iter().any(|u| !parallel(*u, e0)) {
                    d = sub(base, mul(e0, dot(base, e0)));
                }
                if let Some(m) = pass
                    && !parallel(e0, m)
                {
                    d = mul(m, dot(d, m));
                }
                d
            };
            if let Some(t) = note
                && !self.plan.notes.contains(&t)
            {
                self.plan.notes.push(t);
            }
            self.nodes[ni].d = d;
            self.nodes[ni].moving = true;
        }
    }

    /// 端点の移動に合わせて、軸が違う分の迂回(オフセット)を挟みながら直管を作り直す
    pub fn move_nodes(&mut self, xf: &Xform) {
        self.node_disp(xf);
        let rotate = matches!(xf, Xform::Rotate { .. });
        // T 字の途中に当たる端点が動くなら、主管をそこで割る
        for ni in 0..self.nodes.len() {
            if self.nodes[ni].moving && len(self.nodes[ni].d) > 1e-9 && !self.nodes[ni].onto.is_empty() {
                let has_sel = self.nodes[ni].ends.iter().any(|(w, _)| self.ws[*w].sel);
                let onto: Vec<usize> = self.nodes[ni].onto.clone();
                for m in onto {
                    if has_sel && !self.ws[m].sel && !self.ws[m].dead {
                        let p = self.nodes[ni].pos;
                        self.split(m, p, Some(ni));
                    }
                }
                self.nodes[ni].onto.clear();
            }
        }
        let count = self.ws.len();
        for wi in 0..count {
            if self.ws[wi].dead {
                continue;
            }
            let [na, nb] = self.sn[wi];
            let (ma, mb) = (self.nodes[na].moving, self.nodes[nb].moving);
            let sel = self.ws[wi].sel;
            if !ma && !mb && !sel {
                continue;
            }
            let (a, b) = (self.ws[wi].a, self.ws[wi].b);
            let a_end = if ma {
                add(self.nodes[na].pos, self.nodes[na].d)
            } else {
                a
            };
            let b_end = if mb {
                add(self.nodes[nb].pos, self.nodes[nb].d)
            } else {
                b
            };
            let (da, db) = (sub(a_end, a), sub(b_end, b));
            if len(da) < 1e-9 && len(db) < 1e-9 && !sel {
                continue;
            }
            if sel && rotate {
                self.set_pieces(wi, vec![a_end, b_end]);
                continue;
            }
            let body = if sel {
                match xf {
                    Xform::Move(d) => *d,
                    Xform::Rotate { .. } => [0.0; 3],
                }
            } else if len(sub(da, db)) < 1e-6 {
                da
            } else {
                [0.0; 3]
            };
            self.offset(wi, na, nb, a_end, b_end, da, db, body);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn offset(&mut self, wi: usize, na: usize, nb: usize, a_end: V3, b_end: V3, da: V3, db: V3, body: V3) {
        let diag = self.o.diagonal;
        let (a, b) = (self.ws[wi].a, self.ws[wi].b);
        let e = unit(sub(b, a));
        let boff = sub(body, mul(e, dot(body, e)));
        let a_body = add(add(a, mul(e, dot(da, e))), boff);
        let b_body = add(add(b, mul(e, dot(db, e))), boff);
        let (ja, jb) = (sub(a_end, a_body), sub(b_end, b_body));
        let lb = dot(sub(b_body, a_body), e);
        let bridge = lb.abs() < 1e-3 && self.nodes[na].ends.len() >= 2 && self.nodes[nb].ends.len() >= 2;
        if lb < self.o.min_len && !bridge {
            let n = self.name(self.ws[wi].tmpl);
            self.plan.warnings.push(if lb <= 0.0 {
                format!("{n} の長さが 0 以下({:.0} mm)になります", lb * 1e3)
            } else {
                format!("{n} が短くなりすぎます({:.0} mm)", lb * 1e3)
            });
        }
        // 迂回が他の管の向きと重なるなら、直管の途中にオフセットを置く
        let blocked = |this: &Self, n: usize, j: V3| -> bool {
            let Some(first) = axes(j, diag).first().copied() else {
                return false;
            };
            this.nodes[n]
                .ends
                .iter()
                .any(|&(x, xe)| x != wi && !this.ws[x].dead && parallel(this.inward(x, xe), first))
        };
        let s = (0.5 * lb).min(1.0);
        let mid_a = len(ja) > 1e-6 && blocked(self, na, ja) && lb > 0.2;
        let mid_b = len(jb) > 1e-6 && blocked(self, nb, jb) && lb > 0.2 && !mid_a;
        let mut pts = vec![a_end];
        if mid_a {
            pts.push(add(a_end, mul(e, s)));
            chain(&mut pts, add(a_body, mul(e, s)), diag);
        } else {
            chain(&mut pts, a_body, diag);
        }
        if mid_b {
            chain(&mut pts, sub(b_body, mul(e, s)), diag);
            chain(&mut pts, sub(b_end, mul(e, s)), diag);
            pts.push(b_end);
        } else {
            chain(&mut pts, b_body, diag);
            chain(&mut pts, b_end, diag);
        }
        self.set_pieces(wi, pts);
    }

    /// 折れ線 `pts`(始点側の節から終点側の節へ)で直管 `wi` を置き換える。最も長い軸方向の部分が元の ID を引き継ぐ
    fn set_pieces(&mut self, wi: usize, pts: Vec<V3>) {
        let mut p: Vec<V3> = Vec::new();
        for q in pts {
            if p.last().is_none_or(|l| dist(*l, q) > 1e-4) {
                p.push(q);
            }
        }
        let [na, nb] = self.sn[wi];
        if p.len() < 2 {
            self.ws[wi].dead = true;
            return;
        }
        let e = unit(sub(self.ws[wi].b, self.ws[wi].a));
        let k = (0..p.len() - 1)
            .max_by(|&i, &j| {
                let s = |x: usize| dot(sub(p[x + 1], p[x]), e);
                s(i).total_cmp(&s(j))
            })
            .unwrap_or(0);
        let mut idx = vec![usize::MAX; p.len() - 1];
        idx[k] = wi;
        for (i, slot) in idx.iter_mut().enumerate() {
            if i != k {
                *slot = self.new_w(wi);
            }
        }
        let last = idx.len() - 1;
        for (i, &w) in idx.iter().enumerate() {
            self.ws[w].a = p[i];
            self.ws[w].b = p[i + 1];
        }
        // 節のつなぎ直し
        if idx[0] != wi {
            for x in &mut self.nodes[na].ends {
                if *x == (wi, 0) {
                    *x = (idx[0], 0);
                }
            }
            self.sn[idx[0]][0] = na;
        }
        if idx[last] != wi {
            for x in &mut self.nodes[nb].ends {
                if *x == (wi, 1) {
                    *x = (idx[last], 1);
                }
            }
            self.sn[idx[last]][1] = nb;
        }
        self.sn[wi] = [self.sn[wi][0], self.sn[wi][1]];
        for i in 0..idx.len() {
            if i > 0 {
                self.nodes.push(N {
                    pos: p[i],
                    ends: vec![(idx[i - 1], 1), (idx[i], 0)],
                    ..N::default()
                });
                let n = self.nodes.len() - 1;
                self.sn[idx[i - 1]][1] = n;
                self.sn[idx[i]][0] = n;
            }
        }
        if idx[0] == wi {
            self.sn[wi][0] = na;
        }
        if idx[last] == wi {
            self.sn[wi][1] = nb;
        }
    }

    /// 後処理: 一直線になった 2 本を 1 本に、継手と縮め代を影響した節だけ作り直し、矛盾を集める
    pub fn finish(mut self) -> Plan {
        let o = self.o.clone();
        let g = self.g;
        let kf = |p: V3| key(p);
        let holder_keys: BTreeSet<_> = g.holders.iter().map(|h| kf(h.at)).collect();
        // 影響のあった端点
        let changed = |w: &W| w.dead || w.new || (w.a, w.b) != w.orig;
        let mut aff: BTreeSet<(i64, i64, i64)> = BTreeSet::new();
        for w in &self.ws {
            if changed(w) {
                if !w.new {
                    aff.insert(kf(w.orig.0));
                    aff.insert(kf(w.orig.1));
                }
                if !w.dead {
                    aff.insert(kf(w.a));
                    aff.insert(kf(w.b));
                }
            }
        }
        let mut floating: Vec<ElementId> = Vec::new();
        for (ni, n) in g.nodes.iter().enumerate() {
            if self.nodes[ni].fit_sel || self.nodes[ni].moving {
                aff.insert(kf(n.pos));
                aff.insert(kf(add(n.pos, self.nodes[ni].d)));
            }
        }
        let _ = self.plan.xf;
        for id in self.plan.select.clone() {
            if let Some((_, f)) = g.fittings.iter().find(|(i, _)| *i == id) {
                if !g.nodes.iter().any(|n| n.fittings.contains(&id)) {
                    floating.push(id);
                }
                let _ = f;
            }
        }
        // 一直線になった 2 本をまとめる
        loop {
            let mut map: HashMap<(i64, i64, i64), Vec<(usize, u8)>> = HashMap::new();
            for (i, w) in self.ws.iter().enumerate() {
                if !w.dead {
                    map.entry(kf(w.a)).or_default().push((i, 0));
                    map.entry(kf(w.b)).or_default().push((i, 1));
                }
            }
            let mut merged = false;
            for k in aff.clone() {
                let Some(v) = map.get(&k) else { continue };
                if v.len() != 2 || holder_keys.contains(&k) || v[0].0 == v[1].0 {
                    continue;
                }
                let ((i, ei), (j, ej)) = (v[0], v[1]);
                let (wi, wj) = (&self.ws[i], &self.ws[j]);
                let same = wi.kind == wj.kind
                    && wi.sys == wj.sys
                    && wi.round == wj.round
                    && (wi.w - wj.w).abs() < 1e-6
                    && (wi.h - wj.h).abs() < 1e-6;
                let p = if ei == 0 { wi.a } else { wi.b };
                let (fi, fj) = (if ei == 0 { wi.b } else { wi.a }, if ej == 0 { wj.b } else { wj.a });
                if !same || dot(unit(sub(fi, p)), unit(sub(fj, p))) > -0.9999 {
                    continue;
                }
                let (x, y, ex, fy) = if wi.new && !wj.new {
                    (j, i, ej, fi)
                } else {
                    (i, j, ei, fj)
                };
                let _ = ex;
                if x == j {
                    // x=j: 相手の遠い端 fi を、j の p 側へ延ばす
                    if ej == 0 { self.ws[j].a = fi } else { self.ws[j].b = fi }
                } else if ei == 0 {
                    self.ws[i].a = fy;
                } else {
                    self.ws[i].b = fy;
                }
                self.ws[y].dead = true;
                merged = true;
                break;
            }
            if !merged {
                break;
            }
        }
        // 直管の更新・追加・削除
        let mut stretched = 0;
        for w in &self.ws {
            if w.new {
                if !w.dead {
                    self.plan.seg_new.push(NewSeg {
                        temp: w.id,
                        tmpl: w.tmpl,
                        kind: w.kind,
                        a: w.a,
                        b: w.b,
                        w: w.w,
                        h: w.h,
                        round: w.round,
                        sys: w.sys.clone(),
                    });
                }
            } else if w.dead {
                self.plan.seg_del.push((w.id, w.kind));
            } else if (w.a, w.b) != w.orig {
                self.plan.seg_set.push((w.id, w.a, w.b));
                let rigid =
                    dist(w.a, w.orig.0).max(dist(w.b, w.orig.1)) - dist(w.a, w.orig.0).min(dist(w.b, w.orig.1)) < 1e-6;
                let delta = mul(add(sub(w.a, w.orig.0), sub(w.b, w.orig.1)), 0.5);
                self.plan.moved.push((w.id, delta, Some([w.a, w.b])));
                if !rigid && !w.sel {
                    stretched += 1;
                }
                if !rigid && w.sel {
                    stretched += 1;
                }
            } else if w.sel {
                self.plan.moved.push((w.id, [0.0; 3], Some([w.a, w.b])));
            }
        }
        self.plan.stretched = stretched;
        // 継手: 影響した節の継手を消し、最終形から作り直す(同じ継手は残す)
        let old: Vec<&(ElementId, Fitting)> = g
            .fittings
            .iter()
            .filter(|(i, f)| aff.contains(&kf(f.b)) && !floating.contains(i))
            .collect();
        let segs: Vec<Seg> = self
            .ws
            .iter()
            .filter(|w| !w.dead && (aff.contains(&kf(w.a)) || aff.contains(&kf(w.b))))
            .map(|w| Seg {
                id: w.id,
                kind: w.kind,
                a: w.a,
                b: w.b,
                w: w.w,
                h: w.h,
                round: w.round,
                sys: w.sys.clone(),
            })
            .collect();
        let fp = fitting::plan(&segs);
        let same = |x: &Fitting, y: &Fitting| {
            x.kind == y.kind
                && x.round == y.round
                && dist(x.a, y.a) < 1e-4
                && dist(x.b, y.b) < 1e-4
                && dist(x.c, y.c) < 1e-4
                && (x.w - y.w).abs() < 1e-6
                && (x.h - y.h).abs() < 1e-6
                && (x.w2 - y.w2).abs() < 1e-6
                && (x.h2 - y.h2).abs() < 1e-6
        };
        let mut keep: BTreeSet<ElementId> = BTreeSet::new();
        for (f, kind, sys, ang) in &fp.fittings {
            if !aff.contains(&kf(f.b)) {
                continue;
            }
            if let Some((id, _)) = old.iter().find(|(i, of)| !keep.contains(i) && same(of, f)) {
                keep.insert(*id);
                continue;
            }
            self.plan.fit_new.push((f.clone(), *kind, sys.clone(), *ang));
        }
        for (id, f) in &old {
            if !keep.contains(id) {
                self.plan.fit_del.push((*id, f.kind.clone()));
            }
        }
        // 縮め代
        for w in &self.ws {
            if w.dead {
                continue;
            }
            let mut t = w.trim;
            for (e, p) in [(0usize, w.a), (1, w.b)] {
                if aff.contains(&kf(p)) {
                    t[e] = fp.trims.get(&w.id).map_or(0.0, |x| x[e]);
                }
            }
            if t != w.trim {
                self.plan.trims.push((w.id, t));
            }
        }
        self.check(&o, &aff);
        self.plan
    }

    /// 口径・系統・機器との干渉の矛盾
    fn check(&mut self, o: &Opts, _aff: &BTreeSet<(i64, i64, i64)>) {
        let g = self.g;
        for (ni, n) in self.nodes.iter().enumerate() {
            if !n.moving {
                continue;
            }
            let sys: BTreeSet<String> = n
                .ends
                .iter()
                .filter(|(w, _)| !self.ws[*w].new)
                .map(|(w, _)| self.ws[*w].sys.clone())
                .collect();
            if sys.len() > 1 {
                self.plan.warnings.push(format!(
                    "系統が違う配管がつながっています({})",
                    sys.into_iter().collect::<Vec<_>>().join("・")
                ));
            }
            if ni < g.nodes.len() {
                for &h in &g.nodes[ni].holders {
                    let hd = &g.holders[h];
                    if hd.nozzle && hd.dn > 0.0 {
                        for &(w, _) in &n.ends {
                            let s = &self.ws[w];
                            if (s.w - hd.dn).abs() > 0.05 * hd.dn.max(s.w) && !s.new {
                                let nm = self.name(hd.id);
                                let sn = self.name(s.tmpl);
                                self.plan.warnings.push(format!(
                                    "{nm}({:.0} mm)と {sn}({:.0} mm)の口径が合いません",
                                    hd.dn * 1e3,
                                    s.w * 1e3
                                ));
                            }
                        }
                    }
                }
            }
        }
        let boxes: Vec<(ElementId, daidalos_geom::Aabb)> = self
            .doc
            .query::<(&ElementId, &Kind, &Geometry)>()
            .iter()
            .filter(|(i, k, _)| {
                matches!(**k, Kind::Equipment)
                    && self.doc.get::<Fitting>(**i).is_none()
                    && !self.plan.others.contains(i)
            })
            .map(|(i, _, g)| (*i, g.bounds))
            .collect();
        if boxes.is_empty() {
            return;
        }
        let hit = |a: V3, b: V3, bx: &daidalos_geom::Aabb, pad: f64| -> bool {
            let (mut t0, mut t1) = (0.0f64, 1.0f64);
            for k in 0..3 {
                let (lo, hi) = (bx.min[k] + pad, bx.max[k] - pad);
                let d = b[k] - a[k];
                if d.abs() < 1e-12 {
                    if a[k] < lo || a[k] > hi {
                        return false;
                    }
                } else {
                    let (u, v) = ((lo - a[k]) / d, (hi - a[k]) / d);
                    t0 = t0.max(u.min(v));
                    t1 = t1.min(u.max(v));
                    if t0 > t1 {
                        return false;
                    }
                }
            }
            true
        };
        let mut warned: BTreeSet<ElementId> = BTreeSet::new();
        for w in self.ws.iter().filter(|w| !w.dead && (w.new || (w.a, w.b) != w.orig)) {
            for (id, bx) in &boxes {
                let r = w.size() * 0.5;
                if hit(w.a, w.b, bx, 0.02 + r)
                    && !(!w.new && hit(w.orig.0, w.orig.1, bx, 0.02 + r))
                    && warned.insert(*id)
                {
                    let (nm, en) = (self.name(w.tmpl), self.name(*id));
                    self.plan.warnings.push(format!("{nm} が機器 {en} にぶつかります"));
                }
            }
        }
        let _ = o;
    }
}

impl W {
    fn size(&self) -> f64 {
        if self.round { self.w } else { self.w.max(self.h) }
    }
}

fn pj(doc: &Document, id: ElementId, comp: &str) -> Option<Value> {
    doc.component_info(comp)?;
    doc.get_value(id, comp).ok().flatten()
}

/// plant の機器の符号。機器本体(PlantPart の cls が機器)かノズルなら Some
fn group_tag(doc: &Document, id: ElementId) -> Option<String> {
    if let Some(v) = pj(doc, id, "Nozzle") {
        return v.get("equip").and_then(Value::as_str).map(String::from);
    }
    let v = pj(doc, id, "PlantPart")?;
    let cls = v.get("cls")?.as_str()?;
    matches!(
        cls,
        "column" | "drum" | "hx" | "tank" | "pump" | "comp" | "reactor" | "equipment" | "vessel"
    )
    .then(|| v.get("tag").and_then(Value::as_str).map(String::from))
    .flatten()
}

fn element_tag(doc: &Document, id: ElementId) -> Option<String> {
    pj(doc, id, "PlantPart")?.get("tag")?.as_str().map(String::from)
}

// ---- コマンド側 ----

type R = Result<Value, CommandError>;

fn fail<T>(m: impl Into<String>) -> Result<T, CommandError> {
    Err(CommandError::Failed(m.into()))
}

fn name_of_sel(doc: &Document, ids: &[ElementId]) -> String {
    let n = crate::net::name_of(doc, ids[0]);
    if ids.len() > 1 {
        format!("{n} ほか {} 要素", ids.len() - 1)
    } else {
        n
    }
}

pub fn opts(cx: &Exec) -> Opts {
    let a = cx.args();
    let d = Opts::default();
    Opts {
        tol_mm: a
            .get("tol_mm")
            .and_then(Value::as_f64)
            .filter(|v| *v > 0.0)
            .unwrap_or(d.tol_mm),
        diagonal: a.get("diagonal").and_then(Value::as_bool).unwrap_or(d.diagonal),
        min_len: a
            .get("min_len_mm")
            .and_then(Value::as_f64)
            .map_or(d.min_len, |v| v / 1e3),
        force: a.get("force").and_then(Value::as_bool).unwrap_or(false),
    }
}

pub fn ids_arg(cx: &Exec, sel: &[ElementId]) -> Vec<ElementId> {
    match cx.args().get("ids") {
        Some(Value::Array(a)) => a.iter().filter_map(Value::as_u64).map(ElementId).collect(),
        Some(Value::String(s)) if !s.trim().is_empty() => s
            .split([',', ' '])
            .filter_map(|t| t.trim().parse().ok())
            .map(ElementId)
            .collect(),
        Some(Value::Number(n)) => n.as_u64().map(ElementId).into_iter().collect(),
        _ => sel.to_vec(),
    }
}

/// 計画を書き込む。作った直管・継手の ID を返す
pub fn apply(cx: &mut Exec, plan: &Plan) -> Result<(HashMap<ElementId, ElementId>, Vec<ElementId>), CommandError> {
    for (id, a, b) in &plan.seg_set {
        cx.set(*id, Line { start: *a, end: *b })?;
    }
    let mut map = HashMap::new();
    for s in &plan.seg_new {
        let (name, cat, level) = {
            let d = cx.doc();
            (
                d.get::<Name>(s.tmpl).map_or_else(|| "配管".into(), |n| n.0.clone()),
                d.get::<Category>(s.tmpl).map_or_else(|| "配管".into(), |c| c.0.clone()),
                d.get::<Level>(s.tmpl).map(|l| l.0),
            )
        };
        let depth = cx.doc().get::<Size>(s.tmpl).map_or(0.1, |z| z.0[1]);
        let id = cx.create(Some(s.kind), &name, &cat, level)?;
        cx.set(id, Line { start: s.a, end: s.b })?;
        cx.set(id, System(s.sys.clone()))?;
        if s.round {
            cx.set(id, Diameter(s.w))?;
        } else {
            cx.set(id, Size([s.w, depth, s.h]))?;
        }
        map.insert(s.temp, id);
    }
    for (id, _) in &plan.seg_del {
        cx.despawn(*id)?;
    }
    for (id, _) in &plan.fit_del {
        cx.despawn(*id)?;
    }
    let mut fits = Vec::new();
    for (f, k, sys, ang) in &plan.fit_new {
        fits.push(fitting::create_fitting(cx, f, *k, sys, *ang)?);
    }
    for (id, t) in &plan.trims {
        let id = *map.get(id).unwrap_or(id);
        cx.set(id, Trim(*t))?;
    }
    if let Some(xf) = plan.xf {
        for id in &plan.others {
            xf_element(cx, *id, &xf)?;
        }
    }
    Ok((map, fits))
}

fn xf_element(cx: &mut Exec, id: ElementId, xf: &Xform) -> Result<(), CommandError> {
    let x = xf.xf();
    for name in cx.doc().component_names(id) {
        let Some(info) = cx.doc().component_info(&name).cloned() else {
            continue;
        };
        if info.derived {
            continue;
        }
        let Ok(Some(mut v)) = cx.doc().get_value(id, &name) else {
            continue;
        };
        let before = v.clone();
        edit::apply(&mut v, &info.coords, &x);
        if let (Xform::Rotate { rad, .. }, "Nozzle") = (xf, name.as_str())
            && let Some(d) = v.get("dir").and_then(Value::as_array)
        {
            let p: Vec<f64> = d.iter().filter_map(Value::as_f64).collect();
            if p.len() == 3 {
                let (s, c) = rad.sin_cos();
                v["dir"] = json!([p[0] * c - p[1] * s, p[0] * s + p[1] * c, p[2]]);
            }
        }
        if v != before {
            match cx.set_value(id, &name, Some(v)) {
                Err(CommandError::Permission { .. }) => {}
                r => r?,
            }
        }
    }
    Ok(())
}

pub fn run(cx: &mut Exec, sel: &[ElementId], rotate: bool) -> R {
    let ids = ids_arg(cx, sel);
    if ids.is_empty() {
        return fail("要素を選択してください(ids も未指定)");
    }
    let num = |k: &str| cx.args().get(k).and_then(Value::as_f64).unwrap_or(0.0);
    let xf = if rotate {
        Xform::Rotate {
            c: [num("cx"), num("cy")],
            rad: num("angle").to_radians(),
        }
    } else {
        Xform::Move([num("dx"), num("dy"), num("dz")])
    };
    if !["dx", "dy", "dz", "cx", "cy", "angle"]
        .iter()
        .all(|k| num(k).abs() < 1e6)
    {
        return fail("移動量・角度・中心が大きすぎます(±1e6 未満)");
    }
    let dry = cx.args().get("dry_run").and_then(Value::as_bool).unwrap_or(false);
    let o = opts(cx);
    let g = Graph::build(cx.doc(), o.tol_mm);
    let plan = {
        let mut c = Ctx::new(cx.doc(), &g, &o);
        c.select(&ids, &xf);
        c.move_nodes(&xf);
        c.finish()
    };
    // 動かした要素(選択)の ID を moved に入れる
    let mut plan = plan;
    let d0 = match xf {
        Xform::Move(d) => d,
        Xform::Rotate { .. } => [0.0; 3],
    };
    for id in plan.others.clone() {
        plan.moved.push((id, d0, None));
    }
    for &id in &plan.select.clone() {
        if !plan.moved.iter().any(|m| m.0 == id) {
            plan.moved.push((id, d0, None));
        }
    }
    let what = if rotate {
        format!("{} を {:.1}° 回転", name_of_sel(cx.doc(), &ids), num("angle"))
    } else {
        format!("{} を {:.0} mm 移動", name_of_sel(cx.doc(), &ids), len(d0) * 1e3)
    };
    emit(cx, plan, &o, &what, dry, &ids)
}

/// 計画を dry_run なら返すだけ、矛盾があれば(force でなければ)動かさず、それ以外は書き込んで結果を返す
fn emit(cx: &mut Exec, plan: Plan, o: &Opts, what: &str, dry: bool, ids: &[ElementId]) -> R {
    let blocked = plan.blocked(o);
    if dry || blocked {
        let mut v = plan.to_json(&HashMap::new(), &[]);
        v["dry_run"] = json!(dry);
        v["blocked"] = json!(blocked);
        if blocked && !dry {
            v["moved"] = json!([]);
            v["added"] = json!([]);
            v["removed"] = json!([]);
        }
        v["message"] = json!(if blocked {
            format!(
                "{what}: 矛盾があるので変更しませんでした({})",
                plan.warnings.join(" / ")
            )
        } else {
            plan.summary(what)
        });
        return Ok(v);
    }
    let (map, fits) = apply(cx, &plan)?;
    let mut v = plan.to_json(&map, &fits);
    v["dry_run"] = json!(false);
    v["blocked"] = json!(false);
    v["message"] = json!(plan.summary(what));
    let mut select: Vec<u64> = ids
        .iter()
        .filter(|i| !plan.fit_del.iter().any(|f| f.0 == **i))
        .map(|i| i.0)
        .collect();
    select.extend(fits.iter().map(|f| f.0));
    v["select"] = json!(select);
    Ok(v)
}

pub fn select_connected(cx: &mut Exec, sel: &[ElementId]) -> R {
    let ids = ids_arg(cx, sel);
    if ids.is_empty() {
        return fail("要素を選択してください(ids も未指定)");
    }
    let a = cx.args();
    let scope = match a.get("scope").and_then(Value::as_str).unwrap_or("all") {
        "branch" => Scope::Branch,
        "depth" => Scope::Depth(a.get("depth").and_then(Value::as_u64).unwrap_or(1) as usize),
        _ => Scope::All,
    };
    let same = a.get("same_system").and_then(Value::as_bool).unwrap_or(true);
    let o = opts(cx);
    let g = Graph::build(cx.doc(), o.tol_mm);
    let out: Vec<u64> = g.connected_ids(&ids, scope, same).into_iter().map(|i| i.0).collect();
    Ok(json!({"message": format!("つながっている {} 要素を選択", out.len()), "ids": out, "select": out}))
}

pub fn connections(cx: &mut Exec, sel: &[ElementId]) -> R {
    let ids = ids_arg(cx, sel);
    let o = opts(cx);
    let g = Graph::build(cx.doc(), o.tol_mm);
    let items: Vec<Value> = ids.iter().map(|i| connections_of(cx.doc(), &g, *i)).collect();
    Ok(json!({"items": items}))
}

fn connections_of(doc: &Document, g: &Graph, id: ElementId) -> Value {
    crate::conn::connections(doc, g, id)
}

fn vec3(cx: &Exec, k: &str, d: V3) -> Result<V3, CommandError> {
    match cx.args().get(k).and_then(Value::as_str).filter(|s| !s.is_empty()) {
        None => Ok(d),
        Some(s) => {
            let v: Vec<f64> = s.split(',').filter_map(|t| t.trim().parse().ok()).collect();
            match v[..] {
                [x, y, z] => Ok([x, y, z]),
                _ => fail(format!("{k} は \"x,y,z\" の形で渡してください")),
            }
        }
    }
}

fn one_id(cx: &Exec, k: &str, sel: &[ElementId]) -> Result<ElementId, CommandError> {
    match cx.args().get(k).and_then(Value::as_u64) {
        Some(i) => Ok(ElementId(i)),
        None => sel
            .first()
            .copied()
            .map_or_else(|| fail(format!("{k}(要素 ID)が必要です")), Ok),
    }
}

/// `mep.tap`: 主管を位置 `at`(始点から m。省略は中央)で 2 つに割り、方向 `dir`・長さ `length` の分岐の直管を作る(ティーは継手の作り直しで入る)
pub fn tap(cx: &mut Exec, sel: &[ElementId]) -> R {
    let id = one_id(cx, "target", sel)?;
    let o = opts(cx);
    let g = Graph::build(cx.doc(), o.tol_mm);
    let Some(&m) = g.seg_ix.get(&id) else {
        return fail("主管は配管・ダクトを指定してください");
    };
    let s = &g.segs[m];
    let l = dist(s.a, s.b);
    let at = cx
        .args()
        .get("at")
        .and_then(Value::as_f64)
        .filter(|v| v.abs() < 1e6)
        .unwrap_or(l / 2.0);
    if at < o.min_len || at > l - o.min_len {
        return fail(format!(
            "分岐の位置は端から {:.0} mm 以上離してください(0〜{l:.2} m)",
            o.min_len * 1e3
        ));
    }
    let dir = unit(vec3(cx, "dir", [0.0, 0.0, 1.0])?);
    if dot(dir, s.axis()).abs() > 0.999 {
        return fail("分岐の方向が主管と平行です");
    }
    let length = cx
        .args()
        .get("length")
        .and_then(Value::as_f64)
        .filter(|v| *v > 0.0)
        .unwrap_or(1.0);
    let dia = cx
        .args()
        .get("diameter")
        .and_then(Value::as_f64)
        .filter(|v| *v > 0.0 && *v < 1e5);
    let dry = cx.args().get("dry_run").and_then(Value::as_bool).unwrap_or(false);
    let p = add(s.a, mul(s.axis(), at));
    let mut c = Ctx::new(cx.doc(), &g, &o);
    let (_, _) = c.split(m, p, None);
    let b = c.new_w(m);
    c.ws[b].a = p;
    c.ws[b].b = add(p, mul(dir, length));
    c.ws[b].orig = (p, p);
    if let Some(d) = dia
        && c.ws[b].round
    {
        c.ws[b].w = d / 1e3;
        c.ws[b].h = d / 1e3;
    }
    if c.ws[b].round && c.ws[b].w > s.w + 1e-9 {
        c.plan.warnings.push("分岐の口径が主管より大きいです".into());
    }
    let what = format!("{} に分岐を追加", c.name(id));
    let plan = c.finish();
    emit(cx, plan, &o, &what, dry, &[id])
}

/// `mep.disconnect`: 直管の端を、つながる相手から `gap_mm`(既定 100)だけ縮めて切り離す。2 つ指定すると互いの接続だけを切る
pub fn disconnect(cx: &mut Exec, sel: &[ElementId]) -> R {
    let ids = ids_arg(cx, sel);
    if ids.is_empty() {
        return fail("切る配管を選択してください");
    }
    let o = opts(cx);
    let g = Graph::build(cx.doc(), o.tol_mm);
    let gap = cx
        .args()
        .get("gap_mm")
        .and_then(Value::as_f64)
        .filter(|v| v.abs() < 1e6)
        .unwrap_or(100.0)
        / 1e3;
    let dry = cx.args().get("dry_run").and_then(Value::as_bool).unwrap_or(false);
    let mut c = Ctx::new(cx.doc(), &g, &o);
    let mut n = 0;
    for &id in &ids {
        let Some(&i) = g.seg_ix.get(&id) else { continue };
        for e in 0..2u8 {
            let node = g.seg_node[i][e as usize];
            let touching =
                |x: usize| g.nodes[node].ends.iter().any(|(s, _)| *s == x) || g.nodes[node].onto.contains(&x);
            let others: Vec<usize> = g.nodes[node]
                .ends
                .iter()
                .map(|e| e.0)
                .filter(|s| *s != i)
                .chain(g.nodes[node].onto.iter().copied())
                .collect();
            let hit = if ids.len() > 1 {
                ids.iter()
                    .filter_map(|x| g.seg_ix.get(x))
                    .any(|&x| x != i && touching(x))
            } else {
                !others.is_empty() || !g.nodes[node].holders.is_empty()
            };
            if !hit {
                continue;
            }
            let w = &mut c.ws[i];
            let ax = unit(sub(w.b, w.a));
            if dist(w.a, w.b) < gap + o.min_len {
                c.plan.warnings.push(format!(
                    "{} が短く、切り離すと長さが足りません",
                    crate::net::name_of(cx.doc(), id)
                ));
                continue;
            }
            if e == 0 {
                w.a = add(w.a, mul(ax, gap));
            } else {
                w.b = sub(w.b, mul(ax, gap));
            }
            n += 1;
        }
    }
    if n == 0 {
        return fail("切る接続がありません");
    }
    let what = format!("{} の接続を切る", name_of_sel(cx.doc(), &ids));
    let plan = c.finish();
    emit(cx, plan, &o, &what, dry, &ids)
}

/// `mep.connect`: 2 つのポート(`a`・`b` は要素 ID、`a_end`・`b_end` は start / end。機器のポートは省略)を、軸平行の直管と継手でつなぐ
pub fn connect(cx: &mut Exec, _sel: &[ElementId]) -> R {
    let (Some(a), Some(b)) = (
        cx.args().get("a").and_then(Value::as_u64).map(ElementId),
        cx.args().get("b").and_then(Value::as_u64).map(ElementId),
    ) else {
        return fail("a と b(つなぐ要素の ID)が必要です");
    };
    let o = opts(cx);
    let g = Graph::build(cx.doc(), o.tol_mm);
    let dry = cx.args().get("dry_run").and_then(Value::as_bool).unwrap_or(false);
    let end_of = |cx: &Exec, id: ElementId, k: &str| -> Result<(V3, V3, Option<usize>), CommandError> {
        if let Some(&i) = g.seg_ix.get(&id) {
            let s = &g.segs[i];
            let e = cx.args().get(k).and_then(Value::as_str).unwrap_or("end");
            Ok(if e == "start" {
                (s.a, unit(sub(s.a, s.b)), Some(i))
            } else {
                (s.b, unit(sub(s.b, s.a)), Some(i))
            })
        } else if let Some(&h) = g.holder_ix.get(&id) {
            Ok((g.holders[h].at, g.holders[h].dir, None))
        } else {
            fail(format!("{id:?} は配管・ダクト・機器のポートではありません"))
        }
    };
    let (pa, da, ia) = end_of(cx, a, "a_end")?;
    let (pb, db, ib) = end_of(cx, b, "b_end")?;
    let Some(t) = ia.or(ib) else {
        return fail("少なくとも片方は配管・ダクトにしてください");
    };
    if dist(pa, pb) < o.tol_mm / 1e3 {
        return fail("すでに接続しています");
    }
    let mut c = Ctx::new(cx.doc(), &g, &o);
    if let (Some(x), Some(y)) = (ia, ib) {
        if g.segs[x].sys != g.segs[y].sys {
            c.plan
                .warnings
                .push(format!("系統が違います({} と {})", g.segs[x].sys, g.segs[y].sys));
        }
        if g.segs[x].kind != g.segs[y].kind {
            c.plan.warnings.push("配管とダクトはつなげません".into());
        }
    }
    // 経路: a の向きの軸を先、b の向きの軸を最後に
    let d = sub(pb, pa);
    let axis_of = |v: V3| (0..3).max_by(|&i, &j| v[i].abs().total_cmp(&v[j].abs())).unwrap_or(0);
    let (first, last) = (axis_of(da), axis_of(db));
    let mut order = vec![first];
    for k in 0..3 {
        if k != first && k != last {
            order.push(k);
        }
    }
    if last != first {
        order.push(last);
    }
    let mut pts = vec![pa];
    let mut p = pa;
    for k in order {
        if d[k].abs() > 1e-4 {
            p[k] += d[k];
            pts.push(p);
        }
    }
    if da != [0.0; 3] && dot(da, d) < -1e-6 && d[axis_of(da)].abs() > 1e-4 {
        c.plan
            .notes
            .push("a の向きと逆に出るので、つないだ管が a の管に重なる場合があります".into());
    }
    for w in pts.windows(2) {
        let n = c.new_w(t);
        c.ws[n].a = w[0];
        c.ws[n].b = w[1];
        c.ws[n].orig = (w[0], w[0]);
    }
    let what = format!(
        "{} と {} をつなぐ",
        crate::net::name_of(cx.doc(), a),
        crate::net::name_of(cx.doc(), b)
    );
    let plan = c.finish();
    emit(cx, plan, &o, &what, dry, &[a, b])
}
