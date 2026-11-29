//! The part files beside a model.
//!
//! LDraw's search order starts with the model's own folder: a model that uses
//! an unofficial part is expected to travel with it, either loose beside the
//! model or in a `parts/` (and `p/`) folder next to it. This finds the ones
//! the model actually names — and what they name in turn — rather than
//! reading every `.dat` in whatever folder the model was saved to, which may
//! well be Downloads.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};

use crate::Imported;

/// How many files one model may bring, and how much text in all. A model
/// that needs more than this beside it is not a model with a few custom
/// parts; past it the rest stay missing, which the import reports.
pub(crate) const MAX_FILES: usize = 2_000;
pub(crate) const MAX_BYTES: u64 = 64 * 1024 * 1024;

/// The part files the model names that sit beside it, and their own
/// references, as `parts/…` and `p/…` paths with their text.
pub(crate) fn part_files(dir: &Path, imported: &Imported) -> Vec<(String, String)> {
    // Three folders, each listed once: names are compared lower-cased, the
    // way LDraw compares them, whatever the file system does.
    // The model's own folder is read flat: it may be any folder at all.
    let folders = [(dir.to_path_buf(), "parts", false), (dir.join("parts"), "parts", true), (dir.join("p"), "p", true)];
    let listed: Vec<(HashMap<String, PathBuf>, &str)> =
        folders.iter().map(|(folder, as_, deep)| (listing(folder, *deep), *as_)).collect();
    if listed.iter().all(|(files, _)| files.is_empty()) {
        return Vec::new();
    }

    let mut queue: VecDeque<String> = VecDeque::new();
    let mut seen: HashSet<String> = HashSet::new();
    for part in &imported.parts {
        let name = file_name(&part.designation);
        if seen.insert(name.clone()) {
            queue.push_back(name);
        }
    }

    let mut out = Vec::new();
    let mut bytes = 0u64;
    while let Some(name) = queue.pop_front() {
        if out.len() >= MAX_FILES {
            break;
        }
        let Some((path, as_)) = listed.iter().find_map(|(files, as_)| files.get(&name).map(|p| (p, *as_))) else {
            continue;
        };
        let Ok(meta) = std::fs::metadata(path) else { continue };
        bytes += meta.len();
        if bytes > MAX_BYTES {
            break;
        }
        let Ok(raw) = std::fs::read(path) else { continue };
        let text = String::from_utf8_lossy(&raw).into_owned();
        for line in text.lines() {
            let tokens: Vec<&str> = line.split_whitespace().collect();
            if tokens.first() == Some(&"1") && tokens.len() >= 15 {
                let child = tokens[14..].join(" ").replace('\\', "/").to_lowercase();
                if seen.insert(child.clone()) {
                    queue.push_back(child);
                }
            }
        }
        out.push((format!("{as_}/{name}"), text));
    }
    out
}

/// `3001` → `3001.dat`; a name with an extension keeps it.
fn file_name(designation: &str) -> String {
    let lower = designation.replace('\\', "/").to_lowercase();
    if lower.ends_with(".dat") || lower.ends_with(".ldr") { lower } else { format!("{lower}.dat") }
}

/// Every `.dat` in a folder, by its lower-cased path relative to it — and,
/// when `deep`, one level of subfolder down, which is where `s/` and `48/`
/// live.
fn listing(folder: &Path, deep: bool) -> HashMap<String, PathBuf> {
    let mut out = HashMap::new();
    let Ok(entries) = std::fs::read_dir(folder) else { return out };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_lowercase();
        if deep && path.is_dir() {
            let Ok(inner) = std::fs::read_dir(&path) else { continue };
            for file in inner.flatten() {
                let leaf = file.file_name().to_string_lossy().to_lowercase();
                if leaf.ends_with(".dat") && file.path().is_file() {
                    out.insert(format!("{name}/{leaf}"), file.path());
                }
            }
        } else if name.ends_with(".dat") {
            out.insert(name, path);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(tag: &str, files: &[(&str, &str)]) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("litor-io-local-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for (name, body) in files {
            let path = dir.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, body).unwrap();
        }
        dir
    }

    #[test]
    fn the_parts_a_model_names_come_from_beside_it_with_what_they_name() {
        let dir = scratch(
            "names",
            &[
                ("model.ldr", "1 4 0 0 0 1 0 0 0 1 0 0 0 1 MyPart.dat\n"),
                ("MyPart.dat", "0 My Part\n1 16 0 0 0 1 0 0 0 1 0 0 0 1 s\\mypart s01.dat\n"),
                ("parts/s/mypart s01.dat", "0 ~My Part Sub\n3 16 0 0 0 1 0 0 0 0 1\n"),
                ("unrelated.dat", "0 Not used\n"),
            ],
        );
        let imported = crate::read(&dir.join("model.ldr")).unwrap();
        let mut names: Vec<&str> = imported.part_files.iter().map(|(n, _)| n.as_str()).collect();
        names.sort_unstable();
        assert_eq!(names, vec!["parts/mypart.dat", "parts/s/mypart s01.dat"], "only what the model reaches");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_model_with_nothing_beside_it_brings_nothing() {
        let dir = scratch("none", &[("model.ldr", "1 4 0 0 0 1 0 0 0 1 0 0 0 1 3001.dat\n")]);
        assert!(crate::read(&dir.join("model.ldr")).unwrap().part_files.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
