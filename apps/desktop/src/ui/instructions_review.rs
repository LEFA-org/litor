//! INSTRUCTIONS' Review: what could be better about the steps and the pages,
//! one card a suggestion, each with the reason and its numbers, what it
//! would change, and Apply or Ignore.
//!
//! Nothing here applies anything. `app/instructions_review.rs` runs the
//! review, turns each suggestion into a [`Card`] with [`words`], and acts on
//! the [`Action`] that comes back; this file draws plain data, so
//! `tests/instructions_review_ui.rs` can drive it without a model.

use egui::{RichText, Sense, Stroke, Ui, vec2};
use litor_build::instructions::review::{Kind, Reason};
use ultima_egui::icons as lucide;

use crate::i18n::{plural, t, tf};
use crate::theme;
use crate::ui::kit::Tip;

// ---------------------------------------------------------------------------
// words
// ---------------------------------------------------------------------------

/// A kind's name, for the tag on its card.
pub fn kind_label(kind: Kind) -> &'static str {
    match kind {
        Kind::Order => t("Order"),
        Kind::Blocked => t("Way on"),
        Kind::Base => t("Base first"),
        Kind::Big => t("Step size"),
        Kind::Merge => t("Small steps"),
        Kind::Group => t("Sub-assembly"),
        Kind::Layout => t("Layout"),
    }
}

fn parts_phrase(n: usize) -> String {
    plural(n, "{n} part", "{n} parts")
}

/// A suggestion's title and the reason under it, with the numbers it was
/// found from. `example` is a part number the reason names.
pub fn words(reason: &Reason, example: &str) -> (String, String) {
    match reason {
        Reason::BeforeSupport { step, parts, holder_step, holders, .. } => (
            tf("Step {step} builds parts before what holds them", &[("step", step)]),
            tf(
                "{parts} here, {example} among them, rest on {holders} that only go on in step {holder_step}. Judged from the connections Litor found.",
                &[("parts", &parts_phrase(*parts)), ("example", &example), ("holders", &parts_phrase(*holders)), ("holder_step", holder_step)],
            ),
        ),
        Reason::Blocked { step, parts, blocker_step, blockers, .. } => (
            tf("Step {step}: the way on may be blocked", &[("step", step)]),
            tf(
                "{parts}, {example} among them, go on along a line that {blockers} from step {blocker_step} already stand in. Estimated from boxes, not shapes.",
                &[("parts", &parts_phrase(*parts)), ("example", &example), ("blockers", &parts_phrase(*blockers)), ("blocker_step", blocker_step)],
            ),
        ),
        Reason::BaseLate { step, over_step, over, percent, .. } => (
            t("Build the base first").to_owned(),
            tf(
                "{example} is flat and covers {percent}% of the model's footprint, but goes on in step {step}, after {over} that stand on it from step {over_step}.",
                &[("example", &example), ("percent", percent), ("step", step), ("over", &parts_phrase(*over)), ("over_step", over_step)],
            ),
        ),
        Reason::BigStep { step, parts, limit, pieces } => (
            tf("Step {step} adds {parts}", &[("step", step), ("parts", &parts_phrase(*parts))]),
            tf(
                "That is more than the {limit} that are easy to follow. In {pieces} steps of about {each} each, every part is still held by what was built before it.",
                &[("limit", limit), ("pieces", pieces), ("each", &parts_phrase(parts.div_ceil(*pieces)))],
            ),
        ),
        Reason::TinyRun { first, steps, into } => (
            tf("Steps {first} to {last} add one part each", &[("first", first), ("last", &(first + steps - 1))]),
            tf(
                "They sit together on the model, so {into} would read better than {steps} pictures of one part.",
                &[("into", &plural(*into, "{n} step", "{n} steps")), ("steps", steps)],
            ),
        ),
        Reason::Scattered { parts, steps, span, foreign, into, name } => (
            tf("{name} is built in pieces across {steps} steps", &[("name", name), ("steps", steps)]),
            tf(
                "{parts} that hold together are built over a span of {span} steps, among {foreign} that are not part of it. In {into} in a row it reads as one sub-assembly.",
                &[("parts", &parts_phrase(*parts)), ("span", span), ("foreign", &parts_phrase(*foreign)), ("into", &plural(*into, "{n} step", "{n} steps"))],
            ),
        ),
        Reason::PartsBoxCut { step, page, shown, of } => (
            tf("Step {step}'s parts box is cut short on page {page}", &[("step", step), ("page", page)]),
            tf(
                "It shows {shown} of its {of} parts. A page to itself gives it room.",
                &[("shown", shown), ("of", of)],
            ),
        ),
        Reason::PictureSmall { step, page, mm, need } => (
            tf("Step {step}'s picture is small on page {page}", &[("step", step), ("page", page)]),
            tf(
                "It is {mm} mm across at its narrowest and the step needs {need} mm to be made out. A page to itself gives it room.",
                &[("mm", mm), ("need", need)],
            ),
        ),
        Reason::TextOverflow { page, pt, fit } => (
            tf("Text runs out of its box on page {page}", &[("page", page)]),
            tf("At {pt} pt it does not fit; at {fit} pt it does.", &[("pt", pt), ("fit", fit)]),
        ),
    }
}

