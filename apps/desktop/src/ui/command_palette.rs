//! Cmd+K, drawn: one search row and what it finds, grouped by kind.
//!
//! Four kinds of thing answer a search (the U09 board): the commands, the
//! parts already in the model, the parts in the library, and the places the
//! app can go. The app works out the rows (`app/palette.rs`); this draws
//! them, moves the highlight and says which one was chosen, which is what
//! lets a test type and press Enter without a window or a GPU.

use egui::{Align, Align2, CornerRadius, FontId, Id, Key, Layout, Margin, Modifiers, RichText, Sense, Stroke, Ui, vec2};
use ultima_egui::icons as lucide;

use super::shortcuts::keycap;
use crate::i18n::t;
use crate::theme;

/// The palette's width, from the board.
pub const WIDTH: f32 = 640.0;
/// How far down the window it opens: just under the viewport's option bar.
const TOP: f32 = 110.0;
/// A result row.
const ROW: f32 = 38.0;
const RADIUS: CornerRadius = theme::radius::BAR;

/// What a row is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    /// A command, run as the menus run it.
    Action,
    /// A part instance in the open model: choosing selects it.
    Model,
    /// A part from the library: choosing picks it up to place.
    Part,
    /// A workspace, or a page of Preferences.
    GoTo,
}

impl Kind {
    pub const ALL: [Self; 4] = [Self::Action, Self::Model, Self::Part, Self::GoTo];

    /// The group's heading.
    pub fn title(self) -> &'static str {
        match self {
            Self::Action => t("Actions"),
            Self::Model => t("In this model"),
            Self::Part => t("Parts to add"),
            Self::GoTo => t("Go to"),
        }
    }

    /// Tab steps through the kinds, then back to all of them.
    pub fn next(filter: Option<Self>, back: bool) -> Option<Self> {
        let mut order: Vec<Option<Self>> = vec![None];
        order.extend(Self::ALL.into_iter().map(Some));
        let at = order.iter().position(|f| *f == filter).unwrap_or(0);
        let n = order.len();
        order[if back { (at + n - 1) % n } else { (at + 1) % n }]
    }
}

/// One result.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub kind: Kind,
    pub icon: char,
    pub label: String,
    /// Muted words after the label: the workspace, the step, the number.
    pub detail: String,
    /// The key that does the same, when there is one.
    pub key: String,
    /// Why it cannot run now, for a command that cannot.
    pub blocked: Option<String>,
}

/// The palette between frames.
#[derive(Debug, Default)]
pub struct State {
    pub query: String,
    /// The highlighted row, among the rows shown.
    pub cursor: usize,
    /// Only one kind, after Tab.
    pub filter: Option<Kind>,
    /// Focus the search on the first frame it is shown.
    pub fresh: bool,
}

impl State {
    /// As it is on opening: empty, every kind, the search focused.
    pub fn reset(&mut self) {
        *self = Self { fresh: true, ..Self::default() };
    }
}

/// What the palette was asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reply {
    /// Run this entry: an index into the slice handed in.
    Run(usize),
    /// Put away with nothing chosen.
    Close,
}

/// How well `query` matches `text`, or `None` when it does not.
///
/// Every query character must appear in order. Matches at the start of a word
/// and runs of consecutive characters score higher, so "mx" finds "Mirror X"
/// before "Select same type + colour".
pub fn fuzzy_score(query: &str, text: &str) -> Option<i32> {
    let query: Vec<char> = query.to_lowercase().chars().filter(|c| !c.is_whitespace()).collect();
    if query.is_empty() {
        return Some(0);
    }
    let text: Vec<char> = text.to_lowercase().chars().collect();
    let mut score = 0;
    let mut qi = 0;
    let mut last: Option<usize> = None;
    for (ti, c) in text.iter().enumerate() {
        if qi < query.len() && *c == query[qi] {
            let word_start = ti == 0 || !text[ti - 1].is_alphanumeric();
            score += if word_start { 10 } else { 1 };
            if last.is_some_and(|l| l + 1 == ti) {
                score += 5;
            }
            last = Some(ti);
            qi += 1;
        }
    }
    (qi == query.len()).then_some(score - text.len() as i32 / 8)
}

/// The rows the filter lets through, as indices into `entries`.
pub fn visible(entries: &[Entry], filter: Option<Kind>) -> Vec<usize> {
    entries.iter().enumerate().filter(|(_, e)| filter.is_none_or(|k| e.kind == k)).map(|(i, _)| i).collect()
}

