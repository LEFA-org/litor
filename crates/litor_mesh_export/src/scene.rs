//! The model as triangles, in the frame every export file is written in.
//!
//! **The export frame: millimetres, Y up, right-handed, the model's front
//! facing +Z** — glTF's own convention, and OBJ's. It is LDraw's frame turned
//! half a turn about X (LDraw is right-handed with −Y up and its front facing
//! −Z), so nothing is mirrored: a printed letter reads the right way round and
//! a left wing stays a left wing.
//!
//! Litor's own frame is LDraw's with only Y negated (see
//! `litor_ldraw::LDRAW_TO_LITOR`), which is a mirror. Negating Z as well is
//! what turns that mirror back into a rotation, so every vertex and placement
//! has its Z negated here, and every triangle's winding is reversed to stay
//! counter-clockwise from outside. STL's Z-up frame is a further quarter turn,
//! applied by [`crate::stl`].

use std::collections::{BTreeMap, HashMap};

use glam::{Mat3, Mat4, Vec3};
use litor_model::{PartId, PartInstance};
use litor_parts::Catalog;
use litor_parts::geometry::{EDGE_COLOUR, MAIN_COLOUR};
use litor_parts::palette::Material;

/// One LDraw unit in millimetres: a stud's pitch of 20 LDU is 8 mm.
pub const MM_PER_LDU: f32 = 0.4;

/// What colour a group of a part's faces takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Paint {
    /// The colour the part is placed in (LDraw 16): every face of a plain part.
    Own,
    /// That colour's edge colour (LDraw 24).
    Edge,
    /// A fixed colour, whatever the part is placed in: a print.
    Fixed(u16),
}

/// A mesh's per-vertex colour code as a paint.
pub(crate) fn paint_of(code: u16) -> Paint {
    match code {
        MAIN_COLOUR => Paint::Own,
        EDGE_COLOUR => Paint::Edge,
        code => Paint::Fixed(code),
    }
}

impl Paint {
    /// The colour it comes to on a part placed in `color`.
    pub fn on(self, color: u16) -> Swatch {
        match self {
            Self::Own => Swatch::Code(color),
            Self::Edge => Swatch::EdgeOf(color),
            Self::Fixed(code) => Swatch::Code(code),
        }
    }
}

/// A colour as a file's material.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Swatch {
    Code(u16),
    /// The edge colour of a code, for faces painted in LDraw 24.
    EdgeOf(u16),
}

/// What a material is: the colour resolved against the library's table.
#[derive(Debug, Clone, PartialEq)]
pub struct Look {
    /// `Red`, `Trans-Clear`, `Black edge`.
    pub name: String,
    /// The LDraw code it came from.
    pub code: u16,
    /// sRGB.
    pub rgb: [u8; 3],
    /// 255 is opaque.
    pub alpha: u8,
    pub material: Material,
}

impl Look {
    /// Linear RGBA, for glTF's `baseColorFactor`.
    pub fn linear(&self) -> [f32; 4] {
        let f = |c: u8| {
            let s = c as f32 / 255.0;
            if s <= 0.04045 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
        };
        [f(self.rgb[0]), f(self.rgb[1]), f(self.rgb[2]), self.alpha as f32 / 255.0]
    }

    /// Metallic and roughness for the colour's LDConfig finish: a hint for a
    /// PBR renderer, not a measurement.
    pub fn metallic_roughness(&self) -> (f32, f32) {
        match self.material {
            Material::Chrome => (1.0, 0.05),
            Material::Metal => (0.9, 0.35),
            Material::Pearlescent => (0.4, 0.25),
            Material::Rubber => (0.0, 0.85),
            Material::Fabric => (0.0, 0.9),
            Material::Speckle => (0.3, 0.4),
            Material::Milky => (0.0, 0.4),
            Material::Transparent | Material::Opalescent => (0.0, 0.1),
            Material::Solid
            | Material::Glitter
            | Material::Luminous
            | Material::Fluorescent => (0.0, 0.3),
        }
    }

    /// The finish in one lower-case word, for a material's extras.
    pub fn finish(&self) -> &'static str {
        match self.material {
            Material::Solid => "solid",
            Material::Transparent => "transparent",
            Material::Pearlescent => "pearlescent",
            Material::Chrome => "chrome",
            Material::Metal => "metal",
            Material::Rubber => "rubber",
            Material::Luminous => "luminous",
            Material::Glitter => "glitter",
            Material::Speckle => "speckle",
            Material::Fabric => "fabric",
            Material::Milky => "milky",
            Material::Opalescent => "opalescent",
            Material::Fluorescent => "fluorescent",
        }
    }

    /// A name with nothing a file name or an OBJ statement chokes on:
    /// `4_Red`, `24_Black_edge`.
    pub fn slug(&self) -> String {
        let words: String = self
            .name
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' })
            .collect();
        let words = words.trim_matches('_');
        if words.is_empty() { self.code.to_string() } else { format!("{}_{words}", self.code) }
    }
}

