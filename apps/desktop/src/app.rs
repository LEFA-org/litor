//! The BUILD workspace.
//!
//! Layout follows the mock in `docs/litor_architecture_v0.2.md` §23: workspace
//! tabs on top, part browser left, inspector right, status bar below, viewport
//! in the middle.
//!
//! The viewport is rendered offscreen by `litor_render` and handed to egui as a
//! texture. Keeping our own pass means we own the depth buffer and the pipeline
//! state, which is the whole argument of v0.2 §10.2 for staying native — the UI
//! toolkit can be swapped without touching the renderer.

use std::collections::HashMap;
use std::sync::Arc;

use egui::{Color32, RichText};
use glam::Vec3;
use litor_build::{Balance, BuildError, Workspace, camera_ray, pick, project, resolve_placement};
use litor_model::{
    LDU_PER_PLATE, LDU_PER_STUD, Orientation, PartId, PartInstanceId, StepId,
};
use litor_parts::{Catalog, CategoryId, ColorGroup};
use litor_render::{FLAG_HOVERED, FLAG_INVALID, FLAG_SELECTED, Instance, LineVertex};

use crate::camera::OrbitCamera;
use crate::ui::{self, Chrome, Tier};
use crate::ui::photo;
use crate::thumbnails::Thumbnails;

const ACCENT: Color32 = Color32::from_rgb(64, 160, 255);
const WARN: Color32 = Color32::from_rgb(240, 170, 60);
const BAD: Color32 = Color32::from_rgb(232, 86, 72);
const GOOD: Color32 = Color32::from_rgb(96, 200, 130);
const MUTED: Color32 = Color32::from_rgb(140, 146, 158);

/// Which workspace tab is open. BUILD and PHOTO are implemented; the rest are
/// the later roadmap stages of v0.2 §25.2.
///
/// Named `Tab` rather than `Workspace` because [`litor_build::Workspace`] is
/// the model being edited, which is a different thing entirely.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Build,
    Pose,
    Analyze,
    Photo,
}

impl Tab {
    const ALL: [Self; 4] = [Self::Build, Self::Pose, Self::Analyze, Self::Photo];

    fn label(self) -> &'static str {
        match self {
            Self::Build => "BUILD",
            Self::Pose => "POSE",
            Self::Analyze => "ANALYZE",
            Self::Photo => "PHOTO",
        }
    }

    /// Whether the viewport is a photograph rather than a drawing to work on.
    fn is_photo(self) -> bool {
        matches!(self, Self::Photo)
    }
}

/// How the model is drawn while a step is open.
///
/// A builder reviewing step 8 wants to see what step 8 adds, against what is
/// already there. Whether the steps still to come are ghosted or simply absent
/// is a preference — Settings ▸ Steps — not a third state to choose between
/// while working.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StepView {
    /// Everything, whichever step it belongs to.
    #[default]
    Whole,
    /// Up to and including the current step: the model as it stands.
    ThroughCurrent,
}

impl StepView {
    pub const ALL: [Self; 2] = [Self::Whole, Self::ThroughCurrent];

    pub fn label(self) -> &'static str {
        match self {
            Self::Whole => "Whole model",
            Self::ThroughCurrent => "Through step",
        }
    }
}

/// What the steps panel asked for. Collected while the list is borrowed, and
/// applied after — the panel reads the model to draw itself.
/// Everything the drawn model depends on: the edit revision, what is
/// highlighted, and which step is being reviewed.
type UploadKey = (
    u64,
    Option<PartInstanceId>,
    Option<PartInstanceId>,
    StepId,
    StepView,
    Option<litor_model::SubmodelId>,
    bool,
    Option<litor_build::rig::JointId>,
    u64,
);

#[derive(Debug, Clone, PartialEq, Eq)]
enum StepAction {
    Add,
    Remove,
    MoveUp,
    MoveDown,
    Rename(String),
}

/// What a click in the viewport does.
///
/// Not a toolbox. A builder does not pick up a "delete tool" — they select a
/// brick and press Delete; they do not pick up a "paint tool" — they select a
/// brick and choose a colour. The only state worth having is whether a part is
/// waiting to be placed, and picking one from the browser is what says so.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Tool {
    /// Click to select. Esc clears the selection.
    #[default]
    Select,
    /// A part is armed and follows the cursor. Esc puts it down.
    Place,
}

impl Tool {
    fn hint(self) -> &'static str {
        match self {
            Self::Select => "Click a part to select it; Del removes it, a colour paints it",
            Self::Place => "Click to place; Esc to stop placing",
        }
    }
}

pub struct LitorApp {
    device: wgpu::Device,
    queue: wgpu::Queue,
    egui_renderer: Arc<egui::epaint::mutex::RwLock<egui_wgpu::Renderer>>,
    viewport_tex: Option<egui::TextureId>,
    thumbnails: Thumbnails,

    catalog: Catalog,
    workspace: Workspace,
    renderer: litor_render::Renderer,
    camera: OrbitCamera,

    tab: Tab,
    chrome: Chrome,
    build_draft: ui::build::Draft,
    pose_draft: ui::pose::Draft,
    scene: litor_photo::Scene,
    export_status: String,

    tool: Tool,
    active_part: PartId,
    active_color: u16,
    active_orient: Orientation,
    selection: Option<PartInstanceId>,
    hover: Option<PartInstanceId>,
    search: String,
    category_filter: Option<CategoryId>,
    /// Which colour group the picker shows; `None` is all of them.
    color_group: Option<ColorGroup>,
    /// Quick filter: only the colours already in the model.
    color_filter_model: bool,
    /// Show only the colours the active part was made in, where that is known.

    /// The step new parts are placed into, and the one the viewport treats as
    /// "now" when steps are being reviewed.
    current_step: StepId,
    /// Where the model bends, read off it by [`litor_build::rig::auto_rig`].
    rig: litor_build::rig::Rig,
    /// How far each joint has been turned. Not part of the model: see
    /// [`litor_build::rig::Pose`].
    pose: litor_build::rig::Pose,
    /// The parts the selected joint moves — lit up in the viewport.
    posing: std::collections::HashSet<PartInstanceId>,
    /// Named poses, saved with the project.
    poses: litor_build::rig::PoseLibrary,
    /// Cached posed transforms, rebuilt when the pose changes.
    posed: std::collections::HashMap<PartInstanceId, litor_model::Transform>,
    /// The project file this model came from, when it came from one. An
    /// imported model has none until it is saved.
    document: Option<std::path::PathBuf>,
    /// The assembly being worked on, if one is picked out.
    active_submodel: Option<litor_model::SubmodelId>,
    /// Whether everything outside it fades back.
    isolate_submodel: bool,
    /// How the steps around the current one are drawn.
    step_view: StepView,
    /// Instances belonging to steps after the current one, kept between frames
    /// so the cursor preview does not force the whole model to be re-grouped.
    future: Vec<(PartId, Instance)>,
    /// Parts and weight up to the current step, and the revision they were
    /// counted at.
    step_totals: Option<((u64, StepId), (usize, f32))>,
    /// The rename box's own text, and which step it belongs to.
    step_name: String,
    step_name_for: Option<StepId>,
    /// The orientation the snap engine proposed for the part under the cursor,
    /// which is not always the one the builder chose: a pin has to turn to
    /// enter a sideways hole.
    preview_orient: Option<Orientation>,
    /// Cached search results, and the query they were computed for. Ranking
    /// 20,000 parts is cheap but not free, and the browser redraws every frame.
    results: Vec<(PartId, String, String, bool)>,
    result_count: usize,
    results_key: Option<(String, Option<CategoryId>, usize)>,
    /// Preferences: the values that are defaults rather than decisions.
    settings: crate::settings::Settings,
    settings_window: ui::settings::Window,
    /// What to say if the preferences file could not be read.
    settings_complaint: Option<String>,
    /// The preferences as last written, so a change anywhere — the settings
    /// window, the View menu, a panel — is saved, and an unchanged frame
    /// writes nothing.
    saved_settings: crate::settings::Settings,

    /// What the instance buffers were last built from, so they are only
    /// rewritten when something that changes the picture has changed.
    uploaded: Option<UploadKey>,
    analysis: litor_build::Analysis,
    /// World bounds of the model, refreshed with the instance upload. PHOTO
    /// needs them every frame to size the sweep and fit the shadow map.
    model_bounds: Option<(Vec3, Vec3)>,
    status: String,
}

