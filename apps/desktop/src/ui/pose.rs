//! POSE workspace: where a model bends, and bending it.
//!
//! The rig is read off the model rather than authored — see
//! [`litor_build::rig`]. This panel shows what that found and lets you turn it.

use egui::{RichText, Ui};
use glam::Vec3;
use litor_build::rig::{JointId, Limits, LinkKind, LinkVerdict, PoseLibrary, Rig, RigEdits};
use litor_parts::joints::Port;

use super::{Chrome, section};

// What the greyed-out controls say on hover.
const SELECT_PART: &str = "Select a part in the viewport first";
const MARK_THEN_SELECT: &str = "Mark one part, then select another";
const NO_POSE: &str = "Move a joint first: the pose is still the rest pose";

/// What the panel wants done.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PoseAction {
    Rebuild,
    /// Rebuild with the selected part as the piece that holds still.
    HoldSelected,
    /// Go back to working the anchor out.
    ReleaseHold,
    Select(JointId),
    Turn(JointId, [f32; 3]),
    ResetJoint(JointId),
    /// Change how far a joint may turn.
    SetLimits(JointId, Limits),
    /// Remember the selected part as one end of a joint about to be made.
    MarkPart,
    /// Forget it again.
    ClearMark,
    /// Cut between the marked part and the selected one: a joint where
    /// auto-rigging found none.
    Cut(Port),
    /// Hold the marked part and the selected one together, where nothing
    /// this can see joins them.
    Bond,
    /// This joint does not move. The two pieces become one.
    Weld(JointId),
    /// What kind of joint this is, whatever the parts say.
    SetPort(JointId, Port),
    /// Where it turns, in world LDU.
    SetPivot(JointId, Vec3),
    /// What it turns about.
    SetAxis(JointId, Vec3),
    /// Forget every correction made to one joint.
    Forget(JointId),
    /// Forget all of them.
    ForgetAll,
    /// Move the parts that sit just short of a connection into it.
    SeatLoose,
    /// This pair does not move: weld it, from the WHY list.
    WeldPair(litor_build::rig::PartPair),
    /// This pair does move: cut it, from the WHY list.
    CutPair(litor_build::rig::PartPair, Port),
    ResetAll,
    Bake,
    SavePose,
    LoadPose(usize),
    DeletePose(usize),
    /// Rename a saved pose to what the name box says.
    RenamePose(usize),
    DuplicatePose(usize),
    /// Write the note box into a saved pose.
    SetPoseNote(usize),
    /// Turn the current pose over, left for right.
    MirrorPose,
    /// Hold a joint at its built angle, or let it go.
    SetLocked(JointId, bool),
    /// Hold one control of a joint at zero.
    SetAxisLocked(JointId, usize, bool),
    /// How far a ball twists; `None` is freely.
    SetTwist(JointId, Option<Limits>),
    /// The builder has looked at this joint and it is right.
    MarkChecked(JointId, bool),
    /// Name the selected part as something to pull by, with this label.
    AddEffector(usize),
    RemoveEffector(usize),
    /// How many joints above an effector may turn.
    SetChain(usize, u8),
    /// Which effector a drag in the viewport moves, if any.
    ArmIk(Option<usize>),
    /// Hold an effector where it is while others are dragged, or let it go.
    TogglePin(usize),
    /// Bring an effector down (or up) until it stands on the ground.
    Plant(usize),
    /// Move an effector by `Draft::ik_nudge`, in studs.
    Nudge(usize),
}

/// What an effector can be called. The last is for anything else.
pub const EFFECTOR_LABELS: [&str; 6] = ["Hand L", "Hand R", "Foot L", "Foot R", "Head", "Target"];

#[derive(Debug, Clone, Default)]
pub struct Draft {
    pub selected: Option<JointId>,
    /// The name being typed for the next saved pose.
    pub pose_name: String,
    pub selected_pose: Option<usize>,
    /// One end of a joint being made by hand, held while the other is picked.
    pub marked: Option<litor_model::PartInstanceId>,
    /// Paint each piece its own colour, so the segmentation can be seen
    /// rather than inferred from what moves.
    pub show_bodies: bool,
    /// Draw every joint's pivot and axis, not only the selected one.
    pub show_joints: bool,
    /// Draw every relation between parts, coloured by its verdict.
    pub show_links: bool,
    /// Draw the connectors themselves, not only what they joined.
    pub show_connectors: bool,
    /// And the pairs that were rejected.
    pub show_candidates: bool,
    /// The kind of joint the next hand-made cut will be.
    pub cut_port: Option<Port>,
    /// Open the rig review list at the top of the rig panel.
    pub show_review: bool,
    /// The saved pose under the pointer, shown in the viewport while it is.
    pub hovered_pose: Option<usize>,
    /// The note being written for the selected saved pose.
    pub pose_note: String,
    /// Which pose the note box was filled from.
    pub pose_note_for: Option<usize>,
    /// The effector a viewport drag moves.
    pub ik_armed: Option<usize>,
    /// The label the next effector gets, as an index into
    /// [`EFFECTOR_LABELS`].
    pub ik_label: usize,
    /// What the last drag came to, for the panel.
    pub ik_status: String,
    /// How far Move by takes the armed effector, in studs: right, up, toward
    /// the front.
    pub ik_nudge: [f32; 3],
}

