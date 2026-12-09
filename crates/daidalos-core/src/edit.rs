//! 要素の複写・移動・鏡像(座標の欄を宣言した component を汎用に変換する)。座標の欄は `ComponentInfo::coords` で宣言する。

use serde_json::{Value, json};

use crate::components::Name;
use crate::{Coord, ElementId, Result, Tx};

/// 座標変換
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Xf {
    Move([f64; 3]),
    /// `x = at`(`vertical`)または `y = at` の線に対する鏡像
    Mirror {
        vertical: bool,
        at: f64,
    },
    /// 点 `c` を中心に `rad` ラジアン回す
    Rotate {
        c: [f64; 2],
        rad: f64,
    },
    /// 点 `p` を通り向き `rad`(ラジアン)の線に対する鏡像
    Reflect {
        p: [f64; 2],
        rad: f64,
    },
}

impl Xf {
    fn point(&self, p: &mut [f64]) {
        match *self {
            Xf::Move(d) => p.iter_mut().zip(d).for_each(|(x, d)| *x += d),
            Xf::Mirror { vertical: true, at } => p[0] = 2.0 * at - p[0],
            Xf::Mirror { vertical: false, at } => p[1] = 2.0 * at - p[1],
            Xf::Rotate { c, rad } => {
                let (s, k) = rad.sin_cos();
                let (x, y) = (p[0] - c[0], p[1] - c[1]);
                (p[0], p[1]) = (c[0] + x * k - y * s, c[1] + x * s + y * k);
            }
            Xf::Reflect { p: o, rad } => {
                let (s, k) = (2.0 * rad).sin_cos();
                let (x, y) = (p[0] - o[0], p[1] - o[1]);
                (p[0], p[1]) = (o[0] + x * k + y * s, o[1] + x * s - y * k);
            }
        }
    }

    fn rot(&self, r: f64) -> f64 {
        match *self {
            Xf::Move(_) => r,
            Xf::Mirror { vertical: true, .. } => std::f64::consts::PI - r,
            Xf::Mirror { vertical: false, .. } => -r,
            Xf::Rotate { rad, .. } => r + rad,
            Xf::Reflect { rad, .. } => 2.0 * rad - r,
        }
    }
}

fn pt(v: &mut Value, xf: &Xf) {
    if let Some(a) = v.as_array_mut() {
        let mut p: Vec<f64> = a.iter().filter_map(Value::as_f64).collect();
        if p.len() >= 2 {
            xf.point(&mut p);
            *a = p.into_iter().map(|x| json!(x)).collect();
        }
    }
}

fn walk(v: &mut Value, c: Coord, xf: &Xf) {
    match c {
        Coord::Xy | Coord::Xyz => pt(v, xf),
        Coord::XyList | Coord::XyzList => v.as_array_mut().into_iter().flatten().for_each(|p| pt(p, xf)),
        Coord::XyListList => v
            .as_array_mut()
            .into_iter()
            .flatten()
            .for_each(|l| walk(l, Coord::XyList, xf)),
        Coord::RotZ => {
            if let Some(r) = v.as_f64() {
                *v = json!(xf.rot(r));
            }
        }
    }
}

/// JSON にした component の座標の欄を変換する
pub fn apply(value: &mut Value, coords: &[(String, Coord)], xf: &Xf) {
    for (field, c) in coords {
        if let Some(f) = value.get_mut(field) {
            walk(f, *c, xf);
        }
    }
}

fn convert(tx: &mut Tx, id: ElementId, to: ElementId, xf: Option<&Xf>) -> Result<()> {
    for name in tx.doc().component_names(id) {
        let Some(info) = tx.doc().component_info(&name).cloned() else {
            continue;
        };
        if info.derived {
            continue;
        }
        let Ok(Some(mut v)) = tx.doc().get_value(id, &name) else {
            continue;
        };
        if let Some(xf) = xf {
            apply(&mut v, &info.coords, xf);
        }
        if id != to || xf.is_some() {
            tx.set_value(to, &name, Some(v))?;
        }
    }
    Ok(())
}

/// 要素の座標を変換する(同じ要素を書き換える)
pub fn transform(tx: &mut Tx, id: ElementId, xf: &Xf) -> Result<()> {
    convert(tx, id, id, Some(xf))
}

/// 新しい名前(`壁 (2)`)。同じ名前の要素がなくなる番号を取る
pub fn fresh_name(tx: &Tx, base: &str) -> String {
    let root = base
        .rsplit_once(" (")
        .filter(|(_, n)| n.ends_with(')'))
        .map_or(base, |(r, _)| r);
    let used: std::collections::HashSet<String> = tx.doc().query::<&Name>().iter().map(|n| n.0.clone()).collect();
    (2..)
        .map(|n| format!("{root} ({n})"))
        .find(|n| !used.contains(n))
        .expect("無限")
}

/// 要素を複写する(`xf` があれば座標を変換する)。新しい要素の ID を返す
pub fn duplicate(tx: &mut Tx, id: ElementId, xf: Option<&Xf>) -> Result<ElementId> {
    let new = tx.spawn();
    convert(tx, id, new, xf)?;
    if let Some(n) = tx.doc().get::<Name>(id).map(|n| n.0.clone()) {
        let f = fresh_name(tx, &n);
        tx.set(new, Name(f))?;
    }
    Ok(new)
}
