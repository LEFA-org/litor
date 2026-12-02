//! The Assistant, drawn: a line to say what should be better, a few
//! examples, and what came back — proposals with their reasons and numbers,
//! each change with its own tick and what the checks said, and the buttons
//! that apply what is ticked.
//!
//! Plain data in, what was pressed out. `app/assistant.rs` runs the search
//! and turns what it found into these views, in the interface's language;
//! this draws them, so `tests/assistant_ui.rs` can drive the panel without
//! a model.
//!
//! **Nothing here changes a model.** The panel says so, and so does its
//! footer: what comes back are suggestions, the numbers are estimates, and
//! only Apply selected changes anything.

use egui::{RichText, Ui};

use crate::i18n::{t, tf};
use crate::theme;
use crate::ui::kit::{self, Tip};

/// Requests to try, as chips. English here; each is translated where drawn,
/// and the translation reads as the same request.
pub const EXAMPLES: [&str; 6] = [
    "Make this sturdier",
    "Find the weak spots",
    "Use fewer part types",
    "Use more common parts",
    "Fix problems",
    "Explain this",
];

/// What the field hints.
pub const FIELD_HINT: &str = "What should be better? e.g. \"make this sturdier\"";

/// One change of a proposal, as the panel shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct ItemView {
    /// "Add 3020 Plate 2 x 4 across the join".
    pub text: String,
    /// Every check passed (a warning does not stop it).
    pub applicable: bool,
    /// Why it cannot be applied: the first thing that failed.
    pub why_not: Option<String>,
    /// What is worth knowing, though it can still be applied.
    pub warnings: Vec<String>,
    /// What the checks found, one line each, for the hover.
    pub checks: Vec<String>,
}

/// One proposal.
#[derive(Debug, Clone, PartialEq)]
pub struct CardView {
    pub key: String,
    pub title: String,
    pub reason: String,
    /// The numbers it was ranked by, as short lines.
    pub figures: Vec<String>,
    pub items: Vec<ItemView>,
    /// What the ticked items would do: parts added, removed, steps touched.
    pub risk: String,
    /// A line on where it came from, when not from the rules here.
    pub origin: Option<String>,
    /// The viewport is showing it.
    pub previewed: bool,
    /// Already applied: kept in the list, greyed, so the list does not jump.
    pub applied: bool,
}

/// One weak spot found, as a line.
#[derive(Debug, Clone, PartialEq)]
pub struct SpotView {
    pub text: String,
}

/// How a part is joined, for Explain.
#[derive(Debug, Clone, PartialEq)]
pub struct ExplainView {
    pub title: String,
    pub lines: Vec<String>,
}

/// Everything that came back.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ResultView {
    /// "Making the selection sturdier": what the request was read as.
    pub heard: String,
    pub cards: Vec<CardView>,
    pub explanations: Vec<ExplainView>,
    pub spots: Vec<SpotView>,
    /// Lines that are not proposals, and whether each is a warning.
    pub remarks: Vec<(String, bool)>,
    /// What is said when there is nothing to propose.
    pub empty: Option<String>,
    /// How much was looked at, and how long it took.
    pub looked: String,
}

/// A search under way.
#[derive(Debug, Clone, PartialEq)]
pub struct Busy {
    pub stage: &'static str,
    pub seconds: f32,
}

pub struct View<'a> {
    pub input: &'a mut String,
    /// "3 selected parts" or "The whole model".
    pub looking_at: String,
    pub busy: Option<Busy>,
    pub result: Option<&'a ResultView>,
    /// One list of ticks per card, in the order of the items.
    pub ticks: &'a mut Vec<Vec<bool>>,
    /// Give the field the keyboard this frame.
    pub focus: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Read what was typed and look.
    Ask,
    /// An example chip, by place in [`EXAMPLES`].
    Example(usize),
    Cancel,
    /// Show this card's changes in the viewport.
    Preview(usize),
    /// Select the parts it is about and look at them.
    Show(usize),
    /// Apply the ticked items of this card.
    Apply(usize),
    Dismiss,
}

