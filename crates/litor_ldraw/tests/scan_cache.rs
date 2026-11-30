//! The scan cache must never answer for a library that has changed.
//!
//! This lives in a test binary of its own, and holds exactly one test, so it
//! can point `LITOR_CACHE_DIR` at a directory it owns. The variable is read
//! per process and setting it is not thread-safe, so a unit test alongside
//! others could not do this — and a test that wrote to the developer's real
//! cache directory would leave a file behind on every run.

use std::path::{Path, PathBuf};

/// A library root holding exactly the files named.
fn scratch(dir: &Path, files: &[(&str, &str)]) {
    for (name, body) in files {
        let path = dir.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, body).unwrap();
    }
    std::fs::create_dir_all(dir.join("p")).unwrap();
}

/// Every part the library lists, with the description the cache would have to
/// get right.
fn described(root: &Path) -> Vec<(String, String)> {
    litor_ldraw::Library::open(root)
        .unwrap()
        .scan_parts()
        .into_iter()
        .map(|p| (p.file, p.description))
        .collect()
}

/// Each step below is a way a library can move under a cache already written
/// for it: a header edited in place, a part added, a part removed. All three
/// have to read back as the library now is. A stale answer would put the wrong
/// description on a brick, and there would be nothing to point at.
#[test]
fn the_scan_cache_follows_the_library_rather_than_outliving_it() {
    let base: PathBuf =
        std::env::temp_dir().join(format!("litor-scan-cache-test-{}", std::process::id()));
    let (cache, library) = (base.join("cache"), base.join("library"));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&cache).unwrap();

    // SAFETY: this binary holds one test, so nothing else is running when the
    // variable is set, and it is set before the first library is opened.
    unsafe { std::env::set_var("LITOR_CACHE_DIR", &cache) };

    scratch(
        &library,
        &[
            ("parts/3001.dat", "0 Brick 2 x 4\n0 !LDRAW_ORG Part UPDATE 2004-03\n"),
            ("parts/3002.dat", "0 Brick 2 x 3\n0 !LDRAW_ORG Part\n"),
        ],
    );

    let first = described(&library);
    assert_eq!(first.len(), 2, "both parts listed");
    // Reading it again is the cache hit the whole module exists for.
    assert_eq!(described(&library), first, "a library that has not moved reads the same");
    let written: Vec<_> = std::fs::read_dir(&cache).unwrap().flatten().collect();
    assert_eq!(written.len(), 1, "one library, one cache file");
    // The update a header names comes back out of the cache as it went in:
    // it is what dates a library with no release notes.
    let updates: Vec<_> =
        litor_ldraw::Library::open(&library).unwrap().scan_parts().into_iter().map(|p| p.update.map(|u| u.to_string())).collect();
    assert_eq!(updates, [Some("2004-03".to_owned()), None]);

    // Edited in place. The length changes here, but so does the modification
    // time, and the fingerprint would catch this on either.
    std::fs::write(library.join("parts/3001.dat"), "0 Brick 2 x 4 Revised\n0 !LDRAW_ORG Part\n")
        .unwrap();
    assert_eq!(
        described(&library).iter().find(|(f, _)| f == "3001.dat").map(|(_, d)| d.as_str()),
        Some("Brick 2 x 4 Revised"),
        "an edit in place must invalidate the cache"
    );

    std::fs::write(library.join("parts/3003.dat"), "0 Brick 2 x 2\n0 !LDRAW_ORG Part\n").unwrap();
    assert_eq!(described(&library).len(), 3, "a new part must appear");

    std::fs::remove_file(library.join("parts/3002.dat")).unwrap();
    let after = described(&library);
    assert_eq!(after.len(), 2, "a deleted part must go");
    assert!(!after.iter().any(|(f, _)| f == "3002.dat"));

    // Still one file: a library that changes replaces its entry rather than
    // leaving the old one behind under another name.
    let written: Vec<_> = std::fs::read_dir(&cache).unwrap().flatten().collect();
    assert_eq!(written.len(), 1, "a changing library must not accumulate cache files");

    let _ = std::fs::remove_dir_all(&base);
}
