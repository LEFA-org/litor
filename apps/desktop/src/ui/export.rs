//! The export center (U07): one dialog for every way a model leaves Litor.
//!
//! Drawn here, decided in `app/export_center.rs`, like the other dialogs:
//! the form is plain data the dialog edits, and what was pressed comes back
//! as an [`ExportAction`]. A test can press every button without a window.
//!
//! Exporting writes a file on this Mac and nothing else. A public viewer
//! package is a separate export; the footer says so, and nothing here
//! uploads.

use egui::{Margin, RichText, Sense, Stroke, Ui, vec2};
use litor_build::bom::Scope;
use serde::{Deserialize, Serialize};
use ultima_egui::icons as lucide;

use crate::i18n::{plural, t, tf};
use crate::theme;
use crate::ui::dialogs::{self, Frame};
use crate::ui::kit::{self, Tip};

/// What can be exported, in the order the list shows them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Ldr,
    Mpd,
    /// A Studio `.io`, as current Studio saves one.
    Studio,
    LitorCopy,
    /// The geometry, for other 3D tools: GLB, STL or OBJ.
    Model3d,
    Shots,
    PartsCsv,
    BrickLinkXml,
    /// What ANALYZE worked out, with what it rests on.
    Analysis,
    ViewerPackage,
}

impl Kind {
    /// The groups of the list, each with its kinds.
    pub const GROUPS: [(&'static str, &'static [Kind]); 5] = [
        ("Model", &[Kind::Ldr, Kind::Mpd, Kind::Studio, Kind::LitorCopy, Kind::Model3d]),
        ("Media", &[Kind::Shots]),
        ("Lists", &[Kind::PartsCsv, Kind::BrickLinkXml]),
        ("Analysis", &[Kind::Analysis]),
        ("For the web", &[Kind::ViewerPackage]),
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Ldr => ".ldr",
            Self::Mpd => ".mpd",
            Self::Studio => t("Studio file (.io)"),
            Self::LitorCopy => t(".litor copy"),
            Self::Model3d => t("3D model · GLB / STL / OBJ"),
            Self::Shots => t("Shots · PNG / WebP"),
            Self::PartsCsv => t("Parts list CSV"),
            Self::BrickLinkXml => "BrickLink XML",
            Self::Analysis => t("Analysis results"),
            Self::ViewerPackage => t("Viewer package · later"),
        }
    }

    /// Why it cannot be chosen yet, for the kinds that cannot.
    pub fn later(self) -> Option<&'static str> {
        match self {
            Self::ViewerPackage => {
                Some(t("The public viewer package is its own export, and comes with LEFA, which is not connected yet"))
            }
            _ => None,
        }
    }

    /// The heading over the right side.
    pub fn title(self) -> &'static str {
        match self {
            Self::Ldr => t("LDraw model (.ldr)"),
            Self::Mpd => t("LDraw multi-part model (.mpd)"),
            Self::Studio => t("Studio file (.io)"),
            Self::LitorCopy => t("Litor project copy (.litor)"),
            Self::Model3d => t("3D model"),
            Self::Shots => t("Shots · PNG / WebP"),
            Self::PartsCsv => t("Parts list CSV"),
            Self::BrickLinkXml => "BrickLink XML",
            Self::Analysis => t("Analysis results"),
            Self::ViewerPackage => t("Viewer package"),
        }
    }

    /// One line under the heading: what the file is, and what it leaves out.
    pub fn about(self) -> &'static str {
        match self {
            Self::Ldr => {
                t("One file other LDraw tools can open. Rig, poses and shots are Litor data and are not included.")
            }
            Self::Mpd => t(
                "One file with a section per submodel, the way Studio and LDraw editors nest them. Rig, poses and shots are not included.",
            ),
            Self::Studio => t("For opening in Studio. Saved as a current Studio file."),
            Self::LitorCopy => t(
                "The whole project as it is now, with rig, poses and shots. The open project stays where it is and keeps its history.",
            ),
            Self::Model3d => t(
                "The model's shape and colours for Blender, a game engine or a 3D printer. Rig, poses, steps and edge lines are not included.",
            ),
            Self::Shots => {
                t("Saved shots, rendered by PHOTO's render queue at the format and size PHOTO's Output sets.")
            }
            Self::PartsCsv => t(
                "One line per part and colour with how many, for a spreadsheet: part number, LDraw colour code and name, quantity and description.",
            ),
            Self::BrickLinkXml => t(
                "A Wanted List to upload on BrickLink: each part and colour with how many, under BrickLink's numbers where Litor can tell them.",
            ),
            Self::Analysis => t(
                "The results ANALYZE worked out, with the model revision, whether they are of the model as built or of a pose, the tolerances they assume and the data that was missing.",
            ),
            Self::ViewerPackage => t("Not built yet."),
        }
    }

    /// The file extension, for the kinds that write one file.
    pub fn extension(self) -> Option<&'static str> {
        match self {
            Self::Ldr => Some("ldr"),
            Self::Mpd => Some("mpd"),
            Self::Studio => Some("io"),
            Self::LitorCopy => Some("litor"),
            Self::PartsCsv => Some("csv"),
            Self::BrickLinkXml => Some("xml"),
            Self::Analysis => Some("json"),
            _ => None,
        }
    }

    /// Whether it is an LDraw file, with the options that go with one.
    pub fn is_ldraw(self) -> bool {
        matches!(self, Self::Ldr | Self::Mpd)
    }

    /// Whether it is a parts list, with a choice of which parts.
    pub fn is_list(self) -> bool {
        matches!(self, Self::PartsCsv | Self::BrickLinkXml)
    }
}

