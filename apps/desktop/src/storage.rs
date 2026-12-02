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

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};

use crate::i18n::Platform;

/// Litor's own folder — preferences, recovery, anything not the user's.
///
/// Lifted out of `settings.rs`, which had the only copy, so that the recovery
/// files land beside the preferences rather than somewhere else a person has
/// to be told about.
///
/// - macOS: `~/Library/Application Support/Litor`
/// - Windows: `%APPDATA%\Litor`, or `%USERPROFILE%\AppData\Roaming\Litor`
///   when `APPDATA` is not set
/// - Linux and the rest: `$XDG_CONFIG_HOME/litor`, or `~/.config/litor`
pub fn support_dir() -> Option<PathBuf> {
    support_dir_in(Platform::host(), &env)
}

/// What the process environment says, as [`support_dir_in`] and
/// [`home_dir_in`] ask for it.
fn env(key: &str) -> Option<OsString> {
    std::env::var_os(key).filter(|v| !v.is_empty())
}

/// [`support_dir`] on `os`, reading the environment through `env`, so a test
/// can hand in a Windows one on any machine.
pub fn support_dir_in(os: Platform, env: &dyn Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    match os {
        Platform::Mac => Some(home_dir_in(os, env)?.join("Library/Application Support/Litor")),
        Platform::Windows => match env("APPDATA") {
            Some(roaming) => Some(PathBuf::from(roaming).join("Litor")),
            None => Some(home_dir_in(os, env)?.join("AppData").join("Roaming").join("Litor")),
        },
        Platform::Linux => match env("XDG_CONFIG_HOME") {
            Some(config) => Some(PathBuf::from(config).join("litor")),
            None => Some(home_dir_in(os, env)?.join(".config/litor")),
        },
    }
}

/// Where Litor keeps what it downloads: large, the machine's own, and
/// nothing a person edits — the LDraw library Litor fetched for itself
/// (`library_update.rs`). On Windows the local profile, not the roaming one
/// `support_dir` is in: a 600 MB library has no business following someone
/// from machine to machine.
///
/// - macOS: `~/Library/Application Support/Litor`, beside the preferences
/// - Windows: `%LOCALAPPDATA%\Litor`, or `%USERPROFILE%\AppData\Local\Litor`
/// - Linux and the rest: `$XDG_DATA_HOME/litor`, or `~/.local/share/litor`
pub fn data_dir() -> Option<PathBuf> {
    data_dir_in(Platform::host(), &env)
}

pub fn data_dir_in(os: Platform, env: &dyn Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    match os {
        Platform::Mac => support_dir_in(os, env),
        Platform::Windows => match env("LOCALAPPDATA") {
            Some(local) => Some(PathBuf::from(local).join("Litor")),
            None => Some(home_dir_in(os, env)?.join("AppData").join("Local").join("Litor")),
        },
        Platform::Linux => match env("XDG_DATA_HOME") {
            Some(data) => Some(PathBuf::from(data).join("litor")),
            None => Some(home_dir_in(os, env)?.join(".local/share/litor")),
        },
    }
}

/// The person's home folder: `HOME`, or on Windows — which seldom sets
/// `HOME` — `USERPROFILE`, then `HOMEDRIVE` with `HOMEPATH`.
pub fn home_dir() -> Option<PathBuf> {
    home_dir_in(Platform::host(), &env)
}

pub fn home_dir_in(os: Platform, env: &dyn Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    if os != Platform::Windows {
        return env("HOME").map(PathBuf::from);
    }
    // USERPROFILE first: a `HOME` on Windows is usually a Unix shell's
    // (`/c/Users/someone`), which no Windows program can open.
    if let Some(profile) = env("USERPROFILE") {
        return Some(PathBuf::from(profile));
    }
    if let (Some(drive), Some(path)) = (env("HOMEDRIVE"), env("HOMEPATH")) {
        let mut joined = drive;
        joined.push(path);
        return Some(PathBuf::from(joined));
    }
    env("HOME").map(PathBuf::from)
}

/// A path as a person reads it, with the home folder written `~`:
/// `~/Models/x.litor`, `~\Models\x.litor` on Windows.
pub fn tilde(path: &str) -> String {
    let home = home_dir().map(|h| h.to_string_lossy().into_owned());
    crate::ui::home::short_path(path, home.as_deref())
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
    sync_dir(parent);
    Ok(())
}

/// Make a rename in `dir` durable.
///
/// The rename is atomic, but on its own it lives in the directory's cache: a
/// power cut straight after can come back with the directory still naming
/// the old file. Syncing the directory is what puts the new name on the
/// disk. Best effort: a filesystem that cannot sync a directory has already
/// done what it can.
///
/// Windows has no handle on a directory that `File` can sync (it needs
/// `FILE_FLAG_BACKUP_SEMANTICS`), and NTFS journals a rename itself, so
/// there is nothing to do there.
fn sync_dir(dir: &Path) {
    #[cfg(unix)]
    if let Ok(handle) = std::fs::File::open(if dir.as_os_str().is_empty() { Path::new(".") } else { dir }) {
        let _ = handle.sync_all();
    }
    #[cfg(not(unix))]
    let _ = dir;
}

