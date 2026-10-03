//! PHOTO: the stage, the camera lock and shot variants — the app side of
//! `litor_photo::stage`.

use std::collections::HashMap;

use glam::Vec3;
use litor_model::{PartId, PartInstanceId};
use litor_photo::stage::Stage;

use super::{LitorApp, StepView};
use crate::ui::photo::{StageAction, Subject};

impl LitorApp {
    /// Everything on the stage, posed and coloured per instance, grouped by
    /// part for the renderer. One model's geometry, drawn once per instance.
    pub(super) fn photo_instances(&self, stage: &Stage) -> Subject {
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
            let posed = named.as_ref().unwrap_or(&self.posed);
            let place = inst.transform(pivot);
            for part in model.iter() {
                if part.hidden || !inst.shows(part.id) {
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
                    litor_render::Instance::new(world.to_cols_array(), colour.linear(), 0)
                        .with_material(litor_render::material_of(colour.material)),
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
            }
            StageAction::Remove(index) => {
                if self.stage.instances.len() > 1 && index < self.stage.instances.len() {
                    self.stage.instances.remove(index);
                    self.photo_draft.stage_selected = 0;
                }
            }
            StageAction::Layout(layout) => {
                self.stage.layout(layout, model_size);
                self.status = format!("{} layout.", layout.label());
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
}
