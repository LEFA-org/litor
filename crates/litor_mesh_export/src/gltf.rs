//! The glTF 2.0 binary container: a buffer of accessors, and the `.glb`
//! framing around it.
//!
//! Shared by the desktop's GLB export ([`crate::glb`]) and litor_pack's
//! `model.glb`. There is no glTF writer dependency because the subset needed
//! is small — accessors, buffer views, the two chunks — and the scene each
//! one builds on top of it differs: litor_pack instances every copy of a part
//! for a web viewer, the export writes plain nodes any tool opens.

use glam::{Mat3, Mat4, Quat, Vec3};
use serde_json::{Value, json};

/// `ARRAY_BUFFER`: vertex attributes.
pub const ARRAY_BUFFER: u32 = 34962;
/// `ELEMENT_ARRAY_BUFFER`: indices.
pub const ELEMENT_ARRAY_BUFFER: u32 = 34963;

/// The binary chunk being filled, with the views and accessors that read it.
#[derive(Default)]
pub struct Buffer {
    pub bytes: Vec<u8>,
    pub views: Vec<Value>,
    pub accessors: Vec<Value>,
}

impl Buffer {
    /// A buffer view over `data`, appended 4-byte aligned. Returns its index.
    pub fn view(&mut self, data: &[u8], target: Option<u32>) -> usize {
        self.pad();
        let offset = self.bytes.len();
        self.bytes.extend_from_slice(data);
        let mut view = json!({ "buffer": 0, "byteOffset": offset, "byteLength": data.len() });
        if let Some(t) = target {
            view["target"] = json!(t);
        }
        self.views.push(view);
        self.views.len() - 1
    }

    /// A float accessor of `count` elements of `kind` (`"VEC3"`, `"SCALAR"`…),
    /// with `min` and `max` when `bounds` — which glTF requires of `POSITION`.
    /// Returns its index.
    pub fn floats(&mut self, values: &[f32], kind: &str, count: usize, target: Option<u32>, bounds: bool) -> usize {
        let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
        let view = self.view(&bytes, target);
        let mut accessor = json!({ "bufferView": view, "componentType": 5126, "count": count, "type": kind });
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

    /// An index accessor: 16-bit when every vertex fits, else 32-bit.
    /// Returns its index.
    pub fn indices(&mut self, indices: &[u32], vertex_count: usize) -> usize {
        let (bytes, component): (Vec<u8>, u32) = if vertex_count <= u16::MAX as usize + 1 {
            (indices.iter().flat_map(|i| (*i as u16).to_le_bytes()).collect(), 5123)
        } else {
            (indices.iter().flat_map(|i| i.to_le_bytes()).collect(), 5125)
        };
        let view = self.view(&bytes, Some(ELEMENT_ARRAY_BUFFER));
        self.accessors.push(json!({ "bufferView": view, "componentType": component, "count": indices.len(), "type": "SCALAR" }));
        self.accessors.len() - 1
    }

    /// Zeros to the next multiple of four, as the binary chunk ends.
    pub fn pad(&mut self) {
        while !self.bytes.len().is_multiple_of(4) {
            self.bytes.push(0);
        }
    }
}

/// The `.glb`: header, JSON chunk (space-padded), BIN chunk. `bin` must
/// already be padded to four bytes ([`Buffer::pad`]) and be what
/// `buffers[0].byteLength` says. With no binary at all there is no BIN
/// chunk, as the format allows.
pub fn container(doc: &Value, bin: &[u8]) -> Vec<u8> {
    let mut json_bytes = serde_json::to_vec(doc).expect("glTF JSON serialises");
    while !json_bytes.len().is_multiple_of(4) {
        json_bytes.push(b' ');
    }
    let bin_chunk = if bin.is_empty() { 0 } else { 8 + bin.len() };
    let total = 12 + 8 + json_bytes.len() + bin_chunk;
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(&MAGIC.to_le_bytes());
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x4E4F_534Au32.to_le_bytes());
    out.extend_from_slice(&json_bytes);
    if !bin.is_empty() {
        out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
        out.extend_from_slice(&0x004E_4942u32.to_le_bytes());
        out.extend_from_slice(bin);
    }
    out
}

