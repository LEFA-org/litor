//! ANALYZE workspace chrome.
//!
//! Checklist sections 14–16 and 30. Weight, centre of mass, support polygon and
//! balance margin are computed for real by `litor_build::analyze`; connectivity
//! and joint load are drawn but not yet wired.

use egui::{RichText, Ui};
use litor_build::{Analysis, Balance};

use super::{Chrome, Tier, kv, kv_pending, section};

/// A weight in the unit the builder asked for.
pub fn weight(grams: f32, unit: crate::settings::Weight) -> String {
    match unit {
        crate::settings::Weight::Gram => format!("{grams:.1} g"),
        crate::settings::Weight::Kilogram => format!("{:.3} kg", grams / 1000.0),
    }
}

pub fn format_weight(grams: f32) -> String {
    if grams >= 1000.0 {
        format!("{:.2} kg", grams / 1000.0)
    } else {
        format!("{grams:.1} g")
    }
}

/// The full ANALYZE panel.
pub fn panel(
    ui: &mut Ui,
    chrome: &Chrome,
    analysis: &Analysis,
    bounds: Option<([f32; 3], [f32; 3])>,
    units: crate::settings::Analyze,
) {
    egui::ScrollArea::vertical().id_salt("litor.analyze").show(ui, |ui| {
        section(ui, "MODEL");
        chrome.live(ui, |ui| {
            kv(ui, "Parts", &super::thousands(analysis.part_count as u64));
            kv(ui, "Batches", &analysis.distinct_batches.to_string());
            kv(ui, "Total weight", &weight(analysis.total_weight_g, units.weight));
        });

        section(ui, "DIMENSIONS");
        match bounds {
            Some((min, max)) => chrome.live(ui, |ui| {
                let size = [max[0] - min[0], max[1] - min[1], max[2] - min[2]];
                // Studs and plates are always worth showing — they are how the
                // thing is built — and the chosen unit goes beside them.
                kv(
                    ui,
                    "Grid",
                    &format!(
                        "{:.0} × {:.0} studs, {:.0} plates",
                        size[0] / 20.0,
                        size[2] / 20.0,
                        size[1] / 8.0
                    ),
                );
                let (w, suffix) = units.length.from_ldu(size[0]);
                let (d, _) = units.length.from_ldu(size[2]);
                let (h, _) = units.length.from_ldu(size[1]);
                let decimals = if matches!(units.length, crate::settings::Length::Millimetre) {
                    0
                } else {
                    2
                };
                kv(
                    ui,
                    units.length.label(),
                    &format!("{w:.decimals$} × {d:.decimals$} × {h:.decimals$}{suffix}"),
                );
            }),
            None => super::empty_note(ui, "Nothing built yet."),
        }

        section(ui, "CONNECTIVITY");
        chrome.live(ui, |ui| {
            kv(ui, "Connections", &analysis.connections.len().to_string());
            let studs: u32 = analysis.connections.iter().map(|c| c.studs).sum();
            kv(ui, "Studs engaged", &studs.to_string());
        });
        if !analysis.floating.is_empty() {
            ui.label(
                RichText::new(format!("{} unsupported part(s)", analysis.floating.len()))
                    .color(super::WARN)
                    .size(12.0),
            );
        }
        // An imported part is not unsupported, it is unexamined — see
        // `Analysis::floating`. Claiming otherwise about a model that is
        // plainly holding itself up is the kind of warning people learn to
        // ignore, and then they ignore the real ones too.
        if analysis.free_parts > 0 {
            ui.label(
                RichText::new(format!(
                    "{} part(s) not examined — imported, off the lattice",
                    analysis.free_parts
                ))
                .color(super::MUTED)
                .size(11.0),
            );
        }
        chrome.planned(ui, Tier::P1, |ui| {
            kv_pending(ui, "Disconnected groups");
            let _ = ui.add_sized(
                [ui.available_width(), 22.0],
                egui::Button::new("Highlight disconnected"),
            );
        });

        section(ui, "BALANCE");
        chrome.live(ui, |ui| {
            kv(
                ui,
                "Centre of mass",
                &format!(
                    "{:.0}, {:.0}, {:.0}",
                    analysis.centre_of_mass[0], analysis.centre_of_mass[1], analysis.centre_of_mass[2]
                ),
            );
            let (tint, verdict) = match analysis.balance {
                Balance::Stable => (super::GOOD, analysis.balance.label()),
                Balance::Marginal => (super::WARN, analysis.balance.label()),
                Balance::Unstable => (super::BAD, analysis.balance.label()),
                Balance::Unknown | Balance::Indeterminate => {
                    (super::MUTED, analysis.balance.label())
                }
            };
            ui.horizontal(|ui| {
                ui.label(RichText::new("Balance").color(super::MUTED).size(12.0));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new(verdict).color(tint).strong().size(12.0));
                });
            });
            if !matches!(analysis.balance, Balance::Unknown | Balance::Indeterminate) {
                // §21.1: a signed margin in millimetres, never a percentage.
                kv(ui, "Margin", &format!("{:+.1} mm", analysis.balance_margin_mm));
            }
        });

        section(ui, "LOAD");
        chrome.planned(ui, Tier::P2, |ui| {
            kv_pending(ui, "Heaviest joint");
            kv_pending(ui, "Torque");
            super::empty_note(
                ui,
                "Joint load needs the rig from POSE, and clutch data measured \
                 on a scale.",
            );
        });

        section(ui, "DISTRIBUTION");
        chrome.planned(ui, Tier::P1, |ui| {
            super::empty_note(ui, "Weight by submodel, once submodels exist.");
        });

        ui.add_space(8.0);
        ui.label(
            RichText::new("Simulation Estimate")
                .color(super::MUTED)
                .italics()
                .size(10.0),
        );
    });
}
