//! Feedback and the exports to LEFA: owned by the feedback agent.
//!
//! Each `LefaAction` of this work calls one method here from
//! `LitorApp::lefa_dispatch` (`mod.rs`). The drawing is
//! `ui/lefa_feedback.rs`.
//!
//! # Feedback (LF-11, 12)
//!
//! LEFA's comments are pinned to a part by its stable `PartInstanceId`, at a
//! point in the part's own frame. Litor reads them through [`Jobs`] when the
//! drawer opens, on Refresh, and in the background while the open document
//! is linked and Preferences > Check for new feedback is on. Each read sends
//! the last answer's `ETag`, and a LEFA that keeps them answers 304 when
//! nothing changed, so the check runs every minute and slows to every five
//! when nothing has changed for a while; a LEFA without `ETag`s is asked
//! every five minutes, in full, as before. Offline, nothing is asked (the
//! account is retried on its own). New unread threads come in as one quiet
//! toast; nothing opens by itself.
//!
//! - The drawer replaces the left dock in every workspace, without
//!   switching workspace (`app.rs` asks [`LitorApp::feedback_drawer`]).
//! - Pins are an egui overlay over the viewport (`pins.rs` for where):
//!   `litor_render` knows nothing of them.
//! - What has been read is this machine's note (`seen.rs`).
//! - Replies, resolve, reopen and re-attach go to LEFA; a comment is never
//!   resolved or deleted for the author.
//!
//! # Exports (LF-17, 17b, 18)
//!
//! Photos from PHOTO's shots, the manual's PDF and a Wanted list from the
//! parts: `exports.rs`.

pub mod pins;
pub mod seen;
pub mod threads;
pub mod wanted;
mod exports;
mod headless;

pub use exports::{MadeFrom, manual_mismatch};

use std::collections::HashSet;
use std::time::{Duration, Instant};

use litor_lefa::{Client, Feedback as Row, FeedbackReply, FeedbackStatus, Fresh, Job, Jobs, LefaError};
use litor_model::PartInstanceId;

use self::seen::Seen;
use self::threads::{Filter, Review};
use super::{Lefa, LefaAction};
use crate::app::LitorApp;
use crate::camera::OrbitCamera;
use crate::i18n::{plural, t, tf};
use crate::ui::lefa::AccountShown;
use crate::ui::lefa_feedback::{self as view, Body, DetailView, DrawerAction, DrawerView, ListView, PinLook, ThreadRow};

pub use exports::Exports;

/// How often a linked project is asked for new feedback, while the check is
/// on: the slowest pace, and the only one for a LEFA that sends no `ETag`
/// (each ask is then the whole list).
pub const CHECK_EVERY: Duration = Duration::from_secs(5 * 60);
/// The quickest pace, for a LEFA that answers an unchanged list with 304:
/// right after something changed, and while the drawer is open.
pub const CHECK_QUICK: Duration = Duration::from_secs(60);

/// When the next background check is due, after `quiet` checks in a row
/// that found nothing new: every minute, then doubling up to
/// [`CHECK_EVERY`]. Without an `ETag` it is always `CHECK_EVERY`.
pub fn check_interval(has_etag: bool, quiet: u32, open: bool) -> Duration {
    if !has_etag {
        return CHECK_EVERY;
    }
    if open {
        return CHECK_QUICK;
    }
    let factor = 1u32 << quiet.saturating_sub(1).min(8);
    (CHECK_QUICK * factor).min(CHECK_EVERY)
}

/// A write to a thread, while it is on its way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Write {
    Reply,
    Status(FeedbackStatus),
    Reattach,
}

/// What a write came back with.
#[derive(Debug)]
enum Written {
    Reply(litor_lefa::Reply),
    Row(Box<Row>),
}

/// The feedback of the open document's project, and the drawer's state.
pub struct Feedback {
    /// The drawer is open.
    pub open: bool,
    pub filter: Filter,
    /// The thread open in the drawer, by comment id.
    pub selected: Option<String>,
    /// As last read, for [`Feedback::project`].
    pub rows: Vec<Row>,
    /// The project the rows are of.
    pub project: Option<String>,
    /// When they were read, in seconds since the epoch.
    pub loaded_at: Option<u64>,
    loading: Option<Job<Fresh<Vec<Row>>>>,
    /// Why the last read failed.
    pub error: Option<String>,
    checked: Option<Instant>,
    /// The last answer's `ETag`, sent back so an unchanged list is a 304.
    pub etag: Option<String>,
    /// Checks in a row that found nothing new (or failed): the background
    /// check slows down with each ([`check_interval`]).
    pub quiet: u32,
    pub seen: Seen,
    /// Resolved pins are drawn too.
    pub show_resolved: bool,
    /// The reply being written.
    pub reply: String,
    writing: Option<(String, Write, Job<Written>)>,
    /// The last write that failed: its comment id and why.
    pub write_error: Option<(String, String)>,
    /// Waiting for a click on the part this comment should follow.
    pub picking: Option<String>,
    /// The view before Show in viewport moved it.
    saved_view: Option<OrbitCamera>,
    /// The comment whose camera the viewport is looking through.
    pub camera_from: Option<String>,
    /// "2 new comments on Voltron", until shown or dismissed.
    pub toast: Option<String>,
    /// Threads already told about, with their reply counts.
    toasted: HashSet<String>,
    pub exports: Exports,
    /// The status bar's line while an upload of ours runs.
    pub(crate) exports_activity: Option<String>,
    /// Never ask LEFA: the rows are canned (headless screenshots).
    pub(crate) canned: bool,
}

impl Default for Feedback {
    /// Nothing read, and what is read kept in memory: tests, screenshots.
    fn default() -> Self {
        Self {
            open: false,
            filter: Filter::default(),
            selected: None,
            rows: Vec::new(),
            project: None,
            loaded_at: None,
            loading: None,
            error: None,
            checked: None,
            etag: None,
            quiet: 0,
            seen: Seen::default(),
            show_resolved: false,
            reply: String::new(),
            writing: None,
            write_error: None,
            picking: None,
            saved_view: None,
            camera_from: None,
            toast: None,
            toasted: HashSet::new(),
            exports: Exports::default(),
            exports_activity: None,
            canned: false,
        }
    }
}

