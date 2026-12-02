//! INSTRUCTIONS — the app side of `ui::instructions` and
//! `ui::instructions_print`.
//!
//! A manual is a document made from the build's steps (IA V1.1). The steps
//! stay the model's: reordering, splitting or merging them here goes through
//! the same step edits BUILD uses, and Page Designer never edits the model at
//! all — "Edit in BUILD" is the way there. The documents live in
//! `LitorApp::manuals`, are saved with the project, and change through the
//! side undo like poses do: every block added, moved, resized, restyled or
//! deleted is one `manual_edit`.
//!
//! **A model change never rewrites a document.** A card says the model has
//! moved on; Review changes says how, and only "Update document" brings the
//! pages back in line. Until then a document's pictures keep showing the
//! revision it was made from: that revision is rebuilt from the build log,
//! and its pictures are kept as PNGs beside the log, filed under the
//! document's source fingerprint. When the revision cannot be rebuilt (a
//! model never saved, or changed before its first save) the pictures show
//! the model as it is, and the document bar says so.
//!
//! Export draws each page on the CPU (`print.rs`) with its pictures rendered
//! offscreen at print resolution, a page a frame so the progress dialog
//! keeps moving, and writes PNG files or a PDF. Nothing is uploaded.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use egui::{Align2, vec2};
use litor_build::instructions::{
    self as ins, BlockId, BlockKind, Change, DocumentId, Finding, InstructionDocument, PageId, PageLayout, PartsLine,
    RectMm, SectionId, Target,
};
use litor_model::{Model, PartId, StepId, SubmodelId};

pub(super) mod review;

use super::shell::BottomTab;
use super::steps_panel::StepAction;
use super::{LitorApp, Tab};
use crate::i18n::{plural, t, tf};
use crate::print::{PagePainter, PdfWriter};
use crate::theme;
use crate::ui::instructions::{
    self as view, BarAction, BlockAction, BlockWhat, CanvasAction, DocsAction, Mode, OutlineAction, PageTool, Picture,
    ReviewAction, StepPropsAction,
};
use crate::ui::instructions_print::{
    self as print_view, CameraAction, DoneAction, ExportAction, ExportFormat, ExportSettings, FailedAction, PageRange,
    PageSetup, SetupAction, SpreadAction,
};

/// A page picture's resolution: pixels per millimetre of paper. About 76
/// dpi — enough for the screen; export asks for more.
const PICTURE_PX_PER_MM: f32 = 3.0;
/// The largest side of a page picture on screen, in pixels.
const PICTURE_MAX: f32 = 960.0;
/// The largest side of a picture in an export.
const PRINT_PICTURE_MAX: f32 = 3200.0;
/// A part's picture in an exported parts box, in pixels.
const PRINT_PART: u32 = 160;
/// The cover picture on a document's card.
const COVER: (u32, u32) = (600, 340);
/// A frozen picture is never out of date: it is of a revision, not of the
/// model as it moves.
const FROZEN: u64 = u64::MAX;
/// The orbit view's picture, in pixels.
const ORBIT_PX: (u32, u32) = (660, 450);
/// A JPEG page's quality in a PDF.
const JPEG_QUALITY: u8 = 90;

/// Which picture: of the model through a step (or finished), from a view,
/// at a size, of the live model (`source` 0) or of a document's source
/// revision (its fingerprint).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct PictureKey {
    step: Option<StepId>,
    camera: Option<[u32; 6]>,
    size: (u32, u32),
    source: u64,
    /// Only this assembly and what is inside it: one copy of a sub-build.
    only: Option<u32>,
    /// How what the step adds and what came before are drawn.
    look: Look,
}

/// How a step's picture on the page marks what the step adds and pushes
/// back what earlier steps built: the document's two switches, which Steps
/// shows on the model too.
///
/// Drawn for paper: a new part keeps its colour and gets a warm edge; an
/// earlier one is lightened towards the paper ([`theme::paper::EARLIER`])
/// rather than made see-through, which a printer turns to mud.
///
/// `lift` is what the step's new parts lifted out are filed under
/// ([`InstructionDocument::lift_key`]): 0 when they are drawn in place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Look {
    pub highlight: bool,
    pub dim: bool,
    pub lift: u64,
}

impl Look {
    /// A document's look for its step pictures, nothing lifted.
    pub fn of(doc: &InstructionDocument) -> Self {
        Self { highlight: doc.highlight_new, dim: doc.dim_earlier, lift: 0 }
    }

    /// A step block's: the document's, and its new parts lifted out when
    /// the block says so.
    pub fn of_block(doc: &InstructionDocument, model: &Model, block: &ins::PageBlock) -> Self {
        Self { lift: doc.lift_key(model, block), ..Self::of(doc) }
    }

    /// What a picture file drawn this way is called after: nothing for the
    /// plain look, so a picture kept before there were looks is still found.
    fn suffix(self) -> String {
        let marks = match (self.highlight, self.dim) {
            (false, false) => "",
            (true, false) => "-new",
            (false, true) => "-dim",
            (true, true) => "-new-dim",
        };
        if self.lift == 0 { marks.to_owned() } else { format!("{marks}-lift{:016x}", self.lift) }
    }

    /// A part's colour and flags in the picture of the step at index
    /// `step`, the part being built in the step at index `built`.
    pub fn paint(self, colour: [f32; 4], built: usize, step: usize) -> ([f32; 4], u32) {
        if self.highlight && built == step {
            (colour, litor_render::FLAG_NEW)
        } else if self.dim && built < step {
            (lightened(colour), 0)
        } else {
            (colour, 0)
        }
    }
}

/// How far an earlier step's part goes towards the paper in a picture.
const LIGHTEN: f32 = 0.62;

/// A colour as an earlier step's part is printed: most of the way to the
/// paper, its own hue still there. Linear, as the renderer takes it.
pub fn lightened(c: [f32; 4]) -> [f32; 4] {
    let paper = egui::Rgba::from(theme::paper::EARLIER);
    let to = |v: f32, p: f32| v + (p - v) * LIGHTEN;
    [to(c[0], paper.r()), to(c[1], paper.g()), to(c[2], paper.b()), c[3]]
}

/// A picture made, and the model revision it was made at.
struct Made {
    revision: u64,
    texture: egui::TextureHandle,
}

/// A picture's own camera being turned in the orbit view.
struct CameraEdit {
    block: BlockId,
    subject: String,
    step: Option<StepId>,
    camera: crate::camera::OrbitCamera,
    own: bool,
    texture: Option<egui::TextureHandle>,
    dirty: bool,
    /// The step's new parts lifted out, when the block lifts them: the
    /// view is turned on the picture as it prints.
    lift: Option<Arc<ins::StepLift>>,
}

/// What a lifted picture adds on the paper: each group's arrow, from the
/// lifted parts to their place, in the picture's own 0..1 (x right, y
/// down), and whether a lifted part or an arrow runs off it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LiftOverlay {
    pub arrows: Vec<[[f32; 2]; 2]>,
    pub leaves: bool,
}

/// A lift that moves its parts less than this share of the picture's
/// height says nothing an arrow could: it points at the camera, or away.
const STILL: f32 = 0.01;
/// The shortest arrow drawn, as a share of the picture's height: a lift
/// small against the model still gets an arrow a reader sees, its head
/// where the parts go and its tail back over them.
const SHORTEST_ARROW: f32 = 0.12;

/// A step's lift seen through a picture's camera, `aspect` its width over
/// its height. See [`LiftOverlay`].
pub fn project_lift(lift: &ins::StepLift, view_projection: glam::Mat4, aspect: f32) -> LiftOverlay {
    let on = |p: glam::Vec3| -> Option<glam::Vec2> {
        let c = view_projection * p.extend(1.0);
        if c.w <= 1e-4 {
            return None;
        }
        let n = c.truncate() / c.w;
        Some(glam::Vec2::new((n.x + 1.0) / 2.0, (1.0 - n.y) / 2.0))
    };
    // Lengths are measured in picture heights, so a wide picture's arrows
    // are as long as a tall one's.
    let tall = |v: glam::Vec2| glam::Vec2::new(v.x * aspect, v.y);
    let flat = |v: glam::Vec2| glam::Vec2::new(v.x / aspect.max(1e-3), v.y);
    let inside = |p: Option<glam::Vec2>| p.is_some_and(|p| (-0.002..=1.002).contains(&p.x) && (-0.002..=1.002).contains(&p.y));
    let mut out = LiftOverlay::default();
    for group in &lift.groups {
        let b = group.lifted();
        let corners: Vec<glam::Vec3> = (0..8)
            .map(|k| {
                glam::Vec3::new(
                    if k & 1 == 0 { b.min[0] } else { b.max[0] },
                    if k & 2 == 0 { b.min[1] } else { b.max[1] },
                    if k & 4 == 0 { b.min[2] } else { b.max[2] },
                )
            })
            .collect();
        let mut seen = corners.iter().all(|p| inside(on(*p)));
        let seat = glam::Vec3::from(group.seat.center());
        let motion = match (on(seat), on(seat + group.offset())) {
            (Some(s), Some(l)) => tall(s - l),
            _ => glam::Vec2::ZERO,
        };
        if let (Some(from), Some(to)) = (on(group.arrow.0), on(group.arrow.1))
            && motion.length() >= STILL
        {
            let from = if tall(to - from).length() >= SHORTEST_ARROW {
                from
            } else {
                to - flat(motion.normalize() * SHORTEST_ARROW)
            };
            seen &= inside(Some(from)) && inside(Some(to));
            out.arrows.push([from.to_array(), to.to_array()]);
        }
        if !seen {
            out.leaves = true;
        }
    }
    out
}

/// A part's box, moved by its lift if it has one.
fn lifted_box(b: litor_model::Aabb, by: Option<glam::Vec3>) -> litor_model::Aabb {
    match by {
        None => b,
        Some(o) => litor_model::Aabb {
            min: [b.min[0] + o.x, b.min[1] + o.y, b.min[2] + o.z],
            max: [b.max[0] + o.x, b.max[1] + o.y, b.max[2] + o.z],
        },
    }
}

/// An export under way: the pages left, and what is written so far.
struct ExportJob {
    doc: DocumentId,
    settings: ExportSettings,
    /// The pages to write, by index, and how many are written.
    pages: Vec<usize>,
    done: usize,
    painter: PagePainter,
    /// Parts boxes' pictures, drawn once an export.
    parts: HashMap<(PartId, u16), egui::ColorImage>,
    pdf: Option<PdfWriter<std::io::BufWriter<std::fs::File>>>,
    /// Where it is written while it is being written, and where it goes.
    temp: PathBuf,
    target: PathBuf,
    started: Instant,
    /// "Made from model rev 16", printed after the credit on every page.
    made_from: String,
    /// The model it is of, for Add to LEFA to compare with the project's.
    made: super::lefa::feedback::MadeFrom,
}

/// Where Export is.
#[derive(Default)]
enum ExportState {
    #[default]
    Closed,
    Settings(ExportSettings),
    Running(Box<ExportJob>),
    Done { target: PathBuf, line: String },
    Failed { title: String, reason: String, settings: ExportSettings },
}

/// INSTRUCTIONS' own state.
#[derive(Default)]
pub struct ManualView {
    /// The document open, if one is; the documents page otherwise.
    open: Option<DocumentId>,
    mode: Mode,
    /// The page on the canvas.
    page: Option<PageId>,
    /// The block selected on it.
    block: Option<BlockId>,
    /// The piece of that step block the handles are round, when not the
    /// block as a whole.
    piece: Option<(BlockId, ins::Piece)>,
    /// Sections folded away in the outline.
    collapsed: HashSet<SectionId>,
    /// A document whose Review changes is open.
    review: Option<DocumentId>,
    /// How large the page was drawn last frame, points per millimetre.
    zoom: Option<f32>,
    pictures: HashMap<PictureKey, Made>,
    /// Pictures asked for this frame, most wanted first.
    wanted: Vec<PictureKey>,
    /// Pictures that could not be made, and at which revision.
    failed: HashSet<(PictureKey, u64)>,
    /// The note box's own text, and its step.
    note: String,
    note_for: Option<StepId>,
    /// A text block's own text, and its block.
    text: String,
    text_for: Option<BlockId>,
    /// The tool the object toolbar has chosen.
    tool: PageTool,
    /// Words being edited on the page, and their block.
    editing: Option<(BlockId, String)>,
    /// Page setup, open over a document.
    setup: Option<(DocumentId, PageSetup)>,
    camera: Option<CameraEdit>,
    /// Preview: a page on the spread shown, how far it is zoomed in (1 fits),
    /// and whether the print guides are hidden.
    spread: usize,
    spread_zoom: f32,
    no_guides: bool,
    export: ExportState,
    /// Source revisions rebuilt from the log, by fingerprint; `None` for one
    /// that could not be.
    frozen: HashMap<u64, Option<Arc<Model>>>,
    /// Image files' pictures, by their bytes' digest; `None` for one that
    /// could not be decoded.
    files: HashMap<u64, Option<(egui::TextureHandle, (u32, u32))>>,
    /// Image files to decode the next time pictures are made.
    files_wanted: Vec<(u64, ins::ImageData)>,
    /// Each model's connections and parts read for lifting new parts out:
    /// by source, and for the model as it is (source 0) by its revision.
    joins: HashMap<(u64, u64), Arc<(ins::Joins, ins::lift::LiftIndex)>>,
    /// The builder's words on a step's parts, by the lift key they make.
    lift_words: HashMap<u64, Arc<Vec<ins::PartLift>>>,
    /// Lifted pictures' arrows, by picture and the revision they are of.
    overlays: HashMap<(PictureKey, u64), Arc<LiftOverlay>>,
    /// The lift checks of the open document, and what they were found for.
    lift_checks: Option<(u64, Vec<Finding>)>,
}

impl ManualView {
    /// Open a document in a mode.
    fn open(&mut self, id: DocumentId, mode: Mode) {
        self.open = Some(id);
        self.mode = mode;
        self.page = None;
        self.block = None;
        self.editing = None;
        self.tool = PageTool::Select;
    }
}

/// A colour as an earlier step's parts are drawn in Steps: towards grey.
pub fn dimmed(c: [f32; 4]) -> [f32; 4] {
    // The renderer's own, so that a printed part's print is pushed back by
    // exactly as much (`litor_render::FLAG_DIMMED`).
    litor_render::dimmed(c)
}

/// A picture's size in pixels for an export at this resolution.
fn print_size(rect: RectMm, px_per_mm: f32) -> (u32, u32) {
    let (w, h) = (rect.w * px_per_mm, rect.h * px_per_mm);
    let shrink = (PRINT_PICTURE_MAX / w.max(h).max(1.0)).min(1.0);
    (((w * shrink).round() as u32).max(16), ((h * shrink).round() as u32).max(16))
}

fn camera_bits(c: Option<[f32; 6]>) -> Option<[u32; 6]> {
    c.map(|c| c.map(f32::to_bits))
}

/// Where a page's model pictures come from: the model through a step (or
/// finished), from a view, in a rectangle of paper, of one assembly, drawn
/// with a look.
type PictureFn<'a> =
    dyn FnMut(&mut LitorApp, Option<StepId>, Option<[f32; 6]>, RectMm, Option<SubmodelId>, Look) -> Picture + 'a;

/// A lifted step picture's arrows, asked for with what its picture was:
/// the step, its view, its rectangle of paper and its look.
type ArrowsFn<'a> = dyn FnMut(&mut LitorApp, StepId, Option<[f32; 6]>, RectMm, Look) -> Vec<[[f32; 2]; 2]> + 'a;

/// The longest side an image from a file is drawn at on screen.
const FILE_PICTURE_MAX: u32 = 1600;

/// What a block resolves to before its pictures are asked for: everything
/// read from the model, nothing yet drawn.
enum Want {
    Step {
        number: usize,
        style: ins::BlockStyle,
        parts: Vec<PartsLine>,
        /// The finished copy a placing step holds, and the square it is
        /// drawn in.
        assembly: Option<(ins::Assembly, RectMm)>,
        picture: RectMm,
        camera: Option<[f32; 6]>,
        step: StepId,
        look: Look,
        /// The builder's words on the step's parts, when it lifts them.
        words: Vec<ins::PartLift>,
    },
    /// A sub-build's frame: one copy's steps, each with its number, its
    /// parts and the rectangle of its picture.
    Sub { times: usize, copy: SubmodelId, steps: Vec<(usize, StepId, Vec<PartsLine>, RectMm)>, look: Look },
    /// A picture from a file the document carries.
    File { image: ins::ImageId, keep_aspect: bool },
    Image { step: Option<StepId>, camera: Option<[f32; 6]>, rect: RectMm },
    PartsList(Vec<PartsLine>),
    Ready(BlockWhat),
}

/// The longest side an image from a file is carried at: 200 mm at 300 dpi,
/// more than any block on a sheet needs.
const FILE_MAX_SIDE: u32 = 2400;
/// An image file no larger than this, and no wider than [`FILE_MAX_SIDE`],
/// is carried as it is; anything else is scaled and written again.
const FILE_KEEP_BYTES: usize = 6 * 1024 * 1024;

/// An image file read for an image block: its name, its size in pixels and
/// the PNG or JPEG bytes the document will carry.
#[derive(Debug, Clone, PartialEq)]
pub struct ImageFile {
    pub name: String,
    pub pixels: (u32, u32),
    pub bytes: Vec<u8>,
}

/// Read a PNG or JPEG for an image block, within the limits every image
/// Litor opens is held to (`reference::decode_image`). A small one is kept
/// as the file has it; a large one is scaled to [`FILE_MAX_SIDE`] and
/// written again — as a JPEG unless it has see-through parts. The error is
/// a sentence for the status line.
pub fn read_image_file(path: &Path) -> Result<ImageFile, String> {
    let decoded = crate::reference::decode_image(path)?;
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let format = image::guess_format(&bytes).map_err(|e| e.to_string())?;
    if !matches!(format, image::ImageFormat::Png | image::ImageFormat::Jpeg) {
        return Err(t("only PNG and JPEG images can go on a page").into());
    }
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let (w, h) = (decoded.width(), decoded.height());
    if w.max(h) <= FILE_MAX_SIDE && bytes.len() <= FILE_KEEP_BYTES {
        return Ok(ImageFile { name, pixels: (w, h), bytes });
    }
    let scaled = if w.max(h) > FILE_MAX_SIDE {
        decoded.resize(FILE_MAX_SIDE, FILE_MAX_SIDE, image::imageops::FilterType::Lanczos3)
    } else {
        decoded
    };
    let mut out = std::io::Cursor::new(Vec::new());
    let see_through = scaled.color().has_alpha() && scaled.to_rgba8().pixels().any(|p| p[3] < 255);
    let written = if see_through {
        scaled.to_rgba8().write_to(&mut out, image::ImageFormat::Png)
    } else {
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, JPEG_QUALITY).encode_image(&scaled.to_rgb8())
    };
    written.map_err(|e| e.to_string())?;
    let bytes = out.into_inner();
    if bytes.len() > ins::images::MAX_IMAGE_BYTES {
        return Err(t("the image is still too large once scaled down").into());
    }
    Ok(ImageFile { name, pixels: (scaled.width(), scaled.height()), bytes })
}

