//! The model's connectors, kept in world space for the snap engine.
//!
//! [`litor_snap`] answers "what can this part join onto", and to answer it it
//! needs every connector already in the model, positioned. This keeps that
//! index in step with the model the same way [`crate::Occupancy`] keeps the
//! collision index in step: one place, updated on every edit.

use std::collections::HashSet;

use litor_ldraw::ConnectorKind;
use litor_model::{Model, PartId, PartInstance, PartInstanceId};
use litor_snap::engine::LocalSocket;
use litor_snap::mating::Freedom;
use litor_snap::{Index, Socket};

/// What the index needs from the catalog.
pub trait PartConnectors {
    /// A part's connectors in part space.
    fn connectors(&self, part: PartId) -> Vec<LocalSocket>;
}

impl PartConnectors for litor_parts::Catalog {
    fn connectors(&self, part: PartId) -> Vec<LocalSocket> {
        litor_parts::Catalog::connectors(self, part)
            .iter()
            .copied()
            .map(LocalSocket::from)
            .collect()
    }
}

/// The connectors of one placed part, in world LDU.
pub fn world_sockets(inst: &PartInstance, local: &[LocalSocket]) -> Vec<Socket> {
    // Through the part's transform, whether that came from the grid or from
    // an imported model: a connector on a part turned 15° is still a
    // connector, and the engine only ever sees world space.
    let t = inst.transform();
    local
        .iter()
        .map(|s| {
            Socket::new(inst.id, s.kind, t.transform_point(s.pos), t.transform_vector(s.axis)).with_hole(s.depth, s.middle)
        })
        .collect()
}

/// Build the whole index from scratch.
pub fn index_of(model: &Model, parts: &impl PartConnectors) -> Index {
    let mut index = Index::new();
    for inst in model.iter() {
        for socket in world_sockets(inst, &parts.connectors(inst.part)) {
            index.insert(socket);
        }
    }
    index
}

/// Add one part's connectors.
pub fn insert(index: &mut Index, inst: &PartInstance, parts: &impl PartConnectors) {
    for socket in world_sockets(inst, &parts.connectors(inst.part)) {
        index.insert(socket);
    }
}

/// Drop one part's connectors.
pub fn remove(index: &mut Index, id: PartInstanceId) {
    index.remove_owner(id);
}

/// Two connectors that could be one join, and what was decided about them.
///
/// **Near is not mated.** A candidate is only two compatible connectors close
/// together; it becomes a connection when it passes every check below, and a
/// candidate that fails is kept with the reason rather than thrown away, so a
/// wrong answer can be traced to the rule that gave it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mate {
    /// The protruding half: the stud, the pin, the axle.
    pub male: (PartInstanceId, ConnectorKind),
    /// The receiving half.
    pub female: (PartInstanceId, ConnectorKind),
    pub freedom: Freedom,
    /// World LDU, between the two connectors — or, for a pin or an axle,
    /// how far the hole is off its line.
    pub distance: f32,
    /// For a pin or an axle: how far past the stretch its connectors mark the
    /// hole lies, 0 when inside it.
    pub along: f32,
    /// How well the two axes agree, 0 to 1. For a stud in a tube the axes
    /// point at each other; for a hole the axis is a line, so either sign.
    pub alignment: f32,
    /// Midway between the two connectors.
    pub pos: glam::Vec3,
    /// Where the male connector itself is.
    pub male_pos: glam::Vec3,
    pub axis: glam::Vec3,
    pub verdict: Verdict,
}

/// What became of a candidate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Confirmed,
    /// The two lie side by side, or cross: close, but not one inside the other.
    Misaligned,
    /// One of the two connectors was already taken by a better candidate. A
    /// stud goes into one tube.
    Occupied,
}

/// How closely two axes must agree to be one join: about 11°.
///
/// Measured before it was chosen: every stud-in-tube pair within reach in the
/// shipped sample, 4,048 of them, agrees to within rounding (−1.000). The rule
/// costs nothing there and exists for the dense places — a torso studded on
/// four faces — where a connector on one face sits next to a receiver on
/// another.
pub const MIN_ALIGNMENT: f32 = 0.98;

/// Every candidate join in the index, each with its verdict.
///
/// Candidates are ranked **nearest and straightest first**, and each
/// connector is given to the first candidate that wants it. That is what
/// makes occupancy mean something: in a dense corner a tube has several studs
/// within reach, and exactly one of them is in it.
///
/// Sorted, so two runs give the same answer — and the same answer however the
/// index came to hold what it holds (see [`rank`]).
///
/// [`crate::inspect::Inspector`] keeps the same answer up to date edit by
/// edit; everything that decides a candidate lives in the helpers below, so
/// the two cannot drift apart.
pub fn mates(index: &Index) -> Vec<Mate> {
    let mut out: Vec<Candidate> = Vec::new();
    // How many receivers each male may take. A stud goes into one tube; a pin
    // rod into one hole per half; an axle through as many as it is long.
    let mut capacity: std::collections::HashMap<u32, usize> = std::collections::HashMap::new();

    // Studs, balls and hinge fingers: a point on a point.
    for (id, socket) in index.iter() {
        if !is_point(socket.kind) {
            continue;
        }
        for (other_id, other) in index.near(socket.pos, TOLERANCE_LDU) {
            if let Some(mate) = point_mate(socket, other) {
                out.push(Candidate { male: id, female: other_id, mate });
            }
        }
    }
    // Pins, axles and bars: a line through a hole, or a clip.
    for rod in rods(index.iter()) {
        capacity.insert(rod.first, rod.capacity());
        for (other_id, other) in rod.near(index) {
            if let Some(mate) = rod.mate(other) {
                out.push(Candidate { male: rod.first, female: other_id, mate });
            }
        }
    }

    out.sort_by(rank);
    assign(&mut out, |male| capacity.get(&male).copied().unwrap_or(1));
    out.into_iter().map(|c| c.mate).collect()
}

/// One candidate, with the connectors it would take: the male's key (the
/// stud, or the first connector of a rod) and the receiving connector.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Candidate {
    pub male: u32,
    pub female: u32,
    pub mate: Mate,
}

/// The order candidates are offered their connectors in: passing ones first,
/// then nearest, then least past the end of a rod, then straightest.
///
/// An exact tie — two parts in one place, on the lattice — is settled by the
/// parts' ids, and only then by the connectors'. A connector's id is the
/// order the index happened to receive it in, which depends on the edits
/// that built the model; a part's id does not, and within one part its
/// connectors are always numbered in the same order. So a model reached by
/// editing and the same model loaded from a file agree on every tie.
pub(crate) fn rank(a: &Candidate, b: &Candidate) -> std::cmp::Ordering {
    let (x, y) = (&a.mate, &b.mate);
    (x.verdict != Verdict::Confirmed)
        .cmp(&(y.verdict != Verdict::Confirmed))
        .then(x.distance.total_cmp(&y.distance))
        .then(x.along.abs().total_cmp(&y.along.abs()))
        .then(y.alignment.total_cmp(&x.alignment))
        .then((x.male.0, a.male, x.female.0, a.female).cmp(&(y.male.0, b.male, y.female.0, b.female)))
}

