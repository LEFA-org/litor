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
    // The measured answer to "promote clips and balls to connectors". The
    // promotion itself was refused — see `examples/port_geometry` — because
    // no rule for *where* a clip is on its part is within the two LDU a
    // connector has to hit. The rig finds them anyway by measuring pairs, and
    // this is what handing that to the connection graph is worth.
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
    // clips on bars, round plates on bar ends, pins through holes the library
    // does not mark. None of them is in the air.
    assert!(a.floating.is_empty(), "{:?}", a.floating);
    assert_eq!(a.held_by_contact.len(), 29);

    // It lands on its two inverted tiles — the lowest faces, the feet are
    // built at a slight angle — and rocks back about a degree onto the
    // tyres and the brackets behind them. Measured on the boxes it was
    // "Unstable, 0.3 mm outside" two tyres.
    assert_eq!(a.balance, litor_build::analyze::Balance::Stable, "{} mm", a.balance_margin_mm);
    assert_eq!(a.ground_contacts, 6);
    assert!(a.lean_deg > 1.0 && a.lean_deg < 1.3, "{}", a.lean_deg);
    assert!(a.balance_margin_mm > 35.0 && a.balance_margin_mm < 45.0, "{}", a.balance_margin_mm);
}
