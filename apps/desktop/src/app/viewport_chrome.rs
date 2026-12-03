//! What floats over the 3D viewport, and nothing else.
//!
//! The calm rules (Figma, the shell's component board) allow three things on
//! top of the model and no more:
//!
//! * **The tool strip**, top-left, 12 in: Select, Move, Rotate, Colour and
//!   Delete, a divider, then Snap, Connect and Collision as toggles. BUILD
//!   only.
//! * **The option bar**, top-centre, 12 down — only while the active tool has
//!   something to set, and never repeating the tool's name.
//! * **The view controls**, top-right: reset the view, frame the model.
//!
//! Zoom buttons and the projection are not here; the wheel, `F`, the View
//! menu and the command palette reach them.
//!
//! Spacing is concentric: the bar is radius 12, a segment track 8 with 2 of
//! padding, an item 6. A bar that begins or ends with words keeps 12 on that
//! side; one that begins or ends with a control keeps 4.
//!
//! Chrome is grey. The accent is for the selection and the current item, and
//! the only one here is the outline of the active colour's swatch.

use egui::{Color32, Rect, RichText, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use glam::{Vec3, Vec4};
use litor_build::pivot::{PivotConnector, PivotKind, TurnRule};
use litor_build::select::SelectBy;
use litor_build::turn::Space;
use litor_model::{PartInstanceId, Placement};
use ultima_egui::icons as lucide;

use super::{LitorApp, Tab, Tool};
use crate::camera::OrbitCamera;
use crate::settings::{Build as BuildSettings, Collision, DisplayStyle};
use crate::i18n::{t, tf};
use crate::ui::build::in_context;
use crate::theme;

// ---------------------------------------------------------------------------
// what the option bar holds
// ---------------------------------------------------------------------------

/// Which arrows of the gizmo Move offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum MoveAxis {
    /// All three.
    #[default]
    Free,
    X,
    Y,
    Z,
}

impl MoveAxis {
    pub const ALL: [Self; 4] = [Self::Free, Self::X, Self::Y, Self::Z];

    pub fn label(self) -> &'static str {
        match self {
            Self::Free => t("Free"),
            Self::X => "X",
            Self::Y => "Y",
            Self::Z => "Z",
        }
    }
}

/// What Rotate turns about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Pivot {
    /// A connector of the part in hand, picked in the viewport: a stud
    /// upright, a hinge about its pin. With none picked, the part centre.
    /// Needs a part selected, since the connectors are that part's.
    Connector,
    /// The centre of the part picked last.
    PartCentre,
    /// The centre of everything selected — what the gizmo always used.
    #[default]
    Selection,
}

impl Pivot {
    pub const ALL: [Self; 3] = [Self::Connector, Self::PartCentre, Self::Selection];

    pub fn label(self) -> &'static str {
        match self {
            Self::Connector => t("Connector"),
            Self::PartCentre => t("Part centre"),
            Self::Selection => t("Selection"),
        }
    }

    /// Why it cannot be chosen, when it cannot. `part` is whether a part is
    /// selected.
    fn blocked(self, part: bool) -> Option<&'static str> {
        match self {
            Self::Connector if !part => Some(t("Select a part first · it turns about one of its connectors")),
            _ => None,
        }
    }
}

/// How far one step of Rotate turns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum TurnStep {
    #[default]
    Quarter,
    Eighth,
    Sixteenth,
    /// The ring follows the cursor a degree at a time; R turns by 15°.
    Free,
    /// A step of the builder's own, in tenths of a degree: 1 to 1800. The
    /// ring snaps to it and R turns by it. Settings keep the last one typed.
    Custom(u16),
}

impl TurnStep {
    /// The steps one click away; Custom sits after them.
    pub const PRESETS: [Self; 4] = [Self::Quarter, Self::Eighth, Self::Sixteenth, Self::Free];

    /// A custom step of `degrees`, held to 0.1° to 180°.
    pub fn custom(degrees: f32) -> Self {
        let tenths = if degrees.is_finite() { (degrees * 10.0).round() } else { 150.0 };
        Self::Custom(tenths.clamp(1.0, 1800.0) as u16)
    }

    pub fn label(self) -> String {
        match self {
            Self::Quarter => "90°".into(),
            Self::Eighth => "45°".into(),
            Self::Sixteenth => "22.5°".into(),
            Self::Free => t("Free").into(),
            Self::Custom(tenths) => degrees((tenths as f32 / 10.0).to_radians()),
        }
    }

    /// The step a drag on the ring snaps to.
    pub fn drag_radians(self) -> f32 {
        use std::f32::consts::FRAC_PI_2;
        match self {
            Self::Quarter => FRAC_PI_2,
            Self::Eighth => FRAC_PI_2 / 2.0,
            Self::Sixteenth => FRAC_PI_2 / 4.0,
            Self::Free => 1f32.to_radians(),
            Self::Custom(tenths) => (tenths.max(1) as f32 / 10.0).to_radians(),
        }
    }

    /// The turn one press of R makes.
    pub fn key_radians(self) -> f32 {
        match self {
            Self::Free => 15f32.to_radians(),
            other => other.drag_radians(),
        }
    }

    fn key_label(self) -> String {
        match self {
            Self::Free => "15°".into(),
            other => other.label(),
        }
    }
}

/// The axis Rotate's ring turns about, when no connector is picked — chosen
/// in the inspector's Turn about row, with its World or Local.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum TurnAxis {
    X,
    /// Up: what the ring always turned about.
    #[default]
    Y,
    Z,
    /// Screen-relative: the line of sight, whichever way the view faces, so
    /// a part turns on the screen as a picture does, clockwise or not.
    View,
}

impl TurnAxis {
    pub const ALL: [Self; 4] = [Self::X, Self::Y, Self::Z, Self::View];

    pub fn index(self) -> usize {
        match self {
            Self::X => 0,
            Self::Y => 1,
            Self::Z => 2,
            Self::View => 3,
        }
    }
}

/// "World" or "Local", as the option bar says it.
fn space_label(space: Space) -> &'static str {
    crate::ui::inspector::space_label(space)
}

/// What a click in the viewport picks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Pick {
    #[default]
    Part,
    /// The innermost group the part is in, or the part when it is in none.
    Group,
    /// The whole assembly the part is in.
    Submodel,
}

impl Pick {
    pub const ALL: [Self; 3] = [Self::Part, Self::Group, Self::Submodel];

    pub fn label(self) -> &'static str {
        match self {
            Self::Part => t("Part"),
            Self::Group => t("Group"),
            Self::Submodel => t("Submodel"),
        }
    }

    /// What a click on `hit` selects under this pick.
    pub fn widen(self, model: &litor_model::Model, hit: PartInstanceId) -> Vec<PartInstanceId> {
        match self {
            Self::Part => vec![hit],
            Self::Group => model.innermost_group_parts(hit),
            Self::Submodel => {
                let Some(sub) = model.get(hit).map(|i| i.submodel) else { return vec![hit] };
                model.iter().filter(|i| model.submodel_contains(sub, i.submodel)).map(|i| i.id).collect()
            }
        }
    }
}

/// Everything the option bar sets, for every tool.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct ToolOptions {
    pub axis: MoveAxis,
    pub pivot: Pivot,
    pub step: TurnStep,
    pub pick: Pick,
    /// What Rotate's ring and the inspector's turn buttons turn about, when
    /// no connector is picked. Set in the inspector's Turn about row: the
    /// option bar is already as wide as the viewport lets it be.
    pub turn_axis: TurnAxis,
    /// Whether Move's arrows, Rotate's ring and the inspector's turns follow
    /// the world's axes or the part in hand's own. One setting, so the two
    /// places that show it never disagree.
    pub space: Space,
}

/// A number to two places at most, with no trailing zeros: 1.5, 0.25, 3.
fn short_number(v: f32) -> String {
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}

pub(super) fn grid_label(studs: f32) -> String {
    let one = (studs - 1.0).abs() < 1e-3 || studs < 1.0;
    let n = short_number(studs);
    if one { tf("{n} stud", &[("n", &n)]) } else { tf("{n} studs", &[("n", &n)]) }
}

/// The vertical step as the menu names it: a plate, a brick, or LDU.
pub(super) fn vertical_label(ldu: i32) -> String {
    match ldu {
        8 => t("1 plate").into(),
        24 => t("1 brick").into(),
        _ => tf("{n} LDU", &[("n", &ldu)]),
    }
}

use crate::settings::{MAX_CUSTOM_ACROSS, MAX_CUSTOM_UP, parse_length};

/// "Step" in the Move and Rotate bars is how far one move or turn goes, not
/// a build step: its own key, so the two can be translated apart, and
/// "Step" in English.
pub(super) fn increment_word() -> &'static str {
    in_context(t("Step (increment)"), "Step (increment)", "Step")
}

/// A connector kind's name. "Pin" alone is Pose's pin (hold in place); the
/// connector has its own key.
fn kind_word(kind: PivotKind) -> &'static str {
    match kind {
        PivotKind::Pin => in_context(t("Pin (connector)"), "Pin (connector)", "Pin"),
        other => t(other.label()),
    }
}

/// A connector as the chips name it: "Stud 3".
fn connector_name(c: &PivotConnector) -> String {
    format!("{} {}", kind_word(c.kind), c.number)
}

/// The same inside a sentence: "about stud 3".
fn connector_name_lower(c: &PivotConnector) -> String {
    let word = kind_word(c.kind);
    let word = if crate::i18n::current() == crate::i18n::Lang::En { word.to_lowercase() } else { word.to_owned() };
    format!("{word} {}", c.number)
}

// ---------------------------------------------------------------------------
// the gizmo's handles, and turning
// ---------------------------------------------------------------------------

/// Which handles of the gizmo are drawn and can be grabbed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Handles {
    pub axes: [bool; 3],
    pub ring: bool,
}

impl Handles {
    pub const NONE: Self = Self { axes: [false; 3], ring: false };
}

/// Move shows the arrows the option bar allows; Rotate shows the ring;
/// nothing else shows a gizmo at all.
pub(super) fn handles_for(tool: Tool, axis: MoveAxis) -> Handles {
    match tool {
        Tool::Move => Handles {
            axes: match axis {
                MoveAxis::Free => [true; 3],
                MoveAxis::X => [true, false, false],
                MoveAxis::Y => [false, true, false],
                MoveAxis::Z => [false, false, true],
            },
            ring: false,
        },
        Tool::Rotate => Handles { axes: [false; 3], ring: true },
        _ => Handles::NONE,
    }
}

/// A placement turned about world +Y through `pivot`, in the sense of
/// [`litor_model::Orientation::yaw_cw`] for a positive angle.
///
/// Whole quarter turns come back as grid placements — `from_transform` puts
/// a lattice rotation at whole LDU back on the grid — so the 90° step stays
/// exact the way the gizmo always was. A finer step leaves the grid and the
/// part carries a free transform, as an imported part at 15° does.
pub(super) fn turned(was: Placement, pivot: Vec3, angle: f32) -> Placement {
    litor_build::pivot::turned_about(was, pivot, Vec3::Y, angle)
}

/// Two unit vectors square to `axis` and to each other, `v = axis × u`, so an
/// angle measured from `u` towards `v` grows with a right-handed turn about
/// `axis`. About +Y, `u` is +Z and `v` is +X — the ring's old reading.
pub(super) fn ring_basis(axis: Vec3) -> (Vec3, Vec3) {
    let axis = axis.normalize_or(Vec3::Y);
    let reference = if axis.y.abs() < 0.9 { Vec3::Y } else { Vec3::Z };
    let u = (reference - axis * axis.dot(reference)).normalize_or(Vec3::Z);
    (u, axis.cross(u))
}

// ---------------------------------------------------------------------------
// turning about a connector
// ---------------------------------------------------------------------------

/// A turn about a connector or a joint, as a drag freezes it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct ConnectorTurn {
    pub at: Vec3,
    pub axis: Vec3,
    pub kind: PivotKind,
    /// The option bar's step. A joint that holds any angle — a pin, an axle
    /// in a round hole, a turntable — turns by it; one that holds to steps
    /// of its own turns by those.
    pub step: TurnStep,
}

impl ConnectorTurn {
    /// Whether the parts hold any angle here, so the option bar's step is
    /// the one that counts.
    fn free(self) -> bool {
        self.kind.rule() == TurnRule::Free
    }

    /// The finest step a drag about this connector is counted in, radians.
    pub fn unit(self) -> f32 {
        if self.free() { self.step.drag_radians() } else { self.kind.drag_radians(false) }
    }

    /// One press of R about it, radians.
    pub fn key(self) -> f32 {
        if self.free() { self.step.key_radians() } else { self.kind.key_radians() }
    }

    /// A drag `delta` radians round the ring, snapped to the step — with
    /// Shift, for a free joint on the Free step, to 15° — in
    /// [`Self::unit`]s.
    pub fn units(self, delta: f32, shift: bool) -> i32 {
        let snap = match (self.free(), shift && self.step == TurnStep::Free) {
            (true, true) => litor_build::pivot::FREE_SNAP_DEGREES.to_radians(),
            (true, false) => self.unit(),
            (false, _) => self.kind.drag_radians(shift),
        };
        let per = (snap / self.unit()).round().max(1.0) as i32;
        (delta / snap).round() as i32 * per
    }

    /// The step, for the dial and a chip: "45°", "22.5°".
    pub fn step_label(self) -> String {
        degrees(self.unit())
    }
}

