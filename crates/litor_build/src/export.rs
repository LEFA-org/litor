//! Sending a model out as an LDraw file — the inverse of [`crate::import`].
//!
//! [`litor_io::write`] writes LDraw text from the reader's own shape; this
//! turns a [`Model`] into that shape. Each part goes back to LDraw space with
//! its own origin put back where the library has it, its colour code as it
//! is, its step as an index into the build order and its assembly as an
//! index into a list that starts with the model itself.
//!
//! Placeholders — parts no library here had, kept as markers where they stood
//! — go out under the numbers they came in with, so the tool that does have
//! them can draw them. A marker knows its place but not its turn, so it is
//! written upright, and in the last step, since it has no step of its own.
//!
//! What the model carries ([`crate::carry`]) goes out with it through
//! [`to_exchange_carrying`]: the textures on its parts, moved with them,
//! and the part files and images it brought, for the writer to put after
//! the model so the file opens anywhere.

use std::collections::HashMap;

use litor_io::ldr::{Imported, ImportedPart, ImportedSubmodel, TexturePart};
use litor_model::{Model, SubmodelId, Transform};
use litor_parts::Catalog;

use crate::import::MissingPart;
use crate::project::Carried;

/// The model in the reader's shape, ready for [`litor_io::to_ldr`].
///
/// `placeholders` are written after the parts; pass none to leave them out.
pub fn to_exchange(model: &Model, catalog: &Catalog, placeholders: &[MissingPart], name: &str) -> Imported {
    exchange(model, catalog, placeholders, name).0
}

/// The same, with what the model carries: each texture whose parts are all
/// still here, moved with them (see [`crate::carry`]); the part files the
/// parts, the placeholders and those textures reach; and the images they
/// name.
pub fn to_exchange_carrying(
    model: &Model,
    catalog: &Catalog,
    placeholders: &[MissingPart],
    name: &str,
    carried: &Carried,
) -> Imported {
    let (mut out, ids) = exchange(model, catalog, placeholders, name);
    let at: HashMap<u64, usize> = ids.iter().enumerate().filter_map(|(i, id)| id.map(|id| (id, i))).collect();
    let placed = crate::carry::placed_textures(&carried.textures, |id| at.get(&id).map(|i| out.parts[*i].transform));
    for (texture, parts) in placed {
        let block = out.textures.len();
        for (id, fallback) in parts {
            out.parts[at[&id]].texture = Some(TexturePart { block, fallback });
        }
        out.textures.push(texture);
    }
    let lines: Vec<&str> = out.textures.iter().flat_map(|t| t.lines.iter().map(String::as_str)).collect();
    let files = crate::carry::reached(&carried.part_files, out.parts.iter().map(|p| p.designation.as_str()), lines);
    let saved: Vec<&crate::carry::SavedTexture> = carried
        .textures
        .iter()
        .filter(|t| t.parts.iter().all(|p| at.contains_key(&p.id)))
        .collect();
    out.images = crate::carry::named_images(&carried.images, saved, files.values())
        .into_iter()
        .map(|(name, bytes)| (name, bytes.to_vec()))
        .collect();
    out.part_files = files.into_iter().collect();
    out
}