/// Give each connector to the first candidate that wants it, in the order
/// given, and turn the rest to [`Verdict::Occupied`].
pub(crate) fn assign(ranked: &mut [Candidate], capacity: impl Fn(u32) -> usize) {
    let mut used: std::collections::HashMap<u32, usize> = std::collections::HashMap::new();
    let mut females: HashSet<u32> = HashSet::new();
    for c in ranked {
        if c.mate.verdict != Verdict::Confirmed {
            continue;
        }
        let limit = capacity(c.male);
        let count = used.entry(c.male).or_default();
        if *count >= limit || females.contains(&c.female) {
            c.mate.verdict = Verdict::Occupied;
            continue;
        }
        *count += 1;
        females.insert(c.female);
    }
}

/// Whether a male connector of this kind meets its mate at a point, rather
/// than anywhere along a line.
pub(crate) fn is_point(kind: ConnectorKind) -> bool {
    matches!(kind, ConnectorKind::Stud | ConnectorKind::Ball | ConnectorKind::HingeFinger | ConnectorKind::TurntableTop)
}

/// Whether a connector of this kind is a bar or meets one along its length.
pub(crate) fn is_on_a_bar(kind: ConnectorKind) -> bool {
    matches!(kind, ConnectorKind::Bar | ConnectorKind::Clip | ConnectorKind::BarHole)
}

/// A point on a point: `socket` is the male half — a stud, a ball, a hinge's
/// single finger, a turntable's top — and `other` anything near it.
///
/// A stud meets its tube face to face. A ball sits in its socket centre on
/// centre, and has no direction to agree on. A hinge's finger sits between
/// the fork's two at the middle of the hinge line, and the two lines must be
/// one. A turntable's top sits on its base pivot on pivot, the two facing
/// each other as a stud and its tube do.
pub(crate) fn point_mate(socket: &Socket, other: &Socket) -> Option<Mate> {
    match socket.kind {
        ConnectorKind::Stud => stud_mate(socket, other),
        ConnectorKind::Ball | ConnectorKind::HingeFinger | ConnectorKind::TurntableTop => {
            if other.owner == socket.owner {
                return None;
            }
            let rule = litor_snap::mating::mating(socket.kind, other.kind)?;
            if !litor_snap::mating::sizes_fit(socket.kind, socket.depth, other.kind, other.depth) {
                return None;
            }
            let alignment = match socket.kind {
                ConnectorKind::Ball => 1.0,
                ConnectorKind::TurntableTop => -socket.axis.dot(other.axis),
                _ => socket.axis.dot(other.axis).abs(),
            };
            Some(Mate {
                male: (socket.owner, socket.kind),
                female: (other.owner, other.kind),
                freedom: rule.freedom,
                distance: socket.pos.distance(other.pos),
                along: 0.0,
                alignment,
                pos: (socket.pos + other.pos) * 0.5,
                male_pos: socket.pos,
                axis: socket.axis,
                verdict: if alignment >= MIN_ALIGNMENT { Verdict::Confirmed } else { Verdict::Misaligned },
            })
        }
        _ => None,
    }
}

/// A stud on a point: `socket` is the stud, `other` anything near it.
pub(crate) fn stud_mate(socket: &Socket, other: &Socket) -> Option<Mate> {
    if other.owner == socket.owner {
        return None;
    }
    let rule = litor_snap::mating::mating(socket.kind, other.kind)?;
    let alignment = -socket.axis.dot(other.axis);
    Some(Mate {
        male: (socket.owner, socket.kind),
        female: (other.owner, other.kind),
        freedom: rule.freedom,
        distance: socket.pos.distance(other.pos),
        along: 0.0,
        alignment,
        pos: (socket.pos + other.pos) * 0.5,
        male_pos: socket.pos,
        axis: socket.axis,
        verdict: if alignment >= MIN_ALIGNMENT { Verdict::Confirmed } else { Verdict::Misaligned },
    })
}

/// A pin or an axle: the stretch of line its part occupies.
///
/// Measured on the shipped sample: every pin and axle within reach of a hole
/// of its kind sat **exactly** on that hole's axis — 0.00 LDU off it — and
/// between 1 and 30 LDU along it. A pin is recorded at the middle of its half
/// and an axle at its tip, and a hole is recorded at its centre, so "within
/// 2 LDU" could never be true of the joins that matter; the two halves of the
/// model were held together by pins and nothing saw it.
///
/// So a hole mates with a rod when it lies on that line and inside that
/// stretch.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Rod {
    /// The id of its first connector, which stands for the rod.
    pub first: u32,
    pub owner: PartInstanceId,
    pub kind: ConnectorKind,
    pub axis: glam::Vec3,
    pub origin: glam::Vec3,
    /// Along `axis` from `origin`.
    pub lo: f32,
    pub hi: f32,
    /// Where it really runs, along `axis` from `origin`: a pin's halves
    /// are recorded at their collars and run a stud and a half's length
    /// out of them, so a pin of two halves is longer than the stretch
    /// between its two records. The same as `lo`..`hi` for anything else.
    pub ext_lo: f32,
    pub ext_hi: f32,
    pub ends: usize,
}

/// The rods among some connectors, in the order they are met.
///
/// A rod never spans two parts, so the rods of a whole index are the rods of
/// each part's connectors taken on their own.
pub(crate) fn rods<'a>(sockets: impl Iterator<Item = (u32, &'a Socket)>) -> Vec<Rod> {
    let mut rods: Vec<Rod> = Vec::new();
    for (id, socket) in sockets {
        if !matches!(socket.kind, ConnectorKind::Pin | ConnectorKind::Axle | ConnectorKind::Bar) {
            continue;
        }
        let found = rods.iter_mut().find(|r| {
            if r.owner != socket.owner || r.kind != socket.kind || r.axis.dot(socket.axis).abs() < MIN_ALIGNMENT {
                return false;
            }
            let d = socket.pos - r.origin;
            (d - r.axis * d.dot(r.axis)).length() <= LINE_LDU
        });
        match found {
            Some(rod) => {
                let t = (socket.pos - rod.origin).dot(rod.axis);
                rod.lo = rod.lo.min(t);
                rod.hi = rod.hi.max(t);
                let (a, b) = half_of(socket, rod.axis, t);
                rod.ext_lo = rod.ext_lo.min(a);
                rod.ext_hi = rod.ext_hi.max(b);
                rod.ends += 1;
            }
            None => {
                let (ext_lo, ext_hi) = half_of(socket, socket.axis, 0.0);
                rods.push(Rod {
                    first: id,
                    owner: socket.owner,
                    kind: socket.kind,
                    axis: socket.axis,
                    origin: socket.pos,
                    lo: 0.0,
                    hi: 0.0,
                    ext_lo,
                    ext_hi,
                    ends: 1,
                })
            }
        }
    }
    rods
}

/// Where a connector at `t` along its rod's `axis` runs: a pin's half out
/// of its collar a half's length the way the connector faces, anything
/// else the point it is at.
fn half_of(socket: &Socket, axis: glam::Vec3, t: f32) -> (f32, f32) {
    if socket.kind != ConnectorKind::Pin {
        return (t, t);
    }
    let out = if socket.axis.dot(axis) >= 0.0 { PIN_HALF_LDU } else { -PIN_HALF_LDU };
    (t.min(t + out), t.max(t + out))
}