// ---------------------------------------------------------------------------
// what is drawn
// ---------------------------------------------------------------------------

/// One suggestion, as a card shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct Card {
    pub kind: Kind,
    pub title: String,
    pub why: String,
    /// What it would change, a line each: "3 parts: step 12 to step 40".
    pub changes: Vec<String>,
    /// A guess from boxes: not applied with the safe ones.
    pub estimated: bool,
    /// Has parts to show in the viewport.
    pub shows: bool,
    /// The card the viewport is showing.
    pub selected: bool,
}

/// What the last review looked at.
#[derive(Debug, Clone, PartialEq)]
pub struct Summary {
    pub steps: usize,
    pub parts: usize,
    pub millis: u64,
    /// Parts put on before anything built holds them, whether or not they
    /// are called out: some are pieces built in hand.
    pub unheld: usize,
    /// Found, but not among the cards: past the most shown.
    pub more: usize,
    /// Set aside with Ignore.
    pub ignored: usize,
    /// The model changed since: ask again.
    pub stale: bool,
}

/// What the dock shows.
pub struct View<'a> {
    /// `None` before the first review.
    pub summary: Option<&'a Summary>,
    pub cards: &'a [Card],
    /// How many of them "Apply all safe ones" would apply.
    pub safe: usize,
    /// The document's pages follow the steps when one is applied.
    pub document_current: bool,
}

/// What the dock asked for. Indices are into [`View::cards`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Run,
    Apply(usize),
    Ignore(usize),
    /// Show its parts in the viewport.
    Show(usize),
    ApplyAllSafe,
    /// Bring the ignored back.
    ShowIgnored,
}

fn muted(text: impl Into<String>) -> RichText {
    RichText::new(text.into()).size(theme::text::LABEL).color(theme::ink_muted())
}

fn body(text: impl Into<String>) -> RichText {
    RichText::new(text.into()).size(theme::text::BODY).color(theme::ink())
}

fn sm() -> ultima_egui::Size {
    ultima_egui::Size::Sm
}