/// What the drawer needs from the app around it.
pub struct Context<'a> {
    pub account: AccountShown,
    /// The open document is linked to [`Context::project`].
    pub linked: bool,
    /// The project's name: "Voltron".
    pub name: &'a str,
    pub server: &'a str,
    pub project: &'a str,
    /// The account's handle, for "Replies post to LEFA as @creator."
    pub handle: &'a str,
    /// The document is linked by another account than this one: its handle
    /// (empty when the link did not keep it). Its feedback is not this
    /// account's to read.
    pub other_account: Option<&'a str>,
    /// The revision this copy was last synced from (the link's base): a
    /// thread written on another one says so.
    pub base: Option<u32>,
    pub now: u64,
    /// Whether a part id is in the open model.
    pub present: &'a dyn Fn(u64) -> bool,
    /// A part's name and the submodel it is in, when it is in the model.
    pub part: &'a dyn Fn(u64) -> Option<(String, Option<String>)>,
}

impl Feedback {
    /// With what has been read on this machine.
    pub fn new() -> Self {
        Self { seen: Seen::load(), ..Self::default() }
    }

    /// Feedback is being read.
    pub fn loading(&self) -> bool {
        self.loading.is_some()
    }

    /// A write is on its way.
    pub fn writing(&self) -> Option<(&str, Write)> {
        self.writing.as_ref().map(|(id, w, _)| (id.as_str(), *w))
    }

    pub fn row(&self, comment: &str) -> Option<&Row> {
        self.rows.iter().find(|r| r.comment_id == comment)
    }

    /// Read the project's feedback, in the background.
    pub fn load(&mut self, client: Client, jobs: &Jobs, project: &str) {
        if self.project.as_deref() != Some(project) {
            self.forget();
            self.project = Some(project.to_owned());
        }
        self.checked = Some(Instant::now());
        if self.loading.is_some() || self.canned {
            return;
        }
        let id = project.to_owned();
        let etag = self.etag.clone();
        self.loading = Some(jobs.run(move |_| client.feedback_fresh(&id, None, etag.as_deref())));
    }

    /// Another project, or none: nothing read is about it.
    pub fn forget(&mut self) {
        self.rows.clear();
        self.project = None;
        self.loaded_at = None;
        self.loading = None;
        self.error = None;
        self.selected = None;
        self.writing = None;
        self.write_error = None;
        self.picking = None;
        self.toast = None;
        self.toasted.clear();
        self.checked = None;
        self.etag = None;
        self.quiet = 0;
    }

    /// How long the background check waits after the last read.
    pub fn check_every(&self) -> Duration {
        check_interval(self.etag.is_some(), self.quiet, self.open)
    }

    /// Time for the background check.
    pub fn check_due(&self) -> bool {
        self.loading.is_none() && self.checked.is_none_or(|at| at.elapsed() >= self.check_every())
    }

    /// How long until the next check is due.
    pub fn next_check(&self) -> Duration {
        self.checked.map_or(Duration::ZERO, |at| self.check_every().saturating_sub(at.elapsed()))
    }

    /// Whatever finished since the last frame. `name` is the project's name,
    /// for the toast.
    pub fn poll(&mut self, lefa: &mut Lefa, server: &str, name: &str) {
        if let Some(job) = &mut self.loading
            && let Some(result) = job.poll()
        {
            self.loading = None;
            match result {
                Ok(Fresh::Changed { rows, etag }) => {
                    // A LEFA without ETags answers in full every time: only
                    // different rows count as something new.
                    self.quiet = if etag.is_none() && rows == self.rows { self.quiet.saturating_add(1) } else { 0 };
                    self.rows = rows;
                    self.etag = etag;
                    self.loaded_at = Some(super::now());
                    self.error = None;
                    self.announce(server, name);
                }
                Ok(Fresh::Unchanged) => {
                    self.quiet = self.quiet.saturating_add(1);
                    self.loaded_at = Some(super::now());
                    self.error = None;
                }
                Err(e) => {
                    lefa.note_error(&e);
                    self.quiet = self.quiet.saturating_add(1);
                    self.error = Some(crate::app::reasons::lefa(&e));
                }
            }
        }
        if let Some((comment, what, job)) = &mut self.writing
            && let Some(result) = job.poll()
        {
            let (comment, what) = (comment.clone(), *what);
            self.writing = None;
            match result {
                Ok(done) => self.written(server, &comment, what, done),
                Err(e) => {
                    // A refused token turns the account to Reconnect needed;
                    // the line says what did not happen.
                    lefa.note_error(&e);
                    self.write_error = Some((comment, write_failed(what, &e)));
                    if what == Write::Reattach {
                        self.picking = None;
                    }
                }
            }
        }
    }

    /// Unread threads not yet told about: one toast for them, unless the
    /// drawer is open already.
    fn announce(&mut self, server: &str, name: &str) {
        let Some(project) = &self.project else { return };
        let seen = self.seen.project(server, project);
        let fresh: Vec<String> = self
            .rows
            .iter()
            .filter(|f| threads::is_unread(f, seen))
            .map(|f| format!("{}#{}", f.comment_id, f.replies.len()))
            .filter(|key| !self.toasted.contains(key))
            .collect();
        if fresh.is_empty() {
            return;
        }
        if !self.open {
            self.toast = Some(plural(fresh.len(), "{n} new comment on {name}", "{n} new comments on {name}").replace("{name}", name));
        }
        self.toasted.extend(fresh);
    }

