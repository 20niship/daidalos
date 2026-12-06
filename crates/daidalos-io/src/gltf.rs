//! glTF 2.0(`.glb`)の書き出し。共有メッシュは 1 つのメッシュを複数のノードが参照し、要素名がノード名になる。

use std::collections::BTreeMap;

use daidalos_core::components::{Category, Name};
use daidalos_core::{Document, ElementId};
use daidalos_geom::{Affine, Geometry, Mesh, MeshKey, MeshLibrary};
use serde_json::{Value, json};

use crate::ImportedMesh;

#[derive(Debug, Default)]
pub struct GltfReport {
    pub nodes: usize,
    pub meshes: usize,
    /// 形状はあるがメッシュが見つからなかった要素
    pub skipped: Vec<ElementId>,
}

/// Z 上(daidalos)を Y 上(glTF)にするルートノードの行列(列優先)。(x, y, z) → (x, z, -y)
const Z_UP_TO_Y_UP: [f64; 16] = [
    1.0, 0.0, 0.0, 0.0, 0.0, 0.0, -1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0,
];

fn matrix(t: &Affine) -> Vec<f64> {
    let m = &t.0;
    (0..4)
        .flat_map(|c| [m[0][c], m[1][c], m[2][c], if c == 3 { 1.0 } else { 0.0 }])
        .collect()
}

