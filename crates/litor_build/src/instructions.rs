//! Instruction documents: a build's steps laid out as printed pages.
//!
//! IA V1.1 keeps two things apart that are easy to run together. A
//! [`litor_model::Step`] is build order — which parts have appeared by now —
//! and lives in the model. An [`InstructionPage`] is print layout — what goes
//! where on a sheet of paper — and lives here, in a document made *from* the
//! steps. One page can hold several steps, and one step can be spread over a
//! detail page; neither knows how the other is cut.
//!
//! Everything in a document points at the model by its stable ids: steps by
//! [`StepId`], submodels by [`SubmodelId`]'s number. Nothing is copied out of
//! the model except a small fingerprint of each step ([`Source`]), and that
//! is only there so the document can tell that the model has moved on.
//!
//! **A model change never rewrites a document by itself.** When the steps
//! change, [`InstructionDocument::review`] says how, and only
//! [`InstructionDocument::relink`] — the builder's "Update document" — brings
//! the pages back in line.

use std::collections::{BTreeMap, HashMap, HashSet};

use litor_model::{FlexKind, Model, PartId, PartInstance, StepId, SubmodelId};
use serde::{Deserialize, Serialize};

pub mod checks;
pub mod grid;
pub mod images;
pub mod layout;
pub mod lift;
pub mod lint;
pub mod objects;
pub mod subbuild;
pub mod turns;

pub use checks::{Finding, Severity, Target};
pub use grid::PageGrid;
pub use images::{ImageData, ImageId, ManualImage};
pub use lift::{Joins, PartLift, StepLift};
pub use objects::{Grip, Guide, Snapped};
pub use subbuild::{Assembly, Numbers, StepTiles, SubBuild};

// ---------------------------------------------------------------------------
// ids
// ---------------------------------------------------------------------------

/// A document's id, unique within its project.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct DocumentId(pub u32);

/// A page's id, unique within its document and never reused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct PageId(pub u32);

/// A block's id, unique within its document and never reused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct BlockId(pub u32);

/// A section's id, unique within its document and never reused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct SectionId(pub u32);

// ---------------------------------------------------------------------------
// paper
// ---------------------------------------------------------------------------

/// A sheet size.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum PageSize {
    #[default]
    A4,
    Letter,
}

impl PageSize {
    pub const ALL: [Self; 2] = [Self::A4, Self::Letter];

    /// Width and height in millimetres, portrait.
    pub fn portrait_mm(self) -> (f32, f32) {
        match self {
            Self::A4 => (210.0, 297.0),
            Self::Letter => (215.9, 279.4),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::A4 => "A4",
            Self::Letter => "Letter",
        }
    }
}

/// Which way up the sheet is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum PageOrientation {
    Portrait,
    #[default]
    Landscape,
}

impl PageOrientation {
    pub const ALL: [Self; 2] = [Self::Portrait, Self::Landscape];

    pub fn label(self) -> &'static str {
        match self {
            Self::Portrait => "portrait",
            Self::Landscape => "landscape",
        }
    }
}

/// The paper a document is laid out on.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PagePreset {
    pub size: PageSize,
    pub orientation: PageOrientation,
    /// The same on all four sides.
    pub margin_mm: f32,
}

impl Default for PagePreset {
    fn default() -> Self {
        Self { size: PageSize::A4, orientation: PageOrientation::Landscape, margin_mm: 12.0 }
    }
}

impl PagePreset {
    /// Every size in both orientations, as the page-size menu offers them.
    pub fn choices() -> Vec<Self> {
        let mut out = Vec::new();
        for size in PageSize::ALL {
            for orientation in PageOrientation::ALL {
                out.push(Self { size, orientation, ..Self::default() });
            }
        }
        out
    }

    /// Width and height of the sheet in millimetres.
    pub fn dimensions_mm(&self) -> (f32, f32) {
        let (w, h) = self.size.portrait_mm();
        match self.orientation {
            PageOrientation::Portrait => (w, h),
            PageOrientation::Landscape => (h, w),
        }
    }

    /// "A4 landscape".
    pub fn label(&self) -> String {
        format!("{} {}", self.size.label(), self.orientation.label())
    }

    /// Whether two presets are the same sheet, margins aside.
    pub fn same_sheet(&self, other: &Self) -> bool {
        self.size == other.size && self.orientation == other.orientation
    }

    /// The area inside the margins, less a band at the foot for the page
    /// number.
    pub fn content(&self) -> RectMm {
        let (w, h) = self.dimensions_mm();
        let m = self.margin_mm.clamp(0.0, w.min(h) / 4.0);
        RectMm { x: m, y: m, w: w - 2.0 * m, h: h - 2.0 * m - FOOTER_MM }
    }
}

/// The band under the content for the page number.
pub const FOOTER_MM: f32 = 8.0;
/// The space between two step blocks on a page.
const GAP_MM: f32 = 8.0;

/// A rectangle on the page, in millimetres from the sheet's top left.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct RectMm {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl RectMm {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    /// Carry a rectangle from one content area to another, keeping its place
    /// and size as a share of it.
    fn rescaled(self, from: RectMm, to: RectMm) -> Self {
        let sx = to.w / from.w.max(1e-3);
        let sy = to.h / from.h.max(1e-3);
        Self {
            x: to.x + (self.x - from.x) * sx,
            y: to.y + (self.y - from.y) * sy,
            w: self.w * sx,
            h: self.h * sy,
        }
    }
}

// ---------------------------------------------------------------------------
// templates
// ---------------------------------------------------------------------------

/// How step pages are cut: how many steps share a sheet, and how they sit
/// on it.
///
/// The first three follow the sheet's shape: side by side on a landscape
/// sheet, one over another on a portrait one. A [`PageGrid`] is rows ×
/// columns whatever the paper, read left to right and down. `Auto` picks a
/// grid page by page from the steps' size: small steps share a sheet, a big
/// one gets room ([`grid`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Template {
    OnePerPage,
    #[default]
    TwoPerPage,
    ThreePerPage,
    Grid(PageGrid),
    Auto,
}

impl Template {
    pub const ALL: [Self; 3] = [Self::OnePerPage, Self::TwoPerPage, Self::ThreePerPage];

    /// The most steps a page cut this way holds: for Auto, its largest grid.
    pub fn per_page(self) -> usize {
        match self {
            Self::OnePerPage => 1,
            Self::TwoPerPage => 2,
            Self::ThreePerPage => 3,
            Self::Grid(g) => g.capacity(),
            Self::Auto => grid::AUTO_MOST,
        }
    }

    /// Its English name. A grid's is "Rows × columns": whoever shows it
    /// writes the numbers in.
    pub fn label(self) -> &'static str {
        match self {
            Self::OnePerPage => "1 step per page",
            Self::TwoPerPage => "2 steps per page",
            Self::ThreePerPage => "3 steps per page",
            Self::Grid(_) => "Rows × columns",
            Self::Auto => "Auto · by step size",
        }
    }
}

/// What a page is for. The layout template it was cut from, kept so a
/// re-layout knows which pages are the steps' and which are the builder's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "layout", rename_all = "snake_case")]
pub enum PageLayout {
    /// The front cover: the title and the finished model.
    Cover,
    /// Every part the build uses.
    PartsList,
    /// Step blocks, at most this many to a sheet.
    Steps {
        per_page: u8,
        /// How this page is cut when it is not the document's way: the
        /// builder's choice for it, kept through a re-layout by the step
        /// the page starts with.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        template: Option<Template>,
    },
    /// Whatever the builder put on it.
    Blank,
}

impl PageLayout {
    pub fn is_steps(self) -> bool {
        matches!(self, Self::Steps { .. })
    }
}

// ---------------------------------------------------------------------------
// blocks, pages, sections
// ---------------------------------------------------------------------------

/// What a block shows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BlockKind {
    /// A build step: its number, the parts it adds, and the model as it
    /// stands at the end of it.
    Step { step: StepId },
    /// Words.
    Text { text: String },
    /// A parts list: what one step adds, or with `None` the whole build.
    PartsList {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        step: Option<StepId>,
        /// The first line it shows: a list longer than one page goes on
        /// in the next page's block from where this one stops.
        #[serde(default, skip_serializing_if = "is_zero")]
        from: u32,
    },
    /// A picture of the model: as it stands after a step, or with `None`
    /// finished.
    Image {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        step: Option<StepId>,
    },
    /// An arrow from one point to another, in millimetres on the page.
    Arrow { from: [f32; 2], to: [f32; 2] },
    /// A note in a tinted box: "Press firmly until it clicks".
    Callout { text: String },
    /// A plain box, to frame or group things on the page.
    Shape,
    /// An assembly built once and placed several times: its steps in a
    /// frame, one copy's parts and pictures, "×N" in the corner. See
    /// [`subbuild`].
    SubBuild {
        /// The steps in this frame. A sub-build too long for one block
        /// goes on in the next, its numbers running on.
        steps: Vec<StepId>,
        /// Every copy placed, by submodel number; the first is pictured.
        copies: Vec<u32>,
        /// The step that attaches the copies.
        placed: StepId,
        /// The number the first of `steps` is printed with.
        first: u32,
    },
    /// "Turn the model": a round arrow by a step whose view has swung
    /// round from the one before. Put down by itself when the view turns
    /// that far ([`turns`]), and the builder's to move or take off.
    Turn {
        /// The step it stands by.
        step: StepId,
        /// Which way the reader turns the model, seen from above.
        clockwise: bool,
    },
    /// A picture from a file, carried inside the document
    /// ([`InstructionDocument::images`]).
    ImageFile { image: ImageId },
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

