//! Pins, axles and the holes they go into, seated along their lines.
//!
//! A stud meets its tube at a point, and the engine seats every other kind
//! that way: connector on connector. Technic does not work like that, and
//! seating it so put a pin's collar in the middle of the beam, half of the
//! pin sticking out of each face, and a beam over a standing pin sunk half
//! into the beam below it. The library says where a pin starts and which way
//! it runs, where an axle's tips are, and where a hole's two mouths are; what
//! goes together is a stretch of line in a stretch of line:
//!
//! * **A pin into a hole** goes in by one half — one beam thick, from its
//!   collar to its tip — until the collar is flush on the face it went in
//!   at. Which face is the one the part ends up on the builder's side of,
//!   which the engine's score asks of the part's centre.
//! * **A hole onto a pin** goes over a free half until its face is flush on
//!   the collar, or on the beam the other half is in.
//! * **An axle into a hole** goes in from the builder's side until its far
//!   tip is flush with the hole's far face: the hole is filled and the rest
//!   stands out towards the builder. An axle shorter than the hole is deep
//!   sits in the middle of it. It slides from there in half studs.
//! * **A hole onto an axle** goes where the pointer is along the axle, its
//!   faces on the half-stud lattice measured from the axle's tip, and the
//!   whole length of it on the axle. It slides from there too.
//!
//! That is what LDCad does with a sliding cylinder snap, and what Studio
//! does with its axle steps: the pointer chooses along the axle, and the
//! lattice keeps the faces lined up with the beams beside it.
//!
//! A hole or a pin already taken is not offered again: a pin through a beam
//! has one half free, and a hole with a pin in it has no room for another.

use glam::Vec3;
use litor_ldraw::ConnectorKind;
use litor_model::PartInstanceId;

use crate::index::Index;
use crate::mating::{Mating, mating};

/// One half of a pin: from its collar to its tip, one beam thick.
pub const PIN_HALF: f32 = 20.0;

/// A hole's depth when nothing measured it: a beam's thickness.
pub const BEAM: f32 = 20.0;

/// How far one slide moves a part along an axle: half a stud, so its faces
/// stay on the lattice the beams around it are on.
pub const SLIDE_STEP: f32 = 10.0;

/// How far off a line a hole's centre may be and still be on it.
const LINE: f32 = 1.0;

/// How far along an axle from where the pointer is a part going onto it is
/// offered: six studs either way, to slide along to where it fits when
/// something is in the way — a wheel aimed at the middle of an axle whose
/// beam is at one end — and no further: every place is a seat to count.
const NEAR_POINTED: f32 = 120.0;

/// What a pin or an axle goes into, and a hole goes onto, when a part is
/// put where the pointer is: the mating table, less a pin in an axle hole.
///
/// The table joins those two — the connection graph has always counted a
/// pin found in an axle hole, and the rig is pinned to it — but no pin
/// goes into an axle hole: the cross is narrower than the pin. Offered, it
/// was taken: an axle pin aimed at an axle hole by its axle end went in by
/// its pin end, because that seated one joint more.
fn seats(a: ConnectorKind, b: ConnectorKind) -> Option<Mating> {
    let pin_in_axle_hole = matches!((a, b), (ConnectorKind::Pin, ConnectorKind::AxleHole) | (ConnectorKind::AxleHole, ConnectorKind::Pin));
    if pin_in_axle_hole { None } else { mating(a, b) }
}

/// Whether the engine seats this kind along a line, here.
pub fn is_technic(kind: ConnectorKind) -> bool {
    matches!(kind, ConnectorKind::Pin | ConnectorKind::Axle | ConnectorKind::PinHole | ConnectorKind::AxleHole)
}

/// A hole's depth: as measured, or a beam's thickness.
pub fn depth_of(depth: f32) -> f32 {
    if depth > 0.5 { depth } else { BEAM }
}

/// A stretch of line: from `start`, `len` along the unit `axis`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Stretch {
    pub start: Vec3,
    pub axis: Vec3,
    pub len: f32,
}

impl Stretch {
    fn at(&self, t: f32) -> Vec3 {
        self.start + self.axis * t
    }

    pub fn end(&self) -> Vec3 {
        self.at(self.len)
    }

    /// How far along it `p` is, when `p` is on its line.
    fn along(&self, p: Vec3) -> Option<f32> {
        let d = p - self.start;
        let t = d.dot(self.axis);
        ((d - self.axis * t).length() <= LINE).then_some(t)
    }

    /// Whether `p` lies on its line strictly inside it, `margin` from either end.
    fn holds(&self, p: Vec3, margin: f32) -> bool {
        self.along(p).is_some_and(|t| t >= margin && t <= self.len - margin)
    }

    fn parallel(&self, axis: Vec3, tolerance: f32) -> bool {
        self.axis.dot(axis).abs() >= tolerance
    }

