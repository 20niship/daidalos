//! 差分レポート(HTML): 件数・統計・変更点の一覧と、図(2D の差分図の SVG など)。

use std::fmt::Write;

use daidalos_core::Document;
use daidalos_diff::{GroupBy, Status, kind_label};

use crate::diff::{DiffSession, color_of};

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn hex(c: [f32; 4]) -> String {
    format!(
        "#{:02x}{:02x}{:02x}",
        (c[0] * 255.0) as u8,
        (c[1] * 255.0) as u8,
        (c[2] * 255.0) as u8
    )
}

/// `figs` は (見出し, SVG や img の HTML)
pub fn html(s: &DiffSession, doc: &Document, figs: Option<&[(String, String)]>) -> String {
    let d = &s.diff;
    let title = doc
        .query::<(&daidalos_core::components::Category, &daidalos_core::components::Name)>()
        .iter()
        .find(|(c, _)| c.0 == daidalos_core::components::PROJECT_TITLE)
        .map_or("モデル".to_string(), |(_, n)| n.0.clone());
    let mut o = String::new();
    let _ = write!(
        o,
        "<!doctype html><html lang=\"ja\"><head><meta charset=\"utf-8\"><title>差分レポート</title><style>\
body{{font-family:'Noto Sans CJK JP','Hiragino Sans',sans-serif;margin:24px;color:#1d2126;max-width:1100px}}\
h1{{font-size:22px;border-bottom:3px solid #1d2126;padding-bottom:6px}}h2{{font-size:16px;margin-top:28px;border-left:5px solid #3a6ea5;padding-left:8px}}\
table{{border-collapse:collapse;font-size:12px;margin:8px 0}}td,th{{border:1px solid #c5ccd4;padding:3px 8px;text-align:right}}th{{background:#eef1f5}}td:first-child,th:first-child{{text-align:left}}\
.chip{{display:inline-block;padding:2px 10px;margin-right:8px;border-radius:10px;color:#fff;font-weight:bold;font-size:13px}}\
.fig{{border:1px solid #c5ccd4;padding:6px;margin:10px 0;background:#fff}}.fig svg,.fig img{{max-width:100%;height:auto}}small{{color:#68707a}}</style></head><body>\
<h1>モデル差分レポート — {}</h1><p><small>旧: {} ／ 新: 現在のモデル ／ 移動の許容 {:.1} mm</small></p><p>",
        esc(&title),
        esc(&s.label),
        s.opts.move_tol * 1000.0
    );
    for st in Status::ALL {
        let _ = write!(
            o,
            "<span class=\"chip\" style=\"background:{}\">{} {}</span>",
            hex(color_of(st)),
            st.label(),
            d.count(st)
        );
    }
    o.push_str("</p>");
    for (t, f) in figs.into_iter().flatten() {
        let _ = write!(o, "<h2>{}</h2><div class=\"fig\">{f}</div>", esc(t));
    }
    for by in [GroupBy::Kind, GroupBy::Level] {
        let st = daidalos_diff::stats(d, by);
        let _ = write!(
            o,
            "<h2>{}ごとの統計</h2><table><tr><th>{}</th><th>追加</th><th>削除</th><th>移動</th><th>変更</th><th>変更なし</th><th>延長の増減 m</th><th>面積の増減 m²</th><th>体積の増減 m³</th></tr>",
            by.label(),
            by.label()
        );
        for r in st.rows.iter().chain(Some(&st.total)) {
            let q = r.delta();
            let _ = write!(
                o,
                "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{:+.1}</td><td>{:+.1}</td><td>{:+.2}</td></tr>",
                esc(&r.group),
                r.added,
                r.removed,
                r.moved,
                r.changed,
                r.unchanged,
                q.length,
                q.area,
                q.volume
            );
        }
        o.push_str("</table>");
    }
    o.push_str(
        "<h2>変更点の一覧</h2><table><tr><th>状態</th><th>種類</th><th>名前</th><th>レベル</th><th>内容</th></tr>",
    );
    let mut row = |st: Status, e: &daidalos_diff::Elem, what: String| {
        let _ = write!(
            o,
            "<tr><td style=\"color:{}\"><b>{}</b></td><td>{}</td><td>{}</td><td>{}</td><td style=\"text-align:left\">{}</td></tr>",
            hex(color_of(st)),
            st.label(),
            e.kind.map_or("", kind_label),
            esc(&e.name),
            esc(&e.level),
            esc(&what)
        );
    };
    for k in d.added.iter().take(400) {
        if let Some(e) = d.elem_b(*k) {
            row(Status::Added, e, String::new());
        }
    }
    for k in d.removed.iter().take(400) {
        if let Some(e) = d.elem_a(*k) {
            row(Status::Removed, e, String::new());
        }
    }
    for m in d.moved.iter().take(400) {
        if let Some(e) = d.elem_b(m.pair.b) {
            let w = if m.dist > 0.0 {
                format!(
                    "{:.0} mm 移動 Δ({:+.0}, {:+.0}, {:+.0}) mm",
                    m.dist * 1000.0,
                    m.delta[0] * 1e3,
                    m.delta[1] * 1e3,
                    m.delta[2] * 1e3
                )
            } else {
                format!("回転 {:+.1}°", m.rot.to_degrees())
            };
            row(Status::Moved, e, w);
        }
    }
    for (p, c) in d.changed.iter().take(400) {
        if let Some(e) = d.elem_b(p.b) {
            let mut w = Vec::new();
            if let Some((a, b)) = &c.name {
                w.push(format!("名前 {a} → {b}"));
            }
            if let Some((a, b)) = &c.level {
                w.push(format!("レベル {a} → {b}"));
            }
            if let Some((a, b)) = &c.category {
                w.push(format!("カテゴリ {a} → {b}"));
            }
            if let Some((a, b)) = &c.shape {
                w.push(format!(
                    "寸法 {:.3}×{:.3}×{:.3} → {:.3}×{:.3}×{:.3}",
                    a[0], a[1], a[2], b[0], b[1], b[2]
                ));
            }
            for pc in c.props.iter().take(4) {
                let f = |v: &Option<serde_json::Value>| v.as_ref().map_or("(なし)".into(), |v| v.to_string());
                w.push(format!("{}: {} → {}", pc.component, f(&pc.old), f(&pc.new)));
            }
            row(Status::Changed, e, w.join(" / "));
        }
    }
    o.push_str("</table></body></html>");
    o
}
