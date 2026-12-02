//! What the mouse does to the camera: one table, read by the viewport.
//!
//! Orbit, pan and zoom used to be spelled out in the viewport's input
//! handler — right button orbits, middle button pans, the wheel zooms, and
//! outside BUILD the left button orbits too. Anyone coming from another tool
//! has other habits, and a trackpad has no middle button at all, so the
//! handler now asks a [`MouseScheme`] instead of knowing the answer, and
//! Settings › Controls picks which scheme that is.
//!
//! Only the *camera* is here. A click that picks, a drag that boxes parts in
//! and the gizmo's handles are not camera moves and keep their buttons in
//! every scheme: the left button selects, in BUILD it also draws the box, and
//! a handle takes the left drag before the camera sees it (`app.rs`,
//! "the drag budget").
//!
//! Pure: nothing here touches egui's input state, so every mapping is a unit
//! test. The viewport turns a drag or a scroll into [`Held`] and a [`Button`]
//! and applies what comes back.

use serde::{Deserialize, Serialize};

use crate::i18n::{t, tf};

/// A mouse button, as the camera cares about them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Primary,
    Secondary,
    Middle,
}

impl Button {
    pub fn label(self) -> &'static str {
        match self {
            Self::Primary => t("Left button"),
            Self::Secondary => t("Right button"),
            Self::Middle => t("Middle button"),
        }
    }

    pub const fn egui(self) -> egui::PointerButton {
        match self {
            Self::Primary => egui::PointerButton::Primary,
            Self::Secondary => egui::PointerButton::Secondary,
            Self::Middle => egui::PointerButton::Middle,
        }
    }

    pub const fn from_egui(button: egui::PointerButton) -> Option<Self> {
        match button {
            egui::PointerButton::Primary => Some(Self::Primary),
            egui::PointerButton::Secondary => Some(Self::Secondary),
            egui::PointerButton::Middle => Some(Self::Middle),
            _ => None,
        }
    }
}

/// The modifier keys held, as far as the camera reads them. `command` is
/// Ctrl, or ⌘ on a Mac: egui's own reading of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Held {
    pub shift: bool,
    pub command: bool,
    pub alt: bool,
}

impl Held {
    pub const NONE: Self = Self { shift: false, command: false, alt: false };
    pub const SHIFT: Self = Self { shift: true, ..Self::NONE };
    pub const COMMAND: Self = Self { command: true, ..Self::NONE };
    pub const ALT: Self = Self { alt: true, ..Self::NONE };

    pub const fn from_egui(m: egui::Modifiers) -> Self {
        Self { shift: m.shift, command: m.command, alt: m.alt }
    }

    /// Whether every key `needed` asks for is down. A key it does not ask
    /// for may be down too: Shift still reaches a part picked with the right
    /// button's drag.
    pub const fn covers(self, needed: Self) -> bool {
        (!needed.shift || self.shift) && (!needed.command || self.command) && (!needed.alt || self.alt)
    }
}

/// One way to start a drag: a button, and the keys that go with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Drag {
    pub button: Button,
    pub with: Held,
}

impl Drag {
    pub const fn new(button: Button) -> Self {
        Self { button, with: Held::NONE }
    }

    pub const fn plus(button: Button, with: Held) -> Self {
        Self { button, with }
    }

    fn matches(self, button: Button, held: Held) -> bool {
        self.button == button && held.covers(self.with)
    }

    /// `Right button`, `Shift + Right button`.
    pub fn label(self) -> String {
        let keys = self.label_keys();
        if keys.is_empty() { self.button.label().to_owned() } else { format!("{keys} + {}", self.button.label()) }
    }

    /// As a hint writes it: `Right-drag`, `Shift + Middle-drag`.
    pub fn hint(self) -> String {
        let word = match self.button {
            Button::Primary => t("Left-drag"),
            Button::Secondary => t("Right-drag"),
            Button::Middle => t("Middle-drag"),
        };
        let keys = self.label_keys();
        if keys.is_empty() { word.to_owned() } else { format!("{keys} + {word}") }
    }

