//! A pose must weigh the same whether you look at it or commit to it.
//!
//! ANALYZE and PHOTO used to read the model where the file put it while the
//! viewport drew the model where the pose put it, so bending a limb out over
//! the edge of the base moved the picture and moved nothing else. `Bake` was
//! the only way to make the numbers agree with the screen, and baking is
//! destructive.
//!
//! This is the test that keeps the two paths from drifting again: looking at a
//! pose and committing to it must give the same analysis. It needs a real
//! model with real joints, so it runs against the shipped sample and skips
//! itself when no LDraw library is installed.

use std::collections::HashMap;

use litor_build::posed;

fn close(a: f32, b: f32, tolerance: f32) -> bool {
    (a - b).abs() <= tolerance
}

#[test]
fn analysis_of_a_posed_model_equals_analysis_after_baking_it() {
    let catalog = litor_parts::Catalog::shared();
    if !catalog.has_ldraw() {
        litor_parts::skip::no_library();
        return;
    }
    let sample = litor_build::demo::sample(catalog);
    // The parts the file carries itself are only in the catalog it comes back with.
    let catalog = sample.catalog.as_ref().unwrap_or(catalog);
    let mut workspace = sample.workspace;
    let rig = workspace.rig(&catalog);
    // A joint that carries enough of the model to move the centre of mass.
    let Some(joint) = rig.joints.iter().max_by_key(|j| rig.moved_by(j.id).len()).copied() else {
        eprintln!("nothing in the sample turns — skipping");
        return;
    };

    let mut pose = litor_build::rig::Pose::default();
    pose.set(&joint, [0.5, 0.0, 0.0]);
    let moved = litor_build::rig::pose_transforms(workspace.model(), &rig, &pose);
    assert!(!moved.is_empty(), "the joint moved nothing");

    let view = posed::View::of(&catalog, workspace.model(), &moved, None);
    let looked_at = workspace.analyze_posed(&catalog, &view);

    workspace.apply_pose(&catalog, &moved);
    let committed = workspace.analyze(&catalog);

    assert_eq!(looked_at.part_count, committed.part_count);
    assert!(
        close(looked_at.total_weight_g, committed.total_weight_g, 0.01),
        "{} vs {}",
        looked_at.total_weight_g,
        committed.total_weight_g
    );
    for k in 0..3 {
        assert!(
            close(looked_at.centre_of_mass[k], committed.centre_of_mass[k], 0.05),
            "centre of mass {k}: {:?} vs {:?}",
            looked_at.centre_of_mass,
            committed.centre_of_mass
        );
    }
    assert_eq!(
        looked_at.support_polygon.len(),
        committed.support_polygon.len(),
        "support polygon"
    );
    // Baking turns every posed part into an ordinary free placement, so the
    // *balance verdict* is the one thing that may legitimately differ — and
    // the whole point of `View::moved` is that looking at the pose keeps the
    // verdict the committed model has lost.
    assert!(
        looked_at.free_parts <= committed.free_parts,
        "looking at a pose must not make more parts look imported: {} vs {}",
        looked_at.free_parts,
        committed.free_parts
    );
}

#[test]
fn a_pose_moves_the_centre_of_mass() {
    // The symptom the whole change exists for. Without it the test above
    // would pass on a pose that does nothing.
    let catalog = litor_parts::Catalog::shared();
    if !catalog.has_ldraw() {
        litor_parts::skip::no_library();
        return;
    }
    let sample = litor_build::demo::sample(catalog);
    // The parts the file carries itself are only in the catalog it comes back with.
    let catalog = sample.catalog.as_ref().unwrap_or(catalog);
    let workspace = sample.workspace;
    let rig = workspace.rig(&catalog);
    let Some(joint) = rig.joints.iter().max_by_key(|j| rig.moved_by(j.id).len()).copied() else {
        return;
    };

    let still = posed::View::of(&catalog, workspace.model(), &HashMap::new(), None);
    let before = workspace.analyze_posed(&catalog, &still);

    let mut pose = litor_build::rig::Pose::default();
    pose.set(&joint, [0.5, 0.0, 0.0]);
    let moved = litor_build::rig::pose_transforms(workspace.model(), &rig, &pose);
    let view = posed::View::of(&catalog, workspace.model(), &moved, None);
    let after = workspace.analyze_posed(&catalog, &view);

    let shift = (0..3)
        .map(|k| (after.centre_of_mass[k] - before.centre_of_mass[k]).abs())
        .fold(0.0f32, f32::max);
    assert!(shift > 0.5, "turning {} parts moved the centre of mass by {shift} LDU", moved.len());
    assert_eq!(after.posed_parts, moved.len());
}

