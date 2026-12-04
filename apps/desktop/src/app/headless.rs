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

    /// Keep LEFA tokens in memory: a capture never touches this machine's
    /// keychain, and never shows what it holds or why it could not be read.
    pub fn headless_without_keychain(&mut self) {
        self.lefa.without_keychain();
    }

    /// Keep LEFA tokens in `store`, before the first frame: a test hands in
    /// one that counts, or refuses, to prove what launch asks of it.
    pub fn headless_token_store(&mut self, store: litor_lefa::TokenStore) {
        self.lefa.set_store(store);
    }

    /// Use `gate` for Online AI, before the first frame: a test hands in one
    /// that talks to a stand-in on this computer, or counts what is asked of
    /// the keychain.
    pub fn headless_ai_gate(&mut self, gate: litor_ai::AiGate) {
        self.ai = super::ai::AiState::with_gate(gate);
    }

    /// Change Online AI's preferences, as its page does.
    pub fn headless_ai_settings(&mut self, change: impl FnOnce(&mut litor_ai::Settings)) {
        change(&mut self.settings.ai);
    }

    /// A photograph was chosen (or dropped): prepare it and show the step
    /// that waits for Send.
    pub fn headless_ai_open_photo(&mut self, path: &Path) {
        self.ai_open_photo(path.to_path_buf());
    }

    /// Where the photo step is: `none`, `preparing`, `preview`, `sending`
    /// or `failed`.
    pub fn headless_ai_stage(&self) -> &'static str {
        use super::ai::PhotoFlow;
        match &self.ai.photo {
            None => "none",
            Some(PhotoFlow::Preparing { .. }) => "preparing",
            Some(PhotoFlow::Preview(_)) => "preview",
            Some(PhotoFlow::Sending { .. }) => "sending",
            Some(PhotoFlow::Offer(_)) => "offer",
            Some(PhotoFlow::Checking { .. }) => "checking",
            Some(PhotoFlow::Failed { .. }) => "failed",
        }
    }

    /// The part numbers a photograph's matches show, in order.
    pub fn headless_ai_matches(&self) -> Vec<String> {
        self.ai
            .matches
            .as_ref()
            .map(|m| m.list.iter().map(|p| self.catalog.designation(p.part).to_owned()).collect())
            .unwrap_or_default()
    }

    /// The library parts on the sheet that is offered or being checked, in
    /// cell order.
    pub fn headless_ai_pool(&self) -> Vec<String> {
        use super::ai::PhotoFlow;
        match &self.ai.photo {
            Some(PhotoFlow::Offer(o) | PhotoFlow::Checking { offer: o, .. }) => o.pool.iter().map(|p| self.catalog.designation(*p).to_owned()).collect(),
            _ => Vec::new(),
        }
    }

    /// The library's names of those parts, in cell order.
    pub fn headless_ai_pool_names(&self) -> Vec<String> {
        use super::ai::PhotoFlow;
        match &self.ai.photo {
            Some(PhotoFlow::Offer(o) | PhotoFlow::Checking { offer: o, .. }) => litor_ai::verify::listed_names(&o.pool.iter().map(|p| self.catalog.description(*p).to_owned()).collect::<Vec<_>>()),
            _ => Vec::new(),
        }
    }

    /// How the picture check went: `none`, `not-offered`, `skipped`, `done`,
    /// `none-fit` or `failed`.
    pub fn headless_ai_checked(&self) -> &'static str {
        use super::ai::Checked;
        match self.ai.matches.as_ref().map(|m| &m.checked) {
            None => "none",
            Some(Checked::NotOffered(_)) => "not-offered",
            Some(Checked::Skipped) => "skipped",
            Some(Checked::Done { .. }) => "done",
            Some(Checked::NoneFit { .. }) => "none-fit",
            Some(Checked::Failed(_)) => "failed",
        }
    }

    /// The audit log, as `feature · bytes · outcome`: never what was sent.
    pub fn headless_ai_log(&self) -> Vec<String> {
        self.ai.gate.audit_log().iter().map(|e| format!("{} · {} · {}", e.feature, e.bytes, e.outcome)).collect()
    }

    /// What the search is running: the rewrite when one stands beside the
    /// typed words, else those.
    pub fn headless_effective_query(&self) -> String {
        self.effective_query()
    }

    /// Whether anything is selected in the model.
    pub fn headless_selection_len(&self) -> usize {
        self.selection.len()
    }

    /// Open Preferences on the AI page.
    pub fn headless_preferences_ai(&mut self) {
        self.open_ai_preferences();
    }

    /// What was typed in the AI page's key field, as if typed.
    pub fn headless_ai_type_key(&mut self, text: &str) {
        self.settings_window.ai_key.0 = text.to_owned();
    }

    /// Whether a library was read (the parts are the real ones).
    pub fn headless_has_ldraw(&self) -> bool {
        self.catalog.has_ldraw()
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

    /// Pick up Rotate with the option bar on this axis, in the part's own
    /// axes or the world's, and the inspector's turn row the same.
    pub fn headless_rotate_tool(&mut self, axis: usize, local: bool) {
        use litor_build::turn::Space;
        self.set_tool(super::Tool::Rotate);
        let space = if local { Space::Local } else { Space::World };
        self.tool_options.space = space;
        self.tool_options.turn_axis = super::viewport_chrome::TurnAxis::ALL[axis.min(3)];
    }

    /// Do what a click in the Structure tree asks for.
    pub fn headless_structure(&mut self, action: crate::ui::structure::StructureAction) {
        self.structure_action(action);
    }

    /// The submodels, the model itself first, for a scenario to name one.
    pub fn headless_submodels(&self) -> Vec<litor_model::SubmodelId> {
        self.workspace.model().submodels().iter().map(|s| s.id).collect()
    }

    /// Every part's id, in the model's order, for a scenario to name some.
    pub fn headless_part_ids(&self) -> Vec<litor_model::PartInstanceId> {
        self.workspace.model().iter().map(|p| p.id).collect()
    }

    /// Type `text` into the Parts tab's search, the whole library its source.
    pub fn headless_search_parts(&mut self, text: &str) {
        self.build_draft.left_tab = LeftTab::Parts;
        self.build_draft.source = crate::ui::parts::Source::Library;
        self.settings.parts.scope.clear();
        self.search = text.to_owned();
    }

    /// The colour in hand, and the part being placed.
    pub fn headless_in_hand(&self) -> (String, u16) {
        (self.catalog.designation(self.active_part).to_owned(), self.active_color)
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
        self.finish_open_blocking();
    }

    /// INSTRUCTIONS' Review: the suggestions on show.
    pub fn headless_review_suggestions(&self) -> Vec<litor_build::instructions::review::Suggestion> {
        self.review.suggestions().to_vec()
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

    /// INSTRUCTIONS: put the image file at `path` on the `page`th page, as
    /// the Image file tool does after its dialog.
    pub fn headless_manual_image(&mut self, page: usize, path: &Path, rect: litor_build::instructions::RectMm) {
        self.manual_image(page, path, rect);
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

    /// INSTRUCTIONS: the same at `dpi` dots per inch, as the dialog's Custom
    /// quality does.
    pub fn headless_manual_export_dpi(
        &mut self,
        path: &Path,
        format: crate::ui::instructions_print::ExportFormat,
        dpi: u32,
        pages: Option<(usize, usize)>,
    ) {
        use crate::ui::instructions_print::Quality;
        self.manual_export_to(path, format, Quality::Custom, pages);
        self.manual_export_dpi(dpi);
    }

    /// INSTRUCTIONS: change the open document as one undoable edit, as the
    /// page's own controls do.
    pub fn headless_manual_edit(
        &mut self,
        change: impl FnOnce(&mut litor_build::instructions::InstructionDocument, &litor_model::Model),
    ) {
        self.manual_edit("Test edit", 0, change);
    }

    /// INSTRUCTIONS: run the export dialog's Export to the end.
    pub fn headless_manual_export_run(&mut self) -> Result<std::path::PathBuf, String> {
        self.manual_export_run()
    }

    /// INSTRUCTIONS: put the export's last dialog away, as its close mark
    /// does.
    pub fn headless_manual_export_close(&mut self) {
        self.manual_export_close();
    }

    /// INSTRUCTIONS: Page setup's New parts switch, applied.
    pub fn headless_manual_lift(&mut self, on: bool) {
        self.manual_lift_all(on);
    }

    /// INSTRUCTIONS: what the checks find in the open document.
    pub fn headless_manual_findings(&mut self) -> Vec<litor_build::instructions::Finding> {
        self.manual_found()
    }

    /// INSTRUCTIONS: the `index`th page as the canvas shows it, its
    /// pictures drawn.
    pub fn headless_manual_sheet(&mut self, index: usize, ctx: &egui::Context) -> Option<crate::ui::instructions::SheetView> {
        self.manual_drawn_sheet(index, ctx)
    }

    /// INSTRUCTIONS: the block selected on the page, and the piece of it the
    /// handles are round.
    pub fn headless_manual_selection(&self) -> (Option<litor_build::instructions::BlockId>, Option<litor_build::instructions::Piece>) {
        self.manual_selection()
    }

    /// INSTRUCTIONS: the open document.
    pub fn headless_manual_doc(&self) -> Option<litor_build::instructions::InstructionDocument> {
        self.manual_open_doc()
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

    // -- LEFA, with canned answers and no network ------------------------------

    /// Signed in as `me` (or signed out, with `None`), with `projects` as
    /// the server's list, and a copy here of each of `copies` — `(project
    /// id, base revision, changed here)` — written as an empty file in `dir`.
    pub fn headless_lefa(
        &mut self,
        me: Option<litor_lefa::Me>,
        projects: Vec<litor_lefa::Project>,
        copies: &[(&str, u32, bool)],
        dir: &Path,
    ) {
        self.lefa.canned(me, projects);
        let _ = std::fs::create_dir_all(dir);
        for (id, base, changed) in copies {
            let path = dir.join(format!("{id}.litor"));
            let _ = std::fs::write(&path, b"{}");
            self.lefa.index.insert(super::lefa::index::Entry {
                server: litor_lefa::token::server_key(self.lefa.server_url()),
                project_id: (*id).to_owned(),
                path: path.display().to_string(),
                base_revision: Some(*base),
                last_synced_hash: Some("synced".into()),
                last_synced_at: Some(super::lefa::now().saturating_sub(120)),
                saved_hash: Some(if *changed { "changed" } else { "synced" }.into()),
                user_id: None,
                user_handle: None,
            });
        }
    }

    /// The Connect dialog on `mode`'s face, with `token` typed and `error`
    /// said, as after a refused token.
    pub fn headless_lefa_connect(&mut self, mode: super::lefa::connect::Mode, token: &str, error: Option<&str>) {
        self.lefa.open_connect();
        if let Some(flow) = &mut self.lefa.connect {
            flow.mode = mode;
            flow.token = token.to_owned();
            flow.error = error.map(str::to_owned);
        }
    }

    /// Home, on its LEFA page.
    pub fn headless_home_lefa(&mut self) {
        self.open_home();
        self.home_show_lefa();
    }

    /// Preferences, on Account & LEFA.
    pub fn headless_preferences_account(&mut self) {
        self.settings_window.open = true;
        self.settings_window.section = crate::ui::settings::Section::Account;
    }

    /// Preferences, on Files, with LDraw.org having answered a check with
    /// a release newer than any library here — no network asked.
    pub fn headless_preferences_library_update(&mut self) {
        self.settings_window.open = true;
        self.settings_window.section = crate::ui::settings::Section::Files;
        self.library_flow_offer(crate::library_update::Offer {
            update: litor_parts::release::Update { year: 2999, number: 1 },
            date: "2999-01-30".into(),
            url: "https://library.ldraw.org/library/updates/complete.zip".into(),
            size: 137_100_624,
            md5: "0".repeat(32),
        });
    }

    /// Link the open document to `project`, synced from `base` and changed
    /// since.
    pub fn headless_lefa_link(&mut self, project: &str, base: u32) {
        let mut link = litor_lefa::LefaLink::new(self.lefa.server_url(), project);
        link.base_revision = Some(base);
        link.last_synced_hash = Some("an earlier save".into());
        self.lefa_link = Some(link);
        self.lefa.note_latest(project, base);
    }

    /// Download & open for one of the canned projects, as its row's button
    /// asks.
    pub fn headless_lefa_open_remote(&mut self, project: &str) {
        let found = self.lefa.projects().and_then(|all| all.iter().find(|p| p.id == project).cloned());
        if let Some(project) = found {
            self.lefa_open_remote(project);
        }
    }

    // -- a link from LEFA's pages (`app/lefa/deep_link.rs`) ----------------------

    /// A `litor://lefa/open?…` address, as the OS hands it over.
    pub fn headless_open_deep_link(&mut self, text: &str) {
        self.open_deep_link(text);
    }

    /// Read addresses from `inbox` instead of the process's, so a test's
    /// link reaches only its own app.
    pub fn headless_link_inbox(&mut self, inbox: crate::links::Inbox) {
        self.link_inbox = inbox;
    }

    /// Where the link has got to: `idle`, `waiting for the account`,
    /// `asking`, `question` or `opening`.
    pub fn headless_deep_link_stage(&self) -> &'static str {
        self.lefa.deep.stage()
    }

    /// The link remembered until the account is connected, as an address.
    pub fn headless_deep_link_pending(&self) -> Option<String> {
        self.lefa.deep.pending().map(litor_lefa::DeepLink::url)
    }

    /// The question "my file, or that revision?" while it is up: the
    /// title, the revision the link names, the copy's base, the newest.
    pub fn headless_deep_link_question(&self) -> Option<(String, u32, Option<u32>, u32)> {
        let q = self.lefa.deep.question.as_ref()?;
        Some((q.project.title.clone(), q.link.revision, q.base, q.latest))
    }

    /// Press one of the question's buttons.
    pub fn headless_deep_link_answer(&mut self, answer: super::lefa::deep_link::Answer) {
        self.deep_link_answer(answer);
    }

    /// Talk to the LEFA at `base`, with no account yet: before the first
    /// frame, with [`Self::headless_without_keychain`] first.
    pub fn headless_lefa_server(&mut self, base: &str) {
        // The server chosen in Preferences too: it is read every frame, and
        // a server that differs from it is switched back to.
        self.settings.lefa.server = base.to_owned();
        self.lefa.switch_server(base);
    }

    /// Whether the Connect dialog is up.
    pub fn headless_lefa_connecting(&self) -> bool {
        self.lefa.connecting()
    }

    /// Type `token` into the Connect dialog and press Connect.
    pub fn headless_lefa_submit_token(&mut self, token: &str) {
        self.lefa.submit_token(token);
    }

    /// Close the Connect dialog without connecting.
    pub fn headless_lefa_close_connect(&mut self) {
        self.lefa.connect = None;
    }

    /// Download & open while its dialog is up: the revision it fetches,
    /// whether that is a restore, the revision the new file is linked on,
    /// and where it goes.
    pub fn headless_remote_open(&self) -> Option<(u32, bool, u32, std::path::PathBuf)> {
        self.lefa.remote.open.as_ref().map(|o| (o.number, o.recover, o.base, o.target.clone()))
    }

    /// Press Download & open's button.
    pub fn headless_remote_open_start(&mut self) {
        self.lefa_start_download();
    }

    /// Whether the "unsaved changes" question is up, and what for.
    pub fn headless_confirm(&self) -> Option<String> {
        self.confirm.as_ref().map(|p| p.describe().to_owned())
    }

    /// The open document's file, if it has one.
    pub fn headless_document(&self) -> Option<std::path::PathBuf> {
        self.document.clone()
    }

    /// The open document's link to LEFA: the project, the revision it is
    /// based on, and whether it has a last-synced hash (a restore has none).
    pub fn headless_lefa_link_of_document(&self) -> Option<(String, Option<u32>, bool)> {
        self.lefa_link.as_ref().map(|l| (l.project_id.clone(), l.base_revision, l.last_synced_hash.is_some()))
    }

    /// Whether the open document has unsaved edits.
    pub fn headless_dirty(&self) -> bool {
        self.is_dirty()
    }

    /// Open the Share button's menu, as a click on it does.
    pub fn headless_share_menu(&mut self) {
        self.lefa.show_share_menu = true;
    }

    // -- the shell's layout, for the small-window tests -------------------------

    /// Where the last frame drew the shell's panels. `None` for a panel that
    /// was not drawn.
    pub fn headless_layout(&self) -> Layout {
        let a = &self.onboarding.anchors;
        Layout {
            left_dock: a.left_dock,
            right_dock: a.right_dock,
            viewport: a.viewport,
            tools: a.tools,
            status_bar: a.status_bar,
            bottom: a.bottom,
        }
    }

    /// Open Home, as the top bar's Home does.
    pub fn headless_open_home(&mut self) {
        self.open_home();
    }

    /// Put `text` on the status line, as any of its writers does.
    pub fn headless_say(&mut self, text: &str) {
        self.status = text.to_owned();
    }

    /// Choose the theme, as Preferences, General, Appearance does.
    pub fn headless_appearance(&mut self, appearance: crate::settings::Appearance) {
        self.settings.general.appearance = appearance;
    }

    /// Choose the mouse scheme, as Preferences, Controls does.
    pub fn headless_mouse(&mut self, preset: crate::mouse::Preset) {
        self.settings.general.mouse = preset;
    }

    /// Choose how an orbit drag turns the view, as Preferences, Controls does.
    pub fn headless_orbit_style(&mut self, style: crate::mouse::OrbitStyle) {
        self.settings.general.orbit = style;
    }

    /// How an orbit drag turns the view now.
    pub fn headless_orbit(&self) -> crate::mouse::OrbitStyle {
        self.settings.general.orbit
    }

    /// The viewport's Reset view button.
    pub fn headless_view_reset(&mut self) {
        self.view_action(super::viewport_chrome::ViewAction::Reset);
    }

    /// The camera's roll about the line of sight, in radians, and whether it
    /// is in a tumbled form a turntable could not have made.
    pub fn headless_camera_roll(&self) -> (f32, bool) {
        (self.camera.roll(), self.camera.is_tumbled())
    }

    /// Which way is up on the screen, in the world, and where the eye is.
    pub fn headless_camera_axes(&self) -> (glam::Vec3, glam::Vec3) {
        (self.camera.axes().1, self.camera.eye())
    }

    /// Where the camera stands: yaw, pitch, the point it looks at, and how
    /// far back it is.
    pub fn headless_camera(&self) -> (f32, f32, glam::Vec3, f32) {
        (self.camera.yaw, self.camera.pitch, self.camera.target, self.camera.distance)
    }

    /// The workspace showing.
    pub fn headless_tab(&self) -> super::Tab {
        self.tab
    }

    /// PHOTO's Animation tab open on `anim`, its preview at `frame`.
    pub fn headless_photo_animation(&mut self, anim: litor_photo::animation::Animation, frame: usize) {
        self.photo_draft.tab = crate::ui::photo::DockTab::Animation;
        self.settings.photo.animation = anim;
        self.photo_draft.anim.frame = frame;
    }

    /// As if the last session crashed and left the log at `path`: the
    /// notice in the corner shows.
    pub fn headless_crash_log(&mut self, path: &Path) {
        self.crash_log = Some(path.to_path_buf());
    }

    /// Open Export on a kind and scope, saving to `path`, as picking them in
    /// the dialog would.
    pub fn headless_export_center(&mut self, kind: crate::ui::export::Kind, scope: litor_build::bom::Scope, path: &Path) {
        self.open_export();
        self.headless_export_form(kind, scope, path);
    }

    /// Set the 3D model's choices, as the dialog's controls would.
    pub fn headless_model_export(&mut self, choices: crate::ui::export::ModelExport) {
        self.settings.model_export = choices;
        self.open_export();
    }

    /// The kind Export has chosen and the path it will write, as the dialog
    /// shows them.
    pub fn headless_export_target(&self) -> (crate::ui::export::Kind, String) {
        self.headless_export_target_inner()
    }

    /// Press Export, and say what came of it.
    pub fn headless_export_now(&mut self) -> crate::ui::export::Progress {
        self.headless_export_press()
    }

    /// Make `model` the document, as opening a file that holds it does.
    pub fn headless_use_model(&mut self, model: litor_model::Model) {
        self.workspace.load_model(&self.catalog, model);
        self.undo_log.clear(&self.workspace);
        self.selection.clear();
        self.inspection = None;
        self.uploaded = None;
        self.rebuild_rig_quietly();
        self.frame_loaded();
        self.leave_home();
    }

    /// Make the model an LDraw file holds the document, read as an import
    /// reads it: hoses and all.
    pub fn headless_use_ldraw(&mut self, text: &str) {
        let mut read = litor_build::Workspace::new();
        litor_build::import::into_workspace(&mut read, &self.catalog, &litor_io::from_ldr(text));
        self.headless_use_model(read.model().clone());
    }

    /// The handles of the hose being bent, start and finish, world LDU; or
    /// `None` when no hose is.
    pub fn headless_bend_ends(&self) -> Option<[glam::Vec3; 2]> {
        self.bend_ends().map(|[a, b]| [a.at, b.at])
    }

    /// The control points shown on the hose being bent, world LDU, and
    /// whether each is locked; and which is picked.
    pub fn headless_bend_points(&self) -> Vec<(glam::Vec3, bool)> {
        self.bend_points().into_iter().map(|p| (p.at, p.locked)).collect()
    }

    pub fn headless_bend_picked(&self) -> Option<usize> {
        self.bend_point()
    }

    /// A part of the library by its number, for a scenario to build with.
    pub fn headless_find_part(&self, designation: &str) -> Option<litor_model::PartId> {
        self.catalog.find(designation)
    }

    /// Open ANALYZE's right dock on one result.
    pub fn headless_analyze_result(&mut self, kind: crate::ui::analyze::Kind) {
        self.analyze.selected = kind;
    }

    /// What is selected, in the order it was.
    pub fn headless_selection(&self) -> Vec<litor_model::PartInstanceId> {
        self.selection.ids().to_vec()
    }

    /// The point the camera looks at, world LDU.
    pub fn headless_camera_target(&self) -> glam::Vec3 {
        self.camera.target
    }

    /// A part's box where it is shown, world LDU.
    pub fn headless_shown_box(&self, id: litor_model::PartInstanceId) -> Option<(glam::Vec3, glam::Vec3)> {
        self.shown_box(id)
    }

    /// Pick up a part of the library to place, as a click on it in Parts
    /// does. `false` when the library has no such part.
    pub fn headless_arm_part(&mut self, designation: &str) -> bool {
        let Some(part) = self.catalog.find(designation) else { return false };
        self.arm_part(part);
        true
    }

    /// Whether a colour list (Rebrickable's dump) is installed.
    pub fn headless_catalog_has_availability(&self) -> bool {
        self.catalog.has_availability()
    }

    /// Ask this BrickLink proxy, and no other, which colours parts come in.
    pub fn headless_bricklink_proxy(&mut self, base: &str) {
        self.bricklink = super::bricklink::BrickLink::pinned(base, None);
    }

    /// The colours the picker would offer `designation` as LDraw numbers,
    /// and whether it is still asking.
    pub fn headless_picker_colours(&mut self, designation: &str) -> (Option<Vec<u16>>, bool) {
        let Some(part) = self.catalog.find(designation) else { return (None, false) };
        let (colours, note) = self.part_colours(part);
        (colours.map(|(codes, _)| codes), note == super::bricklink::Note::Asking)
    }

    /// Every part of the model by its LDraw number, sorted.
    pub fn headless_model_parts(&self) -> Vec<String> {
        let mut all: Vec<String> = self.workspace.model().iter().map(|i| self.catalog.designation(i.part).to_owned()).collect();
        all.sort();
        all
    }

    /// Preferences > Parts & Colors > Price currency.
    pub fn headless_set_price_currency(&mut self, code: &str) {
        self.settings.parts.price_currency = code.to_owned();
    }

    /// Put a price into the cache as if it had been fetched: part, colour
    /// (BrickLink's numbers) and the average, in `currency`, as of `at`.
    pub fn headless_store_price(&mut self, part: &str, colour: u32, currency: &str, avg: f64, at: u64) {
        self.bricklink.store_for_test(part, colour, currency, litor_build::cost::Entry::Priced {
            price: litor_build::cost::Price { avg, qty_avg: avg, min: avg, max: avg, lots: 1, qty: 1 },
            at,
        });
    }

    /// Open the parts list.
    pub fn headless_parts_list_open(&mut self) {
        self.open_parts_list();
    }

    /// The parts list's rows as the window shows them, with its footer.
    pub fn headless_parts_list(&mut self) -> (Vec<crate::ui::parts_list::RowView>, crate::ui::parts_list::Footer) {
        self.parts_list_show();
        let rows = self
            .parts_list_items()
            .into_iter()
            .filter_map(|i| match i {
                crate::ui::parts_list::Item::Row(r) => Some(r),
                crate::ui::parts_list::Item::Header(_) => None,
            })
            .collect();
        let footer = self.parts_list_built().map(|b| self.parts_list_footer(b)).unwrap_or_default();
        (rows, footer)
    }

    /// The headings of the parts list, with their details.
    pub fn headless_parts_list_headers(&mut self) -> Vec<(String, String)> {
        self.parts_list_show();
        self.parts_list_items()
            .into_iter()
            .filter_map(|i| match i {
                crate::ui::parts_list::Item::Header(h) => Some((h.title, h.detail)),
                crate::ui::parts_list::Item::Row(_) => None,
            })
            .collect()
    }

    /// Type into the parts list's search box, and choose its grouping.
    pub fn headless_parts_list_view(&mut self, query: &str, group: crate::ui::parts_list::Group) {
        self.parts_list_set_view(query, group);
    }

    /// Press something in the parts list.
    pub fn headless_parts_list_press(&mut self, action: crate::ui::parts_list::Action) {
        self.parts_list_act(action);
    }

    /// How many requests the parts list's buttons would make: all missing,
    /// the picked ones, the old ones.
    pub fn headless_parts_list_buttons(&mut self) -> crate::ui::parts_list::Buttons {
        self.parts_list_show();
        self.parts_list_buttons()
    }

    /// The parts list as CSV, with prices.
    pub fn headless_parts_list_csv(&mut self) -> Option<String> {
        self.parts_list_csv()
    }

    // -- the web check on the parts list ---------------------------------------

    /// Signed in as `me` to a LEFA stand-in at `base_url`, nothing else on
    /// the network.
    pub fn headless_lefa_at(&mut self, base_url: &str, me: litor_lefa::Me) {
        let mut lefa = super::lefa::Lefa::with_store(base_url, litor_lefa::TokenStore::memory());
        lefa.canned(Some(me), Vec::new());
        lefa.set_opener(|_| Ok(()));
        self.lefa = lefa;
    }

    /// The open document is `project` on that LEFA, exactly as it was synced
    /// as revision `base`: nothing changed since.
    pub fn headless_synced_at(&mut self, project: &str, base: u32) {
        self.saved_revision = self.document_revision();
        self.headless_lefa_link(project, base);
        let hash = litor_build::project::content_hash(&self.document_json());
        if let Some(link) = &mut self.lefa_link {
            link.last_synced_hash = hash.clone();
        }
        self.lefa.set_saved_hash(hash);
    }

    /// Press Get web checks.
    pub fn headless_web_checks_press(&mut self) {
        self.parts_list_act(crate::ui::parts_list::Action::GetWebChecks);
    }

    /// Switch Only lines with a problem.
    pub fn headless_web_only_problems(&mut self, on: bool) {
        self.parts_list_act(crate::ui::parts_list::Action::OnlyProblems(on));
    }

    /// The web check's controls and the line over its column.
    pub fn headless_web_bar(&mut self) -> crate::ui::parts_list::WebBar {
        self.parts_list_show();
        self.parts_list_web_bar()
    }

    /// Export, BrickLink XML, to `path`, as the dialog's Export button does.
    pub fn headless_export_wanted(&mut self, path: &str) {
        self.export_wanted_xml(path);
    }

    /// How a batch of prices stands.
    pub fn headless_price_progress(&self) -> (usize, usize, bool) {
        let p = self.bricklink.progress();
        (p.done, p.total, p.running())
    }

    /// Choose a colour by hand, as a click on a swatch does.
    pub fn headless_choose_colour(&mut self, code: u16) {
        self.choose_color(code);
    }

    /// The "Usual colours" button beside the colour in hand.
    pub fn headless_use_usual_colours(&mut self) {
        self.use_usual_colours();
    }

    /// Preferences › Parts & Colors › New parts in their usual colour.
    pub fn headless_set_usual_colour(&mut self, on: bool) {
        self.settings.parts.usual_colour = on;
    }

    /// Whether the colour in hand was chosen by hand.
    pub fn headless_colour_held(&self) -> bool {
        self.colour_held
    }

    /// Whether a part is in hand to place: Place is the tool.
    pub fn headless_placing(&self) -> bool {
        self.tool == super::Tool::Place
    }

    /// The Parts tab's place in the category tree, by key; empty for every
    /// part.
    pub fn headless_parts_scope(&self) -> &str {
        &self.settings.parts.scope
    }

    /// The library list the Parts tab shows, in its order: each part's
    /// number and name.
    pub fn headless_results(&mut self) -> Vec<(String, String)> {
        self.refresh_results();
        self.results.iter().map(|id| (self.catalog.designation(*id).to_owned(), self.catalog.description(*id).to_owned())).collect()
    }

    /// Settings ▸ Build's collision policy.
    pub fn headless_collision(&self) -> crate::settings::Collision {
        self.settings.build.collision
    }

    /// Where a world point is drawn in the viewport the last frame laid
    /// out, in points: what a pointer aimed at it is aimed at.
    pub fn headless_screen_of(&self, world: glam::Vec3) -> Option<egui::Pos2> {
        let rect = self.onboarding.anchors.viewport?;
        let clip = self.camera.view_projection(rect.width() / rect.height().max(1.0)) * world.extend(1.0);
        if clip.w <= 0.0 {
            return None;
        }
        let ndc = clip.truncate() / clip.w;
        Some(egui::pos2(
            rect.left() + (ndc.x * 0.5 + 0.5) * rect.width(),
            rect.top() + (0.5 - ndc.y * 0.5) * rect.height(),
        ))
    }

    /// The joints by their load, most at risk first and then those that
    /// turn freely, each with its two parts: what ANALYZE's Joint load lists.
    pub fn headless_joint_loads(&self) -> Vec<(litor_build::rig::JointId, [litor_model::PartInstanceId; 2])> {
        self.loads
            .joints
            .iter()
            .chain(&self.loads.free)
            .filter_map(|l| self.rig.joint(l.joint).map(|j| (l.joint, [j.parts.0, j.parts.1])))
            .collect()
    }

    /// The document as built, for a scenario to check what joins what.
    pub fn headless_workspace(&self) -> &litor_build::Workspace {
        &self.workspace
    }

    /// How the viewport draws: in perspective, or with parallel lines.
    pub fn headless_projection(&self) -> litor_photo::Projection {
        self.camera.projection
    }

    /// Select exactly these parts, as clicks on them would.
    pub fn headless_select(&mut self, ids: &[litor_model::PartInstanceId]) {
        self.selection.clear();
        self.selection.extend(ids.iter().copied());
    }

    /// Look from `yaw` about the vertical, the camera's target and distance
    /// kept: 0 looks from +Z, as the arrows always assumed.
    pub fn headless_turn_camera(&mut self, yaw: f32) {
        self.camera.yaw = yaw;
    }

    /// Where a part is, as the model stores it.
    pub fn headless_placement(&self, id: litor_model::PartInstanceId) -> Option<litor_model::Placement> {
        self.workspace.model().get(id).map(|i| i.placement)
    }

    /// Pick up a tool from the strip, by its place there: 0 Select, 1 Move,
    /// 2 Rotate.
    pub fn headless_tool(&mut self, index: usize) {
        self.set_tool(super::viewport_chrome::TOOLS[index].0);
    }

    /// What Rotate turns about: 0 a connector, 1 the part centre, 2 the
    /// selection's centre.
    pub fn headless_turn_pivot(&mut self, index: usize) {
        self.tool_options.pivot = super::viewport_chrome::Pivot::ALL[index];
    }

    /// Whether Measure is the tool in hand.
    pub fn headless_measuring(&self) -> bool {
        self.tool == super::Tool::Measure
    }

    /// Measure's points, each with what it snapped to, and what its bar
    /// reads.
    pub fn headless_measure(&self) -> (Vec<(glam::Vec3, &'static str)>, String) {
        let points = self.measure.points.iter().map(|p| (p.at, p.snap.label())).collect();
        (points, self.measure_bar().reading)
    }

    /// How many measurements Keep has pinned.
    pub fn headless_measure_kept(&self) -> usize {
        self.measure.kept.len()
    }

    /// Measure's bar: 0 Copy, 1 Keep, 2 Clear, as a click on it does.
    /// Returns what Copy would put on the clipboard.
    pub fn headless_measure_bar(&mut self, ctx: &egui::Context, index: usize) -> Option<String> {
        use super::measure::MeasureAction;
        let text = self.measure_text();
        let action = [MeasureAction::Copy, MeasureAction::Keep, MeasureAction::Clear][index];
        self.measure_action(ctx, action);
        text
    }

    /// The world points of a part's studs, for a pointer to aim at.
    pub fn headless_studs(&self, id: litor_model::PartInstanceId) -> Vec<glam::Vec3> {
        let Some(inst) = self.workspace.model().get(id) else { return Vec::new() };
        let local = <litor_parts::Catalog as litor_build::connect::PartConnectors>::connectors(&self.catalog, inst.part);
        litor_build::connect::world_sockets(inst, &local)
            .into_iter()
            .filter(|s| s.kind.label() == "Stud")
            .map(|s| s.pos)
            .collect()
    }

    /// Rotate's custom step, typed as its box in the option bar does, and
    /// chosen.
    pub fn headless_custom_turn(&mut self, degrees: f32) {
        if let Some(d) = self.settings.build.set_custom_turn(degrees) {
            self.tool_options.step = super::viewport_chrome::TurnStep::custom(d);
        }
    }

    /// What the dial and the axis line read now: one list of lines per
    /// guide showing, the angle or the distance first.
    pub fn headless_guide_lines(&self) -> Vec<Vec<String>> {
        self.guide_lines()
    }

    /// The key card's rows, key then what it does, and whether it shows.
    pub fn headless_key_hints(&self) -> Option<Vec<(String, String)>> {
        self.hint_card_shown().then(|| self.hint_rows())
    }

    /// One press of R, or of an arrow key (Shift with `vertical`), as the
    /// keyboard makes it.
    pub fn headless_turn_key(&mut self, back: bool) {
        self.rotate_key(back);
    }

    pub fn headless_nudge(&mut self, key: egui::Key, vertical: bool) {
        self.nudge(key, vertical);
    }

    /// Keep the dial and the axis line up past the moment they fade, for a
    /// still picture of them.
    pub fn headless_hold_guides(&mut self) {
        self.guides.hold = true;
    }

    /// Preferences › Build › Show key hints, as its switch sets it.
    pub fn headless_set_key_hints(&mut self, on: bool) {
        self.settings.build.show_key_hints = on;
    }

    /// Give a command keys, as Preferences › Shortcuts does: `keys` as
    /// settings store them, "cmd+shift+T", or "none".
    pub fn headless_bind(&mut self, command: super::command::Command, keys: &str) {
        let keys = super::keymap::parse(keys).expect("keys that parse");
        super::keymap::set(&mut self.settings.shortcuts, command, keys);
    }

    /// Where on the screen Rotate's ring is, `reading` radians round it from
    /// its start (the ring's own reading, as a drag measures it).
    pub fn headless_ring_point(&self, reading: f32) -> Option<egui::Pos2> {
        let viewport = self.onboarding.anchors.viewport?;
        let g = self.gizmo()?;
        let (u, v) = super::viewport_chrome::ring_basis(g.axis);
        let p = g.centre + (u * reading.cos() + v * reading.sin()) * g.radius;
        let view_proj = self.camera.view_projection(viewport.width() / viewport.height().max(1.0));
        let clip = view_proj * glam::Vec4::new(p.x, p.y, p.z, 1.0);
        (clip.w > 1e-4).then(|| {
            let ndc = clip.truncate() / clip.w;
            egui::pos2(
                viewport.left() + (ndc.x + 1.0) * 0.5 * viewport.width(),
                viewport.top() + (1.0 - ndc.y) * 0.5 * viewport.height(),
            )
        })
    }

    /// The build settings, as Preferences keeps them.
    pub fn headless_build_settings(&self) -> &crate::settings::Build {
        &self.settings.build
    }

    /// What the status bar says now.
    pub fn headless_status(&self) -> &str {
        &self.status
    }

    /// Generate steps' preview: the place of each part's step in the plan,
    /// and of the step the viewport shows.
    pub fn headless_step_preview(&self, id: litor_model::PartInstanceId) -> Option<(usize, usize)> {
        self.previewed_step(id)
    }

    /// How the parts are drawn: the setting, and what the renderer was
    /// given for it last frame (its mode, and whether it draws outlines).
    pub fn headless_display(&self) -> (crate::settings::DisplayStyle, litor_render::DisplayMode, bool) {
        (self.settings.viewport.display, self.renderer.display_mode(), self.renderer.show_edges())
    }

    /// The preferences as they stand.
    pub fn headless_settings(&self) -> &crate::settings::Settings {
        &self.settings
    }

    /// Why a command cannot run now, if it cannot.
    pub fn headless_blocked(&self, command: Command) -> Option<&'static str> {
        self.blocked(command)
    }

    /// The Edges switch, as View › Edges and Preferences hold it.
    pub fn headless_show_edges(&mut self, on: bool) {
        self.settings.viewport.show_edges = on;
    }

    /// Save viewport image's choices, as the window sets them.
    pub fn headless_viewport_image_options(&mut self) -> &mut crate::settings::ViewImage {
        &mut self.settings.viewport.image
    }

    /// Whether the Save viewport image window is showing.
    pub fn headless_viewport_image_open(&self) -> bool {
        self.viewport_image.open
    }

    /// The viewport's size in pixels as the picture's "Viewport size" has it.
    pub fn headless_viewport_px(&self) -> (u32, u32) {
        self.viewport_image.viewport_px
    }

    /// Save viewport image's Save, with the file dialog answered: make the
    /// picture and wait for it. The size it was written at, or why not.
    pub fn headless_save_viewport_image(&mut self, path: &Path) -> Result<(u32, u32), String> {
        self.start_viewport_image(path);
        match self.viewport_image_wait() {
            Some(Ok(super::viewport_image::Outcome::Saved(size))) => Ok(size),
            Some(Ok(super::viewport_image::Outcome::Image(_))) => Err("a picture for the clipboard, not a file".into()),
            Some(Err(why)) => Err(why),
            None => Err(self.status.clone()),
        }
    }

    /// Save viewport image's Copy: make the picture and wait for it. The
    /// image egui would put on the clipboard, or why not. (Nothing is put on
    /// the clipboard: a test has no window to hand it to.)
    pub fn headless_copy_viewport_image(&mut self) -> Result<egui::ColorImage, String> {
        self.copy_viewport_image();
        match self.viewport_image_wait() {
            Some(Ok(super::viewport_image::Outcome::Image(image))) => Ok(image),
            Some(Ok(super::viewport_image::Outcome::Saved(_))) => Err("a file, not a picture for the clipboard".into()),
            Some(Err(why)) => Err(why),
            None => Err(self.status.clone()),
        }
    }

    /// Whether the viewport draws a part solid: not faded, not left out.
    pub fn headless_drawn_solid(&self, id: litor_model::PartInstanceId) -> bool {
        self.workspace.model().get(id).is_some_and(|i| self.shown(i) == super::Shown::Solid)
    }
}

/// The panels of one frame, in points. See [`LitorApp::headless_layout`].
#[doc(hidden)]
#[derive(Debug, Clone, Copy)]
pub struct Layout {
    pub left_dock: Option<egui::Rect>,
    pub right_dock: Option<egui::Rect>,
    /// The 3D viewport (not the manual's pages).
    pub viewport: Option<egui::Rect>,
    /// The viewport's tool strip.
    pub tools: Option<egui::Rect>,
    pub status_bar: Option<egui::Rect>,
    /// The bottom panel, open or closed.
    pub bottom: Option<egui::Rect>,
}
