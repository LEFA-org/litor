//! The application shell.
//!
//! Laid out against `litor_studio_parity_checklist.md`: every P0 control and
//! most P1 ones have a place here, whether or not anything is wired behind
//! them. The point is to have a surface to design on — you cannot judge where
//! the Transform panel should sit by imagining it.
//!
//! Because most of it is not wired yet, the chrome would be misleading if the
//! difference were invisible. It is also misleading if every unfinished control
//! is greyed out, because then the layout reads as broken rather than as a
//! draft. So the default is that everything looks finished, and a switch in the
//! title bar tints each control by its state.

use self::kit::Tip;
use egui::{Color32, RichText, Ui};

pub mod analyze;
pub mod build;
pub mod dialogs;
pub mod export;
pub mod help;
pub mod history;
pub mod home;
pub mod inspector;
pub mod instructions;
pub mod instructions_print;
pub mod kit;
pub mod lefa;
pub mod lefa_share;
pub mod lefa_feedback;
pub mod onboarding;
pub mod parts;
pub mod photo;
pub mod structure;
pub mod settings;
pub mod shortcuts;
pub mod command_palette;
pub mod pose;
pub mod steps;
pub mod generate_steps;
pub mod recolour;

// The palette is `theme.rs`, read off the exported design. These are the
// names the panels already used.
use crate::theme;
pub const ACCENT: Color32 = theme::ACCENT;
pub const MUTED: Color32 = theme::INK_MUTED;
pub const WARN: Color32 = theme::WARN;
pub const BAD: Color32 = theme::BAD;
pub const GOOD: Color32 = theme::GOOD;

/// How far along a control is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// Wired up and working.
    Live,
    /// Drawn, does nothing yet.
    Planned(Tier),
}

/// Priority from the parity checklist.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tier {
    P0,
    P1,
    P2,
}

impl Tier {
    fn color(self) -> Color32 {
        match self {
            Self::P0 => BAD,
            Self::P1 => WARN,
            Self::P2 => MUTED,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::P0 => "P0",
            Self::P1 => "P1",
            Self::P2 => "P2",
        }
    }
}

/// Shared chrome state.
#[derive(Debug, Clone, Copy, Default)]
pub struct Chrome {
    /// Tint every control by whether it is wired up.
    pub show_state: bool,
}

impl Chrome {
    /// Draw a control and, when the switch is on, mark its state.
    ///
    /// The marker is a bar under the widget rather than a change to the widget
    /// itself, so turning it on never moves anything: the layout you design
    /// against is the layout you get.
    ///
    /// A planned control is always drawn greyed out, switch or no switch: one
    /// that looks live and does nothing when clicked reads as broken.
    pub fn mark<R>(&self, ui: &mut Ui, state: State, add: impl FnOnce(&mut Ui) -> R) -> R {
        let planned = matches!(state, State::Planned(_));
        let result = ui.scope(|ui| {
            if planned {
                ui.disable();
            }
            add(ui)
        });
        if planned && !self.show_state {
            result.response.clone().tip(crate::i18n::t("Not available yet"));
        }
        if self.show_state {
            let color = match state {
                State::Live => GOOD,
                State::Planned(tier) => tier.color(),
            };
            let rect = result.response.rect;
            ui.painter().hline(
                rect.x_range(),
                rect.bottom() - 0.5,
                egui::Stroke::new(1.5, color.gamma_multiply(0.75)),
            );
            if let State::Planned(tier) = state {
                result.response.clone().tip(format!(
                    "Not wired up yet — {} in the parity checklist",
                    tier.label()
                ));
            }
        }
        result.inner
    }

    /// A control that does nothing yet.
    pub fn planned<R>(&self, ui: &mut Ui, tier: Tier, add: impl FnOnce(&mut Ui) -> R) -> R {
        self.mark(ui, State::Planned(tier), add)
    }

    /// A control that works.
    pub fn live<R>(&self, ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
        self.mark(ui, State::Live, add)
    }

    /// The legend for the switch, for the title bar.
    pub fn legend(&self, ui: &mut Ui) {
        if !self.show_state {
            return;
        }
        ui.label(RichText::new("live").size(crate::theme::text::LABEL).color(GOOD));
        ui.label(RichText::new("P0").size(crate::theme::text::LABEL).color(BAD));
        ui.label(RichText::new("P1").size(crate::theme::text::LABEL).color(WARN));
        ui.label(RichText::new("P2").size(crate::theme::text::LABEL).color(MUTED));
    }
}