/// Where the version of a project before the last save is kept: beside it,
/// hidden, as `.model.litor.bak`.
///
/// One generation, beside the file rather than in application support, for
/// the reason the build log is (see [`log_dir`]): it belongs to that project,
/// and copying the folder should copy it too. Hidden because it is not
/// something to open by hand; Open offers it when the project itself will
/// not read.
pub fn backup_path(path: &Path) -> Option<PathBuf> {
    let name = path.file_name()?.to_string_lossy().into_owned();
    Some(path.parent().unwrap_or_else(|| Path::new(".")).join(format!(".{name}.bak")))
}

/// How old a temporary must be before a save takes it for a crash's.
///
/// A write in progress takes moments; anything older was left by a session
/// that died between writing it and renaming it.
const STALE_TEMP: std::time::Duration = std::time::Duration::from_secs(10 * 60);

/// Save a project: keep the version it replaces as its backup, then write it
/// with [`write_atomic`].
///
/// The backup is written atomically too, and before the project is touched,
/// so a crash at any moment leaves both whole: before the backup's rename,
/// the old backup and the old project; after it, the old project twice;
/// after the project's rename, the new project with the old one as its
/// backup.
pub fn save_document(path: &Path, bytes: &[u8]) -> io::Result<()> {
    sweep_temps(path, STALE_TEMP);
    if let Some(backup) = backup_path(path) {
        sweep_temps(&backup, STALE_TEMP);
    }
    // A backup that cannot be written does not stop the save: the save is
    // what was asked for, and a disk too full for the one fails the other.
    let _ = keep_backup(path, bytes);
    write_atomic(path, bytes)
}

/// Copy what is at `path` to its backup, when it is worth keeping. Returns
/// whether it did.
///
/// Not worth keeping: nothing there yet, an empty file, the same bytes about
/// to be written (the backup would become a second copy of the save and the
/// version before it would be lost), and a file that is not even JSON — a
/// damaged project must never push a good backup out of the way. That last
/// rule is what makes "open the backup, then save" safe over a broken file.
fn keep_backup(path: &Path, next: &[u8]) -> io::Result<bool> {
    let Ok(old) = std::fs::read(path) else { return Ok(false) };
    if old.is_empty() || old == next || serde_json::from_slice::<serde::de::IgnoredAny>(&old).is_err() {
        return Ok(false);
    }
    let backup = backup_path(path).ok_or_else(|| io::Error::other("no file name"))?;
    write_atomic(&backup, &old)?;
    Ok(true)
}

/// Remove what a crash left of [`write_atomic`]'s temporaries for `path`:
/// `.model.litor.tmp-<pid>` older than `older_than`. Returns how many.
///
/// Nothing ever reads one — Open goes by the real name — so a leftover is
/// litter, not a hazard. A young one may be another Litor's write in
/// progress, and is left alone.
pub fn sweep_temps(path: &Path, older_than: std::time::Duration) -> usize {
    let Some(name) = path.file_name() else { return 0 };
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| Path::new("."));
    let prefix = format!(".{}.tmp-", name.to_string_lossy());
    let Ok(entries) = std::fs::read_dir(parent) else { return 0 };
    let now = std::time::SystemTime::now();
    let mut swept = 0;
    for entry in entries.filter_map(Result::ok) {
        if !entry.file_name().to_string_lossy().starts_with(&prefix) {
            continue;
        }
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|at| now.duration_since(at).ok())
            .is_some_and(|age| age >= older_than);
        if old && std::fs::remove_file(entry.path()).is_ok() {
            swept += 1;
        }
    }
    swept
}

/// Somewhere else a project that will not open can be had from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fallback {
    /// The version before the last save, from [`backup_path`].
    Backup { path: PathBuf, at: u64 },
    /// The recovery copy a session that did not end cleanly left of this
    /// very project.
    Autosave { path: PathBuf, at: u64 },
}

impl Fallback {
    pub fn path(&self) -> &Path {
        match self {
            Self::Backup { path, .. } | Self::Autosave { path, .. } => path,
        }
    }

    /// When the copy was written, in seconds since the epoch.
    pub fn at(&self) -> u64 {
        match self {
            Self::Backup { at, .. } | Self::Autosave { at, .. } => *at,
        }
    }
}

/// What a project that will not read can be recovered from, newest first.
///
/// Only copies that are at least JSON are offered; whether one opens as a
/// project is for the opening to say.
pub fn fallbacks_for(document: &Path) -> Vec<Fallback> {
    fallbacks_in(document, recovery_dir().as_deref())
}

