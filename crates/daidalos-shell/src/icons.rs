//! 線画アイコン。名前 → SVG パス(24 角)の表を 1 か所に持ち、ここのパーサで egui に描く。モックの `ICONS` を全部写してある。

use std::collections::HashMap;
use std::sync::OnceLock;

use egui::{Color32, Painter, Pos2, Shape, Stroke, vec2};

pub const ICONS: &[(&str, &str)] = &[
    ("align", "M3 20c7 0 4-14 11-14h7M6 17l2 2M12 9l2 2"),
    ("alignl", "M4 3v18M8 6h11v4H8zM8 14h7v4H8z"),
    ("apply", "M4 12l5 5L20 6"),
    ("beam", "M3 6h18M3 18h18M12 6v12M3 6v2M21 6v2M3 18v-2M21 18v-2"),
    ("bolt", "M4 4h16v6H4zM10 10v10h4V10M7 7h.01M17 7h.01"),
    ("bolt2", "M13 2 4 14h7l-1 8 9-12h-7z"),
    ("box", "M4 4h16v16H4z"),
    ("brace", "M4 3v18M20 3v18M4 3l16 18M20 3 4 21M2 3h20M2 21h20"),
    (
        "braces",
        "M8 3C5 3 6 8 5 10s-2 2-2 2 1 0 2 2 0 8 3 8M16 3c3 0 2 5 3 7s2 2 2 2-1 0-2 2 0 8-3 8",
    ),
    (
        "calc",
        "M5 2h14v20H5zM8 5h8v4H8zM8 13h.6M12 13h.6M16 13h.6M8 17h.6M12 17h.6M16 17h.6",
    ),
    (
        "camera",
        "M3 7h4l2-3h6l2 3h4v13H3zM12 10a3.5 3.5 0 1 0 0 7 3.5 3.5 0 0 0 0-7",
    ),
    ("chamfer", "M4 20V10l6-6h10"),
    ("check", "M3 21h18M6 21V11M11 21V5M16 21v-7M20 21v-3"),
    ("chev-down", "M6 9l6 6 6-6"),
    ("chev-left", "M15 6l-6 6 6 6"),
    ("chev-left2", "M12 6l-6 6 6 6M19 6l-6 6 6 6"),
    ("chev-right", "M9 6l6 6-6 6"),
    ("chev-up", "M6 15l6-6 6 6"),
    ("clash", "M3 7h11v11H3zM10 3h11v11H10z"),
    ("clock", "M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18M12 7v5l3 2"),
    ("close", "M6 6l12 12M18 6 6 18"),
    (
        "cloud",
        "M5 8h.6M9 5h.6M13 7h.6M17 5h.6M7 12h.6M11 11h.6M15 12h.6M19 10h.6M4 16h.6M9 17h.6M13 15h.6M17 17h.6M11 20h.6M20 15h.6",
    ),
    ("column", "M8 4h8v16H8zM5 4h14M5 20h14"),
    ("compare", "M3 3h12v12H3zM9 9h12v12H9z"),
    ("corridor", "M5 21 10 3M19 21 14 3M12 5v2M12 10v2M12 15v2"),
    ("crane", "M6 21V3h14M6 7l14-4M16 3v7M14 10h4v3h-4zM3 21h7"),
    ("crop", "M6 2v16h16M2 6h16v16"),
    ("cube", "M12 2l9 5v10l-9 5-9-5V7zM12 12l9-5M12 12v10M12 12 3 7"),
    ("detail", "M4 6h16M4 12h10M4 18h6"),
    ("diffuser", "M4 4h16v16H4zM4 4l16 16M20 4 4 20"),
    ("dim", "M3 12h18M3 8v8M21 8v8M6 9l-3 3 3 3M18 9l3 3-3 3"),
    ("doc", "M6 3h12v18H6zM9 8h6M9 12h6M9 16h4"),
    ("docout", "M6 2h9l5 5v15H6zM15 2v5h5M12 11v7M9 15l3 3 3-3"),
    ("door", "M6 21V3h10v18M3 21h18M13 12h.01"),
    ("duct", "M2 9h14v6H2zM16 9l5-3v12l-5-3"),
    ("duplicate", "M8 8h12v12H8zM4 16V4h12"),
    ("error", "M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18M9 9l6 6M15 9l-6 6"),
    ("exp", "M14 3h7v7M21 3l-9 9M19 14v7H3V5h7"),
    ("extrude", "M3 17l5-3h13l-5 3zM8 14V5h13v9M3 17V8l5-3"),
    (
        "eye",
        "M2 12s3.6-7 10-7 10 7 10 7-3.6 7-10 7S2 12 2 12zM12 9a3 3 0 1 0 0 6 3 3 0 0 0 0-6",
    ),
    ("fea", "M3 20 12 4l9 16zM12 10v4M12 17h.01"),
    ("file", "M6 3h8l4 4v14H6zM14 3v4h4"),
    ("fillet", "M4 20V11a7 7 0 0 1 7-7h9"),
    ("film", "M3 5h18v14H3zM7 5v14M17 5v14M3 9h4M3 15h4M17 9h4M17 15h4"),
    ("filter", "M3 4h18l-7 9v7l-4-2v-5z"),
    (
        "fire",
        "M12 2c1 4 6 6 6 12a6 6 0 0 1-12 0c0-3 1.5-4.5 3-6.5.5 2 1.5 3 2.5 3 .5-3-.5-5.5.5-8.5z",
    ),
    ("fit", "M3 8V3h5M16 3h5v5M21 16v5h-5M8 21H3v-5M8 8h8v8H8z"),
    ("flow", "M3 18c6 0 5-11 11-11h7M18 4l3 3-3 3"),
    ("folder", "M3 6h7l2 2h9v11H3z"),
    ("frame", "M3 20V8h18v12M3 8l9-5 9 5M12 8v12M3 14h18"),
    ("funnel", "M3 4h18l-7 8v6l-4 2v-8z"),
    ("gantt", "M3 4v16M3 6h8M7 11h10M12 16h9"),
    (
        "gear",
        "M12 9a3 3 0 1 0 0 6 3 3 0 0 0 0-6M10 2h4l.6 2.8 2.5 1.4 2.7-.9 2 3.4-2.1 1.9v2.8l2.1 1.9-2 3.4-2.7-.9-2.5 1.4L14 22h-4l-.6-2.8-2.5-1.4-2.7.9-2-3.4L4.3 13.4v-2.8L2.2 8.7l2-3.4 2.7.9 2.5-1.4z",
    ),
    ("grading", "M2 18h6l4-6h4l6-4M2 21h20"),
    ("grid", "M3 3h18v18H3zM9 3v18M15 3v18M3 9h18M3 15h18"),
    (
        "hide",
        "M3 3l18 18M10.5 6.1A9 9 0 0 1 12 6c6 0 10 6 10 6a17 17 0 0 1-3 3.6M6.6 7.6A17 17 0 0 0 2 12s4 6 10 6a9 9 0 0 0 4-1",
    ),
    ("hole", "M12 6a6 3 0 1 0 0 6 6 3 0 0 0 0-6M6 9v7a6 3 0 0 0 12 0V9"),
    ("imp", "M14 10 3 21M3 14v7h7M8 3h13v13"),
    ("info", "M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18M12 11v6M12 7.5h.01"),
    ("job", "M3 5h18v4H3zM3 11h18v4H3zM3 17h12v3H3z"),
    ("layers", "M12 3l9 5-9 5-9-5zM3 13l9 5 9-5"),
    (
        "link",
        "M10 14a4 4 0 0 0 5.7 0l3-3a4 4 0 0 0-5.7-5.7l-1 1M14 10a4 4 0 0 0-5.7 0l-3 3a4 4 0 0 0 5.7 5.7l1-1",
    ),
    (
        "load",
        "M5 2v9M12 2v9M19 2v9M3 9l2 2 2-2M10 9l2 2 2-2M17 9l2 2 2-2M2 16h20M4 16v4M20 16v4",
    ),
    ("lock", "M6 11h12v10H6zM8 11V7a4 4 0 0 1 8 0v4"),
    ("log", "M5 4h14v16H5zM8 8h8M8 12h8M8 16h5"),
    ("machine", "M3 9h18v9H3zM7 9V5h10v4M6 18v3M18 18v3M7 13h4"),
    ("minus", "M5 12h14"),
    ("mirror", "M12 2v20M9 6l-5 6 5 6zM15 6l5 6-5 6z"),
    (
        "move",
        "M12 3v18M3 12h18M9 6l3-3 3 3M9 18l3 3 3-3M6 9l-3 3 3 3M18 9l3 3-3 3",
    ),
    ("nb", "M5 3h14v18H5zM9 3v18M12 8h4M12 12h4"),
    ("new", "M6 3h8l4 4v14H6zM14 3v4h4M12 11v6M9 14h6"),
    ("offsetp", "M3 3h18v18H3zM7 7h10v10H7z"),
    ("open", "M3 6h7l2 2h9v12H3z"),
    ("opening", "M3 4h18v16H3zM8 9h8v6H8z"),
    (
        "opt",
        "M12 2l2.5 6.5L21 11l-6.5 2.5L12 20l-2.5-6.5L3 11l6.5-2.5zM19 17v4M17 19h4",
    ),
    (
        "pan",
        "M12 2v20M2 12h20M9 5l3-3 3 3M9 19l3 3 3-3M5 9l-3 3 3 3M19 9l3 3-3 3",
    ),
    ("paste", "M9 4h6v3H9zM7 5H5v16h14V5h-2M9 12h6M9 16h6"),
    ("pattern", "M4 4h5v5H4zM15 4h5v5h-5zM4 15h5v5H4zM15 15h5v5h-5z"),
    ("pause", "M8 5v14M16 5v14"),
    ("pipe2", "M3 8h12a4 4 0 0 1 4 4v9M3 14h8a2 2 0 0 1 2 2v5"),
    ("plan", "M3 3h18v18H3zM3 10h8v11M15 3v8h6M11 15h4"),
    ("play", "M7 4l13 8-13 8z"),
    ("plus", "M12 5v14M5 12h14"),
    ("print", "M6 9V3h12v6M6 17H3V9h18v8h-3M6 14h12v7H6z"),
    ("profile", "M2 15l5-4 5 3 5-7 5 3M2 20h20"),
    (
        "puzzle",
        "M4 7h4a2 2 0 1 1 4 0h4v4a2 2 0 1 1 0 4v4h-4a2 2 0 1 0-4 0H4v-4a2 2 0 1 0 0-4z",
    ),
    (
        "python",
        "M12 3c-4 0-5 1-5 3v3h6v1H5c-2 0-3 2-3 4s1 4 3 4h2M12 21c4 0 5-1 5-3v-3h-6v-1h8c2 0 3-2 3-4s-1-4-3-4h-2M9 6h.01M15 18h.01",
    ),
    (
        "rec",
        "M12 4a8 8 0 1 0 0 16 8 8 0 0 0 0-16M12 9a3 3 0 1 0 0 6 3 3 0 0 0 0-6",
    ),
    ("redo", "M15 14l5-5-5-5M20 9H9a5 5 0 0 0 0 10h4"),
    ("reload", "M20 12a8 8 0 1 1-2.3-5.7M20 4v5h-5"),
    ("revolve", "M12 3v18M8 6a4 9 0 1 0 0 12M16 6a4 9 0 0 1 0 12"),
    ("roller", "M4 4h13v5H4zM17 6h3v6h-8v3M11 15h2v6h-2z"),
    ("roof", "M2 12 12 4l10 8M5 10v10h14V10"),
    ("room", "M3 3h18v18H3zM3 13h7v8M13 3v6h8"),
    ("rotate", "M20 12a8 8 0 1 1-3-6.2M20 4v5h-5"),
    ("ruler", "M3 16 16 3l5 5L8 21zM7 12l2 2M10 9l2 2M13 6l2 2"),
    ("save", "M4 3h13l3 3v15H4zM8 3v6h8V3M7 14h10v7H7z"),
    ("search", "M10 3a7 7 0 1 0 0 14 7 7 0 0 0 0-14M21 21l-6-6"),
    ("secmark", "M2 12h6M16 12h6M12 6a6 6 0 1 1 0 12 6 6 0 0 1 0-12M12 6v12"),
    ("select", "M5 3l13 8-6 1.5L9 19z"),
    (
        "shadowi",
        "M12 3v3M4 12H2M22 12h-2M5 5l2 2M19 5l-2 2M8 14a4 4 0 1 1 8 0M3 18h18M6 21h12",
    ),
    ("shell", "M3 6h18v14H3zM6 9h12v8H6z"),
    ("sketch", "M4 20l4-1 11-11-3-3L5 16zM14 6l3 3"),
    ("slab", "M2 14l6-5h14l-6 5zM2 14v3h14v-3M16 17l6-5v-3"),
    ("sort", "M7 4v16M3 16l4 4 4-4M17 20V4M13 8l4-4 4 4"),
    ("sphere", "M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18M3.5 10c4 2.5 13 2.5 17 0"),
    ("stamp", "M6 2h9l5 5v15H6zM15 2v5h5M9 14l2 2 4-4"),
    ("stop", "M6 6h12v12H6z"),
    (
        "sun",
        "M12 8a4 4 0 1 0 0 8 4 4 0 0 0 0-8M12 2v3M12 19v3M2 12h3M19 12h3M5 5l2 2M17 17l2 2M5 19l2-2M17 7l2-2",
    ),
    (
        "sync",
        "M4 12a8 8 0 0 1 14-5l2 2M20 4v5h-5M20 12a8 8 0 0 1-14 5l-2-2M4 20v-5h5",
    ),
    ("table", "M3 4h18v16H3zM3 9h18M3 14h18M9 4v16"),
    (
        "target",
        "M12 4a8 8 0 1 0 0 16 8 8 0 0 0 0-16M12 1v6M12 17v6M1 12h6M17 12h6",
    ),
    ("term", "M3 4h18v16H3zM7 9l3 3-3 3M12 15h5"),
    ("terminal", "M3 5h18v14H3zM7 10l4 2.5L7 15M13 15h4"),
    ("terrain", "M2 19l6-8 4 5 3-4 7 7zM2 19h20"),
    ("text", "M5 5h14M12 5v15M9 20h6"),
    ("trash", "M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13M10 11v6M14 11v6"),
    ("undo", "M9 14 4 9l5-5M4 9h11a5 5 0 0 1 0 10h-4"),
    ("wall", "M2 9h20v6H2zM6 9l-4 4M11 9l-6 6M16 9l-6 6M21 9l-6 6"),
    ("warn", "M12 3 2 20h20zM12 10v5M12 18h.01"),
    (
        "wheel",
        "M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18M12 8a4 4 0 1 0 0 8 4 4 0 0 0 0-8M12 3v5M12 16v5M3 12h5M16 12h5",
    ),
    ("wind", "M3 8h11a3 3 0 1 0-3-3M3 12h15a3 3 0 1 1-3 3M3 16h7"),
    ("yen", "M6 3l6 8 6-8M12 11v10M7 13h10M7 17h10"),
    ("zig", "M3 5h18v4H3v4h18v4H3v4h18"),
    ("zone", "M3 3h18v18H3zM8 8h8v8H8zM3 3l5 5M21 3l-5 5M3 21l5-5M21 21l-5-5"),
    ("zoom", "M10 3a7 7 0 1 0 0 14 7 7 0 0 0 0-14M21 21l-6-6M7 10h6M10 7v6"),
];