/// The model in the reader's shape, and beside each part the id of the
/// instance it is — `None` for a placeholder.
fn exchange(model: &Model, catalog: &Catalog, placeholders: &[MissingPart], name: &str) -> (Imported, Vec<Option<u64>>) {
    // The assemblies depth-first, so a parent always comes before its
    // children and the model itself is index 0.
    let tree = model.submodel_tree();
    let index: HashMap<SubmodelId, usize> = tree.iter().enumerate().map(|(i, (id, _))| (*id, i)).collect();
    let submodels: Vec<ImportedSubmodel> = tree
        .iter()
        .map(|(id, _)| {
            let sub = model.submodel(*id);
            ImportedSubmodel {
                name: if *id == SubmodelId::ROOT {
                    name.to_owned()
                } else {
                    sub.map_or_else(String::new, |s| s.name.clone())
                },
                parent: sub.and_then(|s| s.parent).and_then(|p| index.get(&p).copied()),
            }
        })
        .collect();
    let at = |id: SubmodelId| index.get(&id).copied().unwrap_or(0);

    let steps = model.steps().len().max(1);
    let mut placed: Vec<(usize, u64, ImportedPart)> = model
        .iter()
        .map(|inst| {
            let step = model.part_step_index(inst).unwrap_or(0);
            let part = ImportedPart {
                designation: catalog.designation(inst.part).to_owned(),
                color: inst.color,
                transform: litor_io::write::from_litor(&inst.transform(), catalog.origin_offset(inst.part)),
                step,
                submodel: at(inst.submodel),
                texture: None,
                flexible: None,
            };
            (step, inst.id.0, part)
        })
        .collect();
    // Build order, then the order the parts were placed in: the same model
    // always writes the same file.
    placed.sort_by_key(|(step, id, _)| (*step, *id));
    let mut ids: Vec<Option<u64>> = placed.iter().map(|(_, id, _)| Some(*id)).collect();
    let mut parts: Vec<ImportedPart> = placed.into_iter().map(|(_, _, p)| p).collect();

    for marker in placeholders {
        // Turned the way the file placed it. No origin offset: there is no
        // geometry, so the marker stands at the part's own origin, which is
        // exactly what the file gave.
        let mut place = Transform::translation_of(marker.at);
        place.cols[0] = marker.rotation[0];
        place.cols[1] = marker.rotation[1];
        place.cols[2] = marker.rotation[2];
        parts.push(ImportedPart {
            designation: marker.designation.clone(),
            color: marker.color,
            transform: litor_io::write::from_litor(&place, [0.0; 3]),
            step: steps - 1,
            submodel: at(marker.submodel),
            texture: None,
            flexible: None,
        });
        ids.push(None);
    }

    let mut imported = Imported {
        name: name.to_owned(),
        source: String::new(),
        parts,
        steps,
        submodels,
        skipped: Vec::new(),
        unknown_colors: Vec::new(),
        part_files: Vec::new(),
        textured: Default::default(),
        textures: Vec::new(),
        images: Vec::new(),
        flexibles: Vec::new(),
        flex_notes: Vec::new(),
    };
    let at: HashMap<u64, usize> = ids.iter().enumerate().filter_map(|(i, id)| id.map(|id| (id, i))).collect();
    crate::flex::into_exchange(model, &mut imported, &at);
    (imported, ids)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Workspace;
    use litor_io::{Assemblies, WriteOptions, from_ldr, to_ldr};

    fn catalog() -> Option<&'static Catalog> {
        let c = Catalog::shared();
        if !c.has_ldraw() {
            litor_parts::skip::no_library();
            return None;
        }
        Some(c)
    }

    /// Three assemblies deep, five steps, a tilted part and a turned one.
    const BUILD: &str = "\
0 FILE main.ldr
1 4 0 -24 0 1 0 0 0 1 0 0 0 1 3001.dat
0 STEP
1 15 0 -48 0 0 0 1 0 1 0 -1 0 0 3001.dat
1 16 0 0 0 1 0 0 0 1 0 0 0 1 wing.ldr
0 STEP
0 STEP
1 2 60 -80 0 1 0 0 0 0.92388 -0.38268 0 0.38268 0.92388 3023.dat
0 STEP
0 FILE wing.ldr
1 14 40 -56 0 1 0 0 0 1 0 0 0 1 3023.dat
1 16 0 0 0 1 0 0 0 1 0 0 0 1 tip.ldr
0 FILE tip.ldr
1 1 40 -64 20 1 0 0 0 1 0 0 0 1 3024.dat";

    fn import(text: &str, catalog: &Catalog) -> (Workspace, crate::import::Report) {
        let mut w = Workspace::new();
        let report = crate::import::into_workspace(&mut w, catalog, &from_ldr(text));
        (w, report)
    }

    /// Each part as something two models can be compared by: its number,
    /// colour, step, the path of assembly names down to it, and where it is.
    fn fingerprint(model: &Model, catalog: &Catalog) -> Vec<(String, u16, usize, Vec<String>, [i64; 12])> {
        let path = |mut id: SubmodelId| {
            let mut names = Vec::new();
            while id != SubmodelId::ROOT {
                let Some(s) = model.submodel(id) else { break };
                names.push(s.name.clone());
                id = s.parent.unwrap_or(SubmodelId::ROOT);
            }
            names
        };
        let mut out: Vec<_> = model
            .iter()
            .map(|inst| {
                let t = inst.transform();
                let mut cells = [0i64; 12];
                for (i, v) in t.cols.iter().flatten().enumerate() {
                    cells[i] = (v * 1_000.0).round() as i64;
                }
                (
                    catalog.designation(inst.part).to_owned(),
                    inst.color,
                    model.part_step_index(inst).unwrap_or(0),
                    path(inst.submodel),
                    cells,
                )
            })
            .collect();
        out.sort();
        out
    }

    fn round_trip(assemblies: Assemblies) {
        let Some(catalog) = catalog() else { return };
        let (first, report) = import(BUILD, catalog);
        assert!(report.unknown_parts.is_empty(), "{report:?}");
        let options = WriteOptions { name: "Round trip".into(), assemblies, steps: true };
        let text = to_ldr(&to_exchange(first.model(), catalog, &[], "Round trip"), &options);
        let (second, again) = import(&text, catalog);
        assert!(again.skipped.is_empty(), "{:?}", again.skipped);
        assert_eq!(again.lifted_ldu, 0.0, "already on the plate, so nothing moves");
        assert_eq!(first.model().len(), second.model().len());
        assert_eq!(first.model().steps().len(), second.model().steps().len(), "{text}");

        let mut a = fingerprint(first.model(), catalog);
        let mut b = fingerprint(second.model(), catalog);
        if assemblies == Assemblies::Flatten {
            for p in a.iter_mut().chain(b.iter_mut()) {
                p.3.clear();
            }
            a.sort();
            b.sort();
        }
        assert_eq!(a, b, "{text}");
    }

    #[test]
    fn an_exported_ldr_imports_as_the_same_parts_and_steps() {
        round_trip(Assemblies::Flatten);
    }

    #[test]
    fn an_exported_mpd_imports_as_the_same_parts_steps_and_assemblies() {
        round_trip(Assemblies::Keep);
    }

    #[test]
    fn an_exported_studio_file_imports_as_the_same_parts_steps_and_assemblies() {
        let Some(catalog) = catalog() else { return };
        let (first, _) = import(BUILD, catalog);
        let options = litor_io::IoOptions { name: "Round trip".into(), ..Default::default() };
        let bytes = litor_io::to_io(&to_exchange(first.model(), catalog, &[], "Round trip"), &options).expect("writes");
        let back = litor_io::from_io(&bytes).expect("reads");
        assert_eq!(back.source, "model.ldr");
        assert!(back.skipped.is_empty(), "{:?}", back.skipped);
        let mut second = Workspace::new();
        let again = crate::import::into_workspace(&mut second, catalog, &back);
        assert!(again.unknown_parts.is_empty(), "{again:?}");
        assert_eq!(again.lifted_ldu, 0.0);
        assert_eq!(first.model().steps().len(), second.model().steps().len());
        assert_eq!(fingerprint(first.model(), catalog), fingerprint(second.model(), catalog));
    }

    #[test]
    fn a_placeholder_goes_out_under_its_own_number_and_comes_back_a_placeholder() {
        let Some(catalog) = catalog() else { return };
        let text = "1 4 0 -24 0 1 0 0 0 1 0 0 0 1 3001.dat\n1 7 100 -24 0 1 0 0 0 1 0 0 0 1 99999zz.dat";
        let (first, report) = import(text, catalog);
        assert_eq!(report.missing_at.len(), 1);

        let exchange = to_exchange(first.model(), catalog, &report.missing_at, "m");
        let out = to_ldr(&exchange, &WriteOptions::default());
        assert!(out.contains(" 99999zz.dat"), "{out}");
        let (_, again) = import(&out, catalog);
        assert_eq!(again.missing_at.len(), 1);
        assert_eq!(again.missing_at[0].designation, "99999zz");
        assert_eq!(again.missing_at[0].color, 7);
        assert!((again.missing_at[0].at - report.missing_at[0].at).length() < 1e-3);

        // And left out, it is gone.
        let left = to_ldr(&to_exchange(first.model(), catalog, &[], "m"), &WriteOptions::default());
        assert!(!left.contains("99999zz"));
    }

    #[test]
    fn a_placeholder_keeps_its_turn_through_an_export() {
        // Tilted about X and turned about Y: a marker that kept only its
        // place wrote the part back upright, which is the part on wrong.
        let Some(catalog) = catalog() else { return };
        let text = "1 4 0 -24 0 1 0 0 0 1 0 0 0 1 3001.dat\n1 7 100 -24 0 0 0.92388 0.38268 0 0.38268 -0.92388 1 0 0 99999zz.dat";
        let (first, report) = import(text, catalog);
        let turned = report.missing_at[0].rotation;
        assert_ne!(turned, crate::import::UNTURNED);

        let out = to_ldr(&to_exchange(first.model(), catalog, &report.missing_at, "m"), &WriteOptions::default());
        let line = out.lines().find(|l| l.ends_with("99999zz.dat")).expect("written");
        let numbers: Vec<f32> = line.split_whitespace().skip(5).take(9).map(|n| n.parse().unwrap()).collect();
        let want = [0.0, 0.92388, 0.38268, 0.0, 0.38268, -0.92388, 1.0, 0.0, 0.0];
        for (got, want) in numbers.iter().zip(want) {
            assert!((got - want).abs() < 1e-4, "{line}");
        }
        let (_, again) = import(&out, catalog);
        assert_eq!(again.missing_at[0].rotation, turned);
    }
}
