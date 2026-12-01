//! Pictures from files: a logo, a photograph of the finished set, a
//! sketch — put on a page as an image block.
//!
//! The file's bytes are carried inside the document, so the project opens
//! with its images on any machine, and in the `.litor` they are base64, as
//! the images an imported model's textures use are. What is carried is a
//! PNG or a JPEG no larger than [`MAX_IMAGE_BYTES`]: the app decodes the
//! file it is given within its own limits, scales a large one down and
//! writes it again before it is handed here, and a project whose image is
//! not base64 or is over the limit opens with that image missing rather
//! than not at all.
//!
//! An image no block shows any more is let go when its last block is
//! deleted; undo brings both back, since undo keeps the whole document.

use std::sync::Arc;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::{BlockId, BlockKind, BlockStyle, InstructionDocument, PageBlock, PageId, RectMm};

/// An image's id, unique within its document and never reused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ImageId(pub u32);

/// The most bytes one carried image may have: a 2400-pixel picture written
/// as a JPEG is about a megabyte; a PNG of a photograph a few.
pub const MAX_IMAGE_BYTES: usize = 16 * 1024 * 1024;

/// The most images one document carries.
pub const MAX_IMAGES: usize = 200;

/// An image file's bytes, as written (PNG or JPEG). Cloned for nothing:
/// undo copies the whole document at every change.
#[derive(Clone, Default)]
pub struct ImageData {
    bytes: Arc<[u8]>,
    digest: u64,
}

impl ImageData {
    pub fn new(bytes: Vec<u8>) -> Self {
        // FNV-1a, as the document's own fingerprint is.
        let digest = bytes.iter().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x0000_0100_0000_01b3));
        Self { bytes: bytes.into(), digest }
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn len(&self) -> usize {
        self.bytes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    /// A number for these bytes: what a picture made from them is filed
    /// under.
    pub fn digest(&self) -> u64 {
        self.digest
    }
}

impl PartialEq for ImageData {
    fn eq(&self, other: &Self) -> bool {
        self.digest == other.digest && (Arc::ptr_eq(&self.bytes, &other.bytes) || self.bytes == other.bytes)
    }
}

impl std::fmt::Debug for ImageData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ImageData({} bytes, {:016x})", self.bytes.len(), self.digest)
    }
}

impl Serialize for ImageData {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&litor_io::base64::encode(&self.bytes))
    }
}

impl<'de> Deserialize<'de> for ImageData {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let text = String::deserialize(d)?;
        // Longer than base64 of the most an image may be: not read at all.
        if text.len() > MAX_IMAGE_BYTES.div_ceil(3) * 4 + 4 {
            return Ok(Self::default());
        }
        Ok(litor_io::base64::decode(&text).filter(|b| b.len() <= MAX_IMAGE_BYTES).map(Self::new).unwrap_or_default())
    }
}

/// A picture a document carries.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ManualImage {
    pub id: ImageId,
    /// The file it came from, without its folder: "logo.png".
    pub name: String,
    /// Its size in pixels, as carried.
    pub width: u32,
    pub height: u32,
    pub data: ImageData,
}

impl ManualImage {
    /// Width over height.
    pub fn aspect(&self) -> f32 {
        self.width.max(1) as f32 / self.height.max(1) as f32
    }
}

/// Why an image was not taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageRefused {
    /// No bytes, or no pixels.
    Empty,
    /// Over [`MAX_IMAGE_BYTES`].
    TooLarge,
    /// The document already carries [`MAX_IMAGES`].
    TooMany,
    /// No such page.
    NoPage,
}

/// The largest rectangle of this shape inside `rect`, from its top left.
pub fn fit_aspect(rect: RectMm, aspect: f32) -> RectMm {
    let aspect = if aspect.is_finite() && aspect > 0.0 { aspect } else { 1.0 };
    let w = rect.w.min(rect.h * aspect).max(super::objects::MIN_MM);
    RectMm { w, h: (w / aspect).max(super::objects::MIN_MM), ..rect }
}

impl InstructionDocument {
    pub fn image(&self, id: ImageId) -> Option<&ManualImage> {
        self.images.iter().find(|i| i.id == id)
    }

