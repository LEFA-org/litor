//! What a model brings that no library has — its own part files, the
//! textures on its parts and their images — through a save, an open and an
//! LDraw export, the way the app does each.
//!
//! The sample is real: Voltron's MPD carries 51 references to parts of its
//! own, and the library on this machine has none of them. Those tests skip
//! themselves without a library. The textured model is small and drawn
//! from the procedural catalog, so it always runs.

use litor_build::project::{self, Carried, Loaded};
use litor_build::{demo, export, import};
use litor_io::{Assemblies, WriteOptions, from_ldr, to_ldr};
use litor_model::{Model, Placement};
use litor_parts::Catalog;

/// Save as the app does: everything the document holds handed back, the
/// part files its catalog gained included.
fn save(model: &Model, catalog: &Catalog, carried: &Carried) -> String {
    let mut carried = carried.clone();
    carried.add_part_files(catalog.carried_files());
    project::to_json_carrying(
        model,
        "Voltron",
        |p| catalog.designation(p).to_owned(),
        &Default::default(),
        &Default::default(),
        None,
        &[],
        &[],
        None,
        &carried,
    )
}

/// The sample as the app loads it, against the plain library, and the
/// catalog its own parts make.
fn sample() -> Option<(&'static Catalog, demo::Sample, Catalog)> {
    let library = Catalog::shared();
    if !library.has_ldraw() || demo::sample_path().is_none() {
        litor_parts::skip::no_library();
        return None;
    }
    let mut sample = demo::sample(library);
    let larger = sample.catalog.take().expect("the sample carries parts the library lacks");
    Some((library, sample, larger))
}

#[test]
fn the_sample_saved_and_opened_again_has_every_part_as_itself() {
    let Some((library, sample, larger)) = sample() else { return };
    let model = sample.workspace.model();
    assert_eq!(model.len(), 2_317);
    assert!(sample.missing.is_empty(), "{:?}", sample.missing.first());
    let json = save(model, &larger, &sample.carried);

    // Opened in a new session, against the library alone.
    let (loaded, grown) = project::from_json_in(&json, library).expect("opens");
    let grown = grown.expect("the project's own parts make a larger catalog");
    assert_eq!(loaded.model.len(), 2_317, "every part, none of them a marker");
    assert!(loaded.carried.parts.is_empty(), "{:?}", loaded.carried.parts.first());
    assert!(loaded.notes.is_empty(), "{:?}", loaded.notes);

    // What it was before the file kept them: the same text without its part
    // files opens with each of the sample's own parts a marker.
    let mut bare: serde_json::Value = serde_json::from_str(&json).unwrap();
    bare.as_object_mut().unwrap().remove("part_files");
    let before = project::from_json_full(&bare.to_string(), |d| library.find(d), |p| library.size(p).extent())
        .expect("opens");
    assert_eq!(before.carried.parts.len(), 51);
    assert_eq!(before.model.len(), 2_317 - 51);

    // And saved again from there, it writes the same file.
    assert_eq!(save(&loaded.model, &grown, &loaded.carried), json);
}

#[test]
fn the_sample_exported_as_an_mpd_brings_its_own_parts_with_it() {
    let Some((library, sample, larger)) = sample() else { return };
    let model = sample.workspace.model();
    let mut carried = sample.carried.clone();
    carried.add_part_files(larger.carried_files());
    let exchange = export::to_exchange_carrying(model, &larger, &[], "Voltron", &carried);
    let options = WriteOptions { name: "Voltron".into(), assemblies: Assemblies::Keep, steps: true };
    let text = to_ldr(&exchange, &options);

    // Read by another session, against the library alone.
    let back = from_ldr(&text);
    assert!(back.skipped.is_empty(), "{:?}", back.skipped.first());
    let (again, _) = import::catalog_for(library, &back).expect("the file's own parts are added");
    let mut workspace = litor_build::Workspace::new();
    let report = import::into_workspace(&mut workspace, &again, &back);
    assert!(report.unknown_parts.is_empty(), "{:?}", report.unknown_parts);
    assert_eq!(report.placed, 2_317);
    let mut files: Vec<String> = back.part_files.iter().map(|(p, _)| litor_build::carry::file_key(p)).collect();
    let mut want: Vec<String> = carried.part_files.keys().map(|p| litor_build::carry::file_key(p)).collect();
    files.sort();
    want.sort();
    assert_eq!(files, want, "every part file, subparts too");
}

