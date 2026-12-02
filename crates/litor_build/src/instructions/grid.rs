//! Rows × columns: how a step page is cut into cells, and how Auto chooses.
//!
//! The three first templates follow the sheet's shape — side by side on a
//! landscape sheet, one over another on a portrait one — and are a grid of
//! one row or one column. A [`PageGrid`] is any rows × columns from 1 × 1 to
//! 4 × 4, read left to right and down, as a printed manual is.
//!
//! **Auto** cuts page by page. For the steps still to come it tries a few
//! grids, fewest cells first, and keeps the one that holds the most of them
//! — a step being held when its parts box shows every part and its picture
//! is big enough for what the step adds ([`picture_need_mm`]). Of grids
//! holding as many, the one with the fewest cells wins, so its cells are the
//! largest. Many small steps share a sheet; a big one gets one to itself.

use std::collections::HashMap;

use litor_model::{Model, StepId, SubmodelId};
use serde::{Deserialize, Serialize};

use super::subbuild::Boxes;
use super::{layout, BlockStyle, Cell, PageOrientation, PagePreset, RectMm, Template, GAP_MM};

/// Rows and columns of step cells on a sheet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PageGrid {
    pub rows: u8,
    pub columns: u8,
}

/// The most rows, and the most columns, a grid has.
pub const GRID_MAX: u8 = 4;

/// The most cells Auto puts on a page.
pub const AUTO_MOST: usize = 6;

impl PageGrid {
    /// A grid, each side held to 1 to [`GRID_MAX`].
    pub fn new(rows: u8, columns: u8) -> Self {
        Self { rows: rows.clamp(1, GRID_MAX), columns: columns.clamp(1, GRID_MAX) }
    }

    /// Every grid offered, a row of the chooser at a time: 1 × 1 to 4 × 4.
    pub fn all() -> Vec<Self> {
        (1..=GRID_MAX).flat_map(|r| (1..=GRID_MAX).map(move |c| Self::new(r, c))).collect()
    }

    /// How many steps it holds.
    pub fn capacity(self) -> usize {
        usize::from(self.rows.max(1)) * usize::from(self.columns.max(1))
    }

    /// Its cells on a sheet, left to right and down, with the step blocks'
    /// gap between them.
    pub fn cells(self, preset: &PagePreset) -> Vec<RectMm> {
        let c = preset.content();
        let (rows, columns) = (f32::from(self.rows.max(1)), f32::from(self.columns.max(1)));
        let w = (c.w - GAP_MM * (columns - 1.0)) / columns;
        let h = (c.h - GAP_MM * (rows - 1.0)) / rows;
        (0..self.capacity())
            .map(|i| {
                let (col, row) = ((i % usize::from(self.columns.max(1))) as f32, (i / usize::from(self.columns.max(1))) as f32);
                RectMm::new(c.x + (w + GAP_MM) * col, c.y + (h + GAP_MM) * row, w, h)
            })
            .collect()
    }
}

impl Template {
    /// The grid a page cut this way has on this paper; `None` for Auto,
    /// which chooses page by page.
    pub fn grid(self, preset: &PagePreset) -> Option<PageGrid> {
        let along = |n: u8| match preset.orientation {
            PageOrientation::Landscape => PageGrid::new(1, n),
            PageOrientation::Portrait => PageGrid::new(n, 1),
        };
        match self {
            Self::OnePerPage => Some(PageGrid::new(1, 1)),
            Self::TwoPerPage => Some(along(2)),
            Self::ThreePerPage => Some(along(3)),
            Self::Grid(g) => Some(g),
            Self::Auto => None,
        }
    }

    /// The grids Auto chooses among on this paper, fewest cells first: one
    /// step, two and three along the sheet, two by two, and six.
    pub fn auto_choices(preset: &PagePreset) -> [PageGrid; 5] {
        match preset.orientation {
            PageOrientation::Landscape => {
                [PageGrid::new(1, 1), PageGrid::new(1, 2), PageGrid::new(1, 3), PageGrid::new(2, 2), PageGrid::new(2, 3)]
            }
            PageOrientation::Portrait => {
                [PageGrid::new(1, 1), PageGrid::new(2, 1), PageGrid::new(3, 1), PageGrid::new(2, 2), PageGrid::new(3, 2)]
            }
        }
    }
}

/// The shorter side, in millimetres, a step's picture wants for the parts
/// it adds to be made out: 45 mm for one part, 3 mm more for each one after,
/// up to 110 mm — about what a step of twenty parts has on a half sheet.
pub fn picture_need_mm(parts: usize) -> f32 {
    (42.0 + 3.0 * parts as f32).clamp(45.0, 110.0)
}

