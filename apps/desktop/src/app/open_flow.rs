//! Opening a file — a project, or a model to import — without stopping the
//! window, and what happens when a project will not open.
//!
//! **Read on a worker, made the document on the UI thread.** A large project
//! took seconds to parse and a large `.io` longer to read and place, and the
//! window stood still the whole time. Now a worker reads the file with its
//! own handle on the catalog (`jobs.rs`) while the window draws a progress
//! dialog with Cancel; what it read lands on a later frame and only then
//! replaces anything. Cancel drops the worker's result and everything it
//! held; the model that was open is the model that is open.
//!
//! **A project that carries part files** — the parts its model brought from
//! the file it was imported from — opens into a catalog with them added, made
//! on the same worker (`project::from_json_in`), so those parts open as
//! parts and not as markers. It is swapped in as the project lands.
//!
//! **A project that does not read** used to end at "Open failed" — true, and
//! no help to someone whose model is in it. Every save keeps the version it
//! replaces beside the file (`storage::save_document`), and a session that
//! did not end cleanly leaves its autosave, so a damaged file usually has a
//! whole copy close by. When it does, Open says so and offers it.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use litor_build::project;
use litor_parts::Catalog;

use super::LitorApp;
use super::import_flow::ModelRead;
use crate::i18n::{t, tf};
use crate::jobs::{self, Job, Poll, Ticket};
use crate::storage::{self, Fallback};
use crate::ui::dialogs::{self, BusyView, RescueChoice, RescueView};

/// How long a read runs before the progress dialog shows. Most files are
/// read in less, and a dialog that flashes up and away is worse than none.
const QUIET_FOR: Duration = Duration::from_millis(250);

/// A project read, and the larger catalog its own part files make when it
/// needs one; the model's ids are that catalog's.
pub type Opened = (project::Loaded, Option<Arc<Catalog>>);

/// What Open is in the middle of.
#[derive(Default)]
pub struct OpenFlow {
    /// A project being read.
    opening: Option<Reading<Result<Opened, Failed>>>,
    /// A model file being read for the import preview.
    importing: Option<Reading<ModelRead>>,
    /// A project that would not open, waiting for the builder to pick a copy.
    pub rescue: Option<Rescue>,
}

/// A file on its way in.
struct Reading<T> {
    path: PathBuf,
    job: Job<T>,
    /// The catalog it was read against. Part ids are indices into one
    /// catalog; read against the procedural one and landed after the library,
    /// every part would be the wrong part.
    catalog: Arc<Catalog>,
}

/// Why a project did not open.
#[derive(Debug)]
pub enum Failed {
    Io(std::io::Error),
    Load(project::LoadError),
}

/// The worker's half of opening a project: read it and parse it, and make
/// the catalog its part files need. `None` once cancelled.
pub fn read_project(path: &Path, catalog: &Catalog, ticket: &Ticket) -> Option<Result<Opened, Failed>> {
    ticket.stage("Reading the file");
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) => return Some(Err(Failed::Io(e))),
    };
    ticket.check().ok()?;
    ticket.stage("Building the model");
    let loaded = project::from_json_in(&text, catalog);
    ticket.check().ok()?;
    Some(loaded.map(|(loaded, larger)| (loaded, larger.map(Arc::new))).map_err(Failed::Load))
}

impl OpenFlow {
    /// Start reading the project at `path`, in place of anything being read.
    pub fn open(&mut self, path: &Path, catalog: &Arc<Catalog>) {
        self.cancel();
        let (from, shared) = (path.to_path_buf(), catalog.clone());
        let job = jobs::spawn("open", move |ticket| read_project(&from, &shared, ticket));
        self.opening = Some(Reading { path: path.to_path_buf(), job, catalog: catalog.clone() });
    }

    /// Start reading the model file at `path` for the import preview.
    pub fn import(&mut self, path: &Path, catalog: &Arc<Catalog>) {
        self.cancel();
        let (from, shared) = (path.to_path_buf(), catalog.clone());
        let job = jobs::spawn("import", move |ticket| super::import_flow::read_model(&shared, &from, ticket));
        self.importing = Some(Reading { path: path.to_path_buf(), job, catalog: catalog.clone() });
    }

    /// Stop reading, whatever is being read. Nothing that is open changes.
    pub fn cancel(&mut self) {
        if let Some(mut r) = self.opening.take() {
            r.job.cancel();
        }
        if let Some(mut r) = self.importing.take() {
            r.job.cancel();
        }
    }

    pub fn is_busy(&self) -> bool {
        self.opening.is_some() || self.importing.is_some()
    }

