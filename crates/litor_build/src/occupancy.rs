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

use glam::Vec3;
use litor_snap::index::CellMap;
use litor_model::{Extent, PartInstance, PartInstanceId, Placement, Pos};

#[derive(Debug, Clone, Default)]
pub struct Occupancy {
    /// Exact bounds per instance.
    boxes: CellMap<PartInstanceId, (Pos, Pos)>,
    /// Broad phase: which instances touch which stud-sized cell.
    cells: CellMap<Pos, Vec<PartInstanceId>>,
    /// The real, turned box of every part off the lattice.
    ///
    /// The axis-aligned box of a part turned 15° is much larger than the
    /// part, and comparing those alone reported two imported parts as
    /// colliding when they only sat near each other. Boxes that overlap are
    /// tested again here, as they really lie.
    turned: CellMap<PartInstanceId, Obb>,
}

/// A box in any orientation: a centre, three unit axes and half the size
/// along each.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Obb {
    pub centre: Vec3,
    pub axes: [Vec3; 3],
    pub half: Vec3,
}

impl Obb {
    /// An axis-aligned box, as one of these.
    pub fn aligned(lo: Pos, hi: Pos) -> Self {
        let (lo, hi) = (Vec3::new(lo.x as f32, lo.y as f32, lo.z as f32), Vec3::new(hi.x as f32, hi.y as f32, hi.z as f32));
        Self { centre: (lo + hi) * 0.5, axes: [Vec3::X, Vec3::Y, Vec3::Z], half: (hi - lo) * 0.5 }
    }

    pub fn of(inst: &PartInstance, extent: Extent) -> Self {
        let t = inst.transform();
        let (lo, hi) = (extent.local_min(), extent.local_max());
        let (lo, hi) = (Vec3::new(lo.x as f32, lo.y as f32, lo.z as f32), Vec3::new(hi.x as f32, hi.y as f32, hi.z as f32));
        let mut axes = [Vec3::X; 3];
        let mut half = (hi - lo) * 0.5;
        for k in 0..3 {
            let col = Vec3::from(t.cols[k]);
            let len = col.length().max(1e-6);
            axes[k] = col / len;
            half[k] *= len;
        }
        Self { centre: t.transform_point((lo + hi) * 0.5), axes, half }
    }

    /// Whether two boxes overlap by more than `slack` LDU, by the separating
    /// axis test: fifteen candidate axes, and the boxes are apart if their
    /// shadows on any one of them are.
    pub fn overlaps(&self, other: &Self, slack: f32) -> bool {
        self.depth(other) > slack
    }

    /// How far the two boxes go into each other along the axis where they go
    /// in least — negative when they are apart.
    pub fn depth(&self, other: &Self) -> f32 {
        let d = other.centre - self.centre;
        let mut candidates = [Vec3::ZERO; 15];
        let mut n = 0;
        for axis in self.axes.into_iter().chain(other.axes) {
            candidates[n] = axis;
            n += 1;
        }
        for a in self.axes {
            for b in other.axes {
                let c = a.cross(b);
                if c.length_squared() > 1e-6 {
                    candidates[n] = c.normalize();
                    n += 1;
                }
            }
        }
        let radius = |obb: &Self, axis: Vec3| -> f32 {
            (0..3).map(|k| obb.half[k] * obb.axes[k].dot(axis).abs()).sum()
        };
        candidates[..n]
            .iter()
            .map(|&axis| radius(self, axis) + radius(other, axis) - d.dot(axis).abs())
            .fold(f32::INFINITY, f32::min)
    }
}

