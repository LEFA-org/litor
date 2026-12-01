//! Undoable edits (v0.2 §19, "Command Pattern").
//!
//! Modelled as an enum rather than `Box<dyn Command>`: the set of edits is
//! closed and small, and a plain data command is trivially serialisable, which
//! is what a project history (Creator tier) will need later.
//!
//! Every variant addresses parts by [`PartInstanceId`], never by index — see
//! v0.2 §9.1 for why that matters for undo.

use litor_model::{Flexible, Group, Link, Locks, PartId, PartInstance, PartInstanceId, Placement, Step, StepId, Submodel, SubmodelId};

#[derive(Debug, Clone, PartialEq)]
pub enum Edit {
    Add(PartInstance),
    Remove(PartInstance),
    Transform {
        id: PartInstanceId,
        /// Where it was and where it goes. A whole placement rather than a
        /// position and a rotation, so that undoing a part that was dragged
        /// off an imported model's free transform puts it back on it.
        from: Placement,
        to: Placement,
    },
    Paint {
        id: PartInstanceId,
        from: u16,
        to: u16,
    },
    /// A part moved to another step.
    SetPartStep {
        id: PartInstanceId,
        from: StepId,
        to: StepId,
    },
    /// A step added at a place in the build order.
    ///
    /// The id is minted when the edit is made and carried here, so redo puts
    /// the *same* step back — otherwise a part placed into it before the undo
    /// would come back pointing at an id nothing has.
    AddStep {
        step: Step,
        at: usize,
    },
    /// A step removed, and every part it sent to a neighbour.
    ///
    /// `moved` is the part that makes this invertible at all:
    /// [`litor_model::Model::remove_step`] hands the departing step's parts to
    /// the step before it, or the one after when the first step goes, and that
    /// rule cannot be run backwards from the result.
    RemoveStep {
        step: Step,
        at: usize,
        moved: Vec<(PartInstanceId, StepId)>,
    },
    RenameStep {
        id: StepId,
        from: String,
        to: String,
    },
    MoveStep {
        id: StepId,
        from: usize,
        to: usize,
    },
    /// What a step says about itself.
    SetStepNote {
        id: StepId,
        from: String,
        to: String,
    },
    /// Where a step is looked at from.
    SetStepCamera {
        id: StepId,
        from: Option<[f32; 6]>,
        to: Option<[f32; 6]>,
    },
    /// A part's place in a linked definition.
    SetSlot {
        id: PartInstanceId,
        from: Option<u32>,
        to: Option<u32>,
    },
    /// An assembly made, id and all, so redo makes the same one.
    AddSubmodel(Submodel),
    RemoveSubmodel(Submodel),
    /// An assembly joined to a linked group, moved as an instance, or let go.
    SetLink {
        submodel: SubmodelId,
        from: Option<Link>,
        to: Option<Link>,
    },
    /// An assembly moved to sit inside another, everything inside it going
    /// along. Checked for loops when it is made, not when it is replayed.
    SetSubmodelParent {
        id: SubmodelId,
        from: Option<SubmodelId>,
        to: Option<SubmodelId>,
    },
    /// What is locked against editing, before and after. The whole set, as
    /// with groups: it is small, and one lock can name many parts.
    SetLocks {
        from: Locks,
        to: Locks,
    },
    /// The groups before and after: made, renamed, taken apart, or a part
    /// joining or leaving one. The whole set, because groups are small and
    /// one edit often touches several (grouping groups re-parents them).
    SetGroups {
        from: Vec<Group>,
        to: Vec<Group>,
    },
    /// A part definition's weight, in grams: the builder's figure, or `None`
    /// for the catalog's. Every instance of the part weighs it.
    SetWeight {
        part: PartId,
        from: Option<f32>,
        to: Option<f32>,
    },
    /// A flexible part's record before and after its shape was edited: its
    /// control points and the lines it goes back out as. Its segments move
    /// by [`Edit::Transform`]s beside this, in the same batch.
    SetFlexible {
        from: Box<Flexible>,
        to: Box<Flexible>,
    },
    /// Several edits that happened as one gesture and must come back as one.
    ///
    /// Dragging twenty parts is twenty [`Edit::Transform`]s, and a builder who
    /// presses undo once means all twenty — pressing it twenty times to
    /// unpick one drag is not an undo history, it is a punishment.
    Batch(Vec<Edit>),
}

