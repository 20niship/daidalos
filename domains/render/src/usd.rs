//! USD(USDA のテキスト)で書き出す。同じ形状(共有メッシュ)は 1 つの原型にして、要素はそれを参照するインスタンスにする(段 A の形状はインスタンスのまま)。

use std::collections::BTreeMap;
use std::fmt::Write;

use daidalos_core::components::{Kind, Name};
use daidalos_core::{Document, ElementId};
use daidalos_geom::{Geom, Geometry};

use crate::Appearance;

fn ident(s: &str) -> String {
    let t: String = s
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    if t.chars().next().is_none_or(|c| c.is_ascii_digit()) {
        format!("n{t}")
    } else {
        t
    }
}

/// 書き出して (原型の数, インスタンスの数) を返す
pub fn write(doc: &Document, geom: &Geom, path: &std::path::Path) -> Result<(usize, usize), String> {
    let mut rows: Vec<(ElementId, &Geometry)> = doc
        .query::<(&ElementId, &Geometry)>()
        .iter()
        .map(|(i, g)| (*i, g))
        .collect();
    rows.sort_by_key(|r| r.0);
    if rows.is_empty() {
        return Err("形状がありません".into());
    }
    let apps: BTreeMap<String, Appearance> = doc
        .query::<&Appearance>()
        .iter()
        .map(|a| (a.key.clone(), a.clone()))
        .collect();
    let mut protos: BTreeMap<u64, usize> = BTreeMap::new();
    let mut o = String::from(
        "#usda 1.0\n(\n    defaultPrim = \"World\"\n    metersPerUnit = 1\n    upAxis = \"Z\"\n)\n\ndef Xform \"World\"\n{\n",
    );
    let mut inst = String::new();
    for (id, g) in &rows {
        let Some(mesh) = geom.library.get(g.mesh) else { continue };
        let n = protos.len();
        let pi = *protos.entry(g.mesh.0).or_insert(n);
        let _ = mesh;
        let name = doc.get::<Name>(*id).map_or(String::new(), |n| n.0.clone());
        let kind = doc.get::<Kind>(*id).map(|k| format!("{k:?}")).unwrap_or_default();
        let t = g.transform.0;
        // USD の行列は行ベクトル規約(平行移動が最後の行)
        let m = format!(
            "( ({}, {}, {}, 0), ({}, {}, {}, 0), ({}, {}, {}, 0), ({}, {}, {}, 1) )",
            t[0][0], t[1][0], t[2][0], t[0][1], t[1][1], t[2][1], t[0][2], t[1][2], t[2][2], t[0][3], t[1][3], t[2][3]
        );
        let _ = write!(
            inst,
            "    def Xform \"e{}_{}\" (\n        instanceable = true\n        references = </Prototypes/Proto{pi}>\n        customData = {{ string kind = \"{kind}\" }}\n    )\n    {{\n        matrix4d xformOp:transform = {m}\n        uniform token[] xformOpOrder = [\"xformOp:transform\"]\n    }}\n",
            id.0,
            ident(&name)
        );
    }
    o.push_str(&inst);
    o.push_str("}\n\ndef Scope \"Prototypes\"\n{\n");
    let mut by_idx: Vec<(usize, u64)> = protos.iter().map(|(k, v)| (*v, *k)).collect();
    by_idx.sort();
    for (pi, key) in by_idx {
        let mesh = rows
            .iter()
            .find(|(_, g)| g.mesh.0 == key)
            .and_then(|(_, g)| geom.library.get(g.mesh))
            .ok_or("メッシュがありません")?;
        let pts: Vec<String> = mesh
            .positions
            .iter()
            .map(|p| format!("({}, {}, {})", p[0], p[1], p[2]))
            .collect();
        let cnt = vec!["3"; mesh.triangles.len()].join(", ");
        let idx: Vec<String> = mesh
            .triangles
            .iter()
            .flat_map(|t| t.iter().map(|i| i.to_string()))
            .collect();
        let _ = write!(
            o,
            "    def Mesh \"Proto{pi}\"\n    {{\n        int[] faceVertexCounts = [{cnt}]\n        int[] faceVertexIndices = [{}]\n        point3f[] points = [{}]\n        uniform token subdivisionScheme = \"none\"\n    }}\n",
            idx.join(", "),
            pts.join(", ")
        );
    }
    o.push_str("}\n");
    if !apps.is_empty() {
        o.push_str("\ndef Scope \"Looks\"\n{\n");
        for a in apps.values() {
            let _ = write!(
                o,
                "    def Material \"{}\"\n    {{\n        color3f inputs:diffuseColor = ({}, {}, {})\n        float inputs:roughness = {}\n        float inputs:metallic = {}\n        string inputs:texture = \"{}\"\n    }}\n",
                ident(&a.key),
                a.color[0],
                a.color[1],
                a.color[2],
                a.rough,
                a.metal,
                a.texture
            );
        }
        o.push_str("}\n");
    }
    std::fs::write(path, &o).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok((protos.len(), rows.len()))
}