/// A part's geometry in the export frame, millimetres, part space.
#[derive(Debug, Clone, Default)]
pub struct Shape {
    /// The part number, `3001`.
    pub designation: String,
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    /// The triangles by what colours them, each list wound
    /// counter-clockwise from outside. A plain part has one group, `Own`.
    pub groups: Vec<(Paint, Vec<u32>)>,
}

impl Shape {
    pub fn triangles(&self) -> usize {
        self.groups.iter().map(|(_, i)| i.len() / 3).sum()
    }

    /// From a catalog mesh: every triangle at full detail, Z negated and
    /// winding reversed (see the module's note), in millimetres.
    pub fn from_mesh(designation: &str, mesh: &litor_parts::Mesh) -> Self {
        let positions = mesh
            .vertices
            .iter()
            .map(|v| [v.position[0] * MM_PER_LDU, v.position[1] * MM_PER_LDU, -v.position[2] * MM_PER_LDU])
            .collect();
        let normals = mesh.vertices.iter().map(|v| [v.normal[0], v.normal[1], -v.normal[2]]).collect();
        let mut groups: BTreeMap<Paint, Vec<u32>> = BTreeMap::new();
        for tri in mesh.indices.chunks_exact(3) {
            // A face is one colour; its first vertex says which.
            let paint = mesh.vertex_colors.get(tri[0] as usize).map_or(Paint::Own, |c| paint_of(*c));
            groups.entry(paint).or_default().extend_from_slice(&[tri[0], tri[2], tri[1]]);
        }
        Self { designation: designation.to_owned(), positions, normals, groups: groups.into_iter().collect() }
    }
}

/// One part instance placed in the model.
#[derive(Debug, Clone)]
pub struct Placed {
    /// Litor's stable instance id.
    pub id: u64,
    /// Index into [`Scene::shapes`].
    pub shape: usize,
    /// The LDraw colour it is placed in.
    pub color: u16,
    /// Part space to model space, export frame, millimetres.
    pub matrix: Mat4,
}

impl Placed {
    /// Whether the placement is a mirror, which turns winding inside out.
    pub fn is_mirrored(&self) -> bool {
        Mat3::from_mat4(self.matrix).determinant() < 0.0
    }
}

/// What gets written: the parts' shapes once each, the copies placed, and
/// every colour they use.
#[derive(Debug, Clone, Default)]
pub struct Scene {
    /// The model's name: the root node, the comment line.
    pub name: String,
    pub shapes: Vec<Shape>,
    pub placed: Vec<Placed>,
    pub looks: BTreeMap<Swatch, Look>,
    /// Instances asked for that have no geometry — a part no library here
    /// has — and are not in the scene.
    pub without_geometry: usize,
}

/// A Litor placement (LDU, Litor's frame) as an export-frame matrix in
/// millimetres: `Z · T · Z`, translation scaled.
pub fn export_matrix(t: &litor_model::Transform) -> Mat4 {
    let z = Mat4::from_scale(Vec3::new(1.0, 1.0, -1.0));
    let mut m = z * Mat4::from_cols_array(&t.to_mat4()) * z;
    m.w_axis = (m.w_axis.truncate() * MM_PER_LDU).extend(1.0);
    m
}

impl Scene {
    /// The scene for `instances`, in the order given. `progress` hears
    /// `(done, of)` as each instance is taken and stops the work by
    /// returning `false`, which makes this `None`.
    pub fn build(
        catalog: &Catalog,
        instances: &[&PartInstance],
        name: &str,
        progress: &mut dyn FnMut(usize, usize) -> bool,
    ) -> Option<Self> {
        let mut scene = Scene { name: name.to_owned(), ..Scene::default() };
        let mut shape_of: HashMap<PartId, Option<usize>> = HashMap::new();
        let total = instances.len();
        for (done, inst) in instances.iter().enumerate() {
            if done % 16 == 0 && !progress(done, total) {
                return None;
            }
            let shape = *shape_of.entry(inst.part).or_insert_with(|| {
                let mesh = catalog.mesh(inst.part);
                if mesh.indices.len() < 3 {
                    return None;
                }
                scene.shapes.push(Shape::from_mesh(catalog.designation(inst.part), &mesh));
                Some(scene.shapes.len() - 1)
            });
            let Some(shape) = shape else {
                scene.without_geometry += 1;
                continue;
            };
            for (paint, _) in &scene.shapes[shape].groups {
                let swatch = paint.on(inst.color);
                scene.looks.entry(swatch).or_insert_with(|| look(catalog, swatch));
            }
            scene.placed.push(Placed {
                id: inst.id.0,
                shape,
                color: inst.color,
                matrix: export_matrix(&inst.transform()),
            });
        }
        progress(total, total).then_some(scene)
    }

