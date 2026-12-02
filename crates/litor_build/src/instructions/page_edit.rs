//! Editing a page by hand: its colour, the order things are stacked in, the
//! places of a step block's pieces, the grid things snap to, and putting a
//! page back as the layout made it.
//!
//! Everything here changes the document and nothing else: the layout is
//! still [`layout::step_layout`], which reads the places the builder gave
//! ([`layout::Pieces`]) as it reads the block's size, so a page edited by
//! hand is exported, previewed and checked by the same code as one that
//! never was. A hand edit that is gone is gone by `reset_page`, which puts
//! back what the template would have made.

use std::collections::HashMap;

use litor_model::{Model, StepId};

use super::grid::{self, PageGrid};
use super::objects::SnapLines;
use super::subbuild::Boxes;
use super::{
    layout, turns, BlockId, BlockKind, BlockStyle, Cell, InstructionDocument, PageId, PageLayout, Piece, Pieces, RectMm,
    Template,
};

/// A place in the stack of blocks on a page, which is the order they are
/// drawn in: the last is on top.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Order {
    /// On top of everything.
    Front,
    /// One up.
    Forward,
    /// One down.
    Backward,
    /// Under everything.
    Back,
}

impl Order {
    pub const ALL: [Self; 4] = [Self::Front, Self::Forward, Self::Backward, Self::Back];

    pub fn label(self) -> &'static str {
        match self {
            Self::Front => "Bring to front",
            Self::Forward => "Bring forward",
            Self::Backward => "Send backward",
            Self::Back => "Send to back",
        }
    }
}

/// The page colours offered, light enough that the ink on them reads: a
/// name and red, green, blue.
pub const PAGE_TINTS: [(&str, [u8; 3]); 8] = [
    ("Paper white", [255, 255, 255]),
    ("Cream", [250, 244, 224]),
    ("Pale grey", [236, 237, 240]),
    ("Pale blue", [222, 236, 250]),
    ("Pale green", [224, 242, 226]),
    ("Pale yellow", [255, 247, 205]),
    ("Pale pink", [252, 228, 232]),
    ("Pale orange", [253, 232, 208]),
];

impl InstructionDocument {
    /// The lines blocks on this page snap to, the document's grid among
    /// them, leaving `except` out.
    pub fn snap_lines(&self, page: PageId, except: Option<BlockId>) -> SnapLines {
        let rects: Vec<RectMm> =
            self.page(page).map(|p| p.blocks.iter().filter(|b| Some(b.id) != except).map(|b| b.rect).collect()).unwrap_or_default();
        SnapLines::around(&self.preset, &rects).with_grid(self.preset.dimensions_mm(), self.safe_area(), self.snap_grid_mm)
    }

    /// Set the grid blocks snap to, or with `None` take it away.
    pub fn set_snap_grid(&mut self, step: Option<f32>) {
        self.snap_grid_mm = step.filter(|s| s.is_finite() && *s >= super::objects::GRID_MIN_MM);
    }

    /// Colour a page's paper, or with `None` leave it white.
    pub fn set_page_background(&mut self, page: PageId, colour: Option<[u8; 3]>) -> bool {
        let Some(page) = self.page_mut(page) else { return false };
        if page.background == colour {
            return false;
        }
        page.background = colour;
        true
    }

    /// Colour every page the same, as `set_page_background` does one.
    pub fn set_all_backgrounds(&mut self, colour: Option<[u8; 3]>) -> bool {
        let mut changed = false;
        for page in &mut self.pages {
            if page.background != colour {
                page.background = colour;
                changed = true;
            }
        }
        changed
    }

    /// Move a block up or down the stack. A step block, and a sub-build's
    /// frame, keep their place: the steps on a page are read in the order
    /// their blocks come, and the number of a step is not the builder's to
    /// shuffle here. Anything else may go over or under them.
    pub fn reorder_block(&mut self, id: BlockId, order: Order) -> bool {
        let Some(page) = self.pages.iter_mut().find(|p| p.block(id).is_some()) else { return false };
        let Some(at) = page.blocks.iter().position(|b| b.id == id) else { return false };
        if matches!(page.blocks[at].kind, BlockKind::Step { .. } | BlockKind::SubBuild { .. }) {
            return false;
        }
        let last = page.blocks.len() - 1;
        let to = match order {
            Order::Front => last,
            Order::Forward => (at + 1).min(last),
            Order::Backward => at.saturating_sub(1),
            Order::Back => 0,
        };
        if to == at {
            return false;
        }
        let block = page.blocks.remove(at);
        page.blocks.insert(to, block);
        true
    }

