//! A mark on top of every stud: a ring with an L in it.
//!
//! **Why not the library's own.** The LDraw library ships `stud-logo.dat`
//! and its variants, a stud with the toy maker's logo on it. That is a
//! third party's trademark, and not Litor's to draw on a customer's picture:
//! a photograph of a model would carry someone else's brand. So the mark is
//! this program's own — a thin ring and an L, plain and neutral.
//!
//! **How it is drawn.** Not as geometry of the stud: the part's mesh is one
//! shared buffer for every instance of the part, and swapping `stud.dat` for
//! another primitive would mean remaking every part. The marks are found in
//! the mesh instead, as the flat round caps in the range of triangles the
//! mesh keeps for studs, and a small second buffer of thin triangles, a
//! hair above each cap, is drawn with the part's instances — in the part's
//! own colour pulled a little toward its edge colour, as a printed mark is.
//!
//! Off costs nothing: nothing is built until the first frame that draws a
//! mark, and a frame that does not draws no more than it did.

use std::collections::HashMap;

use glam::Vec3;

use super::{GpuVertex, fill_mapped, paint, snorm16};

/// A stud's cap is a disc about this wide, LDU. Anything round and flat in
/// the stud range outside these is not a stud.
const RADIUS: std::ops::RangeInclusive<f32> = 2.5..=7.0;
/// How far above the cap the mark floats, LDU: enough to settle the depth
/// test, far less than anything can see.
const LIFT: f32 = 0.15;
/// How far toward the edge colour the mark is drawn, 0..1.
const STRENGTH: f32 = 0.38;
/// Segments of the ring.
const SEGMENTS: usize = 24;
/// The ring, as a fraction of the cap's radius.
const RING: (f32, f32) = (0.64, 0.78);
/// The L, as rectangles `(x0, y0, x1, y1)` in fractions of the cap's radius.
const L: [(f32, f32, f32, f32); 2] = [(-0.28, -0.34, -0.14, 0.34), (-0.28, -0.34, 0.30, -0.20)];

/// The marks of one part, on the GPU.
pub(crate) struct Marks {
    pub vertices: wgpu::Buffer,
    pub indices: wgpu::Buffer,
    pub count: u32,
}

/// One round flat cap of a stud: where, which way it faces, how wide.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Cap {
    pub centre: Vec3,
    pub normal: Vec3,
    pub radius: f32,
}

/// A position as a hashable key, to 1/100 LDU: the vertices of a cap are
/// shared between its triangles only by being at the same place.
fn key(p: Vec3) -> [i32; 3] {
    [(p.x * 100.0).round() as i32, (p.y * 100.0).round() as i32, (p.z * 100.0).round() as i32]
}

fn find(parent: &mut [usize], mut i: usize) -> usize {
    while parent[i] != i {
        parent[i] = parent[parent[i]];
        i = parent[i];
    }
    i
}

