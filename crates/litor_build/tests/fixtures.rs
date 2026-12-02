//! Real `.litor` files, one per schema that still loads, opened and saved
//! the way the app does it.
//!
//! The round-trip tests in `project.rs` write a file and read it straight
//! back, which proves this build agrees with itself. These files were
//! written once and are kept as they are, so they prove the other thing: a
//! file saved by an older Litor still opens, and saving it again loses
//! nothing it held — ids, steps, assemblies, groups, the rig's corrections,
//! poses, the scene and its shots, the manual — its sub-build frames and
//! parts pages, its grid, turn signs and images too — the weights, the
//! link, the part files, textures and images a model carries, and its
//! flexible parts.
//!
//! They are made from the procedural catalog, so no library is needed:
//! `v17` is the procedural tower with one of everything a project holds
//! (and one part no catalog has, which has to be carried, with its part
//! file), and each older one is the newer without what its version added. `v3-steps` is steps and
//! nothing else, and `v1` is whole cells and a yaw. How is at the bottom of
//! this file; `cargo test -p litor_build --test fixtures -- --ignored`
//! writes them again, which is only ever right when adding a new one.

use std::path::{Path, PathBuf};

use litor_build::project::{self, Loaded};
use litor_parts::Catalog;

fn dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/projects")
}