impl Rod {
    /// How many holes it may go through: one per half of a pin, any number
    /// for an axle or a bar.
    pub fn capacity(&self) -> usize {
        if self.kind == ConnectorKind::Pin { self.ends } else { usize::MAX }
    }

    /// How far past its recorded points it reaches, along its axis. A pin is
    /// recorded mid-half, and a half is one stud long. An axle is recorded at
    /// its tips: between two of them is the axle; past a lone tip, the axle
    /// runs back into its part for a length this cannot know, so it is
    /// allowed two studs. A lone axle tip points out of the axle, so "back
    /// into its part" is the negative direction; with two tips the sign is
    /// moot.
    fn reach(&self) -> (f32, f32) {
        match (self.kind, self.ends) {
            (ConnectorKind::Pin, _) => (self.lo - PIN_HALF, self.hi + PIN_HALF),
            (_, 1) => (-2.0 * LATTICE_LDU, TOLERANCE_LDU),
            _ => (self.lo - TOLERANCE_LDU, self.hi + TOLERANCE_LDU),
        }
    }

    /// Whether a hole deeper than a beam has this pin in it: half a half
    /// of the pin at least within the hole's depth, however far the hole's
    /// middle is from the collar — a hole two beams deep, flush on a collar,
    /// has its middle at the half's tip, and was out of the reach of
    /// [`Rod::reach`] by it. Anything not a pin, and a hole as deep as a
    /// beam or less, is the old rule's alone.
    fn holds_deep(&self, other: &Socket) -> bool {
        if self.kind != ConnectorKind::Pin || other.depth <= litor_snap::technic::DEEP_HOLE {
            return false;
        }
        let middle = other.pos + other.axis * other.middle;
        let t = (middle - self.origin).dot(self.axis);
        let held = (self.ext_hi).min(t + other.depth * 0.5) - (self.ext_lo).max(t - other.depth * 0.5);
        held >= litor_snap::technic::DEEP_HELD - 0.01
    }

    /// Where its stretch starts and ends, and how far off the line between
    /// them a hole may lie and still be on it. For a pin, as far out as a
    /// deep hole's middle can be and still have the pin in it.
    pub fn span(&self) -> (glam::Vec3, glam::Vec3, f32) {
        let (lo, hi) = self.reach();
        let (lo, hi) = if self.kind == ConnectorKind::Pin { (lo.min(self.ext_lo - DEEP_REACH), hi.max(self.ext_hi + DEEP_REACH)) } else { (lo, hi) };
        (self.origin + self.axis * lo, self.origin + self.axis * hi, LINE_LDU)
    }

    /// Every connector that could be on its line, and some that are not.
    ///
    /// Anything on the stretch lies within half its length and `LINE_LDU` of
    /// its middle, so a sphere there holds all of them; [`Rod::mate`] says
    /// which really are. The extra LDU is for rounding: a hole on the very end
    /// of the stretch must not be lost to it. (This used to test the rod
    /// against every connector in the model — fine at two thousand parts, a
    /// quarter of the time an edit took at ten thousand.)
    pub fn near<'a>(&self, index: &'a Index) -> Vec<(u32, &'a Socket)> {
        let (a, b, line) = self.span();
        index.near((a + b) * 0.5, a.distance(b) * 0.5 + line + 1.0)
    }

    /// The move that puts `other` on its line, square to it, when `other`
    /// would mate with it there and lies within [`SEAT_REACH`] of it.
    pub fn onto_line(&self, other: &Socket) -> Option<glam::Vec3> {
        litor_snap::mating::mating(self.kind, other.kind)?;
        if other.kind.is_male() || self.axis.dot(other.axis).abs() < MIN_ALIGNMENT {
            return None;
        }
        let (lo, hi) = self.reach();
        let d = other.pos - self.origin;
        let t = d.dot(self.axis);
        let by = self.axis * t - d;
        (t >= lo && t <= hi && by.length() <= SEAT_REACH).then_some(by)
    }

    /// Whether `other` is a hole on its line, and the candidate if it is.
    pub fn mate(&self, other: &Socket) -> Option<Mate> {
        if other.owner == self.owner {
            return None;
        }
        let rule = litor_snap::mating::mating(self.kind, other.kind)?;
        if other.kind.is_male() {
            return None;
        }
        let (lo, hi) = self.reach();
        let alignment = self.axis.dot(other.axis).abs();
        let d = other.pos - self.origin;
        let t = d.dot(self.axis);
        let lateral = (d - self.axis * t).length();
        if lateral > LINE_LDU || ((t < lo || t > hi) && !self.holds_deep(other)) {
            return None;
        }
        Some(Mate {
            male: (self.owner, self.kind),
            female: (other.owner, other.kind),
            freedom: rule.freedom,
            distance: lateral,
            along: t.clamp(self.lo, self.hi) - t,
            alignment,
            pos: other.pos,
            male_pos: self.origin,
            axis: self.axis,
            verdict: if alignment >= MIN_ALIGNMENT { Verdict::Confirmed } else { Verdict::Misaligned },
        })
    }
}

/// Where a relation between two parts stands (PRD §13: nearby, candidate,
/// validated, confirmed or rejected).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum RelationState {
    /// At least one connector pair passed every check.
    Confirmed,
    /// Compatible connectors close together, every one of them turned down.
    Rejected,
}

/// How two confirmed-connected parts move against each other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelationKind {
    /// Held: studs, axles.
    Rigid,
    /// Joined only by things that turn.
    Articulated,
    /// Something turns, and something else holds — PRD §14: the rigid
    /// connection wins, and the pair does not move.
    Locked,
}

/// Every connector pair between two parts, added up.
///
/// Connectors make connections; parts are what a builder points at. A 2 x 4
/// brick on a plate is eight studs and one relation.
#[derive(Debug, Clone, PartialEq)]
pub struct Relation {
    pub parts: (PartInstanceId, PartInstanceId),
    pub state: RelationState,
    pub kind: RelationKind,
    /// Pairs that passed, by connector kind of the male half.
    pub confirmed: Vec<(ConnectorKind, usize)>,
    /// Pairs that lay side by side or crossed.
    pub misaligned: usize,
    /// Pairs whose connector was already taken.
    pub occupied: usize,
}

impl Relation {
    pub fn confirmed_count(&self) -> usize {
        self.confirmed.iter().map(|(_, n)| n).sum()
    }

    /// Joined by studs and nothing else: what can be pulled straight apart.
    /// See [`crate::Workspace::disconnect_move`].
    pub fn studs_only(&self) -> bool {
        !self.confirmed.is_empty() && self.confirmed.iter().all(|(kind, _)| *kind == ConnectorKind::Stud)
    }

    /// One line on why the two parts are, or are not, connected.
    pub fn explain(&self) -> String {
        let mut parts: Vec<String> = self
            .confirmed
            .iter()
            .map(|(kind, n)| format!("{n} {}", kind.label().to_lowercase()))
            .collect();
        if parts.is_empty() {
            parts.push("no connector seated".into());
        }
        let mut out = parts.join(", ");
        match (self.state, self.kind) {
            (RelationState::Rejected, _) => out.push_str(" — near, not connected"),
            (_, RelationKind::Locked) => out.push_str(" — turns, but held rigid"),
            (_, RelationKind::Articulated) => out.push_str(" — turns"),
            _ => {}
        }
        if self.misaligned > 0 {
            out.push_str(&format!("; {} misaligned", self.misaligned));
        }
        if self.occupied > 0 {
            out.push_str(&format!("; {} already taken", self.occupied));
        }
        out
    }
}

