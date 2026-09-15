//! BUILD workspace: placement, collision, undoable edits, analysis.
//!
//! [`Workspace`] owns the [`Model`] (the single source of truth of v0.2 §9.1)
//! and keeps the occupancy index in step with it. Nothing here touches the GPU
//! — the renderer is a leaf that receives instance data (v0.2 §15).

pub mod analyze;
pub mod connect;
pub mod demo;
pub mod rig;
pub mod edit;
pub mod import;
pub mod occupancy;
pub mod pick;
pub mod project;

pub use analyze::{Analysis, Balance, Connection, PartMetrics};
pub use edit::{Edit, History};
pub use occupancy::Occupancy;
pub use pick::{Hit, Placement, Ray, camera_ray, resolve_placement};

use litor_model::{
    Extent, Model, Orientation, PartId, PartInstance, PartInstanceId, Pos, StepId,
};
use litor_parts::Catalog;

impl PartMetrics for Catalog {
    fn extent(&self, part: PartId) -> Extent {
        Catalog::size(self, part).extent()
    }
    fn weight_g(&self, part: PartId) -> f32 {
        self.part(part).weight_g
    }
    fn has_top_studs(&self, part: PartId) -> bool {
        self.part(part).has_top_studs
    }
}

/// A placement the connection engine proposed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SnapPlacement {
    pub pos: Pos,
    pub orient: Orientation,
    /// `false` when the part would intersect something already placed.
    pub valid: bool,
    /// How many connectors seat at once — eight for a brick landing square.
    pub joints: usize,
    /// What the joint can still do: a pin turns, an axle slides.
    pub freedom: litor_snap::Freedom,
}

/// Why a placement was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BuildError {
    /// The footprint intersects these parts.
    Collision(Vec<PartInstanceId>),
    /// No such instance.
    NotFound(PartInstanceId),
}

impl std::fmt::Display for BuildError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Collision(ids) => write!(f, "blocked by {} part(s)", ids.len()),
            Self::NotFound(id) => write!(f, "no part with id {}", id.0),
        }
    }
}

impl std::error::Error for BuildError {}

pub struct Workspace {
    model: Model,
    occ: Occupancy,
    /// Every connector in the model, in world space, for the snap engine.
    sockets: litor_snap::Index,
    /// Whether a part may be placed where something already is.
    ///
    /// Real bricks cannot overlap, and refusing is the right default. A model
    /// in progress is not a real model, though, and a builder who wants the
    /// room should be able to have it — so this is a setting rather than a law.
    allow_overlap: bool,
    history: History,
    /// Bumped on every mutation so the renderer knows when to re-upload.
    revision: u64,
}

impl Default for Workspace {
    fn default() -> Self {
        Self::new()
    }
}

impl Workspace {
    pub fn new() -> Self {
        Self {
            model: Model::new(),
            occ: Occupancy::new(),
            sockets: litor_snap::Index::new(),
            history: History::new(),
            revision: 0,
            allow_overlap: false,
        }
    }

    pub fn model(&self) -> &Model {
        &self.model
    }

    pub fn occupancy(&self) -> &Occupancy {
        &self.occ
    }

    /// The model's connectors, in world space.
    pub fn sockets(&self) -> &litor_snap::Index {
        &self.sockets
    }

    pub fn set_allow_overlap(&mut self, allow: bool) {
        self.allow_overlap = allow;
    }

    /// What a placement would run into, without attempting it.
    pub fn blockers(
        &self,
        catalog: &Catalog,
        part: PartId,
        pos: Pos,
        orient: Orientation,
    ) -> Vec<PartInstanceId> {
        let probe =
            PartInstance::on_grid(PartInstanceId(u64::MAX), part, 0, pos, orient, StepId::FIRST);
        self.occ.blockers(&probe, catalog.size(part).extent())
    }

