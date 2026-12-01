//! Copy and paste: what a copy of some parts carries, and where it lands.
//!
//! **What a copy carries.**
//!
//! * The parts: which part, its colour, where it is and how it is turned.
//!   Each one pasted is a new part with a **new id**, handed out by the model
//!   as any new part's is; nothing pasted ever takes an id the model has used.
//! * The groups held wholly by the copied parts — a group every one of whose
//!   parts was copied — as new groups with new ids around the new parts,
//!   nested as they were. A group only some of whose parts were copied is
//!   not carried: half a group is not the group.
//! * The flexible parts held wholly by the copied parts, around the new
//!   segments, so a pasted hose is one hose. Not the lines it was read
//!   from: the copy was never in that file, and goes out as its parts.
//!
//! **What it does not carry**, and why.
//!
//! * The step and the submodel. A copy lands in the step being built (or the
//!   last, as Preferences says) and in the submodel in focus: a roof copied
//!   out of step 2 and pasted while working on step 14 belongs to step 14.
//! * Hidden, locked and linked. A pasted part is shown, editable, and in no
//!   linked definition: pasting something you cannot see or cannot move is a
//!   trap, and a linked slot belongs to the instance it came from.
//! * The builder's connection decisions (rejected candidates, locked
//!   connections) and the rig's corrections (cuts, welds, bonds, joint
//!   settings). Those are verdicts about two particular parts, kept beside
//!   the model with their own undo; carrying them would make a paste two
//!   undo steps, and they would name parts that did not exist when the
//!   verdict was given. The copy's connections are read off its geometry, as
//!   any new part's are, and the originals keep every decision they had.
//!
//! Nothing outside the copy is touched: no id the model already has is
//! changed or reused, so no reference to an existing part — a pose, a
//! shot, a decision — can come to mean something else.

use std::collections::{HashMap, HashSet};

use litor_model::{Group, GroupId, Model, PartInstance, PartInstanceId, Placement, StepId, SubmodelId};
use litor_parts::Catalog;

use crate::{BuildError, Edit, Workspace};

/// What Copy took: the parts as they were, and the groups they hold whole.
/// Ids in here are the originals', used only to tie the groups to the parts.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Clip {
    pub parts: Vec<PartInstance>,
    /// Members and parents by the originals' ids; a parent that was not
    /// copied is dropped, so the group lands at the top.
    pub groups: Vec<Group>,
    /// The flexible parts every segment of which was copied, by the
    /// originals' ids.
    pub flexibles: Vec<litor_model::Flexible>,
}

impl Clip {
    /// Take a copy of these parts, in the order given. Ids the model does
    /// not have are skipped.
    pub fn capture(model: &Model, ids: impl IntoIterator<Item = PartInstanceId>) -> Self {
        let mut seen = HashSet::new();
        let parts: Vec<PartInstance> =
            ids.into_iter().filter(|id| seen.insert(*id)).filter_map(|id| model.get(id).cloned()).collect();
        let set: HashSet<PartInstanceId> = parts.iter().map(|p| p.id).collect();
        let whole: HashSet<GroupId> = model
            .groups()
            .iter()
            .map(|g| g.id)
            .filter(|g| {
                let held = model.group_parts(*g);
                !held.is_empty() && held.iter().all(|p| set.contains(p))
            })
            .collect();
        let groups = model
            .groups()
            .iter()
            .filter(|g| whole.contains(&g.id))
            .map(|g| Group { parent: g.parent.filter(|p| whole.contains(p)), ..g.clone() })
            .collect();
        let flexibles = model
            .live_flexibles()
            .filter(|f| {
                let live = model.flexible_members(f.id);
                !live.is_empty() && live.iter().all(|m| set.contains(m))
            })
            .cloned()
            .collect();
        Self { parts, groups, flexibles }
    }

    pub fn is_empty(&self) -> bool {
        self.parts.is_empty()
    }

    pub fn len(&self) -> usize {
        self.parts.len()
    }

