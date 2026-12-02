//! Connector extraction — step ① of v0.2 §7.2.
//!
//! LDraw parts do not declare their connectivity, but they *do* build it out of
//! named primitives: a 2x4 brick is eight `stud.dat` references on top and
//! three `stud4.dat` tubes underneath. Walking the reference tree therefore
//! yields connectors declaratively, with no geometric inference at all. That is
//! the lever the whole pipeline rests on.
//!
//! Classification keys off each primitive's **description line** rather than its
//! file name. There are eighty-odd `stud*.dat` files and the names do not sort
//! into kinds — `stud2.dat` is a stud while `stud3.dat` is a tube — whereas the
//! descriptions ("Stud Open", "Stud Tube Solid") say exactly what they are.

use glam::{Mat4, Vec3};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ConnectorKind {
    /// Male stud on an upper surface.
    Stud,
    /// The tube or anti-stud that receives a stud.
    StudTube,
    /// Technic pin hole.
    PinHole,
    /// Technic axle hole (cross-section).
    AxleHole,
    /// Male Technic pin.
    Pin,
    /// Male Technic axle.
    Axle,
    /// A 3.2 mm bar: what a clip grips and a bar hole takes. Read off the
    /// part's round shapes, not its names — see [`crate::shapes`].
    Bar,
    /// A round hole a bar goes into: an open stud, a hollow round plate, a
    /// minifig hand's grip.
    BarHole,
    /// A C- or U-clip, which grips a bar.
    Clip,
    /// A ball: Joint-8, towball, Technic ball joint.
    Ball,
    /// The cup a ball sits in.
    Socket,
    /// The single finger of a click hinge.
    HingeFinger,
    /// The two fingers of a click hinge a single one goes between.
    HingeFork,
    /// A turntable's top, which turns on its base: at its pivot, facing
    /// down out of it.
    TurntableTop,
    /// A turntable's base, facing up out of it at the pivot its top turns
    /// on.
    TurntableBase,
}

impl ConnectorKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Stud => "Stud",
            Self::StudTube => "Tube",
            Self::PinHole => "Pin hole",
            Self::AxleHole => "Axle hole",
            Self::Pin => "Pin",
            Self::Axle => "Axle",
            Self::Bar => "Bar",
            Self::BarHole => "Bar hole",
            Self::Clip => "Clip",
            Self::Ball => "Ball",
            Self::Socket => "Ball socket",
            Self::HingeFinger => "Hinge finger",
            Self::HingeFork => "Hinge fork",
            Self::TurntableTop => "Turntable top",
            Self::TurntableBase => "Turntable base",
        }
    }

    /// Every kind, in declaration order, for a report that must not miss one.
    pub const ALL: [Self; 15] = [
        Self::Stud,
        Self::StudTube,
        Self::PinHole,
        Self::AxleHole,
        Self::Pin,
        Self::Axle,
        Self::Bar,
        Self::BarHole,
        Self::Clip,
        Self::Ball,
        Self::Socket,
        Self::HingeFinger,
        Self::HingeFork,
        Self::TurntableTop,
        Self::TurntableBase,
    ];

    /// Whether this connector protrudes (male) or receives (female).
    pub fn is_male(self) -> bool {
        matches!(self, Self::Stud | Self::Pin | Self::Axle | Self::Bar | Self::Ball | Self::HingeFinger | Self::TurntableTop)
    }

    /// Whether the library names it: the six kinds read off a primitive's
    /// description. The rest are read off the part's round shapes; BUILD
    /// seats them only where the builder points at one, and the rig leaves
    /// them to its own joint finding.
    pub fn is_declared(self) -> bool {
        matches!(self, Self::Stud | Self::StudTube | Self::PinHole | Self::AxleHole | Self::Pin | Self::Axle)
    }

    /// The kind this one mates with.
    pub fn mate(self) -> Self {
        match self {
            Self::Stud => Self::StudTube,
            Self::StudTube => Self::Stud,
            Self::PinHole => Self::Pin,
            Self::Pin => Self::PinHole,
            Self::AxleHole => Self::Axle,
            Self::Axle => Self::AxleHole,
            Self::Bar => Self::BarHole,
            Self::BarHole => Self::Bar,
            // A clip takes a bar as a hole does; the bar's own mate is the
            // hole, which is the one that names the pair.
            Self::Clip => Self::Bar,
            Self::Ball => Self::Socket,
            Self::Socket => Self::Ball,
            Self::HingeFinger => Self::HingeFork,
            Self::HingeFork => Self::HingeFinger,
            Self::TurntableTop => Self::TurntableBase,
            Self::TurntableBase => Self::TurntableTop,
        }
    }

    /// Direction the connector faces in its own primitive's local space,
    /// before the reference matrix is applied.
    ///
    /// Studs and tubes share a convention: both put their finished face — the
    /// stud's cap, the tube's ring — at local -Y. What makes a tube on a
    /// brick's underside point the *opposite* way from a stud on its top is
    /// not the primitive but the reference matrix, which scales Y negatively
    /// (`0 -5 0` in `s/3001s01.dat`). Assuming the primitives disagreed was
    /// wrong, and the real library said so.
    ///
    /// Pin and axle holes are built the other way up, with their mouth at
    /// local +Y. For a hole the axis is really a *line* — a pin enters from
    /// either end — so its sign carries no meaning.
    fn local_axis(self) -> Vec3 {
        match self {
            Self::Stud | Self::StudTube | Self::Pin | Self::Axle => Vec3::NEG_Y,
            Self::PinHole | Self::AxleHole => Vec3::Y,
            // Placed from their shapes, never through here.
            _ => Vec3::Y,
        }
    }

    /// Whether [`Connector::axis`] is a direction or merely a line.
    ///
    /// Everything read off a round shape is a line: a bar, a hole, a clip and
    /// a hinge turn about one, and a ball has no direction at all. A
    /// turntable's top goes on its base the right way up, as a stud does.
    pub fn axis_is_directional(self) -> bool {
        matches!(self, Self::Stud | Self::StudTube | Self::Pin | Self::Axle | Self::TurntableTop | Self::TurntableBase)
    }
}

/// A connector in model space: LDU, Y-up, axis pointing outward.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Connector {
    pub kind: ConnectorKind,
    pub position: Vec3,
    pub axis: Vec3,
    /// How far it runs along its axis, in LDU: a hole's depth, measured
    /// between the mouths the library draws it with (see [`merge_holes`]).
    /// For a ball or a socket, the ball's radius, which is its size.
    /// 0 where nothing measures it — a stud, a pin, a hole drawn from one
    /// end only — and a reader takes a beam's thickness then.
    pub depth: f32,
    /// Where the middle of that depth is, along `axis` from `position`.
    ///
    /// A hole's `position` is the mean of every primitive it is drawn with,
    /// which is its middle when it is drawn the same at both faces and a
    /// third of the way along when it is not — a bush's, a thin liftarm's.
    /// The connection graph has always matched pins and axles against that
    /// point, and the rig is pinned to what it finds; seating a part goes
    /// by the middle, so a pin's collar lands flush on the face.
    pub middle: f32,
}

