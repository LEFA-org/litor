//! `manifest.unmatched`: the parts a source names that nothing knows are
//! listed by designation and count, from an LDraw file and from a `.litor`
//! alike, and a model whose every part is drawn lists no undrawn ids.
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

fn scratch(tag: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("litor-pack-unmatched-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn manifest(out: &Path) -> Manifest {
    serde_json::from_slice(&std::fs::read(out.join("manifest.json")).unwrap()).unwrap()
}

#[test]
fn an_ldraw_file_lists_the_parts_it_left_out() {
    let Some(lib) = library() else {
        litor_parts::skip::no_library();
        return;
    };
    let catalog = Catalog::with_ldraw(&lib);
    let dir = scratch("ldr");
    let file = dir.join("mixed.ldr");
    std::fs::write(
        &file,
        "0 Mixed\n\
         1 4 0 0 0 1 0 0 0 1 0 0 0 1 3001.dat\n\
         1 4 40 0 0 1 0 0 0 1 0 0 0 1 3001.dat\n\
         1 1 0 -24 0 1 0 0 0 1 0 0 0 1 zz9999.dat\n\
         1 1 40 -24 0 1 0 0 0 1 0 0 0 1 zz9999.dat\n\
         1 1 80 -24 0 1 0 0 0 1 0 0 0 1 zz9999.dat\n",
    )
    .unwrap();
    let out = dir.join("pkg");
    convert(&file, &out, &catalog, &Options::default()).expect("converts");
    let m = manifest(&out);
    let u = m.unmatched.expect("written");
    assert_eq!(m.counts.instances, 2);
    assert_eq!(u.skipped.len(), 1, "{:?}", u.skipped);
    assert!(
        u.skipped[0].designation.contains("zz9999"),
        "{:?}",
        u.skipped
    );
    assert_eq!(u.skipped[0].count, 3);
    assert!(u.undrawn.is_empty());
    assert!(m.capabilities.part_selection);
}

#[test]
fn a_litor_file_lists_the_parts_it_left_out() {
    let Some(lib) = library() else {
        litor_parts::skip::no_library();
        return;
    };
    let catalog = Catalog::with_ldraw(&lib);
    let brick = catalog.find("3001").expect("in every library");
    let plate = catalog.find("3005").expect("in every library");
    let mut model = Model::new();
    for (n, (part, x)) in [(brick, 0), (plate, 2), (plate, 4)].into_iter().enumerate() {
        model.insert(PartInstance::on_grid(
            PartInstanceId(n as u64 + 1),
            part,
            4,
            Pos::from_cells(x, 0, 0),
            Orientation::IDENTITY,
            StepId::FIRST,
        ));
    }
    // The 1 x 1 bricks are saved under a name no library has, as a file from
    // someone else's parts would be.
    let text = litor_build::project::to_json(&model, "unknown", |p| {
        if p == plate {
            "zz-plate".to_owned()
        } else {
            catalog.designation(p).to_owned()
        }
    });
    let dir = scratch("litor");
    let file = dir.join("unknown.litor");
    std::fs::write(&file, text).unwrap();
    let out = dir.join("pkg");
    convert(&file, &out, &catalog, &Options::default()).expect("converts");
    let m = manifest(&out);
    let u = m.unmatched.expect("written");
    assert_eq!(m.counts.instances, 1);
    assert_eq!(
        u.skipped
            .iter()
            .map(|s| (s.designation.as_str(), s.count))
            .collect::<Vec<_>>(),
        [("zz-plate", 2)]
    );
    assert!(u.undrawn.is_empty());
}
