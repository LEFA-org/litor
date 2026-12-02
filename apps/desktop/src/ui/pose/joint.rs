//! POSE's right dock: one joint, and the joints auto rig is unsure of.
//!
//! The header names the joint in hand and says, in a quiet tag, whether auto
//! rig is sure of it. Two tabs under it:
//!
//! * **Joint** — what kind it is, which body holds still and which moves,
//!   where it turns, how far, and whether it is locked; a one-line check, and
//!   Reset and Mirror pinned at the foot.
//! * **Review** — each joint auto rig is unsure of, why, and what to do about
//!   it; then merging and splitting bodies by hand, the joints most loaded in
//!   the pose shown, and the rig's own check.
//!
//! The angle sliders fill grey, not orange: orange is for the selected thing,
//! and a slider is not one. A control at its limit says so with a small amber
//! tag and an amber value, and nothing else turns amber.

use egui::{Align2, Rect, Response, Sense, Stroke, Ui, vec2};
use glam::Vec3;
use litor_build::rig::JointId;
use litor_parts::joints::Port;
use ultima_egui::icons as lucide;

use super::{CheckLine, Draft, PoseAction};
use crate::i18n::{t, tf};
use crate::theme;
use crate::ui::inspector as dock;
use crate::ui::kit::{self, Tip};

/// The two tabs under the header.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum JointTab {
    #[default]
    Joint,
    Review,
}

impl JointTab {
    pub const ALL: [Self; 2] = [Self::Joint, Self::Review];

    pub fn label(self) -> &'static str {
        match self {
            Self::Joint => t("Joint"),
            Self::Review => t("Review"),
        }
    }
}

/// One way a joint turns: Tilt, Swing or Twist on a ball, Angle on anything
/// else. Degrees.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Control {
    pub label: &'static str,
    pub degrees: f32,
    pub min: f32,
    pub max: f32,
    /// Degrees between the positions a ratcheted joint holds.
    pub step: Option<f32>,
    /// Read-only: the joint is locked, or this control is held at zero.
    pub held: bool,
}

impl Control {
    /// Turns any amount either way: there is no limit to reach.
    pub fn is_free(&self) -> bool {
        self.min <= -179.9 && self.max >= 179.9
    }

    /// Standing at one end of what the joint allows.
    pub fn at_limit(&self) -> bool {
        const NEAR: f32 = 0.05;
        !self.held
            && !self.is_free()
            && self.max - self.min > NEAR
            && (self.degrees <= self.min + NEAR || self.degrees >= self.max - NEAR)
    }
}

/// How the joint stands, for the one-line check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    /// Inside its limits, and auto rig is sure of it.
    Fine,
    /// Held at its built angle.
    Locked,
    /// At a limit on at least one control.
    AtLimit,
    /// Auto rig is unsure of it.
    Unsure,
}

/// The joint in hand, worked out by the app.
#[derive(Debug, Clone, PartialEq)]
pub struct JointView {
    pub id: JointId,
    pub name: String,
    /// "Ball joint · Torso · Right wing (214 parts)".
    pub meta: String,
    pub confident: bool,
    /// Why auto rig is or is not sure, in its own words.
    pub why: String,
    pub port: Port,
    /// The body that holds still, and the one that moves.
    pub fixed: String,
    pub moves: String,
    pub pivot: Vec3,
    /// What a hinge turns about; `None` for a ball, which turns about three.
    pub axis: Option<Vec3>,
    pub controls: Vec<Control>,
    pub locked: bool,
    pub standing: Standing,
    /// The one-line check.
    pub check: String,
    /// "Mirror to left", when a joint stands at this one's mirror image.
    pub mirror: Option<String>,
    /// Turned away from where it was built.
    pub turned: bool,
    /// Corrected by hand, so there is something to forget.
    pub tuned: bool,
}

/// A joint auto rig is unsure of.
#[derive(Debug, Clone, PartialEq)]
pub struct ReviewItem {
    pub joint: JointId,
    pub name: String,
    /// The kind auto rig took it for, as a question: "Ball?".
    pub kind: String,
    pub reason: String,
    pub suggestion: Option<Suggestion>,
}

/// One thing to try, and the action that does it when there is one.
#[derive(Debug, Clone, PartialEq)]
pub struct Suggestion {
    pub text: String,
    pub action: Option<PoseAction>,
}

/// What merging or splitting bodies by hand has to go on.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct HandEdit {
    /// The part marked as one end, by name.
    pub marked: Option<String>,
    /// The part selected in the viewport, by name.
    pub selected: Option<String>,
}

impl HandEdit {
    fn ready(&self) -> bool {
        self.marked.is_some() && self.selected.is_some() && self.marked != self.selected
    }
}

