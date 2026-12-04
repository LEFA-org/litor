//! The exports to LEFA: photos from PHOTO (LF-17), the manual's PDF from
//! INSTRUCTIONS (LF-17b) and a Wanted list from the parts (LF-18).
//!
//! Each is a dialog over the workspace, opened by its `LefaAction`. The files
//! are made the way Litor already makes them — a shot rendered through
//! PHOTO's own render-to-file, the PDF the instructions export wrote — and
//! sent through [`litor_lefa::Jobs`], with the upload's progress in
//! `Lefa::activity` for the status bar.

use std::path::PathBuf;
use std::time::Duration;

use litor_lefa::{Client, Instructions, Job, Jobs, LefaError, MediaFile, MediaTarget, MediaUploaded, ProjectStatus, Wanted, WantedRequest};
use litor_model::PartInstanceId;

use super::wanted::{self, Scope, Tally};
use crate::app::LitorApp;
use crate::app::lefa::{Activity, LefaAction};
use crate::i18n::{plural, t, tf};
use crate::ui::lefa_feedback::{self as view, ManualAction, PartsAction, PhotosAction};

/// LEFA's limit for an instructions PDF.
pub const MANUAL_LIMIT: u64 = 50 * 1024 * 1024;
/// The most photos one upload takes.
pub const PHOTO_LIMIT: usize = 12;

/// The three dialogs, while they are up, and the last PDF exported.
#[derive(Default)]
pub struct Exports {
    pub photos: Option<Photos>,
    pub manual: Option<Manual>,
    pub parts: Option<Parts>,
    /// The instructions PDF last written here, its page count, and what it
    /// was made from.
    pub manual_pdf: Option<(PathBuf, usize, MadeFrom)>,
    /// The last time the model here was a LEFA revision unchanged.
    pub model_at: Option<ModelAt>,
    /// This LEFA makes no Wanted list without a project: Get parts needs a
    /// linked model, as it always did.
    pub no_unlinked_wanted: bool,
}

/// Add to LEFA, photos.
#[derive(Default)]
pub struct Photos {
    /// By shot index.
    pub selected: Vec<bool>,
    pub project: String,
    pub target: Option<MediaTarget>,
    job: Option<Job<MediaUploaded>>,
    pub error: Option<String>,
    pub done: Option<MediaUploaded>,
}

/// What an instructions PDF was made from, noted when its export started.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MadeFrom {
    /// The document it was exported from.
    pub doc: Option<litor_build::instructions::DocumentId>,
    /// The model's edit count then: any edit since is a model the PDF does
    /// not show.
    pub workspace: u64,
    /// The saved revision its pictures were frozen at, when they did not
    /// show the model as it was.
    pub frozen: Option<u64>,
    /// The LEFA project and revision the model was, unchanged, if it was one.
    pub lefa: Option<(String, u32)>,
}

/// The model here was this LEFA revision, unchanged, at this edit count.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelAt {
    pub project: String,
    pub revision: u32,
    pub workspace: u64,
    pub path: Option<PathBuf>,
}

/// Why a PDF about to go up is not of the model the project is at, if it
/// is not: made from a model that has changed here since, or from another
/// revision than the project's newest on LEFA, or from changes LEFA has not
/// had. `latest` is the project's newest revision, when it is known.
pub fn manual_mismatch(made: &MadeFrom, workspace_now: u64, project: &str, latest: Option<u32>) -> Option<String> {
    if let Some(rev) = made.frozen {
        return Some(tf("This PDF shows the model as it was at rev {n}, before the changes since.", &[("n", &rev)]));
    }
    if workspace_now != made.workspace {
        return Some(t("The model has changed on this Mac since this PDF was made.").to_owned());
    }
    let latest = latest?;
    match &made.lefa {
        Some((p, n)) if p == project => (*n != latest)
            .then(|| tf("This PDF was made from v{n}. The project on LEFA is at v{m} now.", &[("n", n), ("m", &latest)])),
        _ => Some(tf("This PDF was made from changes LEFA does not have. The project on LEFA is at v{m}.", &[("m", &latest)])),
    }
}

/// Add to LEFA, the manual.
#[derive(Default)]
pub struct Manual {
    pub project: String,
    job: Option<Job<Instructions>>,
    pub error: Option<String>,
    pub done: Option<Instructions>,
}

