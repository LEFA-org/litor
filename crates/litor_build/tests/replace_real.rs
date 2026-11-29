//! Replace ranks real parts the way a builder would: for a plate 1 x 5, a
//! plate of about that size first, not a big plate that happens to have its
//! studs. Skips itself without a library.

use litor_build::replace;

#[test]
fn a_plate_is_offered_plates_of_its_size_first() {
    let catalog = litor_parts::Catalog::shared();
    if !catalog.has_ldraw() {
        litor_parts::skip::no_library();
        return;
    }
    let Some(from) = catalog.find("78329") else {
        eprintln!("no 78329 in this library — skipping");
        return;
    };
    let (pool, _) = catalog.search("", Some(catalog.category(from)), 150);
    let shapes: Vec<_> = pool.into_iter().map(|p| (p, replace::shape_of(catalog, p))).collect();
    let ranked = replace::rank(from, &replace::shape_of(catalog, from), &shapes);
    for c in ranked.iter().take(5) {
        eprintln!(
            "{} {} — {}/{} connectors, shape {:.0}%",
            catalog.designation(c.part),
            catalog.description(c.part),
            c.kept,
            c.total,
            c.fit * 100.0
        );
    }
    let top = &ranked[0];
    assert!(top.fit > 0.3, "{} ranks first with a shape fit of {:.2}", catalog.designation(top.part), top.fit);
}
