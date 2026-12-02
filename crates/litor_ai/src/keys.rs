//! Where the Gemini key comes from, and how Litor keeps one the person types.
//!
//! In this order, the first that has one wins:
//!
//! 1. the environment: `GEMINI_API_KEY`, else `GOOGLE_API_KEY`;
//! 2. a `.env` file in the current directory or any folder above it, up to
//!    the root of the disk (`KEY=value`, with quotes, `export `, comments);
//! 3. the file `LITOR_ENV_FILE` names, same format;
//! 4. the key the person entered in Preferences, in the OS keychain.
//!
//! **The keychain is read last, once, and only when something needs the key
//! after the person did something** — never at launch. A non-secret marker
//! file in Litor's own folder (`ai-key.json`: `{"stored": true}`) says a key
//! is there, so showing "Saved in the keychain" and deciding whether to ask
//! it at all need no read. A marker that says no key is stored means the
//! keychain is not asked.
//!
//! None of this runs at launch either: the app asks [`KeyProvider::status`]
//! when Preferences › AI is opened and [`KeyProvider::resolve`] when a call is
//! about to be made.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use litor_lefa::TokenStore;
use serde::{Deserialize, Serialize};

use crate::Secret;

/// The variable names a key is looked for under, in order.
pub const NAMES: [&str; 2] = ["GEMINI_API_KEY", "GOOGLE_API_KEY"];

/// The variable that names a file to read as `.env`, for a run that has no
/// `.env` beside it (a live check from another folder).
pub const ENV_FILE_VARIABLE: &str = "LITOR_ENV_FILE";

/// The account the keychain keeps the key under (the service is
/// `litor_lefa::token::SERVICE`).
const ACCOUNT: &str = "ai:gemini";

/// The marker file in Litor's folder.
pub const MARKER_FILE: &str = "ai-key.json";

/// Where a key was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeySource {
    Environment,
    DotEnv,
    EnvFile,
    Keychain,
}

/// What Preferences says about the key. Never any part of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyStatus {
    Found(KeySource),
    /// The marker says one is in the keychain; it has not been read.
    SavedInKeychain,
    Missing,
}

/// A key and where it came from.
#[derive(Debug, Clone)]
pub struct Found {
    pub key: Secret,
    pub source: KeySource,
}

/// The first of [`NAMES`] that has a value in `text`, read as a `.env` file.
pub fn parse_env(text: &str) -> Option<Secret> {
    let found = parse_all(text);
    NAMES.iter().find_map(|name| found.iter().find(|(k, _)| k == name).map(|(_, v)| Secret::new(v.clone())))
}

/// Every `KEY=value` of a `.env` text. Private: it holds secrets in plain
/// strings, so it never leaves this module.
fn parse_all(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for raw in text.trim_start_matches('\u{feff}').lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix("export ").map_or(line, str::trim_start);
        let Some((key, value)) = line.split_once('=') else { continue };
        let key = key.trim();
        if key.is_empty() || !key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            continue;
        }
        let value = unquote(value.trim());
        if !value.is_empty() {
            out.push((key.to_owned(), value));
        }
    }
    out
}

fn unquote(value: &str) -> String {
    let mut chars = value.chars();
    match chars.next() {
        Some(q @ ('"' | '\'')) => {
            let mut out = String::new();
            let mut escaped = false;
            for c in chars {
                if q == '"' && escaped {
                    out.push(match c {
                        'n' => '\n',
                        't' => '\t',
                        other => other,
                    });
                    escaped = false;
                } else if q == '"' && c == '\\' {
                    escaped = true;
                } else if c == q {
                    return out;
                } else {
                    out.push(c);
                }
            }
            // No closing quote: take what there is.
            out
        }
        // Unquoted: a ` #` starts a comment.
        _ => match value.find(" #").or_else(|| value.find("\t#")) {
            Some(at) => value[..at].trim_end().to_owned(),
            None => value.to_owned(),
        },
    }
}

/// The environment and the disk, as [`find_external`] asks for them, so a
/// test can hand in its own.
pub struct Surroundings<'a> {
    pub var: &'a dyn Fn(&str) -> Option<String>,
    pub cwd: Option<PathBuf>,
    pub read: &'a dyn Fn(&Path) -> Option<String>,
}

