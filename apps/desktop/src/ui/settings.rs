//! The preferences window.
//!
//! One place for the values that are defaults rather than decisions, arranged
//! the way `litor_settings_ui_refactor.md` §2 lays them out. Sections that
//! cannot do anything yet are drawn with the same "not wired up" marking the
//! rest of the shell uses, so the window never implies more than it does.

use crate::ui::kit::{self, Tip};
use egui::RichText;

use super::{Chrome, MUTED, Tier};
use crate::settings::{
    AddTo, Collision, ColorGrouping, FutureSteps, Length, Settings, UnknownColors, Weight,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Section {
    #[default]
    General,
    Build,
    Parts,
    Viewport,
    Steps,
    Analyze,
    Photo,
    Input,
    Files,
    Advanced,
}

impl Section {
    pub const ALL: [Self; 10] = [
        Self::General,
        Self::Build,
        Self::Parts,
        Self::Viewport,
        Self::Steps,
        Self::Analyze,
        Self::Photo,
        Self::Input,
        Self::Files,
        Self::Advanced,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Build => "Build",
            Self::Parts => "Parts & Colors",
            Self::Viewport => "Viewport",
            Self::Steps => "Steps",
            Self::Analyze => "Analyze",
            Self::Photo => "Photo",
            Self::Input => "Input",
            Self::Files => "Files",
            Self::Advanced => "Advanced",
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Window {
    pub open: bool,
    pub section: Section,
}

/// Draw the window. Returns `true` when something changed and wants saving.
pub fn show(
    ctx: &egui::Context,
    window: &mut Window,
    settings: &mut Settings,
    chrome: &Chrome,
    catalog: &litor_parts::Catalog,
) -> bool {
    if !window.open {
        return false;
    }
    let mut open = window.open;
    let mut changed = false;
    egui::Window::new("Litor Settings")
        .open(&mut open)
        .default_size([620.0, 460.0])
        .collapsible(false)
        .show(ctx, |ui| {
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(140.0);
                    for section in Section::ALL {
                        kit::selectable_value(ui, &mut window.section, section, section.label());
                    }
                });
                kit::separator(ui);
                ui.vertical(|ui| {
                    ui.set_min_width(420.0);
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        changed = match window.section {
                            Section::General => general(ui, chrome, settings),
                            Section::Build => build(ui, chrome, settings),
                            Section::Parts => parts(ui, chrome, settings),
                            Section::Viewport => viewport(ui, settings),
                            Section::Steps => steps(ui, settings),
                            Section::Analyze => analyze(ui, chrome, settings),
                            Section::Photo => photo(ui, chrome, settings),
                            Section::Input => input(ui, chrome),
                            Section::Files => files(ui, chrome, settings),
                            Section::Advanced => advanced(ui, chrome, settings, catalog),
                        };
                    });
                });
            });
        });
    window.open = open;
    changed
}

fn heading(ui: &mut egui::Ui, text: &str) {
    ui.add_space(6.0);
    ui.label(RichText::new(text).color(MUTED).size(crate::theme::text::LABEL));
    ui.add_space(2.0);
}

fn note(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).color(MUTED).size(crate::theme::text::LABEL));
}

