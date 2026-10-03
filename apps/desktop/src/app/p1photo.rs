//! PHOTO: the stage, the camera lock and shot variants — the app side of
//! `litor_photo::stage`.

use std::collections::HashMap;

use glam::Vec3;
use litor_model::{PartId, PartInstanceId};
use litor_photo::stage::Stage;

use super::{LitorApp, StepView};
use crate::ui::photo::{StageAction, Subject};

impl LitorApp {
    /// Use an environment picture, or none.
    pub(super) fn set_hdri(&mut self, path: Option<String>) {
        self.env_image = None;
        self.env_path = None;
        if let Some(path) = path {
            match crate::ui::photo::EnvImage::read(std::path::Path::new(&path)) {
                Ok(env) => {
                    self.env_image = Some(env);
                    self.env_path = Some(path);
                }
                Err(e) => self.status = format!("Environment picture {path} could not be read — {e}"),
            }
        }
        let env = self.env_image.as_ref().map(|e| (e.pixels.as_slice(), e.width, e.height));
        self.renderer.set_environment(&self.device, &self.queue, env);
    }

    pub(super) fn pick_hdri(&mut self) {
        let Some(path) = rfd::FileDialog::new().add_filter("Environment", &["hdr", "png", "jpg", "jpeg"]).pick_file() else {
            return;
        };
        self.set_hdri(Some(path.to_string_lossy().into_owned()));
        if self.env_image.is_some() {
            self.scene.hdri.enabled = true;
            self.touched();
            self.status = "Environment loaded — it lights and reflects; show it behind with Background.".into();
        }
    }

    /// Everything on the stage, posed and coloured per instance, grouped by
    /// part for the renderer. One model's geometry, drawn once per instance.
    pub(super) fn photo_instances(&self, stage: &Stage) -> Subject {
        self.subject_of(stage, &self.posed, &|part| part.hidden)
    }

    /// The same, for any pose and any notion of hidden — a shot's own, say,
    /// rendered in a batch without being applied.
    pub(super) fn subject_of(
        &self,
        stage: &Stage,
        current: &HashMap<PartInstanceId, litor_model::Transform>,
        hidden: &dyn Fn(&litor_model::PartInstance) -> bool,
    ) -> Subject {
        let model = self.workspace.model();
        let last = match self.step_view {
            StepView::Whole => None,
            _ => model.step_index(self.current_step),
        };
        // Instances turn about the middle of the model, not the world origin.
        let (lo, hi) = model
            .iter()
            .map(|i| i.aabb(self.catalog.size(i.part).extent()))
            .fold((Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)), |(a, b), box_| {
                (a.min(Vec3::from(box_.min)), b.max(Vec3::from(box_.max)))
            });
        let pivot = if lo.x <= hi.x { Vec3::new((lo.x + hi.x) * 0.5, 0.0, (lo.z + hi.z) * 0.5) } else { Vec3::ZERO };

