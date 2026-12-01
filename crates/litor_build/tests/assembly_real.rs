//! What the assembly audit found wrong, put right and held there: parts put
//! together from the pointer against the real library, as the app puts
//! them — the part as it is held, then turned when what it fits held is not
//! what the pointer is on — under Prevent. Each is a representative of a
//! family `cargo probe assembly_audit -- place` counted failing.
//!
//! Skips itself without a library.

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

fn put(w: &mut Workspace, catalog: &Catalog, designation: &str, pos: Pos) -> PartInstanceId {
    w.add_part(catalog, part(catalog, designation), 1, pos, Orientation::IDENTITY, StepId::FIRST)
        .unwrap_or_else(|e| panic!("{designation} at {pos:?}: {e:?}"))
}

fn aim(w: &Workspace, catalog: &Catalog, designation: &str, eye: Vec3, at: Vec3) -> SnapPlacement {
    let ray = Ray { origin: eye, dir: (at - eye).normalize() };
    w.resolve_snap_turning(catalog, &ray, part(catalog, designation), Orientation::IDENTITY, true, 0)
        .unwrap_or_else(|| panic!("{designation} aimed at {at} from {eye} snaps to nothing"))
}

fn click(w: &mut Workspace, catalog: &Catalog, designation: &str, snap: SnapPlacement) -> PartInstanceId {
    assert!(snap.valid, "{designation}: the seat is refused under Prevent: {snap:?}");
    w.add_part_placed(catalog, part(catalog, designation), 4, snap.exact, StepId::FIRST)
        .unwrap_or_else(|e| panic!("{designation}: the click is refused: {e:?} for {snap:?}"))
}

fn sockets(w: &Workspace, id: PartInstanceId) -> Vec<Socket> {
    w.sockets().of_owner(id).map(|(_, s)| *s).collect()
}

fn joined(w: &Workspace, a: PartInstanceId, b: PartInstanceId) -> bool {
    w.relations().iter().any(|r| {
        r.state == litor_build::connect::RelationState::Confirmed && (r.parts == (a, b) || r.parts == (b, a))
    })
}

fn kinds(catalog: &Catalog, designation: &str, kind: ConnectorKind) -> Vec<litor_ldraw::Connector> {
    catalog.connectors(part(catalog, designation)).iter().filter(|c| c.kind == kind).copied().collect()
}

// --- What parts are read as ---------------------------------------------------

/// A stud group is its studs: "Stud Open Group 1 x 2" put a third stud
/// between its two, on 2,054 parts; the bracket 99207 has two such groups
/// and a plain 2 x 1 — six studs, each where a stud is drawn.
#[test]
fn a_stud_group_is_its_studs_and_no_more() {
    let Some(catalog) = library() else { return };
    let studs = kinds(catalog, "99207", ConnectorKind::Stud);
    assert_eq!(studs.len(), 6, "{studs:?}");
    for (i, a) in studs.iter().enumerate() {
        for b in &studs[i + 1..] {
            if a.axis.dot(b.axis) > 0.99 {
                assert!(a.position.distance(b.position) >= 19.9, "two studs on one face half a stud apart: {a:?} {b:?}");
            }
        }
    }
}

/// The friction pin drawn in pieces — tip rings, ribs, slits — was read as
/// a pin at every piece, pointing every way: 61332 had pins at its tips
/// pointing out. It is two halves from its middle, as 2780 is; the long one
/// a short side and a long one from its stop ring, as 6558 is.
#[test]
fn a_pin_drawn_in_pieces_is_read_as_the_pin_it_is() {
    let Some(catalog) = library() else { return };
    let halves = |d: &str| {
        let mut h: Vec<(i32, i32)> =
            kinds(catalog, d, ConnectorKind::Pin).iter().map(|c| (c.position.x.round() as i32, c.axis.x.round() as i32)).collect();
        h.sort_unstable();
        h
    };
    assert_eq!(halves("61332"), [(0, -1), (0, 1)], "61332: two halves from the collar at its middle");
    assert_eq!(halves("42924"), [(-10, -1), (10, -1), (10, 1)], "42924: from the stop ring at +10, one half out, two the other way");
    // A pin with ribs is a pin, not a piece of one: 90630's two.
    assert_eq!(kinds(catalog, "90630", ConnectorKind::Pin).len(), 2);
}

