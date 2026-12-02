//! The PHOTO workspace.
//!
//! Alpha 1 of `docs/litor_architecture_v0.2.md` §25.2 — the first stage meant
//! to be shippable on its own. The argument (§28) is that a creator already
//! pays for this step, in days spent learning Blender; the job here is to make
//! it a panel of presets instead.
//!
//! The scene itself lives in `litor_photo`. This module is only the UI over it:
//!
//! * **Left dock** — the stage (the model's instances, the backdrop, the
//!   lights), and the shots kept so far.
//! * **Right dock** — the shot being worked on, in three tabs: Camera, Look
//!   and Output, with Update shot and Take photo under them.
//! * **Bottom tabs** — the shots as a strip of cards, and the render queue.
//! * **Camera view** — the frame, its guides and the notes around it.
//!
//! Nothing here reads the app: the app hands over plain data ([`Docks`],
//! [`Info`]) and acts on the [`PanelAction`] that comes back, so every piece
//! can be driven from a test.

use std::sync::Arc;

use egui::{Align2, Color32, FontId, Margin, Rect, Response, RichText, Sense, Stroke, Ui, pos2, vec2};
use glam::Vec3;
use litor_photo::real::RealPreset;
use litor_photo::stage::{Finish, Layout, Stage, StageInstance};
use litor_photo::{AspectRatio, Backdrop, CameraPreset, ExportSize, ImageFormat, LightingPreset, Scene};
use ultima_egui::icons as lucide;

use crate::i18n::{plural, t, tf};
use crate::theme;
use crate::ui::kit::{self, Tip};

pub(crate) mod anim;
pub use anim::{AnimAction, AnimDone, AnimDraft, AnimInfo, AnimProgress, anim_path, anim_preview_frame};

/// Either dock's inset, left and right.
pub const PAD: f32 = theme::space::XXL;
/// A row with two lines: a name and a line under it.
const TWO_LINE: f32 = 44.0;
/// A shot's thumbnail in the list.
const THUMB: egui::Vec2 = egui::vec2(56.0, 32.0);
/// The width of a field's label, left of the field.
const LABEL_WIDTH: f32 = 76.0;
/// LDraw units to millimetres: a stud is 20 LDU and 8 mm.
const MM_PER_LDU: f32 = 0.4;

/// What a control the camera lock greys out says on hover.
const CAMERA_LOCKED: &str = "The camera is locked — turn off Lock camera to move it";

/// The aspect ratios the Camera tab offers; the rest wait behind More.
const ASPECTS: [AspectRatio; 5] = [
    AspectRatio::Square,
    AspectRatio::Portrait45,
    AspectRatio::Landscape169,
    AspectRatio::Vertical916,
    AspectRatio::Landscape32,
];

/// The sizes the Output tab offers.
const SIZES: [ExportSize; 3] = [ExportSize::Hd1080, ExportSize::Qhd1440, ExportSize::Uhd4K];

fn size_label(size: ExportSize) -> &'static str {
    match size {
        ExportSize::Hd720 => "720",
        ExportSize::Hd1080 => "1080",
        ExportSize::Qhd1440 => "1440",
        ExportSize::Uhd4K => "4K",
        ExportSize::Print3000 => t("Print"),
    }
}

/// A focal length as the docks write it.
pub fn lens_label(mm: f32) -> String {
    format!("{mm:.0} mm")
}

// ---------------------------------------------------------------------------
// the camera view
// ---------------------------------------------------------------------------

/// The part of the viewport the photograph may fill.
///
/// The option bar sits over the top of the viewport and the shot's name above
/// the frame; the exposure readouts sit under it. The frame keeps clear of all
/// three rather than running under them. A viewport too small to give that
/// room gives the frame all of it.
pub fn frame_area(viewport: Rect) -> Rect {
    let area = Rect::from_min_max(viewport.min + vec2(64.0, 76.0), viewport.max - vec2(64.0, 44.0));
    if area.width() < 160.0 || area.height() < 120.0 { viewport } else { area }
}

/// The photo frame inside a viewport, and the letterbox around it.
///
/// The window is whatever shape the user dragged it to; the photograph is not.
/// Showing the difference is the point — a composition guide over the wrong
/// rectangle is worse than no guide.
pub fn frame_rect(available: egui::Rect, aspect: AspectRatio) -> egui::Rect {
    let (w, h) = aspect.fit_within((available.width(), available.height()));
    egui::Rect::from_center_size(available.center(), egui::vec2(w, h))
}

/// Draw the composition guides over the photo frame.
pub fn paint_guides(painter: &egui::Painter, rect: egui::Rect, scene: &Scene) {
    let line = Stroke::new(1.0, theme::ink().gamma_multiply(0.28));

    if scene.guides.thirds {
        for i in 1..3 {
            let t = i as f32 / 3.0;
            let x = rect.left() + rect.width() * t;
            let y = rect.top() + rect.height() * t;
            painter.line_segment([egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom())], line);
            painter.line_segment([egui::pos2(rect.left(), y), egui::pos2(rect.right(), y)], line);
        }
    }

    if scene.guides.centre {
        let centre = rect.center();
        let arm = rect.height().min(rect.width()) * 0.04;
        let strong = Stroke::new(1.0, theme::ink().gamma_multiply(0.47));
        painter.line_segment(
            [egui::pos2(centre.x - arm, centre.y), egui::pos2(centre.x + arm, centre.y)],
            strong,
        );
        painter.line_segment(
            [egui::pos2(centre.x, centre.y - arm), egui::pos2(centre.x, centre.y + arm)],
            strong,
        );
    }

    if scene.guides.safe_area {
        // The 5% margin print and broadcast keep clear of anything important.
        // Dashed, so it never reads as the frame's own edge.
        let safe = rect.shrink2(egui::vec2(rect.width() * 0.05, rect.height() * 0.05));
        let corners = [safe.left_top(), safe.right_top(), safe.right_bottom(), safe.left_bottom(), safe.left_top()];
        painter.extend(egui::Shape::dashed_line(&corners, Stroke::new(1.0, theme::ink().gamma_multiply(0.35)), 4.0, 4.0));
    }

    // The frame edge, always: it is what says where the photo ends.
    painter.rect_stroke(rect, 0.0, Stroke::new(1.0, theme::edge()), egui::StrokeKind::Outside);
}

/// Dim everything outside the photo frame.
pub fn paint_letterbox(painter: &egui::Painter, available: egui::Rect, frame: egui::Rect) {
    let shade = theme::canvas().gamma_multiply(0.6);
    let full = available;
    // Four bands around the frame.
    for rect in [
        egui::Rect::from_min_max(full.left_top(), egui::pos2(full.right(), frame.top())),
        egui::Rect::from_min_max(egui::pos2(full.left(), frame.bottom()), full.right_bottom()),
        egui::Rect::from_min_max(
            egui::pos2(full.left(), frame.top()),
            egui::pos2(frame.left(), frame.bottom()),
        ),
        egui::Rect::from_min_max(
            egui::pos2(frame.right(), frame.top()),
            egui::pos2(full.right(), frame.bottom()),
        ),
    ] {
        if rect.is_positive() {
            painter.rect_filled(rect, 0.0, shade);
        }
    }
}

/// The words around the photograph: above it, the shot and what it will be
/// saved as; inside its top right, that this is a live preview; under it,
/// the exposure readouts.
pub fn paint_frame_notes(painter: &egui::Painter, frame: Rect, shot: Option<&str>, scene: &Scene) {
    let (w, h) = scene.export_resolution();
    let spec = format!("{} · {w} × {h} · {}", scene.aspect.label(), lens_label(scene.lens.focal_length_mm));
    let mut x = frame.left();
    let baseline = frame.top() - theme::space::SM;
    if let Some(name) = shot {
        let g = painter.layout_no_wrap(name.to_owned(), FontId::proportional(theme::text::LABEL), theme::ink());
        let at = pos2(x, baseline - g.size().y);
        x += g.size().x + theme::space::SM;
        painter.galley(at, g, theme::ink());
    }
    let g = painter.layout_no_wrap(spec, FontId::proportional(theme::text::LABEL), theme::ink_muted());
    painter.galley(pos2(x, baseline - g.size().y), g, theme::ink_muted());

    // Inside the frame, top right. No dot: nothing about it needs a look.
    let live = note_chip(painter, frame.right_top() + vec2(-theme::space::SM, theme::space::SM), Align2::RIGHT_TOP, t("Live preview · fast"), theme::ink());
    let _ = live;

    // Under the frame: what the light is set to.
    let mut at = frame.left_bottom() + vec2(0.0, theme::space::SM);
    for text in exposure_readouts(scene) {
        let rect = note_chip(painter, at, Align2::LEFT_TOP, &text, theme::ink_muted());
        at.x = rect.right() + theme::space::XS;
    }
}

/// The readouts under the frame: exposure, colour temperature, shadows.
pub fn exposure_readouts(scene: &Scene) -> [String; 3] {
    [
        format!("EV {:+.1}", scene.exposure_ev),
        format!("{:.0} K", scene.lighting.key.temperature_k),
        tf("Shadows {pct}%", &[("pct", &format!("{:.0}", scene.lighting.shadow_strength * 100.0))]),
    ]
}

/// A small note on the camera view, anchored at `at`.
fn note_chip(painter: &egui::Painter, at: egui::Pos2, anchor: Align2, text: &str, ink: Color32) -> Rect {
    let g = painter.layout_no_wrap(text.to_owned(), FontId::proportional(theme::text::LABEL), ink);
    let size = g.size() + vec2(theme::space::MD * 2.0, theme::space::XS * 2.0);
    let rect = anchor.anchor_size(at, size);
    painter.rect(rect, theme::radius::ITEM, theme::panel(), Stroke::new(1.0, theme::hairline_colour()), egui::StrokeKind::Inside);
    painter.galley(rect.min + vec2(theme::space::MD, theme::space::XS), g, ink);
    rect
}

/// What the outdated-shot banner asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutdatedAction {
    /// Leave the saved image as it is, and stop saying so.
    Keep,
    /// Render the shot again, from the model as it is now.
    Rerender,
}

/// The banner's first line: which revision the image is of, and which the
/// model is at now. `None` is a model never saved, which has no revision
/// numbers to quote.
pub fn outdated_title(name: &str, taken: Option<u64>, now: Option<u64>) -> String {
    match (taken, now) {
        (Some(then), Some(n)) if n > then => {
            tf("{name} was taken on rev {t} · the model is now rev {n}", &[("name", &name), ("t", &then), ("n", &n)])
        }
        (Some(then), _) => tf("{name} was taken on rev {t} · the model has changed since", &[("name", &name), ("t", &then)]),
        _ => tf("{name} was taken before the model last changed", &[("name", &name)]),
    }
}

/// The banner's second line.
pub const OUTDATED_BODY: &str = "The preview shows the current model; the saved image does not.";

/// The banner over the camera view when the shot's saved image is of an
/// older model: what happened, and the two ways on.
pub fn outdated_banner(ui: &mut Ui, title: &str) -> Option<OutdatedAction> {
    let mut picked = None;
    egui::Frame::NONE
        .fill(theme::panel())
        .stroke(Stroke::new(1.0, theme::warn()))
        .corner_radius(theme::radius::BAR)
        .inner_margin(Margin::symmetric(theme::space::XL as i8, theme::space::MD as i8))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = theme::space::MD;
                crate::ui::inspector::glyph(ui, lucide::TRIANGLE_ALERT, theme::warn());
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = theme::space::XXS;
                    ui.label(RichText::new(title).size(theme::text::BODY).color(theme::ink()));
                    ui.label(RichText::new(t(OUTDATED_BODY)).size(theme::text::LABEL).color(theme::ink_muted()));
                });
                if ui
                    .add(ultima_egui::Button::new(t("Keep old image")).ghost().size(ultima_egui::Size::Sm))
                    .tip(t("Keep the saved image and stop marking this shot"))
                    .clicked()
                {
                    picked = Some(OutdatedAction::Keep);
                }
                if ui
                    .add(
                        ultima_egui::Button::new(t("Re-render"))
                            .secondary()
                            .size(ultima_egui::Size::Sm)
                            .leading_icon(lucide::REFRESH_CW),
                    )
                    .tip(t("Render the shot again from the model as it is now"))
                    .clicked()
                {
                    picked = Some(OutdatedAction::Rerender);
                }
            });
        });
    picked
}

// ---------------------------------------------------------------------------
// state
// ---------------------------------------------------------------------------

/// Outcome of the panel: which controls the user touched this frame.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct PanelAction {
    /// A camera preset was chosen; the viewport should reframe.
    pub apply_camera: Option<CameraPreset>,
    /// The user asked for the photo to be written out.
    pub export: bool,
    pub shot: Option<ShotAction>,
    pub stage: Option<StageAction>,
    /// Something about the stage changed and the picture must be rebuilt.
    pub stage_changed: bool,
    pub batch: Option<BatchAction>,
    pub hdri: Option<HdriAction>,
    /// Focus on the middle of what is on the stage.
    pub focus_subject: bool,
    /// Move a shot from one place in the list to before another: `(from,
    /// to)`, `to` counted in the list as it stands.
    pub reorder: Option<(usize, usize)>,
    /// Write the picture as it stands into the current shot.
    pub update_shot: bool,
    /// Choose the folder photographs are saved to.
    pub pick_folder: bool,
    /// Add to LEFA: rendered shots to the project (`app/lefa/feedback`).
    pub add_to_lefa: bool,
    /// Stop the photo being rendered.
    pub cancel_render: bool,
    /// The Animation tab: render, stop, or show what was made.
    pub animation: Option<AnimAction>,
}

/// A photo being rendered, as the footer shows it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rendering {
    pub size: (u32, u32),
    /// What the worker said it is doing, in English; shown translated.
    pub stage: &'static str,
    /// How far through that, when it can say.
    pub fraction: Option<f32>,
}

