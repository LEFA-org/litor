//! POSE workspace: where a model bends, and bending it.
//!
//! The rig is read off the model rather than authored — see
//! [`litor_build::rig`]. Three places show it, after the design's POSE frame:
//!
//! * **The left dock, "Rig"** — what auto rig found: the bodies and the
//!   joints between them, as a tree. See [`rig`].
//! * **The right dock, "Joint"** — one joint, and the joints auto rig is not
//!   sure about. See [`joint`].
//! * **The bottom panel's Poses tab** — the saved poses, as cards. See
//!   [`library`].
//!
//! Those three draw from plain values, so a test can drive them without a
//! rig. What is left in this file is the rig's workings — the check, why a
//! part is where it is, reaching with a hand or a foot, and editing a joint's
//! limits — which read the rig itself and wait behind a fold or a popover.

use crate::i18n::{t, tf};
use crate::ui::kit::{self, Tip};
use egui::{RichText, Ui};
use glam::Vec3;
use litor_build::rig::{Joint, JointId, Limits, LinkKind, LinkVerdict, Rig, RigEdits};
use litor_parts::joints::Port;

pub mod joint;
pub mod library;
pub mod rig;

pub use joint::JointTab;
pub use rig::RigFilter;

// What the greyed-out controls say on hover.
pub const SELECT_PART: &str = "Select a part in the viewport first";
pub const MARK_THEN_SELECT: &str = "Mark one part, then select another";
pub const NO_POSE: &str = "Move a joint first: the pose is still the rest pose";

/// What the docks want done.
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
    /// Select the parts that run into each other in the pose, and frame them.
    ShowCollisions,
    /// Select the two parts of a joint whose load is listed, and frame them.
    ShowJointLoad(JointId),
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
    /// Give one joint's angles, mirrored, to the joint at its mirror image.
    MirrorJoint(JointId),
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

/// An effector's label as the docks write it. The project keeps the English
/// one of [`EFFECTOR_LABELS`], so a saved rig reads in whatever language the
/// interface is in; any other label is shown as it was saved.
pub fn effector_label(label: &str) -> &str {
    EFFECTOR_LABELS.iter().find(|l| **l == label).map_or(label, |l| t(l))
}

/// When the rig in hand was built, for the Rig dock's meta line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Built {
    /// The workspace revision it was built from.
    pub rig_at: u64,
    /// Seconds since the Unix epoch.
    pub at: u64,
    /// The saved revision of the document, when the model was the saved one.
    pub from_revision: Option<u64>,
}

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
    /// Asked for from elsewhere (the status bar's health line): open the
    /// Joint dock on its Review tab.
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
    /// Which joints the Rig tree lists.
    pub rig_filter: RigFilter,
    /// Which tab the Joint dock shows.
    pub joint_tab: JointTab,
    /// When the rig in hand was built.
    pub built: Option<Built>,
    /// Pick on model: the joint whose pivot the next part clicked sets, and
    /// the selection revision when it was armed.
    pub picking: Option<(JointId, u64)>,
    /// The name typed into Save as new….
    pub save_as: String,
    /// The name typed into a pose card's menu to rename it.
    pub rename: String,
    /// The Rig tree's rows, and what they were read from: working them out
    /// asks every joint how sure auto rig is of it, which is not a per-frame
    /// cost.
    pub rows: Option<(u64, Vec<rig::RigRow>)>,
}

/// Which dock is being drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Side {
    Left,
    Right,
}

