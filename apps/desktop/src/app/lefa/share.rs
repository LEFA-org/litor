//! Share, Sync and Publish, as the app runs them.
//!
//! Each `lefa_*` method here is what one `LefaAction` asks for;
//! `LitorApp::lefa_dispatch` (`mod.rs`) calls it. The work itself — the
//! upload and its conversion, the publish, a conflict's downloads — is in
//! `sync.rs`; the dialogs are drawn by `ui/lefa_share.rs`.
//!
//! - **Link** (LF-06): a new private draft, or one of the account's
//!   projects. The link is written into the file, and the first sync starts.
//! - **Sync** (LF-07, 08, 08b): the saved file goes up as a private revision
//!   (`current=false`, `base`); the status bar shows the steps. A 409 opens
//!   the conflict (LF-14). With sync after save (Preferences, or the link's
//!   own policy) a save starts one with no dialog. Sync never publishes.
//!   While LEFA converts, the status bar offers Cancel conversion; after a
//!   failed conversion, Retry converts the same upload again on LEFA. A
//!   LEFA without those routes gets no Cancel, and Retry uploads again.
//! - **Publish** (LF-09, 10): the only act that changes what others see.
//!   The dialog says what it does to the feedback pins on the current
//!   revision (stay, move, lose their part), for the revision picked or
//!   for this Mac's model before it is synced; nothing on a LEFA that
//!   cannot say.
//! - **Project connection** (LF-15): which project, sync policy, unlink.
//! - **History** (LF-13): LEFA's revisions beside this Mac's.
//!
//! The link is written into the `.litor` file quietly (`sync::write_link`)
//! after a sync, a publish or a policy change: the content is untouched, so
//! the document neither looks changed nor gets a revision, its content hash
//! stays put, and a sync after save does not start itself again.

use std::path::{Path, PathBuf};

use litor_lefa::{Client, Job, LefaLink, LinkState, Project, ProjectStatus, Revision, SyncPolicy};

use super::sync::{self, CreateAttempt, Created, PublishEnd, PublishPlan, PublishRun, SyncEnd, SyncPlan, SyncRun, Taken2};
use super::{LefaAction, now};
use crate::app::{LitorApp, Pending};
use crate::i18n::{plural, t, tf};
use crate::ui::lefa_share::{
    self as view, Badge, ChangesShown, ConflictAction, ConflictChoice, ConnectionAction, LinkAction, LinkChoice, LinkDraft,
    LinkMode, Pick, PinsShown, PublishAction, PublishDraft, PublishedAction, RemoteAction, RemoteRow, ReplaceAction, Side, Source,
    SyncAction, Visibility,
};
use ultima_egui::icons as lucide;

/// How long LEFA's revision list is trusted before History asks again.
const REVISIONS_STALE: u64 = 60;

/// The dialog up, if any. One at a time.
pub(crate) enum Dialog {
    Link { draft: LinkDraft, replacing: bool, busy: bool, error: Option<String> },
    Sync { note: String, changes: ChangesShown },
    Conflict(Conflict),
    Publish { draft: PublishDraft, preset: Option<u32>, error: Option<String> },
    Published { version: u32, public: bool, previous: Option<u32>, meta: String },
    Connection { confirm: bool },
}

pub(crate) struct Conflict {
    /// LEFA's newer revision.
    pub latest: u32,
    /// What LEFA says of it, once known.
    pub info: Option<Revision>,
    pub choice: ConflictChoice,
    /// Nothing changed here; only LEFA did.
    pub update_only: bool,
    pub busy: bool,
    pub error: Option<String>,
    /// Keep both is done: where the copy went.
    pub kept: Option<PathBuf>,
}

/// A conflict's download, done.
enum Resolved {
    Kept(PathBuf),
    Took(Taken2),
}

/// The Publish dialog's pin summary: asked once per pick.
#[derive(Default)]
pub(crate) struct Impact {
    /// What it was asked for: a revision number, or `None` for this Mac's
    /// model.
    pub key: Option<(String, Option<u32>)>,
    job: Option<Job<litor_lefa::PinImpact>>,
    pub result: Option<litor_lefa::PinImpact>,
    /// This LEFA has no route for it: the dialog shows no summary.
    pub unsupported: bool,
}

/// How many pins that need a look the Publish dialog names one by one.
const PINS_LISTED: usize = 4;

/// What a pin summary says, from LEFA's answer: `None` when there is
/// nothing to say (no current revision, or no open pins on it).
pub(crate) fn pins_shown(impact: &litor_lefa::PinImpact) -> Option<PinsShown> {
    use litor_lefa::PinOutcome;
    let from = impact.from?;
    if impact.total == 0 {
        return None;
    }
    if !impact.ready {
        let to = impact.to.map_or_else(String::new, |n| n.to_string());
        let summary = plural(
            impact.total as usize,
            "{n} open feedback pin is on v{from}. What happens to it shows once v{to} is converted.",
            "{n} open feedback pins are on v{from}. What happens to them shows once v{to} is converted.",
        )
        .replace("{from}", &from.to_string())
        .replace("{to}", &to);
        return Some(PinsShown { summary, ..PinsShown::default() });
    }
    let (stay, moves, orphaned) = (impact.stay as usize, impact.moves as usize, impact.orphaned as usize);
    let summary = if moves == 0 && orphaned == 0 {
        plural(stay, "The open feedback pin on v{from} carries over as it is.", "All {n} open feedback pins on v{from} carry over as they are.")
            .replace("{from}", &from.to_string())
    } else {
        let mut bits = Vec::new();
        if stay > 0 {
            bits.push(plural(stay, "{n} carries over", "{n} carry over"));
        }
        if moves > 0 {
            bits.push(plural(moves, "{n} moves with a changed part and needs a look", "{n} move with changed parts and need a look"));
        }
        if orphaned > 0 {
            bits.push(plural(orphaned, "{n} loses its part", "{n} lose their parts"));
        }
        tf("Feedback pins on v{from}: {list}.", &[("from", &from), ("list", &bits.join(", "))])
    };
    let flagged: Vec<_> = impact.pins.iter().filter(|p| matches!(p.outcome, PinOutcome::Move | PinOutcome::Orphaned)).collect();
    let mut lines: Vec<String> = flagged
        .iter()
        .take(PINS_LISTED)
        .map(|p| {
            let why = match p.reason.as_str() {
                "moved" => t("the part moved"),
                "recolored" => t("the part changed colour"),
                "replaced" => t("the part became another part"),
                "removed" => t("the part is gone"),
                _ => t("needs a look"),
            };
            let body = short_body(&p.body);
            tf("#{n} {body} — {why}", &[("n", &p.number), ("body", &body), ("why", &why)])
        })
        .collect();
    if flagged.len() > PINS_LISTED {
        lines.push(tf("and {n} more", &[("n", &(flagged.len() - PINS_LISTED))]));
    }
    Some(PinsShown { summary, lines, busy: false, warn: orphaned > 0 })
}

/// A comment's first words, for one line.
fn short_body(body: &str) -> String {
    const MAX: usize = 40;
    let line = body.lines().next().unwrap_or("").trim();
    if line.chars().count() <= MAX {
        line.to_owned()
    } else {
        format!("{}…", line.chars().take(MAX - 1).collect::<String>().trim_end())
    }
}

/// What waits for the running sync to be ready.
enum Then {
    Publish(PublishPlan),
}

/// LEFA's revisions of the linked project, for History and the dialogs.
#[derive(Default)]
struct Revisions {
    project: String,
    rows: Option<Vec<Revision>>,
    at: u64,
    job: Option<(String, Job<Vec<Revision>>)>,
    error: Option<String>,
}

/// History's LEFA half: the filter and the open row.
#[derive(Default)]
pub(crate) struct HistoryLefa {
    pub source: Source,
    pub selected: Option<u32>,
}

/// Share, Sync and Publish's state while the app runs. Held as
/// `self.lefa.share`.
#[derive(Default)]
pub struct Share {
    pub(crate) dialog: Option<Dialog>,
    sync: Option<(SyncRun, Client)>,
    /// The plan of the sync that failed, for Retry.
    failed: Option<SyncPlan>,
    /// A failed conversion's upload (the revision and the bytes), for Retry
    /// to convert again without uploading.
    failed_conversion: Option<(litor_lefa::UploadedRevision, sync::Taken)>,
    /// This LEFA has no route to convert a revision again: Retry uploads.
    no_reconvert: bool,
    /// This LEFA has no route to cancel a conversion: Cancel is not offered.
    no_cancel: bool,
    /// What Publish would do to the feedback pins (`POST …/pin-impact`).
    pub(crate) impact: Impact,
    then: Option<Then>,
    publish: Option<(PublishRun, Client)>,
    creating: Option<Job<Created>>,
    /// The new project last asked for, while its answer is due or was lost:
    /// Link project again looks on LEFA for it before asking for another.
    create_attempt: Option<(CreateAttempt, bool)>,
    /// Uploads that went out whole and got no answer, as (project, content
    /// hash): the next sync of that project looks on LEFA for them first.
    lost_uploads: Vec<(String, String)>,
    resolving: Option<Job<Resolved>>,
    restoring: Option<(u32, Job<PathBuf>)>,
    revisions: Revisions,
    pub(crate) history: HistoryLefa,
    /// A save after which a sync is wanted came while one was running.
    autosync_pending: bool,
    /// Share is saving the document itself: the save hook stays out of it.
    own_save: bool,
    /// The linked project as LEFA last answered it (a publish, a create).
    project: Option<Project>,
    /// Open the status bar's popover on the next frame (headless captures).
    pub(crate) show_activity: bool,
}

impl Share {
    /// A sync is on its way.
    pub fn syncing(&self) -> bool {
        self.sync.is_some()
    }

    /// A sync came back 409: LEFA has `latest`, newer than the base. Nothing
    /// waits on the sync any more. The conflict opens (LF-14), Keep both
    /// chosen — unless the sync was one after a save, which leaves the
    /// conflict to the status bar and says so in the words returned.
    pub(crate) fn conflicted(&mut self, latest: Revision, auto: bool) -> Option<String> {
        self.then = None;
        if auto {
            return Some(tf(
                "Not synced: LEFA has a newer revision, v{n}. Review the conflict from the status bar.",
                &[("n", &latest.number)],
            ));
        }
        self.dialog = Some(Dialog::Conflict(Conflict {
            latest: latest.number,
            info: Some(latest),
            choice: ConflictChoice::KeepBoth,
            update_only: false,
            busy: false,
            error: None,
            kept: None,
        }));
        None
    }
}

/// What a save of a linked document asks of sync after save.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutoSync {
    No,
    Now,
    /// When the sync running now is done.
    Later,
}

/// Whether a save should start a sync: only a linked document, with sync
/// after save on (Preferences or the link's own policy), while connected,
/// with something new to send and nothing newer on LEFA — and never for a
/// save Share made itself.
pub fn autosync(
    everywhere: bool,
    link: Option<&LefaLink>,
    connected: bool,
    own_save: bool,
    saved_hash: Option<&str>,
    latest: Option<u32>,
    running: bool,
) -> AutoSync {
    let Some(link) = link else { return AutoSync::No };
    let wanted = everywhere || link.sync_policy == SyncPolicy::AfterSave;
    if !wanted || !connected || own_save {
        return AutoSync::No;
    }
    if saved_hash.is_some() && saved_hash == link.last_synced_hash.as_deref() {
        return AutoSync::No;
    }
    // Someone else's newer revision: an upload would be refused, and a
    // conflict is for the builder to look at, not a save to set off.
    if latest.is_some_and(|l| l > link.base_revision.unwrap_or(0)) {
        return AutoSync::No;
    }
    if running { AutoSync::Later } else { AutoSync::Now }
}

impl LitorApp {
    // -- helpers -------------------------------------------------------------

