//! Diagnostics beyond the status bar: how the frame time is spread, what the
//! slow parts of the app cost, what is held on the GPU, and a report that
//! can be pasted into a bug. PRD §53.
//!
//! The status bar's frame rate is an average, and an average hides exactly
//! what a builder feels — the one frame in fifty that takes 80 ms. So the
//! frames are kept, a few seconds of them, and read as percentiles.

use std::collections::{BTreeMap, VecDeque};
use std::time::Duration;

/// How many frames are kept: five seconds at 60 fps.
pub const FRAMES: usize = 300;

/// A frame over this is one a builder notices, in ms.
pub const HITCH_MS: f32 = 50.0;

/// The last [`FRAMES`] frame times, in ms.
#[derive(Debug, Clone, Default)]
pub struct FrameHistory {
    samples: VecDeque<f32>,
}

impl FrameHistory {
    pub fn push(&mut self, ms: f32) {
        if !ms.is_finite() || ms <= 0.0 {
            return;
        }
        if self.samples.len() == FRAMES {
            self.samples.pop_front();
        }
        self.samples.push_back(ms);
    }

    pub fn len(&self) -> usize {
        self.samples.len()
    }

    pub fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }

    pub fn samples(&self) -> impl Iterator<Item = f32> + '_ {
        self.samples.iter().copied()
    }

    pub fn clear(&mut self) {
        self.samples.clear();
    }

    /// The `p`th percentile, 0..=100, nearest rank.
    pub fn percentile(&self, p: f32) -> Option<f32> {
        if self.samples.is_empty() {
            return None;
        }
        let mut sorted: Vec<f32> = self.samples.iter().copied().collect();
        sorted.sort_by(f32::total_cmp);
        let rank = ((p.clamp(0.0, 100.0) / 100.0) * sorted.len() as f32).ceil() as usize;
        Some(sorted[rank.clamp(1, sorted.len()) - 1])
    }

    pub fn worst(&self) -> Option<f32> {
        self.samples.iter().copied().reduce(f32::max)
    }

    pub fn mean(&self) -> Option<f32> {
        (!self.samples.is_empty()).then(|| self.samples.iter().sum::<f32>() / self.samples.len() as f32)
    }

    /// Frames slower than `ms`.
    pub fn over(&self, ms: f32) -> usize {
        self.samples.iter().filter(|s| **s > ms).count()
    }

    pub fn summary(&self) -> Option<FrameSummary> {
        Some(FrameSummary {
            frames: self.len(),
            mean: self.mean()?,
            p50: self.percentile(50.0)?,
            p95: self.percentile(95.0)?,
            p99: self.percentile(99.0)?,
            worst: self.worst()?,
            hitches: self.over(HITCH_MS),
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrameSummary {
    pub frames: usize,
    pub mean: f32,
    pub p50: f32,
    pub p95: f32,
    pub p99: f32,
    pub worst: f32,
    /// Frames over [`HITCH_MS`].
    pub hitches: usize,
}

/// One part of the app, timed each time it runs.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Timing {
    pub runs: u64,
    pub last_ms: f32,
    pub worst_ms: f32,
    total_ms: f64,
}

impl Timing {
    pub fn mean_ms(&self) -> f32 {
        if self.runs == 0 { 0.0 } else { (self.total_ms / self.runs as f64) as f32 }
    }
}

/// What the slow parts of the app cost: analysis, the rig, uploading the
/// model to the GPU, the connection and collision check.
#[derive(Debug, Clone, Default)]
pub struct Timings {
    entries: BTreeMap<&'static str, Timing>,
}

impl Timings {
    pub fn record(&mut self, name: &'static str, took: Duration) {
        let ms = took.as_secs_f32() * 1000.0;
        let t = self.entries.entry(name).or_default();
        t.runs += 1;
        t.last_ms = ms;
        t.worst_ms = t.worst_ms.max(ms);
        t.total_ms += f64::from(ms);
    }

    /// Run `f`, and record how long it took under `name`.
    pub fn time<T>(&mut self, name: &'static str, f: impl FnOnce() -> T) -> T {
        let start = std::time::Instant::now();
        let out = f();
        self.record(name, start.elapsed());
        out
    }

    pub fn get(&self, name: &str) -> Option<Timing> {
        self.entries.get(name).copied()
    }

    /// Slowest on average first.
    pub fn by_cost(&self) -> Vec<(&'static str, Timing)> {
        let mut out: Vec<_> = self.entries.iter().map(|(k, v)| (*k, *v)).collect();
        out.sort_by(|a, b| b.1.mean_ms().total_cmp(&a.1.mean_ms()).then(a.0.cmp(b.0)));
        out
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }
}

/// Bytes as a person reads them.
pub fn bytes(n: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut value = n as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 { format!("{n} B") } else { format!("{value:.1} {}", UNITS[unit]) }
}

/// A report: titled sections of key and value, written out as plain text
/// to paste into an issue.
#[derive(Debug, Clone, Default)]
pub struct Report {
    pub sections: Vec<(String, Vec<(String, String)>)>,
}

impl Report {
    pub fn section(&mut self, title: &str) -> &mut Vec<(String, String)> {
        self.sections.push((title.to_owned(), Vec::new()));
        &mut self.sections.last_mut().expect("just pushed").1
    }

    /// The report as text, redacted as a log line is (`logs::redact`): it is
    /// made to be pasted somewhere public.
    pub fn to_text(&self) -> String {
        let home = crate::storage::home_dir().map(|h| h.to_string_lossy().into_owned());
        self.to_text_with_home(home.as_deref())
    }

    pub fn to_text_with_home(&self, home: Option<&str>) -> String {
        let width = self.sections.iter().flat_map(|(_, rows)| rows.iter().map(|(k, _)| k.len())).max().unwrap_or(0);
        let mut out = String::new();
        for (title, rows) in &self.sections {
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(&format!("## {title}\n"));
            for (k, v) in rows {
                out.push_str(&format!("{k:<width$}  {}\n", crate::logs::redact(v, home)));
            }
        }
        out
    }
}

/// Everything the diagnostics window keeps between frames.
#[derive(Debug, Clone, Default)]
pub struct Diagnostics {
    pub open: bool,
    pub frames: FrameHistory,
    pub timings: Timings,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentiles_by_nearest_rank() {
        let mut h = FrameHistory::default();
        for ms in 1..=100 {
            h.push(ms as f32);
        }
        assert_eq!(h.percentile(50.0), Some(50.0));
        assert_eq!(h.percentile(95.0), Some(95.0));
        assert_eq!(h.percentile(100.0), Some(100.0));
        assert_eq!(h.percentile(0.0), Some(1.0));
        assert_eq!(h.worst(), Some(100.0));
        assert_eq!(h.over(HITCH_MS), 50);
    }

    #[test]
    fn the_history_keeps_only_the_latest_frames() {
        let mut h = FrameHistory::default();
        for _ in 0..FRAMES {
            h.push(100.0);
        }
        for _ in 0..FRAMES {
            h.push(10.0);
        }
        assert_eq!(h.len(), FRAMES);
        assert_eq!(h.worst(), Some(10.0), "old slow frames have aged out");
        h.push(f32::NAN);
        h.push(-1.0);
        assert_eq!(h.len(), FRAMES, "nonsense is not a frame");
        assert!(FrameHistory::default().summary().is_none());
    }

    #[test]
    fn one_hitch_shows_in_the_tail_not_the_middle() {
        let mut h = FrameHistory::default();
        for _ in 0..99 {
            h.push(16.0);
        }
        h.push(120.0);
        let s = h.summary().unwrap();
        assert_eq!(s.p50, 16.0);
        assert_eq!(s.worst, 120.0);
        assert_eq!(s.hitches, 1);
        assert!(s.mean > 16.0 && s.mean < 18.0);
    }

    #[test]
    fn timings_keep_last_worst_and_mean_and_sort_by_cost() {
        let mut t = Timings::default();
        t.record("rig", Duration::from_millis(30));
        t.record("rig", Duration::from_millis(10));
        t.record("upload", Duration::from_millis(2));
        let rig = t.get("rig").unwrap();
        assert_eq!(rig.runs, 2);
        assert!((rig.last_ms - 10.0).abs() < 0.01);
        assert!((rig.worst_ms - 30.0).abs() < 0.01);
        assert!((rig.mean_ms() - 20.0).abs() < 0.01);
        assert_eq!(t.by_cost()[0].0, "rig");
        assert_eq!(t.time("upload", || 7), 7);
        assert_eq!(t.get("upload").unwrap().runs, 2);
    }

    #[test]
    fn bytes_read_naturally() {
        assert_eq!(bytes(512), "512 B");
        assert_eq!(bytes(2048), "2.0 KB");
        assert_eq!(bytes(5 * 1024 * 1024 + 512 * 1024), "5.5 MB");
    }

    #[test]
    fn a_report_lines_up_its_values() {
        let mut r = Report::default();
        r.section("Frame").push(("p95".into(), "16.0 ms".into()));
        r.section("GPU").push(("geometry".into(), "1.0 MB".into()));
        let text = r.to_text();
        assert!(text.starts_with("## Frame\np95       16.0 ms\n"), "{text}");
        assert!(text.contains("\n## GPU\ngeometry  1.0 MB\n"), "{text}");
    }

    #[test]
    fn a_report_says_nothing_about_where_files_are_or_who_is_signed_in() {
        let mut r = Report::default();
        let rows = r.section("Files");
        rows.push(("library".into(), "/Users/someone/ldraw".into()));
        rows.push(("last error".into(), "Open failed — /Users/someone/Models/Dragon.litor: cut short".into()));
        rows.push(("lefa".into(), "Bearer lefa_9f8e7d6c5b4a39281706f5e4d3c2b1a0".into()));
        let text = r.to_text_with_home(Some("/Users/someone"));
        assert!(!text.contains("someone") && !text.contains("Models") && !text.contains("lefa_9f8e"), "{text}");
        assert!(text.contains("~/ldraw") && text.contains("~/…/Dragon.litor"), "{text}");
    }
}
