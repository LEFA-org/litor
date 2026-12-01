//! Measuring between points on parts: BUILD's Measure tool.
//!
//! A click on a part does not measure from wherever the ray happened to meet
//! the surface. It takes the nearest **connector** of that part when one is
//! close — a stud, a pin hole, an axle — then the nearest **corner** of its
//! mesh, and only then the **surface point** itself, and says which it took.
//! That is what makes "from this stud to that stud" read 40 LDU exactly
//! rather than 39.6.
//!
//! Nothing here is stored. A measurement is a pair of points in world LDU,
//! and the tool that holds them lives in the app; [`Snap`] and
//! [`snap_point`] are the part the tests can reach.

use glam::Vec3;
use litor_ldraw::ConnectorKind;
use litor_model::{Model, PartInstanceId};
use litor_parts::Catalog;

use crate::connect::{PartConnectors, world_sockets};
use crate::pick::{Hit, Ray};

/// What a measured point was taken from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Snap {
    /// A connector of the part, at its point: a stud's base centre, a hole's
    /// centre.
    Connector(ConnectorKind),
    /// A corner of the part's mesh.
    Vertex,
    /// The point on the surface under the pointer.
    Surface,
}

impl Snap {
    /// What it is called, in English: the app translates it.
    pub fn label(self) -> &'static str {
        match self {
            Self::Connector(kind) => kind.label(),
            Self::Vertex => "Corner",
            Self::Surface => "Surface",
        }
    }
}

/// One end of a measurement.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MeasurePoint {
    /// World LDU.
    pub at: Vec3,
    /// The part it is on.
    pub part: PartInstanceId,
    pub snap: Snap,
}

/// The least distance, in LDU, a connector is taken from however far in the
/// view is: a stud's top is four LDU above its connector, and a click on it
/// means the stud.
const CONNECTOR_REACH: f32 = 8.0;

/// The point a click on `hit` measures from.
///
/// `reach` is how far from the surface point, in LDU, a connector or a
/// corner may be and still be taken — the app turns a few points on screen
/// into LDU at the depth of the hit, so the snap feels the same at every
/// zoom. A connector is taken within at least [`CONNECTOR_REACH`]. `exact`
/// skips both and takes the surface point.
pub fn snap_point(model: &Model, catalog: &Catalog, ray: &Ray, hit: &Hit, reach: f32, exact: bool) -> MeasurePoint {
    let surface = ray.origin + ray.dir * hit.t;
    let plain = MeasurePoint { at: surface, part: hit.id, snap: Snap::Surface };
    let Some(inst) = model.get(hit.id) else { return plain };
    if exact {
        return plain;
    }
    let reach = reach.max(0.0);

    // Connectors first: the one nearest the surface point.
    let local = <Catalog as PartConnectors>::connectors(catalog, inst.part);
    let connector = world_sockets(inst, &local)
        .into_iter()
        .map(|s| (s.pos.distance(surface), s))
        .filter(|(d, _)| *d <= reach.max(CONNECTOR_REACH))
        .min_by(|a, b| a.0.total_cmp(&b.0));
    if let Some((_, socket)) = connector {
        return MeasurePoint { at: socket.pos, part: hit.id, snap: Snap::Connector(socket.kind) };
    }

    // Then the mesh's corners, where the mesh has them.
    let extent = catalog.size(inst.part).extent();
    let matrix = glam::Mat4::from_cols_array(&inst.model_matrix(extent));
    let mesh = catalog.mesh(inst.part);
    let corner = mesh
        .vertices
        .iter()
        .map(|v| matrix.transform_point3(Vec3::from(v.position)))
        .map(|p| (p.distance(surface), p))
        .filter(|(d, _)| *d <= reach)
        .min_by(|a, b| a.0.total_cmp(&b.0));
    if let Some((_, at)) = corner {
        return MeasurePoint { at, part: hit.id, snap: Snap::Vertex };
    }
    plain
}

