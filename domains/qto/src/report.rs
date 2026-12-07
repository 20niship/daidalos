//! 積算の表示(パネル)と xlsx 出力。

use rust_xlsxwriter::{Format, Workbook};
use serde_json::{Value, json};

use crate::*;

/// 中央の「概算工事費 内訳」。`after` は最適化を適用した場合の試算(あれば差を出す)
pub fn center_panel(e: &Estimate, after: Option<&Estimate>) -> Value {
    // 延床面積のない積算(土木など)には面積あたりの単価を出さない
    let mut rows: Vec<[String; 2]> = vec![["概算工事費(税抜)".into(), format!("{} 円", thousands(e.total))]];
    if e.floor_area > 0.0 {
        rows.push(["延床面積あたり".into(), format!("{} 円/m²", thousands(e.per_m2()))]);
        rows.push(["坪単価".into(), format!("{} 円/坪", thousands(e.per_tsubo()))]);
    }
    rows.push(["直接工事費".into(), format!("{} 円", thousands(e.direct))]);
    rows.push([
        format!("諸経費({:.0}%)", e.overhead_rate * 100.0),
        format!("{} 円", thousands(e.overhead)),
    ]);
    let mut ch: Vec<Value> = vec![json!({"type": "kv", "rows": rows})];
    if let Some(a) = after {
        let d = a.total - e.total;
        ch.push(json!({"type": "kv", "rows": [["最適化を適用した場合", format!("{} 円({}{:.2} 百万円)", thousands(a.total), if d < 0.0 { "−" } else { "+" }, d.abs() / 1e6)]]}));
    }
    let bw = e.by_work();
    ch.push(
        json!({"type": "chart", "kind": "bar", "title": format!("工種別(百万円): {}",
        bw.iter().map(|(w, v)| format!("{w} {:.1}", v / 1e6)).collect::<Vec<_>>().join(" / ")),
        "series": bw.iter().map(|w| w.1 / 1e6).collect::<Vec<_>>()}),
    );
    ch.push(
        json!({"type": "table", "columns": ["工種", "項目", "数量", "単位", "単価", "金額", "数量の出どころ"],
        "rows": e.items.iter().map(|i| vec![
            i.row.work.clone(), i.row.name.clone(),
            if i.row.unit == "t" || i.row.unit == "m³" { format!("{:.1}", i.row.qty) } else { thousands(i.row.qty) },
            i.row.unit.clone(),
            i.price.map_or("—".into(), thousands), thousands(i.amount),
            format!("[{}] {}", i.row.origin.label(), i.row.note)]).collect::<Vec<_>>()}),
    );
    json!({"type": "section", "title": "概算工事費 内訳", "children": ch})
}

/// 左の「積算」パネル(工種別・合計・ボタン)
pub fn side_panel(e: &Estimate) -> Value {
    let mut work: Vec<Vec<String>> = e
        .by_work()
        .into_iter()
        .map(|(w, v)| vec![w, format!("{:.1} 百万円", v / 1e6)])
        .collect();
    work.push(vec!["概算工事費(税抜)".into(), format!("{:.2} 億円", e.total / 1e8)]);
    json!({"type": "section", "title": "積算", "children": [
        {"type": "section", "title": "工種別", "children": [{"type": "table", "columns": ["工種", "金額"], "rows": work}]},
        {"type": "kv", "rows": [["単価マスタ", e.master.clone()], ["諸経費率", format!("{:.0}%", e.overhead_rate * 100.0)]]},
        {"type": "button", "label": "数量を拾う", "command": "qto.take"},
        {"type": "button", "label": "単価を適用(版を作る)", "command": "qto.price"},
        {"type": "button", "label": "前回と比較", "command": "qto.compare"},
        {"type": "button", "label": "内訳書を出力(Excel)", "command": "qto.excel"},
    ]})
}

/// 内訳書(内訳・工種別・前回との差分)を xlsx に書く
pub fn to_xlsx(e: &Estimate, old: Option<&Estimate>, path: &str) -> Result<(), String> {
    let x = |r: rust_xlsxwriter::XlsxError| r.to_string();
    let mut wb = Workbook::new();
    let bold = Format::new().set_bold();
    let num = Format::new().set_num_format("#,##0");
    let ws = wb.add_worksheet();
    ws.set_name("内訳書").map_err(x)?;
    for (c, h) in ["工種", "項目", "数量", "単位", "単価", "金額", "数量の出どころ"]
        .iter()
        .enumerate()
    {
        ws.write_with_format(0, c as u16, *h, &bold).map_err(x)?;
    }
    for (r, i) in e.items.iter().enumerate() {
        let r = r as u32 + 1;
        ws.write(r, 0, &i.row.work).map_err(x)?;
        ws.write(r, 1, &i.row.name).map_err(x)?;
        ws.write_with_format(r, 2, i.row.qty, &Format::new().set_num_format("#,##0.0"))
            .map_err(x)?;
        ws.write(r, 3, &i.row.unit).map_err(x)?;
        match i.price {
            Some(p) => ws.write_with_format(r, 4, p, &num).map_err(x)?,
            None => ws.write(r, 4, "未設定").map_err(x)?,
        };
        ws.write_with_format(r, 5, i.amount, &num).map_err(x)?;
        ws.write(r, 6, format!("{} {}", i.row.origin.label(), i.row.note))
            .map_err(x)?;
    }
    let n = e.items.len() as u32 + 2;
    for (k, (label, v)) in [
        ("直接工事費", e.direct),
        (&format!("諸経費({:.0}%)", e.overhead_rate * 100.0), e.overhead),
        ("概算工事費(税抜)", e.total),
        ("延床面積あたり(円/m²)", e.per_m2()),
        ("坪単価(円/坪)", e.per_tsubo()),
    ]
    .iter()
    .enumerate()
    {
        ws.write_with_format(n + k as u32, 1, *label, &bold).map_err(x)?;
        ws.write_with_format(n + k as u32, 5, *v, &num).map_err(x)?;
    }
    ws.set_column_width(1, 28).map_err(x)?;
    ws.set_column_width(6, 24).map_err(x)?;
    let ws = wb.add_worksheet();
    ws.set_name("工種別").map_err(x)?;
    ws.write_with_format(0, 0, "工種", &bold).map_err(x)?;
    ws.write_with_format(0, 1, "金額", &bold).map_err(x)?;
    for (r, (w, v)) in e.by_work().iter().enumerate() {
        ws.write(r as u32 + 1, 0, w).map_err(x)?;
        ws.write_with_format(r as u32 + 1, 1, *v, &num).map_err(x)?;
    }
    if let Some(o) = old {
        let ws = wb.add_worksheet();
        ws.set_name("前回との差分").map_err(x)?;
        for (c, h) in ["項目", "数量の差", "金額の差"].iter().enumerate() {
            ws.write_with_format(0, c as u16, *h, &bold).map_err(x)?;
        }
        for (r, (k, q, m)) in diff(o, e).iter().enumerate() {
            ws.write(r as u32 + 1, 0, k).map_err(x)?;
            ws.write(r as u32 + 1, 1, *q).map_err(x)?;
            ws.write_with_format(r as u32 + 1, 2, *m, &num).map_err(x)?;
        }
    }
    wb.save(path).map_err(x)
}
