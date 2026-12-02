//! The shell: the top bar, the workspace rail, the status bar and the bottom
//! panel — the frame every workspace sits in and none of them owns.
//!
//! Drawn to the design's shell board and its calm rules: grey chrome, orange
//! only for what is selected or current, amber and red only with words, one
//! line of health in the status bar, and a bottom panel that starts closed
//! unless the workspace is about what it holds (POSE's poses, ANALYZE's
//! findings).
//!
//! The pieces that hold no app state are free functions, so a test can drive
//! them without a GPU: see `tests/ui_shell.rs`.

use std::time::{Duration, Instant};

use egui::{Color32, Rect, RichText, Sense, Stroke, Vec2, vec2};
use ultima_egui::icons as lucide;

use super::command::Command;
use super::window_frame::WindowChrome;
use super::{LitorApp, Pending, Tab};
use crate::i18n::{plural, t, tf};
use crate::icon::Icon;
use crate::status::{Kind, SaveState};
use crate::theme;
use crate::ui::kit::Tip;

/// The title bar.
pub const TOP_BAR: f32 = theme::metric::TOP_BAR;
/// The status bar along the bottom edge: one control high.
pub const STATUS_BAR: f32 = theme::metric::ROW;
/// The bottom panel's tab row, which is all of it while it is closed.
pub const TAB_ROW: f32 = 36.0;
/// The logo's tile, and the mark inside it.
const LOGO_TILE: f32 = 28.0;
const LOGO_MARK: f32 = 16.0;
/// Where the window's traffic lights start, from the left edge. They are
/// centred on the bar's height by `crate::macos`.
pub const TRAFFIC_LIGHTS_INSET: f32 = 20.0;
/// The air between the last traffic light and the mark.
const AFTER_TRAFFIC_LIGHTS: f32 = 16.0;
/// Where the mark starts when the lights could not be measured (the first
/// frame, full screen): three 14 pt buttons 23 pt apart, as macOS has drawn
/// them so far, then the same air.
const TRAFFIC_LIGHTS_ROOM: f32 = TRAFFIC_LIGHTS_INSET + 2.0 * 23.0 + 14.0 + AFTER_TRAFFIC_LIGHTS;
/// One workspace in the rail: the mark over its name.
const RAIL_ITEM: Vec2 = vec2(48.0, 48.0);
/// The bottom panel when it is open, before anyone drags it.
const BOTTOM_DEFAULT: f32 = 188.0;
/// How long the status bar shows a new message before the Logs tab is the
/// only place it is. A failure stays longer: it is the one worth reading.
const MESSAGE_FOR: Duration = Duration::from_secs(6);
const ERROR_FOR: Duration = Duration::from_secs(15);
/// How long the model must sit still before the health line re-runs the
/// collision test.
const SETTLE: Duration = Duration::from_millis(750);
/// The widest the status bar's message gets before it is cut with "…".
const STATUS_MESSAGE: f32 = 440.0;

/// What the rail's Feedback button opens.
pub const FEEDBACK_TIP: &str = "Feedback · comments on this model from LEFA";

// ---------------------------------------------------------------------------
// the bottom panel's tabs
// ---------------------------------------------------------------------------

/// A tab of the bottom panel. Which ones a workspace has is [`tabs_for`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BottomTab {
    Steps,
    Revisions,
    Logs,
    Poses,
    Findings,
    PoseComparison,
    Shots,
    RenderQueue,
    /// INSTRUCTIONS: what the checks found in the document.
    Validation,
}

impl BottomTab {
    pub fn label(self) -> &'static str {
        match self {
            Self::Steps => t("Steps"),
            Self::Revisions => t("Revisions"),
            Self::Logs => t("Logs"),
            Self::Poses => t("Poses"),
            Self::Findings => t("Findings"),
            Self::PoseComparison => t("Pose comparison"),
            Self::Shots => t("Shots"),
            Self::RenderQueue => t("Render queue"),
            Self::Validation => t("Validation"),
        }
    }
}

/// The bottom panel's tabs in a workspace, first one first.
pub fn tabs_for(tab: Tab) -> &'static [BottomTab] {
    use BottomTab::*;
    match tab {
        Tab::Build => &[Steps, Revisions, Logs],
        Tab::Pose => &[Poses, Revisions, Logs],
        Tab::Analyze => &[Findings, PoseComparison, Logs],
        Tab::Photo => &[Shots, RenderQueue, Logs],
        Tab::Instructions => &[Validation, Logs],
    }
}

/// Whether the bottom panel starts open. Closed unless the workspace is
/// about what it holds: POSE is about poses, ANALYZE about findings.
pub fn open_by_default(tab: Tab) -> bool {
    matches!(tab, Tab::Pose | Tab::Analyze)
}

fn slot(tab: Tab) -> usize {
    match tab {
        Tab::Build => 0,
        Tab::Pose => 1,
        Tab::Analyze => 2,
        Tab::Photo => 3,
        Tab::Instructions => 4,
    }
}

/// What the shell remembers between frames: per workspace, whether the
/// bottom panel is open and which tab it shows.
#[derive(Debug)]
pub struct Shell {
    open: [bool; 5],
    chosen: [BottomTab; 5],
    /// The last save failed and nothing has been saved since.
    save_failed: bool,
    /// The model revision last seen, and since when it has not changed.
    stable: (u64, Instant),
    /// The collision count as last worked out.
    collisions: usize,
    /// How many findings the status bar showed this frame.
    findings: usize,
    /// Where the window's last traffic light ends, in the bar's points, as
    /// `crate::macos` measured it this frame. `None` where nothing was
    /// measured: not macOS, full screen, a headless run.
    pub(super) lights_end: Option<f32>,
    /// The last press in the top bar landed on one of its controls, not on
    /// the bar: a drag from it must not move the window.
    press_on_control: bool,
}

impl Default for Shell {
    fn default() -> Self {
        Self {
            open: Tab::ALL.map(open_by_default),
            chosen: Tab::ALL.map(|t| tabs_for(t)[0]),
            save_failed: false,
            stable: (u64::MAX, Instant::now()),
            collisions: 0,
            findings: 0,
            lights_end: None,
            press_on_control: false,
        }
    }
}

impl Shell {
    pub fn is_open(&self, tab: Tab) -> bool {
        self.open[slot(tab)]
    }

    pub fn set_open(&mut self, tab: Tab, open: bool) {
        self.open[slot(tab)] = open;
    }

    pub fn chosen(&self, tab: Tab) -> BottomTab {
        let chosen = self.chosen[slot(tab)];
        if tabs_for(tab).contains(&chosen) { chosen } else { tabs_for(tab)[0] }
    }

    /// Open the panel on this tab.
    pub fn show(&mut self, tab: Tab, which: BottomTab) {
        self.chosen[slot(tab)] = which;
        self.open[slot(tab)] = true;
    }
}

// ---------------------------------------------------------------------------
// health
// ---------------------------------------------------------------------------

/// Something about the model that wants a look.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    /// Joints the rig is not sure of.
    Review,
    /// Pairs of parts whose bodies run into each other.
    Collisions,
    /// Parts the library here does not have, drawn as markers.
    Placeholders,
    /// What was off about the project file when it was opened, until the
    /// list has been looked at (`app/file_notes.rs`).
    FileNotes,
    /// Parts with nothing under them.
    Unsupported,
    /// The model is in more than one piece.
    Groups,
    /// It does not stand.
    TipsOver,
}

/// One thing that wants a look, and how many of it there are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Finding {
    pub look: Look,
    pub count: usize,
}

