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
pub mod page_edit;
pub mod review;
pub mod subbuild;
pub mod turns;

pub use checks::{Finding, Severity, Target};
pub use grid::PageGrid;
pub use images::{ImageData, ImageId, ManualImage};
pub use lift::{Joins, PartLift, StepLift};
pub use objects::{Grip, Guide, Snapped};
pub use page_edit::Order;
pub use layout::{Piece, Pieces};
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
///
/// A4 and Letter are what every older document is on; the rest were added
/// later, so a build that predates them cannot open a document that uses
/// one. `Custom` is whatever width and height the preset says
/// ([`PagePreset::custom`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum PageSize {
    #[default]
    A4,
    Letter,
    A3,
    A5,
    /// ISO B5, 176 × 250 mm.
    B5,
    /// US Legal, 8.5 × 14 in.
    Legal,
    /// US Tabloid (Ledger), 11 × 17 in.
    Tabloid,
    /// 210 × 210 mm, the same either way up.
    Square,
    Custom,
}

impl PageSize {
    /// Every size, in the order the page-size list shows them.
    pub const ALL: [Self; 9] =
        [Self::A4, Self::A3, Self::A5, Self::B5, Self::Letter, Self::Legal, Self::Tabloid, Self::Square, Self::Custom];

    /// The sizes with a width and height of their own: everything but
    /// `Custom`.
    pub const STANDARD: [Self; 8] =
        [Self::A4, Self::A3, Self::A5, Self::B5, Self::Letter, Self::Legal, Self::Tabloid, Self::Square];

    /// Width and height in millimetres, portrait. `Custom` has none of its
    /// own — the preset holds it — so it answers as A4.
    pub fn portrait_mm(self) -> (f32, f32) {
        match self {
            Self::A4 | Self::Custom => (210.0, 297.0),
            Self::A3 => (297.0, 420.0),
            Self::A5 => (148.0, 210.0),
            Self::B5 => (176.0, 250.0),
            Self::Letter => (215.9, 279.4),
            Self::Legal => (215.9, 355.6),
            Self::Tabloid => (279.4, 431.8),
            Self::Square => (210.0, 210.0),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::A4 => "A4",
            Self::A3 => "A3",
            Self::A5 => "A5",
            Self::B5 => "B5",
            Self::Letter => "Letter",
            Self::Legal => "Legal",
            Self::Tabloid => "Tabloid",
            Self::Square => "Square",
            Self::Custom => "Custom",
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

/// The unit a custom sheet's size is typed in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SizeUnit {
    #[default]
    Mm,
    Inch,
}

impl SizeUnit {
    pub const ALL: [Self; 2] = [Self::Mm, Self::Inch];

    pub fn label(self) -> &'static str {
        match self {
            Self::Mm => "mm",
            Self::Inch => "in",
        }
    }

    /// Millimetres in one of them.
    pub fn mm(self) -> f32 {
        match self {
            Self::Mm => 1.0,
            Self::Inch => 25.4,
        }
    }
}

/// The smallest and largest side of a custom sheet, in millimetres: a
/// postcard to a poster.
pub const CUSTOM_MIN_MM: f32 = 50.0;
pub const CUSTOM_MAX_MM: f32 = 1000.0;

/// A custom sheet: two sides in millimetres, and the unit the builder types
/// them in. Which is the width is the orientation's to say.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CustomSheet {
    pub width_mm: f32,
    pub height_mm: f32,
    pub unit: SizeUnit,
}

impl Default for CustomSheet {
    fn default() -> Self {
        Self { width_mm: 210.0, height_mm: 297.0, unit: SizeUnit::Mm }
    }
}

impl CustomSheet {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// Both sides held to what a sheet can be.
    pub fn clamped(self) -> Self {
        let side = |v: f32| if v.is_finite() { v.clamp(CUSTOM_MIN_MM, CUSTOM_MAX_MM) } else { 210.0 };
        Self { width_mm: side(self.width_mm), height_mm: side(self.height_mm), unit: self.unit }
    }

    /// The short side, then the long.
    pub fn portrait_mm(self) -> (f32, f32) {
        let c = self.clamped();
        (c.width_mm.min(c.height_mm), c.width_mm.max(c.height_mm))
    }
}