/// The joints most at risk by their load, for the Review tab: the rows, and
/// the joint each is about.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct LoadReview {
    pub list: crate::ui::analyze::PartList,
    pub joints: Vec<JointId>,
    /// How many joints turn freely and are left out of the ranking.
    pub free: usize,
}

/// Everything the dock shows.
pub struct JointDock<'a> {
    pub joint: Option<&'a JointView>,
    pub review: &'a [ReviewItem],
    /// The joints auto rig is sure of: id, name, kind.
    pub confident: &'a [(JointId, String, String)],
    pub hand: HandEdit,
    pub check: &'a [CheckLine],
    /// The joints most loaded in the pose shown, when the rig has any.
    pub load: Option<&'a LoadReview>,
    /// The viewport's selection revision, so Pick on model can tell a new
    /// click from the selection it started with.
    pub selection_revision: u64,
    /// A part is selected in the viewport.
    pub has_selection: bool,
}

/// The parts of the dock that read the rig itself: drawn by the app.
pub trait Workings {
    /// The popover behind Edit limits.
    fn limits(&mut self, ui: &mut Ui, joint: JointId) -> Option<PoseAction>;
    /// Reach with a hand or a foot.
    fn reach(&mut self, ui: &mut Ui, draft: &mut Draft) -> Option<PoseAction>;
    /// Why the selected part is where it is.
    fn why(&mut self, ui: &mut Ui) -> Option<PoseAction>;
}

/// Workings with nothing in them, for a dock drawn without a rig.
pub struct NoWorkings;

impl Workings for NoWorkings {
    fn limits(&mut self, _: &mut Ui, _: JointId) -> Option<PoseAction> {
        None
    }
    fn reach(&mut self, _: &mut Ui, _: &mut Draft) -> Option<PoseAction> {
        None
    }
    fn why(&mut self, _: &mut Ui) -> Option<PoseAction> {
        None
    }
}

// ---------------------------------------------------------------------------
// small pieces
// ---------------------------------------------------------------------------

/// One line of quiet text, wrapped.
pub fn quiet(ui: &mut Ui, text: &str) {
    dock::quiet(ui, text);
}

/// A grey icon and quiet words after it, wrapped.
fn iconed(ui: &mut Ui, glyph: char, colour: egui::Color32, text: &str) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = theme::space::SM;
        dock::glyph(ui, glyph, colour);
        quiet(ui, text);
    });
}

/// A value shown in a field's shape that cannot be typed into: a body.
fn still(ui: &mut Ui, text: &str, tip: &str) -> Response {
    let size = vec2(ui.available_width(), theme::metric::ROW);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, text));
    ui.painter().rect(rect, theme::radius::FIELD, theme::panel(), Stroke::new(1.0, theme::hairline_colour()), egui::StrokeKind::Inside);
    let icon = theme::metric::ICON_SM;
    let x = rect.left() + theme::space::LG;
    ui.painter().text(
        egui::pos2(x + icon / 2.0, rect.center().y),
        Align2::CENTER_CENTER,
        lucide::BOX,
        ultima_egui::icon_font(icon),
        theme::ink_muted(),
    );
    let left = x + icon + theme::space::SM;
    let galley = theme::fitted(ui, text, rect.right() - theme::space::MD - left, theme::ink());
    ui.painter().galley(egui::pos2(left, rect.center().y - galley.size().y / 2.0), galley, theme::ink());
    response.tip(tip)
}

/// A group's label on the left and, when given, something on the right.
fn group_row(ui: &mut Ui, label: &str, right: impl FnOnce(&mut Ui)) {
    ui.add_space(theme::space::XL);
    ui.horizontal(|ui| {
        ui.set_height(theme::metric::ROW);
        theme::label(ui, label);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), right);
    });
    ui.add_space(theme::space::XS);
}

fn degrees(value: f32) -> String {
    let rounded = (value * 10.0).round() / 10.0;
    if rounded.fract() == 0.0 { format!("{rounded:.0}°") } else { format!("{rounded:.1}°") }
}

// ---------------------------------------------------------------------------
// the angle slider
// ---------------------------------------------------------------------------