    /// Where a part would go if it were snapped onto what is already there.
    ///
    /// This is the connection engine's answer rather than the grid's: it seats
    /// connectors against connectors, so it can put a pin in a hole or a brick
    /// on a bracket, neither of which the grid can express. `None` means
    /// nothing in reach would take the part — the caller falls back to
    /// [`resolve_placement`], which drops it on the nearest surface.
    pub fn resolve_snap(
        &self,
        catalog: &Catalog,
        ray: &pick::Ray,
        part: PartId,
        allow: litor_snap::Allowed,
    ) -> Option<SnapPlacement> {
        let extent_of = |p| catalog.size(p).extent();
        let cursor = match pick::pick(&self.model, extent_of, ray) {
            Some(hit) => ray.origin + ray.dir * hit.t,
            None => pick::ground_hit(ray)?,
        };

        let local = connect::PartConnectors::connectors(catalog, part);
        let params = litor_snap::Params { allow, ..Default::default() };
        let snap = litor_snap::solve(&local, &self.sockets, cursor, params)?;

        // Connectors sit on the lattice, so a seated placement is a whole
        // number of LDU; rounding here turns float arithmetic back into the
        // exact position the model stores.
        let pos = Pos::new(
            snap.translation.x.round() as i32,
            snap.translation.y.round() as i32,
            snap.translation.z.round() as i32,
        );
        let probe = PartInstance::on_grid(
            PartInstanceId(u64::MAX),
            part,
            0,
            pos,
            snap.orientation,
            StepId::FIRST,
        );
        Some(SnapPlacement {
            pos,
            orient: snap.orientation,
            valid: self.occ.is_free_for(&probe, extent_of(part)),
            joints: snap.joints,
            freedom: snap.freedom,
        })
    }