/// A carried image's picture, at most `max_side` pixels on its longer side.
pub fn decode_file_picture(bytes: &[u8], max_side: u32) -> Result<egui::ColorImage, String> {
    let decoded = crate::reference::decode_image_bytes(bytes)?;
    let decoded = if decoded.width().max(decoded.height()) > max_side {
        decoded.resize(max_side, max_side, image::imageops::FilterType::Triangle)
    } else {
        decoded
    };
    let rgba = decoded.to_rgba8();
    Ok(egui::ColorImage::from_rgba_unmultiplied([rgba.width() as usize, rgba.height() as usize], rgba.as_raw()))
}

/// "Voltron - Full build".
fn file_stem(model: &str, doc: &str) -> String {
    let clean = |s: &str| s.chars().map(|c| if matches!(c, '/' | ':' | '\\') { '-' } else { c }).collect::<String>();
    format!("{} - {}", clean(model.trim()), clean(doc.trim()))
}

/// The sentence Review changes shows for a change, in the words of the
/// interface (`Change::describe` is the English).
fn describe(change: &Change) -> String {
    let parts = |n: u32| plural(n as usize, "{n} part", "{n} parts");
    match change {
        Change::Added { number, parts: n } => tf("New step {number} · {parts}", &[("number", number), ("parts", &parts(*n))]),
        Change::Removed { name } => {
            // A step that had no name of its own is "A step", in English.
            let name = if name == "A step" { t("A step") } else { name.as_str() };
            tf("{name} is no longer in the model", &[("name", &name)])
        }
        Change::Gained { number, parts: n } => tf("+{parts} in step {number}", &[("number", number), ("parts", &parts(*n))]),
        Change::Lost { number, parts: n } => tf("Step {number} lost {parts}", &[("number", number), ("parts", &parts(*n))]),
        Change::Swapped { number } => tf("Step {number} has other parts", &[("number", number)]),
        Change::Renamed { numbers } => match numbers.as_slice() {
            [one] => tf("Step {n} renamed", &[("n", one)]),
            [a, b] => tf("Steps {a} and {b} renamed", &[("a", a), ("b", b)]),
            many => tf("{n} steps renamed", &[("n", &many.len())]),
        },
        Change::Reordered => t("The steps are in another order").into(),
    }
}

fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

impl LitorApp {
    // -- reading ---------------------------------------------------------------

    fn manual_index(&self) -> Option<usize> {
        let id = self.manual.open?;
        self.manuals.iter().position(|d| d.id == id)
    }

    fn manual_doc(&self) -> Option<&InstructionDocument> {
        self.manual_index().map(|i| &self.manuals[i])
    }

    /// A document is open, rather than the documents page.
    pub(super) fn manual_is_open(&self) -> bool {
        self.manual_index().is_some()
    }

    /// Preview is showing, with its flip control in the bottom panel.
    pub(super) fn manual_previewing(&self) -> bool {
        self.tab == Tab::Instructions && self.manual_is_open() && self.manual.mode == Mode::Preview
    }

    /// Steps: what the step adds is marked.
    pub(super) fn manual_highlights_new(&self) -> bool {
        self.manual.mode == Mode::Steps && self.manual_doc().is_none_or(|d| d.highlight_new)
    }

    /// Steps: this part, from an earlier step, is drawn pushed back.
    pub(super) fn manual_dims(&self, inst: &litor_model::PartInstance) -> bool {
        if self.tab != Tab::Instructions || self.manual.mode != Mode::Steps {
            return false;
        }
        if !self.manual_doc().is_some_and(|d| d.dim_earlier) {
            return false;
        }
        let model = self.workspace.model();
        let current = model.step_index(self.current_step).unwrap_or(0);
        model.part_step_index(inst).is_some_and(|i| i < current)
    }

    /// The step's number in the build, from 1.
    fn step_number(&self, step: StepId) -> Option<usize> {
        self.workspace.model().step_index(step).map(|i| i + 1)
    }

    /// The number the pages print for each step: the build's own, less the
    /// steps that add nothing and so have no page, and less those built only
    /// inside a sub-build's frame. See [`InstructionDocument::numbers`].
    fn printed_numbers(&self) -> HashMap<StepId, usize> {
        match self.manual_doc() {
            Some(doc) => doc.numbers(self.workspace.model()).main,
            None => ins::printed_numbers(self.workspace.model()),
        }
    }

    /// Open a step in Steps: the current step, seen from its saved view, or
    /// framed on what is built by then from the angle its picture is taken
    /// from — what the viewport shows is what the page prints.
    pub(super) fn manual_go_to_step(&mut self, step: StepId) {
        self.go_to_step(step);
        let model = self.workspace.model();
        if model.step(step).is_some_and(|s| s.camera.is_some()) || self.camera_locked() {
            return;
        }
        let Some(last) = model.step_index(step) else { return };
        let bounds = model
            .iter()
            .filter(|i| model.part_step_index(i).is_some_and(|n| n <= last))
            .map(|i| i.aabb(self.catalog.size(i.part).extent()))
            .reduce(|a, b| a.union(b));
        if let Some(b) = bounds {
            let (w, h) = self.renderer.size();
            let default = crate::camera::OrbitCamera::default();
            self.camera.yaw = default.yaw;
            self.camera.pitch = default.pitch;
            self.camera.frame(glam::Vec3::from(b.min), glam::Vec3::from(b.max), w as f32 / h.max(1) as f32);
        }
    }

    // -- changing a document -------------------------------------------------

    /// Change the open document, as one undoable step. `key` folds
    /// consecutive changes of the same thing into one, as a slider does.
    pub(super) fn manual_edit(&mut self, label: &'static str, key: u64, change: impl FnOnce(&mut InstructionDocument, &litor_model::Model)) {
        let Some(index) = self.manual_index() else { return };
        self.side_edit(label, key);
        change(&mut self.manuals[index], self.workspace.model());
        self.touched();
    }

    /// A title no other document has: "Full build", "Full build 2".
    fn unused_title(&self, base: &str) -> String {
        let taken = |t: &str| self.manuals.iter().any(|d| d.title == t);
        if !taken(base) {
            return base.to_owned();
        }
        (2..).map(|n| format!("{base} {n}")).find(|t| !taken(t)).unwrap_or_else(|| base.to_owned())
    }

    fn next_document_id(&self) -> DocumentId {
        DocumentId(self.manuals.iter().map(|d| d.id.0 + 1).max().unwrap_or(0))
    }

    /// Add a document and open it.
    fn manual_add(&mut self, mut doc: InstructionDocument, mode: Mode) {
        doc.id = self.next_document_id();
        doc.source.revision = self.doc_revision_saved;
        self.side_edit("New instructions", 0);
        let id = doc.id;
        let title = doc.title.clone();
        self.manuals.push(doc);
        self.touched();
        self.manual.open(id, mode);
        self.status = tf("{title} made from {n} steps.", &[("title", &title), ("n", &self.workspace.model().steps().len())]);
    }

    fn docs_action(&mut self, action: DocsAction) {
        match action {
            DocsAction::Create(template) => {
                // A manual is printed in the language it is made in; its own
                // words (the parts heading, a one-section name) follow it.
                let lang = crate::i18n::current();
                let mut doc = ins::create_from_steps(self.workspace.model(), template);
                doc.language = view::manual_language_name(lang).into();
                doc.relabel(&view::relabel_pairs(crate::i18n::Lang::En, lang));
                doc.title = self.unused_title(t("Full build"));
                if let Some(cover) = doc.pages.first_mut()
                    && let Some(text) = cover.blocks.iter_mut().find_map(|b| match &mut b.kind {
                        BlockKind::Text { text } => Some(text),
                        _ => None,
                    })
                {
                    *text = self.model_name();
                }
                let laid = doc.pages.iter().map(|p| p.steps().count()).sum::<usize>();
                let empty = ins::empty_steps(self.workspace.model()).len();
                self.manual_add(doc, Mode::Pages);
                // Said once, here: the outline still marks each of them.
                if empty > 0 {
                    self.status = tf(
                        "{title} made from {n} steps · {left}.",
                        &[
                            ("title", &self.manuals.last().map(|d| d.title.clone()).unwrap_or_default()),
                            ("n", &laid),
                            ("left", &plural(empty, "{n} empty step left out", "{n} empty steps left out")),
                        ],
                    );
                }
            }
            DocsAction::Blank => {
                let mut doc = InstructionDocument::blank(self.workspace.model());
                doc.language = view::manual_language_name(crate::i18n::current()).into();
                doc.title = self.unused_title(t("Untitled instructions"));
                self.manual_add(doc, Mode::Pages);
            }
            DocsAction::Open(id) => self.manual.open(id, Mode::Pages),
            DocsAction::Review(id) => self.manual.review = Some(id),
            DocsAction::Duplicate(id) => {
                let Some(doc) = self.manuals.iter().find(|d| d.id == id).cloned() else { return };
                let mut copy = doc;
                copy.id = self.next_document_id();
                copy.title = self.unused_title(&tf("{name} copy", &[("name", &copy.title)]));
                copy.exported = None;
                self.side_edit("Duplicate instructions", 0);
                self.manuals.push(copy);
                self.touched();
            }
            DocsAction::Delete(id) => {
                let Some(index) = self.manuals.iter().position(|d| d.id == id) else { return };
                self.side_edit("Delete instructions", 0);
                let gone = self.manuals.remove(index);
                self.touched();
                self.status = tf("Deleted {name} · Cmd+Z brings it back.", &[("name", &gone.title)]);
            }
            DocsAction::OpenSteps => {
                self.tab = Tab::Build;
                self.shell.show(Tab::Build, BottomTab::Steps);
            }
        }
    }

    // -- pictures --------------------------------------------------------------

    /// The size, in pixels, of a picture for a rectangle of paper.
    fn picture_size(rect: RectMm) -> (u32, u32) {
        let (w, h) = (rect.w * PICTURE_PX_PER_MM, rect.h * PICTURE_PX_PER_MM);
        let shrink = (PICTURE_MAX / w.max(h).max(1.0)).min(1.0);
        // Rounded to eights so a block nudged by a millimetre keeps its picture.
        let round = |v: f32| (((v * shrink) / 8.0).round() as u32 * 8).max(32);
        (round(w), round(h))
    }

    /// The revision a document's pictures are drawn from, when it is not the
    /// model as it is: its fingerprint and the model rebuilt at it.
    ///
    /// A document in step with the model, or one made before the model was
    /// ever saved, draws the live model. Otherwise its source revision is
    /// rebuilt from the build log once, and kept only if its steps are what
    /// the document was made from.
    fn frozen_source(&mut self, doc: &InstructionDocument) -> Option<(u64, Arc<Model>)> {
        if doc.source.revision == 0 || self.document.is_none() || doc.is_current(self.workspace.model()) {
            return None;
        }
        let fp = doc.source.fingerprint();
        if let Some(found) = self.manual.frozen.get(&fp) {
            return found.clone().map(|m| (fp, m));
        }
        let rebuilt = self.rebuild_revision(doc.source.revision).ok().filter(|m| doc.source.matches(m)).map(Arc::new);
        self.manual.frozen.insert(fp, rebuilt.clone());
        rebuilt.map(|m| (fp, m))
    }

    /// Whether a document's pictures show the model as it is although its
    /// steps have moved on: the note the document bar carries.
    fn pictures_follow_model(&mut self, doc: &InstructionDocument) -> bool {
        !doc.is_current(self.workspace.model()) && self.frozen_source(doc).is_none()
    }

    /// A picture of the model through `step` (finished, with `None`), from
    /// a view or framed to fit. Asked for this frame; one that is out of date
    /// is shown until its new one is made.
    #[allow(clippy::too_many_arguments)]
    fn manual_picture(
        &mut self,
        step: Option<StepId>,
        camera: Option<[f32; 6]>,
        size: (u32, u32),
        source: u64,
        only: Option<SubmodelId>,
        look: Look,
        first: bool,
    ) -> Picture {
        let key = PictureKey { step, camera: camera_bits(camera), size, source, only: only.map(|s| s.0), look };
        let revision = if source != 0 { FROZEN } else { self.workspace.revision() };
        let made = self.manual.pictures.get(&key);
        let fresh = made.is_some_and(|m| m.revision == revision);
        if !fresh && !self.manual.failed.contains(&(key, revision)) && !self.manual.wanted.contains(&key) {
            if first {
                self.manual.wanted.insert(0, key);
            } else {
                self.manual.wanted.push(key);
            }
        }
        match made {
            Some(m) => Picture::Ready(m.texture.id(), vec2(size.0 as f32, size.1 as f32)),
            None => Picture::Pending,
        }
    }

    /// Where a frozen picture is kept: beside the build log, under the
    /// source fingerprint.
    fn picture_file(&self, key: PictureKey) -> Option<PathBuf> {
        if key.source == 0 {
            return None;
        }
        let dir = crate::storage::log_dir(self.document.as_ref()?)?;
        let camera = key.camera.map_or(0, |c| {
            c.iter().fold(0xcbf2_9ce4_u32, |h, v| (h ^ v).wrapping_mul(0x0100_0193))
        });
        let mut step = key.step.map_or_else(|| "model".to_owned(), |s| format!("step{}", s.0));
        if let Some(only) = key.only {
            step.push_str(&format!("-sub{only}"));
        }
        step.push_str(&key.look.suffix());
        Some(dir.join("instructions").join(format!("{:016x}", key.source)).join(format!(
            "{step}-{}x{}-{camera:08x}.png",
            key.size.0, key.size.1
        )))
    }

    /// A frozen picture read back from its file, if it was kept.
    fn read_kept_picture(&self, key: PictureKey) -> Option<Vec<u8>> {
        let path = self.picture_file(key)?;
        let image = image::load_from_memory(&std::fs::read(path).ok()?).ok()?.to_rgba8();
        (image.dimensions() == key.size).then(|| image.into_raw())
    }

    /// Make the most wanted picture, one a frame, and ask for another frame
    /// while any are left.
    fn manual_pictures(&mut self, ctx: &egui::Context) {
        self.manual_file_pictures(ctx);
        let wanted = std::mem::take(&mut self.manual.wanted);
        let Some(key) = wanted.first().copied() else { return };
        let revision = if key.source != 0 { FROZEN } else { self.workspace.revision() };
        let pixels = self.read_kept_picture(key).or_else(|| {
            let made = self.render_manual_picture(key)?;
            if let Some(path) = self.picture_file(key)
                && let Ok(png) = crate::ui::photo::encode_png(&made, key.size.0, key.size.1)
            {
                let _ = path.parent().map(std::fs::create_dir_all);
                let _ = std::fs::write(path, png);
            }
            Some(made)
        });
        match pixels {
            Some(pixels) => {
                let image = egui::ColorImage::from_rgba_unmultiplied([key.size.0 as usize, key.size.1 as usize], &pixels);
                let name = format!("litor.manual.{:?}.{}x{}{}", key.step.map(|s| s.0), key.size.0, key.size.1, key.look.suffix());
                let texture = ctx.load_texture(name, image, egui::TextureOptions::LINEAR);
                self.manual.pictures.insert(key, Made { revision, texture });
                // Pictures of a model that has moved on, at sizes no block
                // has any more, are let go once there are many.
                if self.manual.pictures.len() > 160 {
                    let now = self.workspace.revision();
                    self.manual.pictures.retain(|_, m| m.revision == now || m.revision == FROZEN);
                }
            }
            None => {
                self.manual.failed.retain(|(_, at)| *at == revision || *at == FROZEN);
                self.manual.failed.insert((key, revision));
            }
        }
        if wanted.len() > 1 {
            ctx.request_repaint();
        }
    }

    /// The model a picture is of: a document's source revision, or the
    /// model as it is.
    fn picture_model(&self, source: u64) -> Option<Arc<Model>> {
        if source == 0 {
            return None;
        }
        self.manual.frozen.get(&source).cloned().flatten()
    }

    /// A picture's step lifted out, when its look lifts it: the model it is
    /// of, that model's connections (worked out once a revision) and the
    /// builder's words its look was made with.
    fn lift_of(&mut self, key: PictureKey) -> Option<ins::StepLift> {
        Some(self.lift_with_index(key)?.0)
    }

    /// The same, and the model read for lifting, whose boxes frame the
    /// picture.
    fn lift_with_index(&mut self, key: PictureKey) -> Option<(ins::StepLift, Arc<(ins::Joins, ins::lift::LiftIndex)>)> {
        let step = key.step?;
        if key.look.lift == 0 {
            return None;
        }
        let frozen = self.picture_model(key.source);
        if key.source != 0 && frozen.is_none() {
            return None;
        }
        let revision = if key.source != 0 { FROZEN } else { self.workspace.revision() };
        let model: &Model = frozen.as_deref().unwrap_or(self.workspace.model());
        let catalog = &self.catalog;
        // The model as it was a revision ago is not asked about again.
        self.manual.joins.retain(|(source, at), _| *source != 0 || *at == revision);
        let read = self
            .manual
            .joins
            .entry((key.source, revision))
            .or_insert_with(|| {
                let aabb = |i: &litor_model::PartInstance| i.aabb(catalog.size(i.part).extent());
                Arc::new((ins::Joins::of(model, catalog), ins::lift::LiftIndex::new(model, &aabb)))
            })
            .clone();
        let words = self.manual.lift_words.get(&key.look.lift).cloned().unwrap_or_default();
        let lift = ins::lift::lift_step_in(model, &read.1, step, &read.0, &words);
        Some((lift, read))
    }

    /// A lifted picture's arrows and whether anything runs off it, seen
    /// through the camera the picture is taken with. Worked out once a
    /// picture and revision.
    fn lift_overlay(&mut self, key: PictureKey) -> Option<Arc<LiftOverlay>> {
        if key.look.lift == 0 || key.step.is_none() {
            return None;
        }
        let revision = if key.source != 0 { FROZEN } else { self.workspace.revision() };
        if let Some(found) = self.manual.overlays.get(&(key, revision)) {
            return Some(found.clone());
        }
        let (lift, read) = self.lift_with_index(key)?;
        let frozen = self.picture_model(key.source);
        let model: &Model = frozen.as_deref().unwrap_or(self.workspace.model());
        // What the picture frames, without laying out every part in it: the
        // same box `picture_subject` makes, from the model read once.
        let bounds = match (key.only, key.step.and_then(|s| model.step_index(s))) {
            (None, Some(at)) => read.1.bounds_through(at, &lift),
            _ => self.picture_subject(model, key.step, key.only.map(SubmodelId), key.look, Some(&lift))?.1,
        };
        let scene = litor_photo::Scene::default();
        let aspect = key.size.0 as f32 / key.size.1.max(1) as f32;
        let camera = Self::picture_camera(&scene, key.camera.map(|b| b.map(f32::from_bits)), bounds?, aspect);

        let overlay = Arc::new(project_lift(&lift, camera.view_projection(aspect), aspect));
        if self.manual.overlays.len() > 600 {
            let now = self.workspace.revision();
            self.manual.overlays.retain(|(_, at), _| *at == now || *at == FROZEN);
        }
        self.manual.overlays.insert((key, revision), overlay.clone());
        Some(overlay)
    }

