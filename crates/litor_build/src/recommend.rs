//! What fits where a part is (LITOR-09-06).
//!
//! A part in a model sits in a space and holds onto its neighbours with some
//! of its connectors. A stand-in that runs into nothing there and has a
//! connector of the same kind wherever the old part was using one keeps the
//! model as it is; that is the filter this applies to a list of candidates
//! — the ranking itself is [`crate::replace::rank`]'s.
//!
//! Everything is asked of the model around the part, not of the whole: the
//! connectors within [`REACH`] of it, and the collision index's own answer
//! for the cells the new part would take.

use std::collections::{HashMap, HashSet};

use glam::Vec3;
use litor_ldraw::ConnectorKind;
use litor_model::{PartId, PartInstance, PartInstanceId};
use litor_parts::Catalog;
use litor_snap::{Index, Socket};

use crate::Workspace;
use crate::connect::{self, PartConnectors, Verdict};

/// How far from a part's connectors a neighbour's are looked for, in LDU:
/// a stud's reach many times over, and a pin through a beam beside it.
pub const REACH: f32 = 80.0;

/// How close a connector must be to the old one to stand in for it, LDU.
const SAME_PLACE: f32 = 1.0;

/// How one candidate would do in the old part's place.
#[derive(Debug, Clone, PartialEq)]
pub struct Fit {
    pub part: PartId,
    /// Of the connectors the old part is using, how many the new one has, of
    /// the same kind in the same place.
    pub kept: usize,
    pub used: usize,
    /// It runs into nothing there.
    pub clear: bool,
}

impl Fit {
    /// Keeps every connection and collides with nothing.
    pub fn fits(&self) -> bool {
        self.clear && self.kept == self.used
    }
}

/// The parts with a connector within `reach` of any of these points.
pub(crate) fn owners_near(sockets: &Index, points: impl IntoIterator<Item = Vec3>, reach: f32) -> HashSet<PartInstanceId> {
    let mut out = HashSet::new();
    for p in points {
        for (_, s) in sockets.near(p, reach) {
            out.insert(s.owner);
        }
    }
    out
}

/// Who holds whom, by the connections the engine confirms among these
/// sockets.
pub(crate) fn holds(index: &Index) -> HashMap<PartInstanceId, HashSet<PartInstanceId>> {
    let mut out: HashMap<PartInstanceId, HashSet<PartInstanceId>> = HashMap::new();
    for mate in connect::mates(index) {
        if mate.verdict != Verdict::Confirmed || mate.male.0 == mate.female.0 {
            continue;
        }
        out.entry(mate.male.0).or_default().insert(mate.female.0);
        out.entry(mate.female.0).or_default().insert(mate.male.0);
    }
    out
}

/// An index of these parts' sockets, as the workspace has them.
pub(crate) fn index_of(sockets: &Index, owners: &HashSet<PartInstanceId>) -> Index {
    let mut index = Index::new();
    for owner in owners {
        for (_, s) in sockets.of_owner(*owner) {
            index.insert(s.clone());
        }
    }
    index
}

/// A part's sockets where it is, from the catalog.
pub(crate) fn sockets_of(catalog: &Catalog, inst: &PartInstance) -> Vec<Socket> {
    connect::world_sockets(inst, &PartConnectors::connectors(catalog, inst.part))
}

/// The connectors a placed part is using, in its own part space: the ones
/// the engine confirms a connection at.
pub fn used_connectors(workspace: &Workspace, at: PartInstanceId) -> Vec<(ConnectorKind, Vec3)> {
    let Some(inst) = workspace.model().get(at) else { return Vec::new() };
    let sockets = workspace.sockets();
    let own: Vec<Socket> = sockets.of_owner(at).map(|(_, s)| s.clone()).collect();
    let mut around = owners_near(sockets, own.iter().map(|s| s.pos), REACH);
    around.insert(at);
    let local = index_of(sockets, &around);
    let back = inst.transform().inverse();
    let mut out: Vec<(ConnectorKind, Vec3)> = Vec::new();
    for mate in connect::mates(&local) {
        if mate.verdict != Verdict::Confirmed || mate.male.0 == mate.female.0 {
            continue;
        }
        let (kind, near) = if mate.male.0 == at {
            (mate.male.1, mate.male_pos)
        } else if mate.female.0 == at {
            (mate.female.1, mate.pos)
        } else {
            continue;
        };
        // The part's own connector of that kind nearest the join.
        let Some(socket) = own
            .iter()
            .filter(|s| s.kind == kind)
            .min_by(|a, b| a.pos.distance_squared(near).total_cmp(&b.pos.distance_squared(near)))
        else {
            continue;
        };
        let local = back.transform_point(socket.pos);
        if !out.iter().any(|(k, p)| *k == kind && p.distance(local) <= SAME_PLACE) {
            out.push((kind, local));
        }
    }
    out
}

/// How each candidate would do in `at`'s place, in the order given.
pub fn fits(workspace: &Workspace, catalog: &Catalog, at: PartInstanceId, candidates: &[PartId]) -> Vec<Fit> {
    let Some(old) = workspace.model().get(at) else { return Vec::new() };
    let used = used_connectors(workspace, at);
    candidates
        .iter()
        .map(|&part| {
            let new = PartInstance { part, ..old.clone() };
            let theirs: Vec<(ConnectorKind, Vec3)> = catalog.connectors(part).iter().map(|c| (c.kind, c.position)).collect();
            let kept = used.iter().filter(|(kind, at)| theirs.iter().any(|(k, p)| k == kind && p.distance(*at) <= SAME_PLACE)).count();
            // The collision index skips the part's own id, so the old part
            // is not in its own way.
            let clear = workspace.occupancy().blockers(&new, catalog.size(part).extent()).is_empty();
            Fit { part, kept, used: used.len(), clear }
        })
        .collect()
}
