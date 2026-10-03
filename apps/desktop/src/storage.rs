//! Where Litor keeps its files, and how it writes them.
//!
//! One place for the two questions every writer in the app was answering for
//! itself: *where does this go* and *how do I write it without risking what is
//! already there*.
//!
//! The second question had a bad answer. `std::fs::write` opens with
//! `truncate`, so it **empties the target before it writes a byte**. Saving a
//! project over itself meant a window — short, but real — in which the file on
//! disk was the user's model replaced by nothing, and a crash, a full disk or
//! a pulled cable inside that window took the model with it. A temporary file
//! and a rename closes it: the rename is atomic within a directory on APFS and
//! on Linux, so the target is either the old file or the new one and never
//! half of either.

use std::io;
use std::path::{Path, PathBuf};

/// Litor's own folder — preferences, recovery, anything not the user's.
///
/// Lifted out of `settings.rs`, which had the only copy, so that the recovery
/// files land beside the preferences rather than somewhere else a person has
/// to be told about.
pub fn support_dir() -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os("HOME")?);
    Some(if cfg!(target_os = "macos") {
        home.join("Library/Application Support/Litor")
    } else {
        match std::env::var_os("XDG_CONFIG_HOME") {
            Some(config) => PathBuf::from(config).join("litor"),
            None => home.join(".config/litor"),
        }
    })
}

/// Where an unsaved session is parked while it is still open.
pub fn recovery_dir() -> Option<PathBuf> {
    Some(support_dir()?.join("recovery"))
}

/// Write a file without ever leaving the target truncated.
///
/// The temporary carries this process's id, so two Litors saving the same path
/// at once cannot scribble on each other's half-written file — they race for
/// the rename instead, and a rename is a race with only one winner and no
/// casualties.
///
/// `sync_all` before the rename is the part that is easy to leave out and
/// costly to miss: without it the rename can reach the disk before the bytes
/// do, and a power cut leaves a file that exists and is empty.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    use std::io::Write;

    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(parent)?;

    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let temp = parent.join(format!(".{name}.tmp-{}", std::process::id()));

    let written = (|| -> io::Result<()> {
        let mut file = std::fs::File::create(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()
    })();
    if let Err(e) = written {
        let _ = std::fs::remove_file(&temp);
        return Err(e);
    }
    if let Err(e) = std::fs::rename(&temp, path) {
        let _ = std::fs::remove_file(&temp);
        return Err(e);
    }
    Ok(())
}

/// What a recovery snapshot says about the session that left it.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Recovered {
    /// The file the session was working on, when it had one.
    pub document: Option<String>,
    pub name: String,
    pub parts: usize,
    /// Seconds since the epoch.
    pub at: u64,
}

fn snapshot_path() -> Option<PathBuf> {
    Some(recovery_dir()?.join("autosave.litor"))
}

fn sidecar_path() -> Option<PathBuf> {
    Some(recovery_dir()?.join("autosave.json"))
}

/// Write the recovery snapshot.
///
/// **The file existing is the crash signal.** No journal, no "exited cleanly"
/// flag — a flag is exactly the thing a crash prevents you from writing, so a
/// missing one cannot be told from a crash. Every clean transition removes
/// this file; finding it at startup means the last session did not have one.
pub fn write_recovery(json: &str, about: &Recovered) -> io::Result<()> {
    let (Some(snapshot), Some(sidecar)) = (snapshot_path(), sidecar_path()) else {
        return Err(io::Error::other("no home directory"));
    };
    write_atomic(&snapshot, json.as_bytes())?;
    let note = serde_json::to_string(about).map_err(io::Error::other)?;
    write_atomic(&sidecar, note.as_bytes())
}

/// Forget the snapshot. Called on every clean transition.
pub fn clear_recovery() {
    for path in [snapshot_path(), sidecar_path()].into_iter().flatten() {
        let _ = std::fs::remove_file(path);
    }
}

/// What the last session left behind, if it left anything.
pub fn pending_recovery() -> Option<Recovered> {
    let (snapshot, sidecar) = (snapshot_path()?, sidecar_path()?);
    if !snapshot.is_file() {
        return None;
    }
    let text = std::fs::read_to_string(&sidecar).ok()?;
    serde_json::from_str(&text).ok()
}

/// The snapshot itself, for loading.
pub fn recovery_snapshot() -> Option<String> {
    std::fs::read_to_string(snapshot_path()?).ok()
}

/// Put the snapshot aside under a stamped name instead of deleting it.
///
/// The third answer to the recovery prompt. Without it, somebody who is not
/// ready to decide gets asked again at every launch for ever.
pub fn keep_recovery_for_later(keep: u32) -> io::Result<PathBuf> {
    let (Some(snapshot), Some(dir)) = (snapshot_path(), recovery_dir()) else {
        return Err(io::Error::other("no home directory"));
    };
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let kept = dir.join(format!("autosave-{stamp}.litor"));
    std::fs::rename(&snapshot, &kept)?;
    clear_recovery();
    prune_kept(&dir, keep);
    Ok(kept)
}

/// Keep only the newest `keep` stamped snapshots.
fn prune_kept(dir: &Path, keep: u32) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut kept: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("autosave-") && n.ends_with(".litor"))
        })
        .collect();
    // The names carry a timestamp, so sorting them sorts by age.
    kept.sort();
    let keep = keep.max(1) as usize;
    if kept.len() > keep {
        for old in &kept[..kept.len() - keep] {
            let _ = std::fs::remove_file(old);
        }
    }
}