/// One control: its name and value, a grey rail, and the limits under it.
/// Returns the new value in degrees while it is being moved.
pub fn angle(ui: &mut Ui, control: &Control) -> Option<f32> {
    let at_limit = control.at_limit();
    ui.horizontal(|ui| {
        ui.set_height(theme::metric::ROW);
        ui.label(egui::RichText::new(t(control.label)).size(theme::text::BODY).color(theme::ink()));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = theme::space::SM;
            let ink = if at_limit { theme::warn() } else { theme::ink() };
            ui.label(egui::RichText::new(degrees(control.degrees)).size(theme::text::BODY).color(ink));
            if at_limit {
                let _ = ultima_egui::Tag::new(t("Limit reached")).color(ultima_egui::TagColor::Warning).dot(false).show(ui);
            }
        });
    });

    let (span, response) = ui.allocate_exact_size(vec2(ui.available_width(), 16.0), if control.held { Sense::hover() } else { Sense::click_and_drag() });
    let knob = theme::metric::KNOB;
    let rail = Rect::from_min_max(
        egui::pos2(span.left() + knob / 2.0, span.center().y - theme::metric::RAIL_HEIGHT / 2.0),
        egui::pos2(span.right() - knob / 2.0, span.center().y + theme::metric::RAIL_HEIGHT / 2.0),
    );
    let range = (control.max - control.min).max(f32::EPSILON);
    let x_of = |v: f32| rail.left() + ((v - control.min) / range).clamp(0.0, 1.0) * rail.width();
    let mut value = control.degrees;
    let mut moved = false;
    if !control.held {
        if let Some(pos) = response.interact_pointer_pos()
            && (response.dragged() || response.clicked())
        {
            value = control.min + ((pos.x - rail.left()) / rail.width()).clamp(0.0, 1.0) * range;
            moved = true;
        }
        if response.has_focus() {
            let step = control.step.unwrap_or(1.0);
            let (left, right) = ui.input(|i| (i.key_pressed(egui::Key::ArrowLeft), i.key_pressed(egui::Key::ArrowRight)));
            if left {
                value -= step;
                moved = true;
            }
            if right {
                value += step;
                moved = true;
            }
        }
    }
    if moved {
        if let Some(step) = control.step.filter(|s| *s > 0.0) {
            value = (value / step).round() * step;
        }
        value = value.clamp(control.min, control.max);
    }

    let painter = ui.painter();
    painter.rect_filled(rail, theme::radius::PILL, theme::slot());
    let zero = x_of(0.0_f32.clamp(control.min, control.max));
    let at = x_of(value);
    let fill = Rect::from_min_max(egui::pos2(zero.min(at), rail.top()), egui::pos2(zero.max(at), rail.bottom()));
    painter.rect_filled(fill, theme::radius::PILL, theme::ink_muted());
    let ink = if control.held { theme::ink_muted() } else { theme::ink() };
    painter.circle(egui::pos2(at, rail.center().y), knob * 0.75, ink, Stroke::new(1.0, theme::panel()));
    if response.has_focus() {
        ultima_egui::paint_focus_ring(ui, span, theme::radius::FIELD);
    }
    let name = t(control.label);
    response.widget_info(|| egui::WidgetInfo::slider(!control.held, value as f64, name));
    let response = if control.held {
        response.tip(t("Locked: unlock the joint to turn it"))
    } else {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    };
    let _ = response;

    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(degrees(control.min)).size(theme::text::LABEL).color(theme::ink_muted()));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(egui::RichText::new(degrees(control.max)).size(theme::text::LABEL).color(theme::ink_muted()));
        });
    });
    (moved && value != control.degrees).then_some(value)
}

// ---------------------------------------------------------------------------
// tabs
// ---------------------------------------------------------------------------

