//! POSE's docks and its Poses tab — the app side of `ui::pose`.
//!
//! What the Rig dock, the Joint dock and the Poses tab show is read here from
//! the rig, the pose and the pose library; what they ask for comes back as a
//! [`PoseAction`] or a [`LibraryAction`] and is acted on here or in
//! `pose_action`. The drawing is all in `ui/pose/`.

use std::time::{SystemTime, UNIX_EPOCH};

use egui::Rect;
use litor_build::rig::{Confidence, Joint, JointId, Limits, Pose, Rig, RigEdits, TWIST};
use litor_model::PartInstanceId;

use super::LitorApp;
use super::shell::{BottomTab, TAB_ROW};
use crate::i18n::{plural, t, tf};
use crate::theme;
use crate::ui::pose::joint::{Control, HandEdit, JointDock, JointView, ReviewItem, Standing, Suggestion, Workings};
use crate::ui::pose::library::{Bar, Comparison, LibraryAction, PoseCard};
use crate::ui::pose::rig::{RigMenu, RigSummary};
use crate::ui::pose::{self, Built, Draft, JointTab, PoseAction};

/// An angle a pose comparison counts as different, in radians: half a degree.
const DIFFERS: f32 = 0.5 * std::f32::consts::PI / 180.0;

/// Which saved pose is in hand, and how far the pose has moved from it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct InHand {
    pub saved: Option<usize>,
    /// Joints that differ from the saved pose — or, with none in hand, joints
    /// turned at all.
    pub changed: usize,
}

impl InHand {
    fn dirty(self) -> bool {
        self.changed > 0
    }
}

/// The rig's own workings, drawn inside the Joint dock.
struct AppWorkings<'a> {
    rig: &'a Rig,
    edits: &'a RigEdits,
    selection: Option<PartInstanceId>,
    name_of: &'a dyn Fn(PartInstanceId) -> String,
}

impl Workings for AppWorkings<'_> {
    fn limits(&mut self, ui: &mut egui::Ui, joint: JointId) -> Option<PoseAction> {
        pose::limits_editor(ui, self.rig.joint(joint)?)
    }

    fn reach(&mut self, ui: &mut egui::Ui, draft: &mut Draft) -> Option<PoseAction> {
        pose::reach(ui, draft, self.edits, self.selection.is_some())
    }

    fn why(&mut self, ui: &mut egui::Ui) -> Option<PoseAction> {
        pose::why(ui, self.rig, self.selection?, self.name_of)
    }
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// "Nov 26": a saved pose's day. UTC, after Howard Hinnant's
/// `civil_from_days`.
fn day(secs: u64) -> String {
    let z = (secs / 86_400) as i64 + 719_468;
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    tf("{month} {day}", &[("month", &t(MONTHS[(month as usize).clamp(1, 12) - 1])), ("day", &day)])
}

fn joints(n: usize) -> String {
    plural(n, "{n} joint", "{n} joints")
}

/// What a joint's controls are called.
fn control_labels(joint: &Joint) -> &'static [&'static str] {
    if joint.is_ball() { &["Tilt", "Swing", "Twist"] } else { &["Angle"] }
}

/// Whether the pose actions rebuild the rig, so the Rig dock's "built" time
/// starts again.
fn rebuilds(action: &PoseAction) -> bool {
    matches!(
        action,
        PoseAction::Rebuild
            | PoseAction::HoldSelected
            | PoseAction::ReleaseHold
            | PoseAction::Cut(_)
            | PoseAction::Bond
            | PoseAction::Weld(_)
            | PoseAction::SetPort(..)
            | PoseAction::Forget(_)
            | PoseAction::ForgetAll
            | PoseAction::WeldPair(_)
            | PoseAction::CutPair(..)
            | PoseAction::SeatLoose
            | PoseAction::Bake
    )
}

impl LitorApp {
    /// Act on what a POSE dock asked for.
    fn pose_dock_action(&mut self, action: PoseAction) {
        let rebuilt = rebuilds(&action);
        self.pose_action(action);
        if rebuilt {
            self.pose_draft.built = None;
        }
    }

