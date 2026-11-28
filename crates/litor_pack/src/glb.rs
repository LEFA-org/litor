//! Writing `model.glb`: one mesh per part, every copy of it instanced.
//!
//! The conventions are [`crate::format::Glb`]'s; this is the byte work. There
//! is no glTF writer dependency because the subset needed is small — accessors,
//! a few materials, nodes — and owning it keeps the instance ordering rule in
//! one place where a test can hold it to account.

use std::collections::{BTreeMap, HashMap};

use glam::{Mat3, Mat4, Quat, Vec3};
use serde_json::{Value, json};

/// A part's geometry, already in millimetres.
pub struct Part {
    pub designation: String,
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub indices: Vec<u32>,
}

/// One copy of a part.
pub struct Instance {
    /// Index into `parts.json` instances — the `_INDEX` attribute.
    pub index: u32,
    /// Index into the `parts` slice handed to [`write`].
    pub part: u32,
    /// Model space, millimetres.
    pub matrix: Mat4,
    /// Linear RGBA — the `_COLOR_0` value.
    pub color: [f32; 4],
    /// 255 is opaque. Decides the node; the same alpha is `color[3]`.
    pub alpha: u8,
}

/// A transform that is translation · rotation · scale, taken apart.
///
/// Mirrors and shears are not, and return `None`: `EXT_mesh_gpu_instancing`
/// has nowhere to put them.
pub fn decompose(m: &Mat4) -> Option<Trs> {
    let cols = [
        m.x_axis.truncate(),
        m.y_axis.truncate(),
        m.z_axis.truncate(),
    ];
    let scale = Vec3::new(cols[0].length(), cols[1].length(), cols[2].length());
    if scale.min_element() < 1e-6 {
        return None;
    }
    let unit = [cols[0] / scale.x, cols[1] / scale.y, cols[2] / scale.z];
    let square = |a: Vec3, b: Vec3| a.dot(b).abs() < 1e-3;
    if !(square(unit[0], unit[1]) && square(unit[1], unit[2]) && square(unit[0], unit[2])) {
        return None;
    }
    let rot = Mat3::from_cols(unit[0], unit[1], unit[2]);
    if rot.determinant() <= 0.0 {
        return None;
    }
    Some((
        m.w_axis.truncate(),
        Quat::from_mat3(&rot).normalize(),
        scale,
    ))
}

type Trs = (Vec3, Quat, Vec3);

#[derive(Default)]
struct Buffer {
    bytes: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
}

impl Buffer {
    fn view(&mut self, data: &[u8], target: Option<u32>) -> usize {
        while !self.bytes.len().is_multiple_of(4) {
            self.bytes.push(0);
        }
        let offset = self.bytes.len();
        self.bytes.extend_from_slice(data);
        let mut view = json!({ "buffer": 0, "byteOffset": offset, "byteLength": data.len() });
        if let Some(t) = target {
            view["target"] = json!(t);
        }
        self.views.push(view);
        self.views.len() - 1
    }

    fn floats(
        &mut self,
        values: &[f32],
        kind: &str,
        count: usize,
        target: Option<u32>,
        bounds: bool,
    ) -> usize {
        let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
        let view = self.view(&bytes, target);
        let mut accessor =
            json!({ "bufferView": view, "componentType": 5126, "count": count, "type": kind });
        if bounds {
            let width = values.len() / count.max(1);
            let (mut lo, mut hi) = (vec![f32::INFINITY; width], vec![f32::NEG_INFINITY; width]);
            for chunk in values.chunks(width) {
                for (k, v) in chunk.iter().enumerate() {
                    lo[k] = lo[k].min(*v);
                    hi[k] = hi[k].max(*v);
                }
            }
            accessor["min"] = json!(lo);
            accessor["max"] = json!(hi);
        }
        self.accessors.push(accessor);
        self.accessors.len() - 1
    }

    fn indices(&mut self, indices: &[u32], vertex_count: usize) -> usize {
        let (bytes, component): (Vec<u8>, u32) = if vertex_count <= u16::MAX as usize + 1 {
            (
                indices
                    .iter()
                    .flat_map(|i| (*i as u16).to_le_bytes())
                    .collect(),
                5123,
            )
        } else {
            (indices.iter().flat_map(|i| i.to_le_bytes()).collect(), 5125)
        };
        let view = self.view(&bytes, Some(34963));
        self.accessors.push(json!({ "bufferView": view, "componentType": component, "count": indices.len(), "type": "SCALAR" }));
        self.accessors.len() - 1
    }
}

/// How a mesh is shaded. Meshes are made per (part, material), sharing the
/// part's accessors, because a glTF primitive names its material.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
enum Look {
    Opaque,
    /// Instanced, alpha below 255; colour comes from `_COLOR_0`.
    Clear(u8),
    /// A matrix node's own colour: linear RGB bits, alpha, mirrored.
    Solid([u32; 3], u8, bool),
}

