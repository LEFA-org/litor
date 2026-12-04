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

use crate::i18n::{plural, t, tf};
use crate::ui::kit::{self, Tip};
use std::collections::HashMap;
use std::sync::Arc;

use egui::{Color32, RichText};
use glam::Vec3;
use litor_build::{BuildError, Workspace, camera_ray, pick, project};
use litor_model::{
    LDU_PER_PLATE, LDU_PER_STUD, Orientation, PartId, PartInstanceId, Pos, StepId,
};
use litor_parts::{Catalog, ColorGroup};
use litor_render::{FLAG_HOVERED, FLAG_INVALID, FLAG_SELECTED, Instance, LineVertex};

use crate::camera::OrbitCamera;
use crate::selection::SelectMode;
use crate::ui::{self, Chrome};
use crate::ui::photo;
use crate::thumbnails::Thumbnails;

pub mod command;
pub mod menu;
pub mod keymap;
mod palette;
mod prefs;
mod undo;
mod p1build;
mod p1pose;
mod p1photo;
mod p1render;
mod p1anim;
mod p1history;
mod history_drawer;
mod export_center;
mod p1palette;
mod p1reference;
mod p1analyze;
mod p1steps;
mod generate_steps;
mod assistant;
mod bricklink;
mod parts_list;
mod part_checks;
pub mod assistant_ai;
mod recolour;
mod steps_panel;
mod p1diag;
pub mod shell;
mod viewport_chrome;
pub mod window_frame;
mod left_dock;
mod home;
mod import_flow;
mod library_flow;
mod library_swap;
mod open_flow;
mod background;
mod file_notes;
mod flexible;
mod flex_bend;
mod measure;
mod viewport_image;
mod reasons;
pub mod lefa;
mod ai;
mod inspector;
mod onboarding;
mod pose_docks;
mod headless;
mod texmaps;
mod technic;
mod joint_turn;
mod guides;
#[doc(hidden)]
pub use headless::Layout as HeadlessLayout;
mod instructions;

use crate::icon::Icon;
use crate::theme;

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
    /// The manual: the steps laid out as pages. See `app/instructions.rs`.
    Instructions,
}

impl Tab {
    const ALL: [Self; 5] = [Self::Build, Self::Pose, Self::Analyze, Self::Photo, Self::Instructions];

    fn label(self) -> &'static str {
        match self {
            Self::Build => t("Build"),
            Self::Pose => t("Pose"),
            Self::Analyze => t("Analyze"),
            Self::Photo => t("Photo"),
            Self::Instructions => t("Instructions"),
        }
    }

    /// The word under the mark in the rail, which is 56 wide: "Instructions"
    /// does not fit there, and the manual is what a builder calls it.
    fn rail_label(self) -> &'static str {
        match self {
            Self::Instructions => t("Manual"),
            other => other.label(),
        }
    }

    /// What the mode is for, in one line, for the rail's tooltip.
    fn purpose(self) -> &'static str {
        match self {
            Self::Build => t("Place, move and colour parts"),
            Self::Pose => t("Find the joints and pose the model"),
            Self::Analyze => t("Size, weight, balance and stability"),
            Self::Photo => t("Light, frame and take product photos"),
            Self::Instructions => t("Lay the build steps out as a printed manual"),
        }
    }

    /// Whether the viewport is a photograph rather than a drawing to work on.
    fn is_photo(self) -> bool {
        matches!(self, Self::Photo)
    }

    /// The mark in the rail.
    fn icon(self) -> Icon {
        match self {
            Self::Build => Icon::Brick,
            Self::Pose => Icon::Rig,
            Self::Analyze => Icon::Balance,
            Self::Photo => Icon::Camera,
            Self::Instructions => Icon::Book,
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
            Self::Whole => t("Whole model"),
            Self::ThroughCurrent => t("Through step"),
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
    // Generate steps' preview: which plan, and which of its steps.
    Option<(u64, usize)>,
);

/// A recovery snapshot found at startup.
pub use crate::storage::Recovered;

/// Something that throws away the open document, held until the builder
/// says what to do about the unsaved work in it.
#[derive(Debug, Clone, PartialEq)]
enum Pending {
    New,
    /// Close the model and go Home.
    Close,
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
            Self::New => t("start a new model"),
            Self::Close => t("close it"),
            Self::Open(_) => t("open another project"),
            Self::Import(_) => t("import another model"),
            Self::Sample => t("load the sample"),
            Self::Quit => t("quit"),
            Self::Revision(_) => t("open an old revision"),
        }
    }
}

/// Where the gizmo sits and how far its handles reach, in world LDU.
#[derive(Debug, Clone, Copy)]
struct Gizmo {
    centre: Vec3,
    reach: f32,
    radius: f32,
    /// The line the ring turns about: the option bar's axis, or the
    /// connector Rotate turns about.
    axis: Vec3,
    /// The arrows' directions, X Y Z: the world's, or the part in hand's own
    /// when the option bar says Local.
    axes: [Vec3; 3],
}

/// A handle of the gizmo. `Axis(0)` is X, `1` is Y, `2` is Z.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Handle {
    Axis(usize),
    Ring,
    /// Not drawn: a part itself, Alt-dragged across the ground plane
    /// through where it was taken hold of, a copy of the selection in hand.
    Floor,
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
    /// Turning about a connector rather than about Y through `pivot`: its
    /// exact point, line and kind. `applied` then counts the kind's
    /// smallest step.
    about: Option<viewport_chrome::ConnectorTurn>,
    /// The gizmo's arrows and ring line when the drag began, frozen for the
    /// same reason the pivot is.
    axes: [Vec3; 3],
    ring_axis: Vec3,
    /// [`Handle::Floor`] only: where on the ground plane the drag took
    /// hold, and how far along X and Z, in LDU, the parts are now.
    floor: Option<(Vec3, (i32, i32))>,
    /// A copy being dragged (Alt held when the drag began): the parts it was
    /// copied from, which have the selection back if it is abandoned.
    clone_of: Option<Vec<PartInstanceId>>,
}

impl GizmoDrag {
    /// Whether the parts are anywhere but where the drag found them.
    fn moved(&self) -> bool {
        self.applied != 0 || self.floor.is_some_and(|(_, at)| at != (0, 0))
    }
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

/// An angle brought into (-π, π], so a drag across the ring's seam does
/// not read as a whole turn the other way.
/// Why an edit was refused, for the status bar. A lock says what to do about
/// it in the builder's language; the rest say what the workspace said.
fn blocked(e: &BuildError) -> String {
    match e {
        BuildError::Locked(ids) if ids.len() == 1 => tf(
            "Blocked — {part} is locked. Unlock it to edit it.",
            &[("part", &format!("#P-{:04}", ids[0].0))],
        ),
        BuildError::Locked(ids) => tf("Blocked — {n} of these parts are locked. Unlock them to edit them.", &[("n", &ids.len())]),
        BuildError::HeldTogether(a, b) => tf(
            "Blocked — {a} has a locked connection to {b}. Move both, or unlock the connection.",
            &[("a", &format!("#P-{:04}", a.0)), ("b", &format!("#P-{:04}", b.0))],
        ),
        BuildError::DoesNotSlide(_) => t("Blocked — it slides no further: that is off the end of the axle.").into(),
        e => tf("Blocked — {e}", &[("e", e)]),
    }
}

fn wrap_angle(a: f32) -> f32 {
    use std::f32::consts::{PI, TAU};
    let w = (a + PI).rem_euclid(TAU) - PI;
    if w <= -PI { w + TAU } else { w }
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

/// What a click in the viewport does.
///
/// The strip down the left of the BUILD viewport (`app/viewport_chrome.rs`).
/// Select is where a builder rests; Move and Rotate put the gizmo's arrows or
/// its ring on the selection; Colour and Delete make a click paint or remove
/// the part under it. Placing is not on the strip: picking a part in the
/// browser is what arms it, and the strip shows Select while it waits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Tool {
    /// Click to select. Esc clears the selection.
    #[default]
    Select,
    /// Click to select; drag an arrow of the gizmo to move the selection.
    Move,
    /// Click to select; drag the ring or press R to turn the selection.
    Rotate,
    /// Click a part to paint it with the active colour.
    Paint,
    /// Click a part to delete it.
    Delete,
    /// Click two points on parts to read the distance between them.
    Measure,
    /// A part is armed and follows the cursor. Esc puts it down.
    Place,
}

impl Tool {
    fn hint(self) -> &'static str {
        match self {
            Self::Select => t("Click a part to select it; Del removes it, a colour paints it"),
            Self::Move => t("Drag an arrow to move the selection, Opt-drag to copy it; the arrow keys nudge it"),
            Self::Rotate => t("Drag the ring or press R to turn the selection"),
            Self::Paint => t("Click parts to paint · Alt-click picks a colour"),
            Self::Delete => t("Click a part to delete it · Esc stops"),
            Self::Measure => t("Click two points on parts to measure · Shift-click chains, Esc clears"),
            Self::Place => t("Click to place; Esc to stop placing"),
        }
    }
}

pub struct LitorApp {
    device: wgpu::Device,
    queue: wgpu::Queue,
    egui_renderer: Arc<egui::epaint::mutex::RwLock<egui_wgpu::Renderer>>,
    viewport_tex: Option<egui::TextureId>,
    thumbnails: Thumbnails,

    /// Shared so that work moved off the UI thread — opening, importing,
    /// the collision check — can read parts while the app goes on drawing.
    /// Swapped whole when the library lands, never changed in place, so a
    /// job still holding the old one keys its result to it and is dropped
    /// (see `background.rs`).
    catalog: Arc<Catalog>,
    workspace: Workspace,
    renderer: litor_render::Renderer,
    camera: OrbitCamera,
    /// Where the camera is settling to, as the upright yaw and pitch, when
    /// it is turning on its own: "Level the horizon" and a return to the
    /// turntable ease toward it. Any drag of the camera takes it over.
    camera_glide: Option<(f32, f32)>,

    tab: Tab,
    chrome: Chrome,
    /// Whose window furniture the top bar draws: the host's, unless a
    /// screenshot run asks for the other (`window_frame`).
    window_chrome: window_frame::WindowChrome,
    build_draft: ui::build::Draft,
    pose_draft: ui::pose::Draft,
    scene: litor_photo::Scene,
    export_status: String,
    /// What the status line has said lately, and how loudly.
    status_log: crate::status::Log,
    /// The bottom panel, per workspace, and whether the last save failed.
    shell: shell::Shell,

