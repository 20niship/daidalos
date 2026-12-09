//! 申請図書: 配置図・天空率算定表・三斜求積図・日影図・天空図を 1 つの PDF(と配置図の DXF)にする。
//! PDF の組み立ては `daidalos_view::pdf`(ビュー/シートの PDF と同じ)。

use daidalos_command::{CommandError, Exec};
use daidalos_core::Document;
use daidalos_view::{Anchor, Drawing, rgb};
use serde_json::{Value, json};

use crate::ads;
use crate::shadow::P2;

fn fail<T>(msg: impl Into<String>) -> Result<T, CommandError> {
    Err(CommandError::Failed(msg.into()))
}

/// 罫線つきの表のページ。`widths` は列の幅(文字 1 つ = 1 単位)、1 ページ 36 行まで
fn table_pages(
    title: &str,
    notes: &[String],
    cols: &[&str],
    widths: &[f64],
    rows: &[Vec<String>],
) -> Vec<(String, Drawing)> {
    const PER: usize = 36;
    const LH: f64 = 2.0;
    let ink = rgb(0x10141c);
    let w: f64 = widths.iter().sum();
    let chunks: Vec<&[Vec<String>]> = if rows.is_empty() {
        vec![&[]]
    } else {
        rows.chunks(PER).collect()
    };
    let n = chunks.len();
    chunks
        .into_iter()
        .enumerate()
        .map(|(pi, ch)| {
            let mut d = Drawing::default();
            let name = if n > 1 {
                format!("{title}({}/{n})", pi + 1)
            } else {
                title.to_string()
            };
            d.text(ink, [0.0, 3.0], 1.6, &name, Anchor::Left);
            for (i, t) in notes.iter().enumerate() {
                d.text(ink, [0.0, 1.0 - i as f64 * 1.4], 1.0, t, Anchor::Left);
            }
            let top = -(notes.len() as f64) * 1.4 - 1.0;
            let mut y = top;
            let row = |d: &mut Drawing, cells: &[String], head: bool, y: f64| {
                d.line(None, ink, [0.0, y], [w, y], 0.05);
                let mut x = 0.0;
                for (c, cw) in cells.iter().zip(widths) {
                    d.text(
                        ink,
                        [x + cw / 2.0, y - LH * 0.7],
                        if head { 1.0 } else { 0.9 },
                        c,
                        Anchor::Center,
                    );
                    x += cw;
                }
            };
            row(&mut d, &cols.iter().map(|c| c.to_string()).collect::<Vec<_>>(), true, y);
            y -= LH;
            for r in ch {
                row(&mut d, r, false, y);
                y -= LH;
            }
            d.line(None, ink, [0.0, y], [w, y], 0.05);
            let mut x = 0.0;
            for cw in std::iter::once(&0.0).chain(widths) {
                x += cw;
                d.line(None, ink, [x, top], [x, y], 0.05);
            }
            (name, d)
        })
        .collect()
}

fn pct(v: f64) -> String {
    format!("{:.3}", v * 100.0)
}

/// 三斜求積図: 敷地を頂点 1 から扇形の三角形に分け、底辺・高さ・面積を書く
fn triangle_figure(l: &ads::Lot) -> Drawing {
    let mut d = Drawing::default();
    let ink = rgb(0x10141c);
    let p = &l.boundary;
    let tri = ads::triangle_table(p);
    let (lo, hi) = crate::shadow::bbox(p);
    let u = ((hi[0] - lo[0]).max(hi[1] - lo[1]) / 40.0).max(0.2);
    for i in 1..p.len().saturating_sub(1) {
        let (o, a, b) = (p[0], p[i], p[i + 1]);
        for (s, e) in [(o, a), (a, b), (b, o)] {
            d.line(None, ink, s, e, 0.08 * u);
        }
        // 高さの足(頂点 o から底辺 a-b へ)
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let t = ((o[0] - a[0]) * dx + (o[1] - a[1]) * dy) / (dx * dx + dy * dy).max(1e-12);
        let foot = [a[0] + t * dx, a[1] + t * dy];
        d.dashed(None, rgb(0xd33030), o, foot, 0.05 * u);
        let c: P2 = [(o[0] + a[0] + b[0]) / 3.0, (o[1] + a[1] + b[1]) / 3.0];
        let t = tri[i - 1];
        d.text(
            rgb(0x2f6fd0),
            c,
            0.9 * u,
            &format!("△{i}  {:.2}×{:.2}÷2={:.2}", t.0, t.1, t.2),
            Anchor::Center,
        );
    }
    d.text(
        ink,
        [lo[0], hi[1] + 3.0 * u],
        1.4 * u,
        &format!("三斜求積図  敷地面積 {:.2} m²", tri.iter().map(|t| t.2).sum::<f64>()),
        Anchor::Left,
    );
    d
}