impl Edit {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Add(_) => "Add part",
            Self::Remove(_) => "Delete part",
            Self::Transform { .. } => "Move part",
            Self::Paint { .. } => "Paint part",
            Self::SetPartStep { .. } => "Move part to step",
            Self::AddStep { .. } => "Add step",
            Self::RemoveStep { .. } => "Delete step",
            Self::RenameStep { .. } => "Rename step",
            Self::MoveStep { .. } => "Reorder steps",
            Self::SetSlot { .. } => "Link part",
            Self::SetStepNote { .. } => "Step note",
            Self::SetStepCamera { .. } => "Step view",
            Self::AddSubmodel(_) => "Add submodel",
            Self::RemoveSubmodel(_) => "Remove submodel",
            Self::SetLink { .. } => "Link submodel",
            Self::SetSubmodelParent { .. } => "Move submodel",
            Self::SetLocks { .. } => "Lock",
            Self::SetGroups { .. } => "Group parts",
            Self::SetWeight { .. } => "Set part weight",
            Self::SetFlexible { .. } => "Bend",
            // Named for what it is made of. A batch is one gesture, and the
            // gesture is whatever its edits were.
            Self::Batch(edits) => edits.first().map_or("Edit", Self::label),
        }
    }

    /// The edit that reverses this one.
    pub fn inverse(&self) -> Self {
        match self.clone() {
            Self::Add(i) => Self::Remove(i),
            Self::Remove(i) => Self::Add(i),
            Self::Transform { id, from, to } => Self::Transform { id, from: to, to: from },
            Self::Paint { id, from, to } => Self::Paint { id, from: to, to: from },
            Self::SetPartStep { id, from, to } => Self::SetPartStep { id, from: to, to: from },
            Self::AddStep { step, at } => Self::RemoveStep { step, at, moved: Vec::new() },
            Self::RemoveStep { step, at, moved } => {
                // Put the step back first, then the parts — the other order
                // sends them to a step that is not there yet.
                Self::Batch(vec![
                    Self::AddStep { step, at },
                    Self::Batch(
                        moved
                            .into_iter()
                            .map(|(id, to)| Self::SetPartStep { id, from: to, to })
                            .collect(),
                    ),
                ])
            }
            Self::RenameStep { id, from, to } => Self::RenameStep { id, from: to, to: from },
            Self::MoveStep { id, from, to } => Self::MoveStep { id, from: to, to: from },
            Self::SetSlot { id, from, to } => Self::SetSlot { id, from: to, to: from },
            Self::SetStepNote { id, from, to } => Self::SetStepNote { id, from: to, to: from },
            Self::SetStepCamera { id, from, to } => Self::SetStepCamera { id, from: to, to: from },
            Self::AddSubmodel(s) => Self::RemoveSubmodel(s),
            Self::RemoveSubmodel(s) => Self::AddSubmodel(s),
            Self::SetLink { submodel, from, to } => Self::SetLink { submodel, from: to, to: from },
            Self::SetSubmodelParent { id, from, to } => Self::SetSubmodelParent { id, from: to, to: from },
            Self::SetLocks { from, to } => Self::SetLocks { from: to, to: from },
            Self::SetGroups { from, to } => Self::SetGroups { from: to, to: from },
            Self::SetWeight { part, from, to } => Self::SetWeight { part, from: to, to: from },
            Self::SetFlexible { from, to } => Self::SetFlexible { from: to, to: from },
            // **Reversed**, not merely inverted one by one. Adding a part and
            // then moving it undoes as "move it back, then take it away"; the
            // other order tries to move a part that is no longer there.
            Self::Batch(edits) => {
                Self::Batch(edits.iter().rev().map(Self::inverse).collect())
            }
        }
    }

    /// One edit, or a batch of however many — never an empty batch.
    pub fn of(mut edits: Vec<Self>) -> Option<Self> {
        match edits.len() {
            0 => None,
            1 => edits.pop(),
            _ => Some(Self::Batch(edits)),
        }
    }
}

/// Linear undo history. Redo is discarded as soon as a new edit is applied.
#[derive(Debug, Default)]
pub struct History {
    done: Vec<Edit>,
    undone: Vec<Edit>,
}

impl History {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn record(&mut self, edit: Edit) {
        self.done.push(edit);
        self.undone.clear();
    }

    pub fn can_undo(&self) -> bool {
        !self.done.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.undone.is_empty()
    }

    /// Pop the last edit for the caller to revert.
    pub fn take_undo(&mut self) -> Option<Edit> {
        let e = self.done.pop()?;
        self.undone.push(e.clone());
        Some(e)
    }