pub const ALIASES: &[(&str, &str)] = &[
    ("add", "plus"),
    ("delete", "trash"),
    ("copy", "duplicate"),
    ("settings", "gear"),
    ("measure", "ruler"),
    ("dimension", "dim"),
    ("refresh", "reload"),
    ("plugin", "puzzle"),
    ("addin", "puzzle"),
    ("layer", "layers"),
    ("visible", "eye"),
    ("hidden", "hide"),
    ("home", "target"),
    ("document", "doc"),
    ("zoom-in", "plus"),
    ("zoom-out", "minus"),
    ("expand", "chev-down"),
    ("collapse", "chev-up"),
    ("open-file", "open"),
    ("pan-tool", "pan"),
];

/// コマンド ID → アイコン名。ID の最後の語が表にあればそれを使い、なければこの対応を引く
const COMMAND_ICONS: &[(&str, &str)] = &[
    ("acme.beam-opt", "opt"),
    ("acme.beam-opt.run", "opt"),
    ("arch.finish", "pattern"),
    ("arch.schedule", "table"),
    ("arch.sectionview", "secmark"),
    ("cam.contour", "profile"),
    ("cam.drill", "hole"),
    ("cam.face", "slab"),
    ("cam.pocket", "offsetp"),
    ("cam.post", "docout"),
    ("cam.setup", "gear"),
    ("cam.sheet", "docout"),
    ("cam.sim", "play"),
    ("cfd.bc", "funnel"),
    ("cfd.contour", "flow"),
    ("cfd.domain", "cube"),
    ("cfd.heat", "sun"),
    ("cfd.mesh", "grid"),
    ("cfd.probe", "target"),
    ("cfd.run", "play"),
    ("cfd.stream", "wind"),
    ("civil.cross", "secmark"),
    ("civil.tin", "terrain"),
    ("civil.volume", "cube"),
    ("con.4d", "clock"),
    ("con.qty", "calc"),
    ("core.edit", "select"),
    ("core.io", "exp"),
    ("core.isolate", "eye"),
    ("core.measure", "ruler"),
    ("core.python", "term"),
    ("core.section", "crop"),
    ("core.select.none", "select"),
    ("core.select.same", "select"),
    ("el.cable", "bolt"),
    ("el.coord", "compare"),
    ("el.light", "sun"),
    ("el.panel", "frame"),
    ("el.short", "bolt2"),
    ("el.sld", "plan"),
    ("env.energy", "bolt2"),
    ("env.isochrone", "shadowi"),
    ("env.report", "docout"),
    ("env.shadow", "shadowi"),
    ("env.sky", "sun"),
    ("env.solar", "sun"),
    ("ext.openfoam", "wind"),
    ("fac.clear", "clash"),
    ("fac.des", "machine"),
    ("fac.place", "machine"),
    ("io.dwg", "imp"),
    ("io.ifc", "exp"),
    ("io.landxml", "imp"),
    ("jp.board", "docout"),
    ("jp.light", "sun"),
    ("jp.nouhin", "docout"),
    ("jp.regs", "fire"),
    ("mech.constraint", "align"),
    ("mech.drawing", "plan"),
    ("mech.step", "exp"),
    ("mep.pipe", "pipe2"),
    ("mep.pressure", "flow"),
    ("mep.route", "pipe2"),
    ("mep.size", "calc"),
    ("mep.system", "duct"),
    ("mep.terminal", "diffuser"),
    ("ofoam.run", "play"),
    ("pc.filter", "funnel"),
    ("pc.gs", "cloud"),
    ("pc.import", "imp"),
    ("pc.register", "align"),
    ("pc.section", "crop"),
    ("py.console", "term"),
    ("py.jupyter", "nb"),
    ("py.record", "rec"),
    ("py.stubs", "docout"),
    ("qto.excel", "table"),
    ("qto.price", "yen"),
    ("qto.take", "calc"),
    ("rd.env", "sun"),
    ("rd.material", "sphere"),
    ("rd.movie", "film"),
    ("rd.start", "camera"),
    ("rd.usd", "cube"),
    ("struct.loads", "load"),
    ("struct.section", "profile"),
    ("struct.steel", "frame"),
];