/// The stud caps of a mesh: the flat, whole, round faces among the
/// triangles it keeps for studs.
pub(crate) fn caps(mesh: &litor_parts::Mesh) -> Vec<Cap> {
    let (from, to) = (mesh.lod_indices[2] as usize, mesh.lod_indices[1] as usize);
    if from >= to || to > mesh.indices.len() {
        return Vec::new();
    }
    let position = |i: u32| Vec3::from(mesh.vertices[i as usize].position);
    let normal = |i: u32| Vec3::from(mesh.vertices[i as usize].normal);

    // Flat triangles: the three vertex normals are the face's own.
    struct Tri {
        corner: [Vec3; 3],
        normal: Vec3,
        area: f32,
    }
    let mut tris = Vec::new();
    for t in mesh.indices[from..to].chunks_exact(3) {
        let [a, b, c] = [position(t[0]), position(t[1]), position(t[2])];
        let cross = (b - a).cross(c - a);
        let area = cross.length() * 0.5;
        let Some(face) = cross.try_normalize() else { continue };
        if t.iter().any(|&i| normal(i).dot(face) < 0.99) {
            continue;
        }
        tris.push(Tri { corner: [a, b, c], normal: face, area });
    }

    // Triangles of one plane that touch are one face: union them.
    let mut parent: Vec<usize> = (0..tris.len()).collect();
    let mut at: HashMap<([i32; 3], i32, [i32; 3]), usize> = HashMap::new();
    for (i, tri) in tris.iter().enumerate() {
        let plane = (
            [(tri.normal.x * 100.0).round() as i32, (tri.normal.y * 100.0).round() as i32, (tri.normal.z * 100.0).round() as i32],
            (tri.normal.dot(tri.corner[0]) * 20.0).round() as i32,
        );
        for corner in tri.corner {
            let k = (plane.0, plane.1, key(corner));
            match at.get(&k) {
                Some(&j) => {
                    let (a, b) = (find(&mut parent, i), find(&mut parent, j));
                    parent[a] = b;
                }
                None => {
                    at.insert(k, i);
                }
            }
        }
    }
    let mut faces: HashMap<usize, Vec<usize>> = HashMap::new();
    for i in 0..tris.len() {
        let root = find(&mut parent, i);
        faces.entry(root).or_default().push(i);
    }

    let mut out = Vec::new();
    for members in faces.into_values() {
        if members.len() < 6 {
            continue;
        }
        // Ordered: a sum of floats in a hash map's order is not the same twice.
        let mut points: std::collections::BTreeMap<[i32; 3], Vec3> = std::collections::BTreeMap::new();
        let mut area = 0.0;
        let mut facing = Vec3::ZERO;
        for &m in &members {
            area += tris[m].area;
            facing += tris[m].normal;
            for p in tris[m].corner {
                points.insert(key(p), p);
            }
        }
        let centre = points.values().copied().sum::<Vec3>() / points.len() as f32;
        let radius = points.values().map(|p| p.distance(centre)).fold(0.0, f32::max);
        // Whole and round: it fills the circle it spans, which a ring, a
        // square or a half disc does not.
        if !RADIUS.contains(&radius) || area < 0.8 * std::f32::consts::PI * radius * radius {
            continue;
        }
        let Some(normal) = facing.try_normalize() else { continue };
        out.push(Cap { centre, normal, radius });
    }
    // The order of a hash map is not one: a mesh made twice must give the
    // same buffer twice.
    out.sort_by(|a, b| key(a.centre).cmp(&key(b.centre)));
    out
}

/// The triangles of the mark on one cap, appended.
fn mark(cap: Cap, vertices: &mut Vec<GpuVertex>, indices: &mut Vec<u32>) {
    // An axis across the cap that does not turn with the part's other
    // faces: the part's own X where the cap allows it, else its Z.
    let pick = if cap.normal.x.abs() < 0.9 { Vec3::X } else { Vec3::Z };
    let u = (pick - cap.normal * pick.dot(cap.normal)).normalize();
    let v = cap.normal.cross(u);
    let origin = cap.centre + cap.normal * LIFT;
    let n = cap.normal;
    let normal = [snorm16(n.x), snorm16(n.y), snorm16(n.z), paint::EDGE];
    let paint = [(STRENGTH * 255.0).round() as u8, 0, 0, 255];
    let at = |x: f32, y: f32| origin + (u * x + v * y) * cap.radius;
    let mut vertex = |p: Vec3| -> u32 {
        vertices.push(GpuVertex { position: p.to_array(), normal, paint });
        (vertices.len() - 1) as u32
    };

    for i in 0..SEGMENTS {
        let (a, b) = (i as f32 / SEGMENTS as f32, (i + 1) as f32 / SEGMENTS as f32);
        let (sa, ca) = (a * std::f32::consts::TAU).sin_cos();
        let (sb, cb) = (b * std::f32::consts::TAU).sin_cos();
        let q = [
            vertex(at(ca * RING.0, sa * RING.0)),
            vertex(at(ca * RING.1, sa * RING.1)),
            vertex(at(cb * RING.1, sb * RING.1)),
            vertex(at(cb * RING.0, sb * RING.0)),
        ];
        indices.extend([q[0], q[1], q[2], q[0], q[2], q[3]]);
    }
    for (x0, y0, x1, y1) in L {
        let q = [vertex(at(x0, y0)), vertex(at(x1, y0)), vertex(at(x1, y1)), vertex(at(x0, y1))];
        indices.extend([q[0], q[1], q[2], q[0], q[2], q[3]]);
    }
}

/// Every mark of a mesh, as vertices and triangle indices; empty for a part
/// with no studs to mark.
pub(crate) fn build(mesh: &litor_parts::Mesh) -> (Vec<GpuVertex>, Vec<u32>) {
    let (mut vertices, mut indices) = (Vec::new(), Vec::new());
    for cap in caps(mesh) {
        mark(cap, &mut vertices, &mut indices);
    }
    (vertices, indices)
}