    /// Note when the rig in hand was built, the first frame it is seen.
    fn note_built(&mut self) {
        if self.pose_draft.built.is_some_and(|b| b.rig_at == self.rig_at) {
            return;
        }
        let from_revision = (!self.is_dirty() && self.doc_revision_saved > 0).then_some(self.doc_revision_saved);
        self.pose_draft.built = Some(Built { rig_at: self.rig_at, at: now(), from_revision });
    }

    // -- the Rig dock --------------------------------------------------------

    /// POSE's left dock.
    pub(super) fn pose_rig_dock(&mut self, ui: &mut egui::Ui) {
        self.note_built();
        let key = self.rig_key();
        if self.pose_draft.rows.as_ref().is_none_or(|(k, _)| *k != key) {
            self.pose_draft.rows = Some((key, pose::rig::rows(&self.rig)));
        }
        let rows = self.pose_draft.rows.as_ref().map(|(_, r)| r.clone()).unwrap_or_default();
        let review = rows.iter().filter(|r| r.review).count();
        let locked = self.rig.joints.iter().filter(|j| j.locked).count();
        let built = self.pose_draft.built.map_or_else(String::new, |b| {
            let when = crate::ui::home::ago(now(), b.at);
            match b.from_revision {
                Some(rev) => tf("built {when} from model rev {rev}", &[("when", &when), ("rev", &rev)]),
                None => tf("built {when}", &[("when", &when)]),
            }
        });
        let summary = RigSummary {
            bodies: self.rig.segments.len(),
            joints: self.rig.joints.len(),
            review,
            locked,
            built,
            stale: self.rig_at != self.workspace.revision(),
            posed: !self.pose.is_empty(),
            rows,
        };
        let edits = &self.rig_edits;
        let menu = RigMenu {
            can_hold: self.selection.single().is_some(),
            held: self.rig.held.is_some(),
            seatable: self.workspace.seatings_with(&self.rig_edits.connections).len(),
            corrections: edits.cuts.len() + edits.welds.len() + edits.bonds.len() + edits.tuning.len(),
        };
        if let Some(action) = pose::rig::rig_dock(ui, &mut self.pose_draft, &summary, &menu) {
            self.pose_dock_action(action);
        }
    }

    /// What the cached tree rows depend on: the rig's shape and each joint's
    /// kind, lock and check.
    fn rig_key(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.rig_at.hash(&mut h);
        self.rig.segments.len().hash(&mut h);
        self.rig.links.len().hash(&mut h);
        for j in &self.rig.joints {
            (j.id, j.parent, j.child, j.port as u8, j.locked, j.checked, j.anchored_by_size).hash(&mut h);
        }
        for s in &self.rig.segments {
            s.name.hash(&mut h);
        }
        h.finish()
    }

    // -- the Joint dock ------------------------------------------------------

    /// POSE's right dock.
    pub(super) fn pose_joint_dock(&mut self, ui: &mut egui::Ui) {
        if std::mem::take(&mut self.pose_draft.show_review) {
            self.pose_draft.joint_tab = JointTab::Review;
        }
        self.take_picked_pivot();

        let view = self.pose_draft.selected.and_then(|id| self.joint_view(id));
        let (review, confident) = self.review_items();
        let mut check = pose::check_lines(&self.rig, self.workspace.seatings_with(&self.rig_edits.connections).len(), &self.missing_parts);
        if let Some(line) = self.posed_collision_line() {
            check.insert(0, line);
        }
        let part_name = |id: PartInstanceId| {
            self.workspace.model().get(id).map_or_else(
                || "?".to_owned(),
                |inst| format!("{} #{}", self.catalog.designation(inst.part), id.0),
            )
        };
        let hand = HandEdit {
            marked: self.pose_draft.marked.map(part_name),
            selected: self.selection.single().map(part_name),
        };
        let load = self.load_review();
        let data = JointDock {
            load: load.as_ref(),
            joint: view.as_ref(),
            review: &review,
            confident: &confident,
            hand,
            check: &check,
            selection_revision: self.selection.revision(),
            has_selection: self.selection.single().is_some(),
        };
        let mut workings = AppWorkings {
            rig: &self.rig,
            edits: &self.rig_edits,
            selection: self.selection.single(),
            name_of: &part_name,
        };
        let action = pose::joint::joint_dock(ui, &mut self.pose_draft, &data, &mut workings);
        if let Some(action) = action {
            self.pose_dock_action(action);
        }
    }

