//! The shipped sample, converted end to end and read back as a viewer would.
//! Skips itself without an LDraw library.

use std::path::PathBuf;

use litor_pack::*;
use sha2::{Digest, Sha256};

fn library() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(|h| PathBuf::from(h).join("ldraw"));
    [
        std::env::var_os("LDRAW_DIR").map(PathBuf::from),
        std::env::var_os("LITOR_LDRAW_PATH").map(PathBuf::from),
        home,
    ]
    .into_iter()
    .flatten()
    .find(|p| p.join("parts").is_dir())
}

fn read<T: serde::de::DeserializeOwned>(dir: &std::path::Path, name: &str) -> T {
    serde_json::from_slice(&std::fs::read(dir.join(name)).unwrap())
        .unwrap_or_else(|e| panic!("{name}: {e}"))
}

#[test]
fn the_sample_converts_into_a_package_a_viewer_can_trust() {
    let Some(root) = library() else {
        litor_parts::skip::no_library();
        return;
    };
    let sample = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(litor_build::demo::SAMPLE_DIR)
        .join(litor_build::demo::SAMPLE_FILE);
    let out = std::env::temp_dir().join(format!("litor-pack-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&out);
    let catalog = litor_parts::Catalog::with_ldraw(&root);

    let manifest = convert(&sample, &out, &catalog, &Options::default()).expect("converts");
    assert_eq!(
        serde_json::to_value(&manifest).unwrap(),
        serde_json::to_value(read::<Manifest>(&out, "manifest.json")).unwrap()
    );

    // Every file is listed, hashed truthfully, and parses as its type.
    for entry in &manifest.files {
        let bytes = std::fs::read(out.join(&entry.path)).unwrap();
        assert_eq!(entry.bytes, bytes.len() as u64, "{}", entry.path);
        let hash: String = Sha256::digest(&bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        assert_eq!(entry.sha256, hash, "{}", entry.path);
    }
    let parts: PartsFile = read(&out, "parts.json");
    let _: ConnectionsFile = read(&out, "connections.json");
    let _: AnalysisFile = read(&out, "analysis.json");
    let revision: RevisionFile = read(&out, "revision.json");
    assert!(revision.parent_hash.is_none());
    if manifest.capabilities.poses {
        let rig: RigFile = read(&out, "rig.json");
        let _: PosesFile = read(&out, "poses.json");
        let in_segments: usize = rig.segments.iter().map(|s| s.instances.len()).sum();
        assert_eq!(
            in_segments,
            parts.instances.len(),
            "every instance in exactly one segment"
        );
    }
    assert_eq!(manifest.counts.instances as usize, parts.instances.len());
    // The whole build, the parts the file carries itself included.
    assert_eq!(parts.instances.len(), 2_317);

    // The glb: valid, instanced, and every instance drawn once in order.
    let glb = std::fs::read(out.join("model.glb")).unwrap();
    let gltf = gltf::Gltf::from_slice(&glb).expect("a valid glb");
    assert!(
        gltf.extensions_used()
            .any(|e| e == "EXT_mesh_gpu_instancing")
    );
    let doc = glb::json_chunk(&glb).unwrap();
    let mut drawn = 0;
    let mut seen = vec![false; parts.instances.len()];
    for node in doc["nodes"].as_array().unwrap() {
        let Some(list) = node["extras"]["instances"].as_array() else {
            continue;
        };
        let list: Vec<usize> = list.iter().map(|v| v.as_u64().unwrap() as usize).collect();
        assert!(
            list.windows(2).all(|w| w[0] < w[1]),
            "ascending within a node"
        );
        if let Some(ext) = node["extensions"].get("EXT_mesh_gpu_instancing") {
            let count =
                doc["accessors"][ext["attributes"]["_INDEX"].as_u64().unwrap() as usize]["count"]
                    .as_u64()
                    .unwrap();
            assert_eq!(count as usize, list.len());
        }
        let part = node["extras"]["part"].as_u64().unwrap() as u32;
        for i in &list {
            assert!(!seen[*i], "instance {i} drawn twice");
            seen[*i] = true;
            assert_eq!(parts.instances[*i].part, part);
        }
        drawn += list.len();
    }
    assert_eq!(drawn, parts.instances.len(), "every instance drawn");

    // Parts nobody sees from outside are drawn with their body only (fewer
    // triangles than the copies that show), on the vertices those copies use.
    let analysis: AnalysisFile = read(&out, "analysis.json");
    let seen_share = analysis.visibility.expect("visibility measured").instances;
    let mut shapes: std::collections::HashMap<(u64, bool), Vec<(u64, u64)>> = Default::default();
    for node in doc["nodes"].as_array().unwrap() {
        let (Some(list), Some(mesh)) = (node["extras"]["instances"].as_array(), node["mesh"].as_u64()) else {
            continue;
        };
        let hidden = list.iter().all(|i| seen_share.get(&parts.instances[i.as_u64().unwrap() as usize].id) == Some(&0.0));
        let accessor = &doc["accessors"][doc["meshes"][mesh as usize]["primitives"][0]["indices"].as_u64().unwrap() as usize];
        shapes.entry((node["extras"]["part"].as_u64().unwrap(), hidden)).or_default()
            .push((accessor["count"].as_u64().unwrap(), accessor["bufferView"].as_u64().unwrap()));
    }
    let mut simpler = 0;
    for ((part, hidden), drawn_as) in &shapes {
        let Some(shown) = shapes.get(&(*part, false)).filter(|_| *hidden) else { continue };
        for (count, view) in drawn_as {
            assert!(shown.iter().all(|(c, _)| count <= c), "a hidden copy drawn with more than a visible one");
            if shown.iter().any(|(c, v)| count < c && view == v) {
                simpler += 1;
            }
        }
    }
    assert!(simpler > 0, "hidden copies share the visible shape's vertices with fewer triangles");

    // A second export against the first is a revision with nothing changed.
    let again = out.join("again");
    convert(
        &sample,
        &again,
        &catalog,
        &Options {
            previous: Some(out.clone()),
            name: None,
        },
    )
    .unwrap();
    let revision: RevisionFile = read(&again, "revision.json");
    assert_eq!(
        revision.parent_hash.as_deref(),
        Some(manifest.model.source_hash.as_str())
    );
    assert!(revision.added.is_empty() && revision.removed.is_empty() && revision.moved.is_empty());
    let _ = std::fs::remove_dir_all(&out);
}

/// A `.litor` carries what an import cannot: ids Litor owns, saved poses and
/// photographs. Saved from the sample, then converted.
#[test]
fn a_litor_file_brings_its_ids_poses_and_shots() {
    let Some(root) = library() else {
        litor_parts::skip::no_library();
        return;
    };
    let catalog = litor_parts::Catalog::with_ldraw(&root);
    let sample = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(litor_build::demo::SAMPLE_DIR)
        .join(litor_build::demo::SAMPLE_FILE);
    let mut ws = litor_build::Workspace::new();
    litor_build::import::into_workspace(&mut ws, &catalog, &litor_io::read(&sample).unwrap());
    let rig = ws.rig(&catalog);
    let joint = rig
        .joints
        .iter()
        .find(|j| j.limits_of(0).max > 0.2)
        .expect("a joint that turns");
    let mut pose = litor_build::rig::Pose::default();
    pose.set(joint, [0.2, 0.0, 0.0]);
    let library = litor_build::rig::PoseLibrary {
        poses: vec![litor_build::rig::NamedPose::capture("Wave", &rig, &pose)],
    };
    let mut shot = litor_photo::Shot::new("Hero", litor_photo::Scene::default());
    shot.pose = library.poses[0].angles.clone();
    let text = litor_build::project::to_json_full(
        ws.model(),
        "Voltron",
        |p| catalog.designation(p).to_owned(),
        &library,
        &Default::default(),
        None,
        &[serde_json::to_value(&shot).unwrap()],
    );
    let dir = std::env::temp_dir().join(format!("litor-pack-litor-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("voltron.litor");
    std::fs::write(&file, text).unwrap();

    let out = dir.join("pkg");
    let manifest = convert(&file, &out, &catalog, &Options::default()).expect("converts");
    assert!(matches!(manifest.id_source, IdSource::Litor));
    assert_eq!(manifest.model.name, "Voltron");
    let poses: PosesFile = read(&out, "poses.json");
    let wave = &poses.poses[0];
    assert_eq!(wave.id, "wave");
    // Saved as held — a click hinge snaps to its step — and keyed by stable ids.
    let saved = library.poses[0]
        .angles
        .iter()
        .find(|(p, _)| *p == joint.parts)
        .map(|(_, a)| a[0]);
    assert!(saved.is_some_and(|a| a != 0.0));
    assert_eq!(
        wave.joints
            .get(&joint_key(joint.parts.0.0, joint.parts.1.0))
            .map(|a| a[0]),
        saved
    );
    let rig: RigFile = read(&out, "rig.json");
    assert!(
        wave.joints
            .keys()
            .all(|k| rig.joints.iter().any(|j| &j.key == k)),
        "pose keys name rig joints"
    );
    let shots: ShotsFile = read(&out, "shots.json");
    assert_eq!(shots.shots[0].pose.as_deref(), Some("wave"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// What Sync uploads: the `.litor` file as saved, link and all. LEFA's worker
/// runs this converter on it, so a version 14 file has to convert — the
/// parts the model carries drawn from the part files the file keeps, not
/// left out — and the link (which server, which project) has no business in
/// a package others see.
#[test]
fn a_linked_litor_file_converts_and_leaves_its_link_behind() {
    let Some(root) = library() else {
        litor_parts::skip::no_library();
        return;
    };
    let catalog = litor_parts::Catalog::with_ldraw(&root);
    let sample = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(litor_build::demo::SAMPLE_DIR)
        .join(litor_build::demo::SAMPLE_FILE);
    let mut ws = litor_build::Workspace::new();
    let imported = litor_io::read(&sample).unwrap();
    let larger = litor_build::import::catalog_for(&catalog, &imported).map(|(c, _)| c);
    let made_with = larger.as_ref().unwrap_or(&catalog);
    let report = litor_build::import::into_workspace(&mut ws, made_with, &imported);
    assert!(report.unknown_parts.is_empty(), "{:?}", report.unknown_parts);
    let carried = litor_build::import::carried(&imported, &report);
    let link = litor_build::project::LefaLink {
        base_revision: Some(3),
        last_synced_hash: Some("fnv1a64:0123456789abcdef".into()),
        ..litor_build::project::LefaLink::new("http://localhost:3000", "8a3c7d2e-feed-4000-8000-000000000001")
    };
    let text = litor_build::project::to_json_carrying(
        ws.model(),
        "Voltron",
        |p| made_with.designation(p).to_owned(),
        &Default::default(),
        &Default::default(),
        None,
        &[],
        &[],
        Some(&link),
        &carried,
    );
    assert!(text.contains("\"schema_version\": 17") && text.contains("\"lefa\"") && text.contains("\"part_files\""));
    let dir = std::env::temp_dir().join(format!("litor-pack-linked-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("voltron.litor");
    std::fs::write(&file, &text).unwrap();

    let out = dir.join("pkg");
    // Against the library alone, as LEFA's worker has it.
    let manifest = convert(&file, &out, &catalog, &Options::default()).expect("a version 14 file converts");
    assert!(matches!(manifest.id_source, IdSource::Litor));
    assert_eq!(manifest.counts.instances as usize, ws.model().len());
    assert_eq!(ws.model().len(), 2_317, "the sample's own parts among them");
    for entry in std::fs::read_dir(&out).unwrap() {
        let bytes = std::fs::read(entry.unwrap().path()).unwrap();
        let body = String::from_utf8_lossy(&bytes);
        assert!(!body.contains("8a3c7d2e-feed"), "the link stays out of the package");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// One part id, three contracts: a JSON number in the `.litor` file, a
/// decimal string in the package LEFA's worker makes from it, and a
/// decimal string (or a number) in the feedback LEFA sends back about that
/// part. An id past 2^53 is where a double would round it to a neighbour's,
/// so those are the ones to send through.
#[test]
fn a_part_id_near_u64_max_means_the_same_part_from_litor_to_package_to_lefa() {
    let Some(root) = library() else {
        litor_parts::skip::no_library();
        return;
    };
    let catalog = litor_parts::Catalog::with_ldraw(&root);
    let brick = catalog.find("3001").expect("3001 is in every library");
    let ids = [(1u64 << 53) + 1, (1 << 63) + 7, u64::MAX - 1, u64::MAX];
    let mut model = litor_model::Model::new();
    for (x, id) in ids.into_iter().enumerate() {
        model.insert(litor_model::PartInstance::on_grid(
            litor_model::PartInstanceId(id),
            brick,
            4,
            litor_model::Pos::from_cells(x as i32 * 4, 0, 0),
            litor_model::Orientation::IDENTITY,
            litor_model::StepId::FIRST,
        ));
    }
    let text = litor_build::project::to_json(&model, "High", |p| catalog.designation(p).to_owned());
    let dir = std::env::temp_dir().join(format!("litor-pack-ids-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("high.litor");
    std::fs::write(&file, &text).unwrap();

    let out = dir.join("pkg");
    let manifest = convert(&file, &out, &catalog, &Options::default()).expect("converts");
    assert!(matches!(manifest.id_source, IdSource::Litor), "the file's ids, not file order");
    let raw = std::fs::read_to_string(out.join("parts.json")).unwrap();
    let parts: PartsFile = read(&out, "parts.json");
    let mut packed: Vec<u64> = parts.instances.iter().map(|i| i.id.0.parse().expect("decimal")).collect();
    packed.sort_unstable();
    assert_eq!(packed, ids, "the package names every part by the id the file gave it");

    for id in ids {
        // On the wire as text, never as a number a JavaScript reader rounds.
        assert!(raw.contains(&format!("\"{id}\"")), "{id} is not a string in parts.json");
        assert_eq!(StableId::from(id).0, id.to_string());
        // What LEFA sends back about the part, both ways it can come.
        for part in [format!("\"{id}\""), id.to_string()] {
            let row = format!(
                r#"{{"number":1,"part":{part},"local_point":[0,0,0],"camera":{{"position":[0,0,100],"target":[0,0,0],"fov":40}},
                "revision":1,"comment_id":"c1","body":"here"}}"#
            );
            let feedback: litor_lefa::types::Feedback = serde_json::from_str(&row).expect("reads");
            assert_eq!(feedback.part, Some(id), "LEFA's {part} is the same part");
        }
        // And what Litor sends to move a pin onto it.
        let patch = litor_lefa::types::FeedbackPatch { part_id: Some(id), ..Default::default() };
        assert_eq!(serde_json::to_string(&patch).unwrap(), format!(r#"{{"partId":"{id}"}}"#));
    }
    let _ = std::fs::remove_dir_all(&dir);
}