fn general(ui: &mut egui::Ui, chrome: &Chrome, settings: &mut Settings) -> bool {
    let mut changed = false;

    heading(ui, "FILES");
    chrome.live(ui, |ui| {
        ui.label("Where Save As starts looking");
        changed |= ui
            .add(
                kit::TextEdit::singleline(&mut settings.general.project_directory)
                    .hint_text("Leave empty for your documents folder")
                    .desired_width(ui.available_width()),
            )
            .changed();
    });
    note(
        ui,
        &format!("Projects open from {}", settings.general.resolved_directory().display()),
    );

    heading(ui, "APPEARANCE");
    chrome.planned(ui, Tier::P2, |ui| {
        let mut theme = 2;
        ui.horizontal(|ui| {
            kit::selectable_value(ui, &mut theme, 0, "System");
            kit::selectable_value(ui, &mut theme, 1, "Light");
            kit::selectable_value(ui, &mut theme, 2, "Dark");
        });
    });
    chrome.live(ui, |ui| {
        ui.label(RichText::new("UI scale").color(MUTED).size(crate::theme::text::LABEL));
        ui.horizontal_wrapped(|ui| {
            let current = (settings.general.ui_scale() * 100.0).round() as u32;
            for percent in crate::settings::General::UI_SCALES {
                if kit::selectable_label(ui, current == percent, format!("{percent}%"))
                    .tip("Everything larger or smaller: text, controls and panels")
                    .clicked()
                {
                    settings.general.ui_scale_percent = percent;
                    changed = true;
                }
            }
        });
    });

    heading(ui, "STARTUP");
    chrome.planned(ui, Tier::P1, |ui| {
        let mut restore = false;
        kit::checkbox(ui, &mut restore, "Restore previous project");
        kit::checkbox(ui, &mut restore, "Open last used workspace");
    });

    heading(ui, "TIPS");
    chrome.live(ui, |ui| {
        if crate::ui::onboarding::show_tips_again_button(ui).clicked() {
            settings.general.tips = crate::settings::Tips::default();
            changed = true;
        }
    });
    note(ui, "The welcome tour and each concept card, as on the first day. Help > Concepts keeps the words.");
    changed
}

fn build(ui: &mut egui::Ui, chrome: &Chrome, settings: &mut Settings) -> bool {
    let mut changed = false;
    let b = &mut settings.build;

    heading(ui, "PLACEMENT");
    changed |= kit::checkbox(ui, &mut b.snap, "Snap parts to connectors").changed();
    changed |= kit::checkbox(ui, &mut b.rotate_to_connector, "Turn the part to meet a connector")
        .tip(
            "Off, a part is only placed where the rotation you chose already \
             fits. On, it may turn itself — which is the only way a pin enters \
             a sideways hole.",
        )
        .changed();
    changed |= kit::checkbox(ui, &mut b.fallback_to_grid, "Fall back to the grid when nothing is in reach")
        .changed();

    heading(ui, "GRID");
    ui.horizontal(|ui| {
        ui.label("Horizontal step");
        for step in [0.25f32, 0.5, 1.0, 2.0, 4.0, 8.0] {
            let label = if step.fract() == 0.0 {
                format!("{step:.0} st")
            } else {
                format!("{step} st")
            };
            if kit::selectable_label(ui, (b.grid_studs - step).abs() < 0.001, label).clicked() {
                b.grid_studs = step;
                changed = true;
            }
        }
    });
    ui.horizontal(|ui| {
        ui.label("Vertical step");
        for (plates, label) in [(1, "1 plate"), (3, "1 brick")] {
            if kit::selectable_label(ui, b.grid_plates == plates, label).clicked() {
                b.grid_plates = plates;
                changed = true;
            }
        }
    });
    note(ui, "One press of an arrow key moves the selection by this much.");

    heading(ui, "COLLISION");
    for policy in Collision::ALL {
        changed |= kit::radio_value(ui, &mut b.collision, policy, policy.label()).changed();
    }
    note(ui, "Collision checking used to be on with no way to turn it off.");

    heading(ui, "ROTATION");
    chrome.planned(ui, Tier::P1, |ui| {
        let mut step = 0;
        ui.horizontal(|ui| {
            for (index, label) in ["90°", "45°", "5°", "1°"].into_iter().enumerate() {
                kit::selectable_value(ui, &mut step, index, label);
            }
        });
    });
    note(
        ui,
        "Only quarter turns exist today, and not because nobody has written \
         the control: the model stores one of the 24 lattice rotations, which \
         is what keeps placement exact. Free angles need the model to carry a \
         real transform, and that is a decision, not a setting.",
    );

    heading(ui, "GIZMO");
    note(
        ui,
        "Drag an arrow to move the selection by one grid step at a time, or \
         the ring to turn it a quarter at a time. Hold Alt while dragging for \
         single LDU. Esc puts it back.",
    );
    // Global against local is a permutation of the world axes while rotations
    // are the 24 lattice ones, so "local" only means something once free
    // angles do.
    chrome.planned(ui, Tier::P1, |ui| {
        let mut local = false;
        ui.horizontal(|ui| {
            kit::selectable_value(ui, &mut local, false, "Global");
            kit::selectable_value(ui, &mut local, true, "Local");
        });
        let mut size = 100.0;
        ui.add(kit::Slider::new(&mut size, 50.0..=200.0).suffix("%").text("size"));
    });
    changed
}

