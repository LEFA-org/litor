//! The feedback list as the drawer sorts and counts it: which threads are
//! open, unread, need review or are resolved, and in what order they show.
//!
//! Pure: a row from the server, what has been read here (`seen.rs`) and
//! whether a part id is in the open model are all it needs.

use litor_lefa::{Feedback, FeedbackStatus};

use super::seen::ProjectSeen;

/// The drawer's one filter control (FeedbackFilter).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Filter {
    Open,
    Unread,
    NeedsReview,
    Resolved,
    #[default]
    All,
}

impl Filter {
    pub const ALL: [Self; 5] = [Self::Open, Self::Unread, Self::NeedsReview, Self::Resolved, Self::All];
}

/// Where a thread stands, as the drawer files it. Every thread is exactly
/// one of the three; unread is said beside it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    Open,
    NeedsReview,
    Resolved,
}

/// Why a thread needs a look, if it does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Review {
    /// The part it is pinned to is not in this model.
    PartGone,
    /// LEFA carried it to a newer revision where its part changed.
    Server,
}

/// Whether a thread needs the author to look: its part is not in the open
/// model, or LEFA says so. A resolved thread never does; one kept as a
/// general comment no longer does. Never resolved or deleted for it.
pub fn needs_review(f: &Feedback, present: &dyn Fn(u64) -> bool, kept_general: bool) -> Option<Review> {
    if f.status == FeedbackStatus::Resolved || kept_general {
        return None;
    }
    if f.part.is_some_and(|p| !present(p)) {
        return Some(Review::PartGone);
    }
    (f.status == FeedbackStatus::NeedsReview).then_some(Review::Server)
}

/// How a thread is filed.
pub fn standing(f: &Feedback, present: &dyn Fn(u64) -> bool, kept_general: bool) -> Standing {
    if f.status == FeedbackStatus::Resolved {
        Standing::Resolved
    } else if needs_review(f, present, kept_general).is_some() {
        Standing::NeedsReview
    } else {
        Standing::Open
    }
}

/// The counts on the filter chips.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Counts {
    pub open: usize,
    pub unread: usize,
    pub needs_review: usize,
    pub resolved: usize,
    pub all: usize,
}

impl Counts {
    pub fn of(self, filter: Filter) -> usize {
        match filter {
            Filter::Open => self.open,
            Filter::Unread => self.unread,
            Filter::NeedsReview => self.needs_review,
            Filter::Resolved => self.resolved,
            Filter::All => self.all,
        }
    }
}

/// Counts a list of threads.
pub fn counts(rows: &[Feedback], seen: Option<&ProjectSeen>, present: &dyn Fn(u64) -> bool) -> Counts {
    let mut c = Counts { all: rows.len(), ..Counts::default() };
    for f in rows {
        let general = seen.is_some_and(|s| s.is_general(&f.comment_id));
        match standing(f, present, general) {
            Standing::Open => c.open += 1,
            Standing::NeedsReview => c.needs_review += 1,
            Standing::Resolved => c.resolved += 1,
        }
        if is_unread(f, seen) {
            c.unread += 1;
        }
    }
    c
}

/// Not read here: never opened, or a reply has come since it was.
pub fn is_unread(f: &Feedback, seen: Option<&ProjectSeen>) -> bool {
    seen.is_none_or(|s| s.is_unread(&f.comment_id, f.replies.len()))
}

/// Whether a filter keeps a thread.
pub fn keeps(filter: Filter, f: &Feedback, seen: Option<&ProjectSeen>, present: &dyn Fn(u64) -> bool) -> bool {
    let general = seen.is_some_and(|s| s.is_general(&f.comment_id));
    match filter {
        Filter::All => true,
        Filter::Unread => is_unread(f, seen),
        Filter::Open => standing(f, present, general) == Standing::Open,
        Filter::NeedsReview => standing(f, present, general) == Standing::NeedsReview,
        Filter::Resolved => standing(f, present, general) == Standing::Resolved,
    }
}

