//! Technic parts placed the way the pointer places them, against the real
//! library: a pin aimed at a beam's hole, a beam put over pins standing in
//! the model, an axle into a hole and a part onto an axle.
//!
//! Each scenario is a ray from where a camera usually stands to where a
//! builder points, the same two tries the app makes — the part as it is held
//! first, then turned to meet the joint — and the default collision setting,
//! under which a seat is refused if it runs into anything it is not joined
//! to. What is asserted is what a builder expects to see: the collar flush
//! against the beam, the beam flush on the collar, the axle as deep as the
//! hole, and nothing refused for the parts being in each other where they
//! are meant to be. Skips itself without a library.

use glam::Vec3;
use litor_build::{Ray, SnapPlacement, Workspace};
use litor_ldraw::ConnectorKind;
use litor_model::{Orientation, PartId, PartInstanceId, Pos, StepId};
use litor_parts::Catalog;
use litor_snap::Socket;

fn library() -> Option<&'static Catalog> {
    let c = Catalog::shared();
    if !c.has_ldraw() {
        litor_parts::skip::no_library();
        return None;
    }
    Some(c)
}

fn part(catalog: &Catalog, designation: &str) -> PartId {
    catalog.find(designation).unwrap_or_else(|| panic!("{designation} is in the library"))
}

fn put(w: &mut Workspace, catalog: &Catalog, designation: &str, pos: Pos, orient: Orientation) -> PartInstanceId {
    w.add_part(catalog, part(catalog, designation), 1, pos, orient, StepId::FIRST)
        .unwrap_or_else(|e| panic!("{designation} at {pos:?}: {e:?}"))
}

fn ray(eye: Vec3, at: Vec3) -> Ray {
    Ray { origin: eye, dir: (at - eye).normalize() }
}

/// What the app does under the pointer: the part as it is held, then turned
/// to meet a joint when held that way it meets none.
fn aim(w: &Workspace, catalog: &Catalog, designation: &str, held: Orientation, eye: Vec3, at: Vec3) -> SnapPlacement {
    let part = part(catalog, designation);
    let ray = ray(eye, at);
    w.resolve_snap_turning(catalog, &ray, part, held, true, 0)
        .unwrap_or_else(|| panic!("{designation} aimed at {at} from {eye} snaps to nothing"))
}

/// Put it where the snap said, as a click does — refused, as the default
/// collision setting refuses, if it runs into anything it is not joined to.
fn click(w: &mut Workspace, catalog: &Catalog, designation: &str, snap: SnapPlacement) -> PartInstanceId {
    assert!(snap.valid, "{designation}: the seat is refused under Prevent: {snap:?}");
    w.add_part(catalog, part(catalog, designation), 4, snap.pos, snap.orient, StepId::FIRST)
        .unwrap_or_else(|e| panic!("{designation}: the click is refused: {e:?} for {snap:?}"))
}

fn sockets(w: &Workspace, id: PartInstanceId) -> Vec<Socket> {
    w.sockets().of_owner(id).map(|(_, s)| *s).collect()
}

/// The turn that takes `from` to `to` and `from_up` to `to_up`.
fn turn(from: Vec3, to: Vec3, from_up: Vec3, to_up: Vec3) -> Orientation {
    Orientation::ALL
        .into_iter()
        .find(|o| o.apply_f32(from).distance(to) < 1e-4 && o.apply_f32(from_up).distance(to_up) < 1e-4)
        .expect("a lattice turn")
}

/// Whether a half of a pin of `pin` sits in the hole at `centre` along
/// `axis`, `depth` deep, its collar flush against the face it went in at —
/// and which face: the way out of the hole the collar is on.
fn pin_seated(pin: &[Socket], centre: Vec3, axis: Vec3, depth: f32, tolerance: f32) -> Option<Vec3> {
    pin.iter().filter(|s| s.kind == ConnectorKind::Pin && s.axis.dot(axis).abs() > 0.99).find_map(|s| {
        let middle = s.pos + s.axis * depth * 0.5;
        (middle.distance(centre) <= tolerance).then_some(-s.axis)
    })
}

