//! Where a ball goes into a part.
//!
//! A ball is drawn as a sphere, nearly always with the library's sphere
//! primitive, and [`crate::shapes`] reads it off that. Its socket is not:
//! of the forty-odd parts the library names a ball socket, eight are drawn
//! with the `Joint-8 Socket` primitives and none with a sphere turned inside
//! out. The rest are modelled by hand, each its own way — a towball socket
//! as a bore of the ball's radius with a slit along it, a Technic one as a
//! cup of flat facets, a Constraction one as a ring of quarter cylinders —
//! and no shape is common to them but the one that matters: a ball of the
//! system's size fits there, touching the part all round and going into it
//! nowhere much.
//!
//! So that is what is looked for. Every face that faces a point a ball's
//! radius in front of it votes for that point; where the votes gather, a
//! ball is tried, and moved about until it touches the most of the part
//! it can without going into it by more than a socket's lips grip it. It
//! is a socket when it is held over enough of the directions round it.
//!
//! Only a part that names a socket is fitted — the cost is in the trying,
//! and a hollow anywhere a ball would fit is not a socket for being one.

use std::collections::HashMap;

use glam::Vec3;

use crate::connectors::{Connector, ConnectorKind, Face};

/// The radii balls are drawn at, LDU: a towball and a Joint-8 ball, a
/// Technic and Bionicle ball joint, and the two large Technic balls.
pub const BALL_SIZES: [f32; 4] = [8.0, 12.81, 22.5, 24.0];

/// The Joint-8 ball's radius, LDU.
pub const JOINT8_RADIUS: f32 = 8.0;

/// Whether a sphere is one of [`BALL_SIZES`], within drawing error.
pub fn is_ball_size(radius: f32) -> bool {
    BALL_SIZES.iter().any(|s| (radius - s).abs() <= 0.015 * s + 0.08)
}

/// The size a sphere is, as one of [`BALL_SIZES`]: its radius drawn to
/// within drawing error is the size's.
pub fn ball_size(radius: f32) -> f32 {
    BALL_SIZES.iter().copied().min_by(|a, b| (radius - a).abs().total_cmp(&(radius - b).abs())).unwrap_or(radius)
}

/// How far a ball may go into a socket's walls: its lips are narrower than
/// the ball, which is what holds it.
const GRIP: f32 = 1.5;
/// How far off the ball a wall still counts as holding it, out and in: a
/// ball pushed into one wall is not held the better for it.
const SLACK: f32 = 1.0;
const TOUCH: f32 = 0.6;
/// Directions round a ball, for how much of it is held.
const DIRECTIONS: usize = 96;
/// A socket holds a ball over this much of the directions round it, at
/// least: a cup, not a ledge or a corner.
const MIN_HELD: f32 = 0.2;
/// Where the votes are gathered, LDU.
const CELL: f32 = 1.0;
/// Seeds tried per ball size.
const SEEDS: usize = 6;

/// A ball fitted into a part.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fit {
    pub centre: Vec3,
    pub radius: f32,
    /// How much of the directions round the ball the part holds it over.
    pub held: f32,
    /// The way out of the socket: the middle of the directions it is not
    /// held over.
    pub opening: Vec3,
}

struct Facet {
    tri: [Vec3; 3],
    centroid: Vec3,
    /// Out of the part's material.
    normal: Vec3,
    area: f32,
    /// Mean distance from the centroid to the corners.
    spread: f32,
}

fn facets(faces: &[Face]) -> Vec<Facet> {
    faces
        .iter()
        .filter_map(|(tri, normal)| {
            let cross = (tri[1] - tri[0]).cross(tri[2] - tri[0]);
            let twice = cross.length();
            if twice <= 1e-6 {
                return None;
            }
            let mut g = cross / twice;
            if normal.length_squared() > 0.25 && g.dot(*normal) < 0.0 {
                g = -g;
            }
            let centroid = (tri[0] + tri[1] + tri[2]) / 3.0;
            let spread = tri.iter().map(|v| v.distance(centroid)).sum::<f32>() / 3.0;
            Some(Facet { tri: *tri, centroid, normal: g, area: twice * 0.5, spread })
        })
        .collect()
}

