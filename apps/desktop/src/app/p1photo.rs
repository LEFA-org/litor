//! PHOTO: the stage, the camera lock and shot variants — the app side of
//! `litor_photo::stage`.

use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};

use glam::Vec3;
use litor_model::{PartId, PartInstanceId};
use litor_photo::stage::Stage;

use super::{LitorApp, StepView};
use crate::i18n::{plural, t, tf};
use crate::theme;
use crate::ui::photo::{Info, OutdatedAction, QueueAction, QueueRow, QueueState, ShotAction, ShotInfo, StageAction, Subject};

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
                Err(e) => self.status = tf("Environment picture {path} could not be read — {e}", &[("path", &path), ("e", &e)]),
            }
        }
        let env = self.env_image.as_ref().map(|e| (e.pixels.as_slice(), e.width, e.height));
        self.renderer.set_environment(&self.device, &self.queue, env);
    }

    pub(super) fn pick_hdri(&mut self) {
        let Some(path) = rfd::FileDialog::new().add_filter(t("Environment"), &["hdr", "png", "jpg", "jpeg"]).pick_file() else {
            return;
        };
        self.set_hdri(Some(path.to_string_lossy().into_owned()));
        if self.env_image.is_some() {
            self.scene.hdri.enabled = true;
            self.touched();
            self.status = t("Environment loaded — it lights and reflects; show it behind with Background.").into();
        }
    }

    /// Everything on the stage, posed and coloured per instance, grouped by
    /// part for the renderer. One model's geometry, drawn once per instance.
    ///
    /// Shown as the applied shot has it, where its [`Look`] still holds; as
    /// the model is everywhere else.
    pub(super) fn photo_instances(&self, stage: &Stage) -> Subject {
        self.with_look(|posed, hidden| self.subject_of(stage, posed, hidden))
    }

    /// Run `f` with the pose and the notion of hidden PHOTO shows: the
    /// applied shot's where its look still holds, the model's otherwise.
    pub(super) fn with_look<R>(
        &self,
        f: impl FnOnce(&HashMap<PartInstanceId, litor_model::Transform>, &dyn Fn(&litor_model::PartInstance) -> bool) -> R,
    ) -> R {
        let posed = self.look_pose().map(|angles| {
            let (pose, _) = self.pose_by_parts(angles);
            litor_build::rig::pose_transforms(self.workspace.model(), &self.rig, &pose)
        });
        let posed = posed.as_ref().unwrap_or(&self.posed);
        match self.look_hidden() {
            Some(hidden) => f(posed, &|part| hidden.contains(&part.id)),
            None => f(posed, &|part| part.hidden),
        }
    }

    /// Show `shot`'s visibility and pose in PHOTO, leaving the model's own
    /// alone. Returns how many of its joints the rig no longer has.
    pub(super) fn apply_look(&mut self, shot: &litor_photo::Shot) -> usize {
        let (_, lost) = self.pose_by_parts(&shot.pose);
        self.photo.look = Look {
            hidden: Some((shot.hidden.iter().copied().collect(), self.hidden_parts())),
            pose: Some((shot.pose.clone(), self.pose.clone())),
        };
        self.uploaded = None;
        lost
    }

    /// Drop the applied shot's look: another model is open.
    pub(super) fn forget_look(&mut self) {
        self.photo.look = Look::default();
    }

    /// The parts PHOTO leaves out instead of the model's hidden ones, while
    /// the model's are still what they were when the shot was applied.
    pub(super) fn look_hidden(&self) -> Option<&HashSet<PartInstanceId>> {
        let (hidden, over) = self.photo.look.hidden.as_ref()?;
        (*over == self.hidden_parts()).then_some(hidden)
    }

    /// The angles PHOTO poses the model in instead of the pose, while the
    /// pose is still what it was when the shot was applied.
    pub(super) fn look_pose(&self) -> Option<&[((PartInstanceId, PartInstanceId), [f32; 3])]> {
        let (angles, over) = self.photo.look.pose.as_ref()?;
        (*over == self.pose).then_some(angles.as_slice())
    }

    /// The model's own hidden parts, in model order.
    fn hidden_parts(&self) -> Vec<PartInstanceId> {
        self.workspace.model().iter().filter(|i| i.hidden).map(|i| i.id).collect()
    }

    /// Angles saved against the parts each joint joins, on the rig as it is
    /// now — and how many name a joint it no longer has.
    fn pose_by_parts(&self, angles: &[((PartInstanceId, PartInstanceId), [f32; 3])]) -> (litor_build::rig::Pose, usize) {
        let mut pose = litor_build::rig::Pose::default();
        let mut lost = 0;
        for (parts, angles) in angles {
            let flipped = (parts.1, parts.0);
            match self.rig.joints.iter().find(|j| j.parts == *parts || j.parts == flipped) {
                Some(joint) => pose.set(joint, *angles),
                None => lost += 1,
            }
        }
        (pose, lost)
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
        let mut grouped: HashMap<PartId, Vec<litor_render::Instance>> = HashMap::new();
        let mut bounds: Option<litor_model::Aabb> = None;
        self.each_on_stage(stage, current, hidden, &mut |part, instance, b| {
            if let Some(last) = last
                && model.part_step_index(part).is_some_and(|i| i > last)
            {
                return;
            }
            bounds = Some(bounds.map_or(b, |acc| acc.union(b)));
            self.each_drawn(part, instance, &mut |drawn, i| grouped.entry(drawn).or_default().push(i));
        });
        (grouped, bounds)
    }

    /// Every part on the stage, as [`Self::subject_of`] would draw it: the
    /// model's part, the instance to draw and its box, each instance of the
    /// model in turn.
    pub(super) fn each_on_stage(
        &self,
        stage: &Stage,
        current: &HashMap<PartInstanceId, litor_model::Transform>,
        hidden: &dyn Fn(&litor_model::PartInstance) -> bool,
        visit: &mut dyn FnMut(&litor_model::PartInstance, litor_render::Instance, litor_model::Aabb),
    ) {
        let model = self.workspace.model();
        // Instances turn about the middle of the model, not the world origin.
        let (lo, hi) = model
            .iter()
            .map(|i| i.aabb(self.catalog.size(i.part).extent()))
            .fold((Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)), |(a, b), box_| {
                (a.min(Vec3::from(box_.min)), b.max(Vec3::from(box_.max)))
            });
        let pivot = if lo.x <= hi.x { Vec3::new((lo.x + hi.x) * 0.5, 0.0, (lo.z + hi.z) * 0.5) } else { Vec3::ZERO };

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
                let colour = self.catalog.color(inst.color_of(part.color));
                visit(
                    part,
                    litor_render::Instance::new(world.to_cols_array(), colour.linear(), 0).with_material(
                        inst.material.map_or_else(|| litor_render::material_of(colour.material), |f| f.material()),
                    ),
                    b,
                );
            }
        }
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
                self.status = tf("{layout} layout.", &[("layout", &t(layout.label()))]);
                self.frame_stage();
            }
            StageAction::PoseSheet => {
                let names: Vec<String> = self.poses.poses.iter().map(|p| p.name.clone()).collect();
                self.stage.pose_sheet(&names, model_size);
                self.photo_draft.stage_selected = 0;
                self.status = tf("Pose sheet — {poses}.", &[("poses", &plural(names.len(), "{n} pose", "{n} poses"))]);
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
                self.status = tf(
                    "{n} colour variants of {colour}.",
                    &[("n", &(self.stage.instances.len() - 1)), ("colour", &self.catalog.color_name(main))],
                );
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
                    self.status =
                        tf("{parts} left out of {name}.", &[("parts", &plural(ids.len(), "{n} part", "{n} parts")), ("name", &inst.name)]);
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
                    self.status = t("The camera is locked — untick Camera lock in Photo to move it.").into();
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

    /// Queue a list of shots for rendering, one per frame. Joins the batch
    /// already running, if there is one.
    pub(super) fn start_batch(&mut self, shots: Vec<usize>) {
        let dir = self.settings.photo.resolved_directory();
        if let Err(e) = std::fs::create_dir_all(&dir) {
            self.export_status = tf("Cannot write to {path} — {e}", &[("path", &dir.display()), ("e", &e)]);
            return;
        }
        let project = self.project_name();
        let date = today();
        let chosen: Vec<(usize, &litor_photo::Shot)> =
            shots.iter().filter_map(|i| self.shots.get(*i).map(|s| (*i, s))).collect();
        let outputs = self.settings.photo.chosen_outputs();
        let project = if project.is_empty() { "litor".to_owned() } else { project };
        let jobs = litor_photo::batch::plan(
            &chosen,
            &outputs,
            &self.settings.photo.filename_template,
            &project,
            &date,
            self.settings.photo.folder_per_output,
        );
        let entries: Vec<Entry> = jobs
            .into_iter()
            .map(|job| Entry { title: self.job_title(&job), job, dir: dir.clone(), state: EntryState::Queued })
            .collect();
        let added = entries.len();
        match &mut self.batch {
            Some(batch) => batch.rows.extend(entries),
            None => self.batch = Some(Batch { rows: entries }),
        }
        self.export_status = tf("Rendering {pictures}…", &[("pictures", &plural(added, "{n} picture", "{n} pictures"))]);
    }

    /// "Hero · 3840 × 2160 PNG".
    fn job_title(&self, job: &litor_photo::batch::Job) -> String {
        let Some(shot) = self.shots.get(job.shot) else { return job.path.display().to_string() };
        let mut scene = shot.scene;
        if let Some(output) = &job.output {
            output.apply(&mut scene);
        }
        let (w, h) = scene.export_resolution();
        format!("{} · {w} × {h} {}", shot.name, scene.export_format.label())
    }

    /// Render the next shot in the queue, if there is one.
    pub(super) fn batch_step(&mut self) {
        let Some(mut batch) = self.batch.take() else { return };
        if let Some(entry) = batch.rows.iter_mut().find(|e| e.state == EntryState::Queued) {
            let job = entry.job.clone();
            let path = entry.dir.join(&job.path);
            let result = match self.shots.get(job.shot).cloned() {
                Some(mut shot) => {
                    if let Some(output) = &job.output {
                        output.apply(&mut shot.scene);
                    }
                    match path.parent() {
                        Some(folder) => std::fs::create_dir_all(folder).map_err(|e| e.to_string()),
                        None => Ok(()),
                    }
                    .and_then(|()| self.render_shot(&shot, &path))
                }
                None => Err(t("the shot was deleted").to_owned()),
            };
            entry.state = match result {
                Ok(()) => {
                    self.mark_taken(job.shot);
                    EntryState::Done { bytes: std::fs::metadata(&path).map_or(0, |m| m.len()), path }
                }
                Err(e) => EntryState::Failed(e),
            };
        }
        if batch.rows.iter().any(|e| e.state == EntryState::Queued) {
            self.batch = Some(batch);
            return;
        }
        // Finished: the rows move to the queue's history, and the clock that
        // drove the batch stops.
        let done = batch.rows.iter().filter(|e| matches!(e.state, EntryState::Done { .. })).count();
        let failed: Vec<&str> = batch.rows.iter().filter(|e| matches!(e.state, EntryState::Failed(_))).map(|e| e.title.as_str()).collect();
        self.export_status = if failed.is_empty() {
            tf(
                "Rendered {pictures} to {path}",
                &[
                    ("pictures", &plural(done, "{n} picture", "{n} pictures")),
                    ("path", &self.settings.photo.resolved_directory().display()),
                ],
            )
        } else {
            tf(
                "Rendered {done} of {total} — failed: {list}",
                &[("done", &done), ("total", &batch.rows.len()), ("list", &failed.join(", "))],
            )
        };
        self.photo.finished.extend(batch.rows);
        let extra = self.photo.finished.len().saturating_sub(FINISHED_KEPT);
        self.photo.finished.drain(..extra);
    }

    pub(super) fn cancel_batch(&mut self) {
        if let Some(batch) = self.batch.take() {
            let total = batch.rows.len();
            let kept: Vec<Entry> = batch.rows.into_iter().filter(|e| e.state != EntryState::Queued).collect();
            self.export_status = tf("Stopped after {n} of {total}.", &[("n", &kept.len()), ("total", &total)]);
            self.photo.finished.extend(kept);
        }
    }

    pub(super) fn batch_progress(&self) -> Option<crate::ui::photo::BatchProgress> {
        self.batch.as_ref().map(|b| crate::ui::photo::BatchProgress {
            done: b.rows.iter().filter(|e| e.state != EntryState::Queued).count(),
            total: b.rows.len(),
        })
    }

    /// The queue as the Render queue tab shows it: this batch first, in
    /// order, then what finished before, newest first.
    fn queue_refs(&self) -> Vec<(RowRef, &Entry)> {
        let mut rows: Vec<(RowRef, &Entry)> = Vec::new();
        if let Some(batch) = &self.batch {
            rows.extend(batch.rows.iter().enumerate().map(|(i, e)| (RowRef::Batch(i), e)));
        }
        rows.extend(self.photo.finished.iter().enumerate().rev().map(|(i, e)| (RowRef::Finished(i), e)));
        rows
    }

    pub(super) fn queue_rows(&self) -> Vec<QueueRow> {
        let progress = self.batch_progress().unwrap_or_default();
        let mut rendering = false;
        let mut place = 0;
        self.queue_refs()
            .into_iter()
            .map(|(_, entry)| {
                let state = match &entry.state {
                    EntryState::Queued if !rendering => {
                        rendering = true;
                        QueueState::Rendering { done: progress.done, total: progress.total }
                    }
                    EntryState::Queued => {
                        place += 1;
                        QueueState::Queued { place: place + 1 }
                    }
                    EntryState::Done { bytes, .. } => QueueState::Done { bytes: *bytes },
                    EntryState::Failed(reason) => QueueState::Failed { reason: reason.clone() },
                };
                QueueRow { title: entry.title.clone(), state }
            })
            .collect()
    }

    pub(super) fn queue_action(&mut self, action: QueueAction) {
        let refs: Vec<RowRef> = self.queue_refs().into_iter().map(|(r, _)| r).collect();
        match action {
            QueueAction::Cancel => self.cancel_batch(),
            QueueAction::Remove(index) => {
                if let (Some(RowRef::Batch(i)), Some(batch)) = (refs.get(index), &mut self.batch)
                    && batch.rows.get(*i).is_some_and(|e| e.state == EntryState::Queued)
                {
                    batch.rows.remove(*i);
                }
            }
            QueueAction::Show(index) => {
                let path = refs.get(index).and_then(|r| match r {
                    RowRef::Batch(i) => self.batch.as_ref().and_then(|b| b.rows.get(*i)),
                    RowRef::Finished(i) => self.photo.finished.get(*i),
                });
                if let Some(Entry { state: EntryState::Done { path, .. }, .. }) = path {
                    let path = path.clone();
                    self.reveal(&path);
                }
            }
            QueueAction::Retry(index) => {
                if let Some(RowRef::Finished(i)) = refs.get(index).copied()
                    && i < self.photo.finished.len()
                {
                    let mut entry = self.photo.finished.remove(i);
                    entry.state = EntryState::Queued;
                    match &mut self.batch {
                        Some(batch) => batch.rows.push(entry),
                        None => self.batch = Some(Batch { rows: vec![entry] }),
                    }
                }
            }
        }
    }

    /// Show a file in its folder.
    fn reveal(&mut self, path: &std::path::Path) {
        if let Err(e) = crate::reveal::reveal(path) {
            self.status = tf("Could not show the file — {e}", &[("e", &e)]);
        }
    }

    /// The subject and camera of a shot as it was saved — pose, stage and
    /// what it hid — without putting any of it back into the open scene.
    fn shot_view(&self, shot: &litor_photo::Shot) -> (Subject, crate::camera::OrbitCamera) {
        let (pose, _) = self.pose_by_parts(&shot.pose);
        let posed = litor_build::rig::pose_transforms(self.workspace.model(), &self.rig, &pose);
        let hidden: std::collections::HashSet<PartInstanceId> = shot.hidden.iter().copied().collect();
        let stage = shot.stage.clone().unwrap_or_default();
        let subject = self.subject_of(&stage, &posed, &|part| hidden.contains(&part.id));
        let mut camera = self.camera;
        camera.take_photo_camera(&shot.scene.camera);
        (subject, camera)
    }

    /// Render a shot as it was saved to a file, on the export device, with
    /// the same checks Take photo makes (`p1render.rs`).
    pub(super) fn render_shot(&self, shot: &litor_photo::Shot, path: &std::path::Path) -> Result<(), String> {
        let (subject, camera) = self.shot_view(shot);
        self.render_now(subject, &shot.scene, &camera, path).map(|_| ())
    }

    // -- shots: what is current, what is outdated --------------------------

    /// The open document's name, for file names; empty before it has one.
    pub(super) fn project_name(&self) -> String {
        self.document
            .as_ref()
            .and_then(|p| p.file_stem())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    }

    /// A fingerprint of what the model looks like: every part's shape,
    /// colour and place. Hiding a part is not in it — a shot keeps its own
    /// list of what it hides — so applying a shot does not make the others
    /// look outdated.
    ///
    /// Saved with each shot's [`litor_photo::Taken`], so it has to come out
    /// the same in the next session: parts in id order, named by designation
    /// rather than catalog index, hashed with FNV-1a rather than the standard
    /// library's hasher, which promises nothing across builds.
    fn model_digest(&mut self) -> u64 {
        let revision = self.workspace.revision();
        if let Some((at, digest)) = self.photo.digest
            && at == revision
        {
            return digest;
        }
        let mut parts: Vec<&litor_model::PartInstance> = self.workspace.model().iter().collect();
        parts.sort_unstable_by_key(|p| p.id);
        let mut hash = Fnv::default();
        for part in parts {
            hash.write(&part.id.0.to_le_bytes());
            hash.write(self.catalog.designation(part.part).as_bytes());
            hash.write(&[0]);
            hash.write(&part.color.to_le_bytes());
            for col in part.transform().cols {
                for v in col {
                    hash.write(&v.to_bits().to_le_bytes());
                }
            }
        }
        let digest = hash.0;
        self.photo.digest = Some((revision, digest));
        digest
    }

    /// The record of when shot `index`'s image was made. It lives in the
    /// shot, so it is saved with it and follows it wherever it is moved.
    fn taken(&self, index: usize) -> Option<litor_photo::Taken> {
        self.shots.get(index)?.taken
    }

    /// Shot `index`'s image was made just now, from the model as it is.
    pub(super) fn mark_taken(&mut self, index: usize) {
        if index >= self.shots.len() {
            return;
        }
        let model = self.model_digest();
        let at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        self.shots[index].taken = Some(litor_photo::Taken::new(model, self.doc_revision_saved, at));
        // The record is saved with the shot.
        self.touched();
    }

    /// Whether shot `index`'s saved image is of an older model.
    fn is_outdated(&mut self, index: usize) -> bool {
        let digest = self.model_digest();
        self.shots.get(index).is_some_and(|s| s.is_outdated(digest))
    }

    /// Before the docks draw: line the records up with the shots, follow a
    /// new shot, draw one missing thumbnail, and tell the docks what they
    /// cannot see for themselves.
    pub(super) fn photo_sync(&mut self, ctx: &egui::Context) {
        let n = self.shots.len();
        if n == self.photo.seen_shots + 1 {
            // A shot was just kept: it is the one being worked on.
            self.photo_draft.current = Some(n - 1);
        }
        self.photo.seen_shots = n;
        self.photo_draft.current = self.photo_draft.current.filter(|i| *i < n);
        if self.photo_draft.renaming.is_some_and(|i| i >= n) {
            self.photo_draft.renaming = None;
        }

        // Keyed on what the model looks like, not its revision: hiding a part
        // in BUILD must not redraw every thumbnail.
        let model = self.model_digest();
        let keys: Vec<u64> = self.shots.iter().map(|s| thumb_key(model, s)).collect();
        self.photo.thumbs.retain(|k, _| keys.contains(k));
        if let Some(index) = keys.iter().position(|k| !self.photo.thumbs.contains_key(k)) {
            let shot = self.shots[index].clone();
            let (subject, camera) = self.shot_view(&shot);
            let size = (112, 64);
            if let Ok(pixels) = crate::ui::photo::render_photo(
                &self.device,
                &self.queue,
                &self.catalog,
                &subject,
                &shot.scene,
                &camera,
                size,
                self.env_image.as_ref(),
            ) {
                let image = egui::ColorImage::from_rgba_unmultiplied([size.0 as usize, size.1 as usize], &pixels);
                let texture = ctx.load_texture(format!("litor.shot.{index}"), image, egui::TextureOptions::LINEAR);
                self.photo.thumbs.insert(keys[index], texture);
            } else {
                // Nothing to photograph: an empty model. Do not try every frame.
                let blank = egui::ColorImage::new([1, 1], vec![theme::slot()]);
                self.photo.thumbs.insert(keys[index], ctx.load_texture("litor.shot.blank", blank, egui::TextureOptions::LINEAR));
            }
            ctx.request_repaint();
        }

        let shots: Vec<ShotInfo> = (0..n)
            .map(|i| ShotInfo { thumb: self.photo.thumbs.get(&keys[i]).map(|t| t.id()), outdated: self.is_outdated(i) })
            .collect();
        let instance_colours = self
            .stage
            .instances
            .iter()
            .map(|inst| inst.color.map(|c| self.catalog.color_name(c).to_owned()))
            .collect();
        self.photo_draft.info = Info {
            shots,
            project: self.project_name(),
            date: today(),
            model_centre: self.model_bounds.map(|(min, max)| ((min + max) * 0.5).to_array()),
            instance_colours,
            revision: (self.doc_revision_saved > 0).then_some(self.doc_revision_saved),
        };
    }

    /// Keep the shot-side records in step with a shot action about to run.
    pub(super) fn before_shot_action(&mut self, action: ShotAction) {
        let len = self.shots.len();
        match action {
            ShotAction::Duplicate(i) | ShotAction::Variant(i) if i < len => {
                self.photo.seen_shots += 1;
                if let Some(c) = self.photo_draft.current
                    && c > i
                {
                    self.photo_draft.current = Some(c + 1);
                }
            }
            ShotAction::Delete(i) if i < len => {
                self.photo.seen_shots = self.photo.seen_shots.saturating_sub(1);
                self.photo_draft.current = match self.photo_draft.current {
                    Some(c) if c == i => None,
                    Some(c) if c > i => Some(c - 1),
                    other => other,
                };
            }
            _ => {}
        }
    }

    /// And after it: what is current now, and records that follow the shot.
    pub(super) fn after_shot_action(&mut self, action: ShotAction) {
        match action {
            ShotAction::Apply(i) => self.photo_draft.current = Some(i),
            ShotAction::Variant(i) => self.photo_draft.current = Some(i + 1),
            ShotAction::Capture => {
                self.photo_draft.current = self.shots.len().checked_sub(1);
                self.photo.seen_shots = self.shots.len();
            }
            _ => {}
        }
    }

    /// Move a shot to the gap before `to`.
    pub(super) fn move_shot(&mut self, from: usize, to: usize) {
        let len = self.shots.len();
        if from >= len || to > len {
            return;
        }
        let dest = crate::ui::photo::moved_to(from, to);
        let shot = self.shots.remove(from);
        self.shots.insert(dest, shot);
        // The current shot follows itself, wherever it now is.
        self.photo_draft.current = self.photo_draft.current.map(|c| {
            if c == from {
                dest
            } else if from < c && c <= dest {
                c - 1
            } else if dest <= c && c < from {
                c + 1
            } else {
                c
            }
        });
        self.photo_draft.batch.clear();
        self.touched();
    }

    /// Write the picture as it stands into the current shot, keeping its name.
    pub(super) fn update_shot(&mut self) {
        let Some(index) = self.photo_draft.current.filter(|i| *i < self.shots.len()) else { return };
        let name = self.shots[index].name.clone();
        // The image on disk is still the one it was: its record stays.
        let taken = self.shots[index].taken;
        self.shots[index] = self.current_shot(name.clone());
        self.shots[index].taken = taken;
        self.touched();
        self.status = tf("Updated {name}.", &[("name", &name)]);
    }

    /// Take photo: the view as it stands, saved under the Output tab's name
    /// and folder. Taken for the current shot, if there is one.
    pub(super) fn take_shot_photo(&mut self) {
        // One render at a time, and one that fits: refused before asking
        // where it goes.
        if let Err(refused) = self.can_take_photo() {
            self.export_status = refused;
            return;
        }
        let dir = self.settings.photo.resolved_directory();
        if let Err(e) = std::fs::create_dir_all(&dir) {
            self.export_status = tf("Cannot write to {path} — {e}", &[("path", &dir.display()), ("e", &e)]);
            return;
        }
        let current = self.photo_draft.current.filter(|i| *i < self.shots.len());
        let (shot, index) = match current {
            Some(i) => (self.shots[i].name.clone(), i + 1),
            None => ("photo".to_owned(), 1),
        };
        let project = self.project_name();
        let project = if project.is_empty() { "litor".to_owned() } else { project };
        let (width, height) = self.scene.export_resolution();
        let date = today();
        let name = litor_photo::batch::file_name(
            &self.settings.photo.filename_template,
            &litor_photo::batch::NameParts { project: &project, shot: &shot, index, width, height, date: &date, preset: "" },
            self.scene.export_format.extension(),
        );
        let path = if self.settings.photo.ask_where {
            let picked = rfd::FileDialog::new()
                .add_filter(t("Image"), &["png", "webp"])
                .set_directory(&dir)
                .set_file_name(&name)
                .set_title(t("Save photograph"))
                .save_file();
            match picked {
                Some(path) => path,
                None => return,
            }
        } else {
            dir.join(&name)
        };
        // The whole stage, each instance posed as it is set: the same
        // instances the viewport draws.
        // On a worker, with Cancel; the shot is marked taken when it lands.
        let subject = self.photo_instances(&self.stage);
        let (scene, camera) = (self.scene, self.camera);
        self.start_photo_render(subject, &scene, &camera, &path, current);
    }

    /// Choose where photographs go.
    pub(super) fn pick_photo_folder(&mut self) {
        let start = self.settings.photo.resolved_directory();
        if let Some(folder) = rfd::FileDialog::new().set_directory(&start).set_title(t("Save photographs to")).pick_folder() {
            self.settings.photo.directory = folder.to_string_lossy().into_owned();
        }
    }

    /// The banner's answer.
    fn outdated_action(&mut self, index: usize, action: OutdatedAction) {
        match action {
            OutdatedAction::Keep => {
                if let Some(taken) = self.shots.get_mut(index).and_then(|s| s.taken.as_mut()) {
                    taken.kept = true;
                    self.touched();
                }
            }
            OutdatedAction::Rerender => {
                self.start_batch(vec![index]);
                self.shell.show(super::Tab::Photo, super::shell::BottomTab::RenderQueue);
                self.shell.set_open(super::Tab::Photo, true);
            }
        }
    }

    /// Over the camera view: the notes around the frame, and the banner when
    /// the current shot's image is of an older model.
    pub(super) fn photo_overlay(&mut self, ui: &mut egui::Ui, frame: egui::Rect) {
        let current = self.photo_draft.current.filter(|i| *i < self.shots.len());
        let name = current.map(|i| self.shots[i].name.clone());
        crate::ui::photo::paint_frame_notes(ui.painter(), frame, name.as_deref(), &self.scene);

        let Some(index) = current else { return };
        if !self.is_outdated(index) {
            return;
        }
        let Some(taken) = self.taken(index).filter(|t| !t.kept) else { return };
        let now = (self.doc_revision_saved > 0).then_some(self.doc_revision_saved);
        let then = (taken.revision > 0).then_some(taken.revision);
        let title = crate::ui::photo::outdated_title(name.as_deref().unwrap_or_default(), then, now);
        let mut picked = None;
        // Just above the frame's name line, never higher than the option bar.
        let top = (frame.top() - theme::space::XL - 64.0).max(ui.max_rect().top() + 56.0);
        egui::Area::new(egui::Id::unique("litor.photo.outdated"))
            .order(egui::Order::Middle)
            .pivot(egui::Align2::CENTER_TOP)
            .fixed_pos(egui::pos2(frame.center().x, top))
            .show(ui.ctx(), |ui| {
                ui.set_max_width(frame.width().max(360.0));
                picked = crate::ui::photo::outdated_banner(ui, &title);
            });
        if let Some(action) = picked {
            self.outdated_action(index, action);
        }
    }
}