    /// The copy as LDraw text, for the system clipboard: one line per part,
    /// in one step. Another LDraw tool can paste it; Litor pastes from its
    /// own copy, which carries the groups this text cannot.
    pub fn ldraw_text(&self, catalog: &Catalog) -> String {
        let mut model = Model::new();
        for part in &self.parts {
            model.insert(PartInstance { step: StepId::FIRST, submodel: SubmodelId::ROOT, ..part.clone() });
        }
        let exchange = crate::export::to_exchange(&model, catalog, &[], "Copied parts");
        let options = litor_io::WriteOptions { name: "Copied parts".into(), assemblies: litor_io::Assemblies::Flatten, steps: false };
        litor_io::to_ldr(&exchange, &options)
    }
}

/// Where a paste lands: moved by `offset` LDU, in this step and submodel.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Landing {
    pub offset: glam::Vec3,
    pub step: StepId,
    pub submodel: SubmodelId,
}

impl Workspace {
    /// Put a copy of `clip` into the model, as one undo step. Returns the new
    /// parts' ids, in the clip's order. Refused whole, like any placement,
    /// when a copy would land in another part.
    pub fn paste(&mut self, catalog: &Catalog, clip: &Clip, at: Landing) -> Result<Vec<PartInstanceId>, BuildError> {
        self.paste_with(catalog, clip, at.step, at.submodel, |placement| match *placement {
            // A whole-LDU offset keeps a part on the grid; a part off it
            // keeps its own transform, moved.
            Placement::Grid { pos, orient } if at.offset == at.offset.round() => Placement::Grid {
                pos: pos + litor_model::Pos::new(at.offset.x as i32, at.offset.y as i32, at.offset.z as i32),
                orient,
            },
            other => Placement::from_transform(other.transform().translated(at.offset)),
        })
    }

    /// Where a copy of `clip` goes put where the pointer is: the move — a
    /// turn and a shift, whole — that seats one of its parts as that part
    /// alone would be seated there, by [`Workspace::resolve_snap_turning`]
    /// held as it was copied; or, with nothing there to take it, the one
    /// that puts it on the surface the pointer is on, as grid placement
    /// would. `None` when the pointer is on nothing at all.
    ///
    /// Which part: of the first few, the one that seats the most joints —
    /// a beam with a pin in it is pasted by the pin into the hole pointed
    /// at, or by the beam over the pin, whichever the pointer is on.
    pub fn paste_here_move(&self, catalog: &Catalog, clip: &Clip, ray: &crate::pick::Ray, may_turn: bool) -> Option<litor_model::Transform> {
        /// How many of the copy's parts are asked: each is a whole snap.
        const ANCHORS: usize = 6;
        let seated = clip
            .parts
            .iter()
            .take(ANCHORS)
            .filter_map(|p| {
                let held = p.grid().map_or(litor_model::Orientation::IDENTITY, |(_, o)| o);
                let snap = self.resolve_snap_turning(catalog, ray, p.part, held, may_turn, 0)?;
                Some((p, snap))
            })
            // The first of the best, so the same copy lands the same way.
            .fold(None, |best: Option<(&PartInstance, crate::SnapPlacement)>, (p, snap)| match best {
                Some((_, b)) if (b.valid, b.joints) >= (snap.valid, snap.joints) => best,
                _ => Some((p, snap)),
            });
        let (anchor, to) = match seated {
            Some((p, snap)) => (p, snap.exact.transform()),
            None => {
                let p = clip.parts.first()?;
                let held = p.grid().map_or(litor_model::Orientation::IDENTITY, |(_, o)| o);
                let on = self.resolve_placement(catalog, ray, p.part, held)?;
                (p, litor_model::Transform::from_grid(on.pos, held))
            }
        };
        Some(to.then(&anchor.transform().inverse()))
    }