    /// What a finished read gave, if one has finished: the project, when it
    /// was read against `catalog`.
    fn take_opened(&mut self, catalog: &Arc<Catalog>) -> Option<Landed<Result<Opened, Failed>>> {
        take(&mut self.opening, catalog)
    }

    fn take_imported(&mut self, catalog: &Arc<Catalog>) -> Option<Landed<ModelRead>> {
        take(&mut self.importing, catalog)
    }

    /// The progress dialog's words, once a read has run long enough to
    /// want one.
    fn busy(&self) -> Option<(String, &'static str)> {
        let name = |p: &Path| p.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        if let Some(r) = &self.opening
            && r.job.elapsed() >= QUIET_FOR
        {
            return Some((tf("Opening {file}", &[("file", &name(&r.path))]), r.job.stage()));
        }
        if let Some(r) = &self.importing
            && r.job.elapsed() >= QUIET_FOR
        {
            return Some((tf("Reading {file}", &[("file", &name(&r.path))]), r.job.stage()));
        }
        None
    }
}

/// How a read ended.
enum Landed<T> {
    Done(PathBuf, T),
    /// The library was swapped in while it was read: read it again.
    Stale(PathBuf),
    /// The worker gave up without a word (it panicked).
    Lost(PathBuf),
}

fn take<T>(slot: &mut Option<Reading<T>>, catalog: &Arc<Catalog>) -> Option<Landed<T>> {
    let reading = slot.as_mut()?;
    let landed = match reading.job.poll() {
        Poll::Running => return None,
        Poll::Gone => Landed::Lost(reading.path.clone()),
        Poll::Done(_) if !Arc::ptr_eq(&reading.catalog, catalog) => Landed::Stale(reading.path.clone()),
        Poll::Done(result) => Landed::Done(reading.path.clone(), result),
    };
    *slot = None;
    Some(landed)
}

/// A damaged project and the copies on offer.
pub struct Rescue {
    pub path: PathBuf,
    pub reason: String,
    pub copies: Vec<Fallback>,
}

/// The button for a copy.
fn label(copy: &Fallback) -> &'static str {
    match copy {
        Fallback::Backup { .. } => t("Open the backup"),
        Fallback::Autosave { .. } => t("Open the autosave"),
    }
}

impl LitorApp {
    /// Open the project at `path` off the UI thread. See the module comment.
    pub(super) fn start_open(&mut self, path: &Path) {
        self.open_flow.open(path, &self.catalog);
    }

    /// Read a model file for the import preview off the UI thread.
    pub(super) fn start_import(&mut self, path: &Path) {
        self.open_flow.import(path, &self.catalog);
    }

    /// Take what a worker has read, if anything has landed. Every frame.
    pub(super) fn poll_open(&mut self) {
        match self.open_flow.take_opened(&self.catalog) {
            None => {}
            Some(Landed::Stale(path)) => self.start_open(&path),
            Some(Landed::Lost(path)) => self.open_lost(&path),
            Some(Landed::Done(path, Ok((loaded, larger)))) => {
                // Read against the catalog that is still here, so every id
                // the model has means the same part in the larger one.
                if let Some(larger) = larger {
                    self.adopt_larger_catalog(larger);
                }
                self.apply_loaded(loaded, Some(path));
            }
            // Not text at all: as damaged as a file gets, and worth the same
            // offer of a copy.
            Some(Landed::Done(path, Err(Failed::Io(e)))) if e.kind() == std::io::ErrorKind::InvalidData => {
                self.open_failed(&path, super::reasons::io(&e));
            }
            Some(Landed::Done(_, Err(Failed::Io(e)))) => {
                self.status = tf("Open failed — {e}", &[("e", &super::reasons::io(&e))]);
            }
            Some(Landed::Done(path, Err(Failed::Load(e)))) => self.open_failed(&path, super::reasons::load(&e)),
        }
        match self.open_flow.take_imported(&self.catalog) {
            None => {}
            Some(Landed::Stale(path)) => self.start_import(&path),
            Some(Landed::Lost(path)) => self.open_lost(&path),
            Some(Landed::Done(_, read)) => self.show_import(read),
        }
    }

    fn open_lost(&mut self, path: &Path) {
        let file = path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        self.status = tf("Could not read {file} — reading it stopped unexpectedly. Nothing changed.", &[("file", &file)]);
    }

