//! BUILD workspace chrome.
//!
//! Section 1 and 32 of the parity checklist. The part browser, the colour
//! palette and the tools that are wired up live in `app.rs`; everything here is
//! the surrounding structure — transform, selection, submodels, steps — most of
//! which is drawn but not yet connected.

use egui::{RichText, Ui};

use super::{Chrome, Tier, section};

/// What the left panel is showing. The left panel is where things are
/// found (UI_STRUCTURE §2.3), so these are the kinds of thing a builder looks
/// for, grouped by why: something to add, the model's own structure, a guide.
///
/// The right panel has no list of its own any more: it is the inspector, and
/// steps and submodels — things to find, not properties — moved here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LeftTab {
    #[default]
    Parts,
    Favourites,
    Recent,
    Collection,
    Structure,
    Steps,
    Reference,
}

impl LeftTab {
    pub const ALL: [Self; 7] = [
        Self::Parts,
        Self::Favourites,
        Self::Recent,
        Self::Collection,
        Self::Structure,
        Self::Steps,
        Self::Reference,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Parts => "Parts",
            Self::Favourites => "Favorites",
            Self::Recent => "Recent",
            Self::Collection => "Collection",
            Self::Structure => "Structure",
            Self::Steps => "Steps",
            Self::Reference => "Reference",
        }
    }

    /// The heading it sits under.
    pub fn group(self) -> &'static str {
        match self {
            Self::Parts | Self::Favourites | Self::Recent | Self::Collection => "ADD",
            Self::Structure | Self::Steps => "SCENE",
            Self::Reference => "GUIDE",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Self::Parts => "Every part in the library: pick one to place it",
            Self::Favourites => "Parts and colours you pinned, and your palettes",
            Self::Recent => "Parts you picked up lately, and what this model uses",
            Self::Collection => "Build from the parts you own",
            Self::Structure => "The model's assemblies (submodels)",
            Self::Steps => "The build, step by step",
            Self::Reference => "Images to build over",
        }
    }
}