/// The threads a filter keeps, unread first, then newest first.
pub fn shown<'a>(
    rows: &'a [Feedback],
    filter: Filter,
    seen: Option<&ProjectSeen>,
    present: &dyn Fn(u64) -> bool,
) -> Vec<&'a Feedback> {
    let mut out: Vec<&Feedback> = rows.iter().filter(|f| keeps(filter, f, seen, present)).collect();
    out.sort_by(|a, b| {
        let unread = is_unread(b, seen).cmp(&is_unread(a, seen));
        unread.then_with(|| when(b).cmp(&when(a))).then_with(|| b.number.cmp(&a.number))
    });
    out
}

/// "Written on v3 · you're on v5": a thread written on another revision
/// than the one this copy was last synced from (`base`). `None` when they
/// match, or when this copy has never been synced.
pub fn written_elsewhere(f: &Feedback, base: Option<u32>) -> Option<String> {
    let base = base?;
    (f.revision != base).then(|| {
        crate::i18n::tf("Written on v{n} · you're on v{base}", &[("n", &f.revision), ("base", &base)])
    })
}

/// The threads whose pin has nowhere to go in this model: pinned to a part
/// that is not in it, still open, and not kept as a general comment. They
/// are never drawn on another part; the viewport says how many there are.
pub fn without_a_part<'a>(rows: &'a [Feedback], present: &dyn Fn(u64) -> bool, general: &dyn Fn(&str) -> bool) -> Vec<&'a Feedback> {
    rows.iter().filter(|f| needs_review(f, present, general(&f.comment_id)) == Some(Review::PartGone)).collect()
}

/// Whether a comment's camera stands anywhere: its eye apart from what it
/// looked at. "Show where it was" looks through it.
pub fn has_camera(f: &Feedback) -> bool {
    let (p, t) = (f.camera.position, f.camera.target);
    let d = (0..3).map(|i| (p[i] - t[i]).powi(2)).sum::<f32>();
    d.is_finite() && d > 1e-6
}