fn read(name: &str) -> String {
    std::fs::read_to_string(dir().join(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// Open a project as the app does: designations looked up in the catalog.
fn open(catalog: &Catalog, text: &str) -> Loaded {
    project::from_json_full(text, |d| catalog.find(d), |p| catalog.size(p).extent()).expect("opens")
}

/// Save it as the app does: everything it held handed back.
fn save(catalog: &Catalog, loaded: &Loaded) -> String {
    project::to_json_carrying(
        &loaded.model,
        &loaded.name,
        |p| catalog.designation(p).to_owned(),
        &loaded.poses,
        &loaded.edits,
        loaded.scene.clone(),
        &loaded.shots,
        &loaded.instructions,
        loaded.lefa.as_ref(),
        &loaded.carried,
    )
}

/// Everything a document holds, written out field by field in an order
/// that does not depend on how the model stores its parts.
fn document(catalog: &Catalog, loaded: &Loaded) -> String {
    let m = &loaded.model;
    let mut out = format!("name {}\n", loaded.name);
    for step in m.steps() {
        out.push_str(&format!("step {:?} {:?} {:?}\n", step.id, step.name, step.note));
    }
    for sub in m.submodels() {
        out.push_str(&format!("submodel {:?} {:?} {:?}\n", sub.id, sub.name, sub.parent));
    }
    for group in m.groups() {
        out.push_str(&format!("group {group:?}\n"));
    }
    let mut parts: Vec<String> = m
        .iter()
        .map(|i| {
            format!(
                "part {:?} {} {} {:?} {:?} {:?} hidden={} {:?}\n",
                i.id,
                catalog.designation(i.part),
                i.color,
                i.placement,
                i.step,
                i.submodel,
                i.hidden,
                i.slot
            )
        })
        .collect();
    parts.sort();
    out.extend(parts);
    let mut weights: Vec<String> =
        m.weight_overrides().iter().map(|(p, g)| format!("weight {} {g}\n", catalog.designation(*p))).collect();
    weights.sort();
    out.extend(weights);
    for pose in &loaded.poses.poses {
        out.push_str(&format!("pose {pose:?}\n"));
    }
    out.push_str(&format!("rig cuts {:?} welds {:?} bonds {:?}\n", loaded.edits.cuts, loaded.edits.welds, loaded.edits.bonds));
    out.push_str(&format!("rig root {:?} effectors {:?}\n", loaded.edits.root, loaded.edits.effectors));
    let mut tuning: Vec<String> = loaded.edits.tuning.iter().map(|(k, t)| format!("tune {k:?} {t:?}\n")).collect();
    tuning.sort();
    out.extend(tuning);
    out.push_str(&format!("connections {:?}\n", loaded.edits.connections));
    out.push_str(&format!("scene {:?}\nshots {:?}\n", loaded.scene, loaded.shots));
    out.push_str(&format!("manuals {:?}\n", loaded.instructions));
    out.push_str(&format!("lefa {:?}\n", loaded.lefa));
    out.push_str(&format!("carried {:?}\n", loaded.carried.markers()));
    out.push_str(&format!("part files {:?}\n", loaded.carried.part_files));
    out.push_str(&format!("textures {:?}\n", loaded.carried.textures));
    out.push_str(&format!("images {:?}\n", loaded.carried.images));
    out.push_str(&format!("flexibles {:?}\n", m.flexibles()));
    out
}

/// What every fixture has to survive: opened, saved and opened again it is
/// the same document, and saving that writes the same bytes.
fn survives(name: &str) -> (Catalog, Loaded) {
    let catalog = Catalog::new();
    let first = open(&catalog, &read(name));
    let saved = save(&catalog, &first);
    let second = open(&catalog, &saved);
    assert_eq!(document(&catalog, &second), document(&catalog, &first), "{name}: open, save, open");
    assert_eq!(save(&catalog, &second), saved, "{name}: a second save writes what the first did");
    (catalog, first)
}

const FIXTURES: [&str; 10] = [
    "v1.litor",
    "v3-steps.litor",
    "v10.litor",
    "v11.litor",
    "v12.litor",
    "v13.litor",
    "v14.litor",
    "v15.litor",
    "v16.litor",
    "v17.litor",
];

/// Flexible parts came with version 17: every file written before them
/// opens with none, every segment a part of its own, and saves without a
/// word about them.
#[test]
fn every_older_fixture_opens_with_no_flexible_part() {
    for name in FIXTURES.iter().filter(|n| **n != "v17.litor") {
        let catalog = Catalog::new();
        let loaded = open(&catalog, &read(name));
        assert!(loaded.model.flexibles().is_empty(), "{name}");
        assert!(!save(&catalog, &loaded).contains("\"flexibles\""), "{name}");
    }
}

#[test]
fn every_fixture_is_there() {
    for name in FIXTURES {
        assert!(dir().join(name).is_file(), "{name}");
    }
}

/// Locks came without a schema bump: every file written before them opens
/// with nothing locked and saves without a word about locks.
#[test]
fn every_fixture_opens_unlocked_and_saves_without_locks() {
    for name in FIXTURES {
        let catalog = Catalog::new();
        let loaded = open(&catalog, &read(name));
        assert!(loaded.model.locks().is_empty(), "{name}");
        assert!(loaded.model.iter().all(|i| !loaded.model.is_locked(i.id)), "{name}");
        assert!(!save(&catalog, &loaded).contains("\"locks\""), "{name}");
    }
}

#[test]
fn a_version_one_project_opens_where_it_was_built() {
    let (catalog, loaded) = survives("v1.litor");
    let m = &loaded.model;
    assert_eq!(m.len(), 3);
    assert_eq!(m.steps().len(), 1, "before steps, the model is one");
    // Whole cells became LDU, and each corner the part's centre.
    let mut origins: Vec<[i32; 3]> = m
        .iter()
        .map(|i| i.grid().expect("on the grid").0)
        .map(|p| [p.x, p.y, p.z])
        .collect();
    origins.sort();
    // The second brick was one cell up: a plate's height, in version 1's
    // cells. The third was turned a quarter, about its own corner.
    assert_eq!(origins, vec![[-20, 0, 20], [40, 0, 20], [40, 8, 20]]);
    assert!(m.iter().all(|i| catalog.designation(i.part) == "3001"));
}

#[test]
fn a_project_of_steps_alone_keeps_every_step_and_its_parts() {
    let (_, loaded) = survives("v3-steps.litor");
    let m = &loaded.model;
    let names: Vec<&str> = m.steps().iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, vec!["Base", "Walls", "Nothing yet", "Roof"]);
    let per_step: Vec<usize> = m.steps().iter().map(|s| m.parts_in_step(s.id).count()).collect();
    assert_eq!(per_step, vec![2, 2, 0, 1], "an empty step is still a step");
}

#[test]
fn a_version_ten_project_has_its_groups_and_no_manual() {
    let (_, loaded) = survives("v10.litor");
    assert_eq!(loaded.model.groups().len(), 2);
    assert!(loaded.instructions.is_empty());
    assert!(loaded.model.weight_overrides().is_empty());
}

#[test]
fn a_version_eleven_project_has_its_manual() {
    let (_, loaded) = survives("v11.litor");
    assert_eq!(loaded.instructions.len(), 1);
    assert_eq!(loaded.instructions[0].title, "Tower manual");
    // Its steps are the model's, by id.
    for page in &loaded.instructions[0].pages {
        for step in page.steps() {
            assert!(loaded.model.step(step).is_some(), "{step:?}");
        }
    }
}

#[test]
fn a_version_twelve_project_has_its_weights() {
    let (catalog, loaded) = survives("v12.litor");
    let brick = catalog.find("3001").unwrap();
    assert_eq!(loaded.model.weight_override(brick), Some(2.5));
    assert!(loaded.lefa.is_none());
}

#[test]
fn a_version_thirteen_project_keeps_everything_it_holds() {
    let (catalog, loaded) = survives("v13.litor");
    let m = &loaded.model;
    assert_eq!(m.len(), 18, "the tower, every part");
    assert_eq!(m.steps().len(), 10);
    assert_eq!(m.submodels().len(), 2, "the model and the cap");
    assert_eq!(m.groups().len(), 2);
    assert_eq!(m.iter().filter(|i| i.hidden).count(), 1);
    assert_eq!(loaded.poses.poses.len(), 1);
    assert_eq!(loaded.edits.cuts.len(), 1);
    assert_eq!(loaded.edits.effectors.len(), 1);
    assert!(!loaded.edits.connections.is_empty(), "a locked connection");
    assert_eq!(loaded.shots.len(), 1);
    assert!(loaded.scene.is_some());
    assert_eq!(loaded.instructions.len(), 1);
    assert_eq!(loaded.lefa.as_ref().map(|l| l.project_id.as_str()), Some("8a3c7d2e-0000-4000-8000-000000000001"));
    // The part this catalog does not have is carried, and saved again.
    let carried = loaded.carried.markers();
    assert_eq!(carried.len(), 1);
    assert_eq!(carried[0].designation, "99999");
    assert!(save(&catalog, &loaded).contains("\"99999\""));
    // Stable ids: the file's, not new ones.
    let mut ids: Vec<u64> = m.iter().map(|i| i.id.0).collect();
    ids.sort_unstable();
    assert_eq!(ids.first(), Some(&100), "the file numbers its parts from 100");
    // Before version 14 a file carries no part files and no textures.
    assert!(loaded.carried.part_files.is_empty() && loaded.carried.textures.is_empty());
}

#[test]
fn a_version_fourteen_project_keeps_its_part_files_textures_and_images() {
    let (catalog, loaded) = survives("v14.litor");
    assert_eq!(loaded.model.len(), 18);
    // The procedural catalog has no library to read a part file against,
    // so the part stays a marker — and its file stays in the project.
    assert_eq!(loaded.carried.markers().len(), 1);
    let files: Vec<&str> = loaded.carried.part_files.keys().map(String::as_str).collect();
    assert_eq!(files, vec!["parts/99999.dat", "parts/s/99999s01.dat"]);
    assert_eq!(loaded.carried.textures.len(), 1);
    assert_eq!(loaded.carried.textures[0].parts[0].id, 116, "on a cap tile, by its id");
    assert_eq!(loaded.carried.images.get("logo.png").map(Vec::len), Some(70), "a one-pixel PNG");
    let saved: serde_json::Value = serde_json::from_str(&save(&catalog, &loaded)).unwrap();
    let file: serde_json::Value = serde_json::from_str(&read("v14.litor")).unwrap();
    for key in ["part_files", "textures", "images"] {
        assert_eq!(saved[key], file[key], "{key} written back as the file had it");
    }
    // Its manual was laid out before there were sub-builds, and stays so.
    assert!(!loaded.instructions[0].sub_builds);
}

#[test]
fn a_version_fifteen_project_keeps_its_sub_build_frame_and_parts_pages() {
    use litor_build::instructions::{BlockKind, PageLayout};
    let (catalog, loaded) = survives("v15.litor");
    assert_eq!(loaded.model.len(), 18);
    let doc = &loaded.instructions[0];
    assert!(doc.sub_builds);
    let frames: Vec<&BlockKind> =
        doc.pages.iter().flat_map(|p| &p.blocks).map(|b| &b.kind).filter(|k| matches!(k, BlockKind::SubBuild { .. })).collect();
    let [BlockKind::SubBuild { steps, copies, placed, first }] = frames.as_slice() else { panic!("one frame: {frames:?}") };
    let cap = loaded.model.submodels().iter().find(|s| s.name == "Cap").expect("the cap").id;
    assert_eq!(copies, &vec![cap.0]);
    assert_eq!((steps.as_slice(), *placed, *first), (&[*placed][..], loaded.model.steps()[9].id, 1));
    assert_eq!(doc.numbers(&loaded.model).sub.get(placed), Some(&1), "numbered in its frame");
    // Two parts pages, the second going on from the fourth line.
    let froms: Vec<u32> = doc
        .pages
        .iter()
        .filter(|p| p.layout == PageLayout::PartsList)
        .flat_map(|p| &p.blocks)
        .filter_map(|b| match b.kind {
            BlockKind::PartsList { step: None, from } => Some(from),
            _ => None,
        })
        .collect();
    assert_eq!(froms, vec![0, 4]);
    let saved: serde_json::Value = serde_json::from_str(&save(&catalog, &loaded)).unwrap();
    let file: serde_json::Value = serde_json::from_str(&read("v15.litor")).unwrap();
    assert_eq!(saved["instructions"], file["instructions"], "the manual written back as the file had it");
    // Cut and drawn as it was: no grid, no page of its own, no signs, no
    // images.
    assert!(doc.images.is_empty());
    assert!(doc.pages.iter().all(|p| !matches!(p.layout, PageLayout::Steps { template: Some(_), .. })));
    assert!(doc.pages.iter().flat_map(|p| &p.blocks).all(|b| !matches!(b.kind, BlockKind::Turn { .. } | BlockKind::ImageFile { .. })));
}

#[test]
fn a_version_sixteen_project_keeps_its_grid_signs_and_image() {
    use litor_build::instructions::{BlockKind, PageGrid, PageLayout, Template};
    let (catalog, loaded) = survives("v16.litor");
    let doc = &loaded.instructions[0];
    assert_eq!(doc.template, Template::Grid(PageGrid::new(2, 2)));
    assert!(doc.pages.iter().any(|p| matches!(p.layout, PageLayout::Steps { template: Some(Template::Auto), .. })));
    let kinds: Vec<&BlockKind> = doc.pages.iter().flat_map(|p| &p.blocks).map(|b| &b.kind).collect();
    assert!(kinds.iter().any(|k| matches!(k, BlockKind::Turn { clockwise: true, .. })));
    let image = kinds.iter().find_map(|k| match k {
        BlockKind::ImageFile { image } => Some(*image),
        _ => None,
    });
    let image = doc.image(image.expect("an image block")).expect("its picture is carried");
    assert_eq!((image.name.as_str(), image.width, image.height), ("dot.png", 1, 1));
    assert_eq!(&image.data.bytes()[..4], b"\x89PNG");
    let stretched = doc.pages.iter().flat_map(|p| &p.blocks).find(|b| matches!(b.kind, BlockKind::ImageFile { .. })).unwrap();
    assert!(!stretched.style.keep_aspect);
    let saved: serde_json::Value = serde_json::from_str(&save(&catalog, &loaded)).unwrap();
    let file: serde_json::Value = serde_json::from_str(&read("v16.litor")).unwrap();
    assert_eq!(saved["instructions"], file["instructions"], "the manual written back as the file had it");
    // Nothing older pretends to read it: this build reads 17 and no more.
    assert_eq!(project::SCHEMA_VERSION, 17);
}

#[test]
fn a_version_seventeen_project_keeps_its_flexible_part() {
    let (catalog, loaded) = survives("v17.litor");
    let m = &loaded.model;
    assert_eq!(m.flexibles().len(), 1);
    let hose = &m.flexibles()[0];
    assert_eq!(hose.members.iter().map(|p| p.0).collect::<Vec<_>>(), vec![116, 117]);
    assert_eq!(m.whole(&[litor_model::PartInstanceId(117)]).len(), 2, "one is both");
    assert_eq!(m.element_count(), 17, "eighteen parts, two of them one hose");
    let saved: serde_json::Value = serde_json::from_str(&save(&catalog, &loaded)).unwrap();
    let file: serde_json::Value = serde_json::from_str(&read("v17.litor")).unwrap();
    assert_eq!(saved["flexibles"], file["flexibles"], "written back as the file had it");
    // And what version 16 added, as it was.
    assert_eq!(saved["instructions"], file["instructions"]);
}

// ---------------------------------------------------------------------------
// how they were made
// ---------------------------------------------------------------------------

/// The richest document: version 16's, with the two cap tiles read as one
/// flexible part, the lines it came from kept.
fn version_17(catalog: &Catalog) -> serde_json::Value {
    let mut value = version_16(catalog);
    value["schema_version"] = 17.into();
    value["flexibles"] = serde_json::json!([{
        "id": 0,
        "name": "TECHNIC_RIBBED_HOSE",
        "kind": "Hose",
        "color": 0,
        "members": [116, 117],
        "controls": [{ "cols": [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 16.0, 0.0]] }],
        "length_ldu": 40.0,
        "absent": 1,
        "source": [
            { "Text": "0 SYNTH BEGIN TECHNIC_RIBBED_HOSE 0" },
            { "Text": "0 SYNTH SYNTHESIZED BEGIN" },
            { "Part": { "id": 116, "line": "1 0 0.0000 -40.0000 0.0000 1.0000 0.0000 0.0000 0.0000 1.0000 0.0000 0.0000 0.0000 1.0000 3069b.dat" } },
            { "Part": { "id": 117, "line": "1 0 20.0000 -40.0000 0.0000 1.0000 0.0000 0.0000 0.0000 1.0000 0.0000 0.0000 0.0000 1.0000 3069b.dat" } },
            { "Text": "1 0 40.0000 -40.0000 0.0000 1.0000 0.0000 0.0000 0.0000 1.0000 0.0000 0.0000 0.0000 1.0000 80.dat" },
            { "Text": "0 SYNTH SYNTHESIZED END" },
            { "Text": "0 SYNTH END" }
        ]
    }]);
    value
}

/// Version 15's document, its manual set to cut its pages two by two, one
/// page cut by Auto, a turn sign by its last step and a one-pixel image
/// stretched over the cover.
fn version_16(catalog: &Catalog) -> serde_json::Value {
    use litor_build::instructions::{BlockKind, ImageData, InstructionDocument, PageGrid, PageLayout, RectMm, Template};
    let mut value = version_15(catalog);
    value["schema_version"] = 16.into();
    let mut doc: InstructionDocument = serde_json::from_value(value["instructions"][0].clone()).unwrap();
    doc.template = Template::Grid(PageGrid::new(2, 2));
    let page = doc.pages.iter_mut().find(|p| p.layout.is_steps()).unwrap();
    page.layout = PageLayout::Steps { per_page: 2, template: Some(Template::Auto) };
    let last = *doc.source.steps.last().map(|s| &s.id).unwrap();
    let at = doc.pages.iter().find(|p| p.steps().any(|s| s == last)).unwrap().id;
    doc.add_block(at, BlockKind::Turn { step: last, clockwise: true }, RectMm::new(120.0, 30.0, 14.0, 14.0)).unwrap();
    let dot = litor_io::base64::decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==").unwrap();
    let cover = doc.pages[0].id;
    let block = doc.add_image(cover, "dot.png", (1, 1), ImageData::new(dot), RectMm::new(200.0, 20.0, 30.0, 30.0)).unwrap();
    doc.set_keep_aspect(block, false);
    doc.resize_block(block, 40.0, 20.0);
    value["instructions"][0] = serde_json::to_value(&doc).unwrap();
    value
}

/// The richest document: version 14's, with its manual framing sub-builds,
/// a frame round the cap's step, and the parts list going on over a second
/// page from its fourth line.
fn version_15(catalog: &Catalog) -> serde_json::Value {
    use litor_build::instructions::{
        BlockKind, BlockStyle, InstructionDocument, InstructionPage, PageBlock, PageId, PageLayout, RectMm,
    };
    let mut value = version_14(catalog);
    value["schema_version"] = 15.into();
    let mut doc: InstructionDocument = serde_json::from_value(value["instructions"][0].clone()).unwrap();
    doc.sub_builds = true;
    let steps: Vec<u32> = value["steps"].as_array().unwrap().iter().map(|s| s["id"].as_u64().unwrap() as u32).collect();
    let cap = value["submodels"].as_array().unwrap().iter().find(|s| s["name"] == "Cap").unwrap()["id"].as_u64().unwrap() as u32;
    let last = litor_model::StepId(steps[9]);
    let page = doc.pages.iter().rev().find(|p| p.steps().any(|s| s == last)).unwrap().id;
    let frame = BlockKind::SubBuild { steps: vec![last], copies: vec![cap], placed: last, first: 1 };
    doc.add_block(page, frame, RectMm::new(20.0, 120.0, 80.0, 60.0)).unwrap();
    let list = doc.pages[1].blocks[1].rect;
    let (id, block) = (PageId(doc.next_id), litor_build::instructions::BlockId(doc.next_id + 1));
    doc.next_id += 2;
    let more = PageBlock { id: block, kind: BlockKind::PartsList { step: None, from: 4 }, rect: list, style: BlockStyle::default() };
    doc.pages.insert(2, InstructionPage { id, layout: PageLayout::PartsList, blocks: vec![more], background: None });
    value["instructions"][0] = serde_json::to_value(&doc).unwrap();
    value
}

/// Version 14's document: version 13's, with the part files of the part no
/// catalog has, a texture on a cap tile and the image it uses.
fn version_14(catalog: &Catalog) -> serde_json::Value {
    let mut value = version_13(catalog);
    value["schema_version"] = 14.into();
    value["part_files"] = serde_json::json!({
        "parts/99999.dat": "0 Brick Made Here\n0 Name: 99999.dat\n0 !LDRAW_ORG Unofficial_Part\n1 16 0 0 0 1 0 0 0 1 0 0 0 1 s\\99999s01.dat\n",
        "parts/s/99999s01.dat": "0 ~Brick Made Here Sub\n0 !LDRAW_ORG Unofficial_Subpart\n4 16 -20 0 -10 20 0 -10 20 0 10 -20 0 10\n",
    });
    let tile = value["parts"].as_array().unwrap().iter().find(|p| p["id"] == 116).cloned().unwrap();
    let t = &tile["transform"];
    let at: Vec<f32> = match t.as_array() {
        Some(numbers) => numbers.iter().map(|n| n.as_f64().unwrap() as f32).collect(),
        None => vec![1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0],
    };
    value["textures"] = serde_json::json!([{
        "map": "PLANAR -40 -8 -20 40 -8 -20 -40 -8 20 logo.png",
        "lines": ["1 16 0 0 0 1 0 0 0 1 0 0 0 1 87079.dat"],
        "parts": [{ "id": 116, "fallback": true, "at": at }],
    }]);
    value["images"] = serde_json::json!({
        "logo.png": "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4f4bhPwAHZALLB0SopwAAAABJRU5ErkJggg==",
    });
    value
}

/// Version 13's document: the procedural tower with one of everything a
/// project could hold then.
fn version_13(catalog: &Catalog) -> serde_json::Value {
    use litor_build::rig::{Effector, NamedPose, PoseLibrary, RigEdits};
    use litor_model::{PartInstanceId, SubmodelId};

    let mut model = litor_build::demo::tower(catalog).model().clone();
    let ids: Vec<PartInstanceId> = {
        let mut ids: Vec<_> = model.iter().map(|i| i.id).collect();
        ids.sort();
        ids
    };
    let cap = model.add_submodel("Cap", None);
    model.set_part_submodel(&ids[16..], cap);
    model.create_group("Left wall", &ids[0..2]).unwrap();
    model.create_group("Cap tiles", &ids[16..18]).unwrap();
    model.get_mut(ids[5]).unwrap().hidden = true;
    let first = model.steps()[0].id;
    model.set_step_note(first, "Start square to the plate");
    let mut poses = PoseLibrary::default();
    poses.poses.push(NamedPose {
        name: "Leaning".into(),
        angles: vec![((ids[0], ids[1]), [0.0, 0.25, 0.0])],
        note: "for the photo".into(),
        created: 1_790_000_000,
    });
    let mut edits = RigEdits::default();
    edits.cut(ids[14], ids[15], litor_parts::joints::Port::Turntable);
    edits.effectors = vec![Effector { part: ids[17], label: "Top".into(), chain: 2, pinned: false }];
    edits.connections.set_locked(ids[0], ids[2], true);
    let manual = {
        let mut doc = litor_build::instructions::create_from_steps(&model, litor_build::instructions::Template::TwoPerPage);
        doc.title = "Tower manual".into();
        // Laid out as a build before sub-builds laid it out.
        doc.sub_builds = false;
        doc
    };
    let link = litor_model::lefa::LefaLink {
        base_revision: Some(3),
        ..litor_model::lefa::LefaLink::new("http://localhost:3000", "8a3c7d2e-0000-4000-8000-000000000001")
    };
    let brick = catalog.find("3001").unwrap();
    model.set_weight_override(brick, Some(2.5));
    let _ = SubmodelId::ROOT;
    let json = project::to_json_linked(
        &model,
        "Tower",
        |p| catalog.designation(p).to_owned(),
        &poses,
        &edits,
        Some(serde_json::json!({ "exposure_ev": 0.5 })),
        &[serde_json::json!({ "name": "Front" })],
        std::slice::from_ref(&manual),
        Some(&link),
    );
    let mut value: serde_json::Value = serde_json::from_str(&json).unwrap();
    // Ids as a file that has lived a while numbers them, and one part this
    // catalog has never had, which a project must carry rather than drop.
    let parts = value["parts"].as_array_mut().unwrap();
    let mut unknown = parts[0].clone();
    unknown["part"] = "99999".into();
    unknown["id"] = 400.into();
    unknown["x"] = 200.into();
    parts.push(unknown);
    renumber(&mut value, 100);
    value["schema_version"] = 13.into();
    value
}

/// Move every part id up by `by`, everywhere one is named. (Through
/// `get_mut` only: indexing a JSON object by a key it lacks adds the key.)
fn renumber(value: &mut serde_json::Value, by: u64) {
    use serde_json::Value;
    fn shift(v: Option<&mut Value>, by: u64) {
        if let Some(v) = v
            && let Some(n) = v.as_u64()
        {
            *v = (n + by).into();
        }
    }
    fn rows<'a>(v: &'a mut Value, key: &str) -> impl Iterator<Item = &'a mut Value> {
        v.get_mut(key).and_then(Value::as_array_mut).into_iter().flatten()
    }
    // The two leading numbers of each row are parts.
    fn pairs<'a>(rows: impl Iterator<Item = &'a mut Value>, by: u64) {
        for row in rows {
            shift(row.get_mut(0), by);
            shift(row.get_mut(1), by);
        }
    }
    for part in rows(value, "parts") {
        if part.get("part").and_then(Value::as_str) != Some("99999") {
            shift(part.get_mut("id"), by);
        }
    }
    shift(value.get_mut("next_part_id"), by + 400);
    for pose in rows(value, "poses") {
        pairs(rows(pose, "joints"), by);
    }
    if let Some(rig) = value.get_mut("rig") {
        pairs(rows(rig, "cuts"), by);
        for effector in rows(rig, "effectors") {
            shift(effector.get_mut(0), by);
        }
    }
    for group in rows(value, "groups") {
        for member in rows(group, "members") {
            shift(Some(member), by);
        }
    }
    if let Some(connections) = value.get_mut("connections") {
        pairs(rows(connections, "locked"), by);
        pairs(rows(connections, "rejected"), by);
    }
}

