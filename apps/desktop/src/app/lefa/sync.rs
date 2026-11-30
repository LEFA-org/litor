//! The work behind Sync, Publish and a conflict's three choices, apart from
//! the app: each is a small machine polled once a frame, or a function run
//! on a worker thread, so the tests drive them against the stand-in server
//! with no window and no GPU. `share.rs` holds them and draws them.
//!
//! - [`SyncRun`]: read the saved file, upload it as a private revision
//!   (`current=false`, `base`), then ask after its conversion every 1.5 s
//!   until it is ready or failed. Its [`SyncRun::steps`] are the checklist
//!   the status bar's popover shows. While LEFA converts, the conversion can
//!   be cancelled ([`SyncRun::cancel_conversion`]); a failed one is
//!   converted again from the same upload ([`SyncRun::reconvert`]) instead
//!   of uploading it twice, where LEFA has the routes for it.
//! - [`PublishRun`]: rename if asked, then make a revision current; while the
//!   revision is still converting the server says NotReady, and it asks
//!   again.
//! - [`keep_both`] / [`take_lefa`]: a conflict's downloads, written beside
//!   the document. Nothing is merged, and nothing is written over without a
//!   backup first.
//! - [`with_link`] / [`write_link`]: the link written into a `.litor` file
//!   on its own, leaving the content (and so its content hash) alone.
//! - [`find_ours`] / [`create_project`]: after a request whose answer was
//!   lost, what LEFA already has of it, so a retry does not do it twice.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use litor_build::project::content_hash;
use litor_build::revision::{self, BuildLogRecord, DeltaOp};
use litor_lefa::{
    Client, Job, Jobs, LefaError, LefaLink, Project, ProjectPatch, ProjectStatus, Publish, Revision, RevisionStatus,
    RevisionUpload, UploadedRevision, Visibility,
};
use litor_model::{Model, PartId};

use super::{Activity, LefaAction, Step, StepState};
use crate::i18n::{t, tf};

/// How often a conversion is asked after.
pub const POLL_EVERY: Duration = Duration::from_millis(1500);
/// Errors in a row while asking after a conversion before the sync is
/// called failed. One dropped poll is not a failed sync.
const POLL_ERRORS: u32 = 3;
/// How many times a publish asks again while the revision converts: about
/// ten minutes at the usual pace.
const PUBLISH_TRIES: u32 = 400;

/// Seconds since the epoch.
pub fn now() -> u64 {
    super::now()
}

// ---------------------------------------------------------------------------
// the link
// ---------------------------------------------------------------------------

/// The link after revision `number` was uploaded from content `hash`, taken
/// at `at`, and converted.
pub fn after_sync(link: &LefaLink, number: u32, hash: Option<String>, at: u64) -> LefaLink {
    LefaLink { base_revision: Some(number), last_synced_at: Some(at), last_synced_hash: hash, ..link.clone() }
}

/// The link after revision `number` was uploaded but LEFA could not convert
/// it. The server's newest is now `number`, so the next upload names it as
/// its base; the content is not counted as synced, so it still says Local
/// changes and Retry uploads again.
pub fn after_failed_conversion(link: &LefaLink, number: u32) -> LefaLink {
    LefaLink { base_revision: Some(number.max(link.base_revision.unwrap_or(0))), ..link.clone() }
}

/// A `.litor` file's text with its link set to `link`, or taken out with
/// `None`. Everything else is kept as it is, so the content hash stays the
/// same. `None` for text that is not a project.
pub fn with_link(text: &str, link: Option<&LefaLink>) -> Option<String> {
    let mut value: serde_json::Value = serde_json::from_str(text).ok()?;
    let object = value.as_object_mut()?;
    match link {
        Some(link) => {
            object.insert("lefa".into(), serde_json::to_value(link).ok()?);
        }
        None => {
            object.remove("lefa");
        }
    }
    serde_json::to_string_pretty(&value).ok()
}

/// Write `link` into the `.litor` file at `path`, quietly: the document's
/// content is untouched, so it does not become a revision, does not look
/// changed, and its content hash does not move.
pub fn write_link(path: &Path, link: Option<&LefaLink>) -> Result<(), String> {
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let written = with_link(&text, link).ok_or_else(|| t("the file is not a Litor project").to_owned())?;
    crate::storage::write_atomic(path, written.as_bytes()).map_err(|e| e.to_string())
}

// ---------------------------------------------------------------------------
// what changed since the last sync
// ---------------------------------------------------------------------------

/// What the document is against the revision last synced from it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Changes {
    pub added: usize,
    pub removed: usize,
    /// Parts that are in both, moved, recoloured or moved to another step.
    pub modified: usize,
    /// A save since then changed the poses.
    pub poses: bool,
    pub parts_then: usize,
    pub parts_now: usize,
}

/// The local revision that was uploaded at the last sync: the newest one
/// saved at or before `synced_at` (the moment the sync read the file).
pub fn synced_record(log: &[BuildLogRecord], synced_at: u64) -> Option<u64> {
    log.iter().filter(|r| r.at <= synced_at).map(|r| r.revision).max()
}

/// Whether any save after revision `since` changed the poses.
pub fn poses_changed_after(log: &[BuildLogRecord], since: u64) -> bool {
    log.iter().filter(|r| r.revision > since).any(|r| r.delta.iter().any(|op| matches!(op, DeltaOp::PoseChange { .. })))
}

/// The parts of `then` against `now`: added, removed, and changed in place
/// (each part once, however many ways it changed).
pub fn changes(then: &Model, now: &Model, designation: &impl Fn(PartId) -> String) -> Changes {
    let mut changed = std::collections::HashSet::new();
    let mut out = Changes { parts_then: then.len(), parts_now: now.len(), ..Changes::default() };
    for op in revision::diff(then, now, designation) {
        match op {
            DeltaOp::AddPart { .. } => out.added += 1,
            DeltaOp::RemovePart { .. } => out.removed += 1,
            DeltaOp::TransformPart { id, .. } | DeltaOp::ChangeColor { id, .. } | DeltaOp::ChangeStep { id, .. } => {
                changed.insert(id);
            }
            _ => {}
        }
    }
    out.modified = changed.len();
    out
}

// ---------------------------------------------------------------------------
// Sync
// ---------------------------------------------------------------------------

/// What one sync uploads, and where to.
#[derive(Debug, Clone, PartialEq)]
pub struct SyncPlan {
    pub project_id: String,
    /// The saved `.litor` file, read on the worker thread.
    pub path: PathBuf,
    /// The document's name, for the status bar.
    pub name: String,
    /// The revision note.
    pub label: Option<String>,
    pub base: Option<u32>,
    /// Upload over a newer revision (the conflict's third choice).
    pub force: bool,
    /// The local revision being uploaded, when the document has a history.
    pub local: Option<u64>,
    /// The number LEFA will most likely give it, for the words before it
    /// answers.
    pub expect: Option<u32>,
    /// After a save, with no dialog: a conflict waits for the builder
    /// rather than opening a dialog over their work.
    pub auto: bool,
    /// The content hashes of earlier uploads to this project that went out
    /// whole and got no answer: any of them may be on LEFA. While there are
    /// some, LEFA's newest revisions are looked at before this one goes up
    /// ([`find_ours`]), so a retry never uploads the same thing twice.
    pub unsure: Vec<String>,
}

/// What was uploaded.
#[derive(Debug, Clone, PartialEq)]
pub struct Taken {
    pub bytes: u64,
    /// The content hash of the bytes uploaded.
    pub hash: Option<String>,
    /// When the file was read: the link's `last_synced_at`.
    pub at: u64,
}

enum Phase {
    Upload(Job<(UploadedRevision, Taken)>),
    /// Asking LEFA to convert the uploaded revision again.
    Retry(Job<Revision>),
    Wait(Instant),
    Poll(Job<Revision>),
    /// Asking LEFA to stop the conversion.
    Cancel(Job<Revision>),
    Over,
}

/// How a sync ended.
#[derive(Debug, Clone, PartialEq)]
pub enum SyncEnd {
    /// Uploaded and converted.
    Ready { number: u32, taken: Taken, parts: Option<u32> },
    /// Uploaded, and LEFA could not convert it.
    ConvertFailed { number: u32, message: String },
    /// A newer revision is on LEFA; nothing was stored.
    Conflict(Box<Revision>),
    /// The builder stopped the conversion: revision `number` stays on LEFA,
    /// failed as cancelled, and others see no change.
    Cancelled { number: u32 },
    /// The upload, or asking after it, failed.
    Failed(LefaError),
}

/// One sync, from reading the file to the converted revision.
pub struct SyncRun {
    pub plan: SyncPlan,
    phase: Phase,
    taken: Option<Taken>,
    uploaded: Option<UploadedRevision>,
    /// The conversion's percent, as last heard.
    converting: Option<f32>,
    /// How far the upload got, for the failure's words.
    sent: Option<f32>,
    poll_errors: u32,
    pub poll_every: Duration,
    /// Set once it has ended, for the checklist a failure leaves up.
    failed_step: Option<(usize, String)>,
    /// The content hash of the file, once the worker has read it.
    read_hash: Arc<Mutex<Option<String>>>,
    /// It failed after the whole file went out, with no answer to say what
    /// became of it: the hash of what may now be on LEFA.
    unsure: Option<String>,
    /// This LEFA has no route to cancel a conversion: Cancel is not offered.
    pub cancel_unsupported: bool,
    /// Why the last cancel did not go through, for the popover.
    cancel_note: Option<String>,
    /// Started by [`SyncRun::reconvert`]: nothing was uploaded this time.
    reconverting: bool,
}