    fn moved(&self, by: Vec3) -> Self {
        Self { start: self.start + by, ..*self }
    }
}

/// A hole: its centre, its line, how deep it is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Hole<Id> {
    pub id: Id,
    pub owner: Option<PartInstanceId>,
    pub kind: ConnectorKind,
    pub centre: Vec3,
    pub axis: Vec3,
    pub depth: f32,
    /// Where the library puts it: the mean of what it is drawn with, at a
    /// mouth for a hole drawn from one face. What the connection graph
    /// joins a pin or an axle to; see [`joins`].
    pub at: Vec3,
}

impl<Id> Hole<Id> {
    /// Mouth to mouth.
    fn stretch(&self) -> Stretch {
        let depth = depth_of(self.depth);
        Stretch { start: self.centre - self.axis * depth * 0.5, axis: self.axis, len: depth }
    }
}

/// A half of a pin: its collar at `start`, running to its tip.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Half<Id> {
    pub id: Id,
    pub owner: Option<PartInstanceId>,
    pub line: Stretch,
    /// Whether it starts at a collar rather than where another half of the
    /// same pin ends: the long side of a 3L pin is two halves end to end,
    /// and only the first is pushed into a hole.
    pub first: bool,
}

/// An axle: between its tips, or from a lone tip back into its part.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Rod<Id> {
    pub id: Id,
    pub owner: Option<PartInstanceId>,
    pub line: Stretch,
    /// Only one tip: the axle runs out of its part at `line.end()`, the way
    /// `line.axis` points, and how far back into it nothing says.
    pub lone: bool,
}

/// Everything Technic of one part, or of the model near the pointer.
#[derive(Debug, Clone, Default)]
pub(crate) struct Lines<Id> {
    pub holes: Vec<Hole<Id>>,
    pub halves: Vec<Half<Id>>,
    pub rods: Vec<Rod<Id>>,
}

/// One connector's worth of what `Lines::of` reads.
pub(crate) struct Piece<Id> {
    pub id: Id,
    pub owner: Option<PartInstanceId>,
    pub kind: ConnectorKind,
    pub pos: Vec3,
    pub axis: Vec3,
    pub depth: f32,
    pub middle: f32,
}

impl<Id: Copy> Lines<Id> {
    /// Read the lines out of some connectors, which may be of several parts.
    pub fn of(pieces: impl IntoIterator<Item = Piece<Id>>) -> Self {
        let mut out = Self { holes: Vec::new(), halves: Vec::new(), rods: Vec::new() };
        // Axle tips on one line of one part, gathered before they are rods.
        let mut tips: Vec<(Id, Option<PartInstanceId>, Vec3, Vec3, f32, f32, usize)> = Vec::new();
        for p in pieces {
            let axis = p.axis.normalize_or(Vec3::Y);
            match p.kind {
                ConnectorKind::PinHole | ConnectorKind::AxleHole => out.holes.push(Hole {
                    id: p.id,
                    owner: p.owner,
                    kind: p.kind,
                    centre: p.pos + axis * p.middle,
                    axis,
                    depth: p.depth,
                    at: p.pos,
                }),
                ConnectorKind::Pin => out.halves.push(Half {
                    id: p.id,
                    owner: p.owner,
                    line: Stretch { start: p.pos, axis, len: PIN_HALF },
                    first: true,
                }),
                ConnectorKind::Axle => {
                    let found = tips.iter_mut().find(|(_, owner, origin, a, ..)| {
                        let d = p.pos - *origin;
                        *owner == p.owner && a.dot(axis).abs() >= 0.98 && (d - *a * d.dot(*a)).length() <= LINE
                    });
                    match found {
                        Some((_, _, origin, a, lo, hi, ends)) => {
                            let t = (p.pos - *origin).dot(*a);
                            *lo = lo.min(t);
                            *hi = hi.max(t);
                            *ends += 1;
                        }
                        None => tips.push((p.id, p.owner, p.pos, axis, 0.0, 0.0, 1)),
                    }
                }
                _ => {}
            }
        }
        // A pin a part has in a hole of its own is in use: a part made of
        // others put together — a dragon, a giant's torso, a wheel on its
        // hub — carries the pins that join its pieces, inside their holes,
        // and offered them as pins to go into a beam. That half, and the
        // hole it fills, are not offered; the other half of the pin, if
        // it is out of the part, still is. In is the hole's middle on the
        // half, or the half's on the hole: a giant's two arms are pinned
        // into one hole two beams deep from either end, each half of it.
        let inside = |half: &Half<Id>, hole: &Hole<Id>| {
            half.owner == hole.owner
                && half.line.parallel(hole.axis, 0.98)
                && (half.line.holds(hole.centre, 0.5) || hole.stretch().holds(half.line.at(half.line.len * 0.5), 0.5))
        };
        let (holes, halves) = (out.holes.clone(), out.halves.clone());
        out.halves.retain(|half| !holes.iter().any(|hole| inside(half, hole)));
        out.holes.retain(|hole| !halves.iter().any(|half| inside(half, hole)));
        // A half that starts where another of its pin ends, the same way.
        let halves = out.halves.clone();
        for half in &mut out.halves {
            half.first = !halves.iter().any(|other| {
                other.owner == half.owner
                    && other.line.axis.dot(half.line.axis) > 0.99
                    && other.line.end().distance(half.line.start) <= LINE
            });
        }
        for (id, owner, origin, axis, lo, hi, ends) in tips {
            let lone = ends == 1 || hi - lo < LINE;
            let line = if lone {
                Stretch { start: origin - axis * BEAM, axis, len: BEAM }
            } else {
                Stretch { start: origin + axis * lo, axis, len: hi - lo }
            };
            out.rods.push(Rod { id, owner, line, lone });
        }
        out
    }