impl LitorApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let rs = cc
            .wgpu_render_state
            .as_ref()
            .expect("litor requires the wgpu backend");

        let catalog = Catalog::with_default_ldraw();
        let renderer = litor_render::Renderer::new(&rs.device);
        let thumbnails = Thumbnails::new(&rs.device, rs.renderer.clone());
        let (settings, settings_complaint) = crate::settings::Settings::load();
        let active_part = catalog.find("3001").unwrap_or(PartId(0));

        let mut app = Self {
            device: rs.device.clone(),
            queue: rs.queue.clone(),
            egui_renderer: rs.renderer.clone(),
            viewport_tex: None,
            thumbnails,
            catalog,
            workspace: Workspace::new(),
            renderer,
            camera: OrbitCamera::default(),
            tab: Tab::Build,
            chrome: Chrome::default(),
            build_draft: ui::build::Draft::default(),
            pose_draft: ui::pose::Draft::default(),
            scene: litor_photo::Scene::default(),
            export_status: String::new(),
            tool: Tool::Select,
            active_part,
            active_color: 4,
            active_orient: Orientation::IDENTITY,
            selection: None,
            hover: None,
            search: String::new(),
            category_filter: None,
            color_group: Some(ColorGroup::Solid),
            color_filter_model: false,

            preview_orient: None,
            current_step: litor_model::StepId::FIRST,
            rig: litor_build::rig::Rig::default(),
            pose: litor_build::rig::Pose::default(),
            poses: litor_build::rig::PoseLibrary::default(),
            posing: std::collections::HashSet::new(),
            posed: std::collections::HashMap::new(),
            document: None,
            active_submodel: None,
            isolate_submodel: true,
            step_view: StepView::default(),
            future: Vec::new(),
            step_totals: None,
            step_name: String::new(),
            step_name_for: None,
            results: Vec::new(),
            result_count: 0,
            results_key: None,
            saved_settings: settings.clone(),
            settings,
            settings_window: ui::settings::Window::default(),
            settings_complaint,
            uploaded: None,
            analysis: litor_build::Analysis::empty(),
            model_bounds: None,
            status: "Click the ground to place a part.".into(),
        };
        app.load_demo();
        app
    }

    // -- scene ---------------------------------------------------------------

    /// Load the sample model (see `litor_build::demo`).
    fn load_demo(&mut self) {
        let sample = litor_build::demo::sample(&self.catalog);
        self.workspace = sample.workspace;
        self.selection = None;
        self.hover = None;
        self.uploaded = None;
        // Open on the finished model, as the import path does — a sample that
        // greets you with step 1 of 19 looks like it failed to load.
        self.current_step = self.workspace.model().last_step();
        self.step_name_for = None;
        self.step_view = StepView::Whole;
        self.step_totals = None;
        self.active_submodel = None;
        self.future.clear();
        self.poses = litor_build::rig::PoseLibrary::default();
        self.rebuild_rig_quietly();
        self.frame_model();
        self.status = sample.status;
    }

    fn frame_model(&mut self) {
        let aspect = {
            let (w, h) = self.renderer.size();
            w as f32 / h.max(1) as f32
        };
        let model = self.workspace.model();
        if model.is_empty() {
            self.camera = OrbitCamera::default();
            return;
        }
        let mut bounds: Option<litor_model::Aabb> = None;
        for inst in model.iter() {
            let b = inst.aabb(self.catalog.size(inst.part).extent());
            bounds = Some(bounds.map_or(b, |acc| acc.union(b)));
        }
        if let Some(b) = bounds {
            self.camera.frame(Vec3::from(b.min), Vec3::from(b.max), aspect);
        }
    }

    /// Move the camera to a PHOTO preset, framed on the current model.
    fn apply_camera_preset(&mut self, preset: litor_photo::CameraPreset) {
        let (min, max) = self
            .model_bounds
            .unwrap_or((Vec3::splat(-40.0), Vec3::splat(40.0)));
        // The preset carries its own lens — a hero shot is wide, a detail shot
        // long — so adopt that before solving the distance for it.
        self.scene.lens = preset.view().2;
        let (yaw, pitch, distance) =
            litor_photo::frame_preset(preset, self.scene.lens, self.scene.aspect, min, max);

        self.camera.target = (min + max) * 0.5;
        self.camera.yaw = yaw;
        self.camera.pitch = pitch;
        self.camera.distance = distance;
        self.camera.fov_y = self.scene.lens.vertical_fov();
        self.export_status = format!("{} · {}", preset.label(), self.scene.lens.label());
    }

    fn take_photo(&mut self) {
        // Where photographs go is a preference, and its default is a folder a
        // person would look in. They used to land in the project's own
        // scratch directory, which is a developer's folder.
        let dir = self.settings.photo.resolved_directory();
        if let Err(e) = std::fs::create_dir_all(&dir) {
            self.export_status = format!("Cannot write to {} — {e}", dir.display());
            return;
        }
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let path = dir.join(format!(
            "litor-{}-{}-{stamp}.png",
            self.scene.aspect.label().replace(':', "x"),
            self.scene.export.label()
        ));
        self.export_status = match photo::export(
            &self.device,
            &self.queue,
            &self.catalog,
            self.workspace.model(),
            &self.scene,
            &self.camera,
            // PHOTO honours the step being reviewed, so "render up to step 8"
            // is the same gesture as looking at step 8.
            match self.step_view {
                StepView::Whole => None,
                _ => Some(self.current_step),
            },
            &path,
        ) {
            Ok((w, h)) => format!("Saved {w} × {h} to {}", path.display()),
            Err(e) => format!("Export failed — {e}"),
        };
    }

    fn report(&mut self, result: Result<(), BuildError>, ok: &str) {
        self.status = match result {
            Ok(()) => ok.to_owned(),
            Err(e) => format!("Blocked — {e}"),
        };
    }

    // -- panels --------------------------------------------------------------

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.add_space(4.0);
            ui.label(RichText::new("Litor").strong().size(16.0).color(ACCENT));
            ui.add_space(8.0);
            self.menu_bar(ui);
            ui.add_space(8.0);

            for tab in Tab::ALL {
                let open = self.tab == tab;
                let text = RichText::new(tab.label())
                    .strong()
                    .color(if open { Color32::WHITE } else { MUTED });
                if ui.selectable_label(open, text).clicked() {
                    self.tab = tab;
                }
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                // The implementation-status tint is a developer's tool and now
                // lives in Settings ▸ Advanced. Its legend stays here, because
                // when the tint is on the colours need explaining.
                self.chrome.legend(ui);
                ui.separator();
                if ui.button("Sample").on_hover_text("Reload the sample model").clicked() {
                    self.load_demo();
                }
            });
        });
    }

    /// File / Edit / View.
    ///
    /// Studio's own menu is where half the checklist lives — import and export
    /// formats, the clipboard, the view toggles — so the shell needs the menu
    /// itself, not just the handful of buttons that happen to work.
    fn menu_bar(&mut self, ui: &mut egui::Ui) {
        let chrome = self.chrome;
        ui.menu_button("File", |ui| {
            chrome.live(ui, |ui| {
                if ui.button("New").clicked() {
                    self.workspace.clear();
                    self.selection = None;
                    self.active_submodel = None;
                    self.document = None;
                    self.rebuild_rig_quietly();
                    self.status = "Cleared.".into();
                    ui.close();
                }
                if ui.button("Open…").clicked() {
                    self.open_project();
                    ui.close();
                }
                if ui.button("Save").clicked() {
                    self.save_project();
                    ui.close();
                }
                if ui.button("Save As…").clicked() {
                    self.save_project_as();
                    ui.close();
                }
            });
            ui.separator();
            // Checklist §22: the formats a Studio user arrives with.
            ui.menu_button("Import", |ui| {
                chrome.live(ui, |ui| {
                    if ui
                        .button("Model…")
                        .on_hover_text(".io from Studio, or .ldr / .mpd. Dropping a file \
                                        on the window does the same thing.")
                        .clicked()
                    {
                        self.pick_and_import();
                        ui.close();
                    }
                });
                chrome.planned(ui, Tier::P2, |ui| {
                    for label in [".lxf", ".lxfml"] {
                        let _ = ui.button(label);
                    }
                });
            });
            // §23. `.litor` is Save; the rest are conversions.
            ui.menu_button("Export", |ui| {
                chrome.planned(ui, Tier::P0, |ui| {
                    for label in [".ldr", ".mpd", "PNG", "WebP"] {
                        let _ = ui.button(label);
                    }
                });
                chrome.planned(ui, Tier::P1, |ui| {
                    for label in ["Wanted List XML", "CSV", "glTF"] {
                        let _ = ui.button(label);
                    }
                });
            });
            ui.separator();
            chrome.live(ui, |ui| {
                if ui.button("Load sample model").clicked() {
                    self.load_demo();
                    ui.close();
                }
                let prefs = egui::Button::new("Preferences…").shortcut_text("Cmd+,");
                if ui.add(prefs).clicked() {
                    self.settings_window.open = true;
                    ui.close();
                }
            });
        });

        ui.menu_button("Edit", |ui| {
            chrome.live(ui, |ui| {
                let undo = egui::Button::new("Undo").shortcut_text("Cmd+Z");
                if ui.add(undo).clicked() {
                    self.undo(false);
                    ui.close();
                }
                let redo = egui::Button::new("Redo").shortcut_text("Shift+Cmd+Z");
                if ui.add(redo).clicked() {
                    self.undo(true);
                    ui.close();
                }
            });
            ui.separator();
            chrome.planned(ui, Tier::P0, |ui| {
                for (label, shortcut) in
                    [("Cut", "Cmd+X"), ("Copy", "Cmd+C"), ("Paste", "Cmd+V"), ("Duplicate", "Cmd+D")]
                {
                    let _ = ui.add(egui::Button::new(label).shortcut_text(shortcut));
                }
            });
            chrome.live(ui, |ui| {
                let delete = egui::Button::new("Delete").shortcut_text("Del");
                if ui.add_enabled(self.selection.is_some(), delete).clicked() {
                    self.delete_selection();
                    ui.close();
                }
            });
            ui.separator();
            chrome.planned(ui, Tier::P0, |ui| {
                let _ = ui.add(egui::Button::new("Select All").shortcut_text("Cmd+A"));
                let _ = ui.button("Deselect");
            });
        });

        ui.menu_button("View", |ui| {
            chrome.live(ui, |ui| {
                ui.checkbox(&mut self.settings.viewport.show_grid, "Grid");
                if ui
                    .checkbox(&mut self.settings.viewport.show_edges, "Edges")
                    .on_hover_text(
                        "Part outlines — real parts meet with no gap, so without \
                         these adjacent bricks read as one block",
                    )
                    .changed()
                {
                    self.renderer.set_show_edges(self.settings.viewport.show_edges);
                }
                ui.checkbox(&mut self.settings.viewport.show_centre_of_mass, "Centre of mass overlay");
            });
            ui.separator();
            chrome.live(ui, |ui| {
                for preset in litor_photo::CameraPreset::ALL {
                    if ui.button(preset.label()).clicked() {
                        self.apply_camera_preset(preset);
                        ui.close();
                    }
                }
            });
        });
    }

    /// Undo or redo one step, keeping the selection honest.
    fn undo(&mut self, forward: bool) {
        let moved = if forward {
            self.workspace.redo(&self.catalog)
        } else {
            self.workspace.undo(&self.catalog)
        };
        // A resurrected part keeps its id, but a deleted one must not stay
        // selected.
        if self.selection.is_some_and(|id| self.workspace.model().get(id).is_none()) {
            self.selection = None;
        }
        self.status = if moved {
            if forward { "Redo." } else { "Undo." }.into()
        } else if forward {
            "Nothing to redo.".into()
        } else {
            "Nothing to undo.".into()
        };
    }

    fn delete_selection(&mut self) {
        let Some(id) = self.selection.take() else { return };
        let r = self.workspace.remove_part(&self.catalog, id);
        self.report(r, "Deleted.");
    }

    /// Recompute the browser's result list if the query changed.
    ///
    /// Ranking lives in [`Catalog::search`] so the browser and the
    /// contact-sheet tool agree; caching it here keeps 20,000 comparisons off
    /// the per-frame path.
    fn refresh_results(&mut self) {
        let key = (
            self.search.trim().to_lowercase(),
            self.category_filter,
            self.settings.parts.max_results,
        );
        if self.results_key.as_ref() == Some(&key) {
            return;
        }
        let (hits, total) = self.catalog.search(&key.0, key.1, self.settings.parts.max_results);
        self.result_count = total;
        self.results = hits
            .into_iter()
            .map(|id| {
                (
                    id,
                    self.catalog.designation(id).to_owned(),
                    self.catalog.description(id).to_owned(),
                    self.catalog.is_unofficial(id),
                )
            })
            .collect();
        self.results_key = Some(key);
    }

    fn parts_panel(&mut self, ui: &mut egui::Ui) {
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("PARTS").strong().color(MUTED).size(11.0));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new(format!("{} available", thousands(self.catalog.len() as u64)))
                        .color(MUTED)
                        .size(10.0),
                );
            });
        });
        ui.add_space(4.0);

        // Also the Korean IME probe called for in v0.2 §10.3 — type into it.
        ui.add(
            egui::TextEdit::singleline(&mut self.search)
                .hint_text("Search name or part number…")
                .desired_width(f32::INFINITY),
        );

        ui.add_space(4.0);

        // The library sorts its parts into about ninety categories, which is
        // the order a real palette works at — too many for a row of chips, so
        // they get a list of their own that folds away.
        let current = self
            .category_filter
            .map(|c| self.catalog.category_name(c).to_owned());
        egui::CollapsingHeader::new(
            RichText::new(current.clone().unwrap_or_else(|| "All categories".into()))
                .size(12.0),
        )
        .id_salt("litor.categories")
        .default_open(false)
        .show(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("litor.categories.scroll")
                .max_height(220.0)
                .show(ui, |ui| {
                    if ui
                        .selectable_label(
                            self.category_filter.is_none(),
                            format!("All  ·  {}", thousands(self.catalog.len() as u64)),
                        )
                        .clicked()
                    {
                        self.category_filter = None;
                    }
                    for (index, info) in self.catalog.categories().iter().enumerate() {
                        let id = CategoryId(index as u16);
                        let on = self.category_filter == Some(id);
                        if ui
                            .selectable_label(
                                on,
                                format!("{}  ·  {}", info.name, thousands(info.parts as u64)),
                            )
                            .clicked()
                        {
                            self.category_filter = if on { None } else { Some(id) };
                        }
                    }
                });
        });
        ui.add_space(6.0);

        self.refresh_results();
        let (matches, shown) = (self.result_count, self.results.clone());

        let mut pick_part = None;
        let mut visible: Vec<PartId> = Vec::new();
        egui::ScrollArea::vertical()
            .id_salt("litor.parts.results")
            .max_height((ui.available_height() - 150.0).max(80.0))
            .show(ui, |ui| {
                let thumb_size = egui::vec2(34.0, 34.0);
                for (id, designation, description, unofficial) in &shown {
                    let selected = *id == self.active_part;
                    let row = ui
                        .scope(|ui| {
                            ui.horizontal(|ui| {
                                if self.settings.parts.show_thumbnail {
                                let (rect, _) =
                                    ui.allocate_exact_size(thumb_size, egui::Sense::hover());
                                let _ = match self.thumbnails.get(*id) {
                                    Some(tex) => ui.painter().image(
                                        tex,
                                        rect,
                                        egui::Rect::from_min_max(
                                            egui::pos2(0.0, 0.0),
                                            egui::pos2(1.0, 1.0),
                                        ),
                                        Color32::WHITE,
                                    ),
                                    // A placeholder keeps rows from jumping as
                                    // thumbnails fill in behind the scroll.
                                    None => ui.painter().rect_filled(
                                        rect.shrink(4.0),
                                        3.0,
                                        Color32::from_gray(48),
                                    ),
                                };
                                }
                                ui.vertical(|ui| {
                                    ui.add_space(2.0);
                                    if self.settings.parts.show_name {
                                        ui.label(
                                            RichText::new(description.as_str()).size(12.0).color(
                                                if selected { ACCENT } else { Color32::GRAY },
                                            ),
                                        );
                                    }
                                    if self.settings.parts.show_number {
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(designation.as_str())
                                                    .monospace()
                                                    .size(10.0)
                                                    .color(MUTED),
                                            );
                                            // An uncertified part can be wrong
                                            // in ways an official one is not,
                                            // and the builder is the one who
                                            // can tell when a result looks off.
                                            if *unofficial {
                                                ui.label(
                                                    RichText::new("unofficial")
                                                        .size(9.0)
                                                        .color(WARN),
                                                )
                                                .on_hover_text(
                                                    "Not in the official LDraw library — \
                                                     supplied by another parts library on \
                                                     this machine",
                                                );
                                            }
                                        });
                                    }
                                });
                            });
                        })
                        .response;

                    // Only rows actually on screen are worth rendering.
                    if ui.is_rect_visible(row.rect) {
                        visible.push(*id);
                    }
                    let row = row.interact(egui::Sense::click());
                    if selected {
                        ui.painter().rect_stroke(
                            row.rect.expand(1.0),
                            4.0,
                            egui::Stroke::new(1.0, ACCENT),
                            egui::StrokeKind::Inside,
                        );
                    }
                    if row.clicked() {
                        pick_part = Some(*id);
                    }
                    ui.add_space(2.0);
                }
                if matches > shown.len() {
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(format!(
                            "{} more — narrow the search",
                            thousands((matches - shown.len()) as u64)
                        ))
                        .color(MUTED)
                        .italics()
                        .size(11.0),
                    );
                } else if matches == 0 {
                    ui.add_space(4.0);
                    ui.label(RichText::new("No parts match.").color(MUTED).italics().size(11.0));
                }
            });

        for id in visible {
            self.thumbnails.request(id);
        }

        if let Some(id) = pick_part {
            self.active_part = id;
            self.tool = Tool::Place;
            // Resolving here rather than at click time keeps the first
            // placement from stuttering while the part loads.
            let def = self.catalog.part(id);
            self.status = format!(
                "{} · {} × {} studs · {:.2} g ({})",
                def.name,
                def.size.w,
                def.size.d,
                def.weight_g,
                def.weight_grade.label()
            );
        }

        ui.add_space(8.0);
        ui.separator();
        ui.horizontal(|ui| {
            ui.label(RichText::new("COLORS").strong().color(MUTED).size(11.0));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new(format!(
                        "{} · {}",
                        self.catalog.color_name(self.active_color),
                        self.active_color
                    ))
                    .color(MUTED)
                    .size(11.0),
                );
            });
        });
        ui.add_space(4.0);

        // Checklist §8 P0, "Current Model Colors". The colours already in the
        // model are the ones a builder reaches for next, and there are never
        // many of them — so they go above the full table, not inside it.
        let mut used: std::collections::BTreeMap<u16, usize> = std::collections::BTreeMap::new();
        for inst in self.workspace.model().iter() {
            *used.entry(inst.color).or_default() += 1;
        }
        let mut pick_color = None;

        // Which colours this part was actually made in, when that is known.
        // Unknown is not the same as none: a printed tile is simply absent
        // from the catalogue, and offering it nothing would be a lie.
        let made_in = self
            .catalog
            .colors_for(self.active_part)
            .map(|(codes, source)| (codes.to_vec(), source));

        // The quick filter: every colour the part can take, or only the ones
        // already in the model. Which of those is narrowed by availability,
        // and what to do when nothing is known, are preferences — they live in
        // Settings ▸ Parts & Colors.
        self.chrome.live(ui, |ui| {
            ui.horizontal(|ui| {
                if ui
                    .selectable_label(!self.color_filter_model, "All")
                    .on_hover_text("Every colour the part can take")
                    .clicked()
                {
                    self.color_filter_model = false;
                }
                if ui
                    .selectable_label(self.color_filter_model, format!("Model ({})", used.len()))
                    .on_hover_text("Only the colours already in this model")
                    .clicked()
                {
                    self.color_filter_model = true;
                }
            });
        });
        if self.settings.parts.only_part_colors && made_in.is_none() {
            match self.settings.parts.unknown_colors {
                crate::settings::UnknownColors::ShowAll => {
                    ui::empty_note(ui, "No colour data for this part; showing all.")
                }
                crate::settings::UnknownColors::Hide => {
                    ui::empty_note(ui, "No colour data for this part.")
                }
            }
        } else if made_in
            .as_ref()
            .is_some_and(|(_, source)| *source == litor_parts::availability::Source::Variant)
        {
            ui::empty_note(ui, "Colours taken from this part's base number.");
        }
        ui.add_space(2.0);

        // What is on offer, narrowed by each rule in turn.
        let mut limit: Option<std::collections::HashSet<u16>> = None;
        if self.settings.parts.only_part_colors {
            match &made_in {
                Some((codes, _)) => limit = Some(codes.iter().copied().collect()),
                // Nothing is known about this part. Whether that means "offer
                // everything" or "offer nothing" is the builder's call.
                None if self.settings.parts.unknown_colors
                    == crate::settings::UnknownColors::Hide =>
                {
                    limit = Some(std::collections::HashSet::new())
                }
                None => {}
            }
        }
        if self.color_filter_model {
            let model: std::collections::HashSet<u16> = used.keys().copied().collect();
            limit = Some(match limit {
                Some(codes) => codes.intersection(&model).copied().collect(),
                None => model,
            });
        }

        // The colours on offer before the group chooser has its say.
        let offered: Vec<&litor_parts::PaletteColor> = self
            .catalog
            .palette()
            .iter()
            .filter(|entry| limit.as_ref().is_none_or(|codes| codes.contains(&entry.code)))
            .collect();

        // Grouping is a preference: some builders want LDConfig's sections,
        // some want one wall of swatches.
        let grouped =
            self.settings.parts.grouping == crate::settings::ColorGrouping::LdrawGroups;
        let groups = groups_of(&offered);
        let chosen = self
            .color_group
            .filter(|_| grouped)
            .filter(|group| groups.iter().any(|(g, _)| g == group));

        if grouped {
            let total = offered.len();
            let selected = match chosen {
                None => format!("All ({total})"),
                Some(group) => {
                    let count = groups.iter().find(|(g, _)| *g == group).map_or(0, |(_, n)| *n);
                    format!("{} ({count})", group.label())
                }
            };
            egui::ComboBox::from_id_salt("color_group")
                .selected_text(RichText::new(selected).size(11.0))
                .width(ui.available_width())
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.color_group, None, format!("All ({total})"));
                    for (group, count) in &groups {
                        ui.selectable_value(
                            &mut self.color_group,
                            Some(*group),
                            format!("{} ({count})", group.label()),
                        );
                    }
                });
            // A group the part has none of is not silently swapped for
            // another: the picker says so and falls back to what it does have.
            if self.color_group.is_some() && chosen.is_none() {
                ui::empty_note(ui, "This part has none of that group; showing all its colours.");
            }
            ui.add_space(4.0);
        }

        let active = self.active_color;
        egui::ScrollArea::vertical().max_height(148.0).id_salt("colors").show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(2.0, 2.0);
                for entry in &offered {
                    if chosen.is_some_and(|group| group != entry.group) {
                        continue;
                    }
                    let response =
                        swatch(ui, entry.rgb, entry.alpha, entry.code == active, 20.0);
                    if response.on_hover_text(entry.tooltip()).clicked() {
                        pick_color = Some(entry.code);
                    }
                }
            });
        });

        if let Some(code) = pick_color {
            self.active_color = code;
            if let Some(id) = self.selection {
                let r = self.workspace.paint_part(&self.catalog, id, code);
                self.report(r, "Repainted.");
            }
        }
    }

    /// A panel heading with a way into the preferences that shape it.
    ///
    /// The settings a panel obeys are not on the panel: `litor_settings_ui_
    /// refactor.md` §33. This is the door between them, so nobody has to go
    /// hunting through nine sections for the one that changes what they are
    /// looking at.
    fn panel_header(&mut self, ui: &mut egui::Ui, title: &str, section: ui::settings::Section) {
        ui.horizontal(|ui| {
            ui.label(RichText::new(title).strong().color(MUTED).size(11.0));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .small_button("Settings")
                    .on_hover_text("Preferences for this panel")
                    .clicked()
                {
                    self.settings_window.open = true;
                    self.settings_window.section = section;
                }
            });
        });
        ui.add_space(2.0);
    }

    /// The build's steps — checklist §18, and the data every later feature
    /// reads: instructions, build animation, per-step weight, exploded views.
    ///
    /// A step is "which parts have appeared by now", so the panel is a list of
    /// steps with what each one adds, plus how the model is drawn around the
    /// one being reviewed.
    fn steps_panel(&mut self, ui: &mut egui::Ui) {
        self.panel_header(ui, "STEPS", ui::settings::Section::Steps);

        self.chrome.live(ui, |ui| {
            egui::ComboBox::from_id_salt("step_view")
                .selected_text(RichText::new(self.step_view.label()).size(11.0))
                .width(ui.available_width())
                .show_ui(ui, |ui| {
                    for view in StepView::ALL {
                        ui.selectable_value(&mut self.step_view, view, view.label());
                    }
                });
        });
        ui.add_space(4.0);

        // Read everything the list needs before touching `self` mutably.
        let steps: Vec<(litor_model::StepId, String, usize)> = self
            .workspace
            .model()
            .steps()
            .iter()
            .map(|s| {
                let count = self.workspace.model().parts_in_step(s.id).count();
                (s.id, s.name.clone(), count)
            })
            .collect();
        let current = self.current_step;

        let mut select = None;
        let show_counts = self.settings.steps.show_part_count;
        self.chrome.live(ui, |ui| {
            egui::ScrollArea::vertical().max_height(200.0).id_salt("steps").show(ui, |ui| {
                for (index, (id, name, count)) in steps.iter().enumerate() {
                    let open = *id == current;
                    let text = format!("{}.  {name}", index + 1);
                    ui.horizontal(|ui| {
                        if ui.selectable_label(open, RichText::new(text).size(12.0)).clicked() {
                            select = Some(*id);
                        }
                        if show_counts {
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.label(
                                        RichText::new(format!("{count}"))
                                            .color(MUTED)
                                            .size(11.0),
                                    );
                                },
                            );
                        }
                    });
                }
            });
        });
        if let Some(id) = select {
            self.current_step = id;
        }

        ui.add_space(4.0);
        let index = self.workspace.model().step_index(self.current_step).unwrap_or(0);
        let last = steps.len().saturating_sub(1);
        let mut action: Option<StepAction> = None;
        self.chrome.live(ui, |ui| {
            ui.horizontal(|ui| {
                if ui.button("Add").on_hover_text("Add a step at the end").clicked() {
                    action = Some(StepAction::Add);
                }
                if ui
                    .add_enabled(steps.len() > 1, egui::Button::new("Remove"))
                    .on_hover_text("Remove this step — its parts move to the one beside it")
                    .clicked()
                {
                    action = Some(StepAction::Remove);
                }
                if ui.add_enabled(index > 0, egui::Button::new("Up")).clicked() {
                    action = Some(StepAction::MoveUp);
                }
                if ui.add_enabled(index < last, egui::Button::new("Down")).clicked() {
                    action = Some(StepAction::MoveDown);
                }
            });
        });

        ui.add_space(4.0);
        // The box edits its own copy and hands it over as it goes. Rebuilding
        // it from the model every frame instead made typing fight the widget.
        let name_of = |id| {
            steps
                .iter()
                .find(|(step, _, _)| *step == id)
                .map(|(_, name, _)| name.clone())
                .unwrap_or_default()
        };
        if self.step_name_for != Some(self.current_step) {
            self.step_name_for = Some(self.current_step);
            self.step_name = name_of(self.current_step);
        }
        self.chrome.live(ui, |ui| {
            if ui
                .add(
                    egui::TextEdit::singleline(&mut self.step_name)
                        .hint_text("Step name")
                        .desired_width(f32::INFINITY),
                )
                .changed()
            {
                action = Some(StepAction::Rename(self.step_name.clone()));
            }
        });

        if let Some(action) = action {
            self.apply_step_action(action);
        }

        if self.settings.steps.show_cumulative {
            ui.add_space(6.0);
            let (parts, weight) = self.totals_through(self.current_step);
            ui::kv(ui, "Parts so far", &ui::thousands(parts as u64));
            ui::kv(
                ui,
                "Weight so far",
                &ui::analyze::weight(weight, self.settings.analyze.weight),
            );
        }

        if let Some(selected) = self.selection {
            ui.add_space(4.0);
            self.chrome.live(ui, |ui| {
                if ui
                    .add_sized(
                        [ui.available_width(), 22.0],
                        egui::Button::new("Move selection to this step"),
                    )
                    .clicked()
                {
                    let step = self.current_step;
                    if self.workspace.set_part_step(selected, step) {
                        self.status = "Moved to this step.".into();
                    }
                }
            });
        }

        ui::empty_note(
            ui,
            "A step records which parts have appeared by then. Instruction \
             pages are built from this later; the data comes first.",
        );
    }

    fn apply_step_action(&mut self, action: StepAction) {
        let model_steps = self.workspace.model().steps().len();
        match action {
            StepAction::Add => {
                let id = self.workspace.add_step(format!("Step {}", model_steps + 1));
                self.current_step = id;
                self.step_name_for = None;
                self.status = "Step added.".into();
            }
            StepAction::Remove => {
                let index = self.workspace.model().step_index(self.current_step).unwrap_or(0);
                if self.workspace.remove_step(self.current_step) {
                    let steps = self.workspace.model().steps();
                    let next = index.min(steps.len() - 1);
                    self.current_step = steps[next].id;
                    self.step_name_for = None;
                    self.status = "Step removed — its parts moved across.".into();
                }
            }
            StepAction::MoveUp | StepAction::MoveDown => {
                let index = self.workspace.model().step_index(self.current_step).unwrap_or(0);
                let to = match action {
                    StepAction::MoveUp => index.saturating_sub(1),
                    _ => index + 1,
                };
                if self.workspace.move_step(self.current_step, to) {
                    self.status = "Step reordered.".into();
                }
            }
            StepAction::Rename(name) => self.workspace.rename_step(self.current_step, name),
        }
    }

    /// Parts and grams up to the end of a step, cached between frames.
    fn totals_through(&mut self, step: litor_model::StepId) -> (usize, f32) {
        let key = (self.workspace.revision(), step);
        if self.step_totals.map(|(k, _)| k) != Some(key) {
            let index = self.workspace.model().step_index(step).unwrap_or(0);
            let mut parts = 0;
            let mut weight = 0.0;
            for inst in self.workspace.model().parts_through(index) {
                parts += 1;
                weight += self.catalog.part(inst.part).weight_g;
            }
            self.step_totals = Some((key, (parts, weight)));
        }
        self.step_totals.map(|(_, totals)| totals).unwrap_or((0, 0.0))
    }

    fn inspector_panel(&mut self, ui: &mut egui::Ui) {
        ui.add_space(6.0);
        ui.label(RichText::new("INSPECTOR").strong().color(MUTED).size(11.0));
        ui.add_space(4.0);

        match self.selection.and_then(|id| self.workspace.model().get(id)).cloned() {
            None => {
                ui.label(RichText::new("No selection").color(MUTED).italics());
                ui.add_space(2.0);
                ui.label(RichText::new(self.tool.hint()).color(MUTED).size(11.0));
            }
            Some(inst) => {
                let def = self.catalog.part(inst.part);
                ui.label(RichText::new(&def.name).strong().size(14.0));
                ui.label(RichText::new(format!("#{}", def.designation)).color(MUTED).monospace());
                ui.add_space(6.0);
                // In the units a builder thinks in, with the exact position
                // under it. A part off the grid — from an imported model —
                // says so rather than pretending to whole studs.
                match inst.grid() {
                    Some((pos, orient)) => {
                        kv(ui, "Position", &grid_label(pos));
                        kv(ui, "· in LDU", &format!("{}, {}, {}", pos.x, pos.y, pos.z));
                        kv(ui, "Rotation", &orient.label());
                    }
                    None => {
                        let o = inst.origin();
                        kv(ui, "Position", &format!("{:.1}, {:.1}, {:.1} LDU", o.x, o.y, o.z));
                        kv(ui, "Rotation", "free");
                    }
                }
                kv(
                    ui,
                    "Color",
                    &format!("{} · {}", self.catalog.color_name(inst.color), inst.color),
                );
                kv(
                    ui,
                    "Weight",
                    &format!("{:.2} g · {}", def.weight_g, def.weight_grade.label()),
                );
                kv(ui, "Top studs", &def.top_stud_count().to_string());
                kv(ui, "Category", self.catalog.category_of(inst.part));
                let step = self
                    .workspace
                    .model()
                    .step(inst.step)
                    .map(|s| s.name.clone())
                    .unwrap_or_else(|| "—".into());
                kv(ui, "Step", &step);
                if self.catalog.has_availability() {
                    let made = match self.catalog.colors_for(inst.part) {
                        Some((codes, litor_parts::availability::Source::Exact)) => {
                            format!("{} colours", codes.len())
                        }
                        Some((codes, litor_parts::availability::Source::Variant)) => {
                            format!("{} colours (base part)", codes.len())
                        }
                        None => "not in the catalogue".to_owned(),
                    };
                    kv(ui, "Made in", &made);
                }
                kv(ui, "Geometry", self.catalog.source(inst.part).label());

                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    // Turning works whether the part is on the grid or
                    // carries a transform of its own.
                    if ui.button("Rotate").clicked() {
                        let r = self.workspace.turn_part(
                            &self.catalog,
                            inst.id,
                            Orientation::IDENTITY.yaw_cw(),
                        );
                        self.report(r, "Rotated.");
                    }
                    if ui.button("Delete").clicked() {
                        let r = self.workspace.remove_part(&self.catalog, inst.id);
                        self.selection = None;
                        self.report(r, "Deleted.");
                    }
                });
            }
        }

        ui.add_space(12.0);
        ui.separator();
        ui.label(RichText::new("ANALYZE").strong().color(MUTED).size(11.0));
        ui.add_space(4.0);

        let a = &self.analysis;
        kv(ui, "Parts", &a.part_count.to_string());
        kv(ui, "Batches", &a.distinct_batches.to_string());
        kv(ui, "Total weight", &format_weight(a.total_weight_g));
        kv(
            ui,
            "Centre of mass",
            &format!(
                "{:.0}, {:.0}, {:.0} LDU",
                a.centre_of_mass[0], a.centre_of_mass[1], a.centre_of_mass[2]
            ),
        );
        kv(ui, "Connections", &a.connections.len().to_string());
        let studs: u32 = a.connections.iter().map(|c| c.studs).sum();
        kv(ui, "Studs engaged", &studs.to_string());

        if !a.floating.is_empty() {
            ui.add_space(2.0);
            ui.label(
                RichText::new(format!("{} unsupported part(s)", a.floating.len()))
                    .color(WARN)
                    .size(12.0),
            );
        }
        if a.free_parts > 0 {
            ui.label(
                RichText::new(format!(
                    "{} part(s) not examined — imported, off the lattice",
                    thousands(a.free_parts as u64)
                ))
                .color(MUTED)
                .size(11.0),
            );
        }

        ui.add_space(8.0);
        // §21.1: a signed margin in millimetres, never a bare percentage.
        let (tint, verdict) = match a.balance {
            Balance::Stable => (GOOD, a.balance.label()),
            Balance::Marginal => (WARN, a.balance.label()),
            Balance::Unstable => (BAD, a.balance.label()),
            Balance::Unknown | Balance::Indeterminate => (MUTED, a.balance.label()),
        };
        ui.horizontal(|ui| {
            ui.label(RichText::new("Balance").color(MUTED).size(12.0));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(RichText::new(verdict).color(tint).strong().size(12.0));
            });
        });
        if a.balance == Balance::Indeterminate {
            ui.label(
                RichText::new(format!(
                    "{} freely-placed parts — balance follows connections, and \
                     those are not worked out off the lattice yet",
                    thousands(a.free_parts as u64)
                ))
                .color(MUTED)
                .size(10.0),
            );
        }
        if !matches!(a.balance, Balance::Unknown | Balance::Indeterminate) {
            kv(ui, "Margin", &format!("{:+.1} mm", a.balance_margin_mm));
            ui.label(
                RichText::new(if a.balance_margin_mm >= 0.0 {
                    "Centre of mass inside the support area"
                } else {
                    "Centre of mass outside the support area"
                })
                .color(MUTED)
                .size(10.0),
            );
        }
        ui.add_space(4.0);
        ui.label(RichText::new("Simulation Estimate").color(MUTED).italics().size(10.0));
    }

    /// The status bar: what the builder is doing, and — only if asked —
    /// what the renderer is doing.
    ///
    /// Draw calls and triangle counts are the engine's business. They used to
    /// sit between the part count and the model's weight, which put a
    /// profiler in front of everyone building a house.
    fn status_bar(&mut self, ui: &mut egui::Ui) {
        let stats = self.renderer.stats();
        ui.horizontal(|ui| {
            let cell = |ui: &mut egui::Ui, text: String| {
                ui.label(RichText::new(text).monospace().size(11.0).color(MUTED));
                ui.separator();
            };
            ui.add_space(4.0);
            cell(ui, format!("{} parts", thousands(self.analysis.part_count as u64)));

            match self.tab {
                Tab::Analyze => {
                    cell(ui, ui::analyze::weight(
                        self.analysis.total_weight_g,
                        self.settings.analyze.weight,
                    ));
                    cell(
                        ui,
                        match self.analysis.balance {
                            Balance::Unknown => "no contact".into(),
                            Balance::Indeterminate => "balance not computed".into(),
                            _ => format!(
                                "{} {:+.1}mm",
                                self.analysis.balance.label(),
                                self.analysis.balance_margin_mm
                            ),
                        },
                    );
                }
                Tab::Photo => {
                    let (w, h) = self.scene.export_resolution();
                    cell(ui, format!("{} · {w}x{h}", self.scene.lens.label()));
                }
                _ => {
                    let steps = self.workspace.model().steps();
                    let index = self.workspace.model().step_index(self.current_step).unwrap_or(0);
                    cell(ui, format!("step {} / {}", index + 1, steps.len()));
                    cell(ui, format!("snap {}", if self.settings.build.snap { "on" } else { "off" }));
                    cell(ui, format!("grid {} st", self.settings.build.grid_studs));
                }
            }

            if self.settings.advanced.diagnostics {
                cell(ui, format!("{} draw calls", stats.draw_calls));
                cell(ui, format!("{} tris", thousands(stats.triangles as u64)));
                cell(ui, format!("LOD {}", self.renderer.lod()));
                cell(
                    ui,
                    match self.thumbnails.pending() {
                        0 => format!("{} thumbs", self.thumbnails.cached()),
                        n => format!("{} thumbs (+{n})", self.thumbnails.cached()),
                    },
                );
                cell(
                    ui,
                    if self.catalog.has_ldraw() {
                        format!("LDraw · {} loaded", self.catalog.resolved_count())
                    } else {
                        "procedural parts".into()
                    },
                );
            }

            ui.label(RichText::new(&self.status).size(11.0));
        });
    }

    // -- viewport ------------------------------------------------------------

    /// Point the renderer at the open workspace.
    ///
    /// BUILD wants a measured grid and no shadow: it is a drawing to work on.
    /// PHOTO wants the opposite — a seamless sweep, a cast shadow and no
    /// construction lines at all.
    fn configure_renderer(&mut self) {
        match self.tab {
            // BUILD, POSE and ANALYZE all want a drawing to work on.
            Tab::Build | Tab::Pose | Tab::Analyze => {
                self.renderer.set_show_grid(self.settings.viewport.show_grid);
                self.renderer.set_show_backdrop(false);
                self.renderer.set_show_edges(self.settings.viewport.show_edges);
                self.renderer.set_clear_color(wgpu::Color {
                    r: 0.043,
                    g: 0.047,
                    b: 0.055,
                    a: 1.0,
                });
                self.renderer.set_photo(litor_render::PhotoParams {
                    // No sweep for a shadow to land on, so it would only
                    // darken the model for nothing.
                    shadow_strength: 0.0,
                    ..Default::default()
                });
            }
            Tab::Photo => {
                self.renderer.set_show_grid(false);
                self.renderer.set_show_backdrop(true);
                self.renderer.set_show_edges(false);
                self.renderer.set_clear_color(self.scene.clear_color());
                let (min, max) = self
                    .model_bounds
                    .unwrap_or((Vec3::splat(-100.0), Vec3::splat(100.0)));
                self.renderer.set_photo(self.scene.render_params(min, max));
            }
        }
    }

    fn viewport(&mut self, ui: &mut egui::Ui) {
        let size = ui.available_size();
        if size.x < 1.0 || size.y < 1.0 {
            return;
        }
        let (rect, response) =
            ui.allocate_exact_size(size, egui::Sense::click_and_drag());

        // In PHOTO the render target is the *photograph*, not the window: the
        // frame is whatever shape the chosen aspect ratio asks for, centred,
        // with the rest of the viewport dimmed away.
        let frame = if self.tab.is_photo() {
            photo::frame_rect(rect, self.scene.aspect)
        } else {
            rect
        };
        if self.tab.is_photo() {
            self.camera.fov_y = self.scene.lens.vertical_fov();
        }
        self.configure_renderer();

        let ppp = ui.ctx().pixels_per_point();
        let (pw, ph) = ((frame.width() * ppp) as u32, (frame.height() * ppp) as u32);
        if self.renderer.resize(&self.device, pw, ph) {
            self.register_viewport_texture();
        }

        let aspect = pw as f32 / ph.max(1) as f32;
        self.handle_input(ui, &response, frame, aspect);
        self.renderer
            .set_detail_scale(self.camera.pixels_per_ldu(ph as f32));

        let view_proj = self.camera.view_projection(aspect);
        let placement = self.cursor_placement(&response, rect, view_proj);

        self.sync_gpu(view_proj, placement);

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("litor.frame") });
        self.renderer.render(
            &self.queue,
            &mut encoder,
            litor_render::CameraView {
                view_proj,
                eye: self.camera.eye(),
                light_dir: Vec3::new(0.45, 0.82, 0.35),
            },
        );
        self.queue.submit([encoder.finish()]);

        if let Some(tex) = self.viewport_tex {
            ui.painter().image(
                tex,
                frame,
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }
        if self.tab.is_photo() {
            photo::paint_letterbox(ui.painter(), rect, frame);
            photo::paint_guides(ui.painter(), frame, &self.scene);
        }
        // Fill in a few part thumbnails per frame. Doing this here rather than
        // in the panel keeps all GPU work for the frame in one place.
        if self.thumbnails.process(&self.device, &self.queue, &self.catalog) {
            ui.ctx().request_repaint();
        }

        // The offscreen target is redrawn every frame, so keep the clock running.
        ui.ctx().request_repaint();
    }

    fn register_viewport_texture(&mut self) {
        let Some(view) = self.renderer.color_view() else { return };
        let mut r = self.egui_renderer.write();
        match self.viewport_tex {
            Some(id) => {
                r.update_egui_texture_from_wgpu_texture(
                    &self.device,
                    view,
                    wgpu::FilterMode::Linear,
                    id,
                );
            }
            None => {
                self.viewport_tex = Some(r.register_native_texture(
                    &self.device,
                    view,
                    wgpu::FilterMode::Linear,
                ));
            }
        }
    }

    /// Screen position → world ray, in the viewport's own coordinates.
    fn ray_at(
        &self,
        pos: egui::Pos2,
        rect: egui::Rect,
        view_proj: glam::Mat4,
    ) -> litor_build::Ray {
        let u = ((pos.x - rect.min.x) / rect.width()).clamp(0.0, 1.0);
        let v = ((pos.y - rect.min.y) / rect.height()).clamp(0.0, 1.0);
        // NDC is Y-up; egui's screen space is Y-down.
        camera_ray(view_proj.inverse(), u * 2.0 - 1.0, 1.0 - v * 2.0)
    }

    fn cursor_placement(
        &mut self,
        response: &egui::Response,
        rect: egui::Rect,
        view_proj: glam::Mat4,
    ) -> Option<litor_build::Placement> {
        let pos = response.hover_pos()?;
        let ray = self.ray_at(pos, rect, view_proj);

        self.hover = self.pick_at(&ray).map(|h| h.id);

        if self.tab != Tab::Build || self.tool != Tool::Place {
            self.preview_orient = None;
            return None;
        }
        let found = self.placement_for(&ray);
        self.preview_orient = found.as_ref().and_then(|(_, orient)| *orient);
        found.map(|(p, _)| p)
    }

    /// What the cursor is over, tested against the parts' real geometry.
    ///
    /// Selection and placement ask different questions and get different
    /// answers on purpose. Selection asks *which brick is under the cursor*,
    /// and a box is a poor stand-in for a brick — see [`pick::pick_exact`].
    /// Placement asks *which face am I stacking onto*, and a box has six faces
    /// where a mesh has ten thousand triangles that happen to point upward.
    fn pick_at(&self, ray: &pick::Ray) -> Option<pick::Hit> {
        pick::pick_exact(
            self.workspace.model(),
            |p| self.catalog.size(p).extent(),
            |p| Some(self.catalog.mesh(p)),
            ray,
        )
    }

    /// Where the active part would go, and how it got there.
    ///
    /// Two answers are possible and the difference matters: the connection
    /// engine seats connectors against connectors, and the grid drops the part
    /// on the nearest surface. Snapping is tried first and the grid catches
    /// what it cannot reach — an empty table, or a part with no connector
    /// data — so building never simply stops working.
    fn placement_for(&self, ray: &pick::Ray) -> Option<(litor_build::Placement, Option<Orientation>)> {
        if self.settings.build.snap {
            // The rotation the builder chose comes first. Only when nothing in
            // reach will take the part that way is it allowed to turn itself —
            // which is what a pin going into a sideways hole needs, and what
            // the Connect tool used to be a whole mode for. Whether it may
            // turn at all is Settings ▸ Build.
            let mut attempts = vec![litor_snap::Allowed::Only(self.active_orient)];
            if self.settings.build.rotate_to_connector {
                attempts.push(litor_snap::Allowed::Any);
            }
            for allow in attempts {
                if let Some(snap) =
                    self.workspace.resolve_snap(&self.catalog, ray, self.active_part, allow)
                {
                    return Some((
                        litor_build::Placement {
                            pos: snap.pos,
                            valid: snap.valid,
                            supported: true,
                        },
                        Some(snap.orient),
                    ));
                }
            }
        }
        if !self.settings.build.fallback_to_grid && self.settings.build.snap {
            return None;
        }
        resolve_placement(
            self.workspace.model(),
            self.workspace.occupancy(),
            |p| self.catalog.size(p).extent(),
            ray,
            self.active_part,
            self.active_orient,
        )
        .map(|p| (p, None))
    }

    fn handle_input(
        &mut self,
        ui: &mut egui::Ui,
        response: &egui::Response,
        rect: egui::Rect,
        aspect: f32,
    ) {
        let (shift, scroll) = ui.input(|i| (i.modifiers.shift, i.smooth_scroll_delta.y));

        if response.dragged_by(egui::PointerButton::Middle)
            || (shift && response.dragged_by(egui::PointerButton::Primary))
        {
            let d = response.drag_delta();
            self.camera.pan(d.x, d.y, rect.height());
        } else if response.dragged_by(egui::PointerButton::Primary)
            || response.dragged_by(egui::PointerButton::Secondary)
        {
            let d = response.drag_delta();
            self.camera.orbit(d.x, d.y);
        }

        if response.hovered() && scroll.abs() > 0.0 {
            self.camera.zoom(scroll);
        }

        if self.tab == Tab::Build
            && response.clicked()
            && let Some(pos) = response.interact_pointer_pos()
        {
            self.act_at(pos, rect, aspect);
        }

        self.handle_keys(ui);
    }

    fn act_at(&mut self, pos: egui::Pos2, rect: egui::Rect, aspect: f32) {
        let view_proj = self.camera.view_projection(aspect);
        let ray = self.ray_at(pos, rect, view_proj);
        let hit = self.pick_at(&ray);

        match self.tool {
            Tool::Place => {
                let Some((p, snapped)) = self.placement_for(&ray) else {
                    self.status = "Nothing under the cursor to build on.".into();
                    return;
                };
                let orient = snapped.unwrap_or(self.active_orient);
                // Prevent refuses; Warn and Allow both place, and Warn says so.
                let policy = self.settings.build.collision;
                self.workspace
                    .set_allow_overlap(policy != crate::settings::Collision::Prevent);
                let overlapping = match policy {
                    crate::settings::Collision::Warn => self
                        .workspace
                        .blockers(&self.catalog, self.active_part, p.pos, orient)
                        .len(),
                    _ => 0,
                };
                match self.workspace.add_part(
                    &self.catalog,
                    self.active_part,
                    self.active_color,
                    p.pos,
                    orient,
                    match self.settings.steps.add_to {
                        crate::settings::AddTo::CurrentStep => self.current_step,
                        crate::settings::AddTo::LastStep => self.workspace.model().last_step(),
                    },
                ) {
                    Ok(id) => {
                        self.selection = Some(id);
                        self.status = if overlapping > 0 {
                            format!("Placed — overlapping {overlapping} part(s).")
                        } else {
                            match snapped {
                                Some(_) => format!("Snapped at {}.", grid_label(p.pos)),
                                None if p.supported => {
                                    format!("Placed at {}.", grid_label(p.pos))
                                }
                                None => "Placed — unsupported, nothing beneath it.".into(),
                            }
                        };
                    }
                    Err(e) => self.status = format!("Blocked — {e}"),
                }
            }
            Tool::Select => {
                self.selection = hit.map(|h| h.id);
                self.status = match self.selection {
                    Some(_) => "Selected.".into(),
                    None => "Nothing there.".into(),
                };
            }
        }
    }

    fn handle_keys(&mut self, ui: &mut egui::Ui) {
        use egui::Key;

        // A name being typed into a box is not a shortcut. Without this, "r"
        // in a step name rotates the selection and the arrow keys move it.
        if ui.ctx().egui_wants_keyboard_input() {
            return;
        }
        let (pressed, modifiers) = ui.input(|i| {
            (
                [
                    Key::R, Key::Delete, Key::Backspace, Key::Escape, Key::F,
                    Key::ArrowLeft, Key::ArrowRight, Key::ArrowUp, Key::ArrowDown,
                    Key::Z, Key::Y,
                ]
                .into_iter()
                .filter(|k| i.key_pressed(*k))
                .collect::<Vec<_>>(),
                i.modifiers,
            )
        });

        for key in pressed {
            match key {
                Key::Z if modifiers.command => self.undo(modifiers.shift),
                Key::Y if modifiers.command => {
                    self.workspace.redo(&self.catalog);
                }
                Key::R => {
                    let rot = if modifiers.shift {
                        self.active_orient.yaw_ccw()
                    } else {
                        self.active_orient.yaw_cw()
                    };
                    self.active_orient = rot;
                    if let Some(id) = self.selection {
                        let turn = if modifiers.shift {
                            Orientation::IDENTITY.yaw_ccw()
                        } else {
                            Orientation::IDENTITY.yaw_cw()
                        };
                        let r = self.workspace.turn_part(&self.catalog, id, turn);
                        self.report(r, "Rotated.");
                    } else {
                        self.status = format!("Placing at {}.", rot.label());
                    }
                }
                Key::Delete | Key::Backspace => {
                    if let Some(id) = self.selection.take() {
                        let r = self.workspace.remove_part(&self.catalog, id);
                        self.report(r, "Deleted.");
                    }
                }
                Key::Escape => {
                    // Whichever is in hand: the part being placed, then the
                    // selection. One key, in the order a builder expects.
                    if self.tool == Tool::Place {
                        self.tool = Tool::Select;
                        self.status = "Stopped placing.".into();
                    } else {
                        self.selection = None;
                    }
                }
                Key::F => self.frame_model(),
                Key::ArrowLeft | Key::ArrowRight | Key::ArrowUp | Key::ArrowDown => {
                    self.nudge(key, modifiers.shift);
                }
                _ => {}
            }
        }
    }

    /// One press of an arrow key moves one step of the build grid.
    ///
    /// Positions are in LDU now, and a step of 1 LDU is 0.4 mm — a fortieth of
    /// a stud. Nothing in building is measured that way: the step is the grid
    /// size the toolbar shows, and a plate vertically.
    fn nudge(&mut self, key: egui::Key, vertical: bool) {
        let Some(inst) = self.selection.and_then(|id| self.workspace.model().get(id)).cloned()
        else {
            return;
        };
        let (across, up) = self.nudge_step();
        let delta = match (key, vertical) {
            (egui::Key::ArrowLeft, _) => litor_model::Pos::new(-across, 0, 0),
            (egui::Key::ArrowRight, _) => litor_model::Pos::new(across, 0, 0),
            (egui::Key::ArrowUp, false) => litor_model::Pos::new(0, 0, -across),
            (egui::Key::ArrowDown, false) => litor_model::Pos::new(0, 0, across),
            (egui::Key::ArrowUp, true) => litor_model::Pos::new(0, up, 0),
            (egui::Key::ArrowDown, true) => litor_model::Pos::new(0, -up, 0),
            _ => return,
        };
        let r = self.workspace.move_part(&self.catalog, inst.id, delta);
        self.report(r, &format!("Moved {}.", self.step_label()));
    }

    /// Read the rig off the model again, and forget any pose.
    ///
    /// A pose is a set of angles keyed by joint, and the joints are numbered
    /// afresh each time the rig is built — so keeping the old angles would
    /// apply somebody else's numbers to new joints.
    fn rebuild_rig(&mut self) {
        self.rebuild_rig_quietly();
        self.status = format!(
            "Auto-rig — {} joints over {} segments.",
            self.rig.joints.len(),
            self.rig.segments.len()
        );
    }

    /// The same, without taking the status bar from whatever just loaded.
    fn rebuild_rig_quietly(&mut self) {
        self.rig = self.workspace.rig(&self.catalog);
        self.pose_draft.selected_pose = None;
        self.pose.clear();
        self.posed.clear();
        self.pose_draft.selected = None;
        self.posing.clear();
        self.uploaded = None;
    }

    /// Work out what the selected joint carries, for the viewport highlight.
    fn refresh_highlight(&mut self) {
        self.posing = self
            .pose_draft
            .selected
            .map(|id| self.rig.moved_by(id).into_iter().collect())
            .unwrap_or_default();
        self.uploaded = None;
    }

    fn refresh_pose(&mut self) {
        self.posed = litor_build::rig::pose_transforms(self.workspace.model(), &self.rig, &self.pose);
        self.uploaded = None;
    }

    fn pose_action(&mut self, action: ui::pose::PoseAction) {
        use ui::pose::PoseAction;
        match action {
            PoseAction::Rebuild => self.rebuild_rig(),
            PoseAction::Select(_) => self.refresh_highlight(),
            PoseAction::Turn(joint, angles) => {
                if let Some(joint) = self.rig.joint(joint).copied() {
                    self.pose.set(&joint, angles);
                    self.refresh_pose();
                }
            }
            PoseAction::ResetJoint(joint) => {
                if let Some(joint) = self.rig.joint(joint).copied() {
                    self.pose.set(&joint, [0.0; 3]);
                    self.refresh_pose();
                }
            }
            PoseAction::SetLimits(joint, limits) => {
                if let Some(j) = self.rig.joints.iter_mut().find(|j| j.id == joint) {
                    j.limits = limits;
                }
                // Tightening a limit must take hold of the angle the joint is
                // already at, or the model stays somewhere the joint no longer
                // allows and the slider disagrees with the viewport.
                if let Some(joint) = self.rig.joint(joint).copied() {
                    let held = self.pose.get(joint.id);
                    self.pose.set(&joint, held);
                    self.refresh_pose();
                }
            }
            PoseAction::SavePose => {
                let name = self.pose_draft.pose_name.trim().to_owned();
                if !name.is_empty() {
                    self.poses.save(&name, &self.rig, &self.pose);
                    self.pose_draft.selected_pose = self.poses.position(&name);
                    self.pose_draft.pose_name.clear();
                    self.status = format!("Saved pose '{name}'.");
                }
            }
            PoseAction::LoadPose(index) => {
                if let Some((pose, lost)) = self.poses.load(index, &self.rig) {
                    let name = self.poses.poses[index].name.clone();
                    self.pose = pose;
                    self.refresh_pose();
                    self.status = if lost == 0 {
                        format!("Pose '{name}'.")
                    } else {
                        format!("Pose '{name}' — {lost} joints are no longer in the rig.")
                    };
                }
            }
            PoseAction::DeletePose(index) => {
                if let Some(gone) = self.poses.remove(index) {
                    self.pose_draft.selected_pose = None;
                    self.status = format!("Deleted pose '{}'.", gone.name);
                }
            }
            PoseAction::ResetAll => {
                self.pose.clear();
                self.refresh_pose();
                self.status = "Pose cleared.".into();
            }
            PoseAction::Bake => {
                let moved = self.posed.len();
                self.workspace.apply_pose(&self.catalog, &self.posed);
                self.pose.clear();
                self.posed.clear();
                self.rebuild_rig();
                self.status = format!("Pose applied to {moved} parts.");
            }
        }
    }

    /// Focus or isolate an assembly.
    fn submodel_action(&mut self, action: ui::build::SubmodelAction) {
        match action {
            ui::build::SubmodelAction::Isolate(on) => self.isolate_submodel = on,
            ui::build::SubmodelAction::Focus(id) => {
                // Clicking the assembly already in focus lets it go, so there
                // is always a way back to the whole model.
                if self.active_submodel == Some(id) {
                    self.active_submodel = None;
                    self.frame_model();
                    self.status = "Showing the whole model.".into();
                    return;
                }
                self.active_submodel = Some(id);
                let name = self
                    .workspace
                    .model()
                    .submodel(id)
                    .map(|s| s.name.clone())
                    .unwrap_or_default();
                let parts = self.frame_submodel(id);
                self.status = if parts == 0 {
                    format!("{name} — nothing in it but other assemblies.")
                } else {
                    format!("{name} — {parts} parts.")
                };
            }
        }
    }

    /// Point the camera at one assembly. Returns how many parts it holds.
    fn frame_submodel(&mut self, id: litor_model::SubmodelId) -> usize {
        let aspect = {
            let (w, h) = self.renderer.size();
            w as f32 / h.max(1) as f32
        };
        let mut bounds: Option<litor_model::Aabb> = None;
        let mut parts = 0;
        for inst in self.workspace.model().iter() {
            if !self.workspace.model().submodel_contains(id, inst.submodel) {
                continue;
            }
            parts += 1;
            let b = inst.aabb(self.catalog.size(inst.part).extent());
            bounds = Some(bounds.map_or(b, |acc: litor_model::Aabb| acc.union(b)));
        }
        if let Some(b) = bounds {
            self.camera.frame(Vec3::from(b.min), Vec3::from(b.max), aspect);
        }
        parts
    }

    /// The grid step in LDU: across, and up.
    fn nudge_step(&self) -> (i32, i32) {
        nudge_step(self.settings.build.grid_studs)
    }

    fn step_label(&self) -> String {
        let studs = self.settings.build.grid_studs;
        if (studs - 1.0).abs() < 0.001 {
            "one stud".into()
        } else {
            format!("{studs} studs")
        }
    }

    // -- gpu sync ------------------------------------------------------------

    fn sync_gpu(&mut self, _view_proj: glam::Mat4, placement: Option<litor_build::Placement>) {
        // The step being reviewed changes what is drawn, so it is part of the
        // key: otherwise stepping through the build would show the same frame.
        let key = (
            self.workspace.revision(),
            self.selection,
            self.hover,
            self.current_step,
            self.step_view,
            self.active_submodel,
            self.isolate_submodel,
            // Only in POSE: the highlight is about the rig, and it would be
            // noise over a model somebody is building.
            (self.tab == Tab::Pose).then_some(self.pose_draft.selected).flatten(),
            self.pose.turned() as u64,
        );
        if self.uploaded != Some(key) {
            self.uploaded = Some(key);
            self.analysis = match self.step_view {
                StepView::Whole => self.workspace.analyze(&self.catalog),
                // Reviewing step 8 means asking what the model weighs and
                // whether it stands *at* step 8, not when it is finished.
                _ => self.workspace.analyze_through(&self.catalog, self.current_step),
            };

            let current = self.workspace.model().step_index(self.current_step).unwrap_or(0);
            let mut bounds: Option<litor_model::Aabb> = None;
            let mut grouped: HashMap<PartId, Vec<Instance>> = HashMap::new();
            self.future.clear();
            for inst in self.workspace.model().iter() {
                let extent = self.catalog.size(inst.part).extent();
                let index = self.workspace.model().part_step_index(inst).unwrap_or(0);
                if index > current && self.step_view != StepView::Whole {
                    if self.settings.steps.future == crate::settings::FutureSteps::Ghost {
                        let mut color = self.catalog.color(inst.color).linear();
                        color[3] = self.settings.viewport.future_opacity;
                        self.future.push((
                            inst.part,
                            Instance::new(inst.model_matrix(extent), color, 0),
                        ));
                    }
                    continue;
                }

                // Outside the assembly being worked on: still there, faded
                // back. Hiding it outright loses the context that makes a
                // wing recognisable as a wing.
                if let Some(active) = self.active_submodel
                    && self.isolate_submodel
                    && !self.workspace.model().submodel_contains(active, inst.submodel)
                {
                    let mut color = self.catalog.color(inst.color).linear();
                    color[3] = self.settings.viewport.future_opacity;
                    self.future
                        .push((inst.part, Instance::new(inst.model_matrix(extent), color, 0)));
                    continue;
                }

                let b = inst.aabb(extent);
                bounds = Some(bounds.map_or(b, |acc: litor_model::Aabb| acc.union(b)));
                let mut flags = 0;
                if Some(inst.id) == self.selection && self.settings.viewport.highlight_selected {
                    flags |= FLAG_SELECTED;
                } else if Some(inst.id) == self.hover && self.settings.viewport.highlight_hovered {
                    flags |= FLAG_HOVERED;
                } else if self.posing.contains(&inst.id) {
                    // What this joint moves. A joint is a place, not a part,
                    // and the only way to see which one you have hold of is to
                    // light up what it carries.
                    flags |= FLAG_SELECTED;
                }
                grouped.entry(inst.part).or_default().push(Instance::new(
                    self.posed
                        .get(&inst.id)
                        .map_or_else(|| inst.model_matrix(extent), |t| t.to_mat4()),
                    self.catalog.color(inst.color).linear(),
                    flags,
                ));
            }
            self.renderer
                .set_instances(&self.device, &self.queue, &self.catalog, &grouped);
            self.model_bounds = bounds.map(|b| (Vec3::from(b.min), Vec3::from(b.max)));
        }

        // Ghost preview.
        let ghost = placement.map(|p| {
            let probe = litor_model::PartInstance::on_grid(
                PartInstanceId(u64::MAX),
                self.active_part,
                self.active_color,
                p.pos,
                self.preview_orient.unwrap_or(self.active_orient),
                litor_model::StepId::FIRST,
            );
            let mut color = self.catalog.color(self.active_color).linear();
            color[3] = self.settings.viewport.ghost_opacity;
            (
                self.active_part,
                Instance::new(
                    probe.model_matrix(self.catalog.size(self.active_part).extent()),
                    color,
                    if p.valid { 0 } else { FLAG_INVALID },
                ),
            )
        });
        // One blended pass carries both: the steps still to come, and the part
        // under the cursor.
        let mut ghosts = self.future.clone();
        ghosts.extend(ghost);
        self.renderer
            .set_ghosts(&self.device, &self.queue, &self.catalog, &ghosts);

        let lines = self.overlay_lines(placement);
        self.renderer.set_overlay(&self.device, &self.queue, &lines);
    }

    fn overlay_lines(&self, placement: Option<litor_build::Placement>) -> Vec<LineVertex> {
        let mut lines = Vec::new();

        // The selected joint: where it turns, and about what. A highlight on
        // the parts says *what* moves; this says *where the hinge is*, which
        // is the thing you cannot work out by looking at the bricks.
        if self.tab == Tab::Pose
            && let Some(joint) = self.pose_draft.selected.and_then(|id| self.rig.joint(id))
        {
            let pivot = joint.pivot;
            let c = [0.35, 0.75, 1.0, 0.95];
            // A small cross at the pivot, so it reads as a point rather than
            // a line that happens to pass through one.
            for axis in [Vec3::X, Vec3::Y, Vec3::Z] {
                lines.push(LineVertex::new(pivot - axis * 6.0, c));
                lines.push(LineVertex::new(pivot + axis * 6.0, c));
            }
            // A ball has no one axis to draw, and drawing one would be
            // claiming it turns about that and nothing else.
            if !joint.is_ball() {
                let arm = joint.axis.normalize_or(Vec3::Y) * 30.0;
                let faint = [c[0], c[1], c[2], 0.45];
                lines.push(LineVertex::new(pivot - arm, faint));
                lines.push(LineVertex::new(pivot + arm, faint));
            }
        }

        if let Some(p) = placement {
            // Footprint outline on the plane the part will land on. The
            // position is the part's origin, so the outline comes from its
            // rotated box rather than from a corner and a size.
            let orient = self.preview_orient.unwrap_or(self.active_orient);
            let (lo, hi) = self.catalog.size(self.active_part).extent().rotated(orient);
            let y = (p.pos.y + lo.y) as f32 + 0.5;
            let (x0, z0) = ((p.pos.x + lo.x) as f32, (p.pos.z + lo.z) as f32);
            let (x1, z1) = ((p.pos.x + hi.x) as f32, (p.pos.z + hi.z) as f32);
            let c = if p.valid {
                [0.25, 0.85, 0.45, 0.95]
            } else {
                [0.95, 0.30, 0.25, 0.95]
            };
            let corners = [
                Vec3::new(x0, y, z0),
                Vec3::new(x1, y, z0),
                Vec3::new(x1, y, z1),
                Vec3::new(x0, y, z1),
            ];
            for i in 0..4 {
                lines.push(LineVertex::new(corners[i], c));
                lines.push(LineVertex::new(corners[(i + 1) % 4], c));
            }
        }

        lines.extend(self.gizmo_lines());

        if !self.settings.viewport.show_centre_of_mass || self.analysis.part_count == 0 {
            return lines;
        }

        // Support polygon on the ground.
        let poly = &self.analysis.support_polygon;
        if poly.len() >= 3 {
            let c = [0.35, 0.55, 0.95, 0.8];
            for i in 0..poly.len() {
                let a = poly[i];
                let b = poly[(i + 1) % poly.len()];
                lines.push(LineVertex::new(Vec3::new(a[0], 0.6, a[1]), c));
                lines.push(LineVertex::new(Vec3::new(b[0], 0.6, b[1]), c));
            }
        }

        // Centre of mass: a crosshair plus its plumb line to the ground.
        let com = Vec3::from(self.analysis.centre_of_mass);
        let c = match self.analysis.balance {
            Balance::Unstable => [0.95, 0.35, 0.30, 1.0],
            Balance::Marginal => [0.95, 0.70, 0.25, 1.0],
            _ => [0.40, 0.85, 0.55, 1.0],
        };
        let arm = 14.0;
        for axis in [Vec3::X, Vec3::Y, Vec3::Z] {
            lines.push(LineVertex::new(com - axis * arm, c));
            lines.push(LineVertex::new(com + axis * arm, c));
        }
        lines.push(LineVertex::new(com, [c[0], c[1], c[2], 0.9]));
        lines.push(LineVertex::new(Vec3::new(com.x, 0.6, com.z), [c[0], c[1], c[2], 0.15]));

        lines
    }

    /// The move and rotate gizmo on the selection — checklist §1 and §3 P0.
    ///
    /// Drawn, not grabbable. Where a gizmo sits and how much of the part it
    /// covers is a layout question, and it cannot be answered by imagining it;
    /// the handles are the size they will be when they work.
    fn gizmo_lines(&self) -> Vec<LineVertex> {
        let Some(inst) = self.selection.and_then(|id| self.workspace.model().get(id)) else {
            return Vec::new();
        };
        let aabb = inst.aabb(self.catalog.size(inst.part).extent());
        let centre = (Vec3::from(aabb.min) + Vec3::from(aabb.max)) * 0.5;
        let reach = (Vec3::from(aabb.max) - Vec3::from(aabb.min)).max_element() * 0.5 + 26.0;

        let mut lines = Vec::new();
        let axes = [
            (Vec3::X, [0.95, 0.35, 0.35, 0.9]),
            (Vec3::Y, [0.45, 0.90, 0.50, 0.9]),
            (Vec3::Z, [0.40, 0.60, 0.95, 0.9]),
        ];
        for (axis, color) in axes {
            let tip = centre + axis * reach;
            lines.push(LineVertex::new(centre, color));
            lines.push(LineVertex::new(tip, color));
            // A two-line arrowhead, in the plane of the other two axes.
            let side = if axis == Vec3::Y { Vec3::X } else { Vec3::Y };
            for sign in [-1.0, 1.0] {
                lines.push(LineVertex::new(tip, color));
                lines.push(LineVertex::new(tip - axis * 7.0 + side * 4.0 * sign, color));
            }
        }

        // The rotation ring: quarter turns about Y are all the build grid has.
        let ring = [0.85, 0.80, 0.45, 0.55];
        let radius = reach * 0.72;
        const SEGMENTS: usize = 48;
        for i in 0..SEGMENTS {
            let angle = |k: usize| k as f32 / SEGMENTS as f32 * std::f32::consts::TAU;
            let point = |k: usize| {
                let (sin, cos) = angle(k).sin_cos();
                centre + Vec3::new(cos * radius, 0.0, -sin * radius)
            };
            lines.push(LineVertex::new(point(i), ring));
            lines.push(LineVertex::new(point(i + 1), ring));
        }
        lines
    }

    // -- importing -----------------------------------------------------------

    /// Ask for a file and read it.
    fn pick_and_import(&mut self) {
        let picked = rfd::FileDialog::new()
            .add_filter("Models", &["io", "ldr", "mpd"])
            .set_title("Import a model")
            .pick_file();
        if let Some(path) = picked {
            self.import_file(&path);
        }
    }

    /// Replace the model with one from a file.
    ///
    /// Imported parts arrive with free transforms — a real Studio model turns
    /// parts by fifteen degrees and places them a third of an LDU off the
    /// lattice — so they are placed exactly as the file says rather than being
    /// rounded onto the build grid, which would quietly rebuild the model
    /// slightly wrong.
    fn import_file(&mut self, path: &std::path::Path) {
        let model = match litor_io::read(path) {
            Ok(model) => model,
            Err(e) => {
                self.status = format!("Could not read {} — {e}", path.display());
                return;
            }
        };
        let report = litor_build::import::into_workspace(&mut self.workspace, &self.catalog, &model);

        self.selection = None;
        self.hover = None;
        self.current_step = self.workspace.model().last_step();
        self.step_name_for = None;
        self.step_view = StepView::Whole;
        self.active_submodel = None;
        // An imported model is not a project file yet, so Save has to ask.
        self.document = None;
        self.poses = litor_build::rig::PoseLibrary::default();
        self.rebuild_rig_quietly();
        self.frame_model();
        self.status = report.summary();

        // What could not be read is worth more than a count in a corner.
        for (name, count) in report.unknown_parts.iter().take(3) {
            eprintln!("import: {count} x {name} is not in the catalog");
        }
        for line in report.skipped.iter().take(3) {
            eprintln!("import: {line}");
        }
    }

    // -- project i/o ---------------------------------------------------------

    /// Save over the file this model came from, or ask where to put it.
    ///
    /// Save used to write to one fixed scratch path. That was fine while the
    /// only model was the demo and dangerous the moment Open could reach a
    /// real file: opening somebody's project and pressing Save would leave
    /// their file untouched and quietly write somewhere else.
    fn save_project(&mut self) {
        match self.document.clone() {
            Some(path) => self.save_to(&path),
            None => self.save_project_as(),
        }
    }

    fn save_project_as(&mut self) {
        let suggested = self
            .document
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "model.litor".to_owned());
        let picked = rfd::FileDialog::new()
            .add_filter("Litor project", &["litor"])
            .set_file_name(suggested)
            .set_title("Save as")
            .save_file();
        if let Some(path) = picked {
            self.save_to(&path);
        }
    }

    fn save_to(&mut self, path: &std::path::Path) {
        let name = path
            .file_stem()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Litor model".to_owned());
        let json = project::to_json_with(
            self.workspace.model(),
            &name,
            |p| self.catalog.designation(p).to_string(),
            &self.poses,
        );
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        self.status = match std::fs::write(path, json) {
            Ok(()) => {
                self.document = Some(path.to_path_buf());
                format!("Saved to {}", path.display())
            }
            Err(e) => format!("Save failed — {e}"),
        };
    }

    /// Open a file — whatever kind it is.
    ///
    /// There is no reason for a builder to know which menu item a `.io`
    /// belongs under. Open takes a project or a model and works out which by
    /// its extension; Import stays for when you mean *this file, into what is
    /// already here*.
    fn open_project(&mut self) {
        let picked = rfd::FileDialog::new()
            .add_filter("Litor projects and models", &["litor", "json", "io", "ldr", "mpd"])
            .add_filter("Litor project", &["litor", "json"])
            .add_filter("Models", &["io", "ldr", "mpd"])
            .set_title("Open")
            .pick_file();
        let Some(path) = picked else { return };
        self.open_path(&path);
    }

    fn open_path(&mut self, path: &std::path::Path) {
        let is_model = path
            .extension()
            .is_some_and(|e| ["io", "ldr", "mpd"].iter().any(|k| e.eq_ignore_ascii_case(k)));
        if is_model {
            self.import_file(path);
            return;
        }

        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) => {
                self.status = format!("Open failed — {e}");
                return;
            }
        };
        match project::from_json_with(
            &text,
            |d| self.catalog.find(d),
            |p| self.catalog.size(p).extent(),
        ) {
            Ok((model, name, poses)) => {
                self.workspace.load_model(&self.catalog, model);
                self.selection = None;
                self.hover = None;
                self.current_step = self.workspace.model().last_step();
                self.step_name_for = None;
                self.step_view = StepView::Whole;
                self.active_submodel = None;
                self.document = Some(path.to_path_buf());
                self.rebuild_rig_quietly();
                self.poses = poses;
                self.frame_model();
                self.status = format!("Opened '{name}' ({} parts).", self.workspace.model().len());
            }
            Err(e) => self.status = format!("Open failed — {e}"),
        }
    }
}