fn fallbacks_in(document: &Path, recovery: Option<&Path>) -> Vec<Fallback> {
    let readable =
        |path: &Path| std::fs::read(path).is_ok_and(|b| serde_json::from_slice::<serde::de::IgnoredAny>(&b).is_ok());
    let written = |path: &Path| {
        std::fs::metadata(path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_secs())
    };
    let mut out = Vec::new();
    if let Some(backup) = backup_path(document)
        && readable(&backup)
    {
        out.push(Fallback::Backup { at: written(&backup), path: backup });
    }
    if let Some(dir) = recovery {
        let (snapshot, note) = (dir.join("pending.litor"), dir.join("pending.json"));
        let about: Option<Recovered> =
            std::fs::read_to_string(&note).ok().and_then(|text| serde_json::from_str(&text).ok());
        let key = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        if let Some(about) = about
            && about.document.as_deref().is_some_and(|named| key(Path::new(named)) == key(document))
            && readable(&snapshot)
        {
            out.push(Fallback::Autosave { at: about.at, path: snapshot });
        }
    }
    out.sort_by_key(|f| std::cmp::Reverse(f.at()));
    out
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

/// Forget this session's snapshot. Called on every clean transition.
///
/// Only this session's: an offer from a session that crashed earlier has been
/// moved aside by [`pending_recovery`] and waits for its own answer.
pub fn clear_recovery() {
    for path in [snapshot_path(), sidecar_path()].into_iter().flatten() {
        let _ = std::fs::remove_file(path);
    }
}

/// What the last session left behind, if it left anything.
///
/// **Called once, at startup, and it claims what it finds.** The snapshot is
/// renamed to `pending.*`, so nothing this session does — a save, a new
/// model, quitting — can clear it before the builder has answered. Home
/// offers it as a quiet card until it is restored or discarded, and an offer
/// nobody answered is offered again at the next launch. A second crash before
/// then puts the older offer aside under a stamped name rather than over it.
pub fn pending_recovery() -> Option<Recovered> {
    claim_in(&recovery_dir()?, 10)
}

fn claim_in(dir: &Path, keep: u32) -> Option<Recovered> {
    let (snapshot, sidecar) = (dir.join("autosave.litor"), dir.join("autosave.json"));
    let (pending, note) = (dir.join("pending.litor"), dir.join("pending.json"));
    if snapshot.is_file() {
        if pending.is_file() {
            let _ = stamp_aside(dir, &pending, keep);
            let _ = std::fs::remove_file(&note);
        }
        if std::fs::rename(&snapshot, &pending).is_ok() {
            let _ = std::fs::rename(&sidecar, &note);
        }
    }
    if !pending.is_file() {
        return None;
    }
    let text = std::fs::read_to_string(&note).ok()?;
    serde_json::from_str(&text).ok()
}

/// The claimed snapshot itself, for loading.
pub fn recovery_snapshot() -> Option<String> {
    std::fs::read_to_string(recovery_dir()?.join("pending.litor")).ok()
}

/// The offer is answered. The snapshot is put aside under a stamped name,
/// not deleted — only the newest `keep` of those are kept — so a Discard
/// clicked by mistake is a file to find rather than work lost.
pub fn discard_recovery(keep: u32) -> io::Result<PathBuf> {
    let dir = recovery_dir().ok_or_else(|| io::Error::other("no home directory"))?;
    discard_in(&dir, keep)
}

fn discard_in(dir: &Path, keep: u32) -> io::Result<PathBuf> {
    let kept = stamp_aside(dir, &dir.join("pending.litor"), keep);
    let _ = std::fs::remove_file(dir.join("pending.json"));
    kept
}

/// The offer is answered by opening it: nothing to keep.
pub fn forget_recovery() {
    if let Some(dir) = recovery_dir() {
        for name in ["pending.litor", "pending.json"] {
            let _ = std::fs::remove_file(dir.join(name));
        }
    }
}

/// Move a snapshot aside under a stamped name, keeping the newest `keep`.
fn stamp_aside(dir: &Path, snapshot: &Path, keep: u32) -> io::Result<PathBuf> {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let kept = dir.join(format!("autosave-{stamp}.litor"));
    std::fs::rename(snapshot, &kept)?;
    prune_kept(dir, keep);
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

// ---------------------------------------------------------------------------
// recent files
// ---------------------------------------------------------------------------

/// What last happened to a recent file, for the "Saved 2h ago" line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, Default)]
pub enum Touch {
    #[default]
    Opened,
    Saved,
    Imported,
}

/// One file Home offers to pick up again.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RecentFile {
    pub path: String,
    /// The name without its extension, as the row prints it.
    pub name: String,
    /// The extension, lower case and without the dot: `litor`, `io`, `ldr`,
    /// `mpd`.
    pub kind: String,
    /// Seconds since the epoch.
    pub at: u64,
    #[serde(default)]
    pub touch: Touch,
    /// The model file a project was first imported from, when it was.
    #[serde(default)]
    pub imported_from: Option<String>,
}

/// The files Home lists under Recent, newest first.
///
/// Kept in its own file beside the preferences rather than inside them: the
/// list changes on every open and save, and a preferences file rewritten that
/// often is a preferences file one crash away from being lost.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct RecentFiles {
    pub files: Vec<RecentFile>,
}