/// An axle's end drawn with the edges of an axle hole is no axle hole:
/// 22961 offered one in its own shaft, and an axle could be put into it.
#[test]
fn an_axle_end_is_no_axle_hole() {
    let Some(catalog) = library() else { return };
    assert!(kinds(catalog, "22961", ConnectorKind::AxleHole).is_empty());
    assert_eq!(kinds(catalog, "22961", ConnectorKind::Axle).len(), 2);
}

// --- How they go together -----------------------------------------------------

/// The pin drawn in pieces, aimed at a beam's hole, goes in collar flush on
/// the face aimed at, as every other pin does.
#[test]
fn a_type_2_pin_aimed_at_a_hole_seats_collar_flush() {
    let Some(catalog) = library() else { return };
    for pin in ["61332", "42924"] {
        let mut w = Workspace::new();
        let beam = put(&mut w, catalog, "32523", Pos::new(0, 0, 0));
        let snap = aim(&w, catalog, pin, Vec3::new(70.0, 180.0, 130.0), Vec3::new(0.0, 20.0, 0.0));
        let id = click(&mut w, catalog, pin, snap);
        let flush = sockets(&w, id).iter().filter(|s| s.kind == ConnectorKind::Pin && s.axis.y.abs() > 0.99).any(|s| {
            let middle = s.pos + s.axis * 10.0;
            middle.distance(Vec3::new(0.0, 10.0, 0.0)) <= 0.6 && s.axis.y < 0.0
        });
        assert!(flush, "{pin}: a half in the hole, collar on the top face: {:?}", sockets(&w, id));
        assert!(joined(&w, id, beam), "{pin}");
    }
}

/// An axle pin aimed at an axle hole goes in by its axle: by its pin end it
/// seated one joint more, and a pin does not go into an axle hole.
#[test]
fn an_axle_pin_goes_into_an_axle_hole_by_its_axle() {
    let Some(catalog) = library() else { return };
    let mut w = Workspace::new();
    let liftarm = put(&mut w, catalog, "41677", Pos::new(0, 0, 0));
    let hole = kinds(catalog, "41677", ConnectorKind::AxleHole)[0];
    let middle = hole.position + hole.axis * hole.middle;
    let snap = aim(&w, catalog, "11214", Vec3::new(70.0, 200.0, 140.0), Vec3::new(middle.x, 10.0, middle.z));
    let joint = snap.joint.expect("a joint");
    assert_eq!((joint.mine, joint.theirs), (ConnectorKind::Axle, ConnectorKind::AxleHole), "{snap:?}");
    let id = click(&mut w, catalog, "11214", snap);
    assert!(joined(&w, id, liftarm));
}

/// A plate aimed at a brick's underside goes under it, on the tubes the
/// pointer is on — not on top on the studs the pointer's line runs on to
/// through the brick, though there are more of them there.
#[test]
fn a_plate_aimed_at_a_bricks_underside_goes_under_it() {
    let Some(catalog) = library() else { return };
    for plate in ["15672", "3023b", "3021"] {
        let mut w = Workspace::new();
        let brick = put(&mut w, catalog, "3001", Pos::new(0, 100, 0));
        let snap = aim(&w, catalog, plate, Vec3::new(60.0, -100.0, 150.0), Vec3::new(10.0, 100.0, 10.0));
        assert!(snap.pos.y < 100, "{plate}: under the brick, not on top: {snap:?}");
        let id = click(&mut w, catalog, plate, snap);
        assert!(joined(&w, id, brick), "{plate}");
    }
}