    /// Pick on model: the first part clicked after it was armed gives the
    /// joint its pivot. A click in the viewport also picks the joint that
    /// moves the part, so the joint being edited is put back.
    fn take_picked_pivot(&mut self) {
        let Some((joint, armed_at)) = self.pose_draft.picking else { return };
        if self.rig.joint(joint).is_none() {
            self.pose_draft.picking = None;
            return;
        }
        let revision = self.selection.revision();
        if revision == armed_at {
            return;
        }
        let picked = self.selection.single().and_then(|id| self.workspace.model().get(id)).map(|inst| inst.origin());
        match picked {
            Some(pivot) => {
                self.pose_draft.picking = None;
                self.pose_draft.selected = Some(joint);
                self.pose_action(PoseAction::SetPivot(joint, pivot));
                self.refresh_highlight();
                let at = format!("{:.0}, {:.0}, {:.0}", pivot.x, pivot.y, pivot.z);
                self.status = tf("Pivot moved to {at}.", &[("at", &at)]);
            }
            // A click on nothing: still waiting for a part.
            None => self.pose_draft.picking = Some((joint, revision)),
        }
    }

    /// The joint in hand, as the Joint tab shows it.
    fn joint_view(&self, id: JointId) -> Option<JointView> {
        let rig = &self.rig;
        let joint = rig.joint(id)?;
        let (level, why) = joint.confidence(rig);
        let fixed = pose::body_name(rig, joint.parent);
        let moves = pose::body_name(rig, joint.child);
        let carried = rig.moved_by(id).len();
        let kind = pose::kind_label(joint.port);
        let why = t(why);
        let angles = self.pose.get(id);
        let controls: Vec<Control> = control_labels(joint)
            .iter()
            .enumerate()
            .map(|(k, label)| {
                // A locked joint shows the limits it has when unlocked, read-only.
                let limits = if joint.is_ball() && k == TWIST { joint.twist.unwrap_or(Limits::FREE) } else { joint.limits };
                Control {
                    label,
                    degrees: angles[k].to_degrees(),
                    min: limits.min.to_degrees(),
                    max: limits.max.to_degrees(),
                    step: limits.step.map(f32::to_degrees),
                    held: joint.locked || joint.axis_locked[k],
                }
            })
            .collect();
        let at_limit: Vec<&str> = controls.iter().filter(|c| c.at_limit()).map(|c| t(c.label)).collect();
        let (standing, check) = if level == Confidence::Review {
            (Standing::Unsure, tf("Auto rig is unsure: {why}", &[("why", &why)]))
        } else if joint.locked {
            (Standing::Locked, t("Locked · it keeps its angle when you pose, mirror or reset").to_owned())
        } else if !at_limit.is_empty() {
            let controls = at_limit.join(t(" and "));
            (Standing::AtLimit, tf("At its limit on {controls} · it stops there instead of passing it", &[("controls", &controls)]))
        } else {
            (Standing::Fine, tf("Turns freely inside its limits · {why}", &[("why", &why)]))
        };
        let mirror = self.mirror_of(joint).map(|m| {
            let name = pose::body_name(rig, m.child).to_lowercase();
            if name.starts_with("left") {
                t("Mirror to left").to_owned()
            } else if name.starts_with("right") {
                t("Mirror to right").to_owned()
            } else {
                t("Mirror to other side").to_owned()
            }
        });
        let key = litor_build::rig::pair(joint.parts.0, joint.parts.1);
        Some(JointView {
            id,
            name: pose::joint_name(rig, joint),
            meta: tf(
                "{kind} joint · {fixed} · {moves} ({carried} parts)",
                &[("kind", &kind), ("fixed", &fixed), ("moves", &moves), ("carried", &carried)],
            ),
            confident: level != Confidence::Review,
            why: why.to_owned(),
            port: joint.port,
            fixed,
            moves,
            pivot: joint.pivot,
            axis: (!joint.is_ball()).then_some(joint.axis),
            controls,
            locked: joint.locked,
            standing,
            check,
            mirror,
            turned: angles.iter().any(|a| *a != 0.0),
            tuned: self.rig_edits.tuning.contains_key(&key) || self.rig_edits.cuts.iter().any(|(k, _)| *k == key),
        })
    }

