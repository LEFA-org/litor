//! What the rig audit found auto-rigging getting wrong, put right and held
//! there: parts put together as the pointer puts them (or, for the rotation
//! disk, where a real model stood them), the rig built from the result as the
//! app builds it, and what Pose would offer checked against what the
//! connectors say. Each is a representative of a cause
//! `cargo probe assembly_audit -- rig-audit` counted.
//!
//! Skips itself without a library.

use glam::Vec3;
use litor_build::pivot::PivotKind;
use litor_build::rig::Rig;
use litor_build::{Ray, Workspace};
use litor_ldraw::ConnectorKind;
use litor_model::{Orientation, PartId, PartInstanceId, Placement, Pos, StepId, Transform};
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

/// The eyes a target is aimed at from.
fn eyes(target: &Socket) -> Vec<Vec3> {
    let a = target.axis.normalize_or(Vec3::Y);
    let side = if a.y.abs() > 0.9 { Vec3::X } else { Vec3::Y };
    let other = a.cross(side).normalize();
    let mut out = vec![target.pos + (a * 200.0 + side * 70.0 + other * 110.0), target.pos + (a * 200.0 - side * 60.0 + other * 40.0)];
    match target.kind {
        ConnectorKind::PinHole | ConnectorKind::AxleHole => out.push(target.pos + (-a * 200.0 + side * 50.0 - other * 90.0)),
        _ if !target.kind.axis_is_directional() => {
            let flat = Vec3::new(-a.x, 0.0, -a.z).normalize_or(Vec3::X);
            out.push(target.pos + flat * 200.0 + Vec3::new(0.0, 120.0, 0.0) + other.cross(Vec3::Y).normalize_or_zero() * 40.0);
        }
        _ => out.push(target.pos + (a * 200.0 + other * -120.0)),
    }
    out
}

fn aim_point(target: &Socket, eye: Vec3) -> Vec3 {
    match target.kind {
        ConnectorKind::PinHole | ConnectorKind::AxleHole => {
            let middle = target.pos + target.axis * target.middle;
            let depth = if target.depth > 0.5 { target.depth } else { 20.0 };
            let out = if target.axis.dot(eye - middle) < 0.0 { -target.axis } else { target.axis };
            middle + out * depth * 0.5
        }
        ConnectorKind::Stud => target.pos + target.axis * 2.0,
        _ => target.pos,
    }
}

fn joined(w: &Workspace, a: PartInstanceId, b: PartInstanceId) -> bool {
    w.relations().iter().any(|r| r.state == litor_build::connect::RelationState::Confirmed && (r.parts == (a, b) || r.parts == (b, a)))
}

/// `partner` alone at the origin, and `designation` put on its first
/// connector of kind `theirs` by the way the pointer does it.
fn seated(catalog: &Catalog, partner: &str, designation: &str, mine: ConnectorKind, theirs: ConnectorKind) -> (Workspace, PartInstanceId, PartInstanceId) {
    let mut w = Workspace::new();
    let base = put(&mut w, catalog, partner, Pos::new(0, 0, 0));
    let mut targets: Vec<Socket> = w.sockets().of_owner(base).map(|(_, s)| *s).filter(|s| s.kind == theirs).collect();
    targets.sort_by(|a, b| (a.pos.x, a.pos.y, a.pos.z).partial_cmp(&(b.pos.x, b.pos.y, b.pos.z)).unwrap());
    let target = *targets.first().unwrap_or_else(|| panic!("{partner} has a {theirs:?}"));
    for eye in eyes(&target) {
        let at = aim_point(&target, eye);
        let ray = Ray { origin: eye, dir: (at - eye).normalize() };
        let Some(snap) = w.resolve_snap_turning(catalog, &ray, part(catalog, designation), Orientation::IDENTITY, true, 0) else { continue };
        if !snap.valid || !snap.joint.is_some_and(|j| j.onto == base && j.mine == mine && j.theirs == theirs) {
            continue;
        }
        let Ok(id) = w.add_part_placed(catalog, part(catalog, designation), 4, snap.exact, StepId::FIRST) else { continue };
        if joined(&w, id, base) {
            return (w, id, base);
        }
        w.retract(catalog);
    }
    panic!("{designation} cannot be put on {partner}'s {theirs:?}");
}

/// The joint between the pieces two parts are in, if one.
fn joint_between(rig: &Rig, a: PartInstanceId, b: PartInstanceId) -> Option<litor_build::rig::Joint> {
    let (sa, sb) = (rig.segment_of(a)?, rig.segment_of(b)?);
    rig.joints.iter().find(|j| (j.parent == sa && j.child == sb) || (j.parent == sb && j.child == sa)).copied()
}

fn off_line(p: Vec3, on: Vec3, axis: Vec3) -> f32 {
    let d = p - on;
    let axis = axis.normalize();
    (d - axis * d.dot(axis)).length()
}

// --- the screenshot: a rotation disk, and the arm clicked into its ring -------

