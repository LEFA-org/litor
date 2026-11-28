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
    LitorCopy,
    Shots,
    PartsCsv,
    BrickLinkXml,
    ViewerPackage,
}

impl Kind {
    /// The groups of the list, each with its kinds.
    pub const GROUPS: [(&'static str, &'static [Kind]); 4] = [
        ("Model", &[Kind::Ldr, Kind::Mpd, Kind::LitorCopy]),
        ("Media", &[Kind::Shots]),
        ("Lists", &[Kind::PartsCsv, Kind::BrickLinkXml]),
        ("For the web", &[Kind::ViewerPackage]),
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Ldr => ".ldr",
            Self::Mpd => ".mpd",
            Self::LitorCopy => t(".litor copy"),
            Self::Shots => t("Shots · PNG / WebP"),
            Self::PartsCsv => t("Parts list CSV · later"),
            Self::BrickLinkXml => t("BrickLink XML · later"),
            Self::ViewerPackage => t("Viewer package · later"),
        }
    }

    /// Why it cannot be chosen yet, for the kinds that cannot.
    pub fn later(self) -> Option<&'static str> {
        match self {
            Self::PartsCsv => Some(t("A parts list with quantities and colours is planned, not built yet")),
            Self::BrickLinkXml => Some(t("A wanted list for BrickLink is planned, not built yet")),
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
            Self::LitorCopy => t("Litor project copy (.litor)"),
            Self::Shots => t("Shots · PNG / WebP"),
            Self::PartsCsv => t("Parts list CSV"),
            Self::BrickLinkXml => "BrickLink XML",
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
            Self::LitorCopy => t(
                "The whole project as it is now, with rig, poses and shots. The open project stays where it is and keeps its history.",
            ),
            Self::Shots => {
                t("Saved shots, rendered by PHOTO's render queue at the format and size PHOTO's Output sets.")
            }
            Self::PartsCsv | Self::BrickLinkXml | Self::ViewerPackage => t("Not built yet."),
        }
    }

    /// The file extension, for the kinds that write one file.
    pub fn extension(self) -> Option<&'static str> {
        match self {
            Self::Ldr => Some("ldr"),
            Self::Mpd => Some("mpd"),
            Self::LitorCopy => Some("litor"),
            _ => None,
        }
    }

    /// Whether it is an LDraw file, with the options that go with one.
    pub fn is_ldraw(self) -> bool {
        matches!(self, Self::Ldr | Self::Mpd)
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
    /// Where it goes, as typed or picked.
    pub path: String,
}

impl Default for ExportForm {
    fn default() -> Self {
        Self { kind: Kind::Ldr, mpd_flatten: false, steps: true, leave_out_placeholders: false, path: String::new() }
    }
}

/// How the export is getting on.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Progress {
    #[default]
    NotStarted,
    /// Written: where, and how big.
    Done { file: String, bytes: u64 },
    Failed(String),
}

/// What the dialog shows besides the form.
pub struct ExportView<'a> {
    /// `Gao Icarus · rev 16`
    pub under: &'a str,
    /// Parts drawn as placeholders, which an LDraw file can carry by number.
    pub placeholders: usize,
    /// The file that will be written: its name, and the line beside it.
    pub result_name: &'a str,
    /// `about 4 MB · 2,646 parts · 19 steps`
    pub result_detail: &'a str,
    /// Saved shots, for Media.
    pub shots: usize,
    /// Whether there is anything to export.
    pub has_model: bool,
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
            let enabled = can_export(kind, view);
            let label = if kind == Kind::Shots { t("Send to render queue") } else { t("Export") };
            let button = ultima_egui::Button::new(label)
                .primary()
                .leading_icon(lucide::DOWNLOAD)
                .size(ultima_egui::Size::Sm);
            if ui.add_enabled(enabled, button).disabled_tip(blocked_reason(kind, view)).clicked() {
                action = Some(ExportAction::Export);
            }
            if ui.add(ultima_egui::Button::new(t("Cancel")).ghost().size(ultima_egui::Size::Sm)).clicked() {
                action = Some(ExportAction::Close);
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
pub fn can_export(kind: Kind, view: &ExportView<'_>) -> bool {
    match kind {
        Kind::Ldr | Kind::Mpd | Kind::LitorCopy => view.has_model,
        Kind::Shots => view.shots > 0,
        _ => false,
    }
}

fn blocked_reason(kind: Kind, view: &ExportView<'_>) -> &'static str {
    match kind {
        Kind::Shots if view.shots == 0 => t("Save a shot in PHOTO first"),
        Kind::Ldr | Kind::Mpd | Kind::LitorCopy => t("There are no parts to export"),
        _ => kind.later().unwrap_or_default(),
    }
}

/// The left column: the kinds, grouped.
fn kind_list(ui: &mut Ui, form: &mut ExportForm) {
    let (rect, _) = ui.allocate_exact_size(vec2(LIST_W, BODY_H), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, theme::PANEL);
    let mut column = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect.shrink2(vec2(theme::space::MD, theme::space::XL)))
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    column.spacing_mut().item_spacing.y = theme::space::XS;
    for (group, kinds) in Kind::GROUPS {
        column.add_space(theme::space::XS);
        column.label(RichText::new(t(group)).size(theme::text::LABEL).color(theme::INK_MUTED));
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
    let Some(ext) = form.kind.extension() else { return };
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
            .color(theme::INK),
    );
    ui.add(egui::Label::new(muted(form.kind.about())).wrap());
    ui.add_space(theme::space::XS);

    match form.kind {
        Kind::Ldr | Kind::Mpd | Kind::LitorCopy => {}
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
        let home = std::env::var("HOME").ok();
        path_field(ui, field_w, &crate::ui::home::short_path(&form.path, home.as_deref()));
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
            static_field(ui, t("LDraw (-Y up, LDU) · as the format expects"));
        });
        if view.placeholders > 0 {
            placeholder_note(ui, form, view.placeholders);
        }
    }

    ui.add_space(theme::space::XS);
    ui.label(muted(t("You will get")));
    result_line(ui, view.result_name, view.result_detail);
    progress(ui, view.progress);
}

