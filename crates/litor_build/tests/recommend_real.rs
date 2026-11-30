//! "More like this", what fits where a part is, and what a replace does to
//! the steps, on real parts: a plate, a brick on it in the next step, a
//! brick on that in the one after. Skips itself without a library.

use litor_build::{Workspace, recommend, replace};
use litor_model::{Orientation, PartInstance, Pos};
use litor_parts::Catalog;

fn library() -> Option<&'static Catalog> {
    let catalog = Catalog::shared();
    if !catalog.has_ldraw() {
        litor_parts::skip::no_library();
        return None;
    }
    Some(catalog)
}

/// A 2 x 4 plate in step 1, a 2 x 4 brick on it in step 2, a 1 x 2 brick on
/// that in step 3 over one row of its studs, and a 2 x 4 brick beside the
/// first, end to end with it.
fn tower(catalog: &Catalog) -> (Workspace, [litor_model::PartInstanceId; 4]) {
    let part = |d: &str| catalog.find(d).unwrap_or_else(|| panic!("{d} in the library"));
    let mut ws = Workspace::new();
    let one = ws.model().first_step();
    let two = ws.add_step("Brick");
    let three = ws.add_step("Top");
    let plate = ws.add_part(catalog, part("3020"), 15, Pos::new(0, 0, 0), Orientation::IDENTITY, one).expect("room");
    let brick = ws.add_part(catalog, part("3001"), 4, Pos::new(0, 8, 0), Orientation::IDENTITY, two).expect("room");
    let top = ws.add_part(catalog, part("3004"), 1, Pos::new(0, 32, 10), Orientation::IDENTITY, three).expect("room");
    let beside = ws.add_part(catalog, part("3001"), 4, Pos::new(80, 0, 0), Orientation::IDENTITY, one).expect("room");
    (ws, [plate, brick, top, beside])
}

#[test]
fn more_like_a_brick_is_bricks_that_keep_its_connectors() {
    let Some(catalog) = library() else { return };
    let brick = catalog.find("3001").expect("3001");
    let pool = replace::similar_pool(catalog, brick, 120);
    assert!(!pool.contains(&brick), "a part is not like itself");
    assert!(pool.len() > 40, "{}", pool.len());
    let started = std::time::Instant::now();
    let ranked = replace::similar(catalog, brick, 120);
    eprintln!("120 parts ranked like 3001 in {:.0} ms", started.elapsed().as_secs_f64() * 1000.0);
    for c in ranked.iter().take(5) {
        eprintln!("{} {} — {}/{} connectors, shape {:.0}%", catalog.designation(c.part), catalog.description(c.part), c.kept, c.total, c.fit * 100.0);
    }
    let top = &ranked[0];
    assert_eq!(top.lost(), 0, "{}", catalog.description(top.part));
    assert!(top.same_category && top.fit > 0.8, "{} {:.2}", catalog.description(top.part), top.fit);
}

#[test]
fn what_fits_keeps_the_connections_in_use_and_runs_into_nothing() {
    let Some(catalog) = library() else { return };
    let (ws, [_, brick, _, _]) = tower(catalog);
    // The brick holds the plate below with its tubes and the 1 x 2 above
    // with two studs: its other six studs are free.
    let used = recommend::used_connectors(&ws, brick);
    assert!(!used.is_empty(), "the brick is joined to something");
    let studs = used.iter().filter(|(k, _)| *k == litor_ldraw::ConnectorKind::Stud).count();
    assert_eq!(studs, 2, "{used:?}");

    let part = |d: &str| catalog.find(d).expect("in the library");
    let fits = recommend::fits(&ws, catalog, brick, &[part("3001"), part("3010"), part("2456"), part("3002")]);
    let by = |d: &str| fits.iter().find(|f| catalog.designation(f.part) == d).expect("asked");
    assert!(by("3001").fits(), "{:?}", by("3001"));
    // A 2 x 6 keeps the joins but runs into the brick beside it.
    assert!(!by("2456").clear, "{:?}", by("2456"));
    // A 1 x 4 is clear and drops joins.
    let one_by_four = by("3010");
    assert!(one_by_four.clear && one_by_four.kept < one_by_four.used, "{one_by_four:?}");
}

#[test]
fn a_replace_says_which_steps_change_and_what_it_leaves_unheld() {
    let Some(catalog) = library() else { return };
    let (ws, [_, brick, top, _]) = tower(catalog);
    let model = ws.model();
    let here = model.get(brick).expect("brick").clone();

    // A brick for a brick: its step, nothing else.
    let same = PartInstance { part: catalog.find("3001b").or_else(|| catalog.find("3001")).expect("a 2 x 4"), ..here.clone() };
    let impact = replace::step_impact(&ws, catalog, &[same]);
    assert_eq!(impact.steps, vec![(here.step, 1)]);
    assert!(impact.is_quiet(), "{impact:?}");

    // A part with no connectors at all — a sticker — holds nothing and is
    // held by nothing: the 1 x 2 on top is left on its own in step 3.
    let sticker = catalog
        .browse()
        .map(|(id, ..)| id)
        .filter(|id| catalog.category_of(*id) == "Sticker")
        .take(40)
        .find(|id| catalog.connectors(*id).is_empty())
        .expect("a sticker without connectors");
    let impact = replace::step_impact(&ws, catalog, &[PartInstance { part: sticker, ..here.clone() }]);
    assert_eq!(impact.unheld.len(), 1, "{impact:?}");
    assert_eq!(impact.unheld[0].step, here.step);
    assert_eq!(impact.stranded, vec![(top, model.get(top).unwrap().step)]);
}
