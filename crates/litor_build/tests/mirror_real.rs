//! Mirror against real parts: a brick is its own mirror image, and a left
//! wing's is the right wing. Skips itself without an LDraw library.

use litor_build::mirror::{self, CatalogParts, How, MirrorParts};
use litor_model::{Model, Orientation, PartInstance, Pos, StepId};

fn catalog() -> Option<&'static litor_parts::Catalog> {
    let catalog = litor_parts::Catalog::shared();
    if catalog.find("3001").is_none() {
        eprintln!("no LDraw library here — skipping");
        return None;
    }
    Some(catalog)
}

#[test]
fn a_brick_is_symmetric_and_a_wing_has_a_counterpart() {
    let Some(catalog) = catalog() else { return };
    let parts = CatalogParts::new(catalog);

    let brick = catalog.find("3001").expect("brick");
    assert!(!mirror::symmetry_axes(&parts.points(brick)).is_empty(), "a 2 x 4 brick is symmetric");

    let (Some(right), Some(left)) = (catalog.find("41769a"), catalog.find("41770a")) else {
        eprintln!("no 41769a/41770a in this library — skipping the wing half");
        return;
    };
    assert!(mirror::symmetry_axes(&parts.points(right)).is_empty(), "a wing is handed");
    assert_eq!(parts.counterpart(right), Some(left));
    assert_eq!(parts.counterpart(left), Some(right));

    let mut model = Model::new();
    let id = model.allocate_id();
    model.insert(PartInstance::on_grid(id, right, 4, Pos::new(60, 0, 0), Orientation::IDENTITY, StepId::FIRST));
    let out = mirror::mirror(&model, &parts, &[id], 0, 0);
    assert_eq!(out.parts[0].how, How::Counterpart);
    assert_eq!(out.parts[0].part, left);
    assert!(out.parts[0].placement.grid().is_some(), "the mirrored wing stays on the grid");
}