/// A column-major 4 x 4, as the probe prints a part's transform.
fn free(m: [f32; 16]) -> Placement {
    Placement::Free(Transform { cols: [[m[0], m[1], m[2]], [m[4], m[5], m[6]], [m[8], m[9], m[10]], [m[12], m[13], m[14]]] })
}

/// The shoulder of a droid built with a Technic Rotation Joint Disk: the disk
/// with its ring along a line 15° off upright, and the arm — a Technic brick
/// with holes — held by two Click Rotation Pins whose click ends sit in the
/// two ends of the ring and whose friction ends go through the brick's holes.
/// Placed as the model had them, to the digit.
///
/// What Pose made of it: a joint about a line read off where the two boxes
/// overlap (straight along Z, 90° from the ring), and the second pin a piece
/// of one part with a joint of its own, which turned nothing but itself.
#[test]
fn an_arm_clicked_into_a_rotation_disk_turns_about_the_ring_and_leaves_no_loose_pin() {
    let Some(catalog) = library() else { return };
    let mut w = Workspace::new();
    let at = |w: &mut Workspace, designation: &str, m: [f32; 16]| {
        w.add_part_placed(catalog, part(catalog, designation), 4, free(m), StepId::FIRST).unwrap_or_else(|e| panic!("{designation}: {e:?}"))
    };
    let disk = at(&mut w, "79505", [-0.25882, 0.96593, 0.0, 0.0, -0.0, 0.0, -1.0, 0.0, -0.96593, -0.25882, 0.0, 0.0, 512.1668, 710.9119, -109.11582, 1.0]);
    let pin_a = at(&mut w, "47455", [-0.25, -0.06699, 0.96593, 0.0, 0.25882, -0.96593, -0.0, 0.0, 0.93301, 0.25, 0.25882, 0.0, 500.49133, 742.9827, -114.80771, 1.0]);
    let pin_b = at(&mut w, "47455", [-0.25, -0.06699, 0.96593, 0.0, -0.25882, 0.96593, -0.0, 0.0, -0.93301, -0.25, -0.25882, 0.0, 518.09106, 677.29987, -114.80771, 1.0]);
    let arm = at(&mut w, "3701", [0.25882, -0.96593, 0.0, 0.0, 0.93301, 0.25, 0.25882, 0.0, -0.25, -0.06699, 0.96593, 0.0, 491.60373, 705.40173, -100.56165, 1.0]);
    let rig = w.rig(catalog);

    // The arm is one piece with both pins: neither is a piece of its own.
    let arm_piece = rig.segment_of(arm).expect("the arm is in a piece");
    assert_eq!(rig.segment_of(pin_a), Some(arm_piece), "the first click pin is the arm's");
    assert_eq!(rig.segment_of(pin_b), Some(arm_piece), "the second click pin is the arm's");
    assert_eq!(rig.segments.len(), 2, "the disk, and the arm with its pins: {:?}", rig.segments);
    assert_eq!(rig.joints.len(), 1, "one joint, between them: {:?}", rig.joints);

    // The disk and the arm are two, and joined about the ring: the line the
    // two click ends share, 15° off upright.
    assert_ne!(rig.segment_of(disk), Some(arm_piece));
    let joint = joint_between(&rig, disk, arm).expect("the arm hangs from the disk by a joint");
    let ring = Vec3::new(-0.25882, 0.96593, 0.0);
    assert!(joint.axis.dot(ring).abs() >= 0.99, "it turns about {:?}, not the ring {ring:?}", joint.axis);
    let on_ring = Vec3::new(512.17, 710.91, -125.9);
    assert!(off_line(joint.pivot, on_ring, ring) <= 1.0, "its pivot {:?} is off the ring", joint.pivot);
}

// --- balls --------------------------------------------------------------------

/// A ball joint turns about the ball. The pivot used to be where the boxes of
/// the two parts overlap, which on Joint-8 plates is up to 22 LDU from it.
#[test]
fn a_ball_in_its_socket_is_the_pivot_of_its_joint() {
    let Some(catalog) = library() else { return };
    for (partner, ball) in [("14418", "22890"), ("14418", "14417"), ("14418", "22484")] {
        let (w, ball_id, socket_id) = seated(catalog, partner, ball, ConnectorKind::Ball, ConnectorKind::Socket);
        let rig = w.rig(catalog);
        let joint = joint_between(&rig, ball_id, socket_id).unwrap_or_else(|| panic!("{ball} in {partner} is a joint: {:?}", rig.links));
        assert!(joint.port.is_ball(), "{ball}: {:?}", joint.port);
        let mates = litor_build::connect::mates(w.sockets());
        let centre = mates
            .iter()
            .find(|m| m.verdict == litor_build::connect::Verdict::Confirmed && m.male.1 == ConnectorKind::Ball && m.male.0 == ball_id)
            .map(|m| m.male_pos)
            .expect("the ball is confirmed in the socket");
        assert!(joint.pivot.distance(centre) <= 1.0, "{ball}: pivot {:?} but the ball is at {centre:?}", joint.pivot);
    }
}