    /// The open document's name.
    fn share_name(&self) -> String {
        self.document
            .as_ref()
            .and_then(|p| p.file_stem())
            .map_or_else(|| t("Untitled").to_owned(), |n| n.to_string_lossy().into_owned())
    }

    /// The linked project, as LEFA last described it.
    fn share_project(&self) -> Option<Project> {
        let link = self.lefa_link.as_ref()?;
        if let Some(p) = &self.lefa.share.project
            && p.id == link.project_id
        {
            return Some(p.clone());
        }
        self.lefa.projects().and_then(|all| all.iter().find(|p| p.id == link.project_id).cloned())
    }

    /// The linked project's page, as a whole URL.
    fn share_url(&self) -> Option<String> {
        let link = self.lefa_link.as_ref()?;
        let path = self.share_project().map(|p| p.url).filter(|u| !u.is_empty()).unwrap_or_else(|| format!("/projects/{}", link.project_id));
        Some(self.lefa.anonymous().absolute(&path))
    }

    /// The version everyone sees, when the project is published.
    fn share_public(&self) -> Option<u32> {
        let project = self.share_project();
        match &project {
            Some(p) if p.status == ProjectStatus::Published => p.current_revision,
            Some(_) => None,
            None => self.lefa_link.as_ref().and_then(|l| l.published_revision),
        }
    }

    /// `Revision 16` when the document has a history, else `This Mac`.
    fn share_here(&self, dirty_saves: bool) -> String {
        let next = self.doc_revision_saved + u64::from(dirty_saves && self.is_dirty());
        if next > 0 { tf("Revision {n}", &[("n", &next)]) } else { t("This Mac").to_owned() }
    }

    /// The document is another account's link: say whose, and send nothing.
    /// True when it was refused.
    pub(crate) fn share_refuse_other_account(&mut self) -> bool {
        let Some(handle) = self.lefa_other_account() else { return false };
        self.status = format!("{}. {}", super::other_account_words(&handle), super::other_account_hint(&handle));
        true
    }

    /// The account signed in, as a link records it.
    fn share_me(&self) -> Option<(String, String)> {
        self.lefa.me().map(|m| (m.user.id.clone(), m.user.handle.clone()))
    }

    /// A save made by Share itself: no sync after save from it.
    fn share_save(&mut self) {
        self.lefa.share.own_save = true;
        self.save_project();
        self.lefa.share.own_save = false;
    }

    /// Write the link into the document's file without saving its content.
    fn share_write_link(&mut self) {
        let Some(path) = self.document.clone() else { return };
        if let Err(e) = sync::write_link(&path, self.lefa_link.as_ref()) {
            self.status = tf("Could not write the LEFA link into the file — {e}", &[("e", &e)]);
            return;
        }
        self.lefa_remember_link();
    }

    /// The link of the file a sync was for: changed by `change`, and written.
    /// The open document's own when it is that file; else straight to disk.
    fn share_update_link(&mut self, path: &Path, project: &str, change: impl Fn(&LefaLink) -> LefaLink) {
        if self.document.as_deref() == Some(path)
            && let Some(link) = self.lefa_link.as_ref().filter(|l| l.project_id == project)
        {
            self.lefa_link = Some(change(link));
            self.share_write_link();
            return;
        }
        // Another document is open now: the file still gets its link.
        let Ok(text) = std::fs::read_to_string(path) else { return };
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else { return };
        let Some(link) = value.get("lefa").and_then(|v| serde_json::from_value::<LefaLink>(v.clone()).ok()) else { return };
        if link.project_id == project {
            let _ = sync::write_link(path, Some(&change(&link)));
        }
    }

    // -- the frame -----------------------------------------------------------

    /// Each frame: what finished.
    pub(super) fn lefa_share_poll(&mut self) {
        self.share_poll_sync();
        self.share_poll_publish();
        self.share_poll_create();
        self.share_poll_resolve();
        self.share_poll_restore();
        self.share_poll_revisions();
    }

    fn share_poll_sync(&mut self) {
        let jobs = self.lefa.jobs().clone();
        let ctx = self.lefa.ctx().cloned();
        let Some((run, client)) = &mut self.lefa.share.sync else { return };
        let end = run.poll(client, &jobs);
        // Once LEFA says it cannot cancel, no later sync offers to.
        self.lefa.share.no_cancel |= run.cancel_unsupported;
        let Some(end) = end else {
            let wake = run.wake_after();
            let activity = run.activity();
            self.lefa.activity = Some(activity);
            if let (Some(ctx), Some(wake)) = (ctx, wake) {
                ctx.request_repaint_after(wake);
            }
            return;
        };
        let Some((run, _)) = self.lefa.share.sync.take() else { return };
        self.share_sync_ended(run, end);
    }

    fn share_sync_ended(&mut self, run: SyncRun, end: SyncEnd) {
        let project = run.plan.project_id.clone();
        let path = run.plan.path.clone();
        // LEFA answered about this upload, after looking for any lost one
        // first: those are settled.
        if !matches!(end, SyncEnd::Failed(_)) {
            self.lefa.share.lost_uploads.retain(|(p, _)| *p != project);
        }
        match end {
            SyncEnd::Ready { number, taken, .. } => {
                self.lefa.share.failed = None;
                self.lefa.activity = None;
                self.lefa.note_latest(&project, number);
                let (hash, at) = (taken.hash.clone(), taken.at);
                // A link from before accounts were recorded is claimed by
                // the first account LEFA lets sync it: the project is its.
                let me = self.share_me();
                self.share_update_link(&path, &project, |l| {
                    let synced = sync::after_sync(l, number, hash.clone(), at);
                    match &me {
                        Some((id, handle)) if synced.user_id.is_none() => synced.owned_by(id, handle),
                        _ => synced,
                    }
                });
                self.lefa.notice(tf("Synced as v{n} · only you can see it.", &[("n", &number)]));
                self.lefa.share.revisions.at = 0;
                if let Some(Then::Publish(mut plan)) = self.lefa.share.then.take() {
                    plan.revision = Some(number);
                    self.share_start_publish(plan);
                }
                if std::mem::take(&mut self.lefa.share.autosync_pending) {
                    self.lefa_after_save();
                }
            }
            SyncEnd::ConvertFailed { number, .. } => {
                self.lefa.note_latest(&project, number);
                self.share_update_link(&path, &project, |l| sync::after_failed_conversion(l, number));
                self.share_sync_failed(&run, &end);
                self.lefa.share.failed_conversion = run.uploaded();
                if !self.lefa.share.no_reconvert {
                    let words = run.failure_words(&end);
                    self.lefa.activity = Some(run.failed_activity_with(&words, true));
                }
            }
            SyncEnd::Cancelled { number } => {
                self.lefa.note_latest(&project, number);
                self.share_update_link(&path, &project, |l| sync::after_failed_conversion(l, number));
                self.lefa.activity = None;
                self.lefa.share.failed = None;
                self.lefa.share.failed_conversion = None;
                self.lefa.share.revisions.at = 0;
                if let Some(Then::Publish(_)) = self.lefa.share.then.take()
                    && let Some(Dialog::Publish { error, .. }) = &mut self.lefa.share.dialog
                {
                    *error = Some(t("The conversion was cancelled, so nothing was published.").to_owned());
                }
                self.lefa.notice(tf("Stopped converting v{n}. It stays on LEFA as cancelled; what others see did not change.", &[("n", &number)]));
            }
            // This LEFA cannot convert a revision again: upload it again, as
            // Retry always did.
            SyncEnd::Failed(ref e) if run.reconverting() && e.is_unsupported() => {
                self.lefa.share.no_reconvert = true;
                self.lefa.share.failed_conversion = None;
                self.lefa.activity = None;
                self.share_start_sync(run.plan.label.clone(), false, false);
            }
            SyncEnd::Conflict(latest) => {
                self.lefa.activity = None;
                self.lefa.note_latest(&project, latest.number);
                if let Some(words) = self.lefa.share.conflicted(*latest, run.plan.auto) {
                    self.lefa.notice(words);
                }
            }
            SyncEnd::Failed(ref e) => {
                self.lefa.note_error(e);
                self.share_sync_failed(&run, &end);
            }
        }
    }

    fn share_sync_failed(&mut self, run: &SyncRun, end: &SyncEnd) {
        if let Some(hash) = run.unsure() {
            let lost = (run.plan.project_id.clone(), hash.to_owned());
            if !self.lefa.share.lost_uploads.contains(&lost) {
                self.lefa.share.lost_uploads.push(lost);
            }
        }
        let words = run.failure_words(end);
        self.lefa.activity = Some(run.failed_activity(&words));
        self.lefa.share.failed = Some(run.plan.clone());
        self.lefa.share.failed_conversion = None;
        if let Some(Then::Publish(_)) = self.lefa.share.then.take()
            && let Some(Dialog::Publish { error, .. }) = &mut self.lefa.share.dialog
        {
            *error = Some(words.clone());
        }
        if self.settings.lefa.notify_sync_failure {
            self.lefa.notice(words);
        }
    }

    // -- Link (LF-06) --------------------------------------------------------

    /// `LefaAction::Link`: link the open document to a project, a new one
    /// or `project` when one was picked already (Home's Attach local model).
    pub(crate) fn lefa_link(&mut self, project: Option<Project>) {
        if !self.lefa_require_connection() {
            return;
        }
        if self.lefa.projects().is_none() || self.lefa.projects_stale(60) {
            self.lefa.refresh_projects();
        }
        let draft = LinkDraft {
            mode: if project.is_some() { LinkMode::Existing } else { LinkMode::New },
            title: self.share_name(),
            picked: project.map(|p| p.id),
        };
        self.lefa.share.dialog = Some(Dialog::Link { draft, replacing: false, busy: false, error: None });
    }

    /// The account's projects that can take this model, and who is left
    /// out: those linked to another file here.
    fn share_link_choices(&self) -> (Vec<LinkChoice>, String) {
        let server = self.lefa.server_url().to_owned();
        let all = self.lefa.projects().unwrap_or_default();
        let here = self.document.as_ref().map(|p| p.display().to_string());
        let mut elsewhere = Vec::new();
        let mut choices = Vec::new();
        let at = now();
        for p in all {
            let entry = self.lefa.index.find(&server, &p.id);
            if let Some(entry) = entry
                && Some(&entry.path) != here.as_ref()
                && Path::new(&entry.path).exists()
            {
                elsewhere.push(p.title.clone());
                continue;
            }
            let meta = if p.has_model {
                let mut bits = vec![if entry.is_some() { t("On this Mac").to_owned() } else { t("Online only").to_owned() }];
                if p.status == ProjectStatus::Published
                    && let Some(c) = p.current_revision
                {
                    bits.push(tf("v{n} public", &[("n", &c)]));
                }
                if let Some(l) = &p.latest_revision
                    && Some(l.number) != p.current_revision.filter(|_| p.status == ProjectStatus::Published)
                {
                    bits.push(tf("v{n} private", &[("n", &l.number)]));
                }
                let updated = super::remote::updated(p, at);
                if !updated.is_empty() {
                    bits.push(updated);
                }
                bits.join(" · ")
            } else {
                let mut bits = vec![t("Photo project").to_owned()];
                if p.photo_count > 0 {
                    bits.push(plural(p.photo_count as usize, "{n} photo", "{n} photos"));
                }
                bits.join(" · ")
            };
            choices.push(LinkChoice { id: p.id.clone(), title: p.title.clone(), meta, photo: !p.has_model });
        }
        let total = all.len();
        let mut count = if total == 0 {
            String::new()
        } else {
            tf("Projects you can link · {n} of {total}", &[("n", &choices.len()), ("total", &total)])
        };
        match elsewhere.as_slice() {
            [] => {}
            [one] => count.push_str(&tf(" · {title} is already linked to another file", &[("title", one)])),
            many => count.push_str(&tf(" · {n} are linked to other files", &[("n", &many.len())])),
        }
        (choices, count)
    }