/// What Auto needs to know of each step to tell whether it fits a cell:
/// its tiles, its parts and the digits of its number.
pub(super) struct Fit<'m> {
    boxes: Boxes<'m>,
    tiles: HashMap<StepId, usize>,
    parts: HashMap<StepId, usize>,
    numbers: HashMap<StepId, usize>,
}

impl<'m> Fit<'m> {
    pub(super) fn new(model: &'m Model, boxes: Boxes<'m>) -> Self {
        let mut parts: HashMap<StepId, usize> = HashMap::new();
        for inst in model.iter() {
            *parts.entry(inst.step).or_default() += 1;
        }
        let tiles = parts.keys().map(|s| (*s, boxes.step_tiles(*s).len())).collect();
        Self { boxes, tiles, parts, numbers: super::printed_numbers(model) }
    }

    /// Whether a cell's content shows whole in a rectangle: every part in
    /// its box and, for a step, a picture big enough for what it adds.
    fn holds(&self, cell: &Cell, rect: RectMm, style: &BlockStyle) -> bool {
        match cell {
            Cell::Step(step) => {
                let tiles = if style.hidden_parts.is_empty() {
                    self.tiles.get(step).copied().unwrap_or(0)
                } else {
                    self.boxes.block_tiles(*step, style).len()
                };
                let number = self.numbers.get(step).copied().unwrap_or(1);
                let laid = layout::step_layout(rect, style, number, tiles);
                let need = picture_need_mm(self.parts.get(step).copied().unwrap_or(0));
                (laid.shown >= tiles || !style.show_parts) && (!laid.picture_shown || laid.picture.w.min(laid.picture.h) >= need)
            }
            Cell::Sub { steps, copies, first, .. } => {
                let Some(copy) = copies.first().map(|c| SubmodelId(*c)) else { return true };
                let frame = layout::sub_build_layout(rect, steps.len());
                frame.panels.len() >= steps.len()
                    && steps.iter().zip(&frame.panels).enumerate().all(|(i, (step, panel))| {
                        let tiles = self.boxes.copy_lines(*step, copy).len();
                        let number = *first as usize + i;
                        let laid = layout::step_layout_sized(*panel, &BlockStyle::default(), number, tiles, layout::SUB_NUMBER_MM);
                        laid.shown >= tiles
                    })
            }
        }
    }
}

