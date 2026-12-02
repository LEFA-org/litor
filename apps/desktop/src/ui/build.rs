//! BUILD workspace chrome.
//!
//! Section 1 and 32 of the parity checklist. The part browser, the colour
//! palette and the tools that are wired up live in `app.rs`; everything here is
//! the surrounding structure — transform, selection, submodels, steps — most of
//! which is drawn but not yet connected.

use crate::i18n::{t, tf};
use crate::ui::kit::{self, Tip};
use egui::{RichText, Ui};

use super::{Chrome, Tier, section};

/// A word that means something else elsewhere, translated under its own key:
/// `in_context(t("Pin (connector)"), "Pin (connector)", "Pin")`. A catalog
/// key means one thing, so "Step" (a build step) and "Step" (how far a move
/// goes) cannot share one. Without a translation, the plain English.
pub fn in_context(translated: &'static str, key: &'static str, english: &'static str) -> &'static str {
    if translated == key { english } else { translated }
}

/// What the left dock is showing: parts to add, or the model's own
/// structure. Two faces of one segmented control.
///
/// Favorites, Recent and Collection are sources of parts, so they are in
/// the Parts tab's select ([`crate::ui::parts::Source`]). Steps are in the
/// bottom panel, and the reference images behind the Structure tab's More.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LeftTab {
    #[default]
    Parts,
    Structure,
}

impl LeftTab {
    pub const ALL: [Self; 2] = [Self::Parts, Self::Structure];

    pub fn label(self) -> &'static str {
        match self {
            Self::Parts => t("Parts"),
            Self::Structure => t("Structure"),
        }
    }
}

/// Rotation increment, per the checklist's recommended steps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RotationStep {
    #[default]
    Deg90,
    Deg45,
    Deg5,
    Deg1,
}

impl RotationStep {
    pub const ALL: [Self; 4] = [Self::Deg90, Self::Deg45, Self::Deg5, Self::Deg1];

    pub fn label(self) -> &'static str {
        match self {
            Self::Deg90 => "90°",
            Self::Deg45 => "45°",
            Self::Deg5 => "5°",
            Self::Deg1 => "1°",
        }
    }

    pub fn degrees(self) -> f32 {
        match self {
            Self::Deg90 => 90.0,
            Self::Deg45 => 45.0,
            Self::Deg5 => 5.0,
            Self::Deg1 => 1.0,
        }
    }
}

/// State behind the controls that are drawn but not yet connected.
///
/// Real state rather than dead literals, so the controls respond when you click
/// them — a design you cannot interact with tells you very little.
#[derive(Debug, Clone)]
pub struct Draft {
    /// The name being typed for a new or renamed assembly.
    pub submodel_name: String,
    /// The named palette the Palette tab shows.
    pub palette: usize,
    /// What the Palette tab's filter box holds.
    pub palette_filter: String,
    /// The name being typed for the shown palette, while renaming it.
    pub palette_rename: Option<String>,
    /// Put the cursor in the rename box the next time it is drawn.
    pub palette_rename_focus: bool,
    pub left_tab: LeftTab,
    /// Where the Parts tab's grid takes its parts from.
    pub source: crate::ui::parts::Source,
    /// The full colour picker, folded open under the colour section.
    pub more_colours: bool,
    /// The Structure tab's tree: filter, folds, rename.
    pub tree: crate::ui::structure::TreeState,
    /// The Structure tab is showing the reference images.
    pub references_open: bool,
    pub local_axis: bool,
    pub rotation_step: RotationStep,
    pub grid_studs: f32,
    pub snap: bool,
    pub collision: bool,
    pub show_grid: bool,
    pub submodels: Vec<String>,
    pub selected_submodel: usize,
    /// Reference images, §17: which plane is being edited.
    pub reference_plane: usize,
    /// What a calibration's two points really are apart, in studs.
    pub reference_known: f32,
}