/// Media: the shots, handed to PHOTO.
fn shots(ui: &mut Ui, view: &ExportView<'_>) {
    let what = match view.shots {
        0 => t("No saved shots yet. Frame a picture in PHOTO and capture it first.").to_owned(),
        n => plural(n, "{n} saved shot goes to the render queue.", "{n} saved shots go to the render queue."),
    };
    ui.add(egui::Label::new(RichText::new(what).size(theme::text::BODY).color(theme::INK)).wrap());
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
            egui::Label::new(RichText::new(label).size(theme::text::BODY).color(theme::INK_MUTED)),
        );
        add(ui);
    });
}

fn muted(text: &str) -> RichText {
    RichText::new(text).size(theme::text::LABEL).color(theme::INK_MUTED)
}

/// The path, in a sunk field with a folder mark.
fn path_field(ui: &mut Ui, width: f32, path: &str) {
    let (rect, response) = ui.allocate_exact_size(vec2(width.max(80.0), theme::metric::FIELD), Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, path));
    ui.painter().rect(rect, theme::radius::FIELD, theme::CANVAS, Stroke::new(1.0, theme::EDGE), egui::StrokeKind::Inside);
    let icon_at = egui::pos2(rect.left() + theme::space::XL + theme::metric::ICON_SM / 2.0, rect.center().y);
    ui.painter().text(
        icon_at,
        egui::Align2::CENTER_CENTER,
        lucide::FOLDER,
        ultima_egui::icon_font(theme::metric::ICON_SM),
        theme::INK_MUTED,
    );
    let left = icon_at.x + theme::metric::ICON_SM / 2.0 + theme::space::MD;
    let galley = theme::fitted(ui, path, (rect.right() - theme::space::XL - left).max(0.0), theme::INK);
    ui.painter().galley(egui::pos2(left, rect.center().y - galley.size().y / 2.0), galley, theme::INK);
}

/// A field that shows its one value: there is nothing else to choose.
fn static_field(ui: &mut Ui, text: &str) {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), theme::metric::FIELD), Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, text));
    ui.painter().rect(rect, theme::radius::FIELD, theme::CANVAS, Stroke::new(1.0, theme::EDGE), egui::StrokeKind::Inside);
    let galley = theme::fitted(ui, text, rect.width() - 2.0 * theme::space::XL, theme::INK);
    ui.painter().galley(egui::pos2(rect.left() + theme::space::XL, rect.center().y - galley.size().y / 2.0), galley, theme::INK);
    response.on_hover_text(t("LDraw has one coordinate system; Litor converts to it on the way out."));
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
            theme::WARN,
        );
        let toggle_w = 110.0;
        ui.vertical(|ui| {
            ui.set_width(ui.available_width() - toggle_w);
            ui.spacing_mut().item_spacing.y = theme::space::XXS;
            let title = plural(count, "{n} placeholder part", "{n} placeholder parts");
            ui.label(RichText::new(title).size(theme::text::BODY).color(theme::INK));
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
        .fill(theme::PANEL)
        .corner_radius(theme::radius::CARD)
        .inner_margin(Margin::symmetric(theme::space::XL as i8, theme::space::LG as i8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new(lucide::FILE.to_string()).font(ultima_egui::icon_font(theme::metric::ICON_SM)).color(theme::INK_MUTED));
                ui.label(RichText::new(name).size(theme::text::BODY).color(theme::INK));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(muted(detail));
                });
            });
        });
}

fn progress(ui: &mut Ui, progress: &Progress) {
    let (fraction, words, ink) = match progress {
        Progress::NotStarted => (0.0, t("Not started").to_owned(), theme::INK_MUTED),
        Progress::Done { file, bytes } => (
            1.0,
            tf("Written · {file} · {size}", &[("file", &file), ("size", &size_words(*bytes))]),
            theme::INK_MUTED,
        ),
        Progress::Failed(why) => (0.0, tf("Not written — {why}", &[("why", &why)]), theme::BAD),
    };
    kit::progress(ui, fraction);
    ui.label(RichText::new(words).size(theme::text::LABEL).color(ink));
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
        let mut form = ExportForm { path: "/Models/Export/Gao Icarus.ldr".into(), ..Default::default() };
        form.kind = Kind::Mpd;
        swap_extension(&mut form);
        assert_eq!(form.path, "/Models/Export/Gao Icarus.mpd");
    }

    #[test]
    fn only_the_built_kinds_can_be_chosen() {
        for (_, kinds) in Kind::GROUPS {
            for kind in kinds.iter() {
                let built = matches!(kind, Kind::Ldr | Kind::Mpd | Kind::LitorCopy | Kind::Shots);
                assert_eq!(kind.later().is_none(), built, "{kind:?}");
            }
        }
    }
}
