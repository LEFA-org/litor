//! What BUILD's Rotate can turn a part about: its connectors, in the world.
//!
//! A part turns in the hand about something it already uses — a brick about
//! the stud it sits on, a hinge about its pin, a turntable about its centre.
//! Two sources say where those are:
//!
//! * **Declared connectors** ([`crate::connect`]): studs, the sockets under a
//!   part, pins, axles and their holes. Exact, and on every part that has
//!   them.
//! * **Articulated joints** ([`crate::rig::articulations_of`]): hinges, click
//!   hinges, clips, balls and turntables are not connectors in the library's
//!   sense, so their line is measured against the part they are fitted to.
//!   A hinge half fitted to nothing has no line to offer and lists nothing.
//! * **Joints read off round shapes** ([`litor_ldraw::shapes`]): a clip on a
//!   bar, a bar in a hole, a ball in its socket, a click hinge — where the
//!   connection graph says the part is held by one. Many such parts name
//!   no joint, and BUILD now seats them, so they turn about what holds them
//!   as a pin does.
//!
//! Each kind turns by its own step — the table on the design's states board.
//! A turn that leaves the lattice gives the part a free transform, the way a
//! 22.5° turn about the part centre already does.

use glam::Vec3;
use litor_ldraw::ConnectorKind;
use litor_model::{Model, Orientation, PartInstance, PartInstanceId, Placement};
use litor_parts::Catalog;
use litor_parts::joints::Port;

use crate::Workspace;
use crate::pick::Ray;

/// What a connector is, as far as turning about it goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PivotKind {
    Stud,
    /// The socket under a part, where a stud below goes in.
    Tube,
    Pin,
    PinHole,
    Axle,
    AxleHole,
    /// An axle turning in a round hole: a bearing. Free, as a pin is; an
    /// axle in an axle hole is keyed and turns only with what it is in.
    Bearing,
    /// A ratcheted hinge: a locking hinge plate, a Technic rotation joint.
    ClickHinge,
    /// A friction hinge.
    Hinge,
    /// A clip on a bar, turning about the bar.
    Clip,
    Ball,
    Turntable,
}

/// How far a turn about a connector goes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TurnRule {
    /// Every turn is a whole number of this many degrees.
    Step(f32),
    /// The ring follows the cursor; Shift snaps it to 15°, and R turns 15°.
    Free,
}

/// The step a free turn snaps to with Shift held, and one press of R makes.
pub const FREE_SNAP_DEGREES: f32 = 15.0;

impl PivotKind {
    /// Every kind, for a test or a menu that must not miss one.
    pub const ALL: [Self; 12] = [
        Self::Stud,
        Self::Tube,
        Self::Pin,
        Self::PinHole,
        Self::Axle,
        Self::AxleHole,
        Self::Bearing,
        Self::ClickHinge,
        Self::Hinge,
        Self::Clip,
        Self::Ball,
        Self::Turntable,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Stud => "Stud",
            Self::Tube => "Tube",
            Self::Pin => "Pin",
            Self::PinHole => "Pin hole",
            Self::Axle => "Axle",
            Self::AxleHole => "Axle hole",
            Self::Bearing => "Axle in a round hole",
            Self::ClickHinge => "Click hinge",
            Self::Hinge => "Hinge",
            Self::Clip => "Clip",
            Self::Ball => "Ball",
            Self::Turntable => "Turntable",
        }
    }

    /// The table on the states board: a stud turns upright by quarters, a
    /// click hinge by its clicks, a pin and a turntable freely.
    pub fn rule(self) -> TurnRule {
        match self {
            Self::Stud | Self::Tube | Self::Axle | Self::AxleHole => TurnRule::Step(90.0),
            Self::ClickHinge => TurnRule::Step(22.5),
            Self::Hinge | Self::Clip | Self::Ball => TurnRule::Step(15.0),
            Self::Pin | Self::PinHole | Self::Bearing | Self::Turntable => TurnRule::Free,
        }
    }

    /// One press of R, in radians.
    pub fn key_radians(self) -> f32 {
        match self.rule() {
            TurnRule::Step(deg) => deg.to_radians(),
            TurnRule::Free => FREE_SNAP_DEGREES.to_radians(),
        }
    }

    /// What a drag of the ring snaps to, in radians. A free kind follows the
    /// cursor a degree at a time unless `shift` is held.
    pub fn drag_radians(self, shift: bool) -> f32 {
        match self.rule() {
            TurnRule::Step(deg) => deg.to_radians(),
            TurnRule::Free if shift => FREE_SNAP_DEGREES.to_radians(),
            TurnRule::Free => 1f32.to_radians(),
        }
    }

    /// The step the parts themselves hold to, in degrees, where they hold to
    /// steps at all: a brick on studs or an axle in its hole stands only at
    /// quarter turns, a click hinge only at its clicks. `None` for a joint
    /// that holds whatever angle it is given — a friction hinge, a clip, a
    /// ball, a pin, a turntable — whose drag step is only a convenience.
    ///
    /// A typed angle is taken to the nearest of these steps
    /// ([`Self::typed_radians`]); anything else turns exactly as typed.
    pub fn physical_step(self) -> Option<f32> {
        match self {
            Self::Stud | Self::Tube | Self::Axle | Self::AxleHole => Some(90.0),
            Self::ClickHinge => Some(22.5),
            Self::Hinge | Self::Clip | Self::Ball | Self::Pin | Self::PinHole | Self::Bearing | Self::Turntable => None,
        }
    }

    /// A turn of `degrees` typed for this kind, in radians: to the nearest
    /// step the parts allow, or as typed where they allow any angle.
    pub fn typed_radians(self, degrees: f32) -> f32 {
        match self.physical_step() {
            Some(step) => ((degrees / step).round() * step).to_radians(),
            None => degrees.to_radians(),
        }
    }

    /// The step, for a chip: "90°", "22.5°", "free".
    pub fn step_label(self) -> &'static str {
        match self.rule() {
            TurnRule::Step(d) if d == 90.0 => "90°",
            TurnRule::Step(d) if d == 22.5 => "22.5°",
            TurnRule::Step(_) => "15°",
            TurnRule::Free => "free",
        }
    }

    /// The declared kinds only. Bars, clips, balls and hinges read off a
    /// part's round shapes are offered by the joints the part is fitted into
    /// or held by instead, which also say which way the part turns about
    /// them: a lone clip has no bar to turn about.
    fn of_connector(kind: ConnectorKind) -> Option<Self> {
        Some(match kind {
            ConnectorKind::Stud => Self::Stud,
            ConnectorKind::StudTube => Self::Tube,
            ConnectorKind::Pin => Self::Pin,
            ConnectorKind::PinHole => Self::PinHole,
            ConnectorKind::Axle => Self::Axle,
            ConnectorKind::AxleHole => Self::AxleHole,
            _ => return None,
        })
    }

    /// The kind an articulated joint turns as. `clicks` is whether the part
    /// says it locks: "Hinge Plate 1 x 2 Locking …" is a click hinge by name
    /// and a hinge by family.
    fn of_port(port: Port, clicks: bool) -> Self {
        match port {
            Port::Click => Self::ClickHinge,
            Port::Hinge if clicks => Self::ClickHinge,
            Port::Hinge => Self::Hinge,
            Port::Clip | Port::Bar => Self::Clip,
            Port::Ball | Port::Socket => Self::Ball,
            Port::Turntable => Self::Turntable,
            Port::Pin => Self::Pin,
        }
    }
}