    /// Put a copy of `clip` where the pointer is, seated as
    /// [`Workspace::paste_here_move`] says, as one undo step. `None` when
    /// the pointer is on nothing; refused whole, as any paste is, when a
    /// copy would land in another part.
    pub fn paste_here(
        &mut self,
        catalog: &Catalog,
        clip: &Clip,
        ray: &crate::pick::Ray,
        may_turn: bool,
        step: StepId,
        submodel: SubmodelId,
    ) -> Option<Result<Vec<PartInstanceId>, BuildError>> {
        let by = self.paste_here_move(catalog, clip, ray, may_turn)?;
        Some(self.paste_with(catalog, clip, step, submodel, |placement| Placement::from_transform(by.then(&placement.transform()))))
    }

    fn paste_with(
        &mut self,
        catalog: &Catalog,
        clip: &Clip,
        step: StepId,
        submodel: SubmodelId,
        mut moved: impl FnMut(&Placement) -> Placement,
    ) -> Result<Vec<PartInstanceId>, BuildError> {
        let at = (step, submodel);
        let mut probe = self.occ.clone();
        let mut made = Vec::with_capacity(clip.parts.len());
        let mut renamed: HashMap<PartInstanceId, PartInstanceId> = HashMap::new();
        let mut edits = Vec::with_capacity(clip.parts.len() + 1);
        // Which copied hose each part is a segment of, and the copies made
        // so far of each: a hose's segments lie in each other.
        let hose_of: HashMap<PartInstanceId, usize> = clip
            .flexibles
            .iter()
            .enumerate()
            .flat_map(|(n, f)| f.members.iter().map(move |m| (*m, n)))
            .collect();
        let mut made_of: HashMap<PartInstanceId, usize> = HashMap::new();
        // What each original is in already, of the others copied: a pin in
        // its beam, an axle through its bush. The copies are in each other
        // the same way, and that is the copy, not a collision — the copy of
        // a beam with a pin in it was refused for the pin.
        let copied: HashSet<PartInstanceId> = clip.parts.iter().map(|p| p.id).collect();
        let already: HashMap<PartInstanceId, Vec<PartInstanceId>> = clip
            .parts
            .iter()
            .map(|p| {
                let inside = self.occ.blockers(p, catalog.size(p.part).extent());
                (p.id, inside.into_iter().filter(|b| *b != p.id && copied.contains(b)).collect())
            })
            .collect();
        let mut original_of: HashMap<PartInstanceId, PartInstanceId> = HashMap::new();
        for part in &clip.parts {
            let placement = moved(&part.placement);
            let inst = PartInstance {
                id: self.model.allocate_id(),
                placement,
                step: at.0,
                submodel: at.1,
                hidden: false,
                slot: None,
                ..part.clone()
            };
            let extent = catalog.size(inst.part).extent();
            let mut blockers = probe.blockers(&inst, extent);
            if let Some(hose) = hose_of.get(&part.id) {
                blockers.retain(|b| made_of.get(b) != Some(hose));
                made_of.insert(inst.id, *hose);
            }
            let inside = &already[&part.id];
            blockers.retain(|b| !original_of.get(b).is_some_and(|o| inside.contains(o)));
            // And what it lands joined to in the model, as a placement is.
            if !blockers.is_empty() {
                let joined = self.joined_at(catalog, &inst);
                blockers.retain(|b| original_of.contains_key(b) || (!joined.contains(b) && !self.threaded(catalog, &inst, &joined, *b)));
                // And what its body does not run into; a copy made so far
                // is not in the model yet, and is its box.
                self.spare_untouched(catalog, &inst, &[], &mut blockers);
            }
            original_of.insert(inst.id, part.id);
            if !blockers.is_empty() && !self.allow_overlap {
                return Err(BuildError::Collision(blockers));
            }
            probe.insert(&inst, extent);
            renamed.insert(part.id, inst.id);
            made.push(inst.id);
            edits.push(Edit::Add(inst));
        }

        // The groups, around the new parts, under new ids.
        if !clip.groups.is_empty() {
            let mut next = self.model.next_group_id().0;
            let ids: HashMap<GroupId, GroupId> = clip
                .groups
                .iter()
                .map(|g| {
                    let id = GroupId(next);
                    next += 1;
                    (g.id, id)
                })
                .collect();
            let from = self.model.groups().to_vec();
            let mut to = from.clone();
            to.extend(clip.groups.iter().map(|g| Group {
                id: ids[&g.id],
                name: g.name.clone(),
                submodel: at.1,
                parent: g.parent.and_then(|p| ids.get(&p).copied()),
                members: g.members.iter().filter_map(|p| renamed.get(p).copied()).collect(),
            }));
            edits.push(Edit::SetGroups { from, to });
        }
        if let Some(e) = Edit::of(edits) {
            self.commit(catalog, e);
        }
        // Not in the history: undone, the copy's segments go, and a hose with
        // none of its segments in the model is no hose anyone sees.
        for flex in &clip.flexibles {
            self.model.add_flexible(crate::flex::copied(flex, &renamed));
        }
        Ok(made)
    }
}

