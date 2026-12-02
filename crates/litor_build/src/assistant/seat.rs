//! Where a part would go if it were put near a point: the connection
//! engine's answer, with what it would be joined to and whether it clears.
//!
//! The Assistant never invents a position. It asks the same search the
//! pointer uses in BUILD ([`litor_snap::candidates`]) for seats near a point
//! it has reason to look at — two free studs, a free hole — and keeps the
//! ones the face-level collision check lets through.

use glam::Vec3;
use litor_model::{Orientation, PartId, PartInstance, PartInstanceId, Placement, Pos, StepId};
use litor_parts::Catalog;
use litor_snap::Allowed;

use crate::Workspace;
use crate::connect::{self, Mate, PartConnectors};

/// A place a part could go.
#[derive(Debug, Clone)]
pub struct Seat {
    pub placement: Placement,
    /// Who it would be joined to, sorted.
    pub joined: Vec<PartInstanceId>,
    /// Every connector it would seat.
    pub mates: Vec<Mate>,
}

/// The part as it would stand at `placement`, under an id nothing has.
pub fn probe(part: PartId, placement: Placement) -> PartInstance {
    let mut inst = PartInstance::on_grid(PartInstanceId(u64::MAX), part, 0, Pos::new(0, 0, 0), Orientation::IDENTITY, StepId::FIRST);
    inst.placement = placement;
    inst
}

/// What `part` at `placement` would be joined to, and by what.
pub fn joins_of(workspace: &Workspace, catalog: &Catalog, part: PartId, placement: Placement) -> (Vec<PartInstanceId>, Vec<Mate>) {
    let inst = probe(part, placement);
    let sockets = connect::world_sockets(&inst, &PartConnectors::connectors(catalog, part));
    let mates = connect::joins(workspace.sockets(), &sockets);
    let mut joined: Vec<PartInstanceId> =
        mates.iter().flat_map(|m| [m.male.0, m.female.0]).filter(|id| *id != inst.id).collect();
    joined.sort_unstable();
    joined.dedup();
    (joined, mates)
}

/// The lowest a part of the model reaches, in LDU: what nothing the
/// Assistant adds goes below (a plate put under bricks that stand on the
/// build plate would be under the plate).
pub fn floor_of(workspace: &Workspace, catalog: &Catalog) -> i32 {
    workspace.model().iter().map(|i| i.bounds(catalog.size(i.part).extent()).0.y).min().unwrap_or(0)
}

/// Seats for `part` within `radius` of `near`, best first, that run into
/// nothing, go no lower than `floor` and that `want` accepts — at most
/// `limit`.
#[allow(clippy::too_many_arguments)]
pub fn seats_near(
    workspace: &Workspace,
    catalog: &Catalog,
    part: PartId,
    near: Vec3,
    radius: f32,
    allow: Allowed,
    limit: usize,
    floor: i32,
    min_joints: usize,
    want: &dyn Fn(&Seat) -> bool,
) -> Vec<Seat> {
    let local = PartConnectors::connectors(catalog, part);
    if local.is_empty() {
        return Vec::new();
    }
    let (lo, hi) = catalog.mesh(part).bounds();
    let params = litor_snap::Params { allow, radius, centre: Some((Vec3::from(lo) + Vec3::from(hi)) * 0.5), ..Default::default() };
    let found = litor_snap::candidates(&local, workspace.sockets(), near, params);
    let mut out: Vec<Seat> = Vec::new();
    for snap in found.iter().take(400) {
        // The engine's own count of connectors seated: a part that seats
        // fewer than asked is not looked at further.
        if snap.joints < min_joints {
            continue;
        }
        let turned = match snap.rotation {
            Some(m) => litor_model::Transform { cols: [m.x_axis.to_array(), m.y_axis.to_array(), m.z_axis.to_array(), [0.0; 3]] },
            None => litor_model::Transform::from_grid(Pos::new(0, 0, 0), snap.orientation),
        };
        let placement = Placement::from_transform(turned.translated(snap.translation));
        if out.iter().any(|s| s.placement == placement) {
            continue;
        }
        // What it would join first, and whether that is what was asked for:
        // cheap. Whether it is in the way, which is not, last.
        let (joined, mates) = joins_of(workspace, catalog, part, placement);
        if joined.is_empty() {
            continue;
        }
        let found = Seat { placement, joined, mates };
        if !want(&found) {
            continue;
        }
        let inst = probe(part, placement);
        if inst.bounds(catalog.size(part).extent()).0.y < floor {
            continue;
        }
        if !workspace.blockers_of(catalog, &inst).is_empty() {
            continue;
        }
        out.push(found);
        if out.len() >= limit {
            break;
        }
    }
    out
}
