//! For headless screenshots only: the handful of state changes
//! `examples/screens.rs` needs to put the app into each screen it captures,
//! without a pointer to click with.
//!
//! Each one goes through what the UI itself calls, so a screenshot shows the
//! state a person would reach, not one assembled behind the app's back.
//! Nothing in the app calls these.

use std::path::Path;

use crate::ui::build::LeftTab;
use crate::ui::inspector::Tab as DockTab;

use super::command::Command;
use super::shell::BottomTab;
use super::LitorApp;

#[doc(hidden)]
impl LitorApp {
    /// The LDraw library has been read and swapped in.
    pub fn headless_catalog_ready(&self) -> bool {
        self.loading.is_none()
    }

    /// Mark the welcome tour and every concept card as seen, so they do not
    /// cover the workspace being captured.
    pub fn headless_skip_tips(&mut self) {
        let tips = &mut self.settings.general.tips;
        tips.tour_done = true;
        tips.connections = true;
        tips.rig = true;
        tips.analyze = true;
        tips.steps = true;
        tips.sharing = true;
    }

    /// Open the sample model, as Home's sample button does.
    pub fn headless_load_sample(&mut self) {
        self.load_demo();
    }

    /// Select the `index`th part of the model, as a click on it would.
    pub fn headless_select_part(&mut self, index: usize) {
        let id = self.workspace.model().iter().nth(index).map(|p| p.id);
        self.selection.set_one(id);
    }

    /// Run a named command, as the palette or a shortcut does.
    pub fn headless_command(&mut self, command: Command) {
        self.run(command);
    }

    /// Open the bottom panel of the current workspace on `which`.
    pub fn headless_bottom_tab(&mut self, which: BottomTab) {
        self.shell.show(self.tab, which);
    }

    /// Put BUILD's left and right docks on these tabs.
    pub fn headless_build_docks(&mut self, left: LeftTab, right: DockTab) {
        self.build_draft.left_tab = left;
        self.inspector.state.tab = right;
    }

    /// Read a model file into the Import preview, as Import… does after its
    /// file dialog.
    pub fn headless_preview_import(&mut self, path: &Path) {
        self.preview_import(path);
    }

    /// INSTRUCTIONS: press a button on the documents page.
    pub fn headless_manual(&mut self, action: crate::ui::instructions::DocsAction) {
        self.manual_docs_action(action);
    }

    /// INSTRUCTIONS: press a button in the document bar.
    pub fn headless_manual_bar(&mut self, action: crate::ui::instructions::BarAction) {
        self.manual_bar_action(action);
    }

    /// INSTRUCTIONS: click a page in the list, then a block on it.
    pub fn headless_manual_pick(&mut self, page: usize, block: Option<usize>) {
        self.manual_pick(page, block);
    }

    /// Move a step to another place in the build, as dragging it does.
    pub fn headless_move_step(&mut self, from: usize, to: usize) {
        if let Some(id) = self.workspace.model().steps().get(from).map(|s| s.id) {
            self.apply_step_action(super::steps_panel::StepAction::Move(id, to));
        }
    }

    /// Go to the `index`th step, as clicking it in a list does.
    pub fn headless_go_to_step(&mut self, index: usize) {
        if let Some(id) = self.workspace.model().steps().get(index).map(|s| s.id) {
            if self.tab == super::Tab::Instructions {
                self.manual_go_to_step(id);
            } else {
                self.go_to_step(id);
            }
        }
    }

    /// Split the `index`th step in two, as the outline's Split does.
    pub fn headless_split_step(&mut self, index: usize) {
        self.headless_go_to_step(index);
        self.manual_split();
    }
}