/// A plate held flat, aimed at the stud on a brick's side, turns onto it:
/// held as it was it fitted the stud on top beside it, and that is not
/// where the pointer was.
#[test]
fn a_plate_aimed_at_a_side_stud_turns_onto_it() {
    let Some(catalog) = library() else { return };
    let mut w = Workspace::new();
    let brick = put(&mut w, catalog, "87087", Pos::new(0, 0, 0));
    let side = kinds(catalog, "87087", ConnectorKind::Stud).into_iter().find(|c| c.axis.y.abs() < 0.01).expect("a side stud");
    let eye = side.position + side.axis * 200.0 + Vec3::new(40.0, 60.0, 0.0);
    let snap = aim(&w, catalog, "3024", eye, side.position + side.axis * 2.0);
    let id = click(&mut w, catalog, "3024", snap);
    let on_side = sockets(&w, id).iter().any(|s| s.kind == ConnectorKind::StudTube && s.pos.distance(side.position) < 1.5);
    assert!(on_side, "on the side stud: {snap:?} {:?}", sockets(&w, id));
    assert!(joined(&w, id, brick));
}

/// A handle held along X, aimed at a clip standing up, goes into the clip:
/// held so, it fitted the clip plate's tube by a stud instead.
#[test]
fn a_handle_aimed_at_a_clip_goes_into_it() {
    let Some(catalog) = library() else { return };
    let mut w = Workspace::new();
    let clip_plate = put(&mut w, catalog, "4085c", Pos::new(0, 0, 0));
    let clip = kinds(catalog, "4085c", ConnectorKind::Clip)[0];
    let snap = aim(&w, catalog, "2540", clip.position + Vec3::new(70.0, 200.0, -110.0), clip.position);
    let joint = snap.joint.expect("a joint");
    assert_eq!((joint.mine, joint.theirs), (ConnectorKind::Bar, ConnectorKind::Clip), "{snap:?}");
    let id = click(&mut w, catalog, "2540", snap);
    assert!(joined(&w, id, clip_plate));
}

/// A copy of parts that are put together is put together as they are:
/// pasting a beam with a pin in it, or a beam with an axle through it, is
/// not refused for the pin being in the beam.
#[test]
fn a_pasted_copy_of_a_joint_is_not_refused_for_being_one() {
    let Some(catalog) = library() else { return };
    for joint in ["3673", "3705"] {
        let mut w = Workspace::new();
        let beam = put(&mut w, catalog, "32523", Pos::new(0, 0, 0));
        let snap = aim(&w, catalog, joint, Vec3::new(70.0, 220.0, 140.0), Vec3::new(0.0, 20.0, 0.0));
        let pin = click(&mut w, catalog, joint, snap);
        assert!(joined(&w, pin, beam));
        let clip = litor_build::clip::Clip::capture(w.model(), [beam, pin]);
        let at = litor_build::clip::Landing { offset: Vec3::new(0.0, 0.0, 200.0), step: StepId::FIRST, submodel: litor_model::SubmodelId::ROOT };
        let made = w.paste(catalog, &clip, at).unwrap_or_else(|e| panic!("{joint}: the copy is refused: {e:?}"));
        assert!(joined(&w, made[0], made[1]), "{joint}: the copy is put together too");
    }
}

