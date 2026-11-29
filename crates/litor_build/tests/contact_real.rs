//! Contact, connection and collision, on real LDraw parts.
//!
//! Touching is contact; a confirmed join is a connection; a geometric overlap
//! is a collision. The collision check used to compare convex hulls, and a
//! concave part's hull is full of the room other parts are built into: on
//! the shipped sample — an official set — it reported 591 collisions, almost
//! all of them parts sitting in the empty corner of a bracket, a corner
//! brick, an arch. These pin each cause down on a few parts, and keep the
//! overlaps a builder can really make reported.
//!
//! They need the LDraw library and skip themselves without it.

use glam::{Mat3, Vec3};
use litor_build::Workspace;
use litor_model::{Model, PartInstance, PartInstanceId, Placement, StepId, Transform};
use litor_parts::Catalog;

fn library() -> Option<&'static Catalog> {
    let c = Catalog::shared();
    if !c.has_ldraw() {
        litor_parts::skip::no_library();
        return None;
    }
    Some(c)
}

/// A part placed so the low corner of its geometry's box is at `at`, turned
/// `yaw` degrees about the vertical first.
fn put(catalog: &Catalog, model: &mut Model, designation: &str, at: Vec3, yaw: f32) -> PartInstanceId {
    let part = catalog.find(designation).unwrap_or_else(|| panic!("{designation} is in the library"));
    let (lo, hi) = catalog.mesh(part).bounds();
    let turn = Mat3::from_rotation_y(yaw.to_radians());
    // The box of the turned geometry, to put its low corner where asked.
    let (mut a, _) = (Vec3::splat(f32::INFINITY), ());
    for k in 0..8 {
        let c = Vec3::new(
            if k & 1 == 0 { lo[0] } else { hi[0] },
            if k & 2 == 0 { lo[1] } else { hi[1] },
            if k & 4 == 0 { lo[2] } else { hi[2] },
        );
        a = a.min(turn * c);
    }
    let t = at - a;
    let id = model.allocate_id();
    let placement = Placement::from_transform(Transform { cols: [turn.x_axis.into(), turn.y_axis.into(), turn.z_axis.into(), t.into()] });
    let mut inst = PartInstance::on_grid(id, part, 4, litor_model::Pos::new(0, 0, 0), litor_model::Orientation::IDENTITY, StepId::FIRST);
    inst.placement = placement;
    model.insert(inst);
    id
}

fn size(catalog: &Catalog, designation: &str) -> Vec3 {
    let (lo, hi) = catalog.mesh(catalog.find(designation).unwrap()).bounds();
    Vec3::from(hi) - Vec3::from(lo)
}

fn workspace(catalog: &Catalog, model: Model) -> Workspace {
    let mut w = Workspace::new();
    w.load_model(catalog, model);
    w
}

fn collisions(catalog: &Catalog, model: Model) -> usize {
    workspace(catalog, model).collisions(catalog, &Default::default()).len()
}

#[test]
fn a_brick_in_the_empty_corner_of_a_corner_brick_is_not_a_collision() {
    let Some(catalog) = library() else { return };
    // Brick 2 x 2 Corner fills three of the four cells of a 2 x 2; its hull
    // fills all four. Of four 1 x 1 bricks tried in the four cells, the one in
    // the empty corner touches both arms and runs into nothing.
    let corner = size(catalog, "2357");
    let mut free = Vec::new();
    for (dx, dz) in [(0.0, 0.0), (20.0, 0.0), (0.0, 20.0), (20.0, 20.0)] {
        let mut model = Model::new();
        put(catalog, &mut model, "2357", Vec3::ZERO, 0.0);
        // The 1 x 1's box is a cell of the corner's, studs and all.
        let cell = Vec3::new(dx, 0.0, dz) + Vec3::new(0.0, corner.y - size(catalog, "3005").y, 0.0);
        put(catalog, &mut model, "3005", cell, 0.0);
        if collisions(catalog, model) == 0 {
            free.push((dx, dz));
        }
    }
    assert_eq!(free.len(), 1, "exactly the empty corner is free: {free:?}");
}

