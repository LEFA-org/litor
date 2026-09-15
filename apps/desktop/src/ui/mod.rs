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

use egui::{Color32, RichText, Ui};

pub mod analyze;
pub mod build;
pub mod photo;
pub mod settings;
pub mod pose;

pub const ACCENT: Color32 = Color32::from_rgb(64, 160, 255);
pub const MUTED: Color32 = Color32::from_rgb(140, 146, 158);
pub const WARN: Color32 = Color32::from_rgb(240, 170, 60);
pub const BAD: Color32 = Color32::from_rgb(232, 86, 72);
pub const GOOD: Color32 = Color32::from_rgb(96, 200, 130);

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
    pub fn mark<R>(&self, ui: &mut Ui, state: State, add: impl FnOnce(&mut Ui) -> R) -> R {
        let result = ui.scope(add);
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
                result.response.clone().on_hover_text(format!(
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
        ui.label(RichText::new("live").size(10.0).color(GOOD));
        ui.label(RichText::new("P0").size(10.0).color(BAD));
        ui.label(RichText::new("P1").size(10.0).color(WARN));
        ui.label(RichText::new("P2").size(10.0).color(MUTED));
    }
}

/// A panel section heading.
pub fn section(ui: &mut Ui, title: &str) {
    ui.add_space(9.0);
    ui.label(RichText::new(title).strong().color(MUTED).size(11.0));
    ui.add_space(3.0);
}

/// A label and its value, pushed to opposite edges.
pub fn kv(ui: &mut Ui, key: &str, value: &str) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(key).color(MUTED).size(12.0));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(RichText::new(value).monospace().size(12.0));
        });
    });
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
    ui.add_space(6.0);
    ui.label(RichText::new(text).color(MUTED).italics().size(11.0));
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
