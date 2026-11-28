//! Linked submodels: one definition, several instances, edits made to all.
//!
//! See [`litor_model::Link`] for the representation. Everything here is in
//! terms of [`Edit`]s, so a propagated change is part of the one gesture that
//! caused it: one undo takes back the edit and every copy of it.
//!
//! What propagates, from a part in a linked instance to its counterpart — the
//! part in the same slot — in every other instance of the group:
//!
//! * moving or turning it, in the definition's own frame;
//! * painting it;
//! * removing it;
//! * replacing it (a remove and an add under the same id);
//! * adding a part to the instance, which adds one to every instance.
//!
//! What does not: moving **every** part of an instance together. That is
//! moving the instance — its frame changes, and the others stay where they are
//! (PRD §11, "per-instance transform").

use std::collections::{HashMap, HashSet};

use litor_model::{Link, LinkId, PartInstance, PartInstanceId, Placement, SubmodelId, Transform};

use crate::{BuildError, Catalog, Edit, Workspace};

/// How far apart, in LDU, two parts' moves may be and still count as one
/// instance moving rigidly.
const RIGID: f32 = 0.05;

impl Workspace {
    /// Apply an edit and record it, carrying it to every linked instance it
    /// touches first.
    pub(crate) fn commit(&mut self, catalog: &Catalog, edit: Edit) {
        let edit = self.with_links(edit, false);
        let edit = self.with_groups(edit);
        self.apply(catalog, edit.clone());
        self.history.record(edit);
    }