impl LitorApp {
    /// Left dock: where parts come from.
    fn left_dock(&mut self, ui: &mut egui::Ui) {
        ui::build::dock_tabs(
            ui,
            &mut self.build_draft.left_tab,
            &ui::build::LeftTab::ALL,
            ui::build::LeftTab::label,
        );
        match self.build_draft.left_tab {
            ui::build::LeftTab::Parts => self.parts_panel(ui),
            ui::build::LeftTab::Palette => {
                ui::section(ui, "PROJECT PALETTE");
                self.chrome.planned(ui, Tier::P1, |ui| {
                    let _ = ui.add_sized(
                        [ui.available_width(), 22.0],
                        egui::Button::new("From this model"),
                    );
                });
                ui::empty_note(
                    ui,
                    "Colours and parts already used here, plus any you pin.",
                );
                ui::section(ui, "FAVOURITES");
                self.chrome.planned(ui, Tier::P1, |ui| {
                    ui::empty_note(ui, "Nothing pinned yet.");
                });
                ui::section(ui, "RECENTLY USED");
                self.chrome.planned(ui, Tier::P1, |ui| {
                    ui::empty_note(ui, "Parts you place will appear here.");
                });
            }
            ui::build::LeftTab::Reference => {
                ui::build::reference(ui, &self.chrome, &mut self.build_draft)
            }
            ui::build::LeftTab::Collection => {
                ui::section(ui, "MY COLLECTION");
                self.chrome.planned(ui, Tier::P1, |ui| {
                    let _ = ui.add_sized(
                        [ui.available_width(), 22.0],
                        egui::Button::new("Import collection"),
                    );
                    ui::kv_pending(ui, "Owned");
                    ui::kv_pending(ui, "Needed");
                });
                ui::empty_note(
                    ui,
                    "Build from parts you already own. Routed through LEFA \
                     rather than straight to BrickLink.",
                );
            }
        }
    }

