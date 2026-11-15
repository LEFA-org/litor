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
    LDU_PER_PLATE, LDU_PER_STUD, Orientation, PartId, PartInstance, PartInstanceId, Pos, StepId,
};
use litor_parts::{Catalog, CategoryId, ColorGroup};
use litor_render::{FLAG_HOVERED, FLAG_INVALID, FLAG_SELECTED, Instance, LineVertex};

use crate::camera::OrbitCamera;
use crate::selection::SelectMode;
use crate::ui::{self, Chrome, Tier};
use crate::ui::photo;
use crate::thumbnails::Thumbnails;

pub mod command;
mod palette;
mod undo;
mod p1build;
mod p1pose;
mod p1photo;
mod p1history;
mod p1palette;
mod p1reference;
mod p1analyze;
mod p1steps;
mod p1diag;

use command::Command;

// The palette lives in `theme.rs`, which is read off the exported design.
// These are the names the rest of this file already used, kept so that
// moving the source of truth did not turn into a thousand-line rename.
use crate::icon::Icon;
use crate::theme;
const ACCENT: Color32 = theme::ACCENT;
const MUTED: Color32 = theme::INK_MUTED;

/// Which workspace tab is open. BUILD and PHOTO are implemented; the rest are
/// the later roadmap stages of v0.2 §25.2.
///
/// Named `Tab` rather than `Workspace` because [`litor_build::Workspace`] is
/// the model being edited, which is a different thing entirely.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Build,
    Pose,
    Analyze,
    Photo,
}

impl Tab {
    const ALL: [Self; 4] = [Self::Build, Self::Pose, Self::Analyze, Self::Photo];

    fn label(self) -> &'static str {
        match self {
            Self::Build => "Build",
            Self::Pose => "Pose",
            Self::Analyze => "Analyze",
            Self::Photo => "Photo",
        }
    }

    /// What the mode is for, in one line, for the rail's tooltip.
    fn purpose(self) -> &'static str {
        match self {
            Self::Build => "Place, move and colour parts",
            Self::Pose => "Find the joints and pose the model",
            Self::Analyze => "Size, weight, balance and stability",
            Self::Photo => "Light, frame and take product photos",
        }
    }

    /// Whether the viewport is a photograph rather than a drawing to work on.
    fn is_photo(self) -> bool {
        matches!(self, Self::Photo)
    }

    /// The mark in the rail, above the mode's name.
    fn icon(self) -> Icon {
        match self {
            Self::Build => Icon::Brick,
            Self::Pose => Icon::Rig,
            Self::Analyze => Icon::Balance,
            Self::Photo => Icon::Camera,
        }
    }

    /// The panel title, which the design sets in lower case.
    fn title(self) -> &'static str {
        match self {
            Self::Build => "build",
            Self::Pose => "pose",
            Self::Analyze => "analyze",
            Self::Photo => "photo",
        }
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
    // The selection's revision — a counter rather than the ids themselves, so
    // comparing this key each frame does not clone a vector.
    u64,
    Option<PartInstanceId>,
    StepId,
    StepView,
    Option<litor_model::SubmodelId>,
    bool,
    Option<litor_build::rig::JointId>,
    u64,
    // Whether the pieces are painted by segment rather than by part colour.
    bool,
);

/// A recovery snapshot found at startup.
pub use crate::storage::Recovered;

/// Something that throws away the open document, held until the builder
/// says what to do about the unsaved work in it.
#[derive(Debug, Clone, PartialEq)]
enum Pending {
    New,
    Open(std::path::PathBuf),
    Import(std::path::PathBuf),
    Sample,
    Quit,
    /// Open an old revision of this document as a new model.
    Revision(u64),
}

impl Pending {
    fn describe(&self) -> &'static str {
        match self {
            Self::New => "start a new model",
            Self::Open(_) => "open another project",
            Self::Import(_) => "import another model",
            Self::Sample => "load the sample",
            Self::Quit => "quit",
            Self::Revision(_) => "open an old revision",
        }
    }
}

/// Where the gizmo sits and how far its handles reach, in world LDU.
#[derive(Debug, Clone, Copy)]
struct Gizmo {
    centre: Vec3,
    reach: f32,
    radius: f32,
}

/// A handle of the gizmo. `Axis(0)` is X, `1` is Y, `2` is Z.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Handle {
    Axis(usize),
    Ring,
}

/// A gizmo drag in progress.
#[derive(Debug, Clone)]
struct GizmoDrag {
    handle: Handle,
    /// Where along the axis in LDU, or around the ring in radians, the grab
    /// began.
    grab: f32,
    /// The gizmo's centre, rounded to whole LDU and frozen when the drag
    /// started.
    ///
    /// Frozen because the gizmo follows the parts, and a pivot that moves
    /// with what it is turning walks away across the model. Rounded because
    /// [`Orientation::apply`] is exact on integers, so every quarter turn
    /// lands back on the lattice with no drift.
    pivot: Pos,
    /// Where every selected part was before the drag.
    ///
    /// The preview is always computed from **these**, never from where the
    /// parts are now, so a drag cannot accumulate error and Esc has something
    /// to put back.
    from: Vec<(PartInstanceId, litor_model::Placement)>,
    /// How many grid steps, or quarter turns, are currently applied.
    applied: i32,
}

/// Shortest distance from a ray to a segment.
fn ray_to_segment(ray: &pick::Ray, a: Vec3, b: Vec3) -> f32 {
    let seg = b - a;
    let len2 = seg.length_squared();
    if len2 < 1e-6 {
        return (a - ray.origin).cross(ray.dir).length();
    }
    // Standard closest-approach of two lines, with the segment parameter
    // clamped so a ray past the arrowhead does not count as a hit.
    let w = ray.origin - a;
    let (d_dot_s, d_dot_w, s_dot_w) = (ray.dir.dot(seg), ray.dir.dot(w), seg.dot(w));
    let denom = len2 - d_dot_s * d_dot_s;
    let t_seg = if denom.abs() < 1e-6 {
        0.0
    } else {
        ((d_dot_s * d_dot_w - s_dot_w * 1.0) / -denom).clamp(0.0, 1.0)
    };
    let on_seg = a + seg * t_seg;
    let t_ray = (on_seg - ray.origin).dot(ray.dir).max(0.0);
    (ray.origin + ray.dir * t_ray).distance(on_seg)
}

/// Where a ray meets a plane, or `None` when it runs parallel to it.
fn plane_hit(ray: &pick::Ray, point: Vec3, normal: Vec3) -> Option<Vec3> {
    let denom = ray.dir.dot(normal);
    if denom.abs() < 1e-5 {
        return None;
    }
    let t = (point - ray.origin).dot(normal) / denom;
    (t > 0.0).then(|| ray.origin + ray.dir * t)
}

/// How many whole steps of `step` a distance is.
fn quantise(delta: f32, step: f32) -> i32 {
    if step.abs() < 1e-6 { 0 } else { (delta / step).round() as i32 }
}

/// Whether a part is drawn solid, faded for context, or not at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shown {
    Solid,
    Ghost,
    Gone,
}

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

/// The Getting started card, a line at a time.
const WELCOME: &[(&str, &str)] = &[
    ("Modes", "Build, Pose, Analyze and Photo are down the left. Cmd+1 to 4 switch."),
    ("Build", "Pick a part on the left, click in the view to place it. Esc stops placing."),
    ("Your model", "File, Open, or drop a Studio .io, .ldr or .mpd file on the window."),
    ("Mouse", "The line along the bottom of the view says what it does in each mode."),
    ("Anything else", "Cmd+K finds any command. F1 lists every key."),
];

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
    /// What the status line has said lately, and how loudly.
    status_log: crate::status::Log,

    tool: Tool,
    active_part: PartId,
    active_color: u16,
    active_orient: Orientation,
    selection: crate::selection::Selection,
    /// A box being dragged around parts: where it started, and whether it
    /// adds to the selection or replaces it.
    marquee: Option<(egui::Pos2, SelectMode)>,
    /// Where the pointer was last seen in the viewport, so a drag that ends
    /// off the edge still has a second corner.
    last_pointer: Option<egui::Pos2>,
    /// Parts taken with Copy, and the point their offsets are measured from.
    ///
    /// In-process only. Pasting between two Litor windows wants the same
    /// shape written as text onto the system clipboard, which is why this
    /// keeps whole instances rather than a diff.
    clipboard: Vec<PartInstance>,
    /// The gizmo handle under the cursor, if any.
    /// What was last written into `scene.camera`, so an edit made in the
    /// panel can be told apart from the orbit camera's own movement.
    camera_written: litor_photo::Camera,
    /// Saved photograph setups, and what the panel is typing about them.
    shots: Vec<litor_photo::Shot>,
    /// What `document_revision` was when the document was last written.
    saved_revision: u64,
    /// Changes to things saved *with* the document but held outside the
    /// workspace: poses, rig corrections, the scene and its shots.
    ///
    /// A stopgap. The right end state is for those to live in `Workspace`
    /// alongside the model, which deletes this field; that is a refactor
    /// across the panels rather than part of this piece.
    side_revision: u64,
    /// Something that would destroy unsaved work, waiting on an answer.
    confirm: Option<Pending>,
    /// A note to attach to the next save's build-log entry.
    revision_note: String,
    /// Set when the window has been allowed to close.
    quitting: bool,
    /// When the recovery snapshot was last written, and at what revision.
    last_autosave: std::time::Instant,
    autosaved_revision: u64,
    /// The document's own version, counted in saves rather than in edits.
    doc_revision_saved: u64,
    /// The model as it was written last, so a save can work out what changed
    /// when the journal cannot say.
    last_written: Option<litor_model::Model>,
    /// The open document's history, as read from beside it.
    build_log: Vec<litor_build::revision::BuildLogRecord>,
    /// The part library being read on another thread, until it arrives.
    loading: Option<std::sync::mpsc::Receiver<Catalog>>,
    /// A session that did not end cleanly, offered once at startup.
    recovery: Option<Recovered>,
    photo_draft: ui::photo::Draft,
    gizmo_hover: Option<Handle>,
    gizmo_drag: Option<GizmoDrag>,
    /// Alt: move by single LDU instead of by the grid step.
    fine_drag: bool,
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
    /// The part a builder pinned as the one that must not move.
    held_part: Option<PartInstanceId>,
    /// What the builder corrected about the rig — joints cut and welded by
    /// hand. Saved with the project and applied on every rebuild.
    rig_edits: litor_build::rig::RigEdits,
    /// Parts the file asked for that no library here has, and where they
    /// belong. Drawn as markers so a hole in the model is visible as a hole.
    missing_parts: Vec<litor_build::import::MissingPart>,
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
    /// **Ids only.** This is cloned out of `self` once a frame so the list can
    /// be drawn while `self` is borrowed mutably, and a row carrying its name
    /// and description made that clone 6.5 ms at 25,816 parts — measured, in
    /// `examples/searchcost`. Ids are 50 KB and the names come from the
    /// catalogue at paint time, for the twenty rows actually on screen.
    results: Vec<PartId>,
    result_count: usize,
    results_key: Option<(String, Option<CategoryId>)>,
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
    /// Model and side edits in one undo order. See `undo.rs`.
    undo_log: undo::UndoLog,
    palette: palette::Palette,
    /// The workspace revision `rig` was read at, so a structural selection
    /// can tell whether it may use it.
    rig_at: u64,
    /// A mirror or replace worked out and drawn, waiting for Apply.
    preview: Option<p1build::Preview>,
    replace: p1build::ReplaceDialog,
    /// Connections and collisions, and the revision they were read at.
    inspection: Option<(u64, p1build::Inspection)>,
    /// The saved pose being shown because the pointer is over it.
    pose_preview: Option<usize>,
    /// An inverse-kinematics drag in progress.
    ik_drag: Option<p1pose::IkDrag>,
    /// Frame timing for the diagnostics and for dynamic resolution.
    frame_clock: FrameClock,
    /// The Keyboard and mouse window.
    help_open: bool,
    /// The Getting started card.
    welcome_open: bool,
    /// The UI scale last handed to egui.
    applied_scale: Option<f32>,
    /// Frame history and timings for the Diagnostics window.
    diag: crate::diagnostics::Diagnostics,
    /// The GPU the app draws with, for the diagnostics report.
    adapter: wgpu::AdapterInfo,
    /// The model's instances in PHOTO, and the camera lock.
    stage: litor_photo::stage::Stage,
    /// The tab the instance buffers were last built for.
    uploaded_tab: Option<Tab>,
    /// Shots being rendered one per frame.
    batch: Option<p1photo::Batch>,
    /// The rig, poses and shots as JSON at the last save, to tell whether
    /// the next one changed them.
    last_side_digest: Option<(String, String, String)>,
    sink: litor_build::revision::LocalSink,
    /// This sitting: when it began and what the model was then.
    session: p1history::Session,
    /// A small picture of each saved pose, and what it was drawn from.
    pose_thumbs: HashMap<String, ((u64, String), egui::TextureHandle)>,
    /// Reference images on planes, saved with the document.
    references: crate::reference::References,
    /// Weight by rigid body, refreshed with the analysis.
    bodies: Vec<litor_build::stability::BodyMass>,
    /// The last "compare poses", and the revision it was worked out at.
    pose_reports: Option<(u64, Vec<litor_build::stability::PoseReport>)>,
    /// Paint each body by its share of the weight, in ANALYZE.
    heatmap: bool,
    /// The environment picture PHOTO lights with, and where it came from.
    env_image: Option<ui::photo::EnvImage>,
    env_path: Option<String>,
    /// Build playback, while it runs.
    playback: Option<p1steps::Playback>,
    /// The note box's text, and which step it belongs to.
    step_note: String,
    step_note_for: Option<StepId>,
    /// Steps to select between, one-based.
    step_range: (usize, usize),
    /// A picture of each step reviewed, and the revision it was drawn at.
    step_thumbs: HashMap<StepId, (u64, egui::TextureHandle)>,
    /// Two clicks being taken on a reference image, to calibrate it.
    reference_measure: Option<(crate::reference::Plane, Vec<Vec3>)>,
}

/// How long frames are taking, smoothed, and the resolution that follows.
#[derive(Debug)]
struct FrameClock {
    last: Option<std::time::Instant>,
    /// The last frame alone, unsmoothed, in milliseconds.
    raw: f32,
    /// Exponential moving average, in milliseconds.
    ms: f32,
    /// The fraction of full resolution the viewport is drawn at.
    scale: f32,
}

impl Default for FrameClock {
    fn default() -> Self {
        Self { last: None, raw: 0.0, ms: 16.7, scale: 1.0 }
    }
}

impl FrameClock {
    /// Slower than this and the resolution comes down; faster than the other
    /// and it goes back up. A gap between the two keeps it from hunting.
    const SLOW_MS: f32 = 1000.0 / 40.0;
    const FAST_MS: f32 = 1000.0 / 70.0;
    const FLOOR: f32 = 0.5;

    fn tick(&mut self, adapt: bool) {
        let now = std::time::Instant::now();
        if let Some(last) = self.last {
            // Clamped: a frame that waited on a file dialog says nothing
            // about how fast the viewport draws.
            let ms = (now - last).as_secs_f32() * 1000.0;
            self.raw = ms;
            self.ms = self.ms * 0.9 + ms.min(250.0) * 0.1;
        }
        self.last = Some(now);
        if !adapt {
            self.scale = 1.0;
        } else if self.ms > Self::SLOW_MS {
            self.scale = (self.scale * 0.95).max(Self::FLOOR);
        } else if self.ms < Self::FAST_MS {
            self.scale = (self.scale * 1.02).min(1.0);
        }
    }
}

