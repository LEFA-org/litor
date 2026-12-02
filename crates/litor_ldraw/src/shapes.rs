//! Connectors read off the round shapes a part is built from.
//!
//! Studs, pins and axles are *named*: a primitive's description says what it
//! is ([`crate::connectors::classify`]). Bars, clips, balls and click hinges
//! mostly are not — of 247 clip parts only 44 reference a clip primitive, and
//! a bar is a plain cylinder. What they do have is a **size the system is
//! built to**, drawn with the same unit primitives everything else is:
//!
//! * A bar is 3.2 mm across: a cylinder of radius 4 LDU, its faces outward.
//! * What takes a bar wraps the same radius from the inside — the faces
//!   inward, which LDraw says with `BFC INVERTNEXT`. All the way round is a
//!   **bar hole** (an open stud, a hollow round plate); part of the way, a
//!   third to most of a turn, is a **clip**. Every clip primitive in the
//!   library is drawn that way, and so are the clips modelled by hand.
//! * A ball is a sphere, a socket a sphere turned inside out, both at the
//!   radius a ball joint has.
//! * A click hinge is drawn with the library's `Click Lock Hinge`
//!   primitives, single finger or dual: the dimples and knobs on its pivot
//!   are small circles on the hinge line.
//!
//! Radius alone was measured and refused as a test once: the 84 bar parts and
//! the hinge parts carry a thousand radius-4 cylinders between them. Radius
//! *and which way the faces point and how far round they go* is a different
//! test, and the one that matters is still downstream: a clip is only joined
//! when a bar lies on its line.
//!
//! * The hinges of before the click hinge are drawn with `h1.dat` and
//!   `h2.dat`, two fingers and three, and read where those are placed.
//!
//! Turntables are not read here: no primitive draws one and no shape tells
//! one apart from any other ring. Their names do; see `litor_parts`.

use glam::{Mat4, Vec3};

use crate::connectors::{Connector, ConnectorKind};

/// A bar's radius, in LDU.
pub const BAR_RADIUS: f32 = 4.0;
/// How far a radius may be off and still be that size: drawing error.
const RADIUS_SLOP: f32 = 0.15;
/// The radii a click hinge's pivot circles are drawn at.
const HINGE_RADII: std::ops::RangeInclusive<f32> = 2.0..=4.5;
/// Shorter than this is a bead or a fillet, not a bar.
const MIN_BAR: f32 = 4.0;
/// A clip or a hole at least this long.
const MIN_GRIP: f32 = 2.0;
/// How much of a turn the inward faces cover, at least, to be a clip, and to
/// be a hole.
const CLIP_WRAP: f32 = 0.35;
const HOLE_WRAP: f32 = 0.9;
/// How much of a turn an outward cylinder covers to be a bar: a bar with
/// truncated sides is three quarters of one.
const BAR_WRAP: f32 = 0.7;
/// A ball is at least half a sphere; a socket a quarter of one, its cup.
const BALL_WRAP: f32 = 0.5;
const SOCKET_WRAP: f32 = 0.25;
/// Pieces of one line this far apart or less are one stretch: a plate's bore
/// and its open stud's, with a ring between them.
const JOIN_GAP: f32 = 2.0;
/// Points on a hinge line this close together are one hinge.
const HINGE_GAP: f32 = 9.0;

/// What a round primitive is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Round {
    /// `N-Dcyli.dat`, `N-Dcylo.dat`, `N-Dcylc.dat`: radius 1 about +Y, from 0
    /// to 1.
    Cylinder,
    /// `N-8sphe.dat`: radius 1 about the origin.
    Sphere,
    /// `N-Ddisc.dat`, `N-Dedge.dat`: a circle of radius 1 in the XZ plane.
    Circle,
}

/// Where in the part a primitive sits, which decides what it may be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Within {
    /// Plain body geometry.
    Body,
    /// Inside a stud primitive: an open stud's bore takes a bar.
    Stud,
    /// Inside any other named connector, whose round shapes are its own.
    Connector,
    /// Inside a stud tube: its own, but for a bore a pin goes through that
    /// runs on through the part — a Technic plate's holes are drawn half
    /// in the plate and half in the tubes under it.
    Tube,
    /// Inside a `Click Lock Hinge` primitive; `true` for the dual finger.
    Hinge(bool),
}

