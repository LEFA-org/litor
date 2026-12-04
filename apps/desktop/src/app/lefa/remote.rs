//! The account's projects: the list Home's LEFA page shows (LF-03), where
//! each one is on this machine, and Download & open (LF-04).
//!
//! A project's status is the server's word and this machine's put together:
//! the server says what its newest revision is and whether it has a model;
//! the link index (`index.rs`) says which file here is linked to it, what it
//! was last synced from, and whether it has changed since.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use litor_lefa::{Job, LefaError, LefaLink, LinkState, Local, Project, ProjectStatus};

use super::index::{Entry, LinkIndex};
use super::{Lefa, LefaAction, Step, StepState};
use crate::app::{LitorApp, Pending};
use crate::i18n::{plural, t, tf};

/// What the app knows of the account's projects.
#[derive(Default)]
pub struct Remote {
    /// As last listed, newest first; `None` before the first list.
    pub projects: Option<Vec<Project>>,
    /// When, in seconds since the epoch.
    pub checked: Option<u64>,
    /// Why the last list failed.
    pub error: Option<String>,
    listing: Option<Job<Vec<Project>>>,
    /// The newest revision number of each project, as last heard.
    pub(super) latest: HashMap<String, u32>,
    /// Projects the server says are not there (404): deleted, or not this
    /// account's.
    pub missing: HashSet<String>,
    /// The open document's project, being read.
    watching: Option<(String, Job<Project>)>,
    watched: HashSet<String>,
    /// Download & open, while its dialog is up.
    pub open: Option<OpenRemote>,
    /// A file just downloaded, and the link to give it once it is open.
    pending: Option<Fresh>,
}

/// A file just downloaded, waiting to be opened and linked.
struct Fresh {
    path: PathBuf,
    link: LefaLink,
    /// Restored from an older revision than the link's base: its content is
    /// not what the base holds, so it starts out changed and the next Sync
    /// uploads it. (A "restore" of the newest revision is a plain download.)
    recover: bool,
}

/// What a way into Download & open adds to "open this project": a link from
/// the web asks for one revision, may ask for a restore, and may name parts
/// to select once the file is open (`deep_link.rs`). The default is what
/// Home's button means.
#[derive(Debug, Clone, Default)]
pub struct Want {
    /// The revision to download when there is no copy here (or when
    /// restoring); the newest when `None`.
    pub revision: Option<u32>,
    /// Open `revision` as a **new file** even when a copy is here, and link
    /// it on top of the project's newest revision, so the next Sync uploads
    /// it as a new one: a recovery. The copy here is never touched.
    pub recover: bool,
    /// Parts to select and frame once the file is open.
    pub select: Option<super::deep_link::Select>,
}

impl Remote {
    /// Signed out, or another server: nothing known is true any more.
    pub(super) fn forget(&mut self) {
        let open = self.open.take();
        *self = Self::default();
        drop(open);
    }

    pub(super) fn canned(&mut self, projects: Vec<Project>, now: u64) {
        for p in &projects {
            if let Some(latest) = &p.latest_revision {
                self.latest.insert(p.id.clone(), latest.number);
            }
        }
        self.projects = Some(projects);
        self.checked = Some(now);
        self.listing = None;
    }

    pub fn listing(&self) -> bool {
        self.listing.is_some()
    }
}

impl Lefa {
    /// List the account's projects again, in the background.
    pub fn refresh_projects(&mut self) {
        if self.remote.listing.is_some() {
            return;
        }
        let Some(client) = self.client() else { return };
        self.remote.listing = Some(self.jobs.run(move |_| client.projects()));
    }

    /// Whether the list is older than `secs`, or was never made.
    pub fn projects_stale(&self, secs: u64) -> bool {
        self.remote.checked.is_none_or(|at| super::now().saturating_sub(at) > secs)
    }

    /// Read one project, once a session: the open document's.
    pub(super) fn watch_project(&mut self, id: &str) {
        if self.remote.watching.is_some() || self.remote.watched.contains(id) || self.remote.latest.contains_key(id) {
            return;
        }
        // On its own, once a session: not worth reading the keychain for.
        let Some(client) = self.client_if_read() else { return };
        self.remote.watched.insert(id.to_owned());
        let project = id.to_owned();
        let job = self.jobs.run(move |_| client.project(&project));
        self.remote.watching = Some((id.to_owned(), job));
    }