/// Loading or dropping the environment picture.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum HdriAction {
    Load,
    Clear,
}

/// The batch render queue.
#[derive(Debug, Clone, PartialEq)]
pub enum BatchAction {
    /// Render these shots, in this order.
    Start(Vec<usize>),
    Cancel,
}

/// Where a running batch is: done, of how many.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct BatchProgress {
    pub done: usize,
    pub total: usize,
}

/// What the stage section asked for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum StageAction {
    /// Another instance, copied from the selected one.
    Add,
    Remove(usize),
    Layout(litor_photo::stage::Layout),
    /// Leave the parts selected in BUILD out of this instance.
    HideSelected(usize),
    /// Recolour an instance in the palette's colour, or give it its own back.
    Recolour(usize, bool),
    /// Fit the camera to everything on the stage.
    Frame,
    /// One instance per saved pose.
    PoseSheet,
    /// One instance per colour.
    ColorVariants,
    /// As built beside the pose in `Draft::compare_pose`.
    Comparison,
}

/// What the shot list asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShotAction {
    /// Remember everything about the picture as it stands.
    Capture,
    /// Put a saved one back — camera, light, backdrop, pose and visibility at
    /// once, because that is what a shot *is*.
    Apply(usize),
    Duplicate(usize),
    /// A copy that keeps the camera exactly, with the camera locked, for
    /// changing the pose or the colours in the same composition.
    Variant(usize),
    Rename(usize),
    Delete(usize),
    /// Make it the project's hero shot — the one picture that stands for
    /// the model — or, when it already is, make it not.
    Hero(usize),
}

/// The right dock's four tabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DockTab {
    #[default]
    Camera,
    Look,
    Output,
    /// The shot, moving: a turntable or the build growing. See [`anim`].
    Animation,
}

impl DockTab {
    pub const ALL: [Self; 4] = [Self::Camera, Self::Look, Self::Output, Self::Animation];

    pub fn label(self) -> &'static str {
        match self {
            Self::Camera => t("Camera"),
            Self::Look => t("Look"),
            Self::Output => t("Output"),
            Self::Animation => t("Animation"),
        }
    }
}

/// What the app knows about one shot that the shot itself does not say.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ShotInfo {
    /// A small render of it, once there is one.
    pub thumb: Option<egui::TextureId>,
    /// Its saved image is of an older model than the one open now.
    pub outdated: bool,
}

/// What the app tells the docks each frame: things worked out from the
/// model, the catalogue and the clock, which the docks cannot see.
#[derive(Debug, Clone, Default)]
pub struct Info {
    /// One per shot, in order.
    pub shots: Vec<ShotInfo>,
    /// The model's name, for file names and the stage's first row.
    pub project: String,
    /// Today as `YYYYMMDD`, for file names.
    pub date: String,
    /// The middle of the model, in LDU, for "Looks at".
    pub model_centre: Option<[f32; 3]>,
    /// Per stage instance: the name of the one colour it is painted, if it
    /// is painted one.
    pub instance_colours: Vec<Option<String>>,
    /// The revision the saved model is at; `None` before the first save.
    pub revision: Option<u64>,
}

/// What the PHOTO panel is editing between frames.
#[derive(Debug, Default, Clone)]
pub struct Draft {
    /// The name being typed for the shot being renamed.
    pub shot_name: String,
    pub renaming: Option<usize>,
    /// The rename box wants the keyboard on its first frame.
    pub rename_focus: bool,
    /// The last colours a custom backdrop was given, so switching away and
    /// back does not throw them away.
    pub solid: Option<[f32; 3]>,
    pub gradient: Option<([f32; 3], [f32; 3])>,
    /// The stage instance the controls edit.
    pub stage_selected: usize,
    /// Whether that instance's controls are showing under its row.
    pub stage_open: bool,
    /// Shots ticked for the next batch render.
    pub batch: std::collections::BTreeSet<usize>,
    /// A layout leaves the camera where it is.
    pub keep_camera: bool,
    /// The pose a comparison sets beside the model as built.
    pub compare_pose: Option<String>,
    /// The name the next kept look is given.
    pub look_name: String,
    /// The name the next kept export preset is given.
    pub export_name: String,
    /// The right dock's tab.
    pub tab: DockTab,
    /// The shot the right dock is about: the last one applied or saved.
    pub current: Option<usize>,
    /// The framing preset last applied, and the camera it left: the chip
    /// stays lit only while the camera is still exactly there.
    pub framing: Option<(CameraPreset, litor_photo::Camera)>,
    /// The backdrop hidden by the stage's eye or the transparent switch, to
    /// put back.
    pub backdrop_before: Option<Backdrop>,
    /// Which lights were on before the stage's eye turned them all off:
    /// key, fill, rim, then the four extra.
    pub lights_before: Option<[bool; 7]>,
    /// The shot being dragged by its grip.
    pub dragging: Option<usize>,
    /// What the app knows this frame. See [`Info`].
    pub info: Info,
    /// The Animation tab's preview, and what the app says about its render.
    pub anim: AnimDraft,
}

/// Everything either dock reads and edits.
pub struct Docks<'a> {
    pub scene: &'a mut Scene,
    pub stage: &'a mut Stage,
    pub draft: &'a mut Draft,
    pub settings: &'a mut crate::settings::Photo,
    pub shots: &'a [litor_photo::Shot],
    /// Saved poses, by name.
    pub poses: &'a [String],
    /// The last thing the export said; an error shows above the footer.
    pub status: &'a str,
    /// The photo being rendered, if one is.
    pub rendering: Option<Rendering>,
}

/// A look: light, backdrop, exposure and finish together. Twelve: the
/// eleven finished looks `litor_photo` has, and Plain, which is none of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LookPreset {
    Plain,
    Real(RealPreset),
}

impl LookPreset {
    pub fn all() -> Vec<Self> {
        std::iter::once(Self::Plain).chain(RealPreset::ALL.into_iter().map(Self::Real)).collect()
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Plain => t("Plain"),
            Self::Real(preset) => t(preset.label()),
        }
    }

    pub fn apply(self, scene: &mut Scene) {
        match self {
            Self::Plain => {
                scene.apply_lighting_preset(LightingPreset::ProductStudio);
                scene.backdrop = Backdrop::InfiniteWhite;
                scene.exposure_ev = 0.0;
                scene.real.enabled = false;
            }
            Self::Real(preset) => preset.apply(scene),
        }
    }

    /// Whether the scene is still exactly what this look gives. Comparing
    /// values cannot claim a look the lights were edited away from.
    pub fn matches(self, scene: &Scene) -> bool {
        let mut look = *scene;
        self.apply(&mut look);
        look == *scene
    }
}

/// The name of what lights the scene: a look if it still is one, a lighting
/// setup if that is all it is, otherwise just that it is the builder's own.
pub fn light_name(scene: &Scene) -> &'static str {
    if let Some(look) = LookPreset::all().into_iter().find(|l| l.matches(scene)) {
        return look.label();
    }
    LightingPreset::ALL
        .into_iter()
        .find(|p| scene.lighting.matches(*p))
        .map_or(t("Own light"), |p| t(p.label()))
}

// ---------------------------------------------------------------------------
// small pieces
// ---------------------------------------------------------------------------

/// One line of text cut to a width with an ellipsis.
fn one_line(ui: &Ui, text: &str, size: f32, width: f32, colour: Color32) -> Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), FontId::proportional(size), colour);
    job.wrap = egui::text::TextWrapping {
        max_width: width.max(1.0),
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    ui.painter().layout_job(job)
}

/// A label on the left at a fixed width, a control filling the rest.
fn field_row<R>(ui: &mut Ui, label: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(
            vec2(LABEL_WIDTH, theme::metric::FIELD),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.set_min_size(vec2(LABEL_WIDTH, theme::metric::FIELD));
                ui.label(RichText::new(label).size(theme::text::LABEL).color(theme::ink_muted()));
            },
        );
        add(ui)
    })
    .inner
}

/// A section's heading in the left dock, with its action at the right.
fn section_head(ui: &mut Ui, title: &str, right: impl FnOnce(&mut Ui)) {
    egui::Sides::new().height(theme::metric::FIELD).show(
        ui,
        |ui| {
            ui.label(RichText::new(title).size(theme::text::TITLE).color(theme::ink()));
        },
        right,
    );
    ui.add_space(theme::space::XS);
}

/// A pill to pick: outlined at rest, filled grey with a tick when chosen.
fn chip(ui: &mut Ui, text: &str, on: bool, enabled: bool) -> Response {
    let font = FontId::proportional(theme::text::BODY);
    let galley = ui.painter().layout_no_wrap(text.to_owned(), font, theme::ink());
    let tick = if on { theme::metric::ICON_SM + theme::space::XS } else { 0.0 };
    let size = vec2(galley.size().x + tick + theme::space::XL * 2.0, theme::metric::ROW);
    let enabled = enabled && ui.is_enabled();
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(size, sense);
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, enabled, on, text));
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let hovered = enabled && response.hovered();
    let fill = match (on, hovered) {
        (true, true) => theme::pressed(),
        (true, false) => theme::selected(),
        (false, true) => theme::hover(),
        (false, false) => Color32::TRANSPARENT,
    };
    let fade = if enabled { 1.0 } else { 0.5 };
    let ink = if on || hovered { theme::ink() } else { theme::ink_muted() }.gamma_multiply(fade);
    ui.painter().rect(rect, theme::radius::PILL, fill, Stroke::new(1.0, theme::edge().gamma_multiply(fade)), egui::StrokeKind::Inside);
    let mut x = rect.left() + theme::space::XL;
    if on {
        ui.painter().text(
            pos2(x + theme::metric::ICON_SM / 2.0, rect.center().y),
            Align2::CENTER_CENTER,
            lucide::CHECK,
            ultima_egui::icon_font(theme::metric::ICON_SM),
            ink,
        );
        x += tick;
    }
    ui.painter().galley(pos2(x, rect.center().y - galley.size().y / 2.0), galley, ink);
    if response.has_focus() {
        ultima_egui::paint_focus_ring(ui, rect, theme::radius::PILL);
    }
    if enabled { response.on_hover_cursor(egui::CursorIcon::PointingHand) } else { response }
}

/// Three fields side by side at equal widths.
fn three(ui: &mut Ui, add: impl FnOnce(&mut Ui, egui::Vec2)) {
    let gap = theme::space::SM;
    let width = ((ui.available_width() - gap * 2.0) / 3.0).floor();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        add(ui, vec2(width, theme::metric::FIELD));
    });
}

/// A colour picker over a linear RGB triple.
///
/// egui works in sRGB bytes and the backdrop is stored linear, so the two
/// conversions here are the whole reason this is a function rather than a
/// line at the call site.
fn edit_linear(ui: &mut Ui, label: &str, colour: &mut [f32; 3]) -> bool {
    let to_srgb = |c: f32| {
        let c = c.clamp(0.0, 1.0);
        let s = if c <= 0.003_130_8 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 };
        (s * 255.0).round() as u8
    };
    let to_linear = |b: u8| {
        let s = b as f32 / 255.0;
        if s <= 0.040_45 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
    };
    let mut bytes = [to_srgb(colour[0]), to_srgb(colour[1]), to_srgb(colour[2])];
    let changed = field_row(ui, label, |ui| ui.color_edit_button_srgb(&mut bytes).changed());
    if changed {
        *colour = [to_linear(bytes[0]), to_linear(bytes[1]), to_linear(bytes[2])];
    }
    changed
}

/// A label inside a group, above the controls it names.
fn sub(ui: &mut Ui, text: &str) {
    ui.add_space(theme::space::SM);
    theme::label(ui, text);
}

/// A part of a tab that folds away: what a dock does not need every time.
fn fold(ui: &mut Ui, title: &'static str, open: bool, add: impl FnOnce(&mut Ui)) {
    // The id stays the English title, so a fold keeps its state across languages.
    kit::collapsing(ui, ("litor.photo.section", title), t(title), open, add);
}

/// Hide the backdrop, or put back the one that was hidden.
fn toggle_backdrop(scene: &mut Scene, draft: &mut Draft) {
    if scene.backdrop == Backdrop::Transparent {
        scene.backdrop = draft.backdrop_before.take().unwrap_or_default();
    } else {
        draft.backdrop_before = Some(scene.backdrop);
        scene.backdrop = Backdrop::Transparent;
    }
}

/// Every light's switch: key, fill, rim, then the extra four.
fn light_switches(lighting: &mut litor_photo::Lighting) -> [&mut bool; 7] {
    let [a, b, c, d] = &mut lighting.extra;
    [
        &mut lighting.key.enabled,
        &mut lighting.fill.enabled,
        &mut lighting.rim.enabled,
        &mut a.enabled,
        &mut b.enabled,
        &mut c.enabled,
        &mut d.enabled,
    ]
}

/// How many lights are on.
fn lights_on(lighting: &litor_photo::Lighting) -> usize {
    let mut copy = *lighting;
    light_switches(&mut copy).into_iter().filter(|on| **on).count()
}

/// Turn every light off, or back to how they were.
fn toggle_lights(scene: &mut Scene, draft: &mut Draft) {
    let switches = light_switches(&mut scene.lighting);
    if switches.iter().any(|on| **on) {
        let mut before = [false; 7];
        for (slot, on) in before.iter_mut().zip(switches) {
            *slot = *on;
            *on = false;
        }
        draft.lights_before = Some(before);
    } else {
        let before = draft.lights_before.take().unwrap_or([true, true, true, false, false, false, false]);
        for (on, was) in switches.into_iter().zip(before) {
            *on = was;
        }
    }
}

// ---------------------------------------------------------------------------
// left dock: the stage and the shots
// ---------------------------------------------------------------------------