/// The angle typed beside Rotate's ring: what is in the box, and whether
/// the box is to take the keyboard on the next frame (the palette's "Turn by
/// an angle…").
#[derive(Debug, Default)]
pub(super) struct TurnEntry {
    pub text: String,
    pub focus: bool,
}

/// What a builder types as an angle: "45", "-22.5", "90°", "22,5".
/// `None` for anything that is not a finite number of degrees.
pub(super) fn parse_degrees(text: &str) -> Option<f32> {
    let t = text.trim().trim_end_matches('\u{b0}').trim().replace(',', ".");
    let t = t.strip_prefix('+').unwrap_or(&t);
    t.parse::<f32>().ok().filter(|d| d.is_finite())
}

/// Rotate's connector pivot, as the viewport has it.
#[derive(Debug, Default)]
pub(super) struct ConnectorPivot {
    /// The part `list` belongs to, and the revision it was read at.
    list_for: Option<(PartInstanceId, u64)>,
    /// That part's connectors, in the world.
    list: Vec<PivotConnector>,
    /// Which of `list` is under the cursor.
    hover: Option<usize>,
    /// The connector turned about.
    picked: Option<Picked>,
    /// The cursor, over the part in hand with no connector under it.
    bare: Option<egui::Pos2>,
    /// Shift, this frame: a free connector snaps to 15° while it is held.
    pub shift: bool,
    /// What the last turn ran into, said beside the pivot until the next.
    blocked: Option<String>,
}

/// The connector picked as the pivot, as it was when last read.
///
/// Kept as read rather than looked up every frame: a turn about a line
/// leaves that line where it was, but a hinge's line is *measured* from the
/// two parts' boxes, and measuring it again after every click would let it
/// creep. It is read again, by kind and number, only when the model changed
/// some other way — a move, an undo.
#[derive(Debug, Clone, Copy)]
struct Picked {
    part: PartInstanceId,
    connector: PivotConnector,
    /// The workspace revision `connector` is right for.
    revision: u64,
}

/// A turn in degrees, as a chip says it: "90°", "22.5°".
pub(super) fn degrees(radians: f32) -> String {
    let d = radians.to_degrees();
    let d = (d * 10.0).round() / 10.0;
    if d.fract() == 0.0 { format!("{d:.0}°") } else { format!("{d}°") }
}

/// What the axis is called: a world axis when it is one.
pub(super) fn axis_word(axis: Vec3) -> &'static str {
    let a = axis.abs();
    if a.y > 0.999 {
        "Y"
    } else if a.x > 0.999 {
        "X"
    } else if a.z > 0.999 {
        "Z"
    } else {
        t("its axis")
    }
}

/// How far one step of a connector goes, for the chip.
fn step_words(kind: PivotKind) -> String {
    match kind.rule() {
        TurnRule::Step(d) => degrees(d.to_radians()),
        TurnRule::Free => t("Free · Shift for 15°").into(),
    }
}

// ---------------------------------------------------------------------------
// drawing
// ---------------------------------------------------------------------------

/// The frame of the tool strip and the view controls: panel grey, a
/// hairline, radius 10 with 4 of padding around 6-radius buttons.
fn strip_frame() -> egui::Frame {
    egui::Frame::NONE
        .fill(theme::panel())
        .stroke(Stroke::new(1.0, theme::hairline_colour()))
        .corner_radius(theme::radius::STRIP)
        .inner_margin(egui::Margin::same(theme::space::XS as i8))
}

/// A square icon button: 32, radius 6. `on` is the grey selected fill.
///
/// `name` is what a screen reader and a test find it by; `tip` is what the
/// pointer shows, with the key.
fn tool_button(ui: &mut Ui, glyph: char, name: &str, tip: &str, on: bool, enabled: bool) -> egui::Response {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(egui::Vec2::splat(theme::metric::TOOL), sense);
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, enabled, on, name));
    let hot = enabled && response.hovered();
    let fill = match (on, hot) {
        (true, true) => Some(theme::pressed()),
        (true, false) => Some(theme::selected()),
        (false, true) => Some(theme::hover()),
        (false, false) => None,
    };
    if let Some(fill) = fill {
        ui.painter().rect_filled(rect, theme::radius::ITEM, fill);
    }
    let ink = match (enabled, on || hot) {
        (false, _) => theme::ink_muted().gamma_multiply(0.5),
        (true, true) => theme::ink(),
        (true, false) => theme::ink_muted(),
    };
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        glyph,
        ultima_egui::icon_font(theme::metric::ICON),
        ink,
    );
    if response.has_focus() {
        ultima_egui::paint_focus_ring(ui, rect, theme::radius::ITEM);
    }
    // A disabled tool still says what it is and why it is not available.
    ultima_egui::tooltip(&response, tip);
    if enabled { response.on_hover_cursor(egui::CursorIcon::PointingHand) } else { response }
}

/// The 1 px line between the tools and the toggles.
fn strip_divider(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(theme::metric::TOOL, 1.0), Sense::hover());
    ui.painter().rect_filled(rect.shrink2(vec2(theme::space::XS, 0.0)), 0, theme::hairline_colour());
}

/// The tools, in strip order: the tool, its icon, its name and its key.
/// Measure's key is its command's, which Preferences can change; the strip
/// reads it from there.
pub(super) const TOOLS: [(Tool, char, &str, &str); 6] = [
    (Tool::Select, lucide::MOUSE_POINTER_2, "Select", "V"),
    (Tool::Move, lucide::MOVE_3D, "Move", "G"),
    (Tool::Rotate, lucide::ROTATE_3D, "Rotate", "R"),
    (Tool::Paint, lucide::PAINT_BUCKET, "Colour", "C"),
    (Tool::Delete, lucide::TRASH_2, "Delete", "Del"),
    (Tool::Measure, lucide::RULER, "Measure", "M"),
];

/// The other glyphs this file draws, for the font test.
#[cfg(test)]
const GLYPHS: [char; 9] = [
    lucide::LAYERS,
    lucide::CAMERA,
    lucide::MAGNET,
    lucide::LINK,
    lucide::SHIELD_ALERT,
    lucide::BOX,
    lucide::SCAN,
    lucide::CHEVRON_DOWN,
    lucide::CHECK,
];

fn collision_name(c: Collision) -> &'static str {
    match c {
        Collision::Prevent => t("Prevent"),
        Collision::Warn => t("Warn"),
        Collision::Allow => t("Allow"),
    }
}

fn collision_says(c: Collision) -> &'static str {
    match c {
        Collision::Prevent => t("A part that would overlap is not placed"),
        Collision::Warn => t("Place it, mark the overlap and count it"),
        Collision::Allow => t("Place it; overlaps are not checked"),
    }
}

/// The tool strip. Returns the tool clicked, if one was; the toggles write
/// straight into the build settings.
///
/// `active` is the tool the strip shows lit — Select while a part is being
/// placed.
pub(super) fn tool_strip(ui: &mut Ui, active: Tool, build: &mut BuildSettings) -> Option<Tool> {
    let mut picked = None;
    strip_frame().show(ui, |ui| {
        ui.spacing_mut().item_spacing = vec2(theme::space::XXS, theme::space::XXS);
        ui.vertical(|ui| {
            for (tool, glyph, name, key) in TOOLS {
                let name = t(name);
                let tip = if tool == Tool::Measure {
                    super::command::Command::Measure.with_key(name)
                } else {
                    format!("{name} · {key}")
                };
                if tool_button(ui, glyph, name, &tip, active == tool, true).clicked() {
                    picked = Some(tool);
                }
            }
            strip_divider(ui);

            let snap_tip = if build.snap {
                t("Snap · on · parts seat on connectors")
            } else {
                t("Snap · off · parts drop on the grid")
            };
            if tool_button(ui, lucide::MAGNET, t("Snap"), snap_tip, build.snap, true).clicked() {
                build.snap = !build.snap;
            }
            let connect_tip = if build.rotate_to_connector {
                t("Connect · on · a part turns itself to meet a connector")
            } else {
                t("Connect · off · a part keeps the turn you gave it")
            };
            if tool_button(ui, lucide::LINK, t("Connect"), connect_tip, build.rotate_to_connector, true)
                .clicked()
            {
                build.rotate_to_connector = !build.rotate_to_connector;
            }
            let collision_tip = tf("Collision · {mode}", &[("mode", &collision_name(build.collision))]);
            let checks = build.collision != Collision::Allow;
            let button = tool_button(ui, lucide::SHIELD_ALERT, t("Collision"), &collision_tip, checks, true);
            egui::Popup::menu(&button)
                .align(egui::RectAlign::RIGHT_START)
                .gap(theme::space::MD)
                .frame(ultima_egui::popup_frame(ui.ctx()))
                .width(260.0)
                .show(|ui| {
                    ui.spacing_mut().item_spacing.y = theme::space::XXS;
                    for option in Collision::ALL {
                        if collision_row(ui, option, build.collision == option).clicked() {
                            build.collision = option;
                            ui.close();
                        }
                    }
                });
        });
    });
    picked
}

/// PHOTO's tools, in strip order: the icon, the name, and why it is greyed
/// out when PHOTO cannot do it yet. Camera is the one there is: a drag in
/// PHOTO moves the camera.
pub(super) const PHOTO_TOOLS: [(char, &str, Option<&str>); 4] = [
    (
        lucide::MOUSE_POINTER_2,
        "Select",
        Some("Photo does not pick parts · with depth of field on, a click sets the focus"),
    ),
    (lucide::CAMERA, "Camera", None),
    (lucide::SUN, "Light", Some("Lights do not move in the viewport yet · set them in Stage, Lights")),
    (lucide::MOVE_3D, "Arrange", Some("Copies do not drag in the viewport yet · lay them out from Stage, +")),
];

/// PHOTO's tool strip, BUILD's in shape: the tools, a divider, and the
/// camera lock. Returns whether the lock was turned.
pub(super) fn photo_strip(ui: &mut Ui, locked: &mut bool, scheme: &crate::mouse::MouseScheme) -> bool {
    let mut changed = false;
    strip_frame().show(ui, |ui| {
        ui.spacing_mut().item_spacing = vec2(theme::space::XXS, theme::space::XXS);
        ui.vertical(|ui| {
            for (glyph, name, blocked) in PHOTO_TOOLS {
                let name = t(name);
                let tip = match blocked {
                    Some(why) => format!("{name} · {}", t(why)),
                    None if *locked => tf("{name} · the camera is locked", &[("name", &name)]),
                    None => {
                        let how = crate::mouse::camera_hints(scheme, true)
                            .iter()
                            .map(|(gesture, action)| format!("{gesture} {action}"))
                            .collect::<Vec<_>>()
                            .join(", ");
                        format!("{name} · {how}")
                    }
                };
                let _ = tool_button(ui, glyph, name, &tip, blocked.is_none(), blocked.is_none());
            }
            strip_divider(ui);
            let (glyph, tip) = if *locked {
                (lucide::LOCK, t("Camera lock · on · the camera stays where it is"))
            } else {
                (lucide::LOCK_OPEN, t("Camera lock · off · the camera moves"))
            };
            if tool_button(ui, glyph, t("Camera lock"), tip, *locked, true).clicked() {
                *locked = !*locked;
                changed = true;
            }
        });
    });
    changed
}

/// One choice in the Collision menu: its name, what it means under it, and a
/// check on the current one.
fn collision_row(ui: &mut Ui, option: Collision, on: bool) -> egui::Response {
    option_row(ui, collision_name(option), collision_says(option), on)
}

/// One choice in a popup: its name, a line saying what it does, and a tick
/// when it is the one in force.
fn option_row(ui: &mut Ui, name: &'static str, says: &'static str, on: bool) -> egui::Response {
    let width = ui.available_width().max(220.0);
    let (rect, response) = ui.allocate_exact_size(vec2(width, 44.0), Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::MenuItemRadio, true, on, name)
    });
    if response.hovered() || on {
        ui.painter().rect_filled(rect, theme::radius::ITEM, ultima_egui::hover_fill(ui));
    }
    let inner = rect.shrink2(vec2(theme::space::MD, theme::space::SM));
    let painter = ui.painter();
    painter.text(
        inner.left_top(),
        egui::Align2::LEFT_TOP,
        name,
        egui::FontId::proportional(theme::text::BODY),
        theme::ink(),
    );
    painter.text(
        inner.left_bottom(),
        egui::Align2::LEFT_BOTTOM,
        says,
        egui::FontId::proportional(theme::text::LABEL),
        theme::ink_muted(),
    );
    if on {
        painter.text(
            pos2(inner.right() - theme::metric::ICON / 2.0, inner.center().y),
            egui::Align2::CENTER_CENTER,
            lucide::CHECK,
            ultima_egui::icon_font(theme::metric::ICON),
            theme::ink(),
        );
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The room along the top of the viewport between the tool strip on the
/// left and the view controls on the right, where the option bar goes.
///
/// The bar used to be centred on the viewport whatever was beside it, and in
/// the smallest window the scope and the guides ran under Reset view.
#[derive(Debug, Clone, Copy)]
pub(super) struct TopLane {
    viewport: Rect,
    left: f32,
    right: f32,
    /// Under the view controls, right-aligned with them: where a bar that
    /// fits nowhere beside them goes instead.
    below: egui::Pos2,
}

impl TopLane {
    pub(super) fn between(viewport: Rect, strip: Rect, view: Rect) -> Self {
        let gap = theme::space::MD;
        Self { viewport, left: strip.right() + gap, right: view.left() - gap, below: view.right_bottom() + vec2(0.0, gap) }
    }

    /// The pivot and position for the area `id` (`top` below the viewport's
    /// edge): centred on the viewport where its width from the last frame
    /// fits there, moved over to stay in the lane where it fits only off
    /// centre, and under the view controls where it fits nowhere.
    pub(super) fn place(self, ctx: &egui::Context, id: egui::Id, top: f32) -> (egui::Align2, egui::Pos2) {
        let y = self.viewport.top() + top;
        let centre = self.viewport.center().x;
        let Some(width) = ctx.memory(|m| m.area_rect(id)).map(|r| r.width()) else {
            return (egui::Align2::CENTER_TOP, egui::pos2(centre, y));
        };
        if width <= self.right - self.left {
            let x = centre.clamp(self.left + width / 2.0, self.right - width / 2.0);
            (egui::Align2::CENTER_TOP, egui::pos2(x, y))
        } else {
            (egui::Align2::RIGHT_TOP, self.below)
        }
    }
}

/// What the view controls were asked to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ViewAction {
    Reset,
    Frame,
    /// Stand a rolled view upright.
    Level,
    /// How the parts are drawn, chosen from the popup.
    Display(DisplayStyle),
    /// Save viewport image…
    SaveImage,
}

