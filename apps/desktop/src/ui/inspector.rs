//! BUILD's right dock: the pieces it is drawn from.
//!
//! The dock says what is selected, and with nothing selected it says what the
//! model is. Three tabs under its header:
//!
//! * **In model** — the parts, by the step that brings them in.
//! * **Selection** — what the selection is and where it sits.
//! * **Connections** — how the selected part relates to the parts around it,
//!   in the engine's own terms: joined through connectors, only touching, or
//!   overlapping. Those three are never merged. Beside them, what the builder
//!   decided: candidates rejected, connections locked.
//!
//! This file draws; `app/inspector.rs` decides what is in it and acts on what
//! comes back. Nothing here reads the model, so every piece can be driven
//! from a test with plain data.

use egui::{Align2, Color32, Response, Sense, Stroke, Ui, vec2};
use litor_model::{PartId, PartInstanceId, StepId};
use ultima_egui::icons as lucide;

use crate::i18n::{t, tf};
use crate::settings::Weight;
use crate::theme;
use crate::ui::kit::{self, Tip};

/// The dock's inset, left and right.
pub const PAD: f32 = theme::space::XXL;
/// A part row in the In model list: a thumbnail and a name.
const PART_ROW: f32 = theme::metric::FIELD;
/// That thumbnail.
const THUMB: f32 = 28.0;
/// How far a step's parts sit in from its header.
const INDENT: f32 = theme::space::XXL;
/// The rows a long step shows before "N more in this step".
pub const FIRST_ROWS: usize = 7;
/// The rows the flat list shows before it asks for a filter.
pub const FLAT_ROWS: usize = 200;

// ---------------------------------------------------------------------------
// state
// ---------------------------------------------------------------------------

/// The three tabs under the header.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tab {
    #[default]
    InModel,
    Selection,
    Connections,
}

impl Tab {
    pub const ALL: [Self; 3] = [Self::InModel, Self::Selection, Self::Connections];

    pub fn label(self) -> &'static str {
        match self {
            Self::InModel => t("In model"),
            Self::Selection => t("Selection"),
            Self::Connections => t("Connections"),
        }
    }
}

/// What the transform fields count in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Unit {
    /// Studs across, plates up: the units a builder thinks in.
    #[default]
    Studs,
    /// LDraw units, exact.
    Ldu,
}

impl Unit {
    pub fn label(self) -> &'static str {
        match self {
            Self::Studs => t("Studs"),
            Self::Ldu => "LDU",
        }
    }
}

/// How the In model list is ordered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Sort {
    /// Grouped under the step that brings each part in.
    #[default]
    ByStep,
    /// One list, by name.
    ByName,
}

impl Sort {
    pub const ALL: [Self; 2] = [Self::ByStep, Self::ByName];

    pub fn label(self) -> &'static str {
        match self {
            Self::ByStep => t("By step"),
            Self::ByName => t("By name"),
        }
    }
}

/// What the dock remembers between frames.
#[derive(Debug, Clone, Default)]
pub struct State {
    pub tab: Tab,
    pub unit: Unit,
    pub sort: Sort,
    /// What the In model filter box holds.
    pub filter: String,
    /// Steps opened or closed by hand. A step not in here is open when it
    /// is the current one.
    pub open: std::collections::HashMap<StepId, bool>,
    /// Steps showing every part rather than the first few.
    pub full: std::collections::HashSet<StepId>,
    /// A part weight being typed.
    pub weight: WeightDraft,
}

/// The axis the inspector's turn buttons, and Rotate's ring, turn about:
/// X, Y or Z, of the world or of the part. Y of the world unless the
/// builder says otherwise.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TurnAbout {
    /// 0 is X, 1 is Y, 2 is Z, 3 is the screen's own: the line of sight.
    pub axis: usize,
    pub space: litor_build::turn::Space,
}

impl Default for TurnAbout {
    fn default() -> Self {
        Self { axis: 1, space: litor_build::turn::Space::World }
    }
}

impl TurnAbout {
    /// Y of the world: what R and Shift+R turn about.
    pub fn is_yaw(self) -> bool {
        self == Self::default()
    }

    pub fn axis_name(self) -> &'static str {
        match self.axis {
            0 => "X",
            1 => "Y",
            2 => "Z",
            _ => t("the screen"),
        }
    }
}

/// "World" or "Local", for the axes a turn or a move is about.
pub fn space_label(space: litor_build::turn::Space) -> &'static str {
    match space {
        litor_build::turn::Space::World => t("World"),
        litor_build::turn::Space::Local => t("Local"),
    }
}

impl State {
    /// Whether a step's parts are showing.
    pub fn is_open(&self, step: StepId, current: bool) -> bool {
        self.open.get(&step).copied().unwrap_or(current)
    }
}

// ---------------------------------------------------------------------------
// small pieces
// ---------------------------------------------------------------------------

/// A label over a group of fields, with the gap above it that separates
/// groups.
pub fn group_label(ui: &mut Ui, text: &str) {
    ui.add_space(theme::space::XL);
    theme::label(ui, text);
    ui.add_space(theme::space::XS);
}

/// A Lucide glyph, inline.
pub fn glyph(ui: &mut Ui, glyph: char, colour: Color32) -> Response {
    let size = theme::metric::ICON_SM;
    let (rect, response) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        glyph,
        ultima_egui::icon_font(size),
        colour,
    );
    response
}

/// An icon action in the header: Ultima's ghost `IconButton`. `label` is its
/// name and its tooltip.
pub fn icon_action(ui: &mut Ui, glyph: char, label: &str, enabled: bool) -> Response {
    ui.add(
        ultima_egui::IconButton::new(glyph, label)
            .size(ultima_egui::Size::Sm)
            .enabled(enabled),
    )
}

/// One line of quiet text, wrapped.
pub fn quiet(ui: &mut Ui, text: &str) {
    ui.add(
        egui::Label::new(
            egui::RichText::new(text).size(theme::text::LABEL).color(theme::ink_muted()),
        )
        .wrap(),
    );
}

/// A colour chip: what a part is painted, half over dark and half over light
/// ground when it is see-through.
pub fn swatch_rect(ui: &Ui, rect: egui::Rect, rgb: [u8; 3], alpha: u8) {
    let painter = ui.painter();
    if alpha < 255 {
        let (left, right) = rect.split_left_right_at_fraction(0.5);
        painter.rect_filled(left, theme::radius::SWATCH, theme::canvas());
        painter.rect_filled(right, theme::radius::SWATCH, theme::ink());
    }
    let [r, g, b] = rgb;
    painter.rect_filled(rect, theme::radius::SWATCH, Color32::from_rgba_unmultiplied(r, g, b, alpha));
    painter.rect_stroke(rect, theme::radius::SWATCH, Stroke::new(1.0, theme::hairline_colour()), egui::StrokeKind::Inside);
}

