//! What the status line has said, and how loudly.
//!
//! About a hundred and forty places write a sentence to the status line, and
//! a failure ("Blocked — …", "Open failed — …") looked exactly like a success
//! and was gone as soon as anything else happened. Rather than touch every
//! writer, the line is read here: each new sentence is classified by the
//! wording the writers already share, and kept in a short history.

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
    if ERROR_START.iter().any(|p| t.starts_with(p)) || ERROR_IN.iter().any(|p| t.contains(p)) {
        Kind::Error
    } else if WARN_START.iter().any(|p| t.starts_with(p)) || WARN_IN.iter().any(|p| t.contains(p)) {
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
        self.entries.push_front(Entry { text: text.to_owned(), kind: classify(text), at: now });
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
        0..=4 => "just now".into(),
        s @ 5..=59 => format!("{s} s ago"),
        s @ 60..=3599 => format!("{} min ago", s / 60),
        s => format!("{} h ago", s / 3600),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