/// Steps 1 to 3 of the order above.
pub fn find_external(around: &Surroundings<'_>) -> Option<Found> {
    for name in NAMES {
        if let Some(v) = (around.var)(name).map(|v| v.trim().to_owned()).filter(|v| !v.is_empty()) {
            return Some(Found { key: Secret::new(v), source: KeySource::Environment });
        }
    }
    if let Some(cwd) = &around.cwd {
        for dir in cwd.ancestors() {
            if let Some(key) = (around.read)(&dir.join(".env")).as_deref().and_then(parse_env) {
                return Some(Found { key, source: KeySource::DotEnv });
            }
        }
    }
    let file = (around.var)(ENV_FILE_VARIABLE).filter(|v| !v.trim().is_empty())?;
    (around.read)(Path::new(file.trim())).as_deref().and_then(parse_env).map(|key| Found { key, source: KeySource::EnvFile })
}

/// [`find_external`] against the real environment and disk.
pub fn find_here() -> Option<Found> {
    find_external(&Surroundings {
        var: &|name| std::env::var(name).ok(),
        cwd: std::env::current_dir().ok(),
        read: &|path| std::fs::read_to_string(path).ok(),
    })
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Marker {
    stored: bool,
}

/// Finds, caches, saves and forgets the key. Cheap to clone; clones share
/// what was found.
#[derive(Clone)]
pub struct KeyProvider {
    inner: Arc<Inner>,
}

struct Inner {
    store: TokenStore,
    marker: Option<PathBuf>,
    /// The environment and disk to look in; the real ones unless a test
    /// says otherwise.
    around: Mutex<Option<TestAround>>,
    cache: Mutex<Option<Option<Found>>>,
    /// How many times the environment and files were searched, and the
    /// keychain read: for the launch test.
    lookups: std::sync::atomic::AtomicUsize,
}

/// Fixed surroundings, for tests.
struct TestAround {
    vars: Vec<(String, String)>,
    cwd: Option<PathBuf>,
}

impl std::fmt::Debug for KeyProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KeyProvider").field("marker", &self.inner.marker).finish_non_exhaustive()
    }
}

impl KeyProvider {
    /// A provider that keeps a typed key in `store` and its marker in
    /// `dir`. Nothing is read or asked here.
    pub fn new(store: TokenStore, dir: Option<&Path>) -> Self {
        Self {
            inner: Arc::new(Inner {
                store,
                marker: dir.map(|d| d.join(MARKER_FILE)),
                around: Mutex::new(None),
                cache: Mutex::new(None),
                lookups: std::sync::atomic::AtomicUsize::new(0),
            }),
        }
    }

    /// Look in `vars` (and `cwd`'s `.env` files) instead of the process
    /// environment. For tests.
    #[doc(hidden)]
    pub fn with_surroundings(self, vars: Vec<(String, String)>, cwd: Option<PathBuf>) -> Self {
        if let Ok(mut a) = self.inner.around.lock() {
            *a = Some(TestAround { vars, cwd });
        }
        self
    }

    /// How many times a key was looked for since this was made.
    pub fn lookups(&self) -> usize {
        self.inner.lookups.load(std::sync::atomic::Ordering::SeqCst)
    }