/// Where the ends of an axle are, lowest first along `axis`.
fn axle_ends(axle: &[Socket], axis: Vec3) -> (Vec3, Vec3) {
    let mut ends: Vec<Vec3> = axle.iter().filter(|s| s.kind == ConnectorKind::Axle).map(|s| s.pos).collect();
    ends.sort_by(|a, b| a.dot(axis).total_cmp(&b.dot(axis)));
    (*ends.first().expect("an axle end"), *ends.last().unwrap())
}

fn joined(w: &Workspace, a: PartInstanceId, b: PartInstanceId) -> bool {
    w.relations().iter().any(|r| {
        r.state == litor_build::connect::RelationState::Confirmed && (r.parts == (a, b) || r.parts == (b, a))
    })
}

fn near(a: Vec3, b: Vec3, tolerance: f32) -> bool {
    a.distance(b) <= tolerance
}

// --- 1. A pin aimed at a beam's hole -----------------------------------------

/// A 3L beam lying flat on the table, its holes upright at x 0, z -20, 0, 20,
/// its faces at y 0 and 20.
fn flat_beam(w: &mut Workspace, catalog: &Catalog, y: i32) -> PartInstanceId {
    put(w, catalog, "32523", Pos::new(0, y, 0), Orientation::IDENTITY)
}

#[test]
fn a_pin_aimed_at_a_hole_seats_with_its_collar_flush_on_the_face_it_is_aimed_at() {
    let Some(catalog) = library() else { return };
    // Every pin, from above, at the middle hole and at an end one.
    for (pin, tolerance) in [("2780", 0.5), ("3673", 0.5), ("4274", 0.5), ("6558", 0.5), ("43093", 2.5)] {
        for z in [0.0, 20.0] {
            let mut w = Workspace::new();
            let beam = flat_beam(&mut w, catalog, 0);
            let eye = Vec3::new(70.0, 180.0, 130.0 + z);
            let snap = aim(&w, catalog, pin, Orientation::IDENTITY, eye, Vec3::new(0.0, 20.0, z));
            let id = click(&mut w, catalog, pin, snap);
            let centre = Vec3::new(0.0, 10.0, z);
            let out = pin_seated(&sockets(&w, id), centre, Vec3::Y, 20.0, tolerance)
                .unwrap_or_else(|| panic!("{pin} at z {z}: no half of it is in the hole, collar flush: {:?}", sockets(&w, id)));
            assert!(out.y > 0.99, "{pin} at z {z}: in from the top, where it was aimed, not {out}");
            assert!(joined(&w, id, beam), "{pin}: joined to the beam");
        }
    }
}

/// The owner's case: a beam lying flat, a pin put into its end hole, which
/// came out centred in it — as much sticking out above as below, the collar
/// inside the beam. From above and from below, into a beam and into a thin
/// one, a 2L pin and a 3L one: the collar flush on the face the pointer came
/// from, one stud in, the rest standing out of that face; a 3L pin's short
/// side in and its long side out, ready for the next two beams.
#[test]
fn a_pin_in_a_flat_beams_end_hole_has_its_collar_on_the_face_aimed_at() {
    let Some(catalog) = library() else { return };
    // The beam, its end hole along it, its faces.
    for (beam, end_z, bottom, top) in [("32523", 20.0, 100.0, 120.0), ("32063", 50.0, 100.0, 110.0)] {
        for pin in ["2780", "6558"] {
            for from_above in [true, false] {
                let mut w = Workspace::new();
                let held = put(&mut w, catalog, beam, Pos::new(0, 100, 0), Orientation::IDENTITY);
                let face = if from_above { top } else { bottom };
                let eye = Vec3::new(70.0, if from_above { 300.0 } else { -100.0 }, end_z + 120.0);
                let snap = aim(&w, catalog, pin, Orientation::IDENTITY, eye, Vec3::new(0.0, face, end_z));
                let id = click(&mut w, catalog, pin, snap);
                let case = format!("{pin} into {beam}'s end hole from {}", if from_above { "above" } else { "below" });
                let depth = top - bottom;
                let centre = Vec3::new(0.0, (top + bottom) * 0.5, end_z);
                let out = pin_seated(&sockets(&w, id), centre, Vec3::Y, depth, 0.5)
                    .unwrap_or_else(|| panic!("{case}: not collar-flush in the end hole: {:?}", sockets(&w, id)));
                let up = if from_above { 1.0 } else { -1.0 };
                assert!(out.y * up > 0.99, "{case}: in at the face aimed at, standing out of it: {out}");
                // What stands out of that face: a stud of a 2L pin, two of a
                // 3L one — its short side is the one in the beam.
                let out_by = sockets(&w, id)
                    .iter()
                    .filter(|s| s.kind == ConnectorKind::Pin)
                    .map(|s| ((s.pos + s.axis * 20.0).y - face) * up)
                    .fold(f32::MIN, f32::max);
                let want = if pin == "6558" { 40.0 } else { 20.0 };
                assert!((out_by - want).abs() < 0.5, "{case}: stands {out_by} out of the face, not {want}");
                assert!(joined(&w, id, held), "{case}");
            }
        }
    }
}