/// Classify a primitive from its description line.
///
/// Returns `None` for anything that is not a connector, including stud
/// *groups*: `stug-1x2.dat` is two `stud.dat` references, and the recursion
/// already records those. Counting the group as well would double them.
pub fn classify(description: &str) -> Option<ConnectorKind> {
    let d = description.trim().trim_start_matches('~').trim();

    // A "negative" primitive is material removed, not a feature added. The
    // beam primitive `beamhole.dat` carries two of them to cut into its
    // neighbour, and counting those reported nine holes in a five-hole beam.
    if d.split_whitespace().any(|word| word.trim_end_matches(&[',', '.'][..]) == "Negative") {
        return None;
    }

    // A group is its studs, which the recursion records one by one: "Stud
    // Open Group  2 x  2" is four `stud2.dat`. Read as a stud as well, it
    // put a fifth at its own origin, between them — under a tube a plate
    // could be seated on half a stud out. Any group: open, Duplo, tube.
    if d.starts_with("Stud Placeholder") || d.split_whitespace().any(|w| w == "Group") {
        return None;
    }
    // A pin drawn in pieces — the newer pins are — is pieces of a pin: the
    // ring at its tip, the ribs, the slit, the stop ring of a long one. Read
    // as pins, they put a pin at every rib, pointing every way; the pin they
    // make is put together from them, see [`pins_from_pieces`].
    if is_pin_piece(d) {
        return None;
    }
    // The one socket the library draws with a primitive of its own, the
    // ball's centre at its origin (its `!HELP` puts `joint8ball.dat` there).
    // The rest are modelled by hand; see [`crate::sockets`].
    if d.starts_with("Joint-8 Socket") {
        return Some(ConnectorKind::Socket);
    }
    if d.starts_with("Stud Tube") {
        return Some(ConnectorKind::StudTube);
    }
    if d.starts_with("Stud") {
        return Some(ConnectorKind::Stud);
    }
    if d.starts_with("Peg Hole")
        || d.starts_with("Technic Peg Hole")
        || d.starts_with("Technic Connector Hole")
    {
        return Some(ConnectorKind::PinHole);
    }
    // "Technic Axle Hole ..." is a hole; "Technic Axle Perimeter" is just the
    // outline of one, and "Technic Axle" on its own is the male part.
    if d.starts_with("Technic Axle Hole") {
        return Some(ConnectorKind::AxleHole);
    }
    // The shaft itself is `axle.dat`; its two ends are `axleend*.dat`, and
    // those are what an axle part is actually built from — 3705, "Technic Axle
    //  4", references no `axle.dat` at all and so reported nothing.
    if d == "Technic Axle" || d.starts_with("Technic Axle End") {
        return Some(ConnectorKind::Axle);
    }
    // "Technic Friction Pin 1.0 with Base Collar" is a pin; the classifier
    // used to miss it, and with it every friction pin in the library.
    if d.starts_with("Technic Pin") || d.starts_with("Technic Friction Pin") {
        return Some(ConnectorKind::Pin);
    }
    None
}

/// A pin's half: from its collar to its tip, a beam long.
pub const PIN_HALF: f32 = 20.0;

/// How many connectors a named primitive is: a pin two halves long —
/// `confric3.dat`, "Technic Friction Pin 2.0", the long side of 11214 — is
/// a half from its collar and another on from it, as a long pin drawn whole
/// is; anything else is one.
pub fn halves(description: &str) -> usize {
    let d = description.trim().trim_start_matches('~').trim();
    let what = d.split(" with ").next().unwrap_or(d);
    if classify(d) == Some(ConnectorKind::Pin) && what.split_whitespace().any(|w| w == "2.0") { 2 } else { 1 }
}

/// Whether a description names a piece of a pin rather than a pin: what it
/// is, before any "with" — "Technic Pin 1.0 with Base Collar, Rectangular
/// Centre Hole and Thin Base Ribs" is a pin that has ribs, "Technic
/// Friction Pin Rib" is a rib.
pub fn is_pin_piece(d: &str) -> bool {
    let what = d.split(" with ").next().unwrap_or(d);
    (what.starts_with("Technic Pin") || what.starts_with("Technic Friction Pin"))
        && (what.contains("Collar Half")
            || what.contains("Middle Slit")
            || what.contains("Stop Ring")
            || what.split_whitespace().any(|w| w == "Rib" || w == "Ribs"))
}

/// Whether a connector named inside another one is one of its own.
///
/// Inside a connector, what is named is a piece of it: the end of an axle
/// is drawn with the side edges of an axle hole (`axleend20.dat`), and read
/// as a hole that put an axle hole on every axle with such an end; a pin's
/// ribs, read as pins, put a pin at every rib. Only a hole's mouths and an
/// axle's tips are worth reading inside their own kind — they are where
/// the hole and the axle end.
pub fn counts_inside(outer: Option<ConnectorKind>, kind: ConnectorKind) -> bool {
    match outer {
        None => true,
        Some(outer) => outer == kind && matches!(kind, ConnectorKind::PinHole | ConnectorKind::AxleHole | ConnectorKind::Axle),
    }
}

/// A piece of a pin drawn in pieces, where the part puts it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PinPiece {
    /// The ring at a pin's tip — the library calls it a "collar half" —
    /// at `position`, the pin running back from it along `axis`'s opposite:
    /// `axis` points out of the tip, as a pin's does.
    Tip { position: Vec3, axis: Vec3 },
    /// A long pin's stop ring, which is where its collar is.
    Ring { position: Vec3 },
}

/// Read a primitive as a piece of a pin, from its description and where it
/// is placed.
pub fn pin_piece(description: &str, transform: Mat4) -> Option<PinPiece> {
    let d = description.trim().trim_start_matches('~').trim();
    if !is_pin_piece(d) {
        return None;
    }
    let position = transform.transform_point3(Vec3::ZERO);
    if d.contains("Collar Half") {
        // Drawn as `connect.dat` is, from the collar at its origin out along
        // its -Y: the tip piece sits at the tip looking back along +Y.
        let axis = transform.transform_vector3(Vec3::NEG_Y).try_normalize()?;
        return Some(PinPiece::Tip { position, axis });
    }
    d.contains("Stop Ring").then_some(PinPiece::Ring { position })
}

