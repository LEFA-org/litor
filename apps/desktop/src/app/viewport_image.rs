//! File › Save viewport image… — the camera as it stands, drawn again at the
//! size asked for and written as a picture.
//!
//! **Not a photograph.** PHOTO has a stage, lights and a backdrop; this is the
//! view the builder is working in, in the display style they chose — wireframe
//! stays wireframe — with the viewport's own look: the dark background, no
//! shadow. It is drawn the way a photograph is, so everything PHOTO learned
//! about doing that applies (`app/p1render.rs`):
//!
//! - **On the export device, on a worker.** The window's device has the limits
//!   of a window; this one has the GPU's. A picture that goes wrong takes
//!   neither the window nor the app with it, and Cancel stops it.
//! - **Weighed before it starts.** The size is checked against the device and
//!   the memory budget, and a refusal says what the largest picture of that
//!   shape is.
//!
//! The model is not read again: the viewport keeps what it last drew
//! ([`State::drawn`]), so the picture is exactly the frame on screen, parts
//! hidden or isolated, steps in view and all, and it costs the model nothing.
//!
//! There is no "copy to the clipboard". Litor builds `egui-winit` without its
//! clipboard feature (no `arboard` in the tree), and an image copy would
//! silently do nothing; a file is the honest answer until that is switched on.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use glam::Vec3;
use litor_model::PartId;
use litor_render::export;
use litor_render::{FLAG_HOVERED, FLAG_SELECTED, Instance};

use super::LitorApp;
use super::p1render::{self, Budget, Failure};
use crate::i18n::{t, tf};
use crate::jobs::{self, Job, Poll, Ticket};
use crate::settings::{DisplayStyle, ImageSize, ViewImage};
use crate::theme;
use crate::ui::kit::{self, Tip};

/// The shortest and longest side a picture may have, in pixels. No GPU draws
/// 16384 and 16384 at once, so the limit that is met first is the device's
/// and says so; this one only keeps a typo (an extra zero, a zero) from being
/// sent to the device at all.
pub const MIN_SIDE: u32 = 16;
pub const MAX_SIDE: u32 = 16_384;

/// What the window and the viewport share.
#[derive(Default)]
pub struct State {
    /// The window is showing.
    pub open: bool,
    /// The parts as the viewport last drew them, by part. Replaced whole each
    /// time the viewport uploads, never changed in place, so a worker may hold
    /// a copy of the handle while the next frame replaces it.
    pub drawn: Arc<HashMap<PartId, Vec<Instance>>>,
    /// The viewport's size on screen, in pixels: "Viewport size".
    pub viewport_px: (u32, u32),
    running: Option<Running>,
}

/// A picture on its way to a file.
struct Running {
    job: Job<Result<(u32, u32), Failure>>,
    path: PathBuf,
    size: (u32, u32),
}

// ---------------------------------------------------------------------------
// what is asked for, as plain data
// ---------------------------------------------------------------------------

/// The picture's size in pixels: the viewport's, one of the two presets, or
/// the custom size held to [`MIN_SIDE`] and [`MAX_SIDE`].
pub fn pixels(image: &ViewImage, viewport: (u32, u32)) -> (u32, u32) {
    let held = |side: u32| side.clamp(MIN_SIDE, MAX_SIDE);
    match image.size {
        ImageSize::Viewport => (held(viewport.0), held(viewport.1)),
        ImageSize::Hd1080 => (1920, 1080),
        ImageSize::Uhd4K => (3840, 2160),
        ImageSize::Custom => (held(image.width), held(image.height)),
    }
}

/// The largest picture of `size`'s shape that [`p1render::check`] lets
/// through, or `None` when not even a tiny one does (a model that fills the
/// memory budget on its own).
pub fn largest_fitting(budget: &Budget, size: (u32, u32), model: u64) -> Option<(u32, u32)> {
    let (mut w, mut h) = export::largest_frame(&budget.limits, size.0, size.1);
    loop {
        if w < MIN_SIDE || h < MIN_SIDE {
            return None;
        }
        if p1render::check(budget, (w, h), model).is_ok() {
            return Some((w, h));
        }
        // Memory goes with the area: a tenth off each side is a fifth off it.
        w = ((w as f32 * 0.9) as u32) & !1;
        h = ((h as f32 * 0.9) as u32) & !1;
    }
}

