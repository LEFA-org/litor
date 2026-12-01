//! Procedural part geometry.
//!
//! A placeholder for the LDraw mesh loader (v0.2 §7). It builds the body box
//! plus top studs in LDU — deliberately simple, because the point of the
//! prototype is the *pipeline* (one mesh per part, many instances), not the
//! fidelity of any single brick.
//!
//! Flat faces get one normal per face; the stud wall gets per-vertex radial
//! normals so it shades as a cylinder rather than as a run of facets.

use litor_model::{LDU_PER_PLATE, LDU_PER_STUD};

use crate::PartDef;

/// Stud radius in LDU (nominal LEGO stud is 12 LDU across).
const STUD_RADIUS: f32 = 6.0;
/// Stud height in LDU.
pub(crate) const STUD_HEIGHT: f32 = 4.0;
/// Segments per stud cylinder.
///
/// This is LOD0 and it dominates the triangle budget: each segment costs three
/// triangles, so a 2x4 brick is `12 + 8 * 3 * SEGMENTS` triangles — 492 here
/// against 12 for its body box. Instancing shares the *mesh* across parts but
/// not the rasterisation, so at the 50,000-part target of v0.2 §17 this is
/// exactly what the LOD chain of §11.3 exists to shed.
const STUD_SEGMENTS: usize = 20;
/// Shrink each body box by this much per side so neighbouring parts show a
/// seam instead of z-fighting.
const SEAM: f32 = 0.35;

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Vertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
}

/// How many levels of detail a mesh carries. See [`Mesh::lod_indices`].
pub const LOD_LEVELS: usize = 3;

/// LDraw's code for "the colour the part is placed in".
pub const MAIN_COLOUR: u16 = 16;
/// LDraw's code for "the edge colour of the colour the part is placed in".
pub const EDGE_COLOUR: u16 = 24;

#[derive(Debug, Clone, Default)]
pub struct Mesh {
    pub vertices: Vec<Vertex>,
    /// Triangle indices, ordered **body, then studs, then interior**.
    pub indices: Vec<u32>,
    /// Hard edges as endpoint pairs, in the same order.
    ///
    /// Real parts meet with no gap, so without an outline two adjacent bricks
    /// render as one solid block. LDraw files ship these as line type 2; the
    /// procedural meshes generate their own to match.
    pub edges: Vec<[[f32; 3]; 2]>,
    /// The LDraw colour code of each vertex's face, for a part whose faces
    /// are not all its own colour — a printed minifig head, a printed tile.
    ///
    /// **Empty** when every face takes the colour the part is placed in
    /// (code 16), which is nearly every part: a plain brick carries nothing
    /// extra. Otherwise one code per vertex, [`MAIN_COLOUR`] for the part's
    /// own colour, [`EDGE_COLOUR`] for its edge colour, any other for that
    /// fixed colour.
    pub vertex_colors: Vec<u16>,
    /// Where on its texture's image each vertex falls, for a part with a
    /// `!TEXMAP` whose image was read; **empty** for every other part.
    pub uvs: Vec<[f32; 2]>,
    /// The faces an image is laid on: runs of [`Mesh::indices`] inside the
    /// body, one per image, drawn with it over the colour of the face. Empty
    /// for a part with no texture.
    pub textures: Vec<MeshTexture>,
    /// Images a texture of the part names that are not drawn, and why: its
    /// faces are drawn in their own colour instead (or, when the image was
    /// not found at all, the part's plain stand-in for the texture is).
    pub missing_textures: Vec<(String, crate::texture::TextureError)>,

