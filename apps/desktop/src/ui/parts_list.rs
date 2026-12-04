//! The parts list, drawn: one row per part and colour with how many, what it
//! costs by BrickLink's stock average, and what the list adds up to — and how
//! much of it that is.
//!
//! Plain data in, what was pressed out; `app/parts_list.rs` builds the rows
//! in the interface's language and does everything that touches the model or
//! asks a shop, so `tests/parts_list_ui.rs` can drive the window without
//! either.
//!
//! **A price is never shown bare.** A row's tooltip says where it comes from,
//! in which currency, and when it was fetched; the footer says how many of the
//! lines are priced, and a sum over some of them says that it is.

use egui::{Align2, FontId, Rect, RichText, Sense, Ui};

use litor_build::part_checks::Status;

use crate::i18n::{t, tf};
use crate::theme;
use crate::ui::kit::{self, Tip};
use ultima_egui::icons as lucide;

/// How the rows are grouped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Group {
    #[default]
    None,
    /// By where the part is in the library's categories.
    Category,
    Colour,
    /// By the step each part is placed in.
    Step,
    /// By whether the line is priced.
    Price,
}

impl Group {
    pub const ALL: [Self; 5] = [Self::None, Self::Category, Self::Colour, Self::Step, Self::Price];

    pub fn label(self) -> &'static str {
        match self {
            Self::None => t("No grouping"),
            Self::Category => t("Category"),
            Self::Colour => t("Colour"),
            Self::Step => t("Step"),
            Self::Price => t("Price"),
        }
    }
}

/// What the rows are sorted by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Column {
    #[default]
    Part,
    Colour,
    Qty,
    Unit,
    Total,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sort {
    pub column: Column,
    pub ascending: bool,
}

impl Default for Sort {
    fn default() -> Self {
        Self { column: Column::Part, ascending: true }
    }
}

/// What a row says of its price.
#[derive(Debug, Clone, PartialEq)]
pub enum PriceShown {
    /// A price, from BrickLink, as of a date.
    Priced { unit: String, total: String, old: bool },
    /// Settled: nothing more to ask, and why.
    No(String),
    /// Could be asked; has not been.
    NotAsked,
}

/// What a row says of its web check (what LEFA's web side found out about the
/// part in the linked revision).
#[derive(Debug, Clone, PartialEq)]
pub enum WebShown {
    /// No checks are on screen: the column is not drawn.
    Off,
    /// The check says nothing of this line, or is not of the model as it is.
    NotChecked,
    Checked { status: Status, note: String },
}

/// The words for a status.
pub fn status_words(status: Status) -> &'static str {
    match status {
        Status::Ok => t("Available"),
        Status::Scarce => t("Scarce"),
        Status::Unavailable => t("Cannot be bought"),
        Status::Substitute => t("Stand-in suggested"),
        Status::Unknown => t("Unknown"),
    }
}

/// The icon and ink a status is drawn with.
fn status_look(status: Status) -> (char, egui::Color32) {
    match status {
        Status::Ok => (lucide::CIRCLE_CHECK, theme::good()),
        Status::Scarce => (lucide::TRIANGLE_ALERT, theme::warn()),
        Status::Unavailable => (lucide::CIRCLE_X, theme::bad()),
        Status::Substitute => (lucide::REPLACE, theme::warn()),
        Status::Unknown => (lucide::CIRCLE_HELP, theme::ink_muted()),
    }
}

/// One line of the list.
#[derive(Debug, Clone, PartialEq)]
pub struct RowView {
    /// Stable: what a click names.
    pub key: String,
    pub part: String,
    pub name: String,
    pub colour: String,
    pub rgb: [u8; 3],
    pub alpha: u8,
    pub qty: u32,
    pub price: PriceShown,
    /// Everything a tooltip says about the price, or why there is none.
    pub price_tip: String,
    pub web: WebShown,
    /// Everything a tooltip says about the web check: its source, when it was
    /// made and for which version, or why the line is not checked.
    pub web_tip: String,
    /// Clicking selects these parts in the model; a line with none placed
    /// (a missing part, a hose) has nothing to select.
    pub can_select: bool,
}