/// PHOTO's left dock: what is on the stage, and the shots kept so far.
pub fn context(ui: &mut Ui, d: &mut Docks<'_>) -> PanelAction {
    let mut action = PanelAction::default();
    egui::ScrollArea::vertical()
        .id_salt("litor.photo.context")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            egui::Frame::NONE
                .inner_margin(Margin {
                    left: PAD as i8,
                    right: PAD as i8,
                    top: theme::space::XL as i8,
                    bottom: PAD as i8,
                })
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = theme::space::XXS;
                    stage_section(ui, d, &mut action);
                    ui.add_space(theme::space::XL);
                    theme::hairline(ui);
                    ui.add_space(theme::space::XL);
                    shots_section(ui, d, &mut action);
                });
        });
    action
}

/// A row in the stage: what it is, a line about it, and its eye.
struct RowHit {
    clicked: bool,
    eye: bool,
}

fn stage_row(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, icon: char, name: &str, meta: &str, shown: bool, selected: bool) -> RowHit {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), TWO_LINE), Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, name));
    let meta_text = meta.to_owned();
    response.ctx.accesskit_node_builder(response.id, |node| node.set_description(meta_text));
    let eye_rect = Rect::from_center_size(
        pos2(rect.right() - theme::space::MD - theme::metric::ICON / 2.0, rect.center().y),
        egui::Vec2::splat(theme::metric::ICON + theme::space::XS * 2.0),
    );
    let eye = ui.interact(eye_rect, ui.scope_id().with(("litor.photo.eye", id)), Sense::click());
    let eye_name = tf("Show {name}", &[("name", &name)]);
    eye.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, shown, &eye_name));

    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let fill = match (selected, response.hovered()) {
            (true, true) => Some(theme::pressed()),
            (true, false) => Some(theme::selected()),
            (false, true) => Some(theme::hover()),
            (false, false) => None,
        };
        if let Some(fill) = fill {
            painter.rect_filled(rect, theme::radius::CARD, fill);
        }
        // A hidden row is still there to find; it is only dimmer.
        let dim = if shown { 1.0 } else { 0.5 };
        let left = rect.left() + theme::space::MD;
        painter.text(
            pos2(left + theme::metric::ICON_SM / 2.0, rect.center().y),
            Align2::CENTER_CENTER,
            icon,
            ultima_egui::icon_font(theme::metric::ICON_SM),
            theme::ink_muted().gamma_multiply(dim),
        );
        let x = left + theme::metric::ICON_SM + theme::space::XL;
        let width = eye_rect.left() - theme::space::SM - x;
        let name_g = one_line(ui, name, theme::text::BODY, width, theme::ink().gamma_multiply(dim));
        let meta_g = one_line(ui, meta, theme::text::LABEL, width, theme::ink_muted().gamma_multiply(dim));
        let top = rect.center().y - (name_g.size().y + meta_g.size().y + theme::space::XXS) / 2.0;
        let name_h = name_g.size().y;
        painter.galley(pos2(x, top), name_g, theme::ink());
        painter.galley(pos2(x, top + name_h + theme::space::XXS), meta_g, theme::ink_muted());
        if eye.hovered() {
            painter.rect_filled(eye_rect, theme::radius::ITEM, theme::pressed());
        }
        painter.text(
            eye_rect.center(),
            Align2::CENTER_CENTER,
            if shown { lucide::EYE } else { lucide::EYE_OFF },
            ultima_egui::icon_font(theme::metric::ICON_SM),
            if eye.hovered() { theme::ink() } else { theme::ink_muted() },
        );
        if response.has_focus() {
            ultima_egui::paint_focus_ring(ui, rect, theme::radius::CARD);
        }
    }
    let eye_clicked = eye.clicked();
    eye.on_hover_cursor(egui::CursorIcon::PointingHand)
        .tip(if shown { t("Hide it from the picture") } else { t("Show it in the picture") });
    RowHit { clicked: response.clicked() && !eye_clicked, eye: eye_clicked }
}

/// The name a stage row shows: the model's own name for the instance that is
/// just the model.
fn instance_name(inst: &StageInstance, index: usize, project: &str) -> String {
    if index == 0 && inst.name == "Main" && !project.is_empty() {
        project.to_owned()
    } else if inst.name == "Main" {
        // The saved name stays "Main"; only what is shown is translated.
        t("Main").to_owned()
    } else {
        inst.name.clone()
    }
}

/// The line under an instance: its pose and its colours.
pub fn instance_meta(inst: &StageInstance, colour: Option<&str>) -> String {
    let pose = if inst.unposed {
        t("As built").to_owned()
    } else {
        match &inst.pose {
            Some(name) => tf("Pose {name}", &[("name", name)]),
            None => t("Current pose").to_owned(),
        }
    };
    let colours = match (inst.color, colour) {
        (Some(_), Some(name)) => tf("all {name}", &[("name", &name)]),
        (Some(_), None) => t("one colour").to_owned(),
        _ if !inst.swaps.is_empty() => plural(inst.swaps.len(), "{n} colour swapped", "{n} colours swapped"),
        _ => t("original colours").to_owned(),
    };
    match inst.material {
        Some(finish) => format!("{pose} · {colours} · {}", t(finish.label())),
        None => format!("{pose} · {colours}"),
    }
}

/// The line under the backdrop.
fn backdrop_meta(backdrop: &Backdrop) -> &'static str {
    match backdrop {
        Backdrop::InfiniteWhite => t("Sweep · white"),
        Backdrop::InfiniteBlack => t("Sweep · black"),
        Backdrop::Gradient { .. } => t("Gradient"),
        Backdrop::Solid(_) => t("Solid colour"),
        Backdrop::Transparent => t("Hidden · transparent"),
    }
}

fn stage_section(ui: &mut Ui, d: &mut Docks<'_>, action: &mut PanelAction) {
    if d.stage.instances.is_empty() {
        d.stage.instances.push(StageInstance::new("Main"));
    }
    d.draft.stage_selected = d.draft.stage_selected.min(d.stage.instances.len() - 1);

    section_head(ui, t("Stage"), |ui| {
        let add = crate::ui::inspector::icon_action(ui, lucide::PLUS, t("Add to the stage"), true);
        ultima_egui::dropdown_menu(&add, 240.0, |ui| add_menu(ui, d.draft, d.poses, action));
    });

    for index in 0..d.stage.instances.len() {
        let open = d.draft.stage_open && d.draft.stage_selected == index;
        let inst = &d.stage.instances[index];
        let name = instance_name(inst, index, &d.draft.info.project);
        let colour = d.draft.info.instance_colours.get(index).cloned().flatten();
        let meta = instance_meta(inst, colour.as_deref());
        let hit = stage_row(ui, ("instance", index), lucide::BOX, &name, &meta, inst.visible, open);
        if hit.eye {
            let inst = &mut d.stage.instances[index];
            inst.visible = !inst.visible;
            action.stage_changed = true;
        }
        if hit.clicked {
            d.draft.stage_open = !open;
            d.draft.stage_selected = index;
        }
        if d.draft.stage_open && d.draft.stage_selected == index {
            instance_editor(ui, d, index, action);
        }
    }

    let hidden = d.scene.backdrop == Backdrop::Transparent;
    let hit = stage_row(ui, "backdrop", lucide::IMAGE, t("Backdrop"), backdrop_meta(&d.scene.backdrop), !hidden, false);
    if hit.eye {
        toggle_backdrop(d.scene, d.draft);
    }
    if hit.clicked {
        d.draft.tab = DockTab::Look;
    }

    let on = lights_on(&d.scene.lighting);
    let meta = format!("{} · {}", light_name(d.scene), plural(on, "{n} light", "{n} lights"));
    let hit = stage_row(ui, "lights", lucide::SUN, t("Lights"), &meta, on > 0, false);
    if hit.eye {
        toggle_lights(d.scene, d.draft);
    }
    if hit.clicked {
        d.draft.tab = DockTab::Look;
    }
}

/// What the stage's "+" offers.
fn add_menu(ui: &mut Ui, draft: &mut Draft, poses: &[String], action: &mut PanelAction) {
    if kit::button(ui, t("Another copy")).tip(t("Another instance of the model, beside the others")).clicked() {
        action.stage = Some(StageAction::Add);
        ui.close();
    }
    if ui
        .add_enabled(!poses.is_empty(), kit::Button::new(t("Pose sheet")))
        .tip(t("One instance per saved pose"))
        .disabled_tip(t("Save a pose in Pose first"))
        .clicked()
    {
        action.stage = Some(StageAction::PoseSheet);
        ui.close();
    }
    if kit::button(ui, t("Colour variants"))
        .tip(t("The main colour swapped for each pinned colour, or a few standard ones"))
        .clicked()
    {
        action.stage = Some(StageAction::ColorVariants);
        ui.close();
    }
    kit::menu_button(ui, t("Compare with"), |ui| {
        let choices = std::iter::once(None).chain(poses.iter().cloned().map(Some));
        for choice in choices {
            let label = choice.clone().unwrap_or_else(|| t("Current pose").into());
            if kit::button(ui, label).tip(t("The model as built, beside it in this pose")).clicked() {
                draft.compare_pose = choice;
                action.stage = Some(StageAction::Comparison);
                ui.close();
            }
        }
    });
    kit::menu_button(ui, t("Layout"), |ui| {
        for layout in Layout::ALL {
            if kit::button(ui, t(layout.label())).tip(t("Set the instances out and re-space them")).clicked() {
                action.stage = Some(StageAction::Layout(layout));
                ui.close();
            }
        }
    });
    kit::separator(ui);
    if kit::button(ui, t("Frame all")).tip(t("Turn the camera so every instance is in the picture")).clicked() {
        action.stage = Some(StageAction::Frame);
        ui.close();
    }
    kit::checkbox(ui, &mut draft.keep_camera, t("Keep camera")).tip(t("Lay out without reframing the shot"));
}

/// How an instance is posed, as one choice.
#[derive(Debug, Clone, PartialEq)]
enum PoseChoice {
    Current,
    AsBuilt,
    Named(String),
}

/// The selected instance's own controls, under its row.
fn instance_editor(ui: &mut Ui, d: &mut Docks<'_>, index: usize, action: &mut PanelAction) {
    let count_on_stage = d.stage.instances.len();
    let poses = d.poses;
    let Some(inst) = d.stage.instances.get_mut(index) else { return };
    let mut changed = false;
    egui::Frame::NONE
        .inner_margin(Margin { left: theme::space::MD as i8, right: 0, top: theme::space::XS as i8, bottom: theme::space::MD as i8 })
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = theme::space::SM;
            field_row(ui, t("Name"), |ui| {
                let field = ui.add(kit::TextEdit::singleline(&mut inst.name).desired_width(f32::INFINITY));
                crate::ui::name(&field, t("Instance name"));
                changed |= field.changed();
            });

            let before = if inst.unposed {
                PoseChoice::AsBuilt
            } else {
                inst.pose.clone().map_or(PoseChoice::Current, PoseChoice::Named)
            };
            let mut choice = before.clone();
            let mut options = vec![(PoseChoice::Current, t("Current pose").to_owned()), (PoseChoice::AsBuilt, t("As built").to_owned())];
            options.extend(poses.iter().map(|p| (PoseChoice::Named(p.clone()), p.clone())));
            field_row(ui, t("Pose"), |ui| {
                ui.add(ultima_egui::Select::new(("litor.stage.pose", index), &mut choice, options))
                    .tip(t("Each instance can stand in its own saved pose"));
            });
            if choice != before {
                inst.unposed = choice == PoseChoice::AsBuilt;
                inst.pose = match choice {
                    PoseChoice::Named(name) => Some(name),
                    _ => None,
                };
                changed = true;
            }

            let before = inst.material;
            let mut finish = before;
            let options = std::iter::once((None, t("Own finish").to_owned()))
                .chain(Finish::ALL.into_iter().map(|f| (Some(f), t(f.label()).to_owned())));
            field_row(ui, t("Finish"), |ui| {
                ui.add(ultima_egui::Select::new(("litor.stage.finish", index), &mut finish, options))
                    .tip(t("Every part of this instance in one finish"));
            });
            if finish != before {
                inst.material = finish;
                changed = true;
            }

            changed |= ui
                .add(kit::Slider::new(&mut inst.yaw_degrees, -180.0..=180.0).suffix("°").text(t("Turn")))
                .changed();

            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(theme::space::XS, theme::space::XS);
                let small = |label: &str| ultima_egui::Button::new(label).ghost().size(ultima_egui::Size::Sm);
                if ui.add(small(t("Recolour"))).tip(t("Every part in the colour in hand")).clicked() {
                    action.stage = Some(StageAction::Recolour(index, true));
                }
                if (inst.color.is_some() || !inst.swaps.is_empty())
                    && ui.add(small(t("Own colours"))).tip(t("Back to the model's own colours")).clicked()
                {
                    action.stage = Some(StageAction::Recolour(index, false));
                }
                if ui
                    .add(small(t("Hide selected")))
                    .tip(t("Leave the parts selected in BUILD out of this instance"))
                    .clicked()
                {
                    action.stage = Some(StageAction::HideSelected(index));
                }
                if ui
                    .add(small(t("Remove")).enabled(count_on_stage > 1))
                    .tip(t("Take this instance off the stage"))
                    .disabled_tip(t("The stage keeps at least one instance"))
                    .clicked()
                {
                    action.stage = Some(StageAction::Remove(index));
                }
            });
            if !inst.hidden.is_empty() {
                ui.horizontal(|ui| {
                    theme::label(ui, &plural(inst.hidden.len(), "{n} part left out", "{n} parts left out"));
                    if ui
                        .add(ultima_egui::Button::new(t("Show them")).ghost().size(ultima_egui::Size::Sm))
                        .clicked()
                    {
                        inst.hidden.clear();
                        changed = true;
                    }
                });
            }
        });
    action.stage_changed |= changed;
}