/// `Err` with the sentence to show when a picture of `size` will not fit.
pub fn check_size(budget: &Budget, size: (u32, u32), model: u64) -> Result<(), String> {
    let Err(refusal) = p1render::check(budget, size, model) else { return Ok(()) };
    let (w, h) = size;
    let why = p1render::refusal_why(refusal);
    Err(match largest_fitting(budget, size, model) {
        Some((fw, fh)) => tf(
            "Cannot save {w} × {h}: {why}. The largest picture of this shape is {fw} × {fh}.",
            &[("w", &w), ("h", &h), ("why", &why), ("fw", &fw), ("fh", &fh)],
        ),
        None => tf("Cannot save {w} × {h}: {why}, and no smaller picture fits either.", &[("w", &w), ("h", &h), ("why", &why)]),
    })
}

/// The instances as the picture draws them: the pointer's hover is never in
/// a picture, and the selection's highlight only when asked for.
pub fn without_highlights(
    drawn: &HashMap<PartId, Vec<Instance>>,
    show_selection: bool,
) -> HashMap<PartId, Vec<Instance>> {
    let strip = if show_selection { FLAG_HOVERED } else { FLAG_HOVERED | FLAG_SELECTED };
    drawn
        .iter()
        .map(|(part, instances)| {
            let plain = instances
                .iter()
                .map(|i| {
                    let mut i = *i;
                    i.flags &= !strip;
                    i
                })
                .collect();
            (*part, plain)
        })
        .collect()
}

/// The name a picture is offered under: the project's, then "view.png".
pub fn file_name(project: &str) -> String {
    let project = project.trim();
    if project.is_empty() { "litor-view.png".into() } else { format!("{project}-view.png") }
}

// ---------------------------------------------------------------------------
// the worker
// ---------------------------------------------------------------------------

/// Everything the worker needs, owned, so it can leave the UI thread.
struct Request {
    subject: Arc<HashMap<PartId, Vec<Instance>>>,
    camera: crate::camera::OrbitCamera,
    size: (u32, u32),
    display: DisplayStyle,
    /// The Edges switch, for the Shaded style.
    edges: bool,
    image: ViewImage,
    path: PathBuf,
}

/// Draw and write. `None` once cancelled, and then nothing was written.
fn render_to_file(
    gpu: &export::Gpu,
    catalog: &litor_parts::Catalog,
    request: &Request,
    ticket: &Ticket,
) -> Option<Result<(u32, u32), Failure>> {
    let size = request.size;
    ticket.stage("Preparing the parts");
    let drawn = gpu.guarded(|device, queue| Some(draw(device, queue, catalog, request, ticket)));
    let pixels = match drawn {
        Err(e) => return Some(Err(Failure::Gpu(e))),
        Ok(None) if ticket.cancelled() => return None,
        Ok(None) => return Some(Err(Failure::Other(t("could not read the frame back").into()))),
        Ok(Some(pixels)) => pixels,
    };
    ticket.check().ok()?;
    ticket.stage("Writing the file");
    // What the file is called decides the format, as for a photograph.
    let format = litor_photo::ImageFormat::of_path(&request.path).unwrap_or(litor_photo::ImageFormat::Png);
    Some(
        crate::ui::photo::write_image(&request.path, format, &pixels, size.0, size.1)
            .map(|()| size)
            .map_err(Failure::Other),
    )
}

