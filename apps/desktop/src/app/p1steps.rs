//! Steps: going to a step, its saved view and its picture, and build
//! playback. PRD §42–43. What draws them is `app/steps_panel.rs`.

use std::time::Instant;

use litor_model::StepId;

use super::{LitorApp, StepView, Tab};

/// Build playback, from Play until Exit.
#[derive(Debug, Clone, Copy)]
pub struct Playback {
    /// When the step showing came up.
    pub last: Instant,
    /// Held on the step showing.
    pub paused: bool,
    /// The last step has had its time and the bar offers Play again.
    pub finished: bool,
}

impl Playback {
    fn new() -> Self {
        Self { last: Instant::now(), paused: false, finished: false }
    }
}

impl LitorApp {
    /// Open a step: the current one, and its own view if it has one.
    pub(super) fn go_to_step(&mut self, id: StepId) {
        self.current_step = id;
        // Stepping through the build means seeing it built that far: from
        // the whole model, Prev and Next changed a number and nothing else.
        self.step_view = StepView::ThroughCurrent;
        if let Some(c) = self.workspace.model().step(id).and_then(|s| s.camera)
            && !self.camera_locked()
        {
            self.camera.target = glam::Vec3::new(c[0], c[1], c[2]);
            self.camera.yaw = c[3];
            self.camera.pitch = c[4];
            self.camera.distance = c[5];
        }
    }

    fn step_offset(&self, by: i32) -> Option<StepId> {
        let steps = self.workspace.model().steps();
        let at = self.workspace.model().step_index(self.current_step)? as i32 + by;
        steps.get(usize::try_from(at).ok()?).map(|s| s.id)
    }

    /// Start playing the build: from the current step, or from the first
    /// when the current one is the last.
    pub(super) fn play(&mut self) {
        if self.workspace.model().steps().len() < 2 {
            return;
        }
        let from = if self.step_offset(1).is_none() {
            self.workspace.model().first_step()
        } else {
            self.current_step
        };
        self.go_to_step(from);
        self.playback = Some(Playback::new());
    }

    /// Exit: the docks come back, on the step playback stopped at.
    pub(super) fn stop_playback(&mut self) {
        self.playback = None;
    }

    /// Previous or next, by hand, while playing.
    pub(super) fn playback_step(&mut self, by: i32) {
        if let Some(id) = self.step_offset(by) {
            self.go_to_step(id);
            self.restart_step_clock();
        }
    }

    pub(super) fn set_paused(&mut self, paused: bool) {
        if let Some(play) = &mut self.playback {
            play.paused = paused;
            play.last = Instant::now();
        }
    }

    /// The step showing gets its full time again.
    pub(super) fn restart_step_clock(&mut self) {
        if let Some(play) = &mut self.playback {
            play.last = Instant::now();
            play.finished = false;
        }
    }

    /// Advance playback when a step has had its time. Esc stops it, and so
    /// does leaving BUILD.
    pub(super) fn playback_tick(&mut self, ctx: &egui::Context) {
        let Some(mut play) = self.playback else { return };
        if self.tab != Tab::Build || self.home_open {
            self.playback = None;
            return;
        }
        // Taken here, before the viewport's keys see it: Esc there would
        // drop the selection too.
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.stop_playback();
            return;
        }
        if play.paused || play.finished {
            return;
        }
        ctx.request_repaint();
        if play.last.elapsed().as_secs_f32() < self.settings.steps.playback_seconds.max(0.1) {
            return;
        }
        play.last = Instant::now();
        match self.step_offset(1) {
            Some(next) => self.go_to_step(next),
            None if self.settings.steps.playback_loop => {
                let first = self.workspace.model().first_step();
                self.go_to_step(first);
            }
            None => {
                play.finished = true;
                self.status = crate::i18n::t("Playback finished.").into();
            }
        }
        self.playback = Some(play);
    }

    /// A picture of a step from its saved view, drawn again when the model
    /// or the view changes.
    pub(super) fn step_view_thumb(&mut self, ctx: &egui::Context, step: StepId, view: [f32; 6]) -> Option<egui::TextureId> {
        let key = {
            use std::hash::{Hash, Hasher};
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            self.workspace.revision().hash(&mut hasher);
            for value in view {
                value.to_bits().hash(&mut hasher);
            }
            hasher.finish()
        };
        if let Some((at, texture)) = self.step_thumbs.get(&step)
            && *at == key
        {
            return Some(texture.id());
        }
        // A picture that could not be made is not tried again every frame.
        let failed = egui::Id::unique(("litor.step.thumb.failed", step.0));
        if ctx.data(|d| d.get_temp::<u64>(failed)) == Some(key) {
            return None;
        }
        let model = self.workspace.model();
        let last = model.step_index(step)?;
        let subject = self.subject_of(&litor_photo::stage::Stage::default(), &self.posed, &|part| {
            part.hidden || model.part_step_index(part).is_some_and(|i| i > last)
        });
        let mut camera = self.camera;
        camera.target = glam::Vec3::new(view[0], view[1], view[2]);
        camera.yaw = view[3];
        camera.pitch = view[4];
        camera.distance = view[5];
        let size = (256, 144);
        let mut scene = self.scene;
        scene.aspect = litor_photo::AspectRatio::Landscape169;
        let pixels: Option<Vec<u8>> = crate::ui::photo::render_photo(
            &self.device,
            &self.queue,
            &self.catalog,
            &subject,
            &scene,
            &camera,
            size,
            self.env_image.as_ref(),
        )
        .ok();
        let Some(pixels) = pixels else {
            ctx.data_mut(|d| d.insert_temp(failed, key));
            return None;
        };
        let image = egui::ColorImage::from_rgba_unmultiplied([size.0 as usize, size.1 as usize], &pixels);
        let texture = ctx.load_texture(format!("litor.step.{}", step.0), image, egui::TextureOptions::LINEAR);
        let id = texture.id();
        self.step_thumbs.insert(step, (key, texture));
        Some(id)
    }
}
