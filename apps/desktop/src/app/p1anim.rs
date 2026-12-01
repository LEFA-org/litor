//! PHOTO: the shot, moving — the app side of `litor_photo::animation`.
//!
//! A film is many photographs taken with one renderer: the parts' shapes go
//! up once, the light and backdrop are set once from the whole stage's
//! bounds (so the sweep and the shadows do not breathe as a build grows),
//! and then each frame changes only what moves — the camera's angle for a
//! turntable, which parts are shown and how high for a build — draws, reads
//! back, and hands the pixels to a `litor_video` sink.
//!
//! It runs the way Take photo does (`p1render.rs`): on a worker, on the
//! export device, refused before it starts when a frame will not fit, with
//! its progress, an estimate of what is left and Cancel in the footer.
//! Nothing is written where the result goes until the last frame is in.
//!
//! The Animation tab previews in the viewport itself: the frame under the
//! slider, drawn by the viewport's own renderer from the same schedule and
//! the same parts the render will use.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use litor_model::PartId;
use litor_photo::Scene;
use litor_photo::animation::{self, Animation, Frame, Kind};
use litor_render::Instance;
use litor_render::export;

use super::LitorApp;
use super::p1render::{Failure, failure_text};
use crate::i18n::{plural, t, tf};
use crate::jobs::{self, Job, Poll, Ticket};
use crate::ui::photo::{AnimAction, AnimDone, AnimProgress, DockTab, EnvImage, RenderStage, anim_path, anim_preview_frame};

/// The stage as an animation sees it: every part drawn, and the step it goes
/// on in, counted among the steps that have parts.
#[derive(Clone, Default)]
pub struct AnimSubject {
    parts: Vec<(PartId, Instance, usize)>,
    bounds: Option<litor_model::Aabb>,
    stages: usize,
}

impl AnimSubject {
    /// Steps with parts.
    pub fn stages(&self) -> usize {
        self.stages
    }

    /// Around the whole stage, finished.
    pub fn bounds(&self) -> Option<litor_model::Aabb> {
        self.bounds
    }

    /// Every part whose shape a frame may need.
    pub fn part_ids(&self) -> Vec<PartId> {
        let mut ids: Vec<PartId> = self.parts.iter().map(|(p, _, _)| *p).collect();
        ids.sort_unstable_by_key(|p| p.0);
        ids.dedup();
        ids
    }

    /// How far a dropped part falls, for a stage this size.
    pub fn drop_height(&self) -> f32 {
        let radius = self.bounds.map_or(100.0, |b| (glam::Vec3::from(b.max) - glam::Vec3::from(b.min)).length() * 0.5);
        Animation::drop_height(radius)
    }

    /// What `frame` shows, grouped by part for the renderer: everything when
    /// there is no frame, or the camera is what moves.
    pub fn grouped(&self, frame: Option<&Frame>, drop: f32) -> HashMap<PartId, Vec<Instance>> {
        let mut grouped: HashMap<PartId, Vec<Instance>> = HashMap::new();
        for (part, instance, stage) in &self.parts {
            let lift = match frame.map(|f| f.shows(*stage)) {
                None => 0.0,
                Some(None) => continue,
                Some(Some(lift)) => lift,
            };
            let mut instance = *instance;
            // Up is +Y in the world; the matrix is column-major, so the
            // translation's Y is the thirteenth number.
            instance.transform[13] += lift * drop;
            grouped.entry(*part).or_default().push(instance);
        }
        grouped
    }
}

/// One film to make.
pub struct Request {
    pub subject: AnimSubject,
    pub bounds: litor_model::Aabb,
    pub frames: Vec<Frame>,
    pub kind: Kind,
    pub drop: f32,
    pub scene: Scene,
    pub camera: crate::camera::OrbitCamera,
    pub env: Option<Arc<EnvImage>>,
    pub size: (u32, u32),
    pub fps: u32,
    pub format: litor_video::Format,
    pub path: PathBuf,
}