impl SyncRun {
    /// Start: the file is read and uploaded on a worker thread. With
    /// `plan.unsure`, LEFA is looked at first, and a revision that is this
    /// upload already is taken as it instead of uploading again.
    pub fn start(plan: SyncPlan, client: &Client, jobs: &Jobs) -> Self {
        let read_hash = Arc::new(Mutex::new(None));
        let job = {
            let client = client.clone();
            let plan = plan.clone();
            let read_hash = read_hash.clone();
            jobs.run(move |progress| {
                let at = now();
                let bytes = std::fs::read(&plan.path).map_err(|e| LefaError::Local { message: crate::app::reasons::io(&e) })?;
                let hash = std::str::from_utf8(&bytes).ok().and_then(content_hash);
                if let Ok(mut slot) = read_hash.lock() {
                    slot.clone_from(&hash);
                }
                let taken = Taken { bytes: bytes.len() as u64, hash: hash.clone(), at };
                let mut base = plan.base;
                if let Some(hash) = hash.as_deref()
                    && !plan.unsure.is_empty()
                {
                    match find_ours(&client, &plan.project_id, plan.base, hash, &plan.unsure)? {
                        Ours::Same(found) => return Ok((uploaded(&found), taken)),
                        Ours::Earlier(found) => base = Some(found.number),
                        Ours::Nothing => {}
                    }
                }
                let file_name = plan.path.file_name().map_or_else(|| "model.litor".to_owned(), |n| n.to_string_lossy().into_owned());
                let mut upload = RevisionUpload {
                    file: &bytes,
                    file_name: &file_name,
                    label: plan.label.as_deref().filter(|l| !l.trim().is_empty()),
                    current: false,
                    base,
                    force: plan.force,
                };
                let mut again = true;
                loop {
                    match client.upload_revision_tracked(&plan.project_id, &upload, progress) {
                        Ok(up) => return Ok((up.revision, taken)),
                        // The newer revision may be this very model, uploaded
                        // by a try whose answer was lost: then the sync is
                        // done. An earlier lost try's: go on top of it, once.
                        Err(LefaError::Conflict { latest, message }) => {
                            let ours = match hash.as_deref() {
                                Some(hash) => recognise(&client, &plan.project_id, &latest, hash, &plan.unsure),
                                None => Ours::Nothing,
                            };
                            match ours {
                                Ours::Same(found) => return Ok((uploaded(&found), taken)),
                                Ours::Earlier(found) if again => {
                                    again = false;
                                    upload.base = Some(found.number);
                                }
                                _ => return Err(LefaError::Conflict { latest, message }),
                            }
                        }
                        Err(e) => return Err(e),
                    }
                }
            })
        };
        Self {
            plan,
            phase: Phase::Upload(job),
            taken: None,
            uploaded: None,
            converting: None,
            sent: None,
            poll_errors: 0,
            poll_every: POLL_EVERY,
            failed_step: None,
            read_hash,
            unsure: None,
            cancel_unsupported: false,
            cancel_note: None,
            reconverting: false,
        }
    }

    /// Convert again, on LEFA, a revision this Mac uploaded whose conversion
    /// failed or was cancelled: nothing is uploaded, the revision keeps its
    /// number, and the conversion is followed as after an upload. A LEFA
    /// without the route ends in [`SyncEnd::Failed`] with an error that
    /// [`LefaError::is_unsupported`]: upload again instead.
    pub fn reconvert(plan: SyncPlan, revision: UploadedRevision, taken: Taken, client: &Client, jobs: &Jobs) -> Self {
        let job = {
            let (client, project, number) = (client.clone(), plan.project_id.clone(), revision.number);
            jobs.run(move |_| client.retry_conversion(&project, number))
        };
        Self {
            plan,
            phase: Phase::Retry(job),
            read_hash: Arc::new(Mutex::new(taken.hash.clone())),
            taken: Some(taken),
            uploaded: Some(revision),
            converting: None,
            sent: Some(1.0),
            poll_errors: 0,
            poll_every: POLL_EVERY,
            failed_step: None,
            unsure: None,
            cancel_unsupported: false,
            cancel_note: None,
            reconverting: true,
        }
    }

    /// Started by [`SyncRun::reconvert`].
    pub fn reconverting(&self) -> bool {
        self.reconverting
    }

    /// What was uploaded, once LEFA took it: the revision and the bytes. A
    /// failed conversion keeps them for [`SyncRun::reconvert`].
    pub fn uploaded(&self) -> Option<(UploadedRevision, Taken)> {
        Some((self.uploaded.clone()?, self.taken.clone()?))
    }

    /// LEFA is converting what was uploaded, and could be asked to stop.
    pub fn can_cancel(&self) -> bool {
        !self.cancel_unsupported && self.uploaded.is_some() && matches!(self.phase, Phase::Wait(_) | Phase::Poll(_))
    }

    /// Ask LEFA to stop converting the revision. The answer comes through
    /// [`SyncRun::poll`]: [`SyncEnd::Cancelled`], or the conversion going on
    /// when it was too late or this LEFA cannot.
    pub fn cancel_conversion(&mut self, client: &Client, jobs: &Jobs) {
        if !self.can_cancel() {
            return;
        }
        let Some(number) = self.number() else { return };
        let (client, project) = (client.clone(), self.plan.project_id.clone());
        self.cancel_note = None;
        self.phase = Phase::Cancel(jobs.run(move |_| client.cancel_conversion(&project, number)));
    }

    /// The content hash of an upload that went out whole and got no
    /// answer: it may be on LEFA, so the next sync of the project looks
    /// for it first.
    pub fn unsure(&self) -> Option<&str> {
        self.unsure.as_deref()
    }

    /// The revision number, once LEFA has given one.
    pub fn number(&self) -> Option<u32> {
        self.uploaded.as_ref().map(|u| u.number)
    }

    /// Still uploading the file.
    pub fn uploading(&self) -> bool {
        matches!(self.phase, Phase::Upload(_))
    }

    /// Everything that happened since the last frame; `Some` once it ended.
    pub fn poll(&mut self, client: &Client, jobs: &Jobs) -> Option<SyncEnd> {
        match &mut self.phase {
            Phase::Upload(job) => {
                if let Some(f) = job.progress().fraction() {
                    self.sent = Some(f);
                }
                let result = job.poll()?;
                match result {
                    Ok((revision, taken)) => {
                        self.taken = Some(taken);
                        self.uploaded = Some(revision.clone());
                        self.sent = Some(1.0);
                        self.after_status(revision.number, revision.status, None, None)
                    }
                    Err(LefaError::Conflict { latest, .. }) => {
                        self.phase = Phase::Over;
                        Some(SyncEnd::Conflict(latest))
                    }
                    Err(e) => {
                        let progress = job.progress();
                        let whole = progress.total() > 0 && progress.sent() >= progress.total();
                        if whole && e.outcome_unknown() {
                            self.unsure = self.read_hash.lock().ok().and_then(|h| h.clone());
                        }
                        let note = if e.is_offline() { t("Connection lost").to_owned() } else { short(&crate::app::reasons::lefa(&e)) };
                        self.failed_step = Some((1, note));
                        self.phase = Phase::Over;
                        Some(SyncEnd::Failed(e))
                    }
                }
            }
            Phase::Retry(job) => {
                let result = job.poll()?;
                match result {
                    Ok(revision) => {
                        let message = revision.failure.as_ref().map(|f| f.message.clone());
                        let pct = revision.progress.as_ref().map(|p| p.pct);
                        self.after_status(revision.number, revision.status, message, pct)
                    }
                    Err(e) => {
                        self.failed_step = Some((2, short(&crate::app::reasons::lefa(&e))));
                        self.phase = Phase::Over;
                        Some(SyncEnd::Failed(e))
                    }
                }
            }
            Phase::Cancel(job) => {
                let result = job.poll()?;
                match result {
                    Ok(revision) if revision.is_cancelled() => {
                        self.phase = Phase::Over;
                        Some(SyncEnd::Cancelled { number: revision.number })
                    }
                    // Too late: it finished (or failed) first.
                    Ok(revision) => {
                        let message = revision.failure.as_ref().map(|f| f.message.clone());
                        self.after_status(revision.number, revision.status, message, self.converting)
                    }
                    Err(e) => {
                        if e.is_unsupported() {
                            self.cancel_unsupported = true;
                            self.cancel_note = Some(t("This LEFA cannot stop a conversion, so it goes on.").to_owned());
                        } else if e.status() != Some(409) {
                            self.cancel_note = Some(tf("Not cancelled — {e}", &[("e", &crate::app::reasons::lefa(&e))]));
                        }
                        // 409: it finished first; the next poll says so.
                        self.phase = Phase::Wait(Instant::now());
                        None
                    }
                }
            }
            Phase::Wait(since) => {
                if since.elapsed() >= self.poll_every {
                    let (client, project) = (client.clone(), self.plan.project_id.clone());
                    let id = self.uploaded.as_ref().map(|u| u.id.clone()).unwrap_or_default();
                    self.phase = Phase::Poll(jobs.run(move |_| client.revision(&project, &id)));
                }
                None
            }
            Phase::Poll(job) => {
                let result = job.poll()?;
                match result {
                    Ok(revision) => {
                        self.poll_errors = 0;
                        let message = revision.failure.as_ref().map(|f| f.message.clone());
                        let pct = revision.progress.as_ref().map(|p| p.pct);
                        self.after_status(revision.number, revision.status, message, pct.or(self.converting)).map(|end| match end {
                            SyncEnd::Ready { number, taken, .. } => SyncEnd::Ready { number, taken, parts: revision.part_count },
                            other => other,
                        })
                    }
                    Err(e) => {
                        self.poll_errors += 1;
                        if self.poll_errors >= POLL_ERRORS || e.is_unauthorized() {
                            self.failed_step = Some((2, short(&crate::app::reasons::lefa(&e))));
                            self.phase = Phase::Over;
                            return Some(SyncEnd::Failed(e));
                        }
                        self.phase = Phase::Wait(Instant::now());
                        None
                    }
                }
            }
            Phase::Over => None,
        }
    }

