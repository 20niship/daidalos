//! 課題(Issue)と BCF 2.1 ファイル(zip)の入出力。ビューポイントは Daidalos のカメラを BCF の視点・向きへ変換して持つ。

use std::io::{Read, Write};

use daidalos_core::bevy_ecs::component::Component;
use daidalos_core::{Document, bevy_ecs};
use serde::{Deserialize, Serialize};

pub const STATUSES: [&str; 4] = ["Open", "In Progress", "Resolved", "Closed"];

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Viewpoint {
    pub target: [f64; 3],
    pub yaw: f64,
    pub pitch: f64,
    pub distance: f64,
    pub ortho: bool,
}

impl Viewpoint {
    /// 視点の位置と向き(単位ベクトル)
    pub fn eye_dir(&self) -> ([f64; 3], [f64; 3]) {
        let d = [
            self.pitch.cos() * self.yaw.cos(),
            self.pitch.cos() * self.yaw.sin(),
            self.pitch.sin(),
        ];
        let e = std::array::from_fn(|k| self.target[k] + self.distance * d[k]);
        (e, d.map(|v| -v))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Comment {
    pub author: String,
    pub date: String,
    pub text: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Issue {
    pub guid: String,
    pub title: String,
    pub status: String,
    pub priority: String,
    pub assignee: String,
    pub description: String,
    pub created: String,
    pub comments: Vec<Comment>,
    pub viewpoint: Option<Viewpoint>,
    /// 計測の結果などの注記(説明に含めて出す)
    pub note: String,
}

/// プロジェクト(.dai)に保存する課題の一覧(JSON。文書に 1 つ)
#[derive(Component, Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct IssueBook(pub String);

/// 文書の課題(なければ空)
pub fn stored_issues(doc: &Document) -> Vec<Issue> {
    doc.query::<&IssueBook>()
        .iter()
        .next()
        .and_then(|b| serde_json::from_str(&b.0).ok())
        .unwrap_or_default()
}

/// 疑似 GUID(連番とナノ秒から。重複しなければよい)
pub fn new_guid(seed: u64) -> String {
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let h = (t as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ seed.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    let g = (t >> 32) as u64 ^ seed.rotate_left(17);
    let s = format!("{h:016x}{g:016x}");
    format!(
        "{}-{}-{}-{}-{}",
        &s[0..8],
        &s[8..12],
        &s[12..16],
        &s[16..20],
        &s[20..32]
    )
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn markup(i: &Issue) -> String {
    let mut x = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<Markup>\n<Topic Guid=\"{g}\" TopicType=\"Issue\" TopicStatus=\"{st}\">\n<Title>{t}</Title>\n<Priority>{p}</Priority>\n<CreationDate>{d}</CreationDate>\n<AssignedTo>{a}</AssignedTo>\n<Description>{ds}</Description>\n</Topic>\n",
        g = i.guid,
        st = esc(&i.status),
        t = esc(&i.title),
        p = esc(&i.priority),
        d = esc(&i.created),
        a = esc(&i.assignee),
        ds = esc(&if i.note.is_empty() {
            i.description.clone()
        } else {
            format!("{}\n[{}]", i.description, i.note)
        }),
    );
    for (k, c) in i.comments.iter().enumerate() {
        x += &format!(
            "<Comment Guid=\"{}\"><Date>{}</Date><Author>{}</Author><Comment>{}</Comment>{}</Comment>\n",
            new_guid(k as u64 + 1),
            esc(&c.date),
            esc(&c.author),
            esc(&c.text),
            if i.viewpoint.is_some() {
                "<Viewpoint Guid=\"vp\"/>"
            } else {
                ""
            }
        );
    }
    if i.viewpoint.is_some() {
        x += "<Viewpoints Guid=\"vp\"><Viewpoint>viewpoint.bcfv</Viewpoint></Viewpoints>\n";
    }
    x + "</Markup>\n"
}

fn viewpoint_xml(v: &Viewpoint) -> String {
    let (e, d) = v.eye_dir();
    let up = [
        -v.pitch.sin() * v.yaw.cos(),
        -v.pitch.sin() * v.yaw.sin(),
        v.pitch.cos(),
    ];
    let p = |t: &str, a: [f64; 3]| format!("<{t}><X>{}</X><Y>{}</Y><Z>{}</Z></{t}>", a[0], a[1], a[2]);
    let cam = if v.ortho {
        "OrthogonalCamera"
    } else {
        "PerspectiveCamera"
    };
    let zoom = if v.ortho {
        format!("<ViewToWorldScale>{}</ViewToWorldScale>", v.distance)
    } else {
        "<FieldOfView>45</FieldOfView>".into()
    };
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<VisualizationInfo Guid=\"vp\">\n<{cam}>{}{}{}{zoom}</{cam}>\n<DaidalosTarget><X>{}</X><Y>{}</Y><Z>{}</Z><Distance>{}</Distance><Yaw>{}</Yaw><Pitch>{}</Pitch></DaidalosTarget>\n</VisualizationInfo>\n",
        p("CameraViewPoint", e),
        p("CameraDirection", d),
        p("CameraUpVector", up),
        v.target[0],
        v.target[1],
        v.target[2],
        v.distance,
        v.yaw,
        v.pitch,
    )
}

pub fn write_bcf(path: &str, issues: &[Issue]) -> Result<(), String> {
    let f = std::fs::File::create(path).map_err(|e| format!("{path}: {e}"))?;
    let mut z = zip::ZipWriter::new(f);
    let o = zip::write::SimpleFileOptions::default();
    let mut put = |name: String, body: String| -> Result<(), String> {
        z.start_file(name, o).map_err(|e| e.to_string())?;
        z.write_all(body.as_bytes()).map_err(|e| e.to_string())
    };
    put(
        "bcf.version".into(),
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<Version VersionId=\"2.1\"><DetailedVersion>2.1</DetailedVersion></Version>\n".into(),
    )?;
    for i in issues {
        put(format!("{}/markup.bcf", i.guid), markup(i))?;
        if let Some(v) = &i.viewpoint {
            put(format!("{}/viewpoint.bcfv", i.guid), viewpoint_xml(v))?;
        }
    }
    z.finish().map_err(|e| e.to_string())?;
    Ok(())
}

fn child<'a>(n: roxmltree::Node<'a, 'a>, name: &str) -> Option<roxmltree::Node<'a, 'a>> {
    n.children().find(|c| c.has_tag_name(name))
}

fn txt(n: roxmltree::Node, name: &str) -> String {
    child(n, name).and_then(|c| c.text()).unwrap_or("").to_string()
}

fn num(n: roxmltree::Node, name: &str) -> f64 {
    txt(n, name).trim().parse().unwrap_or(0.0)
}

fn vec3(n: roxmltree::Node, name: &str) -> [f64; 3] {
    child(n, name).map_or([0.0; 3], |c| [num(c, "X"), num(c, "Y"), num(c, "Z")])
}

fn parse_viewpoint(x: &str) -> Option<Viewpoint> {
    let doc = roxmltree::Document::parse(x).ok()?;
    let r = doc.root_element();
    if let Some(t) = child(r, "DaidalosTarget") {
        let ortho = child(r, "OrthogonalCamera").is_some();
        return Some(Viewpoint {
            target: [num(t, "X"), num(t, "Y"), num(t, "Z")],
            yaw: num(t, "Yaw"),
            pitch: num(t, "Pitch"),
            distance: num(t, "Distance"),
            ortho,
        });
    }
    // 他のツールの BCF: 視点と向きから注視点を 10 m 先に置く
    let cam = child(r, "PerspectiveCamera").or_else(|| child(r, "OrthogonalCamera"))?;
    let (e, d) = (vec3(cam, "CameraViewPoint"), vec3(cam, "CameraDirection"));
    let l = d.iter().map(|v| v * v).sum::<f64>().sqrt().max(1e-9);
    let d = d.map(|v| v / l);
    Some(Viewpoint {
        target: std::array::from_fn(|k| e[k] + 10.0 * d[k]),
        yaw: (-d[1]).atan2(-d[0]),
        pitch: -d[2].asin(),
        distance: 10.0,
        ortho: child(r, "OrthogonalCamera").is_some(),
    })
}

pub fn read_bcf(path: &str) -> Result<Vec<Issue>, String> {
    let f = std::fs::File::open(path).map_err(|e| format!("{path}: {e}"))?;
    let mut z = zip::ZipArchive::new(f).map_err(|e| format!("BCF(zip)として開けません: {e}"))?;
    let names: Vec<String> = z.file_names().filter_map(|n| n.ok().map(|c| c.into_owned())).collect();
    let mut read = |n: &str| -> Option<String> {
        let mut s = String::new();
        z.by_name(n).ok()?.read_to_string(&mut s).ok()?;
        Some(s)
    };
    let mut out = Vec::new();
    for n in names.iter().filter(|n| n.ends_with("markup.bcf")) {
        let Some(x) = read(n) else { continue };
        let doc = roxmltree::Document::parse(&x).map_err(|e| format!("{n}: {e}"))?;
        let Some(t) = child(doc.root_element(), "Topic") else {
            continue;
        };
        let mut i = Issue {
            guid: t.attribute("Guid").unwrap_or("").into(),
            status: t.attribute("TopicStatus").unwrap_or("Open").into(),
            title: txt(t, "Title"),
            priority: txt(t, "Priority"),
            assignee: txt(t, "AssignedTo"),
            description: txt(t, "Description"),
            created: txt(t, "CreationDate"),
            ..Default::default()
        };
        for c in doc.root_element().children().filter(|c| c.has_tag_name("Comment")) {
            i.comments.push(Comment {
                author: txt(c, "Author"),
                date: txt(c, "Date"),
                text: txt(c, "Comment"),
            });
        }
        let dir = n.strip_suffix("markup.bcf").unwrap_or("");
        let vp = doc
            .root_element()
            .descendants()
            .find(|d| d.has_tag_name("Viewpoint") && d.text().is_some_and(|t| t.ends_with(".bcfv")))
            .and_then(|d| d.text().map(String::from))
            .unwrap_or_else(|| "viewpoint.bcfv".into());
        i.viewpoint = read(&format!("{dir}{vp}")).and_then(|x| parse_viewpoint(&x));
        out.push(i);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bcfを書いて読み戻せる() {
        let v = Viewpoint {
            target: [1.0, 2.0, 3.0],
            yaw: 0.7,
            pitch: 0.4,
            distance: 12.5,
            ortho: false,
        };
        let i = Issue {
            guid: new_guid(1),
            title: "柱 <A> & 干渉".into(),
            status: "In Progress".into(),
            priority: "High".into(),
            assignee: "山田".into(),
            description: "説明".into(),
            created: "2026-12-10".into(),
            comments: vec![Comment {
                author: "a".into(),
                date: "d".into(),
                text: "確認する".into(),
            }],
            viewpoint: Some(v),
            note: String::new(),
        };
        let p = std::env::temp_dir().join("dd_test.bcf");
        write_bcf(p.to_str().unwrap(), std::slice::from_ref(&i)).unwrap();
        assert_eq!(read_bcf(p.to_str().unwrap()).unwrap(), vec![i]);
    }
}