    fn share_link_window(&mut self, ctx: &egui::Context) {
        let Some(Dialog::Link { draft, replacing, busy, error }) = &mut self.lefa.share.dialog else { return };
        let (mut draft, replacing, busy, error) = (std::mem::take(draft), *replacing, *busy, error.clone());
        let name = self.share_name();
        if replacing {
            let project = self.lefa.projects().and_then(|all| all.iter().find(|p| Some(&p.id) == draft.picked.as_ref()).cloned());
            let (title, meta) = match &project {
                Some(p) => {
                    let mut bits = Vec::new();
                    if let Some(l) = &p.latest_revision {
                        bits.push(tf("v{n}", &[("n", &l.number)]));
                    }
                    let updated = super::remote::updated(p, now());
                    if !updated.is_empty() {
                        bits.push(updated);
                    }
                    (p.title.clone(), bits.join(" · "))
                }
                None => (String::new(), String::new()),
            };
            let answer = view::replace_dialog(ctx, &view::ReplaceView { name: &name, project: &title, meta: &meta, busy });
            if let Some(Dialog::Link { draft: kept, replacing: r, .. }) = &mut self.lefa.share.dialog {
                *kept = draft;
                match answer {
                    Some(ReplaceAction::Back) => *r = false,
                    Some(ReplaceAction::Replace) => {
                        if let Some(project) = project {
                            self.share_link_to(project);
                        }
                    }
                    None => {}
                }
            }
            return;
        }
        let (choices, count) = self.share_link_choices();
        let summary = tf("{parts} · {steps} · on this Mac", &[
            ("parts", &plural(self.workspace.model().len(), "{n} part", "{n} parts")),
            ("steps", &plural(self.workspace.model().steps().len(), "{n} step", "{n} steps")),
        ]);
        let shown = view::LinkView {
            name: &name,
            summary: &summary,
            choices: &choices,
            listing: self.lefa.remote.listing(),
            count: &count,
            unsaved: self.document.is_none(),
            busy,
            error: error.as_deref(),
        };
        let answer = view::link_dialog(ctx, &shown, &mut draft);
        if let Some(Dialog::Link { draft: kept, .. }) = &mut self.lefa.share.dialog {
            *kept = draft.clone();
        }
        match answer {
            Some(LinkAction::Cancel) => {
                if let Some(job) = &self.lefa.share.creating {
                    job.cancel();
                    // The request may be at LEFA already, and its answer is
                    // now thrown away: as good as lost.
                    if let Some((_, lost)) = &mut self.lefa.share.create_attempt {
                        *lost = true;
                    }
                }
                self.lefa.share.creating = None;
                self.lefa.share.dialog = None;
            }
            Some(LinkAction::Confirm) => self.share_link_confirm(draft),
            None => {}
        }
    }

    fn share_link_error(&mut self, text: String) {
        if let Some(Dialog::Link { error, busy, .. }) = &mut self.lefa.share.dialog {
            *error = Some(text);
            *busy = false;
        } else {
            self.status = text;
        }
    }

    fn share_link_confirm(&mut self, draft: LinkDraft) {
        // The link lives in the file, so there must be one.
        if self.document.is_none() {
            self.share_save();
            if self.document.is_none() {
                self.share_link_error(t("Not linked: the model needs a file first.").to_owned());
                return;
            }
        }
        match draft.mode {
            LinkMode::New => {
                let Some(client) = self.lefa.client() else {
                    self.lefa.open_connect();
                    return;
                };
                let title = draft.title.trim().to_owned();
                // The same title again after a try whose answer was lost:
                // look for what that try made before making another.
                let lost = match self.lefa.share.create_attempt.take() {
                    Some((attempt, true)) if attempt.title == title => Some(attempt),
                    _ => None,
                };
                let attempt = lost.clone().unwrap_or_else(|| CreateAttempt {
                    title: title.clone(),
                    at: now(),
                    known: self.lefa.projects().map(|all| all.iter().map(|p| p.id.clone()).collect()).unwrap_or_default(),
                });
                self.lefa.share.create_attempt = Some((attempt, false));
                self.lefa.share.creating = Some(self.lefa.jobs().run(move |_| sync::create_project(&client, &title, lost.as_ref())));
                if let Some(Dialog::Link { busy, error, .. }) = &mut self.lefa.share.dialog {
                    *busy = true;
                    *error = None;
                }
            }
            LinkMode::Existing => {
                let Some(project) = self.lefa.projects().and_then(|all| all.iter().find(|p| Some(&p.id) == draft.picked.as_ref()).cloned()) else {
                    self.share_link_error(t("That project is no longer on LEFA. Pick another.").to_owned());
                    return;
                };
                let server = self.lefa.server_url().to_owned();
                let here = self.document.as_ref().map(|p| p.display().to_string());
                let ours = self.lefa.index.find(&server, &project.id).is_some_and(|e| Some(&e.path) == here.as_ref());
                if project.has_model && project.latest_revision.is_some() && !ours {
                    if let Some(Dialog::Link { replacing, .. }) = &mut self.lefa.share.dialog {
                        *replacing = true;
                    }
                    return;
                }
                self.share_link_to(project);
            }
        }
    }

    fn share_poll_create(&mut self) {
        let Some(job) = &mut self.lefa.share.creating else { return };
        let Some(result) = job.poll() else { return };
        self.lefa.share.creating = None;
        let attempt = self.lefa.share.create_attempt.take();
        match result {
            Ok(Created::Made(project) | Created::Found(project)) => self.share_link_to(*project),
            Ok(Created::Unsure) => {
                // Not for certain ours: the builder looks, and Link project
                // again makes a new one.
                self.lefa.refresh_projects();
                let title = attempt.map(|(a, _)| a.title).unwrap_or_default();
                self.share_link_error(tf(
                    "LEFA may have made {title} before the connection dropped. Look for it under Link an existing project, or press Link project again to make another.",
                    &[("title", &title)],
                ));
            }
            Err(e) => {
                self.lefa.note_error(&e);
                if e.outcome_unknown() {
                    self.lefa.share.create_attempt = attempt.map(|(a, _)| (a, true));
                    self.share_link_error(tf(
                        "LEFA did not answer, so it may have made the project — {e}. Link project again looks on LEFA first and does not make it twice.",
                        &[("e", &crate::app::reasons::lefa(&e))],
                    ));
                } else {
                    self.share_link_error(tf("LEFA could not make the project — {e}", &[("e", &crate::app::reasons::lefa(&e))]));
                }
            }
        }
    }

    /// Link the document to `project`, write the link into its file, and
    /// send the first sync. The model follows the project's newest revision,
    /// so the sync goes up on top of it.
    fn share_link_to(&mut self, project: Project) {
        let mut link = LefaLink::new(self.lefa.server_url(), &project.id);
        if let Some((id, handle)) = self.share_me() {
            link = link.owned_by(id, handle);
        }
        link.base_revision = project.latest_revision.as_ref().map(|r| r.number);
        if let Some(n) = link.base_revision {
            self.lefa.note_latest(&project.id, n);
        }
        self.lefa_link = Some(link);
        if self.is_dirty() || self.document.is_none() {
            self.share_save();
        } else {
            self.share_write_link();
        }
        self.lefa_remember_link();
        self.lefa.share.dialog = None;
        self.lefa.share.revisions = Revisions::default();
        self.status = tf("Linked to {title} on LEFA. Nothing is public until you publish.", &[("title", &project.title)]);
        self.lefa.share.project = Some(project);
        self.share_start_sync(None, false, false);
    }

    // -- Sync (LF-07, 08, 08b) -----------------------------------------------

    /// `LefaAction::Sync`: upload the document as a private revision. Opens
    /// Sync changes; a conflict or a newer revision opens the conflict; after
    /// a failure (Retry) it goes again at once.
    pub(crate) fn lefa_sync(&mut self) {
        if !self.lefa_require_connection() {
            return;
        }
        let Some(link) = self.lefa_link.clone() else {
            self.lefa.request(LefaAction::Link { project: None });
            return;
        };
        if super::tokens_differ(&link.server, self.lefa.server_url()) {
            self.status = tf("This model is linked to a project on {server}. Connect to that LEFA to sync it.", &[("server", &link.server)]);
            return;
        }
        if self.share_refuse_other_account() {
            return;
        }
        if let Some(failed) = self.lefa.share.failed.take()
            && self.lefa.activity.as_ref().is_some_and(|a| a.error.is_some())
            && self.lefa.share.sync.is_none()
        {
            self.lefa.activity = None;
            self.share_start_sync(failed.label, failed.force, false);
            return;
        }
        let state = self.lefa_link_state();
        if matches!(state, LinkState::Conflict | LinkState::UpdateAvailable) {
            let latest = self.lefa.latest_for(&link.project_id).unwrap_or(0);
            self.share_open_conflict(latest, None, state == LinkState::UpdateAvailable);
            return;
        }
        let changes = self.share_changes(state);
        self.lefa.share.dialog = Some(Dialog::Sync { note: String::new(), changes });
    }

    /// `LefaAction::CancelConversion`: ask LEFA to stop converting the
    /// revision the running sync uploaded.
    pub(crate) fn lefa_cancel_conversion(&mut self) {
        let jobs = self.lefa.jobs().clone();
        if let Some((run, client)) = &mut self.lefa.share.sync {
            run.cancel_conversion(client, &jobs);
            self.lefa.activity = Some(run.activity());
        }
    }

    /// `LefaAction::RetryConversion`: convert the failed revision again on
    /// LEFA, from the upload it has. Without that upload, or on a LEFA that
    /// cannot, this is Retry as it always was: upload again.
    pub(crate) fn lefa_retry_conversion(&mut self) {
        if !self.lefa_require_connection() {
            return;
        }
        let (Some(plan), Some((revision, taken))) = (self.lefa.share.failed.clone(), self.lefa.share.failed_conversion.clone()) else {
            self.lefa_sync();
            return;
        };
        if self.lefa.share.no_reconvert || self.lefa.share.sync.is_some() {
            self.lefa_sync();
            return;
        }
        let Some(client) = self.lefa.client() else {
            self.lefa.open_connect();
            return;
        };
        let mut run = SyncRun::reconvert(plan, revision, taken, &client, self.lefa.jobs());
        run.cancel_unsupported = self.lefa.share.no_cancel;
        self.lefa.activity = Some(run.activity());
        self.lefa.share.failed = None;
        self.lefa.share.failed_conversion = None;
        self.lefa.share.sync = Some((run, client));
    }

    /// What changed since the revision last synced, worked out once when
    /// Sync changes opens: the save the last sync read (the newest local
    /// revision at or before `last_synced_at`) rebuilt from the build log,
    /// against the model as it stands. Without that copy, the part counts.
    fn share_changes(&self, state: LinkState) -> ChangesShown {
        let Some(link) = &self.lefa_link else { return ChangesShown::First { parts: self.workspace.model().len() } };
        let now_parts = self.workspace.model().len();
        let (Some(since), Some(_)) = (link.base_revision, link.last_synced_hash.as_ref()) else {
            return ChangesShown::First { parts: now_parts };
        };
        if !state.has_local_changes() {
            return ChangesShown::Nothing;
        }
        let record = link.last_synced_at.and_then(|at| sync::synced_record(&self.build_log, at));
        if let Some(record) = record
            && let Ok(then) = self.rebuild_revision(record)
        {
            let designation = |p: litor_model::PartId| self.catalog.designation(p).to_string();
            let mut changes = sync::changes(&then, self.workspace.model(), &designation);
            let unsaved_poses = self.is_dirty() && self.last_side_digest.as_ref().is_some_and(|d| d.1 != self.side_digest().1);
            changes.poses = sync::poses_changed_after(&self.build_log, record) || unsaved_poses;
            return ChangesShown::Counted { since, changes };
        }
        let then = self.share_revision_parts(since);
        ChangesShown::PartsOnly { since, then, now: now_parts }
    }

