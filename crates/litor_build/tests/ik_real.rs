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