impl Request {
    /// Which frames to show the sink before the first, so a GIF's one
    /// palette has every colour of the film: the finished build; for a
    /// turntable, the model from four sides.
    fn hint_frames(&self) -> Vec<Frame> {
        match self.kind {
            Kind::BuildUp => self.frames.last().copied().into_iter().collect(),
            Kind::Turntable => {
                let n = self.frames.len();
                [0, n / 4, n / 2, 3 * n / 4].into_iter().filter_map(|i| self.frames.get(i).copied()).collect()
            }
        }
    }
}

/// The format `litor_video` writes for the setting.
pub fn video_format(format: animation::Format) -> litor_video::Format {
    match format {
        animation::Format::Gif => litor_video::Format::Gif,
        animation::Format::PngFrames => litor_video::Format::PngSequence,
    }
}

/// What instances are up on the renderer: which steps, and how high.
type Shown = (usize, Option<u32>);

/// Draw one frame of `request` with `renderer`, putting up the instances
/// it shows when they differ from what is up.
fn draw(
    gpu: &export::Gpu,
    catalog: &litor_parts::Catalog,
    request: &Request,
    renderer: &mut litor_render::Renderer,
    shown: &mut Option<Shown>,
    frame: &Frame,
) -> Result<Vec<u8>, Failure> {
    let (key, which) = match request.kind {
        Kind::Turntable => ((usize::MAX, None), None),
        Kind::BuildUp => ((frame.stages, frame.arriving.map(f32::to_bits)), Some(frame)),
    };
    let mut camera = request.camera;
    camera.yaw += frame.turn;
    let drawn = gpu.guarded(|device, queue| {
        if *shown != Some(key) {
            renderer.set_instances(device, queue, catalog, &request.subject.grouped(which, request.drop));
            *shown = Some(key);
        }
        Some(crate::ui::photo::shoot(renderer, device, queue, &request.scene, &camera, &mut |_| true))
    });
    match drawn {
        Err(e) => Err(Failure::Gpu(e)),
        Ok(Err(e)) => Err(Failure::Other(e)),
        Ok(Ok(None)) => Err(Failure::Other(t("could not read the frame back").into())),
        Ok(Ok(Some(pixels))) => Ok(pixels),
    }
}

/// The worker's half: render every frame of `request` on `gpu` and write
/// them. `None` once cancelled, and then nothing was written.
pub fn render_animation(
    gpu: &export::Gpu,
    catalog: &litor_parts::Catalog,
    request: &Request,
    ticket: &Ticket,
) -> Option<Result<litor_video::Written, Failure>> {
    ticket.stage("Preparing the parts");
    let parts = request.subject.part_ids();
    let prepared = gpu.guarded(|device, queue| {
        Some(crate::ui::photo::photo_renderer(
            device,
            queue,
            catalog,
            parts.iter().copied(),
            request.bounds,
            &request.scene,
            request.size,
            request.env.as_deref(),
            &mut |stage| {
                if let RenderStage::Parts(done, total) = stage {
                    ticket.progress(done as u64, total as u64);
                }
                !ticket.cancelled()
            },
        ))
    });
    let mut renderer = match prepared {
        Err(e) => return Some(Err(Failure::Gpu(e))),
        Ok(None) => return None,
        Ok(Some(renderer)) => renderer,
    };
    ticket.check().ok()?;

    let spec = litor_video::Spec {
        width: request.size.0,
        height: request.size.1,
        fps: request.fps,
        transparent: request.scene.export_has_alpha(),
    };
    // Dropped on any way out but the last, which takes away what it wrote.
    let mut sink = match litor_video::create(request.format, &request.path, spec) {
        Ok(sink) => sink,
        Err(e) => return Some(Err(Failure::Other(e))),
    };
    let mut shown = None;
    if sink.wants_hints() {
        ticket.stage("Choosing the colours");
        for frame in request.hint_frames() {
            ticket.check().ok()?;
            match draw(gpu, catalog, request, &mut renderer, &mut shown, &frame) {
                Ok(pixels) => sink.hint(&pixels),
                Err(e) => return Some(Err(e)),
            }
        }
    }

    ticket.stage("Rendering frames");
    let total = request.frames.len() as u64;
    for (i, frame) in request.frames.iter().enumerate() {
        ticket.check().ok()?;
        ticket.progress(i as u64, total);
        let pixels = match draw(gpu, catalog, request, &mut renderer, &mut shown, frame) {
            Ok(pixels) => pixels,
            Err(e) => return Some(Err(e)),
        };
        if let Err(e) = sink.push(&pixels, frame.periods) {
            return Some(Err(Failure::Other(e)));
        }
    }
    ticket.progress(total, total);
    ticket.check().ok()?;
    ticket.stage("Writing the file");
    Some(sink.finish().map_err(Failure::Other))
}