    /// LEFA's part count for revision `n`, as last heard.
    fn share_revision_parts(&self, n: u32) -> Option<usize> {
        let from_list = self.lefa.share.revisions.rows.as_ref().and_then(|rows| rows.iter().find(|r| r.number == n)).and_then(|r| r.part_count);
        let from_project = self.share_project().and_then(|p| p.latest_revision).filter(|r| r.number == n).and_then(|r| r.part_count);
        from_list.or(from_project).map(|n| n as usize)
    }

    /// When revision `n` reached LEFA, as last heard.
    fn share_revision_when(&self, n: u32) -> Option<u64> {
        let rows = self.lefa.share.revisions.rows.as_ref();
        let at = rows.and_then(|rows| rows.iter().find(|r| r.number == n)).map(|r| r.created_at.clone());
        let at = at.or_else(|| self.share_project().and_then(|p| p.latest_revision).filter(|r| r.number == n).map(|r| r.created_at));
        at.and_then(|a| super::remote::iso_seconds(&a))
    }

    fn share_sync_window(&mut self, ctx: &egui::Context) {
        let Some(Dialog::Sync { note, changes }) = &mut self.lefa.share.dialog else { return };
        let (mut note, changes) = (std::mem::take(note), *changes);
        let Some(link) = self.lefa_link.clone() else {
            self.lefa.share.dialog = None;
            return;
        };
        let name = self.share_name();
        let parts_now = plural(self.workspace.model().len(), "{n} part", "{n} parts");
        let here_title = self.share_here(true);
        let here_meta = if self.is_dirty() {
            tf("not saved yet, saved first · {parts}", &[("parts", &parts_now)])
        } else {
            tf("saved · {parts}", &[("parts", &parts_now)])
        };
        let (there_title, there_meta) = match link.base_revision {
            Some(n) => {
                let mut bits = Vec::new();
                if let Some(at) = link.last_synced_at.or_else(|| self.share_revision_when(n)) {
                    bits.push(crate::ui::home::ago(now(), at));
                }
                if let Some(parts) = self.share_revision_parts(n) {
                    bits.push(plural(parts, "{n} part", "{n} parts"));
                }
                (format!("v{n}"), bits.join(" · "))
            }
            None => (t("Nothing yet").to_owned(), t("not synced before").to_owned()),
        };
        let next = self.lefa.latest_for(&link.project_id).max(link.base_revision).unwrap_or(0) + 1;
        let public = match self.share_public() {
            Some(p) => tf("The public version (v{n}) won't change.", &[("n", &p)]),
            None => t("Nothing is public; only you can see the project.").to_owned(),
        };
        let footer = tf("Uploads as v{n} · only you can see it", &[("n", &next)]);
        let shown = view::SyncView {
            name: &name,
            here: Side { icon: lucide::LAPTOP, caption: t("On this Mac"), title: &here_title, meta: &here_meta },
            there: Side { icon: lucide::CLOUD, caption: t("On LEFA"), title: &there_title, meta: &there_meta },
            changes,
            public: &public,
            footer: &footer,
            running: self.lefa.share.sync.is_some(),
        };
        let answer = view::sync_dialog(ctx, &shown, &mut note);
        if let Some(Dialog::Sync { note: kept, .. }) = &mut self.lefa.share.dialog {
            *kept = note.clone();
        }
        match answer {
            Some(SyncAction::Cancel) => self.lefa.share.dialog = None,
            Some(SyncAction::Sync) => {
                self.lefa.share.dialog = None;
                let label = Some(note.trim().to_owned()).filter(|n| !n.is_empty());
                self.share_start_sync(label, false, false);
            }
            None => {}
        }
    }

    /// Save if need be, then upload. False when nothing was started.
    pub(crate) fn share_start_sync(&mut self, label: Option<String>, force: bool, auto: bool) -> bool {
        let Some(client) = self.lefa.client() else {
            if !auto {
                self.lefa.open_connect();
            }
            return false;
        };
        if self.lefa.share.sync.is_some() {
            if auto {
                self.lefa.share.autosync_pending = true;
            } else {
                self.status = t("A sync is already on its way.").into();
            }
            return false;
        }
        if self.document.is_none() || self.is_dirty() {
            if auto && self.document.is_none() {
                return false;
            }
            if let Some(label) = &label {
                self.revision_note = label.clone();
            }
            self.share_save();
            if self.document.is_none() || self.is_dirty() {
                self.status = t("Not synced: the model is not saved.").into();
                return false;
            }
        }
        let (Some(link), Some(path)) = (self.lefa_link.clone(), self.document.clone()) else { return false };
        let plan = SyncPlan {
            project_id: link.project_id.clone(),
            path,
            name: self.share_name(),
            label,
            base: link.base_revision,
            force,
            local: (self.doc_revision_saved > 0).then_some(self.doc_revision_saved),
            expect: Some(self.lefa.latest_for(&link.project_id).max(link.base_revision).unwrap_or(0) + 1),
            auto,
            unsure: self.lefa.share.lost_uploads.iter().filter(|(p, _)| *p == link.project_id).map(|(_, h)| h.clone()).collect(),
        };
        let mut run = SyncRun::start(plan, &client, self.lefa.jobs());
        run.cancel_unsupported = self.lefa.share.no_cancel;
        self.lefa.activity = Some(run.activity());
        self.lefa.share.failed = None;
        self.lefa.share.sync = Some((run, client));
        true
    }

    /// **The save hook** (`lefa_saved`, after every successful save): sync
    /// after save, when it is on.
    pub(crate) fn lefa_after_save(&mut self) {
        let link = self.lefa_link.as_ref();
        let latest = link.and_then(|l| self.lefa.latest_for(&l.project_id));
        let saved = self.lefa.saved_hash().map(str::to_owned);
        let wanted = autosync(
            self.settings.lefa.sync_after_save,
            link,
            self.lefa.is_connected(),
            self.lefa.share.own_save,
            saved.as_deref(),
            latest,
            self.lefa.share.sync.is_some(),
        );
        match wanted {
            AutoSync::No => {}
            AutoSync::Later => self.lefa.share.autosync_pending = true,
            AutoSync::Now => {
                self.share_start_sync(Some(t("Autosync").to_owned()), false, true);
            }
        }
    }

    // -- the conflict (LF-14) ------------------------------------------------

    fn share_open_conflict(&mut self, latest: u32, info: Option<Revision>, update_only: bool) {
        if info.is_none() {
            self.share_refresh_revisions(true);
        }
        self.lefa.share.dialog = Some(Dialog::Conflict(Conflict {
            latest,
            info,
            choice: ConflictChoice::KeepBoth,
            update_only,
            busy: false,
            error: None,
            kept: None,
        }));
    }

