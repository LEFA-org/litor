//! One undo history for everything a builder changes.
//!
//! The model's edits live in [`litor_build::Workspace`]'s own history, which
//! is exact and stays where it is. What did not have one is everything saved
//! *beside* the model — the rig corrections, the pose, the pose library — so
//! a welded joint or a turned elbow could not be taken back. This log
//! interleaves the two: an entry is either "one step of the workspace's
//! history" or a snapshot of those side things from before a change.
//!
//! Keeping the workspace authoritative for its own edits means nothing that
//! edits the model has to know this exists. The log notices model edits by
//! the workspace history growing ([`UndoLog::sync`]).

use litor_build::Workspace;
use litor_build::rig::{NamedPose, PoseLibrary, RigEdits};
use litor_model::PartInstanceId;

use super::LitorApp;

/// What the side of a document was, at one moment.
#[derive(Debug, Clone, PartialEq)]
pub struct SideState {
    pub rig_edits: RigEdits,
    pub held: Option<PartInstanceId>,
    /// The pose, against the parts its joints join — joint ids do not
    /// survive a rebuild, and restoring the rig is a rebuild.
    pub pose: NamedPose,
    pub library: PoseLibrary,
    /// The instruction documents. Small, and edited a property at a time,
    /// so a snapshot is the honest undo.
    pub manuals: Vec<litor_build::instructions::InstructionDocument>,
}

#[derive(Debug, Clone)]
enum Entry {
    /// One step of the workspace's own history.
    Model,
    /// The side state from before (or, once undone, after) a change.
    ///
    /// `joined` is how many model entries sit just under it that were made
    /// with it: a change that is both (a review's suggestion moves parts
    /// between steps and brings the document along) is one undo, not two.
    Side { label: &'static str, key: u64, state: Box<SideState>, joined: usize },
}

#[derive(Debug, Default)]
pub struct UndoLog {
    done: Vec<Entry>,
    undone: Vec<Entry>,
    /// How deep the workspace history was when last looked at.
    model_depth: usize,
}

impl UndoLog {
    /// Catch up with edits the workspace recorded on its own.
    pub fn sync(&mut self, workspace: &Workspace) {
        let depth = workspace.history().depth();
        if depth > self.model_depth {
            for _ in self.model_depth..depth {
                self.done.push(Entry::Model);
            }
            self.undone.clear();
        } else if depth < self.model_depth {
            // A preview taken back with `forget_last`: drop the newest model
            // entries, leaving any side entries around them alone.
            let mut extra = self.model_depth - depth;
            let mut i = self.done.len();
            while extra > 0 && i > 0 {
                i -= 1;
                if matches!(self.done[i], Entry::Model) {
                    self.done.remove(i);
                    extra -= 1;
                }
            }
        }
        self.model_depth = depth;
    }

    pub fn clear(&mut self, workspace: &Workspace) {
        self.done.clear();
        self.undone.clear();
        self.model_depth = workspace.history().depth();
    }

    pub fn can_undo(&self, workspace: &Workspace) -> bool {
        !self.done.is_empty() || workspace.history().depth() > self.model_depth
    }

    pub fn can_redo(&self, _workspace: &Workspace) -> bool {
        !self.undone.is_empty()
    }

    /// Remember the side state before a change to it.
    ///
    /// Consecutive changes with the same label and a non-zero key fold into
    /// one entry: dragging a slider is one change, not sixty.
    pub fn record_side(&mut self, label: &'static str, key: u64, before: SideState) {
        self.undone.clear();
        if key != 0
            && let Some(Entry::Side { label: l, key: k, .. }) = self.done.last()
            && *l == label
            && *k == key
        {
            return;
        }
        self.done.push(Entry::Side { label, key, state: Box::new(before), joined: 0 });
    }

    /// Make the newest side entry and the `models` model entries under it
    /// one undo. Call straight after [`Self::record_side`], when that many
    /// model edits were made just before it.
    pub fn join_last(&mut self, models: usize) {
        let under = self.done.iter().rev().skip(1).take_while(|e| matches!(e, Entry::Model)).count();
        if let Some(Entry::Side { joined, .. }) = self.done.last_mut() {
            *joined = models.min(under);
        }
    }

    /// Take the newest side entry off, as an undo would, and give back the
    /// state it restores.
    #[cfg(test)]
    pub fn pop_done(&mut self) -> Option<SideState> {
        match self.done.pop()? {
            Entry::Side { state, .. } => Some(*state),
            Entry::Model => None,
        }
    }
}

impl LitorApp {
    pub(super) fn side_state(&self) -> SideState {
        SideState {
            rig_edits: self.rig_edits.clone(),
            held: self.held_part,
            pose: NamedPose::capture("", &self.rig, &self.pose),
            library: self.poses.clone(),
            manuals: self.manuals.clone(),
        }
    }

