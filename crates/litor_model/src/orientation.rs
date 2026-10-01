//! The 24 rotations that map the build grid onto itself.
//!
//! Yaw alone is not enough for a connection engine. A brick on a bracket faces
//! sideways; a Technic pin goes in horizontally; a tile can sit upside down
//! under an arch. All of those are ordinary building and none of them is a
//! quarter turn about Y.
//!
//! Every entry here is a signed permutation matrix — the entries are -1, 0 and
//! 1 — so rotating is exact. That is the property the whole editor rests on:
//! two parts either occupy the same cell or they do not, and no accumulation
//! of rounding can blur the answer.

use glam::{IVec3, Mat4, Vec3};
use serde::{Deserialize, Serialize};

use crate::Rotation;

/// Column-major 3×3, so `m[c * 3 + r]` is row `r` of column `c`.
type Mat3i = [i8; 9];

const fn mul(a: Mat3i, b: Mat3i) -> Mat3i {
    let mut out = [0i8; 9];
    let mut c = 0;
    while c < 3 {
        let mut r = 0;
        while r < 3 {
            out[c * 3 + r] = a[r] * b[c * 3] + a[3 + r] * b[c * 3 + 1] + a[6 + r] * b[c * 3 + 2];
            r += 1;
        }
        c += 1;
    }
    out
}

/// Quarter turns about +Y, the axis the build grid is stacked along.
const YAW: [Mat3i; 4] = [
    [1, 0, 0, 0, 1, 0, 0, 0, 1],
    [0, 0, -1, 0, 1, 0, 1, 0, 0],
    [-1, 0, 0, 0, 1, 0, 0, 0, -1],
    [0, 0, 1, 0, 1, 0, -1, 0, 0],
];

/// One rotation per direction the part's own up axis can end up pointing.
/// Every orientation is one of these followed by a yaw, which is also how a
/// builder describes one: "on its side, turned a quarter."
const BASE: [Mat3i; 6] = [
    [1, 0, 0, 0, 1, 0, 0, 0, 1],   // up → +Y
    [1, 0, 0, 0, 0, 1, 0, -1, 0],  // up → +Z
    [1, 0, 0, 0, -1, 0, 0, 0, -1], // up → -Y
    [1, 0, 0, 0, 0, -1, 0, 1, 0],  // up → -Z
    [0, 1, 0, -1, 0, 0, 0, 0, 1],  // up → -X
    [0, -1, 0, 1, 0, 0, 0, 0, 1],  // up → +X
];

const fn build_table() -> [Mat3i; 24] {
    let mut table = [[0i8; 9]; 24];
    let mut base = 0;
    while base < 6 {
        let mut yaw = 0;
        while yaw < 4 {
            table[base * 4 + yaw] = mul(BASE[base], YAW[yaw]);
            yaw += 1;
        }
        base += 1;
    }
    table
}

const TABLE: [Mat3i; 24] = build_table();

/// A rotation of the build grid onto itself.
///
/// Serialised as its index, so the table's order is part of the project file
/// format: append, never reorder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct Orientation(u8);

impl Orientation {
    pub const IDENTITY: Self = Self(0);

    pub const ALL: [Self; 24] = {
        let mut all = [Self(0); 24];
        let mut i = 0;
        while i < 24 {
            all[i] = Self(i as u8);
            i += 1;
        }
        all
    };

    /// The index into the table. Stable; see the note on the type.
    pub const fn index(self) -> u8 {
        self.0
    }

    /// From a stored index, rejecting one this build does not know.
    pub const fn from_index(index: u8) -> Option<Self> {
        if index < 24 { Some(Self(index)) } else { None }
    }

    /// The yaw-only orientations, which is all the grid editor used to have.
    pub const fn from_yaw(rot: Rotation) -> Self {
        Self(match rot {
            Rotation::Deg0 => 0,
            Rotation::Deg90 => 1,
            Rotation::Deg180 => 2,
            Rotation::Deg270 => 3,
        })
    }