impl Finding {
    /// The few words the status bar has room for.
    pub fn short(self) -> String {
        let n = self.count;
        match self.look {
            Look::Review => tf("{n} to review", &[("n", &super::thousands(n as u64))]),
            Look::Collisions => plural(n, "{n} collision", "{n} collisions"),
            Look::Placeholders => plural(n, "{n} placeholder", "{n} placeholders"),
            Look::FileNotes => plural(n, "{n} file note", "{n} file notes"),
            Look::Unsupported => tf("{n} unsupported", &[("n", &super::thousands(n as u64))]),
            Look::Groups => tf("{n} separate groups", &[("n", &n)]),
            Look::TipsOver => t("tips over").into(),
        }
    }

    /// The sentence a list has room for.
    pub fn long(self) -> String {
        let n = self.count;
        match self.look {
            Look::Review => plural(n, "{n} joint to review", "{n} joints to review"),
            Look::Collisions => plural(n, "{n} pair of parts colliding", "{n} pairs of parts colliding"),
            Look::Placeholders => plural(n, "{n} part shown as a placeholder", "{n} parts shown as placeholders"),
            Look::FileNotes => plural(n, "{n} note about the opened file", "{n} notes about the opened file"),
            Look::Unsupported => plural(n, "{n} part with nothing under it", "{n} parts with nothing under them"),
            Look::Groups => tf("The model is in {n} separate groups", &[("n", &n)]),
            Look::TipsOver => t("The model tips over").into(),
        }
    }

    /// What a click on it does, as the button says it.
    pub fn action(self) -> &'static str {
        match self.look {
            Look::Review => t("Open rig review"),
            Look::Collisions => t("Show collisions"),
            Look::Placeholders => t("Why"),
            Look::FileNotes => t("Show list"),
            Look::Unsupported | Look::Groups | Look::TipsOver => t("Open in Analyze"),
        }
    }
}

/// How many findings the health line names before it counts the rest.
const HEALTH_NAMED: usize = 2;

/// The health line's words: "31 to review · 2 collisions", or nothing when
/// nothing wants a look. Past two it counts the rest: "372 collisions · 25
/// placeholders · 3 more" — the list a click opens has them all.
pub fn health_text(findings: &[Finding]) -> Option<String> {
    if findings.is_empty() {
        return None;
    }
    let mut words: Vec<String> = findings.iter().take(HEALTH_NAMED).map(|f| f.short()).collect();
    let rest = findings.len().saturating_sub(HEALTH_NAMED);
    if rest > 0 {
        words.push(tf("{n} more", &[("n", &rest)]));
    }
    Some(words.join(" · "))
}

/// A file or model name as a title: the extension off, dashes and
/// underscores as spaces, each word capitalised. "black-lion.ldr" and
/// "black lion.ldr" both read "Black Lion".
pub fn readable_name(raw: &str) -> String {
    const EXTENSIONS: [&str; 7] = [".io", ".ldr", ".mpd", ".dat", ".lxf", ".lxfml", ".litor"];
    let mut stem = raw.trim();
    for ext in EXTENSIONS {
        if stem.len() > ext.len() && stem.to_ascii_lowercase().ends_with(ext) {
            stem = &stem[..stem.len() - ext.len()];
            break;
        }
    }
    stem.split(|c: char| c == '-' || c == '_' || c.is_whitespace())
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut chars = w.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().chain(chars).collect::<String>(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

// ---------------------------------------------------------------------------
// pieces that hold no state
// ---------------------------------------------------------------------------

/// A Lucide glyph, painted centred in a box.
fn paint_glyph(ui: &egui::Ui, glyph: char, rect: Rect, colour: Color32) {
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        glyph,
        ultima_egui::icon_font(rect.height()),
        colour,
    );
}

/// The small amber dot in front of words that want a look.
fn paint_dot(ui: &egui::Ui, centre: egui::Pos2, colour: Color32) {
    ui.painter().circle_filled(centre, 3.0, colour);
}

/// Give a drawn control the name a screen reader says and a test finds.
fn name(response: &egui::Response, role: egui::Role, label: &str, on: bool) {
    let label = label.to_owned();
    if role == egui::Role::Tab {
        crate::ui::tab(response, &label, on);
    } else {
        response.widget_info(|| egui::WidgetInfo::selected(role, response.enabled(), on, label.clone()));
    }
}

/// The product's mark in a raised tile. Clicking it goes Home, as a
/// product mark does; hover lifts the tile a shade so it reads as a button.
pub fn logo_tile(ui: &mut egui::Ui) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(LOGO_TILE), Sense::click());
    let fill = if response.hovered() { theme::hover() } else { theme::raised() };
    ui.painter().rect(rect, theme::radius::ITEM, fill, Stroke::new(1.0, theme::hairline_colour()), egui::StrokeKind::Inside);
    Icon::Logo.paint(ui.painter(), Rect::from_center_size(rect.center(), Vec2::splat(LOGO_MARK)), theme::ink(), 1.0);
    response
}

/// What a document tab was asked for.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct DocumentTab {
    pub close: bool,
}

/// The open document as a tab: its name and a close mark, on the raised
/// fill with a hairline edge.
pub fn document_tab(ui: &mut egui::Ui, label: &str, tip: &str) -> DocumentTab {
    let height = theme::metric::FIELD;
    let pad = theme::space::XL;
    let close_box = 20.0;
    let galley = ui.painter().layout_no_wrap(
        label.to_owned(),
        egui::FontId::proportional(theme::text::BODY),
        theme::ink(),
    );
    let width = (pad + galley.size().x + theme::space::XL + close_box + theme::space::SM).clamp(120.0, 240.0);
    // Senses a click, though a click on it does nothing: the tab is a
    // control in the title bar, and a press on it must not move the window
    // (`window_frame::press_lands_on_control`).
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    ui.painter().rect(rect, theme::radius::CARD, theme::raised(), Stroke::new(1.0, theme::hairline_colour()), egui::StrokeKind::Inside);
    name(&response, egui::Role::Tab, label, true);
    let response = response.tip(tip);

    let close = Rect::from_center_size(
        egui::pos2(rect.right() - theme::space::SM - close_box / 2.0, rect.center().y),
        Vec2::splat(close_box),
    );
    // The name gives way to the close mark rather than running under it.
    let text_width = close.left() - theme::space::SM - (rect.left() + pad);
    let galley = theme::fitted(ui, label, text_width, theme::ink());
    ui.painter().galley(
        egui::pos2(rect.left() + pad, rect.center().y - galley.size().y / 2.0),
        galley,
        theme::ink(),
    );
    let hit = ui.interact(close, response.id.with("close"), Sense::click());
    if hit.hovered() {
        ui.painter().rect_filled(close, theme::radius::SWATCH, theme::hover());
    }
    let colour = if hit.hovered() { theme::ink() } else { theme::ink_muted() };
    paint_glyph(ui, lucide::X, close.shrink(3.0), colour);
    name(&hit, egui::Role::Button, t("Close this model"), false);
    let hit = hit.tip(t("Close this model"));
    DocumentTab { close: hit.clicked() }
}

