//! Working out where a model bends.
//!
//! A rig is two things: **segments**, which are groups of parts that move as
//! one, and **joints**, which are the places two segments turn against each
//! other. Auto-rigging is the job of reading both off a model nobody annotated.
//!
//! The joints come from [`litor_parts::joints`] — ball and socket, clip and
//! bar, click hinge, hinge, turntable — paired up where the two parts' geometry
//! actually meets. Two parts of complementary families on opposite sides of the
//! model are not a joint.
//!
//! The segments come from the **connections that cannot move** — a stud in a
//! tube, an axle in an axle hole. That is the principled answer, and the first
//! attempt got it wrong in an instructive way: welding everything whose
//! *boxes* touched produced one segment and zero joints for a 2,664-part
//! model. Boxes touch constantly in a dense build, so the greebling packed
//! around a ball joint always bridged it. A joint is only a joint when it is
//! the one thing holding two groups together, and only the real connectors
//! know that.

use std::collections::{HashMap, HashSet, VecDeque};

use glam::Vec3;
use litor_model::{Aabb, Model, PartId, PartInstanceId};
use litor_parts::joints::{PartJoint, Port, Sex};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SegmentId(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct JointId(pub u32);

/// Parts that move as one.
#[derive(Debug, Clone, PartialEq)]
pub struct Segment {
    pub id: SegmentId,
    pub parts: Vec<PartInstanceId>,
    /// What the model's author called this piece, where they said.
    ///
    /// An `.mpd` or an `.io` is built out of named submodels, and those names
    /// are the only place a body, an arm or a wing is written down. Guessing
    /// them back from studs and clips is hopeless; reading them is free.
    pub name: String,
}

/// How far a joint may turn, and in what increments.
///
/// The defaults below are **conventions, not measurements.** Nothing in the
/// LDraw library records how far a ball joint swings, and this project has no
/// way to measure it; what it can do is start from what the part family is
/// known for and let a builder correct it. A click hinge really does have
/// sixteen detents in a turn — that is what "click" means — and 22.5° is that
/// number, not a guess.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Limits {
    /// Radians. Applies to every axis a ball turns in.
    pub min: f32,
    pub max: f32,
    /// Radians between the positions a joint will hold, if it ratchets.
    pub step: Option<f32>,
}

impl Limits {
    /// Anything, in either direction.
    pub const FREE: Self = Self { min: -std::f32::consts::PI, max: std::f32::consts::PI, step: None };

    /// Nothing: held where it was built.
    pub const HELD: Self = Self { min: 0.0, max: 0.0, step: None };

    /// What a port turns like before anybody says otherwise.
    pub fn of(port: Port) -> Self {
        let deg = std::f32::consts::PI / 180.0;
        match port {
            // A Joint-8 ball swings in a cone; it does not spin to any angle.
            // Forty-five degrees is the working figure, and a builder who
            // knows better can change it.
            Port::Ball | Port::Socket => Self { min: -45.0 * deg, max: 45.0 * deg, step: None },
            // Sixteen detents in a turn is what a click hinge is.
            Port::Click => Self { min: -std::f32::consts::PI, max: std::f32::consts::PI, step: Some(22.5 * deg) },
            // A clip turns all the way round its bar, and so does a turntable.
            Port::Clip | Port::Bar | Port::Turntable | Port::Pin => Self::FREE,
            // Hinges vary too much by part to claim a number for.
            Port::Hinge => Self::FREE,
        }
    }

    /// Hold an angle to what the joint allows.
    pub fn apply(&self, angle: f32) -> f32 {
        let stepped = match self.step {
            Some(step) if step > 0.0 => (angle / step).round() * step,
            _ => angle,
        };
        stepped.clamp(self.min, self.max)
    }

    pub fn is_free(&self) -> bool {
        *self == Self::FREE
    }
}

/// Where two segments turn against each other.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Joint {
    pub id: JointId,
    /// The segment nearer the root once the tree is built.
    pub parent: SegmentId,
    /// The segment that moves when this joint turns.
    pub child: SegmentId,
    pub port: Port,
    /// World LDU.
    pub pivot: Vec3,
    /// The axis it turns about. A ball turns about all three, and this is the
    /// one offered first — the line between the two parts' centres, which is
    /// the stalk the ball sits on.
    pub axis: Vec3,
    /// The axis **Tilt** turns about: one of the axes of the part the joint is
    /// mounted on, square to the stalk. **Swing** turns about `axis × across`
    /// and **Twist** about the stalk, so the three controls are the panel's
    /// own three directions. See [`panel_axis`].
    pub across: Vec3,
    pub parts: (PartInstanceId, PartInstanceId),
    /// How far it turns. Starts from [`Limits::of`] and can be overridden.
    pub limits: Limits,
    /// `true` when nothing said which half of this joint is the socket, so the
    /// larger side was anchored instead. Worth surfacing: it is the case most
    /// likely to hold the wrong end still.
    pub anchored_by_size: bool,
    /// Kept as a joint, held at its built angle. Not a weld: the pieces stay
    /// two, and unlocking gives the joint back.
    pub locked: bool,
    /// Per control, held at zero — a ball that only tilts, say.
    pub axis_locked: [bool; 3],
    /// How far a ball twists about its stalk; `None` is freely.
    pub twist: Option<Limits>,
    /// A builder looked at this joint and said it is right.
    pub checked: bool,
}

impl Joint {
    /// Whether this joint turns freely in three axes rather than about one.
    pub fn is_ball(self) -> bool {
        self.port.is_ball()
    }

    /// The two axes the ball swings about: **Tilt** first, then **Swing**.
    /// Both are square to the stalk and to each other, and both are read off
    /// the part the joint is mounted on — see [`panel_axis`].
    pub fn swing_axes(self) -> (Vec3, Vec3) {
        let axis = self.axis.normalize_or(Vec3::Y);
        let across = square_to(self.across, axis).unwrap_or_else(|| level_axis(axis));
        (across, axis.cross(across).normalize_or(across))
    }

    /// What one of the three controls may do.
    ///
    /// **A ball swings in a cone and spins freely about its own stalk.** The
    /// socket grips the ball, not the neck: tilt and swing are held to the
    /// cone, and the twist is not held at all. One set of limits for all three
    /// stopped the twist at the cone's forty-five degrees, which is a limit no
    /// ball joint has ever had.
    pub fn limits_of(self, axis: usize) -> Limits {
        if self.locked || self.axis_locked.get(axis).copied().unwrap_or(false) {
            return Limits::HELD;
        }
        if self.is_ball() && axis == TWIST { self.twist.unwrap_or(Limits::FREE) } else { self.limits }
    }

    /// How sure auto-rigging is about this joint, and why — PRD §18: a word,
    /// not a percentage nobody measured.
    pub fn confidence(&self, rig: &Rig) -> (Confidence, &'static str) {
        if self.checked {
            return (Confidence::High, "checked by hand");
        }
        let key = pair(self.parts.0, self.parts.1);
        let link = rig.links.iter().find(|l| pair(l.parts.0, l.parts.1) == key && l.verdict == LinkVerdict::Joint);
        let (level, why) = match link.map(|l| (l.kind, l.depth)) {
            None => (Confidence::Review, "no joint was found here — the tree was hung on it"),
            Some((LinkKind::Cut(_), _)) => (Confidence::High, "cut by hand"),
            Some((LinkKind::Turning, _)) => (Confidence::High, "a pin, its axis measured"),
            Some((LinkKind::Port(_), Some(depth))) if depth < MIN_INSERTION => {
                (Confidence::Review, "the ball is not seated in its socket")
            }
            Some((LinkKind::Port(p), _)) if p.is_ball() => (Confidence::High, "a seated ball"),
            Some((LinkKind::Port(_), None)) => (Confidence::High, "its axis is measured off the connectors"),
            Some((LinkKind::Port(_), _)) => (Confidence::Medium, "its axis is read off the part's box"),
            Some(_) => (Confidence::Medium, "found from contact"),
        };
        if self.anchored_by_size && level == Confidence::High {
            return (Confidence::Medium, "neither half says which holds still");
        }
        (level, why)
    }
}

/// How far to trust a joint auto-rigging found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Confidence {
    High,
    Medium,
    Review,
}

impl Confidence {
    pub fn label(self) -> &'static str {
        match self {
            Self::High => "High",
            Self::Medium => "Medium",
            Self::Review => "Review",
        }
    }
}

/// What the rig as a whole came out as, for the review panel.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Review {
    pub joints: usize,
    pub high: usize,
    pub medium: usize,
    pub review: usize,
}

impl Rig {
    pub fn review(&self) -> Review {
        let mut out = Review { joints: self.joints.len(), ..Review::default() };
        for j in &self.joints {
            match j.confidence(self).0 {
                Confidence::High => out.high += 1,
                Confidence::Medium => out.medium += 1,
                Confidence::Review => out.review += 1,
            }
        }
        out
    }
}

/// The index of the ball control that turns about the stalk itself. The other
/// two swing across it — see [`swing_axes`].
pub const TWIST: usize = 2;

/// How far one half of a joint must go into the other, in LDU.
///
/// See the measurement where it is used: on the shipped sample nothing lies
/// between 2 and 4, so the line is drawn in the empty middle.
pub const MIN_INSERTION: f32 = 3.0;

/// One relation between two parts, and the verdict on it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Link {
    pub parts: PartPair,
    pub kind: LinkKind,
    pub verdict: LinkVerdict,
    /// World LDU: where the two meet.
    pub at: Vec3,
    /// How far one part goes into the other, where that was measured.
    pub depth: Option<f32>,
}

/// What a relation was found from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkKind {
    /// Confirmed studs in tubes, or axles in axle holes.
    Connector,
    /// A stud found inside another part by looking at the geometry around
    /// it, where no socket was matched.
    Inserted,
    /// A confirmed pin in a hole.
    Turning,
    /// Two joint parts, one inside the other.
    Port(Port),
    /// Held together by hand.
    Bond,
    /// A joint the builder said does not move.
    Weld,
    /// A joint the builder cut.
    Cut(Port),
    /// Nothing but contact — see [`LinkVerdict::Inferred`].
    Contact,
}

impl LinkKind {
    pub fn label(self) -> String {
        match self {
            Self::Connector => "studs / axle".into(),
            Self::Inserted => "stud inside (measured)".into(),
            Self::Turning => "pin".into(),
            Self::Port(p) => p.label().into(),
            Self::Bond => "held by hand".into(),
            Self::Weld => "welded by hand".into(),
            Self::Cut(p) => format!("{} cut by hand", p.label()),
            Self::Contact => "contact".into(),
        }
    }
}

/// What was decided.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LinkVerdict {
    /// The two move as one.
    Rigid = 0,
    /// The two turn against each other.
    Joint = 1,
    /// A joint, but something rigid holds the same two parts, so it does not.
    Locked = 2,
    /// Joint parts that meet without either going into the other. Not a joint.
    Shallow = 3,
    /// Joined to the model by nothing confirmed; attached by contact. A guess.
    Inferred = 4,
    /// Touching, inside one of the author's assemblies. Built together.
    Touching = 5,
}

impl LinkVerdict {
    pub fn label(self) -> &'static str {
        match self {
            Self::Rigid => "rigid",
            Self::Joint => "joint",
            Self::Locked => "locked — also held rigidly",
            Self::Shallow => "rejected — not inserted",
            Self::Inferred => "inferred — nothing else holds it",
            Self::Touching => "touching, in one assembly",
        }
    }
}

/// How deep the deepest of `points` sits inside `shape`'s box, in LDU.
/// Negative when every point is outside.
fn inserted_depth(points: &[Vec3], shape: &Oriented) -> f32 {
    points
        .iter()
        .map(|p| {
            let l = shape.inverse.transform_point3(*p);
            (0..3).map(|k| (l[k] - shape.lo[k]).min(shape.hi[k] - l[k])).fold(f32::INFINITY, f32::min)
        })
        .fold(f32::NEG_INFINITY, f32::max)
}

/// Whether two turning joints turn about one line.
fn on_one_line(a: &impl Turns, b: &impl Turns) -> bool {
    const LINE: f32 = 2.0;
    let (axis, other) = (a.turn_axis().normalize_or(Vec3::Y), b.turn_axis().normalize_or(Vec3::Y));
    if axis.dot(other).abs() < 0.98 {
        return false;
    }
    let d = b.turn_pivot() - a.turn_pivot();
    (d - axis * d.dot(axis)).length() <= LINE
}

/// Whether two joints between the same two pieces leave them free to move
/// the way either would alone: balls about one point, everything else about
/// one line.
///
/// A pin's axis is measured; a clip's or a click's is read off boxes and can
/// be wrong. Where it may be, **where the two joints are** is the better
/// evidence: two knuckles of one hinge lie along the hinge line, so the line
/// between them is its axis. Using the guessed axis alone locked the click
/// pins either side of a rotation disk, which are coaxial by construction.
fn moves_like(a: &impl Turns, b: &impl Turns) -> bool {
    if a.is_ball_joint() || b.is_ball_joint() {
        return a.is_ball_joint() && b.is_ball_joint() && a.turn_pivot().distance(b.turn_pivot()) <= 2.0;
    }
    if on_one_line(a, b) {
        return true;
    }
    if a.is_measured() && b.is_measured() {
        return false;
    }
    let between = b.turn_pivot() - a.turn_pivot();
    if between.length() <= 2.0 {
        return true;
    }
    let between = between.normalize();
    [a.turn_axis(), b.turn_axis()].iter().any(|axis| between.dot(axis.normalize_or(Vec3::Y)).abs() >= 0.95)
}

trait Turns {
    fn turn_axis(&self) -> Vec3;
    fn turn_pivot(&self) -> Vec3;
    fn is_ball_joint(&self) -> bool;
    /// Whether the axis came from a connector rather than from boxes.
    fn is_measured(&self) -> bool;
}

/// What decides where a loose piece attaches, strongest first. Each outranks
/// everything below it put together, so the order is the rule.
///
/// 1. the same assembly — the piece is a chunk of it;
/// 2. a dangling hinge leaf — a small moving half of a joint with nothing
///    on it, which is a hinge built for exactly this;
/// 3. kin: the parent assembly, a child, or a sibling;
/// 4. a connector of one part pointing into the other — it was meant to go
///    in and stopped short;
/// 5. and only then how much the two overlap.
///
/// Kin above facing, and it was measured the other way round first: a
/// shoulder section's side stud pointing at a torso brick looks exactly like
/// a hip plate's studs pointing at its bracket — a stud at a wall, no
/// cavity, in both — and only the assemblies tell them apart.
const SAME_ASSEMBLY: i64 = i64::MAX / 4;
const DANGLING: i64 = i64::MAX / 8;
const KIN: i64 = i64::MAX / 16;
const FACING: i64 = i64::MAX / 32;
/// How big a piece can be and still be a bare hinge leaf.
const DANGLING_LEAF: usize = 20;
/// How far short of the other part a connector may stop and still count as
/// pointing into it. A stud is 4 LDU tall; this is a probe at its middle.
const FACING_REACH: f32 = 2.5;

/// Whether some connector of `a` points at `b` and all but touches it.
///
/// The connector's base must be *outside* `b`: a stud whose base is already
/// inside another part is not pointing at it, it is through it. The shipped
/// model's shoulder armour has a side stud buried 7 LDU into a torso brick —
/// a collision the author never resolved — and that read as facing.
fn facing(a: &impl HasConnectors, b: &impl HasShape) -> bool {
    a.connectors_of().iter().any(|(pos, axis)| {
        let probe = *pos + *axis * FACING_REACH;
        let shape = b.shape_of();
        shape.clamp_into(*pos).distance(*pos) > 0.25
            && shape.clamp_into(probe).distance(probe) <= FACING_REACH
    })
}

/// How far two parts' boxes go into each other, in LDU: the deepest any
/// sample of either sits inside the other. Touching parts score about zero;
/// parts the author left overlapping score their overlap.
fn penetration(a: &Oriented, b: &Oriented) -> f32 {
    inserted_depth(&b.samples(), a).max(inserted_depth(&a.samples(), b))
}

/// Deeper than this and two parts are colliding, not meeting. A stud goes 4
/// LDU into a tube, but that is a confirmed connection and never comes here.
///
/// Two, not one: the shipped model's left shoulder armour is pushed 1.3–1.8
/// LDU into the hinge leaf it hangs from, and its right shoulder's side stud
/// is 1.5 LDU into a torso brick it does not belong to. Depth cannot tell
/// those apart; the tiers above do, and this only has to catch the gross
/// overlaps.
const COLLIDING_DEPTH: f32 = 2.0;
/// Taken off a contact's score when the two parts collide. Larger than every
/// tier above put together, so a collision is the last thing tried.
const COLLIDING: i64 = i64::MAX / 2;

trait HasConnectors {
    fn connectors_of(&self) -> &[(Vec3, Vec3)];
}
trait HasShape {
    fn shape_of(&self) -> &Oriented;
}

/// A pair of parts, in a fixed order, so the same joint has the same key
/// however it was found.
pub type PartPair = (PartInstanceId, PartInstanceId);

/// Put a pair in that order.
pub fn pair(a: PartInstanceId, b: PartInstanceId) -> PartPair {
    if a <= b { (a, b) } else { (b, a) }
}

/// What a builder changed about one joint.
///
/// Every field is an override, and `None` means *whatever auto-rigging said*.
/// Keeping them separate matters: a builder who corrects an axis and then
/// re-rigs should keep the correction and still get the new pivot.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct JointTuning {
    pub port: Option<Port>,
    /// World LDU.
    pub pivot: Option<Vec3>,
    pub axis: Option<Vec3>,
    pub limits: Option<Limits>,
    /// See [`Joint::locked`].
    pub locked: bool,
    pub axis_locked: [bool; 3],
    pub twist: Option<Limits>,
    pub checked: bool,
}

impl JointTuning {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// The corrections a builder made to what auto-rigging found.
///
/// **Keyed by part, never by segment or joint.** Segments and joints are
/// numbered afresh on every rebuild, so an edit filed under a number would
/// land on a different joint the moment anything changed — which is the same
/// reason [`PoseLibrary`] is keyed by parts.
///
/// The whole of this follows from one idea, and it is the idea the rig is
/// built on: **a joint is an edge, not a part.** Adding an edge cuts whatever
/// body it runs through; removing one lets the two bodies merge. So "split
/// this body" and "merge these bodies" are not separate machinery — they are
/// [`RigEdits::cut`] and [`RigEdits::weld`], and the segmentation does the
/// rest.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RigEdits {
    /// Joints the builder cut that auto-rigging did not find.
    pub cuts: Vec<(PartPair, Port)>,
    /// Joints auto-rigging found that the builder says do not move.
    pub welds: HashSet<PartPair>,
    /// Parts forced into one body even where nothing joins them — for the
    /// piece held by something none of this can see.
    pub bonds: Vec<PartPair>,
    /// Per-joint overrides.
    pub tuning: HashMap<PartPair, JointTuning>,
    /// The part the builder said holds still. Saved, so the next session
    /// hangs the model from the same place.
    pub root: Option<PartInstanceId>,
    /// Parts named as places to pull the model by — a hand, a foot — for
    /// inverse kinematics. See [`crate::ik`].
    pub effectors: Vec<Effector>,
    /// What the builder decided about connections: candidates rejected and
    /// connections locked. Not read by the rig; kept here because these are
    /// the builder's corrections too, saved and undone with the rest.
    pub connections: crate::decisions::Decisions,
}

/// A part named as something to pull the model by.
#[derive(Debug, Clone, PartialEq)]
pub struct Effector {
    pub part: PartInstanceId,
    /// What the builder calls it: "Hand L", "Foot R".
    pub label: String,
    /// How many joints above it may turn.
    pub chain: u8,
    /// Held where it is while another effector is dragged.
    pub pinned: bool,
}

impl RigEdits {
    pub fn is_empty(&self) -> bool {
        self.cuts.is_empty()
            && self.welds.is_empty()
            && self.bonds.is_empty()
            && self.tuning.values().all(JointTuning::is_empty)
            && self.root.is_none()
            && self.effectors.is_empty()
            && self.connections.is_empty()
    }

    /// Cut here: an articulated edge between two parts. Splits whatever body
    /// runs through them.
    pub fn cut(&mut self, a: PartInstanceId, b: PartInstanceId, port: Port) {
        let key = pair(a, b);
        self.welds.remove(&key);
        self.cuts.retain(|(k, _)| *k != key);
        self.cuts.push((key, port));
    }

    /// Weld shut: this joint does not move. The two bodies become one.
    pub fn weld(&mut self, a: PartInstanceId, b: PartInstanceId) {
        let key = pair(a, b);
        self.cuts.retain(|(k, _)| *k != key);
        self.tuning.remove(&key);
        self.welds.insert(key);
    }

    /// Hold two parts together that nothing else does.
    pub fn bond(&mut self, a: PartInstanceId, b: PartInstanceId) {
        let key = pair(a, b);
        if !self.bonds.contains(&key) {
            self.bonds.push(key);
        }
    }

    /// Forget every correction about one joint.
    pub fn forget(&mut self, a: PartInstanceId, b: PartInstanceId) {
        let key = pair(a, b);
        self.cuts.retain(|(k, _)| *k != key);
        self.welds.remove(&key);
        self.bonds.retain(|k| *k != key);
        self.tuning.remove(&key);
    }

    pub fn tune(&mut self, a: PartInstanceId, b: PartInstanceId) -> &mut JointTuning {
        self.tuning.entry(pair(a, b)).or_default()
    }

    /// Drop any edit naming a part the model no longer has.
    pub fn retain_parts(&mut self, present: &HashSet<PartInstanceId>) {
        let keep = |(a, b): &PartPair| present.contains(a) && present.contains(b);
        self.cuts.retain(|(k, _)| keep(k));
        self.welds.retain(keep);
        self.bonds.retain(keep);
        self.tuning.retain(|k, _| keep(k));
        if self.root.is_some_and(|r| !present.contains(&r)) {
            self.root = None;
        }
        self.effectors.retain(|e| present.contains(&e.part));
        self.connections.retain_parts(present);
    }
}

/// What came out wrong, or could have.
///
/// Auto-rigging always produces *something*; these are the ways that something
/// can be worth arguing with, and they are worth showing rather than hiding.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RigCheck {
    /// Joints whose two parts landed in one body. Both halves are held by the
    /// same thing — usually a third part bridging them — so the joint cannot
    /// move, and offering it would be offering a control that does nothing.
    pub welded_shut: usize,
    /// Joint parts whose boxes meet but neither of which goes into the other.
    /// A socket beside a ball is not a ball in a socket.
    pub rejected: usize,
    /// Joints between two parts that are also held rigidly — a ball whose
    /// plate is studded to the socket's. They do not move.
    pub locked: usize,
    /// Pieces joined to the model by nothing confirmed, attached to what they
    /// are most buried in. See the pipeline in [`auto_rig_edited`].
    pub inferred: usize,
    pub inferred_parts: usize,
    /// Second and further joints between the **same two pieces** — a hinge
    /// line with two knuckles, a wing held by four clips. Not a lost degree
    /// of freedom: it is the same one found more than once, and the rig
    /// offers it as one control, which is right.
    pub doubled: usize,
    /// Articulated edges that closed a loop through **three or more** pieces.
    /// A LEGO model is a graph, not a tree — Technic frames are full of loops
    /// — and posing walks a tree, so one edge of each loop cannot be used.
    /// This one *is* a degree of freedom that cannot be offered.
    pub loops: usize,
    /// Separate pieces. More than one means the model is in pieces: a weapon,
    /// a stand, or something held by a connection none of this can see.
    pub roots: usize,
    /// Roots with no joint at all — parts that move with nothing.
    pub islands: usize,
    /// Small pieces jointed at both ends to two levels of the tree, hung
    /// from the deeper one so they follow it. A guess about what a builder
    /// wants to see; the honest answer is inverse kinematics.
    pub rehung: usize,
    pub island_parts: usize,
    /// Ball-and-socket pairs taken as joints although the ball is not seated:
    /// each half is in no other joint and each is the other's nearest
    /// complement. See the rescue pass in [`auto_rig_measured`].
    pub unseated: usize,
}

impl RigCheck {
    /// Whether anything here is worth a builder's attention.
    pub fn is_clean(&self) -> bool {
        self.welded_shut == 0 && self.loops == 0 && self.roots <= 1 && self.islands == 0
    }
}

/// A model's segments and the joints between them.
#[derive(Debug, Clone, Default)]
pub struct Rig {
    pub segments: Vec<Segment>,
    pub joints: Vec<Joint>,
    /// The part a builder named as the one that holds still, if any.
    pub held: Option<PartInstanceId>,
    /// The segments nothing hangs from — what stays put when a joint turns.
    ///
    /// A list, not one: a model is a forest until every part is joined to
    /// every other by something this understands, and it never is. Each
    /// disconnected piece gets its own root rather than being dropped.
    pub roots: Vec<SegmentId>,
    /// What auto-rigging is not sure about. See [`RigCheck`].
    pub check: RigCheck,
    /// Every relation between two parts that was considered, and what was
    /// decided — the answer to "why are these two in one piece?".
    pub links: Vec<Link>,
    children: HashMap<SegmentId, Vec<JointId>>,
    of_part: HashMap<PartInstanceId, SegmentId>,
}

