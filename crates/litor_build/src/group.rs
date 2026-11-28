//! Groups: named sets of parts, edited through the undo history.
//!
//! See [`litor_model::Group`] for what a group is. Every change here is one
//! [`Edit::SetGroups`] holding the set before and after, so one undo takes
//! back a grouping however many groups it re-parented. Deleting a part takes
//! it out of its group in the same undo step as the delete, and a group left
//! with nothing in it goes with it ([`Workspace::with_groups`]).

use std::collections::HashSet;

use litor_model::{Group, GroupId, PartInstanceId};

use crate::{Edit, Workspace};

impl Workspace {
    /// Make a group of these parts. `None` when none of them is in the model.
    pub fn group_parts(&mut self, ids: &[PartInstanceId], name: Option<&str>) -> Option<GroupId> {
        let from = self.model.groups().to_vec();
        let name = match name.map(str::trim) {
            Some(typed) if !typed.is_empty() => typed.to_owned(),
            _ => format!("Group {}", from.len() + 1),
        };
        let id = self.model.create_group(name, ids)?;
        self.record_groups(from);
        Some(id)
    }

    pub fn rename_group(&mut self, id: GroupId, name: impl Into<String>) -> bool {
        let name = name.into();
        if self.model.group(id).is_none_or(|g| g.name == name) {
            return false;
        }
        let from = self.model.groups().to_vec();
        self.model.rename_group(id, name);
        self.record_groups(from)
    }

    /// Take a group apart. Its parts stay where they are.
    pub fn ungroup(&mut self, id: GroupId) -> bool {
        self.ungroup_many(&[id]) > 0
    }

    /// Take several groups apart as one undo step. Returns how many went.
    pub fn ungroup_many(&mut self, ids: &[GroupId]) -> usize {
        let from = self.model.groups().to_vec();
        let n = ids.iter().filter(|id| self.model.ungroup(**id)).count();
        self.record_groups(from);
        n
    }

    /// The groups a selection names, for "Ungroup": the outermost groups it
    /// holds whole, or else the groups its parts are directly in.
    pub fn groups_of_selection(&self, ids: &[PartInstanceId]) -> Vec<GroupId> {
        let model = &self.model;
        let set: HashSet<PartInstanceId> = ids.iter().copied().collect();
        let whole: Vec<GroupId> = model
            .groups()
            .iter()
            .map(|g| g.id)
            .filter(|g| {
                let held = model.group_parts(*g);
                !held.is_empty() && held.iter().all(|p| set.contains(p))
            })
            .collect();
        let outer: Vec<GroupId> = whole
            .iter()
            .copied()
            .filter(|g| model.group(*g).and_then(|g| g.parent).is_none_or(|p| !whole.contains(&p)))
            .collect();
        if !outer.is_empty() {
            return outer;
        }
        let mut direct: Vec<GroupId> = ids.iter().filter_map(|p| model.group_of(*p)).collect();
        direct.sort_unstable();
        direct.dedup();
        direct
    }

    /// Put parts directly into a group. Returns how many joined.
    pub fn add_to_group(&mut self, id: GroupId, ids: &[PartInstanceId]) -> usize {
        let from = self.model.groups().to_vec();
        let n = self.model.add_to_group(id, ids);
        self.record_groups(from);
        n
    }

    /// Take parts out of every group. Returns how many were in one.
    pub fn remove_from_groups(&mut self, ids: &[PartInstanceId]) -> usize {
        let from = self.model.groups().to_vec();
        let n = self.model.remove_from_groups(ids);
        self.record_groups(from);
        n
    }

    /// Record a group change already made to the model. `false`, and nothing
    /// recorded, when nothing changed.
    fn record_groups(&mut self, from: Vec<Group>) -> bool {
        let to = self.model.groups().to_vec();
        if from == to {
            return false;
        }
        let edit = Edit::SetGroups { from, to };
        self.note(&edit);
        self.history.record(edit);
        self.revision += 1;
        true
    }

    /// `edit`, and — when it deletes parts that are in groups — the groups
    /// without them, in the same gesture.
    pub(crate) fn with_groups(&self, edit: Edit) -> Edit {
        if self.model.groups().is_empty() {
            return edit;
        }
        let mut removed = HashSet::new();
        let mut added = HashSet::new();
        collect(&edit, &mut removed, &mut added);
        // A part replaced under its own id is still there.
        removed.retain(|id| !added.contains(id));
        if removed.is_empty() || !self.model.groups().iter().any(|g| g.members.iter().any(|p| removed.contains(p))) {
            return edit;
        }
        let from = self.model.groups().to_vec();
        let to = self.model.groups_without(&removed);
        Edit::Batch(vec![edit, Edit::SetGroups { from, to }])
    }
}