/// Whether the work is saved, as one quiet line with an icon in front.
///
/// Clickable only when there is something to do about it: a failed save
/// retries.
pub fn save_status(ui: &mut egui::Ui, state: SaveState) -> egui::Response {
    enum Lead {
        Glyph(char),
        Dot,
        Nothing,
    }
    let (lead, ink) = match state {
        SaveState::Synced | SaveState::Local => (Lead::Glyph(lucide::CHECK), theme::ink_muted()),
        SaveState::Offline => (Lead::Glyph(lucide::CLOUD_OFF), theme::ink_muted()),
        SaveState::Unsaved => (Lead::Dot, theme::ink_muted()),
        SaveState::Saving => (Lead::Glyph(lucide::LOADER_CIRCLE), theme::ink_muted()),
        SaveState::Failed => (Lead::Glyph(lucide::CIRCLE_X), theme::bad()),
        SaveState::NotSaved => (Lead::Nothing, theme::ink_muted()),
    };
    let label = state.label();
    let galley = ui.painter().layout_no_wrap(
        label.to_owned(),
        egui::FontId::proportional(theme::text::LABEL),
        ink,
    );
    let icon = theme::metric::ICON_SM;
    let lead_width = if matches!(lead, Lead::Nothing) { 0.0 } else { icon + theme::space::SM };
    let sense = if state.actionable() { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(vec2(lead_width + galley.size().x, theme::metric::ROW), sense);
    let lead_rect = Rect::from_min_size(egui::pos2(rect.left(), rect.center().y - icon / 2.0), Vec2::splat(icon));
    match lead {
        Lead::Glyph(glyph) => paint_glyph(ui, glyph, lead_rect, ink),
        Lead::Dot => paint_dot(ui, lead_rect.center(), theme::warn()),
        Lead::Nothing => {}
    }
    let text_ink = if state.actionable() && response.hovered() { theme::ink() } else { ink };
    ui.painter().galley(
        egui::pos2(rect.left() + lead_width, rect.center().y - galley.size().y / 2.0),
        galley,
        text_ink,
    );
    let role = if state.actionable() { egui::Role::Button } else { egui::Role::Label };
    name(&response, role, label, false);
    if state.actionable() {
        response.clone().on_hover_cursor(egui::CursorIcon::PointingHand);
    }
    // The key is whatever Save answers to now, and none when it has none.
    let save = Command::Save.shortcut_label();
    response.tip(match state {
        SaveState::Synced => t("Saved here and on LEFA").to_owned(),
        SaveState::Local => Command::Save.with_key(t("Everything is written to this machine")),
        SaveState::Offline => t("Saved here; LEFA could not be reached").to_owned(),
        SaveState::Unsaved => Command::Save.with_key(t("Changes since the last save")),
        SaveState::Saving => t("Writing the file").to_owned(),
        SaveState::Failed => t("The last save did not reach the disk · click to try again").to_owned(),
        SaveState::NotSaved if save.is_empty() => t("This model is not in a file yet").to_owned(),
        SaveState::NotSaved => tf("This model is not in a file yet · {key} asks where", &[("key", &save)]),
    })
}

/// A hairline standing up between two groups in a bar.
fn divider(ui: &mut egui::Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(1.0, theme::metric::ICON_LG), Sense::hover());
    ui.painter().rect_filled(rect, 0, theme::hairline_colour());
}

/// One workspace in the rail: its mark over its name. The chosen one sits on
/// the selected grey with a 2 px orange bar down its left edge.
pub fn rail_item(ui: &mut egui::Ui, glyph: char, label: &str, on: bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(RAIL_ITEM, Sense::click());
    let fill = match (on, response.hovered()) {
        (true, true) => Some(theme::pressed()),
        (true, false) => Some(theme::selected()),
        (false, true) => Some(theme::hover()),
        (false, false) => None,
    };
    if let Some(fill) = fill {
        ui.painter().rect_filled(rect, theme::radius::CARD, fill);
    }
    if on {
        let bar = Rect::from_center_size(
            egui::pos2(rect.left() + 1.0, rect.center().y),
            vec2(2.0, rect.height() - 2.0 * theme::space::LG),
        );
        ui.painter().rect_filled(bar, 1, theme::accent());
    }
    let ink = if on || response.hovered() { theme::ink() } else { theme::ink_muted() };
    let icon = theme::metric::ICON_LG;
    let icon_rect = Rect::from_center_size(egui::pos2(rect.center().x, rect.top() + theme::space::MD + icon / 2.0), Vec2::splat(icon));
    paint_glyph(ui, glyph, icon_rect, ink);
    // The names are captions: the smallest of the three sizes, which the
    // widest of them ("Analyze") still fits at the rail's width.
    let galley = ui.painter().layout_no_wrap(label.to_owned(), egui::FontId::proportional(theme::text::LABEL), ink);
    ui.painter().galley(
        egui::pos2(rect.center().x - galley.size().x / 2.0, icon_rect.bottom() + theme::space::XXS),
        galley,
        ink,
    );
    if response.has_focus() {
        ultima_egui::paint_focus_ring(ui, rect, theme::radius::CARD);
    }
    name(&response, egui::Role::Tab, label, on);
    response
}

/// What the bottom panel's tab row was asked for.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct TabRow {
    /// A tab was clicked.
    pub picked: Option<BottomTab>,
    /// The chevron was clicked.
    pub toggle: bool,
}

/// The bottom panel's tab row: the tabs at the left, the chosen one
/// underlined in orange; a one-line summary and the chevron at the right.
pub fn tab_row(ui: &mut egui::Ui, tabs: &[BottomTab], chosen: BottomTab, open: bool, summary: &str) -> TabRow {
    tab_row_labelled(ui, tabs, chosen, open, summary, |t| t.label().to_owned())
}

/// The same, with each tab's words given — "Validation · 3" carries a count
/// its plain label does not.
pub fn tab_row_labelled(
    ui: &mut egui::Ui,
    tabs: &[BottomTab],
    chosen: BottomTab,
    open: bool,
    summary: &str,
    label: impl Fn(BottomTab) -> String,
) -> TabRow {
    let mut out = TabRow::default();
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), TAB_ROW), Sense::hover());
    let font = egui::FontId::proportional(theme::text::LABEL);
    let pad = theme::space::XL;

    let mut x = row.left() + theme::space::XS;
    for (index, tab) in tabs.iter().enumerate() {
        let words = label(*tab);
        let galley = ui.painter().layout_no_wrap(words.clone(), font.clone(), theme::ink());
        let rect = Rect::from_min_size(egui::pos2(x, row.top()), vec2(pad * 2.0 + galley.size().x, row.height()));
        x = rect.right();
        let response = ui.interact(rect, ui.scope_id().with(("litor.bottom.tab", index)), Sense::click());
        let on = *tab == chosen;
        let ink = if on || response.hovered() { theme::ink() } else { theme::ink_muted() };
        ui.painter().galley(
            egui::pos2(rect.left() + pad, rect.center().y - galley.size().y / 2.0),
            galley,
            ink,
        );
        if on {
            let underline = Rect::from_min_max(
                egui::pos2(rect.left() + theme::space::XS, rect.bottom() - 2.0),
                egui::pos2(rect.right() - theme::space::XS, rect.bottom()),
            );
            ui.painter().rect_filled(underline, 0, theme::accent());
        }
        if response.has_focus() {
            ultima_egui::paint_focus_ring(ui, rect.shrink(2.0), theme::radius::FIELD);
        }
        name(&response, egui::Role::Tab, &words, on);
        if response.clicked() {
            out.picked = Some(*tab);
        }
    }

    // The chevron points where the panel will go.
    let size = theme::metric::ROW;
    let chevron = Rect::from_center_size(
        egui::pos2(row.right() - theme::space::MD - size / 2.0, row.center().y),
        Vec2::splat(size),
    );
    let label = if open { t("Close the panel") } else { t("Open the panel") };
    let response = ui.interact(chevron, ui.scope_id().with("litor.bottom.chevron"), Sense::click());
    if response.hovered() {
        ui.painter().rect_filled(chevron, theme::radius::FIELD, theme::hover());
    }
    let ink = if response.hovered() { theme::ink() } else { theme::ink_muted() };
    paint_glyph(
        ui,
        if open { lucide::CHEVRON_DOWN } else { lucide::CHEVRON_UP },
        Rect::from_center_size(chevron.center(), Vec2::splat(theme::metric::ICON)),
        ink,
    );
    name(&response, egui::Role::Button, label, open);
    if response.tip(label).clicked() {
        out.toggle = true;
    }

    if !summary.is_empty() {
        let space = (chevron.left() - theme::space::MD) - (x + theme::space::XL);
        if space > 0.0 {
            let galley = theme::fitted(ui, summary, space, theme::ink_muted());
            ui.painter().galley(
                egui::pos2(chevron.left() - theme::space::MD - galley.size().x, row.center().y - galley.size().y / 2.0),
                galley,
                theme::ink_muted(),
            );
        }
    }
    out
}