/// The space kept clear at each edge of the sheet, in millimetres.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Margins {
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub left: f32,
}

impl Margins {
    pub fn all(mm: f32) -> Self {
        Self { top: mm, right: mm, bottom: mm, left: mm }
    }

    /// The widest of the four.
    pub fn widest(&self) -> f32 {
        self.top.max(self.right).max(self.bottom).max(self.left)
    }

    pub fn is_even(&self) -> bool {
        [self.right, self.bottom, self.left].iter().all(|m| (m - self.top).abs() < 1e-3)
    }
}

/// The paper a document is laid out on.
///
/// `margin_mm` is the margin on all four sides, as every older document
/// has it. `margins`, when present, gives each side its own and wins; it is
/// written only then, and `margin_mm` then holds the widest side so that a
/// build which predates per-side margins keeps everything inside them.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PagePreset {
    pub size: PageSize,
    pub orientation: PageOrientation,
    /// The same on all four sides.
    pub margin_mm: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub margins: Option<Margins>,
    /// The sides of a [`PageSize::Custom`] sheet.
    #[serde(skip_serializing_if = "CustomSheet::is_default")]
    pub custom: CustomSheet,
}

impl Default for PagePreset {
    fn default() -> Self {
        Self {
            size: PageSize::A4,
            orientation: PageOrientation::Landscape,
            margin_mm: 12.0,
            margins: None,
            custom: CustomSheet::default(),
        }
    }
}

impl PagePreset {
    /// A4 and Letter, each both ways up: the sheets older documents are
    /// on, and what the layout checks are swept over.
    pub fn choices() -> Vec<Self> {
        let mut out = Vec::new();
        for size in [PageSize::A4, PageSize::Letter] {
            for orientation in PageOrientation::ALL {
                out.push(Self { size, orientation, ..Self::default() });
            }
        }
        out
    }

    /// Every standard size in both orientations — a square once — as the
    /// page-size menu offers them.
    pub fn menu() -> Vec<Self> {
        let mut out = Vec::new();
        for size in PageSize::STANDARD {
            for orientation in PageOrientation::ALL {
                if size == PageSize::Square && orientation == PageOrientation::Portrait {
                    continue;
                }
                out.push(Self { size, orientation, ..Self::default() });
            }
        }
        out
    }

    /// The margin on each side, each held to a third of the shorter side.
    pub fn margins(&self) -> Margins {
        let m = self.margins.unwrap_or_else(|| Margins::all(self.margin_mm));
        let (w, h) = self.dimensions_mm();
        let most = w.min(h) / 3.0;
        let side = |v: f32| if v.is_finite() { v.clamp(0.0, most) } else { 0.0 };
        Margins { top: side(m.top), right: side(m.right), bottom: side(m.bottom), left: side(m.left) }
    }

    /// Set the margins: one on all four sides, or each its own.
    pub fn set_margins(&mut self, m: Margins) {
        self.margin_mm = m.widest();
        self.margins = if m.is_even() { None } else { Some(m) };
    }

    /// Width and height of the sheet in millimetres.
    pub fn dimensions_mm(&self) -> (f32, f32) {
        let (w, h) = match self.size {
            PageSize::Custom => self.custom.portrait_mm(),
            other => other.portrait_mm(),
        };
        match self.orientation {
            PageOrientation::Portrait => (w, h),
            PageOrientation::Landscape => (h, w),
        }
    }

    /// "A4 landscape", "Custom 200 × 150 mm landscape".
    pub fn label(&self) -> String {
        match self.size {
            PageSize::Custom => {
                let (w, h) = self.dimensions_mm();
                let unit = self.custom.unit;
                format!("Custom {} × {} {} {}", shown_side(w, unit), shown_side(h, unit), unit.label(), self.orientation.label())
            }
            PageSize::Square => "Square".into(),
            _ => format!("{} {}", self.size.label(), self.orientation.label()),
        }
    }

    /// Whether two presets are the same sheet, margins aside.
    pub fn same_sheet(&self, other: &Self) -> bool {
        self.orientation == other.orientation
            && self.size == other.size
            && (self.size != PageSize::Custom || self.custom.portrait_mm() == other.custom.portrait_mm())
    }