    /// `edit`, and the same change made to every other instance of each
    /// linked submodel it touches.
    ///
    /// `applied`: the edit's own changes are already in the model — a gizmo
    /// drag that previewed its way there — and only the history is being
    /// written. The copies were made by those previews too; what is wanted is
    /// the record of them.
    pub(crate) fn with_links(&mut self, edit: Edit, applied: bool) -> Edit {
        let mut flat = Vec::new();
        flatten(edit.clone(), &mut flat);
        if !flat.iter().any(|e| self.touches_link(e)) {
            return edit;
        }

        // Which part sits in which slot of which instance.
        let mut by_slot: HashMap<(SubmodelId, u32), PartInstanceId> = HashMap::new();
        let mut members: HashMap<SubmodelId, Vec<PartInstanceId>> = HashMap::new();
        for inst in self.model.iter() {
            if let Some(owner) = self.model.governing_instance(inst.submodel) {
                members.entry(owner).or_default().push(inst.id);
                if let Some(slot) = inst.slot {
                    by_slot.insert((owner, slot), inst.id);
                }
            }
        }

        // Whole instances moved together are instances moved, not edits.
        let mut moved_instances: HashSet<SubmodelId> = HashSet::new();
        let mut out: Vec<Edit> = Vec::new();
        let transforms: HashMap<PartInstanceId, (Placement, Placement)> = flat
            .iter()
            .filter_map(|e| match e {
                Edit::Transform { id, from, to } => Some((*id, (*from, *to))),
                _ => None,
            })
            .collect();
        for (owner, ids) in &members {
            if ids.is_empty() || !ids.iter().all(|id| transforms.contains_key(id)) {
                continue;
            }
            let (from, to) = transforms[&ids[0]];
            let delta = to.transform().then(&from.transform().inverse());
            let rigid = ids.iter().all(|id| {
                let (f, t) = transforms[id];
                delta.then(&f.transform()).approx_eq(&t.transform(), RIGID)
            });
            let Some(link) = self.model.submodel(*owner).and_then(|s| s.link) else { continue };
            if !rigid {
                continue;
            }
            moved_instances.insert(*owner);
            let (was, now) = if applied {
                (Link { frame: delta.inverse().then(&link.frame), ..link }, link)
            } else {
                (link, Link { frame: delta.then(&link.frame), ..link })
            };
            out.push(Edit::SetLink { submodel: *owner, from: Some(was), to: Some(now) });
        }

        let frame_of = |ws: &Self, sub: SubmodelId| -> Transform {
            ws.model.submodel(sub).and_then(|s| s.link).map_or(Transform::IDENTITY, |l| l.frame)
        };
        // `p`, carried from instance `a` to instance `b`.
        let carry = |ws: &Self, a: SubmodelId, b: SubmodelId, p: Placement| -> Placement {
            let local = frame_of(ws, a).inverse().then(&p.transform());
            Placement::from_transform(frame_of(ws, b).then(&local))
        };

        let mut removed: HashSet<PartInstanceId> = HashSet::new();
        let mut next_slot: HashMap<LinkId, u32> = HashMap::new();
        for edit in flat {
            match &edit {
                Edit::Transform { id, from, to } => {
                    out.push(edit.clone());
                    for (owner, other, q) in self.counterparts(*id, &by_slot) {
                        if moved_instances.contains(&owner) {
                            continue;
                        }
                        out.push(Edit::Transform {
                            id: q,
                            from: carry(self, owner, other, *from),
                            to: carry(self, owner, other, *to),
                        });
                    }
                }
                Edit::Paint { id, to, .. } => {
                    out.push(edit.clone());
                    for (_, _, q) in self.counterparts(*id, &by_slot) {
                        if let Some(qi) = self.model.get(q) {
                            out.push(Edit::Paint { id: q, from: qi.color, to: *to });
                        }
                    }
                }
                Edit::Remove(inst) => {
                    out.push(edit.clone());
                    for (_, _, q) in self.counterparts(inst.id, &by_slot) {
                        if let Some(qi) = self.model.get(q) {
                            removed.insert(q);
                            out.push(Edit::Remove(qi.clone()));
                        }
                    }
                }
                Edit::Add(inst) => {
                    let Some(owner) = self.model.governing_instance(inst.submodel) else {
                        out.push(edit.clone());
                        continue;
                    };
                    let Some(link) = self.model.submodel(owner).and_then(|s| s.link) else {
                        out.push(edit.clone());
                        continue;
                    };
                    let slot = match inst.slot {
                        Some(slot) => slot,
                        None => {
                            let next = next_slot.entry(link.group).or_insert_with(|| self.free_slot(link.group));
                            *next += 1;
                            *next - 1
                        }
                    };
                    out.push(Edit::Add(PartInstance { slot: Some(slot), ..inst.clone() }));
                    for other in self.model.link_members(link.group) {
                        if other == owner {
                            continue;
                        }
                        // A part swapped under its own id keeps its
                        // counterpart's id too; anything else is new.
                        let id = match by_slot.get(&(other, slot)) {
                            Some(q) if removed.contains(q) => *q,
                            Some(_) => continue,
                            None => self.model.allocate_id(),
                        };
                        let (step, hidden) =
                            self.model.get(id).map_or((inst.step, inst.hidden), |q| (q.step, q.hidden));
                        out.push(Edit::Add(PartInstance {
                            id,
                            slot: Some(slot),
                            submodel: self.matching_submodel(owner, other, inst.submodel),
                            placement: carry(self, owner, other, inst.placement),
                            step,
                            hidden,
                            ..inst.clone()
                        }));
                    }
                }
                _ => out.push(edit),
            }
        }
        Edit::of(out).unwrap_or(Edit::Batch(Vec::new()))
    }

    fn touches_link(&self, edit: &Edit) -> bool {
        let linked = |id: PartInstanceId| {
            self.model.get(id).is_some_and(|i| self.model.governing_instance(i.submodel).is_some())
        };
        match edit {
            Edit::Transform { id, .. } | Edit::Paint { id, .. } => linked(*id),
            Edit::Remove(inst) => linked(inst.id),
            Edit::Add(inst) => self.model.governing_instance(inst.submodel).is_some(),
            _ => false,
        }
    }

    /// The parts in the same slot as `id` in every other instance of its
    /// group: (its instance, their instance, their part).
    fn counterparts(
        &self,
        id: PartInstanceId,
        by_slot: &HashMap<(SubmodelId, u32), PartInstanceId>,
    ) -> Vec<(SubmodelId, SubmodelId, PartInstanceId)> {
        let Some(inst) = self.model.get(id) else { return Vec::new() };
        let Some(slot) = inst.slot else { return Vec::new() };
        let Some(owner) = self.model.governing_instance(inst.submodel) else { return Vec::new() };
        let Some(link) = self.model.submodel(owner).and_then(|s| s.link) else { return Vec::new() };
        self.model
            .link_members(link.group)
            .into_iter()
            .filter(|other| *other != owner)
            .filter_map(|other| by_slot.get(&(other, slot)).map(|q| (owner, other, *q)))
            .collect()
    }