/// The frame, as RGBA8. `None` when cancelled or nothing came back.
fn draw(
    device: &litor_render::wgpu::Device,
    queue: &litor_render::wgpu::Queue,
    catalog: &litor_parts::Catalog,
    request: &Request,
    ticket: &Ticket,
) -> Option<Vec<u8>> {
    let (width, height) = request.size;
    let image = &request.image;
    // Smoothed whatever the viewport does: a picture is kept. Not past 4K,
    // where the multisampled frame would cost more than it shows.
    let mut renderer = litor_render::Renderer::with_samples(device, export::samples_for(width, height));
    // A grid on a clear background would be lines floating on nothing.
    renderer.set_show_grid(image.show_grid && !image.transparent);
    renderer.set_show_backdrop(false);
    let (mode, forced) = request.display.render();
    renderer.set_display_mode(mode);
    renderer.set_show_edges(forced || request.edges);
    let [r, g, b] = theme::viewport::ground();
    let a = if image.transparent { 0.0 } else { 1.0 };
    renderer.set_clear_color(litor_render::wgpu::Color { r, g, b, a });
    // The viewport's look: no sweep, so no shadow to land on it.
    renderer.set_photo(litor_render::PhotoParams { shadow_strength: 0.0, ..Default::default() });
    renderer.resize(device, width, height);
    // Full detail, however far the viewport happened to be zoomed.
    renderer.set_detail_scale(f32::MAX);

    let instances = without_highlights(&request.subject, image.show_selection);
    let total = instances.len();
    for (done, part) in instances.keys().enumerate() {
        if ticket.cancelled() {
            return None;
        }
        ticket.progress(done as u64, total as u64);
        renderer.upload_part(device, catalog, *part);
    }
    renderer.set_instances(device, queue, catalog, &instances);
    ticket.stage("Drawing");

    let aspect = width as f32 / height.max(1) as f32;
    let mut encoder = device.create_command_encoder(&litor_render::wgpu::CommandEncoderDescriptor { label: Some("litor.view-image") });
    renderer.render(
        queue,
        &mut encoder,
        litor_render::CameraView {
            view_proj: request.camera.view_projection(aspect),
            eye: request.camera.shading_eye(),
            // The viewport's own light.
            light_dir: Vec3::new(0.45, 0.82, 0.35),
        },
    );
    queue.submit([encoder.finish()]);
    if ticket.cancelled() {
        return None;
    }
    ticket.stage("Reading the picture back");
    renderer.read_pixels(device, queue)
}

// ---------------------------------------------------------------------------
// the app's side
// ---------------------------------------------------------------------------

