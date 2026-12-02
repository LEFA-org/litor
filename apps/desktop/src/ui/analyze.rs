//! ANALYZE: the two docks, the Findings and Pose comparison tabs, and the
//! words they use.
//!
//! * **Left dock** — which model revision and pose the numbers belong to, then
//!   one row per result with a one-line value, and the caveat at the foot.
//! * **Right dock** — the selected result: a verdict, what was measured, what
//!   the numbers rest on, and one quiet line about what it means. Or, when
//!   there is no honest number to give, why not: not analyzed, analyzing,
//!   insufficient data, or out of date.
//!
//! Every number belongs to one model revision and one pose, and a number from
//! another revision is never shown next to the current one.
//!
//! This file draws; `app/p1analyze.rs` reads the model and the engine and
//! hands over plain data. Nothing here reads the model, so every piece can be
//! driven from a test.

use egui::{Align2, Color32, Rect, Response, RichText, Sense, Stroke, Ui, Vec2, pos2, vec2};
use ultima_egui::icons as lucide;

use crate::i18n::{t, tf};
use crate::settings::{Length, Weight};
use crate::theme;
use crate::ui::kit::Tip;

/// The docks' inset, left and right.
pub const PAD: f32 = theme::space::XXL;

/// The caveat every result carries.
pub const REFERENCE_ONLY: &str =
    "Reference only. Litor estimates from part data and your pose; it does not promise the real model stands or holds.";

/// A weight in the unit the builder asked for.
pub fn weight(grams: f32, unit: Weight) -> String {
    match unit {
        Weight::Gram => format!("{grams:.1} g"),
        Weight::Kilogram => format!("{:.3} kg", grams / 1000.0),
    }
}

pub fn format_weight(grams: f32) -> String {
    if grams >= 1000.0 { format!("{:.2} kg", grams / 1000.0) } else { format!("{grams:.1} g") }
}

/// A span in LDU, in the unit chosen: "142 mm", "7.1 studs".
pub fn length(ldu: f32, unit: Length) -> String {
    let (value, suffix) = unit.from_ldu(ldu);
    let decimals = match unit {
        Length::Millimetre if value.abs() >= 10.0 => 0,
        Length::Millimetre | Length::Stud | Length::Centimetre => 1,
        Length::Inch => 2,
    };
    if unit == Length::Stud {
        return tf("{n} studs", &[("n", &format!("{value:.decimals$}"))]);
    }
    format!("{value:.decimals$}{suffix}")
}

/// A signed span: "+3.1 mm" inside, "-2.0 mm" outside.
pub fn signed_length(ldu: f32, unit: Length) -> String {
    let (value, suffix) = unit.from_ldu(ldu);
    let decimals = if unit == Length::Inch { 2 } else { 1 };
    if unit == Length::Stud {
        return tf("{n} studs", &[("n", &format!("{value:+.decimals$}"))]);
    }
    format!("{value:+.decimals$}{suffix}")
}

/// Millimetres back to LDU, for a value the engine gives in millimetres.
pub fn ldu_of_mm(mm: f32) -> f32 {
    mm / litor_build::analyze::MM_PER_LDU
}

// ---------------------------------------------------------------------------
// the results
// ---------------------------------------------------------------------------

/// One result, as the navigator lists them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Kind {
    Connections,
    Collision,
    Weight,
    CentreOfMass,
    GroundContact,
    #[default]
    Stability,
    JointLoad,
}

impl Kind {
    pub const ALL: [Self; 7] = [
        Self::Connections,
        Self::Collision,
        Self::Weight,
        Self::CentreOfMass,
        Self::GroundContact,
        Self::Stability,
        Self::JointLoad,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Connections => t("Connections"),
            Self::Collision => t("Collision"),
            Self::Weight => t("Weight"),
            Self::CentreOfMass => t("Centre of mass"),
            Self::GroundContact => t("Ground contact"),
            Self::Stability => t("Stability"),
            Self::JointLoad => t("Joint load"),
        }
    }

    pub fn glyph(self) -> char {
        match self {
            Self::Connections => lucide::LINK,
            Self::Collision => lucide::SHIELD,
            Self::Weight => lucide::SCALE,
            Self::CentreOfMass => lucide::CROSSHAIR,
            Self::GroundContact => lucide::GRID_3X3,
            Self::Stability => lucide::ACTIVITY,
            Self::JointLoad => lucide::GAUGE,
        }
    }
}

/// How much a result wants a look. Amber needs a look, red is an error;
/// both only ever appear with words.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, PartialOrd, Ord)]
pub enum Tone {
    #[default]
    Neutral,
    Warn,
    Bad,
}

impl Tone {
    /// The colour for this tone, or `neutral` when it has none.
    pub fn colour(self, neutral: Color32) -> Color32 {
        match self {
            Self::Neutral => neutral,
            Self::Warn => theme::warn(),
            Self::Bad => theme::bad(),
        }
    }
}

/// One row of the navigator.
#[derive(Debug, Clone, PartialEq)]
pub struct NavRow {
    pub kind: Kind,
    /// One line under the name: "2,317 joined · 31 to review".
    pub value: String,
    /// A dot at the right when the result wants a look. The value itself
    /// stays muted either way.
    pub tone: Tone,
}

// ---------------------------------------------------------------------------
// small pieces
// ---------------------------------------------------------------------------

/// A Lucide glyph, painted centred in a box.
fn paint_glyph(ui: &Ui, rect: Rect, glyph: char, colour: Color32) {
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        glyph,
        ultima_egui::icon_font(rect.width().min(rect.height())),
        colour,
    );
}