    fn written(&mut self, server: &str, comment: &str, what: Write, done: Written) {
        self.write_error = None;
        let project = self.project.clone().unwrap_or_default();
        match done {
            Written::Reply(reply) => {
                if let Some(row) = self.rows.iter_mut().find(|r| r.comment_id == comment) {
                    row.replies.push(FeedbackReply { author: reply.author, body: reply.body, created_at: reply.created_at });
                    let n = row.replies.len();
                    // One's own reply is read.
                    self.seen.mark_read(server, &project, comment, n);
                    self.toasted.insert(format!("{comment}#{n}"));
                }
                self.reply.clear();
            }
            Written::Row(row) => {
                if what == Write::Reattach {
                    self.picking = None;
                }
                match self.rows.iter_mut().find(|r| r.comment_id == comment) {
                    Some(slot) => {
                        // A row without its replies keeps the ones known.
                        let replies = std::mem::take(&mut slot.replies);
                        *slot = *row;
                        if slot.replies.is_empty() {
                            slot.replies = replies;
                        }
                    }
                    None => self.rows.push(*row),
                }
            }
        }
    }

    /// Send the reply being written.
    pub fn send_reply(&mut self, client: Client, jobs: &Jobs, comment: &str) {
        let body = self.reply.trim().to_owned();
        let Some(project) = self.project.clone() else { return };
        if body.is_empty() || self.writing.is_some() {
            return;
        }
        let id = comment.to_owned();
        let job = jobs.run(move |_| client.reply(&project, &id, &body).map(Written::Reply));
        self.writing = Some((comment.to_owned(), Write::Reply, job));
    }

    /// Resolve or reopen a thread.
    pub fn set_status(&mut self, client: Client, jobs: &Jobs, comment: &str, status: FeedbackStatus) {
        let Some(project) = self.project.clone() else { return };
        if self.writing.is_some() {
            return;
        }
        let id = comment.to_owned();
        let job = jobs.run(move |_| client.set_feedback_status(&project, &id, status).map(|r| Written::Row(Box::new(r))));
        self.writing = Some((comment.to_owned(), Write::Status(status), job));
    }

    /// Re-attach a thread to `part`, at a point on it (part frame, mm).
    pub fn reattach(&mut self, client: Client, jobs: &Jobs, comment: &str, part: u64, point: [f32; 3], normal: Option<[f32; 3]>) {
        let Some(project) = self.project.clone() else { return };
        if self.writing.is_some() {
            return;
        }
        let id = comment.to_owned();
        let job = jobs.run(move |_| client.reattach_feedback_at(&project, &id, part, point, normal).map(|r| Written::Row(Box::new(r))));
        self.writing = Some((comment.to_owned(), Write::Reattach, job));
    }

    /// Open a thread: it is read now.
    pub fn select(&mut self, comment: &str, server: &str) {
        if self.selected.as_deref() != Some(comment) {
            self.reply.clear();
            self.write_error = None;
            self.picking = None;
        }
        self.selected = Some(comment.to_owned());
        if let (Some(project), Some(row)) = (self.project.clone(), self.row(comment)) {
            let n = row.replies.len();
            self.seen.mark_read(server, &project, comment, n);
        }
    }

    /// Keep a thread as a general comment: its pin is hidden here, and it
    /// no longer asks for a part. Nothing changes on LEFA.
    pub fn keep_general(&mut self, comment: &str, server: &str) {
        if let Some(project) = self.project.clone() {
            self.seen.keep_general(server, &project, comment);
        }
        self.picking = None;
    }

    /// Whether a thread is kept as a general comment here.
    pub fn is_general(&self, server: &str, comment: &str) -> bool {
        self.project.as_deref().and_then(|p| self.seen.project(server, p)).is_some_and(|s| s.is_general(comment))
    }

    /// The drawer's own actions, which need nothing but this state. True when
    /// it was one of them.
    pub fn apply(&mut self, action: &DrawerAction, server: &str) -> bool {
        match action {
            DrawerAction::Filter(f) => self.filter = *f,
            DrawerAction::ShowResolved(on) => self.show_resolved = *on,
            DrawerAction::Select(id) => self.select(id, server),
            DrawerAction::Back => {
                self.selected = None;
                self.picking = None;
            }
            DrawerAction::CancelPick => self.picking = None,
            DrawerAction::KeepGeneral => {
                if let Some(id) = self.selected.clone() {
                    self.keep_general(&id, server);
                }
            }
            _ => return false,
        }
        true
    }

    /// Any thread unread: the rail's dot.
    pub fn any_unread(&self, server: &str) -> bool {
        let seen = self.project.as_deref().and_then(|p| self.seen.project(server, p));
        self.rows.iter().any(|f| threads::is_unread(f, seen))
    }