fn parts(ui: &mut egui::Ui, chrome: &Chrome, settings: &mut Settings) -> bool {
    let mut changed = false;
    let p = &mut settings.parts;

    heading(ui, "COLORS");
    changed |= kit::checkbox(ui, &mut p.only_part_colors, "Only show colours produced for the selected part")
        .changed();
    changed |= kit::checkbox(ui, &mut p.prioritise_model_colors, "Put colours already in the model first")
        .changed();
    ui.horizontal(|ui| {
        ui.label("Group by");
        for grouping in ColorGrouping::ALL {
            changed |= kit::selectable_value(ui, &mut p.grouping, grouping, grouping.label())
                .changed();
        }
    });
    chrome.planned(ui, Tier::P2, |ui| {
        let mut hue = false;
        kit::checkbox(ui, &mut hue, "Group by hue");
    });

    ui.add_space(4.0);
    ui.label(RichText::new("When availability is unknown").size(crate::theme::text::BODY));
    for policy in UnknownColors::ALL {
        changed |= kit::radio_value(ui, &mut p.unknown_colors, policy, policy.label()).changed();
    }
    note(
        ui,
        "About half the plain parts have colour data; printed and sticker \
         parts have none, and they come in the one colour they were printed on.",
    );

    heading(ui, "RESULTS");
    changed |= kit::checkbox(ui, &mut p.show_thumbnail, "Thumbnail").changed();
    changed |= kit::checkbox(ui, &mut p.show_number, "Part number").changed();
    changed |= kit::checkbox(ui, &mut p.show_name, "Name").changed();
    note(
        ui,
        "The browser lists every match. There is no cap to raise: only the \
         rows on screen are drawn.",
    );
    changed
}

fn viewport(ui: &mut egui::Ui, settings: &mut Settings) -> bool {
    let mut changed = false;
    let v = &mut settings.viewport;

    heading(ui, "APPEARANCE");
    changed |= kit::checkbox(ui, &mut v.show_grid, "Show grid").changed();
    changed |= kit::checkbox(ui, &mut v.show_edges, "Show part outlines").changed();
    changed |= kit::checkbox(ui, &mut v.show_centre_of_mass, "Show centre of mass").changed();
    note(ui, "The View menu toggles these as you work; this is where they start.");

    heading(ui, "SELECTION");
    changed |= kit::checkbox(ui, &mut v.highlight_hovered, "Highlight the part under the cursor").changed();
    changed |= kit::checkbox(ui, &mut v.highlight_selected, "Highlight the selected part").changed();

    heading(ui, "GHOST");
    changed |= ui
        .add(kit::Slider::new(&mut v.ghost_opacity, 0.1..=1.0).text("placement preview"))
        .changed();
    changed |= ui
        .add(kit::Slider::new(&mut v.future_opacity, 0.05..=0.6).text("future steps"))
        .changed();

    heading(ui, "PERFORMANCE");
    changed |= kit::checkbox(ui, &mut v.dynamic_resolution, "Lower the resolution while frames are slow")
        .changed();
    changed |= kit::checkbox(ui, &mut v.show_collisions, "Outline colliding parts").changed();
    note(
        ui,
        "Parts out of view are never drawn, and far away ones are drawn with \
         less detail. Frame rate and what was culled are in Advanced, Diagnostics.",
    );
    changed
}

