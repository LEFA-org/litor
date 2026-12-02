//! Choosing a connection: which joint, in which orientation, and how good.
//!
//! The editor's grid placement answers "does this box rest on that box". This
//! answers "does this part's pin go into that part's hole", which is a
//! different question with three parts to it:
//!
//! 1. **Orientation correction** — a pin pointing up cannot enter a hole that
//!    faces sideways, so the part has to be turned first. Only the 24 lattice
//!    rotations are considered, so the answer stays exact.
//! 2. **Candidate scoring** — several joints are usually possible and the
//!    builder means one of them. More connectors seated at once wins, because a
//!    brick landing on eight studs is what was meant, not the one stud nearest
//!    the cursor.
//! 3. **Multi-point** — once a pair is seated, every other pair that lands on a
//!    partner is counted, which is also what makes the result stable: a whole
//!    row of studs is a much stronger signal than any single one.
//!
//! Bars, clips, balls and click hinges — the kinds read off a part's round
//! shapes rather than named by the library — are seated by the same search,
//! with two differences. A bar is a line: what takes it goes on anywhere
//! along it. And one is only seated where the builder points at it, where
//! nothing named is nearer the cursor ([`AIM_LDU`]), because a few shapes
//! read as one that are not.
//!
//! Pins, axles and their holes are seated along their lines rather than
//! point on point — a pin's collar flush on the face, an axle as deep as the
//! hole — and a pin, an axle or a hole pointed at wins over studs beside it;
//! see [`crate::technic`].

use glam::Vec3;
use litor_ldraw::{Connector, ConnectorKind};
use litor_model::Orientation;

use crate::free::Turn;
use crate::index::{Index, Socket};
use crate::mating::{Freedom, Grip, mating, sizes_fit};
use crate::technic;

/// A connector of the part being placed, in the part's own space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LocalSocket {
    pub kind: ConnectorKind,
    pub pos: Vec3,
    pub axis: Vec3,
    /// A hole's depth, 0 when nothing measured it, and its middle along
    /// its axis; see [`litor_ldraw::Connector::depth`].
    pub depth: f32,
    pub middle: f32,
}

impl From<Connector> for LocalSocket {
    fn from(c: Connector) -> Self {
        Self { kind: c.kind, pos: c.position, axis: c.axis, depth: c.depth, middle: c.middle }
    }
}

/// Which rotations the solver may put the part in.
///
/// Turning the part over to make a joint work is right when the builder asked
/// for a connection and wrong when they have already chosen a rotation and are
/// dropping a brick onto a stack. The caller knows which; the engine should not
/// guess.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Allowed {
    /// Any of the 24 — full orientation correction.
    Any,
    /// Upright only: the four quarter turns the grid editor has always had.
    Upright,
    /// Exactly this one: snap may move the part but never turn it.
    Only(Orientation),
}

impl Allowed {
    fn orientations(self) -> Vec<Orientation> {
        match self {
            Self::Any => Orientation::ALL.to_vec(),
            Self::Upright => {
                Orientation::ALL.into_iter().filter(|o| o.up() == glam::IVec3::Y).collect()
            }
            Self::Only(o) => vec![o],
        }
    }
}

/// Search settings.
#[derive(Debug, Clone, Copy)]
pub struct Params {
    /// Which rotations the part may be put in.
    pub allow: Allowed,
    /// How far from the cursor to look, in LDU. One brick is 20.
    pub radius: f32,
    /// How far two connectors may be apart and still count as one joint.
    pub seat_tolerance: f32,
    /// How closely the axes must line up: 1.0 is exact, and this is a cosine.
    pub axis_tolerance: f32,
    /// The line from the eye through the pointer, when there is one: eye
    /// and direction. The cursor is where that line meets a part's box, and
    /// a box is coarse — a handle at a plate's end is under the box's top.
    /// Whether a bar or a clip is pointed at is asked of the line instead.
    pub sight: Option<(Vec3, Vec3)>,
    /// The middle of the part's box, in its own space, when the caller
    /// knows it. A part going onto a pin or an axle goes where its middle is
    /// nearest the cursor — a beam over a pin takes it in the hole under the
    /// pointer — and a pin going into a hole the way that leaves most of it
    /// out towards the builder: in at the face looked at, a 3L pin by its
    /// short side.
    pub centre: Option<Vec3>,
    /// Half studs to slide along an axle from where the seat would be —
    /// what the arrow keys add while a part is being placed.
    pub slide: i32,
}

impl Default for Params {
    fn default() -> Self {
        // Three studs of reach, a tenth of a stud of slop. LDraw geometry is
        // exact, so the tolerance is for float error, not for guessing.
        Self {
            allow: Allowed::Any,
            radius: 60.0,
            seat_tolerance: 2.0,
            axis_tolerance: 0.99,
            sight: None,
            centre: None,
            slide: 0,
        }
    }
}

/// A proposed placement of the moving part.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Snap {
    /// The lattice rotation the part is turned by; when [`Snap::rotation`]
    /// says another, the nearest of the 24 to it.
    pub orientation: Orientation,
    /// The rotation itself, when it is not one of the lattice's: a part
    /// whose own pin, axle or hole is off its axes, turned to run along the
    /// line aimed at; see [`crate::free`]. Only with [`Allowed::Any`].
    pub rotation: Option<glam::Mat3>,
    /// Where the part's own origin goes, in world LDU.
    pub translation: Vec3,
    /// The pair that was seated first: a local connector and one in the index.
    pub primary: (usize, u32),
    /// How many pairs are seated in total, the primary included.
    pub joints: usize,
    pub freedom: Freedom,
    pub grip: Grip,
    pub score: f32,
    /// The primary pair's kinds: the part's connector, then the model's.
    pub kinds: (ConnectorKind, ConnectorKind),
    /// Which way the part slides along an axle from here, in world space,
    /// when the joint is one that slides that way: an axle in a hole, a hole
    /// on an axle. [`Params::slide`] moves it along this.
    pub slide_axis: Option<Vec3>,
    /// How far the model's connector it is seated on is from what the
    /// builder points at, in LDU: the pointer's line when [`Params::sight`]
    /// gives one, the cursor otherwise. Whether the joint is the one pointed
    /// at, for a caller weighing two searches against each other.
    pub aimed: f32,
}

/// Where a candidate's joint came from, for who is pointed at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Source {
    /// Point on point, as the library names it: a stud.
    Named,
    /// Read off a round shape.
    Read,
    /// A pin, an axle or a hole, along its line.
    Technic,
}

/// Whether two connectors can be seated against each other.
///
/// A male connector points out of its part and a female one points out of
/// hers, so a seated pair points *at* each other: the dot product is -1. A
/// hole is a line rather than a direction, and then either sign will do. A
/// ball has no direction at all: it sits in its socket any way round.
fn axes_meet(a: &LocalSocket, a_axis: Vec3, b: &Socket, tolerance: f32) -> bool {
    if !has_axis(a.kind) || !has_axis(b.kind) {
        return true;
    }
    let dot = a_axis.dot(b.axis);
    if a.kind.axis_is_directional() && b.kind.axis_is_directional() {
        dot <= -tolerance
    } else {
        dot.abs() >= tolerance
    }
}

/// How well two seated axes agree, 0 to 1, for the score.
fn alignment(a: ConnectorKind, a_axis: Vec3, b: ConnectorKind, b_axis: Vec3) -> f32 {
    if has_axis(a) && has_axis(b) { a_axis.dot(b_axis).abs() } else { 1.0 }
}

/// Whether a kind's axis means anything. A ball's is a placeholder.
fn has_axis(kind: ConnectorKind) -> bool {
    !matches!(kind, ConnectorKind::Ball | ConnectorKind::Socket)
}

/// Whether a kind takes a bar anywhere along it rather than at a point.
fn takes_a_bar(kind: ConnectorKind) -> bool {
    matches!(kind, ConnectorKind::Clip | ConnectorKind::BarHole)
}

/// How far off a bar's line a clip or a hole may sit and still be on it:
/// rounding, as `litor_build::connect` allows a joined bar.
const BAR_LINE: f32 = 1.0;