    /// Just the keys: `Shift`, `Ctrl/Cmd + Shift`, or nothing.
    pub fn label_keys(self) -> String {
        [(self.with.command, command_key()), (self.with.shift, "Shift"), (self.with.alt, alt_key())]
            .into_iter()
            .filter_map(|(on, name)| on.then_some(name))
            .collect::<Vec<_>>()
            .join(" + ")
    }
}

/// What the machine calls the command key: Cmd on a Mac, Ctrl elsewhere. Key
/// names are not translated.
pub fn command_key() -> &'static str {
    if crate::i18n::platform() == crate::i18n::Platform::Mac { "Cmd" } else { "Ctrl" }
}

/// And the alternate key: Opt on a Mac, Alt elsewhere.
pub fn alt_key() -> &'static str {
    if crate::i18n::platform() == crate::i18n::Platform::Mac { "Opt" } else { "Alt" }
}

/// What a camera drag does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Move {
    Orbit,
    Pan,
    /// A drag up and down that dollies in and out.
    Zoom,
    /// A drag that turns the picture about the line of sight. Only the free
    /// tumble has one: Alt (Opt on a Mac) held on whatever drag orbits.
    Roll,
}

/// How an orbit drag turns the view. A preference of its own, beside the
/// mouse scheme: the scheme says *which* drag orbits, this says *what* it does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default, Hash)]
pub enum OrbitStyle {
    /// Turns about the vertical and tilts no further than the poles, so the
    /// baseplate stays flat. What Litor did before there was a choice.
    Turntable,
    /// Turns about the screen's own axes, with no pole to stop at: over the
    /// top, underneath, upside down, and a roll on Alt. Last, because it is
    /// the default and what a name this build does not know reads as.
    #[default]
    #[serde(other)]
    Free,
}

impl OrbitStyle {
    pub const ALL: [Self; 2] = [Self::Turntable, Self::Free];

    pub fn label(self) -> &'static str {
        match self {
            Self::Turntable => t("Turntable"),
            Self::Free => t("Free tumble"),
        }
    }

    /// One line on what it does.
    pub fn blurb(self) -> String {
        match self {
            Self::Turntable => t("The model turns about the vertical and the view tilts no further than straight above or below, so the baseplate always stays flat.").to_owned(),
            Self::Free => format!(
                "{} {}",
                t("The model tumbles any way you drag it: over the top, underneath, upside down. The view never locks at a pole."),
                tf(
                    "Hold {key} while dragging to roll it about the line of sight; Level the horizon in the View menu stands it upright again.",
                    &[("key", &alt_key())],
                ),
            ),
        }
    }
}

/// What the wheel and a two-finger scroll do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wheel {
    /// The wheel dollies. A mouse's, and every tool's habit.
    Zoom,
    /// A scroll slides the view, which is what two fingers on a trackpad
    /// mean, and pinch dollies. (Alt + scroll would be the natural orbit, but
    /// egui folds both axes of an Alt scroll into one, so it could only tilt.)
    Pan,
}

/// What a scroll does to the camera, once the scheme has read it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Scroll {
    Nothing,
    Zoom(f32),
    Pan(f32, f32),
}

/// The whole table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MouseScheme {
    /// Drags that pan. Read before zoom and orbit, so `Shift + Right` can
    /// pan where `Right` alone orbits.
    pub pan: &'static [Drag],
    /// Drags that dolly.
    pub zoom: &'static [Drag],
    /// Drags that orbit.
    pub orbit: &'static [Drag],
    /// Whether the left button orbits wherever it has nothing better to do:
    /// in POSE, ANALYZE and PHOTO, and in BUILD under Pan, Measure and the
    /// other tools that do not draw a box. In the box-drawing tools the left
    /// drag is the box, whatever this says.
    pub primary_orbits_when_free: bool,
    pub wheel: Wheel,
    /// What an orbit drag does. The tables below are the turntable's; the
    /// viewport asks for the preference with [`Self::with_orbit`].
    pub orbit_style: OrbitStyle,
}