#[test]
fn an_empty_pose_analyses_exactly_as_the_model_does() {
    let catalog = litor_parts::Catalog::shared();
    if !catalog.has_ldraw() {
        litor_parts::skip::no_library();
        return;
    }
    let sample = litor_build::demo::sample(catalog);
    // The parts the file carries itself are only in the catalog it comes back with.
    let catalog = sample.catalog.as_ref().unwrap_or(catalog);
    let workspace = sample.workspace;
    let view = posed::View::of(&catalog, workspace.model(), &HashMap::new(), None);
    let through_view = workspace.analyze_posed(&catalog, &view);
    let direct = workspace.analyze(&catalog);
    assert_eq!(through_view.part_count, direct.part_count);
    assert_eq!(through_view.posed_parts, 0);
    assert!(
        (through_view.total_weight_g - direct.total_weight_g).abs() < 0.01,
        "the same parts weigh the same"
    );

    // The two paths deliberately disagree about connectivity, and this is the
    // measurement that says by how much. `analyze` walks the stud lattice and
    // can only see one brick squarely on another; `analyze_posed` asks the
    // connector engine, which reads studs, pins and axles off the library's
    // own primitives and does not care what angle a part sits at.
    assert!(
        through_view.connections.len() > direct.connections.len(),
        "the connector engine sees more than the stud walk: {} vs {}",
        through_view.connections.len(),
        direct.connections.len()
    );
    assert!(
        through_view.free_parts < direct.free_parts / 10,
        "and leaves far less unexamined: {} vs {}",
        through_view.free_parts,
        direct.free_parts
    );
    assert!(!through_view.groups.is_empty(), "and says what holds together");
}

#[test]
fn the_rigs_pairs_join_up_what_the_connector_index_cannot_see() {
    // What handing the rig's pairs to the connection graph is worth. Clips,
    // bars and balls drawn with the library's round primitives are
    // connectors now (`litor_ldraw::shapes`); the rig finds the ones drawn by
    // hand by measuring pairs, which no rule about a part on its own can.
    let catalog = litor_parts::Catalog::shared();
    if !catalog.has_ldraw() {
        litor_parts::skip::no_library();
        return;
    }
    let sample = litor_build::demo::sample(catalog);
    // The parts the file carries itself are only in the catalog it comes back with.
    let catalog = sample.catalog.as_ref().unwrap_or(catalog);
    let workspace = sample.workspace;
    let rig = workspace.rig(&catalog);
    let view = posed::View::of(&catalog, workspace.model(), &HashMap::new(), None);

    let joined: Vec<litor_build::analyze::Joined> = rig
        .links
        .iter()
        .filter(|l| {
            matches!(
                l.verdict,
                litor_build::rig::LinkVerdict::Rigid
                    | litor_build::rig::LinkVerdict::Joint
                    | litor_build::rig::LinkVerdict::Locked
            )
        })
        .map(|l| (l.parts.0, l.parts.1, litor_snap::Freedom::Fixed))
        .collect();
    assert!(!joined.is_empty(), "the rig found nothing to hand over");

    let without = workspace.analyze_posed(&catalog, &view);
    let with = workspace.analyze_posed_with(&catalog, &view, &joined);

    assert!(
        with.connections.len() > without.connections.len(),
        "more joins: {} vs {}",
        with.connections.len(),
        without.connections.len()
    );
    assert!(
        with.groups.len() < without.groups.len() / 2,
        "and far fewer separate groups: {} vs {}",
        with.groups.len(),
        without.groups.len()
    );
    // Joined to nothing: floating, or only touching. Contact takes a part
    // out of "floating" either way, so the rig's worth is in the sum.
    let unjoined = |a: &litor_build::Analysis| a.floating.len() + a.held_by_contact.len();
    assert!(
        unjoined(&with) < unjoined(&without),
        "and fewer parts joined to nothing: {} vs {}",
        unjoined(&with),
        unjoined(&without)
    );
}