    /// The area inside the margins, less a band at the foot for the page
    /// number.
    pub fn content(&self) -> RectMm {
        let (w, h) = self.dimensions_mm();
        let m = self.margins();
        RectMm { x: m.left, y: m.top, w: w - m.left - m.right, h: h - m.top - m.bottom - FOOTER_MM }
    }
}

/// A side of the sheet as the builder reads it: millimetres to a tenth,
/// inches to a hundredth, without trailing noise.
pub fn shown_side(mm: f32, unit: SizeUnit) -> String {
    let v = mm / unit.mm();
    match unit {
        SizeUnit::Mm => format!("{}", (v * 10.0).round() / 10.0),
        SizeUnit::Inch => format!("{}", (v * 100.0).round() / 100.0),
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
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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
    /// Where the builder has moved or resized the pieces of a step block
    /// — its number, parts box and picture — when not where the layout puts
    /// them ([`layout::Pieces`]). Written only when something is moved.
    #[serde(default, skip_serializing_if = "Pieces::is_auto")]
    pub pieces: Pieces,
    /// A step block leaves its picture off the page, when the builder says
    /// so. The layout stays as it was: only the picture is not drawn, here
    /// or in any export. Written only when set.
    #[serde(default, skip_serializing_if = "is_false")]
    pub hide_picture: bool,
    /// Parts the step's parts box leaves out, by a part of the step that
    /// stands for its line there: the line the part is in is not drawn nor
    /// counted ([`subbuild::Boxes::block_tiles`]). Written only when something
    /// is hidden. An id names the same part for as long as the model keeps
    /// it, which the catalog's own ids do not across a library update.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hidden_parts: Vec<litor_model::PartInstanceId>,
}

fn is_true(b: &bool) -> bool {
    *b
}

impl BlockStyle {
    /// Whether anything of a step block's page is left off by hand: its
    /// number, its parts box, a line of it, or its picture.
    pub fn hides_anything(&self) -> bool {
        !self.show_number || !self.show_parts || self.hide_picture || !self.hidden_parts.is_empty()
    }

    /// Put back everything left off: number, parts box, parts and picture.
    pub fn show_all(&mut self) {
        self.show_number = true;
        self.show_parts = true;
        self.hide_picture = false;
        self.hidden_parts.clear();
    }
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
            pieces: Pieces::default(),
            hide_picture: false,
            hidden_parts: Vec::new(),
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
    /// The colour of the paper, red green blue, when it is not white.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<[u8; 3]>,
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
    /// Blocks snap to a grid this many millimetres apart, counted from the
    /// margins, as well as to the margins and to each other. `None`: no
    /// grid, as every older document has it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snap_grid_mm: Option<f32>,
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
            snap_grid_mm: None,
        };
        doc.sections = doc.derive_sections(model);
        let id = doc.page_id();
        doc.pages.push(InstructionPage { id, layout: PageLayout::Blank, blocks: Vec::new(), background: None });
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
                        (BlockKind::Step { step: *step }, styles.and_then(|s| s.get(step).cloned()).unwrap_or_default())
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
        InstructionPage { id, layout: PageLayout::Steps { per_page, template: own }, blocks, background: None }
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
            Cell::Step(step) => styles.and_then(|s| s.get(step).cloned()).unwrap_or_default(),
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
        let (title, picture) = self.cover_rects();
        let id = self.page_id();
        let blocks = vec![
            PageBlock {
                id: self.block_id(),
                kind: BlockKind::Text { text: self.title.clone() },
                rect: title,
                style: BlockStyle { text_pt: 28.0, ..BlockStyle::default() },
            },
            PageBlock {
                id: self.block_id(),
                kind: BlockKind::Image { step: None },
                rect: picture,
                style: BlockStyle::default(),
            },
        ];
        InstructionPage { id, layout: PageLayout::Cover, blocks, background: None }
    }

    /// Where the cover's title and picture go on this paper.
    fn cover_rects(&self) -> (RectMm, RectMm) {
        let c = self.preset.content();
        let title = 22.0;
        (RectMm::new(c.x, c.y, c.w, title), RectMm::new(c.x, c.y + title + GAP_MM, c.w, c.h - title - GAP_MM))
    }

    /// Where a parts page's heading and list go on this paper.
    fn parts_rects(&self) -> (RectMm, RectMm) {
        let c = self.preset.content();
        let heading = 12.0;
        (
            RectMm::new(c.x, c.y, c.w, heading),
            RectMm::new(c.x, c.y + heading + GAP_MM / 2.0, c.w, c.h - heading - GAP_MM / 2.0),
        )
    }

    /// Every part the build uses, under a heading: as many pages as its
    /// lines need, each going on from where the one before stopped.
    fn parts_pages(&mut self, model: &Model) -> Vec<InstructionPage> {
        let (heading_rect, list) = self.parts_rects();
        let per = layout::parts_capacity(list).max(1);
        let lines = parts_list(model, None).len();
        (0..lines.div_ceil(per).max(1))
            .map(|n| {
                let id = self.page_id();
                let blocks = vec![
                    PageBlock {
                        id: self.block_id(),
                        kind: BlockKind::Text { text: "Parts".into() },
                        rect: heading_rect,
                        style: BlockStyle { text_pt: 18.0, ..BlockStyle::default() },
                    },
                    PageBlock {
                        id: self.block_id(),
                        kind: BlockKind::PartsList { step: None, from: (n * per) as u32 },
                        rect: list,
                        style: BlockStyle::default(),
                    },
                ];
                InstructionPage { id, layout: PageLayout::PartsList, blocks, background: None }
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
                BlockKind::Step { step } => Some((step, b.style.clone())),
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
        // A page's colour stays with the step it starts at.
        let tints: HashMap<StepId, [u8; 3]> =
            self.pages.iter().filter_map(|p| Some((p.steps().next()?, p.background?))).collect();
        let at = self.pages.iter().position(|p| p.layout.is_steps()).unwrap_or(self.pages.len());
        self.pages.retain(|p| !p.layout.is_steps());
        let mut laid = self.lay_out_steps(model, Some(&styles), &own);
        for page in &mut laid {
            let first = page.steps().next();
            page.background = first.and_then(|s| tints.get(&s).copied());
        }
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
#[derive(Clone)]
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
        let letter = PagePreset { size: PageSize::Letter, orientation: PageOrientation::Portrait, margin_mm: 10.0, ..PagePreset::default() };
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

    fn mm(preset: PagePreset) -> (f32, f32) {
        let (w, h) = preset.dimensions_mm();
        ((w * 10.0).round() / 10.0, (h * 10.0).round() / 10.0)
    }

    #[test]
    fn every_standard_sheet_has_its_size_and_turns_with_its_orientation() {
        let sheet = |size, orientation| mm(PagePreset { size, orientation, ..PagePreset::default() });
        use PageOrientation::{Landscape, Portrait};
        assert_eq!(sheet(PageSize::A4, Portrait), (210.0, 297.0));
        assert_eq!(sheet(PageSize::A3, Landscape), (420.0, 297.0));
        assert_eq!(sheet(PageSize::A5, Portrait), (148.0, 210.0));
        assert_eq!(sheet(PageSize::B5, Portrait), (176.0, 250.0));
        assert_eq!(sheet(PageSize::Letter, Portrait), (215.9, 279.4));
        assert_eq!(sheet(PageSize::Legal, Landscape), (355.6, 215.9));
        assert_eq!(sheet(PageSize::Tabloid, Portrait), (279.4, 431.8));
        assert_eq!(sheet(PageSize::Square, Portrait), sheet(PageSize::Square, Landscape));
        assert_eq!(sheet(PageSize::Square, Portrait), (210.0, 210.0));
        // The menu offers each once and a square once; the checks' sweep is the old four.
        assert_eq!(PagePreset::menu().len(), 7 * 2 + 1);
        assert_eq!(PagePreset::choices().len(), 4);
        assert!(PagePreset::menu().iter().all(|p| p.size != PageSize::Custom));
    }

    #[test]
    fn a_custom_sheet_is_what_was_typed_held_to_what_a_sheet_can_be() {
        let mut preset = PagePreset { size: PageSize::Custom, orientation: PageOrientation::Landscape, ..PagePreset::default() };
        preset.custom = CustomSheet { width_mm: 200.0, height_mm: 150.0, unit: SizeUnit::Mm };
        assert_eq!(preset.dimensions_mm(), (200.0, 150.0));
        preset.orientation = PageOrientation::Portrait;
        assert_eq!(preset.dimensions_mm(), (150.0, 200.0), "portrait is the short side across, whichever was typed first");
        preset.custom = CustomSheet { width_mm: 5.0, height_mm: 99_999.0, unit: SizeUnit::Inch };
        assert_eq!(preset.dimensions_mm(), (CUSTOM_MIN_MM, CUSTOM_MAX_MM));
        preset.custom = CustomSheet { width_mm: f32::NAN, height_mm: 120.0, unit: SizeUnit::Mm };
        let (w, h) = preset.dimensions_mm();
        assert!(w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0);
        // Inches are typed in and shown as inches.
        preset.custom = CustomSheet { width_mm: 8.5 * 25.4, height_mm: 11.0 * 25.4, unit: SizeUnit::Inch };
        preset.orientation = PageOrientation::Portrait;
        assert!(preset.label().starts_with("Custom 8.5 × 11 in"), "{}", preset.label());
        assert!(preset.same_sheet(&preset));
        let mut other = preset;
        other.custom.height_mm = 300.0;
        assert!(!preset.same_sheet(&other));
    }

    #[test]
    fn margins_are_per_side_and_the_content_follows_them() {
        let mut preset = PagePreset::default();
        let even = preset.content();
        assert_eq!((even.x, even.y), (12.0, 12.0));
        preset.set_margins(Margins { top: 10.0, right: 20.0, bottom: 30.0, left: 5.0 });
        let (w, h) = preset.dimensions_mm();
        let c = preset.content();
        assert_eq!((c.x, c.y), (5.0, 10.0));
        assert!((c.w - (w - 25.0)).abs() < 1e-3);
        assert!((c.h - (h - 40.0 - FOOTER_MM)).abs() < 1e-3);
        let safe = objects::safe_area(&preset);
        assert_eq!((safe.x, safe.y, safe.w, safe.h), (5.0, 10.0, w - 25.0, h - 40.0));
        assert_eq!(preset.margin_mm, 30.0, "the common margin holds the widest, so an older build keeps inside every side");
        // Even sides are the common margin again, and write no per-side field.
        preset.set_margins(Margins::all(8.0));
        assert_eq!(preset.margins, None);
        assert!(!serde_json::to_string(&preset).unwrap().contains("margins"));
        // Nonsense is held in.
        preset.set_margins(Margins { top: -4.0, right: 9_999.0, bottom: f32::NAN, left: 0.0 });
        let m = preset.margins();
        assert!(m.top == 0.0 && m.bottom == 0.0 && m.right <= w.min(h) / 3.0 + 1e-3, "{m:?}");
    }

    #[test]
    fn older_documents_open_on_the_paper_they_were_made_on() {
        // A preset as every file before this had it: size, orientation, one margin.
        let old: PagePreset = serde_json::from_str(r#"{"size":"Letter","orientation":"Portrait","margin_mm":10.0}"#).unwrap();
        assert_eq!(old, PagePreset { size: PageSize::Letter, orientation: PageOrientation::Portrait, margin_mm: 10.0, ..PagePreset::default() });
        assert_eq!(old.margins(), Margins::all(10.0));
        // And an untouched preset writes what it always wrote.
        let json = serde_json::to_string(&PagePreset::default()).unwrap();
        assert_eq!(json, r#"{"size":"A4","orientation":"Landscape","margin_mm":12.0}"#);
        // A document with none of the newer fields.
        let m = model(3, 1);
        let doc = create_from_steps(&m, Template::TwoPerPage);
        let mut value = serde_json::to_value(&doc).unwrap();
        let text = value.to_string();
        for field in ["background", "snap_grid_mm", "pieces", "\"margins\"", "\"custom\"", "hide_picture", "hidden_parts"] {
            assert!(!text.contains(field), "{field} is written only when it is used");
        }
        value.as_object_mut().unwrap().remove("snap_grid_mm");
        let back: InstructionDocument = serde_json::from_value(value).unwrap();
        assert_eq!(back, doc);
    }

    #[test]
    fn what_the_builder_arranged_on_a_page_round_trips() {
        let m = model(3, 2);
        let mut doc = create_from_steps(&m, Template::TwoPerPage);
        doc.preset = PagePreset { size: PageSize::Custom, orientation: PageOrientation::Landscape, ..PagePreset::default() };
        doc.preset.custom = CustomSheet { width_mm: 300.0, height_mm: 200.0, unit: SizeUnit::Inch };
        doc.preset.set_margins(Margins { top: 6.0, right: 8.0, bottom: 10.0, left: 12.0 });
        doc.set_snap_grid(Some(5.0));
        let page = doc.pages.iter().find(|p| p.layout.is_steps()).unwrap().id;
        let block = doc.page(page).unwrap().blocks[0].id;
        doc.set_page_background(page, Some([250, 244, 224]));
        doc.set_piece(block, Piece::Parts, Some(RectMm::new(20.0, 20.0, 60.0, 30.0)));
        doc.set_picture_hidden(block, true);
        let step = doc.page(page).unwrap().steps().next().unwrap();
        let leave = m.parts_in_step(step).next().map(|p| (p.part, p.color)).unwrap();
        assert!(doc.set_tile_hidden(&m, block, leave.0, leave.1, true));
        let json = serde_json::to_string(&doc).unwrap();
        for field in ["background", "snap_grid_mm", "pieces", "margins", "custom", "hide_picture", "hidden_parts"] {
            assert!(json.contains(field), "{field}");
        }
        let back: InstructionDocument = serde_json::from_str(&json).unwrap();
        assert_eq!(back, doc);
        assert_eq!(back.preset.dimensions_mm(), doc.preset.dimensions_mm());
    }

    #[test]
    fn every_menu_sheet_keeps_every_step_once_and_every_block_on_the_paper() {
        let m = model(9, 3);
        let mut sheets = PagePreset::menu();
        sheets.push(PagePreset {
            size: PageSize::Custom,
            custom: CustomSheet { width_mm: 120.0, height_mm: 90.0, unit: SizeUnit::Mm },
            ..PagePreset::default()
        });
        for preset in sheets {
            for template in [Template::OnePerPage, Template::TwoPerPage, Template::Auto] {
                let doc = create_from_steps_on(&m, template, preset);
                let (w, h) = preset.dimensions_mm();
                let mut shown: Vec<_> = doc.pages.iter().flat_map(|p| p.steps().collect::<Vec<_>>()).collect();
                shown.sort_by_key(|s| s.0);
                shown.dedup();
                assert_eq!(shown.len(), 9, "{} {template:?}", preset.label());
                for block in doc.pages.iter().flat_map(|p| &p.blocks) {
                    let r = block.rect;
                    assert!(r.x >= -0.01 && r.y >= -0.01 && r.x + r.w <= w + 0.01 && r.y + r.h <= h + 0.01, "{}: {r:?}", preset.label());
                }
            }
        }
    }

    #[test]
    fn other_paper_takes_the_blocks_and_the_hand_work_with_it() {
        let m = model(4, 2);
        let mut doc = create_from_steps(&m, Template::TwoPerPage);
        let page = doc.pages.iter().find(|p| p.layout.is_steps()).unwrap().id;
        let block = doc.page(page).unwrap().blocks[0].id;
        doc.set_page_background(page, Some([222, 236, 250]));
        doc.set_piece(block, Piece::Picture, Some(doc.page(page).unwrap().blocks[0].rect));
        let first = doc.page(page).unwrap().steps().next().unwrap();
        // Tabloid portrait: another orientation, so the step pages are cut again.
        doc.set_preset(&m, PagePreset { size: PageSize::Tabloid, orientation: PageOrientation::Portrait, ..PagePreset::default() });
        let at = doc.page_of_step(first).unwrap();
        assert_eq!(doc.pages[at].background, Some([222, 236, 250]), "the colour stays with the page");
        let (w, h) = doc.preset.dimensions_mm();
        assert_eq!((w, h), (279.4, 431.8));
        let step = doc.pages[at].blocks.iter().find(|b| b.kind == BlockKind::Step { step: first }).unwrap();
        assert!(step.style.pieces.picture.is_some(), "the piece stays a share of its block");
    }
}