/// One connector of one placed part, in world LDU, that Rotate can turn
/// about.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PivotConnector {
    pub kind: PivotKind,
    /// The point the axis passes through.
    pub pos: Vec3,
    /// Unit. A line rather than a direction — a stud and the tube under it
    /// turn about the same one — so its sign is settled once: the largest
    /// component is positive, which makes "up" up for every stud and tube.
    pub axis: Vec3,
    /// Which of its kind on the part, from 1: "Stud 3".
    pub number: u32,
}

impl PivotConnector {
    /// "Stud 3", "Click hinge 1".
    pub fn name(&self) -> String {
        format!("{} {}", self.kind.label(), self.number)
    }
}

/// A line's direction with its sign settled: the largest component positive.
fn canonical_axis(axis: Vec3) -> Vec3 {
    let a = axis.normalize_or(Vec3::Y);
    let abs = a.abs();
    let big = if abs.x >= abs.y && abs.x >= abs.z {
        a.x
    } else if abs.y >= abs.z {
        a.y
    } else {
        a.z
    };
    if big < 0.0 { -a } else { a }
}

/// Every connector of one placed part that it can be turned about.
///
/// Declared connectors first, in the library's order, then the joints the
/// part is fitted into, then the joints read off round shapes that it is
/// held by in `index` — a clip on a bar, a bar in a hole, a ball in its
/// socket, a click hinge — where the fitted joints did not already offer
/// that line. Two of one kind at one point on one line are one: a Technic
/// pin declares each end from the same centre.
pub fn connectors_of(model: &Model, catalog: &Catalog, index: &litor_snap::Index, id: PartInstanceId) -> Vec<PivotConnector> {
    let Some(inst) = model.get(id) else { return Vec::new() };
    let mut out: Vec<PivotConnector> = Vec::new();
    fn push(out: &mut Vec<PivotConnector>, kind: PivotKind, pos: Vec3, axis: Vec3) {
        let axis = canonical_axis(axis);
        let same = out
            .iter()
            .any(|c| c.kind == kind && c.pos.distance(pos) < 0.5 && c.axis.dot(axis).abs() > 0.99);
        if same {
            return;
        }
        let number = out.iter().filter(|c| c.kind == kind).count() as u32 + 1;
        out.push(PivotConnector { kind, pos, axis, number });
    }
    let local: Vec<litor_snap::LocalSocket> = <Catalog as crate::connect::PartConnectors>::connectors(catalog, inst.part);
    for socket in crate::connect::world_sockets(inst, &local) {
        if let Some(kind) = PivotKind::of_connector(socket.kind) {
            push(&mut out, kind, socket.pos, socket.axis);
        }
    }
    let clicks = catalog.description(inst.part).to_ascii_lowercase().contains("locking");
    for joint in crate::rig::articulations_of(model, catalog, id) {
        push(&mut out, PivotKind::of_port(joint.port, clicks), joint.pivot, joint.axis);
    }
    for (kind, pos, axis) in held_by(index, id) {
        // The fitted joints measure the same clip or hinge from the parts'
        // shapes and may put its point elsewhere on the line; one line is
        // one pivot. A ball is a point, and has no line to share.
        let offered = out.iter().any(|c| {
            let d = pos - c.pos;
            c.kind == kind
                && if kind == PivotKind::Ball {
                    d.length() < 2.0
                } else {
                    c.axis.dot(axis).abs() > 0.99 && (d - c.axis * d.dot(c.axis)).length() < 2.0
                }
        });
        if !offered {
            push(&mut out, kind, pos, axis);
        }
    }
    out
}

/// The joints read off round shapes that a placed part is held by, each as
/// the pivot kind it turns as, the point and the line: a clip on a bar or a
/// bar in a hole turns about the bar, a ball about its centre, a click hinge
/// about its hinge line. Confirmed by the connection graph's own rules
/// ([`crate::connect`]), which is what makes it held.
fn held_by(index: &litor_snap::Index, id: PartInstanceId) -> Vec<(PivotKind, Vec3, Vec3)> {
    let own: Vec<litor_snap::Socket> = index.of_owner(id).map(|(_, s)| *s).collect();
    crate::connect::joins(index, &own)
        .into_iter()
        .filter(|m| !m.male.1.is_declared())
        .map(|m| {
            let kind = match m.male.1 {
                ConnectorKind::Ball => PivotKind::Ball,
                ConnectorKind::HingeFinger => PivotKind::ClickHinge,
                // A turntable's top turns freely on its base, not by a clip's
                // steps.
                ConnectorKind::TurntableTop => PivotKind::Turntable,
                _ => PivotKind::Clip,
            };
            (kind, m.pos, m.axis)
        })
        .collect()
}

/// The line a set of parts hangs on, when it hangs on exactly one: a beam
/// on a pin, a wheel on an axle, an arm keyed onto an axle that turns in a
/// beam's round hole.
///
/// This is what Rotate turns about unless told otherwise, because it is the
/// only way the parts can turn without coming off: the ring sits on the
/// line, and the parts swing about it with everything held rigidly to them.
#[derive(Debug, Clone, PartialEq)]
pub struct JointLine {
    /// [`PivotKind::Pin`] for a pin in a hole, [`PivotKind::Bearing`] for
    /// an axle turning in a round hole. Both turn freely.
    pub kind: PivotKind,
    /// On the line, where the parts meet: the hole of the turning side, or
    /// the first hole the line passes through.
    pub pos: Vec3,
    /// Unit, its sign settled as a connector's is.
    pub axis: Vec3,
    /// What turns: the parts asked for and everything held rigidly to them
    /// — studs, an axle keyed in an axle hole — sorted.
    pub parts: Vec<PartInstanceId>,
}

