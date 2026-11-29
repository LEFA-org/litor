//! Which LEFA projects have a copy on this machine, and where.
//!
//! Home's LEFA page says of each project whether it is here, synced, changed
//! or behind. That needs, for each project id, the file linked to it and
//! what that file's link says. Two ways to know:
//!
//! - read the `lefa` record of every recent `.litor` each time the page
//!   shows — a project file is megabytes of JSON, and Recent holds dozens;
//! - keep a small index, written at the two moments a link on disk can
//!   change: a save and an open.
//!
//! This is the index: `lefa-links.json` beside the preferences, one entry per
//! project (the file last saved or opened with that link wins). It holds no
//! secret — ids, paths, numbers and hashes — and losing it costs nothing but
//! the page calling those projects Online only until they are next opened.

use std::path::{Path, PathBuf};

use litor_lefa::LefaLink;
use serde::{Deserialize, Serialize};

/// The file, beside the preferences.
pub const FILE_NAME: &str = "lefa-links.json";

/// One project with a copy here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub server: String,
    pub project_id: String,
    /// The `.litor` file linked to it.
    pub path: String,
    #[serde(default)]
    pub base_revision: Option<u32>,
    #[serde(default)]
    pub last_synced_hash: Option<String>,
    #[serde(default)]
    pub last_synced_at: Option<u64>,
    /// The content hash of the file as last saved or opened.
    #[serde(default)]
    pub saved_hash: Option<String>,
    /// The account that linked it, as the link says (`LefaLink::user_id`);
    /// absent in an index written before, and for a link that never said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_handle: Option<String>,
}

impl Entry {
    /// The file as saved differs from what was last synced.
    pub fn changed(&self) -> bool {
        self.last_synced_hash.is_none() || self.saved_hash != self.last_synced_hash
    }

    /// Linked by an account other than `user_id`, as far as the entry
    /// knows. One that never recorded its account is nobody else's.
    pub fn is_other_account(&self, user_id: &str) -> bool {
        self.user_id.as_deref().is_some_and(|mine| mine != user_id)
    }
}

/// Every project with a copy here.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LinkIndex {
    pub entries: Vec<Entry>,
    /// Where it is written; `None` keeps it in memory (tests, screenshots).
    #[serde(skip)]
    path: Option<PathBuf>,
}

impl LinkIndex {
    pub fn default_path() -> Option<PathBuf> {
        Some(crate::storage::support_dir()?.join(FILE_NAME))
    }

    /// The index on disk; empty when there is none or it cannot be read.
    pub fn load() -> Self {
        match Self::default_path() {
            Some(path) => Self::load_from(&path),
            None => Self::default(),
        }
    }

    pub fn load_from(path: &Path) -> Self {
        let mut index: Self = std::fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        index.path = Some(path.to_path_buf());
        index
    }

    /// Note that `path` holds `link`, saved with content hash `saved_hash`.
    pub fn record(&mut self, link: &LefaLink, path: &Path, saved_hash: Option<String>) {
        let entry = Entry {
            server: litor_lefa::token::server_key(&link.server),
            project_id: link.project_id.clone(),
            path: path.display().to_string(),
            base_revision: link.base_revision,
            last_synced_hash: link.last_synced_hash.clone(),
            last_synced_at: link.last_synced_at,
            saved_hash,
            user_id: link.user_id.clone(),
            user_handle: link.user_handle.clone(),
        };
        let path_text = entry.path.clone();
        // Nothing new: nothing written.
        if self.entries.iter().filter(|e| e.path == path_text).count() == 1 && self.entries.contains(&entry) {
            return;
        }
        // One entry per project, and one project per file: a file relinked
        // to another project is no longer the first one's copy.
        self.entries.retain(|e| !(e.server == entry.server && e.project_id == entry.project_id) && e.path != path_text);
        self.entries.push(entry);
        self.save();
    }