#[test]
fn the_sample_sent_to_studio_brings_its_own_parts_in_custom_parts() {
    let Some((library, sample, larger)) = sample() else { return };
    let model = sample.workspace.model();
    let mut carried = sample.carried.clone();
    carried.add_part_files(larger.carried_files());
    let exchange = export::to_exchange_carrying(model, &larger, &[], "Voltron", &carried);
    let options = litor_io::IoOptions { name: "Voltron".into(), ..Default::default() };
    let bytes = litor_io::to_io(&exchange, &options).expect("writes");

    // Read by another session, against the library alone.
    let back = litor_io::from_io(&bytes).expect("reads");
    assert!(back.skipped.is_empty(), "{:?}", back.skipped.first());
    // Every part file came from `CustomParts`, in a library's folders.
    assert_eq!(back.part_files.len(), carried.part_files.len());
    assert!(back.part_files.iter().all(|(p, _)| p.starts_with("parts/") || p.starts_with("p/")), "{:?}", back.part_files);
    let (again, _) = import::catalog_for(library, &back).expect("the file's own parts are added");
    let mut workspace = litor_build::Workspace::new();
    let report = import::into_workspace(&mut workspace, &again, &back);
    assert!(report.unknown_parts.is_empty(), "{:?}", report.unknown_parts);
    assert_eq!(report.placed, 2_317);
    // The same model an `.mpd` export brings back: the steps and assemblies
    // as the LDraw writer keeps them (see `litor_io::write`).
    let mpd = from_ldr(&to_ldr(&exchange, &WriteOptions { name: "Voltron".into(), assemblies: Assemblies::Keep, steps: true }));
    let mut via_mpd = litor_build::Workspace::new();
    import::into_workspace(&mut via_mpd, &again, &mpd);
    assert_eq!(workspace.model().steps().len(), via_mpd.model().steps().len());
    assert_eq!(workspace.model().submodel_tree().len(), model.submodel_tree().len());
    assert_eq!(workspace.model().submodel_tree().len(), via_mpd.model().submodel_tree().len());
    let mut files: Vec<String> = back.part_files.iter().map(|(p, _)| litor_build::carry::file_key(p)).collect();
    let mut want: Vec<String> = carried.part_files.keys().map(|p| litor_build::carry::file_key(p)).collect();
    files.sort();
    want.sort();
    assert_eq!(files, want, "every part file, subparts too");
}

#[test]
fn a_texture_and_its_image_survive_a_studio_file() {
    let catalog = Catalog::new();
    let (_, _, loaded) = imported_saved_and_opened(&catalog);
    let exchange = export::to_exchange_carrying(&loaded.model, &catalog, &[], "textured", &loaded.carried);
    let options = litor_io::IoOptions { name: "textured".into(), ..Default::default() };
    let back = litor_io::from_io(&litor_io::to_io(&exchange, &options).expect("writes")).expect("reads");
    let first = from_ldr(TEXTURED);
    assert!(back.skipped.is_empty(), "{:?}", back.skipped);
    assert_eq!(back.textures, first.textures);
    let mut images = back.images.clone();
    let mut want = first.images.clone();
    images.sort();
    want.sort();
    assert_eq!(images, want, "each image, from CustomParts");
}

/// A brick with a tile on it under a `START` block — the tile's textured
/// self on a `0 !:` line, its plain self after `FALLBACK` — and a brick
/// under `NEXT`, the image they share in a `0 !DATA` section.
const TEXTURED: &str = "\
0 FILE textured.ldr
0 Textured
0 Name: textured.ldr
1 4 0 -24 0 1 0 0 0 1 0 0 0 1 3001.dat
0 !TEXMAP START PLANAR -40 -32 -20 40 -32 -20 -40 -32 20 logo.png
0 !: 1 15 0 -32 0 1 0 0 0 1 0 0 0 1 87079.dat
0 !TEXMAP FALLBACK
1 15 0 -32 0 1 0 0 0 1 0 0 0 1 87079.dat
0 !TEXMAP END
0 !TEXMAP NEXT PLANAR 60 -24 -20 140 -24 -20 60 -24 20 logo.png GLOSSMAP shine.png
1 1 100 -24 0 1 0 0 0 1 0 0 0 1 3001.dat
0 NOFILE
0 !DATA logo.png
0 !: iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==
0 NOFILE
0 !DATA shine.png
0 !: R0xPU1M=
";