    pub fn triangles(&self) -> usize {
        self.placed.iter().map(|p| self.shapes[p.shape].triangles()).sum()
    }

    /// The look of a swatch the scene uses.
    pub fn look(&self, swatch: Swatch) -> &Look {
        &self.looks[&swatch]
    }

    /// Every placed triangle in model space, millimetres, export frame,
    /// counter-clockwise from outside (a mirrored placement's are turned
    /// back), with the colour it comes to — what STL and a merged mesh
    /// want. Calls `each` with the three corners, then the swatch.
    pub fn each_triangle(&self, mut each: impl FnMut([Vec3; 3], Swatch)) {
        for placed in &self.placed {
            self.triangles_of(placed, &mut each);
        }
    }

    /// [`Scene::each_triangle`] for one placement.
    pub fn triangles_of(&self, placed: &Placed, each: &mut impl FnMut([Vec3; 3], Swatch)) {
        let shape = &self.shapes[placed.shape];
        let flip = placed.is_mirrored();
        for (paint, indices) in &shape.groups {
            let swatch = paint.on(placed.color);
            for tri in indices.chunks_exact(3) {
                let at = |i: u32| placed.matrix.transform_point3(Vec3::from(shape.positions[i as usize]));
                let (a, b, c) = (at(tri[0]), at(tri[1]), at(tri[2]));
                each(if flip { [a, c, b] } else { [a, b, c] }, swatch);
            }
        }
    }
}

/// A swatch resolved against the catalog.
fn look(catalog: &Catalog, swatch: Swatch) -> Look {
    match swatch {
        Swatch::Code(code) => {
            let c = catalog.color(code);
            Look { name: catalog.color_name(code).to_owned(), code, rgb: c.rgb, alpha: c.alpha, material: c.material }
        }
        Swatch::EdgeOf(code) => Look {
            name: format!("{} edge", catalog.color_name(code)),
            code,
            rgb: catalog.edge_color(code),
            alpha: 255,
            material: Material::Solid,
        },
    }
}

#[cfg(test)]
pub(crate) mod fixture {
    //! A scene by hand: no catalog, no library.
    use super::*;

    /// A unit cube, `size` millimetres, corner at the origin, with its top
    /// face printed in black (LDraw 0).
    pub fn cube(size: f32, printed: bool) -> Shape {
        let mut positions = Vec::new();
        let mut normals = Vec::new();
        let mut own = Vec::new();
        let mut print = Vec::new();
        // Six faces, each four corners, counter-clockwise from outside.
        let faces: [([f32; 3], [[f32; 3]; 4]); 6] = [
            ([0., 0., 1.], [[0., 0., 1.], [1., 0., 1.], [1., 1., 1.], [0., 1., 1.]]),
            ([0., 0., -1.], [[1., 0., 0.], [0., 0., 0.], [0., 1., 0.], [1., 1., 0.]]),
            ([1., 0., 0.], [[1., 0., 1.], [1., 0., 0.], [1., 1., 0.], [1., 1., 1.]]),
            ([-1., 0., 0.], [[0., 0., 0.], [0., 0., 1.], [0., 1., 1.], [0., 1., 0.]]),
            ([0., 1., 0.], [[0., 1., 1.], [1., 1., 1.], [1., 1., 0.], [0., 1., 0.]]),
            ([0., -1., 0.], [[0., 0., 0.], [1., 0., 0.], [1., 0., 1.], [0., 0., 1.]]),
        ];
        for (k, (n, corners)) in faces.iter().enumerate() {
            let base = positions.len() as u32;
            for c in corners {
                positions.push([c[0] * size, c[1] * size, c[2] * size]);
                normals.push(*n);
            }
            let quad = [base, base + 1, base + 2, base, base + 2, base + 3];
            if printed && k == 4 { print.extend_from_slice(&quad) } else { own.extend_from_slice(&quad) }
        }
        let mut groups = vec![(Paint::Own, own)];
        if printed {
            groups.push((Paint::Fixed(0), print));
        }
        Shape { designation: if printed { "cube-print".into() } else { "cube".into() }, positions, normals, groups }
    }

    pub fn look(code: u16, name: &str, rgb: [u8; 3], alpha: u8, material: Material) -> Look {
        Look { name: name.into(), code, rgb, alpha, material }
    }