/// A heading over its rows.
#[derive(Debug, Clone, PartialEq)]
pub struct HeaderView {
    pub title: String,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    Header(HeaderView),
    Row(RowView),
}

/// The footer: what the list adds up to, and how much of it that is.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Footer {
    /// "37 of 52 lines priced".
    pub coverage: String,
    /// "Sum of the 37 priced lines: 123,456 KRW" or "Total: …".
    pub sum: String,
    /// The sum is over part of the list only.
    pub partial: bool,
    /// What the sum leaves out, in words; empty when nothing.
    pub left_out: String,
    /// "BrickLink, stock average, new · KRW · prices from … to …".
    pub source: String,
    /// What the price is not.
    pub limits: String,
}

/// What the buttons offer.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Buttons {
    /// Prices never fetched, among all lines.
    pub missing: usize,
    /// Of the rows picked in the list, the ones with no price or an old one.
    pub picked_to_get: usize,
    /// Rows picked.
    pub picked: usize,
    /// Prices more than a week old.
    pub old: usize,
    /// A batch is going: done and total.
    pub running: Option<(usize, usize)>,
    /// Why nothing can be asked right now, when it cannot (no address, the
    /// proxy is being left alone).
    pub blocked: Option<String>,
    pub can_find_cheaper: bool,
}

/// The web check's controls and the line that says what it is.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct WebBar {
    /// Draw the column: there is an answer to show.
    pub column: bool,
    /// "Web check as of v12, checked 2026-12-04", or why there is none.
    pub header: String,
    pub header_warn: bool,
    /// The button's label: Get, or Refresh once there is an answer.
    pub get_label: String,
    pub can_get: bool,
    /// Why the button is off, when it is.
    pub blocked: Option<String>,
    pub running: bool,
    pub only_problems: bool,
    /// The filter has something to filter by.
    pub can_filter: bool,
    /// Lines with a problem.
    pub problems: usize,
}

pub struct View<'a> {
    pub query: &'a mut String,
    pub group: Group,
    pub sort: Sort,
    pub items: &'a [Item],
    pub selected: &'a std::collections::BTreeSet<String>,
    pub footer: &'a Footer,
    pub buttons: &'a Buttons,
    /// A line about what just happened, and whether it is a warning.
    pub note: Option<&'a (String, bool)>,
    pub currency: &'a str,
    pub web: &'a WebBar,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Sort(Column),
    Group(Group),
    /// A row was clicked; `many` is Cmd/Ctrl/Shift held.
    Click { key: String, many: bool },
    ClearPicked,
    /// Fetch the prices never fetched.
    GetMissing,
    /// Fetch the picked rows' missing and old prices.
    GetPicked,
    /// Fetch the old ones again.
    GetOld,
    CancelFetch,
    ExportCsv,
    FindCheaper,
    /// Ask LEFA for the web check of the linked revision.
    GetWebChecks,
    OnlyProblems(bool),
}

/// The height of a row and of a heading.
pub const ROW_H: f32 = 24.0;

/// The column widths, left to right, besides the name, which takes the rest.
const COLOUR_W: f32 = 150.0;
const PART_W: f32 = 84.0;
const QTY_W: f32 = 48.0;
const UNIT_W: f32 = 96.0;
const TOTAL_W: f32 = 108.0;
const WEB_W: f32 = 190.0;

fn muted(text: &str) -> RichText {
    RichText::new(text).size(theme::text::LABEL).color(theme::ink_muted())
}

fn body(text: &str) -> RichText {
    RichText::new(text).size(theme::text::BODY).color(theme::ink())
}

fn font() -> FontId {
    FontId::proportional(theme::text::BODY)
}