impl BlockKind {
    /// The step this block is about, if it is about one.
    pub fn step(&self) -> Option<StepId> {
        match self {
            Self::Step { step } | Self::Turn { step, .. } => Some(*step),
            Self::PartsList { step, .. } | Self::Image { step } => *step,
            Self::Text { .. }
            | Self::Arrow { .. }
            | Self::Callout { .. }
            | Self::Shape
            | Self::SubBuild { .. }
            | Self::ImageFile { .. } => None,
        }
    }

    /// Whether it is drawn over what is under it rather than beside it: an
    /// arrow over what it points at, a turn sign over its step's picture.
    pub fn overlays(&self) -> bool {
        matches!(self, Self::Arrow { .. } | Self::Turn { .. })
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Step { .. } => "Step block",
            Self::Text { .. } => "Text",
            Self::PartsList { .. } => "Parts list",
            Self::Image { .. } => "Picture",
            Self::Arrow { .. } => "Arrow",
            Self::Callout { .. } => "Callout",
            Self::Shape => "Box",
            Self::SubBuild { .. } => "Sub-build",
            Self::Turn { .. } => "Turn sign",
            Self::ImageFile { .. } => "Image file",
        }
    }

    /// The words it carries, for a block that carries words.
    pub fn text(&self) -> Option<&str> {
        match self {
            Self::Text { text } | Self::Callout { text } => Some(text),
            _ => None,
        }
    }
}

/// Where a step block's parts box sits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum CalloutAt {
    #[default]
    TopLeft,
    Top,
    Left,
}

impl CalloutAt {
    pub const ALL: [Self; 3] = [Self::TopLeft, Self::Top, Self::Left];

    pub fn label(self) -> &'static str {
        match self {
            Self::TopLeft => "Top left",
            Self::Top => "Top",
            Self::Left => "Left",
        }
    }
}

fn yes() -> bool {
    true
}

fn twelve() -> f32 {
    12.0
}

/// How a block is drawn. Every field has a default, so a block written by a
/// later build with more to say still loads here.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BlockStyle {
    /// A step block shows its number.
    #[serde(default = "yes")]
    pub show_number: bool,
    /// A step block shows the box of parts it adds.
    #[serde(default = "yes")]
    pub show_parts: bool,
    #[serde(default)]
    pub parts_at: CalloutAt,
    /// Where this block's picture is taken from, when it is not the step's
    /// own view: target x, y, z, yaw, pitch, distance — as a step's view.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera: Option<[f32; 6]>,
    /// Text size, in points.
    #[serde(default = "twelve")]
    pub text_pt: f32,
    /// An arrow: straight, or bowed to one side.
    #[serde(default, skip_serializing_if = "ArrowCurve::is_straight")]
    pub curve: ArrowCurve,
    /// An arrow's line weight in points, when it is not the document's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weight_pt: Option<f32>,
    /// An arrow's heads, when they are not the document's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ends: Option<ArrowEnds>,
    /// An image keeps its picture's shape as it is resized. Off, it fills
    /// whatever box it is given.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub keep_aspect: bool,
    /// A step block draws what its step adds lifted out, with an arrow
    /// into place ([`lift`]), when it is not the document's way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lift: Option<bool>,
    /// A box that is a ruler at actual size, this many studs long
    /// ([`layout::ruler`]). Kept on a plain box's style rather than as a
    /// kind of its own so that a 17 build that predates it opens the
    /// document: it sees a box where the ruler was, and drops the field if
    /// it saves — as with `lift`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ruler: Option<u8>,
}

fn is_true(b: &bool) -> bool {
    *b
}

impl Default for BlockStyle {
    fn default() -> Self {
        Self {
            show_number: true,
            show_parts: true,
            parts_at: CalloutAt::TopLeft,
            camera: None,
            text_pt: 12.0,
            curve: ArrowCurve::Straight,
            weight_pt: None,
            ends: None,
            keep_aspect: true,
            lift: None,
            ruler: None,
        }
    }
}

/// An arrow's line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ArrowCurve {
    #[default]
    Straight,
    /// Bowed to the left of the way it points, a fifth of its length.
    Curved,
}

impl ArrowCurve {
    pub const ALL: [Self; 2] = [Self::Straight, Self::Curved];

    pub fn label(self) -> &'static str {
        match self {
            Self::Straight => "Straight",
            Self::Curved => "Curved",
        }
    }

    fn is_straight(&self) -> bool {
        *self == Self::Straight
    }
}

/// Which ends of an arrow carry a head.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ArrowEnds {
    /// A line, no heads.
    Plain,
    /// A head where it points.
    #[default]
    End,
    /// A head at both ends.
    Both,
}

impl ArrowEnds {
    pub const ALL: [Self; 3] = [Self::Plain, Self::End, Self::Both];

    pub fn label(self) -> &'static str {
        match self {
            Self::Plain => "Plain line",
            Self::End => "Plain to arrow",
            Self::Both => "Arrow both ends",
        }
    }
}

/// How a callout's box is tinted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum NoteTint {
    /// Pale yellow, as a sticky note.
    #[default]
    Note,
    /// The parts box's light grey.
    Grey,
}

impl NoteTint {
    pub const ALL: [Self; 2] = [Self::Note, Self::Grey];

    pub fn label(self) -> &'static str {
        match self {
            Self::Note => "Note",
            Self::Grey => "Grey",
        }
    }
}

fn two() -> f32 {
    2.0
}

fn three_quarters() -> f32 {
    0.75
}

/// The document's styles: what text, arrows and boxes look like unless a
/// block says otherwise. Changed once in Page setup, so every page matches.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DocStyles {
    /// A text block's size, in points.
    #[serde(default = "twelve")]
    pub text_pt: f32,
    /// An arrow's line weight, in points.
    #[serde(default = "two")]
    pub arrow_pt: f32,
    #[serde(default)]
    pub arrow_ends: ArrowEnds,
    /// The edge of a box or a callout, in points.
    #[serde(default = "three_quarters")]
    pub box_pt: f32,
    #[serde(default)]
    pub note: NoteTint,
    /// Every step block draws what its step adds lifted out, with an arrow
    /// into place, unless the block says otherwise ([`lift`]). Off unless
    /// asked for: most steps read well without.
    #[serde(default, skip_serializing_if = "is_false")]
    pub lift_new: bool,
    /// A parts box or a parts list prints the length of an axle, a beam, a
    /// bar or a hose in a circle by its picture, as official manuals do
    /// ([`litor_parts::length`]). On unless turned off, and written only
    /// when off: a 17 build that predates it reads the document as it did.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub show_lengths: bool,
}

fn is_false(b: &bool) -> bool {
    !*b
}

impl Default for DocStyles {
    fn default() -> Self {
        Self {
            text_pt: 12.0,
            arrow_pt: 2.0,
            arrow_ends: ArrowEnds::End,
            box_pt: 0.75,
            note: NoteTint::Note,
            lift_new: false,
            show_lengths: true,
        }
    }
}

impl DocStyles {
    /// An arrow's weight and heads: its own, or the document's.
    pub fn arrow(&self, style: &BlockStyle) -> (f32, ArrowEnds) {
        (style.weight_pt.unwrap_or(self.arrow_pt), style.ends.unwrap_or(self.arrow_ends))
    }
}

/// One thing on a page.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PageBlock {
    pub id: BlockId,
    #[serde(flatten)]
    pub kind: BlockKind,
    pub rect: RectMm,
    #[serde(default)]
    pub style: BlockStyle,
}

impl PageBlock {
    /// What the page designer calls it: its kind's name, or "Ruler" for a
    /// box that is one.
    pub fn label(&self) -> &'static str {
        if self.is_ruler() { "Ruler" } else { self.kind.label() }
    }

    /// A box that is a ruler at actual size ([`BlockStyle::ruler`]).
    pub fn is_ruler(&self) -> bool {
        matches!(self.kind, BlockKind::Shape) && self.style.ruler.is_some()
    }

    /// A ruler's studs, when it is one.
    pub fn ruler_studs(&self) -> Option<u8> {
        self.style.ruler.filter(|_| self.is_ruler())
    }
}

