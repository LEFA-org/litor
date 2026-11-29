//! Locks: what the builder put out of reach of editing, and the one check
//! every edit makes against them.
//!
//! See [`litor_model::Locks`] for what a lock is. Locking and unlocking is
//! one [`Edit::SetLocks`] holding the set before and after, so it undoes like
//! anything else. The check ([`Workspace::guard`]) sits in the workspace's
//! own edit calls — move, turn, delete, paint, replace — rather than in the
//! app's many ways of asking for them, so no new way in can forget it. Undo
//! and redo do not pass through it: taking back an edit made before the lock
//! is the builder's history, not an edit.
//!
//! Two kinds of lock, one rule:
//!
//! * **A locked part** (or every part in a locked submodel) is not edited at
//!   all.
//! * **A locked connection** — the builder's "yes, and keep it" about two
//!   parts, [`crate::decisions::Decisions::locked`] — is not taken apart. Its
//!   two parts move together or not at all: a drag, a nudge or a turn that
//!   would carry one and leave the other is refused, as Disconnect is.
//!   Deleting one of them is still a delete: the decision goes with the part.

use std::collections::{BTreeSet, HashSet};

use litor_model::{Locks, PartInstanceId, SubmodelId};

use crate::decisions::Pair;
use crate::{BuildError, Edit, Workspace};

impl Workspace {
    /// The pairs whose connection the builder locked. The app owns the
    /// decisions (they are saved with the rig's corrections) and hands the
    /// set in whenever it changes.
    pub fn set_held_connections(&mut self, pairs: &BTreeSet<Pair>) {
        if self.held != *pairs {
            self.held = pairs.clone();
        }
    }

    pub fn held_connections(&self) -> &BTreeSet<Pair> {
        &self.held
    }

    /// Lock or unlock parts, as one undo step. Returns how many changed.
    pub fn set_parts_locked(&mut self, ids: &[PartInstanceId], locked: bool) -> usize {
        let from = self.model.locks().clone();
        let mut to = from.clone();
        let n = ids
            .iter()
            .filter(|id| self.model.get(**id).is_some())
            .filter(|id| if locked { to.parts.insert(**id) } else { to.parts.remove(*id) })
            .count();
        self.record_locks(from, to);
        n
    }

    /// Lock or unlock a submodel and everything inside it. The model itself
    /// is not a submodel to lock: locking every part is what that would be.
    pub fn set_submodel_locked(&mut self, id: SubmodelId, locked: bool) -> bool {
        if id == SubmodelId::ROOT || self.model.submodel(id).is_none() {
            return false;
        }
        let from = self.model.locks().clone();
        let mut to = from.clone();
        let changed = if locked { to.submodels.insert(id) } else { to.submodels.remove(&id) };
        self.record_locks(from, to);
        changed
    }

    fn record_locks(&mut self, from: Locks, to: Locks) {
        if from != to {
            self.record_structural(Edit::SetLocks { from, to });
        }
    }

