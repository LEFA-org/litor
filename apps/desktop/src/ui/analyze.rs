//! ANALYZE workspace chrome.
//!
//! Checklist sections 14–16 and 30. Weight, centre of mass, support polygon and
//! balance margin are computed for real by `litor_build::analyze`; connectivity
//! and joint load are drawn but not yet wired.

use egui::{RichText, Ui};

/// What "Batches" counts, for its hover.
pub(crate) const BATCHES: &str =
    "Different part-and-colour pairs: what drawing the model costs, more than the part count";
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

/// A group heading above a few sections: MODEL, MEASURE, STRUCTURE, PHYSICS.
fn group(ui: &mut Ui, title: &str) {
    ui.add_space(crate::theme::space::MD);
    ui.label(RichText::new(title).size(crate::theme::text::LABEL).color(super::MUTED));
}

/// What is wrong with the model, in words, read off the analysis.
pub fn issues(analysis: &Analysis) -> Vec<String> {
    let mut out = Vec::new();
    if !analysis.floating.is_empty() {
        out.push(format!("{} unsupported part(s)", analysis.floating.len()));
    }
    if analysis.groups.len() > 1 {
        out.push(format!("{} separate groups", analysis.groups.len()));
    }
    match analysis.balance {
        Balance::Unstable => out.push("Tips over".into()),
        Balance::Marginal => out.push("Only just balances".into()),
        _ => {}
    }
    out
}

/// One line for the state of the model, and what is behind it.
fn health(ui: &mut Ui, analysis: &Analysis) {
    let found = issues(analysis);
    let (verdict, colour) = match (analysis.part_count, found.len()) {
        (0, _) => ("Nothing built yet".to_owned(), super::MUTED),
        (_, 0) => ("Good".to_owned(), super::GOOD),
        (_, n) => (format!("{n} issue(s)"), super::BAD),
    };
    ui.horizontal(|ui| {
        ui.label(RichText::new("Model health").color(super::MUTED).size(crate::theme::text::BODY));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(RichText::new(verdict).color(colour).size(crate::theme::text::BODY));
        });
    });
    for issue in found {
        super::hint(ui, &format!("· {issue}"));
    }
}

