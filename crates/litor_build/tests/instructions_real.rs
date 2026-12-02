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

#[test]
fn a_steps_tiles_carry_the_lengths_of_its_axles_and_beams() {
    use litor_model::{Model, Orientation, PartInstance, Pos, StepId};
    let shared = Catalog::shared();
    if !shared.has_ldraw() {
        litor_parts::skip::no_library();
        return;
    }
    let mut m = Model::new();
    let roof = m.add_step("Roof");
    for (i, (part, step)) in [("3705", StepId::FIRST), ("3705", StepId::FIRST), ("32524", StepId::FIRST), ("3001", StepId::FIRST), ("32278", roof)]
        .into_iter()
        .enumerate()
    {
        let id = m.allocate_id();
        let part = shared.find(part).unwrap();
        m.insert(PartInstance::on_grid(id, part, 4, Pos::from_cells(0, (i * 4) as i32, 0), Orientation::IDENTITY, step));
    }
    let doc = ins::create_from_steps(&m, Template::OnePerPage);
    let labels = |step| -> Vec<(String, Option<String>)> {
        doc.step_tiles(&m, step)
            .lines
            .iter()
            .map(|l| (shared.designation(l.part).to_owned(), l.length(shared).map(|n| n.label())))
            .collect()
    };
    let first = labels(StepId::FIRST);
    assert!(first.contains(&("3705".into(), Some("4".into()))), "{first:?}");
    assert!(first.contains(&("32524".into(), Some("7".into()))), "{first:?}");
    assert!(first.contains(&("3001".into(), None)), "{first:?}");
    assert_eq!(labels(roof), vec![("32278".into(), Some("15".into()))]);
    // The whole build's parts list labels them too.
    let all: Vec<_> = ins::parts_list(&m, None).iter().filter_map(|l| l.length(shared)).collect();
    assert_eq!(all.len(), 3, "the axles' line, the 7 and the 15");
}

#[test]
fn the_samples_manual_prints_lengths_and_a_ruler_with_nothing_blocking() {
    let shared = Catalog::shared();
    if !shared.has_ldraw() {
        litor_parts::skip::no_library();
        return;
    }
    // The sample carries parts of its own: its ids are its catalog's.
    let sample = litor_build::demo::sample(shared);
    let model = sample.workspace.model().clone();
    let shared = sample.catalog.as_ref().unwrap_or(shared);
    let mut doc = ins::create_from_steps(&model, Template::Auto);
    assert!(doc.styles.show_lengths, "on unless turned off");
    let lines: Vec<ins::PartsLine> = doc.printed_lists(&model).into_iter().flat_map(|(l, _)| l).collect();
    let labelled = lines.iter().filter(|l| l.length(shared).is_some()).count();
    println!("{labelled} of {} parts-box tiles carry a length", lines.len());
    // Voltron has its axles and bars: some tiles, and few (31 of 1559 when
    // this was written).
    assert!(labelled > 0 && labelled * 10 < lines.len(), "{labelled} of {}", lines.len());
    // A ruler on the parts list page, inside its margins.
    let page = doc.pages.iter().find(|p| p.layout == PageLayout::PartsList).map(|p| p.id).expect("a parts list page");
    let safe = doc.safe_area();
    let ruler = doc.add_ruler(page, [safe.x, safe.y], 16).expect("put down");
    let lint = doc.layout_lint(&model, &ins::lint::Approx);
    assert!(lint.iter().all(|f| !f.title.contains("ruler")), "{lint:?}");
    let blocking: Vec<_> = doc.checks(&model, true).into_iter().filter(|f| f.severity == Severity::Blocking).collect();
    assert!(blocking.is_empty(), "{blocking:?}");
    assert!(!doc.blocks_export(&model));
    // Exported as a PDF it is 100%; as PNG pages, a Look at by the ruler.
    let pages: Vec<usize> = (0..doc.pages.len()).collect();
    assert!(doc.ruler_scale_findings(&pages, Some(1.0)).is_empty());
    let png = doc.ruler_scale_findings(&pages, None);
    assert_eq!(png.len(), 1);
    assert_eq!(png[0].severity, Severity::LookAt);
    assert_eq!(png[0].target, Some(ins::Target::Block { page, block: ruler }));
}

#[test]
fn every_menu_sheet_and_a_custom_one_cut_the_samples_manual_with_every_step_once() {
    let Some(model) = sample() else { return };
    let mut sheets = PagePreset::menu();
    let mut custom = PagePreset { size: ins::PageSize::Custom, ..PagePreset::default() };
    custom.custom = ins::CustomSheet { width_mm: 6.0 * 25.4, height_mm: 9.0 * 25.4, unit: ins::SizeUnit::Inch };
    custom.set_margins(ins::Margins { top: 6.0, right: 9.0, bottom: 14.0, left: 11.0 });
    sheets.push(custom);
    for preset in sheets {
        let (w, h) = preset.dimensions_mm();
        for template in [Template::TwoPerPage, Template::Auto] {
            let doc = ins::create_from_steps_on(&model, template, preset);
            every_step_once(&doc, &model);
            let safe = ins::objects::safe_area(&preset);
            for block in doc.pages.iter().flat_map(|p| &p.blocks) {
                let r = block.rect;
                assert!(
                    r.x >= safe.x - 0.01 && r.y >= safe.y - 0.01 && r.x + r.w <= safe.x + safe.w + 0.01 && r.y + r.h <= safe.y + safe.h + 0.01,
                    "{} {template:?}: {r:?} outside {safe:?} on {w} x {h}",
                    preset.label()
                );
            }
            let blocking: Vec<_> = doc.checks(&model, true).into_iter().filter(|f| f.severity == Severity::Blocking).collect();
            assert!(blocking.is_empty(), "{}: {blocking:?}", preset.label());
        }
    }
}