    /// The drawer, as it is drawn.
    pub fn view(&self, cx: &Context<'_>) -> DrawerView {
        let mut out = DrawerView {
            project: cx.name.to_owned(),
            under: cx.name.to_owned(),
            footer: t("Comments are written on LEFA. Reply or resolve here.").to_owned(),
            linked: cx.linked && cx.account.has_account(),
            loading: self.loading.is_some(),
            body: Body::SignedOut,
        };
        if !cx.account.has_account() {
            out.linked = false;
            return out;
        }
        if let Some(handle) = cx.other_account {
            out.linked = false;
            out.under = format!("{} · {}", cx.name, crate::app::lefa::other_account_words(handle));
            out.body = Body::OtherAccount(handle.to_owned());
            return out;
        }
        if !cx.linked {
            out.under = tf("{name} · not on LEFA", &[("name", &cx.name)]);
            out.body = Body::NotLinked;
            return out;
        }
        out.under = tf("{name} · from LEFA", &[("name", &cx.name)]);
        let seen = self.seen.project(cx.server, cx.project);
        let general = |id: &str| seen.is_some_and(|s| s.is_general(id));
        if let Some(row) = self.selected.as_deref().and_then(|id| self.row(id)) {
            out.under = format!("{} · {}", cx.name, replies_words(row.replies.len()));
            out.footer = tf("Replies post to LEFA as @{handle}.", &[("handle", &cx.handle)]);
            out.body = Body::Detail(Box::new(self.detail(row, cx, general(&row.comment_id))));
            return out;
        }
        if self.rows.is_empty() && self.loaded_at.is_some() && self.error.is_none() {
            out.body = Body::Empty;
            return out;
        }
        let counts = threads::counts(&self.rows, seen, cx.present);
        let rows = threads::shown(&self.rows, self.filter, seen, cx.present)
            .into_iter()
            .map(|f| {
                let review = threads::needs_review(f, cx.present, general(&f.comment_id));
                ThreadRow {
                    id: f.comment_id.clone(),
                    number: f.number,
                    author: f.author.clone(),
                    meta: meta(f.revision, &f.created_at, cx.now),
                    body: f.body.clone(),
                    part: f.part.and_then(|p| (cx.part)(p)).map(|(name, sub)| match sub {
                        Some(sub) => format!("{name} · {sub}"),
                        None => name,
                    }),
                    review: review.map(|r| match r {
                        Review::PartGone => t("Needs review · part not in this model").to_owned(),
                        Review::Server => t("Needs review · the part changed").to_owned(),
                    }),
                    elsewhere: threads::written_elsewhere(f, cx.base),
                    replies: f.replies.len(),
                    unread: threads::is_unread(f, seen),
                    resolved: f.status == FeedbackStatus::Resolved,
                    selected: false,
                }
            })
            .collect();
        out.body = Body::List(ListView {
            counts,
            filter: self.filter,
            updated: self.loaded_at.map(|at| tf("Updated {when}", &[("when", &crate::ui::home::ago(cx.now, at))])).unwrap_or_default(),
            rows,
            error: self.error.clone(),
            show_resolved: self.show_resolved,
        });
        out
    }

    fn detail(&self, row: &Row, cx: &Context<'_>, general: bool) -> DetailView {
        let review = threads::needs_review(row, cx.present, general);
        let written = tf("written on v{n}", &[("n", &row.revision)]);
        let part = row.part.map(|id| match (cx.part)(id) {
            Some((name, Some(sub))) => (name, format!("{sub} · {written}")),
            Some((name, None)) => (name, written),
            None => (t("A part no longer in this model").to_owned(), written),
        });
        let mine = |author: &str| !cx.handle.is_empty() && (author == cx.handle || author.trim_start_matches('@') == cx.handle);
        DetailView {
            number: row.number,
            part,
            review: review.map(|r| match r {
                Review::PartGone => t("This part isn't in this model. Pick the part it should follow, or leave it.").to_owned(),
                Review::Server => t("This part changed since the comment was written. Pick the part it should follow, or leave it.").to_owned(),
            }),
            picking: self.picking.as_deref() == Some(&row.comment_id),
            can_show: row.part.is_none_or(|p| (cx.present)(p)) && review.is_none(),
            // LEFA keeps no position for a part that is gone here, so no pin
            // can be drawn for it; what the author was looking at can be.
            show_where: review == Some(Review::PartGone) && threads::has_camera(row),
            elsewhere: threads::written_elsewhere(row, cx.base),
            author: row.author.clone(),
            meta: meta(row.revision, &row.created_at, cx.now),
            body: row.body.clone(),
            replies: row
                .replies
                .iter()
                .map(|r| {
                    let when = when_words(&r.created_at, cx.now);
                    let meta = if mine(&r.author) { tf("you · {when}", &[("when", &when)]) } else { when };
                    (r.author.clone(), meta, r.body.clone())
                })
                .collect(),
            resolved: row.status == FeedbackStatus::Resolved,
            busy: self.writing.as_ref().is_some_and(|(id, _, _)| id == &row.comment_id),
            error: self.write_error.as_ref().filter(|(id, _)| id == &row.comment_id).map(|(_, e)| e.clone()),
        }
    }
}

/// "on v4 · 20 min ago".
fn meta(revision: u32, created_at: &str, now: u64) -> String {
    let when = when_words(created_at, now);
    if when.is_empty() { tf("on v{n}", &[("n", &revision)]) } else { tf("on v{n} · {when}", &[("n", &revision), ("when", &when)]) }
}

fn when_words(created_at: &str, now: u64) -> String {
    super::remote::iso_seconds(created_at).map(|at| crate::ui::home::ago(now, at)).unwrap_or_default()
}

fn replies_words(n: usize) -> String {
    if n == 0 { t("no replies").to_owned() } else { plural(n, "{n} reply", "{n} replies") }
}

/// What the inline error line says when a write fails.
fn write_failed(what: Write, e: &LefaError) -> String {
    if e.is_unauthorized() {
        return t("LEFA refused the saved token. Connect again, then try once more.").to_owned();
    }
    if e.is_offline() {
        return t("LEFA cannot be reached right now. Try again in a moment.").to_owned();
    }
    let e = crate::app::reasons::lefa(e);
    match what {
        Write::Reply => tf("The reply was not sent — {e}", &[("e", &e)]),
        Write::Status(FeedbackStatus::Resolved) => tf("The thread was not resolved — {e}", &[("e", &e)]),
        Write::Status(_) => tf("The thread was not reopened — {e}", &[("e", &e)]),
        Write::Reattach => tf("The pin was not moved — {e}", &[("e", &e)]),
    }
}

// ---------------------------------------------------------------------------
// on the app
// ---------------------------------------------------------------------------

impl LitorApp {
    /// `LefaAction::OpenFeedback`: the drawer, over whichever workspace is
    /// showing. Reads the feedback when there is a project to read.
    pub(crate) fn lefa_open_feedback(&mut self) {
        self.lefa_feedback.open = true;
        self.lefa_feedback.toast = None;
        self.feedback_refresh();
    }

    /// The open document's project, when it is on the LEFA signed in to.
    /// Not when another account linked it: its feedback is that account's.
    pub(crate) fn feedback_project(&self) -> Option<String> {
        let link = self.lefa_link.as_ref()?;
        let same = litor_lefa::token::server_key(&link.server) == litor_lefa::token::server_key(self.lefa.server_url());
        (same && self.lefa_other_account().is_none()).then(|| link.project_id.clone())
    }

