//! A model's own `!TEXMAP`s, drawn.
//!
//! A model file can lay an image over parts it places (see [`crate::carry`],
//! which keeps it). A program that draws textures then draws the parts
//! under it with the image projected on, draws the `0 !:` lines in the
//! block, and leaves out the plain stand-ins after `FALLBACK`. Litor's
//! renderer draws a part's own textures (`litor_parts::Mesh::textures`), so
//! each of those is made a part of its own the catalog holds beside the
//! library's — never one the model uses:
//!
//! * **a part the image is laid on** becomes the same part under the
//!   projection, in the part's own frame: `1 16 … 3068b.dat` inside a
//!   `!TEXMAP` block. Its geometry is the part's, so it is drawn with the
//!   part's own placement, colour and highlight, and the texture moves with
//!   it, as the export moves it ([`crate::carry::placed_textures`]);
//! * **the `0 !:` lines** become one part in the frame of the block's first
//!   stand-in, drawn where that stand-in is and in its colour and highlight,
//!   and the stand-ins are not drawn. A block whose `!:` lines cannot be
//!   drawn — the image missing, a part they name missing — draws its
//!   stand-ins as a program without textures would.
//!
//! The files are named for what is in them, so making them again for the
//! same model makes the same names, and a catalog that has them already
//! gains nothing ([`litor_parts::Catalog::with_parts`]).

use std::collections::HashMap;

use glam::{Mat4, Vec3};
use litor_io::TexMap;
use litor_model::{Model, PartId, PartInstance, PartInstanceId};
use litor_parts::Catalog;

use crate::carry::SavedTexture;

/// What a model's textures draw, by the part in whose place it is drawn.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ModelTextures {
    instead: HashMap<PartInstanceId, Instead>,
}

#[derive(Debug, Clone, PartialEq)]
struct Instead {
    /// The part it was worked out for: a part since replaced by another is
    /// drawn as itself.
    was: PartId,
    /// What to draw, each shifted in its own frame before the part's
    /// placement is applied; nothing for a stand-in another one draws for.
    draws: Vec<(PartId, Vec3)>,
}

/// One part file a texture is drawn as, and where it is drawn.
struct Variant {
    name: String,
    text: String,
}

impl ModelTextures {
    /// The part files the textures are drawn as, for
    /// [`litor_parts::Catalog::with_parts`].
    pub fn files(textures: &[SavedTexture], model: &Model, catalog: &Catalog) -> Vec<(String, String)> {
        let mut files: Vec<(String, String)> = Vec::new();
        for texture in textures {
            for variant in variants(texture, model, catalog).into_iter().flat_map(|(_, v)| v) {
                let path = format!("parts/{}.dat", variant.name);
                if !files.iter().any(|(p, _)| *p == path) {
                    files.push((path, variant.text));
                }
            }
        }
        files
    }

    /// What to draw, against a catalog holding [`ModelTextures::files`]. A
    /// texture whose part did not come out textured — its image missing or
    /// unreadable — draws nothing in place of anything.
    pub fn new(textures: &[SavedTexture], model: &Model, catalog: &Catalog) -> Self {
        let mut instead = HashMap::new();
        let textured = |name: &str| catalog.find(name).filter(|id| catalog.mesh(*id).is_textured());
        for texture in textures {
            for (role, made) in variants(texture, model, catalog) {
                match role {
                    Role::Covered(id) => {
                        let (Some(part), Some(variant)) = (model.get(id), made.first()) else { continue };
                        let Some(drawn) = textured(&variant.name) else { continue };
                        instead.insert(id, Instead { was: part.part, draws: vec![(drawn, Vec3::ZERO)] });
                    }
                    Role::Lines { anchor, stand_ins } => {
                        let Some(variant) = made.first() else { continue };
                        let (Some(drawn), Some(part)) = (textured(&variant.name), model.get(anchor)) else { continue };
                        // From the drawn part's frame to the anchor's: each
                        // re-origined by its own offset from LDraw's origin.
                        let shift = Vec3::from(catalog.origin_offset(drawn)) - Vec3::from(catalog.origin_offset(part.part));
                        for stand_in in stand_ins {
                            if let Some(other) = model.get(stand_in) {
                                instead.entry(stand_in).or_insert(Instead { was: other.part, draws: Vec::new() });
                            }
                        }
                        instead.insert(anchor, Instead { was: part.part, draws: vec![(drawn, shift)] });
                    }
                }
            }
        }
        Self { instead }
    }

    pub fn is_empty(&self) -> bool {
        self.instead.is_empty()
    }