/// One round primitive as the part places it.
#[derive(Debug, Clone, Copy)]
pub struct Piece {
    pub round: Round,
    /// How much of a full turn it covers, `N/D`.
    pub fraction: f32,
    /// The accumulated transform, in Litor space.
    pub transform: Mat4,
    /// Its faces point inward: an odd number of `INVERTNEXT`s above it.
    pub inward: bool,
    pub within: Within,
}

/// What a referenced file is, if it is one of the round primitives: its
/// shape and how much of a turn it covers. Names are normalised (`8/1-4cyli.dat`).
pub fn round_of(name: &str) -> Option<(Round, f32)> {
    let stem = name.rsplit('/').next()?.strip_suffix(".dat")?;
    let (n, rest) = stem.split_once('-')?;
    let d_len = rest.find(|c: char| !c.is_ascii_digit())?;
    let (d, shape) = rest.split_at(d_len);
    let (n, d): (f32, f32) = (n.parse().ok()?, d.parse().ok()?);
    if d <= 0.0 || n <= 0.0 || n > d {
        return None;
    }
    let round = match shape {
        "cyli" | "cylo" | "cylc" | "cyli2" | "cylo2" => Round::Cylinder,
        "sphe" => Round::Sphere,
        "disc" | "edge" => Round::Circle,
        _ => return None,
    };
    Some((round, n / d))
}

/// What a click hinge primitive is, from its description: `Some(true)` for
/// the dual finger, `Some(false)` for the single one.
pub fn hinge_of(description: &str) -> Option<bool> {
    let d = description.trim().trim_start_matches('~').trim();
    let rest = d.strip_prefix("Click Lock Hinge")?;
    if rest.contains("Dual Finger") {
        Some(true)
    } else if rest.contains("Single Finger") {
        Some(false)
    } else {
        None
    }
}

/// What a finger hinge primitive is, from its description — the hinges of
/// before the click hinge, `h1.dat` and `h2.dat`: `Some(true)` for the
/// three fingers, which the two go between, `Some(false)` for the two.
pub fn finger_hinge_of(description: &str) -> Option<bool> {
    match description.trim().trim_start_matches('~').trim() {
        "Hinge Plate 3 Fingers" => Some(true),
        "Hinge Plate 2 Fingers" => Some(false),
        _ => None,
    }
}

/// A finger hinge where its primitive is placed: the line its fingers turn
/// about, through the knobs on them at y 10, along z, at their middle.
/// Both primitives draw it there, so two halves of a hinge put together —
/// a 4276 and a 4275 face to face — have theirs in one place.
pub fn finger_hinge(fork: bool, transform: Mat4) -> Connector {
    Connector {
        kind: if fork { ConnectorKind::HingeFork } else { ConnectorKind::HingeFinger },
        position: transform.transform_point3(Vec3::new(0.0, 10.0, 0.0)),
        axis: transform.transform_vector3(Vec3::Z).normalize_or(Vec3::Z),
        depth: 0.0,
        middle: 0.0,
    }
}

/// A piece's circle: centre, unit axis, radius — when it is round, not
/// squashed or sheared.
fn circle(piece: &Piece) -> Option<(Vec3, Vec3, f32, f32)> {
    let m = piece.transform;
    let (a, y, c) = (m.x_axis.truncate(), m.y_axis.truncate(), m.z_axis.truncate());
    let (ra, rc) = (a.length(), c.length());
    if ra <= 1e-4 || rc <= 1e-4 || (ra - rc).abs() > RADIUS_SLOP.max(0.02 * ra) {
        return None;
    }
    if (a / ra).dot(c / rc).abs() > 0.02 {
        return None;
    }
    let base = m.w_axis.truncate();
    match piece.round {
        Round::Cylinder => {
            let length = y.length();
            if length <= 1e-3 {
                return None;
            }
            let axis = y / length;
            // Square to the circle, or it is a sloped cut, not a cylinder.
            if axis.dot(a / ra).abs() > 0.02 || axis.dot(c / rc).abs() > 0.02 {
                return None;
            }
            Some((base, axis, (ra + rc) * 0.5, length))
        }
        Round::Circle => Some((base, (a / ra).cross(c / rc).normalize_or(Vec3::Y), (ra + rc) * 0.5, 0.0)),
        Round::Sphere => {
            let ry = y.length();
            if (ry - ra).abs() > RADIUS_SLOP.max(0.02 * ra) {
                return None;
            }
            Some((base, Vec3::Y, (ra + rc + ry) / 3.0, 0.0))
        }
    }
}