/// One sheet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InstructionPage {
    pub id: PageId,
    #[serde(flatten)]
    pub layout: PageLayout,
    #[serde(default)]
    pub blocks: Vec<PageBlock>,
}

impl InstructionPage {
    /// The steps this page shows, in the order its blocks are: a step
    /// block's, and every step in a sub-build's frame.
    pub fn steps(&self) -> impl Iterator<Item = StepId> + '_ {
        self.blocks
            .iter()
            .flat_map(|b| match &b.kind {
                BlockKind::Step { step } => std::slice::from_ref(step),
                BlockKind::SubBuild { steps, .. } => steps.as_slice(),
                _ => &[],
            })
            .copied()
    }

    /// The steps this page shows as step blocks of their own.
    pub fn main_steps(&self) -> impl Iterator<Item = StepId> + '_ {
        self.blocks.iter().filter_map(|b| match b.kind {
            BlockKind::Step { step } => Some(step),
            _ => None,
        })
    }

    pub fn block(&self, id: BlockId) -> Option<&PageBlock> {
        self.blocks.iter().find(|b| b.id == id)
    }
}

/// A run of steps with a heading of its own — "Legs", "Body".
///
/// A section starts at a step and runs until the next one starts. Made from
/// the model's submodels when the document is, and the builder can start one
/// anywhere: it is the document's, not the model's.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Section {
    pub id: SectionId,
    pub name: String,
    /// The step it starts at.
    pub first: StepId,
    /// The submodel it was made from, if it was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub submodel: Option<u32>,
}

// ---------------------------------------------------------------------------
// the source fingerprint
// ---------------------------------------------------------------------------

/// What one step was when the document was last brought in line with it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SourceStep {
    pub id: StepId,
    pub name: String,
    /// How many parts it added.
    pub parts: u32,
    /// Which parts those were, as a hash of their ids.
    pub digest: u64,
}

/// The model's steps as the document last saw them, and the saved revision
/// they were at.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Source {
    /// The build log's revision; 0 for a model never saved.
    #[serde(default)]
    pub revision: u64,
    #[serde(default)]
    pub steps: Vec<SourceStep>,
}

impl Source {
    /// The model's steps now.
    pub fn of(model: &Model, revision: u64) -> Self {
        let mut members: HashMap<StepId, Vec<u64>> = HashMap::new();
        for inst in model.iter() {
            members.entry(inst.step).or_default().push(inst.id.0);
        }
        let steps = model
            .steps()
            .iter()
            .map(|s| {
                let mut ids = members.remove(&s.id).unwrap_or_default();
                ids.sort_unstable();
                SourceStep { id: s.id, name: s.name.clone(), parts: ids.len() as u32, digest: digest(&ids) }
            })
            .collect();
        Self { revision, steps }
    }

    /// Whether the model's steps are what they were: same order, same
    /// names, same parts in each.
    pub fn matches(&self, model: &Model) -> bool {
        let now = Self::of(model, self.revision);
        now.steps == self.steps
    }

    /// One number for the revision and every step's parts: what a picture
    /// frozen at this source is filed under. Never 0.
    pub fn fingerprint(&self) -> u64 {
        let mut words = vec![self.revision];
        for s in &self.steps {
            words.extend([u64::from(s.id.0), u64::from(s.parts), s.digest]);
        }
        digest(&words).max(1)
    }
}

/// FNV-1a over the ids. Written out rather than `DefaultHasher`, which is
/// free to change between Rust releases — and this number is saved.
fn digest(ids: &[u64]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for id in ids {
        for byte in id.to_le_bytes() {
            h ^= u64::from(byte);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    h
}

/// One way the model's steps differ from what a document was made from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    /// A step the document has never seen. `number` is its place now.
    Added { number: usize, parts: u32 },
    /// A step that is gone from the model.
    Removed { name: String },
    /// A step that brings in more parts than it did.
    Gained { number: usize, parts: u32 },
    /// A step that brings in fewer.
    Lost { number: usize, parts: u32 },
    /// A step with as many parts as before, but other ones.
    Swapped { number: usize },
    /// Steps given new names.
    Renamed { numbers: Vec<usize> },
    /// The steps are in another order.
    Reordered,
}

impl Change {
    /// The sentence a review list shows.
    pub fn describe(&self) -> String {
        let parts = |n: u32| if n == 1 { "1 part".to_owned() } else { format!("{n} parts") };
        match self {
            Self::Added { number, parts: n } => format!("New step {number} · {}", parts(*n)),
            Self::Removed { name } => format!("{name} is no longer in the model"),
            Self::Gained { number, parts: n } => format!("+{} in step {number}", parts(*n)),
            Self::Lost { number, parts: n } => format!("Step {number} lost {}", parts(*n)),
            Self::Swapped { number } => format!("Step {number} has other parts"),
            Self::Renamed { numbers } => match numbers.as_slice() {
                [one] => format!("Step {one} renamed"),
                [a, b] => format!("Steps {a} and {b} renamed"),
                many => format!("{} steps renamed", many.len()),
            },
            Self::Reordered => "The steps are in another order".into(),
        }
    }

    /// The step, by its place now, this is about — for "page 10 needs a new
    /// picture".
    pub fn step_number(&self) -> Option<usize> {
        match self {
            Self::Added { number, .. }
            | Self::Gained { number, .. }
            | Self::Lost { number, .. }
            | Self::Swapped { number } => Some(*number),
            _ => None,
        }
    }
}

// ---------------------------------------------------------------------------
// the document
// ---------------------------------------------------------------------------

fn english() -> String {
    "English".into()
}

/// A manual: pages laid out from the model's steps.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InstructionDocument {
    pub id: DocumentId,
    pub title: String,
    #[serde(default = "english")]
    pub language: String,
    /// The model's steps when the document was last brought in line.
    #[serde(default)]
    pub source: Source,
    #[serde(default)]
    pub preset: PagePreset,
    /// How the step pages are cut.
    #[serde(default)]
    pub template: Template,
    #[serde(default)]
    pub sections: Vec<Section>,
    #[serde(default)]
    pub pages: Vec<InstructionPage>,
    /// The next page, block or section id to hand out.
    #[serde(default)]
    pub next_id: u32,
    /// The parts from earlier steps are drawn pushed back: dimmed in Steps,
    /// lightened in a step's picture on the page.
    #[serde(default = "yes")]
    pub dim_earlier: bool,
    /// What a step adds is marked: in Steps, and with an edge in a step's
    /// picture on the page.
    #[serde(default = "yes")]
    pub highlight_new: bool,
    /// When a PDF was last made from it, Unix seconds. Written by export.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exported: Option<u64>,
    /// How text, arrows and boxes look unless a block says otherwise.
    #[serde(default)]
    pub styles: DocStyles,
    /// An assembly built once and placed several times is framed once with
    /// "×N" ([`subbuild`]). Documents saved before there were sub-builds
    /// read as without, and keep their pages until they are laid out again.
    #[serde(default)]
    pub sub_builds: bool,
    /// The pictures from files its image blocks show, carried inside it so
    /// the project opens with them anywhere ([`images`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<ManualImage>,
    /// The builder's word on single parts' lifts, by part id, in id order
    /// ([`lift`]). Only parts with something to say are here.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lifts: Vec<PartLift>,
}

impl InstructionDocument {
    /// An empty document over a model: one blank page and the model's
    /// sections, nothing laid out.
    pub fn blank(model: &Model) -> Self {
        let mut doc = Self {
            id: DocumentId(0),
            title: "Untitled instructions".into(),
            language: english(),
            source: Source::of(model, 0),
            preset: PagePreset::default(),
            template: Template::default(),
            sections: Vec::new(),
            pages: Vec::new(),
            next_id: 0,
            dim_earlier: true,
            highlight_new: true,
            exported: None,
            styles: DocStyles::default(),
            sub_builds: true,
            images: Vec::new(),
            lifts: Vec::new(),
        };
        doc.sections = doc.derive_sections(model);
        let id = doc.page_id();
        doc.pages.push(InstructionPage { id, layout: PageLayout::Blank, blocks: Vec::new() });
        doc
    }

    /// Mint an id for a page, block or section.
    fn mint(&mut self) -> u32 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    fn page_id(&mut self) -> PageId {
        PageId(self.mint())
    }

    fn block_id(&mut self) -> BlockId {
        BlockId(self.mint())
    }