impl MouseScheme {
    /// This scheme, its orbit drag doing what `style` says.
    pub const fn with_orbit(mut self, style: OrbitStyle) -> Self {
        self.orbit_style = style;
        self
    }

    /// What a drag by `button` with `held` does, if it is a camera move.
    ///
    /// `primary_is_free` is whether the left button has no other use here:
    /// the viewport says so, because it alone knows whether a box select or
    /// a gizmo has the drag.
    pub fn drag(&self, button: Button, held: Held, primary_is_free: bool) -> Option<Move> {
        let any = |list: &[Drag]| list.iter().any(|d| d.matches(button, held));
        if any(self.pan) {
            Some(Move::Pan)
        } else if any(self.zoom) {
            Some(Move::Zoom)
        } else if any(self.orbit) || (self.primary_orbits_when_free && primary_is_free && button == Button::Primary) {
            // The free tumble reads Alt on the drag that orbits as a roll;
            // a turntable has no roll, so there Alt is as it always was.
            if self.orbit_style == OrbitStyle::Free && held.alt { Some(Move::Roll) } else { Some(Move::Orbit) }
        } else {
            None
        }
    }

    /// What a scroll of `(x, y)` points does, and a pinch by
    /// `pinch` (1.0 is none; above 1 spreads the fingers). A pinch always
    /// dollies: it is the same gesture in every scheme.
    pub fn scroll(&self, x: f32, y: f32, pinch: f32) -> Scroll {
        if pinch.is_finite() && (pinch - 1.0).abs() > 1e-4 {
            return Scroll::Zoom(pinch.ln() / PINCH_PER_ZOOM);
        }
        if x.abs() < f32::EPSILON && y.abs() < f32::EPSILON {
            return Scroll::Nothing;
        }
        match self.wheel {
            Wheel::Zoom => Scroll::Zoom(y),
            Wheel::Pan => Scroll::Pan(x, y),
        }
    }

    /// How far a drag of `dy` points dollies: the same amount a wheel of
    /// that many points would, at the wheel's own rate.
    pub fn zoom_drag(dy: f32) -> f32 {
        -dy * ZOOM_DRAG_GAIN
    }
}

/// `Camera::zoom` scales the distance by `exp(-scroll * 0.0015)`; this is
/// that rate, so a pinch of factor `f` reads as `ln f / 0.0015` points of
/// scroll.
const PINCH_PER_ZOOM: f32 = 0.0015;
/// A zoom drag moves the camera this much per point: a little over the
/// wheel's notch, as a drag is slower than a flick.
const ZOOM_DRAG_GAIN: f32 = 3.0;

const LITOR: MouseScheme = MouseScheme {
    pan: &[Drag::new(Button::Middle), Drag::plus(Button::Secondary, Held::SHIFT)],
    zoom: &[],
    orbit: &[Drag::new(Button::Secondary)],
    primary_orbits_when_free: true,
    wheel: Wheel::Zoom,
    orbit_style: OrbitStyle::Turntable,
};

const STUDIO: MouseScheme = MouseScheme {
    pan: &[Drag::new(Button::Middle), Drag::plus(Button::Secondary, Held::COMMAND)],
    zoom: &[],
    orbit: &[Drag::new(Button::Secondary)],
    primary_orbits_when_free: false,
    wheel: Wheel::Zoom,
    orbit_style: OrbitStyle::Turntable,
};

const BLENDER: MouseScheme = MouseScheme {
    pan: &[Drag::plus(Button::Middle, Held::SHIFT)],
    zoom: &[Drag::plus(Button::Middle, Held::COMMAND)],
    orbit: &[Drag::new(Button::Middle)],
    primary_orbits_when_free: false,
    wheel: Wheel::Zoom,
    orbit_style: OrbitStyle::Turntable,
};