    /// How many indices to draw at each level of detail, 0 being full.
    ///
    /// Because the geometry is ordered coarsest-first, a level of detail is
    /// just a **shorter draw over the same buffer** — no second mesh, no extra
    /// upload, no memory. Level 1 drops the underside tubes, which are never
    /// visible anyway; level 2 also drops the studs, which is most of the
    /// triangles in a brick.
    pub lod_indices: [u32; LOD_LEVELS],
    /// The same, for the outline buffer.
    pub lod_edges: [u32; LOD_LEVELS],
    /// The box the geometry actually occupies, in part space.
    ///
    /// Deliberately not the same as the part's [`GridSize`] extent, which is
    /// its *footprint*: a brick's studs stand above it, and "Brick 2 x 4 with
    /// Studs on Side" is two studs deep by name and wider than that in fact.
    /// Anything asking where the geometry is — ray picking, above all — has to
    /// ask the geometry.
    pub(crate) bounds: ([f32; 3], [f32; 3]),
}

/// One image laid on a run of a mesh's faces. See [`Mesh::textures`].
#[derive(Debug, Clone)]
pub struct MeshTexture {
    pub image: std::sync::Arc<crate::texture::TextureImage>,
    /// The run, in indices: `first .. first + count` of [`Mesh::indices`].
    pub first: u32,
    pub count: u32,
}

impl Mesh {
    /// Build a mesh from triangles, measuring its bounds.
    ///
    /// The bounds are not a field anyone fills in by hand, because a mesh whose
    /// recorded box does not contain its geometry is worse than one with no box
    /// at all — ray picking narrows on it and silently stops finding the part.
    pub fn from_triangles(vertices: Vec<Vertex>, indices: Vec<u32>) -> Self {
        let mut mesh = Self { vertices, indices, ..Self::default() };
        mesh.measure();
        mesh
    }

    /// The box the geometry occupies, in part space. Empty meshes give a point.
    pub fn bounds(&self) -> ([f32; 3], [f32; 3]) {
        self.bounds
    }

    /// Record the box the vertices occupy.
    fn measure(&mut self) {
        let (mut lo, mut hi) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
        for vertex in &self.vertices {
            for axis in 0..3 {
                lo[axis] = lo[axis].min(vertex.position[axis]);
                hi[axis] = hi[axis].max(vertex.position[axis]);
            }
        }
        self.bounds = if self.vertices.is_empty() { ([0.0; 3], [0.0; 3]) } else { (lo, hi) };
    }

    /// Whether any face is painted other than in the part's own colour.
    pub fn is_printed(&self) -> bool {
        !self.vertex_colors.is_empty()
    }

    /// Whether an image is laid on any face.
    pub fn is_textured(&self) -> bool {
        !self.textures.is_empty()
    }

    /// The indices the textured faces take up, or an empty range at the end
    /// of the body for a part with none: every textured face is in it, and
    /// nothing else is.
    pub fn textured_span(&self) -> std::ops::Range<u32> {
        match (self.textures.first(), self.textures.last()) {
            (Some(first), Some(last)) => first.first..last.first + last.count,
            _ => self.lod_indices[LOD_LEVELS - 1]..self.lod_indices[LOD_LEVELS - 1],
        }
    }

    /// Index count for a level of detail, clamped to what exists.
    pub fn indices_for(&self, lod: usize) -> u32 {
        self.lod_indices[lod.min(LOD_LEVELS - 1)]
    }

    /// Edge vertex count for a level of detail.
    pub fn edge_vertices_for(&self, lod: usize) -> u32 {
        self.lod_edges[lod.min(LOD_LEVELS - 1)] * 2
    }

    /// Record the level-of-detail boundaries once the geometry is complete.
    ///
    /// `body` and `stud` are counts of *triangles* and *edges* respectively in
    /// the order they were emitted.
    pub(crate) fn seal_lods(&mut self, body_triangles: usize, stud_triangles: usize, body_edges: usize, stud_edges: usize) {
        self.measure();

        let total = self.indices.len() as u32;
        let body = (body_triangles * 3) as u32;
        let with_studs = ((body_triangles + stud_triangles) * 3) as u32;
        self.lod_indices = [total, with_studs.min(total), body.min(total)];

        let edges = self.edges.len() as u32;
        self.lod_edges = [
            edges,
            ((body_edges + stud_edges) as u32).min(edges),
            (body_edges as u32).min(edges),
        ];
    }
}

