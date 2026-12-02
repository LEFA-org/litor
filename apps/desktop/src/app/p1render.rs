//! PHOTO: one picture rendered to a file — off the UI thread, on the export
//! device, with what it will cost weighed before it starts and what went
//! wrong on the GPU said after.
//!
//! Take photo used to draw on the window's device, inside the frame it was
//! pressed in. At 7000 × 3000 the window stood still for the whole render
//! with no way out; a size past the window device's limits was a wgpu panic;
//! a device lost mid-render took the app with it. Now:
//!
//! - **Before**, the size is checked against the export device's limits
//!   (`litor_render::export`) and what the render will hold against a
//!   budget. A picture that will not fit is refused, with the largest one
//!   that will.
//! - **During**, a worker (`crate::jobs`) puts the parts' shapes up one at a
//!   time, draws, reads back and writes, saying which. Cancel stops it
//!   between any two, and no file is written.
//! - **After**, a lost device is let go of and a new one asked for at once;
//!   running out of memory says so, with the size. The window's own device
//!   was never involved, so the window goes on drawing either way.
//!
//! The batch queue and Add to LEFA render the same way and the same checks
//! apply; they wait for it ([`LitorApp::render_now`]).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use litor_photo::{AspectRatio, ExportSize, Scene};
use litor_render::export::{self, GpuError, TooLarge};

use super::LitorApp;
use crate::i18n::{t, tf};
use crate::jobs::{self, Job, Poll, Ticket};
use crate::ui::photo::{EnvImage, RenderStage, Rendering, Subject};

/// One picture to make.
pub struct Request {
    pub subject: Subject,
    pub scene: Scene,
    pub camera: crate::camera::OrbitCamera,
    pub env: Option<Arc<EnvImage>>,
    pub path: PathBuf,
}

impl Request {
    fn size(&self) -> (u32, u32) {
        self.scene.export_resolution()
    }
}

/// Why a picture was not made.
#[derive(Debug, Clone, PartialEq)]
pub enum Failure {
    Gpu(GpuError),
    /// Anything else, already in words: nothing to photograph, the file
    /// would not write.
    Other(String),
}

/// What a render may use.
#[derive(Debug, Clone)]
pub struct Budget {
    /// The export device's.
    pub limits: litor_render::wgpu::Limits,
    /// Bytes one render may hold at once, GPU and CPU together.
    pub memory: u64,
}

/// Why a render was refused before it started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    TooLarge(TooLarge),
    /// It would hold `need` bytes, more than the budget's `budget`.
    Memory { need: u64, budget: u64 },
}

/// What a render of `size` holds at once: the frame, the encoded file at
/// worst as large as the pixels, and the model's shapes and instances.
pub fn need(size: (u32, u32), model: u64) -> u64 {
    export::frame_memory(size.0, size.1) + u64::from(size.0) * u64::from(size.1) * 4 + model
}

/// Whether a picture of `size` of a model holding `model` bytes on the GPU
/// may be rendered.
pub fn check(budget: &Budget, size: (u32, u32), model: u64) -> Result<(), Refusal> {
    export::check_frame(&budget.limits, size.0, size.1).map_err(Refusal::TooLarge)?;
    let need = need(size, model);
    if need > budget.memory {
        return Err(Refusal::Memory { need, budget: budget.memory });
    }
    Ok(())
}

/// The largest export size at `aspect` that [`check`] lets through.
pub fn largest_size(budget: &Budget, aspect: AspectRatio, model: u64) -> Option<ExportSize> {
    ExportSize::ALL.into_iter().rev().find(|s| check(budget, aspect.resolution(s.height()), model).is_ok())
}

/// What stood in the way, as the reason inside a sentence ("… : this
/// graphics card draws at most 8192 pixels a side").
pub fn refusal_why(refusal: Refusal) -> String {
    match refusal {
        Refusal::TooLarge(TooLarge::Side { most }) => {
            tf("this graphics card draws at most {most} pixels a side", &[("most", &most)])
        }
        Refusal::TooLarge(TooLarge::Readback { most }) => {
            tf("this graphics card reads back at most {size} at once", &[("size", &crate::ui::photo::bytes_label(most))])
        }
        Refusal::Memory { need, budget } => tf(
            "it would need about {need}, and one render may use {budget}",
            &[("need", &crate::ui::photo::bytes_label(need)), ("budget", &crate::ui::photo::bytes_label(budget))],
        ),
    }
}

