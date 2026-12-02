//! Where the account's token is kept between launches.
//!
//! **Never in the project file or the settings file.** A project is mailed
//! around and a settings file is copied between machines; a token is a
//! password.
//!
//! - **macOS:** the login Keychain (`keyring`'s `apple-native`), as a generic
//!   password: service `Litor LEFA`, account the server's URL.
//! - **Windows:** Credential Manager (`windows-native`), the same names.
//! - **Linux:** the Secret Service (GNOME Keyring, KWallet) over D-Bus
//!   (`sync-secret-service`), the same names, when the session has one. It
//!   is asked once, when the store is made: a desktop without one (a bare
//!   window manager, a session with no D-Bus) gets the file below instead,
//!   and [`TokenStore::kind`] says so, so the app can tell the person. Tokens
//!   an earlier Litor left in that file move into the Secret Service the
//!   first time there is one.
//! - **Elsewhere, and a Linux with no Secret Service:** a file,
//!   `lefa-tokens.json`, in the directory the caller names (the app's
//!   settings directory), created `0600` so only its owner can read it.
//!
//! Tokens are keyed by server URL (trailing slash dropped, scheme and host
//! lowercased), so a development and a production LEFA keep separate ones.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

/// The keychain service name tokens are stored under.
pub const SERVICE: &str = "Litor LEFA";

/// The file tokens are stored in where there is no keychain.
pub const FILE_NAME: &str = "lefa-tokens.json";

/// Reading or writing a token failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TokenError(pub String);

impl std::fmt::Display for TokenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "token store: {}", self.0)
    }
}

impl std::error::Error for TokenError {}

/// Keeps one token per server.
///
/// Its `Debug` says where tokens are kept, never what they are: the memory
/// store holds them in the clear.
#[derive(Clone)]
pub struct TokenStore {
    backend: Backend,
}

#[derive(Clone)]
enum Backend {
    #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
    Keychain,
    File(PathBuf),
    Memory(Arc<Mutex<BTreeMap<String, String>>>),
    /// [`TokenStore::platform`]: which store that is, and whether the OS is
    /// asked at all, is settled the first time the store is used, never when
    /// it is made.
    Deferred(Arc<Deferred>),
    /// Memory that counts what is asked of it, or refuses: for tests.
    Watched(Arc<Watched>),
}

struct Deferred {
    settings_dir: Option<PathBuf>,
    resolved: OnceLock<TokenStore>,
}

/// What a watched store was asked, and whether it is to refuse.
#[derive(Debug, Default)]
pub struct Watched {
    loads: AtomicUsize,
    saves: AtomicUsize,
    deletes: AtomicUsize,
    forbidden: bool,
    map: Mutex<BTreeMap<String, String>>,
}

impl Watched {
    /// How many times a token was read.
    pub fn loads(&self) -> usize {
        self.loads.load(Ordering::SeqCst)
    }

    /// How many times a token was written.
    pub fn saves(&self) -> usize {
        self.saves.load(Ordering::SeqCst)
    }

    /// How many times a token was deleted.
    pub fn deletes(&self) -> usize {
        self.deletes.load(Ordering::SeqCst)
    }

    /// Every call, of any kind.
    pub fn calls(&self) -> usize {
        self.loads() + self.saves() + self.deletes()
    }

    fn touch(&self, counter: &AtomicUsize, what: &str) -> Result<(), TokenError> {
        counter.fetch_add(1, Ordering::SeqCst);
        if self.forbidden {
            panic!("the token store was asked to {what}, and must not be");
        }
        Ok(())
    }
}

/// Where a [`TokenStore`] keeps tokens, for the app to say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreKind {
    /// The OS's own secret store: Keychain, Credential Manager, or the
    /// Secret Service.
    Keychain,
    /// A `0600` file: there is no secret store Litor can use here.
    File(PathBuf),
    /// Nowhere: tokens last until the app quits.
    Memory,
}

impl std::fmt::Debug for TokenStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TokenStore").field("kind", &self.kind()).finish_non_exhaustive()
    }
}

