//! Axle holes drawn by hand.
//!
//! A hole an axle goes in is mostly drawn with one of the library's axle
//! hole primitives, which name it ([`crate::connectors::classify`]). A few
//! parts draw the cross themselves, out of rectangles, quads, cones and
//! rings, no two alike: the centre of 3648a's and 3648b's gears, the cones
//! and sensors that have one under them. There is no primitive to read
//! there, and no shape that the pieces have in common — but the *result* is
//! the same in each: a cross, four arms 4 LDU wide, running out to a radius
//! of 6, with walls that run along the axis.
//!
//! That is what this looks for, in the faces. Along each of the three axes
//! of the part it collects the walls that run along it and stand square
//! across one of the two other axes, and looks for a pair of walls 4 apart
//! in each of those directions — the arms' sides, which cross each other
//! in the middle — with the arm's end 5 to 8 out from the centre, in all
//! four ways. Where they stand over the same stretch of the axis and
//! nothing is in the way along it, and the cross is open at an end, that
//! is a hole.
//!
//! The walls have to face the void — nine tenths of their area face the
//! middle of the cross — which is what tells a hole from an axle of the same
//! section, and from the ribs of a tube, whose walls face the other way: the
//! ribs of a fez, the claws of a tow hook, the points of a train track all
//! have the walls, 4 apart, and run on past where an arm ends. And an axle
//! is closed at both ends where a hole is not. A cross whose arms are
//! shorter or wider is something else — a slot, a window — and is not an
//! axle's. The axis is one of the part's own: the parts this is for are all
//! drawn with their hole along one.

use glam::Vec3;

use crate::connectors::{Connector, ConnectorKind};

/// What an axle's arm is across, LDU, and how far from that a wall may be.
const ARM: f32 = 4.0;
const ARM_SLOP: f32 = 0.5;
/// How far from the centre the end of an arm is, at least and at most: the
/// cross runs out to a radius of 6, and its end is an arc a little in from
/// that at the corners of the arm. Gears draw it out to 7.5 along two of
/// the arms, and a pocket round it, a wall running out to 10 and more, which
/// is not the arm.
const TIP_MIN: f32 = 5.0;
const TIP_MAX: f32 = 8.0;
/// The furthest in a wall may start: the arm's side starts where the other
/// arm's ends, or a little further out where the corner is cut.
const FOOT_MAX: f32 = 4.6;
/// How much of the walls' area faces in, to the cross's middle, at least: all
/// of a hole's does, and a rib's or an axle's none. A little less is let go
/// for a face drawn the other way round.
const INWARD_MIN: f32 = 0.9;
/// A hole at least this long.
const MIN_LENGTH: f32 = 3.0;
/// Walls on one plane are within this of it, and stretches of the axis closer
/// than this are one.
const PLANE_SLOP: f32 = 0.15;
const JOIN_GAP: f32 = 0.6;
/// A face this much across the axis is not a wall along it.
const ALONG: f32 = 0.02;
/// Faces smaller than this are not walls.
const MIN_AREA: f32 = 0.05;
/// How many pairs of walls to try the others against, at most: a part
/// drawn with a thousand parallel walls is not a hole.
const MAX_PAIRS: usize = 64;

/// A wall along an axis, standing square across one of the two others.
#[derive(Debug, Clone, Copy)]
struct Wall {
    /// Across which of the two axes `u` (0) and `v` (1) it stands.
    side: u8,
    plane: f32,
    /// Its extent across the other way, and along the axis.
    across: (f32, f32),
    along: (f32, f32),
    /// Its area, and which way its face points across: +1 or -1.
    area: f32,
    facing: f32,
}

fn merge(mut spans: Vec<(f32, f32)>) -> Vec<(f32, f32)> {
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out: Vec<(f32, f32)> = Vec::new();
    for (lo, hi) in spans {
        match out.last_mut() {
            Some(last) if lo <= last.1 + JOIN_GAP => last.1 = last.1.max(hi),
            _ => out.push((lo, hi)),
        }
    }
    out
}