/// Every pair of parts with a connector candidate between them, aggregated.
/// Sorted by the pair, so two runs agree.
pub fn relations(mates: &[Mate]) -> Vec<Relation> {
    use std::collections::BTreeMap;
    #[derive(Default)]
    struct Tally {
        confirmed: BTreeMap<u8, (ConnectorKind, usize)>,
        fixed: bool,
        turns: bool,
        misaligned: usize,
        occupied: usize,
    }
    let mut by_pair: BTreeMap<(PartInstanceId, PartInstanceId), Tally> = BTreeMap::new();
    for m in mates {
        let (a, b) = (m.male.0, m.female.0);
        let key = if a < b { (a, b) } else { (b, a) };
        let t = by_pair.entry(key).or_default();
        match m.verdict {
            Verdict::Confirmed => {
                t.confirmed.entry(m.male.1 as u8).or_insert((m.male.1, 0)).1 += 1;
                if m.freedom.rotates() {
                    t.turns = true;
                } else {
                    t.fixed = true;
                }
            }
            Verdict::Misaligned => t.misaligned += 1,
            Verdict::Occupied => t.occupied += 1,
        }
    }
    by_pair
        .into_iter()
        .map(|(parts, t)| Relation {
            parts,
            state: if t.confirmed.is_empty() { RelationState::Rejected } else { RelationState::Confirmed },
            kind: match (t.fixed, t.turns) {
                (true, true) => RelationKind::Locked,
                (false, true) => RelationKind::Articulated,
                _ => RelationKind::Rigid,
            },
            confirmed: t.confirmed.into_values().collect(),
            misaligned: t.misaligned,
            occupied: t.occupied,
        })
        .collect()
}

/// How far off a hole's axis a pin or axle may be: rounding, not play.
const LINE_LDU: f32 = 1.0;
/// Half a Technic pin: one stud.
const PIN_HALF: f32 = 11.0;
/// A pin's half, collar to tip: one beam thick.
const PIN_HALF_LDU: f32 = litor_snap::technic::PIN_HALF;
/// How far past a pin's ends the middle of a deep hole with the pin in it
/// can be: a hole of the deepest read, 76 LDU, with a stud of the pin in
/// it, is 28 LDU out of the pin's end.
const DEEP_REACH: f32 = 30.0;
const LATTICE_LDU: f32 = 20.0;

/// Every confirmed join between one part's connectors — `sockets`, where it
/// is or where it would go — and the other parts in `index`, by the rules
/// [`mates`] judges with. Taken one candidate at a time, so a stud nearer
/// another tube is not turned away as [`Verdict::Occupied`]: this answers
/// "what would this part be joined to", not "which of two studs is in".
pub fn joins(index: &Index, sockets: &[Socket]) -> Vec<Mate> {
    let confirmed = |m: Option<Mate>| m.filter(|m| m.verdict == Verdict::Confirmed);
    let mut out = Vec::new();
    for socket in sockets {
        if is_point(socket.kind) {
            for (_, other) in index.near(socket.pos, TOLERANCE_LDU) {
                out.extend(confirmed(point_mate(socket, other)));
            }
        } else if !socket.kind.is_male() {
            // The female half of a point: a tube, a socket, a fork.
            for (_, other) in index.near(socket.pos, TOLERANCE_LDU) {
                if is_point(other.kind) {
                    out.extend(confirmed(point_mate(other, socket)));
                }
            }
            // Of a line: a hole or a clip, with another part's pin, axle or
            // bar through it, whose ends may be well away along it.
            let mut owners: Vec<PartInstanceId> = index
                .near_lines(socket.pos, litor_snap::engine::BAR_REACH)
                .into_iter()
                .filter(|(_, s)| matches!(s.kind, ConnectorKind::Pin | ConnectorKind::Axle | ConnectorKind::Bar))
                .map(|(_, s)| s.owner)
                .filter(|o| *o != socket.owner)
                .collect();
            owners.sort_unstable();
            owners.dedup();
            for owner in owners {
                for rod in rods(index.of_owner(owner)) {
                    out.extend(confirmed(rod.mate(socket)));
                }
            }
        }
    }
    for rod in rods(sockets.iter().enumerate().map(|(i, s)| (i as u32, s))) {
        for (_, other) in rod.near(index) {
            out.extend(confirmed(rod.mate(other)));
        }
    }
    out
}

/// Part pairs held together by a confirmed connection that does not turn.
///
/// Studs in tubes, and axles in axle holes: an axle slides, but it holds its
/// angle, and posing has no sliders — for a rig it is as rigid as a stud.
/// Sorted and deduplicated, so two runs give the same rig.
pub fn welded_pairs(index: &Index) -> Vec<(PartInstanceId, PartInstanceId)> {
    welded_pairs_of(&mates(index))
}

