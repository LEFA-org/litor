//! New parts lifted out, against the real library: the way a part goes on
//! is read off its connectors — up off studs, sideways out of a side hole —
//! and the shipped sample's manual lifted throughout stays clean. Skips
//! itself without a library.

use glam::Vec3;
use litor_build::instructions::{self as ins, Joins, PagePreset, Severity, Template};
use litor_build::{Ray, Workspace};
use litor_model::{Orientation, PartInstance, Pos, StepId};
use litor_parts::Catalog;
use litor_snap::Allowed;

fn library() -> Option<&'static Catalog> {
    let c = Catalog::shared();
    if !c.has_ldraw() {
        litor_parts::skip::no_library();
        return None;
    }
    Some(c)
}

fn lift_of(w: &Workspace, catalog: &Catalog, step: StepId) -> ins::StepLift {
    let joins = Joins::of(w.model(), catalog);
    ins::lift::lift_step(w.model(), step, &joins, &[], &|i: &PartInstance| i.aabb(catalog.size(i.part).extent()))
}

#[test]
fn a_brick_on_studs_is_lifted_straight_up() {
    let Some(catalog) = library() else { return };
    let plate = catalog.find("3020").expect("Plate 2 x 4");
    let brick = catalog.find("3001").expect("Brick 2 x 4");
    let mut w = Workspace::new();
    w.add_part(catalog, plate, 4, Pos::new(0, 0, 0), Orientation::IDENTITY, StepId::FIRST).unwrap();
    let second = w.add_step("");
    let ray = Ray { origin: Vec3::new(0.0, 400.0, 0.0), dir: -Vec3::Y };
    let snap = w.resolve_snap(catalog, &ray, brick, Allowed::Upright).expect("the brick finds the plate's studs");
    let id = w.add_part(catalog, brick, 1, snap.pos, snap.orient, second).unwrap();

    let lift = lift_of(&w, catalog, second);
    let offset = lift.offset(id).expect("lifted");
    assert!(offset.normalize().dot(Vec3::Y) > 0.999, "up off the studs: {offset:?}");
    assert!((36.0..=72.0).contains(&offset.length()), "a brick and a half to three: {}", offset.length());
    assert!(lift.auto[0].held, "held by studs, not lifted for want of anything");
    assert_eq!(lift.groups.len(), 1);
}

#[test]
fn a_pin_and_an_axle_in_a_side_hole_come_out_sideways() {
    let Some(catalog) = library() else { return };
    let beam = catalog.find("3894").expect("Technic Brick 1 x 6 with Holes");
    // At the beam's side, where its holes run through it along Z.
    let ray = Ray { origin: Vec3::new(0.0, 14.0, 400.0), dir: -Vec3::Z };
    for name in ["3673", "3705"] {
        let part = catalog.find(name).expect("Technic Pin, Technic Axle 4");
        let mut w = Workspace::new();
        w.add_part(catalog, beam, 71, Pos::new(0, 0, 0), Orientation::IDENTITY, StepId::FIRST).unwrap();
        let step = w.add_step("");
        let snap = w.resolve_snap(catalog, &ray, part, Allowed::Any).unwrap_or_else(|| panic!("{name} finds a hole"));
        let id = w.add_part(catalog, part, 1, snap.pos, snap.orient, step).unwrap();
        let lift = lift_of(&w, catalog, step);
        let way = lift.offset(id).expect("lifted").normalize();
        assert!(way.y.abs() < 0.01, "{name}: along the hole, not up: {way:?}");
        assert!(way.z.abs() > 0.999, "{name}: the hole runs along Z: {way:?}");
        assert!(lift.auto[0].held, "{name}: held by the hole");
        // Out of the side it went in from: towards the ray's origin, unless
        // it went right through and sits square in the middle.
        let inst = w.model().get(id).unwrap();
        let centre = Vec3::from(inst.aabb(catalog.size(part).extent()).center());
        if centre.z.abs() > 1.0 {
            assert_eq!(way.z.signum(), centre.z.signum(), "{name}: out of the side it sits on");
        }
    }
}

#[test]
fn the_samples_manual_lifted_throughout_lays_out_with_nothing_blocking() {
    let Some(shared) = library() else { return };
    let sample = litor_build::demo::sample(shared);
    // The sample brings parts of its own: its ids are the extended catalog's.
    let catalog = sample.catalog.as_ref().unwrap_or(shared);
    let model = sample.workspace.model().clone();
    if model.len() < 1000 {
        return;
    }
    let preset = PagePreset::default();
    let mut doc = ins::create_from_steps_on(&model, Template::Auto, preset);
    let cut = |doc: &ins::InstructionDocument| -> Vec<(Vec<StepId>, Vec<ins::RectMm>)> {
        doc.pages.iter().map(|p| (p.steps().collect(), p.blocks.iter().map(|b| b.rect).collect())).collect()
    };
    let plain = cut(&doc);
    doc.styles.lift_new = true;
    // Lifting changes the pictures, not the pages.
    doc.relayout(&model, Template::Auto);
    assert_eq!(cut(&doc), plain);
    assert!(doc.layout_lint(&model, &ins::lint::Approx).is_empty());
    let blocking: Vec<_> = doc.checks(&model, true).into_iter().filter(|f| f.severity == Severity::Blocking).collect();
    assert!(blocking.is_empty(), "{blocking:?}");

    // Every step block lifts, and every step after the first moves
    // something, mostly along a way read off a connector.
    let joins = Joins::of(&model, catalog);
    let aabb = |i: &PartInstance| i.aabb(catalog.size(i.part).extent());
    let (mut steps, mut lifted, mut parts, mut held, mut up, mut arrows) = (0, 0, 0, 0, 0, 0);
    for block in doc.pages.iter().flat_map(|p| &p.blocks) {
        let ins::BlockKind::Step { step } = block.kind else { continue };
        assert!(doc.lifts(block));
        assert_ne!(doc.lift_key(&model, block), 0);
        steps += 1;
        let lift = ins::lift::lift_step(&model, step, &joins, &doc.lift_words(&model, step), &aabb);
        if !lift.is_empty() {
            lifted += 1;
        }
        parts += lift.auto.len();
        held += lift.auto.iter().filter(|a| a.held).count();
        up += lift.auto.iter().filter(|a| a.way.y > 0.999).count();
        arrows += lift.groups.len();
        for g in &lift.groups {
            assert!(g.distance >= ins::lift::MIN_LIFT && g.distance <= ins::lift::MAX_LIFT);
            assert!((g.arrow.0 - g.arrow.1).length() > 1.0, "an arrow with length");
        }
    }
    eprintln!("sample: {steps} step blocks, {lifted} lift, {parts} parts, {held} held by a connector, {up} straight up, {arrows} arrows");
    assert!(lifted * 10 >= steps * 9, "{lifted} of {steps}");
    assert!(held * 10 >= parts * 7, "{held} of {parts} held");
    // Fewer arrows than parts: what goes on together shares one.
    assert!(arrows < parts);
}