/// The sentence for a refusal: what was asked, what stood in the way, and
/// the largest size that will work.
pub fn refusal_text(refusal: Refusal, size: (u32, u32), aspect: AspectRatio, largest: Option<ExportSize>) -> String {
    let (w, h) = size;
    let why = refusal_why(refusal);
    match largest {
        Some(fits) => {
            let (fw, fh) = aspect.resolution(fits.height());
            tf(
                "Cannot render {w} × {h}: {why}. The largest that works at {aspect} is {size}, {fw} × {fh}.",
                &[("w", &w), ("h", &h), ("why", &why), ("aspect", &aspect.label()), ("size", &t(fits.label())), ("fw", &fw), ("fh", &fh)],
            )
        }
        None => tf("Cannot render {w} × {h}: {why}, and no smaller size fits either.", &[("w", &w), ("h", &h), ("why", &why)]),
    }
}

/// The sentence for a render that failed.
pub fn failure_text(failure: &Failure, size: (u32, u32)) -> String {
    let (w, h) = size;
    match failure {
        Failure::Gpu(GpuError::Lost(_)) => {
            t("Export failed — the graphics card was reset while rendering. Litor has started it again; take the photo once more.").into()
        }
        Failure::Gpu(GpuError::OutOfMemory) => tf(
            "Export failed — the graphics card ran out of memory for {w} × {h}. A smaller size in Output will fit.",
            &[("w", &w), ("h", &h)],
        ),
        Failure::Gpu(GpuError::Failed(e)) | Failure::Other(e) => tf("Export failed — {e}", &[("e", e)]),
    }
}

/// The worker's half: render `request` on `gpu` and write it. `None` once
/// cancelled, and then nothing was written.
pub fn render_to_file(
    gpu: &export::Gpu,
    catalog: &litor_parts::Catalog,
    request: &Request,
    ticket: &Ticket,
) -> Option<Result<(u32, u32), Failure>> {
    let size = request.size();
    ticket.stage("Preparing the parts");
    let drawn = gpu.guarded(|device, queue| {
        Some(crate::ui::photo::render_photo_staged(
            device,
            queue,
            catalog,
            &request.subject,
            &request.scene,
            &request.camera,
            size,
            request.env.as_deref(),
            &mut |stage| {
                match stage {
                    RenderStage::Parts(done, total) => ticket.progress(done as u64, total as u64),
                    RenderStage::Drawing => ticket.stage("Drawing"),
                    RenderStage::Reading => ticket.stage("Reading the picture back"),
                }
                !ticket.cancelled()
            },
        ))
    });
    let pixels = match drawn {
        Err(e) => return Some(Err(Failure::Gpu(e))),
        Ok(Err(e)) => return Some(Err(Failure::Other(e))),
        Ok(Ok(None)) if ticket.cancelled() => return None,
        Ok(Ok(None)) => return Some(Err(Failure::Other(t("could not read the frame back").into()))),
        Ok(Ok(Some(pixels))) => pixels,
    };
    ticket.check().ok()?;
    ticket.stage("Writing the file");
    // What the file is called decides the format, and the scene decides what
    // the file is called — so a path that already says `.webp` wins, which
    // is what a builder who typed it into the save dialog meant.
    let format = litor_photo::ImageFormat::of_path(&request.path).unwrap_or(request.scene.export_format);
    Some(
        crate::ui::photo::write_image(&request.path, format, &pixels, size.0, size.1)
            .map(|()| size)
            .map_err(Failure::Other),
    )
}

/// The memory one render may use: half of this Mac's, which the GPU shares;
/// elsewhere, where Litor cannot ask, a fixed 4 GiB.
fn memory_budget() -> u64 {
    #[cfg(target_os = "macos")]
    {
        crate::macos::physical_memory() / 2
    }
    #[cfg(not(target_os = "macos"))]
    {
        4 << 30
    }
}

