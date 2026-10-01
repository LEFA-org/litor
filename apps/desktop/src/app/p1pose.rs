//! POSE: constraints, the review, the pose library's P1 half, and inverse
//! kinematics — the app side of `litor_build::rig` and `litor_build::ik`.

use crate::ui::pose::PoseAction;

use super::LitorApp;

impl LitorApp {
    pub(super) fn pose_action_p1(&mut self, action: PoseAction) {
        match action {
            PoseAction::RenamePose(index) => {
                let name = self.pose_draft.pose_name.trim().to_owned();
                if self.poses.rename(index, &name) {
                    self.pose_draft.pose_name.clear();
                    self.touched();
                    self.status = format!("Renamed to '{name}'.");
                } else {
                    self.status = format!("'{name}' is taken.");
                }
            }
            PoseAction::DuplicatePose(index) => {
                if let Some(copy) = self.poses.duplicate(index) {
                    self.pose_draft.selected_pose = Some(copy);
                    self.touched();
                    self.status = format!("Duplicated as '{}'.", self.poses.poses[copy].name);
                }
            }
            PoseAction::SetPoseNote(index) => {
                if let Some(pose) = self.poses.poses.get_mut(index) {
                    pose.note = self.pose_draft.pose_note.clone();
                    self.touched();
                }
            }
            PoseAction::MirrorPose => {
                // Across the middle of the model, left for right.
                let Some((min, max)) = self.model_bounds else { return };
                let plane = (min.x + max.x) * 0.5;
                let model = self.workspace.model();
                let rig = &self.rig;
                let centre = |seg: litor_build::rig::SegmentId| {
                    let s = rig.segment(seg)?;
                    let pts: Vec<glam::Vec3> = s.parts.iter().filter_map(|id| model.get(*id)).map(|i| i.origin()).collect();
                    (!pts.is_empty()).then(|| pts.iter().copied().sum::<glam::Vec3>() / pts.len() as f32)
                };
                let (pose, lost) = litor_build::rig::mirror_pose(rig, &self.pose, 0, plane, &centre);
                self.pose = pose;
                self.refresh_pose();
                self.status = if lost == 0 {
                    "Mirrored left and right.".into()
                } else {
                    format!("Mirrored — {lost} joint(s) have no mirror image and were left straight.")
                };
            }
            PoseAction::SetLocked(joint, on) => self.tune_joint(joint, |t| t.locked = on),
            PoseAction::SetAxisLocked(joint, axis, on) => {
                self.tune_joint(joint, |t| {
                    if let Some(slot) = t.axis_locked.get_mut(axis) {
                        *slot = on;
                    }
                })
            }
            PoseAction::SetTwist(joint, limits) => self.tune_joint(joint, |t| t.twist = limits),
            PoseAction::MarkChecked(joint, on) => self.tune_joint(joint, |t| t.checked = on),
            _ => {}
        }
    }

    /// Change a joint's tuning, keep it with the project, and hold the pose
    /// to what the joint now allows.
    fn tune_joint(&mut self, joint: litor_build::rig::JointId, change: impl FnOnce(&mut litor_build::rig::JointTuning)) {
        let Some(j) = self.rig.joint(joint).copied() else { return };
        let tuning = self.rig_edits.tune(j.parts.0, j.parts.1);
        change(tuning);
        let tuning = *tuning;
        if let Some(live) = self.rig.joints.iter_mut().find(|x| x.id == joint) {
            live.locked = tuning.locked;
            live.axis_locked = tuning.axis_locked;
            live.twist = tuning.twist;
            live.checked = tuning.checked;
        }
        self.touched();
        if let Some(live) = self.rig.joint(joint).copied() {
            let held = self.pose.get(joint);
            self.pose.set(&live, held);
            self.refresh_pose();
        }
    }

    /// Show the saved pose under the pointer, and put the real one back when
    /// the pointer leaves.
    pub(super) fn preview_hovered_pose(&mut self) {
        let hovered = self.pose_draft.hovered_pose;
        if hovered == self.pose_preview {
            return;
        }
        match hovered.and_then(|i| self.poses.load(i, &self.rig)) {
            Some((pose, _)) => {
                self.posed = litor_build::rig::pose_transforms(self.workspace.model(), &self.rig, &pose);
                self.uploaded = None;
                self.pose_preview = hovered;
            }
            None => self.refresh_pose(),
        }
    }
}