/// The id of the text field, so it can be given the keyboard from outside.
pub fn field_id() -> egui::Id {
    egui::Id::unique("litor.assistant.field")
}

fn muted(text: &str) -> RichText {
    RichText::new(text).size(theme::text::LABEL).color(theme::ink_muted())
}

fn body(text: &str) -> RichText {
    RichText::new(text).size(theme::text::BODY).color(theme::ink())
}

fn strong(text: &str) -> RichText {
    RichText::new(text).font(egui::FontId::new(theme::text::BODY, ultima_egui::family(600))).color(theme::ink())
}

/// How many items of a card are ticked and can be applied.
pub fn ticked_and_applicable(card: &CardView, ticks: &[bool]) -> usize {
    card.items.iter().zip(ticks).filter(|(i, on)| i.applicable && **on).count()
}

/// The panel's insides. Returns what was pressed.
pub fn panel(ui: &mut Ui, view: View<'_>) -> Option<Action> {
    let View { input, looking_at, busy, result, ticks, focus } = view;
    let mut action = None;
    ui.spacing_mut().item_spacing.y = theme::space::SM;

    ui.horizontal(|ui| {
        let width = (ui.available_width() - 64.0).max(120.0);
        let response = ui.add(kit::TextEdit::singleline(input).id(field_id()).hint_text(t(FIELD_HINT)).desired_width(width));
        if focus {
            response.request_focus();
        }
        let entered = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let can = !input.trim().is_empty() && busy.is_none();
        if (ui.add_enabled(can, kit::Button::new(t("Ask")).primary()).clicked() || entered) && can {
            action = Some(Action::Ask);
        }
    });
    ui.label(muted(&tf("Looking at: {what}", &[("what", &looking_at)])));
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(theme::space::SM, theme::space::SM);
        for (i, example) in EXAMPLES.iter().enumerate() {
            if ui.add_enabled(busy.is_none(), kit::Button::new(t(example))).clicked() {
                action = Some(Action::Example(i));
            }
        }
    });

    if let Some(busy) = &busy {
        ui.horizontal(|ui| {
            // A short search is not announced: a spinner that flashes for a
            // tenth of a second is noise.
            if busy.seconds > 0.15 {
                ui.add(ultima_egui::Spinner::new());
                ui.label(muted(t(busy.stage)));
            }
            if kit::button(ui, t("Cancel")).tip(t("Stop looking; nothing has changed")).clicked() {
                action = Some(Action::Cancel);
            }
        });
    }

    if let Some(result) = result {
        kit::separator(ui);
        if !result.heard.is_empty() {
            ui.label(muted(&result.heard));
        }
        for (text, warn) in &result.remarks {
            let colour = if *warn { theme::warn() } else { theme::ink_muted() };
            ui.add(egui::Label::new(RichText::new(text).size(theme::text::LABEL).color(colour)).wrap());
        }
        if let Some(empty) = &result.empty {
            ui.add(egui::Label::new(body(empty)).wrap());
        }
        for e in &result.explanations {
            ui.label(strong(&e.title));
            for line in &e.lines {
                ui.add(egui::Label::new(muted(line)).wrap());
            }
        }
        if !result.spots.is_empty() && result.cards.is_empty() {
            ui.label(muted(&t("Weak spots, weakest first")));
            for s in &result.spots {
                ui.add(egui::Label::new(body(&s.text)).wrap());
            }
        }
        ticks.resize(result.cards.len(), Vec::new());
        for (n, card) in result.cards.iter().enumerate() {
            if let Some(a) = card_ui(ui, n, card, &mut ticks[n]) {
                action = Some(a);
            }
        }
        if !result.cards.is_empty() || result.empty.is_some() || !result.explanations.is_empty() {
            ui.add(egui::Label::new(muted(&result.looked)).wrap());
            ui.add(
                egui::Label::new(muted(&t(
                    "Suggestions only: nothing changes until you press Apply selected, and Undo takes it back. Numbers are estimates from a rough table, not a test of a real build.",
                )))
                .wrap(),
            );
            if kit::button(ui, t("Dismiss")).tip(t("Clear these suggestions")).clicked() {
                action = Some(Action::Dismiss);
            }
        }
    }
    action
}