/// A film on its way to a file.
struct Running {
    job: Job<Result<litor_video::Written, Failure>>,
    size: (u32, u32),
    /// When the worker was first seen drawing frames, and how many it had
    /// done then: what the estimate of the rest is measured from.
    frames_from: Option<(Instant, u64)>,
    started: Instant,
}

/// The Animation tab's side of the app.
#[derive(Default)]
pub struct AnimState {
    /// The stage as the preview last drew it; dropped whenever what the
    /// viewport draws is worked out again.
    subject: Option<AnimSubject>,
    running: Option<Running>,
    last: Option<AnimDone>,
}

impl AnimState {
    pub fn is_rendering(&self) -> bool {
        self.running.is_some()
    }

    /// What the viewport draws changed: the stage is worked out again when
    /// next wanted.
    pub fn forget_subject(&mut self) {
        self.subject = None;
    }
}

impl LitorApp {
    /// The stage, each part with the step it goes on in, as PHOTO shows it
    /// — the applied shot's pose and hidden parts where they still hold —
    /// but the whole build, whatever step BUILD is looking at.
    pub(super) fn anim_subject(&self) -> AnimSubject {
        let model = self.workspace.model();
        let order: HashMap<litor_model::StepId, usize> = model.steps().iter().enumerate().map(|(i, s)| (s.id, i)).collect();
        let mut raw: Vec<(PartId, Instance, usize)> = Vec::new();
        let mut bounds: Option<litor_model::Aabb> = None;
        self.with_look(|posed, hidden| {
            self.each_on_stage(&self.stage, posed, hidden, &mut |part, instance, b| {
                bounds = Some(bounds.map_or(b, |acc| acc.union(b)));
                // A part whose step is gone goes on last.
                raw.push((part.part, instance, order.get(&part.step).copied().unwrap_or(usize::MAX)));
            });
        });
        let stages = animation::stages(raw.iter().map(|(_, _, step)| *step));
        let parts = raw.into_iter().map(|(part, instance, step)| (part, instance, stages[&step])).collect();
        AnimSubject { parts, bounds, stages: stages.len() }
    }

    /// Whether the viewport is previewing: PHOTO, on the Animation tab.
    pub(super) fn anim_previewing(&self) -> bool {
        self.tab.is_photo() && self.photo_draft.tab == DockTab::Animation
    }

    /// The frame under the preview's slider.
    fn anim_preview(&self) -> Option<Frame> {
        if !self.anim_previewing() {
            return None;
        }
        anim_preview_frame(&self.settings.photo.animation, &self.photo_draft.anim)
    }

    /// What the preview changes about the instances drawn: `None` when not
    /// previewing; for a turntable, nothing frame to frame.
    pub(super) fn anim_preview_key(&self) -> Option<Shown> {
        if !self.anim_previewing() {
            return None;
        }
        let anim = &self.settings.photo.animation;
        Some(match (anim.kind, self.anim_preview()) {
            (Kind::BuildUp, Some(frame)) => (frame.stages, frame.arriving.map(f32::to_bits)),
            _ => (usize::MAX, None),
        })
    }