/// 申請図書のページ(題名, 図面)
pub fn pages(doc: &Document) -> Result<Vec<(String, Drawing)>, String> {
    let Some((_, l)) = ads::lot(doc) else {
        return Err("敷地がありません".into());
    };
    let mut out: Vec<(String, Drawing)> = Vec::new();
    let plan = |k: &str| Drawing {
        items: crate::ads_view::sheet(doc, k),
    };
    out.push(("配置図".into(), plan("env:ads")));
    if let Some((rs, rows)) = ads::sky_all(doc) {
        let bad = rows.iter().filter(|r| !r.ok()).count();
        let notes = vec![
            format!(
                "用途地域 {}   取扱方式 {}   敷地面積 {:.2} m²",
                l.zone,
                l.method.label(),
                ads::lot_area(&l)
            ),
            format!(
                "判定: {}(計1 = システム計算、計2 = 方位積分・{}の小数処理。どちらも計画 ≧ 適合で適合)",
                if bad == 0 {
                    "すべて適合".to_string()
                } else {
                    format!("{bad} 点が不適合")
                },
                l.method.label()
            ),
        ];
        let reg: Vec<Vec<String>> = rs
            .iter()
            .map(|r| {
                vec![
                    r.kind.label().into(),
                    format!("{}", r.edge + 1),
                    format!("{:.2}", r.k),
                    format!("{:.1}", r.base_h),
                    format!("{:.2}", r.setback),
                    format!("{}", r.points.len()),
                ]
            })
            .collect();
        out.extend(table_pages(
            "天空率算定領域",
            &notes,
            &["斜線", "境界線", "勾配", "立上り m", "後退 m", "測定点"],
            &[8.0, 8.0, 8.0, 10.0, 8.0, 8.0],
            &reg,
        ));
        let table: Vec<Vec<String>> = rows
            .iter()
            .map(|r| {
                vec![
                    r.kind.into(),
                    format!("{}", r.edge),
                    format!("{}", r.no),
                    pct(r.plan),
                    pct(r.conform),
                    format!("{:+.3}", r.diff() * 100.0),
                    pct(r.plan2),
                    pct(r.conform2),
                    format!("{:+.3}", r.diff2() * 100.0),
                    (if r.ok() { "適合" } else { "不適合" }).into(),
                ]
            })
            .collect();
        out.extend(table_pages(
            "天空率算定表",
            &notes,
            &[
                "斜線",
                "境界線",
                "測定点",
                "計画 計1%",
                "適合 計1%",
                "差1",
                "計画 計2%",
                "適合 計2%",
                "差2",
                "判定",
            ],
            &[7.0, 7.0, 7.0, 11.0, 11.0, 8.0, 11.0, 11.0, 8.0, 8.0],
            &table,
        ));
        out.push(("天空図".into(), plan("env:skyrate")));
    }
    if l.boundary.len() >= 3 {
        out.push(("三斜求積図".into(), triangle_figure(&l)));
    }
    if let Some(items) = crate::view::sheet(doc, "env:isochrone")
        && crate::analysis(doc).is_some()
    {
        out.push(("日影図".into(), Drawing { items }));
    }
    Ok(out)
}

pub fn call(cx: &mut Exec<'_>) -> Result<Value, CommandError> {
    let Some(path) = cx
        .args()
        .get("path")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(String::from)
    else {
        return fail("path(出力先の PDF)が必要です");
    };
    let pages = pages(cx.doc()).map_err(CommandError::Failed)?;
    let bytes = daidalos_view::pdf::drawings_to_pdf(&pages);
    std::fs::write(&path, &bytes).map_err(|e| CommandError::Failed(format!("{path}: {e}")))?;
    let mut msg = format!(
        "申請図書 {} ページを {path} に出力({} KB)",
        pages.len(),
        bytes.len() / 1024
    );
    if let Some(dxf) = cx.args().get("dxf").and_then(Value::as_str).filter(|s| !s.is_empty()) {
        let s = daidalos_io::dxf::drawing_to_dxf(&pages[0].1, cx.doc(), 100.0);
        std::fs::write(dxf, s).map_err(|e| CommandError::Failed(format!("{dxf}: {e}")))?;
        msg += &format!("、配置図を {dxf}(DXF)に出力");
    }
    Ok(
        json!({"message": msg, "path": path, "pages": pages.len(), "titles": pages.iter().map(|p| p.0.clone()).collect::<Vec<_>>()}),
    )
}