    /// The first slot no part of the group uses.
    fn free_slot(&self, group: LinkId) -> u32 {
        let members: HashSet<SubmodelId> = self.model.link_members(group).into_iter().collect();
        self.model
            .iter()
            .filter(|i| self.model.governing_instance(i.submodel).is_some_and(|g| members.contains(&g)))
            .filter_map(|i| i.slot)
            .max()
            .map_or(0, |s| s + 1)
    }

    /// The assembly in instance `b` that plays the part `sub` plays in
    /// instance `a` — `b` itself, or one inside it with the same names on
    /// the way down.
    fn matching_submodel(&self, a: SubmodelId, b: SubmodelId, sub: SubmodelId) -> SubmodelId {
        let mut path = Vec::new();
        let mut current = sub;
        for _ in 0..64 {
            if current == a {
                break;
            }
            let Some(s) = self.model.submodel(current) else { return b };
            path.push(s.name.clone());
            match s.parent {
                Some(p) => current = p,
                None => return b,
            }
        }
        let mut at = b;
        for name in path.iter().rev() {
            match self.model.children_of(at).find(|c| &c.name == name) {
                Some(c) => at = c.id,
                None => return at,
            }
        }
        at
    }

    /// Make another linked instance of an assembly, `offset` LDU away.
    ///
    /// The first time, the assembly becomes the group's first instance: it
    /// gets a link and its parts get slots. The copy is a new assembly with
    /// the same assemblies inside it, and the same parts in the same slots.
    pub fn duplicate_linked(
        &mut self,
        catalog: &Catalog,
        source: SubmodelId,
        offset: glam::Vec3,
    ) -> Result<SubmodelId, BuildError> {
        let Some(sub) = self.model.submodel(source).cloned() else {
            return Err(BuildError::NoSubmodel);
        };
        if source == SubmodelId::ROOT {
            return Err(BuildError::NoSubmodel);
        }
        let mut edits = Vec::new();
        let link = match sub.link {
            Some(link) => link,
            None => {
                let link = Link { group: self.model.next_link_id(), frame: Transform::IDENTITY };
                edits.push(Edit::SetLink { submodel: source, from: None, to: Some(link) });
                link
            }
        };
        let tree = self.model.submodel_subtree(source);
        let inside: HashSet<SubmodelId> = tree.iter().copied().collect();
        // Slots for every part the source governs that does not have one.
        let mut slots: HashMap<PartInstanceId, u32> = HashMap::new();
        let mut next = self.free_slot(link.group);
        for inst in self.model.iter().filter(|i| inside.contains(&i.submodel)) {
            // Parts of a linked instance nested inside this one keep their
            // own slots, in their own group.
            let governed_here = self
                .model
                .governing_instance(inst.submodel)
                .is_none_or(|g| g == source || !inside.contains(&g));
            let slot = match inst.slot {
                Some(slot) => slot,
                None if governed_here => {
                    edits.push(Edit::SetSlot { id: inst.id, from: None, to: Some(next) });
                    next += 1;
                    next - 1
                }
                None => continue,
            };
            slots.insert(inst.id, slot);
        }

        // The assemblies, parents first.
        let shift = Transform::translation_of(offset);
        let mut mapped: HashMap<SubmodelId, SubmodelId> = HashMap::new();
        for old in &tree {
            let Some(s) = self.model.submodel(*old).cloned() else { continue };
            let id = self.model.allocate_submodel_id();
            mapped.insert(*old, id);
            let parent = if *old == source { s.parent } else { s.parent.and_then(|p| mapped.get(&p).copied()) };
            let link = if *old == source {
                Some(Link { frame: shift.then(&link.frame), ..link })
            } else {
                s.link.map(|l| Link { frame: shift.then(&l.frame), ..l })
            };
            let name = if *old == source { format!("{} (linked)", s.name) } else { s.name.clone() };
            edits.push(Edit::AddSubmodel(litor_model::Submodel { id, name, parent, link }));
        }

        // The parts, each to the same slot of the new instance.
        let mut probe = self.occ.clone();
        let sources: Vec<PartInstance> =
            self.model.iter().filter(|i| inside.contains(&i.submodel)).cloned().collect();
        for inst in sources {
            let placement = Placement::from_transform(shift.then(&inst.transform()));
            let copy = PartInstance {
                id: self.model.allocate_id(),
                placement,
                submodel: mapped[&inst.submodel],
                slot: slots.get(&inst.id).copied().or(inst.slot),
                hidden: false,
                ..inst
            };
            let extent = catalog.size(copy.part).extent();
            let blockers = probe.blockers(&copy, extent);
            if !blockers.is_empty() && !self.allow_overlap {
                return Err(BuildError::Collision(blockers));
            }
            probe.insert(&copy, extent);
            edits.push(Edit::Add(copy));
        }
        let made = mapped[&source];
        if let Some(e) = Edit::of(edits) {
            // Straight in: this is the gesture that makes the link, and
            // carrying its own additions to the source would copy them back.
            self.apply(catalog, e.clone());
            self.history.record(e);
        }
        Ok(made)
    }

