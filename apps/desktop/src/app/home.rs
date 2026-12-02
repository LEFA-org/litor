//! Home, as the app runs it: when it shows, what it is drawn from, and what
//! its buttons do. The drawing is `ui/home.rs`.
//!
//! Home stands in front of the workspace — the rail, the docks, the viewport
//! and the status bar — whenever there is no model to work on: at launch,
//! after the last model is closed, and when File, Home asks for it. Opening,
//! creating or importing anything leaves it for BUILD.
//!
//! It replaces two things that used to interrupt the first minute: the
//! Getting started card, and the modal that offered a crashed session back.
//! The recovery offer is a card on Home now, and stays until it is answered.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::command::Command;
use super::{LitorApp, Pending, Tab};
use crate::i18n::{plural, t, tf};
use crate::storage::{self, Reach, RecentFiles, Touch};
use crate::ui::home::{self as page, Action};

/// What Home keeps while the app runs.
pub(super) struct Home {
    recent: RecentFiles,
    draft: page::Draft,
    /// Whether each recent file can be opened, asked of the disk now and
    /// then rather than every frame.
    reach: Vec<Reach>,
    /// Recent files in a folder macOS guards (Documents, Desktop, Downloads,
    /// iCloud, drives) that the person has opened or asked after. The rest
    /// are not looked at — an `open` of one asks "Litor would like to access
    /// files in your Documents folder" — and are listed as ready, which the
    /// click that opens one finds out for itself.
    reached: std::collections::HashSet<String>,
    checked: Option<Instant>,
    /// The model still open behind Home, when File, Home was used with one.
    back_to: Option<String>,
    /// Something asked for before the part library had been read. A model
    /// opened against the stand-in library would resolve its parts wrongly,
    /// so it waits — a second or two, once, at launch.
    queued: Option<Action>,
    /// The model file the open project was imported from, until it is saved
    /// as a project — so its row can say where it came from.
    pub(super) imported: Option<PathBuf>,
}

impl Home {
    pub(super) fn load() -> Self {
        Self {
            recent: RecentFiles::load(),
            draft: page::Draft::default(),
            reach: Vec::new(),
            reached: std::collections::HashSet::new(),
            checked: None,
            back_to: None,
            queued: None,
            imported: None,
        }
    }
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// "12 minutes", "2 hours", "3 days".
fn span(secs: u64) -> String {
    match secs {
        0..60 => t("moments").to_owned(),
        60..3_600 => plural((secs / 60) as usize, "{n} minute", "{n} minutes"),
        3_600..86_400 => plural((secs / 3_600) as usize, "{n} hour", "{n} hours"),
        _ => plural((secs / 86_400) as usize, "{n} day", "{n} days"),
    }
}

/// When a file was last written, in seconds since the epoch.
fn modified(path: &Path) -> Option<u64> {
    storage::note_probe(path);
    let time = std::fs::metadata(path).ok()?.modified().ok()?;
    Some(time.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs())
}

/// The user guide: `docs/user` in the repository, read on GitHub.
pub const USER_GUIDE_URL: &str = "https://github.com/LEFA-org/litor/tree/main/docs/user";

impl LitorApp {
    /// Help › User guide and Home's Docs: the guide, in the browser.
    pub(super) fn open_user_guide(&mut self) {
        if let Err(e) = crate::reveal::open(USER_GUIDE_URL) {
            self.status = tf("Could not open the browser — {e}", &[("e", &e)]);
        }
    }

    // -- when Home shows -----------------------------------------------------

    /// File, Home: show Home, with a way back to the model if one is open.
    pub(super) fn open_home(&mut self) {
        if self.home_open {
            return;
        }
        self.home_open = true;
        self.home.back_to = (!self.workspace.model().is_empty() || self.document.is_some()).then(|| {
            self.document
                .as_ref()
                .and_then(|p| p.file_stem())
                .map_or_else(|| t("the model").to_owned(), |n| n.to_string_lossy().into_owned())
        });
        self.home.checked = None;
    }

    /// Close the model and go Home — the last document closed.
    pub(super) fn close_document(&mut self) {
        self.new_document();
        self.status = t("Closed.").into();
        self.open_home();
        self.home.back_to = None;
    }