/// A picture on its way to a file.
pub struct Running {
    job: Job<Result<(u32, u32), Failure>>,
    path: PathBuf,
    size: (u32, u32),
    /// The shot it is of, by document, place and name, to mark taken when
    /// it lands — if it is still there under that name in that document:
    /// shots can be moved and deleted, and another model opened, while it
    /// renders.
    shot: Option<(Option<PathBuf>, usize, String)>,
}

impl LitorApp {
    pub(super) fn render_budget(&self) -> Budget {
        Budget { limits: self.export_gpu.limits(), memory: memory_budget() }
    }

    /// What the model holds on the GPU: the viewport has the same shapes up
    /// that a render of it will put up.
    pub(super) fn model_bytes(&self) -> u64 {
        let memory = self.renderer.memory();
        memory.geometry + memory.instances
    }

    /// `Err` with the sentence to show when a picture of `scene` at its
    /// export size will not fit.
    pub(super) fn check_render(&self, scene: &Scene) -> Result<(), String> {
        self.check_render_size(scene.export_resolution(), scene.aspect)
    }

    /// The same for a picture of `size` in the frame shape `aspect`: an
    /// animation's frames are not the photograph's size.
    pub(super) fn check_render_size(&self, size: (u32, u32), aspect: AspectRatio) -> Result<(), String> {
        let budget = self.render_budget();
        let model = self.model_bytes();
        check(&budget, size, model).map_err(|refusal| refusal_text(refusal, size, aspect, largest_size(&budget, aspect, model)))
    }

    /// Whether Take photo may start now: one render at a time, and one that
    /// fits. Asked before the save dialog, so nobody names a file for a
    /// picture that will not be made.
    pub(super) fn can_take_photo(&self) -> Result<(), String> {
        if self.photo_render.is_some() {
            return Err(t("Still rendering the last photo — wait for it, or cancel it first.").into());
        }
        if self.anim.is_rendering() {
            return Err(t("Still rendering the animation — wait for it, or cancel it first.").into());
        }
        self.check_render(&self.scene)
    }

    fn request(&self, subject: Subject, scene: &Scene, camera: &crate::camera::OrbitCamera, path: &Path) -> Request {
        Request {
            subject,
            scene: *scene,
            camera: *camera,
            env: self.env_image.clone().map(Arc::new),
            path: path.to_path_buf(),
        }
    }

    /// Render a picture to `path` on a worker, refusing first if it will
    /// not fit. `shot` is marked taken once the file is written.
    pub(super) fn start_photo_render(
        &mut self,
        subject: Subject,
        scene: &Scene,
        camera: &crate::camera::OrbitCamera,
        path: &Path,
        shot: Option<usize>,
    ) {
        let ready = match self.photo_render {
            Some(_) => Err(t("Still rendering the last photo — wait for it, or cancel it first.").to_owned()),
            None if self.anim.is_rendering() => {
                Err(t("Still rendering the animation — wait for it, or cancel it first.").to_owned())
            }
            None => self.check_render(scene),
        };
        if let Err(refused) = ready {
            self.export_status = refused;
            return;
        }
        let gpu = match self.export_gpu.gpu() {
            Ok(gpu) => gpu,
            Err(e) => {
                self.export_status = tf("Export failed — {e}", &[("e", &e)]);
                return;
            }
        };
        let request = self.request(subject, scene, camera, path);
        let size = request.size();
        let catalog = self.catalog.clone();
        let shot = shot.and_then(|i| Some((self.document.clone(), i, self.shots.get(i)?.name.clone())));
        let job = jobs::spawn("photo", move |ticket| render_to_file(&gpu, &catalog, &request, ticket));
        self.photo_render = Some(Running { job, path: path.to_path_buf(), size, shot });
        self.export_status = tf("Rendering {w} × {h}…", &[("w", &size.0), ("h", &size.1)]);
    }

