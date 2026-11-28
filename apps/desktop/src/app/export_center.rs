//! The export center (U07), as the app runs it. The drawing is
//! `ui/export.rs`; the LDraw writing is `litor_io::write`, fed by
//! `litor_build::export`.
//!
//! Every kind writes one file on this Mac, or — for shots — hands the work
//! to PHOTO's render queue, which writes its own. Nothing is uploaded, and
//! nothing about the open project changes: a `.litor` copy is a copy, and
//! the document stays where it was.

use std::path::{Path, PathBuf};

use super::LitorApp;
use super::command::Command;
use super::shell::BottomTab;
use crate::i18n::{plural, t, tf};
use crate::ui::export::{self as view, ExportAction, ExportForm, ExportView, Kind, Progress};

/// Everything the dialog keeps while the app runs.
#[derive(Default)]
pub(super) struct ExportCenter {
    pub(super) open: bool,
    form: ExportForm,
    /// What the chosen kind would write, worked out for a form and a
    /// document revision.
    estimate: Option<(ExportForm, u64, Estimate)>,
    progress: Progress,
}

#[derive(Debug, Clone, Default)]
struct Estimate {
    bytes: u64,
    parts: usize,
    steps: usize,
}

impl LitorApp {
    /// **The hook the menu and the shortcut call.**
    pub(super) fn open_export(&mut self) {
        self.export.open = true;
        self.export.progress = Progress::NotStarted;
        if self.export.form.path.is_empty() || self.export_target_moved() {
            let ext = self.export.form.kind.extension().unwrap_or("ldr");
            self.export.form.path = self.export_folder().join(format!("{}.{ext}", self.export_name())).display().to_string();
        }
    }

    /// The model's name, for the file and its header.
    fn export_name(&self) -> String {
        self.document
            .as_ref()
            .and_then(|p| p.file_stem())
            .map_or_else(|| t("Untitled").to_owned(), |n| n.to_string_lossy().into_owned())
    }

    /// Beside the project, or in the folder Preferences names.
    fn export_folder(&self) -> PathBuf {
        match self.document.as_ref().and_then(|p| p.parent()) {
            Some(parent) => parent.to_path_buf(),
            None => self.settings.general.resolved_directory(),
        }
    }

    /// Whether the remembered path belongs to another model.
    fn export_target_moved(&self) -> bool {
        let stem = Path::new(&self.export.form.path).file_stem().map(|s| s.to_string_lossy().into_owned());
        stem.as_deref() != Some(self.export_name().as_str())
    }

    /// The model in the reader's shape, with the form's placeholders.
    fn exchange(&self, form: &ExportForm) -> litor_io::Imported {
        let placeholders: &[litor_build::import::MissingPart] =
            if form.leave_out_placeholders { &[] } else { &self.missing_parts };
        litor_build::export::to_exchange(self.workspace.model(), &self.catalog, placeholders, &self.export_name())
    }

    fn write_options(&self, form: &ExportForm) -> litor_io::WriteOptions {
        let assemblies = if form.kind == Kind::Mpd && !form.mpd_flatten {
            litor_io::Assemblies::Keep
        } else {
            litor_io::Assemblies::Flatten
        };
        litor_io::WriteOptions { name: self.export_name(), assemblies, steps: form.steps }
    }

    /// The bytes the chosen kind would write. `None` for the kinds that do
    /// not write one file.
    fn export_bytes(&self, form: &ExportForm) -> Option<Vec<u8>> {
        match form.kind {
            Kind::Ldr | Kind::Mpd => {
                Some(litor_io::to_ldr(&self.exchange(form), &self.write_options(form)).into_bytes())
            }
            Kind::LitorCopy => {
                let name = Path::new(&form.path)
                    .file_stem()
                    .map_or_else(|| self.export_name(), |n| n.to_string_lossy().into_owned());
                Some(self.document_json_named(&name).into_bytes())
            }
            _ => None,
        }
    }

