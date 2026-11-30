//! Joint load: how hard gravity leans on each joint of the rig, beside an
//! **estimate** of how hard that kind of joint holds.
//!
//! The load is measured. Each joint holds up whatever is on its far side from
//! the floor — the arm a shoulder carries, or, for an ankle, the whole model
//! above the foot — and the moment it must hold is that weight times its
//! lever about the joint, in the state shown: posed when a pose is on, as
//! built when not. Where both sides of a joint stand on the floor (a hip, with
//! a foot on each side), the floor's push is shared between them by where the
//! centre of mass falls between the feet, so the joint holds only the part of
//! the weight the floor does not.
//!
//! The holding strength is **not** measured. No part library records how hard
//! a clip grips a bar or a ball sits in its socket, and no published table of
//! it exists, so [`TABLE`] is a short list of order-of-magnitude estimates,
//! one per kind of joint, each saying where its number comes from. The ratio
//! of the two is for comparing joints with each other — which one is most at
//! risk — and nothing more: over 100% says a joint may not hold, not that it
//! will break. See `docs/joint-load.md`.
//!
//! A joint **made to turn freely** — a plain pin, an axle in a round hole, a
//! turntable — holds next to nothing by its grip, so any load at all put it
//! thousands of percent over and drowned the joints the question is about.
//! A model standing up with one is held there by something the rig does not
//! see: a tight fit, a part leaning on another, a second path round a loop.
//! Those are kept apart ([`Loads::free`]), ordered by their moment alone and
//! given no ratio.

use std::collections::{HashMap, HashSet};

use glam::{Mat4, Vec2, Vec3};
use litor_model::{Model, PartInstanceId};
use litor_parts::joints::Port;

use crate::analyze::{MM_PER_LDU, PartMetrics, effective_weight_g, weight_centre};
use crate::rig::{Joint, JointId, LinkKind, LinkVerdict, Pose, Rig, SegmentId};

/// Which edition of [`TABLE`] a result was worked out with. Bumped whenever a
/// number in it changes, so an exported ratio says what it was a ratio of.
pub const TABLE_VERSION: &str = "litor.grip/2";

/// Newtons on one gram, at the Earth's surface.
const NEWTONS_PER_GRAM: f32 = 9.81e-3;

/// What holds a joint, as far as its holding strength goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Grip {
    /// Studs in tubes, so many of them.
    Studs(u32),
    /// A Technic pin with friction ridges, in a hole.
    FrictionPin,
    /// A Technic pin without them: made to turn.
    Pin,
    /// An axle through a round hole.
    Axle,
    /// A clip on a 3.2 mm bar.
    ClipOnBar,
    BallSocket,
    /// The ratcheted Click Lock hinge.
    ClickHinge,
    /// A plate or brick hinge, held by friction alone.
    Hinge,
    Turntable,
}

/// One row of [`TABLE`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Holding {
    pub grip: Grip,
    /// The moment it holds before it gives, N·mm. For studs, per stud.
    pub nmm: f32,
    /// Where the number comes from, in a line.
    pub source: &'static str,
}

/// How hard each kind of joint holds, N·mm. **Every number is an estimate**,
/// good to an order of magnitude at best: what it is for is putting joints in
/// order, not saying what any one of them will take.
///
/// The kinds made to turn freely ([`Grip::turns_freely`]) have no row: they
/// are given no ratio, so nothing reads a number for them.
pub const TABLE: [Holding; 6] = [
    // Hobbyist pull-off tests put one stud's clutch at roughly 1-3 N; 2 N,
    // prised about the stud's near edge some 4 mm away. Estimate.
    Holding { grip: Grip::Studs(1), nmm: 8.0, source: "hobbyist pull tests, 1-3 N a stud, levered 4 mm; estimate" },
    // No published figure. Holds a Technic beam out flat and gives under a
    // few tens of grams a few centimetres out. Estimate.
    Holding { grip: Grip::FrictionPin, nmm: 15.0, source: "no published figure; holds a beam out, gives under tens of grams at a few cm; estimate" },
    // No published figure. A clip holds a minifig accessory and turns under
    // a limb's weight a few centimetres out. Estimate.
    Holding { grip: Grip::ClipOnBar, nmm: 6.0, source: "no published figure; holds an accessory, turns under a limb a few cm out; estimate" },
    // No published figure. A ball joint holds a 20-40 g arm out at 4-5 cm
    // and gives beyond. Estimate.
    Holding { grip: Grip::BallSocket, nmm: 25.0, source: "no published figure; holds a 20-40 g arm out at 4-5 cm; estimate" },
    // No published figure. Pushing the teeth over one detent takes about
    // 1-2 N at the end of a 25 mm leaf. Estimate.
    Holding { grip: Grip::ClickHinge, nmm: 50.0, source: "no published figure; 1-2 N at 25 mm to click one detent; estimate" },
    // No published figure. Friction only; holds a plate's own weight and
    // little more. Estimate.
    Holding { grip: Grip::Hinge, nmm: 4.0, source: "no published figure; friction only, holds a plate and little more; estimate" },
];

