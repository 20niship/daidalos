//! 機械設計の表示: 宣言的 UI のパネル(フィーチャツリー・パラメータ・結果)と三面図。

use daidalos_core::Document;
use daidalos_view::{Anchor, Drawing, Item, rgb};
use serde_json::{Value, json};

use crate::build::build;
use crate::cmd::{part_of, summary};
use crate::part::Feature;

const MUTE: [f32; 4] = [0.4, 0.42, 0.47, 1.0];
const RED: [f32; 4] = [0.8, 0.22, 0.18, 1.0];

fn ink() -> [f32; 4] {
    rgb(daidalos_view::plan::INK)
}

fn empty(title: &str) -> Value {
    json!({"type": "section", "title": title, "children": [{"type": "kv", "rows": [["状態", "部品がありません(部品を作る: mech.new)"]]}]})
}

/// 左のサイドパネル: モデルブラウザ(原点・パラメータ・フィーチャツリー)
pub fn side_panel(doc: &Document) -> Value {
    let Some((_, part)) = part_of(doc) else {
        let mut v = empty("モデル");
        v["children"]
            .as_array_mut()
            .expect("配列")
            .push(json!({"type": "button", "label": "ブラケットを作る", "command": "mech.new"}));
        return v;
    };
    let b = build(&part);
    let mut tree: Vec<Value> = vec![json!({"type": "tree", "label": "原点", "children": [
        {"type": "tree", "label": "XY 平面(上面)"}, {"type": "tree", "label": "XZ 平面(正面)"}, {"type": "tree", "label": "YZ 平面(右側面)"}]})];
    let active = part.active();
    for (i, f) in part.features.iter().enumerate() {
        if i == active && part.rollback.is_some() {
            tree.push(json!({"type": "tree", "label": "━━ パーツの終わり ━━"}));
        }
        let mark = match b.steps.get(i).map(|s| s.state) {
            Some("抑制") => "⊘",
            Some("エラー") => "✕",
            Some("ロールバック") | Some("未評価") => "·",
            _ => "▸",
        };
        let what = if matches!(f.f, Feature::Sketch(_)) {
            "スケッチ"
        } else {
            f.f.label()
        };
        // 右クリック: 抑制・ロールバック・順序・削除(フィーチャ名を引数にして実行する)
        let a = |id: &str| format!("{id} {}", json!({"feature": f.name}));
        tree.push(json!({"type": "tree", "label": format!("{mark} {}  ({what})", f.name), "menu": [
            {"label": if f.suppressed { "抑制を解除" } else { "抑制" }, "command": format!("mech.suppress {}", json!({"feature": f.name, "off": f.suppressed}))},
            {"label": "ここまでロールバック", "command": format!("mech.rollback {}", json!({"after": f.name}))},
            {"label": "削除", "command": a("mech.delete")},
        ]}));
    }
    if part.rollback.is_none() {
        tree.push(json!({"type": "tree", "label": "━━ パーツの終わり ━━"}));
    }
    let rows: Vec<Vec<String>> = part
        .params
        .iter()
        .map(|p| vec![format!("{} {}", p.name, p.note), format!("{}", p.value)])
        .collect();
    // 値の欄はその場で書き換えられる(`mech.param`)
    let row_args: Vec<Value> = part.params.iter().map(|p| json!({"name": p.name})).collect();
    json!({"type": "section", "title": part.name.clone(), "children": [
        {"type": "tree", "label": format!("{}({} フィーチャ)", part.name, part.features.len()), "children": tree},
        {"type": "section", "title": "パラメータ(mm)", "children": [{"type": "table", "columns": ["名前", "値"], "rows": rows,
            "edit": {"command": "mech.param", "args": [null, "value"], "row_args": row_args}}]},
        {"type": "button", "label": "三面図", "command": "mech.drawing"},
        {"type": "button", "label": "部品の情報", "command": "mech.info"},
    ]})
}

