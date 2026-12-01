//! Flexible parts through an import and an export: what the reader found
//! ([`litor_io::ImportedFlexible`]) bound to the parts placed, and the model's
//! [`Flexible`]s handed back to the writer as the lines they were read from.
//!
//! See [`litor_model::flexible`] for what a flexible part is here, and
//! [`litor_io::flex`] for what one looks like in a file.

use std::collections::HashMap;

use litor_io::{FlexLine, FlexNote, FlexPart, Imported, ImportedFlexible};
use litor_model::{Flexible, FlexibleId, Model, PartInstanceId, SourceLine, Transform};

/// The flexible parts an import read, put in the model around the parts it
/// placed: `placed[i]` is the id `imported.parts[i]` was given, `None` when
/// the catalog had no such part. Returns what to tell the builder: a hose
/// no segment of which any library here has is kept, not drawn, and said.
///
/// A segment the catalog lacks is no marker: it is one of the hose's own
/// lines, written back with it, and counted in [`Flexible::absent`].
pub fn from_import(model: &mut Model, imported: &Imported, placed: &[Option<PartInstanceId>]) -> Vec<FlexNote> {
    let mut pieces: Vec<HashMap<usize, (usize, bool)>> = vec![HashMap::new(); imported.flexibles.len()];
    for (index, part) in imported.parts.iter().enumerate() {
        if let Some(FlexPart { block, line, member }) = part.flexible
            && let Some(slot) = pieces.get_mut(block)
        {
            slot.insert(line, (index, member));
        }
    }
    let mut notes = Vec::new();
    for (flex, pieces) in imported.flexibles.iter().zip(pieces) {
        let mut out = Flexible {
            id: FlexibleId(0),
            name: flex.name.clone(),
            kind: flex.kind,
            color: flex.color,
            members: Vec::new(),
            holds: Vec::new(),
            controls: Vec::new(),
            locked: Vec::new(),
            length_ldu: 0.0,
            element: flex.element.clone(),
            absent: 0,
            source: Vec::with_capacity(flex.lines.len()),
        };
        for (at, line) in flex.lines.iter().enumerate() {
            match line {
                FlexLine::Text(text) => out.source.push(SourceLine::Text(text.clone())),
                FlexLine::Part(text) => match pieces.get(&at) {
                    Some((index, member)) => match placed.get(*index).copied().flatten() {
                        Some(id) => {
                            out.source.push(SourceLine::Part { id, line: text.clone() });
                            if *member { out.members.push(id) } else { out.holds.push(id) }
                        }
                        None => {
                            out.source.push(SourceLine::Text(text.clone()));
                            out.absent += u32::from(*member);
                        }
                    },
                    None => out.source.push(SourceLine::Text(text.clone())),
                },
            }
        }
        let origins: Vec<glam::Vec3> = out.members.iter().filter_map(|m| model.get(*m)).map(|i| i.origin()).collect();
        out.length_ldu = litor_model::flexible::run_length(&origins);
        if let Some(first) = out.members.first().and_then(|m| model.get(*m)) {
            let back = first.transform().inverse();
            out.controls = flex
                .controls
                .iter()
                .map(|c| back.then(&litor_io::ldr::to_litor(*c, [0.0; 3])))
                .collect();
        }
        if out.members.is_empty() && out.absent > 0 {
            notes.push(FlexNote::Absent { name: flex.name.clone(), segments: out.absent as usize });
        }
        model.add_flexible(out);
    }
    notes
}

