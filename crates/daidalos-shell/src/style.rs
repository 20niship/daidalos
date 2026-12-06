//! 共通の見た目: 寸法・フォント・角丸・描画ヘルパ(値は `docs/mock/ui.html` の CSS)。

use egui::{
    Align2, Color32, FontFamily, FontId, Painter, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2,
};

use crate::theme::Theme;

/// 角丸: 小(入力欄・チップ・ツリー行・バッジ)、中(ボタン・リボンパネル・ctx)、大(パレット)
pub const R_SM: f32 = 2.0;
pub const R: f32 = 3.0;
pub const R_LG: f32 = 6.0;

/// 文字サイズ(モックの 12px / 11.5px / 11px / 10.5px / 10px)
pub const F_BODY: f32 = 12.0;
pub const F_SM: f32 = 11.5;
pub const F_XS: f32 = 11.0;
pub const F_TINY: f32 = 10.5;
pub const F_MONO: f32 = 11.0;

/// 表・リスト・ツリーの行の高さ
pub const H_ROW: f32 = 22.0;
/// ドック見出し(`.ph`)・下部タブ(`.btabs`)・ビューバー(`.vcb`)
pub const H_HEAD: f32 = 24.0;
pub const H_TAB: f32 = 26.0;
/// ボタン(`.btn`)・入力欄の高さ
pub const H_BTN: f32 = 22.0;
/// パネルどうしの隙間(`.work` の gap / padding)
pub const GAP: i8 = 3;
/// 日本語フォントはグリフが行の中心より上に出るので、縦中央寄せの文字だけ下げる
pub const TEXT_DY: f32 = 1.0;

pub fn body(s: f32) -> FontId {
    FontId::proportional(s)
}

pub fn bold(s: f32) -> FontId {
    FontId::new(s, FontFamily::Name("bold".into()))
}

pub fn mono(s: f32) -> FontId {
    FontId::monospace(s)
}

/// 点 `pos` を基準に 1 行描く。描いた範囲を返す
pub fn text(p: &Painter, pos: Pos2, a: Align2, s: impl ToString, f: FontId, c: Color32) -> Rect {
    let dy = if a.y() == egui::Align::Center { TEXT_DY } else { 0.0 };
    p.text(pos + vec2(0.0, dy), a, s.to_string(), f, c)
}

/// 文字の幅
pub fn text_w(p: &Painter, s: &str, f: FontId) -> f32 {
    p.layout_no_wrap(s.to_string(), f, Color32::PLACEHOLDER).size().x
}

/// 幅に収まらなければ末尾を「…」にする
pub fn fit(p: &Painter, s: &str, f: &FontId, w: f32) -> String {
    if text_w(p, s, f.clone()) <= w {
        return s.to_string();
    }
    let mut out: String = s.to_string();
    while !out.is_empty() && text_w(p, &format!("{out}…"), f.clone()) > w {
        out.pop();
    }
    format!("{out}…")
}

/// 内側 1px の枠
pub fn frame(p: &Painter, r: Rect, radius: f32, fill: Color32, line: Option<Color32>) {
    p.rect_filled(r, radius, fill);
    if let Some(l) = line {
        p.rect_stroke(r, radius, Stroke::new(1.0, l), StrokeKind::Inside);
    }
}

pub fn hline(p: &Painter, r: Rect, y: f32, c: Color32) {
    p.line_segment([pos2(r.left(), y), pos2(r.right(), y)], Stroke::new(1.0, c));
}

pub fn vline(p: &Painter, x: f32, r: Rect, c: Color32) {
    p.line_segment([pos2(x, r.top()), pos2(x, r.bottom())], Stroke::new(1.0, c));
}

/// 全幅で高さ `h` の行を確保する
pub fn row(ui: &mut Ui, h: f32, sense: Sense) -> (Rect, Response) {
    ui.allocate_exact_size(vec2(ui.available_width(), h), sense)
}

