//! A disk cache for [`Library::scan_parts`](crate::Library::scan_parts).
//!
//! Scanning reads the header of every file in the library — around 26 000 of
//! them, four seconds on a laptop. Nothing downstream can start before it
//! finishes: not the part browser, not the editor's first frame, and not a
//! single test that wants a real brick. Paying it once per process was already
//! the cost of opening the app; paying it once per *test* is what made the
//! suite unusable.
//!
//! So the result is written next to the machine's other caches and read back
//! when the library has not changed. "Has not changed" is decided by a
//! fingerprint of every file the index walk saw — its name, its length and its
//! modification time — accumulated during a walk that was happening anyway, so
//! the check costs nothing the open did not already spend.
//!
//! The cache is never authoritative. A fingerprint that does not match, a file
//! that will not parse, a directory that cannot be written — each one falls
//! straight back to a real scan. Deleting the cache directory is always safe,
//! and `LITOR_NO_SCAN_CACHE=1` turns it off entirely.

use std::path::{Path, PathBuf};

use crate::ScannedPart;

/// Bump when the record layout or the scan's own rules change, so an old cache
/// is ignored rather than misread.
const FORMAT: &str = "litor-scan-5";

/// Separators chosen because LDraw files are line-oriented ASCII text and
/// cannot contain them. A record that splits into the wrong number of fields
/// means the file is not what we wrote, and the whole cache is discarded.
const FIELD: char = '\u{1f}';
const RECORD: char = '\u{1e}';
/// Between the entries of a list field: a part's keywords, its aliases.
const ITEM: char = '\u{1d}';

fn split_items(field: &str) -> Vec<String> {
    field.split(ITEM).filter(|s| !s.is_empty()).map(str::to_owned).collect()
}

/// What the walk saw, in two parts.
///
/// `roots` identifies the *library* and names the cache file. `content`
/// describes what was in it and is checked once the file is open. Splitting
/// them is what keeps the cache directory from growing: a library that changes
/// overwrites its one entry instead of leaving the old one behind under a
/// different name.
#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Fingerprint {
    roots: u64,
    content: u64,
}

impl Fingerprint {
    /// Fold in one file: its path relative to the library, its length and its
    /// modification time.
    ///
    /// Length and mtime together catch an edit in place; the relative path
    /// catches an addition, a removal or a rename. What they cannot catch is
    /// an edit that preserves both length and mtime, which is what
    /// `LITOR_NO_SCAN_CACHE` is for.
    pub(crate) fn add(&mut self, rel: &str, len: u64, mtime_nanos: u128) {
        let mut h = 0xcbf2_9ce4_8422_2325_u64;
        let mut byte = |b: u8| {
            h ^= b as u64;
            h = h.wrapping_mul(0x1000_0000_01b3);
        };
        for b in rel.as_bytes() {
            byte(*b);
        }
        for b in len.to_le_bytes() {
            byte(b);
        }
        for b in (mtime_nanos as u64).to_le_bytes() {
            byte(b);
        }
        // Commutative, so directory order does not change the answer.
        self.content = self.content.wrapping_add(h);
    }

    /// Fold in the search roots themselves, in order.
    ///
    /// Two roots holding identical files are still different libraries: which
    /// one a name resolves to decides whether the part is official.
    pub(crate) fn add_root(&mut self, index: usize, root: &Path) {
        let mut h = 0x9e37_79b9_7f4a_7c15_u64 ^ (index as u64);
        for b in root.as_os_str().as_encoded_bytes() {
            h ^= *b as u64;
            h = h.wrapping_mul(0x1000_0000_01b3);
        }
        self.roots ^= h.rotate_left(17);
    }

    fn content_hex(self) -> String {
        format!("{:016x}", self.content)
    }

    fn roots_hex(self) -> String {
        format!("{:016x}", self.roots)
    }
}

/// Modification time as nanoseconds since the epoch, or zero when the
/// filesystem will not say — a filesystem without mtimes simply gets a weaker
/// fingerprint rather than no cache.
pub(crate) fn mtime_nanos(md: &std::fs::Metadata) -> u128 {
    md.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos())
}

/// Where caches go: `LITOR_CACHE_DIR` if set, else the platform's cache
/// directory, else the temp directory. Never inside the repository.
fn cache_dir() -> Option<PathBuf> {
    if let Ok(explicit) = std::env::var("LITOR_CACHE_DIR") {
        return (!explicit.is_empty()).then(|| PathBuf::from(explicit));
    }
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let base = if cfg!(target_os = "macos") {
        home.map(|h| h.join("Library/Caches"))
    } else if cfg!(windows) {
        // `%LOCALAPPDATA%`: the machine's own, not the roaming profile's.
        std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()).map(PathBuf::from)
    } else if let Some(xdg) = std::env::var_os("XDG_CACHE_HOME") {
        Some(PathBuf::from(xdg))
    } else {
        home.map(|h| h.join(".cache"))
    };
    Some(base.unwrap_or_else(std::env::temp_dir).join("litor"))
}

fn disabled() -> bool {
    std::env::var_os("LITOR_NO_SCAN_CACHE").is_some_and(|v| !v.is_empty() && v != "0")
}