/// The thumbnail cache's key: the shot and the model it was drawn from.
fn thumb_key(model: u64, shot: &litor_photo::Shot) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    model.hash(&mut hasher);
    // Not when it was rendered, nor whether it is the hero: neither changes
    // anything in the picture.
    format!("{:?}", litor_photo::Shot { taken: None, hero: false, ..shot.clone() }).hash(&mut hasher);
    hasher.finish()
}

/// FNV-1a, 64 bits: a hash that is the same on every build, for numbers
/// that are saved.
struct Fnv(u64);

impl Default for Fnv {
    fn default() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }
}

impl Fnv {
    fn write(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.0 ^= u64::from(*b);
            self.0 = self.0.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
}

/// How many finished renders the queue keeps showing.
const FINISHED_KEPT: usize = 50;

/// A batch render in progress.
#[derive(Debug)]
pub struct Batch {
    rows: Vec<Entry>,
}

/// One render in the queue.
#[derive(Debug, Clone)]
pub struct Entry {
    job: litor_photo::batch::Job,
    title: String,
    /// The folder the job's path is under.
    dir: std::path::PathBuf,
    state: EntryState,
}

#[derive(Debug, Clone, PartialEq)]
enum EntryState {
    Queued,
    Done { bytes: u64, path: std::path::PathBuf },
    Failed(String),
}

/// Which list a queue row is in.
#[derive(Debug, Clone, Copy)]
enum RowRef {
    Batch(usize),
    Finished(usize),
}

/// What PHOTO keeps beside the shots, in the app rather than the document:
/// it is about images on this Mac, not about the model.
#[derive(Default)]
pub struct PhotoState {
    /// How many shots there were last frame, to notice one being kept.
    seen_shots: usize,
    /// Shot thumbnails, by [`thumb_key`].
    thumbs: HashMap<u64, egui::TextureHandle>,
    /// The model's digest, and the workspace revision it was taken at.
    digest: Option<(u64, u64)>,
    /// Renders that finished or failed, oldest first.
    finished: Vec<Entry>,
    /// The applied shot's visibility and pose.
    look: Look,
}

/// What an applied shot shows in PHOTO in place of the model's own
/// visibility and pose.
///
/// **A shot is a render setup, not an edit.** Applying one used to write its
/// hidden parts into the model and its angles into the pose, so BUILD came
/// back with parts missing and POSE with an arm raised that nobody raised
/// there. Each half is kept with what it stands in for, and holds only while
/// that is unchanged: hide a part in BUILD, or turn a joint in POSE, and
/// PHOTO shows what was just done rather than the shot's older picture.
#[derive(Debug, Default)]
struct Look {
    /// The shot's hidden parts, and the model's own hidden parts then.
    hidden: Option<(HashSet<PartInstanceId>, Vec<PartInstanceId>)>,
    /// The shot's angles, and the pose then.
    pose: Option<(Vec<((PartInstanceId, PartInstanceId), [f32; 3])>, litor_build::rig::Pose)>,
}

/// Today as `YYYYMMDD`, from the Unix clock, in UTC.
pub(super) fn today() -> String {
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
pub(super) mod tests {
    #[test]
    fn the_saved_model_hash_is_fnv_and_the_same_every_build() {
        // The published FNV-1a test vectors: a digest saved today must read
        // the same in a build next year.
        let of = |bytes: &[u8]| {
            let mut h = super::Fnv::default();
            h.write(bytes);
            h.0
        };
        assert_eq!(of(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(of(b"a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(of(b"foobar"), 0x8594_4171_f739_67e8);
    }

    #[test]
    fn today_is_eight_digits() {
        let t = super::today();
        assert_eq!(t.len(), 8);
        assert!(t.starts_with("20"), "{t}");
    }

    // -- against the real library, on a GPU -----------------------------------

    use std::collections::HashMap;

    use super::super::{LitorApp, Tab};
    use crate::ui::photo::{ShotAction, Subject};

    /// The app over a device with no surface, with the real part library
    /// read in — or `None` where there is no GPU or no library.
    pub(in crate::app) fn app() -> Option<LitorApp> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).ok()?;
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).ok()?;
        let format = wgpu::TextureFormat::Rgba8UnormSrgb;
        let renderer = egui_wgpu::Renderer::new(&device, format, egui_wgpu::RendererOptions::default());
        let state = egui_wgpu::RenderState {
            available_adapters: vec![adapter.clone()],
            adapter,
            instance,
            device,
            queue,
            target_format: format,
            renderer: std::sync::Arc::new(egui::mutex::RwLock::new(renderer)),
        };
        let mut app = LitorApp::with_render_state(&state);
        let started = std::time::Instant::now();
        while !app.take_catalog() {
            if started.elapsed().as_secs() > 120 {
                return None;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        if !app.catalog.has_ldraw() {
            litor_parts::skip::no_library();
            return None;
        }
        Some(app)
    }

    fn parts(subject: &Subject) -> usize {
        subject.0.values().map(Vec::len).sum()
    }

    /// Every transform drawn, as bits, in one order.
    fn transforms(subject: &Subject) -> Vec<[u32; 16]> {
        let mut all: Vec<[u32; 16]> =
            subject.0.values().flatten().map(|i| i.transform.map(f32::to_bits)).collect();
        all.sort_unstable();
        all
    }

    #[test]
    fn applying_a_shot_leaves_build_and_pose_as_they_were() {
        let Some(mut app) = app() else {
            eprintln!("no GPU or no LDraw library here — skipping");
            return;
        };
        // The sample, without `load_demo`: that marks it saved, and saving
        // clears this Mac's recovery copy.
        let sample = litor_build::demo::sample(&app.catalog);
        // The parts the file carries itself are only in the catalog it comes back with.
        if let Some(larger) = sample.catalog {
            app.catalog = std::sync::Arc::new(larger);
        }
        app.workspace = sample.workspace;
        app.rebuild_rig_quietly();
        let Some(joint) = app.rig.joints.iter().find(|j| !app.rig.moved_by(j.id).is_empty()).copied() else {
            eprintln!("the sample has no joint — skipping");
            return;
        };
        let moved = app.rig.moved_by(joint.id);
        let left_out: Vec<_> =
            app.workspace.model().iter().map(|i| i.id).filter(|id| !moved.contains(id)).take(2).collect();
        let mut shot = app.current_shot("Hero".into());
        shot.hidden = left_out.clone();
        shot.pose = vec![(joint.parts, [0.5, 0.5, 0.5])];
        app.shots.push(shot.clone());
        let revision = app.workspace.revision();

        app.tab = Tab::Photo;
        app.shot_action(ShotAction::Apply(0));
        app.tab = Tab::Build;

        // BUILD and POSE: nothing hidden, nothing turned, nothing to undo.
        assert!(app.workspace.model().iter().all(|i| !i.hidden), "the shot hid parts in the model");
        assert!(app.pose.is_empty(), "the shot turned a joint in the pose");
        assert!(app.posed.is_empty());
        assert_eq!(app.workspace.revision(), revision, "applying a shot edited the model");
        assert!(!app.undo_log.can_undo(&app.workspace), "applying a shot is not an edit");

        // PHOTO still shows the shot: two parts fewer, and the joint turned.
        let all = app.workspace.model().len();
        let shown = app.photo_instances(&app.stage);
        assert_eq!(parts(&shown), all - 2);
        let unposed = app.subject_of(&app.stage, &HashMap::new(), &|p| left_out.contains(&p.id));
        assert_ne!(transforms(&shown), transforms(&unposed), "the shot's pose is not shown");
        // And a shot taken now is the one applied.
        let again = app.current_shot("Hero".into());
        assert_eq!((again.hidden, again.pose), (shot.clone().sorted().hidden, shot.clone().sorted().pose));

        // Rendering the shot, as a batch or Add to LEFA does, leaves them out
        // too, and writes a picture.
        let (rendered, _) = app.shot_view(&shot);
        assert_eq!(transforms(&rendered), transforms(&shown));
        let path = std::env::temp_dir().join(format!("litor-shot-{}.png", std::process::id()));
        app.render_shot(&shot, &path).expect("the shot renders");
        assert!(std::fs::metadata(&path).is_ok_and(|m| m.len() > 0));
        let _ = std::fs::remove_file(&path);

        // Hiding a part in BUILD is newer than the shot: PHOTO shows it.
        let third = app.workspace.model().iter().map(|i| i.id).find(|id| !left_out.contains(id)).unwrap();
        app.workspace.set_hidden(&[third], true);
        assert_eq!(parts(&app.photo_instances(&app.stage)), all - 1);
    }

    /// What a shot's picture is framed by: where the eye is, what it looks
    /// at, the field of view, the frame's shape — and the matrix they make,
    /// as the render builds it. All as bits.
    fn framing(app: &LitorApp, shot: &litor_photo::Shot) -> ([u32; 3], [u32; 3], u32, (u32, u32), [u32; 16]) {
        let (_, mut camera) = app.shot_view(shot);
        camera.fov_y = shot.scene.lens.vertical_fov();
        let matrix = camera.view_projection(shot.scene.aspect.ratio()).to_cols_array().map(f32::to_bits);
        (
            camera.eye().to_array().map(f32::to_bits),
            camera.target.to_array().map(f32::to_bits),
            camera.fov_y.to_bits(),
            shot.scene.aspect.pair(),
            matrix,
        )
    }

    #[test]
    fn shots_come_back_from_the_file_framed_as_they_were_with_their_hero() {
        let Some(mut app) = app() else {
            eprintln!("no GPU or no LDraw library here — skipping");
            return;
        };
        // The sample, without `load_demo`, which marks it saved and so
        // clears this Mac's recovery copy; for the same reason the file is
        // written and read here rather than through Save and Open.
        let sample = litor_build::demo::sample(&app.catalog);
        if let Some(larger) = sample.catalog {
            app.catalog = std::sync::Arc::new(larger);
        }
        app.workspace = sample.workspace;
        app.rebuild_rig_quietly();
        app.tab = Tab::Photo;

        // Three framings: orbited, a long lens on a tall frame, and a plan
        // from above in parallel projection.
        let views = [
            (litor_photo::Camera { target: [10.25, 40.5, -3.0], yaw: -0.73, pitch: 0.41, distance: 615.5, ..Default::default() }, 35.0, litor_photo::AspectRatio::Landscape169),
            (litor_photo::Camera { target: [0.0, 96.125, 12.0], yaw: 2.2, pitch: 0.05, distance: 1203.25, ..Default::default() }, 135.0, litor_photo::AspectRatio::Portrait45),
            (
                litor_photo::Camera { target: [1.0, 2.0, 3.0], yaw: 0.0, pitch: 1.45, distance: 900.0, projection: litor_photo::Projection::Orthographic },
                50.0,
                litor_photo::AspectRatio::Cinema219,
            ),
        ];
        for (i, (camera, lens, aspect)) in views.into_iter().enumerate() {
            app.scene.camera = camera;
            app.scene.lens = litor_photo::Lens::new(lens);
            app.scene.aspect = aspect;
            app.camera.take_photo_camera(&camera);
            app.camera_written = camera;
            app.photo_draft.shot_name = format!("View {i}");
            app.shot_action(ShotAction::Capture);
        }
        app.shot_action(ShotAction::Hero(1));
        app.shot_action(ShotAction::Hero(2));
        assert_eq!(litor_photo::hero_of(&app.shots), Some(2), "the second mark moved the hero");
        let before: Vec<_> = app.shots.iter().map(|s| framing(&app, s)).collect();
        assert!(before.windows(2).all(|w| w[0] != w[1]), "three different framings");

        let json = app.document_json_named("framing");
        let (loaded, _) = litor_build::project::from_json_in(&json, &app.catalog).expect("reopens");
        // As `apply_loaded` takes them.
        let shots: Vec<litor_photo::Shot> = loaded.shots.into_iter().filter_map(|v| serde_json::from_value(v).ok()).collect();
        assert_eq!(shots.len(), 3);
        for (i, shot) in shots.iter().enumerate() {
            assert_eq!(framing(&app, shot), before[i], "{} is framed differently after reopening", shot.name);
            assert_eq!(shot.scene, app.shots[i].scene, "{}", shot.name);
        }
        assert_eq!(litor_photo::hero_of(&shots), Some(2), "the hero mark survives");
        assert_eq!(shots.iter().filter(|s| s.hero).count(), 1);
    }
}