impl RecentFiles {
    /// How many are kept. Home shows five; Show all shows the rest.
    pub const LIMIT: usize = 30;

    pub fn path() -> Option<PathBuf> {
        Some(support_dir()?.join("recent.json"))
    }

    /// The list as saved, or an empty one. A list that will not read is not
    /// worth a complaint: it is a convenience, and it refills itself.
    pub fn load() -> Self {
        Self::path().map(|p| Self::load_from(&p)).unwrap_or_default()
    }

    pub fn load_from(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) -> io::Result<()> {
        let path = Self::path().ok_or_else(|| io::Error::other("no home directory"))?;
        self.save_to(&path)
    }

    pub fn save_to(&self, path: &Path) -> io::Result<()> {
        let json = serde_json::to_string_pretty(self).map_err(io::Error::other)?;
        write_atomic(path, json.as_bytes())
    }

    /// The form a path is compared in: absolute and with links resolved when
    /// the file is there, as given when it is not.
    fn key(path: &Path) -> PathBuf {
        std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
    }

    /// Put a file at the top of the list, once.
    pub fn touch(&mut self, path: &Path, touch: Touch, at: u64) {
        let key = Self::key(path);
        let shown = key.display().to_string();
        let previous = self.files.iter().position(|f| f.path == shown).map(|i| self.files.remove(i));
        let name = key
            .file_stem()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| shown.clone());
        let kind = key
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        self.files.insert(
            0,
            RecentFile {
                path: shown,
                name,
                kind,
                at,
                touch,
                imported_from: previous.and_then(|p| p.imported_from),
            },
        );
        self.files.truncate(Self::LIMIT);
    }

    /// Note which model a project started as.
    pub fn set_imported_from(&mut self, path: &Path, from: &Path) {
        let shown = Self::key(path).display().to_string();
        if let Some(entry) = self.files.iter_mut().find(|f| f.path == shown) {
            entry.imported_from = from.file_name().map(|n| n.to_string_lossy().into_owned());
        }
    }

    /// Take a file off the list. The file itself is not touched.
    pub fn remove(&mut self, path: &str) -> bool {
        let before = self.files.len();
        self.files.retain(|f| f.path != path);
        self.files.len() != before
    }

    /// A file that moved: the row follows it rather than becoming a second
    /// row for the same model.
    pub fn relocate(&mut self, old: &str, new: &Path, at: u64) {
        let imported_from = self.files.iter().find(|f| f.path == old).and_then(|f| f.imported_from.clone());
        self.remove(old);
        self.touch(new, Touch::Opened, at);
        if let Some(first) = self.files.first_mut()
            && first.imported_from.is_none()
        {
            first.imported_from = imported_from;
        }
    }
}

/// Whether a recent file can be opened, and if not, why.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reach {
    Ready,
    /// Nothing at that path any more.
    Missing,
    /// There, but this user may not read it.
    NoPermission,
    /// On a drive that is not connected.
    DriveMissing,
}

/// Whether macOS asks the person's permission before Litor looks at `path`:
/// Documents, Desktop and Downloads, iCloud Drive, and drives (`/Volumes`).
/// Even a `stat` or an `open` of a file in them can put "Litor would like to
/// access files in your Documents folder" on screen, so nothing Litor does on
/// its own (at launch, on Home, in a frame) looks there: it waits until the
/// person does something with that file or folder. False on the other
/// systems, which do not ask.
pub fn is_protected(path: &Path) -> bool {
    // The home as written and as the disk spells it: a recent file's path is
    // stored with its links resolved (`/private/var/...`), `HOME` as set.
    static HOMES: std::sync::OnceLock<Vec<PathBuf>> = std::sync::OnceLock::new();
    let homes = HOMES.get_or_init(|| {
        let home = home_dir();
        let resolved = home.as_deref().and_then(|h| std::fs::canonicalize(h).ok());
        home.into_iter().chain(resolved).collect()
    });
    let os = Platform::host();
    homes.iter().any(|home| is_protected_in(os, Some(home), path)) || is_protected_in(os, None, path)
}

/// [`is_protected`] on `os` with `home` as the home folder, for tests.
pub fn is_protected_in(os: Platform, home: Option<&Path>, path: &Path) -> bool {
    if os != Platform::Mac {
        return false;
    }
    // The file system is case-insensitive, so `~/documents/x` is Documents.
    let within = |dir: &Path| {
        let (dir, path) = (dir.to_string_lossy().to_lowercase(), path.to_string_lossy().to_lowercase());
        let dir = dir.trim_end_matches('/');
        path == dir || path.strip_prefix(dir).is_some_and(|rest| rest.starts_with('/'))
    };
    if within(Path::new("/Volumes")) {
        return true;
    }
    let Some(home) = home else { return false };
    ["Documents", "Desktop", "Downloads", "Library/Mobile Documents", "Library/CloudStorage"]
        .iter()
        .any(|folder| within(&home.join(folder)))
}