/// Write the binary. `name` names the root node.
pub fn write(name: &str, generator: &str, parts: &[Part], instances: &[Instance]) -> Vec<u8> {
    let mut buf = Buffer::default();

    // Geometry once per part; meshes reference it per look.
    let mut geometry: Vec<Option<(usize, usize, usize)>> = Vec::with_capacity(parts.len());
    for part in parts {
        if part.indices.is_empty() {
            geometry.push(None);
            continue;
        }
        let flat = |v: &[[f32; 3]]| v.iter().flatten().copied().collect::<Vec<f32>>();
        let pos = buf.floats(
            &flat(&part.positions),
            "VEC3",
            part.positions.len(),
            Some(34962),
            true,
        );
        let nor = buf.floats(
            &flat(&part.normals),
            "VEC3",
            part.normals.len(),
            Some(34962),
            false,
        );
        let idx = buf.indices(&part.indices, part.positions.len());
        geometry.push(Some((pos, nor, idx)));
    }

    let mut materials: Vec<Value> = Vec::new();
    let mut material_of: HashMap<Look, usize> = HashMap::new();
    let mut meshes: Vec<Value> = Vec::new();
    let mut mesh_of: HashMap<(u32, Look), usize> = HashMap::new();
    let mut mesh_for = |part: u32,
                        look: Look,
                        materials: &mut Vec<Value>,
                        meshes: &mut Vec<Value>|
     -> Option<usize> {
        let (pos, nor, idx) = geometry[part as usize]?;
        if let Some(m) = mesh_of.get(&(part, look)) {
            return Some(*m);
        }
        let material = *material_of.entry(look).or_insert_with(|| {
            let mut m = json!({ "pbrMetallicRoughness": { "baseColorFactor": [1.0, 1.0, 1.0, 1.0], "metallicFactor": 0.0, "roughnessFactor": 0.4 } });
            match look {
                Look::Opaque => m["name"] = json!("opaque"),
                Look::Clear(a) => {
                    m["name"] = json!(format!("clear {a}"));
                    m["alphaMode"] = json!("BLEND");
                    m["pbrMetallicRoughness"]["baseColorFactor"][3] = json!(a as f32 / 255.0);
                }
                Look::Solid(rgb, a, mirrored) => {
                    let c = rgb.map(f32::from_bits);
                    m["name"] = json!("solid");
                    m["pbrMetallicRoughness"]["baseColorFactor"] = json!([c[0], c[1], c[2], a as f32 / 255.0]);
                    if a < 255 {
                        m["alphaMode"] = json!("BLEND");
                    }
                    if mirrored {
                        m["doubleSided"] = json!(true);
                    }
                }
            }
            materials.push(m);
            materials.len() - 1
        });
        meshes.push(json!({
            "name": parts[part as usize].designation,
            "extras": { "part": part },
            "primitives": [{ "attributes": { "POSITION": pos, "NORMAL": nor }, "indices": idx, "material": material }],
        }));
        mesh_of.insert((part, look), meshes.len() - 1);
        Some(meshes.len() - 1)
    };

    // Group the copies. BTreeMap keeps nodes in part order, and instances are
    // pushed in the order given — the caller hands them in index order, which
    // is what makes `Glb::ORDERING` hold.
    let mut groups: BTreeMap<(u32, Look), Vec<(&Instance, Trs)>> = BTreeMap::new();
    let mut singles: Vec<&Instance> = Vec::new();
    for inst in instances {
        match decompose(&inst.matrix) {
            Some(trs) => {
                let look = if inst.alpha == 255 {
                    Look::Opaque
                } else {
                    Look::Clear(inst.alpha)
                };
                groups
                    .entry((inst.part, look))
                    .or_default()
                    .push((inst, trs));
            }
            None => singles.push(inst),
        }
    }

    let mut nodes: Vec<Value> = Vec::new();
    for ((part, look), copies) in &groups {
        let Some(mesh) = mesh_for(*part, *look, &mut materials, &mut meshes) else {
            continue;
        };
        let n = copies.len();
        let mut t = Vec::with_capacity(n * 3);
        let mut r = Vec::with_capacity(n * 4);
        let mut s = Vec::with_capacity(n * 3);
        let mut index = Vec::with_capacity(n);
        let mut color = Vec::with_capacity(n * 4);
        for (inst, (tt, rr, ss)) in copies {
            t.extend_from_slice(&tt.to_array());
            r.extend_from_slice(&rr.to_array());
            s.extend_from_slice(&ss.to_array());
            index.push(inst.index as f32);
            color.extend_from_slice(&inst.color);
        }
        let attributes = json!({
            "TRANSLATION": buf.floats(&t, "VEC3", n, None, false),
            "ROTATION": buf.floats(&r, "VEC4", n, None, false),
            "SCALE": buf.floats(&s, "VEC3", n, None, false),
            "_INDEX": buf.floats(&index, "SCALAR", n, None, false),
            "_COLOR_0": buf.floats(&color, "VEC4", n, None, false),
        });
        nodes.push(json!({
            "name": parts[*part as usize].designation,
            "mesh": mesh,
            "extras": { "part": part, "instances": copies.iter().map(|(i, _)| i.index).collect::<Vec<_>>() },
            "extensions": { "EXT_mesh_gpu_instancing": { "attributes": attributes } },
        }));
    }
    for inst in singles {
        let mirrored = Mat3::from_mat4(inst.matrix).determinant() < 0.0;
        let look = Look::Solid(
            [inst.color[0], inst.color[1], inst.color[2]].map(f32::to_bits),
            inst.alpha,
            mirrored,
        );
        let Some(mesh) = mesh_for(inst.part, look, &mut materials, &mut meshes) else {
            continue;
        };
        nodes.push(json!({
            "name": parts[inst.part as usize].designation,
            "mesh": mesh,
            "matrix": inst.matrix.to_cols_array(),
            "extras": { "part": inst.part, "instances": [inst.index] },
        }));
    }

    let children: Vec<usize> = (0..nodes.len()).collect();
    nodes.push(json!({ "name": name, "children": children }));
    let root = nodes.len() - 1;

    let mut doc = json!({
        "asset": { "version": "2.0", "generator": generator },
        "extensionsUsed": ["EXT_mesh_gpu_instancing"],
        "scene": 0,
        "scenes": [{ "nodes": [root] }],
        "nodes": nodes,
        "meshes": meshes,
        "materials": materials,
        "accessors": buf.accessors,
        "bufferViews": buf.views,
        "buffers": [{ "byteLength": 0 }],
    });
    while !buf.bytes.len().is_multiple_of(4) {
        buf.bytes.push(0);
    }
    doc["buffers"][0]["byteLength"] = json!(buf.bytes.len());

    let mut json_bytes = serde_json::to_vec(&doc).expect("glTF JSON serialises");
    while !json_bytes.len().is_multiple_of(4) {
        json_bytes.push(b' ');
    }
    let total = 12 + 8 + json_bytes.len() + 8 + buf.bytes.len();
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(&0x4654_6C67u32.to_le_bytes());
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x4E4F_534Au32.to_le_bytes());
    out.extend_from_slice(&json_bytes);
    out.extend_from_slice(&(buf.bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x004E_4942u32.to_le_bytes());
    out.extend_from_slice(&buf.bytes);
    out
}

