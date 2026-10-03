//! Inverse kinematics on the shipped sample: a limb found by auto-rigging
//! reaches a point it was posed to by hand. Skips itself without a library.

use litor_build::{ik, rig::Pose};

#[test]
fn a_sample_limb_reaches_where_it_was_posed() {
    let catalog = litor_parts::Catalog::shared();
    if catalog.find("3001").is_none() {
        eprintln!("no LDraw library here — skipping");
        return;
    }
    let workspace = litor_build::demo::sample(catalog).workspace;
    let rig = workspace.rig(catalog);
    // The deepest limb: the segment with the longest path of joints above it.
    let Some(hand) = rig.segments.iter().map(|s| s.id).max_by_key(|s| ik::path_to(&rig, *s).len()) else {
        return;
    };
    let path = ik::path_to(&rig, hand);
    if path.len() < 2 {
        eprintln!("nothing in the sample has two joints in a row — skipping");
        return;
    }
    let point = ik::tip_of(&rig, hand, &|id| workspace.model().get(id).map(|i| i.origin())).expect("a tip");
    let mut by_hand = Pose::default();
    for id in path.iter().rev().take(3) {
        let joint = rig.joint(*id).unwrap();
        by_hand.set(joint, [0.25, 0.15, 0.0]);
    }
    let goal = ik::effector_position(&rig, &by_hand, hand, point);
    let t = std::time::Instant::now();
    let solved = ik::solve(&rig, &Pose::default(), hand, point, goal, 3, None);
    let took = t.elapsed();
    let start = ik::effector_position(&rig, &Pose::default(), hand, point).distance(goal);
    eprintln!("{} joints in the path, {start:.1} LDU to go, {:.2} left, in {took:?}", path.len(), solved.distance);
    assert!(solved.distance < start.max(ik::REACHED), "it got no nearer");
    assert!(solved.distance <= ik::REACHED * 2.0, "{}", solved.distance);
    assert!(took.as_millis() < 250, "a drag solves every frame: {took:?}");
}

#[test]
fn a_pinned_limb_stays_put_while_another_pulls_the_body() {
    let catalog = litor_parts::Catalog::shared();
    if catalog.find("3001").is_none() {
        eprintln!("no LDraw library here — skipping");
        return;
    }
    let workspace = litor_build::demo::sample(catalog).workspace;
    let rig = workspace.rig(catalog);
    let origin = |id| workspace.model().get(id).map(|i| i.origin());
    // Two limbs that share joints above them: pulling one with its whole
    // path turns what the other hangs from.
    let leaves: Vec<_> = rig
        .segments
        .iter()
        .map(|s| s.id)
        .filter(|s| ik::path_to(&rig, *s).len() >= 2 && !rig.joints.iter().any(|j| j.parent == *s))
        .collect();
    // The pinned limb with the most joints of its own, so it has the means
    // to stay where it is.
    let mut pairs = Vec::new();
    for a in &leaves {
        for b in &leaves {
            let (pa, pb) = (ik::path_to(&rig, *a), ik::path_to(&rig, *b));
            let shared = pa.iter().zip(&pb).take_while(|(x, y)| x == y).count();
            if a != b && shared >= 1 && pb.len() > shared {
                pairs.push((pb.len() - shared, *a, *b));
            }
        }
    }
    pairs.sort_by_key(|(own, a, b)| (std::cmp::Reverse(*own), *a, *b));
    let pair = pairs.first().map(|(own, a, b)| {
        eprintln!("the pinned limb has {own} joint(s) of its own");
        (*a, *b)
    });
    let Some((pulled, pinned)) = pair else {
        eprintln!("no two limbs share a joint in the sample — skipping");
        return;
    };
    let pose = Pose::default();
    let target = |segment, nudge: glam::Vec3| {
        let point = ik::tip_of(&rig, segment, &origin).expect("a tip");
        let at = ik::effector_position(&rig, &pose, segment, point);
        ik::Target { segment, point, goal: at + nudge, chain: ik::path_to(&rig, segment).len() }
    };
    let primary = target(pulled, glam::Vec3::new(80.0, 60.0, 30.0));
    let pin = target(pinned, glam::Vec3::ZERO);

    let loose = ik::solve(&rig, &pose, primary.segment, primary.point, primary.goal, primary.chain, None);
    let drift = ik::effector_position(&rig, &loose.pose, pin.segment, pin.point).distance(pin.goal);
    let held = ik::solve_pinned(&rig, &pose, &primary, &[pin], None);
    let stayed = ik::effector_position(&rig, &held.solution.pose, pin.segment, pin.point).distance(pin.goal);
    eprintln!("unpinned the other limb drifts {drift:.1} LDU; pinned, {stayed:.1}");
    assert!((held.pins[0] - stayed).abs() < 1e-3);
    assert!(stayed <= drift + 1e-3, "pinning made it worse");
    if drift > ik::REACHED * 2.0 {
        assert!(stayed < drift * 0.5, "the pin held nothing back: {stayed} of {drift}");
    }
    // And the pull is not undone by the pin.
    let reached = ik::effector_position(&rig, &held.solution.pose, primary.segment, primary.point).distance(primary.goal);
    assert!((reached - loose.distance).abs() < 1e-3, "{reached} vs {}", loose.distance);
}

#[test]
fn planting_puts_a_lifted_limb_back_on_the_ground() {
    let catalog = litor_parts::Catalog::shared();
    if catalog.find("3001").is_none() {
        eprintln!("no LDraw library here — skipping");
        return;
    }
    let workspace = litor_build::demo::sample(catalog).workspace;
    let model = workspace.model();
    let rig = workspace.rig(catalog);
    let lowest = |pose: &Pose, part| {
        let moved = litor_build::rig::pose_transforms(model, &rig, pose);
        let posed = litor_build::posed::posed_model(model, &moved);
        let inst = posed.get(part).unwrap();
        inst.aabb(catalog.size(inst.part).extent()).min[1]
    };
    // The limb whose part sits lowest: a foot, if the model has one.
    let Some((segment, part)) = rig
        .segments
        .iter()
        .filter(|s| ik::path_to(&rig, s.id).len() >= 2)
        .flat_map(|s| s.parts.iter().map(move |p| (s.id, *p)))
        .min_by(|a, b| lowest(&Pose::default(), a.1).total_cmp(&lowest(&Pose::default(), b.1)))
    else {
        eprintln!("no limb in the sample — skipping");
        return;
    };
    let point = model.get(part).unwrap().origin();
    let chain = ik::path_to(&rig, segment).len();
    // Lift it by a brick and a half first.
    let start = ik::effector_position(&rig, &Pose::default(), segment, point);
    let lifted = ik::solve(&rig, &Pose::default(), segment, point, start + glam::Vec3::Y * 36.0, chain, None).pose;
    let off = lowest(&lifted, part);
    let now = ik::effector_position(&rig, &lifted, segment, point);
    let once = ik::solve(&rig, &lifted, segment, point, ik::ground_goal(now, off, 0.0), chain, None).pose;
    let target = ik::Target { segment, point, goal: now, chain };
    let extent_of = |p| catalog.size(p).extent();
    let planted = ik::plant(&rig, &lifted, model, &extent_of, part, &target, &[], None, 0.0).expect("plants");
    let after = lowest(&planted.solution.pose, part);
    eprintln!(
        "lowest point {:.1} as built, {off:.1} lifted, {:.1} after one solve, {after:.1} planted",
        lowest(&Pose::default(), part),
        lowest(&once, part)
    );
    assert!(off > 10.0, "the lift did not lift: {off}");
    assert!(after.abs() <= ik::REACHED, "not on the ground: {after}");
}