// ---------------------------------------------------------------------------
// header and tabs
// ---------------------------------------------------------------------------

/// The dock's first lines: a name, a quiet line under it, and the icon
/// actions on the right.
pub fn header(ui: &mut Ui, title: &str, meta: &str, actions: impl FnOnce(&mut Ui)) {
    egui::Sides::new().shrink_left().truncate().show(
        ui,
        |ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = theme::space::XXS;
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(title).size(theme::text::TITLE).color(theme::ink()),
                    )
                    .truncate(),
                );
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(meta).size(theme::text::LABEL).color(theme::ink_muted()),
                    )
                    .truncate(),
                );
            });
        },
        |ui| {
            ui.spacing_mut().item_spacing.x = theme::space::XXS;
            actions(ui);
        },
    );
}

/// The three tabs: underlined, the chosen one in ink, Connections with a
/// count.
///
/// Ultima's `Tabs`, drawn here because its 24 px of padding per tab does not
/// fit three tabs and a badge in the dock. The row reaches half the dock's
/// inset out on either side, so the first label still lines up with the
/// content under it, and each tab has that half inset either side of its
/// label: at the dock's 300 px the three fit at body size, badge and all.
pub fn tabs(ui: &mut Ui, current: &mut Tab, badge: Option<usize>) -> bool {
    let height = theme::metric::FIELD + theme::space::XS;
    let (allocated, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let bleed = PAD / 2.0;
    let row = allocated.expand2(vec2(bleed, 0.0));
    ui.painter().hline(row.x_range(), row.bottom() - 0.5, Stroke::new(1.0, theme::hairline_colour()));

    let badge_text = badge.map(|n| if n > 99 { "99+".to_owned() } else { n.to_string() });
    let measure = |text: &str, size: f32| {
        ui.painter()
            .layout_no_wrap(text.to_owned(), egui::FontId::proportional(size), theme::ink())
            .size()
            .x
    };
    let badge_width = badge_text.as_ref().map(|t| (measure(t, theme::text::LABEL) + theme::space::MD).max(18.0));
    let badge_gap = theme::space::XS;
    let (size, pad) = (theme::text::BODY, bleed);
    let widths: Vec<f32> = Tab::ALL
        .iter()
        .map(|tab| {
            let mut w = measure(tab.label(), size) + pad * 2.0;
            if *tab == Tab::Connections
                && let Some(b) = badge_width
            {
                w += badge_gap + b;
            }
            w
        })
        .collect();
    let gap = theme::space::XXS;

    let mut changed = false;
    // The first label sits on the content's edge.
    let mut x = allocated.left() - pad;
    for (tab, width) in Tab::ALL.iter().zip(&widths) {
        let rect = egui::Rect::from_min_size(egui::pos2(x, row.top()), vec2(*width, height));
        x += width + gap;
        let response = ui.interact(rect, ui.scope_id().with(("litor.inspector.tab", *tab as u8)), Sense::click());
        let on = *current == *tab;
        crate::ui::tab(&response, tab.label(), on);
        if response.hovered() && !on {
            ui.painter().rect_filled(rect.shrink2(vec2(0.0, theme::space::XS)), theme::radius::CARD, theme::hover());
        }
        let colour = if on || response.hovered() { theme::ink() } else { theme::ink_muted() };
        let galley = ui.painter().layout_no_wrap(tab.label().to_owned(), egui::FontId::proportional(size), colour);
        let text_pos = egui::pos2(rect.left() + pad, rect.center().y - galley.size().y / 2.0);
        let text_right = text_pos.x + galley.size().x;
        ui.painter().galley(text_pos, galley, colour);
        if *tab == Tab::Connections
            && let (Some(text), Some(w)) = (&badge_text, badge_width)
        {
            let chip = egui::Rect::from_min_size(
                egui::pos2(text_right + badge_gap, rect.center().y - 9.0),
                vec2(w, 18.0),
            );
            ui.painter().rect_filled(chip, theme::radius::SWATCH, theme::slot());
            ui.painter().text(
                chip.center(),
                Align2::CENTER_CENTER,
                text,
                egui::FontId::proportional(theme::text::LABEL),
                theme::ink(),
            );
        }
        if on {
            let line = egui::Rect::from_min_max(
                egui::pos2(rect.left(), rect.bottom() - 2.0),
                rect.right_bottom(),
            );
            ui.painter().rect_filled(line, 0.0, theme::ink());
        }
        if response.has_focus() {
            ultima_egui::paint_focus_ring(ui, rect, theme::radius::CARD);
        }
        if response.clicked() && !on {
            *current = *tab;
            changed = true;
        }
    }
    changed
}

/// One line of warning: an icon, the words, and a link to act on it. A line,
/// not a filled banner — the model is still usable.
///
/// Returns the link's response.
pub fn warning_line(ui: &mut Ui, text: &str, link: &str) -> Response {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = theme::space::SM;
        glyph(ui, lucide::TRIANGLE_ALERT, theme::warn());
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = theme::space::XS;
            ui.label(egui::RichText::new(text).size(theme::text::LABEL).color(theme::ink_muted()));
            ui.add(
                egui::Label::new(egui::RichText::new(link).size(theme::text::LABEL).color(theme::ink()))
                    .sense(Sense::click()),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand)
        })
        .inner
    })
    .inner
}

// ---------------------------------------------------------------------------
// In model
// ---------------------------------------------------------------------------

/// The filter box, and the order control beside it.
pub fn filter_row(ui: &mut Ui, filter: &mut String, sort: &mut Sort) {
    let size = vec2(ui.available_width(), theme::metric::FIELD);
    ui.allocate_ui_with_layout(size, egui::Layout::right_to_left(egui::Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = theme::space::SM;
        kit::menu_button(ui, sort.label(), |ui| {
            for option in Sort::ALL {
                kit::selectable_value(ui, sort, option, option.label());
            }
        })
        .response
        .tip(t("How the list is ordered"));
        let field = ui.add(
            kit::TextEdit::singleline(filter)
                .hint_text(t("Filter parts"))
                .desired_width(ui.available_width()),
        );
        crate::ui::name(&field, t("Filter parts"));
    });
}

/// One step in the In model list.
#[derive(Debug, Clone)]
pub struct StepGroup {
    pub id: StepId,
    /// One-based.
    pub number: usize,
    pub name: String,
    /// The step being worked on: its number is in the accent.
    pub current: bool,
    pub open: bool,
    /// The parts to show. Empty while the step is closed.
    pub parts: Vec<PartRow>,
    /// Every part the step brings in, shown or not.
    pub total: usize,
}

