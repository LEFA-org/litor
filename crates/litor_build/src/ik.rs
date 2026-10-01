//! Inverse kinematics: move the hand, and let the arm follow.
//!
//! Turning a shoulder, then an elbow, then a wrist to put a hand somewhere is
//! three guesses and a correction. Here the hand is put there and the joints
//! work it out — PRD §22.
//!
//! **Cyclic coordinate descent**, constrained. Each joint in the chain, from
//! the hand back to the shoulder, turns about **its own axes only** by the
//! angle that brings the hand nearest the target, held to its limits. A ball
//! turns in its three controls one after another; a hinge in its one. Nothing
//! here can ask a joint for a movement it does not have, which is what makes
//! the answer a pose the model can actually hold — and why the same
//! [`Joint::limits_of`] holds both this and the sliders.
//!
//! It always returns *something*: the nearest pose it found, and whether that
//! reaches. A target out of reach leaves the arm pointing at it rather than
//! leaving it where it was or going wild.

use glam::{Mat4, Quat, Vec3};

use crate::rig::{Joint, JointId, Pose, Rig, SegmentId};

/// What a solve came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reach {
    /// Within [`REACHED`] of the target.
    Reached,
    /// Nearer than it started but not there: out of reach, or held by a limit.
    Partial,
}

/// How near counts as there, in LDU: a fifth of a stud.
pub const REACHED: f32 = 4.0;

#[derive(Debug, Clone)]
pub struct Solution {
    pub pose: Pose,
    /// From the effector to the target, in LDU.
    pub distance: f32,
    pub reach: Reach,
    /// The joints that were allowed to turn, root first.
    pub chain: Vec<JointId>,
}

/// The joints from the rig's root down to a segment, root first.
pub fn path_to(rig: &Rig, segment: SegmentId) -> Vec<JointId> {
    let mut out = Vec::new();
    let mut current = segment;
    for _ in 0..rig.joints.len() + 1 {
        match rig.joints.iter().find(|j| j.child == current) {
            Some(j) => {
                out.push(j.id);
                current = j.parent;
            }
            None => break,
        }
    }
    out.reverse();
    out
}

/// The rotation one joint makes, at the angles given, in a frame already
/// moved by `parent`.
fn joint_matrix(joint: &Joint, angles: [f32; 3], parent: Mat4) -> Mat4 {
    if angles.iter().all(|a| *a == 0.0) {
        return parent;
    }
    let pivot = parent.transform_point3(joint.pivot);
    let axis = parent.transform_vector3(joint.axis).normalize_or(Vec3::Y);
    let rotation = if joint.is_ball() {
        let (across, up) = joint.swing_axes();
        let across = parent.transform_vector3(across).normalize_or(across);
        let up = parent.transform_vector3(up).normalize_or(up);
        Quat::from_axis_angle(across, angles[0]) * Quat::from_axis_angle(up, angles[1]) * Quat::from_axis_angle(axis, angles[2])
    } else {
        Quat::from_axis_angle(axis, angles[0])
    };
    Mat4::from_translation(pivot) * Mat4::from_quat(rotation) * Mat4::from_translation(-pivot) * parent
}

/// The world matrix of each segment along `path`, after each joint.
/// Index 0 is after the first joint. The same composition as
/// [`crate::rig::pose_transforms`], walked along one path.
fn matrices(rig: &Rig, pose: &Pose, path: &[JointId]) -> Vec<Mat4> {
    let mut out = Vec::with_capacity(path.len());
    let mut m = Mat4::IDENTITY;
    for id in path {
        if let Some(joint) = rig.joint(*id) {
            m = joint_matrix(joint, pose.get(*id), m);
        }
        out.push(m);
    }
    out
}

/// Where a point on a segment is, under a pose.
pub fn effector_position(rig: &Rig, pose: &Pose, segment: SegmentId, point: Vec3) -> Vec3 {
    let path = path_to(rig, segment);
    matrices(rig, pose, &path).last().copied().unwrap_or(Mat4::IDENTITY).transform_point3(point)
}

/// The angle about `axis` that turns `from` toward `to`, both measured from
/// the same pivot.
fn turn_toward(from: Vec3, to: Vec3, axis: Vec3) -> Option<f32> {
    let flat = |v: Vec3| v - axis * v.dot(axis);
    let (a, b) = (flat(from), flat(to));
    if a.length_squared() < 1e-6 || b.length_squared() < 1e-6 {
        return None;
    }
    let angle = a.cross(b).dot(axis).atan2(a.dot(b));
    angle.is_finite().then_some(angle)
}