/// How far from the cursor a bar's end may be and the bar still be looked
/// at: a cursor on the middle of a long bar is far from both its ends. Five
/// studs, which is half of the longest bars a model is built with.
pub const BAR_REACH: f32 = 100.0;

/// How near the pointer — its line when [`Params::sight`] gives one, the
/// cursor otherwise — a bar, a clip, a ball or a hinge must be to be
/// snapped to, in LDU. These are read off a part's round shapes rather than
/// named by the library, and a few shapes read as one that are not — the
/// hollow stud of a minifig head is drawn as a clip is. Seating one is a
/// snap the builder points at, never one found on the way to a stud.
pub const AIM_LDU: f32 = 16.0;

/// What pointing straight at a bar, a clip, a ball or a hinge is worth in
/// the score: a joint and a half. A plate with a clip has studs and tubes
/// too, and pointed at a bar it means the bar, not the two studs beside it.
/// Only when nothing the library names is nearer the cursor, though: pointed
/// at a stud beside a bar, the stud is meant.
const AIMED: f32 = 15.0;

/// What seating on a stud or a tube the builder sees from behind is worth
/// off the score: more than any count of joints. Pointed at a brick's
/// underside with a plate in hand, the plate goes under it — on its two
/// tubes, not on top on the studs the pointer's line runs on to through
/// the brick, though the top has more of them; a stud can only be pressed
/// into from the side it faces. Only when something faces the builder.
const BEHIND: f32 = 1000.0;

/// What a pin's going in at the face looked at is worth: more than the
/// most `placed` tells a pin's two ways in apart by, 4.
const NEAR_FACE: f32 = 5.0;

/// What a joint read off a round shape is worth when it is what the
/// pointer is on, nearer than any stud: more than any count of studs.
const POINTED: f32 = 100.0;

/// What a looser seat on a part is worth off the score when a tighter one is
/// on the same part, nearer the pointer's mouth: more than any count of joints
/// and any of the pointed-at bonuses. See [`MOUTH_MARGIN`].
const LOOSER: f32 = 40.0;

/// How much nearer the pointer's line a hole's mouth must run to another
/// hole's of the same part for that one to be the hole the pointer is on, in
/// LDU. A gear's pin holes are a hub's width from its axle hole (14); the
/// pointer's line past the hub's face runs into them as it goes in.
const MOUTH_MARGIN: f32 = 3.0;

/// What a turn of the part's own — not one of the lattice's — is worth off
/// the score: a seat the lattice makes as well is the one a part on the
/// grid takes. Less than a joint, more than a rounding.
const FREE_TURN: f32 = 0.5;

/// Whether a stud or a tube at `pos`, facing `axis`, is seen from behind
/// from `eye`: past square to the line of sight by a little, so a stud
/// seen edge on is not.
fn seen_from_behind(kind: ConnectorKind, pos: Vec3, axis: Vec3, eye: Vec3) -> bool {
    matches!(kind, ConnectorKind::Stud | ConnectorKind::StudTube) && axis.dot((eye - pos).normalize_or_zero()) < -0.1
}

/// A bar as its part holds it: every end of it that lies on one line, and
/// the stretch between them, where a clip or a hole may sit. A bar is
/// declared by its two ends as an axle is by its tips; this is the line
/// `litor_build::connect` joins a bar along.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Bar<Id> {
    /// Its first end, which stands for it.
    first: Id,
    origin: Vec3,
    axis: Vec3,
    /// Along `axis` from `origin`.
    lo: f32,
    hi: f32,
}

impl<Id: Copy> Bar<Id> {
    fn at(&self, t: f32) -> Vec3 {
        self.origin + self.axis * t
    }

    fn ends(&self) -> (Vec3, Vec3) {
        (self.at(self.lo), self.at(self.hi))
    }

    /// The point of the stretch nearest `p`.
    fn nearest(&self, p: Vec3) -> Vec3 {
        self.at((p - self.origin).dot(self.axis).clamp(self.lo, self.hi))
    }

    /// The point of the stretch nearest the line through `o` along `dir`:
    /// where a pointer's line crosses the bar, or passes it closest.
    fn nearest_to_line(&self, o: Vec3, dir: Vec3) -> Vec3 {
        let dir = dir.normalize_or(Vec3::NEG_Y);
        let b = self.axis.dot(dir);
        let square = 1.0 - b * b;
        if square < 1e-6 {
            // Looking straight down the bar: every point is as near.
            return self.nearest(o);
        }
        let w = self.origin - o;
        let t = (b * dir.dot(w) - self.axis.dot(w)) / square;
        self.at(t.clamp(self.lo, self.hi))
    }

    /// Whether a clip or a hole at `p`, along `axis`, sits on it.
    fn holds(&self, p: Vec3, axis: Vec3, params: Params) -> bool {
        if self.axis.dot(axis).abs() < params.axis_tolerance {
            return false;
        }
        let d = p - self.origin;
        let t = d.dot(self.axis);
        (d - self.axis * t).length() <= BAR_LINE
            && t >= self.lo - params.seat_tolerance
            && t <= self.hi + params.seat_tolerance
    }

    fn turned(&self, turn: &Turn) -> Self {
        Self { origin: turn.apply(self.origin), axis: turn.apply(self.axis), ..*self }
    }

    fn moved(&self, by: Vec3) -> Self {
        Self { origin: self.origin + by, ..*self }
    }
}

/// The bars among one part's bar ends, in the order they are met.
fn bars_of<Id: Copy>(ends: impl Iterator<Item = (Id, Vec3, Vec3)>) -> Vec<Bar<Id>> {
    let mut bars: Vec<Bar<Id>> = Vec::new();
    for (id, pos, axis) in ends {
        let found = bars.iter_mut().find(|b| {
            let d = pos - b.origin;
            b.axis.dot(axis).abs() >= 0.98 && (d - b.axis * d.dot(b.axis)).length() <= BAR_LINE
        });
        match found {
            Some(bar) => {
                let t = (pos - bar.origin).dot(bar.axis);
                bar.lo = bar.lo.min(t);
                bar.hi = bar.hi.max(t);
            }
            None => bars.push(Bar { first: id, origin: pos, axis: axis.normalize_or(Vec3::Y), lo: 0.0, hi: 0.0 }),
        }
    }
    bars
}

/// Every bar in the model with an end within `reach` of `at`, whole: its
/// other end may be anywhere.
fn bars_near(index: &Index, at: Vec3, reach: f32) -> Vec<Bar<u32>> {
    let mut owners: Vec<_> =
        index.near_lines(at, reach).into_iter().filter(|(_, s)| s.kind == ConnectorKind::Bar).map(|(_, s)| s.owner).collect();
    owners.sort_unstable();
    owners.dedup();
    owners
        .into_iter()
        .flat_map(|owner| {
            bars_of(
                index
                    .of_owner(owner)
                    .filter(|(_, s)| s.kind == ConnectorKind::Bar)
                    .map(|(id, s)| (id, s.pos, s.axis)),
            )
        })
        .collect()
}

/// Every lattice rotation that turns `local` into `target`, best first.
///
/// The checklist calls this orientation correction. There are always four —
/// the rolls about the shared axis — and they are returned in table order so
/// the same input gives the same answer twice running.
pub fn orientations_aligning(local: Vec3, target: Vec3) -> Vec<Orientation> {
    let local = local.normalize_or(Vec3::Y);
    let target = target.normalize_or(Vec3::Y);
    Orientation::ALL
        .into_iter()
        .filter(|o| o.apply_f32(local).dot(target) > 0.999)
        .collect()
}

/// The best placement for a part whose connectors are `local`, or `None` when
/// nothing in reach can take it.
pub fn solve(
    local: &[LocalSocket],
    index: &Index,
    cursor: Vec3,
    params: Params,
) -> Option<Snap> {
    candidates(local, index, cursor, params).into_iter().next()
}

/// Every placement worth offering, best first.
///
/// A stud, a pin, an axle, a ball and a hinge are seated point on point. A
/// bar is a stretch of line: a clip or a hole goes on it where the cursor is
/// along it, and a part's own bar goes into a hole by an end and into a clip
/// by its middle — it slides from there, which the freedom says.
pub fn candidates(
    local: &[LocalSocket],
    index: &Index,
    cursor: Vec3,
    params: Params,
) -> Vec<Snap> {
    candidates_through(local, index, cursor, params, &|_| None)
}

