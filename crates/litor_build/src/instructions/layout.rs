//! Where the pieces of a block go on paper, in millimetres.
//!
//! One answer for everyone who asks: the document cutting its pages, the
//! app painting them (screen, thumbnail and print alike) and the checks
//! that look for what does not fit. A step block is its number, its parts
//! box and its picture; a sub-build block is a frame of small steps with a
//! "×N" in its corner; a parts list is a grid of tiles.
//!
//! **Sizes for print.** Nothing a page prints by itself is smaller than
//! [`MIN_TEXT_PT`]: the counts under the part tiles are about 9 pt, the
//! page number the same, the credit line about 7.4 pt. Text a builder sets
//! smaller is a finding, not refused.

use serde::{Deserialize, Serialize};

use super::{BlockStyle, CalloutAt, RectMm};

/// A point, in millimetres.
pub const PT_MM: f32 = 25.4 / 72.0;

/// The smallest text a page should carry, in points.
///
/// Seven points is about the smallest that reads comfortably on a printed
/// sheet held at arm's length on a table — the size of a caption or a
/// box's fine print. Six is legible to most adults and no more; a manual is
/// read by children too, while their hands are full.
pub const MIN_TEXT_PT: f32 = 7.0;

/// The step number's height on paper.
pub const NUMBER_MM: f32 = 13.0;
/// A step number inside a sub-build: smaller, as its steps are.
pub const SUB_NUMBER_MM: f32 = 8.0;
/// A part's tile in a parts box, and the count under it.
pub const PART_MM: f32 = 12.0;
pub const COUNT_MM: f32 = 4.0;
pub const PAD_MM: f32 = 2.5;
/// The words inside a callout sit this far in.
pub const NOTE_PAD_MM: f32 = 2.0;
/// The "×2" of a sub-build: its height.
pub const TIMES_MM: f32 = 10.0;
/// Between the pieces of a block.
const GAP_MM: f32 = 3.0;
/// The share of a step block its parts box may take before its tiles run
/// out of room: the rest is the picture's.
const PARTS_SHARE: f32 = 0.55;
/// The smallest a step inside a sub-build is drawn.
const PANEL_MIN_MM: (f32, f32) = (55.0, 55.0);

/// The size a count under a tile is printed at, in millimetres: "3x".
pub const fn count_text_mm() -> f32 {
    COUNT_MM * 0.8
}

/// A part's length, circled in its tile's top right corner as official
/// manuals print it: the circle's diameter.
pub const LENGTH_MM: f32 = 4.6;

/// The size a length in its circle is printed at: about 7.4 pt, a "12" or
/// a "5.5" still inside the circle.
pub const fn length_text_mm() -> f32 {
    2.6
}

/// Where a tile's length circle goes: its centre and diameter, tucked into
/// the tile's top right corner so it covers the picture's corner, not its
/// middle.
pub fn length_circle(tile: RectMm) -> ([f32; 2], f32) {
    let inset = LENGTH_MM * 0.5 + 0.3;
    ([tile.x + tile.w - inset, tile.y + inset], LENGTH_MM)
}

/// One stud at actual size: 8 mm from one stud's centre to the next, the
/// pitch every LEGO part is built on.
pub const STUD_MM: f32 = 8.0;
/// The longest ruler a page offers, in studs: 256 mm, the width of an A4
/// or Letter sheet laid on its side, inside its margins.
pub const RULER_MAX_STUDS: u8 = 32;
/// Room at each end of a ruler for the first and last number.
pub const RULER_PAD_MM: f32 = 3.0;
/// A ruler block's height.
pub const RULER_H_MM: f32 = 13.0;

/// A ruler at actual size, as drawn and as measured.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ruler {
    pub studs: u8,
    /// The zero mark where it meets the base line, on the page.
    pub start: [f32; 2],
    /// From the zero mark to the last: `studs` × [`STUD_MM`], exactly.
    pub length_mm: f32,
    /// A whole stud's mark, up from the base line; a half's is half that.
    pub tick_mm: f32,
    /// The size its numbers are printed at, their foot `gap_mm` over the
    /// marks.
    pub number_mm: f32,
    pub gap_mm: f32,
}

impl Ruler {
    /// Where the mark of stud `i` meets the base line: 0 at the start.
    pub fn mark(&self, i: f32) -> [f32; 2] {
        [self.start[0] + i * STUD_MM, self.start[1]]
    }
}