/// The line under a shot: its shape, its lens, and what is on its stage.
pub fn shot_meta(shot: &litor_photo::Shot) -> String {
    let scene = &shot.scene;
    let head = format!("{} · {}", scene.aspect.label(), lens_label(scene.lens.focal_length_mm));
    let stage = shot.stage.as_ref().map(|s| s.instances.as_slice()).unwrap_or_default();
    let tail = match stage {
        [_, _, ..] => Some(plural(stage.len(), "{n} copy", "{n} copies")),
        [only] if only.unposed => Some(t("As built").to_owned()),
        [only] if only.pose.is_some() => only.pose.clone(),
        _ if !shot.pose.is_empty() => Some(t("Posed").to_owned()),
        _ => None,
    };
    match tail {
        Some(tail) => format!("{head} · {tail}"),
        None => head,
    }
}

/// Where a dragged shot would land: the gap before the first row whose
/// middle is below the pointer.
fn drop_slot(rows: &[Rect], y: f32) -> usize {
    rows.iter().position(|r| y < r.center().y).unwrap_or(rows.len())
}

/// Where `from` ends up when it is dropped in gap `to`.
pub fn moved_to(from: usize, to: usize) -> usize {
    if to > from { to - 1 } else { to }
}

fn shots_section(ui: &mut Ui, d: &mut Docks<'_>, action: &mut PanelAction) {
    let n = d.shots.len();
    section_head(ui, &tf("Shots · {n}", &[("n", &n)]), |ui| {
        if ui
            .add(
                ultima_egui::Button::new(t("From view"))
                    .ghost()
                    .size(ultima_egui::Size::Sm)
                    .leading_icon(lucide::PLUS),
            )
            .tip(t("Keep the camera, light, backdrop, pose and stage as a shot"))
            .clicked()
        {
            action.shot = Some(ShotAction::Capture);
        }
    });
    if n == 0 {
        crate::ui::inspector::quiet(
            ui,
            t("No shots yet. Frame the model, then From view keeps the camera, look and pose together."),
        );
        return;
    }

    let mut rows = Vec::with_capacity(n);
    let mut released = false;
    for (index, shot) in d.shots.iter().enumerate() {
        if d.draft.renaming == Some(index) {
            let field = ui.add(
                kit::TextEdit::singleline(&mut d.draft.shot_name)
                    .hint_text(t("Shot name"))
                    .desired_width(f32::INFINITY),
            );
            crate::ui::name(&field, t("Shot name"));
            if std::mem::take(&mut d.draft.rename_focus) {
                field.request_focus();
            }
            if field.lost_focus() {
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    d.draft.renaming = None;
                } else {
                    action.shot = Some(ShotAction::Rename(index));
                }
            }
            rows.push(field.rect);
            continue;
        }
        let info = d.draft.info.shots.get(index).copied().unwrap_or_default();
        let (row, grip) = shot_row(ui, index, shot, info, d.draft.current == Some(index));
        rows.push(row.rect);
        if grip.drag_started() {
            d.draft.dragging = Some(index);
        }
        if grip.drag_stopped() {
            released = true;
        }
        if row.clicked() {
            action.shot = Some(ShotAction::Apply(index));
        }
        row.context_menu(|ui| shot_menu(ui, d.draft, index, shot, action));
    }

    if let Some(from) = d.draft.dragging {
        let to = ui.ctx().pointer_latest_pos().map_or(from, |p| drop_slot(&rows, p.y));
        let y = match rows.get(to) {
            Some(r) => r.top() - 1.0,
            None => rows.last().map_or(0.0, |r| r.bottom() + 1.0),
        };
        let x = rows.first().map_or(ui.max_rect().x_range(), |r| r.x_range());
        ui.painter().hline(x, y, Stroke::new(2.0, theme::ink()));
        if released || !ui.input(|i| i.pointer.any_down()) {
            d.draft.dragging = None;
            if to != from && to != from + 1 {
                action.reorder = Some((from, to));
            }
        }
    }
}

/// Rename, make the hero shot, duplicate, make a variant, render, delete.
fn shot_menu(ui: &mut Ui, draft: &mut Draft, index: usize, shot: &litor_photo::Shot, action: &mut PanelAction) {
    if kit::button(ui, t("Rename…")).clicked() {
        draft.renaming = Some(index);
        draft.shot_name = shot.name.clone();
        draft.rename_focus = true;
        ui.close();
    }
    let (label, tip) = if shot.hero {
        (t("Not the hero shot"), t("No shot stands for the project until another is made the hero"))
    } else {
        (t("Make hero shot"), t("The one picture that stands for the project: LEFA's cover starts from it"))
    };
    if kit::button(ui, label).tip(tip).clicked() {
        action.shot = Some(ShotAction::Hero(index));
        ui.close();
    }
    if kit::button(ui, t("Duplicate")).clicked() {
        action.shot = Some(ShotAction::Duplicate(index));
        ui.close();
    }
    if kit::button(ui, t("Make a variant"))
        .tip(t("Same camera, locked, for another pose or colour"))
        .clicked()
    {
        action.shot = Some(ShotAction::Variant(index));
        ui.close();
    }
    if kit::button(ui, t("Render this shot")).tip(t("Add it to the render queue")).clicked() {
        action.batch = Some(BatchAction::Start(vec![index]));
        ui.close();
    }
    kit::separator(ui);
    if kit::button(ui, t("Delete")).clicked() {
        action.shot = Some(ShotAction::Delete(index));
        ui.close();
    }
}

/// One shot in the list: a grip to drag it by, its thumbnail, its name and
/// the line under it, and an Outdated tag when its image is of an older model.
fn shot_row(ui: &mut Ui, index: usize, shot: &litor_photo::Shot, info: ShotInfo, current: bool) -> (Response, Response) {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), TWO_LINE + theme::space::XS), Sense::click());
    let meta = shot_meta(shot);
    let mut described = if info.outdated { format!("{meta} · {}", t("Outdated")) } else { meta.clone() };
    if shot.hero {
        described = format!("{} · {described}", t("Hero shot"));
    }
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, current, &shot.name));
    response.ctx.accesskit_node_builder(response.id, |node| node.set_description(described));
    let grip_rect = Rect::from_min_max(rect.min, pos2(rect.left() + theme::space::XXL, rect.bottom()));
    let grip = ui
        .interact(grip_rect, ui.scope_id().with(("litor.photo.grip", index)), Sense::drag())
        .on_hover_cursor(egui::CursorIcon::Grab);

    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let fill = match (current, response.hovered()) {
            (true, true) => Some(theme::pressed()),
            (true, false) => Some(theme::selected()),
            (false, true) => Some(theme::hover()),
            (false, false) => None,
        };
        if let Some(fill) = fill {
            painter.rect_filled(rect, theme::radius::CARD, fill);
        }
        painter.text(
            grip_rect.center(),
            Align2::CENTER_CENTER,
            lucide::GRIP_VERTICAL,
            ultima_egui::icon_font(theme::metric::ICON_SM),
            theme::ink_muted(),
        );
        let thumb = Rect::from_min_size(pos2(grip_rect.right() + theme::space::XS, rect.center().y - THUMB.y / 2.0), THUMB);
        match info.thumb {
            Some(texture) => {
                egui::Image::new((texture, THUMB)).corner_radius(theme::radius::SWATCH).paint_at(ui, thumb);
            }
            None => {
                painter.rect_filled(thumb, theme::radius::SWATCH, theme::slot());
            }
        }
        let x = thumb.right() + theme::space::LG;
        let mut right = rect.right() - theme::space::MD;
        if info.outdated {
            let g = painter.layout_no_wrap(t("Outdated").to_owned(), FontId::proportional(theme::text::LABEL), theme::warn());
            let dot = 6.0;
            let size = vec2(g.size().x + dot + theme::space::XS + theme::space::SM * 2.0, g.size().y + theme::space::XS);
            let tag = Rect::from_min_size(pos2(right - size.x, rect.center().y - size.y / 2.0), size);
            painter.rect_filled(tag, theme::radius::ITEM, theme::slot());
            painter.circle_filled(pos2(tag.left() + theme::space::SM + dot / 2.0, tag.center().y), dot / 2.0, theme::warn());
            painter.galley(pos2(tag.left() + theme::space::SM + dot + theme::space::XS, tag.top() + theme::space::XXS), g, theme::warn());
            right = tag.left() - theme::space::SM;
        }
        let width = right - x;
        // The hero shot's star goes before its name.
        let star = if shot.hero { theme::metric::ICON_SM + theme::space::XS } else { 0.0 };
        let name_g = one_line(ui, &shot.name, theme::text::BODY, width - star, theme::ink());
        let meta_g = one_line(ui, &meta, theme::text::LABEL, width, theme::ink_muted());
        let top = rect.center().y - (name_g.size().y + meta_g.size().y + theme::space::XXS) / 2.0;
        let name_h = name_g.size().y;
        if shot.hero {
            painter.text(
                pos2(x, top + name_h / 2.0),
                Align2::LEFT_CENTER,
                lucide::STAR,
                ultima_egui::icon_font(theme::metric::ICON_SM),
                theme::accent(),
            );
        }
        painter.galley(pos2(x + star, top), name_g, theme::ink());
        painter.galley(pos2(x, top + name_h + theme::space::XXS), meta_g, theme::ink_muted());
        if response.has_focus() {
            ultima_egui::paint_focus_ring(ui, rect, theme::radius::CARD);
        }
    }
    (response, grip)
}

// ---------------------------------------------------------------------------
// right dock: the shot, in three tabs
// ---------------------------------------------------------------------------

/// The right dock's first two lines: the shot's name, and where it stands.
pub fn header_text(current: Option<(usize, usize, &str)>, outdated: bool, locked: bool, revision: Option<u64>) -> (String, String) {
    let camera = if locked { t("camera locked") } else { t("camera unlocked") };
    match current {
        Some((index, total, name)) => {
            let state = match (outdated, revision) {
                (true, Some(rev)) => tf("outdated since rev {rev}", &[("rev", &rev)]),
                (true, None) => t("outdated").to_owned(),
                (false, _) => camera.to_owned(),
            };
            (name.to_owned(), tf("Shot {n} of {total} · {state}", &[("n", &(index + 1)), ("total", &total), ("state", &state)]))
        }
        None => (t("Free view").to_owned(), tf("Not saved as a shot · {camera}", &[("camera", &camera)])),
    }
}

/// PHOTO's right dock: the shot being worked on, in Camera, Look and Output,
/// with Update shot and Take photo pinned under them.
pub fn inspector(ui: &mut Ui, d: &mut Docks<'_>) -> PanelAction {
    let mut action = PanelAction::default();
    let pad = PAD as i8;
    let n = d.shots.len();
    let current = d.draft.current.filter(|i| *i < n);

    egui::Frame::NONE
        .inner_margin(Margin { left: pad, right: pad, top: theme::space::XL as i8, bottom: 0 })
        .show(ui, |ui| {
            let outdated = current.and_then(|i| d.draft.info.shots.get(i)).is_some_and(|s| s.outdated);
            let locked = d.stage.camera_locked;
            let (title, meta) = header_text(
                current.map(|i| (i, n, d.shots[i].name.as_str())),
                outdated,
                locked,
                d.draft.info.revision,
            );
            crate::ui::inspector::header(ui, &title, &meta, |ui| {
                // Right to left: the menu at the edge, the lock beside it.
                let more = crate::ui::inspector::icon_action(ui, lucide::ELLIPSIS, t("Shot actions"), true);
                ultima_egui::dropdown_menu(&more, 220.0, |ui| {
                    if kit::button(ui, t("Save as a new shot")).clicked() {
                        action.shot = Some(ShotAction::Capture);
                        ui.close();
                    }
                    if let Some(index) = current {
                        shot_menu(ui, d.draft, index, &d.shots[index], &mut action);
                    }
                });
                let (glyph, label) = if locked { (lucide::LOCK, t("Unlock camera")) } else { (lucide::LOCK_OPEN, t("Lock camera")) };
                if crate::ui::inspector::icon_action(ui, glyph, label, true).clicked() {
                    d.stage.camera_locked = !locked;
                    action.stage_changed = true;
                }
            });
            ui.add_space(theme::space::SM);
            tab_row(ui, &mut d.draft.tab);
        });

    let filming = d.draft.anim.info.running.is_some();
    let error = d.rendering.is_none()
        && !filming
        && matches!(crate::status::classify(d.status), crate::status::Kind::Error)
        && !d.status.is_empty();
    let footer = theme::metric::BUTTON
        + theme::space::XL * 2.0
        + if error || d.rendering.is_some() || filming { theme::metric::ROW } else { 0.0 };
    let body = (ui.available_height() - footer).max(0.0);
    let tab = d.draft.tab;
    egui::ScrollArea::vertical()
        .id_salt(("litor.photo.tab", tab as u8))
        .max_height(body)
        .min_scrolled_height(body)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            egui::Frame::NONE
                .inner_margin(Margin { left: pad, right: pad, top: theme::space::XS as i8, bottom: pad })
                .show(ui, |ui| match tab {
                    DockTab::Camera => camera_tab(ui, d, &mut action),
                    DockTab::Look => look_tab(ui, d, &mut action),
                    DockTab::Output => output_tab(ui, d, &mut action, current),
                    DockTab::Animation => anim::tab(ui, d, &mut action, current),
                });
        });

    theme::hairline(ui);
    egui::Frame::NONE
        .inner_margin(Margin::symmetric(pad, theme::space::XL as i8))
        .show(ui, |ui| {
            if error {
                ui.add(egui::Label::new(RichText::new(d.status).size(theme::text::LABEL).color(theme::bad())).truncate());
            }
            if let Some(progress) = &d.draft.anim.info.running {
                if anim::running_row(ui, progress) {
                    action.animation = Some(AnimAction::Cancel);
                }
                return;
            }
            if let Some(rendering) = &d.rendering {
                if rendering_row(ui, rendering) {
                    action.cancel_render = true;
                }
                return;
            }
            if tab == DockTab::Animation {
                anim::footer(ui, d, &mut action);
                return;
            }
            egui::Sides::new().show(
                ui,
                |ui| {
                    if ui
                        .add(
                            ultima_egui::Button::new(t("Update shot"))
                                .secondary()
                                .size(ultima_egui::Size::Sm)
                                .enabled(current.is_some()),
                        )
                        .tip(t("Keep the camera, look and stage as they are now in this shot"))
                        .disabled_tip(t("Not a saved shot yet: From view, on the left, keeps one"))
                        .clicked()
                    {
                        action.update_shot = true;
                    }
                },
                |ui| {
                    // The one primary button on the screen.
                    if ui
                        .add(
                            ultima_egui::Button::new(t("Take photo"))
                                .primary()
                                .size(ultima_egui::Size::Sm)
                                .leading_icon(lucide::CAMERA),
                        )
                        .tip(t("Save the photograph at the size and format in Output"))
                        .clicked()
                    {
                        action.export = true;
                    }
                },
            );
        });
    action
}