/// The dock: Review steps, then a card a suggestion, or the honest
/// answer that nothing was found.
pub fn dock(ui: &mut Ui, view: &View<'_>) -> Option<Action> {
    let mut action = None;
    ui.add_space(theme::space::XL);
    crate::ui::parts::padded(ui, |ui| {
        ui.spacing_mut().item_spacing.y = theme::space::SM;
        egui::Sides::new().shrink_left().show(
            ui,
            |ui| {
                ui.add(egui::Label::new(RichText::new(t("Review the steps")).size(theme::text::TITLE).color(theme::ink())).truncate());
            },
            |ui| {
                let label = if view.summary.is_some() { t("Review again") } else { t("Review") };
                if ui
                    .add(ultima_egui::Button::new(label).secondary().size(sm()))
                    .tip(t("Look at the order and size of the steps and at the pages. Nothing changes until you apply a suggestion."))
                    .clicked()
                {
                    action = Some(Action::Run);
                }
            },
        );
        let Some(summary) = view.summary else {
            ui.add(
                egui::Label::new(muted(t(
                    "Looks for parts built before what they rest on, steps too big to follow or too small to matter, sub-assemblies built in scattered steps, and pages that cut a step short. You approve every change, and one undo takes it back.",
                )))
                .wrap(),
            );
            return;
        };
        let looked = tf(
            "{steps} and {parts} looked at in {ms} ms",
            &[("steps", &plural(summary.steps, "{n} step", "{n} steps")), ("parts", &parts_phrase(summary.parts)), ("ms", &summary.millis)],
        );
        ui.add(egui::Label::new(muted(looked)).wrap());
        if summary.stale {
            ui.add(egui::Label::new(RichText::new(t("The model has changed since · review again.")).size(theme::text::LABEL).color(theme::warn())).wrap());
        }
        if summary.unheld > 0 {
            ui.add(
                egui::Label::new(muted(plural(
                    summary.unheld,
                    "{n} part goes on before anything holds it; it may be a piece built in hand.",
                    "{n} parts go on before anything holds them; some may be pieces built in hand.",
                )))
                .wrap(),
            );
        }
        if view.cards.is_empty() {
            ui.add_space(theme::space::SM);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = theme::space::MD;
                let (rect, _) = ui.allocate_exact_size(vec2(theme::metric::ICON_SM, theme::metric::ICON_SM), Sense::hover());
                ui.painter().text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    lucide::CIRCLE_CHECK,
                    ultima_egui::icon_font(rect.height()),
                    theme::good(),
                );
                ui.add(egui::Label::new(body(t("No problems found with these checks."))).wrap());
            });
            if summary.ignored > 0 && ui.add(ultima_egui::Button::new(tf("Show {n} ignored", &[("n", &summary.ignored)])).ghost().size(sm())).clicked() {
                action = Some(Action::ShowIgnored);
            }
            return;
        }

        ui.add_space(theme::space::XS);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = theme::space::MD;
            if ui
                .add_enabled(view.safe > 0, ultima_egui::Button::new(tf("Apply all safe ones · {n}", &[("n", &view.safe)])).primary().size(sm()))
                .tip(t("Applies each suggestion that is not a guess, one after another. One undo takes them all back."))
                .disabled_tip(t("None of these is safe to apply without a look"))
                .clicked()
            {
                action = Some(Action::ApplyAllSafe);
            }
        });

        egui::ScrollArea::vertical().id_salt("litor.review.cards").auto_shrink([false, true]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = theme::space::MD;
            for (i, card) in view.cards.iter().enumerate() {
                if let Some(a) = card_ui(ui, i, card, view.document_current) {
                    action = Some(a);
                }
            }
            if summary.more > 0 {
                ui.add(egui::Label::new(muted(tf("and {n} more of these kinds, after these", &[("n", &summary.more)]))).wrap());
            }
            if summary.ignored > 0 && ui.add(ultima_egui::Button::new(tf("Show {n} ignored", &[("n", &summary.ignored)])).ghost().size(sm())).clicked() {
                action = Some(Action::ShowIgnored);
            }
        });
    });
    action
}