    /// The model's steps, cut into sections by the submodel each mostly
    /// builds. Runs of steps about the same submodel are one section; a
    /// model that is all one assembly is one section.
    fn derive_sections(&mut self, model: &Model) -> Vec<Section> {
        let mut runs: Vec<(StepId, Option<SubmodelId>)> = Vec::new();
        let mut last: Option<SubmodelId> = None;
        let mut by_step: HashMap<StepId, BTreeMap<SubmodelId, usize>> = HashMap::new();
        for inst in model.iter() {
            *by_step.entry(inst.step).or_default().entry(top_level(model, inst.submodel)).or_default() += 1;
        }
        for step in model.steps() {
            // A step that adds nothing gets no page, so no section starts
            // at it: one would be a heading over nothing.
            let Some(counts) = by_step.get(&step.id) else { continue };
            let dominant = counts
                .iter()
                .max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0)))
                .map(|(id, _)| *id)
                .or(last)
                .unwrap_or(SubmodelId::ROOT);
            if runs.last().is_none_or(|(_, s)| *s != Some(dominant)) {
                runs.push((step.id, Some(dominant)));
            }
            last = Some(dominant);
        }
        if runs.len() <= 1 {
            let first = model.steps().first().map_or(StepId::FIRST, |s| s.id);
            let id = SectionId(self.mint());
            return vec![Section { id, name: "Build".into(), first, submodel: None }];
        }
        runs.into_iter()
            .map(|(first, sub)| {
                let sub = sub.filter(|s| *s != SubmodelId::ROOT);
                let name = sub
                    .and_then(|s| model.submodel(s))
                    .map_or_else(|| "Main build".to_owned(), |s| s.name.clone());
                Section { id: SectionId(self.mint()), name, first, submodel: sub.map(|s| s.0) }
            })
            .collect()
    }

    /// The section a step falls in: the last one starting at or before it.
    pub fn section_of(&self, model: &Model, step: StepId) -> Option<&Section> {
        let at = model.step_index(step)?;
        self.sections
            .iter()
            .filter_map(|s| model.step_index(s.first).map(|i| (i, s)))
            .filter(|(i, _)| *i <= at)
            .max_by_key(|(i, _)| *i)
            .map(|(_, s)| s)
            .or_else(|| self.sections.first())
    }

    /// The sections in build order, each with the steps in it — the outline.
    /// Sections whose first step has gone are left out; their steps fall in
    /// the section before.
    pub fn outline(&self, model: &Model) -> Vec<(&Section, Vec<StepId>)> {
        let mut starts: Vec<(usize, &Section)> = self
            .sections
            .iter()
            .filter_map(|s| model.step_index(s.first).map(|i| (i, s)))
            .collect();
        starts.sort_by_key(|(i, _)| *i);
        if starts.is_empty() {
            return Vec::new();
        }
        let steps = model.steps();
        let mut out = Vec::new();
        for (n, (start, section)) in starts.iter().enumerate() {
            // The first section takes any steps before it too.
            let from = if n == 0 { 0 } else { *start };
            let to = starts.get(n + 1).map_or(steps.len(), |(i, _)| *i);
            out.push((*section, steps[from..to].iter().map(|s| s.id).collect()));
        }
        out
    }

    /// Start a section at a step. Refused where one already starts.
    pub fn start_section(&mut self, model: &Model, at: StepId, name: impl Into<String>) -> Option<SectionId> {
        model.step_index(at)?;
        if self.sections.iter().any(|s| s.first == at) {
            return None;
        }
        let id = SectionId(self.mint());
        self.sections.push(Section { id, name: name.into(), first: at, submodel: None });
        Some(id)
    }

    /// Swap words the document wrote for itself, for the same words in
    /// another language: the cover title, the parts heading, a default
    /// section name. Text blocks and section names change only where they
    /// are exactly `from`, so anything the builder typed is left alone.
    ///
    /// Returns how many places changed. `litor_build` knows no languages;
    /// the app hands it both sides of each pair.
    pub fn relabel(&mut self, pairs: &[(&str, &str)]) -> usize {
        let mut changed = 0;
        let swap = |text: &mut String, changed: &mut usize| {
            if let Some((_, to)) = pairs.iter().find(|(from, to)| text == from && from != to) {
                *text = (*to).to_owned();
                *changed += 1;
            }
        };
        for page in &mut self.pages {
            for block in &mut page.blocks {
                if let BlockKind::Text { text } = &mut block.kind {
                    swap(text, &mut changed);
                }
            }
        }
        for section in &mut self.sections {
            swap(&mut section.name, &mut changed);
        }
        changed
    }

    /// How many pages.
    pub fn page_count(&self) -> usize {
        self.pages.len()
    }

    /// The index of the page showing a step's block.
    pub fn page_of_step(&self, step: StepId) -> Option<usize> {
        self.pages.iter().position(|p| p.steps().any(|s| s == step))
    }

    pub fn page(&self, id: PageId) -> Option<&InstructionPage> {
        self.pages.iter().find(|p| p.id == id)
    }

    pub fn page_mut(&mut self, id: PageId) -> Option<&mut InstructionPage> {
        self.pages.iter_mut().find(|p| p.id == id)
    }

    /// A block anywhere in the document, to change it.
    pub fn block_mut(&mut self, id: BlockId) -> Option<&mut PageBlock> {
        self.pages.iter_mut().flat_map(|p| p.blocks.iter_mut()).find(|b| b.id == id)
    }

    /// Whether the model's steps are still what the document was made from.
    pub fn is_current(&self, model: &Model) -> bool {
        self.source.matches(model)
    }

    /// How the model's steps differ from what the document was made from.
    pub fn review(&self, model: &Model) -> Vec<Change> {
        let now = Source::of(model, self.source.revision);
        let before: HashMap<StepId, (usize, &SourceStep)> =
            self.source.steps.iter().enumerate().map(|(i, s)| (s.id, (i, s))).collect();
        let present: HashSet<StepId> = now.steps.iter().map(|s| s.id).collect();
        let mut out = Vec::new();
        let mut renamed = Vec::new();
        for (index, step) in now.steps.iter().enumerate() {
            let number = index + 1;
            match before.get(&step.id) {
                None => out.push(Change::Added { number, parts: step.parts }),
                Some((_, was)) => {
                    if step.parts > was.parts {
                        out.push(Change::Gained { number, parts: step.parts - was.parts });
                    } else if step.parts < was.parts {
                        out.push(Change::Lost { number, parts: was.parts - step.parts });
                    } else if step.digest != was.digest {
                        out.push(Change::Swapped { number });
                    }
                    if step.name != was.name {
                        renamed.push(number);
                    }
                }
            }
        }
        for was in &self.source.steps {
            if !present.contains(&was.id) {
                out.push(Change::Removed { name: if was.name.trim().is_empty() { "A step".into() } else { was.name.clone() } });
            }
        }
        if !renamed.is_empty() {
            out.push(Change::Renamed { numbers: renamed });
        }
        // The order of the steps both sides know.
        let kept_now: Vec<StepId> = now.steps.iter().map(|s| s.id).filter(|id| before.contains_key(id)).collect();
        let kept_before: Vec<StepId> =
            self.source.steps.iter().map(|s| s.id).filter(|id| present.contains(id)).collect();
        if kept_now != kept_before {
            out.push(Change::Reordered);
        }
        out
    }

    /// "Update document": take the model's steps as they are now. Blocks
    /// about steps that are gone are taken off their pages, step pages left
    /// empty go, and each step no page shows gets one, after the page of the
    /// step before it. Everything the builder arranged otherwise stays.
    ///
    /// A step that adds no parts is treated as gone: its step block comes
    /// off, and it gets no page, as when the document was made.
    pub fn relink(&mut self, model: &Model, revision: u64) {
        let present: HashSet<StepId> = model.steps().iter().map(|s| s.id).collect();
        let adding = steps_adding(model);
        for page in &mut self.pages {
            for block in &mut page.blocks {
                if let BlockKind::SubBuild { steps, .. } = &mut block.kind {
                    steps.retain(|s| adding.contains(s));
                }
            }
            page.blocks.retain(|b| match &b.kind {
                BlockKind::Step { step } => adding.contains(step),
                BlockKind::SubBuild { steps, .. } => !steps.is_empty(),
                _ => b.kind.step().is_none_or(|s| present.contains(&s)),
            });
        }
        self.pages.retain(|p| !(p.layout.is_steps() && p.blocks.is_empty()));
        self.sections.retain(|s| present.contains(&s.first));
        if self.sections.is_empty() {
            self.sections = self.derive_sections(model);
        }
        if !self.lifts.is_empty() {
            let ids: HashSet<litor_model::PartInstanceId> = model.iter().map(|i| i.id).collect();
            self.lifts.retain(|l| ids.contains(&l.part));
        }

        let shown: HashSet<StepId> = self.pages.iter().flat_map(|p| p.steps().collect::<Vec<_>>()).collect();
        let mut pending: Vec<StepId> = Vec::new();
        let mut added: Vec<StepId> = Vec::new();
        let steps: Vec<StepId> = model.steps().iter().map(|s| s.id).filter(|s| adding.contains(s)).collect();
        for (index, id) in steps.iter().enumerate() {
            if shown.contains(id) {
                continue;
            }
            // Consecutive missing steps share pages, as the template cuts.
            pending.push(*id);
            let next_missing = steps.get(index + 1).is_some_and(|n| !shown.contains(n));
            if !next_missing {
                let after = steps[..index + 1 - pending.len()]
                    .iter()
                    .rev()
                    .find_map(|s| self.page_of_step(*s))
                    .map_or_else(|| self.front_matter_len(), |p| p + 1);
                let cells: Vec<Cell> = pending.iter().map(|s| Cell::Step(*s)).collect();
                let fit = grid::Fit::new(model, subbuild::Boxes::new(self, model));
                let pages = self.cut_pages(&cells, None, &HashMap::new(), &fit);
                let at = after.min(self.pages.len());
                self.pages.splice(at..at, pages);
                added.append(&mut pending);
            }
        }
        self.mark_turns(model, Some(&added));
        self.source = Source::of(model, revision);
    }

    /// How many pages come before the first step page.
    fn front_matter_len(&self) -> usize {
        self.pages.iter().take_while(|p| matches!(p.layout, PageLayout::Cover | PageLayout::PartsList)).count()
    }

    /// The rectangles of `n` step blocks on one sheet: side by side on a
    /// landscape sheet, one over another on a portrait one.
    pub fn cells(preset: &PagePreset, n: usize) -> Vec<RectMm> {
        let n = n.clamp(1, usize::from(u8::MAX)) as u8;
        match preset.orientation {
            PageOrientation::Landscape => PageGrid { rows: 1, columns: n },
            PageOrientation::Portrait => PageGrid { rows: n, columns: 1 },
        }
        .cells(preset)
    }

    /// A step page holding these cells — step blocks and sub-build frames —
    /// in a grid's cells, in order; `own` is the page's own template, when
    /// it has one.
    fn cell_page(
        &mut self,
        cells: &[Cell],
        grid: PageGrid,
        own: Option<Template>,
        styles: Option<&HashMap<StepId, BlockStyle>>,
    ) -> InstructionPage {
        let rects = grid.cells(&self.preset);
        let id = self.page_id();
        let blocks = cells
            .iter()
            .zip(rects)
            .map(|(cell, rect)| {
                let (kind, style) = match cell {
                    Cell::Step(step) => {
                        (BlockKind::Step { step: *step }, styles.and_then(|s| s.get(step).copied()).unwrap_or_default())
                    }
                    Cell::Sub { steps, copies, placed, first } => (
                        BlockKind::SubBuild { steps: steps.clone(), copies: copies.clone(), placed: *placed, first: *first },
                        BlockStyle::default(),
                    ),
                };
                PageBlock { id: self.block_id(), kind, rect, style }
            })
            .collect();
        let per_page = grid.capacity().min(usize::from(u8::MAX)) as u8;
        InstructionPage { id, layout: PageLayout::Steps { per_page, template: own }, blocks }
    }

    /// Cut cells into step pages: each page as its own template says when
    /// the builder gave the step it starts with one (`own`), else as the
    /// document's does. A page with a template of its own always starts at
    /// its step, so the page before it stops short.
    fn cut_pages(
        &mut self,
        cells: &[Cell],
        styles: Option<&HashMap<StepId, BlockStyle>>,
        own: &HashMap<StepId, Template>,
        fit: &grid::Fit<'_>,
    ) -> Vec<InstructionPage> {
        let style_of = |cell: &Cell| match cell {
            Cell::Step(step) => styles.and_then(|s| s.get(step).copied()).unwrap_or_default(),
            Cell::Sub { .. } => BlockStyle::default(),
        };
        let mut pages = Vec::new();
        let mut at = 0;
        while at < cells.len() {
            let mine = own.get(&cells[at].first_step()).copied();
            let template = mine.unwrap_or(self.template);
            let (grid, mut take) = grid::next_page(template, &self.preset, &cells[at..], fit, &style_of);
            if let Some(next) = cells[at + 1..at + take].iter().position(|c| own.contains_key(&c.first_step())) {
                take = next + 1;
            }
            pages.push(self.cell_page(&cells[at..at + take], grid, mine, styles));
            at += take;
        }
        pages
    }

    /// Give one step page a template of its own, or with `None` hand it
    /// back to the document's, and cut the step pages again. The page keeps
    /// starting at the step it starts at now.
    pub fn set_page_template(&mut self, model: &Model, page: PageId, template: Option<Template>) -> bool {
        let Some(page) = self.page_mut(page) else { return false };
        let PageLayout::Steps { template: own, .. } = &mut page.layout else { return false };
        *own = template;
        self.relayout(model, self.template);
        true
    }

    /// The cover: the title over the finished model.
    fn cover_page(&mut self) -> InstructionPage {
        let c = self.preset.content();
        let title = 22.0;
        let id = self.page_id();
        let blocks = vec![
            PageBlock {
                id: self.block_id(),
                kind: BlockKind::Text { text: self.title.clone() },
                rect: RectMm::new(c.x, c.y, c.w, title),
                style: BlockStyle { text_pt: 28.0, ..BlockStyle::default() },
            },
            PageBlock {
                id: self.block_id(),
                kind: BlockKind::Image { step: None },
                rect: RectMm::new(c.x, c.y + title + GAP_MM, c.w, c.h - title - GAP_MM),
                style: BlockStyle::default(),
            },
        ];
        InstructionPage { id, layout: PageLayout::Cover, blocks }
    }

    /// Every part the build uses, under a heading: as many pages as its
    /// lines need, each going on from where the one before stopped.
    fn parts_pages(&mut self, model: &Model) -> Vec<InstructionPage> {
        let c = self.preset.content();
        let heading = 12.0;
        let list = RectMm::new(c.x, c.y + heading + GAP_MM / 2.0, c.w, c.h - heading - GAP_MM / 2.0);
        let per = layout::parts_capacity(list).max(1);
        let lines = parts_list(model, None).len();
        (0..lines.div_ceil(per).max(1))
            .map(|n| {
                let id = self.page_id();
                let blocks = vec![
                    PageBlock {
                        id: self.block_id(),
                        kind: BlockKind::Text { text: "Parts".into() },
                        rect: RectMm::new(c.x, c.y, c.w, heading),
                        style: BlockStyle { text_pt: 18.0, ..BlockStyle::default() },
                    },
                    PageBlock {
                        id: self.block_id(),
                        kind: BlockKind::PartsList { step: None, from: (n * per) as u32 },
                        rect: list,
                        style: BlockStyle::default(),
                    },
                ];
                InstructionPage { id, layout: PageLayout::PartsList, blocks }
            })
            .collect()
    }

    /// Cut the steps into step pages as the template says, a new sheet at
    /// each section. Steps that add no parts are left out; see
    /// [`empty_steps`]. A page the builder gave a template of its own
    /// (`own`, by the step it starts with) is cut its way.
    ///
    /// With sub-builds on, the steps of an assembly built once and placed
    /// several times go in frames, as many to a frame as a cell holds,
    /// where its first step falls; the step placing it follows them as a
    /// step block of its own. Under Auto a frame holds what half a sheet
    /// does.
    fn lay_out_steps(
        &mut self,
        model: &Model,
        styles: Option<&HashMap<StepId, BlockStyle>>,
        own: &HashMap<StepId, Template>,
    ) -> Vec<InstructionPage> {
        let adding = steps_adding(model);
        let subs = if self.sub_builds { subbuild::sub_builds(model) } else { Vec::new() };
        let framed: HashMap<StepId, usize> =
            subs.iter().enumerate().flat_map(|(i, s)| s.steps.iter().map(move |step| (*step, i))).collect();
        let cell_grid = self.template.grid(&self.preset).or_else(|| Template::TwoPerPage.grid(&self.preset));
        let capacity = cell_grid
            .and_then(|g| g.cells(&self.preset).first().copied())
            .map_or(1, layout::sub_build_capacity);
        let fit = grid::Fit::new(model, subbuild::Boxes::of_subs(model, &subs));
        let mut emitted = vec![false; subs.len()];
        let runs: Vec<Vec<StepId>> = self
            .outline(model)
            .into_iter()
            .map(|(_, steps)| steps.into_iter().filter(|s| adding.contains(s)).collect())
            .collect();
        let mut pages = Vec::new();
        for run in runs {
            let mut cells = Vec::new();
            for step in run {
                let Some(&i) = framed.get(&step) else {
                    cells.push(Cell::Step(step));
                    continue;
                };
                let sub = &subs[i];
                if !emitted[i] {
                    emitted[i] = true;
                    let copies: Vec<u32> = sub.copies.iter().map(|c| c.0).collect();
                    for (n, chunk) in sub.steps.chunks(capacity).enumerate() {
                        cells.push(Cell::Sub {
                            steps: chunk.to_vec(),
                            copies: copies.clone(),
                            placed: sub.placed,
                            first: (n * capacity + 1) as u32,
                        });
                    }
                }
                if step == sub.placed {
                    cells.push(Cell::Step(step));
                }
            }
            pages.extend(self.cut_pages(&cells, styles, own, &fit));
        }
        pages
    }

    /// Cut the step pages again under another template. The cover, the parts
    /// list and pages the builder made stay where they are; each step keeps
    /// the style its block had, a page given a template of its own keeps it,
    /// and each turn sign stays by its step where it was in the step's block.
    pub fn relayout(&mut self, model: &Model, template: Template) {
        let signs = turns::Carried::take(self, model);
        self.relayout_carrying(model, template, signs);
    }

    /// [`Self::relayout`], with the turn signs already lifted off.
    fn relayout_carrying(&mut self, model: &Model, template: Template, signs: turns::Carried) {
        self.template = template;
        let styles: HashMap<StepId, BlockStyle> = self
            .pages
            .iter()
            .flat_map(|p| p.blocks.iter())
            .filter_map(|b| match b.kind {
                BlockKind::Step { step } => Some((step, b.style)),
                _ => None,
            })
            .collect();
        let own: HashMap<StepId, Template> = self
            .pages
            .iter()
            .filter_map(|p| match p.layout {
                PageLayout::Steps { template: Some(t), .. } => Some((p.steps().next()?, t)),
                _ => None,
            })
            .collect();
        let at = self.pages.iter().position(|p| p.layout.is_steps()).unwrap_or(self.pages.len());
        self.pages.retain(|p| !p.layout.is_steps());
        let laid = self.lay_out_steps(model, Some(&styles), &own);
        let at = at.min(self.pages.len());
        self.pages.splice(at..at, laid);
        signs.put_back(self, model);
    }

    /// Put the document on other paper. Every block keeps its place as a
    /// share of the content area; step pages are cut again so the blocks
    /// sit side by side or one over another as the sheet's shape asks.
    pub fn set_preset(&mut self, model: &Model, preset: PagePreset) {
        let from = self.preset.content();
        let turned = self.preset.orientation != preset.orientation;
        // Where each turn sign sits in its step's block, read before the
        // blocks are stretched to the new sheet.
        let signs = turned.then(|| turns::Carried::take(self, model));
        self.preset = preset;
        let to = self.preset.content();
        let aspects: HashMap<BlockId, f32> = self
            .pages
            .iter()
            .flat_map(|p| &p.blocks)
            .filter(|b| b.style.keep_aspect)
            .filter_map(|b| Some((b.id, self.image_aspect(b)?)))
            .collect();
        for page in &mut self.pages {
            for block in &mut page.blocks {
                block.rect = block.rect.rescaled(from, to);
                match &mut block.kind {
                    BlockKind::Arrow { from: a, to: b } => {
                        for p in [&mut *a, &mut *b] {
                            let r = RectMm::new(p[0], p[1], 0.0, 0.0).rescaled(from, to);
                            *p = [r.x, r.y];
                        }
                        block.rect = objects::arrow_rect(*a, *b);
                    }
                    // A sign stays round, an image its own shape.
                    BlockKind::Turn { .. } => {
                        let side = block.rect.w.min(block.rect.h);
                        block.rect = RectMm { w: side, h: side, ..block.rect };
                    }
                    BlockKind::ImageFile { .. } => {
                        if let Some(aspect) = aspects.get(&block.id) {
                            block.rect = images::fit_aspect(block.rect, *aspect);
                        }
                    }
                    // A ruler is actual size on any paper.
                    BlockKind::Shape if block.style.ruler.is_some() => {
                        let (w, h) = layout::ruler_size(block.style.ruler.unwrap_or(1));
                        block.rect = RectMm { w, h, ..block.rect };
                    }
                    _ => {}
                }
            }
        }
        if let Some(signs) = signs {
            self.relayout_carrying(model, self.template, signs);
        }
    }
}

