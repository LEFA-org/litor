//! Normal generation.
//!
//! LDraw files carry no normals — only positions and winding. Generating them
//! by **crease angle** is what makes a stud read as a cylinder while a brick's
//! corner stays sharp: faces that meet gently share a normal, faces that meet
//! at an edge do not. It is the same smoothing done by hand for the procedural
//! studs, generalised so it holds for 24,000 parts.

use glam::Vec3;

use crate::{Detail, RawMesh};

/// Faces meeting at less than this angle are smoothed together.
///
/// A 16-segment cylinder turns 22.5° per facet, so the threshold has to clear
/// that; a box corner turns 90° and must not be smoothed. Anything in the
/// 30–60° band separates the two, and 40° leaves margin on both sides.
pub const DEFAULT_CREASE_DEGREES: f32 = 40.0;

/// Positions are snapped to this fraction of an LDU before being matched, so
/// that vertices meant to coincide actually do despite float drift.
const WELD_PRECISION: f32 = 64.0;

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Vertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
}

#[derive(Debug, Clone, Default)]
pub struct Mesh {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    /// LDraw colour code per triangle.
    pub face_colors: Vec<u16>,
    /// Detail level per triangle, for level-of-detail selection.
    pub detail: Vec<Detail>,
    /// The texture per triangle, as [`RawMesh::face_textures`] has it.
    /// Empty when nothing is textured.
    pub face_textures: Vec<u32>,
    /// Where on its texture's image each vertex falls; zero for a vertex
    /// of a face with no texture. Empty when nothing is textured.
    pub uvs: Vec<[f32; 2]>,
    /// The textures, as [`RawMesh::textures`].
    pub textures: Vec<crate::PlacedTexMap>,
    /// As [`RawMesh::missing_textures`].
    pub missing_textures: Vec<String>,
}

impl Mesh {
    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }

    pub fn is_empty(&self) -> bool {
        self.indices.is_empty()
    }

    /// Axis-aligned bounds, or `None` for an empty mesh.
    pub fn bounds(&self) -> Option<(Vec3, Vec3)> {
        let mut iter = self.vertices.iter().map(|v| Vec3::from(v.position));
        let first = iter.next()?;
        Some(iter.fold((first, first), |(lo, hi), p| (lo.min(p), hi.max(p))))
    }
}

fn weld_key(p: Vec3) -> [i64; 3] {
    [
        (p.x * WELD_PRECISION).round() as i64,
        (p.y * WELD_PRECISION).round() as i64,
        (p.z * WELD_PRECISION).round() as i64,
    ]
}