/// The pins that pins drawn in pieces make: a half — one beam long, from
/// the collar towards the tip — for every beam between the collar and each
/// tip.
///
/// Where the collar is: a long pin's stop ring, when there is one on its
/// line; the middle of a pin with a tip either side of it two halves apart;
/// otherwise a half's length back from the tip, where a pin out of a part's
/// face meets the face. A tip on the line of a pin read whole already is
/// that pin's.
pub fn pins_from_pieces(pieces: &[PinPiece], found: &[Connector]) -> Vec<Connector> {
    const HALF: f32 = PIN_HALF;
    let on_line = |p: Vec3, origin: Vec3, axis: Vec3| {
        let d = p - origin;
        (d - axis * d.dot(axis)).length() <= 1.0
    };
    let mut tips: Vec<(Vec3, Vec3)> = Vec::new();
    for piece in pieces {
        if let PinPiece::Tip { position, axis } = *piece
            && !tips.iter().any(|(p, a)| p.distance(position) <= 0.5 && a.dot(axis) > 0.99)
        {
            tips.push((position, axis));
        }
    }
    let rings: Vec<Vec3> = pieces
        .iter()
        .filter_map(|p| match p {
            PinPiece::Ring { position } => Some(*position),
            PinPiece::Tip { .. } => None,
        })
        .collect();
    let mut out: Vec<Connector> = Vec::new();
    for &(tip, axis) in &tips {
        let read = found.iter().any(|c| {
            c.kind == ConnectorKind::Pin
                && c.axis.dot(axis).abs() > 0.99
                && on_line(c.position, tip, axis)
                && c.position.distance(tip) <= 2.0 * HALF + 1.0
        });
        if read {
            continue;
        }
        // Back along the pin from its tip: the tip facing it, if any.
        let back = -axis;
        let other = tips
            .iter()
            .filter(|(p, a)| a.dot(axis) < -0.99 && on_line(*p, tip, axis) && (*p - tip).dot(back) > 1.0)
            .map(|(p, _)| (*p - tip).dot(back))
            .fold(f32::INFINITY, f32::min);
        let reach = if other.is_finite() { other } else { 2.0 * HALF + 1.0 };
        let ring = rings
            .iter()
            .filter(|r| on_line(**r, tip, axis))
            .map(|r| (*r - tip).dot(back))
            .filter(|t| *t > 1.0 && *t < reach - 1.0)
            .fold(f32::INFINITY, f32::min);
        let collar = if ring.is_finite() {
            ring
        } else if (other - 2.0 * HALF).abs() <= 1.5 {
            other * 0.5
        } else {
            HALF
        };
        let start = tip + back * collar;
        let halves = ((collar + 1.0) / HALF).floor().max(1.0) as usize;
        for k in 0..halves {
            out.push(Connector { kind: ConnectorKind::Pin, position: start + axis * (k as f32 * HALF), axis, depth: 0.0, middle: 0.0 });
        }
    }
    out
}

/// Build a connector from a classified primitive and its accumulated transform.
pub fn place(kind: ConnectorKind, transform: Mat4) -> Connector {
    Connector {
        kind,
        position: transform.transform_point3(Vec3::ZERO),
        axis: transform
            .transform_vector3(kind.local_axis())
            .try_normalize()
            .unwrap_or(Vec3::Y),
        // The one socket a primitive draws is the Joint-8's, for a ball of
        // its radius; see [`crate::sockets::BALL_SIZES`].
        depth: if kind == ConnectorKind::Socket { crate::sockets::JOINT8_RADIUS } else { 0.0 },
        middle: 0.0,
    }
}