impl Default for Draft {
    fn default() -> Self {
        Self {
            left_tab: LeftTab::default(),
            source: crate::ui::parts::Source::default(),
            more_colours: false,
            tree: crate::ui::structure::TreeState::default(),
            references_open: false,
            submodel_name: String::new(),
            palette: 0,
            palette_filter: String::new(),
            palette_rename: None,
            palette_rename_focus: false,
            local_axis: false,
            rotation_step: RotationStep::default(),
            grid_studs: 1.0,
            snap: true,
            collision: true,
            show_grid: true,
            submodels: vec!["Model".into()],
            selected_submodel: 0,
            reference_plane: 0,
            reference_known: 8.0,
        }
    }
}

/// Tabs across the top of a dock.
pub fn dock_tabs<T: PartialEq + Copy>(ui: &mut Ui, current: &mut T, tabs: &[T], label: fn(T) -> &'static str) {
    ui.horizontal(|ui| {
        for tab in tabs {
            if kit::selectable_label(ui, *current == *tab, label(*tab)).clicked() {
                *current = *tab;
            }
        }
    });
    kit::separator(ui);
}

/// Transform: numeric entry, axis space and rotation step.
/// The numeric transform panel — checklist §3.
///
/// `position` is in the units a builder uses: studs across, plates up. The
/// model itself stores whole LDU, and the inspector shows both, but a box
/// labelled "X 40" for a brick two studs over would be a lie about what the
/// grid is.
pub fn transform(
    ui: &mut Ui,
    chrome: &Chrome,
    draft: &mut Draft,
    position: Option<[f32; 3]>,
    rotation: Option<f32>,
) -> Option<TransformAction> {
    section(ui, t("transform"));
    let mut action = None;

    chrome.planned(ui, Tier::P1, |ui| {
        ui.horizontal(|ui| {
            kit::selectable_value(ui, &mut draft.local_axis, false, t("Global"));
            kit::selectable_value(ui, &mut draft.local_axis, true, t("Local"));
        });
    });

    ui.add_space(4.0);
    let mut xyz = position.unwrap_or([0.0; 3]);
    chrome.live(ui, |ui| {
        // Wrapped, and to two places: a selected part's three positions are
        // wider than the dock, and the dock grew to take them, moving the
        // viewport every time something was selected.
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(t("Pos")).color(crate::theme::ink_muted()).size(crate::theme::text::LABEL));
            let mut committed = false;
            for (index, label) in ["X", "Y", "Z"].into_iter().enumerate() {
                let unit = if label == "Y" { " pl" } else { " st" };
                let response = ui.add_enabled(
                    position.is_some(),
                    kit::DragValue::new(&mut xyz[index])
                        .max_decimals(2)
                        .prefix(format!("{label} "))
                        .suffix(unit)
                        .speed(if label == "Y" { 1.0 } else { draft.grid_studs }),
                )
                .tip(if label == "Y" { t("Height, in plates (3 plates = 1 brick)") } else { t("Position, in studs") })
                .disabled_tip(t("Select one or more parts first"));
                // **On commit, not on change.** A `DragValue` fires `changed`
                // for every pixel of a drag, and acting on that writes one
                // undo entry per pixel.
                committed |= response.drag_stopped() || response.lost_focus();
            }
            if committed {
                action = Some(TransformAction::SetPosition(xyz));
            }
        });
    });

    let mut degrees = rotation.unwrap_or(0.0);
    chrome.live(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new(t("Rot")).color(crate::theme::ink_muted()).size(crate::theme::text::LABEL));
            let response = ui.add_enabled(
                rotation.is_some(),
                kit::DragValue::new(&mut degrees).suffix("°").speed(90.0),
            )
            .tip(t("Turn about the vertical axis"))
            .disabled_tip(t("Select one or more parts first"));
            if response.drag_stopped() || response.lost_focus() {
                action = Some(TransformAction::SetRotation(degrees));
            }
        });
    });

    ui.add_space(4.0);
    ui.label(RichText::new("Step").color(crate::theme::ink_muted()).size(crate::theme::text::LABEL));
    // 45, 5 and 1 degrees are not on the build lattice: a part turned by one
    // of them becomes a free placement, which takes it out of the connection
    // engine's reach. That has to be a decision, not the side effect of
    // nudging a number.
    chrome.planned(ui, Tier::P1, |ui| {
        ui.horizontal_wrapped(|ui| {
            for step in RotationStep::ALL {
                kit::selectable_value(ui, &mut draft.rotation_step, step, step.label());
            }
        });
    });
    action
}

