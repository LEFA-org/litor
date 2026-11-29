//! History: checkpoints, old revisions reopened, and the session summary —
//! the app side of `litor_build::revision`. PRD §44–48.

use crate::i18n::{t, tf};
use crate::ui::kit::{self, Tip};
use litor_build::revision;

use super::{LitorApp, Pending};

/// This sitting at the model: when it began, and the model then.
#[derive(Debug)]
pub struct Session {
    pub started: std::time::Instant,
    pub baseline: Option<litor_model::Model>,
    pub open: bool,
    pub note: String,
}

impl Default for Session {
    fn default() -> Self {
        Self { started: std::time::Instant::now(), baseline: None, open: false, note: String::new() }
    }
}

impl LitorApp {
    /// Start counting a new sitting from the model as it is now.
    pub(super) fn begin_session(&mut self) {
        self.session = Session { baseline: Some(self.workspace.model().clone()), ..Session::default() };
        self.last_side_digest = Some(self.side_digest());
    }

    /// The rig corrections, poses and shots as text, for telling whether a
    /// save changed them.
    pub(super) fn side_digest(&self) -> (String, String, String) {
        let mut tuning: Vec<String> = self.rig_edits.tuning.iter().map(|(k, t)| format!("{k:?}{t:?}")).collect();
        tuning.sort();
        let rig = format!(
            "{:?}",
            (&self.rig_edits.cuts, sorted(&self.rig_edits.welds), &self.rig_edits.bonds, tuning, self.rig_edits.root, &self.rig_edits.effectors)
        );
        let poses = format!("{:?}", self.poses);
        let shots = self.shots.iter().filter_map(|s| serde_json::to_string(s).ok()).collect::<Vec<_>>().join("\n");
        (rig, poses, shots)
    }

    /// A small picture of the model as it stands, for the build log.
    pub(super) fn log_thumbnail(&self) -> Option<Vec<u8>> {
        if self.workspace.model().is_empty() {
            return None;
        }
        // The model as BUILD has it, not as an applied shot shows it.
        let subject = self.subject_of(&litor_photo::stage::Stage::default(), &self.posed, &|part| part.hidden);
        let size = (320, 180);
        let mut scene = self.scene;
        scene.aspect = litor_photo::AspectRatio::Landscape169;
        let pixels =
            crate::ui::photo::render_photo(&self.device, &self.queue, &self.catalog, &subject, &scene, &self.camera, size, self.env_image.as_ref())
                .ok()?;
        crate::ui::photo::encode_png(&pixels, size.0, size.1).ok()
    }

    /// Rebuild an old revision and open it as a new, unsaved model.
    ///
    /// Unsaved on purpose: Save then asks where, so looking at Day 8 can never
    /// write over today.
    pub(super) fn open_revision(&mut self, target: u64) {
        let Some(document) = self.document.clone() else { return };
        let snapshot = |name: &str| -> Result<litor_model::Model, String> {
            let json = crate::storage::read_object(&document, name).map_err(|e| e.to_string())?;
            litor_build::project::from_json(&json, |d| self.catalog.find(d), |p| self.catalog.size(p).extent())
                .map(|(model, _)| model)
                .map_err(|e| e.to_string())
        };
        let model = match revision::reconstruct(&self.build_log, target, &snapshot, &|d| self.catalog.find(d)) {
            Ok(model) => model,
            Err(e) => {
                self.status = tf("Cannot open revision {rev} — {e}", &[("rev", &target), ("e", &e)]);
                return;
            }
        };
        let name = document.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        self.workspace.load_model(&self.catalog, model);
        self.undo_log.clear(&self.workspace);
        self.selection.clear();
        self.document = None;
        self.lefa_link = None;
        self.build_log.clear();
        self.doc_revision_saved = 0;
        self.last_written = None;
        self.current_step = self.workspace.model().last_step();
        self.rebuild_rig_quietly();
        self.frame_loaded();
        self.begin_session();
        self.status = tf(
            "{name} as it was at revision {rev} — {n} parts. A new model: Save asks where.",
            &[("name", &name), ("rev", &target), ("n", &self.workspace.model().len())],
        );
    }

    /// Ask before opening a revision over unsaved work.
    pub(super) fn ask_open_revision(&mut self, target: u64) {
        self.guard(Pending::Revision(target));
    }

    /// PRD §47: what this sitting did, a note, and a revision to keep it.
    pub(super) fn session_window(&mut self, ctx: &egui::Context) {
        if !self.session.open {
            return;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.session.open = false;
            return;
        }
        let designation = |p: litor_model::PartId| self.catalog.designation(p).to_string();
        let stats = self
            .session
            .baseline
            .as_ref()
            .map(|before| revision::BuildStats::of(&revision::diff(before, self.workspace.model(), &designation)))
            .unwrap_or_default();
        let steps_then = self.session.baseline.as_ref().map_or(0, |m| m.steps().len());
        let steps_now = self.workspace.model().steps().len();
        let minutes = self.session.started.elapsed().as_secs() / 60;
        let mut open = true;
        let mut sync = false;
        let window = egui::Window::new(t("Session")).id(egui::Id::unique("litor.session"));
        window.open(&mut open).collapsible(false).resizable(false).show(ctx, |ui| {
            ui.label(egui::RichText::new(t("SESSION")).size(crate::theme::text::LABEL).color(crate::theme::INK_MUTED));
            super::kv(ui, t("Added"), &tf("+{n} parts", &[("n", &stats.added)]));
            super::kv(ui, t("Removed"), &tf("-{n} parts", &[("n", &stats.removed)]));
            super::kv(ui, t("Moved / painted"), &format!("{} / {}", stats.moved, stats.painted));
            super::kv(ui, t("Steps"), &format!("{:+}", steps_now as i64 - steps_then as i64));
            super::kv(ui, t("Time"), &tf("{h}h {m}m", &[("h", &(minutes / 60)), ("m", &format!("{:02}", minutes % 60))]));
            ui.add(
                kit::TextEdit::multiline(&mut self.session.note)
                    .hint_text(t("Add a note"))
                    .desired_rows(2)
                    .desired_width(260.0),
            );
            ui.horizontal(|ui| {
                if kit::button(ui, t("Sync progress"))
                    .tip(t("Save a revision with this note to the build log beside the project"))
                    .clicked()
                {
                    sync = true;
                }
            });
            ui.label(
                egui::RichText::new(t(
                    "Local save is not a public build log: this is kept on this machine. There is no LEFA service to send it to yet.",
                ))
                .size(crate::theme::text::LABEL)
                .color(crate::theme::INK_MUTED),
            );
        });
        self.session.open = open;
        if sync {
            self.revision_note = std::mem::take(&mut self.session.note);
            self.save_project();
            if self.document.is_some() && !self.is_dirty() {
                self.session.open = false;
                self.status =
                    tf("Progress recorded as revision {rev} — kept on this machine.", &[("rev", &self.doc_revision_saved)]);
                self.begin_session();
            }
        }
    }
}

fn sorted(set: &std::collections::HashSet<litor_build::rig::PartPair>) -> Vec<litor_build::rig::PartPair> {
    let mut v: Vec<_> = set.iter().copied().collect();
    v.sort_unstable();
    v
}