    /// What is drawn in a part's place, each with the shift to make in its
    /// own frame before the part's placement — see [`shifted`]. `None`: the
    /// part itself, as it always is. Empty: nothing, a stand-in drawn for.
    pub fn instead_of(&self, part: &PartInstance) -> Option<&[(PartId, Vec3)]> {
        self.instead.get(&part.id).filter(|i| i.was == part.part).map(|i| i.draws.as_slice())
    }
}

/// A part's placement, `matrix` (column-major), with a shift made in the
/// part's own frame first.
pub fn shifted(matrix: [f32; 16], shift: Vec3) -> [f32; 16] {
    if shift == Vec3::ZERO {
        return matrix;
    }
    (Mat4::from_cols_array(&matrix) * Mat4::from_translation(shift)).to_cols_array()
}

enum Role {
    /// A part the image is laid on.
    Covered(PartInstanceId),
    /// The block's `0 !:` lines, drawn at `anchor`, in place of the
    /// stand-ins.
    Lines { anchor: PartInstanceId, stand_ins: Vec<PartInstanceId> },
}

/// The parts one texture is drawn as, by what each stands for.
fn variants(texture: &SavedTexture, model: &Model, catalog: &Catalog) -> Vec<(Role, Vec<Variant>)> {
    let words: Vec<&str> = texture.map.split_whitespace().collect();
    let Some(map) = TexMap::parse(&words) else { return Vec::new() };
    let mut out = Vec::new();
    for part in texture.parts.iter().filter(|p| !p.fallback) {
        let id = PartInstanceId(part.id);
        let Some(placed) = model.get(id) else { continue };
        let back = ldraw(&part.at).inverse();
        let designation = catalog.designation(placed.part);
        let body = format!(
            "0 !TEXMAP START {}\n1 16 0 0 0 1 0 0 0 1 0 0 0 1 {designation}.dat\n0 !TEXMAP END\n",
            map.moved(&back).words()
        );
        out.push((Role::Covered(id), vec![variant(&format!("~Textured {designation}"), &body)]));
    }
    // The `!:` lines, in the frame of the first stand-in — or, with none,
    // of the first part — and drawn there.
    let stand_ins: Vec<_> = texture.parts.iter().filter(|p| p.fallback).collect();
    let anchor = stand_ins.first().copied().or(texture.parts.first());
    if let Some(anchor) = anchor
        && !texture.lines.is_empty()
        && model.get(PartInstanceId(anchor.id)).is_some()
    {
        let back = ldraw(&anchor.at).inverse();
        let mut body = format!("0 !TEXMAP START {}\n", map.moved(&back).words());
        for line in &texture.lines {
            body.push_str(&litor_io::ldr::moved_line(line, &back, 16));
            body.push('\n');
        }
        body.push_str("0 !TEXMAP END\n");
        out.push((
            Role::Lines {
                anchor: PartInstanceId(anchor.id),
                stand_ins: stand_ins.iter().map(|p| PartInstanceId(p.id)).collect(),
            },
            vec![variant(&format!("~Textured {}", map.image), &body)],
        ));
    }
    out
}

/// A part file named for its text.
fn variant(description: &str, body: &str) -> Variant {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in body.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    let name = format!("litor-texmap-{hash:016x}");
    Variant { text: format!("0 {description}\n0 Name: {name}.dat\n{body}"), name }
}