/// A joint's kind as the docks write it: "Ball", "Hinge", "Click hinge".
pub fn kind_label(port: Port) -> String {
    // A socket's joint is a ball joint.
    let port = if port.is_ball() { Port::Ball } else { port };
    let label = t(port.label());
    let mut chars = label.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// A body's name: what the model's author called it, or its place in the
/// rig when they did not say.
pub fn body_name(rig: &Rig, id: litor_build::rig::SegmentId) -> String {
    let named = rig.segment(id).map(|s| s.name.trim()).filter(|n| !n.is_empty());
    match named {
        Some(name) => name.to_owned(),
        None => {
            let index = rig.segments.iter().position(|s| s.id == id).unwrap_or(0);
            tf("Body {n}", &[("n", &(index + 1))])
        }
    }
}

/// A joint's name. The engine names bodies, not joints, so a joint is called
/// by the body it moves.
pub fn joint_name(rig: &Rig, joint: &Joint) -> String {
    tf("{name} joint", &[("name", &body_name(rig, joint.child))])
}

// ---------------------------------------------------------------------------
// the rig check
// ---------------------------------------------------------------------------

/// One line of what auto rig is not sure about.
#[derive(Debug, Clone, PartialEq)]
pub struct CheckLine {
    /// Amber, with an icon: it wants a look. Otherwise a quiet note.
    pub warn: bool,
    pub text: String,
    /// A way to act on it, when there is one.
    pub action: Option<(&'static str, &'static str, PoseAction)>,
}

/// What auto rig is not sure about, as lines. A rig always comes out of a
/// model; these are the ways it can be worth arguing with, and hiding them
/// would leave a builder wondering why a piece will not bend.
pub fn check_lines(rig: &Rig, seatable: usize, missing: &[litor_build::import::MissingPart]) -> Vec<CheckLine> {
    let check = rig.check;
    let mut out = Vec::new();
    let mut line = |warn: bool, text: String| out.push(CheckLine { warn, text, action: None });
    // A part no library has is a hole in the model, and a hole among dark
    // parts looks exactly like a part that rendered badly.
    if !missing.is_empty() {
        let mut kinds: std::collections::BTreeMap<&str, usize> = Default::default();
        for m in missing {
            *kinds.entry(m.designation.as_str()).or_default() += 1;
        }
        let list: Vec<String> = kinds.iter().map(|(d, n)| format!("{d} ×{n}")).collect();
        line(
            true,
            tf(
                "{n} parts are in no library on this machine — {list}. The rig cannot see them.",
                &[("n", &missing.len()), ("list", &list.join(", "))],
            ),
        );
    }
    if check.roots > 1 {
        line(true, tf("{n} separate pieces — nothing joins them, so each holds still on its own", &[("n", &check.roots)]));
    }
    if check.islands > 0 {
        line(true, tf("{n} of those have no joint at all: {parts} parts move with nothing", &[("n", &check.islands), ("parts", &check.island_parts)]));
    }
    if check.inferred > 0 {
        line(
            true,
            tf(
                "{n} parts are held by nothing this can confirm and ride on what they touch ({attachments} attachments)",
                &[("n", &check.inferred_parts), ("attachments", &check.inferred)],
            ),
        );
    }
    if check.rehung > 0 {
        line(false, tf("{n} struts are jointed at both ends and follow the far end — a closed loop is not solved", &[("n", &check.rehung)]));
    }
    if check.welded_shut > 0 {
        line(false, tf("{n} joints are held shut — both halves are fixed to the same piece", &[("n", &check.welded_shut)]));
    }
    if check.loops > 0 {
        line(false, tf("{n} joints close a loop through three pieces or more and cannot be offered", &[("n", &check.loops)]));
    }
    if check.locked > 0 {
        line(false, tf("{n} joints are also held rigidly — studs across a ball, say — so they do not move", &[("n", &check.locked)]));
    }
    if check.rejected > 0 {
        line(false, tf("{n} joint parts meet a mate without going into it", &[("n", &check.rejected)]));
    }
    if check.unseated > 0 {
        line(false, tf("{n} balls sit beside their socket and are taken as joints anyway", &[("n", &check.unseated)]));
    }
    if check.doubled > 0 {
        line(false, tf("{n} joints join two pieces that are already joined — offered once", &[("n", &check.doubled)]));
    }
    // Parts dropped next to a connection without making it. The rig can only
    // guess what holds them; moving them is the answer that is not a guess.
    if seatable > 0 {
        out.push(CheckLine {
            warn: true,
            text: tf("{n} parts sit just short of a connection and are held by nothing", &[("n", &seatable)]),
            action: Some((t("Seat them"), t("Move each onto the connection it points at, then run auto rig"), PoseAction::SeatLoose)),
        });
    }
    out
}

// ---------------------------------------------------------------------------
// why a part is where it is
// ---------------------------------------------------------------------------

/// What the rig decided about one part, and the way to decide it otherwise.
///
/// A wrong grouping is a relation that should not have been accepted, or one
/// that was turned down and should not have been, and the list says which.
pub fn why(
    ui: &mut Ui,
    rig: &Rig,
    part: litor_model::PartInstanceId,
    name_of: &dyn Fn(litor_model::PartInstanceId) -> String,
) -> Option<PoseAction> {
    let mut action = None;
    let links = rig.links_of(part);
    joint::quiet(ui, &tf("{name} · {n} relations", &[("name", &name_of(part)), ("n", &links.len())]));
    // What moves this part. A builder who says "this one is fixed to the
    // body" is looking at a part, not at a joint.
    if let Some(joint) = rig.joint_of_part(part).and_then(|j| rig.joint(j)) {
        ui.horizontal_wrapped(|ui| {
            joint::quiet(
                ui,
                &tf(
                    "Moved by {joint} · {n} parts go with it",
                    &[("joint", &joint_name(rig, joint)), ("n", &rig.moved_by(joint.id).len())],
                ),
            );
            if kit::small_button(ui, t("Fix"))
                .tip(t("This does not move: weld that joint and run auto rig"))
                .clicked()
            {
                action = Some(PoseAction::WeldPair(litor_build::rig::pair(joint.parts.0, joint.parts.1)));
            }
        });
    }
    if links.is_empty() {
        joint::quiet(ui, t("Held by nothing, touching nothing: it moves with nothing"));
    }
    egui::ScrollArea::vertical().id_salt("litor.pose.why").max_height(160.0).show(ui, |ui| {
        for link in links {
            let other = if link.parts.0 == part { link.parts.1 } else { link.parts.0 };
            let depth = link.depth.map(|d| tf(" · {d} LDU in", &[("d", &format!("{d:.1}"))])).unwrap_or_default();
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(format!("{} · {} · {}{depth}", name_of(other), link_kind_label(link.kind), t(link.verdict.label())))
                        .color(crate::theme::ink_muted())
                        .size(crate::theme::text::LABEL),
                );
                match link.verdict {
                    LinkVerdict::Joint => {
                        if kit::small_button(ui, t("Fix")).tip(t("These two do not move against each other")).clicked() {
                            action = Some(PoseAction::WeldPair(link.parts));
                        }
                    }
                    LinkVerdict::Shallow => {
                        if let LinkKind::Port(port) = link.kind
                            && kit::small_button(ui, crate::ui::build::in_context(t("Turn · make a joint"), "Turn · make a joint", "Turn")).tip(t("These two do move: make it a joint")).clicked()
                        {
                            action = Some(PoseAction::CutPair(link.parts, port));
                        }
                    }
                    _ => {}
                }
            });
        }
    });
    action
}

