//! The History drawer (U02), as the app runs it: the revision log beside the
//! document, each revision against the working copy, compare in the
//! viewport, and restore. The drawing is `ui/history.rs`.
//!
//! **Restore never overwrites.** The old model is loaded and saved as a new
//! revision on top of the log; unsaved work is saved as a revision of its own
//! first. Every revision that was there is still there afterwards.
//!
//! Compare is the viewport's two cheap tricks and nothing new: the parts the
//! working copy added carry the same warm edge a step's new parts do, and the
//! parts it removed are drawn as ghosts where they were.

use std::collections::{HashMap, HashSet};

use litor_build::revision;
use litor_model::{Model, PartId, PartInstanceId};
use litor_render::Instance;

use super::LitorApp;
use crate::i18n::{plural, t, tf};
use crate::theme;
use crate::ui::history::{self as view, CompareView, Detail, DiffSummary, HistoryAction, HistoryView, RevisionRow, WorkingCopy};

/// Everything the drawer keeps while the app runs.
#[derive(Default)]
pub(super) struct HistoryDrawer {
    pub(super) open: bool,
    selected: Option<u64>,
    /// The selected revision, rebuilt, and what it is against the working
    /// copy at a workspace revision.
    detail: Option<Opened>,
    /// The working copy's change count, at a document revision.
    working: Option<(u64, u64, WorkingCopy)>,
    writing_note: bool,
    note: String,
    compare: Option<Compare>,
    /// The document all of the above is about.
    document: Option<std::path::PathBuf>,
    /// The revision being restored, while its save is being written.
    restoring: Option<u64>,
}

struct Opened {
    revision: u64,
    model: Result<Model, String>,
    /// The workspace revision the detail was worked out at.
    at: u64,
    detail: Detail,
}

/// The viewport's compare mode.
struct Compare {
    revision: u64,
    old: Model,
    at: u64,
    added: HashSet<PartInstanceId>,
    ghosts: Vec<(PartId, Instance)>,
    view: CompareView,
}

impl LitorApp {
    /// **The hook the menu, the shortcut and the Revisions tab call.**
    pub(super) fn toggle_history(&mut self) {
        self.history.open = !self.history.open;
        if self.history.open && self.history.selected.is_none() {
            self.history.selected = self.build_log.last().map(|r| r.revision);
        }
    }

    /// **The hook `record_revision` calls:** a restore is recorded with a
    /// whole snapshot, which the structural marker asks for.
    pub(super) fn history_restore_marker(&mut self) -> Option<revision::DeltaOp> {
        let target = self.history.restoring.take()?;
        Some(revision::DeltaOp::SubmodelChange { what: format!("restored rev {target}") })
    }

    /// Start over when another document is open: a revision number means
    /// nothing outside its own log.
    fn follow_document(&mut self) {
        if self.history.document == self.document {
            return;
        }
        let open = self.history.open;
        self.exit_compare();
        self.history = HistoryDrawer { open, document: self.document.clone(), ..HistoryDrawer::default() };
        if open {
            self.history.selected = self.build_log.last().map(|r| r.revision);
        }
    }

    pub(super) fn open_history(&mut self) {
        if !self.history.open {
            self.toggle_history();
        }
    }

    /// Rebuild a revision from the log and its snapshots.
    pub(super) fn rebuild_revision(&self, target: u64) -> Result<Model, String> {
        let Some(document) = self.document.clone() else {
            return Err(t("the model is not saved to a file").into());
        };
        let snapshot = |name: &str| -> Result<Model, String> {
            let json = crate::storage::read_object(&document, name).map_err(|e| e.to_string())?;
            litor_build::project::from_json(&json, |d| self.catalog.find(d), |p| self.catalog.size(p).extent())
                .map(|(model, _)| model)
                .map_err(|e| e.to_string())
        };
        revision::reconstruct(&self.build_log, target, &snapshot, &|d| self.catalog.find(d)).map_err(|e| e.to_string())
    }

    /// The working copy against the last revision written.
    fn working_copy(&mut self) -> WorkingCopy {
        let key = (self.document_revision(), self.doc_revision_saved);
        if let Some((a, b, w)) = self.history.working
            && (a, b) == key
        {
            return w;
        }
        let dirty = self.is_dirty();
        let designation = |p: PartId| self.catalog.designation(p).to_string();
        let parts = match &self.last_written {
            Some(before) => revision::diff(before, self.workspace.model(), &designation).len(),
            None => self.workspace.model().len(),
        };
        // The rig, the poses and the shots are saved with the model too.
        let side = match &self.last_side_digest {
            Some(before) => {
                let now = self.side_digest();
                usize::from(before.0 != now.0) + usize::from(before.1 != now.1) + usize::from(before.2 != now.2)
            }
            None => 0,
        };
        let changes = if dirty { (parts + side).max(1) } else { 0 };
        let since = (self.doc_revision_saved > 0).then_some(self.doc_revision_saved);
        let w = WorkingCopy { changes, since, dirty };
        self.history.working = Some((key.0, key.1, w));
        w
    }