const TRACKPAD: MouseScheme = MouseScheme {
    pan: &[Drag::new(Button::Middle), Drag::plus(Button::Secondary, Held::SHIFT)],
    zoom: &[],
    orbit: &[Drag::new(Button::Secondary), Drag::plus(Button::Primary, Held::COMMAND)],
    primary_orbits_when_free: true,
    wheel: Wheel::Pan,
    orbit_style: OrbitStyle::Turntable,
};

/// The schemes Settings › Controls offers. Only the name is stored: the table
/// is this build's, so a scheme can be corrected later without a file
/// remembering the old one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default, Hash)]
pub enum Preset {
    /// Bricklink Studio's habits.
    Studio,
    /// Blender's: the middle button is the view, the others stay free.
    Blender,
    /// For a laptop: two-finger scroll pans, pinch dollies.
    Trackpad,
    /// What Litor has always done. Last, because it is also what a name this
    /// build does not know reads as.
    #[default]
    #[serde(other)]
    Litor,
}

impl Preset {
    pub const ALL: [Self; 4] = [Self::Litor, Self::Studio, Self::Blender, Self::Trackpad];

    pub fn label(self) -> &'static str {
        match self {
            Self::Litor => t("Litor"),
            Self::Studio => t("Studio-like"),
            Self::Blender => t("Blender-like"),
            Self::Trackpad => t("Trackpad"),
        }
    }

    /// One line on who it is for.
    pub fn blurb(self) -> &'static str {
        match self {
            Self::Litor => t("Right button orbits, middle pans, the wheel zooms. Elsewhere than BUILD the left button orbits too."),
            Self::Studio => t("As in Studio: right button orbits, the middle button or Cmd+right button pans. The left button only selects."),
            Self::Blender => t("As in Blender: the middle button orbits, Shift+middle pans, Cmd+middle zooms. Left selects; right is left free."),
            Self::Trackpad => t("For a laptop with no middle button: two-finger scroll pans, pinch zooms, Cmd+drag orbits."),
        }
    }

    pub fn scheme(self) -> MouseScheme {
        match self {
            Self::Litor => LITOR,
            Self::Studio => STUDIO,
            Self::Blender => BLENDER,
            Self::Trackpad => TRACKPAD,
        }
    }
}

impl Move {
    pub fn label(self) -> &'static str {
        match self {
            Self::Orbit => t("Orbit"),
            Self::Pan => t("Pan"),
            Self::Zoom => t("Zoom"),
            Self::Roll => t("Roll"),
        }
    }
}

/// The camera's part of a hint strip: `(gesture, what it does)` for orbit,
/// pan and zoom, as the viewport's bottom line and the Keyboard and mouse
/// window write them. `primary_is_free` is whether the left drag is the
/// camera's here (POSE, ANALYZE, PHOTO and the tools that draw no box).
pub fn camera_hints(scheme: &MouseScheme, primary_is_free: bool) -> Vec<(String, &'static str)> {
    let mut out = Vec::new();
    let orbit = if primary_is_free && scheme.primary_orbits_when_free {
        Some(t("Drag").to_owned())
    } else {
        scheme.orbit.first().map(|d| d.hint())
    };
    if let Some(gesture) = orbit {
        if scheme.orbit_style == OrbitStyle::Free {
            out.push((format!("{} + {}", alt_key(), gesture), t("roll")));
        }
        out.push((gesture, t("orbit")));
    }
    let pan = match scheme.wheel {
        Wheel::Pan => Some(t("Two-finger scroll").to_owned()),
        Wheel::Zoom => scheme.pan.first().map(|d| d.hint()),
    };
    if let Some(gesture) = pan {
        out.push((gesture, t("pan")));
    }
    out.push((
        match scheme.wheel {
            Wheel::Zoom => t("Wheel"),
            Wheel::Pan => t("Pinch"),
        }
        .to_owned(),
        t("zoom"),
    ));
    out
}