/// Every part an edit takes out and puts in.
fn collect(edit: &Edit, removed: &mut HashSet<PartInstanceId>, added: &mut HashSet<PartInstanceId>) {
    match edit {
        Edit::Remove(inst) => {
            removed.insert(inst.id);
        }
        Edit::Add(inst) => {
            added.insert(inst.id);
        }
        Edit::Batch(edits) => {
            for e in edits {
                collect(e, removed, added);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use litor_model::{Orientation, Pos, StepId};

    use super::*;
    use crate::Catalog;

    fn row(n: i32) -> (Workspace, Catalog, Vec<PartInstanceId>) {
        let catalog = Catalog::new();
        let brick = catalog.find("3001").unwrap();
        let mut w = Workspace::new();
        let ids = (0..n)
            .map(|x| {
                w.add_part(&catalog, brick, 4, Pos::from_cells(x * 4, 0, 0), Orientation::IDENTITY, StepId::FIRST)
                    .unwrap()
            })
            .collect();
        (w, catalog, ids)
    }

    #[test]
    fn grouping_is_one_undo_and_redo_brings_back_the_same_group() {
        let (mut w, c, ids) = row(3);
        let g = w.group_parts(&ids[..2], None).expect("made");
        assert_eq!(w.model().group(g).unwrap().name, "Group 1");
        assert_eq!(w.history().undo_label(), Some("Group parts"));
        assert!(w.undo(&c));
        assert!(w.model().groups().is_empty());
        assert_eq!(w.model().len(), 3, "undoing a group deletes no part");
        assert!(w.redo(&c));
        assert_eq!(w.model().group(g).map(|g| g.members.clone()), Some(ids[..2].to_vec()));
    }

    #[test]
    fn rename_and_ungroup_undo() {
        let (mut w, c, ids) = row(2);
        let g = w.group_parts(&ids, Some("Hips")).unwrap();
        assert!(w.rename_group(g, "Legs"));
        assert!(!w.rename_group(g, "Legs"), "the same name is no edit");
        assert!(w.ungroup(g));
        assert!(w.model().groups().is_empty());
        w.undo(&c);
        assert_eq!(w.model().group(g).unwrap().name, "Legs");
        w.undo(&c);
        assert_eq!(w.model().group(g).unwrap().name, "Hips");
    }

    #[test]
    fn deleting_a_member_leaves_the_group_and_undo_puts_it_back() {
        let (mut w, c, ids) = row(3);
        let g = w.group_parts(&ids[..2], None).unwrap();
        w.remove_parts(&c, &ids[..1]);
        assert_eq!(w.model().group(g).unwrap().members, vec![ids[1]]);
        w.remove_parts(&c, &ids[1..2]);
        assert!(w.model().group(g).is_none(), "the empty group went with its last part");
        w.undo(&c);
        assert_eq!(w.model().group(g).unwrap().members, vec![ids[1]]);
        w.undo(&c);
        assert_eq!(w.model().group(g).unwrap().members, ids[..2].to_vec());
        assert_eq!(w.model().len(), 3);
    }

    #[test]
    fn ungroup_takes_the_outermost_group_a_selection_holds_whole() {
        let (mut w, c, ids) = row(4);
        let left = w.group_parts(&ids[..2], None).unwrap();
        let right = w.group_parts(&ids[2..], None).unwrap();
        let legs = w.group_parts(&ids, None).unwrap();
        assert_eq!(w.groups_of_selection(&ids), vec![legs]);
        assert_eq!(w.groups_of_selection(&ids[..2]), vec![left]);
        assert_eq!(w.groups_of_selection(&ids[1..3]), vec![left, right], "else the groups the parts are in");
        assert_eq!(w.ungroup_many(&[left, right]), 2);
        assert_eq!(w.model().groups().len(), 1);
        w.undo(&c);
        assert_eq!(w.model().groups().len(), 3, "one undo for both");
    }

    #[test]
    fn members_join_and_leave_through_the_history() {
        let (mut w, c, ids) = row(3);
        let g = w.group_parts(&ids[..1], None).unwrap();
        assert_eq!(w.add_to_group(g, &ids[1..]), 2);
        assert_eq!(w.remove_from_groups(&ids[..1]), 1);
        assert_eq!(w.model().group_parts(g), ids[1..].to_vec());
        w.undo(&c);
        w.undo(&c);
        assert_eq!(w.model().group_parts(g), ids[..1].to_vec());
    }
}
