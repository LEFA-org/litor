//! Generate steps: what the window shows, over plain data.
//!
//! Which parts, in what order, how many a step, and — when the build has
//! steps of its own — whether to replace them or keep them; then what that
//! comes to, a step at a time in the viewport, before Apply makes it so.
//! `app/generate_steps.rs` works the plan out and draws the preview; this
//! draws the choices and says what came back, so `tests/generate_steps_ui.rs`
//! can drive it without a model.

use egui::{RichText, Ui};
use litor_build::autostep::{Keep, MAX_PARTS, Order};
use ultima_egui::icons as lucide;

use crate::i18n::{plural, t, tf};
use crate::theme;
use crate::ui::kit::{self, Tip};

/// Which parts get new steps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Reach {
    #[default]
    Model,
    /// The submodel being built into.
    Submodel,
    Selection,
}

/// What the builder chose. The app keeps it between openings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Choices {
    pub reach: Reach,
    pub order: Order,
    pub max_parts: usize,
    pub keep: Keep,
}

impl Default for Choices {
    fn default() -> Self {
        Self {
            reach: Reach::Model,
            order: Order::BottomUp,
            max_parts: litor_build::autostep::DEFAULT_MAX_PARTS,
            keep: Keep::Replace,
        }
    }
}

/// What the plan came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Outcome {
    /// New steps.
    pub steps: usize,
    /// Parts they hold.
    pub parts: usize,
    /// Sub-assemblies built in hand.
    pub assemblies: usize,
    /// Parts nothing before them holds.
    pub loose: usize,
    /// Steps of the build's own that go.
    pub removed: usize,
    pub millis: u64,
}

/// The step the viewport is showing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Preview {
    /// From 1.
    pub number: usize,
    pub total: usize,
    pub adds: usize,
    /// One of the new steps, not one kept.
    pub new: bool,
}

pub struct View<'a> {
    pub choices: &'a mut Choices,
    /// The submodel being built into, by name.
    pub submodel: Option<&'a str>,
    /// Parts selected.
    pub selected: usize,
    /// Steps the build has, when it has more than one: someone made them.
    pub own_steps: usize,
    /// Parts in the last of them.
    pub in_last_step: usize,
    /// `None` while it is being worked out.
    pub outcome: Option<Outcome>,
    pub preview: Option<Preview>,
    /// Instruction documents made from the steps.
    pub documents: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Previous,
    Next,
    Apply,
    Cancel,
}

fn heading(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).size(theme::text::LABEL).color(theme::ink_muted()));
}

fn line(ui: &mut Ui, text: &str, colour: egui::Color32) {
    ui.add(egui::Label::new(RichText::new(text).size(theme::text::BODY).color(colour)).wrap());
}

