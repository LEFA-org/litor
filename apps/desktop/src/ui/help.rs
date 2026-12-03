//! How the viewport is driven, written down once.
//!
//! The mouse means different things in different modes — in Build a plain
//! drag draws a selection box and the camera is on the right button; in every
//! other mode a plain drag turns the camera. That was written nowhere but a
//! Preferences page, and wrongly. These tables are the one place it is
//! written: the strip along the bottom of the viewport, the Keyboard and
//! mouse window and Preferences, Input all read them.

use egui::{RichText, Ui};

use crate::app::command::Command;
use crate::i18n::t;
use crate::mouse::MouseScheme;
use crate::theme;

/// What the viewport is doing, as far as the mouse is concerned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Viewport {
    /// Build, with the Select tool.
    BuildSelect,
    /// Build, with a part armed to place.
    BuildPlace,
    /// Build, with the Colour tool: a click paints.
    BuildPaint,
    /// Build, with the Delete tool: a click removes.
    BuildDelete,
    /// Build, with the Measure tool: clicks pick points.
    BuildMeasure,
    Pose,
    /// Pose, with a hand or a foot armed to pull.
    PoseReach,
    Analyze,
    Photo,
    /// Photo, with Camera lock on.
    PhotoLocked,
}

impl Viewport {
    pub const ALL: [Self; 10] = [
        Self::BuildSelect,
        Self::BuildPlace,
        Self::BuildPaint,
        Self::BuildDelete,
        Self::BuildMeasure,
        Self::Pose,
        Self::PoseReach,
        Self::Analyze,
        Self::Photo,
        Self::PhotoLocked,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::BuildSelect => t("Build"),
            Self::BuildPlace => t("Build, placing a part"),
            Self::BuildPaint => t("Build, painting"),
            Self::BuildDelete => t("Build, deleting"),
            Self::BuildMeasure => t("Build, measuring"),
            Self::Pose => t("Pose"),
            Self::PoseReach => t("Pose, pulling a hand or foot"),
            Self::Analyze => t("Analyze"),
            Self::Photo => t("Photo"),
            Self::PhotoLocked => t("Photo, camera locked"),
        }
    }

    /// Whether the left drag is the camera's in this mode: nothing here wants
    /// it for a box or a pull. The rule `handle_input` follows ("the drag
    /// budget"): in BUILD's selecting tools the plain drag draws a box; in
    /// every other mode a plain drag can turn the camera.
    pub fn primary_is_free(self) -> bool {
        matches!(
            self,
            Self::BuildPaint | Self::BuildDelete | Self::BuildMeasure | Self::Pose | Self::Analyze | Self::Photo
        )
    }

    /// Each gesture that is not the camera's and what it does, most used
    /// first. [`CAMERA`] marks where the camera's gestures go: they depend
    /// on the mouse scheme, so [`Self::mouse`] fills them in.
    fn others(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Self::BuildSelect => &[
                ("Click", "select"),
                ("Drag", "box select"),
                ("Shift", "add to selection"),
                ("Opt-drag", "drag a copy"),
                CAMERA,
                ("Right-click", "part menu"),
            ],
            Self::BuildPlace => &[("Click", "place"), ("R", "rotate"), ("Esc", "stop placing"), CAMERA],
            Self::BuildPaint => &[("Click", "paint"), ("Alt-click", "pick up the colour"), CAMERA, ("Esc", "back to Select")],
            Self::BuildDelete => &[("Click", "delete"), CAMERA, ("Esc", "back to Select")],
            Self::BuildMeasure => &[
                ("Click", "measure from a point"),
                ("Shift-click", "go on from the last point"),
                ("Alt-click", "the surface point, no snapping"),
                CAMERA,
                ("Esc", "clear"),
            ],
            Self::Pose => &[("Click", "pick a part"), CAMERA, ("Right-click", "part menu")],
            Self::PoseReach => &[("Drag", "pull the hand or foot"), ("Shift-click", "reach for a point"), CAMERA],
            Self::Analyze => &[CAMERA],
            Self::Photo => &[CAMERA, ("Click", "focus, with depth of field on")],
            Self::PhotoLocked => &[("Camera lock", "on — untick it in Camera to move")],
        }
    }

    /// Each gesture and what it does, most used first, in the interface's
    /// language: the table is English, and each half is looked up. The
    /// camera's gestures are what `scheme` says they are.
    pub fn mouse(self, scheme: &MouseScheme) -> Vec<(String, String)> {
        let mut out = Vec::new();
        for &(gesture, action) in self.others() {
            if (gesture, action) == CAMERA {
                out.extend(
                    crate::mouse::camera_hints(scheme, self.primary_is_free())
                        .into_iter()
                        .map(|(gesture, action)| (gesture, action.to_owned())),
                );
            } else {
                out.push((t(gesture).to_owned(), t(action).to_owned()));
            }
        }
        out
    }

    /// One line for the bottom of the viewport.
    pub fn strip(self, scheme: &MouseScheme) -> String {
        self.mouse(scheme)
            .iter()
            .map(|(gesture, action)| format!("{gesture} {action}"))
            .collect::<Vec<_>>()
            .join("  ·  ")
    }
}