/// The file format of a 3D model export.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum MeshFormat {
    /// glTF 2.0 binary.
    #[default]
    Glb,
    /// Binary STL, for a slicer.
    Stl,
    /// Wavefront OBJ with its MTL.
    Obj,
}

impl MeshFormat {
    pub const ALL: [Self; 3] = [Self::Glb, Self::Stl, Self::Obj];

    pub fn extension(self) -> &'static str {
        match self {
            Self::Glb => "glb",
            Self::Stl => "stl",
            Self::Obj => "obj",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Glb => "GLB",
            Self::Stl => "STL",
            Self::Obj => "OBJ + MTL",
        }
    }
}

/// What the 3D model export is set to. Remembered between launches, so the
/// format chosen last is the one offered next.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ModelExport {
    pub format: MeshFormat,
    /// GLB and OBJ: one mesh for the whole model rather than one per part.
    pub merged: bool,
    /// GLB: millimetres rather than glTF's metres.
    pub millimetres: bool,
    /// STL: a folder with a file per colour rather than one file.
    pub per_colour: bool,
    /// Parts hidden in the viewport go out too.
    pub include_hidden: bool,
}

impl ModelExport {
    /// The writer's format for these choices.
    pub fn format(&self) -> litor_mesh_export::Format {
        use litor_mesh_export::{Format, Grouping, Units};
        let grouping = if self.merged { Grouping::Merged } else { Grouping::PerPart };
        match self.format {
            MeshFormat::Glb => {
                Format::Glb(if self.millimetres { Units::Millimetres } else { Units::Metres }, grouping)
            }
            MeshFormat::Stl => Format::Stl { per_colour: self.per_colour },
            MeshFormat::Obj => Format::Obj(grouping),
        }
    }
}

/// What the dialog edits.
#[derive(Debug, Clone, PartialEq)]
pub struct ExportForm {
    pub kind: Kind,
    /// For `.mpd`: everything in one section rather than one per submodel.
    /// An `.ldr` is always flat; asking it to keep submodels makes it an
    /// `.mpd`.
    pub mpd_flatten: bool,
    /// Write `0 STEP` lines.
    pub steps: bool,
    /// Drop the parts shown as placeholders.
    pub leave_out_placeholders: bool,
    /// For a parts list: which parts, as Get parts on LEFA asks.
    pub scope: Scope,
    /// For the analysis results: the file format, and which results.
    pub analysis_format: litor_build::report::Format,
    pub sections: litor_build::report::Sections,
    /// For the 3D model: format, meshes, units.
    pub model: ModelExport,
    /// Where it goes, as typed or picked.
    pub path: String,
}

impl ExportForm {
    /// The extension the file gets: the kind's, or for the analysis results
    /// the chosen format's.
    pub fn extension(&self) -> Option<&'static str> {
        match self.kind {
            Kind::Analysis => Some(self.analysis_format.extension()),
            Kind::Model3d => Some(self.model.format.extension()),
            kind => kind.extension(),
        }
    }
}

impl Default for ExportForm {
    fn default() -> Self {
        Self {
            kind: Kind::Ldr,
            mpd_flatten: false,
            steps: true,
            leave_out_placeholders: false,
            scope: Scope::All,
            analysis_format: litor_build::report::Format::Json,
            sections: litor_build::report::Sections::ALL,
            model: ModelExport::default(),
            path: String::new(),
        }
    }
}

/// What a parts list will hold, for the dialog to say.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ListSummary {
    pub parts: usize,
    pub lines: usize,
    /// Lines of custom parts the model file carries.
    pub custom: usize,
    /// Lines of parts no library here has.
    pub missing: usize,
    /// For BrickLink: items written, and how many of them want checking.
    pub items: usize,
    pub to_check: usize,
    /// Whether a BrickLink colour table was found (Studio's).
    pub color_table: bool,
}