/// [`candidates`], told what the faces of a part say where the pointer's
/// line meets it. `surface` is asked of a part of the model, at most once
/// each, and gives how far along the line of sight from the eye the line
/// first meets one of its faces — or `None` for no say. It is asked only of
/// the part owning a pin, an axle or a hole that the line passes within
/// [`AIM_LDU`] of but which begins beyond where the cursor, the line's
/// meeting with the part's box, would have the line end: a cone open at its
/// foot, its cross in the roof inside, which the box says nothing of. For
/// every other part the answer would change nothing.
pub fn candidates_through(
    local: &[LocalSocket],
    index: &Index,
    cursor: Vec3,
    params: Params,
    surface: &dyn Fn(litor_model::PartInstanceId) -> Option<f32>,
) -> Vec<Snap> {
    let nearby = index.near(cursor, params.radius);
    let model_bars: Vec<Bar<u32>> = if local.iter().any(|s| takes_a_bar(s.kind)) {
        bars_near(index, cursor, params.radius + BAR_REACH)
    } else {
        Vec::new()
    };
    // The model's pins, axles and holes, out as far as the part reaches
    // from a joint in reach of the cursor, so that a beam counts every pin
    // it lands on.
    let technic = local.iter().any(|s| technic::is_technic(s.kind));
    let model_lines: technic::Lines<u32> = if technic {
        let reach = local.iter().map(|s| s.pos.length()).fold(0.0, f32::max) * 2.0 + technic::PIN_HALF;
        technic::model_lines(index, cursor, params.radius + reach)
    } else {
        technic::Lines::default()
    };
    if (nearby.is_empty() && model_bars.is_empty() && model_lines.is_empty()) || local.is_empty() {
        return Vec::new();
    }
    let pointer = technic::Pointer {
        cursor,
        eye: params.sight.map_or(cursor, |(eye, _)| eye),
        sight: params.sight,
        slide: params.slide,
        axis_tolerance: params.axis_tolerance,
        surfaces: &[],
    };
    let targets = technic::targets(&model_lines, &pointer, params.radius);
    let surfaces: Vec<(litor_model::PartInstanceId, f32)> = if technic && params.sight.is_some() {
        technic::owners_looked_into(&targets, &pointer, AIM_LDU).into_iter().filter_map(|o| surface(o).map(|t| (o, t))).collect()
    } else {
        Vec::new()
    };
    let pointer = technic::Pointer { surfaces: &surfaces, ..pointer };
    let targets = technic::keep_seen(targets, &pointer, params.radius);
    // How far a joint is from what the builder points at: the pointer's line
    // when there is one, the cursor otherwise.
    let aim = |p: Vec3| match params.sight {
        Some((eye, dir)) => {
            let dir = dir.normalize_or(Vec3::NEG_Y);
            let v = p - eye;
            (v - dir * v.dot(dir).max(0.0)).length().min(p.distance(cursor))
        }
        None => p.distance(cursor),
    };
    let own_bars: Vec<Bar<usize>> = bars_of(
        local.iter().enumerate().filter(|(_, s)| s.kind == ConnectorKind::Bar).map(|(i, s)| (i, s.pos, s.axis)),
    );

    let mut found: Vec<Snap> = Vec::new();
    // For each of `found`: how far its joint is from the pointer, and where
    // it came from.
    let mut aimed: Vec<(f32, Source, bool)> = Vec::new();
    // For each of `found`: the hole its Technic seat is in, when it is in
    // one; see [`Mouth`].
    let mut mouths: Vec<Option<Mouth>> = Vec::new();
    let mut turns: Vec<Turn> = params.allow.orientations().into_iter().map(Turn::of).collect();
    // A part with a pin, an axle or a hole off its own axes, free to turn:
    // the turns of its own that put it along the lines pointed at.
    if technic && params.allow == Allowed::Any {
        turns.extend(crate::free::turns(local, &targets, &pointer));
    }
    for turn in turns {
        let orientation = turn.lattice;
        let rotation = turn.free;
        // The part's connectors, turned but not yet moved.
        let turned: Vec<(Vec3, Vec3)> = local.iter().map(|s| (turn.apply(s.pos), turn.apply(s.axis))).collect();
        let turned_bars: Vec<Bar<usize>> = own_bars.iter().map(|b| b.turned(&turn)).collect();
        let lines = if technic {
            technic::Lines::of(local.iter().zip(&turned).enumerate().filter(|(_, (s, _))| technic::is_technic(s.kind)).map(
                |(i, (s, (pos, axis)))| technic::Piece { id: i, owner: None, kind: s.kind, pos: *pos, axis: *axis, depth: s.depth, middle: s.middle },
            ))
        } else {
            technic::Lines::default()
        };
        let part = Turned {
            local,
            turned: &turned,
            bars: &turned_bars,
            lines: &lines,
            sphere: lines.sphere(),
            model_lines: &model_lines,
            counted: Default::default(),
        };

        // Seat this pair, then see what else lands. `at` is where the joint
        // is; a joint read off a round shape is only offered where the
        // builder is pointing, and then it is what they mean.
        let mut offer = |primary: (usize, u32), at: Vec3, translation: Vec3, rule: crate::mating::Mating, align: f32, read: bool| {
            let distance = at.distance(cursor);
            let aimed_at = aim(at);
            if read && aimed_at > AIM_LDU {
                return;
            }
            let joints = part.seated(translation, index, &model_bars, params);
            let score = joints as f32 * 10.0
                + if rule.grip == Grip::Clutch { 2.0 } else { 0.0 }
                + if read { AIMED } else { 0.0 }
                + align
                - distance * 0.05;
            found.push(Snap {
                orientation,
                rotation,
                translation,
                primary,
                joints,
                freedom: rule.freedom,
                grip: rule.grip,
                score,
                kinds: (local[primary.0].kind, index.get(primary.1).map_or(local[primary.0].kind.mate(), |s| s.kind)),
                slide_axis: None,
                aimed: aimed_at,
            });
            let behind = params.sight.is_some_and(|(eye, _)| index.get(primary.1).is_some_and(|s| seen_from_behind(s.kind, s.pos, s.axis, eye)));
            aimed.push((aimed_at, if read { Source::Read } else { Source::Named }, behind));
            mouths.push(None);
        };

        // (A turn of the part's own is for its pins, axles and holes along their
        // lines, below: nothing else of it is seated by one.)
        for (i, socket) in local.iter().enumerate().filter(|_| rotation.is_none()) {
            let (pos, axis) = turned[i];
            match socket.kind {
                // Its bars as wholes, and its pins, axles and holes along
                // their lines, below.
                ConnectorKind::Bar => {}
                kind if technic::is_technic(kind) => {}
                // A clip or a hole goes on a bar where the cursor is along it.
                kind if takes_a_bar(kind) => {
                    let Some(rule) = mating(kind, ConnectorKind::Bar) else { continue };
                    for bar in &model_bars {
                        if bar.axis.dot(axis).abs() < params.axis_tolerance {
                            continue;
                        }
                        let at = match params.sight {
                            Some((eye, dir)) => bar.nearest_to_line(eye, dir),
                            None => bar.nearest(cursor),
                        };
                        offer((i, bar.first), at, at - pos, rule, 1.0, true);
                    }
                }
                kind => {
                    for (target_id, target) in &nearby {
                        let Some(rule) = mating(kind, target.kind) else { continue };
                        if !sizes_fit(kind, socket.depth, target.kind, target.depth) {
                            continue;
                        }
                        if !axes_meet(socket, axis, target, params.axis_tolerance) {
                            continue;
                        }
                        let read = !kind.is_declared();
                        offer((i, *target_id), target.pos, target.pos - pos, rule, alignment(kind, axis, target.kind, target.axis), read);
                    }
                }
            }
        }
        // The part's own bars: into a hole by an end, into a clip by the middle.
        for bar in turned_bars.iter().filter(|_| rotation.is_none()) {
            for (target_id, target) in &nearby {
                if !takes_a_bar(target.kind) || bar.axis.dot(target.axis).abs() < params.axis_tolerance {
                    continue;
                }
                let Some(rule) = mating(ConnectorKind::Bar, target.kind) else { continue };
                let (lo, hi) = bar.ends();
                let points: &[Vec3] = match target.kind {
                    ConnectorKind::BarHole if bar.hi > bar.lo => &[lo, hi],
                    ConnectorKind::BarHole => &[lo],
                    _ => &[(lo + hi) * 0.5],
                };
                for p in points {
                    offer((bar.first, *target_id), target.pos, target.pos - *p, rule, 1.0, true);
                }
            }
        }
        // Pins, axles and holes, seated along their lines.
        for o in technic::offers(&lines, &targets, pointer) {
            let joints = part.seated(o.translation, index, &model_bars, params);
            // Seated by its line but joined by nothing the model counts —
            // a hole drawn from one face over a pin the wrong way round,
            // its position past the pin's tip — it is not a seat: the part
            // was put on and was joined to nothing. The same hole the other
            // way round is.
            if joints == 0 {
                continue;
            }
            // Where the part's middle ends up: nearest the cursor for a part
            // going onto a pin or an axle, which tells which of its holes;
            // out towards the builder for a pin going into a hole, which
            // tells which face and which side of the pin.
            let middle = params.centre.map(|c| turn.apply(c) + o.translation);
            let placed = match (middle, o.side) {
                (Some(m), Some((at, out))) => (m - at).dot(out).clamp(-40.0, 40.0) * 0.05,
                (Some(m), None) => -m.distance(cursor) * 0.02,
                (None, _) => 0.0,
            };
            // And in at the face looked at: a half pin is as much out of
            // the hole one way round as the other, and went in from the far
            // face as often as not; a long pin or a half pin into a thin
            // liftarm, whose hole is shorter than a half, went in from the
            // far face for the length of it that then stood out towards the
            // builder. More than any of that is worth, which is at most
            // four: the collar on the face looked at, and of the ways in
            // from there, the one that leaves most of the part out.
            let near_face = match o.side {
                Some((_, out)) if turned[o.primary.0].1.dot(out) < -0.5 => NEAR_FACE,
                _ => 0.0,
            };
            let placed = placed + near_face;
            // An axle in an axle hole, when the part has both kinds about
            // the pointer: a wheel goes onto an axle by its hub, not by a
            // pin hole beside it, and a liftarm by the hole that grips it.
            // Half a joint's worth of a tenth: enough to settle a near tie,
            // never to take the part off the hole the pointer picks out.
            let gripped = if o.kinds == (ConnectorKind::AxleHole, ConnectorKind::Axle) { 0.5 } else { 0.0 };
            let score = joints as f32 * 10.0 + 1.0 - o.distance * 0.05 + placed + gripped;
            found.push(Snap {
                orientation,
                rotation,
                translation: o.translation,
                primary: o.primary,
                joints,
                freedom: o.rule.freedom,
                grip: o.rule.grip,
                score,
                kinds: o.kinds,
                slide_axis: o.slide,
                aimed: technic::aim(&o.target, o.owner, &pointer),
            });
            aimed.push((technic::aim(&o.target, o.owner, &pointer), Source::Technic, false));
            mouths.push(Mouth::of(&o, index, &pointer));
        }
    }
    // A turn of the part's own is for a part that the lattice cannot seat
    // where the pointer is: a pin, an axle or a hole of it that is on the
    // line pointed at in one of the 24 is what the builder gets. A dragon
    // with a ring of pins at 22 degrees is put in a hole by its pin, not
    // by whichever of them is turned to run along it.
    if found.iter().zip(&aimed).any(|(s, (d, source, _))| s.rotation.is_none() && *source == Source::Technic && *d <= AIM_LDU) {
        let own: Vec<bool> = found.iter().map(|s| s.rotation.is_some()).collect();
        let mut at = own.iter();
        found.retain(|_| !*at.next().unwrap_or(&false));
        let mut at = own.iter();
        aimed.retain(|_| !*at.next().unwrap_or(&false));
        let mut at = own.iter();
        mouths.retain(|_| !*at.next().unwrap_or(&false));
    }
    // A named joint nearer the cursor than a read one is the one pointed at.
    let nearest = |of: &[Source]| aimed.iter().filter(|(_, s, _)| of.contains(s)).map(|(d, ..)| *d).fold(f32::INFINITY, f32::min);
    let named = nearest(&[Source::Named, Source::Technic]);
    // And a pin, an axle or a hole pointed at is what is meant, more than
    // the studs a part could land on beside it: a Technic brick aimed at a
    // pin standing out of another goes on the pin, not on the studs above.
    let studs = nearest(&[Source::Named]);
    let facing = aimed.iter().any(|(_, s, behind)| *s != Source::Named || !behind);
    // And when nothing faces the builder — every joint on offer a stud or
    // a tube seen from behind, a part with only tubes held under a brick
    // — none of them is what is pointed at: the part went on top, onto
    // studs the pointer's line only reaches through the brick. Nothing is
    // offered, and the caller turns the part, or puts it on the surface
    // the pointer is on.
    if !facing && !aimed.is_empty() {
        return Vec::new();
    }
    for (snap, (distance, source, behind)) in found.iter_mut().zip(&aimed) {
        match source {
            Source::Read if *distance > named => snap.score -= AIMED,
            // A ball, a socket, a clip or a bar pointed at, nearer the
            // pointer than any stud, is what is meant however many studs
            // the part could land on beside it: a towball aimed at the
            // socket of a plate went onto the plate's four studs.
            Source::Read if *distance <= AIM_LDU && *distance < studs => snap.score += POINTED,
            Source::Technic if *distance <= AIM_LDU && *distance <= studs => snap.score += AIMED,
            _ => {}
        }
        if *behind && facing {
            snap.score -= BEHIND;
        }
        if snap.rotation.is_some() {
            snap.score -= FREE_TURN;
        }
    }
    // The pointer is on one hole of a part: the one whose mouth its line
    // runs through. A pin or an axle that has an axle hole of that part to
    // go into — the cross a gear's hub has — does not go into a round hole
    // beside it, which seats as many joints and is as near the line past the
    // face. Which pairs seat at all is the mating table's, as before: this
    // only ranks, and only against a seat on the same part whose axle hole
    // the pointer is nearer.
    let on_an_axle_hole: Vec<Mouth> = found
        .iter()
        .zip(&mouths)
        .filter_map(|(snap, mouth)| mouth.filter(|m| m.kinds == (ConnectorKind::Axle, ConnectorKind::AxleHole) && snap.aimed <= AIM_LDU))
        .collect();
    if !on_an_axle_hole.is_empty() {
        for (snap, mouth) in found.iter_mut().zip(&mouths) {
            let Some(m) = mouth else { continue };
            let round = m.kinds.1 == ConnectorKind::PinHole;
            if round && on_an_axle_hole.iter().any(|a| a.owner == m.owner && a.distance + MOUTH_MARGIN < m.distance) {
                snap.score -= LOOSER;
            }
        }
    }

    // Best first, and deterministic all the way down: the same model and the
    // same cursor must propose the same connection every frame.
    found.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.rotation.is_some().cmp(&b.rotation.is_some()))
            .then(a.orientation.index().cmp(&b.orientation.index()))
            .then(a.primary.0.cmp(&b.primary.0))
            .then(a.primary.1.cmp(&b.primary.1))
    });
    found
}