/// The status bar's health line: an amber dot and what wants a look, which
/// opens a list of them. Nothing at all when nothing does.
///
/// Returns the one picked from the list.
pub fn health_line(ui: &mut egui::Ui, findings: &[Finding]) -> Option<Finding> {
    let text = health_text(findings)?;
    let galley = ui.painter().layout_no_wrap(text.clone(), egui::FontId::proportional(theme::text::LABEL), theme::ink());
    let dot = theme::space::MD + theme::space::XS;
    let (rect, response) = ui.allocate_exact_size(vec2(dot + galley.size().x, theme::metric::ROW), Sense::click());
    paint_dot(ui, egui::pos2(rect.left() + 3.0, rect.center().y), theme::warn());
    let ink = if response.hovered() { theme::ink() } else { theme::ink_muted() };
    ui.painter().galley(egui::pos2(rect.left() + dot, rect.center().y - galley.size().y / 2.0), galley, ink);
    name(&response, egui::Role::Button, &text, false);
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand).tip(t("What wants a look · click to go to it"));
    let mut picked = None;
    ultima_egui::dropdown_menu(&response, 320.0, |ui| {
        for finding in findings {
            ui.horizontal(|ui| {
                ui.label(RichText::new(finding.long()).size(theme::text::BODY).color(theme::ink()));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.add(ultima_egui::Button::new(finding.action()).ghost().size(ultima_egui::Size::Sm)).clicked() {
                        picked = Some(*finding);
                        ui.close();
                    }
                });
            });
        }
    });
    picked
}

// ---------------------------------------------------------------------------
// the shell, on the app
// ---------------------------------------------------------------------------