fn card_ui(ui: &mut Ui, n: usize, card: &CardView, ticks: &mut Vec<bool>) -> Option<Action> {
    let mut action = None;
    // Every applicable item starts ticked; the builder unticks what they
    // do not want.
    if ticks.len() != card.items.len() {
        *ticks = card.items.iter().map(|i| i.applicable && !card.applied).collect();
    }
    let fill = if card.previewed { theme::selected() } else { theme::raised() };
    theme::bare_frame(fill)
        .stroke(egui::Stroke::new(1.0, theme::hairline_colour()))
        .corner_radius(theme::radius::CARD)
        .inner_margin(theme::space::MD)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = theme::space::SM;
            ui.set_width(ui.available_width());
            let title = ui.add(egui::Label::new(strong(&card.title)).wrap().sense(egui::Sense::click()));
            if title.clicked() {
                action = Some(Action::Preview(n));
            }
            if let Some(origin) = &card.origin {
                ui.label(muted(origin));
            }
            ui.add(egui::Label::new(body(&card.reason)).wrap());
            for f in &card.figures {
                ui.add(egui::Label::new(muted(f)).wrap());
            }
            for (i, item) in card.items.iter().enumerate() {
                ui.horizontal_top(|ui| {
                    let mut on = ticks[i] && item.applicable;
                    let response = ui
                        .add_enabled_ui(item.applicable && !card.applied, |ui| kit::tick(ui, &mut on, &item.text))
                        .inner;
                    if response.changed() {
                        ticks[i] = on;
                        action = Some(Action::Preview(n));
                    }
                    ui.vertical(|ui| {
                        let colour = if item.applicable { theme::ink() } else { theme::ink_muted() };
                        let text = ui.add(egui::Label::new(RichText::new(&item.text).size(theme::text::BODY).color(colour)).wrap());
                        if !item.checks.is_empty() {
                            text.on_hover_text(item.checks.join("\n"));
                        }
                        if let Some(why) = &item.why_not {
                            ui.add(egui::Label::new(RichText::new(why).size(theme::text::LABEL).color(theme::bad())).wrap());
                        }
                        for w in &item.warnings {
                            ui.add(egui::Label::new(RichText::new(w).size(theme::text::LABEL).color(theme::warn())).wrap());
                        }
                    });
                });
            }
            ui.add(egui::Label::new(muted(&card.risk)).wrap());
            ui.horizontal(|ui| {
                let n_on = ticked_and_applicable(card, ticks);
                let label = tf("Apply selected ({n})", &[("n", &n_on)]);
                let apply = ui.add_enabled(n_on > 0 && !card.applied, kit::Button::new(label).primary());
                if apply.clicked() {
                    action = Some(Action::Apply(n));
                }
                if n_on == 0 && !card.applied {
                    apply.disabled_tip(t("Tick at least one change that can be applied"));
                }
                if kit::button(ui, t("Show where")).tip(t("Select the parts this is about and look at them")).clicked() {
                    action = Some(Action::Show(n));
                }
                if card.applied {
                    ui.label(muted(&t("Applied")));
                }
            });
        });
    action
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(applicable: &[bool]) -> CardView {
        CardView {
            key: "k".into(),
            title: "Add a plate".into(),
            reason: "r".into(),
            figures: vec![],
            items: applicable
                .iter()
                .map(|a| ItemView { text: "x".into(), applicable: *a, why_not: None, warnings: vec![], checks: vec![] })
                .collect(),
            risk: String::new(),
            origin: None,
            previewed: false,
            applied: false,
        }
    }

    #[test]
    fn only_ticked_items_that_can_be_applied_count() {
        let c = card(&[true, true, false]);
        assert_eq!(ticked_and_applicable(&c, &[true, true, true]), 2, "the third cannot be applied, ticked or not");
        assert_eq!(ticked_and_applicable(&c, &[true, false, false]), 1);
        assert_eq!(ticked_and_applicable(&c, &[false, false, false]), 0);
    }
}