impl Rig {
    /// A rig put together by hand, for a test that needs one exact shape.
    #[cfg(test)]
    pub(crate) fn assembled(segments: Vec<Segment>, joints: Vec<Joint>, roots: Vec<SegmentId>) -> Self {
        let mut children: HashMap<SegmentId, Vec<JointId>> = HashMap::new();
        for j in &joints {
            children.entry(j.parent).or_default().push(j.id);
        }
        let of_part = segments.iter().flat_map(|s| s.parts.iter().map(move |p| (*p, s.id))).collect();
        Self { segments, joints, roots, children, of_part, ..Self::default() }
    }

    pub fn segment(&self, id: SegmentId) -> Option<&Segment> {
        self.segments.iter().find(|s| s.id == id)
    }

    pub fn joint(&self, id: JointId) -> Option<&Joint> {
        self.joints.iter().find(|j| j.id == id)
    }

    /// Which segment a part moves with.
    pub fn segment_of(&self, part: PartInstanceId) -> Option<SegmentId> {
        self.of_part.get(&part).copied()
    }

    /// The joints hanging directly off a segment.
    pub fn children_of(&self, id: SegmentId) -> &[JointId] {
        self.children.get(&id).map(Vec::as_slice).unwrap_or(&[])
    }

    /// Every part that moves when a joint turns: the child segment and
    /// everything hanging off it.
    ///
    /// Bounded by the number of segments, so a rig that somehow contained a
    /// cycle cannot spin here.
    pub fn moved_by(&self, joint: JointId) -> Vec<PartInstanceId> {
        let Some(joint) = self.joint(joint) else { return Vec::new() };
        let mut out = Vec::new();
        let mut seen: HashSet<SegmentId> = HashSet::new();
        let mut queue = VecDeque::from([joint.child]);
        while let Some(id) = queue.pop_front() {
            if !seen.insert(id) {
                continue;
            }
            if let Some(segment) = self.segment(id) {
                out.extend(segment.parts.iter().copied());
            }
            for child in self.children_of(id) {
                if let Some(j) = self.joint(*child) {
                    queue.push_back(j.child);
                }
            }
        }
        out.sort_unstable();
        out
    }

    /// The joint that moves a part most directly.
    ///
    /// The one whose child segment the part is in — every joint above it in
    /// the tree moves the part too, but this is the one a builder means when
    /// they click that brick and expect to bend the nearest thing to it.
    pub fn joint_of_part(&self, part: PartInstanceId) -> Option<JointId> {
        let segment = self.segment_of(part)?;
        self.joints.iter().find(|j| j.child == segment).map(|j| j.id)
    }

    /// Every joint in tree order, with how deep it hangs.
    pub fn joint_tree(&self) -> Vec<(JointId, usize)> {
        self.tree()
            .into_iter()
            .filter_map(|(_, depth, via)| via.map(|j| (j, depth.saturating_sub(1))))
            .collect()
    }

    /// Segments in tree order, with their depth, each under its parent.
    pub fn tree(&self) -> Vec<(SegmentId, usize, Option<JointId>)> {
        let mut out = Vec::new();
        let mut seen: HashSet<SegmentId> = HashSet::new();
        let mut stack: Vec<(SegmentId, usize, Option<JointId>)> =
            self.roots.iter().rev().map(|r| (*r, 0usize, None)).collect();
        while let Some((id, depth, via)) = stack.pop() {
            if !seen.insert(id) {
                continue;
            }
            out.push((id, depth, via));
            let mut kids: Vec<JointId> = self.children_of(id).to_vec();
            kids.reverse();
            for joint in kids {
                if let Some(j) = self.joint(joint) {
                    stack.push((j.child, depth + 1, Some(joint)));
                }
            }
        }
        out
    }

    /// Everything decided about one part: what holds it, what it turns in,
    /// and what was considered and turned down.
    pub fn links_of(&self, part: PartInstanceId) -> Vec<&Link> {
        self.links.iter().filter(|l| l.parts.0 == part || l.parts.1 == part).collect()
    }

    /// Segments holding more than one part, largest first — the ones worth
    /// showing in a list of thousands.
    pub fn significant(&self) -> Vec<&Segment> {
        let mut out: Vec<&Segment> = self.segments.iter().filter(|s| s.parts.len() > 1).collect();
        out.sort_by_key(|s| std::cmp::Reverse(s.parts.len()));
        out
    }
}

/// What rigging needs to know about a part.
pub trait PartShapes {
    fn extent(&self, part: PartId) -> litor_model::Extent;
    fn joint(&self, part: PartId) -> Option<PartJoint>;

    /// The part's connectors in part space: where they are, and which way
    /// they point out of the part.
    fn connectors(&self, part: PartId) -> Vec<(Vec3, Vec3)> {
        let _ = part;
        Vec::new()
    }

    /// Points on the part's surface, in part space — enough to tell whether
    /// it has gone *into* another part rather than merely against it.
    ///
    /// By default the corners, face centres and centre of [`mesh_box`].
    ///
    /// [`mesh_box`]: PartShapes::mesh_box
    fn surface(&self, part: PartId) -> Vec<Vec3> {
        let (lo, hi) = self.mesh_box(part);
        let (lo, hi) = (lo.min(hi), lo.max(hi));
        let mid = (lo + hi) * 0.5;
        let mut out = vec![mid];
        for i in 0..8 {
            out.push(Vec3::new(
                if i & 1 == 0 { lo.x } else { hi.x },
                if i & 2 == 0 { lo.y } else { hi.y },
                if i & 4 == 0 { lo.z } else { hi.z },
            ));
        }
        for k in 0..3 {
            for v in [lo[k], hi[k]] {
                let mut c = mid;
                c[k] = v;
                out.push(c);
            }
        }
        out
    }

    /// The box the part's **geometry** occupies, in part space.
    ///
    /// Not its footprint. A ball joint's whole point is the stalk sticking out
    /// of the plate, and the footprint of "Plate 1 x 2 with Ball Joint-8 on
    /// End" is one plate by two — the ball is not in it. Working out where two
    /// parts meet from boxes that do not contain the features they meet by is
    /// how the pivot ended up somewhere other than the joint.
    fn mesh_box(&self, part: PartId) -> (Vec3, Vec3) {
        let extent = self.extent(part);
        let (lo, hi) = (extent.local_min(), extent.local_max());
        (
            Vec3::new(lo.x as f32, lo.y as f32, lo.z as f32),
            Vec3::new(hi.x as f32, hi.y as f32, hi.z as f32),
        )
    }
}

impl PartShapes for litor_parts::Catalog {
    fn extent(&self, part: PartId) -> litor_model::Extent {
        self.size(part).extent()
    }
    fn joint(&self, part: PartId) -> Option<PartJoint> {
        litor_parts::Catalog::joint(self, part)
    }
    fn mesh_box(&self, part: PartId) -> (Vec3, Vec3) {
        let (lo, hi) = self.mesh(part).bounds();
        (Vec3::from(lo), Vec3::from(hi))
    }
    /// Vertices, triangle centroids and edge midpoints. Vertices alone miss a
    /// rod through a clip: a cylinder has vertices only at its two ends.
    fn surface(&self, part: PartId) -> Vec<Vec3> {
        let mesh = self.mesh(part);
        let at = |k: u32| Vec3::from(mesh.vertices[k as usize].position);
        let mut out: Vec<Vec3> = mesh.vertices.iter().map(|v| Vec3::from(v.position)).collect();
        for t in mesh.indices.chunks_exact(3) {
            let (a, b, c) = (at(t[0]), at(t[1]), at(t[2]));
            out.extend([(a + b + c) / 3.0, (a + b) * 0.5, (b + c) * 0.5, (c + a) * 0.5]);
        }
        out
    }
    fn connectors(&self, part: PartId) -> Vec<(Vec3, Vec3)> {
        litor_parts::Catalog::connectors(self, part)
            .iter()
            .map(|c| (c.position, c.axis))
            .collect()
    }
}

/// A part's geometry box, where it is in the world.
#[derive(Debug, Clone, Copy)]
struct Oriented {
    /// Part space → world.
    matrix: glam::Mat4,
    /// World → part space.
    inverse: glam::Mat4,
    lo: Vec3,
    hi: Vec3,
}

impl Oriented {
    /// A point of `other`'s box pulled into this one, as near as it can get.
    fn clamp_into(&self, world: Vec3) -> Vec3 {
        let local = self.inverse.transform_point3(world);
        self.matrix.transform_point3(local.clamp(self.lo, self.hi))
    }

    /// Corners, edge midpoints, face centres and the centre: 27 points that
    /// stand in for the box when asking how far it goes into another.
    fn samples(&self) -> Vec<Vec3> {
        let mut out = Vec::with_capacity(27);
        for ix in 0..3 {
            for iy in 0..3 {
                for iz in 0..3 {
                    let t = |i: i32, lo: f32, hi: f32| lo + (hi - lo) * (i as f32 * 0.5);
                    out.push(self.matrix.transform_point3(Vec3::new(
                        t(ix, self.lo.x, self.hi.x),
                        t(iy, self.lo.y, self.hi.y),
                        t(iz, self.lo.z, self.hi.z),
                    )));
                }
            }
        }
        out
    }

    fn corners(&self) -> [Vec3; 8] {
        let mut out = [Vec3::ZERO; 8];
        for (i, slot) in out.iter_mut().enumerate() {
            *slot = self.matrix.transform_point3(Vec3::new(
                if i & 1 == 0 { self.lo.x } else { self.hi.x },
                if i & 2 == 0 { self.lo.y } else { self.hi.y },
                if i & 4 == 0 { self.lo.z } else { self.hi.z },
            ));
        }
        out
    }

    fn world_aabb(&self) -> Aabb {
        let (mut min, mut max) = (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY));
        for corner in self.corners() {
            min = min.min(corner);
            max = max.max(corner);
        }
        Aabb { min: min.to_array(), max: max.to_array() }
    }
}

/// Where two parts meet, as nearly as two boxes can say.
///
/// Each part's corners are pulled into the other's box and the results
/// averaged. It is an approximation of the shared region's centre, and a much
/// better one than the middle of two world-aligned boxes: those are drawn
/// around a *rotated* part and are far larger than it, so their overlap is a
/// region neither part is actually in.
/// The midpoint of the closest pair of surface samples of two parts.
///
/// [`meeting_point`] is the cheap answer and the right one where the two
/// really are fitted together; this is for the case where they only graze,
/// and the average of two boxes lands on neither. Only samples within
/// `NEAR` of the other part's box are looked at, which is what keeps an
/// otherwise quadratic measurement affordable.
fn nearest_meeting(a: &[Vec3], b: &[Vec3], a_shape: &Oriented, b_shape: &Oriented) -> Option<Vec3> {
    const NEAR: f32 = 12.0;
    let near = |points: &[Vec3], shape: &Oriented| -> Vec<Vec3> {
        points.iter().copied().filter(|p| p.distance(shape.clamp_into(*p)) <= NEAR).collect()
    };
    let (close_a, close_b) = (near(a, b_shape), near(b, a_shape));
    let mut best: Option<(f32, Vec3)> = None;
    for p in &close_a {
        for q in &close_b {
            let d = p.distance_squared(*q);
            if best.is_none_or(|(was, _)| d < was) {
                best = Some((d, (*p + *q) * 0.5));
            }
        }
    }
    best.map(|(_, middle)| middle)
}

fn meeting_point(a: &Oriented, b: &Oriented) -> Vec3 {
    let mut sum = Vec3::ZERO;
    let mut n = 0.0f32;
    for corner in b.corners() {
        sum += a.clamp_into(corner);
        n += 1.0;
    }
    for corner in a.corners() {
        sum += b.clamp_into(corner);
        n += 1.0;
    }
    sum / n
}

/// How much two boxes share, as a volume.
///
/// Ranks contacts; never decides them. What a stray piece belongs to is
/// whatever it is most buried in.
/// Whether two parts' geometry actually meets.
///
/// A separating-axis test on the two oriented boxes: if any of the six face
/// directions separates them, they do not touch. The nine edge-cross axes are
/// left out, so it errs towards saying yes — the safe direction here, since a
/// piece welded that should have bent refuses to bend, where one left apart
/// falls off the model.
/// Each box is grown by `skin` on every side first, because parts that are
/// meant to be flush do not always come out flush. The two halves of the
/// shipped model sit 0.3 LDU apart — 0.12 mm, a rounding error, far below any
/// clearance a real brick has — and with no skin at all nothing could ever
/// join them: the model came out in two pieces that could not be posed
/// against each other.
fn touching_within(a: &Oriented, b: &Oriented, skin: f32) -> bool {
    let separated = |frame: &Oriented, other: &Oriented| {
        let corners = other.corners().map(|c| frame.inverse.transform_point3(c));
        (0..3).any(|k| {
            let (lo, hi) = (frame.lo[k] - skin, frame.hi[k] + skin);
            corners.iter().all(|c| c[k] < lo) || corners.iter().all(|c| c[k] > hi)
        })
    };
    !separated(a, b) && !separated(b, a)
}

fn shared_volume(a: &Aabb, b: &Aabb) -> f32 {
    (0..3)
        .map(|k| (a.max[k].min(b.max[k]) - a.min[k].max(b.min[k])).max(0.0))
        .product()
}

fn overlaps(a: &Aabb, b: &Aabb) -> bool {
    overlaps_within(a, b, 0.0)
}

fn overlaps_within(a: &Aabb, b: &Aabb, skin: f32) -> bool {
    (0..3).all(|k| a.min[k] - skin <= b.max[k] && b.min[k] - skin <= a.max[k])
}

/// Which way a joint turns.
///
/// The first version used the line between the two parts' centres, which is
/// not a hinge line and was measured against the real thing: for the clips in
/// the shipped sample it came out all but perpendicular to the bar they grip
/// — a dot product of 0.17 where 1.0 would be right. Turning a clip about
/// that axis swings it through the model instead of around the rod.
///
/// Each family has something measurable instead:
///
/// * **A clip turns about the bar**, and a bar's axis is its own length.
/// * **A hinge and a click** interleave along the hinge line, so the region
///   the two parts share is longest in exactly that direction.
/// * **A turntable** stacks, so the shared region is *thinnest* along the axis
///   it spins about — the opposite rule, for the opposite shape.
/// * **A ball** has no one axis. The stalk it sits on is offered as the roll
///   axis and the panel turns it in three.
fn joint_axis(
    a: &impl AsPlaced,
    b: &impl AsPlaced,
    port_a: Port,
    port_b: Port,
    pivot: Vec3,
) -> Vec3 {
    let overlap_span = |k: usize| {
        (a.box_of().max[k].min(b.box_of().max[k]) - a.box_of().min[k].max(b.box_of().min[k])).abs()
    };
    let spans = [overlap_span(0), overlap_span(1), overlap_span(2)];
    let extreme = |longest: bool| {
        let mut best = 0usize;
        for k in 1..3 {
            let better = if longest { spans[k] > spans[best] } else { spans[k] < spans[best] };
            if better {
                best = k;
            }
        }
        [Vec3::X, Vec3::Y, Vec3::Z][best]
    };

    // Whether the region the two parts share is a disc rather than a rod.
    //
    // A hinge's knuckles interleave along a line: one long dimension, two
    // small. A rotation **disc** is the other shape — two large dimensions
    // and one thin — and it turns about the thin one, like a turntable.
    // Both are "click" joints by name, and giving the disc the long axis
    // spins it edge-over-edge instead of flat.
    let disc_like = || {
        let mut sorted = spans;
        sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        // Middle and largest within a half of each other: two broad
        // dimensions, so the small one is the axle.
        sorted[2] > 0.0 && sorted[1] / sorted[2] > 0.6
    };

    match (port_a, port_b) {
        (Port::Bar, _) => a.long_axis_of(),
        (_, Port::Bar) => b.long_axis_of(),
        (Port::Turntable, _) => extreme(false),
        (Port::Hinge | Port::Click, _) => extreme(!disc_like()),
        // A ball's stalk: from the body of the part that carries the ball, out
        // to the ball itself. The pivot is the ball now, so this is a real
        // measurement of the neck.
        //
        // The line between the two *parts'* centres was used before, and a
        // ball part is mostly not ball — "Plate 1 x 2 with Ball Joint-8 on
        // End" is a plate with a knob on the corner — so that line pointed
        // along the plate rather than along the neck, and every tilt came out
        // about the wrong axis.
        (Port::Ball, _) => (pivot - Vec3::from(a.box_of().center())).normalize_or(Vec3::Y),
        (_, Port::Ball) => (pivot - Vec3::from(b.box_of().center())).normalize_or(Vec3::Y),
        _ => (Vec3::from(b.box_of().center()) - Vec3::from(a.box_of().center()))
            .normalize_or(Vec3::Y),
    }
}

/// What [`joint_axis`] needs, so the helper can live outside the function that
/// builds the list.
trait AsPlaced {
    fn box_of(&self) -> &Aabb;
    fn long_axis_of(&self) -> Vec3;
}

/// Read a model's segments and joints.
///
/// `welded` is the part pairs held by a connection that cannot move — see
/// [`crate::connect::welded_pairs`]. A part joined to nothing is its own
/// segment, which is the honest answer: this cannot see clips, bars or hinges
/// as connectors, so a part held only by one of those looks loose.
pub fn auto_rig(
    model: &Model,
    parts: &impl PartShapes,
    welded: &[(PartInstanceId, PartInstanceId)],
) -> Rig {
    auto_rig_held(model, parts, welded, None)
}

/// The same, with one part named as the thing that must not move.
///
/// Every rule for choosing a root is a guess about which piece is the body,
/// and on a model built in an unusual way each of them can pick wrong. Rather
/// than add a fourth guess, this lets a builder point at the piece and say
/// *this one holds still* — the whole tree is then oriented away from it.
pub fn auto_rig_held(
    model: &Model,
    parts: &impl PartShapes,
    welded: &[(PartInstanceId, PartInstanceId)],
    held: Option<PartInstanceId>,
) -> Rig {
    auto_rig_full(model, parts, welded, &[], held)
}

/// The same, told about the turning connections as well.
///
/// See [`crate::connect::turning_pairs`]: a pin in a hole is a hinge whose
/// pivot and axis are the connector's own, which is a better answer than
/// anything a box can give.
pub fn auto_rig_full(
    model: &Model,
    parts: &impl PartShapes,
    welded: &[(PartInstanceId, PartInstanceId)],
    turning: &[crate::connect::TurningPair],
    held: Option<PartInstanceId>,
) -> Rig {
    auto_rig_edited(model, parts, welded, turning, held, &RigEdits::default())
}

/// The same, with the builder's corrections applied.
///
/// Auto-rigging is a reading of a model nobody annotated, and a reading can be
/// wrong. [`RigEdits`] is where a builder says so, and it says so in the same
/// terms the rig is built in — **edges**. A cut is an articulated edge added,
/// and the body it runs through falls in two on its own; a weld is one taken
/// away, and the two bodies become one on their own. Nothing here special-cases
/// "split this body" or "merge those": the segmentation below has not been
/// told that a builder was involved at all.
pub fn auto_rig_edited(
    model: &Model,
    parts: &impl PartShapes,
    welded: &[(PartInstanceId, PartInstanceId)],
    turning: &[crate::connect::TurningPair],
    held: Option<PartInstanceId>,
    edits: &RigEdits,
) -> Rig {
    auto_rig_measured(model, parts, welded, &[], turning, held, edits)
}

/// The same, told also which studs were **found inside** another part — see
/// [`crate::connect::insertions`]. Those are rigid connections like any
/// matched stud, and kept apart only so a builder asking why two parts are
/// one piece is told which way it was found.
pub fn auto_rig_measured(
    model: &Model,
    parts: &impl PartShapes,
    welded: &[(PartInstanceId, PartInstanceId)],
    inserted: &[(PartInstanceId, PartInstanceId)],
    turning: &[crate::connect::TurningPair],
    held: Option<PartInstanceId>,
    edits: &RigEdits,
) -> Rig {
    auto_rig_connected(model, parts, welded, inserted, turning, &[], held, edits)
}