    pub fn is_empty(&self) -> bool {
        self.holes.is_empty() && self.halves.is_empty() && self.rods.is_empty()
    }

    /// A sphere every one of its lines is inside.
    pub fn sphere(&self) -> (Vec3, f32) {
        let ends: Vec<Vec3> = self
            .holes
            .iter()
            .map(|h| h.stretch())
            .chain(self.halves.iter().map(|h| h.line))
            .chain(self.rods.iter().map(|r| r.line))
            .flat_map(|l| [l.start, l.end()])
            .collect();
        if ends.is_empty() {
            return (Vec3::ZERO, 0.0);
        }
        let (lo, hi) = ends.iter().fold((Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)), |(lo, hi), p| (lo.min(*p), hi.max(*p)));
        let centre = (lo + hi) * 0.5;
        (centre, ends.iter().map(|p| p.distance(centre)).fold(0.0, f32::max))
    }
}

/// The model's lines near `at`, out to `reach` — and an axle whose tips are
/// both further than that but which passes by, whole.
pub(crate) fn model_lines(index: &Index, at: Vec3, reach: f32) -> Lines<u32> {
    let near = index.near_technic(at, reach);
    // As far as a bar is looked for: an axle is found by its tips.
    let mut owners: Vec<PartInstanceId> = index
        .near_lines(at, reach + crate::engine::BAR_REACH)
        .into_iter()
        .filter(|(_, s)| s.kind == ConnectorKind::Axle)
        .map(|(_, s)| s.owner)
        .collect();
    owners.sort_unstable();
    owners.dedup();
    let pieces = near
        .iter()
        .filter(|(_, s)| is_technic(s.kind) && s.kind != ConnectorKind::Axle)
        .map(|(id, s)| (*id, **s))
        .chain(owners.into_iter().flat_map(|o| {
            index.of_owner(o).filter(|(_, s)| s.kind == ConnectorKind::Axle).map(|(id, s)| (id, *s)).collect::<Vec<_>>()
        }))
        .map(|(id, s)| Piece { id, owner: Some(s.owner), kind: s.kind, pos: s.pos, axis: s.axis, depth: s.depth, middle: s.middle })
        .collect::<Vec<_>>();
    Lines::of(pieces)
}

impl Lines<u32> {
    /// Whether a pin or an axle of another part is through this hole.
    fn hole_taken(&self, hole: &Hole<u32>) -> bool {
        let through = |owner: Option<PartInstanceId>, line: &Stretch| {
            owner != hole.owner && line.parallel(hole.axis, 0.98) && line.holds(hole.centre, 0.5)
        };
        let deep = |h: &Half<u32>| h.owner != hole.owner && h.line.parallel(hole.axis, 0.98) && deep_hole_holds(&h.line, hole.centre, hole.depth);
        self.halves.iter().any(|h| through(h.owner, &h.line) || deep(h)) || self.rods.iter().any(|r| through(r.owner, &r.line))
    }

    /// Whether a hole of another part is on this half of a pin.
    fn half_taken(&self, half: &Half<u32>) -> bool {
        self.holes.iter().any(|h| {
            h.owner != half.owner
                && half.line.parallel(h.axis, 0.98)
                && (half.line.holds(h.centre, 0.5) || deep_hole_holds(&half.line, h.centre, h.depth))
        })
    }

    /// Whether a hole put on this half would sit flush on something: the
    /// half starts at the collar, or the half before it is taken.
    fn half_reachable(&self, half: &Half<u32>) -> bool {
        if half.first {
            return true;
        }
        self.halves.iter().any(|before| {
            before.owner == half.owner
                && before.line.axis.dot(half.line.axis) > 0.99
                && before.line.end().distance(half.line.start) <= LINE
                && self.half_taken(before)
        })
    }
}