static PROBES: std::sync::Mutex<Option<Vec<PathBuf>>> = std::sync::Mutex::new(None);

/// Start (or stop) writing down every path Litor looks at on its own account
/// — a recent file's `open`, a document's modified time — for a test to read
/// with [`probed`]. Off by default; a lock and a push per look when on.
#[doc(hidden)]
pub fn record_probes(on: bool) {
    if let Ok(mut log) = PROBES.lock() {
        *log = on.then(Vec::new);
    }
}

/// The paths looked at since [`record_probes`] turned the log on.
#[doc(hidden)]
pub fn probed() -> Vec<PathBuf> {
    PROBES.lock().ok().and_then(|log| log.clone()).unwrap_or_default()
}

/// Note a look at `path`, when a test is listening.
pub(crate) fn note_probe(path: &Path) {
    if let Ok(mut log) = PROBES.lock()
        && let Some(log) = log.as_mut()
    {
        log.push(path.to_path_buf());
    }
}

/// Ask the disk about a recent file. One `open` — cheap enough for a list.
///
/// Not for a file in a folder macOS guards ([`is_protected`]) unless the
/// person has already done something with it: see `Home`.
pub fn reach(path: &Path) -> Reach {
    note_probe(path);
    match std::fs::File::open(path) {
        Ok(_) => Reach::Ready,
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => Reach::NoPermission,
        Err(_) => {
            // `/Volumes/<drive>/…` with no `/Volumes/<drive>`: the file is
            // probably fine, the drive is just not here.
            let mut parts = path.components();
            let on_volume = matches!(
                (parts.next(), parts.next(), parts.next()),
                (Some(std::path::Component::RootDir), Some(v), Some(_)) if v.as_os_str() == "Volumes"
            );
            let drive: PathBuf = path.components().take(3).collect();
            // Windows: `E:\…` with no `E:\` — a USB stick that is out. (A
            // prefix only ever parses on Windows.)
            let letter: PathBuf = path.components().take(2).collect();
            let on_letter = matches!(path.components().next(), Some(std::path::Component::Prefix(_)));
            if (on_volume && !drive.exists()) || (on_letter && !letter.exists()) {
                Reach::DriveMissing
            } else {
                Reach::Missing
            }
        }
    }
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
    fn macos_guards_documents_desktop_downloads_icloud_and_drives() {
        let home = Path::new("/Users/mira");
        let guarded = |p: &str| is_protected_in(Platform::Mac, Some(home), Path::new(p));
        assert!(guarded("/Users/mira/Documents"));
        assert!(guarded("/Users/mira/Documents/Models/x.litor"));
        assert!(guarded("/Users/mira/documents/x.litor"), "the disk ignores case");
        assert!(guarded("/Users/mira/Desktop/x.litor"));
        assert!(guarded("/Users/mira/Downloads/x.litor"));
        assert!(guarded("/Users/mira/Library/Mobile Documents/com~apple~CloudDocs/x.litor"));
        assert!(guarded("/Volumes/Backup/x.litor"));
        assert!(!guarded("/Users/mira/Models/x.litor"));
        assert!(!guarded("/Users/mira/Documents2/x.litor"), "a name that only starts the same");
        assert!(!guarded("/Users/mira/Library/Application Support/Litor/settings.json"));
        assert!(!guarded("/Users/mira/ldraw/parts/3001.dat"));
        assert!(!guarded("/Users/mira/Pictures/Litor/a.png"));
        for os in [Platform::Windows, Platform::Linux] {
            assert!(!is_protected_in(os, Some(home), Path::new("/Users/mira/Documents/x")), "only the Mac asks");
        }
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

    fn names(dir: &Path) -> Vec<String> {
        let mut out: Vec<String> = std::fs::read_dir(dir)
            .expect("reads")
            .filter_map(Result::ok)
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        out.sort();
        out
    }

    /// Age a file, as a crash an hour ago would have left it.
    fn age(path: &Path) {
        let then = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
        std::fs::File::options().write(true).open(path).expect("opens").set_modified(then).expect("ages");
    }

    #[test]
    fn a_save_keeps_the_version_it_replaces() {
        let dir = scratch("backup");
        let path = dir.join("model.litor");
        let backup = backup_path(&path).unwrap();
        assert_eq!(backup, dir.join(".model.litor.bak"));
        save_document(&path, b"{\"v\":1}").expect("saves");
        assert!(!backup.exists(), "nothing was there to keep");
        save_document(&path, b"{\"v\":2}").expect("saves");
        assert_eq!(std::fs::read(&backup).unwrap(), b"{\"v\":1}");
        // The same bytes again: the backup stays the version before.
        save_document(&path, b"{\"v\":2}").expect("saves");
        assert_eq!(std::fs::read(&backup).unwrap(), b"{\"v\":1}");
        // A damaged project never pushes a good backup out of the way.
        write_atomic(&path, b"{\"v\":2, trunc").expect("damages");
        save_document(&path, b"{\"v\":3}").expect("saves");
        assert_eq!(std::fs::read(&backup).unwrap(), b"{\"v\":1}");
        assert_eq!(std::fs::read(&path).unwrap(), b"{\"v\":3}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_crash_mid_save_leaves_the_last_good_file_and_its_backup() {
        let dir = scratch("crash-save");
        let path = dir.join("model.litor");
        save_document(&path, b"{\"v\":1}").expect("saves");
        save_document(&path, b"{\"v\":2}").expect("saves");

        // The process dies inside the third save: once while writing the
        // backup's temporary, once while writing the project's, and neither
        // rename happens. That is the state a kill -9 or a power cut at the
        // worst moment leaves.
        let half = &b"{\"v\":3, \"parts\": [1, 2"[..];
        let dead = 424_242;
        let project_temp = dir.join(format!(".model.litor.tmp-{dead}"));
        let backup_temp = dir.join(format!("..model.litor.bak.tmp-{dead}"));
        std::fs::write(&project_temp, half).unwrap();
        std::fs::write(&backup_temp, b"{\"v\"").unwrap();

        // What is on disk under the real names is whole.
        assert_eq!(std::fs::read(&path).unwrap(), b"{\"v\":2}", "the last good save");
        assert_eq!(std::fs::read(backup_path(&path).unwrap()).unwrap(), b"{\"v\":1}", "and the one before");
        let offered = fallbacks_in(&path, None);
        assert_eq!(offered.len(), 1, "{offered:?}");
        assert!(matches!(&offered[0], Fallback::Backup { path: p, .. } if *p == dir.join(".model.litor.bak")));

        // A young temporary may be another Litor's write: left alone.
        assert_eq!(sweep_temps(&path, STALE_TEMP), 0);
        assert!(project_temp.exists());
        // Old ones are a crash's, and the next save clears them.
        age(&project_temp);
        age(&backup_temp);
        save_document(&path, b"{\"v\":3}").expect("saves");
        assert_eq!(names(&dir), vec![".model.litor.bak".to_owned(), "model.litor".to_owned()]);
        assert_eq!(std::fs::read(&path).unwrap(), b"{\"v\":3}");
        assert_eq!(std::fs::read(backup_path(&path).unwrap()).unwrap(), b"{\"v\":2}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_broken_project_is_offered_its_backup_and_its_own_autosave() {
        let dir = scratch("fallbacks");
        let recovery = dir.join("recovery");
        let path = dir.join("model.litor");
        save_document(&path, b"{\"v\":1}").expect("saves");
        save_document(&path, b"{\"v\":2}").expect("saves");
        write_atomic(&path, b"not json").expect("damages");

        // An autosave of a different project is not offered.
        let about = |doc: &Path, at| Recovered { document: Some(doc.display().to_string()), name: "m".into(), parts: 1, at };
        let note = |r: &Recovered| serde_json::to_string(r).unwrap();
        write_atomic(&recovery.join("pending.litor"), b"{\"v\":9}").unwrap();
        write_atomic(&recovery.join("pending.json"), note(&about(&dir.join("other.litor"), 5)).as_bytes()).unwrap();
        assert_eq!(fallbacks_in(&path, Some(&recovery)).len(), 1);

        // This one's is, newest first.
        let later = u64::MAX / 2;
        write_atomic(&recovery.join("pending.json"), note(&about(&path, later)).as_bytes()).unwrap();
        let offered = fallbacks_in(&path, Some(&recovery));
        assert_eq!(offered.len(), 2, "{offered:?}");
        assert_eq!(offered[0], Fallback::Autosave { path: recovery.join("pending.litor"), at: later });
        assert!(matches!(offered[1], Fallback::Backup { .. }));

        // A backup that is not even JSON is not offered.
        write_atomic(&backup_path(&path).unwrap(), b"{").unwrap();
        assert_eq!(fallbacks_in(&path, Some(&recovery)).len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn crash(dir: &Path, name: &str) {
        let about = Recovered { document: None, name: name.into(), parts: 3, at: 7 };
        write_atomic(&dir.join("autosave.litor"), name.as_bytes()).expect("writes");
        write_atomic(&dir.join("autosave.json"), serde_json::to_string(&about).unwrap().as_bytes())
            .expect("writes");
    }

    fn kept(dir: &Path) -> usize {
        std::fs::read_dir(dir)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|e| e.file_name().to_string_lossy().starts_with("autosave-"))
            .count()
    }

    #[test]
    fn a_recovery_offer_outlives_this_sessions_clean_up() {
        let dir = scratch("recovery-claim");
        assert!(claim_in(&dir, 10).is_none(), "nothing left behind, nothing offered");
        crash(&dir, "first");
        assert_eq!(claim_in(&dir, 10).expect("offered").name, "first");
        // Where a save's clean-up would have taken it, it is gone.
        assert!(!dir.join("autosave.litor").exists());
        assert_eq!(std::fs::read_to_string(dir.join("pending.litor")).unwrap(), "first");
        // Not answered: offered again next time.
        assert_eq!(claim_in(&dir, 10).expect("still offered").name, "first");
        // A second crash: the newer is offered, the older is put aside.
        crash(&dir, "second");
        assert_eq!(claim_in(&dir, 10).expect("offered").name, "second");
        assert_eq!(kept(&dir), 1, "the first offer was put aside, not overwritten");
        // Discarded: no longer offered, but still on disk.
        discard_in(&dir, 10).expect("puts it aside");
        assert!(claim_in(&dir, 10).is_none(), "answered, so no longer offered");
        assert_eq!(kept(&dir), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_recent_list_survives_a_round_trip() {
        let dir = scratch("recent-trip");
        let model = dir.join("Clockwork Dragon.litor");
        write_atomic(&model, b"{}").expect("writes");
        let mut list = RecentFiles::default();
        list.touch(&model, Touch::Saved, 100);
        list.touch(&dir.join("gone/spider.io"), Touch::Imported, 50);
        let file = dir.join("recent.json");
        list.save_to(&file).expect("saves");
        let back = RecentFiles::load_from(&file);
        assert_eq!(back, list);
        assert_eq!(back.files[0].name, "spider");
        assert_eq!(back.files[0].kind, "io");
        assert_eq!(back.files[1].name, "Clockwork Dragon");
        assert_eq!(back.files[1].kind, "litor");
        assert_eq!(back.files[1].touch, Touch::Saved);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_missing_or_broken_recent_list_is_an_empty_one() {
        let dir = scratch("recent-broken");
        assert!(RecentFiles::load_from(&dir.join("nothing.json")).files.is_empty());
        let file = dir.join("recent.json");
        write_atomic(&file, b"{ not json").expect("writes");
        assert!(RecentFiles::load_from(&file).files.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_opened_twice_is_one_row_at_the_top() {
        let dir = scratch("recent-dedupe");
        let a = dir.join("a.litor");
        let b = dir.join("b.ldr");
        write_atomic(&a, b"{}").expect("writes");
        write_atomic(&b, b"0").expect("writes");
        let mut list = RecentFiles::default();
        list.touch(&a, Touch::Opened, 1);
        list.touch(&b, Touch::Imported, 2);
        // The same file by another spelling of its path.
        std::fs::create_dir_all(dir.join("sub")).expect("makes a folder");
        list.touch(&dir.join("sub/../a.litor"), Touch::Saved, 3);
        assert_eq!(list.files.len(), 2, "{:?}", list.files);
        assert_eq!(list.files[0].name, "a");
        assert_eq!(list.files[0].at, 3);
        assert_eq!(list.files[0].touch, Touch::Saved);
        assert_eq!(list.files[1].name, "b");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_recent_list_keeps_only_the_newest() {
        let mut list = RecentFiles::default();
        for n in 0..(RecentFiles::LIMIT + 5) {
            list.touch(Path::new(&format!("/nowhere/m{n}.litor")), Touch::Opened, n as u64);
        }
        assert_eq!(list.files.len(), RecentFiles::LIMIT);
        assert_eq!(list.files[0].name, format!("m{}", RecentFiles::LIMIT + 4));
    }

    #[test]
    fn removing_and_relocating_keep_one_row_per_model() {
        let mut list = RecentFiles::default();
        list.touch(Path::new("/nowhere/old/turtle.litor"), Touch::Saved, 1);
        list.set_imported_from(Path::new("/nowhere/old/turtle.litor"), Path::new("/x/boiler_turtle.mpd"));
        list.touch(Path::new("/nowhere/other.litor"), Touch::Saved, 2);
        list.relocate("/nowhere/old/turtle.litor", Path::new("/nowhere/new/turtle.litor"), 3);
        assert_eq!(list.files.len(), 2);
        assert_eq!(list.files[0].path, "/nowhere/new/turtle.litor");
        assert_eq!(list.files[0].imported_from.as_deref(), Some("boiler_turtle.mpd"));
        assert!(list.remove("/nowhere/other.litor"));
        assert!(!list.remove("/nowhere/other.litor"), "already gone");
        assert_eq!(list.files.len(), 1);
    }

    /// An environment of exactly these variables.
    fn fake(vars: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<OsString> {
        move |key| vars.iter().find(|(k, _)| *k == key).map(|(_, v)| OsString::from(v))
    }

    #[test]
    fn preferences_live_where_each_platform_keeps_them() {
        let mac = fake(&[("HOME", "/Users/a")]);
        assert_eq!(
            support_dir_in(Platform::Mac, &mac),
            Some(PathBuf::from("/Users/a").join("Library/Application Support/Litor"))
        );
        let linux = fake(&[("HOME", "/home/a")]);
        assert_eq!(support_dir_in(Platform::Linux, &linux), Some(PathBuf::from("/home/a/.config/litor")));
        let xdg = fake(&[("HOME", "/home/a"), ("XDG_CONFIG_HOME", "/cfg")]);
        assert_eq!(support_dir_in(Platform::Linux, &xdg), Some(PathBuf::from("/cfg/litor")));

        // Windows: APPDATA, with no HOME in sight.
        let windows = fake(&[("APPDATA", r"C:\Users\a\AppData\Roaming"), ("USERPROFILE", r"C:\Users\a")]);
        assert_eq!(
            support_dir_in(Platform::Windows, &windows),
            Some(PathBuf::from(r"C:\Users\a\AppData\Roaming").join("Litor"))
        );
        // No APPDATA: the roaming folder under the profile.
        let profile = fake(&[("USERPROFILE", r"C:\Users\a")]);
        assert_eq!(
            support_dir_in(Platform::Windows, &profile),
            Some(PathBuf::from(r"C:\Users\a").join("AppData").join("Roaming").join("Litor"))
        );
        // Nothing to go on: nowhere, rather than the working directory.
        assert_eq!(support_dir_in(Platform::Windows, &fake(&[])), None);
        assert_eq!(support_dir_in(Platform::Mac, &fake(&[])), None);
    }

    #[test]
    fn downloads_live_on_the_machine_not_in_the_roaming_profile() {
        let mac = fake(&[("HOME", "/Users/a")]);
        assert_eq!(data_dir_in(Platform::Mac, &mac), support_dir_in(Platform::Mac, &mac));
        let windows = fake(&[("APPDATA", r"C:\Users\a\AppData\Roaming"), ("LOCALAPPDATA", r"C:\Users\a\AppData\Local")]);
        assert_eq!(data_dir_in(Platform::Windows, &windows), Some(PathBuf::from(r"C:\Users\a\AppData\Local").join("Litor")));
        let profile = fake(&[("USERPROFILE", r"C:\Users\a")]);
        assert_eq!(
            data_dir_in(Platform::Windows, &profile),
            Some(PathBuf::from(r"C:\Users\a").join("AppData").join("Local").join("Litor"))
        );
        let linux = fake(&[("HOME", "/home/a")]);
        assert_eq!(data_dir_in(Platform::Linux, &linux), Some(PathBuf::from("/home/a/.local/share/litor")));
        let xdg = fake(&[("HOME", "/home/a"), ("XDG_DATA_HOME", "/data")]);
        assert_eq!(data_dir_in(Platform::Linux, &xdg), Some(PathBuf::from("/data/litor")));
    }

    #[test]
    fn the_home_folder_on_windows_is_the_profile_not_a_shells_home() {
        let both = fake(&[("HOME", "/c/Users/a"), ("USERPROFILE", r"C:\Users\a")]);
        assert_eq!(home_dir_in(Platform::Windows, &both), Some(PathBuf::from(r"C:\Users\a")));
        assert_eq!(home_dir_in(Platform::Mac, &both), Some(PathBuf::from("/c/Users/a")));
        let split = fake(&[("HOMEDRIVE", "D:"), ("HOMEPATH", r"\Users\a")]);
        assert_eq!(home_dir_in(Platform::Windows, &split), Some(PathBuf::from(r"D:\Users\a")));
        assert_eq!(home_dir_in(Platform::Windows, &fake(&[("HOME", "/c/Users/a")])), Some(PathBuf::from("/c/Users/a")));
    }

    #[test]
    fn a_windows_path_reads_with_a_tilde_too() {
        use crate::ui::home::short_path;
        assert_eq!(short_path(r"C:\Users\a\Models\x.litor", Some(r"C:\Users\a")), r"~\Models\x.litor");
        assert_eq!(short_path(r"C:\Users\a\Models\x.litor", Some(r"C:\Users\a\")), r"~\Models\x.litor");
        assert_eq!(short_path(r"C:\Users\ab\x.litor", Some(r"C:\Users\a")), r"C:\Users\ab\x.litor");
        assert_eq!(short_path("/Users/a/Models/x.litor", Some("/Users/a")), "~/Models/x.litor");
        assert_eq!(short_path("/Users/a/x.litor", None), "/Users/a/x.litor");
        assert_eq!(short_path("/Us", Some("/Users/a")), "/Us");
    }

    #[test]
    fn a_recent_file_says_why_it_cannot_be_opened() {
        let dir = scratch("recent-reach");
        let here = dir.join("here.litor");
        write_atomic(&here, b"{}").expect("writes");
        assert_eq!(reach(&here), Reach::Ready);
        assert_eq!(reach(&dir.join("moved.litor")), Reach::Missing);
        assert_eq!(
            reach(Path::new("/Volumes/litor-no-such-drive-here/model.litor")),
            Reach::DriveMissing
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