    /// Whether a block can go up or down the stack: where it is, and which
    /// way.
    pub fn can_reorder(&self, id: BlockId, order: Order) -> bool {
        let Some(page) = self.pages.iter().find(|p| p.block(id).is_some()) else { return false };
        let Some(at) = page.blocks.iter().position(|b| b.id == id) else { return false };
        if matches!(page.blocks[at].kind, BlockKind::Step { .. } | BlockKind::SubBuild { .. }) {
            return false;
        }
        match order {
            Order::Front | Order::Forward => at + 1 < page.blocks.len(),
            Order::Backward | Order::Back => at > 0,
        }
    }

    /// Put one piece of a step block where the builder dragged it, or with
    /// `None` back where the layout puts it.
    pub fn set_piece(&mut self, id: BlockId, piece: Piece, rect: Option<RectMm>) -> bool {
        let Some(block) = self.block_mut(id) else { return false };
        if !matches!(block.kind, BlockKind::Step { .. }) {
            return false;
        }
        block.style.pieces.set(piece, rect.map(|r| layout::share_of(block.rect, r)));
        true
    }

    /// Every piece of a step block back where the layout puts it.
    pub fn clear_pieces(&mut self, id: BlockId) -> bool {
        let Some(block) = self.block_mut(id) else { return false };
        if block.style.pieces.is_auto() {
            return false;
        }
        block.style.pieces = Pieces::default();
        true
    }

    /// Leave a step block's picture off its page, or put it back. The
    /// layout does not change: the other pieces stay where they are.
    pub fn set_picture_hidden(&mut self, id: BlockId, hidden: bool) -> bool {
        let Some(block) = self.block_mut(id) else { return false };
        if !matches!(block.kind, BlockKind::Step { .. }) || block.style.hide_picture == hidden {
            return false;
        }
        block.style.hide_picture = hidden;
        true
    }

    /// Leave one line of a step block's parts box out of the page, or put
    /// it back: the line of this part in this colour, which is every part
    /// of the step that is one. Nothing changes in the model. Hiding names
    /// each of the line's parts, so that a part taken out of the step does
    /// not bring the line back with the others still in it.
    pub fn set_tile_hidden(&mut self, model: &Model, id: BlockId, part: litor_model::PartId, color: u16, hidden: bool) -> bool {
        let Some(BlockKind::Step { step }) = self.pages.iter().find_map(|p| p.block(id)).map(|b| b.kind.clone()) else { return false };
        let members = Boxes::new(self, model).line_members(step, part, color);
        let Some(block) = self.block_mut(id) else { return false };
        let before = block.style.hidden_parts.clone();
        block.style.hidden_parts.retain(|p| !members.contains(p));
        if hidden {
            block.style.hidden_parts.extend(members);
            block.style.hidden_parts.sort();
        }
        block.style.hidden_parts != before
    }

    /// A step block put back as the layout makes it: every piece where it
    /// goes, and the number, the parts box, its lines and the picture all
    /// shown. `false` when it already was.
    pub fn reset_step_block(&mut self, id: BlockId) -> bool {
        let Some(block) = self.block_mut(id) else { return false };
        if !matches!(block.kind, BlockKind::Step { .. }) {
            return false;
        }
        let before = block.style.clone();
        block.style.pieces = Pieces::default();
        block.style.show_all();
        block.style != before
    }

