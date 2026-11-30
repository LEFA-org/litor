//! Collisions as built and in a pose, for the sample's biggest joints each
//! turned by an angle (radians, default 1.6): how many, how many pairs were
//! looked at again, and how long it took. `cargo probe posed_collisions -- 0.8`.
use std::collections::HashSet;

fn main() {
    let angle: f32 = std::env::args().nth(1).and_then(|a| a.parse().ok()).unwrap_or(1.6);
    let catalog = litor_parts::Catalog::shared();
    let sample = litor_build::demo::sample(catalog);
    let catalog = sample.catalog.as_ref().unwrap_or(catalog);
    let w = sample.workspace;
    let rig = w.rig(catalog);
    let exempt: HashSet<_> = rig
        .links
        .iter()
        .filter(|l| litor_build::select::is_confirmed(l.verdict))
        .map(|l| litor_build::rig::pair(l.parts.0, l.parts.1))
        .collect();
    let assembled = w.collisions(catalog, &exempt);
    println!("as built: {} collisions", assembled.len());
    let mut joints: Vec<_> = rig.joints.clone();
    joints.sort_by_key(|j| std::cmp::Reverse(rig.moved_by(j.id).len()));
    let mut shapes = Default::default();
    for joint in joints.iter().take(8) {
        let mut pose = litor_build::rig::Pose::default();
        pose.set(joint, [angle, 0.0, 0.0]);
        let moved = litor_build::rig::pose_transforms(w.model(), &rig, &pose);
        let view = litor_build::posed::View::of(catalog, w.model(), &moved, None);
        let started = std::time::Instant::now();
        let posed = litor_build::posed::collisions(catalog, w.model(), &view, &assembled, &exempt, &mut shapes);
        println!(
            "{} joint #{} moving {} parts: {} collisions ({} kept from as built, {} pairs tested) in {:?}",
            joint.port.label(),
            joint.id.0,
            moved.len(),
            posed.collisions.len(),
            posed.kept,
            posed.tested,
            started.elapsed()
        );
    }
}
