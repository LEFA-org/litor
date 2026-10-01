//! Mirror: the other arm, made from this one.
//!
//! A real brick cannot be mirrored — a mirror image of a left wing is a part
//! nobody moulded. What can be done is to find, for each part, a *real* part
//! in a *real* orientation that looks like the mirror image:
//!
//! * A part symmetric about one of its own planes is its own mirror image,
//!   turned. Reflecting the world by `W` and the part by its own plane `S`
//!   leaves a proper rotation, `W·T·S`, because two reflections make one.
//! * A part that is not — a left wing — has a counterpart that is its mirror
//!   image about one of its planes: the right wing. The same `W·T·S` places
//!   the counterpart.
//! * A part with neither is placed as if it were symmetric, and said to be
//!   wrong. Silently putting a left wing where a right one belongs is how a
//!   model comes out with two left wings.
//!
//! The arithmetic is exact for parts on the grid: `W` and `S` are axis
//! flips, a lattice rotation between two of them is another lattice rotation,
//! and the plane is chosen so the reflected positions stay on whole LDU.

use std::collections::{HashMap, HashSet};

use glam::Vec3;
use litor_model::{Orientation, PartId, PartInstance, PartInstanceId, Placement, Pos, Transform};

/// How a mirrored part was made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum How {
    /// The same part: it is symmetric about one of its own planes.
    Symmetric,
    /// Its left/right counterpart.
    Counterpart,
    /// Neither: placed as though symmetric, and not a true mirror image.
    Asymmetric,
}

/// What mirroring needs to know about parts.
pub trait MirrorParts {
    /// Points on the part's surface, in part space. Vertex positions do.
    fn points(&self, part: PartId) -> Vec<Vec3>;
    /// Its mirror-image part, by name, if it has one.
    fn counterpart(&self, part: PartId) -> Option<PartId>;
}

/// One part's mirror image.
#[derive(Debug, Clone, PartialEq)]
pub struct Mirrored {
    pub source: PartInstanceId,
    pub part: PartId,
    pub placement: Placement,
    pub how: How,
}

/// The reflection of a whole selection.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Mirror {
    pub parts: Vec<Mirrored>,
}

impl Mirror {
    pub fn count(&self, how: How) -> usize {
        self.parts.iter().filter(|m| m.how == how).count()
    }

    /// The instances a copy would add: everything but the id, which the
    /// workspace hands out.
    pub fn copies(&self, model: &litor_model::Model) -> Vec<PartInstance> {
        self.parts
            .iter()
            .filter_map(|m| {
                let src = model.get(m.source)?;
                Some(PartInstance { part: m.part, placement: m.placement, hidden: false, ..src.clone() })
            })
            .collect()
    }

    /// The same parts, mirrored where they stand.
    pub fn in_place(&self, model: &litor_model::Model) -> Vec<PartInstance> {
        self.parts
            .iter()
            .filter_map(|m| {
                let src = model.get(m.source)?;
                Some(PartInstance { part: m.part, placement: m.placement, ..src.clone() })
            })
            .collect()
    }
}

/// Points rounded to a half LDU, so a set test forgives float noise.
fn quantised(points: &[Vec3]) -> HashSet<[i32; 3]> {
    points.iter().map(|p| key(*p)).collect()
}

fn key(p: Vec3) -> [i32; 3] {
    [(p.x * 2.0).round() as i32, (p.y * 2.0).round() as i32, (p.z * 2.0).round() as i32]
}

fn flip(p: Vec3, axis: usize) -> Vec3 {
    let mut q = p;
    q[axis] = -q[axis];
    q
}

/// How much of `from`, flipped about `axis`, lands on `onto`.
fn overlap(from: &[Vec3], onto: &HashSet<[i32; 3]>, axis: usize) -> f32 {
    if from.is_empty() {
        return 0.0;
    }
    let hit = from.iter().filter(|p| onto.contains(&key(flip(**p, axis)))).count();
    hit as f32 / from.len() as f32
}