/// The size a ruler block of `studs` takes on the page.
pub fn ruler_size(studs: u8) -> (f32, f32) {
    let studs = studs.clamp(1, RULER_MAX_STUDS);
    (f32::from(studs) * STUD_MM + 2.0 * RULER_PAD_MM, RULER_H_MM)
}

/// The whole studs a ruler block `w` millimetres wide holds: what dragging
/// its side to that width makes it.
pub fn ruler_studs_for(w: f32) -> u8 {
    (((w - 2.0 * RULER_PAD_MM) / STUD_MM).round().max(1.0) as u8).min(RULER_MAX_STUDS)
}

/// A ruler of `studs` in a block at `rect`: from its left edge in, its
/// base line near its foot, at actual size whatever the block's width.
pub fn ruler(rect: RectMm, studs: u8) -> Ruler {
    let studs = studs.clamp(1, RULER_MAX_STUDS);
    Ruler {
        studs,
        start: [rect.x + RULER_PAD_MM, rect.y + RULER_H_MM - 2.5],
        length_mm: f32::from(studs) * STUD_MM,
        tick_mm: 4.0,
        number_mm: 3.0,
        gap_mm: 0.8,
    }
}

/// The size a step number is printed at, for a number box this high.
pub fn number_text_mm(box_h: f32) -> f32 {
    box_h * 1.15
}

/// How wide a step number's box is for this many digits.
pub fn number_width(number: usize, box_h: f32) -> f32 {
    box_h * 0.62 * number.to_string().len() as f32 + 1.0
}

/// One of the three pieces of a step block that the builder can move on
/// its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Piece {
    /// The step's number.
    Number,
    /// The box of parts the step adds.
    Parts,
    /// The picture of the model.
    Picture,
}

impl Piece {
    pub const ALL: [Self; 3] = [Self::Number, Self::Parts, Self::Picture];

    pub fn label(self) -> &'static str {
        match self {
            Self::Number => "Step number",
            Self::Parts => "Parts box",
            Self::Picture => "Step picture",
        }
    }
}

/// A rectangle as shares of a block: left, top, width, height, each 0 to 1.
pub type Share = [f32; 4];

/// Where the builder has put the pieces of a step block, when not where the
/// layout would. Each is a share of the block, so a block that is moved or
/// resized takes its pieces with it, and a piece never leaves its block.
/// What is `None` follows the automatic layout.
///
/// This is what [`step_layout`] takes in place of a second layout: the
/// page, the preview, the export and the checks all ask the one function,
/// so all of them see what the builder arranged.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Pieces {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number: Option<Share>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parts: Option<Share>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<Share>,
}

impl Pieces {
    /// Every piece where the layout puts it.
    pub fn is_auto(&self) -> bool {
        self.number.is_none() && self.parts.is_none() && self.picture.is_none()
    }

    pub fn get(&self, piece: Piece) -> Option<Share> {
        match piece {
            Piece::Number => self.number,
            Piece::Parts => self.parts,
            Piece::Picture => self.picture,
        }
    }

    pub fn set(&mut self, piece: Piece, share: Option<Share>) {
        match piece {
            Piece::Number => self.number = share,
            Piece::Parts => self.parts = share,
            Piece::Picture => self.picture = share,
        }
    }
}

/// The smallest a piece can be made, in millimetres.
pub const MIN_PIECE_MM: f32 = 6.0;

/// `rect` as shares of `block`, held inside it and no smaller than
/// [`MIN_PIECE_MM`].
pub fn share_of(block: RectMm, rect: RectMm) -> Share {
    let (bw, bh) = (block.w.max(1e-3), block.h.max(1e-3));
    let w = (rect.w / bw).clamp((MIN_PIECE_MM / bw).min(1.0), 1.0);
    let h = (rect.h / bh).clamp((MIN_PIECE_MM / bh).min(1.0), 1.0);
    let x = ((rect.x - block.x) / bw).clamp(0.0, 1.0 - w);
    let y = ((rect.y - block.y) / bh).clamp(0.0, 1.0 - h);
    [x, y, w, h]
}

/// The rectangle a share is of `block`.
pub fn share_rect(block: RectMm, share: Share) -> RectMm {
    RectMm::new(block.x + share[0] * block.w, block.y + share[1] * block.h, share[2] * block.w, share[3] * block.h)
}