/// The same, told also the joints the connectors found that are not pins —
/// see [`crate::connect::JointPair`].
///
/// Two things are done with them, and only these. Where the parts' names
/// found a joint between the same two parts, **where it turns is taken from
/// the connectors**: the ball's centre, the bar's line, the hinge line — the
/// names find *that* two parts are joined, and boxes put the pivot wherever
/// the two overlap, which on a ball joint is up to 22 LDU from the ball.
/// And where the names found none between two parts the connectors confirm
/// are joined by a ball, a bar, a hinge or a turntable, the joint is added:
/// a plate carrying a socket and a ball is read as a socket by its name, and
/// a limb whose name says "Ball Joints" in other words says nothing.
#[allow(clippy::too_many_arguments)]
pub fn auto_rig_connected(
    model: &Model,
    parts: &impl PartShapes,
    welded: &[(PartInstanceId, PartInstanceId)],
    inserted: &[(PartInstanceId, PartInstanceId)],
    turning: &[crate::connect::TurningPair],
    articulated: &[crate::connect::JointPair],
    held: Option<PartInstanceId>,
    edits: &RigEdits,
) -> Rig {
    struct Placed {
        id: PartInstanceId,
        joint: Option<PartJoint>,
        /// The geometry box, where it is — used for everything about the
        /// joint itself.
        shape: Oriented,
        /// The world box of that, for cheap rejection.
        shape_box: Aabb,
        /// Its connectors in the world: where each is and which way it faces
        /// out of the part.
        connectors: Vec<(Vec3, Vec3)>,
        /// The part's longest dimension, pointing where it points in the
        /// world. A bar's own length is the line a clip turns about, and it
        /// is the one thing about a joint's axis that can be measured rather
        /// than guessed.
        long_axis: Vec3,
    }

    impl AsPlaced for Placed {
        fn box_of(&self) -> &Aabb {
            &self.shape_box
        }
        fn long_axis_of(&self) -> Vec3 {
            self.long_axis
        }
    }
    impl HasConnectors for Placed {
        fn connectors_of(&self) -> &[(Vec3, Vec3)] {
            &self.connectors
        }
    }
    impl HasShape for Placed {
        fn shape_of(&self) -> &Oriented {
            &self.shape
        }
    }

    let placed: Vec<Placed> = model
        .iter()
        .map(|i| {
            let (lo, hi) = parts.mesh_box(i.part);
            let matrix = glam::Mat4::from_cols_array(&i.transform().to_mat4());
            let shape = Oriented {
                matrix,
                inverse: matrix.inverse(),
                lo: lo.min(hi),
                hi: lo.max(hi),
            };
            // Longest side of the *geometry*, not of the footprint: a bar is
            // a rod and its footprint is a single stud.
            let span = shape.hi - shape.lo;
            let local = if span.x >= span.y && span.x >= span.z {
                Vec3::X
            } else if span.y >= span.z {
                Vec3::Y
            } else {
                Vec3::Z
            };
            Placed {
                id: i.id,
                joint: parts.joint(i.part),
                shape_box: shape.world_aabb(),
                connectors: parts
                    .connectors(i.part)
                    .into_iter()
                    .map(|(pos, axis)| {
                        (matrix.transform_point3(pos), matrix.transform_vector3(axis).normalize_or(Vec3::Y))
                    })
                    .collect(),
                shape,
                long_axis: i.transform().transform_vector(local).normalize_or(Vec3::Y),
            }
        })
        .collect();
    if placed.is_empty() {
        return Rig::default();
    }

    // The pipeline, in the order it runs:
    //
    //   confirmed connectors ─┐
    //   inserted joint parts ─┼─► part-pair relations ─► rigid ─► union ─► bodies
    //   the builder's edits  ─┘                        └─► articulated ─► joints
    //
    // Three rules hold throughout, and each was learnt from breaking it:
    //
    // * **Touching is not connected.** Contact never joins two parts that
    //   something real already holds. It was the rule for a while (B.32) and
    //   it glued everything packed around a torso into the torso.
    // * **A joint part is not a joint.** A torso carrying four sockets has four
    //   places a joint *could* be, and a joint is only where a ball is in one.
    // * **Near is not mated.** See [`crate::connect::mates`].

    let index: HashMap<PartInstanceId, usize> =
        placed.iter().enumerate().map(|(i, p)| (p.id, i)).collect();
    let mut links: Vec<Link> = Vec::new();
    let mut check = RigCheck::default();

    // --- rigid: confirmed connectors ---------------------------------------
    let mut rigid: HashMap<PartPair, LinkKind> = HashMap::new();
    for (a, b) in inserted {
        if index.contains_key(a) && index.contains_key(b) && a != b {
            rigid.insert(pair(*a, *b), LinkKind::Inserted);
        }
    }
    // A matched connector is the better evidence, so it is written last and
    // wins where both found the same pair.
    for (a, b) in welded {
        if index.contains_key(a) && index.contains_key(b) && a != b {
            rigid.insert(pair(*a, *b), LinkKind::Connector);
        }
    }

    // --- articulated: joint parts, one inside the other ---------------------
    struct RawJoint {
        parts: (PartInstanceId, PartInstanceId),
        port: Port,
        pivot: Vec3,
        axis: Vec3,
        /// Which of `parts` moves: `Some(true)` the first, `Some(false)` the
        /// second, `None` when the description does not say.
        anchor: Option<bool>,
        kind: LinkKind,
        depth: Option<f32>,
    }
    impl Turns for RawJoint {
        fn turn_axis(&self) -> Vec3 {
            self.axis
        }
        fn turn_pivot(&self) -> Vec3 {
            self.pivot
        }
        fn is_ball_joint(&self) -> bool {
            self.port.is_ball()
        }
        fn is_measured(&self) -> bool {
            // A pin's, or a joint the connectors placed: those have no depth.
            self.kind == LinkKind::Turning || (matches!(self.kind, LinkKind::Port(_)) && self.depth.is_none())
        }
    }
    let mut raw: Vec<RawJoint> = Vec::new();
    /// One complementary pair that was not deep enough to be a joint, kept
    /// rather than thrown away so the rescue pass below can look at it again.
    struct Shallow {
        parts: (PartInstanceId, PartInstanceId),
        at: (usize, usize),
        port: (Port, Port),
        sex: (Option<Sex>, Option<Sex>),
        pivot: Vec3,
        depth: f32,
    }
    let mut shallow: Vec<Shallow> = Vec::new();
    // The measured ones first: a pin in a hole knows exactly where it turns.
    for turn in turning {
        if !index.contains_key(&turn.held) || !index.contains_key(&turn.moves) {
            continue;
        }
        raw.push(RawJoint {
            parts: (turn.held, turn.moves),
            port: Port::Pin,
            pivot: turn.pivot,
            axis: turn.axis.normalize_or(Vec3::Y),
            anchor: Some(false),
            kind: LinkKind::Turning,
            depth: None,
        });
    }

    // Where the surface samples of a part are, in the world — only ever asked
    // of joint parts, and only of those near a complementary one.
    let mut surfaces: HashMap<usize, Vec<Vec3>> = HashMap::new();
    let mut surface_of = |i: usize| -> Vec<Vec3> {
        surfaces
            .entry(i)
            .or_insert_with(|| {
                let inst = model.get(placed[i].id).expect("placed from the model");
                parts
                    .surface(inst.part)
                    .into_iter()
                    .map(|v| placed[i].shape.matrix.transform_point3(v))
                    .collect()
            })
            .clone()
    };
    // What the connectors say of a pair, by pair.
    let exact: HashMap<PartPair, &crate::connect::JointPair> = articulated
        .iter()
        .filter(|j| index.contains_key(&j.moves) && index.contains_key(&j.held) && j.moves != j.held)
        .map(|j| (pair(j.moves, j.held), j))
        .collect();
    // The pairs the names found a joint for, or turned down for being too
    // shallow: what is left of `exact` is what the names did not find.
    let mut named: HashSet<PartPair> = HashSet::new();
    for (i, a) in placed.iter().enumerate() {
        let Some(ja) = a.joint else { continue };
        for (k, b) in placed.iter().enumerate().skip(i + 1) {
            let Some(jb) = b.joint else { continue };
            if !ja.port.mates_with().contains(&jb.port) || !overlaps(&a.shape_box, &b.shape_box) {
                continue;
            }
            let here = exact.get(&pair(a.id, b.id)).copied();
            let mut pivot = meeting_point(&a.shape, &b.shape);
            if let Some(e) = here {
                pivot = e.pivot;
            }
            named.insert(pair(a.id, b.id));
            // How far one half goes into the other. Measured on the sample
            // before the threshold was chosen: of 124 complementary pairs
            // whose boxes overlap, 99 go 4 LDU or deeper and 25 go under 2 —
            // and **nothing at all lies between 2 and 4**. Parts that sit
            // against each other share a face and not a volume.
            let depth = inserted_depth(&surface_of(i), &b.shape)
                .max(inserted_depth(&surface_of(k), &a.shape));
            // The connectors confirm it is in, whatever the boxes' surface
            // samples say of how far.
            if depth < MIN_INSERTION && here.is_none() {
                shallow.push(Shallow {
                    parts: (a.id, b.id),
                    at: (i, k),
                    port: (ja.port, jb.port),
                    sex: (ja.sex, jb.sex),
                    pivot,
                    depth,
                });
                continue;
            }
            raw.push(RawJoint {
                parts: (a.id, b.id),
                port: ja.port,
                pivot,
                // Where it turns, measured: the line of a bar, a hinge or a
                // turntable. A ball keeps its stalk, from the box to the
                // pivot — which is now the ball.
                axis: match here {
                    Some(e) if !ja.port.is_ball() && e.axis.length_squared() > 0.5 => e.axis.normalize(),
                    _ => joint_axis(a, b, ja.port, jb.port, pivot),
                },
                // Which side holds still. `Some(true)` means the first part
                // moves, `Some(false)` the second. A part that is both halves
                // takes the opposite of whatever it is fitted to, which is the
                // only way two of them in a row can be told apart at all.
                anchor: match (ja.sex, jb.sex) {
                    (Some(Sex::Female), Some(Sex::Male | Sex::Either)) => Some(false),
                    (Some(Sex::Male | Sex::Either), Some(Sex::Female)) => Some(true),
                    (Some(Sex::Either), Some(Sex::Male)) => Some(false),
                    (Some(Sex::Male), Some(Sex::Either)) => Some(true),
                    _ => None,
                },
                kind: LinkKind::Port(ja.port),
                depth: if here.is_some() { None } else { Some(depth) },
            });
        }
    }

    // --- joints the connectors found and the names did not ------------------
    // A pair of parts the connection graph holds by a ball, a bar, a hinge or
    // a turntable, of which the names said nothing: a plate with a socket and
    // a ball is read as a socket, a limb with "Ball Joints" in its name is
    // read as none. The male half moves, as everywhere else.
    {
        let mut rest: Vec<&&crate::connect::JointPair> = exact.values().filter(|e| !named.contains(&pair(e.moves, e.held))).collect();
        rest.sort_by_key(|e| (e.held, e.moves));
        for e in rest {
            raw.push(RawJoint {
                parts: (e.moves, e.held),
                port: e.port,
                pivot: e.pivot,
                axis: if e.axis.length_squared() > 0.5 { e.axis.normalize() } else { Vec3::Y },
                anchor: Some(true),
                kind: LinkKind::Port(e.port),
                depth: None,
            });
        }
    }

    // --- a ball that never quite went into its socket -----------------------
    // Depth is the right test for *which* socket a ball is in, and the wrong
    // test for whether a socket has one. The shipped model has seven ball
    // socket bricks; three hold a ball 14 LDU deep and four have a ball a
    // single stud short of the cup — 1.3 to 2.0 LDU of overlap, thrown away by
    // the depth rule, and with it the shoulder joint on both arms. The builder
    // put a ball beside a socket on purpose; nothing else in the model is
    // shaped like that by accident.
    //
    // So a pair is rescued when three things hold at once:
    //
    // * **one half is in the other at all** — the depth is above zero. This is
    //   what keeps B.19's rule intact: a socket *beside* a ball shares a face
    //   with it and no volume, and in the sample every rejected pair that
    //   should stay rejected measures 0.00 or less while all four to rescue
    //   measure 1.32 to 1.98. The line between "beside" and "not far enough
    //   in" is exactly zero, and it is measured, not chosen;
    // * **neither half is in any other joint** — a socket that already holds a
    //   ball cannot be dragged onto a second one;
    // * **each is the other's nearest complement**, so a torso carrying spare
    //   sockets does not collect whatever ball drifts past.
    {
        let taken: HashSet<PartInstanceId> =
            raw.iter().flat_map(|j| [j.parts.0, j.parts.1]).collect();
        let mut nearest: HashMap<PartInstanceId, (i64, usize)> = HashMap::new();
        for (n, s) in shallow.iter().enumerate() {
            if s.depth <= 0.0 || taken.contains(&s.parts.0) || taken.contains(&s.parts.1) {
                continue;
            }
            let gap = (0..3)
                .map(|k| {
                    let (a, b) = (&placed[s.at.0].shape_box, &placed[s.at.1].shape_box);
                    (a.min[k] - b.max[k]).max(b.min[k] - a.max[k])
                })
                .fold(f32::NEG_INFINITY, f32::max);
            let key = ((gap * 1000.0) as i64, n);
            for part in [s.parts.0, s.parts.1] {
                let slot = nearest.entry(part).or_insert(key);
                if key < *slot {
                    *slot = key;
                }
            }
        }
        let mut rescued: HashSet<usize> = HashSet::new();
        for (n, s) in shallow.iter().enumerate() {
            if nearest.get(&s.parts.0).is_none_or(|(_, m)| *m != n)
                || nearest.get(&s.parts.1).is_none_or(|(_, m)| *m != n)
            {
                continue;
            }
            rescued.insert(n);
            let (pa, pb) = (&placed[s.at.0], &placed[s.at.1]);
            // **Where a joint turns is where the two parts meet, and for
            // these two that is not the middle of the overlap.**
            // [`meeting_point`] averages each box's corners clamped into the
            // other, which lands on the ball when the ball is buried in the
            // cup — 0.1 to 3.3 LDU off it on the sample's seated joints — and
            // drifts toward the two box centres when the halves only graze.
            // On the shoulders it came out 10.8 LDU off the ball, and tilting
            // the arm swung it off the torso instead of turning it in place.
            //
            // So for a rescue the pivot is measured off the **surfaces**:
            // the midpoint of the closest pair of surface samples, which is
            // on the ball because the ball is the part of a ball joint that
            // reaches its socket. Only the handful of rescued pairs pay for
            // it, and only points near the other part are looked at.
            let pivot =
                nearest_meeting(&surface_of(s.at.0), &surface_of(s.at.1), &pa.shape, &pb.shape)
                    .unwrap_or(s.pivot);
            raw.push(RawJoint {
                parts: s.parts,
                port: s.port.0,
                pivot,
                axis: joint_axis(pa, pb, s.port.0, s.port.1, pivot),
                anchor: match s.sex {
                    (Some(Sex::Female), Some(Sex::Male | Sex::Either)) => Some(false),
                    (Some(Sex::Male | Sex::Either), Some(Sex::Female)) => Some(true),
                    (Some(Sex::Either), Some(Sex::Male)) => Some(false),
                    (Some(Sex::Male), Some(Sex::Either)) => Some(true),
                    _ => None,
                },
                kind: LinkKind::Port(s.port.0),
                depth: Some(s.depth),
            });
            check.unseated += 1;
        }
        for (n, s) in shallow.iter().enumerate() {
            if rescued.contains(&n) {
                continue;
            }
            check.rejected += 1;
            links.push(Link {
                parts: pair(s.parts.0, s.parts.1),
                kind: LinkKind::Port(s.port.0),
                verdict: LinkVerdict::Shallow,
                at: s.pivot,
                depth: Some(s.depth),
            });
        }
    }

    // --- the builder's corrections -----------------------------------------
    // A weld says a joint does not move: its edge becomes rigid. A cut says it
    // does: its edge becomes articulated, and whatever held the two parts
    // rigidly is overruled — the builder is looking at the model and the
    // library's connectors are not. A bond is a rigid edge nothing else found.
    for key in &edits.welds {
        if !index.contains_key(&key.0) || !index.contains_key(&key.1) {
            continue;
        }
        raw.retain(|j| pair(j.parts.0, j.parts.1) != *key);
        rigid.insert(*key, LinkKind::Weld);
    }
    for key in &edits.bonds {
        if index.contains_key(&key.0) && index.contains_key(&key.1) {
            rigid.insert(*key, LinkKind::Bond);
        }
    }
    for ((a, b), port) in &edits.cuts {
        let (Some(&ia), Some(&ib)) = (index.get(a), index.get(b)) else { continue };
        rigid.remove(&(*a, *b));
        if raw.iter().any(|j| pair(j.parts.0, j.parts.1) == (*a, *b)) {
            continue;
        }
        let (pa, pb) = (&placed[ia], &placed[ib]);
        let pivot = meeting_point(&pa.shape, &pb.shape);
        raw.push(RawJoint {
            parts: (*a, *b),
            port: *port,
            pivot,
            axis: joint_axis(pa, pb, *port, *port, pivot),
            // Nothing in a hand-cut joint says which half is the socket, so
            // the tree decides, the same as for two parts that share a name.
            anchor: None,
            kind: LinkKind::Cut(*port),
            depth: None,
        });
    }

    // --- the same turn, found twice -------------------------------------------
    // A click rotation pin in a disk's ring is a click by its name and a pin in
    // a hole by its connectors. The connectors measured the line; the name
    // guessed it from boxes. Where both found the same two parts, the name's
    // joint turns about the measured line.
    {
        let measured: HashMap<PartPair, (Vec3, Vec3)> = raw
            .iter()
            .filter(|j| j.kind == LinkKind::Turning)
            .map(|j| (pair(j.parts.0, j.parts.1), (j.pivot, j.axis)))
            .collect();
        for j in raw.iter_mut() {
            if matches!(j.kind, LinkKind::Port(p) if !p.is_ball()) && j.depth.is_some() {
                if let Some((pivot, axis)) = measured.get(&pair(j.parts.0, j.parts.1)) {
                    j.pivot = *pivot;
                    j.axis = *axis;
                }
            }
        }
    }

    // --- part-pair relations -----------------------------------------------
    // Two parts can be held by a ball *and* by a stud. The stud wins: a ball
    // joint that is also bolted down does not move, and offering it as a
    // joint is offering a control that tears the model.
    raw.retain(|j| {
        let key = pair(j.parts.0, j.parts.1);
        if rigid.contains_key(&key) {
            check.locked += 1;
            links.push(Link {
                parts: key,
                kind: j.kind,
                verdict: LinkVerdict::Locked,
                at: j.pivot,
                depth: j.depth,
            });
            false
        } else {
            true
        }
    });
    for j in &raw {
        links.push(Link {
            parts: pair(j.parts.0, j.parts.1),
            kind: j.kind,
            verdict: LinkVerdict::Joint,
            at: j.pivot,
            depth: j.depth,
        });
    }

    // --- bodies ------------------------------------------------------------
    // Plain union over the rigid edges, and nothing else. No guard is needed
    // any more, and none is wanted: when bricks really do hold both sides of
    // a joint, the joint really is shut, and the check below says so.
    let mut parent: Vec<usize> = (0..placed.len()).collect();
    fn find(parent: &mut [usize], mut x: usize) -> usize {
        while parent[x] != x {
            parent[x] = parent[parent[x]];
            x = parent[x];
        }
        x
    }
    fn union(parent: &mut [usize], a: usize, b: usize) {
        let (ra, rb) = (find(parent, a), find(parent, b));
        if ra != rb {
            parent[ra.max(rb)] = ra.min(rb);
        }
    }
    let mut rigid_sorted: Vec<(PartPair, LinkKind)> = rigid.iter().map(|(k, v)| (*k, *v)).collect();
    rigid_sorted.sort_unstable_by_key(|(k, _)| *k);
    for ((a, b), kind) in &rigid_sorted {
        let (ia, ib) = (index[a], index[b]);
        union(&mut parent, ia, ib);
        links.push(Link {
            parts: (*a, *b),
            kind: *kind,
            verdict: LinkVerdict::Rigid,
            at: meeting_point(&placed[ia].shape, &placed[ib].shape),
            depth: None,
        });
    }

    // --- how many ways two pieces can really move ---------------------------
    // Joints are found one pair of parts at a time, and a pair of parts is not
    // what moves. Two rules, both measured on the sample before they were
    // written, turn the pairs into what the pieces can actually do.
    {
        // A pin is not a piece. A Technic pin joining two bricks is found as
        // two turning joints — pin in the first brick, pin in the second — and
        // left alone the pin became a piece of one part between them, with
        // one of its joints carrying 2,087 parts. The two bricks turn against
        // each other about the pin, once. So a part with nothing rigid holding
        // it, turning in two or more parts about one line, goes with the
        // first of them and keeps the other as the joint.
        let mut rigid_count: HashMap<usize, usize> = HashMap::new();
        for ((a, b), _) in &rigid_sorted {
            *rigid_count.entry(index[a]).or_default() += 1;
            *rigid_count.entry(index[b]).or_default() += 1;
        }
        // **A click rotation pin's friction end is how the arm is held, not a
        // joint.** "Technic Pin with Friction with Click Rotation Pin" is an L:
        // a friction pin through a hole of the arm, and a click end in the
        // ring of a rotation disk, at right angles to it. The disk's ring is
        // the joint. The friction end, found as a pin in a hole about a line
        // at right angles to the ring, gave the pin two joints on two lines,
        // so it stayed a piece of one part between the disk and the arm — a
        // joint that moves a pin, with the arm hung from the disk about a
        // line read off boxes. A part named for clicking, turning in a hole of
        // one that is not, is held there.
        let mut welded_pins: HashSet<usize> = HashSet::new();
        let clicks = |id: PartInstanceId| index.get(&id).is_some_and(|i| placed[*i].joint.is_some_and(|j| j.port == Port::Click));
        // Only where the click end is in a ring: a click pin in a beam and
        // nothing else is a pin turning in a beam, and that is a joint.
        let ringed: HashSet<PartInstanceId> = raw
            .iter()
            .filter(|j| j.kind == LinkKind::Port(Port::Click))
            .flat_map(|j| [j.parts.0, j.parts.1])
            .collect();
        let mut clicked: Vec<usize> = (0..raw.len())
            .filter(|&n| {
                let (held, pin) = raw[n].parts;
                raw[n].kind == LinkKind::Turning && clicks(pin) && !clicks(held) && ringed.contains(&pin)
            })
            .collect();
        clicked.sort_unstable();
        // Those pins are the arm's now: the rules below, which would weld a
        // pin to the first part it turns in, leave them be.
        let mut arm_pins: HashSet<usize> = HashSet::new();
        for n in clicked {
            let (held, pin) = (raw[n].parts.0, raw[n].parts.1);
            arm_pins.insert(index[&pin]);
            union(&mut parent, index[&pin], index[&held]);
            welded_pins.insert(n);
            let key = pair(pin, held);
            if let Some(l) = links.iter_mut().find(|l| l.parts == key && l.verdict == LinkVerdict::Joint) {
                l.verdict = LinkVerdict::Rigid;
            }
        }
        // Every single-line joint a part is in — a pin hole, and also the
        // click a click-rotation pin makes on its far end: both turn it about
        // its own axis, so it is one rotation found twice.
        let mut turning_of: HashMap<usize, Vec<usize>> = HashMap::new();
        for (n, j) in raw.iter().enumerate() {
            if j.port.is_ball() || welded_pins.contains(&n) {
                continue;
            }
            for part in [j.parts.0, j.parts.1] {
                turning_of.entry(index[&part]).or_default().push(n);
            }
        }
        // A pin in a hole that holds nothing else turns nothing: it is a
        // spinning pin, and offering it as a joint is a control that moves one
        // part. It goes with its hole.
        //
        // "A pin" is read off its shape: a rod no thicker than a pin and no
        // longer than two studs. A brick turning on a pin is a joint whatever
        // else it holds; the pin spinning in it is not.
        let rod_like = |i: usize| {
            let span = placed[i].shape.hi - placed[i].shape.lo;
            let mut s = [span.x, span.y, span.z];
            s.sort_by(f32::total_cmp);
            s[1] <= 14.0 && s[2] <= 44.0
        };
        let mut lone: Vec<(usize, usize)> = turning_of
            .iter()
            .filter(|(part, js)| js.len() == 1 && !rigid_count.contains_key(*part) && !arm_pins.contains(*part) && rod_like(**part))
            .filter(|(_, js)| raw[js[0]].kind == LinkKind::Turning)
            .map(|(part, js)| (*part, js[0]))
            .collect();
        lone.sort_unstable();
        for (pin, n) in lone {
            let j = &raw[n];
            let other = if index[&j.parts.0] == pin { j.parts.1 } else { j.parts.0 };
            union(&mut parent, pin, index[&other]);
            welded_pins.insert(n);
            let key = pair(placed[pin].id, other);
            if let Some(l) = links.iter_mut().find(|l| l.parts == key && l.verdict == LinkVerdict::Joint) {
                l.verdict = LinkVerdict::Rigid;
            }
        }

        let mut pins: Vec<(usize, Vec<usize>)> = turning_of
            .into_iter()
            // A part that is both halves of a joint — a rotation disk, a ring
            // for one click pin and a pin for another ring — carries joints
            // and is not a pin between them.
            .filter(|(part, js)| js.len() >= 2 && !rigid_count.contains_key(part) && !arm_pins.contains(part) && placed[*part].joint.is_none_or(|j| j.sex != Some(Sex::Either)))
            .collect();
        pins.sort_unstable();
        for (pin, js) in pins {
            // Only a part that actually is a pin: at least one of its joints
            // is a pin in a hole, and that one's axis is measured — so it is
            // the line the others are held to. A click's own axis is read off
            // boxes and can point anywhere; where it *is* cannot.
            let Some(&measured) = js.iter().find(|&&n| raw[n].kind == LinkKind::Turning) else {
                continue;
            };
            let line = &raw[measured];
            let one_line = js.iter().all(|&n| {
                let j = &raw[n];
                if j.kind == LinkKind::Turning {
                    on_one_line(j, line)
                } else {
                    let axis = line.axis.normalize_or(Vec3::Y);
                    let d = j.pivot - line.pivot;
                    (d - axis * d.dot(axis)).length() <= 6.0
                }
            });
            if !one_line || js.iter().any(|n| welded_pins.contains(n)) {
                continue;
            }
            // Weld it along the plain pin hole, so that what is left as the
            // joint is the one that says something — the click, if there is one.
            let n = js.iter().copied().find(|&n| raw[n].kind == LinkKind::Turning).unwrap_or(js[0]);
            let j = &raw[n];
            let other = if index[&j.parts.0] == pin { j.parts.1 } else { j.parts.0 };
            union(&mut parent, pin, index[&other]);
            welded_pins.insert(n);
            let key = pair(placed[pin].id, other);
            if let Some(l) = links.iter_mut().find(|l| l.parts == key && l.verdict == LinkVerdict::Joint) {
                l.verdict = LinkVerdict::Rigid;
            }
        }
        if !welded_pins.is_empty() {
            let mut n = 0;
            raw.retain(|_| {
                let keep = !welded_pins.contains(&n);
                n += 1;
                keep
            });
        }

        // --- touching, inside one assembly --------------------------------
        // Half the shipped model is in no confirmed connection: the library
        // draws curved slopes, tiles and half-height plates without the
        // primitives connectors are read from. Contact is the only evidence
        // left for them, and contact alone glued the two feet into one piece
        // and an arm to the torso it brushed (B.35).
        //
        // What makes contact mean something is **the author's assemblies.**
        // Two parts that touch *and* were put in the same submodel were
        // built together; two that touch across assemblies merely meet. A
        // model nobody split is one assembly, and there this is B.32's rule
        // unchanged. A joint still cannot be welded shut: both halves of one
        // are never joined, however they touch (B.33).
        {
            const SKIN: f32 = 0.5;
            let submodel_of: Vec<litor_model::SubmodelId> =
                placed.iter().map(|p| model.get(p.id).map_or(litor_model::SubmodelId::ROOT, |i| i.submodel)).collect();
            // The same assembly, exactly. Letting a part in a *containing*
            // assembly join what it touches was tried first, and the 85
            // parts the shipped model keeps at its top level — which contains
            // everything — glued the wings to the torso through them.
            let related = |a: usize, b: usize| submodel_of[a] == submodel_of[b];
            let across: HashSet<(usize, usize)> = raw
                .iter()
                .map(|j| {
                    let (a, b) = (index[&j.parts.0], index[&j.parts.1]);
                    (a.min(b), a.max(b))
                })
                .collect();

            // Which side of each joint a piece holds, by root.
            let mut sides: HashMap<usize, HashMap<usize, bool>> = HashMap::new();
            for (n, j) in raw.iter().enumerate() {
                for (part, side) in [(j.parts.0, false), (j.parts.1, true)] {
                    let root = find(&mut parent, index[&part]);
                    sides.entry(root).or_default().insert(n, side);
                }
            }

            const CELL: f32 = 40.0;
            let mut buckets: HashMap<[i32; 3], Vec<usize>> = HashMap::new();
            for (i, p) in placed.iter().enumerate() {
                let (lo, hi) = (
                    [0, 1, 2].map(|k| ((p.shape_box.min[k] - SKIN) / CELL).floor() as i32),
                    [0, 1, 2].map(|k| ((p.shape_box.max[k] + SKIN) / CELL).floor() as i32),
                );
                for x in lo[0]..=hi[0] {
                    for y in lo[1]..=hi[1] {
                        for z in lo[2]..=hi[2] {
                            buckets.entry([x, y, z]).or_default().push(i);
                        }
                    }
                }
            }
            let mut cells: Vec<&[i32; 3]> = buckets.keys().collect();
            cells.sort_unstable();
            let mut candidates: Vec<(i64, usize, usize)> = Vec::new();
            for cell in cells {
                let ids = &buckets[cell];
                for (n, &a) in ids.iter().enumerate() {
                    for &b in &ids[n + 1..] {
                        if across.contains(&(a.min(b), a.max(b)))
                            || !related(a, b)
                            || !overlaps_within(&placed[a].shape_box, &placed[b].shape_box, SKIN)
                            || !touching_within(&placed[a].shape, &placed[b].shape, SKIN)
                        {
                            continue;
                        }
                        let grown = |x: &Aabb| Aabb {
                            min: [x.min[0] - SKIN, x.min[1] - SKIN, x.min[2] - SKIN],
                            max: [x.max[0] + SKIN, x.max[1] + SKIN, x.max[2] + SKIN],
                        };
                        let shared = (shared_volume(&grown(&placed[a].shape_box), &grown(&placed[b].shape_box))
                            * 1000.0) as i64;
                        candidates.push((shared, a.min(b), a.max(b)));
                    }
                }
            }
            candidates.sort_unstable_by_key(|(v, a, b)| (std::cmp::Reverse(*v), *a, *b));
            candidates.dedup_by_key(|(_, a, b)| (*a, *b));
            for (_, a, b) in candidates {
                let (ra, rb) = (find(&mut parent, a), find(&mut parent, b));
                if ra == rb {
                    continue;
                }
                let empty = HashMap::new();
                let (ha, hb) = (sides.get(&ra).unwrap_or(&empty), sides.get(&rb).unwrap_or(&empty));
                if ha.iter().any(|(j, side)| hb.get(j).is_some_and(|o| o != side)) {
                    continue;
                }
                union(&mut parent, a, b);
                let root = find(&mut parent, a);
                let (gone, kept) = if root == ra { (rb, ra) } else { (ra, rb) };
                let taken = sides.remove(&gone).unwrap_or_default();
                sides.entry(kept).or_default().extend(taken);
                links.push(Link {
                    parts: pair(placed[a].id, placed[b].id),
                    kind: LinkKind::Contact,
                    verdict: LinkVerdict::Touching,
                    at: meeting_point(&placed[a].shape, &placed[b].shape),
                    depth: None,
                });
            }
        }

        // Two pieces joined in two places that do not share a line cannot
        // move at all. A hinge line with two knuckles still turns — that is
        // B.34's "found twice" — but two pins a stud apart hold a brick as
        // firmly as studs do. Merging can make new pairs of the kind, so it
        // repeats until nothing changes.
        loop {
            let mut groups: HashMap<(usize, usize), Vec<usize>> = HashMap::new();
            for (n, j) in raw.iter().enumerate() {
                let (a, b) = (find(&mut parent, index[&j.parts.0]), find(&mut parent, index[&j.parts.1]));
                if a != b {
                    groups.entry((a.min(b), a.max(b))).or_default().push(n);
                }
            }
            let mut locked: Vec<usize> = Vec::new();
            let mut hinges: Vec<(Vec<usize>, Vec3, Vec3)> = Vec::new();
            let mut keys: Vec<_> = groups.keys().copied().collect();
            keys.sort_unstable();
            for key in keys {
                let js = &groups[&key];
                if js.len() < 2 {
                    continue;
                }
                // **Two balls in a row are a hinge.** A hip built as two
                // sockets side by side, a ball of the leg in each, turns
                // about the line through the two balls and about nothing
                // else — one degree of freedom, not three and not none. Read
                // as two balls that disagree, it was locked, and the leg hung
                // from the torso by contact with the other foot.
                if js.iter().all(|&n| raw[n].port.is_ball()) {
                    let pivots: Vec<Vec3> = js.iter().map(|&n| raw[n].pivot).collect();
                    let (mut a, mut b, mut span) = (0, 0, 0.0f32);
                    for i in 0..pivots.len() {
                        for k in i + 1..pivots.len() {
                            let d = pivots[i].distance(pivots[k]);
                            if d > span {
                                (a, b, span) = (i, k, d);
                            }
                        }
                    }
                    if span <= 2.0 {
                        continue; // one ball, found more than once
                    }
                    let axis = (pivots[b] - pivots[a]) / span;
                    let collinear = pivots.iter().all(|p| {
                        let d = *p - pivots[a];
                        (d - axis * d.dot(axis)).length() <= 2.0
                    });
                    if collinear {
                        hinges.push((js.clone(), (pivots[a] + pivots[b]) * 0.5, axis));
                        continue;
                    }
                }
                let first = &raw[js[0]];
                let free = js.iter().all(|&n| moves_like(&raw[n], first));
                if !free {
                    union(&mut parent, key.0, key.1);
                    locked.extend(js.iter().copied());
                }
            }
            for (js, pivot, axis) in hinges {
                for n in js {
                    raw[n].port = Port::Hinge;
                    raw[n].pivot = pivot;
                    raw[n].axis = axis;
                }
            }
            if locked.is_empty() {
                break;
            }
            let locked: HashSet<usize> = locked.into_iter().collect();
            let mut n = 0;
            raw.retain(|j| {
                let lock = locked.contains(&n);
                n += 1;
                if lock {
                    check.locked += 1;
                    let key = pair(j.parts.0, j.parts.1);
                    if let Some(l) = links.iter_mut().find(|l| l.parts == key && l.verdict == LinkVerdict::Joint) {
                        l.verdict = LinkVerdict::Locked;
                    }
                }
                !lock
            });
        }
    }

    // --- what nothing holds ------------------------------------------------
    // 14% of the model this was measured on — 371 of 2,664 parts — is in no confirmed
    // connection at all. Curved slopes, tiles and 1 x 1 x ⅔ plates are drawn
    // in the library without the primitives connectors are read from, so to
    // this code they float. Leaving them floating was tried (B.21–B.31):
    // they sat still while the wing they are part of moved.
    //
    // So a piece of the model that is **joined to the rest by nothing** —
    // not a single confirmed connection and not a joint — is attached to what
    // it is most buried in. This is the only place contact is consulted, and
    // it is bounded so that it cannot do what contact used to do:
    //
    // * the connected model never reaches out; only a disconnected piece does,
    // * and it reaches out **once**, to one part,
    //
    // so no chain of attachments can ever join two pieces that are each
    // already connected. Every attachment is recorded as `Inferred`, counted,
    // and drawn in its own colour — it is a guess and it says so.
    {
        const SKIN: f32 = 0.5;
        let mut graph: Vec<usize> = parent.clone();
        for j in &raw {
            union(&mut graph, index[&j.parts.0], index[&j.parts.1]);
        }

        const CELL: f32 = 40.0;
        let mut buckets: HashMap<[i32; 3], Vec<usize>> = HashMap::new();
        for (i, p) in placed.iter().enumerate() {
            let (lo, hi) = (
                [0, 1, 2].map(|k| ((p.shape_box.min[k] - FACING_REACH) / CELL).floor() as i32),
                [0, 1, 2].map(|k| ((p.shape_box.max[k] + FACING_REACH) / CELL).floor() as i32),
            );
            for x in lo[0]..=hi[0] {
                for y in lo[1]..=hi[1] {
                    for z in lo[2]..=hi[2] {
                        buckets.entry([x, y, z]).or_default().push(i);
                    }
                }
            }
        }
        // The model proper: the biggest thing its own connections hold
        // together. Chosen **once**. Choosing it again each round would let a
        // cluster that grew by attachment take over, and the old model proper
        // would then be the one reaching out — joining two connected pieces
        // by contact, which is the one thing this pass must never do.
        let main = {
            let mut sizes: HashMap<usize, usize> = HashMap::new();
            for i in 0..placed.len() {
                *sizes.entry(find(&mut graph, i)).or_default() += 1;
            }
            sizes
                .into_iter()
                .max_by_key(|(root, n)| (*n, std::cmp::Reverse(*root)))
                .map_or(0, |(root, _)| root)
        };

        // Who each loose part touches, best first — worked out once. Only a
        // part outside the model proper ever chooses, so only those are asked.
        let mut touches: HashMap<usize, Vec<(i64, usize)>> = HashMap::new();
        let mut cells: Vec<&[i32; 3]> = buckets.keys().collect();
        cells.sort_unstable();
        let main_root = find(&mut graph, main);
        // Parts that are one half of a joint. A limb that nothing confirmed
        // holds is loose because its hinge plate is not studded to it — so
        // the hinge plate is where it belongs, before anything it merely
        // rests against. The shipped model's second leg leans on the first
        // foot and sits 0.3 LDU off its own hinge plate; the foot is bigger.
        // A hinge with nothing on it. The moving half of a joint that is a
        // small piece — a clip plate and the tile it is studded to, or one
        // handle plate — is a hinge leaf waiting for what it was built to
        // carry, and a loose assembly next to it belongs on it. The shipped
        // model's shoulder armour has no connection at all in the file; it
        // sits against a 12-part clip leaf hanging off the torso, against a
        // wing base, and against a torso brick, and only the leaf is right.
        //
        // What marks a bare leaf is that **its joint does not cross an
        // assembly**: the clip and the handle it turns on were put in the
        // same assembly by the author — the torso's — and the clip's few
        // parts are on the moving side only because the hinge is there. A
        // tail fin on a bar is a piece of its own, in its own assembly, and
        // a 77-part chunk of the torso once attached to one.
        let submodel_of: Vec<litor_model::SubmodelId> =
            placed.iter().map(|p| model.get(p.id).map_or(litor_model::SubmodelId::ROOT, |i| i.submodel)).collect();
        let dangling: HashSet<usize> = {
            let mut size: HashMap<usize, usize> = HashMap::new();
            for i in 0..placed.len() {
                *size.entry(find(&mut parent, i)).or_default() += 1;
            }
            let mut leaf_roots: HashSet<usize> = HashSet::new();
            for j in &raw {
                let (a, b) = (index[&j.parts.0], index[&j.parts.1]);
                if submodel_of[a] == submodel_of[b] {
                    for part in [a, b] {
                        let root = find(&mut parent, part);
                        if size[&root] <= DANGLING_LEAF {
                            leaf_roots.insert(root);
                        }
                    }
                }
            }
            (0..placed.len()).filter(|&i| leaf_roots.contains(&find(&mut parent, i))).collect()
        };
        // The author's assemblies, again. A loose piece is a chunk of *some*
        // assembly, and it belongs with the rest of that assembly before it
        // belongs anywhere it happens to lean: the shipped model's shoulder
        // sections (34 parts each) leaned on a torso brick and went into the
        // torso, and two 37-part chunks of the torso leaned on the arms and
        // went with them. Nearest kin first — the same assembly, then its
        // parent, its children and its siblings.
        let parent_of = |s: litor_model::SubmodelId| model.submodel(s).and_then(|m| m.parent);
        // Siblings only under a real assembly: every top-level assembly is a
        // child of the model itself, and calling the torso and a foot kin on
        // that account made everything kin of everything.
        let kin = |a: usize, b: usize| {
            let (sa, sb) = (submodel_of[a], submodel_of[b]);
            let (pa, pb) = (parent_of(sa), parent_of(sb));
            sa == sb
                || pa == Some(sb)
                || pb == Some(sa)
                || (pa.is_some() && pa == pb && pa != Some(litor_model::SubmodelId::ROOT))
        };
        for cell in cells {
            let ids = &buckets[cell];
            for (n, &i) in ids.iter().enumerate() {
                for &j in &ids[n + 1..] {
                    let (gi, gj) = (find(&mut graph, i), find(&mut graph, j));
                    if gi == gj || (gi == main_root && gj == main_root) {
                        continue;
                    }
                    let (a, b) = (&placed[i], &placed[j]);
                    // A connector of one pointing into the other outranks
                    // any amount of overlap, and reaches a little further
                    // than touching does. The second leg of the shipped
                    // model overlapped the first foot more than anything
                    // else in the model proper, and went there; its hip
                    // plate's studs were pointing straight at its bracket,
                    // 0.8 LDU short of going in — not touching, by the
                    // half-LDU skin, and not a candidate at all.
                    let facing = overlaps_within(&a.shape_box, &b.shape_box, FACING_REACH)
                        && (facing(a, b) || facing(b, a));
                    // The same assembly reaches as far as a facing connector
                    // does: a chunk of the torso two LDU off the rest of the
                    // torso is still the torso.
                    let same = submodel_of[i] == submodel_of[j];
                    let reach = if facing || same { FACING_REACH } else { SKIN };
                    if !facing
                        && (!overlaps_within(&a.shape_box, &b.shape_box, reach)
                            || !touching_within(&a.shape, &b.shape, reach))
                    {
                        continue;
                    }
                    let grown = |x: &Aabb| Aabb {
                        min: [x.min[0] - SKIN, x.min[1] - SKIN, x.min[2] - SKIN],
                        max: [x.max[0] + SKIN, x.max[1] + SKIN, x.max[2] + SKIN],
                    };
                    let shared =
                        (shared_volume(&grown(&a.shape_box), &grown(&b.shape_box)) * 1000.0) as i64;
                    let mut score = shared;
                    // Overlapping parts are a collision the author did not
                    // resolve, not a connection: the last thing to attach to.
                    if penetration(&a.shape, &b.shape) > COLLIDING_DEPTH {
                        score -= COLLIDING;
                    }
                    if same {
                        score += SAME_ASSEMBLY;
                    }
                    if facing {
                        score += FACING;
                    }
                    if dangling.contains(&i) || dangling.contains(&j) {
                        score += DANGLING;
                    }
                    if kin(i, j) {
                        score += KIN;
                    }

                    if gi != main_root {
                        touches.entry(i).or_default().push((score, j));
                    }
                    if gj != main_root {
                        touches.entry(j).or_default().push((score, i));
                    }
                }
            }
        }
        for list in touches.values_mut() {
            list.sort_unstable_by_key(|(v, j)| (std::cmp::Reverse(*v), *j));
            list.dedup();
        }

        let mut attached: HashSet<usize> = HashSet::new();
        // The tier of a score: what kind of evidence it rests on, with the
        // overlap volume masked off. Tiers are spaced 2^57 and more apart and
        // an overlap is far below that, so this is exact for the comparison
        // it is used in.
        let tier = |score: i64| score.div_euclid(1 << 56);
        loop {
            let mut members: HashMap<usize, Vec<usize>> = HashMap::new();
            for i in 0..placed.len() {
                members.entry(find(&mut graph, i)).or_default().push(i);
            }
            let main_root = find(&mut graph, main);
            let mut loose: Vec<(usize, Vec<usize>)> =
                members.into_iter().filter(|(root, _)| *root != main_root).collect();
            loose.sort_unstable_by_key(|(root, m)| (std::cmp::Reverse(m.len()), *root));

            // For each loose piece: its best way onto the model proper, and
            // its best way anywhere. A piece attaches only when the two rest
            // on the same kind of evidence — otherwise it **waits**. The
            // shoulder sections of the shipped model touched their own core
            // (kin) and a torso brick (a stud at a wall); in the first round
            // the core was not on the model proper yet, and taking the torso
            // brick then, because it was what was available, glued them to
            // the torso for good. Waiting a round put them on the core.
            //
            // If nothing attaches in a round on those terms, the single piece
            // with the best way onto the model proper takes it anyway: what
            // it is waiting for may never come.
            let mut ready: Vec<(i64, usize, usize, Vec<usize>)> = Vec::new();
            let mut fallback: Option<(i64, usize, usize, Vec<usize>)> = None;
            for (root, parts_in) in loose {
                if find(&mut graph, root) == find(&mut graph, main) {
                    continue;
                }
                // **Which piece** it lands on is decided by all of the contact
                // and not by the deepest single part of it. The model proper
                // is one connected thing, so every way onto it looks equally
                // good from here; what differs is the *body* on the far side
                // of each touch, and a loose chunk lying across two of them
                // used to go wherever one part happened to bite deepest. An
                // arm resting on the torso along six parts and clipping the
                // shoulder armour along one went to the armour.
                //
                // So the candidate bodies are ranked by **how much of the
                // piece meets each**: the best kind of evidence first, then
                // the number of parts that meet on those terms, then the
                // volume they share. Within the winner the best single pair
                // is the one recorded, so the link a builder is shown is
                // still the strongest one.
                /// How much of a loose piece meets one body of the model
                /// proper, on the best kind of evidence that body offers.
                #[derive(Clone, Copy)]
                struct Meeting {
                    tier: i64,
                    parts: usize,
                    bulk: i64,
                    best: (i64, usize, usize),
                }
                let mut anywhere: Option<i64> = None;
                let mut per_body: HashMap<usize, Meeting> = HashMap::new();
                for &i in &parts_in {
                    let mine = find(&mut graph, i);
                    for &(score, j) in touches.get(&i).into_iter().flatten() {
                        let there = find(&mut graph, j);
                        if there == mine {
                            continue;
                        }
                        if anywhere.is_none_or(|a| score > a) {
                            anywhere = Some(score);
                        }
                        if there != main_root {
                            continue;
                        }
                        let body = find(&mut parent, j);
                        let (tier, bulk) = (tier(score), score.rem_euclid(1 << 56));
                        let fresh = Meeting { tier, parts: 0, bulk: 0, best: (score, i, j) };
                        let slot = per_body.entry(body).or_insert(fresh);
                        match tier.cmp(&slot.tier) {
                            std::cmp::Ordering::Less => continue,
                            std::cmp::Ordering::Greater => *slot = fresh,
                            std::cmp::Ordering::Equal => {}
                        }
                        slot.parts += 1;
                        slot.bulk += bulk;
                        let (was, bi, bj) = slot.best;
                        if (score, std::cmp::Reverse((i, j))) > (was, std::cmp::Reverse((bi, bj))) {
                            slot.best = (score, i, j);
                        }
                    }
                }
                let Some((_, &Meeting { best: (score, i, j), .. })) =
                    per_body.iter().max_by_key(|(body, m)| {
                        (m.tier, m.parts, m.bulk, m.best.0, std::cmp::Reverse(**body))
                    })
                else {
                    continue;
                };
                if anywhere.is_none_or(|a| tier(a) <= tier(score)) {
                    ready.push((score, i, j, parts_in));
                } else if fallback.as_ref().is_none_or(|f| score > f.0) {
                    fallback = Some((score, i, j, parts_in));
                }
            }
            if ready.is_empty() {
                match fallback {
                    Some(f) => ready.push(f),
                    None => break,
                }
            }
            for (_, i, j, parts_in) in ready {
                // `LITOR_DEBUG_LOOSE=<part id>` explains the attachment of
                // whichever loose piece holds that part.
                if let Some(want) = std::env::var("LITOR_DEBUG_LOOSE").ok().and_then(|v| v.parse::<u64>().ok())
                    && parts_in.iter().any(|&k| placed[k].id.0 == want)
                {
                    eprintln!(
                        "loose piece of {} holding #{want} attaches {} -> {}",
                        parts_in.len(),
                        placed[i].id.0,
                        placed[j].id.0
                    );
                    let mut opts: Vec<(i64, u64, u64, bool)> = Vec::new();
                    for &k in &parts_in {
                        for &(sc, jj) in touches.get(&k).into_iter().flatten() {
                            opts.push((sc, placed[k].id.0, placed[jj].id.0, find(&mut graph, jj) == main_root));
                        }
                    }
                    opts.sort_unstable_by_key(|o| std::cmp::Reverse(o.0));
                    for o in opts.iter().take(8) {
                        eprintln!("   score {:>22} : {} -> {}  on the model proper {}", o.0, o.1, o.2, o.3);
                    }
                }
                union(&mut parent, i, j);
                union(&mut graph, i, j);
                check.inferred += 1;
                attached.extend(parts_in.iter().copied());
                links.push(Link {
                    parts: pair(placed[i].id, placed[j].id),
                    kind: LinkKind::Contact,
                    verdict: LinkVerdict::Inferred,
                    at: meeting_point(&placed[i].shape, &placed[j].shape),
                    depth: None,
                });
            }
        }
        check.inferred_parts = attached.len();
    }
    links.sort_by(|a, b| {
        (a.parts, a.verdict as u8).cmp(&(b.parts, b.verdict as u8))
    });

    let mut segment_of: HashMap<usize, SegmentId> = HashMap::new();
    let mut segments: Vec<Segment> = Vec::new();
    for (i, placement) in placed.iter().enumerate() {
        let root = find(&mut parent, i);
        let id = *segment_of.entry(root).or_insert_with(|| {
            let id = SegmentId(segments.len() as u32);
            segments.push(Segment { id, parts: Vec::new(), name: String::new() });
            id
        });
        segments[id.0 as usize].parts.push(placement.id);
    }
    for segment in &mut segments {
        segment.parts.sort_unstable();
        // Named after whichever submodel most of it came from. A piece split
        // off a submodel by a joint keeps that name, which is right: the wing
        // and the wingtip are both the wing as far as the person who built it
        // is concerned.
        let mut tally: HashMap<litor_model::SubmodelId, usize> = HashMap::new();
        for part in &segment.parts {
            if let Some(inst) = model.get(*part) {
                *tally.entry(inst.submodel).or_default() += 1;
            }
        }
        segment.name = tally
            .into_iter()
            .max_by_key(|(id, n)| (*n, std::cmp::Reverse(id.0)))
            .and_then(|(id, _)| model.submodel(id))
            .map(|s| s.name.clone())
            .unwrap_or_default();
    }

    let of_part: HashMap<PartInstanceId, SegmentId> = segments
        .iter()
        .flat_map(|s| s.parts.iter().map(move |p| (*p, s.id)))
        .collect();

    // The frame a joint's controls are measured in: the one belonging to the
    // part it is **mounted on**, which is the half that holds still. Read off
    // that part's placement, so a ball plate set at an angle gives controls
    // set at the same angle. See [`panel_axis`].
    let mounting = |parts: (PartInstanceId, PartInstanceId), held: SegmentId, axis: Vec3| {
        let anchor = if of_part.get(&parts.0) == Some(&held) { parts.0 } else { parts.1 };
        index
            .get(&anchor)
            .map_or_else(|| level_axis(axis), |i| panel_axis(placed[*i].shape.matrix, axis))
    };

    // --- tree --------------------------------------------------------------
    // A joint whose two ends landed in the same segment cannot move: both
    // sides are welded to the same thing, usually through a third part
    // bridging them. Reporting it as a joint would be offering a control that
    // does nothing.
    // Which side of each joint holds still.
    //
    // **The socket stays and the ball moves** — the rule a builder uses without
    // thinking about it, and the one thing that makes a rig behave the way the
    // model does. Anchoring the larger side instead picks the wrong half the
    // moment the moving half is the bigger one, which on a winged model is
    // most of the time.
    //
    // Where the two halves share a name and neither says which it is, size
    // decides, and [`Joint::anchored_by_size`] admits it.
    let sizes: HashMap<SegmentId, usize> =
        segments.iter().map(|s| (s.id, s.parts.len())).collect();

    let mut edges: HashMap<SegmentId, Vec<(usize, SegmentId)>> = HashMap::new();
    let mut usable: Vec<(&RawJoint, SegmentId, SegmentId, bool)> = Vec::new();
    for j in &raw {
        let (a, b) = (of_part[&j.parts.0], of_part[&j.parts.1]);
        if a == b {
            check.welded_shut += 1;
            continue;
        }
        // `held` is the segment that stays put.
        let (held, moves, by_size) = match j.anchor {
            Some(true) => (b, a, false),
            Some(false) => (a, b, false),
            None => {
                if (sizes[&a], a) >= (sizes[&b], b) {
                    (a, b, true)
                } else {
                    (b, a, true)
                }
            }
        };
        let slot = usable.len();
        usable.push((j, held, moves, by_size));
        // Both directions. Orienting each joint on its own looked right and
        // broke chains: a leg is hip, knee and ankle in a row, and if the
        // knee's socket happens to sit on the shin rather than the thigh, its
        // one-way edge points back up the leg. The thigh then has no way down,
        // the shin becomes a root of its own, and turning the hip carries the
        // thigh and leaves the rest of the leg behind.
        //
        // **Which side holds still is a property of the tree, not of the
        // joint.** It follows from where the root is, and that is what the
        // ordering below is for.
        edges.entry(held).or_default().push((slot, moves));
        edges.entry(moves).or_default().push((slot, held));
    }

    // Where to start walking. Everything below a root hangs off it, so the
    // root is what stays put — and the whole male/female rule comes down to
    // choosing it well rather than to orienting each joint separately.
    //
    // The root is **the biggest segment that holds a socket** — that is, the
    // largest piece which is the anchoring side of at least one joint.
    //
    // Both halves of that matter, and each was learnt from getting it wrong:
    //
    // * *Biggest, full stop* moves the body. A four-part arm on a two-part
    //   shoulder roots on the arm, and raising it swings the shoulder.
    // * *Pure anchors first* — a segment that anchors something and is
    //   anchored by nothing — rooted a 2,664-part model on an 81-part bracket
    //   and hung 2,005 parts off one joint. The body is the ball side of
    //   something somewhere, and that disqualified it.
    //
    // Requiring only that the root anchor *something* keeps the socket rule
    // meaningful without letting one joint fitted the other way round decide
    // where the model is held.
    //
    // Ranking by *how many joints a piece anchors* was tried instead, on the
    // reasoning that a body is the thing several joints hang off. It breaks
    // chains: the middle of a leg anchors the knee and the ankle, two joints
    // to the body's one, so the rig roots mid-limb and turning the hip moves
    // the pelvis. Mass is the duller rule and the one that survives.
    //
    // Where mass is wrong, no fourth rule is going to be right either — so a
    // part named by the caller outranks all of it. See [`auto_rig_held`].
    let mut anchors: HashMap<SegmentId, usize> = HashMap::new();
    for (_, held, _, _) in &usable {
        *anchors.entry(*held).or_default() += 1;
    }
    let pinned = held.and_then(|part| of_part.get(&part).copied());

    // **The body is in the middle.** Choosing the biggest piece rooted the
    // shipped model on a wing the moment its torso fell in two at a seam
    // nothing confirmed holds together — and the torso then hung from the
    // wing, on one joint carrying 2,083 of 2,664 parts. Whatever a model's
    // pieces weigh, it is the limbs that hang: from the body, no single
    // joint carries most of it.
    //
    // So each connected piece of the model is rooted at its **centre** —
    // the segment where the heaviest thing hanging from any one side is
    // lightest. Ties go to the bigger segment, then the one that anchors
    // something, which is where the older rules still get their say.
    let centres: HashSet<SegmentId> = {
        let mut out = HashSet::new();
        let mut seen: HashSet<SegmentId> = HashSet::new();
        let mut ids: Vec<SegmentId> = segments.iter().map(|s| s.id).collect();
        ids.sort_unstable();
        for start in ids {
            if !seen.insert(start) {
                continue;
            }
            // A spanning tree of this component, breadth first.
            let mut order = vec![start];
            let mut up: HashMap<SegmentId, SegmentId> = HashMap::new();
            let mut i = 0;
            while i < order.len() {
                let here = order[i];
                i += 1;
                let mut next: Vec<SegmentId> =
                    edges.get(&here).into_iter().flatten().map(|(_, other)| *other).collect();
                next.sort_unstable();
                for other in next {
                    if seen.insert(other) {
                        up.insert(other, here);
                        order.push(other);
                    }
                }
            }
            let total: usize = order.iter().map(|id| sizes[id]).sum();
            let mut below: HashMap<SegmentId, usize> = order.iter().map(|id| (*id, sizes[id])).collect();
            let mut heaviest_child: HashMap<SegmentId, usize> = HashMap::new();
            for id in order.iter().rev() {
                if let Some(parent) = up.get(id) {
                    let mine = below[id];
                    *below.get_mut(parent).expect("in the tree") += mine;
                    let h = heaviest_child.entry(*parent).or_default();
                    *h = (*h).max(mine);
                }
            }
            // Not the exact centre: anywhere no single joint carries more
            // than two thirds of the piece. Among those the older rules —
            // socket side first, then size — still decide, so a two-piece
            // model is held on its socket and not on whichever half is
            // heavier.
            let hanging = |id: &SegmentId| {
                heaviest_child.get(id).copied().unwrap_or(0).max(total - below[id])
            };
            let best = order
                .iter()
                .filter(|id| hanging(id) * 3 <= total * 2)
                .min_by_key(|id| {
                    let holds = anchors.get(*id).copied().unwrap_or(0);
                    (u8::from(holds == 0), std::cmp::Reverse(sizes[*id]), std::cmp::Reverse(holds), **id)
                })
                .or_else(|| order.iter().min_by_key(|id| (hanging(id), **id)));
            out.extend(best.copied());
        }
        out
    };

    let mut order: Vec<SegmentId> = segments.iter().map(|s| s.id).collect();
    order.sort_by_key(|id| {
        let holds = anchors.get(id).copied().unwrap_or(0);
        (
            u8::from(Some(*id) != pinned),
            u8::from(!centres.contains(id)),
            u8::from(holds == 0),
            std::cmp::Reverse(sizes[id]),
            std::cmp::Reverse(holds),
            *id,
        )
    });

    let mut children: HashMap<SegmentId, Vec<JointId>> = HashMap::new();
    let mut joints: Vec<Joint> = Vec::new();
    let mut roots: Vec<SegmentId> = Vec::new();
    let mut seen: HashSet<SegmentId> = HashSet::new();
    let mut used: HashSet<usize> = HashSet::new();
    for root in order {
        if !seen.insert(root) {
            continue;
        }
        roots.push(root);
        let mut queue = VecDeque::from([root]);
        while let Some(parent_segment) = queue.pop_front() {
            let mut outgoing = edges.get(&parent_segment).cloned().unwrap_or_default();
            // Walk the joints this segment *anchors* before the ones that
            // anchor it. Both directions are in the graph so that chains stay
            // connected, but where there is a choice the socket should still
            // be the side that holds still.
            outgoing.sort_by_key(|(slot, _)| (u8::from(usable[*slot].1 != parent_segment), *slot));
            for (slot, other) in outgoing {
                if used.contains(&slot) || !seen.insert(other) {
                    continue;
                }
                used.insert(slot);
                let (j, _, _, by_size) = usable[slot];
                let id = JointId(joints.len() as u32);
                // What the builder said about this joint wins over what was
                // read off the parts, field by field — so correcting an axis
                // and re-rigging keeps the correction and takes the new pivot.
                let tuning = edits.tuning.get(&pair(j.parts.0, j.parts.1)).copied().unwrap_or_default();
                let port = tuning.port.unwrap_or(j.port);
                let axis = tuning.axis.unwrap_or(j.axis).normalize_or(Vec3::Y);
                joints.push(Joint {
                    id,
                    parent: parent_segment,
                    child: other,
                    port,
                    pivot: tuning.pivot.unwrap_or(j.pivot),
                    axis,
                    across: mounting(j.parts, parent_segment, axis),
                    parts: j.parts,
                    limits: tuning.limits.unwrap_or_else(|| Limits::of(port)),
                    anchored_by_size: by_size,
                    locked: tuning.locked,
                    axis_locked: tuning.axis_locked,
                    twist: tuning.twist,
                    checked: tuning.checked,
                });
                children.entry(parent_segment).or_default().push(id);
                queue.push_back(other);
            }
        }
    }

    // A loop in the model is a joint the tree cannot use: posing walks from
    // the root outwards, and the second way round a loop would move a piece
    // twice. Every edge is in the graph twice, once from each end, so what is
    // left over is counted in joints, not in edges.
    // **A strut follows the far end.** A piece hung between two levels of the
    // tree — the steering arm from the shipped model's thigh to its foot,
    // ball-jointed at both ends — is reached first from the thigh, so the
    // tree hangs it there and the foot moves without it. Posing a two-joint
    // linkage properly needs inverse kinematics; what a builder expects to
    // see is the strut going with the foot, and hung from the foot it goes
    // with the thigh as well. So a small piece with an unused joint to
    // something deeper than its parent is re-hung there.
    {
        const STRUT: usize = 12;
        let mut depth: HashMap<SegmentId, usize> = HashMap::new();
        let mut subtree: HashMap<SegmentId, usize> = HashMap::new();
        {
            let mut stack: Vec<(SegmentId, usize)> = roots.iter().map(|r| (*r, 0)).collect();
            let mut order: Vec<SegmentId> = Vec::new();
            while let Some((id, d)) = stack.pop() {
                depth.insert(id, d);
                order.push(id);
                for j in children.get(&id).into_iter().flatten() {
                    stack.push((joints[j.0 as usize].child, d + 1));
                }
            }
            for id in order.iter().rev() {
                let mut n = sizes[id];
                for j in children.get(id).into_iter().flatten() {
                    n += subtree[&joints[j.0 as usize].child];
                }
                subtree.insert(*id, n);
            }
        }
        let mut rehung: Vec<(usize, SegmentId, SegmentId)> = Vec::new();
        for (slot, (j, held, moves, _)) in usable.iter().enumerate() {
            if used.contains(&slot) {
                continue;
            }
            let (mut piece, mut anchor) = (*moves, *held);
            if depth.get(&piece) > depth.get(&anchor) {
                std::mem::swap(&mut piece, &mut anchor);
            }
            // `anchor` is the deeper end. Re-hang `piece` there when it is
            // small, has a parent, and `anchor` is not already under it.
            let Some(parent_joint) = joints.iter().find(|x| x.child == piece).map(|x| x.id) else { continue };
            if subtree[&piece] > STRUT || depth[&anchor] <= depth[&piece] {
                continue;
            }
            let mut above = Some(anchor);
            let mut under_piece = false;
            while let Some(a) = above {
                if a == piece {
                    under_piece = true;
                    break;
                }
                above = joints.iter().find(|x| x.child == a).map(|x| x.parent);
            }
            if under_piece || rehung.iter().any(|(_, p, _)| *p == piece) {
                continue;
            }
            let _ = (j, parent_joint);
            rehung.push((slot, piece, anchor));
        }
        for (slot, piece, anchor) in rehung {
            let old = joints.iter().position(|x| x.child == piece).expect("has a parent");
            let old_id = joints[old].id;
            if let Some(list) = children.get_mut(&joints[old].parent) {
                list.retain(|j| *j != old_id);
            }
            let (j, _, _, by_size) = usable[slot];
            let tuning = edits.tuning.get(&pair(j.parts.0, j.parts.1)).copied().unwrap_or_default();
            let port = tuning.port.unwrap_or(j.port);
            let axis = tuning.axis.unwrap_or(j.axis).normalize_or(Vec3::Y);
            joints[old] = Joint {
                id: old_id,
                parent: anchor,
                child: piece,
                port,
                pivot: tuning.pivot.unwrap_or(j.pivot),
                axis,
                across: mounting(j.parts, anchor, axis),
                parts: j.parts,
                limits: tuning.limits.unwrap_or_else(|| Limits::of(port)),
                anchored_by_size: by_size,
                locked: tuning.locked,
                axis_locked: tuning.axis_locked,
                twist: tuning.twist,
                checked: tuning.checked,
            };
            children.entry(anchor).or_default().push(old_id);
            used.insert(slot);
            check.rehung += 1;
        }
    }

    // What the tree could not use, split by what it means. A second joint
    // between two pieces that are already joined is the same hinge found
    // twice; an edge that closes a longer loop is a way the model can move
    // that posing cannot offer. Reporting them as one number said the sample
    // had 81 lost degrees of freedom when it has none.
    let joined: HashSet<(SegmentId, SegmentId)> = joints
        .iter()
        .map(|j| (j.parent.min(j.child), j.parent.max(j.child)))
        .collect();
    for (slot, (_, held, moves, _)) in usable.iter().enumerate() {
        if used.contains(&slot) {
            continue;
        }
        if joined.contains(&((*held).min(*moves), (*held).max(*moves))) {
            check.doubled += 1;
        } else {
            check.loops += 1;
        }
    }
    check.roots = roots.len();
    for root in &roots {
        if children.get(root).is_none_or(Vec::is_empty) {
            check.islands += 1;
            check.island_parts +=
                segments.iter().find(|s| s.id == *root).map_or(0, |s| s.parts.len());
        }
    }

    Rig { segments, joints, roots, check, links, children, of_part, held }
}