    /// Right dock: what is selected, and how the model is organised.
    fn right_dock(&mut self, ui: &mut egui::Ui) {
        ui::build::dock_tabs(
            ui,
            &mut self.build_draft.right_tab,
            &ui::build::RightTab::ALL,
            ui::build::RightTab::label,
        );
        match self.build_draft.right_tab {
            ui::build::RightTab::Inspector => {
                egui::ScrollArea::vertical()
                    .id_salt("litor.inspector.scroll")
                    .show(ui, |ui| {
                        self.inspector_panel(ui);

                        let selected = self
                            .selection
                            .and_then(|id| self.workspace.model().get(id))
                            .cloned();
                        // The numeric panel speaks studs and plates, which a
                        // part off the grid is not measured in; it shows the
                        // origin anyway, since that is where the part is.
                        let position = selected.as_ref().map(|i| {
                            let o = i.origin();
                            [o.x / LDU_PER_STUD, o.y / LDU_PER_PLATE, o.z / LDU_PER_STUD]
                        });
                        let rotation = selected
                            .as_ref()
                            .and_then(|i| i.grid().and_then(|(_, orient)| orient.yaw()))
                            .map(|r| r.radians().to_degrees());
                        ui::build::transform(
                            ui,
                            &self.chrome,
                            &mut self.build_draft,
                            position,
                            rotation,
                        );
                        ui::build::selection_menu(ui, &self.chrome, selected.is_some());
                    });
            }
            ui::build::RightTab::Submodels => {
                let action = ui::build::submodels(
                    ui,
                    &self.chrome,
                    self.workspace.model(),
                    self.active_submodel,
                    self.isolate_submodel,
                );
                if let Some(action) = action {
                    self.submodel_action(action);
                }
            }
            ui::build::RightTab::Steps => self.steps_panel(ui),
        }
    }