/// What one cell of a step page holds while the pages are being cut.
enum Cell {
    Step(StepId),
    Sub { steps: Vec<StepId>, copies: Vec<u32>, placed: StepId, first: u32 },
}

impl Cell {
    /// The step it shows first: what a page starting with it is known by.
    fn first_step(&self) -> StepId {
        match self {
            Self::Step(step) => *step,
            Self::Sub { steps, placed, .. } => steps.first().copied().unwrap_or(*placed),
        }
    }
}

/// The submodel directly under the model that holds this one.
fn top_level(model: &Model, mut id: SubmodelId) -> SubmodelId {
    for _ in 0..64 {
        match model.submodel(id).and_then(|s| s.parent) {
            Some(parent) if parent != SubmodelId::ROOT => id = parent,
            _ => return id,
        }
    }
    id
}

/// The steps that add at least one part.
fn steps_adding(model: &Model) -> HashSet<StepId> {
    model.iter().map(|i| i.step).collect()
}

/// The model's steps that add no parts, in build order.
///
/// A file read from LDraw has them wherever two `0 STEP` lines have nothing
/// between them — the shipped sample opens with seven in a row and ends on
/// one — and a step whose parts were all moved on is one too. On paper such
/// a step would be a number over a picture that has not changed, so a
/// document made from the steps leaves them out, and Update document takes
/// them off. They stay in the model: build order is the model's, and a
/// manual is only made from it.
pub fn empty_steps(model: &Model) -> Vec<StepId> {
    let adding = steps_adding(model);
    model.steps().iter().map(|s| s.id).filter(|s| !adding.contains(s)).collect()
}