    fn after_status(&mut self, number: u32, status: RevisionStatus, message: Option<String>, pct: Option<f32>) -> Option<SyncEnd> {
        match status {
            RevisionStatus::Ready => {
                self.phase = Phase::Over;
                let taken = self.taken.clone().unwrap_or(Taken { bytes: 0, hash: None, at: now() });
                Some(SyncEnd::Ready { number, taken, parts: None })
            }
            RevisionStatus::Failed => {
                self.phase = Phase::Over;
                let message = message.filter(|m| !m.is_empty()).unwrap_or_else(|| t("LEFA could not convert it").to_owned());
                self.failed_step = Some((2, short(&message)));
                Some(SyncEnd::ConvertFailed { number, message })
            }
            _ => {
                self.converting = pct;
                self.phase = Phase::Wait(Instant::now());
                None
            }
        }
    }

    /// When to draw again: soon while bytes go up, at the next poll after.
    pub fn wake_after(&self) -> Option<Duration> {
        match &self.phase {
            Phase::Upload(_) => Some(Duration::from_millis(120)),
            Phase::Wait(since) => Some(self.poll_every.saturating_sub(since.elapsed())),
            Phase::Poll(_) | Phase::Retry(_) | Phase::Cancel(_) | Phase::Over => None,
        }
    }

    /// The checklist: Prepare package, Upload revision, Convert on LEFA,
    /// Update feedback pins.
    pub fn steps(&self) -> Vec<Step> {
        let labels = [t("Prepare package"), t("Upload revision"), t("Convert on LEFA"), t("Update feedback pins")];
        let size = match (&self.taken, &self.phase) {
            (Some(taken), _) => Some(taken.bytes),
            (None, Phase::Upload(job)) => Some(job.progress().total()).filter(|n| *n > 0),
            _ => None,
        };
        let size = size.map(crate::diagnostics::bytes).unwrap_or_default();
        // How far along: 0 prepare, 1 upload, 2 convert, 3 pins, 4 done.
        let at = match &self.phase {
            Phase::Upload(job) if job.progress().total() == 0 => 0,
            Phase::Upload(_) => 1,
            Phase::Retry(_) | Phase::Wait(_) | Phase::Poll(_) | Phase::Cancel(_) => 2,
            Phase::Over => self.failed_step.as_ref().map_or(4, |(i, _)| *i),
        };
        let pct = |f: Option<f32>| f.map(|f| format!("{:.0}%", (f * 100.0).clamp(0.0, 100.0))).unwrap_or_default();
        labels
            .iter()
            .enumerate()
            .map(|(i, label)| {
                let failed = self.failed_step.as_ref().filter(|(at, _)| *at == i);
                let state = match (failed, i.cmp(&at)) {
                    (Some(_), _) => StepState::Failed,
                    (None, std::cmp::Ordering::Less) => StepState::Done,
                    (None, std::cmp::Ordering::Equal) => StepState::Current,
                    (None, std::cmp::Ordering::Greater) => StepState::Waiting,
                };
                let note = match (i, failed) {
                    (_, Some((_, why))) => why.clone(),
                    (0, _) => size.clone(),
                    (1, _) if state == StepState::Current => pct(self.sent),
                    (2, _) if state == StepState::Current => pct(self.converting.map(|p| p / 100.0)),
                    _ => String::new(),
                };
                Step::new(*label, state).note(note)
            })
            .collect()
    }

    /// `Revision 16 goes up as v6 · private`, and why a cancel did not go
    /// through, when it did not.
    pub fn detail(&self) -> String {
        let line = self.detail_line();
        match &self.cancel_note {
            Some(note) => format!("{line}. {note}"),
            None => line,
        }
    }

    fn detail_line(&self) -> String {
        let here = match self.plan.local {
            Some(n) => tf("Revision {n}", &[("n", &n)]),
            None => t("This Mac").to_owned(),
        };
        match self.number().or(self.plan.expect) {
            Some(n) => tf("{here} goes up as v{n} · private", &[("here", &here), ("n", &n)]),
            None => tf("{here} goes up as a private revision", &[("here", &here)]),
        }
    }

    /// The status bar's account of it while it runs.
    pub fn activity(&self) -> Activity {
        let progress = match &self.phase {
            Phase::Upload(_) => self.sent,
            _ => self.converting.map(|p| (p / 100.0).clamp(0.0, 1.0)),
        };
        Activity {
            label: tf("Syncing {name}", &[("name", &self.plan.name)]),
            detail: self.detail(),
            progress,
            steps: self.steps(),
            error: None,
            retry: None,
            cancel: self.can_cancel().then_some(LefaAction::CancelConversion),
        }
    }

    /// The status bar's account of it after it failed: the checklist where
    /// it stopped, what happened, and Retry. Retry uploads again, except
    /// after a failed conversion with `reconvert`: then it asks LEFA to
    /// convert the same upload again.
    pub fn failed_activity(&self, error: &str) -> Activity {
        self.failed_activity_with(error, false)
    }

    pub fn failed_activity_with(&self, error: &str, reconvert: bool) -> Activity {
        let retry = if reconvert && self.uploaded().is_some() { LefaAction::RetryConversion } else { LefaAction::Sync };
        Activity {
            label: t("Sync failed").to_owned(),
            detail: self.detail(),
            progress: None,
            steps: self.steps(),
            error: Some(error.to_owned()),
            retry: Some(retry),
            cancel: None,
        }
    }

    /// What a failure says, in a sentence.
    pub fn failure_words(&self, end: &SyncEnd) -> String {
        let here = match self.plan.local {
            Some(n) => tf("Revision {n}", &[("n", &n)]),
            None => t("The model").to_owned(),
        };
        match end {
            // All of it went, and no answer came back: it may be there.
            SyncEnd::Failed(e) if e.is_offline() && self.unsure.is_some() => tf(
                "LEFA did not answer after the upload, so it may have arrived. {here} is safe on this Mac; Retry looks on LEFA first and does not upload it twice.",
                &[("here", &here)],
            ),
            SyncEnd::Failed(e) if e.is_offline() => match self.sent.filter(|f| *f > 0.0 && *f < 1.0) {
                Some(f) => tf(
                    "The connection to LEFA dropped at {pct}%. {here} is safe on this Mac, and nothing changed on LEFA.",
                    &[("pct", &format!("{:.0}", f * 100.0)), ("here", &here)],
                ),
                None => tf("LEFA could not be reached. {here} is safe on this Mac, and nothing changed on LEFA.", &[("here", &here)]),
            },
            SyncEnd::Failed(e) => tf("LEFA said: {e}. {here} is safe on this Mac.", &[("e", &crate::app::reasons::lefa(&e)), ("here", &here)]),
            SyncEnd::ConvertFailed { number, message } => tf(
                "LEFA could not convert v{n} — {why}. {here} is safe on this Mac; what others see did not change.",
                &[("n", number), ("why", message), ("here", &here)],
            ),
            SyncEnd::Ready { .. } | SyncEnd::Conflict(_) | SyncEnd::Cancelled { .. } => String::new(),
        }
    }
}

// ---------------------------------------------------------------------------
// an answer that never came
// ---------------------------------------------------------------------------
//
// A create or an upload whose request went out whole but whose answer was
// lost (the connection dropped, a timeout, a 5xx) may have been done. Sent
// again blind, it makes a second project, a second identical revision, or a
// 409 against our own upload. So LEFA is looked at first, and only what can
// be told apart for certain is taken as ours; anything less is left to the
// builder.

/// How many of LEFA's newest revisions an upload looks among for itself.
const LOOK_BACK: usize = 3;

/// What LEFA has of an upload whose answer was lost.
#[derive(Debug, Clone, PartialEq)]
pub enum Ours {
    /// A revision whose file has this very content: the upload arrived (or
    /// the same model is there already). It is the sync's revision.
    Same(Box<Revision>),
    /// A revision with the content of an earlier upload that got no answer:
    /// that one arrived, and this one goes up on top of it.
    Earlier(Box<Revision>),
    /// Nothing of ours.
    Nothing,
}

/// Look among the revisions newer than `base` (the newest few, or all of a
/// project with none) for one whose uploaded file has content `hash`, or
/// one of `earlier`'s.
///
/// A revision is ours when the `.litor` file LEFA stored has the same
/// content hash as ours: the file as uploaded comes back byte for byte from
/// `…/source`, and the content hash leaves out the link (whose base moves
/// between tries). `modelHash` is no help here: it is only set once the
/// conversion is done, and hashes the bytes, link and all. Labels, times and
/// part counts are not taken as proof.
pub fn find_ours(client: &Client, project: &str, base: Option<u32>, hash: &str, earlier: &[String]) -> Result<Ours, LefaError> {
    let newer: Vec<Revision> = client.revisions(project)?.into_iter().filter(|r| base.is_none_or(|b| r.number > b)).take(LOOK_BACK).collect();
    for revision in &newer {
        let (_, bytes) = client.download_source(project, revision.number)?;
        match ours_by_content(&bytes, hash, earlier) {
            Some(true) => return Ok(Ours::Same(Box::new(revision.clone()))),
            Some(false) => return Ok(Ours::Earlier(Box::new(revision.clone()))),
            None => {}
        }
    }
    Ok(Ours::Nothing)
}

/// Whether `latest` (a 409's newer revision) is ours. Anything that cannot
/// be read is not: the conflict then goes to the builder as it would have.
pub fn recognise(client: &Client, project: &str, latest: &Revision, hash: &str, earlier: &[String]) -> Ours {
    let Ok((_, bytes)) = client.download_source(project, latest.number) else { return Ours::Nothing };
    match ours_by_content(&bytes, hash, earlier) {
        Some(true) => Ours::Same(Box::new(latest.clone())),
        Some(false) => Ours::Earlier(Box::new(latest.clone())),
        None => Ours::Nothing,
    }
}

