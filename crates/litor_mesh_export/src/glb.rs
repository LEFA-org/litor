//! A scene as a glTF 2.0 binary (`.glb`) any 3D tool opens.
//!
//! - **Frame**: the export frame ([`crate::scene`]): Y up, right-handed, the
//!   model's front facing +Z, as glTF asks.
//! - **Units**: metres, which is what glTF means by a unit (1 LDU = 0.4 mm =
//!   0.0004 m), or millimetres for a tool that reads glTF as millimetres.
//! - **Materials**: one per colour, `"Red (4)"`, linear `baseColorFactor`
//!   with its alpha (`alphaMode: BLEND` below 255), metallic and roughness
//!   from the colour's finish, and `extras.ldraw_color` / `extras.finish`.
//!   A printed part's faces go to the colours of the print.
//! - **Nodes**: one per part instance, named `3001 #42` (part number, Litor
//!   instance id) with its placement as `matrix`, sharing one mesh per part
//!   and colour; or [`Grouping::Merged`], one node and one mesh for the whole
//!   model with a primitive per colour.
//!
//! No extensions are used, so nothing a loader may not know is required.

use std::collections::{BTreeMap, HashMap};

use glam::{Mat3, Mat4, Vec3};
use serde_json::{Value, json};

use crate::gltf::{ARRAY_BUFFER, Buffer, container, is_trs_with_mirror};
use crate::scene::{Placed, Scene, Swatch};

/// What a unit in the file is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Units {
    /// glTF's own: 1 = 1 m.
    #[default]
    Metres,
    /// 1 = 1 mm, for a tool that reads glTF as millimetres.
    Millimetres,
}

impl Units {
    /// Millimetres to the file's unit.
    pub fn per_mm(self) -> f32 {
        match self {
            Self::Metres => 0.001,
            Self::Millimetres => 1.0,
        }
    }
}

/// How the model is cut into meshes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Grouping {
    /// A node per part instance: pick, hide or move one part in the tool.
    #[default]
    PerPart,
    /// One mesh for the whole model, a primitive (or OBJ group) per colour.
    Merged,
}

/// Triangles baked into model space for one colour.
#[derive(Default)]
pub(crate) struct Baked {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub indices: Vec<u32>,
}

/// Bake `placed` into model space, millimetres, by colour: positions moved,
/// normals turned (by the inverse transpose, so a scaled part's stay true),
/// a mirrored copy's triangles turned back to counter-clockwise.
pub(crate) fn bake<'a>(scene: &Scene, placed: impl IntoIterator<Item = &'a Placed>, into: &mut BTreeMap<Swatch, Baked>) {
    for p in placed {
        let shape = &scene.shapes[p.shape];
        let normal_matrix = Mat3::from_mat4(p.matrix).inverse().transpose();
        let flip = p.is_mirrored();
        for (paint, indices) in &shape.groups {
            let out = into.entry(paint.on(p.color)).or_default();
            let mut remap: HashMap<u32, u32> = HashMap::new();
            for tri in indices.chunks_exact(3) {
                let mut corners = [0u32; 3];
                for (k, i) in tri.iter().enumerate() {
                    corners[k] = *remap.entry(*i).or_insert_with(|| {
                        out.positions.push(p.matrix.transform_point3(Vec3::from(shape.positions[*i as usize])).to_array());
                        let n = (normal_matrix * Vec3::from(shape.normals[*i as usize])).normalize_or_zero();
                        out.normals.push(n.to_array());
                        (out.positions.len() - 1) as u32
                    });
                }
                if flip {
                    corners.swap(1, 2);
                }
                out.indices.extend_from_slice(&corners);
            }
        }
    }
}

fn flat(v: &[[f32; 3]], scale: f32) -> Vec<f32> {
    v.iter().flatten().map(|x| x * scale).collect()
}

/// The materials, one per colour the scene uses, and each swatch's index.
fn materials(scene: &Scene) -> (Vec<Value>, HashMap<Swatch, usize>) {
    let mut out = Vec::new();
    let mut index = HashMap::new();
    for (swatch, look) in &scene.looks {
        let (metallic, roughness) = look.metallic_roughness();
        let mut m = json!({
            "name": format!("{} ({})", look.name, look.code),
            "pbrMetallicRoughness": {
                "baseColorFactor": look.linear(),
                "metallicFactor": metallic,
                "roughnessFactor": roughness,
            },
            "extras": { "ldraw_color": look.code, "finish": look.finish(), "edge": matches!(swatch, Swatch::EdgeOf(_)) },
        });
        if look.alpha < 255 {
            m["alphaMode"] = json!("BLEND");
        }
        index.insert(*swatch, out.len());
        out.push(m);
    }
    (out, index)
}

