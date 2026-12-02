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

    /// Each gesture and what it does, most used first.
    pub fn mouse(self) -> &'static [(&'static str, &'static str)] {
        const PAN: (&str, &str) = ("Middle-drag", "pan");
        const ZOOM: (&str, &str) = ("Wheel", "zoom");
        match self {
            Self::BuildSelect => &[
                ("Click", "select"),
                ("Drag", "box select"),
                ("Shift", "add to selection"),
                ("Opt-drag", "drag a copy"),
                ("Right-drag", "orbit"),
                PAN,
                ZOOM,
                ("Right-click", "part menu"),
            ],
            Self::BuildPlace => &[
                ("Click", "place"),
                ("R", "rotate"),
                ("Esc", "stop placing"),
                ("Right-drag", "orbit"),
                PAN,
                ZOOM,
            ],
            Self::BuildPaint => &[
                ("Click", "paint"),
                ("Alt-click", "pick up the colour"),
                ("Drag", "orbit"),
                PAN,
                ZOOM,
                ("Esc", "back to Select"),
            ],
            Self::BuildDelete => &[("Click", "delete"), ("Drag", "orbit"), PAN, ZOOM, ("Esc", "back to Select")],
            Self::BuildMeasure => &[
                ("Click", "measure from a point"),
                ("Shift-click", "go on from the last point"),
                ("Alt-click", "the surface point, no snapping"),
                ("Drag", "orbit"),
                PAN,
                ZOOM,
                ("Esc", "clear"),
            ],
            Self::Pose => &[("Click", "pick a part"), ("Drag", "orbit"), PAN, ZOOM, ("Right-click", "part menu")],
            Self::PoseReach => &[
                ("Drag", "pull the hand or foot"),
                ("Shift-click", "reach for a point"),
                ("Right-drag", "orbit"),
                PAN,
                ZOOM,
            ],
            Self::Analyze => &[("Drag", "orbit"), PAN, ZOOM],
            Self::Photo => &[("Drag", "orbit"), PAN, ZOOM, ("Click", "focus, with depth of field on")],
            Self::PhotoLocked => &[("Camera lock", "on — untick it in Camera to move")],
        }
    }

    /// One line for the bottom of the viewport, in the interface's
    /// language: the table above is English, and each half is looked up.
    pub fn strip(self) -> String {
        self.mouse()
            .iter()
            .map(|(gesture, action)| format!("{} {}", t(*gesture), t(*action)))
            .collect::<Vec<_>>()
            .join("  ·  ")
    }
}

/// Keys the viewport reads itself, outside the command table.
pub const KEYS: &[(&str, &str)] = &[
    ("Rotate the part, or the selection by the step", "R / Shift+R"),
    ("Select, Move, Colour", "V, G, C"),
    ("Delete tool, with nothing selected", "Del"),
    ("Nudge the selection", "Arrow keys, as the screen faces; Shift for up and down"),
    ("Slide along an axle", "Left and Right, on the part being placed or the one part selected"),
    ("Fine drag", "Hold Shift while dragging"),
    ("Drag a copy", "Opt-drag a part or a gizmo arrow"),
    ("Turn by a typed angle", "Rotate, then type in the box by the ring and press Enter"),
    ("Key hints", "A card in the viewport's corner while Move or Rotate is in hand; its × hides it, Show key hints in Preferences, Build brings it back"),
    ("Turn a part on its pin or axle", "Select it and pick up Rotate: the ring sits on the joint, R, a typed angle and the ring turn about it"),
    ("Bend a hose", "Double-click it and drag an end; arrow keys turn the end, Shift finer"),
    ("Measure", "M, then click two points on parts; Shift-click chains, Alt-click skips snapping, Esc clears"),
    (
        "Look at the model another way",
        "S shaded, E shaded with edges, W wireframe, X see-through; Display in the viewport corner has them too, and Save viewport image makes a picture of the view",
    ),
    ("Custom grid or rotation step", "Move's Step menu or Rotate's Custom segment: type a length or an angle"),
    ("Bend through a point", "While bending, drag a control point or its arrows; Opt-click the line adds one"),
    ("Lock or delete a point", "Pick it, then L locks it and Delete removes it"),
    ("Stop placing / deselect / close", "Esc"),
    ("Pan", "Middle-drag, or Shift + right-drag"),
];

/// The strip along the bottom of the viewport. Off by default; View, Mouse
/// hints turns it on.
pub fn paint_strip(painter: &egui::Painter, viewport: egui::Rect, mode: Viewport) {
    let text = mode.strip();
    let font = egui::FontId::proportional(theme::text::LABEL);
    let galley = painter.layout_no_wrap(text, font, theme::INK);
    let pad = egui::vec2(theme::space::MD, theme::space::XS);
    let at = viewport.left_bottom() + egui::vec2(theme::space::MD, -theme::space::MD - galley.size().y - 2.0 * pad.y);
    let back = egui::Rect::from_min_size(at, galley.size() + 2.0 * pad);
    if back.width() > viewport.width() - 2.0 * theme::space::MD {
        return;
    }
    painter.rect_filled(back, theme::radius::CARD, theme::PANEL.gamma_multiply(0.85));
    painter.galley(at + pad, galley, theme::INK);
}

/// The body of the Keyboard and mouse window.
pub fn reference(ui: &mut Ui) {
    let heading = |ui: &mut Ui, text: &str| {
        ui.add_space(theme::space::MD);
        ui.label(RichText::new(text).size(theme::text::LABEL).color(theme::INK_MUTED));
    };
    heading(ui, t("MOUSE"));
    egui::Grid::new("litor.help.mouse").num_columns(2).spacing([theme::space::XL, theme::space::XS]).show(ui, |ui| {
        for mode in Viewport::ALL {
            ui.label(RichText::new(mode.title()).color(theme::INK));
            ui.label(mode.strip());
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

    #[test]
    fn every_viewport_says_how_to_move_or_why_not() {
        for mode in Viewport::ALL {
            let strip = mode.strip();
            assert!(
                strip.contains("orbit") || strip.contains("Camera lock"),
                "{} gives no way to turn the camera",
                mode.title()
            );
        }
    }

    #[test]
    fn build_puts_the_camera_on_the_right_button() {
        // The rule `handle_input` follows: in Build the plain drag selects,
        // everywhere else it orbits.
        assert!(Viewport::BuildSelect.mouse().contains(&("Drag", "box select")));
        assert!(Viewport::BuildSelect.mouse().contains(&("Right-drag", "orbit")));
        // Alt (Option) drags a copy, as in Studio; Shift is the fine drag.
        assert!(Viewport::BuildSelect.mouse().contains(&("Opt-drag", "drag a copy")));
        assert!(KEYS.contains(&("Fine drag", "Hold Shift while dragging")));
        for mode in [Viewport::Pose, Viewport::Analyze, Viewport::Photo] {
            assert!(mode.mouse().contains(&("Drag", "orbit")), "{}", mode.title());
        }
    }
}
