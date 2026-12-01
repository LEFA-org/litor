//! Where the connectors are — the checklist's spatial hash.
//!
//! A model of fifty thousand parts has a few hundred thousand connectors, and
//! every placement asks "what is near here?" thirty times a second. A hash of
//! the lattice answers it in constant time, and the cell size is not arbitrary:
//! one stud, which is the distance between the features it holds.

use std::collections::HashMap;

use glam::{IVec3, Vec3};
use litor_ldraw::ConnectorKind;
use litor_model::PartInstanceId;

/// One connector of one placed part, in world LDU.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Socket {
    pub owner: PartInstanceId,
    pub kind: ConnectorKind,
    pub pos: Vec3,
    /// Unit vector pointing out of the part. For a hole this is a line rather
    /// than a direction — a pin enters from either end — and the engine
    /// compares it with `abs`.
    pub axis: Vec3,
    /// A hole's depth along its axis, 0 when nothing measured it, and its
    /// middle along it from `pos`; see [`litor_ldraw::Connector::depth`].
    pub depth: f32,
    pub middle: f32,
}

impl Socket {
    pub fn new(owner: PartInstanceId, kind: ConnectorKind, pos: Vec3, axis: Vec3) -> Self {
        Self { owner, kind, pos, axis: axis.normalize_or(Vec3::Y), depth: 0.0, middle: 0.0 }
    }

    /// The same, a hole `depth` deep with its middle `middle` along its axis.
    pub fn with_hole(self, depth: f32, middle: f32) -> Self {
        Self { depth, middle, ..self }
    }
}

/// One stud. Small enough that a query touches few cells, large enough that a
/// cell holds few connectors.
pub const CELL_LDU: f32 = 20.0;

#[derive(Debug, Default)]
pub struct Index {
    sockets: Vec<Socket>,
    /// `None` once its owner has been removed; ids stay valid so a candidate
    /// held across a frame cannot come to mean a different connector.
    live: Vec<bool>,
    buckets: HashMap<IVec3, Vec<u32>>,
    by_owner: HashMap<PartInstanceId, Vec<u32>>,
}

fn cell_of(pos: Vec3) -> IVec3 {
    (pos / CELL_LDU).floor().as_ivec3()
}

impl Index {
    pub fn new() -> Self {
        Self::default()
    }

