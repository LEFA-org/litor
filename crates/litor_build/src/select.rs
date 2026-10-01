//! Advanced selection: grow a selection to everything like it.
//!
//! Pure queries over the model and, where a question is about structure, the
//! rig. Nothing here changes anything; the app decides what a found set is
//! for — replacing the selection, adding to it, hiding it.
//!
//! **Connected means confirmed.** Two bricks that merely touch are not
//! connected, and a stud near a tube is not in it (PRD §3.2, "contact is not
//! connection"). Only the rig's [`LinkVerdict::Rigid`], [`LinkVerdict::Joint`]
//! and [`LinkVerdict::Locked`] relations are followed; a guess
//! ([`LinkVerdict::Inferred`]), a rejection ([`LinkVerdict::Shallow`]) and
//! touching inside an assembly ([`LinkVerdict::Touching`]) are not.

use std::collections::{HashMap, HashSet, VecDeque};

use litor_model::{Model, PartInstanceId};

use crate::rig::{LinkVerdict, Rig, SegmentId};

/// What to grow a selection by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectBy {
    Colour,
    Type,
    TypeAndColour,
    /// Everything reachable through confirmed connections, joints included.
    Connected,
    /// Everything in the same assembly as a seed, and the assemblies inside it.
    Submodel,
    /// Everything placed in the same step as a seed.
    Step,
    Visible,
    Hidden,
    /// The parts that move as one with a seed — its rigid body.
    RigidBody,
    /// A seed's body and everything hanging off it in the rig.
    JointBranch,
    /// Every part in the steps between two step indices, both included.
    StepRange { from: usize, to: usize },
}

impl SelectBy {
    /// Every mode that needs no arguments, in menu order.
    pub const SIMPLE: [Self; 10] = [
        Self::Colour,
        Self::Type,
        Self::TypeAndColour,
        Self::Connected,
        Self::Submodel,
        Self::Step,
        Self::RigidBody,
        Self::JointBranch,
        Self::Visible,
        Self::Hidden,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Colour => "Same colour",
            Self::Type => "Same type",
            Self::TypeAndColour => "Same type + colour",
            Self::Connected => "Connected",
            Self::Submodel => "Same submodel",
            Self::Step => "Same step",
            Self::Visible => "Visible only",
            Self::Hidden => "Hidden only",
            Self::RigidBody => "Same rigid body",
            Self::JointBranch => "Same joint branch",
            Self::StepRange { .. } => "Step range",
        }
    }

    /// Whether the answer depends on what is already selected.
    pub fn needs_seed(self) -> bool {
        !matches!(self, Self::Visible | Self::Hidden | Self::StepRange { .. })
    }

    /// Whether the answer needs the rig.
    pub fn needs_rig(self) -> bool {
        matches!(self, Self::Connected | Self::RigidBody | Self::JointBranch)
    }
}

/// Whether a relation the rig decided on is a confirmed connection.
pub fn is_confirmed(verdict: LinkVerdict) -> bool {
    matches!(verdict, LinkVerdict::Rigid | LinkVerdict::Joint | LinkVerdict::Locked)
}