/// The footer while a photo renders: what it is doing, how far, and the way
/// out. True when Cancel was pressed.
fn rendering_row(ui: &mut Ui, rendering: &Rendering) -> bool {
    let (w, h) = rendering.size;
    let line = match rendering.stage {
        "" => tf("Rendering {w} × {h}…", &[("w", &w), ("h", &h)]),
        stage => tf("Rendering {w} × {h} · {stage}", &[("w", &w), ("h", &h), ("stage", &t(stage))]),
    };
    ui.add(egui::Label::new(RichText::new(line).size(theme::text::LABEL).color(theme::ink_muted())).truncate());
    let mut cancel = false;
    egui::Sides::new().show(
        ui,
        |ui| {
            let width = (ui.available_width() - 96.0).max(60.0);
            match rendering.fraction {
                Some(f) => ui.add(ultima_egui::Progress::new(f).width(width)),
                None => ui.add(ultima_egui::Progress::indeterminate().width(width)),
            };
        },
        |ui| {
            cancel = ui
                .add(ultima_egui::Button::new(t("Cancel")).secondary().size(ultima_egui::Size::Sm))
                .tip(t("Stop the render; nothing is saved"))
                .clicked();
        },
    );
    cancel
}

/// Camera · Look · Output, underlined.
fn tab_row(ui: &mut Ui, current: &mut DockTab) {
    let height = theme::metric::FIELD + theme::space::XS;
    let (allocated, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let row = allocated.expand2(vec2(PAD / 2.0, 0.0));
    ui.painter().hline(row.x_range(), row.bottom() - 0.5, Stroke::new(1.0, theme::hairline_colour()));
    let pad = theme::space::MD;
    let mut x = allocated.left() - pad;
    for tab in DockTab::ALL {
        let galley = ui.painter().layout_no_wrap(tab.label().to_owned(), FontId::proportional(theme::text::BODY), theme::ink());
        let rect = Rect::from_min_size(pos2(x, row.top()), vec2(galley.size().x + pad * 2.0, height));
        x = rect.right() + theme::space::XXS;
        let response = ui.interact(rect, ui.scope_id().with(("litor.photo.tab", tab as u8)), Sense::click());
        let on = *current == tab;
        crate::ui::tab(&response, tab.label(), on);
        if response.hovered() && !on {
            ui.painter().rect_filled(rect.shrink2(vec2(0.0, theme::space::XS)), theme::radius::CARD, theme::hover());
        }
        let colour = if on || response.hovered() { theme::ink() } else { theme::ink_muted() };
        ui.painter().galley(pos2(rect.left() + pad, rect.center().y - galley.size().y / 2.0), galley, colour);
        if on {
            let line = Rect::from_min_max(pos2(rect.left(), rect.bottom() - 2.0), rect.right_bottom());
            ui.painter().rect_filled(line, 0.0, theme::ink());
        }
        if response.has_focus() {
            ultima_egui::paint_focus_ring(ui, rect, theme::radius::CARD);
        }
        if response.clicked() {
            *current = tab;
        }
    }
}

/// What the camera looks at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LooksAt {
    Centre,
    Point,
}

fn camera_tab(ui: &mut Ui, d: &mut Docks<'_>, action: &mut PanelAction) {
    let locked = d.stage.camera_locked;
    crate::ui::inspector::group_label(ui, t("Framing"));
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(theme::space::SM, theme::space::SM);
        if locked {
            ui.disable();
        }
        for preset in CameraPreset::ALL {
            let on = d.draft.framing.is_some_and(|(p, camera)| p == preset && camera == d.scene.camera);
            if chip(ui, t(preset.label()), on, !locked)
                .tip(t("Turn the camera to this view and frame the model"))
                .disabled_tip(t(CAMERA_LOCKED))
                .clicked()
            {
                action.apply_camera = Some(preset);
            }
        }
    });
    ui.add_space(theme::space::MD);
    ui.push_id("litor.photo.aspect", |ui| theme::segmented(ui, &mut d.scene.aspect, &ASPECTS, AspectRatio::label));

    // Lens: its value on the label's line, the range under the rail.
    ui.add_space(theme::space::XL);
    egui::Sides::new().show(
        ui,
        |ui| theme::label(ui, t("Lens")),
        |ui| ui.label(RichText::new(lens_label(d.scene.lens.focal_length_mm)).size(theme::text::LABEL).color(theme::ink())),
    );
    let mut focal = d.scene.lens.focal_length_mm;
    ui.add(
        ultima_egui::Slider::new(&mut focal, 14.0..=200.0)
            .step(1.0)
            .show_value(false)
            .width(ui.available_width())
            .label(t("Lens")),
    )
    .tip(t("Wide shows more around the model; long flattens it, as product shots do"));
    if focal != d.scene.lens.focal_length_mm {
        d.scene.lens.focal_length_mm = focal;
    }
    egui::Sides::new().show(ui, |ui| theme::label(ui, "14 mm"), |ui| theme::label(ui, "200 mm"));

    crate::ui::inspector::group_label(ui, t("Position"));
    let centre = d.draft.info.model_centre;
    let at_centre = centre.is_some_and(|c| {
        c.iter().zip(d.scene.camera.target).all(|(a, b)| (a - b).abs() < 0.5)
    });
    let before = if at_centre { LooksAt::Centre } else { LooksAt::Point };
    let mut looks = before;
    let mut options = Vec::new();
    if centre.is_some() {
        options.push((LooksAt::Centre, t("Centre of model")));
    }
    options.push((LooksAt::Point, t("A point of its own")));
    field_row(ui, t("Looks at"), |ui| {
        ui.add(ultima_egui::Select::new("litor.photo.looks_at", &mut looks, options).enabled(!locked))
            .tip(t("The point the camera turns about"))
            .disabled_tip(t(CAMERA_LOCKED));
    });
    if looks != before
        && looks == LooksAt::Centre
        && let Some(c) = centre
    {
        d.scene.camera.target = c;
    }
    let camera = &mut d.scene.camera;
    if looks == LooksAt::Point {
        ui.add_enabled_ui(!locked, |ui| {
            three(ui, |ui, size| {
                for (axis, value) in ["X", "Y", "Z"].into_iter().zip(camera.target.iter_mut()) {
                    ui.add_sized(size, kit::DragValue::new(value).prefix(format!("{axis} ")).max_decimals(0).speed(2.0))
                        .tip(t("The point the camera turns about, in LDU (20 LDU = 1 stud)"))
                        .disabled_tip(t(CAMERA_LOCKED));
                }
            });
        });
    }
    ui.add_enabled_ui(!locked, |ui| {
        // Distance takes the wider share: "Dist 1809 mm" did not fit a third
        // of the dock, and the field grew past the dock's edge, dragging the
        // Take photo button out of the window with it. The words in front
        // are muted and small, as the design has them.
        let gap = theme::space::SM;
        let room = ui.available_width() - gap * 2.0;
        let wide = vec2((room * 0.4).floor(), theme::metric::FIELD);
        let narrow = vec2((room * 0.3).floor(), theme::metric::FIELD);
        let word = |w: &str| RichText::new(format!("{w} ")).size(theme::text::LABEL).color(theme::ink_muted());
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            let size = wide;
            let mut mm = camera.distance * MM_PER_LDU;
            let range = crate::camera::OrbitCamera::MIN_DISTANCE * MM_PER_LDU..=crate::camera::OrbitCamera::MAX_DISTANCE * MM_PER_LDU;
            if ui
                .add_sized(size, kit::DragValue::new(&mut mm).prefix(word(t("Dist"))).suffix("mm").range(range).max_decimals(0).speed(2.0))
                .tip(t("How far the camera stands from what it looks at"))
                .disabled_tip(t(CAMERA_LOCKED))
                .changed()
            {
                camera.distance = mm / MM_PER_LDU;
            }
            let size = narrow;
            let mut yaw = camera.yaw.to_degrees();
            if ui
                .add_sized(size, kit::DragValue::new(&mut yaw).prefix(word(t("Turn"))).suffix("°").max_decimals(0).speed(1.0))
                .tip(t("Around the model, left and right"))
                .disabled_tip(t(CAMERA_LOCKED))
                .changed()
            {
                camera.yaw = yaw.to_radians();
            }
            let mut pitch = camera.pitch.to_degrees();
            if ui
                .add_sized(size, kit::DragValue::new(&mut pitch).prefix(word(t("Tilt"))).suffix("°").max_decimals(0).speed(1.0))
                .tip(t("Looking down on the model, or up at it"))
                .disabled_tip(t(CAMERA_LOCKED))
                .changed()
            {
                camera.pitch = pitch.to_radians();
            }
        });
    });

    crate::ui::inspector::group_label(ui, t("Depth of field"));
    let dof = &mut d.scene.dof;
    let stop = |f: f32| (f * 10.0).round() as u32;
    let before = dof.enabled.then(|| stop(dof.f_stop));
    let mut aperture = before;
    let mut options: Vec<(Option<u32>, String)> = vec![(None, t("Off").to_owned())];
    for f in [14, 28, 56, 110, 220] {
        options.push((Some(f), format!("f/{}", f as f32 / 10.0)));
    }
    if let Some(f) = before
        && !options.iter().any(|(v, _)| *v == Some(f))
    {
        options.push((Some(f), format!("f/{}", f as f32 / 10.0)));
    }
    field_row(ui, t("Aperture"), |ui| {
        ui.add(ultima_egui::Select::new("litor.photo.aperture", &mut aperture, options))
            .tip(t("A real lens at the model's real size: close up, very little is sharp"));
    });
    if aperture != before {
        match aperture {
            Some(f) => {
                dof.enabled = true;
                dof.f_stop = f as f32 / 10.0;
            }
            None => dof.enabled = false,
        }
    }
    if dof.enabled {
        field_row(ui, t("Focus"), |ui| {
            let mut mm = dof.focus * MM_PER_LDU;
            if ui
                .add(kit::DragValue::new(&mut mm).suffix(" mm").range(8.0..=8000.0).max_decimals(0).speed(2.0))
                .tip(t("How far from the camera things are sharp"))
                .changed()
            {
                dof.focus = mm / MM_PER_LDU;
            }
            if ui
                .add(ultima_egui::Button::new(t("On subject")).ghost().size(ultima_egui::Size::Sm))
                .tip(t("Focus on the middle of what is on the stage"))
                .clicked()
            {
                action.focus_subject = true;
            }
        });
        crate::ui::inspector::quiet(ui, t("Or click the photograph to focus there."));
    }

    ui.add_space(theme::space::XL);
    if ui
        .add(ultima_egui::Switch::new(&mut d.stage.camera_locked, t("Lock camera")))
        .tip(t("The camera stays put: change poses, colours and what is shown in one composition"))
        .changed()
    {
        action.stage_changed = true;
    }

    ui.add_space(theme::space::MD);
    fold(ui, "More", false, |ui| {
        sub(ui, t("Projection"));
        ui.push_id("litor.photo.projection", |ui| {
            theme::segmented(ui, &mut d.scene.camera.projection, &litor_photo::Projection::ALL, |p: litor_photo::Projection| t(p.label()))
        });
        sub(ui, t("Other shapes"));
        ui.horizontal_wrapped(|ui| {
            for aspect in AspectRatio::ALL.into_iter().filter(|a| !ASPECTS.contains(a)) {
                if chip(ui, aspect.label(), d.scene.aspect == aspect, true).tip(t("The shape of the photograph")).clicked() {
                    d.scene.aspect = aspect;
                }
            }
        });
    });
}

/// A look as a tile: what its backdrop looks like, and its name.
fn look_tile(ui: &mut Ui, preset: LookPreset, width: f32, scene: &mut Scene) {
    let swatch_h = (width * 0.62).round();
    let label_h = theme::text::LABEL + theme::space::SM;
    let (rect, response) = ui.allocate_exact_size(vec2(width, swatch_h + theme::space::XS + label_h), Sense::click());
    let on = preset.matches(scene);
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, preset.label()));
    if ui.is_rect_visible(rect) {
        let swatch = Rect::from_min_size(rect.min, vec2(width, swatch_h));
        let mut preview = *scene;
        preset.apply(&mut preview);
        paint_backdrop(ui.painter(), swatch, &preview.backdrop);
        let edge = if on {
            Stroke::new(1.5, theme::accent())
        } else if response.hovered() {
            Stroke::new(1.0, theme::edge())
        } else {
            Stroke::new(1.0, theme::hairline_colour())
        };
        ui.painter().rect_stroke(swatch, theme::radius::SWATCH, edge, egui::StrokeKind::Inside);
        let ink = if on || response.hovered() { theme::ink() } else { theme::ink_muted() };
        let label = one_line(ui, preset.label(), theme::text::LABEL, width, ink);
        ui.painter().galley(pos2(rect.left(), swatch.bottom() + theme::space::XS), label, ink);
        if response.has_focus() {
            ultima_egui::paint_focus_ring(ui, swatch, theme::radius::SWATCH);
        }
    }
    if response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .tip(t("Light, backdrop and finish at once; change any of them after"))
        .clicked()
    {
        preset.apply(scene);
    }
}