/// The model as the app imports it, saves it and opens it again.
fn imported_saved_and_opened(catalog: &Catalog) -> (Model, Carried, Loaded) {
    let imported = from_ldr(TEXTURED);
    let mut workspace = litor_build::Workspace::new();
    let report = import::into_workspace(&mut workspace, catalog, &imported);
    assert!(report.unknown_parts.is_empty(), "{:?}", report.unknown_parts);
    assert_eq!(report.lifted_ldu, 0.0, "it sits on the plate already");
    let carried = import::carried(&imported, &report);
    let json = save(workspace.model(), catalog, &carried);
    let loaded = project::from_json_full(&json, |d| catalog.find(d), |p| catalog.size(p).extent()).expect("opens");
    (workspace.model().clone(), carried, loaded)
}

fn exported(model: &Model, catalog: &Catalog, carried: &Carried) -> String {
    let exchange = export::to_exchange_carrying(model, catalog, &[], "textured", carried);
    to_ldr(&exchange, &WriteOptions { name: "textured".into(), assemblies: Assemblies::Keep, steps: true })
}

#[test]
fn a_texture_and_its_image_survive_a_save_an_open_and_an_export() {
    let catalog = Catalog::new();
    let (model, carried, loaded) = imported_saved_and_opened(&catalog);
    // Litor draws the stand-in: three parts, the tile among them, and
    // nothing for the line only a texturing program reads.
    assert_eq!(loaded.model.len(), 3);
    assert_eq!(loaded.model.iter().filter(|i| catalog.designation(i.part) == "87079").count(), 1);
    assert_eq!(loaded.carried.textures, carried.textures);
    assert_eq!(loaded.carried.images.len(), 2);
    assert!(loaded.notes.is_empty(), "{:?}", loaded.notes);
    let _ = model;

    let text = exported(&loaded.model, &catalog, &loaded.carried);
    let (first, back) = (from_ldr(TEXTURED), from_ldr(&text));
    assert!(back.skipped.is_empty(), "{:?}\n{text}", back.skipped);
    assert_eq!(back.textures, first.textures, "{text}");
    assert_eq!(back.images.len(), 2);
    for (name, bytes) in &first.images {
        assert!(back.images.contains(&(name.clone(), bytes.clone())), "{name}\n{text}");
    }
    // The same parts under the same textures, stand-ins and all.
    let tags = |m: &litor_io::Imported| {
        let mut out: Vec<(String, Option<litor_io::TexturePart>)> =
            m.parts.iter().map(|p| (p.designation.clone(), p.texture)).collect();
        out.sort_by_key(|(d, t)| (d.clone(), t.map(|t| (t.block, t.fallback))));
        out
    };
    assert_eq!(tags(&back), tags(&first), "{text}");
}

#[test]
fn a_textured_part_that_moves_takes_its_texture_along() {
    let catalog = Catalog::new();
    let (_, _, mut loaded) = imported_saved_and_opened(&catalog);
    let tile = loaded.model.iter().find(|i| catalog.designation(i.part) == "87079").map(|i| i.id).unwrap();
    let part = loaded.model.get_mut(tile).unwrap();
    part.placement = Placement::Free(part.transform().translated(glam::Vec3::new(40.0, 8.0, 0.0)));

    let back = from_ldr(&exported(&loaded.model, &catalog, &loaded.carried));
    let block = back.textures.iter().find(|t| !t.next).expect("the block goes out");
    // Up is down in LDraw: eight up in Litor is eight less in y there.
    assert_eq!(block.map.points, [[0.0, -40.0, -20.0], [80.0, -40.0, -20.0], [0.0, -40.0, 20.0]]);
    assert_eq!(block.lines, vec!["1 15 40 -40 0 1 0 0 0 1 0 0 0 1 87079.dat"]);
    // The other one stayed where it was.
    let next = back.textures.iter().find(|t| t.next).unwrap();
    assert_eq!(next.map.points[0], [60.0, -24.0, -20.0]);

    // And with the tile gone, its texture is gone too, while the brick's
    // stays; the image they shared still goes out for it.
    loaded.model.remove(tile);
    let back = from_ldr(&exported(&loaded.model, &catalog, &loaded.carried));
    assert_eq!(back.textures.len(), 1);
    assert!(back.textures[0].next);
    assert!(back.images.iter().any(|(n, _)| n == "logo.png"));
}
