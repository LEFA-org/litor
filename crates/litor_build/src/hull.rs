//! Convex shapes, and whether two of them meet.
//!
//! The collision index compares boxes, and a box is a poor stand-in for a
//! ball joint, a Technic pin or a curved slope: on the shipped sample, two
//! thirds of the box overlaps were between parts that do not touch. The
//! convex hull of a part's body is a much closer fit, and whether two hulls
//! meet is the GJK test — which needs nothing of a hull but its *support
//! point* in a direction, so the hull is never built: the support of a
//! point set is just its farthest point.

use glam::{Mat3, Vec3};

/// A part's body as points in part space, pulled in by a margin so that two
/// parts that only touch — which is what building is — do not count as
/// meeting.
#[derive(Debug, Clone, Default)]
pub struct Shape {
    pub points: Vec<Vec3>,
}

impl Shape {
    /// The points, moved `margin` LDU toward their centre.
    pub fn shrunk(points: &[Vec3], margin: f32) -> Self {
        if points.is_empty() {
            return Self::default();
        }
        let centre = points.iter().copied().sum::<Vec3>() / points.len() as f32;
        let points = points
            .iter()
            .map(|p| {
                let d = *p - centre;
                let len = d.length();
                if len <= margin { centre } else { centre + d * ((len - margin) / len) }
            })
            .collect();
        Self { points }
    }
}

/// A shape placed in the world.
#[derive(Clone, Copy)]
pub struct Placed<'a> {
    pub shape: &'a Shape,
    pub rotation: Mat3,
    pub translation: Vec3,
}

impl Placed<'_> {
    fn support(&self, dir: Vec3) -> Vec3 {
        // Into part space, find the farthest point, and back out.
        let local = self.rotation.transpose() * dir;
        let best = self
            .shape
            .points
            .iter()
            .copied()
            .max_by(|a, b| a.dot(local).total_cmp(&b.dot(local)))
            .unwrap_or(Vec3::ZERO);
        self.rotation * best + self.translation
    }
}

fn support(a: &Placed, b: &Placed, dir: Vec3) -> Vec3 {
    a.support(dir) - b.support(-dir)
}

/// Whether two convex shapes share any point.
///
/// GJK: walk a simplex of the Minkowski difference toward the origin; the
/// shapes meet exactly when the difference contains it. Bounded, so a
/// degenerate shape cannot spin here — and an empty shape meets nothing.
pub fn intersects(a: &Placed, b: &Placed) -> bool {
    if a.shape.points.is_empty() || b.shape.points.is_empty() {
        return false;
    }
    let mut dir = (b.translation - a.translation).normalize_or(Vec3::X);
    let first = support(a, b, dir);
    let mut simplex: Vec<Vec3> = vec![first];
    dir = -first;
    for _ in 0..64 {
        if dir.length_squared() < 1e-12 {
            return true;
        }
        let p = support(a, b, dir);
        if p.dot(dir) < 0.0 {
            return false;
        }
        simplex.push(p);
        if next(&mut simplex, &mut dir) {
            return true;
        }
    }
    // Did not converge: the shapes are touching to within rounding.
    true
}

/// Reduce the simplex to the feature nearest the origin and point `dir` at
/// it. Returns whether the origin is enclosed.
fn next(simplex: &mut Vec<Vec3>, dir: &mut Vec3) -> bool {
    match simplex.len() {
        2 => {
            let (b, a) = (simplex[0], simplex[1]);
            let ab = b - a;
            let ao = -a;
            if ab.dot(ao) > 0.0 {
                *dir = ab.cross(ao).cross(ab);
                if dir.length_squared() < 1e-12 {
                    // The origin is on the line.
                    return true;
                }
            } else {
                *simplex = vec![a];
                *dir = ao;
            }
            false
        }
        3 => {
            let (c, b, a) = (simplex[0], simplex[1], simplex[2]);
            let (ab, ac, ao) = (b - a, c - a, -a);
            let abc = ab.cross(ac);
            if abc.cross(ac).dot(ao) > 0.0 {
                if ac.dot(ao) > 0.0 {
                    *simplex = vec![c, a];
                    *dir = ac.cross(ao).cross(ac);
                } else {
                    *simplex = vec![b, a];
                    return next(simplex, dir);
                }
            } else if ab.cross(abc).dot(ao) > 0.0 {
                *simplex = vec![b, a];
                return next(simplex, dir);
            } else if abc.dot(ao) > 0.0 {
                *dir = abc;
            } else if abc.dot(ao) < 0.0 {
                *simplex = vec![b, c, a];
                *dir = -abc;
            } else {
                // The origin is in the triangle's plane, inside it.
                return true;
            }
            false
        }
        4 => {
            let (d, c, b, a) = (simplex[0], simplex[1], simplex[2], simplex[3]);
            let (ab, ac, ad, ao) = (b - a, c - a, d - a, -a);
            let (abc, acd, adb) = (ab.cross(ac), ac.cross(ad), ad.cross(ab));
            if abc.dot(ao) > 0.0 {
                *simplex = vec![c, b, a];
                return next(simplex, dir);
            }
            if acd.dot(ao) > 0.0 {
                *simplex = vec![d, c, a];
                return next(simplex, dir);
            }
            if adb.dot(ao) > 0.0 {
                *simplex = vec![b, d, a];
                return next(simplex, dir);
            }
            true
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cube(half: f32) -> Shape {
        let mut points = Vec::new();
        for x in [-half, half] {
            for y in [-half, half] {
                for z in [-half, half] {
                    points.push(Vec3::new(x, y, z));
                }
            }
        }
        Shape { points }
    }

    fn at(shape: &Shape, x: f32, yaw: f32) -> Placed<'_> {
        Placed { shape, rotation: Mat3::from_rotation_y(yaw.to_radians()), translation: Vec3::new(x, 0.0, 0.0) }
    }

    #[test]
    fn overlapping_cubes_meet_and_separate_ones_do_not() {
        let c = cube(10.0);
        assert!(intersects(&at(&c, 0.0, 0.0), &at(&c, 15.0, 0.0)));
        assert!(!intersects(&at(&c, 0.0, 0.0), &at(&c, 25.0, 0.0)));
        // Turned 45°, a cube reaches 14.1 along X: 22 apart still meets,
        // 26 apart does not.
        assert!(intersects(&at(&c, 0.0, 0.0), &at(&c, 22.0, 45.0)));
        assert!(!intersects(&at(&c, 0.0, 0.0), &at(&c, 26.0, 45.0)));
    }

    #[test]
    fn touching_faces_do_not_meet_once_shrunk() {
        let raw = cube(10.0);
        let c = Shape::shrunk(&raw.points, 0.5);
        assert!(!intersects(&at(&c, 0.0, 0.0), &at(&c, 20.0, 0.0)), "stacked, side by side");
        assert!(intersects(&at(&c, 0.0, 0.0), &at(&c, 18.0, 0.0)), "two LDU in is in");
    }

    #[test]
    fn an_empty_shape_meets_nothing() {
        let c = cube(10.0);
        let empty = Shape::default();
        assert!(!intersects(&at(&c, 0.0, 0.0), &at(&empty, 0.0, 0.0)));
    }

    #[test]
    fn a_shape_inside_another_meets_it() {
        let big = cube(20.0);
        let small = cube(2.0);
        assert!(intersects(&at(&big, 0.0, 0.0), &at(&small, 3.0, 30.0)));
    }
}
