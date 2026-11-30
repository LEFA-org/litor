//! Preferences › Files › Library version: which LDraw release is in use and
//! where it came from, an update from LDraw.org, and going back one.
//!
//! The steps, each one the builder's to take:
//!
//! 1. **Check for update** asks LDraw.org's release list, on a worker. It is
//!    the only thing that reaches the network on its own, and only when
//!    pressed.
//! 2. **Download** fetches the complete library into a folder of Litor's own
//!    (`library_update::stage`), checks its size and MD5 against the list,
//!    unpacks it within `litor_io::library::Caps` and reads it, with
//!    progress and Cancel. The library in use is in use throughout; a failure
//!    deletes what it wrote and says why.
//! 3. **Use it** swaps the library read in through the same door a changed
//!    path does (`library_swap.rs`), so the open model keeps every part it
//!    has by number. Only once it is in does Litor forget anything — and
//!    then only copies older than the one it replaced, which is kept for
//!    **Use previous library**.
//!
//! A library Litor did not download — Studio's, or a folder someone chose —
//! is never written to. An update for one is a copy of Litor's own, and the
//! folder stays where it was, one step back.

use std::sync::Arc;

use litor_parts::release::{Evidence, Release};

use super::LitorApp;
use super::library_swap::{Reload, Swap};
use crate::i18n::{plural, t, tf};
use crate::jobs::{self, Job, Poll};
use crate::library_update::{self as update, Before, Changes, Offer, Previous, Source, Staged, Store};
use crate::ui::settings::{LibraryView, UpdateShown};

/// What the update is in the middle of.
pub struct LibraryFlow {
    source: Arc<dyn Source>,
    /// Where Litor's own copies go; `None` on a machine with no home.
    store: Option<Store>,
    phase: Phase,
    /// What the last step came to, shown under the rows.
    note: Option<String>,
    /// The store's record of the library one step back, read once and kept
    /// in step with every write, so Preferences does not read a file a frame.
    previous: Option<Previous>,
}

enum Phase {
    Idle,
    Checking(Job<Result<Offer, String>>),
    /// LDraw.org's latest, to compare with the library in use.
    Checked(Offer),
    Downloading(Offer, Job<Result<Staged, String>>),
    Ready(Box<Staged>),
}

impl Default for LibraryFlow {
    fn default() -> Self {
        Self::with(update::source(), Store::default_place())
    }
}

impl LibraryFlow {
    pub fn with(source: Arc<dyn Source>, store: Option<Store>) -> Self {
        let previous = store.as_ref().and_then(|s| s.record().previous);
        Self { source, store, phase: Phase::Idle, note: None, previous }
    }

    pub fn is_running(&self) -> bool {
        matches!(self.phase, Phase::Checking(_) | Phase::Downloading(..))
    }
}

/// `LDraw.org update 2026-10 · released 2026-10-26`, as far as the library
/// says.
fn version_text(release: Option<&Release>) -> String {
    match release {
        Some(Release { update: Some(u), date: Some(date), evidence: Evidence::Notes }) => {
            tf("LDraw.org update {update} · released {date}", &[("update", u), ("date", date)])
        }
        Some(Release { update: Some(u), evidence: Evidence::Notes, .. }) => tf("LDraw.org update {update}", &[("update", u)]),
        Some(Release { update: Some(u), .. }) => tf("Parts up to LDraw.org update {update}", &[("update", u)]),
        Some(Release { date: Some(date), .. }) => tf("Update not stated · colours dated {date}", &[("date", date)]),
        _ => t("Update not stated").to_owned(),
    }
}