/// One part in it.
#[derive(Debug, Clone)]
pub struct PartRow {
    pub id: PartInstanceId,
    pub part: PartId,
    pub name: String,
    pub thumb: Option<egui::TextureId>,
    pub selected: bool,
    pub hidden: bool,
}

/// What the list asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListAction {
    /// Open or close a step.
    Toggle(StepId),
    /// Show every part of a step, not the first few.
    ShowAll(StepId),
    Select(PartInstanceId),
    /// A part dropped onto another step.
    MoveToStep(PartInstanceId, StepId),
}

/// What a dragged part row carries.
#[derive(Debug, Clone)]
struct Dragged {
    id: PartInstanceId,
    step: Option<StepId>,
    name: String,
}

/// The model's parts by the step that brings them in.
///
/// `reveal` is a part to scroll to: one selected in the viewport, so the list
/// follows the selection rather than leaving it off screen.
pub fn step_list(ui: &mut Ui, groups: &[StepGroup], reveal: Option<PartInstanceId>) -> Option<ListAction> {
    let mut action = None;
    let dragging = egui::DragAndDrop::payload::<Dragged>(ui.ctx());
    ui.spacing_mut().item_spacing.y = theme::space::XXS;
    for group in groups {
        let header = step_header(ui, group);
        if header.clicked() {
            action = Some(ListAction::Toggle(group.id));
        }
        drop_target(ui, &header, group.id, dragging.as_deref(), &mut action);
        if !group.open {
            continue;
        }
        for row in &group.parts {
            let response = part_row(ui, row, INDENT, Some(group.id));
            if response.clicked() {
                action = Some(ListAction::Select(row.id));
            }
            if reveal == Some(row.id) {
                response.scroll_to_me(Some(egui::Align::Center));
            }
            drop_target(ui, &response, group.id, dragging.as_deref(), &mut action);
        }
        if group.parts.is_empty() && group.total == 0 {
            ui.horizontal(|ui| {
                ui.add_space(INDENT + theme::space::MD);
                theme::label(ui, t("Nothing in this step yet"));
            });
        }
        let hidden = group.total.saturating_sub(group.parts.len());
        if hidden > 0 {
            let more = ui
                .horizontal(|ui| {
                    ui.add_space(INDENT + theme::space::MD);
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(tf("{n} more in this step", &[("n", &hidden)]))
                                .size(theme::text::LABEL)
                                .color(theme::ink_muted()),
                        )
                        .sense(Sense::click()),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                })
                .inner;
            if more.clicked() {
                action = Some(ListAction::ShowAll(group.id));
            }
        }
    }
    if let Some(dragged) = dragging {
        drag_ghost(ui, &dragged.name);
    }
    action
}

/// Every part in one list, for the order that is not by step.
pub fn flat_list(ui: &mut Ui, rows: &[PartRow], more: usize, reveal: Option<PartInstanceId>) -> Option<ListAction> {
    let mut action = None;
    ui.spacing_mut().item_spacing.y = theme::space::XXS;
    for row in rows {
        let response = part_row(ui, row, 0.0, None);
        if response.clicked() {
            action = Some(ListAction::Select(row.id));
        }
        if reveal == Some(row.id) {
            response.scroll_to_me(Some(egui::Align::Center));
        }
    }
    if more > 0 {
        ui.add_space(theme::space::XS);
        quiet(ui, &tf("{n} more · filter to narrow the list", &[("n", &more)]));
    }
    action
}

/// A step's header row: chevron, number, name.
fn step_header(ui: &mut Ui, group: &StepGroup) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), theme::metric::ROW), Sense::click());
    let label = format!("{} {}", group.number, group.name);
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, group.open, &label));
    if !ui.is_rect_visible(rect) {
        return response;
    }
    if response.hovered() {
        ui.painter().rect_filled(rect, theme::radius::CARD, theme::hover());
    }
    let inner = rect.shrink2(vec2(theme::space::XS, 0.0));
    let chevron = if group.open { lucide::CHEVRON_DOWN } else { lucide::CHEVRON_RIGHT };
    ui.painter().text(
        egui::pos2(inner.left() + theme::metric::ICON_SM / 2.0, inner.center().y),
        Align2::CENTER_CENTER,
        chevron,
        ultima_egui::icon_font(theme::metric::ICON_SM),
        theme::ink_muted(),
    );
    let number_colour = if group.current { theme::accent() } else { theme::ink_muted() };
    let number_x = inner.left() + INDENT + theme::space::XS;
    ui.painter().text(
        egui::pos2(number_x, inner.center().y),
        Align2::LEFT_CENTER,
        group.number.to_string(),
        egui::FontId::proportional(theme::text::LABEL),
        number_colour,
    );
    let name_x = number_x + 26.0;
    // "19  Step 19" says it twice: a step still on the name it was made with
    // shows what it holds instead, quietly.
    let (text, ink) = match crate::ui::steps::own_name(group.number, &group.name) {
        Some(name) => (name.to_owned(), theme::ink()),
        None if group.total == 0 => (t("Empty").to_owned(), theme::ink_muted()),
        None => (crate::ui::steps::parts(group.total), theme::ink_muted()),
    };
    let galley = theme::fitted(ui, &text, (inner.right() - name_x).max(0.0), ink);
    ui.painter().galley(egui::pos2(name_x, inner.center().y - galley.size().y / 2.0), galley, ink);
    response
}