/// `Some(true)` for a file with content `hash`, `Some(false)` for one of
/// `earlier`'s, `None` for anything else (or no project at all).
fn ours_by_content(bytes: &[u8], hash: &str, earlier: &[String]) -> Option<bool> {
    let theirs = std::str::from_utf8(bytes).ok().and_then(content_hash)?;
    if theirs == hash {
        Some(true)
    } else if earlier.contains(&theirs) {
        Some(false)
    } else {
        None
    }
}

/// A listed revision as an upload's answer.
fn uploaded(revision: &Revision) -> UploadedRevision {
    UploadedRevision { id: revision.id.clone(), number: revision.number, status: revision.status }
}

/// A new project asked for: what is needed to know it again if the answer
/// is lost.
#[derive(Debug, Clone, PartialEq)]
pub struct CreateAttempt {
    pub title: String,
    /// When the first try went, by this Mac's clock.
    pub at: u64,
    /// The account's projects as known then, by id; empty if none were.
    pub known: Vec<String>,
}

/// How long either side of the first try a project made by it may say it
/// was created: room for the two clocks to disagree.
const MADE_WITHIN: u64 = 10 * 60;

/// What a create came to.
#[derive(Debug, Clone, PartialEq)]
pub enum Created {
    /// LEFA made it, and said so.
    Made(Box<Project>),
    /// An earlier try's answer was lost, and this is the project it made.
    Found(Box<Project>),
    /// An earlier try's answer was lost, and LEFA has a project that could
    /// be the one it made, but not for certain: the builder picks.
    Unsure,
}

/// Which of `projects` the lost create `attempt` made: `Found` it, `Unsure`,
/// or `None` when it made nothing.
///
/// The rule, strict on purpose: a project with the same title, not among the
/// projects known when the first try went, still an empty draft (no
/// revision, no photos), and created within ten minutes of that try. One such
/// project is the one; none means nothing was made; more than one, or one
/// whose creation time is missing or outside the window, is not guessed at.
pub fn made_by(attempt: &CreateAttempt, projects: &[Project]) -> Option<Created> {
    let same: Vec<&Project> = projects
        .iter()
        .filter(|p| p.title.trim() == attempt.title.trim() && !attempt.known.contains(&p.id))
        .filter(|p| p.status == ProjectStatus::Draft && p.latest_revision.is_none() && p.photo_count == 0)
        .collect();
    let near = |p: &Project| super::remote::iso_seconds(&p.created_at).is_some_and(|c| c.abs_diff(attempt.at) <= MADE_WITHIN);
    match same.as_slice() {
        [] => None,
        [one] if near(one) => Some(Created::Found(Box::new((*one).clone()))),
        _ => Some(Created::Unsure),
    }
}

/// Link's new project: made, or, after a try whose answer was lost
/// (`lost`), the one that try made if LEFA has it.
pub fn create_project(client: &Client, title: &str, lost: Option<&CreateAttempt>) -> Result<Created, LefaError> {
    if let Some(attempt) = lost
        && let Some(found) = made_by(attempt, &client.projects()?)
    {
        return Ok(found);
    }
    client.create_project(title).map(|p| Created::Made(Box::new(p)))
}

/// A server sentence short enough for a checklist's right edge.
fn short(text: &str) -> String {
    const MAX: usize = 40;
    if text.chars().count() <= MAX {
        return text.to_owned();
    }
    let cut: String = text.chars().take(MAX - 1).collect();
    format!("{}…", cut.trim_end())
}

// ---------------------------------------------------------------------------
// Publish
// ---------------------------------------------------------------------------

/// What a publish does.
#[derive(Debug, Clone, PartialEq)]
pub struct PublishPlan {
    pub project_id: String,
    /// `None` until a "sync first" has given it a number.
    pub revision: Option<u32>,
    pub visibility: Visibility,
    pub note: Option<String>,
    /// A new title, when it was changed.
    pub title: Option<String>,
    /// Exports to ask for once it is published.
    pub photos: bool,
    pub manual: bool,
}

/// One try at publishing: whether a rename went through first, and what the
/// publish said.
struct Attempt {
    renamed: bool,
    publish: Result<Project, LefaError>,
}

enum PublishPhase {
    Call(Job<Attempt>),
    Wait(Instant),
    Over,
}

/// How a publish ended.
#[derive(Debug, Clone, PartialEq)]
pub enum PublishEnd {
    Done(Box<Project>),
    Failed(LefaError),
}

/// A publish, asking again while the revision converts.
pub struct PublishRun {
    pub plan: PublishPlan,
    phase: PublishPhase,
    /// The server said NotReady at least once: "Converting on LEFA…".
    pub converting: bool,
    tries: u32,
    pub poll_every: Duration,
}

impl PublishRun {
    pub fn start(plan: PublishPlan, client: &Client, jobs: &Jobs) -> Self {
        let mut run = Self { plan, phase: PublishPhase::Over, converting: false, tries: 0, poll_every: POLL_EVERY };
        run.call(client, jobs);
        run
    }

    fn call(&mut self, client: &Client, jobs: &Jobs) {
        self.tries += 1;
        let client = client.clone();
        let plan = self.plan.clone();
        self.phase = PublishPhase::Call(jobs.run(move |_| {
            let mut renamed = false;
            if let Some(title) = plan.title.as_deref() {
                client.update_project(&plan.project_id, &ProjectPatch { title: Some(title.to_owned()), publish: None })?;
                renamed = true;
            }
            let publish = Publish { revision: plan.revision.unwrap_or(0), visibility: plan.visibility, note: plan.note.clone() };
            Ok(Attempt { renamed, publish: client.publish(&plan.project_id, publish) })
        }));
    }

    pub fn poll(&mut self, client: &Client, jobs: &Jobs) -> Option<PublishEnd> {
        match &mut self.phase {
            PublishPhase::Call(job) => {
                let result = job.poll()?;
                match result {
                    Err(e) => {
                        self.phase = PublishPhase::Over;
                        Some(PublishEnd::Failed(e))
                    }
                    Ok(attempt) => {
                        if attempt.renamed {
                            self.plan.title = None;
                        }
                        match attempt.publish {
                            Ok(project) => {
                                self.phase = PublishPhase::Over;
                                Some(PublishEnd::Done(Box::new(project)))
                            }
                            Err(LefaError::NotReady { message }) => {
                                if self.tries >= PUBLISH_TRIES {
                                    self.phase = PublishPhase::Over;
                                    return Some(PublishEnd::Failed(LefaError::NotReady { message }));
                                }
                                self.converting = true;
                                self.phase = PublishPhase::Wait(Instant::now());
                                None
                            }
                            Err(e) => {
                                self.phase = PublishPhase::Over;
                                Some(PublishEnd::Failed(e))
                            }
                        }
                    }
                }
            }
            PublishPhase::Wait(since) => {
                if since.elapsed() >= self.poll_every {
                    self.call(client, jobs);
                }
                None
            }
            PublishPhase::Over => None,
        }
    }

    pub fn wake_after(&self) -> Option<Duration> {
        match &self.phase {
            PublishPhase::Wait(since) => Some(self.poll_every.saturating_sub(since.elapsed())),
            _ => None,
        }
    }

    pub fn cancel(&mut self) {
        if let PublishPhase::Call(job) = &self.phase {
            job.cancel();
        }
        self.phase = PublishPhase::Over;
    }
}

// ---------------------------------------------------------------------------
// a conflict's downloads
// ---------------------------------------------------------------------------

/// `dir/stem.ext`, or `dir/stem 2.ext` and on, whichever is free.
pub fn free_path(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    let first = dir.join(format!("{stem}.{ext}"));
    if !first.exists() {
        return first;
    }
    (2..1000).map(|n| dir.join(format!("{stem} {n}.{ext}"))).find(|p| !p.exists()).unwrap_or(first)
}

/// `<name> (<what>).<ext>` beside `doc`, free.
pub fn beside(doc: &Path, what: &str, ext: &str) -> PathBuf {
    let dir = doc.parent().map(Path::to_path_buf).unwrap_or_default();
    let stem = doc.file_stem().map_or_else(|| "model".to_owned(), |s| s.to_string_lossy().into_owned());
    free_path(&dir, &format!("{stem} ({what})"), ext)
}

/// `2026-11-29 14.32`, in local time: a backup's name.
pub fn stamp(at: u64) -> String {
    let local = at as i64 + crate::app::import_flow::utc_offset();
    let (y, m, d) = crate::ui::home::civil(local.max(0) as u64 / 86_400);
    let s = local.rem_euclid(86_400);
    format!("{y:04}-{m:02}-{d:02} {:02}.{:02}", s / 3_600, s % 3_600 / 60)
}

/// A file here that could not be read or written, in the builder's words.
fn io(e: std::io::Error) -> LefaError {
    LefaError::Local { message: crate::app::reasons::io(&e) }
}

/// What LEFA handed back is not a Litor project.
fn not_litor() -> LefaError {
    LefaError::Local { message: t("the file is not a Litor project").to_owned() }
}

/// The file's extension, from the name LEFA gave it.
fn extension(name: &str) -> String {
    Path::new(name).extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_else(|| "litor".into())
}

/// Keep both: revision `number`, downloaded and saved beside `doc` as
/// `<name> (LEFA vN).litor`, with no link of its own — the document stays
/// the project's copy here. Returns where it went.
pub fn keep_both(client: &Client, project: &str, number: u32, doc: &Path) -> Result<PathBuf, LefaError> {
    let (name, bytes) = client.download_source(project, number)?;
    let ext = extension(&name);
    let path = beside(doc, &format!("LEFA v{number}"), &ext);
    let bytes = match std::str::from_utf8(&bytes).ok().filter(|_| ext == "litor").and_then(|text| with_link(text, None)) {
        Some(text) => text.into_bytes(),
        None => bytes,
    };
    crate::storage::write_atomic(&path, &bytes).map_err(io)?;
    Ok(path)
}