impl Mesh {
    fn push_edge(&mut self, a: [f32; 3], b: [f32; 3]) {
        self.edges.push([a, b]);
    }

    fn push_edge_loop(&mut self, points: &[[f32; 3]]) {
        for i in 0..points.len() {
            self.push_edge(points[i], points[(i + 1) % points.len()]);
        }
    }
}

impl Mesh {
    fn push_quad(&mut self, a: [f32; 3], b: [f32; 3], c: [f32; 3], d: [f32; 3], normal: [f32; 3]) {
        self.push_quad_with_normals([a, b, c, d], [normal; 4]);
    }

    /// A quad whose corners carry their own normals, so a curved surface can
    /// be shaded smoothly without subdividing it further.
    fn push_quad_with_normals(&mut self, corners: [[f32; 3]; 4], normals: [[f32; 3]; 4]) {
        let base = self.vertices.len() as u32;
        for (position, normal) in corners.into_iter().zip(normals) {
            self.vertices.push(Vertex { position, normal });
        }
        self.indices
            .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }

    /// Axis-aligned box, counter-clockwise when seen from outside.
    fn push_box(&mut self, min: [f32; 3], max: [f32; 3]) {
        let ([x0, y0, z0], [x1, y1, z1]) = (min, max);
        // +Y / -Y
        self.push_quad([x0, y1, z1], [x1, y1, z1], [x1, y1, z0], [x0, y1, z0], [0.0, 1.0, 0.0]);
        self.push_quad([x0, y0, z0], [x1, y0, z0], [x1, y0, z1], [x0, y0, z1], [0.0, -1.0, 0.0]);
        // +Z / -Z
        self.push_quad([x0, y0, z1], [x1, y0, z1], [x1, y1, z1], [x0, y1, z1], [0.0, 0.0, 1.0]);
        self.push_quad([x1, y0, z0], [x0, y0, z0], [x0, y1, z0], [x1, y1, z0], [0.0, 0.0, -1.0]);
        // +X / -X
        self.push_quad([x1, y0, z1], [x1, y0, z0], [x1, y1, z0], [x1, y1, z1], [1.0, 0.0, 0.0]);
        self.push_quad([x0, y0, z0], [x0, y0, z1], [x0, y1, z1], [x0, y1, z0], [-1.0, 0.0, 0.0]);

        // The twelve hard edges of the box.
        let top = [[x0, y1, z0], [x1, y1, z0], [x1, y1, z1], [x0, y1, z1]];
        let bottom = [[x0, y0, z0], [x1, y0, z0], [x1, y0, z1], [x0, y0, z1]];
        self.push_edge_loop(&top);
        self.push_edge_loop(&bottom);
        for i in 0..4 {
            self.push_edge(bottom[i], top[i]);
        }
    }