    /// The camera the preview draws from: the view, gone round as far as
    /// the frame under the slider says.
    pub(super) fn anim_preview_camera(&self) -> Option<crate::camera::OrbitCamera> {
        let frame = self.anim_preview()?;
        let mut camera = self.camera;
        camera.yaw += frame.turn;
        Some(camera)
    }

    /// What the viewport draws while previewing, and around what.
    pub(super) fn anim_preview_instances(&mut self) -> (HashMap<PartId, Vec<Instance>>, Option<litor_model::Aabb>) {
        if self.anim.subject.is_none() {
            self.anim.subject = Some(self.anim_subject());
        }
        let frame = match self.settings.photo.animation.kind {
            Kind::BuildUp => self.anim_preview(),
            Kind::Turntable => None,
        };
        let subject = self.anim.subject.as_ref().expect("just made");
        (subject.grouped(frame.as_ref(), subject.drop_height()), subject.bounds())
    }

    /// Render GIF / Render frames: the view as it stands, moving as the
    /// Animation tab says, on a worker.
    pub(super) fn start_animation(&mut self) {
        if self.anim.is_rendering() {
            self.export_status = t("Still rendering the animation — wait for it, or cancel it first.").into();
            return;
        }
        if self.photo_render.is_some() {
            self.export_status = t("Still rendering the last photo — wait for it, or cancel it first.").into();
            return;
        }
        let anim = self.settings.photo.animation;
        let subject = self.anim_subject();
        let Some(bounds) = subject.bounds() else {
            self.export_status = tf("Export failed — {e}", &[("e", &t("nothing to photograph"))]);
            return;
        };
        let frames = anim.schedule(subject.stages());
        if frames.is_empty() {
            self.export_status = t("No steps with parts yet: Generate steps… in BUILD makes them.").into();
            return;
        }
        let aspect = self.scene.aspect;
        let size = anim.resolution(aspect);
        if let Err(refused) = self.check_render_size(size, aspect) {
            self.export_status = refused;
            return;
        }
        let current = self.photo_draft.current.filter(|i| *i < self.shots.len());
        let (shot, index) = match current {
            Some(i) => (self.shots[i].name.clone(), i + 1),
            None => ("photo".to_owned(), 1),
        };
        let dir = self.settings.photo.resolved_directory();
        let path = anim_path(&dir, &self.settings.photo.filename_template, &self.project_name(), &shot, index, &super::p1photo::today(), &anim, aspect);
        if let Some(folder) = path.parent()
            && let Err(e) = std::fs::create_dir_all(folder)
        {
            self.export_status = tf("Cannot write to {path} — {e}", &[("path", &folder.display()), ("e", &e)]);
            return;
        }
        let gpu = match self.export_gpu.gpu() {
            Ok(gpu) => gpu,
            Err(e) => {
                self.export_status = tf("Export failed — {e}", &[("e", &e)]);
                return;
            }
        };
        let count = frames.len();
        let request = Request {
            drop: subject.drop_height(),
            subject,
            bounds,
            frames,
            kind: anim.kind,
            scene: self.scene,
            camera: self.camera,
            env: self.env_image.clone().map(Arc::new),
            size,
            fps: anim.fps(),
            format: video_format(anim.format),
            path,
        };
        let catalog = self.catalog.clone();
        let job = jobs::spawn("animation", move |ticket| render_animation(&gpu, &catalog, &request, ticket));
        self.anim.running = Some(Running { job, size, frames_from: None, started: Instant::now() });
        self.photo_draft.anim.playing = None;
        self.export_status = tf("Rendering {frames}…", &[("frames", &plural(count, "{n} frame", "{n} frames"))]);
    }