    fn marker_says_stored(&self) -> bool {
        self.inner
            .marker
            .as_deref()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|t| serde_json::from_str::<Marker>(&t).ok())
            .is_some_and(|m| m.stored)
    }

    fn write_marker(&self, stored: bool) {
        let Some(path) = &self.inner.marker else { return };
        if !stored {
            let _ = std::fs::remove_file(path);
            return;
        }
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(text) = serde_json::to_string(&Marker { stored: true }) {
            let _ = std::fs::write(path, text);
        }
    }

    fn external(&self) -> Option<Found> {
        self.inner.lookups.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let test = self.inner.around.lock().ok().and_then(|g| g.as_ref().map(|a| (a.vars.clone(), a.cwd.clone())));
        match test {
            Some((vars, cwd)) => find_external(&Surroundings {
                var: &|name| vars.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone()),
                cwd,
                read: &|path| std::fs::read_to_string(path).ok(),
            }),
            None => find_here(),
        }
    }

    /// What Preferences shows, without reading the keychain. Searches the
    /// environment and `.env` files, so call it when the page opens, not
    /// every frame; [`KeyProvider::refresh`] makes the next call look again.
    pub fn status(&self) -> KeyStatus {
        if let Ok(cache) = self.inner.cache.lock()
            && let Some(Some(found)) = cache.as_ref()
        {
            return KeyStatus::Found(found.source);
        }
        match self.external() {
            Some(found) => KeyStatus::Found(found.source),
            None if self.marker_says_stored() => KeyStatus::SavedInKeychain,
            None => KeyStatus::Missing,
        }
    }

    /// The key, for a call. Reads the keychain only when nothing external
    /// has one and the marker says one is stored. The answer is kept: the
    /// keychain is read once per run.
    pub fn resolve(&self) -> Result<Option<Found>, KeyError> {
        if let Ok(cache) = self.inner.cache.lock()
            && let Some(found) = cache.as_ref()
        {
            return Ok(found.clone());
        }
        let found = match self.external() {
            Some(found) => Some(found),
            None if self.marker_says_stored() => {
                self.inner.lookups.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                match self.inner.store.load(ACCOUNT) {
                    Ok(Some(key)) if !key.is_empty() => Some(Found { key: Secret::new(key), source: KeySource::Keychain }),
                    Ok(_) => {
                        // The keychain was emptied behind our back.
                        self.write_marker(false);
                        None
                    }
                    Err(_) => return Err(KeyError::Keychain),
                }
            }
            None => None,
        };
        if let Ok(mut cache) = self.inner.cache.lock() {
            *cache = Some(found.clone());
        }
        Ok(found)
    }

    /// Look again next time (a `.env` was edited, a key was removed).
    pub fn refresh(&self) {
        if let Ok(mut cache) = self.inner.cache.lock() {
            *cache = None;
        }
    }

    /// Keep a typed key in the keychain and note that one is there. The
    /// person did this.
    pub fn save(&self, key: &str) -> Result<(), KeyError> {
        let key = key.trim();
        if key.is_empty() {
            return Err(KeyError::Empty);
        }
        self.inner.store.save(ACCOUNT, key).map_err(|_| KeyError::Keychain)?;
        self.write_marker(true);
        self.refresh();
        Ok(())
    }

    /// Forget the key kept in the keychain.
    pub fn forget(&self) -> Result<(), KeyError> {
        self.write_marker(false);
        self.refresh();
        self.inner.store.delete(ACCOUNT).map_err(|_| KeyError::Keychain)
    }
}

/// Keeping or reading the key went wrong. Says nothing of the key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyError {
    Empty,
    Keychain,
}

impl std::fmt::Display for KeyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Empty => "There is no key to keep.",
            Self::Keychain => "The keychain would not keep or give the key.",
        })
    }
}