    pub fn history(&self) -> &History {
        &self.history
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Write a pose into the parts.
    ///
    /// Posing is non-destructive until this is called; after it, the model
    /// *is* the posed model — which is what makes a pose exportable, savable
    /// and analysable. Every posed part becomes a free placement, because an
    /// arm bent 23 degrees is not on the build grid any more and pretending
    /// otherwise would round it silently.
    pub fn apply_pose(
        &mut self,
        catalog: &Catalog,
        posed: &std::collections::HashMap<PartInstanceId, litor_model::Transform>,
    ) {
        if posed.is_empty() {
            return;
        }
        let mut model = self.model.clone();
        for (id, transform) in posed {
            if let Some(inst) = model.get_mut(*id) {
                inst.placement = litor_model::Placement::Free(*transform);
            }
        }
        // Straight through `load_model`: the occupancy grid and the connector
        // index are both keyed on where the parts are, and every posed part
        // has moved.
        self.load_model(catalog, model);
    }

    /// Work out where this model bends. See [`crate::rig`].
    pub fn rig(&self, catalog: &Catalog) -> rig::Rig {
        rig::auto_rig(&self.model, catalog, &connect::welded_pairs(&self.sockets))
    }

    pub fn analyze(&self, catalog: &Catalog) -> Analysis {
        analyze::analyze(&self.model, &self.occ, catalog)
    }

    // -- mutation -----------------------------------------------------------

    /// Place a part, recording the edit. Fails if the footprint is occupied.
    pub fn add_part(
        &mut self,
        catalog: &Catalog,
        part: PartId,
        color: u16,
        pos: Pos,
        orient: Orientation,
        step: StepId,
    ) -> Result<PartInstanceId, BuildError> {
        let id = self.model.allocate_id();
        // A part belongs to the step that was open when it was placed; the
        // caller owns that choice, because only the UI knows which step the
        // builder is working in.
        let step = if self.model.step(step).is_some() { step } else { self.model.first_step() };
        let inst = PartInstance::on_grid(id, part, color, pos, orient, step);
        let extent = catalog.size(part).extent();

        let blockers = self.occ.blockers(&inst, extent);
        if !blockers.is_empty() && !self.allow_overlap {
            return Err(BuildError::Collision(blockers));
        }

        self.apply(catalog, Edit::Add(inst));
        self.history.record(Edit::Add(self.model.get(id).unwrap().clone()));
        Ok(id)
    }

    pub fn remove_part(&mut self, catalog: &Catalog, id: PartInstanceId) -> Result<(), BuildError> {
        let inst = self.model.get(id).ok_or(BuildError::NotFound(id))?.clone();
        self.apply(catalog, Edit::Remove(inst.clone()));
        self.history.record(Edit::Remove(inst));
        Ok(())
    }

    /// Move and/or rotate a part. Fails if the destination is occupied.
    pub fn transform_part(
        &mut self,
        catalog: &Catalog,
        id: PartInstanceId,
        pos: Pos,
        orient: Orientation,
    ) -> Result<(), BuildError> {
        let inst = self.model.get(id).ok_or(BuildError::NotFound(id))?.clone();
        let to = litor_model::Placement::Grid { pos, orient };
        if inst.placement == to {
            return Ok(());
        }
        let extent = catalog.size(inst.part).extent();

        // Test against the grid with the part lifted out, so it never blocks
        // itself when the old and new footprints overlap.
        let mut probe = self.occ.clone();
        probe.remove(&inst, extent);
        let moved = PartInstance { placement: to, ..inst.clone() };
        let blockers = probe.blockers(&moved, extent);
        if !blockers.is_empty() && !self.allow_overlap {
            return Err(BuildError::Collision(blockers));
        }

        let e = Edit::Transform { id, from: inst.placement, to };
        self.apply(catalog, e.clone());
        self.history.record(e);
        Ok(())
    }

    // -- steps --------------------------------------------------------------
    //
    // Steps are structure, not geometry, so they do not pass through the
    // collision index — but they do bump the revision, because what is drawn
    // depends on which step is open.
    //
    // They are deliberately outside the undo history for now: the operations
    // are non-destructive (deleting a step keeps its parts, see
    // `Model::remove_step`) and mixing structural and geometric edits in one
    // linear history is a design decision that should be made once, properly.

    /// Add a step to the end of the build.
    pub fn add_step(&mut self, name: impl Into<String>) -> StepId {
        let id = self.model.add_step(name);
        self.revision += 1;
        id
    }

    pub fn rename_step(&mut self, id: StepId, name: impl Into<String>) {
        self.model.rename_step(id, name);
        self.revision += 1;
    }

    /// Remove a step. Its parts move to the neighbouring step; nothing is lost.
    pub fn remove_step(&mut self, id: StepId) -> bool {
        let removed = self.model.remove_step(id);
        self.revision += u64::from(removed);
        removed
    }

    pub fn move_step(&mut self, id: StepId, to: usize) -> bool {
        let moved = self.model.move_step(id, to);
        self.revision += u64::from(moved);
        moved
    }

    /// Move a part into another step.
    pub fn set_part_step(&mut self, id: PartInstanceId, step: StepId) -> bool {
        let moved = self.model.set_part_step(id, step);
        self.revision += u64::from(moved);
        moved
    }

    /// The model as it stands at the end of a step, for analysis or rendering.
    ///
    /// Rebuilding the occupancy index for the subset is the honest way to do
    /// it: connections and the support polygon depend on what is *there*, and
    /// counting a part that has not been placed yet would report a model that
    /// stands up before it does.
    pub fn analyze_through(&self, catalog: &Catalog, step: StepId) -> Analysis {
        let Some(index) = self.model.step_index(step) else {
            return self.analyze(catalog);
        };
        let mut subset = Model::new();
        let mut occ = Occupancy::new();
        for inst in self.model.parts_through(index) {
            occ.insert(inst, catalog.size(inst.part).extent());
            subset.insert(inst.clone());
        }
        analyze::analyze(&subset, &occ, catalog)
    }

    /// Shift a part by a whole number of LDU, wherever it sits.
    ///
    /// A part on the grid stays on it; one carrying a free transform — an
    /// imported model's — keeps the transform and moves with it, because
    /// snapping it to the grid on the first arrow key would silently undo the
    /// angle it was built at.
    pub fn move_part(
        &mut self,
        catalog: &Catalog,
        id: PartInstanceId,
        delta: Pos,
    ) -> Result<(), BuildError> {
        let inst = self.model.get(id).ok_or(BuildError::NotFound(id))?.clone();
        let to = match inst.placement {
            litor_model::Placement::Grid { pos, orient } => {
                litor_model::Placement::Grid { pos: pos + delta, orient }
            }
            litor_model::Placement::Free(t) => litor_model::Placement::Free(
                t.translated(glam::Vec3::new(delta.x as f32, delta.y as f32, delta.z as f32)),
            ),
        };
        self.replace_placement(catalog, inst, to)
    }

    /// Turn a part about its own origin by a lattice rotation.
    pub fn turn_part(
        &mut self,
        catalog: &Catalog,
        id: PartInstanceId,
        turn: Orientation,
    ) -> Result<(), BuildError> {
        let inst = self.model.get(id).ok_or(BuildError::NotFound(id))?.clone();
        let to = match inst.placement {
            litor_model::Placement::Grid { pos, orient } => {
                litor_model::Placement::Grid { pos, orient: turn.compose(orient) }
            }
            litor_model::Placement::Free(t) => litor_model::Placement::Free(t.rotated(turn)),
        };
        self.replace_placement(catalog, inst, to)
    }

    fn replace_placement(
        &mut self,
        catalog: &Catalog,
        inst: PartInstance,
        to: litor_model::Placement,
    ) -> Result<(), BuildError> {
        if inst.placement == to {
            return Ok(());
        }
        let extent = catalog.size(inst.part).extent();
        let mut probe = self.occ.clone();
        probe.remove(&inst, extent);
        let moved = PartInstance { placement: to, ..inst.clone() };
        let blockers = probe.blockers(&moved, extent);
        if !blockers.is_empty() && !self.allow_overlap {
            return Err(BuildError::Collision(blockers));
        }

        let e = Edit::Transform { id: inst.id, from: inst.placement, to };
        self.apply(catalog, e.clone());
        self.history.record(e);
        Ok(())
    }

    pub fn paint_part(
        &mut self,
        catalog: &Catalog,
        id: PartInstanceId,
        color: u16,
    ) -> Result<(), BuildError> {
        let inst = self.model.get(id).ok_or(BuildError::NotFound(id))?;
        if inst.color == color {
            return Ok(());
        }
        let e = Edit::Paint { id, from: inst.color, to: color };
        self.apply(catalog, e.clone());
        self.history.record(e);
        Ok(())
    }

    pub fn undo(&mut self, catalog: &Catalog) -> bool {
        let Some(e) = self.history.take_undo() else { return false };
        self.apply(catalog, e.inverse());
        true
    }

    pub fn redo(&mut self, catalog: &Catalog) -> bool {
        let Some(e) = self.history.take_redo() else { return false };
        self.apply(catalog, e);
        true
    }

    pub fn clear(&mut self) {
        self.model.clear();
        self.occ.clear();
        self.sockets = litor_snap::Index::new();
        self.history.clear();
        self.revision += 1;
    }

    /// Replace the model wholesale (used by project load). Clears history.
    pub fn load_model(&mut self, catalog: &Catalog, model: Model) {
        self.model = model;
        self.occ.clear();
        for inst in self.model.iter() {
            self.occ.insert(inst, catalog.size(inst.part).extent());
        }
        self.sockets = connect::index_of(&self.model, catalog);
        self.history.clear();
        self.revision += 1;
    }

    /// The one place the model and the occupancy index change together.
    fn apply(&mut self, catalog: &Catalog, edit: Edit) {
        match edit {
            Edit::Add(inst) => {
                self.occ.insert(&inst, catalog.size(inst.part).extent());
                connect::insert(&mut self.sockets, &inst, catalog);
                self.model.insert(inst);
            }
            Edit::Remove(inst) => {
                self.occ.remove(&inst, catalog.size(inst.part).extent());
                connect::remove(&mut self.sockets, inst.id);
                self.model.remove(inst.id);
            }
            Edit::Transform { id, to, .. } => {
                if let Some(inst) = self.model.get(id).cloned() {
                    let extent = catalog.size(inst.part).extent();
                    self.occ.remove(&inst, extent);
                    let moved = PartInstance { placement: to, ..inst };
                    self.occ.insert(&moved, extent);
                    connect::remove(&mut self.sockets, id);
                    connect::insert(&mut self.sockets, &moved, catalog);
                    if let Some(slot) = self.model.get_mut(id) {
                        *slot = moved;
                    }
                }
            }
            Edit::Paint { id, to, .. } => {
                if let Some(inst) = self.model.get_mut(id) {
                    inst.color = to;
                }
            }
        }
        self.revision += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> (Workspace, Catalog, PartId) {
        let catalog = Catalog::new();
        let brick = catalog.find("3001").unwrap();
        (Workspace::new(), catalog, brick)
    }

    /// The step every test builds into unless it says otherwise.
    const fn first() -> StepId {
        StepId::FIRST
    }

    #[test]
    fn adding_a_part_grows_the_model_and_the_grid() {
        let (mut w, c, brick) = setup();
        w.add_part(&c, brick, 4, Pos::from_cells(0, 0, 0), Orientation::IDENTITY, first()).unwrap();
        assert_eq!(w.model().len(), 1);
        assert_eq!(w.occupancy().occupied_cells(), 4 * 3 * 2);
    }

    #[test]
    fn overlapping_placement_is_refused_and_changes_nothing() {
        let (mut w, c, brick) = setup();
        w.add_part(&c, brick, 4, Pos::from_cells(0, 0, 0), Orientation::IDENTITY, first()).unwrap();
        let before = w.revision();
        let err = w
            .add_part(&c, brick, 4, Pos::from_cells(2, 0, 0), Orientation::IDENTITY, first())
            .unwrap_err();
        assert!(matches!(err, BuildError::Collision(_)));
        assert_eq!(w.model().len(), 1);
        assert_eq!(w.revision(), before, "a refused edit must not bump the revision");
    }

    #[test]
    fn undo_restores_the_part_with_its_original_id() {
        let (mut w, c, brick) = setup();
        let id = w.add_part(&c, brick, 4, Pos::from_cells(0, 0, 0), Orientation::IDENTITY, first()).unwrap();
        w.remove_part(&c, id).unwrap();
        assert!(w.model().get(id).is_none());

        assert!(w.undo(&c));
        let restored = w.model().get(id).expect("same id comes back");
        assert_eq!(restored.grid().map(|(pos, _)| pos), Some(Pos::from_cells(0, 0, 0)));
        assert_eq!(w.occupancy().occupied_cells(), 4 * 3 * 2);
    }

    #[test]
    fn undo_redo_walks_a_multi_step_history() {
        let (mut w, c, brick) = setup();
        w.add_part(&c, brick, 4, Pos::from_cells(0, 0, 0), Orientation::IDENTITY, first()).unwrap();
        w.add_part(&c, brick, 4, Pos::from_cells(0, 3, 0), Orientation::IDENTITY, first()).unwrap();
        w.add_part(&c, brick, 4, Pos::from_cells(0, 6, 0), Orientation::IDENTITY, first()).unwrap();
        assert_eq!(w.model().len(), 3);

        for expected in [2, 1, 0] {
            assert!(w.undo(&c));
            assert_eq!(w.model().len(), expected);
        }
        assert!(!w.undo(&c));

        for expected in [1, 2, 3] {
            assert!(w.redo(&c));
            assert_eq!(w.model().len(), expected);
        }
        assert!(!w.redo(&c));
    }

    #[test]
    fn a_part_can_move_onto_cells_it_already_occupies() {
        let (mut w, c, brick) = setup();
        let id = w.add_part(&c, brick, 4, Pos::from_cells(0, 0, 0), Orientation::IDENTITY, first()).unwrap();
        // Shift by one stud — the old and new footprints overlap heavily.
        w.transform_part(&c, id, Pos::from_cells(1, 0, 0), Orientation::IDENTITY)
            .expect("a part must not block itself");
        assert_eq!(
            w.model().get(id).unwrap().grid().map(|(pos, _)| pos),
            Some(Pos::from_cells(1, 0, 0))
        );
        assert_eq!(w.occupancy().occupied_cells(), 4 * 3 * 2);
    }

    #[test]
    fn rotation_is_blocked_when_the_new_footprint_collides() {
        let (mut w, c, brick) = setup();
        let id = w.add_part(&c, brick, 4, Pos::from_cells(0, 0, 0), Orientation::IDENTITY, first()).unwrap();
        // Flat, the brick spans z = -20..20 LDU; turned, z = -40..40. Park a
        // blocker in the strip only the turned one reaches.
        w.add_part(&c, brick, 4, Pos::from_cells(0, 0, 2), Orientation::IDENTITY, first()).unwrap();
        assert!(matches!(
            w.transform_part(&c, id, Pos::from_cells(0, 0, 0), Orientation::IDENTITY.yaw_cw()),
            Err(BuildError::Collision(_))
        ));
        assert_eq!(
            w.model().get(id).unwrap().grid().map(|(_, orient)| orient),
            Some(Orientation::IDENTITY)
        );
    }

    #[test]
    fn undoing_a_move_puts_the_grid_back() {
        let (mut w, c, brick) = setup();
        let id = w.add_part(&c, brick, 4, Pos::from_cells(0, 0, 0), Orientation::IDENTITY, first()).unwrap();
        w.transform_part(&c, id, Pos::from_cells(6, 0, 0), Orientation::IDENTITY.yaw_cw()).unwrap();
        w.undo(&c);
        let inst = w.model().get(id).unwrap();
        assert_eq!(
            inst.grid(),
            Some((Pos::from_cells(0, 0, 0), Orientation::IDENTITY))
        );
        assert_eq!(w.occupancy().occupied_cells(), 4 * 3 * 2);
        assert_eq!(w.occupancy().at(Pos::from_cells(0, 0, 0)), Some(id));
    }

    #[test]
    fn paint_is_undoable() {
        let (mut w, c, brick) = setup();
        let id = w.add_part(&c, brick, 4, Pos::from_cells(0, 0, 0), Orientation::IDENTITY, first()).unwrap();
        w.paint_part(&c, id, 14).unwrap();
        assert_eq!(w.model().get(id).unwrap().color, 14);
        w.undo(&c);
        assert_eq!(w.model().get(id).unwrap().color, 4);
    }

    #[test]
    fn a_loaded_model_rebuilds_the_occupancy_grid() {
        let (mut w, c, brick) = setup();
        w.add_part(&c, brick, 4, Pos::from_cells(0, 0, 0), Orientation::IDENTITY, first()).unwrap();
        let json = project::to_json(w.model(), "t", |p| c.designation(p).to_string());

        let (loaded, _) = project::from_json(&json, |d| c.find(d), |p| c.size(p).extent()).unwrap();
        let mut fresh = Workspace::new();
        fresh.load_model(&c, loaded);
        assert_eq!(fresh.occupancy().occupied_cells(), 4 * 3 * 2);
        assert!(!fresh.history().can_undo(), "loading is not an undoable edit");
    }

    #[test]
    fn analysis_sees_a_two_brick_stack() {
        let (mut w, c, brick) = setup();
        w.add_part(&c, brick, 4, Pos::from_cells(0, 0, 0), Orientation::IDENTITY, first()).unwrap();
        w.add_part(&c, brick, 4, Pos::from_cells(0, 3, 0), Orientation::IDENTITY, first()).unwrap();
        let a = w.analyze(&c);
        assert_eq!(a.part_count, 2);
        assert!((a.total_weight_g - 4.6).abs() < 1e-3);
        assert_eq!(a.connections.len(), 1);
        assert_eq!(a.balance, Balance::Stable);
    }
}

#[cfg(test)]
mod snap_tests {
    use super::*;
    use litor_snap::Allowed;

    const fn first() -> StepId {
        StepId::FIRST
    }

    /// A ray straight down at a point on the ground.
    fn down_ray(x: f32, z: f32) -> pick::Ray {
        pick::Ray { origin: glam::Vec3::new(x, 400.0, z), dir: -glam::Vec3::Y }
    }

    fn library_catalog() -> Option<Catalog> {
        let c = Catalog::with_default_ldraw();
        c.has_ldraw().then_some(c)
    }

    #[test]
    fn snapping_seats_a_brick_on_the_studs_of_the_one_below() {
        let Some(catalog) = library_catalog() else { return };
        let brick = catalog.find("3001").expect("Brick 2 x 4");
        let mut w = Workspace::new();
        w.add_part(&catalog, brick, 4, Pos::new(0, 0, 0), Orientation::IDENTITY, first()).unwrap();

        // The engine gets the same question the cursor asks: a ray at the
        // middle of the brick's top face.
        let snap = w
            .resolve_snap(&catalog, &down_ray(0.0, 0.0), brick, Allowed::Upright)
            .expect("a brick should find the brick below");
        assert_eq!(snap.joints, 8, "landing square engages all eight studs");
        assert_eq!(snap.pos.y, 24, "one brick up");
        assert!(snap.valid, "resting on top is not a collision");
    }

    #[test]
    fn the_index_forgets_a_part_that_was_removed() {
        let Some(catalog) = library_catalog() else { return };
        let brick = catalog.find("3001").expect("Brick 2 x 4");
        let mut w = Workspace::new();
        let id = w.add_part(&catalog, brick, 4, Pos::new(0, 0, 0), Orientation::IDENTITY, first()).unwrap();
        assert!(!w.sockets().is_empty());

        w.remove_part(&catalog, id).unwrap();
        assert_eq!(w.sockets().len(), 0, "its connectors go with it");
        assert!(w.resolve_snap(&catalog, &down_ray(0.0, 0.0), brick, Allowed::Upright).is_none());
    }

    #[test]
    fn undo_puts_the_connectors_back() {
        let Some(catalog) = library_catalog() else { return };
        let brick = catalog.find("3001").expect("Brick 2 x 4");
        let mut w = Workspace::new();
        let id = w.add_part(&catalog, brick, 4, Pos::new(0, 0, 0), Orientation::IDENTITY, first()).unwrap();
        let before = w.sockets().len();

        w.remove_part(&catalog, id).unwrap();
        w.undo(&catalog);
        assert_eq!(w.sockets().len(), before, "a resurrected part can be built on again");
    }

    #[test]
    fn a_pin_finds_a_technic_hole_the_grid_could_not() {
        let Some(catalog) = library_catalog() else { return };
        let beam = catalog.find("3894").expect("Technic Brick 1 x 6 with Holes");
        let pin = catalog.find("3673").expect("Technic Pin");
        let mut w = Workspace::new();
        w.add_part(&catalog, beam, 71, Pos::new(0, 0, 0), Orientation::IDENTITY, first()).unwrap();

        // Aim at the beam's side, where a hole is — not at its top.
        let hole_height = 14.0;
        let ray = pick::Ray {
            origin: glam::Vec3::new(0.0, hole_height, 400.0),
            dir: -glam::Vec3::Z,
        };
        let snap = w
            .resolve_snap(&catalog, &ray, pin, Allowed::Any)
            .expect("a pin should find a hole");
        assert!(snap.freedom.rotates(), "a pin turns in its hole");
        assert_ne!(snap.orient, Orientation::IDENTITY, "the pin had to be turned to fit");
    }
}

#[cfg(test)]
mod collision_tests {
    use super::*;

    fn setup() -> (Workspace, Catalog, PartId) {
        let catalog = Catalog::new();
        let brick = catalog.find("3001").unwrap();
        (Workspace::new(), catalog, brick)
    }

    #[test]
    fn overlapping_is_refused_unless_it_is_allowed() {
        let (mut w, c, brick) = setup();
        let at = Pos::from_cells(0, 0, 0);
        w.add_part(&c, brick, 4, at, Orientation::IDENTITY, StepId::FIRST).unwrap();

        // The default is what the editor has always done.
        assert!(matches!(
            w.add_part(&c, brick, 4, at, Orientation::IDENTITY, StepId::FIRST),
            Err(BuildError::Collision(_))
        ));

        w.set_allow_overlap(true);
        assert!(w.add_part(&c, brick, 4, at, Orientation::IDENTITY, StepId::FIRST).is_ok());
        assert_eq!(w.model().len(), 2, "the builder asked for the room");
    }

    #[test]
    fn what_a_placement_would_hit_can_be_asked_without_attempting_it() {
        let (mut w, c, brick) = setup();
        let at = Pos::from_cells(0, 0, 0);
        let id = w.add_part(&c, brick, 4, at, Orientation::IDENTITY, StepId::FIRST).unwrap();

        assert_eq!(w.blockers(&c, brick, at, Orientation::IDENTITY), vec![id]);
        assert!(
            w.blockers(&c, brick, Pos::from_cells(0, 3, 0), Orientation::IDENTITY).is_empty(),
            "stacking on top hits nothing"
        );
        assert_eq!(w.model().len(), 1, "asking places nothing");
    }
}