/// Put a mesh's marks on the GPU; `None` when there are none to draw.
pub(crate) fn upload(device: &wgpu::Device, mesh: &litor_parts::Mesh) -> Option<Marks> {
    let (vertices, indices) = build(mesh);
    if indices.is_empty() {
        return None;
    }
    let vbuf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("litor.part.marks.vertices"),
        size: (vertices.len() * std::mem::size_of::<GpuVertex>()) as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: true,
    });
    fill_mapped(&vbuf, bytemuck::cast_slice(&vertices));
    let ibuf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("litor.part.marks.indices"),
        size: (indices.len() * 4) as u64,
        usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: true,
    });
    fill_mapped(&ibuf, bytemuck::cast_slice(&indices));
    Some(Marks { vertices: vbuf, indices: ibuf, count: indices.len() as u32 })
}

#[cfg(test)]
mod tests {
    use super::*;
    use litor_parts::Mesh;
    use litor_parts::geometry::Vertex;

    /// A stud: a 16-sided disc, `radius` wide, at height `y`, facing up
    /// (-Y, as LDraw has it), as the only thing in the stud range.
    fn stud(radius: f32, y: f32) -> Mesh {
        let n = [0.0, -1.0, 0.0];
        let mut vertices = vec![Vertex { position: [0.0, y, 0.0], normal: n }];
        for i in 0..16 {
            let a = i as f32 / 16.0 * std::f32::consts::TAU;
            vertices.push(Vertex { position: [a.cos() * radius, y, a.sin() * radius], normal: n });
        }
        let mut indices = Vec::new();
        for i in 0..16u32 {
            indices.extend([0, 1 + i, 1 + (i + 1) % 16]);
        }
        let mut mesh = Mesh::from_triangles(vertices, indices);
        mesh.lod_indices = [48, 48, 0];
        mesh
    }

    #[test]
    fn a_stud_cap_is_found_and_marked() {
        let mesh = stud(6.0, -4.0);
        let found = caps(&mesh);
        assert_eq!(found.len(), 1);
        assert!((found[0].radius - 6.0).abs() < 1e-3);
        assert!(found[0].centre.distance(Vec3::new(0.0, -4.0, 0.0)) < 1e-3);
        assert!(found[0].normal.distance(-Vec3::Y) < 1e-3);

        let (vertices, indices) = build(&mesh);
        // 24 quads of ring and two of L, two triangles each.
        assert_eq!(indices.len(), (SEGMENTS + 2) * 6);
        assert!(indices.iter().all(|&i| (i as usize) < vertices.len()));
        // Above the cap by a hair, and inside it.
        for v in &vertices {
            assert!((v.position[1] - (-4.0 - LIFT)).abs() < 1e-3, "{v:?}");
            assert!(Vec3::from(v.position).with_y(0.0).length() < 6.0);
            assert_eq!(v.normal[3], paint::EDGE);
        }
    }

    #[test]
    fn what_is_not_a_stud_cap_is_left_alone() {
        // Nothing in the stud range: the body's discs are not studs.
        let mut body = stud(6.0, -4.0);
        body.lod_indices = [48, 48, 48];
        assert!(caps(&body).is_empty());
        // Too wide, too narrow.
        assert!(caps(&stud(12.0, 0.0)).is_empty());
        assert!(caps(&stud(1.0, 0.0)).is_empty());
        // A square is flat and in the range, but not round.
        let n = [0.0, -1.0, 0.0];
        let v = |x: f32, z: f32| Vertex { position: [x, 0.0, z], normal: n };
        let vertices = vec![v(-4.0, -4.0), v(4.0, -4.0), v(4.0, 4.0), v(-4.0, 4.0), v(0.0, 0.0), v(0.0, -4.0), v(4.0, 0.0), v(0.0, 4.0), v(-4.0, 0.0)];
        let mut square = Mesh::from_triangles(vertices, vec![4, 5, 6, 4, 6, 7, 4, 7, 8, 4, 8, 5, 5, 1, 6, 6, 2, 7]);
        square.lod_indices = [18, 18, 0];
        assert!(caps(&square).is_empty());
    }

    #[test]
    fn the_marks_are_the_same_every_time() {
        let mut two = stud(6.0, -4.0);
        let first = two.vertices.len() as u32;
        let other = stud(6.0, -4.0);
        two.vertices.extend(other.vertices.iter().map(|v| Vertex { position: [v.position[0] + 20.0, v.position[1], v.position[2]], normal: v.normal }));
        two.indices.extend(other.indices.iter().map(|i| i + first));
        two.lod_indices = [96, 96, 0];
        assert_eq!(caps(&two).len(), 2);
        assert_eq!(caps(&two), caps(&two));
    }
}
