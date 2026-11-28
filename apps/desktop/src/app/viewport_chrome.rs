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
use litor_build::select::SelectBy;
use litor_model::{PartInstanceId, Placement, Transform};
use ultima_egui::icons as lucide;

use super::{LitorApp, Tab, Tool};
use crate::camera::OrbitCamera;
use crate::settings::{Build as BuildSettings, Collision};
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
            Self::Free => "Free",
            Self::X => "X",
            Self::Y => "Y",
            Self::Z => "Z",
        }
    }
}

/// What Rotate turns about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Pivot {
    /// A connector of the part. Not offered yet: nothing in the engine hands
    /// the viewport a connector to turn about, so it stays greyed with the
    /// reason rather than quietly doing what Part centre does.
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
            Self::Connector => "Connector",
            Self::PartCentre => "Part centre",
            Self::Selection => "Selection",
        }
    }

    /// Why it cannot be chosen, when it cannot.
    fn blocked(self) -> Option<&'static str> {
        match self {
            Self::Connector => Some("Turning about a connector is not wired up yet · use Part centre"),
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
}

impl TurnStep {
    pub const ALL: [Self; 4] = [Self::Quarter, Self::Eighth, Self::Sixteenth, Self::Free];

    pub fn label(self) -> &'static str {
        match self {
            Self::Quarter => "90°",
            Self::Eighth => "45°",
            Self::Sixteenth => "22.5°",
            Self::Free => "Free",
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
        }
    }

    /// The turn one press of R makes.
    pub fn key_radians(self) -> f32 {
        match self {
            Self::Free => 15f32.to_radians(),
            other => other.drag_radians(),
        }
    }

    fn key_label(self) -> &'static str {
        match self {
            Self::Free => "15°",
            other => other.label(),
        }
    }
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
            Self::Part => "Part",
            Self::Group => "Group",
            Self::Submodel => "Submodel",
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
}

/// The horizontal steps a builder can choose, in studs.
const GRID_STEPS: [f32; 6] = [0.25, 0.5, 1.0, 2.0, 4.0, 8.0];

fn grid_label(studs: f32) -> String {
    let unit = if (studs - 1.0).abs() < 1e-3 || studs < 1.0 { "stud" } else { "studs" };
    if studs.fract() == 0.0 { format!("{studs:.0} {unit}") } else { format!("{studs} {unit}") }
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
    // Which way yaw_cw goes, asked of the lattice rather than assumed.
    let cw = litor_model::Orientation::IDENTITY.yaw_cw().apply_f32(Vec3::X);
    let sign = if cw.z < 0.0 { 1.0 } else { -1.0 };
    let r = glam::Mat3::from_rotation_y(sign * angle);
    let t = was.transform();
    let mut out = Transform::IDENTITY;
    for k in 0..3 {
        out.cols[k] = (r * Vec3::from(t.cols[k])).to_array();
    }
    out.cols[3] = (pivot + r * (t.translation() - pivot)).to_array();
    Placement::from_transform(out)
}

// ---------------------------------------------------------------------------
// drawing
// ---------------------------------------------------------------------------

/// The frame of the tool strip and the view controls: panel grey, a
/// hairline, radius 10 with 4 of padding around 6-radius buttons.
fn strip_frame() -> egui::Frame {
    egui::Frame::NONE
        .fill(theme::PANEL)
        .stroke(Stroke::new(1.0, theme::HAIRLINE))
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
        (true, true) => Some(theme::PRESSED),
        (true, false) => Some(theme::SELECTED),
        (false, true) => Some(theme::HOVER),
        (false, false) => None,
    };
    if let Some(fill) = fill {
        ui.painter().rect_filled(rect, theme::radius::ITEM, fill);
    }
    let ink = match (enabled, on || hot) {
        (false, _) => theme::INK_MUTED.gamma_multiply(0.5),
        (true, true) => theme::INK,
        (true, false) => theme::INK_MUTED,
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
    ui.painter().rect_filled(rect.shrink2(vec2(theme::space::XS, 0.0)), 0, theme::HAIRLINE);
}