    /// Render a picture to `path` and wait for it: for the batch queue and
    /// Add to LEFA, which go one picture at a time anyway.
    pub(super) fn render_now(
        &self,
        subject: Subject,
        scene: &Scene,
        camera: &crate::camera::OrbitCamera,
        path: &Path,
    ) -> Result<(u32, u32), String> {
        self.check_render(scene)?;
        let gpu = self.export_gpu.gpu()?;
        let request = self.request(subject, scene, camera, path);
        let size = request.size();
        let catalog = self.catalog.clone();
        let result = jobs::spawn("photo", move |ticket| render_to_file(&gpu, &catalog, &request, ticket)).wait();
        match result {
            Some(Ok(size)) => Ok(size),
            Some(Err(failure)) => {
                self.recover_from(&failure);
                Err(failure_reason(&failure, size))
            }
            None => Err(t("the render stopped").into()),
        }
    }

    /// After a lost device: let it go and ask for the next one now, so the
    /// sentence that says it was started again is true.
    pub(super) fn recover_from(&self, failure: &Failure) {
        if matches!(failure, Failure::Gpu(GpuError::Lost(_))) {
            self.export_gpu.forget();
            let _ = self.export_gpu.gpu();
        }
    }

    /// Take a finished render, if one has finished. Every frame.
    pub(super) fn poll_photo_render(&mut self, ctx: &egui::Context) {
        let Some(running) = self.photo_render.as_mut() else { return };
        let landed = match running.job.poll() {
            Poll::Running => {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
                return;
            }
            Poll::Done(result) => Some(result),
            Poll::Gone => None,
        };
        let Some(running) = self.photo_render.take() else { return };
        self.export_status = match landed {
            Some(Ok((w, h))) => {
                if let Some((document, index, name)) = &running.shot
                    && *document == self.document
                    && self.shots.get(*index).is_some_and(|s| &s.name == name)
                {
                    self.mark_taken(*index);
                }
                tf("Saved {w} × {h} to {path}", &[("w", &w), ("h", &h), ("path", &running.path.display())])
            }
            Some(Err(failure)) => {
                self.recover_from(&failure);
                failure_text(&failure, running.size)
            }
            None => tf("Export failed — {e}", &[("e", &t("the render stopped"))]),
        };
    }

    /// Stop the render. Nothing is written.
    pub(super) fn cancel_photo_render(&mut self) {
        if let Some(mut running) = self.photo_render.take() {
            running.job.cancel();
            self.export_status = t("Stopped the render. Nothing was saved.").into();
        }
    }

    /// The render under way, as the footer shows it.
    pub(super) fn photo_rendering(&self) -> Option<Rendering> {
        let running = self.photo_render.as_ref()?;
        Some(Rendering {
            size: running.size,
            stage: running.job.stage(),
            fraction: running.job.progress().map(|(done, total)| done as f32 / total as f32),
        })
    }
}