/// A hole is where the part's bore is. 4019's axle hole is drawn from one
/// face only and was taken to be a beam thick about that face, half of it
/// outside the gear; the side holes of 32324, a Technic brick with an open
/// centre, were one hole 80 deep across the opening, its middle in the
/// hole in the brick — where a pin aimed at either side went.
#[test]
fn a_hole_is_where_the_parts_bore_is() {
    let Some(catalog) = library() else { return };
    let middle = |c: &litor_ldraw::Connector| c.position + c.axis * c.middle;
    let gear = kinds(catalog, "4019", ConnectorKind::AxleHole);
    assert_eq!(gear.len(), 1);
    let (lo, hi) = catalog.mesh(part(catalog, "4019")).bounds();
    let centre = (Vec3::from(lo) + Vec3::from(hi)) * 0.5;
    assert!((middle(&gear[0]) - centre).dot(gear[0].axis).abs() < 1.0, "in the middle of the gear: {:?}", gear[0]);
    for hole in kinds(catalog, "32324", ConnectorKind::PinHole) {
        let m = middle(&hole);
        assert!(m.x.abs() >= 19.0 || m.z.abs() >= 19.0, "a hole in the open centre: {hole:?}");
        assert!(hole.depth <= 30.0, "one wall deep: {hole:?}");
    }
    // And a pin aimed at a side hole goes into it, collar flush on the face.
    let mut w = Workspace::new();
    let brick = put(&mut w, catalog, "32324", Pos::new(0, 0, 0));
    let side = kinds(catalog, "32324", ConnectorKind::PinHole)
        .into_iter()
        .find(|h| h.axis.x.abs() > 0.99 && h.position.z.abs() < 1.0)
        .expect("a side hole");
    let m = middle(&side);
    let out = Vec3::new(m.x.signum(), 0.0, 0.0);
    let face = m + out * side.depth * 0.5;
    let snap = aim(&w, catalog, "2780", face + out * 200.0 + Vec3::new(0.0, 80.0, 60.0), face);
    let id = click(&mut w, catalog, "2780", snap);
    let collar = sockets(&w, id)
        .iter()
        .filter(|s| s.kind == ConnectorKind::Pin && s.axis.x.abs() > 0.99)
        .map(|s| s.pos)
        .min_by(|a, b| a.distance(face).total_cmp(&b.distance(face)))
        .expect("a pin along the hole");
    assert!(collar.distance(face) < 1.0, "collar on the outer face {face}: {collar} {snap:?}");
    assert!(joined(&w, id, brick));
}

// --- Phase 2: the placement rules -----------------------------------------------

/// A 3L beam 32523 lying flat, its middle hole upright, and a pin 3673
/// standing out of that hole's lower face: what the audit puts a hole onto.
fn beam_with_a_standing_pin(w: &mut Workspace, catalog: &Catalog) -> (PartInstanceId, PartInstanceId) {
    let beam = put(w, catalog, "32523", Pos::new(0, 0, 0));
    // 3673 runs along X with its collar 8 up its middle; turned to run
    // along Y, collar on the beam's lower face at y = 20.
    let o = Orientation::ALL
        .into_iter()
        .find(|o| o.apply_f32(Vec3::X).distance(Vec3::Y) < 1e-4 && o.apply_f32(Vec3::Y).distance(Vec3::X) < 1e-4)
        .expect("a lattice turn");
    let at = Vec3::new(0.0, 20.0, 0.0) - o.apply_f32(Vec3::new(0.0, 8.0, 0.0));
    let pin = w
        .add_part(catalog, part(catalog, "3673"), 1, Pos::new(at.x as i32, at.y as i32, at.z as i32), o, StepId::FIRST)
        .expect("the pin goes in");
    assert!(joined(w, pin, beam));
    (beam, pin)
}

/// A wheel over a pin standing in a beam sits on the pin with its hub on
/// the beam. Their boxes overlap round the beam, and the seat was refused
/// under Prevent for that; the parts themselves do not meet.
#[test]
fn a_wheel_onto_a_standing_pin_is_not_refused_for_boxes_that_overlap() {
    let Some(catalog) = library() else { return };
    for wheel in ["46334", "33212", "11953"] {
        let mut w = Workspace::new();
        let (_, pin) = beam_with_a_standing_pin(&mut w, catalog);
        let snap = aim(&w, catalog, wheel, Vec3::new(70.0, 220.0, -110.0), Vec3::new(0.0, 30.0, 0.0));
        let joint = snap.joint.expect("a joint");
        assert_eq!((joint.mine, joint.theirs, joint.onto), (ConnectorKind::PinHole, ConnectorKind::Pin, pin), "{wheel}: {snap:?}");
        let id = click(&mut w, catalog, wheel, snap);
        assert!(joined(&w, id, pin), "{wheel}");
    }
}

