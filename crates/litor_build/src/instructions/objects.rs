//! Page objects: putting blocks on a page, moving and resizing them, and the
//! snapping that keeps them lined up.
//!
//! Everything here is plain geometry over millimetres on the sheet, so the
//! page designer's drag and a test can share it: the view asks
//! [`drag_rect`] where a grabbed block lands, draws the [`Guide`]s it
//! snapped to, and hands the rectangle back as one undoable change.

use super::{
    layout, BlockId, BlockKind, BlockStyle, DocStyles, InstructionDocument, InstructionPage, PageBlock, PageId, PagePreset,
    RectMm, FOOTER_MM,
};

/// How close, in millimetres, an edge has to come to a line to snap to it.
pub const SNAP_MM: f32 = 2.5;
/// The smallest a block can be made.
pub const MIN_MM: f32 = 4.0;

/// What a drag holds on to: the block itself, one of its eight handles, or
/// an arrow's start or end.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Grip {
    Move,
    N,
    S,
    E,
    W,
    NE,
    NW,
    SE,
    SW,
    /// An arrow's tail.
    Start,
    /// An arrow's head.
    End,
}

impl Grip {
    /// The handles round a box, corners first.
    pub const HANDLES: [Self; 8] = [Self::NW, Self::NE, Self::SW, Self::SE, Self::N, Self::S, Self::W, Self::E];

    /// Which edges a drag of this grip moves: left, right, top, bottom.
    fn edges(self) -> [bool; 4] {
        match self {
            Self::Move => [true, true, true, true],
            Self::N => [false, false, true, false],
            Self::S => [false, false, false, true],
            Self::E => [false, true, false, false],
            Self::W => [true, false, false, false],
            Self::NE => [false, true, true, false],
            Self::NW => [true, false, true, false],
            Self::SE => [false, true, false, true],
            Self::SW => [true, false, false, true],
            Self::Start | Self::End => [false; 4],
        }
    }

    /// Where the handle sits on a rectangle, as shares of its width and
    /// height from the top left.
    pub fn anchor(self) -> [f32; 2] {
        match self {
            Self::N => [0.5, 0.0],
            Self::S => [0.5, 1.0],
            Self::E => [1.0, 0.5],
            Self::W => [0.0, 0.5],
            Self::NE => [1.0, 0.0],
            Self::NW => [0.0, 0.0],
            Self::SE => [1.0, 1.0],
            Self::SW => [0.0, 1.0],
            Self::Move | Self::Start | Self::End => [0.5, 0.5],
        }
    }
}

/// A line something snapped to: `x = at` when vertical, `y = at` otherwise.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Guide {
    pub vertical: bool,
    pub at: f32,
}

/// Where a dragged block lands, and the lines it snapped to on the way.
#[derive(Debug, Clone, PartialEq)]
pub struct Snapped {
    pub rect: RectMm,
    pub guides: Vec<Guide>,
}

/// The lines things on a page snap to: the margins, the middle of the
/// sheet, the foot of the content area, and the edges and middles of every
/// other block. Vertical lines (x) first, then horizontal (y).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SnapLines {
    pub xs: Vec<f32>,
    pub ys: Vec<f32>,
}

impl SnapLines {
    pub fn of(preset: &PagePreset, page: &InstructionPage, except: Option<BlockId>) -> Self {
        let rects: Vec<RectMm> = page.blocks.iter().filter(|b| Some(b.id) != except).map(|b| b.rect).collect();
        Self::around(preset, &rects)
    }

    /// The same over plain rectangles, for a view that has only those.
    pub fn around(preset: &PagePreset, others: &[RectMm]) -> Self {
        Self::within(preset.dimensions_mm(), safe_area(preset), others)
    }

    /// The same from a sheet's size and its safe area.
    pub fn within((w, h): (f32, f32), safe: RectMm, others: &[RectMm]) -> Self {
        let mut xs = vec![safe.x, safe.x + safe.w, w / 2.0];
        let mut ys = vec![safe.y, safe.y + safe.h, safe.y + safe.h - FOOTER_MM, h / 2.0];
        for r in others {
            xs.extend([r.x, r.x + r.w / 2.0, r.x + r.w]);
            ys.extend([r.y, r.y + r.h / 2.0, r.y + r.h]);
        }
        Self { xs, ys }
    }