    /// Pop the last undone edit for the caller to re-apply.
    pub fn take_redo(&mut self) -> Option<Edit> {
        let e = self.undone.pop()?;
        self.done.push(e.clone());
        Some(e)
    }

    pub fn undo_label(&self) -> Option<&'static str> {
        self.done.last().map(Edit::label)
    }

    pub fn redo_label(&self) -> Option<&'static str> {
        self.undone.last().map(Edit::label)
    }

    pub fn clear(&mut self) {
        self.done.clear();
        self.undone.clear();
    }

    /// Drop the last recorded edit without undoing it.
    ///
    /// For a preview: the parts have moved and the history must not say so
    /// yet, because the gesture that moved them is not over.
    pub fn forget_last(&mut self) {
        self.done.pop();
    }

    pub fn depth(&self) -> usize {
        self.done.len()
    }

    /// Make the last `n` recorded edits one, in order: a gesture recorded
    /// in parts — a copy made, then dragged into place — comes back with
    /// one undo. Fewer than `n` recorded, or `n` below two, changes nothing.
    pub fn fold_last(&mut self, n: usize) {
        if n < 2 || self.done.len() < n {
            return;
        }
        let tail = self.done.split_off(self.done.len() - n);
        self.done.push(Edit::Batch(tail));
    }

    /// Drop the edit an undo just put up for redo: an undo that is to leave
    /// nothing behind, as if the edit had never been made.
    pub fn forget_redo(&mut self) {
        self.undone.pop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use litor_model::{Orientation, PartId, Pos};

    fn inst(id: u64) -> PartInstance {
        PartInstance::on_grid(
            PartInstanceId(id),
            PartId(0),
            4,
            Pos::from_cells(0, 0, 0),
            Orientation::IDENTITY,
            litor_model::StepId::FIRST,
        )
    }

    #[test]
    fn folded_edits_undo_as_one_and_last_first() {
        let mut h = History::new();
        h.record(Edit::Add(inst(1)));
        h.record(Edit::Add(inst(2)));
        let moved = Edit::Transform {
            id: PartInstanceId(2),
            from: Placement::Grid { pos: Pos::from_cells(0, 0, 0), orient: Orientation::IDENTITY },
            to: Placement::Grid { pos: Pos::from_cells(3, 0, 0), orient: Orientation::IDENTITY },
        };
        h.record(moved.clone());
        h.fold_last(2);
        assert_eq!(h.depth(), 2, "the copy and its drag are one entry");
        assert_eq!(h.undo_label(), Some("Add part"));
        let undone = h.take_undo().expect("one to undo");
        // Undone, the drag goes back before the copy is taken away.
        assert_eq!(undone.inverse(), Edit::Batch(vec![moved.inverse(), Edit::Remove(inst(2))]));
        h.fold_last(5);
        assert_eq!(h.depth(), 1, "too few to fold is left alone");
        h.forget_redo();
        assert!(!h.can_redo());
    }

    #[test]
    fn inverse_round_trips() {
        let e = Edit::Add(inst(1));
        assert_eq!(e.inverse().inverse(), e);

        let t = Edit::Transform {
            id: PartInstanceId(1),
            from: Placement::Grid {
                pos: Pos::from_cells(0, 0, 0),
                orient: Orientation::IDENTITY,
            },
            to: Placement::Grid {
                pos: Pos::from_cells(1, 0, 0),
                orient: Orientation::IDENTITY.yaw_cw(),
            },
        };
        assert_eq!(t.inverse().inverse(), t);
    }

    #[test]
    fn a_new_edit_clears_the_redo_stack() {
        let mut h = History::new();
        h.record(Edit::Add(inst(1)));
        h.take_undo();
        assert!(h.can_redo());
        h.record(Edit::Add(inst(2)));
        assert!(!h.can_redo());
    }

    #[test]
    fn undo_then_redo_returns_the_same_edit() {
        let mut h = History::new();
        let e = Edit::Add(inst(1));
        h.record(e.clone());
        assert_eq!(h.take_undo(), Some(e.clone()));
        assert!(!h.can_undo());
        assert_eq!(h.take_redo(), Some(e));
        assert!(h.can_undo());
    }

    #[test]
    fn labels_track_the_top_of_each_stack() {
        let mut h = History::new();
        h.record(Edit::Add(inst(1)));
        assert_eq!(h.undo_label(), Some("Add part"));
        h.take_undo();
        assert_eq!(h.undo_label(), None);
        assert_eq!(h.redo_label(), Some("Add part"));
    }
}
