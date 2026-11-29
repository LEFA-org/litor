//! What has been read on this machine: the unread dot on the rail, the
//! weight of a thread's row and the Unread chip all come from here.
//!
//! **Where it lives.** LEFA does not track who has read a comment, so this
//! is Litor's own note, kept in `lefa-feedback-seen.json` beside the
//! preferences rather than in the link index (`index.rs`) or the `.litor`
//! file. The index is one entry per *file* and is rewritten on every save;
//! what was read belongs to the *project* and the person at this machine,
//! whichever copy of the file is open, and has no business travelling in a
//! file mailed to someone else. It holds ids and counts only — no text, no
//! secret — and losing it costs nothing but every thread reading as new once.
//!
//! Per project it keeps each comment id read and how many replies it had
//! then (a new reply makes the thread unread again), and the comments kept
//! as general comments, whose pins are hidden here.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// The file, beside the preferences.
pub const FILE_NAME: &str = "lefa-feedback-seen.json";

/// One project's notes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectSeen {
    /// Comment id → replies it had when it was last read.
    #[serde(default)]
    pub read: BTreeMap<String, usize>,
    /// Comments kept as general comments: no pin here.
    #[serde(default)]
    pub general: BTreeSet<String>,
}

impl ProjectSeen {
    /// Never opened here, or a reply came since.
    pub fn is_unread(&self, comment: &str, replies: usize) -> bool {
        self.read.get(comment).is_none_or(|n| replies > *n)
    }

    pub fn mark_read(&mut self, comment: &str, replies: usize) {
        self.read.insert(comment.to_owned(), replies);
    }

    pub fn is_general(&self, comment: &str) -> bool {
        self.general.contains(comment)
    }

    pub fn keep_general(&mut self, comment: &str) {
        self.general.insert(comment.to_owned());
    }
}

/// Every project's notes.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Seen {
    /// Keyed by `<server>|<project id>`, the server as `token::server_key`
    /// spells it.
    #[serde(default)]
    pub projects: BTreeMap<String, ProjectSeen>,
    /// Where it is written; `None` keeps it in memory (tests, screenshots).
    #[serde(skip)]
    path: Option<PathBuf>,
}

impl Seen {
    pub fn default_path() -> Option<PathBuf> {
        Some(crate::storage::support_dir()?.join(FILE_NAME))
    }

    /// The notes on disk; empty when there are none or they cannot be read.
    pub fn load() -> Self {
        match Self::default_path() {
            Some(path) => Self::load_from(&path),
            None => Self::default(),
        }
    }

    pub fn load_from(path: &Path) -> Self {
        let mut seen: Self = std::fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        seen.path = Some(path.to_path_buf());
        seen
    }

    fn key(server: &str, project: &str) -> String {
        format!("{}|{project}", litor_lefa::token::server_key(server))
    }

    pub fn project(&self, server: &str, project: &str) -> Option<&ProjectSeen> {
        self.projects.get(&Self::key(server, project))
    }

    /// Note a thread as read, with the replies it has now. Written at once.
    pub fn mark_read(&mut self, server: &str, project: &str, comment: &str, replies: usize) {
        let entry = self.projects.entry(Self::key(server, project)).or_default();
        if entry.read.get(comment) == Some(&replies) {
            return;
        }
        entry.mark_read(comment, replies);
        self.save();
    }

    /// Keep a thread as a general comment: its pin is hidden here.
    pub fn keep_general(&mut self, server: &str, project: &str, comment: &str) {
        self.projects.entry(Self::key(server, project)).or_default().keep_general(comment);
        self.save();
    }

    fn save(&self) {
        let Some(path) = &self.path else { return };
        if let Ok(json) = serde_json::to_string_pretty(self) {
            // Best effort: a note of what was read, nothing more.
            let _ = crate::storage::write_atomic(path, json.as_bytes());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_reply_makes_a_read_thread_unread_again() {
        let mut seen = Seen::default();
        assert!(seen.project("http://x", "p1").is_none(), "nothing read yet");
        seen.mark_read("http://X/", "p1", "c1", 2);
        let p = seen.project("http://x", "p1").expect("by any spelling of the server");
        assert!(!p.is_unread("c1", 2));
        assert!(p.is_unread("c1", 3), "a reply since");
        assert!(p.is_unread("c2", 0), "never opened");
        assert!(seen.project("http://x", "p2").is_none(), "per project");
    }

    #[test]
    fn the_notes_survive_a_round_trip_on_disk() {
        let dir = std::env::temp_dir().join(format!("litor-feedback-seen-{}", std::process::id()));
        let path = dir.join(FILE_NAME);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut seen = Seen::load_from(&path);
        seen.mark_read("http://x", "p1", "c1", 1);
        seen.keep_general("http://x", "p1", "c9");
        let back = Seen::load_from(&path);
        assert_eq!(back.projects, seen.projects);
        assert!(back.project("http://x", "p1").unwrap().is_general("c9"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