/// ワークスペース ID → アイコン名(インスペクタの見出しなど)
pub fn for_workspace(id: &str) -> &'static str {
    match id {
        "arch" => "wall",
        "struct" => "frame",
        "mep" => "duct",
        "elec" => "bolt2",
        "civil" => "terrain",
        "mech" => "gear",
        "cam" => "machine",
        "cfd" => "wind",
        "env" => "sun",
        "render" => "camera",
        "qto" => "calc",
        "pc" => "cloud",
        "construct" => "crane",
        "factory" => "machine",
        "dev" => "term",
        _ => "box",
    }
}

/// 要素の種類(日本語名)→ アイコン名
pub fn for_kind(label: &str) -> &'static str {
    match label {
        "壁" => "wall",
        "柱" => "column",
        "梁" => "beam",
        "ブレース" => "brace",
        "床" | "スラブ" => "slab",
        "屋根" => "roof",
        "ドア" => "door",
        "室" => "room",
        _ => "cube",
    }
}

fn lookup(name: &str) -> Option<&'static str> {
    let name = ALIASES.iter().find(|(a, _)| *a == name).map_or(name, |(_, b)| *b);
    ICONS.iter().find(|(n, _)| *n == name).map(|(_, d)| *d)
}

/// 名前が表にある(別名含む)か
pub fn exists(name: &str) -> bool {
    lookup(name).is_some()
}