impl std::error::Error for KeyError {}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(secret: Option<Secret>) -> Option<String> {
        secret.map(|s| s.expose().to_owned())
    }

    #[test]
    fn dot_env_lines_are_read_as_people_write_them() {
        assert_eq!(text(parse_env("GEMINI_API_KEY=abc123")).as_deref(), Some("abc123"));
        assert_eq!(text(parse_env("# note\n\nexport GEMINI_API_KEY = \"quoted value\"  \n")).as_deref(), Some("quoted value"));
        assert_eq!(text(parse_env("GEMINI_API_KEY='single # not a comment'")).as_deref(), Some("single # not a comment"));
        assert_eq!(text(parse_env("GEMINI_API_KEY=plain # a comment")).as_deref(), Some("plain"));
        assert_eq!(text(parse_env("\u{feff}GEMINI_API_KEY=bom\r\nOTHER=1\r\n")).as_deref(), Some("bom"));
        assert_eq!(text(parse_env("GOOGLE_API_KEY=google")).as_deref(), Some("google"));
        assert_eq!(text(parse_env("GOOGLE_API_KEY=second\nGEMINI_API_KEY=first")).as_deref(), Some("first"), "GEMINI wins");
        assert!(parse_env("GEMINI_API_KEY=\nOTHER=x\nnot a line").is_none(), "empty is not a key");
        assert!(parse_env("GEMINI_API_KEY_OLD=nope").is_none());
    }

    fn around(vars: &[(&str, &str)], cwd: Option<&Path>, files: &[(PathBuf, &str)]) -> Option<Found> {
        let vars: Vec<(String, String)> = vars.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect();
        find_external(&Surroundings {
            var: &|n| vars.iter().find(|(k, _)| k == n).map(|(_, v)| v.clone()),
            cwd: cwd.map(Path::to_path_buf),
            read: &|p| files.iter().find(|(f, _)| f == p).map(|(_, t)| (*t).to_owned()),
        })
    }

    #[test]
    fn the_environment_beats_a_dot_env_beats_the_named_file() {
        let files = [
            (PathBuf::from("/work/proj/.env"), "GEMINI_API_KEY=from_cwd"),
            (PathBuf::from("/work/.env"), "GEMINI_API_KEY=from_parent"),
            (PathBuf::from("/named.env"), "GEMINI_API_KEY=from_named"),
        ];
        let cwd = Path::new("/work/proj/deep");
        let f = around(&[("GEMINI_API_KEY", "from_env"), (ENV_FILE_VARIABLE, "/named.env")], Some(cwd), &files).unwrap();
        assert_eq!((f.key.expose(), f.source), ("from_env", KeySource::Environment));
        let f = around(&[("GOOGLE_API_KEY", "g")], Some(cwd), &files).unwrap();
        assert_eq!((f.key.expose(), f.source), ("g", KeySource::Environment));
        let f = around(&[(ENV_FILE_VARIABLE, "/named.env")], Some(cwd), &files).unwrap();
        assert_eq!((f.key.expose(), f.source), ("from_cwd", KeySource::DotEnv), "the nearest .env");
        let f = around(&[(ENV_FILE_VARIABLE, "/named.env")], Some(Path::new("/work/other")), &files).unwrap();
        assert_eq!((f.key.expose(), f.source), ("from_parent", KeySource::DotEnv), "parents are searched");
        let f = around(&[(ENV_FILE_VARIABLE, "/named.env")], Some(Path::new("/elsewhere")), &files).unwrap();
        assert_eq!((f.key.expose(), f.source), ("from_named", KeySource::EnvFile));
        assert!(around(&[], Some(Path::new("/elsewhere")), &files).is_none());
        assert!(around(&[("GEMINI_API_KEY", "  ")], None, &[]).is_none(), "blank is not a key");
    }

    fn temp(what: &str) -> PathBuf {
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        std::env::temp_dir().join(format!("litor-ai-{what}-{}-{n}", std::process::id()))
    }

    #[test]
    fn the_keychain_is_not_asked_unless_the_marker_says_a_key_is_there() {
        let dir = temp("marker");
        let (store, seen) = TokenStore::watched();
        let keys = KeyProvider::new(store, Some(&dir)).with_surroundings(vec![], None);
        assert_eq!(keys.status(), KeyStatus::Missing);
        assert!(keys.resolve().unwrap().is_none());
        assert_eq!(seen.calls(), 0, "no marker, no keychain read");

        keys.save("typed-key-value").unwrap();
        assert_eq!(seen.saves(), 1);
        assert_eq!(keys.status(), KeyStatus::SavedInKeychain);
        assert_eq!(seen.loads(), 0, "the status reads no secret");
        let found = keys.resolve().unwrap().unwrap();
        assert_eq!((found.key.expose(), found.source), ("typed-key-value", KeySource::Keychain));
        keys.resolve().unwrap();
        assert_eq!(seen.loads(), 1, "read once per run");
        let marker = std::fs::read_to_string(dir.join(MARKER_FILE)).unwrap();
        assert!(!marker.contains("typed-key"), "the marker holds no key: {marker}");

        keys.forget().unwrap();
        assert_eq!(keys.status(), KeyStatus::Missing);
        assert!(!dir.join(MARKER_FILE).exists());
        assert_eq!(keys.save("  "), Err(KeyError::Empty));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_key_outside_the_keychain_is_found_without_asking_it() {
        let (store, seen) = TokenStore::forbidden();
        let keys = KeyProvider::new(store, None).with_surroundings(vec![("GEMINI_API_KEY".into(), "from_env".into())], None);
        assert_eq!(keys.status(), KeyStatus::Found(KeySource::Environment));
        assert_eq!(keys.resolve().unwrap().unwrap().key.expose(), "from_env");
        assert_eq!(seen.calls(), 0);
    }

    #[test]
    fn nothing_prints_the_key() {
        let keys = KeyProvider::new(TokenStore::memory(), None).with_surroundings(vec![("GEMINI_API_KEY".into(), "AIza-leak-canary".into())], None);
        let found = keys.resolve().unwrap();
        for shown in [format!("{keys:?}"), format!("{found:?}"), format!("{:?}", keys.status()), format!("{:#?}", found)] {
            assert!(!shown.contains("canary") && !shown.contains("AIza"), "{shown}");
        }
    }
}
