//! How a model sits on a flat floor.
//!
//! The support polygon used to be the boxes of the parts whose box reached
//! the plate. On the bundled sample that was two tyres, standing for their
//! whole 40 x 44 LDU boxes, while the geometry says neither tyre is the
//! lowest thing on the model: two inverted tiles are, 2.2 LDU lower — the
//! feet were built at a slight angle, and an imported model is lifted onto
//! the plate by its boxes, not its faces. The verdict, "Unstable, 0.3 mm
//! outside", was the boxes' answer.
//!
//! A rigid model put down on a table does not balance on its boxes. It lands
//! on its lowest point and rocks, under its own weight, until three points
//! around its centre of mass hold it: down onto the floor about the point,
//! then about the edge, the centre of mass falling all the way. That is what
//! this does, with the parts' own faces, and it says how far the model had
//! to lean to get there. A model that needs to lean further than
//! [`LEAN_LIMIT`] does not stand as it was built; it falls over.

use glam::Vec3;

use crate::analyze::{convex_hull, signed_distance_to_polygon};

/// Points this close to the floor are on it, LDU: the tolerance two parts
/// touch within ([`crate::occupancy::NEAR_TOUCH`]).
pub const ON_FLOOR: f32 = crate::occupancy::NEAR_TOUCH;

/// The furthest a model may lean while it settles and still be standing,
/// degrees. A model built true leans by nothing; one built on feet a few
/// tenths of a millimetre uneven leans a degree or so, as the sample does.
/// Past this it is not settling onto its base, it is falling off it.
pub const LEAN_LIMIT: f32 = 5.0;

/// Where a model comes to rest.
#[derive(Debug, Clone, PartialEq)]
pub struct Settled {
    /// The points on the floor, world LDU, convex and counter-clockwise in
    /// (x, z).
    pub polygon: Vec<[f32; 2]>,
    /// Which of the given points' owners touch the floor, by index.
    pub owners: Vec<usize>,
    /// How far the floor is from level under the model, as built, degrees.
    pub lean_deg: f32,
    /// From the centre of mass, straight down the floor's normal, to the edge
    /// of `polygon`: positive inside. LDU.
    pub margin: f32,
    /// It leaned past [`LEAN_LIMIT`], or nothing caught it.
    pub falls: bool,
}

/// Settle `points` — the model's geometry near its bottom, each with the
/// index of what it belongs to — under a centre of mass at `com`. `None`
/// when there is nothing to stand on.
pub fn settle(points: &[(Vec3, usize)], com: Vec3) -> Option<Settled> {
    let lowest = points.iter().map(|(p, _)| p.y).fold(f32::INFINITY, f32::min);
    if !lowest.is_finite() {
        return None;
    }
    // The floor, in the model's frame: y = a x + b z + c.
    let (mut a, mut b, mut c) = (0.0f32, 0.0f32, lowest);
    let floor = |a: f32, b: f32, c: f32, p: Vec3| a * p.x + b * p.z + c;
    let lean = |a: f32, b: f32| (a * a + b * b).sqrt().atan().to_degrees();
    let mut last = None;
    // Each roll brings one more point down, and the model can only roll so
    // far before it leans past the limit; this is a bound, not a budget.
    for _ in 0..64 {
        let touching: Vec<&(Vec3, usize)> = points.iter().filter(|(p, _)| p.y - floor(a, b, c, *p) <= ON_FLOOR).collect();
        let mut flat: Vec<[f32; 2]> = touching.iter().map(|(p, _)| [p.x, p.z]).collect();
        let polygon = convex_hull(&mut flat);
        // The centre of mass, down the floor's normal onto it.
        let n = Vec3::new(-a, 1.0, -b).normalize();
        let height = (com.y - floor(a, b, c, com)) * n.y;
        let foot = com - n * height;
        let q = [foot.x, foot.z];
        let margin = if polygon.len() >= 3 { signed_distance_to_polygon(&polygon, q) } else { -nearest(&polygon, q).1 };
        let mut owners: Vec<usize> = touching.iter().map(|(_, o)| *o).collect();
        owners.sort_unstable();
        owners.dedup();
        let here = Settled { polygon: polygon.clone(), owners, lean_deg: lean(a, b), margin, falls: false };
        if margin > 0.0 {
            return Some(here);
        }
        // Roll about the edge or the corner nearest the centre of mass,
        // toward it, until the next point comes down.
        let (pivot, _) = nearest(&polygon, q);
        let w = {
            let d = Vec3::new(q[0] - pivot.0[0], 0.0, q[1] - pivot.0[1]);
            match pivot.1 {
                // Across the edge, toward the centre of mass.
                Some(e) => {
                    let along = Vec3::new(e[0] - pivot.0[0], 0.0, e[1] - pivot.0[1]).normalize_or_zero();
                    (d - along * d.dot(along)).normalize_or_zero()
                }
                None => d.normalize_or_zero(),
            }
        };
        if w == Vec3::ZERO {
            return Some(here);
        }
        let o = Vec3::new(pivot.0[0], 0.0, pivot.0[1]);
        let rise = points
            .iter()
            .filter_map(|(p, _)| {
                let across = (Vec3::new(p.x, 0.0, p.z) - o).dot(w);
                (across > 1e-3).then(|| ((p.y - floor(a, b, c, *p)) / across).max(0.0))
            })
            .fold(f32::INFINITY, f32::min);
        if !rise.is_finite() {
            return Some(Settled { falls: true, ..here });
        }
        a += rise * w.x;
        b += rise * w.z;
        c -= rise * w.dot(o);
        if lean(a, b) > LEAN_LIMIT {
            return Some(Settled { falls: true, ..here });
        }
        last = Some(here);
    }
    last.map(|s| Settled { falls: true, ..s })
}