    /// The step blocks of a document whose lifted parts or arrows run off
    /// their picture, as checks. Found again only when something they
    /// depend on changes: the blocks that lift, their places and views,
    /// the builder's words, and the model.
    fn lift_findings(&mut self, doc: &InstructionDocument) -> Vec<Finding> {
        use std::hash::{Hash, Hasher};
        let lifting = |b: &ins::PageBlock| doc.lifts(b);
        if !doc.pages.iter().flat_map(|p| &p.blocks).any(lifting) {
            self.manual.lift_checks = None;
            return Vec::new();
        }
        let frozen = self.frozen_source(doc);
        let source = frozen.as_ref().map_or(0, |(fp, _)| *fp);
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (doc.id, source, if source == 0 { self.workspace.revision() } else { 0 }).hash(&mut h);
        for l in &doc.lifts {
            (l.part, l.flip, l.stay, l.distance.map(f32::to_bits)).hash(&mut h);
        }
        for block in doc.pages.iter().flat_map(|p| &p.blocks).filter(|b| lifting(b)) {
            let r = block.rect;
            (block.id, block.kind.step(), [r.x, r.y, r.w, r.h].map(f32::to_bits)).hash(&mut h);
            (block.style.camera.map(|c| c.map(f32::to_bits)), block.style.show_number, block.style.show_parts, block.style.parts_at as u8).hash(&mut h);
            (&block.style.hidden_parts, block.style.pieces.parts.map(|s| s.map(f32::to_bits))).hash(&mut h);
        }
        let key = h.finish();
        if let Some((at, found)) = &self.manual.lift_checks
            && *at == key
        {
            return found.clone();
        }
        let model: Arc<Model> = frozen.map_or_else(|| Arc::new(self.workspace.model().clone()), |(_, m)| m);
        let numbers = doc.numbers(&model);
        let boxes = ins::subbuild::Boxes::new(doc, &model);
        let words = doc.lift_words_by_step(&model);
        let mut wanted = Vec::new();
        for (index, page) in doc.pages.iter().enumerate() {
            for block in page.blocks.iter().filter(|b| lifting(b)) {
                let BlockKind::Step { step } = block.kind else { continue };
                let Some(number) = numbers.main.get(&step).copied() else { continue };
                let layout = view::step_layout(block.rect, &block.style, number, boxes.block_tiles(step, &block.style).len());
                let camera = block.style.camera.or_else(|| model.step(step).and_then(|s| s.camera));
                let words = words.get(&step).cloned().unwrap_or_default();
                let look = Look { lift: ins::lift::lift_key_of(&words), ..Look::of(doc) };
                let picture = PictureKey { step: Some(step), camera: camera_bits(camera), size: Self::picture_size(layout.picture), source, only: None, look };
                wanted.push((page.id, index, block.id, number, picture, words));
            }
        }
        let mut found = Vec::new();
        for (page, index, block, number, picture, words) in wanted {
            self.manual.lift_words.entry(picture.look.lift).or_insert_with(|| Arc::new(words));
            if self.lift_overlay(picture).is_some_and(|o| o.leaves) {
                found.push(ins::checks::lift_leaves_picture(page, index + 1, block, number));
            }
        }
        self.manual.lift_checks = Some((key, found.clone()));
        found
    }

    /// The parts built through a step (or all of them), grouped for the
    /// renderer, and their bounds; with `only`, just those in that assembly.
    /// Through a step, `look` marks what it adds and pushes back the rest.
    fn picture_subject(
        &self,
        model: &Model,
        step: Option<StepId>,
        only: Option<SubmodelId>,
        look: Look,
        lift: Option<&ins::StepLift>,
    ) -> Option<crate::ui::photo::Subject> {
        let last = match step {
            Some(step) => Some(model.step_index(step)?),
            None => None,
        };
        let mut grouped: HashMap<PartId, Vec<litor_render::Instance>> = HashMap::new();
        let mut bounds: Option<litor_model::Aabb> = None;
        for inst in model.iter() {
            let built = model.part_step_index(inst);
            if let Some(last) = last
                && built.is_some_and(|i| i > last)
            {
                continue;
            }
            if only.is_some_and(|o| !model.submodel_contains(o, inst.submodel)) {
                continue;
            }
            let extent = self.catalog.size(inst.part).extent();
            let offset = lift.and_then(|l| l.offset(inst.id));
            let b = lifted_box(inst.aabb(extent), offset);
            bounds = Some(bounds.map_or(b, |acc| acc.union(b)));
            let colour = self.catalog.color(inst.color);
            let (rgba, flags) = match (last, built) {
                (Some(last), Some(built)) => look.paint(colour.linear(), built, last),
                _ => (colour.linear(), 0),
            };
            let mut matrix = inst.model_matrix(extent);
            if let Some(o) = offset {
                matrix[12] += o.x;
                matrix[13] += o.y;
                matrix[14] += o.z;
            }
            let instance =
                litor_render::Instance::new(matrix, rgba, flags).with_material(litor_render::material_of(colour.material));
            self.each_drawn(inst, instance, &mut |drawn, i| grouped.entry(drawn).or_default().push(i));
        }
        Some((grouped, Some(bounds?)))
    }

    /// The camera a picture is taken from: the saved view, or framed on what
    /// it shows.
    fn picture_camera(scene: &litor_photo::Scene, camera: Option<[f32; 6]>, bounds: litor_model::Aabb, aspect: f32) -> crate::camera::OrbitCamera {
        let mut orbit = crate::camera::OrbitCamera { fov_y: scene.lens.vertical_fov(), ..Default::default() };
        match camera {
            Some(c) => {
                orbit.target = glam::Vec3::new(c[0], c[1], c[2]);
                orbit.yaw = c[3];
                orbit.pitch = c[4];
                orbit.distance = c[5];
            }
            None => orbit.frame(glam::Vec3::from(bounds.min), glam::Vec3::from(bounds.max), aspect),
        }
        orbit
    }

    /// Render one picture: the model as built through the step, unposed and
    /// every part shown, cut out of its background.
    fn render_manual_picture(&mut self, key: PictureKey) -> Option<Vec<u8>> {
        let frozen = self.picture_model(key.source);
        if key.source != 0 && frozen.is_none() {
            return None;
        }
        let lift = self.lift_of(key);
        let model: &Model = frozen.as_deref().unwrap_or(self.workspace.model());
        let subject = self.picture_subject(model, key.step, key.only.map(SubmodelId), key.look, lift.as_ref())?;
        let bounds = subject.1?;
        let mut scene = litor_photo::Scene::default();
        // Cut out, so the picture is printed on the page's own white.
        scene.backdrop = litor_photo::Backdrop::Transparent;
        let aspect = key.size.0 as f32 / key.size.1.max(1) as f32;
        let camera = Self::picture_camera(&scene, key.camera.map(|b| b.map(f32::from_bits)), bounds, aspect);
        crate::ui::photo::render_photo(&self.device, &self.queue, &self.catalog, &subject, &scene, &camera, key.size, None).ok()
    }

    /// One part in its colour, for an exported parts box.
    fn render_part_picture(&self, part: PartId, colour: u16) -> Option<Vec<u8>> {
        let extent = self.catalog.size(part).extent();
        let inst = litor_model::PartInstance::on_grid(
            litor_model::PartInstanceId(0),
            part,
            colour,
            litor_model::Pos::new(0, 0, 0),
            litor_model::Orientation::IDENTITY,
            StepId::FIRST,
        );
        let c = self.catalog.color(colour);
        let grouped = HashMap::from([(
            part,
            vec![litor_render::Instance::new(inst.model_matrix(extent), c.linear(), 0).with_material(litor_render::material_of(c.material))],
        )]);
        let bounds = inst.aabb(extent);
        let mut scene = litor_photo::Scene::default();
        scene.backdrop = litor_photo::Backdrop::Transparent;
        let camera = Self::picture_camera(&scene, None, bounds, 1.0);
        crate::ui::photo::render_photo(
            &self.device,
            &self.queue,
            &self.catalog,
            &(grouped, Some(bounds)),
            &scene,
            &camera,
            (PRINT_PART, PRINT_PART),
            None,
        )
        .ok()
    }

    /// A part's picture for a parts box, asked for if it is not drawn yet.
    fn part_picture(&mut self, part: PartId) -> Option<egui::TextureId> {
        let texture = self.thumbnails.get(part);
        if texture.is_none() {
            self.thumbnails.request(part);
        }
        texture
    }

    /// A page read against a model: everything but its pictures.
    fn plan_sheet(&self, doc: &InstructionDocument, index: usize, model: &Model) -> Vec<(BlockId, RectMm, Want)> {
        let page = &doc.pages[index];
        let editing = self.manual.editing.as_ref().map(|(id, _)| *id);
        let numbers = doc.numbers(model);
        let words = doc.lift_words_by_step(model);
        page.blocks
            .iter()
            .map(|block| {
                let want = match &block.kind {
                    BlockKind::Step { step } => match numbers.main.get(step).copied() {
                        None => Want::Ready(BlockWhat::Missing),
                        Some(number) => {
                            let tiles = doc.block_tiles(model, *step, &block.style);
                            let layout = view::step_layout(block.rect, &block.style, number, tiles.len());
                            let camera = block.style.camera.or_else(|| model.step(*step).and_then(|s| s.camera));
                            let assembly = tiles.assembly.map(|a| (a, RectMm::new(0.0, 0.0, ins::layout::PART_MM, ins::layout::PART_MM)));
                            let words = words.get(step).cloned().unwrap_or_default();
                            let lift = if doc.lifts(block) { ins::lift::lift_key_of(&words) } else { 0 };
                            let look = Look { lift, ..Look::of(doc) };
                            Want::Step {
                                number,
                                style: block.style.clone(),
                                parts: tiles.lines,
                                assembly,
                                picture: layout.picture,
                                camera,
                                step: *step,
                                look,
                                words,
                            }
                        }
                    },
                    BlockKind::SubBuild { steps, copies, .. } => match copies.first().map(|c| SubmodelId(*c)) {
                        Some(copy) if steps.iter().all(|s| model.step_index(*s).is_some()) => {
                            let frame = ins::layout::sub_build_layout(block.rect, steps.len());
                            let laid = steps
                                .iter()
                                .zip(&frame.panels)
                                .map(|(step, panel)| {
                                    let number = numbers.sub.get(step).copied().unwrap_or(1);
                                    let lines = ins::subbuild::copy_lines(model, *step, copy);
                                    let at = ins::layout::step_layout_sized(*panel, &ins::BlockStyle::default(), number, lines.len(), ins::layout::SUB_NUMBER_MM);
                                    (number, *step, lines, at.picture)
                                })
                                .collect();
                            Want::Sub { times: copies.len(), copy, steps: laid, look: Look::of(doc) }
                        }
                        _ => Want::Ready(BlockWhat::Missing),
                    },
                    BlockKind::Text { text } => Want::Ready(BlockWhat::Text {
                        text: if editing == Some(block.id) { String::new() } else { text.clone() },
                        pt: block.style.text_pt,
                    }),
                    BlockKind::Callout { text } => Want::Ready(BlockWhat::Callout {
                        text: if editing == Some(block.id) { String::new() } else { text.clone() },
                        pt: block.style.text_pt,
                    }),
                    BlockKind::PartsList { step, from } => Want::PartsList(ins::parts_list_shown(model, *step, *from, block.rect)),
                    BlockKind::Image { step } => {
                        if step.is_some_and(|s| model.step_index(s).is_none()) {
                            Want::Ready(BlockWhat::Missing)
                        } else {
                            let camera = block.style.camera.or_else(|| step.and_then(|s| model.step(s)).and_then(|s| s.camera));
                            Want::Image { step: *step, camera, rect: block.rect }
                        }
                    }
                    BlockKind::Arrow { from, to } => {
                        let (weight_pt, ends) = doc.styles.arrow(&block.style);
                        Want::Ready(BlockWhat::Arrow { from: *from, to: *to, curve: block.style.curve, weight_pt, ends })
                    }
                    BlockKind::Shape => Want::Ready(match block.ruler_studs() {
                        Some(studs) => BlockWhat::Ruler { studs },
                        None => BlockWhat::Shape,
                    }),
                    BlockKind::Turn { clockwise, .. } => {
                        let (weight_pt, _) = doc.styles.arrow(&block.style);
                        Want::Ready(BlockWhat::Turn { clockwise: *clockwise, weight_pt })
                    }
                    BlockKind::ImageFile { image } => Want::File { image: *image, keep_aspect: block.style.keep_aspect },
                };
                (block.id, block.rect, want)
            })
            .collect()
    }

    /// A planned page made into a sheet, its pictures and parts asked of
    /// `picture` and `part`.
    fn sheet_from_plan(
        &mut self,
        doc: &InstructionDocument,
        index: usize,
        plan: Vec<(BlockId, RectMm, Want)>,
        picture: &mut PictureFn<'_>,
        part: &mut dyn FnMut(&mut Self, PartsLine) -> Option<egui::TextureId>,
        file: &mut dyn FnMut(&mut Self, &ins::ManualImage, RectMm) -> Picture,
        arrows: &mut ArrowsFn<'_>,
    ) -> view::SheetView {
        let mut blocks = Vec::new();
        let plain = Look::default();
        for (id, rect, want) in plan {
            let what = match want {
                Want::Ready(what) => what,
                Want::Step { number, style, parts, assembly, picture: area, camera, step, look, words } => {
                    // The finished copy goes first, "×N" under it, as the
                    // picture of a part would.
                    let mut tiles: view::Callout = Vec::new();
                    if let Some((a, square)) = assembly {
                        let made = match picture(self, None, None, square, Some(a.copy), plain) {
                            Picture::Ready(texture, _) => Some(texture),
                            Picture::Pending => None,
                        };
                        tiles.push(view::Tile::new(made, a.times));
                    }
                    tiles.extend(parts.into_iter().map(|l| self.tile_of(doc, l, part)));
                    if look.lift != 0 {
                        self.manual.lift_words.entry(look.lift).or_insert_with(|| Arc::new(words));
                    }
                    // A picture left off the page is not drawn, so it is not
                    // asked for either.
                    let hidden = style.hide_picture;
                    let picture = if hidden { Picture::Pending } else { picture(self, Some(step), camera, area, None, look) };
                    let arrows = if look.lift == 0 || hidden { Vec::new() } else { arrows(self, step, camera, area, look) };
                    BlockWhat::Step { number, style, parts: tiles, picture, arrows }
                }
                Want::Sub { times, copy, steps, look } => BlockWhat::SubBuild {
                    times,
                    steps: steps
                        .into_iter()
                        .map(|(number, step, lines, area)| view::SubStep {
                            number,
                            parts: lines.into_iter().map(|l| self.tile_of(doc, l, part)).collect(),
                            picture: picture(self, Some(step), None, area, Some(copy), look),
                        })
                        .collect(),
                },
                Want::Image { step, camera, rect } => BlockWhat::Image { picture: picture(self, step, camera, rect, None, plain) },
                Want::PartsList(lines) => BlockWhat::PartsList { parts: lines.into_iter().map(|l| self.tile_of(doc, l, part)).collect() },
                Want::File { image, keep_aspect } => match doc.image(image).filter(|i| !i.data.is_empty()) {
                    Some(found) => BlockWhat::ImageFile {
                        picture: file(self, found, rect),
                        aspect: keep_aspect.then(|| found.aspect()),
                    },
                    None => BlockWhat::NoImage,
                },
            };
            blocks.push(view::BlockView { id, rect, what });
        }
        view::SheetView {
            size_mm: doc.preset.dimensions_mm(),
            number: index + 1,
            blocks,
            safe: doc.safe_area(),
            styles: doc.styles,
            lang: view::manual_lang(&doc.language),
            background: doc.pages[index].background,
            grid_mm: doc.snap_grid_mm,
        }
    }

    /// A line of a parts box or a parts list as its tile: its picture, asked
    /// of `part`, its count, and its length when the document prints them.
    fn tile_of(&mut self, doc: &InstructionDocument, line: PartsLine, part: &mut dyn FnMut(&mut Self, PartsLine) -> Option<egui::TextureId>) -> view::Tile {
        let tile = view::Tile::new(part(self, line), line.count);
        match doc.styles.show_lengths.then(|| line.length(&self.catalog)).flatten() {
            Some(length) => tile.with_length(length.label()),
            None => tile,
        }
    }

    /// A page, resolved for the screen: numbers, parts and pictures, from
    /// the document's source revision while it is kept.
    fn sheet_view(&mut self, doc: &InstructionDocument, index: usize, first: bool) -> view::SheetView {
        let frozen = self.frozen_source(doc);
        let source = frozen.as_ref().map_or(0, |(fp, _)| *fp);
        let plan = {
            let model: &Model = frozen.as_ref().map_or(self.workspace.model(), |(_, m)| m);
            self.plan_sheet(doc, index, model)
        };
        self.sheet_from_plan(
            doc,
            index,
            plan,
            &mut |app, step, camera, rect, only, look| {
                app.manual_picture(step, camera, Self::picture_size(rect), source, only, look, first)
            },
            &mut |app, line| app.part_picture(line.part),
            &mut |app, image, _| app.file_picture(image),
            &mut |app, step, camera, rect, look| {
                let key = PictureKey { step: Some(step), camera: camera_bits(camera), size: Self::picture_size(rect), source, only: None, look };
                app.lift_overlay(key).map(|o| o.arrows.clone()).unwrap_or_default()
            },
        )
    }

    // -- pictures from files ---------------------------------------------------

    /// An image file's picture for the screen: decoded once, the next time
    /// pictures are made, and kept by its bytes' digest.
    fn file_picture(&mut self, image: &ins::ManualImage) -> Picture {
        let key = image.data.digest();
        match self.manual.files.get(&key) {
            Some(Some((texture, size))) => Picture::Ready(texture.id(), vec2(size.0 as f32, size.1 as f32)),
            Some(None) => Picture::Pending,
            None => {
                if !self.manual.files_wanted.iter().any(|(k, _)| *k == key) {
                    self.manual.files_wanted.push((key, image.data.clone()));
                }
                Picture::Pending
            }
        }
    }