/// The same, from mates already worked out.
pub fn welded_pairs_of(mates: &[Mate]) -> Vec<(PartInstanceId, PartInstanceId)> {
    let mut out: Vec<(PartInstanceId, PartInstanceId)> = mates
        .iter()
        .filter(|m| m.verdict == Verdict::Confirmed && !m.freedom.rotates() && m.male.1.is_declared())
        .map(|m| {
            let (a, b) = (m.male.0, m.female.0);
            if a < b { (a, b) } else { (b, a) }
        })
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// Confirmed connections that turn: a pin in a hole, an axle through a beam.
///
/// The position and the axis are the connector's own, measured from the
/// part's geometry rather than inferred from a box.
///
/// **Declared connectors only**, here and in [`welded_pairs_of`]. A clip on
/// a bar, a ball in its socket and a click hinge are joints the rig finds
/// from the parts' names and shapes on its own terms ([`crate::rig`]); they
/// join the connection graph, BUILD seats parts by them and Rotate turns a
/// part about them ([`crate::pivot`]), and the rig is told where they are
/// by [`joint_pairs_of`], which it uses to place the joints the names found
/// and to add the ones they did not.
///
/// A pair held about two lines by two pins is two turns, not one found
/// twice, and both are given.
pub fn turning_pairs(index: &Index) -> Vec<TurningPair> {
    turning_pairs_of(&mates(index))
}

/// The same, from mates already worked out.
pub fn turning_pairs_of(mates: &[Mate]) -> Vec<TurningPair> {
    let mut out: Vec<TurningPair> = mates
        .iter()
        .filter(|m| m.verdict == Verdict::Confirmed && m.freedom.rotates() && m.male.1.is_declared())
        .map(|m| TurningPair {
            // The male half is the one that moves, as everywhere else.
            held: m.female.0,
            moves: m.male.0,
            pivot: m.pos,
            axis: m.axis,
        })
        .collect();
    out.sort_by(|a, b| {
        (a.held, a.moves).cmp(&(b.held, b.moves)).then_with(|| {
            a.pivot.to_array().partial_cmp(&b.pivot.to_array()).unwrap_or(std::cmp::Ordering::Equal)
        })
    });
    // One turn found twice is one: a pin's two halves, an axle's two ends. But
    // two pins of one part in two holes of another turn about two lines, and
    // that is not one turn found twice — it is what holds the part still. The
    // rig locks two pieces held about two lines, and was never told of the
    // second one.
    let mut kept: Vec<TurningPair> = Vec::with_capacity(out.len());
    for p in out {
        let axis = p.axis.normalize_or_zero();
        let same_line = |q: &TurningPair| {
            let d = p.pivot - q.pivot;
            (q.held, q.moves) == (p.held, p.moves)
                && q.axis.normalize_or_zero().dot(axis).abs() >= MIN_ALIGNMENT
                && (d - axis * d.dot(axis)).length() <= LINE_LDU
        };
        if !kept.iter().any(same_line) {
            kept.push(p);
        }
    }
    kept
}

/// A part that is not connected to anything, with the move that would seat
/// it: the offset from one of its connectors to the mate it stopped short of.
#[derive(Debug, Clone, PartialEq)]
pub struct Seating {
    pub part: PartInstanceId,
    /// World LDU to move the part by.
    pub by: glam::Vec3,
    /// How many of its connectors agree on that move.
    pub agreeing: usize,
    /// The parts whose connectors it would meet, sorted.
    pub with: Vec<PartInstanceId>,
}

/// How far off a part may sit and still be seated by moving it.
pub const SEAT_REACH: f32 = 4.0;

/// Parts joined to nothing whose connectors stop just short of a mate, and
/// the move that would join them.
///
/// Studio lets a part be dropped near a connection without making it, and a
/// model carries a few of those: a bracket 0.8 LDU short of the studs it
/// was meant to sit on. Nothing connects to it, so the rig has to guess.
/// Rather than guess, offer to move it. Only a part in **no** confirmed
/// mating is offered — moving a connected part would break what holds it —
/// and only where every near mate it has agrees on the same move within a
/// quarter LDU, so a part between two different answers is left alone.
pub fn seatings(index: &Index) -> Vec<Seating> {
    seatings_except(index, &crate::decisions::Decisions::default())
}

/// The same, leaving out every pair the builder rejected: a part is not
/// offered a move towards a part it was told does not go with it.
pub fn seatings_except(index: &Index, decisions: &crate::decisions::Decisions) -> Vec<Seating> {
    use litor_snap::mating::mating;
    use std::collections::HashMap;

    let confirmed: HashSet<PartInstanceId> = mates(index)
        .iter()
        .filter(|m| m.verdict == Verdict::Confirmed)
        .flat_map(|m| [m.male.0, m.female.0])
        .collect();

    let mut moves: HashMap<PartInstanceId, Vec<(glam::Vec3, PartInstanceId)>> = HashMap::new();
    for (_, socket) in index.iter() {
        if confirmed.contains(&socket.owner) {
            continue;
        }
        // A bar is a line, and what takes it is met anywhere along it: below.
        if is_on_a_bar(socket.kind) {
            continue;
        }
        for (_, other) in index.near(socket.pos, SEAT_REACH) {
            if other.owner == socket.owner || mating(socket.kind, other.kind).is_none() {
                continue;
            }
            if decisions.is_rejected(socket.owner, other.owner) {
                continue;
            }
            // A ball has no direction to agree on.
            let alignment = if matches!(socket.kind, ConnectorKind::Ball | ConnectorKind::Socket) {
                1.0
            } else if socket.kind.axis_is_directional() && other.kind.axis_is_directional() {
                -socket.axis.dot(other.axis)
            } else {
                socket.axis.dot(other.axis).abs()
            };
            if alignment < MIN_ALIGNMENT {
                continue;
            }
            let by = other.pos - socket.pos;
            if by.length() <= TOLERANCE_LDU {
                continue; // already close enough to count as mated
            }
            moves.entry(socket.owner).or_default().push((by, other.owner));
        }
    }
    // A clip or a hole just off a bar's line is moved onto it, square to it:
    // where along the bar it sits was the builder's choice. Or the bar's part
    // is moved, when it is the one joined to nothing.
    for rod in rods(index.iter()).into_iter().filter(|r| r.kind == ConnectorKind::Bar) {
        let (a, b, _) = rod.span();
        for (_, other) in index.near((a + b) * 0.5, a.distance(b) * 0.5 + SEAT_REACH + 1.0) {
            if other.owner == rod.owner || !matches!(other.kind, ConnectorKind::Clip | ConnectorKind::BarHole) {
                continue;
            }
            let (bar_loose, other_loose) = (!confirmed.contains(&rod.owner), !confirmed.contains(&other.owner));
            if !(bar_loose || other_loose) || decisions.is_rejected(rod.owner, other.owner) {
                continue;
            }
            let Some(by) = rod.onto_line(other) else { continue };
            if by.length() <= LINE_LDU {
                continue; // on it already
            }
            if other_loose {
                moves.entry(other.owner).or_default().push((by, rod.owner));
            }
            if bar_loose {
                moves.entry(rod.owner).or_default().push((-by, other.owner));
            }
        }
    }

    let mut out: Vec<Seating> = moves
        .into_iter()
        .filter_map(|(part, list)| {
            let first = list[0].0;
            if list.iter().all(|(m, _)| m.distance(first) <= 0.25) {
                let mut with: Vec<PartInstanceId> = list.iter().map(|(_, o)| *o).collect();
                with.sort_unstable();
                with.dedup();
                Some(Seating { part, by: first, agreeing: list.len(), with })
            } else {
                None
            }
        })
        .collect();
    out.sort_by_key(|s| s.part);
    out
}

/// What stud insertion needs from the catalog: a part's triangles and the
/// box they occupy, both in part space.
pub trait PartMeshes {
    fn triangles(&self, part: PartId) -> Vec<[glam::Vec3; 3]>;
    fn mesh_box(&self, part: PartId) -> (glam::Vec3, glam::Vec3);
}

impl PartMeshes for litor_parts::Catalog {
    fn triangles(&self, part: PartId) -> Vec<[glam::Vec3; 3]> {
        let mesh = self.mesh(part);
        let at = |k: u32| glam::Vec3::from(mesh.vertices[k as usize].position);
        mesh.indices.chunks_exact(3).map(|t| [at(t[0]), at(t[1]), at(t[2])]).collect()
    }
    fn mesh_box(&self, part: PartId) -> (glam::Vec3, glam::Vec3) {
        let (lo, hi) = self.mesh(part).bounds();
        (glam::Vec3::from(lo), glam::Vec3::from(hi))
    }
}

/// A stud that has gone into another part, found by looking rather than by
/// matching it to a socket.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Insertion {
    pub stud: PartInstanceId,
    pub into: PartInstanceId,
    /// World LDU: the stud's base.
    pub pos: glam::Vec3,
    pub axis: glam::Vec3,
    /// How far above the stud's base the receiving part's ceiling is.
    pub ceiling: f32,
    /// How many of the eight directions around the stud meet that part's
    /// walls or tubes close by.
    pub grip: u8,
}