    /// The copy of a project here, if one was ever saved or opened.
    pub fn find(&self, server: &str, project_id: &str) -> Option<&Entry> {
        let key = litor_lefa::token::server_key(server);
        self.entries.iter().find(|e| e.server == key && e.project_id == project_id)
    }

    /// Every entry for `server`.
    pub fn on(&self, server: &str) -> impl Iterator<Item = &Entry> {
        let key = litor_lefa::token::server_key(server);
        self.entries.iter().filter(move |e| e.server == key)
    }

    /// When anything on `server` was last synced from here.
    pub fn last_synced(&self, server: &str) -> Option<u64> {
        self.on(server).filter_map(|e| e.last_synced_at).max()
    }

    fn save(&self) {
        let Some(path) = &self.path else { return };
        if let Ok(json) = serde_json::to_string_pretty(self) {
            // Best effort: the index is a cache of what the files say.
            let _ = crate::storage::write_atomic(path, json.as_bytes());
        }
    }

    /// The file at `path` is no longer linked (Unlink).
    pub fn forget_path(&mut self, path: &Path) {
        let text = path.display().to_string();
        let before = self.entries.len();
        self.entries.retain(|e| e.path != text);
        if self.entries.len() != before {
            self.save();
        }
    }

    /// An entry as it is, for tests and screenshots.
    #[doc(hidden)]
    pub fn insert(&mut self, entry: Entry) {
        self.entries.retain(|e| !(e.server == entry.server && e.project_id == entry.project_id));
        self.entries.push(entry);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(project: &str, base: Option<u32>) -> LefaLink {
        LefaLink { base_revision: base, last_synced_hash: Some("h1".into()), ..LefaLink::new("http://LocalHost:3000/", project) }
    }

    #[test]
    fn one_entry_per_project_and_per_file() {
        let mut index = LinkIndex::default();
        index.record(&link("p1", Some(2)), Path::new("/m/a.litor"), Some("h1".into()));
        index.record(&link("p1", Some(3)), Path::new("/m/b.litor"), Some("h2".into()));
        assert_eq!(index.entries.len(), 1, "the file last saved with the link wins");
        let e = index.find("http://localhost:3000", "p1").expect("found by any spelling of the server");
        assert_eq!((e.path.as_str(), e.base_revision), ("/m/b.litor", Some(3)));
        assert!(e.changed(), "saved h2, synced h1");
        // The same file linked to another project.
        index.record(&link("p2", None), Path::new("/m/b.litor"), Some("h1".into()));
        assert!(index.find("http://localhost:3000", "p1").is_none());
        assert!(!index.find("http://localhost:3000", "p2").unwrap().changed());
    }

    #[test]
    fn an_entry_keeps_whose_link_it_is_and_an_old_index_still_loads() {
        let mut index = LinkIndex::default();
        index.record(&link("p1", Some(2)).owned_by("u1", "mira"), Path::new("/m/a.litor"), Some("h1".into()));
        let e = index.find("http://localhost:3000", "p1").unwrap();
        assert_eq!((e.user_id.as_deref(), e.user_handle.as_deref()), (Some("u1"), Some("mira")));
        assert!(e.is_other_account("u2") && !e.is_other_account("u1"));
        // An index written before entries had an account.
        let old = r#"{"entries":[{"server":"http://localhost:3000","project_id":"p1","path":"/m/a.litor","base_revision":2}]}"#;
        let index: LinkIndex = serde_json::from_str(old).unwrap();
        let e = &index.entries[0];
        assert_eq!(e.user_id, None);
        assert!(!e.is_other_account("u2"), "not known: nobody else's");
    }

    #[test]
    fn the_index_survives_a_round_trip_on_disk() {
        let dir = std::env::temp_dir().join(format!("litor-lefa-index-{}", std::process::id()));
        let path = dir.join(FILE_NAME);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut index = LinkIndex::load_from(&path);
        index.record(&link("p1", Some(2)), Path::new("/m/a.litor"), Some("h1".into()));
        let back = LinkIndex::load_from(&path);
        assert_eq!(back.entries, index.entries);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