fn steps(ui: &mut egui::Ui, settings: &mut Settings) -> bool {
    let mut changed = false;
    let s = &mut settings.steps;

    heading(ui, "FUTURE STEPS");
    for future in FutureSteps::ALL {
        changed |= kit::radio_value(ui, &mut s.future, future, future.label()).changed();
    }
    note(ui, "Applies when the panel is showing the model through a step.");

    heading(ui, "WHEN ADDING A PART");
    for add in AddTo::ALL {
        changed |= kit::radio_value(ui, &mut s.add_to, add, add.label()).changed();
    }

    heading(ui, "REVIEW");
    changed |= kit::checkbox(ui, &mut s.highlight_new, "Highlight what each step adds").changed();
    changed |= ui
        .add(kit::Slider::new(&mut s.playback_seconds, 0.2..=5.0).suffix(" s").text("playback, per step"))
        .changed();
    changed |= kit::checkbox(ui, &mut s.playback_loop, "Loop playback").changed();

    heading(ui, "INFORMATION");
    changed |= kit::checkbox(ui, &mut s.show_part_count, "Part count per step").changed();
    changed |= kit::checkbox(ui, &mut s.show_cumulative, "Parts and weight so far").changed();
    changed
}

fn analyze(ui: &mut egui::Ui, chrome: &Chrome, settings: &mut Settings) -> bool {
    let mut changed = false;
    let a = &mut settings.analyze;

    heading(ui, "UNITS");
    ui.horizontal(|ui| {
        ui.label("Length");
        for unit in Length::ALL {
            changed |= kit::selectable_value(ui, &mut a.length, unit, unit.label()).changed();
        }
    });
    ui.horizontal(|ui| {
        ui.label("Weight");
        for unit in Weight::ALL {
            changed |= kit::selectable_value(ui, &mut a.weight, unit, unit.label()).changed();
        }
    });
    note(ui, "Balance margin is always in millimetres; it is a tolerance, not a size.");

    heading(ui, "OVERLAYS");
    kit::checkbox(ui, &mut settings.viewport.show_centre_of_mass, "Centre of mass and support polygon");
    chrome.planned(ui, Tier::P1, |ui| {
        let mut on = false;
        kit::checkbox(ui, &mut on, "Highlight disconnected groups");
    });
    changed
}

fn photo(ui: &mut egui::Ui, chrome: &Chrome, settings: &mut Settings) -> bool {
    let mut changed = false;

    heading(ui, "EXPORT");
    ui.horizontal(|ui| {
        ui.label("Save to");
        changed |= ui
            .add(
                kit::TextEdit::singleline(&mut settings.photo.directory)
                    .hint_text("~/Pictures/Litor")
                    .desired_width(260.0),
            )
            .changed();
    });
    note(
        ui,
        &format!("Photographs go to {}", settings.photo.resolved_directory().display()),
    );

    chrome.live(ui, |ui| {
        changed |= kit::checkbox(ui, &mut settings.photo.ask_where, "Ask where to save every photo")
            .tip("Off, the generated name goes into the folder above")
            .changed();
    });
    note(
        ui,
        "The format is part of the photograph, not of the preferences — it is in \
         the PHOTO panel, so a saved shot remembers it. Typing an extension in \
         the save dialog overrides it.",
    );

    heading(ui, "RENDERING");
    chrome.planned(ui, Tier::P1, |ui| {
        let mut on = false;
        kit::checkbox(ui, &mut on, "Ambient occlusion");
        kit::checkbox(ui, &mut on, "High quality shadows");
        kit::checkbox(ui, &mut on, "Transparent background");
    });
    changed
}

fn input(ui: &mut egui::Ui, chrome: &Chrome) -> bool {
    // The same tables as the viewport's hint line and Help, Keyboard and
    // mouse, so the three cannot disagree.
    heading(ui, "MOUSE");
    for mode in super::help::Viewport::ALL {
        ui.label(RichText::new(mode.title()).size(crate::theme::text::LABEL).color(MUTED));
        ui.label(mode.strip());
    }

    heading(ui, "KEYS");
    super::help::keys(ui);

    heading(ui, "COMMANDS");
    super::help::commands(ui);

    heading(ui, "REBINDING");
    chrome.planned(ui, Tier::P1, |ui| {
        let _ = kit::button(ui, "Reset shortcuts");
    });
    note(ui, "Shortcuts are fixed for now; this lists what they are.");
    false
}