/// Joint · Review, underlined, Review with how many want a look.
pub fn tabs(ui: &mut Ui, current: &mut JointTab, review: usize) -> bool {
    let height = theme::metric::FIELD + theme::space::XS;
    let (allocated, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let bleed = dock::PAD / 2.0;
    let row = allocated.expand2(vec2(bleed, 0.0));
    ui.painter().hline(row.x_range(), row.bottom() - 0.5, Stroke::new(1.0, theme::hairline_colour()));
    let font = egui::FontId::proportional(theme::text::BODY);
    let mut x = allocated.left() - bleed;
    let mut changed = false;
    for tab in JointTab::ALL {
        let galley = ui.painter().layout_no_wrap(tab.label().to_owned(), font.clone(), theme::ink());
        let badge = (tab == JointTab::Review && review > 0).then(|| review.min(99).to_string());
        let badge_w = badge.as_ref().map_or(0.0, |b| {
            ui.painter().layout_no_wrap(b.clone(), egui::FontId::proportional(theme::text::LABEL), theme::ink()).size().x + theme::space::MD
        });
        let badge_w = if badge.is_some() { badge_w.max(18.0) + theme::space::XS } else { 0.0 };
        let width = bleed * 2.0 + galley.size().x + badge_w;
        let rect = Rect::from_min_size(egui::pos2(x, row.top()), vec2(width, height));
        x = rect.right() + theme::space::XXS;
        let response = ui.interact(rect, ui.scope_id().with(("litor.pose.tab", tab as u8)), Sense::click());
        let on = *current == tab;
        let label = match &badge {
            Some(n) => format!("{} {n}", tab.label()),
            None => tab.label().to_owned(),
        };
        crate::ui::tab(&response, &label, on);
        if response.hovered() && !on {
            ui.painter().rect_filled(rect.shrink2(vec2(0.0, theme::space::XS)), theme::radius::CARD, theme::hover());
        }
        let colour = if on || response.hovered() { theme::ink() } else { theme::ink_muted() };
        let text_pos = egui::pos2(rect.left() + bleed, rect.center().y - galley.size().y / 2.0);
        let text_right = text_pos.x + galley.size().x;
        ui.painter().galley(text_pos, galley, colour);
        if let Some(text) = badge {
            let chip = Rect::from_min_size(egui::pos2(text_right + theme::space::XS, rect.center().y - 9.0), vec2(badge_w - theme::space::XS, 18.0));
            ui.painter().rect_filled(chip, theme::radius::SWATCH, theme::slot());
            ui.painter().text(chip.center(), Align2::CENTER_CENTER, text, egui::FontId::proportional(theme::text::LABEL), theme::ink());
        }
        if on {
            let line = Rect::from_min_max(egui::pos2(rect.left(), rect.bottom() - 2.0), rect.right_bottom());
            ui.painter().rect_filled(line, 0.0, theme::ink());
        }
        if response.has_focus() {
            ultima_egui::paint_focus_ring(ui, rect, theme::radius::CARD);
        }
        if response.clicked() && !on {
            *current = tab;
            changed = true;
        }
    }
    changed
}

// ---------------------------------------------------------------------------
// the dock
// ---------------------------------------------------------------------------

/// The right dock.
pub fn joint_dock(ui: &mut Ui, draft: &mut Draft, data: &JointDock<'_>, workings: &mut dyn Workings) -> Option<PoseAction> {
    let mut action = None;
    let pad = dock::PAD as i8;
    egui::Frame::NONE
        .inner_margin(egui::Margin { left: pad, right: pad, top: theme::space::XL as i8, bottom: 0 })
        .show(ui, |ui| {
            header(ui, data.joint, &mut action);
            ui.add_space(theme::space::SM);
            tabs(ui, &mut draft.joint_tab, data.review.len());
        });

    let tab = draft.joint_tab;
    let footer = match (tab, data.joint) {
        (JointTab::Joint, Some(_)) => theme::metric::ROW + theme::space::MD * 2.0 + 1.0,
        _ => 0.0,
    };
    let body = (ui.available_height() - footer).max(0.0);
    egui::ScrollArea::vertical()
        .id_salt(("litor.pose.joint.scroll", tab as u8))
        .max_height(body)
        .min_scrolled_height(body)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            egui::Frame::NONE
                .inner_margin(egui::Margin { left: pad, right: pad, top: theme::space::XS as i8, bottom: pad })
                .show(ui, |ui| {
                    let done = match tab {
                        JointTab::Joint => joint_tab(ui, draft, data, workings),
                        JointTab::Review => review_tab(ui, draft, data, workings),
                    };
                    if done.is_some() {
                        action = done;
                    }
                });
        });

    if footer > 0.0
        && let Some(joint) = data.joint
    {
        theme::hairline(ui);
        egui::Frame::NONE
            .inner_margin(egui::Margin::symmetric(pad, theme::space::MD as i8))
            .show(ui, |ui| {
                if let Some(done) = joint_footer(ui, joint) {
                    action = Some(done);
                }
            });
    }
    action
}

/// The joint's name with a quiet tag, and the meta line.
fn header(ui: &mut Ui, joint: Option<&JointView>, action: &mut Option<PoseAction>) {
    let Some(joint) = joint else {
        dock::header(ui, t("No joint"), t("Pick one in the rig, or click a part"), |_| {});
        return;
    };
    dock::header(ui, &joint.name, &joint.meta, |ui| {
        let more = dock::icon_action(ui, lucide::ELLIPSIS, t("More joint actions"), true);
        ultima_egui::dropdown_menu(&more, 240.0, |ui| {
            if ui
                .add(ultima_egui::MenuItem::new(t("Does not move")).icon(lucide::COMBINE))
                .tip(t("Weld this joint shut: the two bodies become one"))
                .clicked()
            {
                *action = Some(PoseAction::Weld(joint.id));
            }
            if ui
                .add(ultima_egui::MenuItem::new(t("Forget my changes")).icon(lucide::ERASER).enabled(joint.tuned))
                .tip(t("Back to what auto rig found for this joint"))
                .disabled_tip(t("Nothing about this joint was changed by hand"))
                .clicked()
            {
                *action = Some(PoseAction::Forget(joint.id));
            }
        });
        let (text, colour) = if joint.confident {
            (t("Confident"), ultima_egui::TagColor::Neutral)
        } else {
            (t("Needs review"), ultima_egui::TagColor::Warning)
        };
        let tag = ultima_egui::Tag::new(text).color(colour).show(ui).response;
        let _ = tag.tip(&joint.why);
    });
}

