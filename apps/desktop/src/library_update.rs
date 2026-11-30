//! Updating the LDraw library from LDraw.org: what is published, fetching
//! it, and the copies Litor keeps. The app's half — the Preferences rows and
//! the swap — is `app/library_update.rs`.
//!
//! **What is published** comes from LDraw.org's release list,
//! <https://library.ldraw.org/ptreleases>: one tab-separated line per
//! release, and among them the complete library as one zip with its update,
//! day, size and MD5 —
//!
//! ```text
//! COMPLETE	2026-11	2026-11-29	ZIP	https://library.ldraw.org/library/updates/complete.zip	137100624	5a7dad0b…
//! ```
//!
//! Litor asks only when the builder presses Check for update. Nothing is
//! asked at launch.
//!
//! **Only a copy Litor downloaded is ever replaced**, and never in place: a
//! new release is unpacked into a folder of its own under
//! `storage::data_dir()/libraries`, read, and used only once the builder
//! says so. The library in use stays in use until then — a Studio bundle or a
//! folder someone chose is never written to — and one release back is kept
//! to go back to. A download, unpack or read that fails, or is cancelled,
//! deletes what it wrote and leaves everything else as it was.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use litor_io::library::Caps;
use litor_parts::release::Update;
use litor_parts::Catalog;
use serde::{Deserialize, Serialize};

use crate::jobs::Ticket;

/// LDraw.org's release list.
pub const FEED: &str = "https://library.ldraw.org/ptreleases";

/// The fewest parts a library is believed to be. LDraw.org's has over
/// 20,000; an archive that reads as a library of a dozen is something else.
const FEWEST_PARTS: usize = 1_000;

/// One release of the complete library, as the release list gives it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    pub update: Update,
    /// `2026-11-29`.
    pub date: String,
    pub url: String,
    /// The archive's size in bytes, and its MD5 in hex.
    pub size: u64,
    pub md5: String,
}

/// The newest complete library in a release list. Lines that are not one
/// — the single updates, the base install, anything new — are passed over.
pub fn parse_feed(text: &str) -> Option<Offer> {
    text.lines()
        .filter_map(|line| {
            let fields: Vec<&str> = line.split('\t').map(str::trim).collect();
            let [kind, update, date, format, url, size, md5, ..] = fields[..] else { return None };
            if !kind.eq_ignore_ascii_case("COMPLETE") || !format.eq_ignore_ascii_case("ZIP") {
                return None;
            }
            let md5 = md5.to_ascii_lowercase();
            if md5.len() != 32 || !md5.bytes().all(|b| b.is_ascii_hexdigit()) {
                return None;
            }
            Some(Offer {
                update: Update::parse(update)?,
                date: date.to_owned(),
                url: url.to_owned(),
                size: size.parse().ok()?,
                md5,
            })
        })
        .max_by_key(|offer| offer.update)
}

/// Where releases come from. LDraw.org in the app; a folder in the tests,
/// which never touch the network.
pub trait Source: Send + Sync {
    /// The newest complete library on offer.
    fn latest(&self) -> Result<Offer, String>;
    /// Write the offer's archive into `out`, calling `seen` with the bytes
    /// written so far; `seen` returning `false` stops it.
    fn fetch(&self, offer: &Offer, out: &mut dyn Write, seen: &mut dyn FnMut(u64) -> bool) -> Result<(), String>;
}

/// LDraw.org, over HTTPS.
pub struct LdrawOrg {
    agent: ureq::Agent,
}

impl Default for LdrawOrg {
    fn default() -> Self {
        let config = ureq::Agent::config_builder()
            .timeout_connect(Some(std::time::Duration::from_secs(15)))
            .timeout_recv_response(Some(std::time::Duration::from_secs(60)))
            .user_agent(format!("Litor/{}", env!("CARGO_PKG_VERSION")))
            .build();
        Self { agent: ureq::Agent::new_with_config(config) }
    }
}

/// Only LDraw.org's own downloads are fetched, whatever a list says.
fn is_ldraw_org(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else { return false };
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    host.eq_ignore_ascii_case("library.ldraw.org") || host.eq_ignore_ascii_case("www.ldraw.org")
}