/// Where a step block's pieces go.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StepLayout {
    pub number: Option<RectMm>,
    pub callout: Option<RectMm>,
    /// Parts per row in the box.
    pub columns: usize,
    /// How many of the tiles the box has room for.
    pub shown: usize,
    pub picture: RectMm,
    /// The picture is drawn. Off, its room stays where it is — the other
    /// pieces do not move for it — and nothing is painted in it.
    pub picture_shown: bool,
}

/// Lay out a step block: the number at the top left, the parts box beside
/// it, above or down the side as `style` says, and the picture in the rest.
pub fn step_layout(rect: RectMm, style: &BlockStyle, number: usize, tiles: usize) -> StepLayout {
    step_layout_sized(rect, style, number, tiles, NUMBER_MM)
}

/// The same, with the number this high.
pub fn step_layout_sized(rect: RectMm, style: &BlockStyle, number: usize, tiles: usize, number_mm: f32) -> StepLayout {
    let number_w = if style.show_number { number_width(number, number_mm) } else { 0.0 };
    let number_rect = style.show_number.then(|| RectMm::new(rect.x, rect.y, number_w, number_mm));
    let parts = if style.show_parts { tiles } else { 0 };
    let cell = PART_MM + PAD_MM;
    let row_h = PART_MM + COUNT_MM + PAD_MM;
    // As many rows as the parts need, until the box would take more than
    // its share of the block; a step with more than fits says so in the
    // checks rather than losing parts quietly.
    let callout_box = |max_w: f32, max_h: f32| -> (RectMm, usize, usize) {
        let columns = (((max_w - PAD_MM) / cell).floor() as usize).clamp(1, parts.max(1));
        let room = (((max_h - PAD_MM) / row_h).floor() as usize).max(1);
        let rows = parts.div_ceil(columns).min(room);
        let w = columns as f32 * cell + PAD_MM;
        let h = rows as f32 * row_h + PAD_MM;
        (RectMm::new(0.0, 0.0, w, h), columns, (columns * rows).min(parts))
    };
    let (callout, columns, shown) = if parts == 0 {
        (None, 0, 0)
    } else {
        let below = if style.show_number { number_mm + GAP_MM } else { 0.0 };
        match style.parts_at {
            CalloutAt::TopLeft => {
                // Beside the number while the parts fit there; a narrow
                // block with many parts takes its whole width under it.
                let x = rect.x + if style.show_number { number_w + GAP_MM } else { 0.0 };
                let (b, c, n) = callout_box(rect.x + rect.w - x, rect.h * PARTS_SHARE);
                let (wide, wc, wn) = callout_box(rect.w, rect.h * PARTS_SHARE);
                if n < parts && wn > n {
                    (Some(RectMm { x: rect.x, y: rect.y + below, ..wide }), wc, wn)
                } else {
                    (Some(RectMm { x, y: rect.y, ..b }), c, n)
                }
            }
            CalloutAt::Top => {
                let (b, c, n) = callout_box(rect.w, rect.h * PARTS_SHARE - below);
                (Some(RectMm { x: rect.x + (rect.w - b.w) / 2.0, y: rect.y + below, ..b }), c, n)
            }
            CalloutAt::Left => {
                let (b, c, n) = callout_box((rect.w * 0.3).max(cell + PAD_MM), rect.h - below);
                (Some(RectMm { x: rect.x, y: rect.y + below, ..b }), c, n)
            }
        }
    };
    let top = [number_rect, callout.filter(|_| style.parts_at != CalloutAt::Left)]
        .iter()
        .flatten()
        .map(|r| r.y + r.h)
        .fold(rect.y, f32::max);
    let picture = match (style.parts_at, callout) {
        (CalloutAt::Left, Some(c)) => {
            let x = c.x + c.w + GAP_MM;
            RectMm::new(x, rect.y, rect.x + rect.w - x, rect.h)
        }
        _ => {
            let y = if top > rect.y { top + GAP_MM } else { rect.y };
            RectMm::new(rect.x, y, rect.w, rect.y + rect.h - y)
        }
    };
    let auto = StepLayout {
        number: number_rect,
        callout,
        columns,
        shown,
        picture: RectMm { w: picture.w.max(1.0), h: picture.h.max(1.0), ..picture },
        picture_shown: !style.hide_picture,
    };
    apply_pieces(auto, rect, style, parts)
}