    /// Whether these parts may be edited. `moving` is the set an edit changes
    /// the placement of, when it moves anything: a locked connection with
    /// exactly one end in it would be pulled apart.
    pub fn guard(&self, ids: &[PartInstanceId], moving: bool) -> Result<(), BuildError> {
        let locked = self.model.locked_among(ids.iter().copied());
        if !locked.is_empty() {
            return Err(BuildError::Locked(locked));
        }
        if moving && !self.held.is_empty() {
            let set: HashSet<PartInstanceId> = ids.iter().copied().collect();
            let present = |id: PartInstanceId| self.model.get(id).is_some();
            if let Some(&(a, b)) = self
                .held
                .iter()
                .find(|(a, b)| set.contains(a) != set.contains(b) && present(*a) && present(*b))
            {
                // The one moving first, so the message names it.
                return Err(if set.contains(&a) { BuildError::HeldTogether(a, b) } else { BuildError::HeldTogether(b, a) });
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use litor_model::{Orientation, Placement, Pos, StepId};
    use litor_parts::Catalog;

    use super::*;

    fn two_bricks() -> (Workspace, Catalog, [PartInstanceId; 2]) {
        let catalog = Catalog::new();
        let brick = catalog.find("3001").expect("procedural brick");
        let mut ws = Workspace::new();
        let a = ws.add_part(&catalog, brick, 4, Pos::new(0, 0, 0), Orientation::IDENTITY, StepId::FIRST).expect("room");
        let b = ws.add_part(&catalog, brick, 4, Pos::new(200, 0, 0), Orientation::IDENTITY, StepId::FIRST).expect("room");
        (ws, catalog, [a, b])
    }

    fn moved(ws: &Workspace, id: PartInstanceId) -> Placement {
        match ws.model().get(id).expect("there").placement {
            Placement::Grid { pos, orient } => Placement::Grid { pos: pos + Pos::new(0, 0, 40), orient },
            free => free,
        }
    }

    #[test]
    fn a_locked_part_is_not_moved_turned_deleted_painted_or_replaced() {
        let (mut ws, catalog, [a, b]) = two_bricks();
        assert_eq!(ws.set_parts_locked(&[a], true), 1);
        let before = ws.model().get(a).cloned();
        let depth = ws.history().depth();

        let locked = Err(BuildError::Locked(vec![a]));
        assert_eq!(ws.transform_many(&catalog, &[(a, moved(&ws, a)), (b, moved(&ws, b))]), locked);
        assert_eq!(ws.preview_transform(&catalog, &[(a, moved(&ws, a))]), locked);
        assert_eq!(ws.move_part(&catalog, a, Pos::new(20, 0, 0)), locked);
        assert_eq!(ws.turn_part(&catalog, a, Orientation::IDENTITY.yaw_cw()), locked);
        assert_eq!(ws.paint_part(&catalog, a, 1), locked);
        assert_eq!(ws.remove_part(&catalog, a), locked);
        let swap = litor_model::PartInstance { color: 1, ..before.clone().expect("there") };
        assert_eq!(ws.replace_parts(&catalog, &[swap]), Err(BuildError::Locked(vec![a])));
        // The many-part calls leave the locked one out and do the rest.
        assert_eq!(ws.paint_many(&catalog, &[a, b], 1), 1);
        assert_eq!(ws.remove_parts(&catalog, &[a, b]), 1);

        assert_eq!(ws.model().get(a).cloned(), before, "untouched");
        assert!(ws.model().get(b).is_none(), "the unlocked one went");
        assert_eq!(ws.history().depth(), depth + 2, "only the paint and the delete of the other");
    }

    #[test]
    fn locking_is_one_undo_step_and_unlocking_frees_the_part() {
        let (mut ws, catalog, [a, b]) = two_bricks();
        let depth = ws.history().depth();
        ws.set_parts_locked(&[a, b], true);
        assert_eq!(ws.history().depth(), depth + 1);
        assert!(ws.model().is_locked(a) && ws.model().is_locked(b));
        assert_eq!(ws.set_parts_locked(&[a, b], true), 0, "already locked: no edit");
        assert_eq!(ws.history().depth(), depth + 1);

        assert!(ws.undo(&catalog));
        assert!(!ws.model().is_locked(a), "undo unlocks");
        assert!(ws.redo(&catalog));
        assert!(ws.model().is_locked(a));
        ws.set_parts_locked(&[a], false);
        assert_eq!(ws.move_part(&catalog, a, Pos::new(0, 0, 40)), Ok(()));
        assert!(ws.model().is_locked(b), "the other stays locked");
    }

    #[test]
    fn a_locked_submodel_locks_every_part_inside_it() {
        let (mut ws, catalog, [a, b]) = two_bricks();
        let wing = ws.add_submodel("Wing", None);
        let flap = ws.add_submodel("Flap", Some(wing));
        ws.set_part_submodel(&[a], flap);
        assert!(ws.set_submodel_locked(wing, true));
        assert!(ws.model().is_locked(a), "inside a submodel inside the locked one");
        assert!(!ws.model().is_locked(b));
        assert_eq!(ws.move_part(&catalog, a, Pos::new(0, 0, 40)), Err(BuildError::Locked(vec![a])));
        assert!(!ws.set_submodel_locked(SubmodelId::ROOT, true), "the model itself is not locked");
        assert!(ws.set_submodel_locked(wing, false));
        assert_eq!(ws.move_part(&catalog, a, Pos::new(0, 0, 40)), Ok(()));
    }

    #[test]
    fn a_locked_connection_moves_whole_or_not_at_all() {
        let (mut ws, catalog, [a, b]) = two_bricks();
        ws.set_held_connections(&BTreeSet::from([crate::decisions::pair(a, b)]));
        // One end alone: refused, naming the end that moves.
        assert_eq!(ws.move_part(&catalog, b, Pos::new(0, 0, 40)), Err(BuildError::HeldTogether(b, a)));
        assert_eq!(ws.transform_many(&catalog, &[(a, moved(&ws, a))]), Err(BuildError::HeldTogether(a, b)));
        // Both together: a move, the connection kept.
        assert_eq!(ws.transform_many(&catalog, &[(a, moved(&ws, a)), (b, moved(&ws, b))]), Ok(()));
        // Repainting is not taking apart.
        assert_eq!(ws.paint_part(&catalog, a, 1), Ok(()));
    }
}