    pub(super) fn poll_remote(&mut self) {
        if let Some(job) = &mut self.remote.listing
            && let Some(result) = job.poll()
        {
            self.remote.listing = None;
            match result {
                Ok(projects) => {
                    for p in &projects {
                        if let Some(latest) = &p.latest_revision {
                            self.note_latest(&p.id, latest.number);
                        }
                    }
                    self.remote.projects = Some(projects);
                    self.remote.checked = Some(super::now());
                    self.remote.error = None;
                }
                Err(e) => {
                    self.remote.error = Some(crate::app::reasons::lefa(&e));
                    self.note_error(&e);
                }
            }
        }
        if let Some((id, job)) = &mut self.remote.watching
            && let Some(result) = job.poll()
        {
            let id = id.clone();
            self.remote.watching = None;
            match result {
                Ok(project) => {
                    if let Some(latest) = &project.latest_revision {
                        self.note_latest(&project.id, latest.number);
                    }
                }
                Err(LefaError::NotFound { .. }) => {
                    self.remote.missing.insert(id);
                }
                Err(e) => self.note_error(&e),
            }
        }
        if let Some(open) = &mut self.remote.open
            && let Some(job) = &mut open.job
            && let Some(result) = job.poll()
        {
            open.job = None;
            match result {
                Ok(done) => open.done = Some(done),
                Err(LefaError::Cancelled) => {}
                Err(e) => {
                    open.error = Some(match &e {
                        LefaError::Offline { .. } => t("Can't reach LEFA. Try again.").to_owned(),
                        LefaError::NotFound { .. } => t("LEFA has no file for this revision.").to_owned(),
                        other => crate::app::reasons::lefa(other),
                    });
                    self.note_error(&e);
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// the list, with this machine's side of it
// ---------------------------------------------------------------------------

/// Where a project is (the RemoteProjectCard's states).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemoteStatus {
    /// Here, and the same as on LEFA.
    Synced,
    /// On LEFA only.
    OnlineOnly,
    /// Changed here since the last sync.
    LocalChanges,
    /// LEFA has a newer revision than the copy here.
    UpdateAvailable,
    /// Both changed since the last sync.
    Conflict,
    /// Photos and no model (imported from Instagram).
    PhotoProject,
    /// Removed from LEFA, archived, or no longer this account's.
    Unavailable,
}

impl RemoteStatus {
    pub fn label(self) -> &'static str {
        match self {
            Self::Synced => t("Synced"),
            Self::OnlineOnly => t("Online only"),
            Self::LocalChanges => t("Local changes"),
            Self::UpdateAvailable => t("Update available"),
            Self::Conflict => t("Conflict"),
            Self::PhotoProject => t("Photo project"),
            Self::Unavailable => t("Unavailable"),
        }
    }

    /// The one button: what to do next for this status.
    pub fn action_label(self) -> &'static str {
        match self {
            Self::Synced | Self::LocalChanges => t("Open"),
            Self::OnlineOnly => t("Download & open"),
            Self::UpdateAvailable => t("Review update"),
            Self::Conflict => t("Resolve"),
            Self::PhotoProject => t("Attach local model"),
            Self::Unavailable => t("View details"),
        }
    }

    /// There is a copy on this machine.
    pub fn is_here(self) -> bool {
        matches!(self, Self::Synced | Self::LocalChanges | Self::UpdateAvailable | Self::Conflict)
    }
}

/// One row of Home's LEFA list.
#[derive(Debug, Clone, PartialEq)]
pub struct RemoteRow {
    pub project: Project,
    pub status: RemoteStatus,
    /// The rest of the status line: "v5 · updated yesterday".
    pub detail: String,
    /// The copy here, when there is one.
    pub local: Option<String>,
}

impl RemoteRow {
    /// What the row's button asks for.
    pub fn action(&self) -> LefaAction {
        match self.status {
            RemoteStatus::PhotoProject => LefaAction::Link { project: Some(self.project.clone()) },
            RemoteStatus::Unavailable if self.local.is_none() => LefaAction::OpenWeb(self.project.url.clone()),
            _ => LefaAction::OpenRemote(self.project.clone()),
        }
    }
}

/// The open document, which knows better than the index: it has unsaved
/// edits the file does not.
#[derive(Debug, Clone, Copy)]
pub struct OpenDocument<'a> {
    pub project_id: &'a str,
    pub state: LinkState,
}

/// The rows, from the server's list, the index and the open document, for
/// the account `user` (its id, when known). `exists` says whether a file is
/// on the disk (a test hands in its own).
#[allow(clippy::too_many_arguments)]
pub fn rows(
    projects: &[Project],
    missing: &HashSet<String>,
    index: &LinkIndex,
    server: &str,
    user: Option<&str>,
    open: Option<OpenDocument<'_>>,
    now: u64,
    exists: &dyn Fn(&str) -> bool,
) -> Vec<RemoteRow> {
    let mut out: Vec<RemoteRow> = projects
        .iter()
        .map(|p| {
            let entry = index.find(server, &p.id).filter(|e| exists(&e.path));
            let open = open.filter(|o| o.project_id == p.id);
            row(p, entry, open, missing.contains(&p.id), now)
        })
        .collect();
    // Copies here of projects the list no longer has: removed on LEFA, or
    // the account's no longer.
    for entry in index.on(server) {
        if projects.iter().any(|p| p.id == entry.project_id) || !exists(&entry.path) {
            continue;
        }
        let title = Path::new(&entry.path).file_stem().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let Ok(project) = serde_json::from_value::<Project>(serde_json::json!({
            "id": entry.project_id, "title": title, "url": format!("/projects/{}", entry.project_id)
        })) else {
            continue;
        };
        // Another account's link is not a project gone: it was never this
        // account's to list.
        let detail = match user {
            Some(user) if entry.is_other_account(user) => super::other_account_words(entry.user_handle.as_deref().unwrap_or("")),
            _ => t("removed from LEFA, or no longer yours").to_owned(),
        };
        out.push(RemoteRow { project, status: RemoteStatus::Unavailable, detail, local: Some(entry.path.clone()) });
    }
    out
}

fn row(p: &Project, entry: Option<&Entry>, open: Option<OpenDocument<'_>>, missing: bool, now: u64) -> RemoteRow {
    let latest = p.latest_revision.as_ref().map(|r| r.number);
    let local = entry.map(|e| e.path.clone());
    let make = |status, detail: String| RemoteRow { project: p.clone(), status, detail, local: local.clone() };
    if missing || p.status == ProjectStatus::Archived {
        return make(RemoteStatus::Unavailable, t("archived on LEFA").to_owned());
    }
    let Some(entry) = entry else {
        if !p.has_model {
            let detail = if p.photo_count > 0 {
                plural(p.photo_count as usize, "{n} photo, no model", "{n} photos, no model")
            } else {
                t("photos only, no model file").to_owned()
            };
            return make(RemoteStatus::PhotoProject, detail);
        }
        return make(RemoteStatus::OnlineOnly, t("not on this Mac").to_owned());
    };
    let state = match open {
        Some(open) => open.state,
        None => {
            let link = LefaLink {
                base_revision: entry.base_revision,
                last_synced_hash: entry.last_synced_hash.clone(),
                ..LefaLink::new(entry.server.clone(), entry.project_id.clone())
            };
            LinkState::derive(Some(&link), Local { hash: entry.saved_hash.as_deref(), unsaved: false }, latest)
        }
    };
    let base = entry.base_revision;
    let v = |n: Option<u32>| n.map_or_else(String::new, |n| format!("v{n}"));
    match state {
        LinkState::Synced | LinkState::NotLinked => {
            let when = updated(p, now);
            make(RemoteStatus::Synced, [v(base), when].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · "))
        }
        LinkState::LocalChanges => make(
            RemoteStatus::LocalChanges,
            match base {
                Some(n) => tf("since v{n}", &[("n", &n)]),
                None => t("not synced yet").to_owned(),
            },
        ),
        LinkState::UpdateAvailable => make(
            RemoteStatus::UpdateAvailable,
            match (latest, base) {
                (Some(l), Some(b)) => tf("v{latest} on LEFA · v{base} on this Mac", &[("latest", &l), ("base", &b)]),
                _ => t("a newer revision is on LEFA").to_owned(),
            },
        ),
        LinkState::Conflict => make(
            RemoteStatus::Conflict,
            match latest {
                Some(l) => tf("v{latest} on LEFA and this Mac both changed", &[("latest", &l)]),
                None => t("LEFA and this Mac both changed").to_owned(),
            },
        ),
        LinkState::OtherAccount => make(RemoteStatus::Unavailable, t("linked by another account").to_owned()),
    }
}

/// "updated yesterday", from the project's `updatedAt`.
pub fn updated(p: &Project, now: u64) -> String {
    match iso_seconds(&p.updated_at) {
        Some(at) => tf("updated {when}", &[("when", &crate::ui::home::ago(now, at))]),
        None => String::new(),
    }
}

/// Seconds since the epoch of an ISO 8601 time in UTC
/// (`2026-11-29T03:00:00.000Z`); `None` for anything else.
pub fn iso_seconds(text: &str) -> Option<u64> {
    let (date, time) = text.split_once('T')?;
    let mut d = date.split('-').map(|n| n.parse::<i64>().ok());
    let (y, m, day) = (d.next()??, d.next()??, d.next()??);
    let time = time.trim_end_matches('Z');
    let time = time.split(['+']).next()?;
    let mut parts = time.split(':');
    let h: i64 = parts.next()?.parse().ok()?;
    let min: i64 = parts.next()?.parse().ok()?;
    let sec: f64 = parts.next().unwrap_or("0").parse().ok()?;
    // Howard Hinnant's days_from_civil.
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let secs = days * 86_400 + h * 3_600 + min * 60 + sec as i64;
    u64::try_from(secs).ok()
}

// ---------------------------------------------------------------------------
// Download & open (LF-04)
// ---------------------------------------------------------------------------

/// The dialog while it is up.
pub struct OpenRemote {
    pub project: Project,
    /// The revision being fetched.
    pub number: u32,
    /// Restoring `number` as a new file, on top of `base`.
    pub recover: bool,
    /// The revision the new file is linked on: the project's newest as the
    /// server last said, which is `number` unless restoring an older one.
    pub base: u32,
    /// Where it goes.
    pub target: PathBuf,
    select: Option<super::deep_link::Select>,
    job: Option<Job<Downloaded>>,
    done: Option<Downloaded>,
    pub error: Option<String>,
}

/// A file written from LEFA.
#[derive(Debug, Clone)]
struct Downloaded {
    path: PathBuf,
    bytes: u64,
}

impl OpenRemote {
    pub fn downloading(&self) -> bool {
        self.job.is_some()
    }

    /// The checklist, as it stands.
    pub fn steps(&self) -> Vec<Step> {
        let download = t("Download model");
        let open = t("Open");
        match (&self.job, &self.done, &self.error) {
            (_, _, Some(e)) => vec![Step::new(download, StepState::Failed).note(e.clone()), Step::new(open, StepState::Waiting)],
            (Some(job), _, _) => {
                let note = job.progress().fraction().map_or_else(String::new, |f| format!("{:.0}%", f * 100.0));
                vec![Step::new(download, StepState::Current).note(note), Step::new(open, StepState::Waiting)]
            }
            (None, Some(done), _) => vec![
                Step::new(download, StepState::Done).note(crate::diagnostics::bytes(done.bytes)),
                Step::new(open, StepState::Current),
            ],
            (None, None, None) => vec![Step::new(download, StepState::Waiting), Step::new(open, StepState::Waiting)],
        }
    }
}

/// A file name from a project's title: what a file system takes.
fn file_stem(title: &str) -> String {
    let stem: String = title
        .chars()
        .map(|c| if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control() { '-' } else { c })
        .collect();
    let stem = stem.trim().trim_matches('.').to_owned();
    if stem.is_empty() { "LEFA project".to_owned() } else { stem }
}

/// `dir/stem.ext`, or `dir/stem 2.ext` and on, whichever is free.
fn free_path(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    let first = dir.join(format!("{stem}.{ext}"));
    if !first.exists() {
        return first;
    }
    (2..1000).map(|n| dir.join(format!("{stem} {n}.{ext}"))).find(|p| !p.exists()).unwrap_or(first)
}

impl LitorApp {
    /// Open a project of the account's: the copy here when there is one,
    /// else the Download & open dialog.
    pub(crate) fn lefa_open_remote(&mut self, project: Project) {
        self.lefa_open_remote_with(project, Want::default());
    }

    /// The same, with what a link from the web adds ([`Want`]).
    pub(crate) fn lefa_open_remote_with(&mut self, project: Project, want: Want) {
        let server = self.lefa.server_url().to_owned();
        if !want.recover
            && let Some(entry) = self.lefa.index.find(&server, &project.id)
            && Path::new(&entry.path).exists()
        {
            let path = PathBuf::from(&entry.path);
            self.lefa_wait_for_select(want.select, Some(path.clone()));
            if self.document.as_deref() == Some(path.as_path()) {
                self.leave_home();
                self.lefa_select_now();
            } else {
                self.guard(Pending::Open(path));
            }
            return;
        }
        if !self.lefa_require_connection() {
            return;
        }
        let Some(latest) = project.latest_revision.as_ref().map(|r| r.number) else {
            self.status = t("Nothing has been uploaded to this project yet.").into();
            return;
        };
        let number = want.revision.unwrap_or(latest);
        let dir = self.settings.general.resolved_directory();
        let stem = if want.recover { format!("{} (v{number})", file_stem(&project.title)) } else { file_stem(&project.title) };
        let target = free_path(&dir, &stem, "litor");
        self.lefa.remote.open = Some(OpenRemote {
            project,
            number,
            recover: want.recover,
            base: latest,
            target,
            select: want.select,
            job: None,
            done: None,
            error: None,
        });
    }

    pub(super) fn lefa_open_remote_window(&mut self, ctx: &egui::Context) {
        let Some(open) = &self.lefa.remote.open else { return };
        let handle = self.lefa.me().map(|m| m.user.handle.clone()).unwrap_or_default();
        let version = if open.recover {
            tf("v{n} · restored as a new file", &[("n", &open.number)])
        } else if handle.is_empty() {
            format!("v{}", open.number)
        } else {
            tf("v{n} · by @{handle}", &[("n", &open.number), ("handle", &handle)])
        };
        let steps = open.steps();
        let target = crate::storage::tilde(&open.target.display().to_string());
        let title = open.project.title.clone();
        let view = crate::ui::lefa::OpenRemoteView {
            title: &title,
            version: &version,
            target: &target,
            steps: &steps,
            busy: open.downloading() || open.done.is_some(),
            failed: open.error.is_some(),
        };
        let Some(action) = crate::ui::lefa::open_remote_dialog(ctx, &view) else { return };
        use crate::ui::lefa::OpenRemoteAction as A;
        match action {
            A::Cancel => {
                if let Some(open) = self.lefa.remote.open.take()
                    && let Some(job) = &open.job
                {
                    // The file is written whole at the end, so a cancelled
                    // download leaves nothing behind.
                    job.cancel();
                }
            }
            A::Change => {
                let Some(open) = &mut self.lefa.remote.open else { return };
                let name = open.target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let mut dialog = rfd::FileDialog::new().add_filter(t("Litor project"), &["litor"]).set_file_name(name).set_title(t("Save to"));
                if let Some(dir) = open.target.parent() {
                    dialog = dialog.set_directory(dir);
                }
                if let Some(path) = dialog.save_file() {
                    open.target = path;
                }
            }
            A::Start => self.lefa_start_download(),
        }
    }

    pub(crate) fn lefa_start_download(&mut self) {
        let Some(client) = self.lefa.client() else {
            self.lefa.open_connect();
            return;
        };
        let jobs = self.lefa.jobs().clone();
        let Some(open) = &mut self.lefa.remote.open else { return };
        open.error = None;
        let (id, number, target) = (open.project.id.clone(), open.number, open.target.clone());
        open.job = Some(jobs.run(move |progress| {
            let (name, bytes) = client.download_source(&id, number)?;
            if progress.is_cancelled() {
                return Err(LefaError::Cancelled);
            }
            // The original as uploaded: a `.io` stays a `.io`, imported on
            // open, rather than a model file under a project's name.
            let ext = Path::new(&name).extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_else(|| "litor".into());
            let path = if target.extension().is_some_and(|e| e.eq_ignore_ascii_case(&ext)) {
                target
            } else {
                let dir = target.parent().map(Path::to_path_buf).unwrap_or_default();
                let stem = target.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "LEFA project".into());
                free_path(&dir, &stem, &ext)
            };
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir).map_err(|e| LefaError::Local { message: crate::app::reasons::io(&e) })?;
            }
            crate::storage::write_atomic(&path, &bytes).map_err(|e| LefaError::Local { message: crate::app::reasons::io(&e) })?;
            Ok(Downloaded { path, bytes: bytes.len() as u64 })
        }));
    }

    /// A download finished: open it, and give it its link once it is open.
    pub(super) fn lefa_poll_open_remote(&mut self) {
        let Some(open) = &mut self.lefa.remote.open else { return };
        let Some(done) = open.done.take() else { return };
        let (project, number, recover, base) = (open.project.id.clone(), open.number, open.recover, open.base);
        let select = open.select.take();
        self.lefa.remote.open = None;
        let mut link = LefaLink::new(self.lefa.server_url(), project);
        // A restore is linked on top of the newest revision, so that the next
        // Sync uploads it as a new one instead of being refused as based on
        // an old one.
        link.base_revision = Some(if recover { base } else { number });
        link.last_synced_at = Some(super::now());
        self.lefa.remote.pending = Some(Fresh { path: done.path.clone(), link: link.clone(), recover: recover && number != base });
        self.lefa.note_latest(&link.project_id, number.max(base));
        self.lefa_wait_for_select(select, Some(done.path.clone()));
        let is_project = done.path.extension().is_some_and(|e| e.eq_ignore_ascii_case("litor") || e.eq_ignore_ascii_case("json"));
        self.guard(if is_project { Pending::Open(done.path) } else { Pending::Import(done.path) });
    }

    /// The hook every successful load calls (`home.rs`, `loaded`): a file
    /// downloaded from LEFA gets its link, and a project is saved with it
    /// so the link is on disk.
    pub(crate) fn lefa_loaded(&mut self, path: Option<&Path>) {
        self.lefa.forget_saved_hash();
        self.lefa_give_link(path);
        // Last: the parts a link from the web named, so that what the save
        // above said does not cover what they say.
        self.lefa_loaded_select(path);
    }

    /// A file downloaded from LEFA gets its link, and a project is saved
    /// with it.
    fn lefa_give_link(&mut self, path: Option<&Path>) {
        let Some(path) = path else { return };
        let Some(fresh) = &self.lefa.remote.pending else { return };
        if fresh.path != path {
            return;
        }
        let Some(Fresh { mut link, recover, .. }) = self.lefa.remote.pending.take() else { return };
        if self.document.as_deref() == Some(path) {
            // A project: what was downloaded is what was synced — unless it
            // is a restore of an older revision, which is not what the
            // newest holds and so starts out as a local change.
            link.last_synced_hash = if recover { None } else { litor_build::project::content_hash(&self.document_json()) };
            self.lefa_link = Some(link);
            self.save_to(path);
        } else {
            // A model file, imported: linked, and saved as a project when
            // the builder saves.
            self.lefa_link = Some(link);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(id: &str, latest: Option<u32>, has_model: bool) -> Project {
        serde_json::from_value(serde_json::json!({
            "id": id, "title": format!("Model {id}"), "url": format!("/projects/{id}"), "hasModel": has_model,
            "photoCount": if has_model { 0 } else { 12 },
            "latestRevision": latest.map(|n| serde_json::json!({ "number": n, "status": "ready" })),
            "updatedAt": "2026-11-28T03:00:00.000Z"
        }))
        .unwrap()
    }

    fn entry(id: &str, base: u32, saved: &str) -> Entry {
        Entry {
            server: "http://lefa".into(),
            project_id: id.into(),
            path: format!("/m/{id}.litor"),
            base_revision: Some(base),
            last_synced_hash: Some("h1".into()),
            last_synced_at: None,
            saved_hash: Some(saved.into()),
            user_id: None,
            user_handle: None,
        }
    }

    #[test]
    fn a_copy_linked_by_another_account_says_whose_it_is() {
        let mut index = LinkIndex::default();
        index.insert(Entry { user_id: Some("u-ana".into()), user_handle: Some("ana".into()), ..entry("anas", 3, "h1") });
        index.insert(entry("gone", 1, "h1"));
        let rows = rows(&[], &HashSet::new(), &index, "http://lefa", Some("u-mira"), None, now(), &|_| true);
        let detail: Vec<(&str, &str)> = rows.iter().map(|r| (r.project.id.as_str(), r.detail.as_str())).collect();
        assert_eq!(detail, vec![("anas", "Linked by another account — @ana"), ("gone", "removed from LEFA, or no longer yours")]);
        assert!(rows.iter().all(|r| r.status == RemoteStatus::Unavailable), "neither is offered to sync");
        // Signed in as the account that linked it: the old words.
        let rows = rows_for(&index, Some("u-ana"));
        assert_eq!(rows[0].detail, "removed from LEFA, or no longer yours");
    }

    fn rows_for(index: &LinkIndex, user: Option<&str>) -> Vec<RemoteRow> {
        rows(&[], &HashSet::new(), index, "http://lefa", user, None, now(), &|_| true)
    }


    /// A day and two hours after the projects were last updated.
    fn now() -> u64 {
        iso_seconds("2026-11-29T05:00:00Z").unwrap()
    }

    #[test]
    fn each_status_from_the_server_and_this_machine() {
        let projects = vec![
            project("synced", Some(5), true),
            project("online", Some(2), true),
            project("changed", Some(5), true),
            project("behind", Some(3), true),
            project("both", Some(6), true),
            project("photos", None, false),
        ];
        let mut index = LinkIndex::default();
        index.insert(entry("synced", 5, "h1"));
        index.insert(entry("changed", 5, "h2"));
        index.insert(entry("behind", 2, "h1"));
        index.insert(entry("both", 5, "h2"));
        index.insert(entry("gone", 1, "h1"));
        let rows = rows(&projects, &HashSet::new(), &index, "http://lefa", None, None, now(), &|_| true);
        let status: Vec<(&str, RemoteStatus)> = rows.iter().map(|r| (r.project.id.as_str(), r.status)).collect();
        assert_eq!(
            status,
            vec![
                ("synced", RemoteStatus::Synced),
                ("online", RemoteStatus::OnlineOnly),
                ("changed", RemoteStatus::LocalChanges),
                ("behind", RemoteStatus::UpdateAvailable),
                ("both", RemoteStatus::Conflict),
                ("photos", RemoteStatus::PhotoProject),
                ("gone", RemoteStatus::Unavailable),
            ]
        );
        assert_eq!(rows[0].detail, "v5 · updated yesterday");
        assert_eq!(rows[2].detail, "since v5");
        assert_eq!(rows[3].detail, crate::i18n::native("v3 on LEFA · v2 on this Mac"));
        assert_eq!(rows[5].detail, "12 photos, no model");
        assert_eq!(rows[5].action(), LefaAction::Link { project: Some(projects[5].clone()) });
        assert_eq!(rows[1].action(), LefaAction::OpenRemote(projects[1].clone()));
    }

    #[test]
    fn a_copy_whose_file_is_gone_is_online_only() {
        let projects = vec![project("synced", Some(5), true)];
        let mut index = LinkIndex::default();
        index.insert(entry("synced", 5, "h1"));
        let rows = rows(&projects, &HashSet::new(), &index, "http://lefa", None, None, now(), &|_| false);
        assert_eq!(rows[0].status, RemoteStatus::OnlineOnly);
        assert_eq!(rows.len(), 1);
    }

    #[test]
    fn the_open_document_knows_about_its_unsaved_edits() {
        let projects = vec![project("synced", Some(5), true)];
        let mut index = LinkIndex::default();
        index.insert(entry("synced", 5, "h1"));
        let open = OpenDocument { project_id: "synced", state: LinkState::LocalChanges };
        let rows = rows(&projects, &HashSet::new(), &index, "http://lefa", None, Some(open), now(), &|_| true);
        assert_eq!(rows[0].status, RemoteStatus::LocalChanges);
    }

    #[test]
    fn iso_times_read_as_seconds() {
        assert_eq!(iso_seconds("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(iso_seconds("2026-11-29T03:00:00.000Z"), Some(1_795_921_200));
        assert_eq!(iso_seconds("2024-02-29T12:30:15+00:00"), Some(1_709_209_815));
        assert_eq!(iso_seconds(""), None);
        assert_eq!(iso_seconds("yesterday"), None);
    }

    #[test]
    fn a_title_makes_a_free_file_name() {
        assert_eq!(file_stem("Voltron"), "Voltron");
        assert_eq!(file_stem("a/b: c?"), "a-b- c-");
        assert_eq!(file_stem("  "), "LEFA project");
    }
}