impl TokenStore {
    /// The right store for this OS: the keychain on macOS and Windows, the
    /// Secret Service on a Linux that has one, else a `0600` file in
    /// `settings_dir`. With no `settings_dir` and no secret store, tokens
    /// last until the app quits.
    ///
    /// **Nothing is asked of the OS here.** Which store it is, and on Linux
    /// whether a Secret Service answers, is settled the first time a token
    /// is read, written or deleted (or [`TokenStore::kind`] is asked): a
    /// keychain can put a question to the person, and making the store must
    /// not.
    pub fn platform(settings_dir: Option<&Path>) -> Self {
        Self {
            backend: Backend::Deferred(Arc::new(Deferred {
                settings_dir: settings_dir.map(Path::to_path_buf),
                resolved: OnceLock::new(),
            })),
        }
    }

    fn platform_now(settings_dir: Option<&Path>) -> Self {
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        {
            let _ = settings_dir;
            Self::keychain()
        }
        #[cfg(target_os = "linux")]
        {
            let file = settings_dir.map(|dir| dir.join(FILE_NAME));
            if secret_service_answers() {
                let store = Self::keychain();
                if let Some(file) = &file {
                    // Best effort: whatever does not move stays in the file
                    // and is tried again next launch.
                    let _ = store.adopt_file(file);
                }
                return store;
            }
            match file {
                Some(path) => Self::file(path),
                None => Self::memory(),
            }
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
        match settings_dir {
            Some(dir) => Self::file(dir.join(FILE_NAME)),
            None => Self::memory(),
        }
    }

    /// The OS keychain. On Linux the Secret Service, whether or not the
    /// session has one: [`TokenStore::platform`] asks first.
    #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
    pub fn keychain() -> Self {
        Self { backend: Backend::Keychain }
    }

    /// A JSON file of `{ server: token }`, written `0600` on Unix.
    pub fn file(path: impl Into<PathBuf>) -> Self {
        Self { backend: Backend::File(path.into()) }
    }

    /// Nothing written anywhere: for tests, and a machine with nowhere to
    /// keep a secret.
    pub fn memory() -> Self {
        Self { backend: Backend::Memory(Arc::default()) }
    }

    /// A memory store that counts what is asked of it, for tests: the store
    /// and the counters.
    #[doc(hidden)]
    pub fn watched() -> (Self, Arc<Watched>) {
        let watched = Arc::new(Watched::default());
        (Self { backend: Backend::Watched(watched.clone()) }, watched)
    }

    /// A memory store that panics at the first call of any kind: proof that
    /// something never touches the secret store. For tests.
    #[doc(hidden)]
    pub fn forbidden() -> (Self, Arc<Watched>) {
        let watched = Arc::new(Watched { forbidden: true, ..Watched::default() });
        (Self { backend: Backend::Watched(watched.clone()) }, watched)
    }

    /// The store behind a [`TokenStore::platform`], found now.
    fn resolved(deferred: &Deferred) -> &TokenStore {
        deferred.resolved.get_or_init(|| Self::platform_now(deferred.settings_dir.as_deref()))
    }

    /// Where this store keeps tokens.
    pub fn kind(&self) -> StoreKind {
        match &self.backend {
            Backend::Deferred(d) => Self::resolved(d).kind(),
            Backend::Watched(_) => StoreKind::Memory,
            #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
            Backend::Keychain => StoreKind::Keychain,
            Backend::File(path) => StoreKind::File(path.clone()),
            Backend::Memory(_) => StoreKind::Memory,
        }
    }

    /// Move the tokens a file at `path` holds into this store, taking each
    /// out of the file once it is here; the file goes when it is empty. A
    /// server this store already has a token for keeps that one (it was
    /// signed in to since). A token that cannot be saved stays in the file.
    /// Returns how many left the file.
    pub fn adopt_file(&self, path: &Path) -> Result<usize, TokenError> {
        if let Backend::Deferred(d) = &self.backend {
            return Self::resolved(d).adopt_file(path);
        }
        if matches!(&self.backend, Backend::File(p) if p == path) {
            return Ok(0);
        }
        let all = read_file(path)?;
        if all.is_empty() {
            return Ok(0);
        }
        let mut moved = 0;
        let mut kept = BTreeMap::new();
        for (server, token) in all {
            let newer = matches!(self.load(&server), Ok(Some(_)));
            if newer || self.save(&server, &token).is_ok() {
                moved += 1;
            } else {
                kept.insert(server, token);
            }
        }
        if kept.is_empty() {
            std::fs::remove_file(path).map_err(|e| TokenError(format!("{}: {e}", path.display())))?;
        } else {
            write_file(path, &kept)?;
        }
        Ok(moved)
    }

    /// The token saved for `server`, if there is one.
    pub fn load(&self, server: &str) -> Result<Option<String>, TokenError> {
        let key = server_key(server);
        match &self.backend {
            Backend::Deferred(d) => Self::resolved(d).load(server),
            Backend::Watched(w) => {
                w.touch(&w.loads, "load a token")?;
                Ok(w.map.lock().map_err(poisoned)?.get(&key).cloned())
            }
            #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
            Backend::Keychain => match entry(&key)?.get_password() {
                Ok(token) => Ok(Some(token)),
                Err(keyring::Error::NoEntry) => Ok(None),
                Err(e) => Err(TokenError(e.to_string())),
            },
            Backend::File(path) => Ok(read_file(path)?.remove(&key)),
            Backend::Memory(map) => Ok(map.lock().map_err(poisoned)?.get(&key).cloned()),
        }
    }

    /// Keep `token` for `server`, replacing any earlier one.
    pub fn save(&self, server: &str, token: &str) -> Result<(), TokenError> {
        let key = server_key(server);
        match &self.backend {
            Backend::Deferred(d) => Self::resolved(d).save(server, token),
            Backend::Watched(w) => {
                w.touch(&w.saves, "save a token")?;
                w.map.lock().map_err(poisoned)?.insert(key, token.to_owned());
                Ok(())
            }
            #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
            Backend::Keychain => entry(&key)?.set_password(token).map_err(|e| TokenError(e.to_string())),
            Backend::File(path) => {
                let mut all = read_file(path)?;
                all.insert(key, token.to_owned());
                write_file(path, &all)
            }
            Backend::Memory(map) => {
                map.lock().map_err(poisoned)?.insert(key, token.to_owned());
                Ok(())
            }
        }
    }

    /// Forget the token for `server`. Forgetting one that is not there is
    /// not an error.
    pub fn delete(&self, server: &str) -> Result<(), TokenError> {
        let key = server_key(server);
        match &self.backend {
            Backend::Deferred(d) => Self::resolved(d).delete(server),
            Backend::Watched(w) => {
                w.touch(&w.deletes, "delete a token")?;
                w.map.lock().map_err(poisoned)?.remove(&key);
                Ok(())
            }
            #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
            Backend::Keychain => match entry(&key)?.delete_credential() {
                Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
                Err(e) => Err(TokenError(e.to_string())),
            },
            Backend::File(path) => {
                let mut all = read_file(path)?;
                if all.remove(&key).is_some() {
                    write_file(path, &all)?;
                }
                Ok(())
            }
            Backend::Memory(map) => {
                map.lock().map_err(poisoned)?.remove(&key);
                Ok(())
            }
        }
    }
}

/// One spelling per server: `HTTP://LocalHost:3000/` and
/// `http://localhost:3000` are the same place.
pub fn server_key(server: &str) -> String {
    let s = server.trim().trim_end_matches('/');
    match s.split_once("://") {
        Some((scheme, rest)) => {
            let (host, path) = rest.split_once('/').map_or((rest, ""), |(h, p)| (h, p));
            let mut key = format!("{}://{}", scheme.to_ascii_lowercase(), host.to_ascii_lowercase());
            if !path.is_empty() {
                key.push('/');
                key.push_str(path);
            }
            key
        }
        None => s.to_owned(),
    }
}

#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
fn entry(key: &str) -> Result<keyring::Entry, TokenError> {
    keyring::Entry::new(SERVICE, key).map_err(|e| TokenError(e.to_string()))
}

/// Whether the session has a Secret Service that answers: a lookup of a
/// name nobody stores comes back empty rather than failing. No D-Bus, no
/// daemon, or no service on the bus all fail.
#[cfg(target_os = "linux")]
fn secret_service_answers() -> bool {
    match entry("litor-probe").map(|e| e.get_password()) {
        Ok(Ok(_) | Err(keyring::Error::NoEntry)) => true,
        // Locked: there is one, and it asks to be unlocked when used.
        Ok(Err(keyring::Error::NoStorageAccess(_))) => true,
        _ => false,
    }
}

fn poisoned<T>(_: T) -> TokenError {
    TokenError("the in-memory store was poisoned".into())
}

fn read_file(path: &Path) -> Result<BTreeMap<String, String>, TokenError> {
    match std::fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text).map_err(|e| TokenError(format!("{}: {e}", path.display()))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
        Err(e) => Err(TokenError(format!("{}: {e}", path.display()))),
    }
}