    /// Decode the image files asked for, into textures.
    fn manual_file_pictures(&mut self, ctx: &egui::Context) {
        for (key, data) in std::mem::take(&mut self.manual.files_wanted) {
            let made = decode_file_picture(data.bytes(), FILE_PICTURE_MAX).ok().map(|image| {
                let size = (image.size[0] as u32, image.size[1] as u32);
                (ctx.load_texture(format!("litor.manual.file.{key:016x}"), image, egui::TextureOptions::LINEAR), size)
            });
            // One that could not be decoded stays Pending, and is not tried
            // again every frame.
            self.manual.files.insert(key, made);
        }
    }

    /// "Cover", "Parts list", "Steps 8-9", "Step 10", by the numbers the
    /// pages print.
    fn page_caption(&self, doc: &InstructionDocument, index: usize, printed: &HashMap<StepId, usize>) -> String {
        let page = &doc.pages[index];
        let what = match page.layout {
            PageLayout::Cover => t("Cover").to_owned(),
            PageLayout::PartsList => t("Parts list").to_owned(),
            PageLayout::Steps { .. } | PageLayout::Blank => {
                let numbers: Vec<usize> = page.steps().filter_map(|s| printed.get(&s).copied()).collect();
                let framed = page.blocks.iter().any(|b| matches!(b.kind, BlockKind::SubBuild { .. }));
                match (numbers.iter().min(), numbers.iter().max()) {
                    (Some(a), Some(b)) if a == b => tf("Step {n}", &[("n", a)]),
                    (Some(a), Some(b)) => tf("Steps {a}-{b}", &[("a", a), ("b", b)]),
                    _ if framed => t("Sub-build").to_owned(),
                    _ if page.layout.is_steps() => t("Steps gone").to_owned(),
                    _ => t("Blank").to_owned(),
                }
            }
        };
        format!("{} · {what}", index + 1)
    }

    /// The page on the canvas: the one picked, or the page of the current
    /// step, or the first.
    fn current_page(&self, doc: &InstructionDocument) -> Option<usize> {
        self.manual
            .page
            .and_then(|id| doc.pages.iter().position(|p| p.id == id))
            .or_else(|| doc.page_of_step(self.current_step))
            .or((!doc.pages.is_empty()).then_some(0))
    }

    // -- the centre ------------------------------------------------------------

    /// The centre: the documents page, or the document bar over Steps' model,
    /// Pages' sheet or Preview's spread.
    pub(super) fn manual_centre(&mut self, ui: &mut egui::Ui) {
        ui.painter().rect_filled(ui.max_rect(), 0, theme::canvas());
        if self.manual.open.is_some() && !self.manual_is_open() {
            // Its document was deleted or undone away.
            self.manual.open = None;
        }
        if !self.manual_is_open() {
            self.documents_page(ui);
            self.manual_pictures(ui.ctx());
            return;
        }
        let Some(doc) = self.manual_doc().cloned() else { return };
        let title = format!("{} · {}", self.model_name(), doc.title);
        let meta = view::meta(&doc.language, doc.page_count(), doc.source.revision, Some(!self.is_dirty()));
        let note = self.pictures_follow_model(&doc).then_some(t(view::CURRENT_MODEL_NOTE));
        let bar = view::Bar {
            title: &title,
            meta: &meta,
            mode: self.manual.mode,
            template: doc.template,
            preset: doc.preset,
            zoom: (self.manual.mode == Mode::Pages).then_some(self.manual.zoom).flatten(),
            guides: !self.manual.no_guides,
            note,
        };
        if let Some(action) = view::doc_bar(ui, &bar) {
            self.bar_action(action);
        }
        match self.manual.mode {
            Mode::Steps => self.manual_steps_centre(ui),
            Mode::Pages => self.manual_pages_centre(ui, &doc),
            Mode::Preview => self.manual_preview_centre(ui, &doc),
        }
        if self.thumbnails.process(&self.device, &self.queue, &self.catalog) {
            ui.ctx().request_repaint();
        }
        self.manual_pictures(ui.ctx());
    }

    fn bar_action(&mut self, action: BarAction) {
        match action {
            BarAction::Back => {
                self.manual.open = None;
                self.manual.block = None;
                self.manual.editing = None;
            }
            BarAction::Mode(mode) => {
                self.manual.editing = None;
                let page = self.manual_doc().and_then(|d| self.current_page(d));
                if mode == Mode::Preview {
                    self.manual.spread = page.unwrap_or(0);
                }
                self.manual.mode = mode;
                if mode == Mode::Steps {
                    // The step of the page being looked at.
                    let step = self.manual_doc().and_then(|d| page.map(|i| &d.pages[i])).and_then(|p| p.steps().next());
                    if let Some(step) = step {
                        self.manual_go_to_step(step);
                    }
                    self.uploaded = None;
                }
            }
            BarAction::Template(template) => {
                self.manual_edit("Change layout", 0, |doc, model| {
                    doc.relayout(model, template);
                    // Laying out again writes its own words in English.
                    doc.relabel(&view::relabel_pairs(crate::i18n::Lang::En, view::manual_lang(&doc.language)));
                });
                self.manual.page = None;
                self.manual.block = None;
                self.status = tf("Step pages cut again · {layout}.", &[("layout", &view::template_label(template))]);
            }
            BarAction::Preset(preset) => {
                self.manual_edit("Change page size", 0, |doc, model| doc.set_preset(model, preset));
                self.status = tf("Pages on {paper}.", &[("paper", &view::preset_label(&preset))]);
            }
            BarAction::Export => self.open_manual_export(),
            BarAction::Guides(on) => self.manual.no_guides = !on,
        }
    }

    /// How the model has moved on since `doc` last followed its steps: the
    /// amber line a card and the export carry. `None` while it is in step.
    fn manual_stale_line(&self, doc: &InstructionDocument) -> Option<String> {
        let model = self.workspace.model();
        if doc.is_current(model) {
            return None;
        }
        let changed: u32 = doc
            .review(model)
            .iter()
            .map(|c| match c {
                Change::Added { parts, .. } | Change::Gained { parts, .. } | Change::Lost { parts, .. } => *parts,
                _ => 0,
            })
            .sum();
        Some(view::stale_line(self.doc_revision_saved, doc.source.revision, changed as usize))
    }

    /// What the exported pages say they were made from, in the manual's
    /// language: the revision the pictures are drawn from — the document's
    /// own when they are frozen there, else the model's last save, and
    /// "after" it while there are edits not saved yet.
    fn manual_made_from(&mut self, doc: &InstructionDocument) -> String {
        let lang = view::manual_lang(&doc.language);
        if self.frozen_source(doc).is_some() {
            return view::made_from(lang, doc.source.revision, false);
        }
        view::made_from(lang, self.doc_revision_saved, self.is_dirty())
    }

    /// INS-04: every document for the model, and the ways to make one.
    fn documents_page(&mut self, ui: &mut egui::Ui) {
        view::documents_bar(ui, self.manuals.len());
        let model = self.workspace.model();
        let needs_steps = (model.steps().len() < 2).then_some(model.len());
        let now = now_secs();
        let offset = super::import_flow::utc_offset();
        let cards: Vec<view::DocCard> = self
            .manuals
            .clone()
            .iter()
            .map(|doc| {
                let stale = self.manual_stale_line(doc);
                let cover = match self.manual_picture(None, None, COVER, 0, None, Look::default(), false) {
                    Picture::Ready(texture, size) => Some((texture, size)),
                    Picture::Pending => None,
                };
                view::DocCard {
                    id: doc.id,
                    title: doc.title.clone(),
                    tag: match doc.exported {
                        Some(at) => tf("PDF exported {when}", &[("when", &crate::ui::history::when(now, at, offset))]),
                        None => t("Draft").into(),
                    },
                    meta: view::meta(&doc.language, doc.page_count(), doc.source.revision, None),
                    stale,
                    cover,
                    model: self.model_name(),
                }
            })
            .collect();
        let name = self.model_name();
        let page = view::Documents { model: &name, cards: &cards, needs_steps };
        if let Some(action) = view::documents(ui, &page) {
            self.docs_action(action);
        }
    }

    /// INS-05's centre: BUILD's step view of the model, the step's new parts
    /// marked and the steps before it pushed back.
    fn manual_steps_centre(&mut self, ui: &mut egui::Ui) {
        if self.workspace.model().step_index(self.current_step).is_none() {
            self.current_step = self.workspace.model().first_step();
        }
        let rect = ui.available_rect_before_wrap();
        self.viewport(ui);
        let model = self.workspace.model();
        let adds = model.parts_in_step(self.current_step).count();
        let highlight = self.manual_highlights_new();
        let dim = self.manual_doc().is_some_and(|d| d.dim_earlier);
        let mut words = vec![if highlight {
            tf("+{parts} highlighted", &[("parts", &crate::ui::steps::parts(adds))])
        } else {
            format!("+{}", crate::ui::steps::parts(adds))
        }];
        if dim && model.step_index(self.current_step).is_some_and(|i| i > 0) {
            words.push(t("earlier steps dimmed").into());
        }
        let text = words.join(" · ");
        egui::Area::new(egui::Id::unique("litor.manual.chip"))
            .pivot(Align2::CENTER_TOP)
            .fixed_pos(rect.center_top() + vec2(0.0, theme::space::XL))
            .interactable(false)
            .show(ui.ctx(), |ui| view::chip(ui, &text));
    }

    /// INS-06 and INS-07's centre: the page on the canvas, and the object
    /// toolbar over it.
    fn manual_pages_centre(&mut self, ui: &mut egui::Ui, doc: &InstructionDocument) {
        let Some(index) = self.current_page(doc) else {
            crate::ui::empty_note(ui, t("This document has no pages."));
            return;
        };
        let area = ui.available_rect_before_wrap();
        let sheet = self.sheet_view(doc, index, true);
        let selected = self.manual.block.filter(|b| doc.pages[index].block(*b).is_some());
        let tool = self.manual.tool;
        let mut editing = self.manual.editing.take();
        let editing_in = editing.as_mut().filter(|(id, _)| doc.pages[index].block(*id).is_some()).map(|(id, text)| (*id, text));
        let piece = self.manual.piece.filter(|(id, _)| Some(*id) == selected).map(|(_, p)| p);
        let (action, zoom) = view::canvas(ui, view::CanvasIn { sheet: &sheet, selected, tool, editing: editing_in, piece });
        self.manual.editing = editing;
        self.manual.zoom = Some(zoom);
        let page = doc.pages[index].id;
        if let Some(action) = action {
            self.canvas_action(page, action);
        }
        // The toolbar floats over the top of the canvas, clear of the sheet.
        let picked = egui::Area::new(egui::Id::unique("litor.manual.objects"))
            .pivot(Align2::CENTER_TOP)
            .fixed_pos(area.center_top() + vec2(0.0, theme::space::XL))
            .order(egui::Order::Middle)
            .show(ui.ctx(), |ui| view::object_toolbar(ui, self.manual.tool, &[]))
            .inner;
        if let Some(tool) = picked {
            self.manual.tool = tool;
            self.manual.editing = None;
        }
    }

    /// What the page's canvas asked for, done to the open document.
    fn canvas_action(&mut self, page: PageId, action: CanvasAction) {
        match action {
            CanvasAction::Select(block) => {
                self.commit_editing();
                if self.manual.piece.is_some_and(|(id, _)| Some(id) != block) {
                    self.manual.piece = None;
                }
                self.manual.block = block;
                self.manual.page = Some(page);
            }
            CanvasAction::SelectPiece { id, piece } => {
                self.commit_editing();
                self.manual.block = Some(id);
                self.manual.page = Some(page);
                self.manual.piece = piece.map(|p| (id, p));
            }
            CanvasAction::Add(new) => self.add_block(page, new),
            CanvasAction::Place { id, rect, drag } => {
                self.manual.block = Some(id);
                self.manual_edit("Move block", drag.wrapping_mul(31).wrapping_add(u64::from(id.0)) | 1, |doc, _| {
                    doc.place_block(id, rect);
                });
            }
            CanvasAction::Piece { id, piece, rect, drag } => {
                self.manual.block = Some(id);
                self.manual.piece = Some((id, piece));
                self.manual_edit("Move piece", drag.wrapping_mul(31).wrapping_add(u64::from(id.0)) | 1, |doc, _| {
                    doc.set_piece(id, piece, Some(rect));
                });
            }
            CanvasAction::Arrow { id, from, to, drag } => {
                self.manual.block = Some(id);
                self.manual_edit("Move arrow", drag.wrapping_mul(31).wrapping_add(u64::from(id.0)) | 1, |doc, _| {
                    doc.set_arrow(id, from, to);
                });
            }
            CanvasAction::Delete(id) => self.delete_block(id),
            CanvasAction::EditText(id) => {
                let text = self
                    .manual_doc()
                    .and_then(|d| d.pages.iter().find_map(|p| p.block(id)))
                    .and_then(|b| b.kind.text().map(str::to_owned));
                if let Some(text) = text {
                    self.manual.block = Some(id);
                    self.manual.editing = Some((id, text));
                }
            }
            CanvasAction::TextDone => self.commit_editing(),
        }
    }

    /// Keep the words edited on the page, as one change.
    fn commit_editing(&mut self) {
        let Some((id, text)) = self.manual.editing.take() else { return };
        let same = self
            .manual_doc()
            .and_then(|d| d.pages.iter().find_map(|p| p.block(id)))
            .is_some_and(|b| b.kind.text() == Some(text.as_str()));
        if same {
            return;
        }
        self.manual_edit("Text", 0, |doc, _| {
            if let Some(block) = doc.block_mut(id)
                && let BlockKind::Text { text: t } | BlockKind::Callout { text: t } = &mut block.kind
            {
                *t = text;
            }
        });
        self.manual.text_for = None;
    }

    /// A block put down by the object toolbar's tool, selected, the tool
    /// back to Select; words are edited straight away.
    fn add_block(&mut self, page: PageId, new: view::NewBlock) {
        let Some(doc) = self.manual_doc() else { return };
        let step = doc.page(page).and_then(|p| p.steps().next());
        // A turn sign is by the step block it was put on, or the page's first.
        let near = doc.page(page).and_then(|p| {
            let centre = [new.rect.x + new.rect.w / 2.0, new.rect.y + new.rect.h / 2.0];
            p.blocks
                .iter()
                .filter(|b| b.rect.x <= centre[0] && centre[0] <= b.rect.x + b.rect.w && b.rect.y <= centre[1] && centre[1] <= b.rect.y + b.rect.h)
                .find_map(|b| match b.kind {
                    BlockKind::Step { step } => Some(step),
                    _ => None,
                })
                .or_else(|| p.main_steps().next())
        });
        let rect = new.rect;
        let kind = match new.tool {
            PageTool::Select => return,
            PageTool::Text => BlockKind::Text { text: "Text".into() },
            PageTool::Callout => BlockKind::Callout { text: "Note".into() },
            PageTool::Arrow => BlockKind::Arrow { from: new.from, to: new.to },
            PageTool::Image => BlockKind::Image { step },
            PageTool::Shape | PageTool::Ruler => BlockKind::Shape,
            PageTool::Turn => match near {
                Some(step) => BlockKind::Turn { step, clockwise: true },
                None => {
                    self.status = t("A turn sign goes by a step: put it on a page with a step block.").into();
                    self.manual.tool = PageTool::Select;
                    return;
                }
            },
            PageTool::File => {
                self.manual.tool = PageTool::Select;
                let Some(path) = rfd::FileDialog::new().add_filter(t("Image"), &["png", "jpg", "jpeg"]).pick_file() else {
                    return;
                };
                self.add_image_file(page, &path, rect);
                return;
            }
        };
        let rect = match kind {
            BlockKind::Turn { .. } => {
                let side = rect.w.min(rect.h).max(ins::turns::SIGN_MM.0);
                RectMm { w: side, h: side, ..rect }
            }
            _ => rect,
        };
        let new = view::NewBlock { rect, ..new };
        let words = kind.text().map(str::to_owned);
        let mut made = None;
        self.manual_edit("Add block", 0, |doc, _| {
            made = match new.tool {
                PageTool::Ruler => doc.add_ruler(page, [new.rect.x, new.rect.y], ins::layout::ruler_studs_for(new.rect.w)),
                _ => doc.add_block(page, kind, new.rect),
            };
        });
        if let Some(id) = made {
            self.manual.block = Some(id);
            self.manual.page = Some(page);
            self.manual.tool = PageTool::Select;
            if let Some(text) = words {
                self.manual.editing = Some((id, text));
            }
            self.status = tf("{what} added · Del takes it off.", &[("what", &new.tool.label())]);
        }
    }

    /// An image file put on a page in `rect`, at its own shape, as one
    /// change; the document carries its bytes from now on.
    pub(super) fn add_image_file(&mut self, page: PageId, path: &Path, rect: RectMm) {
        let file = match read_image_file(path) {
            Ok(file) => file,
            Err(e) => {
                self.status = tf("Could not read {path} — {e}", &[("path", &path.display()), ("e", &e)]);
                return;
            }
        };
        let mut made = None;
        let name = file.name.clone();
        self.manual_edit("Add image", 0, |doc, _| {
            made = Some(doc.add_image(page, &file.name, file.pixels, ins::ImageData::new(file.bytes), rect));
        });
        match made {
            Some(Ok(id)) => {
                self.manual.block = Some(id);
                self.manual.page = Some(page);
                self.status = tf("{name} put on the page · it is kept in the project.", &[("name", &name)]);
            }
            Some(Err(ins::images::ImageRefused::TooMany)) => {
                self.status = tf("This document already carries {n} images.", &[("n", &ins::images::MAX_IMAGES)]);
            }
            Some(Err(_)) => self.status = tf("{name} could not be put on the page.", &[("name", &name)]),
            None => {}
        }
    }

    fn delete_block(&mut self, id: BlockId) {
        self.manual.editing = None;
        let mut gone = None;
        self.manual_edit("Delete block", 0, |doc, _| gone = doc.remove_block(id));
        if let Some(block) = gone {
            self.manual.block = None;
            self.status = tf("{what} deleted · Cmd+Z brings it back.", &[("what", &t(block.label()))]);
        }
    }

