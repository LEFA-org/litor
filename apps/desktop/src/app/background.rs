//! ANALYZE's heavy work, off the UI thread: the connection and collision
//! check, and the comparison of every saved pose.
//!
//! Both are O(model) or worse and both used to run inside a frame — the
//! collision check on every settled edit, the pose comparison once per pose
//! — so a large model stood still while they ran. Each now runs on a worker
//! against a copy of the model (`jobs.rs`), and its result is **keyed by the
//! revision it was worked out for, and by the catalog**: a result that
//! arrives after the model has moved on is dropped, never shown as if it
//! described the model now. A small model is still checked inline, where a
//! thread costs more than the check and the answer is there on the same
//! frame.
//!
//! Not moved: the live numbers (weight, centre of mass, balance), which are
//! worked out with the viewport's upload from the posed model the viewport
//! draws, and are skipped while a drag is under way.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use litor_build::Workspace;
use litor_build::inspect::Inspector;
use litor_build::stability::PoseReport;
use litor_model::{Model, PartInstanceId};
use litor_parts::Catalog;

use super::LitorApp;
use super::p1build::Inspection;
use crate::jobs::{self, Keyed, Ticket};

/// From how many parts the collision check runs on a worker.
pub const BACKGROUND_FROM: usize = 250;

/// What a background result belongs to: the workspace revision and the
/// catalog (by address — it is swapped whole, never changed in place).
pub type Key = (u64, usize);

/// The background work ANALYZE has under way.
#[derive(Default)]
pub struct Background {
    pub inspecting: Keyed<Key, Inspection>,
    pub comparing: Keyed<Key, Vec<PoseReport>>,
    /// The revision whose collision check the builder cancelled: not started
    /// again by itself until the model changes or Run is pressed.
    pub held: Option<u64>,
}

impl Background {
    pub fn is_busy(&self) -> bool {
        self.inspecting.is_running() || self.comparing.is_running()
    }
}

/// The worker's collision check: connections and overlaps of `model`.
/// `None` once cancelled.
///
/// `cache` is the app's one [`Inspector`], which remembers the last model it
/// was shown and works out only what changed since — a part moved on a
/// 10,000-part model is a millisecond rather than a fifth of a second. It is
/// shared rather than handed over, so a check that is cancelled or lands
/// stale still leaves it caught up for the next one.
pub fn inspect(
    catalog: &Catalog,
    model: Model,
    exempt: &HashSet<(PartInstanceId, PartInstanceId)>,
    cache: &Mutex<Inspector>,
    ticket: &Ticket,
) -> Option<Inspection> {
    ticket.stage("Indexing the parts");
    let mut inspector = Inspector::lock(cache);
    inspector.update(catalog, &model);
    ticket.check().ok()?;
    ticket.stage("Finding connections");
    let relations = inspector.relations();
    ticket.check().ok()?;
    ticket.stage("Checking for overlaps");
    let collisions = inspector.collisions(catalog, exempt);
    ticket.check().ok()?;
    Some(Inspection { relations, collisions })
}

impl LitorApp {
    /// What a background result for the model as it stands is keyed by.
    pub(super) fn background_key(&self) -> Key {
        (self.workspace.revision(), Arc::as_ptr(&self.catalog) as usize)
    }

    /// Take what has landed, drop what is stale, and keep frames coming
    /// while anything runs. Every frame.
    pub(super) fn poll_background(&mut self, ctx: &egui::Context) {
        let key = self.background_key();
        if let Some((inspection, took)) = self.background.inspecting.poll(&key) {
            self.diag.timings.record("connections and collisions", took);
            self.inspection = Some((key.0, inspection));
        }
        if let Some((reports, took)) = self.background.comparing.poll(&key) {
            self.diag.timings.record("pose comparison", took);
            self.land_pose_reports(reports);
        }
        if self.background.held.is_some_and(|at| at != key.0) {
            self.background.held = None;
        }
        if self.background.is_busy() {
            ctx.request_repaint_after(Duration::from_millis(30));
        }
    }

    /// Start the collision check for the model as it stands on a worker.
    pub(super) fn inspect_in_background(&mut self, exempt: HashSet<(PartInstanceId, PartInstanceId)>) {
        let key = self.background_key();
        if self.background.inspecting.is_running_for(&key) || self.background.held == Some(key.0) {
            return;
        }
        let (model, catalog) = (self.workspace.model().clone(), self.catalog.clone());
        let cache = self.inspect_cache.clone();
        let job = jobs::spawn("collisions", move |ticket| inspect(&catalog, model, &exempt, &cache, ticket));
        self.background.inspecting.start(key, job);
    }