fn joint_tab(ui: &mut Ui, draft: &mut Draft, data: &JointDock<'_>, workings: &mut dyn Workings) -> Option<PoseAction> {
    let mut action = None;
    let Some(joint) = data.joint else {
        ui.add_space(theme::space::MD);
        quiet(ui, t("Pick a joint in the rig on the left, or click a part in the viewport to pick the joint that moves it."));
        reach_fold(ui, draft, workings, &mut action);
        return action;
    };

    dock::group_label(ui, t("Joint"));
    dock::labelled(ui, t("Type"), |ui| {
        let response = kit::ComboBox::from_id_salt("litor.pose.port")
            .selected_text(super::kind_label(joint.port))
            .show_ui(ui, |ui| {
                for kind in Port::ALL.into_iter().filter(|k| *k != Port::Socket) {
                    let on = kind == joint.port || (kind == Port::Ball && joint.port.is_ball());
                    if kit::selectable_label(ui, on, super::kind_label(kind)).clicked() && !on {
                        action = Some(PoseAction::SetPort(joint.id, kind));
                    }
                }
            })
            .response;
        crate::ui::name(&response, t("Type"));
    });
    ui.add_space(theme::space::XS);
    dock::labelled(ui, t("Body A"), |ui| {
        still(
            ui,
            &tf("{name} · fixed", &[("name", &joint.fixed)]),
            t("The body that holds still. Which end holds still follows the rig's anchor: Hold this part still, in the Rig dock's More menu."),
        );
    });
    ui.add_space(theme::space::XS);
    dock::labelled(ui, t("Body B"), |ui| {
        still(ui, &tf("{name} · moves", &[("name", &joint.moves)]), t("The body this joint turns, and everything hanging off it"));
    });

    // Where it turns. Auto rig derives it from the parts' geometry, and on an
    // unusual fit it can be wrong in a way that is obvious in the viewport.
    let picking = draft.picking.is_some_and(|(id, _)| id == joint.id);
    group_row(ui, t("Pivot"), |ui| {
        let label = if picking { t("Cancel") } else { t("Pick on model") };
        let response = ui
            .add(ultima_egui::Button::new(label).ghost().size(ultima_egui::Size::Sm).leading_icon(lucide::CROSSHAIR))
            .tip(t("Click a part in the viewport: the pivot moves to that part's origin"));
        if response.clicked() {
            draft.picking = if picking { None } else { Some((joint.id, data.selection_revision)) };
        }
    });
    if picking {
        quiet(ui, t("Click a part in the viewport…"));
    }
    if let Some(pivot) = xyz(ui, t("Pivot"), joint.pivot, 0.5, 0) {
        action = Some(PoseAction::SetPivot(joint.id, pivot));
    }
    if let Some(axis) = joint.axis {
        ui.add_space(theme::space::XS);
        if let Some(axis) = xyz(ui, t("Axis"), axis, 0.02, 2)
            && axis.length_squared() > 1e-6
        {
            action = Some(PoseAction::SetAxis(joint.id, axis.normalize()));
        }
    }

    group_row(ui, t("Angles · limits"), |ui| {
        let edit = ui
            .add(ultima_egui::Button::new(t("Edit limits")).ghost().size(ultima_egui::Size::Sm))
            .tip(t("How far it turns, whether it clicks, and which controls it holds"));
        ultima_egui::popover(&edit, 280.0, |ui| {
            if let Some(done) = workings.limits(ui, joint.id) {
                action = Some(done);
            }
        });
    });
    let mut angles = [0.0f32; 3];
    let mut turned = false;
    for (index, control) in joint.controls.iter().enumerate() {
        angles[index] = control.degrees;
        if index > 0 {
            ui.add_space(theme::space::SM);
        }
        if let Some(value) = angle(ui, control) {
            angles[index] = value;
            turned = true;
        }
    }
    if turned {
        action = Some(PoseAction::Turn(joint.id, angles.map(f32::to_radians)));
    }

    ui.add_space(theme::space::XL);
    let mut locked = joint.locked;
    if ui
        .add(ultima_egui::Switch::new(&mut locked, t("Lock this joint")))
        .tip(t("Held at its built angle when you pose, mirror or reset. Still a joint: unlocking gives it back."))
        .changed()
    {
        action = Some(PoseAction::SetLocked(joint.id, locked));
    }
    ui.add_space(theme::space::MD);
    let glyph = match joint.standing {
        Standing::Fine => lucide::CIRCLE_CHECK,
        Standing::Locked => lucide::LOCK,
        Standing::AtLimit | Standing::Unsure => lucide::CIRCLE_ALERT,
    };
    iconed(ui, glyph, theme::ink_muted(), &joint.check);

    reach_fold(ui, draft, workings, &mut action);
    action
}

fn reach_fold(ui: &mut Ui, draft: &mut Draft, workings: &mut dyn Workings, action: &mut Option<PoseAction>) {
    ui.add_space(theme::space::XL);
    kit::collapsing(ui, "litor.pose.reach", t("Reach with a hand or foot"), false, |ui| {
        if let Some(done) = workings.reach(ui, draft) {
            *action = Some(done);
        }
    });
}