    /// Let an instance go: it keeps its parts, and stops following the rest
    /// of its group — and they stop following it.
    pub fn release_instance(&mut self, catalog: &Catalog, id: SubmodelId) -> bool {
        let Some(link) = self.model.submodel(id).and_then(|s| s.link) else { return false };
        let mut edits = vec![Edit::SetLink { submodel: id, from: Some(link), to: None }];
        // An instance left alone in its group is not linked to anything.
        let rest: Vec<SubmodelId> =
            self.model.link_members(link.group).into_iter().filter(|m| *m != id).collect();
        if let [last] = rest[..]
            && let Some(l) = self.model.submodel(last).and_then(|s| s.link)
        {
            edits.push(Edit::SetLink { submodel: last, from: Some(l), to: None });
        }
        let e = Edit::Batch(edits);
        self.apply(catalog, e.clone());
        self.history.record(e);
        true
    }
}

fn flatten(edit: Edit, out: &mut Vec<Edit>) {
    match edit {
        Edit::Batch(edits) => {
            for e in edits {
                flatten(e, out);
            }
        }
        e => out.push(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use litor_model::{Orientation, Pos, StepId};

    fn setup() -> (Catalog, Workspace, SubmodelId, Vec<PartInstanceId>) {
        let catalog = Catalog::new();
        let mut ws = Workspace::new();
        let brick = catalog.find("3001").expect("procedural brick");
        let arm = ws.add_submodel("arm", None);
        ws.set_building_into(Some(arm));
        let a = ws.add_part(&catalog, brick, 4, Pos::new(0, 0, 0), Orientation::IDENTITY, StepId::FIRST).unwrap();
        let b = ws.add_part(&catalog, brick, 4, Pos::new(0, 24, 0), Orientation::IDENTITY, StepId::FIRST).unwrap();
        ws.set_building_into(None);
        (catalog, ws, arm, vec![a, b])
    }

    fn counterpart(ws: &Workspace, of: PartInstanceId, instance: SubmodelId) -> PartInstance {
        let slot = ws.model().get(of).unwrap().slot.expect("slotted");
        ws.model()
            .iter()
            .find(|i| i.slot == Some(slot) && ws.model().governing_instance(i.submodel) == Some(instance))
            .cloned()
            .expect("counterpart")
    }

    #[test]
    fn a_linked_duplicate_has_the_same_parts_one_offset_away() {
        let (catalog, mut ws, arm, parts) = setup();
        let copy = ws.duplicate_linked(&catalog, arm, glam::Vec3::new(200.0, 0.0, 0.0)).unwrap();
        assert_eq!(ws.model().len(), 4);
        let twin = counterpart(&ws, parts[1], copy);
        assert_eq!(twin.grid().unwrap().0, Pos::new(200, 24, 0));
        assert_eq!(ws.model().link_members(ws.model().submodel(arm).unwrap().link.unwrap().group).len(), 2);
    }

    #[test]
    fn an_edit_to_one_instance_is_made_to_the_other_and_undone_with_it() {
        let (catalog, mut ws, arm, parts) = setup();
        let copy = ws.duplicate_linked(&catalog, arm, glam::Vec3::new(200.0, 0.0, 0.0)).unwrap();
        ws.paint_part(&catalog, parts[0], 1).unwrap();
        ws.move_part(&catalog, parts[1], Pos::new(20, 0, 0)).unwrap();
        assert_eq!(counterpart(&ws, parts[0], copy).color, 1, "painted there too");
        assert_eq!(counterpart(&ws, parts[1], copy).grid().unwrap().0, Pos::new(220, 24, 0), "moved there too");
        assert!(ws.undo(&catalog));
        assert_eq!(counterpart(&ws, parts[1], copy).grid().unwrap().0, Pos::new(200, 24, 0), "one undo, both back");
    }

    #[test]
    fn adding_and_removing_reach_every_instance() {
        let (catalog, mut ws, arm, parts) = setup();
        let copy = ws.duplicate_linked(&catalog, arm, glam::Vec3::new(200.0, 0.0, 0.0)).unwrap();
        let brick = catalog.find("3001").unwrap();
        ws.set_building_into(Some(arm));
        let added = ws.add_part(&catalog, brick, 4, Pos::new(0, 48, 0), Orientation::IDENTITY, StepId::FIRST).unwrap();
        ws.set_building_into(None);
        assert_eq!(ws.model().len(), 6);
        assert_eq!(counterpart(&ws, added, copy).grid().unwrap().0, Pos::new(200, 48, 0));
        ws.remove_part(&catalog, parts[0]).unwrap();
        assert_eq!(ws.model().len(), 4);
    }

    #[test]
    fn moving_a_whole_instance_moves_only_that_instance() {
        let (catalog, mut ws, arm, parts) = setup();
        let copy = ws.duplicate_linked(&catalog, arm, glam::Vec3::new(200.0, 0.0, 0.0)).unwrap();
        let moves: Vec<_> = parts
            .iter()
            .map(|id| {
                let (pos, orient) = ws.model().get(*id).unwrap().grid().unwrap();
                (*id, Placement::Grid { pos: pos + Pos::new(0, 0, -100), orient })
            })
            .collect();
        ws.transform_many(&catalog, &moves).unwrap();
        assert_eq!(counterpart(&ws, parts[0], copy).grid().unwrap().0, Pos::new(200, 0, 0), "the copy stays");
        // And the link still holds, from the new place.
        ws.paint_part(&catalog, parts[0], 2).unwrap();
        assert_eq!(counterpart(&ws, parts[0], copy).color, 2);
        ws.move_part(&catalog, parts[1], Pos::new(20, 0, 0)).unwrap();
        assert_eq!(counterpart(&ws, parts[1], copy).grid().unwrap().0, Pos::new(220, 24, 0));
    }

    #[test]
    fn a_released_instance_stops_following() {
        let (catalog, mut ws, arm, parts) = setup();
        let copy = ws.duplicate_linked(&catalog, arm, glam::Vec3::new(200.0, 0.0, 0.0)).unwrap();
        let twin = counterpart(&ws, parts[0], copy).id;
        assert!(ws.release_instance(&catalog, copy));
        ws.paint_part(&catalog, parts[0], 1).unwrap();
        assert_eq!(ws.model().get(twin).unwrap().color, 4);
        assert!(ws.model().submodel(arm).unwrap().link.is_none(), "alone, the source is no longer linked");
    }

    #[test]
    fn a_replace_keeps_ids_in_every_instance() {
        let (catalog, mut ws, arm, parts) = setup();
        let copy = ws.duplicate_linked(&catalog, arm, glam::Vec3::new(200.0, 0.0, 0.0)).unwrap();
        let twin = counterpart(&ws, parts[0], copy).id;
        let plate = catalog.find("3020").unwrap_or(catalog.find("3001").unwrap());
        let mut swapped = ws.model().get(parts[0]).unwrap().clone();
        swapped.part = plate;
        ws.replace_parts(&catalog, &[swapped]).unwrap();
        assert_eq!(ws.model().get(twin).map(|i| i.part), Some(plate));
        assert_eq!(ws.model().len(), 4);
    }
}