/// How far two parts off the lattice may run into each other before it is
/// called a collision, in LDU: what rounding an imported model leaves behind,
/// not a gap anybody built.
pub const NEAR_TOUCH: f32 = 0.5;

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
        self.turned.clear();
    }

    pub fn insert(&mut self, inst: &PartInstance, extent: Extent) {
        self.boxes.insert(inst.id, inst.bounds(extent));
        if matches!(inst.placement, Placement::Free(_)) {
            self.turned.insert(inst.id, Obb::of(inst, extent));
        }
        for cell in inst.cells(extent) {
            let slot = self.cells.entry(cell).or_default();
            if !slot.contains(&inst.id) {
                slot.push(inst.id);
            }
        }
    }

    pub fn remove(&mut self, inst: &PartInstance, extent: Extent) {
        self.boxes.remove(&inst.id);
        self.turned.remove(&inst.id);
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

    /// The narrow phase, for two parts whose boxes overlap. Two parts on the
    /// lattice are exact already; once either is turned off it, their real
    /// boxes decide.
    fn really_overlaps(&self, inst: &PartInstance, extent: Extent, other: PartInstanceId) -> bool {
        let other_box = self.turned.get(&other);
        let free = matches!(inst.placement, Placement::Free(_));
        if !free && other_box.is_none() {
            return true;
        }
        let mine = Obb::of(inst, extent);
        let theirs = match other_box {
            Some(b) => *b,
            None => match self.boxes.get(&other) {
                Some((lo, hi)) => Obb::aligned(*lo, *hi),
                None => return true,
            },
        };
        mine.overlaps(&theirs, NEAR_TOUCH)
    }

    /// Every pair of parts whose boxes run into each other, with how far.
    ///
    /// For inspection rather than placement: [`Occupancy::blockers`] answers
    /// for one part about to move, this answers for the whole model.
    pub fn overlapping_pairs(&self) -> Vec<(PartInstanceId, PartInstanceId, f32)> {
        let mut seen: std::collections::HashSet<(PartInstanceId, PartInstanceId)> = Default::default();
        let mut out = Vec::new();
        for ids in self.cells.values() {
            for (i, a) in ids.iter().enumerate() {
                for b in &ids[i + 1..] {
                    let key = if a < b { (*a, *b) } else { (*b, *a) };
                    if !seen.insert(key) {
                        continue;
                    }
                    if let Some(depth) = self.pair_depth(key.0, key.1) {
                        out.push((key.0, key.1, depth));
                    }
                }
            }
        }
        out.sort_by(|x, y| (x.0, x.1).cmp(&(y.0, y.1)));
        out
    }

    /// The pairs of [`Occupancy::overlapping_pairs`] that `inst` is in: the
    /// other part of each, and how far, sorted by the other part.
    ///
    /// The same answer for one part that the whole-model call gives for all
    /// of them — which is what lets [`crate::inspect::Inspector`] work out
    /// only the parts an edit moved.
    pub fn overlapping(&self, inst: &PartInstance, extent: Extent) -> Vec<(PartInstanceId, f32)> {
        let mut seen: std::collections::HashSet<PartInstanceId> = Default::default();
        let mut out = Vec::new();
        for cell in inst.cells(extent) {
            let Some(ids) = self.cells.get(&cell) else { continue };
            for &other in ids {
                if other == inst.id || !seen.insert(other) {
                    continue;
                }
                let (a, b) = if inst.id < other { (inst.id, other) } else { (other, inst.id) };
                if let Some(depth) = self.pair_depth(a, b) {
                    out.push((other, depth));
                }
            }
        }
        out.sort_by_key(|(id, _)| *id);
        out
    }

    /// Whether two parts that share a cell overlap, and by how much: boxes
    /// first, and for a part off the lattice its real box.
    fn pair_depth(&self, a: PartInstanceId, b: PartInstanceId) -> Option<f32> {
        let (ba, bb) = (self.boxes.get(&a)?, self.boxes.get(&b)?);
        if !overlaps(*ba, *bb) {
            return None;
        }
        let oa = self.turned.get(&a).copied().unwrap_or_else(|| Obb::aligned(ba.0, ba.1));
        let ob = self.turned.get(&b).copied().unwrap_or_else(|| Obb::aligned(bb.0, bb.1));
        let depth = oa.depth(&ob);
        let both_on_grid = !self.turned.contains_key(&a) && !self.turned.contains_key(&b);
        (both_on_grid || depth > NEAR_TOUCH).then_some(depth)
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
                if self.boxes.get(id).is_some_and(|other| overlaps(bounds, *other))
                    && self.really_overlaps(inst, extent, *id)
                {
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

    fn free(id: u64, at: Vec3, yaw_degrees: f32) -> PartInstance {
        let (sin, cos) = yaw_degrees.to_radians().sin_cos();
        let t = litor_model::Transform {
            cols: [[cos, 0.0, -sin], [0.0, 1.0, 0.0], [sin, 0.0, cos], at.to_array()],
        };
        PartInstance { placement: Placement::Free(t), ..inst(id, Pos::new(0, 0, 0), Orientation::IDENTITY) }
    }

    #[test]
    fn turned_parts_near_each_other_are_not_a_collision() {
        // Two 2 x 4 bricks turned 45°, side by side along their short sides.
        // Their axis-aligned boxes overlap a lot; the bricks do not.
        let mut occ = Occupancy::new();
        let along = Vec3::new(1.0, 0.0, 1.0).normalize(); // the bricks' own Z
        let a = free(1, Vec3::ZERO, 45.0);
        let b = free(2, along * 41.0, 45.0);
        occ.insert(&a, BRICK.extent());
        assert!(occ.blockers(&b, BRICK.extent()).is_empty(), "they only sit side by side");
        let c = free(3, along * 30.0, 45.0);
        assert_eq!(occ.blockers(&c, BRICK.extent()), vec![PartInstanceId(1)], "this one goes 10 LDU in");
    }

    #[test]
    fn rounding_noise_is_not_a_collision() {
        let mut occ = Occupancy::new();
        let a = free(1, Vec3::ZERO, 0.0);
        let b = free(2, Vec3::new(79.7, 0.0, 0.0), 0.0);
        occ.insert(&a, BRICK.extent());
        assert!(occ.blockers(&b, BRICK.extent()).is_empty(), "0.3 LDU in is the import's rounding");
    }

    #[test]
    fn the_whole_model_reports_its_overlaps_once() {
        let mut occ = Occupancy::new();
        let a = inst(1, Pos::from_cells(0, 0, 0), Orientation::IDENTITY);
        let b = inst(2, Pos::from_cells(1, 0, 0), Orientation::IDENTITY);
        occ.insert(&a, BRICK.extent());
        occ.insert(&b, BRICK.extent());
        let pairs = occ.overlapping_pairs();
        assert_eq!(pairs.len(), 1);
        assert_eq!((pairs[0].0, pairs[0].1), (PartInstanceId(1), PartInstanceId(2)));
        assert!(pairs[0].2 > 0.0);
    }

    #[test]
    fn separating_axis_depth_is_the_least_overlap() {
        let a = Obb::aligned(Pos::new(0, 0, 0), Pos::new(10, 10, 10));
        let b = Obb::aligned(Pos::new(8, 0, 0), Pos::new(18, 10, 10));
        assert!((a.depth(&b) - 2.0).abs() < 1e-5);
        let c = Obb::aligned(Pos::new(12, 0, 0), Pos::new(22, 10, 10));
        assert!(a.depth(&c) < 0.0);
    }
}