    /// INS-08's centre: the spread as it prints.
    fn manual_preview_centre(&mut self, ui: &mut egui::Ui, doc: &InstructionDocument) {
        let count = doc.page_count();
        self.manual.spread = self.manual.spread.min(count.saturating_sub(1));
        let (left, right) = print_view::spread_of(self.manual.spread, count);
        let left_sheet = left.map(|i| self.sheet_view(doc, i, true));
        let right_sheet = right.map(|i| self.sheet_view(doc, i, true));
        // Blocks near the edge, flagged where they are.
        let found = doc.checks(self.workspace.model(), true);
        let flags: Vec<print_view::EdgeFlag> = found
            .iter()
            .filter_map(|f| match f.target {
                Some(Target::Block { page, block }) if f.severity == ins::Severity::LookAt => {
                    let index = doc.pages.iter().position(|p| p.id == page)?;
                    let side = if Some(index) == left { 0 } else if Some(index) == right { 1 } else { return None };
                    let rect = doc.pages[index].block(block)?.rect;
                    Some(print_view::EdgeFlag { side, rect, text: t("Near the edge") })
                }
                _ => None,
            })
            .collect();
        let zoom = if self.manual.spread_zoom < 1.0 { 1.0 } else { self.manual.spread_zoom };
        let spread = print_view::Spread {
            left: left_sheet.as_ref(),
            right: right_sheet.as_ref(),
            guides: !self.manual.no_guides,
            zoom,
            flags: &flags,
            credit: "",
        };
        if let Some(action) = print_view::spread(ui, &spread) {
            self.spread_action(action);
        }
    }

    fn spread_action(&mut self, action: SpreadAction) {
        let Some(count) = self.manual_doc().map(InstructionDocument::page_count) else { return };
        match action {
            SpreadAction::Previous => self.manual.spread = print_view::flip(self.manual.spread, count, false),
            SpreadAction::Next => self.manual.spread = print_view::flip(self.manual.spread, count, true),
            SpreadAction::Zoom(z) => self.manual.spread_zoom = z,
        }
    }

