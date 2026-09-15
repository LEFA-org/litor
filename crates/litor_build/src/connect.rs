//! The model's connectors, kept in world space for the snap engine.
//!
//! [`litor_snap`] answers "what can this part join onto", and to answer it it
//! needs every connector already in the model, positioned. This keeps that
//! index in step with the model the same way [`crate::Occupancy`] keeps the
//! collision index in step: one place, updated on every edit.

use litor_model::{Model, PartId, PartInstance, PartInstanceId};
use litor_snap::engine::LocalSocket;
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
            Socket::new(inst.id, s.kind, t.transform_point(s.pos), t.transform_vector(s.axis))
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

/// Part pairs held together by a connection that cannot move.
///
/// Studs in tubes and axles in axle holes — the joins that make a group of
/// bricks one rigid body. Rigging uses this to decide what moves as one; see
/// [`crate::rig`]. Sorted and deduplicated, so two runs give the same rig.
pub fn welded_pairs(index: &Index) -> Vec<(PartInstanceId, PartInstanceId)> {
    use litor_snap::mating::{Freedom, mating};

    let mut out: Vec<(PartInstanceId, PartInstanceId)> = Vec::new();
    for (_, socket) in index.iter() {
        for (_, other) in index.near(socket.pos, TOLERANCE_LDU) {
            if other.owner == socket.owner {
                continue;
            }
            let Some(m) = mating(socket.kind, other.kind) else { continue };
            if m.freedom != Freedom::Fixed {
                continue;
            }
            let pair = if socket.owner.0 < other.owner.0 {
                (socket.owner, other.owner)
            } else {
                (other.owner, socket.owner)
            };
            out.push(pair);
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// How far apart two connectors may be and still count as joined.
///
/// The mating table's own tolerance. An imported part sits a fraction of an
/// LDU off the lattice, and a join that a builder made is still a join.
const TOLERANCE_LDU: f32 = 2.0;

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;
    use litor_ldraw::ConnectorKind;
    use litor_model::{Orientation, PartId, Pos, Rotation, StepId};

    struct Parts;
    impl PartConnectors for Parts {
        fn connectors(&self, _: PartId) -> Vec<LocalSocket> {
            vec![LocalSocket {
                kind: ConnectorKind::Stud,
                pos: Vec3::new(10.0, 24.0, 0.0),
                axis: Vec3::Y,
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