/// A backdrop as a swatch, in its own colours: the model's data, not the
/// interface's.
fn paint_backdrop(painter: &egui::Painter, rect: Rect, backdrop: &Backdrop) {
    if *backdrop == Backdrop::Transparent {
        // A checker, as every image program shows see-through.
        painter.rect_filled(rect, theme::radius::SWATCH, theme::slot());
        let cell = rect.height() / 4.0;
        let mut y = rect.top();
        let mut row = 0;
        while y < rect.bottom() {
            let mut x = rect.left() + if row % 2 == 0 { 0.0 } else { cell };
            while x < rect.right() {
                let r = Rect::from_min_max(pos2(x, y), pos2((x + cell).min(rect.right()), (y + cell).min(rect.bottom())));
                painter.rect_filled(r, 0.0, theme::raised());
                x += cell * 2.0;
            }
            y += cell;
            row += 1;
        }
        return;
    }
    let (top, bottom) = backdrop.sky();
    let colour = |v: Vec3| Color32::from(egui::Rgba::from_rgb(v.x, v.y, v.z));
    let (top, bottom) = (colour(top), colour(bottom));
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(rect.left_top(), top);
    mesh.colored_vertex(rect.right_top(), top);
    mesh.colored_vertex(rect.left_bottom(), bottom);
    mesh.colored_vertex(rect.right_bottom(), bottom);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(2, 1, 3);
    painter.add(mesh);
}

/// Which of the backdrop presets a backdrop is.
fn backdrop_kind(backdrop: &Backdrop) -> usize {
    Backdrop::PRESETS
        .iter()
        .position(|p| std::mem::discriminant(p) == std::mem::discriminant(backdrop))
        .unwrap_or(0)
}

fn look_tab(ui: &mut Ui, d: &mut Docks<'_>, action: &mut PanelAction) {
    crate::ui::inspector::group_label(ui, t("Lighting presets"));
    let gap = theme::space::SM;
    let width = ((ui.available_width() - gap * 2.0) / 3.0).floor();
    for row in LookPreset::all().chunks(3) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for preset in row {
                look_tile(ui, *preset, width, d.scene);
            }
        });
    }

    crate::ui::inspector::group_label(ui, t("Backdrop"));
    let before = backdrop_kind(&d.scene.backdrop);
    let mut kind = before;
    let names = [t("Infinite white"), t("Infinite black"), t("Gradient"), t("Solid colour"), t("Transparent")];
    field_row(ui, t("Type"), |ui| {
        ui.add(ultima_egui::Select::new("litor.photo.backdrop", &mut kind, names.into_iter().enumerate()))
            .tip(t("What is behind the model"));
    });
    if kind != before {
        // Coming back to a custom backdrop returns the colours that were
        // chosen for it, not the swatch it started as.
        d.scene.backdrop = match Backdrop::PRESETS[kind] {
            Backdrop::Solid(default) => Backdrop::Solid(d.draft.solid.unwrap_or(default)),
            Backdrop::Gradient { top, bottom } => {
                let (top, bottom) = d.draft.gradient.unwrap_or((top, bottom));
                Backdrop::Gradient { top, bottom }
            }
            other => other,
        };
    }
    // `Backdrop` colours are **linear**; egui's picker is not.
    match &mut d.scene.backdrop {
        Backdrop::Solid(colour) => {
            if edit_linear(ui, t("Colour"), colour) {
                d.draft.solid = Some(*colour);
            }
        }
        Backdrop::Gradient { top, bottom } => {
            let mut touched = edit_linear(ui, t("Top"), top);
            touched |= edit_linear(ui, t("Bottom"), bottom);
            if touched {
                d.draft.gradient = Some((*top, *bottom));
            }
        }
        _ => {}
    }
    // A mirror needs a floor, and a cut-out has none.
    ui.add_enabled_ui(d.scene.backdrop != Backdrop::Transparent, |ui| {
        ui.add(kit::Slider::new(&mut d.scene.floor_reflection, 0.0..=1.0).text(t("Floor reflection")))
            .tip(t("The floor mirrors the model, faintly: 0 is off"))
            .disabled_tip(t("A transparent backdrop has no floor"));
    });

    crate::ui::inspector::group_label(ui, t("Light"));
    let scene = &mut *d.scene;
    field_row(ui, t("Exposure"), |ui| {
        ui.add(kit::DragValue::new(&mut scene.exposure_ev).prefix("EV ").range(-3.0..=3.0).max_decimals(1).speed(0.05))
            .tip(t("Stops, as on a camera: each one doubles the light"));
    });
    field_row(ui, t("Colour temp"), |ui| {
        ui.add(
            kit::DragValue::new(&mut scene.lighting.key.temperature_k)
                .suffix(" K")
                .range(2000.0..=10_000.0)
                .max_decimals(0)
                .speed(25.0),
        )
        .tip(t("The key light: low is warm, high is cool"));
    });
    field_row(ui, t("Shadows"), |ui| {
        let mut percent = scene.lighting.shadow_strength * 100.0;
        if ui
            .add(kit::DragValue::new(&mut percent).suffix(" %").range(0.0..=100.0).max_decimals(0).speed(1.0))
            .tip(t("How dark the cast shadow is"))
            .changed()
        {
            scene.lighting.shadow_strength = percent / 100.0;
        }
    });

    crate::ui::inspector::group_label(ui, t("Material"));
    let finishes: Vec<Option<Finish>> = d.stage.instances.iter().map(|i| i.material).collect();
    let common = finishes.first().copied().filter(|f| finishes.iter().all(|g| g == f));
    // `None` is "the instances disagree", listed only while they do.
    let before = common;
    let mut finish = before;
    let mut options: Vec<(Option<Option<Finish>>, String)> = Vec::new();
    if common.is_none() {
        options.push((None, t("Mixed").to_owned()));
    }
    options.push((Some(None), t("Each part's own").to_owned()));
    options.extend(Finish::ALL.into_iter().map(|f| (Some(Some(f)), t(f.label()).to_owned())));
    field_row(ui, t("Finish"), |ui| {
        ui.add(ultima_egui::Select::new("litor.photo.finish", &mut finish, options))
            .tip(t("One finish for everything on the stage"));
    });
    if finish != before
        && let Some(finish) = finish
    {
        for inst in &mut d.stage.instances {
            inst.material = finish;
        }
        action.stage_changed = true;
    }
    crate::ui::inspector::quiet(ui, t("Material class changes how plastic reflects light. It never changes part colours."));
    kit::checkbox(ui, &mut d.scene.stud_logo, t("Stud logo"))
        .tip(t("A small ring with an L on top of every stud; Litor's own mark, off by default"));

    ui.add_space(theme::space::MD);
    fold(ui, "More", false, |ui| look_more(ui, d, action));
}

/// The fine controls of the look: each light, the environment, the finish
/// and the looks a builder kept.
fn look_more(ui: &mut Ui, d: &mut Docks<'_>, action: &mut PanelAction) {
    let scene = &mut *d.scene;
    ui.add(kit::Slider::new(&mut scene.lighting.shadow_softness, 0.25..=4.0).text(t("Shadow softness")));
    sub(ui, t("Key, fill and rim"));
    // Key, fill and rim have always reached the renderer; only the controls
    // were missing, so editing one meant swapping the whole preset.
    for (label, light) in [
        ("Key", &mut scene.lighting.key),
        ("Fill", &mut scene.lighting.fill),
        ("Rim", &mut scene.lighting.rim),
    ] {
        let label = t(label);
        kit::checkbox(ui, &mut light.enabled, tf("{light} light", &[("light", &label)]));
        ui.add_enabled_ui(light.enabled, |ui| {
            ui.add(kit::Slider::new(&mut light.intensity, 0.0..=4.0).text(tf("{light} strength", &[("light", &label)])));
            ui.add(
                kit::Slider::new(&mut light.temperature_k, 2000.0..=10_000.0)
                    .suffix(" K")
                    .text(tf("{light} temp", &[("light", &label)])),
            );
            // Where it is, the way a photographer says it.
            let (mut azimuth, mut elevation) = light.azimuth_elevation();
            let moved = ui
                .add(kit::Slider::new(&mut azimuth, -180.0..=180.0).suffix("°").text(tf("{light} around", &[("light", &label)])))
                .changed()
                | ui.add(kit::Slider::new(&mut elevation, -30.0..=89.0).suffix("°").text(tf("{light} height", &[("light", &label)]))).changed();
            if moved {
                light.set_azimuth_elevation(azimuth, elevation);
            }
        });
    }
    sub(ui, t("More lights"));
    for (index, extra) in scene.lighting.extra.iter_mut().enumerate() {
        ui.push_id(("litor.extra.light", index), |ui| {
            ui.horizontal(|ui| {
                kit::checkbox(ui, &mut extra.enabled, tf("Light {n}", &[("n", &(index + 1))]));
                let combo = kit::ComboBox::from_id_salt("kind")
                    .width(80.0)
                    .selected_text(t(extra.kind.label()))
                    .show_ui(ui, |ui| {
                        for kind in litor_photo::LightKind::ALL {
                            kit::selectable_value(ui, &mut extra.kind, kind, t(kind.label()));
                        }
                    });
                crate::ui::name(&combo.response, t("Light kind"));
                let combo = kit::ComboBox::from_id_salt("role")
                    .width(80.0)
                    .selected_text(t(extra.role.label()))
                    .show_ui(ui, |ui| {
                        for role in litor_photo::Role::ALL {
                            kit::selectable_value(ui, &mut extra.role, role, t(role.label()));
                        }
                    });
                crate::ui::name(&combo.response, t("Light role"));
            });
            if extra.enabled {
                ui.add(kit::Slider::new(&mut extra.intensity, 0.0..=4.0).text(t("Strength")));
                ui.add(kit::Slider::new(&mut extra.temperature_k, 2000.0..=10_000.0).suffix(" K").text(t("Temp")));
                ui.add(kit::Slider::new(&mut extra.azimuth, -180.0..=180.0).suffix("°").text(t("Around")));
                ui.add(kit::Slider::new(&mut extra.elevation, -30.0..=89.0).suffix("°").text(t("Height")));
                if extra.kind != litor_photo::LightKind::Directional {
                    ui.add(kit::Slider::new(&mut extra.distance, 0.5..=8.0).text(t("Distance (sizes)")));
                }
                ui.add(kit::Slider::new(&mut extra.softness, 0.0..=1.0).text(t("Softness")));
            }
        });
    }
    sub(ui, t("Environment"));
    ui.horizontal(|ui| {
        kit::checkbox(ui, &mut scene.hdri.enabled, "HDRI")
            .tip(t("Light and reflections from a panoramic photo of a real place"));
        if kit::small_button(ui, t("Load…")).tip(t("An equirectangular .hdr, PNG or JPG")).clicked() {
            action.hdri = Some(HdriAction::Load);
        }
        if kit::small_button(ui, t("Clear")).clicked() {
            action.hdri = Some(HdriAction::Clear);
        }
    });
    ui.add_enabled_ui(scene.hdri.enabled, |ui| {
        ui.add(kit::Slider::new(&mut scene.hdri.rotation, -180.0..=180.0).suffix("°").text(t("Rotation")));
        ui.add(kit::Slider::new(&mut scene.hdri.intensity, 0.0..=4.0).text(t("Intensity")));
        ui.add(kit::Slider::new(&mut scene.hdri.reflection, 0.0..=1.0).text(t("Reflection")));
        kit::checkbox(ui, &mut scene.hdri.background, t("Show it behind the subject"));
    });
    sub(ui, t("Finish"));
    kit::checkbox(ui, &mut scene.real.enabled, t("Real Photo"))
        .tip(t("Moulded plastic, a clear coat, a lens: a photograph rather than a render"));
    ui.add_enabled_ui(scene.real.enabled, |ui| {
        ui.horizontal(|ui| {
            for surface in litor_photo::real::Surface::ALL {
                kit::selectable_value(ui, &mut scene.real.surface, surface, t(surface.label()));
            }
        });
        ui.add(kit::Slider::new(&mut scene.real.bloom, 0.0..=0.6).text(t("Bloom")));
        ui.add(kit::Slider::new(&mut scene.real.vignette, 0.0..=0.6).text(t("Vignette")));
        ui.add(kit::Slider::new(&mut scene.real.grain, 0.0..=0.6).text(t("Grain")));
        ui.add(kit::Slider::new(&mut scene.real.contrast, -0.4..=0.4).text(t("Contrast")));
    });
    looks_row(ui, scene, d.draft, &mut d.settings.looks);
}

/// The file a photograph of this shot is saved as, and what it will be.
pub fn result_line(template: &str, project: &str, shot: &str, index: usize, date: &str, scene: &Scene) -> String {
    let (width, height) = scene.export_resolution();
    let project = if project.is_empty() { "litor" } else { project };
    let name = litor_photo::batch::file_name(
        template,
        &litor_photo::batch::NameParts { project, shot, index, width, height, date, preset: "" },
        scene.export_format.extension(),
    );
    tf(
        "Result: {name} · {w} × {h} · about {size}",
        &[("name", &name), ("w", &width), ("h", &height), ("size", &approx_size(width, height, scene.export_format))],
    )
}

/// Roughly how big the file will be. A render of a model on a sweep packs to
/// about a quarter of its raw size losslessly; WebP a little better.
fn approx_size(width: u32, height: u32, format: ImageFormat) -> String {
    let ratio = match format {
        ImageFormat::Png => 0.27,
        ImageFormat::WebP => 0.2,
    };
    bytes_label((width as f64 * height as f64 * 4.0 * ratio) as u64)
}