    /// Wait for whatever is being read and take it. For the headless
    /// captures, which have no frames to wait across.
    pub(super) fn finish_open_blocking(&mut self) {
        while self.open_flow.is_busy() {
            self.poll_open();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// The progress dialog while a file is read, then the rescue dialog for
    /// a project that would not open.
    pub(super) fn open_dialogs(&mut self, ctx: &egui::Context) {
        self.poll_open();
        if self.open_flow.is_busy() {
            // Nothing else tells egui a worker has finished.
            ctx.request_repaint_after(Duration::from_millis(30));
        }
        if let Some((title, stage)) = self.open_flow.busy()
            && dialogs::busy(ctx, &BusyView { title: &title, stage: t(stage) })
        {
            self.open_flow.cancel();
            self.status = t("Stopped reading the file. Nothing changed.").into();
        }
        self.rescue_dialog(ctx);
    }

    /// A project at `path` did not open, for `reason`. Offer a copy when
    /// there is one; say "Open failed" when there is not.
    pub(super) fn open_failed(&mut self, path: &Path, reason: String) {
        let copies = storage::fallbacks_for(path);
        self.status = tf("Open failed — {e}", &[("e", &reason)]);
        if !copies.is_empty() {
            self.open_flow.rescue = Some(Rescue { path: path.to_path_buf(), reason, copies });
        }
    }

    /// The rescue dialog, while there is a damaged project to answer for.
    fn rescue_dialog(&mut self, ctx: &egui::Context) {
        let Some(rescue) = &self.open_flow.rescue else { return };
        let now = super::import_flow::now();
        let copies: Vec<(String, String)> = rescue
            .copies
            .iter()
            .map(|c| (label(c).to_owned(), tf("saved {when}", &[("when", &crate::ui::home::ago(now, c.at()))])))
            .collect();
        let name = rescue.path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let reason = tf("It did not read as a project: {e}", &[("e", &rescue.reason)]);
        let choice = dialogs::rescue_open(ctx, &RescueView { name: &name, reason: &reason, copies: &copies });
        match choice {
            None => {}
            Some(RescueChoice::Cancel) => self.open_flow.rescue = None,
            Some(RescueChoice::Open(index)) => {
                if let Some(rescue) = self.open_flow.rescue.take()
                    && let Some(copy) = rescue.copies.get(index)
                {
                    self.open_copy(&rescue.path, copy);
                }
            }
        }
    }

    /// Open `copy` in place of the damaged project at `document`.
    ///
    /// **Opened as that project, and unsaved.** Save then writes over the
    /// damaged file, which is what was wanted; the backup is not pushed out
    /// by it, because a file that is not JSON is never kept as a backup.
    fn open_copy(&mut self, document: &Path, copy: &Fallback) {
        let text = match std::fs::read_to_string(copy.path()) {
            Ok(text) => text,
            Err(e) => {
                self.status = tf("Open failed — {e}", &[("e", &super::reasons::io(&e))]);
                return;
            }
        };
        if self.load_json(&text, Some(document.to_path_buf())).is_err() {
            // `load_json` said why in the status line.
            return;
        }
        if matches!(copy, Fallback::Autosave { .. }) {
            // The same offer Home holds: answered now.
            self.recovery = None;
            storage::forget_recovery();
        }
        // Left dirty on purpose, as a restored autosave is.
        self.saved_revision = self.saved_revision.wrapping_sub(1);
        let when = crate::ui::home::ago(super::import_flow::now(), copy.at());
        self.status = match copy {
            Fallback::Backup { .. } => tf("Opened the backup from {when} — not saved yet.", &[("when", &when)]),
            Fallback::Autosave { .. } => tf("Opened the autosave from {when} — not saved yet.", &[("when", &when)]),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use litor_model::{Orientation, PartInstance, Pos, StepId};

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("litor-open-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A project of `n` bricks, as Save writes it.
    fn project(catalog: &Catalog, n: i32) -> String {
        let brick = catalog.find("3001").unwrap_or(litor_model::PartId(0));
        let mut model = litor_model::Model::new();
        for x in 0..n {
            let id = model.allocate_id();
            model.insert(PartInstance::on_grid(id, brick, 4, Pos::from_cells(x * 4, 0, 0), Orientation::IDENTITY, StepId::FIRST));
        }
        project::to_json(&model, "Tower", |p| catalog.designation(p).to_owned())
    }

    fn settle(flow: &mut OpenFlow, catalog: &Arc<Catalog>) -> Option<Landed<Result<Opened, Failed>>> {
        let until = std::time::Instant::now() + Duration::from_secs(10);
        while std::time::Instant::now() < until {
            if let Some(landed) = flow.take_opened(catalog) {
                return Some(landed);
            }
            if !flow.is_busy() {
                return None;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        panic!("the read never finished");
    }

    #[test]
    fn a_project_is_read_off_the_ui_thread_and_lands_whole() {
        let catalog = Arc::new(Catalog::new());
        let dir = scratch("lands");
        let path = dir.join("tower.litor");
        std::fs::write(&path, project(&catalog, 6)).unwrap();
        let mut flow = OpenFlow::default();
        flow.open(&path, &catalog);
        assert!(flow.is_busy());
        match settle(&mut flow, &catalog) {
            Some(Landed::Done(at, Ok((loaded, larger)))) => {
                assert!(larger.is_none(), "nothing carried, nothing added");
                assert_eq!(at, path);
                assert_eq!(loaded.model.len(), 6);
                assert_eq!(loaded.name, "Tower");
            }
            _ => panic!("the project did not land"),
        }
        assert!(!flow.is_busy());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cancelling_an_open_leaves_the_document_untouched() {
        // The document the builder has open, and a much larger project
        // being read to replace it.
        let catalog = Arc::new(Catalog::new());
        let mut document = litor_build::Workspace::new();
        let small = project::from_json_full(&project(&catalog, 2), |d| catalog.find(d), |p| catalog.size(p).extent())
            .expect("reads");
        document.load_model(&catalog, small.model);
        let shape = |w: &litor_build::Workspace| w.model().iter().map(|i| (i.id, i.part, i.color)).collect::<Vec<_>>();
        let before = (document.revision(), shape(&document));

        let dir = scratch("cancel");
        let path = dir.join("big.litor");
        std::fs::write(&path, project(&catalog, 400)).unwrap();
        let mut flow = OpenFlow::default();
        flow.open(&path, &catalog);
        flow.cancel();
        assert!(!flow.is_busy(), "nothing is being read once cancelled");
        assert!(settle(&mut flow, &catalog).is_none(), "and nothing lands");
        // Nothing landed, so nothing was applied: the document is as it was.
        assert_eq!(document.revision(), before.0);
        assert_eq!(shape(&document), before.1);
        // The file on disk is untouched too, and the folder holds nothing
        // the read left behind.
        let left: Vec<_> = std::fs::read_dir(&dir).unwrap().filter_map(Result::ok).map(|e| e.file_name()).collect();
        assert_eq!(left, vec![std::ffi::OsString::from("big.litor")]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_project_read_against_an_old_library_is_read_again() {
        let old = Arc::new(Catalog::new());
        let dir = scratch("stale");
        let path = dir.join("tower.litor");
        std::fs::write(&path, project(&old, 3)).unwrap();
        let mut flow = OpenFlow::default();
        flow.open(&path, &old);
        // The library lands while the file is read.
        let new = Arc::new(Catalog::new());
        assert!(matches!(settle(&mut flow, &new), Some(Landed::Stale(p)) if p == path));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_project_that_carries_its_parts_is_read_with_them_on_the_worker() {
        let catalog: &'static Catalog = Catalog::shared();
        if !catalog.has_ldraw() {
            litor_parts::skip::no_library();
            return;
        }
        let dir = scratch("carried");
        let path = dir.join("carried.litor");
        std::fs::write(
            &path,
            r#"{"schema_version":14,"name":"Carried","part_files":{"parts/mine.dat":"0 Brick Mine\n0 !LDRAW_ORG Unofficial_Part\n1 16 0 0 0 1 0 0 0 1 0 0 0 1 3001.dat\n"},"parts":[{"id":0,"part":"mine","color":4,"x":0,"y":0,"z":0,"orient":0}]}"#,
        )
        .unwrap();
        let from = path.clone();
        let read = jobs::spawn("open", move |ticket| read_project(&from, catalog, ticket)).wait().expect("read");
        let (loaded, larger) = read.expect("opens");
        let larger = larger.expect("its own part makes a larger catalog");
        assert_eq!(loaded.model.len(), 1, "a part, not a marker");
        assert!(loaded.carried.parts.is_empty());
        assert!(larger.find("mine").is_some());
        assert!(catalog.find("mine").is_none(), "the catalog in use is not touched until it lands");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_damaged_project_lands_as_a_failure_to_read() {
        let catalog = Arc::new(Catalog::new());
        let dir = scratch("damaged");
        let path = dir.join("tower.litor");
        std::fs::write(&path, "{ \"parts\": [ { \"id\": 1, ").unwrap();
        let mut flow = OpenFlow::default();
        flow.open(&path, &catalog);
        assert!(matches!(settle(&mut flow, &catalog), Some(Landed::Done(_, Err(Failed::Load(_))))));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