/// How a stud in a cavity looks from inside it, in LDU.
///
/// A stud is 4 tall and 6 in radius. Seated, the part above has nothing in
/// the stud's own height — its ceiling is at least that far up — and
/// something close around it: the walls of a 1 x 1, the tubes of a 2 x 4.
/// Solid material at the stud means the two parts overlap, not that one
/// holds the other.
const STUD_CEILING: std::ops::RangeInclusive<f32> = 3.3..=24.0;
const STUD_GRIP: std::ops::RangeInclusive<f32> = 5.0..=10.0;
const MIN_GRIP: u8 = 2;

/// Studs that went into another part, where no socket was matched to them.
///
/// **The socket is where the stud is.** The receptacles a part offers are
/// derived one part at a time on a lattice laid under its bottom face, and
/// that guess is wrong wherever a part is not a box: measured on the shipped
/// sample, 413 of the 528 places held by nothing confirmed had a stud and a
/// derived socket 8 to 20 LDU apart — a curved slope's socket 4 LDU to the
/// side, a tile's 7.8 LDU up. Rather than guess better, this asks each stud
/// that nothing claimed what it has gone into: a ceiling above it, and walls
/// or tubes around it, belonging to one part.
///
/// Studs already in a confirmed mate are not asked again.
pub fn insertions(model: &Model, index: &Index, parts: &impl PartMeshes) -> Vec<Insertion> {
    insertions_given(model, index, parts, &mates(index))
}

/// The same, from mates already worked out.
pub fn insertions_given(
    model: &Model,
    index: &Index,
    parts: &impl PartMeshes,
    mates: &[Mate],
) -> Vec<Insertion> {
    let taken: HashSet<(PartInstanceId, [i32; 3])> = mates
        .iter()
        .filter(|m| m.verdict == Verdict::Confirmed)
        .map(|m| (m.male.0, key(m.male_pos)))
        .collect();
    insertions_except(model, index, parts, &taken)
}

/// The same test run on every stud, matched or not — for checking the test
/// against the studs whose tube is already known.
pub fn insertions_of_every_stud(model: &Model, index: &Index, parts: &impl PartMeshes) -> Vec<Insertion> {
    insertions_except(model, index, parts, &HashSet::new())
}

fn insertions_except(
    model: &Model,
    index: &Index,
    parts: &impl PartMeshes,
    taken: &HashSet<(PartInstanceId, [i32; 3])>,
) -> Vec<Insertion> {
    use std::collections::HashMap;

    // World boxes of every part, bucketed, for "what is this stud inside".
    const CELL: f32 = 40.0;
    struct Placed {
        id: PartInstanceId,
        part: PartId,
        inverse: glam::Mat4,
        lo: glam::Vec3,
        hi: glam::Vec3,
    }
    let mut placed: Vec<Placed> = Vec::new();
    let mut buckets: HashMap<[i32; 3], Vec<usize>> = HashMap::new();
    for inst in model.iter() {
        let (lo, hi) = parts.mesh_box(inst.part);
        let (lo, hi) = (lo.min(hi), lo.max(hi));
        let matrix = glam::Mat4::from_cols_array(&inst.transform().to_mat4());
        let (mut min, mut max) = (glam::Vec3::splat(f32::INFINITY), glam::Vec3::splat(f32::NEG_INFINITY));
        for i in 0..8 {
            let c = matrix.transform_point3(glam::Vec3::new(
                if i & 1 == 0 { lo.x } else { hi.x },
                if i & 2 == 0 { lo.y } else { hi.y },
                if i & 4 == 0 { lo.z } else { hi.z },
            ));
            min = min.min(c);
            max = max.max(c);
        }
        let n = placed.len();
        placed.push(Placed { id: inst.id, part: inst.part, inverse: matrix.inverse(), lo, hi });
        let (a, b) = ((min / CELL).floor().as_ivec3(), (max / CELL).floor().as_ivec3());
        for x in a.x..=b.x {
            for y in a.y..=b.y {
                for z in a.z..=b.z {
                    buckets.entry([x, y, z]).or_default().push(n);
                }
            }
        }
    }

    let mut triangles: HashMap<PartId, Vec<[glam::Vec3; 3]>> = HashMap::new();
    let mut out: Vec<Insertion> = Vec::new();
    for (_, stud) in index.iter() {
        if stud.kind != ConnectorKind::Stud || taken.contains(&(stud.owner, key(stud.pos))) {
            continue;
        }
        // The middle of the stud: the point that is inside whatever holds it.
        let probe = stud.pos + stud.axis * 2.0;
        let cell = (probe / CELL).floor().as_ivec3();
        let mut best: Option<Insertion> = None;
        for &n in buckets.get(&[cell.x, cell.y, cell.z]).into_iter().flatten() {
            let other = &placed[n];
            if other.id == stud.owner {
                continue;
            }
            let local = other.inverse.transform_point3(probe);
            if (0..3).any(|k| local[k] < other.lo[k] - 0.5 || local[k] > other.hi[k] + 0.5) {
                continue;
            }
            let axis = other.inverse.transform_vector3(stud.axis).normalize_or(glam::Vec3::Y);
            let tris = triangles.entry(other.part).or_insert_with(|| parts.triangles(other.part));
            let base = other.inverse.transform_point3(stud.pos + stud.axis * 0.5);
            let Some(ceiling) = first_hit(tris, base, axis) else { continue };
            let ceiling = ceiling + 0.5;
            if !STUD_CEILING.contains(&ceiling) {
                continue;
            }
            // Eight directions square to the stud, at its mid-height.
            let side = axis.any_orthonormal_vector();
            let other_side = axis.cross(side);
            let mut grip = 0u8;
            for i in 0..8 {
                // Enough is enough: the count only has to clear the bar.
                if grip >= MIN_GRIP + 2 {
                    break;
                }
                let angle = i as f32 * std::f32::consts::FRAC_PI_4;
                let dir = side * angle.cos() + other_side * angle.sin();
                if first_hit(tris, local, dir).is_some_and(|d| STUD_GRIP.contains(&d)) {
                    grip += 1;
                }
            }
            if grip < MIN_GRIP {
                continue;
            }
            let found = Insertion { stud: stud.owner, into: other.id, pos: stud.pos, axis: stud.axis, ceiling, grip };
            // Where two parts both qualify, the one that closes in tighter.
            if best.is_none_or(|b| (grip, std::cmp::Reverse(other.id)) > (b.grip, std::cmp::Reverse(b.into))) {
                best = Some(found);
            }
        }
        out.extend(best);
    }
    out.sort_by(|a, b| {
        (a.stud, a.into)
            .cmp(&(b.stud, b.into))
            .then(a.pos.to_array().partial_cmp(&b.pos.to_array()).unwrap_or(std::cmp::Ordering::Equal))
    });
    out
}

/// A connector's position to a tenth of an LDU, for set membership.
fn key(pos: glam::Vec3) -> [i32; 3] {
    (pos * 10.0).round().as_ivec3().to_array()
}