/// Draw the palette over everything, dimming the rest.
pub fn show(ctx: &egui::Context, state: &mut State, entries: &[Entry]) -> Option<Reply> {
    // The keys are read before the search box sees them: Tab must not move
    // the focus, and Escape must not just leave the box.
    let (escape, tab, back_tab, up, down, enter) = ctx.input_mut(|i| {
        (
            i.consume_key(Modifiers::NONE, Key::Escape),
            i.consume_key(Modifiers::NONE, Key::Tab),
            i.consume_key(Modifiers::SHIFT, Key::Tab),
            i.key_pressed(Key::ArrowUp),
            i.key_pressed(Key::ArrowDown),
            i.key_pressed(Key::Enter),
        )
    });
    if escape {
        return Some(Reply::Close);
    }
    if tab || back_tab {
        state.filter = Kind::next(state.filter, back_tab);
        state.cursor = 0;
    }
    let shown = visible(entries, state.filter);
    let count = shown.len();
    state.cursor = state.cursor.min(count.saturating_sub(1));
    if down && count > 0 {
        state.cursor = (state.cursor + 1) % count;
    }
    if up && count > 0 {
        state.cursor = (state.cursor + count - 1) % count;
    }
    let mut reply = None;
    if enter && let Some(index) = shown.get(state.cursor) {
        reply = Some(Reply::Run(*index));
    }

    let id = Id::unique("litor.palette");
    let area = egui::Modal::default_area(id).anchor(Align2::CENTER_TOP, vec2(0.0, TOP));
    let frame = egui::Frame::NONE
        .fill(theme::raised())
        .stroke(Stroke::new(1.0, theme::hairline_colour()))
        .corner_radius(RADIUS)
        .shadow(ultima_egui::shadow(ultima_egui::tokens::shadow::S700));
    let response = egui::Modal::new(id).area(area).frame(frame).backdrop_color(theme::SCRIM).show(ctx, |ui| {
        super::kit::dialog_body(ui);
        ui.set_width(WIDTH);
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        search_row(ui, state);
        theme::hairline(ui);
        let mut clicked = None;
        egui::Frame::NONE.inner_margin(Margin::same(theme::space::MD as i8)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            egui::ScrollArea::vertical().max_height(420.0).auto_shrink([false, true]).show(ui, |ui| {
                let mut last: Option<Kind> = None;
                for (row, index) in shown.iter().enumerate() {
                    let entry = &entries[*index];
                    if last != Some(entry.kind) {
                        group_heading(ui, entry.kind.title());
                        last = Some(entry.kind);
                    }
                    if result_row(ui, entry, row == state.cursor).clicked() {
                        clicked = Some(*index);
                    }
                }
                if shown.is_empty() {
                    ultima_egui::EmptyState::new(t("Nothing matches"))
                        .icon(lucide::SEARCH_X)
                        .description(t("Try fewer letters, or Tab to look in another kind"))
                        .show(ui);
                }
            });
        });
        theme::hairline(ui);
        footer(ui, state.filter);
        clicked
    });
    if let Some(index) = response.inner {
        reply = Some(Reply::Run(index));
    }
    if response.backdrop_response.clicked() {
        reply = Some(Reply::Close);
    }
    reply
}

fn search_row(ui: &mut Ui, state: &mut State) {
    egui::Frame::NONE.inner_margin(Margin::symmetric(16, 12)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = theme::space::LG;
            let (icon, _) = ui.allocate_exact_size(vec2(theme::metric::ICON, 28.0), Sense::hover());
            ui.painter().text(icon.center(), Align2::CENTER_CENTER, lucide::SEARCH, ultima_egui::icon_font(theme::metric::ICON), theme::ink_muted());
            let room = ui.available_width() - 40.0;
            let edit = ui.add(
                egui::TextEdit::singleline(&mut state.query)
                    .id(Id::unique("litor.palette.query"))
                    .frame(egui::Frame::NONE)
                    .font(FontId::proportional(theme::text::TITLE))
                    .text_color(theme::ink())
                    .hint_text(RichText::new(t("Search actions, parts and places")).color(theme::ink_muted()))
                    .desired_width(room)
                    .lock_focus(true)
                    .return_key(None),
            );
            // The hint goes when something is typed; the name stays.
            crate::ui::name(&edit, t("Search actions, parts and places"));
            if state.fresh || !edit.has_focus() {
                edit.request_focus();
                state.fresh = false;
            }
            if edit.changed() {
                state.cursor = 0;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                keycap(ui, "Esc");
            });
        });
    });
}

fn group_heading(ui: &mut Ui, title: &str) {
    ui.add_space(theme::space::SM);
    ui.horizontal(|ui| {
        ui.add_space(theme::space::MD);
        ui.label(RichText::new(title).size(theme::text::LABEL).color(theme::ink_muted()));
    });
    ui.add_space(theme::space::XS);
}