    /// The joints auto rig is unsure of, with what to try; and the ones it
    /// is sure of, as id, name and kind.
    fn review_items(&self) -> (Vec<ReviewItem>, Vec<(JointId, String, String)>) {
        let rig = &self.rig;
        let seatable = self.workspace.seatings_with(&self.rig_edits.connections).len();
        let mut review = Vec::new();
        let mut confident = Vec::new();
        for (id, _) in rig.joint_tree() {
            let Some(joint) = rig.joint(id) else { continue };
            let (level, why) = joint.confidence(rig);
            let name = pose::joint_name(rig, joint);
            let kind = pose::kind_label(joint.port);
            if level != Confidence::Review {
                confident.push((id, name, kind));
                continue;
            }
            // What to try is read off why it is in doubt. Only what this app
            // can do is offered; a reason with no remedy here gets none.
            let suggestion = if why.contains("not seated") {
                Some(if seatable > 0 {
                    Suggestion {
                        text: tf("Seat the {n} loose parts, then run auto rig", &[("n", &seatable)]),
                        action: Some(PoseAction::SeatLoose),
                    }
                } else {
                    Suggestion { text: t("Push the ball into its socket in BUILD, then run auto rig").into(), action: None }
                })
            } else if why.contains("no joint was found") {
                Some(Suggestion { text: t("If these two bodies do not move, weld it shut").into(), action: Some(PoseAction::Weld(id)) })
            } else {
                None
            };
            // Matched above in English; shown in the interface's language.
            let mut reason = t(why).to_owned();
            if let Some(first) = reason.get(0..1) {
                reason.replace_range(0..1, &first.to_uppercase());
            }
            reason.push('.');
            review.push(ReviewItem { joint: id, name, kind: format!("{kind}?"), reason, suggestion });
        }
        (review, confident)
    }

    // -- mirroring -----------------------------------------------------------

    /// The left-right plane: the rig's own, or the middle of the model's box
    /// when the joints do not pair up at all.
    pub(super) fn mirror_plane(&self) -> Option<(usize, f32)> {
        litor_build::rig::symmetry_plane(&self.rig).or_else(|| {
            let (min, max) = self.model_bounds?;
            Some((0, (min.x + max.x) * 0.5))
        })
    }