/// A plate that carries a socket *and* a ball was read as a socket by its
/// name, and a socket does not go in a socket: the ball that is in the other
/// plate's socket was held by contact, and the joint was never offered.
#[test]
fn a_part_with_both_a_socket_and_a_ball_is_joined_by_its_ball() {
    let Some(catalog) = library() else { return };
    let (w, id, base) = seated(catalog, "14418", "14419", ConnectorKind::Ball, ConnectorKind::Socket);
    let rig = w.rig(catalog);
    assert_ne!(rig.segment_of(id), rig.segment_of(base), "welded by contact");
    assert!(joint_between(&rig, id, base).is_some_and(|j| j.port.is_ball()));
}

/// A limb whose name says nothing of its ball joint is joined by it all the
/// same: the connectors know where the ball is.
#[test]
fn a_limb_the_name_does_not_call_a_ball_joint_is_one() {
    let Some(catalog) = library() else { return };
    let (w, id, base) = seated(catalog, "32174", "20474", ConnectorKind::Ball, ConnectorKind::Socket);
    let rig = w.rig(catalog);
    assert_ne!(rig.segment_of(id), rig.segment_of(base), "welded by contact");
    assert!(joint_between(&rig, id, base).is_some_and(|j| j.port.is_ball()));
}

// --- clips, bars and hinges ----------------------------------------------------

/// A wing whose name says "Bird Wing" and whose bar goes in a clip: a joint
/// about the bar. Not read from the name, so not found at all.
#[test]
fn a_bar_the_name_does_not_mention_turns_in_its_clip_about_the_bar() {
    let Some(catalog) = library() else { return };
    let (w, id, base) = seated(catalog, "15712", "11091", ConnectorKind::Bar, ConnectorKind::Clip);
    let rig = w.rig(catalog);
    let joint = joint_between(&rig, id, base).unwrap_or_else(|| panic!("the wing is a joint: {:?}", rig.links));
    let mates = litor_build::connect::mates(w.sockets());
    let bar = mates.iter().find(|m| m.verdict == litor_build::connect::Verdict::Confirmed && m.male.1 == ConnectorKind::Bar && m.male.0 == id).expect("the bar is in the clip");
    assert!(joint.axis.dot(bar.axis).abs() >= 0.99, "{:?} against the bar {:?}", joint.axis, bar.axis);
    assert!(off_line(joint.pivot, bar.male_pos, bar.axis) <= 1.0);
}

/// A hinge turns about its hinge line, not about whichever world axis the
/// overlap of the two parts' boxes is longest along.
#[test]
fn a_hinge_turns_about_its_hinge_line() {
    let Some(catalog) = library() else { return };
    use ConnectorKind::{HingeFinger, HingeFork};
    for (partner, finger, mine, theirs) in [("44302a", "30552", HingeFinger, HingeFork), ("44301a", "54662", HingeFork, HingeFinger)] {
        let (w, id, base) = seated(catalog, partner, finger, mine, theirs);
        let rig = w.rig(catalog);
        let joint = joint_between(&rig, id, base).unwrap_or_else(|| panic!("{finger} on {partner} is a joint: {:?}", rig.links));
        let mates = litor_build::connect::mates(w.sockets());
        let hinge = mates.iter().find(|m| m.verdict == litor_build::connect::Verdict::Confirmed && m.male.1 == HingeFinger && [m.male.0, m.female.0].contains(&id)).expect("the hinge is made");
        assert!(joint.axis.dot(hinge.axis).abs() >= 0.99, "{finger} on {partner}: {:?} against {:?}", joint.axis, hinge.axis);
    }
}

// --- Technic -------------------------------------------------------------------

/// Two axles of one part through two holes of one beam hold it still. The
/// rig was told of one of them and offered a joint that turns it.
#[test]
fn two_parallel_axles_in_two_holes_of_one_beam_hold_the_part_still() {
    let Some(catalog) = library() else { return };
    let (w, id, base) = seated(catalog, "32523", "54272", ConnectorKind::Axle, ConnectorKind::PinHole);
    let rig = w.rig(catalog);
    assert_eq!(rig.segment_of(id), rig.segment_of(base), "joints: {:?}", rig.joints);
}

// --- BUILD ---------------------------------------------------------------------

/// A turntable's top turns on its base like a turntable — free — and not by
/// a clip's steps: Rotate named it a clip.
#[test]
fn rotate_calls_a_turntable_a_turntable() {
    let Some(catalog) = library() else { return };
    let (w, top, base) = seated(catalog, "3680", "32274", ConnectorKind::TurntableTop, ConnectorKind::TurntableBase);
    let kinds: Vec<PivotKind> = [top, base].iter().flat_map(|p| w.pivot_connectors(catalog, *p)).map(|c| c.kind).collect();
    assert!(kinds.contains(&PivotKind::Turntable), "{kinds:?}");
}