/// A part row: thumbnail and name. The selected one is filled and outlined
/// in the accent.
fn part_row(ui: &mut Ui, row: &PartRow, indent: f32, step: Option<StepId>) -> Response {
    let sense = if step.is_some() { Sense::click_and_drag() } else { Sense::click() };
    let (full, response) = ui.allocate_exact_size(vec2(ui.available_width(), PART_ROW), sense);
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, row.selected, &row.name));
    if let Some(step) = step {
        response.dnd_set_drag_payload(Dragged { id: row.id, step: Some(step), name: row.name.clone() });
    }
    if !ui.is_rect_visible(full) {
        return response;
    }
    let rect = egui::Rect::from_min_max(egui::pos2(full.left() + indent, full.top()), full.right_bottom());
    let painter = ui.painter();
    if row.selected {
        painter.rect(
            rect,
            theme::radius::CARD,
            if response.hovered() { theme::pressed() } else { theme::selected() },
            Stroke::new(1.0, theme::accent()),
            egui::StrokeKind::Inside,
        );
    } else if response.hovered() {
        painter.rect_filled(rect, theme::radius::CARD, theme::hover());
    }
    let inner = rect.shrink2(vec2(theme::space::MD, 0.0));
    let thumb = egui::Rect::from_min_size(
        egui::pos2(inner.left(), inner.center().y - THUMB / 2.0),
        egui::Vec2::splat(THUMB),
    );
    match row.thumb {
        Some(texture) => {
            painter.image(
                texture,
                thumb,
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }
        None => {
            painter.rect_filled(thumb, theme::radius::SWATCH, theme::slot());
        }
    }
    let colour = if row.hidden { theme::ink_muted() } else { theme::ink() };
    let left = thumb.right() + theme::space::MD;
    let mut right = inner.right();
    if row.hidden {
        let icon = egui::pos2(right - theme::metric::ICON_SM / 2.0, inner.center().y);
        painter.text(icon, Align2::CENTER_CENTER, lucide::EYE_OFF, ultima_egui::icon_font(theme::metric::ICON_SM), theme::ink_muted());
        right -= theme::metric::ICON_SM + theme::space::XS;
    }
    let galley = theme::fitted(ui, &row.name, (right - left).max(0.0), colour);
    ui.painter().galley(egui::pos2(left, inner.center().y - galley.size().y / 2.0), galley, colour);
    let response = if row.hidden { response.tip(t("Hidden in the viewport")) } else { response };
    response
}

/// Take a dropped part, and show where it would land while it is held over.
fn drop_target(
    ui: &Ui,
    response: &Response,
    step: StepId,
    dragging: Option<&Dragged>,
    action: &mut Option<ListAction>,
) {
    let Some(dragged) = dragging else { return };
    if dragged.step == Some(step) || !response.contains_pointer() {
        return;
    }
    ui.painter().rect_stroke(
        response.rect,
        theme::radius::CARD,
        Stroke::new(1.0, theme::accent()),
        egui::StrokeKind::Inside,
    );
    if let Some(payload) = response.dnd_release_payload::<Dragged>() {
        *action = Some(ListAction::MoveToStep(payload.id, step));
    }
}

/// The name of the part being dragged, beside the pointer.
fn drag_ghost(ui: &Ui, name: &str) {
    let Some(pointer) = ui.ctx().pointer_interact_pos() else { return };
    let painter = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("litor.inspector.drag")));
    let galley = painter.layout_no_wrap(name.to_owned(), egui::FontId::proportional(theme::text::LABEL), theme::ink());
    let rect = egui::Rect::from_min_size(
        pointer + vec2(theme::space::XL, theme::space::XS),
        galley.size() + vec2(theme::space::MD * 2.0, theme::space::XS * 2.0),
    );
    painter.rect(rect, theme::radius::CARD, theme::raised(), Stroke::new(1.0, theme::edge()), egui::StrokeKind::Inside);
    painter.galley(rect.min + vec2(theme::space::MD, theme::space::XS), galley, theme::ink());
}

// ---------------------------------------------------------------------------
// Selection
// ---------------------------------------------------------------------------

/// A field that opens a colour chooser: the swatch and what it says. `None`
/// for a selection painted in several colours.
pub fn colour_field(ui: &mut Ui, colour: Option<([u8; 3], u8)>, text: &str) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), theme::metric::FIELD), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, text));
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let fill = if response.hovered() { theme::hover() } else { theme::raised() };
    ui.painter().rect(rect, theme::radius::FIELD, fill, Stroke::new(1.0, theme::edge()), egui::StrokeKind::Inside);
    let inner = rect.shrink2(vec2(theme::space::LG, 0.0));
    let mut left = inner.left();
    let chip = egui::Rect::from_min_size(egui::pos2(left, inner.center().y - 7.0), vec2(14.0, 14.0));
    match colour {
        Some((rgb, alpha)) => swatch_rect(ui, chip, rgb, alpha),
        None => {
            // Mixed: a chip split between nothing and everything.
            let (a, b) = chip.split_left_right_at_fraction(0.5);
            ui.painter().rect_filled(a, theme::radius::SWATCH, theme::ink_muted());
            ui.painter().rect_filled(b, theme::radius::SWATCH, theme::slot());
        }
    }
    left = chip.right() + theme::space::MD;
    let chevron_x = inner.right() - theme::metric::ICON_SM / 2.0;
    ui.painter().text(
        egui::pos2(chevron_x, inner.center().y),
        Align2::CENTER_CENTER,
        lucide::CHEVRON_DOWN,
        ultima_egui::icon_font(theme::metric::ICON_SM),
        theme::ink_muted(),
    );
    let width = (chevron_x - theme::metric::ICON_SM - left).max(0.0);
    let galley = theme::fitted(ui, text, width, theme::ink());
    ui.painter().galley(egui::pos2(left, inner.center().y - galley.size().y / 2.0), galley, theme::ink());
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// "Transform", with the Studs | LDU switch at the right.
pub fn transform_heading(ui: &mut Ui, unit: &mut Unit) -> bool {
    ui.add_space(theme::space::XL);
    let mut changed = false;
    ui.horizontal(|ui| {
        theme::label(ui, t("Transform"));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.allocate_ui(vec2(104.0, theme::metric::ROW + 6.0), |ui| {
                changed = theme::segmented(ui, unit, &[Unit::Studs, Unit::Ldu], Unit::label);
            });
        });
    });
    changed
}

/// One of three fields under Position or Rotation.
#[derive(Debug, Clone, Copy)]
pub struct Axis<'a> {
    pub name: &'static str,
    /// `None` when the selection disagrees: the field shows a dash.
    pub value: Option<f32>,
    pub suffix: &'a str,
    pub speed: f64,
    pub decimals: usize,
    /// Whether it can be typed into. A value that cannot is still shown.
    pub editable: bool,
    pub tip: &'a str,
    /// Why it cannot be typed into.
    pub why_not: &'a str,
}

/// A label above three fields, X Y Z. Returns the three values when one of
/// them was committed — on release or Enter, never per pixel of a drag, which
/// would write one undo entry per pixel.
pub fn axes(ui: &mut Ui, label: &str, axes: [Axis<'_>; 3]) -> Option<[f32; 3]> {
    ui.add_space(theme::space::SM);
    theme::label(ui, label);
    ui.add_space(theme::space::XXS);
    let gap = theme::space::SM;
    let width = ((ui.available_width() - gap * 2.0) / 3.0).floor();
    let mut values = axes.map(|a| a.value.unwrap_or(0.0));
    let mut committed = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        for (index, axis) in axes.iter().enumerate() {
            let size = vec2(width, theme::metric::FIELD);
            match axis.value {
                Some(_) if axis.editable => {
                    let response = ui
                        .add_sized(
                            size,
                            kit::DragValue::new(&mut values[index])
                                .prefix(format!("{} ", axis.name))
                                .suffix(axis.suffix)
                                .speed(axis.speed)
                                .max_decimals(axis.decimals),
                        )
                        .tip(axis.tip);
                    crate::ui::name(&response, &format!("{label} {}", axis.name));
                    committed |= response.drag_stopped() || response.lost_focus();
                }
                value => {
                    let text = match value {
                        Some(v) => format!("{} {}{}", axis.name, trim(v, axis.decimals), axis.suffix),
                        None => format!("{} —", axis.name),
                    };
                    let tip = if value.is_none() { t("Differs across the selection") } else { axis.why_not };
                    still_field(ui, size, &text).tip(tip);
                }
            }
        }
    });
    committed.then_some(values)
}

