//! Opening a project file, and what happens when it will not open.
//!
//! A project that does not read used to end at "Open failed" — true, and no
//! help to someone whose model is in it. Every save keeps the version it
//! replaces beside the file (`storage::save_document`), and a session that
//! did not end cleanly leaves its autosave, so a damaged file usually has a
//! whole copy close by. When it does, Open says so and offers it.

use std::path::{Path, PathBuf};

use super::LitorApp;
use crate::i18n::{t, tf};
use crate::storage::{self, Fallback};
use crate::ui::dialogs::{self, RescueChoice, RescueView};

/// What Open is in the middle of.
#[derive(Default)]
pub struct OpenFlow {
    /// A project that would not open, waiting for the builder to pick a copy.
    pub rescue: Option<Rescue>,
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
    pub(super) fn open_dialogs(&mut self, ctx: &egui::Context) {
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