        let mut grouped: HashMap<PartId, Vec<litor_render::Instance>> = HashMap::new();
        let mut bounds: Option<litor_model::Aabb> = None;
        for inst in stage.instances() {
            if !inst.visible {
                continue;
            }
            // Each instance in its own pose: a named one from the library, or
            // whatever the model is posed as now.
            let named: Option<HashMap<PartInstanceId, litor_model::Transform>> =
                inst.pose.as_ref().and_then(|name| {
                    let index = self.poses.position(name)?;
                    let (pose, _) = self.poses.load(index, &self.rig)?;
                    Some(litor_build::rig::pose_transforms(model, &self.rig, &pose))
                });
            let none = HashMap::new();
            let posed = if inst.unposed { &none } else { named.as_ref().unwrap_or(current) };
            let place = inst.transform(pivot);
            for part in model.iter() {
                if hidden(part) || !inst.shows(part.id) {
                    continue;
                }
                if let Some(last) = last
                    && model.part_step_index(part).is_some_and(|i| i > last)
                {
                    continue;
                }
                let t = posed.get(&part.id).copied().unwrap_or_else(|| part.transform());
                let world = place * glam::Mat4::from_cols_array(&t.to_mat4());
                let extent = self.catalog.size(part.part).extent();
                // The part's box, carried by the instance's transform.
                let local = litor_model::PartInstance {
                    placement: litor_model::Placement::Free(litor_model::Transform {
                        cols: [
                            world.x_axis.truncate().to_array(),
                            world.y_axis.truncate().to_array(),
                            world.z_axis.truncate().to_array(),
                            world.w_axis.truncate().to_array(),
                        ],
                    }),
                    ..part.clone()
                };
                let b = local.aabb(extent);
                bounds = Some(bounds.map_or(b, |acc| acc.union(b)));
                let colour = self.catalog.color(inst.color_of(part.color));
                grouped.entry(part.part).or_default().push(
                    litor_render::Instance::new(world.to_cols_array(), colour.linear(), 0).with_material(
                        inst.material.map_or_else(|| litor_render::material_of(colour.material), |f| f.material()),
                    ),
                );
            }
        }
        (grouped, bounds)
    }

    pub(super) fn stage_action(&mut self, action: StageAction) {
        // One model is what spacing is measured in, not the stage the
        // viewport bounds may already span.
        let model_size = self.model_footprint();
        match action {
            StageAction::Add => {
                let from = Some(self.photo_draft.stage_selected);
                let spacing = model_size.0 * 1.2;
                self.photo_draft.stage_selected = self.stage.add_copy(from, spacing);
                // A layout in use takes the newcomer in.
                self.stage.relayout(model_size);
                self.frame_stage();
            }
            StageAction::Remove(index) => {
                if self.stage.instances.len() > 1 && index < self.stage.instances.len() {
                    self.stage.instances.remove(index);
                    self.photo_draft.stage_selected = 0;
                    self.stage.relayout(model_size);
                    self.frame_stage();
                }
            }
            StageAction::Layout(layout) => {
                self.stage.layout(layout, model_size);
                self.status = format!("{} layout.", layout.label());
                self.frame_stage();
            }
            StageAction::PoseSheet => {
                let names: Vec<String> = self.poses.poses.iter().map(|p| p.name.clone()).collect();
                self.stage.pose_sheet(&names, model_size);
                self.photo_draft.stage_selected = 0;
                self.status = format!("Pose sheet — {} poses.", names.len());
                self.frame_stage();
            }
            StageAction::ColorVariants => {
                let designation = |p: litor_model::PartId| self.catalog.designation(p).to_owned();
                let (_, colors) = crate::palettes::of_model(self.workspace.model(), &designation);
                let main = colors.first().map_or(4, |(c, _)| *c);
                let pinned = &self.settings.palettes.favourite_colors;
                // Pinned colours if there are any; otherwise the classic few.
                let offered: Vec<u16> = if pinned.is_empty() { vec![4, 1, 14, 2, 0] } else { pinned.clone() };
                self.stage.color_variants(main, &offered, model_size);
                self.photo_draft.stage_selected = 0;
                self.status = format!("{} colour variants of {}.", self.stage.instances.len() - 1, self.catalog.color_name(main));
                self.frame_stage();
            }
            StageAction::Comparison => {
                self.stage.comparison(self.photo_draft.compare_pose.clone(), model_size);
                self.photo_draft.stage_selected = 0;
                self.frame_stage();
            }
            StageAction::HideSelected(index) => {
                let ids: Vec<PartInstanceId> = self.selection.iter().collect();
                if let Some(inst) = self.stage.instances.get_mut(index) {
                    for id in &ids {
                        if !inst.hidden.contains(id) {
                            inst.hidden.push(*id);
                        }
                    }
                    self.status = format!("{} part(s) left out of {}.", ids.len(), inst.name);
                }
            }
            StageAction::Recolour(index, on) => {
                let colour = self.active_color;
                if let Some(inst) = self.stage.instances.get_mut(index) {
                    inst.color = on.then_some(colour);
                    inst.swaps.clear();
                }
            }
            StageAction::Frame => {
                if self.stage.camera_locked {
                    self.status = "The camera is locked.".into();
                    return;
                }
                let (_, bounds) = self.photo_instances(&self.stage.clone());
                if let Some(b) = bounds {
                    let aspect = {
                        let (w, h) = self.renderer.size();
                        w as f32 / h.max(1) as f32
                    };
                    self.camera.frame(Vec3::from(b.min), Vec3::from(b.max), aspect);
                }
            }
        }
        self.stage_changed();
    }

    /// Fit the camera to the stage after a layout, unless it is locked or
    /// the builder asked to keep it.
    fn frame_stage(&mut self) {
        if self.stage.camera_locked || self.photo_draft.keep_camera {
            return;
        }
        let (_, bounds) = self.photo_instances(&self.stage.clone());
        if let Some(b) = bounds {
            let aspect = {
                let (w, h) = self.renderer.size();
                w as f32 / h.max(1) as f32
            };
            self.camera.frame(Vec3::from(b.min), Vec3::from(b.max), aspect);
        }
    }

    /// The stage changed: it is saved with the document and redrawn.
    pub(super) fn stage_changed(&mut self) {
        self.touched();
        self.uploaded = None;
    }

    /// The model's own footprint, X by Z, in LDU.
    fn model_footprint(&self) -> (f32, f32) {
        let model = self.workspace.model();
        let (lo, hi) = model
            .iter()
            .map(|i| i.aabb(self.catalog.size(i.part).extent()))
            .fold((Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)), |(a, b), box_| {
                (a.min(Vec3::from(box_.min)), b.max(Vec3::from(box_.max)))
            });
        if lo.x > hi.x { (200.0, 200.0) } else { ((hi.x - lo.x).max(20.0), (hi.z - lo.z).max(20.0)) }
    }

    /// Whether the PHOTO camera may move.
    pub(super) fn camera_locked(&self) -> bool {
        self.tab.is_photo() && self.stage.camera_locked
    }

    /// Start rendering a list of shots, one per frame.
    pub(super) fn start_batch(&mut self, shots: Vec<usize>) {
        let dir = self.settings.photo.resolved_directory();
        if let Err(e) = std::fs::create_dir_all(&dir) {
            self.export_status = format!("Cannot write to {} — {e}", dir.display());
            return;
        }
        let project = self
            .document
            .as_ref()
            .and_then(|p| p.file_stem())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "litor".into());
        let date = today();
        let names = litor_photo::batch::distinct(
            shots
                .iter()
                .enumerate()
                .filter_map(|(n, i)| {
                    let shot = self.shots.get(*i)?;
                    let (width, height) = shot.scene.export_resolution();
                    Some(litor_photo::batch::file_name(
                        &self.settings.photo.filename_template,
                        &litor_photo::batch::NameParts {
                            project: &project,
                            shot: &shot.name,
                            index: n + 1,
                            width,
                            height,
                            date: &date,
                        },
                        shot.scene.export_format.extension(),
                    ))
                })
                .collect(),
        );
        let total = names.len();
        self.batch = Some(Batch { queue: shots.into_iter().zip(names).collect(), total, done: 0, failed: Vec::new(), dir });
        self.export_status = format!("Rendering {total} shot(s)…");
    }

    /// Render the next shot in the queue, if there is one.
    pub(super) fn batch_step(&mut self) {
        let Some(mut batch) = self.batch.take() else { return };
        if batch.queue.is_empty() {
            self.export_status = if batch.failed.is_empty() {
                format!("Rendered {} shot(s) to {}", batch.done, batch.dir.display())
            } else {
                format!("Rendered {} of {} — failed: {}", batch.done, batch.total, batch.failed.join(", "))
            };
            return;
        }
        let (index, name) = batch.queue.remove(0);
        if let Some(shot) = self.shots.get(index).cloned() {
            match self.render_shot(&shot, &batch.dir.join(&name)) {
                Ok(()) => batch.done += 1,
                Err(e) => batch.failed.push(format!("{} ({e})", shot.name)),
            }
        }
        self.batch = Some(batch);
    }

    pub(super) fn cancel_batch(&mut self) {
        if let Some(batch) = self.batch.take() {
            self.export_status = format!("Stopped after {} of {}.", batch.done, batch.total);
        }
    }

    pub(super) fn batch_progress(&self) -> Option<crate::ui::photo::BatchProgress> {
        self.batch.as_ref().map(|b| crate::ui::photo::BatchProgress { done: b.total - b.queue.len(), total: b.total })
    }

    /// Render a shot as it was saved — camera, light, stage, pose and what it
    /// hid — without putting any of it back into the open scene.
    fn render_shot(&self, shot: &litor_photo::Shot, path: &std::path::Path) -> Result<(), String> {
        let mut pose = litor_build::rig::Pose::default();
        for (parts, angles) in &shot.pose {
            let flipped = (parts.1, parts.0);
            if let Some(joint) = self.rig.joints.iter().find(|j| j.parts == *parts || j.parts == flipped) {
                pose.set(joint, *angles);
            }
        }
        let posed = litor_build::rig::pose_transforms(self.workspace.model(), &self.rig, &pose);
        let hidden: std::collections::HashSet<PartInstanceId> = shot.hidden.iter().copied().collect();
        let stage = shot.stage.clone().unwrap_or_default();
        let subject = self.subject_of(&stage, &posed, &|part| hidden.contains(&part.id));
        let mut camera = self.camera;
        camera.take_photo_camera(&shot.scene.camera);
        crate::ui::photo::export(&self.device, &self.queue, &self.catalog, &subject, &shot.scene, &camera, path, self.env_image.as_ref())
            .map(|_| ())
    }
}

/// A batch render in progress.
#[derive(Debug)]
pub struct Batch {
    /// Shot index and the file name it goes to, in order.
    queue: Vec<(usize, String)>,
    total: usize,
    done: usize,
    failed: Vec<String>,
    dir: std::path::PathBuf,
}

/// Today as `YYYYMMDD`, from the Unix clock, in UTC.
fn today() -> String {
    let days = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() / 86_400) as i64;
    // Civil from days (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}{m:02}{d:02}")
}

#[cfg(test)]
mod tests {
    #[test]
    fn today_is_eight_digits() {
        let t = super::today();
        assert_eq!(t.len(), 8);
        assert!(t.starts_with("20"), "{t}");
    }
}