    /// The bottom panel's flip control in Preview, at the right of its tab
    /// row.
    pub(super) fn manual_flip_bar(&mut self, ui: &mut egui::Ui, row: egui::Rect) {
        let Some(count) = self.manual_doc().map(InstructionDocument::page_count) else { return };
        let right = row.right() - theme::space::MD * 2.0 - theme::metric::ROW;
        let rect = egui::Rect::from_min_max(egui::pos2(right - 260.0, row.top()), egui::pos2(right, row.top() + super::shell::TAB_ROW));
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("litor.manual.flip")
                .max_rect(rect)
                .layout(egui::Layout::right_to_left(egui::Align::Center)),
        );
        let (l, r) = print_view::spread_of(self.manual.spread, count);
        let label = print_view::spread_label(self.manual.spread, count);
        let can_back = l.or(r).is_some_and(|i| i > 0);
        let can_on = r.or(l).is_some_and(|i| i + 1 < count);
        if let Some(action) = print_view::flip_bar(&mut child, &label, can_back, can_on) {
            self.spread_action(action);
        }
    }

    // -- the left dock ---------------------------------------------------------

    pub(super) fn manual_left(&mut self, ui: &mut egui::Ui) {
        match self.manual.mode {
            Mode::Steps | Mode::Preview => self.manual_outline(ui),
            Mode::Pages => self.manual_page_list(ui),
        }
    }

    /// Whether the left dock is shown: Preview is the pages and the checks.
    pub(super) fn manual_wants_left(&self) -> bool {
        !(self.manual_is_open() && self.manual.mode == Mode::Preview)
    }

    fn manual_outline(&mut self, ui: &mut egui::Ui) {
        let Some(doc) = self.manual_doc().cloned() else { return };
        let model = self.workspace.model();
        let mut counts: HashMap<StepId, usize> = HashMap::new();
        for inst in model.iter() {
            *counts.entry(inst.step).or_default() += 1;
        }
        let sections: Vec<view::OutlineSection> = doc
            .outline(model)
            .into_iter()
            .map(|(section, steps)| {
                let numbers: Vec<usize> = steps.iter().filter_map(|s| model.step_index(*s).map(|i| i + 1)).collect();
                view::OutlineSection {
                    id: section.id,
                    name: section.name.clone(),
                    submodel: section.submodel.is_some(),
                    first: numbers.first().copied().unwrap_or(0),
                    last: numbers.last().copied().unwrap_or(0),
                    open: !self.manual.collapsed.contains(&section.id),
                    steps: steps
                        .iter()
                        .zip(&numbers)
                        .map(|(id, number)| {
                            let adds = counts.get(id).copied().unwrap_or(0);
                            view::OutlineStep {
                                id: *id,
                                number: *number,
                                name: model.step(*id).map(|s| s.name.clone()).unwrap_or_default(),
                                adds,
                                current: *id == self.current_step,
                                warn: adds == 0,
                            }
                        })
                        .collect(),
                }
            })
            .collect();
        let current = self.current_step;
        let index = model.step_index(current);
        let footer = view::OutlineFooter {
            split: (counts.get(&current).copied().unwrap_or(0) < 2).then_some(t("A step needs two parts or more to split")),
            merge: index
                .is_none_or(|i| i + 1 >= model.steps().len())
                .then_some(t("The last step has no step after it to merge")),
            new_section: doc.sections.iter().any(|s| s.first == current).then_some(t("A section already starts at this step")),
        };
        let Some(action) = view::outline(ui, &sections, &footer) else { return };
        match action {
            OutlineAction::Select(step) => self.manual_go_to_step(step),
            OutlineAction::Toggle(section) => {
                if !self.manual.collapsed.remove(&section) {
                    self.manual.collapsed.insert(section);
                }
            }
            OutlineAction::Move { step, to } => self.apply_step_action(StepAction::Move(step, to)),
            OutlineAction::Split => self.split_current_step(),
            OutlineAction::Merge => self.merge_next_step(),
            OutlineAction::NewSection => {
                let number = self.step_number(current).unwrap_or(0);
                let mut made = false;
                self.manual_edit("New section", 0, |doc, model| {
                    let name = tf("Section {n}", &[("n", &(doc.sections.len() + 1))]);
                    made = doc.start_section(model, current, name).is_some();
                });
                if made {
                    self.status = tf("A new section starts at step {number}.", &[("number", &number)]);
                }
            }
        }
    }

    /// Split: the upper half of the current step's parts go to a new step
    /// right after it. Lower first is the order a model is built in.
    fn split_current_step(&mut self) {
        let current = self.current_step;
        let model = self.workspace.model();
        let parts: Vec<(litor_model::PartInstanceId, f32)> = model
            .parts_in_step(current)
            .map(|i| {
                let b = i.aabb(self.catalog.size(i.part).extent());
                (i.id, (b.min[1] + b.max[1]) * 0.5)
            })
            .collect();
        let (_, upper) = ins::split_halves(&parts);
        let number = self.step_number(current).unwrap_or(0);
        let name = format!("Step {}", number + 1);
        if let Some(new) = self.workspace.split_step(current, &upper, name) {
            self.status = tf(
                "Step {number} split · {parts} went to step {next}.",
                &[("number", &number), ("parts", &crate::ui::steps::parts(upper.len())), ("next", &(number + 1))],
            );
            self.manual_go_to_step(new);
        }
    }

    /// Merge: the next step's parts join the current one, and the next step
    /// goes. Its parts go to the step before it, which is this one.
    fn merge_next_step(&mut self) {
        let model = self.workspace.model();
        let Some(index) = model.step_index(self.current_step) else { return };
        let Some(next) = model.steps().get(index + 1).map(|s| s.id) else { return };
        if self.workspace.remove_step(next) {
            self.status = tf("Step {next} merged into step {number}.", &[("next", &(index + 2)), ("number", &(index + 1))]);
            self.step_name_for = None;
            self.step_note_for = None;
        }
    }

    fn manual_page_list(&mut self, ui: &mut egui::Ui) {
        let Some(doc) = self.manual_doc().cloned() else { return };
        let current = self.current_page(&doc);
        let printed = self.printed_numbers();
        let mut groups: Vec<view::PageGroup> = Vec::new();
        for index in 0..doc.pages.len() {
            let page = &doc.pages[index];
            let heading = match page.layout {
                PageLayout::Cover | PageLayout::PartsList => Some(t("Front matter").to_owned()),
                _ => page.steps().next().and_then(|step| {
                    let model = self.workspace.model();
                    let section = doc.section_of(model, step)?;
                    let steps = doc.outline(model).into_iter().find(|(s, _)| s.id == section.id).map(|(_, s)| s)?;
                    let shown: Vec<usize> = steps.iter().filter_map(|s| doc.page_of_step(*s).and(printed.get(s).copied())).collect();
                    let (first, last) = (*shown.first()?, *shown.last()?);
                    Some(tf("{name} · steps {range}", &[("name", &section.name), ("range", &view::range(first, last))]))
                }),
            };
            let thumb = view::PageThumb {
                id: page.id,
                caption: self.page_caption(&doc, index, &printed),
                sheet: self.sheet_view(&doc, index, false),
                selected: Some(index) == current,
            };
            match (heading, groups.last_mut()) {
                (Some(h), Some(last)) if last.title == h => last.pages.push(thumb),
                (None, Some(last)) => last.pages.push(thumb),
                (heading, _) => groups.push(view::PageGroup { title: heading.unwrap_or_else(|| t("Pages").into()), pages: vec![thumb] }),
            }
        }
        if let Some(id) = view::page_list(ui, doc.page_count(), &groups) {
            self.commit_editing();
            self.manual.page = Some(id);
            self.manual.block = None;
        }
    }

    // -- the right dock --------------------------------------------------------

    pub(super) fn manual_right(&mut self, ui: &mut egui::Ui) {
        if self.review_dock(ui) {
            return;
        }
        match self.manual.mode {
            Mode::Steps => self.manual_step_props(ui),
            Mode::Pages => self.manual_block_props(ui),
            Mode::Preview => self.manual_checks_dock(ui),
        }
    }

    fn manual_step_props(&mut self, ui: &mut egui::Ui) {
        let Some(doc) = self.manual_doc().cloned() else { return };
        let current = self.current_step;
        let model = self.workspace.model();
        let Some(index) = model.step_index(current) else { return };
        let step = model.steps()[index].clone();
        if self.manual.note_for != Some(current) {
            self.manual.note_for = Some(current);
            self.manual.note = step.note.clone();
        }
        let section = doc.section_of(model, current).map(|s| s.name.clone()).unwrap_or_default();
        let adds = model.parts_in_step(current).count();
        let lines = ins::parts_list(model, Some(current));
        let tiles: Vec<view::PartTile> = lines
            .into_iter()
            .map(|l| view::PartTile {
                picture: self.part_picture(l.part),
                count: l.count,
                name: self.catalog.description(l.part).to_owned(),
            })
            .collect();
        // The step's blocks on the pages: what the lift switch turns.
        let blocks: Vec<ins::PageBlock> = doc
            .pages
            .iter()
            .flat_map(|p| &p.blocks)
            .filter(|b| matches!(b.kind, BlockKind::Step { step } if step == current))
            .cloned()
            .collect();
        let lift = blocks.first().map(|b| self.lift_props(&doc, current, doc.lifts(b)));
        let rows: Vec<litor_model::PartInstanceId> = lift.as_ref().map(|(_, ids)| ids.clone()).unwrap_or_default();
        let action = view::step_props(
            ui,
            view::StepProps {
                number: index + 1,
                name: &step.name,
                section: &section,
                adds,
                parts: &tiles,
                view_saved: step.camera.is_some(),
                dim_earlier: doc.dim_earlier,
                highlight_new: doc.highlight_new,
                lift: lift.map(|(props, _)| props),
                note: &mut self.manual.note,
            },
        );
        match action {
            Some(StepPropsAction::EditInBuild) => {
                self.tab = Tab::Build;
                self.go_to_step(current);
                self.shell.show(Tab::Build, BottomTab::Steps);
            }
            Some(StepPropsAction::SaveView) => {
                let c = &self.camera;
                let saved = [c.target.x, c.target.y, c.target.z, c.yaw, c.pitch, c.distance];
                if self.workspace.set_step_camera(current, Some(saved)) {
                    self.status = tf("Step {n}'s picture is taken from this view.", &[("n", &(index + 1))]);
                }
            }
            Some(StepPropsAction::ClearView) => {
                self.workspace.set_step_camera(current, None);
            }
            Some(StepPropsAction::DimEarlier(dim)) => {
                self.manual_edit("Background", 0, |doc, _| doc.dim_earlier = dim);
                self.uploaded = None;
            }
            Some(StepPropsAction::HighlightNew(on)) => {
                self.manual_edit("Highlight new parts", 0, |doc, _| doc.highlight_new = on);
                self.uploaded = None;
            }
            Some(StepPropsAction::Lift(action)) => {
                let ids: Vec<BlockId> = blocks.iter().map(|b| b.id).collect();
                self.lift_action(&ids, &rows, action);
            }
            Some(StepPropsAction::Note) => {
                let note = self.manual.note.clone();
                if self.workspace.set_step_note(current, &note) {
                    self.status = t("Step note saved.").into();
                }
            }
            None => {}
        }
    }

    fn manual_block_props(&mut self, ui: &mut egui::Ui) {
        let Some(doc) = self.manual_doc().cloned() else { return };
        let Some(index) = self.current_page(&doc) else { return };
        let page = &doc.pages[index];
        let Some(block) = self.manual.block.and_then(|b| page.block(b)).cloned() else {
            let caption = self.page_caption(&doc, index, &self.printed_numbers());
            let (layout, cut) = match page.layout {
                PageLayout::Cover => (t("The cover").to_owned(), None),
                PageLayout::PartsList => (t("Every part the build uses").to_owned(), None),
                PageLayout::Steps { per_page, template } => (
                    plural(per_page as usize, "{n} step per page", "{n} steps per page"),
                    Some((template, doc.template)),
                ),
                PageLayout::Blank => (t("A page of your own").to_owned(), None),
            };
            let page_id = page.id;
            let arrange = view::PageArrange {
                background: page.background,
                grid_mm: doc.snap_grid_mm,
                hand_made: doc.page_is_hand_made(page_id),
            };
            let safe = doc.safe_area();
            match view::page_props(ui, &tf("Page {caption}", &[("caption", &caption)]), &layout, page.blocks.len(), cut, &arrange) {
                Some(view::PageAction::Setup) => self.open_page_setup(),
                Some(view::PageAction::Background(colour)) => {
                    self.manual_edit("Paper colour", 0, |doc, _| {
                        doc.set_page_background(page_id, colour);
                    });
                }
                Some(view::PageAction::BackgroundAll(colour)) => {
                    self.manual_edit("Paper colour", 0, |doc, _| {
                        doc.set_all_backgrounds(colour);
                    });
                    self.status = t("Every page has this paper colour.").into();
                }
                Some(view::PageAction::Grid(step)) => {
                    self.manual_edit("Snap grid", 0, |doc, _| doc.set_snap_grid(step));
                    self.status = match step {
                        Some(mm) => tf("Blocks snap to a {mm} mm grid from the margins.", &[("mm", &mm)]),
                        None => t("Blocks snap to the margins and to each other only.").to_owned(),
                    };
                }
                Some(view::PageAction::Reset) => {
                    let mut changed = false;
                    self.manual_edit("Reset page", 0, |doc, model| changed = doc.reset_page(model, page_id));
                    self.manual.block = None;
                    self.manual.piece = None;
                    self.status = if changed {
                        t("The page is as the layout made it · Cmd+Z brings your changes back.").to_owned()
                    } else {
                        t("This page is as the layout made it.").to_owned()
                    };
                }
                Some(view::PageAction::AddText) => {
                    let at = [safe.x + 4.0, safe.y + 4.0];
                    self.add_block(
                        page_id,
                        view::NewBlock { tool: PageTool::Text, rect: RectMm::new(at[0], at[1], 60.0, 10.0), from: at, to: at },
                    );
                }
                Some(view::PageAction::AddImage) => {
                    if let Some(path) = rfd::FileDialog::new().add_filter(t("Image"), &["png", "jpg", "jpeg"]).pick_file() {
                        self.add_image_file(page_id, &path, RectMm::new(safe.x + 4.0, safe.y + 4.0, 80.0, 60.0));
                    }
                }
                Some(view::PageAction::Template(template)) => {
                    let first = doc.pages[index].steps().next();
                    self.manual_edit("Page layout", 0, |doc, model| {
                        doc.set_page_template(model, page_id, template);
                        doc.relabel(&view::relabel_pairs(crate::i18n::Lang::En, view::manual_lang(&doc.language)));
                    });
                    // The page is cut again: follow it by the step it starts with.
                    self.manual.page = first.and_then(|s| self.manual_doc()?.page_of_step(s)).and_then(|i| Some(self.manual_doc()?.pages[i].id));
                    self.manual.block = None;
                    self.status = match template {
                        Some(template) => tf("This page is cut its own way · {layout}.", &[("layout", &view::template_label(template))]),
                        None => t("This page is cut as the document is again.").to_owned(),
                    };
                }
                None => {}
            }
            return;
        };
        let (width, _) = doc.preset.dimensions_mm();
        let middle = block.rect.x + block.rect.w / 2.0;
        let place = if block.rect.w > width * 0.6 {
            t("whole page").to_owned()
        } else if middle < width / 3.0 {
            t("left").to_owned()
        } else if middle > width * 2.0 / 3.0 {
            t("right").to_owned()
        } else {
            t("middle").to_owned()
        };
        let model = self.workspace.model();
        let steps: Vec<(StepId, String)> = model
            .steps()
            .iter()
            .enumerate()
            .map(|(i, s)| (s.id, view::step_title(i + 1, &s.name)))
            .collect();
        let step = block.kind.step().and_then(|s| {
            let i = model.step_index(s)?;
            Some((s, view::step_title(i + 1, &model.steps()[i].name)))
        });
        let step_view = block.kind.step().and_then(|s| model.step(s)).is_some_and(|s| s.camera.is_some());
        let own_view = block.style.camera.is_some();
        let view_words = if own_view {
            t("Own view")
        } else if step_view {
            t("Step view")
        } else {
            t("Framed to fit")
        };
        let place = match &block.kind {
            BlockKind::Arrow { to, .. } => page
                .blocks
                .iter()
                .filter(|b| matches!(b.kind, BlockKind::Step { .. }))
                .find(|b| to[0] >= b.rect.x && to[0] <= b.rect.x + b.rect.w && to[1] >= b.rect.y && to[1] <= b.rect.y + b.rect.h)
                .and_then(|b| b.kind.step())
                .and_then(|s| self.printed_numbers().get(&s).copied())
                .map_or(place, |n| tf("points at step {n}", &[("n", &n)])),
            _ => place,
        };
        if let Some(text) = block.kind.text()
            && self.manual.text_for != Some(block.id)
        {
            self.manual.text_for = Some(block.id);
            self.manual.text = text.to_owned();
        }
        let is_step = matches!(block.kind, BlockKind::Step { .. });
        let lift = match block.kind {
            BlockKind::Step { step } => Some(self.lift_props(&doc, step, doc.lifts(&block))),
            _ => None,
        };
        let rows: Vec<litor_model::PartInstanceId> = lift.as_ref().map(|(_, ids)| ids.clone()).unwrap_or_default();
        let has_words = block.kind.text().is_some();
        let arrow = matches!(block.kind, BlockKind::Arrow { .. }).then(|| {
            let (weight_pt, ends) = doc.styles.arrow(&block.style);
            view::ArrowProps { curve: block.style.curve, weight_pt, ends }
        });
        let image = match block.kind {
            BlockKind::Image { step } => Some(step),
            _ => None,
        };
        let turn = match block.kind {
            BlockKind::Turn { clockwise, .. } => Some(view::TurnProps { clockwise, weight_pt: doc.styles.arrow(&block.style).0 }),
            _ => None,
        };
        let file = match block.kind {
            BlockKind::ImageFile { image } => Some(match doc.image(image) {
                Some(found) => view::FileProps {
                    name: found.name.clone(),
                    pixels: (found.width, found.height),
                    keep_aspect: block.style.keep_aspect,
                },
                None => view::FileProps { name: t("Image missing").to_owned(), pixels: (0, 0), keep_aspect: block.style.keep_aspect },
            }),
            _ => None,
        };
        let place = match &block.kind {
            BlockKind::Turn { step, .. } => self
                .printed_numbers()
                .get(step)
                .map_or(place, |n| tf("by step {n}", &[("n", n)])),
            _ => place,
        };
        // A step block's parts box, every line of it with whether this
        // block shows it.
        let tiles: Vec<view::TileRow> = match block.kind {
            BlockKind::Step { step } if self.workspace.model().step_index(step).is_some() => {
                let model = self.workspace.model();
                let all = doc.step_tiles(model, step);
                let shown = doc.block_tiles(model, step, &block.style);
                all.lines
                    .iter()
                    .map(|l| view::TileRow {
                        part: l.part,
                        color: l.color,
                        name: self.catalog.description(l.part).to_owned(),
                        count: l.count,
                        shown: shown.lines.contains(l),
                    })
                    .collect()
            }
            _ => Vec::new(),
        };
        let mut text = std::mem::take(&mut self.manual.text);
        let action = view::block_props(
            ui,
            view::BlockProps {
                kind: t(block.label()),
                place: tf("Page {n} · {place}", &[("n", &(index + 1)), ("place", &place)]),
                step: if is_step { step.clone() } else { None },
                steps: &steps,
                view: view_words,
                own_view,
                show_parts: block.style.show_parts,
                show_number: block.style.show_number,
                show_picture: !block.style.hide_picture,
                tiles,
                parts_at: block.style.parts_at,
                size_mm: (block.rect.w, block.rect.h),
                text: has_words.then_some(&mut text),
                text_pt: has_words.then_some(block.style.text_pt),
                arrow,
                image,
                turn,
                file,
                lift: lift.map(|(props, _)| props),
                ruler: block.ruler_studs(),
                pieces: is_step.then(|| view::PiecesProps {
                    current: self.manual.piece.filter(|(id, _)| *id == block.id).map(|(_, p)| p),
                    moved: !block.style.pieces.is_auto() || block.style.hides_anything(),
                }),
                order: (!matches!(block.kind, BlockKind::Step { .. } | BlockKind::SubBuild { .. }))
                    .then(|| ins::Order::ALL.map(|o| doc.can_reorder(block.id, o))),
            },
        );
        self.manual.text = text;
        let id = block.id;
        let key = u64::from(id.0) + 1;
        let edit = |app: &mut Self, label: &'static str, change: &dyn Fn(&mut ins::PageBlock)| {
            app.manual_edit(label, key, |doc, _| {
                if let Some(block) = doc.block_mut(id) {
                    change(block);
                }
            });
        };
        match action {
            Some(BlockAction::Step(step)) => edit(self, "Change step", &|b| b.kind = BlockKind::Step { step }),
            Some(BlockAction::AdjustCamera) => self.open_camera(id),
            Some(BlockAction::ResetCamera) => {
                edit(self, "Picture camera", &|b| b.style.camera = None);
                self.status = t("The picture uses the step's view again.").into();
            }
            Some(BlockAction::ShowParts(on)) => edit(self, "Parts box", &|b| b.style.show_parts = on),
            Some(BlockAction::ShowNumber(on)) => edit(self, "Step number", &|b| b.style.show_number = on),
            Some(BlockAction::ShowPicture(on)) => {
                self.manual_edit("Step picture", 0, |doc, _| {
                    doc.set_picture_hidden(id, !on);
                });
            }
            Some(BlockAction::ShowTile { part, color, shown }) => {
                self.manual_edit("Parts box", 0, |doc, model| {
                    doc.set_tile_hidden(model, id, part, color, !shown);
                });
            }
            Some(BlockAction::PartsAt(at)) => edit(self, "Parts box", &|b| b.style.parts_at = at),
            Some(BlockAction::Size(w, h)) => {
                self.manual_edit("Block size", key, |doc, _| {
                    doc.resize_block(id, w, h);
                });
            }
            Some(BlockAction::TurnWay(clockwise)) => edit(self, "Turn sign", &|b| {
                if let BlockKind::Turn { clockwise: c, .. } = &mut b.kind {
                    *c = clockwise;
                }
            }),
            Some(BlockAction::RulerStuds(studs)) => {
                self.manual_edit("Ruler length", key, |doc, _| {
                    doc.set_ruler_studs(id, studs);
                });
            }
            Some(BlockAction::KeepAspect(keep)) => {
                self.manual_edit("Image shape", key, |doc, _| {
                    doc.set_keep_aspect(id, keep);
                });
            }
            Some(BlockAction::Text) => {
                let text = self.manual.text.clone();
                edit(self, "Text", &|b| {
                    if let BlockKind::Text { text: t } | BlockKind::Callout { text: t } = &mut b.kind {
                        t.clone_from(&text);
                    }
                });
            }
            Some(BlockAction::TextSize(pt)) => edit(self, "Text size", &|b| b.style.text_pt = pt),
            Some(BlockAction::Curve(curve)) => edit(self, "Arrow shape", &|b| b.style.curve = curve),
            Some(BlockAction::Weight(w)) => edit(self, "Arrow weight", &|b| b.style.weight_pt = Some(w)),
            Some(BlockAction::Ends(e)) => edit(self, "Arrow ends", &|b| b.style.ends = Some(e)),
            Some(BlockAction::ImageStep(step)) => edit(self, "Picture", &|b| b.kind = BlockKind::Image { step }),
            Some(BlockAction::Lift(action)) => self.lift_action(&[id], &rows, action),
            Some(BlockAction::Piece(piece)) => self.manual.piece = piece.map(|p| (id, p)),
            Some(BlockAction::ResetPieces) => {
                self.manual_edit("Reset pieces", key, |doc, _| {
                    doc.reset_step_block(id);
                });
                self.manual.piece = None;
                self.status = t("The number, the parts box and the picture are where the layout puts them, and all shown.").into();
            }
            Some(BlockAction::Order(order)) => {
                self.manual_edit("Stack order", 0, |doc, _| {
                    doc.reorder_block(id, order);
                });
                self.status = tf("{what} · {order}.", &[("what", &t(block.label())), ("order", &t(order.label()))]);
            }
            Some(BlockAction::Delete) => self.delete_block(id),
            Some(BlockAction::PageSetup) => self.open_page_setup(),
            None => {}
        }
    }

    /// The lift controls for a step, its picture lifting or not: while it
    /// does, a row for each part the step adds, with the way and distance
    /// the automatic lift found and the builder's word on it. The parts'
    /// ids come back in the rows' order.
    fn lift_props(&mut self, doc: &InstructionDocument, step: StepId, on: bool) -> (view::LiftProps, Vec<litor_model::PartInstanceId>) {
        if !on {
            return (view::LiftProps { on, parts: Vec::new() }, Vec::new());
        }
        let model = self.workspace.model();
        let words = doc.lift_words(model, step);
        let lift = ins::lift::lift_key_of(&words);
        let names: HashMap<litor_model::PartInstanceId, PartId> = model.parts_in_step(step).map(|p| (p.id, p.part)).collect();
        self.manual.lift_words.entry(lift).or_insert_with(|| Arc::new(words));
        let key = PictureKey { step: Some(step), camera: None, size: (1, 1), source: 0, only: None, look: Look { lift, ..Look::default() } };
        let Some(found) = self.lift_of(key) else { return (view::LiftProps { on, parts: Vec::new() }, Vec::new()) };
        let mut ids = Vec::new();
        let parts = found
            .auto
            .iter()
            .map(|a| {
                ids.push(a.part);
                let word = doc.part_lift(a.part);
                let way = if word.flip { -a.way } else { a.way };
                view::LiftRow {
                    name: names.get(&a.part).map_or_else(String::new, |p| self.catalog.description(*p).to_owned()),
                    lifted: !word.stay,
                    flipped: word.flip,
                    distance: word.distance.unwrap_or(a.distance),
                    own_distance: word.distance.is_some(),
                    way: view::lift_way(way.to_array()),
                    loose: !a.held,
                }
            })
            .collect();
        (view::LiftProps { on, parts }, ids)
    }

    /// What the lift controls asked for, done to these step blocks and,
    /// for a part, to the part on that row. One undo each; dragging a
    /// part's distance is one undo for the whole drag.
    fn lift_action(&mut self, blocks: &[BlockId], rows: &[litor_model::PartInstanceId], action: view::LiftAction) {
        let word = |app: &mut Self, row: usize, change: &dyn Fn(&mut ins::PartLift)| {
            let Some(part) = rows.get(row).copied() else { return };
            app.manual_edit("Lift a part", 0x4c49_4654_0000_0000 ^ part.0, |doc, _| {
                let mut word = doc.part_lift(part);
                change(&mut word);
                doc.set_part_lift(word);
            });
        };
        match action {
            view::LiftAction::Lift(on) => {
                let blocks = blocks.to_vec();
                self.manual_edit("Lift new parts out", 0, |doc, _| {
                    for id in &blocks {
                        if let Some(block) = doc.block_mut(*id) {
                            block.style.lift = Some(on);
                        }
                    }
                });
                self.uploaded = None;
            }
            view::LiftAction::PartLifted(row, lifted) => word(self, row, &|w| w.stay = !lifted),
            view::LiftAction::PartFlipped(row, flipped) => word(self, row, &|w| w.flip = flipped),
            view::LiftAction::PartDistance(row, d) => {
                let d = d.map(|d| d.clamp(*ins::lift::LIFT_RANGE.start(), *ins::lift::LIFT_RANGE.end()).round());
                word(self, row, &|w| w.distance = d);
            }
        }
    }

    /// INS-08's right dock: the checks.

    fn manual_checks_dock(&mut self, ui: &mut egui::Ui) {
        let found = self.manual_findings();
        let shown: Vec<view::Check> = found.iter().map(view::Check::of).collect();
        if let Some(i) = print_view::checks_dock(ui, &shown)
            && let Some(target) = found[i].target
        {
            self.go_to_target(target);
        }
    }

    /// Follow a finding's link: the block selected on its page, the step
    /// open in Steps, or Review changes.
    fn go_to_target(&mut self, target: Target) {
        match target {
            Target::Step(step) => {
                self.manual.mode = Mode::Steps;
                self.manual_go_to_step(step);
                self.uploaded = None;
            }
            Target::Block { page, block } => {
                self.manual.mode = Mode::Pages;
                self.manual.page = Some(page);
                self.manual.block = Some(block);
                self.manual.tool = PageTool::Select;
            }
            Target::Page(page) => {
                self.manual.mode = Mode::Pages;
                self.manual.page = Some(page);
                self.manual.block = None;
            }
            Target::StepsPanel => self.docs_action(DocsAction::OpenSteps),
            Target::Review => self.manual.review = self.manual.open,
        }
    }

    // -- Page setup and a picture's camera -------------------------------------

    fn open_page_setup(&mut self) {
        let Some(doc) = self.manual_doc() else { return };
        let lang = view::manual_lang(&doc.language);
        self.manual.setup = Some((doc.id, PageSetup { preset: doc.preset, styles: doc.styles, lang }));
    }

    /// The orbit view over a step block or a picture, from the camera it
    /// uses now.
    fn open_camera(&mut self, id: BlockId) {
        let Some(doc) = self.manual_doc() else { return };
        let Some(block) = doc.pages.iter().find_map(|p| p.block(id)).cloned() else { return };
        let model = self.workspace.model();
        let step = match block.kind {
            BlockKind::Step { step } => Some(step),
            BlockKind::Image { step } => step,
            _ => return,
        };
        let subject = match step.and_then(|s| model.step_index(s)) {
            Some(i) => view::step_title(i + 1, &model.steps()[i].name),
            None => t("Finished model").to_owned(),
        };
        let saved = block.style.camera.or_else(|| step.and_then(|s| model.step(s)).and_then(|s| s.camera));
        let lift = match (step, doc.lift_key(model, &block)) {
            (Some(step), lift) if lift != 0 => {
                let look = Look { lift, ..Look::of(doc) };
                let words = doc.lift_words(model, step);
                self.manual.lift_words.entry(lift).or_insert_with(|| Arc::new(words));
                let key = PictureKey { step: Some(step), camera: None, size: ORBIT_PX, source: 0, only: None, look };
                self.lift_of(key).map(Arc::new)
            }
            _ => None,
        };
        let model = self.workspace.model();
        let Some(subject_parts) = self.picture_subject(model, step, None, Look::default(), lift.as_deref()) else { return };
        let Some(bounds) = subject_parts.1 else { return };
        let scene = litor_photo::Scene::default();
        let camera = Self::picture_camera(&scene, saved, bounds, ORBIT_PX.0 as f32 / ORBIT_PX.1 as f32);
        self.manual.camera = Some(CameraEdit { block: id, subject, step, camera, own: block.style.camera.is_some(), texture: None, dirty: true, lift });
    }

    /// Draw the orbit view's picture again when its camera has moved.
    fn camera_picture(&mut self, ctx: &egui::Context) {
        let Some(edit) = &self.manual.camera else { return };
        if !edit.dirty {
            return;
        }
        let model = self.workspace.model();
        let Some(subject) = self.picture_subject(model, edit.step, None, Look::default(), edit.lift.as_deref()) else { return };

        let mut scene = litor_photo::Scene::default();
        scene.backdrop = litor_photo::Backdrop::Transparent;
        let mut camera = edit.camera;
        camera.fov_y = scene.lens.vertical_fov();
        let pixels = crate::ui::photo::render_photo(&self.device, &self.queue, &self.catalog, &subject, &scene, &camera, ORBIT_PX, None);
        let Some(edit) = &mut self.manual.camera else { return };
        edit.dirty = false;
        if let Ok(pixels) = pixels {
            let image = egui::ColorImage::from_rgba_unmultiplied([ORBIT_PX.0 as usize, ORBIT_PX.1 as usize], &pixels);
            match &mut edit.texture {
                Some(t) => t.set(image, egui::TextureOptions::LINEAR),
                None => edit.texture = Some(ctx.load_texture("litor.manual.orbit", image, egui::TextureOptions::LINEAR)),
            }
        }
    }

    // -- export ----------------------------------------------------------------

    /// Export…: the dialog, with the last choices or sensible ones.
    pub(super) fn open_manual_export(&mut self) {
        let Some(doc) = self.manual_doc() else { return };
        let name = file_stem(&self.model_name(), &doc.title);
        let dir = crate::storage::home_dir().map(|h| h.join("Documents")).unwrap_or_default();
        let settings = ExportSettings {
            from: 1,
            to: doc.page_count(),
            credit: self.model_name(),
            path: dir.join(format!("{name}.pdf")).display().to_string(),
            ..ExportSettings::default()
        };
        self.manual.export = ExportState::Settings(settings);
    }

    /// Export again, asked from Add to LEFA: the document that made the PDF
    /// open in INSTRUCTIONS with its export dialog, so the next PDF is of
    /// the model as it is. Its Done offers Add to LEFA again.
    pub(crate) fn manual_export_again(&mut self, doc: Option<DocumentId>) {
        let known = |id: &DocumentId| self.manuals.iter().any(|d| d.id == *id);
        let Some(id) = doc.filter(known).or(self.manual.open.filter(known)).or_else(|| self.manuals.first().map(|d| d.id)) else {
            self.status = t("The document that made this PDF is gone. Make one in INSTRUCTIONS, then export it.").into();
            return;
        };
        self.tab = Tab::Instructions;
        if self.manual.open != Some(id) {
            self.manual.open(id, Mode::Pages);
        }
        self.open_manual_export();
    }

    /// The pages an export writes, by index.
    fn export_pages(&self, doc: &InstructionDocument, s: &ExportSettings) -> Vec<usize> {
        let n = doc.page_count();
        match s.range {
            PageRange::All => (0..n).collect(),
            PageRange::Range => {
                let from = s.from.clamp(1, n.max(1));
                let to = s.to.clamp(from, n.max(1));
                (from - 1..to).filter(|i| *i < n).collect()
            }
            PageRange::Section => s.section.map_or_else(Vec::new, |id| doc.pages_of_section(self.workspace.model(), id)),
        }
    }

    /// The checks of the open document, with how its pictures are drawn.
    fn manual_findings(&mut self) -> Vec<Finding> {
        let Some(doc) = self.manual_doc().cloned() else { return Vec::new() };
        let frozen = self.frozen_source(&doc).is_some();
        let mut found = doc.checks(self.workspace.model(), frozen);
        // After the others of their weight: Look at comes before Notes.
        let lifted = self.lift_findings(&doc);
        let at = found.iter().position(|f| f.severity > ins::Severity::LookAt).unwrap_or(found.len());
        found.splice(at..at, lifted);
        found
    }


    /// Start writing: the file opened, the first page next frame.
    fn start_export(&mut self, settings: ExportSettings) {
        let Some(doc) = self.manual_doc().cloned() else { return };
        let pages = self.export_pages(&doc, &settings);
        if pages.is_empty() {
            self.manual.export = ExportState::Failed {
                title: t("Nothing to export").into(),
                reason: t("No pages are in the range chosen.").into(),
                settings,
            };
            return;
        }
        let mut target = PathBuf::from(settings.path.trim());
        if settings.format == ExportFormat::Pdf && target.extension().is_none_or(|e| !e.eq_ignore_ascii_case("pdf")) {
            target.set_extension("pdf");
        }
        if settings.format == ExportFormat::Png && target.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf")) {
            target.set_extension("");
        }
        let temp = target.with_extension(match settings.format {
            ExportFormat::Pdf => "pdf.part",
            ExportFormat::Png => "part",
        });
        let open = || -> std::io::Result<Option<PdfWriter<std::io::BufWriter<std::fs::File>>>> {
            if let Some(parent) = temp.parent() {
                std::fs::create_dir_all(parent)?;
            }
            match settings.format {
                ExportFormat::Pdf => {
                    let file = std::io::BufWriter::new(std::fs::File::create(&temp)?);
                    Ok(Some(PdfWriter::new(file, pages.len(), &format!("{} · {}", self.model_name(), doc.title))?))
                }
                ExportFormat::Png => {
                    std::fs::create_dir_all(&temp)?;
                    Ok(None)
                }
            }
        };
        let opened = open();
        let made_from = self.manual_made_from(&doc);
        let frozen = self.frozen_source(&doc).map(|_| doc.source.revision);
        let made = self.lefa_made_from(doc.id, frozen);
        match opened {
            Ok(pdf) => {
                self.manual.export = ExportState::Running(Box::new(ExportJob {
                    doc: doc.id,
                    settings,
                    pages,
                    done: 0,
                    painter: PagePainter::new(),
                    parts: HashMap::new(),
                    pdf,
                    temp,
                    target,
                    started: Instant::now(),
                    made_from,
                    made,
                }));
            }
            Err(e) => {
                self.manual.export = ExportState::Failed {
                    title: t("Export could not start").into(),
                    reason: tf("{path} could not be written: {e}", &[("path", &print_view::tilde(&temp.display().to_string())), ("e", &e)]),
                    settings,
                };
            }
        }
    }

    /// Draw one page for an export, at its resolution.
    fn export_page(&mut self, job: &mut ExportJob, doc: &InstructionDocument, index: usize) -> crate::print::Raster {
        let dpi = job.settings.dpi(doc.preset.dimensions_mm());
        let px_per_mm = dpi / 25.4;
        let frozen = self.frozen_source(doc);
        let source = frozen.as_ref().map_or(0, |(fp, _)| *fp);
        let plan = {
            let model: &Model = frozen.as_ref().map_or(self.workspace.model(), |(_, m)| m);
            self.plan_sheet(doc, index, model)
        };
        job.painter.forget_pictures();
        let painter = std::cell::RefCell::new(&mut job.painter);
        let parts = std::cell::RefCell::new(&mut job.parts);
        let sheet = self.sheet_from_plan(
            doc,
            index,
            plan,
            &mut |app, step, camera, rect, only, look| {
                let size = print_size(rect, px_per_mm);
                let key = PictureKey { step, camera: camera_bits(camera), size, source, only: only.map(|s| s.0), look };
                match app.render_manual_picture(key) {
                    Some(pixels) => {
                        let image = egui::ColorImage::from_rgba_unmultiplied([size.0 as usize, size.1 as usize], &pixels);
                        Picture::Ready(painter.borrow_mut().picture(&image), vec2(size.0 as f32, size.1 as f32))
                    }
                    None => Picture::Pending,
                }
            },
            &mut |app, line| {
                let key = (line.part, line.color);
                if !parts.borrow().contains_key(&key) {
                    let image = app
                        .render_part_picture(line.part, line.color)
                        .map(|px| egui::ColorImage::from_rgba_unmultiplied([PRINT_PART as usize, PRINT_PART as usize], &px))?;
                    parts.borrow_mut().insert(key, image);
                }
                let image = parts.borrow().get(&key).cloned()?;
                Some(painter.borrow_mut().picture(&image))
            },
            &mut |_, image, rect| {
                // At print resolution for its block, no more than the file has.
                let side = (rect.w.max(rect.h) * px_per_mm).min(PRINT_PICTURE_MAX).max(16.0) as u32;
                match decode_file_picture(image.data.bytes(), side) {
                    Ok(picture) => {
                        let size = vec2(picture.size[0] as f32, picture.size[1] as f32);
                        Picture::Ready(painter.borrow_mut().picture(&picture), size)
                    }
                    Err(_) => Picture::Pending,
                }
            },
            &mut |app, step, camera, rect, look| {
                let key = PictureKey { step: Some(step), camera: camera_bits(camera), size: print_size(rect, px_per_mm), source, only: None, look };
                app.lift_overlay(key).map(|o| o.arrows.clone()).unwrap_or_default()
            },
        );
        let size_px = crate::print::page_px(sheet.size_mm, dpi);
        let credit = view::footer_line(&job.settings.credit, &job.made_from);
        job.painter.draw(size_px, |p, rect| {
            view::paint_sheet(p, rect, &sheet, true);
            view::paint_credit(p, rect, sheet.size_mm, &credit);
        })
    }

    /// One page of a running export, written; the file finished after the
    /// last.
    fn export_step(&mut self) {
        let ExportState::Running(mut job) = std::mem::take(&mut self.manual.export) else { return };
        let Some(doc) = self.manuals.iter().find(|d| d.id == job.doc).cloned() else {
            let _ = remove(&job.temp);
            return;
        };
        let at = job.done;
        let index = job.pages[at];
        let raster = self.export_page(&mut job, &doc, index);
        let written = match job.settings.format {
            ExportFormat::Pdf => crate::print::jpeg(&raster, JPEG_QUALITY).and_then(|jpeg| {
                let pt = crate::print::page_pt(doc.preset.dimensions_mm());
                job.pdf
                    .as_mut()
                    .ok_or_else(|| "the PDF was not open".to_owned())?
                    .page(at, pt, &jpeg, (raster.w, raster.h))
                    .map_err(|e| e.to_string())
            }),
            ExportFormat::Png => crate::print::png(&raster, job.settings.dpi(doc.preset.dimensions_mm()))
                .and_then(|png| std::fs::write(job.temp.join(format!("page-{:03}.png", index + 1)), png).map_err(|e| e.to_string())),
        };
        if let Err(reason) = written {
            let _ = remove(&job.temp);
            self.manual.export = ExportState::Failed {
                title: tf("Export stopped at page {n}", &[("n", &(index + 1))]),
                reason: tf("{reason}. Nothing was kept; try again.", &[("reason", &reason)]),
                settings: job.settings,
            };
            return;
        }
        job.done += 1;
        if job.done < job.pages.len() {
            self.manual.export = ExportState::Running(job);
            return;
        }
        // The last page: finish the file and put it where it goes.
        let finished = match job.pdf.take() {
            Some(pdf) => pdf.finish().map(|_| ()).map_err(|e| e.to_string()),
            None => Ok(()),
        }
        .and_then(|()| {
            if job.target.exists() {
                remove(&job.target).map_err(|e| e.to_string())?;
            }
            std::fs::rename(&job.temp, &job.target).map_err(|e| e.to_string())
        });
        match finished {
            Ok(()) => {
                let size = size_on_disk(&job.target);
                let place = job.target.parent().map(|p| print_view::tilde(&p.display().to_string())).unwrap_or_default();
                let line = format!("{} · {} · {place}", view::pages(job.pages.len()), print_view::bytes(size));
                if job.settings.format == ExportFormat::Pdf
                    && let Some(d) = self.manuals.iter_mut().find(|d| d.id == job.doc)
                {
                    d.exported = Some(now_secs());
                    self.side_revision += 1;
                }
                if job.settings.format == ExportFormat::Pdf {
                    self.lefa_note_manual(&job.target, job.pages.len(), job.made.clone());
                }
                self.status = tf("Exported {file}.", &[("file", &job.target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())]);
                self.manual.export = ExportState::Done { target: job.target, line };
            }
            Err(reason) => {
                let _ = remove(&job.temp);
                self.manual.export = ExportState::Failed {
                    title: t("Export could not be finished").into(),
                    reason,
                    settings: job.settings,
                };
            }
        }
    }

    /// The export's dialog, whichever it is now, and a page of work.
    fn export_dialogs(&mut self, ctx: &egui::Context) {
        match std::mem::take(&mut self.manual.export) {
            ExportState::Closed => {}
            ExportState::Settings(mut settings) => {
                let Some(doc) = self.manual_doc().cloned() else { return };
                let found = self.manual_findings();
                let blocking: Vec<String> = found
                    .iter()
                    .filter(|f| f.severity == ins::Severity::Blocking)
                    .map(|f| tf("{problem}. Fix it in Steps, or leave the step out of the document.", &[("problem", &f.title)]))
                    .collect();
                let sections: Vec<(SectionId, String)> = doc.outline(self.workspace.model()).iter().map(|(s, _)| (s.id, s.name.clone())).collect();
                let pages = self.export_pages(&doc, &settings).len();
                let (w, h) = crate::print::page_px(doc.preset.dimensions_mm(), settings.dpi(doc.preset.dimensions_mm()));
                // About a sixth of a byte a pixel as JPEG, two as PNG.
                let per_page = match settings.format {
                    ExportFormat::Pdf => f64::from(w * h) * 0.16,
                    ExportFormat::Png => f64::from(w * h) * 0.5,
                };
                let size = tf(
                    "{pages} · about {size} · {w} × {h} px a page at {dpi} dpi",
                    &[
                        ("pages", &view::pages(pages)),
                        ("size", &print_view::bytes((per_page * pages as f64) as u64)),
                        ("w", &w),
                        ("h", &h),
                        ("dpi", &settings.dpi(doc.preset.dimensions_mm()).round()),
                    ],
                );
                let file = Path::new(settings.path.trim())
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| file_stem(&self.model_name(), &doc.title));
                let file = match settings.format {
                    ExportFormat::Pdf => file,
                    ExportFormat::Png => tf("{file} (folder of PNG pages)", &[("file", &file.trim_end_matches(".pdf"))]),
                };
                let under = format!("{} · {} · {}", self.model_name(), doc.title, view::pages(doc.page_count()));
                // Out of date is only a Look at among the checks; here it is
                // said outright, so a PDF of old pages is never a surprise.
                let stale = self.manual_stale_line(&doc);
                // The layout check, said here too: a box over a picture or
                // words too small to print are best seen before the paper is.
                let mut lint = doc.layout_lint(self.workspace.model(), &ins::lint::Approx);
                // A ruler measures true only at 100%: said for the pages
                // going out, by what the file says of its size.
                let scale = match settings.format {
                    ExportFormat::Pdf => Some(crate::print::pdf_scale(doc.preset.dimensions_mm())),
                    ExportFormat::Png => None,
                };
                lint.extend(doc.ruler_scale_findings(&self.export_pages(&doc, &settings), scale));
                let layout: Vec<(String, String)> = lint.iter().map(|f| (f.title.clone(), f.detail.clone())).collect();
                let shown = print_view::ExportView {
                    under: &under,
                    pages: doc.page_count(),
                    sections: &sections,
                    blocking: &blocking,
                    stale: stale.as_deref(),
                    layout: &layout,
                    file: &file,
                    size: &size,
                };
                match print_view::export_dialog(ctx, &shown, &mut settings) {
                    Some(ExportAction::Export) => self.start_export(settings),
                    Some(ExportAction::Cancel) => {}
                    Some(ExportAction::Review) => self.manual.review = Some(doc.id),
                    Some(ExportAction::GoToPage(i)) => {
                        if let Some(target) = lint.get(i).and_then(|f| f.target) {
                            self.go_to_target(target);
                        }
                    }
                    Some(ExportAction::OpenInSteps) => {
                        if let Some(target) = found.iter().find(|f| f.severity == ins::Severity::Blocking).and_then(|f| f.target) {
                            self.go_to_target(target);
                        }
                    }
                    Some(ExportAction::ChoosePath) => {
                        let path = Path::new(&settings.path);
                        let mut dialog = rfd::FileDialog::new();
                        if let Some(dir) = path.parent() {
                            dialog = dialog.set_directory(dir);
                        }
                        let picked = match settings.format {
                            ExportFormat::Pdf => dialog
                                .add_filter("PDF", &["pdf"])
                                .set_file_name(path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())
                                .save_file(),
                            ExportFormat::Png => dialog.pick_folder().map(|d| d.join(path.file_stem().unwrap_or_default())),
                        };
                        if let Some(p) = picked {
                            settings.path = p.display().to_string();
                        }
                        self.manual.export = ExportState::Settings(settings);
                    }
                    None => self.manual.export = ExportState::Settings(settings),
                }
            }
            ExportState::Running(job) => {
                let what = match job.settings.format {
                    ExportFormat::Pdf => t("Exporting PDF"),
                    ExportFormat::Png => t("Exporting PNG pages"),
                };
                let total = job.pages.len();
                let left = if job.done == 0 {
                    String::new()
                } else {
                    let each = job.started.elapsed().as_secs_f32() / job.done as f32;
                    let secs = (each * (total - job.done) as f32).round() as u64;
                    if secs < 60 {
                        tf(" · about {n} seconds left", &[("n", &secs.max(1))])
                    } else {
                        tf(" · about {n} minutes left", &[("n", &secs.div_ceil(60))])
                    }
                };
                let line = format!("{}{left}", tf("Page {n} of {count}", &[("n", &(job.done + 1).min(total)), ("count", &total)]));
                let cancel = print_view::export_progress(ctx, what, &line, job.done as f32 / total.max(1) as f32);
                if cancel {
                    let _ = remove(&job.temp);
                    self.status = t("Export cancelled · nothing was kept.").into();
                } else {
                    self.manual.export = ExportState::Running(job);
                    self.export_step();
                    ctx.request_repaint();
                }
            }
            ExportState::Done { target, line } => {
                let file = target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let pdf = target.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf"));
                match print_view::export_done(ctx, &file, &line, pdf) {
                    Some(DoneAction::ShowInFinder) => {
                        if let Err(e) = crate::reveal::reveal(&target) {
                            self.status = tf("Could not show the file — {e}", &[("e", &e)]);
                        }
                    }
                    Some(DoneAction::Open) => {
                        if let Err(e) = crate::reveal::open(&target) {
                            self.status = tf("Could not open the file — {e}", &[("e", &e)]);
                        }
                    }
                    Some(DoneAction::Close) => {}
                    // The PDF was noted, with what it was made from, as it
                    // was finished.
                    Some(DoneAction::AddToLefa) => self.lefa.request(super::lefa::LefaAction::ExportManual),
                    None => self.manual.export = ExportState::Done { target, line },
                }
            }
            ExportState::Failed { title, reason, settings } => match print_view::export_failed(ctx, &title, &reason) {
                Some(FailedAction::TryAgain) => self.manual.export = ExportState::Settings(settings),
                Some(FailedAction::Close) => {}
                None => self.manual.export = ExportState::Failed { title, reason, settings },
            },
        }
    }

    // -- dialogs, the bottom panel and the status bar -----------------------------

    /// Review changes, Page setup, a picture's camera and export, over
    /// everything.
    pub(super) fn manual_dialogs(&mut self, ctx: &egui::Context) {
        self.export_dialogs(ctx);
        self.review_toast(ctx);
        if let Some((id, mut setup)) = self.manual.setup.take() {
            match print_view::page_setup(ctx, &mut setup) {
                Some(SetupAction::Apply) => {
                    if self.manual.open == Some(id) {
                        self.manual_edit("Page setup", 0, |doc, model| {
                            if doc.preset != setup.preset {
                                doc.set_preset(model, setup.preset);
                            }
                            doc.set_styles(setup.styles);
                            // The printed words move with the language; what
                            // the builder typed stays as it is.
                            let was = view::manual_lang(&doc.language);
                            if was != setup.lang {
                                doc.relabel(&view::relabel_pairs(was, setup.lang));
                                if doc.title == view::made_title(was) {
                                    doc.title = view::made_title(setup.lang).to_owned();
                                }
                                doc.language = view::manual_language_name(setup.lang).into();
                            }
                        });
                        self.status = tf("Pages on {paper} · styles updated.", &[("paper", &view::preset_label(&setup.preset))]);
                    }
                }
                Some(SetupAction::Cancel) => {}
                None => self.manual.setup = Some((id, setup)),
            }
        }
        if self.manual.camera.is_some() {
            self.camera_picture(ctx);
        }
        if let Some(mut edit) = self.manual.camera.take() {
            let picture = edit.texture.as_ref().map(|t| (t.id(), vec2(ORBIT_PX.0 as f32, ORBIT_PX.1 as f32)));
            let shown = print_view::CameraView { subject: &edit.subject, picture, own: edit.own };
            match print_view::camera_dialog(ctx, &shown) {
                Some(CameraAction::Orbit(d)) => {
                    edit.camera.orbit(d.x, d.y);
                    edit.dirty = true;
                    self.manual.camera = Some(edit);
                }
                Some(CameraAction::Zoom(f)) => {
                    edit.camera.distance = (edit.camera.distance / f).clamp(20.0, 200_000.0);
                    edit.dirty = true;
                    self.manual.camera = Some(edit);
                }
                Some(CameraAction::Save) => {
                    let c = edit.camera;
                    let saved = [c.target.x, c.target.y, c.target.z, c.yaw, c.pitch, c.distance];
                    let id = edit.block;
                    self.manual_edit("Picture camera", 0, |doc, _| {
                        if let Some(b) = doc.block_mut(id) {
                            b.style.camera = Some(saved);
                        }
                    });
                    self.status = t("This picture keeps its own view.").into();
                }
                Some(CameraAction::Reset) => {
                    let id = edit.block;
                    self.manual_edit("Picture camera", 0, |doc, _| {
                        if let Some(b) = doc.block_mut(id) {
                            b.style.camera = None;
                        }
                    });
                    self.status = t("The picture uses the step's view again.").into();
                }
                Some(CameraAction::Cancel) => {}
                None => self.manual.camera = Some(edit),
            }
        }
        let Some(id) = self.manual.review else { return };
        let Some(doc) = self.manuals.iter().find(|d| d.id == id).cloned() else {
            self.manual.review = None;
            return;
        };
        let model = self.workspace.model();
        let mut lines: Vec<String> = doc
            .review(model)
            .iter()
            .map(|change| {
                let mut line = describe(change);
                if let Some(page) = change
                    .step_number()
                    .and_then(|n| model.steps().get(n - 1))
                    .and_then(|s| doc.page_of_step(s.id))
                {
                    line.push_str(&tf(" · page {n} needs a new picture", &[("n", &(page + 1))]));
                }
                line
            })
            .collect();
        if lines.is_empty() {
            lines.push(t("The steps are as the document has them.").into());
        }
        let shown = view::ReviewView { from: doc.source.revision, now: self.doc_revision_saved, lines: &lines };
        match view::review(ctx, &shown) {
            Some(ReviewAction::Update) => {
                self.manual.review = None;
                let revision = self.doc_revision_saved;
                let Some(index) = self.manuals.iter().position(|d| d.id == id) else { return };
                self.side_edit("Update instructions", 0);
                self.manuals[index].relink(self.workspace.model(), revision);
                self.touched();
                self.status = tf("{name} now follows the model's steps · its pictures are drawn again.", &[("name", &doc.title)]);
            }
            Some(ReviewAction::Keep) => self.manual.review = None,
            None => {}
        }
    }

    /// What the checks find in the open document, as the lists show it.
    pub(super) fn manual_checks(&mut self) -> Vec<view::Check> {
        self.manual_findings().iter().map(view::Check::of).collect()
    }

    /// The Validation tab.
    pub(super) fn manual_validation_tab(&mut self, ui: &mut egui::Ui) {
        let found = self.manual_findings();
        let shown: Vec<view::Check> = found.iter().map(view::Check::of).collect();
        if let Some(i) = view::checks(ui, &shown)
            && let Some(target) = found[i].target
        {
            self.go_to_target(target);
        }
    }

    /// The bottom panel's line at the right: where you are.
    pub(super) fn manual_summary(&self) -> String {
        let Some(doc) = self.manual_doc() else { return String::new() };
        match self.manual.mode {
            Mode::Pages => match self.current_page(doc) {
                Some(i) => tf("Page {n} of {count}", &[("n", &(i + 1)), ("count", &doc.page_count())]),
                None => String::new(),
            },
            Mode::Preview => String::new(),
            Mode::Steps => {
                let model = self.workspace.model();
                model.step_index(self.current_step).map_or_else(String::new, |i| tf("Step {n} of {total}", &[("n", &(i + 1)), ("total", &model.steps().len())]))
            }
        }
    }

    /// The status bar's counts in INSTRUCTIONS.
    pub(super) fn manual_counts(&self) -> Vec<String> {
        match self.manual_doc() {
            Some(doc) => vec![view::pages(doc.page_count()), doc.title.clone()],
            None => vec![plural(self.manuals.len(), "{n} document", "{n} documents")],
        }
    }

    // -- for headless screenshots ---------------------------------------------

    /// Do what the documents page's buttons do.
    pub(super) fn manual_docs_action(&mut self, action: DocsAction) {
        self.docs_action(action);
    }

    /// Do what the document bar's buttons do.
    pub(super) fn manual_bar_action(&mut self, action: BarAction) {
        self.bar_action(action);
    }

    /// Put the `page`th page on the canvas with its `block`th block
    /// selected, as two clicks would.
    pub(super) fn manual_pick(&mut self, page: usize, block: Option<usize>) {
        let Some(doc) = self.manual_doc() else { return };
        let Some(page) = doc.pages.get(page) else { return };
        let id = page.id;
        let block = block.and_then(|b| page.blocks.get(b)).map(|b| b.id);
        let spread = doc.pages.iter().position(|p| p.id == id).unwrap_or(0);
        self.manual.page = Some(id);
        self.manual.block = block;
        self.manual.spread = spread;
    }

    /// Put an image file on the `page`th page, as the Image file tool does
    /// once its file is chosen.
    pub(super) fn manual_image(&mut self, page: usize, path: &Path, rect: RectMm) {
        let Some(id) = self.manual_doc().and_then(|d| d.pages.get(page)).map(|p| p.id) else { return };
        self.add_image_file(id, path, rect);
    }

    /// Put a block on the `page`th page with a tool, as a drag would.
    pub(super) fn manual_put(&mut self, page: usize, tool: PageTool, rect: RectMm, from: [f32; 2], to: [f32; 2]) {
        let Some(id) = self.manual_doc().and_then(|d| d.pages.get(page)).map(|p| p.id) else { return };
        self.add_block(id, view::NewBlock { tool, rect, from, to });
    }

    /// Change the selected block's text, as typing in it would.
    pub(super) fn manual_type(&mut self, text: &str) {
        if let Some((_, t)) = &mut self.manual.editing {
            *t = text.to_owned();
        }
        self.commit_editing();
    }

    /// Choose a tool on the object toolbar.
    pub(super) fn manual_tool(&mut self, tool: PageTool) {
        self.manual.tool = tool;
    }

    /// Open the export dialog, with the file going to `path`, and with
    /// `pages` a range of pages from 1.
    pub(super) fn manual_export_to(&mut self, path: &Path, format: ExportFormat, quality: print_view::Quality, pages: Option<(usize, usize)>) {
        self.open_manual_export();
        if let ExportState::Settings(s) = &mut self.manual.export {
            s.path = path.display().to_string();
            s.format = format;
            s.quality = quality;
            if let Some((from, to)) = pages {
                s.range = PageRange::Range;
                s.from = from;
                s.to = to;
            }
        }
    }

    /// The open export dialog's dots per inch.
    pub(super) fn manual_export_dpi(&mut self, dpi: u32) {
        if let ExportState::Settings(s) = &mut self.manual.export {
            s.custom_dpi = dpi;
        }
    }

    /// Run the export to its end, a page at a time as the frames would.
    pub(super) fn manual_export_run(&mut self) -> Result<PathBuf, String> {
        if let ExportState::Settings(s) = std::mem::take(&mut self.manual.export) {
            self.start_export(s);
        }
        while matches!(self.manual.export, ExportState::Running(_)) {
            self.export_step();
        }
        match &self.manual.export {
            ExportState::Done { target, .. } => Ok(target.clone()),
            ExportState::Failed { reason, .. } => Err(reason.clone()),
            _ => Err("the export did not run".into()),
        }
    }

    /// Put the export's last dialog away, as its close mark does.
    pub(super) fn manual_export_close(&mut self) {
        self.manual.export = ExportState::Closed;
    }

    /// Open Page setup, as its button does.
    pub(super) fn manual_open_setup(&mut self) {
        self.open_page_setup();
    }

    /// Open the orbit view on the `page`th page's `block`th block.
    pub(super) fn manual_open_camera(&mut self, page: usize, block: usize) {
        let id = self.manual_doc().and_then(|d| d.pages.get(page)).and_then(|p| p.blocks.get(block)).map(|b| b.id);
        if let Some(id) = id {
            self.open_camera(id);
        }
    }

    /// Just before a save writes revision `next`: a document made before the
    /// model was ever saved, and still in step with it, is from this save.
    pub(super) fn manual_before_save(&mut self, next: u64) {
        let model = self.workspace.model();
        for doc in &mut self.manuals {
            if doc.source.revision == 0 && doc.is_current(model) {
                doc.source.revision = next;
            }
        }
    }

    /// The outline's Split, for headless screenshots.
    pub(super) fn manual_split(&mut self) {
        self.split_current_step();
    }

    /// Page setup's New parts switch, applied: every step block that says
    /// nothing of its own lifts, or does not.
    pub(super) fn manual_lift_all(&mut self, on: bool) {
        self.manual_edit("Lift new parts out", 0, |doc, _| doc.styles.lift_new = on);
    }

    /// The block selected on the page and, of a step block, the piece the
    /// handles are round.
    pub(super) fn manual_selection(&self) -> (Option<BlockId>, Option<ins::Piece>) {
        (self.manual.block, self.manual.piece.filter(|(id, _)| Some(*id) == self.manual.block).map(|(_, p)| p))
    }

    /// The open document.
    pub(super) fn manual_open_doc(&self) -> Option<InstructionDocument> {
        self.manual_doc().cloned()
    }

    /// What the checks find in the open document, as the Validation tab
    /// lists them.
    pub(super) fn manual_found(&mut self) -> Vec<Finding> {
        self.manual_findings()
    }

    /// A page of the open document as the canvas resolves it, with its
    /// pictures drawn first, as the frames would one at a time.
    pub(super) fn manual_drawn_sheet(&mut self, index: usize, ctx: &egui::Context) -> Option<view::SheetView> {
        let doc = self.manual_doc().cloned()?;
        if index >= doc.pages.len() {
            return None;
        }
        for _ in 0..64 {
            let sheet = self.sheet_view(&doc, index, true);
            if self.manual.wanted.is_empty() {
                return Some(sheet);
            }
            self.manual_pictures(ctx);
        }
        Some(self.sheet_view(&doc, index, true))
    }
}