/// The cheat sheet: one line per thing in the hand, saying what it does under
/// `scheme`, as `(the button, what it does)`. Drawn in Settings › Controls.
///
/// Built from the table the viewport reads, not written beside it, so it
/// cannot say one thing while the mouse does another.
pub fn cheat_sheet(scheme: &MouseScheme) -> Vec<(&'static str, String)> {
    let dot = " · ";
    let mut rows = Vec::new();
    for button in [Button::Primary, Button::Secondary, Button::Middle] {
        let mut does: Vec<String> = Vec::new();
        if button == Button::Primary {
            does.push(t("Select").to_owned());
            does.push(t("Drag draws a box in BUILD").to_owned());
        }
        // Plain first, then with a key: "Orbit · Shift: Pan".
        let mut bound: Vec<(Move, Drag)> = [(Move::Orbit, scheme.orbit), (Move::Pan, scheme.pan), (Move::Zoom, scheme.zoom)]
            .into_iter()
            .flat_map(|(mv, list)| list.iter().map(move |d| (mv, *d)))
            .filter(|(_, d)| d.button == button)
            .collect();
        bound.sort_by_key(|(_, d)| (d.with != Held::NONE) as u8);
        for (mv, drag) in bound {
            let keys = drag.label_keys();
            does.push(if keys.is_empty() { mv.label().to_owned() } else { format!("{keys}: {}", mv.label()) });
        }
        if button == Button::Primary && scheme.primary_orbits_when_free {
            does.push(format!("{} {}", Move::Orbit.label(), t("elsewhere than BUILD's box select")));
        }
        if does.is_empty() {
            does.push(t("Not used").to_owned());
        }
        rows.push((button.label(), does.join(dot)));
    }
    let wheel = match scheme.wheel {
        Wheel::Zoom => Move::Zoom.label().to_owned(),
        Wheel::Pan => Move::Pan.label().to_owned(),
    };
    rows.push((t("Wheel or two-finger scroll"), wheel));
    rows.push((t("Pinch"), Move::Zoom.label().to_owned()));
    // How the orbit turns, which no button's line can say.
    rows.push((
        t("What orbiting does"),
        match scheme.orbit_style {
            OrbitStyle::Turntable => t("Turntable · about the vertical, stopping short of the poles").to_owned(),
            OrbitStyle::Free => {
                tf("Free tumble · any direction, no pole · {key} + orbit drag rolls", &[("key", &alt_key())])
            }
        },
    ));
    rows
}


#[cfg(test)]
mod tests {
    use super::*;
    use Button::*;

    fn litor() -> MouseScheme {
        Preset::Litor.scheme()
    }

    #[test]
    fn the_default_is_what_the_viewport_always_did() {
        let s = litor();
        // The old handler: Middle, or Shift + Right, pans; Right orbits; the
        // left drag orbits wherever the box and the gizmo are not using it.
        assert_eq!(s.drag(Middle, Held::NONE, false), Some(Move::Pan));
        assert_eq!(s.drag(Secondary, Held::SHIFT, false), Some(Move::Pan));
        assert_eq!(s.drag(Secondary, Held::NONE, false), Some(Move::Orbit));
        assert_eq!(s.drag(Secondary, Held::ALT, false), Some(Move::Orbit), "an unrelated key does not change it");
        assert_eq!(s.drag(Primary, Held::NONE, true), Some(Move::Orbit));
        assert_eq!(s.drag(Primary, Held::NONE, false), None, "the box has the left drag");
        assert_eq!(s.scroll(0.0, 12.0, 1.0), Scroll::Zoom(12.0));
        assert_eq!(Preset::default(), Preset::Litor, "an older file keeps its mouse");
    }