/// A glyph inline, at the small icon size.
fn glyph(ui: &mut Ui, glyph: char, colour: Color32) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(theme::metric::ICON_SM), Sense::hover());
    paint_glyph(ui, rect, glyph, colour);
    response
}

/// Quiet words, wrapped.
pub fn quiet(ui: &mut Ui, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).size(theme::text::LABEL).color(theme::ink_muted())).wrap());
}

/// A heading over a group of rows.
fn group_label(ui: &mut Ui, text: &str) {
    ui.add_space(theme::space::XL);
    theme::label(ui, text);
    ui.add_space(theme::space::XS);
}

/// A small tag: a dot and a word on the slot grey. Amber or red only for a
/// state that wants a look.
pub fn tag(ui: &mut Ui, text: &str, tone: Tone, dot: bool) -> Response {
    let font = egui::FontId::proportional(theme::text::LABEL);
    let ink = tone.colour(theme::ink_muted());
    let galley = ui.painter().layout_no_wrap(text.to_owned(), font, ink);
    let lead = if dot { theme::space::MD } else { 0.0 };
    let size = vec2(galley.size().x + lead + theme::space::MD * 2.0, galley.size().y + theme::space::XS * 2.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    let fill = match tone {
        Tone::Neutral => theme::slot(),
        _ => tone.colour(theme::slot()).gamma_multiply(0.18),
    };
    ui.painter().rect_filled(rect, theme::radius::SWATCH, fill);
    let mut x = rect.left() + theme::space::MD;
    if dot {
        ui.painter().circle_filled(pos2(x + 2.5, rect.center().y), 2.5, ink);
        x += lead;
    }
    ui.painter().galley(pos2(x, rect.center().y - galley.size().y / 2.0), galley, ink);
    let name = text.to_owned();
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &name));
    response
}

// ---------------------------------------------------------------------------
// left dock: context, navigator, caveat
// ---------------------------------------------------------------------------

/// One entry of a context select.
#[derive(Debug, Clone, PartialEq)]
pub struct Choice {
    pub label: String,
    /// Quiet words at the right of the entry.
    pub hint: String,
    pub on: bool,
}

impl Choice {
    pub fn new(label: impl Into<String>, on: bool) -> Self {
        Self { label: label.into(), hint: String::new(), on }
    }

    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = hint.into();
        self
    }
}

/// What the context box asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContextPick {
    /// An entry of the Model select, by index.
    Model(usize),
    /// An entry of the Pose select, by index.
    Pose(usize),
}

/// What the context box shows.
#[derive(Debug, Clone, PartialEq)]
pub struct Context {
    /// "Rev 16".
    pub model: String,
    pub models: Vec<Choice>,
    /// "Takeoff", "As built".
    pub pose: String,
    pub poses: Vec<Choice>,
}

/// A select field: a glyph, the current value and a chevron, opening a menu.
/// Named `name` for a screen reader, with the value as its value.
fn field_select(ui: &mut Ui, name: &str, glyph: char, current: &str, entries: &[Choice]) -> Option<usize> {
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(vec2(width, theme::metric::ROW + theme::space::XS), Sense::click());
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    let (label, value) = (name.to_owned(), current.to_owned());
    response.widget_info(|| {
        let mut info = egui::WidgetInfo::labeled(egui::Role::ComboBox, true, &label);
        info.current_text_value = Some(value.clone());
        info
    });
    let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&response));
    let fill = if response.hovered() { theme::hover() } else { theme::canvas() };
    let edge = if open || response.hovered() { theme::edge() } else { theme::hairline_colour() };
    ui.painter().rect(rect, theme::radius::FIELD, fill, Stroke::new(1.0, edge), egui::StrokeKind::Inside);
    let icon = Rect::from_center_size(
        pos2(rect.left() + theme::space::MD + theme::metric::ICON_SM / 2.0, rect.center().y),
        Vec2::splat(theme::metric::ICON_SM),
    );
    paint_glyph(ui, icon, glyph, theme::ink_muted());
    let chevron = Rect::from_center_size(
        pos2(rect.right() - theme::space::MD - theme::metric::ICON_SM / 2.0, rect.center().y),
        Vec2::splat(theme::metric::ICON_SM),
    );
    paint_glyph(ui, chevron, if open { lucide::CHEVRON_UP } else { lucide::CHEVRON_DOWN }, theme::ink_muted());
    let left = icon.right() + theme::space::SM;
    let galley = theme::fitted(ui, current, (chevron.left() - theme::space::XS - left).max(0.0), theme::ink());
    ui.painter().galley(pos2(left, rect.center().y - galley.size().y / 2.0), galley, theme::ink());
    if response.has_focus() {
        ultima_egui::paint_focus_ring(ui, rect, theme::radius::FIELD);
    }

    let mut picked = None;
    ultima_egui::dropdown_menu(&response, width.max(200.0), |ui| {
        ui.spacing_mut().item_spacing.y = theme::space::XXS;
        egui::ScrollArea::vertical().id_salt((name, "menu")).max_height(320.0).show(ui, |ui| {
            for (index, entry) in entries.iter().enumerate() {
                let mut item = ultima_egui::MenuItem::new(&entry.label).selected(entry.on);
                if !entry.hint.is_empty() {
                    item = item.hint(&entry.hint);
                }
                if ui.add(item).clicked() {
                    picked = Some(index);
                    ui.close();
                }
            }
        });
    });
    picked
}