/// The length of a chain of points, each to the next, in LDU.
pub fn chain_length(points: &[Vec3]) -> f32 {
    points.windows(2).map(|w| w[0].distance(w[1])).sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Workspace;
    use litor_model::{Orientation, Pos, StepId};

    fn catalog() -> Option<&'static Catalog> {
        let c = Catalog::shared();
        if !c.has_ldraw() {
            litor_parts::skip::no_library();
            return None;
        }
        Some(c)
    }

    /// One 2 x 4 brick at the origin.
    fn one_brick(catalog: &Catalog) -> (Workspace, PartInstanceId) {
        let mut w = Workspace::new();
        let brick = catalog.find("3001").expect("Brick 2 x 4");
        let a = w.add_part(catalog, brick, 4, Pos::new(0, 0, 0), Orientation::IDENTITY, StepId::FIRST).unwrap();
        (w, a)
    }

    /// Straight down onto `at`, from well above.
    fn down_onto(w: &Workspace, catalog: &Catalog, at: Vec3) -> (Ray, Hit) {
        let ray = Ray { origin: at + Vec3::Y * 200.0, dir: Vec3::NEG_Y };
        let hit = w.pick_exact_where(catalog, &ray, |_| true).expect("a part under the ray");
        (ray, hit)
    }

    #[test]
    fn two_studs_two_studs_apart_measure_forty_ldu() {
        let Some(catalog) = catalog() else { return };
        let mut w = Workspace::new();
        let brick = catalog.find("3001").expect("Brick 2 x 4");
        let a = w.add_part(catalog, brick, 4, Pos::new(0, 0, 0), Orientation::IDENTITY, StepId::FIRST).unwrap();
        let b = w.add_part(catalog, brick, 1, Pos::new(40, 0, 100), Orientation::IDENTITY, StepId::FIRST).unwrap();
        // A stud of the first, and the same stud of the second.
        let studs = |id: PartInstanceId| -> Vec<Vec3> {
            let inst = w.model().get(id).unwrap();
            let local = <Catalog as PartConnectors>::connectors(catalog, inst.part);
            world_sockets(inst, &local).into_iter().filter(|s| s.kind == ConnectorKind::Stud).map(|s| s.pos).collect()
        };
        let (sa, sb) = (studs(a), studs(b));
        assert_eq!(sa.len(), 8, "a 2 x 4 has eight studs");
        // Aim a little off each stud's centre: the snap finds the connector.
        let pa = {
            let (ray, hit) = down_onto(&w, catalog, sa[0] + Vec3::new(2.0, 0.0, 1.0));
            snap_point(w.model(), catalog, &ray, &hit, 4.0, false)
        };
        let target = sa[0] + Vec3::new(40.0, 0.0, 100.0);
        let pb = {
            let (ray, hit) = down_onto(&w, catalog, target + Vec3::new(-1.5, 0.0, 2.0));
            snap_point(w.model(), catalog, &ray, &hit, 4.0, false)
        };
        assert_eq!(pa.snap, Snap::Connector(ConnectorKind::Stud), "the snap says it took a stud");
        assert_eq!(pb.snap, Snap::Connector(ConnectorKind::Stud));
        assert_eq!((pa.part, pb.part), (a, b));
        assert!(sb.iter().any(|s| s.distance(pb.at) < 1e-3), "a stud of the second brick");
        let d = pb.at - pa.at;
        assert!((d.x - 40.0).abs() < 1e-3 && d.y.abs() < 1e-3 && (d.z - 100.0).abs() < 1e-3, "{d}");

        // Along one row: two studs apart is 40 LDU, 16 mm.
        let row: Vec<Vec3> = sa.iter().copied().filter(|s| (s.z - sa[0].z).abs() < 1e-3).collect();
        let far = row.iter().copied().find(|s| (s.x - sa[0].x).abs() > 39.0 && (s.x - sa[0].x).abs() < 41.0).expect("a stud two over");
        let (ray, hit) = down_onto(&w, catalog, far + Vec3::new(1.0, 0.0, -1.0));
        let p = snap_point(w.model(), catalog, &ray, &hit, 4.0, false);
        assert!((p.at.distance(pa.at) - 40.0).abs() < 1e-3, "{}", p.at.distance(pa.at));
        assert!((p.at.distance(pa.at) * 0.4 - 16.0).abs() < 1e-3, "16 mm");
    }

    #[test]
    fn away_from_a_connector_a_corner_and_then_the_surface() {
        let Some(catalog) = catalog() else { return };
        let (w, a) = one_brick(catalog);
        let inst = w.model().get(a).unwrap();
        let aabb = inst.aabb(catalog.size(inst.part).extent());
        let (lo, hi) = (Vec3::from(aabb.min), Vec3::from(aabb.max));
        // The top face's corner, a little inside it: far from every stud.
        let corner = Vec3::new(lo.x + 0.5, hi.y, lo.z + 0.5);
        let (ray, hit) = down_onto(&w, catalog, corner);
        let p = snap_point(w.model(), catalog, &ray, &hit, 3.0, false);
        assert_eq!(p.snap, Snap::Vertex, "{p:?}");
        assert!(p.at.distance(Vec3::new(lo.x, hi.y, lo.z)) < 1.0, "{p:?}");
        // Exact takes the surface point where the pointer is.
        let q = snap_point(w.model(), catalog, &ray, &hit, 3.0, true);
        assert_eq!(q.snap, Snap::Surface);
        assert!((q.at - corner).length() < 1e-2, "{q:?}");
        assert_eq!(Snap::Vertex.label(), "Corner");
        assert_eq!(Snap::Connector(ConnectorKind::Stud).label(), "Stud");
    }

    #[test]
    fn a_chain_adds_its_legs() {
        let pts = [Vec3::ZERO, Vec3::new(40.0, 0.0, 0.0), Vec3::new(40.0, 24.0, 0.0)];
        assert!((chain_length(&pts) - 64.0).abs() < 1e-5);
        assert_eq!(chain_length(&pts[..1]), 0.0);
    }
}