/// Get parts on LEFA.
#[derive(Default)]
pub struct Parts {
    pub scope: Scope,
    job: Option<Job<Wanted>>,
    /// The list on its way is one with no project.
    unlinked: bool,
    pub error: Option<String>,
}

/// What the status bar says while an upload of ours runs; ours is the one
/// with this label, so a sync's is never cleared from here.
fn activity(label: String, progress: Option<f32>) -> Activity {
    Activity { label, progress, ..Activity::default() }
}

impl LitorApp {
    /// `LefaAction::ExportPhotos`: Add to LEFA with PHOTO's shots.
    pub(crate) fn lefa_export_photos(&mut self) {
        if !self.lefa_require_connection() {
            return;
        }
        let project = self.feedback_project().or_else(|| self.lefa.projects().and_then(|p| p.first()).map(|p| p.id.clone())).unwrap_or_default();
        // The hero shot is ticked to start with; else the shot being worked
        // on; else the first.
        let n = self.shots.len();
        let first = litor_photo::hero_of(&self.shots).or(self.photo_draft.current.filter(|i| *i < n)).unwrap_or(0);
        let selected = (0..n).map(|i| i == first).collect();
        self.lefa_feedback.exports.photos = Some(Photos { selected, project, target: Some(MediaTarget::Gallery), ..Photos::default() });
    }

    /// `LefaAction::ExportManual`: Add to LEFA with the PDF just exported.
    pub(crate) fn lefa_export_manual(&mut self) {
        if !self.lefa_require_connection() {
            return;
        }
        if self.lefa_feedback.exports.manual_pdf.as_ref().is_none_or(|(p, _, _)| !p.exists()) {
            self.status = t("Export the manual as a PDF first (Export… in INSTRUCTIONS), then add it to LEFA.").into();
            return;
        }
        let project = self.feedback_project().or_else(|| self.lefa.projects().and_then(|p| p.first()).map(|p| p.id.clone())).unwrap_or_default();
        self.lefa_feedback.exports.manual = Some(Manual { project, ..Manual::default() });
    }

    /// `LefaAction::GetParts`: a Wanted list from the parts, on LEFA.
    pub(crate) fn lefa_get_parts(&mut self) {
        if !self.lefa_require_connection() {
            return;
        }
        self.lefa_feedback.exports.parts = Some(Parts::default());
    }

    /// INSTRUCTIONS wrote a PDF: it is the one Add to LEFA offers.
    pub(crate) fn lefa_note_manual(&mut self, path: &std::path::Path, pages: usize, made: MadeFrom) {
        self.lefa_feedback.exports.manual_pdf = Some((path.to_path_buf(), pages, made));
    }

    /// What a PDF exported now from this document is made from: the model
    /// at this edit, and the LEFA revision it is, if it is one unchanged.
    pub(crate) fn lefa_made_from(&self, doc: litor_build::instructions::DocumentId, frozen: Option<u64>) -> MadeFrom {
        let workspace = self.workspace.revision();
        let lefa = self
            .lefa_feedback
            .exports
            .model_at
            .as_ref()
            .filter(|m| m.workspace == workspace && m.path == self.document)
            .map(|m| (m.project.clone(), m.revision));
        MadeFrom { doc: Some(doc), workspace, frozen, lefa }
    }

    /// Every frame: while the model is the linked project's revision,
    /// unchanged, note which and at what edit, for a PDF exported later to
    /// say what it was made from.
    pub(crate) fn lefa_note_model(&mut self) {
        if self.lefa_link_state() != litor_lefa::LinkState::Synced {
            return;
        }
        let Some(link) = self.lefa_link.as_ref() else { return };
        let Some(revision) = link.base_revision else { return };
        let at = ModelAt { project: link.project_id.clone(), revision, workspace: self.workspace.revision(), path: self.document.clone() };
        if self.lefa_feedback.exports.model_at.as_ref() != Some(&at) {
            self.lefa_feedback.exports.model_at = Some(at);
        }
    }

    /// The revision the model is, when it is one: synced, nothing changed.
    fn synced_version(&self) -> Option<u32> {
        let link = self.lefa_link.as_ref()?;
        (self.lefa_link_state() == litor_lefa::LinkState::Synced).then_some(link.base_revision).flatten()
    }

    /// The account's projects, as `(id, title)`.
    fn export_projects(&self) -> Vec<(String, String)> {
        self.lefa.projects().map(|all| all.iter().map(|p| (p.id.clone(), p.title.clone())).collect()).unwrap_or_default()
    }

