//! 2D 図面と重ね表示を三角形にする。文字はシステムの日本語フォントをアトラスに焼いて貼る。

use std::collections::HashMap;

use ab_glyph::{Font, FontVec, PxScale, ScaleFont};
use daidalos_core::ElementId;
use daidalos_view::{Anchor, Drawing, Shape, Text3, TextTf};

#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct UiVertex {
    pub pos: [f32; 2],
    /// x < 0 なら単色
    pub uv: [f32; 2],
    /// 線形の RGBA
    pub color: [f32; 4],
}

/// 図面座標 → ピクセル
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Xform2 {
    /// 図面の原点のピクセル位置
    pub origin: [f64; 2],
    /// 1 単位のピクセル数
    pub scale: f64,
    /// 図面の y が上向き(平面図)なら真。重ね表示はピクセル座標そのままで偽
    pub flip_y: bool,
}

impl Xform2 {
    pub const PIXELS: Xform2 = Xform2 {
        origin: [0.0; 2],
        scale: 1.0,
        flip_y: false,
    };

    pub fn px(&self, p: [f64; 2]) -> [f32; 2] {
        let y = if self.flip_y { -p[1] } else { p[1] };
        [
            (self.origin[0] + p[0] * self.scale) as f32,
            (self.origin[1] + y * self.scale) as f32,
        ]
    }

    /// ピクセル → 図面座標
    pub fn inverse(&self, q: [f64; 2]) -> [f64; 2] {
        let y = (q[1] - self.origin[1]) / self.scale;
        [(q[0] - self.origin[0]) / self.scale, if self.flip_y { -y } else { y }]
    }
}

/// 2D 図面の配色(sRGB の RGBA)。`daidalos-view` が描いた元の色を役割ごとに置き換える。既定は白い紙(light)
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DrawingPalette {
    pub paper: [f32; 4],
    /// 線・文字・通り芯記号・寸法
    pub ink: [f32; 4],
    /// 切断面(ポシェ)の塗り
    pub poche: [f32; 4],
    pub grid: [f32; 4],
    pub equip_fill: [f32; 4],
    pub equip_hatch: [f32; 4],
    pub equip_line: [f32; 4],
    pub selected: [f32; 4],
    /// 文字の最小の高さ(物理ピクセル)。画面表示だけの下限で、紙への出力(SVG)は縮尺どおり
    pub min_text_px: f32,
}

impl Default for DrawingPalette {
    fn default() -> Self {
        use daidalos_view::plan as p;
        let c = daidalos_view::rgb;
        DrawingPalette {
            paper: [1.0; 4],
            ink: c(p::INK),
            poche: c(p::INK),
            grid: c(p::GRID),
            equip_fill: c(p::EQUIP_FILL),
            equip_hatch: c(p::EQUIP_HATCH),
            equip_line: c(p::EQUIP_LINE),
            selected: c(daidalos_view::SELECTED),
            min_text_px: MIN_TEXT_PX,
        }
    }
}

impl DrawingPalette {
    /// 元の(light の)色を、この配色の色にする。カテゴリ色など対応のない色はそのまま
    fn map(&self, c: [f32; 4], fill: bool) -> [f32; 4] {
        let d = DrawingPalette::default();
        if c == d.ink {
            return if fill { self.poche } else { self.ink };
        }
        [
            (d.grid, self.grid),
            (d.equip_fill, self.equip_fill),
            (d.equip_hatch, self.equip_hatch),
            (d.equip_line, self.equip_line),
        ]
        .iter()
        .find(|(from, _)| *from == c)
        .map_or(c, |(_, to)| *to)
    }
}

/// 画面表示の文字の最小の高さ(ピクセル)。縮尺 1 : 200 でも読めるように、図面の寸法より小さくならない
pub const MIN_TEXT_PX: f32 = 10.0;