    /// What the collision check is doing, while it runs.
    pub(super) fn inspecting_stage(&self) -> Option<&'static str> {
        self.background.inspecting.stage()
    }

    /// Cancel: stop the check, and do not start it again for this revision.
    pub(super) fn cancel_inspection(&mut self) {
        self.background.inspecting.cancel();
        self.background.held = Some(self.workspace.revision());
    }

    /// Weigh the model as built and in every saved pose (PRD §24), on a
    /// worker with copies of the model, the rig and the poses.
    pub(super) fn compare_in_background(&mut self) {
        let key = self.background_key();
        if self.background.comparing.is_running_for(&key) {
            return;
        }
        let joined = self.joined_links();
        let (model, catalog) = (self.workspace.model().clone(), self.catalog.clone());
        let (rig, poses) = (self.rig.clone(), self.poses.clone());
        let job = jobs::spawn("poses", move |ticket| {
            ticket.stage("Indexing the parts");
            let mut workspace = Workspace::new();
            workspace.load_model(&catalog, model);
            ticket.check().ok()?;
            ticket.stage("Weighing each pose");
            let model = workspace.model();
            let weigh = |moved: &std::collections::HashMap<PartInstanceId, litor_model::Transform>| {
                let shown = litor_build::posed::posed_model(model, moved);
                let view = litor_build::posed::View::of_posed(&catalog, &shown, moved.keys().copied().collect(), None);
                workspace.analyze_posed_with(&catalog, &view, &joined)
            };
            let reports = litor_build::stability::compare(model, &rig, &poses, &weigh);
            ticket.check().ok()?;
            Some(reports)
        });
        self.background.comparing.start(key, job);
    }

    /// Whether the pose comparison is running for the model as it stands.
    pub(super) fn comparing_now(&self) -> bool {
        self.background.comparing.is_running_for(&self.background_key())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use litor_model::{Orientation, PartInstance, Pos, StepId};

    /// Two bricks in the same place, and one beside them.
    fn crowded(catalog: &Catalog) -> Model {
        let brick = catalog.find("3001").unwrap_or(litor_model::PartId(0));
        let mut model = Model::new();
        for x in [0, 0, 8] {
            let id = model.allocate_id();
            model.insert(PartInstance::on_grid(id, brick, 4, Pos::from_cells(x, 0, 0), Orientation::IDENTITY, StepId::FIRST));
        }
        model
    }

    #[test]
    fn the_worker_finds_what_the_live_workspace_finds() {
        let catalog = Catalog::new();
        let model = crowded(&catalog);
        let mut live = Workspace::new();
        live.load_model(&catalog, model.clone());
        let exempt = HashSet::new();
        let job = jobs::spawn("test", {
            let (catalog, model, exempt) = (Arc::new(Catalog::new()), model.clone(), exempt.clone());
            move |ticket| inspect(&catalog, model, &exempt, &Mutex::default(), ticket)
        });
        let found = job.wait().expect("finishes");
        assert_eq!(found.collisions, live.collisions(&catalog, &exempt));
        assert!(!found.collisions.is_empty(), "the two bricks in one place overlap");
    }

    #[test]
    fn a_check_that_lands_after_an_edit_is_not_shown() {
        // A check started at revision 3; the builder places a part, and the
        // model is at revision 4 when it lands.
        let catalog = Arc::new(Catalog::new());
        let model = crowded(&catalog);
        let mut checks: Keyed<Key, Inspection> = Keyed::default();
        let at = Arc::as_ptr(&catalog) as usize;
        let shared = catalog.clone();
        let job = jobs::spawn("test", move |ticket| inspect(&shared, model, &HashSet::new(), &Mutex::default(), ticket));
        checks.start((3, at), job);
        std::thread::sleep(Duration::from_millis(100));
        assert!(checks.poll(&(4, at)).is_none(), "rev 3's overlaps are not rev 4's");
        assert!(!checks.is_running());
        // Nor is one worked out against a library that has since been
        // swapped in, at the same revision.
        let shared = catalog.clone();
        let model = crowded(&catalog);
        checks.start((4, at), jobs::spawn("test", move |ticket| inspect(&shared, model, &HashSet::new(), &Mutex::default(), ticket)));
        let new = Arc::new(Catalog::new());
        assert!(checks.poll(&(4, Arc::as_ptr(&new) as usize)).is_none());
    }
}