/// A placement the lines propose, before the engine counts and scores it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Offer {
    /// The part's connector, and the model's.
    pub primary: (usize, u32),
    pub kinds: (ConnectorKind, ConnectorKind),
    pub translation: Vec3,
    pub rule: Mating,
    /// How far the seat is from where the builder points: the hole or the
    /// pin from the pointer's line, which goes through the hole aimed at —
    /// the cursor is only where that line meets a box, and a beam's box is
    /// a plate taller than the beam, nearer the hole beside.
    pub distance: f32,
    /// What in the model is taken: for how near the pointer it is.
    pub target: Stretch,
    /// Which way the part slides from here, when it does.
    pub slide: Option<Vec3>,
    /// For a pin going into a hole: the hole's centre, and the way out of it
    /// towards the builder. Which face a pin goes in at, and which side of
    /// it, is told by how much of the part ends up out there: a pin goes
    /// in at the face looked at, and a 3L pin by its short side, its long
    /// one standing out ready for two more beams.
    pub side: Option<(Vec3, Vec3)>,
    /// Whose that is, for [`aim`].
    pub owner: Option<PartInstanceId>,
}

/// What the pointer says, for the lines.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Pointer<'a> {
    pub cursor: Vec3,
    /// Where the builder looks from; the cursor when nothing says.
    pub eye: Vec3,
    pub sight: Option<(Vec3, Vec3)>,
    /// Half studs to slide along an axle, from where the seat would be.
    pub slide: i32,
    pub axis_tolerance: f32,
    /// How far along the line of sight, from the eye, the first face of a
    /// part is, for the parts whose own faces were asked: the cursor is only
    /// where the line meets a part's box, and in a hollow part the line goes
    /// on inside before it meets anything. See [`aim`].
    pub surfaces: &'a [(PartInstanceId, f32)],
}

/// What in the model a part may be seated on: the holes and the halves of
/// pins free to take it, and the axles, within `radius` of the cursor. Read
/// once for every way the part is turned.
///
/// A line the pointer's line runs on to past the cursor ([`lies_beyond`]) is
/// taken too, to be kept or dropped by [`keep_seen`] once the faces of its
/// part are known: a hub's pin holes at the bottom of a wheel's dish are
/// further from the box the line enters by than `radius`.
pub(crate) fn targets(model: &Lines<u32>, pointer: &Pointer<'_>, radius: f32) -> Lines<u32> {
    let near = |line: &Stretch| {
        segment_distance(pointer.cursor, pointer.cursor, line.start, line.end()) <= radius
            || lies_beyond(line, pointer, crate::engine::AIM_LDU)
    };
    Lines {
        holes: model.holes.iter().filter(|h| near(&h.stretch()) && !model.hole_taken(h)).copied().collect(),
        halves: model
            .halves
            .iter()
            .filter(|h| near(&h.line) && !model.half_taken(h) && model.half_reachable(h))
            .copied()
            .collect(),
        rods: model.rods.iter().filter(|r| near(&r.line)).copied().collect(),
    }
}

/// Of `targets`, what is near the cursor or, past it, what the line of sight
/// reaches once the faces of the parts are asked ([`aim`]): the lines
/// [`targets`] took for lying beyond the cursor, and which the faces say are
/// hidden, go.
pub(crate) fn keep_seen(targets: Lines<u32>, pointer: &Pointer<'_>, radius: f32) -> Lines<u32> {
    let near = |line: &Stretch| segment_distance(pointer.cursor, pointer.cursor, line.start, line.end()) <= radius;
    let seen = |line: &Stretch, owner: Option<PartInstanceId>| near(line) || aim(line, owner, pointer) <= crate::engine::AIM_LDU;
    Lines {
        holes: targets.holes.into_iter().filter(|h| seen(&h.stretch(), h.owner)).collect(),
        halves: targets.halves.into_iter().filter(|h| seen(&h.line, h.owner)).collect(),
        rods: targets.rods.into_iter().filter(|r| seen(&r.line, r.owner)).collect(),
    }
}

