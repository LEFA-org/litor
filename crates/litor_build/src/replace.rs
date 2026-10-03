//! Replace: swap parts for another part, in the same place.
//!
//! The swap itself is [`crate::Workspace::replace_parts`]. This is the other
//! half — which parts are worth offering — ranked the way PRD §7 orders it:
//!
//! 1. **Connectors.** A replacement that keeps every stud and pin where the
//!    old part had one keeps every connection, and that is the question a
//!    builder replacing a part is really asking — without bringing dozens of
//!    connectors the old part never had.
//! 2. **Shape.** How much of the old part's box the new one fills, and how
//!    little it sticks out.
//! 3. **Category.** A brick for a brick.
//! 4. **Search.** What the builder typed decides the pool the rest rank.

use glam::Vec3;
use litor_ldraw::ConnectorKind;
use litor_model::PartId;

/// What ranking needs to know about one part.
#[derive(Debug, Clone, PartialEq)]
pub struct Shape {
    /// Kind, and where it is in part space.
    pub connectors: Vec<(ConnectorKind, Vec3)>,
    /// The geometry's box, in part space.
    pub bounds: (Vec3, Vec3),
    pub category: u16,
}

/// How well one part would stand in for another.
#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    pub part: PartId,
    /// Of the old part's connectors, how many the new part has in the same
    /// place and of the same kind.
    pub kept: usize,
    pub total: usize,
    /// How alike the two boxes are, 0 to 1.
    pub fit: f32,
    pub same_category: bool,
    pub score: f32,
}

impl Candidate {
    /// Connectors the old part had that the new one does not: connections
    /// the swap may break.
    pub fn lost(&self) -> usize {
        self.total - self.kept
    }
}

/// How close two connectors must be to count as the same one, in LDU. A
/// stud is 20 apart from its neighbour, so this cannot confuse two.
const SAME_PLACE: f32 = 1.0;

/// How many of `from`'s connectors `to` has, kind for kind and place for
/// place. Each of `to`'s is used once.
pub fn connectors_kept(from: &Shape, to: &Shape) -> usize {
    let mut used = vec![false; to.connectors.len()];
    let mut kept = 0;
    for (kind, at) in &from.connectors {
        let found = to
            .connectors
            .iter()
            .enumerate()
            .find(|(i, (k, p))| !used[*i] && k == kind && p.distance(*at) <= SAME_PLACE);
        if let Some((i, _)) = found {
            used[i] = true;
            kept += 1;
        }
    }
    kept
}

/// Intersection over union of two boxes.
pub fn box_fit(a: (Vec3, Vec3), b: (Vec3, Vec3)) -> f32 {
    let volume = |lo: Vec3, hi: Vec3| {
        let d = (hi - lo).max(Vec3::ZERO);
        d.x * d.y * d.z
    };
    let inter = volume(a.0.max(b.0), a.1.min(b.1));
    let union = volume(a.0, a.1) + volume(b.0, b.1) - inter;
    if union <= 0.0 { 0.0 } else { inter / union }
}

/// Rank `pool` as stand-ins for `from`, best first. `from` itself is left
/// out: replacing a part with itself is not a choice.
pub fn rank(from_part: PartId, from: &Shape, pool: &[(PartId, Shape)]) -> Vec<Candidate> {
    let mut out: Vec<Candidate> = pool
        .iter()
        .filter(|(id, _)| *id != from_part)
        .map(|(id, shape)| {
            let total = from.connectors.len();
            let kept = connectors_kept(from, shape);
            // A part with no connectors at all — a tile's smooth top is not
            // one, but a sticker is — is matched on shape alone.
            let connector_share = if total == 0 {
                if shape.connectors.is_empty() { 1.0 } else { 0.5 }
            } else {
                kept as f32 / total as f32
            };
            // Keeping the old connectors is not the whole story: a 9 x 9 plate
            // has every stud a 1 x 5 has, and seventy-six it does not need.
            // How alike the two sets are, both ways, keeps a far bigger part
            // from ranking first for having the small one's studs somewhere.
            let union = total + shape.connectors.len() - kept;
            let alike = if union == 0 { 1.0 } else { kept as f32 / union as f32 };
            let fit = box_fit(from.bounds, shape.bounds);
            let same_category = shape.category == from.category;
            let score = 0.4 * connector_share + 0.2 * alike + 0.3 * fit + if same_category { 0.1 } else { 0.0 };
            Candidate { part: *id, kept, total, fit, same_category, score }
        })
        .collect();
    out.sort_by(|a, b| b.score.total_cmp(&a.score).then(a.part.0.cmp(&b.part.0)));
    out
}