/// A number as a field shows it: no trailing zeros.
fn trim(value: f32, decimals: usize) -> String {
    let text = format!("{value:.decimals$}");
    if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        text
    }
}

/// A field that shows a value and cannot be typed into.
fn still_field(ui: &mut Ui, size: egui::Vec2, text: &str) -> Response {
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, false, text));
    ui.painter().rect(rect, theme::radius::FIELD, theme::panel(), Stroke::new(1.0, theme::hairline_colour()), egui::StrokeKind::Inside);
    let galley = theme::fitted(ui, text, rect.width() - theme::space::MD * 2.0, theme::ink_muted());
    ui.painter().galley(
        egui::pos2(rect.left() + theme::space::MD, rect.center().y - galley.size().y / 2.0),
        galley,
        theme::ink_muted(),
    );
    response
}

/// What the quarter-turn row asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Turn {
    Back,
    Forward,
    Reset,
}

/// "Turn about" X | Y | Z and World | Local, for the buttons below it.
/// Returns whether it changed.
pub fn turn_about(ui: &mut Ui, about: &mut TurnAbout) -> bool {
    use litor_build::turn::Space;
    ui.add_space(theme::space::SM);
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = theme::space::SM;
        let (rect, _) = ui.allocate_exact_size(vec2(56.0, theme::metric::ROW), Sense::hover());
        ui.painter().text(
            egui::pos2(rect.left(), rect.center().y),
            Align2::LEFT_CENTER,
            t("Turn about"),
            egui::FontId::proportional(theme::text::LABEL),
            theme::ink_muted(),
        );
        let rest = ui.available_width();
        // Each in an id of its own: two segmented controls in one row named
        // their segments alike, and egui flagged the clash in red.
        ui.allocate_ui(vec2(rest * 0.5, theme::metric::ROW + 6.0), |ui| {
            ui.push_id("litor.turn.axis", |ui| {
                changed |= theme::segmented(ui, &mut about.axis, &[0, 1, 2, 3], |a| ["X", "Y", "Z", t("Screen")][a]);
            });
        });
        ui.allocate_ui(vec2(ui.available_width(), theme::metric::ROW + 6.0), |ui| {
            ui.push_id("litor.turn.space", |ui| {
                changed |= theme::segmented(ui, &mut about.space, &[Space::World, Space::Local], space_label);
            });
        });
    });
    changed
}

/// -90° · +90° · Reset, about the axis [`turn_about`] chose.
pub fn turn_buttons(ui: &mut Ui, can_turn: bool, can_reset: bool, about: TurnAbout) -> Option<Turn> {
    ui.add_space(theme::space::SM);
    let mut turn = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = theme::space::SM;
        let button = |glyph, label| {
            ultima_egui::Button::new(label)
                .secondary()
                .size(ultima_egui::Size::Sm)
                .leading_icon(glyph)
                .enabled(can_turn)
        };
        let back_tip = if about.is_yaw() {
            t("A quarter turn back about Y · Shift+R").to_owned()
        } else if about.axis == 3 {
            t("A quarter turn back about the screen, as it looks").to_owned()
        } else {
            crate::i18n::tf("A quarter turn back about {axis} ({space})", &[("axis", &about.axis_name()), ("space", &space_label(about.space))])
        };
        let tip = if about.is_yaw() {
            t("A quarter turn about Y · R").to_owned()
        } else if about.axis == 3 {
            t("A quarter turn about the screen, clockwise as it looks").to_owned()
        } else {
            crate::i18n::tf("A quarter turn about {axis} ({space})", &[("axis", &about.axis_name()), ("space", &space_label(about.space))])
        };
        if ui
            .add(button(lucide::ROTATE_CCW, "-90°"))
            .tip(back_tip)
            .disabled_tip(t("Select one or more parts first"))
            .clicked()
        {
            turn = Some(Turn::Back);
        }
        if ui
            .add(button(lucide::ROTATE_CW, "+90°"))
            .tip(tip)
            .disabled_tip(t("Select one or more parts first"))
            .clicked()
        {
            turn = Some(Turn::Forward);
        }
        if ui
            .add(ultima_egui::Button::new(t("Reset")).ghost().size(ultima_egui::Size::Sm).enabled(can_reset))
            .tip(t("Back to no rotation, where it stands"))
            .disabled_tip(t("Already unturned, or placed off the grid"))
            .clicked()
        {
            turn = Some(Turn::Reset);
        }
    });
    turn
}

/// A label on the left, a control filling the rest: Parent, Step.
pub fn labelled<R>(ui: &mut Ui, label: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(56.0, theme::metric::ROW), Sense::hover());
        ui.painter().text(
            egui::pos2(rect.left(), rect.center().y),
            Align2::LEFT_CENTER,
            label,
            egui::FontId::proportional(theme::text::LABEL),
            theme::ink_muted(),
        );
        add(ui)
    })
    .inner
}

// ---------------------------------------------------------------------------
// weight
// ---------------------------------------------------------------------------

/// A part definition's weight, as the Selection tab shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct WeightRow {
    /// What one of the part weighs in this model, in grams.
    pub grams: f32,
    /// The catalog's figure, in grams; zero when it has none.
    pub catalog_g: f32,
    /// How the catalog came by its figure, in words: Curated, Estimated.
    pub grade: String,
    /// The builder set the weight, and the catalog's is only a hint.
    pub set: bool,
    /// Grams or kilograms, as the builder chose in Preferences.
    pub unit: Weight,
}

/// Why a typed weight was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WeightProblem {
    /// Not a number at all.
    NotANumber,
    /// Zero, below zero, or too large to be a number.
    NotPositive,
}

impl WeightProblem {
    pub fn note(self) -> &'static str {
        match self {
            Self::NotANumber => t("Type a number, like 2.5"),
            Self::NotPositive => t("A weight must be more than zero"),
        }
    }
}