/// What Use the LEFA version did.
#[derive(Debug, Clone, PartialEq)]
pub struct Taken2 {
    /// Where the copy from this Mac was kept.
    pub backup: PathBuf,
    /// The document's text now: revision `number`, with the link moved to it.
    pub text: String,
    pub link: LefaLink,
}

/// Use the LEFA version: keep `current` (the document as it stands here,
/// saved or not) as `<name> (backup <date>).litor` beside `doc`, then write
/// revision `number` over `doc`, linked with `number` as its base.
pub fn take_lefa(client: &Client, link: &LefaLink, number: u32, doc: &Path, current: &str, at: u64) -> Result<Taken2, LefaError> {
    let (name, bytes) = client.download_source(&link.project_id, number)?;
    if extension(&name) != "litor" {
        return Err(LefaError::Local {
            message: tf("v{n} is a .{ext} file, not a Litor project; Keep both saves it beside this one", &[("n", &number), ("ext", &extension(&name))]),
        });
    }
    let text = String::from_utf8(bytes).map_err(|_| not_litor())?;
    let hash = content_hash(&text).ok_or_else(not_litor)?;
    let backup = beside(doc, &format!("backup {}", stamp(at)), "litor");
    crate::storage::write_atomic(&backup, current.as_bytes()).map_err(io)?;
    let link = after_sync(link, number, Some(hash), at);
    let text = with_link(&text, Some(&link)).ok_or_else(not_litor)?;
    crate::storage::write_atomic(doc, text.as_bytes()).map_err(io)?;
    Ok(Taken2 { backup, text, link })
}

