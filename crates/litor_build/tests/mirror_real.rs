//! Mirror against real parts: a brick is its own mirror image, and a left
//! wing's is the right wing. Skips itself without an LDraw library.

use litor_build::mirror::{self, CatalogParts, How, MirrorParts};
use litor_model::{Model, Orientation, PartInstance, Pos, StepId};

fn catalog() -> Option<&'static litor_parts::Catalog> {
    let catalog = litor_parts::Catalog::shared();
    if !catalog.has_ldraw() {
        litor_parts::skip::no_library();
        return None;
    }
    Some(catalog)
}

#[test]
fn a_brick_is_symmetric_and_a_wing_has_a_counterpart() {
    let Some(catalog) = catalog() else { return };
    let parts = CatalogParts::new(catalog);

    let brick = catalog.find("3001").expect("brick");
    assert!(!mirror::symmetry_axes(&parts.points(brick)).is_empty(), "a 2 x 4 brick is symmetric");

    let (Some(right), Some(left)) = (catalog.find("41769a"), catalog.find("41770a")) else {
        eprintln!("no 41769a/41770a in this library — skipping the wing half");
        return;
    };
    assert!(mirror::symmetry_axes(&parts.points(right)).is_empty(), "a wing is handed");
    assert_eq!(parts.counterpart(right), Some(left));
    assert_eq!(parts.counterpart(left), Some(right));

    let mut model = Model::new();
    let id = model.allocate_id();
    model.insert(PartInstance::on_grid(id, right, 4, Pos::new(60, 0, 0), Orientation::IDENTITY, StepId::FIRST));
    let out = mirror::mirror(&model, &parts, &[id], 0, 0);
    assert_eq!(out.parts[0].how, How::Counterpart);
    assert_eq!(out.parts[0].part, left);
    assert!(out.parts[0].placement.grid().is_some(), "the mirrored wing stays on the grid");
}

#[test]
fn a_pose_mirrors_across_the_rigs_own_left_right_line() {
    use litor_build::rig::{Pose, mirror_pose, symmetry_plane};
    let catalog = litor_parts::Catalog::shared();
    if !catalog.has_ldraw() {
        litor_parts::skip::no_library();
        return;
    }
    let sample = litor_build::demo::sample(catalog);
    // The parts the file carries itself are only in the catalog it comes back with.
    let catalog = sample.catalog.as_ref().unwrap_or(catalog);
    let workspace = sample.workspace;
    let rig = workspace.rig(catalog);
    let (axis, plane) = symmetry_plane(&rig).expect("the sample is symmetric");
    // How many joints find a mirror image across a plane.
    let paired = |axis: usize, plane: f32| {
        rig.joints
            .iter()
            .filter(|j| {
                let mut t = j.pivot;
                t[axis] = 2.0 * plane - t[axis];
                rig.joints.iter().any(|m| m.is_ball() == j.is_ball() && m.pivot.distance(t) <= litor_build::rig::MIRROR_NEAR)
            })
            .count()
    };
    let (lo, hi) = workspace
        .model()
        .iter()
        .map(|i| i.aabb(catalog.size(i.part).extent()))
        .fold((f32::MAX, f32::MIN), |(a, b), x| (a.min(x.min[0]), b.max(x.max[0])));
    let by_rig = paired(axis, plane);
    let by_box = paired(0, (lo + hi) * 0.5);
    eprintln!("plane on axis {axis} at {plane:.1}: {by_rig} joints pair up; the box's middle pairs {by_box}");
    assert!(by_rig >= by_box);
    assert!(by_rig * 2 >= rig.joints.len(), "most joints have a mirror image");

    // A turned joint that has a pair carries its turn to it.
    let joint = rig
        .joints
        .iter()
        .find(|j| {
            let mut t = j.pivot;
            t[axis] = 2.0 * plane - t[axis];
            rig.joints.iter().any(|m| m.id != j.id && m.is_ball() == j.is_ball() && m.pivot.distance(t) <= litor_build::rig::MIRROR_NEAR)
        })
        .expect("a paired joint");
    let mut pose = Pose::default();
    pose.set(joint, [0.3, 0.0, 0.0]);
    let centre = |_| None;
    let (mirrored, lost) = mirror_pose(&rig, &pose, axis, plane, &centre);
    assert_eq!(lost, 0);
    assert!(rig.joints.iter().any(|m| m.id != joint.id && mirrored.get(m.id)[0] != 0.0), "the pair turned");
}