/// Remove a file or a folder of pages.
fn remove(path: &Path) -> std::io::Result<()> {
    if path.is_dir() { std::fs::remove_dir_all(path) } else { std::fs::remove_file(path) }
}

/// A file's size, or a folder's files' together.
fn size_on_disk(path: &Path) -> u64 {
    if path.is_dir() {
        std::fs::read_dir(path)
            .map(|d| d.filter_map(Result::ok).filter_map(|e| e.metadata().ok()).map(|m| m.len()).sum())
            .unwrap_or(0)
    } else {
        std::fs::metadata(path).map_or(0, |m| m.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::undo::{SideState, UndoLog};
    use litor_build::rig::{NamedPose, PoseLibrary, RigEdits};
    use litor_model::{Orientation, PartInstance, Pos};

    fn side(manuals: Vec<InstructionDocument>) -> SideState {
        SideState {
            rig_edits: RigEdits::default(),
            held: None,
            pose: NamedPose { name: String::new(), angles: Vec::new(), note: String::new(), created: 0 },
            library: PoseLibrary::default(),
            manuals,
        }
    }

    /// A block dragged and then resized is two undo steps however many
    /// frames each drag took, and undoing puts the block back each time —
    /// the keys `canvas_action` gives each drag.
    #[test]
    fn a_drag_is_one_undo_and_undo_puts_the_block_back() {
        let mut m = Model::new();
        for s in 0..2 {
            let step = if s == 0 { StepId::FIRST } else { m.add_step("Step 2") };
            let id = m.allocate_id();
            m.insert(PartInstance::on_grid(id, PartId(0), 4, Pos::from_cells(s * 4, 0, 0), Orientation::IDENTITY, step));
        }
        let mut doc = ins::create_from_steps(&m, ins::Template::TwoPerPage);
        let page = doc.pages[2].id;
        let block = doc.add_block(page, BlockKind::Shape, RectMm::new(20.0, 20.0, 40.0, 30.0)).unwrap();
        let start = doc.clone();
        let mut log = UndoLog::default();
        let key = |drag: u64| drag.wrapping_mul(31).wrapping_add(u64::from(block.0)) | 1;

        // A move over three frames of one drag.
        for (frame, x) in [(10, 22.0), (10, 30.0), (10, 41.0)] {
            log.record_side("Move block", key(frame), side(vec![doc.clone()]));
            doc.place_block(block, RectMm::new(x, 20.0, 40.0, 30.0));
        }
        let moved = doc.clone();
        // A resize by another drag of the same block.
        for (frame, w) in [(52, 45.0), (52, 60.0)] {
            log.record_side("Move block", key(frame), side(vec![doc.clone()]));
            doc.place_block(block, RectMm::new(41.0, 20.0, w, 30.0));
        }
        assert_eq!(doc.pages[2].block(block).unwrap().rect, RectMm::new(41.0, 20.0, 60.0, 30.0));

        let undone = log.pop_done().expect("the resize is one entry");
        assert_eq!(undone.manuals, vec![moved.clone()], "undo takes the resize back whole");
        let undone = log.pop_done().expect("the move is one entry");
        assert_eq!(undone.manuals, vec![start], "and then the move");
        assert!(log.pop_done().is_none(), "two drags, two entries");
    }

    #[test]
    fn a_file_is_named_after_the_model_and_the_document() {
        assert_eq!(file_stem("Voltron", "Full build"), "Voltron - Full build");
        assert_eq!(file_stem("A/B", "C:D"), "A-B - C-D");
    }

    #[test]
    fn a_lifted_picture_is_filed_apart_and_again_when_a_part_is_changed() {
        let mut model = Model::new();
        let id = model.allocate_id();
        model.insert(PartInstance::on_grid(id, PartId(0), 4, Pos::new(0, 0, 0), Orientation::IDENTITY, StepId::FIRST));
        let mut doc = InstructionDocument::blank(&model);
        let block = ins::PageBlock {
            id: BlockId(1),
            kind: BlockKind::Step { step: StepId::FIRST },
            rect: RectMm::new(0.0, 0.0, 100.0, 100.0),
            style: ins::BlockStyle::default(),
        };
        let plain = Look::of_block(&doc, &model, &block);
        assert_eq!(plain, Look::of(&doc), "off unless asked for");
        doc.styles.lift_new = true;
        let lifted = Look::of_block(&doc, &model, &block);
        assert_ne!(lifted.lift, 0);
        assert_ne!(lifted.suffix(), plain.suffix(), "kept under a name of its own");
        let key = |look| PictureKey { step: Some(StepId::FIRST), camera: None, size: (64, 64), source: 7, only: None, look };
        assert_ne!(key(lifted), key(plain));
        // A block that says no; a word on one of the step's parts.
        let mut no = block.clone();
        no.style.lift = Some(false);
        assert_eq!(Look::of_block(&doc, &model, &no).lift, 0);
        doc.set_part_lift(ins::PartLift { flip: true, ..ins::PartLift::auto(id) });
        let worded = Look::of_block(&doc, &model, &block);
        assert!(worded.lift != 0 && worded.lift != lifted.lift);
        assert_ne!(worded.suffix(), lifted.suffix());
    }

    #[test]
    fn a_lift_up_is_an_arrow_down_the_picture_and_a_tight_view_is_caught() {
        use glam::Vec3;
        let seat = litor_model::Aabb { min: [0.0, 0.0, 0.0], max: [40.0, 24.0, 40.0] };
        let group = ins::lift::LiftGroup {
            parts: vec![litor_model::PartInstanceId(1)],
            way: Vec3::Y,
            distance: 48.0,
            seat,
            arrow: (Vec3::new(20.0, 64.0, 20.0), Vec3::new(20.0, 32.0, 20.0)),
        };
        let lift = ins::StepLift { groups: vec![group], ..Default::default() };
        let mut camera = crate::camera::OrbitCamera::default();
        camera.frame(Vec3::new(-10.0, 0.0, -10.0), Vec3::new(50.0, 80.0, 50.0), 1.0);
        let seen = project_lift(&lift, camera.view_projection(1.0), 1.0);
        assert_eq!(seen.arrows.len(), 1);
        let [from, to] = seen.arrows[0];
        assert!(from[1] < to[1], "from the lifted part down to its place: {from:?} {to:?}");
        assert!(!seen.leaves, "framed on everything");
        // Seen from far off, the lift is small on the paper; its arrow is
        // not, and it still ends where the parts go.
        let mut far = camera;
        far.distance *= 12.0;
        let small = project_lift(&lift, far.view_projection(1.0), 1.0);
        let [from, to] = small.arrows[0];
        let length = ((to[0] - from[0]).powi(2) + (to[1] - from[1]).powi(2)).sqrt();
        assert!((length - SHORTEST_ARROW).abs() < 1e-3 && from[1] < to[1], "{from:?} {to:?}");
        // Close in on the seat: the lifted part runs off the top.
        camera.target = Vec3::new(20.0, 0.0, 20.0);
        camera.distance = 60.0;
        assert!(project_lift(&lift, camera.view_projection(1.0), 1.0).leaves);
        // Looked at straight down the lift, there is no arrow worth drawing.
        camera.pitch = 1.5;
        camera.distance = 600.0;
        camera.target = Vec3::new(20.0, 30.0, 20.0);
        assert!(project_lift(&lift, camera.view_projection(1.0), 1.0).arrows.is_empty());
    }

    #[test]
    fn a_step_picture_marks_what_is_new_and_lightens_what_came_before() {
        let red = [0.6, 0.02, 0.02, 1.0];
        let both = Look { highlight: true, dim: true, lift: 0 };
        // Built in this step: its own colour, with the edge.
        assert_eq!(both.paint(red, 4, 4), (red, litor_render::FLAG_NEW));
        // Built before: lighter, towards the paper, still red-ish, not
        // see-through.
        let (earlier, flags) = both.paint(red, 2, 4);
        assert_eq!(flags, 0);
        assert!(earlier[0] > red[0] && earlier[1] > red[1] && earlier[0] > earlier[1], "{earlier:?}");
        assert_eq!(earlier[3], 1.0, "lightened, not transparent");
        // Each switch on its own.
        assert_eq!(Look { highlight: false, dim: true, lift: 0 }.paint(red, 4, 4), (red, 0));
        assert_eq!(Look { highlight: true, dim: false, lift: 0 }.paint(red, 2, 4), (red, 0));
        assert_eq!(Look::default().paint(red, 2, 4), (red, 0));
        // A document's switches are its look, and a plain look keeps the
        // names pictures were kept under before there were looks.
        let doc = InstructionDocument::blank(&litor_model::Model::new());
        assert_eq!(Look::of(&doc), both);
        assert_eq!(Look::default().suffix(), "");
        assert_ne!(both.suffix(), Look { highlight: true, dim: false, lift: 0 }.suffix());
    }

    /// A picture file of this size, in a folder of its own.
    fn picture(tag: &str, w: u32, h: u32, alpha: bool) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("litor-manual-image-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(format!("{tag}.png"));
        let mut image = image::RgbaImage::from_pixel(w, h, image::Rgba([200, 40, 40, 255]));
        if alpha {
            image.put_pixel(0, 0, image::Rgba([0, 0, 0, 0]));
        }
        image.save(&path).unwrap();
        path
    }

    #[test]
    fn a_small_image_file_is_carried_as_it_is() {
        let path = picture("small", 40, 20, false);
        let file = read_image_file(&path).expect("reads");
        assert_eq!((file.name.as_str(), file.pixels), ("small.png", (40, 20)));
        assert_eq!(file.bytes, std::fs::read(&path).unwrap(), "the file's own bytes");
        let shown = decode_file_picture(&file.bytes, 16).expect("decodes");
        assert_eq!(shown.size, [16, 8], "drawn no larger than asked, at its shape");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_large_image_file_is_scaled_down_and_keeps_its_see_through_parts() {
        let path = picture("wide", FILE_MAX_SIDE + 600, 300, true);
        let file = read_image_file(&path).expect("reads");
        assert_eq!(file.pixels.0, FILE_MAX_SIDE);
        assert_eq!(image::guess_format(&file.bytes).unwrap(), image::ImageFormat::Png, "it has see-through parts");
        let opaque = picture("opaque", FILE_MAX_SIDE + 600, 300, false);
        let file = read_image_file(&opaque).expect("reads");
        assert_eq!(image::guess_format(&file.bytes).unwrap(), image::ImageFormat::Jpeg, "a photograph goes as a JPEG");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
        let _ = std::fs::remove_dir_all(opaque.parent().unwrap());
    }

    #[test]
    fn a_file_that_is_not_a_png_or_jpeg_is_refused_with_a_reason() {
        let dir = std::env::temp_dir().join(format!("litor-manual-image-bad-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("notes.png");
        std::fs::write(&path, b"not a picture at all").unwrap();
        assert!(read_image_file(&path).is_err());
        assert!(decode_file_picture(b"not a picture at all", 64).is_err(), "a carried image that is not one draws nothing");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_step_with_no_view_is_seen_as_the_camera_starts() {
        // The turn signs compare views against this when a step has none.
        let start = crate::camera::OrbitCamera::default();
        assert_eq!(ins::turns::DEFAULT_VIEW, [start.yaw, start.pitch]);
    }
}
