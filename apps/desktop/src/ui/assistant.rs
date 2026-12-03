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
use ultima_egui::icons as lucide;

use crate::i18n::{t, tf};
use crate::theme;
use crate::ui::dialogs::{self, Frame, Tint};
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

/// What the AI wrote about a proposal, or can be asked to. Never in place of
/// the card's own reason.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AiCard {
    /// "Explain with the AI…" is offered: Online AI is on and the Assistant
    /// allowed. Pressing it shows what would be sent; nothing is sent by it.
    pub can_ask: bool,
    /// Sent, waiting for the answer.
    pub waiting: bool,
    /// The AI's sentences, shown under a label that says whose they are.
    pub text: Option<String>,
    /// Why there is none, when it was asked for and did not come.
    pub failed: Option<String>,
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
    /// Its items start unticked: a change the builder has to ask for, like
    /// a colour that changes how the model looks.
    pub default_off: bool,
    /// A label in warning colour under the title, when the proposal changes
    /// something the builder would want to know first.
    pub tag: Option<String>,
    /// The AI's part, apart from the reason above, which is always the one
    /// found here.
    pub ai: AiCard,
}

/// What the cost search is doing, and what it asks.
#[derive(Debug, Clone, PartialEq)]
pub struct CostView {
    /// Also look at the same part in a commoner colour (changes the look).
    pub colours: bool,
    /// Nothing else is running and there is a model to look at.
    pub can: bool,
    /// Waiting for a go-ahead: how many prices it would ask BrickLink for,
    /// and why it cannot, if it cannot.
    pub consent: Option<Consent>,
    /// Prices coming in: done and total.
    pub fetching: Option<(usize, usize)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Consent {
    pub needed: usize,
    /// Proposals it already has, from prices it had.
    pub have: usize,
    pub blocked: Option<String>,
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
    pub cost: &'a mut CostView,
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
    /// Show what would be sent to the AI to explain this card, and wait for Send.
    Explain(usize),
    Dismiss,
    /// Look at the priced lines for parts that fit and cost less.
    FindCheaper,
    /// Ask BrickLink for the prices the comparison needs.
    GetCostPrices,
    /// Go on with the prices already there.
    SkipCostPrices,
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
    let View { input, looking_at, busy, result, ticks, focus, cost } = view;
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

    // Cheaper parts: from the prices the parts list has, never from a guess.
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(theme::space::SM, theme::space::SM);
        let find = ui.add_enabled(cost.can && busy.is_none() && cost.consent.is_none() && cost.fetching.is_none(), kit::Button::new(t("Find cheaper parts")));
        if find.clicked() {
            action = Some(Action::FindCheaper);
        }
        find.tip(t("Looks at the most expensive lines of the parts list for parts that fit and cost less. It uses prices the parts list already has. Nothing changes until you approve it."));
        kit::checkbox(ui, &mut cost.colours, t("Also cheaper colours"))
            .tip(t("The same part in a commoner colour. The model would look different, so these start unticked."));
    });
    if let Some(consent) = &cost.consent {
        theme::bare_frame(theme::raised())
            .stroke(egui::Stroke::new(1.0, theme::hairline_colour()))
            .corner_radius(theme::radius::CARD)
            .inner_margin(theme::space::MD)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.add(egui::Label::new(strong(&crate::i18n::plural(consent.needed, "{n} more price is needed to compare", "{n} more prices are needed to compare"))).wrap());
                ui.add(
                    egui::Label::new(muted(&t(
                        "Each is one request to BrickLink, for a part number and a colour number and nothing else. The answers are kept for a week, so they are asked once.",
                    )))
                    .wrap(),
                );
                if consent.have > 0 {
                    ui.add(egui::Label::new(muted(&crate::i18n::plural(consent.have, "{n} suggestion is ready from prices already here.", "{n} suggestions are ready from prices already here."))).wrap());
                }
                if let Some(why) = &consent.blocked {
                    ui.add(egui::Label::new(RichText::new(why).size(theme::text::LABEL).color(theme::warn())).wrap());
                }
                ui.horizontal(|ui| {
                    let get = ui.add_enabled(consent.blocked.is_none(), kit::Button::new(tf("Get {n} prices", &[("n", &consent.needed)])).primary());
                    if get.clicked() {
                        action = Some(Action::GetCostPrices);
                    }
                    if kit::button(ui, t("Use what is here")).tip(t("Only suggest from prices already known")).clicked() {
                        action = Some(Action::SkipCostPrices);
                    }
                    if kit::button(ui, t("Cancel")).clicked() {
                        action = Some(Action::Cancel);
                    }
                });
            });
    }
    if let Some((done, total)) = cost.fetching {
        ui.horizontal(|ui| {
            ui.add(ultima_egui::Spinner::new());
            ui.label(muted(&tf("Getting prices {done} of {total}", &[("done", &done), ("total", &total)])));
            if kit::button(ui, t("Cancel")).tip(t("Stop asking BrickLink; nothing has changed")).clicked() {
                action = Some(Action::Cancel);
            }
        });
    }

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
        *ticks = card.items.iter().map(|i| i.applicable && !card.applied && !card.default_off).collect();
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
            if let Some(tag) = &card.tag {
                ui.add(egui::Label::new(RichText::new(tag).size(theme::text::LABEL).color(theme::warn())).wrap());
            }
            if let Some(origin) = &card.origin {
                ui.label(muted(origin));
            }
            ui.add(egui::Label::new(body(&card.reason)).wrap());
            if let Some(text) = &card.ai.text {
                // Beside the reason, never in its place, and said to be the AI's.
                ui.label(muted(&t("Written by the AI (Google Gemini), not checked here:")));
                ui.add(egui::Label::new(body(text)).wrap());
            }
            if let Some(why) = &card.ai.failed {
                ui.add(egui::Label::new(RichText::new(why).size(theme::text::LABEL).color(theme::warn())).wrap());
            }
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
                if card.ai.can_ask
                    && kit::button(ui, t("Explain with the AI…"))
                        .tip(t("Shows exactly what would be sent first. Nothing is sent until you press Send."))
                        .clicked()
                {
                    action = Some(Action::Explain(n));
                }
                if card.ai.waiting {
                    ui.add(ultima_egui::Spinner::new());
                    ui.label(muted(&t("Waiting for Google Gemini")));
                }
                if card.applied {
                    ui.label(muted(&t("Applied")));
                }
            });
        });
    action
}