/// The sample is an official set, and it stands up and holds together. The
/// counts are exact so that a change in what is read shows up as itself.
#[test]
fn the_sample_stands_and_nothing_floats() {
    let catalog = litor_parts::Catalog::shared();
    if !catalog.has_ldraw() {
        litor_parts::skip::no_library();
        return;
    }
    let sample = litor_build::demo::sample(catalog);
    let catalog = sample.catalog.as_ref().unwrap_or(catalog);
    let workspace = sample.workspace;
    let rig = workspace.rig(&catalog);
    let view = posed::View::of(&catalog, workspace.model(), &HashMap::new(), None);
    let joined: Vec<litor_build::analyze::Joined> = rig
        .links
        .iter()
        .filter(|l| litor_build::select::is_confirmed(l.verdict))
        .map(|l| (l.parts.0, l.parts.1, litor_snap::Freedom::Fixed))
        .collect();
    let a = workspace.analyze_posed_with(&catalog, &view, &joined);

    // Every part the connectors and the rig leave unjoined touches the model:
    // pins through holes the library does not mark, a clip drawn flat, tiles
    // a little off their studs. None of them is in the air. It was 29 before
    // bars, clips and bar holes were read off the parts' round shapes; the
    // round plates on bar ends and the handles in clips are joined now.
    assert!(a.floating.is_empty(), "{:?}", a.floating);
    // (Five fewer than it was since a hole deeper than a beam is joined to
    // the pin in it: the round bricks' two-beam holes, a pin joiner's.)
    assert_eq!(a.held_by_contact.len(), 11);

    // It lands on its two inverted tiles — the lowest faces, the feet are
    // built at a slight angle — and rocks back about a degree onto the
    // tyres and the brackets behind them. Measured on the boxes it was
    // "Unstable, 0.3 mm outside" two tyres.
    assert_eq!(a.balance, litor_build::analyze::Balance::Stable, "{} mm", a.balance_margin_mm);
    assert_eq!(a.ground_contacts, 6);
    assert!(a.lean_deg > 1.0 && a.lean_deg < 1.3, "{}", a.lean_deg);
    assert!(a.balance_margin_mm > 35.0 && a.balance_margin_mm < 45.0, "{}", a.balance_margin_mm);
}

/// The sample, its rig and the pairs the rig exempts from the collision
/// check, as the editor asks.
fn rigged() -> Option<(litor_build::demo::Sample, litor_build::rig::Rig, std::collections::HashSet<litor_build::rig::PartPair>)> {
    let catalog = litor_parts::Catalog::shared();
    if !catalog.has_ldraw() {
        litor_parts::skip::no_library();
        return None;
    }
    let sample = litor_build::demo::sample(catalog);
    let rig = sample.workspace.rig(sample.catalog.as_ref().unwrap_or(catalog));
    let exempt = rig
        .links
        .iter()
        .filter(|l| litor_build::select::is_confirmed(l.verdict))
        .map(|l| litor_build::rig::pair(l.parts.0, l.parts.1))
        .collect();
    Some((sample, rig, exempt))
}

fn pairs(found: &[litor_build::Collision]) -> Vec<litor_build::rig::PartPair> {
    let mut out: Vec<_> = found.iter().map(|c| c.parts).collect();
    out.sort_unstable();
    out
}

#[test]
fn as_built_the_posed_collisions_are_the_assembled_ones() {
    let Some((sample, _, exempt)) = rigged() else { return };
    let catalog = sample.catalog.as_ref().unwrap_or(litor_parts::Catalog::shared());
    let workspace = &sample.workspace;
    let assembled = workspace.collisions(catalog, &exempt);
    let view = posed::View::of(catalog, workspace.model(), &HashMap::new(), None);
    let mut shapes = Default::default();
    let posed = posed::collisions(catalog, workspace.model(), &view, &assembled, &exempt, &mut shapes);
    assert_eq!(pairs(&posed.collisions), pairs(&assembled));
    assert_eq!((posed.tested, posed.kept), (0, assembled.len()), "nothing moved, nothing looked at again");
}