/// How the export is getting on.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Progress {
    #[default]
    NotStarted,
    /// Being written on a worker: what it is doing (English source text,
    /// translated when shown), and how far through it is when it can tell.
    Running { stage: &'static str, fraction: Option<f32> },
    /// Written: where, and how big.
    Done { file: String, bytes: u64 },
    Failed(String),
}

/// What the dialog shows besides the form.
pub struct ExportView<'a> {
    /// `Voltron · rev 16`
    pub under: &'a str,
    /// Parts drawn as placeholders, which an LDraw file can carry by number.
    pub placeholders: usize,
    /// The file that will be written: its name, and the line beside it.
    pub result_name: &'a str,
    /// `about 210 KB · 2,317 parts · 761 steps`
    pub result_detail: &'a str,
    /// Saved shots, for Media.
    pub shots: usize,
    /// Each scope's words after it, or `None` when it has nothing to take
    /// ("2,317 parts", "1 part · Brick 2 x 4", "Chest"): All, Selected,
    /// Submodel.
    pub scopes: [Option<String>; 3],
    /// What the chosen parts list holds; `None` when it holds nothing.
    pub list: Option<ListSummary>,
    /// Whether there is anything to export.
    pub has_model: bool,
    /// For the analysis results: the state they are of, "As built" or the
    /// pose's name.
    pub analysis_state: &'a str,
    /// Parts hidden in the viewport, which a 3D model leaves out unless asked.
    pub hidden: usize,
    pub progress: &'a Progress,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportAction {
    Close,
    Export,
    /// Pick the path in the system's save panel.
    Browse,
    /// The kind or an option changed: the estimate needs working out again.
    Changed,
    /// Stop the export running on a worker.
    Stop,
    /// Show what was written in its folder.
    Reveal,
}

/// The footer's words.
pub const NOT_PUBLIC: &str = "A public viewer package is a separate export, not part of this one.";

/// The left column's width.
const LIST_W: f32 = 206.0;
/// The body's height, so the dialog does not jump between kinds.
const BODY_H: f32 = 476.0;
/// A label column on the right.
const LABEL_W: f32 = 98.0;

/// U07: the export center.
pub fn export_center(ctx: &egui::Context, form: &mut ExportForm, view: &ExportView<'_>) -> Option<ExportAction> {
    let mut action = None;
    let before = form.clone();
    // The footer is drawn after the body, which may change the kind; it
    // answers for the kind the body was drawn with, and the next frame
    // catches up.
    let kind = form.kind;
    let drawn = form.clone();
    let shown = dialogs::modal(
        ctx,
        Frame {
            id: "litor.export",
            width: 960.0,
            icon: None,
            title: t("Export"),
            under: Some(view.under),
            note: Some(t(NOT_PUBLIC)),
            close: true,
        },
        |ui| {
            theme::hairline(ui);
            let mut asked = None;
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                kind_list(ui, form);
                egui::Frame::NONE
                    .inner_margin(Margin::symmetric(24, 20))
                    .show(ui, |ui| {
                        ui.vertical(|ui| {
                            ui.set_width(ui.available_width());
                            ui.set_min_height(BODY_H - 40.0);
                            ui.spacing_mut().item_spacing = vec2(theme::space::MD, theme::space::LG);
                            details(ui, form, view, &mut asked);
                        });
                    });
            });
            asked
        },
        |ui| {
            let running = matches!(view.progress, Progress::Running { .. });
            let enabled = can_export(kind, &drawn, view) && !running;
            let label = if kind == Kind::Shots { t("Send to render queue") } else { t("Export") };
            let button = ultima_egui::Button::new(label)
                .primary()
                .leading_icon(lucide::DOWNLOAD)
                .size(ultima_egui::Size::Sm);
            if ui.add_enabled(enabled, button).disabled_tip(blocked_reason(kind, &drawn, view)).clicked() {
                action = Some(ExportAction::Export);
            }
            if ui.add(ultima_egui::Button::new(t("Cancel")).ghost().size(ultima_egui::Size::Sm)).clicked() {
                // While a worker writes, Cancel stops it and the dialog stays.
                action = Some(if running { ExportAction::Stop } else { ExportAction::Close });
            }
        },
    );
    if shown.dismissed && action.is_none() {
        return Some(ExportAction::Close);
    }
    let action = action.or(shown.inner);
    if action.is_none() && *form != before {
        return Some(ExportAction::Changed);
    }
    action
}

/// Whether Export can run for this kind now.
pub fn can_export(kind: Kind, form: &ExportForm, view: &ExportView<'_>) -> bool {
    match kind {
        Kind::Ldr | Kind::Mpd | Kind::Studio | Kind::LitorCopy => view.has_model,
        Kind::Model3d => view.has_model && view.scopes[scope_slot(form.scope)].is_some(),
        Kind::Analysis => view.has_model && form.sections.any(),
        Kind::Shots => view.shots > 0,
        Kind::PartsCsv | Kind::BrickLinkXml => view.list.as_ref().is_some_and(|l| l.parts > 0),
        Kind::ViewerPackage => false,
    }
}

