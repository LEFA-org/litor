//! Turning a part by any angle, about any axis, without drift.
//!
//! The lattice's own turns ([`litor_model::Orientation`]) are exact because
//! they are signed permutations. Arbitrary angles cannot be, but they need
//! not wander either. Three rules keep repeated turns honest:
//!
//! * **Worked in `f64`, from a rotation built exactly where it can be.** A
//!   quarter turn about a lattice axis is a signed permutation, and is built
//!   as one: `cos 90°` is 0, not `6e-17`. Applying it to a free part moves
//!   its numbers about without rounding any of them, so four quarter turns
//!   give back the very bits they started from.
//! * **Kept a rotation.** The result is orthonormalised before it is stored,
//!   so rounding can never grow into a scale or a shear.
//! * **Put back on the grid when it lands there.** A turn that comes out a
//!   lattice rotation at whole LDU is a grid placement again
//!   ([`Placement::from_transform`]), so a grid part turned 360°/n, n times,
//!   is exactly where it began.
//!
//! A turn about the part's own origin leaves its position alone — not
//! recomputed, the same numbers — which is the other half of not drifting.

use glam::{DMat3, DQuat, DVec3, EulerRot, Vec3};
use litor_model::{Placement, Transform};

/// Which axes a turn or a move is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum Space {
    /// The model's: X across, Y up, Z across.
    #[default]
    World,
    /// The part's own, as it is turned now. A brick on its side turns
    /// about its own up, which is no longer the world's.
    Local,
}

/// A part's rotation as a 3×3 in `f64`.
fn rotation_of(t: &Transform) -> DMat3 {
    let col = |k: usize| Vec3::from(t.cols[k]).as_dvec3();
    DMat3::from_cols(col(0), col(1), col(2))
}

/// Entries within a hair of -1, 0 or 1 made exactly that, so a rotation that
/// is a lattice turn is one.
fn snapped(m: DMat3) -> DMat3 {
    let s = |v: f64| {
        let r = v.round();
        if (v - r).abs() < 1e-12 { r } else { v }
    };
    DMat3::from_cols(
        DVec3::new(s(m.x_axis.x), s(m.x_axis.y), s(m.x_axis.z)),
        DVec3::new(s(m.y_axis.x), s(m.y_axis.y), s(m.y_axis.z)),
        DVec3::new(s(m.z_axis.x), s(m.z_axis.y), s(m.z_axis.z)),
    )
}

/// A turn of `radians` about `axis`, right-handed — about +Y, positive is
/// [`litor_model::Orientation::yaw_cw`]. Exact when it is a lattice turn.
pub fn rotation(axis: DVec3, radians: f64) -> DMat3 {
    snapped(DMat3::from_axis_angle(axis.normalize_or(DVec3::Y), radians))
}

/// Gram-Schmidt: the nearest thing to `m` that is a rotation, keeping its
/// first column's direction. A no-op, to the bit, on a signed permutation.
fn orthonormal(m: DMat3) -> DMat3 {
    let x = m.x_axis.normalize_or(DVec3::X);
    let y = (m.y_axis - x * x.dot(m.y_axis)).normalize_or(DVec3::Y);
    let z = x.cross(y);
    snapped(DMat3::from_cols(x, y, z))
}

/// A rotation and a translation as a placement: back on the grid when they
/// are a lattice turn at whole LDU.
fn placed(r: DMat3, translation: [f32; 3]) -> Placement {
    // Only when it has wandered: a free part's numbers, permuted by a quarter
    // turn, are already as orthonormal as `f32` can say, and normalising
    // them again would move their last bits — drift, of the kind this
    // module is here to stop.
    let off = (r.transpose() * r - DMat3::IDENTITY).to_cols_array().iter().fold(0.0f64, |a, v| a.max(v.abs()));
    let r = if off > 1e-6 { orthonormal(r) } else { snapped(r) };
    let col = |v: DVec3| [v.x as f32, v.y as f32, v.z as f32];
    Placement::from_transform(Transform { cols: [col(r.x_axis), col(r.y_axis), col(r.z_axis), translation] })
}

/// One of the three axes, in `space`, for a part placed at `was`.
pub fn axis_of(was: &Placement, axis: usize, space: Space) -> DVec3 {
    let unit = [DVec3::X, DVec3::Y, DVec3::Z][axis.min(2)];
    match space {
        Space::World => unit,
        Space::Local => (rotation_of(&was.transform()) * unit).normalize_or(unit),
    }
}

/// `was` turned by `degrees` about one of its own axes or the world's,
/// through its own origin. Its position is left exactly as it was.
pub fn turned(was: Placement, axis: usize, degrees: f64, space: Space) -> Placement {
    let t = was.transform();
    let m = rotation_of(&t);
    let unit = [DVec3::X, DVec3::Y, DVec3::Z][axis.min(2)];
    let r = rotation(unit, degrees.to_radians());
    // About a world axis the turn comes first in the product; about the
    // part's own, last — the same turn, seen from the part.
    let out = match space {
        Space::World => r * m,
        Space::Local => m * r,
    };
    placed(out, t.cols[3])
}

/// `was` turned by `radians` about the line through `pivot` along `axis`.
pub fn turned_about(was: Placement, pivot: Vec3, axis: Vec3, radians: f64) -> Placement {
    let t = was.transform();
    let r = rotation(axis.as_dvec3(), radians);
    let p = pivot.as_dvec3();
    let at = p + r * (t.translation().as_dvec3() - p);
    placed(r * rotation_of(&t), [at.x as f32, at.y as f32, at.z as f32])
}