    /// The strip above the viewport.
    fn tools_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_centered(|ui| {
            // What a click will do, rather than a row of modes to choose
            // between. Picking a part in the browser arms it; Esc puts it down.
            self.chrome.live(ui, |ui| {
                match self.tool {
                    Tool::Select => {
                        ui.label(RichText::new("Select").strong().size(12.0))
                            .on_hover_text(Tool::Select.hint());
                    }
                    Tool::Place => {
                        ui.label(
                            RichText::new(format!(
                                "Placing {}",
                                self.catalog.part(self.active_part).name
                            ))
                            .strong()
                            .color(ACCENT)
                            .size(12.0),
                        )
                        .on_hover_text(Tool::Place.hint());
                        if ui.small_button("Stop").clicked() {
                            self.tool = Tool::Select;
                        }
                    }
                }
            });
            ui.separator();

            // Drawn, not wired: clone, mirror and replace are checklist P0/P1.
            self.chrome.planned(ui, Tier::P0, |ui| {
                let _ = ui.button("Clone");
                let _ = ui.button("Hide");
                let _ = ui.button("Isolate");
            });
            self.chrome.planned(ui, Tier::P1, |ui| {
                let _ = ui.button("Mirror");
                let _ = ui.button("Replace");
            });
            ui.separator();

            self.chrome.live(ui, |ui| {
                ui.checkbox(&mut self.settings.build.snap, "Snap")
                    .on_hover_text("Seat the part on connectors — studs, pins, axle holes");
            });
            self.chrome.planned(ui, Tier::P0, |ui| {
                ui.checkbox(&mut self.build_draft.collision, "Collision");
            });
            self.chrome.live(ui, |ui| {
                ui.checkbox(&mut self.settings.viewport.show_grid, "Grid");
            });
            self.chrome.planned(ui, Tier::P0, |ui| {
                ui.add(
                    egui::DragValue::new(&mut self.settings.build.grid_studs)
                        .range(0.25..=8.0)
                        .speed(0.25)
                        .suffix(" stud"),
                );
            });

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new(format!(
                        "{} · {} · {}",
                        self.catalog.part(self.active_part).name,
                        self.catalog.color_name(self.active_color),
                        self.active_orient.label()
                    ))
                    .size(11.0)
                    .color(MUTED),
                );
            });
        });
    }
}

