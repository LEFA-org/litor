//! The export center (U07), as the app runs it. The drawing is
//! `ui/export.rs`; the LDraw writing is `litor_io::write`, fed by
//! `litor_build::export`; a Studio file is the same model put in the plain
//! ZIP current Studio saves, by `litor_io::studio`; the parts lists are
//! `litor_build::bom`.
//!
//! Every kind writes one file on this Mac, or — for shots — hands the work
//! to PHOTO's render queue, which writes its own. Nothing is uploaded, and
//! nothing about the open project changes: a `.litor` copy is a copy, and
//! the document stays where it was. The analysis results are
//! `litor_build::report`, made from what ANALYZE shows; what LEFA would take
//! of them is not decided, so they go to a file and nowhere else.

use std::path::{Path, PathBuf};

use super::LitorApp;
use super::command::Command;
use super::shell::BottomTab;
use crate::i18n::{plural, t, tf};
use crate::ui::export::{self as view, ExportAction, ExportForm, ExportView, Kind, ListSummary, Progress};
use litor_build::bom::{self, Scope};
use litor_model::{PartInstanceId, SubmodelId};

/// Everything the dialog keeps while the app runs.
#[derive(Default)]
pub(super) struct ExportCenter {
    pub(super) open: bool,
    form: ExportForm,
    /// What the chosen kind would write, worked out for a form, a document
    /// revision and the parts a list's scope reads.
    estimate: Option<(EstimateKey, Estimate)>,
    progress: Progress,
}

#[derive(Debug, Clone, Default)]
struct Estimate {
    bytes: u64,
    parts: usize,
    steps: usize,
    /// For a parts list: what it holds.
    list: Option<ListSummary>,
}

/// What an estimate was worked out for. The selection and the submodel are
/// in it because a list's scope reads them and neither is a revision.
type EstimateKey = (ExportForm, u64, Vec<PartInstanceId>, Option<SubmodelId>);

impl LitorApp {
    /// **The hook the menu and the shortcut call.**
    pub(super) fn open_export(&mut self) {
        self.export.open = true;
        self.export.progress = Progress::NotStarted;
        if self.export.form.path.is_empty() || self.export_target_moved() {
            let ext = self.export.form.extension().unwrap_or("ldr");
            self.export.form.path = self.export_folder().join(format!("{}.{ext}", self.export_name())).display().to_string();
            if self.export.form.kind == Kind::Studio {
                self.studio_export_path();
            }
        }
    }

    /// A Studio file starts in the folder the last one went to, when there
    /// was one and it is still there: Studio files are usually kept
    /// together, apart from the projects they came from.
    fn studio_export_path(&mut self) {
        let folder = PathBuf::from(&self.settings.general.studio_export_directory);
        if folder.as_os_str().is_empty() || !folder.is_dir() {
            return;
        }
        let file = Path::new(&self.export.form.path)
            .file_name()
            .map_or_else(|| format!("{}.io", self.export_name()), |n| n.to_string_lossy().into_owned());
        self.export.form.path = folder.join(file).display().to_string();
    }

    /// Open it on the analysis results, as ANALYZE's Export results does.
    pub(super) fn open_export_results(&mut self) {
        self.export.form.kind = Kind::Analysis;
        let ext = self.export.form.extension().unwrap_or("json");
        self.export.form.path = Path::new(&self.export.form.path).with_extension(ext).display().to_string();
        self.open_export();
    }

    /// The state the analysis results are of, as the file says it: the
    /// model as built, a saved pose by its name, or an unsaved one — and the
    /// step, when the model is shown only that far.
    fn analysis_state(&self) -> String {
        let (name, saved) = self.analyze_pose();
        let mut state = match (self.pose.is_empty(), saved) {
            (true, _) => "As built".to_owned(),
            (false, Some(_)) => name,
            (false, None) => "Unsaved pose".to_owned(),
        };
        if self.step_view != super::StepView::Whole {
            let index = self.workspace.model().step_index(self.current_step).unwrap_or(0);
            state.push_str(&format!(" · through step {}", index + 1));
        }
        state
    }

    /// The analysis results the form asks for, as ANALYZE has them now.
    fn analysis_report(&mut self, form: &ExportForm) -> litor_build::report::Report {
        use litor_build::report;
        let collisions = self.collision_list();
        let built = self.collisions_now();
        let coverage = self.analyze_coverage();
        let w = self.analyze_weights();
        let weights = report::WeightData {
            parts: w.parts,
            measured: w.measured,
            estimated: w.estimated,
            missing: w.missing,
            absent: w.absent,
            set: w.set,
        };
        let state = self.analysis_state();
        let model = self.export_name();
        let library = self.catalog.release().and_then(|r| r.update).map(|u| u.to_string());
        let posed = matches!(collisions, Some((super::p1build::CollisionState::Posed, _)));
        let input = report::Input {
            model: &model,
            revision: self.workspace.revision(),
            state: &state,
            posed_parts: self.analysis.posed_parts,
            litor: env!("CARGO_PKG_VERSION"),
            library: library.as_deref(),
            analysis: &self.analysis,
            collisions: collisions.as_ref().map(|(_, c)| c.as_slice()),
            built: if posed { built.as_deref() } else { None },
            coverage: &coverage,
            weights,
            joint_load: (!self.loads.joints.is_empty()).then_some((&self.loads, &self.rig)),
        };
        let model = self.workspace.model();
        let catalog = &self.catalog;
        report::build(&input, form.sections, |id| {
            let (part, name) = model.get(id).map_or_else(
                || (String::new(), String::new()),
                |i| (catalog.designation(i.part).to_owned(), catalog.description(i.part).to_owned()),
            );
            report::PartRef { id: id.0, part, name }
        })
    }