    /// The joint at this one's mirror image, matched as `mirror_pose` matches
    /// them: the same kind, its pivot within `MIRROR_NEAR` of the reflection.
    /// `None` for a joint on the plane, which mirrors onto itself.
    pub(super) fn mirror_of(&self, joint: &Joint) -> Option<Joint> {
        let (axis, plane) = self.mirror_plane()?;
        let mut target = joint.pivot;
        target[axis] = 2.0 * plane - target[axis];
        self.rig
            .joints
            .iter()
            .filter(|m| m.is_ball() == joint.is_ball())
            .map(|m| (m, m.pivot.distance(target)))
            .filter(|(_, d)| *d <= litor_build::rig::MIRROR_NEAR)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(m, _)| *m)
            .filter(|m| m.id != joint.id)
    }

    // -- the Poses tab -------------------------------------------------------

    /// Which saved pose is in hand, and how far the pose has moved from it.
    pub(super) fn pose_in_hand(&self) -> InHand {
        let saved = self.pose_draft.selected_pose.filter(|i| *i < self.poses.poses.len());
        let changed = match saved.and_then(|i| self.poses.load(i, &self.rig)) {
            Some((stored, _)) => self.differing(&stored).0,
            None => self.pose.turned(),
        };
        InHand { saved, changed }
    }

    /// How many joints differ between the pose in hand and `other`, and the
    /// widest difference: the joint, the control, and its angle in `other`
    /// and in hand.
    fn differing(&self, other: &Pose) -> (usize, Option<(JointId, usize, f32, f32)>) {
        let mut count = 0;
        let mut widest: Option<(f32, JointId, usize, f32, f32)> = None;
        for joint in &self.rig.joints {
            let (here, there) = (self.pose.get(joint.id), other.get(joint.id));
            let mut differs = false;
            for k in 0..control_labels(joint).len() {
                let gap = (here[k] - there[k]).abs();
                if gap > DIFFERS {
                    differs = true;
                    if widest.is_none_or(|w| gap > w.0) {
                        widest = Some((gap, joint.id, k, there[k], here[k]));
                    }
                }
            }
            count += usize::from(differs);
        }
        (count, widest.map(|(_, id, k, a, b)| (id, k, a, b)))
    }

    /// The tab row's words for the pose in hand: "Takeoff · unsaved changes".
    pub(super) fn pose_status(&self) -> String {
        let hand = self.pose_in_hand();
        match hand.saved.and_then(|i| self.poses.poses.get(i)) {
            Some(saved) if hand.dirty() => tf("{name} · unsaved changes", &[("name", &saved.name)]),
            Some(saved) => tf("{name} · saved", &[("name", &saved.name)]),
            None if hand.dirty() => tf("Unsaved pose · {joints} turned", &[("joints", &joints(hand.changed))]),
            None => t("Rest pose").into(),
        }
    }

    /// The Poses tab: the rest pose and every saved one, as cards.
    pub(super) fn poses_tab_body(&mut self, ui: &mut egui::Ui) {
        self.refresh_pose_thumbnail(ui.ctx());
        let thumbs = self.pose_thumb_ids();
        let hand = self.pose_in_hand();
        let mut cards = vec![PoseCard {
            name: t("Rest").into(),
            meta: t("As built").into(),
            thumb: None,
            current: hand.saved.is_none() && self.pose.is_empty(),
            dirty: false,
            index: None,
            note: String::new(),
        }];
        for (index, saved) in self.poses.poses.iter().enumerate() {
            let current = hand.saved == Some(index);
            let dirty = current && hand.dirty();
            let meta = if dirty {
                tf("Edited · {joints}", &[("joints", &joints(hand.changed))])
            } else if saved.created > 0 {
                tf("Saved {day}", &[("day", &day(saved.created))])
            } else {
                joints(saved.angles.len())
            };
            cards.push(PoseCard {
                name: saved.name.clone(),
                meta,
                thumb: thumbs.get(&saved.name).copied(),
                current,
                dirty,
                index: Some(index),
                note: saved.note.clone(),
            });
        }
        // Pointing at a pose shows it; moving off puts the pose in hand back.
        self.pose_draft.hovered_pose = None;
        let draft = &mut self.pose_draft;
        let action = pose::library::cards(ui, &cards, &mut draft.hovered_pose, &mut draft.rename);
        self.preview_hovered_pose();
        if let Some(action) = action {
            self.library_action(action);
        }
    }

    /// The tab row's right end while the Poses tab is open: `row` is the
    /// whole tab row.
    pub(super) fn poses_bar(&mut self, ui: &mut egui::Ui, row: Rect) {
        // Clear of the tabs at the left and the chevron at the right, as
        // `shell::tab_row` lays them out.
        let font = egui::FontId::proportional(theme::text::LABEL);
        let tabs: f32 = super::shell::tabs_for(super::Tab::Pose)
            .iter()
            .map(|t| ui.painter().layout_no_wrap(t.label().to_owned(), font.clone(), theme::ink()).size().x + theme::space::XL * 2.0)
            .sum();
        let left = row.left() + theme::space::XS + tabs + theme::space::XL;
        let right = row.right() - theme::space::MD * 2.0 - theme::metric::ROW;
        if right - left < 120.0 {
            return;
        }
        let rect = Rect::from_min_max(egui::pos2(left, row.top()), egui::pos2(right, row.top() + TAB_ROW));

        let hand = self.pose_in_hand();
        let posed = !self.pose.is_empty();
        let save_blocked = match hand.saved {
            Some(_) if !hand.dirty() => Some(t("Nothing has changed since it was saved")),
            None if !posed => Some(t("Turn a joint first: there is nothing to save")),
            _ => None,
        };
        let save_as_blocked = (!posed).then(|| t("Turn a joint first: the pose is the rest pose"));
        let compare = self
            .poses
            .poses
            .iter()
            .enumerate()
            .filter(|(i, _)| Some(*i) != hand.saved || hand.dirty())
            .filter_map(|(i, saved)| {
                let (stored, _) = self.poses.load(i, &self.rig)?;
                let line = match self.differing(&stored) {
                    (0, _) => t("The same angles").to_owned(),
                    (n, Some((id, k, there, here))) => {
                        let joint = self.rig.joint(id)?;
                        let args: &[(&str, &dyn std::fmt::Display)] = &[
                            ("joints", &joints(n)),
                            ("name", &pose::joint_name(&self.rig, joint)),
                            ("control", &t(control_labels(joint)[k])),
                            ("there", &format!("{:.0}", there.to_degrees())),
                            ("here", &format!("{:.0}", here.to_degrees())),
                        ];
                        if n == 1 {
                            tf("{joints} differs · widest: {name} {control}, {there}° there, {here}° in hand", args)
                        } else {
                            tf("{joints} differ · widest: {name} {control}, {there}° there, {here}° in hand", args)
                        }
                    }
                    (n, None) => tf("{joints} differ", &[("joints", &joints(n))]),
                };
                Some(Comparison { name: saved.name.clone(), line })
            })
            .collect();
        let bar = Bar {
            status: self.pose_status(),
            save_blocked,
            save_as_blocked,
            compare,
            names: self.poses.poses.iter().map(|p| p.name.clone()).collect(),
        };
        let mut save_as = std::mem::take(&mut self.pose_draft.save_as);
        let action = pose::library::bar(ui, rect, &bar, &mut save_as);
        self.pose_draft.save_as = save_as;
        if let Some(action) = action {
            self.library_action(action);
        }
    }

    /// Whether the bottom panel shows the Poses tab now, so the tab row's
    /// right end is the pose bar rather than the summary.
    pub(super) fn poses_bar_shown(&self, chosen: BottomTab) -> bool {
        self.tab == super::Tab::Pose && chosen == BottomTab::Poses && self.shell.is_open(super::Tab::Pose)
    }

    fn library_action(&mut self, action: LibraryAction) {
        match action {
            LibraryAction::Rest => {
                self.pose_draft.selected_pose = None;
                self.pose_action(PoseAction::ResetAll);
            }
            LibraryAction::Load(index) => {
                self.pose_draft.selected_pose = Some(index);
                self.pose_action(PoseAction::LoadPose(index));
            }
            LibraryAction::Rename(index, name) => {
                self.pose_draft.pose_name = name;
                self.pose_action(PoseAction::RenamePose(index));
            }
            LibraryAction::Duplicate(index) => self.pose_action(PoseAction::DuplicatePose(index)),
            LibraryAction::Delete(index) => self.pose_action(PoseAction::DeletePose(index)),
            LibraryAction::Note(index, note) => {
                self.pose_draft.pose_note = note;
                self.pose_draft.pose_note_for = Some(index);
                self.pose_action(PoseAction::SetPoseNote(index));
            }
            LibraryAction::Save => {
                let hand = self.pose_in_hand();
                self.pose_draft.pose_name = match hand.saved.and_then(|i| self.poses.poses.get(i)) {
                    Some(saved) => saved.name.clone(),
                    None => tf("Pose {n}", &[("n", &(self.poses.poses.len() + 1))]),
                };
                self.pose_action(PoseAction::SavePose);
            }
            LibraryAction::SaveAs(name) => {
                self.pose_draft.pose_name = name;
                self.pose_action(PoseAction::SavePose);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_day_reads_month_then_day() {
        // 2026-11-26 00:00 UTC.
        assert_eq!(day(1_795_651_200), "Nov 26");
        assert_eq!(day(0), "Jan 1");
    }

    #[test]
    fn the_rebuilding_actions_restart_the_built_time() {
        assert!(rebuilds(&PoseAction::Rebuild));
        assert!(rebuilds(&PoseAction::SeatLoose));
        assert!(!rebuilds(&PoseAction::ResetAll), "a pose is not a rig");
    }
}
