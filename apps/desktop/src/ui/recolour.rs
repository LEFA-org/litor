//! Replace colour: what the window shows, over plain data.
//!
//! One colour, every part of it in scope, made another — with how many that
//! is said before anything changes, and the parts never made in the new
//! colour named, as a warning and not a refusal. `app/recolour.rs` reads
//! the model and paints; this draws, so `tests/recolour_ui.rs` can drive it
//! without one.

use egui::{RichText, Ui};
use ultima_egui::icons as lucide;

use crate::i18n::{plural, t, tf};
use crate::theme;
use crate::ui::generate_steps::Reach;
use crate::ui::kit::{self, Tip};
use crate::ui::parts::{Swatch, swatch_row};

/// What replacing comes to, before it is done.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Outcome {
    /// Parts that change.
    pub parts: usize,
    /// Parts in the colour that are locked and stay.
    pub locked: usize,
    /// Of the parts that change, those never made in the new colour, by
    /// part number, at most a few.
    pub unmade: Vec<String>,
    /// How many of those there are in all.
    pub unmade_count: usize,
    /// Of the parts that change, how many there is no colour data for.
    pub unknown: usize,
    /// Whether there is colour data at all: without it nothing is said.
    pub has_data: bool,
}

pub struct View<'a> {
    pub reach: &'a mut Reach,
    /// The submodel being built into, by name.
    pub submodel: Option<&'a str>,
    pub selected: usize,
    pub from: Option<&'a Swatch>,
    pub to: Option<&'a Swatch>,
    /// The colours in scope, with how many parts each, most first.
    pub in_scope: &'a [(Swatch, usize)],
    /// Every colour there is.
    pub palette: &'a [Swatch],
    /// The eyedropper is out: the next click in the viewport picks.
    pub picking: bool,
    pub outcome: &'a Outcome,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    From(u16),
    To(u16),
    /// Take the eyedropper up, or put it down.
    Eyedropper,
    Apply,
    Cancel,
}

fn heading(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).size(theme::text::LABEL).color(theme::ink_muted()));
}

fn line(ui: &mut Ui, text: &str, colour: egui::Color32) {
    ui.add(egui::Label::new(RichText::new(text).size(theme::text::BODY).color(colour)).wrap());
}

pub fn panel(ui: &mut Ui, view: View<'_>) -> Option<Action> {
    let mut action = None;
    let View { reach, submodel, selected, from, to, in_scope, palette, picking, outcome } = view;
    ui.spacing_mut().item_spacing.y = theme::space::SM;

    heading(ui, t("Parts"));
    ui.horizontal_wrapped(|ui| {
        kit::selectable_value(ui, reach, Reach::Model, t("Whole model"));
        ui.add_enabled_ui(selected > 0, |ui| {
            kit::selectable_value(ui, reach, Reach::Selection, tf("Selected ({n})", &[("n", &selected)]))
                .disabled_tip(t("Select parts in the viewport first"));
        });
        let sub = match submodel {
            Some(name) => tf("Submodel {name}", &[("name", &name)]),
            None => t("Current submodel").to_owned(),
        };
        ui.add_enabled_ui(submodel.is_some(), |ui| {
            kit::selectable_value(ui, reach, Reach::Submodel, sub).disabled_tip(t("Build into a submodel first"));
        });
    });

    heading(ui, t("Colour to replace"));
    ui.horizontal(|ui| {
        let name = match from {
            Some(s) => {
                let n = in_scope.iter().find(|(c, _)| c.code == s.code).map_or(0, |(_, n)| *n);
                tf("{colour} · {parts}", &[("colour", &s.name), ("parts", &crate::ui::steps::parts(n))])
            }
            None => t("Pick a colour").to_owned(),
        };
        ui.label(RichText::new(name).size(theme::text::BODY).color(theme::ink()));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let words = if picking { t("Click a part…") } else { t("Pick from the model") };
            let mut button = ultima_egui::Button::new(words).leading_icon(lucide::PIPETTE).size(ultima_egui::Size::Sm);
            button = if picking { button.primary() } else { button.ghost() };
            if ui.add(button).tip(t("Then click a part in the viewport to take its colour")).clicked() {
                action = Some(Action::Eyedropper);
            }
        });
    });
    let shown: Vec<Swatch> = in_scope.iter().map(|(s, _)| s.clone()).collect();
    if let Some(code) = swatch_row(ui, &shown, from.map_or(u16::MAX, |s| s.code), |_, _| {}) {
        action = Some(Action::From(code));
    }

    heading(ui, t("Replace with"));
    line(ui, to.map_or(t("Pick a colour"), |s| s.name.as_str()), theme::ink());
    egui::ScrollArea::vertical().id_salt("litor.recolour.to").max_height(150.0).show(ui, |ui| {
        if let Some(code) = swatch_row(ui, palette, to.map_or(u16::MAX, |s| s.code), |_, _| {}) {
            action = Some(Action::To(code));
        }
    });

    ui.add_space(theme::space::XS);
    let blocked = match (from, to) {
        (None, _) => Some(t("Pick the colour to replace")),
        (_, None) => Some(t("Pick a colour to replace it with")),
        (Some(a), Some(b)) if a.code == b.code => Some(t("That is the same colour")),
        _ if outcome.parts == 0 && outcome.locked == 0 => Some(t("No part in scope is that colour")),
        _ if outcome.parts == 0 => Some(t("Every part of that colour is locked")),
        _ => None,
    };
    match (blocked, from, to) {
        (None, Some(a), Some(b)) => {
            line(
                ui,
                &tf("{parts} change from {from} to {to}", &[("parts", &crate::ui::steps::parts(outcome.parts)), ("from", &a.name), ("to", &b.name)]),
                theme::ink(),
            );
            if outcome.unmade_count > 0 {
                let mut names = outcome.unmade.join(", ");
                if outcome.unmade_count > outcome.unmade.len() {
                    names.push_str(", …");
                }
                line(
                    ui,
                    &tf(
                        "{n} of them were never made in {colour} — fine to build, not to buy: {parts}",
                        &[("n", &outcome.unmade_count), ("colour", &b.name), ("parts", &names)],
                    ),
                    theme::warn(),
                );
            }
            if outcome.has_data && outcome.unknown > 0 {
                line(ui, &tf("No colour data for {n} of them", &[("n", &outcome.unknown)]), theme::ink_muted());
            }
        }
        (Some(why), ..) => line(ui, why, theme::ink_muted()),
        _ => {}
    }
    if outcome.locked > 0 {
        line(ui, &plural(outcome.locked, "{n} locked part stays as it is", "{n} locked parts stay as they are"), theme::ink_muted());
    }

    ui.add_space(theme::space::SM);
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        if ui
            .add_enabled(blocked.is_none(), kit::Button::new(t("Replace")).primary())
            .tip(t("Paint them all in one go. One undo puts the colour back."))
            .disabled_tip(blocked.unwrap_or_default())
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