    /// The dialogs, and the jobs behind them.
    pub(crate) fn lefa_export_windows(&mut self, ctx: &egui::Context) {
        self.photos_window(ctx);
        self.manual_window(ctx);
        self.parts_window(ctx);
    }

    // -- photos ----------------------------------------------------------------

    fn photos_window(&mut self, ctx: &egui::Context) {
        let Some(mut photos) = self.lefa_feedback.exports.photos.take() else { return };
        photos.selected.resize(self.shots.len(), false);
        let title = self.export_title(&photos.project);
        // What finished.
        if let Some(job) = &mut photos.job {
            let fraction = job.progress().fraction();
            match job.poll() {
                None => {
                    self.set_activity(tf("Uploading photos to {name}", &[("name", &title)]), fraction);
                    ctx.request_repaint_after(Duration::from_millis(100));
                }
                Some(result) => {
                    photos.job = None;
                    self.clear_activity();
                    match result {
                        Ok(done) => {
                            self.status = plural(done.media.len(), "{n} photo added to LEFA.", "{n} photos added to LEFA.");
                            photos.done = Some(done);
                        }
                        Err(e) => {
                            self.lefa.note_error(&e);
                            photos.error = Some(tf("The photos were not uploaded — {e}", &[("e", &crate::app::reasons::lefa(&e))]));
                        }
                    }
                }
            }
        }
        let busy = photos.job.is_some();
        let picked = photos.selected.iter().filter(|s| **s).count();
        let info = &self.photo_draft.info.shots;
        let thumbs: Vec<view::Thumb> = self
            .shots
            .iter()
            .enumerate()
            .map(|(i, shot)| {
                let (w, h) = shot.scene.export_resolution();
                view::Thumb {
                    name: shot.name.clone(),
                    meta: format!("{w} × {h} · {}", shot.scene.export_format.label()),
                    texture: info.get(i).and_then(|s| s.thumb),
                    selected: photos.selected.get(i).copied().unwrap_or(false),
                }
            })
            .collect();
        // About a byte a pixel, as PNG.
        let bytes: u64 = self
            .shots
            .iter()
            .zip(&photos.selected)
            .filter(|(_, on)| **on)
            .map(|(s, _)| {
                let (w, h) = s.scene.export_resolution();
                u64::from(w) * u64::from(h)
            })
            .sum();
        let public = self
            .lefa
            .projects()
            .and_then(|all| all.iter().find(|p| p.id == photos.project))
            .filter(|p| p.status == ProjectStatus::Published && photos.target != Some(MediaTarget::PostDraft))
            .map(|p| tf("{name} is public. The gallery changes for everyone when you upload.", &[("name", &p.title)]));
        let mut error = photos.error.clone();
        if picked > PHOTO_LIMIT && error.is_none() {
            error = Some(tf("LEFA takes up to {n} photos at a time.", &[("n", &PHOTO_LIMIT)]));
        }
        let shown = view::PhotosView {
            under: tf("{name} · rendered shots from PHOTO", &[("name", &self.feedback_name(self.feedback_project().as_deref()))]),
            thumbs,
            projects: self.export_projects(),
            project: photos.project.clone(),
            target: photos.target,
            public,
            footer: tf("Full-size {format} · about {size}", &[
                ("format", &self.scene.export_format.label()),
                ("size", &crate::ui::instructions_print::bytes(bytes)),
            ]),
            busy,
            progress: photos.job.as_ref().and_then(|j| j.progress().fraction()),
            error,
            done: photos.done.as_ref().map(|d| plural(d.media.len(), "{n} photo is on LEFA.", "{n} photos are on LEFA.")),
        };
        let keep = match view::photos_dialog(ctx, &shown) {
            Some(PhotosAction::Toggle(i)) => {
                if let Some(on) = photos.selected.get_mut(i) {
                    *on = !*on;
                }
                photos.error = None;
                true
            }
            Some(PhotosAction::Project(id)) => {
                photos.project = id;
                true
            }
            Some(PhotosAction::Target(target)) => {
                photos.target = Some(target);
                true
            }
            Some(PhotosAction::Upload) => {
                if picked <= PHOTO_LIMIT {
                    self.start_photos(&mut photos);
                }
                true
            }
            Some(PhotosAction::View) => {
                let url = photos.done.as_ref().and_then(|d| d.post.as_ref().map(|p| p.url.clone()).or_else(|| d.media.first().map(|_| format!("/projects/{}", photos.project))));
                if let Some(url) = url {
                    self.lefa_open_web(&url);
                }
                false
            }
            Some(PhotosAction::Cancel) => {
                if let Some(job) = &photos.job {
                    job.cancel();
                    self.clear_activity();
                }
                false
            }
            None => true,
        };
        if keep {
            self.lefa_feedback.exports.photos = Some(photos);
        }
    }