/// Merge connectors that describe the same physical feature.
///
/// Parts often stack decorated primitives over plain ones — a stud with a
/// printed logo sits exactly where a plain stud would — and both would
/// otherwise be reported.
pub fn dedup(mut connectors: Vec<Connector>, tolerance: f32) -> Vec<Connector> {
    let mut out: Vec<Connector> = Vec::with_capacity(connectors.len());
    // Sorting first makes the result order stable across runs.
    connectors.sort_by(|a, b| {
        (a.kind as u8, a.position.x, a.position.y, a.position.z)
            .partial_cmp(&(b.kind as u8, b.position.x, b.position.y, b.position.z))
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    for c in connectors {
        let duplicate = out.iter().any(|e| {
            e.kind == c.kind
                && e.position.distance(c.position) <= tolerance
                && e.axis.dot(c.axis) > 0.9
        });
        if !duplicate {
            out.push(c);
        }
    }
    out
}

/// Collapse a hole's two mouths into the hole itself.
///
/// A pin records its position at its centre, and a hole has to agree or the
/// two will never meet: a pin seated at a mouth is a pin sticking half out.
/// The library describes holes from both ends — `peghole.dat` twice, once per
/// face — and sometimes from the middle as well, so holes that lie on one line
/// are merged and placed at their mean. How far apart the two mouths
/// furthest apart are is the hole's depth, and midway between them its
/// middle, which is not the mean when a hole is drawn with more primitives
/// at one face than at the other; see [`Connector::middle`].
pub fn merge_holes(connectors: Vec<Connector>, tolerance: f32) -> Vec<Connector> {
    let (groups, mut rest) = hole_lines(connectors, tolerance);
    for group in groups {
        let (origin, axis) = (group[0].position, group[0].axis);
        rest.push(hole_of(&group, origin, axis, None));
    }
    axle_holes_win(rest, tolerance)
}

/// A pin hole where an axle hole is is the axle hole's: a liftarm's end
/// round its axle hole is drawn with the corner pieces of a pin hole's
/// (`Technic Peg Hole Corner`), and read as a pin hole that put one on
/// every such end, where a pin aimed at the axle hole went. An axle hole
/// takes a pin as well.
fn axle_holes_win(holes: Vec<Connector>, tolerance: f32) -> Vec<Connector> {
    let span = |c: &Connector| {
        let half = if c.depth > 0.5 { c.depth * 0.5 } else { 10.0 };
        (c.middle - half, c.middle + half)
    };
    let axle: Vec<Connector> = holes.iter().filter(|c| c.kind == ConnectorKind::AxleHole).copied().collect();
    holes
        .into_iter()
        .filter(|h| {
            h.kind != ConnectorKind::PinHole
                || !axle.iter().any(|a| {
                    if a.axis.dot(h.axis).abs() <= 0.999 || (a.position - h.position).reject_from(h.axis).length() > tolerance {
                        return false;
                    }
                    // Both along the pin hole's own axis from its position.
                    let (hlo, hhi) = span(h);
                    let sign = a.axis.dot(h.axis).signum();
                    let at = (a.position - h.position).dot(h.axis);
                    let (alo, ahi) = span(a);
                    let (alo, ahi) = (at + (alo * sign).min(ahi * sign), at + (alo * sign).max(ahi * sign));
                    hhi.min(ahi) - hlo.max(alo) > 1.0
                })
        })
        .collect()
}

/// How far from a hole's line its bore is drawn, at most: a pin hole's wall
/// is radius 6 and the counterbore its collar sits in radius 8.
const BORE_RADIUS: f32 = 8.3;

/// A gap this long or longer along one line between two stretches of bore
/// is two holes, not one drawn with a gap in its wall: a beam's thickness.
const HOLE_GAP: f32 = 20.0;

/// A face of a part, and which way it faces: out of the part's material.
pub type Face = ([Vec3; 3], Vec3);

/// The stretches of a part's bore along a line, as `(lo, hi)` along `axis`
/// from `origin`, between `from` and `to`: every face all of whose corners
/// are within [`BORE_RADIUS`] of the line and which does not face away from
/// it, merged where they meet. A pin's or an axle's shaft is as near its
/// line as a hole's wall is, and faces out: a blind axle hole in the end of
/// a pin is not as deep as the pin is long.
pub fn bore_along(faces: &[Face], origin: Vec3, axis: Vec3, from: f32, to: f32) -> Vec<(f32, f32)> {
    let mut spans: Vec<(f32, f32)> = faces
        .iter()
        .filter_map(|(tri, normal)| {
            let centroid = (tri[0] + tri[1] + tri[2]) / 3.0;
            let out = (centroid - origin).reject_from(axis).normalize_or_zero();
            if normal.dot(out) > 0.5 {
                return None;
            }
            let (mut lo, mut hi) = (f32::MAX, f32::MIN);
            for v in tri {
                let d = *v - origin;
                let t = d.dot(axis);
                if (d - axis * t).length() > BORE_RADIUS || t < from || t > to {
                    return None;
                }
                lo = lo.min(t);
                hi = hi.max(t);
            }
            Some((lo, hi))
        })
        .collect();
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut merged: Vec<(f32, f32)> = Vec::new();
    for (lo, hi) in spans {
        match merged.last_mut() {
            Some(last) if lo <= last.1 + 0.6 => last.1 = last.1.max(hi),
            _ => merged.push((lo, hi)),
        }
    }
    merged
}

/// How far from its line an axle's shaft is drawn, at most: the cross's
/// arms are radius 6.
const SHAFT_RADIUS: f32 = 6.4;

/// The stretches of a shaft along a line, as [`bore_along`] has a hole's:
/// every face all of whose corners are within [`SHAFT_RADIUS`] of the line,
/// which runs along it rather than across it and does not face into it.
/// A collar, a stop or a ball round the shaft is wider and ends it.
pub fn shaft_along(faces: &[Face], origin: Vec3, axis: Vec3, from: f32, to: f32) -> Vec<(f32, f32)> {
    let mut spans: Vec<(f32, f32)> = faces
        .iter()
        .filter_map(|(tri, normal)| {
            if normal.dot(axis).abs() > 0.5 {
                return None;
            }
            let centroid = (tri[0] + tri[1] + tri[2]) / 3.0;
            let out = (centroid - origin).reject_from(axis).normalize_or_zero();
            if normal.dot(out) < -0.3 {
                return None;
            }
            let (mut lo, mut hi) = (f32::MAX, f32::MIN);
            for v in tri {
                let d = *v - origin;
                let t = d.dot(axis);
                if (d - axis * t).length() > SHAFT_RADIUS || t < from || t > to {
                    return None;
                }
                lo = lo.min(t);
                hi = hi.max(t);
            }
            Some((lo, hi))
        })
        .collect();
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut merged: Vec<(f32, f32)> = Vec::new();
    for (lo, hi) in spans {
        match merged.last_mut() {
            Some(last) if lo <= last.1 + 0.6 => last.1 = last.1.max(hi),
            _ => merged.push((lo, hi)),
        }
    }
    merged
}

/// The far ends of axles drawn with one tip.
///
/// An axle is read by its tips, and one drawn with only one — an axle with
/// a stop at its other end, a towball's, one out of a gear or a pin — was
/// an axle a beam long back from it, whatever its length: 15462, "Technic
/// Axle 5 with Stop", was usable for one of its five. Its shaft says how
/// far it runs: back from the tip as far as the part's faces round its line
/// are a shaft's, to the stop, the collar or the ball that ends it. That
/// end is given as a tip of its own, facing back, so the axle is the
/// stretch between the two as an axle drawn with both tips is.
pub fn lone_axle_ends(connectors: &[Connector], faces: &[Face]) -> Vec<Connector> {
    let tips: Vec<&Connector> = connectors.iter().filter(|c| c.kind == ConnectorKind::Axle).collect();
    let mut out: Vec<Connector> = Vec::new();
    for tip in &tips {
        let on_line = |c: &Connector| {
            c.axis.dot(tip.axis).abs() > 0.98 && (c.position - tip.position).reject_from(tip.axis).length() <= 1.0 && c.position.distance(tip.position) > 1.0
        };
        if tips.iter().any(|c| on_line(c)) || out.iter().any(|c| on_line(c) || c.position.distance(tip.position) < 1.0) {
            continue;
        }
        // Back from the tip, which `axis` points out of.
        let back = -tip.axis;
        let shaft = shaft_along(faces, tip.position, back, -1.0, 400.0);
        let Some(&(_, far)) = shaft.iter().find(|(lo, hi)| *lo <= 1.0 && *hi >= 1.0) else { continue };
        if far < 4.0 {
            continue;
        }
        out.push(Connector { kind: ConnectorKind::Axle, position: tip.position + back * far, axis: back, depth: 0.0, middle: 0.0 });
    }
    out
}

/// [`merge_holes`], with the part's own shape to say where each hole ends.
///
/// The mouths a hole is drawn with say where it ends when it is drawn with
/// two. Drawn from one end only — a gear's axle hole, a Technic brick's,
/// a bent beam's — they said nothing, and the hole was taken to be a beam
/// thick about its one mouth: half of it outside the part, and a pin put
/// in it half a beam out. And every hole on one line was one hole: the two
/// side holes of a Technic brick with an open centre were one, 80 deep,
/// its middle in the hole in the brick, and a pin aimed at either went
/// there. The bore — the part's walls round the line — says both: where
/// a hole ends, and where one hole ends and the next begins.
///
/// A line with no bore drawn round it is merged by its mouths as before.
/// A hole's `position` stays the mean of what it is drawn with, which the
/// connection graph matches against; only a line split in two moves it.
pub fn merge_holes_fitted(connectors: Vec<Connector>, tolerance: f32, faces: &[Face]) -> Vec<Connector> {
    let (groups, mut rest) = hole_lines(connectors, tolerance);
    for group in groups {
        let (origin, axis) = (group[0].position, group[0].axis);
        let along = |c: &Connector| (c.position - origin).dot(axis);
        let (first, last) = group.iter().map(along).fold((f32::MAX, f32::MIN), |(a, b), t| (a.min(t), b.max(t)));
        let bore = bore_along(faces, origin, axis, first - 3.0 * HOLE_GAP, last + 3.0 * HOLE_GAP);
        // The stretch of bore each member is in, if any.
        let stretch_of = |t: f32| bore.iter().position(|(lo, hi)| t >= lo - 1.0 && t <= hi + 1.0);
        let held: Vec<Option<usize>> = group.iter().map(|c| stretch_of(along(c))).collect();
        let mut used: Vec<usize> = held.iter().flatten().copied().collect();
        used.sort_unstable();
        used.dedup();
        if used.is_empty() {
            rest.push(hole_of(&group, origin, axis, None));
            continue;
        }
        // Stretches closer than a beam are one hole with a gap in its wall.
        let mut clusters: Vec<(f32, f32, Vec<usize>)> = Vec::new();
        for s in used {
            let (lo, hi) = bore[s];
            match clusters.last_mut() {
                Some(c) if lo - c.1 < HOLE_GAP => {
                    c.1 = c.1.max(hi);
                    c.2.push(s);
                }
                _ => clusters.push((lo, hi, vec![s])),
            }
        }
        let mut members: Vec<Vec<Connector>> = vec![Vec::new(); clusters.len()];
        for (c, s) in group.iter().zip(&held) {
            let t = along(c);
            let at = match s {
                Some(s) => clusters.iter().position(|cl| cl.2.contains(s)),
                None => None,
            }
            .unwrap_or_else(|| {
                // Nearest along the line.
                let gap = |cl: &(f32, f32, Vec<usize>)| if t < cl.0 { cl.0 - t } else if t > cl.1 { t - cl.1 } else { 0.0 };
                (0..clusters.len()).min_by(|a, b| gap(&clusters[*a]).total_cmp(&gap(&clusters[*b]))).unwrap_or(0)
            });
            members[at].push(*c);
        }
        // The part's own pins and axles on this line are no bore: a hollow
        // pin is as round inside as a hole is, and a blind hole in its end
        // was read as deep as the pin is long.
        let solid: Vec<(f32, f32)> = rest
            .iter()
            .filter(|c| matches!(c.kind, ConnectorKind::Pin | ConnectorKind::Axle) && c.axis.dot(axis).abs() > 0.99)
            .filter(|c| (c.position - origin).reject_from(axis).length() <= 1.0)
            .map(|c| {
                let t = (c.position - origin).dot(axis);
                // A pin runs a half from its collar; an axle is read by its
                // tips, so a tip stands for the beam behind it.
                let run = c.axis.dot(axis).signum() * if c.kind == ConnectorKind::Pin { 20.0 } else { -20.0 };
                (t.min(t + run), t.max(t + run))
            })
            .collect();
        for (cluster, members) in clusters.iter().zip(members) {
            if members.is_empty() {
                continue;
            }
            let (mut lo, mut hi) = (cluster.0, cluster.1);
            let (first, last) = members.iter().map(along).fold((f32::MAX, f32::MIN), |(a, b), t| (a.min(t), b.max(t)));
            for (s0, s1) in &solid {
                if *s0 >= last - 0.5 {
                    hi = hi.min(*s0).max(last);
                } else if *s1 <= first + 0.5 {
                    lo = lo.max(*s1).min(first);
                }
            }
            rest.push(hole_of(&members, origin, axis, Some((lo, hi))));
        }
    }
    axle_holes_win(rest, tolerance)
}

/// The holes among some connectors, gathered by line, and everything else.
fn hole_lines(connectors: Vec<Connector>, tolerance: f32) -> (Vec<Vec<Connector>>, Vec<Connector>) {
    let mut holes: Vec<Vec<Connector>> = Vec::new();
    let mut rest = Vec::new();
    for c in connectors {
        // Only the declared holes: two clips side by side on one line are two
        // clips, and the shapes a bar hole is read from are joined already.
        if c.kind.axis_is_directional() || !c.kind.is_declared() {
            rest.push(c);
            continue;
        }
        let group = holes.iter_mut().find(|group| {
            let first = group[0];
            // Same line: parallel axes, and the offset between the two centres
            // has no component across the axis.
            // A pin hole and an axle hole on one line are two holes.
            let parallel = first.axis.dot(c.axis).abs() > 0.999;
            let across = (c.position - first.position).reject_from(first.axis);
            first.kind == c.kind && parallel && across.length() <= tolerance
        });
        match group {
            Some(group) => group.push(c),
            None => holes.push(vec![c]),
        }
    }
    (holes, rest)
}

/// One hole from what it is drawn with, along `axis` from `origin`: as deep
/// as its mouths are apart and its `bore`, when one is drawn, together.
///
/// The bore is read only for a hole drawn from one end: drawn from both, its
/// mouths say where it ends, as they always have — a boss or a counterbore
/// beside a hole is bore too, and a pin put in there would have gone deeper
/// than the face it is meant to be flush on.
fn hole_of(group: &[Connector], origin: Vec3, axis: Vec3, bore: Option<(f32, f32)>) -> Connector {
    let along = |c: &Connector| (c.position - origin).dot(axis);
    let mut lo = group.iter().map(along).fold(f32::INFINITY, f32::min);
    let mut hi = group.iter().map(along).fold(f32::NEG_INFINITY, f32::max);
    let mean = group.iter().map(along).sum::<f32>() / group.len() as f32;
    if let Some((blo, bhi)) = bore
        && hi - lo < 1.0
    {
        lo = lo.min(blo);
        hi = hi.max(bhi);
    }
    let centre = group.iter().map(|c| c.position).sum::<Vec3>() / group.len() as f32;
    Connector { kind: group[0].kind, position: centre, axis, depth: hi - lo, middle: (lo + hi) * 0.5 - mean }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptions_sort_studs_from_tubes() {
        // Real description lines from the official library.
        assert_eq!(classify("Stud"), Some(ConnectorKind::Stud));
        assert_eq!(classify("Stud Open"), Some(ConnectorKind::Stud));
        assert_eq!(classify("Stud Open without Base Edges"), Some(ConnectorKind::Stud));
        assert_eq!(classify("Stud with LEGO Logo - Non-3D Thin Lines"), Some(ConnectorKind::Stud));
        assert_eq!(classify("Stud Tube Solid"), Some(ConnectorKind::StudTube));
        assert_eq!(classify("Stud Tube Open"), Some(ConnectorKind::StudTube));
        assert_eq!(
            classify("Stud Tube Open without Base Edges"),
            Some(ConnectorKind::StudTube)
        );
    }

    #[test]
    fn a_pin_two_halves_long_is_two_halves() {
        // Verbatim from p/confric3.dat and p/confric.dat.
        assert_eq!(halves("Technic Friction Pin 2.0 with Base Collar and Rectangular Centre Hole"), 2);
        assert_eq!(halves("Technic Friction Pin 1.0 with Base Collar"), 1);
        assert_eq!(halves("Technic Axle End 20 LDU"), 1);
        assert_eq!(halves("Stud"), 1);
    }

    #[test]
    fn a_friction_pin_is_a_pin() {
        // Verbatim from p/confric.dat. 6558, "Technic Pin Long with Friction
        // and Slot", reported no connectors at all until this.
        assert_eq!(
            classify("Technic Friction Pin 1.0 with Base Collar"),
            Some(ConnectorKind::Pin)
        );
        assert_eq!(
            classify("Technic Friction Pin 1.0 without Base Collar"),
            Some(ConnectorKind::Pin)
        );
    }

    #[test]
    fn a_holes_two_mouths_become_one_hole_at_its_centre() {
        let mouth = |y: f32, axis: Vec3| Connector {
            kind: ConnectorKind::PinHole,
            position: Vec3::new(0.0, y, 40.0),
            axis,
            depth: 0.0,
            middle: 0.0,
        };
        let merged = merge_holes(vec![mouth(-10.0, Vec3::Y), mouth(10.0, Vec3::NEG_Y)], 0.5);
        assert_eq!(merged.len(), 1, "one hole, not two");
        assert_eq!(merged[0].position, Vec3::new(0.0, 0.0, 40.0), "at the centre");
        assert_eq!(merged[0].depth, 20.0, "as deep as its mouths are apart");
    }

    #[test]
    fn a_hole_drawn_more_at_one_end_is_still_centred_between_its_mouths() {
        // A bush, as the library draws its hole: three primitives at one
        // face and two at the other. The mean of them is a third of the way
        // along, and stays the hole's position, which the rig reads.
        let mouth = |z: f32| Connector { kind: ConnectorKind::AxleHole, position: Vec3::new(0.0, 9.0, z), axis: Vec3::Z, depth: 0.0, middle: 0.0 };
        let merged = merge_holes(vec![mouth(-10.0), mouth(-10.0), mouth(10.0), mouth(-10.0), mouth(10.0)], 0.5);
        assert_eq!(merged.len(), 1);
        let middle = merged[0].position + merged[0].axis * merged[0].middle;
        assert!(middle.distance(Vec3::new(0.0, 9.0, 0.0)) < 1e-4, "{middle}");
        assert_eq!(merged[0].depth, 20.0);
    }

    /// A hole's wall about `axis` through `at`, radius 6, from `lo` to `hi`
    /// along it: eight quads, as triangles, facing the line.
    fn wall(at: Vec3, axis: Vec3, lo: f32, hi: f32) -> Vec<Face> {
        shaft(at, axis, lo, hi).into_iter().map(|(tri, n)| (tri, -n)).collect()
    }

    /// A pin's or an axle's surface: the same, facing out.
    fn shaft(at: Vec3, axis: Vec3, lo: f32, hi: f32) -> Vec<Face> {
        let side = if axis.y.abs() > 0.9 { Vec3::X } else { Vec3::Y };
        let (u, v) = (axis.cross(side).normalize(), axis.cross(axis.cross(side)).normalize());
        let ring = |t: f32, k: usize| {
            let a = k as f32 * std::f32::consts::TAU / 8.0;
            at + axis * t + (u * a.cos() + v * a.sin()) * 6.0
        };
        (0..8)
            .flat_map(|k| {
                let (a, b, c, d) = (ring(lo, k), ring(lo, k + 1), ring(hi, k + 1), ring(hi, k));
                let out = ((a + c) * 0.5 - at).reject_from(axis).normalize();
                [([a, b, c], out), ([a, c, d], out)]
            })
            .collect()
    }

    #[test]
    fn a_hole_drawn_from_one_end_is_as_deep_as_its_bore() {
        // A gear's axle hole: one primitive at its mouth, y 10, the bore
        // running from there to y 30. It was a beam thick about the mouth.
        let mouth = Connector { kind: ConnectorKind::AxleHole, position: Vec3::new(0.0, 10.0, 0.0), axis: Vec3::Y, depth: 0.0, middle: 0.0 };
        let fitted = merge_holes_fitted(vec![mouth], 1.0, &wall(Vec3::ZERO, Vec3::Y, 10.0, 30.0));
        assert_eq!(fitted.len(), 1);
        let middle = fitted[0].position + fitted[0].axis * fitted[0].middle;
        assert!(middle.distance(Vec3::new(0.0, 20.0, 0.0)) < 1e-3, "{middle}");
        assert!((fitted[0].depth - 20.0).abs() < 1e-3);
        assert_eq!(fitted[0].position, mouth.position, "where it is drawn, for the connection graph");
        // With no bore drawn, it is as it was.
        assert_eq!(merge_holes_fitted(vec![mouth], 1.0, &[]), merge_holes(vec![mouth], 1.0));
    }

    #[test]
    fn a_hollow_pin_is_no_bore() {
        // The same, the pin hollow: its inside faces its line as a hole's
        // wall does, and the pin's own connector says it is a pin.
        let mouth = Connector { kind: ConnectorKind::AxleHole, position: Vec3::ZERO, axis: Vec3::X, depth: 0.0, middle: 0.0 };
        let pin = Connector { kind: ConnectorKind::Pin, position: Vec3::new(10.0, 0.0, 0.0), axis: Vec3::X, depth: 0.0, middle: 0.0 };
        let fitted = merge_holes_fitted(vec![mouth, pin], 1.0, &wall(Vec3::ZERO, Vec3::X, 0.0, 50.0));
        let hole = fitted.iter().find(|c| c.kind == ConnectorKind::AxleHole).expect("the hole");
        assert!((hole.depth - 10.0).abs() < 1e-3, "{hole:?}");
    }

    #[test]
    fn a_shaft_is_no_bore() {
        // 32054, a long pin with a stop bush: a blind axle hole in the bush's
        // end, 10 deep, on the line of the pin running 40 on from it. The
        // pin was read as the hole's wall, and the hole as 60 deep.
        let mouth = Connector { kind: ConnectorKind::AxleHole, position: Vec3::ZERO, axis: Vec3::X, depth: 0.0, middle: 0.0 };
        let mut faces = wall(Vec3::ZERO, Vec3::X, 0.0, 10.0);
        faces.extend(shaft(Vec3::ZERO, Vec3::X, 10.0, 50.0));
        let fitted = merge_holes_fitted(vec![mouth], 1.0, &faces);
        assert!((fitted[0].depth - 10.0).abs() < 1e-3, "{:?}", fitted[0]);
    }

    #[test]
    fn an_axle_with_one_tip_runs_back_to_its_stop() {
        // 15462, Technic Axle 5 with Stop: the tip at x -50, the shaft back
        // to the stop at +48, wider than the shaft.
        let tip = Connector { kind: ConnectorKind::Axle, position: Vec3::new(-50.0, 0.0, 0.0), axis: Vec3::NEG_X, depth: 0.0, middle: 0.0 };
        let mut faces = shaft(Vec3::ZERO, Vec3::X, -50.0, 48.0);
        faces.extend(shaft(Vec3::ZERO, Vec3::X, 48.0, 50.0).into_iter().map(|(tri, n)| (tri.map(|v| Vec3::new(v.x, v.y * 1.4, v.z * 1.4)), n)));
        let ends = lone_axle_ends(&[tip], &faces);
        assert_eq!(ends.len(), 1);
        assert!(ends[0].position.distance(Vec3::new(48.0, 0.0, 0.0)) < 1e-3, "{:?}", ends[0]);
        assert_eq!(ends[0].axis, Vec3::X, "facing back out of the shaft");
        // An axle drawn with both tips is left as it is.
        let other = Connector { position: Vec3::new(48.0, 0.0, 0.0), axis: Vec3::X, ..tip };
        assert!(lone_axle_ends(&[tip, other], &faces).is_empty());
        // So is one with no shaft drawn behind it.
        assert!(lone_axle_ends(&[tip], &[]).is_empty());
    }

    #[test]
    fn two_holes_on_one_line_a_gap_apart_are_two() {
        // The side holes of a Technic brick with an open centre: each a beam
        // deep, z -40..-20 and 20..40, mouths at both ends; nothing between.
        let mouth = |z: f32| Connector { kind: ConnectorKind::PinHole, position: Vec3::new(0.0, 14.0, z), axis: Vec3::Z, depth: 0.0, middle: 0.0 };
        let mut tris = wall(Vec3::new(0.0, 14.0, 0.0), Vec3::Z, -40.0, -20.0);
        tris.extend(wall(Vec3::new(0.0, 14.0, 0.0), Vec3::Z, 20.0, 40.0));
        let mouths = vec![mouth(-40.0), mouth(-20.0), mouth(20.0), mouth(40.0)];
        assert_eq!(merge_holes(mouths.clone(), 1.0).len(), 1, "by their mouths alone, one hole 80 deep");
        let mut fitted = merge_holes_fitted(mouths, 1.0, &tris);
        fitted.sort_by(|a, b| a.position.z.total_cmp(&b.position.z));
        assert_eq!(fitted.len(), 2);
        for (hole, z) in fitted.iter().zip([-30.0, 30.0]) {
            let middle = hole.position + hole.axis * hole.middle;
            assert!(middle.distance(Vec3::new(0.0, 14.0, z)) < 1e-3, "{middle}");
            assert!((hole.depth - 20.0).abs() < 1e-3);
        }
    }

    #[test]
    fn a_hole_with_a_gap_in_its_wall_is_still_one() {
        // Drawn with its counterbores and the wall left out between them.
        let mouth = |y: f32| Connector { kind: ConnectorKind::PinHole, position: Vec3::new(0.0, y, 0.0), axis: Vec3::Y, depth: 0.0, middle: 0.0 };
        let mut tris = wall(Vec3::ZERO, Vec3::Y, 0.0, 2.0);
        tris.extend(wall(Vec3::ZERO, Vec3::Y, 18.0, 20.0));
        let fitted = merge_holes_fitted(vec![mouth(0.0), mouth(20.0)], 1.0, &tris);
        assert_eq!(fitted.len(), 1);
        assert!((fitted[0].depth - 20.0).abs() < 1e-3);
    }

    #[test]
    fn a_pin_hole_and_an_axle_hole_on_one_line_are_two_and_where_both_are_the_axle_hole_is() {
        let mouth = |kind, x: f32| Connector { kind, position: Vec3::new(x, 10.0, 0.0), axis: Vec3::X, depth: 0.0, middle: 0.0 };
        // 15108: a pin hole from x -40 to -20, an axle hole from 2 to 20.
        let mut two = merge_holes(vec![mouth(ConnectorKind::PinHole, -40.0), mouth(ConnectorKind::PinHole, -20.0), mouth(ConnectorKind::AxleHole, 2.0), mouth(ConnectorKind::AxleHole, 20.0)], 0.5);
        two.sort_by(|a, b| a.position.x.total_cmp(&b.position.x));
        assert_eq!(two.iter().map(|c| c.kind).collect::<Vec<_>>(), vec![ConnectorKind::PinHole, ConnectorKind::AxleHole]);
        // 2905: an axle hole, and a pin hole's corner pieces round it.
        let one = merge_holes(vec![mouth(ConnectorKind::AxleHole, -5.0), mouth(ConnectorKind::AxleHole, 5.0), mouth(ConnectorKind::PinHole, 0.0)], 0.5);
        assert_eq!(one.iter().map(|c| c.kind).collect::<Vec<_>>(), vec![ConnectorKind::AxleHole]);
    }

    #[test]
    fn holes_side_by_side_stay_separate() {
        // Two holes 20 LDU apart along the beam share an axis direction but not
        // a line, and merging them would invent a hole between them.
        let hole = |z: f32| Connector {
            kind: ConnectorKind::PinHole,
            position: Vec3::new(0.0, 0.0, z),
            axis: Vec3::Y,
            depth: 0.0,
            middle: 0.0,
        };
        assert_eq!(merge_holes(vec![hole(-20.0), hole(0.0), hole(20.0)], 0.5).len(), 3);
    }

    #[test]
    fn merging_leaves_studs_and_pins_alone() {
        let stud =
            Connector { kind: ConnectorKind::Stud, position: Vec3::ZERO, axis: Vec3::Y, depth: 0.0, middle: 0.0 };
        let pin = Connector { kind: ConnectorKind::Pin, position: Vec3::ZERO, axis: Vec3::X, depth: 0.0, middle: 0.0 };
        assert_eq!(merge_holes(vec![stud, pin], 0.5).len(), 2);
    }

    #[test]
    fn negative_primitives_are_holes_cut_not_holes_offered() {
        // Verbatim from p/npeghol2.dat, which beamhole.dat references twice to
        // cut into the hole next door.
        assert_eq!(classify("Technic Peg Hole Negative with Top Surface Extensions"), None);
        assert_eq!(classify("Technic Axle Hole Negative"), None);
        // The real thing still classifies.
        assert_eq!(classify("Peg Hole"), Some(ConnectorKind::PinHole));
    }

    #[test]
    fn stud_groups_and_placeholders_are_not_connectors() {
        // stug-1x2.dat is two stud.dat references; the recursion counts those.
        assert_eq!(classify("Stud Group  1 x  2"), None);
        assert_eq!(classify("Stud Placeholder (SuperFast-Draw)"), None);
    }

    #[test]
    fn technic_primitives_are_classified() {
        assert_eq!(classify("Peg Hole End"), Some(ConnectorKind::PinHole));
        // This one used to assert `PinHole`, and the assertion was wrong: a
        // five-hole beam reported nine holes because `beamhole.dat` carries
        // two negative peg holes to cut into its neighbour. See
        // `negative_primitives_are_holes_cut_not_holes_offered`.
        assert_eq!(classify("Technic Peg Hole Negative without Top Surface Extensions"), None);
        assert_eq!(classify("Technic Connector Hole Long"), Some(ConnectorKind::PinHole));
        assert_eq!(classify("Technic Axle Hole Closed"), Some(ConnectorKind::AxleHole));
        assert_eq!(classify("Technic Axle"), Some(ConnectorKind::Axle));
        // A long pin's stop ring is a piece of the pin, not one of its own;
        // see `pins_from_pieces`.
        assert_eq!(classify("Technic Pin Long Stop Ring"), None);
    }

    #[test]
    fn groups_are_their_studs_not_one_more() {
        // Verbatim from p/stug2-2x2.dat, p/stug7-1x2.dat, p/stug3-1x2.dat and
        // p/stugel-2x2.dat.
        assert_eq!(classify("Stud Open Group  2 x  2"), None);
        assert_eq!(classify("Stud Duplo Open Group  1 x  2"), None);
        assert_eq!(classify("Stud Tube Open Group  1 x  2"), None);
        assert_eq!(classify("Stud with Electric Contact Group  2 x  2"), None);
        assert_eq!(classify("Stud Open"), Some(ConnectorKind::Stud));
    }

    #[test]
    fn pieces_of_a_pin_are_not_pins() {
        // Verbatim from p/: what 61332, the friction pin drawn in pieces, and
        // its kind are made of.
        for d in [
            "Technic Pin Collar Half with Round Hole and Short Slit",
            "Technic Friction Pin Rib",
            "Technic Friction Pin 3 Ribs 120 Degrees",
            "Technic Friction Pin Long Rib",
            "Technic Friction Pin Long Stop Ring",
            "Technic Pin Long Middle Slit Half with Rectangular Hole",
            "Technic Pin Friction Rib Short with Rounded End",
        ] {
            assert_eq!(classify(d), None, "{d}");
        }
        // Whole pins still are.
        assert_eq!(classify("Technic Friction Pin 1.0 with Base Collar and Rectangular Centre Hole"), Some(ConnectorKind::Pin));
        assert_eq!(classify("Technic Friction Pin Middle Slotted with Split Base Collar"), Some(ConnectorKind::Pin));
        // A pin with ribs is a pin: p/connect7.dat, two of them on 90630.
        assert_eq!(classify("Technic Pin 1.0 with Base Collar, Rectangular Centre Hole and Thin Base Ribs"), Some(ConnectorKind::Pin));
    }

    #[test]
    fn a_connector_inside_another_is_a_piece_of_it() {
        // An axle's end drawn with an axle hole's edges is no hole.
        assert!(!counts_inside(Some(ConnectorKind::Axle), ConnectorKind::AxleHole));
        // A rib inside a pin is no second pin.
        assert!(!counts_inside(Some(ConnectorKind::Pin), ConnectorKind::Pin));
        // A connector hole's two mouths are where it ends; an axle's tip too.
        assert!(counts_inside(Some(ConnectorKind::PinHole), ConnectorKind::PinHole));
        assert!(counts_inside(Some(ConnectorKind::Axle), ConnectorKind::Axle));
        assert!(counts_inside(None, ConnectorKind::Stud));
    }

    #[test]
    fn a_pin_in_pieces_is_two_halves_from_its_middle() {
        // 61332, Technic Pin with Friction Type 2: a tip ring at x ±20 — two
        // of them at each, the halves of the ring — each looking back to the
        // middle.
        let tip = |x: f32| PinPiece::Tip { position: Vec3::new(x, 0.0, 0.0), axis: Vec3::new(x.signum(), 0.0, 0.0) };
        let pins = pins_from_pieces(&[tip(-20.0), tip(-20.0), tip(20.0)], &[]);
        let got: Vec<(Vec3, Vec3)> = pins.iter().map(|c| (c.position, c.axis)).collect();
        assert_eq!(got, vec![(Vec3::ZERO, Vec3::NEG_X), (Vec3::ZERO, Vec3::X)]);
    }

    #[test]
    fn a_long_pin_in_pieces_has_its_collar_at_its_stop_ring() {
        // 42924, Technic Pin Long with Friction Type 2: tips at ±30, the stop
        // ring at +10 — the short side +10..+30, the long one -30..+10.
        let tip = |x: f32| PinPiece::Tip { position: Vec3::new(x, 0.0, 0.0), axis: Vec3::new(x.signum(), 0.0, 0.0) };
        let ring = PinPiece::Ring { position: Vec3::new(10.0, 0.0, 0.0) };
        let mut got: Vec<(f32, f32)> =
            pins_from_pieces(&[tip(-30.0), ring, tip(30.0)], &[]).iter().map(|c| (c.position.x, c.axis.x)).collect();
        got.sort_by(|a, b| a.partial_cmp(b).unwrap());
        assert_eq!(got, vec![(-10.0, -1.0), (10.0, -1.0), (10.0, 1.0)]);
    }

    #[test]
    fn a_pin_out_of_a_face_starts_a_half_back_from_its_tip() {
        let tip = PinPiece::Tip { position: Vec3::new(0.0, 0.0, -40.0), axis: Vec3::NEG_Z };
        let pins = pins_from_pieces(&[tip], &[]);
        assert_eq!(pins.len(), 1);
        assert_eq!(pins[0].position, Vec3::new(0.0, 0.0, -20.0));
        // A tip of a pin read whole already adds nothing.
        let read = Connector { kind: ConnectorKind::Pin, position: Vec3::new(0.0, 0.0, -20.0), axis: Vec3::NEG_Z, depth: 0.0, middle: 0.0 };
        assert!(pins_from_pieces(&[tip], &[read]).is_empty());
    }


    #[test]
    fn an_axle_perimeter_is_geometry_not_a_hole() {
        // The same primitive outlines a shaft in an axle part and a hole in a
        // beam, so it says nothing on its own.
        assert_eq!(classify("Technic Axle Perimeter"), None);
    }

    #[test]
    fn an_axle_is_recognised_by_its_ends() {
        assert_eq!(classify("Technic Axle End Beveled"), Some(ConnectorKind::Axle));
        assert_eq!(classify("Technic Axle End Surface"), Some(ConnectorKind::Axle));
        assert_eq!(classify("Technic Axle"), Some(ConnectorKind::Axle));
        // A hole is still a hole.
        assert_eq!(classify("Technic Axle Hole Closed"), Some(ConnectorKind::AxleHole));
    }

    #[test]
    fn the_leading_tilde_on_obsolete_primitives_is_ignored() {
        assert_eq!(classify("~Technic Peg Hole Corner"), Some(ConnectorKind::PinHole));
    }

    #[test]
    fn plain_geometry_is_not_a_connector() {
        for d in ["Circle 1.0", "Box with 5 Faces", "Cylinder 1.0", "Disc 1.0"] {
            assert_eq!(classify(d), None, "for {d}");
        }
    }

    #[test]
    fn a_stud_at_the_origin_points_up_after_the_y_flip() {
        let placed = place(ConnectorKind::Stud, crate::LDRAW_TO_LITOR);
        assert_eq!(placed.position, Vec3::ZERO);
        // LDraw -Y is up; the flip makes it our +Y.
        assert!((placed.axis - Vec3::Y).length() < 1e-5, "axis = {}", placed.axis);
    }

    /// The reference matrix, not the primitive, decides which way a tube faces.
    /// Both matrices below are copied out of `parts/s/3001s01.dat`.
    #[test]
    fn a_brick_s_studs_point_up_and_its_tubes_point_down() {
        let stud_ref = Mat4::from_cols_array_2d(&[
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [30.0, 0.0, 10.0, 1.0],
        ]);
        // `1 16 20 4 0 1 0 0 0 -5 0 0 0 1 stud4.dat` — note the negative Y.
        let tube_ref = Mat4::from_cols_array_2d(&[
            [1.0, 0.0, 0.0, 0.0],
            [0.0, -5.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [20.0, 4.0, 0.0, 1.0],
        ]);

        let stud = place(ConnectorKind::Stud, crate::LDRAW_TO_LITOR * stud_ref);
        let tube = place(ConnectorKind::StudTube, crate::LDRAW_TO_LITOR * tube_ref);

        assert!((stud.axis - Vec3::Y).length() < 1e-5, "stud axis {}", stud.axis);
        assert!((tube.axis - Vec3::NEG_Y).length() < 1e-5, "tube axis {}", tube.axis);
        assert!(stud.axis.dot(tube.axis) < -0.99);
    }

    #[test]
    fn a_hole_s_axis_is_a_line_not_a_direction() {
        assert!(ConnectorKind::Stud.axis_is_directional());
        assert!(!ConnectorKind::PinHole.axis_is_directional());
        assert!(!ConnectorKind::AxleHole.axis_is_directional());
    }

    #[test]
    fn mates_are_symmetric() {
        for k in ConnectorKind::ALL {
            if k != ConnectorKind::Clip {
                assert_eq!(k.mate().mate(), k, "{k:?}");
            }
            assert_ne!(k.is_male(), k.mate().is_male(), "{k:?}");
        }
    }

    #[test]
    fn every_kind_is_listed_once() {
        let mut seen: Vec<u8> = ConnectorKind::ALL.iter().map(|k| *k as u8).collect();
        seen.dedup();
        assert_eq!(seen, (0..ConnectorKind::ALL.len() as u8).collect::<Vec<_>>());
    }

    #[test]
    fn coincident_connectors_collapse() {
        let at = |x: f32| Connector { kind: ConnectorKind::Stud, position: Vec3::new(x, 0.0, 0.0), axis: Vec3::Y, depth: 0.0, middle: 0.0 };
        // A plain stud and a logo stud in the same place are one feature.
        let merged = dedup(vec![at(0.0), at(0.2), at(20.0)], 1.0);
        assert_eq!(merged.len(), 2);
    }

    #[test]
    fn different_kinds_in_one_place_are_kept_apart() {
        let stud = Connector { kind: ConnectorKind::Stud, position: Vec3::ZERO, axis: Vec3::Y, depth: 0.0, middle: 0.0 };
        let tube = Connector { kind: ConnectorKind::StudTube, position: Vec3::ZERO, axis: Vec3::NEG_Y, depth: 0.0, middle: 0.0 };
        assert_eq!(dedup(vec![stud, tube], 1.0).len(), 2);
    }
}