/// 右の表: フィーチャの一覧と結果
pub fn panel(doc: &Document) -> Value {
    let Some((_, part)) = part_of(doc) else {
        return empty("機械設計");
    };
    let b = build(&part);
    let rows: Vec<Vec<String>> = part
        .features
        .iter()
        .enumerate()
        .map(|(i, f)| {
            let s = b.steps.get(i);
            vec![
                format!("{}", i + 1),
                format!("{}({})", f.name, f.f.label()),
                s.map_or("-", |s| s.state).to_string(),
                if s.is_some_and(|s| s.cached) {
                    "キャッシュ"
                } else {
                    "再計算"
                }
                .to_string(),
            ]
        })
        .collect();
    let sz = b.size();
    let mut ch = vec![
        json!({"type": "table", "columns": ["#", "フィーチャ", "状態", "計算"], "rows": rows}),
        json!({"type": "kv", "rows": [
            ["外接箱", format!("{:.1} × {:.1} × {:.1} mm", sz[0], sz[1], sz[2])],
            ["体積", format!("{:.0} mm³", b.volume_mm3)],
            ["質量", format!("{:.1} g({})", crate::mass_g(&part.material, b.volume_mm3), part.material)],
            ["穴(円筒面から)", format!("{} 個", b.holes.len())],
        ]}),
    ];
    if let Some((_, e)) = &b.error {
        ch.push(json!({"type": "kv", "rows": [["エラー", e]]}));
    }
    json!({"type": "section", "title": "機械設計", "children": ch})
}

/// 三面図(第三角法: 上に平面図、下に正面図、右に右側面図)。辺は全部実線(隠れ線の判定は未実装)
pub fn drawing(doc: &Document) -> Option<Vec<Item>> {
    let (_, part) = part_of(doc)?;
    let b = build(&part);
    b.body.as_ref()?;
    let (lo, hi) = b.bbox;
    let (w, d, h) = (hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]);
    let gap = 0.35 * w.max(d).max(h);
    // 正面図の原点(左下)を (0,0) に置く。平面図は上、右側面図は右
    let at = |k: usize| match k {
        0 => [-lo[0], -lo[2]],
        1 => [-lo[0], h + gap - lo[1]],
        _ => [w + gap - lo[1], -lo[2]],
    };
    let mut dr = Drawing::default();
    let c = ink();
    let lw = 0.25;
    for e in &b.edges {
        for p in e.windows(2) {
            let proj = |q: [f64; 3], k: usize| match k {
                0 => [q[0], q[2]],
                1 => [q[0], q[1]],
                _ => [q[1], q[2]],
            };
            for k in 0..3 {
                let o = at(k);
                let (a, z) = (proj(p[0], k), proj(p[1], k));
                dr.line(None, c, [a[0] + o[0], a[1] + o[1]], [z[0] + o[0], z[1] + o[1]], lw);
            }
        }
    }
    let t = 3.2;
    let dim = |dr: &mut Drawing, a: [f64; 2], z: [f64; 2], n: [f64; 2], label: String| {
        let off = 8.0;
        let q = |p: [f64; 2], k: f64| [p[0] + n[0] * k, p[1] + n[1] * k];
        dr.line(None, MUTE, q(a, 2.0), q(a, off + 2.0), 0.13);
        dr.line(None, MUTE, q(z, 2.0), q(z, off + 2.0), 0.13);
        dr.line(None, MUTE, q(a, off), q(z, off), 0.13);
        let m = q([(a[0] + z[0]) / 2.0, (a[1] + z[1]) / 2.0], off + 3.0);
        dr.text(MUTE, m, t, &label, Anchor::Center);
    };
    dim(&mut dr, [0.0, 0.0], [w, 0.0], [0.0, -1.0], format!("{w:.1}"));
    dim(&mut dr, [w, 0.0], [w, h], [1.0, 0.0], format!("{h:.1}"));
    let o = at(1);
    dim(
        &mut dr,
        [w + o[0].min(0.0), o[1] + d],
        [w + o[0].min(0.0), o[1]],
        [1.0, 0.0],
        format!("{d:.1}"),
    );
    dr.text(RED, [0.0, -22.0], t, "正面図", Anchor::Left);
    dr.text(RED, [0.0, h + gap + d + 6.0], t, "平面図", Anchor::Left);
    dr.text(RED, [w + gap, -22.0], t, "右側面図", Anchor::Left);
    dr.text(
        MUTE,
        [0.0, -34.0],
        t,
        &format!("{}  {}", part.name, summary(&part, &b)),
        Anchor::Left,
    );
    Some(dr.items)
}