    /// For `headless.rs`: the form set as the dialog would set it.
    pub(super) fn headless_export_form(&mut self, kind: Kind, scope: Scope, path: &Path) {
        self.export.form.kind = kind;
        self.export.form.scope = scope;
        self.export.form.path = path.display().to_string();
        self.export.progress = Progress::NotStarted;
    }

    /// For `headless.rs`: the kind chosen and where it will be written.
    pub(super) fn headless_export_target_inner(&self) -> (Kind, String) {
        (self.export.form.kind, self.export.form.path.clone())
    }

    /// For `headless.rs`: Export pressed.
    pub(super) fn headless_export_press(&mut self) -> Progress {
        self.export_now();
        self.export.progress.clone()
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

    /// The model in the reader's shape, with the form's placeholders and
    /// what the model carries: its textures, and for an MPD the part files
    /// and images it brought, so the file opens anywhere. A `.ldr` is one
    /// model and has nowhere to put a file of its own; its textures still
    /// go out, naming their images.
    fn exchange(&self, form: &ExportForm) -> litor_io::Imported {
        let placeholders: &[litor_build::import::MissingPart] =
            if form.leave_out_placeholders { &[] } else { &self.missing_parts };
        let carried = self.carried_with_catalog();
        let mut exchange = litor_build::export::to_exchange_carrying(
            self.workspace.model(),
            &self.catalog,
            placeholders,
            &self.export_name(),
            &carried,
        );
        if !matches!(form.kind, Kind::Mpd | Kind::Studio) {
            exchange.part_files.clear();
            exchange.images.clear();
        }
        exchange
    }

    /// The Studio file: the model as an MPD, its own parts and images
    /// beside it, and a picture of it as BUILD shows it.
    fn studio_bytes(&self, form: &ExportForm) -> Result<Vec<u8>, String> {
        let options = litor_io::IoOptions {
            name: self.export_name(),
            thumbnail: self.log_thumbnail(),
            modified: Some(std::time::SystemTime::now()),
        };
        litor_io::to_io(&self.exchange(form), &options).map_err(|e| e.to_string())
    }

    fn write_options(&self, form: &ExportForm) -> litor_io::WriteOptions {
        // A Studio file is the whole model as it is built.
        if form.kind == Kind::Studio {
            return litor_io::WriteOptions { name: self.export_name(), assemblies: litor_io::Assemblies::Keep, steps: true };
        }
        let assemblies = if form.kind == Kind::Mpd && !form.mpd_flatten {
            litor_io::Assemblies::Keep
        } else {
            litor_io::Assemblies::Flatten
        };
        litor_io::WriteOptions { name: self.export_name(), assemblies, steps: form.steps }
    }

    /// The parts list for the form's scope. `None` when it takes nothing.
    fn export_bom(&self, form: &ExportForm) -> Option<bom::Bom> {
        let selection: Vec<PartInstanceId> = self.selection.iter().collect();
        bom::bom(self.workspace.model(), &self.catalog, &self.missing_parts, form.scope, &selection, self.parts_submodel())
    }

    /// The BrickLink list, and the colour table it was mapped with: Studio's,
    /// read where Studio installed it, or none. Nothing is fetched.
    fn wanted_list(list: &bom::Bom) -> bom::WantedList {
        bom::to_bricklink_xml(list, litor_parts::availability::CrossReference::installed())
    }

    /// The bytes the chosen kind would write. `None` for the kinds that do
    /// not write one file.
    fn export_bytes(&mut self, form: &ExportForm) -> Option<Vec<u8>> {
        match form.kind {
            Kind::Analysis => {
                let report = self.analysis_report(form);
                Some(litor_build::report::write(&report, form.analysis_format).into_bytes())
            }
            Kind::PartsCsv => Some(bom::to_csv(&self.export_bom(form)?).into_bytes()),
            Kind::BrickLinkXml => Some(Self::wanted_list(&self.export_bom(form)?).xml.into_bytes()),
            Kind::Ldr | Kind::Mpd => {
                Some(litor_io::to_ldr(&self.exchange(form), &self.write_options(form)).into_bytes())
            }
            // The estimate's size; a failure is said when it is written.
            Kind::Studio => self.studio_bytes(form).ok(),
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
        let key: EstimateKey =
            (self.export.form.clone(), self.document_revision(), self.selection.iter().collect(), self.parts_submodel());
        if let Some((at, estimate)) = &self.export.estimate
            && *at == key
        {
            return estimate.clone();
        }
        let form = self.export.form.clone();
        let estimate = if form.kind == Kind::Analysis {
            let bytes = self.export_bytes(&form).map_or(0, |b| b.len() as u64);
            Estimate { bytes, parts: self.workspace.model().len(), steps: 0, list: None }
        } else if form.kind.is_list() {
            match self.export_bom(&form) {
                Some(list) => {
                    let mut summary = ListSummary {
                        parts: list.parts(),
                        lines: list.lines.len(),
                        custom: list.lines_of(bom::Origin::Custom),
                        missing: list.lines_of(bom::Origin::Missing),
                        ..ListSummary::default()
                    };
                    let bytes = if form.kind == Kind::BrickLinkXml {
                        let wanted = Self::wanted_list(&list);
                        summary.items = wanted.items;
                        summary.to_check = wanted.to_check;
                        summary.color_table = wanted.has_color_table;
                        wanted.xml.len()
                    } else {
                        bom::to_csv(&list).len()
                    };
                    Estimate { bytes: bytes as u64, parts: summary.parts, steps: 0, list: Some(summary) }
                }
                None => Estimate::default(),
            }
        } else {
            let bytes = self.export_bytes(&form).map_or(0, |b| b.len() as u64);
            let (parts, steps) = match form.kind {
                Kind::Ldr | Kind::Mpd | Kind::Studio => {
                    let exchange = self.exchange(&form);
                    (exchange.parts.len(), litor_io::write::written_steps(&exchange, &self.write_options(&form)))
                }
                _ => (self.workspace.model().len(), self.workspace.model().steps().len()),
            };
            Estimate { bytes, parts, steps, list: None }
        };
        self.export.estimate = Some((key, estimate.clone()));
        estimate
    }

    /// **The hook `ui()` calls:** the dialog, when it is open.
    pub(super) fn export_dialog(&mut self, ctx: &egui::Context) {
        if !self.export.open {
            return;
        }
        // A list's scope that can no longer take anything falls back to all,
        // as Get parts' does.
        let scopes = self.parts_scope_words();
        let form = &mut self.export.form;
        if (form.scope == Scope::Selected && scopes[1].is_none()) || (form.scope == Scope::Submodel && scopes[2].is_none()) {
            form.scope = Scope::All;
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
        let state = self.analysis_state();
        let mut detail = match &estimate.list {
            _ if self.export.form.kind == Kind::Analysis => {
                let s = self.export.form.sections;
                let n = [s.collisions, s.support, s.balance, s.coverage].iter().filter(|on| **on).count();
                format!("{} · {} · {}", view::size_words(estimate.bytes), plural(n, "{n} result", "{n} results"), state)
            }
            Some(list) => {
                let lines = if self.export.form.kind == Kind::BrickLinkXml { list.items } else { list.lines };
                format!(
                    "{} · {} · {}",
                    view::size_words(estimate.bytes),
                    plural(estimate.parts, "{n} part", "{n} parts"),
                    plural(lines, "{n} line", "{n} lines")
                )
            }
            None => format!(
                "{} · {} · {}",
                view::size_words(estimate.bytes),
                plural(estimate.parts, "{n} part", "{n} parts"),
                plural(estimate.steps, "{n} step", "{n} steps")
            ),
        };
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
            scopes,
            list: estimate.list.clone(),
            has_model: !self.workspace.model().is_empty(),
            analysis_state: &state,
            progress: &progress,
        };
        let action = view::export_center(ctx, &mut form, &view);
        let became_studio = form.kind == Kind::Studio && self.export.form.kind != Kind::Studio;
        self.export.form = form;
        if became_studio {
            self.studio_export_path();
        }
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
        let Some(ext) = self.export.form.extension() else { return };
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

    fn write_export(&mut self, form: &ExportForm, path: &Path) -> Result<u64, String> {
        if form.path.trim().is_empty() {
            return Err(t("choose where to save it first").into());
        }
        if form.kind == Kind::LitorCopy && self.document.as_deref() == Some(path) {
            return Err(t("that is the open project · choose another name for the copy").into());
        }
        let bytes = match form.kind {
            Kind::Studio => self.studio_bytes(form)?,
            _ => self.export_bytes(form).ok_or_else(|| t("this kind writes no file").to_owned())?,
        };
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        crate::storage::write_atomic(path, &bytes).map_err(|e| e.to_string())?;
        if form.kind == Kind::Studio
            && let Some(folder) = path.parent().filter(|p| !p.as_os_str().is_empty())
        {
            self.settings.general.studio_export_directory = folder.display().to_string();
        }
        Ok(bytes.len() as u64)
    }
}