/// コマンドのアイコン名。`Command.icon` があればそれ、なければ ID から引く。どれもなければ `box`
pub fn for_command(id: &str, icon: Option<&str>) -> String {
    if let Some(i) = icon.filter(|i| exists(i)) {
        return i.to_string();
    }
    if let Some((_, n)) = COMMAND_ICONS.iter().find(|(c, _)| *c == id) {
        return n.to_string();
    }
    let last = id.rsplit('.').next().unwrap_or(id);
    if exists(last) {
        last.to_string()
    } else {
        "box".to_string()
    }
}

/// 24 角の座標の折れ線。`corner` は角(線端・折れ目)で、丸い線端・結合の円をここに置く
#[derive(Clone, Debug, PartialEq)]
pub struct Poly {
    pub pts: Vec<(f32, f32, bool)>,
    pub closed: bool,
}

struct Rd<'a> {
    b: &'a [u8],
    i: usize,
}

impl Rd<'_> {
    fn skip(&mut self) {
        while self.i < self.b.len() && (self.b[self.i] == b' ' || self.b[self.i] == b',' || self.b[self.i] == b'\n') {
            self.i += 1;
        }
    }

    fn more(&mut self) -> bool {
        self.skip();
        self.i < self.b.len() && !self.b[self.i].is_ascii_alphabetic()
    }

    fn num(&mut self) -> f32 {
        self.skip();
        let s = self.i;
        if self.i < self.b.len() && (self.b[self.i] == b'-' || self.b[self.i] == b'+') {
            self.i += 1;
        }
        let mut dot = false;
        while self.i < self.b.len() {
            let c = self.b[self.i];
            if c.is_ascii_digit() {
                self.i += 1;
            } else if c == b'.' && !dot {
                dot = true;
                self.i += 1;
            } else if (c == b'e' || c == b'E') && self.i > s {
                self.i += 1;
                if self.i < self.b.len() && (self.b[self.i] == b'-' || self.b[self.i] == b'+') {
                    self.i += 1;
                }
            } else {
                break;
            }
        }
        std::str::from_utf8(&self.b[s..self.i])
            .ok()
            .and_then(|t| t.parse().ok())
            .unwrap_or(0.0)
    }

    /// 円弧のフラグ(0 / 1 の 1 文字。区切りなしで続くことがある)
    fn flag(&mut self) -> bool {
        self.skip();
        let f = self.i < self.b.len() && self.b[self.i] == b'1';
        self.i += 1;
        f
    }
}

