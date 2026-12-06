//! 断面検定。梁の横座屈は見ない(床・屋根で拘束されている前提)。

use daidalos_core::components::Kind;
use daidalos_core::{Document, ElementId};

use crate::fem::{MemOut, stations};
use crate::model::{self, Check, Frame, MemberResult, build, local_q};
use crate::section::{allow, fc_long};

pub const DEFL_LIMIT: f64 = 1.0 / 300.0;
pub const DRIFT_LIMIT: f64 = 1.0 / 200.0;

pub fn to_out(r: &model::CaseRes) -> MemOut {
    let mut o = MemOut {
        f: [0.0; 12],
        u: [0.0; 12],
    };
    o.f.copy_from_slice(&r.f);
    o.u.copy_from_slice(&r.u);
    o
}

/// 部材 1 本の検定
pub fn check_member(f: &Frame, mi: usize, res: &MemberResult) -> Check {
    let m = &f.mem[mi];
    let l = m.len();
    let p = &m.props;
    let a = allow(m.f);
    let q = local_q(f, mi);
    let compress_member = m.kind != Kind::Beam;
    let lambda = l / p.r_min();
    let fc = fc_long(m.f, lambda);
    let mut c = Check {
        ratio: 0.0,
        case: String::new(),
        kind: String::new(),
        bend: 0.0,
        shear: 0.0,
        defl: 0.0,
        drift: 0.0,
        m_long: 0.0,
        m_short: 0.0,
        q_long: 0.0,
        q_short: 0.0,
        n_long: 0.0,
        n_short: 0.0,
    };
    let mut worst = 0.0;
    for (ci, cr) in res.cases.iter().enumerate() {
        let short = ci > 0;
        let k = if short { 1.5 } else { 1.0 };
        let out = to_out(cr);
        let st = stations(&f.model.members[mi], l, &out, q, 20);
        let (mut bend, mut shear, mut defl) = (0.0f64, 0.0f64, 0.0f64);
        let (mut mmax, mut qmax, mut nmax) = (0.0f64, 0.0f64, 0.0f64);
        for s in &st {
            let fa = if s.n < 0.0 && compress_member { fc } else { a.ft } * k;
            let r = s.n.abs() / (p.a * fa) + s.ms.abs() / (p.zx * a.fb * k) + s.mw.abs() / (p.zy * a.fb * k);
            bend = bend.max(r);
            shear = shear.max((s.vz.abs() / p.asx).max(s.vy.abs() / p.asy) / (a.fs * k));
            defl = defl.max(s.dy.hypot(s.dz) / l);
            mmax = mmax.max(s.ms.abs());
            qmax = qmax.max(s.vz.abs().max(s.vy.abs()));
            nmax = nmax.max(s.n.abs());
        }
        let defl_ratio = if m.kind == Kind::Beam && !short {
            defl / DEFL_LIMIT
        } else {
            0.0
        };
        let drift = if m.kind == Kind::Column && short {
            (out.u[7] - out.u[1]).hypot(out.u[8] - out.u[2]) / l
        } else {
            0.0
        };
        if short {
            (c.m_short, c.q_short, c.n_short) = (c.m_short.max(mmax), c.q_short.max(qmax), c.n_short.max(nmax));
        } else {
            (c.m_long, c.q_long, c.n_long) = (mmax, qmax, nmax);
            c.defl = defl_ratio;
        }
        c.drift = c.drift.max(drift);
        for (v, kind) in [
            (bend, "曲げ・軸力"),
            (shear, "せん断"),
            (defl_ratio, "たわみ"),
            (drift / DRIFT_LIMIT, "層間変形角"),
        ] {
            if v > worst {
                (worst, c.case, c.kind) = (v, cr.name.clone(), kind.into());
            }
        }
        c.bend = c.bend.max(bend);
        c.shear = c.shear.max(shear);
    }
    c.ratio = worst;
    c
}

/// すべての部材を検定する。`MemberResult` がない部材があれば先に骨組解析を求める
pub fn run(doc: &Document) -> Result<Vec<(ElementId, Check)>, String> {
    let f = build(doc, false)?;
    f.mem
        .iter()
        .enumerate()
        .map(|(i, m)| {
            let r = doc.get::<MemberResult>(m.id).ok_or_else(|| {
                format!(
                    "{} の解析結果がありません。先に骨組解析(struct.frame)を実行してください",
                    m.name
                )
            })?;
            Ok((m.id, check_member(&f, i, r)))
        })
        .collect()
}