    /// Home's LEFA page.
    pub(super) fn home_show_lefa(&mut self) {
        self.home.draft.page = page::Page::Lefa;
    }

    /// Back to the workspace.
    pub(super) fn leave_home(&mut self) {
        if !self.home_open {
            return;
        }
        self.home_open = false;
        self.home.back_to = None;
        self.home.queued = None;
        // Home has been seen; the next one is the ordinary one.
        self.settings.general.seen_welcome = true;
    }

    /// **The hook every load calls when it succeeds.** A model is open, so
    /// Home steps aside for BUILD, and a file joins Recent.
    pub(super) fn loaded(&mut self, path: Option<&Path>, touch: Touch) {
        if self.home_open {
            self.leave_home();
            self.tab = Tab::Build;
        }
        self.lefa_loaded(path);
        self.forget_look();
        self.home.imported = match touch {
            Touch::Imported => path.map(Path::to_path_buf),
            _ => None,
        };
        if let Some(path) = path {
            self.home.recent.touch(path, touch, now());
            self.save_recent();
        }
    }

    /// The hook a save calls when it succeeds.
    pub(super) fn remember_saved(&mut self, path: &Path) {
        self.home.recent.touch(path, Touch::Saved, now());
        if let Some(from) = self.home.imported.take() {
            self.home.recent.set_imported_from(path, &from);
        }
        self.save_recent();
    }

    fn save_recent(&mut self) {
        self.home.checked = None;
        if let Err(e) = self.home.recent.save() {
            self.status = tf("Recent files not saved — {e}", &[("e", &e)]);
        }
    }

    /// Whether a command stops at Home rather than reaching the workspace
    /// behind it. Undo, Delete and the rest would change a model nobody can
    /// see; the ways into a model wait for the part library like the cards.
    pub(super) fn home_intercepts(&mut self, command: Command) -> bool {
        if !self.home_open {
            return false;
        }
        match command {
            Command::NewDocument => self.home_act(Action::New, None),
            Command::Open => self.home_act(Action::Open, None),
            Command::Import => self.home_act(Action::Import, None),
            Command::Mode(_) if self.home.back_to.is_some() => {
                self.leave_home();
                return false;
            }
            // The model behind Home can still be saved from here.
            Command::Save | Command::SaveAs if self.home.back_to.is_some() => return false,
            Command::Preferences | Command::Palette | Command::KeyboardHelp | Command::Diagnostics | Command::ConnectLefa => {
                return false;
            }
            _ => {}
        }
        true
    }

    // -- drawing -------------------------------------------------------------

    /// Draw Home over everything below the top bar, and do what it asks.
    pub(super) fn home(&mut self, ui: &mut egui::Ui) {
        if self.loading.is_none()
            && let Some(action) = self.home.queued.take()
        {
            self.home_act(action, Some(ui.ctx()));
        }
        if self.home.back_to.is_some() && ui.ctx().input(|i| i.key_pressed(egui::Key::Escape)) {
            self.leave_home();
            return;
        }

        let stale = self.home.checked.is_none_or(|t| t.elapsed() > Duration::from_secs(3))
            || self.home.reach.len() != self.home.recent.files.len();
        if stale {
            self.home.reach = self
                .home
                .recent
                .files
                .iter()
                .map(|f| {
                    let guarded = storage::is_protected(Path::new(&f.path)) && !self.home.reached.contains(&f.path);
                    if guarded { Reach::Ready } else { storage::reach(Path::new(&f.path)) }
                })
                .collect();
            self.home.checked = Some(Instant::now());
        }
        // Keep looking now and then, so a drive plugged in or a file put
        // back shows without a click.
        ui.ctx().request_repaint_after(Duration::from_secs(3));

        let recovery = self.recovery_card();
        let first_launch = !self.settings.general.seen_welcome;
        let sample_blocked = self.loading.is_some().then(|| t("Reading the part library…"));
        let home_dir = crate::storage::home_dir().map(|h| h.to_string_lossy().into_owned());
        let lefa = self.lefa_home(ui.ctx());
        let view = page::View {
            first_launch,
            recent: self.home.recent.files.iter().zip(self.home.reach.iter().copied()).collect(),
            now: now(),
            home_dir,
            recovery,
            sample_blocked,
            back_to: self.home.back_to.clone(),
            lefa,
        };
        let action = page::show(ui, &view, &mut self.home.draft);
        if let Some(action) = action {
            self.home_act(action, Some(ui.ctx()));
        }
    }

