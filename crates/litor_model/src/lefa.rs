//! A document's link to its project on LEFA.
//!
//! Plain data, saved in the `.litor` file (`litor_build::project`, version 13
//! on) and read by the client (`litor_lefa`). It lives here because both need
//! it and neither may depend on the other: `litor_build` knows nothing of the
//! network, and the client has no business pulling in the build crate.
//!
//! The account's token is **not** here. It is a secret and goes to the OS
//! keychain (`litor_lefa::TokenStore`); a project file is something people
//! mail to each other.

use serde::{Deserialize, Serialize};

/// When a linked document is uploaded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncPolicy {
    /// Only when the builder says Sync.
    #[default]
    Manual,
    /// After every save, as a revision that does not change what others see.
    AfterSave,
}

/// Which LEFA project this document is, and where the two last agreed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LefaLink {
    /// The LEFA the project is on, as its base URL: `http://localhost:3000`.
    pub server: String,
    /// The project's id there (a UUID).
    pub project_id: String,
    /// The revision number last synced to or from: what an upload names as
    /// its `base`, so the server can say someone else got there first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_revision: Option<u32>,
    /// The revision number last published from here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub published_revision: Option<u32>,
    /// When that was, in seconds since the Unix epoch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_synced_at: Option<u64>,
    /// The document's content hash at that moment (see
    /// `litor_build::project::content_hash`), to tell local changes from none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_synced_hash: Option<String>,
    #[serde(default, skip_serializing_if = "is_manual")]
    pub sync_policy: SyncPolicy,
    /// The LEFA account that linked it: its user id, as `GET /me` says. A
    /// project is only its owner's (anyone else gets 404), so a document
    /// opened while another account is signed in says so and sends nothing,
    /// instead of failing as if the project were gone. Absent in a file
    /// linked before Litor recorded it; the first account to sync it then
    /// claims it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_id: Option<String>,
    /// That account's handle when it linked, to say whose it is: `mira`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_handle: Option<String>,
}

fn is_manual(p: &SyncPolicy) -> bool {
    *p == SyncPolicy::Manual
}

impl LefaLink {
    /// A fresh link to a project, never synced.
    pub fn new(server: impl Into<String>, project_id: impl Into<String>) -> Self {
        Self {
            server: server.into(),
            project_id: project_id.into(),
            base_revision: None,
            published_revision: None,
            last_synced_at: None,
            last_synced_hash: None,
            sync_policy: SyncPolicy::Manual,
            user_id: None,
            user_handle: None,
        }
    }

    /// The same link, as `user_id` (`@handle`)'s.
    pub fn owned_by(mut self, user_id: impl Into<String>, handle: impl Into<String>) -> Self {
        self.user_id = Some(user_id.into());
        self.user_handle = Some(handle.into()).filter(|h: &String| !h.is_empty());
        self
    }

    /// Linked by an account other than `user_id`, as far as the link knows.
    /// A link that never recorded its account is nobody else's.
    pub fn is_other_account(&self, user_id: &str) -> bool {
        self.user_id.as_deref().is_some_and(|mine| mine != user_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fresh_link_writes_only_what_it_knows() {
        let json = serde_json::to_string(&LefaLink::new("http://localhost:3000", "p1")).unwrap();
        assert_eq!(json, r#"{"server":"http://localhost:3000","project_id":"p1"}"#);
        let back: LefaLink = serde_json::from_str(&json).unwrap();
        assert_eq!(back.sync_policy, SyncPolicy::Manual);
    }

    #[test]
    fn every_field_survives_a_round_trip() {
        let link = LefaLink {
            base_revision: Some(4),
            published_revision: Some(3),
            last_synced_at: Some(1_790_000_000),
            last_synced_hash: Some("fnv1a64:0123456789abcdef".into()),
            sync_policy: SyncPolicy::AfterSave,
            ..LefaLink::new("https://lefa.example", "p2")
        };
        let json = serde_json::to_string(&link).unwrap();
        assert!(json.contains(r#""sync_policy":"after_save""#), "{json}");
        assert_eq!(serde_json::from_str::<LefaLink>(&json).unwrap(), link);
        let owned = link.clone().owned_by("u-17", "mira");
        let json = serde_json::to_string(&owned).unwrap();
        assert!(json.contains(r#""user_id":"u-17","user_handle":"mira""#), "{json}");
        assert_eq!(serde_json::from_str::<LefaLink>(&json).unwrap(), owned);
    }

    #[test]
    fn a_link_from_before_accounts_were_recorded_loads_as_nobodys() {
        // What Litor wrote before the account was recorded.
        let old = r#"{"server":"http://localhost:3000","project_id":"p1","base_revision":4,"last_synced_hash":"fnv1a64:00"}"#;
        let link: LefaLink = serde_json::from_str(old).unwrap();
        assert_eq!((link.user_id.as_deref(), link.user_handle.as_deref()), (None, None));
        assert!(!link.is_other_account("anyone"), "nobody else's: the first to sync claims it");
        assert_eq!(serde_json::to_string(&link).unwrap(), old, "and it writes what it read");
        let mine = link.owned_by("u1", "");
        assert!(mine.user_handle.is_none(), "no handle is none");
        assert!(!mine.is_other_account("u1") && mine.is_other_account("u2"));
    }
}