/// The number each step is printed with: its place among the steps that
/// add parts, from 1.
///
/// The same as its place in the build whenever no step is empty. When some
/// are, the printed numbers still run 1, 2, 3 — a reader who finds step 8 on
/// the first page goes looking for the seven before it. Everything that
/// takes the builder to a step in Steps keeps the build's own number, since
/// that is the one Steps shows. An empty step that is on a page anyway
/// (which blocks export) shares the number of the step after it.
pub fn printed_numbers(model: &Model) -> HashMap<StepId, usize> {
    let adding = steps_adding(model);
    let mut n = 0;
    model
        .steps()
        .iter()
        .map(|s| {
            let number = n + 1;
            if adding.contains(&s.id) {
                n += 1;
            }
            (s.id, number)
        })
        .collect()
}

/// A new document laid out from the model's steps under a template: a cover,
/// a parts list, then the steps, a new page at each section. Steps that add
/// no parts are left out ([`empty_steps`] says which, for the caller to
/// mention).
pub fn create_from_steps(model: &Model, template: Template) -> InstructionDocument {
    create_from_steps_on(model, template, PagePreset::default())
}

/// The same, on chosen paper.
pub fn create_from_steps_on(model: &Model, template: Template, preset: PagePreset) -> InstructionDocument {
    let mut doc = InstructionDocument::blank(model);
    doc.title = "Full build".into();
    doc.preset = preset;
    doc.template = template;
    doc.pages.clear();
    let cover = doc.cover_page();
    let parts = doc.parts_pages(model);
    doc.pages.push(cover);
    doc.pages.extend(parts);
    let steps = doc.lay_out_steps(model, None, &HashMap::new());
    doc.pages.extend(steps);
    doc.mark_turns(model, None);
    doc
}

/// One line of a parts list: a part in a colour, and how many.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PartsLine {
    pub part: PartId,
    pub color: u16,
    pub count: usize,
    /// A hose, cable or band, its length in studs: the line counts whole
    /// ones, drawn by their first segment, as the parts list counts them.
    pub hose: Option<u32>,
    /// A hose bought by its length — a hose, a cable, a flexible axle — so
    /// the length is printed by it; a band, a chain or a tread is bought by
    /// its size or its links, and is not.
    pub by_length: bool,
}

impl PartsLine {
    /// The length printed by this line's tile, as official manuals and
    /// Studio print one: a hose's own, or the part's when its family is
    /// labelled ([`litor_parts::length`]). `None` for everything else.
    pub fn length(&self, catalog: &litor_parts::Catalog) -> Option<litor_parts::length::Length> {
        match self.hose {
            Some(studs) if self.by_length => u16::try_from(studs).ok().filter(|n| *n > 0).map(litor_parts::length::Length::studs),
            Some(_) => None,
            None => catalog.part_length(self.part),
        }
    }
}