fn http_error(e: ureq::Error) -> String {
    match e {
        ureq::Error::StatusCode(status) => format!("LDraw.org answered HTTP {status}"),
        ureq::Error::HostNotFound | ureq::Error::ConnectionFailed => "LDraw.org could not be reached".to_owned(),
        ureq::Error::Timeout(_) => "LDraw.org took too long to answer".to_owned(),
        other => other.to_string(),
    }
}

impl Source for LdrawOrg {
    fn latest(&self) -> Result<Offer, String> {
        let mut response = self.agent.get(FEED).call().map_err(http_error)?;
        // The list is about 20 KB; a megabyte is a list gone wrong.
        let text = response.body_mut().with_config().limit(1024 * 1024).read_to_string().map_err(http_error)?;
        parse_feed(&text).ok_or_else(|| "LDraw.org's release list names no complete library".to_owned())
    }

    fn fetch(&self, offer: &Offer, out: &mut dyn Write, seen: &mut dyn FnMut(u64) -> bool) -> Result<(), String> {
        if !is_ldraw_org(&offer.url) {
            return Err(format!("{} is not an LDraw.org download", offer.url));
        }
        let response = self.agent.get(&offer.url).call().map_err(http_error)?;
        let reader = response.into_body().into_with_config().limit(Caps::LIBRARY.archive_bytes + 1).reader();
        copy(reader, out, seen)
    }
}

/// A release list and its archives in a folder: what the tests use, and
/// what `LITOR_LIBRARY_FEED` points the app at to try an update without the
/// network. An archive is found by the file name its URL ends in.
pub struct Folder {
    pub feed: PathBuf,
}

impl Source for Folder {
    fn latest(&self) -> Result<Offer, String> {
        let text = std::fs::read_to_string(&self.feed).map_err(|e| e.to_string())?;
        parse_feed(&text).ok_or_else(|| "the release list names no complete library".to_owned())
    }

    fn fetch(&self, offer: &Offer, out: &mut dyn Write, seen: &mut dyn FnMut(u64) -> bool) -> Result<(), String> {
        let name = offer.url.rsplit('/').next().unwrap_or_default();
        let dir = self.feed.parent().unwrap_or(Path::new("."));
        let file = std::fs::File::open(dir.join(name)).map_err(|e| e.to_string())?;
        copy(file, out, seen)
    }
}

/// The source the app asks: LDraw.org, unless `LITOR_LIBRARY_FEED` names a
/// release list on disk.
pub fn source() -> std::sync::Arc<dyn Source> {
    match std::env::var_os("LITOR_LIBRARY_FEED").filter(|v| !v.is_empty()) {
        Some(feed) => std::sync::Arc::new(Folder { feed: PathBuf::from(feed) }),
        None => std::sync::Arc::new(LdrawOrg::default()),
    }
}

fn copy(mut from: impl Read, out: &mut dyn Write, seen: &mut dyn FnMut(u64) -> bool) -> Result<(), String> {
    let mut buffer = vec![0u8; 256 * 1024];
    let mut total = 0u64;
    loop {
        let n = from.read(&mut buffer).map_err(|e| e.to_string())?;
        if n == 0 {
            return Ok(());
        }
        out.write_all(&buffer[..n]).map_err(|e| e.to_string())?;
        total += n as u64;
        if !seen(total) {
            return Err(CANCELLED.to_owned());
        }
    }
}

/// What a stopped copy says; the worker gives up quietly on it.
const CANCELLED: &str = "cancelled";

// ---------------------------------------------------------------------------
// the copies Litor keeps
// ---------------------------------------------------------------------------

/// The folder of libraries Litor downloaded, and its record of them:
/// `libraries.json` beside them.
#[derive(Debug, Clone)]
pub struct Store {
    dir: PathBuf,
}

/// One library Litor downloaded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Copy {
    /// `2026-11`.
    pub update: String,
    /// Its folder under the store: `2026-11`.
    pub folder: String,
    /// The release's day, from the list.
    pub date: String,
}

/// The library in use before the last change made here: what Use previous
/// library goes back to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Previous {
    /// The setting it was read through: `Files::ldraw_path`, empty for the
    /// library found by itself.
    pub ldraw_path: String,
    /// How it was shown: `2026-10 · Downloaded by Litor`.
    pub label: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Record {
    pub copies: Vec<Copy>,
    pub previous: Option<Previous>,
}