    /// Render the ticked shots through PHOTO's own render-to-file, then send
    /// them up.
    fn start_photos(&mut self, photos: &mut Photos) {
        let (Some(client), Some(target)) = (self.lefa.client(), photos.target) else { return };
        let dir = std::env::temp_dir().join(format!("litor-lefa-photos-{}", std::process::id()));
        if let Err(e) = std::fs::create_dir_all(&dir) {
            photos.error = Some(tf("Cannot write to {path} — {e}", &[("path", &dir.display()), ("e", &e)]));
            return;
        }
        let mut files = Vec::new();
        for i in upload_order(&photos.selected, litor_photo::hero_of(&self.shots), target) {
            let Some(shot) = self.shots.get(i) else { continue };
            let ext = shot.scene.export_format.extension();
            let name = format!("{}.{ext}", file_safe(&shot.name, i));
            let path = dir.join(&name);
            let made = self.render_shot(shot, &path).and_then(|()| std::fs::read(&path).map_err(|e| e.to_string()));
            let _ = std::fs::remove_file(&path);
            match made {
                Ok(bytes) => files.push(MediaFile::new(name, bytes)),
                Err(e) => {
                    photos.error = Some(tf("{shot} could not be rendered — {e}", &[("shot", &shot.name), ("e", &e)]));
                    return;
                }
            }
        }
        if files.is_empty() {
            return;
        }
        photos.error = None;
        let project = photos.project.clone();
        let jobs = self.lefa.jobs().clone();
        photos.job = Some(upload_photos(&jobs, client, project, files, target));
        let title = self.export_title(&photos.project);
        self.set_activity(tf("Uploading photos to {name}", &[("name", &title)]), Some(0.0));
    }

    // -- the manual ------------------------------------------------------------

    fn manual_window(&mut self, ctx: &egui::Context) {
        let Some(mut manual) = self.lefa_feedback.exports.manual.take() else { return };
        let Some((path, pages, made)) = self.lefa_feedback.exports.manual_pdf.clone() else { return };
        let title = self.export_title(&manual.project);
        if let Some(job) = &mut manual.job {
            let fraction = job.progress().fraction();
            match job.poll() {
                None => {
                    self.set_activity(tf("Uploading the manual to {name}", &[("name", &title)]), fraction);
                    ctx.request_repaint_after(Duration::from_millis(100));
                }
                Some(result) => {
                    manual.job = None;
                    self.clear_activity();
                    match result {
                        Ok(done) => {
                            self.status = t("The manual is on LEFA.").into();
                            manual.done = Some(done);
                        }
                        Err(e) => {
                            self.lefa.note_error(&e);
                            manual.error = Some(tf("The manual was not uploaded — {e}", &[("e", &crate::app::reasons::lefa(&e))]));
                        }
                    }
                }
            }
        }
        let size = std::fs::metadata(&path).map_or(0, |m| m.len());
        let shown = view::ManualView {
            under: tf("{name} · exported instructions", &[("name", &self.feedback_name(self.feedback_project().as_deref()))]),
            file: path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
            pages: plural(pages, "{n} page", "{n} pages"),
            projects: self.export_projects(),
            project: manual.project.clone(),
            footer: tf("PDF · about {size}", &[("size", &crate::ui::instructions_print::bytes(size))]),
            too_big: (size > MANUAL_LIMIT).then(|| t("This PDF is over LEFA's 50 MB limit. Export it at a lower quality, then try again.").to_owned()),
            mismatch: manual_mismatch(&made, self.workspace.revision(), &manual.project, self.lefa.latest_for(&manual.project)),
            busy: manual.job.is_some(),
            progress: manual.job.as_ref().and_then(|j| j.progress().fraction()),
            error: manual.error.clone(),
            done: manual.done.as_ref().map(|_| t("The manual on LEFA is this one now.").to_owned()),
        };
        let keep = match view::manual_dialog(ctx, &shown) {
            Some(ManualAction::Project(id)) => {
                manual.project = id;
                true
            }
            Some(ManualAction::Upload) => {
                if let Some(client) = self.lefa.client()
                    && size <= MANUAL_LIMIT
                {
                    let project = manual.project.clone();
                    let jobs = self.lefa.jobs().clone();
                    manual.error = None;
                    manual.job = Some(upload_manual(&jobs, client, project, path));
                    self.set_activity(tf("Uploading the manual to {name}", &[("name", &title)]), Some(0.0));
                }
                true
            }
            Some(ManualAction::View) => {
                if let Some(done) = &manual.done {
                    let url = done.url.clone();
                    self.lefa_open_web(&url);
                }
                false
            }
            Some(ManualAction::Cancel) => {
                if let Some(job) = &manual.job {
                    job.cancel();
                    self.clear_activity();
                }
                false
            }
            Some(ManualAction::ExportAgain) => {
                self.manual_export_again(made.doc);
                false
            }
            None => true,
        };
        if keep {
            self.lefa_feedback.exports.manual = Some(manual);
        }
    }