impl Grip {
    /// Made to turn, not to hold: a plain pin, an axle in a round hole, a
    /// turntable. What holds a joint like that still is something else.
    pub fn turns_freely(self) -> bool {
        matches!(self, Self::Pin | Self::Axle | Self::Turntable)
    }

    /// The moment it holds, N·mm, from [`TABLE`]. An estimate. Nothing for a
    /// grip that turns freely.
    pub fn holds_nmm(self) -> f32 {
        let (key, times) = match self {
            Self::Studs(n) => (Self::Studs(1), n.max(1) as f32),
            other => (other, 1.0),
        };
        TABLE.iter().find(|h| h.grip == key).map_or(0.0, |h| h.nmm * times)
    }

    /// A name that goes in a file and comes back out.
    pub fn key(self) -> &'static str {
        match self {
            Self::Studs(_) => "studs",
            Self::FrictionPin => "friction_pin",
            Self::Pin => "pin",
            Self::Axle => "axle",
            Self::ClipOnBar => "clip_on_bar",
            Self::BallSocket => "ball_socket",
            Self::ClickHinge => "click_hinge",
            Self::Hinge => "hinge",
            Self::Turntable => "turntable",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Studs(_) => "stud clutch",
            Self::FrictionPin => "friction pin",
            Self::Pin => "pin",
            Self::Axle => "axle",
            Self::ClipOnBar => "clip on bar",
            Self::BallSocket => "ball and socket",
            Self::ClickHinge => "click hinge",
            Self::Hinge => "hinge",
            Self::Turntable => "turntable",
        }
    }

    /// Whether it holds only about the one axis it turns about. A ball turns
    /// every way and studs not at all, so either holds against the whole
    /// moment; a pin or a hinge is pulled round by the part of it about its
    /// own axis, and the rest leans on the plastic, not on the grip.
    pub fn about_axis(self) -> bool {
        !matches!(self, Self::BallSocket | Self::Studs(_))
    }
}

/// What holds a joint of `port`, its two parts called `names`.
///
/// A pin is told by its name: the library says "with Friction Ridges" of the
/// pins that have them, and an axle in a hole names no pin at all.
pub fn grip_of(port: Port, names: [&str; 2]) -> Grip {
    let has = |word: &str| names.iter().any(|n| n.to_ascii_lowercase().contains(word));
    match port {
        Port::Ball | Port::Socket => Grip::BallSocket,
        Port::Clip | Port::Bar => Grip::ClipOnBar,
        Port::Click => Grip::ClickHinge,
        Port::Hinge => Grip::Hinge,
        Port::Turntable => Grip::Turntable,
        Port::Pin if has("friction") => Grip::FrictionPin,
        Port::Pin if has("axle") && !has("pin") => Grip::Axle,
        Port::Pin => Grip::Pin,
    }
}

/// Which side of a joint it holds up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Carried {
    /// The side that moves when it turns: nothing on that side reaches the
    /// floor, so the joint holds all of it.
    Child,
    /// The rest of the model: the side that moves is what stands on the
    /// floor, so the joint holds up everything else.
    Rest,
    /// Both sides stand on the floor, and share the weight by where the
    /// centre of mass falls between them. The moving side is reported.
    Shared,
}