fn intersect(a: &[(f32, f32)], b: &[(f32, f32)]) -> Vec<(f32, f32)> {
    let mut out = Vec::new();
    for x in a {
        for y in b {
            let (lo, hi) = (x.0.max(y.0), x.1.min(y.1));
            if hi - lo > 1e-3 {
                out.push((lo, hi));
            }
        }
    }
    out
}

/// The axle holes drawn as crosses in these faces, as the connectors at their
/// mouths — a hole open at both ends has two, as one drawn with primitives
/// does — except where `found` has an axle hole, or an axle, on the line
/// already.
pub fn axle_holes(triangles: &[[Vec3; 3]], found: &[Connector]) -> Vec<Connector> {
    let mut out: Vec<Connector> = Vec::new();
    for axis in 0..3 {
        let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
        let walls = walls_along(triangles, axis, u, v);
        if walls.len() < 8 {
            continue;
        }
        let direction = {
            let mut d = Vec3::ZERO;
            d[axis] = 1.0;
            d
        };
        for (cu, cv, spans, inward) in crosses(&walls) {
            // The walls face the void: a hole's do, an axle's and a rib's do not.
            if inward < INWARD_MIN {
                continue;
            }
            for (lo, hi) in spans {
                if hi - lo < MIN_LENGTH {
                    continue;
                }
                let at = |along: f32| {
                    let mut p = Vec3::ZERO;
                    p[axis] = along;
                    p[u] = cu;
                    p[v] = cv;
                    p
                };
                // An axle hole the part has already, or an axle on the
                // line, which this would be the mould of.
                let drawn = |c: &Connector| {
                    matches!(c.kind, ConnectorKind::AxleHole | ConnectorKind::Axle)
                        && c.axis.dot(direction).abs() > 0.99
                        && (c.position - at(lo)).reject_from(direction).length() <= 1.5
                };
                if found.iter().chain(out.iter()).any(drawn) {
                    continue;
                }
                let Some((open_lo, open_hi)) = clear_along(triangles, direction, at((lo + hi) * 0.5), (hi - lo) * 0.5) else { continue };
                if !corners_solid(triangles, [at(lo + (hi - lo) * 0.3), at(lo + (hi - lo) * 0.7)], direction, (u, v), (hi - lo) + 6.0) {
                    continue;
                }
                // A mouth is where the cross comes out of a face of the part;
                // where it opens into a cavity there is none.
                if open_lo && mouth_face(triangles, at(lo), -direction, (u, v)) {
                    out.push(Connector { kind: ConnectorKind::AxleHole, position: at(lo), axis: -direction, depth: 0.0, middle: 0.0 });
                }
                if open_hi && mouth_face(triangles, at(hi), direction, (u, v)) {
                    out.push(Connector { kind: ConnectorKind::AxleHole, position: at(hi), axis: direction, depth: 0.0, middle: 0.0 });
                }
            }
        }
    }
    out
}

/// The faces that run along `axis` and stand square across `u` or `v`.
fn walls_along(triangles: &[[Vec3; 3]], axis: usize, u: usize, v: usize) -> Vec<Wall> {
    let mut walls = Vec::new();
    for t in triangles {
        let n = (t[1] - t[0]).cross(t[2] - t[0]);
        let area = n.length() * 0.5;
        if area < MIN_AREA {
            continue;
        }
        let n = n.normalize();
        if n[axis].abs() > ALONG {
            continue;
        }
        let (side, across, other) = if n[u].abs() > 0.98 {
            (0, u, v)
        } else if n[v].abs() > 0.98 {
            (1, v, u)
        } else {
            continue;
        };
        let plane = (t[0][across] + t[1][across] + t[2][across]) / 3.0;
        if t.iter().any(|p| (p[across] - plane).abs() > 0.05) {
            continue;
        }
        let range = |k: usize| t.iter().fold((f32::MAX, f32::MIN), |(lo, hi), p| (lo.min(p[k]), hi.max(p[k])));
        walls.push(Wall { side, plane, across: range(other), along: range(axis), area, facing: n[across].signum() });
    }
    walls
}