/// The words a screen reader says for a row.
pub fn row_label(row: &RowView) -> String {
    let price = match &row.price {
        PriceShown::Priced { unit, total, .. } => tf("{unit} each, {total} in all", &[("unit", unit), ("total", total)]),
        PriceShown::No(why) => tf("no price: {why}", &[("why", why)]),
        PriceShown::NotAsked => t("price not asked yet").to_owned(),
    };
    let web = match &row.web {
        WebShown::Off => String::new(),
        WebShown::NotChecked => format!(", {}", t("web check: not checked")),
        WebShown::Checked { status, note } if note.is_empty() => format!(", {}", tf("web check: {status}", &[("status", &status_words(*status))])),
        WebShown::Checked { status, note } => format!(", {}", tf("web check: {status}, {note}", &[("status", &status_words(*status)), ("note", note)])),
    };
    format!("{} {}, {}, {}, {}{}", row.part, row.name, row.colour, tf("{n} parts", &[("n", &row.qty)]), price, web)
}

/// The window's insides. Returns what was pressed.
pub fn panel(ui: &mut Ui, view: View<'_>) -> Vec<Action> {
    let View { query, group, sort, items, selected, footer, buttons, note, currency, web } = view;
    let mut actions = Vec::new();
    ui.spacing_mut().item_spacing.y = theme::space::SM;

    // Search and grouping.
    ui.horizontal(|ui| {
        let width = (ui.available_width() - 330.0).max(140.0);
        ui.add(kit::TextEdit::singleline(query).hint_text(t("Search part, name, colour")).desired_width(width));
        ui.label(muted(t("Group by")));
        for g in Group::ALL {
            if ui.add(kit::Button::selectable(group == g, g.label()).small()).clicked() {
                actions.push(Action::Group(g));
            }
        }
    });

    // The price buttons: each says how many requests it makes.
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(theme::space::SM, theme::space::SM);
        let idle = buttons.running.is_none();
        let free = idle && buttons.blocked.is_none();
        let missing = ui.add_enabled(free && buttons.missing > 0, kit::Button::new(tf("Get prices ({n})", &[("n", &buttons.missing)])).primary());
        if missing.clicked() {
            actions.push(Action::GetMissing);
        }
        let missing = if let Some(why) = &buttons.blocked {
            missing.disabled_tip(why.as_str())
        } else if buttons.missing == 0 && idle {
            missing.disabled_tip(t("Every line that can be priced has a price"))
        } else {
            missing.tip(t("Asks BrickLink once for each line below that has no price yet. Only part numbers and colour numbers are sent."))
        };
        let _ = missing;
        if buttons.picked > 0 {
            let r = ui.add_enabled(free && buttons.picked_to_get > 0, kit::Button::new(tf("Get prices for the {p} picked ({n})", &[("p", &buttons.picked), ("n", &buttons.picked_to_get)])));
            if r.clicked() {
                actions.push(Action::GetPicked);
            }
            r.tip(t("Asks BrickLink for the picked lines that have no price or an old one"));
        }
        if buttons.old > 0 {
            let r = ui.add_enabled(free, kit::Button::new(tf("Refresh old prices ({n})", &[("n", &buttons.old)])));
            if r.clicked() {
                actions.push(Action::GetOld);
            }
            r.tip(t("These were fetched more than a week ago. They are shown as they are until you refresh them."));
        }
        if let Some((done, total)) = buttons.running {
            ui.add(ultima_egui::Spinner::new());
            ui.label(muted(&tf("Getting prices {done} of {total}", &[("done", &done), ("total", &total)])));
            if kit::button(ui, t("Cancel")).tip(t("Stop asking. What has come back is kept.")).clicked() {
                actions.push(Action::CancelFetch);
            }
        }
        if buttons.picked > 0 && kit::button(ui, t("Clear picked")).clicked() {
            actions.push(Action::ClearPicked);
        }
    });
    if let Some(why) = &buttons.blocked {
        ui.add(egui::Label::new(RichText::new(why).size(theme::text::LABEL).color(theme::warn())).wrap());
    }
    if let Some((text, warn)) = note {
        let colour = if *warn { theme::warn() } else { theme::ink_muted() };
        ui.add(egui::Label::new(RichText::new(text).size(theme::text::LABEL).color(colour)).wrap());
    }

    // The web check: asked for on a press, never on opening the window.
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(theme::space::SM, theme::space::SM);
        let get = ui.add_enabled(web.can_get && !web.running, kit::Button::new(web.get_label.as_str()));
        if get.clicked() {
            actions.push(Action::GetWebChecks);
        }
        let _ = match &web.blocked {
            Some(why) => get.disabled_tip(why.as_str()),
            None => get.tip(t("Asks LEFA what it found out about these parts in the version you synced: whether each can be bought, and stand-ins. Nothing is sent but the project and its version number.")),
        };
        if web.running {
            ui.add(ultima_egui::Spinner::new());
            ui.label(muted(t("Getting web checks")));
        }
        let label = if web.can_filter && web.problems > 0 {
            tf("Only lines with a problem ({n})", &[("n", &web.problems)])
        } else {
            t("Only lines with a problem").to_owned()
        };
        let only = ui.add_enabled(web.can_filter, kit::Button::selectable(web.only_problems, label).small());
        if only.clicked() {
            actions.push(Action::OnlyProblems(!web.only_problems));
        }
        let _ = only.tip(t("Shows only the lines the web check marks as scarce, not available or with a stand-in")).disabled_tip(t("Get web checks first"));
    });
    if !web.header.is_empty() {
        let colour = if web.header_warn { theme::warn() } else { theme::ink_muted() };
        ui.add(egui::Label::new(RichText::new(&web.header).size(theme::text::LABEL).color(colour)).wrap());
    }

    // The column heads.
    let width = ui.available_width();
    let (head, _) = ui.allocate_exact_size(egui::vec2(width, ROW_H), Sense::hover());
    let cells = columns(head, web.column);
    let heads: [(Column, Rect, &str, Align2); 5] = [
        (Column::Colour, cells.colour, t("Colour"), Align2::LEFT_CENTER),
        (Column::Part, cells.part, t("Part"), Align2::LEFT_CENTER),
        (Column::Qty, cells.qty, t("Qty"), Align2::RIGHT_CENTER),
        (Column::Unit, cells.unit, t("Each"), Align2::RIGHT_CENTER),
        (Column::Total, cells.total, t("Line total"), Align2::RIGHT_CENTER),
    ];
    for (column, rect, text, align) in heads {
        let response = ui.interact(rect, ui.next_auto_id().with(("parts-list-head", column as u8)), Sense::click());
        let colour = if sort.column == column { theme::ink() } else { theme::ink_muted() };
        let at = if align == Align2::LEFT_CENTER { rect.left_center() } else { rect.right_center() };
        let shown = ui.painter().text(at, align, text, FontId::proportional(theme::text::LABEL), colour);
        if sort.column == column {
            let arrow = if sort.ascending { lucide::ARROW_UP } else { lucide::ARROW_DOWN };
            let x = if align == Align2::LEFT_CENTER { shown.right() + 8.0 } else { shown.left() - 8.0 };
            ui.painter().text(egui::pos2(x, rect.center().y), Align2::CENTER_CENTER, arrow, ultima_egui::icon_font(theme::metric::ICON_SM), colour);
        }
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{} {text}", t("Sort by"))));
        if response.clicked() {
            actions.push(Action::Sort(column));
        }
    }
    ui.painter().text(
        cells.name.left_center(),
        Align2::LEFT_CENTER,
        t("Name"),
        FontId::proportional(theme::text::LABEL),
        theme::ink_muted(),
    );
    if web.column {
        ui.painter().text(cells.web.left_center(), Align2::LEFT_CENTER, t("Web check"), FontId::proportional(theme::text::LABEL), theme::ink_muted());
    }
    kit::separator(ui);

    // The rows: only the ones on screen are drawn.
    let footer_h = 118.0;
    let room = (ui.available_height() - footer_h).max(120.0);
    if items.is_empty() {
        ui.add_space(theme::space::LG);
        ui.label(muted(t("No part matches")));
    }
    egui::ScrollArea::vertical().id_salt("litor.parts_list.rows").max_height(room).auto_shrink([false, false]).show_rows(
        ui,
        ROW_H,
        items.len(),
        |ui, range| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for item in &items[range] {
                match item {
                    Item::Header(h) => header_row(ui, h),
                    Item::Row(row) => {
                        if let Some(a) = row_ui(ui, row, selected.contains(&row.key), web.column) {
                            actions.push(a);
                        }
                    }
                }
            }
        },
    );

    // The footer: how much is priced, what that adds to, and what a price is.
    kit::separator(ui);
    ui.horizontal(|ui| {
        ui.label(RichText::new(&footer.coverage).size(theme::text::BODY).font(egui::FontId::new(theme::text::BODY, ultima_egui::family(600))).color(theme::ink()));
        ui.label(body(&footer.sum));
    });
    if footer.partial {
        ui.add(
            egui::Label::new(RichText::new(t("A partial sum: the lines without a price are not in it, so this is not what the list costs.")).size(theme::text::LABEL).color(theme::warn()))
                .wrap(),
        );
    }
    if !footer.left_out.is_empty() {
        ui.add(egui::Label::new(muted(&footer.left_out)).wrap());
    }
    ui.add(egui::Label::new(muted(&footer.source)).wrap());
    ui.add(egui::Label::new(muted(&footer.limits)).wrap());
    ui.horizontal(|ui| {
        if kit::button(ui, tf("Export CSV ({cur})…", &[("cur", &currency)])).tip(t("The list with its prices, each with its source and date; lines with no price say why")).clicked() {
            actions.push(Action::ExportCsv);
        }
        let find = ui.add_enabled(buttons.can_find_cheaper, kit::Button::new(t("Find cheaper parts…")));
        if find.clicked() {
            actions.push(Action::FindCheaper);
        }
        find.tip(t("Opens the Assistant: it looks at the most expensive lines for parts that fit and cost less. Nothing changes until you approve it."))
            .disabled_tip(t("Get some prices first"));
    });
    actions
}

