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

/// The parts that run into each other in a pose, and how much was looked at
/// again to find out.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PosedCollisions {
    pub collisions: Vec<crate::Collision>,
    /// Pairs whose two parts the pose moved apart from each other, and were
    /// checked face by face again.
    pub tested: usize,
    /// Collisions as built that the pose left as they were: both parts held
    /// still, or both carried by the same turn.
    pub kept: usize,
}

/// Collisions in a pose, worked out from the ones as built.
///
/// **Only what the pose changed is checked again.** Two parts a pose leaves
/// in the same place relative to each other — both still, or both on the arm
/// it raised — meet exactly as they did as built, so that answer is kept;
/// only pairs the pose moves *against each other* are boxed and tested face
/// by face ([`crate::surface`]), the same test the model as built is held to.
/// What counts as joined is asked of the pose too: a pin pulled out of its
/// hole by a turn is not a connection any more, and nothing exempts it.
///
/// `built` is the model as built and `assembled` its collisions, both for
/// the revision the view was made from. `exempt` is what the caller exempts
/// as built — the rig's joints. `shapes` is kept between calls.
pub fn collisions(
    catalog: &Catalog,
    built: &Model,
    view: &View,
    assembled: &[crate::Collision],
    exempt: &HashSet<(PartInstanceId, PartInstanceId)>,
    shapes: &mut crate::inspect::Shapes,
) -> PosedCollisions {
    // How each moved part moved: posed × built⁻¹. A part the pose left alone
    // moved by nothing.
    let delta: HashMap<PartInstanceId, glam::Mat4> = view
        .moved
        .iter()
        .filter_map(|id| {
            let (was, now) = (built.get(*id)?, view.model.get(*id)?);
            let m = |t: Transform| glam::Mat4::from_cols_array(&t.to_mat4());
            Some((*id, m(now.transform()) * m(was.transform()).inverse()))
        })
        .collect();
    let together = |a: PartInstanceId, b: PartInstanceId| {
        let (da, db) = (delta.get(&a).copied().unwrap_or(glam::Mat4::IDENTITY), delta.get(&b).copied().unwrap_or(glam::Mat4::IDENTITY));
        da.abs_diff_eq(db, 1e-3)
    };
    let present = |id: PartInstanceId| view.model.get(id).is_some();
    let flex = built.flex_index();

    let mut out = PosedCollisions::default();
    for c in assembled {
        if present(c.parts.0) && present(c.parts.1) && together(c.parts.0, c.parts.1) {
            out.collisions.push(c.clone());
            out.kept += 1;
        }
    }
    if delta.is_empty() {
        return out;
    }

    // Joined in the pose, by the same matching as built.
    let joined: HashSet<(PartInstanceId, PartInstanceId)> = crate::connect::relations(&crate::connect::mates(
        &crate::connect::index_of(&view.model, catalog),
    ))
    .into_iter()
    .filter(|r| r.state == crate::connect::RelationState::Confirmed)
    .map(|r| r.parts)
    .collect();

    let mut moved: Vec<PartInstanceId> = delta.keys().copied().collect();
    moved.sort_unstable();
    let mut seen: HashSet<(PartInstanceId, PartInstanceId)> = HashSet::new();
    for id in moved {
        let Some(inst) = view.model.get(id) else { continue };
        for (other, depth) in view.occ.overlapping(inst, catalog.size(inst.part).extent()) {
            let pair = crate::rig::pair(id, other);
            if together(pair.0, pair.1)
                || !seen.insert(pair)
                || exempt.contains(&pair)
                || joined.contains(&pair)
                || flex.exempts(pair.0, pair.1)
            {
                continue;
            }
            let Some(other_inst) = view.model.get(other) else { continue };
            out.tested += 1;
            let sa = crate::inspect::shape(shapes, catalog, inst.part);
            let sb = crate::inspect::shape(shapes, catalog, other_inst.part);
            if crate::inspect::bodies_meet(&sa, inst, &sb, other_inst) {
                out.collisions.push(crate::inspect::collision(pair, depth));
            }
        }
    }
    out.collisions.sort_by_key(|c| c.parts);
    out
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