/// What the view controls need to know besides the camera lock.
pub(super) struct ViewState {
    pub locked: bool,
    /// Whether the view is tilted past what a turntable shows, so there is a
    /// horizon to level.
    pub rolled: bool,
    pub display: DisplayStyle,
    /// Why the display style cannot be chosen; `None` when it can.
    pub display_blocked: Option<&'static str>,
    /// Why Save viewport image cannot be used; `None` when it can.
    pub image_blocked: Option<&'static str>,
}

/// Top-right: reset the view, frame the model, then how the parts are drawn
/// and a picture of the view. `locked` is Photo's camera lock, which greys
/// the first two with the reason.
pub(super) fn view_controls(ui: &mut Ui, state: &ViewState) -> Option<ViewAction> {
    let locked = state.locked;
    let mut action = None;
    strip_frame().show(ui, |ui| {
        ui.spacing_mut().item_spacing = vec2(theme::space::XXS, theme::space::XXS);
        ui.vertical(|ui| {
            let (reset_tip, frame_tip) = if locked {
                (t("The camera is locked · unlock it in Camera"), t("The camera is locked · unlock it in Camera"))
            } else {
                (t("Reset view · back to the starting angle, framed"), t("Frame · F · the selection, or everything"))
            };
            if tool_button(ui, lucide::BOX, t("Reset view"), reset_tip, false, !locked).clicked() {
                action = Some(ViewAction::Reset);
            }
            if tool_button(ui, lucide::SCAN, t("Frame"), frame_tip, false, !locked).clicked() {
                action = Some(ViewAction::Frame);
            }
            if state.rolled {
                let tip = if locked {
                    t("The camera is locked · unlock it in Camera")
                } else {
                    t("Level the horizon · stand the view upright")
                };
                if tool_button(ui, lucide::ROTATE_CCW, t("Level the horizon"), tip, false, !locked).clicked() {
                    action = Some(ViewAction::Level);
                }
            }
            strip_divider(ui);
            let display_tip = match state.display_blocked {
                Some(why) => why.to_owned(),
                None => tf("Display · {style} · how the parts are drawn", &[("style", &state.display.label())]),
            };
            let button = tool_button(
                ui,
                lucide::LAYERS,
                t("Display"),
                &display_tip,
                state.display != DisplayStyle::Shaded,
                state.display_blocked.is_none(),
            );
            if state.display_blocked.is_none() {
                egui::Popup::menu(&button)
                    .align(egui::RectAlign::LEFT_START)
                    .gap(theme::space::MD)
                    .frame(ultima_egui::popup_frame(ui.ctx()))
                    .width(260.0)
                    .show(|ui| {
                        ui.spacing_mut().item_spacing.y = theme::space::XXS;
                        for style in DisplayStyle::ALL {
                            if option_row(ui, style.label(), style.tip(), state.display == style).clicked() {
                                action = Some(ViewAction::Display(style));
                                ui.close();
                            }
                        }
                    });
            }
            let image_tip = match state.image_blocked {
                Some(why) => why.to_owned(),
                None => super::command::Command::SaveViewportImage.with_key(t("Save viewport image…")),
            };
            if tool_button(ui, lucide::CAMERA, t("Save viewport image"), &image_tip, false, state.image_blocked.is_none())
                .clicked()
            {
                action = Some(ViewAction::SaveImage);
            }
        });
    });
    action
}

/// One item in a segment track.
struct Segment<'a> {
    label: &'a str,
    on: bool,
    /// Why it cannot be chosen; `None` when it can.
    blocked: Option<&'a str>,
}

/// A segment track: radius 8, 2 of padding, items of radius 6. Returns the
/// index clicked.
fn segment_track(ui: &mut Ui, id: &str, items: &[Segment<'_>]) -> Option<usize> {
    segment_track_responses(ui, id, items).0
}

/// The same, with each segment's response, for a menu to hang off one.
fn segment_track_responses(ui: &mut Ui, id: &str, items: &[Segment<'_>]) -> (Option<usize>, Vec<egui::Response>) {
    const PAD: f32 = theme::space::XXS;
    let font = egui::FontId::proportional(theme::text::BODY);
    let galleys: Vec<_> = items
        .iter()
        .map(|s| ui.painter().layout_no_wrap(s.label.to_owned(), font.clone(), theme::ink()))
        .collect();
    let widths: Vec<f32> = galleys.iter().map(|g| g.size().x + 2.0 * theme::space::MD).collect();
    let inner_w: f32 = widths.iter().sum();
    let size = vec2(inner_w + 2.0 * PAD, theme::metric::SEGMENT + 2.0 * PAD);
    let (track, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_filled(track, theme::radius::FIELD, theme::canvas());

    let mut clicked = None;
    let mut responses = Vec::with_capacity(items.len());
    let mut x = track.left() + PAD;
    for (index, (item, galley)) in items.iter().zip(galleys).enumerate() {
        let rect = Rect::from_min_size(pos2(x, track.top() + PAD), vec2(widths[index], theme::metric::SEGMENT));
        x += widths[index];
        let enabled = item.blocked.is_none();
        let response = ui.interact(
            rect,
            ui.scope_id().with((id, index)),
            if enabled { Sense::click() } else { Sense::hover() },
        );
        let label = item.label.to_owned();
        let on = item.on;
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, enabled, on, &label));
        let hot = enabled && response.hovered();
        if item.on {
            ui.painter().rect_filled(rect, theme::radius::ITEM, if hot { theme::pressed() } else { theme::selected() });
        } else if hot {
            ui.painter().rect_filled(rect, theme::radius::ITEM, theme::hover());
        }
        let ink = if !enabled {
            theme::ink_muted().gamma_multiply(0.5)
        } else if item.on || hot {
            theme::ink()
        } else {
            theme::ink_muted()
        };
        ui.painter().galley(rect.center() - galley.size() / 2.0, galley, ink);
        if let Some(why) = item.blocked {
            ultima_egui::tooltip(&response, why);
        }
        if response.has_focus() {
            ultima_egui::paint_focus_ring(ui, rect, theme::radius::ITEM);
        }
        if response.clicked() {
            clicked = Some(index);
        }
        responses.push(response);
    }
    (clicked, responses)
}

/// One choice out of several, as a segment track.
fn choose<T: Copy + PartialEq>(
    ui: &mut Ui,
    id: &str,
    current: &mut T,
    all: &[T],
    label: impl Fn(T) -> &'static str,
    blocked: impl Fn(T) -> Option<&'static str>,
) -> bool {
    let items: Vec<Segment<'_>> =
        all.iter().map(|v| Segment { label: label(*v), on: *v == *current, blocked: blocked(*v) }).collect();
    match segment_track(ui, id, &items) {
        Some(i) if all[i] != *current => {
            *current = all[i];
            true
        }
        _ => false,
    }
}

/// A field's name in the bar: muted, never the tool's own name.
fn bar_label(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).size(theme::text::BODY).color(theme::ink_muted()));
}

/// A number of the builder's own in a step menu, indented as the menu's
/// items are: [`crate::ui::kit::typed_field`].
fn custom_field(ui: &mut Ui, salt: &str, name: &str, unit: &str, hint: &str, seed: String) -> Option<String> {
    let id = ui.make_persistent_id(("litor.custom_step", salt));
    ui.horizontal(|ui| {
        ui.add_space(theme::space::MD);
        crate::ui::kit::typed_field(ui, id, name, unit, hint, seed)
    })
    .inner
}

/// A muted line under a field: what the number comes to, or why not.
fn menu_note(ui: &mut Ui, text: &str) {
    ui.horizontal(|ui| {
        ui.add_space(theme::space::MD);
        ui.label(RichText::new(text).size(theme::text::LABEL).color(theme::ink_muted()));
    });
}

/// The grid step's menu: across, then up and down, each with its presets
/// and a custom step. Returns whether a step changed.
fn grid_menu(ui: &mut Ui, build: &mut BuildSettings) -> bool {
    let mut changed = false;
    ui.spacing_mut().item_spacing.y = theme::space::XXS;
    let custom_across = build.grid_is_custom();
    for step in BuildSettings::GRID_PRESETS {
        let on = !custom_across && (build.grid_studs - step).abs() < 1e-3;
        if ui.add(ultima_egui::MenuItem::new(grid_label(step)).selected(on)).clicked() {
            build.set_grid_preset(step);
            changed = true;
            ui.close();
        }
    }
    let remembered = build.custom_grid_studs.map(grid_label).unwrap_or_default();
    let item = ultima_egui::MenuItem::new(t("Custom…")).selected(custom_across).hint(remembered);
    if ui.add(item).clicked() && build.use_custom_grid() {
        changed = true;
    }
    let seed = if custom_across { build.grid_studs } else { build.custom_grid_studs.unwrap_or(0.0) };
    let seed = if seed > 0.0 { short_number(seed) } else { String::new() };
    if let Some(text) = custom_field(ui, "across", t("Width"), "st", "1.5", seed)
        && let Some(ldu) = parse_length(&text, 20.0)
    {
        build.set_custom_grid(ldu.min(MAX_CUSTOM_ACROSS));
        changed = true;
    }
    let ldu = build.across_ldu();
    menu_note(ui, &tf("= {ldu} LDU · from 1 LDU; type st, pl or LDU", &[("ldu", &ldu)]));

    ui.separator();
    let custom_up = build.vertical_ldu.is_some();
    for plates in BuildSettings::VERTICAL_PRESETS {
        let on = !custom_up && build.grid_plates == plates;
        if ui.add(ultima_egui::MenuItem::new(vertical_label(plates * 8)).selected(on)).clicked() {
            build.set_vertical_preset(plates);
            changed = true;
            ui.close();
        }
    }
    let remembered = build.custom_vertical_ldu.map(vertical_label).unwrap_or_default();
    let item = ultima_egui::MenuItem::new(t("Custom…")).selected(custom_up).hint(remembered);
    if ui.add(item).clicked() && build.use_custom_vertical() {
        changed = true;
    }
    let seed = build.vertical_ldu.or(build.custom_vertical_ldu).map(|l| l.to_string()).unwrap_or_default();
    if let Some(text) = custom_field(ui, "up", t("Height"), "LDU", "4", seed) {
        if let Some(ldu) = parse_length(&text, 1.0) {
            build.set_custom_vertical(ldu.min(MAX_CUSTOM_UP));
            changed = true;
        }
    }
    let up = build.vertical_ldu();
    let plates = short_number(up as f32 / 8.0);
    menu_note(ui, &tf("= {plates} plate(s) · 8 LDU is a plate, 24 a brick", &[("plates", &plates)]));
    changed
}

/// The grid step, as a select inside a track: "1 stud" and a chevron, with
/// the vertical step after it when it is not a plate.
fn grid_select(ui: &mut Ui, build: &mut BuildSettings) -> bool {
    const PAD: f32 = theme::space::XXS;
    let mut changed = false;
    let up = build.vertical_ldu();
    let text = if up == 8 {
        grid_label(build.grid_studs)
    } else {
        format!("{} · {}", grid_label(build.grid_studs), vertical_label(up))
    };
    let font = egui::FontId::proportional(theme::text::BODY);
    let galley = ui.painter().layout_no_wrap(text.clone(), font, theme::ink());
    let item_w = theme::space::MD + galley.size().x + theme::space::XS + theme::metric::ICON_SM + theme::space::SM;
    let (track, _) = ui.allocate_exact_size(vec2(item_w + 2.0 * PAD, theme::metric::SEGMENT + 2.0 * PAD), Sense::hover());
    ui.painter().rect_filled(track, theme::radius::FIELD, theme::canvas());
    let rect = track.shrink(PAD);
    let response = ui.interact(rect, ui.scope_id().with("litor.grid_step"), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, &text));
    let fill = if response.hovered() { theme::pressed() } else { theme::selected() };
    ui.painter().rect_filled(rect, theme::radius::ITEM, fill);
    let text_at = pos2(rect.left() + theme::space::MD, rect.center().y - galley.size().y / 2.0);
    ui.painter().galley(text_at, galley, theme::ink());
    ui.painter().text(
        pos2(rect.right() - theme::space::SM - theme::metric::ICON_SM / 2.0, rect.center().y),
        egui::Align2::CENTER_CENTER,
        lucide::CHEVRON_DOWN,
        ultima_egui::icon_font(theme::metric::ICON_SM),
        theme::ink_muted(),
    );
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    ultima_egui::tooltip(&response, t("How far a drag or an arrow key moves"));
    egui::Popup::menu(&response)
        .gap(theme::space::XS)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .frame(ultima_egui::popup_frame(ui.ctx()))
        .width(240.0)
        .show(|ui| changed |= grid_menu(ui, build));
    changed
}

