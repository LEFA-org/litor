//! Get parts (LF-18): the model's parts as a Wanted list's lines.
//!
//! Litor sends only the list: the LDraw part number without `.dat`, the
//! LDraw colour code and how many, one line per part and colour. What the
//! builder owns, a quote and the order are all on LEFA.

use std::collections::BTreeMap;

use litor_lefa::WantedLine;
use litor_model::{Model, PartInstance, PartInstanceId, SubmodelId};

/// Which parts go.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Scope {
    #[default]
    All,
    Selected,
    Submodel,
}

/// A part number as LEFA takes it: no `.dat`, no folder, lower case.
pub fn part_number(designation: &str) -> String {
    let name = designation.trim().rsplit(['/', '\\']).next().unwrap_or("");
    let lower = name.to_ascii_lowercase();
    lower.strip_suffix(".dat").unwrap_or(&lower).to_owned()
}

/// One line per part and colour, summed, in part-number order.
pub fn lines<'a>(parts: impl IntoIterator<Item = (&'a str, u16)>) -> Vec<WantedLine> {
    let mut tally: BTreeMap<(String, u16), u32> = BTreeMap::new();
    for (designation, color) in parts {
        let part = part_number(designation);
        if part.is_empty() {
            continue;
        }
        *tally.entry((part, color)).or_default() += 1;
    }
    tally.into_iter().map(|((part, color), qty)| WantedLine { part, color, qty }).collect()
}

/// The parts of `model` a scope takes: all of them, the selection, or the
/// parts in `submodel` and the assemblies inside it. `None` when the scope
/// has nothing to take (no selection, no submodel).
pub fn scoped<'m>(
    model: &'m Model,
    scope: Scope,
    selection: &[PartInstanceId],
    submodel: Option<SubmodelId>,
) -> Option<Vec<&'m PartInstance>> {
    let parts: Vec<&PartInstance> = match scope {
        Scope::All => model.iter().collect(),
        Scope::Selected => selection.iter().filter_map(|id| model.get(*id)).collect(),
        Scope::Submodel => {
            let sub = submodel?;
            model.iter().filter(|p| model.submodel_contains(sub, p.submodel)).collect()
        }
    };
    (!parts.is_empty()).then_some(parts)
}

/// The two big numbers: parts, and unique part × colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Tally {
    pub parts: usize,
    pub variants: usize,
}

impl Tally {
    pub fn of(lines: &[WantedLine]) -> Self {
        Self { parts: lines.iter().map(|l| l.qty as usize).sum(), variants: lines.len() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_are_summed_per_part_and_colour_without_dat() {
        let parts = [("3001", 4), ("3001.dat", 4), ("3001", 1), ("parts/3023.DAT", 4), ("s\\3024.dat", 0), ("", 0)];
        let l = lines(parts);
        assert_eq!(
            l,
            vec![
                WantedLine { part: "3001".into(), color: 1, qty: 1 },
                WantedLine { part: "3001".into(), color: 4, qty: 2 },
                WantedLine { part: "3023".into(), color: 4, qty: 1 },
                WantedLine { part: "3024".into(), color: 0, qty: 1 },
            ]
        );
        assert_eq!(Tally::of(&l), Tally { parts: 5, variants: 4 });
        assert_eq!(part_number("3626cpr0001.dat"), "3626cpr0001");
    }

    #[test]
    fn each_scope_takes_its_parts() {
        use litor_model::{Orientation, PartId, Pos, StepId};
        let mut model = Model::default();
        let wing = model.add_submodel("Wing", None);
        let tip = model.add_submodel("Tip", Some(wing));
        let mut ids = Vec::new();
        for (i, sub) in [SubmodelId::ROOT, wing, tip, SubmodelId::ROOT].into_iter().enumerate() {
            let id = PartInstanceId(i as u64 + 1);
            let mut p = PartInstance::on_grid(id, PartId(0), 4, Pos::new(i as i32 * 40, 0, 0), Orientation::IDENTITY, StepId::FIRST);
            p.submodel = sub;
            model.insert(p);
            ids.push(id);
        }
        let count = |scope, sel: &[PartInstanceId], sub| scoped(&model, scope, sel, sub).map(|v| v.len());
        assert_eq!(count(Scope::All, &[], None), Some(4));
        assert_eq!(count(Scope::Selected, &[ids[0], ids[2]], None), Some(2));
        assert_eq!(count(Scope::Selected, &[], None), None, "nothing selected");
        assert_eq!(count(Scope::Submodel, &[], Some(wing)), Some(2), "the wing and its tip");
        assert_eq!(count(Scope::Submodel, &[], None), None);
    }
}