/// The most parts a joint turn carries along. Past this the parts asked
/// for are held to a good part of the model, and turning all of that about
/// one pin is not what a builder holding one part means.
pub const JOINT_CARRY_MAX: usize = 256;

/// How far a joint may be off the line and still be on it, in LDU: a pin
/// is read where its own shape puts it, a fraction off the hole's centre.
const ON_LINE_LDU: f32 = 1.5;

/// The line `ids` hang on, if they hang on one. See [`JointLine`].
///
/// The parts asked for are widened by every confirmed joint that does not
/// turn — a stud in a tube, an axle in an axle hole — and then every joint
/// from the widened set to the rest of the model must turn, and all of them
/// about one line: two pins side by side hold a beam still, and a part
/// joined to nothing has nothing to turn on. At least one of them must be
/// a pin or an axle, which is what a Technic joint is; a clip on a bar, a
/// ball and a hinge offer their own lines through [`connectors_of`].
pub fn joint_line(model: &Model, index: &litor_snap::Index, ids: &[PartInstanceId]) -> Option<JointLine> {
    use std::collections::BTreeSet;
    let mut group: BTreeSet<PartInstanceId> =
        model.whole(ids).into_iter().filter(|id| model.get(*id).is_some()).collect();
    // A selection already past what a joint turn carries is not a part on
    // a pin, and reading a thousand parts' joints every frame of a drag is
    // not free.
    if group.is_empty() || group.len() > JOINT_CARRY_MAX {
        return None;
    }
    let mut queue: Vec<PartInstanceId> = group.iter().copied().collect();
    let mut turning: Vec<crate::connect::Mate> = Vec::new();
    while let Some(id) = queue.pop() {
        let own: Vec<litor_snap::Socket> = index.of_owner(id).map(|(_, s)| *s).collect();
        for m in crate::connect::joins(index, &own) {
            let other = if m.male.0 == id { m.female.0 } else { m.male.0 };
            if other == id || group.contains(&other) || model.get(other).is_none() {
                continue;
            }
            if m.freedom.rotates() {
                turning.push(m);
                continue;
            }
            // Held: it turns with them. A hose comes whole.
            for part in model.whole(&[other]) {
                if group.insert(part) {
                    queue.push(part);
                }
            }
            if group.len() > JOINT_CARRY_MAX {
                return None;
            }
        }
    }
    turning.retain(|m| !(group.contains(&m.male.0) && group.contains(&m.female.0)));
    let technic = |m: &crate::connect::Mate| matches!(m.male.1, ConnectorKind::Pin | ConnectorKind::Axle);
    let first = *turning.iter().find(|m| technic(m))?;
    let axis = canonical_axis(first.axis);
    let origin = first.male_pos;
    let on_line = |p: Vec3| {
        let d = p - origin;
        (d - axis * d.dot(axis)).length() <= ON_LINE_LDU
    };
    let one_line = turning.iter().all(|m| {
        m.male.1 != ConnectorKind::Ball && m.axis.dot(axis).abs() >= 0.99 && on_line(m.male_pos) && on_line(m.pos)
    });
    if !one_line {
        return None;
    }
    // A pin anywhere on the line makes it a pin; an axle alone, a bearing.
    let kind = if turning.iter().any(|m| m.male.1 == ConnectorKind::Pin) { PivotKind::Pin } else { PivotKind::Bearing };
    // Where the turning side's own hole is, when it has one on the line;
    // otherwise where the line first passes through one.
    let hole = turning.iter().filter(|m| technic(m)).find(|m| group.contains(&m.female.0)).unwrap_or(&first).pos;
    let pos = origin + axis * (hole - origin).dot(axis);
    Some(JointLine { kind, pos, axis, parts: group.into_iter().collect() })
}

/// The connector nearest a ray, if one is within `tolerance` LDU of it.
///
/// Only what is in front of the eye counts. Two equally near — a stud and the
/// socket straight under it, seen from above — go to the one nearer the eye.
pub fn nearest_to_ray(connectors: &[PivotConnector], ray: &Ray, tolerance: f32) -> Option<usize> {
    let dir = ray.dir.normalize_or(Vec3::NEG_Z);
    let mut best: Option<(usize, f32, f32)> = None;
    for (i, c) in connectors.iter().enumerate() {
        let to = c.pos - ray.origin;
        let t = to.dot(dir);
        if t <= 0.0 {
            continue;
        }
        let d = (to - dir * t).length();
        if d > tolerance {
            continue;
        }
        let better = match best {
            None => true,
            Some((_, bd, bt)) => d < bd - 1e-3 || ((d - bd).abs() <= 1e-3 && t < bt),
        };
        if better {
            best = Some((i, d, t));
        }
    }
    best.map(|(i, _, _)| i)
}

/// Which way a positive angle turns: the sense of
/// [`Orientation::yaw_cw`] about +Y, asked of the lattice rather than assumed,
/// so a turn about a stud and a turn of the old Y ring agree.
pub fn sense() -> f32 {
    let cw = Orientation::IDENTITY.yaw_cw().apply_f32(Vec3::X);
    if cw.z < 0.0 { 1.0 } else { -1.0 }
}

/// A placement turned by `angle` radians about the line through `pivot`
/// along `axis`.
///
/// About +Y this is a [`Orientation::yaw_cw`] for a positive angle. A turn
/// that lands on a lattice rotation at whole LDU comes back as a grid
/// placement; anything else is a free transform.
///
/// Worked out in [`crate::turn`], in `f64` and exactly for a quarter turn
/// about a lattice axis, so turning back and forth does not drift.
pub fn turned_about(was: Placement, pivot: Vec3, axis: Vec3, angle: f32) -> Placement {
    crate::turn::turned_about(was, pivot, axis.normalize_or(Vec3::Y), f64::from(sense() * angle))
}

/// How a turn about a connector went.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Turned {
    /// How many of the steps asked for were made.
    pub steps: u32,
    /// What the next step would have run into, when it was refused.
    pub blocked_by: Vec<PartInstanceId>,
}

impl Workspace {
    /// The connectors of one placed part that Rotate can turn it about. See
    /// [`connectors_of`].
    pub fn pivot_connectors(&self, catalog: &Catalog, id: PartInstanceId) -> Vec<PivotConnector> {
        connectors_of(&self.model, catalog, &self.sockets, id)
    }

    /// The line `ids` hang on, if one: see [`joint_line`].
    pub fn joint_line(&self, ids: &[PartInstanceId]) -> Option<JointLine> {
        joint_line(&self.model, &self.sockets, ids)
    }

