//! POSE workspace: where a model bends, and bending it.
//!
//! The rig is read off the model rather than authored — see
//! [`litor_build::rig`]. This panel shows what that found and lets you turn it.

use egui::{RichText, Ui};
use litor_build::rig::{JointId, Limits, PoseLibrary, Rig};

use super::{Chrome, section};

/// What the panel wants done.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PoseAction {
    Rebuild,
    Select(JointId),
    Turn(JointId, [f32; 3]),
    ResetJoint(JointId),
    /// Change how far a joint may turn.
    SetLimits(JointId, Limits),
    ResetAll,
    Bake,
    SavePose,
    LoadPose(usize),
    DeletePose(usize),
}

#[derive(Debug, Clone, Default)]
pub struct Draft {
    pub selected: Option<JointId>,
    /// The name being typed for the next saved pose.
    pub pose_name: String,
    pub selected_pose: Option<usize>,
}

pub fn panel(
    ui: &mut Ui,
    chrome: &Chrome,
    draft: &mut Draft,
    rig: &Rig,
    pose: &litor_build::rig::Pose,
    library: &PoseLibrary,
) -> Option<PoseAction> {
    let mut action = None;

    egui::ScrollArea::vertical().id_salt("litor.pose").show(ui, |ui| {
        section(ui, "RIG");
        chrome.live(ui, |ui| {
            ui.horizontal(|ui| {
                if ui
                    .button("Auto-rig")
                    .on_hover_text("Find the joints in the model again")
                    .clicked()
                {
                    action = Some(PoseAction::Rebuild);
                }
                if ui.button("Reset pose").clicked() {
                    action = Some(PoseAction::ResetAll);
                }
            });
            ui.label(
                RichText::new(format!(
                    "{} joints · {} segments · {} turned",
                    rig.joints.len(),
                    rig.segments.len(),
                    pose.turned()
                ))
                .color(super::MUTED)
                .size(11.0),
            );
        });

        if rig.joints.is_empty() {
            super::empty_note(
                ui,
                "Nothing in this model turns — or nothing this can see turns. \
                 Joints are found from ball-and-socket, clip-and-bar, hinge, \
                 click and turntable parts that meet each other.",
            );
        }

        section(ui, "JOINTS");
        chrome.live(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("litor.pose.joints")
                .max_height(220.0)
                .show(ui, |ui| {
                    for joint in &rig.joints {
                        let turned = pose.get(joint.id).iter().any(|a| *a != 0.0);
                        let moves = rig.moved_by(joint.id).len();
                        let text = format!(
                            "{}{}  ·  {moves} parts{}",
                            joint.port.label(),
                            if turned { " *" } else { "" },
                            if joint.anchored_by_size { "  ?" } else { "" }
                        );
                        let label = RichText::new(text)
                            .size(12.0)
                            .color(if turned { super::ACCENT } else { egui::Color32::GRAY });
                        if ui.selectable_label(draft.selected == Some(joint.id), label).clicked() {
                            draft.selected = Some(joint.id);
                            action = Some(PoseAction::Select(joint.id));
                        }
                    }
                });
        });

        section(ui, "JOINT");
        let Some(selected) = draft.selected.and_then(|id| rig.joint(id)) else {
            super::empty_note(ui, "Pick a joint above.");
            return;
        };
        chrome.live(ui, |ui| {
            let p = selected.pivot;
            ui.label(
                RichText::new(format!(
                    "{} · pivot {:.0}, {:.0}, {:.0}",
                    selected.port.label(),
                    p.x,
                    p.y,
                    p.z
                ))
                .color(super::MUTED)
                .size(11.0),
            );
            // Normally the socket holds still and the ball swings. When both
            // halves of a joint share a name and neither says which it is,
            // the larger side is anchored instead — a guess, and the one most
            // likely to hold the wrong end of the model.
            if selected.anchored_by_size {
                ui.label(
                    RichText::new("Neither half says which is the socket — the larger side is held")
                        .color(super::WARN)
                        .size(10.0),
                );
            }

            let mut angles = pose.get(selected.id).map(f32::to_degrees);
            let mut changed = false;
            // A ball turns three ways; everything else turns about its own
            // axis, and offering three sliders for one degree of freedom would
            // be offering two controls that do nothing.
            // Named for the joint's own frame, because that is what they
            // turn about: two swings across the stalk and a twist along it.
            let labels: &[&str] =
                if selected.is_ball() { &["Tilt", "Swing", "Twist"] } else { &["Angle"] };
            let (lo, hi) = (selected.limits.min.to_degrees(), selected.limits.max.to_degrees());
            for (index, label) in labels.iter().enumerate() {
                let mut slider = egui::Slider::new(&mut angles[index], lo..=hi)
                    .suffix("°")
                    .text(*label);
                // A ratcheted joint holds only where it clicks, so the slider
                // moves the same way rather than letting go of a value the
                // joint will not keep.
                if let Some(step) = selected.limits.step {
                    slider = slider.step_by(step.to_degrees() as f64);
                }
                changed |= ui.add(slider).changed();
            }
            if changed {
                action = Some(PoseAction::Turn(selected.id, angles.map(f32::to_radians)));
            }
            ui.horizontal(|ui| {
                if ui.button("Straighten").clicked() {
                    action = Some(PoseAction::ResetJoint(selected.id));
                }
                ui.label(
                    RichText::new(format!("moves {} parts", rig.moved_by(selected.id).len()))
                        .color(super::MUTED)
                        .size(10.0),
                );
            });
        });

        section(ui, "LIMITS");
        chrome.live(ui, |ui| {
            let mut limits = selected.limits;
            let (mut lo, mut hi) = (limits.min.to_degrees(), limits.max.to_degrees());
            let mut edited = ui
                .add(egui::Slider::new(&mut lo, -180.0..=0.0).suffix("°").text("Least"))
                .changed();
            edited |= ui
                .add(egui::Slider::new(&mut hi, 0.0..=180.0).suffix("°").text("Most"))
                .changed();

            let mut ratchets = limits.step.is_some();
            let mut step = limits.step.unwrap_or(22.5_f32.to_radians()).to_degrees();
            ui.horizontal(|ui| {
                edited |= ui
                    .checkbox(&mut ratchets, "Clicks every")
                    .on_hover_text("A click hinge holds sixteen positions in a turn")
                    .changed();
                edited |= ui
                    .add_enabled(
                        ratchets,
                        egui::DragValue::new(&mut step).range(1.0..=90.0).suffix("°"),
                    )
                    .changed();
            });
            if edited {
                limits.min = lo.to_radians();
                limits.max = hi.to_radians();
                limits.step = ratchets.then(|| step.to_radians());
                action = Some(PoseAction::SetLimits(selected.id, limits));
            }
            if ui
                .button(format!("Back to the usual for a {}", selected.port.label()))
                .clicked()
            {
                action = Some(PoseAction::SetLimits(selected.id, Limits::of(selected.port)));
            }
        });
        super::empty_note(
            ui,
            "Defaults are conventions, not measurements: the library records \
             nothing about how far a joint swings. A click hinge's 22.5° is \
             the exception — that is what a click is.",
        );

        section(ui, "POSE");
        chrome.live(ui, |ui| {
            if ui
                .add_enabled(!pose.is_empty(), egui::Button::new("Apply to the model"))
                .on_hover_text("Writes the pose into the parts, so it can be saved and exported")
                .clicked()
            {
                action = Some(PoseAction::Bake);
            }
        });
        super::empty_note(
            ui,
            "A pose is a way of looking at the build, not a change to it — \
             until you apply it.",
        );

        section(ui, "POSE LIBRARY");
        chrome.live(ui, |ui| {
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut draft.pose_name)
                        .hint_text("Name this pose")
                        .desired_width(140.0),
                );
                let can_save = !draft.pose_name.trim().is_empty() && !pose.is_empty();
                if ui
                    .add_enabled(can_save, egui::Button::new("Save"))
                    .on_hover_text("Stores the angles, not the parts")
                    .clicked()
                {
                    action = Some(PoseAction::SavePose);
                }
            });

            ui.add_space(2.0);
            for (index, saved) in library.poses.iter().enumerate() {
                ui.horizontal(|ui| {
                    let label = format!("{}  ·  {} joints", saved.name, saved.angles.len());
                    if ui.selectable_label(draft.selected_pose == Some(index), label).clicked() {
                        draft.selected_pose = Some(index);
                        action = Some(PoseAction::LoadPose(index));
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("Delete").clicked() {
                            action = Some(PoseAction::DeletePose(index));
                        }
                    });
                });
            }
        });
        if library.is_empty() {
            super::empty_note(
                ui,
                "Turn some joints, give it a name and save. Poses are stored \
                 with the project and are keyed by the parts a joint is made \
                 of, so re-rigging the model does not lose them.",
            );
        }
    });

    action
}