/// The window's insides. Returns what was pressed; a change of choice is
/// read off `choices`.
pub fn panel(ui: &mut Ui, view: View<'_>) -> Option<Action> {
    let mut action = None;
    let View { choices, submodel, selected, own_steps, in_last_step, outcome, preview, documents } = view;
    ui.spacing_mut().item_spacing.y = theme::space::SM;

    heading(ui, t("Parts"));
    ui.horizontal_wrapped(|ui| {
        kit::selectable_value(ui, &mut choices.reach, Reach::Model, t("Whole model"));
        let sub = match submodel {
            Some(name) => tf("Submodel {name}", &[("name", &name)]),
            None => t("Current submodel").to_owned(),
        };
        ui.add_enabled_ui(submodel.is_some(), |ui| {
            kit::selectable_value(ui, &mut choices.reach, Reach::Submodel, sub)
                .tip(t("Built in hand, from its own lowest layer"))
                .disabled_tip(t("Build into a submodel first"));
        });
        ui.add_enabled_ui(selected > 0, |ui| {
            kit::selectable_value(ui, &mut choices.reach, Reach::Selection, tf("Selected ({n})", &[("n", &selected)]))
                .disabled_tip(t("Select parts in the viewport first"));
        });
    });

    heading(ui, t("Order"));
    ui.horizontal_wrapped(|ui| {
        kit::selectable_value(ui, &mut choices.order, Order::BottomUp, t("Bottom up"))
            .tip(t("The lowest layer first, less than a brick's height a step"));
        kit::selectable_value(ui, &mut choices.order, Order::Connections, t("Along connections"))
            .tip(t("From where the model stands, finishing one piece before the next"));
    });

    ui.add(
        kit::Slider::new(&mut choices.max_parts, *MAX_PARTS.start()..=*MAX_PARTS.end())
            .text(t("Parts per step, at most")),
    )
    .tip(t("A finished sub-assembly counts as one"));

    if own_steps > 1 {
        ui.add_space(theme::space::XS);
        line(ui, &tf("This build has {n} steps of its own.", &[("n", &own_steps)]), theme::warn());
        kit::radio_value(ui, &mut choices.keep, Keep::LastStep, tf("Keep them · step only the {parts} in the last step", &[("parts", &crate::ui::steps::parts(in_last_step))]));
        kit::radio_value(ui, &mut choices.keep, Keep::Replace, t("Replace them"));
    }

    ui.add_space(theme::space::XS);
    match outcome {
        None => line(ui, t("Working out the steps…"), theme::ink_muted()),
        Some(o) if o.parts == 0 => line(ui, t("Nothing to step: no parts in scope."), theme::ink_muted()),
        Some(o) => {
            line(
                ui,
                &tf("{steps} for {parts}", &[("steps", &plural(o.steps, "{n} new step", "{n} new steps")), ("parts", &crate::ui::steps::parts(o.parts))]),
                theme::ink(),
            );
            if o.assemblies > 0 {
                line(ui, &plural(o.assemblies, "{n} submodel built in hand, in steps of its own", "{n} submodels built in hand, in steps of their own"), theme::ink_muted());
            }
            if o.removed > 0 {
                line(ui, &plural(o.removed, "{n} step of the build's own goes", "{n} steps of the build's own go"), theme::ink_muted());
            }
            if o.loose > 0 {
                line(
                    ui,
                    &plural(o.loose, "{n} part is held by nothing built before it and starts a piece of its own", "{n} parts are held by nothing built before them and each starts a piece of its own"),
                    theme::warn(),
                );
            }
            line(ui, &tf("Worked out in {ms} ms", &[("ms", &o.millis)]), theme::ink_muted());
        }
    }

    if let Some(p) = preview {
        ui.add_space(theme::space::XS);
        heading(ui, t("Preview"));
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = theme::space::XS;
            let sm = ultima_egui::Size::Sm;
            if ui
                .add_enabled(p.number > 1, ultima_egui::Button::new(t("Previous")).ghost().leading_icon(lucide::CHEVRON_LEFT).size(sm))
                .disabled_tip(t("Already the first step"))
                .clicked()
            {
                action = Some(Action::Previous);
            }
            let kept = if p.new { "" } else { t(" · kept") };
            ui.label(
                RichText::new(tf(
                    "Step {n} of {total} · +{parts}{kept}",
                    &[("n", &p.number), ("total", &p.total), ("parts", &crate::ui::steps::parts(p.adds)), ("kept", &kept)],
                ))
                .size(theme::text::BODY)
                .color(theme::ink()),
            );
            if ui
                .add_enabled(p.number < p.total, ultima_egui::Button::new(t("Next")).ghost().leading_icon(lucide::CHEVRON_RIGHT).size(sm))
                .disabled_tip(t("Already the last step"))
                .clicked()
            {
                action = Some(Action::Next);
            }
        });
    }

    if documents > 0 {
        line(
            ui,
            &plural(documents, "The instruction document keeps its pages until you review the change in Instructions.", "The {n} instruction documents keep their pages until you review the change in Instructions."),
            theme::ink_muted(),
        );
    }

    ui.add_space(theme::space::SM);
    let can_apply = outcome.is_some_and(|o| o.parts > 0);
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        if ui
            .add_enabled(can_apply, kit::Button::new(t("Apply")).primary())
            .tip(t("Make these the build's steps. One undo puts the old ones back."))
            .disabled_tip(t("Nothing to step"))
            .clicked()
        {
            action = Some(Action::Apply);
        }
        if kit::button(ui, t("Cancel")).clicked() {
            action = Some(Action::Cancel);
        }
    });
    action
}