    /// Put the side of the document back to a snapshot.
    fn restore_side(&mut self, state: SideState) {
        // Connection decisions ride in the rig edits but the rig does not
        // read them: taking one back must not rebuild the rig.
        let rig_changed = {
            let mut theirs = state.rig_edits.clone();
            theirs.connections = self.rig_edits.connections.clone();
            theirs != self.rig_edits
        };
        if rig_changed || state.held != self.held_part {
            self.rig_edits = state.rig_edits;
            self.held_part = state.held;
            self.rebuild_rig_keeping_selection();
        } else {
            self.rig_edits.connections = state.rig_edits.connections;
        }
        self.poses = state.library;
        self.manuals = state.manuals;
        let (pose, _) = state.pose.apply(&self.rig);
        self.pose = pose;
        self.refresh_pose();
        self.touched();
    }

    /// Note that a side change is about to happen. Call before making it.
    pub(super) fn side_edit(&mut self, label: &'static str, key: u64) {
        self.undo_log.sync(&self.workspace);
        let before = self.side_state();
        self.undo_log.record_side(label, key, before);
    }

    /// Undo or redo one step, keeping the selection honest.
    pub(super) fn undo(&mut self, forward: bool) {
        self.undo_log.sync(&self.workspace);
        let entry = if forward { self.undo_log.undone.pop() } else { self.undo_log.done.pop() };
        let Some(entry) = entry else {
            self.status = crate::i18n::t(if forward { "Nothing to redo." } else { "Nothing to undo." }).into();
            return;
        };
        let verb = crate::i18n::t(if forward { "Redo" } else { "Undo" });
        let back = match entry {
            Entry::Model => {
                self.status = format!("{verb}.");
                if forward {
                    self.workspace.redo(&self.catalog);
                } else {
                    self.workspace.undo(&self.catalog);
                }
                self.undo_log.model_depth = self.workspace.history().depth();
                Entry::Model
            }
            Entry::Side { label, key, state, joined } => {
                // The model edits made with it go first, and go along: they
                // are put on the other stack under it, as they were.
                let mut taken = 0;
                for _ in 0..joined {
                    let from = if forward { &mut self.undo_log.undone } else { &mut self.undo_log.done };
                    if !matches!(from.last(), Some(Entry::Model)) {
                        break;
                    }
                    from.pop();
                    if forward {
                        self.workspace.redo(&self.catalog);
                    } else {
                        self.workspace.undo(&self.catalog);
                    }
                    taken += 1;
                }
                self.undo_log.model_depth = self.workspace.history().depth();
                let to = if forward { &mut self.undo_log.done } else { &mut self.undo_log.undone };
                to.extend(std::iter::repeat_n(Entry::Model, taken));
                let now = self.side_state();
                self.restore_side(*state);
                self.status = crate::i18n::tf("{verb} {what}.", &[("verb", &verb), ("what", &crate::i18n::t(label))]);
                Entry::Side { label, key, state: Box::new(now), joined: taken }
            }
        };
        if forward {
            self.undo_log.done.push(back);
        } else {
            self.undo_log.undone.push(back);
        }
        // A resurrected part keeps its id, but a deleted one must not stay
        // selected. A batch undo can resurrect some of what it removed and
        // not the rest, so this filters rather than clears.
        let model = self.workspace.model();
        self.selection.retain(|id| model.get(id).is_some());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(n: u64) -> SideState {
        SideState {
            rig_edits: RigEdits::default(),
            held: Some(PartInstanceId(n)),
            pose: NamedPose { name: String::new(), angles: Vec::new(), note: String::new(), created: 0 },
            library: PoseLibrary::default(),
            manuals: Vec::new(),
        }
    }

    #[test]
    fn a_slider_drag_is_one_entry() {
        let mut log = UndoLog::default();
        log.record_side("Turn joint", 7, state(1));
        log.record_side("Turn joint", 7, state(2));
        log.record_side("Turn joint", 7, state(3));
        assert_eq!(log.done.len(), 1);
        match &log.done[0] {
            Entry::Side { state, .. } => assert_eq!(state.held, Some(PartInstanceId(1)), "the first before"),
            Entry::Model => panic!(),
        }
        log.record_side("Turn joint", 8, state(4));
        assert_eq!(log.done.len(), 2, "another joint is another change");
        log.record_side("Weld", 0, state(5));
        log.record_side("Weld", 0, state(6));
        assert_eq!(log.done.len(), 4, "key 0 never folds");
    }

    #[test]
    fn model_edits_are_noticed_and_a_new_one_clears_redo() {
        let catalog = litor_parts::Catalog::new();
        let mut ws = Workspace::new();
        let mut log = UndoLog::default();
        log.clear(&ws);
        let part = catalog.find("3001").unwrap_or(litor_model::PartId(0));
        ws.add_part(
            &catalog,
            part,
            4,
            litor_model::Pos::new(0, 0, 0),
            litor_model::Orientation::IDENTITY,
            litor_model::StepId::FIRST,
        )
        .expect("room");
        assert!(log.can_undo(&ws), "seen before sync too");
        log.sync(&ws);
        assert_eq!(log.done.len(), 1);
        log.undone.push(Entry::Model);
        ws.add_part(
            &catalog,
            part,
            4,
            litor_model::Pos::new(200, 0, 0),
            litor_model::Orientation::IDENTITY,
            litor_model::StepId::FIRST,
        )
        .expect("room");
        log.sync(&ws);
        assert_eq!(log.done.len(), 2);
        assert!(log.undone.is_empty());
    }
}