/// A panel section heading.
///
/// Lower case and muted at 10 px, as the design writes it: the heading is a
/// signpost, and a heading that shouts is competing with the values under it.
pub fn section(ui: &mut Ui, title: &str) {
    ui.add_space(theme::space::MD);
    theme::label(ui, title);
    ui.add_space(theme::space::XS);
}

/// A label and its value, pushed to opposite edges.
pub fn kv(ui: &mut Ui, key: &str, value: &str) {
    theme::kv(ui, key, value);
}

/// A label and its value, and on hover what the label means — for the
/// numbers named in the trade's words rather than a builder's.
pub fn kv_explained(ui: &mut Ui, key: &str, value: &str, why: &str) {
    let rect = ui.scope(|ui| kv(ui, key, value)).response.rect;
    ui.interact(rect, ui.scope_id().with(("litor.kv", key)), egui::Sense::hover())
        .tip(why);
}

/// Give a control with no visible label a name a screen reader can say.
///
/// A combo box that shows its current value, or a field that shows its
/// contents, has nothing that says what it *is*. kittest refuses an unnamed
/// widget, and so does anyone navigating by name.
pub fn name(response: &egui::Response, name: &str) {
    let name = name.to_owned();
    response.ctx.accesskit_node_builder(response.id, |node| node.set_label(name));
}

/// Name a drawn tab for a screen reader: `label`, and whether it is the
/// current one.
///
/// egui reports a selected widget as *toggled*, which is right for a switch
/// and wrong for a tab: a screen reader tells the current tab from
/// `selected`. So both are set.
pub fn tab(response: &egui::Response, label: &str, on: bool) {
    let label = label.to_owned();
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, response.enabled(), on, label.clone()));
    response.ctx.accesskit_node_builder(response.id, |node| node.set_selected(on));
}

/// A note in the margin: what a panel would say if it could speak.
pub fn hint(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).color(MUTED).size(theme::text::LABEL));
}

/// A value that is not computed yet.
pub fn kv_pending(ui: &mut Ui, key: &str) {
    kv(ui, key, "—");
}

/// Group digits, so a part count reads at a glance.
pub fn thousands(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// A placeholder for a panel with nothing in it yet.
pub fn empty_note(ui: &mut Ui, text: &str) {
    ui.add_space(theme::space::SM);
    hint(ui, text);
}

/// A dock's contents, at the dock's width.
///
/// egui sizes a panel from what its contents used the frame before, so a row
/// whose width follows live values — the PHOTO camera readout while orbiting —
/// resized the dock every frame, and the viewport and the photograph with it.
/// Here the contents are laid out in a child the parent does not measure, and
/// the dock is told it used exactly its own width: only the resize handle
/// changes it. A row too wide is clipped at the dock's edge, as before.
pub fn dock_body<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let rect = ui.available_rect_before_wrap();
    let mut body = ui.new_child(
        egui::UiBuilder::new()
            .id_salt("litor.dock_body")
            .max_rect(rect)
            .layout(*ui.layout()),
    );
    let inner = add(&mut body);
    ui.advance_cursor_after_rect(egui::Rect::from_min_size(
        rect.min,
        egui::vec2(rect.width(), body.min_rect().height()),
    ));
    inner
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thousands_groups_digits() {
        assert_eq!(thousands(0), "0");
        assert_eq!(thousands(999), "999");
        assert_eq!(thousands(1_000), "1,000");
        assert_eq!(thousands(1_234_567), "1,234,567");
    }

    #[test]
    fn every_tier_has_its_own_colour() {
        let colors: Vec<Color32> = [Tier::P0, Tier::P1, Tier::P2].map(Tier::color).to_vec();
        let unique: std::collections::HashSet<_> = colors.iter().collect();
        assert_eq!(unique.len(), colors.len());
    }

    #[test]
    fn the_state_marker_is_off_by_default() {
        // The design surface should read as finished unless asked otherwise.
        assert!(!Chrome::default().show_state);
    }
}