/// Every part that matches the seeds by `by`, seeds included where they match.
///
/// Sorted by id, so the result is the same whatever order the seeds came in.
/// A mode that needs the rig and is given none finds nothing rather than
/// guessing from boxes.
pub fn select(model: &Model, rig: Option<&Rig>, seeds: &[PartInstanceId], by: SelectBy) -> Vec<PartInstanceId> {
    let seeds: Vec<_> = seeds.iter().filter_map(|id| model.get(*id)).collect();
    let mut found: Vec<PartInstanceId> = match by {
        SelectBy::Colour => {
            let colours: HashSet<u16> = seeds.iter().map(|i| i.color).collect();
            model.iter().filter(|i| colours.contains(&i.color)).map(|i| i.id).collect()
        }
        SelectBy::Type => {
            let types: HashSet<_> = seeds.iter().map(|i| i.part).collect();
            model.iter().filter(|i| types.contains(&i.part)).map(|i| i.id).collect()
        }
        SelectBy::TypeAndColour => {
            let both: HashSet<_> = seeds.iter().map(|i| (i.part, i.color)).collect();
            model.iter().filter(|i| both.contains(&(i.part, i.color))).map(|i| i.id).collect()
        }
        SelectBy::Submodel => {
            let assemblies: HashSet<_> = seeds.iter().map(|i| i.submodel).collect();
            model
                .iter()
                .filter(|i| assemblies.iter().any(|a| model.submodel_contains(*a, i.submodel)))
                .map(|i| i.id)
                .collect()
        }
        SelectBy::Step => {
            let steps: HashSet<_> = seeds.iter().map(|i| i.step).collect();
            model.iter().filter(|i| steps.contains(&i.step)).map(|i| i.id).collect()
        }
        SelectBy::Visible => model.iter().filter(|i| !i.hidden).map(|i| i.id).collect(),
        SelectBy::Hidden => model.iter().filter(|i| i.hidden).map(|i| i.id).collect(),
        SelectBy::StepRange { from, to } => {
            let (lo, hi) = (from.min(to), from.max(to));
            model
                .iter()
                .filter(|i| model.part_step_index(i).is_some_and(|k| (lo..=hi).contains(&k)))
                .map(|i| i.id)
                .collect()
        }
        SelectBy::Connected => match rig {
            Some(rig) => connected(rig, seeds.iter().map(|i| i.id)),
            None => Vec::new(),
        },
        SelectBy::RigidBody => match rig {
            Some(rig) => {
                let bodies: HashSet<SegmentId> = seeds.iter().filter_map(|i| rig.segment_of(i.id)).collect();
                rig.segments
                    .iter()
                    .filter(|s| bodies.contains(&s.id))
                    .flat_map(|s| s.parts.iter().copied())
                    .collect()
            }
            None => Vec::new(),
        },
        SelectBy::JointBranch => match rig {
            Some(rig) => {
                let starts: Vec<SegmentId> = seeds.iter().filter_map(|i| rig.segment_of(i.id)).collect();
                branch(rig, &starts)
            }
            None => Vec::new(),
        },
    };
    // The rig can name a part the model has since lost.
    found.retain(|id| model.get(*id).is_some());
    found.sort_unstable();
    found.dedup();
    found
}

/// Everything reachable from `seeds` through confirmed connections.
fn connected(rig: &Rig, seeds: impl Iterator<Item = PartInstanceId>) -> Vec<PartInstanceId> {
    let mut edges: HashMap<PartInstanceId, Vec<PartInstanceId>> = HashMap::new();
    for link in rig.links.iter().filter(|l| is_confirmed(l.verdict)) {
        edges.entry(link.parts.0).or_default().push(link.parts.1);
        edges.entry(link.parts.1).or_default().push(link.parts.0);
    }
    let mut seen: HashSet<PartInstanceId> = HashSet::new();
    let mut queue: VecDeque<PartInstanceId> = seeds.collect();
    while let Some(id) = queue.pop_front() {
        if !seen.insert(id) {
            continue;
        }
        for next in edges.get(&id).into_iter().flatten() {
            if !seen.contains(next) {
                queue.push_back(*next);
            }
        }
    }
    seen.into_iter().collect()
}

