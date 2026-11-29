//! What the status line has said, and how loudly.
//!
//! About a hundred and forty places write a sentence to the status line, and
//! a failure ("Blocked — …", "Open failed — …") looked exactly like a success
//! and was gone as soon as anything else happened. Rather than touch every
//! writer, the line is read here: each new sentence is classified by the
//! wording the writers already share, and kept in a short history.
//!
//! **In another language the same words are looked for in translation.**
//! Each fragment below is also a catalog key: in Korean, a sentence is an
//! error when it contains the Korean for "Blocked", "Could not" and the rest
//! anywhere (word order moves the verb to the end, so "starts with" means
//! nothing there). A translator who writes a failure keeps the catalog's
//! word for it in the sentence — see `i18n/ko/GLOSSARY.md`.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// How much attention a message wants.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Info,
    /// Did not do what was asked, but nothing is wrong.
    Warn,
    /// Something failed.
    Error,
}

/// Read a status sentence for how loud it is.
pub fn classify(text: &str) -> Kind {
    const ERROR_START: &[&str] = &["Blocked", "Open failed", "Export failed", "Could not", "Cannot"];
    const ERROR_IN: &[&str] = &[" failed", "could not be", "is missing", "is not a palette", "not saved —", "file ignored"];
    const WARN_START: &[&str] = &["Nothing", "Not saved", "Still ", "The camera is locked", "That part is in no piece"];
    const WARN_IN: &[&str] = &["nothing to do", "left out of", "colliding"];
    let t = text.trim();
    // A fragment's translation, anywhere in the sentence.
    let translated = |p: &&'static str| {
        let word = crate::i18n::t(p);
        word != *p && t.contains(word)
    };
    let error = ERROR_START.iter().chain(ERROR_IN);
    let warn = WARN_START.iter().chain(WARN_IN);
    if ERROR_START.iter().any(|p| t.starts_with(p)) || ERROR_IN.iter().any(|p| t.contains(p)) || error.clone().any(translated) {
        Kind::Error
    } else if WARN_START.iter().any(|p| t.starts_with(p)) || WARN_IN.iter().any(|p| t.contains(p)) || warn.clone().any(translated) {
        Kind::Warn
    } else {
        Kind::Info
    }
}

/// One thing the status line said.
#[derive(Debug, Clone)]
pub struct Entry {
    pub text: String,
    pub kind: Kind,
    pub at: Instant,
}

/// The last few messages, newest first.
#[derive(Debug, Default)]
pub struct Log {
    entries: VecDeque<Entry>,
}

impl Log {
    pub const KEEP: usize = 20;

    /// Note `text` if it is not what was said last.
    pub fn observe(&mut self, text: &str, now: Instant) {
        if text.trim().is_empty() || self.entries.front().is_some_and(|e| e.text == text) {
            return;
        }
        let kind = classify(text);
        // A failure is what a log is for: the sentence the builder saw, kept
        // after the status line has moved on (redacted; see `logs.rs`).
        if kind == Kind::Error {
            crate::logs::line(crate::logs::Level::Warn, text);
        }
        self.entries.push_front(Entry { text: text.to_owned(), kind, at: now });
        self.entries.truncate(Self::KEEP);
    }

    pub fn latest(&self) -> Option<&Entry> {
        self.entries.front()
    }

    pub fn iter(&self) -> impl Iterator<Item = &Entry> {
        self.entries.iter()
    }
}

/// "just now", "40 s ago", "3 min ago".
pub fn age(elapsed: Duration) -> String {
    match elapsed.as_secs() {
        0..=4 => crate::i18n::t("just now").into(),
        s @ 5..=59 => crate::i18n::tf("{n} s ago", &[("n", &s)]),
        s @ 60..=3599 => crate::i18n::tf("{n} min ago", &[("n", &(s / 60))]),
        s => crate::i18n::tf("{n} h ago", &[("n", &(s / 3600))]),
    }
}

/// Whether the work on screen is the work on disk, in the top bar's one line.
///
/// **Save is not Sync is not Publish.** Saving writes to this machine only;
/// there is no LEFA service to sync with yet, so the saved state says where
/// the work is rather than claiming a sync that did not happen. `Synced` and
/// `Offline` are the states the design draws for when there is one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveState {
    /// Written here and to LEFA.
    Synced,
    /// Written here; there is nothing else to write to.
    Local,
    /// Written here; LEFA could not be reached.
    Offline,
    /// Changes since the last save.
    Unsaved,
    /// A save under way.
    Saving,
    /// The last save did not reach the disk.
    Failed,
    /// Never written anywhere: a new or imported model.
    NotSaved,
}