    #[test]
    fn studio_keeps_the_left_button_for_selecting() {
        let s = Preset::Studio.scheme();
        assert_eq!(s.drag(Secondary, Held::NONE, true), Some(Move::Orbit));
        assert_eq!(s.drag(Secondary, Held::COMMAND, true), Some(Move::Pan));
        assert_eq!(s.drag(Middle, Held::NONE, true), Some(Move::Pan));
        assert_eq!(s.drag(Primary, Held::NONE, true), None, "even where nothing else wants it");
        assert_eq!(s.scroll(0.0, -5.0, 1.0), Scroll::Zoom(-5.0));
    }

    #[test]
    fn blender_puts_the_whole_view_on_the_middle_button() {
        let s = Preset::Blender.scheme();
        assert_eq!(s.drag(Middle, Held::NONE, true), Some(Move::Orbit));
        assert_eq!(s.drag(Middle, Held::SHIFT, true), Some(Move::Pan));
        assert_eq!(s.drag(Middle, Held::COMMAND, true), Some(Move::Zoom));
        assert_eq!(s.drag(Secondary, Held::NONE, true), None, "right is left free");
        assert_eq!(s.drag(Primary, Held::NONE, true), None);
        // Shift and Ctrl together: pan is read first, as Blender's order has it.
        assert_eq!(s.drag(Middle, Held { shift: true, command: true, alt: false }, true), Some(Move::Pan));
    }

    #[test]
    fn trackpad_scroll_pans_and_a_pinch_zooms() {
        let s = Preset::Trackpad.scheme();
        assert_eq!(s.scroll(3.0, -4.0, 1.0), Scroll::Pan(3.0, -4.0));
        assert_eq!(s.scroll(0.0, 0.0, 1.0), Scroll::Nothing);
        // Fingers spreading zooms in: the same sign a wheel up has.
        let Scroll::Zoom(spread) = s.scroll(0.0, 0.0, 1.2) else { panic!("a pinch zooms") };
        let Scroll::Zoom(squeeze) = s.scroll(0.0, 0.0, 0.8) else { panic!("a pinch zooms") };
        assert!(spread > 0.0 && squeeze < 0.0);
        // And a two-finger click-drag still orbits, and Ctrl/Cmd + drag too.
        assert_eq!(s.drag(Secondary, Held::NONE, false), Some(Move::Orbit));
        assert_eq!(s.drag(Primary, Held::COMMAND, false), Some(Move::Orbit));
        assert_eq!(s.drag(Primary, Held::NONE, false), None);
        assert_eq!(s.drag(Primary, Held::NONE, true), Some(Move::Orbit));
    }

    #[test]
    fn a_pinch_dollies_in_every_scheme_by_the_amount_the_camera_scales() {
        for preset in Preset::ALL {
            let Scroll::Zoom(points) = preset.scheme().scroll(0.0, 0.0, 1.5) else {
                panic!("{preset:?}: a pinch zooms")
            };
            // `OrbitCamera::zoom` scales the distance by exp(-points * 0.0015).
            let scale = (-points * 0.0015).exp();
            assert!((scale - 1.0 / 1.5).abs() < 1e-4, "{preset:?}: {scale}");
        }
    }

    #[test]
    fn a_zoom_drag_up_dollies_in() {
        assert!(MouseScheme::zoom_drag(-10.0) > 0.0, "the pointer going up zooms in, as the wheel going up does");
        assert!(MouseScheme::zoom_drag(10.0) < 0.0);
    }

    #[test]
    fn no_camera_drag_is_claimed_twice_in_a_scheme() {
        // Two moves on one button and key set would mean the table's order
        // decided it silently. Every pair of listed drags must differ.
        for preset in Preset::ALL {
            let s = preset.scheme();
            let mut all: Vec<(Move, Drag)> = Vec::new();
            for (mv, list) in [(Move::Pan, s.pan), (Move::Zoom, s.zoom), (Move::Orbit, s.orbit)] {
                all.extend(list.iter().map(|d| (mv, *d)));
            }
            for (i, (m1, a)) in all.iter().enumerate() {
                for (m2, b) in &all[i + 1..] {
                    assert!(a != b || m1 == m2, "{preset:?}: {a:?} is both {m1:?} and {m2:?}");
                }
            }
        }
    }