// ---------------------------------------------------------------------------
// what is about to be sent
// ---------------------------------------------------------------------------

/// What the preview shows.
pub struct SendView<'a> {
    pub title: &'a str,
    pub under: &'a str,
    /// What it is for and what it holds, in a sentence.
    pub why: &'a str,
    /// Exactly the text that will be sent.
    pub payload: &'a str,
    /// Requests left today and the cap, when a send could go.
    pub left: Option<(u32, u32)>,
    /// Why it cannot go, in words, when it cannot.
    pub blocked: Option<&'a str>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendAction {
    Send,
    Cancel,
}

/// The preview before anything is sent: the exact text, to whom, what it is
/// for, how many requests are left, and Send. Send is the only way out
/// that sends; Escape and Cancel do not.
pub fn send_preview(ctx: &egui::Context, view: SendView<'_>) -> Option<SendAction> {
    let SendView { title, under, why, payload, left, blocked } = view;
    let mut action = None;
    let counts = left.map(|(left, cap)| tf("{left} of {cap} AI requests left today", &[("left", &left), ("cap", &cap)]));
    let lines: Vec<&str> = payload.lines().collect();
    let shown = dialogs::modal(
        ctx,
        Frame {
            id: "litor.assistant.send",
            width: 520.0,
            icon: Some((lucide::SPARKLES, Tint::Plain)),
            title,
            under: Some(under),
            note: counts.as_deref(),
            close: true,
        },
        |ui| {
            dialogs::section(ui, true, Some(theme::slot()), |ui| {
                ui.add(egui::Label::new(body(t("To: Google Gemini"))).wrap());
                ui.add(egui::Label::new(muted(why)).wrap());
                ui.add(egui::Label::new(muted(t("See Google's terms for how Google handles what it receives."))).wrap());
            });
            dialogs::section(ui, true, None, |ui| {
                let row = theme::text::LABEL + 3.0;
                egui::ScrollArea::vertical().id_salt("litor.assistant.payload").max_height(240.0).auto_shrink([false, true]).show_rows(
                    ui,
                    row,
                    lines.len(),
                    |ui, range| {
                        for line in &lines[range] {
                            ui.add(egui::Label::new(RichText::new(*line).monospace().size(theme::text::LABEL).color(theme::ink())).extend());
                        }
                    },
                );
                if let Some(why_not) = blocked {
                    ui.add(egui::Label::new(RichText::new(why_not).size(theme::text::LABEL).color(theme::warn())).wrap());
                }
            });
        },
        |ui| {
            if blocked.is_none() && ui.add(ultima_egui::Button::new(t("Send")).primary().size(ultima_egui::Size::Sm)).clicked() {
                action = Some(SendAction::Send);
            }
            if ui.add(ultima_egui::Button::new(t("Cancel")).secondary().size(ultima_egui::Size::Sm)).clicked() {
                action = Some(SendAction::Cancel);
            }
        },
    );
    if shown.dismissed && action.is_none() {
        action = Some(SendAction::Cancel);
    }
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
            default_off: false,
            tag: None,
            ai: AiCard::default(),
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