/// The hole a pin or an axle of the part goes into, and how far the pointer
/// is from its mouth, for telling which hole the pointer is on.
///
/// [`technic::aim`] is the pointer's line against the hole's whole length,
/// and the line runs on past the face it meets: a slanted one goes in at a
/// gear's axle hole and passes within a few LDU of the pin holes beside it,
/// deeper in. Which hole the pointer is *on* is where the line crosses the
/// plane of the mouth the builder looks into.
#[derive(Debug, Clone, Copy)]
struct Mouth {
    owner: litor_model::PartInstanceId,
    /// The part's pin or axle, then the hole's kind.
    kinds: (ConnectorKind, ConnectorKind),
    /// From the pointer's line at the mouth's plane to the mouth's centre.
    distance: f32,
}

impl Mouth {
    fn of(offer: &technic::Offer, index: &Index, pointer: &technic::Pointer<'_>) -> Option<Self> {
        let (mine, theirs) = offer.kinds;
        if !matches!(mine, ConnectorKind::Pin | ConnectorKind::Axle) || !matches!(theirs, ConnectorKind::PinHole | ConnectorKind::AxleHole) {
            return None;
        }
        let owner = index.get(offer.primary.1)?.owner;
        let line = offer.target;
        let (a, b) = (line.start, line.end());
        let (eye, dir) = pointer.sight.map_or((pointer.cursor, Vec3::NEG_Y), |(eye, dir)| (eye, dir.normalize_or(Vec3::NEG_Y)));
        let mouth = if a.distance(eye) <= b.distance(eye) { a } else { b };
        let across = dir.dot(line.axis);
        let t = if across.abs() > 0.05 { (mouth - eye).dot(line.axis) / across } else { -1.0 };
        let at = if t >= 0.0 { eye + dir * t } else { eye + dir * (mouth - eye).dot(dir).max(0.0) };
        Some(Self { owner, kinds: offer.kinds, distance: at.distance(mouth) })
    }
}