/// A pin held so it can only go in from the far face — a tile's pin
/// pointing down, aimed at a beam's hole from underneath — turns and goes
/// in from the face pointed at: it went in from the top, the tile on the
/// far side of the beam from the builder.
#[test]
fn a_pin_held_the_wrong_way_turns_to_go_in_from_the_face_pointed_at() {
    let Some(catalog) = library() else { return };
    for (pin, beam) in [("2460", "32523"), ("4274", "32063")] {
        let mut w = Workspace::new();
        let id_beam = put(&mut w, catalog, beam, Pos::new(0, 0, 0));
        let hole = kinds(catalog, beam, ConnectorKind::PinHole).into_iter().find(|h| h.axis.y.abs() > 0.99).expect("an upright hole");
        let middle = hole.position + hole.axis * hole.middle;
        let underside = middle + Vec3::Y * litor_snap::technic::depth_of(hole.depth) * 0.5;
        let snap = aim(&w, catalog, pin, underside + Vec3::new(70.0, 200.0, 110.0), underside);
        let id = click(&mut w, catalog, pin, snap);
        // In from underneath: the half in the hole starts on the lower face
        // and points up into it.
        let from_below = sockets(&w, id).iter().any(|s| s.kind == ConnectorKind::Pin && s.axis.y < -0.99 && s.pos.distance(underside) < 1.0);
        assert!(from_below, "{pin}: collar on the underside {underside}: {snap:?} {:?}", sockets(&w, id));
        assert!(joined(&w, id, id_beam), "{pin}");
    }
}

/// The pins a part made of others has inside its own holes — a giant's
/// arms pinned into its torso — are in use and not offered: aimed at a
/// beam's hole, the torso went in by one of them.
#[test]
fn a_composite_part_does_not_offer_the_pins_inside_it() {
    let Some(catalog) = library() else { return };
    let mut w = Workspace::new();
    put(&mut w, catalog, "32523", Pos::new(0, 0, 0));
    let eye = Vec3::new(70.0, -200.0, 140.0);
    let ray = Ray { origin: eye, dir: (Vec3::ZERO - eye).normalize() };
    for composite in ["37777c01", "75174c01"] {
        let snap = w.resolve_snap_turning(catalog, &ray, part(catalog, composite), Orientation::IDENTITY, true, 0);
        let by_a_pin = snap.and_then(|s| s.joint).is_some_and(|j| j.mine == ConnectorKind::Pin);
        assert!(!by_a_pin, "{composite}: in by a pin inside it: {snap:?}");
    }
}

/// A part with only tubes, held flat and aimed at a brick's underside, has
/// nothing facing the pointer to go on, and went on top — onto the studs
/// the pointer's line reaches through the brick. Now nothing is offered,
/// and the app puts it on the surface the pointer is on.
#[test]
fn a_part_with_nothing_facing_the_pointer_does_not_go_on_top() {
    let Some(catalog) = library() else { return };
    let mut w = Workspace::new();
    put(&mut w, catalog, "3001", Pos::new(0, 100, 0));
    let eye = Vec3::new(60.0, -100.0, 150.0);
    let at = Vec3::new(10.0, 100.0, 10.0);
    let ray = Ray { origin: eye, dir: (at - eye).normalize() };
    let snap = w.resolve_snap_turning(catalog, &ray, part(catalog, "3068b"), Orientation::IDENTITY, false, 0);
    assert!(snap.is_none_or(|s| s.pos.y > 92), "not on top of the brick: {snap:?}");
}

/// A hole drawn from one face, deeper than a beam, put over a pin, goes on
/// the way round the model counts as joined — its position at the collar,
/// not at the far mouth past the pin's tip, where it was put on and joined
/// to nothing.
#[test]
fn a_deep_hole_over_a_pin_goes_on_the_way_round_it_is_joined() {
    let Some(catalog) = library() else { return };
    for name in ["30373", "88323c01"] {
        let mut w = Workspace::new();
        let (_, pin) = beam_with_a_standing_pin(&mut w, catalog);
        let snap = aim(&w, catalog, name, Vec3::new(70.0, 220.0, -110.0), Vec3::new(0.0, 30.0, 0.0));
        let id = click(&mut w, catalog, name, snap);
        assert!(joined(&w, id, pin), "{name}: {snap:?}");
    }
}