fn blocked_reason(kind: Kind, form: &ExportForm, view: &ExportView<'_>) -> &'static str {
    match kind {
        Kind::Shots if view.shots == 0 => t("Save a shot in PHOTO first"),
        Kind::Analysis if view.has_model && !form.sections.any() => t("Tick at least one result"),
        Kind::Analysis => t("There are no parts to export"),
        Kind::Ldr | Kind::Mpd | Kind::Studio | Kind::LitorCopy | Kind::Model3d | Kind::PartsCsv | Kind::BrickLinkXml => {
            t("There are no parts to export")
        }
        _ => kind.later().unwrap_or_default(),
    }
}

/// The left column: the kinds, grouped.
fn kind_list(ui: &mut Ui, form: &mut ExportForm) {
    let (rect, _) = ui.allocate_exact_size(vec2(LIST_W, BODY_H), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, theme::panel());
    let mut column = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect.shrink2(vec2(theme::space::MD, theme::space::XL)))
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    column.spacing_mut().item_spacing.y = theme::space::XS;
    for (group, kinds) in Kind::GROUPS {
        column.add_space(theme::space::XS);
        column.label(RichText::new(t(group)).size(theme::text::LABEL).color(theme::ink_muted()));
        for kind in kinds {
            let on = form.kind == *kind;
            let later = kind.later();
            let row = column
                .add_enabled(later.is_none(), kit::Button::selectable(on, kind.label()).truncate())
                .disabled_tip(later.unwrap_or_default());
            if row.clicked() && !on {
                form.kind = *kind;
                // Each kind starts from what its name promises.
                form.mpd_flatten = false;
                swap_extension(form);
            }
        }
    }
}

/// Keep the path's folder and name, and give it the new kind's extension.
fn swap_extension(form: &mut ExportForm) {
    let Some(ext) = form.extension() else { return };
    if form.path.is_empty() {
        return;
    }
    let path = std::path::Path::new(&form.path);
    form.path = path.with_extension(ext).display().to_string();
}

/// The right side, for the chosen kind.
fn details(ui: &mut Ui, form: &mut ExportForm, view: &ExportView<'_>, asked: &mut Option<ExportAction>) {
    ui.label(
        RichText::new(form.kind.title())
            .font(egui::FontId::new(theme::text::TITLE, ultima_egui::family(600)))
            .color(theme::ink()),
    );
    ui.add(egui::Label::new(muted(form.kind.about())).wrap());
    ui.add_space(theme::space::XS);

    match form.kind {
        Kind::Ldr
        | Kind::Mpd
        | Kind::Studio
        | Kind::LitorCopy
        | Kind::Model3d
        | Kind::PartsCsv
        | Kind::BrickLinkXml
        | Kind::Analysis => {}
        Kind::Shots => {
            shots(ui, view);
            return;
        }
        _ => return,
    }

    field_row(ui, t("Save to"), |ui| {
        let browse_w = 96.0;
        let field_w = ui.available_width() - browse_w - theme::space::MD;
        // The home folder as `~`, the way the import dialog shows a path.
        path_field(ui, field_w, &crate::storage::tilde(&form.path));
        if ui.add(ultima_egui::Button::new(t("Choose…")).secondary().size(ultima_egui::Size::Sm)).clicked() {
            *asked = Some(ExportAction::Browse);
        }
    });

    if form.kind.is_ldraw() {
        field_row(ui, t("Submodels"), |ui| {
            ui.allocate_ui(vec2(300.0, theme::metric::ROW + 6.0), |ui| {
                ui.push_id("litor.export.submodels", |ui| {
                    if form.kind == Kind::Ldr {
                        // An .ldr has one model in it; keeping submodels is
                        // what an .mpd is for.
                        let mut keep = false;
                        theme::segmented(ui, &mut keep, &[false, true], |k| {
                            if k { t("Keep as .mpd") } else { t("Flatten into one file") }
                        });
                        if keep {
                            form.kind = Kind::Mpd;
                            form.mpd_flatten = false;
                            swap_extension(form);
                        }
                    } else {
                        theme::segmented(ui, &mut form.mpd_flatten, &[false, true], |f| {
                            if f { t("Flatten into one file") } else { t("Keep as submodels") }
                        });
                    }
                });
            });
        });
        field_row(ui, t("Steps"), |ui| {
            ui.allocate_ui(vec2(220.0, theme::metric::ROW + 6.0), |ui| {
                ui.push_id("litor.export.steps", |ui| {
                    theme::segmented(ui, &mut form.steps, &[true, false], |s| {
                        if s { t("Write STEP lines") } else { t("Ignore") }
                    });
                });
            });
        });
        field_row(ui, t("Coordinates"), |ui| {
            static_field(ui, t("LDraw (-Y up, LDU) · as the format expects"))
                .on_hover_text(t("LDraw has one coordinate system; Litor converts to it on the way out."));
        });
        if view.placeholders > 0 {
            placeholder_note(ui, form, view.placeholders);
        }
    }
    if form.kind == Kind::Studio {
        field_row(ui, t("Includes"), |ui| {
            static_field(ui, t("Submodels, steps, custom parts and a thumbnail"))
                .on_hover_text(t("The whole model, in LDraw colours. Rig, poses and shots are Litor data and are not included."));
        });
        if view.placeholders > 0 {
            placeholder_note(ui, form, view.placeholders);
        }
    }
    if form.kind == Kind::Analysis {
        analysis_options(ui, form, view);
    }
    if form.kind == Kind::Model3d {
        model_options(ui, form, view);
    }
    if form.kind.is_list() {
        field_row(ui, t("Parts"), |ui| {
            if let Some(scope) = scope_choice(ui, form.scope, &view.scopes, true) {
                form.scope = scope;
            }
        });
        if let Some(list) = &view.list {
            list_notes(ui, form.kind, list);
        }
    }

    ui.add_space(theme::space::XS);
    ui.label(muted(t("You will get")));
    result_line(ui, view.result_name, view.result_detail);
    progress(ui, view.progress, asked);
}

