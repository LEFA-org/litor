//! Occupancy index.
//!
//! Stands in for the spatial hash of v0.2 §19. Placement used to be quantised
//! to whole cells, so a cell was either free or it was not; with parts free to
//! lie on their sides that is no longer true — a 1 x 1 brick turned over is
//! 24 LDU deep, which is neither a whole stud nor a whole plate.
//!
//! So the exact test is now box against box, which is still exact: every
//! rotation this editor allows is a lattice rotation, so every part's bounds
//! stay axis-aligned and whole. The cell hash survives as the broad phase that
//! decides which boxes are worth comparing.

use std::collections::HashMap;

use litor_model::{Extent, PartInstance, PartInstanceId, Pos};

#[derive(Debug, Clone, Default)]
pub struct Occupancy {
    /// Exact bounds per instance.
    boxes: HashMap<PartInstanceId, (Pos, Pos)>,
    /// Broad phase: which instances touch which stud-sized cell.
    cells: HashMap<Pos, Vec<PartInstanceId>>,
}

/// Half-open overlap: parts that merely touch do not collide, which is what
/// stacking is.
fn overlaps(a: (Pos, Pos), b: (Pos, Pos)) -> bool {
    a.0.x < b.1.x
        && b.0.x < a.1.x
        && a.0.y < b.1.y
        && b.0.y < a.1.y
        && a.0.z < b.1.z
        && b.0.z < a.1.z
}

impl Occupancy {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn clear(&mut self) {
        self.boxes.clear();
        self.cells.clear();
    }

    pub fn insert(&mut self, inst: &PartInstance, extent: Extent) {
        self.boxes.insert(inst.id, inst.bounds(extent));
        for cell in inst.cells(extent) {
            let slot = self.cells.entry(cell).or_default();
            if !slot.contains(&inst.id) {
                slot.push(inst.id);
            }
        }
    }

    pub fn remove(&mut self, inst: &PartInstance, extent: Extent) {
        self.boxes.remove(&inst.id);
        for cell in inst.cells(extent) {
            if let Some(slot) = self.cells.get_mut(&cell) {
                slot.retain(|id| *id != inst.id);
                if slot.is_empty() {
                    self.cells.remove(&cell);
                }
            }
        }
    }

    /// Something occupying this cell, if anything does.
    pub fn at(&self, cell: Pos) -> Option<PartInstanceId> {
        self.cells.get(&cell).and_then(|ids| ids.first().copied())
    }

    /// Anything whose box contains this point.
    pub fn at_point(&self, point: Pos) -> Option<PartInstanceId> {
        let cell = Pos::new(point.x.div_euclid(20), point.y.div_euclid(8), point.z.div_euclid(20));
        self.cells.get(&cell)?.iter().copied().find(|id| {
            self.boxes.get(id).is_some_and(|(lo, hi)| {
                (lo.x..hi.x).contains(&point.x)
                    && (lo.y..hi.y).contains(&point.y)
                    && (lo.z..hi.z).contains(&point.z)
            })
        })
    }

    pub fn occupied_cells(&self) -> usize {
        self.cells.len()
    }

    /// Whether `inst` could occupy its box, ignoring itself.
    pub fn is_free_for(&self, inst: &PartInstance, extent: Extent) -> bool {
        self.blockers(inst, extent).is_empty()
    }