/// A layout with the builder's own places for its pieces put over it. The
/// picture keeps the room the automatic layout gave it, so moving the
/// number or the box does not make the picture jump; a parts box put
/// where the builder wants it shows as many tiles as its size holds.
fn apply_pieces(mut laid: StepLayout, block: RectMm, style: &BlockStyle, parts: usize) -> StepLayout {
    let own = &style.pieces;
    if own.is_auto() {
        return laid;
    }
    if let (Some(share), Some(_)) = (own.number, laid.number) {
        laid.number = Some(share_rect(block, share));
    }
    if let (Some(share), true) = (own.parts, parts > 0) {
        let boxed = share_rect(block, share);
        let cell = PART_MM + PAD_MM;
        let row_h = PART_MM + COUNT_MM + PAD_MM;
        let columns = (((boxed.w - PAD_MM) / cell).floor() as usize).clamp(1, parts);
        let rows = (((boxed.h - PAD_MM) / row_h).floor() as usize).max(1);
        laid.callout = Some(boxed);
        laid.columns = columns;
        laid.shown = (columns * rows).min(parts);
    }
    if let Some(share) = own.picture {
        let picture = share_rect(block, share);
        laid.picture = RectMm { w: picture.w.max(1.0), h: picture.h.max(1.0), ..picture };
    }
    laid
}

/// A parts list block's grid: tiles per row, and rows.
pub fn parts_grid(rect: RectMm) -> (usize, usize) {
    let columns = ((rect.w - PAD_MM) / (PART_MM + PAD_MM * 2.0)).floor().max(1.0) as usize;
    let rows = ((rect.h - PAD_MM) / (PART_MM + COUNT_MM + PAD_MM * 2.0)).floor().max(1.0) as usize;
    (columns, rows)
}

/// How many lines a parts list block has room for.
pub fn parts_capacity(rect: RectMm) -> usize {
    let (c, r) = parts_grid(rect);
    c * r
}

/// Where a sub-build block's pieces go: the frame, the "×N" in its bottom
/// right corner, and a panel for each step, left to right and down.
#[derive(Debug, Clone, PartialEq)]
pub struct SubBuildLayout {
    pub frame: RectMm,
    pub times: RectMm,
    pub panels: Vec<RectMm>,
}

/// The grid of panels a sub-build block holds: columns and rows.
fn panel_grid(rect: RectMm) -> (usize, usize) {
    let inner_w = rect.w - 2.0 * GAP_MM;
    let inner_h = rect.h - 2.0 * GAP_MM - TIMES_MM;
    let columns = ((inner_w + GAP_MM) / (PANEL_MIN_MM.0 + GAP_MM)).floor().max(1.0) as usize;
    let rows = ((inner_h + GAP_MM) / (PANEL_MIN_MM.1 + GAP_MM)).floor().max(1.0) as usize;
    (columns, rows)
}

/// How many steps a sub-build block this size holds. Never less than one.
pub fn sub_build_capacity(rect: RectMm) -> usize {
    let (c, r) = panel_grid(rect);
    (c * r).max(1)
}

/// Lay out a sub-build block holding `steps` steps. The panels share the
/// frame as evenly as the steps allow: two steps in a frame with room for
/// four take half each, not a quarter and a gap.
pub fn sub_build_layout(rect: RectMm, steps: usize) -> SubBuildLayout {
    let (most_c, most_r) = panel_grid(rect);
    let steps = steps.max(1);
    // Fill rows first, then as few columns as the steps need.
    let rows = steps.div_ceil(most_c).clamp(1, most_r);
    let columns = steps.div_ceil(rows).clamp(1, most_c);
    let inner = RectMm::new(rect.x + GAP_MM, rect.y + GAP_MM, rect.w - 2.0 * GAP_MM, rect.h - 2.0 * GAP_MM - TIMES_MM);
    let w = (inner.w - GAP_MM * (columns as f32 - 1.0)) / columns as f32;
    let h = (inner.h - GAP_MM * (rows as f32 - 1.0)) / rows as f32;
    let panels = (0..steps.min(columns * rows))
        .map(|i| {
            let (c, r) = (i % columns, i / columns);
            RectMm::new(inner.x + (w + GAP_MM) * c as f32, inner.y + (h + GAP_MM) * r as f32, w, h)
        })
        .collect();
    let times_w = TIMES_MM * 2.4;
    let times = RectMm::new(rect.x + rect.w - GAP_MM - times_w, rect.y + rect.h - GAP_MM - TIMES_MM, times_w, TIMES_MM);
    SubBuildLayout { frame: rect, times, panels }
}