    /// How many connectors are still live.
    pub fn len(&self) -> usize {
        self.live.iter().filter(|l| **l).count()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn get(&self, id: u32) -> Option<&Socket> {
        self.live.get(id as usize).copied().unwrap_or(false).then(|| &self.sockets[id as usize])
    }

    pub fn insert(&mut self, socket: Socket) -> u32 {
        let id = self.sockets.len() as u32;
        self.buckets.entry(cell_of(socket.pos)).or_default().push(id);
        self.by_owner.entry(socket.owner).or_default().push(id);
        self.sockets.push(socket);
        self.live.push(true);
        id
    }

    /// Drop every connector belonging to a part — it moved, or it is gone.
    pub fn remove_owner(&mut self, owner: PartInstanceId) {
        let Some(ids) = self.by_owner.remove(&owner) else { return };
        for id in ids {
            self.live[id as usize] = false;
        }
    }

    /// Every live connector of one part, with its id, in the order they were
    /// inserted — which is also the order of their ids.
    pub fn of_owner(&self, owner: PartInstanceId) -> impl Iterator<Item = (u32, &Socket)> {
        self.by_owner
            .get(&owner)
            .into_iter()
            .flatten()
            .map(|&id| (id, &self.sockets[id as usize]))
    }

    /// Every live connector, with its id.
    pub fn iter(&self) -> impl Iterator<Item = (u32, &Socket)> {
        self.sockets
            .iter()
            .enumerate()
            .filter(|(i, _)| self.live[*i])
            .map(|(i, s)| (i as u32, s))
    }

    /// Every live connector within `radius` LDU of `pos`.
    ///
    /// The radius is honoured exactly; the hash only decides which cells are
    /// worth looking in.
    pub fn near(&self, pos: Vec3, radius: f32) -> Vec<(u32, &Socket)> {
        let reach = (radius / CELL_LDU).ceil() as i32;
        let centre = cell_of(pos);
        let mut found = Vec::new();
        // Far enough out that there are more cells to look in than
        // connectors in the whole model: look at the connectors instead.
        // A long beam's search for the pins it lands on reaches that far.
        let cells = (2 * i64::from(reach) + 1).pow(3);
        if cells > self.sockets.len() as i64 {
            return self.iter().filter(|(_, s)| s.pos.distance(pos) <= radius).collect();
        }
        for dx in -reach..=reach {
            for dy in -reach..=reach {
                for dz in -reach..=reach {
                    let cell = centre + IVec3::new(dx, dy, dz);
                    let Some(ids) = self.buckets.get(&cell) else { continue };
                    for &id in ids {
                        if !self.live[id as usize] {
                            continue;
                        }
                        let socket = &self.sockets[id as usize];
                        if socket.pos.distance(pos) <= radius {
                            found.push((id, socket));
                        }
                    }
                }
            }
        }
        // Deterministic order: two runs must propose the same connection.
        found.sort_by_key(|(id, _)| *id);
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn socket(owner: u64, x: f32, y: f32, z: f32) -> Socket {
        Socket::new(PartInstanceId(owner), ConnectorKind::Stud, Vec3::new(x, y, z), Vec3::Y)
    }

    #[test]
    fn a_query_finds_what_is_in_reach_and_nothing_else() {
        let mut index = Index::new();
        index.insert(socket(1, 0.0, 0.0, 0.0));
        index.insert(socket(1, 20.0, 0.0, 0.0));
        index.insert(socket(2, 200.0, 0.0, 0.0));

        assert_eq!(index.near(Vec3::ZERO, 1.0).len(), 1);
        assert_eq!(index.near(Vec3::ZERO, 25.0).len(), 2);
        assert_eq!(index.near(Vec3::ZERO, 1000.0).len(), 3);
    }

    #[test]
    fn the_radius_is_honoured_and_not_rounded_up_to_the_cell() {
        // Both connectors sit in neighbouring cells; only one is within reach.
        let mut index = Index::new();
        index.insert(socket(1, 19.0, 0.0, 0.0));
        index.insert(socket(1, 21.0, 0.0, 0.0));
        let found = index.near(Vec3::new(19.0, 0.0, 0.0), 1.5);
        assert_eq!(found.len(), 1, "a cell-sized answer would return both");
    }

    #[test]
    fn a_query_crosses_cell_boundaries() {
        // The classic spatial-hash bug: a neighbour one millimetre away but on
        // the other side of a cell edge.
        let mut index = Index::new();
        index.insert(socket(1, 19.9, 0.0, 0.0));
        index.insert(socket(2, 20.1, 0.0, 0.0));
        assert_eq!(index.near(Vec3::new(19.9, 0.0, 0.0), 1.0).len(), 2);
    }

    #[test]
    fn removing_a_part_removes_its_connectors_and_keeps_other_ids_valid() {
        let mut index = Index::new();
        let a = index.insert(socket(1, 0.0, 0.0, 0.0));
        let b = index.insert(socket(2, 1.0, 0.0, 0.0));
        index.remove_owner(PartInstanceId(1));

        assert!(index.get(a).is_none(), "the removed part's connector is gone");
        assert!(index.get(b).is_some(), "the other part's id still means what it did");
        assert_eq!(index.len(), 1);
        assert_eq!(index.near(Vec3::ZERO, 10.0).len(), 1);
    }

    #[test]
    fn negative_coordinates_hash_like_any_other() {
        // Truncation towards zero would put -1 and +1 in the same cell.
        let mut index = Index::new();
        index.insert(socket(1, -21.0, 0.0, 0.0));
        index.insert(socket(2, -1.0, 0.0, 0.0));
        assert_eq!(index.near(Vec3::new(-21.0, 0.0, 0.0), 1.0).len(), 1);
        assert_eq!(index.near(Vec3::new(-21.0, 0.0, 0.0), 25.0).len(), 2);
    }
}