fn files(ui: &mut egui::Ui, chrome: &Chrome, settings: &mut Settings) -> bool {
    let mut changed = false;
    let f = &mut settings.files;

    heading(ui, "RECOVERY");
    chrome.live(ui, |ui| {
        changed |= kit::checkbox(ui, &mut f.autosave, "Keep a recovery copy of unsaved work")
            .tip("Written while you are not doing anything, and deleted the moment you save")
            .changed();
        ui.horizontal(|ui| {
            ui.label("Every");
            changed |= ui
                .add(kit::DragValue::new(&mut f.interval_minutes).range(1..=60).suffix(" min"))
                .changed();
        });
        ui.horizontal(|ui| {
            ui.label("Sessions kept aside");
            changed |= ui
                .add(kit::DragValue::new(&mut f.keep_backups).range(1..=100))
                .tip("How many 'keep for later' copies to hold on to")
                .changed();
        });
    });
    note(
        ui,
        "This is not a substitute for saving: it is what is offered back if \
         Litor stops without warning. File, Save still writes the .litor file.",
    );
    changed
}

fn advanced(
    ui: &mut egui::Ui,
    chrome: &Chrome,
    settings: &mut Settings,
    catalog: &litor_parts::Catalog,
) -> bool {
    let mut changed = false;
    let a = &mut settings.advanced;

    // What was found on this machine, and what was not. "That part is not in
    // the catalogue" is a much shorter conversation when you can see which
    // libraries answered.
    heading(ui, "LIBRARIES");
    let path = |ui: &mut egui::Ui, label: &str, value: Option<String>| {
        ui.horizontal(|ui| {
            ui.label(RichText::new(label).color(MUTED).size(crate::theme::text::LABEL));
            match value {
                Some(text) => {
                    ui.label(RichText::new(text).monospace().size(crate::theme::text::LABEL));
                }
                None => {
                    ui.label(RichText::new("not found").color(MUTED).size(crate::theme::text::LABEL));
                }
            }
        });
    };
    path(
        ui,
        "LDraw",
        litor_parts::default_ldraw_path().map(|p| p.display().to_string()),
    );
    for extra in litor_parts::extra_ldraw_paths() {
        path(ui, "Also", Some(extra.display().to_string()));
    }
    path(
        ui,
        "Colour table",
        litor_parts::availability::CrossReference::default_path()
            .map(|p| p.display().to_string()),
    );
    path(
        ui,
        "Part colours",
        litor_parts::default_rebrickable_path().map(|p| p.display().to_string()),
    );
    ui.label(
        RichText::new(format!(
            "{} parts ({} uncertified) · {} with colour data · {} colours unmatched{}",
            catalog.len(),
            catalog.unofficial_count(),
            catalog.availability_len(),
            catalog.unmapped_colors(),
            if catalog.cross_referenced() > 0 {
                format!(" · {} cross-referenced", catalog.cross_referenced())
            } else {
                String::new()
            },
        ))
        .color(MUTED)
        .size(crate::theme::text::LABEL),
    );
    note(ui, "Set LITOR_LDRAW_EXTRA to change or disable the extra libraries.");

    heading(ui, "DIAGNOSTICS");
    changed |= kit::checkbox(ui, &mut a.diagnostics, "Show frame statistics in the status bar")
        .tip("Draw calls, triangles, level of detail, viewport size, loader state")
        .changed();

    heading(ui, "DEVELOPER");
    changed |= kit::checkbox(ui, &mut a.implementation_status, "Tint controls by whether they are wired up")
        .tip("Green is working; red, amber and grey are P0, P1 and P2 of the checklist")
        .changed();
    note(
        ui,
        "Connector points and near misses are drawn from POSE, where the rig \
         they explain is — see the checkboxes under the joint list.",
    );
    chrome.planned(ui, Tier::P2, |ui| {
        let mut on = false;
        kit::checkbox(ui, &mut on, "Draw collision bounds");
        kit::checkbox(ui, &mut on, "Draw spatial hash cells");
    });
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_section_has_a_distinct_name() {
        let mut seen = std::collections::HashSet::new();
        for section in Section::ALL {
            assert!(seen.insert(section.label()), "duplicate {}", section.label());
        }
        assert_eq!(seen.len(), 10);
    }

    #[test]
    fn the_window_opens_on_general() {
        let window = Window::default();
        assert!(!window.open, "settings are not in the way until asked for");
        assert_eq!(window.section, Section::General);
    }
}