/// The crosses the walls make: where each is across the axis, and the
/// stretches of the axis along which all eight sides of its arms are there.
fn crosses(walls: &[Wall]) -> Vec<(f32, f32, Vec<(f32, f32)>, f32)> {
    // The planes each way, by tenth of an LDU.
    let key = |p: f32| (p * 10.0).round() as i32;
    let mut planes: [Vec<i32>; 2] = Default::default();
    for w in walls {
        planes[w.side as usize].push(key(w.plane));
    }
    for p in &mut planes {
        p.sort_unstable();
        p.dedup();
    }
    // A pair is two walls `ARM` apart: the void between them.
    let pairs = |planes: &[i32]| -> Vec<(f32, f32)> {
        let mut out = Vec::new();
        for (i, &a) in planes.iter().enumerate() {
            for &b in &planes[i + 1..] {
                let width = (b - a) as f32 * 0.1;
                if width > ARM + ARM_SLOP {
                    break;
                }
                if (width - ARM).abs() <= ARM_SLOP {
                    out.push((a as f32 * 0.1, b as f32 * 0.1));
                }
            }
        }
        out.truncate(MAX_PAIRS);
        out
    };
    let (u_pairs, v_pairs) = (pairs(&planes[0]), pairs(&planes[1]));

    let mut found: Vec<(f32, f32, Vec<(f32, f32)>, f32)> = Vec::new();
    for &(u0, u1) in &u_pairs {
        for &(v0, v1) in &v_pairs {
            let (cu, cv) = ((u0 + u1) * 0.5, (v0 + v1) * 0.5);
            let Some((spans, inward)) = cross_at(walls, (u0, u1), (v0, v1), (cu, cv)) else { continue };
            // The same cross found through nearby planes.
            if found.iter().any(|(fu, fv, s, _)| (fu - cu).abs() < 0.6 && (fv - cv).abs() < 0.6 && *s == spans) {
                continue;
            }
            found.push((cu, cv, spans, inward));
        }
    }
    found
}

/// The stretches along the axis over which the eight sides of the cross about
/// `centre`, whose walls stand at `us` and `vs`, are all drawn, each reaching
/// out to an arm's end.
fn cross_at(walls: &[Wall], us: (f32, f32), vs: (f32, f32), centre: (f32, f32)) -> Option<(Vec<(f32, f32)>, f32)> {
    let near = |a: f32, b: f32| (a - b).abs() <= PLANE_SLOP;
    // How much of the walls' area faces in, to the centre line, and how much
    // there is.
    let (mut inward, mut total) = (0.0f32, 0.0f32);
    // One side of an arm: the wall at `plane` across `side`, on the `sign`
    // side of the centre along it, reaching out to the arm's end.
    let mut side = |side: u8, plane: f32, c: f32, sign: f32| -> Option<Vec<(f32, f32)>> {
        let mut spans = Vec::new();
        let mut tip = false;
        let across_centre = if side == 0 { centre.0 } else { centre.1 };
        for w in walls.iter().filter(|w| w.side == side && near(w.plane, plane)) {
            // The wall's extent measured out from the centre, along the arm.
            let (a, b) = if sign > 0.0 { (w.across.0 - c, w.across.1 - c) } else { (c - w.across.1, c - w.across.0) };
            // Not on this arm, starting beyond its foot, or running on past
            // an arm's end: a wall of something else on the plane.
            if b < 0.5 || a > FOOT_MAX || b > TIP_MAX + 0.2 {
                continue;
            }
            tip |= b >= TIP_MIN;
            spans.push(w.along);
            total += w.area;
            if w.facing * (across_centre - w.plane) > 0.0 {
                inward += w.area;
            }
        }
        tip.then(|| merge(spans))
    };
    let sides = [
        (0u8, us.0, centre.1, 1.0f32),
        (0, us.0, centre.1, -1.0),
        (0, us.1, centre.1, 1.0),
        (0, us.1, centre.1, -1.0),
        (1, vs.0, centre.0, 1.0),
        (1, vs.0, centre.0, -1.0),
        (1, vs.1, centre.0, 1.0),
        (1, vs.1, centre.0, -1.0),
    ];
    let mut common: Option<Vec<(f32, f32)>> = None;
    for (which, plane, c, sign) in sides {
        let spans = side(which, plane, c, sign)?;
        common = Some(match common {
            None => spans,
            Some(before) => intersect(&before, &spans),
        });
        if common.as_ref().is_some_and(Vec::is_empty) {
            return None;
        }
    }
    common.map(|c| (merge(c), if total > 0.0 { inward / total } else { 0.0 }))
}