    /// Whether anything on a page was put there by hand: a colour, a piece
    /// moved or left off, a step block or a frame not where its template puts it. What
    /// "Reset to auto layout" would change.
    ///
    /// Cheap enough to ask every frame: it compares rectangles, and cuts
    /// nothing.
    pub fn page_is_hand_made(&self, page: PageId) -> bool {
        let Some(p) = self.page(page) else { return false };
        let by_hand = |b: &super::PageBlock| {
            !b.style.pieces.is_auto() || (matches!(b.kind, BlockKind::Step { .. }) && b.style.hides_anything())
        };
        if p.background.is_some() || p.blocks.iter().any(by_hand) {
            return true;
        }
        let near = |a: RectMm, b: RectMm| {
            (a.x - b.x).abs() < 0.2 && (a.y - b.y).abs() < 0.2 && (a.w - b.w).abs() < 0.2 && (a.h - b.h).abs() < 0.2
        };
        match p.layout {
            PageLayout::Steps { .. } => {
                let rects: Vec<RectMm> = p
                    .blocks
                    .iter()
                    .filter(|b| matches!(b.kind, BlockKind::Step { .. } | BlockKind::SubBuild { .. }))
                    .map(|b| b.rect)
                    .collect();
                // Where some grid puts them, in order, is where a template did.
                !rects.is_empty()
                    && !PageGrid::all().into_iter().any(|g| {
                        let cells = g.cells(&self.preset);
                        rects.len() <= cells.len() && rects.iter().zip(&cells).all(|(r, c)| near(*r, *c))
                    })
            }
            PageLayout::Cover | PageLayout::PartsList => {
                self.front_plan(p.layout, &p.blocks).into_iter().any(|(at, rect)| !near(p.blocks[at].rect, rect))
            }
            PageLayout::Blank => false,
        }
    }

    /// Where the first block of each kind on a cover or a parts page goes,
    /// by its place in the page's blocks.
    fn front_plan(&self, layout: PageLayout, blocks: &[super::PageBlock]) -> Vec<(usize, RectMm)> {
        let (first, second) = match layout {
            PageLayout::Cover => self.cover_rects(),
            PageLayout::PartsList => self.parts_rects(),
            _ => return Vec::new(),
        };
        let mut plan = Vec::new();
        let (mut words, mut other) = (false, false);
        for (at, block) in blocks.iter().enumerate() {
            match (&block.kind, layout) {
                (BlockKind::Text { .. }, _) if !words => {
                    words = true;
                    plan.push((at, first));
                }
                (BlockKind::Image { step: None }, PageLayout::Cover) | (BlockKind::PartsList { step: None, .. }, PageLayout::PartsList)
                    if !other =>
                {
                    other = true;
                    plan.push((at, second));
                }
                _ => {}
            }
        }
        plan
    }

    /// Put a page back as the layout made it: its colour gone, every
    /// piece of every step block where it goes and shown, the step blocks and frames
    /// in their template's cells and each turn sign at its step's corner,
    /// the cover's and the parts page's blocks in their places. What the
    /// builder added — text, pictures, arrows, boxes — stays as it is. A
    /// page that was already so is left untouched, and `false` says so.
    pub fn reset_page(&mut self, model: &Model, page: PageId) -> bool {
        let Some(index) = self.pages.iter().position(|p| p.id == page) else { return false };
        let before = self.pages[index].clone();
        self.pages[index].background = None;
        for block in &mut self.pages[index].blocks {
            block.style.pieces = Pieces::default();
            if matches!(block.kind, BlockKind::Step { .. }) {
                block.style.show_all();
            }
        }
        let layout = self.pages[index].layout;
        match layout {
            PageLayout::Steps { template: own, .. } => self.reset_step_cells(model, index, own),
            PageLayout::Cover | PageLayout::PartsList => {
                let plan = self.front_plan(layout, &self.pages[index].blocks);
                for (at, rect) in plan {
                    self.pages[index].blocks[at].rect = rect;
                }
            }
            PageLayout::Blank => {}
        }
        self.pages[index] != before
    }