    // -- get parts -------------------------------------------------------------

    /// The submodel Current submodel means: the one being built into, else
    /// the selected part's.
    pub(crate) fn parts_submodel(&self) -> Option<litor_model::SubmodelId> {
        let model = self.workspace.model();
        self.active_submodel
            .or_else(|| self.selection.primary().and_then(|id| model.get(id)).map(|p| p.submodel))
            .filter(|s| *s != litor_model::SubmodelId::ROOT)
    }

    /// What each scope would take, as words after its radio — "2,317 parts",
    /// "1 part · Brick 2 x 4", "Chest" — or `None` when it takes nothing:
    /// All, Selected, Submodel. Get parts and Export's parts lists both ask.
    pub(crate) fn parts_scope_words(&self) -> [Option<String>; 3] {
        let model = self.workspace.model();
        let all = model.len();
        let selected: Vec<PartInstanceId> = self.selection.iter().filter(|id| model.get(*id).is_some()).collect();
        let selected_words = match selected.as_slice() {
            [] => None,
            [one] => model.get(*one).map(|p| format!("{} · {}", plural(1, "{n} part", "{n} parts"), self.catalog.description(p.part))),
            many => Some(plural(many.len(), "{n} part", "{n} parts")),
        };
        let submodel = self.parts_submodel().and_then(|s| model.submodel(s)).map(|s| s.name.clone());
        [(all > 0).then(|| plural(all, "{n} part", "{n} parts")), selected_words, submodel]
    }

    /// The Wanted list's lines for a scope.
    pub(crate) fn wanted_lines_raw(&self, scope: Scope) -> Option<Vec<litor_lefa::WantedLine>> {
        let selection: Vec<PartInstanceId> = self.selection.iter().collect();
        let parts = wanted::scoped(self.workspace.model(), scope, &selection, self.parts_submodel())?;
        Some(wanted::lines(parts.iter().map(|p| (self.catalog.designation(p.part), p.color))))
    }