    /// The shape of the picture an image block shows, width over height.
    pub fn image_aspect(&self, block: &PageBlock) -> Option<f32> {
        match block.kind {
            BlockKind::ImageFile { image } => self.image(image).map(ManualImage::aspect),
            _ => None,
        }
    }

    /// Carry an image and put a block showing it on a page, as large as
    /// fits in `rect` at the picture's own shape.
    pub fn add_image(
        &mut self,
        page: PageId,
        name: &str,
        (width, height): (u32, u32),
        data: ImageData,
        rect: RectMm,
    ) -> Result<BlockId, ImageRefused> {
        if data.is_empty() || width == 0 || height == 0 {
            return Err(ImageRefused::Empty);
        }
        if data.len() > MAX_IMAGE_BYTES {
            return Err(ImageRefused::TooLarge);
        }
        if self.images.len() >= MAX_IMAGES {
            return Err(ImageRefused::TooMany);
        }
        self.page(page).ok_or(ImageRefused::NoPage)?;
        // The same file put down twice is carried once.
        let image = match self.images.iter().find(|i| i.data == data) {
            Some(same) => same.id,
            None => {
                let id = ImageId(self.mint());
                self.images.push(ManualImage { id, name: name.to_owned(), width, height, data });
                id
            }
        };
        let aspect = width as f32 / height as f32;
        let rect = fit_aspect(rect, aspect);
        let id = self.block_id();
        let style = BlockStyle { text_pt: self.styles.text_pt, ..BlockStyle::default() };
        self.page_mut(page).ok_or(ImageRefused::NoPage)?.blocks.push(PageBlock {
            id,
            kind: BlockKind::ImageFile { image },
            rect,
            style,
        });
        Ok(id)
    }

    /// Let go of the images no block shows.
    pub(super) fn prune_images(&mut self) {
        if self.images.is_empty() {
            return;
        }
        let shown: std::collections::HashSet<ImageId> = self
            .pages
            .iter()
            .flat_map(|p| &p.blocks)
            .filter_map(|b| match b.kind {
                BlockKind::ImageFile { image } => Some(image),
                _ => None,
            })
            .collect();
        self.images.retain(|i| shown.contains(&i.id));
    }

    /// Resize a block to `w` × `h`. An image keeping its shape, and a turn
    /// sign, which is round, follow the side that changed.
    pub fn resize_block(&mut self, id: BlockId, w: f32, h: f32) -> bool {
        let Some(block) = self.pages.iter().flat_map(|p| &p.blocks).find(|b| b.id == id) else { return false };
        let was = block.rect;
        let aspect = match block.kind {
            BlockKind::Turn { .. } => Some(1.0),
            _ => self.image_aspect(block).filter(|_| block.style.keep_aspect),
        };
        let rect = match aspect {
            Some(aspect) if (w - was.w).abs() >= (h - was.h).abs() => RectMm { w, h: w / aspect, ..was },
            Some(aspect) => RectMm { w: h * aspect, h, ..was },
            None => RectMm { w, h, ..was },
        };
        self.place_block(id, rect)
    }