impl SaveState {
    /// Read the state off what the app knows.
    ///
    /// A failure outranks a plain "Unsaved": the work is at risk until a save
    /// succeeds, and the quieter word would hide why.
    pub fn of(dirty: bool, failed: bool, saving: bool, has_file: bool) -> Self {
        if saving {
            Self::Saving
        } else if failed && dirty {
            Self::Failed
        } else if dirty {
            Self::Unsaved
        } else if has_file {
            Self::Local
        } else {
            Self::NotSaved
        }
    }

    /// The words. One quiet line; the icon or dot in front says how much it
    /// matters.
    pub fn label(self) -> &'static str {
        let mac = cfg!(target_os = "macos");
        crate::i18n::t(match self {
            Self::Synced => "Saved · synced",
            Self::Local if mac => "Saved on this Mac",
            Self::Local => "Saved on this computer",
            Self::Offline if mac => "Saved on this Mac · offline",
            Self::Offline => "Saved on this computer · offline",
            Self::Unsaved => "Unsaved changes",
            Self::Saving => "Saving…",
            Self::Failed => "Save failed · Retry",
            Self::NotSaved => "Not saved yet",
        })
    }

    /// Whether a click on the line does something: retry a failed save.
    pub fn actionable(self) -> bool {
        matches!(self, Self::Failed)
    }
}

/// Whether a status sentence reports a save that did not reach the disk.
pub fn is_save_failure(text: &str) -> bool {
    // The Korean for "Save failed — {e}" starts with the Korean for this.
    let t = text.trim();
    t.starts_with("Save failed") || t.starts_with(crate::i18n::t("Save failed"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_save_line_says_where_the_work_is() {
        assert_eq!(SaveState::of(false, false, false, true), SaveState::Local);
        assert_eq!(SaveState::of(true, false, false, true), SaveState::Unsaved);
        assert_eq!(SaveState::of(false, false, false, false), SaveState::NotSaved);
        assert_eq!(SaveState::of(true, true, false, true), SaveState::Failed);
        // A failure that a later save put right is not a failure any more.
        assert_eq!(SaveState::of(false, true, false, true), SaveState::Local);
        assert_eq!(SaveState::of(true, true, true, true), SaveState::Saving);
        // Nothing syncs yet, so the state it lands in must not say it did.
        assert!(!SaveState::Local.label().contains("synced"));
        assert!(SaveState::Failed.actionable() && !SaveState::Unsaved.actionable());
        assert!(is_save_failure("Save failed — disk full"));
        assert!(!is_save_failure("Saved to /x (revision 3)"));
    }

    #[test]
    fn failures_read_as_failures() {
        for text in [
            "Blocked — the preview collides with parts",
            "Open failed — no such file",
            "Could not read x.io — bad header",
            "Cannot write to /x — denied",
            "Export failed — disk full",
            "Preferences not saved — denied",
            "Environment picture a.hdr could not be read",
        ] {
            assert_eq!(classify(text), Kind::Error, "{text}");
        }
    }

    #[test]
    fn refusals_read_as_warnings_and_news_as_news() {
        assert_eq!(classify("Nothing to paste."), Kind::Warn);
        assert_eq!(classify("Still reading the part library…"), Kind::Warn);
        assert_eq!(classify("The camera is locked — untick Camera lock in Photo to move it."), Kind::Warn);
        assert_eq!(classify("Pasted 4 part(s)."), Kind::Info);
        assert_eq!(classify("Saved 3 shot(s)."), Kind::Info);
        assert_eq!(classify("Opened 'tower' (120 parts)."), Kind::Info);
    }

    #[test]
    fn the_log_keeps_each_change_once_and_only_the_last_few() {
        let mut log = Log::default();
        let now = Instant::now();
        log.observe("a", now);
        log.observe("a", now);
        log.observe("", now);
        assert_eq!(log.iter().count(), 1);
        for i in 0..40 {
            log.observe(&format!("m{i}"), now);
        }
        assert_eq!(log.iter().count(), Log::KEEP);
        assert_eq!(log.latest().unwrap().text, "m39");
    }
}