/// The model's flexible parts, for the writer: each as the lines it was read
/// from, the parts in `out` that are pieces of it tagged so. `at` is where
/// each part id stands in `out.parts`.
///
/// Written as a block only while every segment it was read with is still in
/// the model; a hose a segment has gone from goes out as the parts left,
/// and a copy — which has no lines of its own — as its parts.
pub fn into_exchange(model: &Model, out: &mut Imported, at: &HashMap<u64, usize>) {
    for flex in model.flexibles() {
        if flex.source.is_empty() || flex.members.iter().any(|m| !at.contains_key(&m.0)) {
            continue;
        }
        let block = out.flexibles.len();
        let mut lines = Vec::with_capacity(flex.source.len());
        for (index, line) in flex.source.iter().enumerate() {
            match line {
                SourceLine::Text(text) => lines.push(FlexLine::Text(text.clone())),
                SourceLine::Part { id, line } => {
                    lines.push(FlexLine::Part(line.clone()));
                    if let Some(part) = at.get(&id.0).and_then(|i| out.parts.get_mut(*i)) {
                        part.flexible = Some(FlexPart { block, line: index, member: flex.members.contains(id) });
                    }
                }
            }
        }
        out.flexibles.push(ImportedFlexible {
            name: flex.name.clone(),
            kind: flex.kind,
            synth: flex.source.iter().any(|l| matches!(l, SourceLine::Text(t) if t.trim_start().starts_with("0 SYNTH"))),
            color: flex.color,
            lines,
            controls: Vec::new(),
            element: flex.element.clone(),
        });
    }
}

/// A copy of a flexible part around new parts: what Paste makes of one
/// copied whole. It has no lines of its own — it was never in a file — and
/// its control points come along, still relative to its first segment.
pub fn copied(flex: &Flexible, renamed: &HashMap<PartInstanceId, PartInstanceId>) -> Flexible {
    Flexible {
        members: flex.members.iter().filter_map(|m| renamed.get(m).copied()).collect(),
        holds: flex.holds.iter().filter_map(|m| renamed.get(m).copied()).collect(),
        absent: 0,
        source: Vec::new(),
        ..flex.clone()
    }
}

/// What a flexible part is called on a parts list: an LSynth type made
/// readable (`TECHNIC_RIBBED_HOSE` is "Technic ribbed hose"), a run's own
/// name, or for a shape known by a file name, what kind of thing it is.
pub fn display_name(flex: &Flexible) -> String {
    let name = flex.name.trim();
    if !name.is_empty() && name.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_' || c == '-') {
        let words = name.replace(['_', '-'], " ").to_lowercase();
        let mut chars = words.chars();
        return chars.next().map(|c| c.to_ascii_uppercase().to_string() + chars.as_str()).unwrap_or_default();
    }
    if litor_io::flex::SEGMENTS.iter().any(|(_, family, _)| *family == name) {
        return name.to_owned();
    }
    flex.kind.label().to_owned()
}

/// Where a flexible part's control points are now, in the world: the seam
/// for editing its shape, which keeps them beside its first segment.
pub fn controls_now(model: &Model, flex: &Flexible) -> Vec<Transform> {
    let Some(first) = flex.members.first().and_then(|m| model.get(*m)) else { return Vec::new() };
    let t = first.transform();
    flex.controls.iter().map(|c| t.then(c)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hose_none_of_whose_segments_is_here_is_kept_and_said() {
        let read = litor_io::from_ldr(include_str!("../../litor_io/tests/fixtures/lsynth_hose.ldr"));
        let mut model = Model::new();
        let placed = vec![None; read.parts.len()];
        let notes = from_import(&mut model, &read, &placed);
        assert_eq!(model.flexibles().len(), 3);
        assert!(model.flexibles().iter().all(|f| f.members.is_empty()));
        assert_eq!(model.flexibles()[0].absent, 10);
        assert_eq!(notes.len(), 3, "{notes:?}");
        assert_eq!(notes[0], FlexNote::Absent { name: "TECHNIC_RIBBED_HOSE".into(), segments: 10 });

        // And all of it goes back out, as it came.
        let mut out = Imported { name: "x".into(), steps: 1, ..Default::default() };
        into_exchange(&model, &mut out, &HashMap::new());
        let text = litor_io::to_ldr(&out, &litor_io::WriteOptions::default());
        for name in ["TECHNIC_RIBBED_HOSE", "RUBBER_BAND", "TECHNIC_PNEUMATIC_HOSE"] {
            assert!(text.contains(&format!("0 SYNTH BEGIN {name}")), "kept with no part to stand by\n{text}");
        }
        assert_eq!(litor_io::from_ldr(&text).flexibles.len(), 3);
    }
}