    #[test]
    fn every_scheme_can_orbit_pan_and_zoom() {
        // A scheme that cannot reach one of the three is unusable, whatever
        // the table says. Zoom may be the wheel or a pinch.
        for preset in Preset::ALL {
            let s = preset.scheme();
            let moves: Vec<Option<Move>> = [Primary, Secondary, Middle]
                .into_iter()
                .flat_map(|b| {
                    [Held::NONE, Held::SHIFT, Held::COMMAND, Held::ALT].map(|h| s.drag(b, h, true)).to_vec()
                })
                .collect();
            assert!(moves.contains(&Some(Move::Orbit)), "{preset:?} cannot orbit");
            assert!(moves.contains(&Some(Move::Pan)) || s.wheel == Wheel::Pan, "{preset:?} cannot pan");
            assert!(!matches!(s.scroll(0.0, 1.0, 1.0), Scroll::Nothing), "{preset:?} has no scroll");
            assert!(matches!(s.scroll(0.0, 0.0, 2.0), Scroll::Zoom(_)), "{preset:?} cannot zoom");
        }
    }

    #[test]
    fn the_cheat_sheet_has_a_line_for_every_button_and_says_what_the_table_does() {
        for preset in Preset::ALL {
            let sheet = cheat_sheet(&preset.scheme());
            let inputs: Vec<&str> = sheet.iter().map(|(n, _)| *n).collect();
            for want in [Button::Primary.label(), Button::Secondary.label(), Button::Middle.label(), t("Pinch")] {
                assert!(inputs.contains(&want), "{preset:?}: no {want} line in {inputs:?}");
            }
            assert!(sheet.iter().all(|(_, does)| !does.is_empty()), "{preset:?}: {sheet:?}");
            assert!(!preset.blurb().is_empty());
        }
        let line = |preset: Preset, input: &str| {
            cheat_sheet(&preset.scheme()).into_iter().find(|(n, _)| *n == input).map(|(_, d)| d).unwrap()
        };
        let (orbit, pan, zoom, shift) = (t("Orbit"), t("Pan"), t("Zoom"), "Shift");
        assert_eq!(line(Preset::Litor, Button::Middle.label()), pan);
        assert_eq!(line(Preset::Litor, Button::Secondary.label()), format!("{orbit} · {shift}: {pan}"));
        assert_eq!(
            line(Preset::Blender, Button::Middle.label()),
            format!("{orbit} · {shift}: {pan} · {}: {zoom}", command_key())
        );
        assert_eq!(line(Preset::Blender, Button::Secondary.label()), t("Not used"), "right is left free");
        assert!(line(Preset::Studio, Button::Primary.label()).starts_with(t("Select")));
        assert!(!line(Preset::Studio, Button::Primary.label()).contains(orbit), "the left button never orbits in Studio's");
        assert!(line(Preset::Litor, Button::Primary.label()).contains(orbit));
        assert_eq!(line(Preset::Trackpad, t("Wheel or two-finger scroll")), pan);
        assert_eq!(line(Preset::Litor, t("Wheel or two-finger scroll")), zoom);
    }