    /// Two plain red cubes side by side, a printed blue one on top, and a
    /// mirrored trans-clear copy.
    pub fn scene() -> Scene {
        let at = |x: f32, y: f32, z: f32| Mat4::from_translation(Vec3::new(x, y, z));
        let mut looks = BTreeMap::new();
        looks.insert(Swatch::Code(4), look(4, "Red", [201, 26, 9], 255, Material::Solid));
        looks.insert(Swatch::Code(1), look(1, "Blue", [0, 85, 191], 255, Material::Solid));
        looks.insert(Swatch::Code(0), look(0, "Black", [27, 42, 52], 255, Material::Solid));
        looks.insert(Swatch::Code(47), look(47, "Trans-Clear", [252, 252, 252], 128, Material::Transparent));
        Scene {
            name: "fixture".into(),
            shapes: vec![cube(8.0, false), cube(8.0, true)],
            placed: vec![
                Placed { id: 1, shape: 0, color: 4, matrix: at(0., 0., 0.) },
                Placed { id: 2, shape: 0, color: 4, matrix: at(8., 0., 0.) },
                Placed { id: 3, shape: 1, color: 1, matrix: at(0., 8., 0.) },
                Placed {
                    id: 4,
                    shape: 0,
                    color: 47,
                    matrix: at(-8., 0., 0.) * Mat4::from_scale(Vec3::new(-1., 1., 1.)),
                },
            ],
            looks,
            without_geometry: 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_litor_placement_turns_into_the_export_frame_without_a_mirror() {
        // A part a stud along +X and a brick up, turned a quarter about Y.
        let t = litor_model::Transform {
            cols: [[0., 0., -1.], [0., 1., 0.], [1., 0., 0.], [20., 24., 40.]],
        };
        let m = export_matrix(&t);
        assert!(Mat3::from_mat4(m).determinant() > 0.0, "still a rotation");
        assert_eq!(m.w_axis.truncate(), Vec3::new(8.0, 9.6, -16.0));
        // The whole chain is the Litor point with Z negated, in millimetres.
        let p = Vec3::new(3.0, 5.0, 7.0);
        let litor = t.transform_point(p);
        let exported = m.transform_point3(Vec3::new(p.x, p.y, -p.z) * MM_PER_LDU);
        let expected = Vec3::new(litor.x, litor.y, -litor.z) * MM_PER_LDU;
        assert!((exported - expected).length() < 1e-4, "{exported} vs {expected}");
    }

    #[test]
    fn a_shape_keeps_its_print_as_its_own_group_wound_for_the_new_frame() {
        let mut mesh = litor_parts::Mesh::default();
        mesh.vertices = [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]]
            .iter()
            .map(|p| litor_parts::geometry::Vertex { position: *p, normal: [0., 0., 1.] })
            .chain([[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]].iter().map(|p| litor_parts::geometry::Vertex {
                position: *p,
                normal: [0., 0., 1.],
            }))
            .collect();
        mesh.indices = vec![0, 1, 2, 3, 4, 5];
        mesh.vertex_colors = vec![16, 16, 16, 0, 0, 0];
        let shape = Shape::from_mesh("x", &mesh);
        assert_eq!(shape.groups.len(), 2);
        assert_eq!(shape.groups[0], (Paint::Own, vec![0, 2, 1]));
        assert_eq!(shape.groups[1], (Paint::Fixed(0), vec![3, 5, 4]));
        // Counter-clockwise from the normal's side still, now that Z is negated.
        let p = |i: u32| Vec3::from(shape.positions[i as usize]);
        let [a, b, c] = [0, 2, 1].map(p);
        let n = Vec3::from(shape.normals[0]);
        assert!((b - a).cross(c - a).dot(n) > 0.0);
        assert_eq!(shape.positions[1], [0.4, 0.0, -0.0]);
    }

    #[test]
    fn a_mirrored_copy_is_turned_back_when_baked() {
        let scene = fixture::scene();
        assert_eq!(scene.triangles(), 4 * 12);
        for placed in &scene.placed {
            let one = Scene { placed: vec![placed.clone()], ..scene.clone() };
            let centre = placed.matrix.transform_point3(Vec3::splat(4.0));
            let mut faces = 0;
            one.each_triangle(|[a, b, c], _| {
                // Every face of a cube points away from its centre.
                let n = (b - a).cross(c - a);
                assert!(n.dot((a + b + c) / 3.0 - centre) > 0.0, "copy {} has a face turned in", placed.id);
                faces += 1;
            });
            assert_eq!(faces, 12);
        }
    }

    #[test]
    fn slugs_are_safe_in_a_file_name() {
        let l = fixture::look(72, "Dark Bluish Gray/Old", [0; 3], 255, Material::Solid);
        assert_eq!(l.slug(), "72_Dark_Bluish_Gray_Old");
        assert_eq!(fixture::look(9, "", [0; 3], 255, Material::Solid).slug(), "9");
    }
}