#[cfg(test)]
mod tests {
    use litor_model::{Orientation, Pos};

    use super::*;

    fn landing(offset: glam::Vec3) -> Landing {
        Landing { offset, step: StepId::FIRST, submodel: SubmodelId::ROOT }
    }

    /// Four bricks in a row, the first three grouped "Wall" with the first
    /// two nested as "Gate", and the fourth on its own.
    fn wall() -> (Workspace, Catalog, Vec<PartInstanceId>) {
        let catalog = Catalog::new();
        let brick = catalog.find("3001").expect("procedural brick");
        let mut ws = Workspace::new();
        let ids: Vec<PartInstanceId> = (0..4)
            .map(|i| {
                ws.add_part(&catalog, brick, 4, Pos::new(i * 80, 0, 0), Orientation::IDENTITY, StepId::FIRST)
                    .expect("room")
            })
            .collect();
        ws.group_parts(&ids[..2], Some("Gate")).expect("grouped");
        ws.group_parts(&ids[..3], Some("Wall")).expect("grouped");
        (ws, catalog, ids)
    }

    #[test]
    fn a_paste_is_new_parts_with_new_ids_as_one_undo_step() {
        let (mut ws, catalog, ids) = wall();
        let before: Vec<PartInstance> = ws.model().iter().cloned().collect();
        let clip = Clip::capture(ws.model(), ids.iter().copied());
        let depth = ws.history().depth();

        let made = ws.paste(&catalog, &clip, landing(glam::Vec3::new(0.0, 0.0, 200.0))).expect("room");
        assert_eq!(made.len(), 4);
        assert!(made.iter().all(|id| !ids.contains(id)), "no id the model had");
        let distinct: HashSet<_> = made.iter().collect();
        assert_eq!(distinct.len(), 4, "and none twice");
        assert_eq!(ws.history().depth(), depth + 1, "one step, groups and all");
        for inst in &before {
            assert_eq!(ws.model().get(inst.id), Some(inst), "the originals are untouched");
        }
        let copy = ws.model().get(made[0]).expect("there");
        assert_eq!(copy.grid().map(|(p, _)| p), Some(Pos::new(0, 0, 200)));

        assert!(ws.undo(&catalog));
        assert!(made.iter().all(|id| ws.model().get(*id).is_none()));
        assert_eq!(ws.model().groups().len(), 2, "the copied groups go with the undo");
        assert!(ws.redo(&catalog));
        assert!(made.iter().all(|id| ws.model().get(*id).is_some()), "redo brings the same ids back");
    }