/// How far each joint has been turned, in radians.
///
/// Kept apart from the model on purpose. A pose is a way of *looking* at a
/// build, not a change to it: the parts keep the placements their author gave
/// them, every pose can be undone by clearing one number, and a model posed
/// for a photograph still exports as the model that was built.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Pose {
    angles: HashMap<JointId, [f32; 3]>,
}

impl Pose {
    pub fn is_empty(&self) -> bool {
        self.angles.values().all(|a| a.iter().all(|v| *v == 0.0))
    }

    pub fn get(&self, joint: JointId) -> [f32; 3] {
        self.angles.get(&joint).copied().unwrap_or([0.0; 3])
    }

    /// Turn a joint, held to what it allows.
    ///
    /// Clamping here rather than in the panel means a pose loaded from a file,
    /// or one carried onto a rig whose limits have since been tightened,
    /// cannot hold an angle the joint no longer permits.
    pub fn set(&mut self, joint: &Joint, angles: [f32; 3]) {
        let held = [0, 1, 2].map(|k| joint.limits_of(k).apply(angles[k]));
        if held.iter().all(|v| *v == 0.0) {
            self.angles.remove(&joint.id);
        } else {
            self.angles.insert(joint.id, held);
        }
    }

    /// Every joint turned, as ids.
    pub fn turned_joints(&self) -> impl Iterator<Item = (JointId, [f32; 3])> + '_ {
        self.angles.iter().map(|(id, a)| (*id, *a))
    }

    pub fn clear(&mut self) {
        self.angles.clear();
    }

    /// How many joints are turned away from where the model was built.
    pub fn turned(&self) -> usize {
        self.angles.len()
    }
}