/// Which parts a list takes: all, the selection, or the current submodel,
/// each with what it would take after it. The same choice Get parts on LEFA
/// offers, drawn by the same code. A scope with nothing to take cannot be
/// chosen.
pub fn scope_choice(ui: &mut Ui, current: Scope, words: &[Option<String>; 3], enabled: bool) -> Option<Scope> {
    let mut picked = None;
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = theme::space::MD;
        let scopes = [
            (Scope::All, t("All parts in model")),
            (Scope::Selected, t("Selected parts only")),
            (Scope::Submodel, t("Current submodel")),
        ];
        for ((scope, label), words) in scopes.into_iter().zip(words) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = theme::space::MD;
                let can = words.is_some() && enabled;
                let radio = ui.add(ultima_egui::Radio::new(current == scope, label).enabled(can));
                if radio.clicked() && can {
                    picked = Some(scope);
                }
                let words = match (words, scope) {
                    (Some(words), _) => words.as_str(),
                    (None, Scope::Selected) => t("nothing selected"),
                    (None, _) => t("no submodel open"),
                };
                ui.label(muted(words));
            });
        }
    });
    picked
}

/// What a parts list says about itself: the lines that are not plain library
/// parts, and for BrickLink, how many lines may want checking there.
fn list_notes(ui: &mut Ui, kind: Kind, list: &ListSummary) {
    let marked = list.custom + list.missing;
    if kind == Kind::PartsCsv {
        if marked > 0 {
            let title = plural(marked, "{n} line is marked in Description", "{n} lines are marked in Description");
            let detail = t(
                "Custom parts the model file carries, and parts no library here has, are listed by their LDraw number and marked, so they are counted and easy to find.",
            );
            note_block(ui, lucide::INFO, theme::ink_muted(), &title, detail);
        }
        return;
    }
    if list.to_check == 0 {
        note_block(
            ui,
            lucide::CIRCLE_CHECK,
            theme::good(),
            t("Every line has a BrickLink part number and colour"),
            t("Upload it on BrickLink under Wanted List · Upload · BrickLink XML."),
        );
        return;
    }
    let title = tf(
        "{n} of {m} lines may need checking on BrickLink",
        &[("n", &crate::ui::thousands(list.to_check as u64)), ("m", &crate::ui::thousands(list.items as u64))],
    );
    let detail = if list.color_table {
        t(
            "Their part number or colour has no confirmed BrickLink match, so the LDraw number is kept and a remark on each line says what to check.",
        )
    } else {
        t(
            "No BrickLink colour table on this Mac (Studio installs one), so colours are left for you to set: a remark on each line names the LDraw colour. Part numbers Litor cannot confirm stay as LDraw's.",
        )
    };
    note_block(ui, lucide::TRIANGLE_ALERT, theme::warn(), &title, detail);
}

/// An icon, a line in body text and a muted line under it.
fn note_block(ui: &mut Ui, icon: char, ink: egui::Color32, title: &str, detail: &str) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = theme::space::LG;
        let (rect, _) = ui.allocate_exact_size(vec2(theme::metric::ICON, 20.0), Sense::hover());
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            icon,
            ultima_egui::icon_font(theme::metric::ICON_SM),
            ink,
        );
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = theme::space::XXS;
            ui.label(RichText::new(title).size(theme::text::BODY).color(theme::ink()));
            ui.add(egui::Label::new(muted(detail)).wrap());
        });
    });
}