/// A line's direction with one sign, so two pieces on it compare equal.
fn canonical(d: Vec3) -> Vec3 {
    let k = if d.x.abs() >= d.y.abs() && d.x.abs() >= d.z.abs() {
        d.x
    } else if d.y.abs() >= d.z.abs() {
        d.y
    } else {
        d.z
    };
    if k < 0.0 { -d } else { d }
}

/// A stretch of one line, and how much of a turn its faces cover there.
struct Stretch {
    origin: Vec3,
    axis: Vec3,
    lo: f32,
    hi: f32,
    /// Σ fraction × length, over the pieces in it.
    wrapped: f32,
}

impl Stretch {
    fn wrap(&self) -> f32 {
        let length = self.hi - self.lo;
        if length <= 1e-3 { 0.0 } else { self.wrapped / length }
    }

    fn at(&self, t: f32) -> Vec3 {
        self.origin + self.axis * t
    }
}

/// Pieces of one radius and one facing, gathered into stretches of line:
/// collinear, and touching or overlapping along it.
fn stretches(pieces: &[(Vec3, Vec3, f32, f32)]) -> Vec<Stretch> {
    let mut lines: Vec<(Vec3, Vec3, Vec<(f32, f32, f32)>)> = Vec::new();
    for &(base, axis, length, fraction) in pieces {
        let line = lines.iter_mut().find(|(origin, along, _)| {
            let d = base - *origin;
            along.dot(axis).abs() > 0.999 && (d - *along * d.dot(*along)).length() <= 0.5
        });
        let (origin, along, spans) = match line {
            Some(line) => line,
            None => {
                lines.push((base, canonical(axis), Vec::new()));
                lines.last_mut().expect("just pushed")
            }
        };
        // The cylinder runs from its base along its own +Y, which may be
        // either way along the canonical direction.
        let t0 = (base - *origin).dot(*along);
        let t1 = t0 + length * if axis.dot(*along) > 0.0 { 1.0 } else { -1.0 };
        spans.push((t0.min(t1), t0.max(t1), fraction));
    }
    let mut out = Vec::new();
    for (origin, axis, mut spans) in lines {
        spans.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut current: Option<Stretch> = None;
        for (lo, hi, fraction) in spans {
            match &mut current {
                Some(s) if lo <= s.hi + JOIN_GAP => {
                    s.hi = s.hi.max(hi);
                    s.wrapped += fraction * (hi - lo);
                }
                _ => {
                    if let Some(done) = current.take() {
                        out.push(done);
                    }
                    current = Some(Stretch { origin, axis, lo, hi, wrapped: fraction * (hi - lo) });
                }
            }
        }
        out.extend(current);
    }
    out
}