/// Move a point on `segment` — `point` as the model was built — to `goal`,
/// turning at most `chain` joints above it and none above `root`.
pub fn solve(
    rig: &Rig,
    pose: &Pose,
    segment: SegmentId,
    point: Vec3,
    goal: Vec3,
    chain: usize,
    root: Option<SegmentId>,
) -> Solution {
    let path = path_to(rig, segment);
    // The joints that may turn: the last `chain` of the path, and only those
    // below the root if one was named.
    let floor = match root {
        Some(root) => path
            .iter()
            .position(|id| rig.joint(*id).is_some_and(|j| j.parent == root))
            .unwrap_or(path.len()),
        None => 0,
    };
    let start = path.len().saturating_sub(chain).max(floor);
    let movable: Vec<usize> = (start..path.len()).collect();

    let mut current = pose.clone();
    let distance_of = |p: &Pose| effector_position(rig, p, segment, point).distance(goal);
    let first = distance_of(&current);
    let mut best = (first, current.clone());

    for _ in 0..48 {
        if best.0 <= REACHED * 0.25 {
            break;
        }
        for &at in movable.iter().rev() {
            let id = path[at];
            let Some(joint) = rig.joint(id).copied() else { continue };
            let controls = if joint.is_ball() { 3 } else { 1 };
            for k in 0..controls {
                let ms = matrices(rig, &current, &path);
                let parent = if at == 0 { Mat4::IDENTITY } else { ms[at - 1] };
                let effector = ms.last().copied().unwrap_or(Mat4::IDENTITY).transform_point3(point);
                let pivot = parent.transform_point3(joint.pivot);
                let angles = current.get(id);
                let axis = control_axis(&joint, angles, parent, k);
                let Some(delta) = turn_toward(effector - pivot, goal - pivot, axis) else { continue };
                let mut next = angles;
                next[k] += delta;
                if !next[k].is_finite() {
                    continue;
                }
                current.set(&joint, next);
            }
        }
        let d = distance_of(&current);
        if d < best.0 {
            best = (d, current.clone());
        } else if d >= best.0 - 1e-3 {
            // No longer improving: the arm is as near as its joints allow.
            break;
        }
    }

    let (distance, pose) = best;
    Solution {
        pose,
        distance,
        reach: if distance <= REACHED { Reach::Reached } else { Reach::Partial },
        chain: movable.iter().map(|i| path[*i]).collect(),
    }
}

/// The world axis that turning control `k` of a joint rotates about, with
/// the joint at `angles` under a parent moved by `parent`.
///
/// Exact for a ball's composition of tilt, then swing, then twist: tilt
/// turns about its own axis; swing about its axis carried by the tilt; twist
/// about the stalk carried by both.
fn control_axis(joint: &Joint, angles: [f32; 3], parent: Mat4, k: usize) -> Vec3 {
    let axis = parent.transform_vector3(joint.axis).normalize_or(Vec3::Y);
    if !joint.is_ball() {
        return axis;
    }
    let (across, up) = joint.swing_axes();
    let across = parent.transform_vector3(across).normalize_or(across);
    let up = parent.transform_vector3(up).normalize_or(up);
    let q0 = Quat::from_axis_angle(across, angles[0]);
    let q1 = Quat::from_axis_angle(up, angles[1]);
    match k {
        0 => across,
        1 => (q0 * up).normalize_or(up),
        _ => (q0 * q1 * axis).normalize_or(axis),
    }
}

/// The point on a segment a target is best attached to: the part furthest
/// from the joint that moves it — a hand's fingers, not its wrist.
pub fn tip_of(rig: &Rig, segment: SegmentId, origin_of: &dyn Fn(litor_model::PartInstanceId) -> Option<Vec3>) -> Option<Vec3> {
    let s = rig.segment(segment)?;
    let pivot = rig.joints.iter().find(|j| j.child == segment).map(|j| j.pivot);
    s.parts
        .iter()
        .filter_map(|id| origin_of(*id))
        .max_by(|a, b| {
            let d = |p: &Vec3| pivot.map_or(0.0, |v| p.distance(v));
            d(a).total_cmp(&d(b))
        })
}