pub fn export_glb(doc: &Document, library: &MeshLibrary) -> (Vec<u8>, GltfReport) {
    let mut rep = GltfReport::default();
    let mut bin: Vec<u8> = Vec::new();
    let (mut views, mut accessors, mut meshes) = (Vec::new(), Vec::new(), Vec::<Value>::new());
    let mut materials: Vec<Value> = Vec::new();
    let mut mat_of: BTreeMap<String, usize> = BTreeMap::new();
    let mut mesh_of: BTreeMap<MeshKey, usize> = BTreeMap::new();
    let mut nodes: Vec<Value> = vec![json!({"name": "daidalos", "matrix": Z_UP_TO_Y_UP})];
    let mut children = Vec::new();

    let mut push_mesh = |m: &Mesh, material: usize, name: &str, bin: &mut Vec<u8>| -> Option<usize> {
        if m.triangles.is_empty() {
            return None;
        }
        let b = m.bounds();
        let pos_off = bin.len();
        for p in m.positions.iter().flatten() {
            bin.extend((*p as f32).to_le_bytes());
        }
        let idx_off = bin.len();
        for i in m.triangles.iter().flatten() {
            bin.extend(i.to_le_bytes());
        }
        let v = views.len();
        views.push(json!({"buffer": 0, "byteOffset": pos_off, "byteLength": m.positions.len() * 12, "target": 34962}));
        views.push(json!({"buffer": 0, "byteOffset": idx_off, "byteLength": m.triangles.len() * 12, "target": 34963}));
        let a = accessors.len();
        accessors.push(
            json!({"bufferView": v, "componentType": 5126, "count": m.positions.len(), "type": "VEC3",
                              "min": b.min, "max": b.max}),
        );
        accessors.push(
            json!({"bufferView": v + 1, "componentType": 5125, "count": m.triangles.len() * 3, "type": "SCALAR"}),
        );
        meshes.push(json!({"name": name, "primitives": [{"attributes": {"POSITION": a}, "indices": a + 1, "material": material, "mode": 4}]}));
        Some(meshes.len() - 1)
    };

    let mut ids: Vec<ElementId> = doc
        .query::<(&ElementId, &Geometry)>()
        .iter()
        .map(|(i, _)| *i)
        .chain(doc.query::<(&ElementId, &ImportedMesh)>().iter().map(|(i, _)| *i))
        .collect();
    ids.sort();
    ids.dedup();
    for id in ids {
        let cat = doc.get::<Category>(id).map_or("", |c| c.0.as_str()).to_string();
        let material = *mat_of.entry(cat.clone()).or_insert_with(|| {
            let c = daidalos_view::category_color(&cat);
            materials.push(json!({"name": if cat.is_empty() { "default" } else { &cat },
                "pbrMetallicRoughness": {"baseColorFactor": c, "metallicFactor": 0.0, "roughnessFactor": 0.8},
                "doubleSided": true}));
            materials.len() - 1
        });
        let name = doc.get::<Name>(id).map_or(format!("#{}", id.0), |n| n.0.clone());
        let (mesh, transform) = if let Some(im) = doc.get::<ImportedMesh>(id) {
            let m = Mesh {
                positions: im.positions.clone(),
                triangles: im.triangles.clone(),
            };
            (push_mesh(&m, material, &name, &mut bin), Affine::IDENTITY)
        } else {
            let g = doc.get::<Geometry>(id).expect("Geometry のある要素だけ集めた");
            let key = g.pending.unwrap_or(g.mesh);
            let idx = match mesh_of.get(&key) {
                Some(i) => Some(*i),
                None => library
                    .get(key)
                    .and_then(|m| push_mesh(&m, material, &name, &mut bin))
                    .inspect(|i| {
                        mesh_of.insert(key, *i);
                    }),
            };
            (idx, g.transform)
        };
        let Some(mesh) = mesh else {
            rep.skipped.push(id);
            continue;
        };
        children.push(nodes.len());
        let mut node = json!({"name": name, "mesh": mesh});
        if transform != Affine::IDENTITY {
            node["matrix"] = json!(matrix(&transform));
        }
        nodes.push(node);
    }
    rep.nodes = children.len();
    rep.meshes = meshes.len();
    nodes[0]["children"] = json!(children);

    let mut root = json!({
        "asset": {"version": "2.0", "generator": "daidalos-io"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": nodes,
        "buffers": [{"byteLength": bin.len()}],
    });
    for (k, v) in [
        ("meshes", meshes),
        ("materials", materials),
        ("bufferViews", views),
        ("accessors", accessors),
    ] {
        if !v.is_empty() {
            root[k] = json!(v);
        }
    }
    let mut js = serde_json::to_vec(&root).expect("JSON にできる");
    while !js.len().is_multiple_of(4) {
        js.push(b' ');
    }
    while !bin.len().is_multiple_of(4) {
        bin.push(0);
    }
    let total = 12 + 8 + js.len() + if bin.is_empty() { 0 } else { 8 + bin.len() };
    let mut out = Vec::with_capacity(total);
    out.extend(0x4654_6C67u32.to_le_bytes());
    out.extend(2u32.to_le_bytes());
    out.extend((total as u32).to_le_bytes());
    out.extend((js.len() as u32).to_le_bytes());
    out.extend(0x4E4F_534Au32.to_le_bytes());
    out.extend(js);
    if !bin.is_empty() {
        out.extend((bin.len() as u32).to_le_bytes());
        out.extend(0x004E_4942u32.to_le_bytes());
        out.extend(bin);
    }
    (out, rep)
}

/// GLB を読んで (JSON, BIN) にする。検査用
pub fn split_glb(b: &[u8]) -> Result<(Value, Vec<u8>), String> {
    let u = |o: usize| {
        b.get(o..o + 4)
            .map(|x| u32::from_le_bytes(x.try_into().expect("4 バイト")))
    };
    if u(0) != Some(0x4654_6C67) || u(4) != Some(2) || u(8) != Some(b.len() as u32) {
        return Err("GLB のヘッダが不正です".into());
    }
    let jl = u(12).ok_or("JSON チャンクがありません")? as usize;
    if u(16) != Some(0x4E4F_534A) {
        return Err("最初のチャンクが JSON ではありません".into());
    }
    let json: Value =
        serde_json::from_slice(b.get(20..20 + jl).ok_or("JSON が途中で切れています")?).map_err(|e| e.to_string())?;
    let o = 20 + jl;
    let bin = match u(o) {
        Some(bl) if u(o + 4) == Some(0x004E_4942) => b
            .get(o + 8..o + 8 + bl as usize)
            .ok_or("BIN が途中で切れています")?
            .to_vec(),
        _ => Vec::new(),
    };
    Ok((json, bin))
}

/// glTF の整合を確かめる: accessor / bufferView の範囲、添字の範囲、ノード・メッシュ・素材の参照
pub fn validate(json: &Value, bin: &[u8]) -> Vec<String> {
    let mut bad = Vec::new();
    let arr = |k: &str| json[k].as_array().cloned().unwrap_or_default();
    let (views, accs, meshes, nodes, mats) = (
        arr("bufferViews"),
        arr("accessors"),
        arr("meshes"),
        arr("nodes"),
        arr("materials"),
    );
    if json["buffers"][0]["byteLength"].as_u64() != Some(bin.len() as u64) {
        bad.push("buffers[0].byteLength が BIN チャンクと違います".into());
    }
    for (i, v) in views.iter().enumerate() {
        let (o, l) = (
            v["byteOffset"].as_u64().unwrap_or(0),
            v["byteLength"].as_u64().unwrap_or(0),
        );
        if o + l > bin.len() as u64 || o % 4 != 0 {
            bad.push(format!("bufferViews[{i}] が範囲外・非整列です"));
        }
    }
    for (i, a) in accs.iter().enumerate() {
        let Some(v) = a["bufferView"].as_u64().and_then(|v| views.get(v as usize)) else {
            bad.push(format!("accessors[{i}] の bufferView がありません"));
            continue;
        };
        let size = match (a["componentType"].as_u64(), a["type"].as_str()) {
            (Some(5126), Some("VEC3")) => 12,
            (Some(5125), Some("SCALAR")) => 4,
            _ => {
                bad.push(format!("accessors[{i}] の型が未対応です"));
                continue;
            }
        };
        let n = a["count"].as_u64().unwrap_or(0);
        if n * size > v["byteLength"].as_u64().unwrap_or(0) {
            bad.push(format!("accessors[{i}] が bufferView を超えます"));
        }
        if a["componentType"] == 5125 {
            let off = v["byteOffset"].as_u64().unwrap_or(0) as usize;
            let max = (0..n as usize)
                .filter_map(|k| bin.get(off + 4 * k..off + 4 * k + 4))
                .map(|x| u32::from_le_bytes(x.try_into().expect("4 バイト")))
                .max();
            // 添字が参照する頂点数は同じメッシュの POSITION accessor
            let verts = meshes
                .iter()
                .filter_map(|m| m["primitives"][0].as_object())
                .find(|p| p["indices"].as_u64() == Some(i as u64))
                .and_then(|p| accs.get(p["attributes"]["POSITION"].as_u64()? as usize))
                .and_then(|p| p["count"].as_u64());
            if let (Some(max), Some(verts)) = (max, verts)
                && max as u64 >= verts
            {
                bad.push(format!("accessors[{i}] の添字 {max} が頂点数 {verts} 以上です"));
            }
        }
    }
    for (i, m) in meshes.iter().enumerate() {
        for p in m["primitives"].as_array().into_iter().flatten() {
            let ok = |k: &str, n: usize| p[k].as_u64().is_some_and(|x| (x as usize) < n);
            if !ok("indices", accs.len())
                || !ok("material", mats.len())
                || !p["attributes"]["POSITION"]
                    .as_u64()
                    .is_some_and(|x| (x as usize) < accs.len())
            {
                bad.push(format!("meshes[{i}] の参照が範囲外です"));
            }
        }
    }
    for (i, n) in nodes.iter().enumerate() {
        if n["mesh"].as_u64().is_some_and(|m| m as usize >= meshes.len()) {
            bad.push(format!("nodes[{i}].mesh が範囲外です"));
        }
        if n["matrix"].as_array().is_some_and(|m| m.len() != 16) {
            bad.push(format!("nodes[{i}].matrix が 16 要素ではありません"));
        }
        for c in n["children"].as_array().into_iter().flatten() {
            if c.as_u64().is_none_or(|c| c as usize >= nodes.len()) {
                bad.push(format!("nodes[{i}].children が範囲外です"));
            }
        }
    }
    bad
}
