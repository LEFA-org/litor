//! The preferences window.
//!
//! One place for the values that are defaults rather than decisions, arranged
//! the way `litor_settings_ui_refactor.md` §2 lays them out. Sections that
//! cannot do anything yet are drawn with the same "not wired up" marking the
//! rest of the shell uses, so the window never implies more than it does.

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
                        ui.selectable_value(&mut window.section, section, section.label());
                    }
                });
                ui.separator();
                ui.vertical(|ui| {
                    ui.set_min_width(420.0);
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        changed = match window.section {
                            Section::General => general(ui, chrome),
                            Section::Build => build(ui, chrome, settings),
                            Section::Parts => parts(ui, chrome, settings),
                            Section::Viewport => viewport(ui, settings),
                            Section::Steps => steps(ui, settings),
                            Section::Analyze => analyze(ui, chrome, settings),
                            Section::Photo => photo(ui, chrome, settings),
                            Section::Input => input(ui, chrome),
                            Section::Files => files(ui, chrome),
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
    ui.label(RichText::new(text).strong().color(MUTED).size(11.0));
    ui.add_space(2.0);
}

fn note(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).color(MUTED).italics().size(11.0));
}

fn general(ui: &mut egui::Ui, chrome: &Chrome) -> bool {
    heading(ui, "APPEARANCE");
    chrome.planned(ui, Tier::P2, |ui| {
        let mut theme = 2;
        ui.horizontal(|ui| {
            ui.selectable_value(&mut theme, 0, "System");
            ui.selectable_value(&mut theme, 1, "Light");
            ui.selectable_value(&mut theme, 2, "Dark");
        });
        let mut scale = 100.0;
        ui.add(egui::Slider::new(&mut scale, 75.0..=150.0).suffix("%").text("UI scale"));
    });

    heading(ui, "STARTUP");
    chrome.planned(ui, Tier::P1, |ui| {
        let mut restore = false;
        ui.checkbox(&mut restore, "Restore previous project");
        ui.checkbox(&mut restore, "Open last used workspace");
    });
    note(ui, "Nothing here is wired up yet; the switch in Advanced tints what is.");
    false
}