/// A failure as the reason inside another sentence ("failed: …").
pub(super) fn failure_reason(failure: &Failure, size: (u32, u32)) -> String {
    match failure {
        Failure::Gpu(GpuError::Lost(_)) => t("the graphics card was reset; it has been started again").into(),
        Failure::Gpu(GpuError::OutOfMemory) => {
            tf("the graphics card ran out of memory for {w} × {h}", &[("w", &size.0), ("h", &size.1)])
        }
        Failure::Gpu(GpuError::Failed(e)) | Failure::Other(e) => e.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn budget(side: u32, memory: u64) -> Budget {
        Budget { limits: litor_render::wgpu::Limits { max_texture_dimension_2d: side, ..Default::default() }, memory }
    }

    #[test]
    fn a_render_that_fits_is_let_through() {
        let b = budget(8192, 4 << 30);
        assert_eq!(check(&b, (1920, 1080), 50 << 20), Ok(()));
        assert_eq!(largest_size(&b, AspectRatio::Cinema219, 0), Some(ExportSize::Print3000));
    }

    #[test]
    fn a_side_past_the_gpu_is_refused_with_the_largest_preset_that_works() {
        // An old GPU: 4096 a side. 4K at 21:9 is 5040 wide.
        let b = budget(4096, 4 << 30);
        let size = AspectRatio::Cinema219.resolution(ExportSize::Uhd4K.height());
        let refused = check(&b, size, 0).unwrap_err();
        assert_eq!(refused, Refusal::TooLarge(TooLarge::Side { most: 4096 }));
        let largest = largest_size(&b, AspectRatio::Cinema219, 0);
        assert_eq!(largest, Some(ExportSize::Qhd1440), "3360 × 1440 is the largest under 4096");
        let text = refusal_text(refused, size, AspectRatio::Cinema219, largest);
        assert!(text.starts_with("Cannot render 5040 × 2160"), "{text}");
        assert!(text.contains("4096 pixels a side") && text.contains("1440p, 3360 × 1440"), "{text}");
        assert_eq!(crate::status::classify(&text), crate::status::Kind::Error);
    }

    #[test]
    fn a_render_over_the_memory_budget_is_refused_before_it_starts() {
        // A 7000 × 3000 print: about 500 MB of frame before the model.
        let size = AspectRatio::Cinema219.resolution(ExportSize::Print3000.height());
        let b = budget(16384, 1 << 30);
        assert_eq!(check(&b, size, 0), Ok(()));
        // A model that fills most of the budget on its own leaves no room.
        let model = 900 << 20;
        let Err(Refusal::Memory { need: n, budget: most }) = check(&b, size, model) else { panic!("not refused") };
        assert_eq!((n, most), (need(size, model), 1 << 30));
        let largest = largest_size(&b, AspectRatio::Cinema219, model);
        assert!(largest.is_some_and(|s| s.height() < 3000), "{largest:?}");
        // And a model larger than the budget has no size at all.
        assert_eq!(largest_size(&b, AspectRatio::Cinema219, 2 << 30), None);
        let text = refusal_text(Refusal::Memory { need: n, budget: most }, size, AspectRatio::Cinema219, None);
        assert!(text.contains("no smaller size fits"), "{text}");
    }

    #[test]
    fn every_failure_says_what_happened_and_reads_as_one() {
        for failure in [
            Failure::Gpu(GpuError::Lost("Destroyed".into())),
            Failure::Gpu(GpuError::OutOfMemory),
            Failure::Gpu(GpuError::Failed("bad".into())),
            Failure::Other("nothing to photograph".into()),
        ] {
            let text = failure_text(&failure, (7000, 3000));
            assert_eq!(crate::status::classify(&text), crate::status::Kind::Error, "{text}");
        }
        assert!(failure_text(&Failure::Gpu(GpuError::OutOfMemory), (7000, 3000)).contains("7000 × 3000"));
        assert!(failure_text(&Failure::Gpu(GpuError::Lost(String::new())), (1, 1)).contains("started it again"));
    }

    // -- on a GPU, with the procedural parts -----------------------------------

    use litor_photo::Backdrop;
    use litor_render::export::ExportDevice;

    fn exports() -> Option<ExportDevice> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).ok()?;
        Some(ExportDevice::new(adapter))
    }

    /// The demo tower, framed from the front, to be written to `path`.
    fn tower(catalog: &litor_parts::Catalog, scene: Scene, path: &Path) -> Request {
        let workspace = litor_build::demo::tower(catalog);
        let mut grouped: std::collections::HashMap<_, Vec<litor_render::Instance>> = Default::default();
        let mut bounds: Option<litor_model::Aabb> = None;
        for inst in workspace.model().iter() {
            let size = catalog.size(inst.part).extent();
            let b = inst.aabb(size);
            bounds = Some(bounds.map_or(b, |acc| acc.union(b)));
            grouped
                .entry(inst.part)
                .or_default()
                .push(litor_render::Instance::new(inst.model_matrix(size), catalog.color(inst.color).linear(), 0));
        }
        let b = bounds.expect("a tower");
        let (min, max) = (glam::Vec3::from(b.min), glam::Vec3::from(b.max));
        let (yaw, pitch, distance) = litor_photo::frame_preset(litor_photo::CameraPreset::Front, scene.lens, scene.aspect, min, max);
        let mut camera = crate::camera::OrbitCamera::default();
        camera.take_photo_camera(&litor_photo::Camera {
            target: ((min + max) * 0.5).to_array(),
            yaw,
            pitch,
            distance,
            projection: litor_photo::Projection::Perspective,
        });
        Request { subject: (grouped, bounds), scene, camera, env: None, path: path.to_path_buf() }
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("litor-render-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        dir.join(name)
    }

    #[test]
    fn a_photo_is_written_at_its_size_with_its_alpha_and_says_where_it_got_to() {
        let Some(exports) = exports() else {
            eprintln!("no wgpu adapter — skipping");
            return;
        };
        let catalog = litor_parts::Catalog::new();
        for (aspect, size, format) in [
            (AspectRatio::Landscape169, ExportSize::Hd720, "png"),
            (AspectRatio::Portrait45, ExportSize::Hd1080, "webp"),
        ] {
            let scene = Scene { aspect, export: size, backdrop: Backdrop::Transparent, ..Scene::default() };
            let path = scratch(&format!("tower-{}.{format}", size.label()));
            let request = tower(&catalog, scene, &path);
            let ticket = Ticket::detached();
            let gpu = exports.gpu().expect("a device");
            let written = render_to_file(&gpu, &catalog, &request, &ticket).expect("not cancelled").expect("renders");
            assert_eq!(written, scene.export_resolution());
            assert_eq!(ticket.said(), "Writing the file", "the last stage it said");
            let image = image::open(&path).expect("the file reads").to_rgba8();
            assert_eq!(image.dimensions(), written, "{format}: the size asked for");
            assert_eq!(image.get_pixel(0, 0)[3], 0, "{format}: the backdrop is see-through");
            assert_eq!(image.get_pixel(written.0 / 2, written.1 / 2)[3], 255, "{format}: the model is not");
            let _ = std::fs::remove_file(&path);
        }
    }

    #[test]
    fn a_cancelled_render_writes_nothing() {
        let Some(exports) = exports() else {
            eprintln!("no wgpu adapter — skipping");
            return;
        };
        let catalog = litor_parts::Catalog::new();
        let path = scratch("cancelled.png");
        let _ = std::fs::remove_file(&path);
        let request = tower(&catalog, Scene::default(), &path);
        let ticket = Ticket::detached();
        ticket.cancel();
        let gpu = exports.gpu().expect("a device");
        assert_eq!(render_to_file(&gpu, &catalog, &request, &ticket), None, "nothing comes back");
        assert!(!path.exists(), "and nothing was written");
        assert_eq!(ticket.said(), "Preparing the parts", "it stopped before drawing");
    }

    #[test]
    fn a_lost_device_is_said_and_the_next_render_gets_a_new_one() {
        let Some(exports) = exports() else {
            eprintln!("no wgpu adapter — skipping");
            return;
        };
        let catalog = litor_parts::Catalog::new();
        let path = scratch("lost.png");
        let _ = std::fs::remove_file(&path);
        let request = tower(&catalog, Scene::default(), &path);

        // What a driver reset does to a device, done on purpose.
        let gpu = exports.gpu().expect("a device");
        gpu.device.destroy();
        let lost = render_to_file(&gpu, &catalog, &request, &Ticket::detached()).expect("not cancelled");
        let Err(failure @ Failure::Gpu(GpuError::Lost(_))) = lost else { panic!("not reported as lost: {lost:?}") };
        assert!(!path.exists(), "nothing written from a lost device");
        assert!(failure_text(&failure, request.size()).contains("started it again"));

        // The next one asks for a device of its own and renders.
        let again = exports.gpu().expect("a new device");
        assert_eq!(exports.recovered(), 1, "the lost device was let go of");
        assert!(again.lost().is_none());
        let written = render_to_file(&again, &catalog, &request, &Ticket::detached()).expect("not cancelled");
        assert_eq!(written, Ok(request.size()));
        assert!(path.exists());
        let _ = std::fs::remove_file(&path);
    }
}