    /// Read the feedback again, if there is a project and an account.
    fn feedback_refresh(&mut self) {
        let Some(project) = self.feedback_project() else { return };
        if !self.lefa.is_connected() {
            return;
        }
        let Some(client) = self.lefa.client() else { return };
        let jobs = self.lefa.jobs().clone();
        self.lefa_feedback.load(client, &jobs, &project);
    }

    /// The linked project's name, as LEFA has it, else the document's.
    pub(crate) fn feedback_name(&self, project: Option<&str>) -> String {
        project
            .and_then(|id| self.lefa.projects().and_then(|all| all.iter().find(|p| p.id == id)).map(|p| p.title.clone()))
            .or_else(|| self.document_name())
            .unwrap_or_else(|| t("Untitled").to_owned())
    }

    /// Every frame: what finished, the background check, and the export
    /// dialogs.
    pub(crate) fn lefa_feedback_frame(&mut self, ctx: &egui::Context) {
        let project = self.feedback_project();
        // Another document, or none linked: nothing read is about it.
        if self.lefa_feedback.project.is_some() && self.lefa_feedback.project != project {
            self.lefa_feedback.forget();
            self.feedback_back_to_my_view();
        }
        let name = self.feedback_name(project.as_deref());
        let server = self.lefa.server_url().to_owned();
        self.lefa_feedback.poll(&mut self.lefa, &server, &name);
        // The background check waits for the token to have been read for
        // something the person did: it is not worth a keychain question.
        if project.is_some() && self.lefa.is_connected() && self.lefa.token_is_read() && self.settings.lefa.check_feedback {
            if self.lefa_feedback.check_due() {
                self.feedback_refresh();
            }
            ctx.request_repaint_after(self.lefa_feedback.next_check().max(Duration::from_secs(1)));
        }
        if self.lefa_feedback.loading() || self.lefa_feedback.writing().is_some() {
            ctx.request_repaint_after(Duration::from_millis(200));
        }
        self.lefa_export_windows(ctx);
    }

    /// The rail's Feedback button: open the drawer, or put it away.
    pub(crate) fn feedback_rail_click(&mut self) {
        if self.lefa_feedback.open {
            self.lefa_feedback.open = false;
            self.lefa_feedback.picking = None;
        } else {
            self.lefa.request(LefaAction::OpenFeedback);
        }
    }

    /// Anything unread: the rail's white dot.
    pub(crate) fn feedback_unread(&self) -> bool {
        self.feedback_project().is_some() && self.lefa_feedback.any_unread(self.lefa.server_url())
    }

    /// The drawer, in the left dock's place.
    pub(crate) fn feedback_drawer(&mut self, ui: &mut egui::Ui) {
        let project = self.feedback_project();
        let name = self.feedback_name(project.as_deref());
        let server = self.lefa.server_url().to_owned();
        let handle = self.lefa.me().map(|m| m.user.handle.clone()).unwrap_or_default();
        let model = self.workspace.model();
        let catalog = &self.catalog;
        let present = |id: u64| model.get(PartInstanceId(id)).is_some();
        let part = |id: u64| {
            let inst = model.get(PartInstanceId(id))?;
            let sub = (inst.submodel != litor_model::SubmodelId::ROOT)
                .then(|| model.submodel(inst.submodel).map(|s| s.name.clone()))
                .flatten();
            Some((catalog.description(inst.part).to_owned(), sub))
        };
        let project_id = project.clone().unwrap_or_default();
        let other = self.lefa_other_account();
        let cx = Context {
            other_account: other.as_deref(),
            base: self.lefa_link.as_ref().and_then(|l| l.base_revision),
            account: AccountShown::of(self.lefa.account()),
            linked: project.is_some(),
            name: &name,
            server: &server,
            project: &project_id,
            handle: &handle,
            now: super::now(),
            present: &present,
            part: &part,
        };
        let mut shown = self.lefa_feedback.view(&cx);
        if let Body::List(list) = &mut shown.body {
            let selected = self.lefa_feedback.selected.clone();
            for row in &mut list.rows {
                row.selected = selected.as_deref() == Some(row.id.as_str());
            }
        }
        let mut reply = std::mem::take(&mut self.lefa_feedback.reply);
        let action = view::drawer(ui, &shown, &mut reply);
        self.lefa_feedback.reply = reply;
        if let Some(action) = action {
            self.feedback_action(action);
        }
    }

    fn feedback_action(&mut self, action: DrawerAction) {
        let server = self.lefa.server_url().to_owned();
        if let DrawerAction::Select(id) = &action {
            self.feedback_select_part(id);
        }
        if self.lefa_feedback.apply(&action, &server) {
            if action == DrawerAction::Back {
                self.feedback_back_to_my_view();
            }
            return;
        }
        let selected = self.lefa_feedback.selected.clone();
        let client = self.lefa.client();
        let jobs = self.lefa.jobs().clone();
        match action {
            DrawerAction::Close => {
                self.lefa_feedback.open = false;
                self.lefa_feedback.picking = None;
            }
            DrawerAction::Refresh => self.feedback_refresh(),
            DrawerAction::OpenOnLefa => {
                if let Some(project) = self.feedback_project() {
                    self.lefa_open_web(&format!("/projects/{project}"));
                }
            }
            DrawerAction::Connect => self.lefa.request(LefaAction::Connect),
            DrawerAction::Link => self.lefa.request(LefaAction::Link { project: None }),
            DrawerAction::ShowInViewport | DrawerAction::ShowWhereItWas => {
                if let Some(id) = selected {
                    self.feedback_show(&id);
                }
            }
            DrawerAction::PickPart => {
                if let Some(id) = selected {
                    self.lefa_feedback.picking = Some(id);
                    self.status = t("Click the part this comment should follow. Esc cancels.").into();
                }
            }
            DrawerAction::SendReply | DrawerAction::Resolve | DrawerAction::Reopen => {
                let (Some(id), Some(client)) = (selected, client) else {
                    self.lefa_require_connection();
                    return;
                };
                match action {
                    DrawerAction::SendReply => self.lefa_feedback.send_reply(client, &jobs, &id),
                    DrawerAction::Resolve => self.lefa_feedback.set_status(client, &jobs, &id, FeedbackStatus::Resolved),
                    _ => self.lefa_feedback.set_status(client, &jobs, &id, FeedbackStatus::Open),
                }
            }
            _ => {}
        }
    }