/// Every Technic seat of a part — turned, not yet moved — on `targets`.
pub(crate) fn offers(part: &Lines<usize>, targets: &Lines<u32>, pointer: Pointer<'_>) -> Vec<Offer> {
    let mut out = Vec::new();
    let tol = pointer.axis_tolerance;
    let step = pointer.slide as f32 * SLIDE_STEP;

    // A pin, collar flush on the face it goes in at.
    for half in part.halves.iter().filter(|h| h.first) {
        for hole in &targets.holes {
            let Some(rule) = seats(ConnectorKind::Pin, hole.kind) else { continue };
            if !half.line.parallel(hole.axis, tol) {
                continue;
            }
            let base = hole.centre - half.line.axis * depth_of(hole.depth) * 0.5;
            out.push(Offer {
                primary: (half.id, hole.id),
                kinds: (ConnectorKind::Pin, hole.kind),
                translation: base - half.line.start,
                rule,
                distance: aim(&hole.stretch(), hole.owner, &pointer),
                target: hole.stretch(),
                slide: None,
                side: Some((hole.centre, toward(hole, &pointer))),
                owner: hole.owner,
            });
        }
    }
    // A hole over a free half of a pin, flush on its collar.
    for hole in &part.holes {
        for half in &targets.halves {
            let Some(rule) = seats(hole.kind, ConnectorKind::Pin) else { continue };
            if !half.line.parallel(hole.axis, tol) {
                continue;
            }
            let centre = half.line.at(depth_of(hole.depth) * 0.5);
            out.push(Offer {
                primary: (hole.id, half.id),
                kinds: (hole.kind, ConnectorKind::Pin),
                translation: centre - hole.centre,
                rule,
                distance: aim(&half.line, half.owner, &pointer),
                target: half.line,
                slide: None,
                side: None,
                owner: half.owner,
            });
        }
    }
    // An axle into a hole from the builder's side, its far tip flush with
    // the far face.
    for rod in &part.rods {
        for hole in &targets.holes {
            let Some(rule) = mating(ConnectorKind::Axle, hole.kind) else { continue };
            if !rod.line.parallel(hole.axis, tol) {
                continue;
            }
            // Out of the hole towards the builder.
            let out_of = toward(hole, &pointer);
            // The end that goes in first: a lone tip must be it.
            let leading_is_start = rod.line.axis.dot(out_of) > 0.0;
            if rod.lone && leading_is_start {
                continue;
            }
            let leading = if leading_is_start { rod.line.start } else { rod.line.end() };
            let (depth, len) = (depth_of(hole.depth), rod.line.len);
            let default = if len >= depth { 0.0 } else { (depth - len) * 0.5 };
            // Along `out_of` from the far face; the hole's centre stays on
            // the axle.
            let shift = (default + step).clamp(depth * 0.5 - len, depth * 0.5);
            let lead = hole.centre - out_of * depth * 0.5 + out_of * shift;
            out.push(Offer {
                primary: (rod.id, hole.id),
                kinds: (ConnectorKind::Axle, hole.kind),
                translation: lead - leading,
                rule,
                distance: aim(&hole.stretch(), hole.owner, &pointer),
                target: hole.stretch(),
                slide: rule.freedom.slides().then_some(out_of),
                side: None,
                owner: hole.owner,
            });
        }
    }
    // A hole onto an axle where the pointer is along it, on the half-stud
    // lattice from its tip.
    for hole in &part.holes {
        for rod in &targets.rods {
            let Some(rule) = mating(hole.kind, ConnectorKind::Axle) else { continue };
            if !rod.line.parallel(hole.axis, tol) {
                continue;
            }
            let line = rod.line;
            let pointed = match pointer.sight {
                Some((eye, dir)) => nearest_to_line(&line, eye, dir),
                None => (pointer.cursor - line.start).dot(line.axis),
            };
            let pointed_at = line.at(pointed.clamp(0.0, line.len));
            let wanted = pointed + step;
            let depth = depth_of(hole.depth);
            let (lo, hi) = if line.len >= depth { (depth * 0.5, line.len - depth * 0.5) } else { (line.len * 0.5, line.len * 0.5) };
            // From the tip the axle is measured from: a lone tip's end, or
            // where its first tip is.
            let tip = if rod.lone { line.len } else { 0.0 };
            let mut k = ((lo - tip - depth * 0.5) / SLIDE_STEP).ceil() as i32;
            loop {
                let u = tip + depth * 0.5 + k as f32 * SLIDE_STEP;
                let u = if lo == hi { lo } else { u };
                if u > hi + 1e-3 {
                    break;
                }
                k += 1;
                if u < lo - 1e-3 || (u - wanted.clamp(lo, hi)).abs() > NEAR_POINTED + 1e-3 {
                    continue;
                }
                let centre = line.at(u);
                out.push(Offer {
                    primary: (hole.id, rod.id),
                    kinds: (hole.kind, ConnectorKind::Axle),
                    translation: centre - hole.centre,
                    rule,
                    distance: pointed_at.distance(pointer.cursor) + (u - wanted).abs(),
                    target: line,
                    slide: rule.freedom.slides().then_some(line.axis),
                    side: None,
                    owner: rod.owner,
                });
                if lo == hi {
                    break;
                }
            }
        }
    }
    out
}

/// Along a hole's line, the way out of it towards the builder.
fn toward<Id>(hole: &Hole<Id>, pointer: &Pointer<'_>) -> Vec3 {
    if hole.axis.dot(pointer.eye - hole.centre) < 0.0 { -hole.axis } else { hole.axis }
}