impl Store {
    pub fn at(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    /// `storage::data_dir()/libraries`.
    pub fn default_place() -> Option<Self> {
        Some(Self::at(crate::storage::data_dir()?.join("libraries")))
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Whether `path` is one of the libraries in here.
    pub fn holds(&self, path: &Path) -> bool {
        path.starts_with(&self.dir)
    }

    pub fn record(&self) -> Record {
        std::fs::read_to_string(self.dir.join("libraries.json"))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    fn write(&self, record: &Record) -> Result<(), String> {
        let json = serde_json::to_string_pretty(record).map_err(|e| e.to_string())?;
        crate::storage::write_atomic(&self.dir.join("libraries.json"), json.as_bytes()).map_err(|e| e.to_string())
    }

    /// A folder for `update` that nothing is in yet: `2026-11`, or
    /// `2026-11-2` when that is taken.
    fn fresh_folder(&self, update: Update) -> PathBuf {
        let base = update.to_string();
        let mut n = 1;
        loop {
            let name = if n == 1 { base.clone() } else { format!("{base}-{n}") };
            let path = self.dir.join(&name);
            if !path.exists() && !self.dir.join(format!("{name}.zip.part")).exists() {
                return path;
            }
            n += 1;
        }
    }

    /// Delete what a download that never finished left — a folder the
    /// record does not name, a half-written archive — sparing `keep`, the
    /// library in use, should the record have been lost, and anything
    /// touched within `older_than`: another Litor may be downloading
    /// into it now. A download that fails cleans up after itself; this is
    /// for one that was killed, and that can wait a day.
    pub fn sweep(&self, keep: &[&Path], older_than: std::time::Duration) {
        let record = self.record();
        let Ok(entries) = std::fs::read_dir(&self.dir) else { return };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if name == "libraries.json" || keep.iter().any(|k| k.starts_with(&path)) {
                continue;
            }
            let recent = entry
                .metadata()
                .and_then(|m| m.modified())
                .is_ok_and(|t| t.elapsed().unwrap_or_default() < older_than);
            if recent {
                continue;
            }
            let named = record.copies.iter().any(|c| c.folder == name);
            if path.is_dir() && !named {
                let _ = std::fs::remove_dir_all(&path);
            } else if name.ends_with(".zip.part") {
                let _ = std::fs::remove_file(&path);
            }
        }
    }

    /// `copy` is now the library in use, and `previous` the one it took
    /// over from. Every other copy is deleted: one back is what is kept.
    pub fn adopt(&self, copy: Copy, previous: Previous) -> Result<(), String> {
        let mut record = self.record();
        record.copies.retain(|c| c.folder != copy.folder);
        record.copies.push(copy.clone());
        let previous_dir = PathBuf::from(&previous.ldraw_path);
        let (kept, dropped): (Vec<Copy>, Vec<Copy>) = record
            .copies
            .into_iter()
            .partition(|c| c.folder == copy.folder || previous_dir.starts_with(self.dir.join(&c.folder)));
        record.copies = kept;
        record.previous = Some(previous);
        self.write(&record)?;
        for c in dropped {
            let _ = std::fs::remove_dir_all(self.dir.join(&c.folder));
        }
        Ok(())
    }

    /// After going back: what to offer next is the one just left.
    pub fn set_previous(&self, previous: Previous) -> Result<(), String> {
        let mut record = self.record();
        record.previous = Some(previous);
        self.write(&record)
    }

    /// The copy a library in this store is, by its root.
    pub fn copy_at(&self, root: &Path) -> Option<Copy> {
        self.record().copies.into_iter().find(|c| root.starts_with(self.dir.join(&c.folder)))
    }
}

// ---------------------------------------------------------------------------
// fetching one
// ---------------------------------------------------------------------------

/// A release downloaded, unpacked and read, waiting to be used.
pub struct Staged {
    pub offer: Offer,
    /// Its folder in the store, and the library's root in that.
    pub folder: PathBuf,
    pub root: PathBuf,
    pub catalog: Catalog,
    /// What it does to the open model's parts.
    pub changes: Changes,
}

impl Staged {
    /// What the store records of it once it is used.
    pub fn copy(&self) -> Copy {
        Copy {
            update: self.offer.update.to_string(),
            folder: self.folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
            date: self.offer.date.clone(),
        }
    }

    /// Delete it: the builder chose not to use it.
    pub fn discard(self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

/// How the parts an open model uses fare in a new library, counted by
/// distinct part number.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Changes {
    /// The same number, a different file: drawn differently from now on.
    pub changed: usize,
    /// Moved to another number, which the library's own `~Moved to` says.
    pub renumbered: usize,
    /// Not in the new library at all.
    pub gone: usize,
    pub first_gone: Option<String>,
}

/// What [`stage`] needs to know of the library in use.
pub struct Before {
    /// Its root, to compare part files with.
    pub root: Option<PathBuf>,
    /// The part numbers the open model uses.
    pub used: Vec<String>,
    /// The extra parts folder the new library is read with, as the old was.
    pub extra: Vec<PathBuf>,
}

/// Deletes what a stage wrote unless it was finished: a failure, a cancel
/// and a panic all leave the store as they found it.
struct Scratch {
    paths: Vec<PathBuf>,
    keep: bool,
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if self.keep {
            return;
        }
        for path in &self.paths {
            if path.is_dir() {
                let _ = std::fs::remove_dir_all(path);
            } else {
                let _ = std::fs::remove_file(path);
            }
        }
    }
}

/// The worker: fetch `offer` from `source` into a fresh folder of `store`,
/// check it, unpack it and read it. `None` once cancelled; otherwise the
/// library ready to use, or why not. Whatever it wrote is deleted unless it
/// comes back ready.
pub fn stage(source: &dyn Source, store: &Store, offer: &Offer, caps: Caps, before: &Before, ticket: &Ticket) -> Option<Result<Staged, String>> {
    let folder = store.fresh_folder(offer.update);
    let archive = folder.with_extension("zip.part");
    let mut scratch = Scratch { paths: vec![archive.clone(), folder.clone()], keep: false };
    if let Err(e) = std::fs::create_dir_all(store.dir()) {
        return Some(Err(e.to_string()));
    }

    // The download, counted and hashed as it lands.
    ticket.stage("Downloading");
    if offer.size > caps.archive_bytes {
        return Some(Err(format!("the release is {} bytes, more than a library should be", offer.size)));
    }
    let file = match std::fs::File::create(&archive) {
        Ok(file) => file,
        Err(e) => return Some(Err(e.to_string())),
    };
    let mut out = Hashing { inner: std::io::BufWriter::new(file), md5: litor_io::md5::Md5::new() };
    let mut over = false;
    let fetched = source.fetch(offer, &mut out, &mut |n| {
        ticket.progress(n, offer.size);
        over = n > caps.archive_bytes;
        !over && !ticket.cancelled()
    });
    ticket.check().ok()?;
    if over {
        return Some(Err("the download is larger than a library should be".to_owned()));
    }
    if let Err(e) = fetched {
        return Some(Err(e));
    }
    let Hashing { inner, md5 } = out;
    if let Err(e) = inner.into_inner().map_err(|e| e.to_string()).and_then(|f| f.sync_all().map_err(|e| e.to_string())) {
        return Some(Err(e));
    }

    ticket.stage("Checking the download");
    let size = std::fs::metadata(&archive).map(|m| m.len()).unwrap_or(0);
    if offer.size > 0 && size != offer.size {
        return Some(Err(format!("the download is {size} bytes, not the {} LDraw.org lists", offer.size)));
    }
    if md5.hex() != offer.md5 {
        return Some(Err("the download is not the file LDraw.org lists (its MD5 differs)".to_owned()));
    }

    ticket.stage("Unpacking");
    let unpacked = litor_io::library::unpack(&archive, &folder, caps, &mut |done, total| {
        ticket.progress(done as u64, total as u64);
        !ticket.cancelled()
    });
    ticket.check().ok()?;
    let root = match unpacked {
        Ok(root) => root,
        Err(e) => return Some(Err(e.to_string())),
    };
    let _ = std::fs::remove_file(&archive);

    ticket.stage("Reading the parts");
    let catalog = Catalog::with_ldraw_and(&root, &before.extra);
    ticket.check().ok()?;
    if !catalog.has_ldraw() || catalog.len() < FEWEST_PARTS {
        return Some(Err(format!("it reads as a library of {} parts, which is not LDraw.org's", catalog.len())));
    }

    ticket.stage("Comparing with the open model");
    let changes = compare(before, &root, &catalog);
    scratch.keep = true;
    Some(Ok(Staged { offer: offer.clone(), folder, root, catalog, changes }))
}

/// What a new library does to the parts the open model uses.
fn compare(before: &Before, root: &Path, catalog: &Catalog) -> Changes {
    let mut changes = Changes::default();
    let mut used = before.used.clone();
    used.sort();
    used.dedup();
    for designation in &used {
        if catalog.find(designation).is_some() {
            let file = format!("parts/{}.dat", designation.to_lowercase());
            if let Some(old) = &before.root
                && let (Ok(a), Ok(b)) = (std::fs::read(old.join(&file)), std::fs::read(root.join(&file)))
                && a != b
            {
                changes.changed += 1;
            }
        } else if catalog.find_redirecting(designation).is_some() {
            changes.renumbered += 1;
        } else {
            changes.gone += 1;
            changes.first_gone.get_or_insert_with(|| designation.clone());
        }
    }
    changes
}

/// A writer that hashes what goes through it.
struct Hashing<W: Write> {
    inner: W,
    md5: litor_io::md5::Md5,
}

impl<W: Write> Write for Hashing<W> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        let n = self.inner.write(bytes)?;
        self.md5.update(&bytes[..n]);
        Ok(n)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The tail of LDraw.org's list as it read on 2026-11-30.
    const FEED_TEXT: &str = "UPDATE\t2026-10\t2026-10-26\tZIP\thttps://library.ldraw.org/library/updates/lcad2610.zip\t995699\tae4421e6f0ab933d46d601ba75152d41\n\
UPDATE\t2026-11\t2026-11-29\tZIP\thttps://library.ldraw.org/library/updates/lcad2611.zip\t36974254\ta71b96021da52562f40815b13cf40d0e\n\
COMPLETE\t2026-11\t2026-11-29\tZIP\thttps://library.ldraw.org/library/updates/complete.zip\t137100624\t5a7dad0b0c380167e91312a8bd1ab15b\n\
BASE\t0.27\t2026-11-09\tARJ\thttps://library.ldraw.org/library/updates/ldraw027.exe\t1147865\t89ac31fbe776d288dd891446832b6e0a\n\
BASE\t0.27\t2026-11-09\tZIP\thttps://library.ldraw.org/library/updates/ldraw027.zip\t1175404\t14d1ce6561734de32e2b9fe537e6982a\n";

    #[test]
    fn the_release_list_gives_the_complete_library() {
        let offer = parse_feed(FEED_TEXT).unwrap();
        assert_eq!(offer.update.to_string(), "2026-11");
        assert_eq!(offer.date, "2026-11-29");
        assert_eq!(offer.url, "https://library.ldraw.org/library/updates/complete.zip");
        assert_eq!(offer.size, 137_100_624);
        assert_eq!(offer.md5, "5a7dad0b0c380167e91312a8bd1ab15b");
        assert_eq!(parse_feed("UPDATE\t2026-10\t2026-10-26\tZIP\thttps://x/lcad2610.zip\t1\tae4421e6f0ab933d46d601ba75152d41"), None);
        assert_eq!(parse_feed("<html>Not found</html>"), None);
    }

    #[test]
    fn only_ldraw_orgs_own_downloads_are_fetched() {
        assert!(is_ldraw_org("https://library.ldraw.org/library/updates/complete.zip"));
        assert!(!is_ldraw_org("http://library.ldraw.org/library/updates/complete.zip"), "not over plain http");
        assert!(!is_ldraw_org("https://library.ldraw.org.example.com/complete.zip"));
        assert!(!is_ldraw_org("file:///etc/passwd"));
    }

    pub(crate) fn scratch(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("litor-libupdate-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A release list in `dir` offering `zip` (a file in `dir`) as `update`,
    /// with its real size and MD5 unless `md5` says otherwise.
    pub(crate) fn offer_in(dir: &Path, zip: &str, update: &str, md5: Option<&str>) -> Folder {
        let bytes = std::fs::read(dir.join(zip)).unwrap_or_default();
        let mut h = litor_io::md5::Md5::new();
        h.update(&bytes);
        let sum = md5.map_or_else(|| h.hex(), str::to_owned);
        let line = format!("COMPLETE\t{update}\t2026-11-29\tZIP\thttps://library.ldraw.org/library/updates/{zip}\t{}\t{sum}\n", bytes.len());
        std::fs::write(dir.join("ptreleases.tsv"), line).unwrap();
        Folder { feed: dir.join("ptreleases.tsv") }
    }

    /// [`stage`] on a worker, as the app runs it, waited for.
    pub(crate) fn run(source: Folder, store: &Store, offer: &Offer, caps: Caps, before: Before) -> Result<Staged, String> {
        let store = store.clone();
        let offer = offer.clone();
        crate::jobs::spawn("stage", move |ticket| stage(&source, &store, &offer, caps, &before, ticket)).wait().expect("not cancelled")
    }

    fn before() -> Before {
        Before { root: None, used: Vec::new(), extra: Vec::new() }
    }

    fn store_with_library(dir: &Path) -> (Store, PathBuf) {
        // A library in use: a copy Litor downloaded before.
        let store = Store::at(dir.join("libraries"));
        let old = store.dir().join("2026-10/ldraw");
        std::fs::create_dir_all(old.join("parts")).unwrap();
        std::fs::create_dir_all(old.join("p")).unwrap();
        std::fs::write(old.join("parts/3001.dat"), "0 Brick 2 x 4\n").unwrap();
        let copy = Copy { update: "2026-10".into(), folder: "2026-10".into(), date: "2026-10-26".into() };
        store.adopt(copy, Previous { ldraw_path: String::new(), label: "Found".into() }).unwrap();
        (store, old)
    }

    fn files_in(dir: &Path) -> Vec<String> {
        let mut out: Vec<String> =
            std::fs::read_dir(dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        out.sort();
        out
    }

    #[test]
    fn a_download_that_will_not_unpack_leaves_the_old_library_and_nothing_else() {
        let dir = scratch("broken");
        let (store, old) = store_with_library(&dir);
        let record = store.record();
        // An archive cut short: right size and MD5 as listed, but no zip.
        std::fs::write(dir.join("complete.zip"), b"PK\x03\x04 this is not the rest of a zip").unwrap();
        let source = offer_in(&dir, "complete.zip", "2026-11", None);
        let offer = source.latest().unwrap();
        let why = run(source, &store, &offer, Caps::LIBRARY, before()).err().expect("it fails");
        assert!(why.contains("damaged"), "{why}");
        assert_eq!(files_in(store.dir()), ["2026-10", "libraries.json"], "what it wrote is gone");
        assert_eq!(std::fs::read_to_string(old.join("parts/3001.dat")).unwrap(), "0 Brick 2 x 4\n", "the old library is untouched");
        assert_eq!(store.record(), record);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_download_that_is_not_what_was_listed_is_not_unpacked() {
        let dir = scratch("md5");
        let (store, _) = store_with_library(&dir);
        std::fs::write(dir.join("complete.zip"), b"some bytes").unwrap();
        let source = offer_in(&dir, "complete.zip", "2026-11", Some("00000000000000000000000000000000"));
        let offer = source.latest().unwrap();
        let why = run(source, &store, &offer, Caps::LIBRARY, before()).err().unwrap();
        assert!(why.contains("MD5"), "{why}");
        assert_eq!(files_in(store.dir()), ["2026-10", "libraries.json"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_download_past_the_size_cap_stops_and_is_deleted() {
        let dir = scratch("cap");
        let (store, _) = store_with_library(&dir);
        std::fs::write(dir.join("complete.zip"), vec![7u8; 600 * 1024]).unwrap();
        let source = offer_in(&dir, "complete.zip", "2026-11", None);
        let mut offer = source.latest().unwrap();
        let caps = Caps { archive_bytes: 512 * 1024, ..Caps::LIBRARY };
        // As listed, refused before a byte is fetched.
        let feed = source.feed.clone();
        let why = run(source, &store, &offer, caps, before()).err().unwrap();
        assert!(why.contains("more than a library should be"), "{why}");
        // Listed small, arriving large: stopped as it passes the cap.
        offer.size = 1000;
        let why = run(Folder { feed }, &store, &offer, caps, before()).err().unwrap();
        assert!(why.contains("larger than a library should be"), "{why}");
        assert_eq!(files_in(store.dir()), ["2026-10", "libraries.json"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn adopting_keeps_one_back_and_sweeping_spares_the_library_in_use() {
        let dir = scratch("adopt");
        let (store, old) = store_with_library(&dir);
        for name in ["2026-11", "2026-12", "stray"] {
            std::fs::create_dir_all(store.dir().join(name).join("ldraw/parts")).unwrap();
        }
        std::fs::write(store.dir().join("2026-12.zip.part"), b"half").unwrap();
        let copy = |u: &str| Copy { update: u.into(), folder: u.into(), date: String::new() };
        store.adopt(copy("2026-11"), Previous { ldraw_path: old.display().to_string(), label: "2026-10".into() }).unwrap();
        // 2026-10 is the one back; 2026-11 is in use; the rest were never
        // used and go with the next sweep.
        store.sweep(&[], std::time::Duration::ZERO);
        assert_eq!(files_in(store.dir()), ["2026-10", "2026-11", "libraries.json"]);
        let previous = store.record().previous.unwrap();
        assert_eq!(previous.label, "2026-10");

        // The next update: 2026-10 is two back and goes.
        let in_use = store.dir().join("2026-11/ldraw");
        std::fs::create_dir_all(store.dir().join("2026-12/ldraw/parts")).unwrap();
        store.adopt(copy("2026-12"), Previous { ldraw_path: in_use.display().to_string(), label: "2026-11".into() }).unwrap();
        assert_eq!(files_in(store.dir()), ["2026-11", "2026-12", "libraries.json"]);

        // A record lost: the library in use is still not swept away.
        std::fs::remove_file(store.dir().join("libraries.json")).unwrap();
        store.sweep(&[&store.dir().join("2026-12/ldraw")], std::time::Duration::ZERO);
        assert_eq!(files_in(store.dir()), ["2026-12"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A part file as the library writes one.
    fn part(name: &str, description: &str, body: &str) -> String {
        format!("0 {description}\n0 Name: {name}.dat\n0 Author: Test\n0 !LDRAW_ORG Part UPDATE 2026-11\n\n{body}")
    }

    #[test]
    fn a_release_that_reads_is_ready_with_what_it_does_to_the_model() {
        use std::io::Write as _;
        let dir = scratch("ready");
        let (store, old) = store_with_library(&dir);
        std::fs::write(old.join("parts/3002.dat"), part("3002", "Brick 2 x 3", "")).unwrap();
        std::fs::write(old.join("parts/3003.dat"), part("3003", "Brick 2 x 2", "")).unwrap();

        // The new release: 3001 redrawn, 3002 as it was, 3003 renumbered to
        // 3003a, 3004 gone — and enough parts besides to be a library.
        let mut zip = zip::ZipWriter::new(std::fs::File::create(dir.join("complete.zip")).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        let mut add = |name: &str, text: &str| {
            zip.start_file(format!("ldraw/{name}"), options).unwrap();
            zip.write_all(text.as_bytes()).unwrap();
        };
        add("parts/3001.dat", &part("3001", "Brick 2 x 4", "4 16 0 0 0 1 0 0 1 0 1 0 0 1\n"));
        add("parts/3002.dat", &part("3002", "Brick 2 x 3", ""));
        add("parts/3003.dat", &part("3003", "~Moved to 3003a", "1 16 0 0 0 1 0 0 0 1 0 0 0 1 3003a.dat\n"));
        add("parts/3003a.dat", &part("3003a", "Brick 2 x 2", ""));
        add("p/stud.dat", "0 Stud\n");
        add("models/Note2611CA.txt", "ldraw.org Parts Update 2026-11\n\nNotes created Sun, 29 Nov 2026 01:21:49 +0000 by the Parts Tracker\n");
        for n in 0..FEWEST_PARTS {
            add(&format!("parts/9{n:04}.dat"), &part(&format!("9{n:04}"), &format!("Plate 1 x {n}"), ""));
        }
        zip.finish().unwrap();
        let source = offer_in(&dir, "complete.zip", "2026-11", None);
        let offer = source.latest().unwrap();
        let used = ["3001", "3001", "3002", "3003", "3004"].map(str::to_owned).to_vec();
        let staged = run(source, &store, &offer, Caps::LIBRARY, Before { root: Some(old.clone()), used, extra: Vec::new() }).unwrap();

        assert_eq!(staged.root, store.dir().join("2026-11/ldraw"));
        assert!(staged.catalog.len() > FEWEST_PARTS);
        let release = staged.catalog.release().unwrap();
        assert_eq!(release.update.map(|u| u.to_string()).as_deref(), Some("2026-11"));
        assert_eq!(staged.changes, Changes { changed: 1, renumbered: 1, gone: 1, first_gone: Some("3004".into()) });
        assert!(!store.dir().join("2026-11.zip.part").exists(), "the archive goes once unpacked");
        // Not used yet: the record still has only the library in use.
        assert_eq!(store.record().copies.len(), 1);
        assert_eq!(staged.copy(), Copy { update: "2026-11".into(), folder: "2026-11".into(), date: "2026-11-29".into() });
        staged.discard();
        assert_eq!(files_in(store.dir()), ["2026-10", "libraries.json"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The real `complete.zip`, downloaded beforehand and named by
    /// `LITOR_COMPLETE_ZIP`: checked, unpacked and read as the app would.
    /// Half a gigabyte written, so not in `cargo tw`.
    #[test]
    #[ignore = "unpacks the real library; set LITOR_COMPLETE_ZIP"]
    fn the_real_complete_library_stages() {
        let Some(zip) = std::env::var_os("LITOR_COMPLETE_ZIP").map(PathBuf::from) else { return };
        let dir = scratch("real");
        let name = zip.file_name().unwrap().to_string_lossy().into_owned();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&zip, dir.join(&name)).unwrap();
        let source = offer_in(&dir, &name, "2026-11", None);
        let offer = source.latest().unwrap();
        let started = std::time::Instant::now();
        let staged = run(source, &Store::at(dir.join("libraries")), &offer, Caps::LIBRARY, before()).unwrap();
        eprintln!("staged {} parts in {:?}", staged.catalog.len(), started.elapsed());
        assert!(staged.catalog.len() > 20_000);
        assert!(staged.catalog.release().is_some_and(|r| r.update.is_some()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// LDraw.org itself: the list, and a download checked against it — a
    /// one-megabyte single update rather than the whole library. Network,
    /// so not in `cargo tw`: `cargo t1 litor-desktop -- --ignored ldraw_org`.
    #[test]
    #[ignore = "asks library.ldraw.org"]
    fn ldraw_org_lists_a_complete_library_and_its_downloads_match_the_list() {
        let source = LdrawOrg::default();
        let offer = source.latest().expect("the list reads");
        assert!(offer.update >= Update { year: 2026, number: 1 }, "{offer:?}");
        assert!(is_ldraw_org(&offer.url), "{}", offer.url);
        assert!(offer.size > 50_000_000 && offer.size < Caps::LIBRARY.archive_bytes, "{}", offer.size);

        // Update 2026-10 on its own, as the list gives it.
        let small = Offer {
            update: Update { year: 2026, number: 10 },
            date: "2026-10-26".into(),
            url: "https://library.ldraw.org/library/updates/lcad2610.zip".into(),
            size: 995_699,
            md5: "ae4421e6f0ab933d46d601ba75152d41".into(),
        };
        let mut out = Hashing { inner: Vec::new(), md5: litor_io::md5::Md5::new() };
        let mut last = 0;
        source.fetch(&small, &mut out, &mut |n| {
            last = n;
            true
        })
        .expect("it downloads");
        assert_eq!((out.inner.len() as u64, last), (small.size, small.size));
        assert_eq!(out.md5.hex(), small.md5);
    }
}