/// What a step adds, or with `None` the whole build: one line per part and
/// colour, most first.
pub fn parts_list(model: &Model, step: Option<StepId>) -> Vec<PartsLine> {
    lines_of(model, model.iter().filter(|i| step.is_none_or(|s| i.step == s)))
}

/// These parts of `model` as a parts list: one line per part and colour,
/// most first. A hose's segments are one line for the hose, counted once
/// ([`litor_model::flexible`]).
pub fn lines_of<'a>(model: &Model, parts: impl Iterator<Item = &'a PartInstance>) -> Vec<PartsLine> {
    let flex = model.flex_index();
    let mut hoses = std::collections::HashSet::new();
    let keys = parts.filter_map(|i| match flex.member_of(i.id) {
        None => Some((i.part.0, i.color, None, false)),
        Some(f) if hoses.insert(f) => {
            let hose = model.flexible(f)?;
            let members = model.flexible_members(f);
            let first = members.first().and_then(|m| model.get(*m)).unwrap_or(i);
            let by_length = matches!(hose.kind, FlexKind::Hose | FlexKind::Cable | FlexKind::Axle);
            Some((first.part.0, first.color, Some(hose.studs()), by_length))
        }
        Some(_) => None,
    });
    let mut lines: Vec<PartsLine> = crate::bom::count(keys)
        .into_iter()
        .map(|((part, color, hose, by_length), count)| PartsLine { part: PartId(part), color, count: count as usize, hose, by_length })
        .collect();
    lines.sort_by(|a, b| b.count.cmp(&a.count).then(a.part.0.cmp(&b.part.0)).then(a.color.cmp(&b.color)));
    lines
}

/// The lines a parts list block shows: from its first, as many as its
/// rectangle has room for.
pub fn parts_list_shown(model: &Model, step: Option<StepId>, from: u32, rect: RectMm) -> Vec<PartsLine> {
    parts_list(model, step).into_iter().skip(from as usize).take(layout::parts_capacity(rect)).collect()
}