impl eframe::App for LitorApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        // The chrome's tint is a preference; keep the copy it draws with in
        // step with the stored one.
        self.chrome.show_state = self.settings.advanced.implementation_status;

        if ui.input(|i| i.modifiers.command && i.key_pressed(egui::Key::Comma)) {
            self.settings_window.open = !self.settings_window.open;
        }

        // A model dropped on the window is the shortest path there is.
        let dropped: Vec<std::path::PathBuf> = ui.ctx().input(|i| {
            i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect()
        });
        if let Some(path) = dropped.first() {
            self.import_file(path);
        }
        ui::settings::show(
            ui.ctx(),
            &mut self.settings_window,
            &mut self.settings,
            &self.chrome,
            &self.catalog,
        );
        if let Some(complaint) = self.settings_complaint.take() {
            self.status = format!("Preferences file ignored — {complaint}");
        }

        egui::Panel::top("litor.top")
            .exact_size(36.0)
            .show(ui, |ui| self.top_bar(ui));

        if self.settings != self.saved_settings {
            match self.settings.save() {
                Ok(()) => self.saved_settings = self.settings.clone(),
                Err(e) => {
                    // Keep the change in this session, and say why it will not
                    // outlive it. Retrying every frame would spam the disk.
                    self.saved_settings = self.settings.clone();
                    self.status = format!("Preferences not saved — {e}");
                }
            }
        }

        egui::Panel::bottom("litor.status")
            .exact_size(26.0)
            .show(ui, |ui| self.status_bar(ui));

        // Only BUILD needs somewhere to take parts from.
        if self.tab == Tab::Build {
            egui::Panel::left("litor.left")
                .resizable(true)
                .default_size(250.0)
                .show(ui, |ui| self.left_dock(ui));
        }

        egui::Panel::right("litor.right")
            .resizable(true)
            .default_size(280.0)
            .show(ui, |ui| match self.tab {
                Tab::Build => self.right_dock(ui),
                Tab::Pose => {
                    let action = ui::pose::panel(
                        ui,
                        &self.chrome,
                        &mut self.pose_draft,
                        &self.rig,
                        &self.pose,
                        &self.poses,
                    );
                    if let Some(action) = action {
                        self.pose_action(action);
                    }
                }
                Tab::Analyze => {
                    self.panel_header(ui, "ANALYZE", ui::settings::Section::Analyze);
                    ui::analyze::panel(
                        ui,
                        &self.chrome,
                        &self.analysis,
                        self.model_bounds.map(|(min, max)| (min.to_array(), max.to_array())),
                        self.settings.analyze,
                    )
                }
                Tab::Photo => {
                    let status = self.export_status.clone();
                    let action = photo::panel(ui, &self.chrome, &mut self.scene, &status);
                    if let Some(preset) = action.apply_camera {
                        self.apply_camera_preset(preset);
                    }
                    if action.export {
                        self.take_photo();
                    }
                }
            });

        if self.tab == Tab::Build {
            egui::Panel::top("litor.tools")
                .exact_size(32.0)
                .show(ui, |ui| self.tools_bar(ui));
        }

        egui::CentralPanel::no_frame().show(ui, |ui| self.viewport(ui));
    }
}