    /// An image block keeps its picture's shape, or fills its box; turned
    /// on, the box takes the picture's shape at its width.
    pub fn set_keep_aspect(&mut self, id: BlockId, keep: bool) -> bool {
        let aspect = self.pages.iter().flat_map(|p| &p.blocks).find(|b| b.id == id).and_then(|b| self.image_aspect(b));
        let Some(block) = self.block_mut(id) else { return false };
        block.style.keep_aspect = keep;
        if keep && let Some(aspect) = aspect {
            block.rect.h = block.rect.w / aspect;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instructions::{create_from_steps, lint::Approx, Template};
    use litor_model::{Model, Orientation, PartId, PartInstance, Pos, StepId};

    fn model() -> Model {
        let mut m = Model::new();
        let id = m.allocate_id();
        m.insert(PartInstance::on_grid(id, PartId(0), 4, Pos::from_cells(0, 0, 0), Orientation::IDENTITY, StepId::FIRST));
        m
    }

    fn png() -> ImageData {
        // Not a real PNG: the document carries bytes and never decodes them.
        ImageData::new(b"\x89PNG\r\n\x1a\nwhatever follows".to_vec())
    }

    #[test]
    fn an_image_is_carried_once_and_put_down_at_its_shape() {
        let m = model();
        let mut doc = create_from_steps(&m, Template::OnePerPage);
        let page = doc.pages[0].id;
        let block = doc.add_image(page, "logo.png", (400, 200), png(), RectMm::new(20.0, 30.0, 80.0, 60.0)).unwrap();
        let rect = doc.pages[0].block(block).unwrap().rect;
        assert_eq!(rect, RectMm::new(20.0, 30.0, 80.0, 40.0), "two to one, as wide as the box allows");
        let again = doc.add_image(page, "logo copy.png", (400, 200), png(), RectMm::new(120.0, 30.0, 30.0, 60.0)).unwrap();
        assert_eq!(doc.images.len(), 1, "the same bytes are carried once");
        assert_eq!(doc.pages[0].block(again).unwrap().rect.h, 15.0);
        assert_eq!(doc.add_image(page, "x", (0, 10), png(), rect), Err(ImageRefused::Empty));
        assert_eq!(doc.add_image(page, "x", (10, 10), ImageData::new(vec![0; MAX_IMAGE_BYTES + 1]), rect), Err(ImageRefused::TooLarge));
        assert!(doc.layout_lint(&m, &Approx).iter().all(|f| !f.title.contains("missing")));

        // Deleting one block keeps the picture the other shows; the last
        // lets it go.
        doc.remove_block(block);
        assert_eq!(doc.images.len(), 1);
        doc.remove_block(again);
        assert!(doc.images.is_empty());
    }

    #[test]
    fn a_resize_keeps_the_shape_until_told_not_to() {
        let m = model();
        let mut doc = create_from_steps(&m, Template::OnePerPage);
        let page = doc.pages[0].id;
        let block = doc.add_image(page, "a.jpg", (300, 100), png(), RectMm::new(20.0, 30.0, 90.0, 90.0)).unwrap();
        doc.resize_block(block, 60.0, 30.0);
        assert_eq!(doc.pages[0].block(block).unwrap().rect.h, 20.0, "the width changed most: the height follows");
        doc.resize_block(block, 60.0, 40.0);
        assert_eq!(doc.pages[0].block(block).unwrap().rect.w, 120.0, "the height changed: the width follows");
        doc.set_keep_aspect(block, false);
        doc.resize_block(block, 50.0, 50.0);
        assert_eq!(doc.pages[0].block(block).unwrap().rect, RectMm::new(20.0, 30.0, 50.0, 50.0));
        doc.set_keep_aspect(block, true);
        assert!((doc.pages[0].block(block).unwrap().rect.h - 50.0 / 3.0).abs() < 1e-4);
    }

    #[test]
    fn images_round_trip_as_base64_and_a_bad_one_opens_as_missing() {
        let m = model();
        let mut doc = create_from_steps(&m, Template::OnePerPage);
        let page = doc.pages[0].id;
        doc.add_image(page, "logo.png", (4, 2), png(), RectMm::new(20.0, 30.0, 80.0, 60.0)).unwrap();
        let json = serde_json::to_string(&doc).unwrap();
        assert!(json.contains(&litor_io::base64::encode(png().bytes())), "{json}");
        let back: InstructionDocument = serde_json::from_str(&json).unwrap();
        assert_eq!(back, doc);

        let bad = json.replace(&litor_io::base64::encode(png().bytes()), "not base64 at all!");
        let back: InstructionDocument = serde_json::from_str(&bad).expect("still opens");
        assert!(back.images[0].data.is_empty());
        let found = back.layout_lint(&m, &Approx);
        assert!(found.iter().any(|f| f.title == "An image on page 1 is missing"), "{found:?}");

        // A document without images writes nothing about them.
        let plain = serde_json::to_string(&create_from_steps(&m, Template::OnePerPage)).unwrap();
        assert!(!plain.contains("images") && !plain.contains("keep_aspect"), "{plain}");
    }
}