/// Whether the line through `middle` along `axis`, `half` each way, is clear,
/// and at which ends it is open: `None` when something is in the way inside
/// or both ends are closed, and otherwise whether the lower and the upper end
/// are open. Looked for along the cross's middle and a way out along each
/// arm, where an axle goes; only the middle says whether an end is closed.
fn clear_along(triangles: &[[Vec3; 3]], axis: Vec3, middle: Vec3, half: f32) -> Option<(bool, bool)> {
    let side = if axis.y.abs() > 0.9 { Vec3::X } else { Vec3::Y };
    let (u, v) = (axis.cross(side).normalize(), axis.cross(axis.cross(side)).normalize());
    // Up the axis, and down it.
    let mut open = [false; 2];
    for (k, offset) in [Vec3::ZERO, u * 4.0, -u * 4.0, v * 4.0, -v * 4.0].into_iter().enumerate() {
        for (e, dir) in [axis, -axis].into_iter().enumerate() {
            let from = middle + offset;
            let nearest = triangles.iter().filter_map(|t| crate::hit(from, dir, t)).fold(f32::INFINITY, f32::min);
            if nearest < half - 0.4 {
                return None;
            }
            if k == 0 {
                open[e] = nearest > half + 0.4;
            }
        }
    }
    (open[0] || open[1]).then_some((open[1], open[0]))
}

/// Whether the four corners between the arms are solid: a face along the
/// axis from a point 3.5 out each way, within `reach` — the end of what the
/// hole is cut in. A hole has material round it. The ribs of a tube and the
/// slots of a hat are crosses to the walls, with air in the corners.
fn corners_solid(triangles: &[[Vec3; 3]], centres: [Vec3; 2], axis: Vec3, (u, v): (usize, usize), reach: f32) -> bool {
    let unit = |k: usize, sign: f32| {
        let mut d = Vec3::ZERO;
        d[k] = sign;
        d
    };
    [(1.0, 1.0), (1.0, -1.0), (-1.0, 1.0), (-1.0, -1.0)].into_iter().all(|(su, sv)| {
        centres.iter().any(|centre| {
            let from = *centre + unit(u, 3.5 * su) + unit(v, 3.5 * sv);
            [axis, -axis].into_iter().any(|dir| triangles.iter().filter_map(|t| crate::hit(from, dir, t)).fold(f32::INFINITY, f32::min) <= reach)
        })
    })
}