/// Checking only what a pose moved against what it did not must find what
/// checking the whole baked model finds — on every joint the sample has
/// turned well past where it was built, where arms go into bodies.
#[test]
fn a_pose_is_checked_where_it_moved_and_agrees_with_checking_it_all() {
    let Some((sample, rig, exempt)) = rigged() else { return };
    let catalog = sample.catalog.as_ref().unwrap_or(litor_parts::Catalog::shared());
    let workspace = &sample.workspace;
    let assembled = workspace.collisions(catalog, &exempt);
    let mut shapes = Default::default();
    let mut joints: Vec<_> = rig.joints.iter().filter(|j| !j.port.is_ball()).copied().collect();
    joints.sort_by_key(|j| std::cmp::Reverse(rig.moved_by(j.id).len()));
    let mut posed_into_something = 0;
    for joint in joints.iter().take(4) {
        let mut pose = litor_build::rig::Pose::default();
        pose.set(joint, [1.6, 0.0, 0.0]);
        let moved = litor_build::rig::pose_transforms(workspace.model(), &rig, &pose);
        if moved.is_empty() {
            continue;
        }
        let view = posed::View::of(catalog, workspace.model(), &moved, None);
        let posed = posed::collisions(catalog, workspace.model(), &view, &assembled, &exempt, &mut shapes);

        let mut baked = litor_build::Workspace::new();
        baked.load_model(catalog, view.model.clone());
        let whole = baked.collisions(catalog, &exempt);
        assert_eq!(pairs(&posed.collisions), pairs(&whole), "turning {} parts", moved.len());
        let all = baked.occupancy().overlapping_pairs().len();
        assert!(posed.tested * 4 < all, "only what moved is looked at again: {} of {all} pairs", posed.tested);
        // What the pose made is between a part it moved and one it did not.
        let new: Vec<_> = pairs(&posed.collisions).into_iter().filter(|p| !pairs(&assembled).contains(p)).collect();
        assert!(new.iter().all(|(a, b)| moved.contains_key(a) != moved.contains_key(b)), "{new:?}");
        posed_into_something += usize::from(!new.is_empty());
    }
    assert!(posed_into_something > 0, "turned that far, some limb runs into the model");
}

/// The rig on the sample, as a few numbers and one checksum over every
/// joint and every link: which two parts, what kind, what was decided.
/// Bars, clips, balls and hinges seat a part in BUILD now; the rig finds
/// those joints its own way and must not see them twice, so what it builds
/// on the sample is pinned here to what it built before they did.
///
/// Six joints more since the parts were read as they are drawn: four axles
/// with a stud (6587) turn in the Technic bricks they go through, now that
/// an axle drawn with one tip runs its whole length, and two towball pins
/// (6628) turn in a plate's hand-drawn hole (3176); a wheel's axle (59426)
/// turns in a beam and in a Technic plate's holes, and its joint is the
/// long pin with a stop bush (32054) in a round brick's hand-drawn hole
/// (17485) rather than the axle in the beam — the same line.
///
/// One joint more, 2780 in 17485's two-beam hole (a pin in a hole deeper than
/// a beam is joined by the part of it that is in the hole, not by the
/// hole's middle a stud from the collar), and three links: the pins in
/// those holes and in a pin joiner's (62462), the contact between them
/// turned into the turning it is, and one piece fewer held to the rest.
///
/// And fifteen pieces and joints more (76 → 91, 75 → 90 joints, 3,561 →
/// 3,575 links) since the rig is told where the connectors put a ball, a bar,
/// a hinge line and a turntable ([`litor_build::connect::joint_pairs`]), which
/// it used to read off the parts' names and the overlap of their boxes alone:
/// the two plates that carry a socket *and* a ball (14419) are joined by their
/// balls (4 joints); a bar held by a clip that no name says is a bar (21311
/// ×5, 604553, 60470b/18649 ×2) is a joint (8); the hinge pairs of 44302a,
/// 30383 and 44301a, held by contact before, are hinges (5); a clip of 48729b
/// holds the bar of 85861 rather than the one it brushed (0); and a bar held
/// by two clips on two lines (11476/18649, twice) is held still by them (−2).
/// The probe's `rig` mode prints the same numbers and a hash of every joint
/// and link.
#[test]
fn the_rig_on_the_sample_is_pinned() {
    let Some((_, rig, _)) = rigged() else { return };
    // FNV-1a, written out so the number does not depend on the standard
    // library's hasher.
    let mut sum: u64 = 0xcbf2_9ce4_8422_2325;
    let mut feed = |x: u64| {
        for b in x.to_le_bytes() {
            sum ^= u64::from(b);
            sum = sum.wrapping_mul(0x0100_0000_01b3);
        }
    };
    let mut joints: Vec<(u64, u64, u8)> = rig
        .joints
        .iter()
        .map(|j| (j.parts.0.0.min(j.parts.1.0), j.parts.0.0.max(j.parts.1.0), j.port as u8))
        .collect();
    joints.sort_unstable();
    for (a, b, port) in &joints {
        feed(*a);
        feed(*b);
        feed(u64::from(*port));
    }
    let mut links: Vec<(u64, u64, u8)> =
        rig.links.iter().map(|l| (l.parts.0.0, l.parts.1.0, l.verdict as u8)).collect();
    links.sort_unstable();
    for (a, b, verdict) in &links {
        feed(*a);
        feed(*b);
        feed(u64::from(*verdict));
    }
    let found = (rig.segments.len(), rig.joints.len(), rig.links.len(), sum);
    assert_eq!(found, (91, 90, 3_575, 4_996_635_259_100_470_261), "segments, joints, links, checksum");
}