/// What the numeric panel asked for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TransformAction {
    /// Studs across, plates up, studs deep — the units the panel shows.
    SetPosition([f32; 3]),
    /// Degrees about Y. Snapped to a quarter turn by the caller, because that
    /// is all the lattice has.
    SetRotation(f32),
}

/// Selection menu — the checklist's section 2.
///
/// The modes are [`SelectBy::SIMPLE`], the same list the Edit menu, the
/// viewport's context menu and the command palette offer.
pub fn selection_menu(
    ui: &mut Ui,
    chrome: &Chrome,
    has_selection: bool,
) -> Option<SelectBy> {
    section(ui, t("select"));
    let mut action = None;
    chrome.live(ui, |ui| {
        for by in SelectBy::SIMPLE {
            let enabled = has_selection || !by.needs_seed();
            if ui
                .add_enabled(enabled, kit::Button::new(t(by.label())).min_size(egui::vec2(ui.available_width(), 20.0)))
                .disabled_tip(t("Select a part to start from first"))
                .clicked()
            {
                action = Some(by);
            }
        }
    });
    action
}

pub use litor_build::select::SelectBy;

/// What the submodel panel wants done.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SubmodelAction {
    /// Make this the assembly being worked on, or clear it when it is already.
    Focus(litor_model::SubmodelId),
    Isolate(bool),
    /// Make a new assembly, inside the one in focus when there is one.
    New,
    /// Rename the assembly in focus to what the box says.
    Rename,
    /// Put the selection into the assembly in focus.
    MoveSelection,
    /// Another instance of the assembly in focus, linked to it.
    DuplicateLinked,
    /// Stop the assembly in focus following its linked group.
    Release,
    /// Select every part of the assembly in focus.
    SelectInstance,
}

