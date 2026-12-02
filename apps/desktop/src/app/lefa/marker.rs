//! Who is linked to LEFA on this machine, kept where it can be read without
//! asking the OS for anything.
//!
//! The token is a secret and lives in the keychain
//! ([`litor_lefa::TokenStore`]). Reading it can make macOS ask the person for
//! their password, which is the wrong thing to meet on opening a window. So
//! at launch Litor does not read it: it reads this file, `lefa-account.json`
//! in Litor's own folder (`~/Library/Application Support/Litor` on a Mac),
//! which says only *that* a token was saved for a server and *whose* it is:
//! the account's id, handle and name, and the token's label and prefix, all
//! of which `GET /me` hands out and the Connections page shows anyway. **Never
//! the token.** The keychain is read when something needs the token, and
//! that is the person's own action.
//!
//! Kept in step by whoever keeps the token: saving one writes the entry,
//! disconnecting or finding the keychain empty removes it. Losing the file
//! costs nothing but "Not signed in" until the person opens Account & LEFA or
//! chooses Check connection, which reads the keychain once and writes it
//! again; an install from before the file existed is brought over that way.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use litor_lefa::{Me, TokenInfo, User};
use serde::{Deserialize, Serialize};

/// The file, beside the preferences.
pub const FILE_NAME: &str = "lefa-account.json";

/// One server's account, as last confirmed by the server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Linked {
    pub user_id: String,
    pub handle: String,
    pub display_name: String,
    pub avatar_url: Option<String>,
    /// The token's label on the Connections page, and its visible prefix.
    pub token_name: String,
    pub token_prefix: String,
}

impl Linked {
    pub fn of(me: &Me) -> Self {
        Self {
            user_id: me.user.id.clone(),
            handle: me.user.handle.clone(),
            display_name: me.user.display_name.clone(),
            avatar_url: me.user.avatar_url.clone(),
            token_name: me.token.name.clone(),
            token_prefix: me.token.prefix.clone(),
        }
    }

    /// The account as it was last seen, for showing before the server is
    /// asked.
    pub fn me(&self) -> Me {
        Me {
            user: User {
                id: self.user_id.clone(),
                handle: self.handle.clone(),
                display_name: self.display_name.clone(),
                avatar_url: self.avatar_url.clone(),
            },
            token: TokenInfo {
                name: self.token_name.clone(),
                prefix: self.token_prefix.clone(),
                created_at: String::new(),
                last_used_at: None,
            },
        }
    }
}

/// Every server with a token saved here, by [`litor_lefa::token::server_key`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Marker {
    pub servers: BTreeMap<String, Linked>,
    /// Where it is written; `None` keeps it in memory (tests, screenshots).
    #[serde(skip)]
    path: Option<PathBuf>,
}

impl Marker {
    pub fn default_path() -> Option<PathBuf> {
        Some(crate::storage::support_dir()?.join(FILE_NAME))
    }

    /// The file on disk, in Litor's own folder; empty when there is none or
    /// it cannot be read.
    pub fn load() -> Self {
        match Self::default_path() {
            Some(path) => Self::load_from(&path),
            None => Self::default(),
        }
    }

    pub fn load_from(path: &Path) -> Self {
        let mut marker: Self = std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        marker.path = Some(path.to_path_buf());
        marker
    }

    pub fn get(&self, server: &str) -> Option<&Linked> {
        self.servers.get(&litor_lefa::token::server_key(server))
    }

    /// A token for `server` was saved, or confirmed to belong to `me`.
    pub fn set(&mut self, server: &str, me: &Me) {
        let linked = Linked::of(me);
        let key = litor_lefa::token::server_key(server);
        if self.servers.get(&key) == Some(&linked) {
            return;
        }
        self.servers.insert(key, linked);
        self.write();
    }

    /// No token is kept for `server` any more.
    pub fn forget(&mut self, server: &str) {
        if self.servers.remove(&litor_lefa::token::server_key(server)).is_some() {
            self.write();
        }
    }

    fn write(&self) {
        let Some(path) = &self.path else { return };
        if let Ok(json) = serde_json::to_string_pretty(self) {
            // Best effort: the token is the truth, this only says it exists.
            let _ = crate::storage::write_atomic(path, json.as_bytes());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn me() -> Me {
        serde_json::from_value(serde_json::json!({
            "user": { "id": "u1", "handle": "mira", "displayName": "Mira" },
            "token": { "name": "Litor on a Mac", "prefix": "lefa_ab" }
        }))
        .unwrap()
    }

    #[test]
    fn the_marker_names_the_account_and_is_read_back() {
        let dir = std::env::temp_dir().join(format!("litor-marker-{}-{}", std::process::id(), line!()));
        let path = dir.join(FILE_NAME);
        let mut marker = Marker::load_from(&path);
        assert!(marker.get("https://lefa.example").is_none());
        marker.set("HTTPS://lefa.example/", &me());
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("mira"), "{text}");
        let mut again = Marker::load_from(&path);
        let linked = again.get("https://lefa.example").expect("one spelling per server");
        assert_eq!(linked.me().user.handle, "mira");
        assert_eq!(linked.me().token.name, "Litor on a Mac");
        again.forget("https://lefa.example");
        assert!(Marker::load_from(&path).get("https://lefa.example").is_none());
        let _ = std::fs::remove_dir_all(dir);
    }
}