    #[test]
    fn groups_held_whole_are_carried_nested_and_half_groups_are_not() {
        let (mut ws, catalog, ids) = wall();
        // All four: Wall and Gate are held whole.
        let clip = Clip::capture(ws.model(), ids.iter().copied());
        assert_eq!(clip.groups.len(), 2);
        let made = ws.paste(&catalog, &clip, landing(glam::Vec3::new(0.0, 0.0, 200.0))).expect("room");
        let model = ws.model();
        let gate = model.group_of(made[0]).expect("the copy is in a group");
        let wall = model.group(gate).and_then(|g| g.parent).expect("nested as it was");
        assert_eq!(model.group(gate).map(|g| g.name.as_str()), Some("Gate"));
        assert_eq!(model.group(wall).map(|g| g.name.as_str()), Some("Wall"));
        assert_eq!(model.group_parts(wall).len(), 3);
        assert!(model.group_of(made[3]).is_none(), "the loose one stays loose");
        assert_ne!(model.group_of(ids[0]), Some(gate), "the original's group is its own");

        // Two of Wall's three: Gate is whole, Wall is not, and Gate lands at
        // the top rather than inside a group that was not copied.
        let half = Clip::capture(ws.model(), [ids[1], ids[0]]);
        assert_eq!(half.groups.len(), 1);
        assert_eq!(half.groups[0].parent, None);
        let made = ws.paste(&catalog, &half, landing(glam::Vec3::new(0.0, 0.0, 400.0))).expect("room");
        let g = ws.model().group_of(made[0]).expect("in the copied Gate");
        assert_eq!(ws.model().group(g).and_then(|g| g.parent), None);
    }

    #[test]
    fn a_paste_lands_in_the_step_and_submodel_given_shown_and_unlocked() {
        let (mut ws, catalog, ids) = wall();
        let wing = ws.add_submodel("Wing", None);
        let later = ws.add_step("Step 2");
        ws.set_hidden(&ids[..1], true);
        ws.set_parts_locked(&ids[..1], true);
        let clip = Clip::capture(ws.model(), ids[..1].iter().copied());
        let at = Landing { offset: glam::Vec3::new(0.0, 0.0, 200.0), step: later, submodel: wing };
        let made = ws.paste(&catalog, &clip, at).expect("room");
        let copy = ws.model().get(made[0]).expect("there");
        assert_eq!((copy.step, copy.submodel, copy.hidden, copy.slot), (later, wing, false, None));
        assert!(!ws.model().is_locked(made[0]));
    }

    #[test]
    fn a_copy_reads_as_ldraw_text_one_line_a_part() {
        let (ws, catalog, ids) = wall();
        let clip = Clip::capture(ws.model(), ids[..2].iter().copied());
        let text = clip.ldraw_text(&catalog);
        let lines: Vec<&str> = text.lines().filter(|l| l.starts_with("1 ")).collect();
        assert_eq!(lines.len(), 2, "{text}");
        assert!(lines.iter().all(|l| l.ends_with("3001.dat")), "{text}");
        assert!(!text.is_empty(), "never empty: it is what makes Ctrl+V fire");
    }

    #[test]
    fn a_paste_onto_other_parts_is_refused_whole() {
        let (mut ws, catalog, ids) = wall();
        let clip = Clip::capture(ws.model(), ids.iter().copied());
        let depth = ws.history().depth();
        let n = ws.model().len();
        assert!(matches!(ws.paste(&catalog, &clip, landing(glam::Vec3::ZERO)), Err(BuildError::Collision(_))));
        assert_eq!((ws.model().len(), ws.history().depth()), (n, depth), "nothing half pasted");
    }

    #[test]
    fn a_part_off_the_grid_keeps_its_transform_moved() {
        let catalog = Catalog::new();
        let brick = catalog.find("3001").expect("procedural brick");
        let mut ws = Workspace::new();
        let id = ws.add_part(&catalog, brick, 4, Pos::new(0, 0, 0), Orientation::IDENTITY, StepId::FIRST).expect("room");
        let turned = crate::pivot::turned_about(
            ws.model().get(id).expect("there").placement,
            glam::Vec3::ZERO,
            glam::Vec3::Y,
            15f32.to_radians(),
        );
        ws.transform_many(&catalog, &[(id, turned)]).expect("turns");
        let clip = Clip::capture(ws.model(), [id]);
        let made = ws.paste(&catalog, &clip, landing(glam::Vec3::new(0.0, 0.0, 300.0))).expect("room");
        let (a, b) = (ws.model().get(id).expect("there").transform(), ws.model().get(made[0]).expect("there").transform());
        assert!(b.approx_eq(&a.translated(glam::Vec3::new(0.0, 0.0, 300.0)), 1e-3));
    }
}
