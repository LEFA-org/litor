//! What the LEFA badge says about a document.
//!
//! Three facts decide it: the document's [`LefaLink`] (saved in the file),
//! whether the document as it stands is what was last synced, and the
//! newest revision number the server has. [`LinkState::derive`] turns them
//! into the states the designs draw.

pub use litor_model::lefa::{LefaLink, SyncPolicy};

use crate::types::Project;

/// A linked document's standing with its LEFA project.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkState {
    /// The document has no project on LEFA.
    NotLinked,
    /// What is here is what was last synced, and nothing newer is there.
    Synced,
    /// Changed here since the last sync; nothing newer there. Sync uploads.
    LocalChanges,
    /// Unchanged here; a newer revision is there. Offer to download it.
    UpdateAvailable,
    /// Changed here *and* a newer revision there. An upload with this `base`
    /// would be refused; the builder chooses which to keep.
    Conflict,
    /// Linked by another LEFA account than the one signed in (the link's
    /// `user_id`). The project is that account's, so this one would get 404
    /// for everything: nothing is sent and Sync is not offered. Connect as
    /// that account, or unlink.
    OtherAccount,
}

/// What the document is now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Local<'a> {
    /// `litor_build::project::content_hash` of the document as it would be
    /// saved now; `None` when it cannot be worked out.
    pub hash: Option<&'a str>,
    /// Edited since the last save. An unsaved edit is a local change whether
    /// or not the hash has been taken since.
    pub unsaved: bool,
}

impl LinkState {
    /// The state, from the link, the document, and the newest revision
    /// number on the server (`None` when the server has not been asked, or
    /// could not be reached: then nothing newer is assumed).
    pub fn derive(link: Option<&LefaLink>, local: Local<'_>, server_latest: Option<u32>) -> Self {
        let Some(link) = link else { return Self::NotLinked };
        let changed = local.unsaved || link.last_synced_hash.is_none() || local.hash != link.last_synced_hash.as_deref();
        let newer = match (server_latest, link.base_revision) {
            (Some(latest), Some(base)) => latest > base,
            // Linked but never synced, and the project has revisions: they
            // are someone else's work as far as this document knows.
            (Some(latest), None) => latest > 0,
            (None, _) => false,
        };
        match (changed, newer) {
            (false, false) => Self::Synced,
            (true, false) => Self::LocalChanges,
            (false, true) => Self::UpdateAvailable,
            (true, true) => Self::Conflict,
        }
    }

    /// The same, with the server's side read from a [`Project`].
    pub fn of_project(link: Option<&LefaLink>, local: Local<'_>, project: Option<&Project>) -> Self {
        Self::derive(link, local, project.and_then(|p| p.latest_revision.as_ref()).map(|r| r.number))
    }

    /// The state as the account `user_id` (signed in, when known) sees it:
    /// [`LinkState::OtherAccount`] when the link says it is someone else's.
    pub fn for_account(self, link: Option<&LefaLink>, user_id: Option<&str>) -> Self {
        match (link, user_id) {
            (Some(link), Some(user)) if link.is_other_account(user) => Self::OtherAccount,
            _ => self,
        }
    }

    /// Whether Sync has something to send.
    pub fn has_local_changes(self) -> bool {
        matches!(self, Self::LocalChanges | Self::Conflict)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(base: Option<u32>, hash: Option<&str>) -> LefaLink {
        LefaLink { base_revision: base, last_synced_hash: hash.map(str::to_owned), ..LefaLink::new("http://x", "p") }
    }

    const SAVED: Local<'static> = Local { hash: Some("h1"), unsaved: false };

    #[test]
    fn every_state_the_designs_draw() {
        let l = link(Some(3), Some("h1"));
        assert_eq!(LinkState::derive(None, SAVED, Some(9)), LinkState::NotLinked);
        assert_eq!(LinkState::derive(Some(&l), SAVED, Some(3)), LinkState::Synced);
        assert_eq!(LinkState::derive(Some(&l), Local { hash: Some("h2"), unsaved: false }, Some(3)), LinkState::LocalChanges);
        assert_eq!(LinkState::derive(Some(&l), SAVED, Some(4)), LinkState::UpdateAvailable);
        assert_eq!(LinkState::derive(Some(&l), Local { hash: Some("h2"), unsaved: false }, Some(4)), LinkState::Conflict);
    }

    #[test]
    fn an_unsaved_edit_is_a_local_change() {
        let l = link(Some(3), Some("h1"));
        assert_eq!(LinkState::derive(Some(&l), Local { hash: Some("h1"), unsaved: true }, Some(3)), LinkState::LocalChanges);
    }

    #[test]
    fn offline_assumes_nothing_newer() {
        let l = link(Some(3), Some("h1"));
        assert_eq!(LinkState::derive(Some(&l), SAVED, None), LinkState::Synced);
    }

    #[test]
    fn another_accounts_link_is_its_own_state() {
        let mine = link(Some(3), Some("h2")).owned_by("u1", "mira");
        let changed = Local { hash: Some("h1"), unsaved: false };
        let state = LinkState::derive(Some(&mine), changed, Some(3));
        assert_eq!(state, LinkState::LocalChanges);
        assert_eq!(state.for_account(Some(&mine), Some("u1")), LinkState::LocalChanges);
        assert_eq!(state.for_account(Some(&mine), Some("u2")), LinkState::OtherAccount);
        assert!(!LinkState::OtherAccount.has_local_changes(), "nothing to send from here");
        // Not known whose: as before. Nobody signed in: as before.
        let old = link(Some(3), Some("h2"));
        assert_eq!(state.for_account(Some(&old), Some("u2")), LinkState::LocalChanges);
        assert_eq!(state.for_account(Some(&mine), None), LinkState::LocalChanges);
        assert_eq!(LinkState::NotLinked.for_account(None, Some("u2")), LinkState::NotLinked);
    }

    #[test]
    fn a_link_never_synced_has_everything_to_send() {
        let l = link(None, None);
        assert_eq!(LinkState::derive(Some(&l), SAVED, None), LinkState::LocalChanges);
        assert_eq!(LinkState::derive(Some(&l), SAVED, Some(2)), LinkState::Conflict);
        assert!(LinkState::Conflict.has_local_changes() && !LinkState::UpdateAvailable.has_local_changes());
    }
}