/// The share of points that must match for two shapes to count as one.
/// Not 1.0: a moulded logo, a sticker outline or one stray vertex should not
/// make a symmetric part asymmetric.
const MATCH: f32 = 0.97;

/// The planes of its own a part is symmetric about, X then Z then Y.
pub fn symmetry_axes(points: &[Vec3]) -> Vec<usize> {
    let set = quantised(points);
    [0, 2, 1].into_iter().filter(|axis| overlap(points, &set, *axis) >= MATCH).collect()
}

/// Which of its planes reflects `part` onto `other`, if any does.
pub fn mirror_axis(part: &[Vec3], other: &[Vec3]) -> Option<usize> {
    let onto = quantised(other);
    [0, 2, 1].into_iter().find(|axis| overlap(part, &onto, *axis) >= MATCH)
}

/// Where a plane across `axis` should sit to mirror these parts, in LDU and
/// doubled: the plane is at `twice / 2`.
///
/// Doubled so that the plane may lie halfway between two LDU and a grid part
/// reflected across it still lands on a whole one.
pub fn plane_through(lo: f32, hi: f32) -> i32 {
    (lo + hi).round() as i32
}

/// Mirror `ids` across the plane `x[axis] = twice / 2`.
pub fn mirror(
    model: &litor_model::Model,
    parts: &impl MirrorParts,
    ids: &[PartInstanceId],
    axis: usize,
    twice: i32,
) -> Mirror {
    // One answer per part type, worked out once however many there are.
    let mut decided: HashMap<PartId, (PartId, usize, How)> = HashMap::new();
    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        let Some(inst) = model.get(*id) else { continue };
        let (part, local, how) = *decided.entry(inst.part).or_insert_with(|| decide(parts, inst.part));
        let placement = reflect(inst.placement, axis, twice, local);
        out.push(Mirrored { source: inst.id, part, placement, how });
    }
    Mirror { parts: out }
}

fn decide(parts: &impl MirrorParts, part: PartId) -> (PartId, usize, How) {
    let points = parts.points(part);
    if let Some(axis) = symmetry_axes(&points).first() {
        return (part, *axis, How::Symmetric);
    }
    if let Some(other) = parts.counterpart(part)
        && let Some(axis) = mirror_axis(&points, &parts.points(other))
    {
        return (other, axis, How::Counterpart);
    }
    (part, 0, How::Asymmetric)
}

/// `W·T·S`: the world reflected across the plane, the part across its own.
pub fn reflect(placement: Placement, axis: usize, twice: i32, local: usize) -> Placement {
    match placement {
        Placement::Grid { pos, orient } => {
            let m = orient.matrix();
            let mut out = [0i8; 9];
            for col in 0..3 {
                for row in 0..3 {
                    let mut v = m[col * 3 + row];
                    if row == axis {
                        v = -v;
                    }
                    if col == local {
                        v = -v;
                    }
                    out[col * 3 + row] = v;
                }
            }
            let mut p = [pos.x, pos.y, pos.z];
            p[axis] = twice - p[axis];
            match Orientation::from_matrix(out) {
                Some(orient) => Placement::Grid { pos: Pos::new(p[0], p[1], p[2]), orient },
                // Cannot happen — two flips make a rotation — but a free
                // transform is a correct answer in any case.
                None => Placement::Free(reflect_free(placement.transform(), axis, twice, local)),
            }
        }
        Placement::Free(t) => Placement::Free(reflect_free(t, axis, twice, local)),
    }
}

fn reflect_free(t: Transform, axis: usize, twice: i32, local: usize) -> Transform {
    let mut out = t;
    for col in 0..3 {
        out.cols[col][axis] = -out.cols[col][axis];
    }
    out.cols[local] = (-Vec3::from(out.cols[local])).to_array();
    out.cols[3][axis] = twice as f32 - t.cols[3][axis];
    out
}