/// A file size in words.
pub fn bytes_label(bytes: u64) -> String {
    let mb = bytes as f64 / 1_000_000.0;
    if mb >= 1000.0 {
        format!("{:.1} GB", mb / 1000.0).replace(".0 ", " ")
    } else if mb >= 10.0 {
        format!("{mb:.0} MB")
    } else if mb >= 1.0 {
        format!("{mb:.1} MB").replace(".0 ", " ")
    } else {
        format!("{:.0} KB", (bytes as f64 / 1000.0).max(1.0))
    }
}

/// A field that shows a folder and opens a chooser.
fn folder_field(ui: &mut Ui, text: &str) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), theme::metric::FIELD), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tf("Folder {path}", &[("path", &text)])));
    if ui.is_rect_visible(rect) {
        let fill = if response.hovered() { theme::hover() } else { theme::raised() };
        ui.painter().rect(rect, theme::radius::FIELD, fill, Stroke::new(1.0, theme::edge()), egui::StrokeKind::Inside);
        let inner = rect.shrink2(vec2(theme::space::LG, 0.0));
        ui.painter().text(
            pos2(inner.left() + theme::metric::ICON_SM / 2.0, inner.center().y),
            Align2::CENTER_CENTER,
            lucide::FOLDER,
            ultima_egui::icon_font(theme::metric::ICON_SM),
            theme::ink_muted(),
        );
        let left = inner.left() + theme::metric::ICON_SM + theme::space::MD;
        let galley = one_line(ui, text, theme::text::BODY, inner.right() - left, theme::ink());
        ui.painter().galley(pos2(left, inner.center().y - galley.size().y / 2.0), galley, theme::ink());
        if response.has_focus() {
            ultima_egui::paint_focus_ring(ui, rect, theme::radius::FIELD);
        }
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A path as a person reads it: the home folder as `~`.
fn short_path(path: &std::path::Path) -> String {
    crate::storage::tilde(&path.display().to_string())
}

fn output_tab(ui: &mut Ui, d: &mut Docks<'_>, action: &mut PanelAction, current: Option<usize>) {
    ui.add_space(theme::space::MD);
    field_row(ui, t("Format"), |ui| {
        ui.push_id("litor.photo.format", |ui| theme::segmented(ui, &mut d.scene.export_format, &ImageFormat::ALL, ImageFormat::label));
    });
    ui.add_space(theme::space::XS);
    field_row(ui, t("Size"), |ui| {
        ui.push_id("litor.photo.size", |ui| theme::segmented(ui, &mut d.scene.export, &SIZES, size_label));
    });
    ui.add_space(theme::space::SM);
    let mut transparent = d.scene.backdrop == Backdrop::Transparent;
    if ui
        .add(ultima_egui::Switch::new(&mut transparent, t("Transparent background")))
        .tip(t("The model cut out, with nothing behind it"))
        .changed()
    {
        toggle_backdrop(d.scene, d.draft);
    }
    ui.add_space(theme::space::SM);
    field_row(ui, t("File name"), |ui| {
        ui.add(
            kit::TextEdit::singleline(&mut d.settings.filename_template)
                .hint_text(litor_photo::batch::DEFAULT_TEMPLATE)
                .desired_width(f32::INFINITY),
        )
        .tip("{project} {shot} {index} {w} {h} {date} {preset}");
    });
    let folder = short_path(&d.settings.resolved_directory());
    field_row(ui, t("Folder"), |ui| {
        if folder_field(ui, &folder).tip(t("Where photographs are saved")).clicked() {
            action.pick_folder = true;
        }
    });
    let (shot, index) = match current {
        Some(i) => (d.shots[i].name.as_str(), i + 1),
        None => ("photo", 1),
    };
    crate::ui::inspector::quiet(
        ui,
        &result_line(&d.settings.filename_template, &d.draft.info.project, shot, index, &d.draft.info.date, d.scene),
    );
    ui.add_space(theme::space::SM);
    if ui
        .add(ultima_egui::Button::new(t("Add to LEFA…")).secondary().size(ultima_egui::Size::Sm).leading_icon(lucide::CLOUD_UPLOAD))
        .tip(t("Rendered shots to your LEFA project: its gallery, its cover or a draft post"))
        .clicked()
    {
        action.add_to_lefa = true;
    }

    ui.add_space(theme::space::MD);
    fold(ui, "More", false, |ui| {
        sub(ui, t("Other sizes"));
        ui.horizontal_wrapped(|ui| {
            for size in ExportSize::ALL.into_iter().filter(|s| !SIZES.contains(s)) {
                if chip(ui, t(size.label()), d.scene.export == size, true).tip(t("The size of the saved file")).clicked() {
                    d.scene.export = size;
                }
            }
        });
        sub(ui, t("Export presets"));
        ui.horizontal_wrapped(|ui| {
            for preset in litor_photo::batch::ExportPreset::ALL {
                if kit::small_button(ui, t(preset.label())).tip(preset.output().summary()).clicked() {
                    preset.apply(d.scene);
                }
            }
        });
        kept_exports(ui, d.scene, d.draft, &mut d.settings.outputs);
        sub(ui, t("Batch renders"));
        batch_outputs(ui, d.settings);
    });
}

/// Which outputs a batch renders every shot in. None ticked renders each
/// shot as it was saved.
fn batch_outputs(ui: &mut Ui, settings: &mut crate::settings::Photo) {
    let names: Vec<String> = crate::settings::Photo::all_outputs(&settings.outputs).into_iter().map(|o| o.name).collect();
    settings.batch_outputs.retain(|n| names.contains(n));
    let label = match settings.batch_outputs.len() {
        0 => t("Each shot as saved").to_owned(),
        1 => output_name(&settings.batch_outputs[0]).to_owned(),
        n => tf("{n} outputs per shot", &[("n", &n)]),
    };
    ui.horizontal(|ui| {
        // Stays open while outputs are ticked: it is a list to choose several from.
        let combo = kit::ComboBox::from_id_salt("litor.batch.outputs")
            .width(150.0)
            .selected_text(label)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show_ui(ui, |ui| {
                for name in &names {
                    let mut on = settings.batch_outputs.contains(name);
                    if kit::checkbox(ui, &mut on, output_name(name)).changed() {
                        if on {
                            settings.batch_outputs.push(name.clone());
                        } else {
                            settings.batch_outputs.retain(|n| n != name);
                        }
                    }
                }
            });
        crate::ui::name(&combo.response, t("Batch outputs"));
        kit::checkbox(ui, &mut settings.folder_per_output, t("Folders")).tip(t("Each output in a folder of its own"));
    });
}

/// An output's name as shown: a built-in preset's in the interface's
/// language, a kept one as the builder typed it. The saved name stays the
/// English one either way, since the batch list matches on it.
fn output_name(name: &str) -> &str {
    litor_photo::batch::ExportPreset::ALL.into_iter().find(|p| p.label() == name).map_or(name, |p| t(p.label()))
}

/// Export settings a builder kept, beside the built-in ones.
fn kept_exports(ui: &mut Ui, scene: &mut Scene, draft: &mut Draft, outputs: &mut Vec<litor_photo::batch::Output>) {
    use litor_photo::batch::{Output, keep_output};
    let mut forget = None;
    ui.horizontal_wrapped(|ui| {
        for (i, output) in outputs.iter().enumerate() {
            let r = kit::small_button(ui, &output.name).tip(output.summary());
            if r.clicked() {
                output.apply(scene);
            }
            r.context_menu(|ui| {
                if kit::button(ui, t("Forget")).clicked() {
                    forget = Some(i);
                    ui.close();
                }
            });
        }
    });
    if let Some(i) = forget {
        outputs.remove(i);
    }
    ui.horizontal(|ui| {
        ui.add(kit::TextEdit::singleline(&mut draft.export_name).hint_text(t("Export name")).desired_width(120.0));
        if kit::small_button(ui, t("Keep"))
            .tip(t("Keep this frame, size, format and Real Photo setting as an export preset"))
            .clicked()
        {
            keep_output(outputs, Output::capture(draft.export_name.clone(), scene));
            draft.export_name.clear();
        }
    });
}

/// The looks a builder kept: click to put one on, right-click to replace
/// or forget it, and a name box to keep the picture's look as it stands.
fn looks_row(ui: &mut Ui, scene: &mut Scene, draft: &mut Draft, looks: &mut Vec<litor_photo::real::Look>) {
    use litor_photo::real::{Look, keep_look};
    sub(ui, t("My looks"));
    let mut forget = None;
    let mut replace = None;
    ui.horizontal_wrapped(|ui| {
        for (i, look) in looks.iter().enumerate() {
            let r = kit::small_button(ui, &look.name).tip(t("Light, backdrop and finish; the camera stays"));
            if r.clicked() {
                look.apply(scene);
            }
            r.context_menu(|ui| {
                if kit::button(ui, t("Replace with the current look")).clicked() {
                    replace = Some(i);
                    ui.close();
                }
                if kit::button(ui, t("Forget")).clicked() {
                    forget = Some(i);
                    ui.close();
                }
            });
        }
    });
    if let Some(i) = replace {
        let name = looks[i].name.clone();
        keep_look(looks, Look::capture(name, scene), true);
    }
    if let Some(i) = forget {
        looks.remove(i);
    }
    ui.horizontal(|ui| {
        ui.add(kit::TextEdit::singleline(&mut draft.look_name).hint_text(t("Look name")).desired_width(120.0));
        if kit::small_button(ui, t("Keep look")).tip(t("Keep this light, backdrop and finish to use on any shot")).clicked() {
            keep_look(looks, Look::capture(draft.look_name.clone(), scene), false);
            draft.look_name.clear();
        }
    });
}

// ---------------------------------------------------------------------------
// bottom tabs: Shots and Render queue
// ---------------------------------------------------------------------------

/// The shots as cards side by side. Returns the one clicked.
pub fn shot_strip(ui: &mut Ui, shots: &[litor_photo::Shot], infos: &[ShotInfo], current: Option<usize>) -> Option<usize> {
    let mut picked = None;
    egui::ScrollArea::horizontal().id_salt("litor.bottom.shots").show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = theme::space::MD;
            for (index, shot) in shots.iter().enumerate() {
                let info = infos.get(index).copied().unwrap_or_default();
                if shot_card(ui, &shot.name, shot.hero, info, current == Some(index)).clicked() {
                    picked = Some(index);
                }
            }
        });
    });
    picked
}

/// A shot as a card: its picture and its name. The current one has the
/// orange edge; the hero shot, a star before its name.
fn shot_card(ui: &mut Ui, name: &str, hero: bool, info: ShotInfo, on: bool) -> Response {
    let picture = vec2(120.0, 68.0);
    let pad = theme::space::SM;
    let size = vec2(picture.x + pad * 2.0, picture.y + pad * 2.0 + theme::space::XS + theme::text::BODY + theme::space::XS);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, name));
    let described: Vec<&str> = [(hero, t("Hero shot")), (info.outdated, t("Outdated"))].into_iter().filter(|(on, _)| *on).map(|(_, s)| s).collect();
    if !described.is_empty() {
        response.ctx.accesskit_node_builder(response.id, |node| node.set_description(described.join(" · ")));
    }
    if ui.is_rect_visible(rect) {
        let fill = if response.hovered() { theme::hover() } else { theme::raised() };
        let edge = if on { Stroke::new(1.5, theme::accent()) } else { Stroke::new(1.0, theme::hairline_colour()) };
        ui.painter().rect(rect, theme::radius::CARD, fill, edge, egui::StrokeKind::Inside);
        let thumb = Rect::from_min_size(rect.min + vec2(pad, pad), picture);
        match info.thumb {
            Some(texture) => {
                egui::Image::new((texture, picture)).corner_radius(theme::radius::SWATCH).paint_at(ui, thumb);
            }
            None => {
                ui.painter().rect_filled(thumb, theme::radius::SWATCH, theme::slot());
            }
        }
        let mut x = thumb.left();
        let y = thumb.bottom() + theme::space::XS + theme::text::BODY / 2.0 + theme::space::XXS;
        if info.outdated {
            ui.painter().circle_filled(pos2(x + 3.0, y), 3.0, theme::warn());
            x += 6.0 + theme::space::XS;
        }
        if hero {
            ui.painter().text(
                pos2(x, y),
                Align2::LEFT_CENTER,
                lucide::STAR,
                ultima_egui::icon_font(theme::metric::ICON_SM),
                theme::accent(),
            );
            x += theme::metric::ICON_SM + theme::space::XS;
        }
        let galley = one_line(ui, name, theme::text::BODY, thumb.right() - x, theme::ink());
        ui.painter().galley(pos2(x, y - galley.size().y / 2.0), galley, theme::ink());
        if response.has_focus() {
            ultima_egui::paint_focus_ring(ui, rect, theme::radius::CARD);
        }
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand).tip(if info.outdated {
        t("Put this shot back · its saved image is of an older model")
    } else {
        t("Put this shot back")
    })
}

/// Where one render in the queue is.
#[derive(Debug, Clone, PartialEq)]
pub enum QueueState {
    /// Being rendered now: `done` of `total` in this batch so far.
    Rendering { done: usize, total: usize },
    /// Waiting; `place` 1 is next after the one rendering.
    Queued { place: usize },
    /// Written: how big the file came out.
    Done { bytes: u64 },
    Failed { reason: String },
}

/// One render in the queue.
#[derive(Debug, Clone, PartialEq)]
pub struct QueueRow {
    /// "Hero · 3840 × 2160 PNG".
    pub title: String,
    pub state: QueueState,
}

/// What the render queue asked for. The index is the row's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueueAction {
    /// Stop the batch: the one rendering finishes, the rest are dropped.
    Cancel,
    Remove(usize),
    Show(usize),
    Retry(usize),
}