    /// The log as rows, newest first.
    fn revision_rows(&self) -> Vec<RevisionRow> {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let offset = super::import_flow::utc_offset();
        self.build_log
            .iter()
            .rev()
            .map(|r| {
                let noted = !r.note.trim().is_empty();
                let name = if noted {
                    r.note.trim().to_owned()
                } else if r.parent.is_none() {
                    t("First save").to_owned()
                } else {
                    t("Saved").to_owned()
                };
                let changes = r.delta.len();
                let size = if changes > 0 {
                    plural(changes, "{n} change", "{n} changes")
                } else {
                    plural(r.stats.parts, "{n} part", "{n} parts")
                };
                let kind = if noted { t("Checkpoint") } else { t("Save") };
                RevisionRow { revision: r.revision, name, meta: format!("{kind} · {} · {size}", view::when(now, r.at, offset)) }
            })
            .collect()
    }

    /// The selected revision against the working copy, worked out again
    /// when either changes.
    fn refresh_detail(&mut self) {
        let Some(target) = self.history.selected else {
            self.history.detail = None;
            return;
        };
        let at = self.workspace.revision();
        let restore_as = self.doc_revision_saved + 1 + u64::from(self.is_dirty());
        if let Some(opened) = &mut self.history.detail
            && opened.revision == target
        {
            opened.detail.restore_as = restore_as;
            if opened.at == at {
                return;
            }
        } else {
            let model = self.rebuild_revision(target);
            self.history.detail = Some(Opened {
                revision: target,
                model,
                at: u64::MAX,
                detail: Detail { revision: target, diff: Err(String::new()), restore_as },
            });
        }
        let opened = self.history.detail.as_mut().expect("just made");
        opened.at = at;
        opened.detail.diff = match &opened.model {
            Ok(old) => Ok(summary(old, self.workspace.model(), &|p| self.catalog.designation(p).to_string())),
            Err(why) => Err(why.clone()),
        };
    }

    /// **The hook `ui()` calls**, after the viewport: the drawer over the
    /// workspace's right side, and the compare bar over the viewport.
    pub(super) fn history_overlays(&mut self, ctx: &egui::Context, viewport: egui::Rect) {
        self.follow_document();
        if self.refresh_compare() {
            ctx.request_repaint();
        }
        if let Some(compare) = &self.history.compare {
            let view = compare.view;
            let mut exit = false;
            egui::Area::new(egui::Id::unique("litor.history.compare"))
                .order(egui::Order::Foreground)
                .pivot(egui::Align2::CENTER_BOTTOM)
                .fixed_pos(egui::pos2(viewport.center().x, viewport.bottom() - theme::space::XXL))
                .show(ctx, |ui| exit = view::compare_bar(ui, view));
            if exit {
                self.exit_compare();
            }
        }
        if !self.history.open {
            return;
        }
        self.refresh_detail();
        let working = self.working_copy();
        let rows = self.revision_rows();
        let project = self
            .document
            .as_ref()
            .and_then(|p| p.file_stem())
            .map_or_else(|| t("Untitled").to_owned(), |n| n.to_string_lossy().into_owned());
        let autosave = if self.settings.files.autosave {
            tf(
                "Autosaves a recovery copy every {n} min · only Save writes a revision",
                &[("n", &(self.settings.files.interval().as_secs() / 60))],
            )
        } else {
            t("Autosave is off · only Save writes a revision").to_owned()
        };
        let screen = ctx.content_rect();
        let top = screen.top() + super::shell::TOP_BAR;
        let bottom = screen.bottom() - super::shell::STATUS_BAR;
        let rect = egui::Rect::from_min_max(egui::pos2(screen.right() - view::WIDTH, top), egui::pos2(screen.right(), bottom));
        let comparing = self.history.compare.as_ref().map(|c| c.revision);
        let detail = self.history.detail.as_ref().map(|o| o.detail.clone());
        let selected = self.history.selected;
        let writing_note = self.history.writing_note;
        let has_document = self.document.is_some();
        // LEFA's revisions beside these, when the model is linked (LF-13).
        let lefa = self.lefa_history();
        let lefa_view = lefa.as_ref().map(|l| l.view());
        let mut note = std::mem::take(&mut self.history.note);
        let mut action = None;
        egui::Area::new(egui::Id::unique("litor.history.drawer"))
            .order(egui::Order::Foreground)
            .fixed_pos(rect.min)
            .show(ctx, |ui| {
                egui::Frame::NONE
                    .fill(theme::PANEL)
                    .stroke(egui::Stroke::new(1.0, theme::HAIRLINE))
                    .shadow(ultima_egui::shadow(ultima_egui::tokens::shadow::S700))
                    .show(ui, |ui| {
                        ui.set_width(rect.width());
                        ui.set_height(rect.height());
                        let view = HistoryView {
                            project: &project,
                            has_document,
                            working,
                            rows: &rows,
                            selected,
                            detail: detail.as_ref(),
                            writing_note,
                            comparing,
                            autosave: &autosave,
                            lefa: lefa_view.as_ref(),
                        };
                        action = view::drawer(ui, &view, &mut note);
                    });
            });
        self.history.note = note;
        if let Some(action) = action {
            self.history_action(action);
        }
    }