/// `glTF` in ASCII, little-endian.
const MAGIC: u32 = 0x4654_6C67;

/// The JSON chunk of a `.glb`, for tests and for anyone checking a package.
pub fn json_chunk(glb: &[u8]) -> Option<Value> {
    if glb.len() < 20 || glb[0..4] != MAGIC.to_le_bytes() {
        return None;
    }
    let len = u32::from_le_bytes(glb[12..16].try_into().ok()?) as usize;
    serde_json::from_slice(glb.get(20..20 + len)?).ok()
}

/// The BIN chunk of a `.glb`.
pub fn bin_chunk(glb: &[u8]) -> Option<&[u8]> {
    let json_len = u32::from_le_bytes(glb.get(12..16)?.try_into().ok()?) as usize;
    let at = 20 + json_len;
    let len = u32::from_le_bytes(glb.get(at..at + 4)?.try_into().ok()?) as usize;
    if glb.get(at + 4..at + 8)? != 0x004E_4942u32.to_le_bytes() {
        return None;
    }
    glb.get(at + 8..at + 8 + len)
}

/// Translation, rotation, scale.
pub type Trs = (Vec3, Quat, Vec3);

/// A transform that is translation · rotation · scale, taken apart.
///
/// Mirrors and shears are not, and return `None`: `EXT_mesh_gpu_instancing`
/// has nowhere to put them.
pub fn decompose(m: &Mat4) -> Option<Trs> {
    let cols = [m.x_axis.truncate(), m.y_axis.truncate(), m.z_axis.truncate()];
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
    Some((m.w_axis.truncate(), Quat::from_mat3(&rot).normalize(), scale))
}

/// Whether a node can carry `m` as its `matrix`: glTF wants a matrix that
/// decomposes into translation, rotation and scale — a mirror is a negative
/// scale and allowed, a shear is not.
pub fn is_trs_with_mirror(m: &Mat4) -> bool {
    let mut flipped = *m;
    if Mat3::from_mat4(*m).determinant() < 0.0 {
        flipped.x_axis = -flipped.x_axis;
    }
    decompose(&flipped).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mirrors_go_on_matrix_nodes_and_rotations_do_not() {
        assert!(decompose(&Mat4::from_rotation_y(0.7)).is_some());
        assert!(decompose(&Mat4::from_scale(Vec3::new(-1., 1., 1.))).is_none());
        assert!(is_trs_with_mirror(&Mat4::from_scale(Vec3::new(-1., 1., 1.))));
        let shear = Mat4::from_cols_array(&[1., 0., 0., 0., 0.5, 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.]);
        assert!(decompose(&shear).is_none());
        assert!(!is_trs_with_mirror(&shear));
    }

    #[test]
    fn the_container_frames_both_chunks_on_four_bytes() {
        let mut buf = Buffer::default();
        buf.floats(&[0., 1., 2.], "VEC3", 1, Some(ARRAY_BUFFER), true);
        buf.indices(&[0, 0, 0], 1);
        buf.pad();
        let doc = json!({ "asset": { "version": "2.0" }, "buffers": [{ "byteLength": buf.bytes.len() }] });
        let glb = container(&doc, &buf.bytes);
        assert_eq!(u32::from_le_bytes(glb[8..12].try_into().unwrap()) as usize, glb.len());
        assert_eq!(json_chunk(&glb).unwrap(), doc);
        assert_eq!(bin_chunk(&glb).unwrap(), &buf.bytes[..]);
        assert_eq!(buf.accessors[0]["min"], json!([0.0, 1.0, 2.0]));
        assert_eq!(buf.accessors[1]["componentType"], json!(5123));
    }
}