#[cfg(test)]
mod tests {
    use super::super::mock::{Mock, Reply, Request, field};
    use super::*;
    use serde_json::json;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// A folder of its own, removed afterwards.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            static N: AtomicU32 = AtomicU32::new(0);
            let dir = std::env::temp_dir().join(format!("litor-share-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn until<T>(mut poll: impl FnMut() -> Option<T>) -> T {
        let start = Instant::now();
        loop {
            if let Some(v) = poll() {
                return v;
            }
            assert!(start.elapsed() < Duration::from_secs(10), "never ended");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn revision(number: u32, status: &str) -> serde_json::Value {
        json!({ "id": format!("r{number}"), "number": number, "label": "", "status": status, "partCount": 2333, "isCurrent": false, "createdAt": "2026-11-29T03:00:00.000Z" })
    }

    fn project_json(id: &str, current: Option<u32>) -> serde_json::Value {
        json!({ "id": id, "title": "Voltron", "url": format!("/projects/{id}"), "status": "published", "currentRevision": current })
    }

    fn doc(dir: &Path, text: &str) -> PathBuf {
        let path = dir.join("Voltron.litor");
        std::fs::write(&path, text).unwrap();
        path
    }

    fn sample_text(link: Option<&LefaLink>) -> String {
        let mut value = json!({ "schema_version": 13, "name": "Voltron", "parts": [ { "id": 1, "part": "3001" } ] });
        if let Some(link) = link {
            value["lefa"] = serde_json::to_value(link).unwrap();
        }
        serde_json::to_string_pretty(&value).unwrap()
    }

    fn plan(path: PathBuf, base: Option<u32>, force: bool) -> SyncPlan {
        SyncPlan {
            project_id: "p".into(),
            path,
            name: "Voltron".into(),
            label: Some("Wings".into()),
            base,
            force,
            local: Some(16),
            expect: Some(6),
            auto: false,
            unsure: Vec::new(),
        }
    }

    #[test]
    fn a_sync_uploads_privately_then_waits_for_the_conversion() {
        let polls = Arc::new(AtomicU32::new(0));
        let seen = polls.clone();
        let mock = Mock::start(move |r| {
            if r.method == "POST" {
                Reply::json(202, json!({ "revision": { "id": "r6", "number": 6, "status": "uploaded" }, "status_url": "/x", "page": "/y" }))
            } else if seen.fetch_add(1, Ordering::SeqCst) == 0 {
                Reply::json(200, json!({ "revision": { "id": "r6", "number": 6, "status": "converting", "progress": { "stage": "convert", "pct": 40 } } }))
            } else {
                Reply::json(200, json!({ "revision": revision(6, "ready") }))
            }
        });
        let dir = TempDir::new();
        let text = sample_text(None);
        let path = doc(dir.path(), &text);
        let client = mock.client(Some("lefa_t"));
        let jobs = Jobs::new();
        let mut run = SyncRun::start(plan(path, Some(5), false), &client, &jobs);
        run.poll_every = Duration::from_millis(10);
        assert_eq!(run.steps()[3].state, StepState::Waiting);
        let mut saw_converting = false;
        let end = until(|| {
            let end = run.poll(&client, &jobs);
            if run.steps()[2].state == StepState::Current {
                saw_converting = true;
            }
            end
        });
        let SyncEnd::Ready { number, taken, parts } = end else { panic!("{end:?}") };
        assert_eq!(number, 6);
        assert_eq!(parts, Some(2333));
        assert_eq!(taken.hash, content_hash(&text), "the hash of what went up");
        assert!(saw_converting, "Convert on LEFA was the current step while it converted");
        assert!(run.steps().iter().all(|s| s.state == StepState::Done), "{:?}", run.steps());

        let requests = mock.requests();
        let upload = &requests[0];
        assert_eq!(upload.method, "POST");
        let form = upload.form();
        assert_eq!(field(&form, "current").unwrap().text(), "false", "a sync never changes what others see");
        assert_eq!(field(&form, "base").unwrap().text(), "5");
        assert!(field(&form, "force").is_none());
        assert_eq!(field(&form, "label").unwrap().text(), "Wings");
        assert!(requests[1..].iter().all(|r| r.method == "GET" && r.target.contains("revisions?id=r6")), "polled by id");
        assert!(requests.len() >= 3, "polled until ready");
    }

    /// LEFA converting r6 until it is asked to stop (`cancel`: what the
    /// cancel route answers), then ready if the cancel did not take.
    fn converting_until(cancel: Reply) -> (Mock, Arc<AtomicU32>) {
        let cancels = Arc::new(AtomicU32::new(0));
        let asked = cancels.clone();
        let mock = Mock::start(move |r| {
            if r.method == "POST" && r.target.ends_with("/revisions") {
                Reply::json(202, json!({ "revision": { "id": "r6", "number": 6, "status": "uploaded" } }))
            } else if r.target.ends_with("/revisions/6/cancel") {
                asked.fetch_add(1, Ordering::SeqCst);
                cancel.clone()
            } else if asked.load(Ordering::SeqCst) == 0 {
                Reply::json(200, json!({ "revision": { "id": "r6", "number": 6, "status": "converting", "progress": { "stage": "convert", "pct": 40 } } }))
            } else {
                Reply::json(200, json!({ "revision": revision(6, "ready") }))
            }
        });
        (mock, cancels)
    }

    #[test]
    fn a_conversion_is_cancelled_from_the_status_bar_and_stays_as_cancelled() {
        let mut cancelled = revision(6, "failed");
        cancelled["failure"] = json!({ "step": "cancelled", "message": "The conversion was cancelled." });
        let (mock, cancels) = converting_until(Reply::json(200, json!({ "revision": cancelled })));
        let dir = TempDir::new();
        let path = doc(dir.path(), &sample_text(None));
        let client = mock.client(Some("lefa_t"));
        let jobs = Jobs::new();
        let mut run = SyncRun::start(plan(path, Some(5), false), &client, &jobs);
        run.poll_every = Duration::from_millis(10);
        assert_eq!(run.activity().cancel, None, "nothing to cancel while the file goes up");
        until(|| run.poll(&client, &jobs).map(|_| ()).or(run.can_cancel().then_some(())));
        assert_eq!(run.activity().cancel, Some(LefaAction::CancelConversion));
        run.cancel_conversion(&client, &jobs);
        let end = until(|| run.poll(&client, &jobs));
        assert_eq!(end, SyncEnd::Cancelled { number: 6 });
        assert_eq!(cancels.load(Ordering::SeqCst), 1);
        let cancel = mock.requests().into_iter().find(|r| r.target.ends_with("/cancel")).unwrap();
        assert_eq!((cancel.method.as_str(), cancel.target.as_str()), ("POST", "/api/litor/v1/projects/p/revisions/6/cancel"));
    }

    #[test]
    fn a_lefa_that_cannot_cancel_hides_cancel_and_the_conversion_goes_on() {
        let (mock, _) = converting_until(Reply::bytes(404, "text/plain", b"404 Not Found".to_vec()));
        let dir = TempDir::new();
        let path = doc(dir.path(), &sample_text(None));
        let client = mock.client(Some("lefa_t"));
        let jobs = Jobs::new();
        let mut run = SyncRun::start(plan(path, Some(5), false), &client, &jobs);
        run.poll_every = Duration::from_millis(10);
        until(|| run.poll(&client, &jobs).map(|_| ()).or(run.can_cancel().then_some(())));
        run.cancel_conversion(&client, &jobs);
        let end = until(|| run.poll(&client, &jobs));
        assert!(matches!(end, SyncEnd::Ready { number: 6, .. }), "{end:?}");
        assert!(run.cancel_unsupported && !run.can_cancel());
        assert_eq!(run.activity().cancel, None);
    }

    #[test]
    fn a_failed_conversion_is_converted_again_without_uploading_twice() {
        let mock = Mock::start(|r| {
            if r.target.ends_with("/revisions/6/retry") {
                Reply::json(202, json!({ "revision": revision(6, "uploaded") }))
            } else if r.method == "GET" {
                Reply::json(200, json!({ "revision": revision(6, "ready") }))
            } else {
                Reply::error(500, "no upload expected")
            }
        });
        let dir = TempDir::new();
        let path = doc(dir.path(), &sample_text(None));
        let client = mock.client(Some("lefa_t"));
        let jobs = Jobs::new();
        let taken = Taken { bytes: 120, hash: Some("h6".into()), at: 1_700_000_000 };
        let uploaded = UploadedRevision { id: "r6".into(), number: 6, status: RevisionStatus::Failed };
        let mut run = SyncRun::reconvert(plan(path, Some(5), false), uploaded, taken.clone(), &client, &jobs);
        run.poll_every = Duration::from_millis(10);
        assert!(run.reconverting());
        assert_eq!(run.steps()[2].state, StepState::Current, "Convert on LEFA, straight away");
        let end = until(|| run.poll(&client, &jobs));
        assert_eq!(end, SyncEnd::Ready { number: 6, taken, parts: Some(2333) });
        let requests = mock.requests();
        assert_eq!(requests[0].target, "/api/litor/v1/projects/p/revisions/6/retry");
        assert!(requests.iter().all(|r| !r.target.ends_with("/revisions")), "nothing uploaded");
    }

    #[test]
    fn a_lefa_that_cannot_convert_again_says_so_and_retry_uploads_as_before() {
        let mock = Mock::start(|_| Reply::bytes(404, "text/plain", b"404 Not Found".to_vec()));
        let dir = TempDir::new();
        let path = doc(dir.path(), &sample_text(None));
        let client = mock.client(Some("lefa_t"));
        let jobs = Jobs::new();
        let uploaded = UploadedRevision { id: "r6".into(), number: 6, status: RevisionStatus::Failed };
        let mut run = SyncRun::reconvert(plan(path, Some(5), false), uploaded, Taken { bytes: 1, hash: None, at: 0 }, &client, &jobs);
        let end = until(|| run.poll(&client, &jobs));
        assert!(matches!(&end, SyncEnd::Failed(e) if e.is_unsupported()), "{end:?}");
        // What a failed conversion offers: converting again, or (without the
        // upload to do it from) uploading again.
        assert_eq!(run.failed_activity_with("x", true).retry, Some(LefaAction::RetryConversion));
        assert_eq!(run.failed_activity_with("x", false).retry, Some(LefaAction::Sync));
    }

    #[test]
    fn a_conflict_stores_nothing_and_says_which_revision_is_newer() {
        let mock = Mock::start(|_| Reply::json(409, json!({ "error": "Revision 6 is newer", "conflict": { "latest": revision(6, "ready") } })));
        let dir = TempDir::new();
        let path = doc(dir.path(), &sample_text(None));
        let client = mock.client(Some("lefa_t"));
        let jobs = Jobs::new();
        let mut run = SyncRun::start(plan(path, Some(5), false), &client, &jobs);
        let end = until(|| run.poll(&client, &jobs));
        let SyncEnd::Conflict(latest) = end else { panic!("{end:?}") };
        assert_eq!(latest.number, 6);
    }

    #[test]
    fn a_dropped_upload_leaves_retry_and_the_step_that_failed() {
        let base = format!("http://127.0.0.1:{}", super::super::mock::closed_port());
        let dir = TempDir::new();
        let path = doc(dir.path(), &sample_text(None));
        let client = Client::new(&base, Some("lefa_t".into()));
        let jobs = Jobs::new();
        let mut run = SyncRun::start(plan(path, Some(5), false), &client, &jobs);
        let end = until(|| run.poll(&client, &jobs));
        assert!(matches!(&end, SyncEnd::Failed(e) if e.is_offline()), "{end:?}");
        let words = run.failure_words(&end);
        let activity = run.failed_activity(&words);
        assert_eq!(activity.retry, Some(LefaAction::Sync));
        let safe = crate::i18n::native("Revision 16 is safe on this Mac");
        assert!(activity.error.as_deref().is_some_and(|e| e.contains(&*safe)), "{activity:?}");
        assert_eq!(activity.steps[1].state, StepState::Failed);
        assert_eq!(activity.steps[1].note, "Connection lost");
        assert_eq!(activity.steps[2].state, StepState::Waiting);
    }

    #[test]
    fn a_failed_conversion_moves_the_base_but_not_the_hash() {
        let mock = Mock::start(|r| {
            if r.method == "POST" {
                Reply::json(202, json!({ "revision": { "id": "r6", "number": 6, "status": "converting" } }))
            } else {
                Reply::json(200, json!({ "revision": { "id": "r6", "number": 6, "status": "failed", "failure": { "step": "parse", "message": "Unknown part 9999" } } }))
            }
        });
        let dir = TempDir::new();
        let path = doc(dir.path(), &sample_text(None));
        let client = mock.client(Some("lefa_t"));
        let jobs = Jobs::new();
        let mut run = SyncRun::start(plan(path, Some(5), false), &client, &jobs);
        run.poll_every = Duration::from_millis(5);
        let end = until(|| run.poll(&client, &jobs));
        assert_eq!(end, SyncEnd::ConvertFailed { number: 6, message: "Unknown part 9999".into() });
        assert_eq!(run.steps()[2].state, StepState::Failed);
        let link = LefaLink { base_revision: Some(5), last_synced_hash: Some("h5".into()), ..LefaLink::new("http://x", "p") };
        let after = after_failed_conversion(&link, 6);
        assert_eq!(after.base_revision, Some(6), "the next upload names 6 as its base");
        assert_eq!(after.last_synced_hash.as_deref(), Some("h5"), "still Local changes");
    }

    #[test]
    fn the_link_after_a_sync_names_the_new_revision_and_the_content() {
        use litor_lefa::{LinkState, Local};
        let link = LefaLink { base_revision: Some(5), last_synced_hash: Some("old".into()), ..LefaLink::new("http://x", "p") };
        // Before: changed here.
        let here = Local { hash: Some("new"), unsaved: false };
        assert_eq!(LinkState::derive(Some(&link), here, Some(5)), LinkState::LocalChanges);
        let after = after_sync(&link, 6, Some("new".into()), 1_790_000_000);
        assert_eq!(after.base_revision, Some(6));
        assert_eq!(after.last_synced_at, Some(1_790_000_000));
        assert_eq!(after.published_revision, link.published_revision, "a sync publishes nothing");
        // After, with the server's newest noted: synced.
        assert_eq!(LinkState::derive(Some(&after), here, Some(6)), LinkState::Synced);
        // An edit after it: local changes again; someone else's v7: conflict.
        assert_eq!(LinkState::derive(Some(&after), Local { hash: Some("new"), unsaved: true }, Some(6)), LinkState::LocalChanges);
        assert_eq!(LinkState::derive(Some(&after), Local { hash: Some("newer"), unsaved: false }, Some(7)), LinkState::Conflict);
    }

    #[test]
    fn writing_the_link_leaves_the_content_hash_alone() {
        let dir = TempDir::new();
        let text = sample_text(None);
        let path = doc(dir.path(), &text);
        let before = content_hash(&text);
        let link = LefaLink { base_revision: Some(6), last_synced_hash: before.clone(), ..LefaLink::new("http://x", "p") };
        write_link(&path, Some(&link)).unwrap();
        let written = std::fs::read_to_string(&path).unwrap();
        assert!(written.contains("\"lefa\""), "{written}");
        assert_eq!(content_hash(&written), before, "the link is not content");
        let back: serde_json::Value = serde_json::from_str(&written).unwrap();
        assert_eq!(serde_json::from_value::<LefaLink>(back["lefa"].clone()).unwrap(), link);
        // And with the real project writer's output too.
        let model = litor_model::Model::new();
        let real = litor_build::project::to_json(&model, "m", |_| "3001".into());
        assert_eq!(content_hash(&with_link(&real, Some(&link)).unwrap()), content_hash(&real));
    }

    #[test]
    fn unlinking_takes_the_link_out_of_the_file_and_keeps_the_rest() {
        let dir = TempDir::new();
        let link = LefaLink { base_revision: Some(6), ..LefaLink::new("http://x", "p") };
        let text = sample_text(Some(&link));
        let path = doc(dir.path(), &text);
        write_link(&path, None).unwrap();
        let written = std::fs::read_to_string(&path).unwrap();
        assert!(!written.contains("lefa"), "{written}");
        assert_eq!(content_hash(&written), content_hash(&text));
        assert!(written.contains("Voltron") && written.contains("3001"));
    }

    #[test]
    fn keep_both_saves_lefa_s_copy_beside_the_document_unlinked() {
        let theirs = sample_text(Some(&LefaLink { base_revision: Some(5), ..LefaLink::new("http://x", "p") })).replace("3001", "3003");
        let served = theirs.clone();
        let mock = Mock::start(move |_| {
            Reply::bytes(200, "application/octet-stream", served.clone().into_bytes())
                .with_header("Content-Disposition", "attachment; filename=\"Voltron.litor\"")
        });
        let dir = TempDir::new();
        let mine = sample_text(None);
        let path = doc(dir.path(), &mine);
        let client = mock.client(Some("lefa_t"));
        let copy = keep_both(&client, "p", 6, &path).unwrap();
        assert_eq!(copy, dir.path().join("Voltron (LEFA v6).litor"));
        let written = std::fs::read_to_string(&copy).unwrap();
        assert!(written.contains("3003") && !written.contains("\"lefa\""), "{written}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), mine, "the document is untouched");
        assert!(mock.only().target.ends_with("/projects/p/revisions/6/source"));
        // A second time does not write over the first copy.
        assert_eq!(keep_both(&client, "p", 6, &path).unwrap(), dir.path().join("Voltron (LEFA v6) 2.litor"));
    }

    #[test]
    fn use_the_lefa_version_backs_up_first_then_takes_revision_n() {
        let theirs = sample_text(None).replace("3001", "3003");
        let served = theirs.clone();
        let mock = Mock::start(move |_| {
            Reply::bytes(200, "application/octet-stream", served.clone().into_bytes())
                .with_header("Content-Disposition", "attachment; filename=\"Voltron.litor\"")
        });
        let dir = TempDir::new();
        let link = LefaLink { base_revision: Some(5), last_synced_hash: Some("old".into()), ..LefaLink::new("http://x", "p") };
        let on_disk = sample_text(Some(&link));
        let path = doc(dir.path(), &on_disk);
        // What is open, with an edit not yet saved.
        let open_now = on_disk.replace("3001", "3010");
        let client = mock.client(Some("lefa_t"));
        let taken = take_lefa(&client, &link, 6, &path, &open_now, 1_790_000_000).unwrap();
        assert!(taken.backup.file_name().unwrap().to_string_lossy().starts_with("Voltron (backup "), "{:?}", taken.backup);
        assert_eq!(std::fs::read_to_string(&taken.backup).unwrap(), open_now, "what was open is kept, unsaved edit and all");
        let written = std::fs::read_to_string(&path).unwrap();
        assert_eq!(written, taken.text);
        assert!(written.contains("3003"));
        assert_eq!(taken.link.base_revision, Some(6));
        assert_eq!(taken.link.last_synced_hash, content_hash(&theirs), "what is here now is v6");
        let back: serde_json::Value = serde_json::from_str(&written).unwrap();
        assert_eq!(serde_json::from_value::<LefaLink>(back["lefa"].clone()).unwrap(), taken.link, "the file carries its link");
    }

    #[test]
    fn upload_local_as_a_new_revision_forces_past_the_newer_one() {
        let mock = Mock::start(|r| {
            if r.method == "POST" {
                Reply::json(202, json!({ "revision": { "id": "r7", "number": 7, "status": "ready" } }))
            } else {
                Reply::error(500, "not asked")
            }
        });
        let dir = TempDir::new();
        let text = sample_text(None);
        let path = doc(dir.path(), &text);
        let client = mock.client(Some("lefa_t"));
        let jobs = Jobs::new();
        let mut run = SyncRun::start(plan(path, Some(5), true), &client, &jobs);
        let end = until(|| run.poll(&client, &jobs));
        let SyncEnd::Ready { number, taken, .. } = end else { panic!("{end:?}") };
        assert_eq!(number, 7);
        let form = mock.only().form();
        assert_eq!(field(&form, "force").unwrap().text(), "true");
        assert_eq!(field(&form, "base").unwrap().text(), "5");
        let link = after_sync(&LefaLink { base_revision: Some(5), ..LefaLink::new("http://x", "p") }, number, taken.hash, taken.at);
        assert_eq!(link.base_revision, Some(7), "the base is the new revision");
    }

    #[test]
    fn a_publish_waits_while_the_revision_converts_then_goes_through() {
        let calls = Arc::new(AtomicU32::new(0));
        let seen = calls.clone();
        let mock = Mock::start(move |r| {
            let body = r.json();
            if body.get("title").is_some() {
                return Reply::json(200, json!({ "project": project_json("p", Some(4)) }));
            }
            if seen.fetch_add(1, Ordering::SeqCst) < 2 {
                Reply::json(409, json!({ "error": "Revision 6 is still converting" }))
            } else {
                Reply::json(200, json!({ "project": project_json("p", Some(6)) }))
            }
        });
        let client = mock.client(Some("lefa_t"));
        let jobs = Jobs::new();
        let plan = PublishPlan {
            project_id: "p".into(),
            revision: Some(6),
            visibility: Visibility::Public,
            note: Some("Wings rebuilt".into()),
            title: Some("Voltron II".into()),
            photos: false,
            manual: false,
        };
        let mut run = PublishRun::start(plan, &client, &jobs);
        run.poll_every = Duration::from_millis(5);
        let mut saw_converting = false;
        let end = until(|| {
            let end = run.poll(&client, &jobs);
            saw_converting |= run.converting;
            end
        });
        let PublishEnd::Done(project) = end else { panic!("{end:?}") };
        assert_eq!(project.current_revision, Some(6));
        assert!(saw_converting, "NotReady reads as converting, not as failed");
        let requests = mock.requests();
        assert!(requests.iter().all(|r| r.method == "PATCH"));
        let renames = requests.iter().filter(|r| r.json().get("title").is_some()).count();
        assert_eq!(renames, 1, "renamed once, not once per try");
        let publishes: Vec<_> = requests.iter().map(|r| r.json()).filter(|b| b.get("publish").is_some()).collect();
        assert_eq!(publishes.len(), 3);
        assert_eq!(publishes[2]["publish"], json!({ "revision": 6, "visibility": "public", "note": "Wings rebuilt" }));
    }

    #[test]
    fn the_synced_record_is_the_last_save_before_the_sync_read_the_file() {
        let record = |revision: u64, at: u64, delta: Vec<DeltaOp>| BuildLogRecord {
            revision,
            parent: None,
            at,
            note: String::new(),
            thumbnail: None,
            stats: Default::default(),
            delta,
            checkpoint: None,
        };
        let log = vec![
            record(14, 100, vec![]),
            record(15, 200, vec![]),
            record(16, 300, vec![DeltaOp::PoseChange { what: "2 poses".into() }]),
        ];
        assert_eq!(synced_record(&log, 250), Some(15));
        assert_eq!(synced_record(&log, 50), None);
        assert!(poses_changed_after(&log, 15));
        assert!(!poses_changed_after(&log, 16));
    }

    #[test]
    fn changes_count_each_part_once() {
        use litor_model::{Orientation, PartInstance, PartInstanceId, Pos, StepId};
        let brick = |id: u64, x: i32| {
            PartInstance::on_grid(PartInstanceId(id), PartId(0), 4, Pos::from_cells(x, 0, 0), Orientation::IDENTITY, StepId::FIRST)
        };
        let mut then = Model::new();
        for (id, x) in [(0, 0), (1, 4), (2, 8)] {
            then.insert(brick(id, x));
        }
        let mut now = then.clone();
        now.remove(PartInstanceId(2));
        let moved = now.get_mut(PartInstanceId(1)).unwrap();
        moved.placement = brick(1, 12).placement;
        moved.color = 4;
        now.insert(brick(7, 20));
        let c = changes(&then, &now, &|_| "3001".to_owned());
        assert_eq!((c.added, c.removed, c.modified, c.parts_then, c.parts_now), (1, 1, 1, 3, 3));
    }

    // -- an answer that never came ----------------------------------------------

    /// A stand-in LEFA that keeps what it is sent: the revisions' files, by
    /// number, and the projects. With `hang_ups` it does the next upload or
    /// create and then drops that many answers: the first try's and, at 2,
    /// the client's own retry under the same `Idempotency-Key`, which it
    /// answers as LEFA does, with the first answer and not a second upload.
    #[derive(Default)]
    struct Kept {
        revisions: Vec<(u32, Vec<u8>)>,
        projects: Vec<serde_json::Value>,
        hang_ups: u32,
        answered: std::collections::HashMap<String, Reply>,
    }

    impl Kept {
        /// Remember `reply` for the request's key, then lose it if a hang-up is due.
        fn answer(&mut self, r: &Request, reply: Reply) -> Reply {
            if let Some(k) = r.header("idempotency-key") {
                self.answered.insert(k.to_owned(), reply.clone());
            }
            self.lose().unwrap_or(reply)
        }

        fn lose(&mut self) -> Option<Reply> {
            (self.hang_ups > 0).then(|| {
                self.hang_ups -= 1;
                Reply::hang_up()
            })
        }
    }

    fn keeping(kept: Arc<Mutex<Kept>>) -> Mock {
        Mock::start(move |r| {
            let mut s = kept.lock().unwrap();
            if let Some(first) = r.header("idempotency-key").and_then(|k| s.answered.get(k).cloned()) {
                return s.lose().unwrap_or_else(|| first.with_header("Idempotent-Replayed", "true"));
            }
            let path = r.target.split('?').next().unwrap_or_default().to_owned();
            let latest = s.revisions.iter().map(|(n, _)| *n).max().unwrap_or(0);
            match (r.method.as_str(), path.as_str()) {
                ("POST", "/api/litor/v1/projects") => {
                    let n = s.projects.len() + 1;
                    let project = json!({ "id": format!("p{n}"), "title": r.json()["title"], "status": "draft", "createdAt": iso(now()) });
                    s.projects.push(project.clone());
                    s.answer(r, Reply::json(201, json!({ "project": project })))
                }
                ("GET", "/api/litor/v1/projects") => Reply::json(200, json!({ "projects": s.projects })),
                ("POST", _) => {
                    let form = r.form();
                    let base = field(&form, "base").map(|f| f.text().parse::<u32>().unwrap());
                    if base.is_some_and(|b| latest > b) && field(&form, "force").is_none() {
                        return Reply::json(409, json!({ "error": "newer", "conflict": { "latest": revision(latest, "ready") } }));
                    }
                    s.revisions.push((latest + 1, field(&form, "file").unwrap().body.clone()));
                    s.answer(r, Reply::json(202, json!({ "revision": { "id": format!("r{}", latest + 1), "number": latest + 1, "status": "uploaded" } })))
                }
                ("GET", p) if p.ends_with("/source") => {
                    let n: u32 = p.rsplit('/').nth(1).unwrap().parse().unwrap();
                    match s.revisions.iter().find(|(m, _)| *m == n) {
                        Some((_, file)) => Reply::bytes(200, "application/octet-stream", file.clone())
                            .with_header("Content-Disposition", "attachment; filename=\"Voltron.litor\""),
                        None => Reply::error(404, "Version not found."),
                    }
                }
                ("GET", _) => match r.target.split_once("?id=r") {
                    Some((_, n)) => Reply::json(200, json!({ "revision": revision(n.parse().unwrap(), "ready") })),
                    None => {
                        let mut all: Vec<_> = s.revisions.iter().map(|(n, _)| revision(*n, "ready")).collect();
                        all.reverse();
                        Reply::json(200, json!({ "revisions": all }))
                    }
                },
                _ => Reply::error(500, "not asked"),
            }
        })
    }

    fn iso(at: u64) -> String {
        let (y, m, d) = crate::ui::home::civil(at / 86_400);
        let s = at % 86_400;
        format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.000Z", s / 3_600, s % 3_600 / 60, s % 60)
    }

    fn sync_once(plan: SyncPlan, client: &Client) -> (SyncRun, SyncEnd) {
        let jobs = Jobs::new();
        let mut run = SyncRun::start(plan, client, &jobs);
        run.poll_every = Duration::from_millis(5);
        let end = until(|| run.poll(client, &jobs));
        (run, end)
    }

    /// The POSTs LEFA acted on: a retry under the same key is the same one.
    fn posts(mock: &Mock) -> Vec<Request> {
        let mut seen = std::collections::HashSet::new();
        mock.requests()
            .into_iter()
            .filter(|r| r.method == "POST" && r.header("idempotency-key").is_none_or(|k| seen.insert(k.to_owned())))
            .collect()
    }

    fn uploads(mock: &Mock) -> usize {
        posts(mock).len()
    }

    /// LEFA has revisions 1 to `n` of someone else's model.
    fn with_revisions(n: u32) -> Kept {
        let theirs = sample_text(None).replace("3001", "3003").into_bytes();
        Kept { revisions: (1..=n).map(|i| (i, theirs.clone())).collect(), ..Kept::default() }
    }

    #[test]
    fn a_first_sync_whose_answer_was_lost_is_found_not_uploaded_twice() {
        let kept = Arc::new(Mutex::new(Kept { hang_ups: 2, ..Kept::default() }));
        let mock = keeping(kept.clone());
        let dir = TempDir::new();
        let text = sample_text(None);
        let path = doc(dir.path(), &text);
        let client = mock.client(Some("lefa_t"));

        let (run, end) = sync_once(plan(path.clone(), None, false), &client);
        assert!(matches!(&end, SyncEnd::Failed(e) if e.outcome_unknown()), "{end:?}");
        assert_eq!(run.unsure(), content_hash(&text).as_deref(), "what may be on LEFA now");
        let words = run.failure_words(&end);
        assert!(words.contains("may have arrived") && !words.contains("nothing changed"), "{words}");

        // Retry: LEFA is looked at first, and v1 is this upload.
        let retry = SyncPlan { unsure: run.unsure().into_iter().map(str::to_owned).collect(), ..plan(path, None, false) };
        let (_, end) = sync_once(retry, &client);
        let SyncEnd::Ready { number, taken, .. } = end else { panic!("{end:?}") };
        assert_eq!(number, 1);
        assert_eq!(taken.hash, content_hash(&text));
        assert_eq!(uploads(&mock), 1, "one upload, not two");
        assert_eq!(kept.lock().unwrap().revisions.len(), 1, "no second identical revision");
    }

    #[test]
    fn one_lost_answer_is_taken_from_the_retry_under_the_same_key() {
        let kept = Arc::new(Mutex::new(Kept { hang_ups: 1, ..with_revisions(5) }));
        let mock = keeping(kept.clone());
        let dir = TempDir::new();
        let path = doc(dir.path(), &sample_text(None));
        let client = mock.client(Some("lefa_t"));

        let (_, end) = sync_once(plan(path, Some(5), false), &client);
        assert!(matches!(end, SyncEnd::Ready { number: 6, .. }), "{end:?}");
        let sent: Vec<_> = mock.requests().into_iter().filter(|r| r.method == "POST").collect();
        assert_eq!(sent.len(), 2, "the try, then the retry");
        assert_eq!(sent[0].header("idempotency-key"), sent[1].header("idempotency-key"));
        assert_eq!(kept.lock().unwrap().revisions.len(), 6, "one upload stored");
    }

    #[test]
    fn a_later_sync_whose_answer_was_lost_is_found_with_no_conflict() {
        let kept = Arc::new(Mutex::new(Kept { hang_ups: 2, ..with_revisions(5) }));
        let mock = keeping(kept.clone());
        let dir = TempDir::new();
        let path = doc(dir.path(), &sample_text(None));
        let client = mock.client(Some("lefa_t"));

        let (run, end) = sync_once(plan(path.clone(), Some(5), false), &client);
        assert!(matches!(&end, SyncEnd::Failed(_)), "{end:?}");
        let retry = SyncPlan { unsure: run.unsure().into_iter().map(str::to_owned).collect(), ..plan(path, Some(5), false) };
        let (_, end) = sync_once(retry, &client);
        assert!(matches!(end, SyncEnd::Ready { number: 6, .. }), "{end:?}");
        assert_eq!(uploads(&mock), 1);
        assert_eq!(kept.lock().unwrap().revisions.len(), 6);
    }

    #[test]
    fn a_409_against_our_own_lost_upload_is_the_sync_done() {
        // The answer to v6 was lost, and nothing here remembers it (the app
        // was closed since): the retry is refused against v6, which is ours.
        let kept = Arc::new(Mutex::new(Kept { hang_ups: 2, ..with_revisions(5) }));
        let mock = keeping(kept.clone());
        let dir = TempDir::new();
        let path = doc(dir.path(), &sample_text(None));
        let client = mock.client(Some("lefa_t"));
        let _ = sync_once(plan(path.clone(), Some(5), false), &client);
        let (_, end) = sync_once(plan(path.clone(), Some(5), false), &client);
        assert!(matches!(end, SyncEnd::Ready { number: 6, .. }), "{end:?}");
        assert_eq!(kept.lock().unwrap().revisions.len(), 6, "nothing more stored");

        // Someone else's v7 is still a conflict, for the builder.
        kept.lock().unwrap().revisions.push((7, sample_text(None).replace("3001", "3005").into_bytes()));
        let (_, end) = sync_once(plan(path, Some(6), false), &client);
        assert!(matches!(&end, SyncEnd::Conflict(latest) if latest.number == 7), "{end:?}");
    }

    #[test]
    fn after_a_lost_upload_and_an_edit_the_next_goes_on_top_of_it() {
        let kept = Arc::new(Mutex::new(Kept { hang_ups: 2, ..with_revisions(5) }));
        let mock = keeping(kept.clone());
        let dir = TempDir::new();
        let path = doc(dir.path(), &sample_text(None));
        let client = mock.client(Some("lefa_t"));
        let (run, _) = sync_once(plan(path.clone(), Some(5), false), &client);
        let lost: Vec<String> = run.unsure().into_iter().map(str::to_owned).collect();
        assert_eq!(lost.len(), 1);

        // Changed and saved since: v6 is the earlier try, not this one.
        let edited = sample_text(None).replace("3001", "3010");
        std::fs::write(&path, &edited).unwrap();
        let (_, end) = sync_once(SyncPlan { unsure: lost, ..plan(path, Some(5), false) }, &client);
        let SyncEnd::Ready { number, taken, .. } = end else { panic!("{end:?}") };
        assert_eq!(number, 7);
        assert_eq!(taken.hash, content_hash(&edited));
        let posts = posts(&mock);
        assert_eq!(posts.len(), 2);
        assert_eq!(field(&posts[1].form(), "base").unwrap().text(), "6", "on top of the lost v6, so no conflict");
    }

    #[test]
    fn a_create_whose_answer_was_lost_is_found_not_made_twice() {
        let kept = Arc::new(Mutex::new(Kept { hang_ups: 2, ..Kept::default() }));
        let mock = keeping(kept.clone());
        let client = mock.client(Some("lefa_t"));
        let attempt = CreateAttempt { title: "Voltron".into(), at: now(), known: Vec::new() };
        let e = create_project(&client, "Voltron", None).unwrap_err();
        assert!(e.outcome_unknown(), "{e:?}");
        let again = create_project(&client, "Voltron", Some(&attempt)).unwrap();
        let Created::Found(project) = again else { panic!("{again:?}") };
        assert_eq!(project.id, "p1");
        assert_eq!(uploads(&mock), 1, "one create, not two");
        assert_eq!(kept.lock().unwrap().projects.len(), 1);
    }

    #[test]
    fn a_lost_create_takes_only_a_project_it_can_be_sure_of() {
        let at = 1_795_000_000;
        let project = |id: &str, title: &str, created: u64| -> Project {
            serde_json::from_value(json!({ "id": id, "title": title, "status": "draft", "createdAt": iso(created) })).unwrap()
        };
        let attempt = CreateAttempt { title: "Voltron".into(), at, known: vec!["old".into()] };
        let found = |all: &[Project]| made_by(&attempt, all);

        assert_eq!(found(&[project("p9", "Voltron", at + 2)]), Some(Created::Found(Box::new(project("p9", "Voltron", at + 2)))));
        assert_eq!(found(&[]), None, "nothing was made: make it");
        assert_eq!(found(&[project("p9", "Another", at + 2)]), None, "another title is not it");
        assert_eq!(found(&[project("old", "Voltron", at + 2)]), None, "one known before the try is not it");
        let mut synced = project("p9", "Voltron", at + 2);
        synced.latest_revision = Some(serde_json::from_value(json!({ "number": 1 })).unwrap());
        assert_eq!(found(&[synced]), None, "one with a revision is someone's work");
        // Not sure: ask, never guess.
        assert_eq!(found(&[project("p9", "Voltron", at + 2), project("p8", "Voltron", at + 5)]), Some(Created::Unsure));
        assert_eq!(found(&[project("p9", "Voltron", at + 3_600)]), Some(Created::Unsure), "made an hour off");
        let mut undated = project("p9", "Voltron", at);
        undated.created_at.clear();
        assert_eq!(found(&[undated]), Some(Created::Unsure));
    }
}