    /// Stop the film. Nothing is written.
    pub(super) fn cancel_animation(&mut self) {
        if let Some(mut running) = self.anim.running.take() {
            running.job.cancel();
            self.export_status = t("Stopped the render. Nothing was saved.").into();
        }
    }

    /// What the Animation tab asked for.
    pub(super) fn animation_action(&mut self, action: AnimAction) {
        match action {
            AnimAction::Render => self.start_animation(),
            AnimAction::Cancel => self.cancel_animation(),
            AnimAction::OpenFolder => {
                if let Some(done) = &self.anim.last {
                    let path = done.path.clone();
                    // A folder of frames opens; a GIF is shown in its folder.
                    let shown = if path.is_dir() { crate::reveal::open(&path) } else { crate::reveal::reveal(&path) };
                    if let Err(e) = shown {
                        self.status = tf("Could not show the file — {e}", &[("e", &e)]);
                    }
                }
            }
        }
    }

    /// Take a finished film, if one has finished. Every frame.
    pub(super) fn poll_animation(&mut self, ctx: &egui::Context) {
        let Some(running) = self.anim.running.as_mut() else { return };
        let landed = match running.job.poll() {
            Poll::Running => {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
                return;
            }
            Poll::Done(result) => Some(result),
            Poll::Gone => None,
        };
        let Some(running) = self.anim.running.take() else { return };
        self.export_status = match landed {
            Some(Ok(written)) => {
                let name = written.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let size = crate::ui::photo::bytes_label(written.bytes);
                self.anim.last = Some(AnimDone {
                    path: written.path.clone(),
                    bytes: written.bytes,
                    files: written.files,
                    seconds: running.started.elapsed().as_secs_f32(),
                });
                tf("Saved {name} · {size} to {path}", &[("name", &name), ("size", &size), ("path", &written.path.parent().unwrap_or(&written.path).display())])
            }
            Some(Err(failure)) => {
                self.recover_from(&failure);
                failure_text(&failure, running.size)
            }
            None => tf("Export failed — {e}", &[("e", &t("the render stopped"))]),
        };
    }