/// Spread evenly over the sphere.
fn directions() -> Vec<Vec3> {
    let golden = std::f32::consts::PI * (3.0 - 5f32.sqrt());
    (0..DIRECTIONS)
        .map(|i| {
            let y = 1.0 - 2.0 * (i as f32 + 0.5) / DIRECTIONS as f32;
            let r = (1.0 - y * y).sqrt();
            let a = i as f32 * golden;
            Vec3::new(r * a.cos(), y, r * a.sin())
        })
        .collect()
}

/// The point of a triangle nearest `p` (Ericson, *Real-Time Collision
/// Detection*, 5.1.5).
fn nearest_on(tri: &[Vec3; 3], p: Vec3) -> Vec3 {
    let [a, b, c] = *tri;
    let (ab, ac, ap) = (b - a, c - a, p - a);
    let (d1, d2) = (ab.dot(ap), ac.dot(ap));
    if d1 <= 0.0 && d2 <= 0.0 {
        return a;
    }
    let bp = p - b;
    let (d3, d4) = (ab.dot(bp), ac.dot(bp));
    if d3 >= 0.0 && d4 <= d3 {
        return b;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        return a + ab * (d1 / (d1 - d3));
    }
    let cp = p - c;
    let (d5, d6) = (ab.dot(cp), ac.dot(cp));
    if d6 >= 0.0 && d5 <= d6 {
        return c;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        return a + ac * (d2 / (d2 - d6));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        return b + (c - b) * ((d4 - d3) / ((d4 - d3) + (d5 - d6)));
    }
    let denom = 1.0 / (va + vb + vc);
    a + ab * (vb * denom) + ac * (vc * denom)
}

/// A ball of `radius` at `p` against the faces near it: how far in front
/// of the nearest face facing it its centre is, and which of `dirs` it is
/// held over.
fn try_ball(near: &[&Facet], dirs: &[Vec3], p: Vec3, radius: f32) -> (f32, Vec<bool>) {
    let mut clearance = f32::INFINITY;
    let mut held = vec![false; dirs.len()];
    let mut mark = |q: Vec3| {
        let d = q - p;
        let len = d.length();
        if len > radius - TOUCH && len < radius + SLACK {
            let u = d / len;
            let best = (0..dirs.len()).max_by(|i, j| dirs[*i].dot(u).total_cmp(&dirs[*j].dot(u))).unwrap_or(0);
            held[best] = true;
        }
    };
    for f in near {
        let q = nearest_on(&f.tri, p);
        let to_p = p - q;
        let dist = to_p.length();
        // Only a face looking at the ball holds it or is in its way.
        if f.normal.dot(to_p) <= 0.3 * dist {
            continue;
        }
        clearance = clearance.min(dist);
        if dist < radius + SLACK {
            mark(q);
            for v in f.tri.iter().chain(std::iter::once(&f.centroid)) {
                mark(*v);
            }
        }
    }
    (clearance, held)
}

fn share(held: &[bool]) -> f32 {
    held.iter().filter(|h| **h).count() as f32 / held.len().max(1) as f32
}

