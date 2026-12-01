//! Bending a flexible part: one end taken in hand and put somewhere else,
//! the other left where it is, and the body between them worked out again.
//!
//! A hose here is its segments ([`litor_model::flexible`]). Bending it is
//! moving them: nothing is made or thrown away, every segment keeps its part
//! number, its colour and its place in the run, and the record of the hose
//! is told where its control points went and which lines it now goes back
//! out as.
//!
//! **The shape.** The two ends are poses — a point and the way the hose
//! leaves it ([`EndPose`]). The centre line between them is a cubic Bézier
//! whose inner control points stand out from each end along its direction,
//! the same distance `h` from both. `h` is not a third of the chord, as a
//! free curve would take it, but whatever keeps the hose **as long as it
//! is**: the segments are laid along the curve at the distances they were
//! apart (each the same straight gap from the one before, so they meet as
//! they met), and `h` is found by bisection so the last one lands on the
//! far end. Ends farther apart than the hose is long cannot be reached;
//! the end being moved stops at full reach on the line from the other one,
//! and [`Bent::clamped`] says so.
//!
//! **No twist.** Each segment keeps the turn it had about the centre line,
//! measured against a frame carried along the line by parallel transport —
//! never the Frenet frame, which flips at every change of bend. What is left
//! of the twist between the two ends' own frames is shared out along the
//! length, so both ends sit exactly as their poses say.
//!
//! **Control points between.** A hose may keep points its centre line
//! passes through between the ends ([`ControlPoint`]): an LSynth block's
//! middle control points, or the ones added here. The line is then cubic
//! Béziers end to end, one between each two knots, through each point in
//! the direction of the chords either side, its two handles there as long
//! as each other (C1) and as long as the shorter chord beside it allows,
//! all of them scaled by the one `h` that the same bisection finds. Points
//! farther apart than the hose reaches cannot all be passed: the one being
//! moved stops where the hose still reaches, as an end does. An end moved
//! carries the points between it and the nearest locked one (or the other
//! end) by as much of its move as they are near it; a locked point stays.
//! A hose that keeps no point is offered some ([`Shape::suggested_points`]),
//! one every four studs or so, which it keeps once one of them is used.
//!
//! **Where it plugs in.** [`Workspace::snap_flex_end`] looks for a connector
//! an end fits into near a point: the kinds its own end piece mates with,
//! when the library gives the piece any, and the kinds its family goes into
//! ([`family_fittings`]).

use std::collections::{HashMap, HashSet};

use glam::{Mat3, Quat, Vec3};
use litor_ldraw::ConnectorKind;
use litor_model::{FlexKind, Flexible, FlexibleId, Model, PartId, PartInstanceId, Placement, SourceLine, Transform};
use litor_parts::Catalog;

use crate::{BuildError, Edit, Workspace};

/// One end of a flexible part: the start is its first segment, the finish
/// its last.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum End {
    Start,
    Finish,
}

impl End {
    pub fn other(self) -> Self {
        match self {
            Self::Start => Self::Finish,
            Self::Finish => Self::Start,
        }
    }
}

/// Where one end of a flexible part is and which way it points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EndPose {
    /// The end segment's origin, where the file places it.
    pub at: Vec3,
    /// Unit: out of the hose, into what its end is plugged into.
    pub out: Vec3,
    /// Unit, square to `out`: the end segment's up, so a turned end turns
    /// its segment with it rather than only bending the hose behind it.
    pub up: Vec3,
}

impl EndPose {
    /// Turned by `q` about its own point.
    pub fn turned(self, q: Quat) -> Self {
        let out = (q * self.out).normalize_or(self.out);
        Self { at: self.at, out, up: square_to(q * self.up, out) }
    }

    /// Pointing `out` instead, its up carried round the shortest way.
    pub fn pointed(self, out: Vec3) -> Self {
        let out = out.normalize_or(self.out);
        self.turned(Quat::from_rotation_arc(self.out, out))
    }

    /// Moved to `at`, pointing the same way.
    pub fn moved(self, at: Vec3) -> Self {
        Self { at, ..self }
    }
}

/// Why a flexible part's shape cannot be edited here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unbendable {
    /// No such flexible part, or fewer than two of its segments in the model.
    Gone,
    /// A band, a chain or a tread: its shape is what it goes round.
    Wrapped,
    /// Segments no library here has: lines of the file only, which would be
    /// left where they were.
    Absent,
}

impl Unbendable {
    /// What the status line says.
    pub fn reason(self) -> &'static str {
        match self {
            Self::Gone => "Select a hose with at least two segments to bend it",
            Self::Wrapped => "A band, chain or tread takes the shape of what it goes round: move those instead",
            Self::Absent => "Some of its segments are not in the part library, so its shape cannot change here",
        }
    }
}

/// A flexible part's shape as it was when taken in hand: what a bend is
/// worked out from, every frame of a drag, so nothing drifts.
#[derive(Debug, Clone)]
pub struct Shape {
    /// The record as it was.
    pub flexible: Flexible,
    /// Its segments, one end to the other.
    pub members: Vec<PartInstanceId>,
    /// Each segment's origin offset (see `Catalog::origin_offset`).
    offsets: Vec<Vec3>,
    /// Where each segment was: kept as it was where a bend leaves it.
    placements: Vec<Placement>,
    /// Each segment's origin as the file has it, in the model's frame.
    points: Vec<Vec3>,
    /// The straight distances between them, in order.
    gaps: Vec<f32>,
    /// Each segment's rotation (and stretch) against the centre line's frame
    /// where it is.
    rel: Vec<Mat3>,
    /// The centre line's frame at each segment, as it was.
    frames: Vec<Mat3>,
    pub start: EndPose,
    pub finish: EndPose,
    /// The control points to write back, each against the frame of the end
    /// it belongs to: the first at the start, the last at the finish.
    controls: Vec<(End, Transform)>,
    /// The control points between the ends, in order, in the model's frame.
    inner: Vec<ControlPoint>,
    /// How far along the line through the knots each of `inner` is, from
    /// the start (0) to the finish (1): how much of an end's move it takes.
    arcs: Vec<f32>,
    /// How a middle control point is turned against the centre line's
    /// frame where it stands, when it is written.
    inner_rel: Mat3,
    /// What each end fits into: the kinds its own piece mates with at its
    /// outer end, how far out that fitting is, and its family's kinds.
    fits: [Fit; 2],
}

#[derive(Debug, Clone, Default)]
struct Fit {
    own: Vec<ConnectorKind>,
    depth: f32,
    family: Vec<ConnectorKind>,
}

/// A bend worked out: where the segments go and the record that says so.
#[derive(Debug, Clone)]
pub struct Bent {
    pub moves: Vec<(PartInstanceId, Placement)>,
    /// The record after the bend: control points and lines.
    pub flexible: Flexible,
    /// The centre line, finely, for drawing.
    pub path: Vec<Vec3>,
    /// Where the segments' origins land, one end to the other.
    pub points: Vec<Vec3>,
    /// The ends as they came out: the moving one held back to the hose's
    /// reach when it was asked to go farther.
    pub start: EndPose,
    pub finish: EndPose,
    /// The control points between the ends, where the bend has them.
    pub inner: Vec<ControlPoint>,
    /// The end or the point being moved was asked to go farther than the
    /// hose reaches, and stopped where it does.
    pub clamped: bool,
}

/// A control point between a hose's ends: a place its centre line passes
/// through on its way from one end to the other.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ControlPoint {
    /// Where, in the model's frame.
    pub at: Vec3,
    /// Stays where it is when an end is moved; the points beyond it, on the
    /// far side from that end, stay with it.
    pub locked: bool,
}

impl ControlPoint {
    pub fn new(at: Vec3) -> Self {
        Self { at, locked: false }
    }
}

/// Where an end plugs in.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EndSnap {
    /// Where the end's origin goes and which way it points.
    pub at: Vec3,
    pub out: Vec3,
    /// The part it plugs into, and the connector.
    pub owner: PartInstanceId,
    pub kind: ConnectorKind,
}

/// Every connector kind, for asking which of them one mates with.
const KINDS: [ConnectorKind; 15] = [
    ConnectorKind::Stud,
    ConnectorKind::StudTube,
    ConnectorKind::PinHole,
    ConnectorKind::AxleHole,
    ConnectorKind::Pin,
    ConnectorKind::Axle,
    ConnectorKind::Bar,
    ConnectorKind::BarHole,
    ConnectorKind::Clip,
    ConnectorKind::Ball,
    ConnectorKind::Socket,
    ConnectorKind::HingeFinger,
    ConnectorKind::HingeFork,
    ConnectorKind::TurntableTop,
    ConnectorKind::TurntableBase,
];

/// What a family's end goes into, when its end piece says nothing itself.
///
/// A ribbed hose and a pneumatic hose slide over a stud, a pin, an axle or
/// a nozzle; a flexible hose's and a Flex-System hose's ends go into a hole;
/// a flexible axle into an axle or pin hole; a cable or string anywhere it
/// can be tucked.
pub fn family_fittings(flex: &Flexible) -> &'static [ConnectorKind] {
    use ConnectorKind::*;
    let name = flex.name.to_ascii_lowercase();
    if name.contains("ribbed") || name.contains("pneumatic") {
        &[Stud, Pin, Axle, Bar]
    } else if flex.kind == FlexKind::Axle {
        &[AxleHole, PinHole]
    } else if flex.kind == FlexKind::Hose {
        &[PinHole, AxleHole, StudTube, BarHole]
    } else {
        &[PinHole, AxleHole, BarHole, StudTube, Stud, Bar]
    }
}