/// What the weight row asked for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum WeightAction {
    /// This many grams for every one of the part.
    Set(f32),
    /// Back to the catalog's figure.
    Reset,
}

/// A weight being typed, kept between frames.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WeightDraft {
    /// The part it is for, and the text so far. A draft for another part is
    /// dropped when that part is no longer the one shown.
    pub editing: Option<(PartId, String)>,
    /// Why the last attempt was refused, shown under the field.
    pub problem: Option<WeightProblem>,
    /// Put the cursor in the field on the next frame.
    focus: bool,
}

impl WeightDraft {
    /// Start typing a weight for `part`, from what it weighs now.
    pub fn begin(&mut self, part: PartId, grams: f32, unit: Weight) {
        self.editing = Some((part, number_in(grams, unit)));
        self.problem = None;
        self.focus = true;
    }

    pub fn cancel(&mut self) {
        *self = Self::default();
    }

    /// Whether a weight is being typed for `part`.
    pub fn is_editing(&self, part: PartId) -> bool {
        self.editing.as_ref().is_some_and(|(p, _)| *p == part)
    }
}

/// A weight in the unit chosen, with its unit: "2.30 g", "0.0023 kg".
pub fn weight_text(grams: f32, unit: Weight) -> String {
    match unit {
        Weight::Gram => format!("{grams:.2} g"),
        Weight::Kilogram => format!("{:.4} kg", grams / 1000.0),
    }
}

/// A weight in the unit chosen as a field holds it: the number alone, no
/// trailing zeros.
fn number_in(grams: f32, unit: Weight) -> String {
    match unit {
        Weight::Gram => trim(grams, 2),
        Weight::Kilogram => trim(grams / 1000.0, 5),
    }
}

/// The unit's own short name.
fn unit_suffix(unit: Weight) -> &'static str {
    match unit {
        Weight::Gram => "g",
        Weight::Kilogram => "kg",
    }
}

/// Read a typed weight, in `unit`, as grams.
///
/// A comma reads as a decimal point, and the unit may be typed after the
/// number — "2,5", "2.5 g" and "0.0025 kg" (in kilograms) are all the same
/// part. Zero, a negative number and one too large to hold are refused.
pub fn parse_weight(text: &str, unit: Weight) -> Result<f32, WeightProblem> {
    let text = text.trim().to_ascii_lowercase();
    let (number, unit) = if let Some(n) = text.strip_suffix("kg") {
        (n, Weight::Kilogram)
    } else if let Some(n) = text.strip_suffix('g') {
        (n, Weight::Gram)
    } else {
        (text.as_str(), unit)
    };
    let number = number.trim().replace(',', ".");
    let value: f32 = number.parse().map_err(|_| WeightProblem::NotANumber)?;
    if value.is_nan() {
        return Err(WeightProblem::NotANumber);
    }
    let grams = match unit {
        Weight::Gram => value,
        Weight::Kilogram => value * 1000.0,
    };
    if litor_model::is_weight(grams) { Ok(grams) } else { Err(WeightProblem::NotPositive) }
}

/// The Weight row for one part definition: what one weighs, and how the
/// figure was come by, with a pencil to type another. A weight the builder
/// set says so, keeps the catalog's beside it as a hint, and offers the way
/// back to it.
pub fn weight_row(ui: &mut Ui, draft: &mut WeightDraft, part: PartId, row: &WeightRow) -> Option<WeightAction> {
    if draft.editing.as_ref().is_some_and(|(p, _)| *p != part) {
        draft.cancel();
    }
    let mut action = None;
    if draft.is_editing(part) {
        action = weight_field(ui, draft, row.unit);
    } else {
        let source = if row.set { t("Set by you") } else { row.grade.as_str() };
        let value = format!("{} · {source}", weight_text(row.grams, row.unit));
        let mut begin = false;
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(t("Weight")).color(theme::ink_muted()).size(theme::text::BODY));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                begin |= ui
                    .add(ultima_egui::IconButton::new(lucide::PENCIL, t("Edit weight")).size(ultima_egui::Size::Sm))
                    .tip(t("Type what this part weighs; every one in the model takes it"))
                    .clicked();
                let shown = ui.add(
                    egui::Label::new(egui::RichText::new(&value).size(theme::text::BODY).color(theme::ink()))
                        .sense(Sense::click()),
                );
                crate::ui::name(&shown, &value);
                begin |= shown.on_hover_cursor(egui::CursorIcon::Text).clicked();
            });
        });
        if begin {
            draft.begin(part, row.grams, row.unit);
        }
    }
    if row.set {
        ui.horizontal(|ui| {
            let catalog = if row.catalog_g > 0.0 {
                tf("Catalog {weight} · {grade}", &[("weight", &weight_text(row.catalog_g, row.unit)), ("grade", &row.grade)])
            } else {
                t("Catalog has no weight").to_owned()
            };
            ui.label(egui::RichText::new(catalog).size(theme::text::LABEL).color(theme::ink_muted()));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(ultima_egui::Button::new(t("Reset to catalog")).ghost().size(ultima_egui::Size::Sm))
                    .tip(t("Weigh this part as the catalog does again"))
                    .clicked()
                {
                    draft.cancel();
                    action = Some(WeightAction::Reset);
                }
            });
        });
    }
    action
}

/// The field a weight is typed into. Enter, or leaving the field, sets it;
/// Esc puts the old one back. A number that is not a weight keeps the field
/// open with a note under it.
fn weight_field(ui: &mut Ui, draft: &mut WeightDraft, unit: Weight) -> Option<WeightAction> {
    let mut action = None;
    let focus = std::mem::take(&mut draft.focus);
    let Some((_, text)) = draft.editing.as_mut() else { return None };
    let mut field = None;
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(t("Weight")).color(theme::ink_muted()).size(theme::text::BODY));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(egui::RichText::new(unit_suffix(unit)).monospace().size(theme::text::BODY).color(theme::ink_muted()));
            let edit = ui.add(
                ultima_egui::TextInput::new(text)
                    .size(ultima_egui::Size::Sm)
                    .width(96.0)
                    .hint(t("Weight"))
                    .id_salt("litor.inspector.weight"),
            );
            crate::ui::name(&edit, t("Part weight"));
            if focus {
                edit.request_focus();
            }
            field = Some(edit);
        });
    });
    let edit = field?;
    let (escape, enter) = ui.input(|i| (i.key_pressed(egui::Key::Escape), i.key_pressed(egui::Key::Enter)));
    if escape && (edit.lost_focus() || edit.has_focus()) {
        draft.cancel();
        return None;
    }
    if edit.lost_focus() {
        match parse_weight(text, unit) {
            Ok(grams) => {
                action = Some(WeightAction::Set(grams));
                draft.cancel();
            }
            Err(problem) => {
                draft.problem = Some(problem);
                // Enter on a number that is not a weight keeps the cursor in
                // the field, to put it right; clicking away leaves the field
                // open with the note and does not pull focus back.
                if enter {
                    draft.focus = true;
                    ui.ctx().request_repaint();
                }
            }
        }
    } else if edit.changed() {
        draft.problem = None;
    }
    if let Some(problem) = draft.problem {
        ui.add(
            egui::Label::new(egui::RichText::new(problem.note()).size(theme::text::LABEL).color(theme::warn())).wrap(),
        );
    }
    action
}