/// Three fields, X Y Z, committed on release or Enter.
fn xyz(ui: &mut Ui, what: &str, value: Vec3, speed: f64, decimals: usize) -> Option<Vec3> {
    let gap = theme::space::SM;
    let width = ((ui.available_width() - gap * 2.0) / 3.0).floor();
    let mut values = value;
    let mut committed = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        for (k, name) in ["X", "Y", "Z"].into_iter().enumerate() {
            let response = ui.add_sized(
                vec2(width, theme::metric::FIELD),
                kit::DragValue::new(&mut values[k]).prefix(format!("{name} ")).speed(speed).max_decimals(decimals),
            );
            crate::ui::name(&response, &format!("{what} {name}"));
            committed |= response.drag_stopped() || response.lost_focus();
        }
    });
    (committed && values != value).then_some(values)
}

/// Reset joint at the left; Mirror at the right.
fn joint_footer(ui: &mut Ui, joint: &JointView) -> Option<PoseAction> {
    let (mut reset, mut mirror) = (false, false);
    egui::Sides::new().show(
        ui,
        |ui| {
            if ui
                .add(ultima_egui::Button::new(t("Reset joint")).ghost().size(ultima_egui::Size::Sm).enabled(joint.turned))
                .tip(t("Back to the angle it was built at"))
                .disabled_tip(t("Already at the angle it was built at"))
                .clicked()
            {
                reset = true;
            }
        },
        |ui| {
            let label = joint.mirror.as_deref().unwrap_or(t("Mirror"));
            if ui
                .add(
                    ultima_egui::Button::new(label)
                        .secondary()
                        .size(ultima_egui::Size::Sm)
                        .leading_icon(lucide::FLIP_HORIZONTAL)
                        .enabled(joint.mirror.is_some()),
                )
                .tip(t("Give the joint at this one's mirror image the same angles, mirrored"))
                .disabled_tip(t("No joint stands at this one's mirror image"))
                .clicked()
            {
                mirror = true;
            }
        },
    );
    if reset {
        Some(PoseAction::ResetJoint(joint.id))
    } else if mirror {
        Some(PoseAction::MirrorJoint(joint.id))
    } else {
        None
    }
}

// ---------------------------------------------------------------------------
// Review
// ---------------------------------------------------------------------------

fn review_tab(ui: &mut Ui, draft: &mut Draft, data: &JointDock<'_>, workings: &mut dyn Workings) -> Option<PoseAction> {
    let mut action = None;
    ui.add_space(theme::space::MD);
    if data.review.is_empty() {
        iconed(
            ui,
            lucide::CIRCLE_CHECK,
            theme::ink_muted(),
            t("Every joint is confident. You can pose right away; run auto rig again after big BUILD changes."),
        );
    } else {
        theme::label(ui, &tf("Needs review · {n}", &[("n", &data.review.len())]));
        ui.add_space(theme::space::XS);
        for item in data.review {
            if let Some(done) = review_card(ui, draft, item) {
                action = Some(done);
            }
            ui.add_space(theme::space::SM);
        }
    }

    // Merging and splitting by hand. A joint is an edge, not a part, so
    // cutting one splits whatever body runs through it, and holding two parts
    // together lets two bodies become one: these are those two edits, read
    // from the body's end.
    ui.add_space(theme::space::SM);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = theme::space::SM;
        let merge = ui
            .add(ultima_egui::Button::new(t("Merge bodies…")).ghost().size(ultima_egui::Size::Sm).leading_icon(lucide::COMBINE))
            .tip(t("Two bodies that should move as one"));
        ultima_egui::popover(&merge, 280.0, |ui| {
            if let Some(done) = hand_edit(ui, draft, data, false) {
                action = Some(done);
            }
        });
        let split = ui
            .add(ultima_egui::Button::new(t("Split body…")).ghost().size(ultima_egui::Size::Sm).leading_icon(lucide::SCISSORS))
            .tip(t("A joint where auto rig found none"));
        ultima_egui::popover(&split, 280.0, |ui| {
            if let Some(done) = hand_edit(ui, draft, data, true) {
                action = Some(done);
            }
        });
    });

    if !data.confident.is_empty() {
        ui.add_space(theme::space::MD);
        kit::collapsing(ui, "litor.pose.confident", &tf("Confident · {n}", &[("n", &data.confident.len())]), false, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for (id, name, kind) in data.confident {
                let on = draft.selected == Some(*id);
                if confident_row(ui, name, kind, on).clicked() {
                    draft.selected = Some(*id);
                    draft.joint_tab = JointTab::Joint;
                    action = Some(PoseAction::Select(*id));
                }
            }
        });
    }

    if let Some(load) = data.load
        && let Some(done) = load_review(ui, load)
    {
        action = Some(done);
    }

    if !data.check.is_empty() {
        dock::group_label(ui, t("Rig check"));
        for line in data.check {
            let (glyph, colour) = if line.warn { (lucide::TRIANGLE_ALERT, theme::warn()) } else { (lucide::INFO, theme::ink_muted()) };
            iconed(ui, glyph, colour, &line.text);
            if let Some((label, tip, done)) = line.action
                && ui.add(ultima_egui::Button::new(label).secondary().size(ultima_egui::Size::Sm)).tip(tip).clicked()
            {
                action = Some(done);
            }
            ui.add_space(theme::space::XS);
        }
    }

    if data.has_selection {
        ui.add_space(theme::space::MD);
        kit::collapsing(ui, "litor.pose.why", t("Why the selected part is where it is"), false, |ui| {
            if let Some(done) = workings.why(ui) {
                action = Some(done);
            }
        });
    }
    action
}