#[test]
fn a_pin_aimed_at_the_underside_goes_in_from_underneath() {
    let Some(catalog) = library() else { return };
    let mut w = Workspace::new();
    let beam = flat_beam(&mut w, catalog, 200);
    let eye = Vec3::new(60.0, 40.0, 140.0);
    let snap = aim(&w, catalog, "2780", Orientation::IDENTITY, eye, Vec3::new(0.0, 200.0, 0.0));
    let id = click(&mut w, catalog, "2780", snap);
    let out = pin_seated(&sockets(&w, id), Vec3::new(0.0, 210.0, 0.0), Vec3::Y, 20.0, 0.5)
        .unwrap_or_else(|| panic!("no half in the middle hole: {:?}", sockets(&w, id)));
    assert!(out.y < -0.99, "in from underneath: {out}");
    assert!(joined(&w, id, beam));
}

#[test]
fn a_pin_aimed_at_a_technic_bricks_side_goes_in_at_that_side() {
    let Some(catalog) = library() else { return };
    for (eye_z, face) in [(220.0, 1.0), (-220.0, -1.0)] {
        let mut w = Workspace::new();
        let brick = put(&mut w, catalog, "3700", Pos::new(0, 0, 0), Orientation::IDENTITY);
        let eye = Vec3::new(50.0, 90.0, eye_z);
        let snap = aim(&w, catalog, "2780", Orientation::IDENTITY, eye, Vec3::new(0.0, 14.0, 10.0 * face));
        let id = click(&mut w, catalog, "2780", snap);
        let out = pin_seated(&sockets(&w, id), Vec3::new(0.0, 14.0, 0.0), Vec3::Z, 20.0, 0.5)
            .unwrap_or_else(|| panic!("face {face}: not in the hole: {:?}", sockets(&w, id)));
        assert!(out.z * face > 0.99, "face {face}: in from the side aimed at: {out}");
        assert!(joined(&w, id, brick));
    }
}

// --- 2. A beam put over pins standing in the model ---------------------------

/// A pin standing up in the hole of a flat beam at (0, 10, `z`): one half in
/// the beam, the collar on its top face, the other half above it, 20 to 40.
fn standing_pin(w: &mut Workspace, catalog: &Catalog, z: i32) -> PartInstanceId {
    // 3673 lies along X with its axis 8 up from its underside.
    let o = turn(Vec3::X, Vec3::Y, Vec3::Y, Vec3::X);
    let at = Vec3::new(0.0, 20.0, z as f32) - o.apply_f32(Vec3::new(0.0, 8.0, 0.0));
    put(w, catalog, "3673", Pos::new(at.x.round() as i32, at.y.round() as i32, at.z.round() as i32), o)
}