fn arc(
    out: &mut Vec<(f32, f32, bool)>,
    p0: (f32, f32),
    rx: f32,
    ry: f32,
    rot: f32,
    large: bool,
    sweep: bool,
    p1: (f32, f32),
) {
    let (mut rx, mut ry) = (rx.abs(), ry.abs());
    if rx < 1e-6 || ry < 1e-6 || p0 == p1 {
        out.push((p1.0, p1.1, true));
        return;
    }
    let (sin, cos) = rot.to_radians().sin_cos();
    let (dx, dy) = ((p0.0 - p1.0) / 2.0, (p0.1 - p1.1) / 2.0);
    let (x1, y1) = (cos * dx + sin * dy, -sin * dx + cos * dy);
    let lam = (x1 * x1) / (rx * rx) + (y1 * y1) / (ry * ry);
    if lam > 1.0 {
        let s = lam.sqrt();
        rx *= s;
        ry *= s;
    }
    let num = rx * rx * ry * ry - rx * rx * y1 * y1 - ry * ry * x1 * x1;
    let den = rx * rx * y1 * y1 + ry * ry * x1 * x1;
    let mut k = (num / den).max(0.0).sqrt();
    if large == sweep {
        k = -k;
    }
    let (cxp, cyp) = (k * rx * y1 / ry, -k * ry * x1 / rx);
    let (cx, cy) = (
        cos * cxp - sin * cyp + (p0.0 + p1.0) / 2.0,
        sin * cxp + cos * cyp + (p0.1 + p1.1) / 2.0,
    );
    let ang = |ux: f32, uy: f32, vx: f32, vy: f32| (ux * vy - uy * vx).atan2(ux * vx + uy * vy);
    let t1 = ang(1.0, 0.0, (x1 - cxp) / rx, (y1 - cyp) / ry);
    let mut dt = ang((x1 - cxp) / rx, (y1 - cyp) / ry, (-x1 - cxp) / rx, (-y1 - cyp) / ry);
    if !sweep && dt > 0.0 {
        dt -= std::f32::consts::TAU;
    } else if sweep && dt < 0.0 {
        dt += std::f32::consts::TAU;
    }
    let n = ((dt.abs() / std::f32::consts::FRAC_PI_2) * 6.0).ceil().max(2.0) as usize;
    for i in 1..=n {
        let a = t1 + dt * i as f32 / n as f32;
        let (s, c) = a.sin_cos();
        out.push((
            cos * rx * c - sin * ry * s + cx,
            sin * rx * c + cos * ry * s + cy,
            i == n,
        ));
    }
}