/// The tools, in strip order: the tool, its icon, its name and its key.
pub(super) const TOOLS: [(Tool, char, &str, &str); 5] = [
    (Tool::Select, lucide::MOUSE_POINTER_2, "Select", "V"),
    (Tool::Move, lucide::MOVE_3D, "Move", "G"),
    (Tool::Rotate, lucide::ROTATE_3D, "Rotate", "R"),
    (Tool::Paint, lucide::PAINT_BUCKET, "Colour", "C"),
    (Tool::Delete, lucide::TRASH_2, "Delete", "Del"),
];

/// The other glyphs this file draws, for the font test.
#[cfg(test)]
const GLYPHS: [char; 7] = [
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
        Collision::Prevent => "Prevent",
        Collision::Warn => "Warn",
        Collision::Allow => "Allow",
    }
}

fn collision_says(c: Collision) -> &'static str {
    match c {
        Collision::Prevent => "A part that would overlap is not placed",
        Collision::Warn => "Place it, mark the overlap and count it",
        Collision::Allow => "Place it; overlaps are not checked",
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
                let tip = format!("{name} · {key}");
                if tool_button(ui, glyph, name, &tip, active == tool, true).clicked() {
                    picked = Some(tool);
                }
            }
            strip_divider(ui);

            let snap_tip = if build.snap {
                "Snap · on · parts seat on connectors"
            } else {
                "Snap · off · parts drop on the grid"
            };
            if tool_button(ui, lucide::MAGNET, "Snap", snap_tip, build.snap, true).clicked() {
                build.snap = !build.snap;
            }
            let connect_tip = if build.rotate_to_connector {
                "Connect · on · a part turns itself to meet a connector"
            } else {
                "Connect · off · a part keeps the turn you gave it"
            };
            if tool_button(ui, lucide::LINK, "Connect", connect_tip, build.rotate_to_connector, true)
                .clicked()
            {
                build.rotate_to_connector = !build.rotate_to_connector;
            }
            let collision_tip = format!("Collision · {}", collision_name(build.collision));
            let checks = build.collision != Collision::Allow;
            let button = tool_button(ui, lucide::SHIELD_ALERT, "Collision", &collision_tip, checks, true);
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

/// One choice in the Collision menu: its name, what it means under it, and a
/// check on the current one.
fn collision_row(ui: &mut Ui, option: Collision, on: bool) -> egui::Response {
    let width = ui.available_width().max(220.0);
    let (rect, response) = ui.allocate_exact_size(vec2(width, 44.0), Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::MenuItemRadio, true, on, collision_name(option))
    });
    if response.hovered() || on {
        ui.painter().rect_filled(rect, theme::radius::ITEM, ultima_egui::hover_fill(ui));
    }
    let inner = rect.shrink2(vec2(theme::space::MD, theme::space::SM));
    let painter = ui.painter();
    painter.text(
        inner.left_top(),
        egui::Align2::LEFT_TOP,
        collision_name(option),
        egui::FontId::proportional(theme::text::BODY),
        theme::INK,
    );
    painter.text(
        inner.left_bottom(),
        egui::Align2::LEFT_BOTTOM,
        collision_says(option),
        egui::FontId::proportional(theme::text::LABEL),
        theme::INK_MUTED,
    );
    if on {
        painter.text(
            pos2(inner.right() - theme::metric::ICON / 2.0, inner.center().y),
            egui::Align2::CENTER_CENTER,
            lucide::CHECK,
            ultima_egui::icon_font(theme::metric::ICON),
            theme::INK,
        );
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// What the view controls were asked to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ViewAction {
    Reset,
    Frame,
}