    /// The recovery card, when there is unsaved work newer than the last save.
    fn recovery_card(&self) -> Option<page::Recovery> {
        let found = self.recovery.as_ref()?;
        // The document's own save time is not looked up while it sits in a
        // folder macOS guards: this card is drawn at launch, before the person
        // has touched that folder.
        let saved = found.document.as_deref().map(Path::new).filter(|d| !storage::is_protected(d)).and_then(modified);
        // A save after the autosave already holds everything in it.
        if saved.is_some_and(|saved| saved >= found.at) {
            return None;
        }
        let file = found
            .document
            .as_deref()
            .and_then(|d| Path::new(d).file_name())
            .map_or_else(|| tf("{name} (never saved)", &[("name", &found.name)]), |n| n.to_string_lossy().into_owned());
        let mut detail = format!(
            "{file} · {} · {}",
            tf("autosaved {when}", &[("when", &page::ago(now(), found.at))]),
            plural(found.parts, "{n} part", "{n} parts")
        );
        if let Some(saved) = saved {
            detail.push_str(" · ");
            detail.push_str(&tf("{span} after the last save", &[("span", &span(found.at - saved))]));
        }
        Some(page::Recovery { title: t("Unsaved work from your last session").to_owned(), detail })
    }

    // -- doing ---------------------------------------------------------------

    fn home_act(&mut self, action: Action, ctx: Option<&egui::Context>) {
        let needs_library = matches!(
            action,
            Action::New
                | Action::Open
                | Action::Import
                | Action::Sample
                | Action::OpenRecent(_)
                | Action::Locate(_)
                | Action::Restore
        );
        if needs_library && self.loading.is_some() {
            self.home.queued = Some(action);
            self.status = t("Reading the part library… it opens as soon as that is done.").into();
            return;
        }
        match action {
            Action::New => self.guard(Pending::New),
            Action::Open => self.open_project(),
            Action::Import => self.pick_and_import(),
            Action::Sample => self.guard(Pending::Sample),
            Action::Shortcuts => self.help_open = true,
            Action::Docs => self.open_user_guide(),
            Action::Preferences => self.settings_window.open = true,
            Action::Back => self.leave_home(),
            Action::OpenRecent(path) => {
                // The person chose this file: looking at it is theirs to ask.
                self.home.reached.insert(path.clone());
                self.home.checked = None;
                self.guard(Pending::Open(PathBuf::from(path)));
            }
            Action::Locate(old) => {
                self.home.reached.insert(old.clone());
                self.locate(&old)
            }
            Action::Retry => {
                self.home.reached.extend(self.home.recent.files.iter().map(|f| f.path.clone()));
                self.home.checked = None;
            }
            Action::ShowInFinder(path) => self.show_in_finder(&path),
            Action::CopyPath(path) => {
                if let Some(ctx) = ctx {
                    ctx.copy_text(path);
                    self.status = t("Copied the path.").into();
                }
            }
            Action::Forget(path) => {
                if self.home.recent.remove(&path) {
                    self.save_recent();
                    self.status = t("Removed from Recent. The file itself is untouched.").into();
                }
            }
            Action::Discard => {
                self.recovery = None;
                let keep = self.settings.files.keep_backups;
                self.status = match storage::discard_recovery(keep) {
                    Ok(_) => t("Discarded the unsaved work from the last session.").into(),
                    Err(e) => tf("Could not put the autosave aside — {e}", &[("e", &e)]),
                };
            }
            Action::Restore => self.restore_recovery(),
            Action::Lefa(action) => self.lefa.request(action),
        }
    }