    /// What a planned [`Workspace::transform_many`] would run into, without
    /// making it — whether or not overlaps are allowed.
    pub fn transform_clashes(
        &self,
        catalog: &Catalog,
        moves: &[(PartInstanceId, Placement)],
    ) -> Vec<PartInstanceId> {
        self.clashes_as(catalog, moves, false)
    }

    /// What a planned [`Workspace::turn_many`] would run into: the same,
    /// leaving out what a turn is not blamed for — what each part already
    /// ran into, and what it stays joined to.
    pub fn turn_clashes(&self, catalog: &Catalog, moves: &[(PartInstanceId, Placement)]) -> Vec<PartInstanceId> {
        self.clashes_as(catalog, moves, true)
    }

    fn clashes_as(&self, catalog: &Catalog, moves: &[(PartInstanceId, Placement)], turning: bool) -> Vec<PartInstanceId> {
        let mut probe = self.occ.clone();
        let mut pending: Vec<(PartInstance, Placement)> = Vec::with_capacity(moves.len());
        for (id, to) in moves {
            let Some(inst) = self.model.get(*id) else { continue };
            if inst.placement == *to {
                continue;
            }
            probe.remove(inst, catalog.size(inst.part).extent());
            pending.push((inst.clone(), *to));
        }
        let mut out = Vec::new();
        let flex = self.model.flex_index();
        let moving: Vec<PartInstanceId> = pending.iter().map(|(inst, _)| inst.id).collect();
        for (inst, to) in pending {
            let extent = catalog.size(inst.part).extent();
            let moved = PartInstance { placement: to, ..inst.clone() };
            let mut blockers = probe.blockers(&moved, extent);
            self.spare_flexible(&flex, &inst, extent, &mut blockers);
            self.spare_joints(catalog, &inst, &moved, extent, &moving, turning, &mut blockers);
            for b in blockers {
                if !out.contains(&b) {
                    out.push(b);
                }
            }
            probe.insert(&moved, extent);
        }
        out
    }