    /// The estimate, worked out once per form and document revision.
    fn export_estimate(&mut self) -> Estimate {
        let revision = self.document_revision();
        if let Some((form, at, estimate)) = &self.export.estimate
            && *form == self.export.form
            && *at == revision
        {
            return estimate.clone();
        }
        let form = self.export.form.clone();
        let bytes = self.export_bytes(&form).map_or(0, |b| b.len() as u64);
        let (parts, steps) = match form.kind {
            Kind::Ldr | Kind::Mpd => {
                let exchange = self.exchange(&form);
                (exchange.parts.len(), litor_io::write::written_steps(&exchange, &self.write_options(&form)))
            }
            _ => (self.workspace.model().len(), self.workspace.model().steps().len()),
        };
        let estimate = Estimate { bytes, parts, steps };
        self.export.estimate = Some((form, revision, estimate.clone()));
        estimate
    }

    /// **The hook `ui()` calls:** the dialog, when it is open.
    pub(super) fn export_dialog(&mut self, ctx: &egui::Context) {
        if !self.export.open {
            return;
        }
        let estimate = self.export_estimate();
        let under = if self.doc_revision_saved > 0 {
            tf("{name} · rev {rev}", &[("name", &self.export_name()), ("rev", &self.doc_revision_saved)])
        } else {
            tf("{name} · not saved yet", &[("name", &self.export_name())])
        };
        let result_name = Path::new(&self.export.form.path)
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let mut detail = format!(
            "{} · {} · {}",
            view::size_words(estimate.bytes),
            plural(estimate.parts, "{n} part", "{n} parts"),
            plural(estimate.steps, "{n} step", "{n} steps")
        );
        if self.export.form.kind == Kind::LitorCopy {
            detail.push_str(t(" · rig, poses and shots"));
        }
        let progress = self.export.progress.clone();
        let mut form = self.export.form.clone();
        let view = ExportView {
            under: &under,
            placeholders: self.missing_parts.len(),
            result_name: &result_name,
            result_detail: &detail,
            shots: self.shots.len(),
            has_model: !self.workspace.model().is_empty(),
            progress: &progress,
        };
        let action = view::export_center(ctx, &mut form, &view);
        self.export.form = form;
        match action {
            Some(ExportAction::Close) => self.export.open = false,
            Some(ExportAction::Changed) => self.export.progress = Progress::NotStarted,
            Some(ExportAction::Browse) => self.browse_export(),
            Some(ExportAction::Export) => self.export_now(),
            None => {}
        }
    }

    /// The system's save panel, for the chosen kind.
    fn browse_export(&mut self) {
        let Some(ext) = self.export.form.kind.extension() else { return };
        let current = PathBuf::from(&self.export.form.path);
        let folder = current.parent().map(Path::to_path_buf).unwrap_or_else(|| self.export_folder());
        let file = current
            .file_name()
            .map_or_else(|| format!("{}.{ext}", self.export_name()), |n| n.to_string_lossy().into_owned());
        let picked = rfd::FileDialog::new()
            .add_filter(ext, &[ext])
            .set_directory(folder)
            .set_file_name(file)
            .set_title(t("Export to"))
            .save_file();
        if let Some(path) = picked {
            self.export.form.path = path.display().to_string();
            self.export.progress = Progress::NotStarted;
        }
    }

    /// Write the file, or hand the shots to PHOTO.
    fn export_now(&mut self) {
        let form = self.export.form.clone();
        if form.kind == Kind::Shots {
            self.export.open = false;
            self.run(Command::RenderShots);
            self.shell.show(super::Tab::Photo, BottomTab::RenderQueue);
            self.shell.set_open(super::Tab::Photo, true);
            return;
        }
        let path = PathBuf::from(&form.path);
        self.export.progress = match self.write_export(&form, &path) {
            Ok(bytes) => {
                let file = path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                self.status = tf(
                    "Exported {path} · {size} · nothing was uploaded.",
                    &[("path", &path.display()), ("size", &view::size_words(bytes))],
                );
                Progress::Done { file, bytes }
            }
            Err(why) => {
                self.status = tf("Export failed — {e}", &[("e", &why)]);
                Progress::Failed(why)
            }
        };
    }

    fn write_export(&self, form: &ExportForm, path: &Path) -> Result<u64, String> {
        if form.path.trim().is_empty() {
            return Err(t("choose where to save it first").into());
        }
        if form.kind == Kind::LitorCopy && self.document.as_deref() == Some(path) {
            return Err(t("that is the open project · choose another name for the copy").into());
        }
        let bytes = self.export_bytes(form).ok_or_else(|| t("this kind writes no file").to_owned())?;
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        crate::storage::write_atomic(path, &bytes).map_err(|e| e.to_string())?;
        Ok(bytes.len() as u64)
    }
}