impl LitorApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let rs = cc
            .wgpu_render_state
            .as_ref()
            .expect("litor requires the wgpu backend");

        // **The part library is read on a thread.** Scanning the 25,816
        // parts of a full LDraw install takes 1.8 seconds, measured, and it
        // used to happen here — before the window was drawn once. The first
        // thread in this workspace, and it is paid for by that number.
        //
        // Until it lands the app runs on the procedural catalog, which is
        // small and real: the window opens, the panels are there, and the
        // part browser says what it is waiting for. Nothing can be built
        // meanwhile, because a part id means something different in the two
        // catalogs and swapping under a model would silently change parts.
        let (send, loading) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = send.send(Catalog::with_default_ldraw());
        });
        let catalog = Catalog::new();
        let renderer = litor_render::Renderer::new(&rs.device);
        let thumbnails = Thumbnails::new(&rs.device, rs.renderer.clone());
        let (settings, settings_complaint) = crate::settings::Settings::load();
        let welcome_open = !settings.general.seen_welcome;
        let active_part = catalog.find("3001").unwrap_or(PartId(0));

        let app = Self {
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
            status_log: crate::status::Log::default(),
            tool: Tool::Select,
            active_part,
            active_color: 4,
            active_orient: Orientation::IDENTITY,
            selection: crate::selection::Selection::default(),
            marquee: None,
            last_pointer: None,
            clipboard: Vec::new(),
            camera_written: litor_photo::Camera::default(),
            shots: Vec::new(),
            saved_revision: 0,
            side_revision: 0,
            confirm: None,
            revision_note: String::new(),
            quitting: false,
            last_autosave: std::time::Instant::now(),
            autosaved_revision: 0,
            doc_revision_saved: 0,
            last_written: None,
            build_log: Vec::new(),
            recovery: crate::storage::pending_recovery(),
            photo_draft: ui::photo::Draft::default(),
            gizmo_hover: None,
            gizmo_drag: None,
            fine_drag: false,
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
            held_part: None,
            rig_edits: litor_build::rig::RigEdits::default(),
            missing_parts: Vec::new(),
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
            help_open: false,
            welcome_open,
            applied_scale: None,
            settings_complaint,
            uploaded: None,
            analysis: litor_build::Analysis::empty(),
            model_bounds: None,
            status: "Reading the part library…".into(),
            loading: Some(loading),
            undo_log: undo::UndoLog::default(),
            palette: palette::Palette::default(),
            rig_at: u64::MAX,
            preview: None,
            replace: p1build::ReplaceDialog::default(),
            inspection: None,
            pose_preview: None,
            ik_drag: None,
            frame_clock: FrameClock::default(),
            diag: Default::default(),
            adapter: rs.adapter.get_info(),
            stage: litor_photo::stage::Stage::default(),
            uploaded_tab: None,
            batch: None,
            last_side_digest: None,
            sink: litor_build::revision::LocalSink::default(),
            session: p1history::Session::default(),
            pose_thumbs: HashMap::new(),
            references: crate::reference::References::default(),
            bodies: Vec::new(),
            pose_reports: None,
            heatmap: false,
            env_image: None,
            env_path: None,
            playback: None,
            step_note: String::new(),
            step_note_for: None,
            step_range: (1, 1),
            step_thumbs: HashMap::new(),
            reference_measure: None,
        };
        // The sample needs the real library, so it waits for it. See
        // `LitorApp::take_catalog`.
        app
    }

    /// Swap in the part library when the thread that read it is done.
    ///
    /// Returns whether it arrived this frame.
    fn take_catalog(&mut self) -> bool {
        let Some(rx) = &self.loading else { return false };
        let Ok(catalog) = rx.try_recv() else { return false };
        self.loading = None;
        self.catalog = catalog;
        self.active_part = self.catalog.find("3001").unwrap_or(PartId(0));
        self.thumbnails.forget_all();
        // **The search cache is keyed by the question, and the catalogue is
        // part of it.** Without this the browser kept the twenty results the
        // placeholder catalogue gave, and — because a `PartId` is an index —
        // drew them with the real library's names. Twenty plausible-looking
        // rows out of 25,816, and nothing said so. Same reason the thumbnails
        // above are thrown away.
        self.results_key = None;
        self.refresh_results();
        self.load_demo();
        true
    }

    // -- scene ---------------------------------------------------------------

    /// Load the sample model (see `litor_build::demo`).
    fn load_demo(&mut self) {
        let sample = litor_build::demo::sample(&self.catalog);
        self.workspace = sample.workspace;
        self.missing_parts = sample.missing;
        self.selection.clear();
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
        self.stage = litor_photo::stage::Stage::default();
        self.references = crate::reference::References::default();
        self.reload_references();
        self.undo_log.clear(&self.workspace);
        self.poses = litor_build::rig::PoseLibrary::default();
        self.held_part = None;
        self.rig_edits = litor_build::rig::RigEdits::default();
        self.rebuild_rig_quietly();
        self.frame_model();
        self.mark_saved();
        self.begin_session();
        self.status = sample.status;
    }

    fn frame_model(&mut self) {
        if self.camera_locked() {
            self.status = "The camera is locked — untick Camera lock in Photo to move it.".into();
            return;
        }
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
        let suggested = format!(
            "litor-{}-{}-{stamp}.{}",
            self.scene.aspect.label().replace(':', "x"),
            self.scene.export.label(),
            self.scene.export_format.extension()
        );
        // The generated name stays the *suggestion*, so turning the dialog off
        // gives exactly the behaviour there was before it existed.
        let path = if self.settings.photo.ask_where {
            let picked = rfd::FileDialog::new()
                .add_filter("Image", &["png", "webp"])
                .set_directory(&dir)
                .set_file_name(&suggested)
                .set_title("Save photograph")
                .save_file();
            match picked {
                Some(path) => path,
                None => return,
            }
        } else {
            dir.join(suggested)
        };
        let path = path.as_path().to_path_buf();
        // Photograph what is on screen. The export used to build its instances
        // from the unposed model, so a model posed for the picture came out
        // standing to attention.
        // The whole stage, each instance posed as it is set: the same
        // instances the viewport draws. PHOTO honours the step being
        // reviewed, so "render up to step 8" is the same gesture as looking
        // at step 8.
        let subject = self.photo_instances(&self.stage);
        self.export_status = match photo::export(
            &self.device,
            &self.queue,
            &self.catalog,
            &subject,
            &self.scene,
            &self.camera,
            &path,
            self.env_image.as_ref(),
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

    /// The title bar: the mark, the open document, and a way to start another.
    ///
    /// The menu is words, not hidden behind the mark: the design gave the bar
    /// no menu titles and the logo opened File / Edit / View, which nobody
    /// guessed. Half the checklist lives in those menus.
    fn top_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = theme::space::XS;
            // The native macOS traffic lights occupy this part of the
            // integrated titlebar. Keep the logo/menu clear of their hitboxes.
            ui.add_space(if cfg!(target_os = "macos") {
                76.0
            } else {
                theme::space::XL
            });
            self.mark(ui);
            ui.add_space(theme::space::SM);
            self.menu_bar(ui);
            ui.add_space(theme::space::MD);

            self.document_chips(ui);

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(theme::space::XL);
                self.app_bar_actions(ui);
                // The implementation-status tint is a developer's tool and now
                // lives in Settings, Advanced. Its legend stays here, because
                // when the tint is on the colours need explaining.
                self.chrome.legend(ui);
            });
        });
    }

    /// The global actions at the right of the app bar, laid out right to
    /// left: the panels, the palette, whether the work is saved, undo and redo.
    fn app_bar_actions(&mut self, ui: &mut egui::Ui) {
        let mut pressed = None;
        let mut icon = |ui: &mut egui::Ui, app: &Self, icon: Icon, command: Command, on: bool| {
            let blocked = app.blocked(command);
            let response = ui
                .add_enabled_ui(blocked.is_none(), |ui| {
                    crate::icon::button(ui, icon, theme::metric::RAIL_BUTTON, theme::metric::ICON, on, false)
                })
                .inner;
            let label = command.label();
            crate::icon::named(&response, &label, on);
            let shortcut = command.shortcut_label();
            let tip = if shortcut.is_empty() { label } else { format!("{label} · {shortcut}") };
            if response
                .on_hover_text(tip)
                .on_disabled_hover_text(blocked.unwrap_or_default())
                .clicked()
            {
                pressed = Some(command);
            }
        };
        icon(ui, self, Icon::PanelRight, Command::ToggleInspector, self.settings.viewport.show_inspector);
        icon(ui, self, Icon::PanelLeft, Command::ToggleContext, self.settings.viewport.show_context);
        icon(ui, self, Icon::Command, Command::Palette, false);
        ui.add_space(theme::space::MD);
        let (text, colour) = if self.is_dirty() { ("Unsaved", theme::INK) } else { ("Saved", MUTED) };
        ui.label(RichText::new(text).size(theme::text::LABEL).color(colour)).on_hover_text(if self.is_dirty() {
            "Changes since the last save · Cmd+S"
        } else {
            "Everything is saved"
        });
        ui.add_space(theme::space::MD);
        icon(ui, self, Icon::Redo, Command::Redo, false);
        icon(ui, self, Icon::Undo, Command::Undo, false);
        if let Some(command) = pressed {
            self.run(command);
        }
    }

    /// The logo.
    fn mark(&mut self, ui: &mut egui::Ui) {
        let size = theme::metric::ICON_LG;
        let (rect, _) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
        // The supplied page uses the product's isometric box mark, not a stock
        // Lucide glyph.
        Icon::Logo.paint(ui.painter(), rect, MUTED, 1.4);
    }

    /// The open document, as a chip, with a way to close it and a way to add
    /// another.
    ///
    /// The design draws three chips; Litor holds one document at a time, so
    /// there is one. Drawing three would be drawing a feature that is not
    /// there — the shape is the design's, the count is the truth.
    fn document_chips(&mut self, ui: &mut egui::Ui) {
        let name = match &self.document {
            Some(p) => p
                .file_name()
                .map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into_owned()),
            None => "untitled".to_owned(),
        };
        let dirty = self.is_dirty();
        let label = if dirty { format!("{name} *") } else { name };

        // 120 wide as the design draws it, but a chip that clips the name it
        // exists to show is worse than a wide one.
        let galley = ui.painter().layout_no_wrap(
            label.clone(),
            egui::FontId::proportional(theme::text::BODY),
            theme::INK,
        );
        let width = 120.0f32.max(galley.size().x + 44.0);
        let (rect, response) = ui.allocate_exact_size(
            egui::vec2(width, theme::metric::FIELD),
            egui::Sense::click(),
        );
        ui.painter().rect_filled(rect, theme::radius::CARD, theme::RAISED);
        let inner = rect.shrink2(egui::vec2(theme::space::LG, theme::space::SM));
        ui.painter().text(
            inner.left_center(),
            egui::Align2::LEFT_CENTER,
            &label,
            egui::FontId::proportional(theme::text::BODY),
            theme::INK,
        );
        // The close box is its own target inside the chip.
        let close_rect = egui::Rect::from_center_size(
            egui::pos2(inner.right() - theme::metric::ICON / 2.0, inner.center().y),
            egui::Vec2::splat(theme::metric::ICON),
        );
        let close = ui.interact(
            close_rect,
            egui::Id::unique("litor.document.close"),
            egui::Sense::click(),
        );
        Icon::Close.paint(
            ui.painter(),
            close_rect.shrink(4.0),
            if close.hovered() { theme::INK } else { theme::INK_MUTED },
            1.0,
        );
        crate::icon::named(&close, "Close this model", false);
        crate::icon::named(&response, &label, true);
        close.clone().on_hover_text("Close this model");
        response.on_hover_text(match &self.document {
            Some(p) => p.display().to_string(),
            None => "Not saved anywhere yet".to_owned(),
        });

        ui.add_space(theme::space::XS);
        let new = crate::icon::button(
            ui,
            Icon::Plus,
            28.0,
            theme::metric::ICON,
            false,
            true,
        );
        crate::icon::named(&new, "Start a new model", false);
        new.clone().on_hover_text("Start a new model");

        // Both doors lead to the same room: an empty document. The guard is
        // what stands between the click and losing unsaved work.
        if close.clicked() || new.clicked() {
            self.guard(Pending::New);
        }
    }

    /// The mode rail down the left edge.
    ///
    /// The modes used to be words in the title bar, which is where the design
    /// puts documents. Down here they are 24 px marks, so the mark carries the
    /// name — and a mark nobody can read is a mode nobody can find, which is
    /// what the tooltips are for.
    fn mode_rail(&mut self, ui: &mut egui::Ui) {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(0.0, theme::space::SM);
            ui.add_space(theme::space::SM);
            for tab in Tab::ALL {
                ui.horizontal(|ui| {
                    ui.add_space(theme::space::XS);
                    let on = self.tab == tab;
                    let response = crate::icon::rail_tab(ui, tab.icon(), tab.label(), on);
                    let shortcut = Command::Mode(tab).shortcut_label();
                    if response.on_hover_text(format!("{} · {shortcut}", tab.purpose())).clicked() {
                        self.tab = tab;
                    }
                });
            }
            // Preferences sit at the bottom of the rail, away from the modes:
            // it is not a fifth place to work.
            ui.with_layout(egui::Layout::bottom_up(egui::Align::Center), |ui| {
                ui.add_space(theme::space::SM);
                ui.horizontal(|ui| {
                    ui.add_space((theme::metric::RAIL - theme::metric::RAIL_BUTTON) / 2.0);
                    let on = self.settings_window.open;
                    let gear = crate::icon::button(
                        ui,
                        Icon::Gear,
                        theme::metric::RAIL_BUTTON,
                        theme::metric::ICON,
                        on,
                        false,
                    );
                    crate::icon::named(&gear, "Preferences", on);
                    if gear.on_hover_text("Preferences").clicked() {
                        self.settings_window.open = !self.settings_window.open;
                    }
                });
            });
        });
    }

    /// A dock's title strip: the name of the mode, and a hairline under it.
    ///
    /// Only the left dock carries it. Two titles down the two edges would be
    /// the same word twice, and the right dock's first line already names
    /// what it is about — the selected part, or the group being posed.
    fn dock_title(&mut self, ui: &mut egui::Ui, title: &str) {
        ui.horizontal(|ui| {
            ui.set_height(theme::metric::PANEL_HEADER - 1.0);
            ui.add_space(theme::space::MD);
            ui.label(
                RichText::new(title).size(theme::text::TITLE).color(theme::INK_BRIGHT),
            );
        });
        theme::hairline(ui);
    }

    /// The 8 px inset every section of a dock sits inside.
    ///
    /// The panel frame itself has no margin, because a hairline has to run
    /// the full width of the dock — an inset frame would stop it short of
    /// both edges and it would read as an underline rather than a division.
    fn dock_section<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
        egui::Frame::NONE
            .inner_margin(egui::Margin::same(theme::space::MD as i8))
            .show(ui, add)
            .inner
    }

    /// File / Edit / View.
    ///
    /// Studio's own menu is where half the checklist lives — import and export
    /// formats, the clipboard, the view toggles — so the shell needs the menu
    /// itself, not just the handful of buttons that happen to work.
    fn menu_bar(&mut self, ui: &mut egui::Ui) {
        let chrome = self.chrome;
        theme::ghost(ui);
        ui.menu_button("File", |ui| {
            chrome.live(ui, |ui| {
                if ui.button("New").clicked() {
                    self.guard(Pending::New);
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
                // A photograph is taken in PHOTO, where the camera and the
                // light are — an Export menu item for it would be a second
                // door onto the same room with none of the controls in it.
                chrome.live(ui, |ui| {
                    if ui
                        .button("Photograph…")
                        .on_hover_text("PNG or WebP, from the PHOTO tab's camera")
                        .clicked()
                    {
                        self.tab = Tab::Photo;
                        self.take_photo();
                        ui.close();
                    }
                });
                chrome.planned(ui, Tier::P0, |ui| {
                    for label in [".ldr", ".mpd"] {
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
            // A save with something to say about it. The note goes into the
            // build log beside the project; everything else about the save is
            // the same.
            let mut save_with_note = false;
            chrome.live(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Note");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.revision_note)
                            .hint_text("What changed")
                            .desired_width(150.0),
                    );
                });
                if ui
                    .button("Save revision")
                    .on_hover_text("Save, and record the note in this project's build log")
                    .clicked()
                {
                    save_with_note = true;
                    ui.close();
                }
            });
            if save_with_note {
                self.save_project();
            }
            ui.separator();
            chrome.live(ui, |ui| {
                if ui.button("Load sample model").clicked() {
                    self.guard(Pending::Sample);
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
            // Every row is a `Command`, so the shortcut printed is the one
            // the keyboard runs and the palette lists the same thing.
            let mut pressed: Option<Command> = None;
            let groups: [&[Command]; 4] = [
                &[Command::Undo, Command::Redo],
                &[Command::Cut, Command::Copy, Command::Paste, Command::Duplicate, Command::Delete],
                &[Command::SelectAll, Command::Deselect],
                &[
                    Command::MirrorCopy(command::Axis::X),
                    Command::MirrorCopy(command::Axis::Z),
                    Command::Replace,
                ],
            ];
            for (n, group) in groups.into_iter().enumerate() {
                if n > 0 {
                    ui.separator();
                }
                chrome.live(ui, |ui| {
                    for command in group {
                        if self.command_item(ui, *command) {
                            pressed = Some(*command);
                            ui.close();
                        }
                    }
                });
            }
            ui.menu_button("Select", |ui| {
                chrome.live(ui, |ui| {
                    for by in litor_build::select::SelectBy::SIMPLE {
                        let command = Command::Select(by);
                        if self.command_item(ui, command) {
                            pressed = Some(command);
                            ui.close();
                        }
                    }
                    if self.command_item(ui, Command::SelectThroughStep) {
                        pressed = Some(Command::SelectThroughStep);
                        ui.close();
                    }
                });
            });
            ui.separator();
            chrome.live(ui, |ui| {
                if self.command_item(ui, Command::Palette) {
                    pressed = Some(Command::Palette);
                    ui.close();
                }
            });
            if let Some(command) = pressed {
                self.run(command);
            }
        });

        ui.menu_button("View", |ui| {
            // The way back from Hide, which is not undoable. Always reachable
            // and always says how much there is to bring back.
            let hidden = self.workspace.hidden_count();
            let mut show_all = false;
            chrome.live(ui, |ui| {
                let button = egui::Button::new(match hidden {
                    0 => "Show all".to_owned(),
                    n => format!("Show all ({n} hidden)"),
                });
                if ui.add_enabled(hidden > 0, button).on_disabled_hover_text("Nothing is hidden").clicked() {
                    show_all = true;
                    ui.close();
                }
            });
            if show_all {
                let n = self.workspace.show_all();
                self.status = format!("Showing {n} part(s) again.");
            }
            ui.separator();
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
                ui.checkbox(&mut self.settings.viewport.show_collisions, "Collision overlay")
                    .on_hover_text("Outline every pair of parts whose bodies run into each other");
                ui.checkbox(&mut self.settings.viewport.show_hints, "Mouse hints")
                    .on_hover_text("The line along the bottom of the viewport saying what the mouse does here");
            });
            ui.separator();
            for command in [Command::ToggleContext, Command::ToggleInspector] {
                if self.command_item(ui, command) {
                    self.run(command);
                    ui.close();
                }
            }
            ui.separator();
            chrome.live(ui, |ui| {
                for preset in litor_photo::CameraPreset::ALL {
                    if ui.button(preset.label()).clicked() {
                        self.apply_camera_preset(preset);
                        ui.close();
                    }
                }
            });
            ui.separator();
            let mut diagnostics = false;
            chrome.live(ui, |ui| {
                diagnostics = self.command_item(ui, Command::Diagnostics);
            });
            if diagnostics {
                self.run(Command::Diagnostics);
                ui.close();
            }
        });
        self.help_menu(ui);
    }

    /// Where to find out how the rest works.
    fn help_menu(&mut self, ui: &mut egui::Ui) {
        ui.menu_button("Help", |ui| {
            if ui.button("Getting started").clicked() {
                self.welcome_open = true;
                ui.close();
            }
            for command in [Command::KeyboardHelp, Command::Palette] {
                if self.command_item(ui, command) {
                    self.run(command);
                    ui.close();
                }
            }
            ui.separator();
            for tab in Tab::ALL {
                if self.command_item(ui, Command::Mode(tab)) {
                    self.run(Command::Mode(tab));
                    ui.close();
                }
            }
        });
    }

    /// Read the build log that sits beside the open document.
    fn reload_log(&mut self) {
        self.build_log = match &self.document {
            Some(path) => crate::storage::read_log(path)
                .iter()
                .filter_map(|line| serde_json::from_str(line).ok())
                .collect(),
            None => Vec::new(),
        };
        // Carry on from where the log left off rather than starting again at
        // one, so revision numbers are a document's, not a session's.
        self.doc_revision_saved =
            self.build_log.iter().map(|r| r.revision).max().unwrap_or(0);
    }

    /// Write a build-log record for the save that just happened.
    ///
    /// **Only an explicit save writes one.** An autosave is not a revision the
    /// builder chose; it is a safety copy, and filling a history with them
    /// would bury the entries that mean something.
    fn record_revision(&mut self, path: &std::path::Path, json: &str) {
        let designation = |p: PartId| self.catalog.designation(p).to_string();
        // The journal is what happened; the diff is the fallback for a
        // session that made more changes than the journal holds, or a
        // document opened without one.
        let whole = self.workspace.journal_is_whole();
        let journal = self.workspace.take_journal();
        let delta: Vec<litor_build::revision::DeltaOp> = if whole && !journal.is_empty() {
            journal
                .iter()
                .flat_map(|e| litor_build::revision::to_delta(e, &designation))
                .collect()
        } else {
            match &self.last_written {
                Some(before) => litor_build::revision::diff(
                    before,
                    self.workspace.model(),
                    &designation,
                ),
                None => Vec::new(),
            }
        };

        // What changed beside the model: markers, so the history says so.
        // Restoring them is the snapshot's job.
        let mut delta = delta;
        let side = self.side_digest();
        if let Some(before) = &self.last_side_digest {
            use litor_build::revision::DeltaOp;
            if before.0 != side.0 {
                delta.push(DeltaOp::JointChange { what: "rig corrected".into() });
            }
            if before.1 != side.1 {
                delta.push(DeltaOp::PoseChange { what: format!("{} poses", self.poses.poses.len()) });
            }
            if before.2 != side.2 {
                delta.push(DeltaOp::ShotChange { what: format!("{} shots", self.shots.len()) });
            }
        }
        self.last_side_digest = Some(side);
        // A whole snapshot now and then, so any revision can be rebuilt by
        // replaying a handful of deltas (PRD §45, §48).
        let checkpoint = litor_build::revision::checkpoint_due(
            litor_build::revision::since_checkpoint(&self.build_log),
            &delta,
        )
        .then(|| crate::storage::write_object(path, json.as_bytes()).ok())
        .flatten();

        let parent = (self.doc_revision_saved > 0).then_some(self.doc_revision_saved);
        self.doc_revision_saved += 1;
        let revision = self.doc_revision_saved;

        let mut stats = litor_build::revision::BuildStats::of(&delta);
        stats.parts = self.analysis.part_count;
        stats.unique_parts = self.analysis.distinct_batches;
        stats.weight_g = self.analysis.total_weight_g;
        stats.steps = self.workspace.model().steps().len();
        stats.submodels = self.workspace.model().submodels().len();

        let record = litor_build::revision::BuildLogRecord {
            revision,
            parent,
            at: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs()),
            note: std::mem::take(&mut self.revision_note),
            thumbnail: self
                .log_thumbnail()
                .and_then(|png| crate::storage::write_log_thumbnail(path, revision, &png).ok()),
            stats,
            delta,
            checkpoint,
        };
        // The one sink there is keeps it here. LEFA is where it is meant to
        // go, and there is no service to send it to yet.
        use litor_build::revision::Sink;
        let _ = self.sink.push(&record, None);
        if let Ok(line) = serde_json::to_string(&record) {
            let _ = crate::storage::append_log(path, &line);
        }
        self.last_written = Some(self.workspace.model().clone());
    }

    /// The open document as a `.litor` file.
    fn document_json(&self) -> String {
        let name = self
            .document
            .as_ref()
            .and_then(|p| p.file_stem())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Litor model".to_owned());
        self.document_json_named(&name)
    }

    /// The same, under a name. Save, autosave and checkpoints all write this
    /// one thing, so none of them can leave a part of the document out.
    fn document_json_named(&self, name: &str) -> String {
        project::to_json_full(
            self.workspace.model(),
            name,
            |p| self.catalog.designation(p).to_string(),
            &self.poses,
            &self.rig_edits,
            // The stage rides inside the scene object: older builds read a
            // scene and ignore a field they do not know.
            serde_json::to_value(self.scene).ok().map(|mut scene| {
                if let (Some(object), Ok(stage)) = (scene.as_object_mut(), serde_json::to_value(&self.stage)) {
                    object.insert("stage".into(), stage);
                }
                if !self.references.is_empty()
                    && let (Some(object), Ok(refs)) = (scene.as_object_mut(), serde_json::to_value(&self.references))
                {
                    object.insert("references".into(), refs);
                }
                if let (Some(object), Some(path)) = (scene.as_object_mut(), &self.env_path) {
                    object.insert("hdri_path".into(), serde_json::Value::String(path.clone()));
                }
                scene
            }),
            &self.shots.iter().filter_map(|s| serde_json::to_value(s).ok()).collect::<Vec<_>>(),
        )
    }

    /// Park a copy of the open document, if anything has changed since the
    /// last one.
    fn autosave(&mut self) {
        let about = crate::storage::Recovered {
            document: self.document.as_ref().map(|p| p.display().to_string()),
            name: self
                .document
                .as_ref()
                .and_then(|p| p.file_stem())
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "Untitled".to_owned()),
            parts: self.workspace.model().len(),
            at: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs()),
        };
        let json = self.document_json();
        self.last_autosave = std::time::Instant::now();
        self.autosaved_revision = self.document_revision();
        if let Err(e) = crate::storage::write_recovery(&json, &about) {
            // Said once, not once a frame.
            self.status = format!("Could not write the recovery copy — {e}");
        }
    }

    /// Offer what the last session left behind.
    fn recovery_window(&mut self, ctx: &egui::Context) {
        let Some(found) = self.recovery.clone() else { return };
        let mut choice: Option<u8> = None;
        egui::Window::new("Litor closed unexpectedly")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.label(format!(
                    "There is unsaved work from the last session: '{}', {} parts.",
                    found.name,
                    thousands(found.parts as u64)
                ));
                if let Some(doc) = &found.document {
                    ui.label(RichText::new(doc).color(MUTED).size(crate::theme::text::LABEL));
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("Recover").clicked() {
                        choice = Some(0);
                    }
                    if ui.button("Discard").clicked() {
                        choice = Some(1);
                    }
                    if ui
                        .button("Keep for later")
                        .on_hover_text("Put it aside without opening it, and stop asking")
                        .clicked()
                    {
                        choice = Some(2);
                    }
                });
            });
        let Some(choice) = choice else { return };
        self.recovery = None;
        match choice {
            0 => {
                let Some(json) = crate::storage::recovery_snapshot() else { return };
                self.load_json(&json, found.document.as_ref().map(std::path::PathBuf::from));
                // **Left dirty on purpose.** Recovering does not overwrite
                // the file it came from until the builder presses Save.
                self.saved_revision = self.saved_revision.wrapping_sub(1);
                self.status = "Recovered — not saved yet.".into();
            }
            1 => {
                crate::storage::clear_recovery();
                self.status = "Discarded the recovered session.".into();
            }
            _ => {
                let keep = self.settings.files.keep_backups;
                self.status = match crate::storage::keep_recovery_for_later(keep) {
                    Ok(path) => format!("Kept at {}", path.display()),
                    Err(e) => format!("Could not keep it — {e}"),
                };
            }
        }
    }

    /// Ask before throwing away unsaved work.
    ///
    /// An egui window rather than `rfd::MessageDialog`: a native modal blocks
    /// the frame, which means the viewport behind it stops and a test cannot
    /// drive it. `egui_kittest` is already a dev-dependency and can press
    /// these buttons.
    fn confirm_window(&mut self, ctx: &egui::Context) {
        let Some(pending) = self.confirm.clone() else { return };
        let mut answered: Option<bool> = None;
        let mut cancelled = false;
        egui::Window::new("Unsaved changes")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                let where_to = match &self.document {
                    Some(path) => format!("'{}'", path.display()),
                    None => "this model".to_owned(),
                };
                ui.label(format!(
                    "You have changes to {where_to} that are not saved. Save them before you \
                     {}?",
                    pending.describe()
                ));
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("Save").clicked() {
                        answered = Some(true);
                    }
                    if ui.button("Discard").clicked() {
                        answered = Some(false);
                    }
                    if ui.button("Cancel").clicked() {
                        cancelled = true;
                    }
                });
            });
        if cancelled {
            self.confirm = None;
            return;
        }
        let Some(save_first) = answered else { return };
        self.confirm = None;
        if save_first {
            self.save_project();
            // A save the builder cancelled out of is not a save, and going
            // ahead would lose exactly what they just refused to lose.
            if self.is_dirty() {
                self.status = "Not saved — nothing was discarded.".into();
                return;
            }
        }
        self.proceed(pending);
    }

    /// How many changes the open document has seen.
    ///
    /// **Derived, never stored.** A dirty flag that is set and cleared by hand
    /// drifts the first time somebody adds a mutation and forgets to set it;
    /// a counter compared against the counter at the last save cannot.
    fn document_revision(&self) -> u64 {
        self.workspace.revision() + self.side_revision
    }

    fn is_dirty(&self) -> bool {
        self.document_revision() != self.saved_revision
    }

    /// Note that something saved with the document, but living outside the
    /// workspace, has changed.
    fn touched(&mut self) {
        self.side_revision += 1;
    }

    /// Do it, or ask first if there is work that would be lost.
    fn guard(&mut self, what: Pending) {
        if self.is_dirty() {
            self.confirm = Some(what);
        } else {
            self.proceed(what);
        }
    }

    /// Carry out what the builder confirmed.
    fn proceed(&mut self, what: Pending) {
        match what {
            Pending::New => self.new_document(),
            Pending::Open(path) => self.open_path(&path),
            Pending::Import(path) => self.import_file(&path),
            Pending::Sample => self.load_demo(),
            Pending::Quit => self.quitting = true,
            Pending::Revision(target) => self.open_revision(target),
        }
    }

    fn new_document(&mut self) {
        self.workspace.clear();
        self.undo_log.clear(&self.workspace);
        self.selection.clear();
        self.shots.clear();
        self.stage = litor_photo::stage::Stage::default();
        self.references = crate::reference::References::default();
        self.reload_references();
        self.poses = litor_build::rig::PoseLibrary::default();
        self.rig_edits = litor_build::rig::RigEdits::default();
        self.active_submodel = None;
        self.document = None;
        self.rebuild_rig_quietly();
        self.mark_saved();
        self.begin_session();
        self.status = "Cleared.".into();
    }

    /// The document on disk now matches what is open.
    ///
    /// Also the moment the recovery copy stops meaning anything: there is
    /// nothing left to recover.
    fn mark_saved(&mut self) {
        self.saved_revision = self.document_revision();
        self.autosaved_revision = self.saved_revision;
        crate::storage::clear_recovery();
    }

    /// Save, apply, rename, duplicate or delete a shot.
    fn shot_action(&mut self, action: ui::photo::ShotAction) {
        use ui::photo::ShotAction;
        match action {
            ShotAction::Capture => {
                let name = match self.photo_draft.shot_name.trim() {
                    "" => format!("Shot {}", self.shots.len() + 1),
                    typed => typed.to_owned(),
                };
                self.shots.push(self.current_shot(name));
                self.touched();
                self.photo_draft.shot_name.clear();
                self.photo_draft.renaming = None;
                self.status = format!("Saved {} shot(s).", self.shots.len());
            }
            ShotAction::Rename(index) => {
                let name = self.photo_draft.shot_name.trim().to_owned();
                if let Some(shot) = self.shots.get_mut(index)
                    && !name.is_empty()
                {
                    shot.name = name;
                }
                self.photo_draft.renaming = None;
                self.photo_draft.shot_name.clear();
                self.touched();
            }
            ShotAction::Duplicate(index) => {
                if let Some(shot) = self.shots.get(index) {
                    let mut copy = shot.clone();
                    copy.name = format!("{} copy", shot.name);
                    self.shots.insert(index + 1, copy);
                    self.touched();
                }
            }
            ShotAction::Variant(index) => {
                // The same picture to change one thing in: same camera, and
                // the camera locked so that it stays the same picture.
                if let Some(shot) = self.shots.get(index) {
                    let mut copy = shot.clone();
                    copy.name = format!("{} variant", shot.name);
                    let mut stage = copy.stage.take().unwrap_or_else(|| self.stage.clone());
                    stage.camera_locked = true;
                    copy.stage = Some(stage);
                    self.shots.insert(index + 1, copy);
                    self.touched();
                    self.shot_action(ShotAction::Apply(index + 1));
                }
            }
            ShotAction::Delete(index) => {
                if index < self.shots.len() {
                    let gone = self.shots.remove(index);
                    self.touched();
                    self.status = format!("Deleted {}.", gone.name);
                }
            }
            ShotAction::Apply(index) => {
                let Some(shot) = self.shots.get(index).cloned() else { return };
                // With the camera locked, a shot brings back everything but
                // where the camera stands.
                let keep = self.stage.camera_locked.then_some(self.scene.camera);
                self.scene = shot.scene;
                if let Some(camera) = keep {
                    self.scene.camera = camera;
                }
                self.camera.take_photo_camera(&self.scene.camera);
                self.camera_written = self.scene.camera;
                let locked = self.stage.camera_locked;
                self.stage = shot.stage.clone().unwrap_or_default();
                self.stage.camera_locked |= locked;
                self.uploaded = None;

                // Visibility, then the pose. Both are restored by name rather
                // than by index, so a shot survives the model being edited
                // under it — and says how much of it did not.
                let all: Vec<PartInstanceId> =
                    self.workspace.model().iter().map(|i| i.id).collect();
                self.workspace.set_hidden(&all, false);
                self.workspace.set_hidden(&shot.hidden, true);

                self.pose.clear();
                let mut lost = 0;
                for (parts, angles) in &shot.pose {
                    match self.rig.joints.iter().find(|j| j.parts == *parts).copied() {
                        Some(joint) => self.pose.set(&joint, *angles),
                        None => lost += 1,
                    }
                }
                self.refresh_pose();
                self.status = if lost > 0 {
                    format!("Applied {} — {lost} joint(s) no longer exist.", shot.name)
                } else {
                    format!("Applied {}.", shot.name)
                };
            }
        }
    }

    /// The picture as it stands right now, as a shot.
    fn current_shot(&self, name: String) -> litor_photo::Shot {
        litor_photo::Shot {
            name,
            scene: self.scene,
            pose: self
                .pose
                .turned_joints()
                .filter_map(|(id, angles)| Some((self.rig.joint(id)?.parts, angles)))
                .collect(),
            hidden: self.workspace.model().iter().filter(|i| i.hidden).map(|i| i.id).collect(),
            stage: (!self.stage.is_plain() || self.stage.camera_locked).then(|| self.stage.clone()),
        }
        .sorted()
    }

    /// Put the selection where the numeric panel says.
    ///
    /// The **delta** is rounded, not each part's destination, so the offsets
    /// inside a group survive: twenty parts asked to move to a whole stud
    /// should move together, not collapse onto the same cell.
    fn apply_transform(&mut self, action: ui::build::TransformAction) {
        use ui::build::TransformAction;
        let model = self.workspace.model();
        let anchor = match self.selection.primary().and_then(|id| model.get(id)) {
            Some(inst) => inst.origin(),
            None => return,
        };
        match action {
            TransformAction::SetPosition([x, y, z]) => {
                let want = Vec3::new(x * LDU_PER_STUD, y * LDU_PER_PLATE, z * LDU_PER_STUD);
                let d = Pos::new(
                    (want.x - anchor.x).round() as i32,
                    (want.y - anchor.y).round() as i32,
                    (want.z - anchor.z).round() as i32,
                );
                if d == Pos::new(0, 0, 0) {
                    return;
                }
                let moves: Vec<_> = self
                    .selection
                    .iter()
                    .filter_map(|id| {
                        let inst = self.workspace.model().get(id)?;
                        Some((id, match inst.placement {
                            litor_model::Placement::Grid { pos, orient } => {
                                litor_model::Placement::Grid { pos: pos + d, orient }
                            }
                            litor_model::Placement::Free(t) => litor_model::Placement::Free(
                                t.translated(Vec3::new(d.x as f32, d.y as f32, d.z as f32)),
                            ),
                        }))
                    })
                    .collect();
                let r = self.workspace.transform_many(&self.catalog, &moves);
                self.report(r, "Moved.");
            }
            TransformAction::SetRotation(degrees) => {
                // The lattice has four rotations about Y and no others, so a
                // typed angle is snapped and the status bar says to what.
                let quarters = (degrees / 90.0).round() as i32;
                let mut turn = Orientation::IDENTITY;
                for _ in 0..quarters.rem_euclid(4) {
                    turn = turn.yaw_cw();
                }
                let ids: Vec<PartInstanceId> = self.selection.iter().collect();
                for id in ids {
                    let _ = self.workspace.turn_part(&self.catalog, id, turn);
                }
                self.status = format!("Turned to {}°.", quarters * 90);
            }
        }
    }

    /// Take hold of a gizmo handle.
    fn gizmo_grab(&mut self, handle: Handle, ray: &pick::Ray) {
        let Some(g) = self.gizmo() else { return };
        let Some(grab) = self.gizmo_reading(handle, ray, g.centre) else { return };
        let model = self.workspace.model();
        let from: Vec<_> = self
            .selection
            .iter()
            .filter_map(|id| model.get(id).map(|i| (id, i.placement)))
            .collect();
        if from.is_empty() {
            return;
        }
        self.gizmo_drag = Some(GizmoDrag {
            handle,
            grab,
            pivot: Pos::new(
                g.centre.x.round() as i32,
                g.centre.y.round() as i32,
                g.centre.z.round() as i32,
            ),
            from,
            applied: 0,
        });
    }

    /// Where the cursor is along the handle: LDU for an axis, radians for the
    /// ring.
    fn gizmo_reading(&self, handle: Handle, ray: &pick::Ray, centre: Vec3) -> Option<f32> {
        match handle {
            Handle::Axis(index) => {
                let axis = [Vec3::X, Vec3::Y, Vec3::Z][index];
                // Drag in the plane that holds the axis and faces the camera
                // most squarely. Looking straight down the axis there is no
                // such plane, and the honest answer is to refuse the drag
                // rather than produce a number.
                let view = (self.camera.eye() - centre).normalize_or(Vec3::Y);
                let normal = axis.cross(view).cross(axis);
                if normal.length_squared() < 1e-4 {
                    return None;
                }
                let hit = plane_hit(ray, centre, normal.normalize())?;
                Some((hit - centre).dot(axis))
            }
            Handle::Ring => {
                let hit = plane_hit(ray, centre, Vec3::Y)?;
                Some((hit.x - centre.x).atan2(hit.z - centre.z))
            }
        }
    }

    /// Follow the cursor, quantised to the grid.
    fn gizmo_drag_to(&mut self, ray: &pick::Ray) {
        let Some(drag) = self.gizmo_drag.clone() else { return };
        let Some(g) = self.gizmo() else { return };
        let pivot = Vec3::new(drag.pivot.x as f32, drag.pivot.y as f32, drag.pivot.z as f32);
        let Some(now) = self.gizmo_reading(drag.handle, ray, pivot) else { return };

        let steps = match drag.handle {
            Handle::Axis(index) => {
                // The same increment the arrow keys use, so the two ways of
                // moving a part agree.
                let (across, up) = self.nudge_step();
                let step = if index == 1 { up as f32 } else { across as f32 };
                let fine = self.fine_drag;
                quantise(now - drag.grab, if fine { 1.0 } else { step })
            }
            Handle::Ring => {
                let turn = std::f32::consts::FRAC_PI_2;
                quantise(now - drag.grab, turn)
            }
        };
        let _ = g;
        if steps == drag.applied {
            return;
        }

        let moves = self.gizmo_placements(&drag, steps);
        match self.workspace.preview_transform(&self.catalog, &moves) {
            Ok(()) => {
                if let Some(d) = self.gizmo_drag.as_mut() {
                    d.applied = steps;
                }
            }
            // Never fight the cursor: the parts stay where they last fitted
            // and the status bar says why they stopped.
            Err(e) => self.status = format!("Blocked — {e}"),
        }
    }

    /// Where every dragged part goes, `steps` from where the drag began.
    fn gizmo_placements(
        &self,
        drag: &GizmoDrag,
        steps: i32,
    ) -> Vec<(PartInstanceId, litor_model::Placement)> {
        let pivot = drag.pivot;
        drag.from
            .iter()
            .map(|(id, was)| {
                let to = match drag.handle {
                    Handle::Axis(index) => {
                        let (across, up) = self.nudge_step();
                        let step = if index == 1 { up } else { across };
                        let step = if self.fine_drag { 1 } else { step };
                        let mut d = Pos::new(0, 0, 0);
                        match index {
                            0 => d.x = steps * step,
                            1 => d.y = steps * step,
                            _ => d.z = steps * step,
                        }
                        match *was {
                            litor_model::Placement::Grid { pos, orient } => {
                                litor_model::Placement::Grid { pos: pos + d, orient }
                            }
                            litor_model::Placement::Free(t) => litor_model::Placement::Free(
                                t.translated(Vec3::new(d.x as f32, d.y as f32, d.z as f32)),
                            ),
                        }
                    }
                    Handle::Ring => {
                        // Quarter turns about the frozen pivot, so a group
                        // turns as a group rather than each part on its own
                        // origin. On integers this is exact.
                        let mut turn = Orientation::IDENTITY;
                        let quarters = steps.rem_euclid(4);
                        for _ in 0..quarters {
                            turn = turn.yaw_cw();
                        }
                        match *was {
                            litor_model::Placement::Grid { pos, orient } => {
                                let rel = pos - pivot;
                                let spun = turn.apply(glam::IVec3::new(rel.x, rel.y, rel.z));
                                litor_model::Placement::Grid {
                                    pos: pivot + Pos::new(spun.x, spun.y, spun.z),
                                    orient: turn.compose(orient),
                                }
                            }
                            litor_model::Placement::Free(t) => {
                                litor_model::Placement::Free(t.rotated(turn))
                            }
                        }
                    }
                };
                (*id, to)
            })
            .collect()
    }

    /// Put everything back where the drag found it.
    fn gizmo_cancel(&mut self) {
        let Some(drag) = self.gizmo_drag.take() else { return };
        if drag.applied != 0 {
            let back: Vec<_> = drag.from.clone();
            let _ = self.workspace.preview_transform(&self.catalog, &back);
        }
        self.status = "Drag cancelled.".into();
    }

    /// The mouse came up: this is the moment the gesture becomes history.
    fn gizmo_release(&mut self) {
        let Some(drag) = self.gizmo_drag.take() else { return };
        if drag.applied == 0 {
            return;
        }
        self.workspace.record_transform(&drag.from);
        self.status = match drag.handle {
            Handle::Ring => format!("Turned {} part(s).", drag.from.len()),
            Handle::Axis(_) => format!("Moved {} part(s).", drag.from.len()),
        };
    }

    /// Select every part that is actually on screen.
    ///
    /// Not every part in the model: selecting what you cannot see, and then
    /// deleting it, is the kind of surprise a builder never forgives.
    fn select_all(&mut self) {
        let ids: Vec<PartInstanceId> = self
            .workspace
            .model()
            .iter()
            .filter(|i| matches!(self.shown(i), Shown::Solid))
            .map(|i| i.id)
            .collect();
        self.selection.clear();
        self.selection.extend(ids.iter().copied());
        self.status = format!("{} parts selected.", ids.len());
    }

    /// Take a copy of the selection.
    fn copy_selection(&mut self) {
        let model = self.workspace.model();
        self.clipboard = self.selection.iter().filter_map(|id| model.get(id).cloned()).collect();
        self.status = match self.clipboard.len() {
            0 => "Nothing to copy.".into(),
            n => format!("Copied {n} part(s)."),
        };
    }

    /// Put a copy of `parts` into the model, shifted by `offset`, and select it.
    ///
    /// The step is the one being built in, not the one the originals came
    /// from: a roof copied out of step 2 and pasted while working in step 14
    /// belongs to step 14, and preserving the original would scatter one copy
    /// across the build order. The assembly in focus wins for the same reason.
    fn paste_parts(&mut self, parts: &[PartInstance], offset: Pos) {
        if parts.is_empty() {
            self.status = "Nothing to paste.".into();
            return;
        }
        let step = match self.settings.steps.add_to {
            crate::settings::AddTo::CurrentStep => self.current_step,
            crate::settings::AddTo::LastStep => self.workspace.model().last_step(),
        };
        let submodel = self.active_submodel.unwrap_or(litor_model::SubmodelId::ROOT);
        let made: Vec<PartInstance> = parts
            .iter()
            .map(|p| {
                let placement = match p.placement {
                    litor_model::Placement::Grid { pos, orient } => {
                        litor_model::Placement::Grid { pos: pos + offset, orient }
                    }
                    litor_model::Placement::Free(t) => litor_model::Placement::Free(t.translated(
                        Vec3::new(offset.x as f32, offset.y as f32, offset.z as f32),
                    )),
                };
                PartInstance {
                    placement,
                    step,
                    submodel,
                    // Pasting something you cannot see is the same trap as
                    // selecting something you cannot see.
                    hidden: false,
                    ..p.clone()
                }
            })
            .collect();
        match self.workspace.add_parts(&self.catalog, made) {
            Ok(ids) => {
                self.selection.clear();
                self.selection.extend(ids.iter().copied());
                self.status = format!("Pasted {} part(s).", ids.len());
            }
            Err(e) => self.status = format!("Blocked — {e}"),
        }
    }

    /// One grid step across, which is where a paste with nowhere else to go
    /// and a duplicate both land.
    fn paste_offset(&self) -> Pos {
        let (across, _) = self.nudge_step();
        Pos::new(across, 0, 0)
    }

    fn cut_selection(&mut self) {
        self.copy_selection();
        self.delete_selection();
    }

    fn paste_clipboard(&mut self) {
        let parts = std::mem::take(&mut self.clipboard);
        let offset = self.paste_offset();
        self.paste_parts(&parts, offset);
        self.clipboard = parts;
    }

    fn duplicate_selection(&mut self) {
        let model = self.workspace.model();
        // Deliberately not through the clipboard: clobbering what somebody
        // copied because they pressed Duplicate is a small betrayal.
        let parts: Vec<PartInstance> =
            self.selection.iter().filter_map(|id| model.get(id).cloned()).collect();
        let offset = self.paste_offset();
        self.paste_parts(&parts, offset);
    }

    fn hide_selection(&mut self) {
        let ids: Vec<PartInstanceId> = self.selection.iter().collect();
        let n = self.workspace.set_hidden(&ids, true);
        // A selection you cannot see is a trap: the gizmo would sit on
        // nothing and Delete would take parts that are not on screen.
        self.selection.clear();
        self.status = format!("Hid {n} part(s). View, Show all brings them back.");
    }

    fn isolate_selection(&mut self) {
        let keep: std::collections::HashSet<PartInstanceId> = self.selection.iter().collect();
        let ids: Vec<PartInstanceId> = self
            .workspace
            .model()
            .iter()
            .filter(|i| !keep.contains(&i.id))
            .map(|i| i.id)
            .collect();
        let n = self.workspace.set_hidden(&ids, true);
        self.status = format!("Hid {n} part(s) around the selection.");
    }

    fn delete_selection(&mut self) {
        let ids: Vec<PartInstanceId> = self.selection.iter().collect();
        if ids.is_empty() {
            return;
        }
        self.selection.clear();
        let n = self.workspace.remove_parts(&self.catalog, &ids);
        self.status = format!("Deleted {n} part(s).");
    }

    /// Recompute the browser's result list if the query changed.
    ///
    /// Ranking lives in [`Catalog::search`] so the browser and the
    /// contact-sheet tool agree; caching it here keeps 20,000 comparisons off
    /// the per-frame path.
    fn refresh_results(&mut self) {
        let key = (self.search.trim().to_lowercase(), self.category_filter);
        if self.results_key.as_ref() == Some(&key) {
            return;
        }
        // **Every match, not the first 150.** The cap used to stop the list
        // a fifth of the way down a library of 25,816 parts, which reads as a
        // scroll that gives up rather than as a limit. It was not buying
        // anything either: `search` ranks and sorts the whole library before
        // it truncates, so capping saved 0 ms of the 5 it costs.
        let (hits, total) = self.catalog.search(&key.0, key.1, usize::MAX);
        self.result_count = total;
        self.results = hits;
        self.results_key = Some(key);
    }

    /// A search box shaped like the design's: one raised pill with the lens
    /// inside it, rather than egui's framed field with a separate button.
    ///
    /// Also the Korean IME probe called for in v0.2 §10.3 — type into it.
    /// Hangul only appears at all because `theme.rs` bundles a face that has
    /// it; egui's own draws every syllable as an empty box.
    fn search_box(&mut self, ui: &mut egui::Ui) {
        let (rect, _) = ui.allocate_exact_size(
            egui::vec2(ui.available_width(), 28.0),
            egui::Sense::hover(),
        );
        ui.painter().rect_filled(rect, theme::radius::CARD, theme::RAISED);
        let inner = rect.shrink2(egui::vec2(theme::space::SM, 0.0));
        let lens = egui::Rect::from_center_size(
            egui::pos2(inner.right() - theme::metric::ICON / 2.0, inner.center().y),
            egui::Vec2::splat(theme::metric::ICON),
        );
        Icon::Search.paint(ui.painter(), lens, theme::INK_MUTED, 1.0);
        let field = egui::Rect::from_min_max(
            inner.min,
            egui::pos2(lens.left() - theme::space::XS, inner.max.y),
        );
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(field)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
            |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.search)
                        .frame(egui::Frame::NONE)
                        .hint_text("searching parts")
                        .desired_width(f32::INFINITY),
                );
            },
        );
    }

    fn parts_panel(&mut self, ui: &mut egui::Ui) {
        self.search_box(ui);
        ui.add_space(theme::space::MD);

        // The library sorts its parts into about ninety categories, which is
        // the order a real palette works at — too many for a row of chips, so
        // they get a list of their own that folds away.
        let current = self.category_filter.map_or_else(
            || format!("All categories  ·  {}", thousands(self.catalog.len() as u64)),
            |c| self.catalog.category_name(c).to_owned(),
        );
        let mut state = egui::collapsing_header::CollapsingState::load_with_default_open(
            ui.ctx(),
            egui::Id::unique("litor.categories"),
            false,
        );
        let open = state.is_open();
        let chevron = if open { Icon::ChevronDown } else { Icon::ChevronRight };
        if theme::row(ui, &current, Some(theme::RAISED), None, Some(chevron)).clicked() {
            state.toggle(ui);
        }
        state.store(ui.ctx());
        if open {
            egui::ScrollArea::vertical()
                .id_salt("litor.categories.scroll")
                .max_height(220.0)
                .show(ui, |ui| {
                    if theme::row(ui, "All categories", None, None, None).clicked() {
                        self.category_filter = None;
                    }
                    for (index, info) in self.catalog.categories().iter().enumerate() {
                        let id = CategoryId(index as u16);
                        let on = self.category_filter == Some(id);
                        let label =
                            format!("{}  ·  {}", info.name, thousands(info.parts as u64));
                        let fill = on.then_some(theme::SELECTED);
                        if theme::row(ui, &label, fill, None, None).clicked() {
                            self.category_filter = if on { None } else { Some(id) };
                        }
                    }
                });
        }
        ui.add_space(theme::space::MD);

        self.refresh_results();
        let (matches, shown) = (self.result_count, self.results.clone());
        ui.horizontal(|ui| {
            theme::label(ui, "parts");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                theme::label(ui, &thousands(matches as u64));
            });
        });
        ui.add_space(theme::space::XS);

        let mut pick_part = None;
        let mut visible: Vec<PartId> = Vec::new();
        // The colours below need somewhere to be, and they were being cut off
        // by the bottom of the dock with no way to reach them. Splitting the
        // remaining height between the two means neither can hide the other.
        let height = (ui.available_height() * 0.55).max(180.0);
        egui::ScrollArea::vertical()
            .id_salt("litor.parts.results")
            .max_height(height)
            .show_rows(ui, theme::metric::CARD, shown.len(), |ui, range| {
                ui.spacing_mut().item_spacing.y = theme::space::SM;
                // **Only the rows on screen are laid out.** Twenty of them,
                // whether the search matched fifty parts or every one of
                // them — which is what lets the cap go away.
                for id in &shown[range] {
                    let designation = self.catalog.designation(*id);
                    let description = self.catalog.description(*id);
                    let unofficial = self.catalog.is_unofficial(*id);
                    let selected = *id == self.active_part;
                    // **One card, painted, not a stack of nested layouts.**
                    // The design's card is 44 tall whatever is in it, and an
                    // egui row built out of `horizontal` and `vertical` is as
                    // tall as whatever ended up inside — so the list grew and
                    // shrank as thumbnails arrived.
                    let (rect, row) = ui.allocate_exact_size(
                        egui::vec2(ui.available_width(), theme::metric::CARD),
                        egui::Sense::click(),
                    );
                    if ui.is_rect_visible(rect) {
                        visible.push(*id);
                        // Ultima's card: the second surface with a subtle
                        // edge at rest, the state greys under the pointer
                        // and when chosen.
                        let (fill, edge) = match (selected, row.hovered()) {
                            (true, true) => (theme::PRESSED, theme::EDGE),
                            (true, false) => (theme::SELECTED, theme::EDGE),
                            (false, true) => (theme::HOVER, theme::HAIRLINE),
                            (false, false) => (theme::PANEL, theme::HAIRLINE),
                        };
                        ui.painter().rect(
                            rect,
                            theme::radius::CARD,
                            fill,
                            egui::Stroke::new(1.0, edge),
                            egui::StrokeKind::Inside,
                        );

                        let inner = rect.shrink(theme::space::SM);
                        let mut left = inner.left();
                        if self.settings.parts.show_thumbnail {
                            let thumb = egui::Rect::from_min_size(
                                egui::pos2(left, inner.center().y - theme::metric::THUMBNAIL / 2.0),
                                egui::Vec2::splat(theme::metric::THUMBNAIL),
                            );
                            match self.thumbnails.get(*id) {
                                Some(tex) => ui.painter().image(
                                    tex,
                                    thumb,
                                    egui::Rect::from_min_max(
                                        egui::pos2(0.0, 0.0),
                                        egui::pos2(1.0, 1.0),
                                    ),
                                    Color32::WHITE,
                                ),
                                // A placeholder keeps the list from jumping as
                                // thumbnails fill in behind the scroll.
                                None => ui.painter().rect_filled(
                                    thumb,
                                    theme::radius::FIELD,
                                    theme::SLOT,
                                ),
                            };
                            left = thumb.right() + theme::space::SM;
                        }

                        let width = (inner.right() - left).max(0.0);
                        let mut y = inner.center().y;
                        if self.settings.parts.show_name && self.settings.parts.show_number {
                            y -= 8.0;
                        }
                        if self.settings.parts.show_name {
                            let galley =
                                theme::fitted(ui, description, width, theme::INK);
                            let h = galley.size().y;
                            ui.painter().galley(
                                egui::pos2(left, y - h / 2.0),
                                galley,
                                theme::INK,
                            );
                            y += 16.0;
                        }
                        if self.settings.parts.show_number {
                            // An uncertified part can be wrong in ways an
                            // official one is not, and the builder is the one
                            // who can tell when a result looks off.
                            let under = if unofficial {
                                format!("{designation}  ·  unofficial")
                            } else {
                                designation.to_owned()
                            };
                            let colour =
                                if unofficial { theme::WARN } else { theme::INK_MUTED };
                            ui.painter().text(
                                egui::pos2(left, y - 6.0),
                                egui::Align2::LEFT_TOP,
                                under,
                                egui::FontId::proportional(theme::text::LABEL),
                                colour,
                            );
                        }
                    }
                    if row.clicked() {
                        pick_part = Some(*id);
                    }
                    if unofficial {
                        row.on_hover_text(
                            "Not in the official LDraw library — supplied by another \
                             parts library on this machine",
                        );
                    }
                }
            });
        // **Outside the scroll, not at the end of it.** `show_rows` sets the
        // viewport's height from the row count, so anything added after the
        // loop lands on top of the last card instead of below it.
        if matches == 0 {
            ui.add_space(theme::space::XS);
            ui::hint(ui, "No parts match.");
        }

        for id in visible {
            self.thumbnails.request(id);
        }

        if let Some(id) = pick_part {
            self.arm_part(id);
        }

        ui.add_space(theme::space::SM);
        self.colour_fold(ui, "litor.colour.parts", "The colour new parts are placed in", self.active_color, self.active_part);
    }

    /// A row naming the colour in hand that opens the full picker under it:
    /// in Parts, the colour new parts get; in the inspector, the selection's.
    fn colour_fold(&mut self, ui: &mut egui::Ui, id: &str, hint: &str, shown: u16, part: PartId) {
        let mut state = egui::collapsing_header::CollapsingState::load_with_default_open(
            ui.ctx(),
            egui::Id::unique(id),
            false,
        );
        let open = state.is_open();
        let chevron = if open { Icon::ChevronDown } else { Icon::ChevronRight };
        let label = format!("Colour · {}", self.catalog.color_name(shown));
        let response = ui
            .horizontal(|ui| {
                let c = self.catalog.color(shown);
                swatch(ui, c.rgb, c.alpha, false, theme::metric::ICON);
                theme::row(ui, &label, Some(theme::RAISED), None, Some(chevron))
            })
            .inner;
        if response.on_hover_text(hint).clicked() {
            state.toggle(ui);
        }
        state.store(ui.ctx());
        if open {
            ui.add_space(theme::space::XS);
            self.colour_picker(ui, shown, part);
        }
    }

    /// Every colour on offer, filtered the way Preferences, Parts & Colors
    /// says. A click picks it for new parts and paints the selection.
    fn colour_picker(&mut self, ui: &mut egui::Ui, shown: u16, part: PartId) {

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
            .colors_for(part)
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
                .selected_text(RichText::new(selected).size(crate::theme::text::LABEL))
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

        let active = shown;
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
            self.choose_color(code);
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
            ui.label(RichText::new(title).color(MUTED).size(theme::text::LABEL));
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
        self.panel_header(ui, "steps", ui::settings::Section::Steps);

        self.chrome.live(ui, |ui| {
            egui::ComboBox::from_id_salt("step_view")
                .selected_text(RichText::new(self.step_view.label()).size(crate::theme::text::LABEL))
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

        // **The open step shows what is in it.** The design draws the step
        // being worked on as a tinted group with its parts listed inside, and
        // the rest as plain rows. That is not decoration: a step is "which
        // parts have appeared by now", and a list of step names never once
        // said which parts those were.
        let inside: Vec<String> = self
            .workspace
            .model()
            .parts_in_step(current)
            .map(|inst| self.catalog.part(inst.part).name.clone())
            .collect();

        let mut select = None;
        let show_counts = self.settings.steps.show_part_count;
        self.chrome.live(ui, |ui| {
            egui::ScrollArea::vertical().max_height(260.0).min_scrolled_height(260.0).id_salt("steps").show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = theme::space::XS;
                for (index, (id, name, count)) in steps.iter().enumerate() {
                    let open = *id == current;
                    let label = if show_counts {
                        format!("{}.  {name}  ·  {count}", index + 1)
                    } else {
                        format!("{}.  {name}", index + 1)
                    };
                    if !open {
                        if theme::row(ui, &label, None, Some(Icon::ChevronRight), None)
                            .clicked()
                        {
                            select = Some(*id);
                        }
                        continue;
                    }
                    egui::Frame::NONE
                        .fill(theme::GROUP)
                        .corner_radius(theme::radius::CARD)
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = theme::space::SM;
                            theme::row(
                                ui,
                                &label,
                                Some(theme::SELECTED),
                                Some(Icon::ChevronDown),
                                None,
                            );
                            for part in &inside {
                                theme::row(ui, part, None, Some(Icon::Piece), None);
                            }
                            if inside.is_empty() {
                                theme::row(ui, "nothing in this step yet", None, None, None);
                            }
                        });
                }
            });
        });
        if let Some(id) = select {
            self.go_to_step(id);
        }

        ui.add_space(4.0);
        let index = self.workspace.model().step_index(self.current_step).unwrap_or(0);
        let last = steps.len().saturating_sub(1);
        let mut action: Option<StepAction> = None;
        self.chrome.live(ui, |ui| {
            if theme::outlined_button(ui, ultima_egui::icons::PLUS, "add step")
                .on_hover_text("Add a step at the end")
                .clicked()
            {
                action = Some(StepAction::Add);
            }
            ui.add_space(theme::space::XS);
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(steps.len() > 1, egui::Button::new("Remove"))
                    .on_hover_text("Remove this step — its parts move to the one beside it")
                    .on_disabled_hover_text("A model keeps at least one step")
                    .clicked()
                {
                    action = Some(StepAction::Remove);
                }
                if ui
                    .add_enabled(index > 0, egui::Button::new("Up"))
                    .on_hover_text("Move this step one earlier")
                    .on_disabled_hover_text("Already the first step")
                    .clicked()
                {
                    action = Some(StepAction::MoveUp);
                }
                if ui
                    .add_enabled(index < last, egui::Button::new("Down"))
                    .on_hover_text("Move this step one later")
                    .on_disabled_hover_text("Already the last step")
                    .clicked()
                {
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

        if let Some(selected) = self.selection.primary() {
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

        self.steps_extra(ui);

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

    /// Build's inspector, top to bottom as UI_STRUCTURE §3.5 has it: what is
    /// selected (or about to be placed), its appearance, transform, how parts
    /// are placed, what it is, and what can be done to it. Returns what the
    /// transform fields and the select buttons asked for.
    fn inspector_panel(
        &mut self,
        ui: &mut egui::Ui,
    ) -> (Option<ui::build::TransformAction>, Option<litor_build::select::SelectBy>) {
        let many = self.selection.len() > 1;
        if many {
            self.inspect_many(ui);
        }
        let selected = self
            .selection
            .primary()
            .and_then(|id| self.workspace.model().get(id))
            .cloned()
            .filter(|_| !many);

        // Who it is, and its colour.
        match &selected {
            Some(inst) => {
                let def = self.catalog.part(inst.part);
                theme::titled(ui, &def.name, &def.designation, true);
                ui::section(ui, "appearance");
                self.colour_fold(ui, "litor.colour.inspector", "Paint this part", inst.color, inst.part);
            }
            None if many => {
                ui::section(ui, "appearance");
                self.colour_fold(ui, "litor.colour.inspector", "Paint every selected part", self.active_color, self.active_part);
            }
            None if self.tool == Tool::Place => {
                let def = self.catalog.part(self.active_part);
                theme::titled(ui, &def.name, &def.designation, true);
                ui::hint(ui, Tool::Place.hint());
                ui::section(ui, "appearance");
                self.colour_fold(ui, "litor.colour.inspector", "The colour it is placed in", self.active_color, self.active_part);
            }
            None => {
                ui.label(RichText::new("Nothing selected").color(theme::INK).size(theme::text::BODY));
                ui.add_space(theme::space::XXS);
                ui::hint(ui, "Select a part in the viewport to edit it, or pick one in Parts to place it.");
                ui::section(ui, "model");
                let a = &self.analysis;
                kv(ui, "Parts", &thousands(a.part_count as u64));
                kv(ui, "Total weight", &format_weight(a.total_weight_g));
                kv(ui, "Balance", a.balance.label());
                ui::hint(ui, "Analyze (Cmd+3) has the rest.");
            }
        }

        // Where it is.
        let mut moved = None;
        if !self.selection.is_empty() {
            // The numeric panel speaks studs and plates, which a part off the
            // grid is not measured in; it shows the origin anyway, since that
            // is where the part is.
            let position = selected.as_ref().map(|i| {
                let o = i.origin();
                [o.x / LDU_PER_STUD, o.y / LDU_PER_PLATE, o.z / LDU_PER_STUD]
            });
            let rotation = selected
                .as_ref()
                .and_then(|i| i.grid().and_then(|(_, orient)| orient.yaw()))
                .map(|r| r.radians().to_degrees());
            moved = ui::build::transform(ui, &self.chrome, &mut self.build_draft, position, rotation);
        }

        self.placement_section(ui);

        // What it is.
        if let Some(inst) = selected.clone() {
            ui::section(ui, "info");
                let def = self.catalog.part(inst.part);
                // In the units a builder thinks in, with the exact position
                // under it. A part off the grid — from an imported model —
                // says so rather than pretending to whole studs.
                match inst.grid() {
                    Some((pos, orient)) => {
                        kv(ui, "Position", &grid_label(pos));
                        kv_explained(
                            ui,
                            "· in LDU",
                            &format!("{}, {}, {}", pos.x, pos.y, pos.z),
                            "LDraw units: 20 LDU = 1 stud across, 8 LDU = 1 plate high",
                        );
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
                    "Weight",
                    &format!("{:.2} g · {}", def.weight_g, def.weight_grade.label()),
                );
                kv_explained(ui, "Top studs", &def.top_stud_count().to_string(), "Studs on top, for other parts to press onto");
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
                self.inspect_part(ui, inst.id);
        }

        // What can be done to it.
        let mut grew = None;
        if !self.selection.is_empty() {
            self.actions_section(ui);
            grew = ui::build::selection_menu(ui, &self.chrome, selected.is_some());
        }
        (moved, grew)
    }

    /// How parts are placed: snapping, what happens on a collision, the grid.
    /// Settings, not properties of the part — but the ones a builder changes
    /// while building, so they sit beside the part rather than in Preferences.
    fn placement_section(&mut self, ui: &mut egui::Ui) {
        ui::section(ui, "placement");
        self.chrome.live(ui, |ui| {
            ui.checkbox(&mut self.settings.build.snap, "Snap to connectors")
                .on_hover_text("Seat the part on connectors — studs, pins, axle holes");
            ui.horizontal(|ui| {
                ui.label(RichText::new("Collision").color(MUTED).size(theme::text::LABEL));
                // The policy that actually decides is three-state.
                let policy = &mut self.settings.build.collision;
                egui::ComboBox::from_id_salt("litor.collision")
                    .selected_text(policy.label())
                    .width(ui.available_width())
                    .show_ui(ui, |ui| {
                        for option in crate::settings::Collision::ALL {
                            ui.selectable_value(policy, option, option.label());
                        }
                    })
                    .response
                    .on_hover_text("What happens when a part would land inside another");
            });
            ui.horizontal(|ui| {
                ui.checkbox(&mut self.settings.viewport.show_grid, "Grid");
                // `nudge_step` reads this: how far an arrow key moves a part.
                ui.add(
                    egui::DragValue::new(&mut self.settings.build.grid_studs)
                        .range(0.25..=8.0)
                        .speed(0.25)
                        .suffix(" stud"),
                )
                .on_hover_text("How far an arrow key moves a part");
            });
        });
    }

    /// What can be done to the selection.
    fn actions_section(&mut self, ui: &mut egui::Ui) {
        ui::section(ui, "actions");
        let mut pressed = None;
        let mut rotate = false;
        self.chrome.live(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                rotate = ui.button("Rotate").on_hover_text("A quarter turn · R, Shift+R the other way").clicked();
                for command in [Command::Duplicate, Command::Replace, Command::Hide, Command::Isolate, Command::Delete] {
                    if self.command_button(ui, command) {
                        pressed = Some(command);
                    }
                }
                ui.menu_button("Mirror", |ui| {
                    for axis in command::Axis::ALL {
                        for command in [Command::MirrorCopy(axis), Command::MirrorInPlace(axis)] {
                            if self.command_item(ui, command) {
                                pressed = Some(command);
                                ui.close();
                            }
                        }
                    }
                })
                .response
                .on_hover_text("Mirror the selection across a plane through its centre");
            });
        });
        if rotate {
            self.rotate(false);
        }
        if let Some(command) = pressed {
            self.run(command);
        }
    }

    /// A quarter turn: of the selection when there is one, of the part about
    /// to be placed otherwise.
    fn rotate(&mut self, back: bool) {
        let rot = if back { self.active_orient.yaw_ccw() } else { self.active_orient.yaw_cw() };
        self.active_orient = rot;
        if let Some(id) = self.selection.primary() {
            let turn = if back { Orientation::IDENTITY.yaw_ccw() } else { Orientation::IDENTITY.yaw_cw() };
            let r = self.workspace.turn_part(&self.catalog, id, turn);
            self.report(r, "Rotated.");
        } else {
            self.status = format!("Placing at {}.", rot.label());
        }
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
                ui.label(RichText::new(text).monospace().size(crate::theme::text::LABEL).color(MUTED));
                ui.separator();
            };
            ui.add_space(4.0);
            // What UI_STRUCTURE §12 has each mode say: the state of the work,
            // never controls.
            let saved = if self.is_dirty() { "Unsaved" } else { "Saved" };
            let parts = format!("{} parts", thousands(self.analysis.part_count as u64));
            match self.tab {
                Tab::Build => {
                    cell(ui, parts);
                    // Hidden work must never be invisible *and* forgotten —
                    // that is the obligation that comes with Hide not being
                    // undoable.
                    let hidden = self.workspace.hidden_count();
                    if hidden > 0 {
                        cell(ui, format!("{hidden} hidden"));
                    }
                    if !self.selection.is_empty() {
                        cell(ui, format!("{} selected", self.selection.len()));
                    }
                    let steps = self.workspace.model().steps();
                    let index = self.workspace.model().step_index(self.current_step).unwrap_or(0);
                    cell(ui, format!("Step {}/{}", index + 1, steps.len()));
                    cell(
                        ui,
                        if self.settings.build.snap {
                            format!("Snap {} stud", self.settings.build.grid_studs)
                        } else {
                            "Snap off".into()
                        },
                    );
                    cell(ui, saved.into());
                }
                Tab::Pose => {
                    cell(ui, parts);
                    if let Some(name) = self.pose_draft.selected.and_then(|id| self.rig.joint(id)).map(|j| {
                        self.rig
                            .segment(j.child)
                            .map(|s| s.name.clone())
                            .filter(|n| !n.is_empty())
                            .unwrap_or_else(|| j.port.label().to_owned())
                    }) {
                        cell(ui, format!("{name} selected"));
                    }
                    cell(ui, format!("{} joints", self.rig.joints.len()));
                    cell(ui, saved.into());
                }
                Tab::Analyze => {
                    cell(ui, ui::analyze::weight(self.analysis.total_weight_g, self.settings.analyze.weight));
                    cell(
                        ui,
                        match self.analysis.balance {
                            Balance::Unknown => "No ground contact".into(),
                            Balance::Indeterminate => "Balance not worked out".into(),
                            _ => format!("Balance {}", self.analysis.balance.label().to_lowercase()),
                        },
                    );
                    let issues = ui::analyze::issues(&self.analysis).len();
                    cell(ui, if issues == 0 { "No issues".into() } else { format!("{issues} issue(s)") });
                }
                Tab::Photo => {
                    let (w, h) = self.scene.export_resolution();
                    cell(ui, self.scene.lens.label());
                    cell(ui, format!("{w} × {h}"));
                    cell(ui, self.scene.export_format.label().to_owned());
                    cell(ui, saved.into());
                }
            }

            if self.settings.advanced.diagnostics {
                let ms = self.frame_clock.ms;
                cell(ui, format!("{:.0} fps · {ms:.1} ms", 1000.0 / ms.max(0.1)));
                if self.frame_clock.scale < 0.999 {
                    cell(ui, format!("res {:.0}%", self.frame_clock.scale * 100.0));
                }
                cell(ui, format!("{} draw calls", stats.draw_calls));
                cell(ui, format!("{} tris", thousands(stats.triangles as u64)));
                cell(ui, format!("{} visible · {} culled", thousands(stats.instances as u64), thousands(stats.culled as u64)));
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

            // The latest message at the far right, as §12 has it.
            let now = std::time::Instant::now();
            self.status_log.observe(&self.status, now);
            self.status_log.observe(&self.export_status, now);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(theme::space::MD);
                self.status_line(ui, now);
            });
        });
    }

    /// The latest message, marked when it is a failure or a refusal, with
    /// the ones before it a click away.
    fn status_line(&self, ui: &mut egui::Ui, now: std::time::Instant) {
        use crate::status::Kind;
        let Some(latest) = self.status_log.latest() else { return };
        // The kind is a badge in front of the message, so the message itself
        // stays ordinary text and only a failure turns it red.
        let colour = if latest.kind == Kind::Error { theme::BAD } else { theme::INK };
        let response = ui
            .horizontal(|ui| {
                match latest.kind {
                    Kind::Error => {
                        ui.add(ultima_egui::Badge::new("Error").danger());
                    }
                    Kind::Warn => {
                        ui.add(ultima_egui::Badge::new("Note").brand());
                    }
                    Kind::Info => {}
                }
                ui.add(egui::Label::new(RichText::new(&latest.text).size(theme::text::BODY).color(colour)).truncate());
            })
            .response
            .interact(egui::Sense::click())
            .on_hover_text("Click for the earlier messages");
        egui::Popup::menu(&response).id(egui::Id::unique("litor.status.log")).show(|ui| {
            ui.set_min_width(360.0);
            for entry in self.status_log.iter() {
                let colour = if entry.kind == Kind::Error { theme::BAD } else { theme::INK };
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(crate::status::age(now - entry.at))
                            .size(theme::text::LABEL)
                            .color(MUTED),
                    );
                    ui.label(RichText::new(&entry.text).size(theme::text::BODY).color(colour));
                });
            }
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

        // PHOTO is a photograph being framed, and a soft one would be judged
        // as the photograph: it always draws at full resolution.
        self.frame_clock.tick(self.settings.viewport.dynamic_resolution && !self.tab.is_photo());
        self.diag.frames.push(self.frame_clock.raw);
        let ppp = ui.ctx().pixels_per_point() * self.frame_clock.scale;
        let (pw, ph) = (((frame.width() * ppp) as u32).max(1), ((frame.height() * ppp) as u32).max(1));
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
                eye: self.camera.shading_eye(),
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
        if self.tab == Tab::Build {
            self.preview_bar(ui.ctx(), rect);
        } else {
            self.preview = None;
        }
        if self.tab.is_photo() {
            photo::paint_letterbox(ui.painter(), rect, frame);
            photo::paint_guides(ui.painter(), frame, &self.scene);
        }
        if self.settings.viewport.show_hints {
            ui::help::paint_strip(ui.painter(), rect, self.viewport_mode());
        }
        self.floating_toolbar(ui.ctx(), rect);
        // The box being dragged around parts. Painted over the viewport
        // rather than pushed through the renderer: it is a screen rectangle,
        // it lives for one gesture, and the overlay is for things in the
        // model.
        if let Some((from, _)) = self.marquee
            && let Some(to) = self.last_pointer
        {
            let painter = ui.painter();
            let box_rect = egui::Rect::from_two_pos(from, to);
            painter.rect_filled(box_rect, 0.0, Color32::from_rgba_unmultiplied(90, 160, 235, 40));
            painter.rect_stroke(
                box_rect,
                0.0,
                egui::Stroke::new(1.0, Color32::from_rgb(120, 190, 255)),
                egui::StrokeKind::Inside,
            );
        }
        // Fill in a few part thumbnails per frame. Doing this here rather than
        // in the panel keeps all GPU work for the frame in one place.
        if self.thumbnails.process(&self.device, &self.queue, &self.catalog) {
            ui.ctx().request_repaint();
        }

        // The offscreen target is redrawn every frame, so keep the clock running.
        ui.ctx().request_repaint();
    }

    /// What the mouse does in the viewport right now.
    fn viewport_mode(&self) -> ui::help::Viewport {
        use ui::help::Viewport;
        match self.tab {
            Tab::Build if self.tool == Tool::Place => Viewport::BuildPlace,
            Tab::Build => Viewport::BuildSelect,
            Tab::Pose if self.pose_draft.ik_armed.is_some() => Viewport::PoseReach,
            Tab::Pose => Viewport::Pose,
            Tab::Analyze => Viewport::Analyze,
            Tab::Photo if self.camera_locked() => Viewport::PhotoLocked,
            Tab::Photo => Viewport::Photo,
        }
    }

    /// Five lines for the first launch: where the modes are, how to start,
    /// and where the rest is written down.
    fn welcome_card(&mut self, ctx: &egui::Context) {
        if !self.welcome_open {
            return;
        }
        let mut done = false;
        egui::Window::new("Getting started")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .default_width(380.0)
            .show(ctx, |ui| {
                for (head, line) in WELCOME {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(*head).size(theme::text::BODY).color(theme::INK));
                        ui.label(RichText::new(*line).size(theme::text::BODY).color(MUTED));
                    });
                    ui.add_space(theme::space::XS);
                }
                ui.add_space(theme::space::SM);
                ui.horizontal(|ui| {
                    done = ui.button("Got it").clicked();
                    if ui.button("Keyboard and mouse…").clicked() {
                        self.help_open = true;
                        done = true;
                    }
                });
                ui.label(RichText::new("Help, Getting started shows this again.").size(theme::text::LABEL).color(MUTED));
            });
        if done || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.welcome_open = false;
            self.settings.general.seen_welcome = true;
        }
    }

    /// What the mouse and the keys do, everywhere.
    fn help_window(&mut self, ctx: &egui::Context) {
        if !self.help_open {
            return;
        }
        // Esc closes it, as it does a menu.
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.help_open = false;
            return;
        }
        let mut open = true;
        egui::Window::new("Keyboard and mouse")
            .open(&mut open)
            .default_width(560.0)
            .collapsible(false)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().max_height(520.0).show(ui, ui::help::reference);
            });
        self.help_open = open;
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
        pick::pick_exact_where(
            self.workspace.model(),
            |p| self.catalog.size(p).extent(),
            |p| Some(self.catalog.mesh(p)),
            ray,
            // Only what is actually on screen. This also settles an older
            // oddity: a ghosted future-step part used to be clickable.
            |inst| matches!(self.shown(inst), Shown::Solid),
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

    /// Select everything whose box shows inside a screen rectangle.
    ///
    /// **Touch, not contain.** A box that only takes what it swallows whole
    /// is unusable on a model: you would have to drag past the far side of
    /// every brick you meant to catch. Every CAD tool worth using selects what
    /// the box touches, and the tool for "not that one behind it" is Hide.
    ///
    /// Cost is eight point transforms per instance, once, on release — the
    /// same work the pick's cheap reject already does per ray.
    fn select_in_rect(
        &mut self,
        box_on_screen: egui::Rect,
        viewport: egui::Rect,
        aspect: f32,
        mode: SelectMode,
    ) {
        // A click that wobbled is a click, not a box.
        if box_on_screen.width() < 3.0 && box_on_screen.height() < 3.0 {
            return;
        }
        let view_proj = self.camera.view_projection(aspect);
        let mut caught: Vec<PartInstanceId> = Vec::new();
        for inst in self.workspace.model().iter() {
            if !matches!(self.shown(inst), Shown::Solid) {
                continue;
            }
            let b = inst.aabb(self.catalog.size(inst.part).extent());
            let (lo, hi) = (Vec3::from(b.min), Vec3::from(b.max));
            let (mut min, mut max) =
                (egui::pos2(f32::INFINITY, f32::INFINITY), egui::pos2(f32::NEG_INFINITY, f32::NEG_INFINITY));
            let mut visible = false;
            for i in 0..8 {
                let corner = Vec3::new(
                    if i & 1 == 0 { lo.x } else { hi.x },
                    if i & 2 == 0 { lo.y } else { hi.y },
                    if i & 4 == 0 { lo.z } else { hi.z },
                );
                let clip = view_proj * corner.extend(1.0);
                // Behind the camera the projection turns inside out, and a
                // corner at your back would land inside the rectangle.
                if clip.w <= 0.0 {
                    continue;
                }
                visible = true;
                let ndc = clip.truncate() / clip.w;
                let p = egui::pos2(
                    viewport.left() + (ndc.x * 0.5 + 0.5) * viewport.width(),
                    viewport.top() + (0.5 - ndc.y * 0.5) * viewport.height(),
                );
                min = egui::pos2(min.x.min(p.x), min.y.min(p.y));
                max = egui::pos2(max.x.max(p.x), max.y.max(p.y));
            }
            if visible && box_on_screen.intersects(egui::Rect::from_min_max(min, max)) {
                caught.push(inst.id);
            }
        }
        if mode == SelectMode::Replace {
            self.selection.clear();
        }
        self.selection.extend(caught.iter().copied());
        self.status = match self.selection.len() {
            0 => "Nothing in the box.".into(),
            n => format!("{n} parts selected."),
        };
    }

    fn handle_input(
        &mut self,
        ui: &mut egui::Ui,
        response: &egui::Response,
        rect: egui::Rect,
        aspect: f32,
    ) {
        let (shift, alt, scroll) =
            ui.input(|i| (i.modifiers.shift, i.modifiers.alt, i.smooth_scroll_delta.y));
        let mode = if shift { SelectMode::Toggle } else { SelectMode::Replace };
        self.fine_drag = alt;

        // The gizmo gets first refusal on the primary drag, then the marquee,
        // then the camera. Everything below only runs if nothing above it
        // claimed the gesture.
        let ray_at = |app: &Self, pos: egui::Pos2| app.ray_at(pos, rect, app.camera.view_projection(aspect));
        if self.tab == Tab::Build && !self.selection.is_empty() {
            let pointer = response.hover_pos().or_else(|| response.interact_pointer_pos());
            if self.gizmo_drag.is_none() {
                self.gizmo_hover =
                    pointer.and_then(|p| self.gizmo_hit(&ray_at(self, p), rect.height()));
            }
            if self.gizmo_drag.is_none()
                && response.drag_started_by(egui::PointerButton::Primary)
                && let Some(p) = response.interact_pointer_pos()
                && let Some(handle) = self.gizmo_hit(&ray_at(self, p), rect.height())
            {
                let ray = ray_at(self, p);
                self.gizmo_grab(handle, &ray);
            }
        }
        if self.gizmo_drag.is_some() {
            if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.gizmo_cancel();
            } else if response.dragged_by(egui::PointerButton::Primary) {
                if let Some(p) = response.interact_pointer_pos() {
                    let ray = ray_at(self, p);
                    self.gizmo_drag_to(&ray);
                }
            } else {
                self.gizmo_release();
            }
            self.handle_keys(ui);
            return;
        }

        // An armed effector in POSE takes the primary drag from the camera.
        if self.tab == Tab::Pose && self.ik_input(response, rect, aspect) {
            self.handle_keys(ui);
            return;
        }

        // **The drag budget.** Three things want the primary button in BUILD
        // and there is one of it, so the order below is the whole answer:
        // dragging a box around parts is the commoner gesture and gets the
        // plain drag, and the camera moves to the secondary button. Everywhere
        // else — POSE, ANALYZE, PHOTO — nothing wants the primary drag, so it
        // stays on the camera and the habit is unbroken where it can be.
        let marquee_here =
            self.tab == Tab::Build && self.tool == Tool::Select && self.gizmo_hover.is_none();

        if marquee_here && response.drag_started_by(egui::PointerButton::Primary) {
            self.marquee = response.interact_pointer_pos().map(|p| (p, mode));
        }
        if self.marquee.is_some() && !response.dragged_by(egui::PointerButton::Primary) {
            let ended = self.marquee.take();
            if let (Some((from, mode)), Some(to)) =
                (ended, response.interact_pointer_pos().or(self.last_pointer))
            {
                self.select_in_rect(egui::Rect::from_two_pos(from, to), rect, aspect, mode);
            }
        }
        if let Some(pos) = response.interact_pointer_pos() {
            self.last_pointer = Some(pos);
        }

        // A locked camera is the composition variants are compared in.
        if self.camera_locked() && (response.dragged() || (response.hovered() && scroll.abs() > 0.0)) {
            self.status = "The camera is locked — untick Camera lock in Photo to move it.".into();
            self.handle_keys(ui);
            return;
        }
        if response.dragged_by(egui::PointerButton::Middle)
            || (shift && response.dragged_by(egui::PointerButton::Secondary))
        {
            let d = response.drag_delta();
            self.camera.pan(d.x, d.y, rect.height());
        } else if response.dragged_by(egui::PointerButton::Secondary)
            || (!marquee_here && response.dragged_by(egui::PointerButton::Primary))
        {
            let d = response.drag_delta();
            self.camera.orbit(d.x, d.y);
        }

        if response.hovered() && scroll.abs() > 0.0 {
            self.camera.zoom(scroll);
        }

        // POSE clicks too: picking a brick there picks its joint, and the
        // rig panel's "hold this part" and "mark" act on the selection. A
        // reference image being measured takes the click first.
        if matches!(self.tab, Tab::Build | Tab::Pose)
            && response.clicked()
            && let Some(pos) = response.interact_pointer_pos()
        {
            let ray = self.ray_at(pos, rect, self.camera.view_projection(aspect));
            if !self.reference_click(&ray) {
                self.act_at(pos, rect, aspect, mode);
            }
        }
        // PHOTO: with depth of field on, a click focuses where it lands.
        if self.tab.is_photo()
            && self.scene.dof.enabled
            && response.clicked()
            && let Some(pos) = response.interact_pointer_pos()
        {
            let ray = self.ray_at(pos, rect, self.camera.view_projection(aspect));
            if let Some(hit) = self.pick_at(&ray) {
                let at = ray.origin + ray.dir * hit.t;
                self.scene.dof.focus = self.camera.eye().distance(at);
                self.status = format!("Focused at {:.0} LDU.", self.scene.dof.focus);
            }
        }
        if matches!(self.tab, Tab::Build | Tab::Pose)
            && response.secondary_clicked()
            && let Some(pos) = response.interact_pointer_pos()
        {
            let ray = self.ray_at(pos, rect, self.camera.view_projection(aspect));
            let hit = self.pick_at(&ray).map(|h| h.id);
            self.select_for_context(hit);
        }
        if matches!(self.tab, Tab::Build | Tab::Pose) {
            response.context_menu(|ui| self.context_menu(ui));
        }

        self.handle_keys(ui);
    }

    fn act_at(&mut self, pos: egui::Pos2, rect: egui::Rect, aspect: f32, mode: SelectMode) {
        let view_proj = self.camera.view_projection(aspect);
        let ray = self.ray_at(pos, rect, view_proj);
        let hit = self.pick_at(&ray);

        if self.loading.is_some() {
            self.status = "Still reading the part library…".into();
            return;
        }
        // Nothing is placed from POSE: a part armed in BUILD waits there.
        let tool = if self.tab == Tab::Pose { Tool::Select } else { self.tool };
        match tool {
            Tool::Place => {
                let Some((p, snapped)) = self.placement_for(&ray) else {
                    self.status = "Nothing under the cursor to build on.".into();
                    return;
                };
                let orient = snapped.unwrap_or(self.active_orient);
                // Prevent refuses; Warn and Allow both place, and Warn says so.
                let policy = self.settings.build.collision;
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
                        self.selection.set_one(Some(id));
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
                match (mode, hit) {
                    // Shift on empty space keeps what is selected. Missing is
                    // not a decision to throw forty parts away.
                    (SelectMode::Toggle, None) => {}
                    (SelectMode::Toggle, Some(h)) => self.selection.toggle(h.id),
                    (SelectMode::Replace, hit) => self.selection.set_one(hit.map(|h| h.id)),
                }
                // In POSE, clicking a brick means "bend the nearest thing to
                // this" — hunting for the right row in a list of thirty is no
                // way to find a joint you are looking straight at.
                if self.tab == Tab::Pose
                    && let Some(id) = hit.and_then(|h| self.rig.joint_of_part(h.id))
                {
                    self.pose_draft.selected = Some(id);
                    self.refresh_highlight();
                }
                self.status = match self.selection.len() {
                    0 => "Nothing there.".into(),
                    1 => "Selected.".into(),
                    n => format!("{n} parts selected."),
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
        // Everything with a name is a `Command` and is run from the shortcut
        // table once a frame — see `command.rs`. What is left here are the
        // keys that act on the viewport itself.
        if self.palette.open {
            return;
        }
        let (pressed, modifiers) = ui.input(|i| {
            (
                [Key::R, Key::Escape, Key::ArrowLeft, Key::ArrowRight, Key::ArrowUp, Key::ArrowDown]
                    .into_iter()
                    .filter(|k| i.key_pressed(*k))
                    .collect::<Vec<_>>(),
                i.modifiers,
            )
        });

        // A preview waiting for an answer takes Enter and Esc first.
        if self.preview.is_some() {
            if ui.input(|i| i.key_pressed(Key::Enter)) {
                self.apply_preview();
                return;
            }
            if pressed.contains(&Key::Escape) {
                self.preview = None;
                self.status = "Cancelled.".into();
                return;
            }
        }
        for key in pressed {
            match key {
                Key::R if modifiers.command => {}
                Key::R => self.rotate(modifiers.shift),
                Key::Escape => {
                    // Whichever is in hand: the part being placed, then the
                    // selection. One key, in the order a builder expects.
                    if self.tool == Tool::Place {
                        self.tool = Tool::Select;
                        self.status = "Stopped placing.".into();
                    } else {
                        self.selection.clear();
                    }
                }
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
        let Some(inst) = self.selection.single().and_then(|id| self.workspace.model().get(id)).cloned()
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
        self.status = format!("Auto-rig — {}.", self.rig_summary());
    }

    /// Rebuild after a correction, keeping hold of the joint being worked on.
    ///
    /// Joints are numbered afresh every time, so the number cannot be kept —
    /// but the two parts can, and they are what a builder means by "this
    /// joint". Without this, correcting an axis empties the panel you were
    /// correcting it in.
    fn rebuild_rig_keeping_selection(&mut self) {
        // Every correction to the rig comes through here, and corrections are
        // saved with the document — so this is where the dirty flag hears
        // about them.
        self.touched();
        let parts = self.pose_draft.selected.and_then(|id| self.rig.joint(id)).map(|j| j.parts);
        self.rebuild_rig();
        if let Some(parts) = parts {
            let want = litor_build::rig::pair(parts.0, parts.1);
            self.pose_draft.selected = self
                .rig
                .joints
                .iter()
                .find(|j| litor_build::rig::pair(j.parts.0, j.parts.1) == want)
                .map(|j| j.id);
            self.refresh_highlight();
        }
    }

    /// What the rig came out as, for the status bar.
    fn rig_summary(&self) -> String {
        format!(
            "{} joints over {} pieces",
            self.rig.joints.len(),
            self.rig.segments.len()
        )
    }

    /// The same, without taking the status bar from whatever just loaded.
    fn rebuild_rig_quietly(&mut self) {
        // Corrections naming a part that has gone are dropped rather than
        // carried as ghosts: a project can be edited after the rig was tuned.
        let present: std::collections::HashSet<PartInstanceId> =
            self.workspace.model().iter().map(|i| i.id).collect();
        self.rig_edits.retain_parts(&present);
        let started = std::time::Instant::now();
        self.rig = self.workspace.rig_edited(&self.catalog, self.held_part, &self.rig_edits);
        self.diag.timings.record("auto rig", started.elapsed());
        self.rig_at = self.workspace.revision();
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
        self.pose_preview = None;
        self.posed = litor_build::rig::pose_transforms(self.workspace.model(), &self.rig, &self.pose);
        self.uploaded = None;
    }

    fn pose_action(&mut self, action: ui::pose::PoseAction) {
        use ui::pose::PoseAction;
        if let Some((label, key)) = Self::pose_undo_label(&action) {
            self.side_edit(label, key);
        }
        match action {
            PoseAction::Rebuild => self.rebuild_rig(),
            PoseAction::HoldSelected => {
                self.held_part = self.selection.single();
                self.rig_edits.root = self.held_part;
                self.touched();
                self.rebuild_rig();
            }
            PoseAction::ReleaseHold => {
                self.held_part = None;
                self.rig_edits.root = None;
                self.touched();
                self.rebuild_rig();
            }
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
                // Kept against the parts as well as applied, so a rebuild —
                // or a reload — does not hand the joint back its default.
                if let Some(j) = self.rig.joint(joint).copied() {
                    self.rig_edits.tune(j.parts.0, j.parts.1).limits = Some(limits);
                }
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
                    self.touched();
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
                    self.touched();
                    self.status = format!("Deleted pose '{}'.", gone.name);
                }
            }
            PoseAction::MarkPart => {
                self.pose_draft.marked = self.selection.single();
                self.status = match self.selection.single().and_then(|id| self.workspace.model().get(id)) {
                    Some(inst) => format!("Marked {}.", self.catalog.designation(inst.part)),
                    None => "Nothing selected.".into(),
                };
            }
            PoseAction::ClearMark => {
                self.pose_draft.marked = None;
                self.status = "Mark cleared.".into();
            }
            PoseAction::Cut(port) => {
                if let (Some(a), Some(b)) = (self.pose_draft.marked, self.selection.single())
                    && a != b
                {
                    self.rig_edits.cut(a, b, port);
                    self.pose_draft.marked = None;
                    self.rebuild_rig();
                    self.status =
                        format!("Cut a {} joint — {}.", port.label(), self.rig_summary());
                }
            }
            PoseAction::Bond => {
                if let (Some(a), Some(b)) = (self.pose_draft.marked, self.selection.single())
                    && a != b
                {
                    self.rig_edits.bond(a, b);
                    self.pose_draft.marked = None;
                    self.rebuild_rig();
                    self.status = format!("Held together — {}.", self.rig_summary());
                }
            }
            PoseAction::Weld(joint) => {
                if let Some(j) = self.rig.joint(joint).copied() {
                    self.rig_edits.weld(j.parts.0, j.parts.1);
                    self.rebuild_rig();
                    self.status = format!("Joint welded shut — {}.", self.rig_summary());
                }
            }
            PoseAction::SetPort(joint, port) => {
                if let Some(j) = self.rig.joint(joint).copied() {
                    self.rig_edits.tune(j.parts.0, j.parts.1).port = Some(port);
                    // The kind decides how far it turns, so a limit left over
                    // from the old kind would be a number from somewhere else.
                    self.rig_edits.tune(j.parts.0, j.parts.1).limits = None;
                    self.rebuild_rig_keeping_selection();
                }
            }
            PoseAction::SetPivot(joint, pivot) => {
                if let Some(j) = self.rig.joint(joint).copied() {
                    self.rig_edits.tune(j.parts.0, j.parts.1).pivot = Some(pivot);
                }
                if let Some(j) = self.rig.joints.iter_mut().find(|j| j.id == joint) {
                    j.pivot = pivot;
                }
                self.refresh_pose();
            }
            PoseAction::SetAxis(joint, axis) => {
                if let Some(j) = self.rig.joint(joint).copied() {
                    self.rig_edits.tune(j.parts.0, j.parts.1).axis = Some(axis);
                }
                if let Some(j) = self.rig.joints.iter_mut().find(|j| j.id == joint) {
                    j.axis = axis;
                }
                self.refresh_pose();
            }
            PoseAction::Forget(joint) => {
                if let Some(j) = self.rig.joint(joint).copied() {
                    self.rig_edits.forget(j.parts.0, j.parts.1);
                    self.rebuild_rig_keeping_selection();
                    self.status = format!("Back to what auto-rigging found — {}.", self.rig_summary());
                }
            }
            PoseAction::ForgetAll => {
                self.rig_edits = litor_build::rig::RigEdits::default();
                self.pose_draft.marked = None;
                self.rebuild_rig();
            }
            PoseAction::WeldPair((a, b)) => {
                self.rig_edits.weld(a, b);
                self.rebuild_rig();
                self.status = format!("Welded — {}.", self.rig_summary());
            }
            PoseAction::CutPair((a, b), port) => {
                self.rig_edits.cut(a, b, port);
                self.rebuild_rig();
                self.status = format!("Cut a {} joint — {}.", port.label(), self.rig_summary());
            }
            PoseAction::SeatLoose => {
                let moved = self.workspace.seat_loose(&self.catalog);
                self.rebuild_rig();
                self.status = format!("Seated {moved} parts — {}.", self.rig_summary());
            }
            PoseAction::ResetAll => {
                self.pose.clear();
                self.refresh_pose();
                self.status = "Pose cleared.".into();
            }
            PoseAction::RenamePose(_)
            | PoseAction::DuplicatePose(_)
            | PoseAction::SetPoseNote(_)
            | PoseAction::MirrorPose
            | PoseAction::SetLocked(..)
            | PoseAction::SetAxisLocked(..)
            | PoseAction::SetTwist(..)
            | PoseAction::MarkChecked(..)
            | PoseAction::AddEffector(_)
            | PoseAction::RemoveEffector(_)
            | PoseAction::SetChain(..)
            | PoseAction::TogglePin(_)
            | PoseAction::Plant(_)
            | PoseAction::Nudge(_)
            | PoseAction::ArmIk(_) => self.pose_action_p1(action),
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

    /// What a pose action is called in the undo history, and the key that
    /// folds a run of them into one entry (0 never folds). `None` for the
    /// actions that change nothing saved.
    fn pose_undo_label(action: &ui::pose::PoseAction) -> Option<(&'static str, u64)> {
        use ui::pose::PoseAction;
        let key = |j: &litor_build::rig::JointId| u64::from(j.0) + 1;
        Some(match action {
            PoseAction::Select(_) | PoseAction::MarkPart | PoseAction::ClearMark => return None,
            // Seating moves parts: that is a model edit and undoes as one.
            PoseAction::SeatLoose => return None,
            PoseAction::Rebuild => ("auto rig", 0),
            PoseAction::HoldSelected | PoseAction::ReleaseHold => ("hold part", 0),
            PoseAction::Turn(j, _) => ("turn joint", key(j)),
            PoseAction::ResetJoint(_) => ("straighten joint", 0),
            PoseAction::SetLimits(j, _) => ("set limits", key(j)),
            PoseAction::SetPivot(j, _) => ("move pivot", key(j)),
            PoseAction::SetAxis(j, _) => ("set axis", key(j)),
            PoseAction::Cut(_) | PoseAction::CutPair(..) => ("cut joint", 0),
            PoseAction::Bond => ("hold together", 0),
            PoseAction::Weld(_) | PoseAction::WeldPair(_) => ("weld joint", 0),
            PoseAction::SetPort(..) => ("change joint type", 0),
            PoseAction::Forget(_) | PoseAction::ForgetAll => ("forget corrections", 0),
            PoseAction::ResetAll => ("clear pose", 0),
            PoseAction::Bake => ("bake pose", 0),
            PoseAction::SavePose => ("save pose", 0),
            PoseAction::LoadPose(_) => ("load pose", 0),
            PoseAction::DeletePose(_) => ("delete pose", 0),
            PoseAction::RenamePose(_) => ("rename pose", 0),
            PoseAction::DuplicatePose(_) => ("duplicate pose", 0),
            PoseAction::SetPoseNote(_) => ("pose note", 0),
            PoseAction::MirrorPose => ("mirror pose", 0),
            PoseAction::SetLocked(..) => ("lock joint", 0),
            PoseAction::SetAxisLocked(..) => ("hold axis", 0),
            PoseAction::SetTwist(j, _) => ("set twist", key(j)),
            PoseAction::MarkChecked(..) => ("check joint", 0),
            PoseAction::ArmIk(_) => return None,
            PoseAction::AddEffector(_) | PoseAction::RemoveEffector(_) => ("effector", 0),
            PoseAction::SetChain(i, _) => ("chain length", *i as u64 + 1),
            PoseAction::TogglePin(_) => ("pin effector", 0),
            PoseAction::Plant(_) => ("plant on ground", 0),
            PoseAction::Nudge(_) => ("move effector", 0),
        })
    }

    /// Focus or isolate an assembly.
    fn submodel_action(&mut self, action: ui::build::SubmodelAction) {
        match action {
            ui::build::SubmodelAction::Isolate(on) => self.isolate_submodel = on,
            ui::build::SubmodelAction::New => {
                let name = match self.build_draft.submodel_name.trim() {
                    "" => format!("Assembly {}", self.workspace.model().submodels().len()),
                    typed => typed.to_owned(),
                };
                // Nested under whatever is in focus, which is what "new
                // assembly" means while you are working inside one.
                let id = self.workspace.add_submodel(&name, self.active_submodel);
                self.build_draft.submodel_name.clear();
                self.focus_submodel(Some(id));
                self.status = format!("Made '{name}'. New parts go into it.");
            }
            ui::build::SubmodelAction::Rename => {
                let name = self.build_draft.submodel_name.trim().to_owned();
                if let Some(id) = self.active_submodel
                    && !name.is_empty()
                    && self.workspace.rename_submodel(id, &name)
                {
                    self.build_draft.submodel_name.clear();
                    self.status = format!("Renamed to '{name}'.");
                }
            }
            ui::build::SubmodelAction::MoveSelection => {
                let Some(id) = self.active_submodel else { return };
                let ids: Vec<PartInstanceId> = self.selection.iter().collect();
                let moved = self.workspace.set_part_submodel(&ids, id);
                self.rebuild_rig_quietly();
                self.status = format!("Moved {moved} part(s) into the assembly.");
            }
            ui::build::SubmodelAction::DuplicateLinked => {
                let Some(id) = self.active_submodel else { return };
                // Beside the original, one stud clear of it along X.
                let model = self.workspace.model();
                let span = model
                    .iter()
                    .filter(|i| model.submodel_contains(id, i.submodel))
                    .map(|i| i.aabb(self.catalog.size(i.part).extent()))
                    .map(|b| b.max[0] - b.min[0])
                    .fold(0.0f32, f32::max);
                let offset = Vec3::new((span / LDU_PER_STUD).ceil() * LDU_PER_STUD + LDU_PER_STUD, 0.0, 0.0);
                match self.workspace.duplicate_linked(&self.catalog, id, offset) {
                    Ok(copy) => {
                        self.focus_submodel(Some(copy));
                        self.status = "Linked copy made — an edit to either is made to both.".into();
                    }
                    Err(e) => self.status = format!("Blocked — {e}"),
                }
            }
            ui::build::SubmodelAction::Release => {
                if let Some(id) = self.active_submodel
                    && self.workspace.release_instance(&self.catalog, id)
                {
                    self.status = "Released — this assembly no longer follows the others.".into();
                }
            }
            ui::build::SubmodelAction::SelectInstance => {
                let Some(id) = self.active_submodel else { return };
                let model = self.workspace.model();
                let ids: Vec<PartInstanceId> =
                    model.iter().filter(|i| model.submodel_contains(id, i.submodel)).map(|i| i.id).collect();
                self.selection.clear();
                self.selection.extend(ids.iter().copied());
                self.status = format!("{} parts selected.", ids.len());
            }
            ui::build::SubmodelAction::Focus(id) => {
                // Clicking the assembly already in focus lets it go, so there
                // is always a way back to the whole model.
                if self.active_submodel == Some(id) {
                    self.focus_submodel(None);
                    self.frame_model();
                    self.status = "Showing the whole model.".into();
                    return;
                }
                self.focus_submodel(Some(id));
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

    /// Work inside an assembly, or stop.
    ///
    /// Focus is not only a way of looking: **parts placed while an assembly is
    /// in focus join it.** Without that, building into an assembly was
    /// impossible — every new part landed in the model itself and had to be
    /// moved afterwards, if you noticed.
    fn focus_submodel(&mut self, id: Option<litor_model::SubmodelId>) {
        self.active_submodel = id;
        self.workspace.set_building_into(id);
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
            self.selection.revision(),
            self.hover,
            self.current_step,
            self.step_view,
            self.active_submodel,
            self.isolate_submodel,
            // Only in POSE: the highlight is about the rig, and it would be
            // noise over a model somebody is building.
            (self.tab == Tab::Pose).then_some(self.pose_draft.selected).flatten(),
            self.pose.turned() as u64,
            (self.tab == Tab::Pose && self.pose_draft.show_bodies) || (self.tab == Tab::Analyze && self.heatmap),
        );
        if self.uploaded_tab != Some(self.tab) {
            self.uploaded_tab = Some(self.tab);
            self.uploaded = None;
        }
        if self.uploaded != Some(key) {
            self.uploaded = Some(key);
            // A drag bumps the revision every frame, and analysis is O(model).
            // Keeping the previous numbers for the length of a gesture and
            // refreshing once on release is the difference between a drag that
            // follows the cursor and one that stutters on a large model.
            let dragging = self.gizmo_drag.is_some();
            // **The model as the pose makes it look, made once.** The
            // viewport used to apply the pose per instance while ANALYZE and
            // PHOTO read the parts where the file put them, so raising an arm
            // moved the picture and moved neither the centre of mass nor the
            // photograph. One posed model, shared by what is drawn and what is
            // measured, is what keeps them from disagreeing again.
            let shown = litor_build::posed::posed_model(self.workspace.model(), &self.posed);
            // Reviewing step 8 means asking what the model weighs and whether
            // it stands *at* step 8, not when it is finished.
            let through = (self.step_view != StepView::Whole).then_some(self.current_step);
            let view = litor_build::posed::View::of_posed(
                &self.catalog,
                &shown,
                self.posed.keys().copied().collect(),
                through,
            );
            if !dragging {
                let joined = self.joined_links();
                let started = std::time::Instant::now();
                self.analysis =
                    self.workspace.analyze_posed_with(&self.catalog, &view, &joined);
                // Weight by body, from the same posed model.
                self.bodies = litor_build::stability::bodies(&view.model, &self.rig, &self.catalog);
                self.diag.timings.record("analysis", started.elapsed());
            }

            let mut bounds: Option<litor_model::Aabb> = None;
            let mut grouped: HashMap<PartId, Vec<Instance>> = HashMap::new();
            self.future.clear();
            // Each body's share of the heaviest body's weight, for the
            // heatmap: the heaviest is hottest.
            let heaviest = self.bodies.first().map_or(1.0, |b| b.mass_g.max(1e-3));
            let heat: HashMap<Option<litor_build::rig::SegmentId>, f32> =
                self.bodies.iter().map(|b| (b.segment, b.mass_g / heaviest)).collect();
            for inst in shown.iter() {
                let extent = self.catalog.size(inst.part).extent();
                // One rule, shared with the cursor and the marquee. See
                // [`LitorApp::shown`].
                match self.shown(inst) {
                    Shown::Gone => continue,
                    Shown::Ghost => {
                        let mut color = self.catalog.color(inst.color).linear();
                        color[3] = self.settings.viewport.future_opacity;
                        self.future
                            .push((inst.part, Instance::new(inst.model_matrix(extent), color, 0)));
                        continue;
                    }
                    Shown::Solid => {}
                }

                let b = inst.aabb(extent);
                bounds = Some(bounds.map_or(b, |acc: litor_model::Aabb| acc.union(b)));
                let mut flags = 0;
                if self.selection.contains(inst.id) && self.settings.viewport.highlight_selected {
                    flags |= FLAG_SELECTED;
                } else if Some(inst.id) == self.hover && self.settings.viewport.highlight_hovered {
                    flags |= FLAG_HOVERED;
                } else if self.step_view != StepView::Whole
                    && self.settings.steps.highlight_new
                    && inst.step == self.current_step
                    && self.tab == Tab::Build
                {
                    // What this step adds.
                    flags |= litor_render::FLAG_NEW;
                } else if self.posing.contains(&inst.id) {
                    // What this joint moves. A joint is a place, not a part,
                    // and the only way to see which one you have hold of is to
                    // light up what it carries.
                    flags |= FLAG_SELECTED;
                }
                // In POSE a builder is looking at the rig, not at the model:
                // which piece a part belongs to is the thing being judged,
                // and the model's own colours say nothing about it.
                let color = if key.9 && self.tab == Tab::Analyze {
                    heat_color(heat.get(&self.rig.segment_of(inst.id)).copied().unwrap_or(0.0))
                } else if key.9 {
                    piece_color(self.rig.segment_of(inst.id))
                } else {
                    self.catalog.color(inst.color).linear()
                };
                grouped
                    .entry(inst.part)
                    .or_default()
                    .push(Instance::new(inst.model_matrix(extent), color, flags));
            }
            // PHOTO draws the stage: every instance, posed and coloured its
            // own way. Everything above — the analysis above all — is about
            // the one model, and stays so.
            if self.tab.is_photo() {
                let (staged, staged_bounds) = self.photo_instances(&self.stage);
                grouped = staged;
                bounds = staged_bounds;
            }
            let started = std::time::Instant::now();
            self.renderer
                .set_instances(&self.device, &self.queue, &self.catalog, &grouped);
            self.diag.timings.record("upload to GPU", started.elapsed());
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
        ghosts.extend(self.preview_ghosts());
        self.renderer
            .set_ghosts(&self.device, &self.queue, &self.catalog, &ghosts);

        if self.settings.viewport.show_collisions {
            self.refresh_inspection();
        }
        let mut lines = self.overlay_lines(placement);
        lines.extend(self.ik_lines());
        lines.extend(self.reference_lines());
        lines.extend(self.body_lines());
        self.place_references();
        if self.settings.viewport.show_collisions {
            lines.extend(self.collision_lines());
        }
        self.renderer.set_overlay(&self.device, &self.queue, &lines);
    }

    fn overlay_lines(&self, placement: Option<litor_build::Placement>) -> Vec<LineVertex> {
        let mut lines = Vec::new();

        // Parts no library here has, where they belong. A part that is
        // simply dropped leaves a hole, and a hole among dark parts reads as
        // a part that failed to render — which is what it was taken for. A
        // marker says *nothing is here, and something should be*.
        for missing in &self.missing_parts {
            let c = [0.95, 0.25, 0.35, 0.95];
            let r = 10.0;
            // A cube of edges, not a cross: a cross is already what a joint
            // pivot looks like.
            for axis in 0..3 {
                for a in [-r, r] {
                    for b in [-r, r] {
                        let (mut from, mut to) = (Vec3::ZERO, Vec3::ZERO);
                        from[axis] = -r;
                        to[axis] = r;
                        let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
                        from[u] = a;
                        to[u] = a;
                        from[v] = b;
                        to[v] = b;
                        lines.push(LineVertex::new(missing.at + from, c));
                        lines.push(LineVertex::new(missing.at + to, c));
                    }
                }
            }
        }

        // Every relation the rig weighed, where the two parts meet, in the
        // colour of its verdict. The dense places — a torso — are where a
        // wrong one hides, and this is how it is found.
        if self.tab == Tab::Pose && self.pose_draft.show_links {
            for link in &self.rig.links {
                let [r, g, b] = ui::pose::link_color(link.verdict);
                let c = [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, 0.9];
                let size = if link.verdict == litor_build::rig::LinkVerdict::Rigid { 1.5 } else { 3.0 };
                for axis in [Vec3::X, Vec3::Y, Vec3::Z] {
                    lines.push(LineVertex::new(link.at - axis * size, c));
                    lines.push(LineVertex::new(link.at + axis * size, c));
                }
            }
        }

        // The connectors themselves. The rig shows what *joined*; this shows
        // what there was to join with, which is the only way to see why two
        // parts that plainly touch were not connected.
        if self.tab == Tab::Pose && self.pose_draft.show_connectors {
            for (_, socket) in self.workspace.sockets().iter() {
                // Male protrudes, female receives — drawn in different
                // colours because "there is a stud here" and "there is a hole
                // here" are different facts.
                let c = if socket.kind.is_male() {
                    [0.45, 0.85, 1.0, 0.75]
                } else {
                    [1.0, 0.6, 0.35, 0.6]
                };
                lines.push(LineVertex::new(socket.pos, c));
                lines.push(LineVertex::new(socket.pos + socket.axis * 5.0, c));
            }
        }
        if self.tab == Tab::Pose && self.pose_draft.show_candidates {
            for mate in litor_build::connect::mates(self.workspace.sockets()) {
                if mate.verdict == litor_build::connect::Verdict::Confirmed {
                    continue;
                }
                // Red for near misses: close enough to be a candidate and
                // refused, which is the interesting kind of nothing.
                let c = [1.0, 0.3, 0.3, 0.55];
                lines.push(LineVertex::new(mate.male_pos, c));
                lines.push(LineVertex::new(mate.pos, c));
            }
        }

        // Every joint at once: where the model can bend, all of it, without
        // clicking through a list of seventy. Faint, so the selected one
        // still reads as the selected one.
        if self.tab == Tab::Pose && self.pose_draft.show_joints {
            for joint in &self.rig.joints {
                let c = [0.95, 0.70, 0.25, 0.55];
                for axis in [Vec3::X, Vec3::Y, Vec3::Z] {
                    lines.push(LineVertex::new(joint.pivot - axis * 4.0, c));
                    lines.push(LineVertex::new(joint.pivot + axis * 4.0, c));
                }
                if !joint.is_ball() {
                    let arm = joint.axis.normalize_or(Vec3::Y) * 16.0;
                    let faint = [c[0], c[1], c[2], 0.30];
                    lines.push(LineVertex::new(joint.pivot - arm, faint));
                    lines.push(LineVertex::new(joint.pivot + arm, faint));
                }
            }
        }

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
            if joint.is_ball() {
                // The frame the three controls are measured in, sitting on the
                // joint: the plate it is bolted to, drawn where it is. Tilt,
                // Swing and Twist in that order, so which slider does what can
                // be seen instead of discovered by dragging.
                let (across, up) = joint.swing_axes();
                let twist = joint.axis.normalize_or(Vec3::Y);
                for (axis, colour) in [
                    (across, [1.0, 0.35, 0.35, 0.9]),
                    (up, [0.4, 0.9, 0.45, 0.9]),
                    (twist, [0.45, 0.6, 1.0, 0.9]),
                ] {
                    lines.push(LineVertex::new(pivot, colour));
                    lines.push(LineVertex::new(pivot + axis * 26.0, colour));
                }
            } else {
                // A hinge has one axis and it is the whole story.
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
    /// How a part shows, all in one place.
    ///
    /// Three things wanted to decide this and they were deciding it in
    /// different places: the renderer inline in `sync_gpu`, the cursor not at
    /// all, and the marquee not yet. Where they disagree, a builder clicks a
    /// part that is not there.
    ///
    /// The order matters and each step of it is a judgement:
    ///
    /// 1. **Hidden beats ghosted.** A part is hidden so a builder can reach
    ///    past it; leaving it faded leaves it in the way of the cursor, which
    ///    is the one thing hiding was for.
    /// 2. A step that has not been reached is ghosted or gone, as the setting
    ///    says.
    /// 3. Outside the assembly being worked on, faded — not hidden, because
    ///    the context is what makes a wing recognisable as a wing.
    fn shown(&self, inst: &litor_model::PartInstance) -> Shown {
        if inst.hidden {
            return Shown::Gone;
        }
        if self.step_view != StepView::Whole {
            let current = self.workspace.model().step_index(self.current_step).unwrap_or(0);
            if self.workspace.model().part_step_index(inst).unwrap_or(0) > current {
                return match self.settings.steps.future {
                    crate::settings::FutureSteps::Ghost => Shown::Ghost,
                    crate::settings::FutureSteps::Hidden => Shown::Gone,
                };
            }
        }
        if let Some(active) = self.active_submodel
            && self.isolate_submodel
            && !self.workspace.model().submodel_contains(active, inst.submodel)
        {
            return Shown::Ghost;
        }
        Shown::Solid
    }

    /// The box around everything selected, or nothing when nothing is.
    ///
    /// The union, so the gizmo on twenty parts sits in the middle of the
    /// twenty rather than on whichever one happened to be picked last.
    fn selection_bounds(&self) -> Option<litor_model::Aabb> {
        let model = self.workspace.model();
        self.selection
            .iter()
            .filter_map(|id| model.get(id))
            .map(|inst| inst.aabb(self.catalog.size(inst.part).extent()))
            .reduce(|acc, b| acc.union(b))
    }

    /// Where the gizmo is and how big, worked out **once**.
    ///
    /// Drawing and grabbing read the same numbers from here. Two copies of
    /// this arithmetic is how a gizmo comes to be grabbable somewhere other
    /// than where it is drawn, which is a bug nobody can describe and
    /// everybody feels.
    fn gizmo(&self) -> Option<Gizmo> {
        let aabb = self.selection_bounds()?;
        let centre = (Vec3::from(aabb.min) + Vec3::from(aabb.max)) * 0.5;
        let reach = (Vec3::from(aabb.max) - Vec3::from(aabb.min)).max_element() * 0.5 + 26.0;
        Some(Gizmo { centre, reach, radius: reach * 0.72 })
    }

    /// Which handle a ray is close enough to grab, if any.
    ///
    /// **The tolerance is in pixels, not LDU.** A fixed distance in model
    /// units is ungrabbable zoomed out and grabs everything zoomed in;
    /// `pixels_per_ldu` already exists for choosing level of detail, and
    /// inverting it turns "eight pixels" into however many LDU that is here.
    ///
    /// Axes are tested before the ring because the ring passes close to where
    /// the axes start, and dragging an axis is the commoner gesture.
    fn gizmo_hit(&self, ray: &pick::Ray, viewport_height: f32) -> Option<Handle> {
        let g = self.gizmo()?;
        let tolerance = 8.0 / self.camera.pixels_per_ldu(viewport_height).max(1e-6);

        for (index, axis) in [Vec3::X, Vec3::Y, Vec3::Z].into_iter().enumerate() {
            if ray_to_segment(ray, g.centre, g.centre + axis * g.reach) < tolerance {
                return Some(Handle::Axis(index));
            }
        }

        // The ring lies in the plane y = centre.y. Looking almost along that
        // plane, the intersection runs off to the horizon and the ring would
        // "grab" halfway across the model, so refuse rather than misbehave.
        let to_eye = (self.camera.eye() - g.centre).normalize_or(Vec3::Y);
        if to_eye.y.abs() > 0.17 {
            let hit = plane_hit(ray, g.centre, Vec3::Y)?;
            let flat = Vec3::new(hit.x - g.centre.x, 0.0, hit.z - g.centre.z);
            if (flat.length() - g.radius).abs() < tolerance {
                return Some(Handle::Ring);
            }
        }
        None
    }

    fn gizmo_lines(&self) -> Vec<LineVertex> {
        let Some(Gizmo { centre, reach, radius }) = self.gizmo() else {
            return Vec::new();
        };
        // The handle under the cursor, or the one being dragged, brightens.
        // Without that nobody discovers the arrows can be grabbed at all.
        let lit = self.gizmo_drag.as_ref().map(|d| d.handle).or(self.gizmo_hover);
        let bright = |on: bool, mut c: [f32; 4]| {
            if on {
                c[3] = 1.0;
            }
            c
        };

        let mut lines = Vec::new();
        let axes = [
            (Vec3::X, [0.95, 0.35, 0.35, 0.9]),
            (Vec3::Y, [0.45, 0.90, 0.50, 0.9]),
            (Vec3::Z, [0.40, 0.60, 0.95, 0.9]),
        ];
        for (index, (axis, color)) in axes.into_iter().enumerate() {
            let color = bright(lit == Some(Handle::Axis(index)), color);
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
        let ring = bright(lit == Some(Handle::Ring), [0.85, 0.80, 0.45, 0.55]);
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
            self.guard(Pending::Import(path));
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
        self.missing_parts = report.missing_at.clone();
        self.undo_log.clear(&self.workspace);

        self.selection.clear();
        self.hover = None;
        self.current_step = self.workspace.model().last_step();
        self.step_name_for = None;
        self.step_view = StepView::Whole;
        self.active_submodel = None;
        // An imported model is not a project file yet, so Save has to ask.
        self.document = None;
        self.stage = litor_photo::stage::Stage::default();
        self.references = crate::reference::References::default();
        self.reload_references();
        self.poses = litor_build::rig::PoseLibrary::default();
        self.held_part = None;
        self.rig_edits = litor_build::rig::RigEdits::default();
        self.rebuild_rig_quietly();
        self.frame_model();
        // An import *is* the document now, and nothing in it is unsaved work
        // the builder did here.
        self.mark_saved();
        self.begin_session();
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
            .set_directory(
                self.document
                    .as_ref()
                    .and_then(|p| p.parent().map(std::path::Path::to_path_buf))
                    .unwrap_or_else(|| self.settings.general.resolved_directory()),
            )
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
        let json = self.document_json_named(&name);
        // Never `fs::write` over somebody's project: it truncates first, and a
        // crash inside that window takes the model with it. See
        // [`crate::storage::write_atomic`].
        self.status = match crate::storage::write_atomic(path, json.as_bytes()) {
            Ok(()) => {
                self.document = Some(path.to_path_buf());
                self.saved_revision = self.workspace.revision() + self.side_revision;
                self.autosaved_revision = self.saved_revision;
                crate::storage::clear_recovery();
                self.record_revision(path, &json);
                self.reload_log();
                format!("Saved to {} (revision {})", path.display(), self.doc_revision_saved)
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
        self.guard(Pending::Open(path));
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
        self.load_json(&text, Some(path.to_path_buf()));
    }

    /// Open a project from its JSON, however it was obtained — a file, or the
    /// recovery snapshot.
    fn load_json(&mut self, text: &str, path: Option<std::path::PathBuf>) {
        match project::from_json_full(
            text,
            |d| self.catalog.find(d),
            |p| self.catalog.size(p).extent(),
        ) {
            Ok(loaded) => {
                let project::Loaded { model, name, poses, edits, scene, shots } = loaded;
                self.workspace.load_model(&self.catalog, model);
                self.undo_log.clear(&self.workspace);
                self.rig_edits = edits;
                // Hang the model from the part it was hung from last time.
                self.held_part = self.rig_edits.root;
                // A file from before version 8 has no scene, and the default
                // is what it meant.
                self.stage = scene
                    .as_ref()
                    .and_then(|v| v.get("stage").cloned())
                    .and_then(|v| serde_json::from_value(v).ok())
                    .unwrap_or_default();
                self.references = scene
                    .as_ref()
                    .and_then(|v| v.get("references").cloned())
                    .and_then(|v| serde_json::from_value(v).ok())
                    .unwrap_or_default();
                self.reload_references();
                let hdri = scene.as_ref().and_then(|v| v.get("hdri_path")).and_then(|v| v.as_str()).map(str::to_owned);
                self.set_hdri(hdri);
                self.scene = scene
                    .and_then(|v| serde_json::from_value(v).ok())
                    .unwrap_or_default();
                self.camera.take_photo_camera(&self.scene.camera);
                self.camera_written = self.scene.camera;
                self.shots =
                    shots.into_iter().filter_map(|v| serde_json::from_value(v).ok()).collect();
                self.selection.clear();
                self.hover = None;
                self.current_step = self.workspace.model().last_step();
                self.step_name_for = None;
                self.step_view = StepView::Whole;
                self.active_submodel = None;
                self.document = path;
                self.rebuild_rig_quietly();
                self.poses = poses;
                self.frame_model();
                self.mark_saved();
                self.reload_log();
                self.last_written = Some(self.workspace.model().clone());
                self.begin_session();
                self.status = format!("Opened '{name}' ({} parts).", self.workspace.model().len());
            }
            Err(e) => self.status = format!("Open failed — {e}"),
        }
    }
}

impl LitorApp {
    /// Build's context panel: where things are found — parts to add, the
    /// model's structure and steps, a reference to build over.
    fn left_dock(&mut self, ui: &mut egui::Ui) {
        self.dock_title(ui, Tab::Build.title());
        Self::dock_section(ui, |ui| {
            ui::build::find_nav(ui, &mut self.build_draft.left_tab);
        });
        theme::hairline(ui);
        Self::dock_section(ui, |ui| self.left_dock_body(ui));
    }

    fn left_dock_body(&mut self, ui: &mut egui::Ui) {
        use ui::build::LeftTab;
        match self.build_draft.left_tab {
            LeftTab::Parts => self.parts_panel(ui),
            LeftTab::Favourites | LeftTab::Recent => self.palette_panel(ui, self.build_draft.left_tab),
            LeftTab::Structure => {
                let action = ui::build::submodels(
                    ui,
                    &self.chrome,
                    self.workspace.model(),
                    self.active_submodel,
                    self.isolate_submodel,
                    &mut self.build_draft.submodel_name,
                    !self.selection.is_empty(),
                );
                if let Some(action) = action {
                    self.submodel_action(action);
                }
            }
            LeftTab::Steps => self.steps_panel(ui),
            LeftTab::Reference => self.reference_panel(ui),
            LeftTab::Collection => {
                ui::section(ui, "my collection");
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

    /// POSE fills both docks: the rig on the left, one joint on the right.
    fn pose_dock(&mut self, ui: &mut egui::Ui, side: ui::pose::Side) {
        if side == ui::pose::Side::Left {
            self.dock_title(ui, Tab::Pose.title());
        } else {
            self.refresh_pose_thumbnail(ui.ctx());
        }
        let thumbs = self.pose_thumb_ids();
        let action = Self::dock_section(ui, |ui| {
            ui::pose::panel(
                ui,
                &self.chrome,
                &mut self.pose_draft,
                ui::pose::Scene {
                    rig: &self.rig,
                    pose: &self.pose,
                    library: &self.poses,
                    edits: &self.rig_edits,
                    selection: self.selection.single(),
                    seatable: self.workspace.seatings().len(),
                    missing: &self.missing_parts,
                    thumbs: &thumbs,
                    name_of: &|id| {
                        self.workspace.model().get(id).map_or_else(
                            || "?".to_owned(),
                            |inst| {
                                format!("{} #{}", self.catalog.designation(inst.part), id.0)
                            },
                        )
                    },
                },
                side,
            )
        });
        if let Some(action) = action {
            self.pose_action(action);
        }
        self.preview_hovered_pose();
    }

    /// ANALYZE's one dock: the numbers.
    fn analyze_dock(&mut self, ui: &mut egui::Ui) {
        let reports = self
            .pose_reports
            .as_ref()
            .filter(|(at, _)| *at == self.workspace.revision())
            .map(|(_, r)| r.clone());
        let mut heatmap = self.heatmap;
        let action = Self::dock_section(ui, |ui| {
            self.panel_header(ui, "analyze", ui::settings::Section::Analyze);
            ui::analyze::panel(
                ui,
                &self.chrome,
                &self.analysis,
                self.model_bounds.map(|(min, max)| (min.to_array(), max.to_array())),
                self.settings.analyze,
                &self.build_log,
                &self.bodies,
                reports.as_deref(),
                &mut heatmap,
            )
        });
        if heatmap != self.heatmap {
            self.heatmap = heatmap;
            self.uploaded = None;
        }
        match action {
            Some(ui::analyze::AnalyzeAction::OpenRevision(revision)) => self.ask_open_revision(revision),
            Some(ui::analyze::AnalyzeAction::ComparePoses) => self.compare_poses(),
            None => {}
        }
    }

    /// PHOTO's inspector.
    fn photo_dock(&mut self, ui: &mut egui::Ui) {
        let status = self.export_status.clone();
        let action = Self::dock_section(ui, |ui| {
            photo::inspector(
                ui,
                &self.chrome,
                &mut self.scene,
                &mut self.photo_draft,
                &status,
                &mut self.stage,
                &mut self.settings.photo,
            )
        });
        self.photo_action(action);
    }

    /// PHOTO's context panel: the shots and the stage.
    fn photo_context(&mut self, ui: &mut egui::Ui) {
        self.dock_title(ui, Tab::Photo.title());
        let poses: Vec<String> = self.poses.poses.iter().map(|p| p.name.clone()).collect();
        let progress = self.batch_progress();
        let action = Self::dock_section(ui, |ui| {
            photo::context(
                ui,
                &self.chrome,
                &mut self.photo_draft,
                &self.shots,
                &mut self.stage,
                &poses,
                &mut self.settings.photo,
                progress,
            )
        });
        self.photo_action(action);
    }

    /// Do what either Photo panel asked for.
    fn photo_action(&mut self, action: ui::photo::PanelAction) {
        if action.focus_subject
            && let Some((min, max)) = self.model_bounds
        {
            self.scene.dof.focus = self.camera.eye().distance((min + max) * 0.5);
        }
        match action.hdri {
            Some(ui::photo::HdriAction::Load) => self.pick_hdri(),
            Some(ui::photo::HdriAction::Clear) => {
                self.set_hdri(None);
                self.touched();
            }
            None => {}
        }
        match action.batch.clone() {
            Some(ui::photo::BatchAction::Start(shots)) => self.start_batch(shots),
            Some(ui::photo::BatchAction::Cancel) => self.cancel_batch(),
            None => {}
        }
        if let Some(stage) = action.stage {
            self.stage_action(stage);
        } else if action.stage_changed {
            self.stage_changed();
        }
        if let Some(preset) = action.apply_camera
            && !self.camera_locked()
        {
            self.apply_camera_preset(preset);
        }
        if action.export {
            self.take_photo();
        }
        if let Some(shot) = action.shot {
            self.shot_action(shot);
        }
    }

    /// Build's inspector: the selection's properties and nothing to browse.
    fn right_dock(&mut self, ui: &mut egui::Ui) {
        self.dock_title(ui, "inspector");
        let (moved, grew) = Self::dock_section(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("litor.inspector.scroll")
                .show(ui, |ui| self.inspector_panel(ui))
                .inner
        });
        if let Some(action) = moved {
            self.apply_transform(action);
        }
        if let Some(by) = grew {
            self.grow_selection(by);
        }
    }

    /// Photo's floating bar: frame everything, lock the camera, the guides.
    fn photo_toolbar(&mut self, ctx: &egui::Context, viewport: egui::Rect) {
        let mut frame = false;
        let mut lock_changed = false;
        egui::Area::new(egui::Id::unique("litor.floating.photo"))
            .pivot(egui::Align2::CENTER_TOP)
            .fixed_pos(viewport.center_top() + egui::vec2(0.0, theme::space::MD))
            .show(ctx, |ui| {
                egui::Frame::NONE
                    .fill(theme::PANEL)
                    .stroke(egui::Stroke::new(1.0, theme::HAIRLINE))
                    .corner_radius(theme::radius::CARD)
                    .inner_margin(egui::Margin::symmetric(theme::space::MD as i8, theme::space::XS as i8))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            frame = ui
                                .button("Frame all")
                                .on_hover_text("Turn the camera so every instance is in the picture")
                                .clicked();
                            lock_changed = ui
                                .checkbox(&mut self.stage.camera_locked, "Camera lock")
                                .on_hover_text("The camera stays put while poses and colours change")
                                .changed();
                            ui.checkbox(&mut self.scene.guides.thirds, "Guides")
                                .on_hover_text("Rule of thirds over the photograph");
                        });
                    });
            });
        if frame {
            self.stage_action(ui::photo::StageAction::Frame);
        }
        if lock_changed {
            self.stage_changed();
        }
    }

    /// The few actions that belong to what is happening in the viewport
    /// right now (UI_STRUCTURE §8): placing a part, or a selection. Nothing
    /// otherwise — the fixed strip of every tool above the viewport is gone.
    fn floating_toolbar(&mut self, ctx: &egui::Context, viewport: egui::Rect) {
        if self.tab == Tab::Photo {
            self.photo_toolbar(ctx, viewport);
            return;
        }
        let placing = self.tool == Tool::Place;
        if self.tab != Tab::Build || (!placing && self.selection.is_empty()) {
            return;
        }
        let mut pressed = None;
        let mut rotate = false;
        let mut stop = false;
        egui::Area::new(egui::Id::unique("litor.floating"))
            .pivot(egui::Align2::CENTER_TOP)
            .fixed_pos(viewport.center_top() + egui::vec2(0.0, theme::space::MD))
            .show(ctx, |ui| {
                egui::Frame::NONE
                    .fill(theme::PANEL)
                    .stroke(egui::Stroke::new(1.0, theme::HAIRLINE))
                    .corner_radius(theme::radius::CARD)
                    .inner_margin(egui::Margin::symmetric(theme::space::MD as i8, theme::space::XS as i8))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            if placing {
                                let name = &self.catalog.part(self.active_part).name;
                                ui.label(RichText::new(format!("Placing {name}")).color(theme::INK).size(theme::text::BODY));
                                ui.separator();
                                rotate = ui.button("Rotate").on_hover_text("R · Shift+R the other way").clicked();
                                ui.checkbox(&mut self.settings.build.snap, "Snap")
                                    .on_hover_text("Seat the part on connectors");
                                stop = ui.button("Stop").on_hover_text("Put the part down · Esc").clicked();
                            } else {
                                let n = self.selection.len();
                                ui.label(RichText::new(format!("{n} selected")).color(theme::INK).size(theme::text::BODY));
                                ui.separator();
                                rotate = ui.button("Rotate").on_hover_text("R · Shift+R the other way").clicked();
                                for command in [Command::Duplicate, Command::Hide] {
                                    if self.command_button(ui, command) {
                                        pressed = Some(command);
                                    }
                                }
                                ui.menu_button("More", |ui| {
                                    for command in [Command::Isolate, Command::Replace, Command::Delete] {
                                        if self.command_item(ui, command) {
                                            pressed = Some(command);
                                            ui.close();
                                        }
                                    }
                                    ui.separator();
                                    for axis in command::Axis::ALL {
                                        for command in [Command::MirrorCopy(axis), Command::MirrorInPlace(axis)] {
                                            if self.command_item(ui, command) {
                                                pressed = Some(command);
                                                ui.close();
                                            }
                                        }
                                    }
                                })
                                .response
                                .on_hover_text("Isolate, replace, delete, mirror");
                            }
                        });
                    });
            });
        if rotate {
            self.rotate(false);
        }
        if stop {
            self.tool = Tool::Select;
            self.status = "Stopped placing.".into();
        }
        if let Some(command) = pressed {
            self.run(command);
        }
    }
}

impl eframe::App for LitorApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        // The chrome's tint is a preference; keep the copy it draws with in
        // step with the stored one.
        self.chrome.show_state = self.settings.advanced.implementation_status;
        if self.take_catalog() {
            self.status = format!("{} parts.", thousands(self.catalog.len() as u64));
        }
        // Keep the clock running while the library is still being read, or
        // egui sleeps and the swap never happens.
        if self.loading.is_some() {
            ui.ctx().request_repaint();
        }
        // **The collision policy is a setting, so the workspace tracks it.**
        // It used to be pushed in from the three places that place parts,
        // which made it sticky: one placement under Allow and every later
        // nudge and rotate kept overlapping until something placed again
        // under Prevent.
        self.workspace
            .set_allow_overlap(self.settings.build.collision != crate::settings::Collision::Prevent);

        // Closing the window is the fifth door onto unsaved work, and the
        // only one that cannot be reached from a menu.
        if ui.ctx().input(|i| i.viewport().close_requested()) && !self.quitting {
            if self.is_dirty() {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.confirm = Some(Pending::Quit);
            } else {
                self.quitting = true;
            }
        }
        if self.quitting {
            // Leaving on purpose: nothing to recover.
            crate::storage::clear_recovery();
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
        }
        self.confirm_window(ui.ctx());
        self.recovery_window(ui.ctx());

        // The recovery copy, written while nothing else is happening.
        //
        // `request_repaint_after` is not optional here and is easy to miss:
        // egui sleeps when idle, and idle is exactly when an autosave should
        // run. Without it the timer only fires while something else is
        // already redrawing.
        let files = self.settings.files;
        if files.autosave {
            let interval = files.interval();
            let due = self.last_autosave.elapsed() >= interval;
            let changed = self.document_revision() != self.autosaved_revision;
            // Never mid-gesture: a snapshot taken halfway through a drag is a
            // picture of a model nobody meant to build.
            let idle = !ui.ctx().input(|i| i.pointer.any_down());
            if due && changed && self.is_dirty() && idle {
                self.autosave();
            }
            ui.ctx().request_repaint_after(interval);
        }

        // **The scene holds the camera; the orbit camera is the view over
        // it.** Two places to stand would mean the numeric fields and a saved
        // shot could disagree with where the viewport actually is, which is
        // how drift starts. An edit in the panel is whatever no longer matches
        // what was written last frame; everything else is the orbit camera
        // moving, and flows the other way.
        if self.scene.camera != self.camera_written {
            self.camera.take_photo_camera(&self.scene.camera);
        }
        self.scene.camera = self.camera.to_photo_camera();
        self.camera_written = self.scene.camera;

        // Named commands, from wherever the keyboard is. A text box being
        // typed in keeps everything but the global ones.
        let typing = ui.ctx().egui_wants_keyboard_input();
        self.run_shortcuts(ui.ctx(), typing);
        self.undo_log.sync(&self.workspace);
        self.palette_window(ui.ctx());
        if self.batch.is_some() {
            self.batch_step();
            ui.ctx().request_repaint();
        }
        self.playback_tick(ui.ctx());
        self.replace_window(ui.ctx());
        self.session_window(ui.ctx());
        self.diagnostics_window(ui.ctx());
        self.help_window(ui.ctx());
        self.welcome_card(ui.ctx());

        // A model dropped on the window is the shortest path there is.
        let dropped: Vec<std::path::PathBuf> = ui.ctx().input(|i| {
            i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect()
        });
        if let Some(path) = dropped.first() {
            self.guard(Pending::Import(path.clone()));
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

        // The title bar sits on the panel grey with a hairline under it; the
        // rail and the docks hang below it, which is why it is declared first.
        egui::Panel::top("litor.top")
            .exact_size(theme::metric::TOP_BAR)
            .frame(
                theme::bare_frame(theme::PANEL)
                    .stroke(egui::Stroke::new(1.0, theme::HAIRLINE)),
            )
            .show(ui, |ui| self.top_bar(ui));

        // Only when the preference changes, so egui's own Cmd +/- zoom still
        // works between changes.
        let scale = self.settings.general.ui_scale();
        if self.applied_scale != Some(scale) {
            ui.ctx().set_zoom_factor(scale);
            self.applied_scale = Some(scale);
        }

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
            .exact_size(theme::metric::ROW)
            .frame(theme::bare_frame(theme::PANEL))
            .show(ui, |ui| self.status_bar(ui));

        // The rail is outside every mode, so it is declared before the docks
        // and never conditionally: a mode switch that moves is a mode switch
        // you have to aim at twice.
        egui::Panel::left("litor.rail")
            .exact_size(theme::metric::RAIL)
            .resizable(false)
            .frame(theme::bare_frame(theme::PANEL))
            .show(ui, |ui| self.mode_rail(ui));

        // BUILD needs somewhere to take parts from; POSE needs somewhere to
        // keep the rig, so the right dock can be about one joint.
        // Left finds, right edits; Analyze has nothing to find, so no left.
        // Each folds away (Cmd+[ and Cmd+]) to give the viewport the room.
        if matches!(self.tab, Tab::Build | Tab::Pose | Tab::Photo) && self.settings.viewport.show_context {
            egui::Panel::left("litor.left")
                .resizable(true)
                // **Clamped, not merely defaulted.** A resizable panel takes
                // the width its widest row demands, and one `horizontal` with
                // a sentence in it dragged the dock out to twice the design's
                // 200 — silently, and only on the tab that had the sentence.
                .size_range(theme::metric::DOCK..=260.0)
                .default_size(theme::metric::DOCK)
                .frame(theme::bare_frame(theme::PANEL))
                .show(ui, |ui| ui::dock_body(ui, |ui| match self.tab {
                    Tab::Pose => self.pose_dock(ui, ui::pose::Side::Left),
                    Tab::Photo => self.photo_context(ui),
                    _ => self.left_dock(ui),
                }));
        }

        if self.settings.viewport.show_inspector {
            egui::Panel::right("litor.right")
                .resizable(true)
                .size_range(theme::metric::DOCK..=260.0)
                .default_size(theme::metric::DOCK)
                .frame(theme::bare_frame(theme::PANEL))
                .show(ui, |ui| ui::dock_body(ui, |ui| match self.tab {
                    Tab::Build => self.right_dock(ui),
                    Tab::Pose => self.pose_dock(ui, ui::pose::Side::Right),
                    Tab::Analyze => self.analyze_dock(ui),
                    Tab::Photo => self.photo_dock(ui),
                }));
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

/// `kv`, and on hover what the key means.
fn kv_explained(ui: &mut egui::Ui, key: &str, value: &str, why: &str) {
    let rect = ui.scope(|ui| kv(ui, key, value)).response.rect;
    ui.interact(rect, ui.scope_id().with(("litor.kv", key)), egui::Sense::hover())
        .on_hover_text(why);
}

fn kv(ui: &mut egui::Ui, key: &str, value: &str) {
    // Key and value on one line when both fit, the value under the key when
    // they do not: right-aligned into a line already holding the key, a long
    // value was drawn over it.
    let width = |text: &str, font: egui::FontId| ui.painter().layout_no_wrap(text.to_owned(), font, MUTED).size().x;
    let needed = width(key, egui::FontId::proportional(crate::theme::text::BODY))
        + width(value, egui::FontId::monospace(crate::theme::text::BODY))
        + ui.spacing().item_spacing.x * 2.0;
    if needed > ui.available_width() {
        ui.label(RichText::new(key).color(MUTED).size(crate::theme::text::BODY));
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(RichText::new(value).monospace().size(crate::theme::text::BODY));
            });
        });
        return;
    }
    ui.horizontal(|ui| {
        ui.label(RichText::new(key).color(MUTED).size(crate::theme::text::BODY));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(RichText::new(value).monospace().size(crate::theme::text::BODY));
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

/// Blue for light, through green and yellow, to red for the heaviest.
fn heat_color(t: f32) -> [f32; 4] {
    let t = t.clamp(0.0, 1.0);
    let stops = [[0.10, 0.25, 0.90], [0.10, 0.80, 0.40], [0.95, 0.85, 0.15], [0.95, 0.20, 0.10]];
    let x = t * 3.0;
    let i = (x.floor() as usize).min(2);
    let f = x - i as f32;
    let c: Vec<f32> = (0..3).map(|k| stops[i][k] + (stops[i + 1][k] - stops[i][k]) * f).collect();
    [c[0].powf(2.2), c[1].powf(2.2), c[2].powf(2.2), 1.0]
}

/// A colour for one piece of the rig.
///
/// Hues are stepped by the golden angle, which is the one rule that keeps
/// neighbouring numbers far apart in colour however many there are — and a
/// rig routinely has seventy pieces. Held to one saturation and one lightness
/// so the picture reads as *groups*, not as a model repainted.
fn piece_color(segment: Option<litor_build::rig::SegmentId>) -> [f32; 4] {
    let Some(id) = segment else { return [0.35, 0.35, 0.38, 1.0] };
    let hue = (id.0 as f32 * 0.618_034) % 1.0;
    let (s, v) = (0.62, 0.92);
    let h = hue * 6.0;
    let i = h.floor() as i32 % 6;
    let f = h - h.floor();
    let (p, q, t) = (v * (1.0 - s), v * (1.0 - s * f), v * (1.0 - s * (1.0 - f)));
    let [r, g, b] = match i {
        0 => [v, t, p],
        1 => [q, v, p],
        2 => [p, v, t],
        3 => [p, q, v],
        4 => [t, p, v],
        _ => [v, p, q],
    };
    // The renderer works in linear light; these are sRGB-ish values.
    [r.powf(2.2), g.powf(2.2), b.powf(2.2), 1.0]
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
    fn a_ray_down_an_axis_is_on_it() {
        let ray = pick::Ray { origin: Vec3::new(0.0, 50.0, 0.0), dir: Vec3::NEG_Y };
        // Straight down onto a segment running along X through the origin.
        let d = ray_to_segment(&ray, Vec3::new(-10.0, 0.0, 0.0), Vec3::new(10.0, 0.0, 0.0));
        assert!(d < 1e-3, "{d}");
    }

    #[test]
    fn a_ray_past_the_arrowhead_misses() {
        // The segment is clamped, so pointing beyond the tip is not a grab —
        // otherwise the whole line to infinity would be grabbable.
        let ray = pick::Ray { origin: Vec3::new(100.0, 50.0, 0.0), dir: Vec3::NEG_Y };
        let d = ray_to_segment(&ray, Vec3::ZERO, Vec3::new(10.0, 0.0, 0.0));
        assert!(d > 80.0, "{d}");
    }

    #[test]
    fn a_ray_parallel_to_a_plane_never_meets_it() {
        let ray = pick::Ray { origin: Vec3::new(0.0, 10.0, 0.0), dir: Vec3::X };
        assert!(plane_hit(&ray, Vec3::ZERO, Vec3::Y).is_none());
    }

    #[test]
    fn a_plane_hit_lands_on_the_plane() {
        let ray = pick::Ray { origin: Vec3::new(3.0, 40.0, -2.0), dir: Vec3::NEG_Y };
        let hit = plane_hit(&ray, Vec3::new(0.0, 8.0, 0.0), Vec3::Y).expect("meets it");
        assert!((hit.y - 8.0).abs() < 1e-3, "{hit:?}");
        assert!((hit.x - 3.0).abs() < 1e-3);
    }

    #[test]
    fn a_drag_moves_in_whole_grid_steps() {
        // Half a step rounds to none, and a step and a half rounds to two —
        // the same rule the arrow keys follow, so the gizmo and the keyboard
        // agree about what "one over" means.
        assert_eq!(quantise(0.0, 20.0), 0);
        assert_eq!(quantise(9.0, 20.0), 0);
        assert_eq!(quantise(11.0, 20.0), 1);
        assert_eq!(quantise(-31.0, 20.0), -2);
        assert_eq!(quantise(5.0, 0.0), 0, "a zero step cannot divide");
    }

    /// Every file that draws UI, for the tests that read the source.
    const UI_SOURCES: &[(&str, &str)] = &[
        ("app.rs", include_str!("app.rs")),
        ("app/command.rs", include_str!("app/command.rs")),
        ("app/palette.rs", include_str!("app/palette.rs")),
        ("app/p1build.rs", include_str!("app/p1build.rs")),
        ("app/p1pose.rs", include_str!("app/p1pose.rs")),
        ("app/p1photo.rs", include_str!("app/p1photo.rs")),
        ("app/p1history.rs", include_str!("app/p1history.rs")),
        ("app/p1palette.rs", include_str!("app/p1palette.rs")),
        ("app/p1reference.rs", include_str!("app/p1reference.rs")),
        ("app/p1analyze.rs", include_str!("app/p1analyze.rs")),
        ("app/p1steps.rs", include_str!("app/p1steps.rs")),
        ("app/undo.rs", include_str!("app/undo.rs")),
        ("ui/mod.rs", include_str!("ui/mod.rs")),
        ("ui/build.rs", include_str!("ui/build.rs")),
        ("ui/photo.rs", include_str!("ui/photo.rs")),
        ("ui/pose.rs", include_str!("ui/pose.rs")),
        ("ui/analyze.rs", include_str!("ui/analyze.rs")),
        ("ui/settings.rs", include_str!("ui/settings.rs")),
        ("ui/help.rs", include_str!("ui/help.rs")),
        ("status.rs", include_str!("status.rs")),
        ("settings.rs", include_str!("settings.rs")),
    ];

    #[test]
    fn every_label_uses_a_character_the_font_has() {
        for (name, source) in UI_SOURCES {
            let missing = undrawable(source);
            assert!(missing.is_empty(), "{name} draws empty boxes for {missing:?}");
        }
    }

    #[test]
    fn text_sizes_come_from_the_theme() {
        // Three sizes in `theme::text`; a number typed into a panel is a
        // fourth size, and the drift the a11y pass had to sweep up.
        for (name, source) in UI_SOURCES {
            for (at, _) in source.match_indices(".size(") {
                let after = &source[at + ".size(".len()..];
                let line = source[..at].lines().count();
                assert!(
                    !after.starts_with(|c: char| c.is_ascii_digit()),
                    "{name}:{line} sets a text size by number; use theme::text"
                );
            }
        }
    }

    #[test]
    fn a_greyed_out_control_says_why() {
        // egui shows no ordinary tooltip on a disabled widget, so a control
        // that can be greyed out without `on_disabled_hover_text` is a dead
        // button with no explanation — the commonest complaint of the GUI
        // test pass.
        for (name, source) in UI_SOURCES {
            for (at, _) in source.match_indices(".add_enabled(") {
                // This test's own needle.
                if source[..at].ends_with('"') {
                    continue;
                }
                let rest = &source[at..];
                let end = [".clicked()", ".changed()", ";\n"]
                    .iter()
                    .filter_map(|stop| rest.find(stop))
                    .min()
                    .unwrap_or(rest.len());
                let line = source[..at].lines().count();
                assert!(
                    rest[..end].contains("on_disabled_hover_text"),
                    "{name}:{line} can be greyed out without saying why"
                );
            }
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