fn write(name: &str, value: &serde_json::Value) {
    std::fs::create_dir_all(dir()).unwrap();
    std::fs::write(dir().join(name), serde_json::to_string_pretty(value).unwrap() + "\n").unwrap();
}

#[test]
#[ignore = "writes the fixtures; only for adding one"]
fn write_fixtures() {
    let catalog = Catalog::new();
    write("v17.litor", &version_17(&catalog));
    write("v16.litor", &version_16(&catalog));
    write("v15.litor", &version_15(&catalog));
    let mut v = version_14(&catalog);
    v["instructions"][0].as_object_mut().unwrap().remove("sub_builds");
    write("v14.litor", &v);
    v["schema_version"] = 13.into();
    for key in ["part_files", "textures", "images"] {
        v.as_object_mut().unwrap().remove(key);
    }
    write("v13.litor", &v);
    // Each older one is the newer without what its version added.
    v["schema_version"] = 12.into();
    v.as_object_mut().unwrap().remove("lefa");
    write("v12.litor", &v);
    v["schema_version"] = 11.into();
    v.as_object_mut().unwrap().remove("weights");
    write("v11.litor", &v);
    v["schema_version"] = 10.into();
    v.as_object_mut().unwrap().remove("instructions");
    write("v10.litor", &v);
    write(
        "v3-steps.litor",
        &serde_json::json!({
            "schema_version": 3,
            "name": "Steps only",
            "steps": [
                { "id": 0, "name": "Base" },
                { "id": 1, "name": "Walls" },
                { "id": 2, "name": "Nothing yet" },
                { "id": 3, "name": "Roof" }
            ],
            "parts": [
                { "part": "3001", "color": 4, "x": 40, "y": 0, "z": 20, "orient": 0, "step": 0 },
                { "part": "3001", "color": 4, "x": 120, "y": 0, "z": 20, "orient": 0, "step": 0 },
                { "part": "3001", "color": 15, "x": 40, "y": 24, "z": 20, "orient": 0, "step": 1 },
                { "part": "3001", "color": 15, "x": 120, "y": 24, "z": 20, "orient": 0, "step": 1 },
                { "part": "3001", "color": 1, "x": 80, "y": 48, "z": 20, "orient": 0, "step": 3 }
            ]
        }),
    );
    write(
        "v1.litor",
        &serde_json::json!({
            "schema_version": 1,
            "name": "First tower",
            "parts": [
                { "part": "3001", "color": 4, "x": 0, "y": 0, "z": 0, "rot": "Deg0" },
                { "part": "3001", "color": 4, "x": 0, "y": 1, "z": 0, "rot": "Deg0" },
                { "part": "3001", "color": 4, "x": -2, "y": 0, "z": -1, "rot": "Deg90" }
            ]
        }),
    );
}