    fn share_conflict_window(&mut self, ctx: &egui::Context) {
        let Some(Dialog::Conflict(conflict)) = &mut self.lefa.share.dialog else { return };
        // Fill in what LEFA says of the newer revision once the list is in.
        if conflict.info.is_none()
            && let Some(rows) = &self.lefa.share.revisions.rows
        {
            conflict.info = rows.iter().find(|r| r.number == conflict.latest).cloned();
        }
        let (latest, info, mut choice, update_only, busy, error, kept) = (
            conflict.latest,
            conflict.info.clone(),
            conflict.choice,
            conflict.update_only,
            conflict.busy,
            conflict.error.clone(),
            conflict.kept.clone(),
        );
        let Some(link) = self.lefa_link.clone() else {
            self.lefa.share.dialog = None;
            return;
        };
        let name = self.share_name();
        let local = self.share_here(false);
        let modified = self
            .document
            .as_ref()
            .and_then(|p| std::fs::metadata(p).ok())
            .and_then(|m| m.modified().ok())
            .and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs());
        let mut here_bits = vec![plural(self.workspace.model().len(), "{n} part", "{n} parts")];
        if self.is_dirty() {
            here_bits.push(t("not saved yet").to_owned());
        } else if let Some(at) = modified {
            here_bits.push(tf("modified {when}", &[("when", &crate::ui::home::ago(now(), at))]));
        }
        let here_meta = here_bits.join(" · ");
        let mut there_bits = Vec::new();
        if let Some(info) = &info {
            if let Some(parts) = info.part_count {
                there_bits.push(plural(parts as usize, "{n} part", "{n} parts"));
            }
            if let Some(at) = super::remote::iso_seconds(&info.created_at) {
                there_bits.push(crate::ui::home::ago(now(), at));
            }
            if !info.label.trim().is_empty() {
                there_bits.push(info.label.trim().to_owned());
            }
        }
        let there_meta = there_bits.join(" · ");
        let there_title = format!("v{latest}");
        let kept_text = kept.as_ref().map(|p| crate::storage::tilde(&p.display().to_string()));
        let next = latest.max(link.base_revision.unwrap_or(0)) + 1;
        let shown = view::ConflictView {
            name: &name,
            here: Side { icon: lucide::LAPTOP, caption: t("On this Mac"), title: &local, meta: &here_meta },
            there: Side { icon: lucide::CLOUD, caption: t("On LEFA"), title: &there_title, meta: &there_meta },
            base: link.base_revision,
            latest,
            local: &local,
            next,
            public: self.share_public(),
            update_only,
            busy,
            error: error.as_deref(),
            kept: kept_text.as_deref(),
        };
        let answer = view::conflict_dialog(ctx, &shown, &mut choice);
        if let Some(Dialog::Conflict(c)) = &mut self.lefa.share.dialog {
            c.choice = choice;
        }
        match answer {
            Some(ConflictAction::Later) => {
                if busy && let Some(job) = &self.lefa.share.resolving {
                    job.cancel();
                }
                self.lefa.share.resolving = None;
                self.lefa.share.dialog = None;
            }
            Some(ConflictAction::Compare) => self.lefa_open_web(&format!("/studio/projects/{}/versions", link.project_id)),
            Some(ConflictAction::OpenCopy) => {
                self.lefa.share.dialog = None;
                if let Some(path) = kept {
                    self.guard(Pending::Open(path));
                }
            }
            Some(ConflictAction::Go) => self.share_resolve(choice, latest, link),
            None => {}
        }
    }

    fn share_conflict_error(&mut self, text: String) {
        if let Some(Dialog::Conflict(c)) = &mut self.lefa.share.dialog {
            c.error = Some(text);
            c.busy = false;
        } else {
            self.status = text;
        }
    }

    fn share_resolve(&mut self, choice: ConflictChoice, latest: u32, link: LefaLink) {
        if choice == ConflictChoice::UploadLocal {
            self.lefa.share.dialog = None;
            self.share_start_sync(None, true, false);
            return;
        }
        let Some(client) = self.lefa.client() else {
            self.lefa.open_connect();
            return;
        };
        let Some(doc) = self.document.clone() else {
            self.share_conflict_error(t("Save the model to a file first.").to_owned());
            return;
        };
        let job = match choice {
            ConflictChoice::KeepBoth => self.lefa.jobs().run(move |_| sync::keep_both(&client, &link.project_id, latest, &doc).map(Resolved::Kept)),
            ConflictChoice::UseLefa => {
                let current = self.document_json();
                let at = now();
                self.lefa.jobs().run(move |_| sync::take_lefa(&client, &link, latest, &doc, &current, at).map(Resolved::Took))
            }
            ConflictChoice::UploadLocal => unreachable!("handled above"),
        };
        self.lefa.share.resolving = Some(job);
        if let Some(Dialog::Conflict(c)) = &mut self.lefa.share.dialog {
            c.busy = true;
            c.error = None;
        }
    }

    fn share_poll_resolve(&mut self) {
        let Some(job) = &mut self.lefa.share.resolving else { return };
        let Some(result) = job.poll() else { return };
        self.lefa.share.resolving = None;
        match result {
            Ok(Resolved::Kept(path)) => {
                let file = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                self.status = tf("Saved LEFA's copy as {file}. This model is unchanged.", &[("file", &file)]);
                if let Some(Dialog::Conflict(c)) = &mut self.lefa.share.dialog {
                    c.busy = false;
                    c.kept = Some(path);
                }
            }
            Ok(Resolved::Took(taken)) => {
                let Some(doc) = self.document.clone() else { return };
                let number = taken.link.base_revision.unwrap_or(0);
                self.lefa.share.dialog = None;
                let _ = self.load_json(&taken.text, Some(doc));
                self.lefa_link = Some(taken.link);
                self.lefa.note_latest(&self.lefa_link.as_ref().map(|l| l.project_id.clone()).unwrap_or_default(), number);
                self.lefa_remember_link();
                let backup = taken.backup.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                self.status = tf("This model is now v{n} from LEFA. What was here is kept as {backup}.", &[("n", &number), ("backup", &backup)]);
            }
            Err(e) => {
                self.lefa.note_error(&e);
                self.share_conflict_error(tf("That did not work — {e}", &[("e", &crate::app::reasons::lefa(&e))]));
            }
        }
    }

    // -- Publish (LF-09, LF-10) ----------------------------------------------

    /// `LefaAction::Publish`: make a revision the one others see.
    pub(crate) fn lefa_publish(&mut self) {
        self.share_open_publish(None);
    }

    fn share_open_publish(&mut self, preset: Option<u32>) {
        if !self.lefa_require_connection() {
            return;
        }
        let Some(link) = self.lefa_link.clone() else {
            self.lefa.request(LefaAction::Link { project: None });
            return;
        };
        if self.share_refuse_other_account() {
            return;
        }
        self.share_refresh_revisions(false);
        let state = self.lefa_link_state();
        let pick = match (preset, link.base_revision) {
            (Some(n), _) => Pick::Revision(n),
            (None, Some(n)) if link.last_synced_hash.is_some() => Pick::Revision(n),
            _ if state == LinkState::LocalChanges => Pick::SyncFirst,
            (None, Some(n)) => Pick::Revision(n),
            (None, None) => Pick::SyncFirst,
        };
        let title = self.share_project().map_or_else(|| self.share_name(), |p| p.title);
        let draft = PublishDraft { pick, title, note: String::new(), visibility: Visibility::Public, photos: false, manual: false };
        self.lefa.share.dialog = Some(Dialog::Publish { draft, preset, error: None });
        // Pins may have changed since the dialog was last up: ask again.
        let unsupported = self.lefa.share.impact.unsupported;
        self.lefa.share.impact = Impact { unsupported, ..Impact::default() };
    }

    fn share_publish_window(&mut self, ctx: &egui::Context) {
        let Some(Dialog::Publish { draft, preset, error }) = &mut self.lefa.share.dialog else { return };
        let (mut draft, preset, error) = (draft.clone(), *preset, error.clone());
        let Some(link) = self.lefa_link.clone() else {
            self.lefa.share.dialog = None;
            return;
        };
        let name = self.share_name();
        let state = self.lefa_link_state();
        let synced = link.base_revision.filter(|_| link.last_synced_hash.is_some());
        let shown_n = match draft.pick {
            Pick::Revision(n) => Some(n),
            Pick::SyncFirst => synced,
        };
        let header = match shown_n {
            Some(n) => {
                let mut bits = vec![format!("v{n}")];
                if let Some(parts) = self.share_revision_parts(n) {
                    bits.push(plural(parts, "{n} part", "{n} parts"));
                }
                bits.join(" · ")
            }
            None => t("not on LEFA yet").to_owned(),
        };
        let header_meta = match shown_n.and_then(|n| self.share_revision_when(n)).or(link.last_synced_at) {
            Some(at) => tf("Synced · private · {when}", &[("when", &crate::ui::home::ago(now(), at))]),
            None => t("Only on this Mac").to_owned(),
        };
        let offer_n = preset.or(synced).or(link.base_revision);
        let offer_line = offer_n
            .and_then(|n| self.lefa.share.revisions.rows.as_ref().and_then(|rows| rows.iter().find(|r| r.number == n)))
            .map(|r| {
                let mut bits = Vec::new();
                if !r.label.trim().is_empty() {
                    bits.push(r.label.trim().to_owned());
                }
                if let Some(at) = super::remote::iso_seconds(&r.created_at) {
                    bits.push(crate::ui::home::ago(now(), at));
                }
                bits.join(" · ")
            })
            .unwrap_or_default();
        let offer_what = if preset.is_some() { t("chosen in History") } else { t("latest synced") };
        let next = self.lefa.latest_for(&link.project_id).max(link.base_revision).unwrap_or(0) + 1;
        let here = self.share_here(true);
        let sync_first_label = if here == t("This Mac") {
            t("Sync this Mac's changes first").to_owned()
        } else {
            tf("Sync {here} first", &[("here", &here)])
        };
        let sync_first_line = tf("{here} has changes that are only on this Mac. Syncs it as v{n}, then publishes v{n}.", &[("here", &here), ("n", &next)]);
        let offer_sync = state == LinkState::LocalChanges || link.base_revision.is_none();
        let manual = (!self.manuals.is_empty()).then(|| plural(self.manuals.len(), "{n} document", "{n} documents"));
        self.share_poll_impact(&link.project_id, draft.pick);
        let pins = match &self.lefa.share.impact {
            i if i.unsupported => None,
            Impact { job: Some(_), .. } => Some(PinsShown { busy: true, ..PinsShown::default() }),
            Impact { result: Some(impact), .. } => pins_shown(impact),
            _ => None,
        };
        let publishing = self.lefa.share.publish.as_ref();
        let shown = view::PublishView {
            name: &name,
            header: &header,
            header_meta: &header_meta,
            public: self.share_public(),
            offer: offer_n.map(|n| (n, offer_what, offer_line.as_str())),
            sync_first: offer_sync.then_some((sync_first_label.as_str(), sync_first_line.as_str())),
            shots: self.shots.len(),
            manual: manual.as_deref(),
            busy: publishing.is_some() || self.lefa.share.then.is_some(),
            converting: publishing.is_some_and(|(p, _)| p.converting),
            error: error.as_deref(),
            pins: pins.as_ref(),
        };
        let answer = view::publish_dialog(ctx, &shown, &mut draft);
        if let Some(Dialog::Publish { draft: kept, .. }) = &mut self.lefa.share.dialog {
            *kept = draft.clone();
        }
        match answer {
            Some(PublishAction::Cancel) => {
                if let Some((run, _)) = &mut self.lefa.share.publish {
                    run.cancel();
                }
                self.lefa.share.publish = None;
                // A sync already going carries on as a sync; it just does
                // not publish.
                self.lefa.share.then = None;
                self.lefa.share.dialog = None;
            }
            Some(PublishAction::Studio) => self.lefa_open_web(&format!("/studio/projects/{}", link.project_id)),
            Some(PublishAction::Publish) => {
                let original = self.share_project().map(|p| p.title);
                let title = draft.title.trim().to_owned();
                let plan = PublishPlan {
                    project_id: link.project_id.clone(),
                    revision: match draft.pick {
                        Pick::Revision(n) => Some(n),
                        Pick::SyncFirst => None,
                    },
                    visibility: match draft.visibility {
                        Visibility::Public => litor_lefa::Visibility::Public,
                        Visibility::Private => litor_lefa::Visibility::Private,
                    },
                    note: Some(draft.note.trim().to_owned()).filter(|n| !n.is_empty()),
                    title: (Some(&title) != original.as_ref() && !title.is_empty()).then_some(title),
                    photos: draft.photos,
                    manual: draft.manual,
                };
                if let Some(Dialog::Publish { error, .. }) = &mut self.lefa.share.dialog {
                    *error = None;
                }
                if plan.revision.is_some() {
                    self.share_start_publish(plan);
                } else {
                    let label = plan.note.clone();
                    self.lefa.share.then = Some(Then::Publish(plan));
                    if !self.share_start_sync(label, false, false) && self.lefa.share.sync.is_none() {
                        self.lefa.share.then = None;
                    }
                }
            }
            None => {}
        }
    }

    /// Ask LEFA what publishing the pick does to the feedback pins, once per
    /// pick, and take the answer when it comes. A LEFA without the route is
    /// left alone after the first try: the dialog then shows no summary.
    fn share_poll_impact(&mut self, project: &str, pick: Pick) {
        if self.lefa.share.impact.unsupported {
            return;
        }
        let want = (project.to_owned(), match pick {
            Pick::Revision(n) => Some(n),
            Pick::SyncFirst => None,
        });
        if self.lefa.share.impact.key.as_ref() != Some(&want) {
            let Some(client) = self.lefa.client() else { return };
            let jobs = self.lefa.jobs().clone();
            let id = project.to_owned();
            let job = match want.1 {
                Some(n) => jobs.run(move |_| client.pin_impact(&id, n)),
                None => {
                    // What the sync first will upload: the model as it stands.
                    let parts = litor_lefa::local_parts(self.workspace.model(), |p| self.catalog.designation(p).to_owned());
                    jobs.run(move |_| client.pin_impact_local(&id, &parts))
                }
            };
            self.lefa.share.impact = Impact { key: Some(want), job: Some(job), result: None, unsupported: false };
        }
        let impact = &mut self.lefa.share.impact;
        if let Some(job) = &mut impact.job
            && let Some(result) = job.poll()
        {
            impact.job = None;
            match result {
                Ok(answer) => impact.result = Some(answer),
                Err(e) if e.is_unsupported() => impact.unsupported = true,
                Err(e) => self.lefa.note_error(&e),
            }
        }
        if self.lefa.share.impact.job.is_some()
            && let Some(ctx) = self.lefa.ctx()
        {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
    }

    fn share_start_publish(&mut self, plan: PublishPlan) {
        let Some(client) = self.lefa.client() else {
            self.lefa.open_connect();
            return;
        };
        let run = PublishRun::start(plan, &client, self.lefa.jobs());
        self.lefa.share.publish = Some((run, client));
    }

    fn share_poll_publish(&mut self) {
        let jobs = self.lefa.jobs().clone();
        let ctx = self.lefa.ctx().cloned();
        let Some((run, client)) = &mut self.lefa.share.publish else { return };
        let Some(end) = run.poll(client, &jobs) else {
            if let (Some(ctx), Some(wake)) = (ctx, run.wake_after()) {
                ctx.request_repaint_after(wake);
            }
            return;
        };
        let Some((run, _)) = self.lefa.share.publish.take() else { return };
        let plan = run.plan;
        match end {
            PublishEnd::Done(project) => {
                let version = plan.revision.unwrap_or(0);
                let previous = self.share_public();
                let public = plan.visibility == litor_lefa::Visibility::Public;
                if self.lefa_link.as_ref().is_some_and(|l| l.project_id == plan.project_id) {
                    if let Some(link) = &mut self.lefa_link {
                        link.published_revision = Some(version);
                    }
                    self.share_write_link();
                }
                if let Some(all) = &mut self.lefa.remote.projects
                    && let Some(slot) = all.iter_mut().find(|p| p.id == project.id)
                {
                    *slot = (*project).clone();
                }
                self.lefa.share.project = Some(*project);
                self.lefa.share.revisions.at = 0;
                let mut bits = vec![if public { t("Public").to_owned() } else { t("Private").to_owned() }];
                if let Some(parts) = self.share_revision_parts(version) {
                    bits.push(plural(parts, "{n} part", "{n} parts"));
                }
                bits.push(t("just now").to_owned());
                self.lefa.share.dialog = Some(Dialog::Published { version, public, previous, meta: bits.join(" · ") });
                if plan.photos {
                    self.lefa.request(LefaAction::ExportPhotos);
                }
                if plan.manual {
                    self.lefa.request(LefaAction::ExportManual);
                }
            }
            PublishEnd::Failed(e) => {
                self.lefa.note_error(&e);
                let words = tf("Not published — {e}", &[("e", &crate::app::reasons::lefa(&e))]);
                if let Some(Dialog::Publish { error, .. }) = &mut self.lefa.share.dialog {
                    *error = Some(words);
                } else {
                    self.lefa.notice(words);
                }
            }
        }
    }

    fn share_published_window(&mut self, ctx: &egui::Context) {
        let Some(Dialog::Published { version, public, previous, meta }) = &self.lefa.share.dialog else { return };
        let (version, public, previous, meta) = (*version, *public, *previous, meta.clone());
        let name = self.share_project().map_or_else(|| self.share_name(), |p| p.title);
        let shown = view::PublishedView { name: &name, version, public, meta: &meta, previous };
        match view::published_dialog(ctx, &shown) {
            Some(PublishedAction::Close) => self.lefa.share.dialog = None,
            Some(PublishedAction::View) => self.lefa_view_on_lefa(),
            Some(PublishedAction::Copy) => self.lefa_copy_link(),
            None => {}
        }
    }

    // -- View on LEFA, Copy project link -------------------------------------

    /// `LefaAction::ViewOnLefa`: the linked project's page in the browser.
    pub(crate) fn lefa_view_on_lefa(&mut self) {
        match self.share_url() {
            Some(url) => self.lefa_open_web(&url),
            None => self.lefa.request(LefaAction::Link { project: None }),
        }
    }

    /// `LefaAction::CopyLink`: the linked project's address, copied.
    pub(crate) fn lefa_copy_link(&mut self) {
        let Some(url) = self.share_url() else {
            self.lefa.request(LefaAction::Link { project: None });
            return;
        };
        if let Some(ctx) = self.lefa.ctx() {
            ctx.copy_text(url);
        }
        self.lefa.notice(t("Link copied"));
    }

    // -- Project connection (LF-15) ------------------------------------------

    /// `LefaAction::ProjectSettings`: the link's own settings.
    pub(crate) fn lefa_project_settings(&mut self) {
        if self.lefa_link.is_none() {
            self.lefa.request(LefaAction::Link { project: None });
            return;
        }
        self.lefa.share.dialog = Some(Dialog::Connection { confirm: false });
    }

    fn share_connection_window(&mut self, ctx: &egui::Context) {
        let Some(Dialog::Connection { confirm }) = &self.lefa.share.dialog else { return };
        let confirm = *confirm;
        let Some(link) = self.lefa_link.clone() else {
            self.lefa.share.dialog = None;
            return;
        };
        let name = self.share_name();
        let project = self.share_project().map_or_else(|| name.clone(), |p| p.title);
        let owner = match (self.lefa_other_account(), self.lefa.me()) {
            (Some(handle), _) => super::other_account_words(&handle),
            (None, Some(me)) => tf("by @{handle} on LEFA", &[("handle", &me.user.handle)]),
            (None, None) => t("on LEFA").to_owned(),
        };
        let state = self.lefa_link_state();
        let synced_when = link.base_revision.map(|n| match link.last_synced_at {
            Some(at) => format!("v{n} · {}", crate::ui::home::ago(now(), at)),
            None => format!("v{n}"),
        });
        let latest = self.lefa.latest_for(&link.project_id).unwrap_or(0);
        let here = self.share_here(false);
        let synced_line = match (state, link.base_revision) {
            (LinkState::Synced, _) => t("This Mac matches it.").to_owned(),
            (LinkState::LocalChanges, Some(n)) => tf("{here} here has local changes since v{n}", &[("here", &here), ("n", &n)]),
            (LinkState::UpdateAvailable, _) => tf("LEFA has a newer revision, v{n}.", &[("n", &latest)]),
            (LinkState::Conflict, Some(n)) => tf("This Mac and LEFA both changed since v{n}.", &[("n", &n)]),
            _ => String::new(),
        };
        let shown = view::ConnectionView {
            name: &name,
            project: &project,
            owner: &owner,
            public: self.share_public(),
            synced: synced_when.as_deref().map(|w| (w, synced_line.as_str())),
            policy: link.sync_policy,
            everywhere: self.settings.lefa.sync_after_save,
            confirm_unlink: confirm,
        };
        match view::connection_dialog(ctx, &shown) {
            Some(ConnectionAction::Done) => self.lefa.share.dialog = None,
            Some(ConnectionAction::Open) => self.lefa_view_on_lefa(),
            Some(ConnectionAction::Policy(policy)) => {
                if let Some(link) = &mut self.lefa_link {
                    link.sync_policy = policy;
                }
                self.share_write_link();
            }
            Some(ConnectionAction::AskUnlink) => self.lefa.share.dialog = Some(Dialog::Connection { confirm: true }),
            Some(ConnectionAction::KeepLinked) => self.lefa.share.dialog = Some(Dialog::Connection { confirm: false }),
            Some(ConnectionAction::Unlink) => self.share_unlink(),
            None => {}
        }
    }

    /// Take the link out of the file. The model here and the project on
    /// LEFA both stay as they are.
    fn share_unlink(&mut self) {
        let Some(link) = self.lefa_link.take() else { return };
        if let Some(path) = self.document.clone() {
            if let Err(e) = sync::write_link(&path, None) {
                self.lefa_link = Some(link);
                self.status = tf("Could not take the LEFA link out of the file — {e}", &[("e", &e)]);
                return;
            }
            self.lefa.index.forget_path(&path);
        }
        if let Some((run, _)) = &self.lefa.share.sync
            && run.plan.project_id == link.project_id
        {
            // What is on its way still arrives; it just is not this file's
            // any more.
            self.lefa.share.then = None;
        }
        self.lefa.share.dialog = None;
        self.lefa.share.failed = None;
        if self.lefa.activity.as_ref().is_some_and(|a| a.error.is_some()) {
            self.lefa.activity = None;
        }
        self.lefa.share.revisions = Revisions::default();
        let title = self.share_project_title(&link.project_id);
        self.status = tf("Unlinked from {title}. The model here and the project on LEFA both stay.", &[("title", &title)]);
    }

    fn share_project_title(&self, id: &str) -> String {
        self.lefa
            .projects()
            .and_then(|all| all.iter().find(|p| p.id == id).map(|p| p.title.clone()))
            .unwrap_or_else(|| t("the project").to_owned())
    }

    // -- History (LF-13) -----------------------------------------------------

    /// Ask LEFA for the linked project's revisions, unless a fresh list is
    /// in hand (or `now`, whatever its age).
    fn share_refresh_revisions(&mut self, force: bool) {
        let Some(link) = &self.lefa_link else { return };
        if !self.lefa.is_connected() || self.lefa_other_account().is_some() {
            return;
        }
        let id = link.project_id.clone();
        let revisions = &self.lefa.share.revisions;
        if revisions.job.as_ref().is_some_and(|(p, _)| *p == id) {
            return;
        }
        let fresh = revisions.project == id && revisions.rows.is_some() && now().saturating_sub(revisions.at) < REVISIONS_STALE;
        if fresh && !force {
            return;
        }
        let Some(client) = self.lefa.client() else { return };
        let asked = id.clone();
        let job = self.lefa.jobs().run(move |_| client.revisions(&asked));
        self.lefa.share.revisions.job = Some((id, job));
    }

    fn share_poll_revisions(&mut self) {
        let Some((id, job)) = &mut self.lefa.share.revisions.job else { return };
        let Some(result) = job.poll() else { return };
        let id = id.clone();
        self.lefa.share.revisions.job = None;
        match result {
            Ok(rows) => {
                if let Some(n) = rows.iter().map(|r| r.number).max() {
                    self.lefa.note_latest(&id, n);
                }
                let revisions = &mut self.lefa.share.revisions;
                revisions.project = id;
                revisions.rows = Some(rows);
                revisions.at = now();
                revisions.error = None;
            }
            Err(e) => {
                self.lefa.note_error(&e);
                self.lefa.share.revisions.error = Some(tf("LEFA's revisions could not be listed — {e}", &[("e", &crate::app::reasons::lefa(&e))]));
            }
        }
    }

    /// **The History drawer's hook:** LEFA's half of it, when the document
    /// is linked. Asks LEFA for the list when it is stale.
    pub(crate) fn lefa_history(&mut self) -> Option<LefaHistory> {
        let link = self.lefa_link.clone()?;
        self.share_refresh_revisions(false);
        let published = self.share_project().is_some_and(|p| p.status == ProjectStatus::Published);
        let revisions = &self.lefa.share.revisions;
        let fresh = revisions.project == link.project_id;
        let rows_in = if fresh { revisions.rows.clone().unwrap_or_default() } else { Vec::new() };
        let mut rows = history_rows(&rows_in, published, now(), crate::app::import_flow::utc_offset());
        // The upload on its way, before LEFA lists it.
        if let Some((run, _)) = &self.lefa.share.sync
            && run.plan.project_id == link.project_id
        {
            let number = run.number().or(run.plan.expect).unwrap_or(0);
            if !rows.iter().any(|r| r.number == number) {
                rows.insert(0, RemoteRow {
                    number,
                    label: run.plan.label.clone().unwrap_or_default(),
                    badge: Badge::Uploading,
                    when: t("now").to_owned(),
                });
            }
        }
        rows.sort_by(|a, b| b.number.cmp(&a.number));
        // This Mac's revisions, against the last sync.
        let synced = link.last_synced_hash.as_ref().and(link.last_synced_at).and_then(|s| sync::synced_record(&self.build_log, s));
        let local: Vec<(u64, Badge)> = self
            .build_log
            .iter()
            .map(|r| {
                let badge = match synced {
                    Some(s) if r.revision == s => Badge::Synced,
                    Some(s) if r.revision < s => return (r.revision, None),
                    _ => Badge::LocalOnly,
                };
                (r.revision, Some(badge))
            })
            .filter_map(|(r, b)| b.map(|b| (r, b)))
            .collect();
        let newest = self.build_log.iter().map(|r| r.revision).max();
        let offer_sync = newest.filter(|n| local.iter().any(|(r, b)| r == n && *b == Badge::LocalOnly)).filter(|_| self.lefa.share.sync.is_none());
        // Another account's project: its revisions are not this account's
        // to list, and the reason is said instead of a 404.
        let other = self.lefa_other_account();
        let error = match &other {
            Some(handle) => Some(format!("{}. {}", super::other_account_words(handle), super::other_account_hint(handle))),
            None => self.lefa.share.revisions.error.clone(),
        };
        Some(LefaHistory {
            source: self.lefa.share.history.source,
            rows: if other.is_some() { Vec::new() } else { rows },
            selected: self.lefa.share.history.selected,
            loading: self.lefa.share.revisions.job.is_some(),
            error,
            local,
            offer_sync,
            base: link.base_revision,
        })
    }

    /// **The History drawer's hook:** the filter changed.
    pub(crate) fn lefa_history_source(&mut self, source: Source) {
        self.lefa.share.history.source = source;
    }

    /// **The History drawer's hook:** something on a LEFA row was pressed.
    pub(crate) fn lefa_history_action(&mut self, action: RemoteAction) {
        let Some(link) = self.lefa_link.clone() else { return };
        match history_step(action, &link, self.lefa.share.history.selected) {
            HistoryStep::Open(open) => self.lefa.share.history.selected = open,
            HistoryStep::Web(path) => self.lefa_open_web(&path),
            HistoryStep::Restore(n) => self.share_restore(n, link),
            HistoryStep::Publish(n) => self.share_open_publish(Some(n)),
            HistoryStep::Sync => self.lefa.request(LefaAction::Sync),
            HistoryStep::Refresh => self.share_refresh_revisions(true),
        }
    }

    /// Restore here: revision `n` downloaded beside this model and opened.
    /// Nothing is written over; the public version does not change.
    fn share_restore(&mut self, n: u32, link: LefaLink) {
        if !self.lefa_require_connection() {
            return;
        }
        let Some(client) = self.lefa.client() else { return };
        let Some(doc) = self.document.clone() else {
            self.status = t("Save the model to a file first.").into();
            return;
        };
        if self.lefa.share.restoring.is_some() {
            return;
        }
        let job = self.lefa.jobs().run(move |_| sync::keep_both(&client, &link.project_id, n, &doc));
        self.lefa.share.restoring = Some((n, job));
        self.status = tf("Downloading v{n} from LEFA…", &[("n", &n)]);
    }

    fn share_poll_restore(&mut self) {
        let Some((n, job)) = &mut self.lefa.share.restoring else { return };
        let n = *n;
        let Some(result) = job.poll() else { return };
        self.lefa.share.restoring = None;
        match result {
            Ok(path) => {
                let file = path.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
                self.guard(Pending::Open(path));
                self.status = tf("v{n} from LEFA is saved as {file}. Restoring here never changes the public version.", &[("n", &n), ("file", &file)]);
            }
            Err(e) => {
                self.lefa.note_error(&e);
                self.status = tf("Could not restore v{n} — {e}", &[("n", &n), ("e", &crate::app::reasons::lefa(&e))]);
            }
        }
    }

    // -- the dialogs ---------------------------------------------------------

    /// Whichever Share dialog is up.
    pub(super) fn lefa_share_windows(&mut self, ctx: &egui::Context) {
        match &self.lefa.share.dialog {
            None => {}
            Some(Dialog::Link { .. }) => self.share_link_window(ctx),
            Some(Dialog::Sync { .. }) => self.share_sync_window(ctx),
            Some(Dialog::Conflict(_)) => self.share_conflict_window(ctx),
            Some(Dialog::Publish { .. }) => self.share_publish_window(ctx),
            Some(Dialog::Published { .. }) => self.share_published_window(ctx),
            Some(Dialog::Connection { .. }) => self.share_connection_window(ctx),
        }
    }

    // -- headless captures ---------------------------------------------------

    /// Link to LEFA, on Link an existing project with `pick` chosen.
    #[doc(hidden)]
    pub fn headless_share_link(&mut self, pick: Option<&str>) {
        let draft = LinkDraft {
            mode: if pick.is_some() { LinkMode::Existing } else { LinkMode::New },
            title: self.share_name(),
            picked: pick.map(str::to_owned),
        };
        self.lefa.share.dialog = Some(Dialog::Link { draft, replacing: false, busy: false, error: None });
    }

    /// The replace check, for project `pick`.
    #[doc(hidden)]
    pub fn headless_share_replace(&mut self, pick: &str) {
        self.headless_share_link(Some(pick));
        if let Some(Dialog::Link { replacing, .. }) = &mut self.lefa.share.dialog {
            *replacing = true;
        }
    }

    /// LEFA's revisions as if listed, for the dialogs and History.
    #[doc(hidden)]
    pub fn headless_share_revisions(&mut self, rows: Vec<Revision>) {
        let Some(link) = &self.lefa_link else { return };
        if let Some(n) = rows.iter().map(|r| r.number).max() {
            self.lefa.note_latest(&link.project_id.clone(), n);
        }
        let project = link.project_id.clone();
        self.lefa.share.revisions = Revisions { project, rows: Some(rows), at: now(), job: None, error: None };
    }

    /// The linked project as LEFA would describe it.
    #[doc(hidden)]
    pub fn headless_share_project(&mut self, project: Project) {
        self.lefa.share.project = Some(project);
    }

    /// Sync changes, with `changes` as Litor would count them.
    #[doc(hidden)]
    pub fn headless_share_sync(&mut self, changes: Option<sync::Changes>, note: &str) {
        let since = self.lefa_link.as_ref().and_then(|l| l.base_revision).unwrap_or(0);
        let changes = match changes {
            Some(changes) => ChangesShown::Counted { since, changes },
            None => self.share_changes(self.lefa_link_state()),
        };
        self.lefa.share.dialog = Some(Dialog::Sync { note: note.to_owned(), changes });
    }

    /// The status bar during a sync, or after one failed, with its popover
    /// open.
    #[doc(hidden)]
    pub fn headless_share_activity(&mut self, activity: super::Activity) {
        self.lefa.activity = Some(activity);
        self.lefa.share.show_activity = true;
    }

    /// The conflict with revision `latest`.
    #[doc(hidden)]
    pub fn headless_share_conflict(&mut self, latest: Revision) {
        self.share_open_conflict(latest.number, Some(latest), false);
    }

    /// Publish, preset or not.
    #[doc(hidden)]
    pub fn headless_share_publish(&mut self, preset: Option<u32>, note: &str) {
        self.share_open_publish(preset);
        if let Some(Dialog::Publish { draft, .. }) = &mut self.lefa.share.dialog {
            draft.note = note.to_owned();
        }
    }

    /// Your creation is live.
    #[doc(hidden)]
    pub fn headless_share_published(&mut self, version: u32, previous: Option<u32>, meta: &str) {
        self.lefa.share.dialog = Some(Dialog::Published { version, public: true, previous, meta: meta.to_owned() });
    }

    /// Project connection.
    #[doc(hidden)]
    pub fn headless_share_connection(&mut self) {
        self.lefa.share.dialog = Some(Dialog::Connection { confirm: false });
    }

    /// History, on `source`, with LEFA's revision `open` opened.
    #[doc(hidden)]
    pub fn headless_share_history(&mut self, source: Source, open: Option<u32>) {
        self.lefa.share.history = HistoryLefa { source, selected: open };
        self.open_history();
    }

    /// Mark the document as last synced `ago` seconds back, from what is
    /// saved now.
    #[doc(hidden)]
    pub fn headless_share_synced(&mut self, base: u32, ago: u64, same: bool) {
        let hash = if same { litor_build::project::content_hash(&self.document_json()) } else { Some("an earlier save".into()) };
        if let Some(link) = &mut self.lefa_link {
            link.base_revision = Some(base);
            link.last_synced_hash = hash;
            link.last_synced_at = Some(now().saturating_sub(ago));
        }
    }

    /// The document's own sync policy.
    #[doc(hidden)]
    pub fn headless_share_policy(&mut self, policy: SyncPolicy) {
        if let Some(link) = &mut self.lefa_link {
            link.sync_policy = policy;
        }
    }

    /// Whether a sync is going: for tests.
    #[doc(hidden)]
    pub fn headless_share_syncing(&self) -> bool {
        self.lefa.share.syncing()
    }
}