    /// Step blocks and sub-build frames of one page into their cells, and
    /// its turn signs to their corners.
    fn reset_step_cells(&mut self, model: &Model, index: usize, own: Option<Template>) {
        let cells: Vec<(usize, Cell)> = self.pages[index]
            .blocks
            .iter()
            .enumerate()
            .filter_map(|(at, b)| match &b.kind {
                BlockKind::Step { step } => Some((at, Cell::Step(*step))),
                BlockKind::SubBuild { steps, copies, placed, first } => {
                    Some((at, Cell::Sub { steps: steps.clone(), copies: copies.clone(), placed: *placed, first: *first }))
                }
                _ => None,
            })
            .collect();
        if cells.is_empty() {
            return;
        }
        let rects = {
            let only: Vec<Cell> = cells.iter().map(|(_, c)| c.clone()).collect();
            let fit = grid::Fit::new(model, Boxes::new(self, model));
            let styles: HashMap<StepId, BlockStyle> = self.pages[index]
                .blocks
                .iter()
                .filter_map(|b| match b.kind {
                    BlockKind::Step { step } => Some((step, b.style.clone())),
                    _ => None,
                })
                .collect();
            let style_of = |cell: &Cell| match cell {
                Cell::Step(step) => styles.get(step).cloned().unwrap_or_default(),
                Cell::Sub { .. } => BlockStyle::default(),
            };
            let (mut picked, _) = grid::next_page(own.unwrap_or(self.template), &self.preset, &only, &fit, &style_of);
            if picked.capacity() < cells.len() {
                // The page holds more than its grid does, as one the builder
                // filled by hand: the smallest grid that holds them all.
                picked = Template::auto_choices(&self.preset)
                    .into_iter()
                    .find(|g| g.capacity() >= cells.len())
                    .unwrap_or_else(|| PageGrid::new(1, cells.len().min(usize::from(grid::GRID_MAX)) as u8));
            }
            picked.cells(&self.preset)
        };
        for ((at, _), rect) in cells.iter().zip(rects) {
            self.pages[index].blocks[*at].rect = rect;
        }
        // Each sign to its step block's corner.
        let numbers = self.numbers(model);
        let boxes = Boxes::new(self, model);
        let mut corners: Vec<(usize, RectMm)> = Vec::new();
        for (at, block) in self.pages[index].blocks.iter().enumerate() {
            let BlockKind::Turn { step, .. } = block.kind else { continue };
            let Some(host) = self.pages[index].blocks.iter().find(|b| b.kind == BlockKind::Step { step }) else { continue };
            let number = numbers.main.get(&step).copied().unwrap_or(1);
            corners.push((at, turns::sign_rect(host.rect, &host.style, number, boxes.block_tiles(step, &host.style).len())));
        }
        for (at, rect) in corners {
            self.pages[index].blocks[at].rect = rect;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instructions::{create_from_steps, PagePreset, PageOrientation, PageSize};
    use litor_model::{Model, Orientation, PartId, PartInstance, Pos, StepId};

    fn model(steps: usize) -> Model {
        let mut m = Model::new();
        for s in 0..steps {
            let step = if s == 0 { StepId::FIRST } else { m.add_step(format!("Step {}", s + 1)) };
            for p in 0..3 {
                let id = m.allocate_id();
                m.insert(PartInstance::on_grid(
                    id,
                    PartId((p % 3) as u16),
                    4,
                    Pos::from_cells(s as i32 * 4, p * 2, 0),
                    Orientation::IDENTITY,
                    step,
                ));
            }
        }
        m
    }

    fn first_step_block(doc: &InstructionDocument) -> (PageId, BlockId) {
        doc.pages
            .iter()
            .find_map(|p| p.blocks.iter().find(|b| matches!(b.kind, BlockKind::Step { .. })).map(|b| (p.id, b.id)))
            .expect("a step block")
    }

    #[test]
    fn a_moved_piece_is_where_the_layout_puts_it_and_is_a_share_of_its_block() {
        let m = model(4);
        let mut doc = create_from_steps(&m, Template::TwoPerPage);
        let (_, id) = first_step_block(&doc);
        let block = doc.pages.iter().flat_map(|p| &p.blocks).find(|b| b.id == id).unwrap().clone();
        let auto = layout::step_layout(block.rect, &block.style, 1, 3);
        // Number moved to the block's foot, picture shrunk to its top half.
        let number = RectMm::new(block.rect.x + 5.0, block.rect.y + block.rect.h - 20.0, 12.0, 13.0);
        let picture = RectMm::new(block.rect.x, block.rect.y, block.rect.w, block.rect.h / 2.0);
        assert!(doc.set_piece(id, Piece::Number, Some(number)));
        assert!(doc.set_piece(id, Piece::Picture, Some(picture)));
        let block = doc.pages.iter().flat_map(|p| &p.blocks).find(|b| b.id == id).unwrap().clone();
        let laid = layout::step_layout(block.rect, &block.style, 1, 3);
        let n = laid.number.expect("the number stays shown");
        assert!((n.x - number.x).abs() < 1e-3 && (n.y - number.y).abs() < 1e-3, "{n:?}");
        assert!((laid.picture.h - picture.h).abs() < 1e-3, "{:?}", laid.picture);
        assert_eq!(laid.callout, auto.callout, "what was not moved stays");
        // Resizing the block carries its pieces with it, as shares.
        let big = RectMm { w: block.rect.w * 1.5, h: block.rect.h * 1.5, ..block.rect };
        let carried = layout::step_layout(big, &block.style, 1, 3);
        assert!((carried.picture.h - picture.h * 1.5).abs() < 1e-2, "{:?}", carried.picture);
        // Back to automatic.
        assert!(doc.clear_pieces(id));
        let block = doc.pages.iter().flat_map(|p| &p.blocks).find(|b| b.id == id).unwrap().clone();
        assert_eq!(layout::step_layout(block.rect, &block.style, 1, 3), auto);
        assert!(!doc.clear_pieces(id), "nothing left to clear");
    }

    #[test]
    fn the_checks_read_what_was_arranged_as_the_pages_do() {
        let m = model(2);
        let mut doc = create_from_steps(&m, Template::OnePerPage);
        assert!(doc.layout_lint(&m, &crate::instructions::lint::Approx).is_empty());
        let (page, id) = first_step_block(&doc);
        let rect = doc.page(page).unwrap().block(id).unwrap().rect;
        // A parts box squeezed to one tile's room holds one of the step's three.
        doc.set_piece(id, Piece::Parts, Some(RectMm::new(rect.x, rect.y + 20.0, 20.0, 20.0)));
        let found = doc.layout_lint(&m, &crate::instructions::lint::Approx);
        assert!(found.iter().any(|f| f.title.contains("shows 1 of its")), "{found:?}");
        // Put back, the finding goes.
        assert!(doc.clear_pieces(id));
        assert!(doc.layout_lint(&m, &crate::instructions::lint::Approx).is_empty());
    }

    #[test]
    fn a_piece_never_leaves_its_block_nor_gets_smaller_than_a_sliver() {
        let block = RectMm::new(10.0, 10.0, 100.0, 80.0);
        let share = layout::share_of(block, RectMm::new(-50.0, 500.0, 900.0, 0.1));
        let back = layout::share_rect(block, share);
        assert!(back.x >= block.x && back.y >= block.y);
        assert!(back.x + back.w <= block.x + block.w + 1e-3 && back.y + back.h <= block.y + block.h + 1e-3, "{back:?}");
        assert!(back.h >= layout::MIN_PIECE_MM - 1e-3, "{back:?}");
    }

    #[test]
    fn a_parts_box_put_down_small_shows_only_the_tiles_it_holds() {
        let style = BlockStyle {
            pieces: Pieces { parts: Some([0.0, 0.0, 0.3, 0.2]), ..Pieces::default() },
            ..BlockStyle::default()
        };
        let rect = RectMm::new(0.0, 0.0, 120.0, 100.0);
        let laid = layout::step_layout(rect, &style, 1, 30);
        assert!(laid.shown < 30 && laid.shown >= 1, "{}", laid.shown);
        let boxed = laid.callout.unwrap();
        assert!((boxed.w - 36.0).abs() < 1e-3 && (boxed.h - 20.0).abs() < 1e-3, "{boxed:?}");
    }

    #[test]
    fn only_things_that_are_not_steps_move_up_and_down_the_stack() {
        let m = model(2);
        let mut doc = create_from_steps(&m, Template::OnePerPage);
        let (page, step_block) = first_step_block(&doc);
        let a = doc.add_block(page, BlockKind::Text { text: "a".into() }, RectMm::new(1.0, 1.0, 20.0, 10.0)).unwrap();
        let b = doc.add_block(page, BlockKind::Shape, RectMm::new(1.0, 1.0, 20.0, 10.0)).unwrap();
        let order = |doc: &InstructionDocument| doc.page(page).unwrap().blocks.iter().map(|b| b.id).collect::<Vec<_>>();
        assert!(!doc.reorder_block(step_block, Order::Front), "a step block keeps its place");
        assert!(!doc.can_reorder(step_block, Order::Back));
        assert_eq!(order(&doc).last(), Some(&b));
        assert!(doc.reorder_block(b, Order::Backward));
        assert_eq!(order(&doc)[order(&doc).len() - 2..], [b, a]);
        assert!(doc.reorder_block(b, Order::Back));
        assert_eq!(order(&doc)[0], b, "under the step block too");
        assert!(!doc.reorder_block(b, Order::Back), "already at the back");
        assert!(!doc.can_reorder(b, Order::Backward));
        assert!(doc.reorder_block(b, Order::Front));
        assert_eq!(order(&doc).last(), Some(&b));
        assert!(!doc.can_reorder(b, Order::Front));
    }

    #[test]
    fn a_page_colour_is_the_pages_and_survives_cutting_the_pages_again() {
        let m = model(6);
        let mut doc = create_from_steps(&m, Template::TwoPerPage);
        let (page, _) = first_step_block(&doc);
        assert!(doc.set_page_background(page, Some([250, 244, 224])));
        assert!(!doc.set_page_background(page, Some([250, 244, 224])), "no change, no edit");
        let first = doc.page(page).unwrap().steps().next().unwrap();
        doc.relayout(&m, Template::ThreePerPage);
        let at = doc.page_of_step(first).unwrap();
        assert_eq!(doc.pages[at].background, Some([250, 244, 224]));
        assert_eq!(doc.pages.iter().filter(|p| p.background.is_some()).count(), 1);
        assert!(doc.set_all_backgrounds(Some([222, 236, 250])));
        assert!(doc.pages.iter().all(|p| p.background == Some([222, 236, 250])));
        assert!(doc.set_all_backgrounds(None));
        assert!(doc.pages.iter().all(|p| p.background.is_none()));
    }

    #[test]
    fn a_grid_adds_lines_from_the_margin_and_none_adds_nothing() {
        let m = model(2);
        let mut doc = create_from_steps(&m, Template::OnePerPage);
        let (page, _) = first_step_block(&doc);
        let plain = doc.snap_lines(page, None);
        doc.set_snap_grid(Some(5.0));
        let gridded = doc.snap_lines(page, None);
        assert!(gridded.xs.len() > plain.xs.len() + 30, "{} against {}", gridded.xs.len(), plain.xs.len());
        let safe = doc.safe_area();
        assert!(gridded.xs.iter().any(|x| (x - (safe.x + 25.0)).abs() < 1e-3), "five-millimetre steps from the margin");
        doc.set_snap_grid(Some(0.1));
        assert_eq!(doc.snap_grid_mm, None, "too fine to be a grid");
        doc.set_snap_grid(None);
        assert_eq!(doc.snap_lines(page, None), plain);
    }

    #[test]
    fn reset_puts_a_hand_made_page_back_as_the_template_cut_it() {
        let m = model(4);
        let mut doc = create_from_steps(&m, Template::TwoPerPage);
        let (page, id) = first_step_block(&doc);
        let cut = doc.page(page).unwrap().clone();
        assert!(!doc.reset_page(&m, page), "a page nobody touched has nothing to reset");
        assert!(!doc.page_is_hand_made(page));
        // Colour, a moved block, a moved piece, and something the builder added.
        doc.set_page_background(page, Some([236, 237, 240]));
        doc.place_block(id, RectMm::new(30.0, 30.0, 70.0, 60.0));
        doc.set_piece(id, Piece::Number, Some(RectMm::new(40.0, 70.0, 12.0, 13.0)));
        let note = doc.add_block(page, BlockKind::Text { text: "mine".into() }, RectMm::new(5.0, 5.0, 40.0, 8.0)).unwrap();
        assert!(doc.page_is_hand_made(page));
        assert!(doc.reset_page(&m, page));
        let page_now = doc.page(page).unwrap();
        assert_eq!(page_now.background, None);
        let step_blocks = |p: &crate::instructions::InstructionPage| {
            p.blocks.iter().filter(|b| matches!(b.kind, BlockKind::Step { .. })).cloned().collect::<Vec<_>>()
        };
        assert_eq!(step_blocks(page_now), step_blocks(&cut), "the step blocks are as the template cut them");
        assert!(page_now.block(note).is_some(), "what the builder added stays");
        assert!(!doc.reset_page(&m, page), "and a second reset changes nothing");
    }

    #[test]
    fn reset_works_on_the_cover_and_the_parts_page_and_a_portrait_sheet() {
        let m = model(3);
        let mut doc = create_from_steps(&m, Template::OnePerPage);
        let preset = PagePreset { size: PageSize::Legal, orientation: PageOrientation::Portrait, ..PagePreset::default() };
        doc.set_preset(&m, preset);
        let cover = doc.pages.iter().find(|p| p.layout == PageLayout::Cover).unwrap().id;
        let made = doc.page(cover).unwrap().clone();
        let image = made.blocks.iter().find(|b| matches!(b.kind, BlockKind::Image { .. })).unwrap().id;
        doc.place_block(image, RectMm::new(50.0, 50.0, 30.0, 30.0));
        assert!(doc.reset_page(&m, cover));
        let (title, picture) = doc.cover_rects();
        let rects: Vec<RectMm> = doc.page(cover).unwrap().blocks.iter().map(|b| b.rect).collect();
        assert_eq!(rects, vec![title, picture], "the cover's blocks are where a new cover puts them");
        let parts = doc.pages.iter().find(|p| p.layout == PageLayout::PartsList).unwrap().id;
        doc.set_page_background(parts, Some([255, 247, 205]));
        assert!(doc.reset_page(&m, parts));
        let (heading, list) = doc.parts_rects();
        let rects: Vec<RectMm> = doc.page(parts).unwrap().blocks.iter().map(|b| b.rect).collect();
        assert_eq!(rects, vec![heading, list]);
        assert_eq!(doc.page(parts).unwrap().background, None);
    }

    /// The tiles a block's parts box shows, as the page asks for them.
    fn tiles_of(doc: &InstructionDocument, m: &Model, id: BlockId) -> usize {
        let block = doc.pages.iter().flat_map(|p| &p.blocks).find(|b| b.id == id).unwrap();
        doc.block_tiles(m, block.kind.step().unwrap(), &block.style).len()
    }

    fn style_of(doc: &InstructionDocument, id: BlockId) -> BlockStyle {
        doc.pages.iter().flat_map(|p| &p.blocks).find(|b| b.id == id).unwrap().style.clone()
    }

    #[test]
    fn a_picture_left_off_leaves_the_rest_of_the_step_where_it_was() {
        let m = model(2);
        let mut doc = create_from_steps(&m, Template::OnePerPage);
        let (page, id) = first_step_block(&doc);
        let rect = doc.pages.iter().flat_map(|p| &p.blocks).find(|b| b.id == id).unwrap().rect;
        let shown = layout::step_layout(rect, &style_of(&doc, id), 1, 3);
        assert!(shown.picture_shown);
        assert!(doc.set_picture_hidden(id, true));
        assert!(!doc.set_picture_hidden(id, true), "nothing to change");
        let hidden = layout::step_layout(rect, &style_of(&doc, id), 1, 3);
        assert!(!hidden.picture_shown);
        assert_eq!((hidden.number, hidden.callout, hidden.picture), (shown.number, shown.callout, shown.picture), "only the drawing goes");
        // A picture that is not drawn is not lifted either.
        let block = doc.pages.iter().flat_map(|p| &p.blocks).find(|b| b.id == id).unwrap().clone();
        let mut lifting = doc.clone();
        lifting.styles.lift_new = true;
        assert!(!lifting.lifts(&block));
        assert!(doc.set_picture_hidden(id, false));
        assert_eq!(style_of(&doc, id), BlockStyle::default(), "back to the default, so nothing is written");
        // Only a step block has one.
        let note = doc.add_block(page, BlockKind::Shape, RectMm::new(1.0, 1.0, 9.0, 9.0)).unwrap();
        assert!(!doc.set_picture_hidden(note, true));
    }

    #[test]
    fn a_part_left_out_of_a_box_is_out_of_that_step_only_and_the_model_is_untouched() {
        let m = model(2);
        let mut doc = create_from_steps(&m, Template::OnePerPage);
        let (_, id) = first_step_block(&doc);
        let step = doc.pages.iter().flat_map(|p| &p.blocks).find(|b| b.id == id).unwrap().kind.step().unwrap();
        let before: Vec<_> = m.iter().map(|i| (i.id, i.part, i.color, i.step)).collect();
        assert_eq!(tiles_of(&doc, &m, id), 3);
        let first = doc.step_tiles(&m, step).lines[0];
        assert!(doc.set_tile_hidden(&m, id, first.part, first.color, true));
        assert!(!doc.set_tile_hidden(&m, id, first.part, first.color, true), "already out");
        assert_eq!(tiles_of(&doc, &m, id), 2);
        assert!(!doc.block_tiles(&m, step, &style_of(&doc, id)).lines.contains(&first));
        assert_eq!(doc.step_tiles(&m, step).lines.len(), 3, "the step still adds it");
        assert_eq!(m.iter().map(|i| (i.id, i.part, i.color, i.step)).collect::<Vec<_>>(), before, "the model is as it was");
        // The box lays out for the tiles it shows.
        let rect = doc.pages.iter().flat_map(|p| &p.blocks).find(|b| b.id == id).unwrap().rect;
        let laid = layout::step_layout(rect, &style_of(&doc, id), 1, tiles_of(&doc, &m, id));
        assert_eq!(laid.shown, 2);
        // The other step has the same three parts and keeps them all.
        let (other, other_step) = doc
            .pages
            .iter()
            .flat_map(|p| &p.blocks)
            .find_map(|b| match b.kind {
                BlockKind::Step { step: s } if s != step => Some((b.id, s)),
                _ => None,
            })
            .unwrap();
        assert_eq!(tiles_of(&doc, &m, other), 3);
        assert_eq!(doc.block_tiles(&m, other_step, &style_of(&doc, other)).lines.len(), 3);
        // What the pages print adds up to what is shown.
        let printed: usize = doc.printed_lists(&m).iter().map(|(l, _)| l.len()).sum();
        assert_eq!(printed, 3 + 2, "the second step's three, the first's two");
        // Put back.
        assert!(doc.set_tile_hidden(&m, id, first.part, first.color, false));
        assert_eq!(style_of(&doc, id), BlockStyle::default());
        assert_eq!(tiles_of(&doc, &m, id), 3);
    }

    #[test]
    fn a_line_left_out_stays_out_when_one_of_its_parts_goes() {
        // Two parts of one kind in a step make one line of "2x"; taking one
        // out of the model does not bring the line back.
        let mut m = Model::new();
        let mut ids = Vec::new();
        for i in 0..2 {
            let id = m.allocate_id();
            ids.push(id);
            m.insert(PartInstance::on_grid(id, PartId(7), 4, Pos::from_cells(i * 3, 0, 0), Orientation::IDENTITY, StepId::FIRST));
        }
        let mut doc = create_from_steps(&m, Template::OnePerPage);
        let (_, id) = first_step_block(&doc);
        let line = doc.step_tiles(&m, StepId::FIRST).lines[0];
        assert_eq!(line.count, 2);
        assert!(doc.set_tile_hidden(&m, id, line.part, line.color, true));
        assert_eq!(style_of(&doc, id).hidden_parts.len(), 2);
        m.remove(ids[0]);
        assert_eq!(doc.step_tiles(&m, StepId::FIRST).lines[0].count, 1);
        assert_eq!(tiles_of(&doc, &m, id), 0, "the line is still left out");
    }

    #[test]
    fn back_to_automatic_shows_what_was_left_off_one_block_and_the_whole_page() {
        let m = model(4);
        let mut doc = create_from_steps(&m, Template::TwoPerPage);
        let (page, id) = first_step_block(&doc);
        assert!(!doc.page_is_hand_made(page));
        assert!(!doc.reset_step_block(id), "nothing to reset");
        let line = doc.step_tiles(&m, doc.page(page).unwrap().steps().next().unwrap()).lines[0];
        doc.block_mut(id).unwrap().style.show_number = false;
        doc.set_picture_hidden(id, true);
        doc.set_tile_hidden(&m, id, line.part, line.color, true);
        doc.set_piece(id, Piece::Parts, Some(RectMm::new(40.0, 40.0, 40.0, 30.0)));
        assert!(doc.page_is_hand_made(page), "a page with something left off was arranged by hand");
        assert!(doc.reset_step_block(id));
        assert_eq!(style_of(&doc, id), BlockStyle::default());
        assert!(!doc.page_is_hand_made(page));
        // And the page's own reset does the same to every step block on it.
        doc.set_picture_hidden(id, true);
        doc.block_mut(id).unwrap().style.show_parts = false;
        assert!(doc.page_is_hand_made(page));
        assert!(doc.reset_page(&m, page));
        assert!(doc.pages.iter().flat_map(|p| &p.blocks).all(|b| !b.style.hides_anything()));
        assert!(!doc.page_is_hand_made(page));
    }
}