/// "×2": what a sub-build's corner says.
pub fn times_label(times: usize) -> String {
    format!("\u{d7}{times}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_a_page_prints_by_itself_is_below_the_minimum() {
        assert!(count_text_mm() / PT_MM >= MIN_TEXT_PT, "counts at {} pt", count_text_mm() / PT_MM);
        assert!(number_text_mm(SUB_NUMBER_MM) / PT_MM >= MIN_TEXT_PT);
        assert!((count_text_mm() / PT_MM - 9.07).abs() < 0.01);
        assert!(length_text_mm() / PT_MM >= MIN_TEXT_PT, "lengths at {} pt", length_text_mm() / PT_MM);
        assert!(ruler(RectMm::default(), 8).number_mm / PT_MM >= MIN_TEXT_PT);
    }

    #[test]
    fn a_length_circle_sits_in_its_tiles_corner() {
        let tile = RectMm::new(10.0, 20.0, PART_MM, PART_MM);
        let (c, d) = length_circle(tile);
        assert!(c[0] + d / 2.0 <= tile.x + tile.w && c[1] - d / 2.0 >= tile.y, "inside the tile");
        assert!(c[0] > tile.x + tile.w / 2.0 && c[1] < tile.y + tile.h / 2.0, "top right");
    }

    #[test]
    fn a_ruler_is_eight_millimetres_a_stud_whatever_its_block() {
        for studs in [1u8, 8, 16, 32] {
            let (w, h) = ruler_size(studs);
            let r = ruler(RectMm::new(20.0, 30.0, w, h), studs);
            assert_eq!(r.length_mm, f32::from(studs) * 8.0);
            assert!((r.mark(f32::from(studs))[0] - r.start[0] - r.length_mm).abs() < 1e-4);
            assert!(r.start[0] + r.length_mm <= 20.0 + w, "inside its block");
            assert_eq!(ruler_studs_for(w), studs, "its own width reads back");
        }
        assert_eq!(ruler_studs_for(1000.0), RULER_MAX_STUDS);
        assert_eq!(ruler_studs_for(0.0), 1);
        assert_eq!(ruler_size(0), ruler_size(1));
    }

    #[test]
    fn a_parts_box_grows_to_hold_its_parts_until_its_share_runs_out() {
        let rect = RectMm::new(0.0, 0.0, 130.0, 178.0);
        let style = BlockStyle::default();
        let few = step_layout(rect, &style, 12, 3);
        assert_eq!(few.shown, 3);
        let many = step_layout(rect, &style, 12, 30);
        assert_eq!(many.shown, 30, "{many:?}");
        assert!(many.callout.unwrap().h <= rect.h * PARTS_SHARE + 1e-3);
        let too_many = step_layout(rect, &style, 12, 200);
        assert!(too_many.shown < 200);
        assert!(too_many.picture.h >= rect.h * (1.0 - PARTS_SHARE) - NUMBER_MM - 2.0 * GAP_MM - 1e-3);
    }

    #[test]
    fn a_narrow_block_with_many_parts_puts_them_under_its_number() {
        // A third of an A4 landscape sheet, as three steps a page cut it,
        // and a step of 22 kinds of part: three to a row beside "167" is
        // fifteen; the block's whole width holds them all.
        let rect = RectMm::new(12.0, 12.0, 85.7, 178.0);
        let fit = step_layout(rect, &BlockStyle::default(), 167, 22);
        assert_eq!(fit.shown, 22, "{fit:?}");
        let (n, c) = (fit.number.unwrap(), fit.callout.unwrap());
        assert!(c.y >= n.y + n.h, "under the number");
        assert!(fit.picture.y >= c.y + c.h);
        // A few parts still sit beside it.
        let few = step_layout(rect, &BlockStyle::default(), 167, 4);
        assert_eq!(few.callout.unwrap().y, rect.y);
    }

    #[test]
    fn sub_build_panels_fill_the_frame_and_leave_the_corner() {
        let rect = RectMm::new(12.0, 12.0, 132.5, 178.0);
        assert_eq!(sub_build_capacity(rect), 4);
        let one = sub_build_layout(rect, 1);
        assert_eq!(one.panels.len(), 1);
        assert!(one.panels[0].w > 120.0);
        let three = sub_build_layout(rect, 3);
        assert_eq!(three.panels.len(), 3);
        for p in &three.panels {
            assert!(p.x >= rect.x && p.x + p.w <= rect.x + rect.w + 1e-3);
            assert!(p.y + p.h <= three.times.y + 1e-3, "{p:?} runs into the corner");
        }
        assert_eq!(times_label(2), "\u{d7}2");
    }
}