    /// Turn `ids` by `steps` of `step` radians about the line through
    /// `pivot` along `axis`, as **one** undoable edit.
    ///
    /// Where overlaps are refused, the turn stops at the last step that
    /// fits and says what the next one would have hit; nothing at all
    /// changes when even the first does not fit.
    pub fn turn_about(
        &mut self,
        catalog: &Catalog,
        ids: &[PartInstanceId],
        pivot: Vec3,
        axis: Vec3,
        step: f32,
        steps: u32,
    ) -> Turned {
        // A segment of a hose turns the hose.
        let ids = self.model.whole(ids);
        let from: Vec<(PartInstanceId, Placement)> =
            ids.iter().filter_map(|id| self.model.get(*id).map(|i| (*id, i.placement))).collect();
        let at = |k: u32| -> Vec<(PartInstanceId, Placement)> {
            from.iter().map(|(id, was)| (*id, turned_about(*was, pivot, axis, k as f32 * step))).collect()
        };
        let mut out = Turned::default();
        for k in 1..=steps {
            let clashes = self.turn_clashes(catalog, &at(k));
            if !clashes.is_empty() && !self.allow_overlap {
                out.blocked_by = clashes;
                break;
            }
            out.steps = k;
        }
        if out.steps > 0 && self.turn_many(catalog, &at(out.steps)).is_err() {
            // The probe said it fits; a refusal here is a bug in one of the
            // two, and the honest report is that nothing turned.
            out.steps = 0;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use litor_model::{Pos, StepId, Transform};

    fn catalog() -> Option<&'static Catalog> {
        let c = Catalog::shared();
        if !c.has_ldraw() {
            litor_parts::skip::no_library();
            return None;
        }
        Some(c)
    }

    fn one_brick(catalog: &Catalog) -> (Workspace, PartInstanceId) {
        let mut w = Workspace::new();
        let brick = catalog.find("3001").expect("Brick 2 x 4");
        let id = w.add_part(catalog, brick, 4, Pos::new(0, 0, 0), Orientation::IDENTITY, StepId::FIRST).unwrap();
        (w, id)
    }

    #[test]
    fn a_typed_angle_keeps_to_the_steps_the_parts_hold_to() {
        let deg = |kind: PivotKind, typed: f32| kind.typed_radians(typed).to_degrees();
        assert!((deg(PivotKind::Stud, 100.0) - 90.0).abs() < 1e-3, "a brick on studs stands at quarters");
        assert!((deg(PivotKind::AxleHole, -50.0) + 90.0).abs() < 1e-3);
        assert!((deg(PivotKind::ClickHinge, 30.0) - 22.5).abs() < 1e-3, "a click hinge at its clicks");
        assert!((deg(PivotKind::ClickHinge, 40.0) - 45.0).abs() < 1e-3);
        for free in [PivotKind::Hinge, PivotKind::Clip, PivotKind::Ball, PivotKind::Pin, PivotKind::Turntable] {
            assert!((deg(free, 37.5) - 37.5).abs() < 1e-3, "{free:?} holds any angle");
        }
        for kind in PivotKind::ALL {
            if let Some(step) = kind.physical_step() {
                assert_eq!(kind.rule(), TurnRule::Step(step), "{kind:?}: a drag steps as the parts do");
            }
        }
    }

    #[test]
    fn a_brick_two_by_four_offers_its_eight_studs_upright() {
        let Some(catalog) = catalog() else { return };
        let (w, id) = one_brick(catalog);
        let list = w.pivot_connectors(catalog, id);
        let studs: Vec<_> = list.iter().filter(|c| c.kind == PivotKind::Stud).collect();
        assert_eq!(studs.len(), 8, "{list:?}");
        for (k, s) in studs.iter().enumerate() {
            assert_eq!(s.number, k as u32 + 1);
            assert!(s.axis.abs_diff_eq(Vec3::Y, 1e-5), "{s:?}");
            assert!((s.pos.y - 24.0).abs() < 1e-3, "on the top face: {s:?}");
        }
        // The sockets underneath turn about the same upright line.
        assert!(list.iter().filter(|c| c.kind == PivotKind::Tube).all(|c| c.axis.abs_diff_eq(Vec3::Y, 1e-5)));
        assert_eq!(studs[2].name(), "Stud 3");
    }

    #[test]
    fn a_pin_declared_from_both_ends_is_one_pin() {
        let Some(catalog) = catalog() else { return };
        let mut w = Workspace::new();
        let pin = catalog.find("3673").expect("Technic Pin");
        let id = w.add_part(catalog, pin, 0, Pos::new(0, 0, 0), Orientation::IDENTITY, StepId::FIRST).unwrap();
        let list = w.pivot_connectors(catalog, id);
        let pins: Vec<_> = list.iter().filter(|c| c.kind == PivotKind::Pin).collect();
        assert_eq!(pins.len(), 1, "{list:?}");
        assert!(pins[0].axis.abs_diff_eq(Vec3::X, 1e-5), "{:?}", pins[0]);
    }

    /// A Hinge 1 x 2 Base with its Top fitted, as LDraw places the pair:
    /// both at one origin.
    const HINGE: &str = "\
1 4 0 0 0 1 0 0 0 1 0 0 0 1 3937.dat
1 4 0 0 0 1 0 0 0 1 0 0 0 1 3938.dat";

    #[test]
    fn a_hinge_turns_about_its_pin() {
        let Some(catalog) = catalog() else { return };
        let mut w = Workspace::new();
        crate::import::into_workspace(&mut w, catalog, &litor_io::from_ldr(HINGE));
        let top_part = catalog.find("3938").unwrap();
        let top = w.model().iter().find(|i| i.part == top_part).unwrap().id;
        let list = w.pivot_connectors(catalog, top);
        let hinges: Vec<_> = list.iter().filter(|c| c.kind == PivotKind::Hinge).collect();
        assert_eq!(hinges.len(), 1, "{list:?}");
        let hinge = hinges[0];
        // The pin of a 1 x 2 hinge runs the length of the part: along X,
        // the way the two studs on its top are lined up.
        let studs: Vec<Vec3> = list.iter().filter(|c| c.kind == PivotKind::Stud).map(|c| c.pos).collect();
        let pin_line = (studs[1] - studs[0]).normalize();
        assert!(hinge.axis.dot(pin_line).abs() > 0.999, "hinge axis {:?}, pin along {pin_line:?}", hinge.axis);
        assert!(hinge.axis.abs_diff_eq(Vec3::X, 1e-4), "{hinge:?}");
        assert_eq!(hinge.kind.rule(), TurnRule::Step(15.0), "a friction hinge");
        // And the base sees the same joint from its side.
        let base = w.model().iter().find(|i| i.part != top_part).unwrap().id;
        let theirs = w.pivot_connectors(catalog, base);
        let other = theirs.iter().find(|c| c.kind == PivotKind::Hinge).expect("the base's half");
        assert!(other.axis.abs_diff_eq(hinge.axis, 1e-4));
        assert!(other.pos.distance(hinge.pos) < 1e-3);
    }

    #[test]
    fn a_locking_hinge_clicks() {
        assert_eq!(PivotKind::of_port(Port::Hinge, true), PivotKind::ClickHinge);
        assert_eq!(PivotKind::of_port(Port::Hinge, false), PivotKind::Hinge);
        assert_eq!(PivotKind::of_port(Port::Click, false), PivotKind::ClickHinge);
    }

    #[test]
    fn every_kind_turns_by_the_step_on_the_board() {
        let deg = |k: PivotKind| k.key_radians().to_degrees();
        assert!((deg(PivotKind::Stud) - 90.0).abs() < 1e-4);
        assert!((deg(PivotKind::ClickHinge) - 22.5).abs() < 1e-4);
        assert!((deg(PivotKind::Hinge) - 15.0).abs() < 1e-4);
        assert!((deg(PivotKind::Axle) - 90.0).abs() < 1e-4);
        assert!((deg(PivotKind::Ball) - 15.0).abs() < 1e-4);
        for free in [PivotKind::Pin, PivotKind::PinHole, PivotKind::Turntable] {
            assert_eq!(free.rule(), TurnRule::Free);
            assert!((free.drag_radians(false).to_degrees() - 1.0).abs() < 1e-4, "{free:?} follows the cursor");
            assert!((free.drag_radians(true).to_degrees() - 15.0).abs() < 1e-4, "{free:?} snaps with Shift");
            assert!((deg(free) - 15.0).abs() < 1e-4);
        }
        for kind in PivotKind::ALL {
            assert!(kind.label().is_ascii());
        }
    }

    #[test]
    fn about_a_stud_a_quarter_turn_is_the_lattice_turn() {
        let was = Placement::Grid { pos: Pos::new(0, 0, 0), orient: Orientation::IDENTITY };
        let stud = Vec3::new(30.0, 24.0, 10.0);
        let got = turned_about(was, stud, Vec3::Y, std::f32::consts::FRAC_PI_2);
        let (pos, orient) = got.grid().expect("a quarter turn about a stud stays on the grid");
        assert_eq!(orient, Orientation::IDENTITY.yaw_cw());
        // The stud it turned about has not moved.
        let back = Transform::from_grid(pos, orient);
        let local = Vec3::new(30.0, 24.0, 10.0);
        assert!(back.transform_point(local).abs_diff_eq(stud, 1e-4));
    }

    #[test]
    fn four_clicks_of_a_click_hinge_are_a_quarter_and_sixteen_come_home() {
        let start = Placement::Grid { pos: Pos::new(40, 8, -20), orient: Orientation::IDENTITY };
        let pivot = Vec3::new(40.0, 20.0, 0.0);
        let step = PivotKind::ClickHinge.key_radians();
        let mut p = start;
        for k in 1..=16 {
            p = turned_about(p, pivot, Vec3::X, step);
            if k % 4 != 0 {
                assert!(p.is_free(), "{k} clicks leave the lattice");
            } else {
                assert!(p.grid().is_some(), "{k} clicks are whole quarters");
            }
            if k == 4 {
                // And back four clicks is exactly where it began.
                let mut q = p;
                for _ in 0..4 {
                    q = turned_about(q, pivot, Vec3::X, -step);
                }
                assert_eq!(q, start);
            }
        }
        assert_eq!(p, start, "a full turn returns to the start");
    }

    #[test]
    fn four_clicks_about_a_click_hinge_in_the_workspace_are_one_undo_step() {
        let Some(catalog) = catalog() else { return };
        let (mut w, id) = one_brick(catalog);
        let start = w.model().get(id).unwrap().placement;
        let hinge = PivotConnector {
            kind: PivotKind::ClickHinge,
            pos: Vec3::new(40.0, 12.0, 0.0),
            axis: Vec3::X,
            number: 1,
        };
        let turned = w.turn_about(catalog, &[id], hinge.pos, hinge.axis, hinge.kind.key_radians(), 4);
        assert_eq!(turned.steps, 4);
        assert!(w.model().get(id).unwrap().placement.grid().is_some());
        assert!(w.undo(catalog));
        assert_eq!(w.model().get(id).unwrap().placement, start, "one undo takes back all four");
        // Sixteen clicks one at a time come home.
        for _ in 0..16 {
            assert_eq!(w.turn_about(catalog, &[id], hinge.pos, hinge.axis, hinge.kind.key_radians(), 1).steps, 1);
        }
        assert_eq!(w.model().get(id).unwrap().placement, start);
    }

    #[test]
    fn under_prevent_a_turn_stops_at_the_last_step_that_fits() {
        let Some(catalog) = catalog() else { return };
        let (mut w, id) = one_brick(catalog);
        let brick = catalog.find("3001").unwrap();
        // A wall beside the brick's end: turning about the end stud swings
        // the brick into it on the first quarter.
        let wall = w
            .add_part(catalog, brick, 1, Pos::new(40, 0, 40), Orientation::IDENTITY, StepId::FIRST)
            .unwrap();
        let start = w.model().get(id).unwrap().placement;
        let stud = Vec3::new(30.0, 24.0, 10.0);
        let turned = w.turn_about(catalog, &[id], stud, Vec3::Y, PivotKind::Stud.key_radians(), 1);
        let back = w.turn_about(catalog, &[id], stud, Vec3::Y, -PivotKind::Stud.key_radians(), 1);
        // One way or the other runs into the wall; whichever does changes
        // nothing and names it.
        let blocked = [&turned, &back].into_iter().find(|t| t.steps == 0).expect("one way is blocked");
        assert_eq!(blocked.blocked_by, vec![wall]);
        let _ = start;
        // Allowed, it turns regardless.
        w.set_allow_overlap(true);
        let again = w.turn_about(catalog, &[id], stud, Vec3::Y, PivotKind::Stud.key_radians(), 4);
        assert_eq!(again.steps, 4);
    }

    #[test]
    fn the_connector_nearest_the_ray_is_picked_and_only_within_reach() {
        let list = [
            PivotConnector { kind: PivotKind::Stud, pos: Vec3::new(0.0, 24.0, 0.0), axis: Vec3::Y, number: 1 },
            PivotConnector { kind: PivotKind::Stud, pos: Vec3::new(20.0, 24.0, 0.0), axis: Vec3::Y, number: 2 },
            PivotConnector { kind: PivotKind::Tube, pos: Vec3::new(20.0, 0.0, 0.0), axis: Vec3::Y, number: 1 },
        ];
        let down = |x: f32| Ray { origin: Vec3::new(x, 200.0, 0.0), dir: Vec3::NEG_Y };
        assert_eq!(nearest_to_ray(&list, &down(1.0), 4.0), Some(0));
        // Straight down onto stud 2 and the socket beneath: the stud, nearer.
        assert_eq!(nearest_to_ray(&list, &down(19.0), 4.0), Some(1));
        assert_eq!(nearest_to_ray(&list, &down(10.0), 4.0), None);
        // Behind the eye does not count.
        let up = Ray { origin: Vec3::new(0.0, 100.0, 0.0), dir: Vec3::Y };
        assert_eq!(nearest_to_ray(&list, &up, 4.0), None);
    }

    #[test]
    fn an_arm_held_by_its_bar_in_the_shoulder_turns_about_the_bar() {
        // A Fabuland arm names no joint; its bar is read off its shape, and
        // in the torso's shoulder hole it is what the arm swings on.
        let Some(catalog) = catalog() else { return };
        let torso = catalog.find("u9102").expect("Figure Fabuland Torso");
        let arm = catalog.find("u9101").expect("Figure Fabuland Arm");
        let mut w = Workspace::new();
        let body = w.add_part(catalog, torso, 4, Pos::new(0, 0, 0), Orientation::IDENTITY, StepId::FIRST).unwrap();
        let loose = w.add_part(catalog, arm, 4, Pos::new(200, 0, 0), Orientation::IDENTITY, StepId::FIRST).unwrap();
        assert!(
            w.pivot_connectors(catalog, loose).iter().all(|c| c.kind != PivotKind::Clip),
            "held by nothing, it has no bar to turn about"
        );

        w.set_allow_overlap(true);
        let held = w.add_part(catalog, arm, 4, Pos::new(27, 5, 0), Orientation::IDENTITY, StepId::FIRST).unwrap();
        let list = w.pivot_connectors(catalog, held);
        let bars: Vec<_> = list.iter().filter(|c| c.kind == PivotKind::Clip).collect();
        assert_eq!(bars.len(), 1, "{list:?}");
        assert!(bars[0].axis.abs_diff_eq(Vec3::X, 1e-4), "along the shoulder: {:?}", bars[0]);
        assert!((bars[0].pos - Vec3::new(21.0, 35.0, 0.0)).length() < 1.0, "through the hole: {:?}", bars[0]);
        assert_eq!(bars[0].kind.rule(), TurnRule::Step(15.0));
        // And the torso is held by the same bar, from its side.
        let theirs = w.pivot_connectors(catalog, body);
        assert!(theirs.iter().any(|c| c.kind == PivotKind::Clip && c.axis.abs_diff_eq(Vec3::X, 1e-4)), "{theirs:?}");
    }

    #[test]
    fn a_ball_in_its_socket_turns_about_the_centre_once() {
        let Some(catalog) = catalog() else { return };
        let plate = catalog.find("14418").expect("Plate 1 x 2 with Socket Joint-8 with Friction");
        let ball = catalog.find("22890").expect("Plate 1 x 2 with Ball Joint-8 on End");
        let socket = catalog.connectors(plate).iter().find(|c| c.kind == ConnectorKind::Socket).copied().expect("the socket");
        let mut w = Workspace::new();
        w.add_part(catalog, plate, 4, Pos::new(0, 0, 0), Orientation::IDENTITY, StepId::FIRST).unwrap();
        // Put in it as the pointer puts it, from above.
        let ray = crate::pick::Ray { origin: socket.position + Vec3::new(0.0, 400.0, 0.0), dir: Vec3::NEG_Y };
        let snap = w.resolve_snap(catalog, &ray, ball, litor_snap::Allowed::Any).expect("the ball finds the socket");
        let id = w.add_part(catalog, ball, 4, snap.pos, snap.orient, StepId::FIRST).unwrap();
        let list = w.pivot_connectors(catalog, id);
        let balls: Vec<_> = list.iter().filter(|c| c.kind == PivotKind::Ball).collect();
        assert_eq!(balls.len(), 1, "{list:?}");
        assert!((balls[0].pos - socket.position).length() < 2.0, "{:?} {socket:?}", balls[0]);
    }
}

/// Technic joints with real parts: the line Rotate offers, and a turn about
/// it under Prevent that leaves the joint seated.
///
/// Built in Litor's own frame (Y up, each part on its box's floor), from the
/// connectors the library declares: a beam's holes run along its local Y at
/// 10 up, a pin and an axle lie along their local X.
#[cfg(test)]
mod technic_turns {
    use super::*;
    use litor_model::{Pos, StepId};