/// The five cells of a row, and the name's between them.
struct Cells {
    colour: Rect,
    part: Rect,
    name: Rect,
    /// The web check's cell, empty when it is not drawn.
    web: Rect,
    qty: Rect,
    unit: Rect,
    total: Rect,
}

fn columns(row: Rect, with_web: bool) -> Cells {
    let pad = theme::space::MD;
    let inner = row.shrink2(egui::vec2(pad, 0.0));
    let cell = |from: f32, width: f32| Rect::from_min_size(egui::pos2(from, inner.top()), egui::vec2(width, inner.height()));
    let colour = cell(inner.left(), COLOUR_W);
    let part = cell(colour.right() + pad, PART_W);
    let total = cell(inner.right() - TOTAL_W, TOTAL_W);
    let unit = cell(total.left() - UNIT_W, UNIT_W);
    let qty = cell(unit.left() - QTY_W, QTY_W);
    // The web check's cell takes what it wants, but the name keeps room to
    // read: in a narrow window the check is the one that shrinks.
    let room = (qty.left() - pad) - (part.right() + pad);
    let web_w = (room - 120.0 - pad).clamp(90.0, WEB_W);
    let beyond = if with_web { (qty.left() - pad - web_w).max(part.right() + pad) } else { (qty.left() - pad).max(part.right() + pad) };
    let name = Rect::from_min_max(egui::pos2(part.right() + pad, inner.top()), egui::pos2(beyond, inner.bottom()));
    let web = if with_web {
        Rect::from_min_max(egui::pos2(beyond + pad, inner.top()), egui::pos2((qty.left() - pad).max(beyond + pad), inner.bottom()))
    } else {
        Rect::from_min_size(egui::pos2(qty.left(), inner.top()), egui::vec2(0.0, inner.height()))
    };
    Cells { colour, part, name, web, qty, unit, total }
}