    /// What Home shows of LEFA: the account, and on the LEFA page the
    /// projects with where each one is.
    fn lefa_home(&mut self, ctx: &egui::Context) -> crate::ui::lefa::LefaHome {
        use crate::app::lefa::remote;
        let account = crate::ui::lefa::AccountShown::of(self.lefa.account());
        let handle = self.lefa.me().map(|m| m.user.handle.clone()).unwrap_or_default();
        // The list, kept fresh while the page is looked at.
        let on_page = self.home.draft.page == page::Page::Lefa;
        if on_page {
            // The person went to the LEFA page: an install with no marker
            // is looked for in the keychain, once.
            self.lefa.probe_legacy();
        }
        if on_page && self.lefa.is_connected() && self.lefa.projects_stale(120) && !self.lefa.remote.listing() {
            self.lefa.refresh_projects();
        }
        if on_page {
            ctx.request_repaint_after(Duration::from_secs(30));
        }
        let open = self.lefa_link.as_ref().map(|l| remote::OpenDocument { project_id: &l.project_id, state: self.lefa_link_state() });
        let rows = match self.lefa.projects() {
            Some(projects) if on_page || !self.home_open => remote::rows(
                projects,
                &self.lefa.remote.missing,
                &self.lefa.index,
                self.lefa.server_url(),
                self.lefa.me().map(|m| m.user.id.as_str()),
                open,
                now(),
                // A copy in a guarded folder is taken to be there until the
                // person opens it: a frame must not look in Documents.
                &|path| {
                    storage::is_protected(Path::new(path)) || {
                        storage::note_probe(Path::new(path));
                        Path::new(path).exists()
                    }
                },
            ),
            // Off the page only the count is shown.
            Some(projects) => projects
                .iter()
                .map(|p| remote::RemoteRow { project: p.clone(), status: remote::RemoteStatus::OnlineOnly, detail: String::new(), local: None })
                .collect(),
            None => Vec::new(),
        };
        crate::ui::lefa::LefaHome {
            account,
            handle,
            rows,
            listing: self.lefa.remote.listing(),
            error: self.lefa.remote.error.clone(),
            checked: self.lefa.remote.checked.map(|at| tf("checked {when}", &[("when", &page::ago(now(), at))])),
        }
    }

    /// Open the autosave as an unsaved document. The file it came from is not
    /// written until the builder saves.
    fn restore_recovery(&mut self) {
        let Some(found) = self.recovery.clone() else { return };
        let Some(json) = storage::recovery_snapshot() else {
            self.status = t("The autosave could not be read.").into();
            return;
        };
        if self.load_json(&json, found.document.as_ref().map(PathBuf::from)).is_err() {
            // `load_json` said why in the status line; the offer stays.
            return;
        }
        self.recovery = None;
        storage::forget_recovery();
        // **Left dirty on purpose.** Restoring does not overwrite the file it
        // came from until the builder presses Save.
        self.saved_revision = self.saved_revision.wrapping_sub(1);
        self.status = t("Restored — not saved yet.").into();
    }

    /// A file that moved, or one this user could not read: pick it, and the
    /// row follows it.
    fn locate(&mut self, old: &str) {
        let old_path = Path::new(old);
        let start = old_path.ancestors().skip(1).find(|p| p.is_dir()).map(Path::to_path_buf);
        let mut dialog = rfd::FileDialog::new()
            .add_filter(t("Litor projects and models"), &["litor", "json", "io", "ldr", "mpd"])
            .set_title(t("Locate"));
        if let Some(start) = start {
            dialog = dialog.set_directory(start);
        }
        if let Some(name) = old_path.file_name() {
            dialog = dialog.set_file_name(name.to_string_lossy());
        }
        let Some(new) = dialog.pick_file() else { return };
        self.home.recent.relocate(old, &new, now());
        self.save_recent();
        self.guard(Pending::Open(new));
    }

    fn show_in_finder(&mut self, path: &str) {
        if let Err(e) = crate::reveal::reveal(Path::new(path)) {
            self.status = tf("Could not show the file — {e}", &[("e", &e)]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_span_reads_in_whole_units() {
        assert_eq!(span(30), "moments");
        assert_eq!(span(60), "1 minute");
        assert_eq!(span(12 * 60), "12 minutes");
        assert_eq!(span(2 * 3_600 + 5), "2 hours");
        assert_eq!(span(3 * 86_400), "3 days");
    }
}