/// How far along `line` it passes nearest the line through `o` along `dir`.
fn nearest_to_line(line: &Stretch, o: Vec3, dir: Vec3) -> f32 {
    let dir = dir.normalize_or(Vec3::NEG_Y);
    let b = line.axis.dot(dir);
    let square = 1.0 - b * b;
    if square < 1e-6 {
        return (o - line.start).dot(line.axis);
    }
    let w = line.start - o;
    (b * dir.dot(w) - line.axis.dot(w)) / square
}

/// How far along a pin from where its half starts the connection graph
/// finds a hole joined to it, by the hole's own position (`Hole::at`): a
/// stud, and a little. `litor_build::connect` judges joints by that and
/// the rig is pinned to it; a seat counted here that it does not join — a
/// hole drawn from one face, its position at the mouth past the pin's tip
/// — was a part put on that the model then said was joined to nothing.
pub const PIN_JOIN: f32 = 11.0;

/// How far past an axle's tip the connection graph finds a hole on it, and
/// how far back into its part from a lone tip.
const AXLE_JOIN: f32 = 2.0;
const LONE_AXLE_JOIN: f32 = 40.0;

/// Whether the connection graph joins a hole at `at` to the pin half `line`.
fn pin_joins(line: &Stretch, at: Vec3) -> bool {
    line.along(at).is_some_and(|t| t.abs() <= PIN_JOIN + 0.01)
}

/// A hole deeper than this is deeper than a beam is thick.
pub const DEEP_HOLE: f32 = 22.0;

/// How much of a pin's half must be in a deep hole for it to be in it:
/// half of it, a stud.
pub const DEEP_HELD: f32 = PIN_HALF * 0.5;

/// Whether a deep hole — measured deeper than a beam, `depth` along its
/// line about `centre` — has the pin half `line` in it: half of the half
/// at least, however far its middle is from the half's own. A hole two
/// beams deep, flush on a collar, has its middle at the half's tip, and
/// the middle was all that the hole's being on a half was asked of.
/// `litor_build::connect` joins it the same way.
pub(crate) fn deep_hole_holds(line: &Stretch, centre: Vec3, depth: f32) -> bool {
    if depth <= DEEP_HOLE {
        return false;
    }
    line.along(centre).is_some_and(|t| (line.len).min(t + depth * 0.5) - 0f32.max(t - depth * 0.5) >= DEEP_HELD - 0.01)
}

/// Whether the half `line` is in a hole at `centre` — the connection graph
/// finds it joined by the hole's own position `at` — and is that hole's
/// pin: the middle on the half and the hole at the half, or a deep hole
/// with the half in it.
fn pin_in(line: &Stretch, centre: Vec3, at: Vec3, depth: f32) -> bool {
    (line.holds(centre, 0.5) && pin_joins(line, at)) || deep_hole_holds(line, centre, depth)
}

/// Whether the connection graph joins a hole at `at` to the axle `rod`,
/// whose line is `line` where it is.
fn axle_joins<Id>(rod: &Rod<Id>, line: &Stretch, at: Vec3) -> bool {
    line.along(at).is_some_and(|t| {
        let lo = if rod.lone { line.len - LONE_AXLE_JOIN } else { -AXLE_JOIN };
        t >= lo - 0.01 && t <= line.len + AXLE_JOIN + 0.01
    })
}

/// How many of a part's lines, moved by `by`, are in the model's: a half of
/// a pin with a hole on it, an axle once for every hole it is through, a
/// hole with a pin or an axle through it.
pub(crate) fn seated(part: &Lines<usize>, sphere: (Vec3, f32), by: Vec3, model: &Lines<u32>, tolerance: f32) -> usize {
    if part.is_empty() {
        return 0;
    }
    // Only what is within the part's reach where it is: a placement is
    // counted thousands of times a frame, and the model's lines are read
    // out as far as any placement could reach.
    let (centre, radius) = (sphere.0 + by, sphere.1);
    let near = |line: &Stretch| line.at(line.len * 0.5).distance(centre) <= radius + line.len * 0.5 + LINE;
    let model = Lines {
        holes: model.holes.iter().filter(|h| near(&h.stretch())).copied().collect(),
        halves: model.halves.iter().filter(|h| near(&h.line)).copied().collect(),
        rods: model.rods.iter().filter(|r| near(&r.line)).copied().collect(),
    };
    let model = &model;
    let halves = part
        .halves
        .iter()
        .filter(|h| {
            let line = h.line.moved(by);
            model.holes.iter().any(|o| {
                seats(ConnectorKind::Pin, o.kind).is_some() && line.parallel(o.axis, tolerance) && pin_in(&line, o.centre, o.at, o.depth)
            })
        })
        .count();
    let rods: usize = part
        .rods
        .iter()
        .map(|r| {
            let line = r.line.moved(by);
            model
                .holes
                .iter()
                .filter(|o| {
                    mating(ConnectorKind::Axle, o.kind).is_some()
                        && line.parallel(o.axis, tolerance)
                        && line.holds(o.centre, -0.5)
                        && axle_joins(r, &line, o.at)
                })
                .count()
        })
        .sum();
    let holes = part
        .holes
        .iter()
        .filter(|h| {
            let centre = h.centre + by;
            let pins = model.halves.iter().any(|o| {
                seats(h.kind, ConnectorKind::Pin).is_some() && o.line.parallel(h.axis, tolerance) && pin_in(&o.line, centre, h.at + by, h.depth)
            });
            let axles = model.rods.iter().any(|o| {
                mating(h.kind, ConnectorKind::Axle).is_some() && o.line.parallel(h.axis, tolerance) && o.line.holds(centre, -0.5) && axle_joins(o, &o.line, h.at + by)
            });
            pins || axles
        })
        .count();
    halves + rods + holes
}