/// "Numbers below belong to": the Model revision and the Pose, each a select.
pub fn context_box(ui: &mut Ui, context: &Context) -> Option<ContextPick> {
    let mut picked = None;
    egui::Frame::NONE
        .fill(theme::group())
        .corner_radius(theme::radius::CARD)
        .inner_margin(egui::Margin::same(theme::space::LG as i8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = theme::space::SM;
            theme::label(ui, t("Numbers below belong to"));
            let row = |ui: &mut Ui, label: &str, add: &mut dyn FnMut(&mut Ui) -> Option<usize>| {
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2(44.0, theme::metric::ROW), Sense::hover());
                    ui.painter().text(
                        pos2(rect.left(), rect.center().y),
                        Align2::LEFT_CENTER,
                        label,
                        egui::FontId::proportional(theme::text::LABEL),
                        theme::ink_muted(),
                    );
                    add(ui)
                })
                .inner
            };
            if let Some(i) = row(ui, t("Model"), &mut |ui| {
                field_select(ui, t("Model"), lucide::LAYERS, &context.model, &context.models)
            }) {
                picked = Some(ContextPick::Model(i));
            }
            if let Some(i) = row(ui, t("Pose"), &mut |ui| {
                field_select(ui, t("Pose"), lucide::PERSON_STANDING, &context.pose, &context.poses)
            }) {
                picked = Some(ContextPick::Pose(i));
            }
        });
    picked
}

/// The results, one row each: an icon, the name and a one-line value, a dot
/// at the right when it wants a look. Returns the row clicked.
pub fn navigator(ui: &mut Ui, rows: &[NavRow], selected: Kind) -> Option<Kind> {
    let mut picked = None;
    ui.spacing_mut().item_spacing.y = theme::space::XXS;
    for row in rows {
        let on = row.kind == selected;
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), theme::metric::CARD), Sense::click());
        let name = row.kind.label();
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, name));
        // The result under the name, which the dot beside it only colours:
        // a screen reader hears "3 overlaps", not just "Collision".
        let value = row.value.clone();
        response.ctx.accesskit_node_builder(response.id, |node| node.set_description(value));
        let fill = match (on, response.hovered()) {
            (true, true) => Some(theme::pressed()),
            (true, false) => Some(theme::selected()),
            (false, true) => Some(ultima_egui::hover_fill(ui)),
            (false, false) => None,
        };
        if let Some(fill) = fill {
            ui.painter().rect_filled(rect, theme::radius::CARD, fill);
        }
        let inner = rect.shrink2(vec2(theme::space::MD, theme::space::MD));
        let icon = Rect::from_min_size(
            pos2(inner.left(), inner.center().y - theme::metric::ICON / 2.0),
            Vec2::splat(theme::metric::ICON),
        );
        paint_glyph(ui, icon, row.kind.glyph(), if on { theme::ink() } else { theme::ink_muted() });
        let left = icon.right() + theme::space::LG;
        let dot = theme::space::MD;
        let right = inner.right() - if row.tone == Tone::Neutral { 0.0 } else { dot + theme::space::SM };
        let width = (right - left).max(0.0);
        let title = theme::fitted(ui, name, width, theme::ink());
        let value = {
            let mut job = egui::text::LayoutJob::simple_singleline(
                row.value.clone(),
                egui::FontId::proportional(theme::text::LABEL),
                theme::ink_muted(),
            );
            job.wrap = egui::text::TextWrapping {
                max_width: width,
                max_rows: 1,
                break_anywhere: true,
                overflow_character: Some('…'),
            };
            ui.painter().layout_job(job)
        };
        let top = inner.center().y - (title.size().y + value.size().y + theme::space::XXS) / 2.0;
        let title_h = title.size().y;
        ui.painter().galley(pos2(left, top), title, theme::ink());
        ui.painter().galley(pos2(left, top + title_h + theme::space::XXS), value, theme::ink_muted());
        if row.tone != Tone::Neutral {
            ui.painter().circle_filled(pos2(inner.right() - 3.0, rect.center().y), 3.0, row.tone.colour(theme::ink()));
        }
        if response.has_focus() {
            ultima_egui::paint_focus_ring(ui, rect, theme::radius::CARD);
        }
        if response.clicked() {
            picked = Some(row.kind);
        }
    }
    picked
}

/// The caveat at the foot of the left dock.
pub fn caveat(ui: &mut Ui) {
    quiet(ui, t(REFERENCE_ONLY));
}

// ---------------------------------------------------------------------------
// right dock: the selected result
// ---------------------------------------------------------------------------

/// A measured value: words, or a span the mm | studs switch converts.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Text(String),
    /// A span in LDU, with words after it: "142 mm up".
    Length { ldu: f32, after: String },
    /// A signed span in LDU: "+3.1 mm".
    Signed { ldu: f32, after: String },
}

impl Value {
    pub fn text(&self, unit: Length) -> String {
        match self {
            Self::Text(text) => text.clone(),
            Self::Length { ldu, after } => format!("{}{after}", length(*ldu, unit)),
            Self::Signed { ldu, after } => format!("{}{after}", signed_length(*ldu, unit)),
        }
    }
}

/// One key and value under Measured.
#[derive(Debug, Clone, PartialEq)]
pub struct Measure {
    pub key: String,
    pub value: Value,
}

impl Measure {
    pub fn text(key: impl Into<String>, value: impl Into<String>) -> Self {
        Self { key: key.into(), value: Value::Text(value.into()) }
    }

    pub fn length(key: impl Into<String>, ldu: f32, after: impl Into<String>) -> Self {
        Self { key: key.into(), value: Value::Length { ldu, after: after.into() } }
    }

    pub fn signed(key: impl Into<String>, ldu: f32, after: impl Into<String>) -> Self {
        Self { key: key.into(), value: Value::Signed { ldu, after: after.into() } }
    }
}