/// The connectors the round shapes make, in the same space as the pieces.
pub fn derive(pieces: &[Piece]) -> Vec<Connector> {
    let mut out = Vec::new();
    let mut outward = Vec::new();
    let mut inward = Vec::new();
    let mut spheres: Vec<(Vec3, f32, bool, f32)> = Vec::new();
    let mut hinge_points: Vec<(bool, Vec3, Vec3)> = Vec::new();

    for piece in pieces {
        let Some((centre, axis, radius, length)) = circle(piece) else { continue };
        match (piece.within, piece.round) {
            (Within::Hinge(fork), Round::Cylinder | Round::Circle) if HINGE_RADII.contains(&radius) => {
                hinge_points.push((fork, centre + axis * (length * 0.5), axis));
            }
            (Within::Hinge(_) | Within::Connector | Within::Tube, _) => {}
            (within, Round::Cylinder) if (radius - BAR_RADIUS).abs() <= RADIUS_SLOP => {
                // A stud's outside is its own; its bore is a bar hole.
                match (piece.inward, within) {
                    (true, _) => inward.push((centre, axis, length, piece.fraction)),
                    (false, Within::Body) => outward.push((centre, axis, length, piece.fraction)),
                    _ => {}
                }
            }
            (Within::Body, Round::Sphere) if crate::sockets::is_ball_size(radius) => {
                let same = spheres.iter_mut().find(|(c, r, inside, _)| {
                    *inside == piece.inward && c.distance(centre) <= 0.5 && (r - radius).abs() <= 0.3
                });
                match same {
                    Some(s) => s.3 += piece.fraction,
                    None => spheres.push((centre, radius, piece.inward, piece.fraction)),
                }
            }
            _ => {}
        }
    }

    for s in stretches(&outward) {
        if s.hi - s.lo >= MIN_BAR && s.wrap() >= BAR_WRAP {
            // Both ends, so the bar is the stretch between them, as an
            // axle is its two tips.
            out.push(Connector { kind: ConnectorKind::Bar, position: s.at(s.lo), axis: s.axis, depth: 0.0, middle: 0.0 });
            out.push(Connector { kind: ConnectorKind::Bar, position: s.at(s.hi), axis: s.axis, depth: 0.0, middle: 0.0 });
        }
    }
    for s in stretches(&inward) {
        if s.hi - s.lo < MIN_GRIP {
            continue;
        }
        let wrap = s.wrap();
        let kind = if wrap >= HOLE_WRAP {
            ConnectorKind::BarHole
        } else if wrap >= CLIP_WRAP {
            ConnectorKind::Clip
        } else {
            continue;
        };
        out.push(Connector { kind, position: s.at((s.lo + s.hi) * 0.5), axis: s.axis, depth: 0.0, middle: 0.0 });
    }
    for (centre, radius, inside, wrapped) in spheres {
        let kind = match inside {
            false if wrapped >= BALL_WRAP => ConnectorKind::Ball,
            true if wrapped >= SOCKET_WRAP => ConnectorKind::Socket,
            _ => continue,
        };
        // A ball's size is its radius, carried in `depth`: only a ball of
        // the socket's size goes in it.
        out.push(Connector { kind, position: centre, axis: Vec3::Y, depth: crate::sockets::ball_size(radius), middle: 0.0 });
    }
    out.extend(hinges(&hinge_points));
    out
}

/// A Technic pin hole's radius.
const PIN_RADIUS: f32 = 6.0;
/// A bore shorter than a plate is thick is a recess — a minifig leg's
/// socket for its hip, a Duplo tube's mouth — not a hole.
const MIN_BORE: f32 = 7.5;

/// A stretch of a round bore a pin fits, along `axis` from `origin`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bore {
    pub origin: Vec3,
    pub axis: Vec3,
    pub lo: f32,
    pub hi: f32,
}

/// Bores a pin fits, drawn by hand rather than with a hole primitive: a
/// pin hole's radius from the inside, all the way round, at least some of
/// it in the part's own body rather than in a stud tube — every tube is
/// round inside at that radius, and only a tube a hole in the plate above
/// runs into is a hole. Whether it is open at both ends, which is what
/// tells a hole from a socket a stud goes into, the part's faces say; see
/// [`crate::Library::load`].
pub fn pin_bores(pieces: &[Piece]) -> Vec<Bore> {
    let mut all = Vec::new();
    let mut body = Vec::new();
    for piece in pieces {
        if !piece.inward || piece.round != Round::Cylinder || !matches!(piece.within, Within::Body | Within::Tube) {
            continue;
        }
        let Some((centre, axis, radius, length)) = circle(piece) else { continue };
        if (radius - PIN_RADIUS).abs() > RADIUS_SLOP {
            continue;
        }
        all.push((centre, axis, length, piece.fraction));
        if piece.within == Within::Body {
            body.push((centre, axis, length, piece.fraction));
        }
    }
    if body.is_empty() {
        return Vec::new();
    }
    let body = stretches(&body);
    stretches(&all)
        .into_iter()
        .filter(|s| s.hi - s.lo >= MIN_BORE && s.wrap() >= HOLE_WRAP)
        .filter(|s| {
            body.iter().any(|b| {
                let d = b.origin - s.origin;
                let t = (b.at(b.lo) - s.origin).dot(s.axis);
                b.axis.dot(s.axis).abs() > 0.999 && d.reject_from(s.axis).length() <= 0.5 && t >= s.lo - 0.5 && t <= s.hi + 0.5
            })
        })
        .map(|s| Bore { origin: s.origin, axis: s.axis, lo: s.lo, hi: s.hi })
        .collect()
}