/// Where a mode's camera gestures go among its others.
const CAMERA: (&str, &str) = ("@camera", "");

/// Keys the viewport reads itself, outside the command table.
pub const KEYS: &[(&str, &str)] = &[
    ("Rotate the part, or the selection by the step", "R / Shift+R"),
    ("Select, Move, Colour", "V, G, C"),
    ("Delete tool, with nothing selected", "Del"),
    ("Nudge the selection", "Arrow keys, as the screen faces; Shift for up and down"),
    ("Slide along an axle", "Left and Right, on the part being placed or the one part selected"),
    ("Fine drag", "Hold Shift while dragging"),
    (
        "Tumble, roll and level the view",
        "Free tumble (Preferences, Controls) turns the model any way, over the top and underneath; Opt-drag rolls it about the line of sight; View, Level the horizon stands it upright",
    ),
    (
        "Turn a part about the screen",
        "Select it, pick up Rotate, choose Screen in Turn about: R, the ring and the angle box turn it as the picture looks",
    ),
    ("Drag a copy", "Opt-drag a part or a gizmo arrow"),
    ("Turn by a typed angle", "Rotate, then type in the box by the ring and press Enter"),
    ("Key hints", "A card in the viewport's corner while Move or Rotate is in hand; its × hides it, Show key hints in Preferences, Build brings it back"),
    ("Turn a part on its pin or axle", "Select it and pick up Rotate: the ring sits on the joint, R, a typed angle and the ring turn about it"),
    ("Bend a hose", "Double-click it and drag an end; arrow keys turn the end, Shift finer"),
    ("Measure", "M, then click two points on parts; Shift-click chains, Alt-click skips snapping, Esc clears"),
    ("Ask the Assistant", "Cmd+J, Edit, Assistant, or right-click a selection: say what should be better, look at what it suggests, apply what you tick"),
    (
        "See what a model costs",
        "Edit, Parts list: a line per part and colour. Get prices asks BrickLink once and keeps the answer; the list says how many lines are priced. Find cheaper parts in the Assistant suggests swaps",
    ),
    (
        "Look at the model another way",
        "S shaded, E shaded with edges, W wireframe, X see-through; Display in the viewport corner has them too, and Save viewport image makes a picture of the view, or Copy viewport image puts it on the clipboard",
    ),
    ("Custom grid or rotation step", "Move's Step menu or Rotate's Custom segment: type a length or an angle"),
    ("Bend through a point", "While bending, drag a control point or its arrows; Opt-click the line adds one"),
    ("Lock or delete a point", "Pick it, then L locks it and Delete removes it"),
    (
        "Find a part by photo",
        "Parts, Find by photo, or drop a picture on Build: Litor shows what would be sent, and sends it only when you press Send. Needs Online AI in Preferences, AI",
    ),
    (
        "Ask the AI to rephrase a search",
        "When a search is not understood, Ask the AI to rephrase sends only the words you typed; its answer is shown beside yours",
    ),
    ("Stop placing / deselect / close", "Esc"),
];

/// The strip along the bottom of the viewport. Off by default; View, Mouse
/// hints turns it on.
pub fn paint_strip(painter: &egui::Painter, viewport: egui::Rect, mode: Viewport, scheme: &MouseScheme) {
    let text = mode.strip(scheme);
    let font = egui::FontId::proportional(theme::text::LABEL);
    let galley = painter.layout_no_wrap(text, font, theme::ink());
    let pad = egui::vec2(theme::space::MD, theme::space::XS);
    let at = viewport.left_bottom() + egui::vec2(theme::space::MD, -theme::space::MD - galley.size().y - 2.0 * pad.y);
    let back = egui::Rect::from_min_size(at, galley.size() + 2.0 * pad);
    if back.width() > viewport.width() - 2.0 * theme::space::MD {
        return;
    }
    painter.rect_filled(back, theme::radius::CARD, theme::panel().gamma_multiply(0.85));
    painter.galley(at + pad, galley, theme::ink());
}