/// SVG のパス(M L H V C S Q T A Z と相対形)を折れ線にする。曲線は細かい折れ線に近似する
pub fn parse_path(d: &str) -> Vec<Poly> {
    let mut r = Rd { b: d.as_bytes(), i: 0 };
    let mut polys: Vec<Poly> = Vec::new();
    let mut cur: Vec<(f32, f32, bool)> = Vec::new();
    let (mut x, mut y) = (0.0f32, 0.0f32);
    let (mut sx, mut sy) = (0.0f32, 0.0f32);
    let mut last_c: Option<(f32, f32)> = None;
    let mut last_q: Option<(f32, f32)> = None;
    let mut cmd = b'M';
    let flush = |polys: &mut Vec<Poly>, cur: &mut Vec<(f32, f32, bool)>, closed: bool| {
        if !cur.is_empty() {
            polys.push(Poly {
                pts: std::mem::take(cur),
                closed,
            });
        }
    };
    loop {
        r.skip();
        if r.i >= r.b.len() {
            break;
        }
        if r.b[r.i].is_ascii_alphabetic() {
            cmd = r.b[r.i];
            r.i += 1;
        } else if cmd == b'M' {
            cmd = b'L';
        } else if cmd == b'm' {
            cmd = b'l';
        }
        let rel = cmd.is_ascii_lowercase();
        let (ox, oy) = if rel { (x, y) } else { (0.0, 0.0) };
        let mut new_c = None;
        let mut new_q = None;
        match cmd.to_ascii_uppercase() {
            b'Z' => {
                flush(&mut polys, &mut cur, true);
                x = sx;
                y = sy;
                cur.push((x, y, true));
                continue;
            }
            b'M' => {
                flush(&mut polys, &mut cur, false);
                x = ox + r.num();
                y = oy + r.num();
                sx = x;
                sy = y;
                cur.push((x, y, true));
            }
            b'L' => {
                x = ox + r.num();
                y = oy + r.num();
                cur.push((x, y, true));
            }
            b'H' => {
                x = if rel { x } else { 0.0 } + r.num();
                cur.push((x, y, true));
            }
            b'V' => {
                y = if rel { y } else { 0.0 } + r.num();
                cur.push((x, y, true));
            }
            b'C' | b'S' => {
                let (x1, y1) = if cmd.to_ascii_uppercase() == b'C' {
                    (ox + r.num(), oy + r.num())
                } else {
                    last_c.map_or((x, y), |(cx, cy)| (2.0 * x - cx, 2.0 * y - cy))
                };
                let (x2, y2) = (ox + r.num(), oy + r.num());
                let (x3, y3) = (ox + r.num(), oy + r.num());
                for i in 1..=12 {
                    let t = i as f32 / 12.0;
                    let m = 1.0 - t;
                    let bx = m * m * m * x + 3.0 * m * m * t * x1 + 3.0 * m * t * t * x2 + t * t * t * x3;
                    let by = m * m * m * y + 3.0 * m * m * t * y1 + 3.0 * m * t * t * y2 + t * t * t * y3;
                    cur.push((bx, by, i == 12));
                }
                new_c = Some((x2, y2));
                x = x3;
                y = y3;
            }
            b'Q' | b'T' => {
                let (x1, y1) = if cmd.to_ascii_uppercase() == b'Q' {
                    (ox + r.num(), oy + r.num())
                } else {
                    last_q.map_or((x, y), |(cx, cy)| (2.0 * x - cx, 2.0 * y - cy))
                };
                let (x2, y2) = (ox + r.num(), oy + r.num());
                for i in 1..=10 {
                    let t = i as f32 / 10.0;
                    let m = 1.0 - t;
                    cur.push((
                        m * m * x + 2.0 * m * t * x1 + t * t * x2,
                        m * m * y + 2.0 * m * t * y1 + t * t * y2,
                        i == 10,
                    ));
                }
                new_q = Some((x1, y1));
                x = x2;
                y = y2;
            }
            b'A' => {
                let (rx, ry, rot) = (r.num(), r.num(), r.num());
                let (large, sweep) = (r.flag(), r.flag());
                let (ex, ey) = (ox + r.num(), oy + r.num());
                arc(&mut cur, (x, y), rx, ry, rot, large, sweep, (ex, ey));
                x = ex;
                y = ey;
            }
            _ => break,
        }
        last_c = new_c;
        last_q = new_q;
        if !r.more() && r.i >= r.b.len() {
            break;
        }
    }
    flush(&mut polys, &mut cur, false);
    polys
}