    /// The same, and a grid `step` millimetres apart counted from the
    /// safe area's top left corner. `None`, or a step too fine to be a
    /// grid, adds nothing.
    pub fn with_grid(mut self, (w, h): (f32, f32), safe: RectMm, step: Option<f32>) -> Self {
        let Some(step) = step.filter(|s| s.is_finite() && *s >= GRID_MIN_MM) else { return self };
        let mut x = safe.x;
        while x <= w {
            self.xs.push(x);
            x += step;
        }
        let mut y = safe.y;
        while y <= h {
            self.ys.push(y);
            y += step;
        }
        self
    }
}

/// The finest grid worth snapping to, in millimetres.
pub const GRID_MIN_MM: f32 = 2.0;
/// The grid spacings the page offers, in millimetres.
pub const GRID_STEPS_MM: [f32; 4] = [2.5, 5.0, 10.0, 20.0];

/// The nearest line to any of `edges`, within `tol`: how far to shift, and
/// the line.
fn nearest(edges: &[f32], lines: &[f32], tol: f32) -> Option<(f32, f32)> {
    let mut best: Option<(f32, f32)> = None;
    for e in edges {
        for l in lines {
            let d = l - e;
            if d.abs() <= tol && best.is_none_or(|(b, _)| d.abs() < b.abs()) {
                best = Some((d, *l));
            }
        }
    }
    best
}

/// The paper inside the margins: what must hold everything that has to
/// survive the trim.
pub fn safe_area(preset: &PagePreset) -> RectMm {
    let (w, h) = preset.dimensions_mm();
    let m = preset.margins();
    RectMm::new(m.left, m.top, w - m.left - m.right, h - m.top - m.bottom)
}

/// A rectangle grabbed by `grip` and dragged by `delta` millimetres, snapped
/// to `lines` within `tol`. Resizing never makes it smaller than
/// [`MIN_MM`] nor turns it inside out.
pub fn drag_rect(start: RectMm, grip: Grip, delta: [f32; 2], lines: &SnapLines, tol: f32) -> Snapped {
    let [left, right, top, bottom] = grip.edges();
    let mut guides = Vec::new();
    if grip == Grip::Move {
        let mut r = RectMm { x: start.x + delta[0], y: start.y + delta[1], ..start };
        if let Some((d, at)) = nearest(&[r.x, r.x + r.w / 2.0, r.x + r.w], &lines.xs, tol) {
            r.x += d;
            guides.push(Guide { vertical: true, at });
        }
        if let Some((d, at)) = nearest(&[r.y, r.y + r.h / 2.0, r.y + r.h], &lines.ys, tol) {
            r.y += d;
            guides.push(Guide { vertical: false, at });
        }
        return Snapped { rect: r, guides };
    }
    let (mut x0, mut x1) = (start.x, start.x + start.w);
    let (mut y0, mut y1) = (start.y, start.y + start.h);
    let snap = |v: &mut f32, moving: bool, d: f32, lines: &[f32], vertical: bool, guides: &mut Vec<Guide>| {
        if !moving {
            return;
        }
        *v += d;
        if let Some((s, at)) = nearest(&[*v], lines, tol) {
            *v += s;
            guides.push(Guide { vertical, at });
        }
    };
    snap(&mut x0, left, delta[0], &lines.xs, true, &mut guides);
    snap(&mut x1, right, delta[0], &lines.xs, true, &mut guides);
    snap(&mut y0, top, delta[1], &lines.ys, false, &mut guides);
    snap(&mut y1, bottom, delta[1], &lines.ys, false, &mut guides);
    if left {
        x0 = x0.min(x1 - MIN_MM);
    } else {
        x1 = x1.max(x0 + MIN_MM);
    }
    if top {
        y0 = y0.min(y1 - MIN_MM);
    } else {
        y1 = y1.max(y0 + MIN_MM);
    }
    Snapped { rect: RectMm::new(x0, y0, x1 - x0, y1 - y0), guides }
}