/// Whether the cross comes out of a face at `end`: the corners between its
/// arms, just inside, have a face a little way out along `outward` — at three
/// of the four, a corner being cut off by a chamfer.
fn mouth_face(triangles: &[[Vec3; 3]], end: Vec3, outward: Vec3, (u, v): (usize, usize)) -> bool {
    let unit = |k: usize, sign: f32| {
        let mut d = Vec3::ZERO;
        d[k] = sign;
        d
    };
    let corners = [(1.0, 1.0), (1.0, -1.0), (-1.0, 1.0), (-1.0, -1.0)].into_iter().filter(|(su, sv)| {
        let from = end - outward * 0.3 + unit(u, 3.5 * su) + unit(v, 3.5 * sv);
        triangles.iter().filter_map(|t| crate::hit(from, outward, t)).fold(f32::INFINITY, f32::min) <= 1.0
    });
    corners.count() >= 3
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A quad as two triangles, wound so that its normal is `normal`.
    fn quad(a: Vec3, b: Vec3, c: Vec3, d: Vec3, normal: Vec3) -> Vec<[Vec3; 3]> {
        let t = [[a, b, c], [a, c, d]];
        t.into_iter().map(|t| if (t[1] - t[0]).cross(t[2] - t[0]).dot(normal) >= 0.0 { t } else { [t[0], t[2], t[1]] }).collect()
    }

    /// The walls of a cross-shaped channel along Z from `lo` to `hi`, centred
    /// on `centre` in X and Y, arms `arm` wide running out `tip`.
    fn channel(centre: (f32, f32), lo: f32, hi: f32, arm: f32, tip: f32) -> Vec<[Vec3; 3]> {
        let h = arm * 0.5;
        // The outline: along each arm's lower side, round its end, back
        // along its upper side to the corner, and on to the next arm.
        let mut outline: Vec<(f32, f32)> = Vec::new();
        for k in 0..4 {
            let rot = |x: f32, y: f32| match k {
                0 => (x, y),
                1 => (-y, x),
                2 => (-x, -y),
                _ => (y, -x),
            };
            outline.push(rot(h, -h));
            outline.push(rot(tip, -h));
            outline.push(rot(tip, h));
            outline.push(rot(h, h));
        }
        let mut faces = Vec::new();
        for i in 0..outline.len() {
            let (p, q) = (outline[i], outline[(i + 1) % outline.len()]);
            if (p.0 - q.0).abs() < 1e-4 && (p.1 - q.1).abs() < 1e-4 {
                continue;
            }
            let (a, b) = (Vec3::new(centre.0 + p.0, centre.1 + p.1, lo), Vec3::new(centre.0 + q.0, centre.1 + q.1, lo));
            let (c, d) = (Vec3::new(b.x, b.y, hi), Vec3::new(a.x, a.y, hi));
            faces.extend(quad(a, b, c, d, Vec3::new(-(q.1 - p.1), q.0 - p.0, 0.0)));
        }
        faces
    }

    /// The corners between the arms of a cross at `centre`, closed at both
    /// ends: what a hole through a part is cut in, with the cross left open.
    fn block(centre: (f32, f32), lo: f32, hi: f32) -> Vec<[Vec3; 3]> {
        let mut faces = Vec::new();
        for z in [lo, hi] {
            for (sx, sy) in [(1.0f32, 1.0f32), (1.0, -1.0), (-1.0, 1.0), (-1.0, -1.0)] {
                let c = |x: f32, y: f32| Vec3::new(centre.0 + sx * x, centre.1 + sy * y, z);
                faces.extend(quad(c(2.5, 2.5), c(12.0, 2.5), c(12.0, 12.0), c(2.5, 12.0), Vec3::Z));
            }
        }
        faces
    }

    /// The same cross as a solid, closed at both ends: an axle.
    fn axle(centre: (f32, f32), lo: f32, hi: f32) -> Vec<[Vec3; 3]> {
        let mut faces = channel(centre, lo, hi, 4.0, 6.0);
        for z in [lo, hi] {
            let c = |x: f32, y: f32| Vec3::new(centre.0 + x, centre.1 + y, z);
            faces.extend(quad(c(-6.0, -6.0), c(6.0, -6.0), c(6.0, 6.0), c(-6.0, 6.0), Vec3::Z));
        }
        faces
    }

    #[test]
    fn a_cross_shaped_channel_is_an_axle_hole() {
        let mut faces = channel((3.0, -2.0), -10.0, 10.0, 4.0, 6.0);
        faces.extend(block((3.0, -2.0), -10.0, 10.0));
        let holes = axle_holes(&faces, &[]);
        assert_eq!(holes.len(), 2, "a mouth at each end: {holes:?}");
        assert!(holes.iter().all(|h| h.kind == ConnectorKind::AxleHole && h.axis.dot(Vec3::Z).abs() > 0.99));
        let mut at: Vec<f32> = holes.iter().map(|h| h.position.z).collect();
        at.sort_by(f32::total_cmp);
        assert_eq!(at, [-10.0, 10.0]);
        assert!(holes.iter().all(|h| (h.position.x - 3.0).abs() < 0.2 && (h.position.y + 2.0).abs() < 0.2), "{holes:?}");
        // Along either of the other axes as well, by the same walls.
        for (turn, along) in [(0usize, Vec3::X), (1, Vec3::Y)] {
            let turned: Vec<[Vec3; 3]> = faces
                .iter()
                .map(|t| {
                    t.map(|p| match turn {
                        0 => Vec3::new(p.z, p.x, p.y),
                        _ => Vec3::new(p.y, p.z, p.x),
                    })
                })
                .collect();
            let holes = axle_holes(&turned, &[]);
            assert_eq!(holes.len(), 2, "{along}");
            assert!(holes.iter().all(|h| h.axis.dot(along).abs() > 0.99), "{along}");
        }
    }

    #[test]
    fn a_cross_whose_walls_face_out_is_no_hole() {
        // The channel's walls the other way round: the surface of a solid.
        let mut faces: Vec<[Vec3; 3]> = channel((0.0, 0.0), -10.0, 10.0, 4.0, 6.0).into_iter().map(|t| [t[0], t[2], t[1]]).collect();
        faces.extend(block((0.0, 0.0), -10.0, 10.0));
        assert!(axle_holes(&faces, &[]).is_empty());
    }

    #[test]
    fn a_face_wound_the_wrong_way_is_let_go() {
        // One wall in thirty turned over, as a mirrored quarter of a drawing
        // sometimes is.
        let mut faces: Vec<[Vec3; 3]> = channel((0.0, 0.0), -10.0, 10.0, 4.0, 6.0);
        faces[1] = [faces[1][0], faces[1][2], faces[1][1]];
        faces.extend(block((0.0, 0.0), -10.0, 10.0));
        assert_eq!(axle_holes(&faces, &[]).len(), 2);
    }

    #[test]
    fn the_same_cross_closed_at_both_ends_is_an_axle_and_no_hole() {
        assert!(axle_holes(&axle((0.0, 0.0), -10.0, 10.0), &[]).is_empty());
    }

    #[test]
    fn a_cross_with_air_in_its_corners_is_ribs_and_no_hole() {
        // The same walls with nothing round them.
        assert!(axle_holes(&channel((0.0, 0.0), -10.0, 10.0, 4.0, 6.0), &[]).is_empty());
    }

    #[test]
    fn a_cross_of_another_size_is_not_an_axles() {
        // Arms too wide, too short, too thin.
        for (arm, tip, what) in [(6.0, 8.0, "wide"), (4.0, 4.0, "short"), (2.0, 6.0, "thin")] {
            let mut faces = channel((0.0, 0.0), -10.0, 10.0, arm, tip);
            faces.extend(block((0.0, 0.0), -10.0, 10.0));
            assert!(axle_holes(&faces, &[]).is_empty(), "{what}");
        }
    }

    #[test]
    fn an_axle_hole_the_part_has_already_is_not_drawn_twice() {
        let mut faces = channel((0.0, 0.0), -10.0, 10.0, 4.0, 6.0);
        faces.extend(block((0.0, 0.0), -10.0, 10.0));
        let mouth = Connector { kind: ConnectorKind::AxleHole, position: Vec3::new(0.0, 0.0, 10.0), axis: Vec3::Z, depth: 0.0, middle: 0.0 };
        assert!(axle_holes(&faces, &[mouth]).is_empty());
    }

    #[test]
    fn a_cross_with_something_across_it_is_no_hole() {
        // A disc across the channel, a few LDU past its middle.
        let mut faces = channel((0.0, 0.0), -10.0, 10.0, 4.0, 6.0);
        faces.extend(block((0.0, 0.0), -10.0, 10.0));
        faces.extend(quad(Vec3::new(-7.0, -7.0, 3.0), Vec3::new(7.0, -7.0, 3.0), Vec3::new(7.0, 7.0, 3.0), Vec3::new(-7.0, 7.0, 3.0), Vec3::Z));
        assert!(axle_holes(&faces, &[]).is_empty());
    }

    #[test]
    fn a_hole_closed_at_one_end_has_its_one_mouth() {
        let mut faces = channel((0.0, 0.0), -10.0, 10.0, 4.0, 6.0);
        faces.extend(block((0.0, 0.0), -10.0, 10.0));
        faces.extend(quad(Vec3::new(-7.0, -7.0, 10.0), Vec3::new(7.0, -7.0, 10.0), Vec3::new(7.0, 7.0, 10.0), Vec3::new(-7.0, 7.0, 10.0), Vec3::Z));
        let holes = axle_holes(&faces, &[]);
        assert_eq!(holes.len(), 1, "{holes:?}");
        assert_eq!(holes[0].position.z, -10.0, "the open end");
    }
}