fn cache() -> &'static HashMap<&'static str, Vec<Poly>> {
    static C: OnceLock<HashMap<&'static str, Vec<Poly>>> = OnceLock::new();
    C.get_or_init(|| ICONS.iter().map(|(n, d)| (*n, parse_path(d))).collect())
}

/// 中心 `c`、1 辺 `size` の枠に描く。線の太さは 24 角で 1.6(大ボタンは `draw_w` で 1.3)。表にない名前は `box`
pub fn draw(p: &Painter, name: &str, c: Pos2, size: f32, col: Color32) {
    draw_w(p, name, c, size, col, 1.6);
}

pub fn draw_w(p: &Painter, name: &str, c: Pos2, size: f32, col: Color32, width: f32) {
    let key = ALIASES.iter().find(|(a, _)| *a == name).map_or(name, |(_, b)| *b);
    let polys = cache().get(key).or_else(|| cache().get("box"));
    let Some(polys) = polys else { return };
    let k = size / 24.0;
    let o = c - vec2(12.0, 12.0) * k;
    let w = (width * k).max(0.75);
    let st = Stroke::new(w, col);
    for poly in polys {
        let pts: Vec<Pos2> = poly.pts.iter().map(|(x, y, _)| o + vec2(*x, *y) * k).collect();
        if pts.len() >= 2 {
            p.add(if poly.closed {
                Shape::closed_line(pts.clone(), st)
            } else {
                Shape::line(pts.clone(), st)
            });
        }
        // 丸い線端・結合(1 点だけの `h.01` は点として残る)
        if w >= 1.0 {
            for (q, (_, _, corner)) in pts.iter().zip(&poly.pts) {
                if *corner {
                    p.circle_filled(*q, w / 2.0, col);
                }
            }
        }
    }
}