    /// Capped cylinder standing on `base_y`.
    ///
    /// Note the `-sin` on the Z axis. Seen from +Y, the XZ plane is a
    /// left-handed 2D frame, so sweeping `(cos t, sin t)` with a rising `t`
    /// traces *clockwise* from above and winds every triangle away from the
    /// viewer — which `front_face: Ccw` culling then makes invisible. Negating
    /// Z reverses the sweep and makes both the wall and the cap face outward.
    fn push_stud(&mut self, cx: f32, cz: f32, base_y: f32) {
        let top_y = base_y + STUD_HEIGHT;
        let step = std::f32::consts::TAU / STUD_SEGMENTS as f32;
        let point = |t: f32| {
            let (sin, cos) = t.sin_cos();
            (cx + cos * STUD_RADIUS, cz - sin * STUD_RADIUS)
        };

        // The outward radial direction at angle `t`, already unit length.
        let radial = |t: f32| {
            let (sin, cos) = t.sin_cos();
            [cos, 0.0, -sin]
        };

        for i in 0..STUD_SEGMENTS {
            let (a, b) = (i as f32 * step, (i + 1) as f32 * step);
            let (x0, z0) = point(a);
            let (x1, z1) = point(b);

            // Wall: each corner takes the true radial normal for its own
            // angle, so neighbouring segments agree along the shared edge and
            // the cylinder reads as round instead of faceted.
            let (n0, n1) = (radial(a), radial(b));
            self.push_quad_with_normals(
                [
                    [x0, base_y, z0],
                    [x1, base_y, z1],
                    [x1, top_y, z1],
                    [x0, top_y, z0],
                ],
                [n0, n1, n1, n0],
            );

            // Cap fan.
            let base = self.vertices.len() as u32;
            let n = [0.0, 1.0, 0.0];
            self.vertices.push(Vertex { position: [cx, top_y, cz], normal: n });
            self.vertices.push(Vertex { position: [x0, top_y, z0], normal: n });
            self.vertices.push(Vertex { position: [x1, top_y, z1], normal: n });
            self.indices.extend_from_slice(&[base, base + 1, base + 2]);

            // The rings where the wall meets the brick surface and the cap.
            self.push_edge([x0, base_y, z0], [x1, base_y, z1]);
            self.push_edge([x0, top_y, z0], [x1, top_y, z1]);
        }
    }
}