/// A mesh of baked primitives, one per colour.
fn baked_mesh(buf: &mut Buffer, name: &str, baked: &BTreeMap<Swatch, Baked>, material: &HashMap<Swatch, usize>, scale: f32) -> Value {
    let mut primitives = Vec::new();
    for (swatch, b) in baked {
        if b.indices.is_empty() {
            continue;
        }
        let pos = buf.floats(&flat(&b.positions, scale), "VEC3", b.positions.len(), Some(ARRAY_BUFFER), true);
        let nor = buf.floats(&flat(&b.normals, 1.0), "VEC3", b.normals.len(), Some(ARRAY_BUFFER), false);
        let idx = buf.indices(&b.indices, b.positions.len());
        primitives.push(json!({ "attributes": { "POSITION": pos, "NORMAL": nor }, "indices": idx, "material": material[swatch] }));
    }
    json!({ "name": name, "primitives": primitives })
}

/// Write the scene. `progress` hears `(done, of)` placements and stops the
/// work by returning `false`.
pub fn write(
    scene: &Scene,
    units: Units,
    grouping: Grouping,
    generator: &str,
    progress: &mut dyn FnMut(usize, usize) -> bool,
) -> Option<Vec<u8>> {
    let scale = units.per_mm();
    let mut buf = Buffer::default();
    let (materials, material) = materials(scene);
    let mut meshes: Vec<Value> = Vec::new();
    let mut nodes: Vec<Value> = Vec::new();
    let total = scene.placed.len();

    match grouping {
        Grouping::Merged => {
            let mut baked = BTreeMap::new();
            for (done, chunk) in scene.placed.chunks(64).enumerate() {
                if !progress(done * 64, total) {
                    return None;
                }
                bake(scene, chunk, &mut baked);
            }
            if baked.values().any(|b| !b.indices.is_empty()) {
                meshes.push(baked_mesh(&mut buf, &scene.name, &baked, &material, scale));
                nodes.push(json!({ "name": scene.name, "mesh": 0 }));
            } else {
                nodes.push(json!({ "name": scene.name }));
            }
        }
        Grouping::PerPart => {
            // Each shape's vertices once, each colour group's indices once;
            // a mesh per (shape, colour placed in) points at them.
            let mut geometry: Vec<Option<(usize, usize, Vec<usize>)>> = vec![None; scene.shapes.len()];
            let mut mesh_of: HashMap<(usize, u16), usize> = HashMap::new();
            let mut children = Vec::with_capacity(total);
            for (done, p) in scene.placed.iter().enumerate() {
                if done % 64 == 0 && !progress(done, total) {
                    return None;
                }
                let shape = &scene.shapes[p.shape];
                let name = format!("{} #{}", shape.designation, p.id);
                let extras = json!({ "litor_id": p.id.to_string(), "part": shape.designation, "ldraw_color": p.color });
                if !is_trs_with_mirror(&p.matrix) {
                    // A sheared placement glTF cannot hold as a matrix: its
                    // own mesh, baked.
                    let mut baked = BTreeMap::new();
                    bake(scene, [p], &mut baked);
                    meshes.push(baked_mesh(&mut buf, &shape.designation, &baked, &material, scale));
                    children.push(nodes.len());
                    nodes.push(json!({ "name": name, "mesh": meshes.len() - 1, "extras": extras }));
                    continue;
                }
                let (pos, nor, groups) = geometry[p.shape].get_or_insert_with(|| {
                    let pos = buf.floats(&flat(&shape.positions, scale), "VEC3", shape.positions.len(), Some(ARRAY_BUFFER), true);
                    let nor = buf.floats(&flat(&shape.normals, 1.0), "VEC3", shape.normals.len(), Some(ARRAY_BUFFER), false);
                    let groups = shape.groups.iter().map(|(_, i)| buf.indices(i, shape.positions.len())).collect();
                    (pos, nor, groups)
                });
                let mesh = *mesh_of.entry((p.shape, p.color)).or_insert_with(|| {
                    let primitives: Vec<Value> = shape
                        .groups
                        .iter()
                        .zip(groups.iter())
                        .map(|((paint, _), idx)| {
                            json!({ "attributes": { "POSITION": *pos, "NORMAL": *nor }, "indices": idx, "material": material[&paint.on(p.color)] })
                        })
                        .collect();
                    meshes.push(json!({ "name": shape.designation, "primitives": primitives }));
                    meshes.len() - 1
                });
                let mut matrix = p.matrix;
                matrix.w_axis = (matrix.w_axis.truncate() * scale).extend(1.0);
                let mut node = json!({ "name": name, "mesh": mesh, "extras": extras });
                if matrix != Mat4::IDENTITY {
                    node["matrix"] = json!(matrix.to_cols_array());
                }
                children.push(nodes.len());
                nodes.push(node);
            }
            let mut root = json!({ "name": scene.name });
            if !children.is_empty() {
                root["children"] = json!(children);
            }
            nodes.push(root);
        }
    }
    if !progress(total, total) {
        return None;
    }
    let root = nodes.len() - 1;
    buf.pad();
    let mut doc = json!({
        "asset": { "version": "2.0", "generator": generator },
        "scene": 0,
        "scenes": [{ "name": scene.name, "nodes": [root] }],
        "nodes": nodes,
        "meshes": meshes,
        "materials": materials,
        "accessors": buf.accessors,
        "bufferViews": buf.views,
        "buffers": [{ "byteLength": buf.bytes.len() }],
    });
    if meshes_empty(&doc) {
        // glTF wants no empty arrays; a scene of nothing is still a file.
        for key in ["meshes", "materials", "accessors", "bufferViews", "buffers"] {
            doc.as_object_mut().map(|o| o.remove(key));
        }
    }
    Some(container(&doc, &buf.bytes))
}