    /// Clicking a thread selects its part, as a click on the part would.
    fn feedback_select_part(&mut self, comment: &str) {
        let Some(part) = self.lefa_feedback.row(comment).and_then(|r| r.part) else { return };
        let id = PartInstanceId(part);
        if self.workspace.model().get(id).is_some() {
            self.selection.set_one(Some(id));
        }
    }

    /// Show in viewport: the part selected, and the camera where the comment
    /// was written from. "Back to my view" puts the camera back.
    pub(crate) fn feedback_show(&mut self, comment: &str) {
        let Some(row) = self.lefa_feedback.row(comment).cloned() else { return };
        if let Some(part) = row.part
            && self.workspace.model().get(PartInstanceId(part)).is_some()
        {
            self.selection.set_one(Some(PartInstanceId(part)));
            if self.tab == super::super::Tab::Build {
                self.inspector.state.tab = crate::ui::inspector::Tab::Selection;
            }
        }
        if self.camera_locked() {
            self.status = t("The camera is locked — untick Camera lock in Photo to move it.").into();
            return;
        }
        if self.lefa_feedback.saved_view.is_none() {
            self.lefa_feedback.saved_view = Some(self.camera);
        }
        self.camera = pins::orbit_from(&row.camera, self.camera);
        self.lefa_feedback.camera_from = Some(comment.to_owned());
    }

    /// Back to my view: the camera as it was before Show in viewport.
    pub(crate) fn feedback_back_to_my_view(&mut self) {
        if let Some(camera) = self.lefa_feedback.saved_view.take() {
            self.camera = camera;
        }
        self.lefa_feedback.camera_from = None;
    }