/// The full ANALYZE panel.
pub fn panel(
    ui: &mut Ui,
    chrome: &Chrome,
    analysis: &Analysis,
    bounds: Option<([f32; 3], [f32; 3])>,
    units: crate::settings::Analyze,
    log: &[litor_build::revision::BuildLogRecord],
    bodies: &[litor_build::stability::BodyMass],
    reports: Option<&[litor_build::stability::PoseReport]>,
    heatmap: &mut bool,
) -> Option<AnalyzeAction> {
    let mut open = None;
    egui::ScrollArea::vertical().id_salt("litor.analyze").show(ui, |ui| {
        group(ui, "MODEL");
        health(ui, analysis);
        section(ui, "model");
        chrome.live(ui, |ui| {
            kv(ui, "Parts", &super::thousands(analysis.part_count as u64));
            super::kv_explained(ui, "Batches", &analysis.distinct_batches.to_string(), BATCHES);
        });

        group(ui, "MEASURE");
        section(ui, "weight");
        chrome.live(ui, |ui| kv(ui, "Total weight", &weight(analysis.total_weight_g, units.weight)));
        section(ui, "dimensions");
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

        group(ui, "STRUCTURE");
        section(ui, "connectivity");
        chrome.live(ui, |ui| {
            kv(ui, "Connections", &analysis.connections.len().to_string());
            let engaged: u32 = analysis.connections.iter().map(|c| c.count).sum();
            super::kv_explained(ui, "Connectors engaged", &engaged.to_string(), "Studs, pins, axles and clips that are actually joined to something");
            if analysis.groups.len() > 1 {
                kv(ui, "Separate groups", &analysis.groups.len().to_string());
            }
        });
        if !analysis.floating.is_empty() {
            ui.label(
                RichText::new(format!("{} unsupported part(s)", analysis.floating.len()))
                    .color(super::WARN)
                    .size(crate::theme::text::BODY),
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
                .size(crate::theme::text::LABEL),
            );
        }
        // A posed part is off the lattice too, and for a reason this knows
        // about — so it is counted apart from the imported ones and the
        // balance verdict below still means something.
        if analysis.posed_parts > 0 {
            ui.label(
                RichText::new(format!(
                    "{} part(s) moved by the pose — weighed where they are now",
                    analysis.posed_parts
                ))
                .color(super::MUTED)
                .size(crate::theme::text::LABEL),
            );
        }
        chrome.live(ui, |ui| {
            match analysis.groups.len() {
                0 | 1 => {}
                n => {
                    ui.label(
                        RichText::new(format!(
                            "{n} separate groups — the largest holds {} part(s)",
                            analysis.groups.first().map_or(0, Vec::len)
                        ))
                        .color(super::WARN)
                        .size(crate::theme::text::LABEL),
                    );
                }
            }
        });

        group(ui, "PHYSICS");
        section(ui, "balance");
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
                ui.label(RichText::new("Balance").color(super::MUTED).size(crate::theme::text::BODY));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new(verdict).color(tint).size(crate::theme::text::BODY));
                });
            });
            if !matches!(analysis.balance, Balance::Unknown | Balance::Indeterminate) {
                // §21.1: a signed margin in millimetres, never a percentage.
                kv(ui, "Margin", &format!("{:+.1} mm", analysis.balance_margin_mm));
            }
            // *Why* the verdict is what it is. Nothing on the ground is the
            // whole reason for "No ground contact", and a narrow footprint is
            // the whole reason for a negative margin — a dead end is easier to
            // act on when it says which one it is.
            kv(
                ui,
                "Ground contact",
                &match analysis.ground_contacts {
                    0 => "nothing".to_owned(),
                    n => format!("{n} part(s), {:.0} mm2", analysis.support_area_mm2),
                },
            );
        });

        // Rarely needed, so folded until asked for (UI_STRUCTURE §5).
        egui::CollapsingHeader::new(
            RichText::new("ADVANCED").size(crate::theme::text::LABEL).color(super::MUTED),
        )
        .id_salt("litor.analyze.advanced")
        .default_open(false)
        .show(ui, |ui| {
            section(ui, "load");
            chrome.planned(ui, Tier::P2, |ui| {
                kv_pending(ui, "Heaviest joint");
                kv_pending(ui, "Torque");
                super::empty_note(
                    ui,
                    "Not worked out yet: the load on each joint needs how hard each \
                     joint grips, and no part library records that.",
                );
            });

            // PRD §24: where the weight is, body by body — the rig's pieces,
            // heaviest first, each with its share.
            section(ui, "weight by body");
            chrome.live(ui, |ui| {
                ui.checkbox(heatmap, "Heatmap").on_hover_text("Paint each body by its weight; crosses are each body's centre");
                let total: f32 = bodies.iter().map(|b| b.mass_g).sum::<f32>().max(1e-3);
                for body in bodies.iter().take(8) {
                    kv(
                        ui,
                        &format!("{} · {}", body.name, body.parts),
                        &format!("{:.1} g · {:.0}%", body.mass_g, body.mass_g / total * 100.0),
                    );
                }
                if bodies.len() > 8 {
                    super::empty_note(ui, &format!("and {} lighter bodies", bodies.len() - 8));
                }
            });

            section(ui, "poses compared");
            chrome.live(ui, |ui| {
                if ui
                    .button("Compare poses")
                    .on_hover_text("Weigh the model as built and in every saved pose")
                    .clicked()
                {
                    open = Some(AnalyzeAction::ComparePoses);
                }
                match reports {
                    Some(reports) => {
                        for r in reports {
                            let tint = match r.balance {
                                Balance::Stable => super::GOOD,
                                Balance::Marginal => super::WARN,
                                Balance::Unstable => super::BAD,
                                _ => super::MUTED,
                            };
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(&r.name).size(crate::theme::text::LABEL));
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    ui.label(
                                        RichText::new(format!(
                                            "{} {:+.1} mm · moved {:.1} mm",
                                            r.balance.label(),
                                            r.margin_mm,
                                            r.shift_mm
                                        ))
                                        .size(crate::theme::text::LABEL)
                                        .color(tint),
                                    );
                                });
                            });
                            if r.lost > 0 {
                                super::empty_note(ui, &format!("{} joints of it no longer in the rig", r.lost));
                            }
                        }
                    }
                    None => super::empty_note(ui, "Margins and how far the centre of mass moves, pose by pose."),
                }
            });

            section(ui, "history");
            chrome.live(ui, |ui| {
                if log.is_empty() {
                    super::empty_note(
                        ui,
                        "Every save writes a revision here, with what changed in it. \
                         File, Save revision attaches a note.",
                    );
                }
                // A day's revisions as one update, the way a build log reads.
                if let Some(today) = litor_build::revision::daily(log).last() {
                    ui.label(
                        RichText::new(format!(
                            "Latest day: {} revision(s), +{} -{} parts, {} parts now",
                            today.revisions.len(),
                            today.added,
                            today.removed,
                            today.parts
                        ))
                        .color(super::MUTED)
                        .size(crate::theme::text::LABEL),
                    );
                }
                for record in log.iter().rev().take(12) {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("r{}", record.revision))
                                .monospace()
                                .color(super::ACCENT)
                                .size(crate::theme::text::LABEL),
                        );
                        if ui
                            .small_button("Open")
                            .on_hover_text("The model as it was at this revision, as a new unsaved model")
                            .clicked()
                        {
                            open = Some(AnalyzeAction::OpenRevision(record.revision));
                        }
                        let s = &record.stats;
                        let mut what = Vec::new();
                        for (n, label) in [
                            (s.added, "added"),
                            (s.removed, "removed"),
                            (s.moved, "moved"),
                            (s.painted, "painted"),
                            (s.restepped, "restepped"),
                        ] {
                            if n > 0 {
                                what.push(format!("{n} {label}"));
                            }
                        }
                        ui.label(
                            RichText::new(if what.is_empty() {
                                format!("{} parts", s.parts)
                            } else {
                                what.join(", ")
                            })
                            .color(super::MUTED)
                            .size(crate::theme::text::LABEL),
                        );
                    });
                    if !record.note.is_empty() {
                        ui.label(RichText::new(&record.note).size(crate::theme::text::LABEL));
                    }
                }
            });
            if !log.is_empty() {
                super::empty_note(
                    ui,
                    "Kept beside the project. Nothing leaves this machine — there is \
                     no service to send it to yet.",
                );
            }

            ui.add_space(8.0);
            ui.label(
                RichText::new("Simulation Estimate")
                    .color(super::MUTED)
                    .size(crate::theme::text::LABEL),
            );
        });
    });
    open
}

/// What the ANALYZE panel asked for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AnalyzeAction {
    OpenRevision(u64),
    ComparePoses,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn health_names_each_problem_and_only_problems() {
        let mut a = Analysis::empty();
        a.part_count = 10;
        a.balance = Balance::Stable;
        assert!(issues(&a).is_empty(), "a sound model has nothing to say");
        a.balance = Balance::Unstable;
        a.groups = vec![vec![], vec![]];
        let found = issues(&a);
        assert_eq!(found.len(), 2);
        assert!(found.iter().any(|i| i.contains("Tips over")));
        assert!(found.iter().any(|i| i.contains("2 separate groups")));
    }
}