    /// Local X up: a pin or an axle standing in a beam lying flat.
    const ALONG_Y: [i8; 9] = [0, 1, 0, -1, 0, 0, 0, 0, 1];
    /// Local X along Z: a pin in a Technic brick's side hole.
    const ALONG_Z: [i8; 9] = [0, 0, 1, 0, 1, 0, -1, 0, 0];
    /// A beam stood on its edge, its holes along Z.
    const HOLES_ALONG_Z: [i8; 9] = [1, 0, 0, 0, 0, 1, 0, -1, 0];

    fn turned(m: [i8; 9]) -> Orientation {
        Orientation::from_matrix(m).expect("a lattice turn")
    }

    fn catalog() -> Option<&'static Catalog> {
        let c = Catalog::shared();
        if !c.has_ldraw() {
            litor_parts::skip::no_library();
            return None;
        }
        Some(c)
    }

    /// Put a part where the assembly has it, overlapping or not: the boxes
    /// of parts on a pin overlap, which is what the turn must not mind.
    fn put(w: &mut Workspace, c: &Catalog, part: &str, pos: Pos, orient: Orientation) -> PartInstanceId {
        w.set_allow_overlap(true);
        let id = w.add_part(c, c.find(part).expect(part), 4, pos, orient, StepId::FIRST).expect("placed");
        w.set_allow_overlap(false);
        id
    }