/// The point of a convex polygon's boundary nearest `q`: the corner it is
/// at, and the other end of the edge when it is along one rather than at a
/// corner. With the distance.
fn nearest(polygon: &[[f32; 2]], q: [f32; 2]) -> (([f32; 2], Option<[f32; 2]>), f32) {
    let mut best = ((polygon.first().copied().unwrap_or(q), None), f32::INFINITY);
    let n = polygon.len();
    let dist = |p: [f32; 2]| ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2)).sqrt();
    for i in 0..n {
        let a = polygon[i];
        if dist(a) < best.1 {
            best = ((a, None), dist(a));
        }
        if n < 2 {
            continue;
        }
        let b = polygon[(i + 1) % n];
        let (ex, ez) = (b[0] - a[0], b[1] - a[1]);
        let len_sq = ex * ex + ez * ez;
        if len_sq < 1e-9 {
            continue;
        }
        let t = ((q[0] - a[0]) * ex + (q[1] - a[1]) * ez) / len_sq;
        if t > 1e-4 && t < 1.0 - 1e-4 {
            let p = [a[0] + ex * t, a[1] + ez * t];
            if dist(p) < best.1 - 1e-6 {
                best = ((a, Some(b)), dist(p));
            }
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A box's bottom corners, owned by `owner`.
    fn foot(lo: [f32; 2], hi: [f32; 2], y: f32, owner: usize) -> Vec<(Vec3, usize)> {
        vec![
            (Vec3::new(lo[0], y, lo[1]), owner),
            (Vec3::new(hi[0], y, lo[1]), owner),
            (Vec3::new(hi[0], y, hi[1]), owner),
            (Vec3::new(lo[0], y, hi[1]), owner),
        ]
    }

    #[test]
    fn a_level_base_stands_where_it_is() {
        let pts = foot([-20.0, -20.0], [20.0, 20.0], 0.0, 0);
        let s = settle(&pts, Vec3::new(5.0, 30.0, 0.0)).unwrap();
        assert_eq!(s.lean_deg, 0.0);
        assert!((s.margin - 15.0).abs() < 1e-4, "{}", s.margin);
        assert!(!s.falls);
        assert_eq!(s.polygon.len(), 4);
    }

    #[test]
    fn uneven_feet_rock_onto_the_next_point_down() {
        // Two feet, the one under the weight a hair higher: the model lands
        // on the low one and rocks back onto the other.
        let mut pts = foot([60.0, -20.0], [100.0, 20.0], 0.0, 0);
        pts.extend(foot([-60.0, -20.0], [-40.0, 20.0], 2.0, 1));
        let s = settle(&pts, Vec3::new(-30.0, 50.0, 0.0)).unwrap();
        assert!(!s.falls);
        assert_eq!(s.owners, vec![0, 1]);
        // About the near edge of the low foot, until the far edge of the other
        // comes down: 2 LDU in 120.
        assert!((s.lean_deg - (2.0f32 / 120.0).atan().to_degrees()).abs() < 1e-3, "{}", s.lean_deg);
        assert!(s.margin > 5.0, "inside, well clear of the edge: {}", s.margin);
    }

    #[test]
    fn weight_past_every_foot_falls_over() {
        let pts = foot([-20.0, -20.0], [20.0, 20.0], 0.0, 0);
        let s = settle(&pts, Vec3::new(40.0, 30.0, 0.0)).unwrap();
        assert!(s.falls);
        assert!(s.margin < -19.0, "{}", s.margin);
    }

    #[test]
    fn leaning_past_the_limit_is_falling() {
        // Something far out catches it, but only after a steep lean.
        let mut pts = foot([-20.0, -20.0], [20.0, 20.0], 0.0, 0);
        pts.extend(foot([60.0, -20.0], [80.0, 20.0], 30.0, 1));
        let s = settle(&pts, Vec3::new(30.0, 30.0, 0.0)).unwrap();
        assert!(s.falls, "{s:?}");
    }

    #[test]
    fn nothing_is_nothing() {
        assert!(settle(&[], Vec3::ZERO).is_none());
    }
}