/// The joints most loaded in the pose shown, each a bar of how much of what
/// it is estimated to hold, with Go to. Said to be an estimate twice: in the
/// tag by the heading, and in the line under it.
fn load_review(ui: &mut Ui, load: &LoadReview) -> Option<PoseAction> {
    dock::group_label(ui, t("Joint load"));
    ui.horizontal(|ui| {
        crate::ui::analyze::tag(ui, t("Estimated"), crate::ui::analyze::Tone::Neutral, false);
    });
    ui.add_space(theme::space::XS);
    quiet(ui, t("Estimates for comparing joints with each other. Over 100% means a joint may not hold, not that it will break."));
    ui.add_space(theme::space::XS);
    let row = ui.push_id("litor.pose.load", |ui| crate::ui::analyze::list_rows(ui, &load.list)).inner;
    if load.free > 0 {
        ui.add_space(theme::space::XS);
        quiet(
            ui,
            &tf(
                "{n} joints made to turn freely are held by something the rig does not see, and are listed in Analyze",
                &[("n", &load.free)],
            ),
        );
    }
    let row = row?;
    load.joints.get(row).map(|j| PoseAction::ShowJointLoad(*j))
}

/// One joint to look at: what it is, why it is in doubt, what to try, and
/// Accept or Edit.
fn review_card(ui: &mut Ui, draft: &mut Draft, item: &ReviewItem) -> Option<PoseAction> {
    let mut action = None;
    egui::Frame::NONE
        .fill(theme::raised())
        .corner_radius(theme::radius::CARD)
        .inner_margin(egui::Margin::same(theme::space::XL as i8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = theme::space::SM;
                dock::glyph(ui, lucide::TRIANGLE_ALERT, theme::warn());
                ui.add(egui::Label::new(egui::RichText::new(&item.name).size(theme::text::BODY).color(theme::ink())).truncate());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(egui::RichText::new(&item.kind).size(theme::text::LABEL).color(theme::ink_muted()));
                });
            });
            ui.add_space(theme::space::XS);
            quiet(ui, &item.reason);
            if let Some(suggestion) = &item.suggestion {
                ui.add_space(theme::space::XS);
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = theme::space::SM;
                    dock::glyph(ui, lucide::LIGHTBULB, theme::ink_muted());
                    let text = egui::RichText::new(&suggestion.text).size(theme::text::LABEL).color(theme::ink());
                    match suggestion.action {
                        Some(done) => {
                            let link = ui
                                .add(egui::Label::new(text.underline()).sense(Sense::click()).wrap())
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .tip(t("Do this now"));
                            if link.clicked() {
                                action = Some(done);
                            }
                        }
                        None => {
                            ui.add(egui::Label::new(text).wrap());
                        }
                    }
                });
            }
            ui.add_space(theme::space::SM);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = theme::space::SM;
                if ui
                    .add(ultima_egui::Button::new(t("Accept")).secondary().size(ultima_egui::Size::Sm).leading_icon(lucide::CHECK))
                    .tip(t("Keep this joint as auto rig found it: it stops needing review"))
                    .clicked()
                {
                    action = Some(PoseAction::MarkChecked(item.joint, true));
                }
                if ui
                    .add(ultima_egui::Button::new(t("Edit")).ghost().size(ultima_egui::Size::Sm))
                    .tip(t("Open it in the Joint tab"))
                    .clicked()
                {
                    draft.selected = Some(item.joint);
                    draft.joint_tab = JointTab::Joint;
                    action = Some(PoseAction::Select(item.joint));
                }
            });
        });
    action
}

