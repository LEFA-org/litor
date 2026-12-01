//! Where a stud can go *into* a part.
//!
//! The library declares studs but not the sockets that receive them. It is
//! tempting to read the `Stud Tube` primitives as the sockets — that is what
//! this project did at first — and the parts say plainly that it is wrong:
//!
//! * A `Brick 2 x 4` has eight studs on top but only **three** tubes, and they
//!   sit at the corners *between* four studs each, 10 LDU off the stud lattice.
//! * A `Brick 1 x 1` has **no tube at all**. Its socket is the four walls.
//!
//! The tube is a stiffener, not a socket. The socket is the cavity under the
//! part, and what decides whether a stud fits is whether that cavity is open
//! at the point the stud would arrive. So this measures the part instead:
//! stand under each lattice point and look up. Solid means no socket; a
//! ceiling some way above means a socket.

use glam::Vec3;

use crate::connectors::{Connector, ConnectorKind};
use crate::normals::Mesh;

/// One stud pitch.
const LATTICE: f32 = 20.0;
/// How deep a cavity has to be to hold a stud. A stud is 4 LDU tall; asking
/// for that much clearance keeps a shallow moulding recess from counting.
const MIN_CAVITY: f32 = 4.0;

/// Sockets on a part's underside, as anti-stud connectors in part space.
///
/// The lattice is taken from the part's own studs when it has any, because
/// their phase is the part's phase: a `1 x 2` plate's studs sit on whole
/// multiples of 20, a `2 x 2`'s on odd multiples of 10, and a socket that
/// ignored the difference would be half a stud out.
pub fn derive(mesh: &Mesh, studs: &[Connector]) -> Vec<Connector> {
    let Some((min, max)) = mesh.bounds() else { return Vec::new() };
    let tops: Vec<&Connector> = studs.iter().filter(|c| c.kind == ConnectorKind::Stud).collect();

    // Phase: where the lattice sits relative to the origin, in [0, 20).
    let phase = |values: &[f32], fallback: f32| -> f32 {
        match values.first() {
            Some(v) => v.rem_euclid(LATTICE),
            None => fallback,
        }
    };
    let xs: Vec<f32> = tops.iter().map(|c| c.position.x).collect();
    let zs: Vec<f32> = tops.iter().map(|c| c.position.z).collect();
    // With no studs to go by — a tile has none — the extent settles it. A part
    // an even number of studs across has its sockets either side of the centre
    // line; an odd one has a socket on it. Centring the lattice instead put a
    // 2 x 2 tile's sockets half a stud out, and it had none at all.
    let centre_phase = |lo: f32, hi: f32| {
        let centre = (lo + hi) * 0.5;
        let studs_across = ((hi - lo) / LATTICE).round() as i32;
        let offset = if studs_across % 2 == 0 { LATTICE * 0.5 } else { 0.0 };
        (centre + offset).rem_euclid(LATTICE)
    };
    let (px, pz) = (
        phase(&xs, centre_phase(min.x, max.x)),
        phase(&zs, centre_phase(min.z, max.z)),
    );

    let triangles = triangles_of(mesh);
    let mut found = Vec::new();
    let mut x = (min.x - px) / LATTICE;
    x = x.ceil() * LATTICE + px;
    while x < max.x {
        let mut z = (min.z - pz) / LATTICE;
        z = z.ceil() * LATTICE + pz;
        while z < max.z {
            if let Some(ceiling) = cavity_ceiling(&triangles, Vec3::new(x, min.y, z))
                && ceiling - min.y >= MIN_CAVITY
            {
                found.push(Connector {
                    kind: ConnectorKind::StudTube,
                    position: Vec3::new(x, min.y, z),
                    axis: Vec3::NEG_Y,
                    depth: 0.0,
                    middle: 0.0,
                });
            }
            z += LATTICE;
        }
        x += LATTICE;
    }
    found
}

fn triangles_of(mesh: &Mesh) -> Vec<[Vec3; 3]> {
    mesh.indices
        .chunks_exact(3)
        .map(|i| {
            [
                Vec3::from(mesh.vertices[i[0] as usize].position),
                Vec3::from(mesh.vertices[i[1] as usize].position),
                Vec3::from(mesh.vertices[i[2] as usize].position),
            ]
        })
        .collect()
}