/// Rotate's step: the presets and Custom in one track. Custom opens a box
/// for the angle; once one is typed the segment shows it, and a click on it
/// is back to that angle.
fn turn_step_select(ui: &mut Ui, step: &mut TurnStep, build: &mut BuildSettings) -> bool {
    let mut changed = false;
    let custom_on = matches!(*step, TurnStep::Custom(_));
    let custom_label = match (*step, build.custom_turn_degrees) {
        (TurnStep::Custom(_), _) => step.label(),
        (_, Some(d)) => TurnStep::custom(d).label(),
        (_, None) => t("Custom…").to_owned(),
    };
    let labels: Vec<String> = TurnStep::PRESETS.iter().map(|s| s.label()).chain([custom_label]).collect();
    let items: Vec<Segment<'_>> = labels
        .iter()
        .enumerate()
        .map(|(i, label)| Segment {
            label,
            on: if i < TurnStep::PRESETS.len() { TurnStep::PRESETS[i] == *step } else { custom_on },
            blocked: None,
        })
        .collect();
    let (clicked, responses) = segment_track_responses(ui, "step", &items);
    match clicked {
        Some(i) if i < TurnStep::PRESETS.len() => {
            if TurnStep::PRESETS[i] != *step {
                *step = TurnStep::PRESETS[i];
                changed = true;
            }
        }
        Some(_) => {
            let custom = TurnStep::custom(build.custom_turn());
            if custom != *step {
                *step = custom;
                changed = true;
            }
        }
        None => {}
    }
    let Some(custom) = responses.last() else { return changed };
    ultima_egui::tooltip(custom, t("A step of your own · click to type the angle"));
    egui::Popup::menu(custom)
        .gap(theme::space::XS)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .frame(ultima_egui::popup_frame(ui.ctx()))
        .width(220.0)
        .show(|ui| {
            ui.spacing_mut().item_spacing.y = theme::space::XXS;
            let seed = build.custom_turn_degrees.map(short_number).unwrap_or_default();
            if let Some(text) = custom_field(ui, "turn", t("Custom step"), "°", "7.5", seed)
                && let Some(d) = parse_degrees(&text).and_then(|d| build.set_custom_turn(d.abs()))
            {
                *step = TurnStep::custom(d);
                changed = true;
            }
            menu_note(ui, t("0.1° to 180° · the ring snaps to it, R turns by it"));
        });
    changed
}

/// What the option bar shows. One per tool that has something to set.
pub(super) enum Bar<'a> {
    /// A part from the browser, following the cursor.
    Placing { name: &'a str },
    Select,
    Move,
    /// `part`: whether a part is selected, which Pivot = Connector needs.
    Rotate { part: bool },
    /// The colour a click paints with.
    Colour { swatch: Color32, name: &'a str },
    Delete,
}

impl Bar<'_> {
    /// Padding left and right: 12 beside words, 4 beside a control.
    fn margins(&self) -> (f32, f32) {
        let (text, control) = (theme::space::XL, theme::space::XS);
        match self {
            Self::Placing { .. } | Self::Colour { .. } | Self::Delete => (text, text),
            Self::Select | Self::Rotate { .. } => (text, control),
            Self::Move => (control, control),
        }
    }
}

/// The option bar. Returns whether a setting in it changed.
pub(super) fn option_bar(ui: &mut Ui, bar: &Bar<'_>, opts: &mut ToolOptions, build: &mut BuildSettings) -> bool {
    let (left, right) = bar.margins();
    let mut changed = false;
    egui::Frame::NONE
        .fill(theme::panel())
        .stroke(Stroke::new(1.0, theme::hairline_colour()))
        .corner_radius(theme::radius::BAR)
        .inner_margin(egui::Margin {
            left: left as i8,
            right: right as i8,
            top: theme::space::XS as i8,
            bottom: theme::space::XS as i8,
        })
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = theme::space::MD;
                // Every bar the same height, words or segments.
                ui.set_min_height(theme::metric::SEGMENT + 2.0 * theme::space::XXS);
                match bar {
                    Bar::Placing { name } => {
                        ui.label(RichText::new(tf("Placing {name}", &[("name", name)])).size(theme::text::BODY).color(theme::ink()));
                        bar_label(ui, t("· R rotates · Esc stops"));
                    }
                    Bar::Select => {
                        bar_label(ui, t("Pick"));
                        changed |= choose(ui, "pick", &mut opts.pick, &Pick::ALL, Pick::label, |_| None);
                    }
                    Bar::Move => {
                        changed |= choose(ui, "axis", &mut opts.axis, &MoveAxis::ALL, MoveAxis::label, |_| None);
                        changed |= choose(ui, "space", &mut opts.space, &[Space::World, Space::Local], space_label, |_| None);
                        bar_label(ui, increment_word());
                        changed |= grid_select(ui, build);
                    }
                    Bar::Rotate { part } => {
                        bar_label(ui, t("Pivot"));
                        let part = *part;
                        changed |=
                            choose(ui, "pivot", &mut opts.pivot, &Pivot::ALL, Pivot::label, |p| p.blocked(part));
                        bar_label(ui, increment_word());
                        changed |= turn_step_select(ui, &mut opts.step, build);
                    }
                    Bar::Colour { swatch, name } => {
                        let side = theme::metric::ICON;
                        let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(side), Sense::hover());
                        ui.painter().rect_filled(rect, theme::radius::SWATCH, *swatch);
                        ui.painter().rect_stroke(
                            rect,
                            theme::radius::SWATCH,
                            Stroke::new(1.0, theme::accent()),
                            StrokeKind::Outside,
                        );
                        ui.label(RichText::new(*name).size(theme::text::BODY).color(theme::ink()));
                        bar_label(ui, t("Click parts to paint · Alt-click picks a colour"));
                    }
                    Bar::Delete => {
                        bar_label(ui, t("Click a part to delete it · Esc stops"));
                    }
                }
            });
        });
    changed
}

/// Photo's bar: the guides over the frame. Whether the camera may move is
/// the strip's lock. Returns whether the guides changed.
pub(super) fn photo_bar(ui: &mut Ui, guides: &mut litor_photo::Guides) -> bool {
    let mut guides_changed = false;
    egui::Frame::NONE
        .fill(theme::panel())
        .stroke(Stroke::new(1.0, theme::hairline_colour()))
        .corner_radius(theme::radius::BAR)
        .inner_margin(egui::Margin {
            left: theme::space::XL as i8,
            right: theme::space::XS as i8,
            top: theme::space::XS as i8,
            bottom: theme::space::XS as i8,
        })
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = theme::space::MD;
                bar_label(ui, t("Guides"));
                let items = [
                    Segment { label: t("Thirds"), on: guides.thirds, blocked: None },
                    Segment { label: t("Centre"), on: guides.centre, blocked: None },
                    Segment { label: t("Safe area"), on: guides.safe_area, blocked: None },
                ];
                if let Some(i) = segment_track(ui, "guides", &items) {
                    let flag = [&mut guides.thirds, &mut guides.centre, &mut guides.safe_area];
                    for (k, f) in flag.into_iter().enumerate() {
                        if k == i {
                            *f = !*f;
                        }
                    }
                    guides_changed = true;
                }
            });
        });
    guides_changed
}

/// The note beside a part being placed: where it will seat, or that it will
/// not fit. Grey, like the rest of the chrome; the warning colour only when
/// the click will be refused.
fn snap_chip_body(ui: &mut Ui, glyph: char, warn: bool, text: &str) {
    egui::Frame::NONE
        .fill(theme::panel())
        .stroke(Stroke::new(1.0, theme::hairline_colour()))
        .corner_radius(theme::radius::ITEM)
        .inner_margin(egui::Margin::symmetric(theme::space::MD as i8, theme::space::XS as i8))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = theme::space::SM;
                let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(theme::metric::ICON_SM), Sense::hover());
                ui.painter().text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    glyph,
                    ultima_egui::icon_font(theme::metric::ICON_SM),
                    if warn { theme::warn() } else { theme::ink_muted() },
                );
                ui.label(RichText::new(text).size(theme::text::LABEL).color(theme::ink()));
            });
        });
}

// ---------------------------------------------------------------------------
// the app's side
// ---------------------------------------------------------------------------

impl LitorApp {
    /// Everything over the viewport, for the workspace that is showing.
    pub(super) fn viewport_chrome(&mut self, ctx: &egui::Context, viewport: Rect) {
        // Playback has its own bar and nothing else (app/steps_panel.rs).
        if self.playback.is_some() {
            self.playback_chrome(ctx, viewport);
            return;
        }
        let inset = theme::space::XL;
        self.onboarding.anchors.viewport = Some(viewport);
        // The view controls first: the bar across the top keeps clear of
        // them, and of the tool strip, in a narrow viewport.
        let state = ViewState {
            locked: self.camera_locked(),
            rolled: self.camera.needs_level(),
            display: self.settings.viewport.display,
            display_blocked: self.blocked(super::command::Command::Display(self.settings.viewport.display)),
            image_blocked: self.blocked(super::command::Command::SaveViewportImage),
        };
        let mut action = None;
        let view = egui::Area::new(egui::Id::unique("litor.viewport.view"))
            .pivot(egui::Align2::RIGHT_TOP)
            .fixed_pos(viewport.right_top() + vec2(-inset, inset))
            .show(ctx, |ui| action = view_controls(ui, &state))
            .response
            .rect;
        if self.tab == Tab::Build {
            let lit = if self.tool == Tool::Place { Tool::Select } else { self.tool };
            let mut picked = None;
            let strip = egui::Area::new(egui::Id::unique("litor.viewport.tools"))
                .fixed_pos(viewport.left_top() + vec2(inset, inset))
                .show(ctx, |ui| picked = tool_strip(ui, lit, &mut self.settings.build));
            // The welcome tour's second mark points here.
            self.onboarding.anchors.tools = Some(strip.response.rect);
            if let Some(tool) = picked {
                self.set_tool(tool);
            }
            // A preview waiting for Apply sits where the bar would.
            if self.preview.is_none() {
                let lane = TopLane::between(viewport, strip.response.rect, view);
                self.build_option_bar(ctx, lane);
                self.turn_entry_chip(ctx, viewport);
            }
            self.key_hint_card(ctx, viewport);
            self.step_chip(ctx, viewport);
        }
        if self.tab.is_photo() {
            let mut lock_changed = false;
            let scheme = self.settings.general.mouse.scheme();
            let strip = egui::Area::new(egui::Id::unique("litor.viewport.photo.tools"))
                .fixed_pos(viewport.left_top() + vec2(inset, inset))
                .show(ctx, |ui| lock_changed = photo_strip(ui, &mut self.stage.camera_locked, &scheme));
            let lane = TopLane::between(viewport, strip.response.rect, view);
            let id = egui::Id::unique("litor.viewport.photo");
            let (pivot, at) = lane.place(ctx, id, inset);
            egui::Area::new(id).pivot(pivot).fixed_pos(at).show(ctx, |ui| {
                photo_bar(ui, &mut self.scene.guides);
            });
            if lock_changed {
                self.stage_changed();
            }
        }
        if let Some(action) = action {
            self.view_action(action);
        }
    }

    fn build_option_bar(&mut self, ctx: &egui::Context, lane: TopLane) {
        // A custom step changed in Preferences is the one Rotate turns by.
        if matches!(self.tool_options.step, TurnStep::Custom(_)) {
            self.tool_options.step = TurnStep::custom(self.settings.build.custom_turn());
        }
        if self.tool == Tool::Measure {
            return self.measure_option_bar(ctx, lane);
        }
        let placing_name;
        let colour_name;
        let bar = match self.tool {
            Tool::Place => {
                placing_name = self.catalog.part(self.active_part).name.clone();
                Bar::Placing { name: &placing_name }
            }
            Tool::Select => Bar::Select,
            Tool::Move => Bar::Move,
            Tool::Rotate => Bar::Rotate { part: self.selection.primary().is_some() },
            Tool::Paint => {
                let c = self.catalog.color(self.active_color);
                colour_name = self.catalog.color_name(self.active_color).to_owned();
                let [r, g, b] = c.rgb;
                Bar::Colour { swatch: Color32::from_rgb(r, g, b), name: &colour_name }
            }
            Tool::Delete => Bar::Delete,
            Tool::Measure => return,
        };
        let opts = &mut self.tool_options;
        let build = &mut self.settings.build;
        let id = egui::Id::unique("litor.viewport.options");
        let (pivot, at) = lane.place(ctx, id, theme::space::XL);
        egui::Area::new(id).pivot(pivot).fixed_pos(at).show(ctx, |ui| option_bar(ui, &bar, opts, build));
    }

    /// Measure's bar, where the other tools' option bar goes.
    fn measure_option_bar(&mut self, ctx: &egui::Context, lane: TopLane) {
        let bar = self.measure_bar();
        let id = egui::Id::unique("litor.viewport.options");
        let (pivot, at) = lane.place(ctx, id, theme::space::XL);
        let action = egui::Area::new(id).pivot(pivot).fixed_pos(at).show(ctx, |ui| super::measure::measure_bar(ui, &bar)).inner;
        if let Some(action) = action {
            self.measure_action(ctx, action);
        }
    }

