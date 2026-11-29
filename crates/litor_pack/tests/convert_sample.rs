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
        eprintln!("no LDraw library here — skipping");
        return;
    };
    let sample =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/samples/gao-icarus.io");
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
        eprintln!("no LDraw library here — skipping");
        return;
    };
    let catalog = litor_parts::Catalog::with_ldraw(&root);
    let sample =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/samples/gao-icarus.io");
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
        "Icarus",
        |p| catalog.designation(p).to_owned(),
        &library,
        &Default::default(),
        None,
        &[serde_json::to_value(&shot).unwrap()],
    );
    let dir = std::env::temp_dir().join(format!("litor-pack-litor-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("icarus.litor");
    std::fs::write(&file, text).unwrap();

    let out = dir.join("pkg");
    let manifest = convert(&file, &out, &catalog, &Options::default()).expect("converts");
    assert!(matches!(manifest.id_source, IdSource::Litor));
    assert_eq!(manifest.model.name, "Icarus");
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
/// runs this converter on it, so a version 13 file has to convert, and the
/// link (which server, which project) has no business in a package others see.
#[test]
fn a_linked_litor_file_converts_and_leaves_its_link_behind() {
    let Some(root) = library() else {
        eprintln!("no LDraw library here — skipping");
        return;
    };
    let catalog = litor_parts::Catalog::with_ldraw(&root);
    let sample =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/samples/gao-icarus.io");
    let mut ws = litor_build::Workspace::new();
    litor_build::import::into_workspace(&mut ws, &catalog, &litor_io::read(&sample).unwrap());
    let link = litor_build::project::LefaLink {
        base_revision: Some(3),
        last_synced_hash: Some("fnv1a64:0123456789abcdef".into()),
        ..litor_build::project::LefaLink::new("http://localhost:3000", "8a3c7d2e-feed-4000-8000-000000000001")
    };
    let text = litor_build::project::to_json_linked(
        ws.model(),
        "Icarus",
        |p| catalog.designation(p).to_owned(),
        &Default::default(),
        &Default::default(),
        None,
        &[],
        &[],
        Some(&link),
    );
    assert!(text.contains("\"schema_version\": 13") && text.contains("\"lefa\""));
    let dir = std::env::temp_dir().join(format!("litor-pack-linked-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("icarus.litor");
    std::fs::write(&file, &text).unwrap();

    let out = dir.join("pkg");
    let manifest = convert(&file, &out, &catalog, &Options::default()).expect("a version 13 file converts");
    assert!(matches!(manifest.id_source, IdSource::Litor));
    assert_eq!(manifest.counts.instances as usize, ws.model().len());
    for entry in std::fs::read_dir(&out).unwrap() {
        let bytes = std::fs::read(entry.unwrap().path()).unwrap();
        let body = String::from_utf8_lossy(&bytes);
        assert!(!body.contains("8a3c7d2e-feed"), "the link stays out of the package");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