/// Swap "Left" for "Right" and back, as whole words.
pub fn swap_handedness(name: &str) -> Option<String> {
    let mut changed = false;
    let words: Vec<String> = name
        .split(' ')
        .map(|w| match w {
            "Left" => {
                changed = true;
                "Right".to_owned()
            }
            "Right" => {
                changed = true;
                "Left".to_owned()
            }
            "left" => {
                changed = true;
                "right".to_owned()
            }
            "right" => {
                changed = true;
                "left".to_owned()
            }
            other => other.to_owned(),
        })
        .collect();
    changed.then(|| words.join(" "))
}

/// The catalog, for mirroring: geometry from the meshes, counterparts by
/// name.
pub struct CatalogParts<'a> {
    catalog: &'a litor_parts::Catalog,
    by_name: HashMap<&'a str, PartId>,
}

impl<'a> CatalogParts<'a> {
    pub fn new(catalog: &'a litor_parts::Catalog) -> Self {
        let mut by_name = HashMap::new();
        for (id, _, description) in catalog.browse() {
            by_name.entry(description).or_insert(id);
        }
        Self { catalog, by_name }
    }
}

impl MirrorParts for CatalogParts<'_> {
    fn points(&self, part: PartId) -> Vec<Vec3> {
        self.catalog.mesh(part).vertices.iter().map(|v| Vec3::from(v.position)).collect()
    }

    fn counterpart(&self, part: PartId) -> Option<PartId> {
        let other = swap_handedness(self.catalog.description(part))?;
        self.by_name.get(other.as_str()).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use litor_model::{Model, StepId};

    /// 0: a box, symmetric every way. 1: a box with a lump on +X, symmetric
    /// only about Z. 2: an L, symmetric about nothing, whose counterpart is
    /// 3, the same L flipped in X. 4: an L with no counterpart.
    struct Parts;

    fn l_shape(sign: f32) -> Vec<Vec3> {
        vec![
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(10.0 * sign, 0.0, 0.0),
            Vec3::new(10.0 * sign, 0.0, 5.0),
            Vec3::new(0.0, 8.0, 0.0),
        ]
    }

    impl MirrorParts for Parts {
        fn points(&self, part: PartId) -> Vec<Vec3> {
            let corners = |x: f32| {
                let mut v = Vec::new();
                for sx in [-x, x] {
                    for sy in [0.0, 8.0] {
                        for sz in [-10.0, 10.0] {
                            v.push(Vec3::new(sx, sy, sz));
                        }
                    }
                }
                v
            };
            match part.0 {
                0 => corners(10.0),
                1 => {
                    let mut v = corners(10.0);
                    v.push(Vec3::new(20.0, 4.0, 0.0));
                    v
                }
                2 | 4 => l_shape(1.0),
                3 => l_shape(-1.0),
                _ => Vec::new(),
            }
        }
        fn counterpart(&self, part: PartId) -> Option<PartId> {
            match part.0 {
                2 => Some(PartId(3)),
                3 => Some(PartId(2)),
                _ => None,
            }
        }
    }

    fn one(part: u16, pos: Pos, orient: Orientation) -> (Model, PartInstanceId) {
        let mut m = Model::new();
        let id = m.allocate_id();
        m.insert(PartInstance::on_grid(id, PartId(part), 4, pos, orient, StepId::FIRST));
        (m, id)
    }

    #[test]
    fn a_symmetric_part_mirrors_onto_itself_turned() {
        let (m, id) = one(1, Pos::new(40, 0, 0), Orientation::IDENTITY);
        let out = mirror(&m, &Parts, &[id], 0, 0);
        let got = &out.parts[0];
        assert_eq!(got.how, How::Symmetric);
        assert_eq!(got.part, PartId(1));
        // The lump pointed +X; across the YZ plane it must point -X. Part 1
        // is symmetric only about Z, so that is a half turn about Y.
        let t = got.placement.transform();
        assert!((t.translation() - Vec3::new(-40.0, 0.0, 0.0)).length() < 1e-4);
        let lump = t.transform_point(Vec3::new(20.0, 4.0, 0.0));
        assert!((lump - Vec3::new(-60.0, 4.0, 0.0)).length() < 1e-4, "{lump:?}");
        assert!(matches!(got.placement, Placement::Grid { .. }), "still on the grid");
    }

    #[test]
    fn a_handed_part_becomes_its_counterpart() {
        let (m, id) = one(2, Pos::new(20, 0, 0), Orientation::IDENTITY);
        let out = mirror(&m, &Parts, &[id], 0, 0);
        assert_eq!(out.parts[0].how, How::Counterpart);
        assert_eq!(out.parts[0].part, PartId(3));
        // The counterpart, placed, covers exactly the mirror image of the
        // original's points.
        // The counterpart's own points are the original's flipped in X, and
        // each must land on the mirror image of the original point.
        let t = out.parts[0].placement.transform();
        for (orig, counter) in l_shape(1.0).iter().zip(l_shape(-1.0)) {
            let want = flip(*orig + Vec3::new(20.0, 0.0, 0.0), 0);
            let placed = t.transform_point(counter);
            assert!((placed - want).length() < 1e-4, "{placed:?} vs {want:?}");
        }
    }

    #[test]
    fn a_part_with_no_mirror_is_said_to_be_wrong() {
        let (m, id) = one(4, Pos::new(0, 0, 0), Orientation::IDENTITY);
        assert_eq!(mirror(&m, &Parts, &[id], 0, 0).count(How::Asymmetric), 1);
    }

    #[test]
    fn mirroring_twice_is_where_it_started() {
        for orient in Orientation::ALL {
            let (mut m, id) = one(1, Pos::new(30, 8, -50), orient);
            let once = mirror(&m, &Parts, &[id], 2, 10);
            m.get_mut(id).unwrap().placement = once.parts[0].placement;
            let twice = mirror(&m, &Parts, &[id], 2, 10);
            let (a, b) = (
                PartInstance::on_grid(id, PartId(1), 4, Pos::new(30, 8, -50), orient, StepId::FIRST),
                twice.parts[0].placement,
            );
            // Not necessarily the same orientation index — a symmetric part
            // has two that look alike — but the same shape in the same place.
            let pts = Parts.points(PartId(1));
            let ta = a.transform();
            let tb = b.transform();
            let set: HashSet<[i32; 3]> = pts.iter().map(|p| key(ta.transform_point(*p))).collect();
            assert!(pts.iter().all(|p| set.contains(&key(tb.transform_point(*p)))), "{orient:?}");
        }
    }

    #[test]
    fn a_plane_between_two_ldu_keeps_grid_parts_whole() {
        assert_eq!(plane_through(-10.0, 31.0), 21);
        let p = reflect(Placement::Grid { pos: Pos::new(0, 0, 0), orient: Orientation::IDENTITY }, 0, 21, 0);
        assert_eq!(p.grid().unwrap().0, Pos::new(21, 0, 0));
    }

    #[test]
    fn free_parts_mirror_with_a_proper_rotation() {
        let t = Transform::from_grid(Pos::new(5, 0, 0), Orientation::IDENTITY.yaw_cw());
        let mut t = t;
        t.cols[3] = [5.5, 1.0, 2.0];
        let out = reflect(Placement::Free(t), 0, 0, 2);
        let r = out.transform();
        let m = glam::Mat3::from_cols(r.cols[0].into(), r.cols[1].into(), r.cols[2].into());
        assert!((m.determinant() - 1.0).abs() < 1e-5);
        assert!((r.cols[3][0] + 5.5).abs() < 1e-5);
    }

    #[test]
    fn handedness_swaps_whole_words_only() {
        assert_eq!(swap_handedness("Wing 3 x 4 Left").as_deref(), Some("Wing 3 x 4 Right"));
        assert_eq!(swap_handedness("Wedge Plate 4 x 2 Right").as_deref(), Some("Wedge Plate 4 x 2 Left"));
        assert_eq!(swap_handedness("Brick 2 x 4"), None);
        assert_eq!(swap_handedness("Bright Light Orange"), None, "not inside a word");
    }
}