    #[test]
    fn the_preset_is_stored_by_name_and_an_unknown_one_falls_back_to_litors() {
        assert_eq!(serde_json::to_string(&Preset::Blender).unwrap(), r#""Blender""#);
        assert_eq!(serde_json::from_str::<Preset>(r#""Trackpad""#).unwrap(), Preset::Trackpad);
        // A file from a newer build must not cost the whole file.
        assert_eq!(serde_json::from_str::<Preset>(r#""Maya""#).unwrap(), Preset::Litor);
    }

    #[test]
    fn alt_on_the_orbit_drag_rolls_a_free_tumble_and_means_nothing_to_a_turntable() {
        for preset in Preset::ALL {
            let turntable = preset.scheme();
            let free = preset.scheme().with_orbit(OrbitStyle::Free);
            for (button, keys) in [
                (Primary, Held::NONE),
                (Primary, Held::COMMAND),
                (Secondary, Held::NONE),
                (Middle, Held::NONE),
            ] {
                let plain = turntable.drag(button, keys, true);
                let alt = Held { alt: true, ..keys };
                // The turntable reads Alt as no key at all, as it always did.
                assert_eq!(turntable.drag(button, alt, true), plain, "{preset:?} {button:?}");
                // The free tumble rolls exactly where the drag would have orbited.
                assert_eq!(free.drag(button, keys, true), plain, "{preset:?} {button:?}");
                let rolled = free.drag(button, alt, true);
                assert_eq!(rolled, if plain == Some(Move::Orbit) { Some(Move::Roll) } else { plain }, "{preset:?} {button:?}");
            }
        }
        // Pan and zoom keep their own keys with Alt held.
        let free = Preset::Blender.scheme().with_orbit(OrbitStyle::Free);
        assert_eq!(free.drag(Middle, Held { shift: true, command: false, alt: true }, true), Some(Move::Pan));
        assert_eq!(free.drag(Middle, Held { shift: false, command: true, alt: true }, true), Some(Move::Zoom));
    }

    #[test]
    fn the_orbit_style_is_stored_by_name_and_defaults_to_free() {
        assert_eq!(OrbitStyle::default(), OrbitStyle::Free);
        assert_eq!(serde_json::to_string(&OrbitStyle::Turntable).unwrap(), r#""Turntable""#);
        assert_eq!(serde_json::from_str::<OrbitStyle>(r#""Turntable""#).unwrap(), OrbitStyle::Turntable);
        assert_eq!(serde_json::from_str::<OrbitStyle>(r#""Trackball""#).unwrap(), OrbitStyle::Free);
        for style in OrbitStyle::ALL {
            assert!(!style.label().is_empty() && !style.blurb().is_empty());
        }
        assert!(OrbitStyle::Free.blurb().contains(alt_key()), "it says which key rolls");
    }

    #[test]
    fn the_hints_and_the_cheat_sheet_say_how_to_roll_only_where_there_is_a_roll() {
        for preset in Preset::ALL {
            let turntable = preset.scheme();
            let free = preset.scheme().with_orbit(OrbitStyle::Free);
            let hints = |s: &MouseScheme| camera_hints(s, true);
            assert!(!hints(&turntable).iter().any(|(_, what)| *what == t("roll")), "{preset:?}");
            let free_hints = hints(&free);
            let roll = free_hints.iter().find(|(_, what)| *what == t("roll")).unwrap_or_else(|| panic!("{preset:?}: no roll hint"));
            assert!(roll.0.starts_with(alt_key()), "{}", roll.0);
            // The line after it in the table says what the orbit does.
            let row = |s: &MouseScheme| cheat_sheet(s).into_iter().find(|(n, _)| *n == t("What orbiting does")).map(|(_, d)| d);
            assert!(row(&turntable).unwrap().starts_with(t("Turntable")));
            let free_row = row(&free).unwrap();
            assert!(free_row.starts_with(t("Free tumble")) && free_row.contains(alt_key()), "{free_row}");
        }
    }

    #[test]
    fn modifiers_cover_what_a_binding_asks_for_and_no_more() {
        let both = Held { shift: true, command: true, alt: false };
        assert!(both.covers(Held::SHIFT) && both.covers(Held::COMMAND) && both.covers(Held::NONE));
        assert!(!Held::SHIFT.covers(Held::COMMAND));
        assert!(!Held::NONE.covers(Held::ALT));
    }
}
