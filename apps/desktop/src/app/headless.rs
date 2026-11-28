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
}
