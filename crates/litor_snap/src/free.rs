//! Turns that are not among the lattice's 24: a part whose own pin, axle or
//! hole runs off its axes, turned so that it runs along a line of the model.
//!
//! The pneumatic valves have their axle at 30 degrees to the part, the palm
//! tree's base at 15, a Constraction shield holder's at 25: no lattice
//! rotation puts such an axle along the hole a builder points at, so the
//! engine, which only tries the lattice, found nothing for them. For a part
//! like that the rotation that does is worked out from the two lines: the
//! shortest turn of the connector's axis onto the target's, and the rolls
//! about the target a quarter apart, as the lattice has them.
//!
//! The turn is exact for that joint — the connector's axis is the target's to
//! float error — and not for the rest of the part, which lands wherever it
//! does; what else seats, the engine counts as it does for any turn. A part
//! with all its connectors on its axes never has one: nothing here is asked.

use glam::{Mat3, Quat, Vec3};
use litor_model::Orientation;

use crate::engine::{AIM_LDU, LocalSocket};
use crate::technic;

/// One way the part is turned: one of the lattice's 24, or a rotation of
/// its own.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Turn {
    /// The lattice rotation — the turn itself, or the nearest of them to
    /// the free one, for whoever can only say one of the 24.
    pub lattice: Orientation,
    pub free: Option<Mat3>,
}

impl Turn {
    pub fn of(lattice: Orientation) -> Self {
        Self { lattice, free: None }
    }

    pub fn apply(&self, v: Vec3) -> Vec3 {
        match self.free {
            Some(m) => m * v,
            None => self.lattice.apply_f32(v),
        }
    }
}

/// How far from running along a coordinate axis a direction is to be one that
/// no lattice rotation puts along a line of the lattice: the cosine to the
/// nearest axis, under which it is off them. A degree and a half.
const OFF_AXIS: f32 = 0.9997;

/// How many turns of its own a part is tried in at most: the work of a
/// lattice's 24 is a hover's, and these come on top of them.
const MOST: usize = 48;

/// Whether a direction is along one of the three coordinate axes.
fn on_an_axis(v: Vec3) -> bool {
    let a = v.abs();
    a.max_element() >= OFF_AXIS
}

/// The turns of the part's own that make a pin, an axle or a hole of it that
/// is off its axes run along a line of `targets` the pointer is on.
pub(crate) fn turns(local: &[LocalSocket], targets: &technic::Lines<u32>, pointer: &technic::Pointer<'_>) -> Vec<Turn> {
    let mut mine: Vec<Vec3> = Vec::new();
    for s in local.iter().filter(|s| technic::is_technic(s.kind)) {
        let axis = s.axis.normalize_or_zero();
        if axis != Vec3::ZERO && !on_an_axis(axis) && !mine.iter().any(|m| m.dot(axis).abs() > 0.9999) {
            mine.push(axis);
        }
    }
    if mine.is_empty() {
        return Vec::new();
    }
    let mut theirs: Vec<Vec3> = Vec::new();
    for axis in technic::axes_pointed_at(targets, pointer, AIM_LDU) {
        if !theirs.iter().any(|t| t.dot(axis).abs() > 0.9999) {
            theirs.push(axis);
        }
    }
    let mut out: Vec<Turn> = Vec::new();
    for a in &mine {
        for t in &theirs {
            for sign in [1.0, -1.0] {
                let onto = *t * sign;
                let first = Quat::from_rotation_arc(*a, onto);
                for roll in 0..4 {
                    let turn = Quat::from_axis_angle(onto, roll as f32 * std::f32::consts::FRAC_PI_2) * first;
                    let m = Mat3::from_quat(turn.normalize());
                    // A lattice rotation is tried already, and a turn of this
                    // one already made is the same.
                    if lattice_of(m).is_some() || out.iter().any(|o| o.free.is_some_and(|f| same(f, m))) {
                        continue;
                    }
                    if out.len() >= MOST {
                        return out;
                    }
                    out.push(Turn { lattice: nearest(m), free: Some(m) });
                }
            }
        }
    }
    out
}

/// The lattice rotation `m` is, when it is one.
fn lattice_of(m: Mat3) -> Option<Orientation> {
    Orientation::ALL.into_iter().find(|o| same(Mat3::from_cols(o.apply_f32(Vec3::X), o.apply_f32(Vec3::Y), o.apply_f32(Vec3::Z)), m))
}

/// The lattice rotation that turns the part least from `m`.
fn nearest(m: Mat3) -> Orientation {
    let agree = |o: &Orientation| [Vec3::X, Vec3::Y, Vec3::Z].iter().map(|e| o.apply_f32(*e).dot(m * *e)).sum::<f32>();
    Orientation::ALL.into_iter().max_by(|a, b| agree(a).total_cmp(&agree(b))).unwrap_or(Orientation::IDENTITY)
}

fn same(a: Mat3, b: Mat3) -> bool {
    a.to_cols_array().iter().zip(b.to_cols_array()).all(|(x, y)| (x - y).abs() < 1e-3)
}

#[cfg(test)]
mod tests {
    use super::*;
    use litor_ldraw::ConnectorKind;