    fn sockets(w: &Workspace, c: &Catalog, id: PartInstanceId) -> Vec<Vec3> {
        let inst = w.model().get(id).expect("in the model");
        let local = <Catalog as crate::connect::PartConnectors>::connectors(c, inst.part);
        crate::connect::world_sockets(inst, &local).iter().map(|s| s.pos).collect()
    }

    fn same_points(a: &[Vec3], b: &[Vec3]) -> bool {
        a.len() == b.len() && a.iter().zip(b).all(|(p, q)| p.distance(*q) < 0.01)
    }

    fn joined(w: &Workspace, a: PartInstanceId, b: PartInstanceId) -> bool {
        let pair = if a < b { (a, b) } else { (b, a) };
        w.relations()
            .into_iter()
            .any(|r| r.parts == pair && r.state == crate::connect::RelationState::Confirmed)
    }

    fn on_line(line: &JointLine, point: Vec3, axis: Vec3) {
        assert!(line.axis.dot(axis).abs() > 0.999, "along {axis:?}: {line:?}");
        let d = line.pos - point;
        assert!((d - axis * d.dot(axis)).length() < ON_LINE_LDU, "through {point:?}: {line:?}");
    }

    /// Turn `line.parts` about the line by `degrees`, under Prevent, and
    /// check the turn was made, `seated` did not move, and every pair in
    /// `still` is still joined.
    fn turn_and_check(
        w: &mut Workspace,
        c: &Catalog,
        line: &JointLine,
        degrees: f32,
        seated: PartInstanceId,
        still: &[(PartInstanceId, PartInstanceId)],
    ) {
        let before = sockets(w, c, seated);
        let was: Vec<Placement> = line.parts.iter().map(|id| w.model().get(*id).unwrap().placement).collect();
        let r = w.turn_about(c, &line.parts, line.pos, line.axis, degrees.to_radians(), 1);
        assert_eq!(r.steps, 1, "turned under Prevent by {degrees}°: {r:?}");
        let now: Vec<Placement> = line.parts.iter().map(|id| w.model().get(*id).unwrap().placement).collect();
        assert_ne!(was, now, "they moved");
        assert!(same_points(&before, &sockets(w, c, seated)), "the joint stays seated");
        for (a, b) in still {
            assert!(joined(w, *a, *b), "{a:?} and {b:?} are still joined after {degrees}°");
        }
    }

    #[test]
    fn a_beam_on_a_pin_turns_about_the_pin() {
        // A 3L beam flat; a friction pin standing in its end hole; a 7L
        // beam on the pin's upper half by its first hole.
        let Some(c) = catalog() else { return };
        let mut w = Workspace::new();
        let short = put(&mut w, c, "32523", Pos::new(0, 0, 0), Orientation::IDENTITY);
        let pin = put(&mut w, c, "2780", Pos::new(8, 20, 20), turned(ALONG_Y));
        let long = put(&mut w, c, "32524", Pos::new(0, 20, 80), Orientation::IDENTITY);
        assert!(joined(&w, short, pin) && joined(&w, pin, long), "{:?}", w.relations());

        let line = w.joint_line(&[long]).expect("the long beam hangs on the pin");
        assert_eq!(line.kind, PivotKind::Pin);
        assert_eq!(line.kind.rule(), TurnRule::Free, "a pin turns to any angle");
        on_line(&line, Vec3::new(0.0, 0.0, 20.0), Vec3::Y);
        assert!((line.pos.y - 30.0).abs() < 0.5, "at the long beam's own hole: {line:?}");
        assert_eq!(line.parts, vec![long], "the pin turns freely in both, and stays");

        for degrees in [45.0, 22.5, 90.0, -157.5] {
            turn_and_check(&mut w, c, &line, degrees, pin, &[(pin, long), (short, pin)]);
        }
        // The short beam hangs on the same pin.
        let other = w.joint_line(&[short]).expect("and so does the short one");
        on_line(&other, Vec3::new(0.0, 0.0, 20.0), Vec3::Y);
        assert_eq!(other.parts, vec![short]);
    }

    #[test]
    fn a_turn_back_and_forth_about_a_pin_comes_home() {
        let Some(c) = catalog() else { return };
        let mut w = Workspace::new();
        put(&mut w, c, "32523", Pos::new(0, 0, 0), Orientation::IDENTITY);
        put(&mut w, c, "2780", Pos::new(8, 20, 20), turned(ALONG_Y));
        let long = put(&mut w, c, "32524", Pos::new(0, 20, 80), Orientation::IDENTITY);
        let start = w.model().get(long).unwrap().placement;
        let line = w.joint_line(&[long]).unwrap();
        for _ in 0..4 {
            assert_eq!(w.turn_about(c, &line.parts, line.pos, line.axis, 90f32.to_radians(), 1).steps, 1);
        }
        let end = w.model().get(long).unwrap().placement;
        let (a, b) = (start.transform(), end.transform());
        for k in 0..4 {
            assert!(Vec3::from(a.cols[k]).distance(Vec3::from(b.cols[k])) < 0.01, "a whole turn comes home: {start:?} {end:?}");
        }
    }