/// One joint, loaded.
#[derive(Debug, Clone, PartialEq)]
pub struct JointLoad {
    pub joint: JointId,
    /// Every grip holding it turns freely ([`Grip::turns_freely`]): no
    /// capacity, no ratio, and listed in [`Loads::free`].
    pub turns_freely: bool,
    /// What holds it, and what else holds the same two bodies together —
    /// a hinge line with two knuckles holds with both.
    pub grips: Vec<Grip>,
    pub carried: Carried,
    /// The parts on the side it holds up, and what they weigh.
    pub carried_parts: usize,
    pub carried_g: f32,
    /// Of those, parts with no weight: counted here, not weighed as nothing.
    pub unweighed: usize,
    /// The moment it has to hold, N·mm: about its axis for a joint that
    /// turns about one ([`Grip::about_axis`]), all of it otherwise.
    pub moment_nmm: f32,
    /// What it holds, N·mm, from [`TABLE`]. An estimate; 0 for a joint
    /// that turns freely.
    pub capacity_nmm: f32,
    /// `moment_nmm / capacity_nmm`: 1 is as much as it is estimated to hold.
    /// 0 for a joint that turns freely, which is not ranked by it.
    pub ratio: f32,
}

/// Every joint: those that hold, most at risk first, and those made to turn
/// freely, apart.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Loads {
    /// Joints held by their grip, by the ratio, highest first.
    pub joints: Vec<JointLoad>,
    /// Joints made to turn freely, by their moment, largest first.
    pub free: Vec<JointLoad>,
    /// Rigged parts with no weight, which no load counts.
    pub unweighed: usize,
    /// Nothing the rig holds touches the floor, so each piece is taken to
    /// hang from the body that holds still.
    pub hung: bool,
}

impl Loads {
    /// Joints at or over what they are estimated to hold.
    pub fn over(&self) -> usize {
        self.joints.iter().filter(|j| j.ratio >= 1.0).count()
    }
}

/// The moment about `pivot`, N·mm, of weights at points: each `(grams,
/// point)` pulls down, and a negative weight is a push up. World LDU.
pub fn moment_nmm(pivot: Vec3, weights: &[(f32, Vec3)]) -> Vec3 {
    weights
        .iter()
        .map(|(g, at)| ((*at - pivot) * MM_PER_LDU).cross(Vec3::new(0.0, -g * NEWTONS_PER_GRAM, 0.0)))
        .sum()
}

/// How much of `moment` a joint of `grip` holds by its grip, turning about
/// `axis`.
pub fn held(moment: Vec3, grip: Grip, axis: Vec3) -> f32 {
    if grip.about_axis() { moment.dot(axis.normalize_or(Vec3::Y)).abs() } else { moment.length() }
}

/// Weight and where it is, summed over parts.
#[derive(Debug, Clone, Copy, Default)]
struct Sum {
    parts: usize,
    unweighed: usize,
    mass: f32,
    /// Σ weight × centre.
    first: Vec3,
    /// Parts the floor holds, and Σ of where they stand (x, z).
    feet: usize,
    foot: Vec2,
}

impl Sum {
    fn add(&mut self, o: &Self) {
        self.parts += o.parts;
        self.unweighed += o.unweighed;
        self.mass += o.mass;
        self.first += o.first;
        self.feet += o.feet;
        self.foot += o.foot;
    }

    fn minus(mut self, o: &Self) -> Self {
        self.parts -= o.parts.min(self.parts);
        self.unweighed -= o.unweighed.min(self.unweighed);
        self.mass = (self.mass - o.mass).max(0.0);
        self.first -= o.first;
        self.feet -= o.feet.min(self.feet);
        self.foot -= o.foot;
        self
    }

    fn centre(&self) -> Vec3 {
        if self.mass > 0.0 { self.first / self.mass } else { Vec3::ZERO }
    }

    fn stands_at(&self) -> Vec2 {
        if self.feet > 0 { self.foot / self.feet as f32 } else { Vec2::ZERO }
    }
}

/// How much of the floor's push reaches the moving side of a joint, and
/// where: `None` when none does. `tree` is the whole piece both sides are in.
fn floor_share(moving: &Sum, rest: &Sum, tree: &Sum) -> (Carried, Option<(f32, Vec2)>) {
    let c = tree.centre();
    let com = Vec2::new(c.x, c.z);
    match (moving.feet > 0, rest.feet > 0) {
        (false, _) => (Carried::Child, None),
        // The moving side stands for the whole piece: the floor holds all of
        // it, straight under its centre of mass.
        (true, false) => (Carried::Rest, Some((tree.mass, com))),
        (true, true) => {
            // Two feet: the weight splits between them as a beam's does
            // between two props, by where the centre of mass falls along the
            // line from one to the other. Both pushes are moved off that line
            // by as much as the centre of mass is, so together they stand
            // straight under it, as they must.
            let (a, b) = (moving.stands_at(), rest.stands_at());
            let ab = a - b;
            let len2 = ab.length_squared();
            let t = if len2 < 1e-6 { 0.5 } else { ((com - b).dot(ab) / len2).clamp(0.0, 1.0) };
            let off = com - (b + ab * t);
            (Carried::Shared, Some((tree.mass * t, a + off)))
        }
    }
}