/// ドックの外枠(白地に 1px の線)。中身は `add` で描く。残りの領域を全部使う
pub fn dock<R>(ui: &mut Ui, t: &Theme, add: impl FnOnce(&mut Ui) -> R) -> R {
    let r = ui.available_rect_before_wrap();
    ui.painter().rect_filled(r, 0.0, t.panel.color());
    ui.allocate_rect(r, Sense::hover());
    let inner = r.shrink(1.0);
    let out = ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
        ui.set_clip_rect(inner.intersect(ui.clip_rect()));
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        add(ui)
    });
    ui.painter()
        .rect_stroke(r, 0.0, Stroke::new(1.0, t.line.color()), StrokeKind::Inside);
    out.inner
}

/// ドック見出し(`.ph`): panel2 地、下に線、太字。右端に `right` の文字(mono 10px)と、あれば ×
pub fn dock_head(ui: &mut Ui, t: &Theme, title: &str, right: &str, icon: Option<&str>) -> Response {
    let (r, resp) = row(ui, H_HEAD, Sense::hover());
    let p = ui.painter();
    p.rect_filled(r, 0.0, t.panel2.color());
    hline(p, r, r.bottom() - 0.5, t.line.color());
    let mut x = r.left() + 8.0;
    if let Some(i) = icon {
        crate::icons::draw(p, i, pos2(x + 7.5, r.center().y), 15.0, t.ic.color());
        x += 21.0;
    }
    text(
        p,
        pos2(x, r.center().y),
        Align2::LEFT_CENTER,
        title,
        bold(F_BODY),
        t.ink.color(),
    );
    if !right.is_empty() {
        text(
            p,
            pos2(r.right() - 8.0, r.center().y),
            Align2::RIGHT_CENTER,
            right,
            mono(10.0),
            t.mute.color(),
        );
    }
    resp
}

/// `.btn`: 高さ 22px、左右 10px、線 1px、角 3px。`primary` は緑(`--py`)
pub fn button(ui: &mut Ui, t: &Theme, label: &str, enabled: bool, primary: bool) -> Response {
    let w = text_w(ui.painter(), label, body(F_BODY)) + 20.0;
    let (r, resp) = ui.allocate_exact_size(vec2(w, H_BTN), if enabled { Sense::click() } else { Sense::hover() });
    let hot = enabled && resp.hovered();
    let (fill, line, ink) = if primary {
        (t.py.color(), t.py.color(), t.accent_ink.color())
    } else if hot {
        (t.hover.color(), t.hover_line.color(), t.ink.color())
    } else {
        (t.panel.color(), t.line.color(), t.ink.color())
    };
    let p = ui.painter();
    frame(p, r, R, fill, Some(line));
    let ink = if enabled { ink } else { ink.gamma_multiply(0.5) };
    text(p, r.center(), Align2::CENTER_CENTER, label, body(F_BODY), ink);
    resp
}

/// 入力欄の見た目(`.box`): 高さ 22px、線 1px、角 2px。文字は左 6px
pub fn field_box(p: &Painter, t: &Theme, r: Rect, s: &str, color: Color32) {
    frame(p, r, R_SM, t.panel.color(), Some(t.line.color()));
    let f = body(F_BODY);
    let s = fit(p, s, &f, r.width() - 12.0);
    text(p, pos2(r.left() + 6.0, r.center().y), Align2::LEFT_CENTER, s, f, color);
}

/// 状態チップ(`.st`): 10.5px、線は文字色、角 2px。右端を `right` に合わせて描き、幅を返す
pub fn chip_right(p: &Painter, right: Pos2, label: &str, color: Color32) -> f32 {
    let f = body(F_TINY);
    let w = text_w(p, label, f.clone()) + 12.0;
    let r = Rect::from_min_size(pos2(right.x - w, right.y - 8.0), vec2(w, 16.0));
    p.rect_stroke(r, R_SM, Stroke::new(1.0, color), StrokeKind::Inside);
    text(p, r.center(), Align2::CENTER_CENTER, label, f, color);
    w
}

