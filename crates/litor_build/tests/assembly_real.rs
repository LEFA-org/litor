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

/// Aimed at a pin standing in a beam, a part is put on the pin and not on
/// something else in reach: the pin's own hole turned to it, even when
/// Prevent refuses that seat, rather than the beam's free hole beside it
/// by the part's axle, or studs a stud and a half from where the pointer is.
#[test]
fn a_part_aimed_at_a_standing_pin_goes_on_the_pin_not_beside_it() {
    let Some(catalog) = library() else { return };
    for name in ["57796bc02", "4261"] {
        let mut w = Workspace::new();
        let (_, pin) = beam_with_a_standing_pin(&mut w, catalog);
        let at = Vec3::new(0.0, 30.0, 0.0);
        let eye = at + Vec3::new(70.0, 220.0, -110.0);
        let ray = Ray { origin: eye, dir: (at - eye).normalize() };
        let snap = w.resolve_snap_turning(catalog, &ray, part(catalog, name), Orientation::IDENTITY, true, 0).expect("a snap");
        let joint = snap.joint.expect("a joint");
        assert_eq!((joint.theirs, joint.onto), (ConnectorKind::Pin, pin), "{name}: {snap:?}");
    }
}

/// A long pin or a half pin into a thin liftarm, whose hole is shorter than
/// a half of a pin, goes in at the face looked at, from above and from
/// below: its collar flush on that face. It went in from the other one for
/// the length of it that stood out towards the builder.
#[test]
fn a_long_or_half_pin_goes_into_a_thin_liftarm_at_the_face_looked_at() {
    let Some(catalog) = library() else { return };
    let beam = "32063";
    let hole = kinds(catalog, beam, ConnectorKind::PinHole).into_iter().find(|h| h.axis.y.abs() > 0.99).expect("an upright hole");
    assert!(hole.depth < 20.0, "a thin liftarm: {hole:?}");
    let middle = hole.position + hole.axis * hole.middle;
    let (top, bottom) = (middle - Vec3::Y * hole.depth * 0.5, middle + Vec3::Y * hole.depth * 0.5);
    // LDraw's Y is down: the face with the smaller y is the upper one.
    for pin in ["32054", "11214", "65304", "4274", "89678"] {
        for (face, eye) in [(top, top + Vec3::new(70.0, -200.0, -110.0)), (bottom, bottom + Vec3::new(70.0, 200.0, 110.0))] {
            let mut w = Workspace::new();
            let id_beam = put(&mut w, catalog, beam, Pos::new(0, 0, 0));
            let snap = aim(&w, catalog, pin, eye, face);
            let id = click(&mut w, catalog, pin, snap);
            let flush = sockets(&w, id).iter().any(|s| s.kind == ConnectorKind::Pin && s.axis.y.abs() > 0.99 && s.pos.distance(face) < 1.0 && (s.axis.y > 0.0) == (face.y < middle.y));
            assert!(flush, "{pin}: collar on the face looked at {face}: {snap:?} {:?}", sockets(&w, id));
            assert!(joined(&w, id, id_beam), "{pin}");
        }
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

/// A hole deeper than a beam — two beams, a crane arm's, a pin joiner's, a
/// gear's — has a pin in it when half of the pin's half is, not only when
/// the hole's middle is a stud from the collar: flush on a collar, its
/// middle is at the half's tip. The parts were put on and not joined, or
/// not offered at all.
#[test]
fn a_hole_deeper_than_a_beam_is_joined_to_the_pin_in_it() {
    let Some(catalog) = library() else { return };
    for name in ["2350c", "62462", "3590", "4751b", "55981"] {
        let hole = kinds(catalog, name, ConnectorKind::PinHole).iter().map(|h| h.depth).fold(0.0, f32::max);
        assert!(hole > 22.0, "{name}: a deep hole, {hole}");
        // Onto a pin standing in a beam.
        let mut w = Workspace::new();
        let (_, pin) = beam_with_a_standing_pin(&mut w, catalog);
        let snap = aim(&w, catalog, name, Vec3::new(70.0, 220.0, -110.0), Vec3::new(0.0, 30.0, 0.0));
        let id = click(&mut w, catalog, name, snap);
        assert!(joined(&w, id, pin), "{name} onto a pin: {snap:?}");
        // A pin into it.
        let mut w = Workspace::new();
        let base = put(&mut w, catalog, name, Pos::new(0, 0, 0));
        let h = kinds(catalog, name, ConnectorKind::PinHole).into_iter().max_by(|a, b| a.depth.total_cmp(&b.depth)).expect("a hole");
        let at = h.position + h.axis * h.middle;
        let eye = at + h.axis * 200.0 + Vec3::new(40.0, 60.0, 30.0);
        let snap = aim(&w, catalog, "3673", eye, at);
        let id = click(&mut w, catalog, "3673", snap);
        assert!(joined(&w, id, base), "a pin into {name}: {snap:?}");
    }
}

// --- What connectors a part has, phase 2 ----------------------------------------

/// Where a part is drawn, LDraw's origin in the part's own space: what
/// a connector read at a primitive's origin is measured from.
fn origin(catalog: &Catalog, designation: &str) -> Vec3 {
    -Vec3::from(catalog.origin_offset(part(catalog, designation)))
}

/// A ball socket is where a ball fits. The Joint-8 sockets are drawn with a
/// primitive of their own and read at its origin; the rest by hand, and
/// none was read — only the hollows of domes and decorative spheres were.
/// The composite parts with their ball in them say where the socket is.
#[test]
fn a_ball_socket_is_where_its_ball_goes() {
    let Some(catalog) = library() else { return };
    for designation in ["14418", "3730", "32174", "57910", "92911", "39370"] {
        assert_eq!(kinds(catalog, designation, ConnectorKind::Socket).len(), 1, "{designation}");
    }
    assert_eq!(kinds(catalog, "47296", ConnectorKind::Socket).len(), 2, "a double socket");
    for designation in ["92911c01", "39370c01"] {
        let ball = kinds(catalog, designation, ConnectorKind::Ball);
        let socket = kinds(catalog, designation, ConnectorKind::Socket);
        assert_eq!((ball.len(), socket.len()), (1, 1), "{designation}");
        assert!(ball[0].position.distance(socket[0].position) < 1.5, "{designation}: {ball:?} {socket:?}");
    }
    // A dome's hollow, a decorative sphere's: no ball goes in, none comes out.
    for designation in ["6908", "58176", "33176"] {
        assert!(kinds(catalog, designation, ConnectorKind::Socket).is_empty(), "{designation}");
    }
    for designation in ["6254", "95049", "6908"] {
        assert!(kinds(catalog, designation, ConnectorKind::Ball).is_empty(), "{designation}");
    }
}

/// A Joint-8 ball aimed at a Joint-8 socket goes into it and is held there.
#[test]
fn a_ball_aimed_at_a_socket_goes_into_it() {
    let Some(catalog) = library() else { return };
    let mut w = Workspace::new();
    let plate = put(&mut w, catalog, "14418", Pos::new(0, 0, 0));
    let socket = kinds(catalog, "14418", ConnectorKind::Socket)[0];
    let snap = aim(&w, catalog, "14417", socket.position + Vec3::new(120.0, 200.0, 90.0), socket.position);
    let joint = snap.joint.expect("a joint");
    assert_eq!((joint.mine, joint.theirs), (ConnectorKind::Ball, ConnectorKind::Socket), "{snap:?}");
    let id = click(&mut w, catalog, "14417", snap);
    assert!(joined(&w, id, plate));
}

/// An axle drawn with one tip runs back as far as its shaft: 15462, "Axle 5
/// with Stop", was an axle one beam long from its tip.
#[test]
fn an_axle_with_a_stop_is_as_long_as_its_shaft() {
    let Some(catalog) = library() else { return };
    for (designation, long) in [("15462", 98.0), ("24316", 58.0), ("18651", 40.0)] {
        let tips = kinds(catalog, designation, ConnectorKind::Axle);
        assert_eq!(tips.len(), 2, "{designation}: {tips:?}");
        assert!((tips[0].position.distance(tips[1].position) - long).abs() < 1.0, "{designation}: {tips:?}");
        assert!(tips[0].axis.dot(tips[1].axis) < -0.99, "{designation}: the two ends face apart");
    }
}

/// A pin drawn as a whole pin two halves long is two halves: 11214's long
/// side was one.
#[test]
fn a_two_halves_long_pin_is_two_halves() {
    let Some(catalog) = library() else { return };
    let pins = kinds(catalog, "11214", ConnectorKind::Pin);
    assert_eq!(pins.len(), 2, "{pins:?}");
    assert!((pins[0].position.distance(pins[1].position) - 20.0).abs() < 0.5);
}

/// Pin holes drawn by hand — a Technic plate's, half in the plate and half
/// in the tube under it; a gear's — are holes; a minifig leg's socket for
/// its hip and a brick's tubes are not.
#[test]
fn a_pin_hole_drawn_by_hand_is_a_hole() {
    let Some(catalog) = library() else { return };
    let plate = kinds(catalog, "3709b", ConnectorKind::PinHole);
    assert_eq!(plate.len(), 3, "{plate:?}");
    for hole in &plate {
        assert!(hole.axis.y.abs() > 0.99 && (hole.depth - 8.0).abs() < 0.5, "through the plate: {hole:?}");
    }
    assert_eq!(kinds(catalog, "3648b", ConnectorKind::PinHole).len(), 4);
    for designation in ["20461bp00", "3001", "3020", "3062b"] {
        assert!(kinds(catalog, designation, ConnectorKind::PinHole).is_empty(), "{designation}");
    }
}

/// A pin hole and an axle hole on one line are two holes (15108); a pin
/// hole's corner pieces round an axle hole are the axle hole's (2905).
#[test]
fn a_pin_hole_and_an_axle_hole_on_one_line_are_each_what_they_are() {
    let Some(catalog) = library() else { return };
    assert_eq!(kinds(catalog, "15108", ConnectorKind::AxleHole).len(), 1);
    let axle = kinds(catalog, "2905", ConnectorKind::AxleHole);
    assert_eq!(axle.len(), 2, "{axle:?}");
    for a in &axle {
        let on_it = kinds(catalog, "2905", ConnectorKind::PinHole).into_iter().any(|p| (p.position - a.position).reject_from(a.axis).length() < 1.0);
        assert!(!on_it, "a pin hole on the axle hole's line: {a:?}");
    }
}

/// The finger hinges of before the click hinge: 4276's two fingers go
/// between 4275's three, both about the line through their knobs.
#[test]
fn a_finger_hinge_is_read_off_its_primitive() {
    let Some(catalog) = library() else { return };
    let finger = kinds(catalog, "4276b", ConnectorKind::HingeFinger);
    let fork = kinds(catalog, "4275b", ConnectorKind::HingeFork);
    assert_eq!((finger.len(), fork.len()), (1, 1));
    // Where the library draws them, the two at one place.
    let at = |designation: &str, c: &litor_ldraw::Connector| c.position - origin(catalog, designation);
    assert!(at("4276b", &finger[0]).distance(at("4275b", &fork[0])) < 0.5, "{finger:?} {fork:?}");
}

/// A turntable's top goes on its base, turning: the library puts the two
/// halves of one at one origin, and so the pivot.
#[test]
fn a_turntable_top_goes_on_its_base() {
    let Some(catalog) = library() else { return };
    for (top, base) in [("3679", "3680"), ("3404", "3403"), ("32274", "32273")] {
        let t = kinds(catalog, top, ConnectorKind::TurntableTop);
        let b = kinds(catalog, base, ConnectorKind::TurntableBase);
        assert_eq!((t.len(), b.len()), (1, 1), "{top} {base}");
        let at = |designation: &str, c: &litor_ldraw::Connector| c.position - origin(catalog, designation);
        assert!(at(top, &t[0]).distance(at(base, &b[0])) < 0.5, "{top} on {base}");
        assert!(t[0].axis.dot(b[0].axis) < -0.99);
    }
    let mut w = Workspace::new();
    let base = put(&mut w, catalog, "3680", Pos::new(0, 0, 0));
    let pivot = kinds(catalog, "3680", ConnectorKind::TurntableBase)[0];
    let snap = aim(&w, catalog, "3679", pivot.position + Vec3::new(60.0, 220.0, 110.0), pivot.position);
    let joint = snap.joint.expect("a joint");
    assert_eq!((joint.mine, joint.theirs), (ConnectorKind::TurntableTop, ConnectorKind::TurntableBase), "{snap:?}");
    let id = click(&mut w, catalog, "3679", snap);
    assert!(joined(&w, id, base));
}

/// A part with a towball, aimed at the socket on a plate, goes into the
/// socket: it went onto the plate's four studs beside it, more joints than
/// the one the pointer was on.
#[test]
fn a_towball_aimed_at_a_plates_socket_goes_into_it_not_onto_its_studs() {
    let Some(catalog) = library() else { return };
    for ball in ["3731", "15456"] {
        let mut w = Workspace::new();
        let plate = put(&mut w, catalog, "3730", Pos::new(0, 0, 0));
        let socket = kinds(catalog, "3730", ConnectorKind::Socket)[0];
        let snap = aim(&w, catalog, ball, socket.position + Vec3::new(120.0, -200.0, 90.0), socket.position);
        let joint = snap.joint.expect("a joint");
        assert_eq!((joint.mine, joint.theirs), (ConnectorKind::Ball, ConnectorKind::Socket), "{ball}: {snap:?}");
        let id = click(&mut w, catalog, ball, snap);
        assert!(joined(&w, id, plate), "{ball}");
    }
}

/// A ball goes in a socket of its size and no other: a towball is not a
/// Technic ball joint's, and a Technic ball does not go in a towball's
/// socket. The size is the sphere's radius, carried on both connectors.
#[test]
fn a_ball_does_not_go_into_a_socket_of_another_size() {
    let Some(catalog) = library() else { return };
    let size = |d: &str, kind| kinds(catalog, d, kind)[0].depth;
    assert!((size("14417", ConnectorKind::Ball) - 8.0).abs() < 0.01);
    assert!((size("3731", ConnectorKind::Ball) - 8.0).abs() < 0.01);
    assert!((size("32474", ConnectorKind::Ball) - 12.81).abs() < 0.01);
    assert!((size("14418", ConnectorKind::Socket) - 8.0).abs() < 0.01, "the Joint-8 socket primitive");
    assert!((size("3730", ConnectorKind::Socket) - 8.0).abs() < 0.01);
    assert!((size("32174", ConnectorKind::Socket) - 12.81).abs() < 0.01);
    // (ball, plate with the socket, goes in)
    for (ball, plate, fits) in [("14417", "14418", true), ("3731", "3730", true), ("32474", "32174", true), ("32474", "3730", false), ("3731", "32174", false), ("14417", "32174", false)] {
        let mut w = Workspace::new();
        let base = put(&mut w, catalog, plate, Pos::new(0, 0, 0));
        let socket = kinds(catalog, plate, ConnectorKind::Socket)[0];
        let at = socket.position;
        let eye = at + Vec3::new(120.0, 200.0, 90.0);
        let ray = Ray { origin: eye, dir: (at - eye).normalize() };
        let snap = w.resolve_snap_turning(catalog, &ray, part(catalog, ball), Orientation::IDENTITY, true, 0);
        let in_it = snap.and_then(|s| s.joint).is_some_and(|j| (j.mine, j.theirs) == (ConnectorKind::Ball, ConnectorKind::Socket) && j.onto == base);
        assert_eq!(in_it, fits, "{ball} aimed at the socket of {plate}: {snap:?}");
    }
}

/// A wheel with pin holes round its hub, aimed at an axle standing in a
/// beam, goes on: it was turned onto the axle by one of those holes, into
/// the beam, and refused, where it fits by its hub.
#[test]
fn a_wheel_with_pin_holes_round_its_hub_goes_onto_an_axle_and_fits() {
    let Some(catalog) = library() else { return };
    for wheel in ["4266", "3739"] {
        let mut w = Workspace::new();
        let beam = put(&mut w, catalog, "32523", Pos::new(0, 0, 0));
        let standing = aim(&w, catalog, "3705", Vec3::new(70.0, 220.0, 140.0), Vec3::new(0.0, 20.0, 0.0));
        let axle = click(&mut w, catalog, "3705", standing);
        assert!(joined(&w, axle, beam));
        let tips: Vec<Vec3> = sockets(&w, axle).iter().filter(|s| s.kind == ConnectorKind::Axle).map(|s| s.pos).collect();
        let far = *tips.iter().max_by(|a, b| a.y.total_cmp(&b.y)).expect("a tip");
        let at = far - Vec3::Y * 20.0;
        let snap = aim(&w, catalog, wheel, at + Vec3::new(200.0, 60.0, 120.0), at);
        let id = click(&mut w, catalog, wheel, snap);
        assert!(joined(&w, id, axle), "{wheel}: {snap:?}");
    }
}

// --- Axle holes drawn by hand -------------------------------------------------

/// A cross drawn out of rectangles and rings, which no primitive names, is an
/// axle hole where the gear's faces say it is: the one in the middle of
/// 3648a's and 3648b's gears, 19.2 deep, along the way the gear is
/// drawn. And what has the walls and not the hole is none: a fez's ribs,
/// a tow hook's claw, the points of a train track. (The gears 641 to 644,
/// which were listed with them, are round-bored: no cross is drawn in them.)
#[test]
fn a_cross_drawn_by_hand_is_an_axle_hole_and_other_crosses_are_not() {
    let Some(catalog) = library() else { return };
    for gear in ["3648a", "3648b"] {
        let holes = kinds(catalog, gear, ConnectorKind::AxleHole);
        assert_eq!(holes.len(), 1, "{gear}: {holes:?}");
        let h = holes[0];
        let (lo, hi) = catalog.mesh(part(catalog, gear)).bounds();
        assert!(h.axis.z.abs() > 0.99, "{gear}: along the gear's axis, {h:?}");
        assert!((h.depth - 19.2).abs() < 0.3, "{gear}: as deep as the gear is thick, {h:?}");
        assert!(h.position.x.abs() < 0.3 && (h.position.y - (lo[1] + hi[1]) * 0.5).abs() < 0.3, "{gear}: in the middle of the gear, {h:?}");
        assert!((h.position.z + h.axis.z * h.middle - (lo[2] + hi[2]) * 0.5).abs() < 0.5, "{gear}: its middle in the gear's, {h:?}");
    }
    for name in ["3942c", "28598"] {
        // The cones', which the same walls say they have.
        let holes = kinds(catalog, name, ConnectorKind::AxleHole);
        assert_eq!(holes.len(), 1, "{name}: {holes:?}");
    }
    for name in ["85975", "3997c01", "92218", "98590", "16965", "2743", "8043", "641", "642", "643", "644"] {
        let holes = kinds(catalog, name, ConnectorKind::AxleHole);
        assert!(holes.is_empty(), "{name} has no axle hole: {holes:?}");
    }
}

/// An axle goes into the cross of a gear, and a gear goes onto an axle, by
/// the hole read off its faces: a part with a hole it never had is a part
/// nothing fitted.
#[test]
fn an_axle_goes_into_a_gears_drawn_hole_and_a_gear_goes_onto_an_axle() {
    let Some(catalog) = library() else { return };
    for gear in ["3648a", "3648b"] {
        // Axle into gear.
        let hole = kinds(catalog, gear, ConnectorKind::AxleHole)[0];
        let middle = hole.position + hole.axis * hole.middle;
        let face = middle - hole.axis * hole.depth * 0.5;
        for axle in ["3705", "4519", "32073"] {
            let mut w = Workspace::new();
            let base = put(&mut w, catalog, gear, Pos::new(0, 0, 0));
            let snap = aim(&w, catalog, axle, face - hole.axis * 200.0 + Vec3::new(70.0, 100.0, 0.0), face);
            assert_eq!(snap.joint.map(|j| (j.mine, j.theirs)), Some((ConnectorKind::Axle, ConnectorKind::AxleHole)), "{axle} into {gear}: {snap:?}");
            let id = click(&mut w, catalog, axle, snap);
            assert!(joined(&w, id, base), "{axle} into {gear}: {snap:?}");
        }

        // Gear onto an axle standing in a beam.
        let mut w = Workspace::new();
        let beam = put(&mut w, catalog, "32523", Pos::new(0, 0, 0));
        let standing = aim(&w, catalog, "3705", Vec3::new(70.0, 220.0, 140.0), Vec3::new(0.0, 20.0, 0.0));
        let axle = click(&mut w, catalog, "3705", standing);
        assert!(joined(&w, axle, beam));
        let tips: Vec<Vec3> = sockets(&w, axle).iter().filter(|s| s.kind == ConnectorKind::Axle).map(|s| s.pos).collect();
        let far = *tips.iter().max_by(|a, b| a.y.total_cmp(&b.y)).expect("a tip");
        let at = far - Vec3::Y * 20.0;
        let snap = aim(&w, catalog, gear, at + Vec3::new(200.0, 60.0, 120.0), at);
        let id = click(&mut w, catalog, gear, snap);
        assert!(joined(&w, id, axle), "{gear} onto the axle: {snap:?}");
    }
}

/// Where the pointer goes to be on a hole's mouth, on the side the eye looks
/// from: the mouth, as the audit aims.
fn mouth_of(hole: &litor_ldraw::Connector, eye: Vec3) -> Vec3 {
    let middle = hole.position + hole.axis * hole.middle;
    let depth = if hole.depth > 0.5 { hole.depth } else { 20.0 };
    let out = if hole.axis.dot(eye - middle) < 0.0 { -hole.axis } else { hole.axis };
    middle + out * depth * 0.5
}

/// Which joint a part aimed at `at` from `eye` makes, as `(mine, theirs)`,
/// and the connector of the model's it is on (the nearest of `of`'s kind).
fn joint_aimed(w: &Workspace, catalog: &Catalog, designation: &str, eye: Vec3, at: Vec3) -> (SnapPlacement, (ConnectorKind, ConnectorKind)) {
    let snap = aim(w, catalog, designation, eye, at);
    let joint = snap.joint.map(|j| (j.mine, j.theirs)).unwrap_or_else(|| panic!("{designation} from {eye}: no joint: {snap:?}"));
    (snap, joint)
}

/// An axle, or a part with an axle among its connectors, aimed at the mouth
/// of a gear's cross goes into the cross — not into one of the round holes
/// round the hub, which the pointer's line passes a few LDU from deeper in,
/// and not the studs of the hollow stud the cross is in. A pin aimed at the
/// round hole goes into it all the same.
#[test]
fn an_axle_aimed_at_a_hub_goes_into_the_cross_not_a_hole_beside_it() {
    let Some(catalog) = library() else { return };
    let eyes = [Vec3::new(110.0, 102.0, -200.0), Vec3::new(-90.0, 82.0, 200.0), Vec3::new(30.0, 40.0, -220.0)];
    // The axle pins have a pin at one end and an axle at the other: aimed at
    // the cross it is the axle that goes in. 22961 and 5713 are an axle with
    // a perpendicular pin hole, whose axle end is read as a tube as well.
    let axles = ["3705", "4519", "32073", "3749", "43093", "11214", "18651", "65249", "22961", "5713"];
    for gear in ["3648a", "3648b"] {
        let hole = kinds(catalog, gear, ConnectorKind::AxleHole)[0];
        for axle in axles {
            for eye in eyes {
                let mut w = Workspace::new();
                let base = put(&mut w, catalog, gear, Pos::new(0, 0, 0));
                let (snap, joint) = joint_aimed(&w, catalog, axle, eye, mouth_of(&hole, eye));
                assert_eq!(joint, (ConnectorKind::Axle, ConnectorKind::AxleHole), "{axle} at the hub of {gear} from {eye}: {snap:?}");
                let id = click(&mut w, catalog, axle, snap);
                assert!(joined(&w, id, base), "{axle} in {gear} from {eye}");
                // In the cross: an axle of the part on the hole's line.
                let middle = hole.position + hole.axis * hole.middle;
                assert!(
                    sockets(&w, id).iter().any(|s| s.kind == ConnectorKind::Axle && s.axis.dot(hole.axis).abs() > 0.99 && (middle - s.pos).reject_from(hole.axis).length() < 1.5),
                    "{axle} through the cross of {gear} from {eye}"
                );
            }
        }
        // And a pin or an axle pin aimed at one of the gear's round holes goes
        // into that hole by its pin.
        for hole in kinds(catalog, gear, ConnectorKind::PinHole) {
            for pin in ["3673", "2780", "3749", "43093"] {
                let eye = Vec3::new(40.0, 60.0, -200.0);
                let mut w = Workspace::new();
                let base = put(&mut w, catalog, gear, Pos::new(0, 0, 0));
                let (snap, joint) = joint_aimed(&w, catalog, pin, eye, mouth_of(&hole, eye));
                assert_eq!(joint, (ConnectorKind::Pin, ConnectorKind::PinHole), "{pin} at a round hole of {gear}: {snap:?}");
                let id = click(&mut w, catalog, pin, snap);
                assert!(joined(&w, id, base), "{pin} in a round hole of {gear}");
            }
        }
    }
    // The hollow stud of the cone, from above, where the stud and the cross
    // are one place: a part with tubes and an axle goes onto the axle hole
    // by its axle, which is what the pointer is on.
    let cone = kinds(catalog, "3942c", ConnectorKind::AxleHole)[0];
    for axle in ["3705", "22961", "5713", "98135"] {
        let eye = Vec3::new(50.0, 240.0, -90.0);
        let mut w = Workspace::new();
        let base = put(&mut w, catalog, "3942c", Pos::new(0, 0, 0));
        let (snap, joint) = joint_aimed(&w, catalog, axle, eye, mouth_of(&cone, eye));
        assert_eq!(joint, (ConnectorKind::Axle, ConnectorKind::AxleHole), "{axle} at the cone: {snap:?}");
        let id = click(&mut w, catalog, axle, snap);
        assert!(joined(&w, id, base), "{axle} in the cone");
    }
    // The motorcycles' wheel hole, drawn by hand: an axle aimed at it goes in.
    for bike in ["52035c01", "85983c01"] {
        let hole = kinds(catalog, bike, ConnectorKind::AxleHole)[0];
        for axle in ["3705", "3749"] {
            let eye = hole.position + hole.axis * 220.0 + Vec3::new(40.0, 60.0, 30.0);
            let mut w = Workspace::new();
            let base = put(&mut w, catalog, bike, Pos::new(0, 0, 0));
            let (snap, joint) = joint_aimed(&w, catalog, axle, eye, mouth_of(&hole, eye));
            assert_eq!(joint, (ConnectorKind::Axle, ConnectorKind::AxleHole), "{axle} at the wheel of {bike}: {snap:?}");
            let id = click(&mut w, catalog, axle, snap);
            assert!(joined(&w, id, base), "{axle} in the wheel of {bike}");
        }
    }
}

/// The pins of the wheel rims drawn with `connect.dat` — three of them, on
/// the hub's back — are read where that primitive is placed: at the collar,
/// the shaft running out along the axis to the tip 20 LDU on. Not the
/// "tip read" they were wondered to be: the shaft is where the axis goes
/// and nothing of it is behind the collar.
#[test]
fn the_pins_of_a_wheel_rim_are_read_at_their_collar() {
    let Some(catalog) = library() else { return };
    for rim in ["37383", "5428", "68577", "73389", "73398"] {
        let id = part(catalog, rim);
        let pins = kinds(catalog, rim, ConnectorKind::Pin);
        assert_eq!(pins.len(), 3, "{rim}: three pins");
        let mesh = catalog.mesh(id);
        let faces: Vec<[Vec3; 3]> = mesh.indices.chunks_exact(3).map(|t| [0, 1, 2].map(|k| Vec3::from(mesh.vertices[t[k] as usize].position))).collect();
        for pin in pins {
            // Faces of the pin's shaft, as far out from the line as its
            // radius, and where along the line they run.
            let along = |p: Vec3| (p - pin.position).dot(pin.axis);
            let near = |p: Vec3| (p - pin.position).reject_from(pin.axis).length() <= 4.3;
            let shaft: Vec<(f32, f32)> = faces
                .iter()
                .filter(|t| t.iter().all(|p| near(*p)))
                .map(|t| (t.iter().map(|p| along(*p)).fold(f32::MAX, f32::min), t.iter().map(|p| along(*p)).fold(f32::MIN, f32::max)))
                .collect();
            // The shaft starts at the collar and runs out to the tip, and
            // nothing of it crosses the collar's plane.
            let ahead: Vec<&(f32, f32)> = shaft.iter().filter(|(a, _)| *a >= -0.5).collect();
            let lo = ahead.iter().map(|(a, _)| *a).fold(f32::MAX, f32::min);
            let hi = ahead.iter().map(|(_, b)| *b).fold(f32::MIN, f32::max);
            assert!(lo.abs() < 0.5, "{rim}: the shaft starts at the collar: {lo} at {pin:?}");
            assert!((hi - 20.0).abs() < 0.5, "{rim}: the tip 20 out from the collar: {hi} at {pin:?}");
            assert!(!shaft.iter().any(|(a, b)| *a < -0.5 && *b > 0.5), "{rim}: no shaft through the collar's plane, at {pin:?}");
        }
    }
}

// --- Hollow parts, and axles off a part's axes --------------------------------

/// The cone 3942c is hollow and open at its foot, its cross in the roof 36
/// LDU in. Aimed at from below through the opening, the pointer's line goes
/// in with nothing in the way until it meets the roof; the cursor, where it
/// meets the cone's *box*, is at the foot, and the line cut 20 LDU on from
/// it never reached the cross: the bar hole of the hollow stud, nearer where
/// the line was cut, took the part by a bar. The line runs to the part's
/// first face and the cross is what is pointed at.
#[test]
fn an_axle_aimed_up_into_the_open_cone_goes_into_the_cross() {
    let Some(catalog) = library() else { return };
    let cross = kinds(catalog, "3942c", ConnectorKind::AxleHole)[0];
    // The audit's second eye, and two more through the opening.
    let eyes = [Vec3::new(-60.0, -160.0, 40.0), Vec3::new(20.0, -200.0, -30.0), Vec3::new(-8.0, -120.0, 10.0)];
    // Parts with an axle that also have a bar or tubes: the ones that took
    // the hollow stud's bar hole.
    let parts = ["3705", "22961", "5713", "127c01-f1", "3443ac01", "15107", "32559", "54824", "7222", "48085", "55706"];
    for part in parts {
        for eye in eyes {
            let mut w = Workspace::new();
            let base = put(&mut w, catalog, "3942c", Pos::new(0, 0, 0));
            let (snap, joint) = joint_aimed(&w, catalog, part, eye, mouth_of(&cross, eye));
            assert_eq!(joint, (ConnectorKind::Axle, ConnectorKind::AxleHole), "{part} up into the cone from {eye}: {snap:?}");
            let id = click(&mut w, catalog, part, snap);
            assert!(joined(&w, id, base), "{part} in the cone from {eye}");
        }
    }
    // The faces' say: a ray that goes through the opening meets the roof 30
    // LDU or more further than the foot's box, and one that misses the cone
    // meets nothing.
    let mut w = Workspace::new();
    let id = put(&mut w, catalog, "3942c", Pos::new(0, 0, 0));
    let at = Vec3::new(0.0, 36.0, 0.0);
    let eye = eyes[0];
    let ray = Ray { origin: eye, dir: (at - eye).normalize() };
    let (foot, roof) = (w.pick_box(catalog, &ray).expect("the box").t, w.sight_depth(catalog, &ray, id).expect("a face"));
    assert!(roof > foot + 30.0, "box {foot}, first face {roof}");
    let wide = Ray { origin: Vec3::new(300.0, -160.0, 0.0), dir: Vec3::Y };
    assert!(w.sight_depth(catalog, &wide, id).is_none());
}

/// A part whose axle is not on its own axes — the pneumatic valves' at 30
/// degrees, the palm tree's base at 15, a shield holder's — is turned by no
/// lattice rotation onto the cross of a gear. The turn that does is worked
/// out from the two lines: its axle runs along the cross exactly, the part
/// is placed off the grid and joined, and a part whose axles are on its axes
/// stays on the grid as it was.
#[test]
fn a_part_with_an_axle_off_its_axes_is_turned_onto_the_cross_exactly() {
    let Some(catalog) = library() else { return };
    let eyes = [Vec3::new(110.0, 102.0, -200.0), Vec3::new(-90.0, 82.0, 200.0), Vec3::new(30.0, 40.0, -220.0)];
    let hole = kinds(catalog, "3648b", ConnectorKind::AxleHole)[0];
    let middle = hole.position + hole.axis * hole.middle;
    for part in ["4694c01-f2", "19474-f2", "47223a-f2", "30338", "47474"] {
        for eye in eyes {
            let mut w = Workspace::new();
            let base = put(&mut w, catalog, "3648b", Pos::new(0, 0, 0));
            let (snap, joint) = joint_aimed(&w, catalog, part, eye, mouth_of(&hole, eye));
            assert_eq!(joint, (ConnectorKind::Axle, ConnectorKind::AxleHole), "{part} at the cross from {eye}: {snap:?}");
            let turned = snap.exact.transform().cols;
            assert!(snap.exact.is_free() && !turned[..3].iter().flatten().all(|v| (v - v.round()).abs() < 1e-3), "{part}: turned off the lattice: {snap:?}");
            let id = click(&mut w, catalog, part, snap);
            assert!(joined(&w, id, base), "{part} in the cross from {eye}");
            let on_it: Vec<Socket> = sockets(&w, id)
                .into_iter()
                .filter(|s| s.kind == ConnectorKind::Axle && s.axis.dot(hole.axis).abs() > 0.9999 && (middle - s.pos).reject_from(hole.axis).length() < 0.05)
                .collect();
            assert!(!on_it.is_empty(), "{part} from {eye}: no axle of it exactly on the cross's line: {:?}", sockets(&w, id));
        }
    }
    // On its axes already: turned by a lattice rotation, as before (its
    // place may be off the grid by a fraction, as an axle's shoulder is).
    for part in ["3705", "3749", "22961"] {
        let eye = eyes[0];
        let mut w = Workspace::new();
        put(&mut w, catalog, "3648b", Pos::new(0, 0, 0));
        let snap = aim(&w, catalog, part, eye, mouth_of(&hole, eye));
        let turned = snap.exact.transform().cols;
        assert!(turned[..3].iter().flatten().all(|v| (v - v.round()).abs() < 1e-3), "{part} stays on the lattice: {snap:?}");
    }
}

/// A part whose seat on a standing pin runs into the beam the way the
/// engine ranks it first goes on rolled about the pin or by another of its
/// holes, where one of those fits: sensors and other boxes whose body meets
/// the beam from one side and not from another. It was shown refused, with
/// a seat that fits on offer.
#[test]
fn a_refused_seat_on_a_standing_pin_is_rolled_to_one_that_fits() {
    let Some(catalog) = library() else { return };
    for name in ["ms1034", "95652", "53793c01"] {
        let mut w = Workspace::new();
        let (_, pin) = beam_with_a_standing_pin(&mut w, catalog);
        let snap = aim(&w, catalog, name, Vec3::new(70.0, 220.0, -110.0), Vec3::new(0.0, 30.0, 0.0));
        let joint = snap.joint.expect("a joint");
        assert_eq!((joint.mine, joint.theirs, joint.onto), (ConnectorKind::PinHole, ConnectorKind::Pin, pin), "{name}: {snap:?}");
        assert!(snap.valid, "{name}: a seat that fits is offered: {snap:?}");
        let id = click(&mut w, catalog, name, snap);
        assert!(joined(&w, id, pin), "{name}");
    }
}

/// Looking further for a seat is not letting a part into another: a part
/// put where the beam is runs into it and is refused, whatever the engine
/// searches.
#[test]
fn a_part_that_really_overlaps_the_beam_is_still_refused() {
    let Some(catalog) = library() else { return };
    let mut w = Workspace::new();
    let (beam, _) = beam_with_a_standing_pin(&mut w, catalog);
    let beam_at = w.model().get(beam).expect("the beam").placement;
    for name in ["3001", "3020", "32524"] {
        assert!(!w.blockers_placed(catalog, part(catalog, name), beam_at).is_empty(), "{name} on the beam's own place is in the way");
        assert!(w.add_part_placed(catalog, part(catalog, name), 4, beam_at, StepId::FIRST).is_err(), "{name} on the beam's own place is refused");
    }
    // A beam sunk half its height into the first.
    let sunk = litor_model::Placement::Grid { pos: Pos::new(0, 8, 0), orient: Orientation::IDENTITY };
    assert!(!w.blockers_placed(catalog, part(catalog, "32523"), sunk).is_empty(), "a beam sunk into a beam runs into it");
}

// --- Phase 7: wheels, tyres and hubs over a pin ---------------------------------

/// How deep, in LDU, the placed part's faces go into the other's; the
/// collision check's own meetings, deeper than a press fit or not.
fn deepest_meeting(w: &Workspace, catalog: &Catalog, name: &str, snap: &SnapPlacement, other: PartInstanceId) -> f32 {
    let mut me = litor_model::PartInstance::on_grid(PartInstanceId(u64::MAX), part(catalog, name), 0, Pos::new(0, 0, 0), Orientation::IDENTITY, StepId::FIRST);
    me.placement = snap.exact;
    let other = w.model().get(other).expect("the other part");
    litor_build::inspect::meetings(catalog, &me, other, litor_build::surface::Tolerance::PARTS, 256).iter().map(|m| m.depth).fold(0.0, f32::max)
}

/// Wheel rims with pegholes sit their holes 18 LDU (22253, 6595c02), 17
/// (23800c01) or 7.5 (32077, 44292) inside the lip of a dish; on a pin that
/// stands out of a 3L beam the beam would lie in the dish, and it is 58 LDU
/// long and 18 wide: it goes through the lip or the barrel in every roll
/// about the pin and by every hole. Measured with the probe's ray-parity
/// estimator (`VOLUME=1`) the least a seat of each overlaps is 450-1,340 LDU
/// cubed, and the faces meet 3 to 6.5 LDU deep, 2 to 4 times the press fit.
/// The refusal is right and must stay: nothing the search does gets round it.
#[test]
fn a_rim_whose_dish_is_too_small_for_the_beam_stays_refused() {
    let Some(catalog) = library() else { return };
    for name in ["22253", "23800c01", "32077", "44292", "6595c02"] {
        let mut w = Workspace::new();
        let (beam, pin) = beam_with_a_standing_pin(&mut w, catalog);
        let snap = aim(&w, catalog, name, Vec3::new(70.0, 220.0, -110.0), Vec3::new(0.0, 30.0, 0.0));
        let joint = snap.joint.expect("a joint");
        assert_eq!((joint.mine, joint.theirs, joint.onto), (ConnectorKind::PinHole, ConnectorKind::Pin, pin), "{name}: {snap:?}");
        assert!(!snap.valid, "{name}: refused under Prevent: {snap:?}");
        assert!(!w.blockers_placed(catalog, part(catalog, name), snap.exact).is_empty(), "{name}: the beam is in the way");
        assert!(w.add_part_placed(catalog, part(catalog, name), 4, snap.exact, StepId::FIRST).is_err(), "{name}: the click is refused");
        let depth = deepest_meeting(&w, catalog, name, &snap, beam);
        assert!(depth > 2.0, "{name}: the faces go {depth:.1} LDU into each other, not a press fit");
    }
}

/// The troll arms 60672c02 and 60673c03p01 have 5 to 6 LDU of body, a patch
/// 28 by 23 wide, beyond the mouth of their pin hole, and the connector
/// 89650 has four posts, cylinders of radius 9, 20 LDU off its pin hole and
/// 10 long: on a pin standing out of the side of a Technic brick 3700 the
/// arms go 6 LDU into the brick (865 LDU cubed by the ray-parity estimate)
/// and the lowest post 2.8 LDU into its bottom wall (112 LDU cubed, deeper
/// than the 1.75 press fit). Real overlaps, so refused whichever roll the
/// engine tries.
#[test]
fn a_socket_and_a_post_that_run_into_the_brick_stay_refused() {
    let Some(catalog) = library() else { return };
    for (name, least) in [("60672c02", 4.0), ("60673c03p01", 4.0), ("89650", 2.0)] {
        let mut w = Workspace::new();
        let brick = put(&mut w, catalog, "3700", Pos::new(0, 0, 0));
        let pinned = aim(&w, catalog, "3673", Vec3::new(-110.0, 84.0, 210.0), Vec3::new(0.0, 14.0, 10.0));
        let pin = click(&mut w, catalog, "3673", pinned);
        assert!(joined(&w, pin, brick));
        let snap = aim(&w, catalog, name, Vec3::new(-110.0, 84.0, 210.0), Vec3::new(0.0, 14.0, 10.0));
        let joint = snap.joint.expect("a joint");
        assert_eq!((joint.mine, joint.theirs, joint.onto), (ConnectorKind::PinHole, ConnectorKind::Pin, pin), "{name}: {snap:?}");
        assert!(!snap.valid, "{name}: refused under Prevent: {snap:?}");
        assert!(w.add_part_placed(catalog, part(catalog, name), 4, snap.exact, StepId::FIRST).is_err(), "{name}: the click is refused");
        let depth = deepest_meeting(&w, catalog, name, &snap, brick);
        assert!(depth >= least, "{name}: the faces go {depth:.1} LDU into each other");
    }
}

/// The hub 92909 has three pins round its axle hole. Aimed at an axle that
/// stands in a beam, the engine's first seat is the one that puts a pin of
/// it into the beam's next hole as well: the probe called it "onto another
/// part" because the joint it names first is the pin's. It is on the axle
/// all the same, joined, and stands flush on the beam where the other seat
/// of the axle alone sinks the hub five LDU in.
#[test]
fn a_hub_with_pins_aimed_at_an_axle_in_a_beam_is_on_the_axle_and_fits() {
    let Some(catalog) = library() else { return };
    for eye in [Vec3::new(70.0, -200.0, 110.0), Vec3::new(0.0, -200.0, -120.0), Vec3::new(-60.0, -160.0, 40.0)] {
        let mut w = Workspace::new();
        let beam = put(&mut w, catalog, "32523", Pos::new(0, 0, 0));
        let standing = aim(&w, catalog, "3705", Vec3::new(70.0, 220.0, 140.0), Vec3::new(0.0, 20.0, 0.0));
        let axle = click(&mut w, catalog, "3705", standing);
        assert!(joined(&w, axle, beam));
        let tips: Vec<Vec3> = sockets(&w, axle).iter().filter(|s| s.kind == ConnectorKind::Axle).map(|s| s.pos).collect();
        let near = *tips.iter().min_by(|a, b| a.y.total_cmp(&b.y)).expect("a tip");
        let snap = aim(&w, catalog, "92909", eye, near);
        assert!(snap.valid && snap.joints >= 2, "the seat is not refused, and holds the axle and a pin: {snap:?}");
        let id = click(&mut w, catalog, "92909", snap);
        assert!(joined(&w, id, axle), "from {eye}: on the axle: {snap:?}");
    }
}

// --- Hubs, wheels and the like: a pattern of pins and holes ----------------

/// The pins and axles joined between two placed parts.
fn threads(w: &Workspace, catalog: &Catalog, a: PartInstanceId, b: PartInstanceId) -> usize {
    let inst = w.model().get(a).expect("placed");
    let local = litor_build::connect::PartConnectors::connectors(catalog, inst.part);
    let mine = litor_build::connect::world_sockets(inst, &local);
    litor_build::connect::joins(w.sockets(), &mine)
        .into_iter()
        .filter(|m| matches!(m.male.1, ConnectorKind::Pin | ConnectorKind::Axle))
        .filter(|m| (m.male.0 == a && m.female.0 == b) || (m.male.0 == b && m.female.0 == a))
        .count()
}

/// `held` aimed at `at` on `fixed` (at the origin) from each of `eyes`: every
/// seat is valid, takes all `n` of the pattern at once, and the click joins
/// them all.
fn seats_whole_pattern(catalog: &Catalog, fixed: &str, held: &str, at: Vec3, eyes: &[Vec3], n: usize) {
    for eye in eyes {
        let mut w = Workspace::new();
        let base = put(&mut w, catalog, fixed, Pos::new(0, 0, 0));
        let snap = aim(&w, catalog, held, *eye, at);
        assert!(snap.valid, "{held} on {fixed} from {eye}: refused under Prevent: {snap:?}");
        assert_eq!(snap.joints, n, "{held} on {fixed} from {eye}: the engine seats {} of {n}: {snap:?}", snap.joints);
        let id = click(&mut w, catalog, held, snap);
        assert_eq!(threads(&w, catalog, id, base), n, "{held} on {fixed} from {eye}: {n} pins joined after the click: {snap:?}");
    }
}

/// The report: the Technic Racing wheel 22969a (three pin holes round its
/// axle hole) and the steering hub 46490c01 (three pins). The pattern is
/// its own mirror image, so held the way the user holds it two of the hub's
/// pins fit two of the holes and the third stands on the wheel: "the three
/// pins do not go in". Held either way round and aimed at any of the three
/// it seats all three, from the face with the spokes and from the dish.
#[test]
fn a_wheel_and_the_hub_with_three_pins_go_together_all_three_either_way_round() {
    let Some(catalog) = library() else { return };
    // The wheel held, aimed at the hub's pins (they point -z, at 38, 68, 38 up).
    let pins = [Vec3::new(-17.3205, 38.0, -24.5), Vec3::new(0.0, 68.0, -24.5), Vec3::new(17.3205, 38.0, -24.5)];
    for pin in pins {
        let eyes = [pin + Vec3::new(110.0, 70.0, -200.0), pin + Vec3::new(-40.0, 60.0, -200.0), pin + Vec3::new(60.0, 150.0, -200.0)];
        seats_whole_pattern(catalog, "46490c01", "22969a", pin, &eyes, 3);
    }
    // The hub held, aimed at the wheel's holes: from the face with the
    // spokes, and from the dish, 60 LDU behind the box the line enters.
    let holes = [Vec3::new(-17.3205, 86.0, 0.0), Vec3::new(0.0, 56.0, 0.0), Vec3::new(17.3205, 86.0, 0.0)];
    for mouth in holes {
        let eyes = [mouth + Vec3::new(-110.0, 70.0, 190.0), mouth + Vec3::new(40.0, -30.0, 190.0), mouth + Vec3::new(70.0, 50.0, -200.0)];
        seats_whole_pattern(catalog, "22969a", "46490c01", mouth, &eyes, 3);
    }
}

/// The same for another hub and rim whose pins and pegholes are the one
/// pattern: 92909 and 23800c01.
#[test]
fn another_hub_and_rim_go_together_all_three_either_way_round() {
    let Some(catalog) = library() else { return };
    let pins = [Vec3::new(-17.3205, 18.0, -13.0), Vec3::new(0.0, 48.0, -13.0), Vec3::new(17.3205, 18.0, -13.0)];
    for pin in pins {
        let eyes = [pin + Vec3::new(110.0, 70.0, -200.0), pin + Vec3::new(-137.0, 0.0, -200.0)];
        seats_whole_pattern(catalog, "92909", "23800c01", pin, &eyes, 3);
    }
}