#[test]
fn a_beam_over_a_standing_pin_lies_flush_on_the_beam_below_with_the_pin_through_it() {
    let Some(catalog) = library() else { return };
    let mut w = Workspace::new();
    let below = put(&mut w, catalog, "32316", Pos::new(0, 0, 0), Orientation::IDENTITY);
    let pin = standing_pin(&mut w, catalog, 0);
    assert!(joined(&w, pin, below));
    let eye = Vec3::new(80.0, 220.0, 150.0);
    let snap = aim(&w, catalog, "32524", Orientation::IDENTITY, eye, Vec3::new(0.0, 40.0, 0.0));
    assert_eq!(snap.orient, Orientation::IDENTITY, "held flat and along Z, it stays so: {snap:?}");
    assert_eq!(snap.pos.y, 20, "flush on the beam below, not in it or above it: {snap:?}");
    assert_eq!((snap.pos.x, snap.pos.z), (0, 0), "the hole under the pointer is its middle one: {snap:?}");
    let beam = click(&mut w, catalog, "32524", snap);
    assert!(joined(&w, beam, pin), "the pin goes through it");
}

#[test]
fn a_beam_over_a_standing_pin_takes_it_in_the_hole_under_the_pointer() {
    let Some(catalog) = library() else { return };
    let mut w = Workspace::new();
    put(&mut w, catalog, "32316", Pos::new(0, 0, 0), Orientation::IDENTITY);
    let pin = standing_pin(&mut w, catalog, 0);
    // Pointing two holes along from the pin: the beam slides so that the
    // pin goes through the hole two from its middle.
    let eye = Vec3::new(80.0, 220.0, 190.0);
    let snap = aim(&w, catalog, "32524", Orientation::IDENTITY, eye, Vec3::new(0.0, 20.0, 40.0));
    assert_eq!(snap.orient, Orientation::IDENTITY, "{snap:?}");
    assert_eq!(snap.pos, Pos::new(0, 20, 40), "{snap:?}");
    let beam = click(&mut w, catalog, "32524", snap);
    assert!(joined(&w, beam, pin));
}

#[test]
fn a_beam_over_two_pins_takes_both() {
    let Some(catalog) = library() else { return };
    let mut w = Workspace::new();
    put(&mut w, catalog, "32316", Pos::new(0, 0, 0), Orientation::IDENTITY);
    let a = standing_pin(&mut w, catalog, -20);
    let b = standing_pin(&mut w, catalog, 20);
    let eye = Vec3::new(80.0, 220.0, 150.0);
    let snap = aim(&w, catalog, "32524", Orientation::IDENTITY, eye, Vec3::new(0.0, 40.0, 20.0));
    assert_eq!(snap.joints, 2, "both pins through it: {snap:?}");
    assert_eq!(snap.pos.y, 20, "{snap:?}");
    let beam = click(&mut w, catalog, "32524", snap);
    assert!(joined(&w, beam, a) && joined(&w, beam, b));
}

/// A pin in the middle hole of a Technic brick 1 x 4 standing on the table,
/// sticking out of its front face (z 10) to z 30.
fn side_pin(w: &mut Workspace, catalog: &Catalog) -> (PartInstanceId, PartInstanceId) {
    let brick = put(w, catalog, "3701", Pos::new(0, 0, 0), Orientation::IDENTITY);
    let o = turn(Vec3::X, Vec3::Z, Vec3::Y, Vec3::Y);
    let at = Vec3::new(0.0, 14.0, 10.0) - o.apply_f32(Vec3::new(0.0, 8.0, 0.0));
    let pin = put(w, catalog, "3673", Pos::new(at.x.round() as i32, at.y.round() as i32, at.z.round() as i32), o);
    assert!(joined(w, pin, brick));
    (brick, pin)
}

#[test]
fn a_beam_onto_a_pin_out_of_a_bricks_side_lies_along_the_brick_not_up_in_the_air() {
    let Some(catalog) = library() else { return };
    let mut w = Workspace::new();
    let (_, pin) = side_pin(&mut w, catalog);
    let eye = Vec3::new(60.0, 100.0, 240.0);
    let snap = aim(&w, catalog, "32523", Orientation::IDENTITY, eye, Vec3::new(0.0, 14.0, 30.0));
    let holes = snap.orient.apply_f32(Vec3::Y);
    let length = snap.orient.apply_f32(Vec3::Z);
    assert!(holes.z.abs() > 0.99, "its holes along the pin: {snap:?}");
    assert!(length.y.abs() < 0.01, "lying along the brick, not standing up from it: {length}");
    assert_eq!(snap.pos.z.min(snap.pos.z + if holes.z > 0.0 { 20 } else { -20 }), 10, "flush on the brick's face: {snap:?}");
    let beam = click(&mut w, catalog, "32523", snap);
    assert!(joined(&w, beam, pin));
}