/// A pose under a name, keyed by the parts a joint is made of.
///
/// **Not by joint id.** Joints are numbered afresh every time the rig is read,
/// so a saved pose keyed by number would put somebody else's angles on the
/// wrong joints the moment the model changed. The two parts that form a joint
/// are what a builder would point at, and they are what this remembers.
#[derive(Debug, Clone, PartialEq)]
pub struct NamedPose {
    pub name: String,
    pub angles: Vec<((PartInstanceId, PartInstanceId), [f32; 3])>,
    /// What the builder wrote about it.
    pub note: String,
    /// Seconds since the Unix epoch, 0 when not known.
    pub created: u64,
}

impl NamedPose {
    /// Write a pose down against the parts its joints join.
    pub fn capture(name: impl Into<String>, rig: &Rig, pose: &Pose) -> Self {
        let angles = pose
            .turned_joints()
            .filter_map(|(id, a)| rig.joint(id).map(|j| (j.parts, a)))
            .collect();
        let created = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        Self { name: name.into(), angles, note: String::new(), created }
    }

    /// Read it back onto a rig, matching joints by the parts they join.
    ///
    /// Returns the pose and how many entries had no joint to land on — a part
    /// deleted, or a rig that no longer finds that joint. Dropping them
    /// silently would leave a pose that looks applied and is not.
    pub fn apply(&self, rig: &Rig) -> (Pose, usize) {
        let by_parts: HashMap<(PartInstanceId, PartInstanceId), &Joint> =
            rig.joints.iter().map(|j| (j.parts, j)).collect();

        let mut pose = Pose::default();
        let mut lost = 0;
        for (parts, angles) in &self.angles {
            // Either order: which part the rig calls the parent depends on
            // where the root ended up, and that can move between rigs.
            let flipped = (parts.1, parts.0);
            match by_parts.get(parts).or_else(|| by_parts.get(&flipped)) {
                Some(joint) => pose.set(joint, *angles),
                None => lost += 1,
            }
        }
        (pose, lost)
    }
}

/// The poses saved for a model.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PoseLibrary {
    pub poses: Vec<NamedPose>,
}

impl PoseLibrary {
    pub fn is_empty(&self) -> bool {
        self.poses.is_empty()
    }

    pub fn position(&self, name: &str) -> Option<usize> {
        self.poses.iter().position(|p| p.name == name)
    }

    /// Save the current pose. A name already in use is replaced, because a
    /// library with two "Landing"s is worse than one that overwrites.
    pub fn save(&mut self, name: impl Into<String>, rig: &Rig, pose: &Pose) {
        let mut entry = NamedPose::capture(name, rig, pose);
        match self.position(&entry.name) {
            Some(index) => {
                // Overwriting keeps what was written about it.
                entry.note = std::mem::take(&mut self.poses[index].note);
                self.poses[index] = entry;
            }
            None => self.poses.push(entry),
        }
    }

    /// Rename one. Refused when the name is empty or taken by another.
    pub fn rename(&mut self, index: usize, name: &str) -> bool {
        let name = name.trim();
        if name.is_empty() || self.position(name).is_some_and(|i| i != index) {
            return false;
        }
        match self.poses.get_mut(index) {
            Some(p) => {
                p.name = name.to_owned();
                true
            }
            None => false,
        }
    }

    /// Copy one under a name nothing else has, right after it.
    pub fn duplicate(&mut self, index: usize) -> Option<usize> {
        let mut copy = self.poses.get(index)?.clone();
        let mut n = 2;
        let base = copy.name.clone();
        while self.position(&format!("{base} {n}")).is_some() {
            n += 1;
        }
        copy.name = format!("{base} {n}");
        self.poses.insert(index + 1, copy);
        Some(index + 1)
    }

    /// Read one back onto a rig. See [`NamedPose::apply`].
    pub fn load(&self, index: usize, rig: &Rig) -> Option<(Pose, usize)> {
        Some(self.poses.get(index)?.apply(rig))
    }

    pub fn remove(&mut self, index: usize) -> Option<NamedPose> {
        (index < self.poses.len()).then(|| self.poses.remove(index))
    }
}

/// The world axis each of a joint's controls turns about: one for a hinge,
/// tilt, swing and twist for a ball.
pub fn control_axes(joint: &Joint) -> Vec<Vec3> {
    if joint.is_ball() {
        let (tilt, swing) = joint.swing_axes();
        vec![tilt, swing, joint.axis.normalize_or(Vec3::Y)]
    } else {
        vec![joint.axis.normalize_or(Vec3::Y)]
    }
}

/// How far apart, in LDU, a joint's pivot and the reflection of its mirror
/// image may be. Under a stud, so two neighbours are never confused; more than
/// a few LDU, because an imported model is rarely built to the LDU on both
/// sides — the sample's legs are 7.8 apart in their reflections.
pub const MIRROR_NEAR: f32 = 12.0;

/// The plane the rig is symmetric about: which horizontal axis (0 for X,
/// 2 for Z) and where along it, found from the joints themselves.
///
/// The middle of the model's box is not it: a raised wing or a sword held out
/// to one side moves the box, and the plane then misses the line between the
/// legs by more than any pair of joints can be told apart by. Instead every
/// two joints of the same kind that sit level with each other and apart along
/// an axis vote for the plane halfway between them; the plane most pairs
/// agree on is the model's left-right line. `None` when nothing pairs up.
pub fn symmetry_plane(rig: &Rig) -> Option<(usize, f32)> {
    const LEVEL: f32 = MIRROR_NEAR;
    let mut votes: std::collections::HashMap<(usize, i64), Vec<f32>> = std::collections::HashMap::new();
    for (i, a) in rig.joints.iter().enumerate() {
        for b in &rig.joints[i + 1..] {
            if a.is_ball() != b.is_ball() {
                continue;
            }
            for axis in [0usize, 2] {
                let other = 2 - axis;
                let level = (a.pivot.y - b.pivot.y).abs() <= LEVEL && (a.pivot[other] - b.pivot[other]).abs() <= LEVEL;
                if level && (a.pivot[axis] - b.pivot[axis]).abs() > LEVEL {
                    let plane = (a.pivot[axis] + b.pivot[axis]) * 0.5;
                    // Buckets 4 LDU wide: pairs a hair apart agree.
                    votes.entry((axis, (plane / 4.0).round() as i64)).or_default().push(plane);
                }
            }
        }
    }
    let ((axis, _), planes) = votes.into_iter().max_by(|a, b| a.1.len().cmp(&b.1.len()).then(b.0.cmp(&a.0)))?;
    let mut planes = planes;
    planes.sort_by(f32::total_cmp);
    Some((axis, planes[planes.len() / 2]))
}

/// The same pose, reflected left for right across the plane
/// `x[axis] = plane`.
///
/// Each joint takes the angles of the joint at its mirror image — matched by
/// where the pivots are, so the left elbow takes the right elbow's bend — and
/// every angle changes sign where the two axes are mirror images, because a
/// reflection turns a clockwise turn into an anticlockwise one. A joint on
/// the plane, a waist, mirrors onto itself.
///
/// `centre_of` gives the middle of a piece, which says which side of a joint
/// moves; two mirror joints rigged with their ends swapped turn the other way.
///
/// Returns the pose and how many turned joints found no mirror image.
pub fn mirror_pose(
    rig: &Rig,
    pose: &Pose,
    axis: usize,
    plane: f32,
    centre_of: &dyn Fn(SegmentId) -> Option<Vec3>,
) -> (Pose, usize) {
    const NEAR: f32 = MIRROR_NEAR;
    let reflect = |mut v: Vec3| {
        v[axis] = 2.0 * plane - v[axis];
        v
    };
    let flip = |mut v: Vec3| {
        v[axis] = -v[axis];
        v
    };
    let mut out = Pose::default();
    let mut lost = 0;
    for joint in &rig.joints {
        let angles = pose.get(joint.id);
        let turned = angles.iter().any(|a| *a != 0.0);
        let target = reflect(joint.pivot);
        let Some(mirror) = rig
            .joints
            .iter()
            .filter(|m| m.is_ball() == joint.is_ball())
            .map(|m| (m, m.pivot.distance(target)))
            .filter(|(_, d)| *d <= NEAR)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(m, _)| *m)
        else {
            lost += usize::from(turned);
            continue;
        };
        if !turned {
            continue;
        }
        // Which way round the two are rigged: the reflection of this joint's
        // moving side should be the mirror joint's moving side.
        let same_way = match (centre_of(joint.child), centre_of(mirror.child)) {
            (Some(a), Some(b)) => (reflect(a) - mirror.pivot).dot(b - mirror.pivot) >= 0.0,
            _ => true,
        };
        let ours = control_axes(joint);
        let theirs = control_axes(&mirror);
        let mut mirrored = [0.0f32; 3];
        let mut ok = true;
        for k in 0..ours.len() {
            let agree = flip(ours[k]).dot(theirs[k]);
            if agree.abs() < 0.7 {
                ok = false;
                continue;
            }
            let sign = if agree > 0.0 { -1.0 } else { 1.0 };
            mirrored[k] = angles[k] * sign * if same_way { 1.0 } else { -1.0 };
        }
        if !ok {
            lost += 1;
        }
        out.set(&mirror, mirrored);
    }
    (out, lost)
}

/// Where every moved part ends up, as a world transform.
///
/// Only parts that actually move are returned, so an untouched pose costs
/// nothing and the caller can leave the rest of the model alone.
///
/// A joint's rotation applies to its child segment *and everything hanging off
/// it*, which is what makes a shoulder carry the arm: the transforms compose
/// down the tree, in tree order, so a parent is always resolved before its
/// children.
/// Take the part of `v` that is square to `axis`, if enough of it is left to
/// point anywhere.
fn square_to(v: Vec3, axis: Vec3) -> Option<Vec3> {
    let flat = v - axis * v.dot(axis);
    (flat.length_squared() > 0.04).then(|| flat.normalize())
}

/// The fallback tilt axis: level, and square to the stalk.
///
/// Used only where the mounting gives nothing — a panel whose own axes all lie
/// along the stalk. LDraw's Y points down, so the model's up is `-Y`; a stalk
/// that is itself vertical has no level axis square to it, and there `Z`
/// stands in.
fn level_axis(axis: Vec3) -> Vec3 {
    let mut across = Vec3::NEG_Y.cross(axis);
    if across.length_squared() < 0.04 {
        across = Vec3::Z.cross(axis);
    }
    across.normalize_or(axis.any_orthonormal_vector())
}

/// The axis **Tilt** turns about, read off the part the joint is mounted on.
///
/// **A ball's three controls are the panel's own three directions.** Two
/// frames were tried before this one and both were wrong in the same way —
/// they came from somewhere other than the thing the builder is looking at:
///
/// * `Vec3::any_orthonormal_vector` is a discontinuous function of the stalk,
///   so the sample's two shoulders — mirror images — got tilt axes of
///   `(-0.42, 0.76, -0.49)` and `(-0.42, -0.78, -0.47)`. One slider raised one
///   arm and swung the other sideways.
/// * The **world**, next: level and square to the stalk. Consistent, and still
///   not the builder's frame. A ball plate mounted at an angle — which on this
///   model is most of them — tilts across its own face, so the arm slides out
///   of the shoulder it is bolted to instead of hinging in it.
///
/// The mounting has a frame of its own and it is the right one: whichever of
/// the anchoring part's three axes stands most square to the stalk is Tilt,
/// the stalk is Twist, and Swing is what is left. X before Y before Z where
/// two are equally square, so the answer does not depend on rounding.
fn panel_axis(anchor: glam::Mat4, axis: Vec3) -> Vec3 {
    let mut best: Option<(f32, Vec3)> = None;
    for local in [Vec3::X, Vec3::Y, Vec3::Z] {
        let Some(flat) = anchor
            .transform_vector3(local)
            .try_normalize()
            .and_then(|world| square_to(world, axis).map(|flat| (world, flat)))
        else {
            continue;
        };
        // How square it stands: 1 when the panel axis is perpendicular to the
        // stalk, 0 when it lies along it.
        let squareness = 1.0 - flat.0.dot(axis).abs();
        if best.is_none_or(|(was, _)| squareness > was + 1e-4) {
            best = Some((squareness, flat.1));
        }
    }
    best.map_or_else(|| level_axis(axis), |(_, across)| across)
}