/// A saved LDraw placement, as [`crate::carry::TexturedPart::at`] keeps it.
fn ldraw(t: &[f32; 12]) -> Mat4 {
    Mat4::from_cols_array(&[t[0], t[1], t[2], 0.0, t[3], t[4], t[5], 0.0, t[6], t[7], t[8], 0.0, t[9], t[10], t[11], 1.0])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::import::{catalog_for, into_workspace};
    use crate::Workspace;

    fn catalog() -> Option<&'static Catalog> {
        let c = Catalog::shared();
        if !c.has_ldraw() {
            litor_parts::skip::no_library();
            return None;
        }
        Some(c)
    }

    /// One blue pixel, as a PNG.
    fn png() -> Vec<u8> {
        let mut out = Vec::new();
        let mut encoder = png::Encoder::new(&mut out, 1, 1);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.write_header().unwrap().write_image_data(&[0, 0, 255, 255]).unwrap();
        out
    }

    /// A tile with the image laid on it; a block whose `!:` tile stands in
    /// for a red one, the image stretched further over it; and a brick
    /// under no texture at all.
    fn model(image: bool) -> String {
        let mut text = "\
0 FILE main.ldr
0 !TEXMAP NEXT PLANAR -10 0 -10 10 0 -10 -10 0 10 face.png
1 14 0 0 0 1 0 0 0 1 0 0 0 1 3070b.dat
0 !TEXMAP START PLANAR 30 0 -10 50 0 -10 30 0 30 face.png
0 !: 1 16 40 0 0 1 0 0 0 1 0 0 0 1 3070b.dat
0 !TEXMAP FALLBACK
1 4 40 0 0 1 0 0 0 1 0 0 0 1 3070b.dat
0 !TEXMAP END
1 1 80 0 0 1 0 0 0 1 0 0 0 1 3001.dat
0 NOFILE
"
        .to_owned();
        if image {
            text.push_str(&format!("0 !DATA face.png\n0 !: {}\n", litor_io::base64::encode(&png())));
        }
        text
    }

    /// The model read, the catalog it needs with the textures' parts in it,
    /// and what they draw.
    fn read(image: bool) -> Option<(Workspace, Catalog, ModelTextures)> {
        let library = catalog()?;
        let imported = litor_io::from_ldr(&model(image));
        let catalog = catalog_for(library, &imported).map_or_else(|| library.with_images(&[]).unwrap(), |(c, _)| c);
        let mut workspace = Workspace::new();
        let report = into_workspace(&mut workspace, &catalog, &imported);
        assert_eq!(report.textures.len(), 2);
        let files = ModelTextures::files(&report.textures, workspace.model(), &catalog);
        assert_eq!(files.len(), 2, "one for the tile, one for the !: line");
        let (catalog, added) = catalog.with_parts(&files).unwrap();
        assert_eq!(added.len(), 2);
        assert!(catalog.with_parts(&files).unwrap().1.is_empty(), "made again, the same names");
        let drawn = ModelTextures::new(&report.textures, workspace.model(), &catalog);
        Some((workspace, catalog, drawn))
    }

    #[test]
    fn the_one_pixel_png_is_one() {
        let decoded = litor_parts::texture::decode("face.png", &png()).unwrap();
        assert_eq!(decoded.rgba, vec![0, 0, 255, 255]);
    }

    #[test]
    fn a_textured_part_is_drawn_as_itself_under_its_image() {
        let Some((workspace, catalog, drawn)) = read(true) else { return };
        let parts: Vec<&PartInstance> = workspace.model().iter().collect();
        let tile = parts.iter().find(|p| p.color == 14).unwrap();
        let [(variant, shift)] = drawn.instead_of(tile).expect("drawn with its texture") else { panic!() };
        assert_eq!(*shift, Vec3::ZERO);
        let (mesh, own) = (catalog.mesh(*variant), catalog.mesh(tile.part));
        assert!(mesh.is_textured());
        assert_eq!(mesh.bounds(), own.bounds(), "the tile's own shape, where the tile is");
        assert_eq!(catalog.origin_offset(*variant), catalog.origin_offset(tile.part));
        let brick = parts.iter().find(|p| p.color == 1).unwrap();
        assert_eq!(drawn.instead_of(brick), None, "a part under no texture is drawn as itself");
    }

    #[test]
    fn the_textured_lines_are_drawn_in_place_of_the_stand_in() {
        let Some((workspace, catalog, drawn)) = read(true) else { return };
        let stand_in = workspace.model().iter().find(|p| p.color == 4).unwrap();
        let [(variant, shift)] = drawn.instead_of(stand_in).expect("its !: tile instead") else { panic!() };
        assert!(catalog.mesh(*variant).is_textured());
        assert!(shift.length() < 1e-3, "the !: tile stands where the stand-in does: {shift}");
        // Replaced by another part, it is drawn as that part.
        let mut swapped = stand_in.clone();
        swapped.part = catalog.find("3001").unwrap();
        assert_eq!(drawn.instead_of(&swapped), None);
    }

    #[test]
    fn without_the_image_every_part_is_drawn_as_itself() {
        let Some((workspace, _, drawn)) = read(false) else { return };
        assert!(drawn.is_empty());
        assert!(workspace.model().iter().all(|p| drawn.instead_of(p).is_none()));
    }

    #[test]
    fn a_shift_is_made_in_the_parts_own_frame() {
        let turned = Mat4::from_rotation_y(std::f32::consts::FRAC_PI_2) * Mat4::from_translation(Vec3::new(5.0, 0.0, 0.0));
        let moved = Mat4::from_cols_array(&shifted(turned.to_cols_array(), Vec3::X));
        assert!(moved.transform_point3(Vec3::ZERO).abs_diff_eq(turned.transform_point3(Vec3::X), 1e-5));
        assert_eq!(shifted(turned.to_cols_array(), Vec3::ZERO), turned.to_cols_array());
    }
}