#[test]
fn a_technic_brick_onto_a_pin_out_of_another_sits_flush_and_upright() {
    let Some(catalog) = library() else { return };
    let mut w = Workspace::new();
    let (_, pin) = side_pin(&mut w, catalog);
    let eye = Vec3::new(60.0, 100.0, 240.0);
    let snap = aim(&w, catalog, "3700", Orientation::IDENTITY, eye, Vec3::new(0.0, 14.0, 30.0));
    assert_eq!(snap.orient.up(), glam::IVec3::Y, "upright: {snap:?}");
    assert_eq!(snap.pos, Pos::new(0, 0, 20), "its hole on the pin, its back on the other's front: {snap:?}");
    let brick = click(&mut w, catalog, "3700", snap);
    assert!(joined(&w, brick, pin));
}

// --- 3. Axles: how deep, and sliding -----------------------------------------

#[test]
fn an_axle_into_a_hole_goes_in_until_its_end_is_flush_with_the_far_face() {
    let Some(catalog) = library() else { return };
    // A flat beam's round hole, a thin liftarm's axle hole, from above.
    for (holder, far) in [("32523", 0.0), ("41677", 0.0)] {
        for axle in ["3705", "3704", "32073"] {
            let mut w = Workspace::new();
            let beam = put(&mut w, catalog, holder, Pos::new(0, 0, 0), Orientation::IDENTITY);
            let eye = Vec3::new(70.0, 220.0, 140.0);
            let hole = catalog
                .connectors(part(catalog, holder))
                .iter()
                .find(|c| matches!(c.kind, ConnectorKind::PinHole | ConnectorKind::AxleHole))
                .map(|c| c.position)
                .unwrap();
            let snap = aim(&w, catalog, axle, Orientation::IDENTITY, eye, Vec3::new(hole.x, 10.0, hole.z));
            let id = click(&mut w, catalog, axle, snap);
            let (lo, hi) = axle_ends(&sockets(&w, id), Vec3::Y);
            assert!(near(Vec3::new(lo.x, 0.0, lo.z), Vec3::new(hole.x, 0.0, hole.z), 0.5), "{axle} in {holder}: on the hole's line: {lo} {hi}");
            assert!((lo.y - far).abs() <= 0.5, "{axle} in {holder}: its lower end flush with the far face, y {far}: {lo} .. {hi}");
            assert!(hi.y > lo.y + 30.0, "{axle} in {holder}: standing up out of it towards the eye");
            assert!(joined(&w, id, beam), "{axle} in {holder}: joined");
        }
    }
}

#[test]
fn an_axle_into_a_bricks_side_goes_through_from_the_side_aimed_at() {
    let Some(catalog) = library() else { return };
    let mut w = Workspace::new();
    let brick = put(&mut w, catalog, "3700", Pos::new(0, 0, 0), Orientation::IDENTITY);
    let eye = Vec3::new(50.0, 90.0, 220.0);
    let snap = aim(&w, catalog, "3704", Orientation::IDENTITY, eye, Vec3::new(0.0, 14.0, 10.0));
    let id = click(&mut w, catalog, "3704", snap);
    let (lo, hi) = axle_ends(&sockets(&w, id), Vec3::Z);
    assert!((lo.z + 10.0).abs() <= 0.5 && (hi.z - 30.0).abs() <= 0.5, "from the back face out of the front: {lo} .. {hi}");
    assert!(joined(&w, id, brick));
}

