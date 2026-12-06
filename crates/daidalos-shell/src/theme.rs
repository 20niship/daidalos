//! テーマ。色は `docs/mock/ui.html` の `:root` と同じ名前のトークンにまとめ、egui も自前描画もここから取る。

use std::collections::BTreeMap;
use std::path::Path;

use egui::{Color32, Stroke};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// `#rrggbb`
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    pub fn parse(s: &str) -> Option<Rgb> {
        let h = s.strip_prefix('#')?;
        if h.len() != 6 || !h.is_ascii() {
            return None;
        }
        let b = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok();
        Some(Rgb(b(0)?, b(2)?, b(4)?))
    }

    pub fn color(self) -> Color32 {
        Color32::from_rgb(self.0, self.1, self.2)
    }
}

impl Serialize for Rgb {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&format!("#{:02x}{:02x}{:02x}", self.0, self.1, self.2))
    }
}

impl<'de> Deserialize<'de> for Rgb {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Rgb, D::Error> {
        let s = String::deserialize(d)?;
        Rgb::parse(&s).ok_or_else(|| serde::de::Error::custom(format!("色は #rrggbb で書く: {s}")))
    }
}

const fn c(hex: u32) -> Rgb {
    Rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

/// モックの `:root` と同じ名前(`-` は `_`)。TOML のユーザーテーマも同じキー。書かなかったトークンは dark と同じ
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Theme {
    pub name: String,
    /// タイトルバー・アクティビティバーなど常に暗い枠
    pub chrome: Rgb,
    pub chrome2: Rgb,
    pub chrome_line: Rgb,
    pub chrome_ink: Rgb,
    pub chrome_mute: Rgb,
    pub bg: Rgb,
    pub rib: Rgb,
    pub panel: Rgb,
    pub panel2: Rgb,
    pub line: Rgb,
    pub line2: Rgb,
    pub ink: Rgb,
    pub mute: Rgb,
    pub ic: Rgb,
    pub hover: Rgb,
    pub hover_line: Rgb,
    pub accent: Rgb,
    pub accent_ink: Rgb,
    pub sel: Rgb,
    pub opt: Rgb,
    pub ctxtab: Rgb,
    pub lowr: Rgb,
    pub py: Rgb,
    pub wasm: Rgb,
    pub native: Rgb,
    pub script: Rgb,
    pub ok: Rgb,
    pub warn: Rgb,
    pub bad: Rgb,
    /// 2D 図面の紙・線・壁の塗り
    pub plan: Rgb,
    pub planline: Rgb,
    pub poche: Rgb,
}

impl Default for Theme {
    fn default() -> Self {
        Theme::dark()
    }
}

impl Theme {
    /// モックの `:root` と同じ。ただしモックは暗い枠(タイトルバー・アクティビティバー)を light でも暗くしており、こちらは枠も明るくする
    pub fn light() -> Theme {
        Theme {
            name: "light".into(),
            chrome: c(0xeceff3),
            chrome2: c(0xdfe3e8),
            chrome_line: c(0xc5cad0),
            chrome_ink: c(0x1d2126),
            chrome_mute: c(0x5f6873),
            bg: c(0xdfe2e6),
            rib: c(0xf5f6f7),
            panel: c(0xffffff),
            panel2: c(0xeceef1),
            line: c(0xc5cad0),
            line2: c(0xe3e6e9),
            ink: c(0x1d2126),
            mute: c(0x5f6873),
            ic: c(0x2f4760),
            hover: c(0xe1edf9),
            hover_line: c(0x9cc3ec),
            accent: c(0x0a6ccf),
            accent_ink: c(0xffffff),
            sel: c(0x0a6ccf),
            opt: c(0xe2760c),
            ctxtab: c(0x3f8a35),
            lowr: c(0x8aa0b8),
            py: c(0x2f7d47),
            wasm: c(0x7650b5),
            native: c(0x0a6ccf),
            script: c(0xa0761a),
            ok: c(0x2f8f5b),
            warn: c(0xc98a10),
            bad: c(0xcc3a2f),
            plan: c(0xffffff),
            planline: c(0x98a0a9),
            poche: c(0xc4c9cf),
        }
    }

    pub fn dark() -> Theme {
        Theme {
            name: "dark".into(),
            chrome: c(0x1a1c20),
            chrome2: c(0x2a2e35),
            chrome_line: c(0x3b4048),
            chrome_ink: c(0xe6e8eb),
            chrome_mute: c(0x9aa2ac),
            bg: c(0x15171a),
            rib: c(0x23262b),
            panel: c(0x1e2125),
            panel2: c(0x262a30),
            line: c(0x2c3036),
            line2: c(0x25282d),
            ink: c(0xe3e6ea),
            mute: c(0x98a1ac),
            ic: c(0x9fbbd8),
            hover: c(0x24384d),
            hover_line: c(0x3d6c9c),
            accent: c(0x5aa7ff),
            accent_ink: c(0x0b1a2b),
            sel: c(0x5aa7ff),
            opt: c(0xf08a2c),
            ctxtab: c(0x5fb552),
            lowr: c(0x6f86a0),
            py: c(0x55b877),
            wasm: c(0xa68be0),
            native: c(0x5aa7ff),
            script: c(0xd2a24a),
            ok: c(0x4cc38a),
            warn: c(0xe5a82c),
            bad: c(0xf0655a),
            plan: c(0x24282d),
            planline: c(0x6d7681),
            poche: c(0x474d55),
        }
    }

    /// 2D 図面の配色。紙が明るいテーマはモックの白い紙(既定)のまま、暗いテーマは暗い紙に明るい線
    pub fn drawing_palette(&self) -> daidalos_render::DrawingPalette {
        let f = |r: Rgb| [r.0, r.1, r.2, 255].map(|v| v as f32 / 255.0);
        let hex = |h: u32| f(Rgb((h >> 16) as u8, (h >> 8) as u8, h as u8));
        let lum = self.plan.0 as u32 + self.plan.1 as u32 + self.plan.2 as u32;
        if lum > 3 * 128 {
            return Default::default();
        }
        daidalos_render::DrawingPalette {
            paper: f(self.plan),
            ink: hex(0xe6e9ed),
            poche: f(self.poche),
            grid: hex(0x9aa3ad),
            equip_fill: hex(0x2f3b4b),
            equip_hatch: hex(0x4c6280),
            equip_line: hex(0x8fb4e3),
            ..Default::default()
        }
    }

    /// 全トークン (名前, 色)。検査用
    #[cfg(test)]
    pub fn tokens(&self) -> [(&'static str, Rgb); 32] {
        [
            ("chrome", self.chrome),
            ("chrome2", self.chrome2),
            ("chrome_line", self.chrome_line),
            ("chrome_ink", self.chrome_ink),
            ("chrome_mute", self.chrome_mute),
            ("bg", self.bg),
            ("rib", self.rib),
            ("panel", self.panel),
            ("panel2", self.panel2),
            ("line", self.line),
            ("line2", self.line2),
            ("ink", self.ink),
            ("mute", self.mute),
            ("ic", self.ic),
            ("hover", self.hover),
            ("hover_line", self.hover_line),
            ("accent", self.accent),
            ("accent_ink", self.accent_ink),
            ("sel", self.sel),
            ("opt", self.opt),
            ("ctxtab", self.ctxtab),
            ("lowr", self.lowr),
            ("py", self.py),
            ("wasm", self.wasm),
            ("native", self.native),
            ("script", self.script),
            ("ok", self.ok),
            ("warn", self.warn),
            ("bad", self.bad),
            ("plan", self.plan),
            ("planline", self.planline),
            ("poche", self.poche),
        ]
    }

    /// 2 色の混ぜ合わせ(a が 1 - k、b が k)。モックの `#e6f1e3` のような淡い塗りを、テーマの色から作る
    pub fn mix(a: Rgb, b: Rgb, k: f32) -> Color32 {
        let m = |x: u8, y: u8| (x as f32 * (1.0 - k) + y as f32 * k).round() as u8;
        Color32::from_rgb(m(a.0, b.0), m(a.1, b.1), m(a.2, b.2))
    }

    /// コンテキストタブ(緑)の淡い塗り
    pub fn ctx_fill(&self) -> Color32 {
        Theme::mix(self.rib, self.ctxtab, 0.15)
    }

    /// リボンのコンテキストパネルの地
    pub fn ctx_panel(&self) -> Color32 {
        Theme::mix(self.panel, self.ctxtab, 0.05)
    }

    /// 現在行(ツリー・リスト・ドック見出しの選択)の塗り
    pub fn cur_row(&self) -> Color32 {
        Theme::mix(self.panel, self.accent, if self.is_dark() { 0.3 } else { 0.16 })
    }

    /// 押している間のボタンの塗り
    pub fn pressed(&self) -> Color32 {
        Theme::mix(self.hover, self.accent, 0.2)
    }

    /// 暗い枠の中の入力欄(タイトルバーのコマンド検索)の地
    pub fn chrome_input(&self) -> Color32 {
        if self.is_dark() {
            Theme::mix(self.chrome, Rgb(0, 0, 0), 0.2)
        } else {
            self.panel.color()
        }
    }

    /// コードや出力の欄の地
    pub fn code_bg(&self) -> Color32 {
        Theme::mix(self.panel, self.panel2, 0.4)
    }

    /// パレットの背面を暗くする幕
    pub fn scrim(&self) -> Color32 {
        Color32::from_black_alpha(if self.is_dark() { 140 } else { 90 })
    }

    pub fn shadow(&self) -> Color32 {
        Color32::from_black_alpha(if self.is_dark() { 60 } else { 18 })
    }

    pub fn radius_sm(&self) -> f32 {
        crate::style::R_SM
    }

    pub fn radius_md(&self) -> f32 {
        crate::style::R
    }

    pub fn radius_lg(&self) -> f32 {
        crate::style::R_LG
    }

    pub fn is_dark(&self) -> bool {
        let p = self.panel;
        (p.0 as u32 + p.1 as u32 + p.2 as u32) < 384
    }

    pub fn from_toml(s: &str) -> Result<Theme, toml::de::Error> {
        toml::from_str(s)
    }

    /// 文字サイズと間隔(モックの 12px 本文・22px の行)。色は `visuals`
    pub fn style(&self) -> egui::Style {
        use crate::style::{F_BODY, F_MONO, F_XS, body, mono};
        use egui::{FontFamily::Proportional, TextStyle};
        let mut s = egui::Style {
            visuals: self.visuals(),
            ..Default::default()
        };
        s.text_styles = [
            (TextStyle::Small, body(F_XS)),
            (TextStyle::Body, body(F_BODY)),
            (TextStyle::Button, body(F_BODY)),
            (TextStyle::Heading, egui::FontId::new(13.0, Proportional)),
            (TextStyle::Monospace, mono(F_MONO)),
        ]
        .into();
        let sp = &mut s.spacing;
        sp.item_spacing = egui::vec2(6.0, 0.0);
        sp.button_padding = egui::vec2(10.0, 0.0);
        sp.interact_size = egui::vec2(22.0, 22.0);
        sp.window_margin = egui::Margin::same(0);
        sp.menu_margin = egui::Margin::same(3);
        sp.indent = 12.0;
        sp.icon_width = 14.0;
        sp.icon_spacing = 6.0;
        sp.combo_height = 300.0;
        s
    }

    /// egui のスタイルに当てる。パネルと文字は panel/ink、タイトルバー等の暗い枠は各パネルが chrome を直接使う
    pub fn visuals(&self) -> egui::Visuals {
        let mut v = if self.is_dark() {
            egui::Visuals::dark()
        } else {
            egui::Visuals::light()
        };
        v.panel_fill = self.panel.color();
        v.window_fill = self.panel.color();
        v.extreme_bg_color = self.bg.color();
        v.faint_bg_color = self.panel2.color();
        v.hyperlink_color = self.accent.color();
        v.selection.bg_fill = self.sel.color().gamma_multiply(0.3);
        v.selection.stroke = Stroke::new(1.0, self.sel.color());
        v.warn_fg_color = self.warn.color();
        v.error_fg_color = self.bad.color();
        v.window_stroke = Stroke::new(1.0, self.line.color());
        let w = &mut v.widgets;
        w.noninteractive.bg_fill = self.panel.color();
        w.noninteractive.bg_stroke = Stroke::new(1.0, self.line.color());
        w.inactive.bg_fill = self.panel2.color();
        w.inactive.weak_bg_fill = self.panel2.color();
        w.inactive.bg_stroke = Stroke::new(1.0, self.line.color());
        w.hovered.bg_fill = self.hover.color();
        w.hovered.weak_bg_fill = self.hover.color();
        w.hovered.bg_stroke = Stroke::new(1.0, self.hover_line.color());
        w.active.bg_fill = self.accent.color();
        w.active.weak_bg_fill = self.accent.color();
        w.active.bg_stroke = Stroke::new(1.0, self.accent.color());
        // 文字色は override ではなく各状態の fg_stroke で決める(RichText の色指定を潰さない)
        w.noninteractive.fg_stroke = Stroke::new(1.0, self.ink.color());
        w.inactive.fg_stroke = Stroke::new(1.0, self.ink.color());
        w.hovered.fg_stroke = Stroke::new(1.0, self.ink.color());
        w.active.fg_stroke = Stroke::new(1.0, self.accent_ink.color());
        // 角はモックと同じほぼ四角(ボタン・入力欄 3px、ウィンドウ 6px)
        for x in [
            &mut w.noninteractive,
            &mut w.inactive,
            &mut w.hovered,
            &mut w.active,
            &mut w.open,
        ] {
            x.corner_radius = egui::CornerRadius::same(self.radius_md() as u8);
            x.expansion = 0.0;
        }
        v.window_corner_radius = egui::CornerRadius::same(self.radius_lg() as u8);
        v.menu_corner_radius = egui::CornerRadius::same(self.radius_md() as u8);
        v.popup_shadow = egui::Shadow::NONE;
        v.window_shadow = egui::Shadow {
            offset: [0, 8],
            blur: 24,
            spread: 0,
            color: Color32::from_black_alpha(70),
        };
        v.text_edit_bg_color = Some(self.panel.color());
        v
    }
}

/// 使えるテーマ: 内蔵の dark・light と、設定ディレクトリの `themes/*.toml`
pub struct Themes {
    list: BTreeMap<String, Theme>,
}

impl Themes {
    pub fn load(dir: &Path) -> Themes {
        let mut list = BTreeMap::new();
        for t in [Theme::dark(), Theme::light()] {
            list.insert(t.name.clone(), t);
        }
        for e in std::fs::read_dir(dir.join("themes")).into_iter().flatten().flatten() {
            let p = e.path();
            if p.extension().is_none_or(|x| x != "toml") {
                continue;
            }
            match std::fs::read_to_string(&p) {
                Ok(s) => match Theme::from_toml(&s) {
                    Ok(mut t) => {
                        // name を書かなければファイル名
                        if t.name == "dark" && p.file_stem().is_some_and(|s| s != "dark") {
                            t.name = p.file_stem().expect("ある").to_string_lossy().into_owned();
                        }
                        list.insert(t.name.clone(), t);
                    }
                    Err(e) => eprintln!("{}: {e}", p.display()),
                },
                Err(e) => eprintln!("{}: {e}", p.display()),
            }
        }
        Themes { list }
    }

    /// 未知の名前は dark
    pub fn get(&self, name: &str) -> &Theme {
        self.list.get(name).unwrap_or(&self.list["dark"])
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.list.keys().map(String::as_str)
    }

    /// 名前の次のテーマ(キー操作での切り替え用)
    pub fn next(&self, name: &str) -> &str {
        let mut it = self.list.keys().skip_while(|k| *k != name);
        it.next();
        it.next()
            .or_else(|| self.list.keys().next())
            .map_or("dark", String::as_str)
    }
}

/// 日本語フォントを本文の先頭に置く(ラテン文字も同じフォントから出し、ベースラインを揃える)。太字は W6、数字・ID は等幅
pub fn install_fonts(ctx: &egui::Context) {
    let env = std::env::var(daidalos_render::FONT_ENV).ok();
    let found = env
        .iter()
        .map(String::as_str)
        .chain(daidalos_render::FONTS)
        .find(|p| std::fs::metadata(p).is_ok());
    let Some(path) = found else {
        eprintln!("日本語フォントが見つかりません(DAIDALOS_FONT で指定できます)");
        return;
    };
    let load = |p: &str| {
        std::fs::read(p)
            .ok()
            .map(|b| std::sync::Arc::new(egui::FontData::from_owned(b)))
    };
    let mut fonts = egui::FontDefinitions::default();
    let Some(regular) = load(path) else { return };
    fonts.font_data.insert("japanese".into(), regular);
    let bold = path.replace("W3", "W6").replace("Regular", "Bold");
    let bold_name = if load(&bold).is_some() && bold != path {
        "japanese-bold"
    } else {
        "japanese"
    };
    if bold_name == "japanese-bold" {
        fonts.font_data.insert(bold_name.into(), load(&bold).expect("読めた"));
    }
    let mono_path = [
        "/System/Library/Fonts/Menlo.ttc",
        "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
    ]
    .into_iter()
    .find(|p| std::fs::metadata(p).is_ok());
    let mut mono_first = vec![];
    if let Some(d) = mono_path.and_then(load) {
        fonts.font_data.insert("mono".into(), d);
        mono_first.push("mono".to_string());
    }
    let prop = fonts.families.entry(egui::FontFamily::Proportional).or_default();
    prop.insert(0, "japanese".into());
    let m = fonts.families.entry(egui::FontFamily::Monospace).or_default();
    for (i, n) in mono_first.into_iter().enumerate() {
        m.insert(i, n);
    }
    m.push("japanese".into());
    fonts.families.insert(
        egui::FontFamily::Name("bold".into()),
        vec![bold_name.into(), "japanese".into()],
    );
    ctx.set_fonts(fonts);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn light_はモックの_root_と同じ() {
        let t = Theme::light();
        assert_eq!(t.accent.color(), Color32::from_rgb(0x0a, 0x6c, 0xcf));
        assert_eq!(t.bg.color(), Color32::from_rgb(0xdf, 0xe2, 0xe6));
        assert!(!t.is_dark() && Theme::dark().chrome != t.chrome);
    }

    #[test]
    fn dark_と_light_で全トークンが決まり_互いに異なる() {
        let (d, l) = (Theme::dark(), Theme::light());
        let mut names: Vec<_> = d.tokens().iter().map(|t| t.0).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), 32);
        assert!(d.is_dark() && !l.is_dark());
        assert_ne!(d.panel, l.panel);
        assert_ne!(d.accent, l.accent);
        let lum = |r: Rgb| r.0 as u32 + r.1 as u32 + r.2 as u32;
        assert!(lum(d.ink) > lum(d.panel) && lum(d.ok) > lum(d.panel) + 200);
        assert!(lum(l.ink) < lum(l.panel));
    }

    #[test]
    fn toml_は書いたトークンだけ上書きし_残りは_dark() {
        let t = Theme::from_toml("name = \"mine\"\naccent = \"#ff8800\"\n").unwrap();
        assert_eq!(t.accent, Rgb(0xff, 0x88, 0x00));
        assert_eq!(t.panel, Theme::dark().panel);
        assert!(Theme::from_toml("accent = \"red\"").is_err());
        assert!(Theme::from_toml("unknown_token = \"#000000\"").is_err());
    }

    #[test]
    fn 直列化して戻せる() {
        let l = Theme::light();
        let json = serde_json::to_string(&l).unwrap();
        assert_eq!(serde_json::from_str::<Theme>(&json).unwrap(), l);
    }

    #[test]
    fn egui_の色への変換() {
        let (d, l) = (Theme::dark().visuals(), Theme::light().visuals());
        assert!(d.dark_mode && !l.dark_mode);
        assert_eq!(d.panel_fill, Theme::dark().panel.color());
        assert_eq!(l.widgets.active.bg_fill, Theme::light().accent.color());
        assert_eq!(Rgb::parse("#0a6ccf"), Some(Rgb(10, 108, 207)));
        assert_eq!(Rgb::parse("0a6ccf"), None);
    }

    #[test]
    fn 未知のテーマ名は_dark_と巡回() {
        let ts = Themes::load(Path::new("/nonexistent"));
        assert_eq!(ts.get("???").name, "dark");
        assert_eq!(ts.next("dark"), "light");
        assert_eq!(ts.next("light"), "dark");
    }
}
