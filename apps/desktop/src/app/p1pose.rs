//! POSE: constraints, the review, the pose library's P1 half, and inverse
//! kinematics — the app side of `litor_build::rig` and `litor_build::ik`.

use crate::i18n::{plural, t, tf};
use crate::ui::pose::{PoseAction, effector_label};

use super::LitorApp;

/// A drag of an effector in progress.
#[derive(Debug, Clone)]
pub struct IkDrag {
    segment: litor_build::rig::SegmentId,
    /// The point being pulled, where the model was built.
    point: glam::Vec3,
    chain: usize,
    /// The pose when the drag began: every frame solves from here, so the
    /// arm does not wander as the pointer goes back and forth.
    start: litor_build::rig::Pose,
    /// The plane the pointer moves the target in: through the effector,
    /// facing the camera.
    plane: (glam::Vec3, glam::Vec3),
    goal: glam::Vec3,
    reached: bool,
    /// The other effectors held where they were when the drag began.
    pins: Vec<litor_build::ik::Target>,
}

impl LitorApp {
    pub(super) fn pose_action_p1(&mut self, action: PoseAction) {
        match action {
            PoseAction::RenamePose(index) => {
                let name = self.pose_draft.pose_name.trim().to_owned();
                if self.poses.rename(index, &name) {
                    self.pose_draft.pose_name.clear();
                    self.touched();
                    self.status = tf("Renamed to '{name}'.", &[("name", &name)]);
                } else {
                    self.status = tf("'{name}' is taken.", &[("name", &name)]);
                }
            }
            PoseAction::DuplicatePose(index) => {
                if let Some(copy) = self.poses.duplicate(index) {
                    self.pose_draft.selected_pose = Some(copy);
                    self.touched();
                    self.status = tf("Duplicated as '{name}'.", &[("name", &self.poses.poses[copy].name)]);
                }
            }
            PoseAction::SetPoseNote(index) => {
                if let Some(pose) = self.poses.poses.get_mut(index) {
                    pose.note = self.pose_draft.pose_note.clone();
                    self.touched();
                }
            }
            PoseAction::MirrorPose => {
                // Across the rig's own left-right line; the middle of the
                // model's box only when the joints do not pair up at all.
                let Some((axis, plane)) = self.mirror_plane() else { return };
                let rig = &self.rig;
                let centre = |seg| self.segment_centre(seg);
                let (pose, lost) = litor_build::rig::mirror_pose(rig, &self.pose, axis, plane, &centre);
                self.pose = pose;
                self.refresh_pose();
                self.status = if lost == 0 {
                    t("Mirrored left and right.").into()
                } else {
                    plural(
                        lost,
                        "Mirrored — {n} joint has no mirror image and was left straight.",
                        "Mirrored — {n} joints have no mirror image and were left straight.",
                    )
                };
            }
            PoseAction::MirrorJoint(id) => {
                // The one joint's angles, mirrored by the engine's own rule,
                // onto the joint at its mirror image; nothing else moves.
                let Some(joint) = self.rig.joint(id).copied() else { return };
                let Some(mirror) = self.mirror_of(&joint) else {
                    self.status = t("No joint stands at this one's mirror image.").into();
                    return;
                };
                let Some((axis, plane)) = self.mirror_plane() else { return };
                let mut single = litor_build::rig::Pose::default();
                single.set(&joint, self.pose.get(id));
                let centre = |seg| self.segment_centre(seg);
                let (mirrored, lost) = litor_build::rig::mirror_pose(&self.rig, &single, axis, plane, &centre);
                self.pose.set(&mirror, mirrored.get(mirror.id));
                self.refresh_pose();
                let name = crate::ui::pose::joint_name(&self.rig, &mirror);
                self.status = if lost == 0 {
                    tf("Mirrored onto {name}.", &[("name", &name)])
                } else {
                    tf("Mirrored onto {name} — its axes do not line up, so some angles were left straight.", &[("name", &name)])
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
            PoseAction::AddEffector(label) => {
                let Some(part) = self.selection.single() else { return };
                let label = crate::ui::pose::EFFECTOR_LABELS
                    .get(label)
                    .copied()
                    .unwrap_or("Target")
                    .to_owned();
                self.rig_edits.effectors.retain(|e| e.part != part);
                self.rig_edits.effectors.push(litor_build::rig::Effector { part, label: label.clone(), chain: 3, pinned: false });
                self.pose_draft.ik_armed = Some(self.rig_edits.effectors.len() - 1);
                self.touched();
                self.status = tf("{label} set — drag it in the viewport.", &[("label", &effector_label(&label))]);
            }
            PoseAction::RemoveEffector(index) => {
                if index < self.rig_edits.effectors.len() {
                    self.rig_edits.effectors.remove(index);
                    self.pose_draft.ik_armed = None;
                    self.touched();
                }
            }
            PoseAction::SetChain(index, chain) => {
                if let Some(e) = self.rig_edits.effectors.get_mut(index) {
                    e.chain = chain.clamp(1, 8);
                    self.touched();
                }
            }
            PoseAction::ArmIk(index) => self.pose_draft.ik_armed = index,
            PoseAction::TogglePin(index) => {
                if let Some(e) = self.rig_edits.effectors.get_mut(index) {
                    e.pinned = !e.pinned;
                    let label = effector_label(&e.label);
                    self.status = if e.pinned {
                        tf("{label} pinned — it stays put while others move.", &[("label", &label)])
                    } else {
                        tf("{label} unpinned.", &[("label", &label)])
                    };
                    self.touched();
                }
            }
            PoseAction::Plant(index) => {
                let Some(effector) = self.rig_edits.effectors.get(index).cloned() else { return };
                let Some((target, _)) = self.effector_now(&effector) else {
                    self.status = t("That part is in no piece of the rig — re-rig first.").into();
                    return;
                };
                let pins = self.pins(index);
                let root = self.held_part.and_then(|p| self.rig.segment_of(p));
                let extent_of = |p| self.catalog.size(p).extent();
                let Some(planted) = litor_build::ik::plant(
                    &self.rig,
                    &self.pose,
                    self.workspace.model(),
                    &extent_of,
                    effector.part,
                    &target,
                    &pins,
                    root,
                    0.0,
                ) else {
                    return;
                };
                self.pose = planted.solution.pose;
                self.refresh_pose();
                let status = tf("{label} planted on the ground", &[("label", &effector_label(&effector.label))]);
                self.pose_draft.ik_status = status.clone();
                self.status = status;
            }
            PoseAction::Nudge(index) => {
                let Some(effector) = self.rig_edits.effectors.get(index).cloned() else { return };
                let Some((_, now)) = self.effector_now(&effector) else { return };
                // A stud is 20 LDU, used for up as well: 1.2 is a brick.
                let [x, y, z] = self.pose_draft.ik_nudge;
                self.ik_reach(index, now + glam::Vec3::new(x, y, z) * 20.0, false);
            }
            _ => {}
        }
    }

    /// The middle of a body, as built: which side of a joint moves.
    fn segment_centre(&self, seg: litor_build::rig::SegmentId) -> Option<glam::Vec3> {
        let model = self.workspace.model();
        let s = self.rig.segment(seg)?;
        let pts: Vec<glam::Vec3> = s.parts.iter().filter_map(|id| model.get(*id)).map(|i| i.origin()).collect();
        (!pts.is_empty()).then(|| pts.iter().copied().sum::<glam::Vec3>() / pts.len() as f32)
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

    /// Handle the pointer for an armed effector. Returns whether it took
    /// the gesture.
    pub(super) fn ik_input(&mut self, response: &egui::Response, rect: egui::Rect, aspect: f32) -> bool {
        let Some(index) = self.pose_draft.ik_armed else {
            self.ik_drag = None;
            return false;
        };
        let Some(effector) = self.rig_edits.effectors.get(index).cloned() else {
            self.pose_draft.ik_armed = None;
            return false;
        };
        let view_proj = self.camera.view_projection(aspect);
        if self.ik_drag.is_none()
            && response.clicked()
            && response.ctx.input(|i| i.modifiers.shift)
            && let Some(pos) = response.interact_pointer_pos()
        {
            let ray = self.ray_at(pos, rect, view_proj);
            return self.ik_reach_click(index, &ray);
        }
        if self.ik_drag.is_none() && response.drag_started_by(egui::PointerButton::Primary) {
            let Some(segment) = self.rig.segment_of(effector.part) else {
                self.status = t("That part is in no piece of the rig — re-rig first.").into();
                return false;
            };
            let Some(point) = self.workspace.model().get(effector.part).map(|i| i.origin()) else { return false };
            let now = litor_build::ik::effector_position(&self.rig, &self.pose, segment, point);
            let normal = (self.camera.eye() - now).normalize_or(glam::Vec3::Z);
            self.side_edit("drag with ik", 0);
            self.ik_drag = Some(IkDrag {
                segment,
                point,
                chain: effector.chain as usize,
                start: self.pose.clone(),
                plane: (now, normal),
                goal: now,
                reached: true,
                pins: self.pins(index),
            });
        }
        let Some(mut drag) = self.ik_drag.take() else { return false };
        if !response.dragged_by(egui::PointerButton::Primary) {
            // Let go: the pose stays, and the panel says how it ended.
            let label = effector_label(&effector.label);
            self.pose_draft.ik_status = if drag.reached {
                tf("{label} reached", &[("label", &label)])
            } else {
                tf("{label} out of reach — as near as its joints allow", &[("label", &label)])
            };
            return true;
        }
        if let Some(pos) = response.interact_pointer_pos() {
            let ray = self.ray_at(pos, rect, view_proj);
            if let Some(goal) = super::plane_hit(&ray, drag.plane.0, drag.plane.1) {
                drag.goal = goal;
                let root = self.held_part.and_then(|p| self.rig.segment_of(p));
                let target = litor_build::ik::Target { segment: drag.segment, point: drag.point, goal, chain: drag.chain };
                let solved = litor_build::ik::solve_pinned(&self.rig, &drag.start, &target, &drag.pins, root).solution;
                drag.reached = solved.reach == litor_build::ik::Reach::Reached;
                self.pose = solved.pose;
                self.refresh_pose();
                let label = effector_label(&effector.label);
                self.status = if drag.reached {
                    tf("{label} — reached", &[("label", &label)])
                } else {
                    tf("{label} — {d} LDU short", &[("label", &label), ("d", &format!("{:.0}", solved.distance))])
                };
            }
        }
        self.ik_drag = Some(drag);
        true
    }

    /// Where an effector's point is now: its body, the point as built, and
    /// the point as posed.
    fn effector_now(&self, effector: &litor_build::rig::Effector) -> Option<(litor_build::ik::Target, glam::Vec3)> {
        let segment = self.rig.segment_of(effector.part)?;
        let point = self.workspace.model().get(effector.part)?.origin();
        let now = litor_build::ik::effector_position(&self.rig, &self.pose, segment, point);
        Some((litor_build::ik::Target { segment, point, goal: now, chain: effector.chain as usize }, now))
    }

    /// Every pinned effector but `except`, held where it is now.
    fn pins(&self, except: usize) -> Vec<litor_build::ik::Target> {
        self.rig_edits
            .effectors
            .iter()
            .enumerate()
            .filter(|(i, e)| *i != except && e.pinned)
            .filter_map(|(_, e)| self.effector_now(e).map(|(t, _)| t))
            .collect()
    }

    /// Solve effector `index` to `goal` with the pins held, as one undoable
    /// step, and say how it went: `clicked` for a reach for a point clicked,
    /// otherwise a move by so many studs.
    fn ik_reach(&mut self, index: usize, goal: glam::Vec3, clicked: bool) {
        let Some(effector) = self.rig_edits.effectors.get(index).cloned() else { return };
        let Some((mut target, _)) = self.effector_now(&effector) else {
            self.status = t("That part is in no piece of the rig — re-rig first.").into();
            return;
        };
        target.goal = goal;
        let pins = self.pins(index);
        let root = self.held_part.and_then(|p| self.rig.segment_of(p));
        let solved = litor_build::ik::solve_pinned(&self.rig, &self.pose, &target, &pins, root);
        self.pose = solved.solution.pose;
        self.refresh_pose();
        let slipped = solved.pins.iter().filter(|d| **d > litor_build::ik::REACHED).count();
        let label = effector_label(&effector.label);
        let short = format!("{:.0}", solved.solution.distance);
        let args: &[(&str, &dyn std::fmt::Display)] = &[("label", &label), ("d", &short)];
        let mut status = match (solved.solution.reach == litor_build::ik::Reach::Reached, clicked) {
            (true, false) => tf("{label} moved", args),
            (true, true) => tf("{label} reached for it", args),
            (false, false) => tf("{label} moved — {d} LDU short, as near as its joints allow", args),
            (false, true) => tf("{label} reached for it — {d} LDU short, as near as its joints allow", args),
        };
        if slipped > 0 {
            status.push_str(&plural(slipped, "; {n} pin could not hold", "; {n} pins could not hold"));
        }
        self.pose_draft.ik_status = status.clone();
        self.status = status;
    }

    /// Shift-click with an effector armed: reach for the point clicked, on
    /// the model as it is posed.
    fn ik_reach_click(&mut self, index: usize, ray: &litor_build::pick::Ray) -> bool {
        let posed = litor_build::posed::posed_model(self.workspace.model(), &self.posed);
        let effector_part = self.rig_edits.effectors.get(index).map(|e| e.part);
        let hit = litor_build::pick::pick_exact_where(
            &posed,
            |p| self.catalog.size(p).extent(),
            |p| Some(self.catalog.mesh(p)),
            ray,
            // Not the hand itself: reaching for where it already is.
            |inst| Some(inst.id) != effector_part && !inst.hidden,
        );
        let Some(hit) = hit else {
            self.status = t("Nothing there to reach for.").into();
            return true;
        };
        self.side_edit("reach", 0);
        self.ik_reach(index, ray.origin + ray.dir * hit.t, true);
        true
    }

    /// The target and the line to it, while a drag is on.
    pub(super) fn ik_lines(&self) -> Vec<litor_render::LineVertex> {
        let Some(drag) = &self.ik_drag else { return Vec::new() };
        let at = litor_build::ik::effector_position(&self.rig, &self.pose, drag.segment, drag.point);
        // Neutral while the limb is still short of the target; the accent
        // once it holds it — the effector is the thing being worked on.
        let color = crate::theme::line(if drag.reached { crate::theme::accent() } else { crate::theme::ink() }, 1.0);
        let mut out = vec![litor_render::LineVertex::new(at, color), litor_render::LineVertex::new(drag.goal, color)];
        let r = 6.0;
        for axis in [glam::Vec3::X, glam::Vec3::Y, glam::Vec3::Z] {
            out.push(litor_render::LineVertex::new(drag.goal - axis * r, color));
            out.push(litor_render::LineVertex::new(drag.goal + axis * r, color));
        }
        out
    }

    /// Draw one missing pose thumbnail, if any is missing. One a frame, so
    /// a library of twenty does not stall the window when POSE opens.
    pub(super) fn refresh_pose_thumbnail(&mut self, ctx: &egui::Context) {
        let revision = self.workspace.revision();
        let missing = self.poses.poses.iter().find(|p| {
            let key = (revision, format!("{:?}", p.angles));
            self.pose_thumbs.get(&p.name).is_none_or(|(k, _)| *k != key)
        });
        let Some(saved) = missing.cloned() else { return };
        let key = (revision, format!("{:?}", saved.angles));
        let (pose, _) = saved.apply(&self.rig);
        let posed = litor_build::rig::pose_transforms(self.workspace.model(), &self.rig, &pose);
        let subject = self.subject_of(&litor_photo::stage::Stage::default(), &posed, &|part| part.hidden);
        let size = (128, 72);
        let mut scene = self.scene;
        scene.aspect = litor_photo::AspectRatio::Landscape169;
        if let Ok(pixels) =
            crate::ui::photo::render_photo(&self.device, &self.queue, &self.catalog, &subject, &scene, &self.camera, size, self.env_image.as_ref())
        {
            let image = egui::ColorImage::from_rgba_unmultiplied([size.0 as usize, size.1 as usize], &pixels);
            let texture = ctx.load_texture(format!("litor.pose.{}", saved.name), image, egui::TextureOptions::LINEAR);
            self.pose_thumbs.insert(saved.name.clone(), (key, texture));
        }
        ctx.request_repaint();
    }

    /// The thumbnails the library shows, by pose name.
    pub(super) fn pose_thumb_ids(&self) -> std::collections::HashMap<String, egui::TextureId> {
        self.pose_thumbs.iter().map(|(name, (_, t))| (name.clone(), t.id())).collect()
    }
}