/// ドキュメントタブ・下部タブなどの「選択中」の上線(accent 2px)
pub fn top_bar(p: &Painter, r: Rect, c: Color32) {
    p.rect_filled(Rect::from_min_size(r.min, vec2(r.width(), 2.0)), 0.0, c);
}

/// 幅 `w` で最大 2 行にする(あふれは末尾を「…」)。1 文字ずつ実測する
pub fn wrap2(p: &Painter, s: &str, f: &FontId, w: f32) -> Vec<String> {
    let mut lines = vec![String::new()];
    for c in s.chars() {
        let cur = lines.last().expect("1 行はある");
        if text_w(p, &format!("{cur}{c}"), f.clone()) > w {
            if lines.len() == 2 {
                let last = lines.pop().expect("2 行目");
                lines.push(fit(p, &format!("{last}{c}"), f, w));
                break;
            }
            if c == ' ' {
                lines.push(String::new());
                continue;
            }
            lines.push(c.to_string());
        } else {
            lines.last_mut().expect("1 行はある").push(c);
        }
    }
    lines
}

/// 文字の色を無効表示にする(モックの `opacity:.36`)
pub fn dim(c: Color32, enabled: bool) -> Color32 {
    if enabled { c } else { c.gamma_multiply(0.36) }
}

/// ASCII だけなら等幅(数字・単位・ID を揃える)、日本語を含めば本文フォント
pub fn auto_font(s: &str, size: f32) -> FontId {
    if s.is_ascii() { mono(size) } else { body(size) }
}

/// チェックボックス(13px、角 2px)を `c` を中心に描く
pub fn checkbox(p: &Painter, t: &Theme, c: Pos2, on: bool) {
    let r = Rect::from_center_size(c, vec2(13.0, 13.0));
    if on {
        p.rect_filled(r, R_SM, t.accent.color());
        let st = Stroke::new(1.6, t.accent_ink.color());
        p.line_segment([c + vec2(-3.5, 0.0), c + vec2(-1.0, 2.8)], st);
        p.line_segment([c + vec2(-1.0, 2.8), c + vec2(3.6, -2.8)], st);
    } else {
        frame(p, r, R_SM, t.panel.color(), Some(t.mute.color()));
    }
}

/// 枠付きのドロップダウン(文字は枠の縦中央、▼ は小さく)。`content` で `menu_item` を並べる
pub fn dropdown(
    ui: &mut Ui,
    t: &Theme,
    id: impl std::hash::Hash + std::fmt::Debug,
    r: Rect,
    label: &str,
    content: impl FnOnce(&mut Ui),
) {
    let resp = ui.interact(r, ui.scope_id().with(id), Sense::click());
    let p = ui.painter();
    let (fill, line) = if resp.hovered() {
        (t.hover, t.hover_line)
    } else {
        (t.panel, t.line)
    };
    frame(p, r, R_SM, fill.color(), Some(line.color()));
    let f = body(F_BODY);
    let s = fit(p, label, &f, r.width() - 26.0);
    text(
        p,
        pos2(r.left() + 6.0, r.center().y),
        Align2::LEFT_CENTER,
        s,
        f,
        t.ink.color(),
    );
    crate::icons::draw(
        p,
        "chev-down",
        pos2(r.right() - 11.0, r.center().y),
        12.0,
        t.mute.color(),
    );
    egui::Popup::menu(&resp).width(r.width().max(140.0)).show(|ui| {
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        content(ui);
    });
}

/// ドロップダウンの項目 1 行(22px)。選ばれたら true
pub fn menu_item(ui: &mut Ui, t: &Theme, label: &str, selected: bool) -> bool {
    let (r, resp) = row(ui, H_ROW, Sense::click());
    let p = ui.painter();
    if resp.hovered() {
        p.rect_filled(r, R_SM, t.hover.color());
    } else if selected {
        p.rect_filled(r, R_SM, t.cur_row());
    }
    let f = if selected { bold(F_BODY) } else { body(F_BODY) };
    text(
        p,
        pos2(r.left() + 8.0, r.center().y),
        Align2::LEFT_CENTER,
        label,
        f,
        t.ink.color(),
    );
    resp.clicked()
}