/// LEFA's revisions as History lists them, newest first, each with where it
/// stands. **Published** is the revision others see, and only that one: the
/// current revision of a project that is published. The newest revision is
/// not it unless it was made current — a sync never is — and a private
/// project's current revision is only Synced · private.
pub fn history_rows(revisions: &[Revision], published: bool, now: u64, utc_offset: i64) -> Vec<RemoteRow> {
    let mut rows: Vec<RemoteRow> = revisions
        .iter()
        .map(|r| RemoteRow {
            number: r.number,
            label: r.label.clone(),
            badge: if r.status == litor_lefa::RevisionStatus::Failed {
                Badge::Failed
            } else if r.status.is_pending() {
                Badge::Uploading
            } else if r.is_current && published {
                Badge::Published
            } else {
                Badge::Synced
            },
            when: super::remote::iso_seconds(&r.created_at).map(|s| crate::ui::history::when(now, s, utc_offset)).unwrap_or_default(),
        })
        .collect();
    rows.sort_by(|a, b| b.number.cmp(&a.number));
    rows
}

/// What a press on a LEFA row of History comes to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HistoryStep {
    /// The row now open, if any.
    Open(Option<u32>),
    /// A LEFA page in the browser.
    Web(String),
    /// Download revision `n` and open it beside the model.
    Restore(u32),
    /// The Publish dialog, preset to revision `n`.
    Publish(u32),
    Sync,
    Refresh,
}