/// [`drag_rect`] for a block that keeps its shape, `aspect` wide to one
/// high. A corner follows whichever side the drag changed more, the corner
/// across from it staying put; a side handle drags its side, and the other
/// two sides grow about the middle.
pub fn drag_rect_keeping(start: RectMm, grip: Grip, delta: [f32; 2], lines: &SnapLines, tol: f32, aspect: f32) -> Snapped {
    let free = drag_rect(start, grip, delta, lines, tol);
    if matches!(grip, Grip::Move | Grip::Start | Grip::End) || !(aspect.is_finite() && aspect > 0.0) {
        return free;
    }
    let r = free.rect;
    let least_w = MIN_MM.max(MIN_MM * aspect);
    let by_width = match grip {
        Grip::E | Grip::W => true,
        Grip::N | Grip::S => false,
        _ => (r.w - start.w).abs() / start.w.max(1e-3) >= (r.h - start.h).abs() / start.h.max(1e-3),
    };
    let w = if by_width { r.w } else { r.h * aspect }.max(least_w);
    let h = w / aspect;
    let [left, _, top, _] = grip.edges();
    let x = match grip {
        Grip::N | Grip::S => start.x + (start.w - w) / 2.0,
        _ if left => start.x + start.w - w,
        _ => start.x,
    };
    let y = match grip {
        Grip::E | Grip::W => start.y + (start.h - h) / 2.0,
        _ if top => start.y + start.h - h,
        _ => start.y,
    };
    let guides = free.guides.into_iter().filter(|g| g.vertical == by_width).collect();
    Snapped { rect: RectMm::new(x, y, w, h), guides }
}

/// A point snapped to the lines, each axis on its own.
pub fn snap_point(p: [f32; 2], lines: &SnapLines, tol: f32) -> ([f32; 2], Vec<Guide>) {
    let mut out = p;
    let mut guides = Vec::new();
    if let Some((d, at)) = nearest(&[p[0]], &lines.xs, tol) {
        out[0] += d;
        guides.push(Guide { vertical: true, at });
    }
    if let Some((d, at)) = nearest(&[p[1]], &lines.ys, tol) {
        out[1] += d;
        guides.push(Guide { vertical: false, at });
    }
    (out, guides)
}

/// The box round an arrow: what it is selected, checked and snapped by.
pub fn arrow_rect(from: [f32; 2], to: [f32; 2]) -> RectMm {
    let x = from[0].min(to[0]);
    let y = from[1].min(to[1]);
    RectMm::new(x, y, (from[0] - to[0]).abs(), (from[1] - to[1]).abs())
}

/// Where the bow of a curved arrow pulls towards: off the middle, to the
/// left of the way it points, by a fifth of its length.
pub fn arrow_bend(from: [f32; 2], to: [f32; 2]) -> [f32; 2] {
    let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
    let mid = [(from[0] + to[0]) / 2.0, (from[1] + to[1]) / 2.0];
    [mid[0] + dy * 0.4, mid[1] - dx * 0.4]
}

impl InstructionDocument {
    /// The paper inside this document's margins.
    pub fn safe_area(&self) -> RectMm {
        safe_area(&self.preset)
    }

    /// The index of the page a block is on.
    pub fn page_of_block(&self, id: BlockId) -> Option<usize> {
        self.pages.iter().position(|p| p.block(id).is_some())
    }

    /// Put a new block on a page. Words take the document's text size; an
    /// arrow's box is worked out from its ends.
    pub fn add_block(&mut self, page: PageId, kind: BlockKind, rect: RectMm) -> Option<BlockId> {
        self.page(page)?;
        let style = BlockStyle { text_pt: self.styles.text_pt, ..BlockStyle::default() };
        let rect = match &kind {
            BlockKind::Arrow { from, to } => arrow_rect(*from, *to),
            _ => RectMm { w: rect.w.max(MIN_MM), h: rect.h.max(MIN_MM), ..rect },
        };
        let id = self.block_id();
        self.page_mut(page)?.blocks.push(PageBlock { id, kind, rect, style });
        Some(id)
    }

    /// Take a block off its page.
    pub fn remove_block(&mut self, id: BlockId) -> Option<PageBlock> {
        let page = self.pages.iter_mut().find(|p| p.block(id).is_some())?;
        let at = page.blocks.iter().position(|b| b.id == id)?;
        let gone = page.blocks.remove(at);
        if matches!(gone.kind, BlockKind::ImageFile { .. }) {
            self.prune_images();
        }
        Some(gone)
    }