/// Media: the shots, handed to PHOTO.
fn shots(ui: &mut Ui, view: &ExportView<'_>) {
    let what = match view.shots {
        0 => t("No saved shots yet. Frame a picture in PHOTO and capture it first.").to_owned(),
        n => plural(n, "{n} saved shot goes to the render queue.", "{n} saved shots go to the render queue."),
    };
    ui.add(egui::Label::new(RichText::new(what).size(theme::text::BODY).color(theme::ink())).wrap());
    ui.add(
        egui::Label::new(muted(t(
            "Shots ticked in PHOTO are rendered; with none ticked, every shot is. The queue shows each render, and the files go where PHOTO's Output says.",
        )))
        .wrap(),
    );
}

/// A label at the left and a control after it.
fn field_row(ui: &mut Ui, label: &str, add: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.set_min_height(theme::metric::FIELD);
        ui.add_sized(
            [LABEL_W, theme::metric::FIELD],
            egui::Label::new(RichText::new(label).size(theme::text::BODY).color(theme::ink_muted())),
        );
        add(ui);
    });
}

fn muted(text: &str) -> RichText {
    RichText::new(text).size(theme::text::LABEL).color(theme::ink_muted())
}

/// The path, in a sunk field with a folder mark.
fn path_field(ui: &mut Ui, width: f32, path: &str) {
    let (rect, response) = ui.allocate_exact_size(vec2(width.max(80.0), theme::metric::FIELD), Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, path));
    ui.painter().rect(rect, theme::radius::FIELD, theme::canvas(), Stroke::new(1.0, theme::edge()), egui::StrokeKind::Inside);
    let icon_at = egui::pos2(rect.left() + theme::space::XL + theme::metric::ICON_SM / 2.0, rect.center().y);
    ui.painter().text(
        icon_at,
        egui::Align2::CENTER_CENTER,
        lucide::FOLDER,
        ultima_egui::icon_font(theme::metric::ICON_SM),
        theme::ink_muted(),
    );
    let left = icon_at.x + theme::metric::ICON_SM / 2.0 + theme::space::MD;
    let galley = theme::fitted(ui, path, (rect.right() - theme::space::XL - left).max(0.0), theme::ink());
    ui.painter().galley(egui::pos2(left, rect.center().y - galley.size().y / 2.0), galley, theme::ink());
}

/// The analysis results: which format, which results, and the state they
/// are of — and that the file stays on this Mac.
fn analysis_options(ui: &mut Ui, form: &mut ExportForm, view: &ExportView<'_>) {
    use litor_build::report::Format;
    field_row(ui, t("Format"), |ui| {
        ui.allocate_ui(vec2(300.0, theme::metric::ROW + 6.0), |ui| {
            ui.push_id("litor.export.format", |ui| {
                let before = form.analysis_format;
                theme::segmented(ui, &mut form.analysis_format, &Format::ALL, |f| match f {
                    Format::Json => "JSON",
                    Format::Csv => "CSV",
                    Format::Markdown => "Markdown",
                });
                if form.analysis_format != before {
                    swap_extension(form);
                }
            });
        });
    });
    field_row(ui, t("Include"), |ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = theme::space::SM;
            let s = &mut form.sections;
            kit::checkbox(ui, &mut s.collisions, t("Collisions"));
            kit::checkbox(ui, &mut s.support, t("Unsupported and contact-held parts"));
            kit::checkbox(ui, &mut s.balance, t("Balance"));
            kit::checkbox(ui, &mut s.coverage, t("Connector coverage"));
            kit::checkbox(ui, &mut s.joint_load, t("Joint load (estimated)"));
        });
    });
    field_row(ui, t("State"), |ui| {
        static_field(ui, view.analysis_state)
            .on_hover_text(t("The pose shown when you export, or the model as built when none is"));
    });
    note_block(
        ui,
        lucide::INFO,
        theme::ink_muted(),
        t("Nothing is sent to LEFA"),
        t(
            "The file is written on this Mac and goes nowhere else. What LEFA would take from an analysis, and in what shape, is not decided yet.",
        ),
    );
}

/// Where a scope's words are in [`ExportView::scopes`].
pub fn scope_slot(scope: Scope) -> usize {
    match scope {
        Scope::All => 0,
        Scope::Selected => 1,
        Scope::Submodel => 2,
    }
}

