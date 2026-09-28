//! What is selected.
//!
//! One part at a time was the shape of this for a long while — `selection:
//! Option<PartInstanceId>` — and it is the single root of six P0 gaps:
//! multi-select, copy, paste, duplicate, hide and isolate all want more than
//! one part, and none of them can be built on an `Option`.

use std::collections::HashSet;

use litor_model::PartInstanceId;

/// The selected parts, in the order they were picked.
///
/// Two containers for one set, which is worth the duplication for two
/// measured reasons:
///
/// * **The vector keeps the order.** The last part picked is the *primary* —
///   the one the inspector describes and the one a "same colour as this"
///   command means — and a set has no last. Order also has to be the same on
///   every run, because what is selected reaches the renderer and, one day, a
///   file; iterating a `HashSet` into either is how two runs of the same model
///   come to differ.
/// * **The set answers the question that is asked ten thousand times a
///   frame.** `sync_gpu` tests every instance in the model against the
///   selection on every upload. With three hundred parts selected in a
///   ten-thousand-part model, a linear scan is three million comparisons per
///   upload; a hash lookup is ten thousand.
#[derive(Debug, Clone, Default)]
pub struct Selection {
    ids: Vec<PartInstanceId>,
    index: HashSet<PartInstanceId>,
    /// Bumped on every change.
    ///
    /// The viewport's upload key is a tuple compared with `!=` each frame, and
    /// a `Vec` in it would be cloned every frame to do that. A counter is what
    /// `Workspace::revision` already uses to answer the same question.
    revision: u64,
}

impl Selection {
    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    pub fn len(&self) -> usize {
        self.ids.len()
    }

    pub fn contains(&self, id: PartInstanceId) -> bool {
        self.index.contains(&id)
    }

    pub fn iter(&self) -> impl Iterator<Item = PartInstanceId> + '_ {
        self.ids.iter().copied()
    }

    pub fn ids(&self) -> &[PartInstanceId] {
        &self.ids
    }

    /// The part the panels describe: the one picked last.
    pub fn primary(&self) -> Option<PartInstanceId> {
        self.ids.last().copied()
    }

    /// The selection when it is exactly one part.
    ///
    /// For the controls that only make sense on one — pinning a rig's root,
    /// marking one end of a joint. They disable themselves rather than guess
    /// which of five parts was meant.
    pub fn single(&self) -> Option<PartInstanceId> {
        (self.ids.len() == 1).then(|| self.ids[0])
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn clear(&mut self) {
        if !self.ids.is_empty() {
            self.ids.clear();
            self.index.clear();
            self.revision += 1;
        }
    }

    /// Select exactly this, or nothing.
    pub fn set_one(&mut self, id: Option<PartInstanceId>) {
        match id {
            Some(id) if self.single() == Some(id) => {}
            Some(id) => {
                self.ids = vec![id];
                self.index = HashSet::from([id]);
                self.revision += 1;
            }
            None => self.clear(),
        }
    }

    pub fn insert(&mut self, id: PartInstanceId) {
        if self.index.insert(id) {
            self.ids.push(id);
            self.revision += 1;
        }
    }

    pub fn remove(&mut self, id: PartInstanceId) {
        if self.index.remove(&id) {
            self.ids.retain(|x| *x != id);
            self.revision += 1;
        }
    }

    /// In if it was out, out if it was in.
    pub fn toggle(&mut self, id: PartInstanceId) {
        if self.contains(id) {
            self.remove(id);
        } else {
            self.insert(id);
        }
    }

    pub fn extend(&mut self, ids: impl IntoIterator<Item = PartInstanceId>) {
        for id in ids {
            self.insert(id);
        }
    }

    /// Drop whatever no longer passes — after an undo, say, where some of a
    /// batch came back and some did not.
    pub fn retain(&mut self, keep: impl Fn(PartInstanceId) -> bool) {
        let before = self.ids.len();
        self.ids.retain(|id| keep(*id));
        if self.ids.len() != before {
            self.index = self.ids.iter().copied().collect();
            self.revision += 1;
        }
    }
}

impl FromIterator<PartInstanceId> for Selection {
    fn from_iter<T: IntoIterator<Item = PartInstanceId>>(iter: T) -> Self {
        let mut out = Self::default();
        out.extend(iter);
        out
    }
}

/// What a click does to what is already selected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SelectMode {
    /// Replace the selection with what was clicked.
    #[default]
    Replace,
    /// Add it, or take it away if it was already there. Shift.
    Toggle,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(n: u64) -> PartInstanceId {
        PartInstanceId(n)
    }

    #[test]
    fn the_primary_is_the_one_picked_last() {
        let mut s = Selection::default();
        s.insert(id(1));
        s.insert(id(2));
        s.insert(id(3));
        assert_eq!(s.primary(), Some(id(3)));
        assert_eq!(s.single(), None, "three parts is not one part");
    }

    #[test]
    fn selecting_the_same_part_twice_changes_nothing() {
        let mut s = Selection::default();
        s.insert(id(1));
        let revision = s.revision();
        s.insert(id(1));
        assert_eq!(s.len(), 1);
        assert_eq!(s.revision(), revision, "no change, no re-upload");
    }

    #[test]
    fn toggling_takes_a_part_out_and_leaves_the_order_of_the_rest() {
        let mut s = Selection::default();
        s.extend([id(1), id(2), id(3)]);
        s.toggle(id(2));
        assert_eq!(s.ids(), [id(1), id(3)]);
        s.toggle(id(2));
        assert_eq!(s.ids(), [id(1), id(3), id(2)], "and puts it back at the end");
    }

    #[test]
    fn setting_one_part_that_is_already_the_only_one_is_not_a_change() {
        // Clicking the selected part again must not make the viewport
        // re-upload every instance in the model.
        let mut s = Selection::default();
        s.set_one(Some(id(7)));
        let revision = s.revision();
        s.set_one(Some(id(7)));
        assert_eq!(s.revision(), revision);
    }

    #[test]
    fn retain_drops_what_is_gone_and_keeps_the_rest() {
        let mut s = Selection::default();
        s.extend([id(1), id(2), id(3)]);
        s.retain(|x| x != id(2));
        assert_eq!(s.ids(), [id(1), id(3)]);
        assert!(!s.contains(id(2)));
    }

    #[test]
    fn an_empty_selection_stays_quiet() {
        let mut s = Selection::default();
        s.clear();
        assert_eq!(s.revision(), 0);
        assert!(s.is_empty());
        assert_eq!(s.primary(), None);
    }
}