    fn parts_window(&mut self, ctx: &egui::Context) {
        let Some(mut parts) = self.lefa_feedback.exports.parts.take() else { return };
        if let Some(job) = &mut parts.job {
            match job.poll() {
                None => ctx.request_repaint_after(Duration::from_millis(100)),
                Some(Ok(wanted)) => {
                    self.lefa_open_web(&wanted.url);
                    self.status = t("The parts list is open on LEFA.").into();
                    return;
                }
                // This LEFA has no list without a project: offer Link, as before.
                Some(Err(e)) if parts.unlinked && e.is_unsupported() => {
                    parts.job = None;
                    self.lefa_feedback.exports.no_unlinked_wanted = true;
                }
                Some(Err(e)) => {
                    parts.job = None;
                    self.lefa.note_error(&e);
                    parts.error = Some(tf("The list was not made — {e}", &[("e", &crate::app::reasons::lefa(&e))]));
                }
            }
        }
        let [all, selected_words, submodel] = self.parts_scope_words();
        // A scope that can no longer take anything falls back to all.
        if (parts.scope == Scope::Selected && selected_words.is_none()) || (parts.scope == Scope::Submodel && submodel.is_none()) {
            parts.scope = Scope::All;
        }
        let tally = self.wanted_lines(parts.scope).map(|l| Tally::of(&l)).unwrap_or_default();
        let project = self.feedback_project();
        let shown = view::PartsView {
            under: tf("{name} · this Mac", &[("name", &self.feedback_name(project.as_deref()))]),
            tally,
            scope: parts.scope,
            all,
            selected: selected_words,
            submodel,
            linked: project.is_some(),
            unlinked_ok: !self.lefa_feedback.exports.no_unlinked_wanted,
            busy: parts.job.is_some(),
            error: parts.error.clone(),
        };
        // The web check's question was just answered: go on with the answer.
        let asked = if self.parts_list.web.take_resume_parts() { Some(PartsAction::Continue) } else { view::parts_dialog(ctx, &shown) };
        let keep = match asked {
            Some(PartsAction::Scope(scope)) => {
                parts.scope = scope;
                true
            }
            Some(PartsAction::Continue) => {
                // The web check may flag lines of the list: ask before it goes.
                if self.web_wanted_gate(crate::app::part_checks::Target::GetParts(parts.scope)) {
                    self.lefa_feedback.exports.parts = Some(parts);
                    return;
                }
                match (self.lefa.client(), project, self.wanted_lines(parts.scope)) {
                    (Some(client), Some(project), Some(lines)) => {
                        let request = WantedRequest { name: None, revision: self.synced_version(), lines };
                        let jobs = self.lefa.jobs().clone();
                        parts.error = None;
                        parts.unlinked = false;
                        parts.job = Some(jobs.run(move |_| client.create_wanted(&project, &request)));
                    }
                    // Not on LEFA: a list of the account's own, on no project.
                    (Some(client), None, Some(lines)) if !self.lefa_feedback.exports.no_unlinked_wanted => {
                        let name = self.document_name().map(|n| format!("{n} — parts"));
                        let request = WantedRequest { name, revision: None, lines };
                        let jobs = self.lefa.jobs().clone();
                        parts.error = None;
                        parts.unlinked = true;
                        parts.job = Some(jobs.run(move |_| client.create_wanted_unlinked(&request)));
                    }
                    (None, ..) => {
                        self.lefa_require_connection();
                    }
                    _ => {}
                }
                self.parts_list.web.decided = None;
                true
            }
            Some(PartsAction::Link) => {
                self.lefa.request(LefaAction::Link { project: None });
                false
            }
            Some(PartsAction::Cancel) => false,
            None => true,
        };
        if keep {
            self.lefa_feedback.exports.parts = Some(parts);
        }
    }

    // -- shared ----------------------------------------------------------------

    fn export_title(&self, project: &str) -> String {
        self.lefa
            .projects()
            .and_then(|all| all.iter().find(|p| p.id == project))
            .map(|p| p.title.clone())
            .unwrap_or_else(|| self.feedback_name(Some(project)))
    }

    /// Show an upload of ours in the status bar, unless a sync has it.
    fn set_activity(&mut self, label: String, progress: Option<f32>) {
        let ours = self.lefa_feedback.exports_activity.as_deref();
        let free = match &self.lefa.activity {
            None => true,
            Some(a) => ours == Some(a.label.as_str()),
        };
        if free {
            self.lefa.activity = Some(activity(label.clone(), progress));
            self.lefa_feedback.exports_activity = Some(label);
        }
    }

    fn clear_activity(&mut self) {
        if let Some(label) = self.lefa_feedback.exports_activity.take()
            && self.lefa.activity.as_ref().is_some_and(|a| a.label == label)
        {
            self.lefa.activity = None;
        }
    }
}

/// Photos up to a project, in the background, counting the bytes sent.
pub fn upload_photos(jobs: &Jobs, client: Client, project: String, files: Vec<MediaFile>, to: MediaTarget) -> Job<MediaUploaded> {
    jobs.run(move |progress| client.upload_media_tracked(&project, &files, to, progress))
}

/// The manual's PDF up to a project, read from where the export wrote it.
/// One over LEFA's limit is refused here, before a byte is sent. It becomes
/// the project's one instructions PDF, whatever revision it was made from.
pub fn upload_manual(jobs: &Jobs, client: Client, project: String, path: PathBuf) -> Job<Instructions> {
    jobs.run(move |progress| {
        let pdf = std::fs::read(&path).map_err(|e| LefaError::Local { message: crate::app::reasons::io(&e) })?;
        if pdf.len() as u64 > MANUAL_LIMIT {
            return Err(LefaError::Local { message: t("the PDF is over 50 MB, the most LEFA takes").to_owned() });
        }
        client.put_instructions_tracked(&project, &pdf, progress)
    })
}

