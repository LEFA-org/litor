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

    /// Draw the window furniture of `chrome` rather than this machine's, so
    /// a Mac can capture the Windows title bar.
    pub fn headless_window_chrome(&mut self, chrome: super::window_frame::WindowChrome) {
        self.window_chrome = chrome;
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

    /// Open Preferences on Input's shortcut table.
    pub fn headless_preferences_input(&mut self) {
        self.settings_window.open = true;
        self.settings_window.section = crate::ui::settings::Section::Input;
    }

    /// Click `command`'s key in Input and press `key` with `modifiers`, as
    /// the recorder hears it.
    pub fn headless_record_key(&mut self, command: Command, key: egui::Key, modifiers: egui::Modifiers) {
        let keys = &mut self.settings_window.keys;
        keys.start(command);
        keys.press(&mut self.settings.shortcuts, key, modifiers, crate::i18n::platform());
    }

    /// Open the bottom panel of the current workspace on `which`.
    pub fn headless_bottom_tab(&mut self, which: BottomTab) {
        self.shell.show(self.tab, which);
    }

    /// Set what the selected part weighs, as typing it into the inspector's
    /// Weight row and pressing Enter does.
    pub fn headless_set_selected_weight(&mut self, grams: f32) {
        let part = self.selection.primary().and_then(|id| self.workspace.model().get(id)).map(|i| i.part);
        if let Some(part) = part {
            self.weight_action(part, crate::ui::inspector::WeightAction::Set(grams));
        }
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

    /// INSTRUCTIONS: choose a tool, then put a block on the `page`th page as
    /// a drag from `from` to `to` (millimetres) would; words are typed in.
    pub fn headless_manual_put(
        &mut self,
        page: usize,
        tool: crate::ui::instructions::PageTool,
        from: [f32; 2],
        to: [f32; 2],
        words: Option<&str>,
    ) {
        self.manual_tool(tool);
        let rect = litor_build::instructions::RectMm::new(
            from[0].min(to[0]),
            from[1].min(to[1]),
            (from[0] - to[0]).abs(),
            (from[1] - to[1]).abs(),
        );
        self.manual_put(page, tool, rect, from, to);
        if let Some(words) = words {
            self.manual_type(words);
        }
    }

    /// Save the project to `path`, as Save As does after its dialog.
    pub fn headless_save_to(&mut self, path: &Path) {
        self.save_to(path);
    }

    /// INSTRUCTIONS: open Page setup.
    pub fn headless_manual_setup(&mut self) {
        self.manual_open_setup();
    }

    /// INSTRUCTIONS: open a picture's orbit view.
    pub fn headless_manual_camera(&mut self, page: usize, block: usize) {
        self.manual_open_camera(page, block);
    }

    /// INSTRUCTIONS: open the export dialog with its file going to `path`.
    pub fn headless_manual_export(
        &mut self,
        path: &Path,
        format: crate::ui::instructions_print::ExportFormat,
        quality: crate::ui::instructions_print::Quality,
        pages: Option<(usize, usize)>,
    ) {
        self.manual_export_to(path, format, quality, pages);
    }

    /// INSTRUCTIONS: run the export dialog's Export to the end.
    pub fn headless_manual_export_run(&mut self) -> Result<std::path::PathBuf, String> {
        self.manual_export_run()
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