/// What a number rests on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BasisKind {
    /// Measured or listed: as good as the data gets.
    Measured,
    /// Worked out from size or density: amber.
    Estimated,
    /// No data at all, so left out: amber, not red — the rest still holds.
    Missing,
    /// What the calculation takes for granted: muted.
    Assumption,
}

impl BasisKind {
    fn glyph(self) -> (char, Color32) {
        match self {
            Self::Measured => (lucide::CIRCLE_CHECK, theme::ink_muted()),
            Self::Estimated => (lucide::TRIANGLE_ALERT, theme::warn()),
            Self::Missing => (lucide::CIRCLE_X, theme::warn()),
            Self::Assumption => (lucide::INFO, theme::ink_muted()),
        }
    }
}

/// One line under Based on.
#[derive(Debug, Clone, PartialEq)]
pub struct Basis {
    pub kind: BasisKind,
    pub text: String,
}

impl Basis {
    pub fn new(kind: BasisKind, text: impl Into<String>) -> Self {
        Self { kind, text: text.into() }
    }
}

/// A way round missing data, when one exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Offer {
    EnterWeights,
    UseEstimates,
}

impl Offer {
    pub fn label(self) -> &'static str {
        match self {
            Self::EnterWeights => t("Enter weights…"),
            Self::UseEstimates => t("Use size estimates"),
        }
    }
}

/// A result with numbers behind it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Ready {
    /// The one big word or number: "Marginal", "1,420.0 g".
    pub verdict: Value,
    pub tone: Tone,
    /// "Medium confidence", when the result rests on data that varies.
    pub confidence: Option<String>,
    pub measured: Vec<Measure>,
    pub based_on: Vec<Basis>,
    /// One quiet line about what it means.
    pub note: Option<String>,
    /// Whether the viewport is showing it now.
    pub shown: bool,
    /// The parts it is about, one row each with the way to them.
    pub list: Option<PartList>,
    /// A second list under the first, its rows numbered on from the first's
    /// for [`ResultAction::GoTo`].
    pub also: Option<PartList>,
}

/// The parts a result is about: a heading, a row each, and how many more
/// there are than are listed.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PartList {
    pub title: String,
    pub rows: Vec<ListRow>,
    pub more: usize,
}

/// One row: what it is, and a quiet line about it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ListRow {
    pub title: String,
    pub detail: String,
    /// A share drawn as a bar under the title, with its percentage.
    pub meter: Option<Meter>,
}

/// A share of something, as a bar: how much of what a joint is estimated to
/// hold it is holding.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Meter {
    /// 1 is all of it. More is drawn as a full bar, and the number says by
    /// how much.
    pub ratio: f32,
}

impl Meter {
    /// Half of it and more wants a look; all of it and more may not hold.
    pub const HIGH: f32 = 0.5;

    pub fn tone(self) -> Tone {
        if self.ratio >= 1.0 {
            Tone::Bad
        } else if self.ratio >= Self::HIGH {
            Tone::Warn
        } else {
            Tone::Neutral
        }
    }

    /// "62%".
    pub fn percent(self) -> String {
        format!("{:.0}%", (self.ratio * 100.0).max(0.0))
    }

    /// The bar's colour: green while it is low, amber when high, red over.
    pub fn colour(self) -> Color32 {
        self.tone().colour(theme::good())
    }
}

/// A meter: the bar, and the percentage at its right in the bar's colour.
pub fn meter(ui: &mut Ui, m: Meter) -> Response {
    let font = egui::FontId::proportional(theme::text::LABEL);
    let text = m.percent();
    let galley = ui.painter().layout_no_wrap(text.clone(), font, m.colour());
    let width = ui.available_width().max(galley.size().x + 40.0);
    let (rect, response) = ui.allocate_exact_size(vec2(width, galley.size().y), Sense::hover());
    let label_w = galley.size().x + theme::space::SM;
    let track = Rect::from_min_max(
        pos2(rect.left(), rect.center().y - 2.0),
        pos2((rect.right() - label_w).max(rect.left()), rect.center().y + 2.0),
    );
    ui.painter().rect_filled(track, theme::radius::PILL, theme::slot());
    let filled = Rect::from_min_max(track.min, pos2(track.left() + track.width() * m.ratio.clamp(0.0, 1.0), track.bottom()));
    ui.painter().rect_filled(filled, theme::radius::PILL, m.colour());
    ui.painter().galley(pos2(rect.right() - galley.size().x, rect.top()), galley, m.colour());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ProgressIndicator, true, &text));
    response
}

impl Default for Value {
    fn default() -> Self {
        Self::Text(String::new())
    }
}

/// What the result dock says.
#[derive(Debug, Clone, PartialEq)]
pub enum Body {
    /// Not worked out. `run` is false when there is nothing to run yet.
    NotAnalyzed { why: String, run: bool },
    /// Being worked out.
    Analyzing { step: String, progress: Option<f32>, cancel: bool },
    /// Cannot be worked out honestly: what is missing, and the ways round it
    /// that exist.
    Insufficient { why: String, missing: Vec<Basis>, offers: Vec<Offer> },
    /// Worked out for an earlier revision. The old numbers are not shown.
    OutOfDate { was: String, now: String },
    Ready(Ready),
}

impl Body {
    /// The tag beside the title, for every state but a ready one.
    pub fn tag(&self) -> Option<(&'static str, Tone)> {
        match self {
            Self::NotAnalyzed { .. } => Some((t("Not analyzed"), Tone::Neutral)),
            Self::Analyzing { .. } => Some((t("Analyzing"), Tone::Neutral)),
            Self::Insufficient { .. } => Some((t("Insufficient data"), Tone::Warn)),
            Self::OutOfDate { .. } => Some((t("Out of date"), Tone::Neutral)),
            Self::Ready(_) => None,
        }
    }
}

