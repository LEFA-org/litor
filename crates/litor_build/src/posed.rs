//! The model as a pose makes it look, without changing the build.
//!
//! A [`crate::rig::Pose`] is a way of *looking* at a model, not a change to it
//! (see [`crate::rig::Pose`]'s own note), so the posed geometry has never
//! reached anything but the viewport: ANALYZE weighed the parts where the file
//! put them and a photograph came out unposed. Bending an arm out over the
//! edge of the base moved nothing in the balance panel and nothing in the
//! exported picture, and the only way to make either agree with the screen was
//! `Bake`, which writes the pose into the model and cannot be undone by
//! clearing one number.
//!
//! What was missing is small: **a posed part is a part with a free placement**,
//! and [`litor_model::Placement::Free`] already measures, boxes and draws
//! correctly. So a posed model is an ordinary [`Model`], and everything that
//! reads a model works on it unchanged.

use std::collections::{HashMap, HashSet};

use litor_model::{Model, PartInstanceId, Placement, StepId, Transform};
use litor_parts::Catalog;

use crate::occupancy::Occupancy;

/// The model with a pose applied: every part the pose moved carries the
/// transform the pose gave it.
///
/// Parts the pose did not move keep their placement exactly — a grid part
/// stays on the grid, so a model with one arm raised is still mostly lattice
/// and still gets a real balance verdict. See [`View::moved`].
pub fn posed_model(model: &Model, posed: &HashMap<PartInstanceId, Transform>) -> Model {
    if posed.is_empty() {
        return model.clone();
    }
    let mut out = model.clone();
    for (id, transform) in posed {
        if let Some(inst) = out.get_mut(*id) {
            inst.placement = Placement::Free(*transform);
        }
    }
    out
}

/// A posed model and what is needed to measure it.
///
/// Held by the caller rather than by the workspace, and that is the point.
/// Folding the pose into [`crate::Workspace`] would change nothing at any call
/// site — which is exactly why it is tempting — but it would also re-rig a
/// posed model, so the segments a builder is dragging would change under them,
/// and it would snap new parts against geometry that exists only while a
/// slider is held. **The pose is a view; the workspace is the build.**
#[derive(Debug, Clone)]
pub struct View {
    pub model: Model,
    pub occ: Occupancy,
    /// Parts that are off the lattice because a **joint was turned**, not
    /// because the file was drawn that way.
    ///
    /// Analysis has to tell the two apart. [`crate::analyze`] refuses a
    /// balance verdict on a model that is mostly free placements, because a
    /// support polygon built from imported boxes is a number rather than a
    /// fact — and without this set, posing a model would turn every moved part
    /// into an "imported" one and silence a verdict that was true a moment
    /// ago.
    pub moved: HashSet<PartInstanceId>,
}

impl View {
    /// The model as it stands, posed, at the end of a step.
    ///
    /// `through_step` is the step being reviewed, if one is. It composes with
    /// the pose rather than competing with it: photographing step 8 of a posed
    /// model is a picture somebody wants.
    pub fn of(
        catalog: &Catalog,
        model: &Model,
        posed: &HashMap<PartInstanceId, Transform>,
        through_step: Option<StepId>,
    ) -> Self {
        let moved = posed.keys().copied().collect();
        Self::of_posed(catalog, &posed_model(model, posed), moved, through_step)
    }

    /// The same, from a model the pose has **already** been applied to.
    ///
    /// The viewport needs that model anyway, and building it twice — once to
    /// draw and once to measure — is how the two come to disagree. So the
    /// caller makes it once with [`posed_model`] and hands it here.
    pub fn of_posed(
        catalog: &Catalog,
        full: &Model,
        moved: HashSet<PartInstanceId>,
        through_step: Option<StepId>,
    ) -> Self {
        let model = match through_step.and_then(|s| full.step_index(s)) {
            Some(index) => {
                let mut subset = Model::new();
                for inst in full.parts_through(index) {
                    subset.insert(inst.clone());
                }
                // The parts weigh what they weigh in the whole model.
                subset.set_weight_overrides(full.weight_overrides().clone());
                subset
            }
            None => full.clone(),
        };
        let mut occ = Occupancy::new();
        for inst in model.iter() {
            occ.insert(inst, catalog.size(inst.part).extent());
        }
        // A part the step filter dropped is not in this view at all, so it is
        // not one of the parts this view calls moved.
        let moved = moved.into_iter().filter(|id| model.get(*id).is_some()).collect();
        Self { model, occ, moved }
    }

    /// An unposed view — the model as the file has it.
    pub fn of_model(catalog: &Catalog, model: &Model, through_step: Option<StepId>) -> Self {
        Self::of(catalog, model, &HashMap::new(), through_step)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use litor_model::{Orientation, PartId, PartInstance, Pos, StepId};

    fn brick(id: u64, x: i32) -> PartInstance {
        PartInstance::on_grid(
            PartInstanceId(id),
            PartId(0),
            4,
            Pos::from_cells(x, 0, 0),
            Orientation::IDENTITY,
            StepId::FIRST,
        )
    }

    fn model_of(n: u64) -> Model {
        let mut m = Model::new();
        for i in 0..n {
            m.insert(brick(i, i as i32 * 2));
        }
        m
    }

    #[test]
    fn an_empty_pose_leaves_the_model_alone() {
        let m = model_of(3);
        let posed = posed_model(&m, &HashMap::new());
        assert_eq!(posed.len(), 3);
        assert!(posed.iter().all(|i| !i.placement.is_free()));
    }

    #[test]
    fn a_posed_part_carries_a_free_placement_and_the_rest_do_not() {
        // The half of the rule that matters: posing one arm must not turn the
        // whole model into "imported, off the lattice".
        let m = model_of(3);
        let mut posed = HashMap::new();
        posed.insert(PartInstanceId(1), Transform::from_grid(Pos::from_cells(0, 3, 0), Orientation::IDENTITY));
        let out = posed_model(&m, &posed);
        assert!(out.get(PartInstanceId(1)).expect("still there").placement.is_free());
        assert!(!out.get(PartInstanceId(0)).expect("still there").placement.is_free());
        assert!(!out.get(PartInstanceId(2)).expect("still there").placement.is_free());
    }

    #[test]
    fn a_pose_naming_a_part_that_is_gone_is_ignored() {
        let m = model_of(1);
        let mut posed = HashMap::new();
        posed.insert(PartInstanceId(99), Transform::from_grid(Pos::from_cells(0, 3, 0), Orientation::IDENTITY));
        assert_eq!(posed_model(&m, &posed).len(), 1);
    }
}