/// The nearest a stretch comes to the pointer: its line from the eye, up to
/// a little past the cursor, or the cursor itself.
///
/// The cursor is where the line meets the box of the part under it. A part
/// that is hollow has more of itself further along: a cone with its cross
/// in its roof, 36 LDU in from its open end, is looked into, and a line
/// that is cut 20 LDU past the box never reaches the cross it is aimed at.
/// When the part's own faces were asked, the line runs to a little past the
/// first of them instead, if that is further.
pub(crate) fn aim(target: &Stretch, owner: Option<PartInstanceId>, pointer: &Pointer<'_>) -> f32 {
    let (a, b) = (target.start, target.end());
    match pointer.sight {
        Some((eye, dir)) => {
            let dir = dir.normalize_or(Vec3::NEG_Y);
            let mut reach = (pointer.cursor - eye).dot(dir).max(0.0) + BEAM;
            if let Some(owner) = owner {
                if let Some((_, t)) = pointer.surfaces.iter().find(|(o, _)| *o == owner) {
                    reach = reach.max(*t + BEAM);
                }
            }
            segment_distance(eye, eye + dir * reach, a, b)
        }
        None => segment_distance(pointer.cursor, pointer.cursor, a, b),
    }
}

/// Whether a stretch is looked into past what the cursor says: it begins
/// further along the line of sight than the line [`aim`] measures runs, and
/// the line passes within `within` of it all the same. These are the few
/// targets for which a part's faces are worth asking.
pub(crate) fn lies_beyond(target: &Stretch, pointer: &Pointer<'_>, within: f32) -> bool {
    let Some((eye, dir)) = pointer.sight else { return false };
    let dir = dir.normalize_or(Vec3::NEG_Y);
    let reach = (pointer.cursor - eye).dot(dir).max(0.0) + BEAM;
    let (a, b) = (target.start, target.end());
    (a - eye).dot(dir).min((b - eye).dot(dir)) > reach && segment_distance(eye, eye + dir * 4096.0, a, b) <= within
}

/// Whose targets are looked into past the cursor: each part that owns a hole,
/// a pin's half or an axle in `targets` for which [`lies_beyond`] says so,
/// once.
pub(crate) fn owners_looked_into(targets: &Lines<u32>, pointer: &Pointer<'_>, within: f32) -> Vec<PartInstanceId> {
    let mut out: Vec<PartInstanceId> = Vec::new();
    let mut see = |line: Stretch, owner: Option<PartInstanceId>| {
        if let Some(owner) = owner {
            if !out.contains(&owner) && lies_beyond(&line, pointer, within) {
                out.push(owner);
            }
        }
    };
    for h in &targets.holes {
        see(h.stretch(), h.owner);
    }
    for h in &targets.halves {
        see(h.line, h.owner);
    }
    for r in &targets.rods {
        see(r.line, r.owner);
    }
    out
}

/// The directions of the lines of `targets` the pointer is on, within
/// `within` of it: what a part turned to a line of its own is turned to.
pub(crate) fn axes_pointed_at(targets: &Lines<u32>, pointer: &Pointer<'_>, within: f32) -> Vec<Vec3> {
    let mut out = Vec::new();
    let mut see = |line: Stretch, owner: Option<PartInstanceId>| {
        if aim(&line, owner, pointer) <= within {
            out.push(line.axis);
        }
    };
    for h in &targets.holes {
        see(h.stretch(), h.owner);
    }
    for h in &targets.halves {
        see(h.line, h.owner);
    }
    for r in &targets.rods {
        see(r.line, r.owner);
    }
    out
}