/// Top-right: reset the view, frame the model. `locked` is Photo's camera
/// lock, which greys both with the reason.
pub(super) fn view_controls(ui: &mut Ui, locked: bool) -> Option<ViewAction> {
    let mut action = None;
    strip_frame().show(ui, |ui| {
        ui.spacing_mut().item_spacing = vec2(theme::space::XXS, theme::space::XXS);
        ui.vertical(|ui| {
            let (reset_tip, frame_tip) = if locked {
                ("The camera is locked · unlock it in Camera", "The camera is locked · unlock it in Camera")
            } else {
                ("Reset view · back to the starting angle, framed", "Frame · F")
            };
            if tool_button(ui, lucide::BOX, "Reset view", reset_tip, false, !locked).clicked() {
                action = Some(ViewAction::Reset);
            }
            if tool_button(ui, lucide::SCAN, "Frame", frame_tip, false, !locked).clicked() {
                action = Some(ViewAction::Frame);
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
    const PAD: f32 = theme::space::XXS;
    let font = egui::FontId::proportional(theme::text::BODY);
    let galleys: Vec<_> = items
        .iter()
        .map(|s| ui.painter().layout_no_wrap(s.label.to_owned(), font.clone(), theme::INK))
        .collect();
    let widths: Vec<f32> = galleys.iter().map(|g| g.size().x + 2.0 * theme::space::MD).collect();
    let inner_w: f32 = widths.iter().sum();
    let size = vec2(inner_w + 2.0 * PAD, theme::metric::SEGMENT + 2.0 * PAD);
    let (track, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_filled(track, theme::radius::FIELD, theme::CANVAS);

    let mut clicked = None;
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
            ui.painter().rect_filled(rect, theme::radius::ITEM, if hot { theme::PRESSED } else { theme::SELECTED });
        } else if hot {
            ui.painter().rect_filled(rect, theme::radius::ITEM, theme::HOVER);
        }
        let ink = if !enabled {
            theme::INK_MUTED.gamma_multiply(0.5)
        } else if item.on || hot {
            theme::INK
        } else {
            theme::INK_MUTED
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
    }
    clicked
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
    ui.label(RichText::new(text).size(theme::text::BODY).color(theme::INK_MUTED));
}

/// The grid step, as a select inside a track: "1 stud" and a chevron.
fn grid_select(ui: &mut Ui, build: &mut BuildSettings) -> bool {
    const PAD: f32 = theme::space::XXS;
    let mut changed = false;
    let text = grid_label(build.grid_studs);
    let font = egui::FontId::proportional(theme::text::BODY);
    let galley = ui.painter().layout_no_wrap(text.clone(), font, theme::INK);
    let item_w = theme::space::MD + galley.size().x + theme::space::XS + theme::metric::ICON_SM + theme::space::SM;
    let (track, _) = ui.allocate_exact_size(vec2(item_w + 2.0 * PAD, theme::metric::SEGMENT + 2.0 * PAD), Sense::hover());
    ui.painter().rect_filled(track, theme::radius::FIELD, theme::CANVAS);
    let rect = track.shrink(PAD);
    let response = ui.interact(rect, ui.scope_id().with("litor.grid_step"), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, &text));
    let fill = if response.hovered() { theme::PRESSED } else { theme::SELECTED };
    ui.painter().rect_filled(rect, theme::radius::ITEM, fill);
    let text_at = pos2(rect.left() + theme::space::MD, rect.center().y - galley.size().y / 2.0);
    ui.painter().galley(text_at, galley, theme::INK);
    ui.painter().text(
        pos2(rect.right() - theme::space::SM - theme::metric::ICON_SM / 2.0, rect.center().y),
        egui::Align2::CENTER_CENTER,
        lucide::CHEVRON_DOWN,
        ultima_egui::icon_font(theme::metric::ICON_SM),
        theme::INK_MUTED,
    );
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    ultima_egui::tooltip(&response, "How far a drag or an arrow key moves");
    egui::Popup::menu(&response)
        .gap(theme::space::XS)
        .frame(ultima_egui::popup_frame(ui.ctx()))
        .width(140.0)
        .show(|ui| {
            for step in GRID_STEPS {
                let on = (build.grid_studs - step).abs() < 1e-3;
                if ui.add(ultima_egui::MenuItem::new(grid_label(step)).selected(on)).clicked() {
                    build.grid_studs = step;
                    changed = true;
                    ui.close();
                }
            }
        });
    changed
}

/// What the option bar shows. One per tool that has something to set.
pub(super) enum Bar<'a> {
    /// A part from the browser, following the cursor.
    Placing { name: &'a str },
    Select,
    Move,
    Rotate,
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
            Self::Select | Self::Rotate => (text, control),
            Self::Move => (control, control),
        }
    }
}

/// The option bar. Returns whether a setting in it changed.
pub(super) fn option_bar(ui: &mut Ui, bar: &Bar<'_>, opts: &mut ToolOptions, build: &mut BuildSettings) -> bool {
    let (left, right) = bar.margins();
    let mut changed = false;
    egui::Frame::NONE
        .fill(theme::PANEL)
        .stroke(Stroke::new(1.0, theme::HAIRLINE))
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
                        ui.label(RichText::new(format!("Placing {name}")).size(theme::text::BODY).color(theme::INK));
                        bar_label(ui, "· R rotates · Esc stops");
                    }
                    Bar::Select => {
                        bar_label(ui, "Pick");
                        changed |= choose(ui, "pick", &mut opts.pick, &Pick::ALL, Pick::label, |_| None);
                    }
                    Bar::Move => {
                        changed |= choose(ui, "axis", &mut opts.axis, &MoveAxis::ALL, MoveAxis::label, |_| None);
                        bar_label(ui, "Step");
                        changed |= grid_select(ui, build);
                    }
                    Bar::Rotate => {
                        bar_label(ui, "Pivot");
                        changed |= choose(ui, "pivot", &mut opts.pivot, &Pivot::ALL, Pivot::label, Pivot::blocked);
                        bar_label(ui, "Step");
                        changed |= choose(ui, "step", &mut opts.step, &TurnStep::ALL, TurnStep::label, |_| None);
                    }
                    Bar::Colour { swatch, name } => {
                        let side = theme::metric::ICON;
                        let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(side), Sense::hover());
                        ui.painter().rect_filled(rect, theme::radius::SWATCH, *swatch);
                        ui.painter().rect_stroke(
                            rect,
                            theme::radius::SWATCH,
                            Stroke::new(1.0, theme::ACCENT),
                            StrokeKind::Outside,
                        );
                        ui.label(RichText::new(*name).size(theme::text::BODY).color(theme::INK));
                        bar_label(ui, "Click parts to paint · Alt-click picks a colour");
                    }
                    Bar::Delete => {
                        bar_label(ui, "Click a part to delete it · Esc stops");
                    }
                }
            });
        });
    changed
}