fn header_row(ui: &mut Ui, h: &HeaderView) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), ROW_H), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, theme::group());
    let at = rect.left_center() + egui::vec2(theme::space::MD, 0.0);
    let title = ui.painter().text(at, Align2::LEFT_CENTER, &h.title, FontId::new(theme::text::BODY, ultima_egui::family(600)), theme::ink());
    ui.painter().text(
        egui::pos2(title.right() + theme::space::LG, rect.center().y),
        Align2::LEFT_CENTER,
        &h.detail,
        FontId::proportional(theme::text::LABEL),
        theme::ink_muted(),
    );
}

fn row_ui(ui: &mut Ui, row: &RowView, picked: bool, with_web: bool) -> Option<Action> {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(ui.available_width(), ROW_H), Sense::click());
    let label = row_label(row);
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, picked, label.clone()));
    if !ui.is_rect_visible(rect) {
        return None;
    }
    if picked {
        ui.painter().rect_filled(rect, 0.0, theme::selected());
    } else if response.hovered() {
        ui.painter().rect_filled(rect, 0.0, theme::hover());
    }
    let cells = columns(rect, with_web);
    let painter = ui.painter();
    let ink = theme::ink();
    // Colour: a chip and its name.
    let chip = Rect::from_min_size(egui::pos2(cells.colour.left(), cells.colour.center().y - 7.0), egui::vec2(14.0, 14.0));
    crate::ui::inspector::swatch_rect(ui, chip, row.rgb, row.alpha);
    let painter_c = painter.with_clip_rect(Rect::from_min_max(egui::pos2(chip.right() + 6.0, cells.colour.top()), cells.colour.right_bottom()));
    painter_c.text(egui::pos2(chip.right() + 6.0, cells.colour.center().y), Align2::LEFT_CENTER, &row.colour, font(), ink);
    painter.text(cells.part.left_center(), Align2::LEFT_CENTER, &row.part, font(), ink);
    painter.with_clip_rect(cells.name).text(cells.name.left_center(), Align2::LEFT_CENTER, &row.name, font(), theme::ink_muted());
    painter.text(cells.qty.right_center(), Align2::RIGHT_CENTER, row.qty.to_string(), font(), ink);
    match &row.price {
        PriceShown::Priced { unit, total, old } => {
            let colour = if *old { theme::warn() } else { ink };
            let shown = painter.text(cells.unit.right_center(), Align2::RIGHT_CENTER, unit, font(), colour);
            if *old {
                // A clock before the price: fetched more than a week ago.
                painter.text(
                    egui::pos2(shown.left() - 9.0, cells.unit.center().y),
                    Align2::CENTER_CENTER,
                    lucide::CLOCK,
                    ultima_egui::icon_font(theme::metric::ICON_SM),
                    colour,
                );
            }
            painter.text(cells.total.right_center(), Align2::RIGHT_CENTER, total, font(), colour);
        }
        PriceShown::No(_) => {
            painter.text(cells.total.right_center(), Align2::RIGHT_CENTER, t("no price"), font(), theme::ink_muted());
        }
        PriceShown::NotAsked => {
            painter.text(cells.total.right_center(), Align2::RIGHT_CENTER, "\u{2014}", font(), theme::ink_muted());
        }
    }
    if with_web {
        web_cell(ui, row, cells.web);
    }
    // One tooltip: the web check's over its own cell, the price's elsewhere.
    let on_web = with_web && ui.input(|i| i.pointer.hover_pos()).is_some_and(|p| cells.web.contains(p));
    let response = response.on_hover_text(if on_web { &row.web_tip } else { &row.price_tip });
    if response.clicked() {
        let many = ui.input(|i| i.modifiers.command || i.modifiers.shift);
        return Some(Action::Click { key: row.key.clone(), many });
    }
    None
}