fn build(ui: &mut egui::Ui, chrome: &Chrome, settings: &mut Settings) -> bool {
    let mut changed = false;
    let b = &mut settings.build;

    heading(ui, "PLACEMENT");
    changed |= ui.checkbox(&mut b.snap, "Snap parts to connectors").changed();
    changed |= ui
        .checkbox(&mut b.rotate_to_connector, "Turn the part to meet a connector")
        .on_hover_text(
            "Off, a part is only placed where the rotation you chose already \
             fits. On, it may turn itself — which is the only way a pin enters \
             a sideways hole.",
        )
        .changed();
    changed |= ui
        .checkbox(&mut b.fallback_to_grid, "Fall back to the grid when nothing is in reach")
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
            if ui.selectable_label((b.grid_studs - step).abs() < 0.001, label).clicked() {
                b.grid_studs = step;
                changed = true;
            }
        }
    });
    ui.horizontal(|ui| {
        ui.label("Vertical step");
        for (plates, label) in [(1, "1 plate"), (3, "1 brick")] {
            if ui.selectable_label(b.grid_plates == plates, label).clicked() {
                b.grid_plates = plates;
                changed = true;
            }
        }
    });
    note(ui, "One press of an arrow key moves the selection by this much.");

    heading(ui, "COLLISION");
    for policy in Collision::ALL {
        changed |= ui.radio_value(&mut b.collision, policy, policy.label()).changed();
    }
    note(ui, "Collision checking used to be on with no way to turn it off.");

    heading(ui, "ROTATION");
    chrome.planned(ui, Tier::P1, |ui| {
        let mut step = 0;
        ui.horizontal(|ui| {
            for (index, label) in ["90°", "45°", "5°", "1°"].into_iter().enumerate() {
                ui.selectable_value(&mut step, index, label);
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
    chrome.planned(ui, Tier::P0, |ui| {
        let mut local = true;
        ui.horizontal(|ui| {
            ui.selectable_value(&mut local, false, "Global");
            ui.selectable_value(&mut local, true, "Local");
        });
        let mut size = 100.0;
        ui.add(egui::Slider::new(&mut size, 50.0..=200.0).suffix("%").text("size"));
    });
    note(ui, "The gizmo is drawn but cannot be grabbed yet.");
    changed
}

fn parts(ui: &mut egui::Ui, chrome: &Chrome, settings: &mut Settings) -> bool {
    let mut changed = false;
    let p = &mut settings.parts;

    heading(ui, "COLORS");
    changed |= ui
        .checkbox(&mut p.only_part_colors, "Only show colours produced for the selected part")
        .changed();
    changed |= ui
        .checkbox(&mut p.prioritise_model_colors, "Put colours already in the model first")
        .changed();
    ui.horizontal(|ui| {
        ui.label("Group by");
        for grouping in ColorGrouping::ALL {
            changed |= ui
                .selectable_value(&mut p.grouping, grouping, grouping.label())
                .changed();
        }
    });
    chrome.planned(ui, Tier::P2, |ui| {
        let mut hue = false;
        ui.checkbox(&mut hue, "Group by hue");
    });

    ui.add_space(4.0);
    ui.label(RichText::new("When availability is unknown").size(12.0));
    for policy in UnknownColors::ALL {
        changed |= ui.radio_value(&mut p.unknown_colors, policy, policy.label()).changed();
    }
    note(
        ui,
        "About half the plain parts have colour data; printed and sticker \
         parts have none, and they come in the one colour they were printed on.",
    );

    heading(ui, "RESULTS");
    changed |= ui.checkbox(&mut p.show_thumbnail, "Thumbnail").changed();
    changed |= ui.checkbox(&mut p.show_number, "Part number").changed();
    changed |= ui.checkbox(&mut p.show_name, "Name").changed();
    ui.horizontal(|ui| {
        ui.label("Maximum results");
        let mut max = p.max_results as u32;
        if ui.add(egui::DragValue::new(&mut max).range(20..=2000).speed(10)).changed() {
            p.max_results = max as usize;
            changed = true;
        }
    });
    note(ui, "The catalog holds 20,000 parts; the browser is search-first.");
    changed
}

fn viewport(ui: &mut egui::Ui, settings: &mut Settings) -> bool {
    let mut changed = false;
    let v = &mut settings.viewport;

    heading(ui, "APPEARANCE");
    changed |= ui.checkbox(&mut v.show_grid, "Show grid").changed();
    changed |= ui.checkbox(&mut v.show_edges, "Show part outlines").changed();
    changed |= ui.checkbox(&mut v.show_centre_of_mass, "Show centre of mass").changed();
    note(ui, "The View menu toggles these as you work; this is where they start.");

    heading(ui, "SELECTION");
    changed |= ui.checkbox(&mut v.highlight_hovered, "Highlight the part under the cursor").changed();
    changed |= ui.checkbox(&mut v.highlight_selected, "Highlight the selected part").changed();

    heading(ui, "GHOST");
    changed |= ui
        .add(egui::Slider::new(&mut v.ghost_opacity, 0.1..=1.0).text("placement preview"))
        .changed();
    changed |= ui
        .add(egui::Slider::new(&mut v.future_opacity, 0.05..=0.6).text("future steps"))
        .changed();
    changed
}

fn steps(ui: &mut egui::Ui, settings: &mut Settings) -> bool {
    let mut changed = false;
    let s = &mut settings.steps;

    heading(ui, "FUTURE STEPS");
    for future in FutureSteps::ALL {
        changed |= ui.radio_value(&mut s.future, future, future.label()).changed();
    }
    note(ui, "Applies when the panel is showing the model through a step.");

    heading(ui, "WHEN ADDING A PART");
    for add in AddTo::ALL {
        changed |= ui.radio_value(&mut s.add_to, add, add.label()).changed();
    }

    heading(ui, "INFORMATION");
    changed |= ui.checkbox(&mut s.show_part_count, "Part count per step").changed();
    changed |= ui.checkbox(&mut s.show_cumulative, "Parts and weight so far").changed();
    changed
}

fn analyze(ui: &mut egui::Ui, chrome: &Chrome, settings: &mut Settings) -> bool {
    let mut changed = false;
    let a = &mut settings.analyze;

    heading(ui, "UNITS");
    ui.horizontal(|ui| {
        ui.label("Length");
        for unit in Length::ALL {
            changed |= ui.selectable_value(&mut a.length, unit, unit.label()).changed();
        }
    });
    ui.horizontal(|ui| {
        ui.label("Weight");
        for unit in Weight::ALL {
            changed |= ui.selectable_value(&mut a.weight, unit, unit.label()).changed();
        }
    });
    note(ui, "Balance margin is always in millimetres; it is a tolerance, not a size.");

    heading(ui, "OVERLAYS");
    ui.checkbox(&mut settings.viewport.show_centre_of_mass, "Centre of mass and support polygon");
    chrome.planned(ui, Tier::P1, |ui| {
        let mut on = false;
        ui.checkbox(&mut on, "Highlight disconnected groups");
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
                egui::TextEdit::singleline(&mut settings.photo.directory)
                    .hint_text("~/Pictures/Litor")
                    .desired_width(260.0),
            )
            .changed();
    });
    note(
        ui,
        &format!("Photographs go to {}", settings.photo.resolved_directory().display()),
    );

    chrome.planned(ui, Tier::P0, |ui| {
        let mut ask = false;
        ui.checkbox(&mut ask, "Ask where to save every photo");
        let mut format = 0;
        ui.horizontal(|ui| {
            ui.label("Format");
            ui.selectable_value(&mut format, 0, "PNG");
            ui.selectable_value(&mut format, 1, "WebP");
        });
    });
    note(ui, "A file dialog needs a native picker; PNG is what is written today.");

    heading(ui, "RENDERING");
    chrome.planned(ui, Tier::P1, |ui| {
        let mut on = false;
        ui.checkbox(&mut on, "Ambient occlusion");
        ui.checkbox(&mut on, "High quality shadows");
        ui.checkbox(&mut on, "Transparent background");
    });
    changed
}

fn input(ui: &mut egui::Ui, chrome: &Chrome) -> bool {
    heading(ui, "NAVIGATION");
    for (action, binding) in [
        ("Orbit", "Drag"),
        ("Pan", "Middle drag, or Shift + drag"),
        ("Zoom", "Wheel"),
    ] {
        super::kv(ui, action, binding);
    }

    heading(ui, "EDITING");
    for (action, binding) in [
        ("Rotate", "R / Shift + R"),
        ("Move", "Arrow keys, Shift for up and down"),
        ("Delete", "Del"),
        ("Stop placing / deselect", "Esc"),
        ("Fit model", "F"),
        ("Undo / Redo", "Cmd+Z / Shift+Cmd+Z"),
    ] {
        super::kv(ui, action, binding);
    }

    heading(ui, "REBINDING");
    chrome.planned(ui, Tier::P1, |ui| {
        let _ = ui.button("Reset shortcuts");
    });
    note(ui, "Shortcuts are fixed for now; this lists what they are.");
    false
}

fn files(ui: &mut egui::Ui, chrome: &Chrome) -> bool {
    heading(ui, "AUTOSAVE");
    chrome.planned(ui, Tier::P1, |ui| {
        let mut on = false;
        ui.checkbox(&mut on, "Autosave");
        let mut minutes = 2;
        ui.add(egui::DragValue::new(&mut minutes).range(1..=60).suffix(" min"));
        let mut backups = 10;
        ui.horizontal(|ui| {
            ui.label("Backups kept");
            ui.add(egui::DragValue::new(&mut backups).range(1..=100));
        });
    });
    note(ui, "Saving is manual today: File > Save writes a .litor file.");
    false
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
            ui.label(RichText::new(label).color(MUTED).size(11.0));
            match value {
                Some(text) => {
                    ui.label(RichText::new(text).monospace().size(10.0));
                }
                None => {
                    ui.label(RichText::new("not found").italics().color(MUTED).size(10.0));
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
        .size(10.0),
    );
    note(ui, "Set LITOR_LDRAW_EXTRA to change or disable the extra libraries.");

    heading(ui, "DIAGNOSTICS");
    changed |= ui
        .checkbox(&mut a.diagnostics, "Show frame statistics in the status bar")
        .on_hover_text("Draw calls, triangles, level of detail, viewport size, loader state")
        .changed();

    heading(ui, "DEVELOPER");
    changed |= ui
        .checkbox(&mut a.implementation_status, "Tint controls by whether they are wired up")
        .on_hover_text("Green is working; red, amber and grey are P0, P1 and P2 of the checklist")
        .changed();
    chrome.planned(ui, Tier::P2, |ui| {
        let mut on = false;
        ui.checkbox(&mut on, "Draw connector points");
        ui.checkbox(&mut on, "Draw collision bounds");
        ui.checkbox(&mut on, "Draw spatial hash cells");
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