    /// Put a ruler at actual size on a page, `studs` long, its top left at
    /// `at` ([`layout::ruler`]).
    pub fn add_ruler(&mut self, page: PageId, at: [f32; 2], studs: u8) -> Option<BlockId> {
        let (w, h) = layout::ruler_size(studs);
        let id = self.add_block(page, BlockKind::Shape, RectMm::new(at[0], at[1], w, h))?;
        let block = self.block_mut(id)?;
        block.style.ruler = Some(studs.clamp(1, layout::RULER_MAX_STUDS));
        Some(id)
    }

    /// Make a ruler `studs` long, its block fitted to it.
    pub fn set_ruler_studs(&mut self, id: BlockId, studs: u8) -> bool {
        let Some(block) = self.block_mut(id) else { return false };
        if block.style.ruler.is_none() {
            return false;
        }
        let studs = studs.clamp(1, layout::RULER_MAX_STUDS);
        let (w, h) = layout::ruler_size(studs);
        block.style.ruler = Some(studs);
        block.rect = RectMm { w, h, ..block.rect };
        true
    }

    /// Move or resize a block. An arrow's ends go with its box; a ruler's
    /// width is whole studs, so dragging its side makes it longer or
    /// shorter a stud at a time, and its height is its own.
    pub fn place_block(&mut self, id: BlockId, rect: RectMm) -> bool {
        let Some(block) = self.block_mut(id) else { return false };
        let was = block.rect;
        if let Some(studs) = block.style.ruler {
            let studs = if (rect.w - was.w).abs() > 1e-3 { layout::ruler_studs_for(rect.w) } else { studs };
            let (w, h) = layout::ruler_size(studs);
            // Dragged by its left side, its right end stays put.
            let x = if (rect.x - was.x).abs() > 1e-3 && (rect.x + rect.w - was.x - was.w).abs() < 1e-3 { rect.x + rect.w - w } else { rect.x };
            block.style.ruler = Some(studs);
            block.rect = RectMm::new(x, rect.y, w, h);
        } else if let BlockKind::Arrow { from, to } = &mut block.kind {
            let carry = |p: &mut [f32; 2]| {
                let sx = if was.w > 1e-3 { (p[0] - was.x) / was.w } else { 0.0 };
                let sy = if was.h > 1e-3 { (p[1] - was.y) / was.h } else { 0.0 };
                *p = [rect.x + sx * rect.w, rect.y + sy * rect.h];
            };
            carry(from);
            carry(to);
            block.rect = arrow_rect(*from, *to);
        } else {
            block.rect = rect;
        }
        true
    }

    /// Set an arrow's ends.
    pub fn set_arrow(&mut self, id: BlockId, start: [f32; 2], end: [f32; 2]) -> bool {
        let Some(block) = self.block_mut(id) else { return false };
        let BlockKind::Arrow { from, to } = &mut block.kind else { return false };
        *from = start;
        *to = end;
        block.rect = arrow_rect(start, end);
        true
    }