/// What the result dock asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResultAction {
    Run,
    Cancel,
    Recompute,
    ShowInViewport,
    Offer(Offer),
    /// Select what row `n` of the list is about, and frame it.
    GoTo(usize),
}

/// The dock's title and the line under it.
#[derive(Debug, Clone, PartialEq)]
pub struct Header {
    pub title: String,
    /// "Rev 16 · Takeoff · computed 3 min ago".
    pub meta: String,
}

/// The More menu: the units the numbers are shown in.
fn units_menu(ui: &mut Ui, units: &mut crate::settings::Analyze) {
    let more = ui.add(ultima_egui::IconButton::new(lucide::ELLIPSIS, t("Units")).size(ultima_egui::Size::Sm));
    ultima_egui::dropdown_menu(&more, 200.0, |ui| {
        theme::label(ui, t("Length"));
        for unit in Length::ALL {
            if ui.add(ultima_egui::MenuItem::new(unit.label()).selected(units.length == unit)).clicked() {
                units.length = unit;
                ui.close();
            }
        }
        ultima_egui::menu_separator(ui);
        theme::label(ui, t("Weight"));
        for unit in Weight::ALL {
            if ui.add(ultima_egui::MenuItem::new(unit.label()).selected(units.weight == unit)).clicked() {
                units.weight = unit;
                ui.close();
            }
        }
        ultima_egui::menu_separator(ui);
        quiet(ui, t("Changes the display only. Stored values stay in LDU and grams."));
    });
}

/// The title row: the result's name, a state tag when it is not ready, and
/// the units menu.
fn title_row(ui: &mut Ui, header: &Header, body: &Body, units: &mut crate::settings::Analyze) {
    egui::Sides::new().shrink_left().truncate().show(
        ui,
        |ui| {
            ui.add(
                egui::Label::new(RichText::new(&header.title).size(theme::text::TITLE).color(theme::ink())).truncate(),
            );
        },
        |ui| {
            units_menu(ui, units);
            if let Some((text, tone)) = body.tag() {
                tag(ui, text, tone, true);
            }
        },
    );
}

/// The verdict: one big word or number, coloured only when it wants a look,
/// and the confidence tag beside it.
fn verdict(ui: &mut Ui, ready: &Ready, unit: Length) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = theme::space::MD;
        ui.label(
            RichText::new(ready.verdict.text(unit))
                .size(ultima_egui::tokens::typography::H5.size)
                .strong()
                .color(ready.tone.colour(theme::ink())),
        );
        if let Some(confidence) = &ready.confidence {
            ui.add_space(theme::space::XXS);
            tag(ui, confidence, Tone::Neutral, false);
        }
    });
}

/// "Measured", with the mm | studs switch at the right.
fn measured(ui: &mut Ui, rows: &[Measure], unit: &mut Length) {
    ui.add_space(theme::space::XL);
    ui.horizontal(|ui| {
        theme::label(ui, t("Measured"));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.allocate_ui(vec2(96.0, theme::metric::ROW + 6.0), |ui| {
                theme::segmented(ui, unit, &[Length::Millimetre, Length::Stud], |u| match u {
                    Length::Stud => t("studs"),
                    _ => "mm",
                });
            });
        });
    });
    ui.add_space(theme::space::XS);
    for row in rows {
        theme::kv(ui, &row.key, &row.value.text(*unit));
    }
}

/// "Based on": what the numbers rest on, each with its mark.
fn based_on(ui: &mut Ui, rows: &[Basis]) {
    if rows.is_empty() {
        return;
    }
    group_label(ui, t("Based on"));
    for row in rows {
        basis_line(ui, row);
    }
}

fn basis_line(ui: &mut Ui, row: &Basis) {
    let (mark, colour) = row.kind.glyph();
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = theme::space::SM;
        glyph(ui, mark, colour);
        ui.add(egui::Label::new(RichText::new(&row.text).size(theme::text::LABEL).color(theme::ink())).wrap());
    });
}

/// The parts a result is about, each with Go to.
fn part_list(ui: &mut Ui, list: &PartList) -> Option<usize> {
    if list.rows.is_empty() {
        return None;
    }
    group_label(ui, &list.title);
    list_rows(ui, list)
}

/// The rows of a list without its heading, each with Go to. Returns the row
/// whose Go to was clicked.
pub fn list_rows(ui: &mut Ui, list: &PartList) -> Option<usize> {
    let mut picked = None;
    for (index, row) in list.rows.iter().enumerate() {
        ui.push_id(("litor.analyze.list", index), |ui| {
            egui::Sides::new().shrink_left().truncate().show(
                ui,
                |ui| {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.add(egui::Label::new(RichText::new(&row.title).size(theme::text::LABEL).color(theme::ink())).truncate());
                        if let Some(m) = row.meter {
                            ui.add_space(theme::space::XXS);
                            meter(ui, m);
                        }
                        if !row.detail.is_empty() {
                            ui.add(
                                egui::Label::new(RichText::new(&row.detail).size(theme::text::LABEL).color(theme::ink_muted()))
                                    .truncate(),
                            );
                        }
                    });
                },
                |ui| {
                    let go = ui
                        .add(ultima_egui::Button::new(t("Go to")).ghost().size(ultima_egui::Size::Sm))
                        .tip(t("Select these parts and frame them"));
                    if go.clicked() {
                        picked = Some(index);
                    }
                },
            );
        });
    }
    if list.more > 0 {
        quiet(ui, &tf("and {n} more", &[("n", &list.more)]));
    }
    picked
}