/// A click hinge's pivot circles, gathered by line and by nearness along it:
/// the two dimples of a single finger, the knobs either side of a dual one.
/// The hinge is at their middle, which is where the other half's sits.
fn hinges(points: &[(bool, Vec3, Vec3)]) -> Vec<Connector> {
    let mut lines: Vec<(bool, Vec3, Vec3, Vec<f32>)> = Vec::new();
    for &(fork, at, axis) in points {
        let axis = canonical(axis);
        let line = lines.iter_mut().find(|(f, origin, along, _)| {
            let d = at - *origin;
            *f == fork && along.dot(axis).abs() > 0.999 && (d - *along * d.dot(*along)).length() <= 0.5
        });
        match line {
            Some((_, origin, along, ts)) => ts.push((at - *origin).dot(*along)),
            None => lines.push((fork, at, axis, vec![0.0])),
        }
    }
    let mut out = Vec::new();
    for (fork, origin, axis, mut ts) in lines {
        ts.sort_by(f32::total_cmp);
        let kind = if fork { ConnectorKind::HingeFork } else { ConnectorKind::HingeFinger };
        let mut group: Vec<f32> = Vec::new();
        for t in ts {
            if group.last().is_some_and(|last| t - last > HINGE_GAP) {
                out.push(hinge_at(kind, origin, axis, &group));
                group.clear();
            }
            group.push(t);
        }
        if !group.is_empty() {
            out.push(hinge_at(kind, origin, axis, &group));
        }
    }
    out
}