/// The 3D model: format, which parts, how it is cut into meshes or files,
/// and the units and axes the file is written in.
fn model_options(ui: &mut Ui, form: &mut ExportForm, view: &ExportView<'_>) {
    field_row(ui, t("Format"), |ui| {
        ui.allocate_ui(vec2(300.0, theme::metric::ROW + 6.0), |ui| {
            ui.push_id("litor.export.mesh_format", |ui| {
                theme::segmented(ui, &mut form.model.format, &MeshFormat::ALL, MeshFormat::label);
            });
        });
    });
    // The path follows the format.
    if form.extension().is_some_and(|ext| !form.path.ends_with(&format!(".{ext}"))) {
        swap_extension(form);
    }
    field_row(ui, t("Parts"), |ui| {
        if let Some(scope) = scope_choice(ui, form.scope, &view.scopes, true) {
            form.scope = scope;
        }
    });
    field_row(ui, t("Hidden"), |ui| {
        let label = match view.hidden {
            0 => t("Include hidden parts").to_owned(),
            n => plural(n, "Include {n} hidden part", "Include {n} hidden parts"),
        };
        kit::checkbox(ui, &mut form.model.include_hidden, label);
    });
    let m = &mut form.model;
    match m.format {
        MeshFormat::Glb | MeshFormat::Obj => field_row(ui, t("Meshes"), |ui| {
            ui.allocate_ui(vec2(300.0, theme::metric::ROW + 6.0), |ui| {
                ui.push_id("litor.export.meshes", |ui| {
                    theme::segmented(ui, &mut m.merged, &[false, true], |merged| {
                        if merged { t("Merged") } else { t("One mesh per part") }
                    });
                });
            });
        }),
        MeshFormat::Stl => field_row(ui, t("Files"), |ui| {
            ui.allocate_ui(vec2(300.0, theme::metric::ROW + 6.0), |ui| {
                ui.push_id("litor.export.stl_files", |ui| {
                    theme::segmented(ui, &mut m.per_colour, &[false, true], |split| {
                        if split { t("One file per colour") } else { t("Whole model") }
                    });
                });
            });
        }),
    }
    field_row(ui, t("Units"), |ui| match m.format {
        MeshFormat::Glb => {
            ui.allocate_ui(vec2(300.0, theme::metric::ROW + 6.0), |ui| {
                ui.push_id("litor.export.units", |ui| {
                    theme::segmented(ui, &mut m.millimetres, &[false, true], |mm| {
                        if mm { t("Millimetres") } else { t("Metres") }
                    });
                });
            });
        }
        MeshFormat::Stl | MeshFormat::Obj => {
            static_field(ui, t("Millimetres"));
        }
    });
    field_row(ui, t("Axes"), |ui| {
        let (axes, why) = match m.format {
            MeshFormat::Stl => (t("Z up · as slicers expect"), t("A slicer's bed is the XY plane, so up is Z.")),
            MeshFormat::Glb | MeshFormat::Obj => (
                t("Y up, right-handed · front facing +Z"),
                t("glTF's convention, which Blender and game engines read as upright. 1 LDU is 0.4 mm."),
            ),
        };
        static_field(ui, axes).on_hover_text(why);
    });
    if m.format == MeshFormat::Stl {
        note_block(
            ui,
            lucide::INFO,
            theme::ink_muted(),
            t("Library parts are not always watertight; a slicer may need to repair them."),
            if m.per_colour {
                t("Each colour is a file in a folder named after the model, a print's faces in the print's colour.")
            } else {
                t("STL has no colour: the whole model is one body.")
            },
        );
    }
}

/// A field that shows its one value: there is nothing else to choose.
fn static_field(ui: &mut Ui, text: &str) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), theme::metric::FIELD), Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, text));
    ui.painter().rect(rect, theme::radius::FIELD, theme::canvas(), Stroke::new(1.0, theme::edge()), egui::StrokeKind::Inside);
    let galley = theme::fitted(ui, text, rect.width() - 2.0 * theme::space::XL, theme::ink());
    ui.painter().galley(egui::pos2(rect.left() + theme::space::XL, rect.center().y - galley.size().y / 2.0), galley, theme::ink());
    response
}

/// The parts no library here has: written by number, or left out.
fn placeholder_note(ui: &mut Ui, form: &mut ExportForm, count: usize) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = theme::space::LG;
        let (rect, _) = ui.allocate_exact_size(vec2(theme::metric::ICON, 20.0), Sense::hover());
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            lucide::TRIANGLE_ALERT,
            ultima_egui::icon_font(theme::metric::ICON_SM),
            theme::warn(),
        );
        let toggle_w = 110.0;
        ui.vertical(|ui| {
            ui.set_width(ui.available_width() - toggle_w);
            ui.spacing_mut().item_spacing.y = theme::space::XXS;
            let title = plural(count, "{n} placeholder part", "{n} placeholder parts");
            ui.label(RichText::new(title).size(theme::text::BODY).color(theme::ink()));
            let detail = if form.leave_out_placeholders {
                t("Left out of this file. The project keeps them.")
            } else {
                t("Written with their original part numbers so other tools can find them. Choose Leave out to drop them.")
            };
            ui.add(egui::Label::new(muted(detail)).wrap());
        });
        kit::checkbox(ui, &mut form.leave_out_placeholders, t("Leave out"));
    });
}