fn meshes_empty(doc: &Value) -> bool {
    doc["accessors"].as_array().is_none_or(Vec::is_empty)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gltf::{bin_chunk, json_chunk};
    use crate::scene::fixture;

    fn go(_: usize, _: usize) -> bool {
        true
    }

    /// Every accessor's bytes are inside its view, every view inside the
    /// buffer, and a `POSITION` accessor's min and max are the data's.
    pub(crate) fn check(glb: &[u8]) -> Value {
        gltf::Gltf::from_slice(glb).expect("a valid glb");
        let doc = json_chunk(glb).unwrap();
        let bin = bin_chunk(glb).unwrap_or(&[]);
        assert_eq!(doc["buffers"][0]["byteLength"].as_u64().unwrap_or(0) as usize, bin.len());
        let views = doc["bufferViews"].as_array().cloned().unwrap_or_default();
        for v in &views {
            let (off, len) = (v["byteOffset"].as_u64().unwrap() as usize, v["byteLength"].as_u64().unwrap() as usize);
            assert!(off + len <= bin.len(), "a view runs past the buffer");
            assert_eq!(off % 4, 0);
        }
        let mut positions = std::collections::HashSet::new();
        for mesh in doc["meshes"].as_array().into_iter().flatten() {
            for p in mesh["primitives"].as_array().unwrap() {
                positions.insert(p["attributes"]["POSITION"].as_u64().unwrap() as usize);
            }
        }
        for (k, a) in doc["accessors"].as_array().into_iter().flatten().enumerate() {
            let view = &views[a["bufferView"].as_u64().unwrap() as usize];
            let width = match a["type"].as_str().unwrap() {
                "SCALAR" => 1,
                "VEC3" => 3,
                "VEC4" => 4,
                t => panic!("{t}"),
            };
            let size = match a["componentType"].as_u64().unwrap() {
                5123 => 2,
                5125 | 5126 => 4,
                c => panic!("{c}"),
            };
            let count = a["count"].as_u64().unwrap() as usize;
            assert_eq!(count * width * size, view["byteLength"].as_u64().unwrap() as usize, "accessor {k}");
            if positions.contains(&k) {
                let off = view["byteOffset"].as_u64().unwrap() as usize;
                let floats: Vec<f32> = bin[off..off + count * 12]
                    .chunks_exact(4)
                    .map(|b| f32::from_le_bytes(b.try_into().unwrap()))
                    .collect();
                for axis in 0..3 {
                    let lo = floats.iter().skip(axis).step_by(3).copied().fold(f32::INFINITY, f32::min);
                    let hi = floats.iter().skip(axis).step_by(3).copied().fold(f32::NEG_INFINITY, f32::max);
                    assert_eq!(a["min"][axis].as_f64().unwrap() as f32, lo, "accessor {k} min");
                    assert_eq!(a["max"][axis].as_f64().unwrap() as f32, hi, "accessor {k} max");
                }
            }
        }
        doc
    }

    #[test]
    fn a_node_per_part_shares_a_mesh_per_part_and_colour() {
        let scene = fixture::scene();
        let glb = write(&scene, Units::Metres, Grouping::PerPart, "test", &mut go).unwrap();
        let doc = check(&glb);
        let nodes = doc["nodes"].as_array().unwrap();
        assert_eq!(nodes.len(), 4 + 1, "a node per instance and the root");
        assert_eq!(nodes[0]["name"], json!("cube #1"));
        assert_eq!(nodes[0]["extras"]["litor_id"], json!("1"));
        // The two red cubes share a mesh; the clear one and the printed one
        // have their own.
        assert_eq!(nodes[0]["mesh"], nodes[1]["mesh"]);
        assert_eq!(doc["meshes"].as_array().unwrap().len(), 3);
        // Metres: the second cube is 8 mm along.
        assert_eq!(nodes[1]["matrix"][12].as_f64().unwrap() as f32, 0.008);
        let pos = &doc["accessors"][doc["meshes"][0]["primitives"][0]["attributes"]["POSITION"].as_u64().unwrap() as usize];
        assert_eq!(pos["max"][0].as_f64().unwrap() as f32, 0.008);
        // The printed cube is two materials: its own blue and the print's black.
        let printed = &doc["meshes"][nodes[2]["mesh"].as_u64().unwrap() as usize]["primitives"];
        let names: Vec<&str> = printed
            .as_array()
            .unwrap()
            .iter()
            .map(|p| doc["materials"][p["material"].as_u64().unwrap() as usize]["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, ["Blue (1)", "Black (0)"]);
        // The clear colour blends.
        let clear = doc["materials"].as_array().unwrap().iter().find(|m| m["extras"]["ldraw_color"] == json!(47)).unwrap();
        assert_eq!(clear["alphaMode"], json!("BLEND"));
        // A mirror is a negative scale in the matrix, which glTF allows.
        let mirrored = nodes[3]["matrix"].as_array().unwrap();
        assert_eq!(mirrored[0].as_f64().unwrap(), -1.0);
    }

    #[test]
    fn merged_is_one_mesh_with_a_primitive_per_colour() {
        let scene = fixture::scene();
        let glb = write(&scene, Units::Millimetres, Grouping::Merged, "test", &mut go).unwrap();
        let doc = check(&glb);
        assert_eq!(doc["meshes"].as_array().unwrap().len(), 1);
        let prims = doc["meshes"][0]["primitives"].as_array().unwrap();
        assert_eq!(prims.len(), 4, "red, blue, black and trans-clear");
        let triangles: u64 = prims.iter().map(|p| doc["accessors"][p["indices"].as_u64().unwrap() as usize]["count"].as_u64().unwrap() / 3).sum();
        assert_eq!(triangles as usize, scene.triangles());
        // Millimetres: the model spans -16 to 16 along X.
        let lo = prims
            .iter()
            .map(|p| doc["accessors"][p["attributes"]["POSITION"].as_u64().unwrap() as usize]["min"][0].as_f64().unwrap())
            .fold(f64::INFINITY, f64::min);
        assert_eq!(lo, -16.0);
    }

    #[test]
    fn cancelling_writes_nothing() {
        let scene = fixture::scene();
        assert!(write(&scene, Units::Metres, Grouping::PerPart, "test", &mut |_, _| false).is_none());
    }

    #[test]
    fn an_empty_scene_is_still_a_valid_file() {
        let scene = Scene { name: "empty".into(), ..Scene::default() };
        let glb = write(&scene, Units::Metres, Grouping::PerPart, "test", &mut go).unwrap();
        gltf::Gltf::from_slice(&glb).expect("valid");
    }
}