/// The step for `action` on `link`'s project, with `open` the row open now.
pub fn history_step(action: RemoteAction, link: &LefaLink, open: Option<u32>) -> HistoryStep {
    match action {
        RemoteAction::Select(n) => HistoryStep::Open(if open == Some(n) { None } else { Some(n) }),
        // LEFA compares versions on the web; Litor does not rebuild one here.
        RemoteAction::Compare(_) => HistoryStep::Web(format!("/studio/projects/{}/versions", link.project_id)),
        RemoteAction::Restore(n) => HistoryStep::Restore(n),
        RemoteAction::MakePublic(n) => HistoryStep::Publish(n),
        RemoteAction::Sync => HistoryStep::Sync,
        RemoteAction::Refresh => HistoryStep::Refresh,
    }
}

/// LEFA's half of History, owned, for one frame's drawing.
pub struct LefaHistory {
    pub source: Source,
    pub rows: Vec<RemoteRow>,
    pub selected: Option<u32>,
    pub loading: bool,
    pub error: Option<String>,
    pub local: Vec<(u64, Badge)>,
    pub offer_sync: Option<u64>,
    pub base: Option<u32>,
}

impl LefaHistory {
    pub fn view(&self) -> view::LefaRevisions<'_> {
        view::LefaRevisions {
            source: self.source,
            rows: &self.rows,
            selected: self.selected,
            loading: self.loading,
            error: self.error.as_deref(),
            local: &self.local,
            offer_sync: self.offer_sync,
            base: self.base,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::mock::{Mock, Reply, field};
    use super::*;
    use serde_json::json;
    use std::time::{Duration, Instant};

    fn link(base: Option<u32>, hash: Option<&str>, policy: SyncPolicy) -> LefaLink {
        LefaLink { base_revision: base, last_synced_hash: hash.map(str::to_owned), sync_policy: policy, ..LefaLink::new("http://x", "p") }
    }

    fn impact(json: serde_json::Value) -> litor_lefa::PinImpact {
        serde_json::from_value(json).unwrap()
    }

    #[test]
    fn the_pin_summary_says_what_stays_moves_and_loses_its_part() {
        let i = impact(json!({ "from": 4, "to": 5, "ready": true, "total": 7, "stay": 2, "move": 2, "orphaned": 3, "pins": [
            { "comment_id": "a", "number": 1, "outcome": "stay", "reason": "carried", "body": "Nice" },
            { "comment_id": "b", "number": 2, "outcome": "move", "reason": "moved", "body": "This axle is loose and wobbles when the legs turn" },
            { "comment_id": "c", "number": 3, "outcome": "orphaned", "reason": "removed", "body": "Gone" },
            { "comment_id": "d", "number": 4, "outcome": "move", "reason": "recolored", "body": "Wrong red" },
            { "comment_id": "e", "number": 5, "outcome": "orphaned", "reason": "removed", "body": "Tile" },
            { "comment_id": "f", "number": 6, "outcome": "orphaned", "reason": "removed", "body": "Hinge" },
            { "comment_id": "g", "number": 7, "outcome": "stay", "reason": "carried", "body": "Ok" }
        ] }));
        let shown = pins_shown(&i).unwrap();
        assert_eq!(shown.summary, "Feedback pins on v4: 2 carry over, 2 move with changed parts and need a look, 3 lose their parts.");
        assert_eq!(
            shown.lines,
            [
                "#2 This axle is loose and wobbles when the… — the part moved",
                "#3 Gone — the part is gone",
                "#4 Wrong red — the part changed colour",
                "#5 Tile — the part is gone",
                "and 1 more",
            ]
        );
        assert!(shown.warn);

        let all = pins_shown(&impact(json!({ "from": 4, "to": 5, "ready": true, "total": 2, "stay": 2, "move": 0, "orphaned": 0, "pins": [] }))).unwrap();
        assert_eq!(all.summary, "All 2 open feedback pins on v4 carry over as they are.");
        assert!(!all.warn && all.lines.is_empty());
        let waiting = pins_shown(&impact(json!({ "from": 4, "to": 6, "ready": false, "total": 1 }))).unwrap();
        assert_eq!(waiting.summary, "1 open feedback pin is on v4. What happens to it shows once v6 is converted.");
        // Nothing public yet, or no open pins: nothing to say.
        assert_eq!(pins_shown(&impact(json!({ "from": null, "to": 1, "ready": true, "total": 0 }))), None);
        assert_eq!(pins_shown(&impact(json!({ "from": 3, "to": 4, "ready": true, "total": 0 }))), None);
    }

    #[test]
    fn sync_after_save_only_when_asked_for_and_only_with_something_new() {
        let manual = link(Some(5), Some("h1"), SyncPolicy::Manual);
        let after = link(Some(5), Some("h1"), SyncPolicy::AfterSave);
        // Off everywhere: nothing.
        assert_eq!(autosync(false, Some(&manual), true, false, Some("h2"), Some(5), false), AutoSync::No);
        // On in Preferences, or on the link: a sync.
        assert_eq!(autosync(true, Some(&manual), true, false, Some("h2"), Some(5), false), AutoSync::Now);
        assert_eq!(autosync(false, Some(&after), true, false, Some("h2"), Some(5), false), AutoSync::Now);
        // Not linked, not connected, or Share's own save: nothing.
        assert_eq!(autosync(true, None, true, false, Some("h2"), None, false), AutoSync::No);
        assert_eq!(autosync(true, Some(&after), false, false, Some("h2"), Some(5), false), AutoSync::No);
        assert_eq!(autosync(true, Some(&after), true, true, Some("h2"), Some(5), false), AutoSync::No);
        // Nothing new since the last sync: nothing.
        assert_eq!(autosync(true, Some(&after), true, false, Some("h1"), Some(5), false), AutoSync::No);
        // A newer revision on LEFA: left for the builder.
        assert_eq!(autosync(true, Some(&after), true, false, Some("h2"), Some(6), false), AutoSync::No);
        // One running: after it.
        assert_eq!(autosync(true, Some(&after), true, false, Some("h2"), Some(5), true), AutoSync::Later);
    }

    #[test]
    fn sync_after_save_goes_once_never_publishes_and_does_not_set_itself_off() {
        let mock = Mock::start(|r| {
            if r.method == "POST" {
                Reply::json(202, json!({ "revision": { "id": "r6", "number": 6, "status": "ready" } }))
            } else {
                Reply::error(500, "not asked")
            }
        });
        let dir = std::env::temp_dir().join(format!("litor-autosync-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("Voltron.litor");
        let mut on_disk = link(Some(5), Some("h-old"), SyncPolicy::AfterSave);
        let text = sync::with_link(r#"{"schema_version":13,"name":"Voltron","parts":[]}"#, Some(&on_disk)).unwrap();
        std::fs::write(&path, &text).unwrap();
        let saved = litor_build::project::content_hash(&text);

        // The save: a sync is wanted.
        assert_eq!(autosync(false, Some(&on_disk), true, false, saved.as_deref(), Some(5), false), AutoSync::Now);
        let client = mock.client(Some("lefa_t"));
        let jobs = litor_lefa::Jobs::new();
        let plan = SyncPlan {
            project_id: "p".into(),
            path: path.clone(),
            name: "Voltron".into(),
            label: Some("Autosync".into()),
            base: on_disk.base_revision,
            force: false,
            local: None,
            expect: Some(6),
            auto: true,
            unsure: Vec::new(),
        };
        let mut run = SyncRun::start(plan, &client, &jobs);
        let start = Instant::now();
        let end = loop {
            if let Some(end) = run.poll(&client, &jobs) {
                break end;
            }
            assert!(start.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(5));
        };
        let SyncEnd::Ready { number, taken, .. } = end else { panic!("{end:?}") };
        // The link is written quietly: the content, and so its hash, stays.
        on_disk = sync::after_sync(&on_disk, number, taken.hash, taken.at);
        sync::write_link(&path, Some(&on_disk)).unwrap();
        let rewritten = std::fs::read_to_string(&path).unwrap();
        assert_eq!(litor_build::project::content_hash(&rewritten), saved, "the link save is not a change");
        // Which, if it were a save, would not set off another sync.
        assert_eq!(autosync(false, Some(&on_disk), true, false, saved.as_deref(), Some(6), false), AutoSync::No);

        let requests = mock.requests();
        assert_eq!(requests.len(), 1, "one upload, nothing else: {:?}", requests.iter().map(|r| &r.target).collect::<Vec<_>>());
        assert!(requests.iter().all(|r| r.method != "PATCH"), "a sync never publishes");
        let form = requests[0].form();
        assert_eq!(field(&form, "current").unwrap().text(), "false");
        assert_eq!(field(&form, "label").unwrap().text(), "Autosync");
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn revision(number: u32, status: &str, current: bool, label: &str) -> Revision {
        serde_json::from_value(json!({
            "id": format!("r{number}"), "number": number, "label": label, "status": status, "isCurrent": current,
            "createdAt": format!("2026-11-2{number}T03:00:00.000Z")
        }))
        .unwrap()
    }

    #[test]
    fn history_never_calls_the_latest_revision_published_unless_it_is_current() {
        // Newest first as LEFA lists them, but out of order to show the sort.
        let revisions = vec![
            revision(4, "ready", true, "Ready for v4"),
            revision(6, "ready", false, "Wings rebuilt"),
            revision(5, "converting", false, ""),
            revision(3, "failed", false, "Bad upload"),
        ];
        let at = super::super::remote::iso_seconds("2026-11-29T05:00:00Z").unwrap();
        let rows = history_rows(&revisions, true, at, 0);
        let badges: Vec<(u32, Badge)> = rows.iter().map(|r| (r.number, r.badge)).collect();
        assert_eq!(badges, vec![(6, Badge::Synced), (5, Badge::Uploading), (4, Badge::Published), (3, Badge::Failed)]);
        assert_eq!(rows.iter().filter(|r| r.badge == Badge::Published).count(), 1, "one revision is what others see");
        assert_eq!(rows[0].label, "Wings rebuilt");
        assert!(!rows[0].when.is_empty());
        // A private project shows nobody anything: its current is private.
        let private = history_rows(&revisions, false, at, 0);
        assert!(private.iter().all(|r| r.badge != Badge::Published), "{private:?}");
        assert_eq!(private[2].badge, Badge::Synced);
        // A project never published has no current at all.
        let never = vec![revision(2, "ready", false, ""), revision(1, "ready", false, "")];
        assert!(history_rows(&never, true, at, 0).iter().all(|r| r.badge == Badge::Synced));
    }

    #[test]
    fn history_actions_compare_on_lefa_restore_beside_and_publish_preset() {
        let l = link(Some(5), None, SyncPolicy::Manual);
        assert_eq!(history_step(RemoteAction::Select(6), &l, None), HistoryStep::Open(Some(6)));
        assert_eq!(history_step(RemoteAction::Select(6), &l, Some(6)), HistoryStep::Open(None), "pressed again, it closes");
        assert_eq!(history_step(RemoteAction::Select(4), &l, Some(6)), HistoryStep::Open(Some(4)));
        assert_eq!(history_step(RemoteAction::Compare(6), &l, Some(6)), HistoryStep::Web("/studio/projects/p/versions".into()));
        assert_eq!(history_step(RemoteAction::Restore(4), &l, Some(4)), HistoryStep::Restore(4));
        assert_eq!(history_step(RemoteAction::MakePublic(6), &l, Some(6)), HistoryStep::Publish(6));
        assert_eq!(history_step(RemoteAction::Sync, &l, None), HistoryStep::Sync);
        assert_eq!(history_step(RemoteAction::Refresh, &l, None), HistoryStep::Refresh);
    }

    #[test]
    fn restore_here_downloads_beside_the_model_and_publishes_nothing() {
        let mock = Mock::start(|r| {
            assert_eq!(r.method, "GET", "restoring never writes to LEFA");
            Reply::bytes(200, "application/octet-stream", br#"{"schema_version":13,"name":"Voltron","parts":[]}"#.to_vec())
                .with_header("Content-Disposition", "attachment; filename=\"Voltron.litor\"")
        });
        let dir = std::env::temp_dir().join(format!("litor-restore-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let doc = dir.join("Voltron.litor");
        std::fs::write(&doc, "{}").unwrap();
        let l = link(Some(6), Some("h"), SyncPolicy::Manual);
        let HistoryStep::Restore(n) = history_step(RemoteAction::Restore(4), &l, Some(4)) else { panic!() };
        let copy = sync::keep_both(&mock.client(Some("lefa_t")), &l.project_id, n, &doc).unwrap();
        assert_eq!(copy, dir.join("Voltron (LEFA v4).litor"));
        assert_eq!(std::fs::read_to_string(&doc).unwrap(), "{}", "the model here is not written over");
        assert!(mock.only().target.ends_with("/projects/p/revisions/4/source"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_409_opens_the_conflict_with_keep_both_chosen() {
        let mock = Mock::start(|_| {
            Reply::json(409, json!({ "error": "Revision 6 is newer", "conflict": { "latest": { "id": "r6", "number": 6, "label": "From the other Mac", "status": "ready", "partCount": 2345 } } }))
        });
        let dir = std::env::temp_dir().join(format!("litor-conflict-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("Voltron.litor");
        std::fs::write(&path, r#"{"schema_version":13,"name":"Voltron","parts":[]}"#).unwrap();
        let client = mock.client(Some("lefa_t"));
        let jobs = litor_lefa::Jobs::new();
        let plan = |auto| SyncPlan {
            project_id: "p".into(),
            path: path.clone(),
            name: "Voltron".into(),
            label: None,
            base: Some(5),
            force: false,
            local: Some(16),
            expect: Some(6),
            auto,
            unsure: Vec::new(),
        };
        let finish = |auto| {
            let mut run = SyncRun::start(plan(auto), &client, &jobs);
            let start = Instant::now();
            loop {
                if let Some(end) = run.poll(&client, &jobs) {
                    return end;
                }
                assert!(start.elapsed() < Duration::from_secs(10));
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        let SyncEnd::Conflict(latest) = finish(false) else { panic!("a 409 is a conflict") };
        let mut share = Share::default();
        share.then = Some(Then::Publish(PublishPlan {
            project_id: "p".into(),
            revision: None,
            visibility: litor_lefa::Visibility::Public,
            note: None,
            title: None,
            photos: false,
            manual: false,
        }));
        assert_eq!(share.conflicted(*latest, false), None);
        let Some(Dialog::Conflict(c)) = &share.dialog else { panic!("the conflict dialog is up") };
        assert_eq!((c.latest, c.choice, c.busy, c.update_only), (6, ConflictChoice::KeepBoth, false, false));
        assert_eq!(c.info.as_ref().and_then(|r| r.part_count), Some(2345));
        assert!(share.then.is_none(), "a publish waiting on the sync does not go");

        // After a save, it waits for the builder instead.
        let SyncEnd::Conflict(latest) = finish(true) else { panic!("a 409 is a conflict") };
        let mut quiet = Share::default();
        assert!(quiet.conflicted(*latest, true).is_some_and(|w| w.contains("v6")));
        assert!(quiet.dialog.is_none(), "no dialog over the builder's work");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