    /// Pick up a tool from the strip or its key.
    pub(super) fn set_tool(&mut self, tool: Tool) {
        if self.tool == Tool::Place && tool != Tool::Place {
            self.status = t("Stopped placing.").into();
        }
        // A measurement is for while the tool is in hand; Keep is what
        // outlasts it.
        if tool != Tool::Measure {
            self.measure.points.clear();
            self.measure.hover = None;
        }
        self.tool = tool;
        if tool != Tool::Place {
            self.status = tool.hint().into();
        }
        // A drag in flight belongs to the tool it started under, and so do
        // the guides it drew.
        self.guides.clear();
        self.gizmo_hover = None;
        self.connector_pivot.hover = None;
        self.connector_pivot.blocked = None;
    }

    /// V, G and C: the strip's keys that are not already something else.
    pub(super) fn tool_key(&mut self, key: egui::Key) {
        if self.tab != Tab::Build {
            return;
        }
        let tool = match key {
            egui::Key::V => Tool::Select,
            egui::Key::G => Tool::Move,
            egui::Key::C => Tool::Paint,
            _ => return,
        };
        self.set_tool(tool);
    }

    /// R. Placing, it turns the part in hand as it always has. In BUILD
    /// otherwise it picks up Rotate and turns the selection by one step, so
    /// "select a brick, press R" still does what it did.
    pub(super) fn rotate_key(&mut self, back: bool) {
        if self.tab != Tab::Build || self.tool == Tool::Place {
            self.rotate(back);
            return;
        }
        if self.tool != Tool::Rotate {
            self.set_tool(Tool::Rotate);
        }
        self.turn_selection(back);
    }

    /// Turn the selection one step about the pivot, as one undoable edit.
    fn turn_selection(&mut self, back: bool) {
        if let Some(turn) = self.connector_turn() {
            let ids: Vec<PartInstanceId> = self.turn_parts();
            let step = turn.key();
            let angle = if back { -step } else { step };
            let r = self.workspace.turn_about(&self.catalog, &ids, turn.at, turn.axis, angle, 1);
            if r.steps == 0 {
                self.connector_blocked(&r.blocked_by, None);
            } else {
                self.turn_guide_started(turn.at, turn.axis, angle, Some(turn));
                let name = self.pivot_name();
                let args: [(&str, &dyn std::fmt::Display); 3] = [("n", &ids.len()), ("deg", &degrees(step)), ("name", &name)];
                self.status = if back {
                    tf("Turned {n} part(s) back by {deg} about {name}.", &args)
                } else {
                    tf("Turned {n} part(s) by {deg} about {name}.", &args)
                };
                self.connector_turned();
            }
            return;
        }
        let Some(pivot) = self.turn_pivot() else {
            self.status = t("Select the parts to turn first.").into();
            return;
        };
        // Whole LDU, as the gizmo's own drag pivot is, so a quarter turn
        // lands back on the grid.
        let pivot = pivot.round();
        let step = self.tool_options.step;
        let angle = if back { -step.key_radians() } else { step.key_radians() };
        // About the axis the option bar chose, which is Y of the world until
        // it says otherwise: R turns what the ring would, the same way.
        let axis = self.turn_axis();
        let model = self.workspace.model();
        let picked: Vec<PartInstanceId> = self.selection.iter().collect();
        let moves: Vec<(PartInstanceId, Placement)> = model
            .whole(&picked)
            .into_iter()
            .filter_map(|id| model.get(id).map(|i| (id, litor_build::pivot::turned_about(i.placement, pivot, axis, angle))))
            .collect();
        let n = moves.len();
        let r = self.workspace.turn_many(&self.catalog, &moves);
        if r.is_ok() {
            self.turn_guide_started(pivot, axis, angle, None);
        }
        let args: [(&str, &dyn std::fmt::Display); 2] = [("n", &n), ("deg", &step.key_label())];
        let ok = if back { tf("Turned {n} part(s) back by {deg}.", &args) } else { tf("Turned {n} part(s) by {deg}.", &args) };
        self.report(r, &ok);
    }

    /// What Rotate turns about, as the option bar says. `None` with nothing
    /// selected.
    pub(super) fn turn_pivot(&self) -> Option<Vec3> {
        let centre = |aabb: litor_model::Aabb| (Vec3::from(aabb.min) + Vec3::from(aabb.max)) * 0.5;
        if let Some(turn) = self.connector_turn() {
            return Some(turn.at);
        }
        match self.tool_options.pivot {
            Pivot::Selection => self.selection_bounds().map(centre),
            // No connector picked, or the click missed them all: the part
            // centre, and the chip says so.
            Pivot::PartCentre | Pivot::Connector => {
                // A hose's centre is the hose's, not one segment's.
                let model = self.workspace.model();
                let part = model.whole(&[self.selection.primary()?]);
                let boxes = part.iter().filter_map(|id| model.get(*id)).map(|i| i.aabb(self.catalog.size(i.part).extent()));
                boxes.reduce(|a, b| a.union(b)).map(centre)
            }
        }
    }

    /// The line Rotate's ring turns about: the picked connector's, or the
    /// option bar's axis — the world's or the part's own.
    pub(super) fn turn_axis(&self) -> Vec3 {
        self.connector_turn().map_or_else(
            || match self.tool_options.turn_axis {
                TurnAxis::View => self.view_axis(),
                other => self.gizmo_axes()[other.index()],
            },
            |t| t.axis,
        )
    }

    /// The line of sight, pointing at the viewer, for turning about the
    /// screen: a positive turn is clockwise on it, as one about Y is clockwise
    /// seen from above. Snapped to a world axis when the view is within a
    /// degree and a half of one, so looking straight at the model from the
    /// front and turning it a quarter lands back on the grid, not a hair off.
    pub(super) fn view_axis(&self) -> Vec3 {
        let back = self.camera.axes().2;
        let snap = 1.5f32.to_radians().cos();
        [Vec3::X, Vec3::Y, Vec3::Z]
            .into_iter()
            .flat_map(|a| [a, -a])
            .find(|a| a.dot(back) >= snap)
            .unwrap_or(back)
    }

    /// The gizmo's X, Y and Z: the world's, or — Local in the option bar —
    /// the axes of the part picked last, as it is turned now.
    pub(super) fn gizmo_axes(&self) -> [Vec3; 3] {
        let world = [Vec3::X, Vec3::Y, Vec3::Z];
        if self.tool_options.space == Space::World {
            return world;
        }
        let model = self.workspace.model();
        let Some(inst) = self.selection.primary().and_then(|id| model.get(id)) else { return world };
        let t = inst.transform();
        [0, 1, 2].map(|k| Vec3::from(t.cols[k]).normalize_or(world[k]))
    }

    /// Whether the viewport is offering the part's connectors as pivots:
    /// Rotate in BUILD, Pivot = Connector, a part in hand.
    fn connector_mode(&self) -> bool {
        self.tab == Tab::Build
            && self.tool == Tool::Rotate
            && self.tool_options.pivot == Pivot::Connector
            && self.selection.primary().is_some()
            && self.playback.is_none()
    }

    /// The connector picked as the pivot, when the option bar says
    /// Connector and one is picked for the part in hand.
    pub(super) fn picked_pivot(&self) -> Option<PivotConnector> {
        if self.connector_mode() { self.picked_connector() } else { None }
    }

    /// What the turn is about, inside a sentence: "stud 3", "the pin".
    pub(super) fn pivot_name(&self) -> String {
        match (self.picked_pivot(), self.joint()) {
            (Some(c), _) => connector_name_lower(&c),
            (None, Some(j)) => super::joint_turn::joint_name(j.kind).to_owned(),
            (None, None) => String::new(),
        }
    }

    /// The connector picked for the part in hand, as it is now.
    fn picked_connector(&self) -> Option<PivotConnector> {
        let picked = self.connector_pivot.picked?;
        (self.selection.primary() == Some(picked.part)).then_some(picked.connector)
    }

    /// The part turned about its own connector: the line has not moved, so
    /// the picked connector is still right as read.
    fn connector_turned(&mut self) {
        let revision = self.workspace.revision();
        if let Some(picked) = self.connector_pivot.picked.as_mut() {
            picked.revision = revision;
        }
        self.connector_pivot.blocked = None;
    }

    /// The turn Rotate makes about the picked connector, or else about the
    /// joint the selection hangs on, when it makes one.
    pub(super) fn connector_turn(&self) -> Option<ConnectorTurn> {
        let step = self.tool_options.step;
        if let Some(c) = self.picked_pivot() {
            return Some(ConnectorTurn { at: c.pos, axis: c.axis, kind: c.kind, step });
        }
        self.joint().map(|j| ConnectorTurn { at: j.pos, axis: j.axis, kind: j.kind, step })
    }

    /// Read the part in hand's connectors again when the part or the model
    /// has changed since.
    fn refresh_connectors(&mut self) {
        let Some(part) = self.selection.primary() else { return };
        let key = (part, self.workspace.revision());
        if self.connector_pivot.list_for == Some(key) {
            return;
        }
        self.connector_pivot.list = self.workspace.pivot_connectors(&self.catalog, part);
        self.connector_pivot.list_for = Some(key);
        self.connector_pivot.hover = None;
        // Changed some other way than by turning about it — or mid-drag,
        // when the drag holds its own copy and this one must wait.
        if self.gizmo_drag.is_some() {
            return;
        }
        if let Some(picked) = self.connector_pivot.picked
            && picked.part == part
            && picked.revision != key.1
        {
            let was = picked.connector;
            self.connector_pivot.picked = self
                .connector_pivot
                .list
                .iter()
                .find(|c| c.kind == was.kind && c.number == was.number)
                .map(|c| Picked { part, connector: *c, revision: key.1 });
        }
    }

    /// The cursor over the part in hand, in connector mode: which connector
    /// it is on, and a click that picks one. Returns whether the click was
    /// taken, so it does not also pick a part.
    pub(super) fn connector_input(
        &mut self,
        response: &egui::Response,
        rect: Rect,
        aspect: f32,
        shift: bool,
    ) -> bool {
        self.connector_pivot.shift = shift;
        self.connector_pivot.hover = None;
        self.connector_pivot.bare = None;
        if !self.connector_mode() {
            return false;
        }
        // Kept fresh through a drag too: the ring reads the picked one.
        self.refresh_connectors();
        if self.gizmo_drag.is_some() {
            return false;
        }
        let Some(pointer) = response.hover_pos().or_else(|| response.interact_pointer_pos()) else {
            return false;
        };
        let ray = self.ray_at(pointer, rect, self.camera.view_projection(aspect));
        // Ten pixels, whatever the zoom: see `gizmo_hit`.
        let tolerance = 10.0 / self.camera.pixels_per_ldu(rect.height()).max(1e-6);
        let hit = litor_build::pivot::nearest_to_ray(&self.connector_pivot.list, &ray, tolerance);
        self.connector_pivot.hover = hit;
        let primary = self.selection.primary();
        let on_part = hit.is_none() && self.hover.is_some() && self.hover == primary;
        // The fallback is said while it is the fallback: with a connector
        // picked, the turn is about that one wherever the cursor is.
        if on_part && self.picked_connector().is_none() && self.joint_line_now().is_none() {
            self.connector_pivot.bare = Some(pointer);
        }
        if !response.clicked() {
            return false;
        }
        match hit {
            Some(i) => {
                let c = self.connector_pivot.list[i];
                let revision = self.workspace.revision();
                self.connector_pivot.picked = primary.map(|part| Picked { part, connector: c, revision });
                self.connector_pivot.blocked = None;
                self.status = tf("Rotate around {name}", &[("name", &connector_name_lower(&c))]);
                true
            }
            None if on_part => {
                self.connector_pivot.picked = None;
                self.connector_pivot.blocked = None;
                self.status = match self.joint() {
                    Some(j) => tf("No connector here · turning about {name}", &[("name", &super::joint_turn::joint_name(j.kind))]),
                    None => t("No connector here · turning around the part centre").into(),
                };
                true
            }
            None => false,
        }
    }

    /// A turn about a connector ran into something: say what, and where it
    /// stopped — `at`, radians, for a drag; `None` for a press of R, which
    /// does not turn at all.
    pub(super) fn connector_blocked(&mut self, ids: &[PartInstanceId], at: Option<f32>) {
        let model = self.workspace.model();
        let what = ids
            .first()
            .and_then(|id| model.get(*id))
            .map(|inst| self.catalog.part(inst.part).name.clone())
            .unwrap_or_else(|| t("a part").into());
        let more = if ids.len() > 1 { tf(" and {n} more", &[("n", &(ids.len() - 1))]) } else { String::new() };
        let text = match at {
            Some(at) => tf("Would overlap {what}{more} · stops at {deg}", &[("what", &what), ("more", &more), ("deg", &degrees(at))]),
            None => tf("Would overlap {what}{more} · not turned", &[("what", &what), ("more", &more)]),
        };
        self.status = text.clone();
        self.connector_pivot.blocked = Some(text);
    }

    /// The status after a drag about a connector: `applied` of its units.
    pub(super) fn connector_turned_line(&mut self, parts: usize, applied: i32) -> String {
        self.connector_turned();
        match self.connector_turn() {
            Some(turn) => {
                let name = self.pivot_name();
                tf(
                    "Turned {n} part(s) by {deg} about {name}.",
                    &[("n", &parts), ("deg", &degrees(applied as f32 * turn.unit())), ("name", &name)],
                )
            }
            None => tf("Turned {n} part(s).", &[("n", &parts)]),
        }
    }