/// Where a document's build log lives.
///
/// Beside the document, in a folder named after it: a build log is *about*
/// that project, and burying it in application support would mean copying a
/// model to another machine silently left its history behind.
pub fn log_dir(document: &Path) -> Option<PathBuf> {
    let stem = document.file_stem()?.to_string_lossy().into_owned();
    Some(document.parent()?.join(format!(".{stem}.litorlog")))
}

/// Append a record to a document's build log.
///
/// One JSON object per line. Appending a line is the one write that stays
/// correct if the process dies in the middle of it — the partial line is
/// dropped on read and every earlier record is untouched — which is more than
/// can be said for rewriting an array.
pub fn append_log(document: &Path, record: &str) -> io::Result<()> {
    use std::io::Write;
    let Some(dir) = log_dir(document) else {
        return Err(io::Error::other("no parent directory"));
    };
    std::fs::create_dir_all(&dir)?;
    let mut file =
        std::fs::OpenOptions::new().create(true).append(true).open(dir.join("log.jsonl"))?;
    writeln!(file, "{record}")?;
    file.sync_all()
}

/// Read a document's build log, newest last.
///
/// A line that will not parse is skipped rather than fatal: a log is a record
/// of work, and refusing to show any of it because the last write was cut
/// short would be the wrong trade.
pub fn read_log(document: &Path) -> Vec<String> {
    let Some(dir) = log_dir(document) else { return Vec::new() };
    let Ok(text) = std::fs::read_to_string(dir.join("log.jsonl")) else { return Vec::new() };
    text.lines().filter(|l| !l.trim().is_empty()).map(str::to_owned).collect()
}

/// Keep a whole snapshot of a project beside its log, named by its content,
/// and give back the name. The same snapshot twice is written once (PRD §46).
pub fn write_object(document: &Path, bytes: &[u8]) -> io::Result<String> {
    let Some(dir) = log_dir(document) else {
        return Err(io::Error::other("no parent directory"));
    };
    let name = litor_build::revision::content_name(bytes);
    let path = dir.join("objects").join(format!("{name}.json"));
    if !path.exists() {
        write_atomic(&path, bytes)?;
    }
    Ok(name)
}

/// Read a snapshot back by its name.
pub fn read_object(document: &Path, name: &str) -> io::Result<String> {
    let Some(dir) = log_dir(document) else {
        return Err(io::Error::other("no parent directory"));
    };
    // A name is hex and a length; anything else is not one of ours.
    if !name.chars().all(|c| c.is_ascii_hexdigit() || c == '-') {
        return Err(io::Error::other("not a snapshot name"));
    }
    std::fs::read_to_string(dir.join("objects").join(format!("{name}.json")))
}

/// Put a thumbnail beside the log and give back the name to record.
pub fn write_log_thumbnail(document: &Path, revision: u64, png: &[u8]) -> io::Result<String> {
    let Some(dir) = log_dir(document) else {
        return Err(io::Error::other("no parent directory"));
    };
    let name = format!("{revision:06}.png");
    write_atomic(&dir.join("thumbs").join(&name), png)?;
    Ok(format!("thumbs/{name}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("litor-storage-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn a_snapshot_is_stored_once_and_read_back_by_name() {
        let doc = scratch("objects").join("model.litor");
        let a = write_object(&doc, b"{\"parts\":[]}").expect("writes");
        let b = write_object(&doc, b"{\"parts\":[]}").expect("writes again");
        assert_eq!(a, b, "same content, same name");
        let objects = log_dir(&doc).unwrap().join("objects");
        assert_eq!(std::fs::read_dir(&objects).unwrap().count(), 1, "stored once");
        assert_eq!(read_object(&doc, &a).unwrap(), "{\"parts\":[]}");
        assert!(read_object(&doc, "../../secret").is_err(), "a name cannot walk out");
        let _ = std::fs::remove_dir_all(scratch("objects"));
    }

    #[test]
    fn it_writes_the_bytes() {
        let path = scratch("write").join("a/b/model.litor");
        write_atomic(&path, b"hello").expect("writes");
        assert_eq!(std::fs::read(&path).expect("reads"), b"hello");
        let _ = std::fs::remove_dir_all(scratch("write"));
    }

    #[test]
    fn it_replaces_an_existing_file_whole() {
        let dir = scratch("replace");
        let path = dir.join("model.litor");
        write_atomic(&path, b"first").expect("writes");
        write_atomic(&path, b"second").expect("writes");
        assert_eq!(std::fs::read(&path).expect("reads"), b"second");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn it_leaves_no_temporary_behind() {
        // The whole point is that nothing but the target survives the write —
        // a stray `.model.litor.tmp-1234` beside somebody's project is litter
        // they would have to understand.
        let dir = scratch("tidy");
        let path = dir.join("model.litor");
        write_atomic(&path, b"x").expect("writes");
        let left: Vec<_> = std::fs::read_dir(&dir)
            .expect("reads")
            .filter_map(Result::ok)
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(left, vec!["model.litor".to_owned()], "{left:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_failed_write_leaves_the_old_file_alone() {
        // A directory where the file should be: `File::create` fails, and the
        // previous contents of the real target must be untouched.
        let dir = scratch("failure");
        let good = dir.join("model.litor");
        write_atomic(&good, b"precious").expect("writes");
        let blocked = dir.join("blocked");
        std::fs::create_dir_all(&blocked).expect("makes a directory in the way");
        assert!(write_atomic(&blocked, b"nope").is_err());
        assert_eq!(std::fs::read(&good).expect("reads"), b"precious");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