    #[test]
    fn a_beam_on_an_axle_turns_about_the_axle() {
        // A 4L axle standing in the middle hole of a 7L beam: a bearing.
        let Some(c) = catalog() else { return };
        let mut w = Workspace::new();
        let beam = put(&mut w, c, "32524", Pos::new(0, 0, 0), Orientation::IDENTITY);
        let axle = put(&mut w, c, "3705", Pos::new(6, 10, 0), turned(ALONG_Y));
        let line = w.joint_line(&[beam]).expect("the beam hangs on the axle");
        assert_eq!(line.kind, PivotKind::Bearing);
        assert_eq!(line.kind.rule(), TurnRule::Free, "a round hole turns freely on an axle");
        on_line(&line, Vec3::new(0.0, 0.0, 0.0), Vec3::Y);
        assert_eq!(line.parts, vec![beam]);
        for degrees in [30.0, 45.0, -90.0] {
            turn_and_check(&mut w, c, &line, degrees, axle, &[(beam, axle)]);
        }
    }

    #[test]
    fn an_axle_keyed_into_an_arm_turns_with_it() {
        // The same axle, keyed into a half-beam's axle hole above the 7L
        // beam: the arm and the axle turn together in the beam's round
        // hole; the beam stays. Held the other way, the beam turns and the
        // arm and axle stay.
        let Some(c) = catalog() else { return };
        let mut w = Workspace::new();
        let beam = put(&mut w, c, "32524", Pos::new(0, 0, 0), Orientation::IDENTITY);
        let axle = put(&mut w, c, "3705", Pos::new(6, 10, 0), turned(ALONG_Y));
        let arm = put(&mut w, c, "41677", Pos::new(0, 24, 10), Orientation::IDENTITY);
        assert!(joined(&w, axle, arm) && joined(&w, beam, axle));

        let line = w.joint_line(&[arm]).expect("the arm turns on what its axle turns in");
        assert_eq!(line.kind, PivotKind::Bearing);
        on_line(&line, Vec3::new(0.0, 0.0, 0.0), Vec3::Y);
        let mut both = vec![axle, arm];
        both.sort();
        assert_eq!(line.parts, both, "the axle turns with the arm it is keyed into");
        let axle_points = sockets(&w, c, axle);
        let axle_was = w.model().get(axle).unwrap().placement;
        turn_and_check(&mut w, c, &line, 45.0, beam, &[(axle, arm), (beam, axle)]);
        assert_ne!(w.model().get(axle).unwrap().placement, axle_was, "the axle turned");
        assert!(same_points(&axle_points, &sockets(&w, c, axle)), "about its own line");

        let other = w.joint_line(&[beam]).expect("the beam turns on the axle");
        assert_eq!(other.parts, vec![beam]);
        turn_and_check(&mut w, c, &other, 90.0, axle, &[(beam, axle), (axle, arm)]);
    }

    #[test]
    fn a_beam_on_a_pin_in_a_technic_brick_turns_about_the_level_line() {
        // A pin in a 1 x 2 Technic brick's side hole; a 3L beam on its edge
        // on the pin's other half.
        let Some(c) = catalog() else { return };
        let mut w = Workspace::new();
        let brick = put(&mut w, c, "3700", Pos::new(0, 0, 0), Orientation::IDENTITY);
        let pin = put(&mut w, c, "2780", Pos::new(0, 6, 10), turned(ALONG_Z));
        let beam = put(&mut w, c, "32523", Pos::new(0, 14, 10), turned(HOLES_ALONG_Z));
        assert!(joined(&w, brick, pin) && joined(&w, pin, beam), "{:?}", w.relations());
        let line = w.joint_line(&[beam]).expect("the beam hangs on the pin");
        assert_eq!(line.kind, PivotKind::Pin);
        on_line(&line, Vec3::new(0.0, 14.0, 0.0), Vec3::Z);
        for degrees in [45.0, 90.0, -30.0] {
            turn_and_check(&mut w, c, &line, degrees, pin, &[(pin, beam), (brick, pin)]);
        }
    }

    #[test]
    fn two_pins_hold_a_beam_and_a_brick_on_studs_has_no_joint() {
        let Some(c) = catalog() else { return };
        let mut w = Workspace::new();
        put(&mut w, c, "32523", Pos::new(0, 0, 0), Orientation::IDENTITY);
        put(&mut w, c, "2780", Pos::new(8, 20, 20), turned(ALONG_Y));
        put(&mut w, c, "2780", Pos::new(8, 20, 0), turned(ALONG_Y));
        let long = put(&mut w, c, "32524", Pos::new(0, 20, 60), Orientation::IDENTITY);
        assert_eq!(w.joint_line(&[long]), None, "two pins side by side hold it still");

        let mut w = Workspace::new();
        let brick = c.find("3001").unwrap();
        w.add_part(c, brick, 4, Pos::new(0, 0, 0), Orientation::IDENTITY, StepId::FIRST).unwrap();
        let top = w.add_part(c, brick, 4, Pos::new(0, 24, 0), Orientation::IDENTITY, StepId::FIRST).unwrap();
        assert_eq!(w.joint_line(&[top]), None, "studs do not turn");
        let lone = w.add_part(c, brick, 4, Pos::new(200, 0, 0), Orientation::IDENTITY, StepId::FIRST).unwrap();
        assert_eq!(w.joint_line(&[lone]), None, "joined to nothing");
    }

    #[test]
    fn a_turn_about_a_pin_into_a_third_part_is_still_refused() {
        let Some(c) = catalog() else { return };
        let mut w = Workspace::new();
        put(&mut w, c, "32523", Pos::new(0, 0, 0), Orientation::IDENTITY);
        put(&mut w, c, "2780", Pos::new(8, 20, 20), turned(ALONG_Y));
        let long = put(&mut w, c, "32524", Pos::new(0, 20, 80), Orientation::IDENTITY);
        // Bricks level with the long beam where a quarter turn either way
        // round the pin would lay it.
        let wall = put(&mut w, c, "3005", Pos::new(-60, 20, 20), Orientation::IDENTITY);
        let wall2 = put(&mut w, c, "3005", Pos::new(60, 20, 20), Orientation::IDENTITY);
        let line = w.joint_line(&[long]).unwrap();
        let start = w.model().get(long).unwrap().placement;
        let r = w.turn_about(c, &line.parts, line.pos, line.axis, 90f32.to_radians(), 1);
        assert_eq!(r.steps, 0, "{r:?}");
        assert!(r.blocked_by.iter().all(|b| *b == wall || *b == wall2) && !r.blocked_by.is_empty(), "{r:?}");
        assert_eq!(w.model().get(long).unwrap().placement, start);
    }
}