/// What a relation was found from, as the WHY list writes it:
/// [`LinkKind::label`] in the interface's language.
fn link_kind_label(kind: LinkKind) -> String {
    match kind {
        LinkKind::Connector => t("studs / axle").into(),
        LinkKind::Inserted => t("stud inside (measured)").into(),
        LinkKind::Turning => t("pin").into(),
        LinkKind::Port(p) => t(p.label()).into(),
        LinkKind::Bond => t("held by hand").into(),
        LinkKind::Weld => t("welded by hand").into(),
        LinkKind::Cut(p) => tf("{kind} cut by hand", &[("kind", &t(p.label()))]),
        LinkKind::Contact => t("contact").into(),
    }
}

// ---------------------------------------------------------------------------
// reach
// ---------------------------------------------------------------------------

/// PRD §22: pull a hand or a foot, and let the joints above it work out the
/// rest.
pub fn reach(ui: &mut Ui, draft: &mut Draft, edits: &RigEdits, has_selection: bool) -> Option<PoseAction> {
    let mut action = None;
    joint::quiet(ui, t("Pull a hand or a foot and the joints above it follow. Name the part first."));
    ui.horizontal(|ui| {
        kit::ComboBox::from_id_salt("litor.pose.ik.label")
            .width(80.0)
            .selected_text(t(EFFECTOR_LABELS[draft.ik_label.min(EFFECTOR_LABELS.len() - 1)]))
            .show_ui(ui, |ui| {
                for (i, label) in EFFECTOR_LABELS.iter().enumerate() {
                    kit::selectable_value(ui, &mut draft.ik_label, i, t(label));
                }
            });
        if ui
            .add_enabled(has_selection, kit::Button::new(t("Pull by selected")))
            .tip(t("Name the selected part as a hand, a foot or a target to drag"))
            .disabled_tip(t(SELECT_PART))
            .clicked()
        {
            action = Some(PoseAction::AddEffector(draft.ik_label));
        }
    });
    for (index, effector) in edits.effectors.iter().enumerate() {
        // Wrapped: name, chain and four buttons do not fit a dock.
        ui.horizontal_wrapped(|ui| {
            let armed = draft.ik_armed == Some(index);
            if kit::selectable_label(ui, armed, effector_label(&effector.label)).tip(t("Armed: drag it in the viewport")).clicked() {
                action = Some(PoseAction::ArmIk(if armed { None } else { Some(index) }));
            }
            let mut chain = effector.chain;
            if ui
                .add(kit::DragValue::new(&mut chain).range(1..=8).suffix(t(" joints")))
                .tip(t("How many joints above it may turn"))
                .changed()
            {
                action = Some(PoseAction::SetChain(index, chain));
            }
            if kit::selectable_label(ui, effector.pinned, t("Pin")).tip(t("Held where it is while another is dragged")).clicked() {
                action = Some(PoseAction::TogglePin(index));
            }
            if kit::small_button(ui, t("Plant")).tip(t("Down (or up) until it stands on the ground")).clicked() {
                action = Some(PoseAction::Plant(index));
            }
            if kit::small_button(ui, t("Remove")).clicked() {
                action = Some(PoseAction::RemoveEffector(index));
            }
        });
    }
    if let Some(index) = draft.ik_armed.filter(|i| *i < edits.effectors.len()) {
        ui.horizontal(|ui| {
            for (axis, label) in ["X ", "Y ", "Z "].iter().enumerate() {
                ui.add(kit::DragValue::new(&mut draft.ik_nudge[axis]).speed(0.1).range(-40.0..=40.0).prefix(*label));
            }
            if kit::small_button(ui, t("Move by"))
                .tip(t("Move the armed effector this many studs: right, up, toward the front"))
                .clicked()
            {
                action = Some(PoseAction::Nudge(index));
            }
        });
        joint::quiet(ui, t("Drag the armed one; Shift-click a surface to reach for it"));
    }
    if !draft.ik_status.is_empty() {
        joint::quiet(ui, &draft.ik_status);
    }
    action
}