    /// Tell the Animation tab what it cannot see: the steps, the render
    /// under way and the last one done.
    pub(super) fn anim_sync(&mut self) {
        let stages = match &self.anim.subject {
            Some(subject) => subject.stages(),
            None if self.anim_previewing() => {
                let subject = self.anim_subject();
                let stages = subject.stages();
                self.anim.subject = Some(subject);
                stages
            }
            None => 0,
        };
        let running = self.anim.running.as_mut().map(|running| {
            let stage = running.job.stage();
            let (done, total) = match (stage, running.job.progress()) {
                ("Rendering frames", Some((done, total))) => (done, total),
                _ => (0, 0),
            };
            if total > 0 && running.frames_from.is_none() {
                running.frames_from = Some((Instant::now(), done));
            }
            // From what the frames so far took, once there are a couple.
            let eta = running.frames_from.and_then(|(at, from)| {
                let drawn = done.saturating_sub(from);
                (drawn >= 2).then(|| at.elapsed().as_secs_f32() / drawn as f32 * total.saturating_sub(done) as f32)
            });
            AnimProgress { stage, done: done as usize, total: total as usize, eta }
        });
        let info = &mut self.photo_draft.anim.info;
        info.stages = stages;
        info.running = running;
        info.last = self.anim.last.clone();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::Tab;

    fn instance(y: f32) -> Instance {
        let mut m = glam::Mat4::from_translation(glam::Vec3::new(0.0, y, 0.0)).to_cols_array();
        m[0] = 1.0;
        Instance::new(m, [1.0; 4], 0)
    }

    fn subject() -> AnimSubject {
        AnimSubject {
            parts: vec![
                (PartId(1), instance(0.0), 0),
                (PartId(1), instance(24.0), 1),
                (PartId(2), instance(48.0), 1),
                (PartId(3), instance(72.0), 2),
            ],
            bounds: Some(litor_model::Aabb { min: [-20.0, 0.0, -20.0], max: [20.0, 96.0, 20.0] }),
            stages: 3,
        }
    }

    fn count(grouped: &HashMap<PartId, Vec<Instance>>) -> usize {
        grouped.values().map(Vec::len).sum()
    }

    #[test]
    fn a_build_frame_shows_its_steps_and_lifts_the_one_arriving() {
        let subject = subject();
        assert_eq!(count(&subject.grouped(None, 50.0)), 4, "no frame: everything");
        let first = Frame { stages: 1, arriving: None, turn: 0.0, periods: 1 };
        let one = subject.grouped(Some(&first), 50.0);
        assert_eq!(count(&one), 1);
        assert_eq!(one[&PartId(1)][0].transform[13], 0.0);

        let falling = Frame { stages: 1, arriving: Some(0.5), turn: 0.0, periods: 1 };
        let two = subject.grouped(Some(&falling), 50.0);
        assert_eq!(count(&two), 3, "the first step and the one coming down");
        let heights: Vec<f32> = two[&PartId(1)].iter().map(|i| i.transform[13]).collect();
        assert!(heights.contains(&0.0) && heights.contains(&49.0), "{heights:?}: 24 + half of 50");
        assert_eq!(two[&PartId(2)][0].transform[13], 73.0);
        assert!(!two.contains_key(&PartId(3)), "the last step waits");
        assert_eq!(subject.part_ids(), vec![PartId(1), PartId(2), PartId(3)]);
    }

    #[test]
    fn hints_are_the_finished_build_or_four_sides() {
        let anim = Animation::default();
        let mut request = Request {
            subject: subject(),
            bounds: subject().bounds.unwrap(),
            frames: anim.schedule(3),
            kind: Kind::Turntable,
            drop: 40.0,
            scene: Scene::default(),
            camera: crate::camera::OrbitCamera::default(),
            env: None,
            size: (64, 36),
            fps: 15,
            format: litor_video::Format::Gif,
            path: PathBuf::new(),
        };
        let turns: Vec<f32> = request.hint_frames().iter().map(|f| f.turn).collect();
        assert_eq!(turns.len(), 4);
        assert!((turns[2] - std::f32::consts::PI).abs() < 1e-4, "{turns:?}");
        request.kind = Kind::BuildUp;
        request.frames = Animation { kind: Kind::BuildUp, ..anim }.schedule(3);
        let hints = request.hint_frames();
        assert_eq!(hints.len(), 1);
        assert_eq!(hints[0].stages, 3, "the whole build");
    }

    // -- on a GPU, with the sample -----------------------------------------------

    /// The app with the sample open and PHOTO showing, or `None` without a
    /// GPU or a library.
    fn sample_app() -> Option<LitorApp> {
        let mut app = super::super::p1photo::tests::app()?;
        let sample = litor_build::demo::sample(&app.catalog);
        if let Some(larger) = sample.catalog {
            app.catalog = std::sync::Arc::new(larger);
        }
        app.workspace = sample.workspace;
        app.rebuild_rig_quietly();
        app.tab = Tab::Photo;
        Some(app)
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("litor-anim-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("a scratch folder");
        dir
    }

    fn request(app: &LitorApp, anim: &Animation, frames: usize, path: PathBuf) -> Request {
        let subject = app.anim_subject();
        let mut schedule = anim.schedule(subject.stages());
        schedule.truncate(frames);
        let mut camera = app.camera;
        let b = subject.bounds().expect("the sample has parts");
        let (min, max) = (glam::Vec3::from(b.min), glam::Vec3::from(b.max));
        let (yaw, pitch, distance) =
            litor_photo::frame_preset(litor_photo::CameraPreset::Isometric, app.scene.lens, app.scene.aspect, min, max);
        camera.take_photo_camera(&litor_photo::Camera {
            target: ((min + max) * 0.5).to_array(),
            yaw,
            pitch,
            distance,
            projection: litor_photo::Projection::Perspective,
        });
        Request {
            drop: subject.drop_height(),
            bounds: b,
            subject,
            frames: schedule,
            kind: anim.kind,
            scene: app.scene,
            camera,
            env: None,
            size: anim.resolution(app.scene.aspect),
            fps: anim.fps(),
            format: video_format(anim.format),
            path,
        }
    }

    #[test]
    fn three_frames_of_the_sample_render_to_a_gif_and_to_png_frames() {
        let Some(app) = sample_app() else {
            eprintln!("no GPU or no LDraw library here — skipping");
            return;
        };
        let subject = app.anim_subject();
        assert!(subject.stages() > 10, "the sample is built in steps: {}", subject.stages());
        let gpu = app.export_gpu.gpu().expect("an export device");
        let dir = scratch("sample");

        // A turntable's first three frames, as a GIF.
        let anim = Animation { gif_width: litor_photo::animation::GifWidth::W480, ..Animation::default() };
        let path = dir.join("turn.gif");
        let ticket = Ticket::detached();
        let written = render_animation(&gpu, &app.catalog, &request(&app, &anim, 3, path.clone()), &ticket)
            .expect("not cancelled")
            .expect("renders");
        assert_eq!(written.path, path);
        assert_eq!(ticket.said(), "Writing the file");
        let mut options = gif::DecodeOptions::new();
        options.set_color_output(gif::ColorOutput::RGBA);
        let mut decoder = options.read_info(std::fs::File::open(&path).unwrap()).expect("a GIF");
        assert_eq!((decoder.width() as u32, decoder.height() as u32), anim.resolution(app.scene.aspect));
        assert_eq!(decoder.repeat(), gif::Repeat::Infinite);
        let mut frames = 0;
        while let Some(frame) = decoder.read_next_frame().unwrap() {
            assert!(frame.delay >= 6, "{}", frame.delay);
            frames += 1;
        }
        assert_eq!(frames, 3, "three turns, three different pictures");

        // A build's first three steps, dropping in, as numbered PNGs.
        let anim = Animation {
            kind: Kind::BuildUp,
            arrival: animation::Arrival::Appear,
            frames_per_step: 2,
            format: animation::Format::PngFrames,
            frames_size: litor_photo::ExportSize::Hd720,
            ..Animation::default()
        };
        let folder = dir.join("build");
        std::fs::create_dir_all(&folder).unwrap();
        let written = render_animation(&gpu, &app.catalog, &request(&app, &anim, 3, folder.join("Build.png")), &Ticket::detached())
            .expect("not cancelled")
            .expect("renders");
        assert_eq!((written.files, written.periods), (6, 6), "three steps of two periods each");
        let first = image::open(folder.join("Build_0001.png")).expect("reads").to_rgb8();
        let third = image::open(folder.join("Build_0005.png")).expect("reads").to_rgb8();
        assert_eq!(first.dimensions(), anim.resolution(app.scene.aspect));
        assert_ne!(first.as_raw(), third.as_raw(), "the third step adds something");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_preview_draws_the_frame_under_the_slider() {
        let Some(mut app) = sample_app() else {
            eprintln!("no GPU or no LDraw library here — skipping");
            return;
        };
        let all = count(&app.photo_instances(&app.stage).0);
        assert_eq!(app.anim_preview_key(), None, "not on the Animation tab: no preview");
        app.photo_draft.tab = DockTab::Animation;
        app.anim_sync();
        let stages = app.photo_draft.anim.info.stages;
        assert!(stages > 10, "the tab is told the steps: {stages}");

        // A turntable: every part, and the camera gone round.
        app.photo_draft.anim.frame = 0;
        assert_eq!(app.anim_preview_camera().map(|c| c.yaw), Some(app.camera.yaw), "the first frame is the view itself");
        app.photo_draft.anim.frame = 45;
        let turned = app.anim_preview_camera().expect("a frame").yaw - app.camera.yaw;
        assert!((turned - std::f32::consts::PI).abs() < 1e-4, "half way round at half way: {turned}");
        assert_eq!(count(&app.anim_preview_instances().0), all);

        // A build: the first step alone, then the whole model at the end.
        app.settings.photo.animation.kind = Kind::BuildUp;
        app.photo_draft.anim.frame = 0;
        let key = app.anim_preview_key();
        let first = count(&app.anim_preview_instances().0);
        assert!(first > 0 && first < all / 10, "{first} of {all}");
        app.photo_draft.anim.frame = usize::MAX;
        assert_ne!(app.anim_preview_key(), key, "scrubbing changes what is drawn");
        assert_eq!(count(&app.anim_preview_instances().0), all, "the last frame is the finished build");
        assert_eq!(app.anim_preview_camera().map(|c| c.yaw), Some(app.camera.yaw), "a build's camera stays put");
    }

    /// What the defaults cost on the sample: time and bytes, beside what the
    /// tab estimates. Not run by default (it renders some 3,000 frames):
    /// `cargo test -p litor-desktop --lib -- --ignored --nocapture measure`.
    #[test]
    #[ignore]
    fn measure_the_sample() {
        let Some(app) = sample_app() else { return };
        let gpu = app.export_gpu.gpu().expect("an export device");
        let dir = scratch("measure");
        std::fs::create_dir_all(dir.join("png")).unwrap();
        for (name, anim) in [
            ("turn.gif", Animation::default()),
            ("build.gif", Animation { kind: Kind::BuildUp, ..Animation::default() }),
            ("drop.gif", Animation { kind: Kind::BuildUp, arrival: animation::Arrival::Drop, ..Animation::default() }),
            ("png/Turn.png", Animation { format: animation::Format::PngFrames, ..Animation::default() }),
        ] {
            let started = Instant::now();
            let request = request(&app, &anim, usize::MAX, dir.join(name));
            let frames = request.frames.len();
            let written = render_animation(&gpu, &app.catalog, &request, &Ticket::detached()).unwrap().unwrap();
            let (_, _, guess) = crate::ui::photo::anim::estimate(&anim, app.anim_subject().stages(), app.scene.aspect);
            eprintln!(
                "{name}: {frames} frames, {:.1} s, {} bytes (estimated {guess})",
                started.elapsed().as_secs_f32(),
                written.bytes
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_cancelled_film_leaves_no_file() {
        let Some(app) = sample_app() else {
            eprintln!("no GPU or no LDraw library here — skipping");
            return;
        };
        let gpu = app.export_gpu.gpu().expect("an export device");
        let dir = scratch("cancel");
        let path = dir.join("stopped.gif");
        let anim = Animation { gif_width: litor_photo::animation::GifWidth::W480, ..Animation::default() };
        let request = request(&app, &anim, 90, path.clone());

        // Cancelled partway through the frames, from another thread, as the
        // footer's Cancel would.
        let ticket = Ticket::detached();
        let watcher = {
            let ticket = ticket.clone();
            std::thread::spawn(move || {
                let started = Instant::now();
                while ticket.said() != "Rendering frames" && started.elapsed().as_secs() < 120 {
                    std::thread::sleep(std::time::Duration::from_millis(2));
                }
                std::thread::sleep(std::time::Duration::from_millis(30));
                ticket.cancel();
            })
        };
        let result = render_animation(&gpu, &app.catalog, &request, &ticket);
        watcher.join().unwrap();
        assert!(result.is_none(), "nothing comes back");
        assert!(!path.exists(), "no GIF");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0, "and no partial file beside it");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