/// The footer: Duplicate, and Delete at the far side.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FooterAction {
    Duplicate,
    Delete,
}

/// Duplicate as the secondary button, Delete as a ghost one: deleting is
/// the further reach.
pub fn footer(ui: &mut Ui, duplicate: Option<&str>, delete: Option<&str>) -> Option<FooterAction> {
    let (mut dup, mut del) = (false, false);
    egui::Sides::new().show(
        ui,
        |ui| {
            dup = ui
                .add(
                    ultima_egui::Button::new(t("Duplicate"))
                        .secondary()
                        .size(ultima_egui::Size::Sm)
                        .leading_icon(lucide::COPY)
                        .enabled(duplicate.is_none()),
                )
                .tip(t("Duplicate · Cmd+D"))
                .disabled_tip(duplicate.unwrap_or_default())
                .clicked();
        },
        |ui| {
            del = ui
                .add(
                    ultima_egui::Button::new(t("Delete"))
                        .ghost()
                        .size(ultima_egui::Size::Sm)
                        .leading_icon(lucide::TRASH_2)
                        .enabled(delete.is_none()),
                )
                .tip(t("Delete · Del"))
                .disabled_tip(delete.unwrap_or_default())
                .clicked();
        },
    );
    if dup {
        Some(FooterAction::Duplicate)
    } else if del {
        Some(FooterAction::Delete)
    } else {
        None
    }
}

// ---------------------------------------------------------------------------
// Connections
// ---------------------------------------------------------------------------

/// The relations a part can have: four as `litor_build` works them out, and
/// one the builder decided. Never merged: only [`Relation::Connected`] holds
/// parts together.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Relation {
    /// Joined to nothing, with connectors stopping just short of a mate: a
    /// small move would connect it (`connect::seatings`).
    ToReview,
    /// Joined through connectors (`connect::RelationState::Confirmed`).
    Connected,
    /// Touching, with no connector holding them: the rig's contact links, and
    /// connectors close together that the engine turned down — lying side by
    /// side, or already taken (`connect::RelationState::Rejected`).
    Contact,
    /// Overlapping (`Workspace::collisions`).
    Collision,
    /// A candidate the builder said no to (`decisions::Decisions`). Kept so
    /// it is not suggested again.
    Rejected,
}

impl Relation {
    pub const ALL: [Self; 5] = [Self::ToReview, Self::Connected, Self::Contact, Self::Collision, Self::Rejected];

    pub fn heading(self) -> &'static str {
        match self {
            Self::ToReview => t("To review"),
            Self::Connected => t("Connected"),
            Self::Contact => t("Contact only"),
            Self::Collision => t("Collision"),
            Self::Rejected => t("Rejected"),
        }
    }

    fn glyph(self) -> char {
        match self {
            Self::ToReview => lucide::CIRCLE_DASHED,
            Self::Connected => lucide::LINK,
            Self::Contact => lucide::CIRCLE_DOT,
            Self::Collision => lucide::SHIELD_ALERT,
            Self::Rejected => lucide::BAN,
        }
    }

    /// Amber and red only where something needs doing, and always with the
    /// icon and the group's words beside them.
    fn colour(self) -> Color32 {
        match self {
            Self::ToReview => theme::warn(),
            Self::Collision => theme::bad(),
            _ => theme::ink_muted(),
        }
    }
}

/// What a connection row's button does.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ConnectionAction {
    /// Select the other part.
    Select(PartInstanceId),
    /// Move a part by this much, world LDU, so its connectors meet.
    Seat(PartInstanceId, [f32; 3]),
    /// No: these two do not go together. Stop suggesting it.
    Reject(PartInstanceId, PartInstanceId),
    /// Take a rejection back.
    Restore(PartInstanceId, PartInstanceId),
    /// Lock, or unlock, the connection between two parts.
    Lock(PartInstanceId, PartInstanceId, bool),
    /// Pull the first part off the second, along the studs that join them.
    Disconnect(PartInstanceId, PartInstanceId),
    /// Nudge the first part out of the second, in whole lattice steps.
    MoveApart(PartInstanceId, PartInstanceId),
}

/// A button under a connection row.
#[derive(Debug, Clone, PartialEq)]
pub struct RowButton {
    pub label: &'static str,
    /// What it will do, or, when it cannot, why not.
    pub tip: String,
    pub action: ConnectionAction,
    pub enabled: bool,
}

impl RowButton {
    pub fn new(label: &'static str, tip: impl Into<String>, action: ConnectionAction) -> Self {
        Self { label, tip: tip.into(), action, enabled: true }
    }

    /// Shown, but not available, and the tip says why.
    pub fn unavailable(label: &'static str, why: impl Into<String>, action: ConnectionAction) -> Self {
        Self { label, tip: why.into(), action, enabled: false }
    }
}

/// One relation of the selected part.
#[derive(Debug, Clone, PartialEq)]
pub struct ConnectionRow {
    pub relation: Relation,
    /// "Plate 2 x 2  #P-0150".
    pub title: String,
    /// What the engine says about it.
    pub meta: String,
    /// Clicking the row selects this part.
    pub other: Option<PartInstanceId>,
    /// Buttons under the row. The first is the row's answer and stands out;
    /// the rest are quiet.
    pub actions: Vec<RowButton>,
    /// The builder locked this connection.
    pub locked: bool,
}

/// The line at the top of the tab.
pub const CONNECTIONS_NOTE: &str =
    "Connected means joined through connectors. Touching is contact, overlapping is collision — neither holds parts together.";

