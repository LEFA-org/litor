//! Steps: notes, a view per step, what each adds, thumbnails and build
//! playback. PRD §42–43.

use crate::ui::kit::{self, Tip};
use egui::RichText;
use litor_model::StepId;

use super::{LitorApp, StepView};
use crate::theme;

/// Build playback in progress.
#[derive(Debug, Clone, Copy)]
pub struct Playback {
    pub last: std::time::Instant,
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

    /// Advance playback when a step has had its time.
    pub(super) fn playback_tick(&mut self, ctx: &egui::Context) {
        let Some(mut play) = self.playback else { return };
        ctx.request_repaint();
        if play.last.elapsed().as_secs_f32() < self.settings.steps.playback_seconds.max(0.1) {
            return;
        }
        play.last = std::time::Instant::now();
        match self.step_offset(1) {
            Some(next) => self.go_to_step(next),
            None if self.settings.steps.playback_loop => {
                let first = self.workspace.model().first_step();
                self.go_to_step(first);
            }
            None => {
                self.playback = None;
                self.status = "Playback finished.".into();
                return;
            }
        }
        self.playback = Some(play);
    }

    /// The step panel's P1 half, under the list.
    pub(super) fn steps_extra(&mut self, ui: &mut egui::Ui) {
        let chrome = self.chrome;
        let current = self.current_step;

        // Playback: the build as it went together.
        crate::ui::section(ui, "playback");
        chrome.live(ui, |ui| {
            ui.horizontal(|ui| {
                if kit::small_button(ui, "Prev").clicked()
                    && let Some(id) = self.step_offset(-1)
                {
                    self.go_to_step(id);
                }
                let playing = self.playback.is_some();
                if kit::small_button(ui, if playing { "Pause" } else { "Play" }).clicked() {
                    if playing {
                        self.playback = None;
                    } else {
                        self.step_view = StepView::ThroughCurrent;
                        if self.step_offset(1).is_none() {
                            let first = self.workspace.model().first_step();
                            self.go_to_step(first);
                        }
                        self.playback = Some(Playback { last: std::time::Instant::now() });
                    }
                }
                if kit::small_button(ui, "Next").clicked()
                    && let Some(id) = self.step_offset(1)
                {
                    self.go_to_step(id);
                }
                kit::checkbox(ui, &mut self.settings.steps.playback_loop, "Loop");
            });
            ui.add(
                kit::Slider::new(&mut self.settings.steps.playback_seconds, 0.2..=5.0)
                    .suffix(" s")
                    .text("per step"),
            );
        });

        // The step's own picture.
        self.refresh_step_thumbnail(ui.ctx());
        if let Some((_, texture)) = self.step_thumbs.get(&current) {
            ui.add(egui::Image::new((texture.id(), egui::vec2(ui.available_width(), ui.available_width() * 9.0 / 16.0))).corner_radius(4.0));
        }

        // What this step adds, by part.
        crate::ui::section(ui, "this step adds");
        let mut adds: std::collections::BTreeMap<String, usize> = Default::default();
        for inst in self.workspace.model().parts_in_step(current) {
            *adds.entry(format!("{} {}", self.catalog.designation(inst.part), self.catalog.description(inst.part))).or_default() += 1;
        }
        chrome.live(ui, |ui| {
            for (part, n) in adds.iter().take(16) {
                ui.label(RichText::new(format!("+{n}  {part}")).size(theme::text::LABEL));
            }
            if adds.len() > 16 {
                crate::ui::hint(ui, &format!("and {} more kinds", adds.len() - 16));
            }
        });
        if adds.is_empty() {
            crate::ui::empty_note(ui, "Nothing yet.");
        }

        // The step's note, undoable.
        crate::ui::section(ui, "note");
        if self.step_note_for != Some(current) {
            self.step_note_for = Some(current);
            self.step_note = self.workspace.model().step(current).map(|s| s.note.clone()).unwrap_or_default();
        }
        chrome.live(ui, |ui| {
            let r = ui.add(
                kit::TextEdit::multiline(&mut self.step_note)
                    .hint_text("What happens in this step")
                    .desired_rows(2)
                    .desired_width(f32::INFINITY),
            );
            if r.lost_focus() && self.workspace.set_step_note(current, &self.step_note.clone()) {
                self.status = "Step note saved.".into();
            }
        });

        // A view per step.
        chrome.live(ui, |ui| {
            ui.horizontal(|ui| {
                if kit::small_button(ui, "Use this view").tip("Opening this step looks from here").clicked() {
                    let c = &self.camera;
                    let view = [c.target.x, c.target.y, c.target.z, c.yaw, c.pitch, c.distance];
                    self.workspace.set_step_camera(current, Some(view));
                    self.status = "This step now opens on this view.".into();
                }
                let has = self.workspace.model().step(current).is_some_and(|s| s.camera.is_some());
                if has && kit::small_button(ui, "Forget view").clicked() {
                    self.workspace.set_step_camera(current, None);
                }
            });
        });

        // Selecting by step range.
        crate::ui::section(ui, "select steps");
        let count = self.workspace.model().steps().len();
        chrome.live(ui, |ui| {
            ui.horizontal(|ui| {
                ui.add(kit::DragValue::new(&mut self.step_range.0).range(1..=count).prefix("from "));
                ui.add(kit::DragValue::new(&mut self.step_range.1).range(1..=count).prefix("to "));
                if kit::small_button(ui, "Select").clicked() {
                    let (a, b) = (self.step_range.0.max(1) - 1, self.step_range.1.max(1) - 1);
                    self.grow_selection(litor_build::select::SelectBy::StepRange { from: a, to: b });
                }
            });
        });
    }

    /// Draw the current step's thumbnail, if it is missing or stale.
    fn refresh_step_thumbnail(&mut self, ctx: &egui::Context) {
        let revision = self.workspace.revision();
        let current = self.current_step;
        if self.step_thumbs.get(&current).is_some_and(|(at, _)| *at == revision) {
            return;
        }
        let model = self.workspace.model();
        let Some(last) = model.step_index(current) else { return };
        let subject = self.subject_of(&litor_photo::stage::Stage::default(), &self.posed, &|part| {
            part.hidden || model.part_step_index(part).is_some_and(|i| i > last)
        });
        let size = (256, 144);
        let mut scene = self.scene;
        scene.aspect = litor_photo::AspectRatio::Landscape169;
        if let Ok(pixels) = crate::ui::photo::render_photo(
            &self.device,
            &self.queue,
            &self.catalog,
            &subject,
            &scene,
            &self.camera,
            size,
            self.env_image.as_ref(),
        ) {
            let image = egui::ColorImage::from_rgba_unmultiplied([size.0 as usize, size.1 as usize], &pixels);
            let texture = ctx.load_texture(format!("litor.step.{}", current.0), image, egui::TextureOptions::LINEAR);
            self.step_thumbs.insert(current, (revision, texture));
        }
    }
}