// ---------------------------------------------------------------------------
// small helpers
// ---------------------------------------------------------------------------

/// One colour swatch.
///
/// A transparent colour is drawn over half dark, half light ground: the point
/// of a transparent brick is what you see through it, and a flat chip of
/// colour would hide exactly that.
fn swatch(
    ui: &mut egui::Ui,
    rgb: [u8; 3],
    alpha: u8,
    selected: bool,
    size: f32,
) -> egui::Response {
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let [r, g, b] = rgb;
        if alpha < 255 {
            let inner = rect.shrink(2.0);
            let (left, right) = inner.split_left_right_at_fraction(0.5);
            painter.rect_filled(left, 0.0, Color32::from_gray(32));
            painter.rect_filled(right, 0.0, Color32::from_gray(216));
        }
        painter.rect_filled(rect.shrink(1.0), 4.0, Color32::from_rgba_unmultiplied(r, g, b, alpha));
        if selected {
            painter.rect_stroke(
                rect,
                4.0,
                egui::Stroke::new(2.0, ACCENT),
                egui::StrokeKind::Inside,
            );
        }
    }
    response
}

/// The groups present among the colours on offer, with their counts, in the
/// order the palette lists them.
///
/// Counts are of what is on offer, not of the whole palette: a brick made in
/// 75 colours has its own handful of transparent ones, and "Transparent (302)"
/// would be a promise the part cannot keep. Groups with nothing in them are
/// left out, so the chooser never offers an empty list.
fn groups_of(offered: &[&litor_parts::PaletteColor]) -> Vec<(ColorGroup, usize)> {
    let mut groups: Vec<(ColorGroup, usize)> = Vec::new();
    for entry in offered {
        match groups.iter_mut().find(|(group, _)| *group == entry.group) {
            Some((_, count)) => *count += 1,
            None => groups.push((entry.group, 1)),
        }
    }
    groups
}