    /// Take new document styles. Text blocks still at the old text size
    /// follow it, so a change in Page setup reaches every page; a heading
    /// given its own size keeps it.
    pub fn set_styles(&mut self, styles: DocStyles) {
        let old = self.styles.text_pt;
        for block in self.pages.iter_mut().flat_map(|p| p.blocks.iter_mut()) {
            if block.kind.text().is_some() && (block.style.text_pt - old).abs() < 1e-3 {
                block.style.text_pt = styles.text_pt;
            }
        }
        self.styles = styles;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instructions::{create_from_steps, Template};
    use litor_model::{Model, Orientation, PartId, PartInstance, Pos, StepId};

    fn model(steps: usize) -> Model {
        let mut m = Model::new();
        for s in 0..steps {
            let step = if s == 0 { StepId::FIRST } else { m.add_step(format!("Step {}", s + 1)) };
            let id = m.allocate_id();
            m.insert(PartInstance::on_grid(id, PartId(0), 4, Pos::from_cells(s as i32 * 4, 0, 0), Orientation::IDENTITY, step));
        }
        m
    }

    #[test]
    fn a_move_snaps_to_the_margin_and_says_where() {
        let preset = PagePreset::default();
        let lines = SnapLines::around(&preset, &[]);
        let start = RectMm::new(40.0, 40.0, 50.0, 30.0);
        // Dragged to 1.4 mm from the left margin (12 mm).
        let landed = drag_rect(start, Grip::Move, [-26.6, 0.0], &lines, SNAP_MM);
        assert!((landed.rect.x - 12.0).abs() < 1e-4, "{:?}", landed.rect);
        assert!(landed.guides.contains(&Guide { vertical: true, at: 12.0 }));
        assert_eq!((landed.rect.w, landed.rect.h), (50.0, 30.0), "a move keeps the size");
        // Far from everything: no snap and no guide.
        let free = drag_rect(start, Grip::Move, [7.3, 9.1], &lines, SNAP_MM);
        assert!(free.guides.is_empty(), "{:?}", free.guides);
        assert_eq!(free.rect, RectMm::new(47.3, 49.1, 50.0, 30.0));
    }

    #[test]
    fn a_resize_snaps_to_another_blocks_edge_and_never_turns_inside_out() {
        let preset = PagePreset::default();
        let other = RectMm::new(150.0, 20.0, 60.0, 80.0);
        let lines = SnapLines::around(&preset, &[other]);
        let start = RectMm::new(40.0, 20.0, 50.0, 30.0);
        // The right edge dragged to 149.5 snaps to the other block, 150 -- not the middle of the sheet, 148.5.
        let landed = drag_rect(start, Grip::E, [59.5, 0.0], &lines, SNAP_MM);
        assert!((landed.rect.x + landed.rect.w - 150.0).abs() < 1e-4, "{:?}", landed.rect);
        assert_eq!(landed.rect.x, 40.0, "the left edge stays");
        // Dragged past its own left edge: held at the smallest size.
        let squashed = drag_rect(start, Grip::E, [-200.0, 0.0], &lines, 0.0);
        assert!((squashed.rect.w - MIN_MM).abs() < 1e-4);
        let corner = drag_rect(start, Grip::NW, [5.0, 5.0], &lines, 0.0);
        assert_eq!(corner.rect, RectMm::new(45.0, 25.0, 45.0, 25.0));
    }

    #[test]
    fn blocks_are_added_moved_and_removed() {
        let m = model(3);
        let mut doc = create_from_steps(&m, Template::TwoPerPage);
        let page = doc.pages[2].id;
        let text = doc.add_block(page, BlockKind::Text { text: "Hello".into() }, RectMm::new(20.0, 150.0, 60.0, 10.0)).unwrap();
        let arrow = doc.add_block(page, BlockKind::Arrow { from: [50.0, 40.0], to: [80.0, 90.0] }, RectMm::default()).unwrap();
        assert_eq!(doc.page_of_block(text), Some(2));
        assert_eq!(doc.pages[2].block(arrow).unwrap().rect, RectMm::new(50.0, 40.0, 30.0, 50.0), "an arrow is boxed by its ends");

        assert!(doc.place_block(arrow, RectMm::new(60.0, 40.0, 30.0, 50.0)));
        let BlockKind::Arrow { from, to } = doc.pages[2].block(arrow).unwrap().kind else { panic!() };
        assert_eq!((from, to), ([60.0, 40.0], [90.0, 90.0]), "the ends go with the box");

        assert!(doc.remove_block(text).is_some());
        assert!(doc.page_of_block(text).is_none());
        // Ids are never reused.
        let again = doc.add_block(page, BlockKind::Shape, RectMm::new(10.0, 10.0, 1.0, 1.0)).unwrap();
        assert_ne!(again, text);
        assert_eq!(doc.pages[2].block(again).unwrap().rect.w, MIN_MM, "a box is never smaller than the least");
    }

    #[test]
    fn a_shape_kept_resize_follows_the_side_dragged_most() {
        let lines = SnapLines::default();
        let start = RectMm::new(40.0, 40.0, 60.0, 30.0);
        // The bottom right corner pulled out mostly sideways: two to one.
        let corner = drag_rect_keeping(start, Grip::SE, [30.0, 2.0], &lines, 0.0, 2.0);
        assert_eq!(corner.rect, RectMm::new(40.0, 40.0, 90.0, 45.0));
        // The top left corner, mostly down: the bottom right stays.
        let nw = drag_rect_keeping(start, Grip::NW, [1.0, 10.0], &lines, 0.0, 2.0);
        assert_eq!(nw.rect, RectMm::new(60.0, 50.0, 40.0, 20.0));
        // A side handle: the other sides grow about the middle.
        let east = drag_rect_keeping(start, Grip::E, [20.0, 0.0], &lines, 0.0, 2.0);
        assert_eq!(east.rect, RectMm::new(40.0, 35.0, 80.0, 40.0));
        let south = drag_rect_keeping(start, Grip::S, [0.0, -10.0], &lines, 0.0, 2.0);
        assert_eq!(south.rect, RectMm::new(50.0, 40.0, 40.0, 20.0));
        // A move is a move, and nothing goes below the least.
        assert_eq!(drag_rect_keeping(start, Grip::Move, [5.0, 5.0], &lines, 0.0, 2.0).rect, RectMm::new(45.0, 45.0, 60.0, 30.0));
        let tiny = drag_rect_keeping(start, Grip::SE, [-200.0, -200.0], &lines, 0.0, 2.0).rect;
        assert!(tiny.h >= MIN_MM - 1e-4 && (tiny.w / tiny.h - 2.0).abs() < 1e-4, "{tiny:?}");
    }

    #[test]
    fn a_ruler_is_whole_studs_however_its_block_is_dragged() {
        let m = model(2);
        let mut doc = create_from_steps(&m, Template::OnePerPage);
        let page = doc.pages[2].id;
        let ruler = doc.add_ruler(page, [20.0, 150.0], 10).unwrap();
        let block = doc.pages[2].block(ruler).unwrap();
        assert_eq!((block.style.ruler, block.rect.w), (Some(10), 86.0));
        assert_eq!(block.kind.label(), "Box");
        assert_eq!(block.label(), "Ruler");
        // Its right side dragged out 21 mm: three studs more, near enough.
        assert!(doc.place_block(ruler, RectMm::new(20.0, 150.0, 107.0, 13.0)));
        let block = doc.pages[2].block(ruler).unwrap();
        assert_eq!((block.style.ruler, block.rect), (Some(13), RectMm::new(20.0, 150.0, 110.0, layout::RULER_H_MM)));
        // By its left side: the right end stays.
        assert!(doc.place_block(ruler, RectMm::new(60.0, 150.0, 70.0, 20.0)));
        let block = doc.pages[2].block(ruler).unwrap();
        assert_eq!(block.style.ruler, Some(8));
        assert!((block.rect.x + block.rect.w - 130.0).abs() < 1e-4, "{:?}", block.rect);
        // Moved, it keeps its length; set, it takes the new one.
        assert!(doc.place_block(ruler, RectMm { x: 30.0, y: 40.0, ..block.rect }));
        assert_eq!(doc.pages[2].block(ruler).unwrap().style.ruler, Some(8));
        assert!(doc.set_ruler_studs(ruler, 40));
        assert_eq!(doc.pages[2].block(ruler).unwrap().style.ruler, Some(layout::RULER_MAX_STUDS));
        // A plain box is no ruler.
        let plain = doc.add_block(page, BlockKind::Shape, RectMm::new(10.0, 10.0, 30.0, 30.0)).unwrap();
        assert!(!doc.set_ruler_studs(plain, 4));
    }

    #[test]
    fn document_styles_reach_text_at_the_old_size() {
        let m = model(2);
        let mut doc = create_from_steps(&m, Template::OnePerPage);
        let page = doc.pages[2].id;
        let note = doc.add_block(page, BlockKind::Callout { text: "Press".into() }, RectMm::new(20.0, 20.0, 40.0, 10.0)).unwrap();
        let styles = DocStyles { text_pt: 14.0, ..doc.styles };
        doc.set_styles(styles);
        assert_eq!(doc.pages[2].block(note).unwrap().style.text_pt, 14.0);
        // The cover title has its own size and keeps it.
        let title = doc.pages[0].blocks.iter().find(|b| b.kind.text().is_some()).unwrap();
        assert_eq!(title.style.text_pt, 28.0);
    }
}