/// Distance along `dir` to the first triangle, either side facing.
fn first_hit(triangles: &[[glam::Vec3; 3]], origin: glam::Vec3, dir: glam::Vec3) -> Option<f32> {
    const EPS: f32 = 1e-5;
    let mut nearest = f32::INFINITY;
    for t in triangles {
        let (e1, e2) = (t[1] - t[0], t[2] - t[0]);
        let p = dir.cross(e2);
        let det = e1.dot(p);
        if det.abs() < EPS {
            continue;
        }
        let inv = 1.0 / det;
        let s = origin - t[0];
        let u = s.dot(p) * inv;
        if !(-EPS..=1.0 + EPS).contains(&u) {
            continue;
        }
        let q = s.cross(e1);
        let v = dir.dot(q) * inv;
        if v < -EPS || u + v > 1.0 + EPS {
            continue;
        }
        let d = e2.dot(q) * inv;
        if d > EPS && d < nearest {
            nearest = d;
        }
    }
    nearest.is_finite().then_some(nearest)
}

/// One turning connection, in world LDU.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TurningPair {
    /// The part with the hole, which stays put.
    pub held: PartInstanceId,
    /// The part with the pin, which turns.
    pub moves: PartInstanceId,
    pub pivot: glam::Vec3,
    pub axis: glam::Vec3,
}

/// One joint the connectors found that is not a pin or an axle: a ball in
/// its socket, a clip on its bar, a bar in a hole, a hinge's finger between
/// its fork's, a turntable's top on its base. In world LDU, measured off the
/// connectors themselves.
///
/// The rig reads these joints off the parts' *names* first
/// ([`litor_parts::joints`]), and names are a poor map of the geometry: a
/// plate that carries a ball and a socket is read as a socket only, a
/// constraction limb with ball joints says nothing, and a pivot taken from
/// where two boxes overlap lands up to 22 LDU from the ball. The connectors
/// say where the ball is. See [`crate::rig::auto_rig_connected`] for what
/// the rig does with them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct JointPair {
    /// The protruding half — the ball, the bar, the finger, the top — which
    /// is the one that moves, as everywhere else.
    pub moves: PartInstanceId,
    /// The receiving half, which stays put.
    pub held: PartInstanceId,
    pub port: litor_parts::joints::Port,
    /// The ball's centre; for the rest a point on the line.
    pub pivot: glam::Vec3,
    /// The line a bar, a hinge or a turntable turns about; a ball's stalk.
    pub axis: glam::Vec3,
}

/// The confirmed joints of the connection graph that are not pins or axles,
/// one a pair of parts: where a pair is held by several (two clips of one
/// part on one bar), the nearest to the pair's first.
///
/// Sorted and deduplicated, so two runs give the same rig.
pub fn joint_pairs(index: &Index) -> Vec<JointPair> {
    joint_pairs_of(&mates(index))
}

/// The same, from mates already worked out.
pub fn joint_pairs_of(mates: &[Mate]) -> Vec<JointPair> {
    use litor_parts::joints::Port;
    let mut out: Vec<JointPair> = mates
        .iter()
        .filter(|m| m.verdict == Verdict::Confirmed && !m.male.1.is_declared())
        .filter_map(|m| {
            let port = match (m.male.1, m.female.1) {
                (ConnectorKind::Ball, ConnectorKind::Socket) => Port::Ball,
                (ConnectorKind::Bar, ConnectorKind::Clip | ConnectorKind::BarHole) => Port::Bar,
                (ConnectorKind::HingeFinger, ConnectorKind::HingeFork) => Port::Hinge,
                (ConnectorKind::TurntableTop, ConnectorKind::TurntableBase) => Port::Turntable,
                _ => return None,
            };
            Some(JointPair { moves: m.male.0, held: m.female.0, port, pivot: m.pos, axis: m.axis })
        })
        .collect();
    out.sort_by(|a, b| {
        (a.held, a.moves).cmp(&(b.held, b.moves)).then_with(|| {
            a.pivot.to_array().partial_cmp(&b.pivot.to_array()).unwrap_or(std::cmp::Ordering::Equal)
        })
    });
    out.dedup_by_key(|p| (p.held, p.moves));
    out
}