    /// Ids of everything blocking `inst`.
    pub fn blockers(&self, inst: &PartInstance, extent: Extent) -> Vec<PartInstanceId> {
        let bounds = inst.bounds(extent);
        let mut out: Vec<PartInstanceId> = Vec::new();
        for cell in inst.cells(extent) {
            let Some(ids) = self.cells.get(&cell) else { continue };
            for id in ids {
                if *id == inst.id || out.contains(id) {
                    continue;
                }
                if self.boxes.get(id).is_some_and(|other| overlaps(bounds, *other)) {
                    out.push(*id);
                }
            }
        }
        // Deterministic: a collision message must not depend on hash order.
        out.sort();
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use litor_model::{GridSize, Orientation, PartId, Rotation, StepId};

    const BRICK: GridSize = GridSize::new(4, 3, 2);

    fn inst(id: u64, pos: Pos, orient: Orientation) -> PartInstance {
        PartInstance::on_grid(PartInstanceId(id), PartId(0), 4, pos, orient, StepId::FIRST)
    }

    #[test]
    fn a_part_claims_the_cells_its_box_touches() {
        let mut occ = Occupancy::new();
        let a = inst(1, Pos::from_cells(0, 0, 0), Orientation::IDENTITY);
        occ.insert(&a, BRICK.extent());
        assert_eq!(occ.occupied_cells(), 4 * 3 * 2);
    }

    #[test]
    fn parts_that_merely_touch_do_not_collide() {
        // Stacking: the upper part's underside is exactly the lower one's top.
        let mut occ = Occupancy::new();
        let lower = inst(1, Pos::from_cells(0, 0, 0), Orientation::IDENTITY);
        occ.insert(&lower, BRICK.extent());

        let upper = inst(2, Pos::from_cells(0, 3, 0), Orientation::IDENTITY);
        assert!(occ.is_free_for(&upper, BRICK.extent()), "a brick must stack on a brick");

        let overlapping = inst(3, Pos::from_cells(0, 2, 0), Orientation::IDENTITY);
        assert_eq!(occ.blockers(&overlapping, BRICK.extent()), vec![PartInstanceId(1)]);
    }

    #[test]
    fn a_part_never_blocks_itself() {
        let mut occ = Occupancy::new();
        let a = inst(1, Pos::from_cells(0, 0, 0), Orientation::IDENTITY);
        occ.insert(&a, BRICK.extent());
        assert!(occ.is_free_for(&a, BRICK.extent()));
    }

    #[test]
    fn removing_frees_the_space_again() {
        let mut occ = Occupancy::new();
        let a = inst(1, Pos::from_cells(0, 0, 0), Orientation::IDENTITY);
        occ.insert(&a, BRICK.extent());
        occ.remove(&a, BRICK.extent());
        assert_eq!(occ.occupied_cells(), 0);
        let b = inst(2, Pos::from_cells(0, 0, 0), Orientation::IDENTITY);
        assert!(occ.is_free_for(&b, BRICK.extent()));
    }

    #[test]
    fn a_part_on_its_side_collides_where_its_box_really_is() {
        // The case the cell grid could not express: turned over, a 2 x 4 is
        // 80 x 40 x 24 LDU, which is three plates deep in Z and not a whole
        // number of studs.
        let mut occ = Occupancy::new();
        let flat = inst(1, Pos::from_cells(0, 0, 0), Orientation::IDENTITY);
        occ.insert(&flat, BRICK.extent());

        let on_side = Orientation::ALL
            .into_iter()
            .find(|o| o.up() == glam::IVec3::Z)
            .expect("some rotation lays a part on its side");
        let sideways = inst(2, Pos::new(0, 0, 30), on_side);
        let (lo, hi) = sideways.bounds(BRICK.extent());
        assert_eq!(hi.z - lo.z, 24, "the brick's height is now its depth");
        assert!(occ.is_free_for(&sideways, BRICK.extent()), "clear of the flat one");

        let intruding = inst(3, Pos::new(0, 0, 10), on_side);
        assert!(!occ.is_free_for(&intruding, BRICK.extent()));
    }

    #[test]
    fn a_quarter_turn_still_swaps_the_footprint() {
        let mut occ = Occupancy::new();
        let turned = inst(1, Pos::default(), Orientation::from_yaw(Rotation::Deg90));
        occ.insert(&turned, BRICK.extent());
        let (lo, hi) = turned.bounds(BRICK.extent());
        assert_eq!((hi.x - lo.x, hi.z - lo.z), (40, 80));
    }
}