/// The ticked shots, in the order they go up. LEFA makes the first photo of
/// a cover upload the cover, so the hero shot, when it is ticked, goes first
/// there; elsewhere they keep the shot list's order.
pub fn upload_order(selected: &[bool], hero: Option<usize>, target: MediaTarget) -> Vec<usize> {
    let mut order: Vec<usize> = (0..selected.len()).filter(|i| selected[*i]).collect();
    if target == MediaTarget::Cover
        && let Some(at) = hero.and_then(|h| order.iter().position(|i| *i == h))
    {
        let hero = order.remove(at);
        order.insert(0, hero);
    }
    order
}

/// A shot's name as a file name.
fn file_safe(name: &str, index: usize) -> String {
    let clean: String = name.chars().map(|c| if c.is_alphanumeric() || c == ' ' || c == '-' { c } else { '_' }).collect();
    let clean = clean.trim();
    if clean.is_empty() { format!("shot-{}", index + 1) } else { clean.to_owned() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::lefa::mock::{Mock, Reply, field};
    use serde_json::json;

    fn client(mock: &Mock) -> Client {
        Client::new(&mock.base, Some("lefa_good".into()))
    }

    #[test]
    fn the_hero_shot_is_the_cover_when_it_goes_up() {
        let ticked = [true, false, true, true];
        // Cover: the hero first, the rest in the list's order.
        assert_eq!(upload_order(&ticked, Some(2), MediaTarget::Cover), [2, 0, 3]);
        // Not ticked, or no hero: the list's order, and the first is the cover.
        assert_eq!(upload_order(&ticked, Some(1), MediaTarget::Cover), [0, 2, 3]);
        assert_eq!(upload_order(&ticked, None, MediaTarget::Cover), [0, 2, 3]);
        // The gallery and a draft keep the list's order.
        assert_eq!(upload_order(&ticked, Some(2), MediaTarget::Gallery), [0, 2, 3]);
        assert_eq!(upload_order(&ticked, Some(3), MediaTarget::PostDraft), [0, 2, 3]);
    }

    #[test]
    fn photos_go_up_with_where_they_go_and_count_their_bytes() {
        let mock = Mock::start(|_| Reply::json(201, json!({ "media": [{ "id": "m1", "url": "/files/m1.png" }], "post": { "id": "p9", "url": "/studio/posts/p9" } })));
        let files = vec![MediaFile::new("Hero.png", vec![0x89, b'P', b'N', b'G']), MediaFile::new("Front.webp", b"RIFF".to_vec())];
        let job = upload_photos(&Jobs::new(), client(&mock), "p1".into(), files, MediaTarget::PostDraft);
        let progress = job.progress().clone();
        let done = job.wait().expect("uploaded");
        assert_eq!(done.post.map(|p| p.url).as_deref(), Some("/studio/posts/p9"));
        assert_eq!(progress.fraction(), Some(1.0), "every byte counted");
        let r = mock.only();
        assert_eq!((r.method.as_str(), r.target.as_str()), ("POST", "/api/litor/v1/projects/p1/media"));
        assert_eq!(r.bearer(), Some("lefa_good"));
        let form = r.form();
        assert_eq!(field(&form, "to").unwrap().text(), "post_draft");
        let names: Vec<_> = form.iter().filter(|p| p.name == "files").map(|p| (p.file_name.clone().unwrap(), p.content_type.clone().unwrap())).collect();
        assert_eq!(names, [("Hero.png".to_owned(), "image/png".to_owned()), ("Front.webp".to_owned(), "image/webp".to_owned())]);
    }

    #[test]
    fn the_manual_goes_up_from_the_exported_file() {
        let mock = Mock::start(|_| Reply::json(200, json!({ "instructions": { "id": "i1", "url": "/files/i1.pdf", "bytes": 9 } })));
        let dir = std::env::temp_dir().join(format!("litor-lefa-manual-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("Voltron - Full build.pdf");
        std::fs::write(&path, b"%PDF-1.7 x").unwrap();
        let done = upload_manual(&Jobs::new(), client(&mock), "p1".into(), path.clone()).wait().expect("uploaded");
        assert_eq!(done.url, "/files/i1.pdf");
        let r = mock.only();
        assert_eq!((r.method.as_str(), r.target.as_str()), ("PUT", "/api/litor/v1/projects/p1/instructions"));
        let form = r.form();
        assert_eq!(field(&form, "file").unwrap().body, b"%PDF-1.7 x");
        assert_eq!(field(&form, "file").unwrap().content_type.as_deref(), Some("application/pdf"));
        assert!(field(&form, "revision").is_none(), "LEFA keeps one PDF per project; no revision is claimed for it");

        // A file gone since the export is said, and nothing is sent.
        let _ = std::fs::remove_file(&path);
        let gone = upload_manual(&Jobs::new(), client(&mock), "p1".into(), path).wait();
        assert!(matches!(gone, Err(LefaError::Local { .. })), "{gone:?}");
        assert_eq!(mock.requests().len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// LITOR-08-11: a PDF made from another revision than the project's
    /// newest says so before it goes up — and still goes up when asked.
    #[test]
    fn a_manual_from_another_revision_says_so_before_it_goes_up() {
        let mock = Mock::start(|r| match (r.method.as_str(), r.target.as_str()) {
            ("GET", t) if t.ends_with("/projects/p1") => Reply::json(
                200,
                json!({ "project": { "id": "p1", "title": "Voltron", "latestRevision": { "number": 7, "status": "ready" } } }),
            ),
            ("PUT", _) => Reply::json(200, json!({ "instructions": { "id": "i1", "url": "/files/i1.pdf", "bytes": 10 } })),
            _ => Reply::error(404, "no"),
        });
        let latest = client(&mock).project("p1").expect("the project").latest_revision.map(|r| r.number);
        assert_eq!(latest, Some(7));
        let from = |lefa: Option<(&str, u32)>| MadeFrom {
            doc: None,
            workspace: 3,
            frozen: None,
            lefa: lefa.map(|(p, n)| (p.to_owned(), n)),
        };

        // Made from v6, the project at v7.
        let six = from(Some(("p1", 6)));
        assert_eq!(
            manual_mismatch(&six, 3, "p1", latest).as_deref(),
            Some("This PDF was made from v6. The project on LEFA is at v7 now.")
        );
        // Made from v7: nothing to say.
        assert_eq!(manual_mismatch(&from(Some(("p1", 7))), 3, "p1", latest), None);
        // The model edited here since the export, whatever it was made from.
        // "this Mac" reads "this PC" on Windows.
        assert_eq!(
            manual_mismatch(&from(Some(("p1", 7))), 4, "p1", latest).as_deref(),
            Some(&*crate::i18n::native("The model has changed on this Mac since this PDF was made."))
        );
        // Made from changes never synced, or for another project.
        let unsynced = "This PDF was made from changes LEFA does not have. The project on LEFA is at v7.";
        assert_eq!(manual_mismatch(&from(None), 3, "p1", latest).as_deref(), Some(unsynced));
        assert_eq!(manual_mismatch(&from(Some(("p2", 7))), 3, "p1", latest).as_deref(), Some(unsynced));
        // Pictures frozen at an older revision show the model as it was.
        let frozen = MadeFrom { frozen: Some(12), ..from(Some(("p1", 7))) };
        assert_eq!(
            manual_mismatch(&frozen, 3, "p1", latest).as_deref(),
            Some("This PDF shows the model as it was at rev 12, before the changes since.")
        );
        // A project with no revision yet has nothing to differ from.
        assert_eq!(manual_mismatch(&from(None), 3, "p1", None), None);

        // Said, not refused: the PDF goes up all the same.
        let dir = std::env::temp_dir().join(format!("litor-lefa-mismatch-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("Voltron - Full build.pdf");
        std::fs::write(&path, b"%PDF-1.7 y").unwrap();
        let done = upload_manual(&Jobs::new(), client(&mock), "p1".into(), path).wait().expect("uploaded");
        assert_eq!(done.url, "/files/i1.pdf");
        assert_eq!(mock.requests().iter().filter(|r| r.method == "PUT").count(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_refused_upload_is_the_servers_sentence() {
        let mock = Mock::start(|_| Reply::error(413, "Each image must be 20 MB or less"));
        let files = vec![MediaFile::new("Hero.png", vec![0; 16])];
        let e = upload_photos(&Jobs::new(), client(&mock), "p1".into(), files, MediaTarget::Gallery).wait().unwrap_err();
        assert_eq!(e.status(), Some(413));
        assert_eq!(e.message(), "Each image must be 20 MB or less");
    }
}