    /// The angle box beside Rotate's ring: type degrees, Enter turns the
    /// selection by them about the pivot the option bar names — a connector,
    /// the part centre or the selection's — as one undo step, held to the
    /// collision setting as a drag is. Esc empties it and gives the keyboard
    /// back; Tab moves the ring to the next axis, when no connector is picked.
    fn turn_entry_chip(&mut self, ctx: &egui::Context, viewport: Rect) {
        let shown = self.tab == Tab::Build
            && self.tool == Tool::Rotate
            && !self.selection.is_empty()
            && self.gizmo_drag.is_none()
            && self.playback.is_none();
        if !shown {
            self.turn_entry.focus = false;
            return;
        }
        let Some(at) = self.turn_entry_anchor(viewport) else { return };
        let about = match self.connector_turn() {
            Some(_) => tf("about {name}", &[("name", &self.pivot_name())]),
            None => tf("about {axis}", &[("axis", &axis_word(self.turn_axis()))]),
        };
        let id = egui::Id::unique("litor.viewport.turn_entry.field");
        let mut text = std::mem::take(&mut self.turn_entry.text);
        let focus = std::mem::take(&mut self.turn_entry.focus);
        let mut submit = false;
        let mut cancel = false;
        let mut next_axis = false;
        egui::Area::new(egui::Id::unique("litor.viewport.turn_entry"))
            .pivot(egui::Align2::LEFT_CENTER)
            .fixed_pos(at)
            .show(ctx, |ui| {
                egui::Frame::NONE
                    .fill(theme::panel())
                    .stroke(Stroke::new(1.0, theme::hairline_colour()))
                    .corner_radius(theme::radius::ITEM)
                    .inner_margin(egui::Margin::symmetric(theme::space::MD as i8, theme::space::XS as i8))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = theme::space::SM;
                            let name = ui.label(RichText::new(t("Turn by")).size(theme::text::LABEL).color(theme::ink_muted()));
                            let field = ui.add(crate::ui::kit::TextEdit::singleline(&mut text).id(id).hint_text("0").desired_width(64.0));
                            let field = field.labelled_by(name.id);
                            ultima_egui::tooltip(&field, t("Type an angle and press Enter · Tab: next axis · Esc cancels"));
                            if focus {
                                field.request_focus();
                            }
                            if field.has_focus() {
                                // Tab is the next axis here, not the next field;
                                // and Esc is the box's, so it is not also the
                                // viewport's, which would drop the selection.
                                ui.memory_mut(|m| {
                                    m.set_focus_lock_filter(
                                        id,
                                        egui::EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true },
                                    )
                                });
                                next_axis = ui.input(|i| i.key_pressed(egui::Key::Tab));
                            }
                            let (enter, esc) = ui.input(|i| (i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Escape)));
                            if field.has_focus() || field.lost_focus() {
                                submit = enter;
                                cancel = esc;
                            }
                            ui.label(RichText::new("\u{b0}").size(theme::text::BODY).color(theme::ink()));
                            ui.label(RichText::new(&about).size(theme::text::LABEL).color(theme::ink_muted()));
                        });
                    });
            });
        if cancel {
            text.clear();
            ctx.memory_mut(|m| m.surrender_focus(id));
            self.status = t("Cancelled.").into();
        } else if submit {
            match parse_degrees(&text) {
                Some(degrees) => self.turn_by(degrees),
                None => {
                    self.status = t("Type an angle in degrees, like 45 or -22.5").into();
                    self.turn_entry.focus = true;
                }
            }
        } else if next_axis && self.connector_turn().is_none() {
            let next = (self.tool_options.turn_axis.index() + 1) % TurnAxis::ALL.len();
            self.tool_options.turn_axis = TurnAxis::ALL[next];
            self.turn_entry.focus = true;
        } else if next_axis {
            self.turn_entry.focus = true;
        }
        self.turn_entry.text = text;
    }

    /// Where the angle box sits: beside the ring, to its right on the
    /// screen, kept in the viewport — the left middle of the box.
    pub(super) fn turn_entry_anchor(&self, viewport: Rect) -> Option<egui::Pos2> {
        let g = self.gizmo()?;
        let view_proj = self.camera.view_projection(viewport.width() / viewport.height().max(1.0));
        let to_screen = |p: Vec3| {
            let clip = view_proj * Vec4::new(p.x, p.y, p.z, 1.0);
            (clip.w > 1e-4).then(|| {
                let ndc = clip.truncate() / clip.w;
                pos2(
                    viewport.left() + (ndc.x + 1.0) * 0.5 * viewport.width(),
                    viewport.top() + (1.0 - ndc.y) * 0.5 * viewport.height(),
                )
            })
        };
        let forward = (self.camera.target - self.camera.eye()).normalize_or(Vec3::NEG_Z);
        let right = forward.cross(Vec3::Y).normalize_or(Vec3::X);
        let (centre, rim) = (to_screen(g.centre)?, to_screen(g.centre + right * g.radius)?);
        let inset = theme::space::XL;
        Some(pos2(
            (centre.x + (rim.x - centre.x).abs() + theme::space::XL)
                .clamp(viewport.left() + inset, (viewport.right() - 260.0).max(viewport.left() + inset)),
            centre.y.clamp(viewport.top() + 80.0, (viewport.bottom() - inset).max(viewport.top() + 80.0)),
        ))
    }

    /// Turn the selection by `typed` degrees about Rotate's pivot, as one undoable
    /// edit: about the picked connector, to the nearest step its parts hold
    /// to; otherwise about the part centre or the selection's, on the ring's
    /// axis, exactly. Refused whole when it would run into something under
    /// Prevent, as a drag stops.
    pub(super) fn turn_by(&mut self, typed: f32) {
        // A hose turns whole, however much of it is selected; a joint turns
        // what is held to the selection with it.
        let picked: Vec<PartInstanceId> = self.turn_parts();
        let ids = self.workspace.model().whole(&picked);
        if ids.is_empty() {
            self.status = t("Select the parts to turn first.").into();
            return;
        }
        if let Err(e) = self.workspace.guard(&ids, true) {
            self.status = super::blocked(&e);
            return;
        }
        if let Some(turn) = self.connector_turn() {
            let angle = turn.kind.typed_radians(typed);
            if angle.abs() < 1e-6 {
                self.status = tf("{kind} turns in steps of {step}", &[("kind", &kind_word(turn.kind)), ("step", &step_words(turn.kind))]);
                return;
            }
            let r = self.workspace.turn_about(&self.catalog, &ids, turn.at, turn.axis, angle, 1);
            if r.steps == 0 {
                self.connector_blocked(&r.blocked_by, None);
                return;
            }
            self.turn_guide_started(turn.at, turn.axis, angle, Some(turn));
            let name = self.pivot_name();
            let args: [(&str, &dyn std::fmt::Display); 3] = [("n", &ids.len()), ("deg", &degrees(angle)), ("name", &name)];
            self.status = if (angle.to_degrees() - typed).abs() > 0.05 {
                tf("Turned {n} part(s) by {deg} about {name}, the nearest step it holds to.", &args)
            } else {
                tf("Turned {n} part(s) by {deg} about {name}.", &args)
            };
            self.connector_turned();
            return;
        }
        let Some(pivot) = self.turn_pivot() else {
            self.status = t("Select the parts to turn first.").into();
            return;
        };
        if typed.abs() < 1e-6 {
            return;
        }
        // Whole LDU, as the gizmo's own drag pivot is, so a quarter turn
        // lands back on the grid.
        let pivot = pivot.round();
        let axis = self.turn_axis();
        let angle = typed.to_radians();
        let model = self.workspace.model();
        let moves: Vec<(PartInstanceId, Placement)> = ids
            .iter()
            .filter_map(|id| model.get(*id).map(|i| (*id, litor_build::pivot::turned_about(i.placement, pivot, axis, angle))))
            .collect();
        let r = self.workspace.turn_many(&self.catalog, &moves);
        if r.is_ok() {
            self.turn_guide_started(pivot, axis, angle, None);
        }
        let ok = tf("Turned {n} part(s) by {deg}.", &[("n", &moves.len()), ("deg", &degrees(angle))]);
        self.report(r, &ok);
    }

    /// What the inspector says Rotate turns about, while Rotate is in hand.
    pub(super) fn pivot_line(&self) -> Option<String> {
        if self.tab != Tab::Build || self.tool != Tool::Rotate {
            return None;
        }
        if let (None, Some(j)) = (self.picked_pivot(), self.joint()) {
            return Some(tf("Joint · {name}", &[("name", &super::joint_turn::joint_name(j.kind))]));
        }
        Some(match self.tool_options.pivot {
            Pivot::Connector => match self.picked_connector() {
                Some(c) => tf("Connector · {name}", &[("name", &connector_name_lower(&c))]),
                None => t("Connector · none picked · part centre").into(),
            },
            other => other.label().into(),
        })
    }

    /// The part's connectors as small white dots, the one under the cursor
    /// larger, the picked one ringed in the accent; and the one note that
    /// goes with them.
    pub(super) fn connector_overlay(&self, painter: &egui::Painter, frame: Rect, view_proj: glam::Mat4) {
        if !self.connector_mode() {
            return;
        }
        let to_screen = |p: Vec3| {
            let clip = view_proj * Vec4::new(p.x, p.y, p.z, 1.0);
            if clip.w <= 1e-4 {
                return None;
            }
            let ndc = clip.truncate() / clip.w;
            let at = pos2(
                frame.left() + (ndc.x + 1.0) * 0.5 * frame.width(),
                frame.top() + (1.0 - ndc.y) * 0.5 * frame.height(),
            );
            frame.contains(at).then_some(at)
        };
        let cp = &self.connector_pivot;
        let picked = self.picked_connector();
        let dot = theme::SPOTLIGHT.gamma_multiply(0.9);
        let edge = Stroke::new(1.0, theme::canvas().gamma_multiply(0.8));
        let mut hover_at = None;
        for (i, c) in cp.list.iter().enumerate() {
            let Some(at) = to_screen(c.pos) else { continue };
            let hot = cp.hover == Some(i);
            painter.circle(at, if hot { 5.0 } else { 3.0 }, dot, edge);
            if hot {
                hover_at = Some((at, *c));
            }
        }
        // The pivot itself: where the turn is about, which is the one the
        // ring is drawn around.
        let picked_at = picked.and_then(|c| to_screen(c.pos).map(|at| (at, c)));
        if let Some((at, _)) = picked_at {
            painter.circle_stroke(at, 8.0, Stroke::new(2.0, theme::accent()));
        }

        let ctx = painter.ctx();
        let chip = |at: egui::Pos2, glyph: char, warn: bool, text: String| {
            egui::Area::new(egui::Id::unique("litor.viewport.pivot_chip"))
                .pivot(egui::Align2::LEFT_BOTTOM)
                .fixed_pos(at + vec2(theme::space::MD, -theme::space::MD))
                .interactable(false)
                .show(ctx, |ui| snap_chip_body(ui, glyph, warn, &text));
        };
        let count = |kind: PivotKind| cp.list.iter().filter(|c| c.kind == kind).count();
        if let Some((at, c)) = hover_at {
            chip(at, lucide::ROTATE_3D, false, tf("{name} · click to turn around it", &[("name", &connector_name(&c))]));
        } else if let (Some((at, _)), Some(blocked)) = (picked_at, &cp.blocked) {
            chip(at, lucide::SHIELD_ALERT, true, blocked.clone());
        } else if let Some(at) = cp.bare {
            chip(at, lucide::ROTATE_3D, false, t("No connector here · turning around the part centre").into());
        } else if let Some((at, c)) = picked_at {
            let text = format!(
                "{}\n{}",
                tf(
                    "{name} of {n} · turns around {axis}",
                    &[("name", &connector_name(&c)), ("n", &count(c.kind)), ("axis", &axis_word(c.axis))],
                ),
                tf("{step} · drag the ring or press R", &[("step", &step_words(c.kind))]),
            );
            chip(at, lucide::ROTATE_3D, false, text);
        }
    }

    /// Which gizmo handles show for the tool in hand.
    pub(super) fn gizmo_handles(&self) -> Handles {
        if self.tab != Tab::Build {
            return Handles::NONE;
        }
        handles_for(self.tool, self.tool_options.axis)
    }

    /// A click under Colour or Delete.
    pub(super) fn tool_click(&mut self, tool: Tool, hit: Option<PartInstanceId>, alt: bool) {
        let Some(inst) = hit.and_then(|id| self.workspace.model().get(id)).cloned() else {
            self.status = t("Nothing there.").into();
            return;
        };
        let name = self.catalog.part(inst.part).name.clone();
        match tool {
            Tool::Paint if alt => {
                self.active_color = inst.color;
                self.colour_held = true;
                self.status = tf("Colour · {name}.", &[("name", &self.catalog.color_name(inst.color))]);
            }
            Tool::Paint => {
                let r = self.workspace.paint_part(&self.catalog, inst.id, self.active_color);
                let colour = self.catalog.color_name(self.active_color).to_owned();
                self.report(r, &tf("Painted {name} {colour}.", &[("name", &name), ("colour", &colour)]));
            }
            Tool::Delete => {
                if self.selection.contains(inst.id) {
                    self.selection.toggle(inst.id);
                }
                let r = self.workspace.remove_part(&self.catalog, inst.id);
                // A segment takes its hose with it, selected or not.
                let model = self.workspace.model();
                self.selection.retain(|id| model.get(id).is_some());
                self.report(r, &tf("Deleted {name}.", &[("name", &name)]));
            }
            _ => {}
        }
    }

    /// Pick: Submodel widens a click to the whole assembly; Pick: Group to
    /// the innermost group the clicked part is in.
    pub(super) fn widen_pick(&mut self, hit: PartInstanceId) {
        match self.tool_options.pick {
            Pick::Submodel if !self.selection.is_empty() => self.grow_selection(SelectBy::Submodel),
            Pick::Group => {
                let model = self.workspace.model();
                let group: Vec<PartInstanceId> = Pick::Group
                    .widen(model, hit)
                    .into_iter()
                    .filter(|id| model.get(*id).is_some_and(|i| !i.hidden))
                    .collect();
                // A shift-click that took the part out takes its group out.
                if self.selection.contains(hit) {
                    self.selection.extend(group);
                } else {
                    let gone: std::collections::HashSet<PartInstanceId> = group.into_iter().collect();
                    self.selection.retain(|id| !gone.contains(&id));
                }
                if self.selection.len() > 1 {
                    self.status = tf("Group — {n} parts selected.", &[("n", &self.selection.len())]);
                }
            }
            _ => {}
        }
    }

    pub(super) fn view_action(&mut self, action: ViewAction) {
        // These two are not about the camera, so the lock does not hold them.
        match action {
            ViewAction::Display(style) => return self.run(super::command::Command::Display(style)),
            ViewAction::SaveImage => return self.run(super::command::Command::SaveViewportImage),
            ViewAction::Level => return self.run(super::command::Command::LevelHorizon),
            ViewAction::Reset | ViewAction::Frame => {}
        }
        if self.camera_locked() {
            self.status = t("The camera is locked — untick Camera lock in Photo to move it.").into();
            return;
        }
        if action == ViewAction::Reset {
            let home = OrbitCamera::default();
            self.camera.set_upright(home.yaw, home.pitch);
            self.camera_glide = None;
        }
        if self.tab.is_photo() {
            self.stage_action(crate::ui::photo::StageAction::Frame);
        } else if action == ViewAction::Frame {
            // The button is F: the selection when there is one.
            self.frame_selection();
        } else {
            self.frame_model();
        }
    }

    /// The one note allowed beside the part being placed.
    pub(super) fn snap_chip(
        &self,
        ctx: &egui::Context,
        frame: Rect,
        view_proj: glam::Mat4,
        placement: Option<litor_build::Placement>,
    ) {
        if self.tab != Tab::Build || self.tool != Tool::Place {
            return;
        }
        let Some(p) = placement else { return };
        let overlap = !p.valid && self.settings.build.collision != Collision::Allow;
        if self.snap_joints == 0 && !overlap {
            return;
        }
        let clip = view_proj * Vec4::new(p.pos.x as f32, p.pos.y as f32, p.pos.z as f32, 1.0);
        if clip.w <= 1e-4 {
            return;
        }
        let ndc = clip.truncate() / clip.w;
        let at = pos2(
            frame.left() + (ndc.x + 1.0) * 0.5 * frame.width(),
            frame.top() + (1.0 - ndc.y) * 0.5 * frame.height(),
        );
        if !frame.contains(at) {
            return;
        }
        let below = self
            .hover
            .and_then(|id| self.workspace.model().get(id))
            .map(|inst| self.catalog.part(inst.part).name.clone());
        let (glyph, warn, text) = if overlap {
            let blocked = self.settings.build.collision == Collision::Prevent;
            let what = if blocked { t("not placed under Prevent") } else { t("it will be counted") };
            (lucide::SHIELD_ALERT, blocked, tf("Overlaps a part · {what}", &[("what", &what)]))
        } else {
            let n = self.snap_joints;
            // A Technic joint says which: what goes into what, and that it
            // slides when it does.
            let technic = self.snap_joint.as_ref().and_then(super::technic::joint_words);
            let text = match (below, n == 1) {
                _ if technic.is_some() => technic.unwrap_or_default(),
                (Some(name), true) => tf("Snaps on {n} connector of {name}", &[("n", &n), ("name", &name)]),
                (Some(name), false) => tf("Snaps on {n} connectors of {name}", &[("n", &n), ("name", &name)]),
                (None, true) => tf("Snaps on {n} connector", &[("n", &n)]),
                (None, false) => tf("Snaps on {n} connectors", &[("n", &n)]),
            };
            (lucide::MAGNET, false, text)
        };
        egui::Area::new(egui::Id::unique("litor.viewport.snap"))
            .pivot(egui::Align2::CENTER_TOP)
            .fixed_pos(at + vec2(0.0, theme::space::XXL * 2.0))
            .interactable(false)
            .show(ctx, |ui| snap_chip_body(ui, glyph, warn, &text));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    use litor_model::{Orientation, Pos};

    fn themed<State>() -> egui_kittest::HarnessBuilder<State> {
        Harness::<State>::builder().with_context_setup(crate::theme::apply)
    }

    #[test]
    fn a_typed_angle_reads_as_a_builder_writes_it() {
        assert_eq!(parse_degrees("45"), Some(45.0));
        assert_eq!(parse_degrees(" -22.5 "), Some(-22.5));
        assert_eq!(parse_degrees("+90\u{b0}"), Some(90.0));
        assert_eq!(parse_degrees("22,5"), Some(22.5));
        assert_eq!(parse_degrees(""), None);
        assert_eq!(parse_degrees("abc"), None);
        assert_eq!(parse_degrees("inf"), None);
    }

    #[test]
    fn every_glyph_here_is_in_the_font() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx);
        let mut output = ctx.run_ui(Default::default(), |_| {});
        output.textures_delta.clear();
        let font = ultima_egui::icon_font(16.0);
        let photo = PHOTO_TOOLS.iter().map(|t| t.0).chain([lucide::LOCK, lucide::LOCK_OPEN]);
        for glyph in TOOLS.iter().map(|t| t.1).chain(GLYPHS).chain(photo) {
            assert!(ctx.fonts_mut(|f| f.has_glyph(&font, glyph)), "U+{:04X} is not in the icon font", glyph as u32);
        }
    }

    #[test]
    fn every_tool_has_its_own_picture_and_key() {
        let glyphs: std::collections::HashSet<char> = TOOLS.iter().map(|t| t.1).chain(GLYPHS).collect();
        assert_eq!(glyphs.len(), TOOLS.len() + GLYPHS.len());
        let keys: std::collections::HashSet<&str> = TOOLS.iter().map(|t| t.3).collect();
        assert_eq!(keys.len(), TOOLS.len());
        // Placing is armed from the browser, not the strip.
        assert!(TOOLS.iter().all(|t| t.0 != Tool::Place));
    }

    #[test]
    fn only_move_and_rotate_carry_a_gizmo() {
        for tool in [Tool::Select, Tool::Paint, Tool::Delete, Tool::Measure, Tool::Place] {
            assert_eq!(handles_for(tool, MoveAxis::Free), Handles::NONE, "{tool:?}");
        }
        assert_eq!(handles_for(Tool::Move, MoveAxis::Free).axes, [true; 3]);
        assert_eq!(handles_for(Tool::Move, MoveAxis::Y).axes, [false, true, false]);
        assert!(!handles_for(Tool::Move, MoveAxis::Free).ring);
        assert!(handles_for(Tool::Rotate, MoveAxis::X).ring);
        assert_eq!(handles_for(Tool::Rotate, MoveAxis::X).axes, [false; 3]);
    }

    #[test]
    fn a_quarter_turn_is_the_lattice_turn_and_stays_on_the_grid() {
        let was = Placement::Grid { pos: Pos::new(40, 0, 20), orient: Orientation::IDENTITY };
        let pivot = Vec3::new(20.0, 0.0, 0.0);
        let got = turned(was, pivot, std::f32::consts::FRAC_PI_2);
        let turn = Orientation::IDENTITY.yaw_cw();
        let rel = glam::IVec3::new(20, 0, 20);
        let spun = turn.apply(rel);
        let want = Placement::Grid { pos: Pos::new(20 + spun.x, spun.y, spun.z), orient: turn };
        assert_eq!(got, want);
        // Back again is where it began.
        assert_eq!(turned(got, pivot, -std::f32::consts::FRAC_PI_2), was);
    }

    #[test]
    fn a_finer_step_leaves_the_grid_and_two_of_them_come_back() {
        let was = Placement::Grid { pos: Pos::new(0, 8, 0), orient: Orientation::IDENTITY };
        let step = TurnStep::Eighth.drag_radians();
        let half = turned(was, Vec3::ZERO, step);
        assert!(half.is_free(), "45° is not a lattice turn");
        let whole = turned(half, Vec3::ZERO, step);
        assert_eq!(whole, Placement::Grid { pos: Pos::new(0, 8, 0), orient: Orientation::IDENTITY.yaw_cw() });
    }

    #[test]
    fn free_turns_finely_on_the_ring_and_by_fifteen_on_the_key() {
        assert!(TurnStep::Free.drag_radians() < TurnStep::Sixteenth.drag_radians());
        assert!((TurnStep::Free.key_radians() - 15f32.to_radians()).abs() < 1e-6);
        assert_eq!(TurnStep::Quarter.key_radians(), TurnStep::Quarter.drag_radians());
    }

    #[test]
    fn a_custom_turn_step_snaps_the_ring_and_turns_the_key_by_itself() {
        let step = TurnStep::custom(7.5);
        assert_eq!(step, TurnStep::Custom(75));
        assert!((step.drag_radians() - 7.5f32.to_radians()).abs() < 1e-6, "the ring snaps to it");
        assert_eq!(step.key_radians(), step.drag_radians(), "R turns by it");
        assert_eq!(step.label(), "7.5°");
        assert_eq!(step.key_label(), "7.5°");
        assert_eq!(TurnStep::custom(0.0), TurnStep::Custom(1), "never below a tenth of a degree");
        assert_eq!(TurnStep::custom(500.0), TurnStep::Custom(1800), "never past a half turn");
        // Twelve 7.5° steps make a quarter turn, back on the lattice.
        let was = Placement::Grid { pos: Pos::new(0, 8, 0), orient: Orientation::IDENTITY };
        let mut p = was;
        for _ in 0..12 {
            p = turned(p, Vec3::ZERO, step.key_radians());
        }
        assert_eq!(p, Placement::Grid { pos: Pos::new(0, 8, 0), orient: Orientation::IDENTITY.yaw_cw() });
    }



    #[test]
    fn the_grid_step_reads_in_studs() {
        assert_eq!(grid_label(1.0), "1 stud");
        assert_eq!(grid_label(2.0), "2 studs");
        assert_eq!(grid_label(0.5), "0.5 stud");
        assert_eq!(grid_label(1.5), "1.5 studs");
        assert_eq!(grid_label(0.05), "0.05 stud");
        assert_eq!(vertical_label(8), "1 plate");
        assert_eq!(vertical_label(24), "1 brick");
        assert_eq!(vertical_label(4), "4 LDU");
    }

    /// Type `text` into the field labelled `name` and press Enter.
    fn type_into<State>(harness: &mut Harness<'_, State>, name: &str, text: &str) {
        harness.get_by_label(name).focus();
        harness.run();
        harness.get_by_label(name).type_text(text);
        harness.run();
        harness.key_press(egui::Key::Enter);
        harness.run();
    }

    #[test]
    fn a_custom_grid_step_is_typed_in_the_menu_and_presets_stay_one_click() {
        struct State {
            opts: ToolOptions,
            build: BuildSettings,
        }
        let mut harness = themed().build_ui_state(
            |ui, s: &mut State| {
                option_bar(ui, &Bar::Move, &mut s.opts, &mut s.build);
            },
            State { opts: ToolOptions::default(), build: BuildSettings::default() },
        );
        harness.run();
        harness.get_by_label("1 stud").click();
        harness.run();
        type_into(&mut harness, "Width", "1.5");
        assert_eq!(harness.state().build.across_ldu(), 30, "a stud and a half");
        assert_eq!(harness.state().build.custom_grid_studs, Some(1.5), "remembered");
        // Up and down, in LDU.
        type_into(&mut harness, "Height", "4");
        assert_eq!(harness.state().build.vertical_ldu(), 4);
        // A preset is still one click, and the custom step is kept.
        harness.get_by_label("2 studs").click();
        harness.run();
        assert_eq!(harness.state().build.across_ldu(), 40);
        assert_eq!(harness.state().build.custom_grid_studs, Some(1.5));
    }

    #[test]
    fn a_custom_turn_step_is_typed_in_the_bar_and_remembered() {
        struct State {
            opts: ToolOptions,
            build: BuildSettings,
        }
        let mut harness = themed().build_ui_state(
            |ui, s: &mut State| {
                option_bar(ui, &Bar::Rotate { part: true }, &mut s.opts, &mut s.build);
            },
            State { opts: ToolOptions::default(), build: BuildSettings::default() },
        );
        harness.run();
        harness.get_by_label("Custom…").click();
        harness.run();
        type_into(&mut harness, "Custom step", "7.5");
        assert_eq!(harness.state().opts.step, TurnStep::Custom(75));
        assert_eq!(harness.state().build.custom_turn_degrees, Some(7.5), "kept in settings");
        // A preset is one click; the custom segment now names its angle and
        // is one click back.
        harness.get_by_label("45°").click();
        harness.run();
        assert_eq!(harness.state().opts.step, TurnStep::Eighth);
        harness.get_by_label("7.5°").click();
        harness.run();
        assert_eq!(harness.state().opts.step, TurnStep::Custom(75));
    }

    #[test]
    fn a_bar_keeps_twelve_beside_words_and_four_beside_a_control() {
        let (text, control) = (theme::space::XL, theme::space::XS);
        assert_eq!(Bar::Placing { name: "Brick 2 x 4" }.margins(), (text, text));
        assert_eq!(Bar::Select.margins(), (text, control));
        assert_eq!(Bar::Rotate { part: true }.margins(), (text, control));
        assert_eq!(Bar::Move.margins(), (control, control));
        assert_eq!(Bar::Delete.margins(), (text, text));
    }

    #[test]
    fn the_strip_has_six_tools_and_three_toggles_by_name() {
        let mut harness = themed().build_ui_state(
            |ui, build: &mut BuildSettings| {
                tool_strip(ui, Tool::Select, build);
            },
            BuildSettings::default(),
        );
        harness.run();
        for name in ["Select", "Move", "Rotate", "Colour", "Delete", "Measure", "Snap", "Connect", "Collision"] {
            assert!(harness.query_by_label(name).is_some(), "{name} is missing");
        }
        // Snap is a toggle: clicking it turns it off.
        assert!(harness.state().snap);
        harness.get_by_label("Snap").click();
        harness.run();
        assert!(!harness.state().snap);
    }

    #[test]
    fn photos_strip_has_camera_on_the_rest_greyed_and_a_lock() {
        let mut harness = themed().build_ui_state(
            |ui, locked: &mut bool| {
                photo_strip(ui, locked, &crate::mouse::Preset::Litor.scheme());
            },
            false,
        );
        harness.run();
        for name in ["Select", "Camera", "Light", "Arrange", "Camera lock"] {
            assert!(harness.query_by_label(name).is_some(), "{name} is missing");
        }
        for (_, name, blocked) in PHOTO_TOOLS {
            let disabled = egui_kittest::kittest::NodeT::accesskit_node(&harness.get_by_label(name)).is_disabled();
            assert_eq!(disabled, blocked.is_some(), "{name}");
        }
        harness.get_by_label("Camera lock").click();
        harness.run();
        assert!(harness.state());
    }

    #[test]
    fn collision_offers_prevent_warn_and_allow() {
        let mut harness = themed().build_ui_state(
            |ui, build: &mut BuildSettings| {
                tool_strip(ui, Tool::Select, build);
            },
            BuildSettings::default(),
        );
        harness.run();
        harness.get_by_label("Collision").click();
        harness.run();
        for name in ["Prevent", "Warn", "Allow"] {
            assert!(harness.query_by_label(name).is_some(), "{name} is missing from the menu");
        }
        harness.get_by_label("Warn").click();
        harness.run();
        assert_eq!(harness.state().collision, Collision::Warn);
    }

    #[test]
    fn the_bar_never_names_its_own_tool() {
        struct State {
            opts: ToolOptions,
            build: BuildSettings,
        }
        for (bar, tool, wants) in [
            (Bar::Move, "Move", &["Free", "X", "Y", "Z", "Step", "1 stud"][..]),
            (Bar::Rotate { part: true }, "Rotate", &["Pivot", "Connector", "Part centre", "Selection", "Step", "90°", "22.5°"][..]),
            (Bar::Select, "Select", &["Pick", "Part", "Group", "Submodel"][..]),
        ] {
            let harness = themed().build_ui_state(
                move |ui, s: &mut State| {
                    option_bar(ui, &bar, &mut s.opts, &mut s.build);
                },
                State { opts: ToolOptions::default(), build: BuildSettings::default() },
            );
            for want in wants {
                assert!(harness.query_by_label(want).is_some(), "{tool}: {want} is missing");
            }
            assert!(harness.query_by_label(tool).is_none(), "the {tool} bar repeats its name");
        }
    }

    #[test]
    fn choosing_an_axis_and_a_step_sets_them() {
        struct State {
            opts: ToolOptions,
            build: BuildSettings,
        }
        let mut harness = themed().build_ui_state(
            |ui, s: &mut State| {
                option_bar(ui, &Bar::Move, &mut s.opts, &mut s.build);
            },
            State { opts: ToolOptions::default(), build: BuildSettings::default() },
        );
        harness.run();
        harness.get_by_label("Z").click();
        harness.run();
        assert_eq!(harness.state().opts.axis, MoveAxis::Z);
        harness.get_by_label("1 stud").click();
        harness.run();
        harness.get_by_label("2 studs").click();
        harness.run();
        assert_eq!(harness.state().build.grid_studs, 2.0);
    }

    #[test]
    fn pick_group_can_be_chosen_and_widens_a_click_to_the_innermost_group() {
        struct State {
            opts: ToolOptions,
            build: BuildSettings,
        }
        let mut harness = themed().build_ui_state(
            |ui, s: &mut State| {
                option_bar(ui, &Bar::Select, &mut s.opts, &mut s.build);
            },
            State { opts: ToolOptions::default(), build: BuildSettings::default() },
        );
        harness.run();
        harness.get_by_label("Group").click();
        harness.run();
        assert_eq!(harness.state().opts.pick, Pick::Group);

        let mut model = litor_model::Model::new();
        let ids: Vec<PartInstanceId> = (0..4)
            .map(|x| {
                let id = model.allocate_id();
                model.insert(litor_model::PartInstance::on_grid(
                    id,
                    litor_model::PartId(0),
                    4,
                    Pos::new(x * 40, 0, 0),
                    Orientation::IDENTITY,
                    litor_model::StepId::FIRST,
                ));
                id
            })
            .collect();
        let arm = model.create_group("Arm", &ids[..3]).unwrap();
        let hand = model.create_group("Hand", &ids[..1]).unwrap();
        assert_eq!(model.group(hand).unwrap().parent, Some(arm));
        assert_eq!(Pick::Group.widen(&model, ids[1]), vec![ids[1], ids[2], ids[0]], "the whole arm, hand and all");
        assert_eq!(Pick::Group.widen(&model, ids[0]), vec![ids[0]], "the hand is the innermost");
        assert_eq!(Pick::Group.widen(&model, ids[3]), vec![ids[3]], "a part in no group is itself");
        assert_eq!(Pick::Part.widen(&model, ids[1]), vec![ids[1]]);
    }

    #[test]
    fn a_greyed_choice_cannot_be_chosen() {
        struct State {
            opts: ToolOptions,
            build: BuildSettings,
        }
        // Nothing selected: Connector has no part to read connectors from.
        let mut harness = themed().build_ui_state(
            |ui, s: &mut State| {
                option_bar(ui, &Bar::Rotate { part: false }, &mut s.opts, &mut s.build);
            },
            State { opts: ToolOptions::default(), build: BuildSettings::default() },
        );
        harness.run();
        harness.get_by_label("Connector").click();
        harness.run();
        assert_eq!(harness.state().opts.pivot, Pivot::Selection, "no part, no connectors");
        harness.get_by_label("Part centre").click();
        harness.run();
        assert_eq!(harness.state().opts.pivot, Pivot::PartCentre);
    }

    #[test]
    fn with_a_part_selected_connector_can_be_chosen() {
        struct State {
            opts: ToolOptions,
            build: BuildSettings,
        }
        let mut harness = themed().build_ui_state(
            |ui, s: &mut State| {
                option_bar(ui, &Bar::Rotate { part: true }, &mut s.opts, &mut s.build);
            },
            State { opts: ToolOptions::default(), build: BuildSettings::default() },
        );
        harness.run();
        harness.get_by_label("Connector").click();
        harness.run();
        assert_eq!(harness.state().opts.pivot, Pivot::Connector);
        assert_eq!(Pivot::Connector.blocked(true), None);
        assert!(Pivot::Connector.blocked(false).is_some());
    }

    #[test]
    fn the_ring_basis_is_the_old_reading_about_y_and_right_handed_about_any_axis() {
        let (u, v) = ring_basis(Vec3::Y);
        assert!(u.abs_diff_eq(Vec3::Z, 1e-6) && v.abs_diff_eq(Vec3::X, 1e-6), "{u:?} {v:?}");
        for axis in [Vec3::X, Vec3::Z, Vec3::new(1.0, 1.0, 0.0).normalize(), Vec3::NEG_Y] {
            let (u, v) = ring_basis(axis);
            assert!(u.dot(axis).abs() < 1e-5 && v.dot(axis).abs() < 1e-5 && u.dot(v).abs() < 1e-5);
            assert!(u.cross(v).abs_diff_eq(axis, 1e-5), "{axis:?}");
        }
    }

    #[test]
    fn a_free_connector_follows_the_cursor_and_snaps_with_shift() {
        let pin = ConnectorTurn { at: Vec3::ZERO, axis: Vec3::X, kind: PivotKind::Pin, step: TurnStep::Free };
        let deg = |d: f32| d.to_radians();
        assert_eq!(pin.units(deg(7.2), false), 7, "a degree at a time");
        assert_eq!(pin.units(deg(22.0), true), 15, "Shift: one 15° step, in degrees");
        // On another step, a pin turns by that step: it holds any angle.
        let eighths = ConnectorTurn { step: TurnStep::Eighth, ..pin };
        assert_eq!(eighths.units(deg(50.0), false), 1, "one 45° step");
        assert_eq!(degrees(eighths.unit()), "45°");
        assert_eq!(degrees(eighths.key()), "45°", "R turns by it too");
        let custom = ConnectorTurn { step: TurnStep::custom(7.5), ..pin };
        assert_eq!(custom.units(deg(16.0), false), 2);
        let click = ConnectorTurn { at: Vec3::ZERO, axis: Vec3::X, kind: PivotKind::ClickHinge, step: TurnStep::Eighth };
        assert_eq!(click.units(deg(50.0), false), 2, "two clicks");
        assert_eq!(click.units(deg(50.0), true), 2, "Shift does not unclick a click hinge");
        assert_eq!(degrees(click.unit() * 2.0), "45°");
        assert_eq!(degrees(click.unit()), "22.5°");
    }

    #[test]
    fn the_connector_chips_keep_to_the_glyph_set() {
        let allowed = |s: &str| s.chars().all(|c| c.is_ascii() || "·×°—…".contains(c));
        for kind in PivotKind::ALL {
            assert!(allowed(&step_words(kind)), "{kind:?}");
            assert!(allowed(kind.label()), "{kind:?}");
        }
        assert!(allowed("No connector here · turning around the part centre"));
        assert!(allowed(Pivot::Connector.blocked(false).unwrap()));
    }

    #[test]
    fn the_view_controls_are_the_camera_how_the_parts_are_drawn_and_a_picture() {
        let state = ViewState { locked: false, rolled: false, display: DisplayStyle::Shaded, display_blocked: None, image_blocked: None };
        let mut harness = themed().build_ui_state(
            move |ui, got: &mut Option<ViewAction>| {
                if let Some(a) = view_controls(ui, &state) {
                    *got = Some(a);
                }
            },
            None,
        );
        harness.run();
        harness.get_by_label("Frame").click();
        harness.run();
        assert_eq!(*harness.state(), Some(ViewAction::Frame));
        for gone in ["Zoom in", "Zoom out", "+", "-", "Perspective", "Orthographic"] {
            assert!(harness.query_by_label(gone).is_none(), "{gone} is back on the viewport");
        }
        // The picture is one click.
        *harness.state_mut() = None;
        harness.get_by_label("Save viewport image").click();
        harness.run();
        assert_eq!(*harness.state(), Some(ViewAction::SaveImage));
        // And the display style is one of four in a popup.
        *harness.state_mut() = None;
        harness.get_by_label("Display").click();
        harness.run();
        for style in DisplayStyle::ALL {
            assert!(harness.query_by_label(style.label()).is_some(), "{} is not in the popup", style.label());
        }
        harness.get_by_label("Wireframe").click();
        harness.run();
        assert_eq!(*harness.state(), Some(ViewAction::Display(DisplayStyle::Wireframe)));
    }

    #[test]
    fn level_the_horizon_is_offered_only_to_a_rolled_view() {
        let draw = |rolled: bool| {
            let state = ViewState { locked: false, rolled, display: DisplayStyle::Shaded, display_blocked: None, image_blocked: None };
            let mut harness = themed().build_ui_state(
                move |ui, got: &mut Option<ViewAction>| {
                    if let Some(a) = view_controls(ui, &state) {
                        *got = Some(a);
                    }
                },
                None,
            );
            harness.run();
            harness
        };
        assert!(draw(false).query_by_label("Level the horizon").is_none());
        let mut harness = draw(true);
        harness.get_by_label("Level the horizon").click();
        harness.run();
        assert_eq!(*harness.state(), Some(ViewAction::Level));
    }

    #[test]
    fn a_display_style_that_cannot_be_chosen_says_why_and_does_nothing() {
        let state = ViewState {
            locked: false,
            rolled: false,
            display: DisplayStyle::Shaded,
            display_blocked: Some("PHOTO always draws the photograph shaded"),
            image_blocked: Some("The model has no parts yet"),
        };
        let mut harness = themed().build_ui_state(
            move |ui, got: &mut Option<ViewAction>| {
                if let Some(a) = view_controls(ui, &state) {
                    *got = Some(a);
                }
            },
            None,
        );
        harness.run();
        harness.get_by_label("Display").click();
        harness.get_by_label("Save viewport image").click();
        harness.run();
        assert_eq!(*harness.state(), None);
        assert!(harness.query_by_label("Wireframe").is_none(), "no popup opens");
    }
}
