//! "Replace colour…": every part of one colour made another, in one go.
//!
//! Select by colour and then paint did the same in two gestures and two
//! undos, and said nothing of which parts were never made in the new
//! colour. This works out, before anything changes, which parts would
//! change, which of them are locked and stay as they are, and which the
//! colour data says never came in the new colour — a warning, not a
//! refusal: a model is allowed to be built in colours a shop cannot sell.
//! [`Workspace::paint_many`](crate::Workspace::paint_many) then makes it
//! one edit, so one undo.

use litor_model::{Model, PartId, PartInstanceId, SubmodelId};

/// Which parts are looked at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scope {
    Model,
    /// An assembly and everything inside it.
    Submodel(SubmodelId),
    Parts(Vec<PartInstanceId>),
}

/// What replacing one colour with another would do.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Recolour {
    /// The parts that would change, by id.
    pub parts: Vec<PartInstanceId>,
    /// Parts in the colour that are locked, and stay as they are.
    pub locked: usize,
    /// Of `parts`, those known never to have been made in the new colour.
    pub unmade: Vec<PartInstanceId>,
    /// Of `parts`, how many nothing is known about.
    pub unknown: usize,
}

/// Every part in scope painted `from`, to be painted `to`. `made_in` says
/// whether a part was made in a colour, `None` when nobody knows.
pub fn recolour(model: &Model, scope: &Scope, from: u16, to: u16, made_in: impl Fn(PartId, u16) -> Option<bool>) -> Recolour {
    let mut out = Recolour::default();
    if from == to {
        return out;
    }
    let mut in_scope: Vec<&litor_model::PartInstance> = match scope {
        Scope::Model => model.iter().collect(),
        Scope::Submodel(sub) => model.iter().filter(|i| model.submodel_contains(*sub, i.submodel)).collect(),
        Scope::Parts(ids) => ids.iter().filter_map(|id| model.get(*id)).collect(),
    };
    in_scope.sort_by_key(|i| i.id);
    in_scope.dedup_by_key(|i| i.id);
    // A hose any segment of which is in the colour is recoloured whole: its
    // segments are one part, and half of one in each colour is two.
    let matching: Vec<PartInstanceId> = in_scope.iter().filter(|i| i.color == from).map(|i| i.id).collect();
    let mut whole: Vec<&litor_model::PartInstance> =
        model.whole(&matching).into_iter().filter_map(|id| model.get(id)).filter(|i| i.color != to).collect();
    whole.sort_by_key(|i| i.id);
    for inst in whole {
        if model.is_locked(inst.id) {
            out.locked += 1;
            continue;
        }
        out.parts.push(inst.id);
        match made_in(inst.part, to) {
            Some(false) => out.unmade.push(inst.id),
            None => out.unknown += 1,
            Some(true) => {}
        }
    }
    out
}