/// 三角の開閉マーク(ツリー・ドロップダウン)。`open` なら下向き
pub fn caret(p: &Painter, open: bool, c: Pos2, size: f32, col: Color32) {
    let k = size / 12.0;
    let pts = if open {
        vec![
            c + vec2(-3.5, -2.0) * k,
            c + vec2(3.5, -2.0) * k,
            c + vec2(0.0, 2.5) * k,
        ]
    } else {
        vec![
            c + vec2(-2.0, -3.5) * k,
            c + vec2(2.5, 0.0) * k,
            c + vec2(-2.0, 3.5) * k,
        ]
    };
    p.add(Shape::convex_polygon(pts, col, Stroke::NONE));
}

/// 全アイコン(名前順)。ギャラリー用
pub fn all() -> impl Iterator<Item = &'static str> {
    ICONS.iter().map(|(n, _)| *n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 表の全パスが読めて_どれも描ける() {
        for (n, d) in ICONS {
            let polys = parse_path(d);
            assert!(!polys.is_empty(), "{n} が空");
            for p in &polys {
                assert!(
                    p.pts.iter().all(|(x, y, _)| x.is_finite()
                        && y.is_finite()
                        && (-2.0..=26.0).contains(x)
                        && (-2.0..=26.0).contains(y)),
                    "{n} が枠の外: {d}"
                );
            }
        }
    }

    #[test]
    fn 別名は表にある名前を指す() {
        for (a, b) in ALIASES {
            assert!(ICONS.iter().any(|(n, _)| n == b), "{a} -> {b} が未定義");
        }
    }

    #[test]
    fn 円弧とフラグ詰めの記法() {
        let p = parse_path("M2 12a10 10 0 0 1 20 0");
        let last = p[0].pts.last().unwrap();
        assert!((last.0 - 22.0).abs() < 1e-3 && (last.1 - 12.0).abs() < 1e-3);
        // 上側の弧(sweep=1 は時計回り)なので、途中の y は 12 より小さい
        assert!(p[0].pts.iter().any(|q| q.1 < 3.0));
        let q = parse_path("M3 3a2 2 0 1 1 4 0z");
        assert!(q[0].closed);
    }

    #[test]
    fn モックの使用名とコマンドは全部定義済み() {
        let html = std::fs::read_to_string(daidalos_viewer::repo().join("docs/mock/ui.html")).unwrap();
        let mut used = std::collections::BTreeSet::new();
        for pat in ["data-ic=\"", "ic(\"", "ic('"] {
            for part in html.split(pat).skip(1) {
                let end = part.find(['"', '\'']).unwrap();
                used.insert(part[..end].to_string());
            }
        }
        for (i, part) in html.split("ICONS.").enumerate().skip(1) {
            let _ = i;
            let n: String = part.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
            if !n.is_empty() {
                used.insert(n);
            }
        }
        assert!(used.len() > 20, "{used:?}");
        let missing: Vec<_> = used.iter().filter(|n| !exists(n)).collect();
        assert!(missing.is_empty(), "未定義: {missing:?}");
    }

    #[test]
    fn 全コマンドにアイコンが決まる() {
        let host = crate::test_host();
        for c in host.registry().iter() {
            let n = for_command(&c.id, c.icon.as_deref());
            assert!(exists(&n), "{} -> {n}", c.id);
            if n == "box" {
                eprintln!("box のまま: {}", c.id);
            }
        }
        for (c, n) in COMMAND_ICONS {
            assert!(exists(n), "{c} -> {n}");
        }
    }

    #[test]
    fn 未定義の名前は_box() {
        assert_eq!(for_command("x.nothing-here", None), "box");
        assert!(!exists("nothing-here"));
    }
}