/// The file that will come out.
fn result_line(ui: &mut Ui, name: &str, detail: &str) {
    egui::Frame::NONE
        .fill(theme::panel())
        .corner_radius(theme::radius::CARD)
        .inner_margin(Margin::symmetric(theme::space::XL as i8, theme::space::LG as i8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new(lucide::FILE.to_string()).font(ultima_egui::icon_font(theme::metric::ICON_SM)).color(theme::ink_muted()));
                ui.label(RichText::new(name).size(theme::text::BODY).color(theme::ink()));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(muted(detail));
                });
            });
        });
}

fn progress(ui: &mut Ui, progress: &Progress, asked: &mut Option<ExportAction>) {
    let (fraction, words, ink) = match progress {
        Progress::NotStarted => (0.0, t("Not started").to_owned(), theme::ink_muted()),
        Progress::Running { stage, fraction } => {
            let words = match fraction {
                Some(f) => tf("{stage} · {n}%", &[("stage", &t(stage)), ("n", &((f * 100.0).floor() as u32))]),
                None => t(stage).to_owned(),
            };
            (fraction.unwrap_or(0.0), words, theme::ink_muted())
        }
        Progress::Done { file, bytes } => (
            1.0,
            tf("Written · {file} · {size}", &[("file", &file), ("size", &size_words(*bytes))]),
            theme::ink_muted(),
        ),
        Progress::Failed(why) => (0.0, tf("Not written — {why}", &[("why", &why)]), theme::bad()),
    };
    kit::progress(ui, fraction);
    ui.horizontal(|ui| {
        ui.label(RichText::new(words).size(theme::text::LABEL).color(ink));
        if matches!(progress, Progress::Done { .. }) {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let open = ultima_egui::Button::new(t("Open folder"))
                    .secondary()
                    .leading_icon(lucide::FOLDER_OPEN)
                    .size(ultima_egui::Size::Sm);
                if ui.add(open).clicked() {
                    *asked = Some(ExportAction::Reveal);
                }
            });
        }
    });
}

/// `about 4 MB`, `about 120 KB`, `812 bytes`.
pub fn size_words(bytes: u64) -> String {
    const KB: u64 = 1_024;
    const MB: u64 = 1_024 * 1_024;
    match bytes {
        0..KB => tf("{n} bytes", &[("n", &bytes)]),
        KB..MB => tf("about {n} KB", &[("n", &bytes.div_ceil(KB))]),
        _ => {
            let mb = bytes as f64 / MB as f64;
            let n = if mb < 10.0 { format!("{mb:.1}") } else { format!("{mb:.0}") };
            tf("about {n} MB", &[("n", &n)])
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_read_the_way_people_say_them() {
        assert_eq!(size_words(812), "812 bytes");
        assert_eq!(size_words(120 * 1_024), "about 120 KB");
        assert_eq!(size_words(4 * 1_024 * 1_024 + 200_000), "about 4.2 MB");
        assert_eq!(size_words(42 * 1_024 * 1_024), "about 42 MB");
    }

    #[test]
    fn a_new_kind_keeps_the_folder_and_name() {
        let mut form = ExportForm { path: "/Models/Export/Voltron.ldr".into(), ..Default::default() };
        form.kind = Kind::Mpd;
        swap_extension(&mut form);
        assert_eq!(form.path, "/Models/Export/Voltron.mpd");
        form.kind = Kind::PartsCsv;
        swap_extension(&mut form);
        assert_eq!(form.path, "/Models/Export/Voltron.csv");
        form.kind = Kind::BrickLinkXml;
        swap_extension(&mut form);
        assert_eq!(form.path, "/Models/Export/Voltron.xml");
        form.kind = Kind::Studio;
        swap_extension(&mut form);
        assert_eq!(form.path, "/Models/Export/Voltron.io");
        // The analysis results take their format's.
        form.kind = Kind::Analysis;
        swap_extension(&mut form);
        assert_eq!(form.path, "/Models/Export/Voltron.json");
        form.analysis_format = litor_build::report::Format::Markdown;
        swap_extension(&mut form);
        assert_eq!(form.path, "/Models/Export/Voltron.md");
    }

    #[test]
    fn only_the_built_kinds_can_be_chosen() {
        for (_, kinds) in Kind::GROUPS {
            for kind in kinds.iter() {
                let built = !matches!(kind, Kind::ViewerPackage);
                assert_eq!(kind.later().is_none(), built, "{kind:?}");
            }
        }
    }
}