    #[test]
    fn a_direction_off_the_axes_is_known() {
        assert!(on_an_axis(Vec3::Y));
        assert!(on_an_axis(Vec3::new(0.01, -1.0, 0.0).normalize()));
        assert!(!on_an_axis(Vec3::new(0.0, 0.5, 0.866).normalize()));
        assert!(!on_an_axis(Vec3::new(1.0, 1.0, 0.0).normalize()));
    }

    fn socket(kind: ConnectorKind, pos: Vec3, axis: Vec3) -> LocalSocket {
        LocalSocket { kind, pos, axis, depth: 0.0, middle: 0.0 }
    }

    /// A hub with its cross along Z, and the pointer on its mouth from a slant.
    fn hub() -> (crate::index::Index, crate::engine::Params, Vec3) {
        let mut index = crate::index::Index::new();
        index.insert(crate::index::Socket::new(litor_model::PartInstanceId(1), ConnectorKind::AxleHole, Vec3::ZERO, Vec3::Z).with_hole(16.0, 0.0));
        let eye = Vec3::new(70.0, 90.0, -220.0);
        let mouth = Vec3::new(0.0, 0.0, -8.0);
        let params = crate::engine::Params { sight: Some((eye, mouth - eye)), centre: Some(Vec3::ZERO), ..Default::default() };
        (index, params, mouth + Vec3::new(0.2, 0.3, -2.0))
    }

    #[test]
    fn an_axle_off_the_parts_axes_is_turned_onto_the_line_exactly() {
        let (index, params, cursor) = hub();
        // An axle at 30 degrees to the part's own axes, a tip at each end.
        let a = Vec3::new(0.0, 0.5, 0.866_025_4);
        let valve = [socket(ConnectorKind::Axle, a * -25.0, -a), socket(ConnectorKind::Axle, a * 25.0, a), socket(ConnectorKind::StudTube, Vec3::ZERO, Vec3::NEG_Y)];
        let best = crate::engine::candidates(&valve, &index, cursor, params).into_iter().next().expect("a seat");
        assert_eq!(best.kinds, (ConnectorKind::Axle, ConnectorKind::AxleHole), "{best:?}");
        let turn = best.rotation.expect("no lattice rotation does it, so a rotation of its own");
        assert!((turn * a).dot(Vec3::Z).abs() > 0.999_999, "its axle along the cross: {}", turn * a);
        for tip in [a * -25.0, a * 25.0] {
            let at = turn * tip + best.translation;
            assert!(at.x.hypot(at.y) < 1e-3, "a tip on the cross's line: {at}");
        }
        assert!(best.joints >= 1);
        // Held as it is, turned by nothing: the engine does not invent one.
        let held = crate::engine::Params { allow: crate::engine::Allowed::Only(Orientation::IDENTITY), ..params };
        assert!(crate::engine::candidates(&valve, &index, cursor, held).iter().all(|s| s.rotation.is_none()));
    }

    #[test]
    fn a_part_whose_connectors_are_on_its_axes_is_never_turned_off_the_lattice() {
        let (index, params, cursor) = hub();
        let axle = [socket(ConnectorKind::Axle, Vec3::new(0.0, 0.0, -40.0), Vec3::NEG_Z), socket(ConnectorKind::Axle, Vec3::new(0.0, 0.0, 40.0), Vec3::Z)];
        let all = crate::engine::candidates(&axle, &index, cursor, params);
        assert!(!all.is_empty() && all.iter().all(|s| s.rotation.is_none()));
        // A hole of its own off the axes is a line too, and the turn to a
        // pin standing in the model is as exact.
        let mut model = crate::index::Index::new();
        model.insert(crate::index::Socket::new(litor_model::PartInstanceId(2), ConnectorKind::Pin, Vec3::ZERO, Vec3::Y));
        model.insert(crate::index::Socket::new(litor_model::PartInstanceId(2), ConnectorKind::Pin, Vec3::new(0.0, 40.0, 0.0), Vec3::NEG_Y));
        let a = Vec3::new(0.5, 0.866_025_4, 0.0);
        let slanted = [LocalSocket { kind: ConnectorKind::PinHole, pos: Vec3::ZERO, axis: a, depth: 20.0, middle: 0.0 }];
        let eye = Vec3::new(120.0, 140.0, 60.0);
        let at = Vec3::new(0.0, 20.0, 0.0);
        let params = crate::engine::Params { sight: Some((eye, at - eye)), centre: Some(Vec3::ZERO), ..Default::default() };
        let best = crate::engine::candidates(&slanted, &model, at + Vec3::new(1.0, 0.0, 1.0), params).into_iter().next().expect("a seat");
        let turn = best.rotation.expect("turned onto the pin");
        assert!((turn * a).dot(Vec3::Y).abs() > 0.999_999);
    }

    #[test]
    fn a_lattice_rotation_is_not_a_free_one() {
        for o in Orientation::ALL {
            let m = Mat3::from_cols(o.apply_f32(Vec3::X), o.apply_f32(Vec3::Y), o.apply_f32(Vec3::Z));
            assert_eq!(lattice_of(m), Some(o));
            assert_eq!(nearest(m), o);
        }
        assert!(lattice_of(Mat3::from_rotation_x(0.5)).is_none());
    }
}