/// Everything the panel reads and does not change.
pub struct Scene<'a> {
    pub rig: &'a Rig,
    pub pose: &'a litor_build::rig::Pose,
    pub library: &'a PoseLibrary,
    pub edits: &'a RigEdits,
    /// What is selected in the viewport, if anything.
    pub selection: Option<litor_model::PartInstanceId>,
    /// A part's name, for saying what it is held by.
    pub name_of: &'a dyn Fn(litor_model::PartInstanceId) -> String,
    /// Parts joined to nothing that a small move would join.
    pub seatable: usize,
    /// Parts no library here has. See [`litor_build::import::MissingPart`].
    pub missing: &'a [litor_build::import::MissingPart],
    /// A small picture of each saved pose, by name.
    pub thumbs: &'a std::collections::HashMap<String, egui::TextureId>,
}

/// Which dock is being drawn.
///
/// POSE fills both: the rig on the left, the joint on the right. One function
/// draws both because the two halves read the same [`Scene`] and write the
/// same [`Draft`] — splitting it into two would mean threading the selected
/// joint between them by hand, which is the state that is already here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Side {
    Left,
    Right,
}

pub fn panel(
    ui: &mut Ui,
    chrome: &Chrome,
    draft: &mut Draft,
    scene: Scene<'_>,
    side: Side,
) -> Option<PoseAction> {
    let Scene { rig, pose, library, edits, selection, name_of, seatable, missing, thumbs } = scene;
    let mut action = None;

    egui::ScrollArea::vertical().id_salt(("litor.pose", side)).show(ui, |ui| {
        // **The rail puts the rig on one side and the joint on the other.**
        // Everything up to here is about the model as a whole — what was
        // found, what is doubtful, what turns. Everything after it is about
        // one joint. They were one column, which meant scrolling past the
        // whole rig to reach the angle you came to change.
        if side == Side::Left {
            section(ui, "rig");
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
                    .size(crate::theme::text::LABEL),
                );

                // Which piece the whole model hangs from. Every rule for working
                // that out is a guess, and on a model built an unusual way each of
                // them can pick wrong — so pointing at the piece settles it.
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(selection.is_some(), egui::Button::new("Hold this part still"))
                        .on_hover_text("Select a part in the viewport, then anchor the model on it")
                        .on_disabled_hover_text(SELECT_PART)
                        .clicked()
                    {
                        action = Some(PoseAction::HoldSelected);
                    }
                    if rig.held.is_some() && ui.button("Release").clicked() {
                        action = Some(PoseAction::ReleaseHold);
                    }
                });
                let root = rig.roots.first().and_then(|r| rig.segment(*r));
                let root_parts = root.map_or(0, |s| s.parts.len());
                let root_name = root
                    .map(|s| s.name.clone())
                    .filter(|n| !n.is_empty())
                    .unwrap_or_else(|| "the biggest piece".into());
                ui.label(
                    RichText::new(if rig.held.is_some() {
                        format!("Held on the part you chose — {root_parts} parts stay put")
                    } else {
                        format!("Held on {root_name} — {root_parts} parts stay put")
                    })
                    .color(super::MUTED)
                    .size(crate::theme::text::LABEL),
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

            section(ui, "joints");
            chrome.live(ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("litor.pose.joints")
                    .max_height(220.0)
                    // Its full height even near the bottom of the panel. A
                    // nested list sized by what is left of the view shrank to
                    // two rows there, and the panel had nothing more to
                    // scroll, so the rest of the joints could not be reached.
                    .min_scrolled_height(220.0)
                    .show(ui, |ui| {
                        // In tree order and indented, because a joint's place in
                        // the chain is what tells you what it will carry: turning
                        // one turns everything listed under it.
                        for (id, depth) in rig.joint_tree() {
                            let Some(joint) = rig.joint(id) else { continue };
                            let turned = pose.get(id).iter().any(|a| *a != 0.0);
                            let moves = rig.moved_by(id).len();
                            // The piece the joint carries, by the name its author
                            // gave it. "wing · 414 parts" is a thing to look for;
                            // "ball · 414 parts" is a row in a list.
                            let carries = rig
                                .segment(joint.child)
                                .map(|s| s.name.as_str())
                                .filter(|n| !n.is_empty())
                                .unwrap_or(joint.port.label());
                            let text = format!(
                                "{carries}{}  ·  {moves} parts{}",
                                if turned { " *" } else { "" },
                                if joint.anchored_by_size { "  ?" } else { "" }
                            );
                            let label = RichText::new(text)
                                .size(crate::theme::text::BODY)
                                .color(if turned { super::ACCENT } else { crate::theme::INK_MUTED });
                            ui.horizontal(|ui| {
                                ui.add_space(depth as f32 * 12.0);
                                if ui.selectable_label(draft.selected == Some(id), label).clicked() {
                                    draft.selected = Some(id);
                                    action = Some(PoseAction::Select(id));
                                }
                            });
                        }
                    });
            });

            section(ui, "poses");
            chrome.live(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut draft.pose_name)
                            .hint_text("Name this pose")
                            .desired_width(140.0),
                    );
                    let can_save = !draft.pose_name.trim().is_empty() && !pose.is_empty();
                    // A greyed button says why, instead of doing nothing silently.
                    let why = if pose.is_empty() {
                        "Turn a joint first: there is nothing to save"
                    } else {
                        "Give the pose a name first"
                    };
                    if ui
                        .add_enabled(can_save, egui::Button::new("Save"))
                        .on_hover_text("Stores the angles, not the parts")
                        .on_disabled_hover_text(why)
                        .clicked()
                    {
                        action = Some(PoseAction::SavePose);
                    }
                });
                if pose.is_empty() {
                    ui.label(RichText::new("Turn a joint to have a pose to save").size(crate::theme::text::LABEL).color(super::MUTED));
                }

                ui.add_space(2.0);
                draft.hovered_pose = None;
                for (index, saved) in library.poses.iter().enumerate() {
                    ui.horizontal(|ui| {
                        if let Some(texture) = thumbs.get(&saved.name) {
                            ui.add(egui::Image::new((*texture, egui::vec2(48.0, 27.0))).corner_radius(2.0));
                        }
                        let label = format!("{}  ·  {} joints", saved.name, saved.angles.len());
                        let row = ui
                            .selectable_label(draft.selected_pose == Some(index), label)
                            .on_hover_text(if saved.note.is_empty() { "Hover to preview, click to apply" } else { &saved.note });
                        // Pointing at a pose shows it; moving off puts the
                        // current pose back. Clicking is what keeps it.
                        if row.hovered() {
                            draft.hovered_pose = Some(index);
                        }
                        if row.clicked() {
                            draft.selected_pose = Some(index);
                            action = Some(PoseAction::LoadPose(index));
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.menu_button("···", |ui| {
                                if ui
                                    .add_enabled(!draft.pose_name.trim().is_empty(), egui::Button::new("Rename to the typed name"))
                                    .on_disabled_hover_text("Type the new name in the box above first")
                                    .clicked()
                                {
                                    action = Some(PoseAction::RenamePose(index));
                                    ui.close();
                                }
                                if ui.button("Duplicate").clicked() {
                                    action = Some(PoseAction::DuplicatePose(index));
                                    ui.close();
                                }
                                if ui.button("Delete").clicked() {
                                    action = Some(PoseAction::DeletePose(index));
                                    ui.close();
                                }
                            });
                        });
                    });
                }
                if let Some(index) = draft.selected_pose
                    && let Some(saved) = library.poses.get(index)
                {
                    if draft.pose_note_for != Some(index) {
                        draft.pose_note = saved.note.clone();
                        draft.pose_note_for = Some(index);
                    }
                    let note = ui.add(
                        egui::TextEdit::multiline(&mut draft.pose_note)
                            .hint_text("A note about this pose")
                            .desired_rows(2)
                            .desired_width(f32::INFINITY),
                    );
                    if note.lost_focus() && draft.pose_note != saved.note {
                        action = Some(PoseAction::SetPoseNote(index));
                    }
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

            // Review, check, cutting and welding, and why a part is where it
            // is: the rig's workings, folded away until wanted (UI_STRUCTURE
            // §4.1 — status and help, not places to go).
            egui::CollapsingHeader::new(
                RichText::new("rig details").size(crate::theme::text::LABEL).color(super::MUTED),
            )
            .id_salt("litor.pose.details")
            .default_open(false)
            .show(ui, |ui| {
                // PRD §18: what came out, in words — how many joints, how many
                // to trust, how many to look at — and the ones to look at, first.
                if !rig.joints.is_empty() {
                    section(ui, "review");
                    chrome.live(ui, |ui| {
                        let review = rig.review();
                        ui.label(
                            RichText::new(format!(
                                "{} joints · {} high · {} medium · {} review",
                                review.joints, review.high, review.medium, review.review
                            ))
                            .size(crate::theme::text::LABEL)
                            .color(if review.review > 0 { super::WARN } else { super::MUTED }),
                        );
                        let doubtful: Vec<_> = rig
                            .joint_tree()
                            .into_iter()
                            .filter_map(|(id, _)| rig.joint(id))
                            .map(|j| (j, j.confidence(rig)))
                            .filter(|(_, (c, _))| *c != litor_build::rig::Confidence::High)
                            .collect();
                        if !doubtful.is_empty() {
                            let label = if draft.show_review { "Hide the doubtful ones" } else { "Show the doubtful ones" };
                            if ui.small_button(label).clicked() {
                                draft.show_review = !draft.show_review;
                            }
                        }
                        if draft.show_review {
                            // Review first, then medium: the order to look at them in.
                            let mut doubtful = doubtful;
                            doubtful.sort_by_key(|(_, (c, _))| std::cmp::Reverse(*c));
                            for (joint, (level, why)) in doubtful.iter().take(40) {
                                let carries = rig
                                    .segment(joint.child)
                                    .map(|s| s.name.as_str())
                                    .filter(|n| !n.is_empty())
                                    .unwrap_or(joint.port.label());
                                let text = RichText::new(format!("{} · {carries} — {why}", level.label()))
                                    .size(crate::theme::text::LABEL)
                                    .color(if *level == litor_build::rig::Confidence::Review { super::WARN } else { super::MUTED });
                                if ui.selectable_label(draft.selected == Some(joint.id), text).clicked() {
                                    draft.selected = Some(joint.id);
                                    action = Some(PoseAction::Select(joint.id));
                                }
                            }
                        }
                    });
                }

                // What auto-rigging is not sure about. A rig always comes out of a
                // model; these are the ways it can be worth arguing with, and hiding
                // them would leave a builder wondering why a piece will not bend.
                let check = rig.check;
                if !check.is_clean() || check.doubled > 0 || check.rejected > 0 || check.inferred > 0 || seatable > 0 || check.rehung > 0 || check.unseated > 0 || !missing.is_empty() {
                    section(ui, "check");
                    chrome.live(ui, |ui| {
                        // A part no library has is a hole in the model, and a hole
                        // among dark parts looks exactly like a part that rendered
                        // badly. Say it plainly, and mark it in the viewport.
                        if !missing.is_empty() {
                            let mut kinds: std::collections::BTreeMap<&str, usize> = Default::default();
                            for m in missing {
                                *kinds.entry(m.designation.as_str()).or_default() += 1;
                            }
                            let list: Vec<String> =
                                kinds.iter().map(|(d, n)| format!("{d} ×{n}")).collect();
                            ui.label(
                                RichText::new(format!(
                                    "{} parts are in no library on this machine — {}. Red boxes in the \
                                     viewport are where they belong; the rig cannot see them at all.",
                                    missing.len(),
                                    list.join(", ")
                                ))
                                .color(super::WARN)
                                .size(crate::theme::text::LABEL),
                            );
                        }
                        // Parts dropped next to a connection without making it. The
                        // rig can only guess what holds them; moving them is the
                        // answer that is not a guess.
                        if seatable > 0 {
                            // The button goes under the sentence, not beside it.
                            // A `horizontal` never wraps, so a complaint and a
                            // button on one row set the dock's width to the length
                            // of the complaint — and the dock is 200 by design.
                            ui.label(
                                RichText::new(format!(
                                    "{seatable} parts sit just short of a connection and are \
                                     held by nothing"
                                ))
                                .color(super::WARN)
                                .size(crate::theme::text::LABEL),
                            );
                            if ui
                                .small_button("Seat them")
                                .on_hover_text(
                                    "Move each onto the connection its connectors point at, \
                                     then re-rig",
                                )
                                .clicked()
                            {
                                action = Some(PoseAction::SeatLoose);
                            }
                        }
                        if check.rehung > 0 {
                            ui.label(
                                RichText::new(format!(
                                    "{} struts are jointed at both ends and follow the far end — a closed \
                                     loop like that is not solved, not even by Reach, which pulls one chain",
                                    check.rehung
                                ))
                                .color(super::MUTED)
                                .size(crate::theme::text::LABEL),
                            );
                        }
                        if check.roots > 1 {
                            ui.label(
                                RichText::new(format!(
                                    "{} separate pieces — nothing joins them, so each holds still on \
                                     its own",
                                    check.roots
                                ))
                                .color(super::WARN)
                                .size(crate::theme::text::LABEL),
                            );
                        }
                        if check.islands > 0 {
                            ui.label(
                                RichText::new(format!(
                                    "{} of those have no joint at all: {} parts move with nothing",
                                    check.islands, check.island_parts
                                ))
                                .color(super::WARN)
                                .size(crate::theme::text::LABEL),
                            );
                        }
                        if check.welded_shut > 0 {
                            ui.label(
                                RichText::new(format!(
                                    "{} joints are held shut — both halves are fixed to the same \
                                     piece, so they cannot turn",
                                    check.welded_shut
                                ))
                                .color(super::MUTED)
                                .size(crate::theme::text::LABEL),
                            );
                        }
                        if check.loops > 0 {
                            ui.label(
                                RichText::new(format!(
                                    "{} joints close a loop through three pieces or more. A model is a \
                                     graph, not a tree — posing walks a tree, so these cannot be offered",
                                    check.loops
                                ))
                                .color(super::MUTED)
                                .size(crate::theme::text::LABEL),
                            );
                        }
                        if check.locked > 0 {
                            ui.label(
                                RichText::new(format!(
                                    "{} joints are also held rigidly — studs across a ball, say — so \
                                     they do not move",
                                    check.locked
                                ))
                                .color(super::MUTED)
                                .size(crate::theme::text::LABEL),
                            );
                        }
                        if check.rejected > 0 {
                            ui.label(
                                RichText::new(format!(
                                    "{} joint parts meet a mate without going into it — a socket beside \
                                     a ball is not a ball in a socket",
                                    check.rejected
                                ))
                                .color(super::MUTED)
                                .size(crate::theme::text::LABEL),
                            );
                        }
                        if check.unseated > 0 {
                            ui.label(
                                RichText::new(format!(
                                    "{} balls sit beside their socket rather than in it and are taken \
                                     as joints anyway — each is the only free ball its socket has",
                                    check.unseated
                                ))
                                .color(super::MUTED)
                                .size(crate::theme::text::LABEL),
                            );
                        }
                        if check.inferred > 0 {
                            ui.label(
                                RichText::new(format!(
                                    "{} parts are held by nothing this can confirm and ride on what \
                                     they touch ({} attachments). The library draws curved slopes and \
                                     many tiles without connectors",
                                    check.inferred_parts, check.inferred
                                ))
                                .color(super::WARN)
                                .size(crate::theme::text::LABEL),
                            );
                        }
                        if check.doubled > 0 {
                            ui.label(
                                RichText::new(format!(
                                    "{} joints join two pieces that are already joined — a hinge line \
                                     found twice, offered once. Nothing is lost",
                                    check.doubled
                                ))
                                .color(super::MUTED)
                                .size(crate::theme::text::LABEL),
                            );
                        }
                    });
                }

                // Cutting and welding by hand.
                //
                // **A joint is an edge, not a part** — so cutting one splits whatever
                // piece runs through it, and welding one lets two pieces become one.
                // "Split this body" and "merge those bodies" need no machinery of
                // their own; they are these two, read from the other end.
                section(ui, "edit rig");
                chrome.live(ui, |ui| {
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(selection.is_some(), egui::Button::new("Mark this part"))
                            .on_hover_text("One end of a joint you want to make by hand")
                            .on_disabled_hover_text(SELECT_PART)
                            .clicked()
                        {
                            action = Some(PoseAction::MarkPart);
                        }
                        if draft.marked.is_some() && ui.small_button("Clear").clicked() {
                            action = Some(PoseAction::ClearMark);
                        }
                    });

                    let ready = draft.marked.is_some()
                        && selection.is_some()
                        && draft.marked != selection;
                    let port = draft.cut_port.unwrap_or(Port::Hinge);
                    egui::ComboBox::from_id_salt("litor.pose.cutport")
                        .width(ui.available_width())
                        .selected_text(port.label())
                        .show_ui(ui, |ui| {
                            for kind in Port::ALL {
                                if ui.selectable_label(kind == port, kind.label()).clicked() {
                                    draft.cut_port = Some(kind);
                                }
                            }
                        });
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(ready, egui::Button::new("Cut here"))
                            .on_hover_text(
                                "Make a joint between the marked part and the selected one. \
                                 Whatever piece runs through them falls in two.",
                            )
                            .on_disabled_hover_text(MARK_THEN_SELECT)
                            .clicked()
                        {
                            action = Some(PoseAction::Cut(port));
                        }
                        if ui
                            .add_enabled(ready, egui::Button::new("Hold together"))
                            .on_hover_text(
                                "Keep these two in one piece, where nothing this can see joins them",
                            )
                            .on_disabled_hover_text(MARK_THEN_SELECT)
                            .clicked()
                        {
                            action = Some(PoseAction::Bond);
                        }
                    });

                    let corrections =
                        edits.cuts.len() + edits.welds.len() + edits.bonds.len() + edits.tuning.len();
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(if draft.marked.is_some() {
                                "Marked — now select the other part".to_owned()
                            } else {
                                format!("{corrections} corrections")
                            })
                            .color(super::MUTED)
                            .size(crate::theme::text::LABEL),
                        );
                        if corrections > 0
                            && ui
                                .small_button("Forget all")
                                .on_hover_text("Go back to what auto-rigging found")
                                .clicked()
                        {
                            action = Some(PoseAction::ForgetAll);
                        }
                    });
                });
                super::empty_note(
                    ui,
                    "Corrections are kept against the parts, not the joint numbers, \
                     so re-rigging and saving both keep them.",
                );

                // Why a part is where it is. A wrong grouping is a relation that
                // should not have been accepted, or one that was turned down and
                // should not have been, and the list says which with its numbers.
                if let Some(part) = selection {
                    section(ui, "why");
                    chrome.live(ui, |ui| {
                        let links = rig.links_of(part);
                        ui.label(
                            RichText::new(format!("{} — {} relations", name_of(part), links.len()))
                                .color(super::MUTED)
                                .size(crate::theme::text::LABEL),
                        );

                        // What moves this part. A builder who says "this one is
                        // fixed to the body" is looking at a part, not at a joint,
                        // and the joint that carries it is often several parts away
                        // — the clip at the other end of the flap it sits on.
                        if let Some(joint) = rig.joint_of_part(part).and_then(|j| rig.joint(j)) {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(format!(
                                        "moved by a {} joint · {} parts go with it",
                                        joint.port.label(),
                                        rig.moved_by(joint.id).len()
                                    ))
                                    .color(super::ACCENT)
                                    .size(crate::theme::text::LABEL),
                                );
                                if ui
                                    .small_button("fix")
                                    .on_hover_text("This does not move: weld that joint and re-rig")
                                    .clicked()
                                {
                                    action = Some(PoseAction::WeldPair(litor_build::rig::pair(
                                        joint.parts.0,
                                        joint.parts.1,
                                    )));
                                }
                            });
                        }
                        if links.is_empty() {
                            ui.label(
                                RichText::new("Held by nothing, touching nothing: it moves with nothing")
                                    .color(super::WARN)
                                    .size(crate::theme::text::LABEL),
                            );
                        }
                        egui::ScrollArea::vertical()
                            .id_salt("litor.pose.why")
                            .max_height(160.0)
                            .min_scrolled_height(160.0)
                            .show(ui, |ui| {
                                for link in links {
                                    let other = if link.parts.0 == part { link.parts.1 } else { link.parts.0 };
                                    let color = link_color(link.verdict);
                                    let depth = link
                                        .depth
                                        .map(|d| format!(" · {d:.1} LDU in"))
                                        .unwrap_or_default();
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(format!(
                                                "{} · {} · {}{depth}",
                                                name_of(other),
                                                link.kind.label(),
                                                link.verdict.label()
                                            ))
                                            .color(egui::Color32::from_rgb(color[0], color[1], color[2]))
                                            .size(crate::theme::text::LABEL),
                                        );
                                        // What the rig decided, decided differently —
                                        // from the part a builder is looking at,
                                        // rather than from a list of seventy joints.
                                        match link.verdict {
                                            LinkVerdict::Joint => {
                                                if ui
                                                    .small_button("fix")
                                                    .on_hover_text("These two do not move against each other")
                                                    .clicked()
                                                {
                                                    action = Some(PoseAction::WeldPair(link.parts));
                                                }
                                            }
                                            LinkVerdict::Shallow => {
                                                if let LinkKind::Port(port) = link.kind
                                                    && ui
                                                        .small_button("turn")
                                                        .on_hover_text("These two do move: make it a joint")
                                                        .clicked()
                                                {
                                                    action = Some(PoseAction::CutPair(link.parts, port));
                                                }
                                            }
                                            _ => {}
                                        }
                                    });
                                }
                            });
                    });
                }

                // Seeing the rig, rather than inferring it from what moves when a
                // slider is dragged. A wrong grouping is obvious the moment the two
                // pieces are different colours and impossible to find otherwise.
                chrome.live(ui, |ui| {
                    // One to a line. The dock is 200 wide, and a `horizontal`
                    // that does not fit answers by widening the dock.
                    ui.checkbox(&mut draft.show_bodies, "Colour the pieces");
                    ui.checkbox(&mut draft.show_joints, "Show every joint");
                    ui.checkbox(&mut draft.show_connectors, "Show connectors")
                        .on_hover_text(
                            "Every stud, tube, pin, axle and hole the library declares, \
                             where it is and which way it faces",
                        );
                    ui.checkbox(&mut draft.show_candidates, "and near misses")
                        .on_hover_text("Pairs that are close but not confirmed");
                    ui.checkbox(&mut draft.show_links, "Show connections")
                        .on_hover_text(
                            "Green rigid · dull green touching in one assembly · orange joint · \
                             yellow locked · red rejected · magenta held by contact alone",
                        );
                });

                super::empty_note(ui, "Click a part in the viewport to pick the joint nearest it.");
            });

            return;
        }

        // The right dock opens with what it is about, which is the design's
        // rule for it: no title strip, just the name of the thing in hand.
        // The joint's own controls when one is picked; the pose, reach and
        // library below are about the whole model and are always there.
        if let Some(selected) = draft.selected.and_then(|id| rig.joint(id)) {
            let carries = rig
                .segment(selected.child)
                .map(|s| s.name.as_str())
                .filter(|n| !n.is_empty())
                .unwrap_or(selected.port.label())
                .to_owned();
            crate::theme::titled(
                ui,
                &carries,
                &format!("{} parts", rig.moved_by(selected.id).len()),
                true,
            );
            section(ui, "joint");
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
                    .size(crate::theme::text::LABEL),
                );
                // Normally the socket holds still and the ball swings. When both
                // halves of a joint share a name and neither says which it is,
                // the larger side is anchored instead — a guess, and the one most
                // likely to hold the wrong end of the model.
                if selected.anchored_by_size {
                    ui.label(
                        RichText::new("Neither half says which is the socket — the larger side is held")
                            .color(super::WARN)
                            .size(crate::theme::text::LABEL),
                    );
                }
                let (level, why) = selected.confidence(rig);
                ui.label(
                    RichText::new(format!("Confidence {} — {why}", level.label()))
                        .color(if level == litor_build::rig::Confidence::Review { super::WARN } else { super::MUTED })
                        .size(crate::theme::text::LABEL),
                );
                let mut checked = selected.checked;
                if ui
                    .checkbox(&mut checked, "Looks right")
                    .on_hover_text("Mark this joint as checked; it stops being listed for review")
                    .changed()
                {
                    action = Some(PoseAction::MarkChecked(selected.id, checked));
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
                if selected.is_ball() {
                    ui.label(
                        RichText::new(
                            "Measured on the part it is bolted to, and drawn on the joint: \
                             red tilt, green swing, blue twist",
                        )
                        .color(super::MUTED)
                        .size(crate::theme::text::LABEL),
                    );
                }
                for (index, label) in labels.iter().enumerate() {
                    // A ball's twist is not held to the cone its swing is — see
                    // [`litor_build::rig::Joint::limits_of`] — so each control
                    // asks for its own.
                    let limits = selected.limits_of(index);
                    let (lo, hi) = (limits.min.to_degrees(), limits.max.to_degrees());
                    let mut slider = egui::Slider::new(&mut angles[index], lo..=hi)
                        .suffix("°")
                        .text(*label);
                    // A ratcheted joint holds only where it clicks, so the slider
                    // moves the same way rather than letting go of a value the
                    // joint will not keep.
                    if let Some(step) = limits.step {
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
                    let carries = rig
                        .segment(selected.child)
                        .map(|s| s.name.clone())
                        .filter(|n| !n.is_empty())
                        .unwrap_or_default();
                    ui.label(
                        RichText::new(format!(
                            "moves {}{} parts",
                            if carries.is_empty() { String::new() } else { format!("{carries}, ") },
                            rig.moved_by(selected.id).len()
                        ))
                        .color(super::MUTED)
                        .size(crate::theme::text::LABEL),
                    );
                });
            });

            // Where it turns and about what. Auto-rigging derives both from the
            // parts' geometry, and on an unusual fit it can be wrong in a way
            // that is obvious in the viewport and impossible to argue with from
            // a slider — so both are editable, and both are kept.
            section(ui, "where it turns");
            chrome.live(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Kind").color(super::MUTED).size(crate::theme::text::LABEL));
                    egui::ComboBox::from_id_salt("litor.pose.port")
                        .width(110.0)
                        .selected_text(selected.port.label())
                        .show_ui(ui, |ui| {
                            for kind in Port::ALL {
                                if ui
                                    .selectable_label(kind == selected.port, kind.label())
                                    .clicked()
                                {
                                    action = Some(PoseAction::SetPort(selected.id, kind));
                                }
                            }
                        });
                });

                let mut pivot = selected.pivot;
                let mut moved = false;
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Pivot").color(super::MUTED).size(crate::theme::text::LABEL));
                    for k in 0..3 {
                        moved |= ui
                            .add(egui::DragValue::new(&mut pivot[k]).speed(0.5).suffix(" "))
                            .changed();
                    }
                });
                if moved {
                    action = Some(PoseAction::SetPivot(selected.id, pivot));
                }

                // A ball turns in three axes, so there is no one line to set.
                if !selected.is_ball() {
                    let mut axis = selected.axis;
                    let mut turned = false;
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Axis").color(super::MUTED).size(crate::theme::text::LABEL));
                        for k in 0..3 {
                            turned |= ui
                                .add(
                                    egui::DragValue::new(&mut axis[k])
                                        .speed(0.02)
                                        .range(-1.0..=1.0),
                                )
                                .changed();
                        }
                    });
                    if turned && axis.length_squared() > 1e-6 {
                        action = Some(PoseAction::SetAxis(selected.id, axis.normalize()));
                    }
                }

                ui.horizontal(|ui| {
                    if ui
                        .button("Does not move")
                        .on_hover_text("Weld this joint shut — the two pieces become one")
                        .clicked()
                    {
                        action = Some(PoseAction::Weld(selected.id));
                    }
                    let key = litor_build::rig::pair(selected.parts.0, selected.parts.1);
                    let tuned = edits.tuning.contains_key(&key)
                        || edits.cuts.iter().any(|(k, _)| *k == key);
                    if tuned && ui.button("Forget my changes").clicked() {
                        action = Some(PoseAction::Forget(selected.id));
                    }
                });
            });

            section(ui, "limits");
            chrome.live(ui, |ui| {
                if selected.is_ball() {
                    ui.label(
                        RichText::new("The cone a ball swings in. Its twist is free whatever this says")
                            .color(super::MUTED)
                            .size(crate::theme::text::LABEL),
                    );
                }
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
                        .on_disabled_hover_text("Tick Clicks every first")
                        .changed();
                });
                if edited {
                    limits.min = lo.to_radians();
                    limits.max = hi.to_radians();
                    limits.step = ratchets.then(|| step.to_radians());
                    action = Some(PoseAction::SetLimits(selected.id, limits));
                }
                ui.horizontal(|ui| {
                    if ui
                        .button(format!("Usual for a {}", selected.port.label()))
                        .clicked()
                    {
                        action = Some(PoseAction::SetLimits(selected.id, Limits::of(selected.port)));
                    }
                    if ui.button("Free").on_hover_text("Turns any amount either way").clicked() {
                        action = Some(PoseAction::SetLimits(selected.id, Limits::FREE));
                    }
                });

                let mut locked = selected.locked;
                if ui
                    .checkbox(&mut locked, "Locked")
                    .on_hover_text("Held at its built angle; still a joint, so unlocking gives it back")
                    .changed()
                {
                    action = Some(PoseAction::SetLocked(selected.id, locked));
                }
                if selected.is_ball() {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Hold").color(super::MUTED).size(crate::theme::text::LABEL));
                        for (k, name) in ["Tilt", "Swing", "Twist"].into_iter().enumerate() {
                            let mut held = selected.axis_locked[k];
                            if ui.checkbox(&mut held, name).changed() {
                                action = Some(PoseAction::SetAxisLocked(selected.id, k, held));
                            }
                        }
                    });
                    let mut limited = selected.twist.is_some();
                    let twist = selected.twist.unwrap_or(Limits { min: -90f32.to_radians(), max: 90f32.to_radians(), step: None });
                    let (mut lo, mut hi) = (twist.min.to_degrees(), twist.max.to_degrees());
                    let mut edited = ui.checkbox(&mut limited, "Limit the twist").changed();
                    if limited {
                        edited |= ui.add(egui::Slider::new(&mut lo, -180.0..=0.0).suffix("°").text("Twist least")).changed();
                        edited |= ui.add(egui::Slider::new(&mut hi, 0.0..=180.0).suffix("°").text("Twist most")).changed();
                    }
                    if edited {
                        let limits = limited.then(|| Limits { min: lo.to_radians(), max: hi.to_radians(), step: None });
                        action = Some(PoseAction::SetTwist(selected.id, limits));
                    }
                }
            });
            super::empty_note(
                ui,
                "Defaults are conventions, not measurements: the library records \
                 nothing about how far a joint swings. A click hinge's 22.5° is \
                 the exception — that is what a click is.",
            );

        } else {
            crate::theme::titled(ui, "No joint", "pick one on the left, or click a part", true);
        }

        // PRD §22: pull a hand or a foot, and let the joints above it work
        // out the rest.
        section(ui, "reach");
        super::hint(ui, "Pull a hand or a foot and the joints above it follow. Name the part first.");
        chrome.live(ui, |ui| {
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt("litor.pose.ik.label")
                    .width(80.0)
                    .selected_text(EFFECTOR_LABELS[draft.ik_label.min(EFFECTOR_LABELS.len() - 1)])
                    .show_ui(ui, |ui| {
                        for (i, label) in EFFECTOR_LABELS.iter().enumerate() {
                            ui.selectable_value(&mut draft.ik_label, i, *label);
                        }
                    });
                if ui
                    .add_enabled(selection.is_some(), egui::Button::new("Pull by selected"))
                    .on_hover_text("Name the selected part as a hand, a foot or a target to drag")
                    .on_disabled_hover_text(SELECT_PART)
                    .clicked()
                {
                    action = Some(PoseAction::AddEffector(draft.ik_label));
                }
            });
            for (index, effector) in edits.effectors.iter().enumerate() {
                // Wrapped: name, chain and four buttons do not fit a dock.
                ui.horizontal_wrapped(|ui| {
                    let armed = draft.ik_armed == Some(index);
                    if ui
                        .selectable_label(armed, &effector.label)
                        .on_hover_text("Armed: drag it in the viewport")
                        .clicked()
                    {
                        action = Some(PoseAction::ArmIk(if armed { None } else { Some(index) }));
                    }
                    let mut chain = effector.chain;
                    if ui
                        .add(egui::DragValue::new(&mut chain).range(1..=8).suffix(" joints"))
                        .on_hover_text("How many joints above it may turn")
                        .changed()
                    {
                        action = Some(PoseAction::SetChain(index, chain));
                    }
                    if ui
                        .selectable_label(effector.pinned, "pin")
                        .on_hover_text("Held where it is while another is dragged")
                        .clicked()
                    {
                        action = Some(PoseAction::TogglePin(index));
                    }
                    if ui.small_button("Plant").on_hover_text("Down (or up) until it stands on the ground").clicked() {
                        action = Some(PoseAction::Plant(index));
                    }
                    if ui.small_button("Remove").clicked() {
                        action = Some(PoseAction::RemoveEffector(index));
                    }
                });
            }
            if let Some(index) = draft.ik_armed.filter(|i| *i < edits.effectors.len()) {
                ui.horizontal(|ui| {
                    for (axis, label) in ["X ", "Y ", "Z "].iter().enumerate() {
                        ui.add(egui::DragValue::new(&mut draft.ik_nudge[axis]).speed(0.1).range(-40.0..=40.0).prefix(*label));
                    }
                    if ui
                        .small_button("Move by")
                        .on_hover_text("Move the armed effector this many studs: right, up, toward the front")
                        .clicked()
                    {
                        action = Some(PoseAction::Nudge(index));
                    }
                });
                ui.label(
                    RichText::new("Drag the armed one; Shift-click a surface to reach for it")
                        .size(crate::theme::text::LABEL)
                        .color(super::MUTED),
                );
            }
            if !draft.ik_status.is_empty() {
                ui.label(RichText::new(&draft.ik_status).size(crate::theme::text::LABEL).color(super::MUTED));
            }
        });
        if edits.effectors.is_empty() {
            super::empty_note(
                ui,
                "Select a hand or a foot in the viewport, name it here, then \
                 arm it and drag: the joints above it follow, within their limits.",
            );
        }

        section(ui, "actions");
        chrome.live(ui, |ui| {
            if ui
                .add_enabled(!pose.is_empty(), egui::Button::new("Mirror left and right"))
                .on_hover_text("Each joint takes the angles of the one at its mirror image")
                .on_disabled_hover_text(NO_POSE)
                .clicked()
            {
                action = Some(PoseAction::MirrorPose);
            }
            if ui
                .add_enabled(!pose.is_empty(), egui::Button::new("Apply to the model"))
                .on_hover_text("Writes the pose into the parts, so it can be saved and exported")
                .on_disabled_hover_text(NO_POSE)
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
    });

    action
}

/// The colour a verdict is drawn in, here and in the viewport.
pub fn link_color(verdict: litor_build::rig::LinkVerdict) -> [u8; 3] {
    use litor_build::rig::LinkVerdict;
    match verdict {
        LinkVerdict::Rigid => [90, 200, 110],
        LinkVerdict::Joint => [240, 150, 60],
        LinkVerdict::Locked => [230, 210, 70],
        LinkVerdict::Shallow => [230, 80, 70],
        LinkVerdict::Inferred => [210, 90, 210],
        LinkVerdict::Touching => [120, 170, 120],
    }
}