/// Balls of the system's sizes that fit the part, the best first.
pub fn fit_balls(faces: &[Face]) -> Vec<Fit> {
    let facets = facets(faces);
    let dirs = directions();
    let mut found: Vec<Fit> = Vec::new();
    for radius in BALL_SIZES {
        // Every face votes for the point a ball's radius in front of it.
        let mut votes: HashMap<[i32; 3], f32> = HashMap::new();
        for f in facets.iter().filter(|f| f.spread < 0.6 * radius) {
            let d = (radius * radius - f.spread * f.spread).max(0.0).sqrt();
            let p = (f.centroid + f.normal * d) / CELL;
            *votes.entry([p.x.round() as i32, p.y.round() as i32, p.z.round() as i32]).or_default() += f.area;
        }
        let mut gathered: Vec<([i32; 3], f32)> = votes
            .keys()
            .map(|k| {
                let mut sum = 0.0;
                for dx in -1..=1 {
                    for dy in -1..=1 {
                        for dz in -1..=1 {
                            sum += votes.get(&[k[0] + dx, k[1] + dy, k[2] + dz]).copied().unwrap_or(0.0);
                        }
                    }
                }
                (*k, sum)
            })
            .collect();
        gathered.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        let mut seeds: Vec<Vec3> = Vec::new();
        for (k, _) in gathered {
            let p = Vec3::new(k[0] as f32, k[1] as f32, k[2] as f32) * CELL;
            if seeds.iter().all(|s| s.distance(p) > radius * 0.5) {
                seeds.push(p);
            }
            if seeds.len() == SEEDS {
                break;
            }
        }
        for seed in seeds {
            let reach = radius + SLACK + 4.0;
            let near: Vec<&Facet> = facets.iter().filter(|f| f.centroid.distance(seed) - f.spread * 1.5 <= reach).collect();
            let score = |p: Vec3| {
                let (clearance, held) = try_ball(&near, &dirs, p, radius);
                (clearance >= radius - GRIP, share(&held), held, clearance)
            };
            let (mut fits, mut best, mut held, mut room) = score(seed);
            let mut at = seed;
            for step in [1.0, 0.5, 0.25] {
                for _ in 0..6 {
                    let mut moved = false;
                    for dx in -1..=1 {
                        for dy in -1..=1 {
                            for dz in -1..=1 {
                                let p = at + Vec3::new(dx as f32, dy as f32, dz as f32) * step;
                                let (ok, s, h, c) = score(p);
                                // Out of the walls first, then held the most,
                                // then as far from them as that leaves it.
                                let better = match (ok, fits) {
                                    (true, false) => true,
                                    (false, true) => false,
                                    (false, false) => c > room + 0.01,
                                    (true, true) => s > best + 1e-6 || (s > best - 1e-6 && c > room + 0.01),
                                };
                                if better {
                                    (fits, best, held, room, at, moved) = (ok, s, h, c, p, true);
                                }
                            }
                        }
                    }
                    if !moved {
                        break;
                    }
                }
            }
            if fits && best >= MIN_HELD {
                let open: Vec3 = dirs.iter().zip(&held).filter(|(_, h)| !**h).map(|(d, _)| *d).sum();
                found.push(Fit { centre: at, radius, held: best, opening: open.normalize_or(Vec3::Y) });
            }
        }
    }
    // The most of a ball held first: a big ball's cup before the hollow a
    // small one fits beside it.
    let weight = |f: &Fit| f.held * f.radius * f.radius;
    found.sort_by(|a, b| weight(b).total_cmp(&weight(a)).then(b.radius.total_cmp(&a.radius)));
    let mut out: Vec<Fit> = Vec::new();
    for f in found {
        if out.iter().all(|o| o.centre.distance(f.centre) > o.radius.min(f.radius)) {
            out.push(f);
        }
    }
    out
}

/// Balls drawn by hand, from a part's faces: a ball printed with a face or
/// an eye is triangles, not the sphere primitive [`crate::shapes`] reads.
/// Every face votes for the point a ball's radius behind it; where the
/// votes gather, the faces a ball's radius from it and facing out of it are
/// a ball when they cover half of one, at least.
pub fn balls(faces: &[Face]) -> Vec<Connector> {
    let facets = facets(faces);
    let mut out: Vec<Connector> = Vec::new();
    for radius in BALL_SIZES {
        let mut votes: HashMap<[i32; 3], f32> = HashMap::new();
        for f in facets.iter().filter(|f| f.spread < 0.6 * radius) {
            let d = (radius * radius - f.spread * f.spread).max(0.0).sqrt();
            let p = (f.centroid - f.normal * d) / CELL;
            *votes.entry([p.x.round() as i32, p.y.round() as i32, p.z.round() as i32]).or_default() += f.area;
        }
        let mut cells: Vec<([i32; 3], f32)> = votes.into_iter().collect();
        cells.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        for (k, _) in cells.into_iter().take(SEEDS) {
            // Loosely about the cell the votes gathered in, then closely
            // about the centre those faces say.
            let mut centre = Vec3::new(k[0] as f32, k[1] as f32, k[2] as f32) * CELL;
            let mut area = 0.0;
            for tolerance in [1.0, 0.4] {
                let on: Vec<&Facet> = facets
                    .iter()
                    .filter(|f| {
                        let out_of = (f.centroid - centre).normalize_or_zero();
                        f.tri.iter().all(|v| (v.distance(centre) - radius).abs() <= tolerance) && f.normal.dot(out_of) > 0.8
                    })
                    .collect();
                area = on.iter().map(|f| f.area).sum();
                if area <= 0.0 {
                    break;
                }
                centre = on.iter().map(|f| (f.centroid - f.normal * (radius * radius - f.spread * f.spread).max(0.0).sqrt()) * f.area).sum::<Vec3>() / area;
            }
            if area < 0.45 * 4.0 * std::f32::consts::PI * radius * radius {
                continue;
            }
            if out.iter().all(|o| o.position.distance(centre) > radius) {
                out.push(Connector { kind: ConnectorKind::Ball, position: centre, axis: Vec3::Y, depth: radius, middle: 0.0 });
            }
        }
    }
    out
}