    fn history_action(&mut self, action: HistoryAction) {
        match action {
            HistoryAction::Close => {
                self.history.open = false;
                self.history.writing_note = false;
            }
            HistoryAction::Select(revision) => {
                self.history.selected = if self.history.selected == Some(revision) { None } else { Some(revision) };
            }
            HistoryAction::StartCheckpoint => self.history.writing_note = true,
            HistoryAction::CancelCheckpoint => {
                self.history.writing_note = false;
                self.history.note.clear();
            }
            HistoryAction::SaveCheckpoint => {
                self.revision_note = std::mem::take(&mut self.history.note).trim().to_owned();
                self.history.writing_note = false;
                self.save_project();
                if !self.is_dirty() && self.document.is_some() {
                    self.history.selected = Some(self.doc_revision_saved);
                    self.status =
                        tf("Checkpoint saved as rev {rev} · kept on this Mac.", &[("rev", &self.doc_revision_saved)]);
                }
            }
            HistoryAction::Compare(revision) => self.start_compare(revision),
            HistoryAction::ExitCompare => self.exit_compare(),
            HistoryAction::Restore(revision) => self.restore_revision(revision),
            HistoryAction::Settings => self.settings_window.open = true,
            HistoryAction::Source(source) => self.lefa_history_source(source),
            HistoryAction::Lefa(action) => self.lefa_history_action(action),
        }
    }

    // -- compare -------------------------------------------------------------

    fn start_compare(&mut self, revision: u64) {
        let old = match self.history.detail.as_ref().filter(|o| o.revision == revision).map(|o| o.model.clone()) {
            Some(Ok(model)) => model,
            Some(Err(why)) => {
                self.status = tf("Cannot compare with rev {rev} — {why}", &[("rev", &revision), ("why", &why)]);
                return;
            }
            None => match self.rebuild_revision(revision) {
                Ok(model) => model,
                Err(why) => {
                    self.status = tf("Cannot compare with rev {rev} — {why}", &[("rev", &revision), ("why", &why)]);
                    return;
                }
            },
        };
        self.history.compare = Some(Compare {
            revision,
            old,
            at: u64::MAX,
            added: HashSet::new(),
            ghosts: Vec::new(),
            view: CompareView { revision, ..CompareView::default() },
        });
        self.refresh_compare();
    }

    fn exit_compare(&mut self) {
        if self.history.compare.take().is_some() {
            // The flags were baked into the last upload.
            self.uploaded = None;
        }
    }

    /// Work the comparison out again when the working copy has changed.
    /// Whether it did.
    fn refresh_compare(&mut self) -> bool {
        let at = self.workspace.revision();
        let Some(compare) = &mut self.history.compare else { return false };
        if compare.at == at {
            return false;
        }
        let now = self.workspace.model();
        let before: HashMap<PartInstanceId, &litor_model::PartInstance> = compare.old.iter().map(|i| (i.id, i)).collect();
        let mut added = HashSet::new();
        let mut moved = 0;
        for inst in now.iter() {
            match before.get(&inst.id) {
                None => {
                    added.insert(inst.id);
                }
                Some(was) if was.placement != inst.placement => moved += 1,
                Some(_) => {}
            }
        }
        let mut ghosts = Vec::new();
        for was in compare.old.iter() {
            if now.get(was.id).is_none() {
                let extent = self.catalog.size(was.part).extent();
                let mut colour = self.catalog.color(was.color).linear();
                colour[3] = self.settings.viewport.ghost_opacity;
                ghosts.push((was.part, Instance::new(was.model_matrix(extent), colour, 0)));
            }
        }
        compare.view = CompareView { revision: compare.revision, added: added.len(), removed: ghosts.len(), moved };
        compare.added = added;
        compare.ghosts = ghosts;
        compare.at = at;
        // The added parts' edges are part of the upload.
        self.uploaded = None;
        true
    }