/// Written whole to a temporary file beside it and renamed over, so a crash
/// cannot leave half a file; created `0600` so it is never readable by
/// others, not even for a moment.
fn write_file(path: &Path, all: &BTreeMap<String, String>) -> Result<(), TokenError> {
    let fail = |e: std::io::Error| TokenError(format!("{}: {e}", path.display()));
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(fail)?;
    }
    let json = serde_json::to_string_pretty(all).map_err(|e| TokenError(e.to_string()))?;
    let temp = path.with_extension("json.tmp");
    let _ = std::fs::remove_file(&temp);
    {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&temp).map_err(fail)?;
        std::io::Write::write_all(&mut file, json.as_bytes()).map_err(fail)?;
        file.sync_all().map_err(fail)?;
    }
    std::fs::rename(&temp, path).map_err(fail)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).map_err(fail)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exercise(store: &TokenStore) {
        assert_eq!(store.load("http://localhost:3000").unwrap(), None);
        store.save("http://localhost:3000/", "lefa_one").unwrap();
        store.save("https://lefa.example", "lefa_two").unwrap();
        assert_eq!(store.load("HTTP://LOCALHOST:3000").unwrap().as_deref(), Some("lefa_one"), "one spelling per server");
        assert_eq!(store.load("https://lefa.example/").unwrap().as_deref(), Some("lefa_two"));
        store.save("http://localhost:3000", "lefa_three").unwrap();
        assert_eq!(store.load("http://localhost:3000").unwrap().as_deref(), Some("lefa_three"), "replaced");
        store.delete("http://localhost:3000").unwrap();
        assert_eq!(store.load("http://localhost:3000").unwrap(), None);
        store.delete("http://localhost:3000").unwrap();
        assert_eq!(store.load("https://lefa.example").unwrap().as_deref(), Some("lefa_two"), "the other is kept");
    }

    fn temp_dir(what: &str) -> PathBuf {
        std::env::temp_dir().join(format!("litor-lefa-{what}-{}", crate::util::random_hex(6)))
    }

    #[test]
    fn the_memory_store_keeps_one_token_per_server() {
        exercise(&TokenStore::memory());
    }

    #[test]
    fn the_file_store_keeps_one_token_per_server_in_a_private_file() {
        let dir = temp_dir("tokens");
        let path = dir.join(FILE_NAME);
        exercise(&TokenStore::file(&path));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "only its owner can read it");
        }
        // A second store over the same file sees what the first wrote.
        assert_eq!(TokenStore::file(&path).load("https://lefa.example").unwrap().as_deref(), Some("lefa_two"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn no_store_prints_a_token() {
        let memory = TokenStore::memory();
        memory.save("https://lefa.example", "lefa_secret_memory").unwrap();
        let dir = temp_dir("debug");
        let file = TokenStore::file(dir.join(FILE_NAME));
        file.save("https://lefa.example", "lefa_secret_file").unwrap();
        for store in [&memory, &file] {
            let shown = format!("{store:?} {store:#?}");
            assert!(!shown.contains("secret") && !shown.contains("lefa_"), "{shown}");
            assert!(shown.contains("kind"), "it still says where: {shown}");
        }
        assert_eq!(memory.kind(), StoreKind::Memory);
        assert_eq!(file.kind(), StoreKind::File(dir.join(FILE_NAME)));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn tokens_left_in_a_file_move_into_the_secret_store() {
        let dir = temp_dir("adopt");
        let path = dir.join(FILE_NAME);
        let old = TokenStore::file(&path);
        old.save("https://lefa.example", "lefa_from_file").unwrap();
        old.save("http://localhost:3000", "lefa_stale").unwrap();
        // The secret store already has a newer token for one of them.
        let store = TokenStore::memory();
        store.save("http://localhost:3000", "lefa_newer").unwrap();
        assert_eq!(store.adopt_file(&path).unwrap(), 2);
        assert_eq!(store.load("https://lefa.example").unwrap().as_deref(), Some("lefa_from_file"));
        assert_eq!(store.load("http://localhost:3000").unwrap().as_deref(), Some("lefa_newer"), "the newer one wins");
        assert!(!path.exists(), "no token stays in the plain file");
        // Nothing to move: nothing done, no error.
        assert_eq!(store.adopt_file(&path).unwrap(), 0);
        // A file store does not adopt itself.
        let again = TokenStore::file(&path);
        again.save("https://x", "lefa_x").unwrap();
        assert_eq!(again.adopt_file(&path).unwrap(), 0);
        assert!(path.exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Writes to the real keychain, so not part of the suite.
    #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
    #[test]
    #[ignore = "uses the real OS keychain; run with --ignored"]
    fn the_keychain_keeps_a_token() {
        let store = TokenStore::keychain();
        let server = format!("http://litor-test-{}.invalid", crate::util::random_hex(6));
        assert_eq!(store.load(&server).unwrap(), None);
        store.save(&server, "lefa_keychain").unwrap();
        assert_eq!(store.load(&format!("{server}/")).unwrap().as_deref(), Some("lefa_keychain"));
        store.delete(&server).unwrap();
        assert_eq!(store.load(&server).unwrap(), None);
        store.delete(&server).unwrap();
    }

    #[test]
    fn making_the_platform_store_asks_the_os_nothing() {
        // `kind()` is what settles it; making the store must not, or a
        // Linux launch would ask the Secret Service before any window.
        let dir = temp_dir("lazy");
        let store = TokenStore::platform(Some(&dir));
        let Backend::Deferred(d) = &store.backend else { panic!("the platform store is deferred") };
        assert!(d.resolved.get().is_none(), "nothing resolved before first use");
        let again = store.clone();
        let _ = store.kind();
        assert!(matches!(&again.backend, Backend::Deferred(d) if d.resolved.get().is_some()), "clones share the answer");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_watched_store_counts_and_a_forbidden_one_panics() {
        let (store, seen) = TokenStore::watched();
        exercise(&store);
        assert_eq!((seen.loads(), seen.saves(), seen.deletes()), (6, 3, 2));
        let (store, seen) = TokenStore::forbidden();
        let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| store.load("https://x")));
        assert!(caught.is_err());
        assert_eq!(seen.loads(), 1);
    }

    #[test]
    fn the_platform_store_is_the_keychain_where_there_is_one() {
        let dir = temp_dir("platform");
        let store = TokenStore::platform(Some(&dir));
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        assert_eq!(store.kind(), StoreKind::Keychain);
        // Linux: the Secret Service when the session has one, else the file;
        // either way never memory when there is a folder to write.
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        assert_ne!(store.kind(), StoreKind::Memory);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn server_keys_are_normalised() {
        assert_eq!(server_key(" HTTPS://Lefa.Example/ "), "https://lefa.example");
        assert_eq!(server_key("http://localhost:3000/base/"), "http://localhost:3000/base");
        assert_eq!(server_key("localhost"), "localhost");
    }
}