/// How far apart two connectors may be and still count as joined.
///
/// The mating table's own tolerance. An imported part sits a fraction of an
/// LDU off the lattice, and a join that a builder made is still a join.
pub const TOLERANCE_LDU: f32 = 2.0;

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;
    use litor_model::{Orientation, PartId, Pos, Rotation, StepId};

    struct Parts;
    impl PartConnectors for Parts {
        fn connectors(&self, _: PartId) -> Vec<LocalSocket> {
            vec![LocalSocket {
                kind: ConnectorKind::Stud,
                pos: Vec3::new(10.0, 24.0, 0.0),
                axis: Vec3::Y,
                depth: 0.0,
                middle: 0.0,
            }]
        }
    }

    fn inst(id: u64, pos: Pos, orient: Orientation) -> PartInstance {
        PartInstance::on_grid(PartInstanceId(id), PartId(0), 4, pos, orient, StepId::FIRST)
    }

    #[test]
    fn a_connector_follows_its_part() {
        let moved = inst(1, Pos::new(100, 0, 0), Orientation::IDENTITY);
        let sockets = world_sockets(&moved, &Parts.connectors(PartId(0)));
        assert_eq!(sockets[0].pos, Vec3::new(110.0, 24.0, 0.0));
        assert_eq!(sockets[0].axis, Vec3::Y);
    }

    #[test]
    fn a_turned_part_turns_its_connectors_too() {
        // A quarter turn about Y takes +X to -Z.
        let turned = inst(1, Pos::default(), Orientation::from_yaw(Rotation::Deg90));
        let sockets = world_sockets(&turned, &Parts.connectors(PartId(0)));
        assert!((sockets[0].pos - Vec3::new(0.0, 24.0, -10.0)).length() < 1e-4);
        assert_eq!(sockets[0].axis, Vec3::Y, "a yaw leaves an upward stud upward");

        // Laid on its side, the stud points sideways — which is the whole
        // reason the model had to learn more than four rotations.
        let on_side = Orientation::ALL
            .into_iter()
            .find(|o| o.up() == glam::IVec3::X)
            .expect("some rotation stands a part on its side");
        let sockets = world_sockets(&inst(2, Pos::default(), on_side), &Parts.connectors(PartId(0)));
        assert_eq!(sockets[0].axis, Vec3::X);
    }

    fn socket(owner: u64, kind: ConnectorKind, pos: Vec3, axis: Vec3) -> Socket {
        Socket::new(PartInstanceId(owner), kind, pos, axis)
    }

    #[test]
    fn a_stud_in_a_tube_is_a_connection() {
        // Stud up out of the lower part, tube down out of the upper: they
        // point at each other.
        let mut index = Index::new();
        index.insert(socket(1, ConnectorKind::Stud, Vec3::new(0.0, 24.0, 0.0), Vec3::Y));
        index.insert(socket(2, ConnectorKind::StudTube, Vec3::new(0.0, 24.0, 0.0), Vec3::NEG_Y));
        let found = mates(&index);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].verdict, Verdict::Confirmed);
        assert_eq!(welded_pairs(&index), vec![(PartInstanceId(1), PartInstanceId(2))]);
    }

    #[test]
    fn near_is_not_mated() {
        // A stud and a tube within reach of each other, on faces at right
        // angles — the corner of a torso studded on two sides. Close enough
        // to be a candidate; not one inside the other.
        let mut index = Index::new();
        index.insert(socket(1, ConnectorKind::Stud, Vec3::new(0.0, 24.0, 0.0), Vec3::Y));
        index.insert(socket(2, ConnectorKind::StudTube, Vec3::new(1.0, 24.0, 0.0), Vec3::X));
        let found = mates(&index);
        assert_eq!(found.len(), 1, "it is a candidate");
        assert_eq!(found[0].verdict, Verdict::Misaligned);
        assert!(welded_pairs(&index).is_empty(), "and not a connection");
    }

    #[test]
    fn a_tube_takes_one_stud() {
        // Two studs within reach of one tube. The nearer one is in it; the
        // other is kept as a candidate that lost, with the reason.
        let mut index = Index::new();
        index.insert(socket(1, ConnectorKind::Stud, Vec3::new(0.0, 24.0, 0.0), Vec3::Y));
        index.insert(socket(2, ConnectorKind::Stud, Vec3::new(1.5, 24.0, 0.0), Vec3::Y));
        index.insert(socket(3, ConnectorKind::StudTube, Vec3::new(0.2, 24.0, 0.0), Vec3::NEG_Y));
        let found = mates(&index);
        assert_eq!(found.len(), 2);
        let winner = found.iter().find(|m| m.verdict == Verdict::Confirmed).expect("one is in");
        assert_eq!(winner.male.0, PartInstanceId(1), "the nearer stud");
        assert!(found.iter().any(|m| m.verdict == Verdict::Occupied && m.male.0 == PartInstanceId(2)));
        assert_eq!(welded_pairs(&index), vec![(PartInstanceId(1), PartInstanceId(3))]);
    }

    #[test]
    fn a_pin_hole_is_a_line_so_either_end_will_do() {
        let mut index = Index::new();
        index.insert(socket(1, ConnectorKind::Pin, Vec3::ZERO, Vec3::X));
        index.insert(socket(2, ConnectorKind::PinHole, Vec3::ZERO, Vec3::X));
        let found = mates(&index);
        assert_eq!(found[0].verdict, Verdict::Confirmed);
        assert_eq!(turning_pairs(&index).len(), 1);
    }

    #[test]
    fn a_rejected_pair_is_not_offered_as_a_seating() {
        // A stud 3 LDU short of a tube: near enough to offer, not near
        // enough to be a connection.
        let mut index = Index::new();
        index.insert(socket(1, ConnectorKind::Stud, Vec3::new(0.0, 24.0, 0.0), Vec3::Y));
        index.insert(socket(2, ConnectorKind::StudTube, Vec3::new(3.0, 24.0, 0.0), Vec3::NEG_Y));
        let offered = seatings(&index);
        assert_eq!(offered.len(), 2, "each loose part could move to the other");
        assert_eq!(offered[0].with, vec![PartInstanceId(2)]);

        let mut decisions = crate::decisions::Decisions::default();
        decisions.reject(PartInstanceId(2), PartInstanceId(1), 0);
        assert!(seatings_except(&index, &decisions).is_empty());
        decisions.restore(PartInstanceId(1), PartInstanceId(2));
        assert_eq!(seatings_except(&index, &decisions), offered);
    }

    #[test]
    fn a_clip_just_off_a_bar_is_offered_the_move_onto_it_and_no_further() {
        // A bar held by a stud below, so only the clip is loose; the clip
        // 3 LDU above the bar's line, a long way along it from either end.
        let mut index = Index::new();
        index.insert(socket(1, ConnectorKind::Stud, Vec3::new(0.0, -8.0, 0.0), Vec3::Y));
        index.insert(socket(2, ConnectorKind::StudTube, Vec3::new(0.0, -8.0, 0.0), Vec3::NEG_Y));
        index.insert(socket(2, ConnectorKind::Bar, Vec3::new(-40.0, 0.0, 0.0), Vec3::X));
        index.insert(socket(2, ConnectorKind::Bar, Vec3::new(40.0, 0.0, 0.0), Vec3::X));
        index.insert(socket(3, ConnectorKind::Clip, Vec3::new(13.0, 3.0, 0.0), Vec3::X));
        let offered = seatings(&index);
        assert_eq!(offered.len(), 1, "{offered:?}");
        assert_eq!(offered[0].part, PartInstanceId(3));
        assert_eq!(offered[0].by, Vec3::new(0.0, -3.0, 0.0), "square onto the bar, where it is along it");
        assert_eq!(offered[0].with, vec![PartInstanceId(2)]);
    }

    #[test]
    fn a_ball_just_out_of_its_socket_is_offered_the_move_in() {
        let mut index = Index::new();
        index.insert(socket(1, ConnectorKind::Ball, Vec3::new(0.0, 3.0, 0.0), Vec3::Y));
        index.insert(socket(2, ConnectorKind::Socket, Vec3::ZERO, Vec3::Y));
        let offered = seatings(&index);
        assert!(offered.iter().any(|s| s.part == PartInstanceId(1) && s.by == Vec3::new(0.0, -3.0, 0.0)), "{offered:?}");
    }

    #[test]
    fn removing_a_part_removes_its_connectors() {
        let mut model = Model::new();
        let id = model.allocate_id();
        model.insert(inst(id.0, Pos::default(), Orientation::IDENTITY));
        let mut index = index_of(&model, &Parts);
        assert_eq!(index.len(), 1);
        remove(&mut index, id);
        assert_eq!(index.len(), 0);
    }
}

#[cfg(test)]
mod relation_tests {
    use super::*;

    fn mate(a: u64, b: u64, kind: ConnectorKind, freedom: Freedom, verdict: Verdict) -> Mate {
        Mate {
            male: (PartInstanceId(a), kind),
            female: (PartInstanceId(b), kind.mate()),
            freedom,
            distance: 0.0,
            along: 0.0,
            alignment: 1.0,
            pos: glam::Vec3::ZERO,
            male_pos: glam::Vec3::ZERO,
            axis: glam::Vec3::Y,
            verdict,
        }
    }

    #[test]
    fn eight_studs_are_one_relation_and_a_pin_beside_a_stud_is_locked() {
        let mut mates = vec![mate(1, 2, ConnectorKind::Stud, Freedom::Fixed, Verdict::Confirmed); 8];
        mates.push(mate(3, 2, ConnectorKind::Pin, Freedom::Rotate, Verdict::Confirmed));
        mates.push(mate(2, 3, ConnectorKind::Stud, Freedom::Fixed, Verdict::Confirmed));
        mates.push(mate(4, 2, ConnectorKind::Pin, Freedom::Rotate, Verdict::Confirmed));
        mates.push(mate(5, 2, ConnectorKind::Stud, Freedom::Fixed, Verdict::Misaligned));
        let r = relations(&mates);
        assert_eq!(r.len(), 4);
        assert_eq!(r[0].parts, (PartInstanceId(1), PartInstanceId(2)));
        assert_eq!(r[0].confirmed_count(), 8);
        assert_eq!(r[0].kind, RelationKind::Rigid);
        assert_eq!(r[1].kind, RelationKind::Locked, "a pin that a stud also holds does not turn");
        assert_eq!(r[2].kind, RelationKind::Articulated);
        assert_eq!(r[3].state, RelationState::Rejected);
        assert!(r[3].explain().contains("near, not connected"), "{}", r[3].explain());
        assert!(r[0].explain().starts_with("8 stud"), "{}", r[0].explain());
    }
}
