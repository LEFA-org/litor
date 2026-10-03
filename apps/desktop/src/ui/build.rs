//! BUILD workspace chrome.
//!
//! Section 1 and 32 of the parity checklist. The part browser, the colour
//! palette and the tools that are wired up live in `app.rs`; everything here is
//! the surrounding structure — transform, selection, submodels, steps — most of
//! which is drawn but not yet connected.

use egui::{RichText, Ui};

use super::{Chrome, Tier, section};

/// Which tab the left dock shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LeftTab {
    #[default]
    Parts,
    Palette,
    Collection,
    Reference,
}

impl LeftTab {
    pub const ALL: [Self; 4] =
        [Self::Parts, Self::Palette, Self::Collection, Self::Reference];

    pub fn label(self) -> &'static str {
        match self {
            Self::Parts => "Parts",
            Self::Palette => "Palette",
            Self::Collection => "Collection",
            Self::Reference => "Reference",
        }
    }
}

/// Which tab the right dock shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RightTab {
    #[default]
    Inspector,
    Submodels,
    Steps,
}

impl RightTab {
    pub const ALL: [Self; 3] = [Self::Inspector, Self::Submodels, Self::Steps];

    pub fn label(self) -> &'static str {
        match self {
            Self::Inspector => "Inspector",
            Self::Submodels => "Submodels",
            Self::Steps => "Steps",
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
    pub left_tab: LeftTab,
    pub right_tab: RightTab,
    pub local_axis: bool,
    pub rotation_step: RotationStep,
    pub grid_studs: f32,
    pub snap: bool,
    pub collision: bool,
    pub show_grid: bool,
    pub submodels: Vec<String>,
    pub selected_submodel: usize,
    /// Reference images, §17: which plane is being edited and how it sits.
    pub reference_plane: usize,
    pub reference_offset: [f32; 2],
    pub reference_scale: f32,
    pub reference_rotation: f32,
    pub reference_opacity: f32,
    pub reference_locked: bool,
}

impl Default for Draft {
    fn default() -> Self {
        Self {
            left_tab: LeftTab::default(),
            right_tab: RightTab::default(),
            submodel_name: String::new(),
            palette: 0,
            local_axis: false,
            rotation_step: RotationStep::default(),
            grid_studs: 1.0,
            snap: true,
            collision: true,
            show_grid: true,
            submodels: vec!["Model".into()],
            selected_submodel: 0,
            reference_plane: 0,
            reference_offset: [0.0, 0.0],
            reference_scale: 1.0,
            reference_rotation: 0.0,
            reference_opacity: 0.5,
            reference_locked: true,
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
        ui.horizontal(|ui| {
            ui.label(RichText::new("Pos").color(super::MUTED).size(11.0));
            let mut committed = false;
            for (index, label) in ["X", "Y", "Z"].into_iter().enumerate() {
                let unit = if label == "Y" { " pl" } else { " st" };
                let response = ui.add_enabled(
                    position.is_some(),
                    egui::DragValue::new(&mut xyz[index])
                        .prefix(format!("{label} "))
                        .suffix(unit)
                        .speed(if label == "Y" { 1.0 } else { draft.grid_studs }),
                );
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
            ui.label(RichText::new("Rot").color(super::MUTED).size(11.0));
            let response = ui.add_enabled(
                rotation.is_some(),
                egui::DragValue::new(&mut degrees).suffix("°").speed(90.0),
            );
            if response.drag_stopped() || response.lost_focus() {
                action = Some(TransformAction::SetRotation(degrees));
            }
        });
    });

    ui.add_space(4.0);
    ui.label(RichText::new("Step").color(super::MUTED).size(11.0));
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
                .clicked()
            {
                action = Some(SubmodelAction::Rename);
            }
            if ui
                .add_enabled(active.is_some() && has_selection, egui::Button::new("Move here"))
                .on_hover_text("Put the selected parts into the assembly in focus")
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
                .clicked()
            {
                action = Some(SubmodelAction::DuplicateLinked);
            }
            if ui
                .add_enabled(linked, egui::Button::new("Release"))
                .on_hover_text("Keep the parts, stop following the other instances")
                .clicked()
            {
                action = Some(SubmodelAction::Release);
            }
        });
        if ui
            .add_enabled(active.is_some(), egui::Button::new("Select instance"))
            .on_hover_text("Select every part in this assembly — then move it, or hide it")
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
                for (id, depth) in &tree {
                    let Some(sub) = model.submodel(*id) else { continue };
                    let parts = model.parts_in(*id);
                    ui.horizontal(|ui| {
                        ui.add_space(*depth as f32 * 12.0);
                        let mut label = if parts == 0 {
                            sub.name.clone()
                        } else {
                            format!("{}  ·  {parts}", sub.name)
                        };
                        if let Some(link) = sub.link {
                            label.push_str(&format!("  ·  linked ×{}", model.link_members(link.group).len()));
                        }
                        if ui.selectable_label(active == Some(*id), label).clicked() {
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
pub fn reference(ui: &mut Ui, chrome: &Chrome, draft: &mut Draft) {
    super::section(ui, "planes");
    for (index, plane) in ["Front", "Side", "Top"].into_iter().enumerate() {
        chrome.planned(ui, Tier::P1, |ui| {
            ui.horizontal(|ui| {
                let active = draft.reference_plane == index;
                if ui.selectable_label(active, plane).clicked() {
                    draft.reference_plane = index;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let _ = ui.small_button("Load…");
                    let _ = ui.small_button("Clear");
                });
            });
        });
    }
    super::empty_note(ui, "JPG or PNG. Nothing loaded yet.");

    super::section(ui, "placement");
    chrome.planned(ui, Tier::P1, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Offset").color(super::MUTED).size(11.0));
            for value in &mut draft.reference_offset {
                ui.add(egui::DragValue::new(value).speed(0.5).suffix(" stud"));
            }
        });
        ui.horizontal(|ui| {
            ui.label(RichText::new("Scale").color(super::MUTED).size(11.0));
            ui.add(
                egui::DragValue::new(&mut draft.reference_scale)
                    .range(0.05..=20.0)
                    .speed(0.01),
            );
            ui.label(RichText::new("Rotate").color(super::MUTED).size(11.0));
            ui.add(
                egui::DragValue::new(&mut draft.reference_rotation)
                    .range(-180.0..=180.0)
                    .speed(1.0)
                    .suffix("°"),
            );
        });
        ui.add(
            egui::Slider::new(&mut draft.reference_opacity, 0.0..=1.0)
                .text("Opacity")
                .show_value(false),
        );
        ui.checkbox(&mut draft.reference_locked, "Lock");
    });
    super::empty_note(
        ui,
        "A locked plane stays put when you drag in the viewport — otherwise \
         aligning a photo and building against it fight each other.",
    );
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
        assert_eq!(draft.right_tab, RightTab::Inspector);
        assert!(draft.snap, "a brick editor with snapping off is a 3D editor");
        assert!(draft.collision);
    }

    #[test]
    fn every_dock_tab_has_a_distinct_name() {
        let left: std::collections::HashSet<_> = LeftTab::ALL.iter().map(|t| t.label()).collect();
        assert_eq!(left.len(), LeftTab::ALL.len());
        let right: std::collections::HashSet<_> = RightTab::ALL.iter().map(|t| t.label()).collect();
        assert_eq!(right.len(), RightTab::ALL.len());
    }
}