/// "1st", "2nd", "3rd", "4th".
fn ordinal(n: usize) -> String {
    let template = match (n % 10, n % 100) {
        (_, 11..=13) => t("{n}th"),
        (1, _) => t("{n}st"),
        (2, _) => t("{n}nd"),
        (3, _) => t("{n}rd"),
        _ => t("{n}th"),
    };
    crate::i18n::fill(template, &[("n", &n)])
}

/// The render queue: each render, where it is, and the one thing to do
/// about it.
pub fn render_queue(ui: &mut Ui, rows: &[QueueRow]) -> Option<QueueAction> {
    let mut picked = None;
    egui::ScrollArea::vertical().id_salt("litor.bottom.queue").show(ui, |ui| {
        ui.set_max_width(ui.available_width().min(480.0));
        ui.spacing_mut().item_spacing.y = theme::space::SM;
        for (index, row) in rows.iter().enumerate() {
            ui.push_id(("litor.queue.row", index), |ui| {
                if let Some(a) = queue_row(ui, index, row) {
                    picked = Some(a);
                }
            });
        }
    });
    picked
}

fn queue_row(ui: &mut Ui, index: usize, row: &QueueRow) -> Option<QueueAction> {
    let mut picked = None;
    let (glyph, ink, under, button) = match &row.state {
        QueueState::Rendering { done, total } => (
            lucide::LOADER_CIRCLE,
            theme::ink_muted(),
            tf("Rendering · {n} of {total}", &[("n", &(done + 1).min(*total)), ("total", total)]),
            (t("Cancel"), QueueAction::Cancel, t("Stop the batch after this render")),
        ),
        QueueState::Queued { place } => (
            lucide::CLOCK,
            theme::ink_muted(),
            tf("Queued · {place}", &[("place", &ordinal(*place))]),
            (t("Remove"), QueueAction::Remove(index), t("Take it out of the queue")),
        ),
        QueueState::Done { bytes } => (
            lucide::CIRCLE_CHECK,
            theme::ink_muted(),
            tf("Done · {size}", &[("size", &bytes_label(*bytes))]),
            (t("Show in Finder"), QueueAction::Show(index), t("Show the file in its folder")),
        ),
        QueueState::Failed { reason } => (
            lucide::CIRCLE_X,
            theme::bad(),
            tf("Failed · {reason}", &[("reason", reason)]),
            (t("Retry"), QueueAction::Retry(index), t("Put it back in the queue")),
        ),
    };
    egui::Frame::NONE
        .fill(theme::raised())
        .corner_radius(theme::radius::CARD)
        .inner_margin(Margin::symmetric(theme::space::XL as i8, theme::space::MD as i8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            egui::Sides::new().shrink_left().truncate().show(
                ui,
                |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = theme::space::MD;
                        crate::ui::inspector::glyph(ui, glyph, ink);
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = theme::space::XXS;
                            ui.add(egui::Label::new(RichText::new(&row.title).size(theme::text::BODY).color(theme::ink())).truncate());
                            let under_ink = if matches!(row.state, QueueState::Failed { .. }) { theme::bad() } else { theme::ink_muted() };
                            ui.add(egui::Label::new(RichText::new(&under).size(theme::text::LABEL).color(under_ink)).truncate());
                        });
                    });
                },
                |ui| {
                    let (label, action, tip) = button;
                    if ui
                        .add(ultima_egui::Button::new(label).ghost().size(ultima_egui::Size::Sm))
                        .tip(tip)
                        .clicked()
                    {
                        picked = Some(action);
                    }
                },
            );
            if let QueueState::Rendering { done, total } = row.state {
                ui.add_space(theme::space::XS);
                ui.add(ultima_egui::Progress::new(done as f32 / total.max(1) as f32).width(ui.available_width()));
            }
        });
    picked
}


/// What a photograph is of: instances grouped by part, and the box around
/// them. Built by the app from the stage — see `LitorApp::photo_instances`.
pub type Subject = (
    std::collections::HashMap<litor_model::PartId, Vec<litor_render::Instance>>,
    Option<litor_model::Aabb>,
);

/// An environment picture, decoded to linear light.
#[derive(Debug, Clone)]
pub struct EnvImage {
    pub pixels: Vec<[f32; 4]>,
    pub width: u32,
    pub height: u32,
}

impl EnvImage {
    /// Read an equirectangular picture: Radiance `.hdr` as it is, PNG or
    /// JPG from sRGB to linear. Halved until it is at most 2048 wide.
    pub fn read(path: &std::path::Path) -> Result<Self, String> {
        let decoded = crate::reference::decode_image(path)?;
        let hdr = matches!(decoded, image::DynamicImage::ImageRgb32F(_) | image::DynamicImage::ImageRgba32F(_));
        let decoded = if decoded.width() > 2048 {
            decoded.resize(2048, 1024, image::imageops::FilterType::Triangle)
        } else {
            decoded
        };
        let rgba = decoded.to_rgba32f();
        let linear = |c: f32| if hdr { c } else if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
        let pixels = rgba.pixels().map(|p| [linear(p[0]), linear(p[1]), linear(p[2]), 1.0]).collect();
        Ok(Self { pixels, width: rgba.width(), height: rgba.height() })
    }
}

/// Render a photograph to RGBA8 pixels at `size`.
///
/// Renders into its own target rather than the viewport's: a 4K export must
/// not depend on how big the window happens to be. Used by the export, the
/// batch queue and the pose thumbnails alike.
pub fn render_photo(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    catalog: &litor_parts::Catalog,
    subject: &Subject,
    scene: &Scene,
    camera: &crate::camera::OrbitCamera,
    size: (u32, u32),
    env: Option<&EnvImage>,
) -> Result<Vec<u8>, String> {
    render_photo_staged(device, queue, catalog, subject, scene, camera, size, env, &mut |_| true)?
        .ok_or_else(|| t("could not read the frame back").to_owned())
}

/// Where a render is, for the one that says so (`app/p1render.rs`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenderStage {
    /// Parts' shapes going up to the GPU: done, of how many.
    Parts(usize, usize),
    Drawing,
    Reading,
}

/// [`render_photo`], saying where it is. `on` is told each stage, and each
/// part as its shape goes up, and answers whether to go on. `Ok(None)` when
/// it said no, or when nothing came back from the GPU.
pub fn render_photo_staged(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    catalog: &litor_parts::Catalog,
    subject: &Subject,
    scene: &Scene,
    camera: &crate::camera::OrbitCamera,
    (width, height): (u32, u32),
    env: Option<&EnvImage>,
    on: &mut dyn FnMut(RenderStage) -> bool,
) -> Result<Option<Vec<u8>>, String> {
    let (grouped, bounds) = subject;
    let Some(b) = bounds else { return Err(t("nothing to photograph").into()) };
    let Some(mut renderer) =
        photo_renderer(device, queue, catalog, grouped.keys().copied(), *b, scene, (width, height), env, on)
    else {
        return Ok(None);
    };
    renderer.set_instances(device, queue, catalog, grouped);
    if !on(RenderStage::Drawing) {
        return Ok(None);
    }
    shoot(&mut renderer, device, queue, scene, camera, on)
}

/// A renderer set up to photograph a subject inside `bounds` at `size`:
/// the shapes of `parts` up, the scene's light and backdrop on, no
/// instances yet. `None` when `on` said stop. Kept by an animation, which
/// draws many frames with one.
pub fn photo_renderer(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    catalog: &litor_parts::Catalog,
    parts: impl ExactSizeIterator<Item = litor_model::PartId>,
    bounds: litor_model::Aabb,
    scene: &Scene,
    (width, height): (u32, u32),
    env: Option<&EnvImage>,
    on: &mut dyn FnMut(RenderStage) -> bool,
) -> Option<litor_render::Renderer> {
    // Edges smoothed whatever the viewport does: a picture is kept. Not past
    // 4K, where the multisampled frame would cost more than it shows.
    let mut renderer = litor_render::Renderer::with_samples(device, litor_render::export::samples_for(width, height));
    if let Some(env) = env {
        renderer.set_environment(device, queue, Some((&env.pixels, env.width, env.height)));
    }
    renderer.set_show_grid(false);
    renderer.set_show_edges(false);
    renderer.set_show_backdrop(true);
    renderer.set_clear_color(scene.clear_color());
    renderer.resize(device, width, height);
    // The shapes one at a time: on a large model they are most of the wait,
    // and the place to stop.
    let total = parts.len();
    for (done, part) in parts.enumerate() {
        if !on(RenderStage::Parts(done, total)) {
            return None;
        }
        renderer.upload_part(device, catalog, part);
    }
    renderer.set_photo(scene.render_params(Vec3::from(bounds.min), Vec3::from(bounds.max)));
    // Full detail regardless of how the viewport happened to be zoomed.
    renderer.set_detail_scale(f32::MAX);
    Some(renderer)
}

/// Draw what `renderer` holds from `camera` and read it back as RGBA8.
pub fn shoot(
    renderer: &mut litor_render::Renderer,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    scene: &Scene,
    camera: &crate::camera::OrbitCamera,
    on: &mut dyn FnMut(RenderStage) -> bool,
) -> Result<Option<Vec<u8>>, String> {
    let (width, height) = renderer.size();
    let aspect = width as f32 / height.max(1) as f32;
    let mut export_camera = *camera;
    export_camera.fov_y = scene.lens.vertical_fov();

    let mut encoder =
        device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("litor.export") });
    renderer.render(
        queue,
        &mut encoder,
        litor_render::CameraView {
            view_proj: export_camera.view_projection(aspect),
            eye: export_camera.shading_eye(),
            light_dir: Vec3::Y,
        },
    );
    queue.submit([encoder.finish()]);

    if !on(RenderStage::Reading) {
        return Ok(None);
    }
    Ok(renderer.read_pixels(device, queue))
}

/// RGBA8 pixels as PNG bytes.
pub fn encode_png(pixels: &[u8], width: u32, height: u32) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header().and_then(|mut w| w.write_image_data(pixels)).map_err(|e| e.to_string())?;
    Ok(out)
}

/// Write RGBA8 pixels out, in either format Litor exports.
///
/// Both are lossless — see [`litor_photo::ImageFormat`] for why there is no
/// quality dial — and both carry the alpha a transparent backdrop needs.
pub fn write_image(
    path: &std::path::Path,
    format: litor_photo::ImageFormat,
    pixels: &[u8],
    width: u32,
    height: u32,
) -> Result<(), String> {
    use litor_photo::ImageFormat;

    let bytes = match format {
        ImageFormat::Png => encode_png(pixels, width, height)?,
        ImageFormat::WebP => {
            let mut out = Vec::new();
            image::codecs::webp::WebPEncoder::new_lossless(&mut out)
                .encode(pixels, width, height, image::ExtendedColorType::Rgba8)
                .map_err(|e| e.to_string())?;
            out
        }
    };
    // Same rule as a project save: never truncate a file that is already
    // there. Somebody re-shooting over an existing photograph should not be
    // able to lose it to a crash.
    crate::storage::write_atomic(path, &bytes).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Four pixels, one of them see-through, so a format that drops alpha
    /// fails rather than merely looking different.
    fn swatch() -> (Vec<u8>, u32, u32) {
        #[rustfmt::skip]
        let pixels = vec![
            255, 0, 0, 255,   0, 255, 0, 255,
            0, 0, 255, 255,   9, 9, 9, 0,
        ];
        (pixels, 2, 2)
    }

    #[test]
    fn both_formats_write_a_file_the_world_can_read() {
        let (pixels, w, h) = swatch();
        let dir = std::env::temp_dir().join(format!("litor-photo-{}", std::process::id()));
        for format in litor_photo::ImageFormat::ALL {
            let path = dir.join(format!("swatch.{}", format.extension()));
            write_image(&path, format, &pixels, w, h).expect("writes");
            let bytes = std::fs::read(&path).expect("reads");
            assert!(!bytes.is_empty(), "{} wrote nothing", format.label());
            match format {
                litor_photo::ImageFormat::Png => {
                    assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n", "not a PNG");
                }
                litor_photo::ImageFormat::WebP => {
                    assert_eq!(&bytes[..4], b"RIFF", "not a RIFF container");
                    assert_eq!(&bytes[8..12], b"WEBP", "not a WebP");
                }
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_lossless_webp_gives_back_exactly_what_it_was_given() {
        // The reason there is no quality dial: the file is the render, alpha
        // and all. If this ever starts failing, the encoder was changed to a
        // lossy one and transparent exports have silently stopped working.
        let (pixels, w, h) = swatch();
        let mut encoded = Vec::new();
        image::codecs::webp::WebPEncoder::new_lossless(&mut encoded)
            .encode(&pixels, w, h, image::ExtendedColorType::Rgba8)
            .expect("encodes");
        let decoded = image::load_from_memory(&encoded).expect("decodes").to_rgba8();
        assert_eq!(decoded.dimensions(), (w, h));
        assert_eq!(decoded.into_raw(), pixels);
    }

    #[test]
    fn the_frame_keeps_its_shape_inside_any_viewport() {
        let available = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1600.0, 900.0));
        for aspect in AspectRatio::ALL {
            let frame = frame_rect(available, aspect);
            assert!(available.contains_rect(frame), "{} overflows", aspect.label());
            let ratio = frame.width() / frame.height();
            assert!((ratio - aspect.ratio()).abs() < 1e-3, "{} distorted", aspect.label());
        }
    }

    #[test]
    fn the_frame_is_centred() {
        let available = egui::Rect::from_min_size(egui::pos2(10.0, 20.0), egui::vec2(800.0, 600.0));
        let frame = frame_rect(available, AspectRatio::Square);
        assert!((frame.center() - available.center()).length() < 1e-3);
    }

    #[test]
    fn a_tall_frame_in_a_wide_viewport_is_limited_by_height() {
        let available = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1600.0, 400.0));
        let frame = frame_rect(available, AspectRatio::Vertical916);
        assert!((frame.height() - 400.0).abs() < 1e-3);
        assert!(frame.width() < available.width());
    }
}