#[test]
fn overlaps_a_builder_can_make_are_still_collisions() {
    let Some(catalog) = library() else { return };
    let brick = size(catalog, "3001");
    let pair = |offset: Vec3, yaw: f32| {
        let mut model = Model::new();
        put(catalog, &mut model, "3001", Vec3::ZERO, 0.0);
        put(catalog, &mut model, "3001", offset, yaw);
        collisions(catalog, model)
    };
    assert_eq!(pair(Vec3::new(0.0, 24.0, 0.0), 0.0), 0, "stacked");
    assert_eq!(pair(Vec3::new(brick.x, 0.0, 0.0), 0.0), 0, "side by side");
    assert_eq!(pair(Vec3::ZERO, 0.0), 1, "the same brick twice in one place");
    assert_eq!(pair(Vec3::new(20.0, 0.0, 0.0), 0.0), 1, "a stud across");
    assert_eq!(pair(Vec3::new(2.0, 0.0, 0.0), 0.0), 1, "slid half a wall: nothing crosses, the tops lie on each other");
    assert_eq!(pair(Vec3::new(0.0, 16.0, 0.0), 0.0), 1, "a plate down into the one below");
    // Half a stud across, so that no stud is near a tube: two LDU straight
    // down is a stud joined loosely, which is the connection engine's call.
    assert_eq!(pair(Vec3::new(10.0, 22.0, 0.0), 0.0), 1, "two LDU down into it");
    assert_eq!(pair(Vec3::new(10.0, 24.0 - 8.0, 10.0), 45.0), 1, "turned and sunk in");
    // Within the fit LDraw draws its grips with: not a building mistake.
    assert_eq!(pair(Vec3::new(10.0, 23.0, 0.0), 0.0), 0, "one LDU, a press fit");
}

#[test]
fn touching_is_contact_and_contact_is_not_floating() {
    let Some(catalog) = library() else { return };
    let brick = size(catalog, "3001");
    let mut model = Model::new();
    let base = put(catalog, &mut model, "3001", Vec3::ZERO, 0.0);
    // Turned on top of it: no stud finds a tube, but it rests on the brick.
    let resting = put(catalog, &mut model, "3001", Vec3::new(0.0, 24.0, -10.0), 30.0);
    // And one a plate clear of everything.
    let aloft = put(catalog, &mut model, "3001", Vec3::new(200.0, 80.0, 0.0), 0.0);
    let w = workspace(catalog, model);
    let view = litor_build::posed::View::of(catalog, w.model(), &Default::default(), None);
    let a = w.analyze_posed(catalog, &view);
    assert!(a.connections.iter().all(|c| ![c.a, c.b].contains(&resting)), "turned, it is not joined");
    assert_eq!(a.held_by_contact, vec![resting]);
    assert_eq!(a.floating, vec![aloft]);
    assert!(w.collisions(catalog, &Default::default()).is_empty(), "resting on it is not running into it");
    let _ = (base, brick);
}


/// The shipped sample is an official set: it builds. What is left of the 591
/// collisions the hulls reported is five places where the file itself puts
/// two parts into each other — exact, so that a change shows up as itself.
#[test]
fn the_sample_overlaps_only_where_the_file_does() {
    let Some(catalog) = library() else { return };
    let sample = litor_build::demo::sample(catalog);
    let catalog = sample.catalog.as_ref().unwrap_or(catalog);
    let w = sample.workspace;
    // As the editor asks: the rig's joints are exempt, as connections are.
    let rig = w.rig(catalog);
    let exempt: std::collections::HashSet<_> = rig
        .links
        .iter()
        .filter(|l| litor_build::select::is_confirmed(l.verdict))
        .map(|l| litor_build::rig::pair(l.parts.0, l.parts.1))
        .collect();
    let name = |id| catalog.designation(w.model().get(id).unwrap().part).to_owned();
    let mut found: Vec<[String; 2]> = w
        .collisions(catalog, &exempt)
        .iter()
        .map(|c| {
            let mut p = [name(c.parts.0), name(c.parts.1)];
            p.sort();
            p
        })
        .collect();
    found.sort();
    assert_eq!(
        found,
        [
            // Posed by hand at 45° and 19°, a few LDU into their neighbours.
            ["13547", "15573"],
            ["2431", "2489"],
            // Turned a quarter against the plate it stands on, 5 LDU into it.
            ["29119", "87580"],
            // The cross block sits 2 LDU too high on each of the two
            // turntables; moved down by that, it clears both the turntable
            // and the brick whose pin it takes.
            ["32184", "99010"],
            ["32184", "99010"],
        ]
        .map(|p| p.map(str::to_owned)),
    );
}