impl LitorApp {
    /// The title bar: the mark, the menus, the open document; then undo and
    /// redo, whether the work is saved, and Share to LEFA; and where Litor
    /// draws the window's frame itself, the caption buttons
    /// (`window_frame`).
    ///
    /// The menu stays as words beside the mark. The design's bar has none,
    /// but the panel toggles, the view presets and half the checklist live
    /// in those menus, and a mark that opened them was a door nobody found.
    pub(super) fn top_bar(&mut self, ui: &mut egui::Ui) {
        // The bar is the window's title bar too: with the system's hidden,
        // dragging the empty part of it is how the window moves.
        // A press on a button, a menu or the tab that wanders a few points
        // does not move the window (`window_frame::title_bar`).
        let bar = ui.max_rect();
        if let Some(command) = super::window_frame::title_bar(ui, bar, &mut self.shell.press_on_control) {
            ui.ctx().send_viewport_cmd(command);
        }
        let maximized = ui.ctx().input(|i| i.viewport().maximized.unwrap_or(false));
        let chrome = self.window_chrome;

        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = theme::space::XS;
            // The native macOS traffic lights occupy this part of the
            // integrated titlebar. Keep the mark and menus clear of them.
            // Measured where it can be: the last light's real right edge, so the
            // gap holds whatever size and spacing this macOS gives them.
            // Elsewhere the window's buttons are at the right, and the mark
            // starts at the bar's own inset.
            let room = match (chrome, self.shell.lights_end) {
                (WindowChrome::Mac, Some(end)) => end + AFTER_TRAFFIC_LIGHTS,
                (WindowChrome::Mac, None) => TRAFFIC_LIGHTS_ROOM,
                (WindowChrome::Windows, _) => theme::space::XL,
            };
            ui.add_space(room);
            self.mark(ui);
            ui.add_space(theme::space::SM);
            self.menu_bar(ui);
            ui.add_space(theme::space::MD);
            // Home with nothing open has no document to name: an "Untitled"
            // tab there would be a model that does not exist.
            if !(self.home_open && self.document.is_none() && self.workspace.model().is_empty()) {
                self.document_chips(ui);
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                // Flush with the window's corner, as the system's are.
                if let Some(caption) = super::window_frame::caption_buttons(ui, chrome, maximized) {
                    ui.ctx().send_viewport_cmd(caption.command(maximized));
                }
                ui.add_space(theme::space::XL);
                self.app_bar_actions(ui);
                // The implementation-status tint is a developer's tool and
                // lives in Settings, Advanced. Its legend stays here, because
                // when the tint is on the colours need explaining.
                self.chrome.legend(ui);
            });
        });
        // Where the bar runs to the window's edge, its hairline is only
        // along the bottom, drawn last so it runs under the caption buttons'
        // fill too (`LitorApp::ui` leaves the frame's own stroke off).
        if chrome.draws_its_own_frame() {
            ui.painter().hline(bar.x_range(), bar.bottom() - 0.5, Stroke::new(1.0, theme::hairline_colour()));
        }
    }

    /// The right end of the title bar, laid out right to left: the Share
    /// button, whether the work is saved, a divider, redo and undo.
    ///
    /// The panel toggles and the palette left the bar for the View and Edit
    /// menus and their keys: the calm rules keep toggles off the screen.
    pub(super) fn app_bar_actions(&mut self, ui: &mut egui::Ui) {
        // Secondary, not primary: the top bar has no primary button. It
        // says Connect LEFA, Share to LEFA or Share, and every state opens
        // its menu (`ui/lefa.rs`).
        let name = self.document_name().unwrap_or_else(|| t("Untitled").to_owned());
        let owner = self.lefa_other_account().unwrap_or_default();
        let view = crate::ui::lefa::ShareView {
            account: crate::ui::lefa::AccountShown::of(self.lefa.account()),
            state: self.lefa_link_state(),
            name: &name,
            owner: &owner,
        };
        let (share, picked) = crate::ui::lefa::share_button(ui, &view);
        if std::mem::take(&mut self.lefa.show_share_menu) {
            egui::Popup::open_id(ui.ctx(), egui::Popup::default_response_id(&share));
        }
        if let Some(action) = picked {
            self.lefa.request(action);
        }
        // Where the Save, Sync and Publish card points, and its moment.
        self.onboarding.anchors.share = Some(share.rect);
        self.onboarding.share_pointed = share.contains_pointer();
        ui.add_space(theme::space::MD);

        if !self.is_dirty() {
            self.shell.save_failed = false;
        }
        let state = SaveState::of(self.is_dirty(), self.shell.save_failed, false, self.document.is_some());
        // A new, empty model has nothing to be saved or unsaved about.
        if !(state == SaveState::NotSaved && self.workspace.model().is_empty())
            && save_status(ui, state).clicked()
        {
            self.save_project();
        }
        ui.add_space(theme::space::MD);
        divider(ui);
        ui.add_space(theme::space::XS);

        let mut pressed = None;
        for (icon, command) in [(Icon::Redo, Command::Redo), (Icon::Undo, Command::Undo)] {
            let blocked = self.blocked(command);
            // The name, then the keys: the tooltip is the label, and the
            // label is the name a screen reader says.
            let label = command.label();
            let shortcut = command.shortcut_label();
            let label = if shortcut.is_empty() { label } else { format!("{label} · {shortcut}") };
            let response = ui
                .add_enabled_ui(blocked.is_none(), |ui| crate::icon::button(ui, icon, &label, false))
                .inner;
            if response.disabled_tip(blocked.unwrap_or_default()).clicked() {
                pressed = Some(command);
            }
        }
        if let Some(command) = pressed {
            self.run(command);
        }
    }

    /// The logo, in its tile. A click goes Home.
    pub(super) fn mark(&mut self, ui: &mut egui::Ui) {
        let logo = logo_tile(ui).on_hover_cursor(egui::CursorIcon::PointingHand);
        name(&logo, egui::Role::Button, t("Home"), false);
        if logo.tip(t("Home")).clicked() {
            self.open_home();
        }
    }

    /// The open document as a tab, and a way to start another.
    ///
    /// Litor holds one document at a time, so there is one tab. Drawing two
    /// would be drawing a feature that is not there — the shape is the
    /// design's, the count is the truth. Whether it is saved is the save
    /// line's to say, not an asterisk's.
    pub(super) fn document_chips(&mut self, ui: &mut egui::Ui) {
        let label = self.document_name().unwrap_or_else(|| t("Untitled").to_owned());
        let tip = match &self.document {
            Some(p) => p.display().to_string(),
            None => t("Not saved anywhere yet").to_owned(),
        };
        let tab = document_tab(ui, &label, &tip);
        let new = crate::icon::button(ui, Icon::Plus, t("Start a new model"), false);

        // The × closes the model and goes back to Home; + starts an empty
        // one. The guard stands between either click and unsaved work.
        if tab.close {
            self.guard(Pending::Close);
        } else if new.clicked() {
            self.guard(Pending::New);
        }
    }

    /// What the open model is called: its file once it has one; before
    /// that, the file it was imported from or the name the sample carries,
    /// made readable ("black-lion.ldr" reads "Black Lion"). `None` for a new,
    /// unnamed model.
    pub(super) fn document_name(&self) -> Option<String> {
        if let Some(path) = &self.document {
            return Some(
                path.file_stem()
                    .map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned()),
            );
        }
        if let Some(name) = self.home.imported.as_ref().and_then(|p| p.file_name()) {
            let name = readable_name(&name.to_string_lossy());
            if !name.is_empty() {
                return Some(name);
            }
        }
        self.workspace
            .model()
            .submodels()
            .first()
            .map(|s| readable_name(&s.name))
            .filter(|n| !n.is_empty() && n != "Model")
    }

    /// The workspace rail down the left edge: the four workspaces, and at
    /// the bottom Feedback and Settings.
    ///
    /// The only place on screen that switches workspace; the menus and the
    /// keys are the others. Each mark has its name under it, and the
    /// tooltip adds its keys and what it is for.
    pub(super) fn mode_rail(&mut self, ui: &mut egui::Ui) {
        let mut settings_open = self.settings_window.open;
        let mut tab_pressed = None;
        let feedback_open = self.lefa_feedback.open;
        let unread = self.feedback_unread();
        let mut feedback_pressed = false;
        let current = self.tab;
        let rail = ultima_egui::Rail::new()
            // Feedback and Settings sit at the bottom, away from the
            // workspaces: neither is a place to work.
            .footer(|ui| {
                if crate::icon::button(ui, Icon::Gear, &Command::Preferences.with_key(t("Settings")), settings_open).clicked() {
                    settings_open = !settings_open;
                }
                // LEFA's comments: the drawer explains itself when there is
                // no account or no project yet. A white dot while anything
                // is unread; no count, no orange.
                let feedback = ui
                    .add(ultima_egui::IconButton::new(lucide::MESSAGE_CIRCLE, t("Feedback")).size(ultima_egui::Size::Sm).selected(feedback_open))
                    .tip(t(FEEDBACK_TIP));
                if unread {
                    let c = feedback.rect.right_top() + vec2(-6.0, 6.0);
                    ui.painter().circle(c, 3.5, theme::ink(), Stroke::new(1.5, theme::panel()));
                }
                if feedback.clicked() {
                    feedback_pressed = true;
                }
            })
            .show(ui, |ui| {
                for tab in Tab::ALL {
                    let glyph = tab.icon().glyph().unwrap_or(lucide::SQUARE);
                    let shortcut = Command::Mode(tab).shortcut_label();
                    let tip = format!("{} · {shortcut} — {}", tab.label(), tab.purpose());
                    if rail_item(ui, glyph, tab.rail_label(), current == tab).tip(tip).clicked() {
                        tab_pressed = Some(tab);
                    }
                }
            });
        // Ultima names the rail for a screen reader in Korean, whatever the
        // interface is in; say what it is in the interface's language.
        rail.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Navigation, true, t("Workspaces")));
        self.settings_window.open = settings_open;
        if feedback_pressed {
            self.feedback_rail_click();
        }
        if let Some(tab) = tab_pressed {
            self.tab = tab;
        }
    }

    /// What in the model wants a look, worst first. Cheap: counts already
    /// worked out, plus the collision test, which is cached per edit.
    fn findings(&mut self, ctx: &egui::Context) -> Vec<Finding> {
        let mut out = Vec::new();
        if self.workspace.model().is_empty() {
            self.shell.collisions = 0;
            return out;
        }
        // **The collision test is O(model), so it waits for a pause.** Run
        // after every click it would make every click as slow as the test;
        // run once the model has sat still a moment and the pointer is up,
        // it costs nothing anyone feels. Until then the last count stands.
        let revision = self.workspace.revision();
        let now = Instant::now();
        if self.shell.stable.0 != revision {
            self.shell.stable = (revision, now);
        }
        let still = now.saturating_duration_since(self.shell.stable.1);
        if still < SETTLE {
            ctx.request_repaint_after(SETTLE - still);
        } else if !ctx.input(|i| i.pointer.any_down()) {
            self.refresh_inspection();
        }
        if let Some((at, inspection)) = &self.inspection
            && *at == revision
        {
            self.shell.collisions = inspection.collisions.len();
        }
        let collisions = self.shell.collisions;
        let review = self.rig.review().review;
        for (look, count) in [
            (Look::Review, review),
            (Look::Collisions, collisions),
            (Look::Placeholders, self.missing_parts.len()),
            (Look::FileNotes, self.unseen_file_notes()),
            (Look::Unsupported, self.analysis.floating.len()),
            (Look::Groups, if self.analysis.groups.len() > 1 { self.analysis.groups.len() } else { 0 }),
            (Look::TipsOver, usize::from(matches!(self.analysis.balance, litor_build::Balance::Unstable))),
        ] {
            if count > 0 {
                out.push(Finding { look, count });
            }
        }
        out
    }

    /// Go to what a finding is about.
    fn look_at(&mut self, finding: Finding) {
        match finding.look {
            Look::Review => self.run(Command::OpenRigReview),
            Look::Collisions => {
                self.settings.viewport.show_collisions = true;
                self.status = tf("{what} — outlined in the viewport.", &[("what", &finding.long())]);
            }
            Look::Placeholders => {
                self.status = tf(
                    "{what} — the part library here does not have them. Point Settings at a fuller LDraw library to fill them in.",
                    &[("what", &finding.long())],
                );
            }
            Look::FileNotes => self.open_file_notes(),
            Look::Unsupported | Look::Groups | Look::TipsOver => {
                self.tab = Tab::Analyze;
                self.shell.show(Tab::Analyze, BottomTab::Findings);
            }
        }
    }

    /// The status bar: counts at the left, one health line at the right.
    ///
    /// A new message shows for a few seconds beside the health line, then
    /// lives in the bottom panel's Logs tab. The frame-time readouts are a
    /// developer's, behind Settings › Advanced.
    pub(super) fn status_bar(&mut self, ui: &mut egui::Ui) {
        let now = Instant::now();
        self.status_log.observe(&self.status, now);
        self.status_log.observe(&self.export_status, now);
        if crate::status::is_save_failure(&self.status) && self.is_dirty() {
            self.shell.save_failed = true;
        }
        let findings = self.findings(ui.ctx());
        self.shell.findings = findings.len();
        // One health line: LEFA's state or the model's findings, whichever
        // is more urgent (LF-16, `app/lefa/indicator.rs`).
        let lefa_state = super::lefa::indicator::indicator(self.lefa.account(), self.lefa_link_state(), self.lefa.activity.as_ref());
        let (lefa_shown, findings_shown) = super::lefa::indicator::rule(lefa_state, !findings.is_empty());
        let health_findings: &[Finding] = if findings_shown { &findings } else { &[] };

        let mut counts = vec![tf("{n} parts", &[("n", &super::thousands(self.analysis.part_count as u64))])];
        match self.tab {
            Tab::Build => {
                let model = self.workspace.model();
                let steps = model.steps().len();
                if steps > 0 {
                    let index = model.step_index(self.current_step).unwrap_or(0);
                    counts.push(tf("Step {n} of {total}", &[("n", &(index + 1)), ("total", &steps)]));
                }
                // Hidden work must never be invisible *and* forgotten — that
                // is the obligation that comes with Hide not being undoable.
                let hidden = self.workspace.hidden_count();
                if hidden > 0 {
                    counts.push(tf("{n} hidden", &[("n", &super::thousands(hidden as u64))]));
                }
            }
            Tab::Pose => counts.push(plural(self.rig.joints.len(), "{n} joint", "{n} joints")),
            Tab::Analyze => counts.push(crate::ui::analyze::weight(self.analysis.total_weight_g, self.settings.analyze.weight)),
            Tab::Photo => counts.push(plural(self.shots.len(), "{n} shot", "{n} shots")),
            Tab::Instructions => counts = self.manual_counts(),
        }
        if self.settings.advanced.diagnostics {
            let stats = self.renderer.stats();
            let ms = self.frame_clock.ms;
            counts.push(format!("{:.0} fps · {ms:.1} ms", 1000.0 / ms.max(0.1)));
            if self.frame_clock.scale < 0.999 {
                counts.push(format!("res {:.0}%", self.frame_clock.scale * 100.0));
            }
            counts.push(format!("{} draw calls", stats.draw_calls));
            counts.push(format!("{} tris", super::thousands(stats.triangles as u64)));
            counts.push(format!(
                "{} visible · {} culled",
                super::thousands(stats.instances as u64),
                super::thousands(stats.culled as u64)
            ));
            counts.push(format!("LOD {}", self.renderer.lod()));
            counts.push(match self.thumbnails.pending() {
                0 => format!("{} thumbs", self.thumbnails.cached()),
                n => format!("{} thumbs (+{n})", self.thumbnails.cached()),
            });
            counts.push(if self.catalog.has_ldraw() {
                format!("LDraw · {} loaded", self.catalog.resolved_count())
            } else {
                "procedural parts".into()
            });
        }

        let mut picked = None;
        let mut open_logs = false;
        let mut health = None;
        let mut lefa_picked = None;
        self.onboarding.anchors.status_bar = Some(ui.max_rect());
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = theme::space::XXL;
            ui.add_space(theme::space::XL);
            for text in &counts {
                ui.label(RichText::new(text).size(theme::text::LABEL).color(theme::ink_muted()));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(theme::space::XL);
                let line = ui.scope(|ui| health_line(ui, health_findings));
                picked = line.inner;
                health = (!health_findings.is_empty()).then_some(line.response.rect);
                let (shown, asked) = crate::ui::lefa::indicator(ui, lefa_shown, self.lefa.activity.as_ref());
                if let Some(shown) = &shown
                    && std::mem::take(&mut self.lefa.share.show_activity)
                {
                    egui::Popup::open_id(ui.ctx(), egui::Popup::default_response_id(shown));
                }
                lefa_picked = asked;
                open_logs = self.status_line(ui, now);
            });
        });
        // The welcome tour's last mark points here.
        self.onboarding.anchors.health = health;
        if let Some(finding) = picked {
            self.look_at(finding);
        }
        match lefa_picked {
            Some(crate::ui::lefa::IndicatorAction::Lefa(action)) => self.lefa.request(action),
            Some(crate::ui::lefa::IndicatorAction::Logs) => open_logs = true,
            None => {}
        }
        if open_logs {
            self.shell.show(self.tab, BottomTab::Logs);
        }
    }

    /// The newest message, for a few seconds after it arrives. A click opens
    /// the Logs tab, where it and the ones before it stay.
    pub(super) fn status_line(&self, ui: &mut egui::Ui, now: Instant) -> bool {
        let Some(latest) = self.status_log.latest() else { return false };
        let age = now.saturating_duration_since(latest.at);
        let shown_for = if latest.kind == Kind::Error { ERROR_FOR } else { MESSAGE_FOR };
        if age >= shown_for {
            return false;
        }
        ui.ctx().request_repaint_after(shown_for - age);
        let ink = match latest.kind {
            Kind::Error => theme::bad(),
            Kind::Warn | Kind::Info => theme::ink_muted(),
        };
        // Laid out right to left after the health line, in what is left less
        // a gap before the counts (and the error mark, which goes in front).
        // Never wider than STATUS_MESSAGE, so a long import report stays a
        // glance and does not crowd the health line; Logs has all of it.
        let error = latest.kind == Kind::Error;
        let mark = if error { theme::metric::ICON_SM + ui.spacing().item_spacing.x } else { 0.0 };
        let room = (ui.available_width() - theme::space::XXL - mark).min(STATUS_MESSAGE);
        if room < 48.0 {
            return false;
        }
        let mut job = egui::text::LayoutJob::simple_singleline(
            latest.text.clone(),
            egui::FontId::proportional(theme::text::LABEL),
            ink,
        );
        job.wrap = egui::text::TextWrapping {
            max_width: room,
            max_rows: 1,
            break_anywhere: true,
            overflow_character: Some('…'),
        };
        let galley = ui.painter().layout_job(job);
        let (rect, response) = ui.allocate_exact_size(vec2(galley.size().x, theme::metric::ROW), Sense::click());
        ui.painter().galley(egui::pos2(rect.left(), rect.center().y - galley.size().y / 2.0), galley, ink);
        name(&response, egui::Role::Button, &latest.text, false);
        let response = response.on_hover_cursor(egui::CursorIcon::PointingHand).tip(t("Click for the log"));
        if error {
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(theme::metric::ICON_SM), Sense::hover());
            paint_glyph(ui, lucide::CIRCLE_X, rect, theme::bad());
        }
        response.clicked()
    }

    /// The bottom panel under the viewport: a tab row, and the chosen tab
    /// under it while the panel is open.
    ///
    /// Declared after the docks and before the viewport, so it spans the
    /// viewport's width and not the window's.
    pub(super) fn bottom_panel(&mut self, ui: &mut egui::Ui) {
        let tab = self.tab;
        let open = self.shell.is_open(tab);
        let panel = if open {
            egui::Panel::bottom("litor.bottom")
                .resizable(true)
                .default_size(BOTTOM_DEFAULT)
                .size_range(TAB_ROW + 80.0..=480.0)
        } else {
            egui::Panel::bottom("litor.bottom.closed").exact_size(TAB_ROW).resizable(false)
        };
        let shown = panel.frame(theme::bare_frame(theme::panel())).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let chosen = self.shell.chosen(tab);
            // POSE's Poses tab puts its own words and buttons at the row's
            // right end; every other tab shows the summary there.
            let pose_bar = self.poses_bar_shown(chosen);
            // Preview's flip control takes the row's right end the same way.
            let flip_bar = self.manual_previewing();
            let summary = if pose_bar || flip_bar { String::new() } else { self.bottom_summary() };
            let row_rect = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), TAB_ROW));
            let checks = if tab == Tab::Instructions { self.manual_checks().len() } else { 0 };
            let row = tab_row_labelled(ui, tabs_for(tab), chosen, open, &summary, |t| match t {
                BottomTab::Validation => format!("{} · {checks}", t.label()),
                _ => t.label().to_owned(),
            });
            if pose_bar {
                self.poses_bar(ui, row_rect);
            }
            if flip_bar {
                self.manual_flip_bar(ui, row_rect);
            }
            if let Some(picked) = row.picked {
                self.shell.show(tab, picked);
            }
            if row.toggle {
                self.shell.set_open(tab, !open);
            }
            if !open {
                return;
            }
            theme::hairline(ui);
            ui.spacing_mut().item_spacing.y = theme::space::SM;
            egui::Frame::NONE
                .inner_margin(egui::Margin::symmetric(theme::space::XXL as i8, theme::space::MD as i8))
                .show(ui, |ui| {
                    ui.push_id(("litor.bottom", chosen.label()), |ui| self.bottom_tab(ui, chosen));
                });
        });
        // The Steps card sits over the panel.
        self.onboarding.anchors.bottom = Some(shown.response.rect);
    }

    /// The tab row's one line at the right: where you are in what the panel
    /// holds.
    fn bottom_summary(&self) -> String {
        match self.tab {
            // Open on Steps, the row holds that tab's buttons, and the
            // strip under it already says where you are.
            Tab::Build if self.shell.is_open(Tab::Build) && self.shell.chosen(Tab::Build) == BottomTab::Steps => {
                String::new()
            }
            Tab::Build => {
                let model = self.workspace.model();
                let steps = model.steps();
                let Some(index) = model.step_index(self.current_step) else { return String::new() };
                let name = steps.get(index).map(|s| s.name.as_str()).unwrap_or_default();
                // "Step 19 of 19 · Step 19" says it twice: a step still on the
                // name it was made with gets none.
                match crate::ui::steps::own_name(index + 1, name) {
                    Some(name) => {
                        tf("Step {n} of {total} · {name}", &[("n", &(index + 1)), ("total", &steps.len()), ("name", &name)])
                    }
                    None => tf("Step {n} of {total}", &[("n", &(index + 1)), ("total", &steps.len())]),
                }
            }
            Tab::Pose => self.pose_status(),
            Tab::Analyze => self.analyze_summary(),
            Tab::Photo => match (self.batch_progress(), self.photo_rendering()) {
                (Some(p), _) => tf("Rendering {n} of {total}", &[("n", &(p.done + 1)), ("total", &p.total)]),
                (None, Some(r)) => tf("Rendering {w} × {h}…", &[("w", &r.size.0), ("h", &r.size.1)]),
                (None, None) => plural(self.shots.len(), "{n} shot", "{n} shots"),
            },
            Tab::Instructions => self.manual_summary(),
        }
    }

    fn bottom_tab(&mut self, ui: &mut egui::Ui, which: BottomTab) {
        match which {
            BottomTab::Steps => self.steps_tab(ui),
            BottomTab::Revisions => self.revisions_tab(ui),
            BottomTab::Logs => self.logs_tab(ui),
            BottomTab::Poses => self.poses_tab(ui),
            BottomTab::Findings => self.findings_tab(ui),
            BottomTab::PoseComparison => self.analyze_pose_comparison(ui),
            BottomTab::Shots => self.shots_tab(ui),
            BottomTab::RenderQueue => self.render_queue_tab(ui),
            BottomTab::Validation => self.manual_validation_tab(ui),
        }
    }

    /// A named command as a small secondary button, greyed out with its
    /// reason when it cannot run.
    fn shell_button(&mut self, ui: &mut egui::Ui, command: Command, glyph: Option<char>) {
        let blocked = self.blocked(command);
        let mut button = ultima_egui::Button::new(command.label()).secondary().size(ultima_egui::Size::Sm);
        if let Some(glyph) = glyph {
            button = button.leading_icon(glyph);
        }
        if ui.add_enabled(blocked.is_none(), button).disabled_tip(blocked.unwrap_or_default()).clicked() {
            self.run(command);
        }
    }

    /// The build log beside the document, newest first. Opening one makes it
    /// a new, unsaved model.
    fn revisions_tab(&mut self, ui: &mut egui::Ui) {
        // Saved with a note, on this machine: the session window's "sync"
        // goes nowhere else yet, so the button does not say sync.
        let record = ui
            .add(
                ultima_egui::Button::new(t("Record progress…"))
                    .secondary()
                    .leading_icon(lucide::HISTORY)
                    .size(ultima_egui::Size::Sm),
            )
            .tip(t("What this sitting changed, with a note, saved as a revision"));
        if record.clicked() {
            self.session.open = true;
        }
        let history = ui
            .add(
                ultima_egui::Button::new(t("History…"))
                    .secondary()
                    .leading_icon(lucide::HISTORY)
                    .size(ultima_egui::Size::Sm),
            )
            .tip(Command::History.with_key(t("Every revision, what changed since, compare and restore")));
        if history.clicked() {
            self.open_history();
        }
        if self.document.is_none() {
            crate::ui::empty_note(ui, t("Save the model to a file to start its history. Every save then writes a revision here."));
            return;
        }
        if self.build_log.is_empty() {
            crate::ui::empty_note(ui, t("Every save writes a revision here, with what changed in it."));
            return;
        }
        let mut open = None;
        egui::ScrollArea::vertical().id_salt("litor.bottom.revisions").show(ui, |ui| {
            for record in self.build_log.iter().rev().take(50) {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("r{}", record.revision))
                            .monospace()
                            .size(theme::text::LABEL)
                            .color(theme::ink_muted()),
                    );
                    let s = &record.stats;
                    let mut what = Vec::new();
                    for (n, label) in [
                        (s.added, "{n} added"),
                        (s.removed, "{n} removed"),
                        (s.moved, "{n} moved"),
                        (s.painted, "{n} painted"),
                        (s.restepped, "{n} restepped"),
                    ] {
                        if n > 0 {
                            what.push(tf(label, &[("n", &n)]));
                        }
                    }
                    let what = if what.is_empty() { tf("{n} parts", &[("n", &s.parts)]) } else { what.join(" · ") };
                    ui.label(RichText::new(what).size(theme::text::LABEL).color(theme::ink()));
                    if !record.note.is_empty() {
                        ui.label(RichText::new(&record.note).size(theme::text::LABEL).color(theme::ink_muted()));
                    }
                    if ui
                        .add(ultima_egui::Button::new(t("Open")).ghost().size(ultima_egui::Size::Sm))
                        .tip(t("The model as it was at this revision, as a new unsaved model"))
                        .clicked()
                    {
                        open = Some(record.revision);
                    }
                });
            }
        });
        if let Some(revision) = open {
            self.ask_open_revision(revision);
        }
    }

    /// What the status line has said, newest first.
    fn logs_tab(&mut self, ui: &mut egui::Ui) {
        let now = Instant::now();
        if self.status_log.latest().is_none() {
            crate::ui::empty_note(ui, t("Nothing has happened yet."));
            return;
        }
        egui::ScrollArea::vertical().id_salt("litor.bottom.logs").show(ui, |ui| {
            for entry in self.status_log.iter() {
                ui.horizontal(|ui| {
                    ui.add_sized(
                        [72.0, theme::metric::ICON],
                        egui::Label::new(
                            RichText::new(crate::status::age(now.saturating_duration_since(entry.at)))
                                .size(theme::text::LABEL)
                                .color(theme::ink_muted()),
                        ),
                    );
                    let (rect, _) = ui.allocate_exact_size(Vec2::splat(theme::metric::ICON_SM), Sense::hover());
                    match entry.kind {
                        Kind::Error => paint_glyph(ui, lucide::CIRCLE_X, rect, theme::bad()),
                        Kind::Warn => paint_dot(ui, rect.center(), theme::warn()),
                        Kind::Info => {}
                    }
                    let ink = if entry.kind == Kind::Error { theme::bad() } else { theme::ink() };
                    ui.label(RichText::new(&entry.text).size(theme::text::LABEL).color(ink));
                });
            }
        });
    }

    /// ANALYZE's findings: each thing that wants a look, and the way to it.
    /// The rows are drawn in `app/p1analyze.rs`; a finding whose way lies
    /// outside ANALYZE comes back here.
    fn findings_tab(&mut self, ui: &mut egui::Ui) {
        let findings = self.findings(ui.ctx());
        if let Some(finding) = self.analyze_findings(ui, &findings) {
            self.look_at(finding);
        }
    }

    /// POSE's saved poses, as cards: the rest pose first, then each saved
    /// one. See `app/pose_docks.rs`.
    fn poses_tab(&mut self, ui: &mut egui::Ui) {
        self.poses_tab_body(ui);
    }

    /// PHOTO's shots, side by side. Clicking one puts it back; the current
    /// one has the orange edge.
    fn shots_tab(&mut self, ui: &mut egui::Ui) {
        self.photo_sync(ui.ctx());
        ui.horizontal(|ui| {
            self.shell_button(ui, Command::CreateShot, Some(lucide::CAMERA));
        });
        if self.shots.is_empty() {
            crate::ui::empty_note(ui, t("Frame a picture and capture it: a shot keeps the camera, light and pose together."));
            return;
        }
        let picked = crate::ui::photo::shot_strip(ui, &self.shots, &self.photo_draft.info.shots, self.photo_draft.current);
        if let Some(index) = picked {
            let action = crate::ui::photo::ShotAction::Apply(index);
            self.shot_action(action);
            self.after_shot_action(action);
        }
    }

    /// PHOTO's render queue: each render, where it is, and what to do about
    /// it.
    fn render_queue_tab(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            self.shell_button(ui, Command::RenderShots, None);
        });
        let rows = self.queue_rows();
        if rows.is_empty() {
            crate::ui::empty_note(ui, t("Nothing rendering. Render this shot, from a shot's menu, queues just that one."));
            return;
        }
        if let Some(action) = crate::ui::photo::render_queue(ui, &rows) {
            self.queue_action(action);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_workspace_has_its_own_tabs_and_ends_in_logs() {
        for tab in Tab::ALL {
            let tabs = tabs_for(tab);
            assert!(!tabs.is_empty());
            assert_eq!(*tabs.last().unwrap(), BottomTab::Logs, "{tab:?}");
        }
        assert_eq!(tabs_for(Tab::Build)[0], BottomTab::Steps);
        assert_eq!(tabs_for(Tab::Pose)[0], BottomTab::Poses);
        assert_eq!(tabs_for(Tab::Analyze)[0], BottomTab::Findings);
        assert_eq!(tabs_for(Tab::Photo)[0], BottomTab::Shots);
    }

    #[test]
    fn the_panel_starts_closed_unless_the_workspace_is_about_it() {
        let shell = Shell::default();
        assert!(!shell.is_open(Tab::Build));
        assert!(!shell.is_open(Tab::Photo));
        assert!(shell.is_open(Tab::Pose));
        assert!(shell.is_open(Tab::Analyze));
    }

    #[test]
    fn each_workspace_remembers_its_own_panel() {
        let mut shell = Shell::default();
        shell.show(Tab::Build, BottomTab::Logs);
        shell.set_open(Tab::Pose, false);
        assert!(shell.is_open(Tab::Build));
        assert_eq!(shell.chosen(Tab::Build), BottomTab::Logs);
        assert!(!shell.is_open(Tab::Pose));
        // The others are untouched.
        assert!(!shell.is_open(Tab::Photo));
        assert_eq!(shell.chosen(Tab::Photo), BottomTab::Shots);
        // A tab the workspace does not have falls back to its first.
        shell.chosen[slot(Tab::Analyze)] = BottomTab::Steps;
        assert_eq!(shell.chosen(Tab::Analyze), BottomTab::Findings);
    }

    #[test]
    fn the_health_line_is_counts_and_nothing_when_all_is_well() {
        assert_eq!(health_text(&[]), None);
        let text = health_text(&[
            Finding { look: Look::Review, count: 31 },
            Finding { look: Look::Collisions, count: 2 },
        ]);
        assert_eq!(text.as_deref(), Some("31 to review · 2 collisions"));
        let many = health_text(&[
            Finding { look: Look::Collisions, count: 372 },
            Finding { look: Look::Placeholders, count: 25 },
            Finding { look: Look::Unsupported, count: 64 },
            Finding { look: Look::Groups, count: 114 },
            Finding { look: Look::TipsOver, count: 1 },
        ]);
        assert_eq!(many.as_deref(), Some("372 collisions · 25 placeholders · 3 more"));
        assert_eq!(Finding { look: Look::Collisions, count: 1 }.short(), "1 collision");
        assert_eq!(Finding { look: Look::Placeholders, count: 1234 }.short(), "1,234 placeholders");
    }

    #[test]
    fn a_file_name_reads_as_a_title() {
        assert_eq!(readable_name("black-lion.ldr"), "Black Lion");
        assert_eq!(readable_name("black lion.ldr"), "Black Lion");
        assert_eq!(readable_name("clockwork_dragon.mpd"), "Clockwork Dragon");
        assert_eq!(readable_name("Model"), "Model");
        assert_eq!(readable_name("  "), "");
    }

    #[test]
    fn the_shells_glyphs_are_in_the_font() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx);
        let mut output = ctx.run_ui(Default::default(), |_| {});
        output.textures_delta.clear();
        let font = ultima_egui::icon_font(16.0);
        for glyph in [
            lucide::X,
            lucide::CHECK,
            lucide::CLOUD_OFF,
            lucide::LOADER_CIRCLE,
            lucide::CIRCLE_X,
            lucide::UPLOAD,
            lucide::MESSAGE_CIRCLE,
            lucide::CHEVRON_UP,
            lucide::CHEVRON_DOWN,
            lucide::HISTORY,
            lucide::CAMERA,
        ] {
            assert!(ctx.fonts_mut(|f| f.has_glyph(&font, glyph)), "U+{:04X} is not in the icon font", glyph as u32);
        }
    }
}