// ---------------------------------------------------------------------------
// limits
// ---------------------------------------------------------------------------

/// How far a joint may turn, edited: the popover behind "Edit limits".
///
/// Defaults are conventions, not measurements: the library records nothing
/// about how far a joint swings. A click hinge's 22.5° is the exception —
/// that is what a click is.
pub fn limits_editor(ui: &mut Ui, selected: &Joint) -> Option<PoseAction> {
    let mut action = None;
    if selected.is_ball() {
        joint::quiet(ui, t("The cone a ball swings in, for Tilt and Swing."));
    }
    let mut limits = selected.limits;
    let (mut lo, mut hi) = (limits.min.to_degrees(), limits.max.to_degrees());
    let mut edited = ui.add(kit::Slider::new(&mut lo, -180.0..=0.0).suffix("°").text(t("Least"))).changed();
    edited |= ui.add(kit::Slider::new(&mut hi, 0.0..=180.0).suffix("°").text(t("Most"))).changed();

    let mut ratchets = limits.step.is_some();
    let mut step = limits.step.unwrap_or(22.5_f32.to_radians()).to_degrees();
    ui.horizontal(|ui| {
        edited |= kit::checkbox(ui, &mut ratchets, t("Clicks every"))
            .tip(t("A click hinge holds sixteen positions in a turn"))
            .changed();
        edited |= ui
            .add_enabled(ratchets, kit::DragValue::new(&mut step).range(1.0..=90.0).suffix("°"))
            .disabled_tip(t("Tick Clicks every first"))
            .changed();
    });
    if edited {
        limits.min = lo.to_radians();
        limits.max = hi.to_radians();
        limits.step = ratchets.then(|| step.to_radians());
        action = Some(PoseAction::SetLimits(selected.id, limits));
    }
    ui.horizontal_wrapped(|ui| {
        if kit::small_button(ui, tf("Usual for a {kind}", &[("kind", &t(selected.port.label()))])).clicked() {
            action = Some(PoseAction::SetLimits(selected.id, Limits::of(selected.port)));
        }
        if kit::small_button(ui, t("Free")).tip(t("Turns any amount either way")).clicked() {
            action = Some(PoseAction::SetLimits(selected.id, Limits::FREE));
        }
    });
    if selected.is_ball() {
        ui.horizontal_wrapped(|ui| {
            theme_label(ui, t("Hold"));
            for (k, name) in ["Tilt", "Swing", "Twist"].into_iter().enumerate() {
                let mut held = selected.axis_locked[k];
                if kit::checkbox(ui, &mut held, t(name)).changed() {
                    action = Some(PoseAction::SetAxisLocked(selected.id, k, held));
                }
            }
        });
        let mut limited = selected.twist.is_some();
        let twist = selected.twist.unwrap_or(Limits { min: -90f32.to_radians(), max: 90f32.to_radians(), step: None });
        let (mut lo, mut hi) = (twist.min.to_degrees(), twist.max.to_degrees());
        let mut edited = kit::checkbox(ui, &mut limited, t("Limit the twist")).changed();
        if limited {
            edited |= ui.add(kit::Slider::new(&mut lo, -180.0..=0.0).suffix("°").text(t("Twist least"))).changed();
            edited |= ui.add(kit::Slider::new(&mut hi, 0.0..=180.0).suffix("°").text(t("Twist most"))).changed();
        }
        if edited {
            let limits = limited.then(|| Limits { min: lo.to_radians(), max: hi.to_radians(), step: None });
            action = Some(PoseAction::SetTwist(selected.id, limits));
        }
    }
    action
}

fn theme_label(ui: &mut Ui, text: &str) {
    crate::theme::label(ui, text);
}

/// The colour a verdict is drawn in, in the viewport.
pub fn link_color(verdict: litor_build::rig::LinkVerdict) -> egui::Color32 {
    use crate::theme::viewport;
    use litor_build::rig::LinkVerdict;
    match verdict {
        LinkVerdict::Rigid => viewport::link_rigid(),
        LinkVerdict::Joint => viewport::link_joint(),
        LinkVerdict::Locked => viewport::link_locked(),
        LinkVerdict::Shallow => viewport::link_shallow(),
        LinkVerdict::Inferred => viewport::link_inferred(),
        LinkVerdict::Touching => viewport::link_touching(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kind_reads_as_a_word_with_a_capital() {
        assert_eq!(kind_label(Port::Ball), "Ball");
        assert_eq!(kind_label(Port::Socket), "Ball", "a socket's joint is a ball joint");
        assert_eq!(kind_label(Port::Click), "Click hinge");
        assert_eq!(kind_label(Port::Hinge), "Hinge");
    }
}
