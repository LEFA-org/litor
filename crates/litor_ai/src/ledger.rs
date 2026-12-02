//! The day's request count and the audit log: what was sent, never what it
//! said.
//!
//! Two small files in Litor's own folder: `ai-usage.json` (the day and how
//! many requests it has had) and `ai-log.json` (the last entries: time,
//! feature, size in bytes, outcome). **No content, no key, no query.**

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub const USAGE_FILE: &str = "ai-usage.json";
pub const LOG_FILE: &str = "ai-log.json";

/// How many log entries are kept.
pub const LOG_KEEP: usize = 200;

/// One request, as the log keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// Seconds since 1970 (UTC).
    pub at: u64,
    /// The feature's key.
    pub feature: String,
    /// Bytes of what was sent (the query's, or the picture's).
    pub bytes: u64,
    /// `ok`, or an [`crate::AiError::kind`].
    pub outcome: String,
}

/// Today's use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Usage {
    pub count: u32,
    pub cap: u32,
}

impl Usage {
    pub fn left(self) -> u32 {
        self.cap.saturating_sub(self.count)
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct UsageFile {
    /// Days since 1970, in the local day.
    day: u64,
    count: u32,
}

#[derive(Debug, Default)]
pub(crate) struct Ledger {
    dir: Option<PathBuf>,
    loaded: bool,
    day: u64,
    count: u32,
    log: Vec<Entry>,
}

impl Ledger {
    pub fn new(dir: Option<&Path>) -> Self {
        Self { dir: dir.map(Path::to_path_buf), ..Self::default() }
    }

    fn load(&mut self) {
        if self.loaded {
            return;
        }
        self.loaded = true;
        let Some(dir) = &self.dir else { return };
        if let Some(u) = std::fs::read_to_string(dir.join(USAGE_FILE)).ok().and_then(|t| serde_json::from_str::<UsageFile>(&t).ok()) {
            self.day = u.day;
            self.count = u.count;
        }
        if let Some(log) = std::fs::read_to_string(dir.join(LOG_FILE)).ok().and_then(|t| serde_json::from_str::<Vec<Entry>>(&t).ok()) {
            self.log = log;
        }
    }

    fn roll(&mut self, today: u64) {
        if self.day != today {
            self.day = today;
            self.count = 0;
        }
    }

    pub fn count(&mut self, today: u64) -> u32 {
        self.load();
        self.roll(today);
        self.count
    }

    /// One more request today.
    pub fn spend(&mut self, today: u64) {
        self.load();
        self.roll(today);
        self.count += 1;
        let file = UsageFile { day: self.day, count: self.count };
        self.write(USAGE_FILE, &file);
    }

    pub fn record(&mut self, entry: Entry) {
        self.load();
        self.log.push(entry);
        if self.log.len() > LOG_KEEP {
            let extra = self.log.len() - LOG_KEEP;
            self.log.drain(..extra);
        }
        let log = self.log.clone();
        self.write(LOG_FILE, &log);
    }

    pub fn entries(&mut self) -> Vec<Entry> {
        self.load();
        self.log.clone()
    }

    pub fn clear_log(&mut self) {
        self.load();
        self.log.clear();
        if let Some(dir) = &self.dir {
            let _ = std::fs::remove_file(dir.join(LOG_FILE));
        }
    }

    fn write<T: Serialize>(&self, name: &str, value: &T) {
        let Some(dir) = &self.dir else { return };
        let Ok(text) = serde_json::to_string(value) else { return };
        let _ = std::fs::create_dir_all(dir);
        let temp = dir.join(format!("{name}.tmp"));
        if std::fs::write(&temp, text).is_ok() {
            let _ = std::fs::rename(&temp, dir.join(name));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(what: &str) -> PathBuf {
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        std::env::temp_dir().join(format!("litor-ai-ledger-{what}-{}-{n}", std::process::id()))
    }

    #[test]
    fn the_count_is_kept_across_runs_and_starts_over_each_day() {
        let d = dir("count");
        let mut a = Ledger::new(Some(&d));
        assert_eq!(a.count(100), 0);
        a.spend(100);
        a.spend(100);
        let mut b = Ledger::new(Some(&d));
        assert_eq!(b.count(100), 2, "another run sees the same day's count");
        assert_eq!(b.count(101), 0, "a new day starts at zero");
        b.spend(101);
        assert_eq!(Ledger::new(Some(&d)).count(101), 1);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn the_log_is_capped_persisted_and_cleared() {
        let d = dir("log");
        let mut a = Ledger::new(Some(&d));
        for i in 0..(LOG_KEEP + 5) {
            a.record(Entry { at: i as u64, feature: "check".into(), bytes: 4, outcome: "ok".into() });
        }
        assert_eq!(a.entries().len(), LOG_KEEP);
        assert_eq!(a.entries()[0].at, 5, "the oldest go first");
        assert_eq!(Ledger::new(Some(&d)).entries().len(), LOG_KEEP);
        a.clear_log();
        assert!(a.entries().is_empty());
        assert!(Ledger::new(Some(&d)).entries().is_empty());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn a_ledger_with_no_folder_still_counts() {
        let mut a = Ledger::new(None);
        a.spend(1);
        assert_eq!(a.count(1), 1);
    }
}