/// Build the mesh for one catalog entry.
///
/// Local space: centred in X/Z, underside at Y = 0. [`litor_model::PartInstance::model_matrix`]
/// relies on that convention so a quarter turn needs no pivot correction.
pub fn build_part_mesh(def: &PartDef) -> Mesh {
    let mut mesh = Mesh::default();

    let half_w = def.size.w as f32 * LDU_PER_STUD * 0.5;
    let half_d = def.size.d as f32 * LDU_PER_STUD * 0.5;
    let height = def.size.h as f32 * LDU_PER_PLATE;

    // Body first, so that a level of detail is a prefix of the buffer.
    mesh.push_box(
        [-half_w + SEAM, 0.0, -half_d + SEAM],
        [half_w - SEAM, height, half_d - SEAM],
    );
    let body_triangles = mesh.indices.len() / 3;
    let body_edges = mesh.edges.len();

    if def.has_top_studs {
        for ix in 0..def.size.w {
            for iz in 0..def.size.d {
                let cx = -half_w + LDU_PER_STUD * (ix as f32 + 0.5);
                let cz = -half_d + LDU_PER_STUD * (iz as f32 + 0.5);
                mesh.push_stud(cx, cz, height);
            }
        }
    }

    let stud_triangles = mesh.indices.len() / 3 - body_triangles;
    let stud_edges = mesh.edges.len() - body_edges;
    // The procedural parts have no modelled interior, so levels 0 and 1 match.
    mesh.seal_lods(body_triangles, stud_triangles, body_edges, stud_edges);
    mesh
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Catalog, DataGrade};
    use litor_model::GridSize;

    fn def(w: i32, h: i32, d: i32, studs: bool) -> PartDef {
        PartDef {
            designation: "test".into(),
            name: "test".into(),
            category: crate::CategoryId(0),
            size: GridSize::new(w, h, d),
            size_grade: DataGrade::Curated,
            weight_g: 1.0,
            weight_grade: DataGrade::Inferred,
            has_top_studs: studs,
        }
    }

    #[test]
    fn levels_of_detail_are_prefixes_of_the_same_buffer() {
        let mesh = build_part_mesh(&def(2, 3, 2, true));
        // Coarser levels are strictly shorter draws over the same indices.
        assert_eq!(mesh.lod_indices[0], mesh.indices.len() as u32);
        assert!(mesh.lod_indices[1] <= mesh.lod_indices[0]);
        assert!(mesh.lod_indices[2] < mesh.lod_indices[1]);
        // The body box alone is twelve triangles.
        assert_eq!(mesh.lod_indices[2], 12 * 3);
        assert_eq!(mesh.lod_edges[2], 12);
    }

    #[test]
    fn a_part_without_studs_looks_the_same_at_every_level() {
        let mesh = build_part_mesh(&def(2, 1, 2, false));
        assert_eq!(mesh.lod_indices[0], mesh.lod_indices[2]);
        assert_eq!(mesh.lod_edges[0], mesh.lod_edges[2]);
    }

    #[test]
    fn a_box_has_twelve_edges_and_a_stud_adds_two_rings() {
        let plain = build_part_mesh(&def(2, 3, 2, false));
        assert_eq!(plain.edges.len(), 12, "a box outline is twelve segments");

        let studded = build_part_mesh(&def(2, 3, 2, true));
        // Four studs, each contributing two rings of STUD_SEGMENTS segments.
        assert_eq!(studded.edges.len(), 12 + 4 * 2 * STUD_SEGMENTS);
    }

    #[test]
    fn every_edge_has_length() {
        let catalog = Catalog::new();
        for (id, designation, _) in catalog.browse().collect::<Vec<_>>() {
            for [a, b] in &catalog.mesh(id).edges {
                let d = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
                let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
                assert!(len > 1e-4, "{designation} has a zero-length edge");
            }
        }
    }

    #[test]
    fn body_box_fits_inside_the_footprint() {
        let m = build_part_mesh(&def(2, 3, 2, false));
        let half = 2.0 * LDU_PER_STUD * 0.5;
        for v in &m.vertices {
            assert!(v.position[0].abs() <= half, "x out of footprint");
            assert!(v.position[2].abs() <= half, "z out of footprint");
            assert!(v.position[1] >= 0.0, "geometry dips below the underside");
        }
    }

    #[test]
    fn studs_sit_on_top_and_add_geometry() {
        let plain = build_part_mesh(&def(2, 1, 2, false));
        let studded = build_part_mesh(&def(2, 1, 2, true));
        assert!(studded.vertices.len() > plain.vertices.len());

        let top = 1.0 * LDU_PER_PLATE;
        let highest = studded
            .vertices
            .iter()
            .fold(f32::MIN, |acc, v| acc.max(v.position[1]));
        assert!((highest - (top + STUD_HEIGHT)).abs() < 1e-4);
    }

    #[test]
    fn normals_are_unit_length() {
        let catalog = Catalog::new();
        for (id, _, _) in catalog.browse().collect::<Vec<_>>() {
            for v in catalog.mesh(id).vertices.iter() {
                let n = v.normal;
                let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
                assert!((len - 1.0).abs() < 1e-3, "normal length {len}");
            }
        }
    }
}

#[cfg(test)]
mod winding_tests {
    use super::*;
    use crate::Catalog;

    fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
        [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
    }

    fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    }

    fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
        a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
    }

    /// Collect the stud-wall vertices of a part whose single stud is centred
    /// on the origin.
    ///
    /// Selecting on the horizontal normal alone is not enough — the body box's
    /// own side faces are horizontal too — so the radius does the real work.
    fn stud_wall_vertices(mesh: &Mesh) -> Vec<Vertex> {
        mesh.vertices
            .iter()
            .copied()
            .filter(|v| v.normal[1].abs() < 1e-4)
            .filter(|v| {
                let (x, z) = (v.position[0], v.position[2]);
                ((x * x + z * z).sqrt() - STUD_RADIUS).abs() < 1e-3
            })
            .collect()
    }

    fn one_by_one() -> Mesh {
        let catalog = Catalog::new();
        (*catalog.mesh(catalog.find("3005").expect("Brick 1 x 1"))).clone()
    }

    /// The wall normals must be radial and horizontal — that is what makes a
    /// 20-segment cylinder shade as round rather than as twenty flats.
    #[test]
    fn stud_wall_normals_point_straight_out_from_the_axis() {
        let mesh = one_by_one();
        let wall = stud_wall_vertices(&mesh);

        // One quad per segment, four vertices per quad.
        assert_eq!(
            wall.len(),
            STUD_SEGMENTS * 4,
            "expected the whole stud wall and nothing else"
        );

        for v in wall {
            let (x, z) = (v.position[0], v.position[2]);
            let len = (x * x + z * z).sqrt();
            let agreement = (v.normal[0] * x + v.normal[2] * z) / len;
            assert!(agreement > 0.999, "normal is not radial (cos = {agreement:.4})");
        }
    }

    /// Neighbouring wall segments must agree along their shared edge, which is
    /// the actual difference between smooth and faceted shading. With a flat
    /// normal per quad these diverge by a full segment.
    #[test]
    fn adjacent_wall_segments_share_their_edge_normals() {
        let mesh = one_by_one();

        let mut by_position: std::collections::HashMap<[i64; 3], Vec<[f32; 3]>> =
            std::collections::HashMap::new();
        for v in stud_wall_vertices(&mesh) {
            let key = v.position.map(|c| (c as f64 * 1000.0).round() as i64);
            by_position.entry(key).or_default().push(v.normal);
        }

        let shared = by_position.values().filter(|n| n.len() > 1).count();
        assert_eq!(
            shared,
            STUD_SEGMENTS * 2,
            "every ring vertex should be shared by two segments, top and bottom"
        );

        for normals in by_position.values() {
            for n in normals {
                let d = n[0] * normals[0][0] + n[2] * normals[0][2];
                assert!(d > 0.9999, "co-located wall normals diverge (cos = {d:.5})");
            }
        }
    }

    /// A stud must be closed at the top. Regression test: the caps were once
    /// wound clockwise as seen from above and were silently culled, leaving
    /// every stud looking like an open cup.
    #[test]
    fn stud_caps_are_visible_from_above() {
        let catalog = Catalog::new();
        let id = catalog.find("3001").expect("Brick 2 x 4");
        let def = catalog.part(id);
        let mesh = catalog.mesh(id);
        let cap_y = def.height_ldu() + STUD_HEIGHT;

        let caps = mesh
            .indices
            .chunks_exact(3)
            .map(|tri| tri.iter().map(|i| mesh.vertices[*i as usize]).collect::<Vec<_>>())
            .filter(|v| v.iter().all(|vert| (vert.position[1] - cap_y).abs() < 1e-4))
            .filter(|v| {
                let n = cross(
                    sub(v[1].position, v[0].position),
                    sub(v[2].position, v[0].position),
                );
                n[1] > 0.0
            })
            .count();

        // One fan per stud, eight studs on a 2 x 4.
        assert_eq!(caps, STUD_SEGMENTS * 8, "every stud needs a closed, upward-facing cap");
    }

    /// The renderer culls back faces with `front_face: Ccw`, so a triangle
    /// whose winding disagrees with its own normal is invisible from outside.
    #[test]
    fn every_triangle_winds_to_face_its_normal() {
        let catalog = Catalog::new();
        for (id, designation, _) in catalog.browse().collect::<Vec<_>>() {
            let mesh = catalog.mesh(id);
            for (t, tri) in mesh.indices.chunks_exact(3).enumerate() {
                let v: Vec<_> = tri.iter().map(|i| mesh.vertices[*i as usize]).collect();
                let geometric = cross(
                    sub(v[1].position, v[0].position),
                    sub(v[2].position, v[0].position),
                );
                let len = dot(geometric, geometric).sqrt();
                assert!(len > 1e-6, "{designation} triangle {t} is degenerate");

                let stored = v[0].normal;
                let agreement = dot(geometric, stored) / len;
                assert!(
                    agreement > 0.9,
                    "{designation} triangle {t}: winding disagrees with its normal \
                     (cos = {agreement:.3}) — it would be back-face culled"
                );
            }
        }
    }
}