fn card_ui(ui: &mut Ui, i: usize, card: &Card, document_current: bool) -> Option<Action> {
    let mut action = None;
    let stroke = if card.selected { Stroke::new(1.0, theme::accent()) } else { Stroke::new(1.0, theme::hairline_colour()) };
    egui::Frame::NONE
        .fill(theme::raised())
        .stroke(stroke)
        .corner_radius(theme::radius::CARD)
        .inner_margin(egui::Margin::same(theme::space::LG as i8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = theme::space::SM;
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = theme::space::SM;
                crate::ui::analyze::tag(ui, kind_label(card.kind), crate::ui::analyze::Tone::Neutral, false);
                if card.estimated {
                    crate::ui::analyze::tag(ui, t("Estimated"), crate::ui::analyze::Tone::Warn, true);
                }
            });
            ui.add(egui::Label::new(body(card.title.clone()).strong()).wrap());
            ui.add(egui::Label::new(muted(card.why.clone())).wrap());
            if !card.changes.is_empty() {
                ui.label(muted(t("What changes")));
                for line in &card.changes {
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = theme::space::MD;
                        let (rect, _) = ui.allocate_exact_size(vec2(theme::metric::ICON_SM, 16.0), Sense::hover());
                        ui.painter().text(
                            rect.center(),
                            egui::Align2::CENTER_CENTER,
                            lucide::ARROW_RIGHT,
                            ultima_egui::icon_font(12.0),
                            theme::ink_muted(),
                        );
                        ui.add(egui::Label::new(body(line.clone())).wrap());
                    });
                }
            }
            if !document_current && !card.changes.is_empty() {
                ui.add(egui::Label::new(muted(t("The document keeps its pages; update it in Review changes."))).wrap());
            }
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = theme::space::SM;
                if ui
                    .add(ultima_egui::Button::new(t("Apply")).primary().size(sm()))
                    .tip(t("Make this change. One undo takes it back."))
                    .clicked()
                {
                    action = Some(Action::Apply(i));
                }
                if ui
                    .add(ultima_egui::Button::new(t("Ignore")).ghost().size(sm()))
                    .tip(t("Set this aside. It stays out of the list until you show the ignored ones."))
                    .clicked()
                {
                    action = Some(Action::Ignore(i));
                }
                if card.shows
                    && ui
                        .add(ultima_egui::Button::new(t("Show parts")).ghost().size(sm()))
                        .tip(t("Select the parts this would move, in the viewport"))
                        .clicked()
                {
                    action = Some(Action::Show(i));
                }
            });
        });
    action
}

// ---------------------------------------------------------------------------
// the toast
// ---------------------------------------------------------------------------

/// What the toast asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastAction {
    Undo,
    Dismiss,
}

/// "3 steps made · Undo", at the bottom right of the window, until it is
/// dismissed or the builder does something else.
pub fn toast(ctx: &egui::Context, text: &str) -> Option<ToastAction> {
    let mut action = None;
    egui::Area::new(egui::Id::unique("litor.review.toast"))
        .order(egui::Order::Foreground)
        .pivot(egui::Align2::RIGHT_BOTTOM)
        .fixed_pos(ctx.content_rect().right_bottom() - vec2(16.0, 16.0))
        .show(ctx, |ui| {
            egui::Frame::NONE
                .fill(theme::raised())
                .stroke(Stroke::new(1.0, theme::hairline_colour()))
                .corner_radius(theme::radius::BAR)
                .shadow(ultima_egui::shadow(ultima_egui::tokens::shadow::S700))
                .inner_margin(egui::Margin { left: 14, right: 8, top: 8, bottom: 8 })
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = theme::space::LG;
                        let (rect, _) = ui.allocate_exact_size(vec2(theme::metric::ICON_SM, theme::metric::ICON_SM), Sense::hover());
                        ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, lucide::CIRCLE_CHECK, ultima_egui::icon_font(rect.height()), theme::good());
                        ui.label(body(text));
                        ui.add_space(theme::space::MD);
                        if ui.add(ultima_egui::Button::new(t("Undo")).secondary().size(sm())).clicked() {
                            action = Some(ToastAction::Undo);
                        }
                        if ui.add(ultima_egui::IconButton::new(lucide::X, t("Dismiss")).size(sm())).clicked() {
                            action = Some(ToastAction::Dismiss);
                        }
                    });
                });
        });
    action
}
