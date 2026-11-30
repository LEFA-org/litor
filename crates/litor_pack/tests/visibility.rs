//! `analysis.json`'s visibility, measured on real LDraw bricks: what is
//! walled in comes out hidden, what shows through a window or past a wall
//! comes out seen, and every number is keyed by the id `parts.json` uses.
//! Skips itself without an LDraw library.

use std::path::{Path, PathBuf};

use litor_model::{Model, Orientation, PartInstance, PartInstanceId, Pos, StepId};
use litor_pack::*;
use litor_parts::Catalog;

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

fn read<T: serde::de::DeserializeOwned>(dir: &Path, name: &str) -> T {
    serde_json::from_slice(&std::fs::read(dir.join(name)).unwrap())
        .unwrap_or_else(|e| panic!("{name}: {e}"))
}

const RED: u16 = 4;
const TRANS_CLEAR: u16 = 47;

/// One placed brick: designation, colour, where (studs across, plates up).
struct Brick(&'static str, u16, [i32; 3]);

/// Save `bricks` as a `.litor` (ids 1, 2, … in order), convert it, and give
/// back the package's parts and analysis.
fn convert_bricks(catalog: &Catalog, tag: &str, bricks: &[Brick]) -> (PartsFile, AnalysisFile) {
    let mut model = Model::new();
    for (n, Brick(designation, color, [x, y, z])) in bricks.iter().enumerate() {
        let part = catalog
            .find(designation)
            .unwrap_or_else(|| panic!("{designation} is in every library"));
        model.insert(PartInstance::on_grid(
            PartInstanceId(n as u64 + 1),
            part,
            *color,
            Pos::from_cells(*x, *y, *z),
            Orientation::IDENTITY,
            StepId::FIRST,
        ));
    }
    let text = litor_build::project::to_json(&model, tag, |p| catalog.designation(p).to_owned());
    let dir = std::env::temp_dir().join(format!("litor-pack-vis-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join(format!("{tag}.litor"));
    std::fs::write(&file, &text).unwrap();
    let out = dir.join("pkg");
    convert(&file, &out, catalog, &Options::default()).expect("converts");
    let parts = read(&out, "parts.json");
    let analysis = read(&out, "analysis.json");
    let _ = std::fs::remove_dir_all(&dir);
    (parts, analysis)
}

fn share(analysis: &AnalysisFile, id: u64) -> f32 {
    let v = analysis.visibility.as_ref().expect("visibility measured");
    *v.instances
        .get(&StableId::from(id))
        .unwrap_or_else(|| panic!("instance {id} measured"))
}

/// A 3 × 3 × 3 block of 1 × 1 bricks; the one in the middle is id 14
/// (index 13, ids counting from 1). `clear` colours one brick transparent.
fn block(clear: Option<usize>) -> Vec<Brick> {
    let mut out = Vec::new();
    for z in -1..=1 {
        for y in 0..3 {
            for x in -1..=1 {
                let color = if clear == Some(out.len()) {
                    TRANS_CLEAR
                } else {
                    RED
                };
                out.push(Brick("3005", color, [x, y * 3, z]));
            }
        }
    }
    out
}
const MIDDLE: u64 = 14;
/// The brick on the middle of the block's +x face, by index.
const PLUS_X_FACE: usize = 14;

#[test]
fn a_lone_brick_is_seen_from_every_direction() {
    let Some(root) = library() else {
        litor_parts::skip::no_library();
        return;
    };
    let catalog = Catalog::with_ldraw(&root);
    let (_, analysis) = convert_bricks(&catalog, "lone", &[Brick("3001", RED, [0, 0, 0])]);
    let v = analysis.visibility.as_ref().unwrap();
    assert_eq!(v.method, "rays-v1");
    assert_eq!(v.directions, 64);
    assert_eq!(share(&analysis, 1), 1.0);
}

#[test]
fn a_brick_walled_in_on_all_six_sides_is_hidden_and_its_walls_are_seen() {
    let Some(root) = library() else {
        litor_parts::skip::no_library();
        return;
    };
    let catalog = Catalog::with_ldraw(&root);
    let (_, analysis) = convert_bricks(&catalog, "shell", &block(None));
    assert_eq!(share(&analysis, MIDDLE), 0.0, "the middle brick is hidden");
    let hidden: Vec<&StableId> = analysis.visibility.as_ref().unwrap().hidden().collect();
    assert_eq!(hidden, [&StableId::from(MIDDLE)], "and nothing else is");
    for id in (1..=27).filter(|&i| i != MIDDLE) {
        assert!(share(&analysis, id) > 0.0, "shell brick {id} is seen");
    }
}

#[test]
fn a_transparent_brick_in_the_wall_shows_the_brick_behind_it() {
    let Some(root) = library() else {
        litor_parts::skip::no_library();
        return;
    };
    let catalog = Catalog::with_ldraw(&root);
    assert!(
        catalog.color(TRANS_CLEAR).alpha < 255,
        "Trans-Clear is transparent"
    );
    let (_, analysis) = convert_bricks(&catalog, "window", &block(Some(PLUS_X_FACE)));
    assert!(share(&analysis, MIDDLE) > 0.0, "seen through the window");
    assert!(
        share(&analysis, PLUS_X_FACE as u64 + 1) > 0.0,
        "the window is seen"
    );
}

#[test]
fn a_brick_behind_a_wall_is_seen_from_the_other_sides() {
    let Some(root) = library() else {
        litor_parts::skip::no_library();
        return;
    };
    let catalog = Catalog::with_ldraw(&root);
    // A 2 × 4 brick, and a wall of 2 × 4 bricks three high a stud in front
    // of it, wider than it on both sides.
    let mut bricks = vec![Brick("3001", RED, [0, 0, 0])];
    for y in 0..3 {
        for x in [-4, 0, 4] {
            bricks.push(Brick("3001", RED, [x, y * 3, 3]));
        }
    }
    let (_, analysis) = convert_bricks(&catalog, "wall", &bricks);
    let behind = share(&analysis, 1);
    assert!(
        behind > 0.25 && behind < 1.0,
        "partly blocked, still seen: {behind}"
    );
    for id in 2..=10 {
        assert!(share(&analysis, id) > 0.0, "wall brick {id} is seen");
    }
}

#[test]
fn visibility_is_keyed_by_the_ids_parts_json_uses() {
    let Some(root) = library() else {
        litor_parts::skip::no_library();
        return;
    };
    let catalog = Catalog::with_ldraw(&root);
    let (parts, analysis) = convert_bricks(&catalog, "keys", &block(None));
    let v = analysis.visibility.as_ref().unwrap();
    let ids: Vec<&StableId> = parts.instances.iter().map(|i| &i.id).collect();
    let mut keys: Vec<&StableId> = v.instances.keys().collect();
    let mut sorted = ids.clone();
    sorted.sort();
    keys.sort();
    assert_eq!(keys, sorted, "one entry per instance, by its parts.json id");
    assert!(v.instances.values().all(|s| (0.0..=1.0).contains(s)));
}
