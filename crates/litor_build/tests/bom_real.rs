//! The parts list of the shipped sample, against the real library: every
//! part counted once, every scope a subset of the whole, and the BrickLink
//! list honest about what it could not map. Skips itself without a library.

use litor_build::bom::{self, Origin, Scope};
use litor_parts::Catalog;
use litor_parts::availability::CrossReference;

#[test]
fn the_samples_list_counts_every_part_once() {
    let shared = Catalog::shared();
    if !shared.has_ldraw() {
        litor_parts::skip::no_library();
        return;
    }
    let sample = litor_build::demo::sample(shared);
    let catalog = sample.catalog.as_ref().unwrap_or(shared);
    let model = sample.workspace.model();
    assert!(model.len() > 1000, "the sample, not the tower: {}", sample.status);

    let all = bom::bom(model, catalog, &sample.missing, Scope::All, &[], None).expect("parts");
    assert_eq!(all.parts(), model.len() + sample.missing.len(), "every placed part and every placeholder");
    let placed: usize = all.lines.iter().filter(|l| l.origin != Origin::Missing).map(|l| l.qty as usize).sum();
    assert_eq!(placed, model.len());
    let missing: usize = all.lines.iter().filter(|l| l.origin == Origin::Missing).map(|l| l.qty as usize).sum();
    assert_eq!(missing, sample.missing.len(), "no placeholder is dropped");

    // One line per part and colour, nothing repeated, nothing with `.dat`.
    let mut keys: Vec<(&str, u16)> = all.lines.iter().map(|l| (l.part.as_str(), l.color)).collect();
    let n = keys.len();
    keys.dedup();
    assert_eq!(keys.len(), n);
    assert!(all.lines.iter().all(|l| !l.part.ends_with(".dat") && l.qty > 0 && !l.color_name.is_empty()));

    // The CSV has the header and a record per line.
    let csv = bom::to_csv(&all);
    assert_eq!(csv.matches("\r\n").count(), all.lines.len() + 1 + embedded_breaks(&all));

    // The wanted list: what maps, and what wants checking.
    let colors = CrossReference::installed();
    let list = bom::to_bricklink_xml(&all, colors);
    let well_formed = list.xml.matches("<ITEM>").count() == list.items && list.xml.matches("</ITEM>").count() == list.items;
    assert!(well_formed && list.xml.starts_with("<INVENTORY>") && list.xml.trim_end().ends_with("</INVENTORY>"));
    assert!(list.to_check <= list.items);
    assert!(list.parts_matched <= all.lines.len() && list.colors_matched <= all.lines.len());
    if !list.has_color_table {
        assert_eq!(list.to_check, list.items, "without a colour table every item wants its colour set");
    }
    eprintln!(
        "{} lines, {} parts ({} custom lines, {} missing lines); BrickLink: {} of {} part numbers settled, {} of {} colours ({} colour table), {} items, {} to check",
        all.lines.len(),
        all.parts(),
        all.lines_of(Origin::Custom),
        all.lines_of(Origin::Missing),
        list.parts_matched,
        all.lines.len(),
        list.colors_matched,
        all.lines.len(),
        if list.has_color_table { "with Studio's" } else { "no" },
        list.items,
        list.to_check,
    );

    // A submodel and a selection are subsets of the whole.
    let sub = model.submodels().iter().map(|s| s.id).find(|s| *s != litor_model::SubmodelId::ROOT && model.iter().any(|p| p.submodel == *s));
    if let Some(sub) = sub {
        let part = bom::bom(model, catalog, &sample.missing, Scope::Submodel, &[], Some(sub)).expect("a submodel with parts");
        let inside = model.iter().filter(|p| model.submodel_contains(sub, p.submodel)).count()
            + sample.missing.iter().filter(|m| model.submodel_contains(sub, m.submodel)).count();
        assert_eq!(part.parts(), inside);
        assert!(part.parts() < all.parts());
    }
    let picked: Vec<_> = model.iter().take(10).map(|p| p.id).collect();
    let selected = bom::bom(model, catalog, &sample.missing, Scope::Selected, &picked, None).expect("ten parts");
    assert_eq!(selected.parts(), 10, "a selection holds no placeholders");
    assert_eq!(bom::bom(model, catalog, &sample.missing, Scope::Selected, &[], None), None);
    assert_eq!(bom::bom(model, catalog, &sample.missing, Scope::Submodel, &[], None), None);
}

/// Line breaks inside quoted fields, which the record count above must not
/// mistake for records.
fn embedded_breaks(bom: &bom::Bom) -> usize {
    bom.lines.iter().map(|l| l.description.matches("\r\n").count()).sum()
}