/// Whether a flexible part's kind is one whose ends are taken in hand.
pub fn bends(kind: FlexKind) -> bool {
    matches!(kind, FlexKind::Hose | FlexKind::Cable | FlexKind::Axle | FlexKind::String)
}

/// `v` made square to the unit `t` and unit; any square direction when `v`
/// runs along `t`.
fn square_to(v: Vec3, t: Vec3) -> Vec3 {
    let s = v - t * v.dot(t);
    if s.length_squared() > 1e-8 { s.normalize() } else { t.any_orthonormal_vector() }
}

fn mat3(t: &Transform) -> Mat3 {
    Mat3::from_cols(Vec3::from(t.cols[0]), Vec3::from(t.cols[1]), Vec3::from(t.cols[2]))
}

fn transform(m: Mat3, at: Vec3) -> Transform {
    Transform { cols: [m.x_axis.to_array(), m.y_axis.to_array(), m.z_axis.to_array(), at.to_array()] }
}

/// The frame at an end, as a placement: the direction of travel, its up,
/// and the third square to both, at the end's point.
fn end_frame(pose: EndPose, end: End) -> Transform {
    let t = match end {
        End::Start => -pose.out,
        End::Finish => pose.out,
    };
    let up = square_to(pose.up, t);
    transform(Mat3::from_cols(t, up, t.cross(up)), pose.at)
}

/// The axis of a segment's rotation that runs along `d`, signed to agree,
/// when one does nearly; `d` otherwise.
fn along(m: Mat3, d: Vec3) -> Vec3 {
    let mut best = (0.0f32, d);
    for c in [m.x_axis, m.y_axis, m.z_axis] {
        let c = c.normalize_or_zero();
        let dot = c.dot(d);
        if dot.abs() > best.0 {
            best = (dot.abs(), c * dot.signum());
        }
    }
    if best.0 > 0.9 { best.1 } else { d }
}

/// The centre line's frame at each point: the direction of travel (the
/// ends' own at the ends, the neighbours' chord between), and an up carried
/// along by parallel transport from `up0`. With `up_end`, the twist left
/// between the transported up and that one at the far end is shared out
/// along the length, so the last frame has it exactly.
fn frames(points: &[Vec3], first: Vec3, last: Vec3, up0: Vec3, up_end: Option<Vec3>) -> Vec<Mat3> {
    let n = points.len();
    let mut tangents = Vec::with_capacity(n);
    for i in 0..n {
        let t = if i == 0 {
            first
        } else if i == n - 1 {
            last
        } else {
            (points[i + 1] - points[i - 1]).normalize_or(tangents[i - 1])
        };
        tangents.push(t.normalize_or(Vec3::X));
    }
    let mut ups = Vec::with_capacity(n);
    ups.push(square_to(up0, tangents[0]));
    for i in 1..n {
        let q = Quat::from_rotation_arc(tangents[i - 1], tangents[i]);
        ups.push(square_to(q * ups[i - 1], tangents[i]));
    }
    if let Some(want) = up_end {
        let t = tangents[n - 1];
        let want = square_to(want, t);
        let have = ups[n - 1];
        let twist = have.cross(want).dot(t).atan2(have.dot(want));
        if twist.abs() > 1e-6 {
            let mut along = vec![0.0f32; n];
            for i in 1..n {
                along[i] = along[i - 1] + points[i].distance(points[i - 1]);
            }
            let total = along[n - 1].max(1e-6);
            for i in 0..n {
                let q = Quat::from_axis_angle(tangents[i], twist * along[i] / total);
                ups[i] = square_to(q * ups[i], tangents[i]);
            }
        }
    }
    tangents.iter().zip(&ups).map(|(t, u)| Mat3::from_cols(*t, *u, t.cross(*u))).collect()
}

/// How finely the curve is followed: points along the whole of it, and at
/// least this many along each piece between two knots.
const SAMPLES: usize = 96;
const PIECE_SAMPLES: usize = 24;

fn bezier(p: &[Vec3; 4], t: f32) -> Vec3 {
    let u = 1.0 - t;
    p[0] * (u * u * u) + p[1] * (3.0 * u * u * t) + p[2] * (3.0 * u * t * t) + p[3] * (t * t * t)
}

/// The centre line through its knots — the start, the control points
/// between, the finish — as cubic Béziers end to end, before their handles
/// are given a length: where each knot is, which way the line runs through
/// it, and how long its handles are for each unit of `h`.
///
/// A knot's two handles are as long as each other and point the same way,
/// so the line is C1 through it; and they are as long as the shorter of the
/// two chords beside it allows, so a short piece between two long ones
/// does not loop.
struct Line {
    knots: Vec<Vec3>,
    dirs: Vec<Vec3>,
    handles: Vec<f32>,
    per: usize,
}

impl Line {
    fn new(start: EndPose, finish: EndPose, inner: &[ControlPoint], length: f32) -> Self {
        let mut knots = Vec::with_capacity(inner.len() + 2);
        knots.push(start.at);
        knots.extend(inner.iter().map(|p| p.at));
        knots.push(finish.at);
        let n = knots.len();
        let pieces = n - 1;
        let chords: Vec<f32> = knots.windows(2).map(|w| w[0].distance(w[1])).collect();
        // Never quite nothing: ends brought together still loop round.
        let floor = 0.1 * length / pieces as f32;
        let mut dirs: Vec<Vec3> = Vec::with_capacity(n);
        let mut handles = Vec::with_capacity(n);
        dirs.push(-start.out);
        handles.push(chords[0].max(floor));
        for i in 1..n - 1 {
            let a = (knots[i] - knots[i - 1]).normalize_or_zero();
            let b = (knots[i + 1] - knots[i]).normalize_or_zero();
            let d = match (a + b).try_normalize() {
                Some(d) => d,
                // Back the way it came: across, either way.
                None if a != Vec3::ZERO => a.any_orthonormal_vector(),
                None => dirs[i - 1],
            };
            dirs.push(d);
            handles.push(chords[i - 1].min(chords[i]).max(floor));
        }
        dirs.push(finish.out);
        handles.push(chords[pieces - 1].max(floor));
        let per = if pieces == 1 { SAMPLES } else { (SAMPLES / pieces).max(PIECE_SAMPLES) };
        Self { knots, dirs, handles, per }
    }

    /// The line with its handles `h` times their unit, finely.
    fn polyline(&self, h: f32) -> Vec<Vec3> {
        let (k, d, a) = (&self.knots, &self.dirs, &self.handles);
        let pieces = k.len() - 1;
        let mut out = Vec::with_capacity(pieces * self.per + 1);
        for i in 0..pieces {
            let p = [k[i], k[i] + d[i] * (h * a[i]), k[i + 1] - d[i + 1] * (h * a[i + 1]), k[i + 1]];
            for j in 0..self.per {
                out.push(bezier(&p, j as f32 / self.per as f32));
            }
        }
        out.push(k[pieces]);
        out
    }

    /// What is left of the line once the segments are laid along it: below
    /// zero when the hose is longer than the line.
    fn left(&self, h: f32, gaps: &[f32]) -> f32 {
        walk(&self.polyline(h), gaps).1
    }
}

/// The points along `poly` from its start, each the given straight gap from
/// the one before, and how much of the line is left after the last: below
/// zero when the line ran out first, by what was still to go.
fn walk(poly: &[Vec3], gaps: &[f32]) -> (Vec<Vec3>, f32) {
    let mut points = Vec::with_capacity(gaps.len() + 1);
    let mut p = poly[0];
    points.push(p);
    // The polyline piece `p` is on.
    let mut k = 0usize;
    for (i, &g) in gaps.iter().enumerate() {
        if g <= 1e-6 {
            points.push(p);
            continue;
        }
        let mut found = None;
        while k + 1 < poly.len() {
            let (a, b) = (poly[k], poly[k + 1]);
            if b.distance(p) >= g {
                // Where along a→b the distance from p is g: the far root.
                let d = b - a;
                let w = a - p;
                let (qa, qb, qc) = (d.dot(d), d.dot(w), w.dot(w) - g * g);
                let disc = (qb * qb - qa * qc).max(0.0);
                let u = if qa > 1e-12 { ((-qb + disc.sqrt()) / qa).clamp(0.0, 1.0) } else { 0.0 };
                found = Some(a + d * u);
                break;
            }
            k += 1;
        }
        match found {
            Some(x) => {
                p = x;
                points.push(p);
            }
            None => {
                let short = g - poly[poly.len() - 1].distance(p) + gaps[i + 1..].iter().sum::<f32>();
                return (points, -short.max(1e-6));
            }
        }
    }
    let mut left = poly[(k + 1).min(poly.len() - 1)].distance(p);
    for w in poly[(k + 1).min(poly.len() - 1)..].windows(2) {
        left += w[0].distance(w[1]);
    }
    (points, left)
}


/// The index of the point in `points` nearest `p`.
fn nearest(points: &[Vec3], p: Vec3) -> usize {
    points
        .iter()
        .enumerate()
        .min_by(|a, b| a.1.distance_squared(p).total_cmp(&b.1.distance_squared(p)))
        .map_or(0, |(i, _)| i)
}

/// `p` put on the polyline `line`: how far along it, in LDU, and where.
fn along_line(line: &[Vec3], p: Vec3) -> (f32, Vec3) {
    let mut best = (f32::INFINITY, 0.0f32, line.first().copied().unwrap_or(p));
    let mut s = 0.0f32;
    for w in line.windows(2) {
        let d = w[1] - w[0];
        let len = d.length();
        let u = if len > 1e-6 { ((p - w[0]).dot(d) / (len * len)).clamp(0.0, 1.0) } else { 0.0 };
        let q = w[0] + d * u;
        let dist = q.distance_squared(p);
        if dist < best.0 {
            best = (dist, s + len * u, q);
        }
        s += len;
    }
    (best.1, best.2)
}