/// Build a mesh with crease-smoothed normals.
///
/// Faces the resolver flagged as double-sided are emitted twice, the second
/// time reversed, because the renderer culls back faces.
pub fn build(raw: &RawMesh, crease_degrees: f32) -> Mesh {
    let cos_crease = crease_degrees.to_radians().cos();
    let triangles = raw.triangle_count();

    // Face normals, unnormalised so that area weights the average.
    let mut weighted = Vec::with_capacity(triangles);
    let mut unit = Vec::with_capacity(triangles);
    for t in 0..triangles {
        let p = corners(raw, t);
        let n = (p[1] - p[0]).cross(p[2] - p[0]);
        weighted.push(n);
        unit.push(n.try_normalize().unwrap_or(Vec3::Y));
    }

    // Which faces touch each welded position.
    let mut adjacency: std::collections::HashMap<[i64; 3], Vec<usize>> =
        std::collections::HashMap::new();
    for (t, face) in weighted.iter().enumerate() {
        if face.length_squared() <= f32::EPSILON {
            continue; // a degenerate face has no direction to contribute
        }
        for p in corners(raw, t) {
            adjacency.entry(weld_key(p)).or_default().push(t);
        }
    }

    let mut mesh = Mesh {
        textures: raw.textures.clone(),
        missing_textures: raw.missing_textures.clone(),
        ..Mesh::default()
    };
    // A point of the mesh measured against a projection is taken back into
    // the frame the projection was written in.
    let back: Vec<glam::Mat4> = raw.textures.iter().map(|t| t.frame.inverse()).collect();
    let textured = !raw.textures.is_empty();
    for t in 0..triangles {
        if weighted[t].length_squared() <= f32::EPSILON {
            continue;
        }
        let p = corners(raw, t);
        let face = unit[t];

        let mut normals = [Vec3::ZERO; 3];
        for (i, corner) in p.iter().enumerate() {
            let mut sum = Vec3::ZERO;
            if let Some(neighbours) = adjacency.get(&weld_key(*corner)) {
                for &other in neighbours {
                    // Only neighbours on the same side of a crease.
                    if unit[other].dot(face) >= cos_crease {
                        sum += weighted[other];
                    }
                }
            }
            normals[i] = sum.try_normalize().unwrap_or(face);
        }

        let base = mesh.vertices.len() as u32;
        for i in 0..3 {
            mesh.vertices.push(Vertex {
                position: p[i].to_array(),
                normal: normals[i].to_array(),
            });
        }
        mesh.indices.extend_from_slice(&[base, base + 1, base + 2]);
        mesh.face_colors.push(raw.face_colors[t]);
        mesh.detail.push(raw.detail.get(t).copied().unwrap_or(Detail::Body));
        let texture = raw.face_textures.get(t).copied().unwrap_or(0);
        let uv = match texture.checked_sub(1).map(|i| i as usize) {
            Some(i) if i < back.len() => {
                raw.textures[i].map.triangle(p.map(|c| back[i].transform_point3(c))).map(|c| c.to_array())
            }
            _ => [[0.0; 2]; 3],
        };
        if textured {
            mesh.face_textures.push(texture);
            mesh.uvs.extend_from_slice(&uv);
        }

        if raw.double_sided.get(t).copied().unwrap_or(false) {
            let base = mesh.vertices.len() as u32;
            for i in [0, 2, 1] {
                mesh.vertices.push(Vertex {
                    position: p[i].to_array(),
                    normal: (-normals[i]).to_array(),
                });
            }
            mesh.indices.extend_from_slice(&[base, base + 1, base + 2]);
            mesh.face_colors.push(raw.face_colors[t]);
            mesh.detail.push(raw.detail.get(t).copied().unwrap_or(Detail::Body));
            if textured {
                mesh.face_textures.push(texture);
                mesh.uvs.extend_from_slice(&[uv[0], uv[2], uv[1]]);
            }
        }
    }

    mesh
}

/// Signed volume enclosed by a mesh, in cubic LDU.
///
/// Sums the signed volume of the tetrahedron each triangle forms with the
/// origin, which is exact for any closed, consistently wound surface. LDraw
/// parts model their interior walls, so this measures the *material* volume of
/// a hollow brick rather than its bounding solid — which is what v0.2 §7.3
/// needs to turn geometry into a weight estimate.
///
/// Meaningless for an open surface; [`is_closed`] says whether to trust it.
pub fn volume(mesh: &Mesh) -> f32 {
    let mut total = 0.0;
    for tri in mesh.indices.chunks_exact(3) {
        let p: Vec<Vec3> = tri
            .iter()
            .map(|i| Vec3::from(mesh.vertices[*i as usize].position))
            .collect();
        total += p[0].dot(p[1].cross(p[2])) / 6.0;
    }
    total
}

/// Whether every edge is shared by exactly two triangles.
///
/// An open mesh has no well-defined volume, so this is the precondition for
/// trusting [`volume`].
pub fn is_closed(mesh: &Mesh) -> bool {
    let mut edges: std::collections::HashMap<([i64; 3], [i64; 3]), i32> =
        std::collections::HashMap::new();
    for tri in mesh.indices.chunks_exact(3) {
        let k: Vec<[i64; 3]> = tri
            .iter()
            .map(|i| weld_key(Vec3::from(mesh.vertices[*i as usize].position)))
            .collect();
        for i in 0..3 {
            let (a, b) = (k[i], k[(i + 1) % 3]);
            // Count each undirected edge once, tracking direction balance.
            let (key, delta) = if a < b { ((a, b), 1) } else { ((b, a), -1) };
            *edges.entry(key).or_default() += delta;
        }
    }
    edges.values().all(|balance| *balance == 0)
}

