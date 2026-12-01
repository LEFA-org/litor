//! The shipped sample's manual cut in grids, by Auto, and with turn signs,
//! against the real library: every step on a page, nothing blocking, and
//! the layout lint quiet on A4 and Letter both ways up. Skips itself
//! without a library.

use litor_build::instructions::{self as ins, BlockKind, PageGrid, PageLayout, PagePreset, Severity, Template};
use litor_parts::Catalog;

fn sample() -> Option<litor_model::Model> {
    let shared = Catalog::shared();
    if !shared.has_ldraw() {
        litor_parts::skip::no_library();
        return None;
    }
    let sample = litor_build::demo::sample(shared);
    let model = sample.workspace.model().clone();
    (model.len() > 1000).then_some(model)
}

fn every_step_once(doc: &ins::InstructionDocument, model: &litor_model::Model) {
    let shown: std::collections::HashSet<_> = doc.pages.iter().flat_map(|p| p.steps().collect::<Vec<_>>()).collect();
    let adding: std::collections::HashSet<_> = model.iter().map(|i| i.step).collect();
    assert_eq!(shown, adding, "every step that adds parts is on a page");
}

#[test]
fn auto_cuts_the_samples_manual_cleanly_on_every_sheet() {
    let Some(model) = sample() else { return };
    for preset in PagePreset::choices() {
        let auto = ins::create_from_steps_on(&model, Template::Auto, preset);
        every_step_once(&auto, &model);
        let lint = auto.layout_lint(&model, &ins::lint::Approx);
        assert!(lint.is_empty(), "{}: {lint:?}", preset.label());
        let blocking: Vec<_> = auto.checks(&model, true).into_iter().filter(|f| f.severity == Severity::Blocking).collect();
        assert!(blocking.is_empty(), "{}: {blocking:?}", preset.label());
        // Small steps share a sheet: fewer pages than a step a page, and
        // some pages hold four or more.
        let one = ins::create_from_steps_on(&model, Template::OnePerPage, preset);        assert!(auto.pages.len() < one.pages.len(), "{}: {} pages against {}", preset.label(), auto.pages.len(), one.pages.len());
        let crowded = auto.pages.iter().filter(|p| matches!(p.layout, PageLayout::Steps { per_page, .. } if per_page >= 4)).count();
        assert!(crowded > 0, "{}", preset.label());
        // The same every time.
        assert_eq!(ins::create_from_steps_on(&model, Template::Auto, preset).pages, auto.pages);
    }
}

#[test]
fn a_grid_puts_rows_times_columns_on_each_sheet() {
    let Some(model) = sample() else { return };
    for preset in [PagePreset::default(), PagePreset { size: ins::PageSize::Letter, ..PagePreset::default() }] {
        let grid = PageGrid::new(2, 2);
        let doc = ins::create_from_steps_on(&model, Template::Grid(grid), preset);
        every_step_once(&doc, &model);
        let cells = grid.cells(&preset);
        for page in doc.pages.iter().filter(|p| p.layout.is_steps()) {
            assert!(page.blocks.len() <= 4);
            for (block, cell) in page.blocks.iter().zip(&cells) {
                assert_eq!(block.rect, *cell, "row by row, left to right");
            }
        }
        assert!(!doc.blocks_export(&model));
        // One page given a grid of its own keeps it when the rest is cut
        // again under Auto.
        let mut doc = ins::create_from_steps_on(&model, Template::TwoPerPage, preset);
        let page = doc.pages.iter().filter(|p| p.layout.is_steps()).nth(10).unwrap();
        let (id, first) = (page.id, page.steps().next().unwrap());
        assert!(doc.set_page_template(&model, id, Some(Template::Grid(PageGrid::new(1, 1)))));
        doc.relayout(&model, Template::Auto);
        let page = &doc.pages[doc.page_of_step(first).unwrap()];
        assert_eq!(page.steps().next(), Some(first));
        assert_eq!(page.layout, PageLayout::Steps { per_page: 1, template: Some(Template::Grid(PageGrid::new(1, 1))) });
        every_step_once(&doc, &model);
    }
}

#[test]
fn the_samples_turned_views_get_signs_that_survive_a_relayout() {
    let Some(mut model) = sample() else { return };
    // Three steps seen from behind, one of them from underneath too.
    // Steps printed as step blocks of their own, in page order: what the
    // views are compared along.
    let [yaw, pitch] = ins::turns::DEFAULT_VIEW;
    let plain = ins::create_from_steps(&model, Template::TwoPerPage);
    let steps: Vec<_> = plain.pages.iter().flat_map(|p| p.main_steps().collect::<Vec<_>>()).collect();
    for (at, view) in [(100, [yaw + 3.0, pitch]), (300, [yaw + 3.0, -0.5]), (500, [yaw - 1.5, pitch])] {
        model.set_step_camera(steps[at], Some([0.0, 0.0, 0.0, view[0], view[1], 600.0]));
    }
    for preset in PagePreset::choices() {
        let mut doc = ins::create_from_steps_on(&model, Template::TwoPerPage, preset);
        let signs = |doc: &ins::InstructionDocument| -> Vec<_> {
            doc.pages
                .iter()
                .flat_map(|p| &p.blocks)
                .filter_map(|b| match b.kind {
                    BlockKind::Turn { step, .. } => Some(step),
                    _ => None,
                })
                .collect()
        };
        // Into each turned view, and back out of it.
        let found = signs(&doc);
        for at in [100, 101, 300, 301, 500, 501] {
            assert!(found.contains(&steps[at]), "{}: step {at}", preset.label());
        }
        assert_eq!(found.len(), 6, "{}", preset.label());
        assert!(doc.layout_lint(&model, &ins::lint::Approx).is_empty(), "{}", preset.label());
        doc.relayout(&model, Template::Auto);
        assert_eq!(signs(&doc).len(), 6, "{}", preset.label());
        for step in signs(&doc) {
            let page = doc.page_of_step(step).expect("on a page");
            assert!(doc.pages[page].main_steps().any(|s| s == step), "a sign is on its step's page");
        }
        assert!(doc.layout_lint(&model, &ins::lint::Approx).is_empty(), "{}", preset.label());
    }
}