    /// Over the viewport: the pins while the drawer is open, the camera
    /// chip, the pick chip and the new-feedback toast.
    pub(crate) fn feedback_overlay(&mut self, ui: &mut egui::Ui, frame: egui::Rect, view_proj: glam::Mat4) {
        let ctx = ui.ctx().clone();
        if let Some(text) = self.lefa_feedback.toast.clone() {
            match view::toast(&ctx, frame, &text) {
                Some(view::ToastAction::Show) => {
                    self.lefa_feedback.toast = None;
                    self.lefa_feedback.filter = Filter::Unread;
                    self.lefa_feedback.selected = None;
                    self.lefa.request(LefaAction::OpenFeedback);
                }
                Some(view::ToastAction::Dismiss) => self.lefa_feedback.toast = None,
                None => {}
            }
        }
        let model = self.workspace.model();
        let present = |id: u64| model.get(PartInstanceId(id)).is_some();
        let mut chip = false;
        if let Some(comment) = self.lefa_feedback.camera_from.clone() {
            chip = true;
            // Through the camera of a pin with nowhere to go: say why no pin
            // shows where the viewport is looking.
            let gone = self.lefa_feedback.row(&comment).filter(|r| r.part.is_some_and(|p| !present(p))).map(|r| r.number);
            if view::camera_chip(&ctx, frame, gone) {
                self.feedback_back_to_my_view();
            }
        }
        if let Some(comment) = self.lefa_feedback.picking.clone() {
            chip = true;
            let number = self.lefa_feedback.row(&comment).map_or(0, |r| r.number);
            if view::pick_chip(&ctx, frame, number) || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.lefa_feedback.picking = None;
            }
        }
        if !self.lefa_feedback.open || self.feedback_project().is_none() {
            return;
        }
        let server = self.lefa.server_url().to_owned();
        // Pins with no part here are listed, never put on another part; the
        // viewport says how many, so a missing pin is not a mystery.
        let model = self.workspace.model();
        let present = |id: u64| model.get(PartInstanceId(id)).is_some();
        let general = |id: &str| self.lefa_feedback.is_general(&server, id);
        let gone = threads::without_a_part(&self.lefa_feedback.rows, &present, &general).len();
        if gone > 0 && !chip && view::gone_chip(&ctx, frame, gone) {
            self.lefa_feedback.filter = Filter::NeedsReview;
            self.lefa_feedback.selected = None;
        }
        let marks = self.feedback_pins(&server, view_proj, frame);
        let mut clicked = None;
        for (comment, number, at, look) in marks {
            if view::pin(ui, at, number, look).clicked() {
                clicked = Some(comment);
            }
        }
        if let Some(comment) = clicked {
            self.feedback_select_part(&comment);
            self.lefa_feedback.select(&comment, &server);
        }
    }

    /// The pins to draw: comment id, number, where and how. The selected one
    /// last, so it is on top.
    fn feedback_pins(&self, server: &str, view_proj: glam::Mat4, frame: egui::Rect) -> Vec<(String, u32, egui::Pos2, PinLook)> {
        let model = self.workspace.model();
        let fb = &self.lefa_feedback;
        let present = |id: u64| model.get(PartInstanceId(id)).is_some();
        let mut out = Vec::new();
        for row in &fb.rows {
            let resolved = row.status == FeedbackStatus::Resolved;
            if (resolved && !fb.show_resolved) || fb.is_general(server, &row.comment_id) {
                continue;
            }
            let world = match row.part {
                Some(part) => {
                    let id = PartInstanceId(part);
                    let Some(inst) = model.get(id) else { continue };
                    let transform = self.posed.get(&id).copied().unwrap_or_else(|| inst.transform());
                    pins::world_point(&transform, row.local_point)
                }
                None => pins::model_point(row.local_point),
            };
            let Some(at) = pins::project(view_proj, frame, world) else { continue };
            let selected = fb.selected.as_deref() == Some(row.comment_id.as_str());
            let look = if selected {
                PinLook::Selected
            } else if resolved {
                PinLook::Resolved
            } else if threads::needs_review(row, &present, false).is_some() {
                PinLook::NeedsReview
            } else if row.rebase.is_some() {
                PinLook::Moved
            } else {
                PinLook::Open
            };
            out.push((row.comment_id.clone(), row.number, at, look));
        }
        out.sort_by_key(|(_, _, _, look)| *look == PinLook::Selected);
        out
    }

    /// A click in the viewport while a part is being picked to re-attach a
    /// pin. True when it was taken.
    pub(crate) fn feedback_pick_click(&mut self, ray: &litor_build::pick::Ray) -> bool {
        let Some(comment) = self.lefa_feedback.picking.clone() else { return false };
        let Some(hit) = self.pick_at(ray) else {
            self.status = t("Nothing there. Click the part this comment should follow.").into();
            return true;
        };
        let Some(inst) = self.workspace.model().get(hit.id) else { return true };
        // In the part's own frame, where LEFA keeps a pin: the point clicked
        // and the face it is on.
        let transform = inst.transform();
        let world = ray.origin + ray.dir * hit.t;
        let point = pins::local_point(&transform, world);
        let normal = pins::local_normal(&transform, hit.face.normal());
        let Some(client) = self.lefa.client() else {
            self.lefa_require_connection();
            return true;
        };
        let jobs = self.lefa.jobs().clone();
        self.lefa_feedback.reattach(client, &jobs, &comment, hit.id.0, point, Some(normal));
        self.selection.set_one(Some(hit.id));
        self.status = t("Moving the pin to that part…").into();
        true
    }

    /// Whether a click in the viewport belongs to the feedback pick.
    pub(crate) fn feedback_picking(&self) -> bool {
        self.lefa_feedback.picking.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::super::mock::{Mock, Reply};
    use super::threads::tests::row;
    use super::*;
    use litor_lefa::TokenStore;
    use serde_json::json;

    fn connected(base: &str) -> Lefa {
        let mut lefa = Lefa::with_store(base, TokenStore::memory());
        let me: litor_lefa::Me = serde_json::from_value(super::super::tests::me_json("creator")).unwrap();
        lefa.canned(Some(me), Vec::new());
        lefa
    }

    fn until(fb: &mut Feedback, lefa: &mut Lefa, done: impl Fn(&Feedback) -> bool) {
        let start = Instant::now();
        loop {
            fb.poll(lefa, "http://x", "Voltron");
            if done(fb) {
                return;
            }
            assert!(start.elapsed() < Duration::from_secs(5), "stuck");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn row_json(status: &str) -> serde_json::Value {
        json!({
            "number": 12, "status": status, "part": "7", "other_part": null, "anchor_kind": "part",
            "local_point": [0, 0, 0], "local_normal": null,
            "camera": { "position": [0, 0, 100], "target": [0, 0, 0], "fov": 40 },
            "pose": null, "rebase": null, "revision": 4, "model_hash": null, "comment_id": "c1",
            "body": "Loose", "created_at": "2026-11-29T01:00:00.000Z", "author": "Ana",
            "target_kind": "project", "target_id": "p1", "replies": []
        })
    }

    #[test]
    fn a_load_reads_the_rows_and_tells_of_new_ones_once() {
        let mock = Mock::start(|_| Reply::json(200, json!({ "project": "p1", "feedback": [row_json("open")] })));
        let mut lefa = connected(&mock.base);
        let mut fb = Feedback::default();
        fb.load(lefa.client().unwrap(), lefa.jobs(), "p1");
        until(&mut fb, &mut lefa, |f| !f.loading());
        assert_eq!(fb.rows.len(), 1);
        assert_eq!(fb.toast.as_deref(), Some("1 new comment on Voltron"));
        assert!(fb.any_unread("http://x"));
        // The same rows again: nothing new to say.
        fb.toast = None;
        fb.load(lefa.client().unwrap(), lefa.jobs(), "p1");
        until(&mut fb, &mut lefa, |f| !f.loading());
        assert_eq!(fb.toast, None);
        // Opening it reads it.
        fb.select("c1", "http://x");
        assert!(!fb.any_unread("http://x"));
        assert!(mock.requests().iter().all(|r| r.target.ends_with("/projects/p1/feedback")));
    }

    #[test]
    fn a_check_sends_the_last_etag_and_a_304_keeps_the_rows() {
        let mock = Mock::start(|r| match r.header("if-none-match") {
            Some("\"v1\"") => Reply::empty(304).with_header("ETag", "\"v1\""),
            _ => Reply::json(200, json!({ "project": "p1", "feedback": [row_json("open")] })).with_header("ETag", "\"v1\""),
        });
        let mut lefa = connected(&mock.base);
        let mut fb = Feedback::default();
        fb.load(lefa.client().unwrap(), lefa.jobs(), "p1");
        until(&mut fb, &mut lefa, |f| !f.loading());
        assert_eq!((fb.rows.len(), fb.etag.as_deref(), fb.quiet), (1, Some("\"v1\""), 0));
        assert_eq!(fb.check_every(), CHECK_QUICK, "a LEFA with ETags is asked every minute");
        for quiet in 1..=4 {
            fb.load(lefa.client().unwrap(), lefa.jobs(), "p1");
            until(&mut fb, &mut lefa, |f| !f.loading());
            assert_eq!(fb.quiet, quiet);
        }
        assert_eq!(fb.rows.len(), 1, "a 304 keeps what was read");
        assert_eq!(fb.check_every(), CHECK_EVERY, "nothing new for a while: back to every five minutes");
        fb.open = true;
        assert_eq!(fb.check_every(), CHECK_QUICK, "the drawer open: every minute");
        let r = mock.requests();
        assert_eq!(r[0].header("if-none-match"), None);
        assert!(r[1..].iter().all(|r| r.header("if-none-match") == Some("\"v1\"")));
        // Another project forgets the ETag.
        fb.forget();
        assert_eq!((fb.etag.as_deref(), fb.quiet), (None, 0));
    }

    #[test]
    fn a_lefa_without_etags_is_asked_every_five_minutes_in_full() {
        let mock = Mock::start(|_| Reply::json(200, json!({ "project": "p1", "feedback": [row_json("open")] })));
        let mut lefa = connected(&mock.base);
        let mut fb = Feedback::default();
        fb.load(lefa.client().unwrap(), lefa.jobs(), "p1");
        until(&mut fb, &mut lefa, |f| !f.loading());
        assert_eq!(fb.etag, None);
        assert_eq!(fb.check_every(), CHECK_EVERY);
        fb.load(lefa.client().unwrap(), lefa.jobs(), "p1");
        until(&mut fb, &mut lefa, |f| !f.loading());
        assert_eq!(fb.quiet, 1, "the same rows again are nothing new");
        assert!(mock.requests().iter().all(|r| r.header("if-none-match").is_none()));
    }

    #[test]
    fn the_check_slows_from_a_minute_to_five() {
        let mins = |q| check_interval(true, q, false).as_secs() / 60;
        assert_eq!([0, 1, 2, 3, 4, 9, 40].map(mins), [1, 1, 2, 4, 5, 5, 5]);
        assert_eq!(check_interval(false, 0, true), CHECK_EVERY);
    }

    #[test]
    fn resolve_patches_the_comment_and_the_row_follows() {
        let mock = Mock::start(|r| {
            assert_eq!(r.method, "PATCH");
            Reply::json(200, json!({ "feedback": row_json("resolved") }))
        });
        let mut lefa = connected(&mock.base);
        let mut fb = Feedback { project: Some("p1".into()), rows: vec![row(12, "c1", "open", Some(7), 1, "2026-11-29T01:00:00.000Z")], ..Feedback::default() };
        fb.set_status(lefa.client().unwrap(), lefa.jobs(), "c1", FeedbackStatus::Resolved);
        assert_eq!(fb.writing(), Some(("c1", Write::Status(FeedbackStatus::Resolved))));
        until(&mut fb, &mut lefa, |f| f.writing().is_none());
        assert_eq!(fb.rows[0].status, FeedbackStatus::Resolved);
        assert_eq!(fb.rows[0].replies.len(), 1, "the replies known are kept");
        assert_eq!(fb.write_error, None);
        let r = mock.only();
        assert!(r.target.ends_with("/projects/p1/feedback/c1"));
        assert_eq!(r.json(), json!({ "status": "resolved" }));
    }

    #[test]
    fn a_reply_goes_up_and_is_read() {
        let mock = Mock::start(|_| Reply::json(201, json!({ "reply": { "id": "r9", "author": "creator", "body": "Fixed in 5", "created_at": "2026-11-29T05:00:00.000Z" } })));
        let mut lefa = connected(&mock.base);
        let mut fb = Feedback { project: Some("p1".into()), rows: vec![row(12, "c1", "open", Some(7), 0, "2026-11-29T01:00:00.000Z")], ..Feedback::default() };
        fb.reply = "  Fixed in 5 ".into();
        fb.send_reply(lefa.client().unwrap(), lefa.jobs(), "c1");
        until(&mut fb, &mut lefa, |f| f.writing().is_none());
        assert_eq!(fb.rows[0].replies.last().map(|r| r.body.as_str()), Some("Fixed in 5"));
        assert!(fb.reply.is_empty());
        assert!(!fb.any_unread("http://x"), "one's own reply is read");
        assert_eq!(mock.only().json(), json!({ "body": "Fixed in 5" }));
    }

    #[test]
    fn a_failed_write_says_so_inline_and_a_refused_token_reaches_the_account() {
        let mock = Mock::start(|r| if r.method == "POST" { Reply::error(500, "Database is down") } else { Reply::error(401, "Token revoked") });
        let mut lefa = connected(&mock.base);
        let mut fb = Feedback { project: Some("p1".into()), rows: vec![row(12, "c1", "open", Some(7), 0, "2026-11-29T01:00:00.000Z")], ..Feedback::default() };
        fb.reply = "Thanks".into();
        fb.send_reply(lefa.client().unwrap(), lefa.jobs(), "c1");
        until(&mut fb, &mut lefa, |f| f.writing().is_none());
        assert_eq!(fb.write_error, Some(("c1".into(), "The reply was not sent — Database is down".into())));
        assert_eq!(fb.reply, "Thanks", "kept to send again");
        assert!(lefa.is_connected(), "a server error is not about the account");

        fb.set_status(lefa.client().unwrap(), lefa.jobs(), "c1", FeedbackStatus::Resolved);
        until(&mut fb, &mut lefa, |f| f.writing().is_none());
        assert_eq!(lefa.account(), &super::super::AccountState::ReconnectNeeded);
        assert!(fb.write_error.as_ref().is_some_and(|(_, e)| e.contains("Connect again")));
        assert_eq!(fb.rows[0].status, FeedbackStatus::Open, "nothing changed here");
    }

    #[test]
    fn reattach_sends_the_part_and_the_point_on_it() {
        let mock = Mock::start(|_| Reply::json(200, row_json("open")));
        let mut lefa = connected(&mock.base);
        let mut fb = Feedback { project: Some("p1".into()), rows: vec![row(12, "c1", "needs_review", Some(99), 0, "2026-11-29T01:00:00.000Z")], ..Feedback::default() };
        fb.picking = Some("c1".into());
        fb.reattach(lefa.client().unwrap(), lefa.jobs(), "c1", 7, [8.0, 0.0, -4.0], Some([0.0, 1.0, 0.0]));
        until(&mut fb, &mut lefa, |f| f.writing().is_none());
        assert_eq!(fb.picking, None);
        assert_eq!(fb.rows[0].part, Some(7));
        assert_eq!(mock.only().json(), json!({ "partId": "7", "localPoint": [8.0, 0.0, -4.0], "localNormal": [0.0, 1.0, 0.0] }));
    }
}