/// A catalog part's shape, for ranking.
pub fn shape_of(catalog: &litor_parts::Catalog, part: PartId) -> Shape {
    let mesh = catalog.mesh(part);
    let (lo, hi) = mesh.bounds();
    Shape {
        connectors: catalog.connectors(part).iter().map(|c| (c.kind, c.position)).collect(),
        bounds: (Vec3::from(lo), Vec3::from(hi)),
        category: catalog.category(part).0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn studs(n: usize) -> Vec<(ConnectorKind, Vec3)> {
        (0..n).map(|i| (ConnectorKind::Stud, Vec3::new(i as f32 * 20.0, 0.0, 0.0))).collect()
    }

    fn shape(connectors: Vec<(ConnectorKind, Vec3)>, len: f32, category: u16) -> Shape {
        Shape { connectors, bounds: (Vec3::ZERO, Vec3::new(len, 24.0, 20.0)), category }
    }

    #[test]
    fn kept_connectors_must_match_in_kind_and_place() {
        let from = shape(studs(4), 80.0, 0);
        assert_eq!(connectors_kept(&from, &shape(studs(4), 80.0, 0)), 4);
        assert_eq!(connectors_kept(&from, &shape(studs(2), 40.0, 0)), 2);
        let tubes = studs(4).into_iter().map(|(_, p)| (ConnectorKind::StudTube, p)).collect();
        assert_eq!(connectors_kept(&from, &shape(tubes, 80.0, 0)), 0, "a tube is not a stud");
        let moved = studs(4).into_iter().map(|(k, p)| (k, p + Vec3::X * 10.0)).collect();
        assert_eq!(connectors_kept(&from, &shape(moved, 80.0, 0)), 0, "half a stud over is elsewhere");
    }

    #[test]
    fn one_connector_is_not_counted_twice() {
        let from = Shape { connectors: vec![(ConnectorKind::Stud, Vec3::ZERO); 2], ..shape(vec![], 20.0, 0) };
        assert_eq!(connectors_kept(&from, &shape(studs(1), 20.0, 0)), 1);
    }

    #[test]
    fn the_part_that_keeps_every_connection_ranks_first() {
        let from = shape(studs(4), 80.0, 1);
        let pool = vec![
            (PartId(1), shape(studs(4), 80.0, 1)), // itself — left out
            (PartId(2), shape(studs(2), 40.0, 1)),
            (PartId(3), shape(studs(4), 80.0, 2)), // same studs, other category
            (PartId(4), shape(studs(4), 80.0, 1)),
        ];
        let ranked = rank(PartId(1), &from, &pool);
        assert_eq!(ranked.len(), 3);
        assert_eq!(ranked[0].part, PartId(4));
        assert_eq!(ranked[1].part, PartId(3), "connectors outrank category");
        assert_eq!(ranked[2].part, PartId(2));
        assert_eq!(ranked[2].lost(), 2);
    }

    #[test]
    fn a_much_bigger_part_with_the_same_studs_does_not_rank_first() {
        // A 1 x 5: five studs in a row. A 9 x 9 has those five and 76 more,
        // and is nothing like it; a 1 x 3 keeps three and is the same kind.
        let from = shape(studs(5), 100.0, 1);
        let mut nine: Vec<(ConnectorKind, Vec3)> = Vec::new();
        for x in 0..9 {
            for z in 0..9 {
                nine.push((ConnectorKind::Stud, Vec3::new(x as f32 * 20.0, 0.0, z as f32 * 20.0)));
            }
        }
        let big = Shape { connectors: nine, bounds: (Vec3::ZERO, Vec3::new(180.0, 8.0, 180.0)), category: 1 };
        let pool = vec![(PartId(2), big), (PartId(3), shape(studs(3), 60.0, 1))];
        let ranked = rank(PartId(1), &from, &pool);
        assert_eq!(ranked[0].part, PartId(3), "{ranked:?}");
    }

    #[test]
    fn identical_boxes_fit_and_disjoint_ones_do_not() {
        let a = (Vec3::ZERO, Vec3::splat(10.0));
        assert!((box_fit(a, a) - 1.0).abs() < 1e-6);
        assert_eq!(box_fit(a, (Vec3::splat(20.0), Vec3::splat(30.0))), 0.0);
        let half = (Vec3::ZERO, Vec3::new(5.0, 10.0, 10.0));
        assert!((box_fit(a, half) - 0.5).abs() < 1e-6);
    }
}
