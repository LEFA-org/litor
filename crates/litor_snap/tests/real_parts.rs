//! The engine against parts out of the catalog, not hand-made sockets.
//!
//! Synthetic connectors prove the algorithm; only real ones prove that the
//! algorithm is about LEGO. Skips when the library is not installed, like the
//! other integration tests here.

use glam::Vec3;
use litor_ldraw::ConnectorKind;
use litor_model::PartInstanceId;
use litor_parts::Catalog;
use litor_snap::engine::{Allowed, LocalSocket, Params};
use litor_snap::{Freedom, Index, Socket, solve};

fn catalog() -> Option<&'static Catalog> {
    let catalog = Catalog::shared();
    if !catalog.has_ldraw() {
        litor_parts::skip::no_library();
        return None;
    }
    Some(catalog)
}

macro_rules! catalog_or_skip {
    () => {
        match catalog() {
            Some(c) => c,
            None => return,
        }
    };
}

fn sockets_of(catalog: &Catalog, designation: &str) -> Vec<LocalSocket> {
    let id = catalog.find(designation).expect("part is in the catalog");
    catalog.connectors(id).iter().copied().map(LocalSocket::from).collect()
}

/// Those same connectors, placed in the world at a given position.
fn place(owner: u64, sockets: &[LocalSocket], at: Vec3) -> Index {
    let mut index = Index::new();
    for s in sockets {
        index.insert(Socket::new(PartInstanceId(owner), s.kind, s.pos + at, s.axis));
    }
    index
}

fn count(sockets: &[LocalSocket], kind: ConnectorKind) -> usize {
    sockets.iter().filter(|s| s.kind == kind).count()
}

#[test]
fn a_two_by_four_declares_eight_studs_and_eight_sockets() {
    let catalog = catalog_or_skip!();
    let brick = sockets_of(&catalog, "3001");
    assert_eq!(count(&brick, ConnectorKind::Stud), 8);
    // Not three, which is how many `Stud Tube` primitives it has.
    assert_eq!(count(&brick, ConnectorKind::StudTube), 8, "sockets are measured, not read");

    // A 1 x 1 brick has no tube at all and still takes a stud.
    let one = sockets_of(&catalog, "3005");
    assert_eq!(count(&one, ConnectorKind::Stud), 1);
    assert_eq!(count(&one, ConnectorKind::StudTube), 1);
}

#[test]
fn a_brick_lands_squarely_on_the_one_below() {
    let catalog = catalog_or_skip!();
    let brick = sockets_of(&catalog, "3001"); // Brick 2 x 4
    let index = place(1, &brick, Vec3::ZERO);

    // Aim at the top of the fixed brick. Aiming at its underside is just as
    // valid an answer — a brick can go under another — and the engine gives
    // that one when the cursor is down there, which is why the cursor is part
    // of the question rather than a detail.
    let upright = Params { allow: Allowed::Upright, ..Params::default() };
    let on_top = Vec3::new(0.0, 24.0, 0.0);
    let snap = solve(&brick, &index, on_top, upright).expect("a brick meets a brick");
    assert_eq!(snap.freedom, Freedom::Fixed);
    assert_eq!(snap.joints, 8, "a 2 x 4 on a 2 x 4 engages all eight");

    // On the lattice in plan, and exactly one brick up. Off-lattice by half a
    // stud is what reading the tubes as sockets used to give.
    for axis in [snap.translation.x, snap.translation.z] {
        assert!((axis / 20.0).fract().abs() < 0.01, "off-lattice: {}", snap.translation);
    }
    assert!((snap.translation.y - 24.0).abs() < 0.01, "one brick up: {}", snap.translation);
}

#[test]
fn a_plate_offset_by_one_stud_engages_what_it_covers() {
    let catalog = catalog_or_skip!();
    let brick = sockets_of(&catalog, "3001"); // 2 x 4
    let plate = sockets_of(&catalog, "3022"); // 2 x 2
    let index = place(1, &brick, Vec3::ZERO);

    // Aim at a corner: the plate should take the four studs under it.
    let corner = Vec3::new(-20.0, 24.0, 0.0);
    let upright = Params { allow: Allowed::Upright, ..Params::default() };
    let snap = solve(&plate, &index, corner, upright).expect("a plate meets a brick");
    assert_eq!(snap.joints, 4, "a 2 x 2 covers four studs");
}

#[test]
fn a_pin_goes_into_a_technic_bricks_hole() {
    let catalog = catalog_or_skip!();
    let brick = sockets_of(&catalog, "3894"); // Technic Brick 1 x 6 with Holes
    assert_eq!(count(&brick, ConnectorKind::PinHole), 5, "a 1 x 6 has five holes");

    let index = place(1, &brick, Vec3::ZERO);
    let pin = sockets_of(&catalog, "3673"); // Technic Pin
    assert!(count(&pin, ConnectorKind::Pin) > 0, "3673 should declare a pin");

    let hole = brick.iter().find(|s| s.kind == ConnectorKind::PinHole).expect("a hole");
    let snap = solve(&pin, &index, hole.pos, Params::default()).expect("the pin finds the hole");
    assert_eq!(snap.freedom, Freedom::Rotate, "a pin turns in its hole");

    // What has to land in the hole is the pin's *connector*, not the part's
    // origin: 3673's origin is on its underside, 8 LDU below its axis. The
    // connector is where the pin starts, its collar, and that goes flush on
    // the brick's face — half a brick's depth from the hole's centre — with
    // the half it starts running into the hole.
    let primary = pin[snap.primary.0];
    let collar = snap.translation + snap.orientation.apply_f32(primary.pos);
    let into = snap.orientation.apply_f32(primary.axis);
    let middle = collar + into * hole.depth * 0.5;
    assert!(hole.depth > 19.0, "the brick is a stud deep: {}", hole.depth);
    assert!(
        middle.distance(hole.pos) < 1.0,
        "the pin should seat in the hole it was aimed at, collar flush: {collar} along {into} vs {}",
        hole.pos
    );
}

#[test]
fn an_axle_slides_into_a_beam() {
    let catalog = catalog_or_skip!();
    let beam = sockets_of(&catalog, "32316"); // Technic Beam 5
    assert_eq!(count(&beam, ConnectorKind::PinHole), 5);

    let index = place(1, &beam, Vec3::ZERO);
    let axle = sockets_of(&catalog, "3705"); // Technic Axle 4
    assert!(count(&axle, ConnectorKind::Axle) > 0, "3705 should declare an axle");

    let hole = beam.iter().find(|s| s.kind == ConnectorKind::PinHole).expect("a hole");
    let snap = solve(&axle, &index, hole.pos, Params::default()).expect("an axle finds a beam");
    assert!(snap.freedom.slides(), "an axle in a round hole slides");
}