/// Look straight up from just below `from`: how high is the first surface?
///
/// `None` when the ray leaves the part without hitting anything, which means
/// there is nothing above that point to hold a stud.
fn cavity_ceiling(triangles: &[[Vec3; 3]], from: Vec3) -> Option<f32> {
    let origin = Vec3::new(from.x, from.y - 1.0, from.z);
    let mut nearest = f32::INFINITY;
    for t in triangles {
        if let Some(hit) = ray_up(origin, t)
            && hit < nearest
        {
            nearest = hit;
        }
    }
    (nearest.is_finite()).then_some(origin.y + nearest)
}

/// Möller–Trumbore, specialised to a ray pointing straight up.
fn ray_up(origin: Vec3, t: &[Vec3; 3]) -> Option<f32> {
    const EPS: f32 = 1e-5;
    let dir = Vec3::Y;
    let e1 = t[1] - t[0];
    let e2 = t[2] - t[0];
    let p = dir.cross(e2);
    let det = e1.dot(p);
    if det.abs() < EPS {
        return None;
    }
    let inv = 1.0 / det;
    let s = origin - t[0];
    let u = s.dot(p) * inv;
    if !(-EPS..=1.0 + EPS).contains(&u) {
        return None;
    }
    let q = s.cross(e1);
    let v = dir.dot(q) * inv;
    if v < -EPS || u + v > 1.0 + EPS {
        return None;
    }
    let distance = e2.dot(q) * inv;
    (distance > EPS).then_some(distance)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::normals::Vertex;

    /// A hollow box: a lid at `top`, no floor, walls left out because the ray
    /// only ever looks up.
    fn lid(y: f32, half: f32) -> Mesh {
        let quad = [
            Vec3::new(-half, y, -half),
            Vec3::new(half, y, -half),
            Vec3::new(half, y, half),
            Vec3::new(-half, y, half),
        ];
        let mut mesh = Mesh::default();
        for v in [quad[0], quad[1], quad[2], quad[0], quad[2], quad[3]] {
            mesh.indices.push(mesh.vertices.len() as u32);
            mesh.vertices.push(Vertex { position: v.into(), normal: [0.0, 1.0, 0.0] });
        }
        // Give the mesh a floor level to measure from, without geometry there:
        // a single vertex well below, which `bounds` will pick up.
        mesh.vertices.push(Vertex { position: [-half, y - 24.0, -half], normal: [0.0, 1.0, 0.0] });
        mesh.vertices.push(Vertex { position: [half, y - 24.0, half], normal: [0.0, 1.0, 0.0] });
        mesh
    }

    fn stud(x: f32, z: f32) -> Connector {
        Connector { kind: ConnectorKind::Stud, position: Vec3::new(x, 0.0, z), axis: Vec3::Y, depth: 0.0, middle: 0.0 }
    }

    #[test]
    fn a_hollow_part_offers_a_socket_under_each_lattice_point() {
        // A lid 24 LDU up over a 2 x 2 footprint: four sockets.
        let mesh = lid(0.0, 20.0);
        let studs = [stud(-10.0, -10.0), stud(10.0, -10.0), stud(-10.0, 10.0), stud(10.0, 10.0)];
        let found = derive(&mesh, &studs);
        assert_eq!(found.len(), 4);
        for c in &found {
            assert_eq!(c.kind, ConnectorKind::StudTube);
            assert_eq!(c.axis, Vec3::NEG_Y, "a socket faces down, out of the part");
            assert!((c.position.y + 24.0).abs() < 0.01, "sockets sit on the underside");
        }
    }

    #[test]
    fn sockets_take_their_phase_from_the_parts_own_studs() {
        // Studs on odd multiples of 10 — a 2 x 2 — must not produce sockets on
        // multiples of 20, which would be half a stud out.
        let mesh = lid(0.0, 20.0);
        let studs = [stud(-10.0, -10.0), stud(10.0, 10.0)];
        for c in derive(&mesh, &studs) {
            assert!((c.position.x.rem_euclid(20.0) - 10.0).abs() < 0.01, "{}", c.position);
            assert!((c.position.z.rem_euclid(20.0) - 10.0).abs() < 0.01, "{}", c.position);
        }
    }

    #[test]
    fn a_solid_part_offers_nothing() {
        // A lid right at the bottom: no cavity, so nothing to hold a stud.
        let mut mesh = lid(0.0, 20.0);
        for v in &mut mesh.vertices {
            v.position[1] = 0.0;
        }
        assert!(derive(&mesh, &[stud(-10.0, -10.0)]).is_empty());
    }

    #[test]
    fn an_empty_mesh_is_not_a_part_with_infinite_sockets() {
        assert!(derive(&Mesh::default(), &[]).is_empty());
    }
}
