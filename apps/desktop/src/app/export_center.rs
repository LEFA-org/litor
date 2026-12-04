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
//!
//! A 3D model (`litor_mesh_export`) is the one kind written on a worker
//! ([`crate::jobs`]): a large model is a hundred megabytes of triangles. The
//! worker gets a copy of the parts and the shared catalog, says how far it
//! is, and stops at Cancel; each file it writes goes to a temporary name
//! first and is renamed into place, as every export here is.

use std::path::{Path, PathBuf};

use super::LitorApp;
use super::command::Command;
use super::shell::BottomTab;
use crate::i18n::{plural, t, tf};
use crate::jobs::{self, Job, Poll, Ticket};
use crate::ui::export::{self as view, ExportAction, ExportForm, ExportView, Kind, ListSummary, MeshFormat, ModelExport, Progress};
use litor_build::bom::{self, Scope};
use litor_model::{PartInstance, PartInstanceId, SubmodelId};
use litor_parts::Catalog;

/// Everything the dialog keeps while the app runs.
#[derive(Default)]
pub(super) struct ExportCenter {
    pub(super) open: bool,
    form: ExportForm,
    /// What the chosen kind would write, worked out for a form, a document
    /// revision and the parts a list's scope reads.
    estimate: Option<(EstimateKey, Estimate)>,
    progress: Progress,
    /// A 3D model being written on a worker.
    job: Option<Job<Result<Written, String>>>,
    /// What the last export wrote, for Open folder: the file, or the folder
    /// a per-colour STL export filled.
    written: Option<PathBuf>,
}

/// What a 3D model export wrote.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Written {
    /// The name to show: `Voltron.glb`, `Voltron/`.
    pub(super) name: String,
    pub(super) bytes: u64,
    pub(super) files: usize,
    /// What Open folder shows.
    pub(super) reveal: PathBuf,
    /// Parts left out for having no geometry: parts no library here has.
    pub(super) without_geometry: usize,
}

#[derive(Debug, Clone, Default)]
struct Estimate {
    bytes: u64,
    parts: usize,
    steps: usize,
    /// For a parts list: what it holds.
    list: Option<ListSummary>,
    /// For a 3D model: what it comes to.
    model: Option<litor_mesh_export::Tally>,
}

/// What an estimate was worked out for. The selection and the submodel are
/// in it because a list's scope reads them and neither is a revision.
type EstimateKey = (ExportForm, u64, Vec<PartInstanceId>, Option<SubmodelId>);