/// One quiet line instead of a banner: a mark when it wants a look, and the
/// words.
fn note(ui: &mut Ui, text: &str, tone: Tone) {
    ui.add_space(theme::space::XL);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = theme::space::SM;
        if tone != Tone::Neutral {
            glyph(ui, lucide::TRIANGLE_ALERT, tone.colour(theme::ink_muted()));
        }
        quiet(ui, text);
    });
}

/// Everything but a ready result: why there are no numbers, and what to do.
pub fn state(ui: &mut Ui, body: &Body) -> Option<ResultAction> {
    let mut action = None;
    match body {
        Body::NotAnalyzed { why, run } => {
            quiet(ui, why);
            if *run {
                ui.add_space(theme::space::MD);
                if ui
                    .add(ultima_egui::Button::new(t("Run analysis")).secondary().size(ultima_egui::Size::Sm).leading_icon(lucide::PLAY))
                    .clicked()
                {
                    action = Some(ResultAction::Run);
                }
            }
        }
        Body::Analyzing { step, progress, cancel } => {
            ui.add_space(theme::space::XS);
            match progress {
                Some(p) => ui.add(ultima_egui::Progress::new(*p)),
                None => ui.add(ultima_egui::Progress::indeterminate()),
            };
            ui.add_space(theme::space::XS);
            quiet(ui, step);
            if *cancel {
                ui.add_space(theme::space::SM);
                if ui.add(ultima_egui::Button::new(t("Cancel")).ghost().size(ultima_egui::Size::Sm)).clicked() {
                    action = Some(ResultAction::Cancel);
                }
            }
        }
        Body::Insufficient { why, missing, offers } => {
            quiet(ui, why);
            ui.add_space(theme::space::SM);
            for row in missing {
                basis_line(ui, row);
            }
            if !offers.is_empty() {
                ui.add_space(theme::space::MD);
                ui.horizontal_wrapped(|ui| {
                    for (index, offer) in offers.iter().enumerate() {
                        let button = ultima_egui::Button::new(offer.label()).size(ultima_egui::Size::Sm);
                        let button = if index == 0 { button.secondary() } else { button.ghost() };
                        if ui.add(button).clicked() {
                            action = Some(ResultAction::Offer(*offer));
                        }
                    }
                });
            }
        }
        Body::OutOfDate { was, now } => {
            quiet(ui, &tf("Last computed for {was} · the model is now {now}.", &[("was", was), ("now", now)]));
            quiet(ui, &tf("The {was} numbers are hidden rather than shown next to {now}.", &[("was", was), ("now", now)]));
            ui.add_space(theme::space::MD);
            if ui
                .add(
                    ultima_egui::Button::new(tf("Recompute for {now}", &[("now", now)]))
                        .secondary()
                        .size(ultima_egui::Size::Sm)
                        .leading_icon(lucide::REFRESH_CW),
                )
                .clicked()
            {
                action = Some(ResultAction::Recompute);
            }
        }
        Body::Ready(_) => {}
    }
    action
}

/// The footer of a ready result: Show in viewport, and Recompute.
pub fn result_footer(ui: &mut Ui, shown: bool) -> Option<ResultAction> {
    let (mut show, mut recompute) = (false, false);
    egui::Sides::new().show(
        ui,
        |ui| {
            let label = if shown { t("Shown in viewport") } else { t("Show in viewport") };
            show = ui
                .add(ultima_egui::Button::new(label).ghost().size(ultima_egui::Size::Sm).leading_icon(lucide::SCAN))
                .tip(t("Draw this result over the model and frame it"))
                .clicked();
        },
        |ui| {
            recompute = ui
                .add(
                    ultima_egui::Button::new(t("Recompute"))
                        .secondary()
                        .size(ultima_egui::Size::Sm)
                        .leading_icon(lucide::REFRESH_CW),
                )
                .tip(t("Work this result out again for the model and pose above"))
                .clicked();
        },
    );
    if show {
        Some(ResultAction::ShowInViewport)
    } else if recompute {
        Some(ResultAction::Recompute)
    } else {
        None
    }
}

/// The selected result, the whole dock: the title, the verdict or the state,
/// and the footer pinned to the bottom when there are numbers.
pub fn result_dock(ui: &mut Ui, header: &Header, body: &Body, units: &mut crate::settings::Analyze) -> Option<ResultAction> {
    let pad = PAD as i8;
    let mut action = None;
    egui::Frame::NONE
        .inner_margin(egui::Margin { left: pad, right: pad, top: theme::space::XL as i8, bottom: 0 })
        .show(ui, |ui| {
            title_row(ui, header, body, units);
            if let Body::Ready(ready) = body {
                ui.add_space(theme::space::XS);
                verdict(ui, ready, units.length);
            }
            ui.add(egui::Label::new(RichText::new(&header.meta).size(theme::text::LABEL).color(theme::ink_muted())).truncate());
            ui.add_space(theme::space::MD);
        });
    theme::hairline(ui);

    // The footer as tall as it was drawn last frame: the estimate left out
    // its hairline and the spacing around it, and the buttons ran under the
    // status bar.
    let footer_id = ui.scope_id().with("litor.analyze.result.footer");
    let footer = if matches!(body, Body::Ready(_)) {
        ui.data(|d| d.get_temp::<f32>(footer_id)).unwrap_or(theme::metric::FIELD + theme::space::MD * 2.0)
    } else {
        0.0
    };
    let height = (ui.available_height() - footer).max(0.0);
    egui::ScrollArea::vertical()
        .id_salt("litor.analyze.result")
        .max_height(height)
        .min_scrolled_height(height)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            egui::Frame::NONE
                .inner_margin(egui::Margin { left: pad, right: pad, top: theme::space::SM as i8, bottom: pad })
                .show(ui, |ui| match body {
                    Body::Ready(ready) => {
                        if !ready.measured.is_empty() {
                            measured(ui, &ready.measured, &mut units.length);
                        }
                        based_on(ui, &ready.based_on);
                        if let Some(list) = &ready.list
                            && let Some(row) = part_list(ui, list)
                        {
                            action = Some(ResultAction::GoTo(row));
                        }
                        if let Some(also) = &ready.also
                            && let Some(row) = part_list(ui, also)
                        {
                            let before = ready.list.as_ref().map_or(0, |l| l.rows.len());
                            action = Some(ResultAction::GoTo(before + row));
                        }
                        if let Some(text) = &ready.note {
                            note(ui, text, ready.tone);
                        }
                    }
                    _ => {
                        ui.add_space(theme::space::MD);
                        action = state(ui, body);
                    }
                });
        });

    if let Body::Ready(ready) = body {
        let top = ui.cursor().top();
        theme::hairline(ui);
        let drawn = egui::Frame::NONE
            .inner_margin(egui::Margin::symmetric(pad, theme::space::MD as i8))
            .show(ui, |ui| {
                if let Some(a) = result_footer(ui, ready.shown) {
                    action = Some(a);
                }
            });
        let used = drawn.response.rect.bottom() - top;
        if (used - footer).abs() > 0.5 {
            ui.data_mut(|d| d.insert_temp(footer_id, used));
            ui.ctx().request_repaint();
        }
    }
    action
}