pub fn pose_transforms(
    model: &Model,
    rig: &Rig,
    pose: &Pose,
) -> HashMap<PartInstanceId, litor_model::Transform> {
    let mut out = HashMap::new();
    if pose.is_empty() {
        return out;
    }
    for (segment, matrix) in segment_matrices(rig, pose) {
        if matrix == glam::Mat4::IDENTITY {
            continue;
        }
        let Some(segment) = rig.segment(segment) else { continue };
        for part in &segment.parts {
            let Some(inst) = model.get(*part) else { continue };
            let placed = glam::Mat4::from_cols_array(&inst.transform().to_mat4());
            let posed = matrix * placed;
            out.insert(
                *part,
                litor_model::Transform {
                    cols: [
                        posed.x_axis.truncate().to_array(),
                        posed.y_axis.truncate().to_array(),
                        posed.z_axis.truncate().to_array(),
                        posed.w_axis.truncate().to_array(),
                    ],
                },
            );
        }
    }
    out
}

/// How a pose moves each segment, in tree order: the world transform from
/// where the segment was built to where the pose puts it. A segment the pose
/// leaves alone gets the identity.
///
/// Pulled out of [`pose_transforms`] so that what measures a pose — the load
/// on a joint, say — moves a pivot with the same matrix that moves the parts.
pub fn segment_matrices(rig: &Rig, pose: &Pose) -> Vec<(SegmentId, glam::Mat4)> {
    // Accumulated world rotation for each segment, parent before child.
    let mut accumulated: HashMap<SegmentId, glam::Mat4> = HashMap::new();
    let mut out = Vec::with_capacity(rig.segments.len());
    for (segment, _, via) in rig.tree() {
        let parent_matrix = via
            .and_then(|j| rig.joint(j))
            .and_then(|j| accumulated.get(&j.parent).copied())
            .unwrap_or(glam::Mat4::IDENTITY);

        let matrix = match via.and_then(|j| rig.joint(j)) {
            Some(joint) => {
                let angles = pose.get(joint.id);
                if angles.iter().all(|a| *a == 0.0) {
                    parent_matrix
                } else {
                    // The joint's pivot moves with its parent, so the rotation
                    // is built about where the pivot *is now*, not where the
                    // model was built.
                    let pivot = parent_matrix.transform_point3(joint.pivot);
                    let axis = parent_matrix.transform_vector3(joint.axis).normalize_or(glam::Vec3::Y);
                    // A ball turns in three, **about its own stalk**, not
                    // about the world. Euler angles on the world axes made
                    // "tilt" mean something different for every joint in the
                    // model depending on which way it happened to be facing;
                    // a ball fitted sideways tilted forwards.
                    //
                    // A hinge turns about its one axis, and the other two
                    // numbers are ignored rather than quietly applied.
                    let rotation = if joint.is_ball() {
                        let (across, up) = joint.swing_axes();
                        let (across, up) = (
                            parent_matrix.transform_vector3(across).normalize_or(across),
                            parent_matrix.transform_vector3(up).normalize_or(up),
                        );
                        glam::Quat::from_axis_angle(across, angles[0])
                            * glam::Quat::from_axis_angle(up, angles[1])
                            * glam::Quat::from_axis_angle(axis, angles[2])
                    } else {
                        glam::Quat::from_axis_angle(axis, angles[0])
                    };
                    glam::Mat4::from_translation(pivot)
                        * glam::Mat4::from_quat(rotation)
                        * glam::Mat4::from_translation(-pivot)
                        * parent_matrix
                }
            }
            None => parent_matrix,
        };
        accumulated.insert(segment, matrix);
        out.push((segment, matrix));
    }
    out
}

/// One articulated joint a single part takes part in: the hinge it is half
/// of, the ball it sits on, the turntable it spins on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Articulation {
    /// The family, as the part itself names it.
    pub port: Port,
    /// The part on the other side of the joint.
    pub other: PartInstanceId,
    /// World LDU.
    pub pivot: Vec3,
    /// Unit; for a ball, the stalk, as [`Joint::axis`] has it.
    pub axis: Vec3,
}