/// The shortest distance between two segments.
fn segment_distance(p0: Vec3, p1: Vec3, q0: Vec3, q1: Vec3) -> f32 {
    let (d1, d2, r) = (p1 - p0, q1 - q0, p0 - q0);
    let (a, e, f) = (d1.dot(d1), d2.dot(d2), d2.dot(r));
    let (s, t) = if a <= 1e-9 && e <= 1e-9 {
        (0.0, 0.0)
    } else if a <= 1e-9 {
        (0.0, (f / e).clamp(0.0, 1.0))
    } else {
        let c = d1.dot(r);
        if e <= 1e-9 {
            ((-c / a).clamp(0.0, 1.0), 0.0)
        } else {
            let b = d1.dot(d2);
            let denom = a * e - b * b;
            let mut s = if denom > 1e-9 { ((b * f - c * e) / denom).clamp(0.0, 1.0) } else { 0.0 };
            let mut t = (b * s + f) / e;
            if t < 0.0 {
                t = 0.0;
                s = (-c / a).clamp(0.0, 1.0);
            } else if t > 1.0 {
                t = 1.0;
                s = ((b - c) / a).clamp(0.0, 1.0);
            }
            (s, t)
        }
    };
    (p0 + d1 * s).distance(q0 + d2 * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn piece(id: usize, kind: ConnectorKind, pos: Vec3, axis: Vec3) -> Piece<usize> {
        Piece { id, owner: None, kind, pos, axis, depth: 0.0, middle: 0.0 }
    }

    #[test]
    fn a_long_pin_is_one_half_at_its_collar_and_one_beyond_it() {
        // 6558: the short side from -10 to -30, the long one from -10 to 30.
        let lines = Lines::of([
            piece(0, ConnectorKind::Pin, Vec3::new(-10.0, 0.0, 0.0), Vec3::NEG_X),
            piece(1, ConnectorKind::Pin, Vec3::new(-10.0, 0.0, 0.0), Vec3::X),
            piece(2, ConnectorKind::Pin, Vec3::new(10.0, 0.0, 0.0), Vec3::X),
        ]);
        let first: Vec<bool> = lines.halves.iter().map(|h| h.first).collect();
        assert_eq!(first, vec![true, true, false]);
    }

    #[test]
    fn an_axle_is_the_stretch_between_its_tips() {
        let lines = Lines::of([
            piece(0, ConnectorKind::Axle, Vec3::new(-40.0, 6.0, 0.0), Vec3::NEG_X),
            piece(1, ConnectorKind::Axle, Vec3::new(40.0, 6.0, 0.0), Vec3::X),
        ]);
        assert_eq!(lines.rods.len(), 1);
        let rod = lines.rods[0];
        assert!(!rod.lone);
        assert!((rod.line.len - 80.0).abs() < 1e-4);
        assert!(rod.line.holds(Vec3::new(0.0, 6.0, 0.0), 0.5));
    }

    #[test]
    fn the_line_runs_to_the_first_face_of_a_hollow_part_not_to_its_box() {
        // A cross 36 LDU inside a cone open at its foot, aimed at from below
        // along a slant: the cursor is where the line meets the foot's box.
        let cross = Stretch { start: Vec3::new(0.0, 36.0, 0.0), axis: Vec3::Y, len: 8.0 };
        let eye = Vec3::new(70.0, -160.0, 110.0);
        let at = Vec3::new(0.0, 38.0, 0.0);
        let dir = (at - eye).normalize();
        let cursor = eye + dir * ((0.0 - eye.y) / dir.y);
        let owner = PartInstanceId(7);
        let pointer = |surfaces: &'static [(PartInstanceId, f32)]| Pointer { cursor, eye, sight: Some((eye, dir)), slide: 0, axis_tolerance: 0.99, surfaces };
        let plain = pointer(&[]);
        assert!(aim(&cross, Some(owner), &plain) > 10.0, "the line is cut 20 LDU past the box: {}", aim(&cross, Some(owner), &plain));
        assert!(lies_beyond(&cross, &plain, 16.0), "so it is looked into");
        let seen = [(owner, (at - eye).length() - 2.0)];
        let into = Pointer { surfaces: &seen, ..plain };
        assert!(aim(&cross, Some(owner), &into) < 0.01, "to the first face and 20 past it it is on the line");
        // Another part's, or none, is as it was.
        assert!(aim(&cross, Some(PartInstanceId(8)), &into) > 10.0);
        assert!(aim(&cross, None, &into) > 10.0);
        // What is at the cursor is not looked into.
        let near = Stretch { start: cursor - Vec3::Y * 4.0, axis: Vec3::Y, len: 8.0 };
        assert!(!lies_beyond(&near, &plain, 16.0));
    }

    #[test]
    fn segments_measure_their_nearest_points() {
        let d = segment_distance(Vec3::ZERO, Vec3::X * 10.0, Vec3::new(5.0, 3.0, -5.0), Vec3::new(5.0, 3.0, 5.0));
        assert!((d - 3.0).abs() < 1e-5);
        let d = segment_distance(Vec3::ZERO, Vec3::X * 10.0, Vec3::new(14.0, 3.0, 0.0), Vec3::new(20.0, 3.0, 0.0));
        assert!((d - 5.0).abs() < 1e-5);
    }
}