fn corners(raw: &RawMesh, triangle: usize) -> [Vec3; 3] {
    let i = triangle * 3;
    [
        raw.positions[raw.indices[i] as usize],
        raw.positions[raw.indices[i + 1] as usize],
        raw.positions[raw.indices[i + 2] as usize],
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build a raw mesh from triangles given as explicit corner triples.
    fn raw(tris: &[[Vec3; 3]]) -> RawMesh {
        let mut m = RawMesh::default();
        for t in tris {
            let base = m.positions.len() as u32;
            m.positions.extend_from_slice(t);
            m.indices.extend_from_slice(&[base, base + 1, base + 2]);
            m.face_colors.push(16);
            m.double_sided.push(false);
            m.detail.push(Detail::Body);
        }
        m
    }

    fn v(x: f32, y: f32, z: f32) -> Vec3 {
        Vec3::new(x, y, z)
    }

    /// Two triangles meeting at 90°, sharing the edge along X at the origin.
    fn right_angle() -> RawMesh {
        raw(&[
            // Flat, facing +Y.
            [v(0.0, 0.0, 0.0), v(1.0, 0.0, 0.0), v(0.0, 0.0, -1.0)],
            // Vertical, facing +Z.
            [v(0.0, 0.0, 0.0), v(0.0, 1.0, 0.0), v(1.0, 0.0, 0.0)],
        ])
    }

    /// A fan approximating a cylinder: consecutive facets turn by `step`.
    fn fan(segments: usize) -> RawMesh {
        let mut tris = Vec::new();
        let step = std::f32::consts::TAU / segments as f32;
        for i in 0..segments {
            let (a, b) = (i as f32 * step, (i + 1) as f32 * step);
            let p0 = v(a.cos(), 0.0, -a.sin());
            let p1 = v(b.cos(), 0.0, -b.sin());
            tris.push([p0, p1, v(b.cos(), 1.0, -b.sin())]);
            tris.push([p0, v(b.cos(), 1.0, -b.sin()), v(a.cos(), 1.0, -a.sin())]);
        }
        raw(&tris)
    }

    #[test]
    fn a_sharp_corner_is_not_smoothed() {
        let mesh = build(&right_angle(), DEFAULT_CREASE_DEGREES);
        assert_eq!(mesh.triangle_count(), 2);
        // Each face keeps its own normal at the shared edge.
        let flat = Vec3::from(mesh.vertices[0].normal);
        let upright = Vec3::from(mesh.vertices[3].normal);
        assert!(flat.dot(Vec3::Y).abs() > 0.99, "flat face should stay flat");
        assert!(upright.dot(Vec3::Z).abs() > 0.99, "upright face should stay upright");
    }

    #[test]
    fn a_gentle_cylinder_seam_is_smoothed() {
        // 24 segments turn 15° each — well inside the crease threshold.
        let mesh = build(&fan(24), DEFAULT_CREASE_DEGREES);
        for vert in &mesh.vertices {
            let p = Vec3::from(vert.position);
            let radial = v(p.x, 0.0, p.z).normalize();
            let n = Vec3::from(vert.normal);
            assert!(
                n.dot(radial) > 0.99,
                "wall normal should point out from the axis, got {n} at {p}"
            );
        }
    }

    #[test]
    fn a_coarse_fan_past_the_crease_angle_stays_faceted() {
        // 6 segments turn 60°, beyond the 40° threshold, so facets survive.
        let mesh = build(&fan(6), DEFAULT_CREASE_DEGREES);
        let smoothed = mesh
            .vertices
            .iter()
            .filter(|vert| {
                let p = Vec3::from(vert.position);
                let radial = v(p.x, 0.0, p.z).normalize();
                Vec3::from(vert.normal).dot(radial) > 0.999
            })
            .count();
        assert!(
            smoothed < mesh.vertices.len(),
            "a 60 degree crease must not be smoothed away"
        );
    }

    #[test]
    fn normals_are_unit_length_and_agree_with_winding() {
        for mesh in [
            build(&right_angle(), DEFAULT_CREASE_DEGREES),
            build(&fan(24), DEFAULT_CREASE_DEGREES),
        ] {
            for tri in mesh.indices.chunks_exact(3) {
                let p: Vec<Vec3> = tri
                    .iter()
                    .map(|i| Vec3::from(mesh.vertices[*i as usize].position))
                    .collect();
                let geometric = (p[1] - p[0]).cross(p[2] - p[0]).normalize();
                for i in tri {
                    let n = Vec3::from(mesh.vertices[*i as usize].normal);
                    assert!((n.length() - 1.0).abs() < 1e-3, "normal not unit: {n}");
                    assert!(
                        n.dot(geometric) > 0.5,
                        "normal disagrees with winding (cos = {})",
                        n.dot(geometric)
                    );
                }
            }
        }
    }

    #[test]
    fn degenerate_triangles_are_dropped() {
        let m = raw(&[[v(0.0, 0.0, 0.0), v(1.0, 0.0, 0.0), v(2.0, 0.0, 0.0)]]);
        assert_eq!(build(&m, DEFAULT_CREASE_DEGREES).triangle_count(), 0);
    }

    #[test]
    fn double_sided_faces_are_emitted_both_ways() {
        let mut m = raw(&[[v(0.0, 0.0, 0.0), v(1.0, 0.0, 0.0), v(0.0, 0.0, -1.0)]]);
        m.double_sided = vec![true];
        let mesh = build(&m, DEFAULT_CREASE_DEGREES);
        assert_eq!(mesh.triangle_count(), 2);
        assert_eq!(mesh.face_colors.len(), 2);

        let front = Vec3::from(mesh.vertices[0].normal);
        let back = Vec3::from(mesh.vertices[3].normal);
        assert!(front.dot(back) < -0.99, "the copy must face the other way");
    }

    /// Six quads wound outward: a unit cube from (0,0,0) to (1,1,1).
    fn unit_cube() -> Mesh {
        let mut m = RawMesh::default();
        let quad = |m: &mut RawMesh, a: Vec3, b: Vec3, c: Vec3, d: Vec3| {
            for t in [[a, b, c], [a, c, d]] {
                let base = m.positions.len() as u32;
                m.positions.extend_from_slice(&t);
                m.indices.extend_from_slice(&[base, base + 1, base + 2]);
                m.face_colors.push(16);
                m.double_sided.push(false);
            }
        };
        let (o, i) = (0.0f32, 1.0f32);
        quad(&mut m, v(o, i, i), v(i, i, i), v(i, i, o), v(o, i, o)); // +Y
        quad(&mut m, v(o, o, o), v(i, o, o), v(i, o, i), v(o, o, i)); // -Y
        quad(&mut m, v(o, o, i), v(i, o, i), v(i, i, i), v(o, i, i)); // +Z
        quad(&mut m, v(i, o, o), v(o, o, o), v(o, i, o), v(i, i, o)); // -Z
        quad(&mut m, v(i, o, i), v(i, o, o), v(i, i, o), v(i, i, i)); // +X
        quad(&mut m, v(o, o, o), v(o, o, i), v(o, i, i), v(o, i, o)); // -X
        build(&m, DEFAULT_CREASE_DEGREES)
    }

    #[test]
    fn a_unit_cube_has_unit_volume() {
        let cube = unit_cube();
        assert!(is_closed(&cube), "the cube should be watertight");
        assert!((volume(&cube) - 1.0).abs() < 1e-4, "got {}", volume(&cube));
    }

    #[test]
    fn volume_is_independent_of_where_the_mesh_sits() {
        // The tetrahedron sum is taken about the origin, so a translated mesh
        // must still measure the same.
        let mut shifted = unit_cube();
        for vert in &mut shifted.vertices {
            vert.position[0] += 100.0;
            vert.position[1] -= 37.5;
        }
        assert!((volume(&shifted) - 1.0).abs() < 1e-3, "got {}", volume(&shifted));
    }

    #[test]
    fn an_open_surface_is_not_closed() {
        assert!(!is_closed(&build(&right_angle(), DEFAULT_CREASE_DEGREES)));
    }

    #[test]
    fn bounds_cover_every_vertex() {
        let mesh = build(&fan(12), DEFAULT_CREASE_DEGREES);
        let (lo, hi) = mesh.bounds().expect("not empty");
        assert!(lo.y <= 0.0 && hi.y >= 1.0);
        for vert in &mesh.vertices {
            let p = Vec3::from(vert.position);
            assert!(p.cmpge(lo).all() && p.cmple(hi).all());
        }
    }
}