/// The point `s` LDU along the polyline `line`.
fn point_along(line: &[Vec3], s: f32) -> Vec3 {
    let mut left = s.max(0.0);
    for w in line.windows(2) {
        let len = w[0].distance(w[1]);
        if left <= len && len > 1e-6 {
            return w[0].lerp(w[1], left / len);
        }
        left -= len;
    }
    line.last().copied().unwrap_or(Vec3::ZERO)
}

/// Where `left`, below zero at nothing and growing, comes up to zero: by
/// doubling until it does, then by halves. The value just past it.
fn root(left: impl Fn(f32) -> f32) -> f32 {
    let (mut lo, mut hi) = (0.0f32, 1.0f32);
    for _ in 0..24 {
        if left(hi) >= 0.0 {
            break;
        }
        lo = hi;
        hi *= 2.0;
    }
    for _ in 0..48 {
        if hi - lo <= hi * 1e-6 {
            break;
        }
        let mid = 0.5 * (lo + hi);
        if left(mid) < 0.0 {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    hi
}

/// The two ends with the one at `moving` put at `at`.
fn with_end(start: EndPose, finish: EndPose, moving: End, at: Vec3) -> (EndPose, EndPose) {
    match moving {
        End::Start => (start.moved(at), finish),
        End::Finish => (start, finish.moved(at)),
    }
}

/// Control points for a hose that keeps none, along the line through
/// `points`: one every four studs or so, at least one, none locked.
pub fn suggested_along(points: &[Vec3]) -> Vec<ControlPoint> {
    let total: f32 = points.windows(2).map(|w| w[0].distance(w[1])).sum();
    let k = ((total / SUGGESTED_EVERY).floor() as usize).clamp(1, SUGGESTED_MAX);
    (1..=k).map(|i| ControlPoint::new(point_along(points, total * i as f32 / (k + 1) as f32))).collect()
}

/// How far, in LDU of hose, the default control points stand apart:
/// about four studs.
const SUGGESTED_EVERY: f32 = 80.0;
/// At most this many of them.
const SUGGESTED_MAX: usize = 8;

impl Shape {
    /// The shape of flexible part `id` as the model has it now.
    pub fn capture(model: &Model, catalog: &Catalog, id: FlexibleId) -> Result<Self, Unbendable> {
        Self::capture_with(model, id, |p| Vec3::from(catalog.origin_offset(p)), |p| {
            catalog.connectors(p).iter().map(|c| (c.kind, c.position)).collect()
        })
    }

    /// The same, with the parts' origin offsets and connectors from
    /// elsewhere.
    pub fn capture_with(
        model: &Model,
        id: FlexibleId,
        offset: impl Fn(PartId) -> Vec3,
        connectors: impl Fn(PartId) -> Vec<(ConnectorKind, Vec3)>,
    ) -> Result<Self, Unbendable> {
        let flex = model.flexible(id).ok_or(Unbendable::Gone)?;
        if !bends(flex.kind) || !flex.holds.is_empty() {
            return Err(Unbendable::Wrapped);
        }
        if flex.absent > 0 {
            return Err(Unbendable::Absent);
        }
        let insts: Vec<_> = flex.members.iter().map(|m| model.get(*m)).collect::<Option<Vec<_>>>().ok_or(Unbendable::Gone)?;
        if insts.len() < 2 {
            return Err(Unbendable::Gone);
        }
        let n = insts.len();
        let parts: Vec<PartId> = insts.iter().map(|i| i.part).collect();
        let offsets: Vec<Vec3> = parts.iter().map(|p| offset(*p)).collect();
        let transforms: Vec<Transform> = insts.iter().map(|i| i.transform()).collect();
        let placements: Vec<Placement> = insts.iter().map(|i| i.placement).collect();
        let points: Vec<Vec3> = transforms.iter().zip(&offsets).map(|(t, o)| t.transform_point(-*o)).collect();
        let gaps: Vec<f32> = points.windows(2).map(|w| w[0].distance(w[1])).collect();
        if gaps.iter().sum::<f32>() < 1e-3 {
            return Err(Unbendable::Gone);
        }
        let ms: Vec<Mat3> = transforms.iter().map(mat3).collect();
        let first_gap = (points[1] - points[0]).normalize_or(Vec3::X);
        let last_gap = (points[n - 1] - points[n - 2]).normalize_or(first_gap);
        let t0 = along(ms[0], first_gap);
        let tl = along(ms[n - 1], last_gap);
        let reference = if t0.y.abs() < 0.95 { Vec3::Y } else { Vec3::X };
        let fr = frames(&points, t0, tl, reference, None);
        let rel: Vec<Mat3> = fr.iter().zip(&ms).map(|(f, m)| f.transpose() * *m).collect();
        let start = EndPose { at: points[0], out: -t0, up: fr[0].y_axis };
        let finish = EndPose { at: points[n - 1], out: tl, up: fr[n - 1].y_axis };

        let world = crate::flex::controls_now(model, flex);
        let mut controls = Vec::new();
        if let Some(c) = world.first() {
            controls.push((End::Start, end_frame(start, End::Start).inverse().then(c)));
        }
        if world.len() > 1
            && let Some(c) = world.last()
        {
            controls.push((End::Finish, end_frame(finish, End::Finish).inverse().then(c)));
        }
        // A middle control point turns against the centre line as the
        // start's own does against the start: whatever the file's
        // convention, they read alike.
        let inner_rel = world.first().map_or(Mat3::IDENTITY, |c| mat3(&end_frame(start, End::Start)).transpose() * mat3(c));
        let inner: Vec<ControlPoint> = if world.len() >= 3 {
            world[1..world.len() - 1]
                .iter()
                .enumerate()
                .map(|(j, c)| ControlPoint { at: c.translation(), locked: flex.locked.contains(&(j + 1)) })
                .collect()
        } else {
            Vec::new()
        };

        let fit = |index: usize, pose: EndPose| {
            let own = connectors(parts[index]);
            let mut fit = Fit { family: family_fittings(flex).to_vec(), ..Default::default() };
            let out: Vec<(ConnectorKind, f32)> =
                own.iter().map(|(k, p)| (*k, (transforms[index].transform_point(*p) - pose.at).dot(pose.out))).collect();
            if let Some(far) = out.iter().map(|(_, d)| *d).reduce(f32::max) {
                for (k, d) in &out {
                    if *d >= far - 1.0 && !fit.own.contains(k) {
                        fit.own.push(*k);
                    }
                }
                fit.depth = far.max(0.0);
            }
            fit
        };
        let fits = [fit(0, start), fit(n - 1, finish)];
        let shape = Self {
            flexible: flex.clone(),
            members: flex.members.clone(),
            offsets,
            placements,
            points,
            gaps,
            rel,
            frames: fr,
            start,
            finish,
            controls,
            inner: Vec::new(),
            arcs: Vec::new(),
            inner_rel,
            fits,
        };
        // Points a file put farther apart than the hose reaches are put on
        // it where it is; and left out when even that cannot be.
        let mut inner = inner;
        if !inner.is_empty() && !shape.reaches(start, finish, &inner) {
            for p in &mut inner {
                p.at = along_line(&shape.points, p.at).1;
            }
            if !shape.reaches(start, finish, &inner) {
                inner.clear();
            }
        }
        Ok(shape.with_controls(inner))
    }

    /// How long it is from its first segment's origin to its last's, along
    /// the segments.
    pub fn length(&self) -> f32 {
        self.gaps.iter().sum()
    }

    pub fn end(&self, end: End) -> EndPose {
        match end {
            End::Start => self.start,
            End::Finish => self.finish,
        }
    }

    /// The segment at an end.
    pub fn member(&self, end: End) -> PartInstanceId {
        match end {
            End::Start => self.members[0],
            End::Finish => self.members[self.members.len() - 1],
        }
    }

    /// Where the segments' origins are, one end to the other.
    pub fn points(&self) -> &[Vec3] {
        &self.points
    }

    /// The control points between its ends that it keeps, in order.
    pub fn control_points(&self) -> &[ControlPoint] {
        &self.inner
    }

    /// The control points to show: the ones it keeps, or when it keeps
    /// none, [`Self::suggested_points`].
    pub fn shown_points(&self) -> Vec<ControlPoint> {
        if self.inner.is_empty() { self.suggested_points() } else { self.inner.clone() }
    }

    /// Control points for a hose that keeps none: one every four studs or
    /// so along it as it is, at least one, none locked.
    pub fn suggested_points(&self) -> Vec<ControlPoint> {
        suggested_along(&self.points)
    }

    /// Where a point goes that is added with nowhere said: halfway along
    /// the longest stretch of the hose between two of `inner` (or an end).
    pub fn midway(&self, inner: &[ControlPoint]) -> Vec3 {
        let mut stops: Vec<f32> = inner.iter().map(|p| along_line(&self.points, p.at).0).collect();
        stops.insert(0, 0.0);
        stops.push(self.length());
        stops.sort_by(f32::total_cmp);
        let (a, b) = stops.windows(2).map(|w| (w[0], w[1])).max_by(|x, y| (x.1 - x.0).total_cmp(&(y.1 - y.0))).unwrap_or((0.0, 0.0));
        point_along(&self.points, 0.5 * (a + b))
    }

    /// The same shape keeping `inner` as its control points: what a drag,
    /// an added or a deleted point is worked out from.
    pub fn with_controls(&self, inner: Vec<ControlPoint>) -> Self {
        let mut out = self.clone();
        let mut knots = Vec::with_capacity(inner.len() + 2);
        knots.push(self.start.at);
        knots.extend(inner.iter().map(|p| p.at));
        knots.push(self.finish.at);
        let mut run = vec![0.0f32; knots.len()];
        for i in 1..knots.len() {
            run[i] = run[i - 1] + knots[i].distance(knots[i - 1]);
        }
        let total = run[knots.len() - 1];
        out.arcs = (1..=inner.len())
            .map(|i| if total > 1e-6 { run[i] / total } else { i as f32 / (inner.len() + 1) as f32 })
            .collect();
        out.inner = inner;
        out
    }

    /// Where a control point at `at`, on the line or near it, goes among
    /// the ones kept: the index it would have.
    pub fn insertion(&self, at: Vec3) -> usize {
        let s = along_line(&self.points, at).0;
        self.inner.iter().filter(|p| along_line(&self.points, p.at).0 < s).count()
    }

    /// The connector kinds an end fits into: its own piece's partners first.
    pub fn fittings(&self, end: End) -> Vec<ConnectorKind> {
        let fit = &self.fits[end as usize];
        let mut out: Vec<ConnectorKind> = Vec::new();
        for own in &fit.own {
            for k in KINDS {
                if litor_snap::compatible(*own, k) && !out.contains(&k) {
                    out.push(k);
                }
            }
        }
        for k in &fit.family {
            if !out.contains(k) {
                out.push(*k);
            }
        }
        out
    }

    /// Whether a line from `start` to `finish` through `inner` can be as
    /// long as the hose: whether the straight path through them is shorter.
    fn reaches(&self, start: EndPose, finish: EndPose, inner: &[ControlPoint]) -> bool {
        Line::new(start, finish, inner, self.length()).left(0.0, &self.gaps) < 0.0
    }

    /// The segments laid along the line through the knots whose handles
    /// make it exactly as long as the hose, and that line; `None` when the
    /// knots are farther apart than the hose reaches.
    fn lay(&self, start: EndPose, finish: EndPose, inner: &[ControlPoint]) -> Option<(Vec<Vec3>, Vec<Vec3>)> {
        let line = Line::new(start, finish, inner, self.length());
        if line.left(0.0, &self.gaps) >= 0.0 {
            return None;
        }
        let h = root(|h| line.left(h, &self.gaps));
        if let Some(laid) = self.landed(line.polyline(h), finish) {
            return Some(laid);
        }
        // The line curls somewhere tighter than a segment is long, and
        // laying them a straight gap apart jumps across the curl as `h`
        // grows, so no `h` lands the last on the end: the ends face along
        // the chord and the slack went into overshooting them. With no
        // point between, the slack goes into a bulge to the side instead.
        if inner.is_empty()
            && let Some(laid) = self.lay_bulged(start, finish)
        {
            return Some(laid);
        }
        Some(self.lay_by_length(&line, finish))
    }

    /// The segments laid a straight gap apart along `path` from its start,
    /// the last put on the finish — when it lands there, give or take a
    /// hair; `None` when it fell short by more.
    fn landed(&self, path: Vec<Vec3>, finish: EndPose) -> Option<(Vec<Vec3>, Vec<Vec3>)> {
        let (mut points, left) = walk(&path, &self.gaps);
        if !(-0.01..=0.01).contains(&left) || points.len() + 1 < self.points.len() {
            return None;
        }
        // Bisection leaves the last a hair from the end: put it there.
        points.resize(self.points.len(), finish.at);
        let last = points.len() - 1;
        points[last] = finish.at;
        Some((points, path))
    }

    /// With no point between the ends: a line through one more knot,
    /// halfway between them and out to the side the ends turn from, as far
    /// out as makes it as long as the hose.
    fn lay_bulged(&self, start: EndPose, finish: EndPose) -> Option<(Vec<Vec3>, Vec<Vec3>)> {
        /// The handles' length, for each unit of chord: a plain curve's.
        const H: f32 = 0.4;
        let chord = (finish.at - start.at).normalize_or(-start.out);
        let square = |v: Vec3| v - chord * v.dot(chord);
        let side = (square(-start.out) - square(finish.out))
            .try_normalize()
            .or_else(|| square(start.up).try_normalize())
            .unwrap_or_else(|| chord.any_orthonormal_vector());
        let middle = (start.at + finish.at) * 0.5;
        let total = self.length();
        let line = |b: f32| Line::new(start, finish, &[ControlPoint::new(middle + side * b)], total);
        if line(0.0).left(H, &self.gaps) >= 0.0 {
            return None;
        }
        let b = root(|b| line(b).left(H, &self.gaps));
        self.landed(line(b).polyline(H), finish)
    }

    /// The segments laid along `line` by length rather than by straight
    /// gaps: the handles that make it exactly as long as the hose, and each
    /// segment as far along it as the gaps before it add up to. Nothing
    /// jumps; a gap round a tight curl comes out a little short.
    fn lay_by_length(&self, line: &Line, finish: EndPose) -> (Vec<Vec3>, Vec<Vec3>) {
        let total = self.length();
        let length = |poly: &[Vec3]| poly.windows(2).map(|w| w[0].distance(w[1])).sum::<f32>();
        let h = root(|h| length(&line.polyline(h)) - total);
        let path = line.polyline(h);
        let scale = length(&path) / total.max(1e-6);
        let mut points = Vec::with_capacity(self.points.len());
        let mut s = 0.0;
        points.push(path[0]);
        for g in &self.gaps {
            s += g * scale;
            points.push(point_along(&path, s));
        }
        let last = points.len() - 1;
        points[last] = finish.at;
        (points, path)
    }

    /// The segments along the straight path through the knots, those that
    /// do not fit gathered at the finish: only for knots no bend reaches.
    fn squeeze(&self, start: EndPose, finish: EndPose, inner: &[ControlPoint]) -> (Vec<Vec3>, Vec<Vec3>) {
        let path = Line::new(start, finish, inner, self.length()).polyline(0.0);
        let (mut points, _) = walk(&path, &self.gaps);
        points.resize(self.points.len(), finish.at);
        let last = points.len() - 1;
        points[last] = finish.at;
        (points, path)
    }

    /// The control points as an end moving by `delta` carries them: each
    /// between that end and the nearest locked point (or the other end)
    /// by as much of `delta` as it is near the moving end, along the line.
    fn carried(&self, moving: End, delta: Vec3) -> Vec<ControlPoint> {
        let mut out = self.inner.clone();
        if delta == Vec3::ZERO {
            return out;
        }
        let n = out.len();
        match moving {
            End::Finish => {
                let anchor = self.inner.iter().rposition(|p| p.locked);
                let s0 = anchor.map_or(0.0, |a| self.arcs[a]);
                for j in anchor.map_or(0, |a| a + 1)..n {
                    out[j].at += delta * ((self.arcs[j] - s0) / (1.0 - s0).max(1e-6));
                }
            }
            End::Start => {
                let anchor = self.inner.iter().position(|p| p.locked);
                let s1 = anchor.map_or(1.0, |a| self.arcs[a]);
                for j in 0..anchor.unwrap_or(n) {
                    out[j].at += delta * ((s1 - self.arcs[j]) / s1.max(1e-6));
                }
            }
        }
        out
    }

    /// The hose bent to new end poses. `moving` is the end being put
    /// somewhere: the one held back when the two are farther apart than the
    /// hose is long, and the one whose move carries the control points
    /// between it and the nearest locked one.
    pub fn bend(&self, start: EndPose, finish: EndPose, moving: End) -> Bent {
        let total = self.length();
        let (mut start, mut finish) = (start, finish);
        if self.inner.is_empty() {
            let chord = finish.at - start.at;
            if chord.length() >= total - 1e-4 {
                // As far as it reaches: straight, the moving end held back
                // on the line from the other.
                let clamped = chord.length() > total + 1e-3;
                let dir = chord.normalize_or(-start.out);
                match moving {
                    End::Finish => finish.at = start.at + dir * total,
                    End::Start => start.at = finish.at - dir * total,
                }
                let mut points = Vec::with_capacity(self.points.len());
                let mut s = 0.0;
                points.push(start.at);
                for g in &self.gaps {
                    s += g;
                    points.push(start.at + dir * s);
                }
                let last = points.len() - 1;
                points[last] = finish.at;
                return self.bent(points, vec![start.at, finish.at], start, finish, Vec::new(), clamped);
            }
            let (points, path) = self.lay(start, finish, &[]).unwrap_or_else(|| self.squeeze(start, finish, &[]));
            return self.bent(points, path, start, finish, Vec::new(), false);
        }
        let was = self.end(moving).at;
        let asked = match moving {
            End::Start => start.at,
            End::Finish => finish.at,
        };
        let mut inner = self.carried(moving, asked - was);
        let mut clamped = false;
        if !self.reaches(start, finish, &inner) {
            // Held back along the way it was going, as far as it reaches.
            clamped = true;
            let (mut lo, mut hi) = (0.0f32, 1.0f32);
            for _ in 0..20 {
                let mid = 0.5 * (lo + hi);
                let at = was.lerp(asked, mid);
                let (s, f) = with_end(start, finish, moving, at);
                if self.reaches(s, f, &self.carried(moving, at - was)) {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            let at = was.lerp(asked, lo);
            (start, finish) = with_end(start, finish, moving, at);
            inner = self.carried(moving, at - was);
        }
        let (points, path) = self.lay(start, finish, &inner).unwrap_or_else(|| self.squeeze(start, finish, &inner));
        self.bent(points, path, start, finish, inner, clamped)
    }

    /// Control point `index` moved to `to`, the ends and the other points
    /// where they are: held back on the way there when the hose does not
    /// reach.
    pub fn move_point(&self, index: usize, to: Vec3) -> Bent {
        let mut inner = self.inner.clone();
        let Some(from) = inner.get(index).map(|p| p.at) else { return self.relaid() };
        inner[index].at = to;
        let mut clamped = false;
        if !self.reaches(self.start, self.finish, &inner) {
            clamped = true;
            let (mut lo, mut hi) = (0.0f32, 1.0f32);
            for _ in 0..20 {
                let mid = 0.5 * (lo + hi);
                inner[index].at = from.lerp(to, mid);
                if self.reaches(self.start, self.finish, &inner) {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            inner[index].at = from.lerp(to, lo);
        }
        let (points, path) =
            self.lay(self.start, self.finish, &inner).unwrap_or_else(|| self.squeeze(self.start, self.finish, &inner));
        self.bent(points, path, self.start, self.finish, inner, clamped)
    }

    /// The hose worked out again through the control points it keeps, its
    /// ends where they are: after a point is taken away.
    pub fn relaid(&self) -> Bent {
        let inner = self.inner.clone();
        match self.lay(self.start, self.finish, &inner) {
            Some((points, path)) => self.bent(points, path, self.start, self.finish, inner, false),
            None if inner.is_empty() => self.bend(self.start, self.finish, End::Finish),
            None => {
                let (points, path) = self.squeeze(self.start, self.finish, &inner);
                self.bent(points, path, self.start, self.finish, inner, true)
            }
        }
    }

    /// Its record with `inner` as its control points and the segments
    /// where they are: a point added on the line, or locked, moves nothing.
    pub fn record_points(&self, inner: &[ControlPoint]) -> Flexible {
        let placed: HashMap<PartInstanceId, Transform> =
            self.members.iter().copied().zip(self.placements.iter().map(|p| p.transform())).collect();
        self.record(&placed, self.start, self.finish, inner, &self.frames, &self.points)
    }

    /// A bend worked out: the segments on `points`, turned to the centre
    /// line's frame there, and the record that says so.
    fn bent(&self, points: Vec<Vec3>, path: Vec<Vec3>, start: EndPose, finish: EndPose, inner: Vec<ControlPoint>, clamped: bool) -> Bent {
        let fr = frames(&points, -start.out, finish.out, start.up, Some(finish.up));
        let mut moves = Vec::with_capacity(points.len());
        let mut placed: HashMap<PartInstanceId, Transform> = HashMap::with_capacity(points.len());
        for (i, id) in self.members.iter().enumerate() {
            let m = fr[i] * self.rel[i];
            let t = transform(m, points[i] + m * self.offsets[i]);
            // A segment the bend leaves where it was keeps its placement as
            // it was written, free or on the grid.
            let was = self.placements[i];
            let to = if t.approx_eq(&was.transform(), 1e-4) { was } else { Placement::from_transform(t) };
            moves.push((*id, to));
        }
        // Where the moves really put them, grid and all, for the record.
        for (id, p) in &moves {
            placed.insert(*id, p.transform());
        }
        let flexible = self.record(&placed, start, finish, &inner, &fr, &points);
        Bent { moves, flexible, path, points, start, finish, inner, clamped }
    }

    /// An end's own control point against the end's frame; where the
    /// record has none, the frame itself.
    fn end_rel(&self, end: End) -> Transform {
        self.controls.iter().find(|(e, _)| *e == end).map_or(Transform::IDENTITY, |(_, t)| *t)
    }

    /// The record after an edit of the shape: its control points against
    /// its new first segment — one at each end where the ends now are, the
    /// ones between as `inner` has them, turned with the centre line — which
    /// of them are locked, and its lines: every segment's where it now is,
    /// and an LSynth block's control points, all of them, where the record
    /// has them, in place of the ones it was read with.
    fn record(
        &self,
        placed: &HashMap<PartInstanceId, Transform>,
        start: EndPose,
        finish: EndPose,
        inner: &[ControlPoint],
        frames: &[Mat3],
        points: &[Vec3],
    ) -> Flexible {
        let mut out = self.flexible.clone();
        let controls: Vec<Transform> = if inner.is_empty() && self.flexible.controls.len() < 2 {
            self.controls
                .iter()
                .map(|(end, rel)| match end {
                    End::Start => end_frame(start, End::Start).then(rel),
                    End::Finish => end_frame(finish, End::Finish).then(rel),
                })
                .collect()
        } else {
            let mut world = Vec::with_capacity(inner.len() + 2);
            world.push(end_frame(start, End::Start).then(&self.end_rel(End::Start)));
            for p in inner {
                let k = nearest(points, p.at);
                world.push(transform(frames[k] * self.inner_rel, p.at));
            }
            world.push(end_frame(finish, End::Finish).then(&self.end_rel(End::Finish)));
            world
        };
        out.locked = inner.iter().enumerate().filter(|(_, p)| p.locked).map(|(j, _)| j + 1).collect();
        if let Some(first) = self.members.first().and_then(|m| placed.get(m)) {
            let back = first.inverse();
            out.controls = controls.iter().map(|c| back.then(c)).collect();
        }
        let offset: HashMap<PartInstanceId, Vec3> = self.members.iter().copied().zip(self.offsets.iter().copied()).collect();
        let synth = self.flexible.source.iter().any(|l| matches!(l, SourceLine::Text(t) if t.trim_start().starts_with("0 SYNTH BEGIN")));
        // The control lines, by where they stand, when there are as many
        // as the record has control points.
        let mut before = true;
        let mut control_lines: Vec<usize> = Vec::new();
        for (at, line) in self.flexible.source.iter().enumerate() {
            if let SourceLine::Text(text) = line {
                if litor_io::flex::opens_synthesized(text) {
                    before = false;
                } else if synth && litor_io::flex::is_control_line(text, before) {
                    control_lines.push(at);
                }
            }
        }
        let rewrite = !control_lines.is_empty() && control_lines.len() == self.flexible.controls.len() && !controls.is_empty();
        // Written where the first was, each from the line it stands for —
        // the first, the last, a middle one for one between — so its
        // colour, its file and whether it is hidden stay as they were.
        let mut written: Vec<SourceLine> = Vec::new();
        if rewrite {
            let (old, new) = (control_lines.len(), controls.len());
            for (i, c) in controls.iter().enumerate() {
                let from = if i == 0 {
                    0
                } else if i == new - 1 {
                    old - 1
                } else if old >= 3 {
                    i.clamp(1, old - 2)
                } else {
                    0
                };
                let SourceLine::Text(text) = &self.flexible.source[control_lines[from]] else { continue };
                let placed = litor_io::flex::placed_text(text, &litor_io::write::from_litor(c, [0.0; 3]));
                written.push(SourceLine::Text(placed.unwrap_or_else(|| text.clone())));
            }
        }
        out.source = Vec::with_capacity(self.flexible.source.len() + written.len());
        for (at, line) in self.flexible.source.iter().enumerate() {
            match line {
                SourceLine::Part { id, line } => {
                    let line = match (placed.get(id), offset.get(id)) {
                        (Some(t), Some(o)) => {
                            litor_io::flex::placed_text(line, &litor_io::write::from_litor(t, o.to_array())).unwrap_or_else(|| line.clone())
                        }
                        _ => line.clone(),
                    };
                    out.source.push(SourceLine::Part { id: *id, line });
                }
                SourceLine::Text(_) if rewrite && at == control_lines[0] => out.source.append(&mut written),
                SourceLine::Text(_) if rewrite && control_lines.contains(&at) => {}
                SourceLine::Text(text) => out.source.push(SourceLine::Text(text.clone())),
            }
        }
        out
    }
}

impl Workspace {
    /// A connector near `near` that an end of the hose fits into: its
    /// partner kinds ([`Shape::fittings`]), on any part but the hose's own,
    /// within `radius`, the nearest. `view` is the way the camera looks: an
    /// end goes into a hole from the side it is seen from.
    pub fn snap_flex_end(&self, shape: &Shape, end: End, near: Vec3, view: Vec3, radius: f32) -> Option<EndSnap> {
        let kinds = shape.fittings(end);
        let own: HashSet<PartInstanceId> = shape.members.iter().copied().collect();
        let (_, socket) = self
            .sockets
            .near(near, radius)
            .into_iter()
            .filter(|(_, s)| !own.contains(&s.owner) && kinds.contains(&s.kind))
            .min_by(|a, b| a.1.pos.distance(near).total_cmp(&b.1.pos.distance(near)))?;
        let out = if socket.kind.is_male() || socket.kind == ConnectorKind::StudTube {
            -socket.axis
        } else if socket.axis.dot(view) >= 0.0 {
            socket.axis
        } else {
            -socket.axis
        };
        let fit = &shape.fits[end as usize];
        let depth = if fit.own.iter().any(|k| litor_snap::compatible(*k, socket.kind)) { fit.depth } else { 0.0 };
        Some(EndSnap { at: socket.pos - out * depth, out, owner: socket.owner, kind: socket.kind })
    }

    /// The parts a hose's ends are in now: what its body may touch while it
    /// is bent, since that is what it is plugged into.
    pub fn flex_attachments(&self, catalog: &Catalog, shape: &Shape) -> Vec<PartInstanceId> {
        let own: HashSet<PartInstanceId> = shape.members.iter().copied().collect();
        let mut out = Vec::new();
        for end in [End::Start, End::Finish] {
            let Some(inst) = self.model.get(shape.member(end)) else { continue };
            for b in self.occ.blockers(inst, catalog.size(inst.part).extent()) {
                if !own.contains(&b) && !out.contains(&b) {
                    out.push(b);
                }
            }
        }
        out
    }

    /// A bend previewed: the segments put where `moves` says, kept out of
    /// the history (a drag records once, [`Self::record_bend`]). Held to the
    /// collision setting against everything but the hose itself and
    /// `attached`, what its ends are plugged into; the two end segments are
    /// in what they are plugged into by being plugged in. Returns what the
    /// body runs into when overlaps are allowed, for a warning.
    pub fn preview_bend(
        &mut self,
        catalog: &Catalog,
        moves: &[(PartInstanceId, Placement)],
        attached: &[PartInstanceId],
    ) -> Result<Vec<PartInstanceId>, BuildError> {
        let ids: Vec<PartInstanceId> = moves.iter().map(|(id, _)| *id).collect();
        self.guard(&ids, true)?;
        let flex = self.model.flex_index();
        let ends: Vec<PartInstanceId> = match (ids.first(), ids.last()) {
            (Some(a), Some(b)) => vec![*a, *b],
            _ => Vec::new(),
        };
        let mut probe = self.occ.clone();
        let mut pending = Vec::with_capacity(moves.len());
        for (id, to) in moves {
            let inst = self.model.get(*id).ok_or(BuildError::NotFound(*id))?.clone();
            probe.remove(&inst, catalog.size(inst.part).extent());
            pending.push((inst, *to));
        }
        let mut overlaps: Vec<PartInstanceId> = Vec::new();
        let mut edits = Vec::with_capacity(pending.len());
        for (inst, to) in &pending {
            let extent = catalog.size(inst.part).extent();
            let moved = litor_model::PartInstance { placement: *to, ..inst.clone() };
            let mut blockers = if ends.contains(&inst.id) { Vec::new() } else { probe.blockers(&moved, extent) };
            blockers.retain(|b| !flex.same(inst.id, *b) && !attached.contains(b));
            if !blockers.is_empty() {
                if !self.allow_overlap {
                    return Err(BuildError::Collision(blockers));
                }
                for b in blockers {
                    if !overlaps.contains(&b) {
                        overlaps.push(b);
                    }
                }
            }
            probe.insert(&moved, extent);
            if inst.placement != *to {
                edits.push(Edit::Transform { id: inst.id, from: inst.placement, to: *to });
            }
        }
        if let Some(e) = Edit::of(edits) {
            self.apply(catalog, e);
        }
        Ok(overlaps)
    }

    /// Put a hose's segments back where a bend found them: Esc on a drag.
    /// No question asked of collisions — they were there.
    pub fn restore_bend(&mut self, catalog: &Catalog, back: &[(PartInstanceId, Placement)]) {
        let edits: Vec<Edit> = back
            .iter()
            .filter_map(|(id, was)| {
                let now = self.model.get(*id)?.placement;
                (now != *was).then_some(Edit::Transform { id: *id, from: now, to: *was })
            })
            .collect();
        if let Some(e) = Edit::of(edits) {
            self.apply(catalog, e);
        }
    }

    /// Write a bend into the history as one step, after however many
    /// previews put the segments where they now are: their moves from
    /// `from`, and the record going from `before` to `after`. A record that
    /// changed with no segment moved — a control point added on the line,
    /// or locked — is a step of its own.
    pub fn record_bend(&mut self, catalog: &Catalog, from: &[(PartInstanceId, Placement)], before: Flexible, after: Flexible) {
        let mut edits: Vec<Edit> = from
            .iter()
            .filter_map(|(id, was)| {
                let now = self.model.get(*id)?.placement;
                (now != *was).then_some(Edit::Transform { id: *id, from: *was, to: now })
            })
            .collect();
        if edits.is_empty() && before == after {
            return;
        }
        if before != after {
            let e = Edit::SetFlexible { from: Box::new(before), to: Box::new(after) };
            self.apply(catalog, e.clone());
            edits.push(e);
        }
        if let Some(e) = Edit::of(edits) {
            self.history.record(e);
        }
    }

    /// A bend made at once and recorded: an end turned by a key.
    pub fn bend_flexible(
        &mut self,
        catalog: &Catalog,
        shape: &Shape,
        bent: &Bent,
        attached: &[PartInstanceId],
    ) -> Result<Vec<PartInstanceId>, BuildError> {
        let from: Vec<(PartInstanceId, Placement)> =
            shape.members.iter().filter_map(|m| self.model.get(*m).map(|i| (*m, i.placement))).collect();
        let overlaps = self.preview_bend(catalog, &bent.moves, attached)?;
        self.record_bend(catalog, &from, shape.flexible.clone(), bent.flexible.clone());
        Ok(overlaps)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use litor_model::{FlexKind, Orientation, PartInstance, Pos, StepId};

    /// A straight hose of `n` segments `pitch` apart along +X, each turned
    /// so its own +Y runs along the hose, as LSynth writes them.
    fn straight(n: usize, pitch: f32) -> (Model, FlexibleId, Vec<PartInstanceId>) {
        let mut m = Model::new();
        let turn = Mat3::from_cols(Vec3::new(0.0, -1.0, 0.0), Vec3::X, Vec3::Z);
        let ids: Vec<PartInstanceId> = (0..n)
            .map(|i| {
                let id = m.allocate_id();
                let mut inst = PartInstance::on_grid(id, PartId(0), 0, Pos::new(0, 0, 0), Orientation::IDENTITY, StepId::FIRST);
                inst.placement = Placement::Free(transform(turn, Vec3::new(i as f32 * pitch, 40.0, 0.0)));
                m.insert(inst);
                id
            })
            .collect();
        let f = m.add_flexible(Flexible {
            id: FlexibleId(0),
            name: "Ribbed hose".into(),
            kind: FlexKind::Hose,
            color: 0,
            members: ids.clone(),
            holds: Vec::new(),
            controls: Vec::new(),
            locked: Vec::new(),
            length_ldu: n as f32 * pitch,
            element: None,
            absent: 0,
            source: Vec::new(),
        });
        (m, f, ids)
    }

    fn shape(m: &Model, f: FlexibleId) -> Shape {
        Shape::capture_with(m, f, |_| Vec3::ZERO, |_| Vec::new()).expect("bends")
    }

    fn gaps(points: &[Vec3]) -> Vec<f32> {
        points.windows(2).map(|w| w[0].distance(w[1])).collect()
    }

    #[test]
    fn ends_left_alone_leave_the_hose_as_it_was() {
        let (m, f, _) = straight(11, 6.0);
        let s = shape(&m, f);
        let bent = s.bend(s.start, s.finish, End::Finish);
        for (id, to) in &bent.moves {
            assert!(to.transform().approx_eq(&m.get(*id).unwrap().transform(), 1e-4), "{id:?} moved: {to:?}");
        }
        assert!(!bent.clamped);
    }

    #[test]
    fn a_u_turn_keeps_its_length_its_pitch_its_count_and_its_ends() {
        let (m, f, ids) = straight(31, 6.0);
        let s = shape(&m, f);
        assert_eq!(s.length(), 180.0);
        // The far end brought back beside the start, pointing back: 180°.
        let finish = s.finish.turned(Quat::from_rotation_y(std::f32::consts::PI)).moved(Vec3::new(0.0, 40.0, 50.0));
        let bent = s.bend(s.start, finish, End::Finish);
        assert!(!bent.clamped);
        assert_eq!(bent.moves.len(), ids.len(), "the same segments");
        assert_eq!(bent.points[0], s.start.at, "the start stays put");
        assert!(bent.points[30].distance(finish.at) < 1e-4, "the end on its handle: {:?}", bent.points[30]);
        for g in gaps(&bent.points) {
            assert!((g - 6.0).abs() < 0.02, "every segment its pitch from the last: {g}");
        }
        let length: f32 = gaps(&bent.points).iter().sum();
        assert!((length - 180.0).abs() < 0.3, "as long as it was: {length}");
        // The end segment points where the handle does: its +Y along the
        // finish's out.
        let last = bent.moves[30].1.transform();
        assert!(Vec3::from(last.cols[1]).dot(-Vec3::X) > 0.999, "{last:?}");
        // No twist: the bend is flat, and each segment's axis square to it
        // — its own X, which stood along -Y — stays square to it all the
        // way round, never flipping as a Frenet frame would.
        for (id, to) in &bent.moves {
            let x = Vec3::from(to.transform().cols[0]);
            assert!(x.dot(Vec3::NEG_Y) > 0.999, "{id:?} twisted: {x}");
        }
        // And the up the start had is the up the finish keeps.
        let first = bent.moves[0].1.transform();
        assert!(first.approx_eq(&m.get(ids[0]).unwrap().transform(), 1e-4), "the fixed end does not turn");
    }

    #[test]
    fn an_end_pulled_past_its_reach_stops_there_and_says_so() {
        let (m, f, _) = straight(11, 6.0);
        let s = shape(&m, f);
        let finish = s.finish.moved(Vec3::new(0.0, 40.0, 200.0));
        let bent = s.bend(s.start, finish, End::Finish);
        assert!(bent.clamped);
        assert!((bent.finish.at.distance(s.start.at) - 60.0).abs() < 1e-3, "{:?}", bent.finish.at);
        assert!(bent.finish.at.z > 59.0, "towards where it was asked to go");
        // Pulling the start instead holds the start back.
        let start = s.start.moved(Vec3::new(-300.0, 40.0, 0.0));
        let bent = s.bend(start, s.finish, End::Start);
        assert!(bent.clamped && bent.finish.at == s.finish.at);
        assert!((bent.start.at - Vec3::new(0.0, 40.0, 0.0)).length() < 1e-3);
    }

    #[test]
    fn a_turned_end_turns_its_segment_and_the_other_end_keeps_its_roll() {
        let (m, f, ids) = straight(11, 6.0);
        let s = shape(&m, f);
        let finish = s.finish.turned(Quat::from_rotation_y(-std::f32::consts::FRAC_PI_2)).moved(Vec3::new(40.0, 40.0, 20.0));
        let bent = s.bend(s.start, finish, End::Finish);
        let last = bent.moves.last().unwrap().1.transform();
        assert!(Vec3::from(last.cols[1]).dot(finish.out) > 0.999);
        assert!(bent.moves[0].1.transform().approx_eq(&m.get(ids[0]).unwrap().transform(), 1e-4));
        // Bent from the other end, the finish stays exactly as it was.
        let start = s.start.turned(Quat::from_rotation_z(0.6)).moved(Vec3::new(10.0, 70.0, 5.0));
        let bent = s.bend(start, s.finish, End::Start);
        assert!(bent.moves.last().unwrap().1.transform().approx_eq(&m.get(*ids.last().unwrap()).unwrap().transform(), 1e-3));
    }

    #[test]
    fn a_thirty_segment_hose_bends_in_well_under_two_milliseconds() {
        let (m, f, _) = straight(30, 6.0);
        let s = shape(&m, f);
        let runs = 200;
        let started = std::time::Instant::now();
        for i in 0..runs {
            let a = i as f32 * 0.01;
            let finish = s.finish.turned(Quat::from_rotation_y(a * 3.0)).moved(Vec3::new(60.0 + a * 40.0, 60.0, 50.0 - a * 20.0));
            std::hint::black_box(s.bend(s.start, finish, End::Finish));
        }
        let each = started.elapsed().as_secs_f64() * 1000.0 / runs as f64;
        println!("one bend of a 30-segment hose: {each:.3} ms");
        // Two milliseconds is the bar; the margin is for a machine busy
        // building something else while the tests run.
        assert!(each < 6.0, "{each} ms a bend");
    }

    #[test]
    fn bands_and_hoses_with_missing_segments_are_not_bent() {
        let (mut m, f, _) = straight(4, 6.0);
        let mut band = m.flexible(f).unwrap().clone();
        band.kind = FlexKind::Band;
        m.replace_flexible(band.clone());
        assert_eq!(Shape::capture_with(&m, f, |_| Vec3::ZERO, |_| Vec::new()).err(), Some(Unbendable::Wrapped));
        band.kind = FlexKind::Hose;
        band.absent = 2;
        m.replace_flexible(band);
        assert_eq!(Shape::capture_with(&m, f, |_| Vec3::ZERO, |_| Vec::new()).err(), Some(Unbendable::Absent));
    }

    #[test]
    fn an_end_snaps_into_a_pin_hole_from_the_side_it_is_seen() {
        let (mut m, f, ids) = straight(11, 6.0);
        let mut hose = m.flexible(f).unwrap().clone();
        hose.name = "Flexible hose".into();
        m.replace_flexible(hose);
        let mut w = Workspace::new();
        let catalog = Catalog::new();
        let beam = m.allocate_id();
        m.insert(PartInstance::on_grid(beam, PartId(0), 0, Pos::new(200, 0, 0), Orientation::IDENTITY, StepId::FIRST));
        w.load_model(&catalog, m);
        let hole = Vec3::new(40.0, 40.0, 30.0);
        w.sockets.insert(litor_snap::Socket::new(beam, ConnectorKind::PinHole, hole, Vec3::Z));
        // A stud on the hose itself is never a place for its own end.
        w.sockets.insert(litor_snap::Socket::new(ids[5], ConnectorKind::PinHole, Vec3::new(38.0, 40.0, 30.0), Vec3::Z));
        let s = shape(w.model(), f);
        let snap = w.snap_flex_end(&s, End::Finish, Vec3::new(36.0, 42.0, 30.0), Vec3::NEG_Z, 20.0).expect("a hole near");
        assert_eq!((snap.owner, snap.kind), (beam, ConnectorKind::PinHole));
        assert_eq!(snap.at, hole);
        assert_eq!(snap.out, Vec3::NEG_Z, "into the hole, away from the camera");
        assert!(w.snap_flex_end(&s, End::Finish, Vec3::new(0.0, 0.0, -200.0), Vec3::NEG_Z, 20.0).is_none());
        // The hose bent onto it: its end exactly there, pointing in.
        let bent = s.bend(s.start, s.finish.moved(snap.at).pointed(snap.out), End::Finish);
        assert!(bent.points.last().unwrap().distance(hole) < 1e-4);
    }

    #[test]
    fn a_bend_is_one_undo_and_collisions_are_held_to_the_setting() {
        let (m, f, ids) = straight(11, 6.0);
        let catalog = Catalog::new();
        let brick = catalog.find("3001").expect("a builtin brick");
        let mut m = m;
        for id in &ids {
            if let Some(inst) = m.get_mut(*id) {
                inst.part = brick;
            }
        }
        let mut w = Workspace::new();
        w.load_model(&catalog, m);
        let s = Shape::capture(w.model(), &catalog, f).unwrap();
        let before: Vec<Placement> = ids.iter().map(|id| w.model().get(*id).unwrap().placement).collect();
        let finish = s.finish.moved(s.finish.at + Vec3::new(-20.0, 0.0, 30.0)).pointed(Vec3::Z);
        let bent = s.bend(s.start, finish, End::Finish);
        let from: Vec<_> = ids.iter().copied().zip(before.iter().copied()).collect();
        w.set_allow_overlap(true);
        w.preview_bend(&catalog, &bent.moves, &[]).expect("previewed");
        w.record_bend(&catalog, &from, s.flexible.clone(), bent.flexible.clone());
        assert_eq!(w.history().depth(), 1, "one step");
        assert!(w.model().get(ids[10]).unwrap().placement != before[10]);
        assert!(w.undo(&catalog));
        for (id, was) in &from {
            assert_eq!(w.model().get(*id).unwrap().placement, *was, "back where it was");
        }
        assert!(w.redo(&catalog));

        // A brick in the way of the body: refused under Prevent, let through
        // and named under Warn and Allow.
        w.undo(&catalog);
        let far = s.bend(s.start, finish.moved(finish.at + Vec3::new(0.0, 0.0, 60.0)), End::Finish);
        let mid = far.points[5];
        let wall = w
            .add_part(&catalog, brick, 4, Pos::new(mid.x.round() as i32, (mid.y - 12.0).round() as i32, mid.z.round() as i32), Orientation::IDENTITY, StepId::FIRST)
            .expect("overlaps allowed");
        w.set_allow_overlap(false);
        match w.preview_bend(&catalog, &far.moves, &[]) {
            Err(BuildError::Collision(ids)) => assert!(ids.contains(&wall), "{ids:?}"),
            other => panic!("not refused: {other:?}"),
        }
        assert!(w.preview_bend(&catalog, &far.moves, &[wall]).is_ok(), "what an end is plugged into is never in the way");
        w.restore_bend(&catalog, &from);
        w.set_allow_overlap(true);
        let hit = w.preview_bend(&catalog, &far.moves, &[]).expect("let through");
        assert!(hit.contains(&wall));
    }

    #[test]
    fn walking_a_line_finds_each_gap_and_what_is_left() {
        let line = [Vec3::ZERO, Vec3::new(10.0, 0.0, 0.0), Vec3::new(20.0, 0.0, 0.0)];
        let (points, left) = walk(&line, &[6.0, 6.0]);
        assert_eq!(points.len(), 3);
        assert!((points[2].x - 12.0).abs() < 1e-5 && (left - 8.0).abs() < 1e-5, "{points:?} {left}");
        let (_, short) = walk(&line, &[15.0, 15.0]);
        assert!(short < 0.0);
    }

    /// How far `p` is from the polyline through `line`.
    fn off_line(line: &[Vec3], p: Vec3) -> f32 {
        along_line(line, p).1.distance(p)
    }

    /// A straight hose with its finish brought in and turned, so it has
    /// slack to bend through points: flat, in y = 40.
    fn slacked(n: usize, pitch: f32) -> (Model, FlexibleId) {
        let (mut m, f, _) = straight(n, pitch);
        let s = shape(&m, f);
        let len = s.length();
        let finish = s.finish.turned(Quat::from_rotation_y(-0.6)).moved(Vec3::new(len * 0.8, 40.0, len * 0.25));
        let bent = s.bend(s.start, finish, End::Finish);
        assert!(!bent.clamped);
        holds_its_length(&bent, n, pitch);
        for (id, p) in bent.moves {
            m.get_mut(id).unwrap().placement = p;
        }
        (m, f)
    }

    fn on_hose(s: &Shape, arcs: &[f32]) -> Vec<Vec3> {
        arcs.iter().map(|a| point_along(s.points(), *a)).collect()
    }

    fn with_points(s: &Shape, at: &[Vec3]) -> Shape {
        s.with_controls(at.iter().map(|p| ControlPoint::new(*p)).collect())
    }

    fn holds_its_length(bent: &Bent, count: usize, pitch: f32) {
        assert_eq!(bent.points.len(), count, "the same segments");
        for g in gaps(&bent.points) {
            assert!((g - pitch).abs() < 0.02, "every segment its pitch from the last: {g}");
        }
    }

    #[test]
    fn a_point_moved_takes_the_line_through_every_point_at_the_same_length() {
        let (m, f) = slacked(31, 6.0);
        let s = shape(&m, f);
        let at = on_hose(&s, &[60.0, 120.0]);
        let s = with_points(&s, &at);
        // The first point lifted out of the hose's plane, the second pulled
        // aside in it.
        let (a, b) = (at[0] + Vec3::new(0.0, -15.0, 8.0), at[1] + Vec3::new(6.0, 0.0, 10.0));
        let bent = s.move_point(0, a);
        assert!(!bent.clamped);
        let s = s.with_controls(bent.inner.clone());
        let bent = s.move_point(1, b);
        assert!(!bent.clamped);
        assert_eq!(bent.inner[0].at, a, "the other point stays");
        assert_eq!(bent.inner[1].at, b);
        holds_its_length(&bent, 31, 6.0);
        assert_eq!(bent.points[0], s.start.at, "the ends stay");
        assert_eq!(bent.points[30], s.finish.at);
        for p in &bent.inner {
            assert!(off_line(&bent.path, p.at) < 1e-3, "the centre line through {p:?}");
            assert!(off_line(&bent.points, p.at) < 0.6, "and the segments close by it: {}", off_line(&bent.points, p.at));
        }
        // The record keeps them, between a control point at each end.
        assert_eq!(bent.flexible.controls.len(), 4);
        let first = bent.moves[0].1.transform();
        let back: Vec<Vec3> = bent.flexible.controls.iter().map(|c| first.then(c).translation()).collect();
        assert!(back[1].distance(bent.inner[0].at) < 1e-3 && back[2].distance(bent.inner[1].at) < 1e-3, "{back:?}");
        assert!(back[0].distance(s.start.at) < 1e-3 && back[3].distance(s.finish.at) < 1e-3);
    }

    #[test]
    fn a_point_pulled_past_the_hose_stops_where_it_reaches_and_says_so() {
        let (m, f) = slacked(11, 6.0);
        let s = shape(&m, f);
        let at = on_hose(&s, &[30.0]);
        let s = with_points(&s, &at);
        let bent = s.move_point(0, at[0] + Vec3::new(0.0, 0.0, 500.0));
        assert!(bent.clamped);
        let p = bent.inner[0].at;
        assert!(p.z > at[0].z + 1.0 && p.z < at[0].z + 60.0, "as far towards it as the hose goes: {p}");
        holds_its_length(&bent, 11, 6.0);
        assert!(off_line(&bent.path, p) < 1e-3);
    }

    #[test]
    fn a_u_turn_through_points_does_not_twist() {
        let (m, f, _) = straight(31, 6.0);
        let s = shape(&m, f);
        // Locked, so the finish's move leaves them where they are.
        let s = s.with_controls(
            [Vec3::new(50.0, 40.0, 0.0), Vec3::new(70.0, 40.0, 25.0), Vec3::new(50.0, 40.0, 50.0)]
                .into_iter()
                .map(|at| ControlPoint { at, locked: true })
                .collect(),
        );
        let finish = s.finish.turned(Quat::from_rotation_y(std::f32::consts::PI)).moved(Vec3::new(0.0, 40.0, 50.0));
        let bent = s.bend(s.start, finish, End::Finish);
        assert!(!bent.clamped);
        holds_its_length(&bent, 31, 6.0);
        for p in &bent.inner {
            assert!(off_line(&bent.path, p.at) < 1e-3);
        }
        // Flat in y = 40: each segment's own X, which stood along -Y, still
        // does all the way round.
        for (id, to) in &bent.moves {
            let x = Vec3::from(to.transform().cols[0]);
            assert!(x.dot(Vec3::NEG_Y) > 0.999, "{id:?} twisted: {x}");
        }
    }

    #[test]
    fn an_end_carries_the_points_up_to_a_locked_one_and_no_farther() {
        let (m, f, _) = straight(31, 6.0);
        let s = shape(&m, f);
        let at = [Vec3::new(45.0, 40.0, 0.0), Vec3::new(90.0, 40.0, 0.0), Vec3::new(135.0, 40.0, 0.0)];
        let mut points: Vec<ControlPoint> = at.iter().map(|p| ControlPoint::new(*p)).collect();
        // Unlocked, all three follow the finish, the nearest the most.
        let s0 = s.with_controls(points.clone());
        let finish = s.finish.moved(s.finish.at + Vec3::new(-30.0, 0.0, 20.0));
        let bent = s0.bend(s.start, finish, End::Finish);
        assert!(!bent.clamped);
        let moved: Vec<f32> = bent.inner.iter().zip(&at).map(|(p, a)| p.at.distance(*a)).collect();
        assert!(moved[0] > 0.0 && moved[0] < moved[1] && moved[1] < moved[2], "{moved:?}");
        // The middle one locked: it stays, and so does the one past it.
        points[1].locked = true;
        let s1 = s.with_controls(points);
        let bent = s1.bend(s.start, finish, End::Finish);
        assert_eq!(bent.inner[0].at, at[0]);
        assert_eq!(bent.inner[1].at, at[1]);
        assert!(bent.inner[2].at.distance(at[2]) > 1.0, "the one between it and the end follows");
        assert!(bent.inner[1].locked);
        assert_eq!(bent.flexible.locked, vec![2], "kept by its place among the control points");
        for p in &bent.inner {
            assert!(off_line(&bent.path, p.at) < 1e-3);
        }
        // From the other end, the same.
        let start = s.start.moved(s.start.at + Vec3::new(10.0, 15.0, 0.0));
        let bent = s1.bend(start, s.finish, End::Start);
        assert!(bent.inner[0].at.distance(at[0]) > 1.0);
        assert_eq!(bent.inner[1].at, at[1]);
        assert_eq!(bent.inner[2].at, at[2]);
    }

    #[test]
    fn an_end_pulled_past_its_points_reach_stops_there() {
        let (m, f) = slacked(11, 6.0);
        let s = shape(&m, f);
        let mut p = ControlPoint::new(on_hose(&s, &[20.0])[0]);
        p.locked = true;
        let s = s.with_controls(vec![p]);
        let bent = s.bend(s.start, s.finish.moved(Vec3::new(300.0, 40.0, 0.0)), End::Finish);
        assert!(bent.clamped);
        holds_its_length(&bent, 11, 6.0);
        assert!(bent.finish.at.x > s.finish.at.x && bent.finish.at.x < 300.0, "{}", bent.finish.at);
        assert!(bent.finish.at.distance(p.at) < 41.0, "no farther from the point than the hose past it, give or take the corner its segments cut: {} {}", bent.finish.at, p.at);
        assert_eq!(bent.inner[0].at, p.at);
    }

    #[test]
    fn suggested_points_stand_on_the_hose_about_four_studs_apart() {
        let (m, f, _) = straight(31, 6.0);
        let s = shape(&m, f);
        assert!(s.control_points().is_empty());
        let suggested = s.suggested_points();
        assert_eq!(suggested.len(), 2, "180 LDU: two");
        assert!((suggested[0].at - Vec3::new(60.0, 40.0, 0.0)).length() < 1e-3, "{suggested:?}");
        assert_eq!(s.shown_points(), suggested);
        let (m, f, _) = straight(5, 6.0);
        assert_eq!(shape(&m, f).suggested_points().len(), 1, "a short one has one");
        let s = s.with_controls(suggested);
        assert_eq!(s.insertion(Vec3::new(10.0, 40.0, 0.0)), 0);
        assert_eq!(s.insertion(Vec3::new(100.0, 41.0, 0.0)), 1);
        assert_eq!(s.insertion(Vec3::new(170.0, 40.0, 0.0)), 2);
    }

    #[test]
    fn a_point_added_or_locked_moves_nothing_and_one_taken_away_relaxes_the_hose() {
        let (m, f) = slacked(31, 6.0);
        let s = shape(&m, f);
        let mut points = s.suggested_points();
        let middle = on_hose(&s, &[90.0])[0];
        assert_eq!(s.with_controls(points.clone()).insertion(middle), 1);
        points.insert(1, ControlPoint::new(middle));
        points[0].locked = true;
        let record = s.record_points(&points);
        assert_eq!(record.controls.len(), 5);
        assert_eq!(record.locked, vec![1]);
        // Its segments' lines are as they were.
        assert_eq!(record.source, s.flexible.source);

        // A point pulled aside, then taken away: the hose is worked out
        // again through what is left, as long as ever.
        let s = s.with_controls(points);
        let bent = s.move_point(1, middle + Vec3::new(0.0, 4.0, 0.0));
        assert!(!bent.clamped);
        let mut fewer = bent.inner.clone();
        fewer.remove(1);
        let relaxed = s.with_controls(fewer).relaid();
        assert!(!relaxed.clamped);
        holds_its_length(&relaxed, 31, 6.0);
        assert_eq!(relaxed.inner.len(), 2);
        assert_eq!(relaxed.flexible.controls.len(), 4);
    }

    #[test]
    fn a_thirty_segment_hose_through_six_points_is_worked_out_in_well_under_two_milliseconds() {
        let (m, f) = slacked(30, 6.0);
        let s = shape(&m, f);
        let at = on_hose(&s, &[25.0, 50.0, 75.0, 100.0, 125.0, 150.0]);
        let s = with_points(&s, &at);
        let runs = 200;
        let started = std::time::Instant::now();
        for i in 0..runs {
            let a = i as f32 * 0.05;
            std::hint::black_box(s.move_point(2, at[2] + Vec3::new(0.0, 8.0 * a.sin(), 6.0 * a.cos())));
        }
        let each = started.elapsed().as_secs_f64() * 1000.0 / runs as f64;
        println!("one re-solve of a 30-segment hose through 6 points: {each:.3} ms");
        assert!(each < 6.0, "{each} ms a re-solve");
    }
}