/// The left panel's list of places: a heading per group, the places in it
/// as one wrapped row of chips. Returns whether the choice changed.
pub fn find_nav(ui: &mut Ui, current: &mut LeftTab) -> bool {
    let mut changed = false;
    // Drawn per group so each group's chips wrap together under its heading.
    let mut first = true;
    for heading in ["ADD", "SCENE", "GUIDE"] {
        if !first {
            ui.add_space(crate::theme::space::XS);
        }
        first = false;
        ui.label(RichText::new(heading).size(crate::theme::text::LABEL).color(super::MUTED));
        ui.horizontal_wrapped(|ui| {
            for tab in LeftTab::ALL.into_iter().filter(|t| t.group() == heading) {
                if ui
                    .selectable_label(*current == tab, tab.label())
                    .on_hover_text(tab.hint())
                    .clicked()
                {
                    changed |= *current != tab;
                    *current = tab;
                }
            }
        });
    }
    changed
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
            if ui.selectable_label(*current == *tab, label(*tab)).clicked() {
                *current = *tab;
            }
        }
    });
    ui.separator();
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
    section(ui, "transform");
    let mut action = None;

    chrome.planned(ui, Tier::P1, |ui| {
        ui.horizontal(|ui| {
            ui.selectable_value(&mut draft.local_axis, false, "Global");
            ui.selectable_value(&mut draft.local_axis, true, "Local");
        });
    });

    ui.add_space(4.0);
    let mut xyz = position.unwrap_or([0.0; 3]);
    chrome.live(ui, |ui| {
        // Wrapped, and to two places: a selected part's three positions are
        // wider than the dock, and the dock grew to take them, moving the
        // viewport every time something was selected.
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Pos").color(super::MUTED).size(crate::theme::text::LABEL));
            let mut committed = false;
            for (index, label) in ["X", "Y", "Z"].into_iter().enumerate() {
                let unit = if label == "Y" { " pl" } else { " st" };
                let response = ui.add_enabled(
                    position.is_some(),
                    egui::DragValue::new(&mut xyz[index])
                        .max_decimals(2)
                        .prefix(format!("{label} "))
                        .suffix(unit)
                        .speed(if label == "Y" { 1.0 } else { draft.grid_studs }),
                )
                .on_hover_text(if label == "Y" { "Height, in plates (3 plates = 1 brick)" } else { "Position, in studs" })
                .on_disabled_hover_text("Select one or more parts first");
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
            ui.label(RichText::new("Rot").color(super::MUTED).size(crate::theme::text::LABEL));
            let response = ui.add_enabled(
                rotation.is_some(),
                egui::DragValue::new(&mut degrees).suffix("°").speed(90.0),
            )
            .on_hover_text("Turn about the vertical axis")
            .on_disabled_hover_text("Select one or more parts first");
            if response.drag_stopped() || response.lost_focus() {
                action = Some(TransformAction::SetRotation(degrees));
            }
        });
    });

    ui.add_space(4.0);
    ui.label(RichText::new("Step").color(super::MUTED).size(crate::theme::text::LABEL));
    // 45, 5 and 1 degrees are not on the build lattice: a part turned by one
    // of them becomes a free placement, which takes it out of the connection
    // engine's reach. That has to be a decision, not the side effect of
    // nudging a number.
    chrome.planned(ui, Tier::P1, |ui| {
        ui.horizontal_wrapped(|ui| {
            for step in RotationStep::ALL {
                ui.selectable_value(&mut draft.rotation_step, step, step.label());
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
    section(ui, "select");
    let mut action = None;
    chrome.live(ui, |ui| {
        for by in SelectBy::SIMPLE {
            let enabled = has_selection || !by.needs_seed();
            if ui
                .add_enabled(enabled, egui::Button::new(by.label()).min_size(egui::vec2(ui.available_width(), 20.0)))
                .on_disabled_hover_text("Select a part to start from first")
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

/// Submodel tree — checklist section 11.
///
/// The real assemblies now, read from the model: an `.mpd` or an `.io` is
/// built out of them, and flattening the tree on import threw away the
/// structure its author worked in.
pub fn submodels(
    ui: &mut Ui,
    chrome: &Chrome,
    model: &litor_model::Model,
    active: Option<litor_model::SubmodelId>,
    isolate: bool,
    name: &mut String,
    has_selection: bool,
) -> Option<SubmodelAction> {
    let mut action = None;

    section(ui, "submodels");
    chrome.live(ui, |ui| {
        ui.horizontal(|ui| {
            if ui
                .button("New")
                .on_hover_text("A new assembly, inside the one in focus")
                .clicked()
            {
                action = Some(SubmodelAction::New);
            }
            if ui
                .add_enabled(active.is_some(), egui::Button::new("Rename"))
                .on_hover_text("Rename the assembly in focus to the name typed below")
                .on_disabled_hover_text("Pick an assembly in the list first")
                .clicked()
            {
                action = Some(SubmodelAction::Rename);
            }
            if ui
                .add_enabled(active.is_some() && has_selection, egui::Button::new("Move here"))
                .on_hover_text("Put the selected parts into the assembly in focus")
                .on_disabled_hover_text(if active.is_none() {
                    "Pick an assembly in the list first"
                } else {
                    "Select one or more parts first"
                })
                .clicked()
            {
                action = Some(SubmodelAction::MoveSelection);
            }
        });
        ui.add(
            egui::TextEdit::singleline(name)
                .hint_text("Assembly name")
                .desired_width(ui.available_width()),
        );
    });
    let linked = active.and_then(|id| model.submodel(id)).is_some_and(|s| s.link.is_some());
    let real = active.is_some_and(|id| id != litor_model::SubmodelId::ROOT);
    chrome.live(ui, |ui| {
        ui.horizontal(|ui| {
            if ui
                .add_enabled(real, egui::Button::new("Duplicate linked"))
                .on_hover_text("Another copy of this assembly beside it; an edit to either is made to both")
                .on_disabled_hover_text("Pick an assembly in the list first — the whole model cannot be copied this way")
                .clicked()
            {
                action = Some(SubmodelAction::DuplicateLinked);
            }
            if ui
                .add_enabled(linked, egui::Button::new("Release"))
                .on_hover_text("Keep the parts, stop following the other instances")
                .on_disabled_hover_text("Only for an assembly made with Duplicate linked")
                .clicked()
            {
                action = Some(SubmodelAction::Release);
            }
        });
        if ui
            .add_enabled(active.is_some(), egui::Button::new("Select instance"))
            .on_hover_text("Select every part in this assembly — then move it, or hide it")
            .on_disabled_hover_text("Pick an assembly in the list first")
            .clicked()
        {
            action = Some(SubmodelAction::SelectInstance);
        }
    });

    ui.add_space(4.0);
    chrome.live(ui, |ui| {
        let mut isolate = isolate;
        if ui
            .checkbox(&mut isolate, "Show only the selected assembly")
            .on_hover_text("The rest of the model stays visible, faded")
            .changed()
        {
            action = Some(SubmodelAction::Isolate(isolate));
        }
    });

    ui.add_space(2.0);
    let tree = model.submodel_tree();
    chrome.live(ui, |ui| {
        egui::ScrollArea::vertical()
            .id_salt("litor.submodels")
            .max_height((ui.available_height() - 40.0).max(120.0))
            .show(ui, |ui| {
                // Rows end at the dock's edge. Indented long names used to
                // make the list wider than the dock, and the dock then laid
                // itself out past the viewport's edge, which hid its left side.
                let width = ui.available_width();
                ui.set_max_width(width);
                for (id, depth) in &tree {
                    let Some(sub) = model.submodel(*id) else { continue };
                    let parts = model.parts_in(*id);
                    ui.horizontal(|ui| {
                        ui.set_max_width(width);
                        ui.add_space(*depth as f32 * 12.0);
                        let mut label = if parts == 0 {
                            sub.name.clone()
                        } else {
                            format!("{}  ·  {parts}", sub.name)
                        };
                        if let Some(link) = sub.link {
                            label.push_str(&format!("  ·  linked ×{}", model.link_members(link.group).len()));
                        }
                        let row = ui
                            .add(egui::Button::selectable(active == Some(*id), label.clone()).truncate())
                            .on_hover_text(label);
                        if row.clicked() {
                            action = Some(SubmodelAction::Focus(*id));
                        }
                    });
                }
            });
    });

    if tree.len() == 1 {
        super::empty_note(ui, "A model is one submodel until you make another.");
    }
    action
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
    super::section(ui, "planes");
    chrome.live(ui, |ui| {
        for (index, plane) in Plane::ALL.into_iter().enumerate() {
            ui.horizontal(|ui| {
                let active = draft.reference_plane == index;
                if ui.selectable_label(active, plane.label()).clicked() {
                    draft.reference_plane = index;
                }
                if let Some(img) = refs.slot_mut(plane) {
                    ui.checkbox(&mut img.visible, "").on_hover_text("Shown");
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if refs.slot(plane).is_some() && ui.small_button("Clear").clicked() {
                        action = Some(ReferenceAction::Clear(plane));
                    }
                    if ui.small_button("Load…").on_hover_text("A JPG or PNG on this plane").clicked() {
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
        None => super::empty_note(ui, "JPG or PNG. Nothing loaded on this plane."),
    }

    super::section(ui, "placement");
    let mut spare = crate::reference::ReferenceImage::new(plane, String::new(), (1, 1));
    let loaded = refs.slot(plane).is_some();
    let img = refs.slot_mut(plane).unwrap_or(&mut spare);
    let editable = loaded && !img.locked;
    chrome.live(ui, |ui| {
        ui.add_enabled_ui(editable, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Centre").color(super::MUTED).size(crate::theme::text::LABEL));
                for value in &mut img.centre {
                    ui.add(egui::DragValue::new(value).speed(1.0).suffix(" LDU"));
                }
            });
            ui.horizontal(|ui| {
                ui.label(RichText::new("Width").color(super::MUTED).size(crate::theme::text::LABEL));
                let mut studs = img.width / litor_model::LDU_PER_STUD;
                if ui.add(egui::DragValue::new(&mut studs).range(1.0..=2000.0).speed(0.25).suffix(" stud")).changed() {
                    img.width = studs * litor_model::LDU_PER_STUD;
                }
                ui.label(RichText::new("Rotate").color(super::MUTED).size(crate::theme::text::LABEL));
                ui.add(egui::DragValue::new(&mut img.rotation).range(-180.0..=180.0).speed(1.0).suffix("°"));
            });
            if plane == Plane::Custom {
                ui.add(egui::Slider::new(&mut img.turn, -180.0..=180.0).suffix("°").text("Turn"));
            }
        });
        ui.add_enabled_ui(loaded, |ui| {
            ui.add(egui::Slider::new(&mut img.opacity, 0.0..=1.0).text("Opacity").show_value(false));
            ui.checkbox(&mut img.locked, "Lock");
        });
    });

    super::section(ui, "calibrate");
    chrome.live(ui, |ui| {
        ui.add_enabled_ui(editable, |ui| {
            if ui
                .button("Measure two points")
                .on_hover_text("Click two points on the image whose real distance you know")
                .clicked()
            {
                action = Some(ReferenceAction::Measure(plane));
            }
            ui.horizontal(|ui| {
                ui.label(RichText::new("Real length").color(super::MUTED).size(crate::theme::text::LABEL));
                ui.add(egui::DragValue::new(&mut draft.reference_known).range(0.25..=1000.0).speed(0.25).suffix(" stud"));
            });
            if let Some(m) = measured {
                ui.label(RichText::new(format!("Measured {:.1} studs", m / litor_model::LDU_PER_STUD)).size(crate::theme::text::LABEL));
                if ui.button("Apply").clicked() {
                    action = Some(ReferenceAction::Calibrate(plane));
                }
            }
        });
    });
    super::empty_note(
        ui,
        "A locked plane keeps its place — aligning a photo and building against it \
         should not fight each other.",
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
    fn every_dock_tab_has_a_distinct_name() {
        let left: std::collections::HashSet<_> = LeftTab::ALL.iter().map(|t| t.label()).collect();
        assert_eq!(left.len(), LeftTab::ALL.len());
        // Every place is under one of the three headings the nav draws.
        assert!(LeftTab::ALL.iter().all(|t| ["ADD", "SCENE", "GUIDE"].contains(&t.group())));
    }
}