/// The body of the Keyboard and mouse window.
pub fn reference(ui: &mut Ui, scheme: &MouseScheme) {
    let heading = |ui: &mut Ui, text: &str| {
        ui.add_space(theme::space::MD);
        ui.label(RichText::new(text).size(theme::text::LABEL).color(theme::ink_muted()));
    };
    heading(ui, t("MOUSE"));
    egui::Grid::new("litor.help.mouse").num_columns(2).spacing([theme::space::XL, theme::space::XS]).show(ui, |ui| {
        for mode in Viewport::ALL {
            ui.label(RichText::new(mode.title()).color(theme::ink()));
            ui.label(mode.strip(scheme));
            ui.end_row();
        }
    });
    heading(ui, t("KEYS"));
    keys(ui);
    heading(ui, t("COMMANDS"));
    commands(ui);
}

/// The viewport's own keys.
pub fn keys(ui: &mut Ui) {
    for (action, keys) in KEYS {
        super::kv(ui, t(*action), t(*keys));
    }
}

/// Every command with a shortcut, read off the command table so this list
/// cannot drift from what the keyboard does.
pub fn commands(ui: &mut Ui) {
    for command in Command::all() {
        let keys: Vec<String> = command.shortcuts().iter().map(|s| s.label()).collect();
        if !keys.is_empty() {
            super::kv(ui, &command.label(), &keys.join(" / "));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mouse::Preset;

    fn has(list: &[(String, String)], gesture: &'static str, action: &'static str) -> bool {
        list.iter().any(|(g, a)| g == t(gesture) && a == t(action))
    }

    #[test]
    fn every_viewport_says_how_to_move_or_why_not_under_every_scheme() {
        for preset in Preset::ALL {
            let scheme = preset.scheme();
            for mode in Viewport::ALL {
                let strip = mode.strip(&scheme);
                assert!(
                    strip.contains(t("orbit")) || strip.contains(t("Camera lock")),
                    "{preset:?}, {}: gives no way to turn the camera",
                    mode.title()
                );
                if mode != Viewport::PhotoLocked {
                    assert!(strip.contains(t("zoom")) && strip.contains(t("pan")), "{preset:?}, {}", mode.title());
                }
            }
        }
    }

    #[test]
    fn build_puts_the_camera_on_the_right_button_in_litors_own_scheme() {
        // The rule `handle_input` follows: in Build the plain drag selects,
        // everywhere else it orbits.
        let litor = Preset::Litor.scheme();
        let select = Viewport::BuildSelect.mouse(&litor);
        assert!(has(&select, "Drag", "box select"));
        assert!(has(&select, "Right-drag", "orbit"));
        assert!(has(&select, "Middle-drag", "pan"));
        assert!(has(&select, "Wheel", "zoom"));
        // Alt (Option) drags a copy, as in Studio; Shift is the fine drag.
        assert!(has(&select, "Opt-drag", "drag a copy"));
        assert!(KEYS.contains(&("Fine drag", "Hold Shift while dragging")));
        for mode in [Viewport::Pose, Viewport::Analyze, Viewport::Photo] {
            assert!(has(&mode.mouse(&litor), "Drag", "orbit"), "{}", mode.title());
        }
    }

    #[test]
    fn the_strip_follows_the_scheme() {
        let blender = Preset::Blender.scheme();
        let select = Viewport::BuildSelect.mouse(&blender);
        assert!(has(&select, "Middle-drag", "orbit"));
        assert!(!has(&select, "Right-drag", "orbit"), "right is free in Blender's");
        assert!(has(&select, "Drag", "box select"), "and the box is still the left drag");
        assert!(!has(&Viewport::Pose.mouse(&blender), "Drag", "orbit"), "no left-drag orbit in Blender's, even in Pose");

        let studio = Preset::Studio.scheme();
        assert!(!has(&Viewport::Analyze.mouse(&studio), "Drag", "orbit"));
        assert!(has(&Viewport::Analyze.mouse(&studio), "Right-drag", "orbit"));

        let pad = Preset::Trackpad.scheme();
        let analyze = Viewport::Analyze.mouse(&pad);
        assert!(has(&analyze, "Two-finger scroll", "pan") && has(&analyze, "Pinch", "zoom"), "{analyze:?}");
        assert!(has(&analyze, "Drag", "orbit"), "a one-finger drag still turns it where nothing else wants it");
    }
}