/// The web check's cell: an icon for the status and one line of what the web
/// said, in the status's ink.
fn web_cell(ui: &Ui, row: &RowView, cell: Rect) {
    let painter = ui.painter().with_clip_rect(cell);
    let icon_font = ultima_egui::icon_font(theme::metric::ICON_SM);
    let (icon, ink, text) = match &row.web {
        WebShown::Off => return,
        WebShown::NotChecked => (lucide::CIRCLE_DASHED, theme::ink_muted(), t("not checked").to_owned()),
        WebShown::Checked { status, note } => {
            let (icon, ink) = status_look(*status);
            let text = if note.is_empty() { status_words(*status).to_owned() } else { note.clone() };
            (icon, ink, text)
        }
    };
    painter.text(egui::pos2(cell.left() + 7.0, cell.center().y), Align2::CENTER_CENTER, icon, icon_font, ink);
    painter.text(egui::pos2(cell.left() + 20.0, cell.center().y), Align2::LEFT_CENTER, text, FontId::proportional(theme::text::LABEL), ink);
}

// ---------------------------------------------------------------------------
// Before a Wanted list goes out
// ---------------------------------------------------------------------------

/// One line the web check flags, as the question before a Wanted list shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct AskRow {
    pub part: String,
    pub colour: String,
    pub qty: u32,
    pub status: Status,
    pub note: String,
    /// "3002 in Red instead": a suggestion, never applied by itself.
    pub suggestion: Option<String>,
}

