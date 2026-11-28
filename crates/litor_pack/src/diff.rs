//! What changed between two versions of a package, instance by instance.
//!
//! The ids are the whole method: an instance present in both is the same
//! part, and what can differ about it is where it is, what colour, or — rarely,
//! when Litor replaced a part in place — what it is. That last one matters to
//! LEFA more than the others: a comment pinned to a part that has become a
//! different part is a comment about something no longer there.

use std::collections::HashMap;

use crate::format::{PartsFile, RevisionFile, StableId};

/// A placement within this far of where it was has not moved: a re-export
/// can round the last digit of a float, and that is not a change anybody made.
const MOVED_MM: f32 = 0.01;
const MOVED_ROT: f32 = 1e-4;

fn designation(file: &PartsFile, i: usize) -> Option<&str> {
    file.parts
        .get(file.instances[i].part as usize)
        .map(|p| p.designation.as_str())
}

pub fn diff(
    previous: &PartsFile,
    current: &PartsFile,
    parent_hash: Option<String>,
) -> RevisionFile {
    let index = |file: &PartsFile| -> HashMap<StableId, usize> {
        file.instances
            .iter()
            .enumerate()
            .map(|(i, inst)| (inst.id.clone(), i))
            .collect()
    };
    let (before, after) = (index(previous), index(current));

    let mut out = RevisionFile {
        parent_hash,
        ..RevisionFile::default()
    };
    for (i, inst) in current.instances.iter().enumerate() {
        let Some(&j) = before.get(&inst.id) else {
            out.added.push(inst.id.clone());
            continue;
        };
        let old = &previous.instances[j];
        if designation(previous, j) != designation(current, i) {
            out.replaced.push(inst.id.clone());
            continue;
        }
        if moved(&old.transform, &inst.transform) {
            out.moved.push(inst.id.clone());
        }
        if old.color != inst.color {
            out.recolored.push(inst.id.clone());
        }
    }
    out.removed = previous
        .instances
        .iter()
        .filter(|i| !after.contains_key(&i.id))
        .map(|i| i.id.clone())
        .collect();
    for list in [
        &mut out.added,
        &mut out.removed,
        &mut out.moved,
        &mut out.recolored,
        &mut out.replaced,
    ] {
        list.sort_by_key(|id| id.0.parse::<u64>().unwrap_or(u64::MAX));
    }
    out
}

fn moved(a: &[f32; 16], b: &[f32; 16]) -> bool {
    (0..12).any(|k| (a[k] - b[k]).abs() > MOVED_ROT)
        || (12..15).any(|k| (a[k] - b[k]).abs() > MOVED_MM)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::format::{Instance, PartDef};

    const I: [f32; 16] = [
        1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.,
    ];

    fn inst(id: u64, part: u32, color: u16, x: f32) -> Instance {
        let mut transform = I;
        transform[12] = x;
        Instance {
            id: id.into(),
            part,
            color,
            transform,
            step: None,
            submodel: None,
        }
    }

    fn file(instances: Vec<Instance>) -> PartsFile {
        let def = |d: &str| PartDef {
            designation: d.into(),
            name: d.into(),
            category: String::new(),
            weight_g: None,
        };
        PartsFile {
            parts: vec![def("3001"), def("3003")],
            instances,
            ..PartsFile::default()
        }
    }

    #[test]
    fn each_kind_of_change_lands_in_its_own_list() {
        let before = file(vec![
            inst(1, 0, 4, 0.0),
            inst(2, 0, 4, 0.0),
            inst(3, 0, 4, 0.0),
            inst(4, 0, 4, 0.0),
            inst(5, 0, 4, 0.0),
        ]);
        let after = file(vec![
            inst(1, 0, 4, 0.0),  // unchanged
            inst(2, 0, 4, 8.0),  // moved
            inst(3, 0, 15, 0.0), // recoloured
            inst(4, 1, 4, 0.0),  // replaced by another part
            inst(6, 0, 4, 0.0),  // new; 5 is gone
        ]);
        let d = diff(&before, &after, Some("abc".into()));
        let ids = |v: &[StableId]| v.iter().map(|i| i.0.clone()).collect::<Vec<_>>();
        assert_eq!(ids(&d.moved), ["2"]);
        assert_eq!(ids(&d.recolored), ["3"]);
        assert_eq!(ids(&d.replaced), ["4"]);
        assert_eq!(ids(&d.added), ["6"]);
        assert_eq!(ids(&d.removed), ["5"]);
        assert_eq!(d.parent_hash.as_deref(), Some("abc"));
    }

    #[test]
    fn rounding_noise_is_not_a_move() {
        let mut a = inst(1, 0, 4, 10.0);
        let b = inst(1, 0, 4, 10.004);
        a.transform[0] = 1.00001;
        assert!(diff(&file(vec![a]), &file(vec![b]), None).moved.is_empty());
    }
}
