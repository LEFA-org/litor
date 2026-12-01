//! BUILD's Technic joints, as the builder sees them: the note by the pointer
//! that names the joint a part is about to make, and the Left and Right
//! arrow keys sliding a part along an axle — while it is being placed, and
//! once it is.
//!
//! The joint and how far it goes in are the connection engine's
//! (`litor_snap::technic`): a pin collar-flush on the face aimed at, a beam
//! flush on the collar, an axle in until its far end is flush with the far
//! face, a part on an axle where the pointer is along it. What this adds is
//! the hand on it: a slide is half a stud, and Right moves the part towards
//! the right of the screen (or up it, for an axle seen standing up),
//! whichever way the axle runs in the model.

use glam::Vec3;
use litor_build::SnapJoint;
use litor_snap::ConnectorKind;

use super::{LitorApp, Tab, Tool};
use crate::i18n::{t, tf};

/// How far a slide may be taken from where the seat would be, in half
/// studs. The engine stops it at the axle's end; this only keeps the count
/// from running on past that unseen.
const MAX_SLIDE: i32 = 32;

/// The note for a joint about to be made, when it is a Technic one:
/// "Pin into pin hole", "Axle into axle hole · Left and Right slide it".
pub(super) fn joint_words(joint: &SnapJoint) -> Option<String> {
    use ConnectorKind::*;
    let what = match (joint.mine, joint.theirs) {
        (Pin, PinHole) => t("Pin into pin hole"),
        (Pin, AxleHole) => t("Pin into axle hole"),
        (Axle, AxleHole) => t("Axle into axle hole"),
        (Axle, PinHole) => t("Axle through pin hole"),
        (PinHole, Pin) => t("Pin hole onto pin"),
        (AxleHole, Pin) => t("Axle hole onto pin"),
        (AxleHole, Axle) => t("Axle hole onto axle"),
        (PinHole, Axle) => t("Pin hole onto axle"),
        _ => return None,
    };
    Some(if joint.slide_axis.is_some() {
        tf("{joint} · Left and Right slide it", &[("joint", &what)])
    } else {
        what.to_owned()
    })
}

/// +1 when `key` moves a part along `axis` the way it runs, -1 against it:
/// Right is towards the right of the screen, or up it when the axle is
/// seen running up and down; Left the other way. `None` for any other key.
pub(super) fn slide_sign(view: glam::Mat4, axis: Vec3, key: egui::Key) -> Option<i32> {
    let on_screen = view.transform_vector3(axis);
    let towards_right = if on_screen.x.abs() >= on_screen.y.abs() { on_screen.x >= 0.0 } else { on_screen.y >= 0.0 };
    let along = if towards_right { 1 } else { -1 };
    match key {
        egui::Key::ArrowRight => Some(along),
        egui::Key::ArrowLeft => Some(-along),
        _ => None,
    }
}

impl LitorApp {
    /// Left or Right on a part that slides: the part being placed, when the seat
    /// under the pointer slides, else the one selected part when it is on
    /// an axle or has one through it. `false` when neither, and the arrow
    /// is the nudge it always was.
    pub(super) fn slide_key(&mut self, key: egui::Key) -> bool {
        if !matches!(key, egui::Key::ArrowLeft | egui::Key::ArrowRight) || self.tab != Tab::Build {
            return false;
        }
        let view = self.camera.view();
        if self.tool == Tool::Place {
            let Some(axis) = self.snap_joint.and_then(|j| j.slide_axis) else { return false };
            let Some(sign) = slide_sign(view, axis, key) else { return false };
            self.place_slide = (self.place_slide + sign).clamp(-MAX_SLIDE, MAX_SLIDE);
            self.status = t("Slid along the axle half a stud.").into();
            return true;
        }
        if self.selection.len() != 1 {
            return false;
        }
        let Some(id) = self.selection.iter().next() else { return false };
        let Some(inst) = self.workspace.model().get(id).cloned() else { return false };
        let Some((axis, _)) = self.workspace.slide_of(&self.catalog, &inst) else { return false };
        let Some(sign) = slide_sign(view, axis, key) else { return false };
        let before = inst.transform().translation();
        let r = self.workspace.slide_part(&self.catalog, id, sign);
        if r.is_ok()
            && let Some(after) = self.workspace.model().get(id).map(|i| i.transform().translation())
        {
            self.move_guide_slid(after - before);
        }
        self.report(r, t("Slid along the axle half a stud."));
        true
    }

    /// Whether the selection is one part that slides along an axle — for
    /// the key card, which then lists Left and Right.
    pub(super) fn selection_slides(&self) -> bool {
        if self.selection.len() != 1 {
            return false;
        }
        let Some(inst) = self.selection.iter().next().and_then(|id| self.workspace.model().get(id)) else { return false };
        self.workspace.slide_of(&self.catalog, inst).is_some()
    }

    /// Keep the slide while the part is aimed at the same joint, and start
    /// again from the seat when it is aimed at another.
    pub(super) fn keep_slide(&mut self, joint: Option<SnapJoint>) {
        let onto = joint.filter(|j| j.slide_axis.is_some()).map(|j| j.onto);
        if onto != self.place_slide_onto {
            self.place_slide = 0;
            self.place_slide_onto = onto;
        }
        self.snap_joint = joint;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn joint(mine: ConnectorKind, theirs: ConnectorKind, slides: bool) -> SnapJoint {
        SnapJoint {
            mine,
            theirs,
            onto: litor_model::PartInstanceId(1),
            slide_axis: slides.then_some(Vec3::Y),
        }
    }

    #[test]
    fn a_technic_joint_is_named_and_a_sliding_one_says_how() {
        assert_eq!(joint_words(&joint(ConnectorKind::Pin, ConnectorKind::PinHole, false)).as_deref(), Some("Pin into pin hole"));
        assert_eq!(
            joint_words(&joint(ConnectorKind::Axle, ConnectorKind::AxleHole, true)).as_deref(),
            Some("Axle into axle hole · Left and Right slide it")
        );
        assert_eq!(joint_words(&joint(ConnectorKind::PinHole, ConnectorKind::Pin, false)).as_deref(), Some("Pin hole onto pin"));
        // A stud is the count it always was.
        assert_eq!(joint_words(&joint(ConnectorKind::StudTube, ConnectorKind::Stud, false)), None);
    }

    #[test]
    fn right_moves_a_part_towards_the_right_of_the_screen_whichever_way_the_axle_runs() {
        let view = glam::camera::rh::view::look_at_mat4(Vec3::new(0.0, 0.0, 100.0), Vec3::ZERO, Vec3::Y);
        assert_eq!(slide_sign(view, Vec3::X, egui::Key::ArrowRight), Some(1));
        assert_eq!(slide_sign(view, Vec3::NEG_X, egui::Key::ArrowRight), Some(-1));
        assert_eq!(slide_sign(view, Vec3::NEG_X, egui::Key::ArrowLeft), Some(1));
        // An axle standing up: Right is up it.
        assert_eq!(slide_sign(view, Vec3::Y, egui::Key::ArrowRight), Some(1));
        assert_eq!(slide_sign(view, Vec3::Y, egui::Key::ArrowUp), None);
    }
}