/// The JSON chunk of a `.glb`, for tests and for anyone checking a package.
pub fn json_chunk(glb: &[u8]) -> Option<Value> {
    if glb.len() < 20 || glb[0..4] != 0x4654_6C67u32.to_le_bytes() {
        return None;
    }
    let len = u32::from_le_bytes(glb[12..16].try_into().ok()?) as usize;
    serde_json::from_slice(glb.get(20..20 + len)?).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cube() -> Part {
        Part {
            designation: "3005".into(),
            positions: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
            normals: vec![[0., 0., 1.]; 3],
            indices: vec![0, 1, 2],
        }
    }

    #[test]
    fn mirrors_go_on_matrix_nodes_and_rotations_do_not() {
        assert!(decompose(&Mat4::from_rotation_y(0.7)).is_some());
        assert!(decompose(&Mat4::from_scale(Vec3::new(-1., 1., 1.))).is_none());
        let shear = Mat4::from_cols_array(&[
            1., 0., 0., 0., 0.5, 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.,
        ]);
        assert!(decompose(&shear).is_none());
    }

    #[test]
    fn opaque_clear_and_mirrored_copies_split_and_keep_their_order() {
        let at = |x: f32| Mat4::from_translation(Vec3::new(x, 0., 0.));
        let instances = vec![
            Instance {
                index: 0,
                part: 0,
                matrix: at(0.),
                color: [1., 0., 0., 1.],
                alpha: 255,
            },
            Instance {
                index: 1,
                part: 0,
                matrix: at(1.),
                color: [0., 1., 0., 0.5],
                alpha: 128,
            },
            Instance {
                index: 2,
                part: 0,
                matrix: Mat4::from_scale(Vec3::new(-1., 1., 1.)),
                color: [0., 0., 1., 1.],
                alpha: 255,
            },
            Instance {
                index: 3,
                part: 0,
                matrix: at(3.),
                color: [1., 1., 1., 1.],
                alpha: 255,
            },
        ];
        let glb = write("m", "test", &[cube()], &instances);
        let doc = json_chunk(&glb).unwrap();
        let nodes = doc["nodes"].as_array().unwrap();
        let lists: Vec<Vec<u64>> = nodes
            .iter()
            .filter_map(|n| n["extras"]["instances"].as_array())
            .map(|a| a.iter().map(|v| v.as_u64().unwrap()).collect())
            .collect();
        assert_eq!(lists, vec![vec![0, 3], vec![1], vec![2]]);
        let mirrored = nodes.iter().find(|n| n.get("matrix").is_some()).unwrap();
        let material = &doc["materials"][doc["meshes"][mirrored["mesh"].as_u64().unwrap() as usize]
            ["primitives"][0]["material"]
            .as_u64()
            .unwrap() as usize];
        assert_eq!(material["doubleSided"], json!(true));
        gltf::Gltf::from_slice(&glb).expect("a valid glb");
    }
}