/// A part's ball sockets, from its faces: the `count` balls that fit it
/// best, as sockets at their centres, each about the way out of it.
pub fn sockets(faces: &[Face], count: usize) -> Vec<Connector> {
    fit_balls(faces)
        .into_iter()
        .take(count)
        .map(|f| Connector { kind: ConnectorKind::Socket, position: f.centre, axis: f.opening, depth: f.radius, middle: 0.0 })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sphere's faces, `segments` round, between `from` and `to` of the
    /// way from its bottom pole to its top, facing in or out.
    fn sphere(centre: Vec3, radius: f32, segments: usize, from: f32, to: f32, inward: bool) -> Vec<Face> {
        let at = |i: usize, j: usize| {
            let v = std::f32::consts::PI * (1.0 - (from + (to - from) * j as f32 / segments as f32));
            let u = std::f32::consts::TAU * i as f32 / segments as f32;
            centre + Vec3::new(v.sin() * u.cos(), v.cos(), v.sin() * u.sin()) * radius
        };
        let mut out = Vec::new();
        for i in 0..segments {
            for j in 0..segments {
                for tri in [[at(i, j), at(i + 1, j), at(i + 1, j + 1)], [at(i, j), at(i + 1, j + 1), at(i, j + 1)]] {
                    let mid = (tri[0] + tri[1] + tri[2]) / 3.0;
                    let out_of = (mid - centre).normalize_or_zero();
                    out.push((tri, if inward { -out_of } else { out_of }));
                }
            }
        }
        out
    }

    #[test]
    fn the_system_s_ball_sizes() {
        assert!(is_ball_size(8.0) && is_ball_size(12.81) && is_ball_size(22.5) && is_ball_size(24.0));
        // A bar's rounded end, a dome, an ice cream scoop.
        for r in [7.75, 6.0, 10.0, 6.2] {
            assert!(!is_ball_size(r), "{r}");
        }
    }

    #[test]
    fn a_cup_of_the_ball_s_size_holds_one_at_its_centre() {
        // The lower two thirds of a sphere of radius 8, inside out.
        let cup = sphere(Vec3::new(3.0, 20.0, -5.0), 8.0, 16, 0.0, 0.66, true);
        let fits = fit_balls(&cup);
        let fit = fits.first().expect("a ball fits");
        assert_eq!(fit.radius, 8.0);
        assert!(fit.centre.distance(Vec3::new(3.0, 20.0, -5.0)) < 0.6, "{fit:?}");
        assert!(fit.opening.y > 0.7, "open upwards: {fit:?}");
    }

    #[test]
    fn a_ball_is_no_socket_and_a_shallow_dish_is_none() {
        assert!(fit_balls(&sphere(Vec3::ZERO, 8.0, 16, 0.0, 1.0, false)).is_empty());
        assert!(fit_balls(&sphere(Vec3::ZERO, 8.0, 16, 0.0, 0.15, true)).is_empty());
    }

    #[test]
    fn a_ball_drawn_by_hand_is_a_ball() {
        let found = balls(&sphere(Vec3::new(0.0, 12.0, 4.0), 12.81, 16, 0.0, 1.0, false));
        assert_eq!(found.len(), 1);
        assert!(found[0].position.distance(Vec3::new(0.0, 12.0, 4.0)) < 0.3, "{:?}", found[0]);
        assert!(balls(&sphere(Vec3::ZERO, 12.81, 16, 0.0, 1.0, true)).is_empty(), "a cup is no ball");
        assert!(balls(&sphere(Vec3::ZERO, 10.0, 16, 0.0, 1.0, false)).is_empty(), "nor a dome of no ball's size");
    }

    #[test]
    fn a_bigger_cup_takes_the_bigger_ball() {
        let fits = fit_balls(&sphere(Vec3::ZERO, 12.81, 16, 0.0, 0.6, true));
        assert_eq!(fits.first().map(|f| f.radius), Some(12.81));
    }
}