    /// **The viewport's hook:** whether a part is one the working copy added
    /// since the revision being compared.
    pub(super) fn compare_added(&self, id: PartInstanceId) -> bool {
        self.history.compare.as_ref().is_some_and(|c| c.added.contains(&id))
    }

    /// **The viewport's hook:** the parts the working copy removed, as ghosts.
    pub(super) fn compare_ghosts(&self) -> &[(PartId, Instance)] {
        self.history.compare.as_ref().map_or(&[], |c| &c.ghosts)
    }

    // -- restore -------------------------------------------------------------

    /// Bring an old revision back as a new one on top of the log.
    fn restore_revision(&mut self, target: u64) {
        let Some(path) = self.document.clone() else { return };
        let old = match self.rebuild_revision(target) {
            Ok(model) => model,
            Err(why) => {
                self.status = tf("Cannot restore rev {rev} — {why}", &[("rev", &target), ("why", &why)]);
                return;
            }
        };
        // Unsaved work is a revision too, before anything is replaced.
        let mut kept = None;
        if self.is_dirty() {
            self.revision_note = format!("Before restoring rev {target}");
            self.save_to(&path);
            if self.is_dirty() {
                // The save failed and said why; nothing has changed.
                return;
            }
            kept = Some(self.doc_revision_saved);
        }
        self.workspace.load_model(&self.catalog, old);
        self.undo_log.clear(&self.workspace);
        self.selection.clear();
        self.current_step = self.workspace.model().last_step();
        self.rebuild_rig_quietly();
        self.revision_note = format!("Restored rev {target}");
        self.history.restoring = Some(target);
        self.save_to(&path);
        self.history.restoring = None;
        self.exit_compare();
        self.history.detail = None;
        self.history.working = None;
        self.history.selected = Some(self.doc_revision_saved);
        self.uploaded = None;
        self.status = match kept {
            Some(kept) => tf(
                "Rev {target} restored as rev {rev} · your unsaved work is rev {kept} · nothing was overwritten.",
                &[("target", &target), ("rev", &self.doc_revision_saved), ("kept", &kept)],
            ),
            None => tf(
                "Rev {target} restored as rev {rev} · nothing was overwritten.",
                &[("target", &target), ("rev", &self.doc_revision_saved)],
            ),
        };
    }
}

/// An old model against the working copy.
fn summary(old: &Model, now: &Model, designation: &impl Fn(PartId) -> String) -> DiffSummary {
    let stats = revision::BuildStats::of(&revision::diff(old, now, designation));
    let carried = now.iter().filter(|i| old.get(i.id).is_some()).count();
    DiffSummary {
        added: stats.added,
        removed: stats.removed,
        moved: stats.moved,
        painted: stats.painted,
        steps: now.steps().len() as i64 - old.steps().len() as i64,
        carried,
        total: now.len(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use litor_model::{Orientation, PartInstance, Pos, StepId};

    fn brick(id: u64, x: i32) -> PartInstance {
        PartInstance::on_grid(PartInstanceId(id), PartId(0), 4, Pos::from_cells(x, 0, 0), Orientation::IDENTITY, StepId::FIRST)
    }

    #[test]
    fn a_revision_against_now_counts_what_came_went_and_moved() {
        let mut old = Model::new();
        for (id, x) in [(0, 0), (1, 4), (2, 8)] {
            old.insert(brick(id, x));
        }
        let mut now = old.clone();
        now.remove(PartInstanceId(2));
        now.get_mut(PartInstanceId(1)).expect("there").placement = brick(1, 12).placement;
        now.insert(brick(7, 20));
        now.insert(brick(8, 24));
        now.add_step("Step 2");

        let d = summary(&old, &now, &|_| "3001".to_owned());
        assert_eq!((d.added, d.removed, d.moved, d.steps), (2, 1, 1, 1));
        // Two of the four parts now were there then.
        assert_eq!((d.carried, d.total), (2, 4));
    }
}