/// When a comment was written, in seconds; 0 when it cannot be read.
pub fn when(f: &Feedback) -> u64 {
    crate::app::lefa::remote::iso_seconds(&f.created_at).unwrap_or(0)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::json;

    /// A row as `GET …/feedback` sends it.
    pub(crate) fn row(number: u32, comment: &str, status: &str, part: Option<u64>, replies: usize, at: &str) -> Feedback {
        let replies: Vec<serde_json::Value> =
            (0..replies).map(|i| json!({ "author": "Ben", "body": format!("reply {i}"), "created_at": at })).collect();
        serde_json::from_value(json!({
            "number": number, "status": status, "part": part.map(|p| p.to_string()), "other_part": null,
            "anchor_kind": "part", "local_point": [0, 0, 0], "local_normal": null,
            "camera": { "position": [0, 0, 100], "target": [0, 0, 0], "fov": 40 },
            "pose": null, "rebase": null, "revision": 4, "model_hash": null, "comment_id": comment,
            "body": "Looks loose", "created_at": at, "author": "Ana", "target_kind": "project",
            "target_id": "p1", "replies": replies
        }))
        .expect("a canned row")
    }

    fn rows() -> Vec<Feedback> {
        vec![
            row(1, "c1", "open", Some(10), 0, "2026-11-29T01:00:00.000Z"),
            row(2, "c2", "open", Some(11), 2, "2026-11-29T02:00:00.000Z"),
            row(3, "c3", "needs_review", Some(10), 0, "2026-11-29T03:00:00.000Z"),
            // Open on LEFA, but its part is not in this model.
            row(4, "c4", "open", Some(99), 0, "2026-11-29T04:00:00.000Z"),
            row(5, "c5", "resolved", Some(99), 1, "2026-11-29T05:00:00.000Z"),
            row(6, "c6", "open", None, 0, "2026-11-29T06:00:00.000Z"),
        ]
    }

    fn present(id: u64) -> bool {
        id == 10 || id == 11
    }

    #[test]
    fn needs_review_is_a_gone_part_or_the_servers_word() {
        let r = rows();
        assert_eq!(needs_review(&r[0], &present, false), None);
        assert_eq!(needs_review(&r[2], &present, false), Some(Review::Server));
        assert_eq!(needs_review(&r[3], &present, false), Some(Review::PartGone));
        assert_eq!(needs_review(&r[4], &present, false), None, "resolved stays resolved");
        assert_eq!(needs_review(&r[5], &present, false), None, "a surface pin has no part to lose");
        assert_eq!(needs_review(&r[3], &present, true), None, "kept as a general comment");
    }

    #[test]
    fn a_thread_on_another_revision_says_so() {
        let r = rows();
        // Every canned row is on v4.
        assert_eq!(written_elsewhere(&r[0], Some(4)), None, "the same revision says nothing");
        assert_eq!(written_elsewhere(&r[0], Some(6)).as_deref(), Some("Written on v4 · you're on v6"));
        assert_eq!(written_elsewhere(&r[0], Some(2)).as_deref(), Some("Written on v4 · you're on v2"), "an older copy too");
        assert_eq!(written_elsewhere(&r[0], None), None, "never synced: nothing to compare with");
    }

    #[test]
    fn a_pin_whose_part_is_gone_goes_on_no_other_part() {
        let r = rows();
        let none = |_: &str| false;
        let gone: Vec<&str> = without_a_part(&r, &present, &none).iter().map(|f| f.comment_id.as_str()).collect();
        // c4: open, part 99 is not here. c5 is resolved; c3's part is here
        // (LEFA's own review); c6 has no part at all.
        assert_eq!(gone, ["c4"]);
        let kept = |id: &str| id == "c4";
        assert!(without_a_part(&r, &present, &kept).is_empty(), "kept as a general comment");
        assert!(has_camera(&r[3]));
        let mut blind = r[3].clone();
        blind.camera.position = blind.camera.target;
        assert!(!has_camera(&blind), "a camera that stands on its target shows nothing");
    }

    #[test]
    fn the_chips_count_each_thread_once() {
        let r = rows();
        let mut seen = ProjectSeen::default();
        seen.mark_read("c1", 0);
        seen.mark_read("c2", 1); // a reply came since
        seen.mark_read("c5", 1);
        let c = counts(&r, Some(&seen), &present);
        assert_eq!(c, Counts { open: 3, unread: 4, needs_review: 2, resolved: 1, all: 6 });
        assert_eq!(c.open + c.needs_review + c.resolved, c.all);
        // Nothing read on this machine yet: everything is unread.
        assert_eq!(counts(&r, None, &present).unread, 6);
        // Keeping c4 as a general comment moves it to open.
        seen.keep_general("c4");
        let c = counts(&r, Some(&seen), &present);
        assert_eq!((c.open, c.needs_review), (4, 1));
    }

    #[test]
    fn unread_comes_first_then_the_newest() {
        let r = rows();
        let mut seen = ProjectSeen::default();
        for id in ["c3", "c4", "c6"] {
            seen.mark_read(id, 0);
        }
        let order: Vec<&str> = shown(&r, Filter::All, Some(&seen), &present).iter().map(|f| f.comment_id.as_str()).collect();
        assert_eq!(order, ["c5", "c2", "c1", "c6", "c4", "c3"]);
        let unread: Vec<&str> = shown(&r, Filter::Unread, Some(&seen), &present).iter().map(|f| f.comment_id.as_str()).collect();
        assert_eq!(unread, ["c5", "c2", "c1"]);
        let review: Vec<&str> = shown(&r, Filter::NeedsReview, Some(&seen), &present).iter().map(|f| f.comment_id.as_str()).collect();
        assert_eq!(review, ["c4", "c3"]);
        assert_eq!(shown(&r, Filter::Resolved, Some(&seen), &present).len(), 1);
    }
}