/// Photo's bar: the guides over the frame, and whether the camera may move.
/// Returns (guides changed, lock changed).
pub(super) fn photo_bar(ui: &mut Ui, guides: &mut litor_photo::Guides, locked: &mut bool) -> (bool, bool) {
    let mut guides_changed = false;
    let mut lock_changed = false;
    egui::Frame::NONE
        .fill(theme::PANEL)
        .stroke(Stroke::new(1.0, theme::HAIRLINE))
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
                bar_label(ui, "Guides");
                let items = [
                    Segment { label: "Thirds", on: guides.thirds, blocked: None },
                    Segment { label: "Centre", on: guides.centre, blocked: None },
                    Segment { label: "Safe area", on: guides.safe_area, blocked: None },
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
                bar_label(ui, "Camera");
                let items = [
                    Segment { label: "Free", on: !*locked, blocked: None },
                    Segment { label: "Locked", on: *locked, blocked: None },
                ];
                if let Some(i) = segment_track(ui, "camera", &items) {
                    let want = i == 1;
                    if want != *locked {
                        *locked = want;
                        lock_changed = true;
                    }
                }
            });
        });
    (guides_changed, lock_changed)
}

/// The note beside a part being placed: where it will seat, or that it will
/// not fit. Grey, like the rest of the chrome; the warning colour only when
/// the click will be refused.
fn snap_chip_body(ui: &mut Ui, glyph: char, warn: bool, text: &str) {
    egui::Frame::NONE
        .fill(theme::PANEL)
        .stroke(Stroke::new(1.0, theme::HAIRLINE))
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
                    if warn { theme::WARN } else { theme::INK_MUTED },
                );
                ui.label(RichText::new(text).size(theme::text::LABEL).color(theme::INK));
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
                self.build_option_bar(ctx, viewport);
            }
            self.step_chip(ctx, viewport);
        }
        if self.tab.is_photo() {
            let mut changed = (false, false);
            egui::Area::new(egui::Id::unique("litor.viewport.photo"))
                .pivot(egui::Align2::CENTER_TOP)
                .fixed_pos(viewport.center_top() + vec2(0.0, inset))
                .show(ctx, |ui| {
                    changed = photo_bar(ui, &mut self.scene.guides, &mut self.stage.camera_locked);
                });
            if changed.1 {
                self.stage_changed();
            }
        }
        let locked = self.camera_locked();
        let mut action = None;
        egui::Area::new(egui::Id::unique("litor.viewport.view"))
            .pivot(egui::Align2::RIGHT_TOP)
            .fixed_pos(viewport.right_top() + vec2(-inset, inset))
            .show(ctx, |ui| action = view_controls(ui, locked));
        if let Some(action) = action {
            self.view_action(action);
        }
    }

    fn build_option_bar(&mut self, ctx: &egui::Context, viewport: Rect) {
        let placing_name;
        let colour_name;
        let bar = match self.tool {
            Tool::Place => {
                placing_name = self.catalog.part(self.active_part).name.clone();
                Bar::Placing { name: &placing_name }
            }
            Tool::Select => Bar::Select,
            Tool::Move => Bar::Move,
            Tool::Rotate => Bar::Rotate,
            Tool::Paint => {
                let c = self.catalog.color(self.active_color);
                colour_name = self.catalog.color_name(self.active_color).to_owned();
                let [r, g, b] = c.rgb;
                Bar::Colour { swatch: Color32::from_rgb(r, g, b), name: &colour_name }
            }
            Tool::Delete => Bar::Delete,
        };
        let opts = &mut self.tool_options;
        let build = &mut self.settings.build;
        egui::Area::new(egui::Id::unique("litor.viewport.options"))
            .pivot(egui::Align2::CENTER_TOP)
            .fixed_pos(viewport.center_top() + vec2(0.0, theme::space::XL))
            .show(ctx, |ui| option_bar(ui, &bar, opts, build));
    }

    /// Pick up a tool from the strip or its key.
    pub(super) fn set_tool(&mut self, tool: Tool) {
        if self.tool == Tool::Place && tool != Tool::Place {
            self.status = "Stopped placing.".into();
        }
        self.tool = tool;
        if tool != Tool::Place {
            self.status = tool.hint().into();
        }
        // A drag in flight belongs to the tool it started under.
        self.gizmo_hover = None;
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
        let Some(pivot) = self.turn_pivot() else {
            self.status = "Select the parts to turn first.".into();
            return;
        };
        // Whole LDU, as the gizmo's own drag pivot is, so a quarter turn
        // lands back on the grid.
        let pivot = pivot.round();
        let step = self.tool_options.step;
        let angle = if back { -step.key_radians() } else { step.key_radians() };
        let model = self.workspace.model();
        let moves: Vec<(PartInstanceId, Placement)> = self
            .selection
            .iter()
            .filter_map(|id| model.get(id).map(|i| (id, turned(i.placement, pivot, angle))))
            .collect();
        let n = moves.len();
        let r = self.workspace.transform_many(&self.catalog, &moves);
        let way = if back { "back " } else { "" };
        self.report(r, &format!("Turned {n} part(s) {way}by {}.", step.key_label()));
    }

    /// What Rotate turns about, as the option bar says. `None` with nothing
    /// selected.
    pub(super) fn turn_pivot(&self) -> Option<Vec3> {
        let centre = |aabb: litor_model::Aabb| (Vec3::from(aabb.min) + Vec3::from(aabb.max)) * 0.5;
        match self.tool_options.pivot {
            Pivot::Selection => self.selection_bounds().map(centre),
            // Connector is greyed in the bar; a stored one turns about the
            // part, the nearest honest thing.
            Pivot::PartCentre | Pivot::Connector => {
                let model = self.workspace.model();
                let inst = self.selection.primary().and_then(|id| model.get(id))?;
                Some(centre(inst.aabb(self.catalog.size(inst.part).extent())))
            }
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
            self.status = "Nothing there.".into();
            return;
        };
        let name = self.catalog.part(inst.part).name.clone();
        match tool {
            Tool::Paint if alt => {
                self.active_color = inst.color;
                self.status = format!("Colour · {}.", self.catalog.color_name(inst.color));
            }
            Tool::Paint => {
                let r = self.workspace.paint_part(&self.catalog, inst.id, self.active_color);
                let colour = self.catalog.color_name(self.active_color).to_owned();
                self.report(r, &format!("Painted {name} {colour}."));
            }
            Tool::Delete => {
                if self.selection.contains(inst.id) {
                    self.selection.toggle(inst.id);
                }
                let r = self.workspace.remove_part(&self.catalog, inst.id);
                self.report(r, &format!("Deleted {name}."));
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
                    self.status = format!("Group — {} parts selected.", self.selection.len());
                }
            }
            _ => {}
        }
    }

    fn view_action(&mut self, action: ViewAction) {
        if self.camera_locked() {
            self.status = "The camera is locked — untick Camera lock in Photo to move it.".into();
            return;
        }
        if action == ViewAction::Reset {
            let home = OrbitCamera::default();
            self.camera.yaw = home.yaw;
            self.camera.pitch = home.pitch;
        }
        if self.tab.is_photo() {
            self.stage_action(crate::ui::photo::StageAction::Frame);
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
            let what = if blocked { "not placed under Prevent" } else { "it will be counted" };
            (lucide::SHIELD_ALERT, blocked, format!("Overlaps a part · {what}"))
        } else {
            let n = self.snap_joints;
            let noun = if n == 1 { "connector" } else { "connectors" };
            let text = match below {
                Some(name) => format!("Snaps on {n} {noun} of {name}"),
                None => format!("Snaps on {n} {noun}"),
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
    fn every_glyph_here_is_in_the_font() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx);
        let mut output = ctx.run_ui(Default::default(), |_| {});
        output.textures_delta.clear();
        let font = ultima_egui::icon_font(16.0);
        for glyph in TOOLS.iter().map(|t| t.1).chain(GLYPHS) {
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
        for tool in [Tool::Select, Tool::Paint, Tool::Delete, Tool::Place] {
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
    fn the_grid_step_reads_in_studs() {
        assert_eq!(grid_label(1.0), "1 stud");
        assert_eq!(grid_label(2.0), "2 studs");
        assert_eq!(grid_label(0.5), "0.5 stud");
    }

    #[test]
    fn a_bar_keeps_twelve_beside_words_and_four_beside_a_control() {
        let (text, control) = (theme::space::XL, theme::space::XS);
        assert_eq!(Bar::Placing { name: "Brick 2 x 4" }.margins(), (text, text));
        assert_eq!(Bar::Select.margins(), (text, control));
        assert_eq!(Bar::Rotate.margins(), (text, control));
        assert_eq!(Bar::Move.margins(), (control, control));
        assert_eq!(Bar::Delete.margins(), (text, text));
    }

    #[test]
    fn the_strip_has_five_tools_and_three_toggles_by_name() {
        let mut harness = themed().build_ui_state(
            |ui, build: &mut BuildSettings| {
                tool_strip(ui, Tool::Select, build);
            },
            BuildSettings::default(),
        );
        harness.run();
        for name in ["Select", "Move", "Rotate", "Colour", "Delete", "Snap", "Connect", "Collision"] {
            assert!(harness.query_by_label(name).is_some(), "{name} is missing");
        }
        // Snap is a toggle: clicking it turns it off.
        assert!(harness.state().snap);
        harness.get_by_label("Snap").click();
        harness.run();
        assert!(!harness.state().snap);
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
            (Bar::Rotate, "Rotate", &["Pivot", "Connector", "Part centre", "Selection", "Step", "90°", "22.5°"][..]),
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
        let mut harness = themed().build_ui_state(
            |ui, s: &mut State| {
                option_bar(ui, &Bar::Rotate, &mut s.opts, &mut s.build);
            },
            State { opts: ToolOptions::default(), build: BuildSettings::default() },
        );
        harness.run();
        harness.get_by_label("Connector").click();
        harness.run();
        assert_eq!(harness.state().opts.pivot, Pivot::Selection, "Connector is not wired up");
        harness.get_by_label("Part centre").click();
        harness.run();
        assert_eq!(harness.state().opts.pivot, Pivot::PartCentre);
    }

    #[test]
    fn the_view_controls_reset_and_frame_and_nothing_else() {
        let mut harness = themed().build_ui_state(
            |ui, got: &mut Option<ViewAction>| {
                if let Some(a) = view_controls(ui, false) {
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
    }
}