    /// The yaw this is, if it is one — upright parts still have a simple name.
    pub const fn yaw(self) -> Option<Rotation> {
        match self.0 {
            0 => Some(Rotation::Deg0),
            1 => Some(Rotation::Deg90),
            2 => Some(Rotation::Deg180),
            3 => Some(Rotation::Deg270),
            _ => None,
        }
    }

    pub const fn matrix(self) -> Mat3i {
        TABLE[self.0 as usize]
    }

    /// Rotate a lattice vector. Exact: no floating point is involved.
    pub fn apply(self, v: IVec3) -> IVec3 {
        let m = self.matrix();
        IVec3::new(
            m[0] as i32 * v.x + m[3] as i32 * v.y + m[6] as i32 * v.z,
            m[1] as i32 * v.x + m[4] as i32 * v.y + m[7] as i32 * v.z,
            m[2] as i32 * v.x + m[5] as i32 * v.y + m[8] as i32 * v.z,
        )
    }

    pub fn apply_f32(self, v: Vec3) -> Vec3 {
        let m = self.matrix();
        Vec3::new(
            m[0] as f32 * v.x + m[3] as f32 * v.y + m[6] as f32 * v.z,
            m[1] as f32 * v.x + m[4] as f32 * v.y + m[7] as f32 * v.z,
            m[2] as f32 * v.x + m[5] as f32 * v.y + m[8] as f32 * v.z,
        )
    }

    pub fn to_mat4(self) -> Mat4 {
        let m = self.matrix();
        Mat4::from_cols_array(&[
            m[0] as f32, m[1] as f32, m[2] as f32, 0.0, //
            m[3] as f32, m[4] as f32, m[5] as f32, 0.0, //
            m[6] as f32, m[7] as f32, m[8] as f32, 0.0, //
            0.0, 0.0, 0.0, 1.0,
        ])
    }

    /// `self` after `other` — the rotation that applies `other` first.
    pub fn compose(self, other: Self) -> Self {
        Self::from_matrix(mul(self.matrix(), other.matrix()))
            .expect("the 24 rotations are closed under composition")
    }

    pub fn inverse(self) -> Self {
        // A rotation matrix's inverse is its transpose, and the transpose of a
        // signed permutation is another one, so it is always in the table.
        let m = self.matrix();
        Self::from_matrix([m[0], m[3], m[6], m[1], m[4], m[7], m[2], m[5], m[8]])
            .expect("the transpose of a table entry is a table entry")
    }

    /// A quarter turn about world +Y, which is what the `R` key does.
    pub fn yaw_cw(self) -> Self {
        Self(1).compose(self)
    }

    pub fn yaw_ccw(self) -> Self {
        Self(3).compose(self)
    }

    /// Which way the part's own up axis points, as a lattice direction.
    pub fn up(self) -> IVec3 {
        self.apply(IVec3::Y)
    }

    /// The table entry with this column-major matrix, if it is a lattice
    /// rotation at all — a mirror image is not.
    pub fn from_matrix(m: [i8; 9]) -> Option<Self> {
        TABLE.iter().position(|t| *t == m).map(|i| Self(i as u8))
    }