/// The colours in scope, most used first: what "from" is picked out of.
pub fn colours_in(model: &Model, scope: &Scope) -> Vec<(u16, usize)> {
    let mut counts: std::collections::BTreeMap<u16, usize> = std::collections::BTreeMap::new();
    let mut add = |c: u16| *counts.entry(c).or_default() += 1;
    match scope {
        Scope::Model => model.iter().for_each(|i| add(i.color)),
        Scope::Submodel(sub) => model.iter().filter(|i| model.submodel_contains(*sub, i.submodel)).for_each(|i| add(i.color)),
        Scope::Parts(ids) => ids.iter().filter_map(|id| model.get(*id)).for_each(|i| add(i.color)),
    }
    let mut out: Vec<(u16, usize)> = counts.into_iter().collect();
    out.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Workspace;
    use litor_model::{Orientation, PartInstance, Pos, StepId};

    const BLACK: u16 = 0;
    const RED: u16 = 4;
    const BLUE: u16 = 1;

    fn model() -> (Model, Vec<PartInstanceId>) {
        let mut m = Model::new();
        let mut ids = Vec::new();
        for (i, (part, colour)) in [(1, BLACK), (2, BLACK), (1, RED), (3, BLACK), (1, BLACK)].into_iter().enumerate() {
            let id = m.allocate_id();
            m.insert(PartInstance::on_grid(id, PartId(part), colour, Pos::from_cells(i as i32 * 4, 0, 0), Orientation::IDENTITY, StepId::FIRST));
            ids.push(id);
        }
        (m, ids)
    }

    /// Part 2 never came in red; nobody knows about part 3.
    fn made_in(part: PartId, colour: u16) -> Option<bool> {
        match part.0 {
            2 => Some(colour != RED),
            3 => None,
            _ => Some(true),
        }
    }

    #[test]
    fn every_part_of_the_colour_and_only_those() {
        let (m, ids) = model();
        let r = recolour(&m, &Scope::Model, BLACK, RED, made_in);
        assert_eq!(r.parts, vec![ids[0], ids[1], ids[3], ids[4]]);
        assert_eq!(r.unmade, vec![ids[1]], "warned, not left out");
        assert_eq!(r.unknown, 1);
        assert_eq!(r.locked, 0);
        assert_eq!(recolour(&m, &Scope::Model, BLACK, BLACK, made_in), Recolour::default(), "a colour to itself is nothing");
    }

    #[test]
    fn a_scope_narrows_it() {
        let (mut m, ids) = model();
        let r = recolour(&m, &Scope::Parts(vec![ids[0], ids[2], ids[0]]), BLACK, BLUE, made_in);
        assert_eq!(r.parts, vec![ids[0]], "the selection's black parts, each once");
        let sub = m.add_submodel("Wing", Some(SubmodelId::ROOT));
        m.set_part_submodel(&[ids[3], ids[4]], sub);
        let r = recolour(&m, &Scope::Submodel(sub), BLACK, BLUE, made_in);
        assert_eq!(r.parts, vec![ids[3], ids[4]]);
    }

    #[test]
    fn locked_parts_are_counted_and_left() {
        let (mut m, ids) = model();
        let mut locks = m.locks().clone();
        locks.parts.insert(ids[0]);
        m.set_locks(locks);
        let r = recolour(&m, &Scope::Model, BLACK, RED, made_in);
        assert_eq!(r.locked, 1);
        assert!(!r.parts.contains(&ids[0]));
    }

    #[test]
    fn a_hose_is_recoloured_whole() {
        let (mut m, ids) = model();
        // Its end segment in another colour: still one hose.
        m.add_flexible(litor_model::Flexible {
            id: litor_model::FlexibleId(0),
            name: "Ribbed hose".into(),
            kind: litor_model::FlexKind::Hose,
            color: BLACK,
            members: vec![ids[1], ids[2]],
            holds: Vec::new(),
            controls: Vec::new(),
            locked: Vec::new(),
            length_ldu: 0.0,
            element: None,
            absent: 0,
            source: Vec::new(),
        });
        let r = recolour(&m, &Scope::Parts(vec![ids[1]]), BLACK, BLUE, made_in);
        assert_eq!(r.parts, vec![ids[1], ids[2]]);
    }

    #[test]
    fn it_is_one_undo() {
        let (m, ids) = model();
        let catalog = litor_parts::Catalog::new();
        let mut w = Workspace::new();
        w.load_model(&catalog, m);
        let r = recolour(w.model(), &Scope::Model, BLACK, RED, made_in);
        assert_eq!(w.paint_many(&catalog, &r.parts, RED), 4);
        assert!(w.model().iter().all(|i| i.color == RED));
        assert!(w.undo(&catalog));
        let back: Vec<u16> = ids.iter().map(|id| w.model().get(*id).unwrap().color).collect();
        assert_eq!(back, [BLACK, BLACK, RED, BLACK, BLACK]);
        assert!(!w.history().can_undo());
    }

    #[test]
    fn colours_are_offered_most_used_first() {
        let (m, ids) = model();
        assert_eq!(colours_in(&m, &Scope::Model), vec![(BLACK, 4), (RED, 1)]);
        assert_eq!(colours_in(&m, &Scope::Parts(vec![ids[2]])), vec![(RED, 1)]);
    }
}