    tool: Tool,
    /// What the option bar over the viewport holds for each tool.
    tool_options: viewport_chrome::ToolOptions,
    /// How many connectors the part being placed would seat right now; 0
    /// when it lands on the grid or nowhere.
    snap_joints: usize,
    /// The joint it would make, for the note by the pointer: "Pin into pin
    /// hole". See `app/technic.rs`.
    snap_joint: Option<litor_build::SnapJoint>,
    /// Half studs the part being placed is slid along the axle under the
    /// pointer, by Left and Right, and the part that axle or hole is on:
    /// aimed at another, the slide starts again.
    place_slide: i32,
    place_slide_onto: Option<PartInstanceId>,
    /// The line from the eye through the pointer, the last time it was over
    /// the viewport: where Paste here puts the copy from the keyboard or
    /// the palette.
    pointer_ray: Option<litor_build::Ray>,
    /// The same, where the viewport was right-clicked: where Paste here on
    /// its menu puts the copy.
    context_ray: Option<litor_build::Ray>,
    active_part: PartId,
    active_color: u16,
    /// The colour in hand was picked by hand, so it stays while parts change;
    /// until then each part picked up brings its usual colour.
    colour_held: bool,
    active_orient: Orientation,
    selection: crate::selection::Selection,
    /// A box being dragged around parts: where it started, and whether it
    /// adds to the selection or replaces it.
    marquee: Option<(egui::Pos2, SelectMode)>,
    /// A part being dragged off the Parts tab's grid (`left_dock`).
    tile_drag: Option<left_dock::TileDrag>,
    /// Where the pointer was last seen in the viewport, so a drag that ends
    /// off the edge still has a second corner.
    last_pointer: Option<egui::Pos2>,
    /// Parts taken with Copy, with the groups they hold whole. What a copy
    /// carries and what it leaves is written down in `litor_build::clip`.
    ///
    /// Pasted from here, in-process. The system clipboard gets the same
    /// parts as LDraw text ([`Self::clip_text`]), for other tools and so that
    /// Ctrl+V reaches Litor at all on Windows and Linux: egui-winit sends no
    /// paste event for a clipboard holding neither text nor an image.
    clipboard: litor_build::clip::Clip,
    /// Text waiting to go onto the system clipboard, written at the next
    /// frame that has a context to write it with.
    clip_text: Option<String>,
    /// The gizmo handle under the cursor, if any.
    /// What was last written into `scene.camera`, so an edit made in the
    /// panel can be told apart from the orbit camera's own movement.
    camera_written: litor_photo::Camera,
    /// A model was just loaded and wants framing as F frames it, once the
    /// viewport has its real size: the frame size it was last framed at,
    /// `(0, 0)` before the first. Cleared when two frames agree.
    reframe: Option<(u32, u32)>,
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
    /// Set while a library chosen in Preferences is read; see
    /// `app/library_swap.rs`.
    library_reload: Option<library_swap::Reload>,
    /// Checking LDraw.org for a newer library, fetching it and going back
    /// one; see `app/library_flow.rs`.
    library_flow: library_flow::LibraryFlow,
    /// A session that did not end cleanly, offered once at startup.
    recovery: Option<Recovered>,
    photo_draft: ui::photo::Draft,
    gizmo_hover: Option<Handle>,
    gizmo_drag: Option<GizmoDrag>,
    /// A hose's ends in hand: see `app/flex_bend.rs`.
    bend: Option<flex_bend::Bend>,
    /// BUILD's Measure tool: the points picked, and what Keep pinned.
    measure: measure::Measure,
    /// Save viewport image: its window, the model as the viewport last drew
    /// it, and the picture being made. See `app/viewport_image.rs`.
    viewport_image: viewport_image::State,
    /// Rotate's connector pivot: the connectors of the part in hand, the one
    /// under the cursor and the one picked.
    connector_pivot: viewport_chrome::ConnectorPivot,
    /// The angle typed beside Rotate's ring.
    turn_entry: viewport_chrome::TurnEntry,
    /// The joint line the selection hangs on, read once per change.
    joint_cache: joint_turn::JointCell,
    /// The dial and the axis line Move and Rotate draw while they work.
    guides: guides::Guides,
    /// Shift, this frame: a drag moves by single LDU instead of by the grid
    /// step. (Alt is taken: Alt-drag drags a copy, as Studio's does.)
    fine_drag: bool,
    /// Alt, this frame: a drag starts a copy; Colour picks a colour up.
    alt_held: bool,
    hover: Option<PartInstanceId>,
    search: String,
    /// Which colour group the picker shows; `None` is all of them.
    color_group: Option<ColorGroup>,
    /// Quick filter: only the colours already in the model.
    color_filter_model: bool,
    /// The colour picker's search box.
    colour_query: String,
    /// Which colours BrickLink sells a part in, asked when the picker is open on it.
    bricklink: bricklink::BrickLink,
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
    /// An import being previewed, its dialogs, and the open project's
    /// import record. See `import_flow.rs`.
    import_flow: import_flow::ImportFlow,
    /// A project being opened, or one that would not open and the copies
    /// on offer. See `open_flow.rs`.
    open_flow: open_flow::OpenFlow,
    /// The collision check and the pose comparison, when they run on a
    /// worker. See `background.rs`.
    background: background::Background,
    /// The crash log the last session left, until the builder has seen the
    /// notice about it. See `p1diag.rs`.
    crash_log: Option<std::path::PathBuf>,
    /// What the open project's file held that the model could not, carried
    /// to every save, and what was off about it. See `file_notes.rs`.
    opened: file_notes::Opened,
    /// What the open model's own textures draw, in place of which of its
    /// parts. See `texmaps.rs`.
    model_textures: litor_build::model_textures::ModelTextures,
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
    /// Where the snap puts the part exactly, when that is turned by something
    /// other than one of the 24: a part whose axle is off its own axes,
    /// turned to run along the one it is aimed at. The ghost is drawn there.
    preview_exact: Option<litor_model::Placement>,
    /// Cached search results, and the query they were computed for. Ranking
    /// 20,000 parts is cheap but not free, and the browser redraws every frame.
    /// **Ids only.** This is cloned out of `self` once a frame so the list can
    /// be drawn while `self` is borrowed mutably, and a row carrying its name
    /// and description made that clone 6.5 ms at 25,816 parts — measured, in
    /// `examples/searchcost`. Ids are 50 KB and the names come from the
    /// catalogue at paint time, for the twenty rows actually on screen.
    results: Vec<PartId>,
    result_count: usize,
    results_key: Option<left_dock::ResultsKey>,
    /// Of the results, how many the colour list says nothing about, when
    /// they are held to a colour.
    results_unknown: usize,
    /// What the library search read and suggested, and why each result was
    /// found, in the order of `results`.
    found: litor_parts::search::Found,
    /// "More like this": the parts the browser shows instead of a search.
    similar: Option<left_dock::Similar>,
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
    /// Generate steps…, and the plan it previews in the viewport.
    generate_steps: generate_steps::GenerateSteps,
    assistant: assistant::Assistant,
    parts_list: parts_list::PartsList,
    /// Replace colour….
    replace_colour: recolour::ReplaceColour,
    /// Connections and collisions, and the revision they were read at.
    inspection: Option<(u64, p1build::Inspection)>,
    /// What works `inspection` out, kept between edits so each one costs
    /// what it changed rather than the whole model. Shared with the worker
    /// that does it on a large model (`background.rs`).
    inspect_cache: std::sync::Arc<std::sync::Mutex<litor_build::inspect::Inspector>>,
    /// Collisions in the pose being shown, and what they were worked out
    /// from. See `p1build.rs`.
    posed_collisions: Option<(p1build::PoseKey, litor_build::posed::PosedCollisions)>,
    /// The parts' faces for that check, kept between poses.
    posed_shapes: litor_build::inspect::Shapes,
    /// BUILD's right dock: its tabs, and what it worked out.
    inspector: inspector::Inspector,
    /// The saved pose being shown because the pointer is over it.
    pose_preview: Option<usize>,
    /// An inverse-kinematics drag in progress.
    ik_drag: Option<p1pose::IkDrag>,
    /// Frame timing for the diagnostics and for dynamic resolution.
    frame_clock: FrameClock,
    /// The Keyboard and mouse window.
    help_open: bool,
    /// Home is showing in front of the workspace. See `app/home.rs`.
    home_open: bool,
    home: home::Home,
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
    /// What PHOTO keeps beside the shots: when each image was made, the
    /// thumbnails, the renders that finished.
    photo: p1photo::PhotoState,
    /// The device photographs are rendered on, apart from the window's, and
    /// the one being rendered now. See `app/p1render.rs`.
    export_gpu: litor_render::export::ExportDevice,
    photo_render: Option<p1render::Running>,
    /// The Animation tab: the preview's stage and the film being rendered.
    /// See `app/p1anim.rs`.
    anim: p1anim::AnimState,
    /// What the Animation preview drew last; see `sync_gpu`.
    uploaded_anim: Option<(usize, Option<u32>)>,
    /// The rig, poses and shots as JSON at the last save, to tell whether
    /// the next one changed them.
    last_side_digest: Option<(String, String, String)>,
    sink: litor_build::revision::LocalSink,
    /// This sitting: when it began and what the model was then.
    session: p1history::Session,
    /// The History drawer (U02) and its compare mode.
    history: history_drawer::HistoryDrawer,
    /// The export center (U07).
    export: export_center::ExportCenter,
    /// A small picture of each saved pose, and what it was drawn from.
    pose_thumbs: HashMap<String, ((u64, String), egui::TextureHandle)>,
    /// Reference images on planes, saved with the document.
    references: crate::reference::References,
    /// Weight by rigid body, refreshed with the analysis.
    bodies: Vec<litor_build::stability::BodyMass>,
    /// The load on every joint, refreshed with the analysis. See
    /// `app/p1analyze.rs`.
    loads: litor_build::load::Loads,
    /// The last "compare poses", and the revision it was worked out at.
    pose_reports: Option<(u64, Vec<litor_build::stability::PoseReport>)>,
    /// Paint each body by its share of the weight, in ANALYZE.
    heatmap: bool,
    /// ANALYZE's docks: the result selected, and what they keep between
    /// frames. See `app/p1analyze.rs`.
    analyze: p1analyze::AnalyzeView,
    /// The environment picture PHOTO lights with, and where it came from.
    env_image: Option<ui::photo::EnvImage>,
    env_path: Option<String>,
    /// Build playback, while it runs.
    playback: Option<p1steps::Playback>,
    /// The note box's text, and which step it belongs to.
    step_note: String,
    step_note_for: Option<StepId>,
    /// A picture of each step reviewed, and the revision it was drawn at.
    step_thumbs: HashMap<StepId, (u64, egui::TextureHandle)>,
    /// Two clicks being taken on a reference image, to calibrate it.
    reference_measure: Option<(crate::reference::Plane, Vec<Vec3>)>,
    /// The welcome tour and the concept cards. See `app/onboarding.rs`.
    onboarding: onboarding::Onboarding,
    /// Cmd+F: give the parts search the keyboard on its next frame.
    focus_parts_search: bool,
    /// The project's instruction documents, saved with it. Changes go
    /// through the side undo, like poses.
    manuals: Vec<litor_build::instructions::InstructionDocument>,
    /// INSTRUCTIONS' own state: which document, which mode, the selection on
    /// the page, the pictures. See `app/instructions.rs`.
    manual: instructions::ManualView,
    /// INSTRUCTIONS' Review: what the last review found. See
    /// `app/instructions/review.rs`.
    review: instructions::review::ReviewState,
    /// The open document's link to its project on LEFA, saved with it
    /// (version 13). Read on open, written on every save, cleared by New.
    /// Not part of undo: it records what the server knows, not an edit.
    lefa_link: Option<litor_build::project::LefaLink>,
    /// The LEFA account, the calls running in the background, and the
    /// queue every LEFA button goes through. See `app/lefa/mod.rs`.
    lefa: lefa::Lefa,
    /// Addresses the OS handed to Litor (`litor://…`), read each frame and
    /// given to `open_deep_link`. See `links.rs`.
    link_inbox: crate::links::Inbox,
    /// LEFA's comments on the open project, the Feedback drawer and the
    /// exports to LEFA. See `app/lefa/feedback.rs`.
    lefa_feedback: lefa::feedback::Feedback,
    /// Online AI: the gate, the photo step, the rephrasing. Nothing in it
    /// runs, reads or asks until a feature is used. See `app/ai.rs`.
    ai: ai::AiState,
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
        Self::with_render_state(rs)
    }

    /// The app over a wgpu render state, without eframe's creation context.
    ///
    /// The GPU is all [`Self::new`] takes from eframe, so this is the whole
    /// of it. Headless screenshots (`examples/screens.rs`) build their own
    /// device and egui renderer and come in here.
    pub fn with_render_state(rs: &egui_wgpu::RenderState) -> Self {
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
        let (settings, settings_complaint) = crate::settings::Settings::load();
        let lefa = lefa::Lefa::new(settings.lefa.resolved_server());
        // The library chosen in Preferences, Files, if there is one.
        let ldraw = settings.files.ldraw_override();
        let extra = settings.files.extra_parts();
        let (send, loading) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = send.send(crate::settings::Files::open_catalog(ldraw, &extra));
        });
        let catalog = Arc::new(Catalog::new());
        let renderer = litor_render::Renderer::new(&rs.device);
        let thumbnails = Thumbnails::new(&rs.device, rs.renderer.clone());
        let active_part = catalog.find("3001").unwrap_or(PartId(0));
        let active_color = catalog.usual_colour(active_part);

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
            camera_glide: None,
            tab: Tab::Build,
            chrome: Chrome::default(),
            window_chrome: window_frame::WindowChrome::default(),
            build_draft: ui::build::Draft::default(),
            pose_draft: ui::pose::Draft {
                show_bodies: settings.pose.show_bodies,
                show_joints: settings.pose.show_joints,
                show_links: settings.pose.show_links,
                ..Default::default()
            },
            scene: litor_photo::Scene::default(),
            export_status: String::new(),
            status_log: crate::status::Log::default(),
            shell: shell::Shell::default(),
            tool: Tool::Select,
            tool_options: viewport_chrome::ToolOptions::default(),
            snap_joints: 0,
            snap_joint: None,
            place_slide: 0,
            place_slide_onto: None,
            pointer_ray: None,
            context_ray: None,
            active_part,
            active_color,
            colour_held: false,
            active_orient: Orientation::IDENTITY,
            selection: crate::selection::Selection::default(),
            marquee: None,
            tile_drag: None,
            last_pointer: None,
            clipboard: litor_build::clip::Clip::default(),
            clip_text: None,
            camera_written: litor_photo::Camera::default(),
            reframe: None,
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
            bend: None,
            measure: measure::Measure::default(),
            viewport_image: viewport_image::State::default(),
            connector_pivot: viewport_chrome::ConnectorPivot::default(),
            turn_entry: viewport_chrome::TurnEntry::default(),
            joint_cache: Default::default(),
            guides: Default::default(),
            fine_drag: false,
            alt_held: false,
            hover: None,
            search: String::new(),
            color_group: Some(ColorGroup::Solid),
            color_filter_model: false,
            colour_query: String::new(),
            bricklink: Default::default(),

            preview_orient: None,
            preview_exact: None,
            current_step: litor_model::StepId::FIRST,
            rig: litor_build::rig::Rig::default(),
            pose: litor_build::rig::Pose::default(),
            poses: litor_build::rig::PoseLibrary::default(),
            posing: std::collections::HashSet::new(),
            held_part: None,
            rig_edits: litor_build::rig::RigEdits::default(),
            missing_parts: Vec::new(),
            import_flow: import_flow::ImportFlow::default(),
            open_flow: open_flow::OpenFlow::default(),
            background: background::Background::default(),
            crash_log: crate::logs::unseen_crash(),
            opened: file_notes::Opened::default(),
            model_textures: Default::default(),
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
            results_unknown: 0,
            found: litor_parts::search::Found::default(),
            similar: None,
            saved_settings: settings.clone(),
            settings,
            settings_window: ui::settings::Window::default(),
            help_open: false,
            // Litor opens on Home: nothing reopens a document by itself.
            home_open: true,
            home: home::Home::load(),
            applied_scale: None,
            settings_complaint,
            uploaded: None,
            analysis: litor_build::Analysis::empty(),
            model_bounds: None,
            status: t("Reading the part library…").into(),
            loading: Some(loading),
            library_reload: None,
            library_flow: library_flow::LibraryFlow::default(),
            undo_log: undo::UndoLog::default(),
            palette: palette::Palette::default(),
            rig_at: u64::MAX,
            preview: None,
            replace: p1build::ReplaceDialog::default(),
            generate_steps: Default::default(),
            assistant: Default::default(),
            parts_list: Default::default(),
            replace_colour: Default::default(),
            inspection: None,
            inspect_cache: Default::default(),
            posed_collisions: None,
            posed_shapes: Default::default(),
            inspector: inspector::Inspector::default(),
            pose_preview: None,
            ik_drag: None,
            frame_clock: FrameClock::default(),
            diag: Default::default(),
            adapter: rs.adapter.get_info(),
            stage: litor_photo::stage::Stage::default(),
            uploaded_tab: None,
            batch: None,
            photo: p1photo::PhotoState::default(),
            export_gpu: litor_render::export::ExportDevice::new(rs.adapter.clone()),
            photo_render: None,
            anim: p1anim::AnimState::default(),
            uploaded_anim: None,
            last_side_digest: None,
            sink: litor_build::revision::LocalSink::default(),
            session: p1history::Session::default(),
            history: history_drawer::HistoryDrawer::default(),
            export: export_center::ExportCenter::default(),
            pose_thumbs: HashMap::new(),
            references: crate::reference::References::default(),
            bodies: Vec::new(),
            loads: Default::default(),
            pose_reports: None,
            heatmap: false,
            analyze: p1analyze::AnalyzeView::default(),
            env_image: None,
            env_path: None,
            playback: None,
            step_note: String::new(),
            step_note_for: None,
            step_thumbs: HashMap::new(),
            reference_measure: None,
            onboarding: onboarding::Onboarding::default(),
            focus_parts_search: false,
            manuals: Vec::new(),
            manual: instructions::ManualView::default(),
            review: Default::default(),
            lefa_link: None,
            lefa,
            link_inbox: crate::links::Inbox::global(),
            lefa_feedback: lefa::feedback::Feedback::new(),
            ai: ai::AiState::new(),
        };
        app
    }

    /// Swap in the part library when the thread that read it is done.
    ///
    /// Returns whether it arrived this frame.
    fn take_catalog(&mut self) -> bool {
        let Some(rx) = &self.loading else { return false };
        let Ok(catalog) = rx.try_recv() else { return false };
        self.loading = None;
        // A library changed in Preferences, not the one read at launch.
        if let Some(mut reload) = self.library_reload.take() {
            let after = reload.after.take();
            let swap = self.install_reloaded(catalog, reload);
            self.library_reloaded(swap, after);
            return false;
        }
        self.catalog = Arc::new(catalog);
        self.active_part = self.catalog.find("3001").unwrap_or(PartId(0));
        self.follow_usual_colour();
        self.thumbnails.forget_all();
        // **The search cache is keyed by the question, and the catalogue is
        // part of it.** Without this the browser kept the twenty results the
        // placeholder catalogue gave, and — because a `PartId` is an index —
        // drew them with the real library's names. Twenty plausible-looking
        // rows out of 25,816, and nothing said so. Same reason the thumbnails
        // above are thrown away.
        self.results_key = None;
        self.refresh_results();
        // The sample is no longer loaded behind the user's back: Litor opens
        // on Home, and the sample is one click there.
        true
    }

    /// Swap in this catalog with parts a model brought added
    /// (`Catalog::with_parts`). Every id the old one had means the same part
    /// in it, so nothing open has to change; only the browser asks again,
    /// since it now has more to offer.
    fn adopt_larger_catalog(&mut self, catalog: Arc<Catalog>) {
        self.catalog = catalog;
        self.results_key = None;
        self.refresh_results();
    }

    // -- scene ---------------------------------------------------------------

    /// Load the sample model (see `litor_build::demo`).
    fn load_demo(&mut self) {
        let sample = litor_build::demo::sample(&self.catalog);
        if let Some(catalog) = sample.catalog {
            self.adopt_larger_catalog(Arc::new(catalog));
        }
        self.workspace = sample.workspace;
        self.missing_parts = sample.missing;
        self.forget_import();
        // What the sample brought besides its parts goes with its project.
        self.opened.carried = sample.carried;
        self.refresh_model_textures();
        self.selection.clear();
        self.hover = None;
        self.uploaded = None;
        self.lefa_link = None;
        // Open on the finished model, as the import path does — a sample that
        // greets you with step 1 of 761 looks like it failed to load.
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
        self.manuals.clear();
        self.close_generate_steps();
        self.replace_colour.open = false;
        self.manual = instructions::ManualView::default();
        self.rebuild_rig_quietly();
        self.frame_loaded();
        self.mark_saved();
        self.begin_session();
        self.status = sample.status;
        self.loaded(None, crate::storage::Touch::Opened);
    }

    /// Frame a model that was just loaded, now and again once the viewport
    /// has laid out: loaded from Home, the viewport has no size yet, and a
    /// square guess leaves a wide model small in a wide window.
    pub(super) fn frame_loaded(&mut self) {
        self.frame_model();
        self.reframe = Some((0, 0));
    }

    fn frame_model(&mut self) {
        if self.camera_locked() {
            self.status = t("The camera is locked — untick Camera lock in Photo to move it.").into();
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
        let boxes: Vec<(Vec3, Vec3)> = model
            .iter()
            .map(|inst| {
                let b = inst.aabb(self.catalog.size(inst.part).extent());
                (Vec3::from(b.min), Vec3::from(b.max))
            })
            .collect();
        self.camera.frame_boxes(&boxes, aspect);
    }

    /// F: the selection, where it is shown, when there is one — what
    /// ANALYZE's Go to does — and the whole model when nothing is selected.
    /// Shift+F (Frame all) is the whole model always.
    fn frame_selection(&mut self) {
        if self.selection.is_empty() {
            self.frame_model();
            return;
        }
        if self.camera_locked() {
            self.status = t("The camera is locked — untick Camera lock in Photo to move it.").into();
            return;
        }
        let ids: Vec<PartInstanceId> = self.selection.iter().collect();
        self.frame_parts(&ids);
    }

    /// Point the camera at these parts where they are shown — where the pose
    /// puts them, while one is shown — fitting every one of their boxes.
    pub(super) fn frame_parts(&mut self, ids: &[PartInstanceId]) {
        let boxes: Vec<(Vec3, Vec3)> = ids.iter().filter_map(|id| self.shown_box(*id)).collect();
        if boxes.is_empty() {
            return;
        }
        let aspect = {
            let (w, h) = self.renderer.size();
            w as f32 / h.max(1) as f32
        };
        self.camera.frame_boxes(&boxes, aspect);
    }

    /// View › Perspective or Orthographic. One camera serves every
    /// workspace, and its projection is the scene's, saved with the project:
    /// PHOTO's Projection row shows the same choice.
    fn set_projection(&mut self, projection: litor_photo::Projection) {
        if self.camera_locked() {
            self.status = t("The camera is locked — untick Camera lock in Photo to move it.").into();
            return;
        }
        self.camera.projection = projection;
        self.status = match projection {
            litor_photo::Projection::Perspective => t("Perspective view."),
            litor_photo::Projection::Orthographic => t("Orthographic view · parallel lines, no vanishing point."),
        }
        .into();
    }

    /// View › Shaded, Shaded + edges, Wireframe or X-ray. One setting for
    /// every workspace but PHOTO, kept with the preferences.
    fn set_display(&mut self, style: crate::settings::DisplayStyle) {
        self.settings.viewport.display = style;
        self.status = match style {
            crate::settings::DisplayStyle::Shaded => t("Shaded view."),
            crate::settings::DisplayStyle::ShadedEdges => t("Shaded view · every part outlined."),
            crate::settings::DisplayStyle::Wireframe => t("Wireframe view · outlines only, so you can see through every part."),
            crate::settings::DisplayStyle::XRay => t("X-ray view · parts are see-through, the selected part stays solid."),
        }
        .into();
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
        self.export_status = format!("{} · {}", t(preset.label()), self.scene.lens.label());
    }

    fn take_photo(&mut self) {
        // One render at a time, and one that fits: refused before asking
        // where it goes.
        if let Err(refused) = self.can_take_photo() {
            self.export_status = refused;
            return;
        }
        // Where photographs go is a preference, and its default is a folder a
        // person would look in. They used to land in the project's own
        // scratch directory, which is a developer's folder.
        let dir = self.settings.photo.resolved_directory();
        if let Err(e) = std::fs::create_dir_all(&dir) {
            self.export_status = tf("Cannot write to {path} — {e}", &[("path", &dir.display()), ("e", &e)]);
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
                .add_filter(t("Image"), &["png", "webp"])
                .set_directory(&dir)
                .set_file_name(&suggested)
                .set_title(t("Save photograph"))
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
        // On a worker, with Cancel: see `app/p1render.rs`.
        let (scene, camera) = (self.scene, self.camera);
        self.start_photo_render(subject, &scene, &camera, &path, None);
    }

    fn report(&mut self, result: Result<(), BuildError>, ok: &str) {
        self.status = match result {
            Ok(()) => ok.to_owned(),
            Err(e) => blocked(&e),
        };
    }

    // -- panels --------------------------------------------------------------
    //
    // The title bar, the rail, the status bar and the bottom panel are the
    // shell's: see `app/shell.rs`.

    /// File / Edit / View / Project / Help.
    ///
    /// Studio's own menu is where half the checklist lives — import and export
    /// formats, the clipboard, the view toggles — so the shell needs the menu
    /// itself, not just the handful of buttons that happen to work.
    ///
    /// The rows are data (`app/menu.rs`): the Mac's system menu bar is built
    /// from the same list, so the two always say the same.
    fn menu_bar(&mut self, ui: &mut egui::Ui) {
        theme::ghost(ui);
        self.draw_menus(ui);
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
        // A restore from History is a whole snapshot, so the revision after
        // it rebuilds exactly — steps and assemblies included.
        delta.extend(self.history_restore_marker());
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
        let carried = self.carried_with_catalog();
        project::to_json_carrying(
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
                if let Some(object) = scene.as_object_mut() {
                    self.import_into_scene(object);
                }
                scene
            }),
            &self.shots.iter().filter_map(|s| serde_json::to_value(s).ok()).collect::<Vec<_>>(),
            &self.manuals,
            self.lefa_link.as_ref(),
            &carried,
        )
    }

    /// What the document carries, with the part files the catalog gained
    /// from any file this session — a part placed from one of those is as
    /// much the model's as a part the file came with. The writer keeps only
    /// the ones the model reaches.
    fn carried_with_catalog(&self) -> std::borrow::Cow<'_, project::Carried> {
        let gained = self.catalog.carried_files();
        if self.opened.carried.carries_all(&gained) {
            return std::borrow::Cow::Borrowed(&self.opened.carried);
        }
        let mut carried = self.opened.carried.clone();
        carried.add_part_files(gained);
        std::borrow::Cow::Owned(carried)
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
            self.status = tf("Could not write the recovery copy — {e}", &[("e", &reasons::io(&e))]);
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
        // Escape is Cancel; a stray click outside is not an answer.
        let Some(choice) = self.ask_save_changes(ctx, &pending) else { return };
        self.confirm = None;
        match choice {
            ui::dialogs::SaveChoice::Cancel => return,
            ui::dialogs::SaveChoice::DontSave => {}
            ui::dialogs::SaveChoice::Save => {
                self.save_project();
                // A save the builder cancelled out of is not a save, and going
                // ahead would lose exactly what they just refused to lose.
                if self.is_dirty() {
                    self.status = t("Not saved — nothing was discarded.").into();
                    return;
                }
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
            Pending::Close => self.close_document(),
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
        self.manuals.clear();
        self.close_generate_steps();
        self.replace_colour.open = false;
        self.manual = instructions::ManualView::default();
        self.lefa_link = None;
        self.active_submodel = None;
        self.document = None;
        self.missing_parts.clear();
        self.forget_import();
        self.rebuild_rig_quietly();
        self.mark_saved();
        self.begin_session();
        self.status = t("Cleared.").into();
        self.loaded(None, crate::storage::Touch::Opened);
    }

    /// The document on disk now matches what is open.
    ///
    /// Also the moment the recovery copy stops meaning anything: there is
    /// nothing left to recover.
    fn mark_saved(&mut self) {
        self.lefa.forget_saved_hash();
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
                    "" => tf("Shot {n}", &[("n", &(self.shots.len() + 1))]),
                    typed => typed.to_owned(),
                };
                self.shots.push(self.current_shot(name));
                self.touched();
                self.photo_draft.shot_name.clear();
                self.photo_draft.renaming = None;
                self.status = plural(self.shots.len(), "Saved {n} shot.", "Saved {n} shots.");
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
                    copy.name = tf("{name} copy", &[("name", &shot.name)]);
                    // A copy has no image of its own yet, and the project
                    // still has the one hero shot.
                    copy.taken = None;
                    copy.hero = false;
                    self.shots.insert(index + 1, copy);
                    self.touched();
                }
            }
            ShotAction::Variant(index) => {
                // The same picture to change one thing in: same camera, and
                // the camera locked so that it stays the same picture.
                if let Some(shot) = self.shots.get(index) {
                    let mut copy = shot.clone();
                    copy.name = tf("{name} variant", &[("name", &shot.name)]);
                    copy.taken = None;
                    copy.hero = false;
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
                    self.status = tf("Deleted {name}.", &[("name", &gone.name)]);
                }
            }
            ShotAction::Hero(index) => {
                let Some(shot) = self.shots.get(index) else { return };
                let (name, was) = (shot.name.clone(), shot.hero);
                litor_photo::set_hero(&mut self.shots, (!was).then_some(index));
                self.touched();
                self.status = if was {
                    tf("{name} is no longer the hero shot.", &[("name", &name)])
                } else {
                    tf("{name} is the hero shot.", &[("name", &name)])
                };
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

                // Visibility and the pose, for PHOTO only: the model's own
                // hidden parts and the pose BUILD and POSE show stay as they
                // are (see `p1photo::Look`). Both are matched by part rather
                // than by index, so a shot survives the model being edited
                // under it — and says how much of it did not.
                let lost = self.apply_look(&shot);
                self.status = if lost > 0 {
                    tf("Applied {name} — {lost} joints no longer exist.", &[("name", &shot.name), ("lost", &lost)])
                } else {
                    tf("Applied {name}.", &[("name", &shot.name)])
                };
            }
        }
    }

    /// The picture as it stands right now, as a shot.
    fn current_shot(&self, name: String) -> litor_photo::Shot {
        // **Where the viewport stands, not where the scene last heard it
        // stood.** The scene catches up with the orbit camera once a frame,
        // so a shot made in the same frame as a load or a framing kept the
        // camera from before it — and its thumbnail was a close-up of
        // nothing, almost blank white. A camera typed into the panel and not
        // yet taken up is still the scene's to give.
        let mut scene = self.scene;
        if scene.camera == self.camera_written {
            scene.camera = self.camera.to_photo_camera();
        }
        litor_photo::Shot {
            name,
            scene,
            // What PHOTO shows: an applied shot's look where it still holds.
            pose: match self.look_pose() {
                Some(angles) => angles.to_vec(),
                None => self
                    .pose
                    .turned_joints()
                    .filter_map(|(id, angles)| Some((self.rig.joint(id)?.parts, angles)))
                    .collect(),
            },
            hidden: match self.look_hidden() {
                Some(hidden) => hidden.iter().copied().collect(),
                None => self.workspace.model().iter().filter(|i| i.hidden).map(|i| i.id).collect(),
            },
            stage: (!self.stage.is_plain() || self.stage.camera_locked).then(|| self.stage.clone()),
            taken: None,
            hero: false,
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
                let r = self.shift_selection(d);
                self.report(r, t("Moved."));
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
                // A hose turns once, whole, however many of its segments
                // are selected.
                let mut turned = std::collections::HashSet::new();
                for id in ids {
                    if turned.contains(&id) {
                        continue;
                    }
                    turned.extend(self.workspace.model().whole(&[id]));
                    let _ = self.workspace.turn_part(&self.catalog, id, turn);
                }
                self.status = tf("Turned to {deg}°.", &[("deg", &(quarters * 90))]);
            }
        }
    }

    /// Take hold of a gizmo handle. With `clone` (Alt held), a copy of the
    /// selection is made where it stands and the drag carries the copy.
    fn gizmo_grab(&mut self, handle: Handle, ray: &pick::Ray, clone: bool) {
        let Some(g) = self.gizmo() else { return };
        let Some(grab) = self.gizmo_reading(handle, ray, g.centre, g.axis, g.axes) else { return };
        // Read before a copy takes the selection: the connector is the
        // original's, and the copy stands exactly on it.
        let about = if handle == Handle::Ring { self.connector_turn() } else { None };
        let clone_of = match clone {
            true => match self.clone_selection() {
                Some(originals) => Some(originals),
                None => return,
            },
            false => None,
        };
        // About a joint, what is held to the selection turns with it; a copy
        // is only the copy.
        let ids = match (about.is_some(), clone_of.is_none()) {
            (true, true) => self.turn_parts(),
            _ => self.selection.iter().collect(),
        };
        let Some(from) = self.drag_from(&ids, clone_of.is_none()) else { return };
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
            about,
            axes: g.axes,
            ring_axis: g.axis,
            floor: None,
            clone_of,
        });
    }

    /// Where every selected part is as a drag begins, or `None` when there
    /// is nothing to drag. `guard`: refuse, and say so once, when a part is
    /// locked — a copy is never locked, so a clone skips it.
    fn drag_from(&mut self, ids: &[PartInstanceId], guard: bool) -> Option<Vec<(PartInstanceId, litor_model::Placement)>> {
        let model = self.workspace.model();
        let from: Vec<_> = ids.iter().filter_map(|id| model.get(*id).map(|i| (*id, i.placement))).collect();
        if from.is_empty() {
            return None;
        }
        // Said once, on the grab, rather than on every frame of a drag that
        // cannot move anything.
        let ids: Vec<PartInstanceId> = from.iter().map(|(id, _)| *id).collect();
        if guard && let Err(e) = self.workspace.guard(&ids, true) {
            self.status = blocked(&e);
            return None;
        }
        Some(from)
    }

    /// Take hold of the selection by a part and drag it across the ground
    /// plane through `at`, in grid steps. With `clone` (Alt-drag) a copy of
    /// the selection is made where it stands and the copy is what moves;
    /// without it the parts themselves move. Returns whether a drag began.
    fn floor_grab(&mut self, at: Vec3, clone: bool) -> bool {
        let originals = match clone {
            true => match self.clone_selection() {
                Some(originals) => Some(originals),
                None => return false,
            },
            false => None,
        };
        let ids: Vec<PartInstanceId> = self.selection.iter().collect();
        let Some(from) = self.drag_from(&ids, originals.is_none()) else { return false };
        let pivot = Pos::new(at.x.round() as i32, at.y.round() as i32, at.z.round() as i32);
        self.gizmo_drag = Some(GizmoDrag {
            handle: Handle::Floor,
            grab: 0.0,
            pivot,
            from,
            applied: 0,
            about: None,
            axes: [Vec3::X, Vec3::Y, Vec3::Z],
            ring_axis: Vec3::Y,
            floor: Some((at, (0, 0))),
            clone_of: originals,
        });
        self.status = match clone {
            true => t("Copying · drag it clear and let go · Esc cancels"),
            false => t("Moving · let go to put it down · Esc cancels"),
        }
        .into();
        true
    }

    /// A copy of the selection, made where it stands and selected in its
    /// place, for a drag to carry off. Returns the parts it was copied from,
    /// or `None`, said in the status bar, when no copy could be made.
    ///
    /// The copy sits in the originals until the drag takes it off them, so
    /// it is let in whatever the collision setting; the drag is held to the
    /// setting from its first step, and a copy that never leaves is taken
    /// back ([`Self::abandon_clone`]).
    fn clone_selection(&mut self) -> Option<Vec<PartInstanceId>> {
        let originals: Vec<PartInstanceId> = self.selection.iter().collect();
        let clip = litor_build::clip::Clip::capture(self.workspace.model(), originals.iter().copied());
        if clip.is_empty() {
            return None;
        }
        let at = self.landing(Pos::new(0, 0, 0));
        self.workspace.set_allow_overlap(true);
        let made = self.workspace.paste(&self.catalog, &clip, at);
        self.workspace.set_allow_overlap(self.settings.build.collision != crate::settings::Collision::Prevent);
        match made {
            Ok(ids) => {
                self.selection.clear();
                self.selection.extend(ids.iter().copied());
                Some(originals)
            }
            Err(e) => {
                self.status = blocked(&e);
                None
            }
        }
    }

    /// A copy whose drag never left the originals: take it away again,
    /// leaving nothing to undo, and give the originals the selection back.
    fn abandon_clone(&mut self, originals: Vec<PartInstanceId>) {
        self.workspace.retract(&self.catalog);
        self.selection.clear();
        self.selection.extend(originals);
    }

    /// Where the cursor is along the handle: LDU for an axis, radians for the
    /// ring.
    fn gizmo_reading(&self, handle: Handle, ray: &pick::Ray, centre: Vec3, ring_axis: Vec3, axes: [Vec3; 3]) -> Option<f32> {
        match handle {
            Handle::Axis(index) => {
                let axis = axes[index];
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
            Handle::Floor => None,
            Handle::Ring => {
                // Around the ring's own axis: about +Y this is the angle of
                // the cursor from +Z towards +X, as it always was.
                let (u, v) = viewport_chrome::ring_basis(ring_axis);
                let hit = plane_hit(ray, centre, ring_axis)?;
                let d = hit - centre;
                Some(d.dot(v).atan2(d.dot(u)))
            }
        }
    }

    /// Follow the cursor, quantised to the grid.
    fn gizmo_drag_to(&mut self, ray: &pick::Ray) {
        let Some(drag) = self.gizmo_drag.clone() else { return };
        if let Some((at, now)) = drag.floor {
            return self.floor_drag_to(&drag, ray, at, now);
        }
        let Some(g) = self.gizmo() else { return };
        let pivot = Vec3::new(drag.pivot.x as f32, drag.pivot.y as f32, drag.pivot.z as f32);
        let (pivot, ring_axis) = match drag.about {
            Some(about) => (about.at, about.axis),
            None => (pivot, drag.ring_axis),
        };
        let Some(now) = self.gizmo_reading(drag.handle, ray, pivot, ring_axis, drag.axes) else { return };

        let steps = match drag.handle {
            Handle::Axis(index) => {
                // The same increment the arrow keys use, so the two ways of
                // moving a part agree.
                let (across, up) = self.nudge_step();
                let step = if index == 1 { up as f32 } else { across as f32 };
                let fine = self.fine_drag;
                quantise(now - drag.grab, if fine { 1.0 } else { step })
            }
            Handle::Ring => match drag.about {
                // A connector turns by its own kind's step; a free one
                // follows the cursor until Shift snaps it.
                Some(about) => about.units(wrap_angle(now - drag.grab), self.connector_pivot.shift),
                None => quantise(now - drag.grab, self.tool_options.step.drag_radians()),
            },
            // `floor_drag_to`'s, above.
            Handle::Floor => return,
        };
        let _ = g;
        if steps == drag.applied {
            return;
        }

        let moves = self.gizmo_placements(&drag, steps);
        // A turn is not blamed for what its parts already ran into, nor for
        // the joint it turns on.
        let previewed = match drag.handle {
            Handle::Ring => self.workspace.preview_turn(&self.catalog, &moves),
            _ => self.workspace.preview_transform(&self.catalog, &moves),
        };
        match previewed {
            Ok(()) => {
                if let Some(d) = self.gizmo_drag.as_mut() {
                    d.applied = steps;
                }
            }
            // Never fight the cursor: the parts stay where they last fitted
            // and the status bar says why they stopped.
            Err(e) => match (drag.about, &e) {
                (Some(about), BuildError::Collision(ids)) => {
                    let at = drag.applied as f32 * about.unit();
                    self.connector_blocked(ids, Some(at));
                }
                _ => self.status = blocked(&e),
            },
        }
    }

    /// A part dragged across the ground: whole grid steps along X and Z, a
    /// single LDU with Shift held.
    fn floor_drag_to(&mut self, drag: &GizmoDrag, ray: &pick::Ray, at: Vec3, now: (i32, i32)) {
        let Some(hit) = plane_hit(ray, at, Vec3::Y) else { return };
        let (across, _) = self.nudge_step();
        let step = if self.fine_drag { 1 } else { across };
        let d = hit - at;
        let to = (quantise(d.x, step as f32) * step, quantise(d.z, step as f32) * step);
        if to == now {
            return;
        }
        let shift = Pos::new(to.0, 0, to.1);
        let moves: Vec<_> = drag
            .from
            .iter()
            .map(|(id, was)| {
                let to = match *was {
                    litor_model::Placement::Grid { pos, orient } => litor_model::Placement::Grid { pos: pos + shift, orient },
                    other => litor_model::Placement::from_transform(other.transform().translated(shift.to_vec3())),
                };
                (*id, to)
            })
            .collect();
        match self.workspace.preview_transform(&self.catalog, &moves) {
            Ok(()) => {
                if let Some(d) = self.gizmo_drag.as_mut() {
                    d.floor = Some((at, to));
                }
            }
            Err(e) => self.status = blocked(&e),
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
                        // Along the arrow as the drag began: the world's, or
                        // the part's own. A grid part's own axes are lattice
                        // directions, so it stays on the grid either way.
                        let d = drag.axes[index] * (steps * step) as f32;
                        let whole = (d - d.round()).abs().max_element() < 1e-4;
                        match *was {
                            litor_model::Placement::Grid { pos, orient } if whole => {
                                let d = d.round();
                                litor_model::Placement::Grid { pos: pos + Pos::new(d.x as i32, d.y as i32, d.z as i32), orient }
                            }
                            other => litor_model::Placement::from_transform(other.transform().translated(d)),
                        }
                    }
                    // Moved by `floor_drag_to`, never by steps.
                    Handle::Floor => *was,
                    Handle::Ring if drag.about.is_some() => {
                        // About the connector, exactly where it is: a hinge's
                        // pin is not at whole LDU, and rounding it would
                        // walk the part off its own hinge.
                        let about = drag.about.expect("guarded");
                        let angle = steps as f32 * about.unit();
                        litor_build::pivot::turned_about(*was, about.at, about.axis, angle)
                    }
                    Handle::Ring => {
                        // Steps of the option bar's angle about the frozen
                        // pivot, so a group turns as a group rather than each
                        // part on its own origin. Whole quarter turns land
                        // back on the grid exactly; anything finer leaves it.
                        let angle = steps as f32 * self.tool_options.step.drag_radians();
                        let at = Vec3::new(pivot.x as f32, pivot.y as f32, pivot.z as f32);
                        litor_build::pivot::turned_about(*was, at, drag.ring_axis, angle)
                    }
                };
                (*id, to)
            })
            .collect()
    }

    /// Put everything back where the drag found it.
    fn gizmo_cancel(&mut self) {
        let Some(drag) = self.gizmo_drag.take() else { return };
        self.guides.clear();
        if drag.moved() {
            let back: Vec<_> = drag.from.clone();
            let _ = self.workspace.preview_transform(&self.catalog, &back);
        }
        // A copy goes with the drag that made it.
        if let Some(originals) = drag.clone_of {
            self.abandon_clone(originals);
        }
        self.status = t("Drag cancelled.").into();
    }

    /// The mouse came up: this is the moment the gesture becomes history.
    ///
    /// A copy and the drag that carried it are one undo step; a copy that
    /// never left the originals is not kept.
    fn gizmo_release(&mut self) {
        let Some(drag) = self.gizmo_drag.take() else { return };
        if !drag.moved() {
            if let Some(originals) = drag.clone_of {
                self.abandon_clone(originals);
                self.status = t("Nothing copied · drag the copy clear of where it started").into();
            }
            return;
        }
        let depth = self.workspace.history().depth();
        self.workspace.record_transform(&drag.from);
        let n = drag.from.len();
        if drag.clone_of.is_some() {
            if self.workspace.history().depth() == depth + 1 {
                self.workspace.fold_history(2);
            }
            self.status = plural(n, "Copied {n} part here.", "Copied {n} parts here.");
            return;
        }
        self.status = match drag.handle {
            Handle::Ring if drag.about.is_some() => self.connector_turned_line(n, drag.applied),
            Handle::Ring => plural(n, "Turned {n} part.", "Turned {n} parts."),
            Handle::Axis(_) | Handle::Floor => plural(n, "Moved {n} part.", "Moved {n} parts."),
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
        self.status = tf("{n} parts selected.", &[("n", &ids.len())]);
    }

    /// Take a copy of the selection, and put it on the system clipboard as
    /// LDraw text.
    fn copy_selection(&mut self) {
        self.clipboard = litor_build::clip::Clip::capture(self.workspace.model(), self.selection.iter());
        if !self.clipboard.is_empty() {
            self.clip_text = Some(self.clipboard.ldraw_text(&self.catalog));
        }
        self.status = match self.clipboard.len() {
            0 => t("Nothing to copy.").into(),
            n => plural(n, "Copied {n} part.", "Copied {n} parts."),
        };
    }

    /// Put a copy of `clip` into the model, shifted by `offset`, and select it.
    ///
    /// The step is the one being built in, not the one the originals came
    /// from: a roof copied out of step 2 and pasted while working in step 14
    /// belongs to step 14, and preserving the original would scatter one copy
    /// across the build order. The assembly in focus wins for the same reason.
    fn paste_parts(&mut self, clip: &litor_build::clip::Clip, offset: Pos) {
        if clip.is_empty() {
            self.status = t("Nothing to paste.").into();
            return;
        }
        let at = self.landing(offset);
        match self.workspace.paste(&self.catalog, clip, at) {
            Ok(ids) => {
                self.selection.clear();
                self.selection.extend(ids.iter().copied());
                self.status = plural(ids.len(), "Pasted {n} part.", "Pasted {n} parts.");
            }
            Err(e) => self.status = blocked(&e),
        }
    }

    /// Where a copy lands: `offset` from its original, in the step being
    /// built in and the assembly in focus (see [`Self::paste_parts`]).
    fn landing(&self, offset: Pos) -> litor_build::clip::Landing {
        let step = match self.settings.steps.add_to {
            crate::settings::AddTo::CurrentStep => self.current_step,
            crate::settings::AddTo::LastStep => self.workspace.model().last_step(),
        };
        let submodel = self.active_submodel.unwrap_or(litor_model::SubmodelId::ROOT);
        litor_build::clip::Landing { offset: offset.to_vec3(), step, submodel }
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

    /// Write a copy's text onto the system clipboard. A frame late at most:
    /// Copy is a command, and commands run where no context is to hand.
    fn flush_clip_text(&mut self, ctx: &egui::Context) {
        if let Some(text) = self.clip_text.take() {
            ctx.copy_text(text);
        }
    }

    fn paste_clipboard(&mut self) {
        let clip = std::mem::take(&mut self.clipboard);
        let offset = self.paste_offset();
        self.paste_parts(&clip, offset);
        self.clipboard = clip;
    }

    /// Paste here: the copy seated where `ray` points, one of its parts
    /// going on as that part would if it were being placed there — turned
    /// to meet the joint when Preferences › Build lets a part turn — and the
    /// rest of the copy moved with it. One undo step; refused whole under
    /// Prevent, as a paste is. With the pointer on nothing, says so.
    pub(super) fn paste_here(&mut self, ray: Option<litor_build::Ray>) {
        if self.clipboard.is_empty() {
            self.status = t("Nothing to paste.").into();
            return;
        }
        let Some(ray) = ray else {
            self.status = t("Point at where the copy goes, then paste it there.").into();
            return;
        };
        let clip = std::mem::take(&mut self.clipboard);
        let at = self.landing(Pos::new(0, 0, 0));
        let may_turn = self.settings.build.rotate_to_connector;
        let made = self.workspace.paste_here(&self.catalog, &clip, &ray, may_turn, at.step, at.submodel);
        self.clipboard = clip;
        match made {
            Some(Ok(ids)) => {
                self.selection.clear();
                self.selection.extend(ids.iter().copied());
                self.status = plural(ids.len(), "Pasted {n} part here.", "Pasted {n} parts here.");
            }
            Some(Err(e)) => self.status = blocked(&e),
            None => self.status = t("Point at where the copy goes, then paste it there.").into(),
        }
    }

    fn duplicate_selection(&mut self) {
        // Deliberately not through the clipboard: clobbering what somebody
        // copied because they pressed Duplicate is a small betrayal.
        let clip = litor_build::clip::Clip::capture(self.workspace.model(), self.selection.iter());
        let offset = self.paste_offset();
        self.paste_parts(&clip, offset);
    }

    fn hide_selection(&mut self) {
        let ids: Vec<PartInstanceId> = self.selection.iter().collect();
        let n = self.workspace.set_hidden(&ids, true);
        // A selection you cannot see is a trap: the gizmo would sit on
        // nothing and Delete would take parts that are not on screen.
        self.selection.clear();
        self.status = plural(n, "Hid {n} part. View, Show all brings it back.", "Hid {n} parts. View, Show all brings them back.");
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
        self.status = plural(n, "Hid {n} part around the selection.", "Hid {n} parts around the selection.");
    }

    fn delete_selection(&mut self) {
        let ids: Vec<PartInstanceId> = self.selection.iter().collect();
        if ids.is_empty() {
            return;
        }
        // A locked part stays, and stays selected, so it is plain what was
        // left and why.
        let locked = self.workspace.model().locked_among(ids.iter().copied());
        self.selection.clear();
        self.selection.extend(locked.iter().copied());
        let n = self.workspace.remove_parts(&self.catalog, &ids);
        self.status = if locked.is_empty() {
            plural(n, "Deleted {n} part.", "Deleted {n} parts.")
        } else {
            tf(
                "Deleted {n} · {kept} locked, left as they are. Unlock them to delete them.",
                &[("n", &n), ("kept", &locked.len())],
            )
        };
    }

    /// Lock the selection against editing, or unlock it when all of it is
    /// locked already. One undo step either way; the selection stays, since
    /// a locked part is still for looking at.
    pub(super) fn toggle_lock_selection(&mut self) {
        let ids: Vec<PartInstanceId> = self.selection.iter().collect();
        let model = self.workspace.model();
        if !ids.is_empty() && model.locked_among(ids.iter().copied()).len() == ids.len() {
            let n = self.workspace.set_parts_locked(&ids, false);
            let still = self.workspace.model().locked_among(ids.iter().copied()).len();
            self.status = if still > 0 && n == 0 {
                t("Locked with its submodel. Unlock the submodel in Structure.").to_owned()
            } else if still > 0 {
                tf("Unlocked {n} · {still} stay locked with their submodel. Unlock it in Structure.", &[("n", &n), ("still", &still)])
            } else {
                plural(n, "Unlocked {n} part.", "Unlocked {n} parts.")
            };
        } else {
            let n = self.workspace.set_parts_locked(&ids, true);
            self.status = plural(
                n,
                "Locked {n} part. It can be selected and inspected, not edited.",
                "Locked {n} parts. They can be selected and inspected, not edited.",
            );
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
        let (made_in, asked) = self.part_colours(part);

        // The quick filter: every colour the part can take, or only the ones
        // already in the model. Which of those is narrowed by availability,
        // and what to do when nothing is known, are preferences — they live in
        // Settings ▸ Parts & Colors.
        // Chips, said outright: inside the inspector's popup `kit` would make
        // them menu rows, each the popup's full width, the second pushed off
        // its edge.
        self.chrome.live(ui, |ui| {
            ui.horizontal(|ui| {
                if ui
                    .add(ultima_egui::Chip::new(t("All"), !self.color_filter_model))
                    .tip(t("Every colour the part can take"))
                    .clicked()
                {
                    self.color_filter_model = false;
                }
                if ui
                    .add(ultima_egui::Chip::new(tf("Model ({n})", &[("n", &used.len())]), self.color_filter_model))
                    .tip(t("Only the colours already in this model"))
                    .clicked()
                {
                    self.color_filter_model = true;
                }
            });
        });
        if self.settings.parts.only_part_colors && made_in.is_none() {
            match (asked, self.settings.parts.unknown_colors) {
                (bricklink::Note::Asking, _) => ui::empty_note(ui, t("Asking BrickLink which colours this part comes in…")),
                (bricklink::Note::Unreachable, crate::settings::UnknownColors::ShowAll) => {
                    ui::empty_note(ui, t("BrickLink's colour list can't be reached; showing all."))
                }
                (_, crate::settings::UnknownColors::ShowAll) => {
                    ui::empty_note(ui, t("No colour data for this part; showing all."))
                }
                (_, crate::settings::UnknownColors::Hide) => {
                    ui::empty_note(ui, t("No colour data for this part."))
                }
            }
        } else if let Some((_, source)) = &made_in {
            match source {
                litor_parts::availability::Source::Variant => {
                    ui::empty_note(ui, t("Colours taken from this part's base number."))
                }
                litor_parts::availability::Source::BrickLink => {
                    ui::empty_note(ui, t("The colours BrickLink sells this part in."))
                }
                litor_parts::availability::Source::Exact => {}
            }
        }
        // Typed words find a colour by its name, its code or a Korean word
        // for it; the swatches below are in rainbow order.
        crate::ui::parts::search_field(ui, &mut self.colour_query, &t("Search colours"), "");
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
        let mut offered: Vec<&litor_parts::PaletteColor> = self
            .catalog
            .palette()
            .iter()
            .filter(|entry| limit.as_ref().is_none_or(|codes| codes.contains(&entry.code)))
            .filter(|entry| entry.matches(&self.colour_query))
            .collect();
        offered.sort_by_key(|entry| entry.rainbow_key());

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
                None => tf("All ({n})", &[("n", &total)]),
                Some(group) => {
                    let count = groups.iter().find(|(g, _)| *g == group).map_or(0, |(_, n)| *n);
                    format!("{} ({count})", t(group.label()))
                }
            };
            kit::ComboBox::from_id_salt("color_group")
                .selected_text(RichText::new(selected).size(crate::theme::text::LABEL))
                .width(ui.available_width())
                .show_ui(ui, |ui| {
                    kit::selectable_value(ui, &mut self.color_group, None, tf("All ({n})", &[("n", &total)]));
                    for (group, count) in &groups {
                        kit::selectable_value(ui, 
                            &mut self.color_group,
                            Some(*group),
                            format!("{} ({count})", t(group.label())),
                        );
                    }
                });
            // A group the part has none of is not silently swapped for
            // another: the picker says so and falls back to what it does have.
            if self.color_group.is_some() && chosen.is_none() {
                ui::empty_note(ui, t("This part has none of that group; showing all its colours."));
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
                    if response.tip(entry.tooltip()).clicked() {
                        pick_color = Some(entry.code);
                    }
                }
            });
        });

        if let Some(code) = pick_color {
            self.choose_color(code);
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
                weight += litor_build::analyze::effective_weight_g(self.workspace.model(), &*self.catalog, inst.part);
            }
            self.step_totals = Some((key, (parts, weight)));
        }
        self.step_totals.map(|(_, totals)| totals).unwrap_or((0, 0.0))
    }

    /// A quarter turn: of the selection when there is one, of the part about
    /// to be placed otherwise.
    fn rotate(&mut self, back: bool) {
        let rot = if back { self.active_orient.yaw_ccw() } else { self.active_orient.yaw_cw() };
        self.active_orient = rot;
        if let Some(id) = self.selection.primary() {
            let turn = if back { Orientation::IDENTITY.yaw_ccw() } else { Orientation::IDENTITY.yaw_cw() };
            let r = self.workspace.turn_part(&self.catalog, id, turn);
            self.report(r, t("Rotated."));
        } else {
            self.status = tf("Placing at {rotation}.", &[("rotation", &rot.label())]);
        }
    }

    // -- viewport ------------------------------------------------------------

    /// Point the renderer at the open workspace.
    ///
    /// BUILD wants a measured grid and no shadow: it is a drawing to work on.
    /// PHOTO wants the opposite — a seamless sweep, a cast shadow and no
    /// construction lines at all.
    fn configure_renderer(&mut self) {
        // Free when it has not changed; the pipelines are made again when it has.
        self.renderer.set_samples(if self.settings.viewport.smooth_edges { litor_render::DEFAULT_SAMPLES } else { 1 });
        match self.tab {
            // BUILD, POSE and ANALYZE all want a drawing to work on.
            Tab::Build | Tab::Pose | Tab::Analyze | Tab::Instructions => {
                self.renderer.set_show_grid(self.settings.viewport.show_grid);
                self.renderer.set_show_backdrop(false);
                let (mode, edges) = self.settings.viewport.display.render();
                self.renderer.set_display_mode(mode);
                self.renderer.set_show_edges(edges || self.settings.viewport.show_edges);
                let [r, g, b] = theme::viewport::ground();
                self.renderer.set_clear_color(wgpu::Color { r, g, b, a: 1.0 });
                self.renderer.set_grid_colors(theme::viewport::grid());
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
                // A photograph is never drawn as wires or see-through.
                self.renderer.set_display_mode(litor_render::DisplayMode::Shaded);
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
        // A Tab stop, so the arrow keys can reach the model: say what it is.
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Canvas, true, t("Viewport")));

        // In PHOTO the render target is the *photograph*, not the window: the
        // frame is whatever shape the chosen aspect ratio asks for, centred,
        // with the rest of the viewport dimmed away.
        let frame = if self.tab.is_photo() {
            photo::frame_rect(photo::frame_area(rect), self.scene.aspect)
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
        // The viewport as the screen has it, for Save viewport image's
        // "Viewport size": not lowered with dynamic resolution.
        self.viewport_image.viewport_px = (
            ((frame.width() * ui.ctx().pixels_per_point()).round() as u32).max(1),
            ((frame.height() * ui.ctx().pixels_per_point()).round() as u32).max(1),
        );
        let ppp = ui.ctx().pixels_per_point() * self.frame_clock.scale;
        let (pw, ph) = (((frame.width() * ppp) as u32).max(1), ((frame.height() * ppp) as u32).max(1));
        if self.renderer.resize(&self.device, pw, ph) {
            self.register_viewport_texture();
        }
        // A model just loaded is framed at the size the viewport really has,
        // until the docks around it stop moving. In points, so dynamic
        // resolution changing the pixels does not keep it going.
        if let Some(last) = self.reframe {
            let size = (frame.width().round() as u32, frame.height().round() as u32);
            if !self.camera_locked() {
                self.frame_model();
            }
            self.reframe = (last != size).then_some(size);
        }

        let aspect = pw as f32 / ph.max(1) as f32;
        // A part dragged off the Parts tab: placed if let go over the model.
        self.tile_drag_frame(ui, &response, frame, aspect);
        self.handle_input(ui, &response, frame, aspect);
        self.renderer
            .set_detail_scale(self.camera.pixels_per_ldu(ph as f32));

        let view_proj = self.camera.view_projection(aspect);
        let placement = self.cursor_placement(&response, rect, view_proj);

        self.sync_gpu(view_proj, placement);

        // The Animation tab's turntable preview draws from where the frame
        // under its slider has gone round to; the camera itself stays put.
        let shown = self.anim_preview_camera().unwrap_or(self.camera);
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("litor.frame") });
        self.renderer.render(
            &self.queue,
            &mut encoder,
            litor_render::CameraView {
                view_proj: shown.view_projection(aspect),
                eye: shown.shading_eye(),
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
            self.photo_overlay(ui, frame);
        }
        // Off unless View › Mouse hints asks for it: the tools say what a
        // click does, and a sentence always under the model is clutter.
        if self.settings.viewport.show_hints {
            ui::help::paint_strip(ui.painter(), rect, self.viewport_mode(), &self.mouse_scheme());
        }
        self.snap_chip(ui.ctx(), frame, view_proj, placement);
        self.connector_overlay(ui.painter(), frame, view_proj);
        self.measure_overlay(ui.painter(), frame, view_proj);
        self.bend_overlay(ui.painter(), frame, view_proj);
        self.guides_overlay(ui.ctx(), ui.painter(), frame, view_proj);
        self.analyze_overlay(ui.painter(), frame, view_proj);
        self.feedback_overlay(ui, frame, view_proj);
        self.viewport_chrome(ui.ctx(), rect);
        // The box being dragged around parts. Painted over the viewport
        // rather than pushed through the renderer: it is a screen rectangle,
        // it lives for one gesture, and the overlay is for things in the
        // model. It is a selection being made, so it is the accent.
        if let Some((from, _)) = self.marquee
            && let Some(to) = self.last_pointer
        {
            let painter = ui.painter();
            let box_rect = egui::Rect::from_two_pos(from, to);
            painter.rect_filled(box_rect, 0.0, theme::accent().gamma_multiply(0.12));
            painter.rect_stroke(
                box_rect,
                0.0,
                egui::Stroke::new(1.0, theme::accent()),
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
            Tab::Build => match self.tool {
                Tool::Place => Viewport::BuildPlace,
                Tool::Paint => Viewport::BuildPaint,
                Tool::Delete => Viewport::BuildDelete,
                Tool::Measure => Viewport::BuildMeasure,
                Tool::Select | Tool::Move | Tool::Rotate => Viewport::BuildSelect,
            },
            Tab::Pose if self.pose_draft.ik_armed.is_some() => Viewport::PoseReach,
            Tab::Pose => Viewport::Pose,
            Tab::Analyze | Tab::Instructions => Viewport::Analyze,
            Tab::Photo if self.camera_locked() => Viewport::PhotoLocked,
            Tab::Photo => Viewport::Photo,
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
        let mouse = self.mouse_scheme();
        let mut open = true;
        egui::Window::new(t("Keyboard and mouse"))
            .open(&mut open)
            .default_width(560.0)
            .collapsible(false)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().max_height(520.0).show(ui, |ui| ui::help::reference(ui, &mouse));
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
        // A tile dragged here has the pointer's hover; the viewport asks.
        let pos = response.hover_pos().or_else(|| self.tile_drag_pointer(response))?;
        let ray = self.ray_at(pos, rect, view_proj);
        self.pointer_ray = Some(ray);

        self.hover = self.pick_at(&ray).map(|h| h.id);

        if self.tab != Tab::Build || self.tool != Tool::Place {
            self.preview_orient = None;
            self.preview_exact = None;
            self.snap_joints = 0;
            self.keep_slide(None);
            return None;
        }
        let found = self.placement_for(&ray);
        self.preview_orient = found.as_ref().and_then(|(_, orient, ..)| *orient);
        self.preview_exact = found.as_ref().and_then(|(.., exact)| *exact).filter(|e| e.is_off_lattice());
        self.snap_joints = found.as_ref().map_or(0, |(_, _, joints, ..)| *joints);
        self.keep_slide(found.as_ref().and_then(|(_, _, _, joint, _)| *joint));
        found.map(|(p, ..)| p)
    }

    /// What the cursor is over, tested against the parts' real geometry.
    ///
    /// Selection and placement ask different questions and get different
    /// answers on purpose. Selection asks *which brick is under the cursor*,
    /// and a box is a poor stand-in for a brick — see [`pick::pick_exact`].
    /// Placement asks *which face am I stacking onto*, and a box has six faces
    /// where a mesh has ten thousand triangles that happen to point upward.
    fn pick_at(&self, ray: &pick::Ray) -> Option<pick::Hit> {
        // Through the workspace's tree rather than a scan of the model: this
        // runs every frame the cursor moves.
        self.workspace.pick_exact_where(
            &self.catalog,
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
    ///
    /// Then how many connectors seat and the joint they make, for the snap
    /// chip, 0 and none on the grid; and where a snap puts the part
    /// exactly, which is off the grid by a fraction of an LDU when the
    /// part's connectors are ([`litor_build::SnapPlacement::exact`]).
    #[allow(clippy::type_complexity)]
    fn placement_for(
        &self,
        ray: &pick::Ray,
    ) -> Option<(litor_build::Placement, Option<Orientation>, usize, Option<litor_build::SnapJoint>, Option<litor_model::Placement>)> {
        if self.settings.build.snap {
            // The rotation the builder chose comes first. Only when nothing in
            // reach will take the part that way is it allowed to turn itself —
            // which is what a pin going into a sideways hole needs, and what
            // the Connect tool used to be a whole mode for. Whether it may
            // turn at all is Settings ▸ Build. Slid along an axle by Left
            // and Right, the slide goes with it.
            if let Some(snap) = self.workspace.resolve_snap_turning(
                &self.catalog,
                ray,
                self.active_part,
                self.active_orient,
                self.settings.build.rotate_to_connector,
                self.place_slide,
            ) {
                return Some((
                    litor_build::Placement { pos: snap.pos, valid: snap.valid, supported: true },
                    Some(snap.orient),
                    snap.joints,
                    snap.joint,
                    Some(snap.exact),
                ));
            }
        }
        if !self.settings.build.fallback_to_grid && self.settings.build.snap {
            return None;
        }
        self.workspace
            .resolve_placement(&self.catalog, ray, self.active_part, self.active_orient)
        .map(|p| (p, None, 0, None, None))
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
        // A hose caught by one segment is caught whole.
        self.selection.extend(self.workspace.model().whole(&caught));
        self.status = match self.selection.len() {
            0 => t("Nothing in the box.").into(),
            n => tf("{n} parts selected.", &[("n", &n)]),
        };
    }

    /// The mouse scheme as the viewport reads it: the preset, its orbit drag
    /// doing what the orbit style says. A photograph keeps a turntable's
    /// camera whatever the style: a shot is saved as a yaw and a pitch, and
    /// what the viewport shows is what the picture will be.
    fn mouse_scheme(&self) -> crate::mouse::MouseScheme {
        let style = if self.tab.is_photo() { crate::mouse::OrbitStyle::Turntable } else { self.settings.general.orbit };
        self.settings.general.mouse.scheme().with_orbit(style)
    }

    /// Stand a tumbled camera upright, easing there rather than jumping.
    fn level_horizon(&mut self) {
        if self.camera_locked() {
            self.status = t("The camera is locked — untick Camera lock in Photo to move it.").into();
            return;
        }
        if !self.camera.needs_level() {
            self.camera_glide = None;
            self.status = t("The horizon is level.").into();
            return;
        }
        self.camera_glide = Some(self.camera.level_target());
        self.status = t("Levelling the horizon.").into();
    }

    /// One frame of the camera's own easing, and the turntable's claim on a
    /// view it could not have made: where the orbit style (or the workspace)
    /// is a turntable and the camera is tumbled, it settles upright.
    fn ease_camera(&mut self, ctx: &egui::Context) {
        let turntable = self.mouse_scheme().orbit_style == crate::mouse::OrbitStyle::Turntable;
        if turntable && self.camera_glide.is_none() && self.camera.is_tumbled() {
            if self.camera.needs_level() {
                self.camera_glide = Some(self.camera.level_target());
            } else {
                // Upright already, only still in the tumbling's form.
                self.camera.set_upright(self.camera.yaw, self.camera.pitch);
            }
        }
        // Something else put the camera somewhere (a saved view, a preset):
        // that is where it is, and the easing is not going to drag it away.
        if self.camera_glide.is_some() && !self.camera.is_tumbled() {
            self.camera_glide = None;
        }
        let Some((yaw, pitch)) = self.camera_glide else { return };
        let goal = crate::camera::upright(yaw, pitch);
        let dt = ctx.input(|i| i.stable_dt).clamp(0.0, 0.1);
        let step = (1.0 - (-dt * crate::camera::SETTLE_RATE).exp()).max(0.02);
        let q = self.camera.orientation();
        if q.angle_between(goal) < 2e-3 {
            self.camera.set_upright(yaw, pitch);
            self.camera_glide = None;
        } else {
            self.camera.set_orientation(q.slerp(goal, step));
            ctx.request_repaint();
        }
    }

    fn handle_input(
        &mut self,
        ui: &mut egui::Ui,
        response: &egui::Response,
        rect: egui::Rect,
        aspect: f32,
    ) {
        let (shift, alt, scroll, pinch, held) = ui.input(|i| {
            (
                i.modifiers.shift,
                i.modifiers.alt,
                i.smooth_scroll_delta,
                i.zoom_delta(),
                crate::mouse::Held::from_egui(i.modifiers),
            )
        });
        // What the mouse does to the camera is a preference: the scheme
        // reads the buttons, the keys and the wheel, and says which move.
        let scheme = self.mouse_scheme();
        let scrolled = scheme.scroll(scroll.x, scroll.y, pinch);
        self.ease_camera(ui.ctx());
        let mode = if shift { SelectMode::Toggle } else { SelectMode::Replace };
        self.fine_drag = shift;
        self.alt_held = alt;

        // The gizmo gets first refusal on the primary drag, then the marquee,
        // then the camera. Everything below only runs if nothing above it
        // claimed the gesture.
        let ray_at = |app: &Self, pos: egui::Pos2| app.ray_at(pos, rect, app.camera.view_projection(aspect));
        // Rotate about a connector: a click on one of the part's connectors
        // picks it as the pivot instead of picking a part.
        let connector_click = self.connector_input(response, rect, aspect, shift);
        // A hose being bent: its end handles take the primary drag first.
        if self.tab == Tab::Build && self.bend_input(ui, response, rect, aspect) {
            self.handle_keys(ui);
            return;
        }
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
                self.gizmo_grab(handle, &ray, alt);
            }
        }
        // Alt-drag on a part: a copy of it, or of the selection it is in,
        // follows the pointer across the ground, as Studio's clone does. The
        // plain drag stays the box select.
        if self.tab == Tab::Build
            && alt
            && self.gizmo_drag.is_none()
            && matches!(self.tool, Tool::Select | Tool::Move | Tool::Rotate)
            && response.drag_started_by(egui::PointerButton::Primary)
            && let Some(p) = ui.input(|i| i.pointer.press_origin()).or_else(|| response.interact_pointer_pos())
        {
            let ray = ray_at(self, p);
            if let Some(hit) = self.pick_at(&ray) {
                if !self.selection.contains(hit.id) {
                    self.selection.set_one(Some(hit.id));
                    self.widen_pick(hit.id);
                }
                self.floor_grab(ray.origin + ray.dir * hit.t, true);
            }
        }
        // A plain drag that starts on a part already selected takes hold of
        // it — the selection follows the pointer across the ground, in grid
        // steps, one undo to put it back. Anywhere else the plain drag stays
        // the box select, so a part has to be picked (focused) before it can
        // be carried, and a drag across empty space or an unselected part
        // still draws the box.
        if self.tab == Tab::Build
            && !alt
            && self.gizmo_drag.is_none()
            && self.gizmo_hover.is_none()
            && matches!(self.tool, Tool::Select | Tool::Move)
            && !self.selection.is_empty()
            && response.drag_started_by(egui::PointerButton::Primary)
            && scheme.drag(crate::mouse::Button::Primary, held, false).is_none()
            && let Some(p) = ui.input(|i| i.pointer.press_origin()).or_else(|| response.interact_pointer_pos())
        {
            let ray = ray_at(self, p);
            if let Some(hit) = self.pick_at(&ray)
                && self.selection.contains(hit.id)
            {
                self.floor_grab(ray.origin + ray.dir * hit.t, false);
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

        // Measure: what a click would take, under the pointer.
        if self.tab == Tab::Build && self.tool == Tool::Measure {
            let ray = response.hover_pos().map(|p| ray_at(self, p));
            self.measure_hover(ray, rect.height(), alt);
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
        let marquee_here = self.tab == Tab::Build
            && matches!(self.tool, Tool::Select | Tool::Move | Tool::Rotate)
            && self.gizmo_hover.is_none()
            // A left drag the scheme gives to the camera by name (Cmd + drag in
            // the trackpad's) is the camera's, not a box.
            && scheme.drag(crate::mouse::Button::Primary, held, false).is_none();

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
        if self.camera_locked()
            && (response.dragged() || (response.hovered() && scrolled != crate::mouse::Scroll::Nothing))
        {
            self.status = t("The camera is locked — untick Camera lock in Photo to move it.").into();
            self.handle_keys(ui);
            return;
        }
        // One button is dragging at a time as far as egui tells us; the
        // scheme says what that drag does to the camera. (`marquee_here` is
        // the "drag budget" above: where it holds, the left drag is the box.)
        let camera_move = [
            crate::mouse::Button::Middle,
            crate::mouse::Button::Secondary,
            crate::mouse::Button::Primary,
        ]
        .into_iter()
        .filter(|b| response.dragged_by(b.egui()))
        .find_map(|b| scheme.drag(b, held, !marquee_here));
        let d = response.drag_delta();
        // A hand on the camera ends any easing it was doing by itself.
        if camera_move.is_some() && (d != egui::Vec2::ZERO || scrolled != crate::mouse::Scroll::Nothing) {
            self.camera_glide = None;
        }
        match camera_move {
            Some(crate::mouse::Move::Pan) => self.camera.pan(d.x, d.y, rect.height()),
            Some(crate::mouse::Move::Orbit) if scheme.orbit_style == crate::mouse::OrbitStyle::Free => {
                self.camera.tumble(d.x, d.y)
            }
            Some(crate::mouse::Move::Orbit) => self.camera.orbit(d.x, d.y),
            Some(crate::mouse::Move::Roll) => self.camera.roll_by(d.x),
            Some(crate::mouse::Move::Zoom) => self.camera.zoom(crate::mouse::MouseScheme::zoom_drag(d.y)),
            None => {}
        }

        if response.hovered() {
            match scrolled {
                crate::mouse::Scroll::Nothing => {}
                crate::mouse::Scroll::Zoom(points) => self.camera.zoom(points),
                crate::mouse::Scroll::Pan(x, y) => self.camera.pan(x, y, rect.height()),
            }
        }

        // POSE clicks too: picking a brick there picks its joint, and the
        // rig panel's "hold this part" and "mark" act on the selection. A
        // reference image being measured takes the click first.
        if (matches!(self.tab, Tab::Build | Tab::Pose) || self.feedback_picking())
            && response.clicked()
            && let Some(pos) = response.interact_pointer_pos()
        {
            let ray = self.ray_at(pos, rect, self.camera.view_projection(aspect));
            // Picking the part a LEFA comment should follow takes the click
            // first, in any workspace.
            if self.feedback_pick_click(&ray) {
            } else if !connector_click && !self.reference_click(&ray) {
                self.act_at(pos, rect, aspect, mode);
            }
        }
        // A double-click on a hose takes up its ends to bend it, and on it
        // again while it is being bent puts them down.
        if self.tab == Tab::Build
            && matches!(self.tool, Tool::Select | Tool::Move | Tool::Rotate)
            && response.double_clicked()
            && self.selected_flexible().is_some_and(|f| litor_build::bend::bends(f.kind))
        {
            if self.bend.is_none() {
                self.start_bend();
            } else if self.bend.as_ref().is_some_and(|b| b.drag.is_none()) {
                self.stop_bend();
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
                self.status = tf("Focused at {ldu} LDU.", &[("ldu", &format!("{:.0}", self.scene.dof.focus))]);
            }
        }
        if matches!(self.tab, Tab::Build | Tab::Pose)
            && response.secondary_clicked()
            && let Some(pos) = response.interact_pointer_pos()
        {
            let ray = self.ray_at(pos, rect, self.camera.view_projection(aspect));
            self.context_ray = Some(ray);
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
            self.status = t("Still reading the part library…").into();
            return;
        }
        // Replace colour's eyedropper takes the click.
        if self.eyedrop_colour(hit.map(|h| h.id)) {
            return;
        }
        // Nothing is placed from POSE: a part armed in BUILD waits there.
        let tool = if self.tab == Tab::Pose { Tool::Select } else { self.tool };
        match tool {
            Tool::Place => {
                let Some((p, snapped, _, _, exact)) = self.placement_for(&ray) else {
                    self.status = t("Nothing under the cursor to build on.").into();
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
                // Snapped, exactly where the joint puts it — off the grid by
                // a fraction when the part's connectors are.
                match self.workspace.add_part_placed(
                    &self.catalog,
                    self.active_part,
                    self.active_color,
                    exact.unwrap_or(litor_model::Placement::Grid { pos: p.pos, orient }),
                    match self.settings.steps.add_to {
                        crate::settings::AddTo::CurrentStep => self.current_step,
                        crate::settings::AddTo::LastStep => self.workspace.model().last_step(),
                    },
                ) {
                    Ok(id) => {
                        self.selection.set_one(Some(id));
                        self.guidance_placed(id, snapped.is_some(), p.supported);
                        self.status = if overlapping > 0 {
                            plural(overlapping, "Placed — overlapping {n} part.", "Placed — overlapping {n} parts.")
                        } else {
                            match snapped {
                                Some(_) => tf("Snapped at {at}.", &[("at", &grid_label(p.pos))]),
                                None if p.supported => {
                                    tf("Placed at {at}.", &[("at", &grid_label(p.pos))])
                                }
                                None => t("Placed — unsupported, nothing beneath it.").into(),
                            }
                        };
                    }
                    Err(e) => self.status = blocked(&e),
                }
            }
            Tool::Paint | Tool::Delete => {
                // Alt, read this frame: Colour picks the colour up.
                self.tool_click(tool, hit.map(|h| h.id), self.alt_held);
            }
            Tool::Measure => {
                self.measure_click(&ray, rect.height(), mode == SelectMode::Toggle, self.alt_held);
            }
            Tool::Select | Tool::Move | Tool::Rotate => {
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
                    0 => t("Nothing there.").into(),
                    1 => t("Selected.").into(),
                    n => tf("{n} parts selected.", &[("n", &n)]),
                };
                // A segment of a hose is the hose, on every tab.
                if let Some(h) = hit {
                    self.widen_flexible(h.id);
                }
                // Pick: Submodel and Group widen a click to what it is in.
                if self.tab == Tab::Build
                    && let Some(h) = hit
                {
                    self.widen_pick(h.id);
                }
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
        // INSTRUCTIONS looks at the model and never moves it: R and the
        // arrows would turn and nudge the selection.
        if self.tab == Tab::Instructions {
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
                [
                    Key::R,
                    Key::Escape,
                    Key::ArrowLeft,
                    Key::ArrowRight,
                    Key::ArrowUp,
                    Key::ArrowDown,
                    Key::V,
                    Key::G,
                    Key::C,
                ]
                .into_iter()
                    .filter(|k| i.key_pressed(*k))
                    .collect::<Vec<_>>(),
                // What was held with the key, as the shortcut table reads it:
                // a modifier let go in the same frame is still Shift+Up.
                i.events
                    .iter()
                    .find_map(|e| match e {
                        egui::Event::Key { pressed: true, modifiers, .. } => Some(*modifiers),
                        _ => None,
                    })
                    .unwrap_or(i.modifiers),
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
                self.status = t("Cancelled.").into();
                return;
            }
        }
        for key in pressed {
            match key {
                Key::R if modifiers.command => {}
                Key::R => self.rotate_key(modifiers.shift),
                // The strip's keys, plain only: Cmd+V and Cmd+C are commands.
                Key::V | Key::G | Key::C => {
                    if !(modifiers.command || modifiers.ctrl || modifiers.alt || modifiers.shift) {
                        self.tool_key(key);
                    }
                }
                Key::Escape => {
                    // Whichever is in hand: the part being placed, then the
                    // selection, then the tool. One key, in the order a
                    // builder expects. A hose being bent is put down first.
                    if self.bend.is_some() {
                        self.stop_bend();
                    } else if self.tool == Tool::Measure && !self.measure.points.is_empty() {
                        self.measure_clear(false);
                    } else if self.tool == Tool::Place {
                        self.tool = Tool::Select;
                        self.status = t("Stopped placing.").into();
                    } else if !self.selection.is_empty() {
                        self.selection.clear();
                    } else if self.tool != Tool::Select {
                        self.set_tool(Tool::Select);
                    }
                }
                // Bending, the arrows turn the end last taken hold of.
                Key::ArrowLeft | Key::ArrowRight | Key::ArrowUp | Key::ArrowDown if self.bend.is_some() => {
                    self.bend_turn(key, modifiers.shift);
                }
                // Left and Right on a part that slides along an axle slide
                // it; see `app/technic.rs`.
                Key::ArrowLeft | Key::ArrowRight if !modifiers.shift && self.slide_key(key) => {}
                Key::ArrowLeft | Key::ArrowRight | Key::ArrowUp | Key::ArrowDown => {
                    self.nudge(key, modifiers.shift);
                }
                _ => {}
            }
        }
    }

    /// One press of an arrow key moves the selection one step of the build
    /// grid, every part of it together.
    ///
    /// Positions are in LDU now, and a step of 1 LDU is 0.4 mm — a fortieth of
    /// a stud. Nothing in building is measured that way: the step is the grid
    /// size the toolbar shows, and a plate vertically.
    ///
    /// **The arrows follow the screen.** Up moves away from the viewer and
    /// Right to the right, along whichever world axis, X or Z, is closest to
    /// that from where the camera stands now — so a model seen from behind
    /// does not move backwards. Shift with Up or Down moves up and down.
    fn nudge(&mut self, key: egui::Key, vertical: bool) {
        if self.selection.is_empty() {
            return;
        }
        let (across, up) = self.nudge_step();
        let delta = match (key, vertical) {
            (egui::Key::ArrowUp, true) => Pos::new(0, up, 0),
            (egui::Key::ArrowDown, true) => Pos::new(0, -up, 0),
            (key, _) => match nudge_direction(self.camera.yaw, key) {
                Some(mut d) => {
                    // A view turned over or rolled has the screen's right on
                    // the other side of the model: Right still goes right.
                    let sideways = matches!(key, egui::Key::ArrowLeft | egui::Key::ArrowRight);
                    let right = self.camera.axes().0;
                    if sideways && self.camera.is_tumbled() {
                        let screen_right = nudge_direction(self.camera.yaw, egui::Key::ArrowRight).unwrap_or(d);
                        if right.x * (screen_right.x as f32) + right.z * (screen_right.z as f32) < 0.0 {
                            d = Pos::new(-d.x, 0, -d.z);
                        }
                    }
                    Pos::new(d.x * across, 0, d.z * across)
                }
                None => return,
            },
        };
        let n = self.selection.len();
        let r = self.shift_selection(delta).map(|_| ());
        if r.is_ok() {
            let step = if delta.y != 0 { up } else { across };
            self.move_guide_nudged(delta.to_vec3(), step as f32, delta.y != 0);
        }
        let distance = if delta.y != 0 { step_words(up, true) } else { step_words(across, false) };
        let ok = if n == 1 {
            tf("Moved {distance}.", &[("distance", &distance)])
        } else {
            tf("Moved {n} parts {distance}.", &[("n", &n), ("distance", &distance)])
        };
        self.report(r, &ok);
    }

    /// Move every selected part by `d` as one rigid set, one undo step:
    /// refused whole, by the collision setting and the locks, as a drag is.
    /// A part on the grid stays on it; one with a free transform keeps it.
    fn shift_selection(&mut self, d: Pos) -> Result<(), BuildError> {
        let model = self.workspace.model();
        let moves: Vec<_> = self
            .selection
            .iter()
            .filter_map(|id| {
                let inst = model.get(id)?;
                Some((id, match inst.placement {
                    litor_model::Placement::Grid { pos, orient } => litor_model::Placement::Grid { pos: pos + d, orient },
                    litor_model::Placement::Free(t) => {
                        litor_model::Placement::Free(t.translated(Vec3::new(d.x as f32, d.y as f32, d.z as f32)))
                    }
                }))
            })
            .collect();
        self.workspace.transform_many(&self.catalog, &moves)
    }

    /// Read the rig off the model again, and forget any pose.
    ///
    /// A pose is a set of angles keyed by joint, and the joints are numbered
    /// afresh each time the rig is built — so keeping the old angles would
    /// apply somebody else's numbers to new joints.
    fn rebuild_rig(&mut self) {
        self.rebuild_rig_quietly();
        self.status = tf("Auto-rig — {rig}.", &[("rig", &self.rig_summary())]);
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
        tf(
            "{joints} joints over {pieces} pieces",
            &[("joints", &self.rig.joints.len()), ("pieces", &self.rig.segments.len())],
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
                    self.status = tf("Saved pose '{name}'.", &[("name", &name)]);
                }
            }
            PoseAction::LoadPose(index) => {
                if let Some((pose, lost)) = self.poses.load(index, &self.rig) {
                    let name = self.poses.poses[index].name.clone();
                    self.pose = pose;
                    self.refresh_pose();
                    self.status = if lost == 0 {
                        tf("Pose '{name}'.", &[("name", &name)])
                    } else {
                        tf("Pose '{name}' — {lost} joints are no longer in the rig.", &[("name", &name), ("lost", &lost)])
                    };
                }
            }
            PoseAction::DeletePose(index) => {
                if let Some(gone) = self.poses.remove(index) {
                    self.pose_draft.selected_pose = None;
                    self.touched();
                    self.status = tf("Deleted pose '{name}'.", &[("name", &gone.name)]);
                }
            }
            PoseAction::MarkPart => {
                self.pose_draft.marked = self.selection.single();
                self.status = match self.selection.single().and_then(|id| self.workspace.model().get(id)) {
                    Some(inst) => tf("Marked {part}.", &[("part", &self.catalog.designation(inst.part))]),
                    None => t("Nothing selected.").into(),
                };
            }
            PoseAction::ClearMark => {
                self.pose_draft.marked = None;
                self.status = t("Mark cleared.").into();
            }
            PoseAction::Cut(port) => {
                if let (Some(a), Some(b)) = (self.pose_draft.marked, self.selection.single())
                    && a != b
                {
                    self.rig_edits.cut(a, b, port);
                    self.pose_draft.marked = None;
                    self.rebuild_rig();
                    self.status =
                        tf("Cut a {kind} joint — {rig}.", &[("kind", &t(port.label())), ("rig", &self.rig_summary())]);
                }
            }
            PoseAction::Bond => {
                if let (Some(a), Some(b)) = (self.pose_draft.marked, self.selection.single())
                    && a != b
                {
                    self.rig_edits.bond(a, b);
                    self.pose_draft.marked = None;
                    self.rebuild_rig();
                    self.status = tf("Held together — {rig}.", &[("rig", &self.rig_summary())]);
                }
            }
            PoseAction::Weld(joint) => {
                if let Some(j) = self.rig.joint(joint).copied() {
                    self.rig_edits.weld(j.parts.0, j.parts.1);
                    self.rebuild_rig();
                    self.status = tf("Joint welded shut — {rig}.", &[("rig", &self.rig_summary())]);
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
                    self.status = tf("Back to what auto-rigging found — {rig}.", &[("rig", &self.rig_summary())]);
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
                self.status = tf("Welded — {rig}.", &[("rig", &self.rig_summary())]);
            }
            PoseAction::CutPair((a, b), port) => {
                self.rig_edits.cut(a, b, port);
                self.rebuild_rig();
                self.status = tf("Cut a {kind} joint — {rig}.", &[("kind", &t(port.label())), ("rig", &self.rig_summary())]);
            }
            PoseAction::ShowCollisions => self.analyze_go(crate::ui::analyze::Kind::Collision),
            PoseAction::ShowJointLoad(joint) => self.go_to_joint_load(joint),
            PoseAction::SeatLoose => {
                let moved = self.workspace.seat_loose(&self.catalog, &self.rig_edits.connections);
                self.rebuild_rig();
                self.status = tf("Seated {moved} parts — {rig}.", &[("moved", &moved), ("rig", &self.rig_summary())]);
            }
            PoseAction::ResetAll => {
                self.pose.clear();
                self.refresh_pose();
                self.status = t("Pose cleared.").into();
            }
            PoseAction::RenamePose(_)
            | PoseAction::DuplicatePose(_)
            | PoseAction::SetPoseNote(_)
            | PoseAction::MirrorPose
            | PoseAction::MirrorJoint(_)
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
                self.status = tf("Pose applied to {moved} parts.", &[("moved", &moved)]);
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
            PoseAction::SeatLoose | PoseAction::ShowCollisions | PoseAction::ShowJointLoad(_) => return None,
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
            PoseAction::MirrorJoint(_) => ("mirror joint", 0),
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
                    "" => tf("Assembly {n}", &[("n", &self.workspace.model().submodels().len())]),
                    typed => typed.to_owned(),
                };
                // Nested under whatever is in focus, which is what "new
                // assembly" means while you are working inside one.
                let id = self.workspace.add_submodel(&name, self.active_submodel);
                self.build_draft.submodel_name.clear();
                self.focus_submodel(Some(id));
                self.status = tf("Made '{name}'. New parts go into it.", &[("name", &name)]);
            }
            ui::build::SubmodelAction::Rename => {
                let name = self.build_draft.submodel_name.trim().to_owned();
                if let Some(id) = self.active_submodel
                    && !name.is_empty()
                    && self.workspace.rename_submodel(id, &name)
                {
                    self.build_draft.submodel_name.clear();
                    self.status = tf("Renamed to '{name}'.", &[("name", &name)]);
                }
            }
            ui::build::SubmodelAction::MoveSelection => {
                let Some(id) = self.active_submodel else { return };
                let ids: Vec<PartInstanceId> = self.selection.iter().collect();
                let moved = self.workspace.set_part_submodel(&ids, id);
                self.rebuild_rig_quietly();
                self.status = plural(moved, "Moved {n} part into the assembly.", "Moved {n} parts into the assembly.");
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
                        self.status = t("Linked copy made — an edit to either is made to both.").into();
                    }
                    Err(e) => self.status = blocked(&e),
                }
            }
            ui::build::SubmodelAction::Release => {
                if let Some(id) = self.active_submodel
                    && self.workspace.release_instance(&self.catalog, id)
                {
                    self.status = t("Released — this assembly no longer follows the others.").into();
                }
            }
            ui::build::SubmodelAction::SelectInstance => {
                let Some(id) = self.active_submodel else { return };
                let model = self.workspace.model();
                let ids: Vec<PartInstanceId> =
                    model.iter().filter(|i| model.submodel_contains(id, i.submodel)).map(|i| i.id).collect();
                self.selection.clear();
                self.selection.extend(ids.iter().copied());
                self.status = tf("{n} parts selected.", &[("n", &ids.len())]);
            }
            ui::build::SubmodelAction::Focus(id) => {
                // Clicking the assembly already in focus lets it go, so there
                // is always a way back to the whole model.
                if self.active_submodel == Some(id) {
                    self.focus_submodel(None);
                    self.frame_model();
                    self.status = t("Showing the whole model.").into();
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
                    tf("{name} — nothing in it but other assemblies.", &[("name", &name)])
                } else {
                    tf("{name} — {parts} parts.", &[("name", &name), ("parts", &parts)])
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
        let model = self.workspace.model();
        let boxes: Vec<(Vec3, Vec3)> = model
            .iter()
            .filter(|inst| model.submodel_contains(id, inst.submodel))
            .map(|inst| {
                let b = inst.aabb(self.catalog.size(inst.part).extent());
                (Vec3::from(b.min), Vec3::from(b.max))
            })
            .collect();
        self.camera.frame_boxes(&boxes, aspect);
        boxes.len()
    }

    /// The grid step in LDU: across, and up.
    fn nudge_step(&self) -> (i32, i32) {
        nudge_step(&self.settings.build)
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
            // Generate steps' preview: which plan, and which of its steps.
            self.step_preview_key(),
        );
        if self.uploaded_tab != Some(self.tab) {
            self.uploaded_tab = Some(self.tab);
            self.uploaded = None;
        }
        // PHOTO's Animation tab draws the frame under its slider. Scrubbing
        // changes only which parts are up, so it is kept apart from the key
        // above: moving the slider must not run the analysis again.
        let anim_key = self.anim_preview_key();
        if self.uploaded == Some(key) && self.uploaded_anim != anim_key && self.tab.is_photo() {
            self.uploaded_anim = anim_key;
            let (grouped, bounds) = match anim_key {
                Some(_) => self.anim_preview_instances(),
                None => self.photo_instances(&self.stage),
            };
            self.renderer.set_instances(&self.device, &self.queue, &self.catalog, &grouped);
            self.model_bounds = bounds.map(|b| (Vec3::from(b.min), Vec3::from(b.max)));
        }
        if self.uploaded != Some(key) {
            self.uploaded = Some(key);
            self.uploaded_anim = anim_key;
            self.anim.forget_subject();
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
                self.bodies = litor_build::stability::bodies(&view.model, &self.rig, &*self.catalog);
                self.diag.timings.record("analysis", started.elapsed());
                // The load on each joint, in the same state, standing on what
                // the analysis found the model stands on. Under a millisecond
                // on the sample, so it is worked out whole every time.
                // A saved pose under the pointer is what is shown, and so
                // what is measured.
                let started = std::time::Instant::now();
                let previewed = self.pose_preview.and_then(|i| self.poses.load(i, &self.rig)).map(|(pose, _)| pose);
                self.loads = litor_build::load::joint_loads(
                    self.workspace.model(),
                    &self.rig,
                    previewed.as_ref().unwrap_or(&self.pose),
                    &*self.catalog,
                    &self.analysis.support_parts,
                );
                self.diag.timings.record("joint load", started.elapsed());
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
                        let mut future = std::mem::take(&mut self.future);
                        self.each_drawn(inst, Instance::new(inst.model_matrix(extent), color, 0), &mut |part, i| {
                            future.push((part, i));
                        });
                        self.future = future;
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
                } else if let Some((step, at)) = self.previewed_step(inst.id) {
                    // Generate steps' preview: what the step looked at adds.
                    if step == at {
                        flags |= litor_render::FLAG_NEW;
                    }
                } else if (self.step_view != StepView::Whole || self.tab == Tab::Instructions)
                    && inst.step == self.current_step
                    && ((self.tab == Tab::Build && self.settings.steps.highlight_new)
                        || (self.tab == Tab::Instructions && self.manual_highlights_new()))
                {
                    // What this step adds.
                    flags |= litor_render::FLAG_NEW;
                } else if self.compare_added(inst.id) {
                    // History's compare: what the working copy added since
                    // the revision being compared.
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
                // A colour that stands for something else paints the whole
                // part, print and all; a dimmed part's print is dimmed with it.
                let color = if key.9 && self.tab == Tab::Analyze {
                    flags |= litor_render::FLAG_PLAIN;
                    heat_color(heat.get(&self.rig.segment_of(inst.id)).copied().unwrap_or(0.0))
                } else if key.9 {
                    flags |= litor_render::FLAG_PLAIN;
                    piece_color(self.rig.segment_of(inst.id))
                } else if self.manual_dims(inst) {
                    // INSTRUCTIONS: what earlier steps built, pushed back.
                    flags |= litor_render::FLAG_DIMMED;
                    instructions::dimmed(self.catalog.color(inst.color).linear())
                } else {
                    self.catalog.color(inst.color).linear()
                };
                self.each_drawn(inst, Instance::new(inst.model_matrix(extent), color, flags), &mut |part, i| {
                    grouped.entry(part).or_default().push(i);
                });
            }
            // PHOTO draws the stage: every instance, posed and coloured its
            // own way. Everything above — the analysis above all — is about
            // the one model, and stays so.
            if self.tab.is_photo() {
                let (staged, staged_bounds) = match anim_key {
                    Some(_) => self.anim_preview_instances(),
                    None => self.photo_instances(&self.stage),
                };
                grouped = staged;
                bounds = staged_bounds;
            }
            let started = std::time::Instant::now();
            self.renderer
                .set_instances(&self.device, &self.queue, &self.catalog, &grouped);
            self.diag.timings.record("upload to GPU", started.elapsed());
            // What a picture of the viewport is made of: kept as it was
            // drawn, so it needs neither the model nor a second pass over
            // it. Moved, not copied.
            if !self.tab.is_photo() {
                self.viewport_image.drawn = Arc::new(grouped);
            }
            self.model_bounds = bounds.map(|b| (Vec3::from(b.min), Vec3::from(b.max)));
        }

        // Ghost preview.
        let ghost = placement.map(|p| {
            let mut probe = litor_model::PartInstance::on_grid(
                PartInstanceId(u64::MAX),
                self.active_part,
                self.active_color,
                p.pos,
                self.preview_orient.unwrap_or(self.active_orient),
                litor_model::StepId::FIRST,
            );
            if let Some(exact) = self.preview_exact {
                probe.placement = exact;
            }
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
        ghosts.extend(self.assistant_ghosts());
        ghosts.extend_from_slice(self.compare_ghosts());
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
            let c = theme::line(theme::bad(), 0.95);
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
                        // Turned as the part was, so the marker says which
                        // way it went on as well as where.
                        let [x, y, z] = missing.rotation.map(Vec3::from);
                        let turn = |v: Vec3| x * v.x + y * v.y + z * v.z;
                        lines.push(LineVertex::new(missing.at + turn(from), c));
                        lines.push(LineVertex::new(missing.at + turn(to), c));
                    }
                }
            }
        }

        // Every relation the rig weighed, where the two parts meet, in the
        // colour of its verdict. The dense places — a torso — are where a
        // wrong one hides, and this is how it is found.
        if self.tab == Tab::Pose && self.pose_draft.show_links {
            for link in &self.rig.links {
                let c = theme::line(ui::pose::link_color(link.verdict), 0.9);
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
                    theme::line(theme::viewport::stud(), 0.75)
                } else {
                    theme::line(theme::viewport::hole(), 0.6)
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
                let c = theme::line(theme::bad(), 0.55);
                lines.push(LineVertex::new(mate.male_pos, c));
                lines.push(LineVertex::new(mate.pos, c));
            }
        }

        // Every joint at once: where the model can bend, all of it, without
        // clicking through a list of seventy. Faint, so the selected one
        // still reads as the selected one.
        if self.tab == Tab::Pose && self.pose_draft.show_joints {
            for joint in &self.rig.joints {
                let c = theme::line(theme::viewport::joint(), 0.55);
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
            let c = theme::line(theme::accent(), 0.95);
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
                    (across, theme::line(theme::viewport::axis_x(), 0.9)),
                    (up, theme::line(theme::viewport::axis_y(), 0.9)),
                    (twist, theme::line(theme::viewport::axis_z(), 0.9)),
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
            // Neutral where it fits; red only where it does not.
            let c = theme::line(if p.valid { theme::ink() } else { theme::bad() }, 0.95);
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
        lines.extend(self.bend_lines());

        // The support area and the centre of mass. See `app/p1analyze.rs`.
        lines.extend(self.balance_lines());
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
        // Generate steps' preview: the model as the plan would build it,
        // through the step being looked at.
        if let Some((step, at)) = self.previewed_step(inst.id) {
            if step > at {
                return match self.settings.steps.future {
                    crate::settings::FutureSteps::Ghost => Shown::Ghost,
                    crate::settings::FutureSteps::Hidden => Shown::Gone,
                };
            }
            return Shown::Solid;
        }
        // INSTRUCTIONS always shows the model as built through the step.
        if self.step_view != StepView::Whole || self.tab == Tab::Instructions {
            let current = self.workspace.model().step_index(self.current_step).unwrap_or(0);
            if self.workspace.model().part_step_index(inst).unwrap_or(0) > current {
                // A manual shows the model as built so far, and nothing of
                // what is still to come.
                if self.tab == Tab::Instructions {
                    return Shown::Gone;
                }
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
        // A hose being bent is held by its ends, not by the gizmo.
        if self.bend.is_some() {
            return None;
        }
        // Only Move and Rotate carry one: Select is for choosing, and a
        // handle on every selection was a thing to miss-click.
        if self.gizmo_handles() == viewport_chrome::Handles::NONE {
            return None;
        }
        let aabb = self.selection_bounds()?;
        // Rotate sits the ring on the pivot the option bar names.
        let centre = match self.tool {
            Tool::Rotate => self.turn_pivot()?,
            _ => (Vec3::from(aabb.min) + Vec3::from(aabb.max)) * 0.5,
        };
        let reach = (Vec3::from(aabb.max) - Vec3::from(aabb.min)).max_element() * 0.5 + 26.0;
        let axes = self.gizmo_axes();
        let axis = if self.tool == Tool::Rotate { self.turn_axis() } else { Vec3::Y };
        Some(Gizmo { centre, reach, radius: reach * 0.72, axis, axes })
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
        let shows = self.gizmo_handles();
        let tolerance = 8.0 / self.camera.pixels_per_ldu(viewport_height).max(1e-6);

        for (index, axis) in g.axes.into_iter().enumerate() {
            if shows.axes[index] && ray_to_segment(ray, g.centre, g.centre + axis * g.reach) < tolerance {
                return Some(Handle::Axis(index));
            }
        }

        // The ring lies in the plane through the centre square to its axis
        // — y = centre.y for the usual ring. Looking almost along that plane,
        // the intersection runs off to the horizon and the ring would "grab"
        // halfway across the model, so refuse rather than misbehave.
        let to_eye = (self.camera.eye() - g.centre).normalize_or(Vec3::Y);
        if shows.ring && to_eye.dot(g.axis).abs() > 0.17 {
            let hit = plane_hit(ray, g.centre, g.axis)?;
            let d = hit - g.centre;
            let flat = d - g.axis * d.dot(g.axis);
            if (flat.length() - g.radius).abs() < tolerance {
                return Some(Handle::Ring);
            }
        }
        None
    }

    fn gizmo_lines(&self) -> Vec<LineVertex> {
        let Some(Gizmo { centre, reach, radius, axis: ring_axis, axes: frame }) = self.gizmo() else {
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

        let shows = self.gizmo_handles();
        let mut lines = Vec::new();
        let axes = [
            (frame[0], theme::line(theme::viewport::axis_x(), 0.9)),
            (frame[1], theme::line(theme::viewport::axis_y(), 0.9)),
            (frame[2], theme::line(theme::viewport::axis_z(), 0.9)),
        ];
        for (index, (axis, color)) in axes.into_iter().enumerate() {
            if !shows.axes[index] {
                continue;
            }
            let color = bright(lit == Some(Handle::Axis(index)), color);
            let tip = centre + axis * reach;
            lines.push(LineVertex::new(centre, color));
            lines.push(LineVertex::new(tip, color));
            // A two-line arrowhead, square to the arrow.
            let side = if axis.y.abs() > 0.9 { Vec3::X } else { Vec3::Y };
            let side = (side - axis * axis.dot(side)).normalize_or(Vec3::X);
            for sign in [-1.0, 1.0] {
                lines.push(LineVertex::new(tip, color));
                lines.push(LineVertex::new(tip - axis * 7.0 + side * 4.0 * sign, color));
            }
        }

        // The rotation ring, about Y — or about the connector Rotate turns
        // about — turning by the option bar's step or the connector's.
        if !shows.ring {
            return lines;
        }
        let ring = bright(lit == Some(Handle::Ring), theme::line(theme::viewport::ring(), 0.55));
        let (u, v) = viewport_chrome::ring_basis(ring_axis);
        const SEGMENTS: usize = 48;
        for i in 0..SEGMENTS {
            let angle = |k: usize| k as f32 / SEGMENTS as f32 * std::f32::consts::TAU;
            let point = |k: usize| {
                let (sin, cos) = angle(k).sin_cos();
                centre + (u * cos + v * sin) * radius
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
            .add_filter(t("Models"), &["io", "ldr", "mpd"])
            .set_title(t("Import a model"))
            .pick_file();
        if let Some(path) = picked {
            self.guard(Pending::Import(path));
        }
    }

    /// Read a model file and show it back before it replaces anything.
    /// Open in BUILD, in the preview, is what makes it the document. See
    /// `import_flow.rs`.
    fn import_file(&mut self, path: &std::path::Path) {
        self.preview_import(path);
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
            .add_filter(t("Litor project"), &["litor"])
            .set_directory(
                self.document
                    .as_ref()
                    .and_then(|p| p.parent().map(std::path::Path::to_path_buf))
                    .unwrap_or_else(|| self.settings.general.resolved_directory()),
            )
            .set_file_name(suggested)
            .set_title(t("Save as"))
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
        self.manual_before_save(self.doc_revision_saved + 1);
        let json = self.document_json_named(&name);
        // Never `fs::write` over somebody's project: it truncates first, and a
        // crash inside that window takes the model with it. See
        // [`crate::storage::write_atomic`]; and keep the version it replaces,
        // [`crate::storage::save_document`].
        self.status = match crate::storage::save_document(path, json.as_bytes()) {
            Ok(()) => {
                self.document = Some(path.to_path_buf());
                self.saved_revision = self.workspace.revision() + self.side_revision;
                self.autosaved_revision = self.saved_revision;
                crate::storage::clear_recovery();
                self.record_revision(path, &json);
                self.reload_log();
                self.remember_saved(path);
                self.lefa_saved(&json);
                tf("Saved to {path} (revision {revision})", &[("path", &path.display()), ("revision", &self.doc_revision_saved)])
            }
            Err(e) => tf("Save failed — {e}", &[("e", &reasons::io(&e))]),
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
            .add_filter(t("Litor projects and models"), &["litor", "json", "io", "ldr", "mpd"])
            .add_filter(t("Litor project"), &["litor", "json"])
            .add_filter(t("Models"), &["io", "ldr", "mpd"])
            .set_title(t("Open"))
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

        // Read and parsed on a worker; made the document when it lands. See
        // `open_flow.rs`.
        self.start_open(path);
    }

    /// Open a project from its JSON, however it was obtained — a file, or the
    /// recovery snapshot. On `Err` the status line has said why and nothing
    /// open has changed. The part files it carries join the catalog, as
    /// they do when a project is opened from disk (`open_flow.rs`).
    fn load_json(&mut self, text: &str, path: Option<std::path::PathBuf>) -> Result<(), project::LoadError> {
        match project::from_json_in(text, &self.catalog) {
            Ok((loaded, larger)) => {
                if let Some(larger) = larger {
                    self.adopt_larger_catalog(Arc::new(larger));
                }
                self.apply_loaded(loaded, path);
                Ok(())
            }
            Err(e) => {
                self.status = tf("Open failed — {e}", &[("e", &reasons::load(&e))]);
                Err(e)
            }
        }
    }

    /// Make what a project file held the document: the half of
    /// [`Self::load_json`] after the parsing, which an open run off the UI
    /// thread (`open_flow.rs`) lands in once its worker has parsed the file.
    fn apply_loaded(&mut self, loaded: project::Loaded, path: Option<std::path::PathBuf>) {
        let project::Loaded { mut model, name, poses, edits, scene, shots, instructions, lefa, carried, notes } =
            loaded;
        let file = path
            .as_ref()
            .and_then(|p| p.file_name())
            .map_or_else(|| name.clone(), |n| n.to_string_lossy().into_owned());
        let noted = self.take_file_notes(&mut model, carried, &notes, file);
        self.manuals = instructions;
        self.close_generate_steps();
        self.replace_colour.open = false;
        self.lefa_link = lefa;
        self.manual = instructions::ManualView::default();
        self.workspace.load_model(&self.catalog, model);
        self.refresh_model_textures();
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
        self.restore_import(scene.as_ref());
        // The parts the file keeps that this library does not have,
        // drawn where they stand as an import's would be.
        let markers = self.carried_markers();
        self.missing_parts.extend(markers);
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
        self.frame_loaded();
        self.mark_saved();
        self.reload_log();
        self.last_written = Some(self.workspace.model().clone());
        self.begin_session();
        let n = self.workspace.model().len();
        self.status = if noted == 0 {
            tf("Opened '{name}' ({n} parts).", &[("name", &name), ("n", &n)])
        } else {
            tf(
                "Opened '{name}' ({n} parts) · {notes} — click the health line to see them.",
                &[("name", &name), ("n", &n), ("notes", &plural(noted, "{n} note", "{n} notes"))],
            )
        };
        let opened = self.document.clone();
        self.loaded(opened.as_deref(), crate::storage::Touch::Opened);
    }
}

impl LitorApp {
    /// POSE fills both docks: the rig on the left, one joint on the right.
    /// See `app/pose_docks.rs`.
    fn pose_dock(&mut self, ui: &mut egui::Ui, side: ui::pose::Side) {
        match side {
            ui::pose::Side::Left => self.pose_rig_dock(ui),
            ui::pose::Side::Right => self.pose_joint_dock(ui),
        }
    }

    /// ANALYZE's right dock: the selected result. See `app/p1analyze.rs`.
    fn analyze_dock(&mut self, ui: &mut egui::Ui) {
        self.analyze_result(ui);
    }

    /// PHOTO's right dock: the shot, in Camera, Look, Output and Animation.
    fn photo_dock(&mut self, ui: &mut egui::Ui) {
        self.photo_sync(ui.ctx());
        self.anim_sync();
        let poses: Vec<String> = self.poses.poses.iter().map(|p| p.name.clone()).collect();
        let status = self.export_status.clone();
        let rendering = self.photo_rendering();
        let action = photo::inspector(
            ui,
            &mut photo::Docks {
                scene: &mut self.scene,
                stage: &mut self.stage,
                draft: &mut self.photo_draft,
                settings: &mut self.settings.photo,
                shots: &self.shots,
                poses: &poses,
                status: &status,
                rendering,
            },
        );
        self.photo_action(action);
    }

    /// PHOTO's left dock: the stage and the shots.
    fn photo_context(&mut self, ui: &mut egui::Ui) {
        self.photo_sync(ui.ctx());
        let poses: Vec<String> = self.poses.poses.iter().map(|p| p.name.clone()).collect();
        let status = self.export_status.clone();
        let rendering = self.photo_rendering();
        let action = photo::context(
            ui,
            &mut photo::Docks {
                scene: &mut self.scene,
                stage: &mut self.stage,
                draft: &mut self.photo_draft,
                settings: &mut self.settings.photo,
                shots: &self.shots,
                poses: &poses,
                status: &status,
                rendering,
            },
        );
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
            // The chip stays lit while the camera is still where it put it.
            self.photo_draft.framing = Some((preset, self.camera.to_photo_camera()));
        }
        if action.export {
            self.take_shot_photo();
        }
        if action.cancel_render {
            self.cancel_photo_render();
        }
        if let Some(anim) = action.animation {
            self.animation_action(anim);
        }
        if action.update_shot {
            self.update_shot();
        }
        if action.pick_folder {
            self.pick_photo_folder();
        }
        if action.add_to_lefa {
            self.lefa.request(lefa::LefaAction::ExportPhotos);
        }
        if let Some((from, to)) = action.reorder {
            self.move_shot(from, to);
        }
        if let Some(shot) = action.shot {
            self.before_shot_action(shot);
            self.shot_action(shot);
            self.after_shot_action(shot);
        }
    }

    /// Build's right dock: the selection, or the model when nothing is
    /// selected. See `app/inspector.rs`.
    fn right_dock(&mut self, ui: &mut egui::Ui) {
        self.inspector_dock(ui);
    }
}

impl eframe::App for LitorApp {
    /// Before the frame begins, so the style it is drawn in is the chosen
    /// one and not last frame's: Appearance is a preference like the others.
    fn raw_input_hook(&mut self, ctx: &egui::Context, _raw_input: &mut egui::RawInput) {
        theme::set_appearance(ctx, self.settings.general.appearance.preference());
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        // What was picked in the Mac's menu bar since the last frame, run
        // before anything else reads the keyboard, as a click in the top
        // bar's menus would be (`crate::macos::menu`).
        #[cfg(target_os = "macos")]
        for action in crate::macos::menu::take() {
            self.perform(action);
        }
        self.window(ui, frame);
        // And the menu bar brought up to date with what this frame did:
        // greyed rows, ticks, titles in the current language, keys.
        #[cfg(target_os = "macos")]
        crate::macos::menu::sync(frame, ui.ctx(), menu::native_bar(self.menus()));
    }
}

impl LitorApp {
    /// One frame of the whole window.
    fn window(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        // The traffic lights, centred on the top bar (`crate::macos`). In
        // AppKit points, so the interface scale counts.
        #[cfg(target_os = "macos")]
        {
            let zoom = f64::from(ui.ctx().zoom_factor());
            let end = crate::macos::place_traffic_lights(
                frame,
                f64::from(shell::TRAFFIC_LIGHTS_INSET) * zoom,
                f64::from(theme::metric::TOP_BAR) * zoom / 2.0,
            );
            // Back in the bar's own points, for where the mark starts.
            self.shell.lights_end = end.map(|x| (x / zoom) as f32);
        }
        #[cfg(not(target_os = "macos"))]
        let _ = frame;
        // The language is a preference, read every frame so a change in
        // Preferences shows on the next one. An atomic store; System asked
        // the machine once.
        crate::i18n::set(self.settings.general.language.resolve());
        // Normally set before the frame begins (`raw_input_hook`); here too, for
        // a host that does not call it, and it costs nothing when unchanged.
        theme::set_appearance(ui.ctx(), self.settings.general.appearance.preference());
        // The colour roles answer in the theme this frame is drawn in.
        theme::sync_ui(ui);
        // What LEFA finished in the background, and what was asked of it.
        self.lefa_frame(ui.ctx());
        // A key being recorded in Preferences goes there before anything
        // else can answer it; then the builder's keys are the ones every
        // lookup this frame reads (`Command::shortcuts`).
        crate::ui::settings::capture(ui.ctx(), &mut self.settings_window, &mut self.settings);
        keymap::install(&self.settings.shortcuts);
        // The chrome's tint is a preference; keep the copy it draws with in
        // step with the stored one.
        self.chrome.show_state = self.settings.advanced.implementation_status;
        self.guidance_begin();
        if self.take_catalog() {
            self.status = tf("{n} parts.", &[("n", &thousands(self.catalog.len() as u64))]);
        }
        self.library_flow_frame(ui.ctx());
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
        // Quit in the Mac's application menu (Cmd+Q) is the same action.
        if ui.ctx().input(|i| i.viewport().close_requested()) && !self.quitting {
            self.perform(menu::Action::Quit);
            if !self.quitting {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::CancelClose);
            }
        }
        if self.quitting {
            // Leaving on purpose: nothing to recover.
            crate::storage::clear_recovery();
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
        }
        self.confirm_window(ui.ctx());
        self.import_dialogs(ui.ctx());
        self.poll_background(ui.ctx());
        self.poll_bricklink(ui.ctx());
        self.open_dialogs(ui.ctx());
        self.crash_notice(ui.ctx());
        self.export_dialog(ui.ctx());

        // The recovery copy, written while nothing else is happening.
        //
        // `request_repaint_after` is not optional here and is easy to miss:
        // egui sleeps when idle, and idle is exactly when an autosave should
        // run. Without it the timer only fires while something else is
        // already redrawing.
        let files = self.settings.files.clone();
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
        // Locked connections hold their parts together for every move the
        // workspace makes; it is told whenever the builder's set changes.
        self.workspace.set_held_connections(&self.rig_edits.connections.locked);
        self.run_shortcuts(ui.ctx(), typing);
        self.run_clipboard_keys(ui.ctx(), typing);
        self.flush_clip_text(ui.ctx());
        self.undo_log.sync(&self.workspace);
        self.palette_window(ui.ctx());
        if self.batch.is_some() {
            self.batch_step();
            ui.ctx().request_repaint();
        }
        self.poll_photo_render(ui.ctx());
        self.poll_viewport_image(ui.ctx());
        self.viewport_image_window(ui.ctx());
        self.poll_animation(ui.ctx());
        self.playback_tick(ui.ctx());
        self.replace_window(ui.ctx());
        self.generate_steps_window(ui.ctx());
        self.assistant_window(ui.ctx());
        self.parts_list_window(ui.ctx());
        self.replace_colour_window(ui.ctx());
        self.session_window(ui.ctx());
        self.diagnostics_window(ui.ctx());
        self.help_window(ui.ctx());

        // A model dropped on the window is the shortest path there is.
        let dropped: Vec<std::path::PathBuf> = ui.ctx().input(|i| {
            i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect()
        });
        // Open, not Import: Open takes a project or a model by its extension,
        // and Home tells people a .litor can be dropped too.
        // A picture is not a model: on Build's side of the app it is the
        // start of "Find by photo", which only previews it — nothing is
        // sent until Send is pressed.
        match dropped.first() {
            Some(path) if ai::is_photo(path) && !self.home_open => self.ai_open_photo(path.clone()),
            Some(path) => self.guard(Pending::Open(path.clone())),
            None => {}
        }
        self.preferences_window(ui.ctx());
        // Over Preferences, which can open Connect.
        self.lefa_windows(ui.ctx());
        self.ai_frame(ui.ctx());
        if let Some(complaint) = self.settings_complaint.take() {
            self.status = tf("Preferences file ignored — {complaint}", &[("complaint", &complaint)]);
        }

        // The title bar sits on the panel grey with a hairline under it; the
        // rail and the docks hang below it, which is why it is declared first.
        // Where Litor draws the window's frame, the bar runs to the window's
        // edges so the caption buttons sit in its corner; it draws its own
        // hairline along the bottom.
        let bar_frame = if self.window_chrome.draws_its_own_frame() {
            theme::bare_frame(theme::panel())
        } else {
            theme::bare_frame(theme::panel()).stroke(egui::Stroke::new(1.0, theme::hairline_colour()))
        };
        egui::Panel::top("litor.top")
            .exact_size(theme::metric::TOP_BAR)
            .frame(bar_frame)
            .show(ui, |ui| self.top_bar(ui));
        // The window's edge and the bands that resize it, where the system
        // draws neither. Before Home's early return: Home is a window too.
        window_frame::window_edges(ui.ctx(), self.window_chrome);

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
                    self.status = tf("Preferences not saved — {e}", &[("e", &e)]);
                }
            }
        }

        // -- Home ------------------------------------------------------------
        // Home covers everything below the top bar: status bar, rail, docks
        // and viewport. Nothing of the workspace is laid out behind it.
        // See `app/home.rs`.
        if self.home_open {
            egui::CentralPanel::no_frame().show(ui, |ui| self.home(ui));
            self.guidance(ui.ctx());
            return;
        }

        egui::Panel::bottom("litor.status")
            .exact_size(shell::STATUS_BAR)
            .frame(theme::bare_frame(theme::panel()))
            .show(ui, |ui| self.status_bar(ui));

        // The rail is outside every mode, so it is declared before the docks
        // and never conditionally: a mode switch that moves is a mode switch
        // you have to aim at twice.
        egui::Panel::left("litor.rail")
            .exact_size(theme::metric::RAIL)
            .resizable(false)
            .frame(theme::bare_frame(theme::panel()))
            .show(ui, |ui| self.mode_rail(ui));

        // BUILD needs somewhere to take parts from; POSE needs somewhere to
        // keep the rig, so the right dock can be about one joint.
        // Left finds, right edits; ANALYZE's left is the list of results.
        // Each folds away (Cmd+[ and Cmd+]) to give the viewport the room.
        // Playback shows the model and its bar, and nothing else.
        let playing = self.playback.is_some();
        // INSTRUCTIONS' documents page is the whole centre: no docks, no
        // bottom panel, until a document is open.
        let docked = !(self.tab == Tab::Instructions && !self.manual_is_open());
        // The Feedback drawer takes the left dock's place in every
        // workspace, and switches none of them. See `app/lefa/feedback.rs`.
        let feedback = !playing && self.lefa_feedback.open;
        let left = !feedback
            && !playing
            && docked
            && self.settings.viewport.show_context
            && (self.tab != Tab::Instructions || self.manual_wants_left());
        let right = !playing && docked && self.settings.viewport.show_inspector;
        let left_wants = if feedback { FEEDBACK_DOCK } else if left { theme::metric::DOCK } else { 0.0 };
        let right_wants = if right { theme::metric::RIGHT_DOCK } else { 0.0 };
        let left_room = dock_widths(ui.available_width(), left_wants, right_wants);
        if feedback {
            let shown = dock(true, "litor.feedback", left_room, 320.0..=480.0, FEEDBACK_DOCK)
                .frame(theme::bare_frame(theme::panel()))
                .show(ui, |ui| ui::dock_body(ui, |ui| self.feedback_drawer(ui)));
            self.onboarding.anchors.left_dock = Some(shown.response.rect);
        } else if left {
            // **Clamped, not merely defaulted.** A resizable panel takes the
            // width its widest row demands, and one `horizontal` with a
            // sentence in it dragged the dock out to twice the design's 200
            // — silently, and only on the tab that had the sentence.
            let shown = dock(true, "litor.left", left_room, theme::metric::DOCK..=360.0, theme::metric::DOCK)
                .frame(theme::bare_frame(theme::panel()))
                .show(ui, |ui| ui::dock_body(ui, |ui| match self.tab {
                    Tab::Pose => self.pose_dock(ui, ui::pose::Side::Left),
                    Tab::Photo => self.photo_context(ui),
                    Tab::Analyze => self.analyze_left(ui),
                    Tab::Build => self.left_dock(ui),
                    Tab::Instructions => self.manual_left(ui),
                }));
            self.onboarding.anchors.left_dock = Some(shown.response.rect);
        }

        if right {
            let shown = dock(
                false,
                "litor.right",
                None,
                theme::metric::RIGHT_DOCK..=360.0,
                theme::metric::RIGHT_DOCK,
            )
            .frame(theme::bare_frame(theme::panel()))
            .show(ui, |ui| ui::dock_body(ui, |ui| match self.tab {
                Tab::Build => self.right_dock(ui),
                Tab::Pose => self.pose_dock(ui, ui::pose::Side::Right),
                Tab::Analyze => self.analyze_dock(ui),
                Tab::Photo => self.photo_dock(ui),
                Tab::Instructions => self.manual_right(ui),
            }));
            self.onboarding.anchors.right_dock = Some(shown.response.rect);
        }

        // Under the viewport and between the docks: the workspace's tabs.
        if !playing && docked {
            self.bottom_panel(ui);
        }

        let viewport = egui::CentralPanel::no_frame()
            .show(ui, |ui| {
                if self.tab == Tab::Instructions {
                    self.manual_centre(ui);
                } else {
                    self.viewport(ui);
                }
            })
            .response
            .rect;
        self.manual_dialogs(ui.ctx());
        // Over the workspace: the History drawer and the compare bar.
        self.history_overlays(ui.ctx(), viewport);

        // Over everything: the welcome tour, a concept card, Concepts.
        self.guidance(ui.ctx());
    }
}

// ---------------------------------------------------------------------------
// small helpers
// ---------------------------------------------------------------------------

/// The Feedback drawer's width, where there is room for it.
const FEEDBACK_DOCK: f32 = 392.0;

/// How wide the left dock may be in `room` (the window less the rail),
/// given the width it wants and the right dock's (0 for one not shown):
/// `None` while it keeps its own range, `Some(width)` when it gives way.
///
/// At the smallest window, 900 wide, the docks at their design widths left
/// the viewport 256 wide — narrower than either dock — and its tool strip
/// ran into the selection scope. So when the docks and
/// [`theme::metric::MIN_VIEWPORT`] do not fit, the left dock gives way,
/// down to [`theme::metric::NARROW_DOCK`]. Only the left: its contents are
/// lists and a grid that take any width, while the right dock's rows (the
/// inspector's three tabs, PHOTO's camera fields) are laid out for its 300
/// and run off the window below it.
pub(crate) fn dock_widths(room: f32, left: f32, right: f32) -> Option<f32> {
    let spare = room - theme::metric::MIN_VIEWPORT - right;
    (left > 0.0 && left > spare).then(|| spare.max(theme::metric::NARROW_DOCK).min(left))
}

#[cfg(test)]
mod dock_width_tests {
    use super::dock_widths;
    use crate::theme::metric::{DOCK, NARROW_DOCK, RAIL, RIGHT_DOCK};

    #[test]
    fn the_left_dock_gives_way_only_in_a_small_window() {
        // The design's window: both docks as drawn.
        assert_eq!(dock_widths(1440.0 - RAIL, DOCK, RIGHT_DOCK), None);
        // The smallest: the left dock as narrow as it goes, the right as it is.
        assert_eq!(dock_widths(900.0 - RAIL, DOCK, RIGHT_DOCK), Some(NARROW_DOCK));
        // In between, just enough to leave the viewport its width.
        let room = 1000.0 - RAIL;
        let left = dock_widths(room, DOCK, RIGHT_DOCK).expect("1000 is too narrow for both");
        assert!((room - left - RIGHT_DOCK - crate::theme::metric::MIN_VIEWPORT).abs() < 0.01);
        // With the right dock folded away there is room again.
        assert_eq!(dock_widths(900.0 - RAIL, DOCK, 0.0), None);
        // No left dock, nothing to narrow.
        assert_eq!(dock_widths(900.0 - RAIL, 0.0, RIGHT_DOCK), None);
    }
}

/// A resizable dock: its own `range` and `default`, or, when the window is
/// too small for it ([`dock_widths`]), `narrow` points wide at most.
///
/// The narrowed dock is kept under an id of its own, so the width someone
/// dragged the dock to is still there when the window grows again: egui
/// keeps a panel's last width, and a dock squeezed under its own id would
/// stay squeezed.
fn dock(
    on_left: bool,
    id: &'static str,
    narrow: Option<f32>,
    range: std::ops::RangeInclusive<f32>,
    default: f32,
) -> egui::Panel {
    let panel = |salt: (&'static str, bool)| if on_left { egui::Panel::left(salt) } else { egui::Panel::right(salt) };
    match narrow {
        None => panel((id, false)).resizable(true).size_range(range).default_size(default),
        Some(width) => {
            let floor = theme::metric::NARROW_DOCK.min(width);
            panel((id, true)).resizable(true).size_range(floor..=width).default_size(width)
        }
    }
}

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
            painter.rect_filled(left, 0.0, theme::canvas());
            painter.rect_filled(right, 0.0, theme::ink());
        }
        painter.rect_filled(rect.shrink(1.0), 4.0, Color32::from_rgba_unmultiplied(r, g, b, alpha));
        if selected {
            painter.rect_stroke(
                rect,
                4.0,
                egui::Stroke::new(2.0, theme::accent()),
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
/// it is a plate, a brick or the custom step the same menu sets. Neither is
/// ever less than one LDU. A drag on the gizmo steps by the same.
fn nudge_step(build: &crate::settings::Build) -> (i32, i32) {
    (build.across_ldu(), build.vertical_ldu())
}

/// A step's length as the status line says it: studs across, plates up, and
/// LDU for a height that is not whole plates.
fn step_words(ldu: i32, vertical: bool) -> String {
    let trim = |v: f32| {
        let s = format!("{v:.2}");
        s.trim_end_matches('0').trim_end_matches('.').to_owned()
    };
    if vertical {
        let plates = ldu as f32 / LDU_PER_PLATE;
        match ldu {
            8 => t("one plate").into(),
            _ if ldu % LDU_PER_PLATE as i32 == 0 => tf("{n} plates", &[("n", &trim(plates))]),
            _ => tf("{n} LDU", &[("n", &ldu)]),
        }
    } else if ldu == 20 {
        t("one stud").into()
    } else {
        tf("{studs} studs", &[("studs", &trim(ldu as f32 / LDU_PER_STUD))])
    }
}

/// Which way, along the world's X or Z, an arrow key moves on the screen
/// of a camera turned `yaw` about the vertical: one unit, its sign the
/// direction. Up is away from the viewer, Right to the right, each snapped
/// to the world axis closest to it; Right is always square to Up, so the
/// four keys never share an axis, even seen corner on.
fn nudge_direction(yaw: f32, key: egui::Key) -> Option<Pos> {
    // The eye is at +(sin yaw, cos yaw) from the target, so away from the
    // viewer, on the ground, is the opposite.
    let (fx, fz) = (-yaw.sin(), -yaw.cos());
    let away = if fx.abs() >= fz.abs() { Pos::new(fx.signum() as i32, 0, 0) } else { Pos::new(0, 0, fz.signum() as i32) };
    // Away × up: the screen's right, on the ground.
    let right = Pos::new(-away.z, 0, away.x);
    let neg = |p: Pos| Pos::new(-p.x, -p.y, -p.z);
    match key {
        egui::Key::ArrowUp => Some(away),
        egui::Key::ArrowDown => Some(neg(away)),
        egui::Key::ArrowRight => Some(right),
        egui::Key::ArrowLeft => Some(neg(right)),
        _ => None,
    }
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
        .tip(why);
}

fn kv(ui: &mut egui::Ui, key: &str, value: &str) {
    // Key and value on one line when both fit, the value under the key when
    // they do not: right-aligned into a line already holding the key, a long
    // value was drawn over it.
    let width = |text: &str, font: egui::FontId| ui.painter().layout_no_wrap(text.to_owned(), font, theme::ink_muted()).size().x;
    let needed = width(key, egui::FontId::proportional(crate::theme::text::BODY))
        + width(value, egui::FontId::monospace(crate::theme::text::BODY))
        + ui.spacing().item_spacing.x * 2.0;
    if needed > ui.available_width() {
        ui.label(RichText::new(key).color(theme::ink_muted()).size(crate::theme::text::BODY));
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(RichText::new(value).monospace().size(crate::theme::text::BODY));
            });
        });
        return;
    }
    ui.horizontal(|ui| {
        ui.label(RichText::new(key).color(theme::ink_muted()).size(crate::theme::text::BODY));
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
    let stops = theme::viewport::HEAT.map(|c| theme::line(c, 1.0));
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
    let Some(id) = segment else {
        let [r, g, b, a] = theme::line(theme::viewport::no_piece(), 1.0);
        return [r.powf(2.2), g.powf(2.2), b.powf(2.2), a];
    };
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
    fn local_arrows_and_ring_follow_the_part_and_keep_it_on_the_grid() {
        let Some(mut app) = super::p1photo::tests::app() else { return };
        let brick = app.catalog.find("3001").expect("the library has the brick");
        // On its side: turned a quarter about Z, so its own up is the world's
        // X (one way or the other).
        let side = Orientation::from_matrix([0, 1, 0, -1, 0, 0, 0, 0, 1]).expect("a lattice turn");
        let id = app.workspace.add_part(&app.catalog, brick, 4, Pos::new(0, 0, 0), side, StepId::FIRST).expect("room");
        app.selection.set_one(Some(id));
        let was = app.workspace.model().get(id).expect("there").placement;
        let drag = |app: &LitorApp, handle| GizmoDrag {
            handle,
            grab: 0.0,
            pivot: Pos::new(0, 0, 0),
            from: vec![(id, was)],
            applied: 0,
            about: None,
            axes: app.gizmo_axes(),
            ring_axis: app.turn_axis(),
            floor: None,
            clone_of: None,
        };

        app.tool = Tool::Move;
        app.tool_options.space = litor_build::turn::Space::World;
        assert_eq!(app.gizmo_axes(), [Vec3::X, Vec3::Y, Vec3::Z]);
        app.tool_options.space = litor_build::turn::Space::Local;
        let up = app.gizmo_axes()[1];
        assert!((up.abs() - Vec3::X).length() < 1e-6, "the part's up is the world's X: {up}");
        // One step along its own up: across the world, and still on the grid.
        let moved = app.gizmo_placements(&drag(&app, Handle::Axis(1)), 1);
        let (pos, orient) = moved[0].1.grid().expect("on the grid");
        assert_eq!(orient, side);
        assert_eq!((pos.y, pos.z), (0, 0));
        assert_ne!(pos.x, 0);

        // The ring about its own up: four quarter turns come home exactly.
        app.tool = Tool::Rotate;
        app.tool_options.turn_axis = viewport_chrome::TurnAxis::Y;
        let turn = drag(&app, Handle::Ring);
        assert!((turn.ring_axis.abs() - Vec3::X).length() < 1e-6);
        let quarter = (std::f32::consts::FRAC_PI_2 / app.tool_options.step.drag_radians()).round() as i32;
        assert_eq!(app.gizmo_placements(&turn, 4 * quarter)[0].1, was);
        let once = app.gizmo_placements(&turn, quarter)[0].1;
        assert_eq!(once.grid().map(|(p, _)| p), Some(Pos::new(0, 0, 0)), "turned in place");
        assert_ne!(once, was);
    }

    #[test]
    fn a_copy_goes_onto_the_system_clipboard_so_that_ctrl_v_reaches_the_paste() {
        // egui-winit turns Ctrl+V into a paste event only when the system
        // clipboard holds text or an image. A copy of parts writes LDraw text
        // there, so the event comes; and any paste event outside a text field
        // pastes the parts.
        let Some(mut app) = super::p1photo::tests::app() else { return };
        app.home_open = false;
        app.tab = Tab::Build;
        // A 1 x 1, so the copy one stud across lands beside it, not in it.
        let brick = app.catalog.find("3005").expect("the library has the brick");
        let id = app
            .workspace
            .add_part(&app.catalog, brick, 4, Pos::new(0, 0, 0), Orientation::IDENTITY, StepId::FIRST)
            .expect("room");
        app.selection.set_one(Some(id));
        app.run(command::Command::Copy);

        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| app.flush_clip_text(ui.ctx()));
        out.textures_delta.clear();
        let written: Vec<String> = out
            .platform_output
            .commands
            .iter()
            .filter_map(|c| match c {
                egui::OutputCommand::CopyText(text) => Some(text.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(written.len(), 1);
        assert!(written[0].lines().any(|l| l.starts_with("1 4 ") && l.ends_with("3005.dat")), "{}", written[0]);

        let before = app.workspace.model().len();
        let paste = egui::RawInput { events: vec![egui::Event::Paste(written[0].clone())], ..Default::default() };
        ctx.run_ui(paste, |ui| app.run_clipboard_keys(ui.ctx(), false)).textures_delta.clear();
        assert_eq!(app.workspace.model().len(), before + 1, "pasted");
        let pasted = app.selection.primary().expect("the copy is selected");
        assert_ne!(pasted, id, "under a new id");

        // In a text field the paste is the field's.
        let paste = egui::RawInput { events: vec![egui::Event::Paste("x".into())], ..Default::default() };
        ctx.run_ui(paste, |ui| app.run_clipboard_keys(ui.ctx(), true)).textures_delta.clear();
        assert_eq!(app.workspace.model().len(), before + 1);
    }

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
        let grid = |studs: f32| crate::settings::Build { grid_studs: studs, ..Default::default() };
        assert_eq!(nudge_step(&grid(1.0)), (20, 8), "one stud across, one plate up");
        assert_eq!(nudge_step(&grid(2.0)), (40, 8));
        assert_eq!(nudge_step(&grid(0.5)), (10, 8), "half a stud is a real offset");
        assert_eq!(nudge_step(&grid(0.25)), (5, 8));
    }

    #[test]
    fn a_custom_step_moves_the_arrows_the_gizmo_and_says_how_far() {
        let mut b = crate::settings::Build::default();
        b.set_custom_grid(30.0);
        b.set_custom_vertical(4.0);
        assert_eq!(nudge_step(&b), (30, 4), "a stud and a half across, half a plate up");
        b.set_vertical_preset(3);
        assert_eq!(nudge_step(&b), (30, 24), "a brick");
        assert_eq!(step_words(30, false), "1.5 studs");
        assert_eq!(step_words(20, false), "one stud");
        assert_eq!(step_words(1, false), "0.05 studs");
        assert_eq!(step_words(8, true), "one plate");
        assert_eq!(step_words(24, true), "3 plates");
        assert_eq!(step_words(4, true), "4 LDU");
        // The gizmo's drag rounds to the same step the arrows take.
        assert_eq!(quantise(44.0, 30.0), 1);
        assert_eq!(quantise(46.0, 30.0), 2);
    }

    #[test]
    fn the_arrow_keys_nudge_by_the_custom_steps() {
        let Some(mut app) = super::p1photo::tests::app() else { return };
        app.home_open = false;
        app.tab = Tab::Build;
        let brick = app.catalog.find("3005").expect("the library has the brick");
        let id = app
            .workspace
            .add_part(&app.catalog, brick, 4, Pos::new(0, 0, 0), Orientation::IDENTITY, StepId::FIRST)
            .expect("room");
        app.selection.set_one(Some(id));
        app.settings.build.set_custom_grid(30.0);
        app.settings.build.set_custom_vertical(4.0);
        app.camera.yaw = 0.0;
        app.nudge(egui::Key::ArrowRight, false);
        let at = |app: &LitorApp| app.workspace.model().get(id).expect("there").placement.grid().expect("on the grid").0;
        assert_eq!(at(&app), Pos::new(30, 0, 0), "{}", app.status);
        assert!(app.status.contains("1.5 studs"), "{}", app.status);
        app.nudge(egui::Key::ArrowUp, true);
        assert_eq!(at(&app), Pos::new(30, 4, 0), "{}", app.status);
        assert!(app.status.contains("4 LDU"), "{}", app.status);
    }

    #[test]
    fn the_arrows_follow_the_camera_snapped_to_the_nearest_world_axis() {
        use egui::Key::{ArrowDown, ArrowLeft, ArrowRight, ArrowUp};
        let dir = |yaw: f32, key| nudge_direction(yaw, key).unwrap();
        // Seen from +Z, as the arrows always moved: up is -Z, right is +X.
        assert_eq!(dir(0.0, ArrowUp), Pos::new(0, 0, -1));
        assert_eq!(dir(0.0, ArrowRight), Pos::new(1, 0, 0));
        assert_eq!(dir(0.0, ArrowDown), Pos::new(0, 0, 1));
        assert_eq!(dir(0.0, ArrowLeft), Pos::new(-1, 0, 0));
        // From behind, the other way round.
        let pi = std::f32::consts::PI;
        assert_eq!(dir(pi, ArrowUp), Pos::new(0, 0, 1));
        assert_eq!(dir(pi, ArrowRight), Pos::new(-1, 0, 0));
        // From +X: up is -X, right is -Z.
        assert_eq!(dir(pi / 2.0, ArrowUp), Pos::new(-1, 0, 0));
        assert_eq!(dir(pi / 2.0, ArrowRight), Pos::new(0, 0, -1));
        // The default camera, mostly from -X: up is +X.
        assert_eq!(dir(-0.9, ArrowUp), Pos::new(1, 0, 0));
        assert_eq!(dir(-0.9, ArrowRight), Pos::new(0, 0, 1));
        // Corner on, Up and Right still take different axes.
        for k in 0..64 {
            let yaw = k as f32 * pi / 32.0;
            let (u, r) = (dir(yaw, ArrowUp), dir(yaw, ArrowRight));
            assert_eq!(u.x * r.x + u.z * r.z, 0, "square at yaw {yaw}");
            assert_eq!(u.y, 0);
        }
        assert_eq!(nudge_direction(0.0, egui::Key::A), None);
    }

    #[test]
    fn a_step_is_never_nothing() {
        // A grid size small enough to round to zero would freeze the arrows.
        let grid = |studs: f32| crate::settings::Build { grid_studs: studs, ..Default::default() };
        assert_eq!(nudge_step(&grid(0.0)), (1, 8));
        assert_eq!(nudge_step(&grid(0.01)), (1, 8));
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
            let mut chars = line.chars().peekable();
            while let Some(c) = chars.next() {
                match c {
                    // A comment, quotes and all, is for us, not the screen.
                    '/' if !in_string && chars.peek() == Some(&'/') => break,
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
        assert_eq!(undrawable("kit::button(ui, \"\u{ff0b}\")"), vec!['\u{ff0b}']);
        assert_eq!(undrawable("kit::button(ui, \"\u{25b2}\")"), vec!['\u{25b2}']);
        // And it must not flag what the font does have, nor anything outside
        // a string: comments are for us, not for the screen.
        assert!(undrawable("ui.label(\"1 · 2 × 3\")").is_empty());
        assert!(undrawable("// \u{25b2} in a comment is fine").is_empty());
        assert!(undrawable("// \"\u{25b2}\" quoted in a comment too").is_empty());
        assert_eq!(undrawable("t(\"a // b \u{25b2}\")"), vec!['\u{25b2}'], "a // inside a string is not a comment");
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
        ("app/menu.rs", include_str!("app/menu.rs")),
        ("app/palette.rs", include_str!("app/palette.rs")),
        ("app/p1build.rs", include_str!("app/p1build.rs")),
        ("app/p1pose.rs", include_str!("app/p1pose.rs")),
        ("app/p1photo.rs", include_str!("app/p1photo.rs")),
        ("app/p1history.rs", include_str!("app/p1history.rs")),
        ("app/p1palette.rs", include_str!("app/p1palette.rs")),
        ("app/p1reference.rs", include_str!("app/p1reference.rs")),
        ("app/left_dock.rs", include_str!("app/left_dock.rs")),
        ("app/p1analyze.rs", include_str!("app/p1analyze.rs")),
        ("app/p1steps.rs", include_str!("app/p1steps.rs")),
        ("app/steps_panel.rs", include_str!("app/steps_panel.rs")),
        ("app/shell.rs", include_str!("app/shell.rs")),
        ("app/inspector.rs", include_str!("app/inspector.rs")),
        ("app/pose_docks.rs", include_str!("app/pose_docks.rs")),
        ("app/undo.rs", include_str!("app/undo.rs")),
        ("app/viewport_chrome.rs", include_str!("app/viewport_chrome.rs")),
        ("app/measure.rs", include_str!("app/measure.rs")),
        ("app/lefa/mod.rs", include_str!("app/lefa/mod.rs")),
        ("app/lefa/connect.rs", include_str!("app/lefa/connect.rs")),
        ("app/lefa/remote.rs", include_str!("app/lefa/remote.rs")),
        ("app/lefa/indicator.rs", include_str!("app/lefa/indicator.rs")),
        ("ui/lefa.rs", include_str!("ui/lefa.rs")),
        ("app/lefa/share.rs", include_str!("app/lefa/share.rs")),
        ("app/lefa/sync.rs", include_str!("app/lefa/sync.rs")),
        ("ui/lefa_share.rs", include_str!("ui/lefa_share.rs")),
        ("app/lefa/feedback.rs", include_str!("app/lefa/feedback.rs")),
        ("app/lefa/feedback/exports.rs", include_str!("app/lefa/feedback/exports.rs")),
        ("ui/lefa_feedback.rs", include_str!("ui/lefa_feedback.rs")),
        ("ui/mod.rs", include_str!("ui/mod.rs")),
        ("ui/build.rs", include_str!("ui/build.rs")),
        ("ui/parts.rs", include_str!("ui/parts.rs")),
        ("ui/structure.rs", include_str!("ui/structure.rs")),
        ("ui/inspector.rs", include_str!("ui/inspector.rs")),
        ("ui/photo.rs", include_str!("ui/photo.rs")),
        ("ui/pose.rs", include_str!("ui/pose.rs")),
        ("ui/steps.rs", include_str!("ui/steps.rs")),
        ("ui/pose/rig.rs", include_str!("ui/pose/rig.rs")),
        ("ui/pose/joint.rs", include_str!("ui/pose/joint.rs")),
        ("ui/pose/library.rs", include_str!("ui/pose/library.rs")),
        ("ui/analyze.rs", include_str!("ui/analyze.rs")),
        ("ui/settings.rs", include_str!("ui/settings.rs")),
        ("ui/shortcuts.rs", include_str!("ui/shortcuts.rs")),
        ("ui/command_palette.rs", include_str!("ui/command_palette.rs")),
        ("app/prefs.rs", include_str!("app/prefs.rs")),
        ("ui/help.rs", include_str!("ui/help.rs")),
        ("ui/home.rs", include_str!("ui/home.rs")),
        ("app/home.rs", include_str!("app/home.rs")),
        ("app/onboarding.rs", include_str!("app/onboarding.rs")),
        ("ui/onboarding.rs", include_str!("ui/onboarding.rs")),
        ("app/import_flow.rs", include_str!("app/import_flow.rs")),
        ("app/open_flow.rs", include_str!("app/open_flow.rs")),
        ("app/background.rs", include_str!("app/background.rs")),
        ("ui/dialogs.rs", include_str!("ui/dialogs.rs")),
        ("ui/history.rs", include_str!("ui/history.rs")),
        ("ui/export.rs", include_str!("ui/export.rs")),
        ("app/history_drawer.rs", include_str!("app/history_drawer.rs")),
        ("app/export_center.rs", include_str!("app/export_center.rs")),
        ("app/instructions.rs", include_str!("app/instructions.rs")),
        ("ui/instructions.rs", include_str!("ui/instructions.rs")),
        ("status.rs", include_str!("status.rs")),
        ("settings.rs", include_str!("settings.rs")),
        ("i18n.rs", include_str!("i18n.rs")),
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
        // No ordinary tooltip shows on a disabled widget, so a control that
        // can be greyed out without `disabled_tip` (`ui::kit::Tip`) is a dead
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
                    rest[..end].contains("disabled_tip("),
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