/// A step's parts split in two for "Split": the lower half (built first)
/// stays, the upper half goes to a new step after it. `height` is a part's
/// top, larger meaning higher.
pub fn split_halves<T: Copy>(parts: &[(T, f32)]) -> (Vec<T>, Vec<T>) {
    let mut sorted: Vec<(T, f32)> = parts.to_vec();
    sorted.sort_by(|a, b| a.1.total_cmp(&b.1));
    let keep = sorted.len().div_ceil(2);
    let (low, high) = sorted.split_at(keep);
    (low.iter().map(|p| p.0).collect(), high.iter().map(|p| p.0).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use litor_model::{Orientation, PartInstance, Pos};

    /// `steps` steps, `per` parts in each.
    fn model(steps: usize, per: usize) -> Model {
        let mut m = Model::new();
        for s in 0..steps {
            let step = if s == 0 { StepId::FIRST } else { m.add_step(format!("Step {}", s + 1)) };
            for p in 0..per {
                let id = m.allocate_id();
                m.insert(PartInstance::on_grid(
                    id,
                    PartId(p as u16 % 3),
                    4,
                    Pos::from_cells((s * 8) as i32, (p * 3) as i32, 0),
                    Orientation::IDENTITY,
                    step,
                ));
            }
        }
        m
    }

    #[test]
    fn templates_put_that_many_steps_on_a_page() {
        let m = model(7, 2);
        for template in Template::ALL {
            let doc = create_from_steps(&m, template);
            assert_eq!(doc.pages[0].layout, PageLayout::Cover);
            assert_eq!(doc.pages[1].layout, PageLayout::PartsList);
            let step_pages: Vec<_> = doc.pages.iter().filter(|p| p.layout.is_steps()).collect();
            assert_eq!(step_pages.len(), 7usize.div_ceil(template.per_page()), "{template:?}");
            assert!(step_pages.iter().all(|p| p.blocks.len() <= template.per_page()));
            // Every step is on exactly one page, in build order.
            let shown: Vec<StepId> = step_pages.iter().flat_map(|p| p.steps().collect::<Vec<_>>()).collect();
            let order: Vec<StepId> = m.steps().iter().map(|s| s.id).collect();
            assert_eq!(shown, order);
        }
    }

    #[test]
    fn blocks_sit_inside_the_paper() {
        let m = model(5, 1);
        for preset in PagePreset::choices() {
            let doc = create_from_steps_on(&m, Template::ThreePerPage, preset);
            let (w, h) = preset.dimensions_mm();
            for block in doc.pages.iter().flat_map(|p| &p.blocks) {
                let r = block.rect;
                assert!(r.x >= 0.0 && r.y >= 0.0 && r.x + r.w <= w + 1e-3 && r.y + r.h <= h + 1e-3, "{r:?} on {preset:?}");
                assert!(r.w > 10.0 && r.h > 10.0);
            }
        }
    }

    #[test]
    fn ids_are_unique_across_pages_blocks_and_sections() {
        let doc = create_from_steps(&model(6, 1), Template::TwoPerPage);
        let mut seen = HashSet::new();
        for page in &doc.pages {
            assert!(seen.insert(page.id.0));
            for block in &page.blocks {
                assert!(seen.insert(block.id.0));
            }
        }
        for section in &doc.sections {
            assert!(seen.insert(section.id.0));
        }
    }

    #[test]
    fn sections_follow_the_submodels() {
        let mut m = model(4, 2);
        let legs = m.add_submodel("Legs", None);
        let body = m.add_submodel("Body", None);
        let steps: Vec<StepId> = m.steps().iter().map(|s| s.id).collect();
        let by_step = |m: &Model, s: StepId| m.parts_in_step(s).map(|i| i.id).collect::<Vec<_>>();
        for (s, to) in [(0, legs), (1, legs), (2, body), (3, body)] {
            let ids = by_step(&m, steps[s]);
            m.set_part_submodel(&ids, to);
        }
        let doc = create_from_steps(&m, Template::TwoPerPage);
        let outline = doc.outline(&m);
        assert_eq!(outline.len(), 2);
        assert_eq!(outline[0].0.name, "Legs");
        assert_eq!(outline[0].1, steps[..2].to_vec());
        assert_eq!(outline[1].0.name, "Body");
        assert_eq!(doc.section_of(&m, steps[3]).unwrap().name, "Body");
    }

    #[test]
    fn a_model_in_one_assembly_is_one_section() {
        let m = model(3, 1);
        let doc = create_from_steps(&m, Template::OnePerPage);
        assert_eq!(doc.sections.len(), 1);
        assert_eq!(doc.outline(&m)[0].1.len(), 3);
    }

    #[test]
    fn a_section_can_start_anywhere_once() {
        let m = model(4, 1);
        let mut doc = create_from_steps(&m, Template::OnePerPage);
        let third = m.steps()[2].id;
        assert!(doc.start_section(&m, third, "Wings").is_some());
        assert!(doc.start_section(&m, third, "Again").is_none(), "one section per step");
        let outline = doc.outline(&m);
        assert_eq!(outline.len(), 2);
        assert_eq!(outline[1].1, vec![third, m.steps()[3].id]);
    }

    #[test]
    fn a_new_document_is_current_and_a_model_change_is_noticed_not_applied() {
        let mut m = model(3, 2);
        let doc = create_from_steps(&m, Template::TwoPerPage);
        assert!(doc.is_current(&m));
        assert!(doc.review(&m).is_empty());

        let before = doc.clone();
        let moved = m.parts_in_step(m.steps()[0].id).next().unwrap().id;
        let third = m.steps()[2].id;
        m.set_part_step(moved, third);
        assert!(!doc.is_current(&m));
        assert_eq!(doc, before, "the model changing never touches the document");
        let review = doc.review(&m);
        assert!(review.contains(&Change::Lost { number: 1, parts: 1 }), "{review:?}");
        assert!(review.contains(&Change::Gained { number: 3, parts: 1 }), "{review:?}");
    }

    #[test]
    fn renames_reorders_and_removals_are_reviewed() {
        let mut m = model(4, 1);
        let doc = create_from_steps(&m, Template::OnePerPage);
        let ids: Vec<StepId> = m.steps().iter().map(|s| s.id).collect();
        m.rename_step(ids[1], "Feet");
        m.move_step(ids[3], 0);
        m.remove_step(ids[2]);
        let review = doc.review(&m);
        assert!(review.iter().any(|c| matches!(c, Change::Renamed { .. })), "{review:?}");
        assert!(review.contains(&Change::Reordered), "{review:?}");
        assert!(review.iter().any(|c| matches!(c, Change::Removed { .. })), "{review:?}");
        assert_eq!(Change::Renamed { numbers: vec![15, 16] }.describe(), "Steps 15 and 16 renamed");
    }

    #[test]
    fn relinking_drops_gone_steps_and_places_new_ones() {
        let mut m = model(4, 1);
        let mut doc = create_from_steps(&m, Template::OnePerPage);
        let ids: Vec<StepId> = m.steps().iter().map(|s| s.id).collect();
        m.remove_step(ids[1]);
        let new = m.add_step("Step 5");
        m.move_step(new, 1);
        let id = m.allocate_id();
        m.insert(PartInstance::on_grid(id, PartId(0), 4, Pos::from_cells(60, 0, 0), Orientation::IDENTITY, new));
        let blank = m.add_step("Nothing yet");
        doc.relink(&m, 17);
        assert!(doc.page_of_step(blank).is_none(), "a step that adds nothing gets no page");
        assert!(doc.is_current(&m));
        assert_eq!(doc.source.revision, 17);
        assert!(doc.page_of_step(ids[1]).is_none(), "a gone step's block goes");
        let after_first = doc.page_of_step(ids[0]).unwrap();
        assert_eq!(doc.page_of_step(new), Some(after_first + 1), "a new step lands after the step before it");
        assert!(doc.pages.iter().all(|p| !p.layout.is_steps() || !p.blocks.is_empty()));
    }

    /// A main model that opens and ends on bare `0 STEP` lines, has two in
    /// a row in the middle, and places a wing built in two steps of its own.
    const STEPS_AND_A_WING: &str = "\
0 FILE main.ldr
0 STEP
1 4 0 0 0 1 0 0 0 1 0 0 0 1 3001.dat
0 STEP
0 STEP
1 16 0 -24 0 1 0 0 0 1 0 0 0 1 wing.ldr
0 STEP
0 NOFILE
0 FILE wing.ldr
1 1 0 0 0 1 0 0 0 1 0 0 0 1 3001.dat
0 STEP
1 1 0 -24 0 1 0 0 0 1 0 0 0 1 3001.dat
0 NOFILE
";

    #[test]
    fn empty_steps_are_left_out_and_a_placed_submodel_is_a_step_of_its_own() {
        let catalog = litor_parts::Catalog::new();
        let mut w = crate::Workspace::new();
        crate::import::into_workspace(&mut w, &catalog, &litor_io::ldr::from_ldr(STEPS_AND_A_WING));
        let m = w.model();
        let steps: Vec<StepId> = m.steps().iter().map(|s| s.id).collect();
        // Every STEP line of the model is a step, and the wing's first step
        // comes in just before the one that places it.
        assert_eq!(steps.len(), 6);
        assert_eq!(empty_steps(&m), vec![steps[0], steps[2], steps[5]]);

        let doc = create_from_steps(m, Template::OnePerPage);
        let shown: Vec<StepId> = doc.pages.iter().flat_map(|p| p.steps().collect::<Vec<_>>()).collect();
        assert_eq!(shown, vec![steps[1], steps[3], steps[4]], "only the steps that add parts get pages");
        assert!(!doc.blocks_export(m), "{:?}", doc.checks(m, true));
        // The step that places the wing adds the wing's last step.
        let count = |s: StepId| parts_list(m, Some(s)).iter().map(|l| l.count).sum::<usize>();
        assert_eq!((count(steps[3]), count(steps[4])), (1, 1));
        // Printed 1 to 3, not 2, 4 and 5.
        let numbers = printed_numbers(m);
        assert_eq!((numbers[&steps[1]], numbers[&steps[3]], numbers[&steps[4]]), (1, 2, 3));
        // The wing starts a section of its own; nothing starts at an empty step.
        let names: Vec<&str> = doc.sections.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, vec!["Main build", "wing"]);
        assert!(doc.sections.iter().all(|s| !empty_steps(m).contains(&s.first)));
    }

    #[test]
    fn update_takes_a_step_that_was_emptied_off_its_page() {
        let mut m = model(3, 2);
        let mut doc = create_from_steps(&m, Template::OnePerPage);
        let steps: Vec<StepId> = m.steps().iter().map(|s| s.id).collect();
        let ids: Vec<_> = m.parts_in_step(steps[1]).map(|i| i.id).collect();
        for id in ids {
            m.get_mut(id).unwrap().step = steps[2];
        }
        assert!(doc.blocks_export(&m), "an empty step on a page blocks export");
        doc.relink(&m, 3);
        assert!(doc.page_of_step(steps[1]).is_none());
        assert!(!doc.blocks_export(&m));
        assert!(doc.pages.iter().all(|p| !p.layout.is_steps() || !p.blocks.is_empty()));
    }

    #[test]
    fn relabel_swaps_only_the_words_the_document_wrote_itself() {
        let m = model(4, 1);
        let mut doc = create_from_steps(&m, Template::OnePerPage);
        // The builder typed a note that happens to start the same way.
        doc.pages[0].blocks.push(PageBlock {
            id: BlockId(9_999),
            kind: BlockKind::Text { text: "Parts of the wing".into() },
            rect: RectMm::new(10.0, 10.0, 40.0, 10.0),
            style: BlockStyle::default(),
        });
        let n = doc.relabel(&[("Full build", "전체 빌드"), ("Parts", "부품"), ("Build", "조립")]);
        assert!(n >= 2, "the cover title and the parts heading change");
        let texts: Vec<&str> = doc
            .pages
            .iter()
            .flat_map(|p| &p.blocks)
            .filter_map(|b| match &b.kind {
                BlockKind::Text { text } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert!(texts.contains(&"전체 빌드") && texts.contains(&"부품"));
        assert!(texts.contains(&"Parts of the wing"), "typed text is left alone");
        assert!(!texts.contains(&"Parts"));
        // And back: the swap is its own inverse.
        doc.relabel(&[("전체 빌드", "Full build"), ("부품", "Parts"), ("조립", "Build")]);
        assert!(doc.pages[1].blocks.iter().any(|b| matches!(&b.kind, BlockKind::Text { text } if text == "Parts")));
    }

    #[test]
    fn relayout_keeps_the_front_and_the_styles() {
        let m = model(6, 1);
        let mut doc = create_from_steps(&m, Template::OnePerPage);
        let third = m.steps()[2].id;
        let block = doc.pages.iter().flat_map(|p| &p.blocks).find(|b| b.kind.step() == Some(third)).unwrap().id;
        doc.block_mut(block).unwrap().style.show_parts = false;
        doc.relayout(&m, Template::ThreePerPage);
        assert_eq!(doc.pages[0].layout, PageLayout::Cover);
        assert_eq!(doc.pages.iter().filter(|p| p.layout.is_steps()).count(), 2);
        let restyled = doc.pages.iter().flat_map(|p| &p.blocks).find(|b| b.kind.step() == Some(third)).unwrap();
        assert!(!restyled.style.show_parts);
    }

    #[test]
    fn other_paper_keeps_blocks_on_the_sheet() {
        let m = model(4, 1);
        let mut doc = create_from_steps(&m, Template::TwoPerPage);
        let letter = PagePreset { size: PageSize::Letter, orientation: PageOrientation::Portrait, margin_mm: 10.0 };
        doc.set_preset(&m, letter);
        let (w, h) = letter.dimensions_mm();
        for block in doc.pages.iter().flat_map(|p| &p.blocks) {
            let r = block.rect;
            assert!(r.x >= 0.0 && r.x + r.w <= w + 1e-3 && r.y + r.h <= h + 1e-3, "{r:?}");
        }
        // Portrait stacks the two steps.
        let page = doc.pages.iter().find(|p| p.blocks.len() == 2 && p.layout.is_steps()).unwrap();
        assert!(page.blocks[1].rect.y > page.blocks[0].rect.y);
    }

    #[test]
    fn the_parts_list_counts_by_part_and_colour() {
        let m = model(2, 4);
        let all = parts_list(&m, None);
        assert_eq!(all.iter().map(|l| l.count).sum::<usize>(), 8);
        let first = parts_list(&m, Some(m.steps()[0].id));
        assert_eq!(first.iter().map(|l| l.count).sum::<usize>(), 4);
        assert!(first.windows(2).all(|w| w[0].count >= w[1].count));
    }

    #[test]
    fn split_keeps_the_lower_half() {
        let (low, high) = split_halves(&[(1, 30.0), (2, 0.0), (3, 10.0), (4, 20.0), (5, 5.0)]);
        assert_eq!(low, vec![2, 5, 3]);
        assert_eq!(high, vec![4, 1]);
    }

    #[test]
    fn a_document_survives_json() {
        let m = model(3, 2);
        let mut doc = create_from_steps(&m, Template::ThreePerPage);
        doc.pages[2].blocks[0].style.camera = Some([1.0, 2.0, 3.0, 0.5, 0.4, 300.0]);
        let json = serde_json::to_string(&doc).unwrap();
        let back: InstructionDocument = serde_json::from_str(&json).unwrap();
        assert_eq!(back, doc);
    }
}
