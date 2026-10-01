//! BUILD productivity: advanced selection, the viewport's context menu,
//! mirror and replace — the app side of `litor_build::{select, mirror,
//! replace}`.

use litor_build::select::{self, SelectBy};
use litor_model::PartInstanceId;

use super::command::{Axis, Command};
use super::{LitorApp, Shown, Tab};

impl LitorApp {
    /// The rig as the model stands now, read afresh only when the model has
    /// changed since `self.rig` was.
    ///
    /// Not stored back: rebuilding `self.rig` forgets the pose, and asking
    /// "what is connected to this" must not unpose the model.
    pub(super) fn current_rig(&self) -> std::borrow::Cow<'_, litor_build::rig::Rig> {
        if self.rig_at == self.workspace.revision() {
            std::borrow::Cow::Borrowed(&self.rig)
        } else {
            std::borrow::Cow::Owned(self.workspace.rig_edited(&self.catalog, self.held_part, &self.rig_edits))
        }
    }

    /// Select everything like what is already selected.
    ///
    /// Modes that ask about the selection add to it, so a seed is never
    /// dropped; modes that do not — visible, hidden, a step range — replace
    /// it, because what was selected has nothing to do with the answer.
    pub(super) fn grow_selection(&mut self, by: SelectBy) {
        let seeds: Vec<PartInstanceId> = self.selection.iter().collect();
        let rig = by.needs_rig().then(|| self.current_rig());
        let found = select::select(self.workspace.model(), rig.as_deref(), &seeds, by);
        drop(rig);
        let model = self.workspace.model();
        // What is not on screen is not selected — except when hidden parts
        // are exactly what was asked for.
        let found: Vec<PartInstanceId> = if by == SelectBy::Hidden {
            found
        } else {
            found
                .into_iter()
                .filter(|id| model.get(*id).is_some_and(|i| matches!(self.shown(i), Shown::Solid)))
                .collect()
        };
        if !by.needs_seed() {
            self.selection.clear();
        }
        self.selection.extend(found.iter().copied());
        self.status = format!("{} — {} parts selected.", by.label(), self.selection.len());
    }

    /// Right-click on a part that is not selected selects it, so the menu
    /// that opens is about what was clicked.
    pub(super) fn select_for_context(&mut self, hit: Option<PartInstanceId>) {
        if let Some(id) = hit
            && !self.selection.contains(id)
        {
            self.selection.set_one(Some(id));
        }
    }

    /// The viewport's right-click menu.
    pub(super) fn context_menu(&mut self, ui: &mut egui::Ui) {
        let mut pressed: Option<Command> = None;
        let mut item = |app: &Self, ui: &mut egui::Ui, command: Command| {
            if app.command_item(ui, command) {
                pressed = Some(command);
                ui.close();
            }
        };
        ui.menu_button("Select", |ui| {
            for by in SelectBy::SIMPLE {
                item(self, ui, Command::Select(by));
            }
            item(self, ui, Command::SelectThroughStep);
        });
        if self.tab == Tab::Build {
            ui.menu_button("Mirror", |ui| {
                for axis in Axis::ALL {
                    item(self, ui, Command::MirrorCopy(axis));
                }
                ui.separator();
                for axis in Axis::ALL {
                    item(self, ui, Command::MirrorInPlace(axis));
                }
            });
            item(self, ui, Command::Replace);
            ui.separator();
            item(self, ui, Command::Duplicate);
            item(self, ui, Command::Copy);
            item(self, ui, Command::Delete);
        }
        ui.separator();
        item(self, ui, Command::Hide);
        item(self, ui, Command::Isolate);
        item(self, ui, Command::ShowAll);
        item(self, ui, Command::FrameModel);
        if let Some(command) = pressed {
            self.run(command);
        }
    }

    pub(super) fn mirror_selection(&mut self, axis: Axis, copy: bool) {
        let _ = (axis, copy);
        self.status = "Mirror is not wired up yet.".into();
    }

    pub(super) fn open_replace(&mut self) {
        self.status = "Replace is not wired up yet.".into();
    }
}