    /// Human-readable, in the terms a builder would use.
    pub fn label(self) -> String {
        if let Some(yaw) = self.yaw() {
            return yaw.label().to_owned();
        }
        let up = self.up();
        let face = match (up.x, up.y, up.z) {
            (0, 1, 0) => "up",
            (0, -1, 0) => "inverted",
            (1, 0, 0) => "+X up",
            (-1, 0, 0) => "-X up",
            (0, 0, 1) => "+Z up",
            _ => "-Z up",
        };
        format!("{face} · {}°", (self.0 % 4) as u32 * 90)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is_signed_permutation(m: Mat3i) -> bool {
        let nonzero = |slice: [i8; 3]| slice.iter().filter(|v| **v != 0).count() == 1;
        let ones = m.iter().all(|v| (-1..=1).contains(v));
        let cols = (0..3).all(|c| nonzero([m[c * 3], m[c * 3 + 1], m[c * 3 + 2]]));
        let rows = (0..3).all(|r| nonzero([m[r], m[3 + r], m[6 + r]]));
        ones && cols && rows
    }

    fn det(m: Mat3i) -> i32 {
        let v = |i: usize| m[i] as i32;
        v(0) * (v(4) * v(8) - v(5) * v(7)) - v(3) * (v(1) * v(8) - v(2) * v(7))
            + v(6) * (v(1) * v(5) - v(2) * v(4))
    }

    #[test]
    fn there_are_twenty_four_distinct_rotations() {
        let mut seen = std::collections::HashSet::new();
        for o in Orientation::ALL {
            assert!(seen.insert(o.matrix()), "duplicate matrix at index {}", o.index());
        }
        assert_eq!(seen.len(), 24);
    }

    #[test]
    fn every_entry_is_a_rotation_and_not_a_reflection() {
        for o in Orientation::ALL {
            assert!(is_signed_permutation(o.matrix()), "{} is not a lattice map", o.index());
            // A determinant of -1 would be a mirror image: a part that cannot
            // exist, however plausible the matrix looks.
            assert_eq!(det(o.matrix()), 1, "{} is a reflection", o.index());
        }
    }

    #[test]
    fn composition_never_leaves_the_set() {
        for a in Orientation::ALL {
            for b in Orientation::ALL {
                let c = a.compose(b);
                // Composing must agree with composing the matrices directly.
                assert_eq!(c.matrix(), mul(a.matrix(), b.matrix()));
            }
        }
    }

    #[test]
    fn every_rotation_has_an_inverse_that_undoes_it() {
        for o in Orientation::ALL {
            assert_eq!(o.compose(o.inverse()), Orientation::IDENTITY);
            assert_eq!(o.inverse().compose(o), Orientation::IDENTITY);
        }
    }

    #[test]
    fn four_yaws_return_to_the_start() {
        let mut o = Orientation::IDENTITY;
        for _ in 0..4 {
            o = o.yaw_cw();
        }
        assert_eq!(o, Orientation::IDENTITY);

        // And the yaw-only subset is exactly the old four-way rotation.
        for rot in Rotation::ALL {
            let o = Orientation::from_yaw(rot);
            assert_eq!(o.yaw(), Some(rot));
            assert_eq!(o.up(), IVec3::Y, "a yaw keeps the part upright");
        }
    }

    #[test]
    fn a_yaw_matches_the_angle_it_claims_to_be() {
        // The float path the renderer uses and the integer path the editor
        // uses have to agree, or a part will be drawn where it is not.
        for rot in Rotation::ALL {
            let o = Orientation::from_yaw(rot);
            let (sin, cos) = rot.radians().sin_cos();
            let expected = Vec3::new(cos, 0.0, -sin);
            let got = o.apply_f32(Vec3::X);
            assert!((got - expected).length() < 1e-6, "{rot:?}: {got} vs {expected}");
        }
    }

    #[test]
    fn the_six_faces_can_all_be_turned_upward() {
        let ups: std::collections::HashSet<IVec3> =
            Orientation::ALL.iter().map(|o| o.up()).collect();
        assert_eq!(ups.len(), 6, "every face of the part can end up on top");
        // Four rotations share each up direction: the rolls about it.
        for up in ups {
            let count = Orientation::ALL.iter().filter(|o| o.up() == up).count();
            assert_eq!(count, 4, "{up} should have four rolls");
        }
    }

    #[test]
    fn a_sideways_brick_turns_its_height_into_depth() {
        // The thing yaw could never express. A 1x1 brick is 20 x 24 x 20 LDU;
        // laid on its side it is 20 x 20 x 24, which is not a whole number of
        // plates or studs in the old grid — the reason the model had to move
        // to LDU before any of this could be represented.
        let on_its_side = Orientation::ALL
            .iter()
            .find(|o| o.up() == IVec3::Z)
            .copied()
            .expect("some rotation lays a part on its side");
        assert_eq!(on_its_side.apply(IVec3::new(20, 24, 20)).abs(), IVec3::new(20, 20, 24));
    }

    #[test]
    fn an_index_outside_the_table_is_rejected() {
        assert!(Orientation::from_index(23).is_some());
        assert!(Orientation::from_index(24).is_none(), "a stored index must be validated");
    }
}