/// The parts of some bodies and of everything hanging off them.
fn branch(rig: &Rig, starts: &[SegmentId]) -> Vec<PartInstanceId> {
    let mut out = Vec::new();
    let mut seen: HashSet<SegmentId> = HashSet::new();
    let mut queue: VecDeque<SegmentId> = starts.iter().copied().collect();
    while let Some(id) = queue.pop_front() {
        if !seen.insert(id) {
            continue;
        }
        if let Some(segment) = rig.segment(id) {
            out.extend(segment.parts.iter().copied());
        }
        for joint in rig.children_of(id) {
            if let Some(j) = rig.joint(*joint) {
                queue.push_back(j.child);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use litor_model::{Orientation, PartId, PartInstance, Pos, StepId, SubmodelId};

    fn add(model: &mut Model, part: u16, color: u16, x: i32) -> PartInstanceId {
        let id = model.allocate_id();
        model.insert(PartInstance::on_grid(
            id,
            PartId(part),
            color,
            Pos::new(x, 0, 0),
            Orientation::IDENTITY,
            StepId::FIRST,
        ));
        id
    }

    #[test]
    fn colour_type_and_both_are_three_different_questions() {
        let mut m = Model::new();
        let a = add(&mut m, 1, 4, 0);
        let b = add(&mut m, 1, 1, 20);
        let c = add(&mut m, 2, 4, 40);
        let d = add(&mut m, 1, 4, 60);
        assert_eq!(select(&m, None, &[a], SelectBy::Colour), vec![a, c, d]);
        assert_eq!(select(&m, None, &[a], SelectBy::Type), vec![a, b, d]);
        assert_eq!(select(&m, None, &[a], SelectBy::TypeAndColour), vec![a, d]);
    }

    #[test]
    fn several_seeds_widen_the_question() {
        let mut m = Model::new();
        let a = add(&mut m, 1, 4, 0);
        let b = add(&mut m, 2, 1, 20);
        let c = add(&mut m, 3, 1, 40);
        assert_eq!(select(&m, None, &[a, b], SelectBy::Colour), vec![a, b, c]);
    }

    #[test]
    fn visible_and_hidden_need_no_seed() {
        let mut m = Model::new();
        let a = add(&mut m, 1, 4, 0);
        let b = add(&mut m, 1, 4, 20);
        m.get_mut(b).unwrap().hidden = true;
        assert_eq!(select(&m, None, &[], SelectBy::Visible), vec![a]);
        assert_eq!(select(&m, None, &[], SelectBy::Hidden), vec![b]);
        assert!(!SelectBy::Hidden.needs_seed());
    }

    #[test]
    fn a_step_and_a_step_range() {
        let mut m = Model::new();
        let second = m.add_step("2");
        let third = m.add_step("3");
        let a = add(&mut m, 1, 4, 0);
        let b = add(&mut m, 1, 4, 20);
        let c = add(&mut m, 1, 4, 40);
        m.set_part_step(b, second);
        m.set_part_step(c, third);
        assert_eq!(select(&m, None, &[b], SelectBy::Step), vec![b]);
        assert_eq!(select(&m, None, &[], SelectBy::StepRange { from: 0, to: 1 }), vec![a, b]);
        // Either order: a range dragged backwards is the same range.
        assert_eq!(select(&m, None, &[], SelectBy::StepRange { from: 2, to: 1 }), vec![b, c]);
    }

    #[test]
    fn a_submodel_includes_the_ones_inside_it() {
        let mut m = Model::new();
        let outer = m.add_submodel("arm", None);
        let inner = m.add_submodel("hand", Some(outer));
        let a = add(&mut m, 1, 4, 0);
        let b = add(&mut m, 1, 4, 20);
        let c = add(&mut m, 1, 4, 40);
        m.set_part_submodel(&[a], outer);
        m.set_part_submodel(&[b], inner);
        assert_eq!(select(&m, None, &[a], SelectBy::Submodel), vec![a, b]);
        assert_eq!(select(&m, None, &[b], SelectBy::Submodel), vec![b]);
        assert_eq!(select(&m, None, &[c], SelectBy::Submodel), vec![a, b, c], "root holds all");
        let _ = SubmodelId::ROOT;
    }

    #[test]
    fn structural_modes_find_nothing_without_a_rig() {
        let mut m = Model::new();
        let a = add(&mut m, 1, 4, 0);
        for by in [SelectBy::Connected, SelectBy::RigidBody, SelectBy::JointBranch] {
            assert!(by.needs_rig());
            assert!(select(&m, None, &[a], by).is_empty(), "{by:?}");
        }
    }

    #[test]
    fn only_confirmed_relations_count_as_connected() {
        assert!(is_confirmed(LinkVerdict::Rigid));
        assert!(is_confirmed(LinkVerdict::Joint));
        assert!(is_confirmed(LinkVerdict::Locked));
        assert!(!is_confirmed(LinkVerdict::Inferred));
        assert!(!is_confirmed(LinkVerdict::Shallow));
        assert!(!is_confirmed(LinkVerdict::Touching));
    }
}