/// A part's rotation as three angles in degrees, X then Y then Z, each in
/// (-180, 180]. What the inspector shows, and what [`with_angles`] takes.
pub fn angles(was: &Placement) -> [f64; 3] {
    let q = DQuat::from_mat3(&orthonormal(rotation_of(&was.transform())));
    let (x, y, z) = q.to_euler(EulerRot::XYZ);
    // Tidy: a hair off a whole degree is that degree, and -180 reads 180.
    [x, y, z].map(|a| {
        let d = a.to_degrees();
        let r = (d * 1e6).round() / 1e6;
        // `+ 0.0` makes a -0 a 0, which is what a field should say.
        if r <= -180.0 { r + 360.0 } else { r + 0.0 }
    })
}

/// `was` with its rotation set to these angles (see [`angles`]), its
/// position left exactly as it was.
pub fn with_angles(was: Placement, degrees: [f64; 3]) -> Placement {
    let t = was.transform();
    // Built from three exact turns rather than one quaternion, so that whole
    // quarter turns come out a lattice rotation to the bit.
    let r = rotation(DVec3::X, degrees[0].to_radians())
        * rotation(DVec3::Y, degrees[1].to_radians())
        * rotation(DVec3::Z, degrees[2].to_radians());
    placed(r, t.cols[3])
}

#[cfg(test)]
mod tests {
    use litor_model::{Orientation, Pos};

    use super::*;

    fn grid() -> Placement {
        Placement::Grid { pos: Pos::new(40, -24, 20), orient: Orientation::IDENTITY.yaw_cw() }
    }

    /// A part an import left at 15° and a third of an LDU off the lattice.
    fn free() -> Placement {
        let t = Transform::from_grid(Pos::new(0, 0, 0), Orientation::IDENTITY);
        match turned_about(Placement::Free(t), Vec3::ZERO, Vec3::Y, 15f64.to_radians()) {
            Placement::Free(t) => Placement::Free(t.translated(Vec3::new(10.333, -8.0, 3.667))),
            grid => panic!("15° is not on the grid: {grid:?}"),
        }
    }

    #[test]
    fn four_quarter_turns_come_home_to_the_bit() {
        for start in [grid(), free()] {
            for space in [Space::World, Space::Local] {
                for axis in 0..3 {
                    let mut p = start;
                    for _ in 0..4 {
                        p = turned(p, axis, 90.0, space);
                    }
                    assert_eq!(p, start, "axis {axis}, {space:?}");
                    // And back the other way.
                    for _ in 0..4 {
                        p = turned(p, axis, -90.0, space);
                    }
                    assert_eq!(p, start);
                }
            }
        }
    }

    #[test]
    fn a_whole_turn_in_n_steps_comes_home() {
        for n in [3, 5, 7, 12, 24, 36, 360] {
            let step = 360.0 / n as f64;
            for axis in 0..3 {
                // On the grid: exactly, back on the grid.
                let mut p = grid();
                for _ in 0..n {
                    p = turned(p, axis, step, Space::Local);
                }
                assert_eq!(p, grid(), "{n} steps about axis {axis}");

                // Off it: where it was, to well under a thousandth of an LDU
                // and with its position untouched.
                let start = free();
                let mut p = start;
                for _ in 0..n {
                    p = turned(p, axis, step, Space::World);
                }
                assert!(p.transform().approx_eq(&start.transform(), 1e-4), "{n} steps about axis {axis}");
                assert_eq!(p.transform().cols[3], start.transform().cols[3], "the position never moved");
            }
        }
    }

    #[test]
    fn a_turn_about_a_pivot_comes_home_too() {
        let pivot = Vec3::new(20.0, 0.0, -20.0);
        let mut p = grid();
        for _ in 0..8 {
            p = turned_about(p, pivot, Vec3::X, 45f64.to_radians());
        }
        assert_eq!(p, grid());
    }

    #[test]
    fn local_and_world_differ_once_the_part_is_turned() {
        // A brick on its side: its own Y is the world's X (or −X).
        let side = turned(grid(), 2, 90.0, Space::World);
        let local = axis_of(&side, 1, Space::Local);
        assert!((local.abs() - DVec3::X).length() < 1e-12, "{local}");
        let a = turned(side, 1, 90.0, Space::Local);
        let b = turned(side, 1, 90.0, Space::World);
        assert_ne!(a, b);
        // About its own up, the brick spins in place on its side: its up
        // does not move.
        assert!((axis_of(&a, 1, Space::Local) - local).length() < 1e-12);
    }

    #[test]
    fn angles_read_back_what_was_set() {
        for set in [[0.0, 90.0, 0.0], [30.0, 0.0, 0.0], [12.5, -40.0, 75.0], [0.0, 0.0, 180.0], [-90.0, 45.0, 10.0]] {
            let p = with_angles(grid(), set);
            let got = angles(&p);
            for k in 0..3 {
                assert!((got[k] - set[k]).abs() < 1e-3, "{set:?} read {got:?}");
            }
            assert_eq!(p.transform().cols[3], grid().transform().cols[3], "position left alone");
        }
        // Whole quarter turns are a grid placement again.
        assert!(matches!(with_angles(grid(), [0.0, 90.0, 0.0]), Placement::Grid { .. }));
        assert_eq!(with_angles(grid(), angles(&grid())), grid(), "reading and setting changes nothing");
    }

    #[test]
    fn a_positive_turn_about_y_is_the_lattice_clockwise_turn() {
        let up = Placement::Grid { pos: Pos::new(0, 0, 0), orient: Orientation::IDENTITY };
        assert_eq!(
            turned(up, 1, 90.0, Space::World),
            Placement::Grid { pos: Pos::new(0, 0, 0), orient: Orientation::IDENTITY.yaw_cw() }
        );
    }
}