/// One file per library, named after its roots. What is *in* the library is
/// checked from the header inside, so a library that changes replaces its
/// entry rather than adding one.
fn path_for(fingerprint: Fingerprint) -> Option<PathBuf> {
    Some(cache_dir()?.join(format!("{FORMAT}-{}", fingerprint.roots_hex())))
}

/// How long an entry survives without being used.
const MAX_AGE: std::time::Duration = std::time::Duration::from_secs(30 * 24 * 60 * 60);

/// Drop entries nothing has used for a month.
///
/// A throwaway library — a test fixture, a copy being tried out — gets a file
/// of its own and then never comes back for it. Without this the directory
/// only ever grows. The prefix matched is the family, not this format version,
/// so a bumped `FORMAT` also clears out what it superseded.
fn prune(keep: &Path) {
    let Some(dir) = keep.parent() else { return };
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path == keep || !entry.file_name().to_string_lossy().starts_with("litor-scan-") {
            continue;
        }
        let stale = entry
            .metadata()
            .and_then(|md| md.modified())
            .map(|t| t.elapsed().unwrap_or_default() > MAX_AGE)
            .unwrap_or(false);
        if stale {
            let _ = std::fs::remove_file(&path);
        }
    }
}

/// The scan for this fingerprint, if one was stored and still parses.
pub(crate) fn load(fingerprint: Fingerprint) -> Option<Vec<ScannedPart>> {
    if disabled() {
        return None;
    }
    let path = path_for(fingerprint)?;
    let text = std::fs::read_to_string(&path).ok()?;
    let (header, body) = text.split_once('\n')?;
    // The name identifies the library; this identifies what was in it. A file
    // that is here but does not match is a library that has moved on.
    let (tag, count) = header.split_once(' ')?;
    if tag != fingerprint.content_hex() {
        return None;
    }
    let count: usize = count.parse().ok()?;

    let mut out = Vec::with_capacity(count);
    for record in body.split(RECORD).filter(|r| !r.is_empty()) {
        let mut f = record.split(FIELD);
        let (Some(file), Some(description), Some(category), Some(kind), Some(keywords), Some(aliases), Some(update), None) =
            (f.next(), f.next(), f.next(), f.next(), f.next(), f.next(), f.next(), f.next())
        else {
            return None;
        };
        out.push(ScannedPart {
            file: file.to_owned(),
            description: description.to_owned(),
            category: (!category.is_empty()).then(|| category.to_owned()),
            kind: (!kind.is_empty()).then(|| kind.to_owned()),
            keywords: split_items(keywords),
            aliases: split_items(aliases),
            update: crate::release::Update::parse(update),
        });
    }
    // A count that disagrees means the file was cut short.
    if out.len() != count {
        return None;
    }
    touch(&path);
    Some(out)
}

/// Mark an entry as still in use, so [`prune`] does not take it.
///
/// A hit does not write, and on most filesystems it does not update an access
/// time either, so without this the library someone opens every day would be
/// thrown away once a month and rescanned for no reason. Skipped while the
/// entry is fresh, which makes it at most one extra call a day.
fn touch(path: &Path) {
    let Ok(md) = std::fs::metadata(path) else { return };
    let recent = md
        .modified()
        .map(|t| t.elapsed().unwrap_or_default() < std::time::Duration::from_secs(24 * 60 * 60))
        .unwrap_or(false);
    if recent {
        return;
    }
    if let Ok(file) = std::fs::File::options().write(true).open(path) {
        let _ = file.set_times(std::fs::FileTimes::new().set_modified(std::time::SystemTime::now()));
    }
}

/// Store a scan. Best effort: a cache that cannot be written is not an error,
/// it is a slow start.
pub(crate) fn store(fingerprint: Fingerprint, parts: &[ScannedPart]) {
    if disabled() {
        return;
    }
    let Some(path) = path_for(fingerprint) else { return };
    let Some(dir) = path.parent() else { return };
    if std::fs::create_dir_all(dir).is_err() {
        return;
    }

    let mut text = format!("{} {}\n", fingerprint.content_hex(), parts.len());
    for p in parts {
        let category = p.category.as_deref().unwrap_or_default();
        let kind = p.kind.as_deref().unwrap_or_default();
        // A field that already holds a separator would not read back as it was
        // written, so the cache is abandoned rather than corrupted.
        let keywords = p.keywords.join(&ITEM.to_string());
        let aliases = p.aliases.join(&ITEM.to_string());
        if [p.file.as_str(), p.description.as_str(), category, kind, &keywords, &aliases]
            .iter()
            .any(|s| s.contains(FIELD) || s.contains(RECORD))
            || p.keywords.iter().chain(&p.aliases).any(|s| s.contains(ITEM))
        {
            return;
        }
        text.push_str(&p.file);
        text.push(FIELD);
        text.push_str(&p.description);
        text.push(FIELD);
        text.push_str(category);
        text.push(FIELD);
        text.push_str(kind);
        text.push(FIELD);
        text.push_str(&keywords);
        text.push(FIELD);
        text.push_str(&aliases);
        text.push(FIELD);
        if let Some(update) = p.update {
            text.push_str(&update.to_string());
        }
        text.push(RECORD);
    }

    // Written aside and renamed, so a reader never sees a half-finished file
    // and two processes racing both end up with a whole one.
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    if std::fs::write(&tmp, text).is_ok() && std::fs::rename(&tmp, &path).is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    prune(&path);
}