/// How the next page is cut from `cells`: its grid, and how many of them it
/// takes. A fixed template takes as many as its grid holds; Auto takes the
/// most it can show whole ([`Fit`]), and never fewer than one.
pub(super) fn next_page(
    template: Template,
    preset: &PagePreset,
    cells: &[Cell],
    fit: &Fit<'_>,
    styles: &dyn Fn(&Cell) -> BlockStyle,
) -> (PageGrid, usize) {
    if let Some(grid) = template.grid(preset) {
        return (grid, grid.capacity().min(cells.len()).max(1));
    }
    let mut best: Option<(PageGrid, usize)> = None;
    for grid in Template::auto_choices(preset) {
        let rects = grid.cells(preset);
        let held = cells.iter().zip(&rects).take_while(|(cell, rect)| fit.holds(cell, **rect, &styles(cell))).count();
        if best.is_none_or(|(_, n)| held > n) {
            best = Some((grid, held));
        }
    }
    match best {
        Some((grid, n)) if n > 0 => (grid, n),
        // Nothing shows whole anywhere: a sheet to itself is the most room.
        _ => (PageGrid::new(1, 1), 1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instructions::{create_from_steps_on, lint::Approx, PageLayout};
    use litor_model::{Orientation, PartId, PartInstance, Pos};

    /// Steps adding these many parts each, a part apiece of a few kinds.
    fn model(sizes: &[usize]) -> Model {
        let mut m = Model::new();
        for (s, n) in sizes.iter().enumerate() {
            let step = if s == 0 { StepId::FIRST } else { m.add_step(format!("Step {}", s + 1)) };
            for p in 0..*n {
                let id = m.allocate_id();
                m.insert(PartInstance::on_grid(
                    id,
                    PartId((p % 4) as u16),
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
    fn a_grid_fills_the_content_area_left_to_right_and_down() {
        let preset = PagePreset::default();
        let c = preset.content();
        let cells = PageGrid::new(2, 3).cells(&preset);
        assert_eq!(cells.len(), 6);
        assert_eq!((cells[0].x, cells[0].y), (c.x, c.y));
        assert!(cells[1].x > cells[0].x && cells[1].y == cells[0].y, "the second is to the right");
        assert!(cells[3].y > cells[0].y && cells[3].x == cells[0].x, "the fourth starts the next row");
        let last = cells[5];
        assert!((last.x + last.w - (c.x + c.w)).abs() < 1e-3 && (last.y + last.h - (c.y + c.h)).abs() < 1e-3);
        assert_eq!(PageGrid::new(9, 0), PageGrid::new(4, 1), "held to 1 to 4");
        assert_eq!(PageGrid::all().len(), 16);
    }

    #[test]
    fn the_first_templates_are_the_grids_they_always_were() {
        for preset in PagePreset::choices() {
            for template in Template::ALL {
                let grid = template.grid(&preset).unwrap();
                let n = template.per_page();
                assert_eq!(grid.capacity(), n);
                let cells = grid.cells(&preset);
                let c = preset.content();
                for r in &cells {
                    match preset.orientation {
                        PageOrientation::Landscape => assert_eq!((r.y, r.h), (c.y, c.h)),
                        PageOrientation::Portrait => assert_eq!((r.x, r.w), (c.x, c.w)),
                    }
                }
            }
        }
    }

    #[test]
    fn a_grid_template_puts_rows_times_columns_on_a_page() {
        let m = model(&[2; 9]);
        let doc = create_from_steps_on(&m, Template::Grid(PageGrid::new(2, 2)), PagePreset::default());
        let pages: Vec<_> = doc.pages.iter().filter(|p| p.layout.is_steps()).collect();
        assert_eq!(pages.len(), 3, "nine steps, four to a page");
        assert!(matches!(pages[0].layout, PageLayout::Steps { per_page: 4, template: None }));
        let rects: Vec<RectMm> = pages[0].blocks.iter().map(|b| b.rect).collect();
        assert_eq!(rects, PageGrid::new(2, 2).cells(&doc.preset));
    }

    #[test]
    fn auto_puts_small_steps_together_and_gives_a_big_one_room() {
        let m = model(&[1, 1, 1, 1, 30, 1, 1]);
        for preset in PagePreset::choices() {
            let doc = create_from_steps_on(&m, Template::Auto, preset);
            let pages: Vec<_> = doc.pages.iter().filter(|p| p.layout.is_steps()).collect();
            let counts: Vec<usize> = pages.iter().map(|p| p.blocks.len()).collect();
            assert!(counts[0] >= 4, "{}: four one-part steps share a sheet: {counts:?}", preset.label());
            let big = m.steps()[4].id;
            let page = pages.iter().find(|p| p.steps().any(|s| s == big)).unwrap();
            let per_page = match page.layout {
                PageLayout::Steps { per_page, .. } => per_page,
                _ => 0,
            };
            assert!(per_page <= 2, "{}: the thirty-part step has room: {per_page}", preset.label());
            assert!(doc.layout_lint(&m, &Approx).is_empty(), "{}: {:?}", preset.label(), doc.layout_lint(&m, &Approx));
        }
    }

    #[test]
    fn a_page_of_its_own_template_keeps_it_through_a_relayout() {
        let m = model(&[2; 8]);
        let mut doc = create_from_steps_on(&m, Template::TwoPerPage, PagePreset::default());
        let second = doc.pages.iter().filter(|p| p.layout.is_steps()).nth(1).unwrap().id;
        let first_step = doc.page(second).unwrap().steps().next().unwrap();
        doc.set_page_template(&m, second, Some(Template::Grid(PageGrid::new(2, 2))));
        let page = &doc.pages[doc.page_of_step(first_step).unwrap()];
        assert_eq!(page.blocks.len(), 4, "the page holds four now");
        assert_eq!(page.steps().next(), Some(first_step), "and still starts at its step");
        // The document cut again: that page keeps its own way.
        doc.relayout(&m, Template::OnePerPage);
        let page = &doc.pages[doc.page_of_step(first_step).unwrap()];
        assert_eq!(page.steps().next(), Some(first_step));
        assert!(matches!(page.layout, PageLayout::Steps { per_page: 4, template: Some(Template::Grid(_)) }));
        let ones = doc.pages.iter().filter(|p| matches!(p.layout, PageLayout::Steps { per_page: 1, .. })).count();
        assert_eq!(ones, 4, "the other four steps a page each");
        // Back to the document's way.
        let id = doc.pages[doc.page_of_step(first_step).unwrap()].id;
        doc.set_page_template(&m, id, None);
        assert!(doc.pages.iter().all(|p| !p.layout.is_steps() || p.blocks.len() == 1));
    }
}