/// Reference images — checklist §17.
///
/// Three planes, because that is how a builder works from a photograph: one
/// looking at the front, one at the side, one from above. The controls are the
/// ones that make an image usable as a guide rather than a picture.
pub fn reference(
    ui: &mut Ui,
    chrome: &Chrome,
    draft: &mut Draft,
    refs: &mut crate::reference::References,
    measured: Option<f32>,
) -> Option<ReferenceAction> {
    use crate::reference::Plane;
    let mut action = None;
    super::section(ui, t("planes"));
    chrome.live(ui, |ui| {
        for (index, plane) in Plane::ALL.into_iter().enumerate() {
            ui.horizontal(|ui| {
                let active = draft.reference_plane == index;
                if kit::list_item(ui, active, plane.label()).clicked() {
                    draft.reference_plane = index;
                }
                if let Some(img) = refs.slot_mut(plane) {
                    kit::tick(ui, &mut img.visible, t("Shown"));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if refs.slot(plane).is_some() && kit::small_button(ui, t("Clear")).clicked() {
                        action = Some(ReferenceAction::Clear(plane));
                    }
                    if kit::small_button(ui, t("Load…")).tip(t("A JPG or PNG on this plane")).clicked() {
                        action = Some(ReferenceAction::Load(plane));
                    }
                });
            });
        }
    });
    let plane = Plane::ALL[draft.reference_plane.min(Plane::ALL.len() - 1)];
    match refs.slot(plane) {
        Some(img) => {
            let name = std::path::Path::new(&img.path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            super::empty_note(ui, &format!("{name} · {} × {} px", img.pixels.0, img.pixels.1));
        }
        None => super::empty_note(ui, t("JPG or PNG. Nothing loaded on this plane.")),
    }

    super::section(ui, t("placement"));
    let mut spare = crate::reference::ReferenceImage::new(plane, String::new(), (1, 1));
    let loaded = refs.slot(plane).is_some();
    let img = refs.slot_mut(plane).unwrap_or(&mut spare);
    let editable = loaded && !img.locked;
    chrome.live(ui, |ui| {
        ui.add_enabled_ui(editable, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(t("Centre")).color(crate::theme::ink_muted()).size(crate::theme::text::LABEL));
                for value in &mut img.centre {
                    ui.add(kit::DragValue::new(value).speed(1.0).suffix(" LDU"));
                }
            });
            ui.horizontal(|ui| {
                ui.label(RichText::new(t("Width")).color(crate::theme::ink_muted()).size(crate::theme::text::LABEL));
                let mut studs = img.width / litor_model::LDU_PER_STUD;
                if ui.add(kit::DragValue::new(&mut studs).range(1.0..=2000.0).speed(0.25).suffix(" stud")).changed() {
                    img.width = studs * litor_model::LDU_PER_STUD;
                }
                ui.label(RichText::new(t("Rotate")).color(crate::theme::ink_muted()).size(crate::theme::text::LABEL));
                ui.add(kit::DragValue::new(&mut img.rotation).range(-180.0..=180.0).speed(1.0).suffix("°"));
            });
            if plane == Plane::Custom {
                ui.add(kit::Slider::new(&mut img.turn, -180.0..=180.0).suffix("°").text(t("Turn")));
            }
        });
        ui.add_enabled_ui(loaded, |ui| {
            ui.add(kit::Slider::new(&mut img.opacity, 0.0..=1.0).text(t("Opacity")).show_value(false));
            kit::checkbox(ui, &mut img.locked, t("Lock"));
        });
    });

    super::section(ui, t("calibrate"));
    chrome.live(ui, |ui| {
        ui.add_enabled_ui(editable, |ui| {
            if kit::button(ui, t("Measure two points"))
                .tip(t("Click two points on the image whose real distance you know"))
                .clicked()
            {
                action = Some(ReferenceAction::Measure(plane));
            }
            ui.horizontal(|ui| {
                ui.label(RichText::new(t("Real length")).color(crate::theme::ink_muted()).size(crate::theme::text::LABEL));
                ui.add(kit::DragValue::new(&mut draft.reference_known).range(0.25..=1000.0).speed(0.25).suffix(" stud"));
            });
            if let Some(m) = measured {
                ui.label(RichText::new(tf("Measured {studs} studs", &[("studs", &format!("{:.1}", m / litor_model::LDU_PER_STUD))])).size(crate::theme::text::LABEL));
                if kit::button(ui, t("Apply")).clicked() {
                    action = Some(ReferenceAction::Calibrate(plane));
                }
            }
        });
    });
    super::empty_note(
        ui,
        t("A locked plane keeps its place — aligning a photo and building against it should not fight each other."),
    );
    action
}

/// What the reference panel asked for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ReferenceAction {
    Load(crate::reference::Plane),
    Clear(crate::reference::Plane),
    /// Start taking two clicks on this plane's image.
    Measure(crate::reference::Plane),
    /// Scale the image so the measured distance is the typed one.
    Calibrate(crate::reference::Plane),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotation_steps_run_from_coarse_to_fine() {
        let degrees: Vec<f32> = RotationStep::ALL.iter().map(|s| s.degrees()).collect();
        assert_eq!(degrees, vec![90.0, 45.0, 5.0, 1.0]);
        assert!(degrees.windows(2).all(|w| w[0] > w[1]));
    }

    #[test]
    fn the_draft_opens_on_the_parts_tab_with_snapping_on() {
        let draft = Draft::default();
        assert_eq!(draft.left_tab, LeftTab::Parts);
        assert!(draft.snap, "a brick editor with snapping off is a 3D editor");
        assert!(draft.collision);
    }

    #[test]
    fn the_left_dock_is_parts_or_structure() {
        let left: Vec<_> = LeftTab::ALL.iter().map(|t| t.label()).collect();
        assert_eq!(left, ["Parts", "Structure"]);
    }
}