// ---------------------------------------------------------------------------
// bottom panel: Findings and Pose comparison
// ---------------------------------------------------------------------------

/// One finding: what wants a look, in words, and the way to it.
#[derive(Debug, Clone, PartialEq)]
pub struct FindingRow {
    pub tone: Tone,
    pub title: String,
    pub detail: String,
    /// "Go to", "Review".
    pub action: &'static str,
}

/// The Findings tab: a row per finding. Returns the row whose action was
/// clicked.
pub fn findings(ui: &mut Ui, rows: &[FindingRow]) -> Option<usize> {
    let mut picked = None;
    egui::ScrollArea::vertical().id_salt("litor.analyze.findings").auto_shrink([false, true]).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for (index, row) in rows.iter().enumerate() {
            ui.push_id(("litor.analyze.finding", index), |ui| {
                let width = ui.available_width();
                ui.allocate_ui_with_layout(
                    vec2(width, theme::metric::FIELD + theme::space::XS),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.spacing_mut().item_spacing.x = theme::space::MD;
                        let mark = match row.tone {
                            Tone::Bad => lucide::CIRCLE_X,
                            Tone::Warn => lucide::TRIANGLE_ALERT,
                            Tone::Neutral => lucide::INFO,
                        };
                        glyph(ui, mark, row.tone.colour(theme::ink_muted()));
                        let title_w = (width * 0.32).clamp(160.0, 280.0);
                        ui.allocate_ui_with_layout(
                            vec2(title_w, theme::metric::ROW),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                ui.set_width(title_w);
                                ui.add(
                                    egui::Label::new(RichText::new(&row.title).size(theme::text::BODY).strong().color(theme::ink()))
                                        .truncate(),
                                );
                            },
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let go = ui.add(
                                ultima_egui::Button::new(row.action)
                                    .ghost()
                                    .size(ultima_egui::Size::Sm)
                                    .trailing_icon(lucide::ARROW_RIGHT),
                            );
                            if go.clicked() {
                                picked = Some(index);
                            }
                            ui.add(
                                egui::Label::new(RichText::new(&row.detail).size(theme::text::LABEL).color(theme::ink_muted()))
                                    .truncate(),
                            );
                        });
                    },
                );
            });
        }
    });
    picked
}

/// One pose in the comparison.
#[derive(Debug, Clone, PartialEq)]
pub struct PoseLine {
    pub name: String,
    /// The pose the numbers in the docks belong to.
    pub current: bool,
    pub margin: String,
    pub tone: Tone,
    pub centre: String,
    pub moved: String,
    pub note: String,
}

/// Poses side by side: margin, centre of mass, how far it moved, a note.
pub fn pose_table(ui: &mut Ui, lines: &[PoseLine]) {
    egui::ScrollArea::vertical().id_salt("litor.analyze.poses").auto_shrink([false, true]).show(ui, |ui| {
        egui::Grid::new("litor.analyze.pose_table")
            .num_columns(5)
            .spacing(vec2(theme::space::XXL * 2.0, theme::space::MD))
            .show(ui, |ui| {
                for heading in ["Pose", "Stability margin", "Centre of mass", "Moved", "Note"] {
                    theme::label(ui, t(heading));
                }
                ui.end_row();
                for line in lines {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&line.name).size(theme::text::BODY).color(theme::ink()));
                        if line.current {
                            tag(ui, t("Current"), Tone::Neutral, false);
                        }
                    });
                    ui.label(RichText::new(&line.margin).size(theme::text::LABEL).color(line.tone.colour(theme::ink())));
                    ui.label(RichText::new(&line.centre).size(theme::text::LABEL).color(theme::ink()));
                    ui.label(RichText::new(&line.moved).size(theme::text::LABEL).color(theme::ink()));
                    ui.label(RichText::new(&line.note).size(theme::text::LABEL).color(theme::ink_muted()));
                    ui.end_row();
                }
            });
    });
}

// ---------------------------------------------------------------------------
// viewport
// ---------------------------------------------------------------------------