#[test]
fn an_axle_in_a_hole_slides_along_itself_in_half_studs() {
    let Some(catalog) = library() else { return };
    let mut w = Workspace::new();
    let beam = flat_beam(&mut w, catalog, 0);
    let eye = Vec3::new(70.0, 220.0, 140.0);
    let at = Vec3::new(0.0, 20.0, 0.0);
    // While placing: one step along before the click.
    let first = aim(&w, catalog, "3705", Orientation::IDENTITY, eye, at);
    let ray = ray(eye, at);
    let slid = w.resolve_snap_turning(catalog, &ray, part(catalog, "3705"), Orientation::IDENTITY, true, 1).expect("still a snap");
    assert_eq!(slid.orient, first.orient);
    let moved = Vec3::new((slid.pos.x - first.pos.x) as f32, (slid.pos.y - first.pos.y) as f32, (slid.pos.z - first.pos.z) as f32);
    assert!(moved.cross(Vec3::Y).length() < 1e-3 && (moved.length() - 10.0).abs() < 1e-3, "half a stud along it: {moved}");
    assert!(slid.valid, "{slid:?}");
    // Once placed: the axle slides, and so does the beam along the axle.
    let axle = click(&mut w, catalog, "3705", first);
    let before = axle_ends(&sockets(&w, axle), Vec3::Y);
    w.slide_part(catalog, axle, 2).expect("an axle slides through its hole under Prevent");
    let after = axle_ends(&sockets(&w, axle), Vec3::Y);
    assert!(((after.0.y - before.0.y).abs() - 20.0).abs() < 1e-3, "{before:?} -> {after:?}");
    assert!(joined(&w, axle, beam), "still through the hole");
    // Slid off the end of what holds it, it is refused.
    assert!(w.slide_part(catalog, axle, 20).is_err(), "not off the end of the hole");
    // A nudge along it is a slide too; across it, it runs into the beam.
    w.move_part(catalog, axle, Pos::new(0, 10, 0)).expect("a nudge along the axle is not refused for the beam it is in");
    assert!(w.move_part(catalog, axle, Pos::new(0, 0, 10)).is_err(), "across, it is in the beam's way");
}

#[test]
fn a_part_onto_a_standing_axle_goes_where_the_pointer_is_along_it() {
    let Some(catalog) = library() else { return };
    for (designation, along) in [("3713", ConnectorKind::AxleHole), ("32523", ConnectorKind::PinHole)] {
        let mut w = Workspace::new();
        let beam = flat_beam(&mut w, catalog, 0);
        let snap = aim(&w, catalog, "3705", Orientation::IDENTITY, Vec3::new(70.0, 220.0, 140.0), Vec3::new(0.0, 20.0, 0.0));
        let axle = click(&mut w, catalog, "3705", snap);
        let (lo, hi) = axle_ends(&sockets(&w, axle), Vec3::Y);
        assert!((lo.y - 0.0).abs() < 0.5 && (hi.y - 80.0).abs() < 0.5, "{lo} {hi}");
        // From the side, at 60 up the axle.
        let eye = Vec3::new(200.0, 90.0, 120.0);
        let snap = aim(&w, catalog, designation, Orientation::IDENTITY, eye, Vec3::new(0.0, 60.0, 0.0));
        let id = click(&mut w, catalog, designation, snap);
        let hole = sockets(&w, id)
            .into_iter()
            .filter(|s| s.kind == along)
            .min_by(|a, b| Vec3::new(a.pos.x, 0.0, a.pos.z).length().total_cmp(&Vec3::new(b.pos.x, 0.0, b.pos.z).length()))
            .expect("its hole");
        assert!(hole.axis.y.abs() > 0.99, "{designation}: along the axle: {hole:?}");
        assert!(near(Vec3::new(hole.pos.x, 0.0, hole.pos.z), Vec3::ZERO, 0.5), "{designation}: on the axle's line: {hole:?}");
        assert!((50.0..=70.0).contains(&hole.pos.y), "{designation}: where it was pointed, 60 up: {hole:?}");
        assert!(joined(&w, id, axle), "{designation}: on the axle");
        assert!(!joined(&w, id, beam));
        // And it slides along the axle.
        w.slide_part(catalog, id, -1).expect("slides down the axle");
    }
}
