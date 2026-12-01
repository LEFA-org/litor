//! The open model's own textures, in every picture of it.
//!
//! A part's own `!TEXMAP` comes with its mesh and needs nothing here. A
//! model's — an image a model file laid over parts it placed — is drawn as
//! parts of its own the catalog gains when the model is opened
//! ([`litor_build::model_textures`]); the viewport, PHOTO and the
//! instruction pictures each ask [`LitorApp::each_drawn`] what to draw for
//! a part, so a textured part is drawn with its image, and a texture's
//! plain stand-in gives way to the textured part it stands in for.

use std::collections::BTreeSet;
use std::sync::Arc;

use litor_build::model_textures::{ModelTextures, shifted};
use litor_model::{PartId, PartInstance};
use litor_render::Instance;

use super::LitorApp;
use crate::i18n::{plural, tf};
use crate::ui::dialogs::Tone;

/// How many images a note names before it says how many more.
const NAMED: usize = 4;

impl LitorApp {
    /// Work out what the open model's textures draw, adding the parts they
    /// are drawn as to the catalog, and say which images could not be had.
    /// After a model is opened or imported, or the library changes under it.
    pub(super) fn refresh_model_textures(&mut self) {
        let textures = &self.opened.carried.textures;
        if !textures.is_empty() {
            let files = ModelTextures::files(textures, self.workspace.model(), &self.catalog);
            if let Some((larger, added)) = self.catalog.with_parts(&files)
                && !added.is_empty()
            {
                self.adopt_larger_catalog(Arc::new(larger));
            }
        }
        self.model_textures = ModelTextures::new(&self.opened.carried.textures, self.workspace.model(), &self.catalog);
        self.uploaded = None;
        self.note_missing_textures();
    }

    /// Each thing to draw for one of the model's parts, given the instance
    /// it would be drawn as: the part itself, or what its texture draws in
    /// its place — with the part's placement, colour and highlight — or,
    /// for a stand-in another is drawn for, nothing.
    pub(super) fn each_drawn(&self, part: &PartInstance, instance: Instance, f: &mut dyn FnMut(PartId, Instance)) {
        match self.model_textures.instead_of(part) {
            None => f(part.part, instance),
            Some(draws) => {
                for (drawn, shift) in draws {
                    let mut moved = instance;
                    moved.transform = shifted(instance.transform, *shift);
                    f(*drawn, moved);
                }
            }
        }
    }

    /// A line in the file's notes for every texture image that is not
    /// drawn: not found, or not a PNG Litor can read. Their parts are drawn
    /// in their own colours, or as their plain stand-ins.
    fn note_missing_textures(&mut self) {
        let mut missing: BTreeSet<String> = BTreeSet::new();
        // The library's own parts come with their images; a part from
        // anywhere else may not. Asking only of those keeps an open from
        // working out every part's shape before the first frame does.
        let parts: BTreeSet<PartId> =
            self.workspace.model().iter().map(|p| p.part).filter(|p| self.catalog.is_unofficial(*p)).collect();
        for part in parts {
            missing.extend(self.catalog.mesh(part).missing_textures.iter().map(|(name, _)| name.clone()));
        }
        for texture in &self.opened.carried.textures {
            let words: Vec<&str> = texture.map.split_whitespace().collect();
            if let Some(map) = litor_io::TexMap::parse(&words)
                && self.catalog.texture_image(&map.image).is_err()
            {
                missing.insert(map.image);
            }
        }
        if missing.is_empty() {
            return;
        }
        let mut names: Vec<String> = missing.iter().take(NAMED).cloned().collect();
        if missing.len() > NAMED {
            names.push(tf("{n} more", &[("n", &(missing.len() - NAMED))]));
        }
        self.note_file(
            Tone::Warn,
            tf(
                "{images} could not be drawn ({names}): not found, or not a PNG that can be read. The parts under them are drawn in their own colours",
                &[("images", &plural(missing.len(), "{n} texture image", "{n} texture images")), ("names", &names.join(", "))],
            ),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tile with an image laid on it, and a block whose `!:` tile stands
    /// in for a red one; with the image in the file, or not.
    fn textured(image: bool) -> String {
        let mut text = "\
0 FILE main.ldr
0 !TEXMAP NEXT PLANAR -10 0 -10 10 0 -10 -10 0 10 face.png
1 14 0 0 0 1 0 0 0 1 0 0 0 1 3070b.dat
0 !TEXMAP START PLANAR 30 0 -10 50 0 -10 30 0 30 face.png
0 !: 1 16 40 0 0 1 0 0 0 1 0 0 0 1 3070b.dat
0 !TEXMAP FALLBACK
1 4 40 0 0 1 0 0 0 1 0 0 0 1 3070b.dat
0 !TEXMAP END
0 NOFILE
"
        .to_owned();
        if image {
            let mut png = Vec::new();
            let mut encoder = png::Encoder::new(&mut png, 1, 1);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            encoder.write_header().unwrap().write_image_data(&[0, 0, 255, 255]).unwrap();
            text.push_str(&format!("0 !DATA face.png\n0 !: {}\n", litor_io::base64::encode(&png)));
        }
        text
    }

    /// The app with that model open, as an import leaves it.
    fn open(image: bool) -> Option<LitorApp> {
        let mut app = super::super::library_swap::tests::app()?;
        let imported = litor_io::from_ldr(&textured(image));
        if let Some((larger, _)) = litor_build::import::catalog_for(&app.catalog, &imported) {
            app.adopt_larger_catalog(Arc::new(larger));
        }
        let mut workspace = litor_build::Workspace::new();
        let report = litor_build::import::into_workspace(&mut workspace, &app.catalog, &imported);
        app.workspace.load_model(&app.catalog, workspace.model().clone());
        app.forget_file_notes();
        app.opened.carried = litor_build::import::carried(&imported, &report);
        app.refresh_model_textures();
        Some(app)
    }

    #[test]
    fn the_pictures_draw_the_textured_parts_and_not_the_stand_in() {
        let Some(app) = open(true) else { return };
        let tile = app.catalog.find("3070b").unwrap();
        let (grouped, _) = app.photo_instances(&app.stage);
        assert!(!grouped.contains_key(&tile), "neither the plain tile nor its stand-in: {:?}", grouped.keys());
        assert_eq!(grouped.len(), 2, "the textured tile and the !: tile");
        for (part, instances) in &grouped {
            assert!(app.catalog.mesh(*part).is_textured());
            assert_eq!(instances.len(), 1);
        }
        // The stand-in's red is what its textured tile is drawn in.
        let red = app.catalog.color(4).linear();
        assert!(grouped.values().flatten().any(|i| i.color == red));
        assert_eq!(app.unseen_file_notes(), 0, "nothing to say");
    }

    #[test]
    fn without_its_image_the_model_is_drawn_plain_and_says_so() {
        let Some(app) = open(false) else { return };
        let tile = app.catalog.find("3070b").unwrap();
        let (grouped, _) = app.photo_instances(&app.stage);
        assert_eq!(grouped.get(&tile).map(Vec::len), Some(2), "the tile and its stand-in, plain");
        assert_eq!(grouped.len(), 1);
        assert_eq!(app.unseen_file_notes(), 1, "a line about the image");
        assert!(app.opened.lines.iter().any(|l| l.text.contains("face.png")), "{:?}", app.opened.lines);
    }
}