/// The part being placed, turned one way.
struct Turned<'a> {
    local: &'a [LocalSocket],
    turned: &'a [(Vec3, Vec3)],
    bars: &'a [Bar<usize>],
    lines: &'a technic::Lines<usize>,
    /// Round `lines`, for what of the model they could reach.
    sphere: (Vec3, f32),
    model_lines: &'a technic::Lines<u32>,
    /// What [`Turned::seated`] has counted, by where the part was moved to.
    /// A brick's eight tubes over a plate's studs make the same placement
    /// many times over, one for each pair; it is counted once.
    counted: std::cell::RefCell<crate::index::CellMap<[i32; 3], usize>>,
}

impl Turned<'_> {
    /// How many of the part's connectors find a partner at this placement.
    ///
    /// A bar counts once for every clip and hole on it; a clip or a hole
    /// counts when it sits on one of `model_bars`.
    fn seated(&self, translation: Vec3, index: &Index, model_bars: &[Bar<u32>], params: Params) -> usize {
        // To a 64th of an LDU: float error apart, the same placement.
        let key = (translation * 64.0).round().as_ivec3().to_array();
        if let Some(n) = self.counted.borrow().get(&key) {
            return *n;
        }
        let n = self.count(translation, index, model_bars, params);
        self.counted.borrow_mut().insert(key, n);
        n
    }

    fn count(&self, translation: Vec3, index: &Index, model_bars: &[Bar<u32>], params: Params) -> usize {
        let points = self
            .local
            .iter()
            .zip(self.turned)
            .filter(|(socket, (pos, axis))| {
                let at = *pos + translation;
                match socket.kind {
                    ConnectorKind::Bar => false,
                    // Along their lines, below.
                    kind if technic::is_technic(kind) => false,
                    kind if takes_a_bar(kind) => model_bars.iter().any(|b| b.holds(at, *axis, params)),
                    kind => index.any_near(at, params.seat_tolerance, |other| {
                        mating(kind, other.kind).is_some()
                            && sizes_fit(kind, socket.depth, other.kind, other.depth)
                            && axes_meet(socket, *axis, other, params.axis_tolerance)
                    }),
                }
            })
            .count();
        let along: usize = self
            .bars
            .iter()
            .map(|bar| {
                let bar = bar.moved(translation);
                let (a, b) = bar.ends();
                index
                    .near((a + b) * 0.5, a.distance(b) * 0.5 + params.seat_tolerance + BAR_LINE)
                    .iter()
                    .filter(|(_, other)| takes_a_bar(other.kind) && bar.holds(other.pos, other.axis, params))
                    .count()
            })
            .sum();
        let lines = technic::seated(self.lines, self.sphere, translation, self.model_lines, params.axis_tolerance);
        points + along + lines
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use litor_model::PartInstanceId;

    const STUD_SPACING: f32 = 20.0;

    fn stud_row(owner: u64, count: usize, y: f32) -> Vec<Socket> {
        (0..count)
            .map(|i| {
                Socket::new(
                    PartInstanceId(owner),
                    ConnectorKind::Stud,
                    Vec3::new(i as f32 * STUD_SPACING, y, 0.0),
                    Vec3::Y,
                )
            })
            .collect()
    }

    /// A plate with `count` tubes underneath, facing down.
    fn tube_row(count: usize) -> Vec<LocalSocket> {
        (0..count)
            .map(|i| LocalSocket {
                kind: ConnectorKind::StudTube,
                pos: Vec3::new(i as f32 * STUD_SPACING, 0.0, 0.0),
                axis: Vec3::NEG_Y,
                depth: 0.0,
                middle: 0.0,
            })
            .collect()
    }

    fn index_of(sockets: Vec<Socket>) -> Index {
        let mut index = Index::new();
        for s in sockets {
            index.insert(s);
        }
        index
    }

    #[test]
    fn a_plate_seats_on_every_stud_it_covers() {
        let index = index_of(stud_row(1, 4, 0.0));
        let snap = solve(&tube_row(2), &index, Vec3::ZERO, Params::default()).expect("a snap");
        assert_eq!(snap.joints, 2, "both tubes should find a stud");
        assert_eq!(snap.freedom, Freedom::Fixed);
        assert_eq!(snap.grip, Grip::Clutch);
        assert_eq!(snap.orientation.up(), glam::IVec3::Y);
    }

    #[test]
    fn more_studs_engaged_beats_the_stud_nearest_the_cursor() {
        // Two rows: a lone stud right under the cursor, and a pair one stud
        // over. The pair is what a builder means.
        let mut sockets = stud_row(1, 1, 0.0);
        sockets.extend(
            stud_row(2, 2, 0.0)
                .into_iter()
                .map(|mut s| {
                    s.pos.x += STUD_SPACING * 3.0;
                    s
                })
                .collect::<Vec<_>>(),
        );
        let index = index_of(sockets);
        let snap = solve(&tube_row(2), &index, Vec3::ZERO, Params::default()).expect("a snap");
        assert_eq!(snap.joints, 2, "the pair wins even though it is further away");
    }

    #[test]
    fn a_tube_does_not_seat_on_a_stud_that_faces_away() {
        // Studs pointing down, tubes pointing down: they face the same way and
        // cannot meet, however close they are.
        let sockets: Vec<Socket> = stud_row(1, 2, 0.0)
            .into_iter()
            .map(|mut s| {
                s.axis = Vec3::NEG_Y;
                s
            })
            .collect();
        let index = index_of(sockets);
        let fixed = Params { allow: Allowed::Only(Orientation::IDENTITY), ..Params::default() };
        assert!(solve(&tube_row(2), &index, Vec3::ZERO, fixed).is_none());

        // Left free, though, the engine simply turns the part over — which is
        // what a builder does with an upside-down plate, so it is not a bug.
        let free = solve(&tube_row(2), &index, Vec3::ZERO, Params::default()).expect("a snap");
        assert_eq!(free.orientation.up(), glam::IVec3::NEG_Y);
    }

    #[test]
    fn an_upright_search_never_turns_a_part_over() {
        // The editor's own default: the builder chose a rotation, and snapping
        // must not quietly overrule it.
        let index = index_of(stud_row(1, 4, 0.0));
        let upright = Params { allow: Allowed::Upright, ..Params::default() };
        for snap in candidates(&tube_row(2), &index, Vec3::ZERO, upright) {
            assert_eq!(snap.orientation.up(), glam::IVec3::Y);
        }
    }

    #[test]
    fn a_sideways_hole_turns_the_part_to_meet_it() {
        // A beam's pin hole facing +X. The pin points up in its own part, so
        // the only way in is to rotate the part a quarter turn.
        let mut index = Index::new();
        index.insert(Socket::new(
            PartInstanceId(1),
            ConnectorKind::PinHole,
            Vec3::new(40.0, 10.0, 0.0),
            Vec3::X,
        ));
        let pin = [LocalSocket { kind: ConnectorKind::Pin, pos: Vec3::ZERO, axis: Vec3::Y, depth: 0.0, middle: 0.0 }];

        let snap = solve(&pin, &index, Vec3::new(40.0, 10.0, 0.0), Params::default())
            .expect("a pin goes into a hole");
        assert_eq!(snap.freedom, Freedom::Rotate, "a pin turns in its hole");
        // The part's own up axis now points along the hole.
        let turned = snap.orientation.apply_f32(Vec3::Y);
        assert!(turned.dot(Vec3::X).abs() > 0.99, "the pin should now lie along X, got {turned}");
        // Its collar — where the pin starts — flush on a face of the beam, a
        // beam's thickness either side of the hole's centre, and the pin
        // running into the hole from there.
        let collar = snap.translation;
        assert!((collar - Vec3::new(40.0, 10.0, 0.0)).abs().distance(Vec3::new(10.0, 0.0, 0.0)) < 0.01, "{collar}");
        assert!(turned.dot(Vec3::new(40.0, 10.0, 0.0) - collar) > 0.0, "into the hole");
    }

    #[test]
    fn a_pin_aimed_from_one_side_goes_in_at_that_side() {
        let mut index = Index::new();
        index.insert(Socket::new(PartInstanceId(1), ConnectorKind::PinHole, Vec3::new(0.0, 10.0, 0.0), Vec3::Y).with_hole(20.0, 0.0));
        // A pin with its collar at its middle, as 2780 is: two halves.
        let pin = [
            one(ConnectorKind::Pin, Vec3::new(0.0, 8.0, 0.0), Vec3::X),
            one(ConnectorKind::Pin, Vec3::new(0.0, 8.0, 0.0), Vec3::NEG_X),
        ];
        for (eye, face) in [(Vec3::new(30.0, 200.0, 50.0), 20.0), (Vec3::new(30.0, -200.0, 50.0), 0.0)] {
            let cursor = Vec3::new(0.0, face, 0.0);
            let params = Params { sight: Some((eye, cursor - eye)), centre: Some(Vec3::new(0.0, 8.0, 0.0)), ..Params::default() };
            let snap = solve(&pin, &index, cursor, params).expect("a pin goes into a hole");
            let collar = snap.orientation.apply_f32(pin[0].pos) + snap.translation;
            assert!(collar.distance(cursor) < 0.01, "collar flush on the face aimed at, y {face}: {collar}");
        }
    }

    #[test]
    fn a_beam_over_a_standing_pin_sits_on_its_collar_and_over_two_takes_both() {
        // Two pins standing up out of a beam, collars at y 20, a beam's
        // thickness apart times two.
        let mut index = Index::new();
        for z in [-20.0, 20.0] {
            index.insert(Socket::new(PartInstanceId(1), ConnectorKind::Pin, Vec3::new(0.0, 20.0, z), Vec3::Y));
            index.insert(Socket::new(PartInstanceId(1), ConnectorKind::Pin, Vec3::new(0.0, 20.0, z), Vec3::NEG_Y));
            index.insert(Socket::new(PartInstanceId(2), ConnectorKind::PinHole, Vec3::new(0.0, 10.0, z), Vec3::Y).with_hole(20.0, 0.0));
        }
        // A five-hole beam, flat.
        let beam: Vec<LocalSocket> = (-2..=2)
            .map(|i| LocalSocket { kind: ConnectorKind::PinHole, pos: Vec3::new(0.0, 10.0, i as f32 * 20.0), axis: Vec3::Y, depth: 20.0, middle: 0.0 })
            .collect();
        let held = Params { allow: Allowed::Only(Orientation::IDENTITY), centre: Some(Vec3::new(0.0, 10.0, 0.0)), ..Params::default() };
        let snap = solve(&beam, &index, Vec3::new(0.0, 40.0, 20.0), held).expect("over the pins");
        assert_eq!(snap.joints, 2, "both pins through it");
        assert!((snap.translation.y - 20.0).abs() < 1e-4, "on the collars, not sunk to them: {snap:?}");
        assert!((snap.translation.z - 20.0).abs() < 1e-4, "its middle under the pointer: {snap:?}");
    }

    #[test]
    fn an_axle_fills_the_hole_from_the_builders_side_and_slides_in_half_studs() {
        let mut index = Index::new();
        index.insert(Socket::new(PartInstanceId(1), ConnectorKind::AxleHole, Vec3::new(0.0, 10.0, 0.0), Vec3::Y).with_hole(20.0, 0.0));
        let axle = [one(ConnectorKind::Axle, Vec3::new(-40.0, 6.0, 0.0), Vec3::NEG_X), one(ConnectorKind::Axle, Vec3::new(40.0, 6.0, 0.0), Vec3::X)];
        let eye = Vec3::new(40.0, 200.0, 80.0);
        let cursor = Vec3::new(0.0, 20.0, 0.0);
        let ends = |snap: &Snap| {
            let mut ys: Vec<f32> = axle.iter().map(|s| (snap.orientation.apply_f32(s.pos) + snap.translation).y).collect();
            ys.sort_by(f32::total_cmp);
            ys
        };
        let params = Params { sight: Some((eye, cursor - eye)), ..Params::default() };
        let snap = solve(&axle, &index, cursor, params).expect("in");
        assert_eq!(ends(&snap), vec![0.0, 80.0], "its far end flush with the far face");
        assert_eq!(snap.slide_axis, Some(Vec3::Y), "it slides out towards the builder");
        let slid = solve(&axle, &index, cursor, Params { slide: 1, ..params }).expect("in");
        assert_eq!(ends(&slid), vec![10.0, 90.0]);
        // Not off the end: the hole's middle stays on the axle.
        let far = solve(&axle, &index, cursor, Params { slide: 20, ..params }).expect("in");
        assert_eq!(ends(&far), vec![10.0, 90.0]);
        let deep = solve(&axle, &index, cursor, Params { slide: -20, ..params }).expect("in");
        assert_eq!(ends(&deep), vec![-70.0, 10.0]);
    }

    #[test]
    fn a_hole_goes_onto_an_axle_where_the_pointer_is_along_it_on_the_half_stud_lattice() {
        // An axle standing from y 0 to 80.
        let mut index = Index::new();
        index.insert(Socket::new(PartInstanceId(1), ConnectorKind::Axle, Vec3::new(0.0, 0.0, 0.0), Vec3::NEG_Y));
        index.insert(Socket::new(PartInstanceId(1), ConnectorKind::Axle, Vec3::new(0.0, 80.0, 0.0), Vec3::Y));
        let bush = [LocalSocket { kind: ConnectorKind::AxleHole, pos: Vec3::new(0.0, 9.0, 0.0), axis: Vec3::Z, depth: 20.0, middle: 0.0 }];
        let eye = Vec3::new(200.0, 57.0, 60.0);
        let cursor = Vec3::new(4.0, 57.0, 1.0);
        let params = Params { sight: Some((eye, Vec3::new(0.0, 57.0, 0.0) - eye)), ..Params::default() };
        let snap = solve(&bush, &index, cursor, params).expect("onto the axle");
        let centre = snap.orientation.apply_f32(bush[0].pos) + snap.translation;
        assert!(centre.distance(Vec3::new(0.0, 60.0, 0.0)) < 1e-3, "on the lattice nearest 57: {centre}");
        assert_eq!(snap.slide_axis.map(|a| a.y.abs()), Some(1.0));
        // At the top it stops with its face flush on the tip.
        let top = solve(&bush, &index, Vec3::new(4.0, 95.0, 1.0), Params { sight: None, ..params }).expect("onto the axle");
        let centre = top.orientation.apply_f32(bush[0].pos) + top.translation;
        assert!(centre.distance(Vec3::new(0.0, 70.0, 0.0)) < 1e-3, "{centre}");
    }

    #[test]
    fn an_axle_slides_where_a_stud_is_fixed() {
        let mut index = Index::new();
        index.insert(Socket::new(
            PartInstanceId(1),
            ConnectorKind::AxleHole,
            Vec3::ZERO,
            Vec3::Y,
        ));
        let axle = [LocalSocket { kind: ConnectorKind::Axle, pos: Vec3::ZERO, axis: Vec3::NEG_Y, depth: 0.0, middle: 0.0 }];
        let snap = solve(&axle, &index, Vec3::ZERO, Params::default()).expect("a snap");
        assert!(snap.freedom.slides(), "axle glide");
        assert!(!snap.freedom.rotates(), "the cross-section stops it turning");
    }

    #[test]
    fn nothing_in_reach_means_no_snap() {
        let index = index_of(stud_row(1, 4, 0.0));
        let far = Vec3::new(10_000.0, 0.0, 0.0);
        assert!(solve(&tube_row(2), &index, far, Params::default()).is_none());
    }

    #[test]
    fn the_same_question_gets_the_same_answer() {
        let index = index_of(stud_row(1, 6, 0.0));
        let first = candidates(&tube_row(2), &index, Vec3::ZERO, Params::default());
        let again = candidates(&tube_row(2), &index, Vec3::ZERO, Params::default());
        assert_eq!(first.len(), again.len());
        assert_eq!(first.first(), again.first(), "the proposal must not wander");
    }

    #[test]
    fn orientation_correction_offers_the_four_rolls() {
        let turns = orientations_aligning(Vec3::Y, Vec3::X);
        assert_eq!(turns.len(), 4, "four ways to point up at +X, differing by roll");
        for o in turns {
            assert!((o.apply_f32(Vec3::Y) - Vec3::X).length() < 1e-6);
        }
        // And turning something onto itself includes doing nothing.
        assert!(orientations_aligning(Vec3::Y, Vec3::Y).contains(&Orientation::IDENTITY));
    }

    /// A bar along X from `from` to `to`, as a part declares one: its ends.
    fn bar_along_x(owner: u64, y: f32, from: f32, to: f32) -> Vec<Socket> {
        [from, to]
            .into_iter()
            .map(|x| Socket::new(PartInstanceId(owner), ConnectorKind::Bar, Vec3::new(x, y, 0.0), Vec3::X))
            .collect()
    }

    fn one(kind: ConnectorKind, pos: Vec3, axis: Vec3) -> LocalSocket {
        LocalSocket { kind, pos, axis, depth: 0.0, middle: 0.0 }
    }

    #[test]
    fn a_clip_goes_on_a_bar_where_the_cursor_is_along_it() {
        // A long bar, its ends out of the search's reach of a cursor on its
        // middle — a bar is found whole or not at all.
        let index = index_of(bar_along_x(1, 10.0, -90.0, 90.0));
        let clip = [one(ConnectorKind::Clip, Vec3::new(0.0, 6.0, 0.0), Vec3::X)];
        let cursor = Vec3::new(31.0, 13.0, 2.0);
        let snap = solve(&clip, &index, cursor, Params::default()).expect("a clip takes a bar");
        assert_eq!(snap.freedom, Freedom::SlideRotate, "it slides along the bar and turns about it");
        assert_eq!(snap.joints, 1);
        let seat = snap.orientation.apply_f32(clip[0].pos) + snap.translation;
        assert!(seat.distance(Vec3::new(31.0, 10.0, 0.0)) < 1e-3, "on the bar, under the cursor: {seat}");

        // Past the end of the bar it stops at the end.
        let off = solve(&clip, &index, Vec3::new(97.0, 12.0, 0.0), Params::default()).expect("still the bar");
        let seat = off.orientation.apply_f32(clip[0].pos) + off.translation;
        assert!(seat.distance(Vec3::new(90.0, 10.0, 0.0)) < 1e-3, "{seat}");
    }

    #[test]
    fn a_clip_across_the_bar_is_turned_to_lie_along_it_or_not_at_all() {
        let index = index_of(bar_along_x(1, 10.0, -40.0, 40.0));
        let clip = [one(ConnectorKind::Clip, Vec3::ZERO, Vec3::Z)];
        let cursor = Vec3::new(0.0, 12.0, 0.0);
        let held = Params { allow: Allowed::Only(Orientation::IDENTITY), ..Params::default() };
        assert!(solve(&clip, &index, cursor, held).is_none(), "a clip across a bar does not grip it");
        let free = solve(&clip, &index, cursor, Params::default()).expect("turned, it does");
        assert!(free.orientation.apply_f32(Vec3::Z).dot(Vec3::X).abs() > 0.99);
    }

    #[test]
    fn a_bar_goes_into_a_hole_by_an_end_and_into_a_clip_by_its_middle() {
        // A bar 3L standing up: its ends at 0 and 60.
        let bar = [
            one(ConnectorKind::Bar, Vec3::ZERO, Vec3::Y),
            one(ConnectorKind::Bar, Vec3::new(0.0, 60.0, 0.0), Vec3::Y),
        ];
        let at = Vec3::new(20.0, 8.0, 0.0);
        let mut index = Index::new();
        index.insert(Socket::new(PartInstanceId(1), ConnectorKind::BarHole, at, Vec3::Y));
        let upright = Params { allow: Allowed::Only(Orientation::IDENTITY), ..Params::default() };
        let found = candidates(&bar, &index, at, upright);
        let ends: Vec<f32> = found.iter().map(|s| s.translation.y).collect();
        assert_eq!(found.len(), 2, "either end goes in: {ends:?}");
        assert!(ends.contains(&8.0) && ends.contains(&-52.0), "{ends:?}");
        assert!(found.iter().all(|s| s.freedom == Freedom::SlideRotate && s.joints == 1));

        let mut index = Index::new();
        index.insert(Socket::new(PartInstanceId(1), ConnectorKind::Clip, at, Vec3::Y));
        let snap = solve(&bar, &index, at, upright).expect("a clip takes it");
        assert_eq!(snap.translation, at - Vec3::new(0.0, 30.0, 0.0), "by the middle");
    }

    #[test]
    fn a_ball_sits_in_its_socket_whichever_way_the_part_is_turned() {
        let at = Vec3::new(0.0, 40.0, 0.0);
        let mut index = Index::new();
        index.insert(Socket::new(PartInstanceId(1), ConnectorKind::Socket, at, Vec3::Y));
        let ball = [one(ConnectorKind::Ball, Vec3::new(21.0, 8.0, 0.0), Vec3::Y)];
        // Its axis is a placeholder, so no turn is needed or preferred.
        let turned = Orientation::ALL[5];
        let held = Params { allow: Allowed::Only(turned), ..Params::default() };
        let snap = solve(&ball, &index, at, held).expect("a ball goes in any way round");
        assert_eq!(snap.orientation, turned);
        assert_eq!(snap.freedom, Freedom::Rotate);
        assert!((turned.apply_f32(ball[0].pos) + snap.translation).distance(at) < 1e-3, "centre on centre");
    }

    #[test]
    fn a_ball_does_not_sit_in_a_socket_of_another_size() {
        let at = Vec3::new(0.0, 40.0, 0.0);
        let mut index = Index::new();
        index.insert(Socket::new(PartInstanceId(1), ConnectorKind::Socket, at, Vec3::Y).with_hole(12.81, 0.0));
        let ball = |size| [LocalSocket { depth: size, ..one(ConnectorKind::Ball, Vec3::new(21.0, 8.0, 0.0), Vec3::Y) }];
        let held = Params { allow: Allowed::Only(Orientation::IDENTITY), ..Params::default() };
        assert!(solve(&ball(8.0), &index, at, held).is_none(), "a towball is not a Technic ball");
        assert!(solve(&ball(12.81), &index, at, held).is_some(), "its own size goes in");
        assert!(solve(&ball(0.0), &index, at, held).is_some(), "a size nobody measured is let in");
    }

    #[test]
    fn a_hinge_finger_meets_the_fork_on_one_line() {
        let at = Vec3::new(22.0, 6.0, 0.0);
        let mut index = Index::new();
        index.insert(Socket::new(PartInstanceId(1), ConnectorKind::HingeFork, at, Vec3::Z));
        let finger = [one(ConnectorKind::HingeFinger, Vec3::new(22.0, 6.0, 0.0), Vec3::Z)];
        let found = candidates(&finger, &index, at, Params::default());
        assert!(!found.is_empty());
        for snap in &found {
            assert_eq!(snap.freedom, Freedom::Rotate);
            assert!(snap.orientation.apply_f32(Vec3::Z).dot(Vec3::Z).abs() > 0.99, "the two lines are one");
        }
        // Every roll about the hinge line is the same joint, scored the same;
        // which of them runs into nothing is for the placer to say.
        assert!(found.iter().all(|s| (s.score - found[0].score).abs() < 1e-4));
    }

    #[test]
    fn a_joint_read_off_a_shape_is_only_offered_where_the_cursor_points() {
        let index = index_of(bar_along_x(1, 10.0, -40.0, 40.0));
        let clip = [one(ConnectorKind::Clip, Vec3::ZERO, Vec3::X)];
        let near = Vec3::new(0.0, 10.0 + AIM_LDU - 1.0, 0.0);
        let far = Vec3::new(0.0, 10.0 + AIM_LDU + 1.0, 0.0);
        assert!(solve(&clip, &index, near, Params::default()).is_some());
        assert!(solve(&clip, &index, far, Params::default()).is_none(), "in reach, but not pointed at");
    }

    #[test]
    fn a_stud_under_the_cursor_wins_over_a_clip_on_a_bar_beside_it() {
        // A head: a tube underneath and, on top, a hollow stud drawn the way
        // a clip is — the false clip the shapes read. A stud's width beside
        // a row of studs stands a bar it could slide down on.
        let mut sockets = stud_row(1, 3, 0.0);
        sockets.extend(
            [0.0, 60.0].map(|y| Socket::new(PartInstanceId(2), ConnectorKind::Bar, Vec3::new(0.0, y, 20.0), Vec3::Y)),
        );
        let index = index_of(sockets);
        let head = [
            one(ConnectorKind::StudTube, Vec3::ZERO, Vec3::NEG_Y),
            one(ConnectorKind::Clip, Vec3::new(0.0, 24.0, 0.0), Vec3::Y),
        ];
        let held = Params { allow: Allowed::Only(Orientation::IDENTITY), ..Params::default() };
        // Pointing beside the first stud, towards the bar: within reach of
        // both, nearer the stud.
        let cursor = Vec3::new(0.0, 2.0, 6.0);
        assert!(20.0 - cursor.z < AIM_LDU, "the bar is in reach too");
        let snap = solve(&head, &index, cursor, held).expect("a snap");
        assert_eq!(snap.grip, Grip::Clutch, "the stud, not the bar");
        assert_eq!(snap.translation, Vec3::ZERO);
        // Pointed at the bar itself, the bar is what is meant.
        let snap = solve(&head, &index, Vec3::new(0.0, 40.0, 16.0), held).expect("a snap");
        assert_eq!(snap.freedom, Freedom::SlideRotate, "{snap:?}");
    }

    #[test]
    fn a_bar_under_the_top_of_a_box_is_aimed_at_along_the_pointer_s_line() {
        // A handle at a plate's end, under the top of the plate's box: the
        // pointer's line meets the box 17 LDU short of the handle, and goes
        // on through it.
        let index = index_of(
            [-4.0, 4.0].map(|z| Socket::new(PartInstanceId(1), ConnectorKind::Bar, Vec3::new(22.0, 6.0, z), Vec3::Z)).to_vec(),
        );
        let clip = [one(ConnectorKind::Clip, Vec3::new(0.0, 14.0, 0.0), Vec3::Z)];
        let eye = Vec3::new(-42.0, 38.0, 34.0);
        let through = Vec3::new(22.0, 6.0, 1.0);
        let cursor = Vec3::new(8.3, 16.0, 7.3);
        let held = Params { allow: Allowed::Only(Orientation::IDENTITY), ..Params::default() };
        assert!(solve(&clip, &index, cursor, held).is_none(), "the cursor alone is too far off");
        let sighted = Params { sight: Some((eye, through - eye)), ..held };
        let snap = solve(&clip, &index, cursor, sighted).expect("along the line, the handle is pointed at");
        let seat = clip[0].pos + snap.translation;
        assert!(seat.distance(Vec3::new(22.0, 6.0, 1.0)) < 0.1, "where the line passes the handle: {seat}");
    }

    #[test]
    fn a_bar_counts_every_clip_it_passes_through() {
        // Two clips a stud apart on one line, and a bar long enough for both.
        let mut index = Index::new();
        for x in [0.0, 20.0] {
            index.insert(Socket::new(PartInstanceId(1), ConnectorKind::Clip, Vec3::new(x, 10.0, 0.0), Vec3::X));
        }
        let bar = [
            one(ConnectorKind::Bar, Vec3::new(-20.0, 0.0, 0.0), Vec3::X),
            one(ConnectorKind::Bar, Vec3::new(40.0, 0.0, 0.0), Vec3::X),
        ];
        let held = Params { allow: Allowed::Only(Orientation::IDENTITY), ..Params::default() };
        let snap = solve(&bar, &index, Vec3::new(10.0, 10.0, 0.0), held).expect("a snap");
        assert_eq!(snap.joints, 2, "both clips grip it");
    }

    /// A gear's hub: the cross in the middle, four round holes 12 LDU from
    /// it, all along Z.
    fn hub() -> Index {
        let mut sockets = vec![Socket::new(PartInstanceId(1), ConnectorKind::AxleHole, Vec3::ZERO, Vec3::Z).with_hole(16.0, 0.0)];
        for (x, y) in [(12.0, 0.0), (-12.0, 0.0), (0.0, 12.0), (0.0, -12.0)] {
            sockets.push(Socket::new(PartInstanceId(1), ConnectorKind::PinHole, Vec3::new(x, y, 0.0), Vec3::Z).with_hole(16.0, 0.0));
        }
        index_of(sockets)
    }

    /// Aimed from a slant at `at`: the cursor where the line meets the hub's
    /// box, which is its front face.
    fn aimed_at(at: Vec3) -> Params {
        let eye = Vec3::new(70.0, 90.0, -220.0);
        Params { sight: Some((eye, at - eye)), centre: Some(Vec3::ZERO), ..Params::default() }
    }

    #[test]
    fn an_axle_aimed_at_a_hubs_cross_goes_in_the_cross_not_the_round_hole_beside_it() {
        let index = hub();
        // An axle pin: a pin at one end of the line, an axle at the other.
        let axle_pin = [
            one(ConnectorKind::Pin, Vec3::new(0.0, 0.0, -20.0), Vec3::NEG_Z),
            one(ConnectorKind::Axle, Vec3::new(0.0, 0.0, 20.0), Vec3::Z),
        ];
        let plain = [one(ConnectorKind::Axle, Vec3::new(0.0, 0.0, -40.0), Vec3::NEG_Z), one(ConnectorKind::Axle, Vec3::new(0.0, 0.0, 40.0), Vec3::Z)];
        let mouth = Vec3::new(0.0, 0.0, -8.0);
        for part in [&axle_pin[..], &plain[..]] {
            let cursor = mouth + Vec3::new(0.2, 0.3, -2.0);
            let snaps = candidates(part, &index, cursor, aimed_at(mouth));
            let best = snaps.first().expect("a seat");
            assert_eq!(best.kinds, (ConnectorKind::Axle, ConnectorKind::AxleHole), "{best:?}");
        }
    }

    #[test]
    fn a_pin_or_an_axle_aimed_at_a_round_hole_goes_in_it() {
        let index = hub();
        let axle_pin = [
            one(ConnectorKind::Pin, Vec3::new(0.0, 0.0, -20.0), Vec3::NEG_Z),
            one(ConnectorKind::Axle, Vec3::new(0.0, 0.0, 20.0), Vec3::Z),
        ];
        let mouth = Vec3::new(12.0, 0.0, -8.0);
        let cursor = mouth + Vec3::new(0.2, 0.3, -2.0);
        let best = candidates(&axle_pin, &index, cursor, aimed_at(mouth)).into_iter().next().expect("a seat");
        assert_eq!(best.kinds.1, ConnectorKind::PinHole, "{best:?}");
        // An axle alone goes through the round hole too: that pairing is
        // real, and is not taken away.
        let axle = [one(ConnectorKind::Axle, Vec3::new(0.0, 0.0, -40.0), Vec3::NEG_Z), one(ConnectorKind::Axle, Vec3::new(0.0, 0.0, 40.0), Vec3::Z)];
        let best = candidates(&axle, &index, cursor, aimed_at(mouth)).into_iter().next().expect("a seat");
        assert_eq!(best.kinds, (ConnectorKind::Axle, ConnectorKind::PinHole), "{best:?}");
    }
}