fn confident_row(ui: &mut Ui, name: &str, kind: &str, on: bool) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), theme::metric::ROW), Sense::click());
    let fill = match (on, response.hovered()) {
        (true, true) => Some(theme::pressed()),
        (true, false) => Some(theme::selected()),
        (false, true) => Some(theme::hover()),
        (false, false) => None,
    };
    if let Some(fill) = fill {
        ui.painter().rect_filled(rect, theme::radius::CARD, fill);
    }
    let inner = rect.shrink2(vec2(theme::space::MD, 0.0));
    let trail = ui.painter().layout_no_wrap(kind.to_owned(), egui::FontId::proportional(theme::text::LABEL), theme::ink_muted());
    let trail_w = trail.size().x;
    ui.painter().galley(egui::pos2(inner.right() - trail_w, inner.center().y - trail.size().y / 2.0), trail, theme::ink_muted());
    let galley = theme::fitted(ui, name, (inner.width() - trail_w - theme::space::SM).max(0.0), theme::ink());
    ui.painter().galley(egui::pos2(inner.left(), inner.center().y - galley.size().y / 2.0), galley, theme::ink());
    let label = format!("{name} · {kind}");
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListItem, true, on, &label));
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Merge or split by hand: mark a part, select another, then do it.
fn hand_edit(ui: &mut Ui, draft: &mut Draft, data: &JointDock<'_>, split: bool) -> Option<PoseAction> {
    let mut action = None;
    quiet(
        ui,
        if split {
            t("A joint where auto rig found none. Mark a part on one side, select one on the other in the viewport, and pick the kind.")
        } else {
            t("Two bodies that should move as one. Mark a part in one, select a part in the other in the viewport.")
        },
    );
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = theme::space::SM;
        if ui
            .add(ultima_egui::Button::new(t("Mark this part")).secondary().size(ultima_egui::Size::Sm).enabled(data.has_selection))
            .tip(t("The selected part is one end"))
            .disabled_tip(t(super::SELECT_PART))
            .clicked()
        {
            action = Some(PoseAction::MarkPart);
        }
        if data.hand.marked.is_some() && ui.add(ultima_egui::Button::new(t("Clear")).ghost().size(ultima_egui::Size::Sm)).clicked() {
            action = Some(PoseAction::ClearMark);
        }
    });
    let marked = data.hand.marked.as_deref().unwrap_or(t("nothing yet"));
    let selected = data.hand.selected.as_deref().unwrap_or(t("nothing"));
    quiet(ui, &tf("Marked: {marked} · Selected: {selected}", &[("marked", &marked), ("selected", &selected)]));
    if split {
        let port = draft.cut_port.unwrap_or(Port::Hinge);
        dock::labelled(ui, t("Kind"), |ui| {
            let response = kit::ComboBox::from_id_salt("litor.pose.cutport")
                .selected_text(super::kind_label(port))
                .show_ui(ui, |ui| {
                    for kind in Port::ALL.into_iter().filter(|k| *k != Port::Socket) {
                        if kit::selectable_label(ui, kind == port, super::kind_label(kind)).clicked() {
                            draft.cut_port = Some(kind);
                        }
                    }
                })
                .response;
            crate::ui::name(&response, t("Kind"));
        });
        if ui
            .add(ultima_egui::Button::new(t("Split here")).secondary().size(ultima_egui::Size::Sm).enabled(data.hand.ready()))
            .tip(t("Make a joint between the marked part and the selected one"))
            .disabled_tip(t(super::MARK_THEN_SELECT))
            .clicked()
        {
            action = Some(PoseAction::Cut(port));
            ui.close();
        }
    } else if ui
        .add(ultima_egui::Button::new(t("Merge")).secondary().size(ultima_egui::Size::Sm).enabled(data.hand.ready()))
        .tip(t("Hold the marked part and the selected one together: their bodies become one"))
        .disabled_tip(t(super::MARK_THEN_SELECT))
        .clicked()
    {
        action = Some(PoseAction::Bond);
        ui.close();
    }
    action
}

#[cfg(test)]
mod tests {
    use super::*;

    fn control(degrees: f32, min: f32, max: f32) -> Control {
        Control { label: "Swing", degrees, min, max, step: None, held: false }
    }

    #[test]
    fn a_control_at_either_end_is_at_its_limit() {
        assert!(control(-45.0, -45.0, 45.0).at_limit());
        assert!(control(45.0, -45.0, 45.0).at_limit());
        assert!(!control(10.0, -45.0, 45.0).at_limit());
    }

    #[test]
    fn a_free_or_held_control_has_no_limit_to_reach() {
        assert!(!control(180.0, -180.0, 180.0).at_limit(), "free turns past it");
        assert!(!Control { held: true, ..control(45.0, -45.0, 45.0) }.at_limit());
        assert!(!control(0.0, 0.0, 0.0).at_limit(), "held at zero is not a limit reached");
    }

    #[test]
    fn degrees_read_without_a_trailing_zero() {
        assert_eq!(degrees(24.0), "24°");
        assert_eq!(degrees(-22.5), "-22.5°");
    }
}