/// How far one press of an arrow key moves a part, in LDU: across, and up.
///
/// Horizontally it is the toolbar's grid size, a stud by default. Vertically
/// it is one plate, which is the smallest height the system has.
fn nudge_step(grid_studs: f32) -> (i32, i32) {
    let across = (grid_studs * LDU_PER_STUD).round() as i32;
    (across.max(1), LDU_PER_PLATE as i32)
}

/// A position in studs and plates, which is how a builder reads it.
fn grid_label(pos: litor_model::Pos) -> String {
    let across = |v: i32| {
        let studs = v as f32 / LDU_PER_STUD;
        if studs.fract() == 0.0 { format!("{studs:.0}") } else { format!("{studs:.2}") }
    };
    let up = |v: i32| {
        let plates = v as f32 / LDU_PER_PLATE;
        if plates.fract() == 0.0 { format!("{plates:.0}") } else { format!("{plates:.2}") }
    };
    format!("{} st, {} pl, {} st", across(pos.x), up(pos.y), across(pos.z))
}

fn kv(ui: &mut egui::Ui, key: &str, value: &str) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(key).color(MUTED).size(12.0));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(RichText::new(value).monospace().size(12.0));
        });
    });
}

fn format_weight(grams: f32) -> String {
    if grams >= 1000.0 {
        format!("{:.2} kg", grams / 1000.0)
    } else {
        format!("{grams:.1} g")
    }
}

fn thousands(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weight_switches_to_kilograms() {
        assert_eq!(format_weight(842.0), "842.0 g");
        assert_eq!(format_weight(1240.0), "1.24 kg");
    }

    #[test]
    fn thousands_groups_digits() {
        assert_eq!(thousands(0), "0");
        assert_eq!(thousands(999), "999");
        assert_eq!(thousands(1_000), "1,000");
        assert_eq!(thousands(1_234_567), "1,234,567");
    }

    fn palette_entry(code: u16, group: ColorGroup) -> litor_parts::PaletteColor {
        litor_parts::PaletteColor {
            code,
            name: format!("Colour {code}"),
            lego_name: None,
            legoid: None,
            rgb: [0, 0, 0],
            alpha: 255,
            material: litor_parts::Material::Solid,
            group,
        }
    }

    #[test]
    fn groups_count_what_is_on_offer() {
        let palette = [
            palette_entry(0, ColorGroup::Solid),
            palette_entry(1, ColorGroup::Solid),
            palette_entry(2, ColorGroup::Transparent),
            palette_entry(3, ColorGroup::Chrome),
        ];

        let everything: Vec<&litor_parts::PaletteColor> = palette.iter().collect();
        assert_eq!(
            groups_of(&everything),
            vec![(ColorGroup::Solid, 2), (ColorGroup::Transparent, 1), (ColorGroup::Chrome, 1)]
        );

        // A part made only in two solids and nothing else: the chooser must
        // not offer Transparent or Chrome at all, and must not claim the
        // palette's counts.
        let limited: Vec<&litor_parts::PaletteColor> =
            palette.iter().filter(|c| c.code < 2).collect();
        assert_eq!(groups_of(&limited), vec![(ColorGroup::Solid, 2)]);
    }

    #[test]
    fn groups_keep_the_palettes_order() {
        // The palette is ordered by LDConfig's own sections, and the chooser
        // follows it rather than sorting by count or by name.
        let palette = [
            palette_entry(0, ColorGroup::Transparent),
            palette_entry(1, ColorGroup::Solid),
        ];
        let offered: Vec<&litor_parts::PaletteColor> = palette.iter().collect();
        assert_eq!(
            groups_of(&offered),
            vec![(ColorGroup::Transparent, 1), (ColorGroup::Solid, 1)]
        );
    }

    #[test]
    fn an_arrow_key_moves_a_whole_grid_step_not_one_ldu() {
        // The model stores LDU, so a step of 1 is 0.4 mm — a fortieth of a
        // stud. Nothing in building is measured that way, and moving a brick
        // that far reads as the grid having been lost.
        assert_eq!(nudge_step(1.0), (20, 8), "one stud across, one plate up");
        assert_eq!(nudge_step(2.0), (40, 8));
        assert_eq!(nudge_step(0.5), (10, 8), "half a stud is a real offset");
        assert_eq!(nudge_step(0.25), (5, 8));
    }

    #[test]
    fn a_step_is_never_nothing() {
        // A grid size small enough to round to zero would freeze the arrows.
        assert_eq!(nudge_step(0.0), (1, 8));
        assert_eq!(nudge_step(0.01), (1, 8));
    }

    #[test]
    fn a_position_reads_in_studs_and_plates() {
        use litor_model::Pos;
        assert_eq!(grid_label(Pos::new(40, 24, 20)), "2 st, 3 pl, 1 st");
        // A half-stud offset must show as a half, not as a rounded whole.
        assert_eq!(grid_label(Pos::new(10, 8, -30)), "0.50 st, 1 pl, -1.50 st");
    }

    /// The characters the bundled font can actually draw.
    ///
    /// egui ships Ubuntu-Light plus an emoji subset, and a glyph outside that
    /// is not an error — it is an empty box on screen. That is what the steps
    /// panel's plus, minus and arrows looked like, and nothing in the build or
    /// the tests noticed.
    const DRAWABLE: &str = "·×°—…";

    fn undrawable(source: &str) -> Vec<char> {
        let mut found = Vec::new();
        for line in source.lines() {
            // Only what reaches the screen: text inside quotes.
            let mut in_string = false;
            let mut escaped = false;
            for c in line.chars() {
                match c {
                    _ if escaped => escaped = false,
                    '\\' if in_string => escaped = true,
                    '"' => in_string = !in_string,
                    _ if in_string && !c.is_ascii() && !DRAWABLE.contains(c) => found.push(c),
                    _ => {}
                }
            }
        }
        found.sort_unstable();
        found.dedup();
        found
    }

    #[test]
    fn the_glyph_check_would_catch_the_bug_it_was_written_for() {
        assert_eq!(undrawable("ui.button(\"\u{ff0b}\")"), vec!['\u{ff0b}']);
        assert_eq!(undrawable("ui.button(\"\u{25b2}\")"), vec!['\u{25b2}']);
        // And it must not flag what the font does have, nor anything outside
        // a string: comments are for us, not for the screen.
        assert!(undrawable("ui.label(\"1 · 2 × 3\")").is_empty());
        assert!(undrawable("// \u{25b2} in a comment is fine").is_empty());
    }

    #[test]
    fn every_label_uses_a_character_the_font_has() {
        for (name, source) in [
            ("app.rs", include_str!("app.rs")),
            ("ui/mod.rs", include_str!("ui/mod.rs")),
            ("ui/build.rs", include_str!("ui/build.rs")),
            ("ui/photo.rs", include_str!("ui/photo.rs")),
            ("ui/pose.rs", include_str!("ui/pose.rs")),
            ("ui/analyze.rs", include_str!("ui/analyze.rs")),
            ("ui/settings.rs", include_str!("ui/settings.rs")),
            ("settings.rs", include_str!("settings.rs")),
        ] {
            let missing = undrawable(source);
            assert!(missing.is_empty(), "{name} draws empty boxes for {missing:?}");
        }
    }

    #[test]
    fn the_editor_opens_ready_to_select_not_to_build() {
        // Opening in a placing state means the first click drops a brick the
        // builder never asked for. Select is the resting state; picking a part
        // in the browser is what arms placement.
        assert_eq!(Tool::default(), Tool::Select);
    }

    #[test]
    fn each_state_says_what_a_click_will_do() {
        assert!(Tool::Select.hint().contains("select"));
        assert!(Tool::Place.hint().contains("place"));
        // And both mention the way out, because neither is a mode you can see.
        assert!(Tool::Place.hint().contains("Esc"));
        assert!(Tool::Select.hint().contains("Del"));
    }
}