pub fn linear(c: [f32; 4]) -> [f32; 4] {
    let f = |v: f32| {
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    [f(c[0]), f(c[1]), f(c[2]), c[3]]
}

pub const ATLAS: u32 = 2048;

struct Glyph {
    uv: [f32; 4],
    /// ビットマップの左上(基線の原点から)と大きさ
    offset: [f32; 2],
    size: [f32; 2],
    advance: f32,
}

pub struct Text {
    font: Option<FontVec>,
    pub atlas: Vec<u8>,
    pub dirty: bool,
    glyphs: HashMap<(char, u16), Glyph>,
    /// 棚詰めの位置 (x, y, 棚の高さ)
    shelf: (u32, u32, u32),
}

/// フォントのパスを差し替える環境変数
pub const FONT_ENV: &str = "DAIDALOS_FONT";

/// 日本語を含むフォントの候補。`DAIDALOS_FONT` で差し替えられる
pub const FONTS: [&str; 7] = [
    "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/opentype/ipafont-gothic/ipag.ttf",
    "/usr/share/fonts/truetype/droid/DroidSansFallbackFull.ttf",
    "/System/Library/Fonts/ヒラギノ角ゴシック W3.ttc",
    "C:\\Windows\\Fonts\\meiryo.ttc",
    "C:\\Windows\\Fonts\\msgothic.ttc",
];

impl Default for Text {
    fn default() -> Self {
        Self::new()
    }
}

impl Text {
    // ponytail: フォントはシステムのものを探す。見つからなければ文字を描かない。配布(M15)で同梱を決める
    pub fn new() -> Text {
        let env = std::env::var(FONT_ENV).ok();
        let font = env
            .iter()
            .map(String::as_str)
            .chain(FONTS)
            .find_map(|p| FontVec::try_from_vec_and_index(std::fs::read(p).ok()?, 0).ok());
        Text {
            font,
            atlas: vec![0; (ATLAS * ATLAS) as usize],
            dirty: true,
            glyphs: HashMap::new(),
            shelf: (1, 1, 0),
        }
    }

    pub fn has_font(&self) -> bool {
        self.font.is_some()
    }

    fn glyph(&mut self, ch: char, px: u16) -> Option<&Glyph> {
        let font = self.font.as_ref()?;
        if !self.glyphs.contains_key(&(ch, px)) {
            let scale = PxScale::from(px as f32);
            let id = font.glyph_id(ch);
            let advance = font.as_scaled(scale).h_advance(id);
            let og = font.outline_glyph(id.with_scale(scale));
            let (w, h, offset) = og.as_ref().map_or((0, 0, [0.0; 2]), |o| {
                let b = o.px_bounds();
                (b.width() as u32, b.height() as u32, [b.min.x, b.min.y])
            });
            if self.shelf.0 + w + 1 >= ATLAS {
                self.shelf = (1, self.shelf.1 + self.shelf.2 + 1, 0);
            }
            if self.shelf.1 + h + 1 >= ATLAS {
                // ponytail: アトラスが一杯なら全部捨てて焼き直す。縮尺を大きく動かす使い方で足りなければ複数枚にする
                self.glyphs.clear();
                self.atlas.fill(0);
                self.shelf = (1, 1, 0);
            }
            let (x0, y0) = (self.shelf.0, self.shelf.1);
            if let Some(o) = og {
                o.draw(|x, y, c| {
                    let i = ((y0 + y) * ATLAS + x0 + x) as usize;
                    if let Some(p) = self.atlas.get_mut(i) {
                        *p = (c * 255.0) as u8;
                    }
                });
            }
            self.shelf = (x0 + w + 1, y0, self.shelf.2.max(h));
            self.dirty = true;
            let a = ATLAS as f32;
            self.glyphs.insert(
                (ch, px),
                Glyph {
                    uv: [x0 as f32 / a, y0 as f32 / a, (x0 + w) as f32 / a, (y0 + h) as f32 / a],
                    offset,
                    size: [w as f32, h as f32],
                    advance,
                },
            );
        }
        self.glyphs.get(&(ch, px))
    }

    /// 文字列の幅(ピクセル)
    pub fn width(&mut self, s: &str, px: f32) -> f32 {
        let p = px.round().clamp(1.0, 160.0) as u16;
        s.chars().filter_map(|c| self.glyph(c, p).map(|g| g.advance)).sum()
    }

    /// `at` は anchor の位置(上下は中央)
    pub fn layout(&mut self, s: &str, px: f32, at: [f32; 2], anchor: Anchor, color: [f32; 4], out: &mut Vec<UiVertex>) {
        let Some(font) = &self.font else { return };
        let p = px.round().clamp(1.0, 160.0) as u16;
        let sf = font.as_scaled(PxScale::from(p as f32));
        let base = at[1] + (sf.ascent() + sf.descent()) / 2.0;
        let mut x = match anchor {
            Anchor::Left => at[0],
            Anchor::Center => at[0] - self.width(s, px) / 2.0,
        };
        for ch in s.chars() {
            let Some(g) = self.glyph(ch, p) else { continue };
            let (x0, y0) = (x + g.offset[0], base + g.offset[1]);
            if g.size[0] > 0.0 {
                quad(out, [x0, y0], [x0 + g.size[0], y0 + g.size[1]], g.uv, color);
            }
            x += g.advance;
        }
    }
}

fn quad(out: &mut Vec<UiVertex>, a: [f32; 2], b: [f32; 2], uv: [f32; 4], color: [f32; 4]) {
    let v = |x: f32, y: f32, u: f32, w: f32| UiVertex {
        pos: [x, y],
        uv: [u, w],
        color,
    };
    let (p0, p1, p2, p3) = (
        v(a[0], a[1], uv[0], uv[1]),
        v(b[0], a[1], uv[2], uv[1]),
        v(b[0], b[1], uv[2], uv[3]),
        v(a[0], b[1], uv[0], uv[3]),
    );
    out.extend([p0, p1, p2, p0, p2, p3]);
}

pub fn rect(out: &mut Vec<UiVertex>, a: [f32; 2], b: [f32; 2], color: [f32; 4]) {
    quad(out, a, b, [-1.0; 4], linear(color));
}

fn tri(out: &mut Vec<UiVertex>, t: [[f32; 2]; 3], color: [f32; 4]) {
    out.extend(t.map(|pos| UiVertex {
        pos,
        uv: [-1.0; 2],
        color,
    }));
}

/// 太さ `w` ピクセルの線分
fn seg(out: &mut Vec<UiVertex>, a: [f32; 2], b: [f32; 2], w: f32, color: [f32; 4]) {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let l = (dx * dx + dy * dy).sqrt();
    if l < 1e-6 {
        return;
    }
    let n = [-dy / l * w / 2.0, dx / l * w / 2.0];
    let c = [
        [a[0] + n[0], a[1] + n[1]],
        [b[0] + n[0], b[1] + n[1]],
        [b[0] - n[0], b[1] - n[1]],
        [a[0] - n[0], a[1] - n[1]],
    ];
    tri(out, [c[0], c[1], c[2]], color);
    tri(out, [c[0], c[2], c[3]], color);
}

/// 図面を三角形にする。`selected` の要素は選択色
pub fn tessellate(
    d: &Drawing,
    x: &Xform2,
    selected: &dyn Fn(ElementId) -> bool,
    pal: &DrawingPalette,
    text: &mut Text,
    out: &mut Vec<UiVertex>,
) {
    let sel = linear(pal.selected);
    for it in &d.items {
        let color = if it.id.is_some_and(selected) {
            sel
        } else {
            linear(pal.map(it.color, matches!(it.shape, Shape::Fill { .. })))
        };
        let w = |w: f64| ((w * x.scale) as f32).max(1.0);
        match &it.shape {
            Shape::Line { a, b, width, dashed } => {
                let (pa, pb) = (x.px(*a), x.px(*b));
                if !dashed {
                    seg(out, pa, pb, w(*width), color);
                    continue;
                }
                // 一点鎖線: 長い線 12 px、間 3 px、点 2 px、間 3 px
                let len = ((pb[0] - pa[0]).powi(2) + (pb[1] - pa[1]).powi(2)).sqrt();
                let at = |t: f32| [pa[0] + (pb[0] - pa[0]) * t / len, pa[1] + (pb[1] - pa[1]) * t / len];
                let mut t = 0.0;
                while t < len {
                    seg(out, at(t), at((t + 12.0).min(len)), w(*width), color);
                    if t + 15.0 < len {
                        seg(out, at(t + 15.0), at((t + 17.0).min(len)), w(*width), color);
                    }
                    t += 20.0;
                }
            }
            Shape::Fill { tris, .. } => {
                for t in tris {
                    tri(out, t.map(|p| x.px(p)), color);
                }
            }
            Shape::Circle { c, r, width } => {
                let o = x.px(*c);
                let rp = (*r * x.scale) as f32;
                let n = 40;
                let p = |i: usize| {
                    let a = i as f32 / n as f32 * std::f32::consts::TAU;
                    [o[0] + rp * a.cos(), o[1] + rp * a.sin()]
                };
                for i in 0..n {
                    tri(out, [o, p(i), p(i + 1)], linear(pal.paper));
                }
                for i in 0..n {
                    seg(out, p(i), p(i + 1), w(*width), color);
                }
            }
            Shape::Text {
                at,
                size,
                text: s,
                anchor,
                rot,
                tf,
            } => {
                // 縮小表示でも読めるよう MIN_TEXT_PX までは大きくする(紙への出力は SVG なので縮尺どおり)
                let px = (*size * x.scale) as f32;
                // 元の大きさが下限の 1/3 に満たない文字は、重なって読めないので描かない
                if px >= pal.min_text_px / 3.0 {
                    let n0 = out.len();
                    let o = x.px(*at);
                    text.layout(s, px.max(pal.min_text_px), o, *anchor, color, out);
                    if *rot != 0.0 || *tf != TextTf::default() {
                        // 画面は y が下向きなので、反時計回りの回転は符号を逆にする
                        let (sn, cs) = (-(*rot as f32).sin(), (*rot as f32).cos());
                        for v in &mut out[n0..] {
                            let [dx, dy] = tf_local([v.pos[0] - o[0], v.pos[1] - o[1]], tf);
                            v.pos = [o[0] + dx * cs - dy * sn, o[1] + dx * sn + dy * cs];
                        }
                    }
                }
            }
        }
    }
}

/// 文字の中の点(画面の向き: x 右・y 下)に、幅係数・傾き・鏡像をかける
pub fn tf_local(p: [f32; 2], tf: &TextTf) -> [f32; 2] {
    let (mut x, mut y) = (p[0], p[1]);
    // 傾きは上(y が負)ほど右へ
    x = x * tf.width as f32 - y * (tf.oblique as f32).tan();
    if tf.flip_x {
        x = -x;
    }
    if tf.flip_y {
        y = -y;
    }
    [x, y]
}

/// 3D の平面に置いた文字を、画面の三角形にする。`project` は全体座標 → 画面の点(視点の後ろなら `None`)
pub fn text3d(
    t: &Text3,
    px: f32,
    project: &dyn Fn([f64; 3]) -> Option<[f32; 2]>,
    text: &mut Text,
    out: &mut Vec<UiVertex>,
) {
    let mut tmp = Vec::new();
    text.layout(&t.text, px, [0.0, 0.0], t.anchor, linear(t.color), &mut tmp);
    // 文字の 1 px が何 m か
    let k = t.size / px as f64;
    let mut proj = Vec::with_capacity(tmp.len());
    for v in &tmp {
        let [x, y] = tf_local(v.pos, &t.tf);
        let (a, b) = (x as f64 * k, -y as f64 * k);
        let w = [
            t.at[0] + t.u[0] * a + t.v[0] * b,
            t.at[1] + t.u[1] * a + t.v[1] * b,
            t.at[2] + t.u[2] * a + t.v[2] * b,
        ];
        let Some(p) = project(w) else { return };
        proj.push(UiVertex { pos: p, ..*v });
    }
    out.extend(proj);
}