fn hinge_at(kind: ConnectorKind, origin: Vec3, axis: Vec3, ts: &[f32]) -> Connector {
    let mid = (ts[0] + ts[ts.len() - 1]) * 0.5;
    Connector { kind, position: origin + axis * mid, axis, depth: 0.0, middle: 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cylinder(at: Vec3, radius: f32, length: f32, fraction: f32, inward: bool) -> Piece {
        Piece {
            round: Round::Cylinder,
            fraction,
            transform: Mat4::from_cols(
                (Vec3::X * radius).extend(0.0),
                (Vec3::Y * length).extend(0.0),
                (Vec3::Z * radius).extend(0.0),
                at.extend(1.0),
            ),
            inward,
            within: Within::Body,
        }
    }

    fn kinds(found: &[Connector]) -> Vec<ConnectorKind> {
        found.iter().map(|c| c.kind).collect()
    }

    #[test]
    fn primitive_names_say_their_shape_and_how_far_round() {
        assert_eq!(round_of("4-4cyli.dat"), Some((Round::Cylinder, 1.0)));
        assert_eq!(round_of("8/1-4cyli.dat"), Some((Round::Cylinder, 0.25)));
        assert_eq!(round_of("48/5-16cylo.dat"), Some((Round::Cylinder, 5.0 / 16.0)));
        assert_eq!(round_of("4-8sphe.dat"), Some((Round::Sphere, 0.5)));
        assert_eq!(round_of("4-4disc.dat"), Some((Round::Circle, 1.0)));
        // A ring and a cone are not a circle at the radius their matrix says.
        assert_eq!(round_of("4-4ring3.dat"), None);
        assert_eq!(round_of("4-4con3.dat"), None);
        assert_eq!(round_of("stud.dat"), None);
        assert_eq!(round_of("box5.dat"), None);
    }

    #[test]
    fn finger_hinge_primitives_say_which_half_they_are_and_turn_where_their_knobs_are() {
        // Verbatim from p/h1.dat and p/h2.dat.
        assert_eq!(finger_hinge_of("Hinge Plate 2 Fingers"), Some(false));
        assert_eq!(finger_hinge_of("Hinge Plate 3 Fingers"), Some(true));
        assert_eq!(finger_hinge_of("Click Lock Hinge Single Finger for Plate Top"), None);
        // 4276b's: `1 16 20 4 0 0 1 0 1 0 0 0 0 1 h1.dat`.
        let placed = Mat4::from_cols_array(&[0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 20.0, 4.0, 0.0, 1.0]);
        let hinge = finger_hinge(false, placed);
        assert_eq!(hinge.kind, ConnectorKind::HingeFinger);
        assert!((hinge.position - Vec3::new(30.0, 4.0, 0.0)).length() < 1e-5, "{hinge:?}");
        assert!(hinge.axis.z.abs() > 0.99);
    }

    #[test]
    fn click_hinge_primitives_say_which_half_they_are() {
        // Verbatim from p/clh2.dat, p/clh10.dat and p/clh-base.dat.
        assert_eq!(hinge_of("Click Lock Hinge Single Finger for Plate Top"), Some(false));
        assert_eq!(hinge_of("Click Lock Hinge Half Dual Finger 7-Position"), Some(true));
        assert_eq!(hinge_of("Click Lock Hinge - Base without Fingers"), None);
        assert_eq!(hinge_of("Hinge Arm 2 Finger"), None);
    }

    #[test]
    fn a_whole_radius_four_cylinder_is_a_bar_and_its_two_ends() {
        let found = derive(&[cylinder(Vec3::ZERO, 4.0, 40.0, 1.0, false)]);
        assert_eq!(kinds(&found), [ConnectorKind::Bar, ConnectorKind::Bar]);
        assert!((found[0].position.distance(found[1].position) - 40.0).abs() < 1e-4);
    }

    #[test]
    fn the_same_radius_inside_out_is_a_hole_or_a_clip_by_how_far_round() {
        // The bore of 85861, Plate 1 x 1 Round with Open Stud: the plate's
        // three LDU and the open stud's four, one hole through both.
        let hole = derive(&[cylinder(Vec3::ZERO, 4.0, 3.0, 1.0, true), cylinder(Vec3::new(0.0, 3.0, 0.0), 4.0, 4.0, 1.0, true)]);
        assert_eq!(kinds(&hole), [ConnectorKind::BarHole]);
        assert!((hole[0].position - Vec3::new(0.0, 3.5, 0.0)).length() < 1e-4, "at the middle: {}", hole[0].position);
        // Drawn the other way along its line — LDraw's Y is down — it is the
        // same hole in the same place.
        let down = derive(&[cylinder(Vec3::new(0.0, 3.0, 0.0), 4.0, -3.0, 1.0, true), cylinder(Vec3::new(0.0, 7.0, 0.0), 4.0, -4.0, 1.0, true)]);
        assert_eq!(kinds(&down), [ConnectorKind::BarHole]);
        assert!((down[0].position - Vec3::new(0.0, 3.5, 0.0)).length() < 1e-4, "at the middle: {}", down[0].position);
        // A thick C-clip wraps five eighths of a turn.
        assert_eq!(kinds(&derive(&[cylinder(Vec3::ZERO, 4.0, 8.0, 0.625, true)])), [ConnectorKind::Clip]);
        // Two halves of one, as clip15.dat draws it.
        let halves = [cylinder(Vec3::ZERO, 4.0, 8.0, 5.0 / 16.0, true), cylinder(Vec3::ZERO, 4.0, 8.0, 5.0 / 16.0, true)];
        assert_eq!(kinds(&derive(&halves)), [ConnectorKind::Clip]);
        // A quarter turn is a rounded corner.
        assert!(derive(&[cylinder(Vec3::ZERO, 4.0, 8.0, 0.25, true)]).is_empty());
    }

    #[test]
    fn other_radii_short_bars_and_fillets_are_nothing() {
        assert!(derive(&[cylinder(Vec3::ZERO, 6.0, 40.0, 1.0, false)]).is_empty(), "a pin's radius");
        assert!(derive(&[cylinder(Vec3::ZERO, 4.0, 2.0, 1.0, false)]).is_empty(), "a bead");
        assert!(derive(&[cylinder(Vec3::ZERO, 4.0, 20.0, 0.25, false)]).is_empty(), "a rounded edge");
    }

    #[test]
    fn a_stud_s_outside_is_not_a_bar_but_its_bore_is_a_hole() {
        let mut outside = cylinder(Vec3::ZERO, 4.0, 8.0, 1.0, false);
        outside.within = Within::Stud;
        let mut bore = cylinder(Vec3::ZERO, 4.0, 4.0, 1.0, true);
        bore.within = Within::Stud;
        assert_eq!(kinds(&derive(&[outside, bore])), [ConnectorKind::BarHole]);
        let mut pin = cylinder(Vec3::ZERO, 4.0, 8.0, 1.0, false);
        pin.within = Within::Connector;
        assert!(derive(&[pin]).is_empty());
    }

    #[test]
    fn a_sheared_cylinder_is_not_read() {
        let mut p = cylinder(Vec3::ZERO, 4.0, 8.0, 1.0, false);
        p.transform.x_axis = Vec3::new(4.35, 0.0, 6.3254).extend(0.0);
        assert!(derive(&[p]).is_empty());
    }

    #[test]
    fn a_ball_is_half_a_sphere_or_more_and_a_socket_a_cup() {
        let sphere = |fraction: f32, inward: bool| Piece {
            round: Round::Sphere,
            fraction,
            transform: Mat4::from_scale_rotation_translation(Vec3::splat(8.0), glam::Quat::IDENTITY, Vec3::new(0.0, 10.0, 0.0)),
            inward,
            within: Within::Body,
        };
        let ball = derive(&[sphere(1.0, false)]);
        assert_eq!(kinds(&ball), [ConnectorKind::Ball]);
        assert_eq!(ball[0].position, Vec3::new(0.0, 10.0, 0.0));
        assert_eq!(kinds(&derive(&[sphere(0.5, true)])), [ConnectorKind::Socket]);
        assert!(derive(&[sphere(0.25, false)]).is_empty(), "a rounded corner");
        // A bar's hemispherical end is a bar's size, not a ball's.
        let mut end = sphere(0.5, false);
        end.transform = Mat4::from_scale(Vec3::splat(4.0));
        assert!(derive(&[end]).is_empty());
    }

    #[test]
    fn a_click_hinge_is_at_the_middle_of_its_pivot_circles() {
        let circle = |x: f32, fork: bool| Piece {
            round: Round::Circle,
            fraction: 1.0,
            // Axis along X: the circle's plane is YZ.
            transform: Mat4::from_cols(
                (Vec3::Y * 3.0).extend(0.0),
                (Vec3::X).extend(0.0),
                (Vec3::Z * 3.0).extend(0.0),
                Vec3::new(x, 0.0, 4.0).extend(1.0),
            ),
            inward: false,
            within: Within::Hinge(fork),
        };
        // The knobs either side of a dual finger.
        let fork = derive(&[circle(-4.0, true), circle(-3.0, true), circle(3.0, true), circle(4.0, true)]);
        assert_eq!(kinds(&fork), [ConnectorKind::HingeFork]);
        assert!((fork[0].position - Vec3::new(0.0, 0.0, 4.0)).length() < 1e-4);
        assert!(fork[0].axis.x.abs() > 0.99);
        // Two single fingers a hinge apart are two hinges.
        let two = derive(&[circle(-22.0, false), circle(-18.0, false), circle(18.0, false), circle(22.0, false)]);
        assert_eq!(kinds(&two), [ConnectorKind::HingeFinger, ConnectorKind::HingeFinger]);
    }
}