/// The load on every joint of `rig`, in `pose`, most at risk first.
///
/// `model` is the model as built — the pose moves it here, with the matrices
/// that move the parts on screen ([`crate::rig::segment_matrices`]).
/// `support` is what the model rests on ([`crate::Analysis::support_parts`]),
/// in the same state. A piece of the rig with nothing on the floor hangs from
/// the body that holds still, as posing has it.
pub fn joint_loads(
    model: &Model,
    rig: &Rig,
    pose: &Pose,
    parts: &impl PartMetrics,
    support: &[PartInstanceId],
) -> Loads {
    let matrices: HashMap<SegmentId, Mat4> = crate::rig::segment_matrices(rig, pose).into_iter().collect();
    let moved = |s: SegmentId| matrices.get(&s).copied().unwrap_or(Mat4::IDENTITY);
    let support: HashSet<PartInstanceId> = support.iter().copied().collect();

    // Each body's own weight, where the pose puts it.
    let mut own: HashMap<SegmentId, Sum> = HashMap::new();
    for inst in model.iter() {
        let Some(segment) = rig.segment_of(inst.id) else { continue };
        let at = moved(segment).transform_point3(Vec3::from(weight_centre(inst, parts)));
        let g = effective_weight_g(model, parts, inst.part);
        let sum = own.entry(segment).or_default();
        sum.parts += 1;
        if g > 0.0 {
            sum.mass += g;
            sum.first += at * g;
        } else {
            sum.unweighed += 1;
        }
        if support.contains(&inst.id) {
            sum.feet += 1;
            sum.foot += Vec2::new(at.x, at.z);
        }
    }

    // Each body with everything hanging off it, leaves first, and the piece
    // of the model each is in.
    let joints: HashMap<JointId, &Joint> = rig.joints.iter().map(|j| (j.id, j)).collect();
    let tree = rig.tree();
    let mut root_of: HashMap<SegmentId, SegmentId> = HashMap::new();
    for (segment, _, via) in &tree {
        let root = via.and_then(|j| joints.get(&j)).and_then(|j| root_of.get(&j.parent).copied()).unwrap_or(*segment);
        root_of.insert(*segment, root);
    }
    let mut below: HashMap<SegmentId, Sum> = HashMap::new();
    let mut whole: HashMap<SegmentId, Sum> = HashMap::new();
    for (segment, _, via) in tree.iter().rev() {
        let mut sum = below.remove(segment).unwrap_or_default();
        sum.add(&own.get(segment).copied().unwrap_or_default());
        if let Some(j) = via.and_then(|j| joints.get(&j)) {
            below.entry(j.parent).or_default().add(&sum);
        }
        whole.insert(*segment, sum);
    }

    // What holds each pair of bodies together: every joint the rig found
    // between them, not only the one the tree hangs on.
    let segment_of = |id: PartInstanceId| rig.segment_of(id);
    let name = |id: PartInstanceId| model.get(id).map_or("", |i| parts.description(i.part));
    let mut holders: HashMap<(SegmentId, SegmentId), Vec<(crate::rig::PartPair, Grip)>> = HashMap::new();
    for link in rig.links.iter().filter(|l| l.verdict == LinkVerdict::Joint) {
        let port = match link.kind {
            LinkKind::Port(p) | LinkKind::Cut(p) => p,
            LinkKind::Turning => Port::Pin,
            _ => continue,
        };
        let (Some(a), Some(b)) = (segment_of(link.parts.0), segment_of(link.parts.1)) else { continue };
        if a != b {
            let grip = grip_of(port, [name(link.parts.0), name(link.parts.1)]);
            holders.entry((a.min(b), a.max(b))).or_default().push((link.parts, grip));
        }
    }

    let mut out = Loads::default();
    let mut any_feet = false;
    for (segment, sum) in &whole {
        if root_of.get(segment) == Some(segment) {
            out.unweighed += sum.unweighed;
            any_feet |= sum.feet > 0;
        }
    }
    out.hung = !any_feet;
    for joint in &rig.joints {
        let (Some(moving), Some(root)) = (whole.get(&joint.child), root_of.get(&joint.parent)) else { continue };
        let Some(tree) = whole.get(root) else { continue };
        let rest = tree.minus(moving);
        let (carried, floor) = floor_share(moving, &rest, tree);
        let mut weights = vec![(moving.mass, moving.centre())];
        if let Some((g, at)) = floor {
            weights.push((-g, Vec3::new(at.x, 0.0, at.y)));
        }
        let parent = moved(joint.parent);
        let pivot = parent.transform_point3(joint.pivot);
        let axis = parent.transform_vector3(joint.axis).normalize_or(Vec3::Y);
        let moment = moment_nmm(pivot, &weights);

        let own_pair = crate::rig::pair(joint.parts.0, joint.parts.1);
        let mut grips = vec![grip_of(joint.port, [name(joint.parts.0), name(joint.parts.1)])];
        let key = (joint.parent.min(joint.child), joint.parent.max(joint.child));
        grips.extend(holders.get(&key).into_iter().flatten().filter(|(p, _)| *p != own_pair).map(|(_, g)| *g));
        // A pin beside a clip between the same two bodies holds by the clip.
        let turns_freely = grips.iter().all(|g| g.turns_freely());
        let capacity: f32 = grips.iter().map(|g| g.holds_nmm()).sum();
        let holding = grips.iter().copied().find(|g| !g.turns_freely()).unwrap_or(grips[0]);
        let moment = held(moment, holding, axis);

        let side = if carried == Carried::Rest { &rest } else { moving };
        let list = if turns_freely { &mut out.free } else { &mut out.joints };
        list.push(JointLoad {
            joint: joint.id,
            turns_freely,
            grips,
            carried,
            carried_parts: side.parts,
            carried_g: side.mass,
            unweighed: side.unweighed,
            moment_nmm: moment,
            capacity_nmm: capacity,
            ratio: if capacity > 0.0 { moment / capacity } else { 0.0 },
        });
    }
    out.joints.sort_by(|a, b| {
        b.ratio.total_cmp(&a.ratio).then(b.moment_nmm.total_cmp(&a.moment_nmm)).then(a.joint.cmp(&b.joint))
    });
    out.free.sort_by(|a, b| b.moment_nmm.total_cmp(&a.moment_nmm).then(a.joint.cmp(&b.joint)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 10 g on an arm 100 LDU (40 mm) long: 0.0981 N × 40 mm.
    const ARM: f32 = 10.0 * NEWTONS_PER_GRAM * 40.0;

    #[test]
    fn an_arm_held_out_flat_holds_its_weight_times_its_length() {
        let pivot = Vec3::new(0.0, 200.0, 0.0);
        let hand = pivot + Vec3::new(100.0, 0.0, 0.0);
        let m = moment_nmm(pivot, &[(10.0, hand)]);
        assert!((m.length() - ARM).abs() < 1e-4, "{m}");
        // About the hinge it turns on, all of it; about one square to it,
        // none.
        assert!((held(m, Grip::Hinge, Vec3::Z) - ARM).abs() < 1e-4);
        assert!(held(m, Grip::Hinge, Vec3::X) < 1e-6);
        assert!((held(m, Grip::BallSocket, Vec3::X) - ARM).abs() < 1e-4, "a ball holds all of it");
    }

    #[test]
    fn an_arm_turned_straight_down_or_up_holds_nothing() {
        let pivot = Vec3::new(0.0, 200.0, 0.0);
        for down in [Vec3::NEG_Y, Vec3::Y] {
            let m = moment_nmm(pivot, &[(10.0, pivot + down * 100.0)]);
            assert!(m.length() < 1e-5, "{m}");
        }
        // Half way, half the lever.
        let m = moment_nmm(pivot, &[(10.0, pivot + Vec3::new(1.0, -1.0, 0.0).normalize() * 100.0)]);
        assert!((m.length() - ARM * std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-4);
    }

    #[test]
    fn a_push_up_under_the_weight_cancels_it() {
        let pivot = Vec3::ZERO;
        let at = Vec3::new(50.0, 30.0, 0.0);
        let m = moment_nmm(pivot, &[(10.0, at), (-10.0, Vec3::new(50.0, 0.0, 0.0))]);
        assert!(m.length() < 1e-5, "{m}");
    }

    /// Part 0 weighs 50 g, part 1 10 g, part 2 nothing; each weighs at its
    /// own origin.
    struct Parts;
    impl PartMetrics for Parts {
        fn extent(&self, _: litor_model::PartId) -> litor_model::Extent {
            litor_model::GridSize::new(1, 1, 1).extent()
        }
        fn weight_g(&self, part: litor_model::PartId) -> f32 {
            [50.0, 10.0, 0.0][part.0 as usize]
        }
        fn has_top_studs(&self, _: litor_model::PartId) -> bool {
            true
        }
        fn centre(&self, _: litor_model::PartId) -> Option<[f32; 3]> {
            Some([0.0; 3])
        }
    }

    /// A body standing on the floor and an arm hinged off it, the hinge 100
    /// LDU from the arm's weight along x and turning about z. `root` is the
    /// one that holds still. Also a weightless part on the arm.
    fn arm(root: u32) -> (Model, Rig, Joint) {
        use litor_model::{Orientation, PartId, PartInstance, Pos, StepId};
        let mut model = Model::new();
        for (id, part, at) in [(0u64, 0u16, Pos::new(0, 0, 0)), (1, 1, Pos::new(100, 200, 0)), (2, 2, Pos::new(60, 200, 0))] {
            model.insert(PartInstance::on_grid(PartInstanceId(id), PartId(part), 4, at, Orientation::IDENTITY, StepId::FIRST));
        }
        let pivot = Vec3::from(weight_centre(model.get(PartInstanceId(1)).unwrap(), &Parts)) - Vec3::new(100.0, 0.0, 0.0);
        let segments = vec![
            crate::rig::Segment { id: SegmentId(0), parts: vec![PartInstanceId(0)], name: "Body".into() },
            crate::rig::Segment { id: SegmentId(1), parts: vec![PartInstanceId(1), PartInstanceId(2)], name: "Arm".into() },
        ];
        let (parent, child) = if root == 0 { (SegmentId(0), SegmentId(1)) } else { (SegmentId(1), SegmentId(0)) };
        let joint = Joint {
            id: JointId(0),
            parent,
            child,
            port: Port::Hinge,
            pivot,
            axis: Vec3::Z,
            across: Vec3::X,
            parts: (PartInstanceId(0), PartInstanceId(1)),
            limits: crate::rig::Limits::FREE,
            anchored_by_size: false,
            locked: false,
            axis_locked: [false; 3],
            twist: None,
            checked: false,
        };
        let rig = Rig::assembled(segments, vec![joint], vec![SegmentId(root)]);
        (model, rig, joint)
    }

    #[test]
    fn a_rigged_arm_out_flat_loads_its_hinge_and_hanging_down_does_not() {
        let (model, rig, joint) = arm(0);
        let feet = [PartInstanceId(0)];
        let loads = joint_loads(&model, &rig, &Pose::default(), &Parts, &feet);
        let load = &loads.joints[0];
        assert_eq!(load.carried, Carried::Child);
        assert_eq!((load.carried_parts, load.unweighed), (2, 1), "the weightless part is counted, not weighed");
        assert_eq!(loads.unweighed, 1);
        assert!((load.carried_g - 10.0).abs() < 1e-4);
        assert!((load.moment_nmm - ARM).abs() < 1e-3, "{} N·mm, expected {ARM}", load.moment_nmm);
        assert_eq!(load.capacity_nmm, Grip::Hinge.holds_nmm());
        assert!((load.ratio - ARM / Grip::Hinge.holds_nmm()).abs() < 1e-3);
        assert!(loads.free.is_empty());

        // Turned a quarter round, the arm hangs straight down.
        let mut pose = Pose::default();
        pose.set(&joint, [-std::f32::consts::FRAC_PI_2, 0.0, 0.0]);
        let down = joint_loads(&model, &rig, &pose, &Parts, &feet);
        assert!(down.joints[0].moment_nmm < 1e-3, "{}", down.joints[0].moment_nmm);
    }

    #[test]
    fn a_joint_whose_moving_side_stands_holds_up_the_rest() {
        // The same model, rigged from the arm: the body that moves is the one
        // on the floor, so the hinge holds up the arm all the same.
        let (model, rig, _) = arm(1);
        let loads = joint_loads(&model, &rig, &Pose::default(), &Parts, &[PartInstanceId(0)]);
        let load = &loads.joints[0];
        assert_eq!(load.carried, Carried::Rest);
        assert_eq!(load.carried_parts, 2);
        assert!((load.moment_nmm - ARM).abs() < 1e-3, "{} N·mm, expected {ARM}", load.moment_nmm);
        // With nothing on the floor it hangs from the arm, and holds the body.
        let hung = joint_loads(&model, &rig, &Pose::default(), &Parts, &[]);
        assert!(hung.hung);
        assert_eq!(hung.joints[0].carried, Carried::Child);
        assert!((hung.joints[0].carried_g - 50.0).abs() < 1e-4);
    }

    #[test]
    fn a_joint_made_to_turn_freely_is_listed_apart_by_its_moment() {
        let (model, mut rig, _) = arm(0);
        rig.joints[0].port = Port::Pin;
        let loads = joint_loads(&model, &rig, &Pose::default(), &Parts, &[PartInstanceId(0)]);
        assert!(loads.joints.is_empty(), "not ranked");
        let free = &loads.free[0];
        assert!(free.turns_freely);
        assert_eq!((free.capacity_nmm, free.ratio), (0.0, 0.0));
        assert!((free.moment_nmm - ARM).abs() < 1e-3, "its moment is still measured");
        assert_eq!(loads.over(), 0);
    }

    fn sum(mass: f32, at: Vec3, feet: &[[f32; 2]]) -> Sum {
        let foot = feet.iter().fold(Vec2::ZERO, |s, f| s + Vec2::from(*f));
        Sum { parts: 1, unweighed: 0, mass, first: at * mass, feet: feet.len(), foot }
    }

    #[test]
    fn the_floor_shares_the_weight_between_two_feet_by_where_it_falls() {
        // A body of 20 g centred over x = 0, a foot each side at x = ±40.
        let left = sum(5.0, Vec3::new(-40.0, 20.0, 0.0), &[[-40.0, 0.0]]);
        let right = sum(5.0, Vec3::new(40.0, 20.0, 0.0), &[[40.0, 0.0]]);
        let mut tree = left;
        tree.add(&right);
        tree.add(&sum(10.0, Vec3::new(0.0, 80.0, 0.0), &[]));
        let (carried, floor) = floor_share(&left, &right, &tree);
        assert_eq!(carried, Carried::Shared);
        let (g, at) = floor.expect("the left foot is pushed up");
        assert!((g - 10.0).abs() < 1e-4, "half of 20 g: {g}");
        assert!((at - Vec2::new(-40.0, 0.0)).length() < 1e-4);
        // One foot carries everything; none, nothing.
        let (carried, floor) = floor_share(&left, &sum(15.0, Vec3::Y, &[]), &tree);
        assert_eq!(carried, Carried::Rest);
        assert!((floor.unwrap().0 - 20.0).abs() < 1e-4);
        assert_eq!(floor_share(&sum(1.0, Vec3::Y, &[]), &right, &tree), (Carried::Child, None));
    }

    #[test]
    fn studs_hold_by_the_stud_and_a_pin_by_its_name() {
        assert_eq!(Grip::Studs(4).holds_nmm(), Grip::Studs(1).holds_nmm() * 4.0);
        assert_eq!(grip_of(Port::Pin, ["Technic Pin with Friction Ridges Lengthwise", "Technic Beam 3"]), Grip::FrictionPin);
        assert_eq!(grip_of(Port::Pin, ["Technic Pin", "Technic Beam 3"]), Grip::Pin);
        assert_eq!(grip_of(Port::Pin, ["Technic Axle 4", "Technic Beam 3"]), Grip::Axle);
        assert_eq!(grip_of(Port::Socket, ["", ""]), Grip::BallSocket);
        // Every kind the rig can find either has a row or turns freely, and
        // every row has a source.
        for port in Port::ALL {
            let grip = grip_of(port, ["", ""]);
            assert!(grip.turns_freely() != (grip.holds_nmm() > 0.0), "{port:?}");
        }
        assert!(TABLE.iter().all(|h| h.source.contains("estimate") && !h.grip.turns_freely()));
    }
}