pub struct AskView<'a> {
    /// What is about to go: "the BrickLink list", "the list for LEFA".
    pub intro: &'a str,
    /// "as of v12, checked 2026-12-04 · bricklink".
    pub basis: &'a str,
    pub rows: &'a [AskRow],
    pub unavailable: usize,
    pub go: &'a str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AskAction {
    Go,
    Cancel,
}

/// The question: what the web check flags in the list about to be sent, and,
/// for the lines that cannot be had, whether to keep or leave them out.
/// Nothing is changed by looking at it, and a stand-in is only ever said.
pub fn wanted_ask(ctx: &egui::Context, view: &AskView<'_>, leave_out: &mut bool) -> Option<AskAction> {
    let action = std::cell::Cell::new(None);
    let shown = crate::ui::dialogs::modal(
        ctx,
        crate::ui::dialogs::Frame {
            id: "litor.parts_list.ask",
            width: 560.0,
            icon: None,
            title: t("The web check flags some lines"),
            under: Some(view.basis),
            note: None,
            close: true,
        },
        |ui| {
            crate::ui::dialogs::section(ui, true, None, |ui| {
                ui.add(egui::Label::new(body(view.intro)).wrap());
                egui::ScrollArea::vertical().id_salt("litor.parts_list.ask.rows").max_height(230.0).auto_shrink([false, true]).show(ui, |ui| {
                    for row in view.rows {
                        let (icon, ink) = status_look(row.status);
                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = theme::space::MD;
                            ui.label(RichText::new(icon.to_string()).font(ultima_egui::icon_font(theme::metric::ICON_SM)).color(ink));
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = theme::space::XXS;
                                let said = if row.note.is_empty() { status_words(row.status).to_owned() } else { format!("{} \u{2014} {}", status_words(row.status), row.note) };
                                ui.label(body(&format!("{} \u{b7} {} \u{d7} {}", row.part, row.colour, row.qty)));
                                ui.add(egui::Label::new(RichText::new(said).size(theme::text::LABEL).color(ink)).wrap());
                                if let Some(s) = &row.suggestion {
                                    ui.add(egui::Label::new(muted(&tf("Suggestion: {s}. Nothing is swapped for you.", &[("s", s)]))).wrap());
                                }
                            });
                        });
                    }
                });
                if view.unavailable > 0 {
                    kit::separator(ui);
                    if ui.add(ultima_egui::Radio::new(!*leave_out, t("Keep them in the list"))).clicked() {
                        *leave_out = false;
                    }
                    let label = crate::i18n::plural(view.unavailable, "Leave the {n} line that is not available out", "Leave the {n} lines that are not available out");
                    if ui.add(ultima_egui::Radio::new(*leave_out, label)).clicked() {
                        *leave_out = true;
                    }
                }
            });
        },
        |ui| {
            if ui.add(ultima_egui::Button::new(view.go).primary().size(ultima_egui::Size::Sm)).clicked() {
                action.set(Some(AskAction::Go));
            }
            if ui.add(ultima_egui::Button::new(t("Cancel")).ghost().size(ultima_egui::Size::Sm)).clicked() {
                action.set(Some(AskAction::Cancel));
            }
        },
    );
    let mut action = action.take();
    if shown.dismissed && action.is_none() {
        action = Some(AskAction::Cancel);
    }
    action
}