fn result_row(ui: &mut Ui, entry: &Entry, current: bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
    let enabled = entry.blocked.is_none();
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, &entry.label));
    let fill = if current {
        Some(theme::selected())
    } else if response.hovered() {
        Some(theme::hover())
    } else {
        None
    };
    if let Some(fill) = fill {
        ui.painter().rect_filled(rect, theme::radius::CARD, fill);
    }
    if current {
        response.scroll_to_me(None);
    }
    let ink = if enabled { theme::ink() } else { theme::ink_muted() };
    let painter = ui.painter();
    let mut x = rect.left() + theme::space::MD;
    painter.text(egui::pos2(x + theme::metric::ICON / 2.0, rect.center().y), Align2::CENTER_CENTER, entry.icon, ultima_egui::icon_font(theme::metric::ICON), ink);
    x += theme::metric::ICON + theme::space::XL;

    // The key first, from the right, so the words know how much room is left.
    let mut right = rect.right() - theme::space::MD;
    if !entry.key.is_empty() {
        let font = FontId::proportional(theme::text::LABEL);
        let galley = painter.layout_no_wrap(entry.key.clone(), font, theme::ink_muted());
        let cap = egui::Rect::from_min_size(
            egui::pos2(right - galley.size().x - 2.0 * theme::space::SM, rect.center().y - 10.0),
            vec2(galley.size().x + 2.0 * theme::space::SM, 20.0),
        );
        painter.rect(cap, theme::radius::ITEM, theme::canvas(), Stroke::new(1.0, theme::edge()), egui::StrokeKind::Inside);
        painter.galley(cap.center() - galley.size() / 2.0, galley, theme::ink_muted());
        right = cap.left() - theme::space::MD;
    }
    let label = theme::fitted(ui, &entry.label, (right - x).max(0.0), ink);
    let label_w = label.size().x;
    painter.galley(egui::pos2(x, rect.center().y - label.size().y / 2.0), label, ink);
    if !entry.detail.is_empty() {
        let at = x + label_w + theme::space::MD;
        if at < right {
            let mut job = egui::text::LayoutJob::simple_singleline(entry.detail.clone(), FontId::proportional(theme::text::LABEL), theme::ink_muted());
            job.wrap = egui::text::TextWrapping { max_width: right - at, max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
            let galley = painter.layout_job(job);
            painter.galley(egui::pos2(at, rect.center().y - galley.size().y / 2.0), galley, theme::ink_muted());
        }
    }
    match &entry.blocked {
        Some(why) => response.on_hover_text(why.as_str()),
        None => response,
    }
}

fn footer(ui: &mut Ui, filter: Option<Kind>) {
    egui::Frame::NONE.inner_margin(Margin::symmetric(16, 10)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            let hint = |text: &str| RichText::new(text).size(theme::text::LABEL).color(theme::ink_muted());
            ui.label(hint(t("Up and Down to move · Enter to run · Tab to filter by kind")));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let shown = filter.map_or(t("All kinds"), Kind::title);
                let colour = if filter.is_some() { theme::ink() } else { theme::ink_muted() };
                ui.label(RichText::new(shown).size(theme::text::LABEL).color(colour));
            });
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initials_find_their_command_first() {
        let mirror = fuzzy_score("mx", "Mirror X").expect("matches");
        let other = fuzzy_score("mx", "Select same type + colour mix").unwrap_or(i32::MIN);
        assert!(mirror > other, "{mirror} vs {other}");
    }

    #[test]
    fn letters_out_of_order_do_not_match() {
        assert!(fuzzy_score("xm", "Mirror X").is_none());
        assert_eq!(fuzzy_score("", "anything"), Some(0));
    }

    #[test]
    fn a_whole_word_beats_scattered_letters() {
        let whole = fuzzy_score("save", "Save pose").unwrap();
        let scattered = fuzzy_score("save", "Select same visible").unwrap_or(i32::MIN);
        assert!(whole > scattered);
    }

    #[test]
    fn tab_walks_the_kinds_and_comes_back_to_all() {
        let mut filter = None;
        let mut seen = Vec::new();
        for _ in 0..5 {
            filter = Kind::next(filter, false);
            seen.push(filter);
        }
        assert_eq!(seen, vec![Some(Kind::Action), Some(Kind::Model), Some(Kind::Part), Some(Kind::GoTo), None]);
        assert_eq!(Kind::next(None, true), Some(Kind::GoTo));
    }
}