/// The articulated joints one part is fitted into, measured against the
/// parts around it with the same rules [`auto_rig`] uses — complementary
/// families, one half inside the other, the axis from [`joint_axis`].
///
/// For BUILD's Rotate, which wants a hinge's line for the part in hand and
/// cannot wait on, or trust, a rig built for POSE: this looks at one part's
/// neighbours and nothing else, so it is cheap enough to ask on a click.
pub fn articulations_of(model: &Model, parts: &impl PartShapes, id: PartInstanceId) -> Vec<Articulation> {
    struct Lone {
        shape: Oriented,
        shape_box: Aabb,
        long_axis: Vec3,
    }
    impl AsPlaced for Lone {
        fn box_of(&self) -> &Aabb {
            &self.shape_box
        }
        fn long_axis_of(&self) -> Vec3 {
            self.long_axis
        }
    }
    let lone = |inst: &litor_model::PartInstance| {
        let (lo, hi) = parts.mesh_box(inst.part);
        let matrix = glam::Mat4::from_cols_array(&inst.transform().to_mat4());
        let shape = Oriented { matrix, inverse: matrix.inverse(), lo: lo.min(hi), hi: lo.max(hi) };
        let span = shape.hi - shape.lo;
        let local = if span.x >= span.y && span.x >= span.z {
            Vec3::X
        } else if span.y >= span.z {
            Vec3::Y
        } else {
            Vec3::Z
        };
        Lone {
            shape_box: shape.world_aabb(),
            long_axis: inst.transform().transform_vector(local).normalize_or(Vec3::Y),
            shape,
        }
    };
    let surface = |inst: &litor_model::PartInstance, shape: &Oriented| -> Vec<Vec3> {
        parts.surface(inst.part).into_iter().map(|v| shape.matrix.transform_point3(v)).collect()
    };

    let Some(inst) = model.get(id) else { return Vec::new() };
    let Some(ja) = parts.joint(inst.part) else { return Vec::new() };
    let a = lone(inst);
    // The footprint box, grown, rejects the far side of the model before any
    // mesh is looked at. A ball's stalk reaches past its footprint, hence
    // the margin.
    let near = inst.aabb(parts.extent(inst.part));
    let mut a_surface: Option<Vec<Vec3>> = None;
    let mut out = Vec::new();
    for other in model.iter() {
        if other.id == id {
            continue;
        }
        let Some(jb) = parts.joint(other.part) else { continue };
        if !ja.port.mates_with().contains(&jb.port) {
            continue;
        }
        if !overlaps_within(&near, &other.aabb(parts.extent(other.part)), 24.0) {
            continue;
        }
        let b = lone(other);
        if !overlaps(&a.shape_box, &b.shape_box) {
            continue;
        }
        let a_points = a_surface.get_or_insert_with(|| surface(inst, &a.shape));
        let depth = inserted_depth(a_points, &b.shape).max(inserted_depth(&surface(other, &b.shape), &a.shape));
        if depth < MIN_INSERTION {
            continue;
        }
        let pivot = meeting_point(&a.shape, &b.shape);
        out.push(Articulation {
            port: ja.port,
            other: other.id,
            pivot,
            axis: joint_axis(&a, &b, ja.port, jb.port, pivot).normalize_or(Vec3::Y),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use litor_model::{Orientation, PartInstance, Pos, StepId};

    /// A catalog stand-in: 0 is a plain brick, 1 a ball, 2 a socket, 3 a bar
    /// lying along X, 4 a clip, 5 a smooth block with no connectors at all —
    /// something that can only ever be held by touching — and 6 and 7 a ball
    /// and a socket whose working ends do not stick out.
    struct Parts;
    impl PartShapes for Parts {
        fn extent(&self, part: PartId) -> litor_model::Extent {
            match part.0 {
                3 => litor_model::GridSize::new(6, 1, 1).extent(),
                8 => litor_model::GridSize::new(1, 5, 1).extent(),
                _ => litor_model::GridSize::new(2, 3, 2).extent(),
            }
        }
        /// A stud on top and a tube underneath, like every brick. Part 5 has
        /// neither.
        fn connectors(&self, part: PartId) -> Vec<(Vec3, Vec3)> {
            if part.0 == 5 {
                return Vec::new();
            }
            vec![(Vec3::new(0.0, 24.0, 0.0), Vec3::Y), (Vec3::ZERO, Vec3::NEG_Y)]
        }
        fn joint(&self, part: PartId) -> Option<PartJoint> {
            let port = match part.0 {
                1 | 6 | 9 => Port::Ball,
                2 | 7 | 10 => Port::Socket,
                3 => Port::Bar,
                4 => Port::Clip,
                _ => return None,
            };
            Some(PartJoint { port, sex: port.sex() })
        }
        /// A joint part's working end sticks out of it — a ball stands proud
        /// of its plate, a bar runs through its clip — so the stand-ins carry
        /// a knob 6 LDU beyond the middle of every face, and that is what
        /// goes into the part they are fitted to. 6 and 7 are a ball and a
        /// socket with no knob: joint parts that can only ever sit *against*
        /// something.
        fn surface(&self, part: PartId) -> Vec<Vec3> {
            let (lo, hi) = self.mesh_box(part);
            let mid = (lo + hi) * 0.5;
            let mut out = vec![mid, lo, hi];
            // 9 and 10 are a ball and a socket that barely engage — the knob
            // goes 1.5 LDU in, under [`MIN_INSERTION`] and above nothing.
            let reach = match part.0 {
                1..=4 => 6.0,
                9 | 10 => 1.5,
                _ => return out,
            };
            for k in 0..3 {
                for (face, out_by) in [(lo[k], -reach), (hi[k], reach)] {
                    let mut knob = mid;
                    knob[k] = face + out_by;
                    out.push(knob);
                }
            }
            out
        }
    }

    fn model_of(parts: &[(u16, i32, i32, i32)]) -> Model {
        let mut m = Model::new();
        for (part, x, y, z) in parts {
            let id = m.allocate_id();
            m.insert(PartInstance::on_grid(
                id,
                PartId(*part),
                4,
                Pos::new(*x, *y, *z),
                Orientation::IDENTITY,
                StepId::FIRST,
            ));
        }
        m
    }

    /// Ids in insertion order.
    fn ids(model: &Model) -> Vec<PartInstanceId> {
        model.iter().map(|i| i.id).collect()
    }

    #[test]
    fn a_model_with_nothing_that_turns_is_one_segment() {
        let m = model_of(&[(0, 0, 0, 0), (0, 0, 24, 0)]);
        let welded = vec![(ids(&m)[0], ids(&m)[1])];
        let rig = auto_rig(&m, &Parts, &welded);
        assert_eq!(rig.segments.len(), 1);
        assert!(rig.joints.is_empty());
        assert_eq!(rig.roots.len(), 1);
    }

    // -- the builder's corrections ------------------------------------------
    //
    // All four of these lean on one idea: **a joint is an edge, not a part.**
    // Nothing below calls anything named "split" or "merge", because there is
    // no such thing in the segmentation — there is only what cuts and what
    // does not.

    #[test]
    fn a_hinge_found_twice_is_not_a_lost_degree_of_freedom() {
        // Two pieces joined by two clip-and-bar pairs — a hinge line with two
        // knuckles, which is how most hinges are actually built. Only one
        // control can be offered, and that is right: there is only one way
        // the pieces move. Reporting it as a loop would be crying wolf.
        //
        // The knuckles lie **along the bar**, a bar's length apart. Two pairs
        // side by side on parallel lines would be two hinges that fight each
        // other, and those hold the pieces still — see the test below.
        let m = model_of(&[
            (4, 0, 0, 0),
            (4, 200, 0, 0),
            (3, 0, 24, 0),
            (3, 200, 24, 0),
        ]);
        let p = ids(&m);
        // Each side welded into one piece, across the gap.
        let welded = vec![(p[0], p[1]), (p[2], p[3])];
        let rig = auto_rig(&m, &Parts, &welded);

        assert_eq!(rig.segments.len(), 2, "{:?}", rig.segments);
        assert_eq!(rig.joints.len(), 1, "{:?}", rig.joints);
        assert_eq!(rig.check.doubled, 1);
        assert_eq!(rig.check.loops, 0, "a second knuckle is not a loop");
        assert!(rig.check.is_clean());
    }

    #[test]
    fn two_hinges_on_different_lines_hold_the_pieces_still() {
        // The same two clip-and-bar pairs, side by side instead of in a row:
        // each would turn the piece about its own line, and no motion does
        // both. Two pins a stud apart hold a brick as firmly as studs.
        let m = model_of(&[
            (4, 0, 0, 0),
            (4, 0, 0, 200),
            (3, 0, 24, 0),
            (3, 0, 24, 200),
        ]);
        let p = ids(&m);
        let rig = auto_rig(&m, &Parts, &[(p[0], p[1]), (p[2], p[3])]);
        assert!(rig.joints.is_empty(), "{:?}", rig.joints);
        assert_eq!(rig.segments.len(), 1);
        assert_eq!(rig.check.locked, 2);
    }

    #[test]
    fn a_pin_between_two_bricks_is_one_rotation_not_two() {
        // A Technic pin in a hole of each brick is found as two turning
        // joints. The pin is not a piece: the bricks turn against each other
        // about it, once. Left alone, the shipped model's torso hung from a
        // one-part pin.
        let m = model_of(&[(0, 0, 0, 0), (0, 0, 60, 0), (8, 0, 30, 0)]);
        let p = ids(&m);
        let turning = [
            crate::connect::TurningPair { held: p[0], moves: p[2], pivot: Vec3::new(0.0, 20.0, 0.0), axis: Vec3::Y },
            crate::connect::TurningPair { held: p[1], moves: p[2], pivot: Vec3::new(0.0, 40.0, 0.0), axis: Vec3::Y },
        ];
        let rig = auto_rig_full(&m, &Parts, &[], &turning, None);
        assert_eq!(rig.joints.len(), 1, "{:?}", rig.joints);
        assert_eq!(rig.segments.len(), 2, "{:?}", rig.segments);
        assert!(rig.segments.iter().all(|s| s.parts.len() > 1 || !s.parts.contains(&p[2])), "the pin is a piece of its own");
    }

    #[test]
    fn a_cut_by_hand_splits_a_piece_in_two() {
        // Four bricks welded in a column: one piece, nothing that turns.
        let m = model_of(&[(0, 0, 0, 0), (0, 0, 24, 0), (0, 0, 48, 0), (0, 0, 72, 0)]);
        let p = ids(&m);
        let welded = vec![(p[0], p[1]), (p[1], p[2]), (p[2], p[3])];
        assert_eq!(auto_rig(&m, &Parts, &welded).segments.len(), 1);

        let mut edits = RigEdits::default();
        edits.cut(p[1], p[2], Port::Hinge);
        let rig = auto_rig_edited(&m, &Parts, &welded, &[], None, &edits);

        assert_eq!(rig.joints.len(), 1, "{:?}", rig.joints);
        assert_eq!(rig.segments.len(), 2, "{:?}", rig.segments);
        assert_eq!(rig.joints[0].port, Port::Hinge);
        assert_eq!(pair(rig.joints[0].parts.0, rig.joints[0].parts.1), pair(p[1], p[2]));
        // The far two bricks went with the one they are welded to, which is
        // the whole point: a cut divides the model, it does not pick a part.
        assert_eq!(rig.moved_by(rig.joints[0].id).len(), 2);
    }

    #[test]
    fn a_weld_by_hand_joins_two_pieces() {
        let m = model_of(&[(0, 0, 0, 0), (1, 0, 24, 0), (2, 0, 48, 0), (0, 0, 72, 0)]);
        let p = ids(&m);
        let welded = vec![(p[0], p[1]), (p[2], p[3])];
        assert_eq!(auto_rig(&m, &Parts, &welded).segments.len(), 2);

        let mut edits = RigEdits::default();
        edits.weld(p[1], p[2]);
        let rig = auto_rig_edited(&m, &Parts, &welded, &[], None, &edits);

        assert!(rig.joints.is_empty(), "{:?}", rig.joints);
        assert_eq!(rig.segments.len(), 1);
        assert_eq!(rig.segments[0].parts.len(), 4);
    }

    #[test]
    fn a_bond_holds_together_what_nothing_else_does() {
        // Two bricks nowhere near each other: nothing can join them, and each
        // is a piece of its own that moves with nothing.
        let m = model_of(&[(0, 0, 0, 0), (0, 400, 0, 0)]);
        let p = ids(&m);
        let apart = auto_rig(&m, &Parts, &[]);
        assert_eq!(apart.segments.len(), 2);
        assert_eq!(apart.check.roots, 2);
        assert_eq!(apart.check.islands, 2);
        assert_eq!(apart.check.island_parts, 2);
        assert!(!apart.check.is_clean());

        let mut edits = RigEdits::default();
        edits.bond(p[0], p[1]);
        let rig = auto_rig_edited(&m, &Parts, &[], &[], None, &edits);
        assert_eq!(rig.segments.len(), 1);
        assert_eq!(rig.check.roots, 1);
    }

    #[test]
    fn a_bond_on_a_joint_locks_it() {
        // Holding two parts together by hand is a rigid edge like any other,
        // so on a ball and its socket it locks the joint — the same as studs
        // would. A builder who wants it turning again forgets the bond.
        let m = model_of(&[(1, 0, 0, 0), (2, 0, 24, 0)]);
        let p = ids(&m);
        assert_eq!(auto_rig(&m, &Parts, &[]).joints.len(), 1);

        let mut edits = RigEdits::default();
        edits.bond(p[0], p[1]);
        let rig = auto_rig_edited(&m, &Parts, &[], &[], None, &edits);
        assert!(rig.joints.is_empty(), "{:?}", rig.joints);
        assert_eq!(rig.check.locked, 1);
        assert_eq!(rig.segments.len(), 1);
    }

    #[test]
    fn a_joint_part_beside_its_mate_is_not_a_joint() {
        // A socket and a ball, face to face, neither in the other. A torso
        // carrying sockets on every side has dozens of these, and reading
        // each as a joint is what glued arms to the wrong shoulder.
        let m = model_of(&[(6, 0, 0, 0), (7, 0, 24, 0)]);
        let rig = auto_rig(&m, &Parts, &[]);
        assert!(rig.joints.is_empty(), "{:?}", rig.joints);
        assert_eq!(rig.check.rejected, 1);
        let link = rig.links.iter().find(|l| l.verdict == LinkVerdict::Shallow).expect("kept, with its reason");
        assert!(link.depth.is_some_and(|d| d < MIN_INSERTION));
    }

    #[test]
    fn a_free_ball_barely_in_its_only_free_socket_is_a_joint() {
        // Not seated, but in: 1.5 LDU of engagement, under `MIN_INSERTION`.
        // The shipped model's shoulders are built like this on both arms —
        // the ball a stud short of the cup — and read as no joint the whole
        // 77-part shoulder hung off the torso by contact instead.
        let m = model_of(&[(9, 0, 0, 0), (10, 0, 24, 0)]);
        let rig = auto_rig(&m, &Parts, &[]);
        assert_eq!(rig.joints.len(), 1, "{:?}", rig.joints);
        assert_eq!(rig.joints[0].port, Port::Ball);
        assert_eq!(rig.check.unseated, 1);
        assert_eq!(rig.check.rejected, 0);
    }

    #[test]
    fn a_socket_that_has_a_ball_does_not_take_a_second_one() {
        // The rescue above is only for a socket with nothing in it. A torso
        // carrying sockets on every side must not collect whatever ball drifts
        // past the ones it already holds.
        let m = model_of(&[(1, 0, 0, 0), (10, 0, 24, 0), (9, 0, 48, 0)]);
        let rig = auto_rig(&m, &Parts, &[]);
        assert_eq!(rig.check.unseated, 0);
        assert_eq!(rig.joints.len(), 1, "{:?}", rig.joints);
        assert_eq!(rig.joints[0].parts, (ids(&m)[0], ids(&m)[1]));
        assert_eq!(rig.check.rejected, 1);
    }

    fn turned_model_of(parts: &[(u16, i32, i32, i32, Orientation)]) -> Model {
        let mut m = Model::new();
        for (part, x, y, z, orient) in parts {
            let id = m.allocate_id();
            m.insert(PartInstance::on_grid(
                id,
                PartId(*part),
                4,
                Pos::new(*x, *y, *z),
                *orient,
                StepId::FIRST,
            ));
        }
        m
    }

    #[test]
    fn a_ball_turns_in_the_frame_of_what_it_is_bolted_to() {
        // Tilt, Swing and Twist are the mounting's own three directions. Turn
        // the socket a quarter turn and the controls turn with it — which is
        // the whole point: a ball plate set at an angle gives controls set at
        // the same angle, and tilting the arm hinges it in its shoulder rather
        // than sliding it out.
        let upright = model_of(&[(1, 0, 0, 0), (2, 0, 24, 0)]);
        let flat = auto_rig(&upright, &Parts, &[]).joints[0];
        let (across, up) = flat.swing_axes();
        assert!(across.dot(flat.axis.normalize()).abs() < 1e-5, "square to the stalk");
        assert!(up.dot(across).abs() < 1e-5, "and to each other");
        assert!(across.x.abs() > 0.99, "the panel's own X: {across:?}");

        let yawed = turned_model_of(&[
            (1, 0, 0, 0, Orientation::IDENTITY),
            (2, 0, 24, 0, Orientation::from_yaw(litor_model::Rotation::Deg90)),
        ]);
        let turned = auto_rig(&yawed, &Parts, &[]).joints[0];
        let (across, _) = turned.swing_axes();
        assert!(across.z.abs() > 0.99, "the panel turned, so Tilt turned: {across:?}");
    }

    #[test]
    fn the_fallback_tilt_axis_is_level() {
        // Only for a mounting that gives nothing. It still has to be a frame.
        for axis in [Vec3::X, Vec3::Z, Vec3::new(0.87, 0.49, 0.0).normalize()] {
            let across = level_axis(axis);
            assert!(across.dot(Vec3::Y).abs() < 1e-5, "level: {across:?}");
            assert!(across.dot(axis).abs() < 1e-5, "square to the stalk: {across:?}");
        }
        assert!((level_axis(Vec3::Y).length() - 1.0).abs() < 1e-5);
    }

    #[test]
    fn tilting_a_ball_turns_it_about_the_tilt_axis_and_nothing_else() {
        // The same claim on a model rather than on a vector: whatever hangs
        // off the joint moves in the plane square to Tilt's axis, so the
        // control does one thing and that thing is the one it is named for.
        let m = model_of(&[(2, 0, 0, 0), (1, 40, 0, 0)]);
        let rig = auto_rig(&m, &Parts, &[]);
        assert_eq!(rig.joints.len(), 1, "{:?}", rig.joints);
        let joint = rig.joints[0];
        let mut pose = Pose::default();
        pose.set(&joint, [30f32.to_radians(), 0.0, 0.0]);
        let moved = pose_transforms(&m, &rig, &pose);
        assert!(!moved.is_empty(), "something moved");
        let (across, _) = joint.swing_axes();
        let mut shifted = 0.0f32;
        for (id, now) in &moved {
            let was = Vec3::from(m.get(*id).expect("in the model").transform().cols[3]);
            let step = Vec3::from(now.cols[3]) - was;
            assert!(step.dot(across).abs() < 0.01, "square to the tilt axis: {step:?}");
            shifted = shifted.max(step.length());
        }
        assert!(shifted > 4.0, "and it did move: {shifted}");
    }

    #[test]
    fn a_ball_spins_freely_about_its_own_stalk() {
        // The socket grips the ball, not the neck. Tilt and swing are held to
        // the cone; the twist is not held at all.
        let m = model_of(&[(1, 0, 0, 0), (2, 0, 24, 0)]);
        let rig = auto_rig(&m, &Parts, &[]);
        let joint = &rig.joints[0];
        let mut pose = Pose::default();
        pose.set(joint, [90f32.to_radians(), 0.0, 90f32.to_radians()]);
        let held = pose.get(joint.id).map(f32::to_degrees);
        assert!((held[0] - 45.0).abs() < 0.01, "the cone holds the tilt: {held:?}");
        assert!((held[2] - 90.0).abs() < 0.01, "the twist is free: {held:?}");
        assert!(joint.limits_of(TWIST).is_free());
        assert!(!joint.limits_of(0).is_free());
    }

    #[test]
    fn an_override_wins_over_what_was_read_off_the_parts() {
        let m = model_of(&[(1, 0, 0, 0), (2, 0, 24, 0)]);
        let p = ids(&m);
        let found = auto_rig(&m, &Parts, &[]).joints[0];

        let mut edits = RigEdits::default();
        let tuning = edits.tune(p[0], p[1]);
        tuning.port = Some(Port::Turntable);
        tuning.pivot = Some(Vec3::new(1.0, 2.0, 3.0));
        tuning.axis = Some(Vec3::X);
        let rig = auto_rig_edited(&m, &Parts, &[], &[], None, &edits);

        let joint = rig.joints[0];
        assert_eq!(joint.port, Port::Turntable);
        assert_eq!(joint.pivot, Vec3::new(1.0, 2.0, 3.0));
        assert_eq!(joint.axis, Vec3::X);
        // The kind decides how far it turns, so the limits follow the
        // override rather than staying with the ball they were read from.
        assert_eq!(joint.limits, Limits::of(Port::Turntable));
        assert_ne!(joint.pivot, found.pivot);
    }

    #[test]
    fn a_correction_naming_a_part_that_has_gone_is_dropped() {
        let m = model_of(&[(0, 0, 0, 0), (0, 0, 24, 0)]);
        let p = ids(&m);
        let mut edits = RigEdits::default();
        edits.cut(p[0], p[1], Port::Hinge);
        edits.bond(p[0], p[1]);
        edits.weld(p[0], p[1]);
        edits.tune(p[0], p[1]).axis = Some(Vec3::Y);
        assert!(!edits.is_empty());

        edits.retain_parts(&HashSet::from([p[0]]));
        assert!(edits.is_empty(), "{edits:?}");
    }

    #[test]
    fn a_model_with_no_corrections_is_rigged_exactly_as_before() {
        let m = model_of(&[(0, 0, 0, 0), (1, 0, 24, 0), (2, 0, 48, 0), (0, 0, 72, 0)]);
        let welded = vec![(ids(&m)[0], ids(&m)[1]), (ids(&m)[2], ids(&m)[3])];
        let plain = auto_rig(&m, &Parts, &welded);
        let edited = auto_rig_edited(&m, &Parts, &welded, &[], None, &RigEdits::default());
        assert_eq!(plain.segments, edited.segments);
        assert_eq!(plain.joints.len(), edited.joints.len());
        assert_eq!(plain.check, edited.check);
    }

    #[test]
    fn a_part_touching_both_halves_of_a_joint_goes_with_one_of_them() {
        // brick — ball | socket — brick, with a smooth block overlapping the
        // ball and the socket alike. Nothing confirmed holds it, so contact
        // is asked — and asked once: the block goes with one half and the
        // joint survives. Contact that could reach out twice would glue the
        // two halves together through it, which is how every joint in the
        // shipped model was once welded shut (B.33).
        let m = model_of(&[
            (0, 0, 0, 0),
            (1, 0, 24, 0),
            (2, 0, 48, 0),
            (0, 0, 72, 0),
            (5, 0, 36, 0),
        ]);
        let rig = auto_rig(&m, &Parts, &[]);

        assert_eq!(rig.joints.len(), 1, "the joint was welded shut: {:?}", rig.segments);
        assert_eq!(rig.segments.len(), 2, "{:?}", rig.segments);
        let joint = rig.joints[0];
        let (parent, child) = (rig.segment(joint.parent), rig.segment(joint.child));
        let (parent, child) = (parent.unwrap(), child.unwrap());
        assert!(
            !parent.parts.iter().any(|p| child.parts.contains(p)),
            "a part on both sides of the joint",
        );
        assert_eq!(parent.parts.len() + child.parts.len(), 5, "a part went missing");
    }

    /// brick + ball | socket + brick + ball | socket + brick: an arm with a
    /// shoulder and an elbow, held at the first brick.
    fn arm() -> (Model, Rig, Vec<PartInstanceId>) {
        let m = model_of(&[
            (0, 0, 0, 0),
            (1, 0, 24, 0),
            (2, 0, 48, 0),
            (0, 0, 72, 0),
            (1, 0, 96, 0),
            (2, 0, 120, 0),
            (0, 0, 144, 0),
        ]);
        let p = ids(&m);
        let welded = vec![(p[0], p[1]), (p[2], p[3]), (p[3], p[4]), (p[5], p[6])];
        let rig = auto_rig_held(&m, &Parts, &welded, Some(p[0]));
        (m, rig, p)
    }

    #[test]
    fn bodies_split_by_the_rig_and_poses_compare_by_how_far_the_weight_moves() {
        use crate::stability;
        let (m, rig, _) = arm();
        struct Weights;
        impl crate::analyze::PartMetrics for Weights {
            fn extent(&self, part: PartId) -> litor_model::Extent {
                Parts.extent(part)
            }
            fn weight_g(&self, _: PartId) -> f32 {
                1.0
            }
            fn has_top_studs(&self, _: PartId) -> bool {
                true
            }
        }
        let bodies = stability::bodies(&m, &rig, &Weights);
        assert_eq!(bodies.len(), 3, "shoulder, upper arm, forearm");
        assert_eq!(bodies.iter().map(|b| b.parts).sum::<usize>(), 7);

        let mut library = PoseLibrary::default();
        let mut bent = Pose::default();
        for j in &rig.joints {
            bent.set(j, [0.6, 0.0, 0.0]);
        }
        library.save("Bent", &rig, &bent);
        let weigh = |moved: &HashMap<PartInstanceId, litor_model::Transform>| {
            let posed = crate::posed::posed_model(&m, moved);
            let mut a = crate::Analysis::empty();
            let pts: Vec<Vec3> = posed.iter().map(|i| i.origin()).collect();
            a.centre_of_mass = (pts.iter().copied().sum::<Vec3>() / pts.len() as f32).to_array();
            a
        };
        let reports = stability::compare(&m, &rig, &library, &weigh);
        assert_eq!(reports.len(), 2);
        assert_eq!(reports[0].name, "As built");
        assert_eq!(reports[0].shift_mm, 0.0);
        assert!(reports[1].shift_mm > 1.0, "bending the arm moves the weight: {}", reports[1].shift_mm);
    }

    #[test]
    fn ik_reaches_a_target_the_arm_can_reach() {
        use crate::ik;
        let (m, rig, p) = arm();
        assert_eq!(rig.joints.len(), 2);
        let hand = rig.segment_of(p[6]).unwrap();
        let point = m.get(p[6]).unwrap().origin() + Vec3::new(0.0, 24.0, 0.0);
        // A target made by posing the arm by hand: certainly reachable.
        let mut by_hand = Pose::default();
        for j in &rig.joints {
            by_hand.set(j, [0.4, -0.3, 0.2]);
        }
        let goal = ik::effector_position(&rig, &by_hand, hand, point);
        // The solver's forward kinematics are the viewport's, or a reached
        // target would not be where the hand is drawn.
        let drawn = pose_transforms(&m, &rig, &by_hand)[&p[6]].transform_point(Vec3::new(0.0, 24.0, 0.0));
        assert!(drawn.distance(goal) < 1e-3, "{drawn:?} vs {goal:?}");
        let start = ik::effector_position(&rig, &Pose::default(), hand, point);
        assert!(start.distance(goal) > 20.0, "the target is somewhere else to begin with");

        let solved = ik::solve(&rig, &Pose::default(), hand, point, goal, 4, None);
        assert_eq!(solved.reach, ik::Reach::Reached, "{}", solved.distance);
        assert_eq!(solved.chain.len(), 2);
        let got = ik::effector_position(&rig, &solved.pose, hand, point);
        assert!(got.distance(goal) <= ik::REACHED);
    }

    #[test]
    fn ik_out_of_reach_points_and_stays_within_limits() {
        use crate::ik;
        let (m, rig, p) = arm();
        let hand = rig.segment_of(p[6]).unwrap();
        let point = m.get(p[6]).unwrap().origin() + Vec3::new(0.0, 24.0, 0.0);
        let goal = Vec3::new(2000.0, 300.0, 0.0);
        let start = ik::effector_position(&rig, &Pose::default(), hand, point).distance(goal);
        let solved = ik::solve(&rig, &Pose::default(), hand, point, goal, 4, None);
        assert_eq!(solved.reach, ik::Reach::Partial);
        assert!(solved.distance.is_finite() && solved.distance < start, "{start} -> {}", solved.distance);
        for j in &rig.joints {
            let a = solved.pose.get(j.id);
            for k in 0..3 {
                let l = j.limits_of(k);
                assert!(a[k].is_finite() && a[k] >= l.min - 1e-4 && a[k] <= l.max + 1e-4, "{a:?}");
            }
        }
    }

    #[test]
    fn ik_turns_only_the_chain_it_is_given() {
        use crate::ik;
        let (m, rig, p) = arm();
        let hand = rig.segment_of(p[6]).unwrap();
        let point = m.get(p[6]).unwrap().origin();
        let solved = ik::solve(&rig, &Pose::default(), hand, point, point + Vec3::new(60.0, -20.0, 0.0), 1, None);
        assert_eq!(solved.chain.len(), 1);
        let shoulder = ik::path_to(&rig, hand)[0];
        assert_eq!(solved.pose.get(shoulder), [0.0; 3], "the shoulder is outside the chain");
    }

    #[test]
    fn a_pose_mirrors_onto_the_other_side() {
        // Two arms, each a brick with a ball under a socket, either side of
        // x = 0 — the left arm's mirror image is the right arm.
        let m = model_of(&[(0, -100, 0, 0), (1, -100, 24, 0), (2, -100, 48, 0), (0, 100, 0, 0), (1, 100, 24, 0), (2, 100, 48, 0)]);
        let p = ids(&m);
        let welded = vec![(p[0], p[1]), (p[3], p[4])];
        let rig = auto_rig(&m, &Parts, &welded);
        assert_eq!(rig.joints.len(), 2);
        let left = *rig.joints.iter().find(|j| j.pivot.x < 0.0).unwrap();
        let right = *rig.joints.iter().find(|j| j.pivot.x > 0.0).unwrap();

        let mut pose = Pose::default();
        pose.set(&left, [0.3, -0.2, 0.5]);
        let centre = |seg: SegmentId| {
            let s = rig.segment(seg)?;
            let pts: Vec<Vec3> = s.parts.iter().filter_map(|id| m.get(*id)).map(|i| i.origin()).collect();
            Some(pts.iter().copied().sum::<Vec3>() / pts.len().max(1) as f32)
        };
        let (mirrored, lost) = mirror_pose(&rig, &pose, 0, 0.0, &centre);
        assert_eq!(lost, 0);
        assert_eq!(mirrored.get(left.id), [0.0; 3], "the left arm itself is not posed");
        let got = mirrored.get(right.id);
        assert!(got.iter().any(|a| *a != 0.0), "the right arm takes the pose: {got:?}");

        // And the right arm ends up where the left arm's reflection is: a
        // point on every moved part lands on the mirror of its twin's.
        let moved_left = pose_transforms(&m, &rig, &pose);
        let moved_right = pose_transforms(&m, &rig, &mirrored);
        assert!(!moved_left.is_empty() && moved_left.len() == moved_right.len());
        for (id, t) in &moved_left {
            let inst = m.get(*id).unwrap();
            let twin = m.iter().find(|i| i.part == inst.part && (i.origin().x + inst.origin().x).abs() < 1e-3).unwrap();
            let probe = Vec3::new(7.0, 11.0, 5.0);
            let here = t.transform_point(probe);
            let there = moved_right[&twin.id].transform_point(Vec3::new(-7.0, 11.0, 5.0));
            assert!((Vec3::new(-here.x, here.y, here.z) - there).length() < 1e-3, "{here:?} vs {there:?}");
        }

        // Mirroring twice is the pose it started as.
        let (back, _) = mirror_pose(&rig, &mirrored, 0, 0.0, &centre);
        let again = back.get(left.id);
        for k in 0..3 {
            assert!((again[k] - pose.get(left.id)[k]).abs() < 1e-5, "{again:?}");
        }
    }

    #[test]
    fn a_locked_joint_holds_and_a_locked_axis_holds_only_itself() {
        let m = model_of(&[(1, 0, 0, 0), (2, 0, 24, 0)]);
        let p = ids(&m);
        let mut edits = RigEdits::default();
        edits.tune(p[0], p[1]).axis_locked = [false, true, false];
        let rig = auto_rig_edited(&m, &Parts, &[], &[], None, &edits);
        let joint = rig.joints[0];
        let mut pose = Pose::default();
        pose.set(&joint, [0.3, 0.3, 0.3]);
        let got = pose.get(joint.id);
        assert!(got[0] != 0.0 && got[1] == 0.0 && got[2] != 0.0, "{got:?}");

        edits.tune(p[0], p[1]).locked = true;
        let rig = auto_rig_edited(&m, &Parts, &[], &[], None, &edits);
        let mut pose = Pose::default();
        pose.set(&rig.joints[0], [0.3, 0.3, 0.3]);
        assert!(pose.is_empty(), "locked holds every control");
        assert_eq!(rig.joints.len(), 1, "and is still a joint, not a weld");
    }

    #[test]
    fn a_seated_ball_is_confident_and_a_checked_joint_always_is() {
        let m = model_of(&[(1, 0, 0, 0), (2, 0, 24, 0)]);
        let rig = auto_rig(&m, &Parts, &[]);
        let review = rig.review();
        assert_eq!(review.joints, 1);
        assert_eq!(review.high + review.medium + review.review, 1);
        let p = ids(&m);
        let mut edits = RigEdits::default();
        edits.tune(p[0], p[1]).checked = true;
        let rig = auto_rig_edited(&m, &Parts, &[], &[], None, &edits);
        assert_eq!(rig.joints[0].confidence(&rig).0, Confidence::High);
    }

    #[test]
    fn library_rename_refuses_a_taken_name_and_duplicate_finds_a_free_one() {
        let mut lib = PoseLibrary::default();
        let rig = Rig::default();
        lib.save("Attack", &rig, &Pose::default());
        lib.save("Rest", &rig, &Pose::default());
        assert!(!lib.rename(1, "Attack"));
        assert!(lib.rename(1, "Kneel"));
        assert_eq!(lib.duplicate(0), Some(1));
        assert_eq!(lib.poses[1].name, "Attack 2");
        assert_eq!(lib.duplicate(0), Some(1));
        assert_eq!(lib.poses[1].name, "Attack 3");
    }

    #[test]
    fn selection_follows_bodies_branches_and_confirmed_links() {
        use crate::select::{SelectBy, select};
        // brick — ball | socket — brick, and a loose brick off to the side
        // that nothing holds.
        let m = model_of(&[(0, 0, 0, 0), (1, 0, 24, 0), (2, 0, 48, 0), (0, 0, 72, 0), (0, 400, 0, 0)]);
        let p = ids(&m);
        let welded = vec![(p[0], p[1]), (p[2], p[3])];
        let rig = auto_rig(&m, &Parts, &welded);
        assert_eq!(rig.joints.len(), 1);

        let body = select(&m, Some(&rig), &[p[0]], SelectBy::RigidBody);
        assert_eq!(body, vec![p[0], p[1]], "one side of the joint");

        let connected = select(&m, Some(&rig), &[p[0]], SelectBy::Connected);
        assert_eq!(connected, vec![p[0], p[1], p[2], p[3]], "across the joint, not to the loose brick");

        // The branch is whatever hangs off the seed's body, so it depends on
        // which side is the root — but either way it holds the seed's body
        // and never the loose brick.
        let branch = select(&m, Some(&rig), &[p[3]], SelectBy::JointBranch);
        assert!(branch.contains(&p[2]) && branch.contains(&p[3]), "{branch:?}");
        assert!(!branch.contains(&p[4]));
    }

    #[test]
    fn a_ball_in_a_socket_splits_the_model_in_two() {
        // brick — ball | socket — brick, welded along each side but not
        // across the joint.
        let m = model_of(&[(0, 0, 0, 0), (1, 0, 24, 0), (2, 0, 48, 0), (0, 0, 72, 0)]);
        let p = ids(&m);
        let welded = vec![(p[0], p[1]), (p[2], p[3])];
        let rig = auto_rig(&m, &Parts, &welded);

        assert_eq!(rig.joints.len(), 1, "{:?}", rig.joints);
        assert_eq!(rig.segments.len(), 2);
        let joint = rig.joints[0];
        assert_eq!(joint.port, Port::Ball);
        assert!(joint.is_ball());
        // The pivot is where the two parts meet, not either part's centre.
        // These two boxes touch on the plane y = 48, so that is the pivot; the
        // ball's own centre is at 36 and would be the wrong answer.
        assert!((joint.pivot.y - 48.0).abs() < 0.01, "pivot {:?}", joint.pivot);
        assert!(joint.pivot.x.abs() < 0.01 && joint.pivot.z.abs() < 0.01);

        // The bigger side stays put; both parts of the other side move.
        assert_eq!(rig.moved_by(joint.id).len(), 2);
    }

    #[test]
    fn a_joint_moves_its_child_and_leaves_the_rest_alone() {
        let m = model_of(&[(0, 0, 0, 0), (1, 0, 24, 0), (2, 0, 48, 0), (0, 0, 72, 0)]);
        let p = ids(&m);
        let rig = auto_rig(&m, &Parts, &[(p[0], p[1]), (p[2], p[3])]);
        let joint = rig.joints[0].id;

        let mut pose = Pose::default();
        assert!(pose_transforms(&m, &rig, &pose).is_empty(), "an untouched pose costs nothing");

        pose.set(rig.joint(joint).unwrap(), [std::f32::consts::FRAC_PI_2, 0.0, 0.0]);
        let moved = pose_transforms(&m, &rig, &pose);
        assert_eq!(moved.len(), 2, "only the child side");
        let child: Vec<_> = rig.moved_by(joint).into_iter().collect();
        for part in &child {
            assert!(moved.contains_key(part));
        }
        for part in p.iter().filter(|p| !child.contains(p)) {
            assert!(!moved.contains_key(part), "the parent side must not move");
        }
    }

    #[test]
    fn turning_a_joint_by_nothing_leaves_the_model_where_it_was() {
        let m = model_of(&[(0, 0, 0, 0), (1, 0, 24, 0), (2, 0, 48, 0), (0, 0, 72, 0)]);
        let p = ids(&m);
        let rig = auto_rig(&m, &Parts, &[(p[0], p[1]), (p[2], p[3])]);

        let mut pose = Pose::default();
        pose.set(&rig.joints[0], [0.5, 0.0, 0.0]);
        pose.set(&rig.joints[0], [0.0, 0.0, 0.0]);
        assert!(pose.is_empty(), "setting a joint back to zero forgets it");
        assert_eq!(pose.turned(), 0);
    }

    #[test]
    fn a_clip_turns_about_the_bar_it_grips() {
        // The first version used the line between the two parts' centres,
        // which for a clip on a bar is very nearly perpendicular to the answer
        // — measured at 0.17 against the real thing in the shipped sample.
        // Turning about that swings the clip through the model.
        let m = model_of(&[(4, 0, 0, 0), (3, 0, 24, 0)]);
        let rig = auto_rig(&m, &Parts, &[]);
        assert_eq!(rig.joints.len(), 1, "{:?}", rig.joints);

        let axis = rig.joints[0].axis.normalize();
        // The bar is six studs along X and one everywhere else.
        assert!(axis.x.abs() > 0.99, "axis {axis:?} does not run along the bar");
        // Which is exactly what the centre line is not: the parts are stacked
        // in Y, so that line points up.
        let centres = (Vec3::new(0.0, 24.0, 0.0) - Vec3::ZERO).normalize();
        assert!(axis.dot(centres).abs() < 0.01, "the old answer would have been {centres:?}");
    }

    #[test]
    fn a_joint_carries_what_is_attached_to_its_far_side() {
        // A ball that is welded to nothing used to be its own segment, so
        // turning the joint moved the ball and left the arm behind. A loose
        // part joins what it touches — as long as that does not put both ends
        // of a joint in one piece.
        //
        //   brick — socket | ball — brick — brick
        //                    ^ welded to nothing
        let m = model_of(&[(0, 0, 0, 0), (2, 0, 24, 0), (1, 0, 48, 0), (0, 0, 72, 0), (0, 0, 96, 0)]);
        let p = ids(&m);
        let rig = auto_rig(&m, &Parts, &[(p[0], p[1]), (p[3], p[4])]);

        assert_eq!(rig.joints.len(), 1, "{:?}", rig.joints);

        // The ball is in one piece with the arm it carries — that is the fix.
        let ball_side = rig.segment_of(p[2]).expect("the ball is in a segment");
        assert_eq!(rig.segment_of(p[3]), Some(ball_side), "the ball left its arm behind");
        assert_eq!(rig.segment_of(p[4]), Some(ball_side));
        assert_ne!(rig.segment_of(p[0]), Some(ball_side), "and it did not weld to the socket");

        // And the ball side is the side that swings — socket anchors — so the
        // arm goes with it.
        let moved = rig.moved_by(rig.joints[0].id);
        assert_eq!(moved, vec![p[2], p[3], p[4]], "the ball and its arm: {moved:?}");
    }

    #[test]
    fn the_socket_stays_and_the_ball_moves() {
        // The rule a builder uses without thinking: a shoulder does not swing
        // when you raise an arm. Anchoring the *larger* side instead picks the
        // wrong half the moment the moving half is the bigger one — which is
        // exactly the case built here.
        //
        //   socket — brick        |  ball — brick — brick — brick
        //   (two parts, anchored) |  (four parts, moves)
        let m = model_of(&[
            (2, 0, 0, 0),
            (0, 0, 24, 0),
            (1, 0, -24, 0),
            (0, 0, -48, 0),
            (0, 0, -72, 0),
            (0, 0, -96, 0),
        ]);
        let p = ids(&m);
        let rig = auto_rig(
            &m,
            &Parts,
            &[(p[0], p[1]), (p[2], p[3]), (p[3], p[4]), (p[4], p[5])],
        );

        assert_eq!(rig.joints.len(), 1, "{:?}", rig.joints);
        let joint = rig.joints[0];
        assert!(!joint.anchored_by_size, "a ball and a socket say which is which");

        let moved = rig.moved_by(joint.id);
        assert!(moved.contains(&p[2]), "the ball side moves: {moved:?}");
        assert!(!moved.contains(&p[0]), "and the socket side does not");
        assert_eq!(moved.len(), 4, "all four parts of the arm: {moved:?}");
    }

    #[test]
    fn turning_the_top_of_a_chain_carries_everything_below_it() {
        // A leg: hip, knee, ankle. Turning the hip has to take the thigh, the
        // shin *and* the foot — the whole leg swings from the pelvis.
        //
        // Orienting each joint on its own broke this. If one socket in the
        // chain happens to sit on the lower part rather than the upper, its
        // edge points back up the leg, the segment below becomes a root of its
        // own, and the hip carries the thigh and leaves the rest behind.
        // The body the leg hangs from: the model's main mass, and what has to
        // stay put when the leg swings.
        let mut parts = vec![(0u16, 0i32, 0i32, 0i32)];
        for k in 1..5 {
            parts.push((0, k * 40, 0, 0));
        }
        for level in 0..3 {
            let base = -24 - level * 72;
            // **The knee is fitted the other way up**, its socket below and
            // its ball above, which is how real models are built and is
            // exactly the case that used to break the chain.
            let (upper, lower) = if level == 1 { (1, 2) } else { (2, 1) };
            parts.push((upper, 0, base, 0));
            parts.push((lower, 0, base - 24, 0));
            parts.push((0, 0, base - 48, 0));
        }
        let m = model_of(&parts);
        let p = ids(&m);
        // The body is one piece; then each socket is welded to the part above
        // it and each ball to the part below, so the joints are the only thing
        // between the pieces of the leg.
        let welded = [
            (p[0], p[1]),
            (p[1], p[2]),
            (p[2], p[3]),
            (p[3], p[4]),
            (p[0], p[5]),
            (p[6], p[7]),
            (p[7], p[8]),
            (p[9], p[10]),
            (p[10], p[11]),
            (p[12], p[13]),
        ];
        let rig = auto_rig(&m, &Parts, &welded);
        assert_eq!(rig.joints.len(), 3, "hip, knee, ankle: {:?}", rig.joints);

        // The hip is the joint nearest the pelvis — the one whose parent is a
        // root.
        let hip = rig
            .joints
            .iter()
            .find(|j| rig.roots.contains(&j.parent))
            .expect("one joint hangs off the root");
        let moved = rig.moved_by(hip.id);
        assert_eq!(moved.len(), 8, "everything from the first ball down: {moved:?}");
        assert!(moved.contains(&p[13]), "the foot came along");
        assert!(!moved.contains(&p[0]), "the body stayed");

        // And the chain really is a chain, not three things side by side.
        let depth = rig.tree().iter().map(|(_, d, _)| *d).max().unwrap_or(0);
        assert_eq!(depth, 3, "hip, knee and ankle in a row");
    }

    #[test]
    fn a_piece_held_by_nothing_confirmed_is_attached_and_says_so() {
        // No confirmed connection anywhere: to this code, every brick floats.
        // 14% of the shipped sample is like that — curved slopes and tiles
        // drawn without the primitives connectors are read from. In one
        // assembly, touching is enough and says so; across assemblies a
        // piece held by nothing is attached to the model proper once, and
        // that is marked as the guess it is.
        let m = model_of(&[
            (0, 0, 0, 0),
            (2, 0, -24, 0),
            (1, 0, -48, 0),
            (0, 0, -72, 0),
            (0, 0, -96, 0),
        ]);
        let p = ids(&m);
        let rig = auto_rig(&m, &Parts, &[]);
        assert_eq!(rig.joints.len(), 1, "{:?}", rig.joints);
        let moved = rig.moved_by(rig.joints[0].id);
        assert_eq!(moved, vec![p[2], p[3], p[4]], "the whole foot: {moved:?}");
        assert!(
            rig.links.iter().any(|l| l.verdict == LinkVerdict::Touching && l.kind == LinkKind::Contact),
            "touching in one assembly, and it says so",
        );

        // The far brick in an assembly of its own: nothing in that assembly
        // holds it, so it is attached — and counted.
        let split = in_submodels(
            &[(0, 0, 0, 0), (2, 0, -24, 0), (1, 0, -48, 0), (0, 0, -72, 0), (0, 0, -96, 0)],
            &[&[0, 1, 2, 3], &[4]],
        );
        let q = ids(&split);
        let rig = auto_rig(&split, &Parts, &[]);
        assert_eq!(rig.check.inferred, 1);
        assert_eq!(rig.check.inferred_parts, 1);
        assert!(rig.moved_by(rig.joints[0].id).contains(&q[4]), "the stray brick stayed behind");
        assert!(rig.links.iter().any(|l| l.verdict == LinkVerdict::Inferred));
    }

    #[test]
    fn nothing_is_left_behind_when_a_joint_turns() {
        // 130 parts of the shipped model moved with nothing at all: pieces
        // held by a clip or a bar that none of the rules can read, sitting
        // still while the wing they belong to swung away.
        //
        // Here the far brick is welded to nothing and has no joint. It still
        // has to go with the piece it is buried in.
        let m = model_of(&[
            (0, 0, 0, 0),
            (2, 0, -24, 0),
            (1, 0, -48, 0),
            (0, 0, -72, 0),
            // Beside the last brick, sharing its space, joined to nothing.
            (0, 20, -72, 0),
        ]);
        let p = ids(&m);
        let rig = auto_rig(&m, &Parts, &[]);

        assert_eq!(rig.joints.len(), 1, "{:?}", rig.joints);
        let moved = rig.moved_by(rig.joints[0].id);
        assert!(moved.contains(&p[4]), "the stray brick stayed behind: {moved:?}");

        // And nothing anywhere in the rig moves with nothing.
        for root in &rig.roots {
            let alone = rig.children_of(*root).is_empty();
            assert!(!alone || rig.roots.len() == 1, "segment {root:?} moves with nothing");
        }
    }

    /// The same model, cut into submodels the way an `.mpd` or an `.io` is.
    fn in_submodels(parts: &[(u16, i32, i32, i32)], groups: &[&[usize]]) -> Model {
        let mut m = model_of(parts);
        let ids: Vec<_> = m.iter().map(|i| i.id).collect();
        let mut made = Vec::new();
        for (n, _) in groups.iter().enumerate() {
            made.push(m.add_submodel(format!("piece {n}"), None));
        }
        for (group, id) in groups.iter().zip(&made) {
            for index in group.iter() {
                if let Some(inst) = m.get_mut(ids[*index]) {
                    inst.submodel = *id;
                }
            }
        }
        m
    }

    #[test]
    fn a_submodel_names_a_piece_but_does_not_decide_it() {
        // Submodels were used to *build* the pieces for a while. They cannot
        // be: most builders never split one, and a rig built on a decomposition
        // nobody made is a rig built on nothing. They still supply the name,
        // which is the part of them worth having.
        let m = in_submodels(
            &[(0, 0, 0, 0), (0, 200, 0, 0), (0, 400, 0, 0)],
            &[&[0, 1], &[2]],
        );
        let rig = auto_rig(&m, &Parts, &[]);
        let ids: Vec<_> = m.iter().map(|i| i.id).collect();

        // Nothing here touches anything, so nothing is joined — the submodel
        // does not make it so.
        assert_eq!(rig.segments.len(), 3);
        let name = rig.segment(rig.segment_of(ids[0]).unwrap()).unwrap().name.clone();
        assert_eq!(name, "piece 0", "but the name comes through");
    }

    #[test]
    fn a_joint_still_splits_a_submodel() {
        // The author may well have put a hinge and both its halves in one
        // submodel. Grouping must not weld that shut.
        let m = in_submodels(
            &[(0, 0, 0, 0), (2, 0, -24, 0), (1, 0, -48, 0), (0, 0, -72, 0)],
            &[&[0, 1, 2, 3]],
        );
        let rig = auto_rig(&m, &Parts, &[]);
        assert_eq!(rig.joints.len(), 1, "the joint must survive: {:?}", rig.joints);
        assert_eq!(rig.segments.len(), 2);
    }

    #[test]
    fn a_model_nobody_split_up_is_not_one_rigid_piece() {
        // Every part of a hand-built model is in the one submodel a model
        // always has. Reading that as "the author says this is all one piece"
        // would make such a model impossible to rig.
        let m = model_of(&[(0, 0, 0, 0), (0, 200, 0, 0)]);
        assert_eq!(m.submodels().len(), 1);
        assert_eq!(auto_rig(&m, &Parts, &[]).segments.len(), 2);
    }

    #[test]
    fn a_pin_in_a_hole_turns_where_the_pin_is() {
        // Pin joints were read as neither a weld nor a joint: `welded_pairs`
        // keeps only what cannot move, and nothing else consulted the mating
        // table. Fifty parts of the shipped model hung off connections that
        // articulate and were treated as though they did not exist.
        //
        // They are also the best joints there are — the pivot and the axis
        // come off the connector, not off a bounding box.
        let m = model_of(&[(0, 0, 0, 0), (0, 0, -24, 0)]);
        let p = ids(&m);
        let turning = [crate::connect::TurningPair {
            held: p[0],
            moves: p[1],
            pivot: Vec3::new(1.0, 2.0, 3.0),
            axis: Vec3::X,
        }];
        let rig = auto_rig_full(&m, &Parts, &[], &turning, None);

        assert_eq!(rig.joints.len(), 1, "{:?}", rig.joints);
        let joint = rig.joints[0];
        assert_eq!(joint.port, Port::Pin);
        assert_eq!(joint.pivot, Vec3::new(1.0, 2.0, 3.0), "the connector's own place");
        assert_eq!(joint.axis, Vec3::X, "and its own axis");

        // The hole holds; the pin turns.
        let moved = rig.moved_by(joint.id);
        assert!(moved.contains(&p[1]), "{moved:?}");
        assert!(!moved.contains(&p[0]));
    }

    #[test]
    fn touching_never_joins_what_connections_already_hold() {
        // A body with two sockets, and an arm in each, each arm its own
        // assembly. The two arms' outer bricks sit face to face. Each arm is
        // held — by its own ball — and they were built apart, so their
        // touching means nothing: three pieces, two joints.
        //
        // Contact used to be the rule regardless (B.32), and it made this one
        // arm with two shoulders.
        let m = in_submodels(
            &[
                (0, 0, 0, 0),     // 0 body
                (0, 200, 0, 0),   // 1 body
                (2, 0, 24, 0),    // 2 socket
                (2, 200, 24, 0),  // 3 socket
                (1, 0, 48, 0),    // 4 ball, arm one
                (1, 200, 48, 0),  // 5 ball, arm two
                (0, 80, 100, 0),  // 6 arm one's brick
                (0, 120, 100, 0), // 7 arm two's brick, face to face with 6
            ],
            &[&[0, 1, 2, 3], &[4, 6], &[5, 7]],
        );
        let p = ids(&m);
        let welded = [(p[0], p[1]), (p[0], p[2]), (p[1], p[3]), (p[4], p[6]), (p[5], p[7])];
        let rig = auto_rig(&m, &Parts, &welded);

        assert_eq!(rig.joints.len(), 2, "{:?}", rig.joints);
        assert_eq!(rig.segments.len(), 3, "{:?}", rig.segments);
        assert_ne!(rig.segment_of(p[6]), rig.segment_of(p[7]), "the arms were glued together");
        assert_eq!(rig.check.inferred, 0, "nothing here is held by contact alone");
    }

    #[test]
    fn two_balls_in_a_row_are_a_hinge() {
        // A hip built as two sockets side by side with a ball of the leg in
        // each turns about the line through the two balls — one degree of
        // freedom. Read as two balls that disagree, it was locked, and the
        // shipped model's leg hung from the torso by contact with the other
        // foot.
        let m = model_of(&[
            (0, 0, 0, 0),    // body
            (2, 0, 24, 0),   // socket
            (2, 60, 24, 0),  // socket, three studs along
            (1, 0, 48, 0),   // ball
            (1, 60, 48, 0),  // ball
            (0, 30, 72, 0),  // the leg, over both balls
        ]);
        let p = ids(&m);
        let welded = [(p[0], p[1]), (p[0], p[2]), (p[3], p[5]), (p[4], p[5])];
        let rig = auto_rig(&m, &Parts, &welded);
        assert_eq!(rig.segments.len(), 2, "{:?}", rig.segments);
        assert_eq!(rig.joints.len(), 1, "{:?}", rig.joints);
        let joint = rig.joints[0];
        assert!(!joint.is_ball(), "one axis, not three");
        assert!((joint.axis.dot(Vec3::X)).abs() > 0.99, "about the line through the balls: {:?}", joint.axis);
        assert!((joint.pivot.x - 30.0).abs() < 0.01, "midway between them: {:?}", joint.pivot);
        assert_eq!(rig.check.locked, 0);
    }

    #[test]
    fn the_body_is_what_holds_still() {
        // A wing swings from the body, never the body from the wing. The body
        // here is the bigger piece *and* the socket side; the test that
        // matters is the one below it, where those disagree.
        let m = model_of(&[
            (0, 0, 0, 0),
            (0, 40, 0, 0),
            (0, 80, 0, 0),
            (2, 0, -24, 0),
            (1, 0, -48, 0),
            (0, 0, -72, 0),
        ]);
        let p = ids(&m);
        let rig = auto_rig(
            &m,
            &Parts,
            &[(p[0], p[1]), (p[1], p[2]), (p[0], p[3]), (p[4], p[5])],
        );
        let moved = rig.moved_by(rig.joints[0].id);
        assert!(!moved.contains(&p[0]), "the body moved: {moved:?}");
        assert!(moved.contains(&p[5]), "the wing did not: {moved:?}");
    }

    #[test]
    fn one_joint_fitted_backwards_does_not_decide_where_the_model_is_held() {
        // The body anchors two joints and is the ball side of a third. Earlier
        // that one backwards joint disqualified it from being the root, and a
        // 2,664-part model ended up rooted on an 81-part bracket with 2,005
        // parts hanging off a single joint.
        let mut parts = vec![(0u16, 0i32, 0i32, 0i32)];
        for k in 1..6 {
            parts.push((0, k * 40, 0, 0));
        }
        // Two limbs hanging off the body by sockets on the body.
        parts.push((2, 0, -24, 0)); // 6 socket on body
        parts.push((1, 0, -48, 0)); // 7 ball
        parts.push((0, 0, -72, 0)); // 8 limb
        parts.push((2, 40, -24, 0)); // 9 socket on body
        parts.push((1, 40, -48, 0)); // 10 ball
        parts.push((0, 40, -72, 0)); // 11 limb
        // And one fitted the other way round: the ball is on the body.
        parts.push((1, 80, -24, 0)); // 12 ball on body
        parts.push((2, 80, -48, 0)); // 13 socket
        parts.push((0, 80, -72, 0)); // 14 limb

        let m = model_of(&parts);
        let p = ids(&m);
        let mut welded: Vec<_> = (0..5).map(|k| (p[k], p[k + 1])).collect();
        welded.extend([
            (p[0], p[6]),
            (p[7], p[8]),
            (p[1], p[9]),
            (p[10], p[11]),
            (p[2], p[12]),
            (p[13], p[14]),
        ]);
        let rig = auto_rig(&m, &Parts, &welded);

        let root = rig.roots[0];
        let body = rig.segment(root).expect("a root segment");
        assert!(body.parts.contains(&p[0]), "the body is the root: {:?}", body.parts);
        assert!(body.parts.len() >= 6, "and it is the body, not a bracket");
        // Nothing moves the body.
        for joint in &rig.joints {
            assert!(!rig.moved_by(joint.id).contains(&p[0]), "{joint:?} moves the body");
        }
    }

    #[test]
    fn naming_a_part_decides_what_holds_still() {
        // Every rule for finding the body is a guess. On the shipped sample
        // the piece carrying a wing's socket is itself hung off the body by a
        // click joint, so turning that joint moves the socket too — right by
        // the tree and wrong to the builder looking at it. Pointing at a part
        // settles it, and nothing else has to change.
        let m = model_of(&[
            (0, 0, 0, 0),
            (0, 40, 0, 0),
            (0, 80, 0, 0),
            (2, 0, -24, 0),
            (1, 0, -48, 0),
            (0, 0, -72, 0),
        ]);
        let p = ids(&m);
        let welded = [(p[0], p[1]), (p[1], p[2]), (p[0], p[3]), (p[4], p[5])];

        // Left to itself the big side holds, and the small side swings.
        let loose = auto_rig(&m, &Parts, &welded);
        assert_eq!(loose.held, None);
        assert!(loose.moved_by(loose.joints[0].id).contains(&p[5]));
        assert!(!loose.moved_by(loose.joints[0].id).contains(&p[0]));

        // Name the small side and the whole thing turns over.
        let pinned = auto_rig_held(&m, &Parts, &welded, Some(p[5]));
        assert_eq!(pinned.held, Some(p[5]));
        let moved = pinned.moved_by(pinned.joints[0].id);
        assert!(moved.contains(&p[0]), "the named part now holds: {moved:?}");
        assert!(!moved.contains(&p[5]));
    }

    #[test]
    fn naming_a_part_that_is_not_in_the_model_changes_nothing() {
        let m = model_of(&[(2, 0, 0, 0), (1, 0, -24, 0)]);
        let plain = auto_rig(&m, &Parts, &[]);
        let odd = auto_rig_held(&m, &Parts, &[], Some(PartInstanceId(9999)));
        assert_eq!(odd.roots, plain.roots);
        assert_eq!(odd.segments, plain.segments);
    }

    #[test]
    fn a_ball_tilts_about_its_own_stalk_not_about_the_world() {
        // Turning a ball with Euler angles on the world axes made "tilt" mean
        // something different for every joint depending on which way it
        // happened to face: a ball fitted sideways tilted forwards. Two balls
        // pointing different ways, given the same numbers, must move by the
        // same amount relative to themselves.
        let upright = model_of(&[(2, 0, 0, 0), (1, 0, -24, 0), (0, 0, -48, 0)]);
        let q = ids(&upright);
        let rig_a = auto_rig(&upright, &Parts, &[(q[1], q[2])]);

        let mut pose = Pose::default();
        pose.set(&rig_a.joints[0], [0.4, 0.0, 0.0]);
        let moved = pose_transforms(&upright, &rig_a, &pose);
        let joint = rig_a.joints[0];

        // Tilt is across the stalk, so the part swings *sideways*: its
        // distance along the stalk from the pivot is kept, and it leaves the
        // stalk line. Rotating about the stalk instead would move nothing.
        let before = upright.get(q[2]).unwrap().transform().translation();
        let after = moved.get(&q[2]).expect("the ball side moved").translation();
        assert!((after - before).length() > 1.0, "a tilt has to actually tilt it");

        let along = |v: Vec3| (v - joint.pivot).dot(joint.axis);
        assert!(
            (along(after) - along(before)).abs() < (after - before).length(),
            "a tilt swings across the stalk rather than sliding along it"
        );
    }

    #[test]
    fn a_pivot_sits_on_the_joint_and_not_in_the_air() {
        // The pivot used to come from the parts' *footprint* boxes, and a ball
        // joint's whole point is the stalk sticking out of the plate — which
        // the footprint does not contain. The pivot has to be a point both
        // parts' geometry reaches.
        let m = model_of(&[(2, 0, 0, 0), (1, 0, -24, 0)]);
        let rig = auto_rig(&m, &Parts, &[]);
        let joint = rig.joints[0];

        for part in [joint.parts.0, joint.parts.1] {
            let inst = m.get(part).unwrap();
            let (lo, hi) = Parts.mesh_box(inst.part);
            let matrix = glam::Mat4::from_cols_array(&inst.transform().to_mat4());
            let local = matrix.inverse().transform_point3(joint.pivot);
            let away = (local.clamp(lo, hi) - local).length();
            assert!(away < 0.01, "pivot is {away} LDU outside part {part:?}");
        }
    }

    #[test]
    fn two_halves_that_do_not_say_which_is_which_admit_it() {
        // A clip and a bar do say, so this is the other way round: check the
        // flag is off when the families settle it, since a flag that is always
        // set tells nobody anything.
        let m = model_of(&[(4, 0, 0, 0), (3, 0, 24, 0)]);
        let rig = auto_rig(&m, &Parts, &[]);
        assert!(!rig.joints[0].anchored_by_size);
        // And the bar — the male half — is what swings.
        assert!(rig.moved_by(rig.joints[0].id).contains(&ids(&m)[1]));
    }

    #[test]
    fn rigging_the_same_model_twice_gives_the_same_rig() {
        // Union-find is order-sensitive and a HashMap hands its buckets back
        // in a different order every run; the same model gave 228 segments one
        // run and 232 the next, and a rig that will not sit still cannot be
        // posed.
        let m = model_of(&[
            (0, 0, 0, 0),
            (2, 0, 24, 0),
            (1, 0, 48, 0),
            (0, 0, 72, 0),
            (0, 40, 0, 0),
            (0, 40, 24, 0),
            (4, 80, 0, 0),
            (3, 80, 24, 0),
        ]);
        let p = ids(&m);
        let welded = [(p[0], p[1]), (p[2], p[3]), (p[4], p[5])];

        let first = auto_rig(&m, &Parts, &welded);
        for _ in 0..8 {
            let again = auto_rig(&m, &Parts, &welded);
            assert_eq!(again.segments, first.segments, "segments moved between runs");
            assert_eq!(again.joints.len(), first.joints.len());
            assert_eq!(again.roots, first.roots);
            for (a, b) in again.joints.iter().zip(&first.joints) {
                assert_eq!((a.parent, a.child, a.parts), (b.parent, b.child, b.parts));
            }
        }
    }

    #[test]
    fn a_joint_also_held_by_studs_does_not_move() {
        // A ball in a socket whose two parts are *also* studded together.
        // The studs win: the ball cannot turn, and offering it as a joint is
        // offering a control that tears the model.
        let m = model_of(&[(0, 0, 0, 0), (2, 0, 24, 0), (1, 0, 48, 0), (0, 0, 72, 0)]);
        let p = ids(&m);
        let locked = auto_rig(&m, &Parts, &[(p[0], p[1]), (p[1], p[2]), (p[2], p[3])]);
        assert!(locked.joints.is_empty(), "{:?}", locked.joints);
        assert_eq!(locked.check.locked, 1);
        assert_eq!(locked.segments.len(), 1);

        // Stacked is not studded: without the confirmed connection between
        // the two halves, the same parts are a joint.
        let free = auto_rig(&m, &Parts, &[(p[0], p[1]), (p[2], p[3])]);
        assert_eq!(free.joints.len(), 1, "{:?}", free.joints);
        assert_eq!(free.check.locked, 0);
    }

    #[test]
    fn a_joint_will_not_hold_an_angle_it_does_not_allow() {
        // A ball swings in a cone. Asking for a right angle gets the edge of
        // the cone, not a right angle — and not silently, because the panel
        // reads the angle back from the pose.
        let m = model_of(&[(0, 0, 0, 0), (1, 0, 24, 0), (2, 0, 48, 0), (0, 0, 72, 0)]);
        let p = ids(&m);
        let rig = auto_rig(&m, &Parts, &[(p[0], p[1]), (p[2], p[3])]);
        let joint = rig.joints[0];
        assert!(!joint.limits.is_free(), "a ball is not free");

        let mut pose = Pose::default();
        pose.set(&joint, [std::f32::consts::FRAC_PI_2, 0.0, 0.0]);
        assert!((pose.get(joint.id)[0] - joint.limits.max).abs() < 1e-6);
    }

    #[test]
    fn a_ratcheted_joint_only_stops_where_it_clicks() {
        let step = 22.5f32.to_radians();
        let limits = Limits::of(Port::Click);
        assert_eq!(limits.step, Some(step));
        // Two thirds of the way to the next detent rounds forward.
        assert!((limits.apply(step * 0.7) - step).abs() < 1e-5);
        assert!(limits.apply(step * 0.4).abs() < 1e-5);
        // And a clip is not ratcheted at all.
        assert!(Limits::of(Port::Clip).is_free());
    }

    #[test]
    fn a_saved_pose_survives_the_rig_being_read_again() {
        // Joint ids are handed out afresh each time, so a library keyed by
        // number would land somebody else's angles on the wrong joints. This
        // is the reason it is keyed by the parts instead.
        let m = model_of(&[(0, 0, 0, 0), (1, 0, 24, 0), (2, 0, 48, 0), (0, 0, 72, 0)]);
        let p = ids(&m);
        let welded = [(p[0], p[1]), (p[2], p[3])];
        let rig = auto_rig(&m, &Parts, &welded);

        let mut pose = Pose::default();
        pose.set(&rig.joints[0], [0.3, 0.0, 0.0]);
        let mut library = PoseLibrary::default();
        library.save("Landing", &rig, &pose);

        let again = auto_rig(&m, &Parts, &welded);
        let (loaded, lost) = library.load(0, &again).expect("the pose is there");
        assert_eq!(lost, 0);
        assert_eq!(loaded.get(again.joints[0].id), pose.get(rig.joints[0].id));
    }

    #[test]
    fn a_pose_whose_joint_has_gone_says_how_much_it_lost() {
        let m = model_of(&[(0, 0, 0, 0), (1, 0, 24, 0), (2, 0, 48, 0), (0, 0, 72, 0)]);
        let p = ids(&m);
        let rig = auto_rig(&m, &Parts, &[(p[0], p[1]), (p[2], p[3])]);
        let mut pose = Pose::default();
        pose.set(&rig.joints[0], [0.3, 0.0, 0.0]);
        let mut library = PoseLibrary::default();
        library.save("Landing", &rig, &pose);

        // The same library carried onto a model that has no such joint — the
        // parts were deleted, or the rig no longer finds it.
        let other = model_of(&[(0, 0, 0, 0), (0, 0, 24, 0)]);
        let q = ids(&other);
        let plain = auto_rig(&other, &Parts, &[(q[0], q[1])]);
        assert!(plain.joints.is_empty());
        let (loaded, lost) = library.load(0, &plain).expect("still in the library");
        assert!(loaded.is_empty());
        assert_eq!(lost, 1, "and it says so rather than looking applied");
    }

    #[test]
    fn saving_over_a_name_replaces_it() {
        let m = model_of(&[(0, 0, 0, 0), (1, 0, 24, 0), (2, 0, 48, 0), (0, 0, 72, 0)]);
        let p = ids(&m);
        let rig = auto_rig(&m, &Parts, &[(p[0], p[1]), (p[2], p[3])]);
        let mut library = PoseLibrary::default();
        let mut pose = Pose::default();

        pose.set(&rig.joints[0], [0.2, 0.0, 0.0]);
        library.save("Landing", &rig, &pose);
        pose.set(&rig.joints[0], [0.4, 0.0, 0.0]);
        library.save("Landing", &rig, &pose);

        assert_eq!(library.poses.len(), 1, "two Landings is worse than one");
        let (loaded, _) = library.load(0, &rig).unwrap();
        assert!((loaded.get(rig.joints[0].id)[0] - 0.4).abs() < 1e-6);
    }

    #[test]
    fn a_rotation_keeps_the_part_the_same_distance_from_the_pivot() {
        // A pose moves parts; it must not stretch them. The distance from the
        // pivot is what a rotation preserves, and getting the pivot order
        // wrong in the matrix product breaks exactly this.
        let m = model_of(&[(0, 0, 0, 0), (1, 0, 24, 0), (2, 0, 48, 0), (0, 0, 72, 0)]);
        let p = ids(&m);
        let rig = auto_rig(&m, &Parts, &[(p[0], p[1]), (p[2], p[3])]);
        let joint = rig.joints[0];

        let mut pose = Pose::default();
        pose.set(&joint, [0.7, 0.3, 0.0]);
        let moved = pose_transforms(&m, &rig, &pose);

        for (id, transform) in &moved {
            let before = m.get(*id).unwrap().transform().translation();
            let after = transform.translation();
            assert!(
                ((before - joint.pivot).length() - (after - joint.pivot).length()).abs() < 0.01,
                "part {id:?} changed its distance from the pivot"
            );
        }
    }
}