/// What a new library does to the open model's parts, in a sentence.
fn changes_text(changes: &Changes, model_parts: usize) -> String {
    if model_parts == 0 {
        return String::new();
    }
    if *changes == Changes::default() {
        return t("every part the open model uses is as it was").to_owned();
    }
    let mut text = tf(
        "of the parts the open model uses, {changed} changed, {renumbered} renumbered and {gone} not in it",
        &[("changed", &changes.changed), ("renumbered", &changes.renumbered), ("gone", &changes.gone)],
    );
    if let Some(first) = &changes.first_gone {
        text.push_str(" · ");
        text.push_str(&tf(
            "{first} and any other part it lacks is not swapped for another: the model keeps the library it has until the next launch, where they show as missing",
            &[("first", first)],
        ));
    }
    text
}

impl LitorApp {
    /// Where the library in use came from.
    fn library_origin(&self) -> &'static str {
        let Some(root) = self.catalog.ldraw_root() else { return t("Built-in stand-in parts") };
        let studio = litor_parts::studio_dir(cfg!(windows), &|k| std::env::var_os(k).filter(|v| !v.is_empty()));
        if self.library_flow.store.as_ref().is_some_and(|s| s.holds(root)) {
            t("Downloaded by Litor from LDraw.org")
        } else if std::env::var_os("LITOR_LDRAW_PATH").is_some_and(|v| !v.is_empty()) {
            t("Named by LITOR_LDRAW_PATH")
        } else if root.starts_with(&studio) {
            t("Bundled with BrickLink Studio")
        } else if !self.settings.files.ldraw_path.trim().is_empty() {
            t("A folder you chose")
        } else {
            t("Found on this computer")
        }
    }

    /// The library in use in a few words, for Use previous library to show
    /// once it is one step back.
    fn library_label(&self) -> String {
        let update = self.catalog.release().and_then(|r| r.update).map_or_else(|| t("update not stated").to_owned(), |u| u.to_string());
        format!("{update} · {}", self.library_origin())
    }

    /// The library to go back to, when there is one to go back to.
    fn library_previous_offer(&self) -> Option<Previous> {
        let previous = self.library_flow.previous.clone()?;
        if previous.ldraw_path.trim() == self.settings.files.ldraw_path.trim() {
            return None;
        }
        let there = if previous.ldraw_path.trim().is_empty() {
            litor_parts::default_ldraw_path().is_some()
        } else {
            std::path::Path::new(previous.ldraw_path.trim()).join("parts").is_dir()
        };
        there.then_some(previous)
    }

    /// As if a check had just answered with `offer`; for the screenshots.
    pub(super) fn library_flow_offer(&mut self, offer: Offer) {
        self.library_flow.phase = Phase::Checked(offer);
    }

    pub(super) fn library_check(&mut self) {
        if self.library_flow.is_running() {
            return;
        }
        if let Phase::Ready(staged) = std::mem::replace(&mut self.library_flow.phase, Phase::Idle) {
            staged.discard();
        }
        let source = self.library_flow.source.clone();
        self.library_flow.note = None;
        self.library_flow.phase = Phase::Checking(jobs::spawn("library-check", move |_| Some(source.latest())));
    }

    pub(super) fn library_download(&mut self) {
        let Phase::Checked(offer) = &self.library_flow.phase else { return };
        let offer = offer.clone();
        let Some(store) = self.library_flow.store.clone() else {
            self.library_flow.note = Some(t("There is no folder to keep a library in on this computer.").to_owned());
            return;
        };
        let current = self.catalog.ldraw_root().map(std::path::Path::to_path_buf);
        let setting = std::path::PathBuf::from(self.settings.files.ldraw_path.trim());
        // Whatever a download that was killed left, but never the library
        // in use.
        let keep: Vec<&std::path::Path> = current.iter().map(|p| p.as_path()).chain([setting.as_path()]).collect();
        store.sweep(&keep, std::time::Duration::from_secs(24 * 60 * 60));
        let model = self.workspace.model();
        let before = Before {
            root: current.clone(),
            used: model.iter().map(|i| self.catalog.designation(i.part).to_owned()).collect(),
            extra: self.settings.files.extra_parts(),
        };
        let source = self.library_flow.source.clone();
        let job = {
            let offer = offer.clone();
            jobs::spawn("library-update", move |ticket| {
                update::stage(source.as_ref(), &store, &offer, litor_io::library::Caps::LIBRARY, &before, ticket)
            })
        };
        self.library_flow.note = None;
        self.library_flow.phase = Phase::Downloading(offer, job);
    }

    /// Stop the check or the download. What it wrote is deleted as the
    /// worker stops; nothing that was in use changes.
    pub(super) fn library_cancel(&mut self) {
        match std::mem::replace(&mut self.library_flow.phase, Phase::Idle) {
            Phase::Checking(mut job) => job.cancel(),
            Phase::Downloading(_, mut job) => {
                job.cancel();
                self.library_flow.note = Some(t("Cancelled. The library in use is unchanged.").to_owned());
            }
            other => self.library_flow.phase = other,
        }
    }

    pub(super) fn library_discard(&mut self) {
        if let Phase::Ready(staged) = std::mem::replace(&mut self.library_flow.phase, Phase::Idle) {
            let update = staged.offer.update;
            staged.discard();
            self.library_flow.note = Some(tf("Update {update} was deleted unused.", &[("update", &update)]));
        }
    }

    /// The builder said yes: swap in the release downloaded.
    pub(super) fn library_use(&mut self) {
        if self.loading.is_some() {
            return;
        }
        let Phase::Ready(staged) = std::mem::replace(&mut self.library_flow.phase, Phase::Idle) else { return };
        let copy = staged.copy();
        let Staged { offer, folder, root, catalog, changes } = *staged;
        let previous = Previous { ldraw_path: self.settings.files.ldraw_path.clone(), label: self.library_label() };
        let reload = Reload { ldraw_path: previous.ldraw_path.clone(), parts_path: self.settings.files.parts_path.clone(), after: None };
        self.settings.files.ldraw_path = root.display().to_string();
        let model_parts = self.workspace.model().len();
        match self.install_reloaded(catalog, reload) {
            Swap::Refused => {
                let _ = std::fs::remove_dir_all(&folder);
                self.library_flow.note = Some(t("The update could not be used, so Litor keeps the library it had.").to_owned());
            }
            swap => {
                let saved = self.library_flow.store.as_ref().map(|s| s.adopt(copy, previous.clone()));
                if matches!(saved, Some(Ok(()))) {
                    self.library_flow.previous = Some(previous);
                }
                let mut note = if swap == Swap::Swapped {
                    tf("Now using update {update}", &[("update", &offer.update)])
                } else {
                    tf("Update {update} is read from the next launch", &[("update", &offer.update)])
                };
                let changed = changes_text(&changes, model_parts);
                if !changed.is_empty() {
                    note.push_str(" · ");
                    note.push_str(&changed);
                }
                if let Some(Err(why)) = saved {
                    note.push_str(" · ");
                    note.push_str(&tf("the previous library could not be recorded: {why}", &[("why", &why)]));
                }
                self.library_flow.note = Some(note);
            }
        }
    }

    /// Go back to the library in use before the last change here.
    pub(super) fn library_previous(&mut self) {
        if self.loading.is_some() || self.library_flow.is_running() {
            return;
        }
        let Some(previous) = self.library_previous_offer() else { return };
        let leaving = Previous { ldraw_path: self.settings.files.ldraw_path.clone(), label: self.library_label() };
        let before = (self.settings.files.ldraw_path.clone(), self.settings.files.parts_path.clone());
        self.settings.files.ldraw_path = previous.ldraw_path;
        self.library_flow.note = None;
        self.reload_library_then(before, Some(leaving));
    }

    /// A library read for Use previous library has been swapped in, or not:
    /// what to offer next is the one just left.
    pub(super) fn library_reloaded(&mut self, swap: Swap, after: Option<Previous>) {
        let Some(after) = after else { return };
        if swap == Swap::Refused {
            self.library_flow.note = Some(t("The previous library could not be read, so Litor keeps the one it had.").to_owned());
            return;
        }
        if let Some(store) = &self.library_flow.store
            && store.set_previous(after.clone()).is_ok()
        {
            self.library_flow.previous = Some(after);
        }
        self.library_flow.note = Some(if swap == Swap::Swapped {
            tf("Back to {library}", &[("library", &self.library_label())])
        } else {
            t("The previous library lacks parts this model uses, so Litor reads it from the next launch.").to_owned()
        });
    }

    /// Each frame: what the worker finished.
    pub(super) fn library_flow_frame(&mut self, ctx: &egui::Context) {
        let flow = &mut self.library_flow;
        match &mut flow.phase {
            Phase::Checking(job) => match job.poll() {
                Poll::Running => ctx.request_repaint_after(std::time::Duration::from_millis(100)),
                Poll::Done(Ok(offer)) => flow.phase = Phase::Checked(offer),
                Poll::Done(Err(why)) => {
                    flow.phase = Phase::Idle;
                    flow.note = Some(tf("LDraw.org could not be asked: {why}.", &[("why", &why)]));
                }
                Poll::Gone => flow.phase = Phase::Idle,
            },
            Phase::Downloading(_, job) => match job.poll() {
                Poll::Running => ctx.request_repaint_after(std::time::Duration::from_millis(100)),
                Poll::Done(Ok(staged)) => {
                    // Said in the status bar too: Preferences may have been
                    // closed while it downloaded.
                    self.status = tf("Update {update} is ready to use in Preferences > Files.", &[("update", &staged.offer.update)]);
                    flow.phase = Phase::Ready(Box::new(staged));
                }
                Poll::Done(Err(why)) => {
                    flow.phase = Phase::Idle;
                    flow.note = Some(tf("The update did not finish: {why}. The library in use is unchanged.", &[("why", &why)]));
                }
                Poll::Gone => {
                    flow.phase = Phase::Idle;
                    flow.note.get_or_insert_with(|| t("The update stopped. The library in use is unchanged.").to_owned());
                }
            },
            Phase::Idle | Phase::Checked(_) | Phase::Ready(_) => {}
        }
    }

    /// What Files › Library version shows.
    pub(super) fn library_view(&self) -> LibraryView {
        let flow = &self.library_flow;
        let release = self.catalog.release();
        let in_store = self.catalog.ldraw_root().is_some_and(|root| flow.store.as_ref().is_some_and(|s| s.holds(root)));
        let update = match &flow.phase {
            Phase::Idle => UpdateShown::Idle,
            Phase::Checking(_) => UpdateShown::Working { title: t("Asking LDraw.org for its latest release…").to_owned(), stage: String::new(), fraction: None },
            Phase::Checked(offer) => {
                let current = release.and_then(|r| r.update);
                if current.is_some_and(|u| u >= offer.update) {
                    UpdateShown::UpToDate { latest: offer.update.to_string() }
                } else {
                    UpdateShown::Available {
                        update: offer.update.to_string(),
                        size: crate::diagnostics::bytes(offer.size),
                        date: offer.date.clone(),
                        own_copy: !in_store,
                    }
                }
            }
            Phase::Downloading(offer, job) => {
                let stage = job.stage();
                let progress = job.progress();
                let detail = match progress {
                    Some((done, total)) if stage == "Downloading" => tf(
                        "{done} of {total}",
                        &[("done", &crate::diagnostics::bytes(done)), ("total", &crate::diagnostics::bytes(total))],
                    ),
                    Some((done, total)) => tf(
                        "{done} of {total} files",
                        &[("done", &crate::app::thousands(done)), ("total", &crate::app::thousands(total))],
                    ),
                    None => String::new(),
                };
                let words = if stage.is_empty() { String::new() } else { t(stage).to_owned() };
                let stage = [words, detail].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
                UpdateShown::Working {
                    title: tf("Downloading update {update}", &[("update", &offer.update)]),
                    stage,
                    fraction: progress.map(|(done, total)| done as f32 / total.max(1) as f32),
                }
            }
            Phase::Ready(staged) => {
                let mut summary = plural(staged.catalog.len(), "{n} part", "{n} parts");
                let changed = changes_text(&staged.changes, self.workspace.model().len());
                if !changed.is_empty() {
                    summary.push_str(" · ");
                    summary.push_str(&changed);
                }
                UpdateShown::Ready { update: staged.offer.update.to_string(), summary }
            }
        };
        let mut note = flow.note.clone();
        if std::env::var_os("LITOR_LDRAW_PATH").is_some_and(|v| !v.is_empty()) && !matches!(update, UpdateShown::Idle) {
            let env = t("LITOR_LDRAW_PATH names a library, so the next launch reads that one whatever is used here.");
            note = Some(note.map_or_else(|| env.to_owned(), |n| format!("{n} · {env}")));
        }
        LibraryView {
            version: if self.catalog.has_ldraw() { version_text(release) } else { String::new() },
            origin: self.library_origin().to_owned(),
            update,
            previous: self.library_previous_offer().map(|p| p.label),
            busy: self.loading.is_some(),
            note,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library_update::tests::{offer_in, scratch};
    use crate::library_update::Folder;

    /// The app from `library_swap`'s tests, with its updates from `source`
    /// and its copies kept in `dir`.
    fn app(source: Folder, dir: &std::path::Path) -> Option<LitorApp> {
        let mut app = super::super::library_swap::tests::app()?;
        app.library_flow = LibraryFlow::with(Arc::new(source), Some(Store::at(dir.join("libraries"))));
        Some(app)
    }

    /// Run frames until the flow is no longer working.
    fn settle(app: &mut LitorApp) {
        let ctx = egui::Context::default();
        let started = std::time::Instant::now();
        loop {
            app.library_flow_frame(&ctx);
            if !app.library_flow.is_running() || started.elapsed().as_secs() > 120 {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    #[test]
    fn the_version_says_where_it_was_read_from() {
        let notes = Release { update: litor_parts::release::Update::parse("2026-10"), date: Some("2026-10-26".into()), evidence: Evidence::Notes };
        assert_eq!(version_text(Some(&notes)), "LDraw.org update 2026-10 · released 2026-10-26");
        let parts = Release { date: None, evidence: Evidence::Parts, ..notes.clone() };
        assert_eq!(version_text(Some(&parts)), "Parts up to LDraw.org update 2026-10");
        let config = Release { update: None, date: Some("2026-05-29".into()), evidence: Evidence::Config };
        assert_eq!(version_text(Some(&config)), "Update not stated · colours dated 2026-05-29");
        assert_eq!(version_text(None), "Update not stated");
    }

    #[test]
    fn changes_are_counted_in_words() {
        assert_eq!(changes_text(&Changes::default(), 0), "");
        assert_eq!(changes_text(&Changes::default(), 12), "every part the open model uses is as it was");
        let some = Changes { changed: 3, renumbered: 1, gone: 1, first_gone: Some("3001".into()) };
        let text = changes_text(&some, 12);
        assert!(text.starts_with("of the parts the open model uses, 3 changed, 1 renumbered and 1 not in it"), "{text}");
        assert!(text.contains("3001 and any other part it lacks is not swapped for another"), "{text}");
    }

    #[test]
    fn a_failed_update_leaves_the_library_in_use_and_says_why() {
        let dir = scratch("flow-broken");
        std::fs::write(dir.join("complete.zip"), b"PK\x03\x04 and then nothing a zip would have").unwrap();
        // A release far in the future, so whatever library is here is older.
        let source = offer_in(&dir, "complete.zip", "2999-01", None);
        let Some(mut app) = app(source, &dir) else { return };
        let (parts, root) = (app.catalog.len(), app.catalog.ldraw_root().map(std::path::Path::to_path_buf));
        let setting = app.settings.files.ldraw_path.clone();

        app.library_check();
        settle(&mut app);
        let view = app.library_view();
        assert!(matches!(&view.update, UpdateShown::Available { update, .. } if update == "2999-01"), "{:?}", view.update);

        app.library_download();
        assert!(matches!(app.library_view().update, UpdateShown::Working { .. }));
        settle(&mut app);
        let view = app.library_view();
        assert_eq!(view.update, UpdateShown::Idle);
        let note = view.note.unwrap_or_default();
        assert!(note.starts_with("The update did not finish: the archive is damaged"), "{note}");
        assert!(note.contains("The library in use is unchanged."), "{note}");
        assert_eq!(app.catalog.len(), parts);
        assert_eq!(app.catalog.ldraw_root().map(std::path::Path::to_path_buf), root);
        assert_eq!(app.settings.files.ldraw_path, setting);
        assert!(!dir.join("libraries/2999-01").exists(), "what it unpacked is gone");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_update_is_used_only_when_asked_and_the_one_before_is_kept_to_go_back_to() {
        let dir = scratch("flow-use");
        let Some(mut app) = app(Folder { feed: dir.join("none.tsv") }, &dir) else { return };
        let Some(real) = app.catalog.ldraw_root().map(std::path::Path::to_path_buf) else { return };
        let before = app.library_label();
        let parts = app.catalog.len();

        // A release already downloaded and read: the real library, in a
        // folder of the store's.
        let store = Store::at(dir.join("libraries"));
        let folder = store.dir().join("2999-01");
        std::fs::create_dir_all(&folder).unwrap();
        let root = folder.join("ldraw");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&real, &root).unwrap();
        #[cfg(not(unix))]
        return;
        let catalog = litor_parts::Catalog::with_ldraw_and(&root, &[]);
        let offer = Offer {
            update: litor_parts::release::Update::parse("2999-01").unwrap(),
            date: "2999-01-30".into(),
            url: "https://library.ldraw.org/library/updates/complete.zip".into(),
            size: 1,
            md5: "0".repeat(32),
        };
        app.library_flow.phase = Phase::Ready(Box::new(Staged { offer, folder: folder.clone(), root: root.clone(), catalog, changes: Changes::default() }));
        let view = app.library_view();
        assert!(matches!(&view.update, UpdateShown::Ready { update, .. } if update == "2999-01"));
        assert_eq!(app.catalog.ldraw_root(), Some(real.as_path()), "nothing is swapped until it is used");

        app.library_use();
        assert_eq!(app.catalog.ldraw_root(), Some(root.as_path()), "{}", app.status);
        assert_eq!(app.catalog.len(), parts);
        assert_eq!(app.settings.files.ldraw_path, root.display().to_string());
        let view = app.library_view();
        assert_eq!(view.origin, "Downloaded by Litor from LDraw.org");
        let note = view.note.unwrap_or_default();
        assert!(note.starts_with("Now using update 2999-01 · every part the open model uses is as it was"), "{note}");
        assert_eq!(view.previous.as_deref(), Some(before.as_str()), "the library before is one step back");
        assert_eq!(store.record().copies.len(), 1);

        // And back.
        app.library_previous();
        let started = std::time::Instant::now();
        while app.loading.is_some() && started.elapsed().as_secs() < 120 {
            app.take_catalog();
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert_eq!(app.catalog.ldraw_root(), Some(real.as_path()), "{}", app.status);
        let view = app.library_view();
        assert!(view.note.unwrap_or_default().starts_with("Back to "));
        // (Its label is the release the folder says it is: the real one.)
        assert!(view.previous.is_some_and(|p| p.ends_with("Downloaded by Litor from LDraw.org")), "and the update is one step back now");
        assert!(root.join("parts").is_dir(), "the copy is kept to go forward again");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