impl LitorApp {
    /// **The hook the menu and the shortcut call.**
    pub(super) fn open_export(&mut self) {
        self.export.open = true;
        if self.export.job.is_none() {
            self.export.progress = Progress::NotStarted;
        }
        // The 3D model's choices as they were last time, this launch or the
        // one before.
        self.export.form.model = self.settings.model_export;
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

    /// For `headless.rs`: Export pressed. A 3D model is waited for.
    pub(super) fn headless_export_press(&mut self) -> Progress {
        self.export_now();
        if let Some(job) = self.export.job.take() {
            let result = job.wait();
            self.land_model_export(result);
        }
        self.export.progress.clone()
    }

    /// The parts a 3D model export takes: the scope's, less the hidden ones
    /// unless they are asked for.
    fn model_parts(&self, form: &ExportForm) -> Vec<&PartInstance> {
        let selection: Vec<PartInstanceId> = self.selection.iter().collect();
        bom::scoped(self.workspace.model(), form.scope, &selection, self.parts_submodel())
            .unwrap_or_default()
            .into_iter()
            .filter(|p| form.model.include_hidden || !p.hidden)
            .collect()
    }

    /// Start writing the 3D model on a worker.
    fn start_model_export(&mut self, form: &ExportForm, path: PathBuf) {
        let parts: Vec<PartInstance> = self.model_parts(form).into_iter().cloned().collect();
        if parts.is_empty() {
            self.export.progress = Progress::Failed(t("there are no parts to export").into());
            return;
        }
        let catalog = self.catalog.clone();
        let name = self.export_name();
        let choices = form.model;
        self.export.written = None;
        self.export.progress = Progress::Running { stage: "Gathering the parts", fraction: None };
        self.export.job = Some(jobs::spawn("model-export", move |ticket| {
            write_model(&catalog, &parts, &name, choices, &path, ticket)
        }));
    }

    /// Take the worker's result: what it wrote, or why it did not.
    fn land_model_export(&mut self, result: Option<Result<Written, String>>) {
        match result {
            Some(Ok(written)) => {
                let mut status = tf(
                    "Exported {path} · {size} · nothing was uploaded.",
                    &[("path", &written.reveal.display()), ("size", &view::size_words(written.bytes))],
                );
                if written.without_geometry > 0 {
                    status.push_str(&plural(
                        written.without_geometry,
                        " {n} part no library here has was left out.",
                        " {n} parts no library here has were left out.",
                    ));
                }
                self.status = status;
                self.export.progress = Progress::Done { file: written.name.clone(), bytes: written.bytes };
                self.export.written = Some(written.reveal);
            }
            Some(Err(why)) => {
                self.status = tf("Export failed — {e}", &[("e", &why)]);
                self.export.progress = Progress::Failed(why);
            }
            None => self.export.progress = Progress::Failed(t("cancelled").into()),
        }
    }

    /// Follow the worker: its stage while it runs, its result when done.
    fn poll_model_export(&mut self, ctx: &egui::Context) {
        let Some(job) = &mut self.export.job else { return };
        match job.poll() {
            Poll::Running => {
                let fraction = job.progress().map(|(done, of)| done as f32 / of as f32);
                self.export.progress = Progress::Running { stage: job.stage(), fraction };
                ctx.request_repaint_after(std::time::Duration::from_millis(60));
            }
            Poll::Done(result) => {
                self.export.job = None;
                self.land_model_export(Some(result));
            }
            Poll::Gone => {
                self.export.job = None;
                self.land_model_export(None);
            }
        }
    }

    /// Cancel: stop the worker. Whatever it had not written stays unwritten.
    fn stop_model_export(&mut self) {
        if let Some(mut job) = self.export.job.take() {
            job.cancel();
            self.export.progress = Progress::Failed(t("cancelled").into());
            self.status = t("Export cancelled · nothing more was written.").into();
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

    /// The parts list the dialog is about to write, for the web check to read.
    pub(super) fn export_list(&self) -> Option<bom::Bom> {
        self.export_bom(&self.export.form)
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
            Kind::BrickLinkXml => {
                // What the web check marks as not available goes out only
                // when the person said so (see `part_checks`).
                let list = self.web_wanted_bom(self.export_bom(form)?);
                Some(Self::wanted_list(&list).xml.into_bytes())
            }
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
        let estimate = if form.kind == Kind::Model3d {
            let parts = self.model_parts(&form);
            let tally = litor_mesh_export::Tally::of(&self.catalog, &parts);
            Estimate {
                bytes: tally.bytes(form.model.format()),
                parts: tally.placed,
                steps: 0,
                list: None,
                model: Some(tally),
            }
        } else if form.kind == Kind::Analysis {
            let bytes = self.export_bytes(&form).map_or(0, |b| b.len() as u64);
            Estimate { bytes, parts: self.workspace.model().len(), steps: 0, list: None, model: None }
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
                    Estimate { bytes: bytes as u64, parts: summary.parts, steps: 0, list: Some(summary), model: None }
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
            Estimate { bytes, parts, steps, list: None, model: None }
        };
        self.export.estimate = Some((key, estimate.clone()));
        estimate
    }

    /// **The hook `ui()` calls:** the dialog, when it is open.
    pub(super) fn export_dialog(&mut self, ctx: &egui::Context) {
        if !self.export.open {
            return;
        }
        self.poll_model_export(ctx);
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
        let result_name = model_result_name(&self.export.form).unwrap_or_else(|| {
            Path::new(&self.export.form.path)
                .file_name()
                .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
        });
        let state = self.analysis_state();
        let mut detail = match &estimate.list {
            _ if self.export.form.kind == Kind::Analysis => {
                let s = self.export.form.sections;
                let n = [s.collisions, s.support, s.balance, s.coverage].iter().filter(|on| **on).count();
                format!("{} · {} · {}", view::size_words(estimate.bytes), plural(n, "{n} result", "{n} results"), state)
            }
            _ if self.export.form.kind == Kind::Model3d => {
                let tally = estimate.model.unwrap_or_default();
                let mut words = format!(
                    "{} · {} · {}",
                    view::size_words(estimate.bytes),
                    plural(tally.placed, "{n} part", "{n} parts"),
                    plural(tally.triangles, "{n} triangle", "{n} triangles"),
                );
                if tally.without_geometry > 0 {
                    words.push_str(&plural(tally.without_geometry, " · {n} without geometry", " · {n} without geometry"));
                }
                words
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
            hidden: self.workspace.model().iter().filter(|p| p.hidden).count(),
            progress: &progress,
        };
        let action = view::export_center(ctx, &mut form, &view);
        let became_studio = form.kind == Kind::Studio && self.export.form.kind != Kind::Studio;
        self.export.form = form;
        // Remembered for next time.
        self.settings.model_export = self.export.form.model;
        if became_studio {
            self.studio_export_path();
        }
        match action {
            Some(ExportAction::Close) => {
                // Closing is giving up on a model still being written.
                self.stop_model_export();
                self.export.open = false;
            }
            Some(ExportAction::Changed) if self.export.job.is_none() => self.export.progress = Progress::NotStarted,
            Some(ExportAction::Changed) => {}
            Some(ExportAction::Browse) => self.browse_export(),
            Some(ExportAction::Export) => self.export_now(),
            Some(ExportAction::Stop) => self.stop_model_export(),
            Some(ExportAction::Reveal) => self.reveal_export(),
            None => {}
        }
    }

    /// For tests: choose BrickLink XML for `path` and press Export.
    #[doc(hidden)]
    pub(super) fn export_wanted_xml(&mut self, path: &str) {
        self.export.form.kind = Kind::BrickLinkXml;
        self.export.form.path = path.to_owned();
        self.export_now();
    }

    /// A BrickLink list the person has just answered the web check's question
    /// for: written, and the status says how many lines were left out.
    pub(super) fn export_after_web_question(&mut self, left_out: usize) {
        self.export_now();
        if left_out > 0 && matches!(self.export.progress, Progress::Done { .. }) {
            let said = plural(
                left_out,
                "{n} line the web check marks as not available was left out.",
                "{n} lines the web check marks as not available were left out.",
            );
            self.status = format!("{} \u{b7} {said}", self.status);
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

    /// Open folder: what the last export wrote, shown in its folder.
    fn reveal_export(&mut self) {
        let Some(path) = self.export.written.clone() else { return };
        if let Err(e) = crate::reveal::reveal(&path) {
            self.status = tf("Could not open the folder — {e}", &[("e", &e)]);
        }
    }

    /// Write the file, or hand the shots to PHOTO.
    pub(super) fn export_now(&mut self) {
        let form = self.export.form.clone();
        if self.export.job.is_some() {
            return;
        }
        // The web check may flag lines of a BrickLink list: ask first.
        if form.kind == Kind::BrickLinkXml && self.web_wanted_gate(super::part_checks::Target::Export) {
            return;
        }
        if form.kind == Kind::Model3d {
            if form.path.trim().is_empty() {
                self.export.progress = Progress::Failed(t("choose where to save it first").into());
                return;
            }
            self.start_model_export(&form, PathBuf::from(&form.path));
            return;
        }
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
                self.export.written = Some(path.clone());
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

/// For a per-colour STL export, the folder it fills, as the dialog names it:
/// `Voltron/`. `None` for every other kind, which writes the file named.
fn model_result_name(form: &ExportForm) -> Option<String> {
    let per_colour = form.kind == Kind::Model3d && form.model.format == MeshFormat::Stl && form.model.per_colour;
    if !per_colour {
        if form.kind == Kind::Model3d && form.model.format == MeshFormat::Obj {
            let path = Path::new(&form.path);
            let name = path.file_name()?.to_string_lossy().into_owned();
            let mtl = path.with_extension("mtl");
            return Some(format!("{name} + {}", mtl.file_name()?.to_string_lossy()));
        }
        return None;
    }
    let folder = litor_mesh_export::plan::folder_for(Path::new(&form.path));
    Some(format!("{}/", folder.file_name()?.to_string_lossy()))
}

/// The worker's half of a 3D model export: the scene, the files, then each
/// written to a temporary name and renamed into place. `None` once
/// cancelled, which can happen between any two steps; once the first file is
/// being written the rest follow, so an export is never left half written
/// over files that were there before.
pub(super) fn write_model(
    catalog: &Catalog,
    parts: &[PartInstance],
    name: &str,
    choices: ModelExport,
    path: &Path,
    ticket: &Ticket,
) -> Option<Result<Written, String>> {
    ticket.stage("Gathering the parts");
    let refs: Vec<&PartInstance> = parts.iter().collect();
    let mut follow = |done: usize, of: usize| {
        ticket.progress(done as u64, of as u64);
        !ticket.cancelled()
    };
    let scene = litor_mesh_export::Scene::build(catalog, &refs, name, &mut follow)?;
    if scene.placed.is_empty() {
        return Some(Err(t("none of these parts has geometry").into()));
    }
    ticket.stage(match choices.format {
        MeshFormat::Glb => "Writing GLB",
        MeshFormat::Stl => "Writing STL",
        MeshFormat::Obj => "Writing OBJ",
    });
    let generator = format!("Litor {}", env!("CARGO_PKG_VERSION"));
    let files = litor_mesh_export::files(&scene, choices.format(), path, &generator, &mut follow)?;
    ticket.check().ok()?;
    ticket.stage("Saving");
    let count = files.len();
    let mut bytes = 0;
    for (k, file) in files.iter().enumerate() {
        ticket.progress(k as u64, count as u64);
        if let Some(parent) = file.path.parent().filter(|p| !p.as_os_str().is_empty())
            && let Err(e) = std::fs::create_dir_all(parent)
        {
            return Some(Err(e.to_string()));
        }
        if let Err(e) = crate::storage::write_atomic(&file.path, &file.bytes) {
            return Some(Err(format!("{}: {e}", file.path.display())));
        }
        bytes += file.bytes.len() as u64;
    }
    let per_colour = choices.format == MeshFormat::Stl && choices.per_colour;
    let reveal = if per_colour { litor_mesh_export::plan::folder_for(path) } else { path.to_path_buf() };
    let shown = reveal.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    Some(Ok(Written {
        name: if per_colour { format!("{shown}/ · {}", plural(count, "{n} file", "{n} files")) } else { shown },
        bytes,
        files: count,
        reveal,
        without_geometry: scene.without_geometry,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use litor_model::{Placement, Pos, StepId};

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("litor-model-export-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A red 1 x 1 brick and a printed head, from the real library.
    fn parts(catalog: &Catalog) -> Vec<PartInstance> {
        ["3005", "3626bp01"]
            .iter()
            .enumerate()
            .map(|(k, d)| PartInstance {
                id: PartInstanceId(k as u64 + 1),
                part: catalog.find(d).unwrap(),
                color: 4,
                placement: Placement::Grid { pos: Pos { x: k as i32 * 40, y: 0, z: 0 }, orient: litor_model::Orientation::IDENTITY },
                step: StepId::FIRST,
                submodel: SubmodelId::ROOT,
                hidden: false,
                slot: None,
            })
            .collect()
    }

    #[test]
    fn a_3d_model_is_written_in_every_format_and_says_where() {
        let catalog: &'static Catalog = Catalog::shared();
        if !catalog.has_ldraw() {
            litor_parts::skip::no_library();
            return;
        }
        let dir = scratch("formats");
        let parts = parts(catalog);
        for (format, per_colour, expect) in [
            (MeshFormat::Glb, false, vec!["m.glb"]),
            (MeshFormat::Obj, false, vec!["m.obj", "m.mtl"]),
            (MeshFormat::Stl, false, vec!["m.stl"]),
            (MeshFormat::Stl, true, vec!["m/m_4_Red.stl", "m/m_0_Black.stl"]),
        ] {
            let choices = ModelExport { format, per_colour, ..ModelExport::default() };
            let path = dir.join(format!("m.{}", format.extension()));
            let written = write_model(catalog, &parts, "m", choices, &path, &Ticket::detached()).unwrap().unwrap();
            let mut total = 0;
            for name in &expect {
                let file = dir.join(name);
                assert!(file.is_file(), "{format:?}: {name} written");
                total += std::fs::metadata(&file).unwrap().len();
            }
            if per_colour {
                assert_eq!(written.reveal, dir.join("m"), "Open folder shows the folder");
                assert!(written.name.starts_with("m/ · "), "{}", written.name);
            } else {
                assert_eq!(written.bytes, total, "{format:?}: the size said is the size written");
                assert_eq!(written.reveal, path);
            }
            assert_eq!(written.without_geometry, 0);
        }
        // No temporary file is left beside them.
        let leftovers = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|e| e.file_name().to_string_lossy().contains(".tmp-"))
            .count();
        assert_eq!(leftovers, 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_cancelled_3d_model_writes_nothing() {
        let catalog: &'static Catalog = Catalog::shared();
        if !catalog.has_ldraw() {
            litor_parts::skip::no_library();
            return;
        }
        let dir = scratch("cancel");
        let ticket = Ticket::detached();
        ticket.cancel();
        let path = dir.join("m.glb");
        assert!(write_model(catalog, &parts(catalog), "m", ModelExport::default(), &path, &ticket).is_none());
        assert!(!path.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_dialog_names_the_folder_or_both_files() {
        let mut form = ExportForm { kind: Kind::Model3d, path: "/M/Voltron.stl".into(), ..ExportForm::default() };
        form.model.format = MeshFormat::Stl;
        assert_eq!(model_result_name(&form), None, "one STL is the file named");
        form.model.per_colour = true;
        assert_eq!(model_result_name(&form).as_deref(), Some("Voltron/"));
        form.model.format = MeshFormat::Obj;
        form.path = "/M/Voltron.obj".into();
        assert_eq!(model_result_name(&form).as_deref(), Some("Voltron.obj + Voltron.mtl"));
    }
}