impl LitorApp {
    /// Why Save viewport image cannot be used now; `None` when it can.
    pub(super) fn viewport_image_blocked(&self) -> Option<&'static str> {
        if self.tab.is_photo() {
            Some(t("In PHOTO, Take photo makes the picture · it uses the camera and lights you set"))
        } else if self.loading.is_some() {
            Some(t("Still reading the part library"))
        } else if self.viewport_image.drawn.is_empty() {
            Some(t("The model has no parts yet"))
        } else {
            None
        }
    }

    /// Show the window.
    pub(super) fn open_viewport_image(&mut self) {
        self.viewport_image.open = true;
    }

    /// The picture's size as the window has it set.
    fn viewport_image_size(&self) -> (u32, u32) {
        pixels(&self.settings.viewport.image, self.viewport_image.viewport_px)
    }

    /// Whether a picture of `size` fits, with the sentence when it does not.
    fn check_viewport_image(&self, size: (u32, u32)) -> Result<(), String> {
        check_size(&self.render_budget(), size, self.model_bytes())
    }

    /// Ask where it goes, then make it.
    fn save_viewport_image_as(&mut self) {
        let name = file_name(&self.project_name());
        let dir = self.settings.photo.resolved_directory();
        let mut dialog =
            rfd::FileDialog::new().add_filter(t("Image"), &["png", "webp"]).set_file_name(&name).set_title(t("Save viewport image"));
        if dir.is_dir() {
            dialog = dialog.set_directory(&dir);
        }
        let Some(mut path) = dialog.save_file() else { return };
        if path.extension().is_none() {
            path.set_extension("png");
        }
        self.start_viewport_image(&path);
    }

    /// Make the picture on a worker and write it to `path`.
    pub(super) fn start_viewport_image(&mut self, path: &Path) {
        if let Some(why) = self.viewport_image_blocked() {
            self.status = why.into();
            return;
        }
        if self.viewport_image.running.is_some() {
            self.status = t("Still saving the last picture — wait for it, or cancel it first.").into();
            return;
        }
        let size = self.viewport_image_size();
        if let Err(refused) = self.check_viewport_image(size) {
            self.status = refused;
            return;
        }
        let gpu = match self.export_gpu.gpu() {
            Ok(gpu) => gpu,
            Err(e) => {
                self.status = tf("Export failed — {e}", &[("e", &e)]);
                return;
            }
        };
        let request = Request {
            subject: self.viewport_image.drawn.clone(),
            camera: self.camera,
            size,
            display: self.settings.viewport.display,
            edges: self.settings.viewport.show_edges,
            image: self.settings.viewport.image.clone(),
            path: path.to_path_buf(),
        };
        let catalog = self.catalog.clone();
        let job = jobs::spawn("viewport image", move |ticket| render_to_file(&gpu, &catalog, &request, ticket));
        self.viewport_image.running = Some(Running { job, path: path.to_path_buf(), size });
        self.status = tf("Saving {w} × {h}…", &[("w", &size.0), ("h", &size.1)]);
    }

    /// Take a finished picture, if one has finished. Every frame.
    pub(super) fn poll_viewport_image(&mut self, ctx: &egui::Context) {
        let Some(running) = self.viewport_image.running.as_mut() else { return };
        let landed = match running.job.poll() {
            Poll::Running => {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
                return;
            }
            Poll::Done(result) => Some(result),
            Poll::Gone => None,
        };
        let Some(running) = self.viewport_image.running.take() else { return };
        self.status = match landed {
            Some(Ok((w, h))) => tf("Saved {w} × {h} to {path}", &[("w", &w), ("h", &h), ("path", &running.path.display())]),
            Some(Err(failure)) => {
                self.recover_from(&failure);
                tf("Export failed — {e}", &[("e", &p1render::failure_reason(&failure, running.size))])
            }
            None => tf("Export failed — {e}", &[("e", &t("the render stopped"))]),
        };
    }

    /// Stop the picture. Nothing is written.
    fn cancel_viewport_image(&mut self) {
        if let Some(mut running) = self.viewport_image.running.take() {
            running.job.cancel();
            self.status = t("Stopped. Nothing was saved.").into();
        }
    }

    /// The window: the size, the options, and the one button that matters.
    pub(super) fn viewport_image_window(&mut self, ctx: &egui::Context) {
        if !self.viewport_image.open {
            return;
        }
        // Gone with the thing it is a picture of.
        if self.tab.is_photo() || self.home_open {
            self.viewport_image.open = false;
            return;
        }
        let size = self.viewport_image_size();
        let fits = self.check_viewport_image(size);
        let saving = self.viewport_image.running.as_ref().map(|r| (r.size, r.job.stage()));
        let mut image = self.settings.viewport.image.clone();
        let mut open = true;
        let mut action = None;
        egui::Window::new(t("Save viewport image"))
            .id(egui::Id::unique("litor.viewport_image"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(380.0)
            .show(ctx, |ui| {
                kit::dialog_body(ui);
                action = image_panel(ui, &mut image, size, &fits, saving);
            });
        self.settings.viewport.image = image;
        match action {
            Some(ImageAction::Save) => self.save_viewport_image_as(),
            Some(ImageAction::Cancel) => self.cancel_viewport_image(),
            Some(ImageAction::Close) | None => {}
        }
        if !open || action == Some(ImageAction::Close) {
            self.viewport_image.open = false;
        }
    }

    /// Wait for the picture under way and say how it went: for a test, which
    /// has no frames to poll it from.
    pub(super) fn viewport_image_wait(&mut self) -> Option<Result<(u32, u32), String>> {
        let running = self.viewport_image.running.take()?;
        let size = running.size;
        Some(match running.job.wait() {
            Some(Ok(size)) => Ok(size),
            Some(Err(failure)) => {
                self.recover_from(&failure);
                Err(p1render::failure_reason(&failure, size))
            }
            None => Err(t("the render stopped").into()),
        })
    }
}

// ---------------------------------------------------------------------------
// the window's body
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ImageAction {
    Save,
    Cancel,
    Close,
}

fn image_panel(
    ui: &mut egui::Ui,
    image: &mut ViewImage,
    size: (u32, u32),
    fits: &Result<(), String>,
    saving: Option<((u32, u32), &'static str)>,
) -> Option<ImageAction> {
    use egui::RichText;
    let mut action = None;
    ui.spacing_mut().item_spacing.y = theme::space::SM;
    let heading = |ui: &mut egui::Ui, text: &str| {
        ui.label(RichText::new(text).size(theme::text::LABEL).color(theme::ink_muted()));
    };

    heading(ui, t("Size"));
    ui.horizontal_wrapped(|ui| {
        for choice in ImageSize::ALL {
            kit::selectable_value(ui, &mut image.size, choice, choice.label());
        }
    });
    if image.size == ImageSize::Custom {
        ui.horizontal(|ui| {
            ui.label(RichText::new(t("Width")).size(theme::text::BODY).color(theme::ink_muted()));
            ui.add(kit::DragValue::new(&mut image.width).range(MIN_SIDE..=MAX_SIDE).speed(8).suffix(" px"));
            ui.label(RichText::new("×").size(theme::text::BODY).color(theme::ink_muted()));
            ui.label(RichText::new(t("Height")).size(theme::text::BODY).color(theme::ink_muted()));
            ui.add(kit::DragValue::new(&mut image.height).range(MIN_SIDE..=MAX_SIDE).speed(8).suffix(" px"));
        });
    }
    let line = |ui: &mut egui::Ui, text: String, colour: egui::Color32| {
        ui.add(egui::Label::new(RichText::new(text).size(theme::text::BODY).color(colour)).wrap());
    };
    match fits {
        Ok(()) => line(ui, tf("The picture is {w} × {h} pixels.", &[("w", &size.0), ("h", &size.1)]), theme::ink()),
        Err(refused) => line(ui, refused.clone(), theme::warn()),
    }
    line(
        ui,
        tf(
            "The view is the one on screen, at the size you choose · a different shape shows more or less at the sides. Sides run from {min} to {max} pixels.",
            &[("min", &MIN_SIDE), ("max", &MAX_SIDE)],
        ),
        theme::ink_muted(),
    );

    heading(ui, t("In the picture"));
    kit::checkbox(ui, &mut image.transparent, t("Transparent background")).tip(t("Leave the background clear instead of dark"));
    ui.add_enabled_ui(!image.transparent, |ui| {
        kit::checkbox(ui, &mut image.show_grid, t("Show the grid"))
            .tip(t("The ground grid, as the viewport draws it"))
            .disabled_tip(t("A clear background has no ground to draw a grid on"));
    });
    kit::checkbox(ui, &mut image.show_selection, t("Show the selection"))
        .tip(t("Draw the selected parts in their highlight, as the viewport does"));

    ui.add_space(theme::space::SM);
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| match saving {
        Some((busy, stage)) => {
            if kit::button(ui, t("Cancel")).clicked() {
                action = Some(ImageAction::Cancel);
            }
            ui.label(
                RichText::new(format!("{} · {}", tf("Saving {w} × {h}…", &[("w", &busy.0), ("h", &busy.1)]), t(stage)))
                    .size(theme::text::BODY)
                    .color(theme::ink_muted()),
            );
        }
        None => {
            let why = fits.as_ref().err().map(String::as_str);
            let save = kit::Button::new(t("Save as…")).primary();
            if ui
                .add_enabled(why.is_none(), save)
                .tip(t("Choose a file name; it is written as a PNG, or WebP if you name it .webp"))
                .disabled_tip(why.unwrap_or_default())
                .clicked()
            {
                action = Some(ImageAction::Save);
            }
            if kit::button(ui, t("Close")).clicked() {
                action = Some(ImageAction::Close);
            }
        }
    });
    action
}

#[cfg(test)]
mod tests {
    use super::*;

    fn budget(side: u32, memory: u64) -> Budget {
        Budget { limits: litor_render::wgpu::Limits { max_texture_dimension_2d: side, ..Default::default() }, memory }
    }

    fn image(size: ImageSize, width: u32, height: u32) -> ViewImage {
        ViewImage { size, width, height, ..ViewImage::default() }
    }

    #[test]
    fn the_size_is_the_viewports_a_preset_or_the_typed_one_held_to_the_limits() {
        let viewport = (1280, 720);
        assert_eq!(pixels(&image(ImageSize::Viewport, 1, 1), viewport), (1280, 720));
        assert_eq!(pixels(&image(ImageSize::Hd1080, 1, 1), viewport), (1920, 1080));
        assert_eq!(pixels(&image(ImageSize::Uhd4K, 1, 1), viewport), (3840, 2160));
        assert_eq!(pixels(&image(ImageSize::Custom, 2500, 1400), viewport), (2500, 1400));
        // A zero, or an extra zero, is held to what can be meant.
        assert_eq!(pixels(&image(ImageSize::Custom, 0, 99_999), viewport), (MIN_SIDE, MAX_SIDE));
        // A viewport that has not been measured yet is still a picture.
        assert_eq!(pixels(&image(ImageSize::Viewport, 1, 1), (0, 0)), (MIN_SIDE, MIN_SIDE));
    }

    #[test]
    fn a_picture_that_fits_is_let_through_and_one_that_does_not_says_why_and_what_would() {
        let b = budget(8192, 4 << 30);
        assert_eq!(check_size(&b, (3840, 2160), 50 << 20), Ok(()));

        let small = budget(4096, 4 << 30);
        let refused = check_size(&small, (3840, 2400), 0);
        assert_eq!(refused, Ok(()), "3840 is within 4096 a side");
        let refused = check_size(&small, (5000, 2000), 0).unwrap_err();
        assert!(refused.starts_with("Cannot save 5000 × 2000"), "{refused}");
        assert!(refused.contains("at most 4096 pixels a side"), "{refused}");
        let (fw, fh) = largest_fitting(&small, (5000, 2000), 0).expect("something fits");
        assert!(fw <= 4096 && fh <= 4096);
        assert!(refused.contains(&format!("{fw} × {fh}")), "{refused}");
        // The same shape: 5000 : 2000.
        assert!((fw as f32 / fh as f32 - 2.5).abs() < 0.02, "{fw} × {fh}");
        assert_eq!(crate::status::classify(&refused), crate::status::Kind::Error);
    }

    #[test]
    fn a_picture_over_the_memory_budget_is_refused_with_a_smaller_one_that_fits() {
        // A GPU with room for the frame, so it is the memory that says no.
        let mut b = budget(16384, 1 << 30);
        b.limits.max_buffer_size = 1 << 40;
        let refused = check_size(&b, (16384, 8192), 0).unwrap_err();
        assert!(refused.contains("one render may use"), "{refused}");
        let (fw, fh) = largest_fitting(&b, (16384, 8192), 0).expect("something fits");
        assert!(p1render::check(&b, (fw, fh), 0).is_ok());
        assert!(fw < 16384);
        // A model that fills the budget by itself leaves no room for any.
        assert_eq!(largest_fitting(&b, (3840, 2160), 2 << 30), None);
        let none = check_size(&b, (3840, 2160), 2 << 30).unwrap_err();
        assert!(none.contains("no smaller picture fits"), "{none}");
    }

    #[test]
    fn hover_is_never_in_a_picture_and_the_selection_only_when_asked_for() {
        let part = PartId(7);
        let mut one = Instance::new([0.0; 16], [1.0; 4], FLAG_SELECTED);
        let mut two = Instance::new([0.0; 16], [1.0; 4], FLAG_HOVERED);
        let new = Instance::new([0.0; 16], [1.0; 4], litor_render::FLAG_NEW | FLAG_SELECTED);
        one.flags |= litor_render::FLAG_DIMMED;
        two.flags |= litor_render::FLAG_PLAIN;
        let drawn = HashMap::from([(part, vec![one, two, new])]);

        let plain = without_highlights(&drawn, false);
        let flags: Vec<u32> = plain[&part].iter().map(|i| i.flags).collect();
        assert_eq!(flags, [litor_render::FLAG_DIMMED, litor_render::FLAG_PLAIN, litor_render::FLAG_NEW]);

        let shown = without_highlights(&drawn, true);
        let flags: Vec<u32> = shown[&part].iter().map(|i| i.flags).collect();
        assert_eq!(flags[0], FLAG_SELECTED | litor_render::FLAG_DIMMED, "the selection stays");
        assert_eq!(flags[1], litor_render::FLAG_PLAIN, "the hover goes");
        // What the instance is, and where, is untouched.
        assert_eq!(shown[&part][0].transform, one.transform);
        assert_eq!(drawn[&part][0].flags & FLAG_SELECTED, FLAG_SELECTED, "the viewport's own list is not changed");
    }

    /// The window's body over plain data: the size, a line saying what it
    /// comes to, and what it will not do.
    fn panel(
        image: ViewImage,
        size: (u32, u32),
        fits: Result<(), String>,
        saving: Option<((u32, u32), &'static str)>,
    ) -> egui_kittest::Harness<'static, (ViewImage, Option<ImageAction>)> {
        use egui_kittest::Harness;
        let mut harness = Harness::<(ViewImage, Option<ImageAction>)>::builder().with_context_setup(crate::theme::apply).build_ui_state(
            move |ui, state: &mut (ViewImage, Option<ImageAction>)| {
                if let Some(a) = image_panel(ui, &mut state.0, size, &fits, saving) {
                    state.1 = Some(a);
                }
            },
            (image, None),
        );
        harness.run();
        harness
    }

    #[test]
    fn the_window_says_what_the_picture_is_and_offers_the_save() {
        use egui_kittest::kittest::Queryable;
        let mut harness = panel(ViewImage::default(), (1280, 720), Ok(()), None);
        assert!(harness.query_by_label("The picture is 1280 × 720 pixels.").is_some());
        for size in ImageSize::ALL {
            assert!(harness.query_by_label(size.label()).is_some(), "{}", size.label());
        }
        // The typed size is asked for only when it is the one in use.
        assert!(harness.query_by_label("Width").is_none());
        harness.get_by_label("Custom").click();
        harness.run();
        assert!(harness.query_by_label("Width").is_some() && harness.query_by_label("Height").is_some());
        assert_eq!(harness.state().0.size, ImageSize::Custom);
        harness.get_by_label("Transparent background").click();
        harness.run();
        assert!(harness.state().0.transparent);
        harness.get_by_label("Save as…").click();
        harness.run();
        assert_eq!(harness.state().1, Some(ImageAction::Save));
    }

    #[test]
    fn a_size_that_will_not_fit_is_said_and_save_waits() {
        use egui_kittest::kittest::Queryable;
        let refused = "Cannot save 9000 × 9000: this graphics card draws at most 8192 pixels a side. The largest picture of this shape is 8192 × 8192.";
        let mut harness = panel(ViewImage::default(), (9000, 9000), Err(refused.into()), None);
        assert!(harness.query_by_label(refused).is_some(), "the refusal is on the window");
        harness.get_by_label("Save as…").click();
        harness.run();
        assert_eq!(harness.state().1, None, "a disabled Save does nothing");
    }

    #[test]
    fn while_it_saves_the_window_offers_cancel_and_not_a_second_save() {
        use egui_kittest::kittest::Queryable;
        let mut harness = panel(ViewImage::default(), (1920, 1080), Ok(()), Some(((1920, 1080), "Drawing")));
        assert!(harness.query_by_label("Save as…").is_none());
        harness.get_by_label("Cancel").click();
        harness.run();
        assert_eq!(harness.state().1, Some(ImageAction::Cancel));
    }

    #[test]
    fn the_file_is_offered_under_the_projects_name() {
        assert_eq!(file_name("Dragon"), "Dragon-view.png");
        assert_eq!(file_name("  "), "litor-view.png");
        assert_eq!(file_name(""), "litor-view.png");
    }
}