/// The chip beside the centre of mass: its name, and how high and heavy.
/// Amber only while the result is a warning.
pub fn paint_com_label(painter: &egui::Painter, at: egui::Pos2, title: &str, under: &str, tone: Tone) {
    let ink = tone.colour(theme::ink());
    let title_g = painter.layout_no_wrap(title.to_owned(), egui::FontId::proportional(theme::text::LABEL), ink);
    let under_g = painter.layout_no_wrap(under.to_owned(), egui::FontId::proportional(theme::text::LABEL), theme::ink_muted());
    let w = title_g.size().x.max(under_g.size().x) + theme::space::MD * 2.0;
    let h = title_g.size().y + under_g.size().y + theme::space::SM * 2.0;
    let rect = Rect::from_min_size(at + vec2(theme::space::XL, -h / 2.0), vec2(w, h));
    painter.rect(rect, theme::radius::FIELD, theme::raised(), Stroke::new(1.0, theme::hairline_colour()), egui::StrokeKind::Inside);
    let title_h = title_g.size().y;
    painter.galley(rect.min + vec2(theme::space::MD, theme::space::SM), title_g, ink);
    painter.galley(rect.min + vec2(theme::space::MD, theme::space::SM + title_h), under_g, theme::ink_muted());
}

/// The small legend at the bottom right of the viewport.
pub fn paint_legend(painter: &egui::Painter, corner: egui::Pos2, com: Tone) {
    let font = egui::FontId::proportional(theme::text::LABEL);
    let items = [
        (lucide::CROSSHAIR, t("Centre of mass"), com.colour(theme::ink())),
        (lucide::SQUARE_DASHED, t("Support area"), theme::ink()),
    ];
    let galleys: Vec<_> =
        items.iter().map(|(_, text, _)| painter.layout_no_wrap((*text).to_owned(), font.clone(), theme::ink_muted())).collect();
    let icon = theme::metric::ICON_SM;
    let gap = theme::space::SM;
    let width: f32 = galleys.iter().map(|g| icon + gap + g.size().x).sum::<f32>()
        + theme::space::XL * (items.len() as f32 - 1.0)
        + theme::space::XL * 2.0;
    let height = theme::metric::ROW + theme::space::XS * 2.0;
    let rect = Rect::from_min_size(corner - vec2(width, height), vec2(width, height));
    painter.rect(rect, theme::radius::BAR, theme::panel(), Stroke::new(1.0, theme::hairline_colour()), egui::StrokeKind::Inside);
    let mut x = rect.left() + theme::space::XL;
    for ((mark, _, colour), galley) in items.iter().zip(galleys) {
        let r = Rect::from_min_size(pos2(x, rect.center().y - icon / 2.0), Vec2::splat(icon));
        painter.text(r.center(), Align2::CENTER_CENTER, *mark, ultima_egui::icon_font(icon), *colour);
        x = r.right() + gap;
        let w = galley.size().x;
        painter.galley(pos2(x, rect.center().y - galley.size().y / 2.0), galley, theme::ink_muted());
        x += w + theme::space::XL;
    }
}

/// The chip at the support edge while the balance is a warning: how far the
/// centre of mass is from it.
pub fn paint_edge_chip(painter: &egui::Painter, at: egui::Pos2, text: &str, tone: Tone) {
    let ink = tone.colour(theme::ink());
    let galley = painter.layout_no_wrap(text.to_owned(), egui::FontId::proportional(theme::text::LABEL), ink);
    let icon = theme::metric::ICON_SM;
    let size = vec2(icon + theme::space::SM + galley.size().x + theme::space::MD * 2.0, galley.size().y + theme::space::SM * 2.0);
    let rect = Rect::from_min_size(at + vec2(theme::space::MD, theme::space::MD), size);
    painter.rect(rect, theme::radius::FIELD, theme::raised(), Stroke::new(1.0, ink.gamma_multiply(0.6)), egui::StrokeKind::Inside);
    let r = Rect::from_min_size(pos2(rect.left() + theme::space::MD, rect.center().y - icon / 2.0), Vec2::splat(icon));
    painter.text(r.center(), Align2::CENTER_CENTER, lucide::TRIANGLE_ALERT, ultima_egui::icon_font(icon), ink);
    painter.galley(pos2(r.right() + theme::space::SM, rect.center().y - galley.size().y / 2.0), galley, ink);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lengths_read_in_the_unit_chosen() {
        // 355 LDU is 142 mm, 17.75 studs.
        assert_eq!(length(355.0, Length::Millimetre), "142 mm");
        assert_eq!(length(355.0, Length::Stud), "17.8 studs");
        assert_eq!(length(7.75, Length::Millimetre), "3.1 mm");
        assert_eq!(signed_length(ldu_of_mm(3.1), Length::Millimetre), "+3.1 mm");
        assert_eq!(signed_length(ldu_of_mm(-2.0), Length::Millimetre), "-2.0 mm");
    }

    #[test]
    fn only_a_state_without_numbers_carries_a_tag() {
        assert_eq!(Body::NotAnalyzed { why: String::new(), run: false }.tag(), Some(("Not analyzed", Tone::Neutral)));
        assert_eq!(
            Body::Insufficient { why: String::new(), missing: vec![], offers: vec![] }.tag(),
            Some(("Insufficient data", Tone::Warn))
        );
        assert_eq!(Body::Ready(Ready::default()).tag(), None);
    }

    #[test]
    fn every_result_has_its_own_glyph_and_name() {
        let mut glyphs: Vec<char> = Kind::ALL.iter().map(|k| k.glyph()).collect();
        glyphs.sort_unstable();
        glyphs.dedup();
        assert_eq!(glyphs.len(), Kind::ALL.len());
    }
}