/// The selected part's relations, in groups.
pub fn connections(ui: &mut Ui, rows: &[ConnectionRow]) -> Option<ConnectionAction> {
    let mut action = None;
    quiet(ui, t(CONNECTIONS_NOTE));
    if rows.is_empty() {
        ui.add_space(theme::space::XL);
        quiet(ui, t("Nothing near it: no connector, contact or overlap with another part."));
        return None;
    }
    for relation in Relation::ALL {
        let group: Vec<&ConnectionRow> = rows.iter().filter(|r| r.relation == relation).collect();
        if group.is_empty() {
            continue;
        }
        ui.add_space(theme::space::XL);
        egui::Sides::new().show(
            ui,
            |ui| theme::label(ui, relation.heading()),
            |ui| theme::label(ui, &group.len().to_string()),
        );
        ui.add_space(theme::space::XXS);
        for (index, row) in group.iter().enumerate() {
            if index >= 12 {
                quiet(ui, &tf("{n} more", &[("n", &(group.len() - 12))]));
                break;
            }
            if let Some(a) = connection_row(ui, row) {
                action = Some(a);
            }
        }
    }
    action
}

fn connection_row(ui: &mut Ui, row: &ConnectionRow) -> Option<ConnectionAction> {
    let mut action = None;
    let frame = egui::Frame::NONE
        .inner_margin(egui::Margin::symmetric(theme::space::MD as i8, theme::space::SM as i8))
        .corner_radius(theme::radius::CARD);
    let shown = frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = theme::space::XXS;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = theme::space::SM;
            glyph(ui, row.relation.glyph(), row.relation.colour());
            if row.locked {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    glyph(ui, lucide::LOCK, theme::ink_muted()).tip(t("Locked"));
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        title_label(ui, &row.title);
                    });
                });
            } else {
                title_label(ui, &row.title);
            }
        });
        quiet(ui, &row.meta);
        let head = ui.min_rect().bottom();
        if !row.actions.is_empty() {
            ui.add_space(theme::space::XS);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = theme::space::XS;
                for (index, button) in row.actions.iter().enumerate() {
                    let widget =
                        ultima_egui::Button::new(t(button.label)).size(ultima_egui::Size::Sm).enabled(button.enabled);
                    let widget = if index == 0 { widget.secondary() } else { widget.ghost() };
                    let response = ui.add(widget).tip(button.tip.as_str()).disabled_tip(button.tip.as_str());
                    if response.clicked() && button.enabled {
                        action = Some(button.action);
                    }
                }
            });
        }
        head
    });
    if let Some(other) = row.other {
        // The row selects its part from its title and its line, not from
        // its buttons: a click there is the button's.
        let mut target = shown.response.rect;
        if !row.actions.is_empty() {
            target.max.y = shown.inner;
        }
        let response = ui.interact(target, ui.scope_id().with(("litor.connection", other.0, row.relation as u8)), Sense::click());
        let name = tf("Select {what}", &[("what", &row.title)]);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
        if response.hovered() {
            ui.painter().rect_stroke(shown.response.rect, theme::radius::CARD, Stroke::new(1.0, theme::hairline_colour()), egui::StrokeKind::Inside);
        }
        if response.tip(t("Select it")).clicked() && action.is_none() {
            action = Some(ConnectionAction::Select(other));
        }
    }
    action
}

fn title_label(ui: &mut Ui, title: &str) {
    ui.add(egui::Label::new(egui::RichText::new(title).size(theme::text::BODY).color(theme::ink())).truncate());
}

/// "You rejected this on 28 Nov 2026", from Unix seconds, in UTC.
pub fn rejected_on(secs: u64) -> String {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    // Civil from days (Howard Hinnant's algorithm).
    let z = (secs / 86_400) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    tf("You rejected this on {d} {month} {y}", &[("d", &d), ("month", &t(MONTHS[(m - 1) as usize])), ("y", &y)])
}

/// How an instance is named where two of the same part must be told apart.
pub fn instance_label(id: PartInstanceId) -> String {
    format!("#P-{:04}", id.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_glyph_here_is_in_the_font() {
        let ctx = egui::Context::default();
        theme::apply(&ctx);
        let mut output = ctx.run_ui(Default::default(), |_| {});
        output.textures_delta.clear();
        let font = ultima_egui::icon_font(16.0);
        let mut glyphs: Vec<char> = Relation::ALL.iter().map(|r| r.glyph()).collect();
        glyphs.extend([
            lucide::TRIANGLE_ALERT,
            lucide::PENCIL,
            lucide::CHEVRON_DOWN,
            lucide::CHEVRON_RIGHT,
            lucide::EYE_OFF,
            lucide::EYE,
            lucide::FOCUS,
            lucide::ELLIPSIS,
            lucide::ROTATE_CCW,
            lucide::ROTATE_CW,
            lucide::COPY,
            lucide::TRASH_2,
            lucide::LOCK,
        ]);
        for glyph in glyphs {
            assert!(ctx.fonts_mut(|f| f.has_glyph(&font, glyph)), "U+{:04X} is not in the icon font", glyph as u32);
        }
    }

    #[test]
    fn the_five_relations_have_five_names_and_five_marks() {
        let names: std::collections::HashSet<_> = Relation::ALL.iter().map(|r| r.heading()).collect();
        let marks: std::collections::HashSet<_> = Relation::ALL.iter().map(|r| r.glyph()).collect();
        assert_eq!(names.len(), 5);
        assert_eq!(marks.len(), 5);
    }

    #[test]
    fn only_what_needs_doing_is_coloured() {
        // Grey chrome; amber and red only where there is something to do.
        for relation in Relation::ALL {
            let coloured = relation.colour() != theme::ink_muted();
            assert_eq!(coloured, matches!(relation, Relation::ToReview | Relation::Collision), "{relation:?}");
        }
    }

    #[test]
    fn a_rejection_says_the_day_it_was_made() {
        assert_eq!(rejected_on(0), "You rejected this on 1 Jan 1970");
        // 2026-11-28 12:00 UTC.
        assert_eq!(rejected_on(1_795_867_200), "You rejected this on 28 Nov 2026");
        assert_eq!(rejected_on(951_782_400), "You rejected this on 29 Feb 2000");
    }

    #[test]
    fn a_field_shows_no_trailing_zeros() {
        assert_eq!(trim(2.0, 2), "2");
        assert_eq!(trim(2.5, 2), "2.5");
        assert_eq!(trim(-0.25, 2), "-0.25");
        assert_eq!(trim(90.0, 0), "90");
    }

    #[test]
    fn an_instance_reads_as_its_number() {
        assert_eq!(instance_label(PartInstanceId(142)), "#P-0142");
        assert_eq!(instance_label(PartInstanceId(12345)), "#P-12345");
    }

    #[test]
    fn the_current_step_is_open_until_closed() {
        let mut state = State::default();
        assert!(state.is_open(StepId(3), true));
        assert!(!state.is_open(StepId(4), false));
        state.open.insert(StepId(3), false);
        assert!(!state.is_open(StepId(3), true));
    }
}
