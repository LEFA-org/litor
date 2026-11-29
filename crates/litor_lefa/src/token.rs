//! Where the account's token is kept between launches.
//!
//! **Never in the project file or the settings file.** A project is mailed
//! around and a settings file is copied between machines; a token is a
//! password.
//!
//! - **macOS:** the login Keychain (`keyring`'s `apple-native`), as a generic
//!   password: service `Litor LEFA`, account the server's URL.
//! - **Windows:** Credential Manager (`windows-native`), the same names.
//! - **Elsewhere (Linux):** a file, `lefa-tokens.json`, in the directory the
//!   caller names (the app's settings directory), created `0600` so only its
//!   owner can read it. Linux's Secret Service needs D-Bus and a running
//!   keyring daemon, and the kernel keyring forgets everything at reboot;
//!   a private file in the user's config directory is what most command-line
//!   tools keep their tokens in, and it costs no dependency.
//!
//! Tokens are keyed by server URL (trailing slash dropped, scheme and host
//! lowercased), so a development and a production LEFA keep separate ones.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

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
#[derive(Debug, Clone)]
pub struct TokenStore {
    backend: Backend,
}

#[derive(Debug, Clone)]
enum Backend {
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    Keychain,
    File(PathBuf),
    Memory(Arc<Mutex<BTreeMap<String, String>>>),
}

impl TokenStore {
    /// The right store for this OS: the keychain on macOS and Windows, a
    /// `0600` file in `settings_dir` elsewhere. With no `settings_dir` on an
    /// OS without a keychain, tokens last until the app quits.
    pub fn platform(settings_dir: Option<&Path>) -> Self {
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        {
            let _ = settings_dir;
            Self::keychain()
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        match settings_dir {
            Some(dir) => Self::file(dir.join(FILE_NAME)),
            None => Self::memory(),
        }
    }

    /// The OS keychain.
    #[cfg(any(target_os = "macos", target_os = "windows"))]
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

    /// The token saved for `server`, if there is one.
    pub fn load(&self, server: &str) -> Result<Option<String>, TokenError> {
        let key = server_key(server);
        match &self.backend {
            #[cfg(any(target_os = "macos", target_os = "windows"))]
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
            #[cfg(any(target_os = "macos", target_os = "windows"))]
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
            #[cfg(any(target_os = "macos", target_os = "windows"))]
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

#[cfg(any(target_os = "macos", target_os = "windows"))]
fn entry(key: &str) -> Result<keyring::Entry, TokenError> {
    keyring::Entry::new(SERVICE, key).map_err(|e| TokenError(e.to_string()))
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

    #[test]
    fn the_memory_store_keeps_one_token_per_server() {
        exercise(&TokenStore::memory());
    }

    #[test]
    fn the_file_store_keeps_one_token_per_server_in_a_private_file() {
        let dir = std::env::temp_dir().join(format!("litor-lefa-tokens-{}", crate::util::random_hex(6)));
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

    /// Writes to the real keychain, so not part of the suite.
    #[cfg(any(target_os = "macos", target_os = "windows"))]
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
    fn server_keys_are_normalised() {
        assert_eq!(server_key(" HTTPS://Lefa.Example/ "), "https://lefa.example");
        assert_eq!(server_key("http://localhost:3000/base/"), "http://localhost:3000/base");
        assert_eq!(server_key("localhost"), "localhost");
    }
}
